package app.airhand.android.xposed;

import android.annotation.SuppressLint;
import android.annotation.TargetApi;
import android.graphics.Bitmap;
import android.graphics.BitmapFactory;
import android.graphics.ImageFormat;
import android.graphics.SurfaceTexture;
import android.hardware.Camera;
import android.hardware.camera2.CameraCaptureSession;
import android.hardware.camera2.CameraDevice;
import android.hardware.camera2.CameraManager;
import android.hardware.camera2.CameraCharacteristics;
import android.hardware.camera2.params.OutputConfiguration;
import android.hardware.camera2.params.SessionConfiguration;
import android.media.ImageReader;
import android.net.LocalSocket;
import android.net.LocalSocketAddress;
import android.os.Handler;
import android.os.Looper;
import android.util.Log;
import android.view.Surface;
import android.view.SurfaceHolder;

import java.io.DataInputStream;
import java.io.IOException;
import java.io.InputStream;
import java.lang.reflect.Method;
import java.net.InetSocketAddress;
import java.net.Socket;
import java.util.ArrayList;
import java.util.Collections;
import java.util.HashSet;
import java.util.List;
import java.util.Set;

import io.github.libxposed.api.XposedModule;

/**
 * 被控手机上的虚拟相机：目标 App 进程里的模块连接 Airhand 被控端（CameraRelay）拿到控制端手机的
 * 摄像头 JPEG 帧，替换 Camera2 / Camera1 的预览和拍照输出。
 *
 * 仅对 LSPosed 里勾选了 Airhand 作用域的目标 App 生效，且需要控制端先打开"摄像头"开关。
 */
@SuppressLint({"PrivateApi", "BlockedPrivateApi", "NewApi"})
@TargetApi(26)
final class VirtualCamera {
    private static final String TAG = "AirhandVcam";
    private static final String SOCK_NAME = "airhand_camera_stream";
    private static final int TCP_PORT = 53671;

    private static volatile byte[] latestJpeg;
    private static volatile Bitmap latestBitmap;
    private static volatile long latestTime;
    private static volatile long frameVersion;
    /** 控制端当前用的是不是前置摄像头（由帧尾的 AHM1 标记带来） */
    private static volatile boolean sourceFront = false;

    private static volatile Surface dummySurface;
    private static volatile SurfaceTexture dummyTexture;
    private static volatile SurfaceTexture dummyCamera1Texture;
    private static volatile Surface dummyCamera1Surface;

    private static volatile boolean redirected;
    private static volatile boolean installed;
    /** 目标 App 打开的物理摄像头特性：用于把注入帧转成 App 期望的原始传感器方向，避免拉伸/变形 */
    private static volatile int targetSensorOrientation = 90;
    private static volatile boolean targetFront = false;
    private static final Set<Class<?>> hookedDevices = new HashSet<>();
    private static XposedModule module;

    private VirtualCamera() {}

    static synchronized void install(XposedModule mod, ClassLoader cl) {
        if (installed) return;
        installed = true;
        module = mod;
        startStreamClient();
        hookImageReader();
        hookCamera2();
        hookCamera1(cl);
    }

    static boolean active() {
        byte[] j = latestJpeg;
        return j != null && j.length > 4 && System.currentTimeMillis() - latestTime < 2500;
    }

    static int targetSensorOrientation() { return targetSensorOrientation; }
    static boolean targetFront() { return targetFront; }
    static byte[] latestJpeg() { return latestJpeg; }
    static Bitmap latestBitmap() { return latestBitmap; }
    static long frameVersion() { return frameVersion; }
    /** 需要把画面左右镜像：本地是前置（预览习惯镜像显示），而目标 App 打开的是后置相机（它自己不会镜像）。 */
    static boolean shouldMirror() { return sourceFront && !targetFront; }

    private static Surface dummySurface() {
        Surface s = dummySurface;
        if (s == null) {
            synchronized (VirtualCamera.class) {
                s = dummySurface;
                if (s == null) {
                    SurfaceTexture st = new SurfaceTexture(0);
                    st.setDefaultBufferSize(1280, 720);
                    dummyTexture = st;
                    s = new Surface(st);
                    dummySurface = s;
                }
            }
        }
        return s;
    }

    private static Surface dummyCamera1Surface() {
        dummyCamera1Texture();
        return dummyCamera1Surface;
    }

    private static SurfaceTexture dummyCamera1Texture() {
        SurfaceTexture t = dummyCamera1Texture;
        if (t == null) {
            synchronized (VirtualCamera.class) {
                t = dummyCamera1Texture;
                if (t == null) {
                    t = new SurfaceTexture(0);
                    t.setDefaultBufferSize(1280, 720);
                    dummyCamera1Texture = t;
                    dummyCamera1Surface = new Surface(t);
                }
            }
        }
        return t;
    }

