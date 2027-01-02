package app.airhand.android.data

import android.content.Context
import android.os.Build
import android.provider.Settings as SystemSettings
import android.util.AtomicFile
import android.util.Log
import app.airhand.android.BuildConfig
import app.airhand.android.core.Codec
import app.airhand.android.core.Preset
import app.airhand.android.core.Quality
import app.airhand.android.core.RoutePolicy
import app.airhand.android.core.UpdateChannel
import app.airhand.android.core.UpdateProxy
import app.airhand.android.core.optStringOrNull
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import org.json.JSONArray
import org.json.JSONObject
import java.io.File

/**
 * 应用的全部数据：都是 JSON 文件，放在应用自己的数据目录（`filesDir`）里。
 * 没有别的地方存东西：卸载时系统把这个目录整个删掉；清单里也关掉了备份和设备迁移。
 */
internal object JsonFile {
    fun read(file: File): String? = try {
        if (file.exists()) String(AtomicFile(file).readFully(), Charsets.UTF_8) else null
    } catch (e: Exception) {
        Log.w("airhand", "can't read ${file.name}: $e")
        null
    }

    fun write(file: File, text: String) {
        val af = AtomicFile(file)
        val out = af.startWrite()
        try {
            out.write(text.toByteArray(Charsets.UTF_8))
            af.finishWrite(out)
        } catch (e: Exception) {
            af.failWrite(out)
            Log.w("airhand", "can't write ${file.name}: $e")
        }
    }
}

/** 与 res/xml/locales_config.xml 一致。空标签表示跟随系统，不是固定用系统当前的语言。 */
enum class AppLanguage(val tag: String) {
    SYSTEM(""), ENGLISH("en"), CHINESE("zh-CN");

    companion object {
        fun of(tag: String?) = when (tag?.substringBefore('-')) {
            "en" -> ENGLISH
            "zh" -> CHINESE
            else -> SYSTEM
        }
    }
}

/** 操作方式：自动（电脑用触控板，手机用触屏）/ 触控板 / 触屏 */
enum class TouchMode(val id: String) {
    AUTO("auto"), TRACKPAD("trackpad"), TOUCH("touch");

    companion object {
        fun of(id: String?) = entries.firstOrNull { it.id == id } ?: AUTO
    }
}

/** 电视上画面怎样放进屏幕：自动裁黑边 / 完整显示 / 铺满（保持比例，裁掉超出的部分）/ 拉伸 */
enum class ScaleMode(val id: String) {
    AUTO("auto"), FIT("fit"), FILL("fill"), STRETCH("stretch");

    companion object {
        fun of(id: String?) = entries.firstOrNull { it.id == id } ?: AUTO
    }
}

/** 外接鼠标滚轮怎么换算：自适应（慢滚一格只走一半、连着快滚加速到两倍，贴近 macOS 的手感）/ 固定（每格一样远） */
enum class WheelMode(val id: String) {
    ADAPTIVE("adaptive"), LINEAR("linear");

    companion object {
        fun of(id: String?) = entries.firstOrNull { it.id == id } ?: ADAPTIVE
    }
}

/** 控制端共享摄像头时输出画面的方向：自动跟随手机旋转，或锁定竖屏/横屏。 */
enum class CameraOrientation(val id: Int) {
    AUTO(0), PORTRAIT(1), LANDSCAPE(2);

    companion object {
        fun of(id: Int): CameraOrientation = entries.firstOrNull { it.id == id } ?: AUTO
    }
}

