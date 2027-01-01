package app.airhand.android.ui

import android.app.Activity
import android.app.ActivityManager
import android.content.Context
import android.content.ContextWrapper
import android.os.Build

/**
 * 最近任务里隐藏 Airhand：把当前任务从最近任务列表排除，Android 13+ 同时关闭最近任务截图预览。
 * 不用 FLAG_SECURE，避免 Airhand 自己共享屏幕时把主界面拍成黑屏。
 */
internal object Recents {
    fun apply(context: Context, hidden: Boolean) {
        var c: Context? = context
        while (c != null) {
            if (c is Activity) { apply(c, hidden); return }
            c = (c as? ContextWrapper)?.baseContext
        }
    }
    fun apply(activity: Activity, hidden: Boolean) {
        if (Build.VERSION.SDK_INT >= 33) {
            runCatching { activity.setRecentsScreenshotEnabled(!hidden) }
        }
        if (Build.VERSION.SDK_INT >= 21) {
            val am = activity.getSystemService(Context.ACTIVITY_SERVICE) as? ActivityManager ?: return
            am.appTasks.forEach { task -> runCatching { task.setExcludeFromRecents(hidden) } }
        }
    }
}
