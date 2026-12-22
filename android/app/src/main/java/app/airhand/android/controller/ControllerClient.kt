package app.airhand.android.controller

import app.airhand.android.core.Code
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.util.Log
import app.airhand.android.core.Native
import app.airhand.android.core.Problem
import app.airhand.android.core.ServerState
import app.airhand.android.data.DeviceStore
import app.airhand.android.data.SavedDevice
import app.airhand.android.data.SettingsStore
import app.airhand.android.data.relay
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject
import kotlin.concurrent.thread

/**
 * 控制端与中转服务器的连接（Rust 的 `ControllerService`）：应用在前台、或者有会话时保持连接，
 * 掉线后 Rust 那边自动重连。应用退到后台、也没有会话一段时间后断开，省电。
 */
class ControllerClient(private val settings: SettingsStore, val address: String, private val devices: DeviceStore) {
    private val lock = Any()

    @Volatile
    private var handle = 0L
    private var foreground = false
    private var keepAlive = false
    private var disposed = false
    private var users = 0
    private val main = Handler(Looper.getMainLooper())
    private val stopLater = Runnable {
        synchronized(lock) {
            if (!foreground && !keepAlive && users == 0) stopLocked()
        }
    }

    private val _server = MutableStateFlow<ServerState>(ServerState.Connecting)
    val server: StateFlow<ServerState> = _server.asStateFlow()

    private val presence = DevicePresence(address)
    val devicePresence = presence.online
    private var presenceJob: Job? = null

    /** watchDevices 只更新 Rust 本地订阅，不等待网络。在锁内提交，避免新旧列表乱序。 */
    private fun refreshPresenceLocked() {
        val active = handle != 0L && (foreground || keepAlive) && _server.value == ServerState.Connected
        val command = presence.replace(if (active) devices.flow.value else emptyList()) ?: return
        if (handle != 0L) Native.ctlCall(handle, command.toString())
    }

    private val _hostOnline = MutableSharedFlow<String>(extraBufferCapacity = 16)

    /** 在等的被控端（6 位控制码）重新上线了 */
    val hostOnline: SharedFlow<String> = _hostOnline.asSharedFlow()

    private val _pendingActions = MutableStateFlow<Set<String>>(emptySet())
    val pendingActions = _pendingActions.asStateFlow()

    /** 与桌面和终端会话互不影响。即使页面重建，同一设备也只能有一个操作在途。 */
    suspend fun deviceAction(device: SavedDevice, action: DeviceAction): Problem? {
        if (!device.server.equals(address, ignoreCase = true)) return Problem("notConnected")
        if (device.hostKey.isNullOrBlank()) return Problem("pairingRequired")
        val h = synchronized(lock) {
            if (handle == 0L || server.value != ServerState.Connected) return Problem("notConnected")
            if (device.code in _pendingActions.value) return Problem("hostBusy")
            _pendingActions.value += device.code
            acquire()
            handle
        }
        return try {
            withContext(Dispatchers.IO) {
                val cmd = Commands.deviceAction(device, action)
                val reply = runCatching { JSONObject(Native.ctlCall(h, cmd.toString())) }.getOrNull()
                DeviceAction.problem(reply)
            }
        } finally {
            synchronized(lock) {
                _pendingActions.value -= device.code
                release()
            }
        }
    }

    /** 应用进入 / 离开前台 */
    fun setForeground(fg: Boolean) = synchronized(lock) {
        foreground = fg
        if (fg) {
            main.removeCallbacks(stopLater)
            startLocked()
        } else if (users == 0 && !keepAlive) {
            main.removeCallbacks(stopLater)
            main.postDelayed(stopLater, IDLE_STOP_MS)
        }
        refreshPresenceLocked()
    }

    /** 常驻前台服务开关：开着时即使应用在后台 / 锁屏也保持连接，不执行空闲断开 */
    fun setKeepAlive(on: Boolean) = synchronized(lock) {
        if (disposed) return
        keepAlive = on
        if (on) {
            main.removeCallbacks(stopLater)
            startLocked()
        } else if (!foreground && users == 0) {
            main.removeCallbacks(stopLater)
            main.postDelayed(stopLater, IDLE_STOP_MS)
        }
        refreshPresenceLocked()
    }