data class Settings(
    /** 主服务器 host:port，共享本机始终用它。 */
    val server: String = BuildConfig.DEFAULT_SERVER.trim(),
    val route: RoutePolicy = RoutePolicy.AUTO,
    /** 服务器证书指纹，空字符串表示第一次连上时记下服务器的证书（[trustedFp]），之后只认它 */
    val fingerprint: String = BuildConfig.DEFAULT_SERVER_FP,
    /** 中转服务器接入令牌，空字符串表示使用程序内置的默认令牌 */
    val token: String = "",
    /** 没有填指纹时，第一次连上服务器时记下的指纹（Rust 的 serverTrust 事件），和记下它时的服务器地址 */
    val trustedServer: String = "",
    val trustedFp: String = "",
    val relays: List<Relay> = emptyList(),
    /** 远程页选中的额外服务器；空表示主服务器。 */
    val selectedServer: String = "",
    /** 告诉对方的本机名称，空字符串表示用系统里的设备名称 */
    val deviceName: String = "",
    /** Android 12 及以下的界面语言；Android 13 起由系统保存。 */
    val language: AppLanguage = AppLanguage.SYSTEM,
    val fps: Int = Preset.DEFAULT.fps,
    val kbps: Int = Preset.DEFAULT.kbps,
    val maxShort: Int = Preset.DEFAULT.maxShort,
    val adaptive: Boolean = true,
    val touchMode: TouchMode = TouchMode.AUTO,
    /** 连接后播放对方的声音 */
    val audio: Boolean = true,
    /** 看视频时让画面与声音对齐，关闭时优先操作延迟。 */
    val avSync: Boolean = false,
    /** 视频编码格式：空字符串表示自动（双方都支持的压缩率最高的格式），否则是 `Codec.wire` */
    val codec: String = "",
    /** 电视上画面的缩放方式 */
    val tvScale: ScaleMode = ScaleMode.AUTO,
    /** 控制手机时显示返回 / 主页 / 最近任务按钮 */
    val navKeys: Boolean = true,
    /** 远程画面上方显示状态信息（走的路、编码格式、帧率、分辨率、码率、解码器、解码耗时、延迟、抖动、卡顿帧） */
    val showStats: Boolean = false,
    /** 手机上的远程画面跟着手机的方向（重力感应）横 / 竖；关掉时跟着对方的画面走。菜单里都可以手动换 */
    val autoRotate: Boolean = true,
    /** 双击侧边线直接呼出或收起虚拟键盘（单击仍打开菜单） */
    val doubleTapKeyboard: Boolean = false,
    /**
     * 对方把光标画进了画面里时（拖动、缩放窗口等）也画本机的光标：跟手，只是和画面里的那个一起有两个。
     * 关掉时只看画面里的（见 [app.airhand.android.ui.session.RemoteView]）
     */
    val localCursor: Boolean = true,
    /** 外接鼠标的滚轮反过来滚（屏幕上的双指滑动不变） */
    val reverseWheel: Boolean = false,
    /** 外接鼠标滚轮的速度：百分比，[WHEEL_SPEED_MIN]..[WHEEL_SPEED_MAX] */
    val wheelSpeed: Int = 100,
    /** 外接鼠标滚轮怎么换算 */
    val wheelMode: WheelMode = WheelMode.ADAPTIVE,
    /** 外接鼠标平滑滚动：每一格拆成几小步、约 16 ms 一步发出去（加起来不变），控制 Mac 时更像触控板 */
    val smoothWheel: Boolean = false,
    /**
     * 屏幕上双指滑动的速度：百分比，100 是每 dp 1.5（见 Gestures.WHEEL_PER_DP），[TOUCH_SCROLL_MIN] 起，
     * 最多到按 dp 换算之前的速度（每像素 3），能设到多少要看屏幕密度（Gestures.maxScrollPercent）
     */
    val touchScrollSpeed: Int = 100,
    /** 屏幕上双指滑动松手后接着滚一会儿（惯性） */
    val touchScrollFling: Boolean = false,
    /** 已经看过的手势说明（trackpad / touch / tv） */
    val tipsSeen: Set<String> = emptySet(),
    /**
     * 本机的端到端加密身份：64 位十六进制的私钥（X25519，见 Rust 的 `airhand_link::secure::Identity`）。
     * 做被控端和做控制端用同一个；配对过的电脑靠它认出本机。空字符串表示还没有（见 [SettingsStore.identity]）
     */
    val identity: String = "",
    /** 更新通道：正式版（默认）/ 预发布版（见 core/Update.kt） */
    val updateChannel: UpdateChannel = UpdateChannel.STABLE,
    /** 检查和下载更新用的 HTTPS 前缀；空串表示直连。 */
    val updateProxy: String = "",
    /** 打开 Airhand 时自动检查更新（最多 6 小时一次） */
    val checkUpdates: Boolean = true,
    /** 远程终端的字号（终端页面的 CSS 像素，[TERMINAL_FONT_MIN]..[TERMINAL_FONT_MAX]）：双指缩放、菜单里改，所有终端共用 */
    val terminalFont: Int = TERMINAL_FONT_DEFAULT,
    val terminalAutoKeyboard: Boolean = false,
    val terminalHaptics: Boolean = true,
    /** 仅用于首页输入、粘贴控制码的连接偏好。保留旧版的三个 JSON 字段。 */
    val preferTerminal: Boolean = false,
    val preferViewOnly: Boolean = false,
    val preferExtension: Boolean = false,
    /** 共享本机时只允许观看，与作为控制端时的连接偏好无关。 */
    val hostViewOnly: Boolean = false,
    /** 在系统最近任务列表里隐藏 Airhand */
    val hideFromRecents: Boolean = false,
    /** 开机后自动打开 Airhand 并发起共享屏幕（系统仍会弹出一次录屏确认） */
    val autoShareOnBoot: Boolean = false,
    /** 共享本机摄像头时的画面方向：自动/锁定竖屏/锁定横屏 */
    val cameraOrientation: CameraOrientation = CameraOrientation.AUTO,
    /** 共享摄像头时左右镜像画面（手动开关，前置预览想和本地一致时打开） */
    val cameraMirror: Boolean = false,
    /** 共享摄像头输出的画面分辨率（横屏基准宽×高；竖屏时宽高互换）。默认 1280×720。 */
    val cameraWidth: Int = 1280,
    val cameraHeight: Int = 720,
) {
    fun quality(effective: Codec = Codec.fromWire(codec) ?: Codec.H264) =
        Quality(fps, kbps, maxShort, adaptive, effective)

    /** 只存用户设置，不把协商结果、自动回退或屏幕缩放写成偏好。 */
    fun withQuality(q: Quality) = copy(fps = q.fps, kbps = q.kbps, maxShort = q.maxShort, adaptive = q.adaptive)

    /** 为现在的服务器记下的指纹（换了服务器就不算） */
    val learnedFp: String? get() = trustedFp.takeIf { it.isNotBlank() && trustedServer.trim() == server.trim() }

    fun toJson(): JSONObject = JSONObject()
        .put("server", server)
        .put("route", route.wire)
        .put("fingerprint", fingerprint)
        .put("token", token)
        .put("trustedServer", trustedServer)
        .put("trustedFp", trustedFp)
        .put("relays", JSONArray(relays.map { it.toJson() }))
        .put("selectedServer", selectedServer)
        .put("deviceName", deviceName)
        .put("language", language.tag.ifEmpty { null })
        .put("preset", (Preset.match(quality()) ?: Preset.DEFAULT).id)
        .put("fps", fps)
        .put("bitrateKbps", kbps)
        .put("maxShort", maxShort)
        .put("adaptive", adaptive)
        .put("touchMode", touchMode.id)
        .put("audio", audio)
        .put("avSync", avSync)
        .put("codec", codec)
        .put("tvScale", tvScale.id)
        .put("navKeys", navKeys)
        .put("showStats", showStats)
        .put("autoRotate", autoRotate)
        .put("doubleTapKeyboard", doubleTapKeyboard)
        .put("localCursor", localCursor)
        .put("reverseWheel", reverseWheel)
        .put("wheelSpeed", wheelSpeed)
        .put("wheelMode", wheelMode.id)
        .put("smoothWheel", smoothWheel)
        .put("touchScrollSpeed", touchScrollSpeed)
        .put("touchScrollFling", touchScrollFling)
        .put("tipsSeen", JSONArray(tipsSeen.toList()))
        .put("identity", identity)
        .put("updateChannel", updateChannel.id)
        .put("updateProxy", updateProxy)
        .put("checkUpdates", checkUpdates)
        .put("terminalFont", terminalFont)
        .put("terminalAutoKeyboard", terminalAutoKeyboard)
        .put("terminalHaptics", terminalHaptics)
        .put("preferTerminal", preferTerminal)
        .put("preferViewOnly", preferViewOnly)
        .put("hostViewOnly", hostViewOnly)
        .put("preferExtension", preferExtension)
        .put("hideFromRecents", hideFromRecents)
        .put("autoShareOnBoot", autoShareOnBoot)
        .put("cameraOrientation", cameraOrientation.id)
        .put("cameraMirror", cameraMirror)
        .put("cameraWidth", cameraWidth)
        .put("cameraHeight", cameraHeight)

    companion object {
        const val WHEEL_SPEED_MIN = 5
        const val WHEEL_SPEED_MAX = 200
        const val WHEEL_SPEED_STEP = 5
        const val TOUCH_SCROLL_MIN = 5
        const val TOUCH_SCROLL_STEP = 5

        /** 存着的双指滑动速度认到多少（屏幕密度 5 的上限）；这台能设到多少见 Gestures.maxScrollPercent */
        const val TOUCH_SCROLL_MAX = 1000

        /** 远程终端的字号（dp） */
        const val TERMINAL_FONT_MIN = 8
        const val TERMINAL_FONT_MAX = 28
        const val TERMINAL_FONT_DEFAULT = 13
        const val CAMERA_DIM_MIN = 160
        const val CAMERA_DIM_MAX = 3840
        /** 允许的摄像头分辨率（横屏基准，竖屏自动互换宽高） */
        val CAMERA_PRESETS = listOf(854 to 480, 1280 to 720, 1920 to 1080, 2560 to 1440, 3840 to 2160)
        fun normalizeCameraDim(v: Int): Int {
            val c = v.coerceIn(CAMERA_DIM_MIN, CAMERA_DIM_MAX)
            return (c + 1) and 1.inv()
        }

        fun parse(o: JSONObject): Settings {
            val d = Settings()
            val preset = Preset.of(o.optString("preset"))
            val tips = o.optJSONArray("tipsSeen")
            val primary = o.optString("server", d.server).ifBlank { d.server }.trim()
            val relays = Relay.parseList(o.optJSONArray("relays"), primary)
            return Settings(
                server = primary,
                relays = relays,
                selectedServer = relays.firstOrNull { it.server == o.optString("selectedServer") }?.server.orEmpty(),
                route = RoutePolicy.of(o.optStringOrNull("route")),
                fingerprint = o.optString("fingerprint", d.fingerprint),
                token = o.optString("token", "").let { if (it.trim() == "cdhdesk-relay-token") "" else it },
                trustedServer = o.optString("trustedServer", ""),
                trustedFp = o.optString("trustedFp", ""),
                deviceName = o.optString("deviceName", ""),
                language = AppLanguage.of(o.optStringOrNull("language")),
                fps = o.optInt("fps", preset.fps).takeIf { it in Quality.FPS } ?: preset.fps,
                kbps = o.optInt("bitrateKbps", preset.kbps).takeIf { it in Quality.KBPS } ?: preset.kbps,
                maxShort = o.optInt("maxShort", preset.maxShort).takeIf(Quality::validShort) ?: preset.maxShort,
                adaptive = o.optBoolean("adaptive", d.adaptive),
                touchMode = TouchMode.of(o.optStringOrNull("touchMode")),
                audio = o.optBoolean("audio", d.audio),
                avSync = o.optBoolean("avSync", d.avSync),
                codec = o.optString("codec", d.codec).takeIf { Codec.fromWire(it) in Codec.ANDROID } ?: d.codec,
                tvScale = ScaleMode.of(o.optStringOrNull("tvScale")),
                navKeys = o.optBoolean("navKeys", d.navKeys),
                showStats = o.optBoolean("showStats", d.showStats),
                autoRotate = o.optBoolean("autoRotate", d.autoRotate),
                doubleTapKeyboard = o.optBoolean("doubleTapKeyboard", d.doubleTapKeyboard),
                localCursor = o.optBoolean("localCursor", d.localCursor),
                reverseWheel = o.optBoolean("reverseWheel", d.reverseWheel),
                wheelSpeed = o.optInt("wheelSpeed", d.wheelSpeed).takeIf { it in WHEEL_SPEED_MIN..WHEEL_SPEED_MAX } ?: d.wheelSpeed,
                wheelMode = WheelMode.of(o.optStringOrNull("wheelMode")),
                smoothWheel = o.optBoolean("smoothWheel", d.smoothWheel),
                touchScrollSpeed = o.optInt("touchScrollSpeed", d.touchScrollSpeed).takeIf { it in TOUCH_SCROLL_MIN..TOUCH_SCROLL_MAX } ?: d.touchScrollSpeed,
                touchScrollFling = o.optBoolean("touchScrollFling", d.touchScrollFling),
                tipsSeen = if (tips == null) emptySet() else (0 until tips.length()).map { tips.getString(it) }.toSet(),
                identity = o.optString("identity", ""),
                updateChannel = UpdateChannel.of(o.optStringOrNull("updateChannel")),
                updateProxy = UpdateProxy.normalize(o.optString("updateProxy", "")).orEmpty(),
                checkUpdates = o.optBoolean("checkUpdates", d.checkUpdates),
                terminalFont = o.optInt("terminalFont", d.terminalFont)
                    .takeIf { it in TERMINAL_FONT_MIN..TERMINAL_FONT_MAX } ?: d.terminalFont,
                terminalAutoKeyboard = o.optBoolean("terminalAutoKeyboard", d.terminalAutoKeyboard),
                terminalHaptics = o.optBoolean("terminalHaptics", d.terminalHaptics),
                preferTerminal = o.optBoolean("preferTerminal", d.preferTerminal),
                preferViewOnly = o.optBoolean("preferViewOnly", d.preferViewOnly),
                hostViewOnly = o.optBoolean("hostViewOnly", d.hostViewOnly),
                hideFromRecents = o.optBoolean("hideFromRecents", d.hideFromRecents),
                autoShareOnBoot = o.optBoolean("autoShareOnBoot", d.autoShareOnBoot),
                cameraOrientation = CameraOrientation.of(o.optInt("cameraOrientation", d.cameraOrientation.id)),
                cameraMirror = o.optBoolean("cameraMirror", d.cameraMirror),
                cameraWidth = normalizeCameraDim(o.optInt("cameraWidth", d.cameraWidth)),
                cameraHeight = normalizeCameraDim(o.optInt("cameraHeight", d.cameraHeight)),
                preferExtension = o.optBoolean("preferExtension", d.preferExtension),
            )
        }
    }
}

