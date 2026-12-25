package app.airhand.android.ui.session

import android.annotation.SuppressLint
import android.content.pm.ActivityInfo
import android.content.res.Configuration
import android.media.AudioManager
import android.os.Build
import android.os.Bundle
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.Surface
import android.view.WindowManager
import android.widget.Toast
import androidx.activity.compose.setContent
import androidx.annotation.RequiresApi
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.CloudOff
import androidx.compose.material.icons.outlined.LinkOff
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.lifecycle.lifecycleScope
import app.airhand.android.AirhandApp
import app.airhand.android.R
import app.airhand.android.controller.Gamepads
import app.airhand.android.controller.PadState
import app.airhand.android.controller.RemoteSession
import app.airhand.android.core.Code
import app.airhand.android.core.DisplayInfo
import app.airhand.android.core.ExtensionState
import app.airhand.android.core.OsKind
import app.airhand.android.data.VirtualMouse
import app.airhand.android.ui.AirhandActivity
import app.airhand.android.ui.Messages
import app.airhand.android.ui.theme.AirhandTheme
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.launch

/** 由本机决定方向时给 Android 的请求；null 表示跟随对方画面。 */
internal fun localOrientationRequest(autoRotate: Boolean, display: RemoteSession.VirtualDisplay?): Int? = when {
    autoRotate -> ActivityInfo.SCREEN_ORIENTATION_SENSOR
    // 虚拟屏跟随本机分辨率时保持当前方向，不能让对方的上一帧把手机转回去。
    display != null && display.size.follow && display.state != "shared" -> ActivityInfo.SCREEN_ORIENTATION_LOCKED
    else -> null
}

/**
 * 远程画面（全屏）。手机上可以操作（[PhoneSession]），电视上只看画面（[TvSession]）。
 *
 * 会话本身在 [RemoteSession] 里（属于整个应用），这个界面只是显示它：旋转、弹出键盘都不会重建，
 * 切到后台时会话降到很低的帧率，回来时马上恢复。离开这个界面（确认断开）才结束会话。
 *
 * 手机的方向由本机决定，或跟着对方的画面走（见 [ScreenOrientation]），菜单里可以换；电视一直横着。
 */
class SessionActivity : AirhandActivity(), RemoteView.Host {
    private val app get() = AirhandApp.instance
    private var session: RemoteSession? = null
    private lateinit var view: RemoteView
    private val keyboardOpen = mutableStateOf(false)
    private val orientation = ScreenOrientation()
    private val landscape = mutableStateOf(true)
    private var autoRotate = true
    private var localOrientation: Int? = ActivityInfo.SCREEN_ORIENTATION_SENSOR

    /** 从设备菜单「双栏互传」进来的：连上就把文件互传打开（只取一次，见 AirhandApp.pendingFiles） */
    private var openFiles = false
    private var manualLandscape: Boolean? = null

    /** 这台设备接着的手柄：对方能接时插到对方电脑上（见 [Gamepads]） */
    private var gamepads: Gamepads? = null

    /** 界面在前台（手柄的输入只在这时候来） */
    private val started = MutableStateFlow(false)

    /**
     * 窗口有焦点：通知栏、对话框、分屏时别的窗口拿走了焦点，手柄的按键、摇杆（包括正按着的那几个的松开）就不来了，
     * 这时也不把手柄交给对方（交出去之前让对方放回原位，见 [Gamepads.active]）
     */
    private val focused = MutableStateFlow(false)

