package com.carriez.flutter_hbb

import android.content.Context
import android.content.Intent
import android.content.pm.PackageInfo
import android.content.pm.PackageManager
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.util.Log
import androidx.core.content.FileProvider
import androidx.core.content.pm.PackageInfoCompat
import io.flutter.plugin.common.MethodCall
import io.flutter.plugin.common.MethodChannel
import org.json.JSONObject
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest

/**
 * Oryx: NAS 자동 업데이트의 안드로이드 쪽(지시서 4-13). Windows는 src/oryx_update.rs가 맡는다.
 *
 * NAS의 `oryx-update-android.json`에서 이 기기 ABI의 APK를 찾아, 설치된 앱보다 versionCode가 크면 받는다.
 * 받은 APK는 크기·SHA-256에 더해 패키지 이름과 서명 인증서가 설치된 앱과 같은지 확인한 뒤에만 설치 화면을 띄운다.
 * 목록은 평문 HTTP로 오므로, 믿을 근거는 APK 서명이다(안드로이드도 서명이 다르면 덮어쓰지 않는다).
 * 일반 휴대폰은 앱이 혼자 설치할 수 없어서 마지막 '설치'는 사람이 누른다.
 */
object OryxApkUpdate {
    private const val TAG = "OryxApkUpdate"

    // src/oryx.rs의 RENDEZVOUS_SERVER, src/oryx_update.rs의 UPDATE_PORT와 같아야 한다.
    // 평문 HTTP 허용은 res/xml/oryx_network_security.xml에 같은 주소로 들어 있다.
    private const val BASE_URL = "http://oryxdatasafe.synology.me:21120"
    private const val MANIFEST = "oryx-update-android.json"
    private const val MAX_MANIFEST = 64 * 1024

    private const val METHOD_CHECK = "oryx_apk_check"
    private const val METHOD_INSTALL = "oryx_apk_install"

    private val main = Handler(Looper.getMainLooper())

    private class Apk(
        val version: String,
        val file: String,
        val size: Long,
        val sha256: String,
        val build: Long
    )

    fun handle(context: Context, call: MethodCall, result: MethodChannel.Result): Boolean {
        when (call.method) {
            METHOD_CHECK -> background(result) {
                try {
                    fetchNewer(context)?.version ?: ""
                } catch (e: Exception) {
                    Log.w(TAG, "check failed: $e")
                    ""
                }
            }
            METHOD_INSTALL -> background(result) {
                try {
                    install(context)
                } catch (e: Exception) {
                    Log.w(TAG, "install failed: $e")
                    e.message ?: e.toString()
                }
            }
            else -> return false
        }
        return true
    }

    private fun background(result: MethodChannel.Result, work: () -> String) {
        Thread {
            val value = work()
            main.post { result.success(value) }
        }.start()
    }

    private fun abi(context: Context): String {
        // 나눠 빌드한 APK는 lib/<arm64|arm|x86_64|x86> 아래에 풀린다.
        return when (File(context.applicationInfo.nativeLibraryDir).name) {
            "arm64" -> "arm64-v8a"
            "arm" -> "armeabi-v7a"
            else -> File(context.applicationInfo.nativeLibraryDir).name
        }
    }

    private fun installedVersionCode(context: Context): Long =
        PackageInfoCompat.getLongVersionCode(context.packageManager.getPackageInfo(context.packageName, 0))

    private fun fetchNewer(context: Context): Apk? {
        val conn = URL("$BASE_URL/$MANIFEST").openConnection() as HttpURLConnection
        conn.connectTimeout = 10_000
        conn.readTimeout = 10_000
        val text = try {
            if (conn.responseCode != HttpURLConnection.HTTP_OK) {
                Log.i(TAG, "manifest -> ${conn.responseCode}")
                return null
            }
            val bytes = conn.inputStream.use { it.readBytes() }
            if (bytes.size > MAX_MANIFEST) throw IllegalStateException("manifest too large")
            String(bytes, Charsets.UTF_8)
        } finally {
            conn.disconnect()
        }
        val json = JSONObject(text)
        val entry = json.getJSONObject("apks").optJSONObject(abi(context)) ?: run {
            Log.i(TAG, "no apk for ${abi(context)}")
            return null
        }
        val apk = Apk(
            json.getString("version"),
            entry.getString("file"),
            entry.getLong("size"),
            entry.getString("sha256").lowercase(),
            entry.getLong("build")
        )
        if (apk.file.isEmpty() || apk.file.contains('/') || apk.file.contains('\\')
            || apk.file.contains("..") || !apk.file.lowercase().endsWith(".apk")
        ) {
            throw IllegalStateException("invalid file name: ${apk.file}")
        }
        if (apk.sha256.length != 64 || !apk.sha256.all { it in '0'..'9' || it in 'a'..'f' }) {
            throw IllegalStateException("invalid sha256")
        }
        val current = installedVersionCode(context)
        Log.i(TAG, "installed $current, NAS ${apk.build} (${apk.version})")
        return if (apk.build > current) apk else null
    }

