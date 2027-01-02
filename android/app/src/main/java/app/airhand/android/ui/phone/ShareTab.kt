package app.airhand.android.ui.phone

import android.Manifest
import android.annotation.SuppressLint
import android.app.Activity
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.media.projection.MediaProjectionManager
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.os.PowerManager
import android.provider.Settings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.BatteryAlert
import androidx.compose.material.icons.outlined.Folder
import androidx.compose.material.icons.outlined.CheckCircle
import androidx.compose.material.icons.outlined.ContentCopy
import androidx.compose.material.icons.outlined.Notifications
import androidx.compose.material.icons.outlined.Refresh
import androidx.compose.material.icons.automirrored.outlined.ScreenShare
import androidx.compose.material.icons.outlined.Share
import androidx.compose.material.icons.outlined.TouchApp
import androidx.compose.material.icons.outlined.Visibility
import androidx.compose.material.icons.outlined.VisibilityOff
import androidx.compose.material.icons.outlined.PowerSettingsNew
import androidx.compose.material.icons.outlined.Security
import androidx.compose.material.icons.automirrored.outlined.VolumeUp
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.FilledTonalButton
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import app.airhand.android.AirhandApp
import app.airhand.android.R
import app.airhand.android.core.Code
import app.airhand.android.core.ServerState
import app.airhand.android.host.HostService
import app.airhand.android.host.HostState
import app.airhand.android.host.InputService
import app.airhand.android.host.LspDetect
import app.airhand.android.host.RootGrant
import app.airhand.android.ui.ConfirmDialog
import app.airhand.android.ui.Messages
import app.airhand.android.ui.Recents
import app.airhand.android.ui.SectionTitle
import app.airhand.android.ui.serverColor
import app.airhand.android.ui.theme.Brand
import app.airhand.android.ui.theme.CodeStyle
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * "共享本机"页：让别人看 / 操作这台手机。
 *
 * 没开始时：说明 + 一个大按钮"开始共享"（系统会弹出录屏确认）。
 * 共享中：大字显示控制码（复制 / 分享），配对码（第一次连接本机的设备要输入；可以换一个、忘掉配对过的），
 * 谁在看（可以全部断开），更换控制码，停止共享。
 * 下面始终是需要的权限，每一项说明用途、状态和"去开启"。
 */
