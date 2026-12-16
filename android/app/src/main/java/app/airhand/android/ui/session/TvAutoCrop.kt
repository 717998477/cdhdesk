package app.airhand.android.ui.session

import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.view.PixelCopy
import android.view.Surface
import androidx.core.graphics.createBitmap
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.withContext
import kotlin.coroutines.resume
import kotlin.coroutines.suspendCoroutine
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.min

// 横竖屏都留足采样点：竖着的 20:9 手机上，横向视频可能只占中间四分之一。
private const val SIZE = 192
private const val TICK_MS = 300L
private val RETRY_MS = longArrayOf(1_200, 3_600)

/** 缩略图里的有效区域，右边和下边不含。 */
internal data class TvCrop(val left: Int, val top: Int, val right: Int, val bottom: Int) {
    data class Frame(val left: Float, val top: Float, val width: Float, val height: Float)

    /** 还原原视频的宽高比，把有效区域的中心对准电视中心。返回整个 Surface 的位置和大小。 */
    fun frame(videoW: Int, videoH: Int, viewW: Int, viewH: Int): Frame {
        val cols = right - left
        val rows = bottom - top
        val sx = viewW.toFloat() * SIZE / (videoW * cols)
        val sy = viewH.toFloat() * SIZE / (videoH * rows)
        val fit = min(sx, sy)
        // 真正的边界可能落在采样格中间。铺满时只在有黑边的方向两端各多裁半格，避免残留细黑线。
        fun cover(s: Float, span: Int) = if (span == SIZE) s else s * span / (span - 1)
        // 有黑边时尽量铺满（包括 4:3、宽银幕视频）。没检测到黑边，或铺满会裁掉超过约
        // 四分之一的内容（尤其是手机竖屏）时，按比例放到能完整看到有效画面的最大尺寸。
        val scale = if (this != FULL && max(sx, sy) <= fit * 1.35f) {
            max(cover(sx, cols), cover(sy, rows))
        } else fit
        val w = videoW * scale
        val h = videoH * scale
        val x = viewW / 2f - w * (left + right) / (2 * SIZE)
        val y = viewH / 2f - h * (top + bottom) / (2 * SIZE)
        return Frame(x, y, w, h)
    }

    fun near(other: TvCrop) = abs(left - other.left) <= 1 && abs(right - other.right) <= 1 &&
        abs(top - other.top) <= 1 && abs(bottom - other.bottom) <= 1

    companion object {
        val FULL = TvCrop(0, 0, SIZE, SIZE)
    }
}

internal class TvCropDetector(private var current: TvCrop = TvCrop.FULL) {
    private val rows = IntArray(SIZE)
    private val columns = IntArray(SIZE)
    private var pending: TvCrop? = null
    val confirming get() = pending != null

    /** 连续两次边界相符才切换，忽略一格以内的抖动。黑场保持原样，连续读不到画面则退回完整显示。 */
    fun sample(pixels: IntArray?): TvCrop {
        val next = if (pixels == null) TvCrop.FULL else detect(pixels)
        if (current.near(next)) {
            pending = null
        } else if (pending?.near(next) == true) {
            current = next
            pending = null
        } else {
            pending = next
        }
        return current
    }

    private fun detect(pixels: IntArray): TvCrop {
        rows.fill(0)
        columns.fill(0)
        var lit = 0
        for (i in pixels.indices) {
            // RGB 三个通道都小于 16 视为黑色，容忍压缩噪声。
            if (pixels[i] and 0x00f0f0f0 == 0) continue
            rows[i / SIZE]++
            columns[i % SIZE]++
            lit++
        }
        if (lit < SIZE * SIZE / 100) return current

        var left = edge(columns, false)
        var right = edge(columns, true)
        var top = edge(rows, false)
        var bottom = edge(rows, true)
        // 只裁成对出现的黑边，避免把单侧的任务栏、刘海等当作留黑。
        if (min(left, right) < 3) {
            left = 0
            right = 0
        }
        if (min(top, bottom) < 3) {
            top = 0
            bottom = 0
        }
        val w = SIZE - left - right
        val h = SIZE - top - bottom
        if (w == SIZE && h == SIZE) return TvCrop.FULL
        // 暗场里的小块亮光、开屏标志、片尾文字都不能作为放大的依据。
        val crop = if (min(w, h) < SIZE / 6 || max(w, h) < SIZE / 2 || lit < w * h / 5) {
            current
        } else {
            TvCrop(left, top, SIZE - right, SIZE - bottom)
        }
        // 退出视频回到深色界面时，每行字可能都很稀疏，但原来的黑边里已经有了内容。
        var outside = 0
        for (i in 0 until SIZE) {
            if (i !in crop.top until crop.bottom) outside += rows[i]
            if (i !in crop.left until crop.right) outside += columns[i]
        }
        return if (outside > SIZE * SIZE / 100) TvCrop.FULL else crop
    }

