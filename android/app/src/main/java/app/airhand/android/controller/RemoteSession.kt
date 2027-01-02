package app.airhand.android.controller

import android.Manifest
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.Color
import android.os.SystemClock
import android.util.Log
import android.view.Surface
import app.airhand.android.AirhandApp
import app.airhand.android.core.CameraState
import app.airhand.android.core.ClipFiles
import app.airhand.android.core.Codec
import app.airhand.android.core.DecoderStats
import app.airhand.android.core.DisplayInfo
import app.airhand.android.core.ExtensionPosition
import app.airhand.android.core.ExtensionState
import app.airhand.android.core.ExtensionResolution
import app.airhand.android.core.EncoderInfo
import app.airhand.android.core.GamepadSupport
import app.airhand.android.core.HostHello
import app.airhand.android.core.MicState
import app.airhand.android.core.Native
import app.airhand.android.core.Notice
import app.airhand.android.core.OsKind
import app.airhand.android.core.PrivacyState
import app.airhand.android.core.Problem
import app.airhand.android.core.Quality
import app.airhand.android.core.RouteStats
import app.airhand.android.core.ServerState
import app.airhand.android.core.Stats
import app.airhand.android.core.SystemAction
import app.airhand.android.core.Trace
import app.airhand.android.core.optStringOrNull
import app.airhand.android.data.deviceKey
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import org.json.JSONArray
import org.json.JSONObject
import kotlin.concurrent.thread

/**
 * 远端光标：形状由被控端发来，位置由本机决定（触控板模式下本机画出来）。
 * 隐藏了（游戏里转视角等）时鼠标改发相对移动（见 [Input.delta]）；
 * [inFrame]：已经画在画面里了（对方拖动、缩放窗口等），鼠标照常用绝对坐标，本机画不画看设置（Settings.localCursor）
 */
data class CursorState(
    val visible: Boolean = true,
    val bitmap: Bitmap? = null,
    val hotX: Int = 0,
    val hotY: Int = 0,
    val inFrame: Boolean = false,
)

/**
 * 一个远程会话（看 / 操作一台设备）。连接、断线重连、等对方上线都在这里，界面只观察 [phase] 等状态。
 *
 * * 第一次连接失败（控制码不对、对方不在线、要配对码……）：[Phase.Failed]，回到首页显示原因；
 * * 连上之后断了：带着重连凭证自动重连（[Phase.Reconnecting]）；对方离线了就等它上线（[Phase.WaitingHost]）；
 * * 对方断开了我们 / 换了控制码：[Phase.Ended]，不再重连。
 *
 * 开始会话时把设备（和重连凭证）记进"我的设备"，下次点一下就能连；对方不在线时也能等它上线。
 */
