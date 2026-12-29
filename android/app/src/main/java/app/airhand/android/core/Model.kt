package app.airhand.android.core

import org.json.JSONArray
import org.json.JSONObject
import kotlin.math.roundToInt

/** 视频编码格式，与 Rust 的 `airhand_proto::session::Codec` 对应（JSON 里是 `wire`，媒体包头里是 `id`） */
enum class Codec(val id: Int, val wire: String, val mime: String, val label: String) {
    H264(0, "h264", "video/avc", "H.264"),
    H265(1, "h265", "video/hevc", "H.265 / HEVC"),
    AV1(2, "av1", "video/av01", "AV1"),
    AV1_HIGH(3, "av1High", "video/av01", "AV1 4:4:4"),
    // 仅识别协议编号。RIV 混合帧没有对应的 MediaCodec MIME，不能当作 H.264 解码。
    RIV(4, "riv", "", "RIV");

    companion object {
        /** 不分大小写：之前的版本在设置里存的是 "H264" 这样的 */
        fun fromWire(s: String?): Codec? = entries.firstOrNull { it.wire.equals(s, ignoreCase = true) }
        /** 媒体包头里的编号；不认识的格式（对方版本更新）为 null，不猜成 H.264 */
        fun fromId(id: Int): Codec? = entries.firstOrNull { it.id == id }

        /** 压缩率从高到低（与桌面控制台相同：AV1 > HEVC > H.264） */
        val PRIORITY = listOf(AV1, H265, H264)
        /** Android 的编解码候选（按界面顺序）。AV1 High 和 Main 共用 MIME，不能据此认定支持 4:4:4。 */
        val ANDROID = PRIORITY.reversed()
    }
}

/** 画质设置，与 `QualitySettings` 对应（JSON 是 camelCase，和其它界面 JSON 一样） */
data class Quality(
    val fps: Int,
    val kbps: Int,
    val maxShort: Int,
    val adaptive: Boolean = true,
    val codec: Codec = Codec.H264,
) {
    fun toJson(): JSONObject = JSONObject()
        .put("fps", fps)
        .put("bitrateKbps", kbps)
        .put("maxShort", maxShort)
        .put("adaptive", adaptive)
        .put("codec", codec.wire)

    companion object {
        // 与 QualitySettings::sanitized 一致。短边 0 表示原画，桌面编码器最小输出 64 px。
        val FPS = 1..120
        val KBPS = 100..100_000
        val SHORT = 64..65535
        fun validShort(s: Int) = s == 0 || s in SHORT

        /** 直接按十进制转换，避免 1.001 Mbps 在持久化和编辑之间损失 1 kbps。 */
        fun mbps(kbps: Int): String = java.math.BigDecimal.valueOf(kbps.toLong(), 3).stripTrailingZeros().toPlainString()

        fun parseMbps(text: String): Int? {
            val s = text.trim().replace(',', '.')
            if (!Regex("""\d{0,3}(\.\d{1,3})?""").matches(s)) return null
            return s.toBigDecimalOrNull()?.movePointRight(3)?.toInt()?.takeIf { it in KBPS }
        }
    }
}

/** 画质预设：与桌面控制台（client/src/lib/presets.ts）相同 */
enum class Preset(val id: String, val fps: Int, val kbps: Int, val maxShort: Int) {
    SAVER("saver", 24, 1200, 720),
    BALANCED("balanced", 30, 4000, 1080),
    SMOOTH("smooth", 60, 8000, 1080),
    HD("hd", 60, 16000, 1440),
    NATIVE("native", 60, 30000, 0);

    fun quality(codec: Codec) =
        Quality(fps, kbps, maxShort, true, codec)

    companion object {
        val DEFAULT = BALANCED
        fun of(id: String?) = entries.firstOrNull { it.id == id } ?: DEFAULT
        fun match(q: Quality) = entries.firstOrNull { it.quality(q.codec) == q }
    }
}

/**
 * 显示给用户的问题，与 Rust 的 `airhand_link::Problem` 对应（JSON 以 kind 区分）。
 * 文字由 [Messages] 按本机语言生成。
 */
