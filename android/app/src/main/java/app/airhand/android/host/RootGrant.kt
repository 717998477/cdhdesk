package app.airhand.android.host

import android.app.AppOpsManager
import android.content.Context
import android.os.Build
import android.os.Process
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch

/**
 * 有 Root 的手机：启动/开始共享前用 su 自动把这台手机 Airhand 需要的权限一次授好，
 * 尤其是 PROJECT_MEDIA（跳过每次录屏确认框），以及通知、录音、所有文件、无障碍、电池优化。
 * 没有 Root 或用户拒绝了 su 时保持原样，走系统手动授权流程。
 */
object RootGrant {
    enum class Status { CHECKING, GRANTED, UNAVAILABLE, FAILED }

    private val _status = MutableStateFlow(Status.CHECKING)
    val status: StateFlow<Status> = _status.asStateFlow()

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    fun ensureAsync(context: Context) {
        val app = context.applicationContext
        scope.launch { ensure(app) }
    }

    /** 可在任意线程调用；阻塞执行 su，完成后返回是否已通过 Root 授权。 */
    @Synchronized
    fun ensure(context: Context): Boolean {
        val app = context.applicationContext
        if (_status.value == Status.GRANTED && projectionAllowed(app)) return true
        _status.value = Status.CHECKING
        if (!hasRoot(app)) {
            _status.value = Status.UNAVAILABLE
            return false
        }
        val ok = runCatching { runRoot(grantScript(app)) && projectionAllowed(app) }.getOrDefault(false)
        _status.value = if (ok) Status.GRANTED else Status.FAILED
        return ok
    }

    private fun projectionAllowed(context: Context): Boolean = runCatching {
        val ops = context.getSystemService(Context.APP_OPS_SERVICE) as AppOpsManager
        val mode = ops.checkOpNoThrow("android:project_media", Process.myUid(), context.packageName)
        mode == AppOpsManager.MODE_ALLOWED
    }.getOrDefault(false)

    private fun hasRoot(context: Context): Boolean = runRoot("id")

    private fun runRoot(script: String): Boolean {
        var proc: java.lang.Process? = null
        return try {
            val p = ProcessBuilder("su", "-c", script).redirectErrorStream(true).start()
            proc = p
            // 第一次请求 Root 时系统/授权管理会弹确认，给足时间；普通手机没有 su 会很快抛异常。
            // 不用 waitFor(timeout)（Android 8 才支持），轮询 exitValue 兼容 Android 7 起。
            val deadline = System.currentTimeMillis() + 20_000
            while (runCatching { p.exitValue() }.isFailure) {
                if (System.currentTimeMillis() >= deadline) return false
                Thread.sleep(50)
            }
            p.exitValue() == 0
        } catch (_: Throwable) {
            false
        } finally {
            runCatching { proc?.destroy() }
        }
    }

    private fun grantScript(context: Context): String {
        val pkg = context.packageName
        val comp = "$pkg/app.airhand.android.host.InputService"
        return """
            pm grant $pkg android.permission.POST_NOTIFICATIONS 2>/dev/null
            pm grant $pkg android.permission.RECORD_AUDIO 2>/dev/null
            pm grant $pkg android.permission.READ_EXTERNAL_STORAGE 2>/dev/null
            pm grant $pkg android.permission.WRITE_EXTERNAL_STORAGE 2>/dev/null
            appops set $pkg PROJECT_MEDIA allow
            appops set --uid $pkg PROJECT_MEDIA allow
            appops set $pkg MANAGE_EXTERNAL_STORAGE allow
            appops set --uid $pkg MANAGE_EXTERNAL_STORAGE allow
            appops set $pkg SYSTEM_ALERT_WINDOW allow 2>/dev/null
            appops set $pkg ACCESS_ACCESSIBILITY allow 2>/dev/null
            appops set --uid $pkg ACCESS_ACCESSIBILITY allow 2>/dev/null
            appops set $pkg RUN_ANY_IN_BACKGROUND allow 2>/dev/null
            cur=${'$'}(settings get secure enabled_accessibility_services)
            if [ -z "${'$'}cur" ] || [ "${'$'}cur" = "null" ]; then
              settings put secure enabled_accessibility_services "$comp"
            else
              case "${'$'}cur" in
                *"$comp"*) ;;
                *) settings put secure enabled_accessibility_services "${'$'}cur:$comp" ;;
              esac
            fi
            settings put secure accessibility_enabled 1
            dumpsys deviceidle whitelist +$pkg >/dev/null 2>&1
            appops write-settings
            true
        """.trimIndent()
    }
}
