package app.airhand.android.data

import org.json.JSONArray
import org.json.JSONObject

/** 地址决定连接、证书和设备的归属，备注名只用于显示。 */
data class Relay(
    val server: String,
    val fingerprint: String = "",
    val name: String = "",
    val remembered: String? = null,
) {
    val label get() = name.ifBlank { server }

    fun trustJson(): Any = if (fingerprint.isBlank() && remembered != null) {
        JSONObject().put("server", server).put("fp", remembered)
    } else JSONObject.NULL

    fun toJson(): JSONObject = JSONObject().put("server", server).put("name", name)
        .put("fingerprint", fingerprint).put("remembered", remembered)

    /** 改备注或首次记住证书不需要重连。 */
    fun needsRestart(next: Relay?) = next == null || server != next.server || fingerprint != next.fingerprint ||
        (remembered != null && remembered != next.remembered)

    companion object {
        const val MAX_EXTRA = 16
        const val MAX_NAME = 60

        fun validAddress(value: String): Boolean {
            val s = value.trim()
            val host = s.substringBeforeLast(':', "")
            val port = s.substringAfterLast(':')
            if (s.toByteArray().size > 512 || host.isEmpty() || host.any { it.isWhitespace() || it.isISOControl() }) return false
            if (port.any { it !in '0'..'9' } || (port.toIntOrNull() ?: 0) !in 1..65535) return false
            return host.startsWith("[") == host.endsWith("]") && (host.startsWith("[") || ':' !in host)
        }

        fun normalizeFp(value: String): String? {
            val hex = value.filterNot { it == ':' || it.isWhitespace() }.lowercase()
            return hex.takeIf { it.isEmpty() || it.length == 64 && it.all { c -> c in '0'..'9' || c in 'a'..'f' } }
        }

        fun parseList(array: JSONArray?, primary: String): List<Relay> = buildList {
            if (array == null) return@buildList
            for (i in 0 until minOf(array.length(), MAX_EXTRA)) {
                val o = array.optJSONObject(i) ?: continue
                val server = o.optString("server").trim()
                if (!validAddress(server) || server.equals(primary, true) || any { it.server.equals(server, true) }) continue
                val fp = normalizeFp(o.opt("fingerprint") as? String ?: continue) ?: continue
                // 损坏的信任记录不能当成“尚未连接过”。
                val learned = if (!o.has("remembered")) null else normalizeFp(o.optString("remembered"))?.ifEmpty { null } ?: continue
                add(Relay(server, fp, o.optString("name").trim().take(MAX_NAME), learned))
            }
        }
    }
}

val Settings.primaryRelay get() = Relay(server, fingerprint, remembered = learnedFp)
val Settings.servers get() = listOf(primaryRelay) + relays
val Settings.selectedRelay get() = relays.firstOrNull { it.server == selectedServer } ?: primaryRelay
fun Settings.relay(address: String) = if (address == server) primaryRelay else relays.firstOrNull { it.server == address }

fun Settings.selectRelay(address: String) = when {
    address == server -> copy(selectedServer = "")
    relays.any { it.server == address } -> copy(selectedServer = address)
    else -> this
}

/** 在最新的设置上合并修改，不能用打开对话框时的快照覆盖后来记住的证书。 */
fun Settings.withRelay(original: String?, address: String, fp: String, name: String = "", forget: Boolean = false): Settings {
    val old = original?.let { relay(it) ?: return this }
    val addr = old?.server?.takeIf { it.equals(address.trim(), true) } ?: address.trim()
    val pin = Relay.normalizeFp(fp) ?: return this
    if (!Relay.validAddress(addr) || servers.any { it.server != original && it.server.equals(addr, true) }) return this
    val learned = old?.remembered?.takeIf { !forget && addr == original && pin.isEmpty() && old.fingerprint.isBlank() }
    if (original == server) {
        return copy(server = addr, fingerprint = pin, trustedServer = if (learned == null) "" else addr, trustedFp = learned.orEmpty())
    }
    val entry = Relay(addr, pin, name.trim().take(Relay.MAX_NAME), learned)
    if (old == null) {
        if (relays.size >= Relay.MAX_EXTRA) return this
        return copy(relays = relays + entry, selectedServer = addr)
    }
    return copy(
        relays = relays.map { if (it.server == original) entry else it },
        selectedServer = if (selectedServer == original) addr else selectedServer,
    )
}

fun Settings.withoutRelay(address: String) = copy(
    relays = relays.filterNot { it.server == address },
    selectedServer = if (selectedServer == address) "" else selectedServer,
)

fun Settings.withTrust(address: String, fp: String): Settings {
    val old = relay(address) ?: return this
    if (old.fingerprint.isNotBlank() || old.remembered != null) return this
    val learned = Relay.normalizeFp(fp)?.ifEmpty { null } ?: return this
    if (address == server) return copy(trustedServer = address, trustedFp = learned)
    return copy(relays = relays.map { if (it.server == address) it.copy(remembered = learned) else it })
}