@Composable
fun ShareTab(modifier: Modifier, snackbar: SnackbarHostState) {
    val app = AirhandApp.instance
    val ctx = LocalContext.current
    val scope = rememberCoroutineScope()
    val st by HostState.flow.collectAsState()
    val settings by app.settings.flow.collectAsState()
    var confirmStop by remember { mutableStateOf(false) }
    var confirmNewCode by remember { mutableStateOf(false) }
    // 打开着的"自定义控制码 / 配对码"输入框（`null` 表示没打开）
    var customCode by remember { mutableStateOf<String?>(null) }
    var customPairing by remember { mutableStateOf<String?>(null) }
    var confirmKick by remember { mutableStateOf(false) }
    var confirmForget by remember { mutableStateOf(false) }
    val pairing by app.pairing.flow.collectAsState()
    var showA11yGuide by remember { mutableStateOf(false) }
    val perms = rememberPermissions()
    val rootStatus by RootGrant.status.collectAsState()
    var lspInfo by remember { mutableStateOf(LspDetect.cached()) }
    LaunchedEffect(rootStatus) {
        perms.refresh()
        lspInfo = LspDetect.refresh(ctx)
    }
    val lspLifecycle = LocalLifecycleOwner.current
    DisposableEffect(lspLifecycle) {
        val obs = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_RESUME) {
                scope.launch { lspInfo = LspDetect.refresh(ctx) }
            }
        }
        lspLifecycle.lifecycle.addObserver(obs)
        onDispose { lspLifecycle.lifecycle.removeObserver(obs) }
    }

    val projection = rememberLauncherForActivityResult(ActivityResultContracts.StartActivityForResult()) { r ->
        val data = r.data
        if (r.resultCode == Activity.RESULT_OK && data != null) {
            HostService.start(ctx, r.resultCode, data)
        } else {
            scope.launch { snackbar.showSnackbar(ctx.getString(R.string.share_cancelled)) }
        }
    }
    fun askProjection() {
        val mpm = ctx.getSystemService(Context.MEDIA_PROJECTION_SERVICE) as MediaProjectionManager
        projection.launch(mpm.createScreenCaptureIntent())
    }
    // 先要通知和录音（声音共享）权限，不管给不给都接着请求录屏
    val startPermissions = rememberLauncherForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) {
        perms.refresh()
        if (!st.running) askProjection()
    }
    // 单独授权不是开始共享，不要接着弹录屏确认，也不要打断正在运行的共享。
    val permission = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {
        perms.refresh()
    }
    val filesPermission = rememberLauncherForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) {
        perms.refresh()
    }
    fun askAllFiles() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            openAllFilesSettings(ctx)
        } else {
            filesPermission.launch(
                arrayOf(
                    Manifest.permission.READ_EXTERNAL_STORAGE,
                    Manifest.permission.WRITE_EXTERNAL_STORAGE,
                ),
            )
        }
    }
    fun start() {
        HostState.update { it.copy(stoppedReason = null) }
        scope.launch {
            // 有 Root 的手机自动授好权限（含 PROJECT_MEDIA，系统录屏确认框会直接跳过）；没有 Root 按原本手动流程
            withContext(Dispatchers.IO) { RootGrant.ensure(ctx) }
            perms.refresh()
            val needed = buildList {
                if (Build.VERSION.SDK_INT >= 33 && !perms.notifications) add(Manifest.permission.POST_NOTIFICATIONS)
                if (Build.VERSION.SDK_INT >= 29 && !perms.audio) add(Manifest.permission.RECORD_AUDIO)
            }
            if (needed.isNotEmpty()) startPermissions.launch(needed.toTypedArray()) else askProjection()
        }
    }

    SharePage(modifier, running = st.running, onStop = {
        if (st.viewers.isEmpty()) HostService.stop(ctx) else confirmStop = true
    }) {
        if (settings.relays.isNotEmpty()) {
            Text("${stringResource(R.string.server_primary)} · ${settings.server}", Modifier.padding(horizontal = 20.dp, vertical = 8.dp),
                style = MaterialTheme.typography.bodyMedium, color = MaterialTheme.colorScheme.onSurfaceVariant)
        }
        if (!st.running) {
            Card(
                Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 16.dp),
                shape = RoundedCornerShape(24.dp),
                colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainer),
            ) {
                Column(Modifier.padding(20.dp)) {
                    Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        Box(
                            Modifier.size(44.dp).clip(CircleShape).background(Brand.gradient),
                            contentAlignment = Alignment.Center,
                        ) {
                            Icon(Icons.AutoMirrored.Outlined.ScreenShare, null, tint = androidx.compose.ui.graphics.Color.White)
                        }
                        Text(stringResource(R.string.share_intro_title), style = MaterialTheme.typography.titleMedium)
                    }
                    Spacer(Modifier.height(12.dp))
                    Text(
                        stringResource(R.string.share_intro_body),
                        style = MaterialTheme.typography.bodyMedium,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    if (perms.accessibility && !settings.hostViewOnly) {
                        Spacer(Modifier.height(8.dp))
                        Text(stringResource(R.string.share_control_active), style = MaterialTheme.typography.labelLarge)
                    }
                    st.stoppedReason?.let {
                        Spacer(Modifier.height(12.dp))
                        Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodyMedium)
                    }
                    Spacer(Modifier.height(16.dp))
                    Button(onClick = { start() }, modifier = Modifier.fillMaxWidth().heightIn(min = 52.dp)) {
                        Text(stringResource(R.string.share_start), style = MaterialTheme.typography.titleSmall, textAlign = TextAlign.Center)
                    }
                }
            }
        } else {
            SharingCard(
                code = st.code,
                server = st.server,
                onNewCode = { confirmNewCode = true },
                onCopy = {
                    st.code?.let { app.clipboard.write(Code.format(it)) }
                    scope.launch { snackbar.showSnackbar(ctx.getString(R.string.copied)) }
                },
                onShare = {
                    st.code?.let { c ->
                        // 配对码也一起发：对方第一次连接时要用（之后只要控制码）
                        val p = pairing?.takeIf { !it.locked }?.code
                        val text = if (p != null) {
                            ctx.getString(R.string.share_codes_message, Code.format(c), Code.format(p))
                        } else {
                            ctx.getString(R.string.share_code_message, Code.format(c))
                        }
                        ctx.startActivity(
                            Intent.createChooser(Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, text), null),
                        )
                    }
                },
            )

            TextButton(
                onClick = { customCode = "" },
                modifier = Modifier.padding(horizontal = 8.dp),
            ) {
                Text(stringResource(R.string.share_custom_code))
            }

            PairingCard(
                code = pairing?.code,
                locked = pairing?.locked == true,
                paired = pairing?.paired?.size ?: 0,
                onCopy = {
                    pairing?.code?.let { app.clipboard.write(Code.format(it)) }
                    scope.launch { snackbar.showSnackbar(ctx.getString(R.string.copied)) }
                },
                onNewCode = { HostService.newPairingCode() },
                onCustom = { customPairing = "" },
                onForget = { confirmForget = true },
            )

            SectionTitle(stringResource(R.string.share_viewers))
            Card(
                Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 16.dp),
                shape = RoundedCornerShape(20.dp),
                colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainer),
            ) {
                if (st.viewers.isEmpty()) {
                    Text(
                        stringResource(R.string.share_no_viewers),
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        style = MaterialTheme.typography.bodyMedium,
                        modifier = Modifier.padding(20.dp),
                    )
                } else {
                    Column(Modifier.padding(vertical = 8.dp)) {
                        st.viewers.forEach { v ->
                            Row(Modifier.padding(horizontal = 20.dp, vertical = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                                Box(Modifier.size(8.dp).clip(CircleShape).background(Brand.good))
                                Spacer(Modifier.width(12.dp))
                                Column(Modifier.weight(1f)) {
                                    Text(v.name.ifBlank { stringResource(R.string.unknown_device) }, style = MaterialTheme.typography.bodyLarge)
                                    // 安全码：对方显示的是同一个，不一样就是中间有人
                                    Text(
                                        (if (v.viewOnly) stringResource(R.string.view_only) + " · " else "") +
                                            "${v.ip} · " + stringResource(R.string.session_safety, v.safety),
                                        style = MaterialTheme.typography.bodySmall,
                                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                                    )
                                }
                            }
                        }
                        HorizontalDivider(Modifier.padding(vertical = 4.dp), color = MaterialTheme.colorScheme.outlineVariant)
                        TextButton(onClick = { confirmKick = true }, modifier = Modifier.padding(horizontal = 8.dp)) {
                            Text(stringResource(R.string.share_kick_all), color = MaterialTheme.colorScheme.error)
                        }
                    }
                }
            }

        }

        Card(
            Modifier.fillMaxWidth().padding(start = 16.dp, end = 16.dp, top = 12.dp),
            shape = RoundedCornerShape(20.dp),
            colors = CardDefaults.cardColors(
                containerColor = if (settings.hostViewOnly) MaterialTheme.colorScheme.primaryContainer
                    else MaterialTheme.colorScheme.surfaceContainer,
            ),
        ) {
            Toggle(Icons.Outlined.Visibility, stringResource(R.string.share_view_only),
                stringResource(R.string.share_view_only_hint), settings.hostViewOnly) { on ->
                app.updateSettings { it.copy(hostViewOnly = on) }
            }
        }
        SectionTitle(stringResource(R.string.share_behavior))
        Card(
            Modifier
                .fillMaxWidth()
                .padding(horizontal = 16.dp),
            shape = RoundedCornerShape(20.dp),
            colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainer),
        ) {
            Column(Modifier.padding(vertical = 4.dp)) {
                Toggle(
                    Icons.Outlined.VisibilityOff,
                    stringResource(R.string.share_hide_recents),
                    stringResource(R.string.share_hide_recents_desc),
                    settings.hideFromRecents,
                ) { on ->
                    app.updateSettings { it.copy(hideFromRecents = on) }
                    Recents.apply(ctx, on)
                }
                HorizontalDivider(Modifier.padding(horizontal = 20.dp), color = MaterialTheme.colorScheme.outlineVariant)
                Toggle(
                    Icons.Outlined.PowerSettingsNew,
                    stringResource(R.string.share_auto_boot),
                    stringResource(R.string.share_auto_boot_desc),
                    settings.autoShareOnBoot,
                ) { on ->
                    app.updateSettings { it.copy(autoShareOnBoot = on) }
                    if (on && Build.VERSION.SDK_INT >= 33 && !perms.notifications) {
                        permission.launch(Manifest.permission.POST_NOTIFICATIONS)
                    }
                }
            }
        }
        SectionTitle(stringResource(R.string.permissions))
        Card(
            Modifier
                .fillMaxWidth()
                .padding(horizontal = 16.dp),
            shape = RoundedCornerShape(20.dp),
            colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainer),
        ) {
            Column(Modifier.padding(vertical = 4.dp)) {
                PermissionRow(
                    icon = Icons.Outlined.Security,
                    title = stringResource(R.string.root_grant),
                    desc = when (rootStatus) {
                        RootGrant.Status.GRANTED -> stringResource(R.string.root_grant_on)
                        RootGrant.Status.CHECKING -> stringResource(R.string.root_grant_checking)
                        RootGrant.Status.FAILED -> stringResource(R.string.root_grant_failed)
                        else -> stringResource(R.string.root_grant_off)
                    },
                    granted = rootStatus == RootGrant.Status.GRANTED,
                    action = stringResource(R.string.retry),
                    onAction = { RootGrant.ensureAsync(ctx) },
                )
                SettingRow(
                    Icons.Outlined.VisibilityOff,
                    stringResource(R.string.lsp_hook_title),
                    when {
                        lspInfo?.detected == true -> stringResource(R.string.lsp_hook_desc)
                        lspInfo == null -> stringResource(R.string.lsp_hook_checking)
                        else -> stringResource(R.string.lsp_hook_missing)
                    },
                ) {
                    FilledTonalButton(
                        onClick = {
                            scope.launch {
                                val info = if (lspInfo?.detected == true) lspInfo else LspDetect.refresh(ctx)
                                lspInfo = info
                                val pkg = info?.managerPackage
                                val intent = pkg?.let { ctx.packageManager.getLaunchIntentForPackage(it) }
                                if (intent != null) {
                                    runCatching { ctx.startActivity(intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }
                                } else if (!pkg.isNullOrBlank()) {
                                    withContext(Dispatchers.IO) {
                                        runCatching { ProcessBuilder("su", "-c", "monkey -p $pkg -c android.intent.category.LAUNCHER 1 >/dev/null 2>&1").start().waitFor() }
                                    }
                                } else {
                                    snackbar.showSnackbar(ctx.getString(R.string.lsp_hook_missing))
                                }
                            }
                        },
                        contentPadding = PaddingValues(horizontal = 16.dp, vertical = 8.dp),
                    ) { Text(stringResource(R.string.open_lsposed)) }
                }
                PermissionRow(
                    icon = Icons.Outlined.Folder,
                    title = stringResource(R.string.perm_files),
                    desc = stringResource(R.string.perm_files_desc),
                    granted = perms.files,
                    action = stringResource(R.string.turn_on),
                    onAction = { askAllFiles() },
                )
                if (!settings.hostViewOnly) PermissionRow(
                    icon = Icons.Outlined.TouchApp,
                    title = stringResource(R.string.perm_control),
                    desc = stringResource(R.string.perm_control_desc),
                    granted = perms.accessibility,
                    action = stringResource(R.string.turn_on),
                    onAction = { showA11yGuide = true },
                )
                if (Build.VERSION.SDK_INT >= 29) {
                    PermissionRow(
                        icon = Icons.AutoMirrored.Outlined.VolumeUp,
                        title = stringResource(R.string.perm_audio),
                        desc = stringResource(R.string.perm_audio_desc),
                        granted = perms.audio,
                        action = stringResource(R.string.allow),
                        onAction = { permission.launch(Manifest.permission.RECORD_AUDIO) },
                        problem = st.audioProblem.takeIf { st.running },
                    )
                }
                if (Build.VERSION.SDK_INT >= 33) {
                    PermissionRow(
                        icon = Icons.Outlined.Notifications,
                        title = stringResource(R.string.perm_notifications),
                        desc = stringResource(R.string.perm_notifications_desc),
                        granted = perms.notifications,
                        action = stringResource(R.string.allow),
                        onAction = { permission.launch(Manifest.permission.POST_NOTIFICATIONS) },
                    )
                }
                PermissionRow(
                    icon = Icons.Outlined.BatteryAlert,
                    title = stringResource(R.string.perm_battery),
                    desc = stringResource(R.string.perm_battery_desc),
                    granted = perms.battery,
                    action = stringResource(R.string.allow),
                    onAction = { requestIgnoreBattery(ctx) },
                )
            }
        }
    }

    if (confirmStop) {
        ConfirmDialog(
            title = stringResource(R.string.share_stop_title),
            text = pluralStringResource(R.plurals.share_stop_text, st.viewers.size, st.viewers.size),
            confirm = stringResource(R.string.share_stop),
            destructive = true,
            onDismiss = { confirmStop = false },
            onConfirm = {
                confirmStop = false
                HostService.stop(ctx)
            },
        )
    }
    if (confirmNewCode) {
        ConfirmDialog(
            title = stringResource(R.string.share_new_code_title),
            text = stringResource(R.string.share_new_code_text),
            confirm = stringResource(R.string.share_new_code),
            onDismiss = { confirmNewCode = false },
            onConfirm = {
                confirmNewCode = false
                HostService.newCode()
            },
        )
    }
    if (confirmKick) {
        ConfirmDialog(
            title = stringResource(R.string.share_kick_all),
            text = stringResource(R.string.share_kick_text),
            confirm = stringResource(R.string.disconnect),
            destructive = true,
            onDismiss = { confirmKick = false },
            onConfirm = {
                confirmKick = false
                HostService.kickAll()
            },
        )
    }
    if (confirmForget) {
        ConfirmDialog(
            title = stringResource(R.string.share_forget_paired_title),
            text = stringResource(R.string.share_forget_paired_text),
            confirm = stringResource(R.string.forget),
            destructive = true,
            onDismiss = { confirmForget = false },
            onConfirm = {
                confirmForget = false
                app.forgetPaired()
            },
        )
    }
    if (customCode != null) {
        CodeInputDialog(
            title = stringResource(R.string.share_custom_code),
            hint = stringResource(R.string.share_code_input_hint),
            onDismiss = { customCode = null },
            onConfirm = { v ->
                customCode = null
                val n = Code.value(v) ?: return@CodeInputDialog
                app.hostCodes.saveCustom(n)
                HostService.setCustomCode(n)
            },
        )
    }
    if (customPairing != null) {
        CodeInputDialog(
            title = stringResource(R.string.share_custom_pairing),
            hint = stringResource(R.string.share_code_input_hint),
            onDismiss = { customPairing = null },
            onConfirm = { v ->
                customPairing = null
                HostService.setPairingCode(v)
            },
        )
    }
    if (showA11yGuide) {
        AccessibilityGuide(
            title = stringResource(R.string.a11y_guide_title),
            steps = stringResource(R.string.a11y_guide_steps),
            onDismiss = { showA11yGuide = false },
        )
    }
}

