package com.carriez.flutter_hbb

// Oryx: USB 랜 어댑터 드라이버. 안드로이드에 없는 부품을 쓰지 않아 JVM 시험(OryxLanAdaptersTest)에서 그대로 돈다.
//
// 칩마다 레지스터를 다루는 순서는 FreeBSD 드라이버를 따랐다(BSD-2-Clause, if_udav.c는 BSD-3-Clause).
//   if_ure.c   Copyright (c) 2015-2016 Kevin Lo <kevlo@FreeBSD.org>
//   if_axge.c  Copyright (c) 2013-2014 Kevin Lo
//   if_smsc.c  Copyright (c) 2012 Ben Gray <bgray@freebsd.org>
//   if_muge.c  Copyright (C) 2012 Ben Gray, Copyright (C) 2018 The FreeBSD Foundation
//   if_udav.c  Copyright (c) 2003 Shingo WATANABE <nabe@nabechan.org>
// Redistribution and use in source and binary forms, with or without modification, are permitted
// provided that the above copyright notices, this condition and the following disclaimer are retained
// (in the documentation for binary forms). Neither the names of the authors nor of contributors may be
// used to endorse or promote products derived from this software without prior written permission.
// THIS SOFTWARE IS PROVIDED BY THE AUTHORS AND CONTRIBUTORS "AS IS" AND ANY EXPRESS OR IMPLIED
// WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A
// PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE AUTHORS OR CONTRIBUTORS BE LIABLE FOR ANY
// DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES ARISING IN ANY WAY OUT OF THE
// USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.

/** USB 통신. 반환값은 옮긴 바이트 수, 실패나 시간 초과는 음수. */
interface OryxUsbIo {
    /** 벌크 통로의 최대 패킷: 64(USB 1.1), 512(2.0), 1024(3.0). */
    val maxPacket: Int
    fun control(type: Int, request: Int, value: Int, index: Int, data: ByteArray): Int
    fun read(buffer: ByteArray, timeoutMs: Int): Int
    fun write(data: ByteArray): Int
}

class OryxLanError(message: String) : Exception(message)

/** 이 드라이버가 모르는 칩. 표준 방식(CDC)을 해 볼 수 있다. */
class OryxLanUnsupported(message: String) : Exception(message)

abstract class OryxLanAdapter(protected val io: OryxUsbIo) {
    var mac = ByteArray(6)
        protected set

    /** 안드로이드 8.1까지는 한 번에 16KB보다 크게 읽지 못한다. */
    private val buffer = ByteArray(RX_SIZE)

    abstract fun start()

    /** 랜선이 연결됐는가. 새로 연결되면 속도에 맞춰 칩을 설정한다. 주기적으로 부른다. */
    abstract fun linkUp(): Boolean

    /** 프레임 앞에 붙는 칩별 머리말. */
    protected abstract fun header(length: Int): ByteArray
    protected abstract fun split(data: ByteArray, length: Int, frame: (Int, Int) -> Unit)

    open fun send(frame: ByteArray) {
        val out = pack(frame)
        val n = io.write(out)
        if (n != out.size) throw OryxLanError("send failed: $n")
    }

    protected open fun pack(frame: ByteArray): ByteArray {
        var size = maxOf(frame.size, 60)
        val head = header(size).size
        // 최대 패킷의 배수로 끝나면 칩이 전송이 끝난 줄 모른다. 이더넷 채움 바이트로 피한다.
        if ((head + size) % io.maxPacket == 0) size++
        return header(size) + frame.copyOf(size)
    }

    fun receive(timeoutMs: Int): List<ByteArray> {
        val n = io.read(buffer, timeoutMs)
        val frames = ArrayList<ByteArray>()
        if (n > 0) split(buffer, n) { offset, length ->
            if (length in 14..1522 && offset >= 0 && offset + length <= n) {
                frames.add(buffer.copyOfRange(offset, offset + length))
            }
        }
        return frames
    }

    protected fun get(type: Int, request: Int, value: Int, index: Int, size: Int): ByteArray {
        val data = ByteArray(size)
        val n = io.control(type, request, value, index, data)
        if (n != size) throw OryxLanError("read %02x/%04x/%04x failed: %d".format(request, value, index, n))
        return data
    }

    protected fun put(type: Int, request: Int, value: Int, index: Int, data: ByteArray = ByteArray(0)) {
        val n = io.control(type, request, value, index, data)
        if (n != data.size) throw OryxLanError("write %02x/%04x/%04x failed: %d".format(request, value, index, n))
    }

    /** 시간이 지나도 이어서 한다. 그대로 동작하는 제품도 있고, 안 되면 랜선 확인에서 드러난다. */
    protected fun waitUntil(ms: Int = 1000, done: () -> Boolean) {
        val end = System.nanoTime() + ms * 1_000_000L
        while (!done() && System.nanoTime() < end) Thread.sleep(5)
    }

    /** 칩에 주소가 없으면(EEPROM이 빈 값싼 제품) 겹치지 않을 임의 주소를 쓴다. */
    protected fun useMac(address: ByteArray) {
        val valid = address.any { it.toInt() != 0 } && address[0].toInt() and 1 == 0
        mac = if (valid) address.copyOf(6) else ByteArray(6).also {
            java.util.Random().nextBytes(it)
            it[0] = 2
        }
    }

