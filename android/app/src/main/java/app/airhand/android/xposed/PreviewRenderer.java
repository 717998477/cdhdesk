package app.airhand.android.xposed;

import android.graphics.Bitmap;
import android.opengl.EGL14;
import android.opengl.EGLConfig;
import android.opengl.EGLContext;
import android.opengl.EGLDisplay;
import android.opengl.EGLExt;
import android.opengl.EGLSurface;
import android.opengl.GLES20;
import android.opengl.GLUtils;
import android.os.Handler;
import android.os.HandlerThread;
import android.view.Surface;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.FloatBuffer;
import java.util.HashMap;
import java.util.Iterator;
import java.util.Map;
import java.util.concurrent.atomic.AtomicBoolean;

/**
 * 用 EGL 把控制端摄像头的画面画到目标 App 的预览 Surface 上。
 * 兼容 SurfaceView、TextureView 以及 ImageReader(PRIVATE) 这类相机预览输出。
 */
final class PreviewRenderer {
    private static volatile PreviewRenderer instance;

    static PreviewRenderer get() {
        if (instance == null) {
            synchronized (PreviewRenderer.class) {
                if (instance == null) instance = new PreviewRenderer();
            }
        }
        return instance;
    }

    private final Handler handler;
    private final AtomicBoolean frameScheduled = new AtomicBoolean(false);
    private volatile Bitmap pendingBitmap;
    private volatile long pendingVersion;

    private EGLDisplay display = EGL14.EGL_NO_DISPLAY;
    private EGLContext context = EGL14.EGL_NO_CONTEXT;
    private EGLConfig config;
    private int program;
    private int texture;
    private int aPos, aTex;
    private FloatBuffer quad;
    private FloatBuffer texCoord;
    private long uploadedVersion = -1;
    private final Map<Surface, Holder> surfaces = new HashMap<>();

    private static final class Holder {
        final EGLSurface egl;
        final int width;
        final int height;

        Holder(EGLSurface egl, int width, int height) {
            this.egl = egl;
            this.width = width;
            this.height = height;
        }
    }

    private PreviewRenderer() {
        HandlerThread t = new HandlerThread("airhand-vcam-gl");
        t.start();
        handler = new Handler(t.getLooper());
        handler.post(this::initGl);
    }

    void offer(Bitmap bitmap, long version) {
        if (bitmap == null) return;
        pendingBitmap = bitmap;
        pendingVersion = version;
        if (frameScheduled.compareAndSet(false, true)) {
            handler.post(this::renderPending);
        }
    }

    void addSurface(Surface surface) {
        if (surface == null) return;
        handler.post(() -> addSurfaceOnGl(surface));
    }

    private void initGl() {
        try {
            display = EGL14.eglGetDisplay(EGL14.EGL_DEFAULT_DISPLAY);
            int[] major = new int[2];
            EGL14.eglInitialize(display, major, 0, major, 1);
            int[] attribs = {
                EGL14.EGL_RED_SIZE, 8, EGL14.EGL_GREEN_SIZE, 8, EGL14.EGL_BLUE_SIZE, 8,
                EGL14.EGL_ALPHA_SIZE, 8, EGL14.EGL_RENDERABLE_TYPE, EGL14.EGL_OPENGL_ES2_BIT,
                EGL14.EGL_NONE,
            };
            EGLConfig[] configs = new EGLConfig[1];
            int[] n = new int[1];
            EGL14.eglChooseConfig(display, attribs, 0, configs, 0, 1, n, 0);
            if (n[0] > 0) config = configs[0];
            int[] ctxAttribs = {EGL14.EGL_CONTEXT_CLIENT_VERSION, 2, EGL14.EGL_NONE};
            context = EGL14.eglCreateContext(display, config, EGL14.EGL_NO_CONTEXT, ctxAttribs, 0);
            if (context == null || context == EGL14.EGL_NO_CONTEXT) return;

            EGL14.eglMakeCurrent(display, EGL14.EGL_NO_SURFACE, EGL14.EGL_NO_SURFACE, context);
            program = createProgram();
            texture = createTexture();
            aPos = GLES20.glGetAttribLocation(program, "aPos");
            aTex = GLES20.glGetAttribLocation(program, "aTex");
            quad = buffer(new float[]{
                -1f, -1f, 1f, -1f, -1f, 1f, 1f, 1f,
            });
            texCoord = buffer(new float[]{
                0f, 1f, 1f, 1f, 0f, 0f, 1f, 0f,
            });
        } catch (Throwable ignored) {
        }
    }

