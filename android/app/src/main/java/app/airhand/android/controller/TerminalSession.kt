package app.airhand.android.controller

import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.util.Log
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
import app.airhand.android.ui.terminal.TerminalWebView
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import org.json.JSONObject
import kotlin.concurrent.thread

/**
 * 远程终端（终端会话，见 Rust 的 `airhand_proto::terminal`）：不传画面，在对方电脑上开一个终端，用 xterm.js 显示
 * （[TerminalWebView]）。和桌面控制台的 `client/src/lib/terminal.ts` 是同一套做法。
 *
 * * 连接、断线重连、等对方上线和 [RemoteSession] 一样（重连凭证、配对码），只是连接选项里带着 `terminal`：
 *   对方不采集画面。第一次就没连上（控制码不对、要配对码、对方没开远程终端……）是 [RemoteSession.Phase.Failed]，
 *   回到首页说明原因；
 * * 会话断了（网络断了）对方把终端留着（最多 30 分钟）、里面的程序照常运行；重连之后带着对方给的凭证（token）和
 *   收到了哪里再开，就接回原来的终端，断开期间的输出补上；
 * * 流量控制：页面里的 xterm 处理完一段输出才确认（terminalAck）。对方发出去、没确认的输出有上限，
 *   `cat` 大文件时输出不会在中间越积越多，Ctrl+C 也马上起作用。
 *
 * 连接在自己的线程上；终端的状态（开着第几个、收到了哪里……）都在主线程上改，和页面的消息一个顺序。
 * 同一时间一个终端会话（和远程画面的会话互不影响），属于整个应用：离开终端界面再回来还是它。
 */