    override val keyboard = KeyboardController(
        swapCtrlCommand = { session?.let { it.os == OsKind.MAC && it.swapCtrlCommand.value } == true },
    ) { events -> session?.input(events, true) }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        openFiles = app.pendingFiles.also { app.pendingFiles = false }
        val s = app.session.value
        if (s == null) {
            finish()
            return
        }
        session = s
        if (openFiles) {
            // 只有文件没有画面：画面请求降到 1 帧，带宽留给传输
            s.setFilesOnly(true)
        }
        val tv = s.mode == RemoteSession.Mode.TV || AirhandApp.isTv(this)
        volumeControlStream = AudioManager.STREAM_MUSIC
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        WindowCompat.setDecorFitsSystemWindows(window, false)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            window.attributes.layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES
        }
        WindowInsetsControllerCompat(window, window.decorView).apply {
            hide(WindowInsetsCompat.Type.systemBars())
            systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
        }
        view = RemoteView(this, this).apply {
            interactive = !tv && !s.viewOnly
        }
        // 横竖屏：默认跟随手机重力感应自动旋转，也可在设置里关闭改为跟随对方画面方向，或菜单里手动切换；电视保持横屏
        if (AirhandApp.isTv(this)) {
            requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
        } else if (s.extension != null) {
            // 扩展屏由本机决定方向，不能再让上一帧视频或对方主屏把手机转回去。
            lifecycleScope.launch {
                s.extensionDisplay.filterNotNull().collect { display ->
                    if (display.canRotate) manualLandscape = null
                    applyOrientation()
                }
            }
        } else {
            localOrientation = localOrientationRequest(app.settings.value.autoRotate, s.virtualDisplay.value)
            remoteSize(s.videoSize.value, s.displays.value, s.currentDisplay.value)?.let { (w, h) -> orientation.remote(w, h) }
            applyOrientation()
            lifecycleScope.launch {
                combine(app.settings.flow, s.virtualDisplay) { settings, display ->
                    localOrientationRequest(settings.autoRotate, display)
                }.collect { request ->
                    if (localOrientation != request) {
                        localOrientation = request
                        manualLandscape = null
                        applyOrientation()
                    }
                }
            }
            lifecycleScope.launch {
                combine(s.videoSize, s.displays, s.currentDisplay, ::remoteSize).filterNotNull().collect { (w, h) ->
                    orientation.remote(w, h)
                    if (localOrientation == null) applyOrientation()
                }
            }
        }
        // 对方复制了文本：已经写进本机剪贴板，提示一下
        lifecycleScope.launch {
            s.clipboardIn.collect { Toast.makeText(this@SessionActivity, R.string.clipboard_received, Toast.LENGTH_SHORT).show() }
        }
        val pads = startGamepads(s)
        setContent {
            AirhandTheme(dark = true) {
                if (tv) {
                    TvSession(s, view, pads, onExit = ::exit)
                } else {
                    // 设备菜单点「双栏互传」进来的：只有文件，不显示远程画面
                    if (openFiles) {
                        FilesOnlyScreen(s, onExit = ::exit)
                    } else {
                        PhoneSession(
                            s,
                            view,
                            keyboard,
                            keyboardOpen,
                            landscape.value,
                            onRotate = ::rotate,
                            onExit = ::exit,
                        )
                    }
                }
            }
        }
    }

    /**
     * 手柄：会话连着、对方说了它能不能接、开关打开、界面在前台时拦下手柄的输入：对方能接就发给它，
     * 接不了就在按下按钮时说一声为什么（每次对方的说法变了只说一次）。游戏让它震动时这里跟着震。
     * 游戏按键里画面上的手柄也交给它（[onScreenPad]）：开关关着、对方没说它能不能接（旧版本）时按下也说一声
     */
    private fun startGamepads(s: RemoteSession): Gamepads {
        val pads = Gamepads(this) { events, now -> s.gamepad(events, now) }
        gamepads = pads
        s.onRumble = pads::rumble
        s.onReleaseAll = { runOnUiThread { pads.resync() } }
        var told = false
        pads.onRefused = {
            val st = s.gamepadState.value
            if (!told && st != null) {
                told = true
                val hint = Messages.gamepadHint(this, st, s.os, s.gamepadDetail.value)
                Toast.makeText(this, getString(R.string.gamepad_refused, hint), Toast.LENGTH_LONG).show()
            }
        }
        var screenTold = false
        pads.onScreenIdle = {
            val text = when {
                s.phase.value != RemoteSession.Phase.Live -> null
                !s.gamepadEnabled.value -> R.string.gamepad_screen_off
                s.gamepadState.value == null -> R.string.gamepad_screen_unknown
                else -> null
            }
            if (!screenTold && text != null) {
                screenTold = true
                Toast.makeText(this, text, Toast.LENGTH_LONG).show()
            }
        }
        lifecycleScope.launch {
            combine(s.phase, s.gamepadState, s.gamepadEnabled, started, focused) { phase, st, on, fg, focus ->
                Triple(phase == RemoteSession.Phase.Live && st != null && on && fg && focus, st, on)
            }.collect { (active, st, _) ->
                pads.refuse = st?.usable != true
                pads.active = active
                if (st == null) told = false
                // 开关、对方的说法变了：画面上的手柄再发不出去时重新说
                screenTold = false
            }
        }
        lifecycleScope.launch { pads.pads.collect { s.localPads.value = it } }
        return pads
    }

    /** 对方画面的尺寸：收到的画面；还没收到时用对方当前显示器的尺寸 */
    private fun remoteSize(video: Pair<Int, Int>?, displays: List<DisplayInfo>, current: Int): Pair<Int, Int>? =
        video ?: displays.firstOrNull { it.index == current }?.let { it.width to it.height }

    private fun applyOrientation() {
        val size = session?.extension
        val manual = manualLandscape ?: size?.takeUnless { it.follow || it.width == it.height }?.landscape
        val local = localOrientation
        if (local != null && manual == null) {
            requestedOrientation = local
            landscape.value = resources.configuration.orientation == Configuration.ORIENTATION_LANDSCAPE
            return
        }
        val wantLandscape = manual ?: orientation.landscape
        landscape.value = wantLandscape
        requestedOrientation = if (wantLandscape) {
            ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
        } else {
            ActivityInfo.SCREEN_ORIENTATION_SENSOR_PORTRAIT
        }
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        if (!AirhandApp.isTv(this)) {
            landscape.value = newConfig.orientation == Configuration.ORIENTATION_LANDSCAPE
        }
    }

    /** 菜单里的“切到竖屏 / 切到横屏”：手动切到另一个方向 */
    private fun rotate() {
        val s = session
        val display = s?.extensionDisplay?.value
        if (s != null && display?.canRotate == true) {
            s.followExtension(false)
            s.orientExtension(!display.size.landscape)
            return
        }
        if (localOrientation != null) {
            manualLandscape = !landscape.value
        } else {
            orientation.toggle()
        }
        applyOrientation()
    }

    /** 结束会话并离开 */
    fun exit() {
        session?.let { app.endSession(it) }
        finish()
    }

    override fun onStart() {
        super.onStart()
        session?.setBackground(false)
        started.value = true
    }

    override fun onStop() {
        super.onStop()
        session?.setBackground(true)
        started.value = false
    }

    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        focused.value = hasFocus
    }

    /** 多屏时不同显示器上的窗口可以同时有焦点。只有用户正在操作的 Activity 才能请求过滤按键。 */
    @RequiresApi(Build.VERSION_CODES.Q)
    override fun onTopResumedActivityChanged(isTopResumedActivity: Boolean) {
        super.onTopResumedActivityChanged(isTopResumedActivity)
        if (::view.isInitialized) view.topResumed = isTopResumedActivity
    }

    /**
     * 不是从界面上离开的（[exit]）却要结束了：在最近任务里把应用划掉了，而进程还活着（例如本机正在被控，前台服务撑着进程）。
     * 这时没人看得到画面、也没处点断开，会话不能留在后台一直连着（对方开着防窥的话一直黑屏、本机的人用不了）：
     * 正常断开，对方马上锁屏、退出防窥。进程直接被杀掉时走不到这里，对方等它断线（见被控端的 ending）。
     * 转屏等配置变化重建界面时不算
     */
    override fun onDestroy() {
        val s = session
        gamepads?.release()
        if (s != null && s.onRumble != null) {
            s.onRumble = null
            s.onReleaseAll = null
        }
        if (s != null && isFinishing && !isChangingConfigurations && app.session.value === s) {
            android.util.Log.i("airhand", "the session screen went away (task removed), disconnecting")
            app.endSession(s)
        }
        super.onDestroy()
    }

    /**
     * 外接键盘：连上了就发给对方，不管焦点在哪个视图上（[RemoteView.hardwareKey]）。这里已经在输入法之后：
     * 输入法要的键（打拼音）照样给它，Ctrl / ⌘ 的组合键在它之前就发了（[RemoteView.onKeyPreIme]）。
     * 连接中、断线时不拦：盖在画面上的按钮还能用键盘操作。
     *
     * RestrictedApi：androidx 的 ComponentActivity 把它重写的这个方法标成了库内部的，其实是 Activity 的公开方法，重写、调用 super 都没问题
     */
    @SuppressLint("RestrictedApi")
    override fun dispatchKeyEvent(event: KeyEvent): Boolean {
        // 手柄的按键先给手柄（对方能接时）：方向键不要变成键盘的方向键
        if (gamepads?.key(event) == true) return true
        if (::view.isInitialized && session?.phase?.value == RemoteSession.Phase.Live && view.hardwareKey(event)) return true
        return super.dispatchKeyEvent(event)
    }

    /** 手柄的摇杆、扳机（对方能接时）；别的（鼠标、触控板）照常给画面 */
    override fun dispatchGenericMotionEvent(ev: MotionEvent): Boolean {
        if (gamepads?.motion(ev) == true) return true
        return super.dispatchGenericMotionEvent(ev)
    }

    override fun onSurface(surface: Surface?) {
        session?.setSurface(surface)
    }

    override fun onZoom(zoomed: Boolean, shownW: Float, shownH: Float) {
        session?.setZoom(zoomed, shownW, shownH)
    }

    override fun onInput(events: List<Any>, now: Boolean) {
        session?.input(events, now)
    }

    override fun onToggleKeyboard() {
        keyboardOpen.value = !keyboardOpen.value
    }

    override fun onScreenPad(state: PadState?, rumble: Boolean) {
        gamepads?.screen(state, rumble)
    }

    override fun onMouseMoved(mouse: VirtualMouse) {
        session?.let { app.games.setDevice(it.deviceId, mouse = mouse) }
    }
}

