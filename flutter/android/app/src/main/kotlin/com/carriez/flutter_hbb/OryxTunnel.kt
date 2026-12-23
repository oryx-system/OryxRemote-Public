package com.carriez.flutter_hbb

import android.content.Context
import android.content.Intent
import android.net.ConnectivityManager
import android.net.LinkProperties
import android.net.Network
import android.net.NetworkCapabilities
import android.net.NetworkRequest
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.ParcelFileDescriptor
import android.provider.Settings
import android.util.Log
import androidx.annotation.RequiresApi
import ffi.FFI
import io.flutter.plugin.common.MethodChannel
import org.json.JSONArray
import org.json.JSONObject
import java.net.ConnectException
import java.net.Inet4Address
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.Socket
import kotlin.concurrent.thread

/**
 * Oryx: 휴대폰을 거치는 장비 터널. Rust 쪽은 src/oryx_android.rs.
 *
 * 장비로 붙는 소켓을 현장망(와이파이·USB 랜)에 묶는 일은 두 앱이 같이 쓴다.
 * 터널 전용 앱(Oryx Tunnel)은 여기에 더해 LTE와 현장망을 함께 켜 두고, 현장망에 인터넷이 없으면
 * 서버 통신을 인터넷이 되는 망으로 보낸다.
 */
object OryxTunnel {
    private const val TAG = "OryxTunnel"
    private const val TUNNEL_APP_ID = "com.oryxdatasafe.tunnel"
    private const val TEST_TIMEOUT_MS = 3000

    private val callbacks = mutableListOf<ConnectivityManager.NetworkCallback>()

    fun isTunnelApp(context: Context) = context.packageName == TUNNEL_APP_ID

    fun appLabel(context: Context): String =
        context.applicationInfo.loadLabel(context.packageManager).toString()

    /** 화면 공유 동의 없이 서비스를 켠다(터널은 화면을 쓰지 않는다). */
    fun startService(context: Context) {
        val intent = Intent(context, MainService::class.java).apply {
            action = ACT_INIT_MEDIA_PROJECTION_AND_SERVICE
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            context.startForegroundService(intent)
        } else {
            context.startService(intent)
        }
    }