class TerminalSession(
    private val app: AirhandApp,
    val code: String,
    /** 配对码（对方要求配对、或者对方的身份变了要重新配对时用户输入的），只用于这一次连接 */
    pairing: String? = null,
) : TerminalWebView.Listener {
    /** 终端现在怎么样（会话连着的时候）：正在开 / 接回、开着、里面的程序退出了、开不了 */
    enum class TermState { OPENING, OPEN, EXITED, FAILED }

    /** 开不了的原因（Rust 的 `TermError`：unavailable / noUser / tooMany / expired / spawnFailed）和技术信息 */
    data class TermError(val error: String, val detail: String?)

    /** 页面上的手势，界面来处理 */
    enum class Gesture { TAP, LONG_PRESS, BELL }

    private val client = app.controller
    private val main = Handler(Looper.getMainLooper())
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)

    private val _phase = MutableStateFlow<RemoteSession.Phase>(RemoteSession.Phase.Connecting)
    val phase: StateFlow<RemoteSession.Phase> = _phase.asStateFlow()

    private val saved = app.devices.get(code)
    val hostName = MutableStateFlow(saved?.title() ?: "")
    val hostOs = MutableStateFlow(saved?.hostOs ?: "")

    /** 对方报告的平台（Hello 之后才有） */
    val platform = MutableStateFlow(OsKind.UNKNOWN)

    /** 往返时延（输入、输出都走控制通道） */
    val rttMs = MutableStateFlow<Float?>(null)

    /** 安全码（连上之后才有）：对方屏幕上显示的是同一个 */
    val safety = MutableStateFlow<String?>(null)
    val termState = MutableStateFlow(TermState.OPENING)

    /** 里面的程序的退出码（[TermState.EXITED]，不知道时为 null） */
    val exitCode = MutableStateFlow<Int?>(null)
    val termError = MutableStateFlow<TermError?>(null)
    val fontSize = MutableStateFlow(app.settings.value.terminalFont)
    val scrolledBack = MutableStateFlow(false)
    internal val commands = TerminalCommands()

    private val _gestures = MutableSharedFlow<Gesture>(extraBufferCapacity = 8)
    val gestures: SharedFlow<Gesture> = _gestures.asSharedFlow()

    private val _web = MutableStateFlow(TerminalWebView(app, fontSize.value, this))

    /**
     * 显示终端的页面：会话一开始就建好（主线程），界面只是把它放进来。页面的进程没了（系统在后台收回了内存）时换一个新的
     * （[onGone]），界面跟着换
     */
    val webView: StateFlow<TerminalWebView> = _web.asStateFlow()
    private val web: TerminalWebView get() = _web.value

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

    /** 这个会话里的终端的编号（每开一次、接回一次加一） */
    private var termId = 0

    /** 接回终端用的凭证（对方开好时给的） */
    private var token: String? = null

    /** 交给页面的输出到了哪里（下一个字节的位置）：接回终端时从这里接着要 */
    private var received = 0L

    /** 页面量出来的终端大小（字符数），还没量时是 0 */
    private var cols = 0
    private var rows = 0
    private var openTimeout: Runnable? = null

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
                val cmd = Commands.connect(code, resume, SETTINGS, hostKey, pairing, terminal = true)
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
                            ui { token = null }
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
        sid = ok.getInt("sid")
        resume = Resume.fromJson(ok.optJSONArray("resume")) ?: resume
        ok.optString("hostKey").takeIf { it.isNotBlank() }?.let { hostKey = it }
        safety.value = ok.optString("safety").takeIf { it.isNotBlank() }
        pairing = null
        val name = ok.optString("hostName")
        val os = ok.optString("hostOs")
        if (name.isNotBlank() && saved?.alias.isNullOrBlank()) hostName.value = name
        if (os.isNotBlank()) hostOs.value = os
        // 和桌面一样：画质这些远程画面的偏好不动，只记下这台电脑和重连凭证
        app.devices.connected(code, name, os, resume ?: "", hostKey)
        connectedOnce = true
        _phase.value = RemoteSession.Phase.Live
        ui { openTerminal() }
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
                    // 对方是 Windows：输出来自 ConPTY（换行、改大小时的重排由它做）
                    web.call("windows", p == OsKind.WINDOWS)
                    if (name.isNotBlank() && saved?.alias.isNullOrBlank()) hostName.value = name
                }
            }
            "stats" -> rttMs.value = if (e.isNull("rttMs")) null else e.optDouble("rttMs").toFloat()
            "terminalOpened" -> {
                val term = e.optInt("term")
                val tok = e.optString("token")
                val offset = e.optLong("offset")
                val resumed = e.optBoolean("resumed")
                ui { onOpened(term, tok, offset, resumed) }
            }
            "terminalOutput" -> {
                val term = e.optInt("term")
                val data = e.optString("data")
                val bytes = e.optLong("bytes")
                ui { onOutput(term, data, bytes) }
            }
            "terminalExited" -> {
                val term = e.optInt("term")
                val c = if (e.isNull("code")) null else e.optInt("code")
                ui { onExited(term, c) }
            }
            "terminalFailed" -> {
                val term = e.optInt("term")
                val err = TermError(e.optString("error").ifBlank { "unavailable" }, e.optStringOrNull("detail"))
                ui { onFailed(term, err) }
            }
        }
    }

    // ───────────────────────────── 终端（主线程）─────────────────────────────

    /** 会话连上了：开终端，断线前开着的就接回来。程序退出了、开不了的不再开（用户点"重新打开"才开新的） */
    private fun openTerminal() {
        if (sid < 0) return
        if (termState.value == TermState.EXITED || termState.value == TermState.FAILED) return
        termState.value = TermState.OPENING
        termId++
        val id = termId
        val (c, r) = size()
        val t = token
        Log.d(TAG, "terminal $id: opening ${c}x$r${if (t != null) " (resuming from $received)" else ""}")
        command { Commands.terminalOpen(it, id, c, r, t?.let { tok -> tok to received }) }
        openTimeout?.let(main::removeCallbacks)
        val timeout = Runnable {
            if (termId != id || termState.value != TermState.OPENING || sid < 0) return@Runnable
            // 对方的 Airhand 多半太旧，不认识终端的消息
            termError.value = TermError("unavailable", "no answer (the remote Airhand may be too old for terminals)")
            termState.value = TermState.FAILED
        }
        openTimeout = timeout
        main.postDelayed(timeout, OPEN_TIMEOUT_MS)
    }

    /** 终端的大小：页面量出来的；还没量（终端界面还没打开）时按屏幕的大小估一个，打开之后再改 */
    private fun size(): Pair<Int, Int> {
        if (cols > 0 && rows > 0) return cols to rows
        val dm = app.resources.displayMetrics
        val w = dm.widthPixels / dm.density
        val h = dm.heightPixels / dm.density
        val font = fontSize.value.toFloat()
        // 等宽字大约 0.6 个字号宽，一行大约 1.3 个字号高；上下还有状态栏、标题栏、快捷键栏
        return ((w - 8) / (font * 0.6f)).toInt().coerceIn(20, 500) to ((h - 170) / (font * 1.3f)).toInt().coerceIn(5, 300)
    }

    private fun onOpened(term: Int, tok: String, offset: Long, resumed: Boolean) {
        if (term != termId) return
        if (resumed && offset > received) {
            // 断开太久，中间有一段输出对方没留住
            web.call("note", app.getString(R.string.terminal_gap))
        } else if (!resumed && token != null) {
            // 原来的终端已经不在了，这是新开的
            web.call("note", app.getString(R.string.terminal_new_shell))
        }
        openTimeout?.let(main::removeCallbacks)
        token = tok
        received = offset
        web.call("begin", termId, offset)
        termState.value = TermState.OPEN
        // 对方开的时候按的是那时的大小：期间可能变了
        sendResize()
    }

    private fun onOutput(term: Int, data: String, bytes: Long) {
        if (term != termId) return
        received += bytes
        web.call("write", data, received, termId)
    }

    private fun onExited(term: Int, c: Int?) {
        if (term != termId) return
        exitCode.value = c
        termState.value = TermState.EXITED
        token = null
    }

    private fun onFailed(term: Int, err: TermError) {
        if (term != termId) return
        openTimeout?.let(main::removeCallbacks)
        if (err.error == "expired" && token != null) {
            // 要接回的终端不在了（断开太久、对方重启过）：开一个新的
            token = null
            web.call("note", app.getString(R.string.terminal_expired))
            openTerminal()
            return
        }
        termError.value = err
        termState.value = TermState.FAILED
    }

    /** 程序退出了 / 开不了之后，开一个新的终端 */
    fun restart() {
        token = null
        exitCode.value = null
        termError.value = null
        termState.value = TermState.OPENING
        web.call("reset")
        openTerminal()
    }

    private fun sendResize() {
        if (sid < 0 || termState.value != TermState.OPEN || cols <= 0 || rows <= 0) return
        val id = termId
        val (c, r) = cols to rows
        Log.d(TAG, "terminal $id: ${c}x$r")
        command { Commands.terminalResize(it, id, c, r) }
    }

    // ── 页面发来的（TerminalWebView.Listener，主线程）──

    override fun onReady(cols: Int, rows: Int, measured: Boolean) {
        if (measured) onSize(cols, rows)
    }

    val acceptsInput: Boolean
        get() = !closed && sid >= 0 && phase.value == RemoteSession.Phase.Live && termState.value == TermState.OPEN

    override fun onData(term: Int, data: String) {
        if (!acceptsInput || term != termId) return
        val id = termId
        for (part in chunks(data, INPUT_CHUNK)) command { Commands.terminalInput(it, id, part) }
    }

    override fun onSize(cols: Int, rows: Int) {
        if (cols <= 0 || rows <= 0) return
        this.cols = cols
        this.rows = rows
        if (redraw && rows > 1 && sid >= 0 && termState.value == TermState.OPEN) {
            // 大小变一下（再变回来）：程序收到 SIGWINCH 会重画整个屏幕
            redraw = false
            val id = termId
            command { Commands.terminalResize(it, id, cols, rows - 1) }
        }
        sendResize()
    }

    override fun onAck(term: Int, offset: Long) {
        if (term != termId || sid < 0 || termState.value != TermState.OPEN) return
        command { Commands.terminalAck(it, term, offset) }
    }

    override fun onTap() {
        _gestures.tryEmit(Gesture.TAP)
    }

    override fun onLongPress() {
        _gestures.tryEmit(Gesture.LONG_PRESS)
    }

    override fun onScroll(scrolled: Boolean) {
        scrolledBack.value = scrolled
    }

    override fun onFont(size: Int) {
        val s = size.coerceIn(Settings.TERMINAL_FONT_MIN, Settings.TERMINAL_FONT_MAX)
        fontSize.value = s
        if (app.settings.value.terminalFont != s) app.updateSettings { it.copy(terminalFont = s) }
    }

    override fun onBell() {
        _gestures.tryEmit(Gesture.BELL)
    }

    override fun onGone() {
        if (closed) return
        // 页面的进程没了（系统在后台收回了内存、崩溃了）：换一个新的页面，终端照常。之前显示的没了，
        // 交给旧页面、还没确认的输出也没了：都确认掉（不然对方的窗口满了就不再发），再让终端里的程序重画一遍
        Log.w(TAG, "the terminal page is gone, starting a new one")
        val old = web
        scrolledBack.value = false
        _web.value = TerminalWebView(app, fontSize.value, this)
        old.release()
        web.call("windows", platform.value == OsKind.WINDOWS)
        web.call("inset", inset)
        web.call("note", app.getString(R.string.terminal_redrawn))
        web.call("begin", termId, received)
        if (sid >= 0 && termState.value == TermState.OPEN) {
            val (id, at) = termId to received
            command { Commands.terminalAck(it, id, at) }
            redraw = true
        }
    }

    /** 新的页面量出大小之后让程序重画（[onGone]） */
    private var redraw = false

    // ───────────────────────────── 输入（界面调用，主线程）─────────────────────────────

    /** 快捷键栏 / 外接键盘的特殊键（W3C 的 KeyboardEvent.key，见 client/mobile-terminal/keys.js） */
    fun key(name: String, ctrl: Boolean = false, alt: Boolean = false, shift: Boolean = false) {
        if (acceptsInput) web.call("key", name, mods(ctrl, alt, shift))
    }

    /** 软键盘 / 外接键盘打的字 */
    fun text(s: String, ctrl: Boolean = false, alt: Boolean = false) {
        if (acceptsInput && s.isNotEmpty()) web.call("text", s, mods(ctrl, alt, false))
    }

    /** 走 xterm 的括号粘贴。不能截断命令后执行，也不能把重连之前的草稿发给新终端。 */
    fun paste(s: String, enter: Boolean = false): Boolean {
        if (!acceptsInput || s.isEmpty() || s.length > MAX_PASTE) return false
        web.call("paste", s, enter, termId)
        return true
    }

    fun setFont(size: Int) {
        val s = size.coerceIn(Settings.TERMINAL_FONT_MIN, Settings.TERMINAL_FONT_MAX)
        web.call("font", s)
        onFont(s)
    }

    /** 软键盘挡住的高度（dp，就是页面的 CSS 像素）：终端不改大小，页面把光标所在的行挪到键盘上面 */
    fun setInset(dp: Int) {
        if (dp == inset) return
        inset = dp
        web.call("inset", dp)
    }

    private var inset = 0

    /** 回到最新的输出 */
    fun scrollToBottom() = web.call("bottom")

    /** 最近的输出的文字（"复制文字"） */
    fun copyText(done: (String) -> Unit) = web.copyText(COPY_LINES, done)

    private fun mods(ctrl: Boolean, alt: Boolean, shift: Boolean): JSONObject =
        JSONObject().put("ctrl", ctrl).put("alt", alt).put("shift", shift)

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

    /** 结束：关掉终端（里面的程序随之结束），再断开 */
    fun close() {
        if (closed) return
        val (h, s, id) = Triple(handle, sid, termId)
        closed = true
        commands.clearHistory()
        commands.draft = ""
        signal()
        openTimeout?.let(main::removeCallbacks)
        if (h != 0L && s >= 0) {
            thread(name = "airhand-close") {
                Native.ctlCall(h, Commands.terminalClose(s, id).toString())
                Native.ctlCall(h, Commands.disconnect(s).toString())
            }
        }
        scope.cancel()
        web.release()
        if (_phase.value !is RemoteSession.Phase.Failed) _phase.value = RemoteSession.Phase.Closed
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

        /** "复制文字"最多拿最近这么多行 */
        private const val COPY_LINES = 2000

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
