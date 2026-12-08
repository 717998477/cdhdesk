package app.airhand.android

import android.app.Application
import android.app.UiModeManager
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.pm.PackageManager
import android.content.res.Configuration
import androidx.lifecycle.DefaultLifecycleObserver
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.ProcessLifecycleOwner
import app.airhand.android.controller.ControllerClient
import app.airhand.android.controller.RemoteSession
import app.airhand.android.controller.TerminalSession
import app.airhand.android.core.CrashLog
import app.airhand.android.core.Native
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

        ProcessLifecycleOwner.get().lifecycle.addObserver(object : DefaultLifecycleObserver {
            override fun onStart(owner: LifecycleOwner) = controller.setForeground(true)
            override fun onStop(owner: LifecycleOwner) = controller.setForeground(false)
        })
    }

    /**
     * 连接一台设备（之前的会话会先关掉）。`pairing`：用户输入的配对码（对方要求配对，或者对方的身份变了、
     * 要重新配对：配对码认的就是对方，连上之后记下对方现在的公钥）
     */
    fun startSession(code: String, viewOnly: Boolean, pairing: String? = null): RemoteSession {
        android.util.Log.i("airhand", "connecting to $code${if (viewOnly) " (view only)" else ""}")
        _session.value?.close()
        val saved = devices.get(code)
        val s = RemoteSession(this, code, saved?.resume, viewOnly, saved?.hostKey, pairing)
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
