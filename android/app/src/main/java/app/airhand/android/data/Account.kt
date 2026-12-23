package app.airhand.android.data

import android.content.Context
import app.airhand.android.core.optStringOrNull
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import org.json.JSONObject
import java.io.File
import java.util.UUID

/** 默认的账号服务器：网页控制台（cdhwan.pw） */
const val DEFAULT_ACCOUNT_URL = "https://cdhwan.pw:6688"

/** 以前写死的内网默认地址：读到它时自动迁到新域名 */
private const val OLD_DEFAULT_ACCOUNT_URL = "https://192.168.88.2:6688"

/** 账号（见 core/AccountApi.kt）：登录同一个账号的手机和电脑互相看得见 */
data class AccountState(
    val url: String = DEFAULT_ACCOUNT_URL,
    val token: String? = null,
    val username: String? = null,
    /** 这台手机自己的设备 id（心跳时用） */
    val device: String = UUID.randomUUID().toString(),
) {
    val signedIn: Boolean get() = token != null
}

/** 同账号的一台设备 */
data class AccountDevice(
    val id: String,
    val name: String,
    val kind: String,
    val code: String,
    val seenAgo: Long,
    val online: Boolean,
    /** 现在开着共享（能被直接连）吗 */
    val hosting: Boolean = false,
    /** 这台机器现在用的配对码：同账号点一下直连时带着它，对方直接放行（不用人再输配对码） */
    val pairing: String = "",
) {
    companion object {
        fun parse(o: JSONObject) = AccountDevice(
            id = o.optString("id"),
            name = o.optString("name"),
            kind = o.optString("kind", "pc"),
            code = o.optString("code"),
            seenAgo = o.optLong("seen_ago"),
            online = o.optBoolean("online"),
            hosting = o.optBoolean("hosting"),
            pairing = o.optString("pairing"),
        )
    }
}

/** 账号存在 `account.json` 里（只在应用自己的目录） */
class AccountStore(context: Context) {
    private val file = File(context.filesDir, "account.json")
    private val _flow = MutableStateFlow(load())
    val flow: StateFlow<AccountState> = _flow.asStateFlow()
    val value: AccountState get() = _flow.value

    private val _devices = MutableStateFlow<List<AccountDevice>>(emptyList())
    private val _pendingShare = MutableStateFlow(0L)
    /** 同账号的设备（登录后刷新） */
    val devices: StateFlow<List<AccountDevice>> = _devices.asStateFlow()

    /**
     * 有人（同账号的另一台）在列表里点了这台手机，"请把共享打开"。
     * 值是请求的时刻（毫秒），界面处理完把它放回 0。
     */
    val pendingShare: StateFlow<Long> = _pendingShare.asStateFlow()

    private fun load(): AccountState {
        val text = JsonFile.read(file) ?: return AccountState()
        return runCatching {
            val o = JSONObject(text)
            val savedUrl = o.optString("url").trim()
            val url = if (savedUrl.isBlank() || savedUrl.trimEnd('/') == OLD_DEFAULT_ACCOUNT_URL) {
                DEFAULT_ACCOUNT_URL
            } else {
                savedUrl
            }
            AccountState(
                url = url,
                token = o.optStringOrNull("token"),
                username = o.optStringOrNull("username"),
                device = o.optString("device").ifBlank { UUID.randomUUID().toString() },
            )
        }.getOrDefault(AccountState())
    }

    @Synchronized
    private fun set(s: AccountState) {
        _flow.value = s
        val o = JSONObject()
            .put("url", s.url)
            .put("token", s.token ?: JSONObject.NULL)
            .put("username", s.username ?: JSONObject.NULL)
            .put("device", s.device)
        JsonFile.write(file, o.toString())
    }

    @Synchronized
    fun setUrl(url: String) {
        // 换了服务器，原来的令牌用不上了
        set(value.copy(url = url.trim().ifBlank { DEFAULT_ACCOUNT_URL }, token = null, username = null))
        _devices.value = emptyList()
    }

    @Synchronized
    fun signedIn(token: String, username: String) = set(value.copy(token = token, username = username))

    @Synchronized
    fun signOut() {
        set(value.copy(token = null, username = null))
        _devices.value = emptyList()
    }

    fun setDevices(list: List<AccountDevice>) {
        _devices.value = list
    }

    /** 收到"请打开共享"的请求（见 [app.airhand.android.host.HostState] 的心跳） */
    fun askToShare(at: Long = System.currentTimeMillis()) {
        _pendingShare.value = at
    }

    fun sharedHandled() {
        _pendingShare.value = 0
    }
}
