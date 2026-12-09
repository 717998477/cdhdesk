package app.airhand.android.core

import app.airhand.android.data.AccountDevice
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONObject
import java.io.BufferedReader
import java.io.InputStreamReader
import java.net.HttpURLConnection
import java.net.URL
import java.security.cert.X509Certificate
import javax.net.ssl.HttpsURLConnection
import javax.net.ssl.SSLContext
import javax.net.ssl.TrustManager
import javax.net.ssl.X509TrustManager

/**
 * 账号接口（服务端在网页控制台那边，见 `web/src/account.rs`）：注册、登录、同账号设备列表、心跳。
 *
 * 账号服务器基本是自家的 NAS，证书是自签名的，所以这里不校验证书；登录口令走 HTTPS。
 * 不登录一样能用（输控制码直连），账号只决定"看不看得见同账号的设备"。
 */
object AccountApi {

    /** 服务器说得明白的错误（登录错、用户名被占），直接给用户看 */
    private class Refused(message: String) : Exception(message)

    private fun base(url: String) = url.trim().trimEnd('/')

    private fun connection(url: String, method: String): HttpURLConnection {
        val c = URL(url).openConnection() as HttpURLConnection
        if (c is HttpsURLConnection) {
            // 自签名证书：全都信任（自家 NAS），主机名也不校验
            val trust = object : X509TrustManager {
                override fun checkClientTrusted(chain: Array<out X509Certificate>?, authType: String?) {}
                override fun checkServerTrusted(chain: Array<out X509Certificate>?, authType: String?) {}
                override fun getAcceptedIssuers(): Array<X509Certificate> = emptyArray()
            }
            val ctx = SSLContext.getInstance("TLS")
            ctx.init(null, arrayOf<TrustManager>(trust), null)
            c.sslSocketFactory = ctx.socketFactory
            c.hostnameVerifier = javax.net.ssl.HostnameVerifier { _, _ -> true }
        }
        c.requestMethod = method
        c.connectTimeout = 15000
        c.readTimeout = 20000
        return c
    }

    private fun read(c: HttpURLConnection): String {
        val stream = if (c.responseCode in 200..299) c.inputStream else c.errorStream
        val text = StringBuilder()
        stream?.use { s ->
            BufferedReader(InputStreamReader(s, Charsets.UTF_8)).use { r ->
                var line = r.readLine()
                while (line != null) {
                    text.append(line)
                    line = r.readLine()
                }
            }
        }
        return text.toString()
    }

    private fun call(url: String, method: String, token: String?, body: JSONObject?): JSONObject {
        val c = connection(url, method)
        if (token != null) c.setRequestProperty("Authorization", "Bearer $token")
        if (body != null) {
            c.doOutput = true
            c.setRequestProperty("Content-Type", "application/json")
            c.outputStream.use { it.write(body.toString().toByteArray(Charsets.UTF_8)) }
        }
        val text = read(c)
        if (c.responseCode !in 200..299) {
            val message = runCatching { JSONObject(text).optString("error") }.getOrNull()
            throw Refused(message?.ifBlank { null } ?: "账号服务器返回 ${c.responseCode}")
        }
        return runCatching { JSONObject(text) }.getOrElse { throw Exception("账号服务器回的格式不对") }
    }

    /** 登录（[register] 为真时是注册）：拿到令牌和用户名 */
    suspend fun signIn(base: String, username: String, password: String, register: Boolean): Pair<String, String> =
        withContext(Dispatchers.IO) {
            val body = JSONObject().put("username", username).put("password", password)
            val reply = call("${base(base)}/api/${if (register) "register" else "login"}", "POST", null, body)
            reply.optString("token") to reply.optString("username")
        }

    /** 同账号的设备 */
    suspend fun devices(base: String, token: String): List<AccountDevice> = withContext(Dispatchers.IO) {
        val reply = call("${base(base)}/api/devices", "GET", token, null)
        parseDevices(reply)
    }

    /**
     * 报一次本机的状态（列表靠它更新），顺便拿回最新列表。
     * `hosting` 是现在开没开共享；`wake` 是有人点了这台、请它打开共享。
     */
    suspend fun heartbeat(
        base: String,
        token: String,
        device: String,
        name: String,
        kind: String,
        code: String,
        hosting: Boolean,
        pairing: String = "",
    ): Beat = withContext(Dispatchers.IO) {
        val body = JSONObject()
            .put("id", device)
            .put("name", name)
            .put("kind", kind)
            .put("code", code)
            .put("hosting", hosting)
            .put("pairing", pairing)
        val reply = call("${base(base)}/api/heartbeat", "POST", token, body)
        Beat(parseDevices(reply), reply.optBoolean("wake"))
    }

    /** 给同账号里的某台设备改名（`name` 留空 = 用它自己报的名字） */
    suspend fun rename(base: String, token: String, id: String, name: String): List<AccountDevice> =
        withContext(Dispatchers.IO) {
            val reply = call(
                "${base(base)}/api/devices/rename",
                "POST",
                token,
                JSONObject().put("id", id).put("name", name),
            )
            parseDevices(reply)
        }

    /** 在列表里点了同账号的一台：请它把共享打开（它下次心跳收到 wake 就会自己开） */
    suspend fun wake(base: String, token: String, id: String): List<AccountDevice> = withContext(Dispatchers.IO) {
        val reply = call("${base(base)}/api/devices/wake", "POST", token, JSONObject().put("id", id))
        parseDevices(reply)
    }

    /** 改账号的用户名（同账号的设备列表里跟着换）：回新的用户名 */
    suspend fun renameAccount(base: String, token: String, name: String): String = withContext(Dispatchers.IO) {
        val reply = call("${base(base)}/api/account/rename", "POST", token, JSONObject().put("name", name))
        reply.optString("username")
    }

    /** 改口令（要先给现在的口令） */
    suspend fun changePassword(base: String, token: String, current: String, next: String) =
        withContext(Dispatchers.IO) {
            call(
                "${base(base)}/api/account/password",
                "POST",
                token,
                JSONObject().put("current", current).put("next", next),
            )
        }

    /** 心跳的回应：同账号的设备 + 有没有人在点这台 */
    data class Beat(val devices: List<AccountDevice>, val wake: Boolean)

    /** 从列表里删掉一台 */
    suspend fun forget(base: String, token: String, id: String): List<AccountDevice> = withContext(Dispatchers.IO) {
        val reply = call("${base(base)}/api/devices/forget", "POST", token, JSONObject().put("id", id))
        parseDevices(reply)
    }

    private fun parseDevices(reply: JSONObject): List<AccountDevice> {
        val list = reply.optJSONArray("devices") ?: return emptyList()
        return (0 until list.length()).mapNotNull {
            runCatching { AccountDevice.parse(list.getJSONObject(it)) }.getOrNull()
        }
    }
}