    companion object {
        const val RX_SIZE = 16 * 1024
        const val READ = 0xC0
        const val WRITE = 0x40
    }
}

// ---- Realtek RTL8152 / 8153 / 8156 ----

class OryxRealtek(io: OryxUsbIo) : OryxLanAdapter(io) {
    private enum class Family { R8152, R8153, R8153B, R8156, R8156B }

    private lateinit var family: Family
    private var version = 0
    private val newer get() = family >= Family.R8153B
    private val is8156 get() = family >= Family.R8156

    private fun mem(reg: Int, type: Int, size: Int) = get(READ, 5, reg, type, size)
    private fun r4(reg: Int, type: Int) = mem(reg and 3.inv(), type, 4).le32(0)
    private fun r2(reg: Int, type: Int) = (r4(reg, type) ushr ((reg and 2) * 8)) and 0xffff
    private fun r1(reg: Int, type: Int) = (r4(reg, type) ushr ((reg and 3) * 8)) and 0xff
    private fun w4(reg: Int, type: Int, v: Int) = put(WRITE, 5, reg, type or 0xff, le32(v))
    private fun w2(reg: Int, type: Int, v: Int) {
        val s = reg and 2
        put(WRITE, 5, reg and 3.inv(), type or (0x33 shl s), le32((v and 0xffff) shl (s * 8)))
    }

    private fun w1(reg: Int, type: Int, v: Int) {
        val s = reg and 3
        put(WRITE, 5, reg and 3.inv(), type or (0x11 shl s), le32((v and 0xff) shl (s * 8)))
    }

    private fun set2(reg: Int, type: Int, bits: Int) = w2(reg, type, r2(reg, type) or bits)
    private fun clr2(reg: Int, type: Int, bits: Int) = w2(reg, type, r2(reg, type) and bits.inv())
    private fun set1(reg: Int, type: Int, bits: Int) = w1(reg, type, r1(reg, type) or bits)
    private fun clr1(reg: Int, type: Int, bits: Int) = w1(reg, type, r1(reg, type) and bits.inv())

    private fun phy(addr: Int): Int {
        w2(0xe86c, PLA, addr and 0xf000)
        return r2((addr and 0x0fff) or 0xb000, PLA)
    }

    private fun phy(addr: Int, v: Int) {
        w2(0xe86c, PLA, addr and 0xf000)
        w2((addr and 0x0fff) or 0xb000, PLA, v)
    }

    private fun sram(addr: Int, v: Int) {
        phy(0xa436, addr)
        phy(0xa438, v)
    }

    private fun tolerance(v: Int) = put(WRITE, 5, 0xd490, USB or 0x3f, ByteArray(8) { v.toByte() })

    private fun phySleepOff() {
        phy(0x2010, 0x0310)
        for (i in 0 until 20) {
            Thread.sleep(1)
            if (phy(0xe000) and 0x0100 != 0) break
        }
    }

    private fun reset() {
        w1(0xe813, PLA, 0x10)
        waitUntil { r1(0xe813, PLA) and 0x10 == 0 }
    }

    private fun waitPhy(vararg states: Int): Int {
        var state = 0
        waitUntil(5000) {
            state = phy(0xa420) and 7
            state in states
        }
        return state
    }

    override fun start() {
        version = r2(0xe612, PLA) and 0x7cf0
        family = when (version) {
            0x4c00, 0x4c10 -> Family.R8152
            0x5c00, 0x5c10, 0x5c20, 0x5c30 -> Family.R8153
            0x6000, 0x6010 -> Family.R8153B
            0x7020, 0x7030 -> Family.R8156
            0x7400, 0x7410 -> Family.R8156B
            else -> throw OryxLanUnsupported("Realtek %04x".format(version))
        }
        when {
            family == Family.R8152 -> init8152()
            family == Family.R8153 -> init8153()
            else -> init8153b()
        }
        useMac(mem(if (family == Family.R8152) 0xc000 else 0xd000, PLA, 8))
        if (newer) nicReset8153b() else reset()
        w1(0xe81c, PLA, 0xc0)
        put(WRITE, 5, 0xc000, PLA or 0x3f, mac.copyOf(8))
        w1(0xe81c, PLA, 0)
        coalesce()
        clr2(0xc0b4, PLA, 1)
        set2(0xc0b4, PLA, 1)
        clr2(0xe854, PLA, 0x0040)
        set1(0xe813, PLA, 0x0c)
        clr2(0xe85a, PLA, 0x0008)
        w4(0xcd00, PLA, 0)
        w4(0xcd04, PLA, 0)
        w4(0xc010, PLA, (r4(0xc010, PLA) and 0x05.inv()) or 0x0a)
        // 커널 드라이버가 떠나면서 끈 PHY를 켜고 속도를 다시 맞춘다.
        phy(0xa408, 0x01e1)
        if (family != Family.R8152) phy(0xa412, 0x0300)
        if (is8156) phy(0xa5d4, phy(0xa5d4) or 0x0080)
        phy(0xa400, 0x1200)
    }