class SettingsStore(context: Context) {
    private val file = File(context.filesDir, "settings.json")
    private val _flow = MutableStateFlow(load())
    val flow: StateFlow<Settings> = _flow.asStateFlow()
    val value: Settings get() = _flow.value

    private val systemName: String = defaultDeviceName(context)

    private fun load(): Settings =
        JsonFile.read(file)?.let { runCatching { Settings.parse(JSONObject(it)) }.getOrNull() } ?: Settings()

    @Synchronized
    fun update(f: (Settings) -> Settings) {
        val next = f(_flow.value)
        if (next == _flow.value) return
        _flow.value = next
        JsonFile.write(file, next.toJson().toString())
    }

    /** 第一次连上服务器时记下的证书指纹（Rust 的 serverTrust 事件）。 */
    fun learnTrust(server: String, fp: String) {
        update { it.withTrust(server, fp) }
    }

    /** 告诉对方的本机名称 */
    fun deviceName(): String = value.deviceName.trim().ifEmpty { systemName }

    /** 本机的端到端加密身份（传给 Rust 的 `identity`）。还没有就生成一个并保存：X25519 的私钥就是 32 个随机字节 */
    @Synchronized
    fun identity(): String {
        value.identity.takeIf { it.length == 64 }?.let { return it }
        val bytes = ByteArray(32).also { java.security.SecureRandom().nextBytes(it) }
        val hex = bytes.joinToString("") { "%02x".format(it) }
        update { it.copy(identity = hex) }
        return hex
    }