/**
 * 会话不在正常显示时盖在画面上的说明：正在连接、断线重连、等对方上线、已结束。
 * 返回 true 表示盖住了（画面不可操作）。
 */
@Composable
fun SessionStatus(session: RemoteSession, big: Boolean, onExit: () -> Unit): Boolean {
    val ctx = LocalContext.current
    val phase by session.phase.collectAsState()
    val video by session.videoSize.collectAsState()
    val name by session.hostName.collectAsState()
    val extension = session.extensionDisplay.collectAsState().value?.state
    val who = name.ifBlank { Code.format(session.code) }
    LaunchedEffect(phase) { if (phase is RemoteSession.Phase.Closed) onExit() }

    data class St(val busy: Boolean, val title: String, val detail: String?, val icon: Boolean, val ended: Boolean, val scrim: Boolean)

    val st: St? = when (val p = phase) {
        RemoteSession.Phase.Connecting -> St(true, ctx.getString(R.string.session_connecting, who), null, false, false, true)
        RemoteSession.Phase.Live -> when {
            session.extension != null && extension != ExtensionState.ON -> {
                val hint = when (extension) {
                    null, ExtensionState.STARTING -> R.string.extension_starting
                    ExtensionState.PRIVACY -> R.string.extension_privacy
                    ExtensionState.UNAVAILABLE -> R.string.problem_extension_unavailable
                    else -> R.string.extension_failed
                }
                val starting = hint == R.string.extension_starting
                St(starting, ctx.getString(R.string.extension_mode), ctx.getString(hint), false, !starting, true)
            }
            video == null -> St(true, ctx.getString(R.string.session_waiting_video), null, false, false, false)
            else -> null
        }
        is RemoteSession.Phase.Reconnecting -> St(true, ctx.getString(R.string.session_reconnecting), Messages.problem(ctx, p.reason), false, false, true)
        is RemoteSession.Phase.WaitingHost -> St(true, ctx.getString(R.string.session_waiting_host, who), ctx.getString(R.string.session_waiting_host_detail), true, false, true)
        is RemoteSession.Phase.Ended -> St(false, ctx.getString(R.string.session_ended), Messages.problem(ctx, p.reason), true, true, true)
        is RemoteSession.Phase.Failed -> St(false, ctx.getString(R.string.session_ended), Messages.problem(ctx, p.reason), true, true, true)
        RemoteSession.Phase.Closed -> null
    }
    AnimatedVisibility(st != null, enter = fadeIn(), exit = fadeOut()) {
        val s = st ?: return@AnimatedVisibility
        val focus = androidx.compose.runtime.remember { FocusRequester() }
        Box(
            Modifier
                .fillMaxSize()
                .background(if (s.scrim) Color.Black.copy(alpha = 0.72f) else Color.Transparent),
            contentAlignment = Alignment.Center,
        ) {
            Column(
                Modifier
                    .widthIn(max = if (big) 640.dp else 420.dp)
                    .padding(32.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.Center,
            ) {
                when {
                    s.busy && !s.icon -> CircularProgressIndicator(Modifier.size(if (big) 56.dp else 40.dp), color = Color.White)
                    s.ended -> Icon(Icons.Outlined.LinkOff, null, tint = Color.White, modifier = Modifier.size(if (big) 64.dp else 48.dp))
                    else -> Icon(Icons.Outlined.CloudOff, null, tint = Color.White, modifier = Modifier.size(if (big) 64.dp else 48.dp))
                }
                Spacer(Modifier.height(20.dp))
                Text(
                    s.title,
                    color = Color.White,
                    style = if (big) MaterialTheme.typography.headlineMedium else MaterialTheme.typography.titleMedium,
                    textAlign = TextAlign.Center,
                )
                s.detail?.let {
                    Spacer(Modifier.height(8.dp))
                    Text(
                        it,
                        color = Color.White.copy(alpha = 0.75f),
                        style = MaterialTheme.typography.bodyMedium,
                        fontSize = if (big) 18.sp else 14.sp,
                        textAlign = TextAlign.Center,
                    )
                }
                Spacer(Modifier.height(24.dp))
                if (s.ended) {
                    Button(onClick = onExit, modifier = Modifier.focusRequester(focus), shape = RoundedCornerShape(24.dp)) {
                        Text(stringResource(R.string.back))
                    }
                } else if (s.scrim) {
                    if (phase is RemoteSession.Phase.WaitingHost) {
                        OutlinedButton(onClick = { session.retryNow() }) { Text(stringResource(R.string.retry)) }
                        Spacer(Modifier.height(8.dp))
                    }
                    OutlinedButton(onClick = onExit, modifier = Modifier.focusRequester(focus)) {
                        Text(stringResource(R.string.disconnect), color = Color.White)
                    }
                }
            }
        }
        LaunchedEffect(s.ended, s.scrim) {
            if (big && s.scrim) runCatching { focus.requestFocus() }
        }
    }
    return st != null && st.scrim
}
