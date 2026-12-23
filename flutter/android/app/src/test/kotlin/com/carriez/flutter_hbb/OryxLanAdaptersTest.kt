package com.carriez.flutter_hbb

import org.junit.Assert.*
import org.junit.Test

/**
 * 레지스터를 기억하기만 하는 가짜 칩. 받은 프레임을 다음 읽기에 칩별 모양([pack])으로 돌려준다.
 * 실제 칩은 아니므로, 설정 순서가 끝까지 도는지와 프레임 모양이 맞는지만 본다.
 */
private class FakeChip(
    override val maxPacket: Int,
    val key: (request: Int, value: Int, index: Int) -> Int,
    val answer: (key: Int, stored: Int) -> Int,
    val unpack: (ByteArray) -> ByteArray,
    val pack: (List<ByteArray>) -> ByteArray,
) : OryxUsbIo {
    val memory = HashMap<Int, Byte>()
    var sent = 0
    private val frames = ArrayList<ByteArray>()

    override fun control(type: Int, request: Int, value: Int, index: Int, data: ByteArray): Int {
        val at = key(request, value, index)
        for (i in data.indices) {
            if (type and 0x80 == 0) memory[at + i] = data[i]
            else data[i] = answer(at + i, (memory[at + i] ?: 0).toInt()).toByte()
        }
        return data.size
    }

    override fun write(data: ByteArray): Int {
        assertNotEquals("전송이 최대 패킷의 배수로 끝남", 0, data.size % maxPacket)
        frames.add(unpack(data))
        sent++
        return data.size
    }

    override fun read(buffer: ByteArray, timeoutMs: Int): Int {
        if (frames.isEmpty()) return -1
        val out = pack(frames)
        frames.clear()
        out.copyInto(buffer)
        return out.size
    }
}

class OryxLanAdaptersTest {
    private val crc = ByteArray(4) { 0x5a }

    private fun pad(data: ByteArray, to: Int) = data.copyOf((data.size + to - 1) / to * to)

    /** 켜고, 크기가 다른 프레임을 한꺼번에 돌려받아 내용이 같은지 본다. */
    private fun roundTrip(chip: FakeChip, lan: OryxLanAdapter) {
        lan.start()
        assertTrue(lan.linkUp())
        assertEquals(0, lan.mac[0].toInt() and 1)
        val frames = listOf(42, 60, 61, 504, 508, 510, 512, 1016, 1514).map { size ->
            ByteArray(size) { (it * 7 + size).toByte() }
        }
        frames.forEach { lan.send(it) }
        val back = lan.receive(10)
        assertEquals(frames.size, back.size)
        frames.zip(back).forEach { (a, b) ->
            assertTrue(b.size in a.size..maxOf(a.size + 1, 60))
            assertArrayEquals(a, b.copyOf(a.size))
        }
        assertTrue(lan.receive(1).isEmpty())
    }

    private fun realtek(version: Int, maxPacket: Int) = FakeChip(
        maxPacket,
        key = { _, value, index -> ((index and 0x100) shl 8) + value },
        answer = { key, stored ->
            when (key) {
                0x1e612 -> version and 255
                0x1e613 -> version shr 8
                0x1e908, 0x1e004 -> 2
                0x1e84f -> stored or 2
                0x1e813 -> stored and 0x10.inv()
                0x1b420 -> 3 // PHY 준비됨
                0x1b001 -> 1
                else -> stored
            }
        },
        unpack = { data ->
            assertEquals(0xC0000000.toInt(), data.le32(0) and 0xFFFF0000.toInt())
            assertEquals(data.size - 8, data.le32(0) and 0xffff)
            data.copyOfRange(8, data.size)
        },
        pack = { frames ->
            frames.map { le32(it.size + 4) + ByteArray(20) + pad(it + crc, 8) }.reduce { a, b -> a + b }
        },
    )

    @Test
    fun realtek_chips_start_and_carry_frames() {
        for (version in listOf(0x4c00, 0x4c10)) realtek(version, 512).let { roundTrip(it, OryxRealtek(it)) }
        for (version in listOf(0x5c00, 0x5c10, 0x5c20, 0x5c30, 0x6000, 0x6010, 0x7020, 0x7030, 0x7400, 0x7410)) {
            for (packet in listOf(512, 1024)) realtek(version, packet).let { roundTrip(it, OryxRealtek(it)) }
        }
        val unknown = realtek(0x1030, 1024)
        assertThrows(OryxLanUnsupported::class.java) { OryxRealtek(unknown).start() }
    }

    /** MII: 링크됨, 100메가 전이중으로 맞춰짐. */
    private fun mii(reg: Int, stored: Int, high: Boolean): Int = when (reg) {
        0 -> if (high) stored and 0x7f else stored
        1 -> if (high) 0x78 else 0x2d
        5 -> if (high) 0x45 else 0xe1
        else -> stored
    }