    /** Rust 生成了身份（没有传给它时的 identity 事件）：还没有的话记下来 */
    @Synchronized
    fun learnIdentity(key: String) {
        if (value.identity.length != 64 && key.length == 64) update { it.copy(identity = key) }
    }

    companion object {
        fun defaultDeviceName(context: Context): String {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.N_MR1) {
                runCatching {
                    SystemSettings.Global.getString(context.contentResolver, SystemSettings.Global.DEVICE_NAME)
                }.getOrNull()?.takeIf { it.isNotBlank() }?.let { return it }
            }
            val model = Build.MODEL ?: ""
            val maker = Build.MANUFACTURER ?: ""
            return if (model.startsWith(maker, ignoreCase = true)) model
            else "${maker.replaceFirstChar { it.uppercase() }} $model".trim()
        }
    }
}

/** 同一个控制码在不同中转服务器上是不同设备。只在本机存储用，协议里仍然传六位码。 */
fun deviceKey(server: String, code: String) = "${server.trim().lowercase()}/$code"

/** 连接过的设备 */
data class SavedDevice(
    /** 6 位控制码 */
    val code: String,
    /** 用户起的名字，null 表示用对方的设备名 */
    val alias: String? = null,
    val hostName: String = "",
    val hostOs: String = "",
    /** 重连凭证（32 位十六进制）：对方不在线时可以等它上线，不算猜码 */
    val resume: String? = null,
    val lastUsed: Long = 0,
    /** 对方的端到端加密公钥（64 位十六进制，第一次连上时记下）：之后只认它 */
    val hostKey: String? = null,
    /** 控制这台 Mac 时互换外接键盘的 Ctrl 和 ⌘（会话菜单的快捷键页里开关，和桌面控制台一样按设备记住） */
    val swapCtrlCommand: Boolean = false,
    /** 只在新建远程控制会话时请求防窥。 */
    val autoPrivacy: Boolean = false,
    /** 新建远程控制会话时请求静音对方的默认输出。 */
    val autoHostMute: Boolean = false,
    /** 新建远程控制会话时自动把本机摄像头作为对方的摄像头。 */
    val autoCamera: Boolean = false,
    val server: String = "",
) {
    val id get() = deviceKey(server, code)

    fun title(): String = alias?.takeIf { it.isNotBlank() } ?: hostName.takeIf { it.isNotBlank() } ?: ""

    fun toJson(): JSONObject = JSONObject()
        .put("server", server)
        .put("code", code)
        .put("alias", alias ?: JSONObject.NULL)
        .put("hostName", hostName)
        .put("hostOs", hostOs)
        .put("resume", resume ?: JSONObject.NULL)
        .put("lastUsed", lastUsed)
        .put("hostKey", hostKey ?: JSONObject.NULL)
        .put("swapCtrlCommand", swapCtrlCommand)
        .put("autoPrivacy", autoPrivacy)
        .put("autoHostMute", autoHostMute)
        .put("autoCamera", autoCamera)

    companion object {
        fun parse(o: JSONObject) = SavedDevice(
            code = o.getString("code"),
            server = o.optString("server").trim(),
            alias = o.optStringOrNull("alias"),
            hostName = o.optString("hostName"),
            hostOs = o.optString("hostOs"),
            resume = o.optStringOrNull("resume"),
            lastUsed = o.optLong("lastUsed"),
            hostKey = o.optStringOrNull("hostKey"),
            swapCtrlCommand = o.optBoolean("swapCtrlCommand"),
            autoPrivacy = o.opt("autoPrivacy") == true,
            autoHostMute = o.opt("autoHostMute") == true,
            autoCamera = o.opt("autoCamera") == true,
        )
    }
}