    private fun init8152() {
        phySleepOff()
        if (version == 0x4c00) clr2(0xdd92, PLA, 0x0700)
        clr2(0xd800, USB, 0x0100)
        clr2(0xd432, USB, 0x0001)
        set2(0xe84c, PLA, 0x00c0)
        w4(0xe0c0, PLA, (r4(0xe0c0, PLA) and 0x0f0f0f0f.inv()) or 0x07010f07 or 0x4000)
        w2(0xe022, PLA, 0x000f)
        clr2(0xd406, USB, 0x0090)
        nicReset8152()
        w1(0xd40a, USB, 0x03)
        w4(0xd40c, USB, 0x7a120180)
        w4(0xd434, USB, 0x0101)
    }

    private fun teredoOff() {
        if (newer) w1(0xc0bc, PLA, 0xff) else clr2(0xc0bc, PLA, 0x80ff)
        w2(0xe428, PLA, 0x0010)
        w2(0xd2e8, PLA, 0)
        w4(0xd2cc, PLA, 0)
    }

    private fun waitFifo() = waitUntil { r1(0xe84f, PLA) and 2 != 0 }

    private fun nicReset8152() {
        set2(0xe85a, PLA, 0x0008)
        teredoOff()
        w4(0xc010, PLA, r4(0xc010, PLA) and 0x3f.inv())
        reset()
        w1(0xe813, PLA, 0)
        clr1(0xe84f, PLA, 0x80)
        clr2(0xe8de, PLA, 0x4000)
        waitFifo()
        set2(0xe8de, PLA, 0x8000)
        waitFifo()
        clr2(0xe854, PLA, 0x0040)
        set2(0xe610, PLA, 0x0080)
        w4(0xc0a0, PLA, 0x00080002)
        w4(0xc0a4, PLA, if (io.maxPacket >= 512) 0x38 else 0x60)
        w4(0xc0a8, PLA, if (io.maxPacket >= 512) 0x48 else 0x78)
        w4(0xe618, PLA, 0x00400008)
    }

    private fun init8153() {
        phySleepOff()
        tolerance(0)
        waitUntil { r2(0xe004, PLA) and 2 != 0 }
        waitPhy(3, 5)
        clr2(0xb460, USB, 1)
        if (version == 0x5c10) {
            w2(0xb428, USB, (r2(0xb428, USB) and 0x3ffe.inv()) or (96 shl 1))
            set1(0xb41e, USB, 0x03)
        } else if (version == 0x5c20) {
            clr1(0xc0b0, PLA, 0x02)
        }
        if (version == 0x5c20 || version == 0x5c30) {
            if (r2(0xcfc0, USB) == 0) clr1(0xb464, USB, 1) else set1(0xb464, USB, 1)
        }
        set1(0xb466, USB, 1)
        clr2(0xe43c, USB, 1)
        clr2(0xdd92, PLA, 0x0700)
        w1(0xd41a, USB, (if (version == 0x5c10 && io.maxPacket < 1024) 0x04 else 0x0c) or 0x32)
        w2(0xd824, USB, (r2(0xd824, USB) and 0xf800.inv()) or 0xa100)
        w2(0xcbf8, USB, 1)
        clr2(0xd80a, USB, 0x0009)
        clr2(0xd81a, USB, 0x0001)
        tolerance(0xff)
        w2(0xe0c0, PLA, 0x0f87)
        w2(0xe0ca, PLA, 0x8007)
        w2(0xe0cc, PLA, 0x0107)
        w2(0xe0ce, PLA, 0x1939)
        lowPowerLink()
        tolerance(0)
        phySleepOff()
        if (version != 0x5c30) phy(0xbc06, 0x01c0)
        if (version == 0x5c00) phy(0xa432, phy(0xa432) and 0x0040.inv())
        phy(0xa430, phy(0xa430) or 0x8000)
        phy(0xa442, phy(0xa442) or 0x0080)
        phy(0xa430, phy(0xa430) or 0x0001)
        sram(0x8084, 0x0b13)
        set2(0xe84c, PLA, 0x0040)
        sram(0x8012, 0xf70f)
        sram(0x8080, 0x00af)
        sram(0x8082, 0x0208)
        nicReset8152()
        clr2(0xd406, USB, 0x0090)
        lowPowerLink()
        tolerance(0xff)
    }

    private fun lowPowerLink() {
        if (version == 0x5c00 || version == 0x5c10) clr2(0xb460, USB, 1) else set2(0xb460, USB, 1)
    }

