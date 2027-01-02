package app.airhand.android.xposed;

import android.annotation.SuppressLint;
import android.annotation.TargetApi;
import android.hardware.display.DisplayManager;
import android.os.Build;
import android.util.Log;
import android.view.SurfaceView;
import android.view.View;
import android.view.ViewGroup;
import android.view.Window;
import android.view.WindowManager;

import androidx.annotation.NonNull;
import androidx.annotation.RequiresApi;

import java.lang.reflect.Executable;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.util.Arrays;
import java.util.HashSet;
import java.util.Set;
import java.util.function.BiConsumer;
import java.util.function.BiPredicate;

import io.github.libxposed.api.XposedInterface;
import io.github.libxposed.api.XposedModule;

/**
 * Airhand 的 LSPosed 模块（现代 libxposed API）。
 *
 * 双模式，由用户在 LSPosed 里勾选的作用域决定：
 * 1. 只勾选普通 App：只在被勾选的 App 进程里清除 FLAG_SECURE（原来 0.6.93 的行为）。
 * 2. 勾选系统框架 system（可同时勾选系统界面 / 截屏）：在 system_server 做全局 hook，
 *    让所有 App / 截屏 / 录屏都不再受 FLAG_SECURE 与安全层限制。
 */
@SuppressLint({"PrivateApi", "BlockedPrivateApi"})
@TargetApi(26)
public class SecureFlagHook extends XposedModule {
    private static final String TAG = "AirhandSecureFlag";
    private static final int FLAG_SECURE = WindowManager.LayoutParams.FLAG_SECURE;

    private static final String SYSTEMUI = "com.android.systemui";
    private static final String MIUI_SCREENSHOT = "com.miui.screenshot";
    private static final String OPLUS_SCREENSHOT = "com.oplus.screenshot";
    private static final String OPLUS_APPPLATFORM = "com.oplus.appplatform";
    private static final String OPLUS_SCREENRECORDER = "com.oplus.screenrecorder";
    private static final String FLYME_SYSTEMUIEX = "com.flyme.systemuiex";

    private final Set<String> hookedIds = new HashSet<>();

    @Override
    public void onModuleLoaded(@NonNull ModuleLoadedParam param) {
        // 只做一次全局初始化；不在这里做任何阻塞操作。
    }

    @Override
    public void onSystemServerStarting(@NonNull SystemServerStartingParam param) {
        // 只有用户在 LSPosed 里勾选了系统框架 system 时才会走到这里。
        ClassLoader cl = param.getClassLoader();
        try {
            deoptimizeSystemServer(cl);
        } catch (Throwable t) {
            log(Log.ERROR, TAG, "deoptimize system server failed", t);
        }
        hookSystemServer(cl);
    }

    @Override
    public void onPackageReady(@NonNull PackageReadyParam param) {
        if (!param.isFirstPackage()) return;
        String pkg = param.getPackageName();
        ClassLoader cl = param.getClassLoader();

        if (SYSTEMUI.equals(pkg) || MIUI_SCREENSHOT.equals(pkg) || OPLUS_SCREENSHOT.equals(pkg)
                || OPLUS_APPPLATFORM.equals(pkg) || OPLUS_SCREENRECORDER.equals(pkg)
                || FLYME_SYSTEMUIEX.equals(pkg)) {
            hookSystemUiPackage(pkg, cl);
        } else {
            // 逐 App 模式：用户只勾选这个 App 时清除它的 FLAG_SECURE，并接入本机摄像头注入。
            hookTargetApp(cl);
            if (!"app.airhand.android".equals(pkg)) {
                try {
                    VirtualCamera.install(this, cl);
                } catch (Throwable t) {
                    log(Log.ERROR, TAG, "install virtual camera failed", t);
                }
            }
        }
    }

    // ------------------------------------------------------------------
    // 逐 App 模式（只勾选普通 App 时）
    // ------------------------------------------------------------------

