package app.airhand.android.ui.phone

import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.ArrowDropDown
import androidx.compose.material.icons.outlined.Check
import androidx.compose.material.icons.outlined.Computer
import androidx.compose.material.icons.outlined.ContentCopy
import androidx.compose.material.icons.outlined.ContentPaste
import androidx.compose.material.icons.outlined.DeleteOutline
import androidx.compose.material.icons.outlined.DesktopWindows
import androidx.compose.material.icons.outlined.DevicesOther
import androidx.compose.material.icons.outlined.Dns
import androidx.compose.material.icons.outlined.Edit
import androidx.compose.material.icons.outlined.Lock
import androidx.compose.material.icons.outlined.MoreVert
import androidx.compose.material.icons.outlined.PowerSettingsNew
import androidx.compose.material.icons.outlined.RestartAlt
import androidx.compose.material.icons.outlined.Terminal
import androidx.compose.material.icons.outlined.SwapHoriz
import androidx.compose.material.icons.outlined.Visibility
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.Checkbox
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.SnackbarResult
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.res.vectorResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.semantics.toggleableState
import androidx.compose.ui.state.ToggleableState
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import app.airhand.android.AirhandApp
import app.airhand.android.R
import app.airhand.android.controller.DeviceAction
import app.airhand.android.controller.RemoteSession
import app.airhand.android.controller.RemoteSession.Mode
import app.airhand.android.controller.TerminalSession
import app.airhand.android.core.Code
import app.airhand.android.core.ExtensionPosition
import app.airhand.android.core.ExtensionResolution
import app.airhand.android.core.OsKind
import app.airhand.android.core.Problem
import app.airhand.android.core.ServerState
import app.airhand.android.data.SavedDevice
import app.airhand.android.data.Settings
import app.airhand.android.data.relay
import app.airhand.android.data.selectRelay
import app.airhand.android.data.selectedRelay
import app.airhand.android.data.servers
import app.airhand.android.ui.CodeInput
import app.airhand.android.ui.ConfirmDialog
import app.airhand.android.ui.EditTextDialog
import app.airhand.android.ui.Logo
import app.airhand.android.ui.Messages
import app.airhand.android.ui.OsAvatar
import app.airhand.android.ui.SectionTitle
import app.airhand.android.ui.ServerPill
import app.airhand.android.ui.screenResolution
import app.airhand.android.ui.session.SessionActivity
import app.airhand.android.ui.terminal.TerminalActivity
import app.airhand.android.ui.theme.Brand
import kotlinx.coroutines.launch

private data class PairingPrompt(val code: String, val problem: Problem, val mode: Mode?, val extension: ExtensionResolution? = null)

private val DeviceAction.label get() = when (this) {
    DeviceAction.LOCK_SCREEN -> R.string.action_lock_screen
    DeviceAction.RESTART -> R.string.action_restart
    DeviceAction.SHUTDOWN -> R.string.action_shutdown
    DeviceAction.POWER_MENU -> R.string.action_power_menu
}

private val DeviceAction.destructive get() = this == DeviceAction.RESTART || this == DeviceAction.SHUTDOWN
private val OsKind.isComputer get() = this != OsKind.ANDROID && this != OsKind.IOS

/** null 表示终端。旧版切到终端后可能还保留了上一次的画面偏好。 */
internal val Settings.codeMode: Mode? get() = when {
    preferTerminal -> null
    preferViewOnly -> Mode.VIEW_ONLY
    preferExtension -> Mode.EXTENSION
    else -> Mode.CONTROL
}

internal fun Settings.withCodeMode(mode: Mode?) = copy(
    preferTerminal = mode == null,
    preferViewOnly = mode == Mode.VIEW_ONLY,
    preferExtension = mode == Mode.EXTENSION,
)

/** 点设备名始终打开桌面。iPhone / iPad 作为被控端时只提供观看。 */
internal val OsKind.deviceMode get() = if (this == OsKind.IOS) Mode.VIEW_ONLY else Mode.CONTROL