    private fun init8153b() {
        if (is8156) {
            clr1(0xd26b, USB, 0x01)
            w2(0xd32a, USB, 0)
            set2(0xcfee, USB, 0x0020)
        }
        if (family == Family.R8156B) set2(0xb460, USB, 0x08)
        phySleepOff()
        clr2(0xcfd8, USB, 1)
        if (version == 0x7410 && r2(0xd3ae, PLA) and 2 != 0 && r2(0xd284, USB) and 0x20 == 0) {
            for (i in 0 until 100) {
                if (r2(0xd284, USB) and 4 != 0) break
                Thread.sleep(1)
            }
        }
        waitUntil { r2(0xe004, PLA) and 2 != 0 }
        if (waitPhy(2, 3, 5) == 2 && is8156) {
            phy(0xa468, phy(0xa468) and 0x0a.inv())
            if (family == Family.R8156B) phy(0xa466, phy(0xa466) and 1.inv())
        }
        val control = phy(0xa400)
        if (control and 0x0800 != 0) phy(0xa400, control and 0x0800.inv())
        waitPhy(3)
        clr2(0xb460, USB, 1)
        w2(0xcbfc, USB, 0x0fff)
        w2(0xd4da, USB, 500)
        clr2(0xd80a, USB, 0x0001)
        clr2(0xd81a, USB, 0x0001)
        clr1(0xd80a, USB, 0x30)
        clr1(0xcfff, USB, 0x01)
        clr1(0xd38c, USB, 0x01)
        clr1(0xd38a, USB, 0x01)
        clr2(0xd398, USB, 0x0100)
        w1(0xe81c, PLA, 0xc0)
        clr2(0xe820, USB, 0x0008)
        w1(0xe81c, PLA, 0)
        if (io.maxPacket >= 1024) set2(0xcfd8, USB, 1)
        if (family == Family.R8156B) {
            clr2(0xc010, PLA, 0x0800)
            set2(0xe854, PLA, 0x0001)
            w2(0xd340, USB, 0x8000 or (600 / 8))
            if (r1(0xdc6b, PLA) and 0x80 == 0) w2(0xd334, USB, (r2(0xd334, USB) or 0x0101) and 0x08.inv())
            set2(0xd4e8, USB, 1)
        }
        val status = r2(0xd398, PLA) or 1
        w2(0xd398, PLA, if (linkUp()) status or 0x8000 else status and 0x8000.inv())
        if (is8156) {
            w2(0xe0c0, PLA, 0x0403)
            w2(0xe0ca, PLA, (r2(0xe0ca, PLA) and 0xff.inv()) or 0x8003)
        } else {
            set2(0xe0ca, USB, 0x8000)
        }
        clr2(0xe0cc, PLA, 0x4000)
        clr2(0xd406, USB, 0x0090)
        if (family == Family.R8156) set1(0xd4b4, USB, 0x02)
        set2(0xe800, USB, 1)
    }

    private fun nicReset8153b() {
        clr2(0xcfd8, USB, 1)
        clr2(0xb460, USB, 1)
        phySleepOff()
        set2(0xe85a, PLA, 0x0008)
        teredoOff()
        w4(0xc010, PLA, r4(0xc010, PLA) and 0x3f.inv())
        reset()
        clr1(0xd4b0, USB, 3)
        set1(0xd4b0, USB, 3)
        clr1(0xe84f, PLA, 0x80)
        clr2(0xe8de, PLA, 0x4000)
        if (!is8156) {
            waitFifo()
            set2(0xe8de, PLA, 0x8000)
            waitFifo()
        }
        clr2(0xc012, PLA, 0x00c0)
        w2(0xc016, PLA, MAX_FRAME)
        w1(0xe615, PLA, 192)
        when (family) {
            Family.R8156 -> { w2(0xc0a6, PLA, 0x0400); w2(0xc0aa, PLA, 0x0800) }
            Family.R8156B -> { w2(0xc0a6, PLA, 0x0200); w2(0xc0aa, PLA, 0x0400) }
            else -> { set2(0xe610, PLA, 0x0080); reset() }
        }
        if (!is8156) {
            w4(0xc0a0, PLA, 0x00080002)
            w2(0xc0a4, PLA, 0x00a0)
            w2(0xc0a8, PLA, 0x0110)
            w4(0xd40c, USB, 0x00010001)
            w4(0xe618, PLA, 0x01000008)
        } else {
            w2(0xc0a2, PLA, (r2(0xc0a2, PLA) and 0xfff.inv()) or 0x08)
            w4(0xd40c, USB, 0x00600400)
            w2(0xe618, PLA, 0x0008)
            if (family == Family.R8156) set2(0xd4b4, USB, 2) else w2(0xe61a, PLA, (MAX_FRAME + 0x100) / 16)
        }
        clr2(0xe0cc, PLA, 0x4000)
        if (is8156) clr2(0xd32a, USB, 0x300)
        phy(0xa430, phy(0xa430) or 0x0004)
        if (is8156) set2(0xb460, USB, 1)
        if (io.maxPacket >= 1024) set2(0xcfd8, USB, 1)
    }

    /** 여러 프레임을 묶어 보내는 크기를 우리가 읽는 크기 안으로 맞춘다. */
    private fun coalesce() {
        val room = RX_SIZE - (MAX_FRAME + 24 + 8)
        if (family == Family.R8153) {
            val time = when (io.maxPacket) { 1024 -> 85000; 512 -> 250000; else -> 524280 }
            w2(0xd42c, USB, time / 8)
            w2(0xd42e, USB, room / 4)
        } else if (newer) {
            w2(0xd42c, USB, if (is8156) 80 else 158)
            w2(0xd432, USB, 1875)
            w2(0xd42e, USB, room / 8)
            w1(0xd437, USB, 3)
        }
        if (family == Family.R8156B) {
            clr2(0xd4e8, USB, 1)
            Thread.sleep(2)
            set2(0xd4e8, USB, 1)
        }
    }

    override fun linkUp() = r2(0xe908, PLA) and 2 != 0

    override fun header(length: Int) = le32(length or 0xC0000000.toInt()) + ByteArray(4)

    override fun split(data: ByteArray, length: Int, frame: (Int, Int) -> Unit) {
        var at = 0
        while (at + 24 <= length) {
            val size = data.le32(at) and 0x7fff
            at += 24
            frame(at, size - 4)
            at += (size + 7) and 7.inv()
        }
    }

    private companion object {
        const val PLA = 0x0100
        const val USB = 0x0000
        const val MAX_FRAME = 1522
    }
}

