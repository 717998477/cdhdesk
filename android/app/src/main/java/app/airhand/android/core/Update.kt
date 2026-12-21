package app.airhand.android.core

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.net.Uri
import android.os.Build
import android.os.SystemClock
import android.util.Log
import app.airhand.android.AirhandApp
import app.airhand.android.BuildConfig
import app.airhand.android.data.SettingsStore
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.io.FileNotFoundException
import java.io.IOException
import java.net.HttpURLConnection
import java.net.URL
import java.security.MessageDigest

/*
 * 自动更新（Android）：从 GitHub Releases 查新版本，下载 APK，校验之后交给系统安装。和桌面版
 * （client/src-tauri/src/update/）是同一套规则：
 *
 * * 更新源：构建时的 AIRHAND_UPDATE_REPO（`owner/repo`，BuildConfig.UPDATE_REPO）。发布流程设成仓库自己；
 *   自己构建、没有设置的不检查更新（发布的 APK 里编译进去的是发布者的中转服务器）；
 * * 通道：正式版（默认）只看正式发布的版本；预发布版也看 Pre-release（-rc.N），哪个新用哪个。只往新版本升级；
 * * 打开了"自动检查更新"（默认打开）时，打开 Airhand 时检查（最多 6 小时一次）；设置里也可以马上检查；
 * * 编入公钥时用签名清单校验，检查和下载都可走加速源。否则只直连，用 GitHub 的 SHA-256 或 SHA256SUMS.txt。
 * * 找到了只提示，用户点了"更新"才下载、校验 APK，
 *   然后用 PackageInstaller 交给系统：系统会问用户（第一次还要允许 Airhand"安装未知应用"），装好之后 Airhand 被关掉，
 *   再打开就是新版本。新的 APK 必须和装着的是同一个签名，否则系统装不上（只能先卸载）；
 * * 调试版（包名多了 .debug）不能用发布的 APK 更新：只打开发布页面。
 */

/** 更新通道 */
enum class UpdateChannel(val id: String) {
    /** 只升级到正式版（默认） */
    STABLE("stable"),

    /** 也升级到预发布版（-rc.N） */
    PRERELEASE("prerelease"),
    ;

    companion object {
        fun of(id: String?) = entries.firstOrNull { it.id == id } ?: STABLE
    }
}

/** 版本号（`X.Y.Z`、`X.Y.Z-rc.N`），按语义化版本比较：rc.10 比 rc.9 新，正式版比同一版本的 rc 新 */
data class AppVersion(val major: Int, val minor: Int, val patch: Int, val pre: List<String>) : Comparable<AppVersion> {
    val prerelease: Boolean get() = pre.isNotEmpty()

    override fun compareTo(other: AppVersion): Int {
        compareValuesBy(this, other, { it.major }, { it.minor }, { it.patch }).let { if (it != 0) return it }
        // 没有预发布部分的比有的新
        if (pre.isEmpty() || other.pre.isEmpty()) return other.pre.size.coerceAtMost(1) - pre.size.coerceAtMost(1)
        for (i in 0 until minOf(pre.size, other.pre.size)) {
            val a = pre[i]
            val b = other.pre[i]
            val an = a.toLongOrNull()
            val bn = b.toLongOrNull()
            val c = when {
                an != null && bn != null -> an.compareTo(bn)
                // 数字比文字小
                an != null -> -1
                bn != null -> 1
                else -> a.compareTo(b)
            }
            if (c != 0) return c
        }
        return pre.size.compareTo(other.pre.size)
    }

    override fun toString() = "$major.$minor.$patch" + if (pre.isEmpty()) "" else "-" + pre.joinToString(".")

    companion object {
        private val RE = Regex("""v?(\d+)\.(\d+)\.(\d+)(?:-([0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*))?(?:\+[0-9A-Za-z.-]+)?""")

        fun parse(s: String): AppVersion? {
            val m = RE.matchEntire(s.trim()) ?: return null
            val (a, b, c, pre) = m.destructured
            return AppVersion(
                a.toIntOrNull() ?: return null,
                b.toIntOrNull() ?: return null,
                c.toIntOrNull() ?: return null,
                if (pre.isEmpty()) emptyList() else pre.split('.'),
            )
        }
    }
}