class DeviceStore internal constructor(primary: String, text: String?, private val write: (String) -> Unit) {
    constructor(context: Context, primary: String) : this(primary, File(context.filesDir, "devices.json"))
    private constructor(primary: String, file: File) : this(primary, JsonFile.read(file), { JsonFile.write(file, it) })

    private val _flow = MutableStateFlow(load(text))
    val flow: StateFlow<List<SavedDevice>> = _flow.asStateFlow()

    init {
        // 更换主服务器前就固定旧设备的归属，不能把重连凭证发送给新服务器。
        if (_flow.value.any { it.server.isEmpty() }) {
            set(_flow.value.map { if (it.server.isEmpty()) it.copy(server = primary) else it })
        }
    }

    private fun load(text: String?): List<SavedDevice> {
        if (text == null) return emptyList()
        return runCatching {
            val a = JSONArray(text)
            (0 until a.length()).mapNotNull { runCatching { SavedDevice.parse(a.getJSONObject(it)) }.getOrNull() }
        }.getOrDefault(emptyList()).sortedByDescending { it.lastUsed }
    }

    @Synchronized
    private fun set(list: List<SavedDevice>) {
        val counts = mutableMapOf<String, Int>()
        val sorted = list.sortedByDescending { it.lastUsed }.distinctBy { it.id }.filter {
            val server = it.server.lowercase()
            val count = counts.getOrDefault(server, 0) + 1
            counts[server] = count
            count <= MAX
        }
        _flow.value = sorted
        write(JSONArray(sorted.map { it.toJson() }).toString())
    }