// ---- PHY 레지스터(MII)로 속도를 읽는 칩들 ----

abstract class OryxMiiAdapter(io: OryxUsbIo) : OryxLanAdapter(io) {
    private var configured = false

    protected abstract fun phy(reg: Int): Int
    protected abstract fun phy(reg: Int, value: Int)
    protected abstract fun configure(speed: Int, fullDuplex: Boolean)

    protected fun negotiate(gigabit: Boolean) {
        phy(4, 0x01e1)
        if (gigabit) phy(9, 0x0300)
        phy(0, 0x1200)
    }

    override fun linkUp(): Boolean {
        phy(1) // 끊겼던 적이 있으면 한 번은 0으로 읽힌다.
        val up = phy(1) and 0x0024 == 0x0024
        if (up && !configured) {
            val common = phy(4) and phy(5)
            val gigabit = if (this is Gigabit) phy(9) and (phy(10) shr 2) else 0
            when {
                gigabit and 0x0300 != 0 -> configure(1000, gigabit and 0x0200 != 0)
                common and 0x0180 != 0 -> configure(100, common and 0x0100 != 0)
                else -> configure(10, common and 0x0040 != 0)
            }
        }
        configured = up
        return up
    }

    interface Gigabit
}

// ---- ASIX AX88179 / 178A / 179A ----

class OryxAx88179(io: OryxUsbIo, private val revision: Int) : OryxMiiAdapter(io), OryxMiiAdapter.Gigabit {
    private fun w1(reg: Int, v: Int) = put(WRITE, MAC, reg, 1, byteArrayOf(v.toByte()))
    private fun w2(reg: Int, v: Int) = put(WRITE, MAC, reg, 2, le16(v))

    override fun phy(reg: Int) = get(READ, PHY, 3, reg, 2).le16(0)
    override fun phy(reg: Int, value: Int) = put(WRITE, PHY, 3, reg, le16(value))

    override fun start() {
        w2(0x26, 0)
        w2(0x26, 0x0020)
        Thread.sleep(250)
        w1(0x33, 0x03)
        Thread.sleep(100)
        // 179A는 178A/179와 같은 프레임 머리말을 쓰게 한다.
        if (revision >= 0x0200) put(WRITE, 0x08, 0, 1, ByteArray(1))
        useMac(get(READ, MAC, 0x10, 6, 6))
        put(WRITE, MAC, 0x10, 6, mac)
        w1(0x55, 0x34)
        w1(0x54, 0x52)
        w1(0x34, 0)
        w1(0x35, 0)
        put(WRITE, MAC, 0x16, 8, ByteArray(8))
        w2(0x0b, 0x0198)
        w1(0x24, 0)
        w2(0x22, 0x0133)
        negotiate(gigabit = true)
    }

    override fun configure(speed: Int, fullDuplex: Boolean) {
        val usb = get(READ, MAC, 0x02, 1, 1)[0].toInt()
        val timer = when {
            speed == 1000 && usb and 4 != 0 -> intArrayOf(7, 0x4f, 0)
            speed == 1000 && usb and 2 != 0 -> intArrayOf(7, 0x20, 3)
            speed == 100 && usb and 6 != 0 -> intArrayOf(7, 0xae, 7)
            else -> intArrayOf(7, 0xcc, 0x4c)
        }
        // 네 번째 값은 묶음 크기(KB). 우리가 읽는 16KB를 넘지 않게 한다.
        val bulk = timer.map { it.toByte() }.toByteArray() + byteArrayOf(0x0c, 0xff.toByte())
        put(WRITE, MAC, 0x2e, 5, bulk)
        w2(0x22, 0x0100 or (if (fullDuplex) 0x02 else 0) or
            when (speed) { 1000 -> 0x09; 100 -> 0x0200; else -> 0 })
    }

    override fun header(length: Int) = le32(length) + ByteArray(4)

    /** 프레임들 뒤에 길이표가 오고, 맨 끝 4바이트가 개수와 표의 위치다. */
    override fun split(data: ByteArray, length: Int, frame: (Int, Int) -> Unit) {
        if (length < 4) return
        val count = data.le16(length - 4)
        val table = data.le16(length - 2)
        var at = 0
        for (i in 0 until count) {
            val entry = table + i * 4
            if (entry + 4 > length - 4) return
            val status = data.le32(entry)
            val size = (status ushr 16) and 0x1fff
            if (size == 0) continue
            if (at + size > table) return
            if (status and 0xE0000000.toInt() == 0) frame(at, size)
            at += (size + 7) and 7.inv()
        }
    }

    private companion object {
        const val MAC = 0x01
        const val PHY = 0x02
    }
}

// ---- ASIX AX88772 / 772A / 772B / 772C ----

/** 공개된 레지스터 정보로 새로 쓴 코드다. */
class OryxAx88772(io: OryxUsbIo, private val kind: Kind) : OryxMiiAdapter(io) {
    enum class Kind { PLAIN, A, B }

    private var address = 0x10

    private fun command(request: Int, value: Int, waitMs: Long = 0) {
        put(WRITE, request, value, 0)
        Thread.sleep(waitMs)
    }

    private fun <T> withPhy(action: () -> T): T {
        put(WRITE, SOFTWARE_MII, 0, 0)
        try {
            return action()
        } finally {
            put(WRITE, HARDWARE_MII, 0, 0)
        }
    }