/**
 * "远程"页：输入控制码连接，或者点一下连接过的设备。
 *
 * 连接的过程留在这一页（按钮 / 设备上转圈），连上了才进入远程画面；连不上就在原地说明原因。
 * 连接过的设备不在线时，在设备上显示"等待上线"，对方一上线就自动连上。
 *
 * "终端"（连接方式、设备旁的图标或“更多”菜单）：不传画面，只在对方电脑上开一个终端（[TerminalActivity]），
 * 连接的过程和远程画面一样留在这一页。每台电脑的终端互不影响。
 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun ConnectTab(modifier: Modifier, snackbar: SnackbarHostState, onOpenSettings: () -> Unit) {
    val app = AirhandApp.instance
    val ctx = LocalContext.current
    val scope = rememberCoroutineScope()
    val focus = LocalFocusManager.current
    val settings by app.settings.flow.collectAsState()
    val client = app.controller
    val address = client.address
    val server by key(client) { client.server.collectAsState() }
    // 重试时不要反复插入、移除错误卡片，把手指下的设备换成相邻的一台。
    var serverProblem by remember(client) {
        mutableStateOf((server as? ServerState.Disconnected)?.reason)
    }
    LaunchedEffect(client, server) {
        when (val state = server) {
            is ServerState.Disconnected -> serverProblem = state.reason
            ServerState.Connected -> serverProblem = null
            ServerState.Connecting -> Unit
        }
    }
    val pendingActions by key(client) { client.pendingActions.collectAsState() }
    val presence by key(client) { client.devicePresence.collectAsState() }
    val devices = app.devices.flow.collectAsState().value.filter { it.server.equals(address, true) }
    val session by app.session.collectAsState()
    val phase = key(session) { session?.phase?.collectAsState()?.value }
    val terminals by app.terminals.collectAsState()
    val phases = terminals.associateWith { t -> key(t) { t.phase.collectAsState().value } }

    var code by rememberSaveable(address) { mutableStateOf("") }
    var error by remember(client) { mutableStateOf<Problem?>(null) }
    var errorCode by remember(client) { mutableStateOf<String?>(null) }
    var serverDetails by remember { mutableStateOf(false) }
    var renaming by remember { mutableStateOf<SavedDevice?>(null) }
    var confirming by remember { mutableStateOf<Pair<SavedDevice, DeviceAction>?>(null) }
    // 配对重试沿用原会话的连接方式（null 是终端），不用可能已改变的首页选项。
    var askUser by remember(client) { mutableStateOf<PairingPrompt?>(null) }
    var matchScreen by rememberSaveable { mutableStateOf(true) }
    var localLandscape by rememberSaveable { mutableStateOf<Boolean?>(null) }
    var position by rememberSaveable { mutableStateOf(ExtensionPosition.RIGHT) }
    var followCustom by rememberSaveable { mutableStateOf(false) }
    var width by rememberSaveable { mutableStateOf("") }
    var height by rememberSaveable { mutableStateOf("") }
    var sizeError by remember { mutableStateOf(false) }
    val screen = screenResolution()
    val presets = remember(screen) { screen.presets() }
    val custom = ExtensionResolution(width.toIntOrNull() ?: 0, height.toIntOrNull() ?: 0)
    val chosenSize = when {
        matchScreen -> screen.oriented(localLandscape ?: screen.landscape, follow = localLandscape == null)
        followCustom -> custom.oriented(screen.landscape, follow = true)
        else -> custom
    }
    fun setCustom(size: ExtensionResolution) {
        width = size.width.toString()
        height = size.height.toString()
        followCustom = size.follow
        sizeError = false
    }
    var deleting by remember { mutableStateOf<SavedDevice?>(null) }
    var closingTerminal by remember { mutableStateOf<TerminalSession?>(null) }
    val clipHasText = rememberClipHasText()

    // 第一次连接失败：在原地显示原因，会话作废
    LaunchedEffect(session, phase) {
        val s = session ?: return@LaunchedEffect
        if (s.server != address) {
            if (phase is RemoteSession.Phase.Failed) app.endSession(s)
            return@LaunchedEffect
        }
        if (phase is RemoteSession.Phase.Failed) {
            error = phase.reason
            errorCode = s.code
            if (phase.reason.needsPairing) {
                val cur = askUser
                // 提前弹出的配对框已经开着时不要换掉（否则用户刚输入的配对码会被清空）
                if (cur == null || cur.code != s.code) {
                    askUser = PairingPrompt(s.code, phase.reason, s.mode, s.extension)
                } else if (cur.problem != phase.reason) {
                    askUser = cur.copy(problem = phase.reason)
                }
            } else if (askUser?.code == s.code) {
                // 提前弹出的配对框对应的连接其实不是要配对（控制码不对、对方离线等），收起它
                askUser = null
            }
            app.endSession(s)
        }
        // 连上了：这台已经在“我的设备”里，输入框清空；提前弹出的配对框也收起
        if (phase is RemoteSession.Phase.Live) {
            if (askUser?.code == s.code) askUser = null
            if (Code.parse(code) == s.code) code = ""
        }
    }
    // 终端也一样
    for ((t, p) in phases) key(t) {
        LaunchedEffect(p) {
            if (t.server != address) {
                if (p is RemoteSession.Phase.Failed) app.endTerminal(t)
                return@LaunchedEffect
            }
            if (p is RemoteSession.Phase.Failed) {
                error = p.reason
                errorCode = t.code
                if (p.reason.needsPairing) {
                    val cur = askUser
                    if (cur == null || cur.code != t.code) askUser = PairingPrompt(t.code, p.reason, null)
                    else if (cur.problem != p.reason) askUser = cur.copy(problem = p.reason)
                } else if (askUser?.code == t.code) {
                    askUser = null
                }
                app.endTerminal(t)
            }
            if (p is RemoteSession.Phase.Live) {
                if (askUser?.code == t.code) askUser = null
                if (Code.parse(code) == t.code) code = ""
            }
        }
    }

    val selected = settings.codeMode

    fun connect(parsed: String, mode: Mode) {
        val resolution = if (mode == Mode.EXTENSION) {
            // 从其他模式的菜单打开扩展屏时，不能使用当前看不见的自定义输入。
            val size = if (selected != Mode.EXTENSION) screen.copy(follow = true) else chosenSize.copy(position = position)
            if (!size.valid) {
                sizeError = true
                if (code != parsed) scope.launch { snackbar.showSnackbar(ctx.getString(R.string.extension_invalid)) }
                return
            }
            size
        } else null
        // 已经在连这台了（连点两下、输入法重复提交）
        val cur = app.session.value
        if (cur != null && cur.server == address && cur.code == parsed && cur.mode == mode && cur.extension == resolution) {
            when (cur.phase.value) {
                RemoteSession.Phase.Live, is RemoteSession.Phase.Reconnecting -> {
                    ctx.startActivity(Intent(ctx, SessionActivity::class.java))
                    return
                }
                RemoteSession.Phase.Connecting, is RemoteSession.Phase.WaitingHost -> return
                else -> Unit
            }
        }
        error = null
        errorCode = null
        // 第一次连接（本机没记过对方公钥）：被控端一定会要求配对码。直接立刻弹出配对框，
        // 不再先发起一次注定被拒的连接等对方回话，手机上不用卡很久才弹。
        val known = devices.any { it.code == parsed && !it.hostKey.isNullOrBlank() }
        if (!known) {
            askUser = PairingPrompt(parsed, Problem("pairingRequired"), mode, resolution)
            focus.clearFocus()
            return
        }
        app.startSession(parsed, mode, extension = resolution)
        focus.clearFocus()
    }

    fun showTerminal(t: TerminalSession) {
        t.presented = true
        app.selectTerminal(t)
        ctx.startActivity(Intent(ctx, TerminalActivity::class.java))
    }

    /** 双栏互传：连上这台电脑，会话页直接把文件互传打开（见 AirhandApp.pendingFiles） */
    fun connectFiles(c: String) {
        val parsed = Code.parse(c) ?: return
        app.pendingFiles = true
        connect(parsed, Mode.CONTROL)
    }

    fun openTerminal(parsed: String) {
        val cur = app.terminals.value.find { it.server == address && it.code == parsed }
        val p = cur?.phase?.value
        if (cur != null && p != null && p !is RemoteSession.Phase.Failed &&
            p !is RemoteSession.Phase.Ended && p !is RemoteSession.Phase.Closed
        ) {
            if (p is RemoteSession.Phase.Live || cur.presented) showTerminal(cur)
            return
        }
        error = null
        errorCode = null
        val known = devices.any { it.code == parsed && !it.hostKey.isNullOrBlank() }
        if (!known) {
            askUser = PairingPrompt(parsed, Problem("pairingRequired"), null)
            focus.clearFocus()
            return
        }
        app.startTerminal(parsed)
        focus.clearFocus()
    }

    val current = session?.takeIf { it.server == address }
    val busyCode = current?.code.takeIf { phase is RemoteSession.Phase.Connecting }
    val waitingCode = current?.code.takeIf { phase is RemoteSession.Phase.WaitingHost }
    val localTerminals = terminals.filter { it.server == address }
    val connectingTerminals = localTerminals.filter { phases[it] is RemoteSession.Phase.Connecting }.associateBy { it.code }
    val formBusy = code == busyCode || code in connectingTerminals
    val serverError = serverProblem?.let { Messages.problem(ctx, it) }
    val visibleError = error?.takeUnless { it == serverProblem }?.let { Messages.problem(ctx, it) }
    val formError = visibleError?.takeIf { errorCode == code || devices.none { d -> d.code == errorCode } }
    // 仅首次连接显示“取消等待”。已经开过的终端离线时仍可通过卡片查看，关闭要确认。
    val waitingTerminals = localTerminals.filter { !it.presented && phases[it] is RemoteSession.Phase.WaitingHost }.associateBy { it.code }

    fun go(c: String, mode: Mode?) {
        if (app.controller !== client) return
        val parsed = Code.parse(c)
        if (parsed == null) {
            error = Problem("invalidCode")
            errorCode = c
            return
        }
        if (mode == null) openTerminal(parsed) else connect(parsed, mode)
    }

    /** 同账号列表里点的一台：带着配对码开始连接 */
    fun accountConnect(c: String, pairing: String?) {
        val parsed = Code.parse(c) ?: return
        error = null
        errorCode = null
        app.startSession(parsed, Mode.CONTROL, pairing = pairing)
    }

    fun submit(c: String) = go(c, app.settings.value.codeMode)

    fun cardName(name: String, server: String): String =
        if (settings.relays.isEmpty()) name else "$name · ${settings.relay(server)?.label ?: server}"

    fun cancel(c: String) {
        val terminal = connectingTerminals[c] ?: waitingTerminals[c]
        when {
            c == busyCode -> app.endSession(session)
            terminal != null -> app.endTerminal(terminal)
            c == waitingCode -> app.endSession(session)
        }
    }

    LazyColumn(modifier, contentPadding = PaddingValues(bottom = 24.dp)) {
        item {
            FlowRow(
                Modifier
                    .fillMaxWidth()
                    .padding(start = 20.dp, end = 16.dp, top = 16.dp, bottom = 8.dp),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Row(Modifier.padding(end = 12.dp), verticalAlignment = Alignment.CenterVertically) {
                    Logo(32.dp)
                    Spacer(Modifier.width(12.dp))
                    Text(stringResource(R.string.app_name), style = MaterialTheme.typography.titleLarge)
                }
                Box(Modifier.align(Alignment.CenterVertically)) {
                    ServerPill(server) { serverDetails = true }
                }
            }
        }

        // 账号：同账号的设备互相看得见（见 AccountCard.kt）
        // 同账号的设备：带着对方报上来的配对码直接连（不用再输配对码）
        item { AccountCard(onConnect = { code, pairing -> accountConnect(code, pairing) }) }

        val s = session
        if (s != null && (phase is RemoteSession.Phase.Live || phase is RemoteSession.Phase.Reconnecting)) {
            item {
                ActiveSessionCard(
                    name = cardName(s.hostName.collectAsState().value.ifBlank { Code.format(s.code) }, s.server),
                    os = s.hostOs.collectAsState().value,
                    status = stringResource(when {
                        s.access.collectAsState().value.viewOnly -> R.string.view_only
                        s.mode == Mode.EXTENSION -> R.string.extension_mode
                        else -> R.string.session_active
                    }),
                    onOpen = { ctx.startActivity(Intent(ctx, SessionActivity::class.java)) },
                    onDisconnect = { app.endSession(s) },
                )
            }
        }
        for ((t, p) in phases) {
            if (p !is RemoteSession.Phase.Live && p !is RemoteSession.Phase.Reconnecting &&
                p !is RemoteSession.Phase.Ended && !(p is RemoteSession.Phase.WaitingHost && t.presented)
            ) continue
            item(key = "terminal-${t.deviceId}") {
                val count = t.tabs.collectAsState().value.size
                ActiveSessionCard(
                    name = cardName(t.hostName.collectAsState().value.ifBlank { Code.format(t.code) }, t.server),
                    os = t.hostOs.collectAsState().value,
                    status = when (p) {
                        is RemoteSession.Phase.Ended -> stringResource(R.string.session_ended)
                        is RemoteSession.Phase.Reconnecting, is RemoteSession.Phase.WaitingHost -> stringResource(R.string.session_reconnecting)
                        else -> stringResource(R.string.terminal_active, count)
                    },
                    action = stringResource(R.string.disconnect),
                    onOpen = { showTerminal(t) },
                    onDisconnect = { closingTerminal = t },
                )
            }
        }
        item(key = "connect") {
            Card(
                Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 16.dp, vertical = 8.dp),
                shape = RoundedCornerShape(24.dp),
                colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainer),
            ) {
                Column(Modifier.padding(16.dp)) {
                    if (settings.relays.isNotEmpty()) ServerPicker(settings) { target ->
                        focus.clearFocus()
                        app.updateSettings { it.selectRelay(target) }
                    }
                    ConnectionModes(
                        selected = selected,
                        enabled = !formBusy,
                        onSelect = { mode ->
                            // 不在回调里比较捕获的 selected。更新时以 SettingsStore 的最新值去重。
                            app.updateSettings { it.withCodeMode(mode) }
                            sizeError = false
                            if (errorCode == code) {
                                error = null
                                errorCode = null
                            }
                        },
                    )
                    Text(
                        stringResource(when (selected) {
                            Mode.VIEW_ONLY -> R.string.view_only_hint
                            Mode.EXTENSION -> R.string.extension_off
                            null -> R.string.terminal_connect_hint
                            else -> R.string.control_hint
                        }),
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.padding(vertical = 10.dp),
                    )
                    if (selected == Mode.EXTENSION) {
                        val enabled = !formBusy
                        Text(stringResource(R.string.extension_resolution), style = MaterialTheme.typography.labelLarge)
                        Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                            ModeButton(matchScreen, enabled, { matchScreen = true; sizeError = false }, Modifier.weight(1f)) {
                                Text(stringResource(R.string.extension_local))
                            }
                            ModeButton(!matchScreen, enabled, {
                                if (width.isEmpty() && height.isEmpty()) {
                                    setCustom(if (chosenSize.valid) chosenSize.copy(follow = false) else presets.firstOrNull() ?: screen)
                                }
                                matchScreen = false
                                sizeError = false
                            }, Modifier.weight(1f)) {
                                Text(stringResource(R.string.extension_custom))
                            }
                        }
                        if (matchScreen) {
                            Text("${chosenSize.width} × ${chosenSize.height} px", style = MaterialTheme.typography.bodySmall)
                        } else {
                            if (presets.isNotEmpty()) ResolutionPresets(screen, presets, enabled, ::setCustom)
                            val shownWidth = if (followCustom) chosenSize.width.toString() else width
                            val shownHeight = if (followCustom) chosenSize.height.toString() else height
                            Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                                for (isWidth in listOf(true, false)) {
                                    OutlinedTextField(
                                        value = if (isWidth) shownWidth else shownHeight,
                                        onValueChange = {
                                            if (it.all(Char::isDigit)) {
                                                width = if (isWidth) it else shownWidth
                                                height = if (isWidth) shownHeight else it
                                                followCustom = false
                                                sizeError = false
                                            }
                                        },
                                        label = { Text(stringResource(if (isWidth) R.string.extension_width else R.string.extension_height)) },
                                        keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                                        singleLine = true, enabled = enabled, isError = sizeError, modifier = Modifier.weight(1f),
                                    )
                                }
                            }
                        }
                        if (chosenSize.valid && chosenSize.width != chosenSize.height) {
                            Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                                for ((wide, label) in listOf(null to R.string.extension_follow,
                                    true to R.string.extension_landscape, false to R.string.extension_portrait)) {
                                    val active = if (chosenSize.follow) wide == null else wide == chosenSize.landscape
                                    ModeButton(active, enabled, {
                                        if (matchScreen) localLandscape = wide
                                        else setCustom(chosenSize.oriented(wide ?: screen.landscape, follow = wide == null))
                                        sizeError = false
                                    }, Modifier.weight(1f)) { Text(stringResource(label)) }
                                }
                            }
                        }
                        ExtensionPositionPicker(position, enabled) { position = it }
                        if (sizeError) Text(stringResource(R.string.extension_invalid), color = MaterialTheme.colorScheme.error,
                            style = MaterialTheme.typography.bodySmall)
                    }
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text(stringResource(R.string.connect_hint), Modifier.weight(1f).padding(vertical = 10.dp), style = MaterialTheme.typography.labelLarge)
                        if (formBusy) {
                            TextButton(onClick = { cancel(code) }) {
                                CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp)
                                Spacer(Modifier.width(8.dp))
                                Text(stringResource(R.string.cancel))
                            }
                        } else if (code.length == 6) {
                            TextButton(onClick = { submit(code) }) {
                                Text(stringResource(R.string.connect))
                            }
                        } else if (clipHasText) {
                            TextButton(onClick = {
                                val found = Code.find(app.clipboard.read())
                                if (found != null) {
                                    code = found
                                    submit(found)
                                } else {
                                    scope.launch { snackbar.showSnackbar(ctx.getString(R.string.connect_no_code_in_clipboard)) }
                                }
                            }) {
                                Icon(Icons.Outlined.ContentPaste, null, Modifier.size(16.dp))
                                Spacer(Modifier.width(6.dp))
                                Text(stringResource(R.string.connect_paste))
                            }
                        }
                    }
                    val codeLabel = stringResource(R.string.connect_title)
                    CodeInput(
                        value = code,
                        onValueChange = {
                            code = it
                            if (errorCode != null) {
                                error = null
                                errorCode = null
                            }
                        },
                        onComplete = { submit(it) },
                        enabled = !formBusy,
                        isError = formError != null && errorCode == code,
                        modifier = Modifier.fillMaxWidth().semantics { contentDescription = codeLabel },
                    )
                    AnimatedVisibility(formError != null) {
                        Text(
                            formError.orEmpty(),
                            color = MaterialTheme.colorScheme.error,
                            style = MaterialTheme.typography.bodyMedium,
                            modifier = Modifier.padding(top = 12.dp),
                        )
                    }
                }
            }
        }

        if (serverError != null) {
            item(key = "server-error") { ServerProblemCard(serverError, onOpenSettings) }
        }

        item(key = "devices-title") { SectionTitle(stringResource(R.string.my_devices)) }
        if (devices.isEmpty()) {
            item { EmptyDevices() }
        }
        items(devices, key = { it.id }) { d ->
            val os = OsKind.of(d.hostOs)
            DeviceRow(
                d,
                os = os,
                online = presence[d.code],
                connecting = busyCode == d.code || d.code in connectingTerminals,
                actionPending = d.code in pendingActions,
                waiting = waitingCode == d.code || d.code in waitingTerminals,
                error = if (errorCode == d.code && code != d.code) visibleError else null,
                onConnect = { mode -> go(d.code, mode) },
                onFiles = { connectFiles(d.code) },
                onAction = { confirming = d to it },
                onAutoPrivacy = { app.devices.setAutoPrivacy(d.id, it) },
                onAutoHostMute = { app.devices.setAutoHostMute(d.id, it) },
                onAutoCamera = { app.devices.setAutoCamera(d.id, it) },
                onCancel = { cancel(d.code) },
                onRename = { renaming = d },
                onCopy = {
                    app.clipboard.write(Code.format(d.code))
                    scope.launch { snackbar.showSnackbar(ctx.getString(R.string.copied)) }
                },
                onDelete = { deleting = d },
            )
        }
    }

    confirming?.let { (device, action) ->
        val name = listOf(device.title(), Code.format(device.code)).filter { it.isNotBlank() }.joinToString(" · ")
        val label = stringResource(action.label)
        val message = when (action) {
            DeviceAction.LOCK_SCREEN -> R.string.device_lock_confirm
            DeviceAction.RESTART -> R.string.device_restart_confirm
            DeviceAction.SHUTDOWN -> R.string.device_shutdown_confirm
            DeviceAction.POWER_MENU -> R.string.device_power_menu_confirm
        }
        ConfirmDialog(
            title = label,
            text = stringResource(message, name),
            confirm = label,
            destructive = action.destructive,
            onDismiss = { confirming = null },
            onConfirm = {
                if (confirming == null) return@ConfirmDialog
                confirming = null
                if (errorCode == device.code) {
                    error = null
                    errorCode = null
                }
                scope.launch {
                    val problem = client.deviceAction(device, action)
                    val result = if (problem == null) {
                        ctx.getString(R.string.device_action_received, name, label)
                    } else "$name · ${Messages.problem(ctx, problem)}"
                    snackbar.showSnackbar(result)
                }
            },
        )
    }

    // 对方要配对码、或者对方的身份变了（用户确认是重装了之后重新配对）：输入对方托盘菜单里的配对码再连
    askUser?.let { (c, p, mode, extension) ->
        val hint = stringResource(R.string.pairing_hint)
        EditTextDialog(
            title = stringResource(R.string.pairing_title),
            initial = "",
            label = stringResource(R.string.pairing_label),
            supporting = Messages.problem(ctx, p),
            placeholder = "ABC123",
            keyboardType = KeyboardType.Text,
            validate = { if (Code.parse(it) != null) null else hint },
            onDismiss = {
                askUser = null
                // 提前弹出的配对框被取消：同时停掉还在后台试探的连接，免得它回来又把配对框弹一遍
                val cur = app.session.value
                if (cur != null && cur.server == address && cur.code == c && cur.phase.value is RemoteSession.Phase.Connecting) {
                    app.endSession(cur)
                }
            },
            onSave = {
                askUser = null
                if (app.controller !== client) return@EditTextDialog
                error = null
                errorCode = null
                // 配对码也走码表（字母 + 数字），不能只留数字
                val pairing = Code.parse(it) ?: return@EditTextDialog
                if (mode == null) {
                    app.startTerminal(c, pairing = pairing)
                } else {
                    app.startSession(c, mode, pairing = pairing, extension = extension)
                }
            },
        )
    }
    closingTerminal?.let { cur ->
        val count = cur.tabs.collectAsState().value.size
        ConfirmDialog(
            title = stringResource(R.string.disconnect_title),
            text = stringResource(R.string.terminal_close_all_text, cur.hostName.collectAsState().value.ifBlank { Code.format(cur.code) }, count),
            confirm = stringResource(R.string.disconnect),
            destructive = false,
            onDismiss = { closingTerminal = null },
            onConfirm = {
                closingTerminal = null
                app.endTerminal(cur)
            },
        )
    }
    renaming?.let { d ->
        EditTextDialog(
            title = stringResource(R.string.device_rename),
            initial = d.title(),
            placeholder = d.hostName.ifBlank { Code.format(d.code) },
            onDismiss = { renaming = null },
            onSave = {
                app.devices.rename(d.id, it.takeIf { n -> n != d.hostName })
                renaming = null
            },
        )
    }
    deleting?.let { d ->
        ConfirmDialog(
            title = stringResource(R.string.device_delete_title),
            text = stringResource(R.string.device_delete_text, d.title().ifBlank { Code.format(d.code) }),
            confirm = stringResource(R.string.delete),
            destructive = true,
            onDismiss = { deleting = null },
            onConfirm = {
                deleting = null
                val removed = d
                app.devices.delete(d.id)
                scope.launch {
                    val r = snackbar.showSnackbar(ctx.getString(R.string.device_deleted), ctx.getString(R.string.undo), withDismissAction = true)
                    if (r == SnackbarResult.ActionPerformed) app.devices.restore(removed)
                }
            },
        )
    }
    if (serverDetails) {
        androidx.compose.material3.AlertDialog(
            onDismissRequest = { serverDetails = false },
            title = { Text(stringResource(R.string.server)) },
            text = {
                Column {
                    Text(address, style = MaterialTheme.typography.bodyLarge)
                    Spacer(Modifier.height(8.dp))
                    Text(Messages.server(ctx, server), color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            },
            confirmButton = { TextButton(onClick = { serverDetails = false }) { Text(stringResource(R.string.close)) } },
            dismissButton = {
                TextButton(onClick = {
                    serverDetails = false
                    onOpenSettings()
                }) { Text(stringResource(R.string.open_settings)) }
            },
        )
    }
}

@Composable
private fun ServerPicker(settings: Settings, onSelect: (String) -> Unit) {
    val current = settings.selectedRelay
    var open by remember { mutableStateOf(false) }
    Box {
        TextButton(onClick = { open = true }, modifier = Modifier.fillMaxWidth()) {
            Icon(Icons.Outlined.Dns, stringResource(R.string.server))
            Text(current.label, Modifier.weight(1f).padding(horizontal = 10.dp), maxLines = 1, overflow = TextOverflow.Ellipsis)
            Icon(Icons.Outlined.ArrowDropDown, null)
        }
        DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            for (relay in settings.servers) {
                val selected = relay.server == current.server
                DropdownMenuItem(
                    modifier = Modifier.semantics { this.selected = selected },
                    text = {
                        Column {
                            val label = if (relay.server == settings.server) stringResource(R.string.server_primary) else relay.label
                            Text(label)
                            if (label != relay.server) Text(relay.server, style = MaterialTheme.typography.bodySmall)
                        }
                    },
                    trailingIcon = { if (selected) Icon(Icons.Outlined.Check, null) },
                    onClick = { open = false; onSelect(relay.server) },
                )
            }
        }
    }
}

