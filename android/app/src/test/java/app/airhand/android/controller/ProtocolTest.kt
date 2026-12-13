package app.airhand.android.controller

import app.airhand.android.core.Codec
import app.airhand.android.core.GamepadSupport
import app.airhand.android.core.ExtensionState
import app.airhand.android.core.PrivacyState
import app.airhand.android.core.Quality
import app.airhand.android.core.SystemAction
import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File

/**
 * 和 Rust、桌面 / 网页控制台共用的协议样例（`crates/airhand-link/tests/protocol.json`，由 Rust 的测试生成）：
 * 媒体包按 [Media] 解析出来要和 Rust 打包时一样；[Input]、[Commands] 拼出来的 JSON 要和 Rust 认的一样。
 */
class ProtocolTest {
    private val repo = File(System.getProperty("airhand.repo") ?: "../..")
    private val fixture = JSONObject(repo.resolve("crates/airhand-link/tests/protocol.json").readText())

    private fun bytes(hex: String) = ByteArray(hex.length / 2) { hex.substring(it * 2, it * 2 + 2).toInt(16).toByte() }
    private fun hex(b: ByteArray, from: Int) = b.drop(from).joinToString("") { "%02x".format(it) }

    /** JSON 值相等（数字按数值比较：org.json 解析出来的类型不一定和拼的时候一样） */
    private fun same(a: Any?, b: Any?): Boolean = when {
        a is JSONObject && b is JSONObject -> a.length() == b.length() && a.keys().asSequence().all { key ->
            b.has(key) && same(a.get(key), b.get(key))
        }
        a is JSONArray && b is JSONArray -> a.length() == b.length() && (0 until a.length()).all { same(a.get(it), b.get(it)) }
        a is Number && b is Number -> a.toDouble() == b.toDouble()
        else -> a == b
    }

    private fun assertSame(want: Any?, have: Any?) = assertTrue("want $want\nhave $have", same(want, have))

    @Test
    fun mediaPacketsParse() {
        val media = fixture.getJSONArray("media")
        assertTrue(media.length() >= 7)
        // 有一个包的头比 24 字节长（以后的版本加了字段）：负载从头里写的长度处开始
        assertTrue((0 until media.length()).any { Media.headerLen(bytes(media.getJSONObject(it).getString("hex"))) > Media.HEADER })
        for (i in 0 until media.length()) {
            val m = media.getJSONObject(i)
            val name = m.getString("name")
            val b = bytes(m.getString("hex"))
            assertEquals(name, m.getInt("kind"), Media.kind(b))
            assertEquals(name, m.getString("payload"), hex(b, Media.payload(b)))
            when (Media.kind(b)) {
                Media.VIDEO -> assertEquals(
                    name,
                    Media.Video(
                        m.getInt("seq"), m.getBoolean("key"), Codec.fromWire(m.getString("codec"))!!,
                        m.getInt("width"), m.getInt("height"), m.getLong("captureUs"),
                    ),
                    Media.video(b),
                )
                Media.AUDIO -> assertEquals(name, Media.Audio(m.getInt("seq"), m.getBoolean("start"), m.getLong("captureUs")), Media.audio(b))
                else -> {
                    val s = m.optJSONObject("shape")
                    val shape = s?.let { Media.Shape(it.getInt("width"), it.getInt("height"), it.getInt("hotX"), it.getInt("hotY")) }
                    assertEquals(
                        name,
                        Media.Cursor(
                            m.getBoolean("visible"), shape, m.getInt("slot"), m.getBoolean("cached"),
                            inFrame = m.getBoolean("inFrame"),
                        ),
                        Media.cursor(b),
                    )
                }
            }
        }
        assertEquals(0, Media.kind(ByteArray(10)))
        // 不认识的编码格式：不猜成 H.264
        val first = bytes(media.getJSONObject(0).getString("hex"))
        first[2] = 9
        assertEquals(null, Media.video(first))
        assertEquals(media.getJSONObject(0).getInt("seq"), Media.seq(first))
        // 头的长度不对（比 24 短、比包还长）：不是合法的包
        for (bad in listOf(23, 200)) {
            val p = bytes(media.getJSONObject(0).getString("hex"))
            p[3] = bad.toByte()
            assertEquals("头的长度 $bad", 0, Media.kind(p))
        }
    }

    @Test
    fun inputEventsMatchRust() {
        val want = fixture.getJSONArray("input")
        val have = listOf(
            Input.move(0.5f, 0.25f),
            Input.delta(-3, 7),
            Input.button(Input.RIGHT, true),
            Input.wheel(0, -120),
            Input.key("KeyA", false),
            Input.text("你好"),
            Input.releaseAll(),
            Input.touch(1, Input.DOWN, 0.25f, 0.75f),
            Input.system(SystemAction.BACK),
            Input.gamepad(1, PadState(buttons = XInput.A or XInput.DPAD_UP, rightTrigger = 255, leftX = -32768, leftY = 32767, rightY = -1)),
            Input.gamepadRemoved(1),
        )
        assertEquals(want.length(), have.size)
        for (i in have.indices) assertSame(want.get(i), have[i])
    }