    // ------------------------------------------------------------------
    // 控制端摄像头帧接收
    // ------------------------------------------------------------------

    private static void startStreamClient() {
        Thread t = new Thread(() -> {
            while (true) {
                InputStream in = null;
                try {
                    in = connectStream();
                    if (in != null) readLoop(in);
                } catch (Throwable ignored) {
                } finally {
                    if (in != null) { try { in.close(); } catch (Throwable ignored) {} }
                    try { Thread.sleep(1200); } catch (InterruptedException ignored) { return; }
                }
            }
        }, "airhand-vcam-stream");
        t.setDaemon(true);
        t.start();
    }

    private static InputStream connectStream() {
        // 先试抽象本地套接字（不需要目标 App 有 INTERNET 权限）
        try {
            LocalSocket ls = new LocalSocket();
            try {
                ls.connect(new LocalSocketAddress(SOCK_NAME));
            } catch (Throwable e) {
                try { ls.connect(new LocalSocketAddress(SOCK_NAME, LocalSocketAddress.Namespace.ABSTRACT)); }
                catch (Throwable e2) { try { ls.close(); } catch (Throwable ignored) {} throw e2; }
            }
            return ls.getInputStream();
        } catch (Throwable ignored) {
        }
        // 兜底：127.0.0.1 TCP（目标 App 有 INTERNET 权限时可用）
        try {
            Socket s = new Socket();
            s.connect(new InetSocketAddress("127.0.0.1", TCP_PORT), 500);
            return s.getInputStream();
        } catch (Throwable ignored) {
            return null;
        }
    }

    private static void readLoop(InputStream in) throws IOException {
        DataInputStream dis = new DataInputStream(in);
        while (true) {
            int len;
            try {
                len = dis.readInt();
            } catch (IOException e) {
                return;
            }
            if (len < 4 || len > 4 * 1024 * 1024) return;
            byte[] raw = new byte[len];
            dis.readFully(raw);
            if (raw[0] != (byte) 0xFF || raw[1] != (byte) 0xD8) continue;
            int jpegLen = len;
            if (len > 10 && raw[len - 5] == 'A' && raw[len - 4] == 'H' && raw[len - 3] == 'M'
                && raw[len - 2] == '1') {
                sourceFront = raw[len - 1] == 1;
                jpegLen = len - 5;
            }
            byte[] jpeg = jpegLen == len ? raw : java.util.Arrays.copyOf(raw, jpegLen);
            Bitmap bmp = null;
            try { bmp = BitmapFactory.decodeByteArray(jpeg, 0, jpeg.length); } catch (Throwable ignored) {}
            latestJpeg = jpeg;
            if (bmp != null) latestBitmap = bmp;
            latestTime = System.currentTimeMillis();
            long v = frameVersion + 1;
            frameVersion = v;
            if (bmp != null) PreviewRenderer.get().offer(bmp, v);
        }
    }

    // ------------------------------------------------------------------
    // Camera2
    // ------------------------------------------------------------------

    private static void hookImageReader() {
        try {
            Class<?> cls = Class.forName("android.media.ImageReader");
            for (Method m : cls.getDeclaredMethods()) {
                if (!m.getName().equals("newInstance")) continue;
                boolean maybe = false;
                for (Class<?> p : m.getParameterTypes()) if (p == int.class) maybe = true;
                if (!maybe) continue;
                try {
                    module.hook(m).intercept(chain -> {
                        Object result = chain.proceed();
                        try {
                            if (result instanceof ImageReader reader) {
                                int w = (Integer) chain.getArg(0);
                                int h = (Integer) chain.getArg(1);
                                int fmt = (Integer) chain.getArg(2);
                                int max = (Integer) chain.getArg(3);
                                if (fmt == ImageFormat.JPEG || fmt == ImageFormat.YUV_420_888) {
                                    ImageReaderPump.register(reader, w, h, fmt, max);
                                }
                            }
                        } catch (Throwable ignored) {
                        }
                        return result;
                    });
                } catch (Throwable ignored) {
                }
            }
        } catch (Throwable ignored) {
        }
    }

