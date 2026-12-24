package app.airhand.android.controller

import app.airhand.android.core.Codec

/** 只在这次远程会话里避开坏的解码器。重连不清空；用户明确选回某个格式才重试它。 */
internal class CodecSelection(private val local: () -> List<Codec>) {
    constructor(local: List<Codec>) : this({ local })

    @Volatile private var failed = emptySet<Codec>()

    fun rejected(codec: Codec) = codec in failed

    fun available(host: List<Codec>): List<Codec> {
        val mine = local()
        return Codec.PRIORITY.filter { it in mine && it in host }
    }

    fun pick(host: List<Codec>, preferred: Codec?): Codec {
        val usable = available(host).filterNot { it in failed }
        if (preferred in failed) {
            return Codec.PRIORITY.dropWhile { it != preferred }.firstOrNull { it in usable } ?: Codec.H264
        }
        return preferred?.takeIf { it in usable } ?: usable.firstOrNull() ?: Codec.H264
    }

    fun retry(codec: Codec) {
        failed -= codec
    }

    fun reject(codec: Codec, host: List<Codec>): Codec {
        if (codec == Codec.H264) return Codec.H264
        failed += codec
        // 例如用户指定了 HEVC：失败后去 H.264，而不是向上跳到 AV1。
        return pick(host, codec)
    }
}

/**
 * 只盯着有输入、没进展的解码器。静态桌面可能只发一帧，也可能把最后一帧留在
 * 重排队列里；首帧之后先要关键帧，没有后续数据不判为故障。时间用 elapsedRealtime。
 */
internal class DecodeWatchdog {
    enum class Action { WAIT, PROBE, FAIL, STOP }

    private var since: Long? = null
    private var observed = false
    private var probed = false
    private var inputs = 0

    /** 返回 true 表示要启动定时器；后来的包不能把截止时间往后推。 */
    fun input(now: Long): Boolean {
        inputs++
        if (since != null) return false
        since = now
        return true
    }

    fun progress() {
        observed = true
        since = null
        inputs = 0
        probed = false
    }

    fun check(now: Long, queued: Boolean = false): Action {
        // 旧帧的输出可能晚于新帧入队。若输入槽一直没归还，在途窗口满了就不会再来包，
        // 不能因为那次 progress 而停止检查。短暂积压则不是解码失败的依据。
        if (since == null && queued) input(now)
        val elapsed = now - (since ?: return Action.STOP)
        if (!probed && elapsed >= PROBE_MS) {
            probed = true
            return Action.PROBE
        }
        if (elapsed < TIMEOUT_MS) return Action.WAIT
        if (!observed || inputs > 1 || queued) return Action.FAIL
        progress()
        return Action.STOP
    }

    fun reset() {
        progress()
        observed = false
    }

    companion object {
        const val PROBE_MS = 1500L
        const val TIMEOUT_MS = 4000L
    }
}

/**
 * 还有一类 AV1 驱动会正常回报已显示，Surface 却一直是纯黑。只检查开头几帧，
 * 不能仅凭黑色判失败：真正的黑桌面、熄屏或电影的黑场也可能是有效画面。
 */
internal class Av1StartupCheck {
    enum class Action { DONE, PROBE, RETEST, FAIL }

    private var samples = 0
    private var contentBefore = false
    private var contentAfter = false

    fun input(bytes: Int) {
        // 全黑画面的压缩包一般很小，要求至少有两帧携带实质内容（包括补要的关键帧）。
        if (bytes < 8192) return
        if (samples == 0) contentBefore = true else contentAfter = true
    }

    fun sample(pixels: IntArray): Action {
        if (pixels.isEmpty() || pixels.any { it and 0x00f8f8f8 != 0 }) return Action.DONE
        return when (++samples) {
            1 -> Action.PROBE
            2 -> Action.RETEST
            else -> if (contentBefore && contentAfter) Action.FAIL else Action.DONE
        }
    }
}