@Composable
private fun ResolutionPresets(
    screen: ExtensionResolution,
    presets: List<ExtensionResolution>,
    enabled: Boolean,
    onSelect: (ExtensionResolution) -> Unit,
) {
    var open by remember { mutableStateOf(false) }
    Box {
        TextButton(onClick = { open = true }, enabled = enabled) { Text(stringResource(R.string.extension_presets)) }
        DropdownMenu(expanded = open, onDismissRequest = { open = false }) {
            for (size in presets) {
                DropdownMenuItem(
                    text = {
                        val direction = if (size.width == size.height) null
                            else stringResource(if (size.landscape) R.string.extension_landscape else R.string.extension_portrait)
                        val native = if (size == screen.oriented(size.landscape)) stringResource(R.string.extension_native) else null
                        Text(listOfNotNull("${size.width} × ${size.height}", direction, native).joinToString(" · "))
                    },
                    onClick = { open = false; onSelect(size) },
                )
            }
        }
    }
}

/** 一组单选项，整块都能点。窄屏或大字体时改为两列，不缩小触控区域。 */
@Composable
private fun ConnectionModes(selected: Mode?, enabled: Boolean, onSelect: (Mode?) -> Unit) {
    val colors = MaterialTheme.colorScheme
    val modes = listOf(
        Triple(Mode.CONTROL, R.string.control, Icons.Outlined.DesktopWindows),
        Triple(Mode.VIEW_ONLY, R.string.view_only, Icons.Outlined.Visibility),
        Triple(Mode.EXTENSION, R.string.extension_short, ImageVector.vectorResource(R.drawable.ic_extension)),
        Triple(null, R.string.terminal, Icons.Outlined.Terminal),
    )
    BoxWithConstraints(Modifier.fillMaxWidth()) {
        val columns = if (maxWidth >= 292.dp * LocalDensity.current.fontScale.coerceAtLeast(1f)) 4 else 2
        Column(Modifier.selectableGroup(), verticalArrangement = Arrangement.spacedBy(6.dp)) {
            for (row in modes.chunked(columns)) {
                Row(Modifier.height(IntrinsicSize.Min), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    for ((mode, label, icon) in row) {
                        val active = selected == mode
                        val tint = if (active) colors.onPrimary else colors.onSurfaceVariant
                        val tile = Modifier.weight(1f).fillMaxHeight().heightIn(min = 48.dp)
                            .clip(RoundedCornerShape(14.dp))
                            .background(if (active) colors.primary else colors.surfaceContainerHigh)
                            .selectable(active, enabled = enabled, role = Role.RadioButton) { onSelect(mode) }
                            .padding(horizontal = 4.dp, vertical = 10.dp)
                        val content: @Composable () -> Unit = {
                            Icon(icon, null, Modifier.size(22.dp), tint = tint)
                            Text(stringResource(label), style = MaterialTheme.typography.labelMedium, color = tint, textAlign = TextAlign.Center)
                        }
                        if (columns == 4) {
                            Column(tile, Arrangement.spacedBy(4.dp, Alignment.CenterVertically), Alignment.CenterHorizontally) { content() }
                        } else {
                            Row(tile, Arrangement.spacedBy(6.dp, Alignment.CenterHorizontally), Alignment.CenterVertically) { content() }
                        }
                    }
                }
            }
        }
    }
}

