package app.airhand.android.controller

import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.util.Log
import android.widget.Toast
import app.airhand.android.AirhandApp
import app.airhand.android.R
import app.airhand.android.core.Codec
import app.airhand.android.core.Native
import app.airhand.android.core.OsKind
import app.airhand.android.core.Problem
import app.airhand.android.core.Quality
import app.airhand.android.core.ServerState
import app.airhand.android.core.optStringOrNull
import app.airhand.android.data.Settings
import app.airhand.android.data.deviceKey
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import org.json.JSONObject
import kotlin.concurrent.thread

/**
 * 一台电脑一条连接。每个 Tab 有自己的伪终端、Rust 终端屏幕、输入状态和重连位置。
 * pump 在线程里驱动原生解析器；主线程只收到处理后的字节数、响铃和应答，不搬运输出文本。
 */
class TerminalSession(
    private val app: AirhandApp,
    val code: String,
    /** 配对码（对方要求配对、或者对方的身份变了要重新配对时用户输入的），只用于这一次连接 */
    pairing: String? = null,
) {
    /** 终端现在怎么样（会话连着的时候）：正在开 / 接回、开着、里面的程序退出了、开不了 */
    enum class TermState { OPENING, OPEN, EXITED, FAILED }

    /** 开不了的原因（Rust 的 `TermError`：unavailable / noUser / tooMany / expired / spawnFailed）和技术信息 */
    data class TermError(val error: String, val detail: String?)

    /** 终端上的手势，界面来处理 */
    enum class Gesture { TAP, LONG_PRESS, BELL }

    private val client = app.controller
    val server = client.address
    val deviceId = deviceKey(server, code)
    private val main = Handler(Looper.getMainLooper())
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)

    private val _phase = MutableStateFlow<RemoteSession.Phase>(RemoteSession.Phase.Connecting)
    val phase = _phase.asStateFlow()

    private val saved = app.devices.get(deviceId)
    val hostName = MutableStateFlow(saved?.title() ?: "")
    val hostOs = MutableStateFlow(saved?.hostOs ?: "")

    /** 对方报告的平台（Hello 之后才有） */
    val platform = MutableStateFlow(OsKind.UNKNOWN)

    /** 往返时延（输入、输出都走控制通道） */
    val rttMs = MutableStateFlow<Float?>(null)

    /** 安全码（连上之后才有）：对方屏幕上显示的是同一个 */
    val safety = MutableStateFlow<String?>(null)
    val fontSize = MutableStateFlow(app.settings.value.terminalFont)
    var presented = false

    @Volatile
    private var resume: String? = saved?.resume

    @Volatile
    private var hostKey: String? = saved?.hostKey

    @Volatile
    private var pairing: String? = pairing

    @Volatile
    private var handle = 0L

    @Volatile
    private var sid = -1

    @Volatile
    private var closed = false
    private var connectedOnce = false
    private val wake = Object()
    private var woken = false

    // ── 终端的状态（主线程）──

    private var nextTerm = 0
    private var nextNumber = 1
    private val _active = MutableStateFlow(Tab(nextNumber, initialSize()))
    val active = _active.asStateFlow()
    private val _tabs = MutableStateFlow(listOf(active.value))
    val tabs = _tabs.asStateFlow()

    fun select(tab: Tab) {
        if (closed || tab !in tabs.value) return
        tab.unread.value = false
        _active.value = tab
    }

    fun addTab() {
        if (closed || nextTerm == 0 || phase.value != RemoteSession.Phase.Live || tabs.value.size >= MAX_TABS) return
        val tab = Tab(++nextNumber, active.value.size)
        _tabs.value += tab
        select(tab)
        tab.open()
    }

    fun closeTab(tab: Tab) {
        val index = tabs.value.indexOf(tab)
        if (index < 0 || closed) return
        if (tab.termState.value == TermState.OPEN) command { Commands.terminalClose(it, tab.termId) }
        if (tabs.value.size == 1) return app.endTerminal(this)
        val remaining = tabs.value - tab
        if (active.value === tab) select(remaining[minOf(index, remaining.lastIndex)])
        _tabs.value = remaining
        tab.dispose()
    }

    fun start() {
        // 等的被控端上线了 / 与服务器重新连上了：叫醒等待中的连接线程
        scope.launch { client.hostOnline.collect { if (it == code) signal() } }
        scope.launch {
            var was: ServerState? = null
            client.server.collect {
                if (it is ServerState.Connected && was !is ServerState.Connected) signal()
                was = it
            }
        }
        thread(name = "airhand-terminal") { run() }
    }

    // ───────────────────────────── 连接 ─────────────────────────────

    private fun signal() = synchronized(wake) {
        woken = true
        wake.notifyAll()
    }

    private fun sleep(ms: Long) = synchronized(wake) {
        if (!woken && !closed) wake.wait(ms)
        woken = false
    }

    private fun ui(f: () -> Unit) {
        main.post { if (!closed) f() }
    }

    private fun run() {
        client.acquire()
        try {
            var attempts = 0
            while (!closed) {
                val serverProblem = waitServer(if (connectedOnce) Long.MAX_VALUE else FIRST_SERVER_WAIT_MS)
                if (closed) break
                if (serverProblem != null) {
                    _phase.value = RemoteSession.Phase.Failed(serverProblem)
                    break
                }
                val h = client.handle()
                // 终端会话用不上画质和声音（对方不采集画面）
                val cmd = Commands.connect(code, resume, SETTINGS, hostKey, pairing, terminal = true, route = app.settings.value.route)
                val r = runCatching { JSONObject(Native.ctlCall(h, cmd.toString())) }
                    .getOrElse { JSONObject().put("err", JSONObject().put("kind", "failed").put("detail", it.toString())) }
                if (closed) {
                    r.optJSONObject("ok")?.let { Native.ctlCall(h, Commands.disconnect(it.getInt("sid")).toString()) }
                    break
                }
                val ok = r.optJSONObject("ok")
                if (ok != null) {
                    attempts = 0
                    onConnected(h, ok)
                    val end = pump(h, ok.getInt("sid")) ?: break
                    sid = -1
                    rttMs.value = null
                    if (closed) break
                    if (!end.second) {
                        // 对方断开了我们、换了控制码：终端也结束了，凭证不再有用
                        if (end.first.kind == "kicked" || end.first.kind == "codeChanged") {
                            resume = null
                        }
                        _phase.value = RemoteSession.Phase.Ended(end.first)
                        break
                    }
                    _phase.value = RemoteSession.Phase.Reconnecting(end.first)
                    sleep(RETRY_MS)
                    continue
                }
                val p = Problem.parse(r.optJSONObject("err"))
                attempts++
                when (p.kind) {
                    // 和远程画面一样：带着凭证而对方不在线时等它上线
                    "hostOffline" -> {
                        _phase.value = RemoteSession.Phase.WaitingHost(p)
                        sleep(OFFLINE_RECHECK_MS)
                    }
                    // 重连凭证作废了：还没连上过就丢掉凭证、用控制码直接连；连上过就不再自动重连
                    "kicked" -> {
                        val retryPlain = resume != null && !connectedOnce
                        resume = null
                        if (retryPlain) continue
                        _phase.value = if (connectedOnce) RemoteSession.Phase.Ended(p) else RemoteSession.Phase.Failed(p)
                        break
                    }
                    "notConnected", "serverTimeout", "serverLost" -> {
                        if (!connectedOnce && attempts >= 3) {
                            _phase.value = RemoteSession.Phase.Failed(p)
                            break
                        }
                        if (connectedOnce) _phase.value = RemoteSession.Phase.Reconnecting(p)
                        sleep(RETRY_MS * 2)
                    }
                    else -> {
                        _phase.value = if (connectedOnce) RemoteSession.Phase.Ended(p) else RemoteSession.Phase.Failed(p)
                        break
                    }
                }
            }
        } catch (e: Exception) {
            Log.e(TAG, "terminal thread failed", e)
            _phase.value = RemoteSession.Phase.Failed(Problem("failed", e.toString()))
        } finally {
            client.release()
            if (closed) _phase.value = RemoteSession.Phase.Closed
        }
    }

    /** 等到连上服务器。返回 null 表示连上了；第一次连接时等不到就返回原因（和 [RemoteSession] 一样） */
    private fun waitServer(limitMs: Long): Problem? {
        val start = SystemClock.elapsedRealtime()
        while (!closed) {
            when (val s = client.server.value) {
                is ServerState.Connected -> if (client.handle() != 0L) return null
                is ServerState.Disconnected -> {
                    if (!connectedOnce && s.reason.kind in listOf("incompatible", "certMismatch", "failed")) return s.reason
                    if (SystemClock.elapsedRealtime() - start > limitMs) return s.reason
                }
                else -> if (SystemClock.elapsedRealtime() - start > limitMs) return Problem("serverTimeout")
            }
            Thread.sleep(100)
        }
        return null
    }

    /** 连上了（第一次和每次重连）：记进"我的设备"，开终端（断线前开着的就接回来） */
    private fun onConnected(h: Long, ok: JSONObject) {
        handle = h
        val connectedSid = ok.getInt("sid")
        sid = connectedSid
        resume = Resume.fromJson(ok.optJSONArray("resume")) ?: resume
        ok.optString("hostKey").takeIf { it.isNotBlank() }?.let { hostKey = it }
        safety.value = ok.optString("safety").takeIf { it.isNotBlank() }
        pairing = null
        val name = ok.optString("hostName")
        val os = ok.optString("hostOs")
        if (name.isNotBlank() && saved?.alias.isNullOrBlank()) hostName.value = name
        if (os.isNotBlank()) hostOs.value = os
        // 和桌面一样：画质这些远程画面的偏好不动，只记下这台电脑和重连凭证
        app.devices.connected(server, code, name, os, resume ?: "", hostKey)
        connectedOnce = true
        ui {
            if (handle != h || sid != connectedSid) return@ui
            if (nextTerm == 0) {
                // 新页面先等被控端的列表；旧版不会发列表。
                main.postDelayed({
                    if (!closed && handle == h && sid == connectedSid) restore(emptyList())
                }, 3_000)
            } else {
                tabs.value.forEach { it.open() }
            }
            _phase.value = RemoteSession.Phase.Live
        }
        Log.i(TAG, "terminal session connected to $code ($name, $os)")
    }

    /** 读会话数据直到会话结束。返回 (原因, 是否重连)；用户关闭时返回 null */
    private fun pump(h: Long, sid: Int): Pair<Problem, Boolean>? {
        var quickNulls = 0
        while (!closed) {
            if (client.handle() != h) return Problem("serverLost", "connection restarted") to true
            val t0 = SystemClock.elapsedRealtime()
            val b = Native.ctlPollSession(h, sid, 250)
            if (b == null) {
                if (SystemClock.elapsedRealtime() - t0 < 50 && ++quickNulls > 20) return Problem("sessionEnded") to true
                continue
            }
            quickNulls = 0
            // 终端会话只有事件（JSON），没有画面、声音
            if (b.isEmpty() || b[0] != '{'.code.toByte()) continue
            val e = runCatching { JSONObject(String(b, Charsets.UTF_8)) }.getOrNull() ?: continue
            if (e.optString("type") == "closed") {
                Native.ctlCall(h, Commands.disconnect(sid).toString())
                return Problem.parse(e.optJSONObject("reason")) to e.optBoolean("retry", true)
            }
            handleEvent(e)
        }
        return null
    }

    private fun handleEvent(e: JSONObject) {
        when (e.optString("type")) {
            "hello" -> {
                val p = OsKind.fromWire(e.optString("platform"))
                val name = e.optString("hostname")
                ui {
                    platform.value = p
                    if (name.isNotBlank() && saved?.alias.isNullOrBlank()) hostName.value = name
                }
            }
            "stats" -> rttMs.value = if (e.isNull("rttMs")) null else e.optDouble("rttMs").toFloat()
            "terminalAvailable" -> {
                val list = e.optJSONArray("terminals") ?: return
                val tokens = (0 until minOf(list.length(), MAX_TABS)).map { list.getJSONObject(it).getString("token") }
                val connectedSid = sid
                ui { if (sid == connectedSid) restore(tokens) }
            }
            "terminalOpened", "terminalUpdate", "terminalExited", "terminalFailed" -> {
                val term = e.optInt("term")
                ui { tabs.value.firstOrNull { it.termId == term }?.event(e) }
            }
        }
    }

    // ───────────────────────────── 终端（主线程）─────────────────────────────

    /** 仅在没有本地屏幕的首次连接恢复全部标签；网络重连按每个标签自己的位置补发。 */
    private fun restore(tokens: List<String>) {
        if (nextTerm != 0 || sid < 0) return
        val first = active.value
        val restored = listOf(first) + tokens.drop(1).map { Tab(++nextNumber, first.size) }
        _tabs.value = restored
        restored.forEachIndexed { index, tab -> tab.open(tokens.getOrNull(index)) }
    }

    private fun initialSize(): Pair<Int, Int> {
        val dm = app.resources.displayMetrics
        val w = dm.widthPixels / dm.density
        val h = dm.heightPixels / dm.density
        val font = fontSize.value.toFloat()
        // 等宽字大约 0.6 个字号宽，一行大约 1.3 个字号高；上下还有状态栏、标题栏、快捷键栏
        return ((w - 8) / (font * 0.6f)).toInt().coerceIn(20, 500) to ((h - 220) / (font * 1.3f)).toInt().coerceIn(5, 300)
    }

    fun setFont(size: Int) {
        val s = size.coerceIn(Settings.TERMINAL_FONT_MIN, Settings.TERMINAL_FONT_MAX)
        fontSize.value = s
        if (app.settings.value.terminalFont != s) app.updateSettings { it.copy(terminalFont = s) }
    }

    /** number 是界面中稳定的编号，termId 每次打开（包括接回）都不同。 */
    inner class Tab(val number: Int, initial: Pair<Int, Int>) {
        val session get() = this@TerminalSession
        val termState = MutableStateFlow(TermState.OPENING)
        val exitCode = MutableStateFlow<Int?>(null)
        val termError = MutableStateFlow<TermError?>(null)
        val scrolledBack = MutableStateFlow(false)
        val unread = MutableStateFlow(false)
        val label = MutableStateFlow("#$number")
        val gestures = MutableSharedFlow<Gesture>(extraBufferCapacity = 8)
        internal val commands = TerminalCommands()
        var editing = false
        var size = initial
            private set
        var screen = Native.screenCreate(size.first, size.second)
            private set
        var refresh: (() -> Unit)? = null
        var termId = 0
            private set
        private var token: String? = null
        private var received = 0L
        private var replay = 0L
        private var acked = 0L
        private var ackPending = false
        private val timeout = Runnable {
            if (sid >= 0 && termState.value == TermState.OPENING) {
                termError.value = TermError("unavailable", "no answer (the remote Airhand may be too old for terminals)")
                termState.value = TermState.FAILED
            }
        }
        private val ack = Runnable {
            ackPending = false
            if (termState.value == TermState.OPEN && received > acked) {
                acked = received
                command { Commands.terminalAck(it, termId, received) }
            }
        }

        internal fun open(savedToken: String? = null) {
            if (sid < 0 || screen == 0L || termState.value in listOf(TermState.EXITED, TermState.FAILED)) return
            cancelTimers()
            if (savedToken != null) token = savedToken
            termId = ++nextTerm
            termState.value = TermState.OPENING
            command { Commands.terminalOpen(it, termId, size.first, size.second, token?.let { t -> t to received }, screen) }
            main.postDelayed(timeout, OPEN_TIMEOUT_MS)
        }

        internal fun event(e: JSONObject) {
            when (e.optString("type")) {
                "terminalOpened" -> {
                    if (termState.value != TermState.OPENING) return
                    main.removeCallbacks(timeout)
                    val offset = e.optLong("offset")
                    if (e.optBoolean("resumed") && offset > received) notice(R.string.terminal_gap)
                    else if (!e.optBoolean("resumed") && token != null) notice(R.string.terminal_new_shell)
                    token = e.optString("token")
                    if (label.value == "#$number" && !e.isNull("number")) label.value = "#${e.getInt("number")}"
                    replay = e.optLong("replay")
                    received = offset
                    acked = offset
                    termState.value = TermState.OPEN
                    sendResize()
                }
                "terminalUpdate" -> {
                    if (termState.value != TermState.OPEN) return
                    received += e.optLong("bytes")
                    // 解析完才确认。小包合并，不能等到画面可见才确认后台终端。
                    if (received - acked >= 32 * 1024) {
                        main.removeCallbacks(ack)
                        ack.run()
                    } else if (!ackPending) {
                        ackPending = true
                        main.postDelayed(ack, 30)
                    }
                    if (received > replay) send(e.optString("reply"))
                    if (active.value !== this) unread.value = true
                    else {
                        refresh?.invoke()
                        if (e.optBoolean("bell")) gestures.tryEmit(Gesture.BELL)
                    }
                }
                "terminalExited" -> {
                    cancelTimers()
                    token = null
                    exitCode.value = if (e.isNull("code")) null else e.optInt("code")
                    termState.value = TermState.EXITED
                }
                "terminalFailed" -> {
                    cancelTimers()
                    val error = e.optString("error").ifBlank { "unavailable" }
                    if (error == "expired") token = null
                    termError.value = TermError(error, e.optStringOrNull("detail"))
                    termState.value = TermState.FAILED
                }
            }
        }

        private fun notice(res: Int) = Toast.makeText(app, "${label.value} · ${app.getString(res)}", Toast.LENGTH_LONG).show()

        fun restart() {
            if (closed || screen == 0L) return
            Native.screenRelease(screen)
            screen = Native.screenCreate(size.first, size.second)
            token = null
            received = 0
            exitCode.value = null
            termError.value = null
            termState.value = TermState.OPENING
            refresh?.invoke()
            open()
        }

        private fun cancelTimers() {
            main.removeCallbacks(timeout)
            main.removeCallbacks(ack)
            ackPending = false
        }

        internal fun dispose() {
            cancelTimers()
            refresh = null
            Native.screenRelease(screen)
            screen = 0
            commands.clearHistory()
            commands.draft = ""
        }

        private fun action(op: String, args: JSONObject = JSONObject()): String {
            val result = Native.screenAction(screen, args.put("op", op).toString()) ?: return ""
            return JSONObject(result).optString("data")
        }

        private fun sendResize() {
            if (termState.value == TermState.OPEN) command { Commands.terminalResize(it, termId, size.first, size.second) }
        }

        fun resize(cols: Int, rows: Int) {
            if (screen == 0L || size.first == cols && size.second == rows) return
            size = cols to rows
            action("resize", JSONObject().put("cols", cols).put("rows", rows))
            sendResize()
            refresh?.invoke()
        }

        val acceptsInput: Boolean
            get() = !closed && sid >= 0 && active.value === this && phase.value == RemoteSession.Phase.Live &&
                screen != 0L && termState.value == TermState.OPEN

        private fun send(data: String) {
            if (data.isEmpty()) return
            for (part in chunks(data, INPUT_CHUNK)) command { Commands.terminalInput(it, termId, part) }
        }

        private fun input(op: String, args: JSONObject): Boolean {
            if (!acceptsInput) return false
            val data = action(op, args)
            if (data.isEmpty()) return false
            send(data)
            if (scrolledBack.value || op == "scroll") refresh?.invoke()
            return true
        }

        private fun mods(ctrl: Boolean, alt: Boolean, shift: Boolean = false) =
            (if (ctrl) 4 else 0) + (if (alt) 2 else 0) + (if (shift) 1 else 0)

        fun key(name: String, ctrl: Boolean = false, alt: Boolean = false, shift: Boolean = false) {
            input("key", JSONObject().put("name", name).put("mods", mods(ctrl, alt, shift)))
        }

        fun text(s: String, ctrl: Boolean = false, alt: Boolean = false) {
            input("text", JSONObject().put("text", s).put("mods", mods(ctrl, alt)))
        }

        fun paste(s: String, enter: Boolean = false): Boolean =
            s.isNotEmpty() && s.length <= MAX_PASTE && input("paste", JSONObject().put("text", s).put("enter", enter))

        fun scroll(lines: Int, x: Int, y: Int) {
            if (!acceptsInput) return
            send(action("scroll", JSONObject().put("lines", lines).put("x", x).put("y", y)))
            refresh?.invoke()
        }

        fun scrollToBottom() {
            action("bottom")
            refresh?.invoke()
        }

        fun copyText(done: (String) -> Unit) {
            val id = screen
            scope.launch(Dispatchers.Default) {
                val text = Native.screenAction(id, """{"op":"copy"}""")?.let { JSONObject(it).optString("data") }.orEmpty()
                ui { if (active.value === this@Tab && id == screen) done(text) }
            }
        }
    }

    // ───────────────────────────── 其他 ─────────────────────────────

    /** 给当前会话发命令（`make` 拿到会话的 sid）。没连上时丢掉 */
    private fun command(make: (sid: Int) -> JSONObject) {
        val h = handle
        val s = sid
        if (h == 0L || s < 0 || closed) return
        val cmd = make(s)
        val r = Native.ctlCall(h, cmd.toString())
        if (r.contains("\"err\"")) Log.w(TAG, "${cmd.optString("cmd")} failed: $r")
    }

    /** 立即重试（等对方上线时用户点了"重试"） */
    fun retryNow() = signal()

    /** 断开这台电脑，释放本地屏幕；被控端继续运行。只有 closeTab 才结束程序。 */
    fun close() {
        if (closed) return
        val (h, s) = handle to sid
        tabs.value.forEach { it.dispose() }
        closed = true
        signal()
        if (h != 0L && s >= 0) {
            thread(name = "airhand-close") {
                Native.ctlCall(h, Commands.disconnect(s).toString())
            }
        }
        scope.cancel()
        _phase.value = RemoteSession.Phase.Closed
    }

    companion object {
        private const val TAG = "airhand"
        private const val FIRST_SERVER_WAIT_MS = 12_000L
        private const val RETRY_MS = 800L
        private const val OFFLINE_RECHECK_MS = 60_000L

        /** 开终端之后这么久没有回答：对方的 Airhand 多半太旧，不认识终端的消息 */
        private const val OPEN_TIMEOUT_MS = 15_000L

        /** 一次最多粘贴这么多（和桌面一样） */
        const val MAX_PASTE = 512 * 1024

        /** 一条输入最多这么长（长的粘贴分几条发） */
        private const val INPUT_CHUNK = 64 * 1024

        const val MAX_TABS = 8

        /** 终端会话用不上画质，Rust 那边要一个：按默认的 */
        private val SETTINGS = Quality(30, 4000, 1080, true, Codec.H264)

        /** 切开的位置不在代理对中间（和桌面的 term-text.ts 一样）：不超过 `max`，`max` 落在代理对中间时往前退一个 */
        fun cut(s: String, max: Int): Int {
            if (max >= s.length) return s.length
            if (max <= 0) return 0
            return if (Character.isHighSurrogate(s[max - 1]) && Character.isLowSurrogate(s[max])) max - 1 else max
        }

        /** 长的输入切成几条，每条都是完整的字符 */
        fun chunks(s: String, max: Int): List<String> {
            require(max > 0)
            val out = ArrayList<String>()
            var i = 0
            while (i < s.length) {
                var end = cut(s, i + minOf(max, s.length - i))
                if (end == i) end += 2 // max=1 且第一个字符是代理对
                out += s.substring(i, end)
                i = end
            }
            return out
        }
    }
}