/** 停止共享始终可见，不必滚过控制码、配对码和连接列表。 */
@Composable
private fun SharePage(modifier: Modifier, running: Boolean, onStop: () -> Unit, content: @Composable () -> Unit) {
    Column(modifier) {
        Row(
            Modifier.fillMaxWidth().padding(start = 20.dp, end = 16.dp, top = 12.dp, bottom = 12.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(stringResource(R.string.share_title), style = MaterialTheme.typography.titleLarge, modifier = Modifier.weight(1f))
            if (running) {
                Button(onClick = onStop, colors = ButtonDefaults.buttonColors(containerColor = MaterialTheme.colorScheme.error)) {
                    Text(stringResource(R.string.share_stop))
                }
            }
        }
        Column(Modifier.verticalScroll(rememberScrollState()).padding(bottom = 24.dp)) { content() }
    }
}

/**
 * 配对码：第一次连接本机的设备除了控制码还要输入它（配对之后记住那台设备，以后只要控制码）。
 * 有人多次输错时配对暂停，换一个配对码才恢复（规则在 Rust 的 airhand_link::host::pairing）
 */
@Composable
private fun PairingCard(
    code: String?,
    locked: Boolean,
    paired: Int,
    onCopy: () -> Unit,
    onNewCode: () -> Unit,
    onCustom: () -> Unit,
    onForget: () -> Unit,
) {
    Card(
        Modifier
            .fillMaxWidth()
            .padding(start = 16.dp, end = 16.dp, top = 12.dp),
        shape = RoundedCornerShape(20.dp),
        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainer),
    ) {
        Column(Modifier.padding(start = 20.dp, end = 12.dp, top = 16.dp, bottom = 8.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    Text(stringResource(R.string.share_pairing), style = MaterialTheme.typography.labelLarge)
                    Text(
                        code?.let { Code.format(it) } ?: "––– –––",
                        style = MaterialTheme.typography.headlineSmall,
                        color = MaterialTheme.colorScheme.onSurface.copy(alpha = if (locked || code == null) 0.45f else 1f),
                    )
                }
                IconButton(onClick = onCopy, enabled = code != null && !locked) {
                    Icon(Icons.Outlined.ContentCopy, stringResource(R.string.copy))
                }
            }
            Spacer(Modifier.height(4.dp))
            if (locked) {
                Text(stringResource(R.string.share_pairing_locked), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
            } else {
                Text(
                    stringResource(R.string.share_pairing_desc),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
            }
            Row(verticalAlignment = Alignment.CenterVertically) {
                TextButton(onClick = onNewCode, enabled = code != null) {
                    Text(stringResource(R.string.share_pairing_new))
                }
                TextButton(onClick = onCustom) {
                    Text(stringResource(R.string.share_custom_pairing))
                }
                Spacer(Modifier.weight(1f))
                if (paired > 0) {
                    TextButton(onClick = onForget) {
                        Text(pluralStringResource(R.plurals.share_forget_paired, paired, paired), color = MaterialTheme.colorScheme.error)
                    }
                }
            }
        }
    }
}

@Composable
private fun SharingCard(code: String?, server: ServerState, onCopy: () -> Unit, onShare: () -> Unit, onNewCode: () -> Unit) {
    val ctx = LocalContext.current
    Card(
        Modifier
            .fillMaxWidth()
            .padding(horizontal = 16.dp),
        shape = RoundedCornerShape(24.dp),
        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.primaryContainer),
    ) {
        Column(Modifier.fillMaxWidth().padding(24.dp), horizontalAlignment = Alignment.CenterHorizontally) {
            Text(
                stringResource(R.string.share_your_code),
                style = MaterialTheme.typography.labelLarge,
                color = MaterialTheme.colorScheme.onPrimaryContainer.copy(alpha = 0.8f),
            )
            Spacer(Modifier.height(8.dp))
            Text(
                code?.let { Code.format(it) } ?: "––– –––",
                style = CodeStyle,
                color = MaterialTheme.colorScheme.onPrimaryContainer.copy(alpha = if (server == ServerState.Connected) 1f else 0.45f),
            )
            Spacer(Modifier.height(8.dp))
            Row(verticalAlignment = Alignment.CenterVertically) {
                Box(Modifier.size(8.dp).clip(CircleShape).background(serverColor(server)))
                Spacer(Modifier.width(8.dp))
                Text(
                    if (server == ServerState.Connected) stringResource(R.string.share_ready) else Messages.server(ctx, server),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onPrimaryContainer.copy(alpha = 0.8f),
                    textAlign = TextAlign.Center,
                )
            }
            Spacer(Modifier.height(16.dp))
            Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                FilledTonalButton(onClick = onCopy, enabled = code != null) {
                    Icon(Icons.Outlined.ContentCopy, null, Modifier.size(18.dp))
                    Spacer(Modifier.width(8.dp))
                    Text(stringResource(R.string.copy))
                }
                FilledTonalButton(onClick = onShare, enabled = code != null) {
                    Icon(Icons.Outlined.Share, null, Modifier.size(18.dp))
                    Spacer(Modifier.width(8.dp))
                    Text(stringResource(R.string.share))
                }
            }
            TextButton(onClick = onNewCode, enabled = server == ServerState.Connected) {
                Icon(Icons.Outlined.Refresh, null, Modifier.size(18.dp))
                Spacer(Modifier.width(8.dp))
                Text(stringResource(R.string.share_new_code_button))
            }
        }
    }
}

