package app.airhand.android.ui

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.media.projection.MediaProjectionManager
import android.Manifest
import android.os.Build
import android.os.Bundle
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.enableEdgeToEdge
import androidx.compose.foundation.layout.padding
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Devices
import androidx.compose.material.icons.automirrored.filled.ScreenShare
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material.icons.outlined.Devices
import androidx.compose.material.icons.automirrored.outlined.ScreenShare
import androidx.compose.material.icons.outlined.Settings
import androidx.compose.material3.Badge
import androidx.compose.material3.BadgedBox
import androidx.compose.material3.Icon
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarDuration
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.SnackbarResult
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import app.airhand.android.AirhandApp
import app.airhand.android.R
import app.airhand.android.controller.ControllerService
import app.airhand.android.controller.RemoteSession
import app.airhand.android.core.CrashLog
import app.airhand.android.core.UpdateState
import app.airhand.android.host.HostService
import app.airhand.android.host.HostState
import app.airhand.android.host.RootGrant
import app.airhand.android.ui.phone.ConnectTab
import app.airhand.android.ui.phone.SettingsCategory
import app.airhand.android.ui.phone.SettingsTab
import app.airhand.android.ui.phone.ShareTab
import app.airhand.android.ui.session.SessionActivity
import app.airhand.android.ui.terminal.TerminalActivity
import app.airhand.android.ui.theme.AirhandTheme
import app.airhand.android.ui.tv.TvActivity
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.withContext

/**
 * 手机 / 平板的主界面：三个页签
 *
 * * **远程**：输入控制码连接别的设备，下面是连接过的设备，点一下就连；
 * * **共享本机**：让别人看 / 操作这台手机（控制码、谁在看、权限）；
 * * **设置**：服务器、本机名称、默认画质和操作方式等。
 *
 * 从电视的桌面打开（或者在电视上点了手机图标）时转到 [TvActivity]。
 */
class MainActivity : AirhandActivity() {
    private val tab = mutableIntStateOf(TAB_CONNECT)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        if (AirhandApp.isTv(this)) {
            startActivity(Intent(this, TvActivity::class.java))
            finish()
            return
        }
        intent?.let {
            tab.intValue = savedInstanceState?.getInt(EXTRA_TAB) ?: it.getIntExtra(EXTRA_TAB, tab.intValue)
            // 从"有人想连这台"的通知点进来，或开机自动共享：直接把共享打开
            if (it.action == ACTION_SHARE_REQUEST || it.action == ACTION_AUTO_SHARE) {
                if (it.action == ACTION_AUTO_SHARE) tab.intValue = TAB_SHARE
                (application as AirhandApp).account.askToShare()
            }
        }
        enableEdgeToEdge()
        // 控制端常驻：锁屏 / 切后台时保持与服务器的连接
        ControllerService.start(this)
        setContent {
            AirhandTheme {
                PhoneHome(tab.intValue) { tab.intValue = it }
            }
        }
    }

    override fun onSaveInstanceState(outState: Bundle) {
        outState.putInt(EXTRA_TAB, tab.intValue)
        super.onSaveInstanceState(outState)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        if (intent.hasExtra(EXTRA_TAB)) tab.intValue = intent.getIntExtra(EXTRA_TAB, TAB_CONNECT)
        if (intent.action == ACTION_SHARE_REQUEST || intent.action == ACTION_AUTO_SHARE) {
            setIntent(intent)
            if (intent.action == ACTION_AUTO_SHARE) tab.intValue = TAB_SHARE
            (application as AirhandApp).account.askToShare()
        }
    }

    companion object {
        const val EXTRA_TAB = "tab"
        const val TAB_CONNECT = 0
        const val TAB_SHARE = 1
        const val TAB_SETTINGS = 2
        /** 通知里"有人在等你连"点进来时带的 action */
        const val ACTION_SHARE_REQUEST = "app.airhand.android.SHARE_REQUEST"
        /** 开机自动打开并开始共享屏幕 */
        const val ACTION_AUTO_SHARE = "app.airhand.android.AUTO_SHARE"
    }
}

