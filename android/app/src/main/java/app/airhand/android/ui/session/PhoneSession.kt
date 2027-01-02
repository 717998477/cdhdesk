package app.airhand.android.ui.session

import android.Manifest
import android.content.pm.PackageManager
import android.view.HapticFeedbackConstants
import android.content.Intent
import android.widget.Toast
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import app.airhand.android.core.ClipFiles
import org.json.JSONArray
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.isImeVisible
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.ArrowBack
import androidx.compose.material.icons.outlined.FolderOpen
import androidx.compose.material.icons.outlined.ArrowDownward
import androidx.compose.material.icons.outlined.ArrowUpward
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.Delete
import androidx.compose.material.icons.outlined.Keyboard
import androidx.compose.material.icons.outlined.KeyboardHide
import androidx.compose.material.icons.outlined.LinkOff
import androidx.compose.material.icons.outlined.Lock
import androidx.compose.material.icons.outlined.Mic
import androidx.compose.material.icons.outlined.Mouse
import androidx.compose.material.icons.outlined.StayCurrentLandscape
import androidx.compose.material.icons.outlined.StayCurrentPortrait
import androidx.compose.material.icons.outlined.TouchApp
import androidx.compose.material.icons.outlined.Visibility
import androidx.compose.material.icons.automirrored.outlined.VolumeOff
import androidx.compose.material.icons.automirrored.outlined.VolumeUp
import androidx.compose.material.icons.outlined.WarningAmber
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Slider
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import app.airhand.android.AirhandApp
import app.airhand.android.R
import app.airhand.android.controller.RemoteSession
import app.airhand.android.core.CameraState
import app.airhand.android.data.CameraOrientation
import app.airhand.android.core.Code
import app.airhand.android.core.Codec
import app.airhand.android.core.ExtensionState
import app.airhand.android.core.GamepadSupport
import app.airhand.android.core.MicState
import app.airhand.android.core.OsKind
import app.airhand.android.core.Trace
import app.airhand.android.core.PrivacyState
import app.airhand.android.core.SystemAction
import app.airhand.android.data.Settings
import app.airhand.android.data.SavedShortcut
import app.airhand.android.data.ShortcutDefaults
import app.airhand.android.data.TouchMode
import app.airhand.android.data.VirtualMouse
import app.airhand.android.data.WheelMode
import app.airhand.android.ui.ConfirmDialog
import app.airhand.android.ui.Messages
import app.airhand.android.ui.OsAvatar
import app.airhand.android.ui.QualityControls
import app.airhand.android.ui.ToggleRow
import app.airhand.android.ui.phone.ExtensionPositionPicker
import app.airhand.android.ui.phone.wheelModeDesc
import app.airhand.android.ui.phone.wheelModeName
import app.airhand.android.ui.screenResolution
import app.airhand.android.ui.snapPercent
import app.airhand.android.ui.theme.Brand
import kotlinx.coroutines.delay
import java.util.Locale
import kotlin.math.roundToInt

/** 手机上看到的操作方式：触控板 / 触屏（控制手机时"触屏"就是直通） */
private enum class UiMode { TRACKPAD, TOUCH }

/** 实际的手势方式："触屏"在对方是手机时是直通，对方能接收多点触摸时每个手指都传过去 */
private fun gestureMode(m: UiMode, os: OsKind, touch: Boolean) = when {
    m == UiMode.TRACKPAD -> Gestures.Mode.TRACKPAD
    touch -> Gestures.Mode.MULTITOUCH
    os == OsKind.ANDROID || os == OsKind.IOS -> Gestures.Mode.PASSTHROUGH
    else -> Gestures.Mode.TOUCH
}

private fun initialMode(setting: TouchMode, os: OsKind) = when (setting) {
    TouchMode.TRACKPAD -> UiMode.TRACKPAD
    TouchMode.TOUCH -> UiMode.TOUCH
    TouchMode.AUTO -> if (os == OsKind.ANDROID || os == OsKind.IOS) UiMode.TOUCH else UiMode.TRACKPAD
}

