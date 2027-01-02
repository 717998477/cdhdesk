package app.airhand.android

import android.Manifest
import android.app.Activity
import android.content.Context
import android.content.pm.PackageManager
import android.media.projection.MediaProjectionManager
import android.os.Build
import android.os.Bundle
import androidx.activity.result.contract.ActivityResultContracts
import androidx.lifecycle.lifecycleScope
import app.airhand.android.host.HostService
import app.airhand.android.host.HostState
import app.airhand.android.host.RootGrant
import app.airhand.android.ui.AirhandActivity
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

/**
 * 有 Root 的手机收到"同账号另一台点了这台，请求共享"时，由 Root 后台拉起这个透明 Activity：
 * 自动授好权限（PROJECT_MEDIA 已 allow，系统录屏确认框会直接放行）→ 直接开始共享屏幕 → 关掉自己。
 * 用户不需要先打开 App 主界面，也不需要点通知。没有 Root 的手机不会走到这里，仍走原来的通知/手动同意流程。
 */
class AutoShareActivity : AirhandActivity() {
    private var finished = false

    private val permissions = registerForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) {
        askProjection()
    }

    private val projection = registerForActivityResult(ActivityResultContracts.StartActivityForResult()) { r ->
        val app = application as AirhandApp
        val data = r.data
        if (r.resultCode == Activity.RESULT_OK && data != null) {
            runCatching { HostService.start(applicationContext, r.resultCode, data) }
            app.account.sharedHandled()
            close()
        } else {
            // 系统仍然要求手动确认或被拒绝：退回原来的通知，点通知可手动开
            app.account.sharedHandled()
            runCatching { app.showShareRequestNotification() }
            close()
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O_MR1) {
            setShowWhenLocked(true)
            setTurnScreenOn(true)
        }
        val app = application as AirhandApp
        if (HostState.value.running) {
            app.account.sharedHandled()
            close()
            return
        }
        lifecycleScope.launch {
            withContext(Dispatchers.IO) { runCatching { RootGrant.ensure(this@AutoShareActivity) } }
            if (finished) return@launch
            val needed = buildList {
                if (Build.VERSION.SDK_INT >= 33 &&
                    checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {
                    add(Manifest.permission.POST_NOTIFICATIONS)
                }
                if (Build.VERSION.SDK_INT >= 29 &&
                    checkSelfPermission(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
                    add(Manifest.permission.RECORD_AUDIO)
                }
            }
            // RootGrant 通常已经把权限授好；万一还没给（例如权限被系统重置），在透明页里补请求，仍不打开主界面
            if (needed.isEmpty()) {
                askProjection()
            } else {
                runCatching { permissions.launch(needed.toTypedArray()) }.onFailure { askProjection() }
            }
        }
    }

    private fun askProjection() {
        if (finished) return
        try {
            val mpm = getSystemService(Context.MEDIA_PROJECTION_SERVICE) as MediaProjectionManager
            projection.launch(mpm.createScreenCaptureIntent())
        } catch (_: Throwable) {
            val app = application as AirhandApp
            app.account.sharedHandled()
            runCatching { app.showShareRequestNotification() }
            close()
        }
    }

    private fun close() {
        if (finished) return
        finished = true
        finishAndRemoveTask()
    }
}
