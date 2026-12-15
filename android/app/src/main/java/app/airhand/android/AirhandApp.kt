package app.airhand.android

import android.app.Application
import android.app.UiModeManager
import android.content.ClipData
import android.content.ClipboardManager
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.content.res.Configuration
import androidx.lifecycle.DefaultLifecycleObserver
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.ProcessLifecycleOwner
import app.airhand.android.controller.ControllerClient
import app.airhand.android.controller.RemoteSession
import app.airhand.android.controller.TerminalSession
import app.airhand.android.core.AccountApi
import app.airhand.android.core.Code
import app.airhand.android.core.CrashLog
import app.airhand.android.core.Native
import app.airhand.android.core.Trace
import app.airhand.android.core.Updater
import app.airhand.android.data.AccountStore
import app.airhand.android.data.DeviceStore
import app.airhand.android.data.GameStore
import app.airhand.android.data.HostCodeStore
import app.airhand.android.data.PairingStore
import app.airhand.android.data.Settings
import app.airhand.android.data.SettingsStore
import app.airhand.android.data.ShortcutStore
import app.airhand.android.host.HostService
import app.airhand.android.host.HostState
import app.airhand.android.ui.MainActivity
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

class AirhandApp : Application() {
    lateinit var settings: SettingsStore
        private set
    lateinit var devices: DeviceStore
        private set
    /** 账号：登录同一个账号的手机和电脑互相看得见（见 data/Account.kt） */
    lateinit var account: AccountStore
        private set
    lateinit var hostCodes: HostCodeStore
        private set
    lateinit var pairing: PairingStore
        private set

    /** 游戏按键的方案（控制电脑时叠在画面上的按钮） */
    lateinit var games: GameStore
        private set
    lateinit var shortcuts: ShortcutStore
        private set
    lateinit var controller: ControllerClient
        private set
    lateinit var clipboard: Clipboard
        private set

    /** 自动更新（见 core/Update.kt） */
    lateinit var updater: Updater
        private set

    private val _session = MutableStateFlow<RemoteSession?>(null)

    /** 当前的远程会话（同一时间只有一个） */
    val session: StateFlow<RemoteSession?> = _session.asStateFlow()

    private val _terminal = MutableStateFlow<TerminalSession?>(null)

    /** 当前的远程终端（同一时间一个，和远程画面的会话互不影响） */
    val terminal: StateFlow<TerminalSession?> = _terminal.asStateFlow()

    override fun onCreate() {
        super.onCreate()
        // 最先装上：之后哪里崩了（包括加载 Rust 库）都记得下来
        CrashLog.install(this)
        // 文件互传这类"没反应"的问题，都记在 trace.log 里（设置 → 崩溃日志里能复制走）
        Trace.install(this)
        instance = this
        Native.init(if (BuildConfig.DEBUG) "debug,quinn=info,rustls=info" else "info,quinn=warn")
        settings = SettingsStore(this)
        devices = DeviceStore(this)
        account = AccountStore(this)
        hostCodes = HostCodeStore(this)
        pairing = PairingStore(this)
        games = GameStore(this)
        shortcuts = ShortcutStore(this)
        controller = ControllerClient(settings)
        clipboard = Clipboard(this)
        updater = Updater(this, settings)

        // 账号：登录着就一直报心跳（不只是共享的时候），同账号的别的设备才在列表里看得见这台
        accountScope.launch { accountBeat() }

        ProcessLifecycleOwner.get().lifecycle.addObserver(object : DefaultLifecycleObserver {
            override fun onStart(owner: LifecycleOwner) = controller.setForeground(true)
            override fun onStop(owner: LifecycleOwner) = controller.setForeground(false)
        })
    }

    /** 账号心跳和后台杂活（进程活着就一直在） */
    private val accountScope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    /**
     * 登录着就每 15 秒报一次：这台叫什么、控制码是多少、现在开没开共享。
     * 顺便接住"同账号的另一台点了这台、请它打开共享"的请求。
     */
    private suspend fun accountBeat() {
        while (accountScope.isActive) {
            val acc = account.value
            val token = acc.token
            if (token != null) {
                val host = HostState.value
                val code = host.code?.let { Code.parse(it) } ?: ""
                runCatching {
                    AccountApi.heartbeat(
                        acc.url,
                        token,
                        acc.device,
                        settings.deviceName(),
                        "phone",
                        code,
                        host.running,
                        // 同账号的设备点一下直连：把本机的配对码一起报上去
                        if (host.running) pairing.value?.code ?: "" else "",
                    )
                }.onSuccess { beat ->
                    account.setDevices(beat.devices)
                    // 有人在列表里点了这台，而这台没在共享：请它开共享
                    if (beat.wake && !HostState.value.running) askToShare()
                }
            }
            delay(if (token != null) 15_000 else 60_000)
        }
    }