/**
 * 手机上的远程画面。
 *
 * 画面占满屏幕，从贴边细线向内滑动打开 [SessionMenu]。
 * 打开键盘时上面多一排特殊键（Esc、Tab、Ctrl、方向键……）。画面不缩小：键盘上面放得下就挪到键盘上面，
 * 放不下（横屏、对方是竖着的手机）就跟着光标挪，光标所在的地方一直在键盘上面（[RemoteView.setKeyboardInset]）。
 * 控制手机时底部有返回 / 主页 / 最近任务三个键。第一次使用某种操作方式时先说明手势。
 * 控制电脑时可以在画面上叠一层游戏按键（菜单 → 游戏，见 [GameControls]），编辑方案时盖上 [GameEditOverlay]。
 * 设置里打开状态信息时画面上方显示它（[StatsHud]）。
 * 横屏还是竖屏：默认跟着手机的方向，设置里关掉自动旋转则跟着对方画面走，菜单里都可以换
 * （[landscape] 是现在的方向，[onRotate] 换到另一个方向，见 [SessionActivity]）。
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun PhoneSession(
    session: RemoteSession,
    view: RemoteView,
    kb: KeyboardController,
    keyboardOpen: MutableState<Boolean>,
    landscape: Boolean,
    onRotate: () -> Unit,
    onExit: () -> Unit,
) {
    val app = AirhandApp.instance
    val ctx = LocalContext.current
    val settings by app.settings.flow.collectAsState()
    val video by session.videoSize.collectAsState()
    val cursor by session.cursor.collectAsState()
    val hello by session.hello.collectAsState()
    val hostOs by session.hostOs.collectAsState()
    val name by session.hostName.collectAsState()
    val notices by session.notices.collectAsState()
    val audioError by session.audioError.collectAsState()
    val mic by session.mic.status.collectAsState()
    val failedDecoder by session.decoderFailure.collectAsState()
    val quality by session.quality.collectAsState()
    val privacy by session.privacyState.collectAsState()
    val privacyDetail by session.privacyDetail.collectAsState()
    val privacyDeclined by session.privacyDeclined.collectAsState()
    val extendedDisplay by session.extensionDisplay.collectAsState()
    val virtual by session.virtualDisplay.collectAsState()
    val extension = extendedDisplay?.state
    val phase by session.phase.collectAsState()
    val access by session.access.collectAsState()
    // 连上之后以对方报告的平台为准
    val os = hello?.platform?.takeIf { it != OsKind.UNKNOWN } ?: OsKind.of(hostOs)
    val touch = hello?.touch == true
    val actions = if (access.viewOnly) emptyList() else hello?.actions ?: emptyList()

    var mode by remember(os) { mutableStateOf(initialMode(settings.touchMode, os)) }
    var menu by remember { mutableStateOf(false) }
    var menuAtEnd by rememberSaveable { mutableStateOf(true) }
    // 文件互传（我们的增强）：整页盖在画面上，跟面板分开，列表不用挤在可滚动的面板里
    var files by remember { mutableStateOf(false) }
    // 键盘换成了快捷键面板（控制电脑时）；关了键盘再打开是系统键盘
    var shortcutsOpen by remember { mutableStateOf(false) }
    LaunchedEffect(keyboardOpen.value) { if (!keyboardOpen.value) shortcutsOpen = false }
    var confirmExit by remember { mutableStateOf(false) }
    var dismissed by remember { mutableStateOf(setOf<String>()) }
    // 防窥模式没能打开：菜单关着时也要让用户知道（关掉提示之后再失败一次时重新显示）
    LaunchedEffect(privacy, privacyDetail) { dismissed = dismissed - PRIVACY_NOTICE }
    LaunchedEffect(mic.failure) { dismissed = dismissed - "localMic" }
    LaunchedEffect(failedDecoder) {
        if (failedDecoder == null) dismissed = dismissed.filterNot { it.startsWith("decoder:") }.toSet()
    }
    LaunchedEffect(extension) {
        if (extension == ExtensionState.ON) view.fit()
    }
    virtual?.takeIf { it.editable && it.size.follow && phase == RemoteSession.Phase.Live }?.let { display ->
        val local = screenResolution().copy(follow = true)
        LaunchedEffect(display, local) {
            if (local.valid && local != display.size) {
                delay(250)
                session.configureVirtualDisplay(local, display.scale)
            }
        }
    }
    extendedDisplay?.takeIf { it.canRotate && it.size.follow && phase == RemoteSession.Phase.Live }?.let { display ->
        val screen = screenResolution()
        LaunchedEffect(display, screen) {
            if (screen.width != screen.height && display.size.landscape != screen.landscape) {
                delay(250)
                if (session.extension?.follow == true) session.orientExtension(screen.landscape)
            }
        }
    }
    val gm = gestureMode(mode, os, touch)
    val tipKey = gm.name.lowercase()
    val showTips = !access.viewOnly && phase == RemoteSession.Phase.Live && video != null && tipKey !in settings.tipsSeen

    // 游戏按键：只在控制电脑时有（手机那边是触摸，没有键盘可按）
    val games by app.games.flow.collectAsState()
    val gameLayout = games.layoutFor(session.deviceId)
    val controlComputer = !access.viewOnly && os != OsKind.ANDROID && os != OsKind.IOS
    val gameOn = controlComputer && games.isOn(session.deviceId) && gameLayout != null
    val mouse = games.mouseFor(session.deviceId)
    var editor by remember { mutableStateOf<LayoutEditor?>(null) }
    LaunchedEffect(editor) { view.editor = editor }
    DisposableEffect(Unit) { onDispose { view.editor = null } }

    val displays by session.displays.collectAsState()
    val currentDisplay by session.currentDisplay.collectAsState()
    val mouseLock by session.mouseLock.collectAsState()
    LaunchedEffect(video) { video?.let { view.setVideoSize(it.first, it.second) } }
    LaunchedEffect(cursor, extension, settings.localCursor) {
        // 扩展屏里始终带着电脑的真实指针。手机不再叠加上次触摸位置的指针，外接鼠标的系统指针也仍然隐藏。
        val extended = extension == ExtensionState.ON
        view.localCursor = !extended && settings.localCursor
        view.setCursor(if (extended) cursor.copy(inFrame = true) else cursor)
    }
    LaunchedEffect(mouseLock) { view.mouseLock = mouseLock }
    LaunchedEffect(settings.reverseWheel, settings.wheelSpeed, settings.wheelMode, settings.smoothWheel) {
        view.setWheel(settings.reverseWheel, settings.wheelSpeed, settings.wheelMode, settings.smoothWheel)
    }
    LaunchedEffect(settings.touchScrollSpeed, settings.touchScrollFling) {
        view.setTouchScroll(settings.touchScrollSpeed, settings.touchScrollFling)
    }
    // 相对移动按对方屏幕的像素换算
    LaunchedEffect(displays, currentDisplay) {
        displays.firstOrNull { it.index == currentDisplay }?.let { view.setRemoteSize(it.width, it.height) }
    }
    LaunchedEffect(gm, access.viewOnly) {
        view.interactive = !access.viewOnly
        if (access.viewOnly) {
            keyboardOpen.value = false
            editor = null
        }
        view.gestures.cancel()
        view.gestures.mode = gm
        view.showCursor = !access.viewOnly && (gm == Gestures.Mode.TRACKPAD || gm == Gestures.Mode.TOUCH)
    }

    // 键盘：按钮 / 三指点击打开；用系统的返回收起时同步状态。
    // 控制电脑时特殊键那一排上有“快捷键”：把系统键盘换成快捷键面板，再点换回来
    val imeVisible = WindowInsets.isImeVisible
    var imeWasVisible by remember { mutableStateOf(false) }
    val hasShortcuts = ShortcutDefaults.supports(os)
    val shortcutPanel = hasShortcuts && keyboardOpen.value && shortcutsOpen
    LaunchedEffect(keyboardOpen.value, shortcutPanel) {
        if (keyboardOpen.value && !shortcutPanel) view.showKeyboard() else view.hideKeyboard()
    }
    LaunchedEffect(imeVisible) {
        // 换成快捷键面板时系统键盘是我们收起来的，不算关键盘
        if (imeWasVisible && !imeVisible && !shortcutPanel) keyboardOpen.value = false
        imeWasVisible = imeVisible
    }
    // 特殊键那一排：控制电脑时键盘一打开就有（换成快捷键面板、接着实体键盘没弹出系统键盘时也在），控制手机时跟着系统键盘
    val inputBar = !access.viewOnly && (if (hasShortcuts) keyboardOpen.value else imeVisible)

    BackHandler(enabled = !menu && editor == null && !files) { confirmExit = true }
    // 系统键盘没弹出来（快捷键面板、实体键盘）时返回键关掉键盘；弹出来时返回键是系统键盘自己收
    BackHandler(enabled = inputBar && !imeVisible && !menu && editor == null) { keyboardOpen.value = false }

    val imeBottom = WindowInsets.ime.asPaddingValues().calculateBottomPadding()
    val keyRow = if (landscape) 36.dp else 44.dp
    // 快捷键面板和刚才的系统键盘一样高，换的时候画面不跳；这个方向上还没弹出过系统键盘时用个差不多的高度
    var imeHeight by remember(landscape) { mutableStateOf(0.dp) }
    LaunchedEffect(imeBottom) { if (imeVisible && imeBottom > imeHeight) imeHeight = imeBottom }
    val panelHeight = if (imeHeight >= 120.dp) imeHeight else if (landscape) 180.dp else 260.dp
    val keysBar = when {
        shortcutPanel -> keyRow + panelHeight
        inputBar -> keyRow
        else -> 0.dp
    }
    // 特殊键下面是系统键盘；快捷键面板时它们在最下面
    val barBottom = if (shortcutPanel) 0.dp else imeBottom
    val navActions = listOf(SystemAction.BACK, SystemAction.HOME, SystemAction.RECENTS).filter { it in actions }
    val navBar = if (navActions.isNotEmpty() && settings.navKeys && !inputBar) 48.dp else 0.dp
    // 画面不跟着键盘缩小：键盘和特殊键挡着多高告诉 RemoteView，它把画面（放不下时是光标所在的地方）挪到键盘上面
    val density = LocalDensity.current
    val imeInsetPx = if (inputBar) with(density) { (barBottom + keysBar).toPx() } else 0f
    LaunchedEffect(imeInsetPx, landscape) { view.setKeyboardInset(imeInsetPx) }

    Box(Modifier.fillMaxSize().background(Color.Black)) {
        AndroidView(
            factory = { view },
            modifier = Modifier
                .fillMaxSize()
                .padding(bottom = navBar),
        )

        val covered = SessionStatus(session, big = false, onExit = onExit)
        LaunchedEffect(covered) { if (covered) menu = false }

        // 游戏按键：连上了、没盖住、没开键盘（键盘会挡住）、没在编辑时才显示；收起、换方案都先松开按着的键
        val live = phase == RemoteSession.Phase.Live && video != null
        val showControls = controlComputer && live && !covered && !inputBar && editor == null
        val showGame = showControls && gameOn
        val showGameTips = showGame && GAME_TIPS !in settings.tipsSeen
        if (hasShortcuts && controlComputer && live && !covered && !menu && !confirmExit &&
            editor == null && !showTips && !showGameTips) {
            CaptureSystemShortcuts(session, view)
        }
        val shownMouse = mouse.takeIf { showControls && it.enabled }
        LaunchedEffect(showGame, gameLayout, shownMouse) { view.setGame(if (showGame) gameLayout else null, shownMouse) }
        // 画面上的手柄：只是收起时放回原位、不拔掉（游戏不会以为手柄断开了）；关掉游戏按键、换成没有手柄的方案时拔掉
        val padLayout = gameOn && gameLayout.usesPad
        LaunchedEffect(padLayout) { if (!padLayout) view.screenPadGone() }

        // 被控端的提示（采集失败、不能操作……）和本机的问题
        val messages = notices.entries.filter { it.key !in dismissed }.mapNotNull {
            val n = if (access.viewOnly) Messages.forViewer(it.value) ?: return@mapNotNull null else it.value
            it.key to Messages.notice(ctx, n, os)
        } +
            listOfNotNull(
                if (access.viewOnly && live) "viewOnly" to stringResource(
                    if (access.locked == true) R.string.view_only_locked else R.string.view_only,
                ) else null,
                audioError?.let { "localAudio" to ctx.getString(R.string.audio_playback_failed, it) },
                mic.failure?.let { "localMic" to Messages.micHint(ctx, mic) },
                failedDecoder?.let {
                    "decoder:${it.wire}" to if (it == quality.codec) ctx.getString(R.string.decoder_failed, it.label)
                    else ctx.getString(R.string.decoder_fallback, it.label, quality.codec.label)
                },
                when {
                    privacy == PrivacyState.SCREEN_ONLY -> PRIVACY_NOTICE to ctx.getString(R.string.privacy_screen_only)
                    privacy == PrivacyState.FAILED -> PRIVACY_NOTICE to ctx.getString(R.string.privacy_failed, privacyDetail ?: "—")
                    privacyDeclined && privacy == PrivacyState.NOT_ALLOWED -> PRIVACY_NOTICE to ctx.getString(R.string.privacy_not_allowed)
                    privacyDeclined && privacy == PrivacyState.OFF -> PRIVACY_NOTICE to ctx.getString(R.string.privacy_not_started)
                    // 只有自动开启或重连时尝试过才带原因，单纯没装驱动不打扰。
                    privacy == PrivacyState.UNAVAILABLE && (privacyDeclined || privacyDetail != null) ->
                        PRIVACY_NOTICE to ctx.getString(if (os == OsKind.MAC) R.string.privacy_unavailable_mac else R.string.privacy_unavailable)
                    else -> null
                },
            ).filter { it.first !in dismissed }
        if (editor == null) {
            Column(
                Modifier
                    .align(Alignment.TopCenter)
                    .windowInsetsPadding(WindowInsets.safeDrawing)
                    .padding(top = 6.dp, start = 12.dp, end = 12.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                // 收起侧栏后也能看到正在使用麦克风，点一下就能关闭。
                if (mic.enabled && !covered) {
                    IconButton(onClick = { session.mic.stop() }) {
                        Icon(
                            Icons.Outlined.Mic,
                            stringResource(R.string.mic_stop),
                            Modifier.size(32.dp).background(Color.Black.copy(alpha = 0.8f), RoundedCornerShape(50)).padding(5.dp),
                            tint = if (mic.live) Brand.good else Color.White,
                        )
                    }
                }
                // 横屏开着键盘时不显示状态信息：本来就没剩多高了
                if (settings.showStats && !covered && !(inputBar && landscape)) StatsHud(session)
                messages.forEach { (key, text) ->
                    Box(Modifier.padding(horizontal = 44.dp)) {
                        NoticePill(text) { dismissed = dismissed + key }
                    }
                }
            }
        }

        // 组字中的文字（拼音等），显示在特殊键上方
        if (imeVisible && kb.composing.isNotEmpty()) {
            Surface(
                shape = RoundedCornerShape(10.dp),
                color = Color.Black.copy(alpha = 0.8f),
                modifier = Modifier
                    .align(Alignment.BottomCenter)
                    .padding(bottom = imeBottom + keysBar + 8.dp),
            ) {
                Text(kb.composing, color = Color.White, modifier = Modifier.padding(horizontal = 14.dp, vertical = 8.dp), fontSize = 18.sp)
            }
        }

        if (inputBar) {
            KeysBar(
                kb,
                os,
                compact = landscape,
                shortcuts = shortcutPanel,
                onShortcuts = if (hasShortcuts) ({ shortcutsOpen = !shortcutsOpen }) else null,
                onHide = { keyboardOpen.value = false },
                modifier = Modifier
                    .align(Alignment.BottomCenter)
                    .padding(bottom = barBottom)
                    .height(keysBar),
            )
        } else if (navBar > 0.dp) {
            AndroidNavBar(
                navActions,
                { session.system(it) },
                Modifier
                    .align(Alignment.BottomCenter)
                    .height(navBar),
            )
        }

        if (!covered && editor == null) {
            MenuEdgeLine(
                atEnd = menuAtEnd,
                visible = !menu,
                bottomInset = barBottom + keysBar + navBar,
                onOpen = {
                    view.gestures.cancel()
                    keyboardOpen.value = false
                    menu = true
                },
                onSwapSide = { menuAtEnd = !menuAtEnd },
                onDoubleTap = if (!access.viewOnly && settings.doubleTapKeyboard) {
                    { keyboardOpen.value = !keyboardOpen.value }
                } else null,
            )
        }

        if (showTips && !covered) {
            GestureTips(gm, onDone = {
                app.updateSettings { it.copy(tipsSeen = it.tipsSeen + tipKey) }
            })
        } else if (showGameTips) {
            // 第一次打开游戏按键：说明怎么按、空白处怎么转视角、在哪里改
            GameTips(onDone = {
                app.updateSettings { it.copy(tipsSeen = it.tipsSeen + GAME_TIPS) }
            })
        }

        editor?.let { ed ->
            GameEditOverlay(
                ed,
                onCancel = { editor = null },
                onDone = {
                    app.games.save(ed.layout)
                    editor = null
                },
            )
        }
    }

    if (menu) {
        val close = { menu = false }
        SessionMenu(session, os, menuAtEnd, gameOn, onDismiss = close) { page ->
            when (page) {
                SessionPage.QUICK -> QuickControls(
                    session, name, landscape, mode,
                    onFiles = { close(); files = true },
                    onMode = { mode = it; close() },
                    onFit = if (view.zoomed) ({ view.fit(); close() }) else null,
                    onRotate = { close(); onRotate() },
                    onKeyboard = { close(); keyboardOpen.value = true },
                    onDisconnect = { close(); confirmExit = true },
                )
                SessionPage.VIDEO -> VideoCategoryPage(session, settings, app::updateSettings)
                SessionPage.AUDIO -> AudioPage(session)
                SessionPage.DISPLAYS -> Displays(session, onDone = close)
                SessionPage.CLIPBOARD -> ClipboardActions(session, onDone = close)
                SessionPage.MOUSE_TOUCH -> MouseTouchCategoryPage(session, os, settings, mouse, app::updateSettings)
                SessionPage.KEYBOARD -> KeyboardCategoryPage(
                    session, os, actions, settings, app::updateSettings,
                    onSendCombo = { kb.chord(it); close() },
                    onSendAction = { session.system(it); close() },
                )
                SessionPage.GAME -> GamePage(
                    session.deviceId,
                    onEdit = { layout ->
                        close()
                        app.games.setDevice(session.deviceId, on = true, layout = layout.id)
                        editor = view.newEditor(layout)
                    },
                    onClose = close,
                )
                SessionPage.GAMEPADS -> GamepadSection(session, os)
                SessionPage.NAVIGATION -> ToggleRow(
                    title = stringResource(R.string.nav_keys),
                    desc = stringResource(R.string.nav_keys_desc),
                    checked = settings.navKeys,
                ) { v -> app.updateSettings { it.copy(navKeys = v) } }
                SessionPage.HELP -> GestureHelp(gm)
            }
        }
    }

    if (files) {
        Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) {
            Column(Modifier.fillMaxSize()) {
                FilesPage(session, onClose = { files = false }, onBack = { files = false })
            }
        }
    }

    if (confirmExit) {
        ConfirmDialog(
            title = stringResource(R.string.disconnect_title),
            text = stringResource(R.string.disconnect_text, name.ifBlank { Code.format(session.code) }),
            confirm = stringResource(R.string.disconnect),
            destructive = true,
            onDismiss = { confirmExit = false },
            onConfirm = {
                confirmExit = false
                onExit()
            },
        )
    }
}

/** 看过游戏按键的说明（Settings.tipsSeen） */
private const val GAME_TIPS = "game"

