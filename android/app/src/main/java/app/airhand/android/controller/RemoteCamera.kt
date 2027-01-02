package app.airhand.android.controller

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.ImageFormat
import android.hardware.camera2.CameraCaptureSession
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraDevice
import android.hardware.camera2.CameraManager
import android.hardware.camera2.CaptureRequest
import android.media.ImageReader
import android.os.Handler
import android.os.HandlerThread
import android.util.Log
import android.media.ExifInterface
import android.view.WindowManager
import android.content.res.Configuration
import app.airhand.android.core.CameraState
import app.airhand.android.core.Native
import app.airhand.android.data.CameraOrientation
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.math.abs

/**
 * 把本机摄像头作为远程电脑的摄像头（反向 USB 视频）。
 *
 * 和 [RemoteMic] 一样，用户的开关和实际采集分开：打开后先等对方把虚拟摄像头插好（ready），
 * 对方的程序开始读画面（streaming）时才真正打开 Camera2，避免一直占用相机。
 */
internal class RemoteCamera(
    private val allowed: () -> Boolean,
    private val command: (Int) -> Boolean,
    private val start: (Capture) -> Unit,
    /** 被控端是手机（Android/iOS）：摄像头画面按控制端手机的竖屏/横屏方向输出，避免竖屏时画面横着。 */
    private val phoneTarget: () -> Boolean = { false },
    /** 画面方向：自动跟随手机旋转，或锁定竖屏/横屏。 */
    private val orientation: () -> CameraOrientation = { CameraOrientation.AUTO },
    /** 输出分辨率（横屏基准宽×高）。 */
    private val resolution: () -> Pair<Int, Int> = { 1280 to 720 },
) {
    enum class Failure { DENIED, NO_CAMERA, RECORDING, REMOTE }

    data class Status(
        val host: CameraState = CameraState.UNSUPPORTED,
        val detail: String? = null,
        val enabled: Boolean = false,
        val live: Boolean = false,
        val failure: Failure? = null,
        /** 使用前置摄像头；默认后置。切换时如果正在共享会原地重启采集，不打断对方的虚拟摄像头。 */
        val front: Boolean = false,
    )

    private val _status = MutableStateFlow(Status())
    val status = _status.asStateFlow()
    private var generation = 0
    @Volatile private var capture: Capture? = null

    fun canOpen() = allowed() && !status.value.enabled && status.value.host == CameraState.AVAILABLE

    /** 打开摄像头转发；调用前应已经拿到 CAMERA 权限。 */
    @Synchronized
    fun open(): Boolean {
        if (!canOpen()) return false
        generation = if (generation == Int.MAX_VALUE) 1 else generation + 1
        val g = generation
        if (!command(g)) {
            generation = 0
            update(status.value.copy(enabled = false, live = false, failure = Failure.REMOTE))
            return false
        }
        update(status.value.copy(enabled = true, live = false, failure = null))
        return true
    }

    @Synchronized
    fun failDenied() {
        if (status.value.enabled) return
        update(status.value.copy(failure = Failure.DENIED))
    }

    /** 对方报告状态（generation 0 是对方能力/设备状态，其余对应一次打开）。 */
    @Synchronized
    fun offer(gen: Int, host: CameraState, detail: String?) {
        val old = status.value
        if (gen == 0) {
            // 能力公告（0 代 Available）不覆盖正在进行的转发状态
            if (old.enabled && host == CameraState.AVAILABLE &&
                (old.host == CameraState.READY || old.host == CameraState.STREAMING)) return
            val interrupted = old.enabled && host != CameraState.AVAILABLE &&
                host != CameraState.READY && host != CameraState.STREAMING
            if (interrupted) {
                clearCapture()
                generation = 0
                command(0)
                update(old.copy(host = host, detail = detail, enabled = false, live = false, failure = Failure.REMOTE))
            } else {
                update(old.copy(host = host, detail = detail))
            }
            return
        }
        if (!old.enabled || gen != generation) return
        when (host) {
            CameraState.READY -> {
                clearCapture()
                update(old.copy(host = host, enabled = true, live = false, failure = null))
            }
            CameraState.STREAMING -> {
                update(old.copy(host = host, enabled = true, live = true, failure = null))
                if (capture == null) {
                    val c = Capture(generation, old.front, phoneTarget(), orientation, resolution)
                    capture = c
                    start(c)
                }
            }
            else -> {
                clearCapture()
                generation = 0
                command(0)
                update(old.copy(host = host, enabled = false, live = false, failure = Failure.REMOTE))
            }
        }
    }

    /**
     * 切换前置/后置。正在出画面时只换本机采集镜头（沿用同一个 remote generation，
     * 对方虚拟摄像头保持打开，不会黑屏重来）；还没开始采集时只记住选择。
     */
    @Synchronized
    fun setFront(front: Boolean) {
        val old = status.value
        if (old.front == front) return
        val next = old.copy(front = front)
        if (old.enabled && generation != 0 && old.host == CameraState.STREAMING) {
            clearCapture()
            update(next)
            val c = Capture(generation, front, phoneTarget(), orientation, resolution)
            capture = c
            start(c)
        } else {
            update(next)
        }
    }

    @Synchronized
    fun stop(reset: Boolean = false) {
        if (generation != 0 && status.value.enabled) command(0)
        generation = 0
        clearCapture()
        val old = status.value
        update(if (reset) Status() else Status(old.host, old.detail, front = old.front))
    }

    private fun clearCapture() {
        capture?.stopAction?.invoke()
        capture = null
    }

    private fun update(next: Status) {
        _status.value = next
    }

    /** 一次打开对应的采集；关掉重开后旧采集的帧和错误都不能落到新的转发里。 */
    inner class Capture(
        val tunnelGeneration: Int,
        val front: Boolean = false,
        val phoneTarget: Boolean = false,
        val orientationMode: () -> CameraOrientation = { CameraOrientation.AUTO },
        val resolutionMode: () -> Pair<Int, Int> = { 1280 to 720 },
    ) {
        val running get() = capture === this && allowed()
        @Volatile var stopAction: (() -> Unit)? = null

        fun failed(reason: Failure) = synchronized(this@RemoteCamera) {
            if (capture !== this) return@synchronized
            stopAction?.invoke()
            capture = null
            generation = 0
            command(0)
            update(status.value.copy(enabled = false, live = false, failure = reason))
        }
    }

}

