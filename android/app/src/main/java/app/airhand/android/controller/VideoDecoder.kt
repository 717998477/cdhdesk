package app.airhand.android.controller

import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaCodecList
import android.media.MediaFormat
import android.os.Build
import android.os.Handler
import android.os.HandlerThread
import android.os.SystemClock
import android.util.Log
import android.view.PixelCopy
import android.view.Surface
import androidx.core.graphics.createBitmap
import app.airhand.android.core.Codec
import app.airhand.android.core.DecoderStats
import java.nio.ByteBuffer

/**
 * 会话线程借给 JNI 填充，解码线程用完再还。按需分配，合计不超过 1 MiB；
 * 音画同步积压、单帧过大时回退到精确长度的数组，不阻塞收包或扩大缓存。
 */
internal class VideoBuffers {
    private val free = ArrayDeque<ByteArray>()
    private var allocated = 0

    @Synchronized
    fun borrow(): ByteArray? {
        free.removeLastOrNull()?.let { return it }
        if (allocated >= 16) return null
        allocated++
        return ByteArray(64 * 1024)
    }

    @Synchronized
    fun recycle(data: ByteArray) {
        free.addLast(data)
    }
}

/** 一帧画面（`airhand_link` 的视频包去掉头），确认回调至多执行一次。 */
class VideoPacket internal constructor(
    private val header: Media.Video,
    val data: ByteArray,
    size: Int,
    private var owner: VideoBuffers?,
    private var acknowledge: ((Int) -> Unit)?,
) {
    val key get() = header.key
    val codec get() = header.codec
    val width get() = header.width
    val height get() = header.height
    val ptsUs get() = header.captureUs
    val offset = Media.payload(data)
    val length = size - offset
    var decodeDeadlineNs = 0L

    fun ack() {
        val send = acknowledge ?: return
        acknowledge = null
        send(header.seq)
    }

    /** 音画同步时入队就 ACK，但直到复制进 MediaCodec 或丢弃这一帧才能复用数组。 */
    fun finish(confirm: Boolean = true) {
        owner?.recycle(data)
        owner = null
        if (confirm) ack() else acknowledge = null
    }
}

/**
 * 硬件解码（MediaCodec 异步模式），支持按音频播放时钟定时显示到 Surface（SurfaceView）。
 *
 * * 低延迟模式送入解码器后确认；音画同步模式在有界等待队列中确认，避免主动等待被误判为网络拥塞；
 * * 格式 / 分辨率变了、解码出错、Surface 换了：重建解码器，从下一个关键帧开始（主动向被控端要关键帧）；
 * * 没有 Surface（应用在后台）时收到的帧直接确认、丢掉；
 * * 画面尺寸超出本机解码器的能力（例如竖屏手机的 1080×2400 之于只到 1080p 的电视）：照样试着解码，
 *   同时通过 `onTooLarge` 让会话请对方缩小画面。
 *
 * `onStats`：现在用的解码器和一帧解码要多久（画面上方的状态信息用）。解码器建好、关掉时马上报（关掉时是 null），
 * 之后解出画面时最多 [STATS_EVERY_MS] 报一次；在解码线程上调用。
 */