/** 找到的新版本 */
data class UpdateRelease(
    val version: String,
    val prerelease: Boolean,
    /** 发布页面（更新说明、手动下载） */
    val page: String,
    val assetName: String,
    val url: String,
    val size: Long,
    /** 签名清单里的 SHA-256。没有编入公钥时用 GitHub 的摘要或 [sums] */
    val sha256: String?,
    /** 同一个发布里的 SHA256SUMS.txt */
    val sums: String?,
)

/** 为什么没能更新 */
sealed interface UpdateProblem {
    /** 连不上 GitHub（detail：技术信息，英文） */
    data class Network(val detail: String) : UpdateProblem

    /** 缺少更新清单、签名无效或内容不匹配。 */
    data object Manifest : UpdateProblem

    /** 下载的文件和发布时记下的校验值对不上 */
    data object Corrupted : UpdateProblem

    /** 用户在系统的安装提示里取消了 */
    data object Declined : UpdateProblem

    /** 新版本的签名和装着的不一样：系统装不上，只能先卸载 */
    data object Conflict : UpdateProblem

    /** 安装失败（detail：技术信息，英文） */
    data class Install(val detail: String) : UpdateProblem
}

sealed interface UpdateState {
    data object Idle : UpdateState
    data object Checking : UpdateState
    data object UpToDate : UpdateState
    data class Available(override val release: UpdateRelease) : UpdateState
    data class Downloading(override val release: UpdateRelease, val received: Long, val total: Long) : UpdateState

    /** 交给系统了，等用户在系统的提示里确认 */
    data class Installing(override val release: UpdateRelease) : UpdateState
    data class Failed(val problem: UpdateProblem, override val release: UpdateRelease?) : UpdateState

    /** 找到了的新版本 */
    val release: UpdateRelease? get() = null

    val busy: Boolean get() = this is Checking || this is Downloading || this is Installing
}

/** 选版本（纯函数，单元测试见 UpdateCheckTest） */
object UpdateCheck {
    /** 发布里的 APK 叫 `Airhand_<版本>_android.apk`（见 release.yml） */
    const val ASSET_SUFFIX = "android.apk"

    /** `sha256:<64 位十六进制>` → 小写十六进制 */
    fun digest(d: String?): String? {
        val hex = d?.trim()?.removePrefix("sha256:")?.lowercase() ?: return null
        return hex.takeIf { d.trim().startsWith("sha256:") && isSha256(it) }
    }

    private fun isSha256(s: String) = s.length == 64 && s.all { it in '0'..'9' || it in 'a'..'f' }

    /** 从 GitHub API 回答的发布列表里挑出这个通道上比 [current] 新、有 APK 的最新版本。文件必须在 [repo] 的下载地址下面 */
    fun pick(releases: JSONArray, channel: UpdateChannel, current: AppVersion, repo: String, suffix: String = ASSET_SUFFIX): UpdateRelease? {
        val download = "https://github.com/$repo/releases/download/"
        val pages = "https://github.com/$repo/releases/"
        var best: Pair<AppVersion, UpdateRelease>? = null
        for (i in 0 until releases.length()) {
            val r = releases.optJSONObject(i) ?: continue
            if (r.optBoolean("draft")) continue
            val tag = r.optString("tag_name")
            val v = tag.takeIf { it.startsWith("v") }?.let { AppVersion.parse(it) } ?: continue
            val pre = r.optBoolean("prerelease") || v.prerelease
            if ((channel == UpdateChannel.STABLE && pre) || v <= current) continue
            if (best != null && v <= best.first) continue
            val name = "Airhand_${v}_$suffix"
            val assets = r.optJSONArray("assets") ?: JSONArray()
            fun asset(n: String): JSONObject? = (0 until assets.length()).mapNotNull { assets.optJSONObject(it) }
                .firstOrNull { it.optString("name") == n && it.optString("browser_download_url").startsWith(download) }
            val apk = asset(name) ?: continue
            val html = r.optString("html_url")
            best = v to UpdateRelease(
                version = v.toString(),
                prerelease = pre,
                page = if (html.startsWith(pages)) html else "https://github.com/$repo/releases/tag/$tag",
                assetName = name,
                url = apk.optString("browser_download_url"),
                size = apk.optLong("size"),
                sha256 = digest(apk.optStringOrNull("digest")),
                sums = asset("SHA256SUMS.txt")?.optString("browser_download_url"),
            )
        }
        return best?.second
    }