/** 在单独的 HandlerThread 上用 Camera2 取 JPEG 帧，约 12 fps，1280×720 左右、质量 78。 */
internal fun RemoteCamera.Capture.capture(context: Context, handle: Long, sid: Int) {
    val outer = this
    if (!running) return
    if (context.checkSelfPermission(Manifest.permission.CAMERA) != PackageManager.PERMISSION_GRANTED) {
        failed(RemoteCamera.Failure.DENIED)
        return
    }
    val manager = context.getSystemService(Context.CAMERA_SERVICE) as? CameraManager ?: run {
        failed(RemoteCamera.Failure.NO_CAMERA)
        return
    }
    val thread = HandlerThread("airhand-camera").apply { start() }
    val handler = Handler(thread.looper)
    var device: CameraDevice? = null
    var session: CameraCaptureSession? = null
    var reader: ImageReader? = null
    val closed = AtomicBoolean(false)
    fun cleanup() {
        if (!closed.compareAndSet(false, true)) return
        runCatching { session?.close() }
        runCatching { device?.close() }
        runCatching { reader?.close() }
        thread.quitSafely()
    }
    stopAction = { handler.post { cleanup() } }

    try {
        val wantedFacing = if (front) CameraCharacteristics.LENS_FACING_FRONT else CameraCharacteristics.LENS_FACING_BACK
        val candidates = manager.cameraIdList.mapNotNull { id ->
            val c = runCatching { manager.getCameraCharacteristics(id) }.getOrNull() ?: return@mapNotNull null
            val s = c.get(CameraCharacteristics.SCALER_STREAM_CONFIGURATION_MAP)
                ?.getOutputSizes(ImageFormat.JPEG).orEmpty()
            if (s.isEmpty()) null else Triple(id, c, s)
        }
        // 优先要求的朝向；这台设备没有该朝向（或它不支持 JPEG）时退回任意可用镜头。
        val picked = candidates.firstOrNull { (_, c, _) ->
            c.get(CameraCharacteristics.LENS_FACING) == wantedFacing
        } ?: candidates.firstOrNull()
        if (picked == null) {
            failed(RemoteCamera.Failure.NO_CAMERA)
            cleanup()
            return
        }
        val (cameraId, chars, sizes) = picked
        val req0 = resolutionMode()
        val reqLong = maxOf(req0.first, req0.second).coerceIn(160, 3840)
        val reqShort = minOf(req0.first, req0.second).coerceIn(160, 3840)
        val reqArea = reqLong.toLong() * reqShort.toLong()
        val reqRatio = reqLong.toFloat() / reqShort.toFloat()
        val size = sizes.minByOrNull { s ->
            val sw = maxOf(s.width, s.height).toFloat()
            val sh = minOf(s.width, s.height).toFloat()
            val aspectDiff = abs(sw / sh - reqRatio) * 1_000_000f
            abs(sw.toLong() * sh.toLong() - reqArea) + aspectDiff.toLong()
        }
        if (size == null) {
            failed(RemoteCamera.Failure.NO_CAMERA)
            cleanup()
            return
        }
        val facing = chars.get(CameraCharacteristics.LENS_FACING) ?: CameraCharacteristics.LENS_FACING_BACK
        val sensorOrientation = chars.get(CameraCharacteristics.SENSOR_ORIENTATION) ?: 0
        fun wantPortraitNow(): Boolean = when (orientationMode()) {
            CameraOrientation.AUTO -> context.resources.configuration.orientation == Configuration.ORIENTATION_PORTRAIT
            CameraOrientation.PORTRAIT -> true
            CameraOrientation.LANDSCAPE -> false
        }
        fun jpegOrientationNow(): Int {
            val disp = displayRotationDegrees(context)
            // 锁定方向时按锁定后的屏幕方向计算（竖屏 0°，横屏 90°，横向拿手机时用实际方向保持正立）
            val rot = if (wantPortraitNow()) 0 else if (disp == 0) 90 else disp
            return if (facing == CameraCharacteristics.LENS_FACING_FRONT) {
                (sensorOrientation + rot) % 360
            } else {
                (sensorOrientation - rot + 360) % 360
            }
        }
        val imageReader = ImageReader.newInstance(size.width, size.height, ImageFormat.JPEG, 2)
        reader = imageReader
        val surface = imageReader.surface

        fun schedule() {
            val s = session ?: return
            val d = device ?: return
            if (!running || closed.get()) return
            val px = resolutionMode().first.toLong() * resolutionMode().second.toLong()
            val interval = when {
                px >= 3840L * 2160L -> 320L
                px >= 2560L * 1440L -> 200L
                px >= 1920L * 1080L -> 130L
                else -> FRAME_INTERVAL_MS
            }
            handler.postDelayed({
                if (!running || closed.get()) return@postDelayed
                try {
                    val req = d.createCaptureRequest(CameraDevice.TEMPLATE_PREVIEW)
                    req.addTarget(surface)
                    req.set(CaptureRequest.CONTROL_MODE, CaptureRequest.CONTROL_MODE_AUTO)
                    req.set(CaptureRequest.JPEG_ORIENTATION, jpegOrientationNow())
                    req.set(CaptureRequest.JPEG_QUALITY, 78.toByte())
                    val af = chars.get(CameraCharacteristics.CONTROL_AF_AVAILABLE_MODES)
                    if (af != null && af.any { it == CaptureRequest.CONTROL_AF_MODE_CONTINUOUS_PICTURE }) {
                        req.set(CaptureRequest.CONTROL_AF_MODE, CaptureRequest.CONTROL_AF_MODE_CONTINUOUS_PICTURE)
                    }
                    s.capture(req.build(), null, handler)
                } catch (e: Exception) {
                    if (running) {
                        Log.w("airhand", "camera capture failed", e)
                        failed(RemoteCamera.Failure.RECORDING)
                        cleanup()
                    }
                }
            }, interval)
        }

        imageReader.setOnImageAvailableListener({ r ->
            val image = try { r.acquireLatestImage() } catch (e: Exception) { null } ?: return@setOnImageAvailableListener
            try {
                val buf = image.planes[0].buffer
                var bytes = ByteArray(buf.remaining())
                buf.get(bytes)
                // 被控端是手机：按自动/锁定方向输出。竖屏给 720×1280 的竖图，横屏给 1280×720，
                // 并显式旋转像素、居中裁剪，避免预览里画面横着或被拉伸。
                // 控制电脑：虚拟摄像头固定 1280×720，竖屏时等比居中加黑边，画面保持正立不横着。
                val portrait = wantPortraitNow()
                bytes = if (phoneTarget) {
                    fitPhoneFrame(bytes, portrait, jpegOrientationNow(), resolutionMode()) ?: bytes
                } else {
                    fitWebcamFrame(bytes, portrait, jpegOrientationNow(), resolutionMode()) ?: bytes
                }
                // 给手机被控端标记源镜头是不是前置：前置画面在本地预览里是左右镜像的，
                // 被控端如果开的是“后置”相机（App 不会自动镜像），模块据此把画面镜像回来，
                // 让远程预览和本地前置预览左右一致。标记接在 JPEG 结束符之后，解码器会忽略。
                if (phoneTarget && facing == CameraCharacteristics.LENS_FACING_FRONT && bytes.size + 5 <= MAX_CAMERA_FRAME) {
                    bytes += byteArrayOf('A'.code.toByte(), 'H'.code.toByte(), 'M'.code.toByte(), '1'.code.toByte(), 1)
                } else if (phoneTarget && bytes.size + 5 <= MAX_CAMERA_FRAME) {
                    bytes += byteArrayOf('A'.code.toByte(), 'H'.code.toByte(), 'M'.code.toByte(), '1'.code.toByte(), 0)
                }
                val jpegEnd = bytes.size - (if (phoneTarget) 5 else 0)
                if (bytes.size <= MAX_CAMERA_FRAME && bytes.size >= 4 &&
                    bytes[0] == 0xFF.toByte() && bytes[1] == 0xD8.toByte() &&
                    bytes[jpegEnd - 2] == 0xFF.toByte() && bytes[jpegEnd - 1] == 0xD9.toByte()
                ) {
                    if (outer.running) Native.ctlCamera(handle, sid, outer.tunnelGeneration, bytes)
                }
            } catch (e: Exception) {
                Log.w("airhand", "camera frame failed", e)
            } finally {
                runCatching { image.close() }
            }
            schedule()
        }, handler)

        manager.openCamera(cameraId, object : CameraDevice.StateCallback() {
            override fun onOpened(cam: CameraDevice) {
                if (!running || closed.get()) {
                    runCatching { cam.close() }
                    cleanup()
                    return
                }
                device = cam
                try {
                    @Suppress("DEPRECATION")
                    cam.createCaptureSession(listOf(surface), object : CameraCaptureSession.StateCallback() {
                        override fun onConfigured(s: CameraCaptureSession) {
                            if (!running || closed.get()) {
                                runCatching { s.close() }
                                cleanup()
                                return
                            }
                            session = s
                            schedule()
                        }
                        override fun onConfigureFailed(s: CameraCaptureSession) {
                            if (running) {
                                failed(RemoteCamera.Failure.RECORDING)
                                cleanup()
                            }
                        }
                    }, handler)
                } catch (e: Exception) {
                    Log.w("airhand", "camera session failed", e)
                    if (running) {
                        failed(RemoteCamera.Failure.RECORDING)
                        cleanup()
                    }
                }
            }

            override fun onDisconnected(cam: CameraDevice) {
                runCatching { cam.close() }
                cleanup()
                if (running) failed(RemoteCamera.Failure.RECORDING)
            }

            override fun onError(cam: CameraDevice, error: Int) {
                runCatching { cam.close() }
                cleanup()
                if (running) failed(RemoteCamera.Failure.RECORDING)
            }
        }, handler)
    } catch (e: SecurityException) {
        failed(RemoteCamera.Failure.DENIED)
        cleanup()
    } catch (e: Exception) {
        Log.w("airhand", "camera open failed", e)
        if (running) failed(RemoteCamera.Failure.NO_CAMERA)
        cleanup()
    }
}