data class Problem(
    val kind: String,
    val detail: String? = null,
    val server: Int? = null,
    val client: Int? = null,
    /** peerIncompatible：对方和本机的会话版本（对方的大就是本机该更新） */
    val peer: Int? = null,
    val ours: Int? = null,
) {
    /** 对方有意结束，或者要用户来决定（对方的身份变了、要配对码、版本不兼容），不应该自动重连 */
    val isFinal get() = kind in FINAL

    /**
     * 端到端握手的问题：要用户输入配对码。对方的身份变了也是：用户确认是对方重装了之后重新配对，
     * 不能不验证就换成新的身份（见 airhand_proto::handshake 的"身份"）
     */
    val needsPairing get() =
        kind == "pairingRequired" || kind == "pairingFailed" || kind == "pairingUnavailable" || kind == "hostKeyChanged"

    companion object {
        private val FINAL = setOf(
            "kicked", "codeChanged", "hostKeyChanged", "pairingRequired", "pairingFailed", "pairingUnavailable", "peerIncompatible",
            "extensionUnavailable",
        )

        fun parse(o: JSONObject?): Problem = if (o == null) Problem("failed", "?") else Problem(
            kind = o.optString("kind", "failed"),
            detail = o.optStringOrNull("detail"),
            server = if (o.has("server")) o.optInt("server") else null,
            client = if (o.has("client")) o.optInt("client") else null,
            peer = if (o.has("peer")) o.optInt("peer") else null,
            ours = if (o.has("ours")) o.optInt("ours") else null,
        )
    }
}

/** 与中转服务器的连接状态 */
sealed interface ServerState {
    data object Connecting : ServerState
    data object Connected : ServerState
    data class Disconnected(val reason: Problem) : ServerState

    companion object {
        fun parse(o: JSONObject): ServerState = when (o.optString("state")) {
            "connected" -> Connected
            "disconnected" -> Disconnected(Problem.parse(o.optJSONObject("reason")))
            else -> Connecting
        }
    }
}

data class DisplayInfo(val index: Int, val name: String, val width: Int, val height: Int, val primary: Boolean) {
    fun toJson(): JSONObject = JSONObject()
        .put("index", index).put("name", name).put("x", 0).put("y", 0)
        .put("width", width).put("height", height).put("primary", primary)

    companion object {
        fun parse(o: JSONObject) = DisplayInfo(
            o.optInt("index"), o.optString("name"), o.optInt("width"), o.optInt("height"), o.optBoolean("primary"),
        )

        fun parseList(a: JSONArray?): List<DisplayInfo> =
            if (a == null) emptyList() else (0 until a.length()).map { parse(a.getJSONObject(it)) }
    }
}

/** 反向摄像头（`CameraState`，JSON 里的名字是 camelCase） */
enum class CameraState(val wire: String) {
    UNSUPPORTED("unsupported"),
    AVAILABLE("available"),
    READY("ready"),
    STREAMING("streaming"),
    BUSY("busy"),
    NO_DRIVER("noDriver"),
    NO_PERMISSION("noPermission"),
    FAILED("failed");

    companion object {
        fun fromWire(s: String?) = entries.firstOrNull { it.wire == s }
    }
}

/** 被控端会话开始时的信息（`SessionEvent::Hello`） */
data class HostHello(
    val hostname: String,
    val os: String,
    val version: String,
    val displays: List<DisplayInfo>,
    val current: Int,
    val codecs: List<Codec>,
    val platform: OsKind,
    /** 能接收多点触摸 */
    val touch: Boolean,
    /** 支持的系统操作（返回、主页……） */
    val actions: List<SystemAction>,
)

/** 系统操作，与 Rust 的 `airhand_proto::session::SystemAction` 对应（JSON 里的名字是 camelCase） */
enum class SystemAction(val wire: String) {
    BACK("back"),
    HOME("home"),
    RECENTS("recents"),
    NOTIFICATIONS("notifications"),
    QUICK_SETTINGS("quickSettings"),
    SCREENSHOT("screenshot"),
    LOCK_SCREEN("lockScreen"),
    POWER_MENU("powerMenu"),
    VOLUME_UP("volumeUp"),
    VOLUME_DOWN("volumeDown");

    companion object {
        fun fromWire(s: String?) = entries.firstOrNull { it.wire == s }
    }
}

data class EncoderInfo(val codec: Codec, val name: String, val hardware: Boolean, val width: Int, val height: Int)

/** 被控端发来的提示（`NoticeView`）。`active`：`awdl` 的（对方 Mac 走 Wi-Fi、AWDL 开着；false 是撤下） */
data class Notice(
    val kind: String,
    val detail: String? = null,
    val screen: Boolean = false,
    val input: Boolean = false,
    val active: Boolean = false,
)

enum class RoutePolicy(val wire: String) {
    AUTO("auto"), PREFER_DIRECT("preferDirect"), RELAY_ONLY("relayOnly");

    companion object {
        fun of(wire: String?) = entries.firstOrNull { it.wire == wire } ?: AUTO
    }
}

data class RouteStats(val state: String, val directMs: Double?, val relayMs: Double?, val family: Int?) {
    companion object {
        fun parse(o: JSONObject) = RouteStats(
            o.optString("state"),
            o.optDouble("directMs").takeIf { it.isFinite() },
            o.optDouble("relayMs").takeIf { it.isFinite() },
            o.optInt("family").takeIf { it == 4 || it == 6 },
        )
    }
}