    /** 会话开始用这条连接（会话结束时 [release]） */
    fun acquire() = synchronized(lock) {
        users++
        main.removeCallbacks(stopLater)
        startLocked()
    }

    fun release() = synchronized(lock) {
        users = (users - 1).coerceAtLeast(0)
        if (users == 0 && !foreground && !keepAlive) {
            main.removeCallbacks(stopLater)
            main.postDelayed(stopLater, IDLE_STOP_MS)
        }
    }

    /** 地址被删除或信任设置改变。旧会话即使稍后才 acquire，也不能用新设置重启。 */
    fun dispose() = synchronized(lock) {
        disposed = true
        main.removeCallbacks(stopLater)
        stopLocked()
    }

    private fun startLocked() {
        if (disposed || handle != 0L) return
        val s = settings.value.relay(address) ?: return
        val cfg = JSONObject()
            .put("server", s.server)
            .put("fingerprint", s.fingerprint)
            .put("token", settings.value.token)
            .put("trust", s.trustJson())
            .put("name", settings.deviceName())
            .put("os", osName())
            // 本机的端到端加密身份：配对过的电脑靠它认出本机
            .put("identity", settings.identity())
        val h = try {
            Native.ctlStart(cfg.toString())
        } catch (e: IllegalArgumentException) {
            Log.w(TAG, "can't start the controller: ${e.message}")
            _server.value = ServerState.Disconnected(Problem("failed", e.message))
            return
        }
        handle = h
        _server.value = ServerState.Connecting
        presenceJob = CoroutineScope(Dispatchers.Default).launch {
            devices.flow.collect {
                synchronized(lock) { if (handle == h) refreshPresenceLocked() }
            }
        }
        thread(name = "airhand-ctl-events", isDaemon = true) { pump(h) }
    }

    private fun stopLocked() {
        val h = handle
        if (h == 0L) return
        handle = 0L
        presenceJob?.cancel()
        presenceJob = null
        refreshPresenceLocked()
        Native.ctlStop(h)
        _server.value = ServerState.Connecting
    }

    private fun pump(h: Long) {
        while (handle == h) {
            val text = Native.ctlPollEvent(h, 500) ?: continue
            val e = runCatching { JSONObject(text) }.getOrNull() ?: continue
            when (e.optString("type")) {
                "server" -> synchronized(lock) {
                    if (handle == h) {
                        _server.value = ServerState.parse(e.getJSONObject("state"))
                        refreshPresenceLocked()
                    }
                }
                "devicePresence" -> synchronized(lock) {
                    if (handle == h) presence.snapshot(e)
                }
                "hostOnline" -> eventCode(e)?.let { _hostOnline.tryEmit(it) }
                // 第一次连上服务器：记下它的证书指纹（不重新连接）
                "serverTrust" -> synchronized(lock) {
                    if (handle == h && e.optString("server") == address) settings.learnTrust(address, e.optString("fp"))
                }
                "identity" -> settings.learnIdentity(e.optString("key"))
            }
        }
    }

    /** 事件里的控制码：兼容数字码值和 6 位码表字符串，不能直接 optInt（字母码会抛 NumberFormatException） */
    private fun eventCode(e: JSONObject): String? {
        val raw = e.opt("code") ?: return null
        return when (raw) {
            is Number -> Code.chars(raw.toInt())
            is String -> raw.toIntOrNull()?.let(Code::chars) ?: Code.parse(raw)
            else -> null
        }
    }

    /** 当前的句柄，没有连接（例如设置不对）时为 0。会话的命令见 [Commands] */
    fun handle(): Long = handle

    companion object {
        private const val TAG = "airhand"
        private const val IDLE_STOP_MS = 60_000L

        fun osName(): String = "Android ${Build.VERSION.RELEASE}"
    }
}