private const val FRAME_INTERVAL_MS = 80L


/** 把相机输出的任意尺寸 JPEG 居中裁成 16:9，缩放到 1280×720 并重新压缩为质量 78 的 baseline JPEG。 */
private fun fit720(jpeg: ByteArray): ByteArray? {
    return try {
        val src = BitmapFactory.decodeByteArray(jpeg, 0, jpeg.size) ?: return null
        val targetRatio = 1280f / 720f
        val srcRatio = src.width.toFloat() / src.height.toFloat()
        val cropW: Int
        val cropH: Int
        if (srcRatio > targetRatio) {
            cropH = src.height
            cropW = (src.height * targetRatio).toInt().coerceAtMost(src.width)
        } else {
            cropW = src.width
            cropH = (src.width / targetRatio).toInt().coerceAtMost(src.height)
        }
        val cropped = Bitmap.createBitmap(src, (src.width - cropW) / 2, (src.height - cropH) / 2, cropW, cropH)
        val scaled = Bitmap.createScaledBitmap(cropped, 1280, 720, true)
        val out = ByteArrayOutputStream()
        scaled.compress(Bitmap.CompressFormat.JPEG, 78, out)
        if (scaled !== cropped) scaled.recycle()
        if (cropped !== src) cropped.recycle()
        src.recycle()
        out.toByteArray()
    } catch (e: Exception) {
        Log.w("airhand", "camera resize failed", e)
        null
    }
}

