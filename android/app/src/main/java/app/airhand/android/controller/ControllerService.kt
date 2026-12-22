package app.airhand.android.controller

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Build
import android.os.IBinder
import android.os.PowerManager
import android.util.Log
import app.airhand.android.AirhandApp
import app.airhand.android.R
import app.airhand.android.ui.MainActivity

/**
 * 控制端常驻前台服务：让与中转服务器的连接在锁屏、切到后台时不断开。
 *
 * 锁屏后系统会让 CPU 休眠，Rust 侧每 2 秒一次的 QUIC 保活发不出去，连接约 10 秒就超时掉线；
 * 这里用低优先级常驻通知保持前台服务，并在服务存续期间持有 PARTIAL_WAKE_LOCK。
 * 通知里的"停止常驻"可以随时停掉。
 */
class ControllerService : Service() {
    private var wakeLock: PowerManager.WakeLock? = null

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        instance = this
        startForegroundCompat(notification())
        acquireWakeLock()
        (application as AirhandApp).setControllerKeepAlive(true)
        Log.i(TAG, "controller keep-alive service started")
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == ACTION_STOP) {
            stopSelf()
            return START_NOT_STICKY
        }
        // 系统按 START_STICKY 重建服务时也会走到这里
        startForegroundCompat(notification())
        acquireWakeLock()
        (application as AirhandApp).setControllerKeepAlive(true)
        return START_STICKY
    }

    override fun onDestroy() {
        instance = null
        releaseWakeLock()
        (application as AirhandApp).setControllerKeepAlive(false)
        Log.i(TAG, "controller keep-alive service stopped")
        super.onDestroy()
    }

    private fun acquireWakeLock() {
        if (wakeLock?.isHeld == true) return
        val pm = getSystemService(Context.POWER_SERVICE) as PowerManager
        wakeLock = pm.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "airhand:controller").apply {
            setReferenceCounted(false)
            // 7 天超时只是避免无限持有；服务活着时每次 onStartCommand 都会续上
            acquire(7 * 24 * 60 * 60 * 1000L)
        }
    }

    private fun releaseWakeLock() {
        wakeLock?.takeIf { it.isHeld }?.release()
        wakeLock = null
    }

    private fun startForegroundCompat(n: Notification) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            startForeground(NOTIFICATION_ID, n, ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE)
        } else {
            startForeground(NOTIFICATION_ID, n)
        }
    }

    private fun notification(): Notification {
        val nm = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O && nm.getNotificationChannel(CHANNEL) == null) {
            nm.createNotificationChannel(
                NotificationChannel(CHANNEL, getString(R.string.keepalive_channel), NotificationManager.IMPORTANCE_LOW).apply {
                    setShowBadge(false)
                },
            )
        }
        val open = PendingIntent.getActivity(
            this, 0,
            Intent(this, MainActivity::class.java).putExtra(MainActivity.EXTRA_TAB, MainActivity.TAB_CONNECT)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        val stop = PendingIntent.getService(
            this, 1, Intent(this, ControllerService::class.java).setAction(ACTION_STOP),
            PendingIntent.FLAG_IMMUTABLE,
        )
        val b = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            Notification.Builder(this, CHANNEL)
        } else {
            @Suppress("DEPRECATION")
            Notification.Builder(this)
        }
        return b.setSmallIcon(R.drawable.ic_stat_airhand)
            .setContentTitle(getString(R.string.keepalive_title))
            .setContentText(getString(R.string.keepalive_text))
            .setContentIntent(open)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setShowWhen(false)
            .setCategory(Notification.CATEGORY_SERVICE)
            .addAction(Notification.Action.Builder(null, getString(R.string.keepalive_stop), stop).build())
            .build()
    }

    companion object {
        private const val TAG = "airhand"
        private const val ACTION_STOP = "app.airhand.android.STOP_KEEPALIVE"
        private const val CHANNEL = "keepalive"
        private const val NOTIFICATION_ID = 2

        @Volatile
        private var instance: ControllerService? = null

        fun start(context: Context) {
            if (instance != null) return
            val i = Intent(context, ControllerService::class.java)
            runCatching {
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                    context.startForegroundService(i)
                } else {
                    context.startService(i)
                }
            }.onFailure { Log.w(TAG, "can't start keep-alive service: ${it.message}") }
        }

        fun stop(context: Context) {
            instance?.stopSelf() ?: runCatching { context.stopService(Intent(context, ControllerService::class.java)) }
        }
    }
}