@Composable
internal fun ExtensionPositionPicker(
    position: ExtensionPosition,
    enabled: Boolean,
    modifier: Modifier = Modifier,
    onChange: (ExtensionPosition) -> Unit,
) {
    BoxWithConstraints(modifier.fillMaxWidth()) {
        val columns = if (maxWidth >= 248.dp * LocalDensity.current.fontScale.coerceAtLeast(1f)) 4 else 2
        Column(Modifier.selectableGroup()) {
            Text(stringResource(R.string.extension_position), style = MaterialTheme.typography.labelLarge)
            for (row in ExtensionPosition.entries.chunked(columns)) {
                Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    for (side in row) {
                        val label = when (side) {
                            ExtensionPosition.LEFT -> R.string.extension_left
                            ExtensionPosition.RIGHT -> R.string.extension_right
                            ExtensionPosition.ABOVE -> R.string.extension_above
                            ExtensionPosition.BELOW -> R.string.extension_below
                        }
                        ModeButton(position == side, enabled, { onChange(side) }, Modifier.weight(1f)) {
                            Text(stringResource(label), textAlign = TextAlign.Center)
                        }
                    }
                }
            }
        }
    }
}

/** 扩展屏分辨率、方向和位置选项。 */
@Composable
private fun ModeButton(
    primary: Boolean,
    enabled: Boolean,
    onClick: () -> Unit,
    modifier: Modifier,
    content: @Composable RowScope.() -> Unit,
) {
    val padding = PaddingValues(horizontal = 4.dp, vertical = 10.dp)
    val choice = modifier.semantics { selected = primary }
    if (primary) {
        Button(onClick = onClick, modifier = choice, enabled = enabled, contentPadding = padding, content = content)
    } else {
        OutlinedButton(onClick = onClick, modifier = choice, enabled = enabled, contentPadding = padding, content = content)
    }
}