/** 控制端手机屏幕当前旋转角度：0/90/180/270。 */
private fun displayRotationDegrees(context: Context): Int {
    return try {
        val wm = context.getSystemService(Context.WINDOW_SERVICE) as WindowManager
        @Suppress("DEPRECATION")
        wm.defaultDisplay.rotation * 90
    } catch (_: Throwable) {
        0
    }
}

/** 把解码后的位图按 EXIF 和传感器方向转正，并转为目标竖/横方向。 */
private fun orientBitmap(jpeg: ByteArray, wantPortrait: Boolean, rotationDeg: Int): Bitmap? {
    var bmp = BitmapFactory.decodeByteArray(jpeg, 0, jpeg.size) ?: return null
    // 1. 应用 EXIF 方向（Camera2 的 JPEG_ORIENTATION 多数机型写在 EXIF 里，BitmapFactory 不会自动转）
    val exifDeg = try {
        val exif = ExifInterface(ByteArrayInputStream(jpeg))
        when (exif.getAttributeInt(ExifInterface.TAG_ORIENTATION, ExifInterface.ORIENTATION_NORMAL)) {
            ExifInterface.ORIENTATION_ROTATE_90 -> 90
            ExifInterface.ORIENTATION_ROTATE_180 -> 180
            ExifInterface.ORIENTATION_ROTATE_270 -> 270
            else -> 0
        }
    } catch (_: Throwable) { 0 }
    if (exifDeg != 0) {
        val m = android.graphics.Matrix().apply { postRotate(exifDeg.toFloat()) }
        val rotated = Bitmap.createBitmap(bmp, 0, 0, bmp.width, bmp.height, m, true)
        if (rotated !== bmp) { bmp.recycle(); bmp = rotated }
    }
    // 2. 如果形状和目标方向不一致（如像素没有被 HAL 旋转），按传感器方向转正
    if ((wantPortrait && bmp.width > bmp.height) || (!wantPortrait && bmp.height > bmp.width)) {
        val deg = if (rotationDeg == 90 || rotationDeg == 270) rotationDeg else 90
        val m = android.graphics.Matrix().apply { postRotate(deg.toFloat()) }
        val rotated = Bitmap.createBitmap(bmp, 0, 0, bmp.width, bmp.height, m, true)
        if (rotated !== bmp) { bmp.recycle(); bmp = rotated }
    }
    return bmp
}