    /** 从边缘向内找连续三行（列）有内容的地方，忽略黑边里的零星亮点和细线。 */
    private fun edge(lines: IntArray, reverse: Boolean): Int {
        var run = 0
        for (i in lines.indices) {
            val count = lines[if (reverse) SIZE - 1 - i else i]
            run = if (count >= SIZE / 16) run + 1 else 0
            if (run == 3) return i - 2
        }
        return SIZE
    }
}

/**
 * PixelCopy 即使在后台发起，也可能让电视的渲染管线等 GPU 回读。平时只看帧计数：
 * 被控端静止时会停发画面，开始 / 结束连续出帧时优先检查一次，其余时间低频复查。
 */
internal class TvCropSampler(initial: TvCrop = TvCrop.FULL) {
    private val detector = TvCropDetector(initial)
    private var frames = 0L
    private var sampledFrames = 0L
    private var playing = false
    private var busyAt = 0L
    private var lastFrameAt = 0L
    private var nextAt = 0L
    private var warmup = 0
    private var quickRetry = false
    private var failures = 0
    private var slow = false

    /** 每 [TICK_MS] 调用一次。进入连续播放的门槛比维持播放高，容忍短暂停顿。 */
    fun due(now: Long, surfaceFrames: Long): Boolean {
        val count = surfaceFrames - frames
        frames = surfaceFrames
        // 暂停的视频直接退回静止桌面，可能只来一帧。
        val resumed = count > 0 && now - lastFrameAt >= 1_800
        if (count > 0) lastFrameAt = now
        if (count >= 2) busyAt = now
        val active = count >= 3 || (playing && now - busyAt < 900)
        if ((playing != active || resumed) && failures == 0) {
            warmup = 0
            nextAt = 0
        }
        playing = active
        // 静止画面也要允许确认边界或重试失败的读取。
        return now >= nextAt && (frames != sampledFrames || detector.confirming || failures > 0)
    }

    fun sample(pixels: IntArray?, now: Long, copyMs: Long): TvCrop {
        sampledFrames = frames
        val crop = detector.sample(pixels)
        failures = if (pixels == null) failures + 1 else 0
        if (copyMs >= 16) slow = true // 一次取样就用掉了 60 Hz 下约一帧的时间
        // 一次只追加一次快速确认，避免边界一直变化时反而不停截图。
        quickRetry = detector.confirming && !quickRetry
        val interval = when {
            quickRetry -> TICK_MS
            failures > 0 -> RETRY_MS.getOrNull(failures - 1) ?: 30_000L
            // 刚开始播放时可能是黑场，或播放器的控件还挡着黑边。
            crop == TvCrop.FULL && warmup < RETRY_MS.size -> RETRY_MS[warmup++]
            // 帧率和分辨率都没变时，也能发现新的黑边或退出视频。
            slow -> 30_000L
            else -> 12_000L
        }
        nextAt = now + interval
        return crop
    }
}

/**
 * 只取解码 Surface 的原帧，不会把电视菜单、视图缩放产生的黑边或上一次裁剪算进去。
 * 部分系统的 PixelCopy.request 本身会阻塞，取样和检测都不占 UI / 解码线程。
 */
internal suspend fun watchTvCrop(
    surface: Surface,
    surfaceFrames: () -> Long,
    initial: TvCrop,
    onCrop: (TvCrop) -> Unit,
) = withContext(Dispatchers.Default) {
    val handler = Handler(Looper.getMainLooper())
    val bitmap = createBitmap(SIZE, SIZE)
    val pixels = IntArray(SIZE * SIZE)
    val sampler = TvCropSampler(initial)
    var shown = initial
    try {
        while (isActive) {
            delay(TICK_MS)
            val start = SystemClock.elapsedRealtime()
            if (!sampler.due(start, surfaceFrames())) continue
            if (!surface.isValid) break
            // 即使中途取消，也要等 PixelCopy 写完才能回收或复用同一张位图。
            val copied = try {
                suspendCoroutine { c ->
                    PixelCopy.request(surface, bitmap, { c.resume(it == PixelCopy.SUCCESS) }, handler)
                }
            } catch (_: RuntimeException) {
                false
            }
            if (!isActive || !surface.isValid) break
            if (copied) bitmap.getPixels(pixels, 0, SIZE, 0, 0, SIZE, SIZE)
            val now = SystemClock.elapsedRealtime()
            val crop = sampler.sample(if (copied) pixels else null, now, now - start)
            if (crop != shown) {
                shown = crop
                withContext(Dispatchers.Main) { onCrop(crop) }
            }
        }
    } finally {
        bitmap.recycle()
    }
}