    private void hookTargetApp(ClassLoader cl) {
        try {
            Class<?> windowClazz = cl.loadClass("android.view.Window");
            hookByName(windowClazz, "setFlags", chain -> {
                Object[] args = chain.getArgs().toArray();
                if (args.length > 0 && args[0] instanceof Integer flags) {
                    args[0] = flags & ~FLAG_SECURE;
                    return chain.proceed(args);
                }
                return chain.proceed();
            });
            hookByName(windowClazz, "addFlags", chain -> {
                Object[] args = chain.getArgs().toArray();
                if (args.length > 0 && args[0] instanceof Integer flags) {
                    args[0] = flags & ~FLAG_SECURE;
                    return chain.proceed(args);
                }
                return chain.proceed();
            });
            hookByName(windowClazz, "setAttributes", chain -> {
                Object arg = chain.getArg(0);
                if (arg instanceof WindowManager.LayoutParams lp) {
                    lp.flags &= ~FLAG_SECURE;
                }
                return chain.proceed();
            });
        } catch (Throwable t) {
            log(Log.ERROR, TAG, "hook Window failed", t);
        }

        try {
            Class<?> wmiClazz = cl.loadClass("android.view.WindowManagerImpl");
            XposedInterface.Hooker wmHook = chain -> {
                View view = null;
                ViewGroup.LayoutParams lp = null;
                for (Object arg : chain.getArgs()) {
                    if (arg instanceof View v) view = v;
                    if (arg instanceof ViewGroup.LayoutParams p) lp = p;
                }
                if (lp instanceof WindowManager.LayoutParams wlp) {
                    wlp.flags &= ~FLAG_SECURE;
                }
                if (view != null) {
                    ViewGroup.LayoutParams vlp = view.getLayoutParams();
                    if (vlp instanceof WindowManager.LayoutParams wlp) {
                        wlp.flags &= ~FLAG_SECURE;
                    }
                }
                return chain.proceed();
            };
            hookByName(wmiClazz, "addView", wmHook);
            hookByName(wmiClazz, "updateViewLayout", wmHook);
        } catch (Throwable t) {
            log(Log.ERROR, TAG, "hook WindowManagerImpl failed", t);
        }

        try {
            Class<?> surfaceViewClazz = cl.loadClass("android.view.SurfaceView");
            hookByName(surfaceViewClazz, "setSecure", chain -> {
                Object[] args = chain.getArgs().toArray();
                if (args.length > 0 && args[0] instanceof Boolean) {
                    args[0] = Boolean.FALSE;
                    return chain.proceed(args);
                }
                return chain.proceed();
            });
        } catch (Throwable ignored) {
        }
        try {
            Class<?> builderClazz = cl.loadClass("android.view.SurfaceControl$Builder");
            hookByName(builderClazz, "setSecure", chain -> {
                Object[] args = chain.getArgs().toArray();
                if (args.length > 0 && args[0] instanceof Boolean) {
                    args[0] = Boolean.FALSE;
                    return chain.proceed(args);
                }
                return chain.proceed();
            });
        } catch (Throwable ignored) {
        }
    }

    // ------------------------------------------------------------------
    // 系统界面 / 截屏 App 模式
    // ------------------------------------------------------------------