    @Test
    fun commandsMatchRust() {
        val want = (0 until fixture.getJSONArray("commands").length()).map { fixture.getJSONArray("commands").getJSONObject(it) }
            .associateBy { it.getString("cmd") }
        val events = JSONArray().put(Input.delta(1, 2)).put(Input.releaseAll())
        assertSame(want["input"], Commands.input(3, events))
        assertSame(want["settings"], Commands.settings(3, Quality(60, 8000, 1080, true, Codec.H265)))
        assertSame(want["keyframe"], Commands.keyframe(3))
        assertSame(want["display"], Commands.display(3, 1))
        assertSame(want["audio"], Commands.audio(3, true))
        assertSame(want["clipboard"], Commands.clipboard(3, "hi"))
        assertSame(want["privacy"], Commands.privacy(3, true))
        assertSame(want["extend"], Commands.extend(3, true))
        assertSame(want["disconnect"], Commands.disconnect(3))
        // 远程终端（TerminalSession）
        assertSame(want["terminalOpen"], Commands.terminalOpen(3, 1, 120, 40, "0f".repeat(16) to 4096L))
        assertSame(want["terminalInput"], Commands.terminalInput(3, 1, "ls\r"))
        assertSame(want["terminalResize"], Commands.terminalResize(3, 1, 80, 24))
        assertSame(want["terminalAck"], Commands.terminalAck(3, 1, 8192))
        assertSame(want["terminalClose"], Commands.terminalClose(3, 1))
        // 新开的终端：resume 是 null（Rust 那边可以不写）
        assertTrue(Commands.terminalOpen(3, 2, 80, 24, null).isNull("resume"))
        // Android 不用的：画面确认走 Native.ctlAck，剪贴板由自己同步，还不能把手机的麦克风交给对方，
        // 只看对方的一个显示器（同时看几个是 view），手机的剪贴板换成文字时不用撤回分享的文件（分享不是复制）
        assertEquals(
            setOf("ack", "application", "clipboardSync", "clipboardCleared", "mic", "view"),
            want.keys - setOf(
                "input", "settings", "keyframe", "display", "audio", "clipboard", "privacy", "extend", "disconnect",
                "terminalOpen", "terminalInput", "terminalResize", "terminalAck", "terminalClose",
            ),
        )
    }

    /** 终端会话：连接选项里带着 terminal（ConnectOptions::terminal），不带时是普通的远程画面 */
    @Test
    fun terminalConnectOption() {
        val q = Quality(30, 4000, 1080, true, Codec.H264)
        assertTrue(Commands.connect("123456", null, q, terminal = true).getBoolean("terminal"))
        assertFalse(Commands.connect("123456", null, q).has("terminal"))
        val viewer = Commands.connect("123456", null, q, viewOnly = true)
        assertTrue(viewer.getBoolean("viewOnly"))
        assertFalse(viewer.has("terminal"))
        assertFalse(Commands.connect("123456", null, q).has("viewOnly"))
    }

    /** 终端的输入切成几条发时不拆开代理对（和桌面的 term-text.ts 一样） */
    @Test
    fun terminalInputChunks() {
        val s = "ab\uD83D\uDE42cd"
        assertEquals(2, TerminalSession.cut(s, 3))
        assertEquals(2, TerminalSession.cut(s, 2))
        assertEquals(4, TerminalSession.cut(s, 4))
        assertEquals(s.length, TerminalSession.cut(s, 99))
        val long = "命令\uD83D\uDE42".repeat(1000) + "\r"
        for (max in listOf(1, 2, 3, 7, 64, 4096)) {
            val parts = TerminalSession.chunks(long, max)
            assertEquals("max $max", long, parts.joinToString(""))
            for (p in parts) {
                assertTrue("max $max: ${p.length}", p.length <= maxOf(max, 2))
                assertFalse(Character.isHighSurrogate(p.last()))
                assertFalse(Character.isLowSurrogate(p.first()))
            }
        }
        assertEquals(emptyList<String>(), TerminalSession.chunks("", 10))
    }

    @Test
    fun extensionStatesMatchRust() {
        assertEquals(listOf("unavailable", "off", "starting", "on", "privacy", "failed"), ExtensionState.entries.map { it.wire })
        assertEquals(ExtensionState.UNAVAILABLE, ExtensionState.fromWire("somethingNew"))
        assertEquals(listOf(ExtensionState.STARTING, ExtensionState.ON), ExtensionState.entries.filter { it.active })
        assertFalse(ExtensionState.PRIVACY.usable)
        assertTrue(ExtensionState.FAILED.usable)
    }

