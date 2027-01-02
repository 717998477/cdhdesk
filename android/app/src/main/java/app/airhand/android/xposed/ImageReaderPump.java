package app.airhand.android.xposed;

import android.graphics.Bitmap;
import android.graphics.Matrix;
import android.graphics.Paint;
import java.io.ByteArrayOutputStream;
import android.graphics.ImageFormat;
import android.media.Image;
import android.media.ImageReader;
import android.media.ImageWriter;
import android.view.Surface;

import java.nio.ByteBuffer;
import java.util.HashMap;
import java.util.Map;

/**
 * 记录目标 App 创建的 ImageReader；当它的 Surface 被加入相机请求时，
 * 用 ImageWriter 把最新的本机摄像头画面塞进去，供 App 拍照 / 分析使用。
 */
final class ImageReaderPump {
    private static final Map<Surface, Meta> metas = new HashMap<>();
    private static final Map<Surface, Pump> pumps = new HashMap<>();

    private static final class Meta {
        final ImageReader reader;
        final int width;
        final int height;
        final int format;
        final int maxImages;

        Meta(ImageReader reader, int width, int height, int format, int maxImages) {
            this.reader = reader;
            this.width = width;
            this.height = height;
            this.format = format;
            this.maxImages = maxImages;
        }
    }

    static synchronized void register(ImageReader reader, int width, int height, int format, int maxImages) {
        if (format != ImageFormat.JPEG && format != ImageFormat.YUV_420_888) return;
        Surface s = reader.getSurface();
        if (s != null) metas.put(s, new Meta(reader, width, height, format, maxImages));
    }

    /** 这个 Surface 是不是由相机使用的 ImageReader；是的话启动灌帧线程并返回 true */
    static synchronized boolean attach(Surface surface) {
        if (surface == null) return false;
        Meta m = metas.get(surface);
        if (m == null) return false;
        if (!pumps.containsKey(surface)) {
            Pump p = new Pump(surface, m);
            pumps.put(surface, p);
            p.start();
        }
        return true;
    }

    private static final class Pump {
        private final Surface surface;
        private final Meta meta;
        private volatile long lastVersion = -1;

        Pump(Surface surface, Meta meta) {
            this.surface = surface;
            this.meta = meta;
        }

        void start() {
            Thread t = new Thread(this::run, "airhand-vcam-reader");
            t.setDaemon(true);
            t.start();
        }

        private void run() {
            ImageWriter writer = null;
            try {
                while (true) {
                    long version;
                    while (true) {
                        if (!VirtualCamera.active()) {
                            Thread.sleep(30);
                            continue;
                        }
                        version = VirtualCamera.frameVersion();
                        if (version != lastVersion && VirtualCamera.latestBitmap() != null && VirtualCamera.latestJpeg() != null) break;
                        Thread.sleep(15);
                    }
                    lastVersion = version;
                    if (writer == null) {
                        writer = ImageWriter.newInstance(meta.reader.getSurface(), meta.maxImages);
                    }
                    Image image = writer.dequeueInputImage();
                    if (image == null) continue;
                    byte[] jpeg = VirtualCamera.latestJpeg();
                    Bitmap bmp = VirtualCamera.latestBitmap();
                    if (jpeg == null || bmp == null) {
                        try { image.close(); } catch (Throwable ignored) {}
                        continue;
                    }
                    boolean ok = false;
                    try {
                        // 统一把注入帧转成目标摄像头流的方向和比例（不拉伸），否则人脸会变形导致识别失败
                        Bitmap fitted = fitToReader(bmp, meta.width, meta.height);
                        if (meta.format == ImageFormat.JPEG) ok = fillJpeg(image, jpeg, fitted);
                        else if (meta.format == ImageFormat.YUV_420_888) ok = fillYuv(image, fitted, meta.width, meta.height);
                        if (fitted != null && fitted != bmp) fitted.recycle();
                    } catch (Throwable ignored) {
                    }
                    try {
                        if (ok) writer.queueInputImage(image);
                        else image.close();
                    } catch (Throwable ignored) {
                    }
                }
            } catch (Throwable ignored) {
                // 目标 App 释放了 reader 或 surface 失效：线程退出即可，下次打开相机重新注册
            } finally {
                if (writer != null) {
                    try { writer.close(); } catch (Throwable ignored) {}
                }
            }
        }

        private boolean fillJpeg(Image image, byte[] jpeg, Bitmap fitted) {
            if (image.getPlanes() == null || image.getPlanes().length == 0) return false;
            ByteBuffer buf = image.getPlanes()[0].getBuffer();
            byte[] data = jpeg;
            // 目标 App 的拍照缓冲区按它请求的尺寸分配：JPEG 尺寸/方向不一致或塞不下时会拉伸/花屏。
            // 统一重新压缩成与 ImageReader 一致的尺寸（保持比例，不拉伸）。
            if (fitted != null) {
                try {
                    ByteArrayOutputStream bos = new ByteArrayOutputStream();
                    int q = 80;
                    fitted.compress(Bitmap.CompressFormat.JPEG, q, bos);
                    while (bos.size() > buf.capacity() && q > 10) {
                        bos.reset(); q -= 10;
                        fitted.compress(Bitmap.CompressFormat.JPEG, q, bos);
                    }
                    if (bos.size() <= buf.capacity()) data = bos.toByteArray();
                } catch (Throwable ignored) {
                }
            }
            if (data.length > buf.capacity()) return false;
            buf.clear();
            buf.put(data);
            buf.position(0);
            buf.limit(data.length);
            return true;
        }