/**
 * `direct`：被控端当前是否选用直连传输画面和声音，静止画面也会更新。
 * `jitterMs`：往返时延前后两次相差多少（平滑过），还没量过两次时为 null；
 * `stallPct`：最近收到的画面里受丢包影响的占百分之几（等重传卡住过的，或者收到了却解不了、跳过的）。
 */
data class Stats(
    val fps: Float,
    val kbps: Float,
    val rttMs: Float?,
    val width: Int,
    val height: Int,
    val direct: Boolean,
    val jitterMs: Float?,
    val stallPct: Float,
    val route: RouteStats? = null,
)

/** 本机的视频解码器（画面上方的状态信息用）：`hardware` 是不是硬件解码；`decodeMs` 一帧解码要多久（平滑过），还没解出来时为 null */
data class DecoderStats(
    val codec: Codec,
    val name: String,
    val hardware: Boolean,
    val decodeMs: Float?,
)

/**
 * 被控端是哪种系统：决定默认的操作方式、快捷键和导航键。
 * 连上之后以被控端报告的平台（`HostHello.platform`）为准；连上之前（例如"我的设备"里的图标）按系统名称猜
 */
enum class OsKind(val wire: String) {
    WINDOWS("windows"), MAC("mac"), LINUX("linux"), ANDROID("android"), IOS("ios"), UNKNOWN("");

    companion object {
        fun fromWire(s: String?): OsKind = entries.firstOrNull { it.wire == s && s.isNotEmpty() } ?: UNKNOWN

        fun of(os: String?): OsKind {
            val s = os?.lowercase() ?: return UNKNOWN
            return when {
                s.startsWith("android") -> ANDROID
                s.startsWith("ios") || s.startsWith("ipados") -> IOS
                s.contains("windows") -> WINDOWS
                s.contains("mac") || s.contains("os x") -> MAC
                s.isNotBlank() -> LINUX
                else -> UNKNOWN
            }
        }
    }
}

enum class ExtensionPosition(val wire: String) {
    LEFT("left"), RIGHT("right"), ABOVE("above"), BELOW("below");

    companion object {
        fun fromWire(value: String?) = entries.firstOrNull { it.wire == value }
    }
}

/** follow 只在本机使用，握手始终传确定的宽高。 */
data class ExtensionResolution(
    val width: Int,
    val height: Int,
    val follow: Boolean = false,
    val position: ExtensionPosition = ExtensionPosition.RIGHT,
) {
    val valid get() = width in 320..8192 && height in 320..8192 && width * height <= 8192 * 4320
    val landscape get() = width > height

    fun oriented(wide: Boolean, follow: Boolean = this.follow) =
        if (wide == landscape) copy(follow = follow) else copy(width = height, height = width, follow = follow)

    fun presets(): List<ExtensionResolution> = buildList {
        for (scale in listOf(1.0, 0.75, 2.0 / 3, 0.5)) {
            val size = ExtensionResolution((width * scale).roundToInt(), (height * scale).roundToInt())
            if (!size.valid) continue
            add(size.oriented(true))
            if (size.width != size.height) add(size.oriented(false))
        }
    }
}

/** 对方的无线扩展屏（会话事件 `extension`），只对本会话生效。 */
enum class ExtensionState(val wire: String) {
    UNAVAILABLE("unavailable"), OFF("off"), STARTING("starting"), ON("on"), PRIVACY("privacy"), FAILED("failed");

    val active get() = this == STARTING || this == ON
    val usable get() = this != UNAVAILABLE && this != PRIVACY

    companion object {
        fun fromWire(s: String?): ExtensionState = entries.firstOrNull { it.wire == s } ?: UNAVAILABLE
    }
}

/**
 * 被控端的防窥模式（会话事件 `privacy` 的 `state`），与 Rust 的 `airhand_proto::session::PrivacyState` 对应。
 * 对方是 Windows 或 Mac 时才会说；不支持的被控端不说，界面也就没有这个开关
 */
enum class PrivacyState(val wire: String) {
    /** 这台被控端开不了：Windows 没装虚拟显示器驱动 / 不是为所有用户安装的；Mac 没允许"辅助功能" */
    UNAVAILABLE("unavailable"),

    /** 被控端的设置不允许（config.toml 的 privacy_mode） */
    NOT_ALLOWED("notAllowed"),
    OFF("off"),

    /** 正在打开（Windows 换成虚拟显示器要几秒钟） */
    STARTING("starting"),
    ON("on"),

    /** 刚才没能打开（对方已经恢复原样），detail 是原因 */
    FAILED("failed"),

    /** 桌面已遮盖，本机键鼠仍能操作。 */
    SCREEN_ONLY("screenOnly");

