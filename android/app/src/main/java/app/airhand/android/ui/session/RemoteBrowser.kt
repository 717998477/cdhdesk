package app.airhand.android.ui.session

import android.content.Context
import android.widget.Toast
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Download
import androidx.compose.material.icons.outlined.Folder
import androidx.compose.material.icons.outlined.InsertDriveFile
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.airhand.android.R
import app.airhand.android.controller.RemoteSession
import app.airhand.android.core.ClipFiles
import app.airhand.android.core.Trace
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject
import java.io.File

/** 盘符 / 目录里的一项（界面用的） */
internal data class DiskItem(
    val name: String,
    val dir: Boolean,
    val size: Long,
    val mtime: Long = 0,
    val ctime: Long = 0,
    val readonly: Boolean = false,
    val hidden: Boolean = false,
)

/**
 * 浏览电脑上的文件（文件互传 →「浏览电脑文件」）：像文件管理器一样一层层看，
 * 点文件夹进去，点右边的 ⤓ 把文件 / 整个文件夹复制到手机的「下载/Airhand」。
 * 走的是被控端共享出来的盘（[RemoteSession.diskCall] → `airhand_proto::disk`），和挂载盘同一条通道
 */
@Composable
fun DiskBrowser(session: RemoteSession, onClose: () -> Unit) {
    val ctx = LocalContext.current
    val scope = rememberCoroutineScope()
    val scroll = rememberLazyListState()
    /** 当前在哪：空 = 盘符列表；`["C:"]` / `["C:", "Users"]` 这样 */
    var path by remember { mutableStateOf<List<String>>(emptyList()) }
    var rows by remember { mutableStateOf<List<DiskItem>>(emptyList()) }
    var more by remember { mutableStateOf(false) }
    var loading by remember { mutableStateOf(true) }
    var error by remember { mutableStateOf<String?>(null) }
    /** 正在复制的名字（复制时挡住别的复制） */
    var copying by remember { mutableStateOf<String?>(null) }

    fun up() {
        if (path.isEmpty()) onClose() else path = path.dropLast(1)
    }

    LaunchedEffect(path) {
        loading = true
        error = null
        val r = withContext(Dispatchers.IO) { runCatching { listDir(session, path) } }
        loading = false
        r.onSuccess {
            rows = it.first.sortedWith(compareByDescending<DiskItem> { e -> e.dir }.thenBy { e -> e.name.lowercase() })
            more = it.second
            scroll.scrollToItem(0)
        }.onFailure {
            Trace.log("disk", "列 ${path.joinToString("/")} 失败", it)
            rows = emptyList()
            error = it.message ?: it.toString()
        }
    }

    // 标题栏和返回箭头在 FilesPage 那个 SubPage 上，这里只说现在在哪（以前自己画一个，上面就变成两个箭头）
    Row(Modifier.padding(horizontal = 12.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(
            if (path.isEmpty()) stringResource(R.string.files_roots) else path.joinToString("/"),
            style = MaterialTheme.typography.titleMedium,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f),
        )
        if (path.isNotEmpty()) {
            Text(
                stringResource(R.string.files_up),
                style = MaterialTheme.typography.labelLarge,
                color = MaterialTheme.colorScheme.primary,
                modifier = Modifier
                    .clickable { up() }
                    .padding(horizontal = 12.dp, vertical = 8.dp),
            )
        }
    }

    val busy = copying
    if (busy != null) {
        LinearProgressIndicator(Modifier.fillMaxWidth())
        Text(
            stringResource(R.string.files_copying, busy),
            style = MaterialTheme.typography.bodySmall,
            color = MaterialTheme.colorScheme.onSurfaceVariant,
            modifier = Modifier.padding(horizontal = 24.dp, vertical = 6.dp),
        )
    }

    // 这一页是塞在「菜单」那个可竖向滚动的 Column 里的：那里没有高度上限，
    // LazyColumn 拿到无限高就会崩（Vertically scrollable component was measured with infinity max height）。
    // 给它一个上限，列表在自己这一块里滚。
    Box(Modifier.fillMaxWidth().heightIn(min = 180.dp, max = 440.dp)) {
        when {
            loading -> Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                CircularProgressIndicator()
            }
            error != null -> Text(
                error ?: "",
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.error,
                modifier = Modifier.padding(24.dp),
            )
            rows.isEmpty() -> Text(
                stringResource(if (path.isEmpty()) R.string.files_no_disk else R.string.files_empty),
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(24.dp),
            )
            else -> LazyColumn(state = scroll, modifier = Modifier.fillMaxWidth()) {
                items(rows, key = { it.name }) { item ->
                    val copy: () -> Unit = {
                        if (copying == null) {
                            copying = item.name
                            Trace.log("disk", "开始复制 ${(path + item.name).joinToString("/")}（目录=${item.dir}）")
                            scope.launch {
                                val r = withContext(Dispatchers.IO) {
                                    runCatching { copyPath(session, ctx, path + item.name) }
                                }
                                copying = null
                                val msg = r.fold(
                                    onSuccess = { n -> ctx.getString(R.string.files_copied, n) },
                                    onFailure = { e ->
                                        Trace.log("disk", "复制 ${item.name} 失败", e)
                                        ctx.getString(R.string.files_copy_failed, e.message ?: e.toString())
                                    },
                                )
                                Toast.makeText(ctx, msg, Toast.LENGTH_LONG).show()
                            }
                        }
                    }
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        modifier = Modifier
                            .fillMaxWidth()
                            .clickable { if (item.dir) path = path + item.name else copy() }
                            .padding(start = 16.dp, end = 4.dp, top = 10.dp, bottom = 10.dp),
                    ) {
                        Icon(
                            if (item.dir) Icons.Outlined.Folder else Icons.Outlined.InsertDriveFile,
                            null,
                            tint = if (item.dir) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                        Spacer(Modifier.width(14.dp))
                        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
                            Text(
                                item.name,
                                style = MaterialTheme.typography.bodyLarge,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                            if (!item.dir) {
                                Text(
                                    size(item.size),
                                    style = MaterialTheme.typography.bodySmall,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                                )
                            }
                        }
                        IconButton(onClick = copy, enabled = copying == null) {
                            Icon(
                                Icons.Outlined.Download,
                                stringResource(R.string.files_copy),
                                tint = MaterialTheme.colorScheme.primary,
                            )
                        }
                    }
                    HorizontalDivider(Modifier.padding(start = 56.dp))
                }
                if (more) {
                    item {
                        Text(
                            stringResource(R.string.files_more),
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            modifier = Modifier
                                .fillMaxWidth()
                                .padding(16.dp),
                        )
                    }
                }
            }
        }
    }

    Text(
        stringResource(R.string.files_browse_note),
        style = MaterialTheme.typography.bodySmall,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        modifier = Modifier
            .heightIn(min = 0.dp)
            .padding(horizontal = 24.dp, vertical = 8.dp),
    )
}