    fun get(id: String): SavedDevice? = _flow.value.firstOrNull { it.id == id }

    /** 连上了：记下（或者更新）这台设备。`hostKey` 是这次确认过的对方公钥（第一次连上、或者用户信任了新的身份） */
    @Synchronized
    fun connected(server: String, code: String, hostName: String, hostOs: String, resume: String, hostKey: String?) {
        val old = get(deviceKey(server, code))
        val d = (old ?: SavedDevice(code, server = server)).copy(
            hostName = hostName.ifBlank { old?.hostName ?: "" },
            hostOs = hostOs.ifBlank { old?.hostOs ?: "" },
            resume = resume,
            lastUsed = System.currentTimeMillis(),
            hostKey = hostKey?.takeIf { it.isNotBlank() } ?: old?.hostKey,
        )
        restore(d)
    }

    @Synchronized
    fun rename(id: String, alias: String?) {
        set(_flow.value.map { if (it.id == id) it.copy(alias = alias?.trim()?.ifEmpty { null }) else it })
    }

    @Synchronized
    fun setSwapCtrlCommand(id: String, on: Boolean) {
        set(_flow.value.map { if (it.id == id) it.copy(swapCtrlCommand = on) else it })
    }

    @Synchronized
    fun setAutoPrivacy(id: String, on: Boolean) {
        set(_flow.value.map { if (it.id == id) it.copy(autoPrivacy = on) else it })
    }