    /** 收到"请打开共享"：亮个通知，前台的话直接把系统录屏确认框弹出来 */
    private fun askToShare() {
        account.askToShare()
        val nm = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        if (Build.VERSION.SDK_INT >= 26 && nm.getNotificationChannel(CHANNEL_CONNECT) == null) {
            nm.createNotificationChannel(
                NotificationChannel(CHANNEL_CONNECT, "同账号连接请求", NotificationManager.IMPORTANCE_HIGH).apply {
                    description = "同账号的另一台设备请求连接到这台手机"
                },
            )
        }
        val open = PendingIntent.getActivity(
            this,
            1,
            Intent(this, MainActivity::class.java).setAction(MainActivity.ACTION_SHARE_REQUEST),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        val n = if (Build.VERSION.SDK_INT >= 26) {
            Notification.Builder(this, CHANNEL_CONNECT)
        } else {
            @Suppress("DEPRECATION")
            Notification.Builder(this)
        }
            .setSmallIcon(R.drawable.ic_stat_airhand)
            .setContentTitle("有人在同账号的列表里点了这台手机")
            .setContentText("点一下开始共享，对方就能看这台手机的屏幕")
            .setAutoCancel(true)
            .setContentIntent(open)
            .build()
        runCatching { nm.notify(NOTIFY_SHARE_REQUEST, n) }
    }

    /**
     * 连接一台设备（之前的会话会先关掉）。`pairing`：用户输入的配对码（对方要求配对，或者对方的身份变了、
     * 要重新配对：配对码认的就是对方，连上之后记下对方现在的公钥）
     */
    /**
     * 从设备菜单点「双栏互传」进来的：会话连上之后，会话页直接把文件互传那一页打开。
     * 主线程读写（[startSession] 前后），SessionActivity 建的时候取走并清掉
     */
    var pendingFiles = false

    fun startSession(code: String, mode: RemoteSession.Mode, pairing: String? = null): RemoteSession {
        android.util.Log.i("airhand", "connecting to $code ($mode)")
        _session.value?.close()
        val saved = devices.get(code)
        val s = RemoteSession(this, code, saved?.resume, mode, saved?.hostKey, pairing)
        _session.value = s
        s.start()
        return s
    }

    fun endSession(s: RemoteSession? = _session.value) {
        s?.close()
        if (s != null && _session.value === s) _session.value = null
    }

    /**
     * 在一台电脑上开远程终端（不传画面）。之前的终端会话先关掉（界面上先问过用户）。
     * 主线程上调用（显示终端的页面要在主线程上建）
     */
    fun startTerminal(code: String, pairing: String? = null): TerminalSession {
        android.util.Log.i("airhand", "opening a terminal on $code")
        _terminal.value?.close()
        val s = TerminalSession(this, code, pairing)
        _terminal.value = s
        s.start()
        return s
    }

    /** 关掉终端会话（里面的程序随之结束） */
    fun endTerminal(s: TerminalSession? = _terminal.value) {
        s?.close()
        if (s != null && _terminal.value === s) _terminal.value = null
    }

    /** 忘掉配对过的控制端：在共享就交给 Rust（它改完发回来再保存），没在共享就直接改保存的 */
    fun forgetPaired() {
        if (!HostService.forgetPaired()) pairing.forget()
    }

    /** 改设置。服务器、证书指纹、本机名称变了要重新连接（清掉第一次连接时记下的指纹也算） */
    fun updateSettings(f: (Settings) -> Settings) {
        val old = settings.value
        settings.update(f)
        val now = settings.value
        if (old.updateChannel != now.updateChannel) updater.channelChanged()
        if (!old.checkUpdates && now.checkUpdates) updater.autoCheck()
        val trustReset = old.trustedFp.isNotEmpty() && now.trustedFp.isEmpty()
        if (old.server != now.server || old.fingerprint != now.fingerprint || old.deviceName != now.deviceName || trustReset) {
            endSession()
            endTerminal()
            controller.restart()
            HostService.restartIfRunning(this)
        }
    }

    companion object {
        lateinit var instance: AirhandApp
            private set

        private const val CHANNEL_CONNECT = "airhand.connect"
        private const val NOTIFY_SHARE_REQUEST = 41

        /** 是不是电视（Android TV / Google TV / 电视盒子） */
        fun isTv(context: Context): Boolean {
            val ui = context.getSystemService(Context.UI_MODE_SERVICE) as UiModeManager
            if (ui.currentModeType == Configuration.UI_MODE_TYPE_TELEVISION) return true
            return context.packageManager.hasSystemFeature(PackageManager.FEATURE_LEANBACK)
        }
    }
}

/** 本机剪贴板（Android 10 起只有在前台时才读得到） */
class Clipboard(context: Context) {
    private val cm = context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager

    fun read(): String? = runCatching {
        cm.primaryClip?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.text?.toString()
    }.getOrNull()

    fun write(text: String, label: String = "Airhand") {
        runCatching { cm.setPrimaryClip(ClipData.newPlainText(label, text)) }
    }
}
