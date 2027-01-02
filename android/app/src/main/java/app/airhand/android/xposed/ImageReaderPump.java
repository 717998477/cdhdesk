package app.airhand.android.xposed;

import android.graphics.Bitmap;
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
                        if (meta.format == ImageFormat.JPEG) ok = fillJpeg(image, jpeg);
                        else if (meta.format == ImageFormat.YUV_420_888) ok = fillYuv(image, bmp, meta.width, meta.height);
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

        private boolean fillJpeg(Image image, byte[] jpeg) {
            if (image.getPlanes() == null || image.getPlanes().length == 0) return false;
            ByteBuffer buf = image.getPlanes()[0].getBuffer();
            byte[] data = jpeg;
            if (data.length > buf.capacity()) {
                // 目标 App 的拍照缓冲区比当前共享分辨率小：按 ImageReader 尺寸重新压缩后再塞入
                try {
                    Bitmap bmp = VirtualCamera.latestBitmap();
                    if (bmp == null) return false;
                    Bitmap scaled = Bitmap.createScaledBitmap(bmp, meta.width, meta.height, true);
                    ByteArrayOutputStream bos = new ByteArrayOutputStream();
                    scaled.compress(Bitmap.CompressFormat.JPEG, 70, bos);
                    if (scaled != bmp) scaled.recycle();
                    data = bos.toByteArray();
                } catch (Throwable ignored) {
                    return false;
                }
                if (data.length > buf.capacity()) return false;
            }
            buf.clear();
            buf.put(data);
            buf.position(0);
            buf.limit(data.length);
            return true;
        }

        private boolean fillYuv(Image image, Bitmap src, int width, int height) {
            Bitmap bmp = src;
            if (src.getWidth() != width || src.getHeight() != height) {
                bmp = Bitmap.createScaledBitmap(src, width, height, true);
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