    @Test
    fun asix_chips_start_and_carry_frames() {
        val gigabit = FakeChip(
            1024,
            key = { request, value, index -> if (request == 2) 0x20000 + index * 16 else request * 0x1000 + value * 16 },
            answer = { key, stored ->
                when {
                    key >= 0x20000 -> mii((key - 0x20000) / 16, stored, key % 16 == 1)
                    key == 0x1020 -> 4
                    else -> stored
                }
            },
            unpack = { it.copyOfRange(8, 8 + it.le32(0)) },
            pack = { frames ->
                val body = frames.map { pad(it, 8) }.reduce { a, b -> a + b }
                val table = frames.map { le32((it.size shl 16) or 0x0800) + le32(0) }.reduce { a, b -> a + b }
                body + table + le16(frames.size * 2) + le16(body.size)
            },
        )
        roundTrip(gigabit, OryxAx88179(gigabit, 0x0200))
        assertEquals("100메가 전이중", 0x0302, gigabit.memory[0x1220]!! + gigabit.memory[0x1221]!! * 256)

        for (kind in OryxAx88772.Kind.values()) {
            val chip = FakeChip(
                512,
                key = { request, value, index ->
                    if (request == 7 || request == 8) 0x70000 + index * 16 else request * 0x100 + (if (request == 0x0b) value * 2 else 0)
                },
                answer = { key, stored ->
                    when {
                        key >= 0x70000 -> mii((key - 0x70000) / 16, stored, key % 16 == 1)
                        key == 0x1901 -> 0x10
                        else -> stored
                    }
                },
                unpack = {
                    assertEquals(0xffff, it.le16(0) xor it.le16(2))
                    it.copyOfRange(4, 4 + it.le16(0))
                },
                pack = { frames ->
                    frames.map { le16(it.size) + le16(it.size.inv()) + pad(it, 2) }.reduce { a, b -> a + b }
                },
            )
            roundTrip(chip, OryxAx88772(chip, kind))
        }
    }

    /** MII 접근 레지스터([mii]) 뒤의 PHY까지 흉내 내는 32비트 레지스터 칩. */
    private fun microchip(
        miiAt: Int, resets: Map<Int, Int>, id: Int,
        unpack: (ByteArray) -> ByteArray, pack: (List<ByteArray>) -> ByteArray,
    ): FakeChip {
        lateinit var chip: FakeChip
        val phy = HashMap<Int, Int>()
        fun stored(at: Int) = (0..3).sumOf { ((chip.memory[at + it] ?: 0).toInt() and 255) shl (it * 8) }
        chip = FakeChip(
            512,
            key = { _, _, index -> index },
            answer = { key, value ->
                val access = stored(miiAt)
                val reg = (access shr 6) and 31
                if (access and 3 == 3) phy[reg] = stored(miiAt + 4)
                when (key) {
                    miiAt -> value and 1.inv()
                    miiAt + 4 -> mii(reg, (phy[reg] ?: 0) and 255, false)
                    miiAt + 5 -> mii(reg, (phy[reg] ?: 0) shr 8, true)
                    2 -> id and 255
                    3 -> id shr 8
                    in resets -> value and resets.getValue(key).inv()
                    else -> value
                }
            },
            unpack, pack,
        )
        return chip
    }

    @Test
    fun microchip_chips_start_and_carry_frames() {
        val fast = microchip(0x114, mapOf(0x14 to 0x08, 0x20 to 0x10), 0x9500,
            unpack = {
                assertEquals(it.le32(4) or 0x3000, it.le32(0))
                it.copyOfRange(8, 8 + it.le32(4))
            },
            pack = { frames ->
                frames.map { pad(le32((it.size + 4) shl 16) + ByteArray(2) + it + crc, 4) }.reduce { a, b -> a + b }
            })
        roundTrip(fast, OryxLan95xx(fast))
        val gigabit = microchip(0x120, mapOf(0x10 to 0x02, 0x14 to 0x10), 0x7800,
            unpack = { it.copyOfRange(8, 8 + (it.le32(0) and 0xfffff)) },
            pack = { frames ->
                frames.map { pad(le32(it.size + 4) + ByteArray(6) + it + crc, 4) }.reduce { a, b -> a + b }
            })
        roundTrip(gigabit, OryxLan78xx(gigabit))
    }

    @Test
    fun davicom_and_standard_adapters_carry_frames() {
        val davicom = FakeChip(
            64,
            key = { _, value, index -> index },
            answer = { key, stored -> if (key == 0) stored and 1.inv() else if (key == 1) 0x40 else stored },
            unpack = { it.copyOfRange(2, 2 + it.le16(0)) },
            pack = { frames ->
                frames.map { byteArrayOf(0x40) + le16(it.size + 4) + it + crc }.reduce { a, b -> a + b }
            },
        )
        roundTrip(davicom, OryxDm9601(davicom))

        val opened = ArrayList<Int>()
        val ncm = FakeChip(
            512,
            key = { request, _, _ -> request * 0x100 },
            // 끝 정렬: 32로 나눈 나머지 2
            answer = { key, stored -> when (key) { 0x8002 -> 1; 0x8006 -> 2; 0x8014 -> 32; 0x8016 -> 2; else -> stored } },
            unpack = { data ->
                assertEquals(data.size, data.le16(8))
                assertEquals(2, data.le16(20) % 32)
                data.copyOfRange(data.le16(20), data.le16(20) + data.le16(22))
            },
            pack = { frames ->
                val table = 12 + 8 + frames.size * 4 + 4
                var at = table
                var entries = ByteArray(0)
                for (f in frames) { entries += le16(at) + le16(f.size); at += f.size }
                le32(0x484d434e) + le16(12) + le16(0) + le16(at) + le16(12) +
                    le32(0x304d434e) + le16(table - 12) + le16(0) + entries + le32(0) +
                    frames.reduce { a, b -> a + b }
            },
        )
        roundTrip(ncm, OryxCdcNcm(ncm, 0, byteArrayOf(2, 1, 2, 3, 4, 5)) { opened.add(1) })
        assertEquals(1, opened.size)
        assertEquals("한 번에 읽는 크기", OryxLanAdapter.RX_SIZE, (0..3).sumOf { ((ncm.memory[0x8600 + it] ?: 0).toInt() and 255) shl (it * 8) })
    }
}
