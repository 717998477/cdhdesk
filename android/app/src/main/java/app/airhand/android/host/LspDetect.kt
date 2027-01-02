package app.airhand.android.host

import android.content.Context
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

/**
 * 检测手机上的 LSPosed。
 * 仅按几个固定包名查询在部分 LSPosed 分支 / 隐藏了管理器的系统上会失败，
 * 因此除了 PackageManager 外，还会在已授权 Root 时检查 lspd 守护进程、模块目录和完整包列表。
 */
object LspDetect {
    data class Info(val detected: Boolean, val managerPackage: String?)

    private val knownManagers = listOf(
        "org.lsposed.manager",
        "io.github.lsposed.manager",
        "com.solohsu.android.edxp.manager",
        "org.meowcat.edxposed.manager",
    )

    @Volatile
    private var cached: Info? = null

    fun cached(): Info? = cached

    suspend fun refresh(context: Context): Info = withContext(Dispatchers.IO) { detect(context.applicationContext) }

    fun detect(context: Context): Info {
        val pm = context.packageManager
        // 1. 常规：直接查询已知的管理器包名
        for (pkg in knownManagers) {
            if (runCatching { pm.getPackageInfo(pkg, 0) }.isSuccess) {
                return Info(true, pkg).also { cached = it }
            }
        }
        // 2. Root 侧检查：守护进程、模块目录、包列表（覆盖分支改名/包可见性受限）
        val script = """
            ( [ -d /data/adb/lspd ] || [ -e /data/adb/lspd ] ) && echo DAEMON_DIR
            pgrep -f lspd >/dev/null 2>&1 && echo PROC
            for d in /data/adb/modules/*; do
              case "${'$'}d" in
                *[Ll][Ss][Pp]osed*) echo "MOD:${'$'}d" ;;
              esac
            done
            pm list packages 2>/dev/null | sed -n 's/^package://p' | grep -i lsposed
            true
        """.trimIndent()
        val out = runRoot(script)
        if (out.isNullOrBlank()) {
            return Info(false, null).also { cached = it }
        }
        val lines = out.lines().map { it.trim() }.filter { it.isNotEmpty() }
        val pkgs = lines.filter { !it.startsWith("MOD:") && it != "DAEMON_DIR" && it != "PROC" }
            .map { it.substringAfterLast(':') }
        val manager = pkgs.firstOrNull { runCatching { pm.getPackageInfo(it, 0) }.isSuccess }
            ?: pkgs.firstOrNull { it.contains("manager", ignoreCase = true) }
            ?: pkgs.firstOrNull()
        val detected = manager != null || lines.any { it == "DAEMON_DIR" || it == "PROC" || it.startsWith("MOD:") }
        return Info(detected, manager).also { cached = it }
    }

    private fun runRoot(script: String): String? {
        var proc: java.lang.Process? = null
        return try {
            val p = ProcessBuilder("su", "-c", script).redirectErrorStream(true).start()
            proc = p
            val buf = StringBuilder()
            val reader = Thread {
                runCatching {
                    p.inputStream.bufferedReader().use { r ->
                        var line = r.readLine()
                        while (line != null) { synchronized(buf) { buf.append(line).append('\n') }; line = r.readLine() }
                    }
                }
            }.apply { isDaemon = true; start() }
            val deadline = System.currentTimeMillis() + 10_000
            while (runCatching { p.exitValue() }.isFailure) {
                if (System.currentTimeMillis() >= deadline) return null
                Thread.sleep(50)
            }
            reader.join(500)
            synchronized(buf) { buf.toString() }
        } catch (_: Throwable) {
            null
        } finally {
            runCatching { proc?.destroy() }
        }
    }
}