@Composable
private fun PermissionRow(
    icon: ImageVector,
    title: String,
    desc: String,
    granted: Boolean,
    action: String,
    onAction: () -> Unit,
    problem: String? = null,
) {
    SettingRow(icon, title, desc, problem = problem) {
        if (granted) {
            Icon(Icons.Outlined.CheckCircle, stringResource(R.string.granted), tint = Brand.good, modifier = Modifier.padding(vertical = 4.dp))
        } else {
            FilledTonalButton(onClick = onAction, contentPadding = PaddingValues(horizontal = 16.dp, vertical = 8.dp)) {
                Text(action)
            }
        }
    }
}

/** 开启无障碍服务的引导（包括 Android 13 起侧载应用要先"允许受限制的设置"） */
@Composable
internal fun AccessibilityGuide(
    title: String,
    steps: String,
    onDismiss: () -> Unit,
    onOpenSettings: () -> Unit = {},
) {
    val ctx = LocalContext.current
    AlertDialog(
        onDismissRequest = onDismiss,
        icon = { Icon(Icons.Outlined.TouchApp, null) },
        title = { Text(title) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState())) {
                Text(steps)
                if (Build.VERSION.SDK_INT >= 33) {
                    Spacer(Modifier.height(12.dp))
                    Text(
                        stringResource(R.string.a11y_guide_restricted),
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            }
        },
        confirmButton = {
            TextButton(onClick = {
                onDismiss()
                runCatching { ctx.startActivity(Intent(Settings.ACTION_ACCESSIBILITY_SETTINGS).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) }
                    .onSuccess { onOpenSettings() }
            }) { Text(stringResource(R.string.open_settings)) }
        },
        dismissButton = {
            if (Build.VERSION.SDK_INT >= 33) {
                TextButton(onClick = {
                    onDismiss()
                    runCatching {
                        ctx.startActivity(
                            Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", ctx.packageName, null))
                                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
                        )
                    }
                }) { Text(stringResource(R.string.app_info)) }
            } else {
                TextButton(onClick = onDismiss) { Text(stringResource(R.string.cancel)) }
            }
        },
    )
}