@Composable
private fun ActiveSessionCard(
    name: String,
    os: String,
    onOpen: () -> Unit,
    onDisconnect: () -> Unit,
    status: String = stringResource(R.string.session_active),
    action: String = stringResource(R.string.disconnect),
) {
    Card(
        onClick = onOpen,
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 16.dp, vertical = 4.dp),
        shape = RoundedCornerShape(16.dp),
        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.primaryContainer),
    ) {
        Row(Modifier.padding(start = 16.dp, end = 8.dp, top = 12.dp, bottom = 12.dp), verticalAlignment = Alignment.CenterVertically) {
            OsAvatar(os, 40.dp)
            Spacer(Modifier.width(12.dp))
            Column(Modifier.weight(1f)) {
                Text(name, style = MaterialTheme.typography.titleSmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                Text(status, style = MaterialTheme.typography.bodySmall)
            }
            TextButton(onClick = onDisconnect) { Text(action) }
        }
    }
}

@Composable
private fun ServerProblemCard(text: String, onOpenSettings: () -> Unit) {
    Card(
        Modifier
            .fillMaxWidth()
            .padding(horizontal = 16.dp, vertical = 4.dp),
        shape = RoundedCornerShape(16.dp),
        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.errorContainer),
    ) {
        Row(Modifier.padding(start = 16.dp, end = 8.dp, top = 12.dp, bottom = 12.dp), verticalAlignment = Alignment.CenterVertically) {
            Text(
                text,
                color = MaterialTheme.colorScheme.onErrorContainer,
                style = MaterialTheme.typography.bodyMedium,
                modifier = Modifier.weight(1f),
            )
            TextButton(onClick = onOpenSettings) { Text(stringResource(R.string.open_settings)) }
        }
    }
}