    @Synchronized
    fun setAutoHostMute(id: String, on: Boolean) {
        set(_flow.value.map { if (it.id == id) it.copy(autoHostMute = on) else it })
    }

    @Synchronized
    fun setAutoCamera(id: String, on: Boolean) {
        set(_flow.value.map { if (it.id == id) it.copy(autoCamera = on) else it })
    }

    @Synchronized
    fun delete(id: String) = set(_flow.value.filter { it.id != id })

    /** 撤销删除 */
    @Synchronized
    fun restore(d: SavedDevice) = set(_flow.value.filter { it.id != d.id } + d)

    @Synchronized
    fun clear() = set(emptyList())

    companion object {
        const val MAX = 50
    }
}

/** 本机作为被控端时服务器分配的控制码和取回它用的密钥 */
data class HostCode(val code: Int, val secret: String)

class HostCodeStore(context: Context) {
    private val file = File(context.filesDir, "host.json")
    private val custom = File(context.filesDir, "custom_code.json")

    @Synchronized
    fun load(): HostCode? = JsonFile.read(file)?.let {
        runCatching {
            val o = JSONObject(it)
            HostCode(o.getInt("code"), o.getString("secret"))
        }.getOrNull()
    }

    @Synchronized
    fun save(c: HostCode?) {
        if (c == null) {
            AtomicFile(file).delete()
        } else {
            JsonFile.write(file, JSONObject().put("code", c.code).put("secret", c.secret).toString())
        }
    }