class VideoDecoder(
    private val sync: AvSync,
    private val requestKeyframe: () -> Unit,
    private val onError: (Codec, String) -> Unit,
    private val rejected: (Codec) -> Boolean,
    private val onTooLarge: (Codec, Int, Int) -> Unit = { _, _, _ -> },
    private val onStats: (DecoderStats?) -> Unit = {},
) {
    private val thread = HandlerThread("airhand-decode").apply { start() }
    private val handler = Handler(thread.looper)

    private var surface: Surface? = null
    private var codec: MediaCodec? = null
    private var config: Triple<Codec, Int, Int>? = null

    /** 已交给 Surface 的帧数。只在解码线程递增，电视按需读取，不逐帧通知界面。 */
    @Volatile internal var surfaceFrames = 0L
        private set

    /** 现在用的解码器（[onStats] 报的）和上次报的时刻（elapsedRealtime） */
    private var active: DecoderStats? = null
    private var statsAt = 0L
    private val pending = ArrayDeque<VideoPacket>()
    private val freeInputs = ArrayDeque<Int>()
    private var needKey = true
    private var lastKeyRequest = 0L
    private var released = false
    private var pendingBytes = 0L
    private var decodeAvgNs = 0L
    private val decoding = LinkedHashMap<Long, Long>()
    private var feedAtNs = Long.MAX_VALUE
    private val feedTask = Runnable {
        feedAtNs = Long.MAX_VALUE
        feed()
    }
    private val watchdog = DecodeWatchdog()
    private var watching = false
    private var waitForRender = false
    private var startup: Av1StartupCheck? = null
    private var samplePending = false
    private val sampleTask = Runnable { sampleSurface() }
    private val retryTask = Runnable {
        if (!released && surface?.isValid == true && needKey) askKeyframe(force = true)
    }
    private val watchTask = object : Runnable {
        override fun run() {
            watching = false
            if (released || codec == null || surface?.isValid != true) return
            when (watchdog.check(SystemClock.elapsedRealtime())) {
                DecodeWatchdog.Action.STOP -> return
                DecodeWatchdog.Action.PROBE -> askKeyframe(force = true)
                DecodeWatchdog.Action.FAIL -> {
                    fail("no video output")
                    return
                }
                DecodeWatchdog.Action.WAIT -> Unit
            }
            watching = handler.postDelayed(this, 500)
        }
    }

    /** 开关改变、声音结束：重新计算等待时间，让画面及时恢复低延迟。 */
    fun refreshTiming() {
        handler.post { feed() }
    }

    fun setSurface(s: Surface?) {
        handler.post {
            if (released || surface === s) return@post
            surface = s
            dropPending()
            releaseCodec()
            needKey = true
            if (s != null) askKeyframe(force = true)
        }
    }

    fun submit(p: VideoPacket) {
        if (!handler.post { onPacket(p) }) p.finish(confirm = false)
    }

    private fun dropPending(confirm: Boolean = true) {
        while (pending.isNotEmpty()) pending.removeFirst().finish(confirm)
        pendingBytes = 0
    }

    /** 会话断了重连：之前排队的帧属于旧会话，丢掉（不再确认），从关键帧重新开始 */
    fun resetStream() {
        handler.post {
            dropPending(confirm = false)
            releaseCodec()
            needKey = true
        }
    }

    fun release() {
        handler.post {
            released = true
            dropPending()
            releaseCodec()
            thread.quitSafely()
        }
    }

    private fun askKeyframe(force: Boolean = false) {
        val now = SystemClock.elapsedRealtime()
        if (force || now - lastKeyRequest > 500) {
            lastKeyRequest = now
            requestKeyframe()
        }
    }

    private fun onPacket(p: VideoPacket) {
        if (released || surface?.isValid != true || rejected(p.codec)) {
            p.finish()
            return
        }
        val c = config
        val changed = c == null || codec == null || c.first != p.codec || (p.key && (c.second != p.width || c.third != p.height))
        if (changed) {
            if (!p.key) {
                p.finish()
                needKey = true
                askKeyframe()
                return
            }
            if (!fits(p.codec, p.width, p.height)) {
                Log.w(TAG, "${p.codec.label} ${p.width}x${p.height} is beyond what ${decoderInfo(p.codec)?.name} supports")
                onTooLarge(p.codec, p.width, p.height)
            }
            if (!configure(p)) {
                p.finish()
                return
            }
        }
        if (needKey) {
            if (!p.key) {
                p.finish()
                askKeyframe()
                return
            }
            needKey = false
        }
        val arrivalNs = System.nanoTime()
        val synced = sync.enabled
        if (synced) sync.onVideo(p.ptsUs, arrivalNs, decodeAvgNs)
        p.decodeDeadlineNs = arrivalNs + 500_000_000L
        pending.addLast(p)
        pendingBytes += p.length
        startup?.input(p.length)
        // 连一个空闲输入槽都不给的解码器，不能等到 queueInputBuffer 后才开始计时。
        if (watchdog.input(SystemClock.elapsedRealtime()) && !watching) {
            watching = handler.postDelayed(watchTask, DecodeWatchdog.PROBE_MS)
        }
        if (pending.size > (if (synced) MAX_SYNC_PENDING else MAX_PENDING) || pendingBytes > MAX_PENDING_BYTES) {
            // 解码器卡住了：丢掉排队的帧，等下一个关键帧
            Log.w(TAG, "decoder is not keeping up (${pending.size} frames queued), waiting for a keyframe")
            if (watchdog.overflow(p.codec)) {
                fail("repeated queue overflow")
            } else {
                dropPending()
                releaseCodec(keepOverflow = true)
                needKey = true
                askKeyframe(force = true)
            }
            return
        }
        if (synced) p.ack()
        feed()
    }

    private fun feed() {
        val mc = codec ?: return
        while (pending.isNotEmpty() && freeInputs.isNotEmpty() && decoding.size < MAX_PENDING) {
            if (sync.enabled && waitForAudio(pending.first())) return
            val p = pending.removeFirst()
            pendingBytes -= p.length
            val idx = freeInputs.removeFirst()
            try {
                val buf: ByteBuffer = mc.getInputBuffer(idx) ?: throw IllegalStateException("no input buffer")
                buf.clear()
                if (buf.capacity() < p.length) {
                    throw IllegalStateException("frame of ${p.length} bytes doesn't fit the ${buf.capacity()} byte input buffer")
                }
                buf.put(p.data, p.offset, p.length)
                decoding[p.ptsUs] = System.nanoTime()
                mc.queueInputBuffer(idx, 0, p.length, p.ptsUs, if (p.key) MediaCodec.BUFFER_FLAG_KEY_FRAME else 0)
            } catch (e: Exception) {
                Log.w(TAG, "can't queue a frame: $e")
                p.finish()
                fail("queue: $e")
                return
            }
            p.finish()
        }
    }

    /** 播放时钟可能变化，最多等 20 ms 就重看。已有更早的唤醒时不反复扫描 Handler 队列重排任务。 */
    private fun waitForAudio(p: VideoPacket): Boolean {
        val now = System.nanoTime()
        val due = minOf(p.decodeDeadlineNs, sync.decodeTimeNs(p.ptsUs, now, decodeAvgNs))
        if (due - now <= 1_000_000) return false
        val delayMs = ((due - now) / 1_000_000).coerceAtMost(20)
        val at = now + delayMs * 1_000_000
        if (at < feedAtNs) {
            if (feedAtNs != Long.MAX_VALUE) handler.removeCallbacks(feedTask)
            feedAtNs = at
            handler.postDelayed(feedTask, delayMs)
        }
        return true
    }

    private fun fail(why: String) {
        val failed = config?.first ?: return
        releaseCodec()
        dropPending()
        needKey = true
        decoderFailed(failed, why)
    }

    private fun decoderFailed(failed: Codec, why: String) {
        needKey = true
        if (released || surface?.isValid != true) return
        onError(failed, why)
        // 回退时设置先于关键帧请求；H.264 没有下一档，限制坏流的重试频率。
        if (failed == Codec.H264) handler.postDelayed(retryTask, 750) else askKeyframe(force = true)
    }

    /** 只在 AV1 启动时取极小的缩略图，不存储、不上传。PixelCopy 不可用时只依赖解码进度。 */
    private fun sampleSurface() {
        val check = startup ?: return
        val target = surface?.takeIf { it.isValid } ?: return
        val bitmap = createBitmap(48, 32)
        try {
            PixelCopy.request(target, bitmap, { result ->
                try {
                    if (check !== startup || surface !== target || !target.isValid) return@request
                    if (result != PixelCopy.SUCCESS) {
                        startup = null
                        return@request
                    }
                    val pixels = IntArray(bitmap.width * bitmap.height)
                    bitmap.getPixels(pixels, 0, bitmap.width, 0, 0, bitmap.width, bitmap.height)
                    when (check.sample(pixels)) {
                        Av1StartupCheck.Action.DONE -> startup = null
                        Av1StartupCheck.Action.PROBE -> {
                            askKeyframe()
                            handler.postDelayed(sampleTask, 1200)
                        }
                        Av1StartupCheck.Action.RETEST -> handler.postDelayed(sampleTask, 1200)
                        Av1StartupCheck.Action.FAIL -> fail("AV1 surface stayed black after refresh")
                    }
                } finally {
                    bitmap.recycle()
                }
            }, handler)
        } catch (_: RuntimeException) {
            bitmap.recycle()
            startup = null
        }
    }

    private fun configure(p: VideoPacket): Boolean {
        dropPending()
        releaseCodec(keepOverflow = true)
        val s = surface ?: return false
        // MediaFormat(MediaFormat) is API 29+. Build both variants from the
        // same recipe so Android 7–9 never calls that constructor.
        val parameterSets = csd(p)
        fun basic() = MediaFormat.createVideoFormat(p.codec.mime, p.width, p.height).apply {
            setInteger(MediaFormat.KEY_MAX_INPUT_SIZE, (p.width * p.height * 3 / 2).coerceAtLeast(p.length * 2))
            setInteger(MediaFormat.KEY_COLOR_STANDARD, MediaFormat.COLOR_STANDARD_BT709)
            setInteger(MediaFormat.KEY_COLOR_RANGE, MediaFormat.COLOR_RANGE_LIMITED)
            setInteger(MediaFormat.KEY_COLOR_TRANSFER, MediaFormat.COLOR_TRANSFER_SDR_VIDEO)
            parameterSets.forEachIndexed { i, b -> setByteBuffer("csd-$i", ByteBuffer.wrap(b)) }
        }
        val format = basic()
        val lowLatency = basic().apply {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) setInteger(MediaFormat.KEY_LOW_LATENCY, 1)
            setInteger(MediaFormat.KEY_PRIORITY, 0)
            // 各家芯片自己的低延迟开关（不认识的键会被忽略），与 Moonlight 相同
            setInteger("vendor.qti-ext-dec-low-latency.enable", 1)
            setInteger("vendor.qti-ext-dec-picture-order.enable", 1)
            setInteger("vendor.hisi-ext-low-latency-video-dec.video-scene-for-low-latency-req", 1)
            setInteger("vendor.rtc-ext-dec-low-latency.enable", 1)
            setInteger("vendor.low-latency.enable", 1)
        }
        val name = decoderInfo(p.codec)?.name
        for (f in listOf(lowLatency, format)) {
            val mc = try {
                // 与判断尺寸用的是同一个解码器
                name?.let { runCatching { MediaCodec.createByCodecName(it) }.getOrNull() }
                    ?: MediaCodec.createDecoderByType(p.codec.mime)
            } catch (e: Exception) {
                Log.w(TAG, "no ${p.codec.mime} decoder: $e")
                decoderFailed(p.codec, "no ${p.codec.label} decoder")
                return false
            }
            try {
                mc.setCallback(Callback(mc), handler)
                mc.configure(f, s, null, 0)
                // 部分 AV1 实现正常出队却没有送到 Surface。先等真正的显示通知；
                // 不支持监听的实现仍检查输出缓冲区。旧实例的延迟回调不能喂活新实例。
                waitForRender = p.codec == Codec.AV1 && runCatching {
                    mc.setOnFrameRenderedListener({ source, _, _ ->
                        if (source === codec) watchdog.progress()
                    }, handler)
                }.isSuccess
                mc.start()
                val stats = DecoderStats(p.codec, mc.name, runCatching { isHardware(mc.codecInfo) }.getOrDefault(false), null)
                codec = mc
                if (p.codec == Codec.AV1) startup = Av1StartupCheck()
                config = Triple(p.codec, p.width, p.height)
                freeInputs.clear()
                active = stats
                statsAt = 0L
                onStats(active)
                Log.i(TAG, "decoder ${mc.name} started: ${p.codec.label} ${p.width}x${p.height}${if (f === lowLatency) " (low latency)" else ""}")
                return true
            } catch (e: Exception) {
                Log.w(TAG, "can't start ${mc.name}: $e")
                runCatching { mc.release() }
            }
        }
        decoderFailed(p.codec, "can't start the ${p.codec.label} decoder")
        return false
    }

    private fun releaseCodec(keepOverflow: Boolean = false) {
        handler.removeCallbacks(feedTask)
        feedAtNs = Long.MAX_VALUE
        handler.removeCallbacks(watchTask)
        handler.removeCallbacks(retryTask)
        handler.removeCallbacks(sampleTask)
        startup = null
        samplePending = false
        watching = false
        watchdog.reset(keepOverflow)
        decoding.clear()
        decodeAvgNs = 0
        if (active != null) {
            active = null
            onStats(null)
        }
        val mc = codec ?: return
        codec = null
        config = null
        freeInputs.clear()
        runCatching { mc.stop() }
        runCatching { mc.release() }
    }

    private inner class Callback(private val mc: MediaCodec) : MediaCodec.Callback() {
        override fun onInputBufferAvailable(codec: MediaCodec, index: Int) {
            if (codec !== this@VideoDecoder.codec) return
            freeInputs.addLast(index)
            feed()
        }

        override fun onOutputBufferAvailable(codec: MediaCodec, index: Int, info: MediaCodec.BufferInfo) {
            if (codec !== this@VideoDecoder.codec) return
            try {
                val now = System.nanoTime()
                decoding.remove(info.presentationTimeUs)?.let { sent ->
                    val elapsed = (now - sent).coerceIn(0, 500_000_000)
                    decodeAvgNs = if (decodeAvgNs == 0L) elapsed else decodeAvgNs + (elapsed - decodeAvgNs) / 10
                    val a = active
                    val at = SystemClock.elapsedRealtime()
                    if (a != null && at - statsAt >= STATS_EVERY_MS) {
                        statsAt = at
                        onStats(a.copy(decodeMs = decodeAvgNs / 1_000_000f))
                    }
                }
                val render = info.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG == 0 &&
                    (info.size > 0 || (info.flags and MediaCodec.BUFFER_FLAG_END_OF_STREAM) == 0)
                if (render && sync.enabled) codec.releaseOutputBuffer(index, sync.renderTimeNs(info.presentationTimeUs, now))
                else codec.releaseOutputBuffer(index, render)
                if (render) surfaceFrames++
                if (render && !waitForRender) watchdog.progress()
                if (render && startup != null && !samplePending) {
                    samplePending = handler.postDelayed(sampleTask, 800)
                }
                feed()
            } catch (e: Exception) {
                Log.w(TAG, "releaseOutputBuffer: $e")
                fail("render: $e")
            }
        }

        override fun onError(codec: MediaCodec, e: MediaCodec.CodecException) {
            if (codec !== this@VideoDecoder.codec) return
            Log.w(TAG, "decoder error: ${e.diagnosticInfo}")
            fail("decoder error ${e.diagnosticInfo}")
        }

        override fun onOutputFormatChanged(codec: MediaCodec, format: MediaFormat) {}
    }

    companion object {
        private const val TAG = "airhand"
        private const val MAX_PENDING = 12
        private const val MAX_SYNC_PENDING = 120
        private const val MAX_PENDING_BYTES = 32 * 1024 * 1024

        /** [onStats] 最多多久报一次 */
        private const val STATS_EVERY_MS = 500L

        /** 从关键帧里取出参数集，作为 csd-0 / csd-1（有的解码器只认这种方式） */
        fun csd(p: VideoPacket): List<ByteArray> {
            if (p.codec == Codec.AV1) return emptyList() // OBU，不是 Annex-B
            val nals = AnnexB.split(p.data, p.offset, p.length)
            val start = byteArrayOf(0, 0, 0, 1)
            fun nal(r: IntRange) = start + p.data.copyOfRange(r.first, r.last + 1)
            return when (p.codec) {
                Codec.H264 -> {
                    val sps = nals.firstOrNull { (p.data[it.first].toInt() and 0x1f) == 7 }
                    val pps = nals.firstOrNull { (p.data[it.first].toInt() and 0x1f) == 8 }
                    if (sps != null && pps != null) listOf(nal(sps), nal(pps)) else emptyList()
                }
                Codec.H265 -> {
                    val ps = nals.filter { ((p.data[it.first].toInt() shr 1) and 0x3f) in 32..34 }
                    if (ps.size >= 3) listOf(ps.fold(ByteArray(0)) { acc, r -> acc + nal(r) }) else emptyList()
                }
                Codec.AV1 -> emptyList()
            }
        }

        private val infos: List<MediaCodecInfo> by lazy {
            runCatching { MediaCodecList(MediaCodecList.REGULAR_CODECS).codecInfos.toList() }.getOrDefault(emptyList())
        }

        private class Decoder(val info: MediaCodecInfo, val caps: MediaCodecInfo.VideoCapabilities?)

        /** 解码各种格式用的解码器：硬件优先，跳过只能用于加密 / 隧道播放的 */
        private val decoders: Map<Codec, Decoder?> by lazy {
            Codec.entries.associateWith { c ->
                val all = infos.mapNotNull { i ->
                    if (i.isEncoder) return@mapNotNull null
                    val type = i.supportedTypes.firstOrNull { it.equals(c.mime, ignoreCase = true) } ?: return@mapNotNull null
                    runCatching {
                        val caps = i.getCapabilitiesForType(type)
                        if (caps.isFeatureRequired(MediaCodecInfo.CodecCapabilities.FEATURE_SecurePlayback) ||
                            caps.isFeatureRequired(MediaCodecInfo.CodecCapabilities.FEATURE_TunneledPlayback)
                        ) null else Decoder(i, caps.videoCapabilities)
                    }.getOrNull()
                }
                all.firstOrNull { isHardware(it.info) } ?: all.firstOrNull()
            }
        }

        fun decoderInfo(c: Codec): MediaCodecInfo? = decoders[c]?.info

        /** 本机解码器支不支持这个尺寸（不知道时算支持）。有的解码器要求 16 对齐，对齐之后也试一次 */
        fun fits(c: Codec, w: Int, h: Int): Boolean {
            // 放大/转屏时 fitMaxShort 可能连续试几百个尺寸，复用枚举解码器时拿到的能力表。
            val caps = decoders[c]?.caps ?: return true
            fun ok(a: Int, b: Int) = runCatching { caps.isSizeSupported(a, b) }.getOrDefault(false)
            return ok(w, h) || ok((w + 15) / 16 * 16, (h + 15) / 16 * 16)
        }

        /** 对方屏幕 `w`×`h`：本机解码器放得下的短边上限（放得下 `maxShort` 时原样返回，0 = 不限） */
        fun fitMaxShort(c: Codec, w: Int, h: Int, maxShort: Int): Int = VideoFit.maxShort(w, h, maxShort) { a, b -> fits(c, a, b) }

        /** 本机能硬件解码的格式（H.264 只要有解码器就算） */
        val decodable: List<Codec> by lazy {
            Codec.PRIORITY.filter { c ->
                decoderInfo(c)?.let { c == Codec.H264 || isHardware(it) } == true
            }.ifEmpty { listOf(Codec.H264) }
        }

        fun isHardware(i: MediaCodecInfo): Boolean =
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) i.isHardwareAccelerated
            else !i.name.startsWith("OMX.google.") && !i.name.startsWith("c2.android.")
    }
}

/** Annex-B 码流（起始码分隔的 NAL 单元） */
object AnnexB {
    /** 各个 NAL 单元（不含起始码）在 `data` 里的范围 */
    fun split(data: ByteArray, offset: Int, length: Int): List<IntRange> {
        val out = ArrayList<IntRange>()
        val end = offset + length
        var start = -1
        var i = offset
        while (i + 2 < end) {
            if (data[i].toInt() == 0 && data[i + 1].toInt() == 0 && data[i + 2].toInt() == 1) {
                if (start >= 0) {
                    var e = i
                    while (e > start && data[e - 1].toInt() == 0) e--
                    if (e > start) out += start until e
                }
                i += 3
                start = i
            } else {
                i++
            }
        }
        if (start in offset until end) out += start until end
        return out
    }
}
