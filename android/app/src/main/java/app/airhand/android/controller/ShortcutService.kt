package app.airhand.android.controller

import android.accessibilityservice.AccessibilityService
import android.accessibilityservice.AccessibilityServiceInfo.FLAG_REQUEST_FILTER_KEY_EVENTS
import android.content.Intent
import android.os.SystemClock
import android.view.InputDevice
import android.view.KeyEvent
import android.view.accessibility.AccessibilityEvent
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow

/**
 * 没有窗口键盘捕获 API 的系统。与被控端的 InputService 无关：不读界面、不注入输入。
 * 系统设置里的开关只允许服务连接。只有前台的远程画面主动接管时才向系统请求过滤按键。
 * 服务回调和画面的注册、注销都在主线程。
 */
class ShortcutService : AccessibilityService() {
    internal interface Target {
        fun forward(event: KeyEvent): Boolean
        fun release()
    }

    private var target: Target? = null
    private var since = 0L

    override fun onServiceConnected() {
        super.onServiceConnected()
        filter(false)
        current.value = this
    }

    internal fun start(receiver: Target): Boolean {
        if (current.value !== this || !filter(true)) return false
        reset()
        since = SystemClock.uptimeMillis()
        target = receiver
        return true
    }

    internal fun stop(receiver: Target) {
        if (target !== receiver) return
        reset()
        filter(false)
    }

    private fun filter(on: Boolean): Boolean {
        return try {
            val info = serviceInfo ?: return false
            val flag = FLAG_REQUEST_FILTER_KEY_EVENTS
            val flags = if (on) info.flags or flag else info.flags and flag.inv()
            if (flags != info.flags) serviceInfo = info.apply { this.flags = flags }
            true
        } catch (_: RuntimeException) {
            // 用户正在关闭服务，系统连接可能已经断开。
            false
        }
    }

    override fun onKeyEvent(event: KeyEvent): Boolean {
        val receiver = target ?: return false
        if (event.eventTime < since || !event.isFromSource(InputDevice.SOURCE_KEYBOARD) ||
            event.flags and KeyEvent.FLAG_SOFT_KEYBOARD != 0 || event.device?.isVirtual != false) return false
        return receiver.forward(event)
    }

    override fun onAccessibilityEvent(event: AccessibilityEvent?) {}

    override fun onInterrupt() { target?.release() }

    private fun reset() {
        target?.release()
        target = null
    }

    private fun disconnect() {
        reset()
        current.compareAndSet(this, null)
    }

    override fun onUnbind(intent: Intent?): Boolean {
        disconnect()
        return super.onUnbind(intent)
    }

    override fun onDestroy() {
        disconnect()
        super.onDestroy()
    }

    companion object {
        private val current = MutableStateFlow<ShortcutService?>(null)
        internal val connected = current.asStateFlow()
    }
}
