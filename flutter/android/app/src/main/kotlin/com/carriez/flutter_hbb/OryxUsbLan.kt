package com.carriez.flutter_hbb

import android.app.Activity
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.hardware.usb.UsbConfiguration
import android.hardware.usb.UsbConstants
import android.hardware.usb.UsbDevice
import android.hardware.usb.UsbDeviceConnection
import android.hardware.usb.UsbInterface
import android.hardware.usb.UsbManager
import android.os.Build
import android.os.PowerManager
import android.os.SystemClock
import android.util.Log
import ffi.FFI
import org.json.JSONObject
import kotlin.concurrent.thread

/**
 * Oryx Tunnel: USB 랜 어댑터를 앱이 직접 쓴다. 현장 작업자는 꽂고 허용만 누르면 된다.
 *
 * 안드로이드는 주소를 나눠 주는 공유기가 없는 랜(PLC에 바로 꽂은 선)을 통신망으로 쳐 주지 않는다.
 * 그런 어댑터를 넘겨받아 프레임을 Rust(src/oryx_usb_lan.rs)와 주고받는다. 주소를 받은 랜은 건드리지 않는다.
 */
object OryxUsbLan {
    private const val TAG = "OryxUsbLan"
    private const val ACTION_PERMISSION = "com.oryxdatasafe.tunnel.USB_PERMISSION"

    /** 공유기에서 주소를 받는 랜인지 기다려 보는 시간. */
    private const val DHCP_WAIT_MS = 7000L
    private const val LINK_LOST_MS = 10000L
    private const val UI_GONE_MS = 15000L

    @Volatile private var state = ""
    @Volatile private var detail = ""
    @Volatile private var serviceOn = false
    @Volatile private var lastUi = 0L
    private var worker: Worker? = null
    private var seenDevice = ""
    private var seenAt = 0L
    private var asked = false
    private var receiver: BroadcastReceiver? = null

    /** 상태: 빈 문자열(어댑터 없음), permission, starting, nocable, ready, failed. */
    fun json(): JSONObject = JSONObject().put("state", state).put("detail", detail)

    fun setService(context: Context, on: Boolean) {
        serviceOn = on
        if (on) refresh(context)
    }

    /** 화면이 주기적으로 부른다. */
    fun refreshFromUi(activity: Context) {
        lastUi = SystemClock.elapsedRealtime()
        refresh(activity)
    }

    @Synchronized
    fun askAgain(context: Context) {
        asked = false
        seenAt = 0
        refresh(context)
    }