    private static FloatBuffer buffer(float[] values) {
        FloatBuffer b = ByteBuffer.allocateDirect(values.length * 4)
            .order(ByteOrder.nativeOrder()).asFloatBuffer();
        b.put(values).position(0);
        return b;
    }

    private static int createTexture() {
        int[] t = new int[1];
        GLES20.glGenTextures(1, t, 0);
        GLES20.glBindTexture(GLES20.GL_TEXTURE_2D, t[0]);
        GLES20.glTexParameteri(GLES20.GL_TEXTURE_2D, GLES20.GL_TEXTURE_MIN_FILTER, GLES20.GL_LINEAR);
        GLES20.glTexParameteri(GLES20.GL_TEXTURE_2D, GLES20.GL_TEXTURE_MAG_FILTER, GLES20.GL_LINEAR);
        GLES20.glTexParameteri(GLES20.GL_TEXTURE_2D, GLES20.GL_TEXTURE_WRAP_S, GLES20.GL_CLAMP_TO_EDGE);
        GLES20.glTexParameteri(GLES20.GL_TEXTURE_2D, GLES20.GL_TEXTURE_WRAP_T, GLES20.GL_CLAMP_TO_EDGE);
        return t[0];
    }

    private static int createProgram() {
        int vs = compile(GLES20.GL_VERTEX_SHADER,
            "attribute vec4 aPos; attribute vec2 aTex; varying vec2 vTex;" +
                "void main(){ gl_Position=aPos; vTex=aTex; }");
        int fs = compile(GLES20.GL_FRAGMENT_SHADER,
            "precision mediump float; varying vec2 vTex; uniform sampler2D sTex;" +
                "void main(){ gl_FragColor=texture2D(sTex, vTex); }");
        int p = GLES20.glCreateProgram();
        GLES20.glAttachShader(p, vs);
        GLES20.glAttachShader(p, fs);
        GLES20.glLinkProgram(p);
        GLES20.glDeleteShader(vs);
        GLES20.glDeleteShader(fs);
        return p;
    }

    private static int compile(int type, String src) {
        int s = GLES20.glCreateShader(type);
        GLES20.glShaderSource(s, src);
        GLES20.glCompileShader(s);
        return s;
    }

    private void addSurfaceOnGl(Surface surface) {
        if (context == null || config == null || surfaces.containsKey(surface)) return;
        try {
            EGLSurface egl = EGL14.eglCreateWindowSurface(display, config, surface, null, 0);
            if (egl == null || egl == EGL14.EGL_NO_SURFACE) return;
            int[] w = new int[1], h = new int[1];
            EGL14.eglQuerySurface(display, egl, EGL14.EGL_WIDTH, w, 0);
            EGL14.eglQuerySurface(display, egl, EGL14.EGL_HEIGHT, h, 0);
            if (w[0] <= 0 || h[0] <= 0) {
                EGL14.eglDestroySurface(display, egl);
                return;
            }
            surfaces.put(surface, new Holder(egl, w[0], h[0]));
        } catch (Throwable ignored) {
        }
    }