class RemoteSession(
    private val app: AirhandApp,
    val code: String,
    mode: Mode,
    /** 配对码（对方要求配对、或者对方的身份变了要重新配对时用户输入的），只用于这一次连接 */
    pairing: String? = null,
    extension: ExtensionResolution? = null,
) {
    /** 电视支持手柄，但不能主动开启远程操作。 */
    enum class Mode { CONTROL, VIEW_ONLY, EXTENSION, TV }
    data class Access(val viewOnly: Boolean, val locked: Boolean? = null, val pending: Boolean = false)
    private val initialMode = mode
    private val _access = MutableStateFlow(Access(mode == Mode.VIEW_ONLY))
    val access = _access.asStateFlow()
    val viewOnly get() = access.value.viewOnly
    val mode get() = when (initialMode) {
        Mode.CONTROL, Mode.VIEW_ONLY -> if (viewOnly) Mode.VIEW_ONLY else Mode.CONTROL
        else -> initialMode
    }

    init {
        require(if (mode == Mode.EXTENSION) extension?.valid == true else extension == null)
    }

    sealed interface Phase {
        data object Connecting : Phase
        data object Live : Phase
        data class Reconnecting(val reason: Problem) : Phase
        data class WaitingHost(val reason: Problem?) : Phase
        data class Failed(val reason: Problem) : Phase
        data class Ended(val reason: Problem) : Phase
        data object Closed : Phase
    }

    private val client = app.controller
    val server = client.address
    val deviceId = deviceKey(server, code)
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)

    private val _phase = MutableStateFlow<Phase>(Phase.Connecting)
    val phase: StateFlow<Phase> = _phase.asStateFlow()

    private val saved = app.devices.get(deviceId)
    private var cameraAutoPending = initialMode == Mode.CONTROL && saved?.autoCamera == true
    val hostName = MutableStateFlow(saved?.title() ?: "")
    val hostOs = MutableStateFlow(saved?.hostOs ?: "")
    val hello = MutableStateFlow<HostHello?>(null)
    val displays = MutableStateFlow<List<DisplayInfo>>(emptyList())
    val currentDisplay = MutableStateFlow(0)
    data class ExtensionDisplay(
        val size: ExtensionResolution,
        val state: ExtensionState? = null,
        val supported: Boolean = false,
        val shared: Boolean = false,
        val positionSupported: Boolean = false,
    ) {
        val canRotate get() = supported && !shared && state == ExtensionState.ON
        val canMove get() = positionSupported && !shared && state == ExtensionState.ON
    }
    val extensionDisplay = MutableStateFlow(extension?.let { ExtensionDisplay(it) })
    data class VirtualDisplay(
        val size: ExtensionResolution,
        val scale: Int,
        val state: String,
        val width: Int,
        val height: Int,
        val actualScale: Int,
    ) {
        val editable get() = state != "shared" && state != "applying"
    }
    val virtualDisplay = MutableStateFlow<VirtualDisplay?>(null)
    /** 额外新建的虚拟屏数量，以及上限（0 表示当前不能新建） */
    val virtualDisplayCount = MutableStateFlow(0)
    val virtualDisplayMax = MutableStateFlow(0)
    val extension get() = extensionDisplay.value?.size
    val encoder = MutableStateFlow<EncoderInfo?>(null)
    val stats = MutableStateFlow<Stats?>(null)
    val decoderStats = MutableStateFlow<DecoderStats?>(null)

    /** 被控端的提示，按类别（capture / audio / permissions / other）各保留一条 */
    val notices = MutableStateFlow<Map<String, Notice>>(emptyMap())
    val videoSize = MutableStateFlow<Pair<Int, Int>?>(null)
    val cursor = MutableStateFlow(CursorState())
    val audioOn = MutableStateFlow(app.settings.value.audio)
    data class HostMute(val on: Boolean, val failed: Boolean)
    val hostMute = MutableStateFlow<HostMute?>(null)
    @Volatile private var hostMuteWanted = initialMode == Mode.CONTROL && saved?.autoHostMute == true
    val avSyncOn = MutableStateFlow(app.settings.value.avSync)

    /** 锁定鼠标：鼠标一直只发移动了多少、不发位置（被控端隐藏光标时会自动这样，这是手动打开的） */
    val mouseLock = MutableStateFlow(false)

    /** 只对本次连接生效。系统已授权不等于用户要把快捷键交给这台电脑。 */
    val captureShortcuts = MutableStateFlow(false)

    /** 控制 Mac 时互换外接键盘的 Ctrl 和 ⌘（见 KeyboardController）：按设备记住，默认关闭 */
    val swapCtrlCommand = MutableStateFlow(saved?.swapCtrlCommand == true)

    fun setSwapCtrlCommand(on: Boolean) {
        swapCtrlCommand.value = on
        app.devices.setSwapCtrlCommand(deviceId, on)
    }

    /** 本机播放声音出错 */
    val audioError = MutableStateFlow<String?>(null)

    /**
     * 对方的防窥模式（Hello 之后对方会说，之后有变化再说）。对方不支持（Linux、手机、旧版本）、还没说、
     * 重连的间隙里为 null：不显示这个开关。整台被控端一个状态，别的控制端打开 / 关掉了这里也跟着变
     */
    val privacyState = MutableStateFlow<PrivacyState?>(null)

    /** 没能打开防窥的原因（英文技术信息，对方给的） */
    val privacyDetail = MutableStateFlow<String?>(null)

    /** 新建桌面时读一次偏好。之后跟随对方报告的状态，临时关闭后重连不会重新打开。 */
    @Volatile
    private var privacyWanted = initialMode == Mode.CONTROL && saved?.autoPrivacy == true
    val privacyDeclined = MutableStateFlow(false)

    /**
     * 对方能不能接这里的手柄（Hello 之后对方会说，见 [Gamepads]）。对方不能接（手机、旧版本）、还没说、重连的间隙里为 null：
     * 手柄照常给系统（不拦）
     */
    val gamepadState = MutableStateFlow<GamepadSupport?>(null)

    /** 对方插不上虚拟手柄的原因（英文技术信息） */
    val gamepadDetail = MutableStateFlow<String?>(null)

    /** 把这里的手柄插到对方电脑上（开关，默认开） */
    val gamepadEnabled = MutableStateFlow(!viewOnly)

    /** 这里用过的手柄（界面列出来；由会话界面的 [Gamepads] 更新） */
    val localPads = MutableStateFlow<List<LocalPad>>(emptyList())

    /** 让对方释放了所有按键（对方也把手柄放回了原位）：界面让 [Gamepads] 重新发一遍手柄现在的样子 */
    @Volatile
    var onReleaseAll: (() -> Unit)? = null

    /** 游戏让第 pad 个手柄震动（大、小马达 0-255，在会话的线程上）：界面交给 [Gamepads.rumble] */
    @Volatile
    var onRumble: ((pad: Int, large: Int, small: Int) -> Unit)? = null
    private val selection by lazy {
        CodecSelection { VideoDecoder.decodableNow() ?: listOf(Codec.H264) }
    }
    val quality = MutableStateFlow(app.settings.value.quality())
    /** 这次会话里失败的格式；与设置里的用户偏好分开。 */
    val decoderFailure = MutableStateFlow<Codec?>(null)

    private val _clipboard = MutableSharedFlow<String>(extraBufferCapacity = 4)

    /** 被控端复制了文本（已经写进本机剪贴板），界面提示一下 */
    val clipboardIn: SharedFlow<String> = _clipboard.asSharedFlow()

    /** 对方的平台：连上之后以对方报告的为准，之前按系统名称猜 */
    val os: OsKind get() = hello.value?.platform?.takeIf { it != OsKind.UNKNOWN } ?: OsKind.of(hostOs.value)

    @Volatile
    private var resume: String? = saved?.resume

    /** 对方的端到端加密公钥：连上时确认过的（之后重连只认它） */
    @Volatile
    private var hostKey: String? = saved?.hostKey

    /** 配对码：连上之后就不要了 */
    @Volatile
    private var pairing: String? = pairing

    /** 安全码（连上之后才有）：对方屏幕上显示的是同一个，不一样就是中间有人 */
    val safety = MutableStateFlow<String?>(null)

    @Volatile
    private var handle = 0L

    @Volatile
    private var sid = -1

    @Volatile
    private var closed = false

    @Volatile
    private var background = false

    /** 这次只要文件、不要画面（设备菜单「双栏互传」进来的）：让对方按 1 帧发，别跟文件抢带宽 */
    @Volatile
    private var filesOnly = false
    private var connectedOnce = false

    /** 被控端按槽位缓存的光标形状（动画光标反复用到的那几帧只传一次，见 [Media]）。只在一个会话里有效，只在会话线程上用 */
    private val cursorSlots = HashMap<Int, CursorState>()
    private val wake = Object()
    private var woken = false

    private val sync = AvSync()
    private val decoder = VideoDecoder(
        sync,
        requestKeyframe = { command { Commands.keyframe(it) } },
        onError = ::onDecoderError,
        rejected = { selection.rejected(it) },
        onTooLarge = { c, w, h -> onTooLarge(c, w, h) },
        onStats = {
            decoderStats.value = it
            if (it?.decodeMs != null && it.codec == Codec.H264) decoderFailure.compareAndSet(Codec.H264, null)
        },
    )

    /** 收到过本机解码器放不下的画面：按画面尺寸算出的短边上限（只对那种格式有效；对方换了屏幕 / 转了屏就作废） */
    @Volatile
    private var frameLimit: Pair<Codec, Int>? = null

    /** 双指放大着：整个画面显示多大（本机像素），按它向对方要更清楚的画面（见 [setZoom]）；没放大时为 null */
    @Volatile
    private var zoomShown: Pair<Float, Float>? = null

    /** 最近一次 [setZoom] 要的（等手指停下来才生效），只在主线程上用 */
    private var zoomWanted: Pair<Float, Float>? = null
    private var zoomJob: Job? = null

    /** 最近发给对方的画质设置 */
    @Volatile
    private var sentSettings: Quality? = null

    /** 这次连接在握手里让对方发声音了没有 */
    @Volatile
    private var sentAudio = false
    @Volatile private var audio: AudioPlayer? = null
    private var audioToken = 0L

    // 快速开关或对方正在准备设备时，上一轮必须先释放 AudioRecord，新的才能开始。
    @OptIn(ExperimentalCoroutinesApi::class)
    private val micDispatcher = Dispatchers.IO.limitedParallelism(1)
    internal val mic = RemoteMic(
        allowed = {
            !closed && !background && !viewOnly && mode != Mode.TV && phase.value == Phase.Live &&
                sid >= 0 && handle != 0L && handle == client.handle()
        },
        command = { enabled -> command { Commands.mic(it, enabled) } },
        start = { capture ->
            val h = handle
            val s = sid
            scope.launch(micDispatcher) { capture.record(app, h, s) }
        },
    )

    @OptIn(ExperimentalCoroutinesApi::class)
    private val cameraDispatcher = Dispatchers.IO.limitedParallelism(1)
    internal val camera = RemoteCamera(
        allowed = {
            !closed && !background && !viewOnly && mode != Mode.TV && phase.value == Phase.Live &&
                sid >= 0 && handle != 0L && handle == client.handle()
        },
        command = { generation ->
            val res = if (generation == 0) null else app.settings.value.cameraWidth to app.settings.value.cameraHeight
            command { Commands.camera(it, generation, res?.first ?: 0, res?.second ?: 0) }
        },
        start = { capture ->
            val h = handle
            val s = sid
            scope.launch(cameraDispatcher) { capture.capture(app, h, s) }
        },
        phoneTarget = { os == OsKind.ANDROID || os == OsKind.IOS },
        orientation = { app.settings.value.cameraOrientation },
        mirror = { app.settings.value.cameraMirror },
        resolution = { app.settings.value.cameraWidth to app.settings.value.cameraHeight },
    )

    /** 打开本机摄像头转发（需要 CAMERA 权限，界面先申请权限）。 */
    fun openCamera(): Boolean {
        if (app.checkSelfPermission(Manifest.permission.CAMERA) != PackageManager.PERMISSION_GRANTED) {
            camera.failDenied()
            return false
        }
        cameraAutoPending = false
        return camera.open()
    }

    fun closeCamera() = camera.stop()

    /** 切换前置/后置摄像头；正在共享时原地切换采集镜头。 */
    fun setCameraFront(front: Boolean) = camera.setFront(front)

    fun cameraPermissionDenied() = camera.failDenied()

    private val sender = InputSender { events -> if (!viewOnly) command { Commands.input(it, events) } }

    fun start() {
        // 解码器能力探测很慢：如果这次连接开始后才探测完，拿到结果再重新选一次编码格式。
        VideoDecoder.onDecodableReady {
            scope.launch {
                if (!closed && hello.value != null) negotiate(hello.value?.codecs ?: Codec.PRIORITY)
            }
        }
        // 等的被控端上线了 / 与服务器重新连上了：叫醒等待中的连接线程
        scope.launch {
            client.hostOnline.collect { if (it == code) signal() }
        }
        scope.launch {
            var was: ServerState? = null
            client.server.collect {
                if (it is ServerState.Connected && was !is ServerState.Connected) signal()
                was = it
            }
        }
        thread(name = "airhand-session") { run() }
    }

    // ───────────────────────────── 连接 ─────────────────────────────

    private fun signal() = synchronized(wake) {
        woken = true
        wake.notifyAll()
    }

    /** 最多等 `ms`，被 [signal] 叫醒时提前返回 */
    private fun sleep(ms: Long) = synchronized(wake) {
        if (!woken && !closed) wake.wait(ms)
        woken = false
    }

    private fun run() {
        client.acquire()
        try {
            // 首次枚举系统解码器可能很慢，放到后台探测；连接先按已知能力（未探测完时用 H.264）走，
            // 探测完再重新协商，不能让它把“手动输入控制码 -> 弹配对码”卡十几秒。
            VideoDecoder.warmUp()
            val codec = pickCodec(Codec.PRIORITY)
            quality.value = quality.value.copy(codec = codec)
            var attempts = 0
            while (!closed) {
                val serverProblem = waitServer(if (connectedOnce) Long.MAX_VALUE else FIRST_SERVER_WAIT_MS)
                if (closed) break
                if (serverProblem != null) {
                    _phase.value = Phase.Failed(serverProblem)
                    break
                }
                val h = client.handle()
                val settings = currentSettings()
                sentSettings = settings
                // 开始时的画质和要不要声音在端到端握手里就告诉对方：它一开始就按这个建编码器
                val withAudio = audioOn.value && !background
                sentAudio = withAudio
                // 防窥模式也在握手里就说：断线重连时对方一直保持着，它的屏幕不会在重连的间隙露出来
                val cmd = Commands.connect(code, resume, settings, hostKey, pairing, withAudio, privacyWanted,
                    viewOnly = viewOnly, extension = extension, route = app.settings.value.route)
                val r = runCatching { JSONObject(Native.ctlCall(h, cmd.toString())) }
                    .getOrElse { JSONObject().put("err", JSONObject().put("kind", "failed").put("detail", it.toString())) }
                if (closed) {
                    r.optJSONObject("ok")?.let { Native.ctlCall(h, Commands.disconnect(it.getInt("sid")).toString()) }
                    break
                }
                val ok = r.optJSONObject("ok")
                if (ok != null) {
                    attempts = 0
                    onConnected(h, ok)
                    val end = pump(h, ok.getInt("sid")) ?: break
                    sid = -1
                    // 重连的 Hello 早于新画面。不能因为上一条连接有过视频就重新接管系统快捷键。
                    videoSize.value = null
                    mic.stop(reset = true)
                    camera.stop(reset = true)
                    hostMute.value = null
                    extensionDisplay.update { it?.let { display -> ExtensionDisplay(display.size) } }
                    resetPrivacy()
                    resetGamepads()
                    decoder.resetStream()
                    stats.value = null
                    stopAudio()
                    if (closed) break
                    if (!end.second) {
                        // 对方拒绝 / 没回应 / 断开了我们：第一次就没进去的话回到首页说明原因
                        _phase.value = if (connectedOnce) Phase.Ended(end.first) else Phase.Failed(end.first)
                        break
                    }
                    _phase.value = Phase.Reconnecting(end.first)
                    sleep(RETRY_MS)
                    continue
                }
                val p = Problem.parse(r.optJSONObject("err"))
                attempts++
                when (p.kind) {
                    // 带着凭证（我的设备里保存的、或者断线重连）而对方不在线：等它。凭证作废了的话服务器回答的是
                    // kicked（见下面），所以不用再拿控制码试一次——那样会算一次猜错，占掉这个 IP 的额度
                    "hostOffline" -> {
                        _phase.value = Phase.WaitingHost(p)
                        // 对方上线时服务器通知（signal）；保险起见隔一会儿也再问一次
                        sleep(OFFLINE_RECHECK_MS)
                    }
                    // 重连凭证作废了（对方断开过所有控制端，或者换了控制码）：还没连上过（从我的设备打开）就丢掉凭证、
                    // 用控制码直接连；连上过就不再自动重连
                    "kicked" -> {
                        val retryPlain = resume != null && !connectedOnce
                        resume = null
                        if (retryPlain) continue
                        _phase.value = if (connectedOnce) Phase.Ended(p) else Phase.Failed(p)
                        break
                    }
                    "notConnected", "serverTimeout", "serverLost" -> {
                        if (!connectedOnce && attempts >= 3) {
                            _phase.value = Phase.Failed(p)
                            break
                        }
                        if (connectedOnce) _phase.value = Phase.Reconnecting(p)
                        sleep(RETRY_MS * 2)
                    }
                    else -> {
                        _phase.value = if (connectedOnce) Phase.Ended(p) else Phase.Failed(p)
                        break
                    }
                }
            }
        } catch (e: Exception) {
            Log.e(TAG, "session thread failed", e)
            _phase.value = Phase.Failed(Problem("failed", e.toString()))
        } finally {
            mic.stop(reset = true)
                    camera.stop(reset = true)
            stopAudio()
            client.release()
            if (closed) _phase.value = Phase.Closed
        }
    }

    /** 等到连上服务器。返回 null 表示连上了；第一次连接时等不到就返回原因 */
    private fun waitServer(limitMs: Long): Problem? {
        val start = SystemClock.elapsedRealtime()
        while (!closed) {
            when (val s = client.server.value) {
                is ServerState.Connected -> if (client.handle() != 0L) return null
                is ServerState.Disconnected -> {
                    // 版本不一致、证书不对、设置写错了：等下去也不会好
                    if (!connectedOnce && s.reason.kind in listOf("incompatible", "certMismatch", "failed")) return s.reason
                    if (SystemClock.elapsedRealtime() - start > limitMs) return s.reason
                }
                else -> if (SystemClock.elapsedRealtime() - start > limitMs) return Problem("serverTimeout")
            }
            Thread.sleep(100)
        }
        return null
    }

    /** 服务器给出的对方名称和系统，开始会话时记进"我的设备" */
    private var grantName = ""
    private var grantOs = ""

    /** 连上了被控端（还没开始：对方可能要先问它的用户，见 [onHello]） */
    private fun onConnected(h: Long, ok: JSONObject) {
        handle = h
        sid = ok.getInt("sid")
        _access.value = Access(viewOnly)
        // 光标的槽位是被控端为一个会话分配的：新的会话从头开始
        cursorSlots.clear()
        hostMute.value = null
        // 防窥模式：对方在 Hello 之后重新说（要不要开着已经在握手里告诉它了）；手柄也是
        resetPrivacy()
        resetGamepads()
        resume = Resume.fromJson(ok.optJSONArray("resume")) ?: resume
        // 端到端握手确认过的对方公钥：之后重连只认它；配对码用过了
        ok.optString("hostKey").takeIf { it.isNotBlank() }?.let { hostKey = it }
        safety.value = ok.optString("safety").takeIf { it.isNotBlank() }
        pairing = null
        grantName = ok.optString("hostName")
        grantOs = ok.optString("hostOs")
        if (grantName.isNotBlank() && saved?.alias.isNullOrBlank()) hostName.value = grantName
        hostOs.value = grantOs
        // 开始时要不要声音已经在握手里告诉对方了；连接期间变了（例如切到了后台）再告诉它（对方同意之前只是记下来）
        if (audioOn.value && !background) startAudio(tell = !sentAudio) else if (sentAudio) command { Commands.audio(it, false) }
        if (background) applyBackground()
        Log.i(TAG, "connected to $code ($grantName, $grantOs)")
    }

    /** 会话开始（对方同意了，或者不需要同意） */
    private fun onHello() {
        app.devices.connected(server, code, grantName, grantOs, resume ?: "", hostKey)
        connectedOnce = true
        _phase.value = Phase.Live
    }

    /** 读会话数据直到会话结束。返回 (原因, 是否重连)；用户关闭时返回 null */
    private fun pump(h: Long, sid: Int): Pair<Problem, Boolean>? {
        var quickNulls = 0
        val buffers = VideoBuffers()
        var spare: ByteArray? = null
        val videoBytes = IntArray(1)
        val ack: (Int) -> Unit = { seq -> Native.ctlAck(h, sid, seq) }
        while (!closed) {
            if (client.handle() != h) return Problem("serverLost", "connection restarted") to true
            if (spare == null) spare = buffers.borrow()
            val t0 = SystemClock.elapsedRealtime()
            val b = Native.ctlPollSession(h, sid, 250, spare, videoBytes)
            if (b == null) {
                // 队列不在了（不应该发生）：别空转
                if (SystemClock.elapsedRealtime() - t0 < 50 && ++quickNulls > 20) return Problem("sessionEnded") to true
                continue
            }
            quickNulls = 0
            if (b.isEmpty()) continue
            if (b[0] == '{'.code.toByte()) {
                val e = runCatching { JSONObject(String(b, Charsets.UTF_8)) }.getOrNull() ?: continue
                if (e.optString("type") == "closed") {
                    Native.ctlCall(h, Commands.disconnect(sid).toString())
                    return Problem.parse(e.optJSONObject("reason")) to e.optBoolean("retry", true)
                }
                handleEvent(e)
                continue
            }
            val kind = Media.kind(b)
            if (kind == Media.VIDEO) {
                val v = Media.video(b)
                if (v == null || v.codec !in Codec.ANDROID) {
                    // 未知或 Android 不支持的格式也要确认，否则会堵住对方的在途窗口。数组没交出去，可以继续用。
                    ack(Media.seq(b))
                    continue
                }
                val previous = videoSize.value
                if (previous?.first != v.width || previous.second != v.height) videoSize.value = v.width to v.height
                // 只有 JNI 用了这块数组才移交所有权。大帧、音频、事件都不消耗备用数组。
                val packet = if (b === spare) {
                    spare = null
                    VideoPacket(v, b, videoBytes[0], buffers, ack)
                } else {
                    VideoPacket(v, b, b.size, null, ack)
                }
                decoder.submit(packet)
            } else {
                handlePacket(kind, b)
            }
        }
        return null
    }

    /** 光标和声音包（格式见 [Media]） */
    private fun handlePacket(kind: Int, b: ByteArray) {
        when (kind) {
            Media.CURSOR -> {
                val c = Media.cursor(b)
                val s = c.shape
                // 新的形状存进槽位；只带槽位的（例如动画光标的下一帧）用槽位里已有的，万一没有就保持原样
                val shape = when {
                    s != null -> cursorBitmap(b, s.width, s.height)
                        ?.let { CursorState(c.visible, it, s.hotX, s.hotY) }
                        ?.also { cursorSlots[c.slot] = it }
                    c.cached -> cursorSlots[c.slot]
                    else -> null
                }
                cursor.value = (shape ?: cursor.value).copy(visible = c.visible, inFrame = c.inFrame)
            }
            Media.AUDIO -> {
                val a = Media.audio(b)
                val o = Media.payload(b)
                audio?.submit(AudioPacket(a.start, a.captureUs, b, o, b.size - o, System.nanoTime()))
            }
        }
    }

    private fun handleEvent(e: JSONObject) {
        when (e.optString("type")) {
            "hello" -> {
                val codecs = e.optJSONArray("codecs").strings().mapNotNull { Codec.fromWire(it) }
                val h = HostHello(
                    hostname = e.optString("hostname"),
                    os = e.optString("os"),
                    version = e.optString("version"),
                    displays = DisplayInfo.parseList(e.optJSONArray("displays")),
                    current = e.optInt("current"),
                    codecs = codecs,
                    platform = OsKind.fromWire(e.optString("platform")),
                    touch = e.optBoolean("touch"),
                    actions = e.optJSONArray("actions").strings().mapNotNull { SystemAction.fromWire(it) },
                )
                hello.value = h
                if (h.platform == OsKind.IOS) applyAccess(Access(true, locked = true))
                onHello()
                displays.value = h.displays
                currentDisplay.value = h.current
                if (h.hostname.isNotBlank() && saved?.alias.isNullOrBlank()) hostName.value = h.hostname
                // 用户选的格式；自动时选双方都支持的压缩率最高的格式（对方能编码、本机能硬件解码）
                negotiate(codecs)
            }
            "viewOnly" -> {
                if (extension != null) return
                val locked = e.optBoolean("locked") || os == OsKind.IOS
                applyAccess(Access(locked || e.optBoolean("on"), locked))
            }
            "encoder" -> encoder.value = EncoderInfo(
                Codec.fromWire(e.optString("codec")) ?: Codec.H264,
                e.optString("name"),
                e.optBoolean("hardware"),
                e.optInt("width"),
                e.optInt("height"),
            )
            "displays" -> {
                displays.value = DisplayInfo.parseList(e.optJSONArray("displays"))
                currentDisplay.value = e.optInt("current")
                // 转了屏 / 换了屏幕：按新的尺寸重新算解码器放不放得下
                frameLimit = null
                refreshSettings()
            }
            "stats" -> stats.value = Stats(
                fps = e.optDouble("fps").toFloat(),
                kbps = e.optDouble("kbps").toFloat(),
                rttMs = if (e.isNull("rttMs")) null else e.optDouble("rttMs").toFloat(),
                width = e.optInt("width"),
                height = e.optInt("height"),
                direct = e.optBoolean("direct"),
                route = e.optJSONObject("route")?.let { RouteStats.parse(it) },
                jitterMs = if (e.isNull("jitterMs")) null else e.optDouble("jitterMs").toFloat(),
                stallPct = e.optDouble("stallPct").toFloat(),
            )
            "notice" -> {
                val o = e.optJSONObject("notice") ?: return
                val n = Notice(
                    o.optString("kind"), o.optStringOrNull("detail"), o.optBoolean("screen"), o.optBoolean("input"),
                    o.optBoolean("active"),
                )
                val m = notices.value.toMutableMap()
                when (n.kind) {
                    "captureRecovered" -> m.remove("capture")
                    "audioRecovered" -> m.remove("audio")
                    "captureFailed" -> m["capture"] = n
                    "audioFailed" -> m["audio"] = n
                    "missingPermissions" -> if (!n.screen && !n.input) m.remove("permissions") else m["permissions"] = n
                    // 对方 Mac 走 Wi-Fi、AWDL 开着：插上网线、暂停了 AWDL 时撤下
                    "awdl" -> if (n.active) m["awdl"] = n else m.remove("awdl")
                    else -> m[n.kind] = n
                }
                notices.value = m
            }
            "clipboard" -> {
                if (viewOnly) return
                val text = e.optString("text")
                if (text.isNotEmpty()) {
                    scope.launch {
                        if (viewOnly) return@launch
                        app.clipboard.write(text)
                        _clipboard.tryEmit(text)
                    }
                }
            }
            // 对方复制了文件：换一个 key，放进手机的剪贴板（别的应用读的时候才取），通知里可以保存到下载
            "clipboardFiles" -> {
                if (viewOnly) return
                val h = handle
                val s = sid
                val items = e.optJSONArray("items") ?: return
                if (h == 0L || s < 0) return
                scope.launch(Dispatchers.IO) {
                    val clip = e.optInt("clip")
                    Trace.log("files", "对方复制了文件：clip=$clip 项数=${items.length()}")
                    val cmd = JSONObject().put("cmd", "remoteFiles").put("sid", s).put("clip", clip)
                    val text = runCatching { Native.ctlCall(h, cmd.toString()) }.getOrElse {
                        Trace.log("files", "remoteFiles 调用失败", it)
                        return@launch
                    }
                    val r = runCatching { JSONObject(text) }.getOrElse {
                        Trace.log("files", "remoteFiles 回的东西看不懂：$text")
                        return@launch
                    }
                    val key = if (r.has("ok")) r.getLong("ok") else -1L
                    if (key < 0) {
                        Trace.log("files", "对方那边取不到这批文件：$text")
                        return@launch
                    }
                    lastFilesKey = key
                    ClipFiles.apply(app, key, items)
                }
            }
            "fileError" -> Log.w(TAG, "a clipboard file couldn't be transferred: ${e.optString("name")} (${e.optString("error")})")
            "virtualDisplays" -> {
                if (viewOnly || extension != null) return
                virtualDisplayCount.value = e.optInt("count")
                virtualDisplayMax.value = e.optInt("max")
            }
            "virtualDisplay" -> {
                if (viewOnly) return
                virtualDisplay.value = e.optJSONObject("status")?.let { v ->
                    val p = v.optJSONObject("settings") ?: return@let null
                    VirtualDisplay(
                        ExtensionResolution(p.optInt("width"), p.optInt("height"), p.optBoolean("follow")),
                        p.optInt("scale"), v.optString("state"), v.optInt("width"), v.optInt("height"), v.optInt("scale"),
                    )
                }
            }
            "extension" -> {
                val state = ExtensionState.fromWire(e.optStringOrNull("state"))
                val wide = e.opt("landscape") as? Boolean
                val position = ExtensionPosition.fromWire(e.optStringOrNull("position"))
                extensionDisplay.update { old ->
                    old?.let {
                        val size = if (wide == null) it.size else it.size.oriented(wide)
                        ExtensionDisplay(
                            if (state == ExtensionState.ON && position != null) size.copy(position = position) else size,
                            state, supported = wide != null, shared = e.optBoolean("shared"), positionSupported = position != null,
                        )
                    }
                }
            }
            "hostMute" -> {
                if (viewOnly) return
                val state = HostMute(e.optBoolean("on"), e.optBoolean("failed"))
                val first = hostMute.value == null
                hostMute.value = state
                if (first && hostMuteWanted && !state.on) setHostMute(true) else hostMuteWanted = state.on
            }
            "mic" -> {
                if (viewOnly || mode == Mode.TV || closed) return
                mic.offer(MicState.fromWire(e.optStringOrNull("state")), e.optStringOrNull("detail"))
            }
            "camera" -> {
                if (viewOnly || mode == Mode.TV || closed) return
                val gen = e.optInt("generation")
                val state = CameraState.fromWire(e.optStringOrNull("state")) ?: return
                camera.offer(gen, state, e.optStringOrNull("detail"))
                if (gen == 0 && state == CameraState.AVAILABLE && cameraAutoPending && !background) {
                    cameraAutoPending = false
                    if (app.checkSelfPermission(Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED) camera.open()
                    else camera.failDenied()
                }
            }
            "privacy" -> {
                if (mode != Mode.CONTROL) return
                val s = PrivacyState.fromWire(e.optStringOrNull("state"))
                privacyDeclined.value = privacyState.value == null && privacyWanted && !s.active
                // 开关跟着对方说的变：别的控制端打开 / 关掉了、没能打开，都以对方的为准
                privacyWanted = s.active
                privacyDetail.value = e.optStringOrNull("detail")
                privacyState.value = s
            }
            "gamepad" -> {
                if (viewOnly) return
                gamepadDetail.value = e.optStringOrNull("detail")
                gamepadState.value = GamepadSupport.fromWire(e.optStringOrNull("state"))
            }
            "rumble" -> if (!viewOnly) onRumble?.invoke(e.optInt("pad"), e.optInt("large"), e.optInt("small"))
        }
    }

    /** 新的会话、会话断了：对方还没说它能不能接手柄（手柄照常给系统） */
    private fun resetGamepads() {
        gamepadState.value = null
        gamepadDetail.value = null
    }

    /** 对方最近发来的那批文件（[ClipFiles.offer] 的 key）：菜单里"从电脑下载文件"用它 */
    @Volatile
    var lastFilesKey: Long? = null
        private set

    /** 这里的手柄的输入（[Gamepads] 拼好的）：电视也发；`now=false` 的和后面的合并 */
    fun gamepad(events: List<Any>, now: Boolean) {
        if (!viewOnly && _phase.value == Phase.Live && gamepadEnabled.value) sender.send(events, now)
    }

    /** 把这里的手柄插到对方电脑上（开关）：关掉时对方拔掉它们 */
    fun setGamepadEnabled(on: Boolean) {
        if (viewOnly || gamepadEnabled.value == on) return
        if (!on && _phase.value == Phase.Live && gamepadState.value != null) {
            sender.send((0 until Gamepads.MAX_PADS).map { Input.gamepadRemoved(it) }, true)
        }
        gamepadEnabled.value = on
    }

    /** 新的会话、会话断了：对方还没说它的防窥模式（不显示开关）。要不要开着（[privacyWanted]）留着，重连时告诉对方 */
    private fun resetPrivacy() {
        virtualDisplay.value = null
        virtualDisplayCount.value = 0
        virtualDisplayMax.value = 0
        privacyDeclined.value = false
        privacyState.value = null
        privacyDetail.value = null
    }

    /** 现在能不能把手机上的文件放进对方的剪贴板（连着） */
    fun canOfferFiles() = !viewOnly && handle != 0L && sid >= 0 && !closed && _phase.value == Phase.Live

    /**
     * 手机上分享给 Airhand 的文件（[ClipFiles.offer]）：放进对方的剪贴板。文件描述符不管成不成都归这里：
     * 交给 Rust 就由 Rust 关（出错时也是），没连着时在这里关。没放成返回 false
     */
    fun offerFiles(files: JSONArray): Boolean {
        val h = handle
        val s = sid
        if (viewOnly || h == 0L || s < 0 || closed) {
            ClipFiles.closeFds(files)
            return false
        }
        val cmd = JSONObject().put("cmd", "offerFiles").put("sid", s).put("files", files)
        val text = runCatching { Native.ctlCall(h, cmd.toString()) }.getOrElse {
            Trace.log("files", "offerFiles 调用失败", it)
            return false
        }
        val ok = !text.contains("\"err\"")
        Trace.log("files", "offerFiles 回：$text（${if (ok) "收下了" else "没收下"}）")
        return ok
    }

    /**
     * 手机这边要问被控端磁盘的事（浏览 / 下载文件，见 [app.airhand.android.ui.session.DiskBrowser]）：
     * 发一条 ctl 命令，回包原样返回（`ok` 或 `err`）。**阻塞**（读对方磁盘、等它回答），要在 IO 线程调；
     * 没连着的时候返回 null
     */
    fun diskCall(cmd: JSONObject): JSONObject? {
        val h = handle
        val s = sid
        if (h == 0L || s < 0 || closed || _phase.value != Phase.Live) return null
        cmd.put("sid", s)
        val text = runCatching { Native.ctlCall(h, cmd.toString()) }.getOrElse {
            Trace.log("disk", "调用失败：$cmd", it)
            return null
        }
        val r = runCatching { JSONObject(text) }.getOrElse {
            Trace.log("disk", "回的东西看不懂：$text")
            return null
        }
        if (!r.has("ok")) Trace.log("disk", "$cmd 失败：$text")
        return r
    }

    private fun currentSettings(): Quality {
        val q = quality.value.let { it.copy(maxShort = decodableMaxShort(it)) }
        return if (background || filesOnly) q.copy(fps = minOf(q.fps, BACKGROUND_FPS)) else q
    }

    /**
     * 本机解码器放得下的短边上限。电视的硬件解码器常常只到 1080p，或者不认竖着的尺寸，
     * 竖屏手机原样的 1080×2400 发过来就一直黑屏：按对方屏幕的尺寸（和收到过的放不下的画面）缩小一些。
     * 双指放大着时先放宽到放大后需要的（见 [setZoom]，不会比画质设置里的低）。界面上的画质选择不变。
     */
    private fun decodableMaxShort(q: Quality): Int {
        var s = q.maxShort
        displays.value.firstOrNull { it.index == currentDisplay.value }?.let { d ->
            zoomShown?.let { (w, h) -> s = VideoFit.looser(s, VideoFit.zoomMaxShort(d.width, d.height, w, h)) }
            s = VideoDecoder.fitMaxShort(q.codec, d.width, d.height, s)
        }
        frameLimit?.let { (c, limit) -> if (c == q.codec) s = VideoFit.stricter(s, limit) }
        return s
    }

    /** 画面太大、本机解码器放不下（对方报的屏幕尺寸可能是逻辑尺寸，比实际画面小）：请对方缩小 */
    private fun onTooLarge(c: Codec, w: Int, h: Int) {
        val limit = VideoDecoder.fitMaxShort(c, w, h, 0)
        if (limit == 0) return
        val prev = frameLimit?.takeIf { it.first == c }?.second ?: 0
        frameLimit = c to VideoFit.stricter(prev, limit)
        Log.i(TAG, "${w}x$h doesn't fit the ${c.label} decoder, asking for a short side of at most ${frameLimit?.second}")
        refreshSettings()
    }

    /** 实际要发的设置变了（对方屏幕变了、解码器放不下）就发给对方 */
    private fun refreshSettings() {
        if (currentSettings() != sentSettings) sendSettings()
    }

    @Synchronized
    private fun sendSettings() {
        val s = currentSettings()
        sentSettings = s
        command { Commands.settings(it, s) }
    }

    // ───────────────────────────── 命令 ─────────────────────────────

    /** 给当前会话发命令（[Commands]，`make` 拿到会话的 sid）。没连上时丢掉 */
    private fun command(make: (sid: Int) -> JSONObject): Boolean {
        val h = handle
        val s = sid
        if (h == 0L || s < 0 || closed) return false
        val cmd = make(s)
        val r = Native.ctlCall(h, cmd.toString())
        if (r.contains("\"err\"")) {
            Log.w(TAG, "${cmd.optString("cmd")} failed: $r")
            return false
        }
        return true
    }

    fun setSurface(surface: Surface?) = decoder.setSurface(surface)

    internal val surfaceFrames get() = decoder.surfaceFrames

    /** 输入事件（触控、键盘）。`now=false` 的会和后面的鼠标移动合并 */
    fun input(events: List<Any>, now: Boolean = true) {
        if (_phase.value != Phase.Live || (mode != Mode.CONTROL && extensionDisplay.value?.state != ExtensionState.ON)) return
        sender.send(events, now)
        if (events.any { (it as? JSONObject)?.optString("type") == "releaseAll" }) onReleaseAll?.invoke()
    }

    @Synchronized
    fun setQuality(q: Quality) {
        // 编辑其它参数时即使后台刚回退，也不能切回之前的坏格式。
        quality.value = q.copy(codec = quality.value.codec)
        app.updateSettings { it.withQuality(q) }
        refreshSettings()
    }

    /**
     * 画面放大了 / 缩回去了（[RemoteView] 每次移动、缩放都会告诉这里，在主线程上）。
     * 放大时向对方要放大后看得清的分辨率（按档位，最多到原始分辨率，还要本机解码器放得下；码率上限不变，
     * 画面静止时几帧之内就补清楚），缩回去之后恢复画质设置里的。手指停下来一会儿才发，免得对方一直重建编码器
     */
    fun setZoom(zoomed: Boolean, shownW: Float, shownH: Float) {
        val want = if (zoomed) shownW to shownH else null
        if (want == zoomWanted) return
        zoomWanted = want
        zoomJob?.cancel()
        zoomJob = scope.launch {
            delay(ZOOM_SETTLE_MS)
            zoomShown = want
            refreshSettings()
        }
    }

    /** 双方都支持的编码格式（对方能编码、本机能硬件解码），压缩率从高到低；还没连上时为空 */
    fun usableCodecs(): List<Codec> = selection.available(hello.value?.codecs ?: emptyList())

    /** 要用的格式：用户在设置里选的（双方都支持时），否则双方都支持的压缩率最高的 */
    private fun pickCodec(host: List<Codec>) = selection.pick(host, Codec.fromWire(app.settings.value.codec))

    @Synchronized
    private fun negotiate(host: List<Codec>) {
        quality.value = quality.value.copy(codec = pickCodec(host))
        refreshSettings()
    }

    @Synchronized
    private fun onDecoderError(codec: Codec, why: String) {
        if (closed || background || sid < 0 || selection.rejected(codec)) return
        // 旧流的回调不能覆盖刚选的格式。对方也可能自行降为 H.264。
        if (codec != quality.value.codec && codec != Codec.H264) return
        val next = selection.reject(codec, hello.value?.codecs ?: Codec.PRIORITY)
        Log.w(TAG, "${codec.label}: $why; requesting ${next.label}")
        quality.value = quality.value.copy(codec = next)
        decoderFailure.value = codec
        refreshSettings()
    }

    /** 选编码格式（null = 自动）：记进设置，以后的会话（包括重连）也用它 */
    @Synchronized
    fun setCodec(c: Codec?) {
        app.updateSettings { it.copy(codec = c?.wire ?: "") }
        if (c != null) selection.retry(c)
        decoderFailure.value = null
        negotiate(hello.value?.codecs ?: Codec.PRIORITY)
        command { Commands.keyframe(it) }
    }

    fun configureVirtualDisplay(size: ExtensionResolution, scale: Int) {
        if (viewOnly || _phase.value != Phase.Live || virtualDisplay.value?.editable != true) return
        if (size != ExtensionResolution(0, 0) && (!size.valid || extension != null)) return
        command { Commands.virtualDisplay(it, size, scale) }
    }

    fun followExtension(follow: Boolean) {
        extensionDisplay.update { d ->
            if (d?.canRotate == true) d.copy(size = d.size.copy(follow = follow)) else d
        }
    }

    fun orientExtension(landscape: Boolean) {
        val display = extensionDisplay.value ?: return
        if (_phase.value != Phase.Live || !display.canRotate || display.size.landscape == landscape) return
        command { Commands.orientExtension(it, landscape) }
    }

    fun positionExtension(position: ExtensionPosition) {
        val display = extensionDisplay.value ?: return
        if (_phase.value != Phase.Live || !display.canMove || display.size.position == position) return
        command { Commands.positionExtension(it, position) }
    }

    /** 新建一块额外虚拟屏（加到被控端物理屏旁边，随后可在显示器列表里切换） */
    fun addVirtualDisplay() {
        if (viewOnly || extension != null || _phase.value != Phase.Live) return
        val max = virtualDisplayMax.value
        val count = virtualDisplayCount.value
        if (max <= 0 || count >= max) return
        command { Commands.virtualDisplays(it, count + 1) }
    }

    /** 移除最后新建的一块额外虚拟屏 */
    fun removeVirtualDisplay() {
        if (viewOnly || extension != null || _phase.value != Phase.Live) return
        val count = virtualDisplayCount.value
        if (count <= 0) return
        command { Commands.virtualDisplays(it, count - 1) }
    }

    fun selectDisplay(index: Int) {
        if (extension != null) return
        command { Commands.display(it, index) }
    }

    fun setAudio(on: Boolean) {
        audioOn.value = on
        if (on) startAudio() else stopAudio()
    }

    @Synchronized
    fun setViewOnly(on: Boolean) {
        val current = access.value
        if (current.locked != false || current.pending || current.viewOnly == on ||
            _phase.value != Phase.Live || mode == Mode.TV || extension != null) return
        // 禁止操作立即生效；恢复控制必须等待对方确认。
        applyAccess(current.copy(viewOnly = true, pending = true))
        command { Commands.viewOnly(it, on) }
    }

    @Synchronized
    private fun applyAccess(next: Access) {
        _access.value = next
        if (next.viewOnly) {
            mic.stop(reset = true)
                    camera.stop(reset = true)
            sender.clear()
            mouseLock.value = false
            captureShortcuts.value = false
            privacyWanted = false
            hostMuteWanted = false
            cameraAutoPending = false
            hostMute.value = null
            resetPrivacy()
            resetGamepads()
        }
    }

    fun setHostMute(on: Boolean) {
        if (viewOnly || hostMute.value == null) return
        hostMuteWanted = on
        command { Commands.hostMute(it, on) }
    }

    /**
     * 打开 / 关闭对方的防窥模式。实际保护范围由对方的 privacy 状态说明。
     * 先显示成正在打开 / 已关闭，对方换好了再说（Windows 换成虚拟显示器要几秒）。对方还没说它的状态时只记下来
     */
    fun setPrivacy(on: Boolean) {
        if (mode != Mode.CONTROL) return
        val s = privacyState.value
        if (s != null && !s.usable) return
        privacyWanted = on
        if (s == null || handle == 0L || sid < 0 || closed) return
        command { Commands.privacy(it, on) }
        privacyDetail.value = null
        privacyState.value = if (on) PrivacyState.STARTING else PrivacyState.OFF
    }

    @Synchronized
    fun setAvSync(on: Boolean) {
        avSyncOn.value = on
        app.updateSettings { it.copy(avSync = on) }
        sync.setEnabled(on && audio != null)
        decoder.refreshTiming()
    }

    /** `tell`：告诉对方开始发声音（连上的时候对方已经按握手里说的开始了，不用） */
    @Synchronized
    private fun startAudio(tell: Boolean = true) {
        if (closed || background || !audioOn.value) return
        if (audio == null) {
            audioError.value = null
            val token = sync.reset()
            audioToken = token
            sync.setEnabled(avSyncOn.value)
            audio = AudioPlayer(sync, token) { error ->
                synchronized(this) {
                    if (audioToken == token) {
                        audioError.value = error
                        audio = null
                        audioToken = sync.reset()
                        sync.setEnabled(false)
                        decoder.refreshTiming()
                    }
                }
            }
        }
        if (tell) command { Commands.audio(it, true) }
    }

    @Synchronized
    private fun stopAudio() {
        command { Commands.audio(it, false) }
        audio?.release()
        audio = null
        audioToken = sync.reset()
        sync.setEnabled(false)
        decoder.refreshTiming()
    }

    /** 把文本同步到对方的剪贴板（对方之后可以粘贴） */
    /** 系统操作（只有对方在 Hello 里列出的才发） */
    fun system(action: SystemAction) {
        if (hello.value?.actions?.contains(action) == true) input(listOf(Input.system(action)))
    }

    fun sendClipboard(text: String) {
        if (!viewOnly && text.isNotEmpty()) command { Commands.clipboard(it, text) }
    }

    /** 以键盘输入的方式把文本打到对方当前的输入框里 */
    fun typeText(text: String) {
        text.chunked(512).forEach { input(listOf(Input.text(it))) }
    }

    /** 立即重试（等对方上线时用户点了"重试"） */
    fun retryNow() = signal()

    /** 只要文件不要画面：画面降到 1 帧、声音关掉，带宽全留给文件 */
    fun setFilesOnly(on: Boolean) {
        if (filesOnly == on) return
        filesOnly = on
        refreshSettings()
        if (on) stopAudio()
    }

    /** 画面不在屏幕上（应用切到后台）：降到很低的帧率，回来时恢复并要一个关键帧 */
    fun setBackground(bg: Boolean) {
        if (background == bg) return
        background = bg
        if (bg) {
            mic.stop()
            camera.stop()
        }
        applyBackground()
    }

    private fun applyBackground() {
        sendSettings()
        if (background) stopAudio() else if (audioOn.value) startAudio()
    }

    fun close() {
        if (closed) return
        mic.stop(reset = true)
                    camera.stop(reset = true)
        closed = true
        signal()
        val (h, s) = handle to sid
        sender.release()
        if (h != 0L && s >= 0) {
            thread(name = "airhand-close") {
                Native.ctlCall(h, Commands.disconnect(s).toString())
            }
        }
        stopAudio()
        decoder.release()
        scope.cancel()
        if (_phase.value !is Phase.Failed) _phase.value = Phase.Closed
    }

    companion object {
        private const val TAG = "airhand"
        private const val FIRST_SERVER_WAIT_MS = 12_000L
        private const val RETRY_MS = 800L
        private const val OFFLINE_RECHECK_MS = 60_000L
        private const val BACKGROUND_FPS = 2

        /** 放大的手势停下来这么久才按新的大小要分辨率 */
        private const val ZOOM_SETTLE_MS = 400L

        /** 光标形状：头后面的 RGBA（非预乘）→ Bitmap */
        fun cursorBitmap(b: ByteArray, w: Int, h: Int): Bitmap? {
            var o = Media.payload(b)
            if (w == 0 || h == 0 || b.size < o + w * h * 4) return null
            val px = IntArray(w * h)
            for (i in px.indices) {
                px[i] = Color.argb(b[o + 3].toInt() and 0xff, b[o].toInt() and 0xff, b[o + 1].toInt() and 0xff, b[o + 2].toInt() and 0xff)
                o += 4
            }
            return Bitmap.createBitmap(px, w, h, Bitmap.Config.ARGB_8888)
        }
    }
}

private fun JSONArray?.strings(): List<String> = if (this == null) emptyList() else (0 until length()).map { optString(it) }
