package app.airhand.android.controller

import app.airhand.android.core.Code
import app.airhand.android.data.SavedDevice
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import org.json.JSONArray
import org.json.JSONObject

/** 每条服务器连接独立管理订阅。在 ControllerClient 的锁内更新，没出现在快照里表示未知。 */
internal class DevicePresence(private val address: String) {
    private var generation = 0L
    private var watched = emptyMap<String, String>()
    private val _online = MutableStateFlow<Map<String, Boolean>>(emptyMap())
    val online = _online.asStateFlow()

    fun replace(devices: List<SavedDevice>): JSONObject? {
        val next = buildMap {
            for (d in devices) {
                if (address.isEmpty() || !d.server.equals(address, ignoreCase = true)) continue
                if (Code.parse(d.code) != d.code || d.code in this) continue
                if (Code.value(d.code) == null) continue
                val resume = d.resume ?: continue
                if (!TOKEN.matches(resume)) continue
                put(d.code, resume)
                if (size == 128) break
            }
        }
        if (next == watched) return null
        watched = next
        generation = (generation + 1) and 0xffff_ffffL
        _online.value = emptyMap()
        return JSONObject()
            .put("cmd", "watchDevices")
            .put("generation", generation)
            .put("devices", JSONArray(next.map { (code, resume) ->
                JSONObject().put("code", Code.value(code)).put("resume", Resume.toJson(resume))
            }))
    }

    fun snapshot(event: JSONObject) {
        if (watched.isEmpty() || event.optLong("generation", -1) != generation) return
        val online = event.optJSONArray("online") ?: return
        val offline = event.optJSONArray("offline") ?: return
        _online.value = buildMap {
            fun add(codes: JSONArray, value: Boolean) {
                for (i in 0 until codes.length()) {
                    val raw = codes.opt(i)
                    val code = when (raw) {
                        is Number -> Code.chars(raw.toInt())
                        is String -> raw.toIntOrNull()?.let(Code::chars) ?: Code.parse(raw)
                        else -> null
                    } ?: continue
                    if (code in watched) put(code, value)
                }
            }
            add(offline, false)
            add(online, true)
        }
    }

    private companion object {
        val TOKEN = Regex("[0-9a-fA-F]{32}")
    }
}
