package com.carriez.flutter_hbb

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.os.Build
import android.os.PowerManager
import androidx.core.app.NotificationCompat
import androidx.core.content.ContextCompat

/**
 * Oryx: 접속 승인 요청은 소리·진동으로 알리고 화면을 켠다.
 * 서비스 알림 채널은 한 번만 알리는 설정을 같이 써서 승인 요청이 조용히 뜨고 화면도 켜지지 않아,
 * 휴대폰을 잠가 둔 현장에서 요청을 놓친다.
 */
object OryxApprovalAlert {
    private const val CHANNEL_ID = "OryxApproval"
    private const val WAKE_MS = 30_000L

    fun show(context: Context, manager: NotificationManager, notifyId: Int, title: String, text: String) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            val channel = NotificationChannel(
                CHANNEL_ID, translate("Do you accept?"), NotificationManager.IMPORTANCE_HIGH
            ).apply {
                enableVibration(true)
                lockscreenVisibility = Notification.VISIBILITY_PUBLIC
                // 방해 금지 접근 권한이 있을 때만 시스템이 반영한다(권한 화면의 OryxDndPermissionRow).
                setBypassDnd(true)
            }
            manager.createNotificationChannel(channel)
        }
        val intent = Intent(context, MainActivity::class.java).apply {
            flags = Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_RESET_TASK_IF_NEEDED
            action = Intent.ACTION_MAIN
            addCategory(Intent.CATEGORY_LAUNCHER)
        }
        val flags = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.M) {
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        } else {
            PendingIntent.FLAG_UPDATE_CURRENT
        }
        val pendingIntent = PendingIntent.getActivity(context, notifyId, intent, flags)
        val notification = NotificationCompat.Builder(context, CHANNEL_ID)
            .setSmallIcon(R.mipmap.ic_stat_logo)
            .setColor(ContextCompat.getColor(context, R.color.primary))
            .setPriority(NotificationCompat.PRIORITY_MAX)
            .setCategory(NotificationCompat.CATEGORY_MESSAGE)
            .setDefaults(NotificationCompat.DEFAULT_ALL)
            .setVisibility(NotificationCompat.VISIBILITY_PUBLIC)
            // 그룹이 없으면 서비스 알림과 자동으로 묶여 무음 처리된다(안드로이드 16에서 확인).
            .setGroup(CHANNEL_ID)
            .setGroupAlertBehavior(NotificationCompat.GROUP_ALERT_ALL)
            .setContentTitle(title)
            .setContentText(text)
            .setContentIntent(pendingIntent)
            .setAutoCancel(true)
            .build()
        manager.notify(notifyId, notification)

        val power = context.getSystemService(Context.POWER_SERVICE) as PowerManager
        if (!power.isInteractive) {
            @Suppress("DEPRECATION")
            power.newWakeLock(
                PowerManager.SCREEN_BRIGHT_WAKE_LOCK or PowerManager.ACQUIRE_CAUSES_WAKEUP,
                "oryx:approval"
            ).acquire(WAKE_MS)
        }
    }
}