/** 画面上方“防窥模式没能打开”的提示（关掉了就记在 dismissed 里） */
private const val PRIVACY_NOTICE = "privacy"

// ───────────────────────────── 画面上方的状态信息 ─────────────────────────────

/**
 * 远程画面上方的状态信息（设置里打开）：走的路、编码格式、帧率、分辨率、码率、解码器、解码耗时、延迟、抖动、卡顿帧；
 * 还不知道的是 "--"。会话的状态自己取：每秒、每半秒都在变，放在 [PhoneSession] 里取的话整个画面跟着重组（关着也一样）。
 * 没有接着点击的东西，按在上面照样落到下面的画面上。
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun StatsHud(session: RemoteSession) {
    val stats by session.stats.collectAsState()
    val encoder by session.encoder.collectAsState()
    val decoder by session.decoderStats.collectAsState()
    val video by session.videoSize.collectAsState()
    val st = stats
    val dec = decoder
    val none = "--"
    val (w, h) = video ?: st?.takeIf { it.width > 0 }?.let { it.width to it.height } ?: (0 to 0)
    val link = st?.let { stringResource(if (it.direct) R.string.hud_path_direct else R.string.hud_path_relayed) } ?: none
    val codec = (dec?.codec ?: encoder?.codec)?.label ?: none
    val fps = st?.let { "%.1f fps".format(Locale.US, it.fps) } ?: none
    val resolution = if (w > 0) "$w×$h" else none
    val bitrate = st?.kbps?.takeIf { it > 0f }?.let {
        if (it >= 1000f) "%.1f Mbps".format(Locale.US, it / 1000f) else "${it.roundToInt()} kbps"
    } ?: none
    val hardware = dec?.let { stringResource(if (it.hardware) R.string.hud_decoder_hw else R.string.hud_decoder_sw) } ?: none
    val decodeTime = dec?.decodeMs?.let { "%.1f ms".format(Locale.US, it) } ?: none
    val rtt = st?.rttMs?.let { "${it.roundToInt()} ms" } ?: none
    val jitter = st?.jitterMs?.let { "%.1f ms".format(Locale.US, it) } ?: none
    val stall = st?.let { "%.1f%%".format(Locale.US, it.stallPct) } ?: none

    Box(
        Modifier
            .widthIn(max = 680.dp)
            .clip(RoundedCornerShape(10.dp))
            .background(Color.Black.copy(alpha = 0.65f))
            .border(1.dp, Color.White.copy(alpha = 0.22f), RoundedCornerShape(10.dp))
            .padding(horizontal = 12.dp, vertical = 7.dp),
    ) {
        FlowRow(
            horizontalArrangement = Arrangement.spacedBy(12.dp),
            verticalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            HudItem(stringResource(R.string.hud_connection), link)
            HudItem(stringResource(R.string.hud_codec), codec)
            HudItem(stringResource(R.string.hud_fps), fps)
            HudItem(stringResource(R.string.hud_resolution), resolution)
            HudItem(stringResource(R.string.hud_bitrate), bitrate)
            HudItem(stringResource(R.string.hud_decoder), hardware)
            HudItem(stringResource(R.string.hud_decode_time), decodeTime)
            HudItem(stringResource(R.string.hud_rtt), rtt)
            HudItem(stringResource(R.string.hud_jitter), jitter)
            HudItem(stringResource(R.string.hud_stall), stall)
        }
    }
}

@Composable
private fun HudItem(label: String, value: String) {
    Row(verticalAlignment = Alignment.CenterVertically) {
        Text(
            "$label: ",
            color = Color.White.copy(alpha = 0.7f),
            fontSize = 11.sp,
            lineHeight = 14.sp,
            maxLines = 1,
        )
        Text(
            value,
            color = Color.White,
            fontSize = 11.sp,
            lineHeight = 14.sp,
            fontWeight = FontWeight.SemiBold,
            style = MaterialTheme.typography.labelSmall.copy(fontFeatureSettings = "tnum"),
            maxLines = 1,
        )
    }
}

// ───────────────────────────── 菜单 ─────────────────────────────

@Composable
private fun QuickControls(
    session: RemoteSession,
    name: String,
    landscape: Boolean,
    mode: UiMode,
    onFiles: () -> Unit,
    onMode: (UiMode) -> Unit,
    onFit: (() -> Unit)?,
    onRotate: () -> Unit,
    onKeyboard: () -> Unit,
    onDisconnect: () -> Unit,
) {
    val stats by session.stats.collectAsState()
    val video by session.videoSize.collectAsState()
    val encoder by session.encoder.collectAsState()
    val audioOn by session.audioOn.collectAsState()
    val hostOs by session.hostOs.collectAsState()
    val safety by session.safety.collectAsState()
    val privacy by session.privacyState.collectAsState()
    val extension by session.extensionDisplay.collectAsState()
    val rotateFromLandscape = extension?.takeIf { it.canRotate }?.size?.landscape ?: landscape
    val access by session.access.collectAsState()

    Row(Modifier.padding(start = 16.dp, top = 18.dp, end = 16.dp), verticalAlignment = Alignment.CenterVertically) {
        OsAvatar(hostOs, 40.dp)
        Spacer(Modifier.width(10.dp))
        Column(Modifier.weight(1f)) {
            Text(name.ifBlank { Code.format(session.code) }, style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
            safety?.let {
                Text(
                    stringResource(R.string.session_safety, it),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.primary,
                )
            }
        }
    }
    val stream = listOfNotNull(
        if (access.viewOnly && access.locked == null) stringResource(R.string.view_only) else null,
        if (session.extension != null) stringResource(R.string.extension_mode) else null,
        encoder?.codec?.label,
        (video ?: stats?.takeIf { it.width > 0 }?.let { it.width to it.height })?.let { "${it.first}×${it.second}" },
        stats?.let { "${it.fps.roundToInt()} fps" },
    ).joinToString(" · ")
    val connection = stats?.let { st ->
        listOfNotNull(
            stringResource(if (st.direct) R.string.path_direct else R.string.path_relayed),
            st.rttMs?.let { stringResource(R.string.latency_ms, it.roundToInt()) },
            if (st.kbps >= 1000) "%.1f Mbps".format(st.kbps / 1000) else "${st.kbps.roundToInt()} kbps",
        ).joinToString(" · ")
    }
    Text(
        listOfNotNull(stream.ifEmpty { Code.format(session.code) }, connection,
            stats?.route?.let { Messages.routeDetails(LocalContext.current, it) }).joinToString("\n"),
        Modifier.padding(horizontal = 16.dp, vertical = 12.dp),
        style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
    )

    // 键盘按钮和操作方式会随观看状态增减，把开关放在它们前面，切换时位置不跳动。
    if (access.locked != null) {
        val colors = MaterialTheme.colorScheme
        ToggleRow(
            title = stringResource(R.string.view_only),
            desc = stringResource(if (access.locked == true) R.string.view_only_locked else R.string.view_only_hint),
            checked = access.viewOnly,
            modifier = Modifier.padding(start = 14.dp, end = 14.dp, bottom = 12.dp)
                .clip(RoundedCornerShape(16.dp))
                .background(if (access.viewOnly) colors.primary.copy(alpha = 0.16f) else colors.onSurface.copy(alpha = 0.075f)),
            enabled = access.locked == false && !access.pending,
            icon = if (access.locked == true) Icons.Outlined.Lock else Icons.Outlined.Visibility,
            horizontalPadding = 12.dp,
            onChange = session::setViewOnly,
        )
    }
    QuickRow(minRowWidth = if (access.viewOnly) 132.dp else 196.dp) { cell, stacked ->
        if (!access.viewOnly) Action(Icons.Outlined.Keyboard, stringResource(R.string.menu_keyboard), cell, stacked, onClick = onKeyboard)
        Action(
            if (audioOn) Icons.AutoMirrored.Outlined.VolumeUp else Icons.AutoMirrored.Outlined.VolumeOff,
            stringResource(if (audioOn) R.string.menu_sound_on else R.string.menu_sound_off),
            cell, stacked,
            active = audioOn,
        ) { session.setAudio(!audioOn) }
        Action(
            if (rotateFromLandscape) Icons.Outlined.StayCurrentPortrait else Icons.Outlined.StayCurrentLandscape,
            stringResource(if (rotateFromLandscape) R.string.menu_to_portrait else R.string.menu_to_landscape),
            cell, stacked,
            onClick = onRotate,
        )
    }
    if (!access.viewOnly) {
        Spacer(Modifier.height(12.dp))
        QuickRow(minRowWidth = 192.dp) { cell, stacked ->
            ModeCard(Icons.Outlined.Mouse, stringResource(R.string.mode_trackpad), stringResource(R.string.mode_trackpad_short), mode == UiMode.TRACKPAD, cell, stacked) {
                onMode(UiMode.TRACKPAD)
            }
            ModeCard(Icons.Outlined.TouchApp, stringResource(R.string.mode_touch),
                stringResource(if (session.os == OsKind.ANDROID) R.string.mode_touch_phone_short else R.string.mode_touch_short),
                mode == UiMode.TOUCH, cell, stacked) { onMode(UiMode.TOUCH) }
        }
    }
    extension?.takeIf { it.state == ExtensionState.ON }?.let { display ->
        if (display.positionSupported) {
            ExtensionPositionPicker(display.size.position, display.canMove,
                Modifier.padding(horizontal = 16.dp, vertical = 8.dp), session::positionExtension)
        }
        if (display.canRotate) {
            ToggleRow(
                title = stringResource(R.string.extension_auto),
                desc = "${display.size.width} × ${display.size.height} px",
                checked = display.size.follow,
                onChange = session::followExtension,
            )
        }
        if (display.shared || !display.positionSupported) {
            Text(
                stringResource(if (display.shared) R.string.extension_shared else R.string.extension_update),
                Modifier.padding(horizontal = 16.dp), style = MaterialTheme.typography.bodySmall,
            )
        }
    }
    if (onFit != null) MenuRow(stringResource(R.string.menu_fit), stringResource(R.string.menu_fit_desc), onFit)
    // 文件互传（我们的增强）：发送 / 浏览电脑文件 / 双栏互传 / 从电脑下载，单独一页，不挤在面板里
    if (!access.viewOnly) MenuRow(stringResource(R.string.cat_files), stringResource(R.string.files_send), onFiles)
    val virtual by session.virtualDisplay.collectAsState()
    virtual?.let { VirtualDisplayRow(session, it) }
    if (privacy != null) Privacy(session, session.os)
    val danger = MaterialTheme.colorScheme.error
    Row(
        Modifier.fillMaxWidth().padding(start = 14.dp, top = 12.dp, end = 14.dp)
            .clip(RoundedCornerShape(14.dp)).background(danger.copy(alpha = 0.1f))
            .clickable(onClick = onDisconnect).padding(vertical = 14.dp),
        horizontalArrangement = Arrangement.Center,
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(Icons.Outlined.LinkOff, null, Modifier.size(20.dp), tint = danger)
        Spacer(Modifier.width(8.dp))
        Text(stringResource(R.string.disconnect), style = MaterialTheme.typography.labelLarge, color = danger)
    }
}

@Composable
private fun AudioPage(session: RemoteSession) {
    val audioOn by session.audioOn.collectAsState()
    val hostMute by session.hostMute.collectAsState()
    val avSyncOn by session.avSyncOn.collectAsState()
    ToggleRow(title = stringResource(R.string.play_audio), checked = audioOn, onChange = session::setAudio)
    hostMute?.let {
        ToggleRow(
            title = stringResource(R.string.host_mute),
            desc = stringResource(if (it.failed) R.string.host_mute_failed else R.string.host_mute_desc),
            checked = it.on,
            onChange = session::setHostMute,
        )
    }
    ToggleRow(
        title = stringResource(R.string.av_sync),
        desc = stringResource(R.string.av_sync_desc),
        checked = avSyncOn,
        enabled = audioOn,
        onChange = session::setAvSync,
    )
    MicrophoneRow(session)
    CameraRow(session)
}

@Composable
private fun MicrophoneRow(session: RemoteSession) {
    val ctx = LocalContext.current
    val mic by session.mic.status.collectAsState()
    val access by session.access.collectAsState()
    val hasMic = remember(ctx) { ctx.packageManager.hasSystemFeature(PackageManager.FEATURE_MICROPHONE) }
    if (access.viewOnly || mic.host == MicState.UNSUPPORTED || !hasMic) return

    var pending by remember(session) { mutableStateOf<((Boolean) -> Unit)?>(null) }
    val permission = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        pending?.invoke(granted)
        pending = null
    }
    ToggleRow(
        title = stringResource(R.string.mic_toggle),
        desc = Messages.micHint(ctx, mic),
        checked = mic.enabled,
        enabled = mic.enabled || (mic.host == MicState.READY && pending == null),
        warning = mic.failure != null || (mic.host != MicState.READY && mic.host != MicState.PREPARING),
    ) { on ->
        if (!on) {
            session.mic.stop()
        } else {
            pending = session.mic.requestPermission() ?: return@ToggleRow
            permission.launch(Manifest.permission.RECORD_AUDIO)
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun CameraRow(session: RemoteSession) {
    val ctx = LocalContext.current
    val cam by session.camera.status.collectAsState()
    val access by session.access.collectAsState()
    val hasCamera = remember(ctx) { ctx.packageManager.hasSystemFeature(PackageManager.FEATURE_CAMERA_ANY) }
    if (access.viewOnly || cam.host == CameraState.UNSUPPORTED || !hasCamera) return

    val permission = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { granted ->
        if (granted) session.openCamera() else session.cameraPermissionDenied()
    }
    val canUseRemote = cam.enabled || cam.host == CameraState.AVAILABLE
    Column {
        ToggleRow(
            title = stringResource(R.string.camera_toggle),
            desc = Messages.cameraHint(ctx, cam),
            checked = cam.enabled,
            enabled = canUseRemote,
            warning = cam.failure != null ||
                (cam.host != CameraState.AVAILABLE && cam.host != CameraState.READY && cam.host != CameraState.STREAMING),
        ) { on ->
            if (!on) {
                session.closeCamera()
            } else if (ctx.checkSelfPermission(Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED) {
                session.openCamera()
            } else {
                permission.launch(Manifest.permission.CAMERA)
            }
        }
        ToggleRow(
            title = stringResource(R.string.camera_front_toggle),
            desc = stringResource(R.string.camera_front_desc),
            checked = cam.front,
            enabled = canUseRemote || cam.host == CameraState.READY || cam.host == CameraState.STREAMING,
        ) { front -> session.setCameraFront(front) }
        val app = AirhandApp.instance
        val settings by app.settings.flow.collectAsState()
        ToggleRow(
            title = stringResource(R.string.camera_mirror_toggle),
            desc = stringResource(R.string.camera_mirror_desc),
            checked = settings.cameraMirror,
            enabled = canUseRemote || cam.enabled || cam.host == CameraState.READY || cam.host == CameraState.STREAMING,
        ) { on -> app.updateSettings { it.copy(cameraMirror = on) } }
        Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 6.dp)) {
            Text(stringResource(R.string.camera_orient_title), style = MaterialTheme.typography.titleSmall)
            Text(
                stringResource(R.string.camera_orient_desc),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            FlowRow(
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalArrangement = Arrangement.spacedBy(0.dp),
                modifier = Modifier.padding(top = 4.dp),
            ) {
                CameraOrientation.entries.forEach { mode ->
                    FilterChip(
                        selected = settings.cameraOrientation == mode,
                        onClick = { app.settings.update { it.copy(cameraOrientation = mode) } },
                        enabled = canUseRemote || cam.enabled,
                        label = {
                            Text(stringResource(when (mode) {
                                CameraOrientation.AUTO -> R.string.camera_orient_auto
                                CameraOrientation.PORTRAIT -> R.string.camera_orient_portrait
                                CameraOrientation.LANDSCAPE -> R.string.camera_orient_landscape
                            }))
                        },
                    )
                }
            }
            Text(
                stringResource(R.string.camera_res_title),
                style = MaterialTheme.typography.titleSmall,
                modifier = Modifier.padding(top = 10.dp),
            )
            Text(
                stringResource(R.string.camera_res_desc),
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            var showCustomRes by remember { mutableStateOf(false) }
            FlowRow(
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalArrangement = Arrangement.spacedBy(0.dp),
                modifier = Modifier.padding(top = 4.dp),
            ) {
                Settings.CAMERA_PRESETS.forEach { (w, h) ->
                    FilterChip(
                        selected = settings.cameraWidth == w && settings.cameraHeight == h,
                        onClick = {
                            app.settings.update { it.copy(cameraWidth = w, cameraHeight = h) }
                            if (cam.enabled) {
                                // 分辨率变了要按新尺寸重新插入虚拟摄像头（电脑端 UVC 描述符按请求尺寸创建）
                                session.closeCamera()
                                session.openCamera()
                            }
                        },
                        enabled = canUseRemote || cam.enabled,
                        label = {
                            Text(when (w) {
                                854 -> "480p"
                                1280 -> "720p"
                                1920 -> "1080p"
                                2560 -> "2K"
                                3840 -> "4K"
                                else -> "${w}p"
                            })
                        },
                    )
                }
                FilterChip(
                    selected = Settings.CAMERA_PRESETS.none { it.first == settings.cameraWidth && it.second == settings.cameraHeight },
                    onClick = { showCustomRes = true },
                    enabled = canUseRemote || cam.enabled,
                    label = { Text(stringResource(R.string.camera_res_custom)) },
                )
            }
            if (showCustomRes) {
                var wText by remember { mutableStateOf(settings.cameraWidth.toString()) }
                var hText by remember { mutableStateOf(settings.cameraHeight.toString()) }
                val wVal = wText.toIntOrNull()
                val hVal = hText.toIntOrNull()
                val valid = wVal != null && hVal != null &&
                    wVal in Settings.CAMERA_DIM_MIN..Settings.CAMERA_DIM_MAX &&
                    hVal in Settings.CAMERA_DIM_MIN..Settings.CAMERA_DIM_MAX &&
                    wVal.toLong() * hVal.toLong() <= 3840L * 2160L
                AlertDialog(
                    onDismissRequest = { showCustomRes = false },
                    title = { Text(stringResource(R.string.camera_res_custom)) },
                    text = {
                        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                            Text(stringResource(R.string.camera_res_custom_desc), style = MaterialTheme.typography.bodySmall)
                            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                OutlinedTextField(
                                    value = wText,
                                    onValueChange = { wText = it.filter(Char::isDigit).take(4) },
                                    label = { Text(stringResource(R.string.camera_res_width)) },
                                    singleLine = true,
                                    modifier = Modifier.weight(1f),
                                )
                                OutlinedTextField(
                                    value = hText,
                                    onValueChange = { hText = it.filter(Char::isDigit).take(4) },
                                    label = { Text(stringResource(R.string.camera_res_height)) },
                                    singleLine = true,
                                    modifier = Modifier.weight(1f),
                                )
                            }
                        }
                    },
                    confirmButton = {
                        TextButton(
                            enabled = valid,
                            onClick = {
                                if (wVal != null && hVal != null) {
                                    app.settings.update {
                                        it.copy(
                                            cameraWidth = Settings.normalizeCameraDim(wVal),
                                            cameraHeight = Settings.normalizeCameraDim(hVal),
                                        )
                                    }
                                    showCustomRes = false
                                    if (cam.enabled) {
                                        session.closeCamera()
                                        session.openCamera()
                                    }
                                }
                            },
                        ) { Text(stringResource(R.string.save)) }
                    },
                    dismissButton = {
                        TextButton(onClick = { showCustomRes = false }) { Text(stringResource(R.string.cancel)) }
                    },
                )
            }
        }
    }
}

/** 窄侧栏或大字体下改成整行按钮，图标移到文字旁边。 */
@Composable
private fun QuickRow(minRowWidth: Dp, content: @Composable (cell: Modifier, stacked: Boolean) -> Unit) {
    BoxWithConstraints(Modifier.fillMaxWidth().padding(horizontal = 14.dp)) {
        if (maxWidth < minRowWidth * LocalDensity.current.fontScale) {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) { content(Modifier.fillMaxWidth(), true) }
        } else {
            Row(Modifier.height(IntrinsicSize.Min), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                content(Modifier.weight(1f).fillMaxHeight(), false)
            }
        }
    }
}