@Composable
private fun EmptyDevices() {
    Column(
        Modifier
            .fillMaxWidth()
            .padding(horizontal = 32.dp, vertical = 24.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Icon(
            Icons.Outlined.DevicesOther,
            null,
            tint = MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = 0.6f),
            modifier = Modifier.size(48.dp),
        )
        Spacer(Modifier.height(12.dp))
        Text(
            stringResource(R.string.my_devices_empty),
            style = MaterialTheme.typography.bodyMedium,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
        )
    }
}

@Composable
private fun DeviceRow(
    d: SavedDevice,
    os: OsKind,
    online: Boolean?,
    connecting: Boolean,
    actionPending: Boolean,
    waiting: Boolean,
    error: String?,
    onConnect: (Mode?) -> Unit,
    onFiles: () -> Unit,
    onAction: (DeviceAction) -> Unit,
    onAutoPrivacy: (Boolean) -> Unit,
    onAutoHostMute: (Boolean) -> Unit,
    onAutoCamera: (Boolean) -> Unit,
    onCancel: () -> Unit,
    onRename: () -> Unit,
    onCopy: () -> Unit,
    onDelete: () -> Unit,
) {
    val ctx = LocalContext.current
    val title = d.title().ifBlank { Code.format(d.code) }
    val action = stringResource(if (os.deviceMode == Mode.VIEW_ONLY) R.string.view_only else R.string.control)
    var menu by remember { mutableStateOf(false) }
    Row(
        Modifier
            .fillMaxWidth()
            .padding(horizontal = 16.dp, vertical = 4.dp)
            .clip(RoundedCornerShape(16.dp))
            .background(MaterialTheme.colorScheme.surfaceContainer)
            .padding(end = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Row(
            Modifier.weight(1f)
                .clickable(enabled = !connecting && !waiting && !actionPending, role = Role.Button, onClickLabel = action) {
                    onConnect(os.deviceMode)
                }
                .padding(start = 12.dp, top = 12.dp, bottom = 12.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            OsAvatar(d.hostOs, 40.dp, online = if (waiting || connecting) null else online)
            Spacer(Modifier.width(10.dp))
            Column(Modifier.weight(1f)) {
                Text(title, style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                val ago = Messages.ago(ctx, d.lastUsed)
                Row {
                    Text("${Code.format(d.code)} · $action", style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant)
                    if (ago.isNotBlank()) Text(" · $ago", style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant, maxLines = 1, overflow = TextOverflow.Ellipsis)
                }
                when {
                    waiting -> Text(stringResource(R.string.device_waiting), style = MaterialTheme.typography.bodySmall, color = Brand.warn)
                    error != null -> Text(error, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
                }
            }
        }
        if (os.isComputer && !connecting && !waiting && !actionPending) {
            IconButton(onClick = { onConnect(null) }) {
                Icon(Icons.Outlined.Terminal, "$title · ${stringResource(R.string.terminal_open)}",
                    modifier = Modifier.size(21.dp), tint = MaterialTheme.colorScheme.primary)
            }
        }
        when {
            connecting || waiting -> TextButton(onClick = onCancel) {
                if (connecting) {
                    CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp)
                    Spacer(Modifier.width(8.dp))
                }
                Text(stringResource(R.string.cancel))
            }
            actionPending -> Box(Modifier.size(48.dp), contentAlignment = Alignment.Center) {
                CircularProgressIndicator(Modifier.size(22.dp), strokeWidth = 2.dp)
            }
            else -> Box {
                IconButton(onClick = { menu = true }) {
                    Icon(Icons.Outlined.MoreVert, "$title · ${stringResource(R.string.more)}", tint = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                    @Composable
                    fun item(label: Int, icon: ImageVector, destructive: Boolean = false, click: () -> Unit) {
                        val color = if (destructive) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.onSurface
                        DropdownMenuItem(
                            text = { Text(stringResource(label), color = color) },
                            leadingIcon = { Icon(icon, null, tint = color) },
                            onClick = { menu = false; click() },
                        )
                    }

                    @Composable
                    fun preference(label: Int, checked: Boolean, onChange: (Boolean) -> Unit) {
                        DropdownMenuItem(
                            modifier = Modifier.semantics { toggleableState = ToggleableState(checked) },
                            text = { Text(stringResource(label)) },
                            leadingIcon = { Checkbox(checked = checked, onCheckedChange = null) },
                            onClick = { onChange(!checked) },
                        )
                    }

                    if (os != OsKind.IOS) item(R.string.control, Icons.Outlined.Computer) { onConnect(Mode.CONTROL) }
                    // 双栏互传：只传文件，不显示对方画面
                    item(R.string.files_pane, Icons.Outlined.SwapHoriz) { onFiles() }
                    item(R.string.view_only, Icons.Outlined.Visibility) { onConnect(Mode.VIEW_ONLY) }
                    if (os.isComputer) item(R.string.terminal_open, Icons.Outlined.Terminal) { onConnect(null) }
                    if (os == OsKind.WINDOWS || os == OsKind.MAC) {
                        item(R.string.extension_mode, ImageVector.vectorResource(R.drawable.ic_extension)) { onConnect(Mode.EXTENSION) }
                    }
                    if (os.isComputer) HorizontalDivider()
                    if (os == OsKind.WINDOWS || os == OsKind.MAC) {
                        preference(R.string.device_auto_privacy, d.autoPrivacy, onAutoPrivacy)
                    }
                    if (os.isComputer) preference(R.string.device_auto_host_mute, d.autoHostMute, onAutoHostMute)
                    if (os.isComputer) preference(R.string.device_auto_camera, d.autoCamera, onAutoCamera)

                    val actions = DeviceAction.forHost(os)
                    if (actions.isNotEmpty()) HorizontalDivider()
                    for (action in actions) {
                        val icon = when (action) {
                            DeviceAction.LOCK_SCREEN -> Icons.Outlined.Lock
                            DeviceAction.RESTART -> Icons.Outlined.RestartAlt
                            DeviceAction.SHUTDOWN, DeviceAction.POWER_MENU -> Icons.Outlined.PowerSettingsNew
                        }
                        item(action.label, icon, action.destructive) { onAction(action) }
                    }

                    HorizontalDivider()
                    item(R.string.device_rename, Icons.Outlined.Edit, click = onRename)
                    item(R.string.copy_code, Icons.Outlined.ContentCopy, click = onCopy)
                    item(R.string.delete, Icons.Outlined.DeleteOutline, destructive = true, click = onDelete)
                }
            }
        }
    }
}

/** 剪贴板里有没有文本（只看描述，不读内容：Android 12+ 读剪贴板会弹出提示） */
@Composable
private fun rememberClipHasText(): Boolean {
    val ctx = LocalContext.current
    val owner = LocalLifecycleOwner.current
    var has by remember { mutableStateOf(false) }
    DisposableEffect(owner) {
        val cm = ctx.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
        fun check() {
            has = runCatching {
                cm.hasPrimaryClip() && cm.primaryClipDescription?.let {
                    it.hasMimeType(ClipDescription.MIMETYPE_TEXT_PLAIN) || it.hasMimeType(ClipDescription.MIMETYPE_TEXT_HTML)
                } == true
            }.getOrDefault(false)
        }
        val listener = ClipboardManager.OnPrimaryClipChangedListener { check() }
        val obs = LifecycleEventObserver { _, e -> if (e == Lifecycle.Event.ON_RESUME) check() }
        owner.lifecycle.addObserver(obs)
        cm.addPrimaryClipChangedListener(listener)
        check()
        onDispose {
            owner.lifecycle.removeObserver(obs)
            cm.removePrimaryClipChangedListener(listener)
        }
    }
    return has
}
