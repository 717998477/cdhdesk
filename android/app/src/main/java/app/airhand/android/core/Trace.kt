package app.airhand.android.core

import android.content.Context
import android.util.Log
import java.io.File
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

/**
 * 运行记录：一条一行，写进应用自己的 `trace.log`（只留最近 [MAX_LINES] 行，满了从头挤掉）。
 *
 * 主要是给文件互传用的："发送文件"和"从电脑下载文件"没反应时，这里能看出来是没选中文件、没连上、
 * 对方没应答，还是保存的时候被系统挡了。设置 → 崩溃日志里"复制"出来的内容末尾会带上它，
 * 手机上直接复制走就行，不用连电脑。
 *
 * 同步写（调用方多半已经在 IO 线程上），出错不影响正常流程。
 */
object Trace {
    private const val TAG = "AirhandTrace"
    private const val FILE = "trace.log"
    private const val MAX_LINES = 2000
    /** 运行记录最多保留 24 小时，更早的自动删掉，不占空间 */
    private const val KEEP_MS = 24 * 60 * 60 * 1000L

    private val lock = Any()
    private var dir: File? = null

    fun install(context: Context) {
        synchronized(lock) {
            dir = context.filesDir
            runCatching {
                val f = file() ?: return
                if (f.exists()) {
                    val keep = prune(f.readLines(), System.currentTimeMillis())
                    if (keep.isEmpty()) f.delete() else f.writeText(keep.joinToString("\n") + "\n")
                }
            }
        }
    }

    fun log(scope: String, message: String) {
        val now = System.currentTimeMillis()
        val line = "${SimpleDateFormat("yyyy-MM-dd HH:mm:ss.SSS", Locale.US).format(Date(now))} [$scope] $message"
        Log.i(TAG, line)
        synchronized(lock) {
            val f = file() ?: return
            runCatching {
                val old = if (f.exists()) f.readLines() else emptyList()
                val keep = prune(old + line, now).takeLast(MAX_LINES)
                f.writeText(keep.joinToString("\n") + "\n")
            }.onFailure { Log.w(TAG, "can't write $FILE", it) }
        }
    }

    /** 只留最近 24 小时的记录（旧格式 MM-dd 也能认）。 */
    private fun prune(lines: List<String>, now: Long): List<String> {
        val cutoff = now - KEEP_MS
        val full = SimpleDateFormat("yyyy-MM-dd HH:mm:ss.SSS", Locale.US)
        val short = SimpleDateFormat("MM-dd HH:mm:ss.SSS", Locale.US)
        return lines.filter { line ->
            val ts = line.substringBefore(" [").trim()
            val t = runCatching { full.parse(ts)?.time }.getOrNull()
                ?: runCatching {
                    val d = short.parse(ts) ?: return@runCatching null
                    val cal = java.util.Calendar.getInstance().apply {
                        time = d
                        set(java.util.Calendar.YEAR, java.util.Calendar.getInstance().get(java.util.Calendar.YEAR))
                    }
                    var ms = cal.timeInMillis
                    if (ms > now + 24 * 60 * 60 * 1000L) ms -= 365L * 24 * 60 * 60 * 1000L
                    ms
                }.getOrNull()
            t != null && t >= cutoff
        }
    }

    fun log(scope: String, message: String, e: Throwable) {
        log(scope, "$message: ${e.javaClass.simpleName}: ${e.message}")
    }

    /** 现在记着的内容（新的在后） */
    fun text(): String = synchronized(lock) {
        val f = file() ?: return ""
        runCatching { if (f.exists()) f.readText().trim() else "" }.getOrDefault("")
    }

    fun clear() {
        synchronized(lock) {
            runCatching { file()?.delete() }
        }
    }

    private fun file(): File? = dir?.let { File(it, FILE) }
}