@Composable
private fun PhoneHome(tab: Int, onTab: (Int) -> Unit) {
    val app = AirhandApp.instance
    val ctx = LocalContext.current
    val snackbar = remember { SnackbarHostState() }
    val host by HostState.flow.collectAsState()
    val pendingShare by app.account.pendingShare.collectAsState()
    val session by app.session.collectAsState()
    val terminal by app.terminal.collectAsState()
    var category by rememberSaveable { mutableStateOf(SettingsCategory.VIDEO) }

    // 同账号的另一台在列表里点了这台："请打开共享"。系统录屏确认框只能由用户点，
    // 所以这里直接把那个确认框弹出来，点一下"开始共享"对方就接上。
    val projection = rememberLauncherForActivityResult(ActivityResultContracts.StartActivityForResult()) { r ->
        val data = r.data
        if (r.resultCode == Activity.RESULT_OK && data != null) {
            HostService.start(ctx, r.resultCode, data)
        } else if (pendingShare > 0L) {
            app.account.sharedHandled()
        }
    }
    fun askProjection() {
        val mpm = ctx.getSystemService(Context.MEDIA_PROJECTION_SERVICE) as MediaProjectionManager
        projection.launch(mpm.createScreenCaptureIntent())
    }
    // 通知和录音权限先问一下（声音共享要录音），不管给不给都接着弹录屏确认
    val runtime = rememberLauncherForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) {
        askProjection()
    }
    LaunchedEffect(pendingShare) {
        if (pendingShare <= 0L) return@LaunchedEffect
        if (HostState.value.running) {
            // 已经开着共享了，对方那边会自己连上来
            app.account.sharedHandled()
            return@LaunchedEffect
        }
        onTab(MainActivity.TAB_SHARE)
        // 有 Root 的手机先把权限自动授好；没有 Root 保持原来的系统权限弹窗
        withContext(Dispatchers.IO) { RootGrant.ensure(ctx) }
        val needed = buildList {
            if (Build.VERSION.SDK_INT >= 33 &&
                ctx.checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {
                add(Manifest.permission.POST_NOTIFICATIONS)
            }
            if (Build.VERSION.SDK_INT >= 29 &&
                ctx.checkSelfPermission(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
                add(Manifest.permission.RECORD_AUDIO)
            }
        }
        if (needed.isEmpty()) askProjection() else runtime.launch(needed.toTypedArray())
    }

    // 连上了（或者在等对方上线时对方上线了）：打开远程画面
    LaunchedEffect(session) {
        val s = session ?: return@LaunchedEffect
        var opened = false
        s.phase.collect { p ->
            if (p is RemoteSession.Phase.Live && !opened && s.server == app.controller.address) {
                opened = true
                ctx.startActivity(Intent(ctx, SessionActivity::class.java))
            }
        }
    }

    // 远程终端也一样：连上了（或者等的电脑上线了）打开终端界面
    LaunchedEffect(terminal) {
        val s = terminal ?: return@LaunchedEffect
        s.phase.collect { p ->
            if (p is RemoteSession.Phase.Live && !s.presented && app.terminal.value === s && s.server == app.controller.address) {
                s.presented = true
                ctx.startActivity(Intent(ctx, TerminalActivity::class.java))
            }
        }
    }

    // 自动检查更新（打开了的话，最多 6 小时一次）。自动检查找到了新版本：提示一次，点"更新"就下载安装
    LaunchedEffect(Unit) {
        app.updater.autoCheck()
        app.updater.state.collect { st ->
            if (st is UpdateState.Available && app.updater.announce(st.release)) {
                val r = snackbar.showSnackbar(
                    ctx.getString(R.string.update_found, st.release.version),
                    ctx.getString(R.string.update_now),
                    withDismissAction = true,
                    duration = SnackbarDuration.Long,
                )
                if (r == SnackbarResult.ActionPerformed) app.updater.install(ctx)
            }
        }
    }

    // 之前意外退出过（闪退、无响应、正在用的时候被系统杀掉，见 CrashLog）：提示一次，可以去设置里复制崩溃日志反馈
    LaunchedEffect(Unit) {
        CrashLog.unseen.first { it }
        withContext(Dispatchers.IO) { CrashLog.markSeen() }
        val r = snackbar.showSnackbar(
            ctx.getString(R.string.crash_log_notice),
            ctx.getString(R.string.crash_log_view),
            withDismissAction = true,
            duration = SnackbarDuration.Long,
        )
        if (r == SnackbarResult.ActionPerformed) {
            category = SettingsCategory.ABOUT
            onTab(MainActivity.TAB_SETTINGS)
        }
    }

    Scaffold(
        snackbarHost = { SnackbarHost(snackbar) },
        bottomBar = {
            NavigationBar {
                NavigationBarItem(
                    selected = tab == MainActivity.TAB_CONNECT,
                    onClick = { onTab(MainActivity.TAB_CONNECT) },
                    icon = { Icon(if (tab == 0) Icons.Filled.Devices else Icons.Outlined.Devices, null) },
                    label = { Text(stringResource(R.string.tab_connect)) },
                )
                NavigationBarItem(
                    selected = tab == MainActivity.TAB_SHARE,
                    onClick = { onTab(MainActivity.TAB_SHARE) },
                    icon = {
                        BadgedBox(badge = { if (host.running) Badge() }) {
                            @Suppress("DEPRECATION")
                            Icon(if (tab == 1) Icons.AutoMirrored.Filled.ScreenShare else Icons.AutoMirrored.Outlined.ScreenShare, null)
                        }
                    },
                    label = { Text(stringResource(R.string.tab_share)) },
                )
                NavigationBarItem(
                    selected = tab == MainActivity.TAB_SETTINGS,
                    onClick = { onTab(MainActivity.TAB_SETTINGS) },
                    icon = { Icon(if (tab == 2) Icons.Filled.Settings else Icons.Outlined.Settings, null) },
                    label = { Text(stringResource(R.string.tab_settings)) },
                )
            }
        },
    ) { padding ->
        val m = Modifier.padding(padding)
        when (tab) {
            MainActivity.TAB_SHARE -> ShareTab(m, snackbar)
            MainActivity.TAB_SETTINGS -> SettingsTab(m, snackbar, category) { category = it }
            else -> ConnectTab(m, snackbar, onOpenSettings = {
                category = SettingsCategory.NETWORK_DEVICE
                onTab(MainActivity.TAB_SETTINGS)
            })
        }
    }
}