    private static void hookCamera2() {
        try {
            Class<?> cm = Class.forName("android.hardware.camera2.CameraManager");
            for (Method m : cm.getDeclaredMethods()) {
                if (!m.getName().equals("openCamera")) continue;
                Class<?>[] ps = m.getParameterTypes();
                if (ps.length != 3) continue;
                int cbIdx = -1;
                int idIdx = -1;
                for (int i = 0; i < ps.length; i++) {
                    if (ps[i] == CameraDevice.StateCallback.class) cbIdx = i;
                    if (ps[i] == String.class) idIdx = i;
                }
                if (cbIdx < 0) continue;
                final int cbIndex = cbIdx;
                final int idIndex = idIdx;
                try {
                    module.hook(m).intercept(chain -> {
                        Object[] args = chain.getArgs().toArray();
                        if (idIndex >= 0 && args[idIndex] instanceof String) {
                            try {
                                Object cmObj = chain.getThisObject();
                                Method gm = cmObj.getClass().getMethod("getCameraCharacteristics", String.class);
                                Object ch = gm.invoke(cmObj, args[idIndex]);
                                if (ch instanceof CameraCharacteristics) {
                                    CameraCharacteristics cc = (CameraCharacteristics) ch;
                                    Integer so = cc.get(CameraCharacteristics.SENSOR_ORIENTATION);
                                    Integer facing = cc.get(CameraCharacteristics.LENS_FACING);
                                    if (so != null) targetSensorOrientation = so;
                                    if (facing != null) targetFront = facing == CameraCharacteristics.LENS_FACING_FRONT;
                                }
                            } catch (Throwable ignored) {
                            }
                        }
                        Object cb = args[cbIndex];
                        if (cb instanceof CameraDevice.StateCallback && !(cb instanceof DelegatingCallback)) {
                            args[cbIndex] = new DelegatingCallback((CameraDevice.StateCallback) cb);
                            return chain.proceed(args);
                        }
                        return chain.proceed();
                    });
                } catch (Throwable ignored) {
                }
            }
        } catch (Throwable ignored) {
        }

        try {
            Class<?> builder = Class.forName("android.hardware.camera2.CaptureRequest$Builder");
            for (Method m : builder.getDeclaredMethods()) {
                if (!m.getName().equals("addTarget")) continue;
                try {
                    module.hook(m).intercept(chain -> {
                        if (!active() || !redirected) return chain.proceed();
                        Object arg = chain.getArg(0);
                        if (!(arg instanceof Surface real)) return chain.proceed();
                        if (real == dummySurface()) return chain.proceed();
                        if (!ImageReaderPump.attach(real)) PreviewRenderer.get().addSurface(real);
                        return chain.proceed(new Object[]{dummySurface()});
                    });
                } catch (Throwable ignored) {
                }
            }
        } catch (Throwable ignored) {
        }
    }

    private static synchronized void installDeviceHooks(Class<?> deviceClass) {
        if (deviceClass == null || !hookedDevices.add(deviceClass)) return;
        for (Method m : deviceClass.getDeclaredMethods()) {
            String name = m.getName();
            if (!name.startsWith("createCaptureSession") && !name.startsWith("createReprocessableCaptureSession")
                && !name.startsWith("createConstrainedHighSpeedCaptureSession")) continue;
            Class<?>[] ps = m.getParameterTypes();
            if (ps.length == 0) continue;
            try {
                module.hook(m).intercept(chain -> {
                    if (!active()) {
                        redirected = false;
                        return chain.proceed();
                    }
                    try {
                        Object[] args = chain.getArgs().toArray();
                        if (ps[0] == SessionConfiguration.class && args[0] instanceof SessionConfiguration cfg) {
                            SessionConfiguration fake = new SessionConfiguration(
                                cfg.getSessionType(),
                                Collections.singletonList(new OutputConfiguration(dummySurface())),
                                cfg.getExecutor(),
                                cfg.getStateCallback());
                            args[0] = fake;
                            redirected = true;
                        } else if (ps[0] == List.class) {
                            args[0] = dummyOutputs(args[0]);
                            redirected = true;
                        } else if (ps.length > 1 && ps[1] == List.class) {
                            args[1] = dummyOutputs(args[1]);
                            redirected = true;
                        }
                        return chain.proceed(args);
                    } catch (Throwable t) {
                        logError("createCaptureSession hook failed", t);
                        return chain.proceed();
                    }
                });
            } catch (Throwable t) {
                logError("hook " + name + " failed", t);
            }
        }
    }

    private static List<Object> dummyOutputs(Object original) {
        List<Object> out = new ArrayList<>();
        boolean outputConfig = false;
        if (original instanceof List<?> list && !list.isEmpty() && list.get(0) instanceof OutputConfiguration) {
            outputConfig = true;
        }
        if (outputConfig) out.add(new OutputConfiguration(dummySurface()));
        else out.add(dummySurface());
        return out;
    }