    /** SHA256SUMS.txt（`sha256sum` 的输出）里 [name] 的校验值 */
    fun sumOf(sums: String, name: String): String? = sums.lineSequence().firstNotNullOfOrNull { line ->
        val parts = line.trim().split(Regex("\\s+"), limit = 2)
        if (parts.size == 2 && parts[1].trim().removePrefix("*") == name) parts[0].lowercase().takeIf(::isSha256) else null
    }

    /** `owner/repo` */
    fun validRepo(repo: String) = Regex("""[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+""").matches(repo)

    /** API 仅用来发现候选版本。没有公钥只能直连；有公钥时即使直连也绝不回退到未签名的摘要。 */
    internal fun check(
        repo: String,
        channel: UpdateChannel,
        current: AppVersion,
        proxy: String,
        key: String,
        fetch: (url: String, api: Boolean) -> String,
    ): UpdateRelease? {
        if (proxy.isNotEmpty() && (key.isEmpty() || UpdateProxy.normalize(proxy) != proxy)) throw InvalidManifest()
        val api = "${proxy}https://api.github.com/repos/$repo/releases"
        val releases = when (channel) {
            UpdateChannel.STABLE -> JSONArray().put(JSONObject(fetch("$api/latest", true)))
            UpdateChannel.PRERELEASE -> JSONArray(fetch("$api?per_page=30", true))
        }
        val candidate = pick(releases, channel, current, repo) ?: return null
        if (key.isEmpty()) return candidate
        val manifest = "${proxy}https://github.com/$repo/releases/download/v${candidate.version}/Airhand-update.json"
        return UpdateManifest.verify(fetch(manifest, false), key, repo, candidate, proxy)
    }
}

/**
 * 检查、下载、安装（见文件开头）。状态在 [state]，设置（通道、自动检查）在 [SettingsStore] 里
 */
class Updater(context: Context, private val settings: SettingsStore) {
    private val app = context.applicationContext
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val _state = MutableStateFlow<UpdateState>(UpdateState.Idle)
    val state: StateFlow<UpdateState> = _state.asStateFlow()
    private var job: Job? = null

    /** 上次自动检查的时间（[SystemClock.elapsedRealtime]），0 是还没查过 */
    @Volatile private var lastAuto = 0L

    /** 最近一次检查是自动的；已经提示过的新版本（见 [announce]） */
    @Volatile private var lastWasAuto = false
    @Volatile private var announced: String? = null

    /** 系统要用户确认安装时给的界面（[InstallReceiver]）：当时没能打开的话，设置里点"继续安装"再打开 */
    @Volatile var pendingConfirm: Intent? = null
        private set

    private val dir = File(app.cacheDir, "update")

    init {
        // 上次下载的 APK：装好了（或者没装）都用不着了
        scope.launch { dir.deleteRecursively() }
    }

    /** 这个构建有更新源 */
    val enabled: Boolean get() = REPO != null

    val supportsProxy: Boolean get() = BuildConfig.UPDATE_PUBLIC_KEY.isNotEmpty()

    /** 能自己装新版本：发布版（调试版的包名多了 .debug，发布的 APK 是另一个应用） */
    val canInstall: Boolean get() = app.packageName == RELEASE_PACKAGE

    /** 打开 Airhand 时调用：打开了自动检查、离上次自动检查超过 6 小时才检查 */
    fun autoCheck() {
        if (!enabled || !settings.value.checkUpdates) return
        val now = SystemClock.elapsedRealtime()
        if (lastAuto != 0L && now - lastAuto < AUTO_EVERY_MS) return
        lastAuto = now
        check(manual = false, auto = true)
    }

    /**
     * 首页要不要提示找到了 [release]：自动检查找到的、这次运行里还没提示过的才提示（用户在设置里自己查的就在设置里看得到）
     */
    fun announce(release: UpdateRelease): Boolean {
        if (!lastWasAuto || announced == release.version) return false
        announced = release.version
        return true
    }

