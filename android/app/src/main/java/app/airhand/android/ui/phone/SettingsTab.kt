package app.airhand.android.ui.phone

import android.content.Intent
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.KeyboardArrowRight
import androidx.compose.material.icons.outlined.Add
import androidx.compose.material.icons.outlined.BugReport
import androidx.compose.material.icons.outlined.DeleteSweep
import androidx.compose.material.icons.outlined.Dns
import androidx.compose.material.icons.outlined.Gesture
import androidx.compose.material.icons.outlined.Info
import androidx.compose.material.icons.outlined.Key
import androidx.compose.material.icons.outlined.Keyboard
import androidx.compose.material.icons.outlined.Language
import androidx.compose.material.icons.outlined.Link
import androidx.compose.material.icons.outlined.Mouse
import androidx.compose.material.icons.outlined.Description
import androidx.compose.material.icons.outlined.Navigation
import androidx.compose.material.icons.outlined.NewReleases
import androidx.compose.material.icons.outlined.Refresh
import androidx.compose.material.icons.outlined.Smartphone
import androidx.compose.material.icons.outlined.Speed
import androidx.compose.material.icons.outlined.Remove
import androidx.compose.material.icons.outlined.Vibration
import androidx.compose.material.icons.outlined.StayCurrentLandscape
import androidx.compose.material.icons.outlined.SwapVert
import androidx.compose.material.icons.outlined.Sync
import androidx.compose.material.icons.outlined.SystemUpdate
import androidx.compose.material.icons.outlined.TouchApp
import androidx.compose.material.icons.outlined.Update
import androidx.compose.material.icons.outlined.VerifiedUser
import androidx.compose.material.icons.automirrored.outlined.VolumeUp
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Checkbox
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.ScrollableTabRow
import androidx.compose.material3.Slider
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Tab
import androidx.compose.material3.TabRow
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.rememberTextMeasurer
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.airhand.android.AirhandApp
import app.airhand.android.BuildConfig
import app.airhand.android.R
import app.airhand.android.controller.VideoDecoder
import app.airhand.android.core.Code
import app.airhand.android.core.Codec
import app.airhand.android.core.CrashLog
import app.airhand.android.core.Native
import app.airhand.android.core.UpdateChannel
import app.airhand.android.core.UpdateProblem
import app.airhand.android.core.UpdateState
import app.airhand.android.data.AppLanguage
import app.airhand.android.core.RoutePolicy
import app.airhand.android.data.Relay
import app.airhand.android.data.Settings
import app.airhand.android.data.TouchMode
import app.airhand.android.data.WheelMode
import app.airhand.android.data.relay
import app.airhand.android.data.selectedRelay
import app.airhand.android.data.servers
import app.airhand.android.data.withRelay
import app.airhand.android.data.withoutRelay
import app.airhand.android.host.HostService
import app.airhand.android.host.HostState
import app.airhand.android.ui.ChoiceDialog
import app.airhand.android.ui.ConfirmDialog
import app.airhand.android.ui.EditTextDialog
import app.airhand.android.ui.Messages
import app.airhand.android.ui.PROJECT_URL
import app.airhand.android.ui.QualityControls
import app.airhand.android.ui.SectionTitle
import app.airhand.android.ui.UpdateProxyDialog
import app.airhand.android.ui.languageName
import app.airhand.android.ui.openProjectPage
import app.airhand.android.ui.rememberAppLanguage
import app.airhand.android.ui.session.Gestures
import app.airhand.android.ui.snapPercent
import app.airhand.android.ui.theme.Brand
import app.airhand.android.ui.theme.Mono
import app.airhand.android.ui.updateProxyName
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

internal enum class SettingsCategory(val label: Int) {
    VIDEO(R.string.settings_media),
    INPUT(R.string.settings_input),
    TERMINAL(R.string.terminal),
    NETWORK_DEVICE(R.string.settings_network),
    ABOUT(R.string.settings_about),
}