/**
 * 手机到手机的摄像头帧：只转正、等比缩小，不再预先裁成 9:16。
 * 保留相机原始画幅（常见 3:4 竖拍 / 4:3 横拍），被控端相机的取景范围才和控制端本地相机一致，不会一圈圈放大。
 */
private fun fitPhoneFrame(jpeg: ByteArray, portrait: Boolean, rotationDeg: Int, res: Pair<Int, Int>): ByteArray? {
    return try {
        val bmp = orientBitmap(jpeg, portrait, rotationDeg) ?: return null
        val baseW = res.first.coerceIn(160, 3840).let { (it + 1) and 1.inv() }
        val baseH = res.second.coerceIn(160, 3840).let { (it + 1) and 1.inv() }
        val maxDim = maxOf(baseW, baseH)
        val w = bmp.width
        val h = bmp.height
        val scale = minOf(maxDim.toFloat() / maxOf(w, h), 1f)
        val outW = ((w * scale).toInt().coerceAtLeast(160) + 1) and 1.inv()
        val outH = ((h * scale).toInt().coerceAtLeast(160) + 1) and 1.inv()
        val scaled = if (outW != w || outH != h) Bitmap.createScaledBitmap(bmp, outW, outH, true) else bmp
        if (scaled !== bmp) bmp.recycle()
        val out = ByteArrayOutputStream()
        // 协议单帧上限 4MB：高分辨率时逐级降质量，仍超限则等比缩小
        var q = 78
        scaled.compress(Bitmap.CompressFormat.JPEG, q, out)
        while (out.size() > MAX_CAMERA_FRAME && q > 28) {
            out.reset(); q -= 8
            scaled.compress(Bitmap.CompressFormat.JPEG, q, out)
        }
        var finalBmp = scaled
        var finalOut = out
        while (finalOut.size() > MAX_CAMERA_FRAME) {
            val nw = (finalBmp.width * 3 / 4).coerceAtLeast(160)
            val nh = (finalBmp.height * 3 / 4).coerceAtLeast(160)
            val smaller = Bitmap.createScaledBitmap(finalBmp, nw, nh, true)
            if (smaller !== finalBmp) finalBmp.recycle()
            finalBmp = smaller
            finalOut = ByteArrayOutputStream()
            finalBmp.compress(Bitmap.CompressFormat.JPEG, 50, finalOut)
        }
        if (finalBmp !== scaled) finalBmp.recycle()
        finalOut.toByteArray()
    } catch (e: Exception) {
        Log.w("airhand", "phone camera orient failed", e)
        null
    }
}

