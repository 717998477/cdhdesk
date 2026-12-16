package app.airhand.android.ui.terminal

import android.annotation.SuppressLint
import android.graphics.Color as AndroidColor
import android.os.Bundle
import android.os.SystemClock
import android.view.HapticFeedbackConstants
import android.view.KeyEvent
import android.widget.Toast
import androidx.activity.SystemBarStyle
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.displayCutout
import androidx.compose.foundation.layout.ime
import androidx.compose.foundation.layout.isImeVisible
import androidx.compose.foundation.layout.navigationBars
import androidx.compose.foundation.layout.systemBars
import androidx.compose.foundation.layout.union
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.ArrowBack
import androidx.compose.material.icons.automirrored.outlined.HelpOutline
import androidx.compose.material.icons.outlined.Add
import androidx.compose.material.icons.outlined.ContentCopy
import androidx.compose.material.icons.outlined.ContentPaste
import androidx.compose.material.icons.outlined.Edit
import androidx.compose.material.icons.outlined.Keyboard
import androidx.compose.material.icons.outlined.KeyboardDoubleArrowDown
import androidx.compose.material.icons.outlined.KeyboardHide
import androidx.compose.material.icons.outlined.LinkOff
import androidx.compose.material.icons.outlined.CloudOff
import androidx.compose.material.icons.outlined.MoreVert
import androidx.compose.material.icons.outlined.PowerSettingsNew
import androidx.compose.material.icons.outlined.Refresh
import androidx.compose.material.icons.outlined.Remove
import androidx.compose.material.icons.outlined.Terminal
import androidx.compose.material.icons.outlined.WarningAmber
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.MutableState
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.onSizeChanged
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import app.airhand.android.AirhandApp
import app.airhand.android.R
import app.airhand.android.controller.RemoteSession
import app.airhand.android.controller.TerminalCommands
import app.airhand.android.controller.TerminalSession
import app.airhand.android.core.Code
import app.airhand.android.data.Settings
import app.airhand.android.ui.AirhandActivity
import app.airhand.android.ui.ConfirmDialog
import app.airhand.android.ui.EditTextDialog
import app.airhand.android.ui.Messages
import app.airhand.android.ui.theme.AirhandTheme
import app.airhand.android.ui.theme.Brand
import app.airhand.android.ui.theme.Mono

/**
 * 远程终端（全屏）：上面是标题栏和标签，中间是终端（[TerminalCanvas]），
 * 下面是快捷键栏或本机编辑器。弹出输入法时只移动视口，不反复改变对方的终端大小。
 *
 * 会话本身在 [TerminalSession] 里（属于整个应用），这个界面只是显示它：返回键回到首页、终端保持打开
 * （首页上点一下回来），菜单里"结束终端"才结束它（里面的程序随之结束）。
 */
class TerminalActivity : AirhandActivity() {
    private val app get() = AirhandApp.instance
    private var tab: TerminalSession.Tab? = null
    private var keys: TerminalKeys? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val s = app.terminal.value
        if (s == null) {
            finish()
            return
        }
        enableEdgeToEdge(
            statusBarStyle = SystemBarStyle.dark(AndroidColor.TRANSPARENT),
            navigationBarStyle = SystemBarStyle.dark(AndroidColor.TRANSPARENT),
        )
        setContent {
            AirhandTheme(dark = true) {
                Surface(color = BG, contentColor = MaterialTheme.colorScheme.onSurface) {
                    val current by s.active.collectAsState()
                    val strip = rememberLazyListState()
                    val keyboard = remember { mutableStateOf(app.settings.value.terminalAutoKeyboard) }
                    key(current) {
                        val k = remember { TerminalKeys(current) }
                        val input = remember { TerminalInputView(this@TerminalActivity, k) }
                        DisposableEffect(current) {
                            tab = current
                            keys = k
                            input.post { if (!k.editing) input.requestFocus() }
                            onDispose {
                                tab = null
                                keys = null
                                input.yieldKeyboard()
                            }
                        }
                        TerminalScreen(current, k, input, strip, keyboard, onLeave = ::finish)
                    }
                }
            }
        }
    }

    /**
     * 外接键盘（和别的应用模拟的按键）：连着的时候发给终端（特殊键按名字，别的按打出来的字），不管焦点在哪：
     * 回车、方向键不会去按界面上的按钮。返回、音量键这些留给本机。
     * 输入法要的键（打拼音）在这之前已经给了它，软键盘发来的按键走输入连接（[TerminalInputView]）。
     *
     * RestrictedApi：androidx 的 ComponentActivity 把它重写的这个方法标成了库内部的，其实是 Activity 的公开方法
     */
    @SuppressLint("RestrictedApi")
    override fun dispatchKeyEvent(event: KeyEvent): Boolean {
        val s = tab
        val k = keys
        if (s != null && event.isCtrlPressed && event.keyCode == KeyEvent.KEYCODE_TAB) {
            if (event.action == KeyEvent.ACTION_DOWN && event.repeatCount == 0) {
                val tabs = s.session.tabs.value
                s.session.select(tabs[(tabs.indexOf(s) + if (event.isShiftPressed) -1 else 1).mod(tabs.size)])
            }
            return true
        }
        if (s != null && k != null && s.acceptsInput && !k.editing &&
            event.keyCode !in TerminalInputView.LOCAL_KEYS && k.hardKey(event)
        ) {
            return true
        }
        return super.dispatchKeyEvent(event)
    }
}