@Composable
private fun ModeCard(icon: ImageVector, title: String, desc: String, selected: Boolean, modifier: Modifier, stacked: Boolean, onClick: () -> Unit) {
    val c = MaterialTheme.colorScheme
    Surface(
        onClick = onClick,
        shape = RoundedCornerShape(16.dp),
        color = if (selected) Brand.accent.copy(alpha = 0.26f) else Color.White.copy(alpha = 0.075f),
        border = if (selected) androidx.compose.foundation.BorderStroke(1.dp, c.primary) else null,
        modifier = modifier,
    ) {
        val tint = if (selected) c.primary else c.onSurfaceVariant
        Row(Modifier.padding(horizontal = 10.dp, vertical = 12.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            if (stacked) Icon(icon, null, tint = tint)
            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                if (!stacked) Icon(icon, null, tint = tint)
                Text(title, style = MaterialTheme.typography.titleSmall)
                Text(desc, style = MaterialTheme.typography.bodySmall, color = c.onSurfaceVariant)
            }
        }
    }
}

@Composable
private fun Action(
    icon: ImageVector,
    label: String,
    modifier: Modifier,
    stacked: Boolean,
    active: Boolean = false,
    onClick: () -> Unit,
) {
    val c = MaterialTheme.colorScheme
    val button = modifier.clip(RoundedCornerShape(14.dp))
        .background(if (active) c.primary.copy(alpha = 0.16f) else Color.White.copy(alpha = 0.075f))
        .clickable(onClick = onClick)
    val content = @Composable {
        Icon(icon, null, tint = if (active) c.primary else c.onSurface)
        Text(label, style = MaterialTheme.typography.labelMedium, textAlign = TextAlign.Center)
    }
    if (stacked) {
        Row(
            button.heightIn(min = 48.dp).padding(horizontal = 12.dp, vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(10.dp),
        ) { content() }
    } else {
        Column(
            button.padding(vertical = 10.dp), horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(6.dp, Alignment.CenterVertically),
        ) { content() }
    }
}

@Composable
private fun SubPage(title: String, onBack: () -> Unit, content: @Composable () -> Unit) {
    Row(Modifier.padding(horizontal = 8.dp), verticalAlignment = Alignment.CenterVertically) {
        IconButton(onClick = onBack) { Icon(Icons.AutoMirrored.Outlined.ArrowBack, stringResource(R.string.back)) }
        Text(title, style = MaterialTheme.typography.titleMedium)
    }
    Spacer(Modifier.height(4.dp))
    content()
}

/**
 * 只有文件、没有画面的那一页：设备菜单点「双栏互传」进来就是这里。
 *
 * 不开画面通道（连上之后这里只发文件请求），对方桌面上一帧都不会显示在手机上，
 * 也不占带宽，传起来更快、更稳。
 */
@Composable
fun FilesOnlyScreen(session: RemoteSession, onExit: () -> Unit) {
    val phase by session.phase.collectAsState()
    Surface(Modifier.fillMaxSize(), color = MaterialTheme.colorScheme.background) {
        if (phase == RemoteSession.Phase.Live) {
            Column(Modifier.fillMaxSize()) {
                FilesPage(session, onClose = onExit, onBack = onExit, onlyPane = true)
            }
        } else {
            Column(
                Modifier.fillMaxSize().padding(24.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.Center,
            ) {
                CircularProgressIndicator()
                Spacer(Modifier.height(14.dp))
                Text(
                    stringResource(R.string.connecting),
                    style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                Spacer(Modifier.height(18.dp))
                TextButton(onClick = onExit) { Text(stringResource(R.string.back)) }
            }
        }
    }
}

/** 分类：文件互传：菜单一层、双栏互传是它的子页（标题栏和返回都在这里统一管） */
@Composable
private fun FilesPage(
    session: RemoteSession,
    onClose: () -> Unit,
    onBack: () -> Unit,
    /** 只有双栏这一页（设备菜单「双栏互传」进来）：返回就直接退出，不再回菜单 */
    onlyPane: Boolean = false,
) {
    val key = session.lastFilesKey
    // 双栏互传：左边手机、右边电脑（浅色文件管理页，自己画标题栏和返回）
    var pane by remember { mutableStateOf(onlyPane) }
    if (pane) {
        PaneTransfer(
            session,
            onBack = if (!onlyPane) ({ pane = false }) else onBack,
        )
    } else {
        SubPage(stringResource(R.string.cat_files), onBack) {
            FilesMenu(session, key, onClose, onPane = { pane = true })
        }
    }
}

/** 文件互传那一层菜单：发送 / 双栏互传 / 从电脑下载 */
@Composable
private fun FilesMenu(
    session: RemoteSession,
    key: Long?,
    onClose: () -> Unit,
    onPane: () -> Unit,
) {
    val ctx = LocalContext.current
    // 发送：系统的文件选择器，选中的文件进对方的剪贴板（对方粘贴时才传）
    val pick = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        Trace.log("files", "选择器回来：${uris?.size ?: 0} 个")
        // 选择器回来了，这个菜单的活儿才算完：以前是点"发送"就立刻关掉菜单，菜单一关，
        // 这个 launcher 跟着被注销，选择器的结果就再也回不来了（日志里只有"点了发送文件"，没有"选择器回来"）
        onClose()
        if (!uris.isNullOrEmpty()) {
            val send: (JSONArray) -> Boolean = { files -> session.offerFiles(files) }
            if (!ClipFiles.offer(ctx, uris, send)) {
                Toast.makeText(ctx, R.string.files_send_failed, Toast.LENGTH_SHORT).show()
            } else {
                Toast.makeText(ctx, R.string.files_sent, Toast.LENGTH_SHORT).show()
            }
        }
    }
    MenuRow(stringResource(R.string.files_send), stringResource(R.string.files_send_desc)) {
        Trace.log("files", "点了发送文件（连着=${session.canOfferFiles()}）")
        runCatching { pick.launch(arrayOf("*/*")) }.onFailure {
            Trace.log("files", "打不开文件选择器", it)
            Toast.makeText(ctx, R.string.files_send_failed, Toast.LENGTH_SHORT).show()
            onClose()
        }
    }
    MenuRow(stringResource(R.string.files_pane), stringResource(R.string.files_pane_desc)) {
        Trace.log("files", "点了双栏互传（连着=${session.canOfferFiles()}）")
        onPane()
    }
    // 下载：对方刚发来的那批，存进手机的"下载/Airhand"
    MenuRow(
        stringResource(R.string.files_download),
        if (key != null) stringResource(R.string.files_download_desc) else stringResource(R.string.files_none),
    ) {
        Trace.log("files", "点了从电脑下载文件：key=$key")
        if (key != null) {
            ClipFiles.save(ctx, key)
            Toast.makeText(ctx, R.string.files_saved, Toast.LENGTH_SHORT).show()
        } else {
            Toast.makeText(ctx, R.string.files_none, Toast.LENGTH_SHORT).show()
        }
        onClose()
    }
    Text(
        stringResource(R.string.files_note),
        style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = Modifier.padding(horizontal = 24.dp, vertical = 8.dp),
    )
}

/** 控制 Mac 时互换外接键盘的 Ctrl 和 ⌘：只换键盘上的键，下面的快捷键和键盘上方的特殊键不变。按设备记住 */
@Composable
private fun SwapCtrlCommand(session: RemoteSession) {
    val on by session.swapCtrlCommand.collectAsState()
    ToggleRow(
        title = stringResource(R.string.swap_ctrl_command),
        desc = stringResource(R.string.swap_ctrl_command_desc),
        checked = on,
        onChange = session::setSwapCtrlCommand,
    )
    HorizontalDivider(Modifier.padding(vertical = 8.dp, horizontal = 16.dp))
}

/**
 * 快捷键（控制电脑时）：菜单 → 操作 → 键盘里是一列，键盘的快捷键面板（[panel]）里是一格格的按钮，点了就发。
 * 两处都能添加、编辑（点名字改名字和按键、上下移、删自己加的）；按被控端的系统分开存，两处看的是同一份（[ShortcutStore]）
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Shortcuts(os: OsKind, onSend: (List<String>) -> Unit, panel: Boolean = false) {
    if (!ShortcutDefaults.supports(os)) return
    val store = AirhandApp.instance.shortcuts
    val saved by store.flow.collectAsState()
    val items = store.list(os, saved)
    val context = LocalContext.current
    val labels = remember(os) { ShortcutDefaults.forOs(os).associate { it.id to it.label } }
    fun defaultName(item: SavedShortcut): String? = labels[item.id]?.let { context.getString(it) }
    fun name(item: SavedShortcut): String = item.title ?: defaultName(item) ?: item.id
    var editing by remember(os) { mutableStateOf(false) }
    var selected by remember(os) { mutableStateOf<SavedShortcut?>(null) }
    fun move(index: Int, by: Int) = store.save(os, items.toMutableList().apply { add(index + by, removeAt(index)) })

    Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp), verticalAlignment = Alignment.CenterVertically) {
        TextButton(onClick = { selected = SavedShortcut.custom() }) { Text(stringResource(R.string.shortcut_add)) }
        Spacer(Modifier.weight(1f))
        TextButton(onClick = { editing = !editing }) {
            Text(stringResource(if (editing) R.string.shortcut_done else R.string.shortcut_edit))
        }
    }
    if (panel && !editing) {
        FlowRow(
            modifier = Modifier.fillMaxWidth().padding(horizontal = 8.dp),
            horizontalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            items.forEach { item -> Key(name(item), compact = true, feedback = true) { onSend(item.codes) } }
        }
    } else items.forEachIndexed { index, item ->
        Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(
                name(item),
                style = MaterialTheme.typography.bodyLarge,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier
                    .weight(1f)
                    .clickable { if (editing) selected = item else onSend(item.codes) }
                    .padding(horizontal = 8.dp, vertical = 12.dp),
            )
            if (editing) {
                IconButton(onClick = { move(index, -1) }, enabled = index > 0) {
                    Icon(Icons.Outlined.ArrowUpward, stringResource(R.string.shortcut_move_up))
                }
                IconButton(onClick = { move(index, 1) }, enabled = index < items.lastIndex) {
                    Icon(Icons.Outlined.ArrowDownward, stringResource(R.string.shortcut_move_down))
                }
                if (item.custom) {
                    IconButton(onClick = { store.save(os, items.filterNot { it.id == item.id }) }) {
                        Icon(Icons.Outlined.Delete, stringResource(R.string.delete))
                    }
                } else {
                    Spacer(Modifier.size(48.dp))
                }
            }
        }
    }
    selected?.let { item ->
        ShortcutDialog(
            os,
            item,
            isNew = items.none { it.id == item.id },
            defaultName = defaultName(item),
            onDismiss = { selected = null },
            onSave = { changed ->
                store.save(os, if (items.any { it.id == changed.id }) items.map { if (it.id == changed.id) changed else it } else items + changed)
                selected = null
            },
        )
    }
}

/** 添加 / 编辑一个快捷键：名字和按键（选键时名字还空着就先填上按键）。名字和内置的一样时不存，换了语言跟着变 */
@Composable
private fun ShortcutDialog(
    os: OsKind,
    item: SavedShortcut,
    isNew: Boolean,
    defaultName: String?,
    onDismiss: () -> Unit,
    onSave: (SavedShortcut) -> Unit,
) {
    val context = LocalContext.current
    val text: (Int) -> String = { context.getString(it) }
    fun keysName(codes: List<String>) = codes.joinToString("+") { keyLabel(it, os == OsKind.MAC, text) }
    var title by remember { mutableStateOf(item.title ?: defaultName.orEmpty()) }
    var codes by remember { mutableStateOf(item.codes) }
    var picking by remember { mutableStateOf(false) }
    if (picking) {
        KeyPicker(
            initial = codes,
            onStick = null,
            onPick = {
                codes = SavedShortcut.ordered(it)
                if (title.isBlank()) title = keysName(codes)
                picking = false
            },
            onDismiss = { picking = false },
            keyboardOnly = true,
            macKeys = os == OsKind.MAC,
            maxKeys = SavedShortcut.MAX_KEYS,
        )
        return
    }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(if (isNew) R.string.shortcut_add else R.string.shortcut_edit)) },
        text = {
            Column {
                OutlinedTextField(
                    value = title,
                    onValueChange = { title = it },
                    label = { Text(stringResource(R.string.shortcut_name)) },
                    singleLine = true,
                )
                TextButton(onClick = { picking = true }) {
                    Text(if (codes.isEmpty()) stringResource(R.string.shortcut_pick) else keysName(codes))
                }
            }
        },
        confirmButton = {
            TextButton(
                onClick = {
                    val name = title.trim()
                    onSave(item.copy(title = name.takeUnless { it == defaultName }, codes = codes))
                },
                enabled = title.isNotBlank() && codes.isNotEmpty(),
            ) { Text(stringResource(R.string.save)) }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.cancel)) } },
    )
}

