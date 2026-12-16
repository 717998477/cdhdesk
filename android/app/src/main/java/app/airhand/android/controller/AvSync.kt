package app.airhand.android.controller

import kotlin.math.abs
import kotlin.math.roundToInt

/** 音频 / 视频共用的采集时钟映射；本地时间统一用 System.nanoTime（与 AudioTimestamp 相同）。 */
class AvSync {
    @Volatile var enabled = false
        private set
    @Volatile var extraMs = 0
        private set
    private var audioNs: Long? = null
    private var audioBaseNs: Long? = null
    private var audioAtNs = Long.MIN_VALUE
    // 只在估算声音需要等多久时筛选最近 3 秒的样本，不在每一帧装箱、复制并排序。
    private val videoAt = LongArray(MAX_SAMPLES)
    private val videoOffset = LongArray(MAX_SAMPLES)
    private val offsets = LongArray(MAX_SAMPLES)
    private var nextSample = 0
    private var samples = 0
    private var nextCheckNs = Long.MIN_VALUE
    private var generation = 0L

    /** 每次启停声音换一代，已经退出的播放器不能污染新会话的时钟。 */
    @Synchronized
    fun reset(): Long {
        generation++
        audioNs = null
        audioBaseNs = null
        audioAtNs = Long.MIN_VALUE
        resetVideo()
        return generation
    }

    @Synchronized
    fun setEnabled(value: Boolean) {
        if (enabled == value) return
        enabled = value
        resetVideo()
    }

    private fun resetVideo() {
        extraMs = 0
        nextSample = 0
        samples = 0
        nextCheckNs = Long.MIN_VALUE
    }

    @Synchronized
    fun onAudioClock(token: Long, hostUs: Long, localNs: Long, appliedMs: Double, nowNs: Long) {
        if (token != generation) return
        val off = localNs - hostUs * 1000
        val old = audioNs
        audioNs = if (old == null || abs(off - old) > 40 * MS) off else old + (off - old) / 10
        audioBaseNs = audioNs!! - (appliedMs * MS).toLong()
        audioAtNs = nowNs
    }

    @Synchronized
    fun onVideo(hostUs: Long, arrivalNs: Long, decodeNs: Long): Long {
        if (!enabled) return arrivalNs
        videoAt[nextSample] = arrivalNs
        videoOffset[nextSample] = arrivalNs + decodeNs + DISPLAY_NS - hostUs * 1000
        nextSample = (nextSample + 1) % MAX_SAMPLES
        samples = minOf(MAX_SAMPLES, samples + 1)
        update(arrivalNs)
        return decodeTimeNs(hostUs, arrivalNs, decodeNs)
    }

    @Synchronized
    fun decodeTimeNs(hostUs: Long, nowNs: Long, decodeNs: Long): Long {
        val audio = currentAudio(nowNs) ?: return nowNs
        return (hostUs * 1000 + audio - decodeNs - DISPLAY_NS).coerceIn(nowNs, nowNs + MAX_VIDEO_DELAY_NS)
    }

    /** 解码前承担大部分等待；Surface 只承担剩余的少量延迟，避免耗尽解码器输出缓冲。 */
    @Synchronized
    fun renderTimeNs(hostUs: Long, nowNs: Long): Long {
        val audio = currentAudio(nowNs) ?: return nowNs
        return (hostUs * 1000 + audio).coerceIn(nowNs, nowNs + 50 * MS)
    }

    private fun currentAudio(nowNs: Long): Long? =
        if (enabled && audioNs != null && nowNs - audioAtNs in 0..500 * MS) audioNs else null

    private fun update(nowNs: Long) {
        val base = audioBaseNs
        if (currentAudio(nowNs) == null || base == null) {
            extraMs = 0
            return
        }
        if (samples < 10 || nowNs < nextCheckNs) return
        var n = 0
        for (i in 0 until samples) {
            if (videoAt[i] >= nowNs - 3_000 * MS) offsets[n++] = videoOffset[i]
        }
        if (n < 10) return
        // 稳定时每 200 ms 检查一次；真的调整后仍留 2 秒给播放器跟上。
        nextCheckNs = nowNs + 200 * MS
        offsets.sort(0, n)
        val want = ((offsets[n * 9 / 10] - base).toDouble() / MS).coerceIn(0.0, 300.0)
        val next = when {
            want > extraMs + 15 -> (want + 5).roundToInt().coerceAtMost(300)
            want < extraMs - 30 -> if (want > 0) (want + 5).roundToInt().coerceAtMost(300) else 0
            else -> extraMs
        }
        if (next != extraMs) {
            extraMs = next
            nextCheckNs = nowNs + 2_000 * MS
        }
    }

    companion object {
        private const val MS = 1_000_000L
        private const val MAX_SAMPLES = 600
        private const val DISPLAY_NS = 8 * MS
        private const val MAX_VIDEO_DELAY_NS = 500 * MS
    }
}