    /**
     * 检查。`manual`：用户点的，失败了要说（不是的话失败了不打扰，之前的结果留着）；
     * `auto`：定时的自动检查，找到了新版本首页提示一次（[announce]）
     */
    fun check(manual: Boolean = true, auto: Boolean = false) {
        val repo = REPO ?: return
        if (_state.value.busy) return
        val before = _state.value
        val config = settings.value
        val channel = config.updateChannel
        val proxy = if (supportsProxy) config.updateProxy else ""
        lastWasAuto = auto
        _state.value = UpdateState.Checking
        // 状态切换和设置修改都在主线程上，切换来源取消检查后，旧请求的结果（包括错误）不会再发布。
        job = scope.launch(Dispatchers.Main.immediate) {
            try {
                val found = withContext(Dispatchers.IO) { findUpdate(repo, channel, proxy) }
                Log.i(TAG, if (found != null) "version ${found.version} is available" else "Airhand is up to date (${channel.id})")
                _state.value = if (found != null) UpdateState.Available(found) else UpdateState.UpToDate
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                ensureActive()
                // 网络错误（IOException）、GitHub 的回答不对（JSONException）……都不能让应用崩溃
                Log.w(TAG, "checking for updates failed: $e")
                if (e is InvalidManifest) {
                    _state.value = UpdateState.Failed(UpdateProblem.Manifest, null)
                    return@launch
                }
                val detail = if (e is IOException) describe(e) else "unexpected answer from GitHub"
                val keep = !manual && (before is UpdateState.Available || before == UpdateState.UpToDate)
                _state.value = if (keep) before else UpdateState.Failed(UpdateProblem.Network(detail), null)
            }
        }
    }

    /** 切换通道或加速源后，不保留旧的候选版本或失败重试地址。 */
    fun sourceChanged() {
        val old = _state.value
        if (old is UpdateState.Downloading || old is UpdateState.Installing) return
        if (old is UpdateState.Checking) job?.cancel()
        _state.value = UpdateState.Idle
        if (old != UpdateState.Idle || settings.value.checkUpdates) check()
    }

    /** 下载、安装找到的新版本。不能自己装（调试版）、签名对不上时打开发布页面 */
    fun install(context: Context) {
        val st = _state.value
        val release = st.release
        if (st is UpdateState.Installing) {
            pendingConfirm?.let { runCatching { context.startActivity(it.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) } }
            return
        }
        if (release == null || st.busy) {
            if (!st.busy) check()
            return
        }
        if (!canInstall || (st is UpdateState.Failed && st.problem == UpdateProblem.Conflict)) {
            openPage(context)
            return
        }
        _state.value = UpdateState.Downloading(release, 0, release.size)
        job = scope.launch {
            val file = try {
                download(release)
            } catch (e: Corrupt) {
                _state.value = UpdateState.Failed(UpdateProblem.Corrupted, release)
                return@launch
            } catch (e: Exception) {
                Log.w(TAG, "downloading the update failed: $e")
                val problem = if (e is IOException) UpdateProblem.Network(describe(e)) else UpdateProblem.Install(e.toString())
                _state.value = UpdateState.Failed(problem, release)
                return@launch
            }
            _state.value = UpdateState.Installing(release)
            try {
                commit(file)
            } catch (e: Exception) {
                Log.w(TAG, "can't hand the update to the system: $e")
                _state.value = UpdateState.Failed(UpdateProblem.Install(e.message ?: e.toString()), release)
            }
        }
    }