/** 分类始终可见，不用退回目录再切换。连接错误和崩溃提示直接定位到相关页。 */
@Composable
internal fun SettingsTab(modifier: Modifier, snackbar: SnackbarHostState, category: SettingsCategory, onCategory: (SettingsCategory) -> Unit) {
    val app = AirhandApp.instance
    val ctx = LocalContext.current
    val scope = rememberCoroutineScope()
    val s by app.settings.flow.collectAsState()
    val server by key(app.controller) { app.controller.server.collectAsState() }
    val devices by app.devices.flow.collectAsState()
    val host by HostState.flow.collectAsState()
    val paired = app.pairing.flow.collectAsState().value?.paired?.size ?: 0
    val crashes by CrashLog.summary.collectAsState()
    val update by app.updater.state.collectAsState()
    var language by rememberAppLanguage()
    var dialog by remember { mutableStateOf<String?>(null) }
    var editingServer by rememberSaveable { mutableStateOf<String?>(null) }
    val scroll = rememberSaveable(category, saver = androidx.compose.foundation.ScrollState.Saver) {
        androidx.compose.foundation.ScrollState(0)
    }
    Column(modifier) {
        SettingsTabs(category, onCategory)
        Column(Modifier.fillMaxWidth().verticalScroll(scroll).padding(bottom = 24.dp)) {
            when (category) {
                SettingsCategory.VIDEO -> {
                    Spacer(Modifier.height(20.dp))
                    QualityControls(
                        q = s.quality(),
                        preferred = Codec.fromWire(s.codec),
                        available = VideoDecoder.decodable,
                        onQuality = { q -> app.updateSettings { it.withQuality(q) } },
                        onCodec = { c -> app.updateSettings { it.copy(codec = c?.wire.orEmpty()) } },
                    )
                    SectionTitle(stringResource(R.string.cat_video))
                    Toggle(Icons.Outlined.Speed, stringResource(R.string.show_stats), stringResource(R.string.show_stats_desc), s.showStats) { v ->
                        app.updateSettings { it.copy(showStats = v) }
                    }
                    Toggle(Icons.Outlined.StayCurrentLandscape, stringResource(R.string.auto_rotate), stringResource(R.string.auto_rotate_desc), s.autoRotate) { v ->
                        app.updateSettings { it.copy(autoRotate = v) }
                    }
                    SectionTitle(stringResource(R.string.cat_audio))
                    Toggle(Icons.AutoMirrored.Outlined.VolumeUp, stringResource(R.string.play_audio), stringResource(R.string.play_audio_desc), s.audio) { v ->
                        app.updateSettings { it.copy(audio = v) }
                    }
                    Toggle(Icons.Outlined.Sync, stringResource(R.string.av_sync), stringResource(R.string.av_sync_desc), s.avSync) { v ->
                        app.updateSettings { it.copy(avSync = v) }
                    }
                }
                SettingsCategory.INPUT -> {
                    SectionTitle(stringResource(R.string.cat_mouse_touch))
                    Item(Icons.Outlined.Gesture, stringResource(R.string.touch_mode), touchModeName(s.touchMode)) { dialog = "mode" }
                    Toggle(Icons.Outlined.Mouse, stringResource(R.string.local_cursor), stringResource(R.string.local_cursor_desc), s.localCursor) { v ->
                        app.updateSettings { it.copy(localCursor = v) }
                    }
                    SectionTitle(stringResource(R.string.scroll_section_mouse))
                    Item(Icons.Outlined.Speed, stringResource(R.string.wheel_speed), stringResource(R.string.percent, s.wheelSpeed)) { dialog = "wheelSpeed" }
                    Item(Icons.Outlined.Mouse, stringResource(R.string.wheel_mode), wheelModeName(s.wheelMode)) { dialog = "wheelMode" }
                    Toggle(Icons.Outlined.Gesture, stringResource(R.string.smooth_wheel), stringResource(R.string.smooth_wheel_desc), s.smoothWheel) { v ->
                        app.updateSettings { it.copy(smoothWheel = v) }
                    }
                    Toggle(Icons.Outlined.SwapVert, stringResource(R.string.reverse_wheel), stringResource(R.string.reverse_wheel_desc), s.reverseWheel) { v ->
                        app.updateSettings { it.copy(reverseWheel = v) }
                    }
                    SectionTitle(stringResource(R.string.scroll_section_touch))
                    Item(Icons.Outlined.TouchApp, stringResource(R.string.touch_scroll_speed), stringResource(R.string.percent, s.touchScrollSpeed)) { dialog = "touchScrollSpeed" }
                    Toggle(Icons.Outlined.Gesture, stringResource(R.string.touch_scroll_fling), stringResource(R.string.touch_scroll_fling_desc), s.touchScrollFling) { v ->
                        app.updateSettings { it.copy(touchScrollFling = v) }
                    }
                    SectionTitle(stringResource(R.string.cat_keyboard))
                    Toggle(Icons.Outlined.Keyboard, stringResource(R.string.double_tap_keyboard), stringResource(R.string.double_tap_keyboard_desc), s.doubleTapKeyboard) { v ->
                        app.updateSettings { it.copy(doubleTapKeyboard = v) }
                    }
                    Toggle(Icons.Outlined.Navigation, stringResource(R.string.nav_keys), stringResource(R.string.nav_keys_desc), s.navKeys) { v ->
                        app.updateSettings { it.copy(navKeys = v) }
                    }
                    Text(
                        stringResource(R.string.on_screen_keys_game_note),
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.padding(start = 72.dp, end = 20.dp, top = 4.dp),
                    )
                }
                SettingsCategory.TERMINAL -> {
                    SectionTitle(stringResource(R.string.terminal))
                    Row(Modifier.padding(horizontal = 20.dp), verticalAlignment = Alignment.CenterVertically) {
                        Text(stringResource(R.string.terminal_font_size, s.terminalFont), modifier = Modifier.weight(1f))
                        fun resize(size: Int) {
                            app.updateSettings { it.copy(terminalFont = size) }
                            app.terminals.value.forEach { it.setFont(size) }
                        }
                        IconButton(enabled = s.terminalFont > Settings.TERMINAL_FONT_MIN, onClick = { resize(s.terminalFont - 1) }) {
                            Icon(Icons.Outlined.Remove, stringResource(R.string.terminal_font_smaller))
                        }
                        IconButton(enabled = s.terminalFont < Settings.TERMINAL_FONT_MAX, onClick = { resize(s.terminalFont + 1) }) {
                            Icon(Icons.Outlined.Add, stringResource(R.string.terminal_font_larger))
                        }
                    }
                    Surface(color = Color(0xFF0B0D14), shape = RoundedCornerShape(14.dp), modifier = Modifier.padding(horizontal = 16.dp).fillMaxWidth()) {
                        Text("~ $ echo Airhand\nAirhand\n~ $ ▎", Modifier.padding(16.dp), fontFamily = Mono, fontSize = s.terminalFont.sp,
                            lineHeight = (s.terminalFont * 1.25f).sp, color = Color(0xFFE3E6EF))
                    }
                    Toggle(Icons.Outlined.Keyboard, stringResource(R.string.terminal_auto_keyboard), stringResource(R.string.terminal_auto_keyboard_desc), s.terminalAutoKeyboard) { v ->
                        app.updateSettings { it.copy(terminalAutoKeyboard = v) }
                    }
                    Toggle(Icons.Outlined.Vibration, stringResource(R.string.terminal_haptics), stringResource(R.string.terminal_haptics_desc), s.terminalHaptics) { v ->
                        app.updateSettings { it.copy(terminalHaptics = v) }
                    }
                    SectionTitle(stringResource(R.string.menu_help))
                    Text(stringResource(R.string.terminal_help), Modifier.padding(horizontal = 20.dp), style = MaterialTheme.typography.bodyMedium)
                }
                SettingsCategory.NETWORK_DEVICE -> {
                    SectionTitle(stringResource(R.string.settings_server))
                    for (relay in s.servers) {
                        val selected = relay == s.selectedRelay
                        val label = if (relay.server == s.server) stringResource(R.string.server_primary) else relay.label
                        val detail = listOfNotNull(
                            relay.server.takeUnless { it == label },
                            if (selected) Messages.server(ctx, server) else null,
                            when {
                                relay.fingerprint.isNotBlank() -> "${stringResource(R.string.server_fingerprint)} · ${relay.fingerprint.take(16)}…"
                                relay.remembered != null -> stringResource(R.string.fingerprint_learned, "${relay.remembered.take(16)}…")
                                else -> stringResource(R.string.fingerprint_none)
                            },
                        ).joinToString("\n")
                        Item(Icons.Outlined.Dns, label, detail) { editingServer = relay.server }
                    }
                    if (s.relays.size < Relay.MAX_EXTRA) {
                        TextButton(onClick = { editingServer = "" }, modifier = Modifier.padding(horizontal = 16.dp)) {
                            Icon(Icons.Outlined.Add, null)
                            Text(stringResource(R.string.server_add))
                        }
                    }
                    Item(
                        Icons.Outlined.Key,
                        stringResource(R.string.server_token),
                        if (s.token.isNotBlank()) "••••••••" else stringResource(R.string.token_default),
                    ) { dialog = "token" }
                    Text(
                        stringResource(R.string.server_multi_hint),
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.padding(horizontal = 20.dp, vertical = 4.dp),
                    )

                    Item(Icons.Outlined.Speed, stringResource(R.string.route_preference), stringResource(Messages.routeName(s.route))) { dialog = "route" }
                    SectionTitle(stringResource(R.string.settings_this_device))
                    Item(Icons.Outlined.Smartphone, stringResource(R.string.device_name), app.settings.deviceName()) { dialog = "name" }
                    val saved = host.code ?: app.hostCodes.load()?.code?.toString()
                    Item(
                        Icons.Outlined.Refresh,
                        stringResource(R.string.share_new_code),
                        if (saved != null) stringResource(R.string.settings_current_code, Code.format(saved)) else stringResource(R.string.settings_no_code),
                        enabled = saved != null,
                    ) { dialog = "newCode" }
                    Item(
                        Icons.Outlined.VerifiedUser,
                        stringResource(R.string.settings_paired),
                        if (paired > 0) pluralStringResource(R.plurals.settings_paired_count, paired, paired) else stringResource(R.string.settings_paired_none),
                        enabled = paired > 0,
                    ) { dialog = "forgetPaired" }
                }
                SettingsCategory.ABOUT -> {
                    SectionTitle(stringResource(R.string.settings_general))
                    Item(Icons.Outlined.Language, stringResource(R.string.settings_language), languageName(language)) { dialog = "language" }
                    SectionTitle(stringResource(R.string.settings_data))
                    Item(
                        Icons.Outlined.DeleteSweep,
                        stringResource(R.string.clear_devices),
                        stringResource(R.string.clear_devices_desc, devices.size),
                        enabled = devices.isNotEmpty(),
                    ) { dialog = "clear" }
                    Text(
                        stringResource(R.string.data_note),
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.padding(start = 72.dp, end = 20.dp, top = 4.dp),
                    )

                    SectionTitle(stringResource(R.string.settings_about))
                    Item(Icons.Outlined.Info, stringResource(R.string.version), stringResource(R.string.version_value, BuildConfig.VERSION_NAME, Native.protocolVersion()))
                    Item(Icons.Outlined.Link, "GitHub", PROJECT_URL) { openProjectPage(ctx) }
                    if (app.updater.enabled) {
                        UpdateItems(update, s, onChannel = { dialog = "updateChannel" }, onProxy = { dialog = "updateProxy" }) { v ->
                            app.updateSettings { it.copy(checkUpdates = v) }
                        }
                    }
                    // 没崩溃过也要能打开：里面除了崩溃还有运行记录（文件互传、下载、连不上……），
                    // 以前这一项在没有崩溃时是灰的，出了问题根本拿不到日志
                    Item(
                        Icons.Outlined.BugReport,
                        stringResource(R.string.crash_log),
                        if (crashes.count == 0) {
                            stringResource(R.string.crash_log_none)
                        } else {
                            pluralStringResource(R.plurals.crash_log_count, crashes.count, crashes.count, Messages.ago(ctx, crashes.latest))
                        },
                        enabled = true,
                    ) { dialog = "crashLog" }
                }
            }
        }
    }

    editingServer?.let { address ->
        ServerDialog(s, address.takeIf { it.isNotEmpty() }, onDismiss = { editingServer = null })
    }
    when (dialog) {
        "route" -> ChoiceDialog(
            title = stringResource(R.string.route_preference),
            options = RoutePolicy.entries,
            selected = s.route,
            label = { policy ->
                Column {
                    Text(stringResource(Messages.routeName(policy)))
                    Text(stringResource(Messages.routeHint(policy)), style = MaterialTheme.typography.bodySmall)
                }
            },
            onDismiss = { dialog = null },
            onSelect = { policy ->
                dialog = null
                app.updateSettings { it.copy(route = policy) }
            },
        )
        "language" -> ChoiceDialog(
            title = stringResource(R.string.settings_language),
            options = AppLanguage.entries,
            selected = language,
            label = { Text(languageName(it)) },
            onDismiss = { dialog = null },
            onSelect = {
                dialog = null
                if (it != language) {
                    app.language = it
                    language = it
                }
            },
        )
        "token" -> EditTextDialog(
            title = stringResource(R.string.server_token),
            initial = s.token,
            supporting = stringResource(R.string.token_hint),
            singleLine = true,
            validate = { v ->
                val t = v.trim()
                if (t.isNotEmpty() && t.length !in 4..128) ctx.getString(R.string.token_invalid) else null
            },
            onDismiss = { dialog = null },
            onSave = { v ->
                dialog = null
                app.updateSettings { it.copy(token = v.trim()) }
            },
        )
        "name" -> EditTextDialog(
            title = stringResource(R.string.device_name),
            initial = s.deviceName,
            placeholder = app.settings.deviceName(),
            supporting = stringResource(R.string.device_name_hint),
            onDismiss = { dialog = null },
            onSave = { v ->
                dialog = null
                app.updateSettings { it.copy(deviceName = v.trim()) }
            },
        )
        "newCode" -> ConfirmDialog(
            title = stringResource(R.string.share_new_code_title),
            text = stringResource(R.string.share_new_code_text),
            confirm = stringResource(R.string.share_new_code),
            onDismiss = { dialog = null },
            onConfirm = {
                dialog = null
                if (host.running) {
                    HostService.newCode()
                } else {
                    // 没在共享：忘掉保存的控制码，下次共享时服务器分配新的（旧的绑定 180 天不用会被清理）；
                    // 配对也全部重来（和共享时更换控制码一样）：新的配对码，配对过的都忘掉
                    app.hostCodes.save(null)
                    app.pairing.save(null)
                    HostState.update { it.copy(code = null) }
                    scope.launch { snackbar.showSnackbar(ctx.getString(R.string.settings_code_reset)) }
                }
            },
        )
        "forgetPaired" -> ConfirmDialog(
            title = stringResource(R.string.share_forget_paired_title),
            text = stringResource(R.string.share_forget_paired_text),
            confirm = stringResource(R.string.forget),
            destructive = true,
            onDismiss = { dialog = null },
            onConfirm = {
                dialog = null
                app.forgetPaired()
            },
        )
        "mode" -> ChoiceDialog(
            title = stringResource(R.string.touch_mode),
            options = TouchMode.entries,
            selected = s.touchMode,
            label = { m ->
                Column {
                    Text(touchModeName(m))
                    Text(touchModeDesc(m), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            },
            onDismiss = { dialog = null },
            onSelect = { m ->
                dialog = null
                app.updateSettings { it.copy(touchMode = m) }
            },
        )
        "wheelSpeed" -> PercentSliderDialog(
            title = stringResource(R.string.wheel_speed),
            initial = s.wheelSpeed,
            min = Settings.WHEEL_SPEED_MIN,
            max = Settings.WHEEL_SPEED_MAX,
            step = Settings.WHEEL_SPEED_STEP,
            onDismiss = { dialog = null },
            onSave = { p ->
                dialog = null
                app.updateSettings { it.copy(wheelSpeed = p) }
            },
        )
        "wheelMode" -> ChoiceDialog(
            title = stringResource(R.string.wheel_mode),
            options = WheelMode.entries,
            selected = s.wheelMode,
            label = { m ->
                Column {
                    Text(wheelModeName(m))
                    Text(wheelModeDesc(m), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
            },
            onDismiss = { dialog = null },
            onSelect = { m ->
                dialog = null
                app.updateSettings { it.copy(wheelMode = m) }
            },
        )
        "touchScrollSpeed" -> PercentSliderDialog(
            title = stringResource(R.string.touch_scroll_speed),
            initial = s.touchScrollSpeed,
            min = Settings.TOUCH_SCROLL_MIN,
            max = Gestures.maxScrollPercent(LocalDensity.current.density, Settings.TOUCH_SCROLL_STEP),
            step = Settings.TOUCH_SCROLL_STEP,
            onDismiss = { dialog = null },
            onSave = { p ->
                dialog = null
                app.updateSettings { it.copy(touchScrollSpeed = p) }
            },
        )
        "updateProxy" -> UpdateProxyDialog(s.updateProxy) { dialog = null }
        "updateChannel" -> ChoiceDialog(
            title = stringResource(R.string.update_channel),
            options = UpdateChannel.entries,
            selected = s.updateChannel,
            label = { c ->
                Column {
                    Text(updateChannelName(c))
                    Text(
                        stringResource(if (c == UpdateChannel.STABLE) R.string.update_channel_stable_desc else R.string.update_channel_prerelease_desc),
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                }
            },
            onDismiss = { dialog = null },
            onSelect = { c ->
                dialog = null
                app.updateSettings { it.copy(updateChannel = c) }
            },
        )
        "crashLog" -> CrashLogDialog(
            onDismiss = { dialog = null },
            onCopy = { text ->
                dialog = null
                app.clipboard.write(text, "Airhand crash log")
                scope.launch { snackbar.showSnackbar(ctx.getString(R.string.copied)) }
            },
            onShare = { text ->
                dialog = null
                val send = Intent(Intent.ACTION_SEND)
                    .setType("text/plain")
                    .putExtra(Intent.EXTRA_SUBJECT, "Airhand crash log")
                    .putExtra(Intent.EXTRA_TEXT, text)
                runCatching { ctx.startActivity(Intent.createChooser(send, null)) }
            },
            onClear = {
                dialog = null
                scope.launch {
                    withContext(Dispatchers.IO) { CrashLog.clear() }
                    snackbar.showSnackbar(ctx.getString(R.string.crash_log_cleared))
                }
            },
        )
        "clear" -> ConfirmDialog(
            title = stringResource(R.string.clear_devices),
            text = stringResource(R.string.clear_devices_confirm),
            confirm = stringResource(R.string.clear),
            destructive = true,
            onDismiss = { dialog = null },
            onConfirm = {
                dialog = null
                app.devices.clear()
            },
        )
    }
}

@Composable
private fun SettingsTabs(category: SettingsCategory, onCategory: (SettingsCategory) -> Unit) {
    val labels = SettingsCategory.entries.map { stringResource(it.label) }
    val style = MaterialTheme.typography.labelLarge
    val measurer = rememberTextMeasurer()
    val tabs = @Composable {
        SettingsCategory.entries.forEach { page ->
            Tab(selected = page == category, onClick = { onCategory(page) }) {
                Text(labels[page.ordinal], Modifier.padding(vertical = 15.dp), style = style)
            }
        }
    }
    BoxWithConstraints(Modifier.fillMaxWidth()) {
        val widest = labels.maxOf { measurer.measure(it, style).size.width }
        if (widest + with(LocalDensity.current) { 8.dp.roundToPx() } > constraints.maxWidth / labels.size) {
            ScrollableTabRow(selectedTabIndex = category.ordinal, edgePadding = 0.dp, tabs = tabs)
        } else {
            TabRow(selectedTabIndex = category.ordinal, tabs = tabs)
        }
    }
}

/**
 * 崩溃日志：说明记了什么、内容预览（复制之前看得到里面有什么），复制 / 分享 / 清除。
 * 复制、分享的是全部（[CrashLog.export]，不超过 GitHub 一条评论的长度）
 */
@Composable
private fun CrashLogDialog(onDismiss: () -> Unit, onCopy: (String) -> Unit, onShare: (String) -> Unit, onClear: () -> Unit) {
    val text by produceState<String?>(null) { value = withContext(Dispatchers.IO) { CrashLog.export() } }
    val ready = !text.isNullOrEmpty()
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.crash_log)) },
        text = {
            Column {
                Text(stringResource(R.string.crash_log_text), style = MaterialTheme.typography.bodyMedium)
                Spacer(Modifier.height(12.dp))
                Surface(shape = RoundedCornerShape(8.dp), color = MaterialTheme.colorScheme.surfaceContainerHighest) {
                    Text(
                        text?.take(CRASH_PREVIEW_CHARS) ?: "…",
                        fontFamily = Mono,
                        fontSize = 11.sp,
                        lineHeight = 14.sp,
                        modifier = Modifier
                            .fillMaxWidth()
                            .heightIn(max = 220.dp)
                            .verticalScroll(rememberScrollState())
                            .padding(8.dp),
                    )
                }
            }
        },
        confirmButton = {
            Row {
                TextButton(onClick = { text?.let(onShare) }, enabled = ready) { Text(stringResource(R.string.share)) }
                TextButton(onClick = { text?.let(onCopy) }, enabled = ready) { Text(stringResource(R.string.copy)) }
            }
        },
        dismissButton = {
            TextButton(onClick = onClear) { Text(stringResource(R.string.clear), color = MaterialTheme.colorScheme.error) }
        },
    )
}

/**
 * 自动更新（关于页里，见 core/Update.kt）：现在怎么样（点一下检查 / 更新 / 重试 / 继续安装）、更新说明、更新通道、自动检查
 */
@Composable
private fun UpdateItems(
    state: UpdateState,
    settings: Settings,
    onChannel: () -> Unit,
    onProxy: () -> Unit,
    onAuto: (Boolean) -> Unit,
) {
    val ctx = LocalContext.current
    val updater = AirhandApp.instance.updater
    val release = state.release
    val manual = !updater.canInstall || (state is UpdateState.Failed && state.problem == UpdateProblem.Conflict)
    val title = when {
        state is UpdateState.Installing -> stringResource(R.string.update_continue)
        state is UpdateState.Downloading -> stringResource(R.string.update_title)
        release != null && manual -> stringResource(R.string.update_download, release.version)
        release != null -> stringResource(R.string.update_install, release.version)
        else -> stringResource(R.string.update_check)
    }
    val retry = stringResource(R.string.update_retry)
    val status = Messages.update(ctx, state) + if (state is UpdateState.Failed) " · $retry" else ""
    Item(
        Icons.Outlined.SystemUpdate,
        title,
        status,
        enabled = state !is UpdateState.Checking && state !is UpdateState.Downloading,
        warn = state is UpdateState.Failed,
    ) {
        if (release != null || state is UpdateState.Installing) updater.install(ctx) else updater.check()
    }
    if (release != null) {
        Item(Icons.Outlined.Description, stringResource(R.string.update_notes), stringResource(R.string.update_notes_desc)) { updater.openPage(ctx) }
    }
    val editable = state !is UpdateState.Downloading && state !is UpdateState.Installing
    Item(Icons.Outlined.NewReleases, stringResource(R.string.update_channel), updateChannelName(settings.updateChannel), enabled = editable, onClick = onChannel)
    if (updater.supportsProxy) {
        Item(Icons.Outlined.Speed, stringResource(R.string.update_proxy), updateProxyName(settings.updateProxy), enabled = editable, onClick = onProxy)
    }
    Toggle(Icons.Outlined.Update, stringResource(R.string.update_auto), stringResource(R.string.update_auto_desc), settings.checkUpdates, onAuto)
    val note = when {
        !updater.canInstall -> R.string.update_debug_note
        release != null -> R.string.update_restart_note
        else -> null
    }
    if (note != null) {
        Text(
            stringResource(note),
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.padding(start = 72.dp, end = 20.dp, top = 4.dp),
        )
    }
}

@Composable
fun updateChannelName(c: UpdateChannel): String = stringResource(
    when (c) {
        UpdateChannel.STABLE -> R.string.update_channel_stable
        UpdateChannel.PRERELEASE -> R.string.update_channel_prerelease
    },
)

/** 预览只显示开头这么多（长文本放进 Text 里会卡），复制、分享的是全部 */
private const val CRASH_PREVIEW_CHARS = 8_000

fun validServer(v: String) = Relay.validAddress(v)

@Composable
private fun ServerDialog(settings: Settings, original: String?, onDismiss: () -> Unit) {
    val app = AirhandApp.instance
    val old = original?.let { settings.relay(it) }
    val primary = original == settings.server
    var address by rememberSaveable { mutableStateOf(original.orEmpty()) }
    var name by rememberSaveable { mutableStateOf(old?.name.orEmpty()) }
    var fp by rememberSaveable { mutableStateOf(old?.fingerprint.orEmpty()) }
    var forget by rememberSaveable { mutableStateOf(false) }
    var removing by rememberSaveable { mutableStateOf(false) }
    val addressError = when {
        !validServer(address) -> R.string.server_address_invalid
        settings.servers.any { it.server != original && it.server.equals(address.trim(), true) } -> R.string.server_duplicate
        else -> null
    }
    val badFp = Relay.normalizeFp(fp) == null
    val inUse = original != null && (app.serverInUse(original) || primary && HostState.value.running)
    val onlyRename = old != null && name.trim() != old.name && address == original && fp == old.fingerprint && !forget
    if (removing && original != null && !primary) {
        ConfirmDialog(
            title = stringResource(R.string.server_remove),
            text = stringResource(R.string.server_remove_text, original),
            confirm = stringResource(R.string.server_remove),
            destructive = true,
            onDismiss = { removing = false },
            onConfirm = {
                if (!app.serverInUse(original)) app.updateSettings { it.withoutRelay(original) }
                onDismiss()
            },
        )
        return
    }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(when {
            primary -> R.string.server_primary
            old == null -> R.string.server_add
            else -> R.string.server_edit
        })) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                if (inUse) Text(stringResource(R.string.server_in_use), color = MaterialTheme.colorScheme.primary)
                if (!primary) OutlinedTextField(
                    name, { name = it.filterNot(Char::isISOControl).take(Relay.MAX_NAME) },
                    label = { Text(stringResource(R.string.server_name)) }, singleLine = true,
                )
                OutlinedTextField(
                    address, { address = it }, label = { Text(stringResource(R.string.server_address)) },
                    placeholder = { Text("relay.example.com:4433") }, singleLine = true,
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri),
                    readOnly = inUse, isError = addressError != null && address.isNotEmpty(),
                    supportingText = { Text(stringResource(addressError?.takeIf { address.isNotEmpty() } ?: R.string.server_address_hint)) },
                )
                OutlinedTextField(
                    fp, { fp = it }, label = { Text(stringResource(R.string.server_fingerprint)) },
                    readOnly = inUse, isError = badFp, maxLines = 4,
                    supportingText = { Text(stringResource(if (badFp) R.string.fingerprint_invalid else R.string.fingerprint_hint)) },
                )
                if (old?.remembered != null && address.trim().equals(original, true) && fp.isBlank()) {
                    Text(stringResource(R.string.fingerprint_learned, old.remembered), style = MaterialTheme.typography.bodySmall)
                    Row(Modifier.toggleable(forget, enabled = !inUse, role = Role.Checkbox) { forget = it },
                        verticalAlignment = Alignment.CenterVertically) {
                        Checkbox(forget, onCheckedChange = null, enabled = !inUse)
                        Text(stringResource(R.string.server_forget), Modifier.padding(10.dp))
                    }
                }
                if (old != null && !primary) TextButton(onClick = { removing = true }, enabled = !inUse) {
                    Text(stringResource(R.string.server_remove), color = if (inUse) Color.Unspecified else MaterialTheme.colorScheme.error)
                }
            }
        },
        confirmButton = {
            TextButton(
                enabled = addressError == null && !badFp && (!inUse || onlyRename),
                onClick = {
                    app.updateSettings { it.withRelay(original, address, fp, name, forget) }
                    onDismiss()
                },
            ) { Text(stringResource(R.string.save)) }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.cancel)) } },
    )
}