    private void hookSystemUiPackage(String pkg, ClassLoader cl) {
        try {
            hookScreenshotHardwareBuffer(cl);
        } catch (Throwable t) {
            if (!(t instanceof ClassNotFoundException)) {
                log(Log.ERROR, TAG, "hook ScreenshotHardwareBuffer in " + pkg + " failed", t);
            }
        }

        if (OPLUS_APPPLATFORM.equals(pkg) || OPLUS_SCREENSHOT.equals(pkg)
                || Build.VERSION.SDK_INT < Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            try {
                hookScreenCapture(cl);
            } catch (Throwable t) {
                log(Log.ERROR, TAG, "hook ScreenCapture in " + pkg + " failed", t);
            }
        }

        if (OPLUS_SCREENSHOT.equals(pkg)) {
            try {
                Class<?> clazz = cl.loadClass("com.oplus.screenshot.OplusScreenCapture$ScreenshotHardwareBuffer");
                Method m = findMethod(clazz, "containsSecureLayers");
                if (m != null) hookE(m).intercept(chain -> false);
            } catch (Throwable ignored) {
            }
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.VANILLA_ICE_CREAM) {
                try {
                    Class<?> clazz = cl.loadClass("com.oplus.screenshot.OplusScreenCapture$CaptureArgs$Builder");
                    Method m = findMethod(clazz, "setUid", long.class);
                    if (m != null) {
                        hookE(m).intercept(chain -> {
                            Object[] args = chain.getArgs().toArray();
                            args[0] = -1L;
                            return chain.proceed(args);
                        });
                    }
                } catch (Throwable ignored) {
                }
            }
        }
    }

    // ------------------------------------------------------------------
    // 全局模式（勾选系统框架 system 时，在 system_server 里运行）
    // ------------------------------------------------------------------

    private void hookSystemServer(ClassLoader cl) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.VANILLA_ICE_CREAM) {
            try {
                hookWindowManagerService(cl);
            } catch (Throwable t) {
                log(Log.ERROR, TAG, "hook WindowManagerService failed", t);
            }
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            try {
                hookActivityTaskManagerService(cl);
            } catch (Throwable t) {
                log(Log.ERROR, TAG, "hook ActivityTaskManagerService failed", t);
            }
            try {
                hookHyperOS(cl);
            } catch (ClassNotFoundException ignored) {
            } catch (Throwable t) {
                log(Log.ERROR, TAG, "hook HyperOS failed", t);
            }
        }
        try {
            hookScreenCapture(cl);
        } catch (Throwable t) {
            log(Log.ERROR, TAG, "hook ScreenCapture failed", t);
        }
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            try {
                hookActivityManagerService(cl);
            } catch (Throwable t) {
                log(Log.ERROR, TAG, "hook ActivityManagerService failed", t);
            }
        }
        try {
            hookDisplayControl(cl);
        } catch (Throwable t) {
            log(Log.ERROR, TAG, "hook DisplayControl failed", t);
        }
        try {
            hookVirtualDisplayAdapter(cl);
        } catch (Throwable t) {
            log(Log.ERROR, TAG, "hook VirtualDisplayAdapter failed", t);
        }
        try {
            hookScreenshotHardwareBuffer(cl);
        } catch (Throwable t) {
            if (!(t instanceof ClassNotFoundException)) {
                log(Log.ERROR, TAG, "hook ScreenshotHardwareBuffer failed", t);
            }
        }
        try {
            hookWindowState(cl);
        } catch (Throwable t) {
            log(Log.ERROR, TAG, "hook WindowState failed", t);
        }
    }

    private void deoptimizeSystemServer(ClassLoader cl) throws ClassNotFoundException {
        deoptimizeMethods(cl.loadClass("com.android.server.wm.WindowStateAnimator"), "createSurfaceLocked");
        deoptimizeMethods(cl.loadClass("com.android.server.wm.WindowManagerService"), "relayoutWindow");
        for (int i = 0; i < 20; i++) {
            try {
                Class<?> c = cl.loadClass("com.android.server.wm.RootWindowContainer$$ExternalSyntheticLambda" + i);
                if (BiConsumer.class.isAssignableFrom(c)) deoptimizeMethods(c, "accept");
            } catch (ClassNotFoundException ignored) {
            }
            try {
                Class<?> c = cl.loadClass("com.android.server.wm.DisplayContent$" + i);
                if (BiPredicate.class.isAssignableFrom(c)) deoptimizeMethods(c, "test");
            } catch (ClassNotFoundException ignored) {
            }
        }
    }

    private void deoptimizeMethods(Class<?> clazz, String... names) {
        Arrays.stream(clazz.getDeclaredMethods())
                .filter(m -> Arrays.asList(names).contains(m.getName()))
                .forEach(m -> {
                    try {
                        deoptimize(m);
                    } catch (Throwable ignored) {
                    }
                });
    }

    private void hookWindowState(ClassLoader cl) throws Exception {
        Class<?> c = cl.loadClass("com.android.server.wm.WindowState");
        ClassLoader systemServerCl = c.getClassLoader();
        Method method = c.getDeclaredMethod("isSecureLocked");
        hookE(method).intercept(chain -> {
            // 保持系统创建安全层时的原始行为，避免影响 DRM 等安全图层。
            boolean fromCreate = false;
            for (StackTraceElement frame : new Throwable().getStackTrace()) {
                String name = frame.getMethodName();
                if (name.equals("setInitialSurfaceControlProperties") || name.equals("createSurfaceLocked")) {
                    try {
                        if (cl.loadClass(frame.getClassName()).getClassLoader() == systemServerCl) {
                            fromCreate = true;
                            break;
                        }
                    } catch (ClassNotFoundException ignored) {
                    }
                }
            }
            if (fromCreate) return chain.proceed();
            return false;
        });
    }

    private void hookScreenCapture(ClassLoader cl) throws Exception {
        Class<?> screenCaptureClazz;
        Class<?> captureArgsClazz;
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.BAKLAVA
                && Build.VERSION.SDK_INT_FULL >= Build.VERSION_CODES_FULL.BAKLAVA_1) {
            screenCaptureClazz = cl.loadClass("android.window.ScreenCaptureInternal");
            captureArgsClazz = cl.loadClass("android.window.ScreenCaptureInternal$CaptureArgs");
        } else if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            screenCaptureClazz = cl.loadClass("android.window.ScreenCapture");
            captureArgsClazz = cl.loadClass("android.window.ScreenCapture$CaptureArgs");
        } else {
            screenCaptureClazz = cl.loadClass("android.view.SurfaceControl");
            captureArgsClazz = cl.loadClass("android.view.SurfaceControl$CaptureArgs");
        }
        boolean newPolicy = Build.VERSION.SDK_INT >= Build.VERSION_CODES.BAKLAVA
                && Build.VERSION.SDK_INT_FULL >= Build.VERSION_CODES_FULL.BAKLAVA_1;
        Field field = captureArgsClazz.getDeclaredField(newPolicy ? "mSecureContentPolicy" : "mCaptureSecureLayers");
        field.setAccessible(true);
        XposedInterface.Hooker hooker = chain -> {
            try {
                field.set(chain.getArg(0), newPolicy ? 1 : true);
            } catch (IllegalAccessException t) {
                log(Log.ERROR, TAG, "ScreenCaptureHooker failed", t);
            }
            return chain.proceed();
        };
        hookByName(screenCaptureClazz, "nativeCaptureDisplay", hooker);
        hookByName(screenCaptureClazz, "nativeCaptureLayers", hooker);
    }

    private void hookDisplayControl(ClassLoader cl) throws Exception {
        Class<?> displayControlClazz = Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE
                ? cl.loadClass("com.android.server.display.DisplayControl")
                : cl.loadClass("android.view.SurfaceControl");
        ClassLoader systemServerCl = displayControlClazz.getClassLoader();
        String name = Build.VERSION.SDK_INT >= Build.VERSION_CODES.VANILLA_ICE_CREAM
                ? "createVirtualDisplay" : "createDisplay";
        Method method = displayControlClazz.getDeclaredMethod(name, String.class, boolean.class);
        hookE(method).intercept(chain -> {
            if (Build.VERSION.SDK_INT < Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
                for (StackTraceElement frame : new Throwable().getStackTrace()) {
                    if (frame.getMethodName().equals("createVirtualDisplayLocked")) {
                        try {
                            if (cl.loadClass(frame.getClassName()).getClassLoader() == systemServerCl) {
                                return chain.proceed();
                            }
                        } catch (ClassNotFoundException ignored) {
                        }
                    }
                }
            }
            Object[] args = chain.getArgs().toArray();
            args[1] = true;
            return chain.proceed(args);
        });
    }

    private void hookVirtualDisplayAdapter(ClassLoader cl) throws Exception {
        Class<?> c = cl.loadClass("com.android.server.display.VirtualDisplayAdapter");
        hookByName(c, "createVirtualDisplayLocked", chain -> {
            int caller = (int) chain.getArg(2);
            if (caller >= 10000 && chain.getArg(1) == null) {
                return chain.proceed();
            }
            for (int i = 3; i < chain.getArgs().size(); i++) {
                Object arg = chain.getArg(i);
                if (arg instanceof Integer flags) {
                    flags |= DisplayManager.VIRTUAL_DISPLAY_FLAG_SECURE;
                    Object[] args = chain.getArgs().toArray();
                    args[i] = flags;
                    return chain.proceed(args);
                }
            }
            return chain.proceed();
        });
    }

    @RequiresApi(Build.VERSION_CODES.UPSIDE_DOWN_CAKE)
    private void hookActivityTaskManagerService(ClassLoader cl) throws Exception {
        Class<?> c = cl.loadClass("com.android.server.wm.ActivityTaskManagerService");
        Class<?> binderClazz = cl.loadClass("android.os.IBinder");
        Class<?> observerClazz = cl.loadClass("android.app.IScreenCaptureObserver");
        Method m = c.getDeclaredMethod("registerScreenCaptureObserver", binderClazz, observerClazz);
        hookE(m).intercept(chain -> null);
    }

    @RequiresApi(Build.VERSION_CODES.VANILLA_ICE_CREAM)
    private void hookWindowManagerService(ClassLoader cl) throws Exception {
        Class<?> c = cl.loadClass("com.android.server.wm.WindowManagerService");
        Class<?> callbackClazz = cl.loadClass("android.window.IScreenRecordingCallback");
        Method m = c.getDeclaredMethod("registerScreenRecordingCallback", callbackClazz);
        hookE(m).intercept(chain -> false);
    }

    @RequiresApi(Build.VERSION_CODES.UPSIDE_DOWN_CAKE)
    private void hookHyperOS(ClassLoader cl) throws Exception {
        Class<?> c = cl.loadClass("com.android.server.wm.WindowManagerServiceImpl");
        hookByName(c, "notAllowCaptureDisplay", chain -> false);
    }

    private void hookActivityManagerService(ClassLoader cl) throws Exception {
        Class<?> c = cl.loadClass("com.android.server.am.ActivityManagerService");
        Method m = c.getDeclaredMethod("checkPermission", String.class, int.class, int.class);
        hookE(m).intercept(chain -> {
            if ("android.permission.CAPTURE_BLACKOUT_CONTENT".equals(chain.getArg(0))) {
                Object[] args = chain.getArgs().toArray();
                args[0] = "android.permission.READ_FRAME_BUFFER";
                return chain.proceed(args);
            }
            return chain.proceed();
        });
    }

    private void hookScreenshotHardwareBuffer(ClassLoader cl) throws Exception {
        Class<?> c;
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.BAKLAVA
                && Build.VERSION.SDK_INT_FULL >= Build.VERSION_CODES_FULL.BAKLAVA_1) {
            c = cl.loadClass("android.window.ScreenCaptureInternal$ScreenshotHardwareBuffer");
        } else if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            c = cl.loadClass("android.window.ScreenCapture$ScreenshotHardwareBuffer");
        } else {
            c = cl.loadClass("android.view.SurfaceControl$ScreenshotHardwareBuffer");
        }
        Method m = c.getDeclaredMethod("containsSecureLayers");
        hookE(m).intercept(chain -> false);
    }

    // ------------------------------------------------------------------
    // 通用工具
    // ------------------------------------------------------------------

    private Method findMethod(Class<?> clazz, String name, Class<?>... params) {
        for (Class<?> c = clazz; c != null; c = c.getSuperclass()) {
            try {
                return c.getDeclaredMethod(name, params);
            } catch (NoSuchMethodException ignored) {
            }
        }
        return null;
    }

    private void hookByName(Class<?> clazz, String name, XposedInterface.Hooker hooker) {
        for (Method m : clazz.getDeclaredMethods()) {
            if (!m.getName().equals(name)) continue;
            try {
                hookE(m).intercept(hooker);
            } catch (Throwable t) {
                log(Log.ERROR, TAG, "hook " + clazz.getName() + "#" + name + " failed", t);
            }
        }
    }

    private XposedInterface.HookBuilder hookE(Executable executable) {
        XposedInterface.HookBuilder builder = hook(executable);
        if (getApiVersion() >= 102) {
            String id = executable.toGenericString();
            builder.setId(id);
            hookedIds.add(id);
        }
        return builder;
    }
}
