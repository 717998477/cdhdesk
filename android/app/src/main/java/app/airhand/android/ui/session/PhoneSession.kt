package app.airhand.android.ui.session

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
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.asPaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.isImeVisible
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.FolderOpen
import androidx.compose.material.icons.automirrored.outlined.ArrowBack
import androidx.compose.material.icons.outlined.ArrowDownward
import androidx.compose.material.icons.outlined.ArrowUpward
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.ContentPaste
import androidx.compose.material.icons.outlined.Monitor
import androidx.compose.material.icons.outlined.Delete
import androidx.compose.material.icons.automirrored.outlined.HelpOutline
import androidx.compose.material.icons.outlined.HighQuality
import androidx.compose.material.icons.outlined.Keyboard
import androidx.compose.material.icons.outlined.KeyboardCommandKey
import androidx.compose.material.icons.outlined.KeyboardHide
import androidx.compose.material.icons.outlined.LinkOff
import androidx.compose.material.icons.outlined.Mouse
import androidx.compose.material.icons.outlined.SportsEsports
import androidx.compose.material.icons.outlined.StayCurrentLandscape
import androidx.compose.material.icons.outlined.StayCurrentPortrait
import androidx.compose.material.icons.outlined.TouchApp
import androidx.compose.material.icons.automirrored.outlined.VolumeOff
import androidx.compose.material.icons.automirrored.outlined.VolumeUp
import androidx.compose.material.icons.outlined.WarningAmber
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Slider
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import app.airhand.android.AirhandApp
import app.airhand.android.R
import app.airhand.android.controller.RemoteSession
import app.airhand.android.core.Code
import app.airhand.android.core.Codec
import app.airhand.android.core.ExtensionState
import app.airhand.android.core.GamepadSupport
import app.airhand.android.core.OsKind
import app.airhand.android.core.Trace
import app.airhand.android.core.PrivacyState
import app.airhand.android.core.SystemAction
import app.airhand.android.data.Settings
import app.airhand.android.data.SavedShortcut
import app.airhand.android.data.ShortcutDefaults
import app.airhand.android.data.TouchMode
import app.airhand.android.data.WheelMode
import app.airhand.android.ui.ConfirmDialog
import app.airhand.android.ui.Messages
import app.airhand.android.ui.OsAvatar
import app.airhand.android.ui.QualityControls
import app.airhand.android.ui.phone.wheelModeDesc
import app.airhand.android.ui.phone.wheelModeName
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

private enum class Page { MAIN, VIDEO, DISPLAYS, CLIPBOARD, MOUSE_TOUCH, KEYBOARD, ON_SCREEN_KEYS, HELP, FILES }

/**
 * 手机上的远程画面。
 *
 * 画面占满屏幕，只有一个可以拖动的小圆钮（点开是菜单），尽量不挡画面。
 * 打开键盘时上面多一排特殊键（Esc、Tab、Ctrl、方向键……）。画面不缩小：键盘上面放得下就挪到键盘上面，
 * 放不下（横屏、对方是竖着的手机）就跟着光标挪，光标所在的地方一直在键盘上面（[RemoteView.setKeyboardInset]）。
 * 控制手机时底部有返回 / 主页 / 最近任务三个键。第一次使用某种操作方式时先说明手势。
 * 控制电脑时可以在画面上叠一层游戏按键（菜单 → 屏幕按键，见 [GameControls]），编辑方案时盖上 [GameEditOverlay]。
 * 设置里打开状态信息时画面上方显示它（[StatsHud]）。
 * 横屏还是竖屏：默认跟着手机的方向，设置里关掉自动旋转则跟着对方画面走，菜单里都可以换
 * （[landscape] 是现在的方向，[onRotate] 换到另一个方向，见 [SessionActivity]）。
 */