@Composable
private fun Item(
    icon: ImageVector,
    title: String,
    value: String,
    enabled: Boolean = true,
    warn: Boolean = false,
    onClick: (() -> Unit)? = null,
) {
    ListItem(
        headlineContent = { Text(title) },
        supportingContent = { Text(value, color = if (warn) Brand.warn else Color.Unspecified, maxLines = 3) },
        leadingContent = { Icon(icon, null) },
        trailingContent = if (onClick != null && enabled) {
            { Icon(Icons.AutoMirrored.Outlined.KeyboardArrowRight, null, tint = MaterialTheme.colorScheme.onSurfaceVariant) }
        } else null,
        colors = ListItemDefaults.colors(containerColor = Color.Transparent),
        modifier = Modifier
            .fillMaxWidth()
            .then(if (onClick != null && enabled) Modifier.clickable(onClick = onClick) else Modifier)
            .padding(horizontal = 4.dp),
    )
}

@Composable
internal fun Toggle(icon: ImageVector, title: String, desc: String, value: Boolean, onChange: (Boolean) -> Unit) {
    SettingRow(
        icon, title, desc,
        modifier = Modifier.toggleable(value, role = Role.Switch, onValueChange = onChange),
    ) {
        Switch(checked = value, onCheckedChange = null)
    }
}

