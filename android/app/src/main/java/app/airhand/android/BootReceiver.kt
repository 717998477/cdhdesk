package app.airhand.android

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.os.Build
import app.airhand.android.host.RootGrant
import app.airhand.android.ui.MainActivity

/** 开机广播：开启"开机自动共享屏幕"时自动打开主界面并发起屏幕共享（系统仍会弹录屏确认）。 */
class BootReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val action = intent.action ?: return
        if (action != Intent.ACTION_BOOT_COMPLETED && action != "android.intent.action.QUICKBOOT_POWERON") return
        val app = context.applicationContext as? AirhandApp ?: return
        if (!app.settings.value.autoShareOnBoot) return
        val open = Intent(context, MainActivity::class.java)
            .setAction(MainActivity.ACTION_AUTO_SHARE)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP)
        val pending = goAsync()
        Thread {
            try {
                // 有 Root 先授好权限（开机后不弹录屏/权限确认）；没有 Root 就正常走手动确认
                runCatching { RootGrant.ensure(context) }
                runCatching { context.startActivity(open) }
                // 部分系统会拦截后台启动界面：留一条通知，点一下同样会弹出共享/录屏确认
                runCatching { notify(context) }
            } finally {
                pending.finish()
            }
        }.start()
    }

    private fun notify(context: Context) {
        val nm = context.getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        if (Build.VERSION.SDK_INT >= 26 && nm.getNotificationChannel(CHANNEL) == null) {
            nm.createNotificationChannel(
                NotificationChannel(CHANNEL, "开机自动共享", NotificationManager.IMPORTANCE_HIGH).apply {
                    description = "开机后自动开始共享屏幕"
                },
            )
        }
        val open = PendingIntent.getActivity(
            context,
            2,
            Intent(context, MainActivity::class.java)
                .setAction(MainActivity.ACTION_AUTO_SHARE)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        val n = if (Build.VERSION.SDK_INT >= 26) {
            Notification.Builder(context, CHANNEL)
        } else {
            @Suppress("DEPRECATION")
            Notification.Builder(context)
        }
            .setSmallIcon(R.drawable.ic_stat_airhand)
            .setContentTitle(context.getString(R.string.share_boot_notice_title))
            .setContentText(context.getString(R.string.share_boot_notice_text))
            .setAutoCancel(true)
            .setContentIntent(open)
            .build()
        nm.notify(NOTIFY_BOOT, n)
    }

    companion object {
        const val CHANNEL = "airhand-boot-share"
        const val NOTIFY_BOOT = 4102
    }
}