    override fun phy(reg: Int) = withPhy { get(READ, 0x07, address, reg, 2).le16(0) }
    override fun phy(reg: Int, value: Int) = withPhy { put(WRITE, 0x08, address, reg, le16(value)) }

    override fun start() {
        command(GPIO, if (kind == Kind.PLAIN) 0xb0 else 0x80, 70)
        address = get(READ, 0x19, 0, 0, 2)[1].toInt() and 0x1f
        val embedded = address == 0x10
        if (kind == Kind.PLAIN) {
            command(PHY_SELECT, if (embedded) 1 else 0, 20)
            command(RESET, 0x48, 260)
            if (embedded) command(RESET, 0x28, 260)
        } else {
            command(PHY_SELECT, if (embedded) 0x15 else 0x14, 40)
            command(RESET, 0x60, 260)
            command(RESET, 0x20, 1000)
            command(RESET, 0x00, 40)
            command(RESET, 0x20, 40)
        }
        command(RX_CONTROL, 0)
        useMac(
            if (kind == Kind.B) (4..6).map { get(READ, 0x0b, it, 0, 2) }.reduce { a, b -> a + b }
            else get(READ, 0x13, 0, 0, 6)
        )
        put(WRITE, 0x14, 0, 0, mac)
        put(WRITE, 0x12, 0x0c15, 0x12)
        if (kind == Kind.B) put(WRITE, 0x2a, 0x8300, 0x83d7) // 묶음 8KB
        command(RX_CONTROL, if (kind == Kind.B) 0x0198 else 0x0298)
        negotiate(gigabit = false)
    }

    override fun configure(speed: Int, fullDuplex: Boolean) =
        command(MEDIUM, 0x0104 or (if (speed == 100) 0x0200 else 0) or (if (fullDuplex) 0x02 else 0))

    override fun header(length: Int) = le16(length) + le16(length.inv())

    override fun split(data: ByteArray, length: Int, frame: (Int, Int) -> Unit) {
        var at = 0
        while (at + 4 <= length) {
            val size = data.le16(at) and 0x07ff
            if (size != data.le16(at + 2).inv() and 0x07ff) return
            frame(at + 4, size)
            at += 4 + ((size + 1) and 1.inv())
        }
    }

    private companion object {
        const val SOFTWARE_MII = 0x06
        const val HARDWARE_MII = 0x0a
        const val RX_CONTROL = 0x10
        const val MEDIUM = 0x1b
        const val GPIO = 0x1f
        const val RESET = 0x20
        const val PHY_SELECT = 0x22
    }
}

// ---- SMSC·Microchip(32비트 레지스터) ----

abstract class OryxMicrochip(io: OryxUsbIo, private val mii: Int) : OryxMiiAdapter(io) {
    protected fun r(reg: Int) = get(READ, 0xA1, 0, reg, 4).le32(0)
    protected fun w(reg: Int, v: Int) = put(WRITE, 0xA0, 0, reg, le32(v))
    protected fun set(reg: Int, bits: Int) = w(reg, r(reg) or bits)
    protected fun pulse(reg: Int, bits: Int) {
        w(reg, bits)
        waitUntil { r(reg) and bits == 0 }
    }

    private fun ready() = waitUntil { r(mii) and 1 == 0 }

    override fun phy(reg: Int): Int {
        ready()
        w(mii, (1 shl 11) or (reg shl 6) or 1)
        ready()
        return r(mii + 4) and 0xffff
    }

    override fun phy(reg: Int, value: Int) {
        ready()
        w(mii + 4, value)
        w(mii, (1 shl 11) or (reg shl 6) or 3)
        ready()
    }

    protected fun resetPhy() {
        phy(0, 0x8000)
        waitUntil { phy(0) and 0x8000 == 0 }
    }
}

/** LAN9500 / 9505 / 9512 / 9514 / 9730 등 100메가. */
class OryxLan95xx(io: OryxUsbIo) : OryxMicrochip(io, 0x114) {
    override fun start() {
        useMac(le32(r(0x108)) + le32(r(0x104)).copyOf(2))
        pulse(0x14, 0x08)
        pulse(0x20, 0x10)
        w(0x108, mac.le32(0))
        w(0x104, mac.le16(4))
        set(0x14, 0x1000)
        w(0x38, RX_SIZE / io.maxPacket)
        w(0x6c, 0x2000)
        w(0x14, (r(0x14) and 0x0600.inv()) or 0x0422) // 여러 프레임 묶기, 프레임 앞 2바이트 띄움
        w(0x08, -1)
        set(0x24, 0x01110000)
        w(0x11c, 0)
        w(0x2c, 0x00F830A1)
        w(0x120, 0x8100)
        w(0x130, 0)
        resetPhy()
        set(0x100, 0x08)
        w(0x10, 0x04)
        set(0x100, 0x04)
        negotiate(gigabit = false)
    }

    override fun configure(speed: Int, fullDuplex: Boolean) {
        val control = r(0x100) and 0x00900000.inv()
        w(0x100, control or if (fullDuplex) 0x00100000 else 0x00800000)
        w(0x2c, if (fullDuplex) 0x00F830A0 else 0x00F830AF)
    }

    override fun header(length: Int) = le32(length or 0x3000) + le32(length)