        /** 旋转到目标摄像头流的原始方向（目标 App 会按传感器方向再转正），再等比缩放完整放进目标尺寸（不裁剪、不拉伸，不够的地方留黑边）。 */
        private static Bitmap fitToReader(Bitmap src, int width, int height) {
            if (src == null || width <= 0 || height <= 0) return src;
            boolean srcPortrait = src.getHeight() > src.getWidth();
            boolean dstPortrait = height > width;
            Bitmap oriented = src;
            if (srcPortrait != dstPortrait) {
                int sensor = VirtualCamera.targetSensorOrientation();
                int deg;
                if (!dstPortrait) {
                    // 竖图 -> 横向传感器缓冲：逆着传感器方向转回原始缓冲
                    deg = (360 - sensor) % 360;
                    if (deg != 90 && deg != 270) deg = 90;
                } else {
                    deg = sensor;
                    if (deg != 90 && deg != 270) deg = 90;
                }
                Matrix m = new Matrix();
                m.postRotate(deg);
                oriented = Bitmap.createBitmap(src, 0, 0, src.getWidth(), src.getHeight(), m, true);
            }
            if (VirtualCamera.shouldMirror()) {
                Matrix flip = new Matrix();
                flip.postScale(-1f, 1f);
                Bitmap mirrored = Bitmap.createBitmap(oriented, 0, 0, oriented.getWidth(), oriented.getHeight(), flip, true);
                if (mirrored != oriented) {
                    if (oriented != src) oriented.recycle();
                    oriented = mirrored;
                }
            }
            float scale = Math.min(width / (float) oriented.getWidth(), height / (float) oriented.getHeight());
            int dw = Math.max(1, Math.round(oriented.getWidth() * scale));
            int dh = Math.max(1, Math.round(oriented.getHeight() * scale));
            int left = (width - dw) / 2;
            int top = (height - dh) / 2;
            Bitmap out = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888);
            android.graphics.Canvas c = new android.graphics.Canvas(out);
            c.drawColor(android.graphics.Color.BLACK);
            android.graphics.Rect srcRect = new android.graphics.Rect(0, 0, oriented.getWidth(), oriented.getHeight());
            android.graphics.Rect dstRect = new android.graphics.Rect(left, top, left + dw, top + dh);
            c.drawBitmap(oriented, srcRect, dstRect, new Paint(Paint.FILTER_BITMAP_FLAG));
            if (oriented != src) oriented.recycle();
            return out;
        }

        private boolean fillYuv(Image image, Bitmap src, int width, int height) {
            Bitmap bmp = src;
            if (src.getWidth() != width || src.getHeight() != height) {
                // 理论上 fitToReader 已缩放到目标尺寸；万一不等比缩放也保持比例用 center-crop
                bmp = fitToReader(src, width, height);
            }
            int[] pixels = new int[width * height];
            bmp.getPixels(pixels, 0, width, 0, 0, width, height);
            Image.Plane[] planes = image.getPlanes();
            if (planes == null || planes.length < 3) return false;
            ByteBuffer yBuf = planes[0].getBuffer();
            ByteBuffer uBuf = planes[1].getBuffer();
            ByteBuffer vBuf = planes[2].getBuffer();
            int yRow = planes[0].getRowStride(), yPix = planes[0].getPixelStride();
            int uRow = planes[1].getRowStride(), uPix = planes[1].getPixelStride();
            int vRow = planes[2].getRowStride(), vPix = planes[2].getPixelStride();
            yBuf.clear();
            uBuf.clear();
            vBuf.clear();
            for (int y = 0; y < height; y++) {
                int yi = y * width;
                for (int x = 0; x < width; x++) {
                    int c = pixels[yi + x];
                    int r = (c >> 16) & 0xFF;
                    int g = (c >> 8) & 0xFF;
                    int b = c & 0xFF;
                    int yv = ((66 * r + 129 * g + 25 * b + 128) >> 8) + 16;
                    yBuf.put(y * yRow + x * yPix, (byte) Math.min(235, Math.max(16, yv)));
                }
            }
            for (int y = 0; y < height; y += 2) {
                for (int x = 0; x < width; x += 2) {
                    int c = pixels[y * width + x];
                    int r = (c >> 16) & 0xFF;
                    int g = (c >> 8) & 0xFF;
                    int b = c & 0xFF;
                    int uv = ((-38 * r - 74 * g + 112 * b + 128) >> 8) + 128;
                    int vv = ((112 * r - 94 * g - 18 * b + 128) >> 8) + 128;
                    int uy = (y / 2) * uRow;
                    int ux = x / 2;
                    if (uy + ux * uPix < uBuf.capacity()) uBuf.put(uy + ux * uPix, (byte) Math.min(240, Math.max(16, uv)));
                    int vy = (y / 2) * vRow;
                    if (vy + ux * vPix < vBuf.capacity()) vBuf.put(vy + ux * vPix, (byte) Math.min(240, Math.max(16, vv)));
                }
            }
            return true;
        }
    }
}