    /** 会话事件 `privacy` 的状态（Rust 的 `PrivacyState`，camelCase）；不认识的当作开不了 */
    @Test
    fun privacyStatesMatchRust() {
        assertEquals(
            listOf("unavailable", "notAllowed", "off", "starting", "on", "failed"),
            PrivacyState.entries.map { it.wire },
        )
        for (s in PrivacyState.entries) assertEquals(s, PrivacyState.fromWire(s.wire))
        assertEquals(PrivacyState.UNAVAILABLE, PrivacyState.fromWire("somethingNew"))
        assertEquals(PrivacyState.UNAVAILABLE, PrivacyState.fromWire(null))
        assertEquals(listOf(PrivacyState.STARTING, PrivacyState.ON), PrivacyState.entries.filter { it.active })
        assertEquals(
            listOf(PrivacyState.OFF, PrivacyState.STARTING, PrivacyState.ON, PrivacyState.FAILED),
            PrivacyState.entries.filter { it.usable },
        )
    }

    /** 会话事件 `gamepad` 的状态（Rust 的 `GamepadSupport`，camelCase）；不认识的当作不支持 */
    @Test
    fun gamepadStatesMatchRust() {
        assertEquals(
            listOf("unsupported", "noDriver", "noPermission", "ready", "failed"),
            GamepadSupport.entries.map { it.wire },
        )
        for (s in GamepadSupport.entries) assertEquals(s, GamepadSupport.fromWire(s.wire))
        assertEquals(GamepadSupport.UNSUPPORTED, GamepadSupport.fromWire("somethingNew"))
        assertEquals(listOf(GamepadSupport.READY, GamepadSupport.FAILED), GamepadSupport.entries.filter { it.usable })
    }

    /** 手柄：-1..1 换成 XInput 的范围，摇杆的小抖动不算变了，按钮变了的不和前面的合并（和控制台的 gamepad.ts 一样） */
    @Test
    fun gamepadStatesConvertAndCoalesce() {
        assertEquals(-32768, PadState.stick(-1f))
        assertEquals(32767, PadState.stick(1f))
        assertEquals(16384, PadState.stick(0.5f))
        assertEquals(255, PadState.trigger(2f))
        val rest = PadState()
        assertTrue(rest.differs(null))
        assertTrue(PadState(leftX = 1).differs(rest))
        assertFalse(PadState(leftX = 1000 + PadState.STICK_STEP - 1).differs(PadState(leftX = 1000)))
        assertTrue(PadState(buttons = XInput.B).differs(rest))
        val pending = ArrayList<Any>()
        for (e in listOf(
            Input.gamepad(0, PadState(leftX = 1)), Input.gamepad(0, PadState(leftX = 2)),
            Input.gamepad(0, PadState(buttons = XInput.A, leftX = 3)), Input.gamepad(1, PadState(buttons = XInput.A)),
        )) {
            Input.append(pending, e)
        }
        assertSame(
            JSONArray().put(Input.gamepad(0, PadState(leftX = 2))).put(Input.gamepad(0, PadState(buttons = XInput.A, leftX = 3)))
                .put(Input.gamepad(1, PadState(buttons = XInput.A))),
            JSONArray(pending),
        )
    }

    /** connect：控制码加上连接选项（和桌面版、网页版一样的 ConnectOptions） */
    @Test
    fun connectOptionsMatchRust() {
        val want = fixture.getJSONObject("connectOptions")
        val resume = Resume.fromJson(want.getJSONArray("resume"))
        val have = Commands.options(resume, Quality(60, 8000, 1080, true, Codec.H265), "ab".repeat(32), "482913", audio = true, privacy = true)
        assertSame(want, have)
        val cmd = Commands.connect("123 456", resume, Quality(60, 8000, 1080, true, Codec.H265), "ab".repeat(32), "482913", audio = true, privacy = true)
        assertEquals("connect", cmd.getString("cmd"))
        assertEquals("123 456", cmd.getString("code"))
        assertSame(want, JSONObject(cmd.toString()).apply { remove("cmd"); remove("code") })
    }

    @Test
    fun movesCoalesceWithoutCrossingClicks() {
        val pending = ArrayList<Any>()
        for (e in listOf(
            Input.move(0.1f, 0.1f), Input.move(0.2f, 0.3f),
            Input.delta(1, 2), Input.delta(3, -1), Input.button(Input.RIGHT, false), Input.delta(1, 1),
        )) {
            Input.append(pending, e)
        }
        assertSame(
            JSONArray().put(Input.move(0.2f, 0.3f)).put(Input.delta(4, 1)).put(Input.button(Input.RIGHT, false)).put(Input.delta(1, 1)),
            JSONArray(pending),
        )
    }

    @Test
    fun resumeTokenRoundtrip() {
        val hex = "000102030405060708090a0b0c0d0eff"
        val json = Resume.toJson(hex) as JSONArray
        assertEquals(16, json.length())
        assertEquals(255, json.getInt(15))
        assertEquals(hex, Resume.fromJson(json))
        assertEquals(JSONObject.NULL, Resume.toJson(null))
        assertEquals(JSONObject.NULL, Resume.toJson("12"))
        assertNull(Resume.fromJson(JSONArray().put(1)))
    }
}