/** 各项权限的当前状态（回到前台时刷新） */
class PermissionState(private val ctx: Context) {
    var accessibility by mutableStateOf(false)
    var files by mutableStateOf(false)
    var audio by mutableStateOf(false)
    var notifications by mutableStateOf(false)
    var battery by mutableStateOf(false)
    var version by mutableIntStateOf(0)

    fun refresh() {
        accessibility = InputService.isEnabled(ctx)
        files = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            Environment.isExternalStorageManager()
        } else {
            granted(Manifest.permission.READ_EXTERNAL_STORAGE)
        }
        audio = Build.VERSION.SDK_INT < 29 || granted(Manifest.permission.RECORD_AUDIO)
        notifications = Build.VERSION.SDK_INT < 33 || granted(Manifest.permission.POST_NOTIFICATIONS)
        battery = (ctx.getSystemService(Context.POWER_SERVICE) as PowerManager).isIgnoringBatteryOptimizations(ctx.packageName)
        version++
    }

    private fun granted(p: String) = ctx.checkSelfPermission(p) == PackageManager.PERMISSION_GRANTED
}

@Composable
private fun rememberPermissions(): PermissionState {
    val ctx = LocalContext.current
    val owner = LocalLifecycleOwner.current
    val state = remember { PermissionState(ctx).apply { refresh() } }
    val a11y by InputService.connected.collectAsState()
    LaunchedEffect(a11y) { state.refresh() }
    DisposableEffect(owner) {
        val obs = LifecycleEventObserver { _, e -> if (e == Lifecycle.Event.ON_RESUME) state.refresh() }
        owner.lifecycle.addObserver(obs)
        onDispose { owner.lifecycle.removeObserver(obs) }
    }
    return state
}

