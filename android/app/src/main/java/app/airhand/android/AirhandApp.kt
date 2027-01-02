package app.airhand.android

import android.app.Application
import android.app.LocaleManager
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
import android.content.res.Configuration
import android.content.res.Resources
import android.os.Build
import android.os.LocaleList
import androidx.lifecycle.DefaultLifecycleObserver
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.ProcessLifecycleOwner
import app.airhand.android.controller.ControllerClient
import app.airhand.android.controller.RemoteSession
import app.airhand.android.controller.TerminalSession
import app.airhand.android.controller.VideoDecoder
import app.airhand.android.core.AccountApi
import app.airhand.android.core.Code
import app.airhand.android.core.CrashLog
import app.airhand.android.core.ExtensionResolution
import app.airhand.android.core.Native
import app.airhand.android.core.Trace
import app.airhand.android.core.Updater
import app.airhand.android.data.AccountStore
import app.airhand.android.data.AppLanguage
import app.airhand.android.data.DeviceStore
import app.airhand.android.data.GameStore
import app.airhand.android.data.HostCodeStore
import app.airhand.android.data.PairingStore
import app.airhand.android.data.Settings
import app.airhand.android.data.SettingsStore
import app.airhand.android.data.ShortcutStore
import app.airhand.android.data.primaryRelay
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.withTimeoutOrNull
import app.airhand.android.data.relay
import app.airhand.android.data.selectedRelay
import app.airhand.android.host.HostService
import app.airhand.android.host.HostState
import app.airhand.android.host.RootGrant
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
    private val controllers = mutableMapOf<String, ControllerClient>()
    private var foreground = false
    private var controllerKeepAlive = false
    /** 远程页选中的连接。会话自己持有启动时的 ControllerClient。 */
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

    /** 最近选择的电脑。其它电脑上的终端继续运行。 */
    val terminal: StateFlow<TerminalSession?> = _terminal.asStateFlow()
    private val _terminals = MutableStateFlow<List<TerminalSession>>(emptyList())
    val terminals = _terminals.asStateFlow()

    override fun onCreate() {
        super.onCreate()
        // 最先装上：之后哪里崩了（包括加载 Rust 库）都记得下来
        CrashLog.install(this)
        // 文件互传这类"没反应"的问题，都记在 trace.log 里（设置 → 崩溃日志里能复制走）
        Trace.install(this)
        instance = this
        Native.init(if (BuildConfig.DEBUG) "debug,quinn=info,rustls=info" else "info,quinn=warn")
        // 系统解码器第一次枚举可能要好几个甚至十几个秒，趁启动后台先探测，别让第一次连接等它。
        VideoDecoder.warmUp()
        settings = SettingsStore(this)
        restoreLanguage()
        // 有 Root 的手机后台自动授好共享所需权限；没 Root 会很快判定不可用，走原本的手动授权
        RootGrant.ensureAsync(this)
        val primary = settings.value.primaryRelay.server
        devices = DeviceStore(this, primary)
        account = AccountStore(this)
        hostCodes = HostCodeStore(this)
        pairing = PairingStore(this)
        games = GameStore(this, primary)
        shortcuts = ShortcutStore(this)
        controller = selectedController()
        clipboard = Clipboard(this)
        updater = Updater(this, settings)

        // 账号：登录着就一直报心跳（不只是共享的时候），同账号的别的设备才在列表里看得见这台
        accountScope.launch { accountBeat() }

        ProcessLifecycleOwner.get().lifecycle.addObserver(object : DefaultLifecycleObserver {
            override fun onStart(owner: LifecycleOwner) {
                foreground = true
                controller.setForeground(true)
            }
            override fun onStop(owner: LifecycleOwner) {
                foreground = false
                controller.setForeground(false)
            }
        })
    }

    /** 账号心跳和后台杂活（进程活着就一直在） */
    private val accountScope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    /** 立刻催一次账号心跳（开始/停止共享、前后台切换时用，不用等下一个心跳周期） */
    private val beatKick = Channel<Unit>(Channel.CONFLATED)

    fun kickAccountBeat() {
        beatKick.trySend(Unit)
    }

    /**
     * 登录着就定时报一次：这台叫什么、控制码是多少、现在开没开共享。
     * 顺便接住"同账号的另一台点了这台、请它打开共享"的请求。
     * 在线时 4 秒一次（同账号点连接能更快收到 wake）；开始/停止共享会立刻补报一次，对方不用等轮询。
     */
    private suspend fun accountBeat() {
        accountScope.launch {
            HostState.flow.map { it.running }.distinctUntilChanged().collect { beatKick.trySend(Unit) }
        }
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
            val wait = if (token != null) 4_000L else 30_000L
            withTimeoutOrNull(wait) { beatKick.receive() }
        }
    }

    @Volatile
    private var lastAutoShareAt = 0L

    /** 收到"请打开共享"：有 Root 自动后台开始共享；没 Root 亮通知（前台时主界面会把录屏确认框弹出来） */
    private fun askToShare() {
        account.askToShare()
        // 主界面正在前台：交给 MainActivity 的 pendingShare 流程处理（会直接弹出录屏确认）
        if (foreground) {
            runCatching { showShareRequestNotification() }
            return
        }
        // 有 Root：直接授好权限并用 root 启动透明 AutoShareActivity，不需要用户打开 App/点通知
        // 15 秒一次心跳会重复收到 wake：刚拉起过就先不重复弹，避免叠多个自动共享页
        val now = System.currentTimeMillis()
        if (now - lastAutoShareAt < 25_000L) return
        val rooted = RootGrant.status.value == RootGrant.Status.GRANTED || runCatching { RootGrant.ensure(this) }.getOrDefault(false)
        if (rooted) {
            lastAutoShareAt = now
            val autoStarted = runCatching { startAutoShareAsRoot() }.getOrDefault(false)
            if (autoStarted) {
                // 后台自动去开共享了，不再提示用户点通知
                return
            }
            if (RootGrant.status.value == RootGrant.Status.GRANTED) {
                val open = Intent(this, AutoShareActivity::class.java)
                    .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP)
                if (runCatching { startActivity(open) }.isSuccess) return
            }
        }
        runCatching { showShareRequestNotification() }
    }

    /** 用 root 的 am start 绕过 Android 后台启动 Activity 的限制，拉起透明自动共享页。 */
    private fun startAutoShareAsRoot(): Boolean {
        val component = "${packageName}/app.airhand.android.AutoShareActivity"
        val p = ProcessBuilder("su", "-c", "am start -n $component >/dev/null 2>&1").redirectErrorStream(true).start()
        val deadline = System.currentTimeMillis() + 5000
        while (runCatching { p.exitValue() }.isFailure) {
            if (System.currentTimeMillis() >= deadline) {
                runCatching { p.destroy() }
                return false
            }
            Thread.sleep(50)
        }
        return p.exitValue() == 0
    }

    /** 亮出"有人在同账号的列表里点了这台手机"的通知（点一下打开主界面手动开始共享）。 */
    internal fun showShareRequestNotification() {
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

    /** Android 13 起只读写系统的应用语言，不能用当前显示的语言推断是否选了「跟随系统」。 */
    var language: AppLanguage
        get() = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            AppLanguage.of(getSystemService(LocaleManager::class.java)!!.applicationLocales[0]?.language)
        } else settings.value.language
        set(value) {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                getSystemService(LocaleManager::class.java)!!.applicationLocales = LocaleList.forLanguageTags(value.tag)
            } else {
                settings.update { it.copy(language = value) }
                updateLanguageResources()
                HostService.refreshNotification()
            }
        }

    private fun restoreLanguage() {
        val saved = settings.value.language
        if (saved == AppLanguage.SYSTEM) return
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            // 系统升级后只迁移一次，系统里已经选过的语言优先。
            if (getSystemService(LocaleManager::class.java)!!.applicationLocales.isEmpty) language = saved
            settings.update { it.copy(language = AppLanguage.SYSTEM) }
        } else {
            updateLanguageResources()
        }
    }

    /** 旧版 Android 只覆盖语言，不固定屏幕方向、字号、深色模式等其它配置。 */
    internal fun languageOverride(): Configuration? {
        val language = settings.value.language
        if (language == AppLanguage.SYSTEM) return null
        return Configuration().apply { setLocales(LocaleList.forLanguageTags(language.tag)) }
    }

    // Activity 外的提示（如终端、文件通知）也使用选中的语言。
    @Volatile private var languageResources: Resources? = null
    override fun getResources(): Resources = languageResources ?: super.getResources()

    private fun updateLanguageResources() {
        languageResources = languageOverride()?.let { createConfigurationContext(it).resources }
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

    fun startSession(
        code: String,
        mode: RemoteSession.Mode,
        pairing: String? = null,
        extension: ExtensionResolution? = null,
    ): RemoteSession {
        android.util.Log.i("airhand", "connecting to $code ($mode)")
        _session.value?.close()
        val s = RemoteSession(this, code, mode, pairing, extension)
        _session.value = s
        s.start()
        return s
    }

    fun endSession(s: RemoteSession? = _session.value) {
        s?.close()
        if (s != null && _session.value === s) _session.value = null
    }

    /** 一台电脑一条连接，一条连接可以开多个标签。 */
    fun startTerminal(code: String, pairing: String? = null): TerminalSession {
        android.util.Log.i("airhand", "opening a terminal on $code")
        _terminals.value.find { it.server == controller.address && it.code == code }?.let { endTerminal(it) }
        val s = TerminalSession(this, code, pairing)
        _terminals.value += s
        _terminal.value = s
        s.start()
        return s
    }

    fun selectTerminal(s: TerminalSession) {
        if (s in _terminals.value) _terminal.value = s
    }

    /** 断开这台电脑，保留被控端的终端，不影响别的电脑。 */
    fun endTerminal(s: TerminalSession) {
        s.close()
        _terminals.value -= s
        if (_terminal.value === s) _terminal.value = null
    }

    /** 忘掉配对过的控制端：在共享就交给 Rust（它改完发回来再保存），没在共享就直接改保存的 */
    fun forgetPaired() {
        if (!HostService.forgetPaired()) pairing.forget()
    }

    /** 控制端常驻服务开关：让当前选中的服务器连接在后台 / 锁屏时也保持 */
    fun setControllerKeepAlive(on: Boolean) {
        controllerKeepAlive = on
        controller.setKeepAlive(on)
    }

    private fun selectedController(): ControllerClient {
        val address = settings.value.selectedRelay.server
        return controllers.getOrPut(address) { ControllerClient(settings, address, devices) }
    }

    fun serverInUse(address: String) = _session.value?.server == address || _terminals.value.any { it.server == address } ||
        controllers[address]?.pendingActions?.value?.isNotEmpty() == true

    /** 选中服务器只转移前台连接，仍有会话使用的连接由 acquire/release 保持。 */
    fun updateSettings(f: (Settings) -> Settings) {
        val old = settings.value
        settings.update(f)
        val now = settings.value
        if (old.hostViewOnly != now.hostViewOnly) HostService.setViewOnly(now.hostViewOnly)
        if (old.updateChannel != now.updateChannel || old.updateProxy != now.updateProxy) updater.sourceChanged()
        if (!old.checkUpdates && now.checkUpdates) updater.autoCheck()
        val renamed = old.deviceName != now.deviceName
        val tokenChanged = old.token != now.token
        val trustReset = old.trustedFp.isNotEmpty() && now.trustedFp.isEmpty()
        if (old.server != now.server) {
            // 取回本机控制码的密钥只能交给当初分配它的主服务器。
            hostCodes.save(null)
            HostState.update { it.copy(code = null) }
        }
        if (renamed || tokenChanged || trustReset || old.primaryRelay.needsRestart(now.primaryRelay)) {
            HostService.restartIfRunning(this)
        }
        if (!renamed && !tokenChanged && old.primaryRelay == now.primaryRelay && old.relays == now.relays && old.selectedServer == now.selectedServer) return
        for ((address, client) in controllers.toMap()) {
            if (!renamed && !tokenChanged && old.relay(address)?.needsRestart(now.relay(address)) == false) continue
            _session.value?.takeIf { it.server == address }?.let { endSession(it) }
            _terminals.value.filter { it.server == address }.forEach { endTerminal(it) }
            controllers.remove(address)
            client.dispose()
        }
        val next = selectedController()
        if (controller !== next) {
            controller.setForeground(false)
            controller.setKeepAlive(false)
            controller = next
            if (foreground) next.setForeground(true)
            if (controllerKeepAlive) next.setKeepAlive(true)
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