    /** 在浏览器里打开发布页面（找到了新版本时是它的页面） */
    fun openPage(context: Context) {
        val repo = REPO ?: return
        val url = _state.value.release?.page ?: "https://github.com/$repo/releases"
        runCatching {
            context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url)).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        }.onFailure { Log.w(TAG, "can't open $url: $it") }
    }

    // ───────────── 网络 ─────────────

    private fun open(url: String, accept: String? = null): HttpURLConnection {
        // GitHub 的发布文件会跳转到 CDN。也检查加速源返回的每一跳，旧版 Android 上同样不允许降级到 HTTP。
        var target = URL(url)
        repeat(8) {
            if (target.protocol != "https" || target.userInfo != null) throw IOException("expected an HTTPS update URL")
            val c = target.openConnection() as HttpURLConnection
            c.connectTimeout = 20_000
            c.readTimeout = 60_000
            c.instanceFollowRedirects = false
            c.setRequestProperty("User-Agent", "Airhand/${BuildConfig.VERSION_NAME} (android)")
            accept?.let { c.setRequestProperty("Accept", it) }
            try {
                when (c.responseCode) {
                    301, 302, 303, 307, 308 -> {
                        val next = c.getHeaderField("Location") ?: throw IOException("missing redirect URL")
                        target = URL(target, next)
                    }
                    else -> return c
                }
            } catch (e: Exception) {
                c.disconnect()
                throw e
            }
            c.disconnect()
        }
        throw IOException("too many redirects")
    }

    private fun HttpURLConnection.text(limit: Int): String {
        val code = responseCode
        if (code !in 200..299) throw HttpError(code)
        return inputStream.use { s ->
            val bytes = s.readNBytesCompat(limit + 1)
            if (bytes.size > limit) throw IOException("answer too large")
            String(bytes, Charsets.UTF_8)
        }
    }

    private fun findUpdate(repo: String, channel: UpdateChannel, proxy: String): UpdateRelease? {
        return UpdateCheck.check(repo, channel, CURRENT, proxy, BuildConfig.UPDATE_PUBLIC_KEY) { url, api ->
            val c = open(url, if (api) "application/vnd.github+json" else null)
            try {
                c.text(if (api) 8 shl 20 else 64 shl 10)
            } catch (e: HttpError) {
                if (e.code != 404) throw e
                if (!api) throw InvalidManifest()
                if (channel == UpdateChannel.STABLE && proxy.isEmpty()) "{}" else throw e
            } finally {
                c.disconnect()
            }
        }
    }

    /** 下载 APK，边下边算 SHA-256，对不上就不要 */
    private fun download(r: UpdateRelease): File {
        val expected = r.sha256 ?: r.sums?.let { url ->
            val c = open(url)
            try {
                UpdateCheck.sumOf(c.text(1 shl 20), r.assetName)
            } finally {
                c.disconnect()
            }
        } ?: throw Corrupt()
        dir.deleteRecursively()
        dir.mkdirs()
        val file = File(dir, r.assetName)
        val c = open(r.url)
        try {
            val code = c.responseCode
            if (code !in 200..299) throw HttpError(code)
            val total = c.contentLengthLong.takeIf { it > 0 } ?: r.size
            if (total > MAX_SIZE) throw Corrupt()
            val md = MessageDigest.getInstance("SHA-256")
            var received = 0L
            var shown = 0L
            c.inputStream.use { input ->
                file.outputStream().use { out ->
                    val buf = ByteArray(64 * 1024)
                    while (true) {
                        val n = input.read(buf)
                        if (n < 0) break
                        received += n
                        if (received > MAX_SIZE) throw Corrupt()
                        md.update(buf, 0, n)
                        out.write(buf, 0, n)
                        // 百分之一以上才更新界面
                        if (received - shown >= maxOf(total / 100, 64L * 1024) || received >= total) {
                            shown = received
                            _state.value = UpdateState.Downloading(r, received, maxOf(total, received))
                        }
                    }
                }
            }
            val got = md.digest().joinToString("") { "%02x".format(it) }
            if (got != expected || (r.size > 0 && received != r.size)) {
                Log.w(TAG, "the download doesn't match the published checksum")
                file.delete()
                throw Corrupt()
            }
            return file
        } finally {
            c.disconnect()
        }
    }

    // ───────────── 安装 ─────────────

    /** 交给系统安装（PackageInstaller）。结果由 [InstallReceiver] 收到 */
    private fun commit(file: File) {
        val installer = app.packageManager.packageInstaller
        val params = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL).apply {
            setAppPackageName(app.packageName)
            setSize(file.length())
            // Android 12 起：上次就是 Airhand 自己装的（它是这个应用的安装来源）时不用再问用户；系统不同意的话照样问
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                setRequireUserAction(PackageInstaller.SessionParams.USER_ACTION_NOT_REQUIRED)
            }
        }
        val id = installer.createSession(params)
        try {
            installer.openSession(id).use { s ->
                s.openWrite("base.apk", 0, file.length()).use { out ->
                    file.inputStream().use { it.copyTo(out) }
                    s.fsync(out)
                }
                val intent = Intent(app, InstallReceiver::class.java).setAction(ACTION_INSTALL_RESULT)
                // 系统要往里面填结果：Android 12 起必须是可变的
                val mutable = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) PendingIntent.FLAG_MUTABLE else 0
                val sender = PendingIntent.getBroadcast(app, id, intent, PendingIntent.FLAG_UPDATE_CURRENT or mutable).intentSender
                s.commit(sender)
            }
            Log.i(TAG, "the update is handed to the system installer")
        } catch (e: Exception) {
            runCatching { installer.abandonSession(id) }
            throw e
        }
    }

    /** 系统的安装结果（[InstallReceiver]） */
    internal fun onInstallResult(context: Context, status: Int, message: String?, confirm: Intent?) {
        val release = _state.value.release
        when (status) {
            PackageInstaller.STATUS_PENDING_USER_ACTION -> {
                pendingConfirm = confirm
                if (release != null) _state.value = UpdateState.Installing(release)
                confirm?.let { runCatching { context.startActivity(Intent(it).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)) } }
            }
            // 一般收不到：装好的时候本进程已经被系统结束了
            PackageInstaller.STATUS_SUCCESS -> {
                pendingConfirm = null
                _state.value = UpdateState.UpToDate
            }
            else -> {
                pendingConfirm = null
                Log.w(TAG, "installing the update failed: $status $message")
                val problem = when (status) {
                    PackageInstaller.STATUS_FAILURE_ABORTED -> UpdateProblem.Declined
                    PackageInstaller.STATUS_FAILURE_CONFLICT, PackageInstaller.STATUS_FAILURE_INCOMPATIBLE -> UpdateProblem.Conflict
                    else -> UpdateProblem.Install(message ?: "status $status")
                }
                _state.value = UpdateState.Failed(problem, release)
            }
        }
    }

    private class HttpError(val code: Int) : IOException(
        if (code == 403 || code == 429) "request refused (HTTP $code, rate limited?), try again later" else "HTTP $code",
    )

    private class Corrupt : IOException("checksum mismatch")

    private fun describe(e: IOException): String = when (e) {
        is HttpError -> e.message ?: "HTTP ${e.code}"
        is FileNotFoundException -> "not found"
        else -> e.message ?: e.toString()
    }

    companion object {
        private const val TAG = "airhand"

        /** 发布版的包名（调试版多了 .debug） */
        const val RELEASE_PACKAGE = "app.airhand.android"

        const val ACTION_INSTALL_RESULT = "app.airhand.android.UPDATE_INSTALLED"
        private const val AUTO_EVERY_MS = 6 * 3600 * 1000L

        /** APK 不会有这么大：超过了就不是它 */
        internal const val MAX_SIZE = 512L shl 20

        /** 更新源：构建时的 AIRHAND_UPDATE_REPO，没有设置（或者格式不对）时为 null：不检查更新 */
        val REPO: String? = BuildConfig.UPDATE_REPO.trim().takeIf { UpdateCheck.validRepo(it) }

        /** 现在的版本 */
        val CURRENT: AppVersion = AppVersion.parse(BuildConfig.VERSION_NAME) ?: AppVersion(0, 0, 0, emptyList())
    }
}

/** InputStream.readNBytes 要 Android 13：自己读到 [limit] 字节为止 */
private fun java.io.InputStream.readNBytesCompat(limit: Int): ByteArray {
    val out = java.io.ByteArrayOutputStream()
    val buf = ByteArray(16 * 1024)
    while (out.size() < limit) {
        val n = read(buf, 0, minOf(buf.size, limit - out.size()))
        if (n < 0) break
        out.write(buf, 0, n)
    }
    return out.toByteArray()
}

/** PackageInstaller 的结果：要用户确认时打开系统的确认界面，其余的交给 [Updater] */
class InstallReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != Updater.ACTION_INSTALL_RESULT) return
        val status = intent.getIntExtra(PackageInstaller.EXTRA_STATUS, PackageInstaller.STATUS_FAILURE)
        val message = intent.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE)
        val confirm = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            intent.getParcelableExtra(Intent.EXTRA_INTENT, Intent::class.java)
        } else {
            @Suppress("DEPRECATION")
            intent.getParcelableExtra(Intent.EXTRA_INTENT)
        }
        AirhandApp.instance.updater.onInstallResult(context, status, message, confirm)
    }
}