    private static final class DelegatingCallback extends CameraDevice.StateCallback {
        private final CameraDevice.StateCallback delegate;

        DelegatingCallback(CameraDevice.StateCallback delegate) {
            this.delegate = delegate;
        }

        @Override
        public void onOpened(CameraDevice camera) {
            try { installDeviceHooks(camera.getClass()); } catch (Throwable ignored) {}
            delegate.onOpened(camera);
        }

        @Override
        public void onDisconnected(CameraDevice camera) {
            delegate.onDisconnected(camera);
        }

        @Override
        public void onError(CameraDevice camera, int error) {
            delegate.onError(camera, error);
        }

        @Override
        public void onClosed(CameraDevice camera) {
            delegate.onClosed(camera);
        }
    }

    // ------------------------------------------------------------------
    // Camera1
    // ------------------------------------------------------------------

    private static void hookCamera1(ClassLoader cl) {
        try {
            Class<?> cam = cl.loadClass("android.hardware.Camera");
            for (Method m : cam.getDeclaredMethods()) {
                String name = m.getName();
                Class<?>[] ps = m.getParameterTypes();
                try {
                    if (name.equals("setPreviewTexture") && ps.length == 1 && ps[0] == SurfaceTexture.class) {
                        module.hook(m).intercept(chain -> {
                            if (!active()) return chain.proceed();
                            Object arg = chain.getArg(0);
                            if (!(arg instanceof SurfaceTexture real) || real == dummyCamera1Texture()) return chain.proceed();
                            PreviewRenderer.get().addSurface(new Surface(real));
                            return chain.proceed(new Object[]{dummyCamera1Texture()});
                        });
                    } else if (name.equals("setPreviewDisplay") && ps.length == 1 && ps[0] == SurfaceHolder.class) {
                        module.hook(m).intercept(chain -> {
                            if (!active()) return chain.proceed();
                            Object arg = chain.getArg(0);
                            if (!(arg instanceof SurfaceHolder holder) || holder instanceof FakeHolder) return chain.proceed();
                            try {
                                Surface real = holder.getSurface();
                                if (real != null) PreviewRenderer.get().addSurface(real);
                            } catch (Throwable ignored) {
                            }
                            return chain.proceed(new Object[]{new FakeHolder(dummyCamera1Surface())});
                        });
                    } else if (name.equals("takePicture") && ps.length >= 3) {
                        module.hook(m).intercept(chain -> {
                            if (!active()) return chain.proceed();
                            byte[] jpeg = latestJpeg;
                            if (jpeg == null) return chain.proceed();
                            Object[] a = chain.getArgs().toArray();
                            Camera camera = (Camera) chain.getThisObject();
                            byte[] frame = jpeg.clone();
                            new Handler(Looper.getMainLooper()).post(() -> {
                                try {
                                    if (a.length > 0 && a[0] instanceof Camera.ShutterCallback sc && sc != null) sc.onShutter();
                                } catch (Throwable ignored) {
                                }
                                for (int i = 1; i < a.length; i++) {
                                    if (a[i] instanceof Camera.PictureCallback pc && pc != null) {
                                        try { pc.onPictureTaken(frame, camera); } catch (Throwable ignored) {}
                                    }
                                }
                            });
                            return null;
                        });
                    }
                } catch (Throwable ignored) {
                }
            }
        } catch (Throwable ignored) {
        }
    }

    private static final class FakeHolder implements SurfaceHolder {
        private final Surface surface;
        FakeHolder(Surface surface) { this.surface = surface; }
        @Override public void addCallback(Callback callback) {}
        @Override public void removeCallback(Callback callback) {}
        @Override public boolean isCreating() { return false; }
        @Override public void setType(int type) {}
        @Override public void setFixedSize(int width, int height) {}
        @Override public void setSizeFromLayout() {}
        @Override public void setFormat(int format) {}
        @Override public void setKeepScreenOn(boolean screenOn) {}
        @Override public android.graphics.Canvas lockCanvas() { return null; }
        @Override public android.graphics.Canvas lockCanvas(android.graphics.Rect dirty) { return null; }
        @Override public void unlockCanvasAndPost(android.graphics.Canvas canvas) {}
        @Override public android.graphics.Rect getSurfaceFrame() { return null; }
        @Override public Surface getSurface() { return surface; }
    }

    private static void logError(String msg, Throwable t) {
        try {
            if (module != null) module.log(Log.ERROR, TAG, msg, t);
        } catch (Throwable ignored) {
        }
    }
}