    private void renderPending() {
        frameScheduled.set(false);
        Bitmap bmp = pendingBitmap;
        long ver = pendingVersion;
        if (bmp == null || context == null || surfaces.isEmpty()) return;
        try {
            EGL14.eglMakeCurrent(display, EGL14.EGL_NO_SURFACE, EGL14.EGL_NO_SURFACE, context);
            if (ver != uploadedVersion) {
                GLES20.glBindTexture(GLES20.GL_TEXTURE_2D, texture);
                GLUtils.texImage2D(GLES20.GL_TEXTURE_2D, 0, bmp, 0);
                uploadedVersion = ver;
            }
            Iterator<Map.Entry<Surface, Holder>> it = surfaces.entrySet().iterator();
            while (it.hasNext()) {
                Map.Entry<Surface, Holder> e = it.next();
                Holder h = e.getValue();
                if (!EGL14.eglMakeCurrent(display, h.egl, h.egl, context)) {
                    removeHolder(e.getKey(), h);
                    it.remove();
                    continue;
                }
                GLES20.glViewport(0, 0, h.width, h.height);
                GLES20.glClearColor(0f, 0f, 0f, 1f);
                GLES20.glClear(GLES20.GL_COLOR_BUFFER_BIT);
                GLES20.glUseProgram(program);
                GLES20.glActiveTexture(GLES20.GL_TEXTURE0);
                GLES20.glBindTexture(GLES20.GL_TEXTURE_2D, texture);
                GLES20.glUniform1i(GLES20.glGetUniformLocation(program, "sTex"), 0);
                GLES20.glEnableVertexAttribArray(aPos);
                GLES20.glVertexAttribPointer(aPos, 2, GLES20.GL_FLOAT, false, 0, quad);
                // 预览 Surface 的处理：
                // 1) 很多相机 App（如系统相机）用 SurfaceView + setFixedSize(横向传感器尺寸)，系统靠相机缓冲的
                //    旋转变换把它竖着显示；我们的 EGL 缓冲没有那个变换，若按横向比例裁剪会又放大又压扁。
                //    这种情况下把完整竖图铺满横向缓冲，SurfaceView 显示到竖屏取景框时会正好还原，比例和取景范围都对。
                // 2) 其它情况按预览 Surface 比例居中裁剪，不拉伸。
                float bmpAspect = bmp.getWidth() / (float) bmp.getHeight();
                float viewAspect = h.width / (float) h.height;
                boolean bmpPortrait = bmpAspect < 1f;
                boolean viewPortrait = viewAspect < 1f;
                boolean sysPortrait = android.content.res.Resources.getSystem().getConfiguration().orientation
                    == android.content.res.Configuration.ORIENTATION_PORTRAIT;
                float x0 = 0f, x1 = 1f, y0 = 0f, y1 = 1f;
                if (!(bmpPortrait && !viewPortrait && sysPortrait)) {
                    float sx = 1f, sy = 1f;
                    if (bmpAspect > viewAspect) sx = viewAspect / bmpAspect;
                    else sy = bmpAspect / viewAspect;
                    x0 = (1f - sx) / 2f; x1 = 1f - x0;
                    y0 = (1f - sy) / 2f; y1 = 1f - y0;
                }
                if (VirtualCamera.shouldMirror()) { float t = x0; x0 = x1; x1 = t; }
                texCoord.clear();
                texCoord.put(new float[]{ x0, y1, x1, y1, x0, y0, x1, y0 }).position(0);
                GLES20.glEnableVertexAttribArray(aTex);
                GLES20.glVertexAttribPointer(aTex, 2, GLES20.GL_FLOAT, false, 0, texCoord);
                GLES20.glDrawArrays(GLES20.GL_TRIANGLE_STRIP, 0, 4);
                GLES20.glDisableVertexAttribArray(aPos);
                GLES20.glDisableVertexAttribArray(aTex);
                if (!EGL14.eglSwapBuffers(display, h.egl)) {
                    removeHolder(e.getKey(), h);
                    it.remove();
                }
            }
        } catch (Throwable ignored) {
        }
    }

    private void removeHolder(Surface s, Holder h) {
        runCatching(() -> EGL14.eglDestroySurface(display, h.egl));
    }

    private static void runCatching(Runnable r) {
        try { r.run(); } catch (Throwable ignored) {}
    }
}