    override fun split(data: ByteArray, length: Int, frame: (Int, Int) -> Unit) {
        var at = 0
        while (at + 6 <= length) {
            val status = data.le32(at)
            val size = (status ushr 16) and 0x3fff
            if (status and 0x8000 == 0) frame(at + 6, size - 4)
            at = (at + 6 + size + 3) and 3.inv()
        }
    }
}

/** LAN7800 / 7850 기가. */
class OryxLan78xx(io: OryxUsbIo) : OryxMicrochip(io, 0x120), OryxMiiAdapter.Gigabit {
    override fun start() {
        val id = r(0) ushr 16
        if (id != 0x7800 && id != 0x7850) throw OryxLanUnsupported("LAN%04x".format(id))
        useMac(le32(r(0x11c)) + le32(r(0x118)).copyOf(2))
        pulse(0x10, 0x02)
        w(0x11c, mac.le32(0))
        w(0x118, mac.le16(4))
        w(0x404, mac.le32(0))
        w(0x400, mac.le16(4) or 0x80000000.toInt())
        set(0x80, 0x40)
        w(0x90, 12 * 1024 / io.maxPacket)
        w(0x94, 0x0800)
        set(0x10, 0x10)
        set(0x80, 0x20)
        w(0xc8, 23)
        w(0xcc, 23)
        w(0x0c, -1)
        w(0x10c, 0)
        w(0xd0, 0)
        w(0xb0, (r(0xb0) and 0x7800.inv()) or 0x0402)
        pulse(0x14, 0x10)
        set(0x100, 0x1800)
        set(0x108, 0x01)
        set(0xc4, 0x80000000.toInt())
        w(0x104, (r(0x104) and 0x3FFF0001.inv()) or (1522 shl 16))
        resetPhy()
        phy(31, 1)
        phy(19, phy(19) and 0x000c.inv())
        phy(31, 0)
        set(0x104, 0x01)
        set(0xc0, 0x80000000.toInt())
        negotiate(gigabit = true)
    }

    override fun configure(speed: Int, fullDuplex: Boolean) {
        w(0x10c, 0)
        w(0xd0, when (io.maxPacket) { 1024 -> 0x817; 512 -> 0x211; else -> 0 })
    }

    override fun header(length: Int) = le32(length or 0x00400000) + ByteArray(4)

    override fun split(data: ByteArray, length: Int, frame: (Int, Int) -> Unit) {
        var at = 0
        while (at + 10 <= length) {
            val status = data.le32(at)
            val size = status and 0x3fff
            if (status and 0x00400000 == 0) frame(at + 10, size - 4)
            at = (at + 10 + size + 3) and 3.inv()
        }
    }
}

// ---- Davicom DM9601 / CoreChip SR9700(값싼 USB 1.1 제품) ----

class OryxDm9601(io: OryxUsbIo) : OryxLanAdapter(io) {
    private fun r(reg: Int) = get(READ, 0, 0, reg, 1)[0].toInt() and 0xff
    private fun w(reg: Int, v: Int) = put(WRITE, 3, v, reg)

    override fun start() {
        w(0x00, r(0x00) and 0x80.inv())
        w(0x00, r(0x00) or 0x01)
        waitUntil { r(0x00) and 1 == 0 }
        Thread.sleep(10)
        useMac(get(READ, 0, 0, 0x10, 6))
        put(WRITE, 1, 0, 0x10, mac)
        w(0x00, r(0x00) and 0x06.inv())
        w(0x05, (r(0x05) or 0x30) and 0x0a.inv())
        w(0x1e, r(0x1e) or 0x01)
        w(0x1f, r(0x1f) and 0x01.inv())
        w(0x05, r(0x05) or 0x01)
    }

    override fun linkUp() = r(0x01) and 0x40 != 0
    override fun header(length: Int) = le16(length)

    override fun split(data: ByteArray, length: Int, frame: (Int, Int) -> Unit) {
        var at = 0
        while (at + 3 <= length) {
            val size = data.le16(at + 1)
            if (data[at].toInt() and 0xbf == 0) frame(at + 3, size - 4)
            at += 3 + size
        }
    }
}

// ---- 표준 방식(CDC): 칩을 몰라도 된다 ----

/** ECM: 프레임을 그대로 주고받는다. */
class OryxCdcEcm(io: OryxUsbIo, private val control: Int, address: ByteArray) : OryxLanAdapter(io) {
    init {
        useMac(address)
    }

    override fun start() = cdcFilter(io, control)
    override fun linkUp() = true
    override fun header(length: Int) = ByteArray(0)
    override fun split(data: ByteArray, length: Int, frame: (Int, Int) -> Unit) = frame(0, length)
}