    @Synchronized
    private fun refresh(context: Context) {
        val app = context.applicationContext
        listen(app)
        val usb = app.getSystemService(Context.USB_SERVICE) as? UsbManager ?: return
        val device = usb.deviceList.values.firstOrNull { isLan(it) }
        if (device == null) {
            worker?.quit()
            worker = null
            seenDevice = ""
            state = ""
            return
        }
        if (worker?.device?.deviceName == device.deviceName && worker?.isAlive == true) return
        val now = SystemClock.elapsedRealtime()
        if (seenDevice != device.deviceName) {
            seenDevice = device.deviceName
            seenAt = now
            asked = false
        }
        if (OryxTunnel.hasWiredAddress(app)) {
            state = ""
            return
        }
        if (!usb.hasPermission(device)) {
            state = "permission"
            // 꽂을 때 안드로이드가 먼저 묻는 창이 떠 있으면(화면이 초점을 잃는다) 겹쳐 묻지 않는다.
            if (!asked && now - seenAt > 2000 && (context as? Activity)?.hasWindowFocus() == true) {
                asked = true
                val flags = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) PendingIntent.FLAG_MUTABLE else 0
                val answer = Intent(ACTION_PERMISSION).setPackage(app.packageName)
                usb.requestPermission(device, PendingIntent.getBroadcast(app, 0, answer, flags))
            }
            return
        }
        state = "starting"
        if (now - seenAt < DHCP_WAIT_MS) {
            android.os.Handler(app.mainLooper).postDelayed({ refresh(app) }, DHCP_WAIT_MS - (now - seenAt) + 50)
            return
        }
        worker?.quit()
        worker = Worker(app, usb, device).also { it.start() }
    }

    private fun isLan(device: UsbDevice): Boolean {
        val id = (device.vendorId shl 16) or device.productId
        return OryxLanChips.isLan(id, device.productName ?: "") ||
            (0 until device.interfaceCount).any { isCdc(device.getInterface(it)) }
    }

    private fun isCdc(face: UsbInterface) =
        face.interfaceClass == UsbConstants.USB_CLASS_COMM && face.interfaceSubclass in intArrayOf(ECM, NCM)

    private fun listen(app: Context) {
        if (receiver != null) return
        val r = object : BroadcastReceiver() {
            override fun onReceive(context: Context, intent: Intent) = refresh(app)
        }
        val filter = IntentFilter(ACTION_PERMISSION).apply {
            addAction(UsbManager.ACTION_USB_DEVICE_ATTACHED)
            addAction(UsbManager.ACTION_USB_DEVICE_DETACHED)
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            app.registerReceiver(r, filter, Context.RECEIVER_NOT_EXPORTED)
        } else {
            app.registerReceiver(r, filter)
        }
        receiver = r
    }

    private const val ECM = 6
    private const val NCM = 13

    private class Worker(context: Context, private val usb: UsbManager, val device: UsbDevice) :
        Thread("oryx-usb-lan") {
        @Volatile private var stopped = false
        private val wakeLock = (context.getSystemService(Context.POWER_SERVICE) as PowerManager)
            .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "oryx:usblan")
            .apply { setReferenceCounted(false) }
        private lateinit var connection: UsbDeviceConnection
        private val claimed = ArrayList<UsbInterface>()

        fun quit() {
            stopped = true
        }

        private fun wanted() =
            !stopped && (serviceOn || SystemClock.elapsedRealtime() - lastUi < UI_GONE_MS)

        private fun show(newState: String, newDetail: String = "") {
            if (stopped) return
            OryxUsbLan.state = newState
            OryxUsbLan.detail = newDetail
        }

        override fun run() {
            while (wanted()) {
                try {
                    session()
                } catch (e: Exception) {
                    Log.e(TAG, "USB LAN stopped", e)
                    show("failed", e.message ?: e.toString())
                }
                var waited = 0
                while (wanted() && waited++ < 15) sleep(200)
            }
        }

        private fun session() {
            connection = usb.openDevice(device) ?: throw OryxLanError("cannot open the adapter")
            var alive = true
            var up = false
            val threads = ArrayList<Thread>()
            wakeLock.acquire()
            try {
                val lan = open()
                Log.i(TAG, "${lan.javaClass.simpleName} ${lan.mac.joinToString(":") { "%02x".format(it) }}")
                var lastLink = 0L
                while (wanted()) {
                    val now = SystemClock.elapsedRealtime()
                    if (lan.linkUp()) {
                        lastLink = now
                        if (!up) {
                            up = true
                            FFI.oryxLanStart(lan.mac)
                            if (threads.isEmpty()) {
                                threads += thread { while (alive) receive(lan) }
                                threads += thread { while (alive) send(lan) }
                            }
                        }
                        show("ready", device.productName ?: "")
                    } else {
                        show("nocable")
                        // 잠깐 빠졌다 꽂힌 정도로는 터널을 끊지 않는다.
                        if (up && now - lastLink > LINK_LOST_MS) {
                            up = false
                            FFI.oryxLanStop()
                        }
                    }
                    sleep(if (up) 1000 else 200)
                }
            } finally {
                alive = false
                FFI.oryxLanStop()
                threads.forEach { it.join() }
                release()
                connection.close()
                wakeLock.release()
            }
        }

        private fun receive(lan: OryxLanAdapter) {
            val started = SystemClock.elapsedRealtime()
            val frames = try {
                lan.receive(500)
            } catch (e: Exception) {
                Log.e(TAG, "receive", e)
                emptyList()
            }
            frames.forEach { FFI.oryxLanInput(it) }
            // 오류는 기다리지 않고 바로 돌아온다. 헛돌지 않게 한다.
            if (frames.isEmpty() && SystemClock.elapsedRealtime() - started < 5) sleep(5)
        }

        private fun send(lan: OryxLanAdapter) {
            val frame = FFI.oryxLanOutput(300)
            if (frame == null) return sleep(1)
            try {
                lan.send(frame)
            } catch (e: Exception) {
                Log.e(TAG, "send", e)
                sleep(50)
            }
        }

        // ---- 어댑터 열기 ----

        private fun open(): OryxLanAdapter {
            val configs = (0 until device.configurationCount).map { device.getConfiguration(it) }
            val current = ByteArray(1)
            connection.controlTransfer(0x80, 8, 0, 0, current, 1, 1000)
            val active = configs.firstOrNull { it.id == current[0].toInt() } ?: configs[0]
            val standard = configs.firstOrNull { cdc(it) != null }
            val face = faces(active).firstOrNull { hasBulk(it) && it.interfaceClass != UsbConstants.USB_CLASS_CDC_DATA }
            if (face != null) {
                try {
                    claim(face)
                    val id = (device.vendorId shl 16) or device.productId
                    val lan = OryxLanChips.vendorAdapter(id, connection.rawDescriptors.le16(12), Io(face))
                    lan.start()
                    return lan
                } catch (e: Exception) {
                    if (standard == null) throw e
                    Log.w(TAG, "no driver for this chip, using the standard mode", e)
                    release()
                }
            }
            if (standard == null) throw OryxLanError("this adapter is not supported")
            if (standard.id != active.id) {
                val error = FFI.oryxUsbConfigure(connection.fileDescriptor, active.interfaceCount, standard.id)
                if (error != 0) throw OryxLanError("cannot switch the adapter mode ($error)")
                sleep(200)
            }
            return openCdc(standard)
        }

        private fun openCdc(config: UsbConfiguration): OryxLanAdapter {
            val control = cdc(config) ?: throw OryxLanError("this adapter is not supported")
            val data = faces(config).firstOrNull { it.interfaceClass == UsbConstants.USB_CLASS_CDC_DATA && hasBulk(it) }
                ?: throw OryxLanError("this adapter has no data channel")
            claim(control)
            claim(data)
            val mac = macFromDescriptors()
            val io = Io(data)
            if (control.interfaceSubclass == NCM) {
                return OryxCdcNcm(io, control.id, mac) { connection.setInterface(data) }.also { it.start() }
            }
            connection.setInterface(data)
            return OryxCdcEcm(io, control.id, mac).also { it.start() }
        }

        private fun faces(config: UsbConfiguration) =
            (0 until config.interfaceCount).map { config.getInterface(it) }

        private fun cdc(config: UsbConfiguration) = faces(config).firstOrNull { isCdc(it) }

        private fun bulk(face: UsbInterface, direction: Int) =
            (0 until face.endpointCount).map { face.getEndpoint(it) }
                .firstOrNull { it.type == UsbConstants.USB_ENDPOINT_XFER_BULK && it.direction == direction }

        private fun hasBulk(face: UsbInterface) =
            bulk(face, UsbConstants.USB_DIR_IN) != null && bulk(face, UsbConstants.USB_DIR_OUT) != null

        private fun claim(face: UsbInterface) {
            if (!connection.claimInterface(face, true)) throw OryxLanError("cannot take over the adapter")
            claimed.add(face)
        }

        private fun release() {
            claimed.forEach { connection.releaseInterface(it) }
            claimed.clear()
        }

        /** CDC 이더넷 설명자(24 0F)가 가리키는 문자열이 MAC이다. */
        private fun macFromDescriptors(): ByteArray {
            val all = connection.rawDescriptors
            var at = 0
            while (at + 3 < all.size && all[at] > 0) {
                if (all[at + 1].toInt() == 0x24 && all[at + 2].toInt() == 0x0f) {
                    val text = ByteArray(255)
                    val index = 0x0300 or (all[at + 3].toInt() and 255)
                    val n = connection.controlTransfer(0x80, 6, index, 0x0409, text, text.size, 1000)
                    val hex = if (n > 2) String(text, 2, n - 2, Charsets.UTF_16LE) else ""
                    if (Regex("[0-9A-Fa-f]{12}").matches(hex)) {
                        return ByteArray(6) { hex.substring(it * 2, it * 2 + 2).toInt(16).toByte() }
                    }
                }
                at += all[at]
            }
            return ByteArray(6)
        }

        private inner class Io(face: UsbInterface) : OryxUsbIo {
            private val input = bulk(face, UsbConstants.USB_DIR_IN)!!
            private val output = bulk(face, UsbConstants.USB_DIR_OUT)!!
            override val maxPacket = output.maxPacketSize

            override fun control(type: Int, request: Int, value: Int, index: Int, data: ByteArray) =
                connection.controlTransfer(type, request, value, index, data, data.size, 1000)

            override fun read(buffer: ByteArray, timeoutMs: Int) =
                connection.bulkTransfer(input, buffer, buffer.size, timeoutMs)

            override fun write(data: ByteArray) = connection.bulkTransfer(output, data, data.size, 1000)
        }
    }
}
