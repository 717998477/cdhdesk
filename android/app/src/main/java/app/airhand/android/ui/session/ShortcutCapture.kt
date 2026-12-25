package app.airhand.android.ui.session

import android.app.Activity
import android.hardware.input.InputManager
import android.os.Build
import android.view.KeyEvent
import android.widget.Toast
import androidx.annotation.ChecksSdkIntAtLeast
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.LifecycleResumeEffect
import app.airhand.android.R
import app.airhand.android.controller.RemoteSession
import app.airhand.android.controller.ShortcutService
import app.airhand.android.core.ExtensionState
import app.airhand.android.data.ShortcutDefaults
import app.airhand.android.ui.ToggleRow
import app.airhand.android.ui.phone.AccessibilityGuide

// Android 16 的 36.0 和 36.1 有相同的 SDK_INT；更早的系统连 SDK_INT_FULL 都没有。
@ChecksSdkIntAtLeast(api = Build.VERSION_CODES_FULL.BAKLAVA_1)
private fun windowCaptureAvailable() = Build.VERSION.SDK_INT >= Build.VERSION_CODES.BAKLAVA &&
    Build.VERSION.SDK_INT_FULL >= Build.VERSION_CODES_FULL.BAKLAVA_1

@Composable
internal fun ShortcutCaptureRow(session: RemoteSession) {
    val enabled by session.captureShortcuts.collectAsState()
    val service by ShortcutService.connected.collectAsState()
    val ready = windowCaptureAvailable() || service != null
    var guide by remember { mutableStateOf(false) }
    // 仅在从本页主动前往设置、且本页仍开着时，授权成功后替用户完成刚才的操作。
    var pending by remember { mutableStateOf(false) }
    LaunchedEffect(ready, pending) {
        if (ready && pending && !session.viewOnly) {
            pending = false
            session.captureShortcuts.value = true
        }
    }
    ToggleRow(
        title = stringResource(R.string.capture_shortcuts),
        desc = stringResource(if (ready) R.string.capture_shortcuts_desc else R.string.capture_shortcuts_setup),
        checked = enabled && ready,
    ) { on ->
        pending = false
        if (on && !ready) guide = true else session.captureShortcuts.value = on
    }
    if (guide) {
        AccessibilityGuide(
            title = stringResource(R.string.capture_shortcuts),
            steps = stringResource(R.string.shortcut_service_steps, stringResource(R.string.shortcut_service_label)),
            onDismiss = { guide = false },
            onOpenSettings = { pending = true },
        )
    }
}

/** 只在可以操作远程画面时调用。生命周期和窗口焦点都需要：分屏、通知栏、打开对话框不一定会暂停 Activity。 */
@Composable
internal fun CaptureSystemShortcuts(session: RemoteSession, view: RemoteView) {
    val enabled by session.captureShortcuts.collectAsState()
    if (!enabled) return
    val service = if (windowCaptureAvailable()) null else ShortcutService.connected.collectAsState().value
    LifecycleResumeEffect(view, service) {
        view.shortcutCapture = ShortcutCapture(session, view, service)
        onPauseOrDispose { view.shortcutCapture = null }
    }
}

internal class ShortcutCapture(
    private val session: RemoteSession,
    private val view: RemoteView,
    private val service: ShortcutService?,
) : ShortcutService.Target, InputManager.InputDeviceListener {
    private val input = view.context.getSystemService(InputManager::class.java)
    var active = false
        private set

    /** 事件可能比下一次重组先到，交给键盘前再核对当前会话。 */
    private fun allowed(): Boolean {
        if (!session.captureShortcuts.value || session.viewOnly || session.phase.value != RemoteSession.Phase.Live ||
            session.videoSize.value == null || !ShortcutDefaults.supports(session.os)) return false
        return when (session.mode) {
            RemoteSession.Mode.CONTROL -> true
            RemoteSession.Mode.EXTENSION -> session.extensionDisplay.value?.state == ExtensionState.ON
            RemoteSession.Mode.VIEW_ONLY, RemoteSession.Mode.TV -> false
        }
    }

    fun focus(focused: Boolean) {
        val want = focused && allowed()
        if (active == want) return
        if (windowCaptureAvailable()) {
            // 按键仍走窗口原有的输入法 / 手柄 / 外接键盘分发路径，不再让服务处理一次。
            val window = (view.context as Activity).window
            window.attributes = window.attributes.apply { setKeyboardCaptureEnabled(want) }
            if (!want) release()
        } else if (!want) {
            service?.stop(this)
        } else if (service?.start(this) != true) {
            session.captureShortcuts.value = false
            Toast.makeText(view.context, R.string.capture_shortcuts_unavailable, Toast.LENGTH_LONG).show()
            return
        }
        active = want
        if (want) input?.registerInputDeviceListener(this, null) else input?.unregisterInputDeviceListener(this)
    }

    override fun forward(event: KeyEvent) = active && allowed() && view.beforeIme(event)

    override fun release() = view.releaseHardwareKeys()

    override fun onInputDeviceAdded(deviceId: Int) {}
    override fun onInputDeviceChanged(deviceId: Int) {}

    override fun onInputDeviceRemoved(deviceId: Int) {
        if (active) view.releaseHardwareKeys(deviceId)
    }
}