    /** Rust가 묻는 이름: `oryx_is_tunnel_app`, `oryx_bind_socket:<fd>:<IPv4>`. */
    fun getByName(context: Context, name: String): String {
        if (name == "oryx_is_tunnel_app") return if (isTunnelApp(context)) "Y" else "N"
        val parts = name.split(":")
        if (parts.size != 3 || parts[0] != "oryx_bind_socket") return ""
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.M) return ""
        return try {
            val target = InetAddress.getByName(parts[2]) as Inet4Address
            val site = siteNetworkFor(manager(context), target) ?: return ""
            ParcelFileDescriptor.fromFd(parts[1].toInt()).use {
                site.network.bindSocket(it.fileDescriptor)
            }
            site.kind
        } catch (e: Exception) {
            Log.e(TAG, "failed to bind the tunnel socket", e)
            ""
        }
    }

    fun handleCall(context: Context, method: String, args: Any?, result: MethodChannel.Result) {
        when (method) {
            "oryx_tunnel_networks" -> {
                OryxUsbLan.refreshFromUi(context)
                result.success(networksJson(context))
            }
            "oryx_tunnel_usb" -> {
                OryxUsbLan.askAgain(context)
                result.success(true)
            }
            "oryx_tunnel_test" -> {
                val map = args as? Map<*, *>
                val host = map?.get("host") as? String ?: ""
                val port = map?.get("port") as? Int ?: 0
                val main = Handler(Looper.getMainLooper())
                thread {
                    val answer = test(context, host, port)
                    main.post { result.success(answer) }
                }
            }
            "oryx_tunnel_settings" -> {
                context.startActivity(
                    Intent(Settings.ACTION_WIRELESS_SETTINGS).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                )
                result.success(true)
            }
            else -> result.notImplemented()
        }
    }

    // ---- 통신망 고르기 ----

    private class SiteNetwork(val network: Network, val kind: String, val link: LinkProperties)

    private fun manager(context: Context) =
        context.applicationContext.getSystemService(Context.CONNECTIVITY_SERVICE) as ConnectivityManager

    @Suppress("DEPRECATION")
    private fun siteNetworks(cm: ConnectivityManager): List<SiteNetwork> =
        cm.allNetworks.mapNotNull { network ->
            val caps = cm.getNetworkCapabilities(network) ?: return@mapNotNull null
            val link = cm.getLinkProperties(network) ?: return@mapNotNull null
            if (caps.hasTransport(NetworkCapabilities.TRANSPORT_VPN)) return@mapNotNull null
            val kind = when {
                caps.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET) -> "ethernet"
                caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) -> "wifi"
                else -> return@mapNotNull null
            }
            SiteNetwork(network, kind, link)
        }

    /** 공유기나 휴대폰 설정에서 주소를 받은 유선 랜이 있는가. 그러면 안드로이드의 통신망을 그대로 쓴다. */
    fun hasWiredAddress(context: Context): Boolean = siteNetworks(manager(context)).any { site ->
        site.kind == "ethernet" && site.link.linkAddresses.any {
            it.address is Inet4Address && !it.address.isLinkLocalAddress
        }
    }

    /**
     * 장비 주소가 속한 현장망. 같은 대역에 붙은 망이 먼저고(대역이 좁은 쪽, 같으면 USB 랜),
     * 그다음은 그 주소로 가는 길이 있는 망, 사설 주소라면 공유기가 있는 망이다.
     */
    private fun siteNetworkFor(cm: ConnectivityManager, target: Inet4Address): SiteNetwork? {
        val sites = siteNetworks(cm).sortedBy { if (it.kind == "ethernet") 0 else 1 }
        val direct = sites
            .map { site -> site to directPrefix(site.link, target) }
            .filter { it.second > 0 }
            .maxByOrNull { it.second }
        if (direct != null) return direct.first
        return sites.firstOrNull { site ->
            site.link.routes.any { !it.isDefaultRoute && it.matches(target) }
        } ?: if (target.isSiteLocalAddress) {
            sites.firstOrNull { site -> site.link.routes.any { it.isDefaultRoute } }
        } else null
    }

    private fun directPrefix(link: LinkProperties, target: Inet4Address): Int =
        link.linkAddresses
            .filter { it.address is Inet4Address && samePrefix(it.address, target, it.prefixLength) }
            .maxOfOrNull { it.prefixLength } ?: 0

    private fun samePrefix(a: InetAddress, b: InetAddress, prefix: Int): Boolean {
        val x = a.address
        val y = b.address
        for (bit in 0 until prefix) {
            val mask = 0x80 shr (bit % 8)
            if ((x[bit / 8].toInt() xor y[bit / 8].toInt()) and mask != 0) return false
        }
        return true
    }

    // ---- 터널 전용 앱: LTE와 현장망을 함께 유지 ----

    @Synchronized
    fun keepNetworks(context: Context) {
        OryxUsbLan.setService(context, true)
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.M || callbacks.isNotEmpty()) return
        val cm = manager(context)
        // 인터넷이 없는 와이파이·USB 랜도 끊기지 않게 인터넷 조건 없이 요청한다.
        val requests = listOf(
            NetworkRequest.Builder().addTransportType(NetworkCapabilities.TRANSPORT_WIFI).build(),
            NetworkRequest.Builder().addTransportType(NetworkCapabilities.TRANSPORT_ETHERNET).build(),
            NetworkRequest.Builder()
                .addTransportType(NetworkCapabilities.TRANSPORT_CELLULAR)
                .addCapability(NetworkCapabilities.NET_CAPABILITY_INTERNET)
                .build(),
        )
        for (request in requests) {
            val callback = object : ConnectivityManager.NetworkCallback() {
                override fun onAvailable(network: Network) = useInternetNetwork(cm)
                override fun onLost(network: Network) = useInternetNetwork(cm)
                override fun onCapabilitiesChanged(network: Network, caps: NetworkCapabilities) =
                    useInternetNetwork(cm)
            }
            try {
                cm.requestNetwork(request, callback)
                callbacks.add(callback)
            } catch (e: Exception) {
                Log.e(TAG, "failed to request $request", e)
            }
        }
        useInternetNetwork(cm)
    }

    @Synchronized
    fun releaseNetworks(context: Context) {
        OryxUsbLan.setService(context, false)
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.M || callbacks.isEmpty()) return
        val cm = manager(context)
        callbacks.forEach { cm.unregisterNetworkCallback(it) }
        callbacks.clear()
        cm.bindProcessToNetwork(null)
    }

    /**
     * 기본 통신망에 인터넷이 없으면(인터넷 없는 와이파이를 계속 쓰기로 한 경우 등) 앱의 통신을
     * 인터넷이 되는 망에 묶는다. 장비로 가는 소켓은 따로 묶으므로 영향이 없다.
     */
    @RequiresApi(Build.VERSION_CODES.M)
    @Synchronized
    private fun useInternetNetwork(cm: ConnectivityManager) {
        if (callbacks.isEmpty()) return
        val wanted = if (hasInternet(cm, cm.activeNetwork)) null else internetNetwork(cm)
        if (wanted != cm.boundNetworkForProcess) {
            Log.i(TAG, "app traffic uses ${wanted ?: "the default network"}")
            cm.bindProcessToNetwork(wanted)
        }
    }

    @RequiresApi(Build.VERSION_CODES.M)
    private fun hasInternet(cm: ConnectivityManager, network: Network?): Boolean =
        network != null && cm.getNetworkCapabilities(network)
            ?.hasCapability(NetworkCapabilities.NET_CAPABILITY_VALIDATED) == true

    @RequiresApi(Build.VERSION_CODES.M)
    @Suppress("DEPRECATION")
    private fun internetNetwork(cm: ConnectivityManager): Network? =
        cm.allNetworks.firstOrNull { hasInternet(cm, it) }

    // ---- 화면에 보일 정보 ----

    private fun networksJson(context: Context): String {
        val cm = manager(context)
        val sites = JSONArray()
        siteNetworks(cm).forEach { site ->
            val v4 = site.link.linkAddresses.firstOrNull { it.address is Inet4Address }
            sites.put(JSONObject().apply {
                put("kind", site.kind)
                put("address", v4?.let { "${it.address.hostAddress}/${it.prefixLength}" } ?: "")
            })
        }
        var internet = ""
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.M) {
            val network = cm.activeNetwork.takeIf { hasInternet(cm, it) } ?: internetNetwork(cm)
            val caps = network?.let { cm.getNetworkCapabilities(it) }
            internet = when {
                caps == null -> ""
                caps.hasTransport(NetworkCapabilities.TRANSPORT_CELLULAR) -> "cellular"
                caps.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET) -> "ethernet"
                caps.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) -> "wifi"
                else -> "other"
            }
        }
        return JSONObject().put("sites", sites).put("internet", internet)
            .put("usb", OryxUsbLan.json()).toString()
    }

    /** 휴대폰에서 장비로 직접 붙어 본다. 결과: `ok:<망>`, `refused`, `timeout`, `invalid`. */
    private fun test(context: Context, host: String, port: Int): String {
        // 숫자 주소만 받는다. 이름을 넘기면 InetAddress가 DNS를 찾으러 나간다.
        val octets = host.split(".").map { it.toIntOrNull() }
        if (octets.size != 4 || octets.any { it == null || it !in 0..255 } || port !in 1..65535) {
            return "invalid"
        }
        when (val usb = FFI.oryxLanTest("$host:$port")) {
            "" -> {}
            "ok" -> return "ok:ethernet"
            else -> return usb
        }
        return try {
            val target = InetAddress.getByName(host) as Inet4Address
            Socket().use { socket ->
                val site = siteNetworkFor(manager(context), target)
                site?.network?.bindSocket(socket)
                socket.connect(InetSocketAddress(target, port), TEST_TIMEOUT_MS)
                "ok:${site?.kind ?: ""}"
            }
        } catch (e: ConnectException) {
            if (e.message?.contains("ECONNREFUSED") == true) "refused" else "timeout"
        } catch (e: Exception) {
            Log.d(TAG, "test $host:$port failed: $e")
            "timeout"
        }
    }
}