@OptIn(ExperimentalLayoutApi::class, ExperimentalMaterial3Api::class)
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
    val failedDecoder by session.decoderFailure.collectAsState()
    val quality by session.quality.collectAsState()
    val privacy by session.privacyState.collectAsState()
    val privacyDetail by session.privacyDetail.collectAsState()
    val extension by session.extensionState.collectAsState()
    val phase by session.phase.collectAsState()
    // 连上之后以对方报告的平台为准
    val os = hello?.platform?.takeIf { it != OsKind.UNKNOWN } ?: OsKind.of(hostOs)
    val touch = hello?.touch == true
    val actions = if (session.viewOnly) emptyList() else hello?.actions ?: emptyList()

    var mode by remember(os) { mutableStateOf(initialMode(settings.touchMode, os)) }
    var menu by remember { mutableStateOf(false) }
    // 键盘换成了快捷键面板（控制电脑时）；关了键盘再打开是系统键盘
    var shortcutsOpen by remember { mutableStateOf(false) }
    LaunchedEffect(keyboardOpen.value) { if (!keyboardOpen.value) shortcutsOpen = false }
    var page by remember { mutableStateOf(Page.MAIN) }
    var confirmExit by remember { mutableStateOf(false) }
    var dismissed by remember { mutableStateOf(setOf<String>()) }
    // 防窥模式没能打开：菜单关着时也要让用户知道（关掉提示之后再失败一次时重新显示）
    LaunchedEffect(privacy) { if (privacy != PrivacyState.FAILED) dismissed = dismissed - PRIVACY_NOTICE }
    LaunchedEffect(failedDecoder) {
        if (failedDecoder == null) dismissed = dismissed.filterNot { it.startsWith("decoder:") }.toSet()
    }
    LaunchedEffect(extension) {
        if (extension != ExtensionState.FAILED) dismissed = dismissed - "extension"
        if (extension == ExtensionState.ON) view.fit()
    }
    val gm = gestureMode(mode, os, touch)
    val tipKey = gm.name.lowercase()
    val showTips = !session.viewOnly && phase == RemoteSession.Phase.Live && video != null && tipKey !in settings.tipsSeen

    // 游戏按键：只在控制电脑时有（手机那边是触摸，没有键盘可按）
    val games by app.games.flow.collectAsState()
    val gameLayout = games.layoutFor(session.code)
    val gameOn = !session.viewOnly && os != OsKind.ANDROID && os != OsKind.IOS && games.isOn(session.code) && gameLayout != null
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
    LaunchedEffect(gm) {
        view.gestures.cancel()
        view.gestures.mode = gm
        view.showCursor = !session.viewOnly && (gm == Gestures.Mode.TRACKPAD || gm == Gestures.Mode.TOUCH)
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
    val inputBar = !session.viewOnly && (if (hasShortcuts) keyboardOpen.value else imeVisible)

    BackHandler(enabled = !menu && editor == null) { confirmExit = true }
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

        // 游戏按键：连上了、没盖住、没开键盘（键盘会挡住）、没在编辑时才显示；收起、换方案都先松开按着的键
        val live = phase == RemoteSession.Phase.Live && video != null
        val showGame = gameOn && live && !covered && !inputBar && editor == null
        LaunchedEffect(showGame, gameLayout) { view.setGame(if (showGame) gameLayout else null) }
        // 画面上的手柄：只是收起时放回原位、不拔掉（游戏不会以为手柄断开了）；关掉游戏按键、换成没有手柄的方案时拔掉
        val padLayout = gameOn && gameLayout?.usesPad == true
        LaunchedEffect(padLayout) { if (!padLayout) view.screenPadGone() }

        // 被控端的提示（采集失败、不能操作……）和本机的问题
        val messages = notices.entries.filter { it.key !in dismissed }.mapNotNull {
            val n = if (session.viewOnly) Messages.forViewer(it.value) ?: return@mapNotNull null else it.value
            it.key to Messages.notice(ctx, n, os)
        } +
            listOfNotNull(
                if (session.viewOnly && live) "viewOnly" to stringResource(R.string.view_only) else null,
                audioError?.let { "localAudio" to ctx.getString(R.string.audio_playback_failed, it) },
                failedDecoder?.let {
                    "decoder:${it.wire}" to if (it == quality.codec) ctx.getString(R.string.decoder_failed, it.label)
                    else ctx.getString(R.string.decoder_fallback, it.label, quality.codec.label)
                },
                (PRIVACY_NOTICE to ctx.getString(R.string.privacy_failed, privacyDetail ?: "—")).takeIf { privacy == PrivacyState.FAILED },
                ("extension" to ctx.getString(R.string.extension_failed)).takeIf { extension == ExtensionState.FAILED },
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
            MenuHandle(
                bottomInset = barBottom + keysBar + navBar,
                doubleTapKeyboard = !session.viewOnly && settings.doubleTapKeyboard,
                onClick = {
                    page = Page.MAIN
                    menu = true
                },
                onDoubleTap = { keyboardOpen.value = !keyboardOpen.value },
            )
        }

        if (showTips && !covered) {
            GestureTips(gm, onDone = {
                app.updateSettings { it.copy(tipsSeen = it.tipsSeen + tipKey) }
            })
        } else if (showGame && GAME_TIPS !in settings.tipsSeen) {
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
        val sheet = rememberModalBottomSheetState(skipPartiallyExpanded = true)
        ModalBottomSheet(
            onDismissRequest = { menu = false },
            sheetState = sheet,
            containerColor = MaterialTheme.colorScheme.surfaceContainer,
        ) {
            val menuScroll = rememberScrollState()
            BackHandler(enabled = page != Page.MAIN) { page = Page.MAIN }
            LaunchedEffect(page) { menuScroll.scrollTo(0) }
            Column(
                Modifier
                    .verticalScroll(menuScroll)
                    .padding(bottom = 16.dp),
            ) {
                when (page) {
                    Page.MAIN -> MainMenu(
                        session, name, landscape, gameOn,
                        mode = mode,
                        onMode = { mode = it },
                        onFit = if (view.zoomed) ({ view.fit(); menu = false }) else null,
                        onRotate = {
                            menu = false
                            onRotate()
                        },
                        onKeyboard = {
                            menu = false
                            keyboardOpen.value = true
                        },
                        onPage = { page = it },
                        onClose = { menu = false },
                        onDisconnect = {
                            menu = false
                            confirmExit = true
                        },
                    )
                    Page.VIDEO -> SubPage(stringResource(R.string.cat_video), { page = Page.MAIN }) {
                        VideoCategoryPage(
                            session = session,
                            settings = settings,
                            onUpdate = { update -> app.updateSettings(update) },
                        )
                    }
                    Page.DISPLAYS -> SubPage(stringResource(R.string.menu_displays), { page = Page.MAIN }) {
                        DisplayPage(session, os, onClose = { menu = false })
                    }
                    Page.CLIPBOARD -> SubPage(stringResource(R.string.menu_clipboard), { page = Page.MAIN }) {
                        ClipboardActions(session, onDone = { menu = false })
                    }
                    Page.MOUSE_TOUCH -> SubPage(stringResource(R.string.cat_mouse_touch), { page = Page.MAIN }) {
                        MouseTouchCategoryPage(
                            session = session,
                            os = os,
                            settings = settings,
                            onUpdate = { update -> app.updateSettings(update) },
                        )
                    }
                    Page.KEYBOARD -> SubPage(stringResource(R.string.cat_keyboard), { page = Page.MAIN }) {
                        KeyboardCategoryPage(
                            session = session,
                            os = os,
                            actions = actions,
                            settings = settings,
                            onUpdate = { update -> app.updateSettings(update) },
                            onSendCombo = { codes ->
                                kb.chord(codes)
                                menu = false
                            },
                            onSendAction = { a ->
                                session.system(a)
                                menu = false
                            },
                        )
                    }
                    Page.ON_SCREEN_KEYS -> SubPage(gameKeysLabel(os), { page = Page.MAIN }) {
                        if (os != OsKind.ANDROID && os != OsKind.IOS) {
                            GamepadSection(session, os)
                            GamePage(
                                session.code,
                                onEdit = { l ->
                                    menu = false
                                    keyboardOpen.value = false
                                    app.games.setDevice(session.code, on = true, layout = l.id)
                                    editor = view.newEditor(l)
                                },
                                onClose = { menu = false },
                            )
                        } else {
                            ToggleRow(
                                title = stringResource(R.string.nav_keys),
                                desc = stringResource(R.string.nav_keys_desc),
                                checked = settings.navKeys,
                            ) { v -> app.updateSettings { it.copy(navKeys = v) } }
                        }
                    }
                    // 文件互传自己画标题栏：双栏互传 / 浏览电脑文件都是它的子页，
                    // 不然上面会多出一条「← 文件互传」，跟子页自己的返回箭头叠成两个
                    Page.FILES -> FilesPage(session, onClose = { menu = false }, onBack = { page = Page.MAIN })
                    Page.HELP -> SubPage(stringResource(R.string.menu_help), { page = Page.MAIN }) {
                        GestureHelp(gm)
                    }
                }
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

// ───────────────────────────── 浮动圆钮 ─────────────────────────────

/** 可以拖动的菜单圆钮，松手后贴到最近的左 / 右边缘；开启 [doubleTapKeyboard] 时双击直接开关键盘 */
@Composable
private fun MenuHandle(
    bottomInset: androidx.compose.ui.unit.Dp,
    doubleTapKeyboard: Boolean,
    onClick: () -> Unit,
    onDoubleTap: () -> Unit,
) {
    val density = LocalDensity.current
    val currentClick by rememberUpdatedState(onClick)
    val currentDoubleTap by rememberUpdatedState(onDoubleTap)
    var side by rememberSaveable { mutableFloatStateOf(1f) } // 0 左 1 右
    var fy by rememberSaveable { mutableFloatStateOf(0.35f) } // 纵向位置（比例）
    var drag by remember { mutableStateOf<Pair<Float, Float>?>(null) }
    val size = 48.dp
    BoxWithConstraints(
        Modifier
            .fillMaxSize()
            .windowInsetsPadding(WindowInsets.safeDrawing)
            .padding(bottom = bottomInset),
    ) {
        val wPx = with(density) { maxWidth.toPx() }
        val hPx = with(density) { maxHeight.toPx() }
        val sPx = with(density) { size.toPx() }
        val margin = with(density) { 8.dp.toPx() }
        val restX = if (side < 0.5f) margin else wPx - sPx - margin
        val restY = (fy * (hPx - sPx)).coerceIn(0f, (hPx - sPx).coerceAtLeast(0f))
        val (x, y) = drag ?: (restX to restY)
        Box(
            Modifier
                .offset { IntOffset(x.roundToInt(), y.roundToInt()) }
                .size(size)
                .alpha(if (drag != null) 1f else 0.72f)
                .clip(CircleShape)
                .background(Color.Black.copy(alpha = 0.55f))
                .border(1.dp, Color.White.copy(alpha = 0.25f), CircleShape)
                .pointerInput(wPx, hPx) {
                    detectDragGestures(
                        onDragStart = { drag = restX to restY },
                        onDragEnd = {
                            val (dx, dy) = drag ?: return@detectDragGestures
                            side = if (dx + sPx / 2 < wPx / 2) 0f else 1f
                            fy = if (hPx > sPx) (dy / (hPx - sPx)).coerceIn(0f, 1f) else 0f
                            drag = null
                        },
                        onDragCancel = { drag = null },
                    ) { change, amount ->
                        change.consume()
                        val (cx, cy) = drag ?: (restX to restY)
                        drag = (cx + amount.x).coerceIn(0f, wPx - sPx) to (cy + amount.y).coerceIn(0f, hPx - sPx)
                    }
                }
                .then(
                    if (doubleTapKeyboard) {
                        Modifier.pointerInput(Unit) {
                            detectTapGestures(
                                onTap = { currentClick() },
                                onDoubleTap = { currentDoubleTap() },
                            )
                        }
                    } else {
                        Modifier.clickable(onClick = currentClick)
                    },
                ),
            contentAlignment = Alignment.Center,
        ) {
            Box(Modifier.size(30.dp).clip(RoundedCornerShape(8.dp)).background(Brand.gradient), contentAlignment = Alignment.Center) {
                androidx.compose.foundation.Image(painterResource(R.drawable.ic_launcher_foreground), stringResource(R.string.menu), Modifier.size(44.dp))
            }
        }
    }
}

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

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun MainMenu(
    session: RemoteSession,
    name: String,
    landscape: Boolean,
    gameOn: Boolean,
    mode: UiMode,
    onMode: (UiMode) -> Unit,
    onFit: (() -> Unit)?,
    onRotate: () -> Unit,
    onKeyboard: () -> Unit,
    onPage: (Page) -> Unit,
    onClose: () -> Unit,
    onDisconnect: () -> Unit,
) {
    val stats by session.stats.collectAsState()
    val video by session.videoSize.collectAsState()
    val encoder by session.encoder.collectAsState()
    val audioOn by session.audioOn.collectAsState()
    val avSyncOn by session.avSyncOn.collectAsState()
    val mouseLock by session.mouseLock.collectAsState()
    val hostOs by session.hostOs.collectAsState()
    val safety by session.safety.collectAsState()
    val privacy by session.privacyState.collectAsState()
    val displays by session.displays.collectAsState()
    val extension by session.extensionState.collectAsState()

    Row(Modifier.padding(horizontal = 20.dp, vertical = 4.dp), verticalAlignment = Alignment.CenterVertically) {
        OsAvatar(hostOs, 40.dp)
        Spacer(Modifier.width(12.dp))
        Column(Modifier.weight(1f)) {
            Text(name.ifBlank { Code.format(session.code) }, style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
            val parts = listOfNotNull(
                if (session.viewOnly) stringResource(R.string.view_only) else null,
                encoder?.codec?.label,
                (video ?: stats?.takeIf { it.width > 0 }?.let { it.width to it.height })?.let { "${it.first}×${it.second}" },
                stats?.let { "${it.fps.roundToInt()} fps" },
                stats?.rttMs?.let { stringResource(R.string.latency_ms, it.roundToInt()) },
                stats?.let { if (it.kbps >= 1000) "%.1f Mbps".format(it.kbps / 1000) else "${it.kbps.roundToInt()} kbps" },
                stats?.let { stringResource(if (it.direct) R.string.path_direct else R.string.path_relayed) },
            )
            Text(
                parts.joinToString(" · ").ifEmpty { Code.format(session.code) },
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            // 安全码：对方显示的是同一个（电脑在托盘里，手机在"共享本机"页），不一样就是中间有人
            safety?.let {
                Text(
                    stringResource(R.string.session_safety, it),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
        }
        IconButton(onClick = onClose) { Icon(Icons.Outlined.Close, stringResource(R.string.close)) }
    }
    Spacer(Modifier.height(8.dp))

    // 4 个最高频单步快捷动作
    FlowRow(
        Modifier.padding(horizontal = 8.dp),
        maxItemsInEachRow = 4,
    ) {
        val cell = Modifier.weight(1f)
        if (!session.viewOnly) Action(Icons.Outlined.Keyboard, stringResource(R.string.menu_keyboard), cell, onClick = onKeyboard)
        Action(
            if (audioOn) Icons.AutoMirrored.Outlined.VolumeUp else Icons.AutoMirrored.Outlined.VolumeOff,
            stringResource(if (audioOn) R.string.menu_sound_on else R.string.menu_sound_off),
            cell,
            active = audioOn,
        ) { session.setAudio(!audioOn) }
        Action(
            if (landscape) Icons.Outlined.StayCurrentPortrait else Icons.Outlined.StayCurrentLandscape,
            stringResource(if (landscape) R.string.menu_to_portrait else R.string.menu_to_landscape),
            cell,
            onClick = onRotate,
        )
        Action(Icons.Outlined.LinkOff, stringResource(R.string.disconnect), cell, danger = true, onClick = onDisconnect)
    }

    HorizontalDivider(Modifier.padding(horizontal = 20.dp, vertical = 6.dp))

    if (!session.viewOnly) {
        Row(Modifier.padding(horizontal = 16.dp, vertical = 4.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            ModeCard(Icons.Outlined.Mouse, stringResource(R.string.mode_trackpad), stringResource(R.string.mode_trackpad_short), mode == UiMode.TRACKPAD, Modifier.weight(1f)) {
                onMode(UiMode.TRACKPAD)
            }
            ModeCard(Icons.Outlined.TouchApp, stringResource(R.string.mode_touch),
                stringResource(if (session.os == OsKind.ANDROID) R.string.mode_touch_phone_short else R.string.mode_touch_short),
                mode == UiMode.TOUCH, Modifier.weight(1f)) { onMode(UiMode.TOUCH) }
        }
    }
    if (onFit != null) MenuRow(stringResource(R.string.menu_fit), stringResource(R.string.menu_fit_desc), onFit)
    FlowRow(
        Modifier.padding(horizontal = 12.dp),
        maxItemsInEachRow = 3,
    ) {
        val cell = Modifier.weight(1f)
        Action(Icons.Outlined.HighQuality, stringResource(R.string.menu_quality), cell) { onPage(Page.VIDEO) }
        if (displays.size > 1 || extension != null) {
            Action(Icons.Outlined.Monitor, stringResource(R.string.menu_displays), cell, active = extension?.active == true) { onPage(Page.DISPLAYS) }
        }
        Action(Icons.Outlined.FolderOpen, stringResource(R.string.cat_files), cell, active = session.lastFilesKey != null) { onPage(Page.FILES) }
        if (!session.viewOnly) {
            Action(Icons.Outlined.ContentPaste, stringResource(R.string.menu_clipboard), cell) { onPage(Page.CLIPBOARD) }
            Action(Icons.Outlined.Mouse, stringResource(R.string.cat_mouse_touch), cell, active = mouseLock) { onPage(Page.MOUSE_TOUCH) }
            Action(Icons.Outlined.KeyboardCommandKey, stringResource(R.string.cat_keyboard), cell) { onPage(Page.KEYBOARD) }
            Action(Icons.Outlined.SportsEsports, gameKeysLabel(session.os), cell, active = gameOn) { onPage(Page.ON_SCREEN_KEYS) }
            Action(Icons.AutoMirrored.Outlined.HelpOutline, stringResource(R.string.menu_help), cell) { onPage(Page.HELP) }
        }
    }
    if (privacy != null) Privacy(session, session.os)
    ToggleRow(
        title = stringResource(R.string.av_sync),
        desc = stringResource(R.string.av_sync_desc),
        checked = avSyncOn,
        enabled = audioOn,
        onChange = session::setAvSync,
    )
}

@Composable
private fun gameKeysLabel(os: OsKind) = stringResource(
    if (os == OsKind.ANDROID || os == OsKind.IOS) R.string.cat_on_screen_keys else R.string.menu_gaming,
)

@Composable
private fun ModeCard(icon: ImageVector, title: String, desc: String, selected: Boolean, modifier: Modifier, onClick: () -> Unit) {
    val c = MaterialTheme.colorScheme
    Surface(
        onClick = onClick,
        shape = RoundedCornerShape(16.dp),
        color = if (selected) c.primaryContainer else c.surfaceContainerHigh,
        border = if (selected) androidx.compose.foundation.BorderStroke(2.dp, c.primary) else null,
        modifier = modifier,
    ) {
        Column(Modifier.padding(14.dp)) {
            Icon(icon, null, tint = if (selected) c.primary else c.onSurfaceVariant)
            Spacer(Modifier.height(6.dp))
            Text(title, style = MaterialTheme.typography.titleSmall)
            Text(desc, style = MaterialTheme.typography.bodySmall, color = c.onSurfaceVariant)
        }
    }
}

@Composable
private fun Action(
    icon: ImageVector,
    label: String,
    modifier: Modifier,
    active: Boolean = false,
    enabled: Boolean = true,
    danger: Boolean = false,
    onClick: () -> Unit,
) {
    val c = MaterialTheme.colorScheme
    Column(
        modifier
            .padding(4.dp)
            .clip(RoundedCornerShape(16.dp))
            .clickable(enabled = enabled, onClick = onClick)
            .padding(vertical = 10.dp)
            .alpha(if (enabled) 1f else 0.38f),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Box(
            Modifier
                .size(48.dp)
                .clip(CircleShape)
                .background(
                    when {
                        danger -> c.errorContainer
                        active -> c.primaryContainer
                        else -> c.surfaceContainerHighest
                    },
                ),
            contentAlignment = Alignment.Center,
        ) {
            Icon(icon, null, tint = if (danger) c.error else if (active) c.primary else c.onSurface)
        }
        Spacer(Modifier.height(6.dp))
        Text(label, style = MaterialTheme.typography.labelMedium, textAlign = TextAlign.Center, maxLines = 2)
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

/** 分类：文件互传：菜单一层、双栏互传 / 浏览电脑文件是它的子页（标题栏和返回都在这里统一管） */
@Composable
private fun FilesPage(
    session: RemoteSession,
    onClose: () -> Unit,
    onBack: () -> Unit,
    /** 只有双栏这一页（设备菜单「双栏互传」进来）：返回就直接退出，不再回菜单 */
    onlyPane: Boolean = false,
) {
    val key = session.lastFilesKey
    // 浏览电脑文件（像文件管理器一样挑，选好了复制到手机）
    var browsing by remember { mutableStateOf(false) }
    // 双栏互传：左边手机、右边电脑，勾好了点箭头（两个方向都行）
    var pane by remember { mutableStateOf(onlyPane) }
    SubPage(
        when {
            pane -> stringResource(R.string.files_pane)
            browsing -> stringResource(R.string.files_browse)
            else -> stringResource(R.string.cat_files)
        },
        when {
            pane && !onlyPane -> ({ pane = false })
            browsing -> ({ browsing = false })
            else -> onBack
        },
    ) {
        when {
            pane -> PaneTransfer(session)
            browsing -> DiskBrowser(session) { browsing = false }
            else -> FilesMenu(session, key, onClose, onBrowse = { browsing = true }, onPane = { pane = true })
        }
    }
}

/** 文件互传那一层菜单：发送 / 浏览电脑文件 / 双栏互传 / 从电脑下载 */
@Composable
private fun FilesMenu(
    session: RemoteSession,
    key: Long?,
    onClose: () -> Unit,
    onBrowse: () -> Unit,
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
    MenuRow(stringResource(R.string.files_browse), stringResource(R.string.files_browse_desc)) {
        Trace.log("files", "点了浏览电脑文件（连着=${session.canOfferFiles()}）")
        onBrowse()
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
    ListItem(
        headlineContent = { Text(stringResource(R.string.swap_ctrl_command)) },
        supportingContent = { Text(stringResource(R.string.swap_ctrl_command_desc)) },
        trailingContent = { Switch(checked = on, onCheckedChange = null) },
        colors = ListItemDefaults.colors(containerColor = Color.Transparent),
        modifier = Modifier
            .fillMaxWidth()
            .toggleable(on, role = Role.Switch, onValueChange = session::setSwapCtrlCommand)
            .padding(horizontal = 8.dp),
    )
    HorizontalDivider(Modifier.padding(vertical = 8.dp, horizontal = 16.dp))
}

/**
 * 快捷键（控制电脑时）：菜单 → 键盘与输入里是一列，键盘的快捷键面板（[panel]）里是一格格的按钮，点了就发。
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
    ToggleRow(
        title = stringResource(R.string.auto_rotate),
        desc = stringResource(R.string.auto_rotate_desc),
        checked = settings.autoRotate,
    ) { v -> onUpdate { it.copy(autoRotate = v) } }
}

@Composable
private fun DisplayPage(session: RemoteSession, os: OsKind, onClose: () -> Unit) {
    val displays by session.displays.collectAsState()
    val extension by session.extensionState.collectAsState()
    if (displays.size > 1 || extension != null) {
        extension?.let { state ->
            val hint = when (state) {
                ExtensionState.UNAVAILABLE -> if (os == OsKind.MAC) R.string.extension_unavailable_mac else R.string.privacy_unavailable
                ExtensionState.OFF -> R.string.extension_off
                ExtensionState.STARTING -> R.string.extension_starting
                ExtensionState.ON -> R.string.extension_on
                ExtensionState.PRIVACY -> R.string.extension_privacy
                ExtensionState.FAILED -> R.string.extension_failed
            }
            ToggleRow(
                title = stringResource(R.string.extension_toggle),
                desc = stringResource(hint),
                checked = state.active,
                enabled = state.usable,
                onChange = session::setExtension,
            )
        }
        if (displays.size > 1 && extension?.active != true) Displays(session, onDone = onClose)
    }

}

/** 鼠标与触控（锁定鼠标、本地光标、外接鼠标滚轮、屏幕双指滑动） */
@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun MouseTouchCategoryPage(
    session: RemoteSession,
    os: OsKind,
    settings: Settings,
    onUpdate: ((Settings) -> Settings) -> Unit,
) {
    val mouseLock by session.mouseLock.collectAsState()
    val lockable = os != OsKind.ANDROID && os != OsKind.IOS

    if (lockable) {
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

/** 键盘与输入（双击浮标开关键盘、Mac 互换 Ctrl/⌘、快捷键/系统操作） */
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
    MenuSection(stringResource(R.string.gamepads))
    ListItem(
        headlineContent = { Text(stringResource(R.string.gamepad_toggle)) },
        supportingContent = {
            Text(
                Messages.gamepadHint(ctx, s, os, detail),
                color = if (s == GamepadSupport.READY) Color.Unspecified else MaterialTheme.colorScheme.error,
            )
        },
        trailingContent = { Switch(checked = enabled, onCheckedChange = null) },
        colors = ListItemDefaults.colors(containerColor = Color.Transparent),
        modifier = Modifier
            .fillMaxWidth()
            .toggleable(enabled, role = Role.Switch, onValueChange = session::setGamepadEnabled)
            .padding(horizontal = 8.dp),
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
private fun ToggleRow(title: String, desc: String, checked: Boolean, enabled: Boolean = true, onChange: (Boolean) -> Unit) {
    ListItem(
        headlineContent = { Text(title) },
        supportingContent = { Text(desc) },
        trailingContent = { Switch(checked = checked, onCheckedChange = null, enabled = enabled) },
        colors = ListItemDefaults.colors(containerColor = Color.Transparent),
        modifier = Modifier
            .fillMaxWidth()
            .alpha(if (enabled) 1f else 0.45f)
            .toggleable(checked, enabled = enabled, role = Role.Switch, onValueChange = onChange)
            .padding(horizontal = 8.dp),
    )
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
        PrivacyState.FAILED -> stringResource(R.string.privacy_failed, detail ?: "—")
        PrivacyState.OFF -> stringResource(if (mac) R.string.privacy_off_mac else R.string.privacy_off)
    }
    ListItem(
        headlineContent = { Text(stringResource(R.string.privacy_toggle)) },
        supportingContent = {
            Text(hint, color = if (s == PrivacyState.FAILED) MaterialTheme.colorScheme.error else Color.Unspecified)
        },
        trailingContent = { Switch(checked = s.active, onCheckedChange = null, enabled = s.usable) },
        colors = ListItemDefaults.colors(containerColor = Color.Transparent),
        modifier = Modifier
            .fillMaxWidth()
            .toggleable(s.active, enabled = s.usable, role = Role.Switch, onValueChange = session::setPrivacy)
            .padding(horizontal = 8.dp),
    )
    if (s.usable) {
        HorizontalDivider(Modifier.padding(vertical = 8.dp, horizontal = 16.dp))
        Text(
            stringResource(R.string.privacy_note),
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.padding(horizontal = 24.dp, vertical = 4.dp),
        )
    }
}

@Composable
private fun MenuRow(title: String, desc: String, onClick: () -> Unit) {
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
        R.string.g_long_press to R.string.g_right_click,
        R.string.g_tap_then_drag to R.string.g_drag,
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
        Row(Modifier.padding(horizontal = 24.dp, vertical = 8.dp)) {
            Text(stringResource(g), style = MaterialTheme.typography.bodyMedium, fontWeight = FontWeight.SemiBold, modifier = Modifier.width(130.dp))
            Text(stringResource(a), style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
    }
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
            Column(Modifier.padding(vertical = 20.dp)) {
                Text(
                    stringResource(
                        when (mode) {
                            Gestures.Mode.TRACKPAD -> R.string.tips_trackpad
                            Gestures.Mode.TOUCH -> R.string.tips_touch
                            Gestures.Mode.PASSTHROUGH, Gestures.Mode.MULTITOUCH -> R.string.tips_passthrough
                        },
                    ),
                    style = MaterialTheme.typography.titleMedium,
                    modifier = Modifier.padding(horizontal = 24.dp),
                )
                Spacer(Modifier.height(8.dp))
                GestureHelp(mode)
                Text(
                    stringResource(R.string.tips_menu),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(horizontal = 24.dp, vertical = 8.dp),
                )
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