private fun openAllFilesSettings(ctx: Context): Boolean {
    val uri = Uri.parse("package:${ctx.packageName}")
    val intent = Intent(Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION, uri)
        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
    return try {
        ctx.startActivity(intent)
        true
    } catch (e: Exception) {
        ctx.getString(R.string.pane_all_files_denied).let {
            android.widget.Toast.makeText(ctx, it, android.widget.Toast.LENGTH_LONG).show()
        }
        try {
            ctx.startActivity(Intent(Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
            true
        } catch (e2: Exception) {
            false
        }
    }
}

@SuppressLint("BatteryLife")
private fun requestIgnoreBattery(ctx: Context) {
    val i = Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, Uri.parse("package:${ctx.packageName}"))
    runCatching { ctx.startActivity(i) }.onFailure {
        runCatching { ctx.startActivity(Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS)) }
    }
}


/** 填一个 6 位数字（控制码 / 配对码）：确定后交给 Rust */
@Composable
private fun CodeInputDialog(
    title: String,
    hint: String,
    onDismiss: () -> Unit,
    onConfirm: (String) -> Unit,
) {
    var text by remember { mutableStateOf("") }
    // 只认码表里的字符：26 个字母 + 数字 2-7
    val ok = Code.parse(text) != null
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(title) },
        text = {
            Column {
                Text(hint, style = MaterialTheme.typography.bodyMedium)
                Spacer(Modifier.height(12.dp))
                OutlinedTextField(
                    value = text,
                    onValueChange = { v -> text = v.map { Code.normalize(it) }.filter { it in Code.ALPHABET }.take(6).joinToString("") },
                    singleLine = true,
                    placeholder = { Text("ABC123") },
                )
            }
        },
        confirmButton = {
            TextButton(onClick = { onConfirm(text) }, enabled = ok) {
                Text(stringResource(R.string.save))
            }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) { Text(stringResource(R.string.cancel)) }
        },
    )
}