/**
 * 控制电脑的虚拟 UVC 摄像头：按用户选择的分辨率（最高 4K）输出。
 * 内容方向和画布方向一致时居中裁剪铺满；不一致时等比缩放居中加黑边（保持正立、不拉伸）。
 */
private fun fitWebcamFrame(jpeg: ByteArray, portrait: Boolean, rotationDeg: Int, res: Pair<Int, Int>): ByteArray? {
    return try {
        val bmp = orientBitmap(jpeg, portrait, rotationDeg) ?: return null
        val cw = res.first.coerceIn(160, 3840).let { (it + 1) and 1.inv() }
        val ch = res.second.coerceIn(160, 3840).let { (it + 1) and 1.inv() }
        val canvas = Bitmap.createBitmap(cw, ch, Bitmap.Config.ARGB_8888)
        val canvasBitmap = android.graphics.Canvas(canvas)
        canvasBitmap.drawColor(android.graphics.Color.BLACK)
        val contentPortrait = bmp.height > bmp.width
        val canvasPortrait = ch > cw
        val paint = android.graphics.Paint(android.graphics.Paint.FILTER_BITMAP_FLAG)
        if (contentPortrait == canvasPortrait) {
            // 同方向：居中裁剪铺满，不拉伸
            val srcRatio = bmp.width / bmp.height.toFloat()
            val dstRatio = cw / ch.toFloat()
            val cropW: Int
            val cropH: Int
            if (srcRatio > dstRatio) {
                cropH = bmp.height
                cropW = Math.max(1, Math.round(bmp.height * dstRatio))
            } else {
                cropW = bmp.width
                cropH = Math.max(1, Math.round(bmp.width / dstRatio))
            }
            val sx = (bmp.width - cropW) / 2
            val sy = (bmp.height - cropH) / 2
            canvasBitmap.drawBitmap(bmp, android.graphics.Rect(sx, sy, sx + cropW, sy + cropH), android.graphics.Rect(0, 0, cw, ch), paint)
        } else {
            // 方向不同（例如手机竖屏传给横屏 UVC）：等比缩放居中，两侧/上下加黑边
            val scale = minOf(cw / bmp.width.toFloat(), ch / bmp.height.toFloat())
            val dw = Math.max(1, Math.round(bmp.width * scale))
            val dh = Math.max(1, Math.round(bmp.height * scale))
            val dst = android.graphics.Rect((cw - dw) / 2, (ch - dh) / 2, (cw + dw) / 2, (ch + dh) / 2)
            canvasBitmap.drawBitmap(bmp, null, dst, paint)
        }
        val out = ByteArrayOutputStream()
        var q = 78
        canvas.compress(Bitmap.CompressFormat.JPEG, q, out)
        while (out.size() > MAX_CAMERA_FRAME && q > 8) {
            out.reset(); q -= 6
            canvas.compress(Bitmap.CompressFormat.JPEG, q, out)
        }
        canvas.recycle()
        bmp.recycle()
        out.toByteArray()
    } catch (e: Exception) {
        Log.w("airhand", "webcam camera orient failed", e)
        null
    }
}

private const val MAX_CAMERA_FRAME = 4 * 1024 * 1024