    private fun sha256(file: File): String {
        val md = MessageDigest.getInstance("SHA-256")
        file.inputStream().use { input ->
            val buf = ByteArray(1 shl 16)
            while (true) {
                val n = input.read(buf)
                if (n < 0) break
                md.update(buf, 0, n)
            }
        }
        return md.digest().joinToString("") { "%02x".format(it) }
    }

    private fun download(context: Context, apk: Apk): File {
        val dir = File(context.cacheDir, "oryx_update").apply { mkdirs() }
        val target = File(dir, apk.file)
        if (target.isFile && target.length() == apk.size && sha256(target) == apk.sha256) return target
        dir.listFiles()?.forEach { it.delete() }
        val part = File(dir, "${apk.file}.part")
        val conn = URL("$BASE_URL/${apk.file}").openConnection() as HttpURLConnection
        conn.connectTimeout = 10_000
        conn.readTimeout = 30_000
        try {
            if (conn.responseCode != HttpURLConnection.HTTP_OK) {
                throw IllegalStateException("${apk.file} -> ${conn.responseCode}")
            }
            var copied = 0L
            conn.inputStream.use { input ->
                part.outputStream().use { out ->
                    val buf = ByteArray(1 shl 16)
                    while (copied <= apk.size) {
                        val n = input.read(buf)
                        if (n < 0) break
                        out.write(buf, 0, n)
                        copied += n
                    }
                }
            }
            if (copied != apk.size) throw IllegalStateException("size mismatch: ${apk.size} != $copied")
        } catch (e: Exception) {
            part.delete()
            throw e
        } finally {
            conn.disconnect()
        }
        if (sha256(part) != apk.sha256) {
            part.delete()
            throw IllegalStateException("sha256 mismatch")
        }
        if (!part.renameTo(target)) throw IllegalStateException("rename failed")
        return target
    }

    @Suppress("DEPRECATION")
    private fun signers(info: PackageInfo?): Set<String> {
        if (info == null) return emptySet()
        val sigs = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            info.signingInfo?.apkContentsSigners
        } else {
            info.signatures
        }
        return sigs?.map { it.toCharsString() }?.toSet() ?: emptySet()
    }

    @Suppress("DEPRECATION")
    private fun signatureFlag(): Int =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) PackageManager.GET_SIGNING_CERTIFICATES
        else PackageManager.GET_SIGNATURES

    private fun checkApk(context: Context, file: File, apk: Apk) {
        val pm = context.packageManager
        val archive = pm.getPackageArchiveInfo(file.path, signatureFlag())
            ?: throw IllegalStateException("not an apk")
        if (archive.packageName != context.packageName) {
            throw IllegalStateException("package mismatch: ${archive.packageName}")
        }
        if (PackageInfoCompat.getLongVersionCode(archive) != apk.build) {
            throw IllegalStateException("versionCode mismatch")
        }
        val mine = signers(pm.getPackageInfo(context.packageName, signatureFlag()))
        val theirs = signers(archive)
        if (mine.isEmpty() || mine != theirs) throw IllegalStateException("signature mismatch")
    }

    /** 성공하면 빈 문자열(설치 화면이 뜸), 아니면 오류 문구. */
    private fun install(context: Context): String {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.N) return "unsupported"
        val apk = fetchNewer(context) ?: return "no update"
        val file = download(context, apk)
        checkApk(context, file, apk)
        val uri = FileProvider.getUriForFile(context, "${context.packageName}.oryx_update", file)
        // 출처를 알 수 없는 앱 설치가 꺼져 있으면 시스템이 설정으로 안내하고, 켠 뒤 이 설치 화면으로 돌아온다.
        val intent = Intent(Intent.ACTION_VIEW).apply {
            setDataAndType(uri, "application/vnd.android.package-archive")
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION or Intent.FLAG_ACTIVITY_NEW_TASK)
        }
        main.post { context.startActivity(intent) }
        Log.i(TAG, "installer started for ${apk.file}")
        return ""
    }
}
