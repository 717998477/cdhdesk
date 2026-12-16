package app.airhand.android.ui.session

import android.content.Context
import android.net.Uri
import android.provider.OpenableColumns
import android.widget.Toast
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Folder
import androidx.compose.material.icons.outlined.InsertDriveFile
import androidx.compose.material3.Checkbox
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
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
import app.airhand.android.core.Trace
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject
import java.io.File

/** 手机这一栏里待发的一个文件（系统文件选择器给的 uri） */
private data class Sending(val uri: Uri, val name: String, val size: Long)

/**
 * 双栏互传（手机版）：左边手机、右边电脑，勾上再点中间那个箭头。
 *
 * 手机这边不装作能翻整块存储（Android 11 起要 MANAGE_EXTERNAL_STORAGE，装了应用商店也过不了），
 * 而是「点＋用系统选择器挑文件 → 进待发清单」，挑完了再决定发哪几个。
 * 电脑那边照旧走被控端共享的盘：`diskList` 列、`diskGet` 取、`diskPut` 放。
 */
@Composable
fun PaneTransfer(session: RemoteSession) {
    val ctx = LocalContext.current
    val scope = rememberCoroutineScope()

    /** 手机：待发清单 */
    var local by remember { mutableStateOf<List<Sending>>(emptyList()) }
    var selLocal by remember { mutableStateOf<Set<String>>(emptySet()) }

    /** 电脑：当前目录、里面的东西 */
    var path by remember { mutableStateOf<List<String>>(emptyList()) }
    var rows by remember { mutableStateOf<List<DiskItem>>(emptyList()) }
    var loading by remember { mutableStateOf(true) }
    var error by remember { mutableStateOf<String?>(null) }
    var selRemote by remember { mutableStateOf<Set<String>>(emptySet()) }

    var busy by remember { mutableStateOf<String?>(null) }
    /** 暂停中（对面收到指令就停，按钮变「继续」） */
    var paused by remember { mutableStateOf(false) }
    /** 用户按了取消：这次传完手上这一块就停 */
    var stopped by remember { mutableStateOf(false) }
    /** 刷新计数：同一个目录再列一遍（path 没变，光靠 path 不会重新跑） */
    var tick by remember { mutableStateOf(0) }
    /** 右边盘符层的快捷入口（用户目录 / 下载 / 桌面 …） */
    var quick by remember { mutableStateOf<List<Pair<String, String>>>(emptyList()) }

    fun goto(p: List<String>) {
        path = p
        selRemote = emptySet()
    }

    LaunchedEffect(path, tick) {
        loading = true
        error = null
        val r = withContext(Dispatchers.IO) { runCatching { listDir(session, path) } }
        loading = false
        r.onSuccess {
            rows = it.first.sortedWith(compareByDescending<DiskItem> { e -> e.dir }.thenBy { e -> e.name.lowercase() })
            if (path.isEmpty() && quick.isEmpty()) {
                quick = withContext(Dispatchers.IO) {
                    runCatching { quickPaths(session) }.getOrDefault(emptyList())
                }
            }
        }.onFailure {
            Trace.log("pane", "列 ${path.joinToString("/")} 失败", it)
            rows = emptyList()
            error = it.message ?: it.toString()
        }
    }

    val pick = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { uris ->
        if (!uris.isNullOrEmpty()) {
            val add = uris.mapNotNull { u ->
                runCatching { pickedEntry(ctx, u) }.getOrElse {
                    Trace.log("pane", "看不了选中的文件 $u", it)
                    null
                }
            }
            // 同名同大小的不重复加
            local = (local + add).distinctBy { it.uri.toString() }
            Trace.log("pane", "选了 ${add.size} 个文件，清单 ${local.size} 个")
        }
    }

    // 这一页塞在「菜单」那个能上下滚的 Column 里：那里没有高度上限，
    // 用 fillMaxSize / weight 会拿到无限高、整个塌成 0（上一次发出去就是空白一片）。
    // 所以这里自己给一个固定高度，两栏在里头分。
    Column(Modifier.fillMaxWidth()) {
        Row(
            Modifier.fillMaxWidth().padding(horizontal = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                stringResource(R.string.files_pane_tip),
                style = MaterialTheme.typography.labelSmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.weight(1f),
            )
            TextButton(
                onClick = {
                    selRemote = emptySet()
                    tick++
                },
                enabled = busy == null,
            ) {
                Text(stringResource(R.string.files_refresh))
            }
        }

        Row(Modifier.fillMaxWidth().heightIn(min = 240.dp, max = 420.dp).padding(horizontal = 4.dp)) {
            // ── 手机 ──
            Column(Modifier.weight(1f).fillMaxHeight()) {
                Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.fillMaxWidth()) {
                    Text(
                        stringResource(R.string.files_phone),
                        style = MaterialTheme.typography.labelLarge,
                        modifier = Modifier.weight(1f),
                    )
                    TextButton(onClick = { runCatching { pick.launch(arrayOf("*/*")) } }, enabled = busy == null) {
                        Text(stringResource(R.string.files_add))
                    }
                }
                HorizontalDivider()
                if (local.isEmpty()) {
                    Text(
                        stringResource(R.string.files_phone_empty),
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        modifier = Modifier.padding(10.dp),
                    )
                } else {
                    LazyColumn(Modifier.fillMaxSize()) {
                        items(local, key = { it.uri.toString() }) { f ->
                            val on = f.uri.toString() in selLocal
                            Row(
                                verticalAlignment = Alignment.CenterVertically,
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .clickable {
                                        selLocal = if (on) selLocal - f.uri.toString() else selLocal + f.uri.toString()
                                    },
                            ) {
                                Checkbox(checked = on, onCheckedChange = null)
                                Column(Modifier.weight(1f)) {
                                    Text(
                                        f.name,
                                        style = MaterialTheme.typography.bodySmall,
                                        maxLines = 1,
                                        overflow = TextOverflow.Ellipsis,
                                    )
                                    Text(
                                        paneSize(f.size),
                                        style = MaterialTheme.typography.labelSmall,
                                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                                    )
                                }
                                IconButton(
                                    onClick = {
                                        local = local.filter { it.uri.toString() != f.uri.toString() }
                                        selLocal = selLocal - f.uri.toString()
                                    },
                                ) {
                                    Text("✕", style = MaterialTheme.typography.labelLarge)
                                }
                            }
                        }
                    }
                }
            }

            // ── 中间两个箭头 ──
            Column(
                Modifier.width(52.dp).fillMaxHeight(),
                verticalArrangement = Arrangement.Center,
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                val canSend = busy == null && path.isNotEmpty() && selLocal.isNotEmpty()
                val canGet = busy == null && path.isNotEmpty() && selRemote.isNotEmpty()
                TextButton(
                    enabled = canSend,
                    onClick = {
                        val picked = local.filter { it.uri.toString() in selLocal }
                        busy = "0/${picked.size}"
                        paused = false
                        stopped = false
                        Trace.log("pane", "开始发 ${picked.size} 个到 ${path.joinToString("/")}")
                        scope.launch {
                            var ok = 0
                            var fail = 0
                            withContext(Dispatchers.IO) {
                                for ((i, f) in picked.withIndex()) {
                                    if (stopped) break
                                    busy = "${i + 1}/${picked.size}"
                                    val r = runCatching { putOne(ctx, session, f, path) }
                                    r.onSuccess { n -> if (n >= 0) ok++ }.onFailure {
                                        if (!stopped) {
                                            fail++
                                            Trace.log("pane", "发 ${f.name} 失败", it)
                                        }
                                    }
                                }
                            }
                            busy = null
                            paused = false
                            selLocal = emptySet()
                            val msg = when {
                                stopped -> ctx.getString(R.string.files_pane_cancelled)
                                fail == 0 -> ctx.getString(R.string.files_pane_sent, ok)
                                else -> ctx.getString(R.string.files_pane_sent_part, ok, fail)
                            }
                            stopped = false
                            Toast.makeText(ctx, msg, Toast.LENGTH_LONG).show()
                            // 对面目录刷新一下：刚放进去的看得见（取消了就只剩部分，也刷新看一下）
                            tick++
                        }
                    },
                ) { Text("→", style = MaterialTheme.typography.titleLarge) }

                TextButton(
                    enabled = canGet,
                    onClick = {
                        val picked = rows.filter { it.name in selRemote }
                        busy = "0/${picked.size}"
                        paused = false
                        stopped = false
                        Trace.log("pane", "开始取 ${picked.size} 个到手机")
                        scope.launch {
                            var ok = 0
                            var fail = 0
                            withContext(Dispatchers.IO) {
                                for ((i, item) in picked.withIndex()) {
                                    if (stopped) break
                                    busy = "${i + 1}/${picked.size}"
                                    val r = runCatching { copyPath(session, ctx, path + item.name) }
                                    r.onSuccess { ok += it }.onFailure {
                                        if (!stopped) {
                                            fail++
                                            Trace.log("pane", "取 ${item.name} 失败", it)
                                        }
                                    }
                                }
                            }
                            busy = null
                            paused = false
                            selRemote = emptySet()
                            val msg = when {
                                stopped -> ctx.getString(R.string.files_pane_cancelled)
                                fail == 0 -> ctx.getString(R.string.files_copied, ok)
                                else -> ctx.getString(R.string.files_pane_sent_part, ok, fail)
                            }
                            stopped = false
                            Toast.makeText(ctx, msg, Toast.LENGTH_LONG).show()
                        }
                    },
                ) { Text("←", style = MaterialTheme.typography.titleLarge) }
            }

            // ── 电脑 ──
            Column(Modifier.weight(1f).fillMaxHeight()) {
                Row(verticalAlignment = Alignment.CenterVertically, modifier = Modifier.fillMaxWidth()) {
                    Text(
                        if (path.isEmpty()) stringResource(R.string.files_pc) else path.joinToString("/"),
                        style = MaterialTheme.typography.labelLarge,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f),
                    )
                    if (path.isNotEmpty()) {
                        Text(
                            stringResource(R.string.files_up),
                            style = MaterialTheme.typography.labelMedium,
                            color = MaterialTheme.colorScheme.primary,
                            modifier = Modifier
                                .clickable { goto(path.dropLast(1)) }
                                .padding(horizontal = 6.dp, vertical = 6.dp),
                        )
                    }
                }
                HorizontalDivider()
                Box(Modifier.fillMaxSize()) {
                    when {
                        loading -> Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                            CircularProgressIndicator(Modifier.size(22.dp))
                        }
                        error != null -> Text(
                            error ?: "",
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.error,
                            modifier = Modifier.padding(10.dp),
                        )
                        rows.isEmpty() -> Text(
                            stringResource(if (path.isEmpty()) R.string.files_no_disk else R.string.files_empty),
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            modifier = Modifier.padding(10.dp),
                        )
                        else -> LazyColumn(Modifier.fillMaxSize()) {
                            // 盘符层最上面：用户目录 / 下载 / 桌面 / 图片 / 文档 / 视频（对面是什么系统、叫什么名字都试过了）
                            if (path.isEmpty() && quick.isNotEmpty()) {
                                items(quick, key = { "quick:${it.first}" }) { q ->
                                    Row(
                                        verticalAlignment = Alignment.CenterVertically,
                                        modifier = Modifier
                                            .fillMaxWidth()
                                            .clickable { goto(q.second.split("/")) }
                                            .padding(vertical = 2.dp),
                                    ) {
                                        Icon(
                                            Icons.Outlined.Folder,
                                            null,
                                            modifier = Modifier.size(16.dp),
                                            tint = MaterialTheme.colorScheme.primary,
                                        )
                                        Spacer(Modifier.width(6.dp))
                                        Text(
                                            q.first,
                                            style = MaterialTheme.typography.bodySmall,
                                            maxLines = 1,
                                            overflow = TextOverflow.Ellipsis,
                                        )
                                    }
                                }
                                item(key = "quick-divider") { HorizontalDivider() }
                            }
                            items(rows, key = { it.name }) { item ->
                                val on = item.name in selRemote
                                Row(
                                    verticalAlignment = Alignment.CenterVertically,
                                    modifier = Modifier
                                        .fillMaxWidth()
                                        .clickable {
                                            if (item.dir) {
                                                goto(path + item.name)
                                            } else {
                                                selRemote = if (on) selRemote - item.name else selRemote + item.name
                                            }
                                        },
                                ) {
                                    Checkbox(checked = on, onCheckedChange = null)
                                    Icon(
                                        if (item.dir) Icons.Outlined.Folder else Icons.Outlined.InsertDriveFile,
                                        null,
                                        modifier = Modifier.size(16.dp),
                                        tint = if (item.dir) {
                                            MaterialTheme.colorScheme.primary
                                        } else {
                                            MaterialTheme.colorScheme.onSurfaceVariant
                                        },
                                    )
                                    Spacer(Modifier.width(6.dp))
                                    Column(Modifier.weight(1f)) {
                                        Text(
                                            item.name,
                                            style = MaterialTheme.typography.bodySmall,
                                            maxLines = 1,
                                            overflow = TextOverflow.Ellipsis,
                                        )
                                        if (!item.dir) {
                                            Text(
                                                paneSize(item.size),
                                                style = MaterialTheme.typography.labelSmall,
                                                color = MaterialTheme.colorScheme.onSurfaceVariant,
                                            )
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        // 底下：进度 / 提示
        val b = busy
        if (b != null) {
            LinearProgressIndicator(Modifier.fillMaxWidth())
            Row(
                Modifier.fillMaxWidth().padding(horizontal = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    stringResource(
                        if (paused) R.string.files_pane_paused else R.string.files_pane_busy,
                        b,
                    ),
                    style = MaterialTheme.typography.labelMedium,
                    modifier = Modifier.weight(1f),
                )
                // 暂停 / 继续：发给后端（对面到手上这一块传完就停，额度也不再往后推）
                TextButton(onClick = {
                    val want = !paused
                    paused = want
                    scope.launch(Dispatchers.IO) {
                        runCatching { stallCmd(session, want) }
                    }
                }) {
                    Text(stringResource(if (paused) R.string.files_go_on else R.string.files_pause))
                }
                TextButton(onClick = {
                    stopped = true
                    scope.launch(Dispatchers.IO) {
                        runCatching { stopCmd(session) }
                    }
                }) {
                    Text(
                        stringResource(R.string.cancel),
                        color = MaterialTheme.colorScheme.error,
                    )
                }
            }
        } else if (path.isEmpty()) {
            Text(
                stringResource(R.string.files_need_folder),
                style = MaterialTheme.typography.labelMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
                modifier = Modifier.padding(horizontal = 12.dp, vertical = 6.dp),
            )
        } else {
            Spacer(Modifier.height(4.dp))
        }
    }
}

/** 暂停 / 继续（不占着就一条命令，后端立刻回） */
private fun stallCmd(session: RemoteSession, pause: Boolean) {
    session.diskCall(JSONObject().put("cmd", "paneStall").put("pause", pause))
}

/** 取消这次的复制 */
private fun stopCmd(session: RemoteSession) {
    session.diskCall(JSONObject().put("cmd", "paneStop"))
}

/**
 * 盘符层的快捷入口：找到对面 C 盘下的第一个用户目录，再看它里面有哪些常用文件夹
 * （中文系统叫「下载/桌面/图片」，英文系统叫 Downloads/Desktop/Pictures，两种都试）
 */
private fun quickPaths(session: RemoteSession): List<Pair<String, String>> {
    val roots = runCatching { listDir(session, emptyList()).first }.getOrNull().orEmpty()
    val root = roots.firstOrNull { it.name.endsWith(":") }?.name ?: return emptyList()
    val users = runCatching { listDir(session, listOf(root, "Users")).first }.getOrNull().orEmpty()
    val skip = setOf("public", "default", "default user", "all users", "defaultapppool")
    val user = users.firstOrNull { it.dir && it.name.lowercase() !in skip }?.name ?: return emptyList()
    val base = listOf(root, "Users", user)
    val inner = runCatching { listDir(session, base).first }.getOrNull().orEmpty()
    val dirs = inner.filter { it.dir }.map { it.name }.toSet()
    val out = ArrayList<Pair<String, String>>()
    out += "用户文件夹" to base.joinToString("/")
    val want = listOf(
        "下载" to listOf("下载", "Downloads"),
        "桌面" to listOf("桌面", "Desktop"),
        "图片" to listOf("图片", "Pictures"),
        "文档" to listOf("文档", "Documents"),
        "视频" to listOf("视频", "Videos"),
        "音乐" to listOf("音乐", "Music"),
    )
    for ((label, alts) in want) {
        val hit = alts.firstOrNull { it in dirs } ?: continue
        out += label to (base + hit).joinToString("/")
    }
    return out
}

/** 选择器给的 uri → 名字、大小 */
private fun pickedEntry(ctx: Context, uri: Uri): Sending {
    var name = uri.lastPathSegment?.substringAfterLast('/') ?: "file"
    var size = 0L
    ctx.contentResolver.query(uri, null, null, null, null)?.use { c ->
        val ni = c.getColumnIndex(OpenableColumns.DISPLAY_NAME)
        val si = c.getColumnIndex(OpenableColumns.SIZE)
        if (c.moveToFirst()) {
            if (ni >= 0) c.getString(ni)?.takeIf { it.isNotBlank() }?.let { name = it }
            if (si >= 0 && !c.isNull(si)) size = c.getLong(si)
        }
    }
    return Sending(uri, name, size)
}

/**
 * 把一个挑好的文件放到电脑的 [dir] 里（阻塞）：先落到应用缓存（对面要的是一个路径），
 * 发完就删。返回对面写进去的字节数。
 */
private fun putOne(ctx: Context, session: RemoteSession, f: Sending, dir: List<String>): Long {
    val cache = File(ctx.cacheDir, "pane-send").apply { mkdirs() }
    val tmp = File(cache, f.name.replace('/', '_'))
    try {
        ctx.contentResolver.openInputStream(f.uri)?.use { i ->
            tmp.outputStream().use { o -> i.copyTo(o, 256 * 1024) }
        } ?: error("读不了 ${f.name}")
        val cmd = JSONObject()
            .put("cmd", "diskPut")
            .put("path", (dir + f.name).joinToString("/"))
            .put("src", tmp.absolutePath)
        val r = session.diskCall(cmd) ?: error("没有连着")
        val ok = r.optJSONObject("ok") ?: error(errText(r))
        if (ok.optBoolean("cancelled")) {
            Trace.log("pane", "发 ${f.name} 被取消了（已写 ${ok.optLong("bytes")} 字节）")
            return -1L
        }
        Trace.log("pane", "已放到 ${(dir + f.name).joinToString("/")}（${ok.optLong("bytes")} 字节）")
        return ok.optLong("bytes")
    } finally {
        tmp.delete()
    }
}

/** 大小给人看的（这一页用的小号） */
private fun paneSize(n: Long): String = when {
    n >= 1L shl 30 -> String.format("%.1f GB", n / 1073741824.0)
    n >= 1L shl 20 -> String.format("%.1f MB", n / 1048576.0)
    n >= 1L shl 10 -> String.format("%.0f KB", n / 1024.0)
    else -> "$n B"
}