/** NCM: 여러 프레임을 한 덩어리(NTB)로 묶는다. */
class OryxCdcNcm(
    io: OryxUsbIo,
    private val control: Int,
    address: ByteArray,
    private val openData: () -> Unit,
) : OryxLanAdapter(io) {
    private var sequence = 0
    private var divisor = 4
    private var remainder = 0

    init {
        useMac(address)
    }

    override fun start() {
        val parameters = get(0xA1, 0x80, 0, control, 28)
        divisor = parameters.le16(20).coerceIn(4, 1024)
        remainder = parameters.le16(22) % divisor
        if (parameters.le16(2) and 2 != 0) io.control(0x21, 0x84, 0, control, ByteArray(0))
        if (parameters.le32(4) > RX_SIZE) put(0x21, 0x86, 0, control, le32(RX_SIZE))
        openData()
        cdcFilter(io, control)
    }

    override fun linkUp() = true
    override fun header(length: Int) = ByteArray(0)

    override fun pack(frame: ByteArray): ByteArray {
        var at = 28
        while (at % divisor != remainder) at++
        var size = maxOf(frame.size, 60)
        if ((at + size) % io.maxPacket == 0) size++
        val head = le32(0x484d434e) + le16(12) + le16(sequence++) + le16(at + size) + le16(12) +
            le32(0x304d434e) + le16(16) + le16(0) + le16(at) + le16(size) + le32(0)
        return head.copyOf(at) + frame.copyOf(size)
    }

    override fun split(data: ByteArray, length: Int, frame: (Int, Int) -> Unit) {
        if (length < 12 || data.le32(0) != 0x484d434e) return
        var table = data.le16(10)
        // 표가 자기 자신을 가리켜도 끝나게 횟수를 정해 둔다.
        for (tables in 0 until 32) {
            if (table < 12 || table + 8 > length) return
            // 끝이 '1'인 표는 이더넷 CRC가 붙어 있다.
            val crc = when (data.le32(table)) { 0x304d434e -> 0; 0x314d434e -> 4; else -> return }
            val end = minOf(table + data.le16(table + 4), length)
            var entry = table + 8
            while (entry + 4 <= end) {
                val size = data.le16(entry + 2)
                if (data.le16(entry) == 0 || size == 0) break
                frame(data.le16(entry), size - crc)
                entry += 4
            }
            table = data.le16(table + 6)
        }
    }
}

/** 내 주소와 브로드캐스트만 받는다. 없어도 되는 명령이라 거절해도 넘어간다. */
private fun cdcFilter(io: OryxUsbIo, control: Int) {
    io.control(0x21, 0x43, 0x000c, control, ByteArray(0))
}

// ---- 어댑터 고르기 ----

object OryxLanChips {
    private val realtek = setOf(
        0x0bda8050, 0x0bda8053, 0x0bda8152, 0x0bda8153, 0x0bda8155, 0x0bda8156, 0x0bda8157,
        0x13b10041, 0x2001b301, 0x056e4017, 0x17ef7205, 0x17ef720c, 0x17ef3069, 0x17ef3082, 0x17ef720a,
        0x17ef3054, 0x17ef3062, 0x17efa387, 0x17efa359, 0x045e07ab, 0x045e07c6, 0x045e0c5e, 0x095509ff,
        0x04e8a101, 0x23570601, 0x23570602,
    )
    private val ax88179 = setOf(
        0x0b95178a, 0x0b951790, 0x050d0128, 0x20014a00, 0x17ef304b, 0x0df60072,
    )
    private val ax88772 = mapOf(
        0x05ac1402 to OryxAx88772.Kind.PLAIN, 0x0b957720 to OryxAx88772.Kind.PLAIN,
        0x20013c05 to OryxAx88772.Kind.PLAIN, 0x15577720 to OryxAx88772.Kind.PLAIN,
        0x0b95772a to OryxAx88772.Kind.A, 0x13b10018 to OryxAx88772.Kind.A,
        0x0b95772b to OryxAx88772.Kind.B, 0x0b957e2b to OryxAx88772.Kind.B,
        0x20011a02 to OryxAx88772.Kind.B, 0x17ef7203 to OryxAx88772.Kind.B,
    )
    private val lan78xx = setOf(0x04247800, 0x04247850)
    private val lan95xx = setOf(
        0x04249500, 0x04249505, 0x04249530, 0x04249730, 0x04249e00, 0x04249e01, 0x04249e08, 0x0424ec00,
    )
    private val dm9601 = setOf(0x0a469601, 0x0a460268, 0x07aa9601, 0x0fe68101, 0x0fe69700)

    /** 이름표만 바꾼 제품이 많아, 목록에 없어도 이름이 랜 어댑터면 써 본다. */
    fun isLan(id: Int, name: String): Boolean =
        id in realtek || id in ax88179 || id in ax88772 || id in lan78xx || id in lan95xx || id in dm9601 ||
            Regex("\\b(lan|ethernet|gbe|rtl81\\d+|ax88\\d+)", RegexOption.IGNORE_CASE).containsMatchIn(name)

    /** 칩 전용 드라이버. 목록에 없으면 가장 흔한 Realtek인지 칩에 물어본다. */
    fun vendorAdapter(id: Int, revision: Int, io: OryxUsbIo): OryxLanAdapter = when (id) {
        in ax88179 -> OryxAx88179(io, revision)
        in ax88772 -> OryxAx88772(io, ax88772.getValue(id))
        in lan78xx -> OryxLan78xx(io)
        in lan95xx -> OryxLan95xx(io)
        in dm9601 -> OryxDm9601(io)
        else -> OryxRealtek(io)
    }
}

fun ByteArray.le16(at: Int) = (this[at].toInt() and 255) or ((this[at + 1].toInt() and 255) shl 8)
fun ByteArray.le32(at: Int) = le16(at) or (le16(at + 2) shl 16)
fun le16(v: Int) = byteArrayOf(v.toByte(), (v shr 8).toByte())
fun le32(v: Int) = le16(v) + le16(v shr 16)