    /** 本机用户自定义的控制码（`null`：让中继服务器随机分配） */
    @Synchronized
    fun loadCustom(): Int? = runCatching {
        JsonFile.read(custom)?.let { JSONObject(it).optInt("code", 0) }?.takeIf { it in 100000..999999 }
    }.getOrNull()

    @Synchronized
    fun saveCustom(code: Int?) {
        if (code == null) AtomicFile(custom).delete()
        else JsonFile.write(custom, JSONObject().put("code", code).toString())
    }
}

/** 配对过的一个控制端（`key`：它在端到端握手里的公钥；`since`：配对的时间，Unix 毫秒） */
data class PairedDevice(val key: String, val name: String, val since: Long)

/**
 * 本机作为被控端的配对状态：配对码、有人多次输错之后暂停了没有、配对过的控制端。
 * JSON 的格式和 Rust 的 `airhand_link::host::PairingState` 一样：规则都在 Rust 那边，这里只保存和显示
 */
data class Pairing(val code: String, val locked: Boolean, val paired: List<PairedDevice>) {
    fun toJson(): JSONObject = JSONObject()
        .put("code", code)
        .put("locked", locked)
        .put("paired", JSONArray(paired.map { JSONObject().put("key", it.key).put("name", it.name).put("since", it.since) }))

    companion object {
        fun parse(o: JSONObject): Pairing {
            val list = o.optJSONArray("paired") ?: JSONArray()
            return Pairing(
                code = o.optString("code"),
                locked = o.optBoolean("locked"),
                paired = (0 until list.length()).mapNotNull { i ->
                    list.optJSONObject(i)?.let { PairedDevice(it.optString("key"), it.optString("name"), it.optLong("since")) }
                },
            )
        }
    }
}

/**
 * 配对状态（`pairing.json`）。共享的时候由 Rust 维护：每次变化发 `pairing` 事件，这里保存下来，下次开始共享时传回去。
 * 没在共享时才直接改它（忘掉配对过的、更换控制码时一起重来）
 */
class PairingStore(context: Context) {
    private val file = File(context.filesDir, "pairing.json")
    private val _flow = MutableStateFlow(load())
    val flow: StateFlow<Pairing?> = _flow.asStateFlow()
    val value: Pairing? get() = _flow.value

    private fun load(): Pairing? = JsonFile.read(file)?.let { runCatching { Pairing.parse(JSONObject(it)) }.getOrNull() }

    /** `null`：全部重来（下次开始共享时生成新的配对码，配对过的都忘掉） */
    @Synchronized
    fun save(p: Pairing?) {
        if (p == null) AtomicFile(file).delete() else JsonFile.write(file, p.toJson().toString())
        _flow.value = p
    }

    /** 忘掉配对过的控制端（配对码不变） */
    @Synchronized
    fun forget() {
        value?.let { save(it.copy(paired = emptyList())) }
    }
}
