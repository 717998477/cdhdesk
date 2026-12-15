package app.airhand.android.ui.phone

import android.content.ClipDescription
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.ContentCopy
import androidx.compose.material.icons.outlined.ContentPaste
import androidx.compose.material.icons.outlined.DeleteOutline
import androidx.compose.material.icons.outlined.DevicesOther
import androidx.compose.material.icons.outlined.Edit
import androidx.compose.material.icons.outlined.MoreVert
import androidx.compose.material.icons.outlined.Computer
import androidx.compose.material.icons.outlined.Visibility
import androidx.compose.material.icons.outlined.Terminal
import androidx.compose.material.icons.outlined.SwapHoriz
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.SnackbarResult
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.selected
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import app.airhand.android.AirhandApp
import app.airhand.android.R
import app.airhand.android.controller.RemoteSession
import app.airhand.android.controller.RemoteSession.Mode
import app.airhand.android.core.Code
import app.airhand.android.core.OsKind
import app.airhand.android.core.Problem
import app.airhand.android.core.ServerState
import app.airhand.android.data.SavedDevice
import app.airhand.android.ui.CodeInput
import app.airhand.android.ui.ConfirmDialog
import app.airhand.android.ui.EditTextDialog
import app.airhand.android.ui.Logo
import app.airhand.android.ui.Messages
import app.airhand.android.ui.OsAvatar
import app.airhand.android.ui.SectionTitle
import app.airhand.android.ui.ServerPill
import app.airhand.android.ui.session.SessionActivity
import app.airhand.android.ui.terminal.TerminalActivity
import app.airhand.android.ui.theme.Brand
import kotlinx.coroutines.launch

/**
 * "远程"页：输入控制码连接，或者点一下连接过的设备。
 *
 * 连接的过程留在这一页（按钮 / 设备上转圈），连上了才进入远程画面；连不上就在原地说明原因。
 * 连接过的设备不在线时，在设备上显示"等待上线"，对方一上线就自动连上。
 *
 * "终端"（连接方式、设备旁边的终端图标）：不传画面，只在对方电脑上开一个终端（[TerminalActivity]），
 * 连接的过程和远程画面一样留在这一页。同一时间一个终端，和远程画面互不影响。
 */