/** 开关和权限按钮只占标题行，说明可用到右边缘，不被挤成一窄列。 */
@Composable
internal fun SettingRow(
    icon: ImageVector,
    title: String,
    desc: String,
    modifier: Modifier = Modifier,
    problem: String? = null,
    trailing: @Composable () -> Unit,
) {
    val colors = MaterialTheme.colorScheme
    Column(
        modifier.fillMaxWidth().padding(horizontal = 20.dp, vertical = 12.dp),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        BoxWithConstraints(Modifier.fillMaxWidth()) {
            val showIcon = maxWidth >= 200.dp * LocalDensity.current.fontScale
            Row(verticalAlignment = Alignment.CenterVertically) {
                if (showIcon) {
                    Icon(icon, null, tint = colors.onSurfaceVariant)
                    Spacer(Modifier.width(16.dp))
                }
                Text(title, Modifier.weight(1f).padding(end = 12.dp), style = MaterialTheme.typography.titleMedium)
                trailing()
            }
        }
        Text(desc, style = MaterialTheme.typography.bodyMedium, color = colors.onSurfaceVariant)
        problem?.let { Text(it, style = MaterialTheme.typography.bodySmall, color = Brand.warn) }
    }
}

@Composable
fun touchModeName(m: TouchMode): String = stringResource(
    when (m) {
        TouchMode.AUTO -> R.string.mode_auto
        TouchMode.TRACKPAD -> R.string.mode_trackpad
        TouchMode.TOUCH -> R.string.mode_touch
    },
)