private val BG = Color(0xFF0B0D14)
private val topHeight = 48.dp
private val stripHeight = 42.dp

@OptIn(ExperimentalLayoutApi::class, ExperimentalMaterial3Api::class)
@Composable
private fun TerminalScreen(
    s: TerminalSession.Tab,
    keys: TerminalKeys,
    input: TerminalInputView,
    strip: LazyListState,
    keyboardState: MutableState<Boolean>,
    onLeave: () -> Unit,
) {
    val app = AirhandApp.instance
    val session = s.session
    val ctx = LocalContext.current
    val view = LocalView.current
    val phase by session.phase.collectAsState()
    val termState by s.termState.collectAsState()
    val name by session.hostName.collectAsState()
    val rtt by session.rttMs.collectAsState()
    val font by session.fontSize.collectAsState()
    val label by s.label.collectAsState()
    val settings by app.settings.flow.collectAsState()
    val scrolledBack by s.scrolledBack.collectAsState()
    val who = name.ifBlank { Code.format(session.code) }
    val live = phase == RemoteSession.Phase.Live
    val ready = live && termState == TerminalSession.TermState.OPEN

    var menu by remember { mutableStateOf(false) }
    var copying by remember { mutableStateOf<String?>(null) }
    var confirmClose by remember { mutableStateOf(false) }
    var help by remember { mutableStateOf(false) }
    var keyboard by keyboardState
    var rename by remember { mutableStateOf<TerminalSession.Tab?>(null) }
    var expanded by remember { mutableStateOf(false) }
    var review by remember { mutableStateOf<Pair<String, Boolean>?>(null) }
    val editing = keys.editing
    val ime = LocalSoftwareKeyboardController.current
    var draft by remember(s) { mutableStateOf(TextFieldValue(s.commands.draft, TextRange(s.commands.draft.length))) }
    fun updateDraft(value: TextFieldValue) {
        draft = value
        s.commands.draft = value.text
    }

    LaunchedEffect(phase) { if (phase is RemoteSession.Phase.Closed) onLeave() }

    // 键盘：点一下终端、快捷键栏上的按钮打开；用系统的返回收起时同步状态
    val imeVisible = WindowInsets.isImeVisible
    var imeWasVisible by remember { mutableStateOf(false) }
    LaunchedEffect(keyboard, live, termState, editing) {
        when {
            !ready && live && termState == TerminalSession.TermState.OPENING && keyboard -> input.showKeyboard()
            !ready -> input.hideKeyboard()
            editing -> input.yieldKeyboard()
            keyboard -> input.showKeyboard()
            else -> input.hideKeyboard()
        }
    }
    LaunchedEffect(ready) {
        if (!ready) {
            expanded = false
            review = null
            // 断线重连后继续编辑草稿，不能悄悄把后续输入切成发给远端的按键。
            keys.resetInput()
        }
    }
    LaunchedEffect(imeVisible) {
        if (imeWasVisible && !imeVisible) keyboard = false
        imeWasVisible = imeVisible
    }

    fun openCopy() = s.copyText { copying = it }
    fun send(text: String, enter: Boolean, confirmed: Boolean = false) {
        if (!s.acceptsInput) return
        if (text.length > TerminalSession.MAX_PASTE) {
            Toast.makeText(ctx, R.string.terminal_too_long, Toast.LENGTH_SHORT).show()
            return
        }
        if (!confirmed && TerminalCommands.needsReview(text)) {
            review = text to enter
            return
        }
        if (s.paste(text, enter)) {
            if (keys.editing) {
                if (enter) s.commands.submitted(text)
                updateDraft(TextFieldValue())
                keyboard = true
            }
            keys.edit(false)
            s.scrollToBottom()
        }
    }
    fun paste(value: String? = null) {
        val text = value ?: app.clipboard.read()
        when {
            text.isNullOrEmpty() -> Toast.makeText(ctx, R.string.problem_no_clipboard_text, Toast.LENGTH_SHORT).show()
            !keys.editing -> send(text, false)
            else -> {
                val selection = draft.selection
                val edited = draft.text.replaceRange(selection.min, selection.max, text)
                if (edited.length > TerminalSession.MAX_PASTE) {
                    Toast.makeText(ctx, R.string.terminal_too_long, Toast.LENGTH_SHORT).show()
                } else {
                    updateDraft(TextFieldValue(edited, TextRange(selection.min + text.length)))
                }
            }
        }
    }
    DisposableEffect(keys) {
        keys.onCopy = ::openCopy
        keys.onPaste = ::paste
        onDispose {
            keys.onCopy = null
            keys.onPaste = null
        }
    }

    // 画布手势：点一下弹出键盘，长按复制文字，响铃时震一下（最多一秒一次）
    LaunchedEffect(s) {
        var lastBell = 0L
        s.gestures.collect { g ->
            when (g) {
                TerminalSession.Gesture.TAP -> {
                    if (s.acceptsInput && !keys.editing) {
                        expanded = false
                        keyboard = true
                    }
                }
                TerminalSession.Gesture.LONG_PRESS -> {
                    if (app.settings.value.terminalHaptics) view.performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
                    openCopy()
                }
                TerminalSession.Gesture.BELL -> {
                    val now = SystemClock.uptimeMillis()
                    if (app.settings.value.terminalHaptics && now - lastBell > 1000) {
                        lastBell = now
                        view.performHapticFeedback(HapticFeedbackConstants.CONTEXT_CLICK)
                    }
                }
            }
        }
    }

    // 返回键：回到首页，终端保持打开（软键盘开着时是系统先收起键盘）
    BackHandler {
        when {
            ready && editing -> keys.edit(false)
            expanded -> expanded = false
            else -> onLeave()
        }
    }

    // 软键盘只平移画布，不触发远端重排。
    val density = LocalDensity.current
    val lift = (WindowInsets.ime.getBottom(density) - WindowInsets.navigationBars.getBottom(density)).coerceAtLeast(0)
    val liftDp = with(density) { lift.toDp() }
    val config = LocalConfiguration.current
    val wide = config.screenWidthDp >= 620
    // 横屏时 Gboard 有时只留下 120dp。隐藏标题栏，把相同高度留在底部，PTY 行数不变。
    val compact = ready && config.screenHeightDp.dp - liftDp < 260.dp && liftDp > topHeight
    val reclaimed = if (compact) topHeight + stripHeight else 0.dp
    val baseHeight = keyHeight * if (wide) 1 else 2
    var barHeight by remember(wide) { mutableIntStateOf(0) }
    val inset = liftDp + (with(density) { barHeight.toDp() } - baseHeight).coerceAtLeast(0.dp)
    val covered = if (ready) with(density) { (inset - reclaimed).roundToPx().coerceAtLeast(0) } else 0
    LaunchedEffect(compact) { if (compact) expanded = false }

    Column(
        Modifier
            .fillMaxSize()
            .background(BG)
            .windowInsetsPadding(WindowInsets.systemBars.union(WindowInsets.displayCutout)),
    ) {
        if (!compact) TopBar(
            s = session,
            who = who,
            live = live,
            ready = ready,
            keyboard = if (editing) imeVisible else keyboard,
            onKeyboard = {
                expanded = false
                if (!editing) keyboard = !keyboard else if (imeVisible) ime?.hide() else ime?.show()
            },
            rtt = rtt,
            menu = menu,
            onMenu = { menu = it },
            onBack = onLeave,
            onDisconnect = { app.endTerminal(session) },
            onCopy = {
                menu = false
                openCopy()
            },
            onPaste = {
                menu = false
                paste()
            },
            onHelp = {
                menu = false
                help = true
            },
            onRename = {
                menu = false
                rename = s
            },
            onClose = {
                menu = false
                confirmClose = true
            },
        )
        if (!compact) TabStrip(session, s, strip, live) { rename = it }
        Box(
            Modifier
                .weight(1f)
                .fillMaxWidth(),
        ) {
            AndroidView(
                factory = { c -> TerminalCanvas(c, s) },
                modifier = Modifier.fillMaxSize().padding(bottom = baseHeight + reclaimed),
                update = { it.configure(font, covered) },
            )
            AndroidView(factory = { input }, modifier = Modifier.size(1.dp).align(Alignment.BottomStart))

            if (live && termState == TerminalSession.TermState.OPENING) {
                Surface(
                    shape = RoundedCornerShape(16.dp),
                    color = Color.Black.copy(alpha = 0.75f),
                    modifier = Modifier
                        .align(Alignment.TopCenter)
                        .padding(top = 12.dp),
                ) {
                    Row(Modifier.padding(horizontal = 14.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                        CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp, color = Color.White)
                        Spacer(Modifier.width(10.dp))
                        Text(stringResource(R.string.terminal_opening), color = Color.White, style = MaterialTheme.typography.bodyMedium)
                    }
                }
            }

            if (live && (termState == TerminalSession.TermState.EXITED || termState == TerminalSession.TermState.FAILED)) {
                TermDone(s, termState, onClose = { session.closeTab(s) })
            }

            ConnectionStatus(session, phase, who, onClose = { session.closeTab(s) })

            if (ready && scrolledBack) {
                Surface(
                    shape = CircleShape,
                    color = MaterialTheme.colorScheme.primaryContainer,
                    modifier = Modifier
                        .align(Alignment.BottomEnd)
                        .padding(end = 12.dp, bottom = baseHeight + inset + 10.dp),
                ) {
                    IconButton(onClick = s::scrollToBottom) {
                        Icon(Icons.Outlined.KeyboardDoubleArrowDown, stringResource(R.string.terminal_bottom))
                    }
                }
            }
            if (ready) {
                Column(
                    Modifier.align(Alignment.BottomCenter).padding(bottom = liftDp).onSizeChanged { barHeight = it.height },
                    horizontalAlignment = Alignment.CenterHorizontally,
                ) {
                    if (keys.composing.isNotEmpty()) {
                        Surface(shape = RoundedCornerShape(10.dp), color = Color.Black.copy(alpha = 0.85f)) {
                            Text(keys.composing, color = Color.White, modifier = Modifier.padding(horizontal = 14.dp, vertical = 8.dp), fontSize = 18.sp)
                        }
                    }
                    if (editing) {
                        TerminalEditor(s.commands, draft, ::updateDraft, compact = wide, onClose = {
                            keyboard = imeVisible
                            keys.edit(false)
                        }, onSend = { text, enter -> send(text, enter) })
                    } else {
                        TerminalKeyboard(
                            keys = keys,
                            wide = wide,
                            expanded = expanded,
                            haptics = settings.terminalHaptics,
                            onExpand = {
                                if (compact) keyboard = false
                                expanded = !expanded
                            },
                            onHide = if (compact) ({ keyboard = false }) else null,
                            onEdit = {
                                expanded = false
                                keys.edit(true)
                            },
                        )
                    }
                }
            }
        }
    }

    review?.let { (text, enter) ->
        PasteReview(text, enter, onCancel = { review = null }) {
            review = null
            send(text, enter, confirmed = true)
        }
    }
    copying?.let { text ->
        CopySheet(text, onCopy = { t ->
            app.clipboard.write(t)
            Toast.makeText(ctx, R.string.copied, Toast.LENGTH_SHORT).show()
            copying = null
        }, onDismiss = { copying = null })
    }
    if (help) {
        AlertDialog(
            onDismissRequest = { help = false },
            title = { Text(stringResource(R.string.terminal)) },
            text = { Text(stringResource(R.string.terminal_help)) },
            confirmButton = { TextButton(onClick = { help = false }) { Text(stringResource(R.string.close)) } },
        )
    }
    rename?.let { tab ->
        EditTextDialog(
            title = stringResource(R.string.terminal_rename),
            initial = tab.label.value,
            onDismiss = { rename = null },
            onSave = {
                val name = it.trim()
                tab.label.value = name.take(TerminalSession.cut(name, 24)).ifBlank { "#${tab.number}" }
                rename = null
            },
        )
    }
    if (confirmClose) {
        ConfirmDialog(
            title = stringResource(R.string.terminal_close_title),
            text = stringResource(R.string.terminal_close_text, "$who · $label"),
            confirm = stringResource(R.string.terminal_close),
            destructive = true,
            onDismiss = { confirmClose = false },
            onConfirm = {
                confirmClose = false
                session.closeTab(s)
            },
        )
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun TabStrip(
    session: TerminalSession, active: TerminalSession.Tab, strip: LazyListState, live: Boolean,
    rename: (TerminalSession.Tab) -> Unit,
) {
    val tabs by session.tabs.collectAsState()
    LaunchedEffect(active, tabs) {
        val index = tabs.indexOf(active)
        val info = strip.layoutInfo
        val item = info.visibleItemsInfo.find { it.index == index }
        if (index >= 0 && (item == null || item.offset < 0 || item.offset + item.size > info.viewportEndOffset)) {
            strip.scrollToItem(index)
        }
    }
    Row(Modifier.fillMaxWidth().height(stripHeight).background(terminalBar), verticalAlignment = Alignment.CenterVertically) {
        LazyRow(Modifier.weight(1f).padding(start = 8.dp), state = strip) {
            items(tabs, key = { it.number }) { t ->
                val selected = active === t
                val name by t.label.collectAsState()
                val state by t.termState.collectAsState()
                val unread by t.unread.collectAsState()
                val dot = when (state) {
                    TerminalSession.TermState.FAILED -> Brand.bad
                    TerminalSession.TermState.EXITED -> Color.Gray
                    TerminalSession.TermState.OPENING -> Brand.warn
                    TerminalSession.TermState.OPEN -> if (unread) Brand.good else null
                }
                Row(
                    Modifier.padding(end = 5.dp).height(38.dp).clip(RoundedCornerShape(10.dp))
                        .background(if (selected) Color(0xff394670) else Color.White.copy(alpha = 0.06f))
                        .semantics { this.selected = selected }
                        .combinedClickable(onClick = { session.select(t) }, onLongClick = { rename(t) })
                        .padding(horizontal = 13.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    if (dot != null) {
                        Box(Modifier.size(7.dp).clip(CircleShape).background(dot))
                        Spacer(Modifier.width(6.dp))
                    }
                    Text(name, Modifier.widthIn(min = 28.dp, max = 144.dp), textAlign = TextAlign.Center, maxLines = 1,
                        overflow = TextOverflow.Ellipsis, color = if (selected) Color.White else Color(0xffbfc6da),
                        style = MaterialTheme.typography.labelLarge)
                }
            }
        }
        IconButton(onClick = session::addTab, enabled = live && tabs.size < TerminalSession.MAX_TABS) {
            Icon(Icons.Outlined.Add, stringResource(R.string.terminal_new_tab))
        }
    }
}

@Composable
private fun TopBar(
    s: TerminalSession,
    who: String,
    live: Boolean,
    ready: Boolean,
    keyboard: Boolean,
    onKeyboard: () -> Unit,
    rtt: Float?,
    menu: Boolean,
    onMenu: (Boolean) -> Unit,
    onBack: () -> Unit,
    onDisconnect: () -> Unit,
    onCopy: () -> Unit,
    onPaste: () -> Unit,
    onHelp: () -> Unit,
    onRename: () -> Unit,
    onClose: () -> Unit,
) {
    val font by s.fontSize.collectAsState()
    val phase by s.phase.collectAsState()
    val dot = when (phase) {
        RemoteSession.Phase.Live -> Brand.good
        is RemoteSession.Phase.Reconnecting, is RemoteSession.Phase.WaitingHost, RemoteSession.Phase.Connecting -> Brand.warn
        else -> Brand.bad
    }
    Row(
        Modifier
            .fillMaxWidth()
            .background(terminalBar)
            .height(topHeight)
            .padding(end = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        IconButton(onClick = onBack) {
            Icon(Icons.AutoMirrored.Outlined.ArrowBack, stringResource(R.string.terminal_minimize), tint = Color.White)
        }
        Box(
            Modifier
                .size(8.dp)
                .clip(CircleShape)
                .background(dot),
        )
        Spacer(Modifier.width(8.dp))
        Column(Modifier.weight(1f)) {
            Text(
                who, color = Color.White, style = MaterialTheme.typography.titleSmall,
                maxLines = 1, overflow = TextOverflow.Ellipsis,
            )
            if (live && rtt != null) Text("${rtt.toInt()} ms", color = when {
                rtt < 60 -> Brand.good
                rtt < 150 -> Brand.warn
                else -> Brand.bad
            }, style = MaterialTheme.typography.labelSmall)
        }
        IconButton(onClick = onCopy) {
            Icon(Icons.Outlined.ContentCopy, stringResource(R.string.terminal_copy))
        }
        IconButton(onClick = onPaste, enabled = ready) {
            Icon(Icons.Outlined.ContentPaste, stringResource(R.string.terminal_paste))
        }
        IconButton(onClick = onKeyboard, enabled = ready) {
            Icon(
                if (keyboard) Icons.Outlined.KeyboardHide else Icons.Outlined.Keyboard,
                stringResource(if (keyboard) R.string.hide_keyboard else R.string.menu_keyboard),
            )
        }
        Box {
            IconButton(onClick = { onMenu(true) }) {
                Icon(Icons.Outlined.MoreVert, stringResource(R.string.more), tint = Color.White)
            }
            DropdownMenu(expanded = menu, onDismissRequest = { onMenu(false) }) {
                // 字号：− 13 +
                Row(Modifier.padding(horizontal = 4.dp), verticalAlignment = Alignment.CenterVertically) {
                    IconButton(onClick = { s.setFont(font - 1) }, enabled = font > Settings.TERMINAL_FONT_MIN) {
                        Icon(Icons.Outlined.Remove, stringResource(R.string.terminal_font_smaller))
                    }
                    Text(
                        stringResource(R.string.terminal_font_size, font),
                        style = MaterialTheme.typography.bodyMedium,
                        textAlign = TextAlign.Center,
                        modifier = Modifier.widthIn(min = 72.dp),
                    )
                    IconButton(onClick = { s.setFont(font + 1) }, enabled = font < Settings.TERMINAL_FONT_MAX) {
                        Icon(Icons.Outlined.Add, stringResource(R.string.terminal_font_larger))
                    }
                }
                DropdownMenuItem(
                    text = { Text(stringResource(R.string.terminal_rename)) },
                    leadingIcon = { Icon(Icons.Outlined.Edit, null) },
                    onClick = onRename,
                )
                DropdownMenuItem(
                    text = { Text(stringResource(R.string.menu_help)) },
                    leadingIcon = { Icon(Icons.AutoMirrored.Outlined.HelpOutline, null) },
                    onClick = onHelp,
                )
                HorizontalDivider()
                DropdownMenuItem(
                    text = { Text(stringResource(R.string.terminal_disconnect)) },
                    onClick = onDisconnect,
                )
                DropdownMenuItem(
                    text = { Text(stringResource(R.string.terminal_close), color = MaterialTheme.colorScheme.error) },
                    enabled = live && ready,
                    leadingIcon = { Icon(Icons.Outlined.PowerSettingsNew, null, tint = MaterialTheme.colorScheme.error) },
                    onClick = onClose,
                )
            }
        }
    }
}
/** 终端里的程序退出了 / 开不了终端：重新打开一个，或者关掉 */
@Composable
private fun TermDone(s: TerminalSession.Tab, state: TerminalSession.TermState, onClose: () -> Unit) {
    val ctx = LocalContext.current
    val code by s.exitCode.collectAsState()
    val err by s.termError.collectAsState()
    Box(
        Modifier
            .fillMaxSize()
            .background(Color.Black.copy(alpha = 0.6f))
            // 盖住的时候点不到终端
            .pointerInput(Unit) { detectTapGestures { } },
        contentAlignment = Alignment.Center,
    ) {
        Surface(shape = RoundedCornerShape(20.dp), color = MaterialTheme.colorScheme.surfaceContainerHigh, modifier = Modifier.padding(24.dp)) {
            Column(Modifier.padding(24.dp).widthIn(max = 380.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                val failed = state == TerminalSession.TermState.FAILED
                Icon(
                    if (failed) Icons.Outlined.WarningAmber else Icons.Outlined.Terminal,
                    null,
                    tint = if (failed) Brand.warn else Color.White,
                    modifier = Modifier.size(36.dp),
                )
                Spacer(Modifier.height(12.dp))
                Text(
                    when {
                        failed -> stringResource(R.string.terminal_failed)
                        code != null -> stringResource(R.string.terminal_exited_code, code!!)
                        else -> stringResource(R.string.terminal_exited)
                    },
                    style = MaterialTheme.typography.titleMedium,
                    textAlign = TextAlign.Center,
                )
                val e = err
                if (failed && e != null) {
                    Spacer(Modifier.height(6.dp))
                    Text(
                        Messages.termError(ctx, e.error, e.detail),
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        textAlign = TextAlign.Center,
                    )
                }
                Spacer(Modifier.height(20.dp))
                Button(onClick = { s.restart() }) {
                    Icon(Icons.Outlined.Refresh, null, Modifier.size(18.dp))
                    Spacer(Modifier.width(8.dp))
                    Text(stringResource(R.string.terminal_restart))
                }
                TextButton(onClick = onClose) { Text(stringResource(R.string.close)) }
            }
        }
    }
}

/** 会话不在正常连着时盖在终端上的说明：正在连接、断线重连、等对方上线、已结束（和远程画面的 SessionStatus 一样） */
@Composable
private fun ConnectionStatus(s: TerminalSession, phase: RemoteSession.Phase, who: String, onClose: () -> Unit) {
    val ctx = LocalContext.current

    data class St(val busy: Boolean, val title: String, val detail: String?, val ended: Boolean)

    val st: St? = when (phase) {
        RemoteSession.Phase.Connecting -> St(true, ctx.getString(R.string.session_connecting, who), null, false)
        RemoteSession.Phase.Live, RemoteSession.Phase.Closed -> null
        is RemoteSession.Phase.Reconnecting -> St(true, ctx.getString(R.string.session_reconnecting), Messages.problem(ctx, phase.reason), false)
        is RemoteSession.Phase.WaitingHost -> St(false, ctx.getString(R.string.session_waiting_host, who), ctx.getString(R.string.session_waiting_host_detail), false)
        is RemoteSession.Phase.Ended -> St(false, ctx.getString(R.string.session_ended), Messages.problem(ctx, phase.reason), true)
        is RemoteSession.Phase.Failed -> St(false, ctx.getString(R.string.session_ended), Messages.problem(ctx, phase.reason), true)
    }
    AnimatedVisibility(st != null, enter = fadeIn(), exit = fadeOut()) {
        val v = st ?: return@AnimatedVisibility
        Box(
            Modifier
                .fillMaxSize()
                .background(Color.Black.copy(alpha = 0.72f))
                // 盖住的时候点不到终端
                .pointerInput(Unit) { detectTapGestures { } },
            contentAlignment = Alignment.Center,
        ) {
            Column(
                Modifier
                    .widthIn(max = 420.dp)
                    .padding(32.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                when {
                    v.busy -> CircularProgressIndicator(Modifier.size(40.dp), color = Color.White)
                    v.ended -> Icon(Icons.Outlined.LinkOff, null, tint = Color.White, modifier = Modifier.size(48.dp))
                    else -> Icon(Icons.Outlined.CloudOff, null, tint = Color.White, modifier = Modifier.size(48.dp))
                }
                Spacer(Modifier.height(20.dp))
                Text(v.title, color = Color.White, style = MaterialTheme.typography.titleMedium, textAlign = TextAlign.Center)
                v.detail?.let {
                    Spacer(Modifier.height(8.dp))
                    Text(it, color = Color.White.copy(alpha = 0.75f), style = MaterialTheme.typography.bodyMedium, textAlign = TextAlign.Center)
                }
                Spacer(Modifier.height(24.dp))
                if (v.ended) {
                    Button(onClick = onClose, shape = RoundedCornerShape(24.dp)) { Text(stringResource(R.string.back)) }
                } else {
                    if (phase is RemoteSession.Phase.WaitingHost) {
                        OutlinedButton(onClick = { s.retryNow() }) { Text(stringResource(R.string.retry)) }
                        Spacer(Modifier.height(8.dp))
                    }
                    OutlinedButton(onClick = onClose) { Text(stringResource(R.string.close), color = Color.White) }
                }
            }
        }
    }
}

/** 复制文字：终端里最近的输出，选中一段复制，或者全部复制 */
@OptIn(ExperimentalMaterial3Api::class, ExperimentalFoundationApi::class)
@Composable
private fun CopySheet(text: String, onCopy: (String) -> Unit, onDismiss: () -> Unit) {
    val sheet = rememberModalBottomSheetState(skipPartiallyExpanded = true)
    val maxHeight = (LocalConfiguration.current.screenHeightDp * 0.65f).dp
    var query by remember { mutableStateOf("") }
    val filtered = remember(text, query) {
        if (query.isEmpty()) text else text.lineSequence().filter { it.contains(query, ignoreCase = true) }.joinToString("\n")
    }
    ModalBottomSheet(onDismissRequest = onDismiss, sheetState = sheet, containerColor = MaterialTheme.colorScheme.surfaceContainer) {
        Column(
            Modifier
                .fillMaxWidth()
                .padding(start = 16.dp, end = 16.dp, bottom = 24.dp),
        ) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text(stringResource(R.string.terminal_copy), style = MaterialTheme.typography.titleMedium)
                    Text(
                        stringResource(R.string.terminal_copy_hint),
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
                if (filtered.isNotEmpty()) {
                    TextButton(onClick = { onCopy(filtered) }) { Text(stringResource(R.string.terminal_copy_all)) }
                }
            }
            Spacer(Modifier.height(12.dp))
            if (text.isEmpty()) {
                Text(stringResource(R.string.terminal_copy_empty), color = MaterialTheme.colorScheme.onSurfaceVariant)
            } else {
                OutlinedTextField(
                    value = query,
                    onValueChange = { query = it },
                    modifier = Modifier.fillMaxWidth().padding(bottom = 8.dp),
                    label = { Text(stringResource(R.string.terminal_search)) },
                    singleLine = true,
                )
                if (filtered.isEmpty()) {
                    Text(stringResource(R.string.terminal_no_match))
                    return@Column
                }
                // 查看原文从末尾开始；筛选后从第一条结果开始。
                val scroll = rememberScrollState()
                LaunchedEffect(query) {
                    scroll.scrollTo(if (query.isEmpty()) scroll.maxValue else 0)
                }
                Box(
                    Modifier
                        .fillMaxWidth()
                        .heightIn(max = maxHeight)
                        .clip(RoundedCornerShape(12.dp))
                        .background(BG)
                        .verticalScroll(scroll)
                        .padding(10.dp),
                ) {
                    SelectionContainer {
                        Text(filtered, color = Color(0xFFE3E6EF), fontFamily = Mono, fontSize = 12.sp, lineHeight = 16.sp)
                    }
                }
            }
        }
    }
}
