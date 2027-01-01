package app.airhand.android.xposed

import android.view.View
import android.view.ViewGroup
import android.view.Window
import android.view.WindowManager
import de.robv.android.xposed.IXposedHookLoadPackage
import de.robv.android.xposed.XC_MethodHook
import de.robv.android.xposed.XposedHelpers
import de.robv.android.xposed.callbacks.XC_LoadPackage

/**
 * LSPosed 模块：清除被控 App 窗口上的 FLAG_SECURE，让 Airhand 的 MediaProjection 能正常看到画面。
 * 只在 LSPosed 里勾选了作用域的目标 App 进程里加载，不会影响其他 App。
 */
class SecureFlagHook : IXposedHookLoadPackage {
    override fun handleLoadPackage(lpparam: XC_LoadPackage.LoadPackageParam) {
        if (lpparam.packageName == "android" || lpparam.packageName == "app.airhand.android") return
        val cl = lpparam.classLoader
        runCatching { hookWindow(cl) }
        runCatching { hookWindowManager(cl) }
        runCatching { hookSurface(cl) }
    }

    private fun clearFlags(param: XC_MethodHook.MethodHookParam) {
        when (val arg = param.args.firstOrNull()) {
            is Int -> if ((arg and FLAG_SECURE) != 0) param.args[0] = arg and FLAG_SECURE.inv()
            is WindowManager.LayoutParams ->
                if ((arg.flags and FLAG_SECURE) != 0) arg.flags = arg.flags and FLAG_SECURE.inv()
        }
    }

    private fun hookWindow(cl: ClassLoader) {
        val hook = object : XC_MethodHook() {
            override fun beforeHookedMethod(param: XC_MethodHook.MethodHookParam) = clearFlags(param)
        }
        runCatching {
            XposedHelpers.findAndHookMethod(Window::class.java, "setFlags", Int::class.javaPrimitiveType, Int::class.javaPrimitiveType, hook)
        }
        runCatching { XposedHelpers.findAndHookMethod(Window::class.java, "addFlags", Int::class.javaPrimitiveType, hook) }
        runCatching {
            XposedHelpers.findAndHookMethod(Window::class.java, "setAttributes", WindowManager.LayoutParams::class.java, hook)
        }
    }

    private fun hookWindowManager(cl: ClassLoader) {
        val hook = object : XC_MethodHook() {
            override fun beforeHookedMethod(param: XC_MethodHook.MethodHookParam) = clearFlags(param)
        }
        runCatching {
            XposedHelpers.findAndHookMethod("android.view.WindowManagerImpl", cl, "addView", View::class.java, ViewGroup.LayoutParams::class.java, hook)
        }
        runCatching {
            XposedHelpers.findAndHookMethod("android.view.WindowManagerImpl", cl, "updateViewLayout", View::class.java, ViewGroup.LayoutParams::class.java, hook)
        }
    }

    private fun hookSurface(cl: ClassLoader) {
        val hook = object : XC_MethodHook() {
            override fun beforeHookedMethod(param: XC_MethodHook.MethodHookParam) {
                if (param.args.firstOrNull() is Boolean) param.args[0] = false
            }
        }
        runCatching {
            XposedHelpers.findClassIfExists("android.view.SurfaceView", cl)?.let { cls ->
                XposedHelpers.findAndHookMethod(cls, "setSecure", Boolean::class.javaPrimitiveType, hook)
            }
        }
        runCatching {
            XposedHelpers.findClassIfExists("android.view.SurfaceControl\$Builder", cl)?.let { cls ->
                XposedHelpers.findAndHookMethod(cls, "setSecure", Boolean::class.javaPrimitiveType, hook)
            }
        }
    }

    companion object {
        private const val FLAG_SECURE = WindowManager.LayoutParams.FLAG_SECURE
    }
}