@Composable
fun touchModeDesc(m: TouchMode): String = stringResource(
    when (m) {
        TouchMode.AUTO -> R.string.mode_auto_desc
        TouchMode.TRACKPAD -> R.string.mode_trackpad_desc
        TouchMode.TOUCH -> R.string.mode_touch_desc
    },
)

@Composable
fun wheelModeName(m: WheelMode): String = stringResource(
    when (m) {
        WheelMode.ADAPTIVE -> R.string.wheel_mode_adaptive
        WheelMode.LINEAR -> R.string.wheel_mode_linear
    },
)

@Composable
fun wheelModeDesc(m: WheelMode): String = stringResource(
    when (m) {
        WheelMode.ADAPTIVE -> R.string.wheel_mode_adaptive_desc
        WheelMode.LINEAR -> R.string.wheel_mode_linear_desc
    },
)

/** 百分比设置（[min]..[max]，按 [step] 取整）：拖动滑块，保存时才写进设置 */
@Composable
private fun PercentSliderDialog(
    title: String,
    initial: Int,
    min: Int,
    max: Int,
    step: Int,
    onDismiss: () -> Unit,
    onSave: (Int) -> Unit,
) {
    var value by remember(initial, min, max) { mutableIntStateOf(initial.coerceIn(min, max)) }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(title) },
        text = {
            Column {
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.SpaceBetween, verticalAlignment = Alignment.CenterVertically) {
                    Text(stringResource(R.string.percent, min), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    Text(stringResource(R.string.percent, value), style = MaterialTheme.typography.titleMedium, color = MaterialTheme.colorScheme.primary)
                    Text(stringResource(R.string.percent, max), style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
                }
                Spacer(Modifier.height(4.dp))
                Slider(
                    value = value.toFloat(),
                    onValueChange = { value = snapPercent(it, min, max, step) },
                    valueRange = min.toFloat()..max.toFloat(),
                )
            }
        },
        confirmButton = { TextButton(onClick = { onSave(value) }) { Text(stringResource(R.string.save)) } },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.cancel)) } },
    )
}