    /** 开关是开着的：开着或者正在打开 */
    val active get() = this == ON || this == SCREEN_ONLY || this == STARTING

    /** 这台被控端能开（开关可以点） */
    val usable get() = this != UNAVAILABLE && this != NOT_ALLOWED

    companion object {
        /** 不认识的（对方版本新增的；Rust 那边已经报成 unavailable，这里再保险一次）当作开不了 */
        fun fromWire(s: String?): PrivacyState = entries.firstOrNull { it.wire == s } ?: UNAVAILABLE
    }
}

/** 被控端的虚拟麦克风（`airhand_proto::session::MicState`）。不认识的状态不能开始录音。 */
enum class MicState(val wire: String) {
    UNSUPPORTED("unsupported"), NO_DEVICE("noDevice"), READY("ready"), BUSY("busy"), FAILED("failed"),
    STEAM_MISSING("steamMissing"), PREPARING("preparing"), SETUP_FAILED("setupFailed"), NO_DRIVER("noDriver");

    companion object {
        fun fromWire(s: String?): MicState = entries.firstOrNull { it.wire == s } ?: UNSUPPORTED
    }
}

/** 被控端能不能接本机的手柄（`airhand_proto::session::GamepadSupport`，见 [app.airhand.android.controller.Gamepads]） */
enum class GamepadSupport(val wire: String) {
    /** 对方的平台不支持（macOS） */
    UNSUPPORTED("unsupported"),

    /** 缺驱动：Windows 没装 usbip-win2，Linux 没有 vhci-hcd / uinput */
    NO_DRIVER("noDriver"),

    /** Linux 上对方的 Airhand 不能用 /dev/uinput */
    NO_PERMISSION("noPermission"),
    READY("ready"),

    /** 插不上虚拟手柄（detail 是原因），对方在用到时重试 */
    FAILED("failed");

    /** 手柄的输入发得过去（插不上的也发：对方在用到时重试） */
    val usable get() = this == READY || this == FAILED

    companion object {
        /** 不认识的（对方版本新增的；Rust 那边已经报成 unsupported）当作不支持 */
        fun fromWire(s: String?): GamepadSupport = entries.firstOrNull { it.wire == s } ?: UNSUPPORTED
    }
}

object Code {
    /** 码表：6 位字符，和 `airhand_proto::CODE_ALPHABET` 同一张表（数字 0-9 + 26 个字母，每个都独立） */
    const val ALPHABET = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ"

    /** 码表进位 */
    const val RADIX = 36

    /** 大小写不敏感：只转大写，不做任何替换（0 和 O、1 和 I 各是各的） */
    fun normalize(ch: Char): Char = ch.uppercaseChar()

    /** 用户输入的控制码 / 配对码 → 6 位码表字符（允许空格 / 短横线，大小写都行），不合法返回 null */
    fun parse(input: String): String? {
        val chars = input
            .filter { !it.isWhitespace() && it != '-' }
            .map { normalize(it) }
            .joinToString("")
        if (chars.length != 6 || !chars.all { it in ALPHABET }) return null
        return chars
    }

    /** 从任意文本里找出一个控制码（例如粘贴的是"控制码：ABC DEF"） */
    fun find(text: String?): String? {
        if (text == null || text.length > 200) return null
        val clean = text.uppercase()
        val m = Regex("([A-Z0-9]{3})[\\s-]?([A-Z0-9]{3})").findAll(clean)
        for (hit in m) {
            val code = (hit.groupValues[1] + hit.groupValues[2]).map { normalize(it) }.joinToString("")
            if (code.all { it in ALPHABET }) return code
        }
        return null
    }

    /** 码值 → 6 位码表字符（和 `airhand_proto::code_chars` 一样） */
    fun chars(value: Int): String {
        val out = CharArray(6) { '0' }
        var v = value.coerceAtLeast(0)
        for (i in 5 downTo 0) {
            out[i] = ALPHABET[v % RADIX]
            v /= RADIX
        }
        return String(out)
    }

    /** 用户输入的码表字符 → 服务器认的码值；不合法返回 null（6 位 36 进制最大 36^6-1，放得进 Int） */
    fun value(input: String): Int? {
        val chars = parse(input) ?: return null
        var v = 0L
        for (ch in chars) {
            v = v * RADIX + ALPHABET.indexOf(ch)
            if (v > Int.MAX_VALUE) return null
        }
        return v.toInt()
    }

    fun format(code: String): String = if (code.length == 6) code.substring(0, 3) + " " + code.substring(3) else code
}

fun JSONObject.optStringOrNull(key: String): String? = if (has(key) && !isNull(key)) optString(key) else null

fun hex(b: ByteArray): String = b.joinToString("") { "%02x".format(it) }