/** 系统操作的名字 */
@Composable
fun actionLabel(a: SystemAction): String = stringResource(
    when (a) {
        SystemAction.BACK -> R.string.action_back
        SystemAction.HOME -> R.string.action_home
        SystemAction.RECENTS -> R.string.action_recents
        SystemAction.NOTIFICATIONS -> R.string.action_notifications
        SystemAction.QUICK_SETTINGS -> R.string.action_quick_settings
        SystemAction.SCREENSHOT -> R.string.action_screenshot
        SystemAction.LOCK_SCREEN -> R.string.action_lock_screen
        SystemAction.POWER_MENU -> R.string.action_power_menu
        SystemAction.VOLUME_UP -> R.string.action_volume_up
        SystemAction.VOLUME_DOWN -> R.string.action_volume_down
    },
)

@Composable
private fun SystemActions(actions: List<SystemAction>, onSend: (SystemAction) -> Unit) {
    actions.forEach { a ->
        Text(
            actionLabel(a),
            style = MaterialTheme.typography.bodyLarge,
            modifier = Modifier
                .fillMaxWidth()
                .clickable { onSend(a) }
                .padding(horizontal = 24.dp, vertical = 14.dp),
        )
    }
}

@Composable
private fun Displays(session: RemoteSession, onDone: () -> Unit) {
    val displays by session.displays.collectAsState()
    val current by session.currentDisplay.collectAsState()
    val virtualCount by session.virtualDisplayCount.collectAsState()
    val virtualMax by session.virtualDisplayMax.collectAsState()
    displays.forEach { d ->
        Row(
            Modifier
                .fillMaxWidth()
                .clickable {
                    session.selectDisplay(d.index)
                    onDone()
                }
                .padding(horizontal = 16.dp, vertical = 10.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            RadioButton(selected = d.index == current, onClick = null)
            Spacer(Modifier.width(12.dp))
            Column {
                Text(
                    stringResource(R.string.display_n, d.index + 1) + if (d.primary) " · " + stringResource(R.string.display_primary) else "",
                    style = MaterialTheme.typography.bodyLarge,
                )
                Text("${d.width} × ${d.height}", style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        }
    }
    if (virtualMax > 0) {
        HorizontalDivider(Modifier.padding(vertical = 8.dp))
        Row(
            Modifier
                .fillMaxWidth()
                .clickable(enabled = virtualCount < virtualMax) { session.addVirtualDisplay() }
                .padding(horizontal = 20.dp, vertical = 12.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Column(Modifier.weight(1f)) {
                Text(
                    stringResource(R.string.display_new_virtual),
                    style = MaterialTheme.typography.bodyLarge,
                    color = if (virtualCount < virtualMax) MaterialTheme.colorScheme.onSurface else MaterialTheme.colorScheme.onSurface.copy(alpha = 0.4f),
                )
                Text(
                    stringResource(R.string.display_new_virtual_desc),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            Text("$virtualCount/$virtualMax", style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        if (virtualCount > 0) {
            TextButton(
                onClick = { session.removeVirtualDisplay() },
                modifier = Modifier.padding(horizontal = 12.dp),
            ) { Text(stringResource(R.string.display_remove_virtual)) }
        }
    }
}

@Composable
private fun VideoCategoryPage(
    session: RemoteSession,
    settings: Settings,
    onUpdate: ((Settings) -> Settings) -> Unit,
) {
    val q by session.quality.collectAsState()
    val hello by session.hello.collectAsState()
    val encoder by session.encoder.collectAsState()
    QualityControls(
        q = q,
        preferred = Codec.fromWire(settings.codec),
        available = if (hello != null) session.usableCodecs() else emptyList(),
        onQuality = session::setQuality,
        onCodec = session::setCodec,
        inSession = true,
    )
    encoder?.let { e ->
        Text(
            stringResource(R.string.encoder_info, e.codec.label, e.width, e.height, e.name, stringResource(if (e.hardware) R.string.hardware else R.string.software)),
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.padding(horizontal = 24.dp, vertical = 8.dp),
        )
    }
    ToggleRow(
        title = stringResource(R.string.show_stats),
        desc = stringResource(R.string.show_stats_desc),
        checked = settings.showStats,
    ) { v -> onUpdate { it.copy(showStats = v) } }
    if (session.extension == null) ToggleRow(
        title = stringResource(R.string.auto_rotate),
        desc = stringResource(R.string.auto_rotate_desc),
        checked = settings.autoRotate,
    ) { v -> onUpdate { it.copy(autoRotate = v) } }
}

/** 虚拟鼠标独立于游戏方案，两个菜单入口编辑同一份偏好。 */
@Composable
private fun VirtualMouseOptions(code: String, mouse: VirtualMouse) {
    fun save(next: VirtualMouse) = AirhandApp.instance.games.setDevice(code, mouse = next)
    ToggleRow(
        title = stringResource(R.string.virtual_mouse),
        desc = stringResource(R.string.virtual_mouse_desc),
        checked = mouse.enabled,
    ) { save(mouse.copy(enabled = it)) }
    if (mouse.enabled) {
        val size = VirtualMouse.SIZE
        val opacity = VirtualMouse.OPACITY
        PercentSliderRow(stringResource(R.string.game_size), mouse.size, size.first, size.last, 5) { save(mouse.copy(size = it)) }
        PercentSliderRow(stringResource(R.string.game_opacity), mouse.opacity, opacity.first, opacity.last, 5) { save(mouse.copy(opacity = it)) }
    }
}

/** 鼠标与触控（虚拟鼠标、锁定鼠标、本地光标、外接鼠标滚轮、屏幕双指滑动） */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun MouseTouchCategoryPage(
    session: RemoteSession,
    os: OsKind,
    settings: Settings,
    mouse: VirtualMouse,
    onUpdate: ((Settings) -> Settings) -> Unit,
) {
    val mouseLock by session.mouseLock.collectAsState()
    val lockable = os != OsKind.ANDROID && os != OsKind.IOS

    if (lockable) {
        VirtualMouseOptions(session.deviceId, mouse)
        ToggleRow(
            title = stringResource(if (mouseLock) R.string.menu_mouse_lock_on else R.string.menu_mouse_lock_off),
            desc = stringResource(R.string.menu_mouse_lock_desc),
            checked = mouseLock,
        ) { v -> session.mouseLock.value = v }
    }
    ToggleRow(
        title = stringResource(R.string.local_cursor),
        desc = stringResource(R.string.local_cursor_desc),
        checked = settings.localCursor,
    ) { v -> onUpdate { it.copy(localCursor = v) } }

    MenuSection(stringResource(R.string.scroll_section_mouse))
    PercentSliderRow(
        label = stringResource(R.string.wheel_speed),
        value = settings.wheelSpeed,
        min = Settings.WHEEL_SPEED_MIN,
        max = Settings.WHEEL_SPEED_MAX,
        step = Settings.WHEEL_SPEED_STEP,
    ) { v -> onUpdate { it.copy(wheelSpeed = v) } }
    Text(
        stringResource(R.string.wheel_mode),
        style = MaterialTheme.typography.bodyMedium,
        modifier = Modifier.padding(start = 24.dp, end = 24.dp, top = 6.dp, bottom = 4.dp),
    )
    FlowRow(Modifier.padding(horizontal = 20.dp), horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        WheelMode.entries.forEach { m ->
            FilterChip(
                selected = settings.wheelMode == m,
                onClick = { onUpdate { it.copy(wheelMode = m) } },
                label = { Text(wheelModeName(m)) },
            )
        }
    }
    Text(
        wheelModeDesc(settings.wheelMode),
        style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = Modifier.padding(horizontal = 24.dp, vertical = 2.dp),
    )
    ToggleRow(
        title = stringResource(R.string.smooth_wheel),
        desc = stringResource(R.string.smooth_wheel_desc),
        checked = settings.smoothWheel,
    ) { v -> onUpdate { it.copy(smoothWheel = v) } }
    ToggleRow(
        title = stringResource(R.string.reverse_wheel),
        desc = stringResource(R.string.reverse_wheel_desc),
        checked = settings.reverseWheel,
    ) { v -> onUpdate { it.copy(reverseWheel = v) } }

    MenuSection(stringResource(R.string.scroll_section_touch))
    PercentSliderRow(
        label = stringResource(R.string.touch_scroll_speed),
        value = settings.touchScrollSpeed,
        min = Settings.TOUCH_SCROLL_MIN,
        max = Gestures.maxScrollPercent(LocalDensity.current.density, Settings.TOUCH_SCROLL_STEP),
        step = Settings.TOUCH_SCROLL_STEP,
    ) { v -> onUpdate { it.copy(touchScrollSpeed = v) } }
    ToggleRow(
        title = stringResource(R.string.touch_scroll_fling),
        desc = stringResource(R.string.touch_scroll_fling_desc),
        checked = settings.touchScrollFling,
    ) { v -> onUpdate { it.copy(touchScrollFling = v) } }
}

/** 键盘与输入（双击侧边线开关键盘、Mac 互换 Ctrl/⌘、快捷键/系统操作） */
@Composable
private fun KeyboardCategoryPage(
    session: RemoteSession,
    os: OsKind,
    actions: List<SystemAction>,
    settings: Settings,
    onUpdate: ((Settings) -> Settings) -> Unit,
    onSendCombo: (List<String>) -> Unit,
    onSendAction: (SystemAction) -> Unit,
) {
    ToggleRow(
        title = stringResource(R.string.double_tap_keyboard),
        desc = stringResource(R.string.double_tap_keyboard_desc),
        checked = settings.doubleTapKeyboard,
    ) { v -> onUpdate { it.copy(doubleTapKeyboard = v) } }

    MenuSection(stringResource(R.string.menu_shortcuts))
    if (actions.isNotEmpty()) {
        SystemActions(actions, onSendAction)
    } else {
        if (ShortcutDefaults.supports(os)) ShortcutCaptureRow(session)
        if (os == OsKind.MAC) SwapCtrlCommand(session)
        Shortcuts(os, onSendCombo)
    }

}

/**
 * 手柄：对方说了它能不能接才显示（和桌面版工具栏的手柄菜单一样）：开关、现在怎么样（接不了的话为什么）、
 * 这里用过的手柄
 */
@Composable
private fun GamepadSection(session: RemoteSession, os: OsKind) {
    val state by session.gamepadState.collectAsState()
    val detail by session.gamepadDetail.collectAsState()
    val enabled by session.gamepadEnabled.collectAsState()
    val pads by session.localPads.collectAsState()
    val s = state ?: return
    val ctx = LocalContext.current
    ToggleRow(
        title = stringResource(R.string.gamepad_toggle),
        desc = Messages.gamepadHint(ctx, s, os, detail),
        checked = enabled,
        warning = s != GamepadSupport.READY,
        onChange = session::setGamepadEnabled,
    )
    Text(
        if (pads.isEmpty()) {
            stringResource(R.string.gamepad_none)
        } else {
            pads.joinToString("\n") {
                ctx.getString(if (it.rumble) R.string.gamepad_item else R.string.gamepad_no_rumble, it.pad + 1, it.name)
            }
        },
        style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = Modifier.padding(horizontal = 24.dp, vertical = 4.dp),
    )
}

/** 菜单二级页里的一节：分隔线加标题 */
@Composable
private fun MenuSection(title: String) {
    HorizontalDivider(Modifier.padding(vertical = 8.dp, horizontal = 16.dp))
    Text(
        title,
        style = MaterialTheme.typography.titleSmall,
        color = MaterialTheme.colorScheme.primary,
        modifier = Modifier.padding(horizontal = 24.dp, vertical = 4.dp),
    )
}

/**
 * 百分比滑块（[min]..[max]，按 [step] 取整）。拖动时只改显示的值，松手才交给 [onChange]：
 * 设置每改一次就写一次文件，拖一下不该写几十次
 */
@Composable
private fun PercentSliderRow(label: String, value: Int, min: Int, max: Int, step: Int, onChange: (Int) -> Unit) {
    var shown by remember(value, min, max) { mutableIntStateOf(value.coerceIn(min, max)) }
    Column(Modifier.fillMaxWidth().padding(horizontal = 24.dp, vertical = 4.dp)) {
        Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
            Text(label, style = MaterialTheme.typography.bodyMedium)
            Text(
                stringResource(R.string.percent, shown),
                style = MaterialTheme.typography.labelLarge,
                color = MaterialTheme.colorScheme.primary,
            )
        }
        Slider(
            value = shown.toFloat(),
            onValueChange = { shown = snapPercent(it, min, max, step) },
            onValueChangeFinished = { if (shown != value) onChange(shown) },
            valueRange = min.toFloat()..max.toFloat(),
        )
    }
}

@Composable
private fun ClipboardActions(session: RemoteSession, onDone: () -> Unit) {
    val app = AirhandApp.instance
    val ctx = LocalContext.current
    fun withText(f: (String) -> Unit) {
        val t = app.clipboard.read()
        if (t.isNullOrEmpty()) {
            android.widget.Toast.makeText(ctx, R.string.problem_no_clipboard_text, android.widget.Toast.LENGTH_SHORT).show()
        } else {
            f(t)
            onDone()
        }
    }
    MenuRow(stringResource(R.string.clipboard_send), stringResource(R.string.clipboard_send_desc)) {
        withText {
            session.sendClipboard(it)
            android.widget.Toast.makeText(ctx, R.string.clipboard_sent, android.widget.Toast.LENGTH_SHORT).show()
        }
    }
    MenuRow(stringResource(R.string.clipboard_type), stringResource(R.string.clipboard_type_desc)) {
        withText { session.typeText(it) }
    }
}

/**
 * 防窥模式：对方所有的显示器黑屏、键盘鼠标不起作用，只有控制端看得到、操作得了（和桌面版工具栏的盾牌菜单一样）。
 * 开关下面写着现在怎么样：正在打开、开着、没能打开的原因、开不了的原因
 */
@Composable
private fun Privacy(session: RemoteSession, os: OsKind) {
    val state by session.privacyState.collectAsState()
    val detail by session.privacyDetail.collectAsState()
    // 会话断了：对方还没重新说（重连上了接着显示，要不要开着已经在握手里告诉它了）
    val s = state ?: run {
        Text(
            stringResource(R.string.session_reconnecting),
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.padding(horizontal = 24.dp, vertical = 12.dp),
        )
        return
    }
    val mac = os == OsKind.MAC
    val hint = when (s) {
        PrivacyState.UNAVAILABLE -> stringResource(if (mac) R.string.privacy_unavailable_mac else R.string.privacy_unavailable)
        PrivacyState.NOT_ALLOWED -> stringResource(R.string.privacy_not_allowed)
        PrivacyState.STARTING -> stringResource(if (mac) R.string.privacy_starting_mac else R.string.privacy_starting)
        PrivacyState.ON -> stringResource(R.string.privacy_on)
        PrivacyState.SCREEN_ONLY -> stringResource(R.string.privacy_screen_only)
        PrivacyState.FAILED -> stringResource(R.string.privacy_failed, detail ?: "—")
        PrivacyState.OFF -> stringResource(if (mac) R.string.privacy_off_mac else R.string.privacy_off)
    }
    ToggleRow(
        title = stringResource(R.string.privacy_toggle),
        desc = hint,
        checked = s.active,
        enabled = s.usable,
        warning = s == PrivacyState.FAILED,
        onChange = session::setPrivacy,
    )
    if (s.usable) {
        HorizontalDivider(Modifier.padding(vertical = 8.dp, horizontal = 16.dp))
        Text(
            stringResource(R.string.privacy_note),
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.padding(horizontal = 16.dp, vertical = 4.dp),
        )
    }
}

@Composable
internal fun MenuRow(title: String, desc: String, onClick: () -> Unit) {
    Column(
        Modifier
            .fillMaxWidth()
            .clickable(onClick = onClick)
            .padding(horizontal = 24.dp, vertical = 12.dp),
    ) {
        Text(title, style = MaterialTheme.typography.bodyLarge)
        Text(desc, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
    }
}

// ───────────────────────────── 手势说明 ─────────────────────────────

private fun gestureList(mode: Gestures.Mode): List<Pair<Int, Int>> = when (mode) {
    Gestures.Mode.TRACKPAD -> listOf(
        R.string.g_slide to R.string.g_move_pointer,
        R.string.g_tap to R.string.g_left_click,
        R.string.g_hold_release to R.string.g_right_click,
        R.string.g_hold_slide to R.string.g_drag,
        R.string.g_two_tap to R.string.g_right_click,
        R.string.g_two_slide to R.string.g_scroll,
        R.string.g_pinch to R.string.g_zoom,
        R.string.g_three_tap to R.string.g_keyboard,
    )
    Gestures.Mode.TOUCH -> listOf(
        R.string.g_tap to R.string.g_click_there,
        R.string.g_long_press to R.string.g_right_click_there,
        R.string.g_slide to R.string.g_drag,
        R.string.g_two_slide to R.string.g_scroll,
        R.string.g_pinch to R.string.g_zoom_pan,
        R.string.g_two_tap to R.string.g_right_click,
        R.string.g_three_tap to R.string.g_keyboard,
    )
    Gestures.Mode.PASSTHROUGH -> listOf(
        R.string.g_touch to R.string.g_same_as_phone,
        R.string.g_pinch to R.string.g_zoom_pan_local,
        R.string.g_nav_keys to R.string.g_nav_keys_desc,
        R.string.g_three_tap to R.string.g_keyboard,
    )
    Gestures.Mode.MULTITOUCH -> listOf(
        R.string.g_touch to R.string.g_same_as_phone,
        R.string.g_fingers to R.string.g_fingers_desc,
        R.string.g_nav_keys to R.string.g_nav_keys_desc,
        R.string.g_menu_keyboard to R.string.g_keyboard,
    )
}

@Composable
private fun GestureHelp(mode: Gestures.Mode) {
    gestureList(mode).forEach { (g, a) ->
        Row(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            Text(stringResource(g), style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.SemiBold, modifier = Modifier.weight(0.42f))
            Text(stringResource(a), style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.weight(0.58f))
        }
    }
    Text(
        stringResource(R.string.tips_menu),
        style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = Modifier.padding(horizontal = 16.dp, vertical = 8.dp),
    )
}

/** 第一次用某种操作方式时的手势说明 */
@Composable
private fun GestureTips(mode: Gestures.Mode, onDone: () -> Unit) {
    Box(
        Modifier
            .fillMaxSize()
            .background(Color.Black.copy(alpha = 0.6f))
            .clickable(onClick = onDone),
        contentAlignment = Alignment.Center,
    ) {
        Surface(shape = RoundedCornerShape(24.dp), color = MaterialTheme.colorScheme.surfaceContainerHigh, modifier = Modifier.widthIn(max = 420.dp).padding(24.dp)) {
            Column(Modifier.verticalScroll(rememberScrollState()).padding(vertical = 20.dp)) {
                Text(
                    stringResource(
                        when (mode) {
                            Gestures.Mode.TRACKPAD -> R.string.tips_trackpad
                            Gestures.Mode.TOUCH -> R.string.tips_touch
                            Gestures.Mode.PASSTHROUGH, Gestures.Mode.MULTITOUCH -> R.string.tips_passthrough
                        },
                    ),
                    style = MaterialTheme.typography.titleMedium,
                    modifier = Modifier.padding(horizontal = 16.dp),
                )
                Spacer(Modifier.height(8.dp))
                GestureHelp(mode)
                Button(onClick = onDone, modifier = Modifier.align(Alignment.End).padding(horizontal = 20.dp)) {
                    Text(stringResource(R.string.got_it))
                }
            }
        }
    }
}

// ───────────────────────────── 键盘上方的特殊键 / 手机导航键 ─────────────────────────────

/**
 * 键盘上方的特殊键。控制电脑时右边多一个“快捷键”（[onShortcuts]）：点了把系统键盘换成快捷键面板
 * （[shortcuts]，在特殊键下面），这时它变成“键盘”，再点换回来
 */
@Composable
private fun KeysBar(
    kb: KeyboardController,
    os: OsKind,
    compact: Boolean = false,
    shortcuts: Boolean = false,
    onShortcuts: (() -> Unit)?,
    onHide: () -> Unit,
    modifier: Modifier,
) {
    val meta = if (os == OsKind.MAC) "⌘" else if (os == OsKind.ANDROID) "◯" else "Win"
    Column(modifier.fillMaxWidth().background(Color(0xFF1B1F2B))) {
        Row(Modifier.height(if (compact) 36.dp else 44.dp), verticalAlignment = Alignment.CenterVertically) {
            Row(
                Modifier
                    .weight(1f)
                    .horizontalScroll(rememberScrollState())
                    .padding(horizontal = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Key("Esc", compact) { kb.press("Escape") }
                Key("Tab", compact) { kb.press("Tab") }
                ModKey("Ctrl", kb, KeyboardController.Mod.CTRL, compact)
                ModKey(if (os == OsKind.MAC) "⌥" else "Alt", kb, KeyboardController.Mod.ALT, compact)
                ModKey("⇧", kb, KeyboardController.Mod.SHIFT, compact)
                ModKey(meta, kb, KeyboardController.Mod.META, compact)
                Key("←", compact) { kb.press("ArrowLeft") }
                Key("↑", compact) { kb.press("ArrowUp") }
                Key("↓", compact) { kb.press("ArrowDown") }
                Key("→", compact) { kb.press("ArrowRight") }
                Key("Del", compact) { kb.press("Delete") }
                Key("Home", compact) { kb.press("Home") }
                Key("End", compact) { kb.press("End") }
                Key("PgUp", compact) { kb.press("PageUp") }
                Key("PgDn", compact) { kb.press("PageDown") }
                for (i in 1..12) Key("F$i", compact) { kb.press("F$i") }
            }
            if (onShortcuts != null) {
                Key(stringResource(if (shortcuts) R.string.menu_keyboard else R.string.menu_shortcuts), compact, onClick = onShortcuts)
            }
            IconButton(onClick = onHide, modifier = Modifier.size(if (compact) 36.dp else 44.dp)) {
                Icon(Icons.Outlined.KeyboardHide, stringResource(R.string.hide_keyboard), tint = Color.White)
            }
        }
        if (shortcuts) {
            // 没套 Surface：面板里没写颜色的字和图标用白色（不然是黑色）
            CompositionLocalProvider(LocalContentColor provides Color.White) {
                Column(
                    Modifier
                        .fillMaxWidth()
                        .weight(1f)
                        .verticalScroll(rememberScrollState())
                        .padding(bottom = 8.dp),
                ) {
                    Shortcuts(os, kb::chord, panel = true)
                }
            }
        }
    }
}

@Composable
private fun Key(label: String, compact: Boolean = false, feedback: Boolean = false, onClick: () -> Unit) {
    val interaction = remember { MutableInteractionSource() }
    val pressed by interaction.collectIsPressedAsState()
    var flashSerial by remember { mutableIntStateOf(0) }
    val view = LocalView.current
    LaunchedEffect(flashSerial) {
        if (flashSerial > 0) {
            delay(220)
            flashSerial = 0
        }
    }
    val click = if (feedback) Modifier.clickable(interactionSource = interaction, indication = null) {
        onClick()
        view.performHapticFeedback(HapticFeedbackConstants.KEYBOARD_TAP)
        flashSerial++
    } else Modifier.clickable(onClick = onClick)
    Box(
        Modifier
            .padding(horizontal = 2.dp, vertical = if (compact) 3.dp else 4.dp)
            .widthIn(min = if (compact) 40.dp else 44.dp)
            .height(if (compact) 30.dp else 36.dp)
            .clip(RoundedCornerShape(8.dp))
            .background(if (feedback && (pressed || flashSerial > 0)) Color(0xFF474A53) else Color(0xFF2C3244))
            .then(click)
            .padding(horizontal = if (compact) 8.dp else 10.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(label, color = Color.White, fontSize = if (compact) 13.sp else 14.sp)
    }
}

@Composable
private fun ModKey(label: String, kb: KeyboardController, m: KeyboardController.Mod, compact: Boolean = false) {
    val st = kb.state(m)
    Box(
        Modifier
            .padding(horizontal = 2.dp, vertical = if (compact) 3.dp else 4.dp)
            .widthIn(min = if (compact) 44.dp else 48.dp)
            .height(if (compact) 30.dp else 36.dp)
            .clip(RoundedCornerShape(8.dp))
            .background(
                when (st) {
                    KeyboardController.Sticky.LOCK -> Brand.accent
                    KeyboardController.Sticky.ONCE -> Brand.accent.copy(alpha = 0.45f)
                    KeyboardController.Sticky.OFF -> Color(0xFF2C3244)
                },
            )
            .then(if (st == KeyboardController.Sticky.LOCK) Modifier.border(2.dp, Color.White.copy(alpha = 0.7f), RoundedCornerShape(8.dp)) else Modifier)
            .clickable { kb.toggle(m) }
            .padding(horizontal = if (compact) 8.dp else 10.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(label, color = Color.White, fontSize = if (compact) 13.sp else 14.sp, fontWeight = if (st != KeyboardController.Sticky.OFF) FontWeight.Bold else FontWeight.Normal)
    }
}

/** 控制手机时的返回 / 主页 / 最近任务（对方能执行哪些就显示哪些） */
@Composable
private fun AndroidNavBar(actions: List<SystemAction>, onAction: (SystemAction) -> Unit, modifier: Modifier) {
    Row(
        modifier
            .fillMaxWidth()
            .background(Color.Black)
            .windowInsetsPadding(WindowInsets.navigationBars),
        horizontalArrangement = Arrangement.SpaceEvenly,
        verticalAlignment = Alignment.CenterVertically,
    ) {
        for (a in actions) {
            val symbol = when (a) {
                SystemAction.BACK -> "◁"
                SystemAction.HOME -> "○"
                else -> "▢"
            }
            NavKey(symbol, actionLabel(a)) { onAction(a) }
        }
    }
}

@Composable
private fun NavKey(symbol: String, desc: String, onClick: () -> Unit) {
    Box(
        Modifier
            .size(width = 72.dp, height = 44.dp)
            .clip(RoundedCornerShape(22.dp))
            .clickable(onClickLabel = desc, onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        Text(symbol, color = Color.White, fontSize = 22.sp)
    }
}

@Composable
private fun NoticePill(text: String, onDismiss: () -> Unit) {
    AnimatedVisibility(true, enter = fadeIn(), exit = fadeOut()) {
        Surface(shape = RoundedCornerShape(14.dp), color = Color(0xE6261E10)) {
            Row(Modifier.padding(start = 12.dp, top = 6.dp, bottom = 6.dp, end = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                Icon(Icons.Outlined.WarningAmber, null, tint = Brand.warn, modifier = Modifier.size(18.dp))
                Spacer(Modifier.width(8.dp))
                Text(text, color = Color.White, style = MaterialTheme.typography.bodySmall, modifier = Modifier.weight(1f, fill = false))
                IconButton(onClick = onDismiss, modifier = Modifier.size(32.dp)) {
                    Icon(Icons.Outlined.Close, stringResource(R.string.close), tint = Color.White, modifier = Modifier.size(16.dp))
                }
            }
        }
    }
}