/** 列一层：盘符列表或者一个目录。返回 (项, 还有更多没列完?) */
internal fun listDir(session: RemoteSession, path: List<String>): Pair<List<DiskItem>, Boolean> {
    if (path.isEmpty()) {
        val r = session.diskCall(JSONObject().put("cmd", "diskRoots")) ?: error("没有连着")
        val ok = r.optJSONArray("ok") ?: error(errText(r))
        val out = ArrayList<DiskItem>(ok.length())
        for (i in 0 until ok.length()) {
            val o = ok.getJSONObject(i)
            val name = o.optString("name")
            if (name.isBlank()) continue
            out += DiskItem(
            name = name,
            dir = true,
            size = o.optLong("size"),
            mtime = o.optLong("mtime"),
            ctime = o.optLong("ctime"),
            readonly = !o.optBoolean("write", true),
        )
        }
        return out to false
    }
    val r = session.diskCall(
        JSONObject().put("cmd", "diskList").put("path", path.joinToString("/")),
    ) ?: error("没有连着")
    val ok = r.optJSONObject("ok") ?: error(errText(r))
    val entries = ok.optJSONArray("entries") ?: error("对方没给目录内容")
    val out = ArrayList<DiskItem>(entries.length())
    for (i in 0 until entries.length()) {
        val o = entries.getJSONObject(i)
        val name = o.optString("name")
        if (name.isBlank() || name == "." || name == "..") continue
        out += DiskItem(
            name = name,
            dir = o.optBoolean("dir"),
            size = o.optLong("size"),
            mtime = o.optLong("mtime"),
            ctime = o.optLong("ctime"),
            readonly = o.optBoolean("readonly"),
            hidden = o.optBoolean("hidden"),
        )
    }
    return out to ok.optBoolean("more")
}

/**
 * 把一个文件 / 一整个文件夹复制到手机的「下载/Airhand/对方的路径」：阻塞，返回复制了几个文件，失败抛异常。
 * 文件夹是边列边取（一层一层递归），不先把清单攒在内存里
 */
internal fun copyPath(session: RemoteSession, ctx: Context, path: List<String>): Int {
    val r = session.diskCall(JSONObject().put("cmd", "diskList").put("path", path.joinToString("/")))
    // 能列出来就是文件夹
    if (r?.optJSONObject("ok") != null) {
        val entries = r.optJSONObject("ok")!!.optJSONArray("entries") ?: return 0
        var n = 0
        for (i in 0 until entries.length()) {
            val name = entries.getJSONObject(i).optString("name")
            if (name.isBlank() || name == "." || name == "..") continue
            n += copyPath(session, ctx, path + name)
        }
        return n
    }
    // 列不出来：当文件取
    val cache = File(ctx.cacheDir, "disk-get").apply { mkdirs() }
    val tmp = File(cache, "get.tmp")
    try {
        val cmd = JSONObject().put("cmd", "diskGet")
            .put("path", path.joinToString("/"))
            .put("dest", tmp.absolutePath)
        val got = session.diskCall(cmd) ?: error("没有连着")
        val ok = got.optJSONObject("ok") ?: error(errText(got))
        // 用户按了取消：别把半个文件当成功存进「下载」（Rust 那边会回 cancelled）
        if (ok.optBoolean("cancelled")) error("已取消")
        ClipFiles.saveLocalFile(ctx, tmp, path.drop(1).dropLast(1), path.last())?.let { error(it) }
        return 1
    } finally {
        tmp.delete()
    }
}

/** 回包里的 `err` 换成一句话 */
internal fun errText(r: JSONObject): String {
    val e = r.optJSONObject("err") ?: return "对方没有回答"
    val detail = e.optString("detail")
    return if (detail.isNotBlank()) detail else e.optString("kind").ifBlank { "失败了" }
}

/** 大小给人看的 */
private fun size(n: Long): String = when {
    n >= 1L shl 30 -> String.format("%.1f GB", n / 1073741824.0)
    n >= 1L shl 20 -> String.format("%.1f MB", n / 1048576.0)
    n >= 1L shl 10 -> String.format("%.1f KB", n / 1024.0)
    else -> "$n B"
}