@Composable
fun ConnectTab(modifier: Modifier, snackbar: SnackbarHostState, onOpenSettings: () -> Unit) {
    val app = AirhandApp.instance
    val ctx = LocalContext.current
    val scope = rememberCoroutineScope()
    val focus = LocalFocusManager.current
    val server by app.controller.server.collectAsState()
    val devices by app.devices.flow.collectAsState()
    val session by app.session.collectAsState()
    val phase = session?.phase?.collectAsState()?.value
    val terminal by app.terminal.collectAsState()
    val termPhase = terminal?.phase?.collectAsState()?.value

    var code by rememberSaveable { mutableStateOf("") }
    var error by remember { mutableStateOf<String?>(null) }
    var errorCode by remember { mutableStateOf<String?>(null) }
    var serverDetails by remember { mutableStateOf(false) }
    var renaming by remember { mutableStateOf<SavedDevice?>(null) }
    // 配对重试沿用原会话的连接方式（null 是终端），不用可能已改变的首页选项。
    var askUser by remember { mutableStateOf<Triple<String, Problem, Mode?>?>(null) }
    var deleting by remember { mutableStateOf<SavedDevice?>(null) }
    // 开着一个终端又要在别的电脑上开：先问一下（同一时间一个，原来的里面的程序会结束）
    var replacing by remember { mutableStateOf<String?>(null) }
    var closingTerminal by remember { mutableStateOf(false) }
    val clipHasText = rememberClipHasText()

    // 第一次连接失败：在原地显示原因，会话作废
    LaunchedEffect(session, phase) {
        val s = session ?: return@LaunchedEffect
        if (phase is RemoteSession.Phase.Failed) {
            error = Messages.problem(ctx, phase.reason)
            errorCode = s.code
            if (phase.reason.needsPairing) askUser = Triple(s.code, phase.reason, s.mode)
            app.endSession(s)
        }
        // 连上了：这台已经在“我的设备”里，输入框清空
        if (phase is RemoteSession.Phase.Live && Code.parse(code) == s.code) code = ""
    }
    // 终端也一样
    LaunchedEffect(terminal, termPhase) {
        val t = terminal ?: return@LaunchedEffect
        if (termPhase is RemoteSession.Phase.Failed) {
            error = Messages.problem(ctx, termPhase.reason)
            errorCode = t.code
            if (termPhase.reason.needsPairing) askUser = Triple(t.code, termPhase.reason, null)
            app.endTerminal(t)
        }
        if (termPhase is RemoteSession.Phase.Live && Code.parse(code) == t.code) code = ""
    }

    fun connect(c: String, mode: Mode) {
        val parsed = Code.parse(c)
        if (parsed == null) {
            error = ctx.getString(R.string.problem_invalid_code)
            errorCode = c
            return
        }
        // 已经在连这台了（连点两下、输入法重复提交）
        val cur = app.session.value
        if (cur != null && cur.code == parsed && cur.mode == mode) {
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
        app.startSession(parsed, mode)
        focus.clearFocus()
    }

    /** 双栏互传：连上这台电脑，会话页直接把文件互传打开（见 AirhandApp.pendingFiles） */
    fun connectFiles(c: String) {
        app.pendingFiles = true
        connect(c, Mode.CONTROL)
    }

    /** 在这台电脑上开远程终端。已经开着它的就回到终端；开着别的先问一下（[replacing]） */
    fun openTerminal(c: String, confirmed: Boolean = false) {
        val parsed = Code.parse(c)
        if (parsed == null) {
            error = ctx.getString(R.string.problem_invalid_code)
            errorCode = c
            return
        }
        val cur = app.terminal.value
        val p = cur?.phase?.value
        if (cur != null && cur.code == parsed && p != null && p !is RemoteSession.Phase.Failed &&
            p !is RemoteSession.Phase.Ended && p !is RemoteSession.Phase.Closed
        ) {
            if (p is RemoteSession.Phase.Live) ctx.startActivity(Intent(ctx, TerminalActivity::class.java))
            return
        }
        if (!confirmed && (p is RemoteSession.Phase.Live || p is RemoteSession.Phase.Reconnecting)) {
            replacing = parsed
            return
        }
        error = null
        errorCode = null
        app.startTerminal(parsed)
        focus.clearFocus()
    }

    val busyCode = session?.code.takeIf { phase is RemoteSession.Phase.Connecting }
    val waitingCode = session?.code.takeIf { phase is RemoteSession.Phase.WaitingHost }
    val termBusyCode = terminal?.code.takeIf { termPhase is RemoteSession.Phase.Connecting }
    val termWaitingCode = terminal?.code.takeIf { termPhase is RemoteSession.Phase.WaitingHost }

    // 输满、粘贴和点设备行都按同一模式连接。切到终端时保留原来的仅观看偏好。
    val settings by app.settings.flow.collectAsState()
    val desktopMode = if (settings.preferViewOnly) Mode.VIEW_ONLY else Mode.CONTROL
    val selected = if (settings.preferTerminal) null else desktopMode
    fun go(c: String, mode: Mode? = selected) = if (mode == null) openTerminal(c) else connect(c, mode)

    /** 同账号列表里点的一台：带着配对码开始连接 */
    fun accountConnect(c: String, pairing: String?) {
        val parsed = Code.parse(c) ?: return
        error = null
        errorCode = null
        app.startSession(parsed, Mode.CONTROL, pairing = pairing)
    }

    fun choose(mode: Mode?) {
        if (selected != mode) {
            app.updateSettings {
                it.copy(preferTerminal = mode == null, preferViewOnly = if (mode == null) it.preferViewOnly else mode == Mode.VIEW_ONLY)
            }
        }
    }

    LazyColumn(modifier, contentPadding = PaddingValues(bottom = 24.dp)) {
        item {
            Row(
                Modifier
                    .fillMaxWidth()
                    .padding(start = 20.dp, end = 16.dp, top = 16.dp, bottom = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Logo(32.dp)
                Spacer(Modifier.width(12.dp))
                Text(stringResource(R.string.app_name), style = MaterialTheme.typography.titleLarge, modifier = Modifier.weight(1f))
                ServerPill(server) { serverDetails = true }
            }
        }

        // 账号：同账号的设备互相看得见（见 AccountCard.kt）
        // 同账号的设备：带着对方报上来的配对码直接连（不用再输配对码）
        item { AccountCard(onConnect = { code, pairing -> accountConnect(code, pairing) }) }

        val s = session
        if (s != null && (phase is RemoteSession.Phase.Live || phase is RemoteSession.Phase.Reconnecting)) {
            item {
                ActiveSessionCard(
                    name = s.hostName.collectAsState().value.ifBlank { Code.format(s.code) },
                    os = s.hostOs.collectAsState().value,
                    status = stringResource(if (s.viewOnly) R.string.view_only else R.string.session_active),
                    onOpen = { ctx.startActivity(Intent(ctx, SessionActivity::class.java)) },
                    onDisconnect = { app.endSession(s) },
                )
            }
        }
        val t = terminal
        if (t != null && (termPhase is RemoteSession.Phase.Live || termPhase is RemoteSession.Phase.Reconnecting)) {
            item {
                ActiveSessionCard(
                    name = t.hostName.collectAsState().value.ifBlank { Code.format(t.code) },
                    os = t.hostOs.collectAsState().value,
                    status = stringResource(R.string.terminal_active),
                    action = stringResource(R.string.terminal_close),
                    onOpen = { ctx.startActivity(Intent(ctx, TerminalActivity::class.java)) },
                    onDisconnect = { closingTerminal = true },
                )
            }
        }
        item {
            Card(
                Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 16.dp, vertical = 8.dp),
                shape = RoundedCornerShape(24.dp),
                colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainer),
            ) {
                Column(Modifier.padding(16.dp)) {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                        for ((mode, label) in listOf(Mode.CONTROL to R.string.control, Mode.VIEW_ONLY to R.string.view_only, null to R.string.terminal)) {
                            val busy = if (mode == null) termBusyCode else busyCode?.takeIf { session?.mode == mode }
                            ModeButton(
                                primary = selected == mode,
                                enabled = busyCode == null && termBusyCode == null,
                                onClick = { choose(mode) },
                                modifier = Modifier.weight(1f),
                            ) {
                                if (busy != null && busy == Code.parse(code)) {
                                    CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp, color = LocalContentColor.current)
                                } else {
                                    Text(stringResource(label))
                                }
                            }
                        }
                    }
                    Text(
                        stringResource(when (selected) {
                            Mode.VIEW_ONLY -> R.string.view_only_hint
                            null -> R.string.terminal_connect_hint
                            else -> R.string.control_hint
                        }),
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.padding(top = 6.dp, bottom = 10.dp),
                    )
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text(stringResource(R.string.connect_hint), Modifier.weight(1f).padding(vertical = 10.dp), style = MaterialTheme.typography.labelLarge)
                        if (code.length == 6) {
                            TextButton(onClick = { go(code) }, enabled = busyCode == null && termBusyCode == null) {
                                Text(stringResource(R.string.connect))
                            }
                        } else if (clipHasText && busyCode == null && termBusyCode == null) {
                            TextButton(onClick = {
                                val found = Code.find(app.clipboard.read())
                                if (found != null) {
                                    code = found
                                    go(found)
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
                        onComplete = { go(it) },
                        enabled = busyCode == null && termBusyCode == null,
                        isError = error != null && errorCode == code,
                        modifier = Modifier.fillMaxWidth().semantics { contentDescription = codeLabel },
                    )
                    AnimatedVisibility(error != null && (errorCode == null || errorCode == code || code.isEmpty())) {
                        Text(
                            error ?: "",
                            color = MaterialTheme.colorScheme.error,
                            style = MaterialTheme.typography.bodyMedium,
                            modifier = Modifier.padding(top = 12.dp),
                        )
                    }
                }
            }
        }

        if (server is ServerState.Disconnected) {
            item {
                ServerProblemCard((server as ServerState.Disconnected).let { Messages.problem(ctx, it.reason) }, onOpenSettings)
            }
        }

        item { SectionTitle(stringResource(R.string.my_devices)) }
        if (devices.isEmpty()) {
            item { EmptyDevices() }
        }
        items(devices, key = { it.code }) { d ->
            val canOpenTerminal = OsKind.of(d.hostOs) !in listOf(OsKind.ANDROID, OsKind.IOS)
            DeviceRow(
                d,
                primary = selected,
                terminalAvailable = canOpenTerminal,
                connecting = busyCode == d.code || termBusyCode == d.code,
                waiting = waitingCode == d.code || termWaitingCode == d.code,
                error = if (errorCode == d.code && code != d.code) error else null,
                onClick = {
                    if (d.code in listOf(waitingCode, busyCode, termWaitingCode, termBusyCode)) return@DeviceRow
                    if (selected == null && !canOpenTerminal) {
                        scope.launch { snackbar.showSnackbar(ctx.getString(R.string.terminal_computer_only)) }
                    } else go(d.code)
                },
                onDesktop = { connect(d.code, it) },
                onFiles = { connectFiles(d.code) },
                onTerminal = { openTerminal(d.code) },
                onCancel = { if (termWaitingCode == d.code) app.endTerminal() else app.endSession() },
                onRename = { renaming = d },
                onCopy = {
                    app.clipboard.write(Code.format(d.code))
                    scope.launch { snackbar.showSnackbar(ctx.getString(R.string.copied)) }
                },
                onDelete = { deleting = d },
            )
        }
    }

    // 对方要配对码、或者对方的身份变了（用户确认是重装了之后重新配对）：输入对方托盘菜单里的配对码再连
    askUser?.let { (c, p, mode) ->
        val hint = stringResource(R.string.pairing_hint)
        EditTextDialog(
            title = stringResource(R.string.pairing_title),
            initial = "",
            label = stringResource(R.string.pairing_label),
            supporting = Messages.problem(ctx, p),
            placeholder = "ABC123",
            keyboardType = KeyboardType.Text,
            validate = { if (Code.parse(it) != null) null else hint },
            onDismiss = { askUser = null },
            onSave = {
                askUser = null
                error = null
                errorCode = null
                // 配对码也走码表（字母 + 数字），不能只留数字
                val pairing = Code.parse(it) ?: return@EditTextDialog
                if (mode == null) {
                    app.startTerminal(c, pairing = pairing)
                } else {
                    app.startSession(c, mode, pairing = pairing)
                }
            },
        )
    }
    replacing?.let { c ->
        val cur = terminal
        ConfirmDialog(
            title = stringResource(R.string.terminal_replace_title),
            text = stringResource(
                R.string.terminal_replace_text,
                cur?.hostName?.collectAsState()?.value?.ifBlank { null } ?: Code.format(cur?.code ?: ""),
            ),
            confirm = stringResource(R.string.terminal_close),
            destructive = true,
            onDismiss = { replacing = null },
            onConfirm = {
                replacing = null
                openTerminal(c, confirmed = true)
            },
        )
    }
    if (closingTerminal) {
        val cur = terminal
        ConfirmDialog(
            title = stringResource(R.string.terminal_close_title),
            text = stringResource(
                R.string.terminal_close_text,
                cur?.hostName?.collectAsState()?.value?.ifBlank { null } ?: Code.format(cur?.code ?: ""),
            ),
            confirm = stringResource(R.string.terminal_close),
            destructive = true,
            onDismiss = { closingTerminal = false },
            onConfirm = {
                closingTerminal = false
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
                app.devices.rename(d.code, it.takeIf { n -> n != d.hostName })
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
                app.devices.delete(d.code)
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
                    Text(app.settings.value.server, style = MaterialTheme.typography.bodyLarge)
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

/** 首页的连接方式：输满控制码时用的那种是实心的 */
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
    primary: Mode?,
    terminalAvailable: Boolean,
    connecting: Boolean,
    waiting: Boolean,
    error: String?,
    onClick: () -> Unit,
    onDesktop: (Mode) -> Unit,
    onFiles: () -> Unit,
    onTerminal: () -> Unit,
    onCancel: () -> Unit,
    onRename: () -> Unit,
    onCopy: () -> Unit,
    onDelete: () -> Unit,
) {
    val ctx = LocalContext.current
    var menu by remember { mutableStateOf(false) }
    Row(
        Modifier
            .fillMaxWidth()
            .padding(horizontal = 8.dp)
            .clip(RoundedCornerShape(16.dp))
            .clickable(onClick = onClick)
            .padding(start = 12.dp, top = 10.dp, bottom = 10.dp, end = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        OsAvatar(d.hostOs)
        Spacer(Modifier.width(14.dp))
        Column(Modifier.weight(1f)) {
            Text(
                d.title().ifBlank { Code.format(d.code) },
                style = MaterialTheme.typography.titleMedium,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            val action = stringResource(when (primary) {
                null -> if (terminalAvailable) R.string.terminal else R.string.terminal_computer_only
                Mode.VIEW_ONLY -> R.string.view_only
                else -> R.string.control
            })
            val sub = listOf(action, Code.format(d.code), d.hostOs, Messages.ago(ctx, d.lastUsed)).filter { it.isNotBlank() }.joinToString(" · ")
            Text(
                sub,
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            when {
                waiting -> Text(stringResource(R.string.device_waiting), style = MaterialTheme.typography.bodySmall, color = Brand.warn)
                error != null -> Text(error, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
            }
        }
        when {
            connecting -> Box(Modifier.size(48.dp), contentAlignment = Alignment.Center) {
                CircularProgressIndicator(Modifier.size(22.dp), strokeWidth = 2.dp)
            }
            waiting -> TextButton(onClick = onCancel) { Text(stringResource(R.string.cancel)) }
            else -> Row {
                if (primary == null) {
                    IconButton(onClick = { onDesktop(Mode.CONTROL) }) { Icon(Icons.Outlined.Computer, stringResource(R.string.control)) }
                } else if (terminalAvailable) {
                    IconButton(onClick = onTerminal) { Icon(Icons.Outlined.Terminal, stringResource(R.string.terminal_open)) }
                }
                Box {
                IconButton(onClick = { menu = true }) { Icon(Icons.Outlined.MoreVert, stringResource(R.string.more)) }
                DropdownMenu(expanded = menu, onDismissRequest = { menu = false }) {
                    val other = if (primary == Mode.VIEW_ONLY) Mode.CONTROL else Mode.VIEW_ONLY
                    DropdownMenuItem(
                        text = { Text(stringResource(if (other == Mode.CONTROL) R.string.control else R.string.view_only)) },
                        leadingIcon = { Icon(if (other == Mode.CONTROL) Icons.Outlined.Computer else Icons.Outlined.Visibility, null) },
                        onClick = { menu = false; onDesktop(other) },
                    )
                    DropdownMenuItem(
                        text = { Text(stringResource(R.string.files_pane)) },
                        leadingIcon = { Icon(Icons.Outlined.SwapHoriz, null) },
                        onClick = { menu = false; onFiles() },
                    )
                    DropdownMenuItem(
                        text = { Text(stringResource(R.string.device_rename)) },
                        leadingIcon = { Icon(Icons.Outlined.Edit, null) },
                        onClick = { menu = false; onRename() },
                    )
                    DropdownMenuItem(
                        text = { Text(stringResource(R.string.copy_code)) },
                        leadingIcon = { Icon(Icons.Outlined.ContentCopy, null) },
                        onClick = { menu = false; onCopy() },
                    )
                    DropdownMenuItem(
                        text = { Text(stringResource(R.string.delete)) },
                        leadingIcon = { Icon(Icons.Outlined.DeleteOutline, null) },
                        onClick = { menu = false; onDelete() },
                    )
                }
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
