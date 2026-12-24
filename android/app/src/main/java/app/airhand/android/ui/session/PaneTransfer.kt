package app.airhand.android.ui.session

import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.provider.Settings
import android.widget.Toast
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.annotation.RequiresApi
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.ArrowBack
import androidx.compose.material.icons.outlined.ArrowUpward
import androidx.compose.material.icons.outlined.CreateNewFolder
import androidx.compose.material.icons.outlined.Edit
import androidx.compose.material.icons.outlined.Folder
import androidx.compose.material.icons.outlined.InsertDriveFile
import androidx.compose.material.icons.outlined.Refresh
import androidx.compose.material.icons.outlined.SwapVert
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Checkbox
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.core.content.ContextCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import app.airhand.android.R
import app.airhand.android.controller.RemoteSession
import app.airhand.android.core.Trace
import app.airhand.android.ui.ConfirmDialog
import app.airhand.android.ui.EditTextDialog
import app.airhand.android.ui.theme.AirhandTheme
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONObject
import java.io.File
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import java.util.concurrent.atomic.AtomicBoolean

private val PaneBg = Color(0xFFF4F3FB)
private val PaneCard = Color.White
private val PaneAccent = Color(0xFF5B4BE0)
private val PaneChip = Color(0xFFEAE7FF)
private val PaneText = Color(0xFF1D1D27)
private val PaneSub = Color(0xFF7B7B8C)
private val PaneDivider = Color(0xFFE6E5F0)
private val PaneOutline = Color(0xFFD9D7E8)

private enum class Side { LOCAL, REMOTE }

private data class LocalItem(
    val file: File,
    val name: String,
    val dir: Boolean,
    val size: Long,
    val mtime: Long,
)

private data class PaneTarget(
    val side: Side,
    val name: String,
    val dir: Boolean,
    val size: Long,
    val mtime: Long,
    val readonly: Boolean,
    val hidden: Boolean,
    val localFile: File? = null,
)

private fun PaneTarget.asDiskItem(): DiskItem =
    DiskItem(name, dir, size, mtime, 0L, readonly, hidden)

private class PaneCancelled : Exception("cancelled")

/**
 * 双栏互传（浅色文件管理器）：
 * 左边手机（应用内申请“所有文件访问权限”，直接读 /sdcard），右边电脑（被控端共享的磁盘）。
 * 勾选文件后点底部按钮传输；长按任意一项可以复制/剪切/重命名/删除/看权限/看详情。
 */
@Composable
fun PaneTransfer(session: RemoteSession, onBack: () -> Unit) {
    val ctx = LocalContext.current
    val scope = rememberCoroutineScope()
    val root = remember { Environment.getExternalStorageDirectory().canonicalFile }

    var granted by remember { mutableStateOf(hasAllFilesAccess(ctx)) }
    var showGrant by remember { mutableStateOf(false) }
    var localDir by remember { mutableStateOf(root) }
    var localEntries by remember { mutableStateOf<List<LocalItem>>(emptyList()) }
    var localTick by remember { mutableIntStateOf(0) }
    var selLocal by remember { mutableStateOf<Set<String>>(emptySet()) }

    var remotePath by remember { mutableStateOf<List<String>>(emptyList()) }
    var rows by remember { mutableStateOf<List<DiskItem>>(emptyList()) }
    /** 电脑边盘符层顶部的快捷入口（用户文件夹 / 下载 / 桌面 …） */
    var quick by remember { mutableStateOf<List<Pair<String, String>>>(emptyList()) }
    var remoteLoading by remember { mutableStateOf(false) }
    var remoteError by remember { mutableStateOf<String?>(null) }
    var remoteTick by remember { mutableIntStateOf(0) }
    var selRemote by remember { mutableStateOf<Set<String>>(emptySet()) }

    var active by remember { mutableStateOf(Side.LOCAL) }
    var sortLocal by remember { mutableStateOf(false) }
    var sortRemote by remember { mutableStateOf(false) }

    var busy by remember { mutableStateOf<String?>(null) }
    var paused by remember { mutableStateOf(false) }
    val stopFlag = remember { AtomicBoolean(false) }

    var showPath by remember { mutableStateOf(false) }
    var showMkdir by remember { mutableStateOf(false) }
    var menuItems by remember { mutableStateOf<List<PaneTarget>>(emptyList()) }
    var renameTarget by remember { mutableStateOf<PaneTarget?>(null) }
    var deleteTargets by remember { mutableStateOf<List<PaneTarget>>(emptyList()) }
    var permTarget by remember { mutableStateOf<PaneTarget?>(null) }
    var permVersion by remember { mutableIntStateOf(0) }
    var detailTarget by remember { mutableStateOf<PaneTarget?>(null) }

    val runtimePerms = rememberLauncherForActivityResult(
        ActivityResultContracts.RequestMultiplePermissions(),
    ) {
        val ok = hasAllFilesAccess(ctx)
        granted = ok
        if (ok) localTick++
    }

    fun askForAccess() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            if (!openAllFilesSettingsR(ctx)) {
                Toast.makeText(ctx, R.string.pane_all_files_denied, Toast.LENGTH_LONG).show()
            }
        } else {
            runtimePerms.launch(
                arrayOf(
                    Manifest.permission.READ_EXTERNAL_STORAGE,
                    Manifest.permission.WRITE_EXTERNAL_STORAGE,
                ),
            )
        }
    }

    val owner = LocalLifecycleOwner.current
    DisposableEffect(owner) {
        val obs = LifecycleEventObserver { _, e ->
            if (e == Lifecycle.Event.ON_RESUME) {
                val now = hasAllFilesAccess(ctx)
                if (now != granted) granted = now
                if (now) localTick++
            }
        }
        owner.lifecycle.addObserver(obs)
        onDispose { owner.lifecycle.removeObserver(obs) }
    }

    LaunchedEffect(granted, localDir, localTick) {
        if (!granted) {
            localEntries = emptyList()
            return@LaunchedEffect
        }
        localEntries = withContext(Dispatchers.IO) {
            runCatching { listLocal(localDir) }.getOrElse {
                Trace.log("pane", "列手机目录 ${localDir.absolutePath} 失败", it)
                emptyList()
            }
        }
    }

    LaunchedEffect(remotePath, remoteTick) {
        remoteLoading = true
        remoteError = null
        val r = withContext(Dispatchers.IO) { runCatching { listDir(session, remotePath) } }
        remoteLoading = false
        r.onSuccess {
            rows = it.first
            if (remotePath.isEmpty()) {
                quick = withContext(Dispatchers.IO) {
                    runCatching { quickPaths(session) }.getOrDefault(emptyList())
                }
            }
        }.onFailure {
            Trace.log("pane", "列电脑目录 ${remotePath.joinToString("/")} 失败", it)
            rows = emptyList()
            remoteError = it.message ?: it.toString()
        }
    }

    val sortedLocal = remember(localEntries, sortLocal) {
        if (sortLocal) {
            localEntries.sortedWith(compareByDescending<LocalItem> { it.dir }.thenByDescending { it.mtime }.thenBy { it.name.lowercase() })
        } else {
            localEntries.sortedWith(compareByDescending<LocalItem> { it.dir }.thenBy { it.name.lowercase() })
        }
    }
    val sortedRemote = remember(rows, sortRemote) {
        if (sortRemote) {
            rows.sortedWith(compareByDescending<DiskItem> { it.dir }.thenByDescending { it.mtime }.thenBy { it.name.lowercase() })
        } else {
            rows.sortedWith(compareByDescending<DiskItem> { it.dir }.thenBy { it.name.lowercase() })
        }
    }

    fun localTarget(item: LocalItem) = PaneTarget(
        Side.LOCAL, item.name, item.dir, item.size, item.mtime,
        readonly = !item.file.canWrite(), hidden = item.name.startsWith("."),
        localFile = item.file,
    )

    fun remoteTarget(item: DiskItem) = PaneTarget(
        Side.REMOTE, item.name, item.dir, item.size, item.mtime,
        item.readonly, item.hidden,
    )

    fun gotoLocal(dir: File) {
        val canon = runCatching { dir.canonicalFile }.getOrNull() ?: dir
        if (!canon.isDirectory || !underRoot(root, canon)) return
        localDir = canon
        selLocal = emptySet()
        active = Side.LOCAL
    }

    fun upLocal() {
        val parent = localDir.parentFile ?: return
        if (!underRoot(root, parent)) return
        gotoLocal(parent)
    }

    fun gotoRemote(p: List<String>) {
        remotePath = p
        selRemote = emptySet()
        active = Side.REMOTE
    }

    fun upRemote() {
        if (remotePath.isNotEmpty()) gotoRemote(remotePath.dropLast(1))
    }

    fun refreshActive() {
        if (active == Side.LOCAL) {
            if (!granted) showGrant = true else localTick++
        } else {
            remoteTick++
        }
    }

    fun launchJob(
        label: String,
        work: suspend (isStopped: () -> Boolean) -> Pair<Int, Int>,
        finish: (Pair<Int, Int>, Boolean) -> String?,
    ) {
        if (busy != null) return
        busy = label
        paused = false
        stopFlag.set(false)
        scope.launch {
            val result = withContext(Dispatchers.IO) { runCatching { work { stopFlag.get() } } }
            busy = null
            paused = false
            val wasStopped = stopFlag.get()
            stopFlag.set(false)
            result.onSuccess { out ->
                finish(out, wasStopped)?.let { Toast.makeText(ctx, it, Toast.LENGTH_LONG).show() }
            }.onFailure { e ->
                if (e is PaneCancelled || wasStopped) {
                    Toast.makeText(ctx, ctx.getString(R.string.files_pane_cancelled), Toast.LENGTH_LONG).show()
                } else {
                    Trace.log("pane", "$label 失败", e)
                    Toast.makeText(ctx, ctx.getString(R.string.pane_action_failed, e.message ?: e.toString()), Toast.LENGTH_LONG).show()
                }
            }
            localTick++
            remoteTick++
        }
    }

    fun copyLocalItemsToPc(files: List<File>, cut: Boolean) {
        if (files.isEmpty() || busy != null) return
        if (remotePath.isEmpty()) {
            Toast.makeText(ctx, R.string.files_need_folder, Toast.LENGTH_SHORT).show()
            return
        }
        if (cut) selLocal = selLocal - files.map { it.name }.toSet()
        val target = remotePath
        launchJob(ctx.getString(R.string.files_pane_busy, files.first().name), { stopped ->
            var ok = 0
            var fail = 0
            for (f in files) {
                if (stopped()) throw PaneCancelled()
                try {
                    val n = putLocalTree(session, f, target, stopped)
                    ok += n
                    if (cut && !stopped()) {
                        if (!f.deleteRecursively()) error("删除源文件失败：${f.name}")
                    }
                } catch (e: PaneCancelled) {
                    throw e
                } catch (e: Exception) {
                    fail++
                    Trace.log("pane", "传 ${f.name} 到电脑失败", e)
                }
            }
            ok to fail
        }) { (ok, fail), wasStopped ->
            when {
                wasStopped && ok == 0 -> ctx.getString(R.string.files_pane_cancelled)
                fail == 0 -> ctx.getString(if (cut) R.string.pane_moved_to_pc else R.string.pane_copied_to_pc, ok)
                else -> ctx.getString(R.string.files_pane_sent_part, ok, fail)
            }
        }
    }

    fun copyRemoteItemsToPhone(items: List<DiskItem>, cut: Boolean) {
        if (items.isEmpty() || busy != null) return
        if (cut) selRemote = selRemote - items.map { it.name }.toSet()
        val remoteParent = remotePath
        val localParent = localDir
        launchJob(ctx.getString(R.string.files_pane_busy, items.first().name), { stopped ->
            var ok = 0
            var fail = 0
            for (item in items) {
                if (stopped()) throw PaneCancelled()
                try {
                    val n = getRemoteTree(session, remoteParent, item, localParent, stopped)
                    ok += n
                    if (cut && !stopped()) {
                        deleteRemoteTree(session, remoteParent + item.name, item.dir)
                    }
                } catch (e: PaneCancelled) {
                    throw e
                } catch (e: Exception) {
                    fail++
                    Trace.log("pane", "取 ${item.name} 到手机失败", e)
                }
            }
            ok to fail
        }) { (ok, fail), wasStopped ->
            when {
                wasStopped && ok == 0 -> ctx.getString(R.string.files_pane_cancelled)
                fail == 0 -> ctx.getString(if (cut) R.string.pane_moved_to_phone else R.string.pane_copied_to_phone, ok)
                else -> ctx.getString(R.string.files_pane_sent_part, ok, fail)
            }
        }
    }

    fun menuCopy(targets: List<PaneTarget>, cut: Boolean) {
        if (targets.isEmpty()) return
        if (targets.first().side == Side.LOCAL) {
            val files = targets.mapNotNull { it.localFile }
            copyLocalItemsToPc(files, cut)
        } else {
            copyRemoteItemsToPhone(targets.map { it.asDiskItem() }, cut)
        }
    }

    fun doRename(target: PaneTarget, newName: String) {
        val name = newName.trim()
        if (name.isEmpty() || name.contains('/') || name.contains('\\')) {
            Toast.makeText(ctx, R.string.pane_name_invalid, Toast.LENGTH_SHORT).show()
            return
        }
        if (name == target.name) return
        val isLocal = target.side == Side.LOCAL
        val oldFile = target.localFile
        val parentRemote = remotePath
        launchJob(ctx.getString(R.string.files_pane_busy, target.name), { _ ->
            if (isLocal) {
                val old = oldFile ?: error("找不到文件")
                val dest = File(old.parentFile, name)
                if (dest.exists()) error("已有同名文件")
                if (!old.renameTo(dest)) error("重命名失败")
            } else {
                val from = (parentRemote + target.name).joinToString("/")
                val to = (parentRemote + name).joinToString("/")
                val cmd = JSONObject().put("cmd", "diskRename").put("from", from).put("to", to).put("replace", false)
                val r = session.diskCall(cmd) ?: error("没有连着")
                if (r.has("err")) error(errText(r))
            }
            1 to 0
        }) { _, _ -> null }
    }

    fun doDelete(targets: List<PaneTarget>) {
        if (targets.isEmpty() || busy != null) return
        val isLocal = targets.first().side == Side.LOCAL
        val remoteParent = remotePath
        val names = targets.map { it.name }.toSet()
        if (isLocal) selLocal = selLocal - names else selRemote = selRemote - names
        launchJob(ctx.getString(R.string.files_pane_busy, targets.first().name), { stopped ->
            var ok = 0
            var fail = 0
            for (target in targets) {
                if (stopped()) throw PaneCancelled()
                try {
                    if (isLocal) {
                        val f = target.localFile ?: error("找不到文件")
                        if (!f.deleteRecursively()) error("删除失败")
                    } else {
                        deleteRemoteTree(session, remoteParent + target.name, target.dir)
                    }
                    ok++
                } catch (e: PaneCancelled) {
                    throw e
                } catch (e: Exception) {
                    fail++
                    Trace.log("pane", "删除 ${target.name} 失败", e)
                }
            }
            ok to fail
        }) { (ok, fail), wasStopped ->
            when {
                wasStopped && ok == 0 -> ctx.getString(R.string.files_pane_cancelled)
                fail == 0 -> ctx.getString(R.string.pane_deleted)
                else -> ctx.getString(R.string.pane_delete_part, ok, fail)
            }
        }
    }

    fun doMkdir(nameRaw: String) {
        val name = nameRaw.trim()
        if (name.isEmpty() || name.contains('/') || name.contains('\\')) {
            Toast.makeText(ctx, R.string.pane_name_invalid, Toast.LENGTH_SHORT).show()
            return
        }
        if (active == Side.LOCAL) {
            if (!granted) {
                showGrant = true
                return
            }
            val dir = File(localDir, name)
            if (dir.exists()) {
                Toast.makeText(ctx, ctx.getString(R.string.pane_action_failed, "同名文件夹已存在"), Toast.LENGTH_SHORT).show()
                return
            }
            if (!dir.mkdirs()) {
                Toast.makeText(ctx, ctx.getString(R.string.pane_action_failed, "无法创建文件夹"), Toast.LENGTH_SHORT).show()
                return
            }
            localTick++
            Toast.makeText(ctx, R.string.pane_folder_created, Toast.LENGTH_SHORT).show()
        } else {
            if (remotePath.isEmpty()) {
                Toast.makeText(ctx, R.string.files_need_folder, Toast.LENGTH_SHORT).show()
                return
            }
            val p = remotePath + name
            launchJob(ctx.getString(R.string.pane_working, name), { _ ->
                ensureRemoteDir(session, p)
                1 to 0
            }) { _, _ -> ctx.getString(R.string.pane_folder_created) }
        }
    }

    fun openTargetDetails(t: PaneTarget) {
        detailTarget = t
    }

    AirhandTheme(dark = false) {
        Surface(Modifier.fillMaxSize(), color = PaneBg) {
            Column(Modifier.fillMaxSize()) {
                // 顶栏：返回 + 标题
                Row(
                    Modifier.fillMaxWidth().padding(start = 2.dp, end = 12.dp, top = 2.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    IconButton(onClick = onBack) {
                        Icon(Icons.AutoMirrored.Outlined.ArrowBack, stringResource(R.string.back), tint = PaneText)
                    }
                    Text(
                        stringResource(R.string.files_pane),
                        style = MaterialTheme.typography.titleLarge,
                        color = PaneText,
                    )
                }

                // 路径栏：显示当前活动栏的路径，可点开编辑，右边新建文件夹 / 刷新
                val localPathText = localDisplay(root, localDir)
                val remotePathText = if (remotePath.isEmpty()) stringResource(R.string.files_pc) else remotePath.joinToString("/")
                val activePath = if (active == Side.LOCAL) localPathText else remotePathText
                Surface(
                    Modifier.fillMaxWidth().padding(horizontal = 12.dp),
                    shape = RoundedCornerShape(16.dp),
                    color = Color.White,
                    border = BorderStroke(1.dp, PaneOutline),
                ) {
                    Row(
                        Modifier.padding(start = 14.dp, end = 2.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text(
                            activePath,
                            fontFamily = FontFamily.Monospace,
                            fontSize = 13.sp,
                            color = PaneText,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                            modifier = Modifier
                                .weight(1f)
                                .clickable { showPath = true }
                                .padding(vertical = 12.dp),
                        )
                        IconButton(onClick = { showPath = true }) {
                            Icon(Icons.Outlined.Edit, stringResource(R.string.pane_path_title), tint = PaneAccent, modifier = Modifier.size(18.dp))
                        }
                        IconButton(onClick = { showMkdir = true }) {
                            Icon(Icons.Outlined.CreateNewFolder, stringResource(R.string.pane_new_folder), tint = PaneAccent, modifier = Modifier.size(19.dp))
                        }
                        IconButton(onClick = { refreshActive() }) {
                            Icon(Icons.Outlined.Refresh, stringResource(R.string.files_refresh), tint = PaneAccent, modifier = Modifier.size(19.dp))
                        }
                    }
                }

                Spacer(Modifier.height(8.dp))

                // 中间的双栏白色卡片
                Surface(
                    Modifier
                        .fillMaxWidth()
                        .weight(1f)
                        .padding(horizontal = 12.dp),
                    shape = RoundedCornerShape(26.dp),
                    color = PaneCard,
                    shadowElevation = 1.dp,
                    border = BorderStroke(1.dp, Color(0xFFE9E7F5)),
                ) {
                    Row(Modifier.fillMaxSize()) {
                        // ── 手机 ──
                        Column(Modifier.weight(1f).fillMaxHeight()) {
                            PaneHeader(
                                title = stringResource(R.string.files_phone),
                                active = active == Side.LOCAL,
                                countText = if (!granted) stringResource(R.string.pane_unauthorized) else stringResource(R.string.pane_items, sortedLocal.size),
                                onActivate = { active = Side.LOCAL },
                                onSort = { sortLocal = !sortLocal },
                                onRefresh = { if (!granted) showGrant = true else { active = Side.LOCAL; localTick++ } },
                            )
                            HorizontalDivider(color = PaneDivider, modifier = Modifier.padding(horizontal = 12.dp))
                            if (!granted) {
                                Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                                    Text(
                                        stringResource(R.string.pane_grant_button),
                                        color = PaneAccent,
                                        fontSize = 14.sp,
                                        fontWeight = FontWeight.Medium,
                                        textAlign = TextAlign.Center,
                                        modifier = Modifier
                                            .clickable { showGrant = true }
                                            .padding(horizontal = 12.dp, vertical = 16.dp),
                                    )
                                }
                            } else {
                                LazyColumn(Modifier.fillMaxSize().padding(horizontal = 8.dp)) {
                                    if (!sameFile(localDir, root)) {
                                        item(key = "local-up") {
                                            UpRow(Modifier.clickable { upLocal() })
                                            HorizontalDivider(color = PaneDivider, modifier = Modifier.padding(start = 32.dp))
                                        }
                                    }
                                    items(sortedLocal, key = { it.name }) { item ->
                                        val target = localTarget(item)
                                        PaneRow(
                                            name = item.name,
                                            subtitle = rowSubtitle(item.dir, item.mtime, item.size, ctx),
                                            isDir = item.dir,
                                            checked = item.name in selLocal,
                                            onToggle = {
                                                active = Side.LOCAL
                                                selLocal = if (item.name in selLocal) selLocal - item.name else selLocal + item.name
                                            },
                                            onClick = {
                                                active = Side.LOCAL
                                                if (item.dir) {
                                                    gotoLocal(item.file)
                                                } else {
                                                    selLocal = if (item.name in selLocal) selLocal - item.name else selLocal + item.name
                                                }
                                            },
                                            onLongClick = {
                                                active = Side.LOCAL
                                                // 已经勾选了多个，并且长按的是其中一个：菜单针对所有勾选项
                                                val chosen = if (item.name in selLocal && selLocal.size > 1) {
                                                    sortedLocal.filter { it.name in selLocal }.map { localTarget(it) }
                                                } else {
                                                    emptyList()
                                                }
                                                menuItems = if (chosen.size > 1) chosen else listOf(target)
                                            },
                                        )
                                        HorizontalDivider(color = PaneDivider, modifier = Modifier.padding(start = 32.dp))
                                    }
                                }
                            }
                        }

                        Box(Modifier.width(1.dp).fillMaxHeight().background(PaneDivider))

                        // ── 电脑 ──
                        Column(Modifier.weight(1f).fillMaxHeight()) {
                            PaneHeader(
                                title = stringResource(R.string.files_pc),
                                active = active == Side.REMOTE,
                                countText = stringResource(
                                    R.string.pane_items,
                                    sortedRemote.size + if (remotePath.isEmpty()) quick.size else 0,
                                ),
                                onActivate = { active = Side.REMOTE },
                                onSort = { sortRemote = !sortRemote },
                                onRefresh = { active = Side.REMOTE; remoteTick++ },
                            )
                            HorizontalDivider(color = PaneDivider, modifier = Modifier.padding(horizontal = 12.dp))
                            Box(Modifier.fillMaxSize()) {
                                when {
                                    remoteLoading -> Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                                        CircularProgressIndicator(Modifier.size(22.dp), color = PaneAccent, strokeWidth = 2.dp)
                                    }
                                    remoteError != null -> Text(
                                        remoteError ?: "",
                                        fontSize = 12.sp,
                                        color = MaterialTheme.colorScheme.error,
                                        modifier = Modifier.padding(12.dp),
                                    )
                                    else -> LazyColumn(Modifier.fillMaxSize().padding(horizontal = 8.dp)) {
                                        if (remotePath.isEmpty() && quick.isNotEmpty()) {
                                            items(quick, key = { "quick:${it.first}" }) { q ->
                                                PaneRow(
                                                    name = q.first,
                                                    subtitle = q.second,
                                                    isDir = true,
                                                    checked = null,
                                                    onClick = { gotoRemote(q.second.split("/")) },
                                                    onLongClick = {},
                                                )
                                                HorizontalDivider(color = PaneDivider, modifier = Modifier.padding(start = 32.dp))
                                            }
                                            item(key = "quick-sep") {
                                                Spacer(Modifier.height(4.dp))
                                                HorizontalDivider(color = PaneDivider)
                                                Spacer(Modifier.height(4.dp))
                                            }
                                        }
                                        if (remotePath.isNotEmpty()) {
                                            item(key = "remote-up") {
                                                UpRow(Modifier.clickable { upRemote() })
                                                HorizontalDivider(color = PaneDivider, modifier = Modifier.padding(start = 32.dp))
                                            }
                                        }
                                        if (sortedRemote.isEmpty()) {
                                            item(key = "remote-empty") {
                                                Text(
                                                    stringResource(if (remotePath.isEmpty()) R.string.files_no_disk else R.string.files_empty),
                                                    fontSize = 13.sp,
                                                    color = PaneSub,
                                                    modifier = Modifier.padding(14.dp),
                                                )
                                            }
                                        }
                                        items(sortedRemote, key = { it.name }) { item ->
                                            val target = remoteTarget(item)
                                            PaneRow(
                                                name = item.name,
                                                subtitle = if (remotePath.isEmpty()) ctx.getString(R.string.pane_drive)
                                                else rowSubtitle(item.dir, item.mtime, item.size, ctx),
                                                isDir = item.dir,
                                                checked = if (remotePath.isEmpty()) null else item.name in selRemote,
                                                onToggle = if (remotePath.isEmpty()) null else {
                                                    {
                                                        active = Side.REMOTE
                                                        selRemote = if (item.name in selRemote) selRemote - item.name else selRemote + item.name
                                                    }
                                                },
                                                onClick = {
                                                    active = Side.REMOTE
                                                    if (item.dir) {
                                                        gotoRemote(remotePath + item.name)
                                                    } else {
                                                        selRemote = if (item.name in selRemote) selRemote - item.name else selRemote + item.name
                                                    }
                                                },
                                                onLongClick = {
                                                    active = Side.REMOTE
                                                    if (remotePath.isNotEmpty() || item.dir) {
                                                        // 已经勾选了多个，并且长按的是其中一个：菜单针对所有勾选项
                                                        val chosen = if (remotePath.isNotEmpty() && item.name in selRemote && selRemote.size > 1) {
                                                            sortedRemote.filter { it.name in selRemote }.map { remoteTarget(it) }
                                                        } else {
                                                            emptyList()
                                                        }
                                                        menuItems = if (chosen.size > 1) chosen else listOf(target)
                                                    }
                                                },
                                            )
                                            HorizontalDivider(color = PaneDivider, modifier = Modifier.padding(start = 32.dp))
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                Spacer(Modifier.height(6.dp))

                // 底部：传输进度 / 两个方向的勾选传输
                val b = busy
                if (b != null) {
                    Surface(color = Color.White) {
                        Column(Modifier.fillMaxWidth()) {
                            LinearProgressIndicator(
                                Modifier.fillMaxWidth().height(3.dp),
                                color = PaneAccent,
                                trackColor = PaneChip,
                            )
                            Row(
                                Modifier.fillMaxWidth().padding(horizontal = 12.dp),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Text(
                                    stringResource(if (paused) R.string.files_pane_paused else R.string.files_pane_busy, b),
                                    fontSize = 12.sp,
                                    color = PaneSub,
                                    maxLines = 1,
                                    overflow = TextOverflow.Ellipsis,
                                    modifier = Modifier.weight(1f),
                                )
                                TextButton(onClick = {
                                    val want = !paused
                                    paused = want
                                    scope.launch(Dispatchers.IO) { runCatching { stallCmd(session, want) } }
                                }) {
                                    Text(stringResource(if (paused) R.string.files_go_on else R.string.files_pause), fontSize = 13.sp)
                                }
                                TextButton(onClick = {
                                    stopFlag.set(true)
                                    scope.launch(Dispatchers.IO) { runCatching { stopCmd(session) } }
                                }) {
                                    Text(stringResource(R.string.cancel), color = MaterialTheme.colorScheme.error, fontSize = 13.sp)
                                }
                            }
                        }
                    }
                } else {
                    Surface(color = Color.White) {
                        Row(
                            Modifier.fillMaxWidth().padding(horizontal = 8.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            val canSend = selLocal.isNotEmpty()
                            TextButton(
                                onClick = {
                                    val picked = sortedLocal.filter { it.name in selLocal }.map { it.file }
                                    copyLocalItemsToPc(picked, false)
                                },
                                enabled = canSend,
                            ) {
                                Text(
                                    stringResource(R.string.pane_transfer_to_pc),
                                    color = if (canSend) PaneAccent else PaneSub.copy(alpha = 0.45f),
                                    fontSize = 13.sp,
                                )
                            }
                            Spacer(Modifier.weight(1f))
                            val canTake = selRemote.isNotEmpty()
                            TextButton(
                                onClick = {
                                    val picked = sortedRemote.filter { it.name in selRemote }
                                    copyRemoteItemsToPhone(picked, false)
                                },
                                enabled = canTake,
                            ) {
                                Text(
                                    stringResource(R.string.pane_transfer_to_phone),
                                    color = if (canTake) PaneAccent else PaneSub.copy(alpha = 0.45f),
                                    fontSize = 13.sp,
                                )
                            }
                        }
                    }
                }
            }
        }
    }

    AirhandTheme(dark = false) {
    // 未授权说明弹窗（图3）：取消 / 去授权
    if (showGrant) {
        AlertDialog(
            onDismissRequest = { showGrant = false },
            title = { Text(stringResource(R.string.pane_grant_title)) },
            text = { Text(stringResource(R.string.pane_grant_text)) },
            confirmButton = {
                TextButton(onClick = {
                    showGrant = false
                    askForAccess()
                }) { Text(stringResource(R.string.pane_grant_go)) }
            },
            dismissButton = {
                TextButton(onClick = { showGrant = false }) { Text(stringResource(R.string.cancel)) }
            },
        )
    }

    // 编辑路径
    if (showPath) {
        val initial = if (active == Side.LOCAL) localDisplay(root, localDir)
        else if (remotePath.isEmpty()) "" else remotePath.joinToString("/")
        EditTextDialog(
            title = stringResource(R.string.pane_path_title),
            initial = initial,
            placeholder = if (active == Side.LOCAL) "/sdcard/Download" else "C:/Users",
            supporting = if (active == Side.LOCAL) "/sdcard/..." else "C:/Users/...",
            onDismiss = { showPath = false },
            onSave = { v ->
                if (active == Side.LOCAL) {
                    val dir = resolveLocalPath(root, v)
                    if (dir == null) {
                        Toast.makeText(ctx, R.string.pane_path_invalid, Toast.LENGTH_SHORT).show()
                    } else {
                        showPath = false
                        gotoLocal(dir)
                    }
                } else {
                    val normalized = v.trim().replace('\\', '/').trim('/')
                    val parts = if (normalized.isEmpty()) emptyList() else normalized.split('/').filter { it.isNotBlank() }
                    if (parts.any { it == "." || it == ".." }) {
                        Toast.makeText(ctx, R.string.pane_path_invalid, Toast.LENGTH_SHORT).show()
                    } else {
                        showPath = false
                        gotoRemote(parts)
                    }
                }
            },
        )
    }

    // 新建文件夹
    if (showMkdir) {
        EditTextDialog(
            title = stringResource(R.string.pane_new_folder_title),
            initial = "",
            placeholder = stringResource(R.string.pane_new_folder_name),
            singleLine = true,
            validate = { v -> if (v.trim().isEmpty() || v.contains('/') || v.contains('\\')) ctx.getString(R.string.pane_name_invalid) else null },
            onDismiss = { showMkdir = false },
            onSave = { v ->
                showMkdir = false
                doMkdir(v)
            },
        )
    }

    // 长按菜单（图6）：多选时针对所有勾选项
    val mi = menuItems
    if (mi.isNotEmpty()) {
        val single = mi.singleOrNull()
        PaneMenuDialog(
            targets = mi,
            onDismiss = { menuItems = emptyList() },
            onCopy = { menuItems = emptyList(); menuCopy(mi, false) },
            onCut = { menuItems = emptyList(); menuCopy(mi, true) },
            onRename = { menuItems = emptyList(); single?.let { renameTarget = it } },
            onDelete = { menuItems = emptyList(); deleteTargets = mi },
            onPermissions = { menuItems = emptyList(); single?.let { permTarget = it } },
            onDetails = { menuItems = emptyList(); single?.let { detailTarget = it } },
        )
    }

    val rt = renameTarget
    if (rt != null) {
        EditTextDialog(
            title = stringResource(R.string.pane_rename),
            initial = rt.name,
            singleLine = true,
            validate = { v -> if (v.trim().isEmpty() || v.contains('/') || v.contains('\\')) ctx.getString(R.string.pane_name_invalid) else null },
            onDismiss = { renameTarget = null },
            onSave = { v ->
                renameTarget = null
                doRename(rt, v)
            },
        )
    }

    if (deleteTargets.isNotEmpty()) {
        val single = deleteTargets.singleOrNull()
        ConfirmDialog(
            title = stringResource(R.string.pane_delete),
            text = if (single != null) {
                stringResource(R.string.pane_delete_text, single.name)
            } else {
                stringResource(R.string.pane_delete_text_multi, deleteTargets.size)
            },
            confirm = stringResource(R.string.pane_delete),
            destructive = true,
            onDismiss = { deleteTargets = emptyList() },
            onConfirm = {
                val targets = deleteTargets
                deleteTargets = emptyList()
                doDelete(targets)
            },
        )
    }

    val pt = permTarget
    if (pt != null) {
        PermissionsDialog(
            target = pt,
            version = permVersion,
            onDismiss = { permTarget = null },
            onChanged = { permVersion++ },
        )
    }

    val det = detailTarget
    if (det != null) {
        val detailPath = if (det.side == Side.LOCAL && det.localFile != null) {
            localDisplay(root, det.localFile)
        } else {
            (remotePath + det.name).joinToString("/")
        }
        DetailsDialog(
            target = det,
            path = detailPath,
            onDismiss = { detailTarget = null },
        )
    }
    }
}

@Composable
private fun PaneHeader(
    title: String,
    active: Boolean,
    countText: String,
    onActivate: () -> Unit,
    onSort: () -> Unit,
    onRefresh: () -> Unit,
) {
    Row(
        Modifier.fillMaxWidth().padding(start = 12.dp, end = 8.dp, top = 10.dp, bottom = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Column(Modifier.clickable { onActivate() }) {
            Text(
                title,
                fontSize = 16.sp,
                fontWeight = FontWeight.SemiBold,
                color = PaneText,
                modifier = Modifier.padding(horizontal = 4.dp),
            )
            Box(
                Modifier
                    .padding(start = 4.dp, top = 3.dp)
                    .width(26.dp)
                    .height(3.dp)
                    .background(if (active) PaneAccent else PaneOutline, RoundedCornerShape(2.dp)),
            )
        }
        Spacer(Modifier.weight(1f))
        Box(
            Modifier.size(26.dp).clickable { onSort() },
            contentAlignment = Alignment.Center,
        ) {
            Icon(Icons.Outlined.SwapVert, stringResource(R.string.pane_sort_desc), tint = PaneAccent, modifier = Modifier.size(19.dp))
        }
        Spacer(Modifier.width(2.dp))
        Surface(
            shape = RoundedCornerShape(50),
            color = PaneChip,
            modifier = Modifier.clickable { onActivate(); onRefresh() },
        ) {
            Row(
                Modifier.padding(horizontal = 7.dp, vertical = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Icon(Icons.Outlined.Refresh, stringResource(R.string.files_refresh), tint = PaneAccent, modifier = Modifier.size(14.dp))
                Spacer(Modifier.width(3.dp))
                Text(countText, fontSize = 11.sp, color = PaneAccent, maxLines = 1)
            }
        }
    }
}

@Composable
private fun UpRow(modifier: Modifier = Modifier) {
    Row(
        modifier.fillMaxWidth().padding(vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Spacer(Modifier.width(32.dp))
        Column(Modifier.weight(1f)) {
            Text("...", fontSize = 15.sp, color = PaneText, fontWeight = FontWeight.SemiBold)
            Text(
                stringResource(R.string.files_up),
                fontSize = 11.sp,
                color = PaneSub,
                modifier = Modifier.padding(top = 1.dp),
            )
        }
        Surface(shape = RoundedCornerShape(10.dp), color = PaneChip, modifier = Modifier.size(36.dp)) {
            Box(contentAlignment = Alignment.Center) {
                Icon(Icons.Outlined.ArrowUpward, null, tint = PaneAccent, modifier = Modifier.size(19.dp))
            }
        }
    }
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
private fun PaneRow(
    name: String,
    subtitle: String,
    isDir: Boolean,
    checked: Boolean?,
    onClick: () -> Unit,
    onLongClick: () -> Unit,
    onToggle: (() -> Unit)? = null,
) {
    Row(
        Modifier
            .fillMaxWidth()
            .combinedClickable(onClick = onClick, onLongClick = onLongClick)
            .padding(vertical = 9.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(Modifier.width(32.dp), contentAlignment = Alignment.Center) {
            if (checked != null) {
                Checkbox(
                    checked = checked,
                    onCheckedChange = if (onToggle == null) null else { _ -> onToggle?.invoke() },
                    modifier = Modifier.size(22.dp),
                )
            }
        }
        Column(Modifier.weight(1f).padding(end = 4.dp)) {
            Text(
                name,
                fontSize = 14.sp,
                color = PaneText,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
            Text(
                subtitle,
                fontSize = 10.sp,
                color = PaneSub,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
                modifier = Modifier.padding(top = 2.dp),
            )
        }
        Surface(shape = RoundedCornerShape(10.dp), color = PaneChip, modifier = Modifier.size(36.dp)) {
            Box(contentAlignment = Alignment.Center) {
                Icon(
                    if (isDir) Icons.Outlined.Folder else Icons.Outlined.InsertDriveFile,
                    null,
                    tint = PaneAccent,
                    modifier = Modifier.size(20.dp),
                )
            }
        }
    }
}

@Composable
private fun PaneMenuDialog(
    targets: List<PaneTarget>,
    onDismiss: () -> Unit,
    onCopy: () -> Unit,
    onCut: () -> Unit,
    onRename: () -> Unit,
    onDelete: () -> Unit,
    onPermissions: () -> Unit,
    onDetails: () -> Unit,
) {
    val target = targets.first()
    val single = targets.size == 1
    Dialog(onDismissRequest = onDismiss) {
        Surface(shape = RoundedCornerShape(28.dp), color = Color.White, shadowElevation = 8.dp) {
            Column(
                Modifier.fillMaxWidth().padding(horizontal = 18.dp, vertical = 22.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                Text(
                    if (single) target.name else stringResource(R.string.pane_selected_count, targets.size),
                    fontSize = 18.sp,
                    fontWeight = FontWeight.Medium,
                    color = PaneText,
                    textAlign = TextAlign.Center,
                    maxLines = 3,
                    overflow = TextOverflow.Ellipsis,
                )
                Spacer(Modifier.height(18.dp))
                val left = target.side == Side.REMOTE
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    MenuButton(
                        stringResource(if (left) R.string.pane_menu_copy_left else R.string.pane_menu_copy_right),
                        onCopy,
                        Modifier.weight(1f),
                    )
                    MenuButton(
                        stringResource(if (left) R.string.pane_menu_cut_left else R.string.pane_menu_cut_right),
                        onCut,
                        Modifier.weight(1f),
                    )
                }
                if (single) {
                    Spacer(Modifier.height(10.dp))
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                        MenuButton(stringResource(R.string.pane_rename), onRename, Modifier.weight(1f))
                        MenuButton(stringResource(R.string.pane_delete), onDelete, Modifier.weight(1f))
                    }
                    Spacer(Modifier.height(10.dp))
                    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                        MenuButton(stringResource(R.string.pane_permissions), onPermissions, Modifier.weight(1f))
                        MenuButton(stringResource(R.string.pane_details), onDetails, Modifier.weight(1f))
                    }
                } else {
                    Spacer(Modifier.height(10.dp))
                    Row(Modifier.fillMaxWidth()) {
                        MenuButton(stringResource(R.string.pane_delete), onDelete, Modifier.weight(1f))
                    }
                }
            }
        }
    }
}

@Composable
private fun MenuButton(label: String, onClick: () -> Unit, modifier: Modifier = Modifier) {
    OutlinedButton(
        onClick = onClick,
        modifier = modifier.height(52.dp),
        shape = RoundedCornerShape(13.dp),
        border = BorderStroke(1.dp, PaneOutline),
        contentPadding = PaddingValues(horizontal = 6.dp),
    ) {
        Text(label, fontSize = 15.sp, color = PaneText, maxLines = 1)
    }
}

@Composable
private fun PermRow(label: String, checked: Boolean, enabled: Boolean, onChange: (Boolean) -> Unit) {
    Row(
        Modifier.fillMaxWidth().padding(vertical = 2.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Checkbox(
            checked = checked,
            onCheckedChange = if (enabled) onChange else null,
            enabled = enabled,
        )
        Spacer(Modifier.width(8.dp))
        Text(label, fontSize = 15.sp, color = PaneText)
    }
}

@Composable
private fun PermissionsDialog(
    target: PaneTarget,
    version: Int,
    onDismiss: () -> Unit,
    onChanged: () -> Unit,
) {
    val ctx = LocalContext.current
    // 读一下 version，权限修改后触发重组
    val v = version
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.pane_permissions)) },
        text = {
            Column {
                Text(target.name, fontSize = 13.sp, color = PaneSub, maxLines = 2, overflow = TextOverflow.Ellipsis)
                Spacer(Modifier.height(8.dp))
                val f = target.localFile
                if (target.side == Side.LOCAL && f != null && v >= 0) {
                    fun attempt(want: Boolean, op: () -> Boolean) {
                        if (!op()) {
                            Toast.makeText(ctx, R.string.pane_perm_denied, Toast.LENGTH_SHORT).show()
                        } else {
                            onChanged()
                        }
                    }
                    PermRow(stringResource(R.string.pane_perm_read), f.canRead(), true) { want ->
                        attempt(want) { f.setReadable(want, true) }
                    }
                    PermRow(stringResource(R.string.pane_perm_write), f.canWrite(), true) { want ->
                        attempt(want) { f.setWritable(want, true) }
                    }
                    PermRow(stringResource(R.string.pane_perm_exec), f.canExecute(), true) { want ->
                        attempt(want) { f.setExecutable(want, true) }
                    }
                    Spacer(Modifier.height(6.dp))
                    Text(stringResource(R.string.pane_perm_local_note), fontSize = 12.sp, color = PaneSub)
                } else {
                    PermRow(stringResource(R.string.pane_perm_read), true, false) {}
                    PermRow(stringResource(R.string.pane_perm_write), !target.readonly, false) {}
                    PermRow(stringResource(R.string.pane_perm_hidden), target.hidden, false) {}
                    Spacer(Modifier.height(6.dp))
                    Text(stringResource(R.string.pane_perm_remote_note), fontSize = 12.sp, color = PaneSub)
                }
            }
        },
        confirmButton = {
            TextButton(onClick = onDismiss) { Text(stringResource(R.string.pane_ok)) }
        },
    )
}

@Composable
private fun DetailsDialog(target: PaneTarget, path: String, onDismiss: () -> Unit) {
    val ctx = LocalContext.current
    val type = if (target.dir) ctx.getString(R.string.pane_type_folder) else ctx.getString(R.string.pane_type_file)
    val perms = if (target.side == Side.LOCAL && target.localFile != null) {
        val f = target.localFile
        buildString {
            append(if (f.canRead()) "R" else "-")
            append(if (f.canWrite()) "W" else "-")
            append(if (f.canExecute()) "X" else "-")
        }
    } else {
        val ro = if (target.readonly) ctx.getString(R.string.pane_readonly) else ctx.getString(R.string.pane_writable)
        val hd = if (target.hidden) ctx.getString(R.string.pane_hidden) else ctx.getString(R.string.pane_visible)
        "$ro · $hd"
    }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(R.string.pane_details)) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(target.name, fontSize = 15.sp, fontWeight = FontWeight.Medium, color = PaneText)
                DetailLine(stringResource(R.string.pane_detail_path), path)
                DetailLine(stringResource(R.string.pane_detail_type), type)
                DetailLine(stringResource(R.string.pane_detail_size), if (target.dir) "—" else paneSize(target.size))
                DetailLine(stringResource(R.string.pane_detail_time), fmtTime(target.mtime))
                DetailLine(stringResource(R.string.pane_detail_perm), perms)
            }
        },
        confirmButton = {
            TextButton(onClick = onDismiss) { Text(stringResource(R.string.pane_ok)) }
        },
    )
}

@Composable
private fun DetailLine(label: String, value: String) {
    Column {
        Text(label, fontSize = 11.sp, color = PaneSub)
        Text(value, fontSize = 14.sp, color = PaneText)
    }
}

/**
 * 盘符层的快捷入口：找到对面第一个盘下的第一个用户目录，再看它里面有哪些常用文件夹
 * （中文系统叫「下载/桌面/图片」，英文系统叫 Downloads/Desktop/Pictures，两种都试）。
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

// ───────────────────────────── 本地存储与权限 ─────────────────────────────

@RequiresApi(Build.VERSION_CODES.R)
private fun hasAllFilesAccessR(): Boolean = Environment.isExternalStorageManager()

private fun hasAllFilesAccess(ctx: Context): Boolean {
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) return hasAllFilesAccessR()
    return ContextCompat.checkSelfPermission(ctx, Manifest.permission.READ_EXTERNAL_STORAGE) ==
        PackageManager.PERMISSION_GRANTED
}

@RequiresApi(Build.VERSION_CODES.R)
private fun openAllFilesSettingsR(ctx: Context): Boolean {
    val uri = Uri.parse("package:${ctx.packageName}")
    val intent = Intent(Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION, uri)
    return try {
        ctx.startActivity(intent)
        true
    } catch (e: Exception) {
        Trace.log("pane", "打开本应用的所有文件权限页失败，改开列表页", e)
        try {
            ctx.startActivity(Intent(Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION))
            true
        } catch (e2: Exception) {
            Trace.log("pane", "打开所有文件访问权限设置失败", e2)
            false
        }
    }
}

private fun sameFile(a: File, b: File): Boolean =
    runCatching { a.canonicalPath == b.canonicalPath }.getOrDefault(a.absolutePath == b.absolutePath)

private fun underRoot(root: File, target: File): Boolean =
    runCatching {
        val r = root.canonicalPath.trimEnd('/')
        val t = target.canonicalPath
        t == r || t.startsWith("$r/")
    }.getOrDefault(false)

private fun listLocal(dir: File): List<LocalItem> {
    val files = dir.listFiles() ?: return emptyList()
    return files.map { f ->
        val isDir = f.isDirectory
        LocalItem(f, f.name, isDir, if (isDir) 0L else f.length(), f.lastModified())
    }
}

private fun localDisplay(root: File, dir: File): String {
    val r = root.absolutePath.trimEnd('/')
    val p = dir.absolutePath
    return when {
        p == r -> "/sdcard"
        p.startsWith("$r/") -> "/sdcard/" + p.removePrefix("$r/")
        else -> p
    }
}

private fun resolveLocalPath(root: File, input: String): File? {
    val s = input.trim()
    if (s.isEmpty()) return null
    val rootPath = root.absolutePath.trimEnd('/')
    val candidate = when {
        s == "/sdcard" || s == "sdcard" -> root
        s.startsWith("/sdcard/") -> File(root, s.removePrefix("/sdcard/").trimStart('/'))
        s == rootPath || s.startsWith("$rootPath/") -> File(s)
        s.startsWith("/") -> return null
        else -> File(root, s.trimStart('/'))
    }
    val canon = runCatching { candidate.canonicalFile }.getOrNull() ?: return null
    return canon.takeIf { it.isDirectory && underRoot(root, it) }
}

// ───────────────────────────── 传输 / 磁盘操作 ─────────────────────────────

/** 暂停 / 继续（不占着就一条命令，后端立刻回） */
private fun stallCmd(session: RemoteSession, pause: Boolean) {
    session.diskCall(JSONObject().put("cmd", "paneStall").put("pause", pause))
}

/** 取消这次的复制 */
private fun stopCmd(session: RemoteSession) {
    session.diskCall(JSONObject().put("cmd", "paneStop"))
}

private fun ensureRemoteDir(session: RemoteSession, path: List<String>) {
    val r = session.diskCall(
        JSONObject().put("cmd", "diskMkdir").put("path", path.joinToString("/")),
    ) ?: error("没有连着")
    if (r.has("err")) {
        val msg = errText(r)
        if (!msg.contains("Exists", ignoreCase = true) && !msg.contains("存在")) error(msg)
    }
}

private fun remoteMkdir(session: RemoteSession, path: List<String>) {
    ensureRemoteDir(session, path)
}

private fun putLocalFile(session: RemoteSession, file: File, remoteDir: List<String>): Long {
    val cmd = JSONObject()
        .put("cmd", "diskPut")
        .put("path", (remoteDir + file.name).joinToString("/"))
        .put("src", file.absolutePath)
    val r = session.diskCall(cmd) ?: error("没有连着")
    val ok = r.optJSONObject("ok") ?: error(errText(r))
    if (ok.optBoolean("cancelled")) throw PaneCancelled()
    return ok.optLong("bytes")
}

private fun putLocalTree(
    session: RemoteSession,
    file: File,
    remoteDir: List<String>,
    stopped: () -> Boolean,
): Int {
    if (stopped()) throw PaneCancelled()
    if (file.isDirectory) {
        val target = remoteDir + file.name
        ensureRemoteDir(session, target)
        var n = 0
        val children = file.listFiles()?.sortedBy { it.name }.orEmpty()
        for (c in children) {
            if (stopped()) throw PaneCancelled()
            n += putLocalTree(session, c, target, stopped)
        }
        return n
    }
    putLocalFile(session, file, remoteDir)
    return 1
}

private fun getRemoteFile(
    session: RemoteSession,
    remoteParent: List<String>,
    name: String,
    localDir: File,
): Int {
    val tmp = File(localDir, ".airhand-tmp-${System.nanoTime()}")
    val dest = File(localDir, name)
    try {
        val cmd = JSONObject()
            .put("cmd", "diskGet")
            .put("path", (remoteParent + name).joinToString("/"))
            .put("dest", tmp.absolutePath)
        val r = session.diskCall(cmd) ?: error("没有连着")
        val ok = r.optJSONObject("ok") ?: error(errText(r))
        if (ok.optBoolean("cancelled")) throw PaneCancelled()
        if (!tmp.exists()) error("没有下载到文件")
        if (dest.exists()) {
            if (dest.isDirectory) error("已有同名文件夹")
            if (!dest.delete()) error("无法覆盖 ${dest.name}")
        }
        if (!tmp.renameTo(dest)) {
            tmp.copyTo(dest, overwrite = true)
        }
        return 1
    } finally {
        if (tmp.exists()) tmp.delete()
    }
}

private fun getRemoteTree(
    session: RemoteSession,
    remoteParent: List<String>,
    item: DiskItem,
    localDir: File,
    stopped: () -> Boolean,
): Int {
    if (stopped()) throw PaneCancelled()
    if (!item.dir) return getRemoteFile(session, remoteParent, item.name, localDir)
    val targetLocal = File(localDir, item.name)
    if (targetLocal.exists() && !targetLocal.isDirectory) error("已有同名文件")
    if (!targetLocal.exists() && !targetLocal.mkdirs()) error("无法创建文件夹 ${item.name}")
    val remoteDir = remoteParent + item.name
    val children = listDir(session, remoteDir).first
    var n = 0
    for (c in children) {
        if (stopped()) throw PaneCancelled()
        n += getRemoteTree(session, remoteDir, c, targetLocal, stopped)
    }
    return n
}

private fun remoteRemove(session: RemoteSession, path: List<String>, dir: Boolean) {
    val r = session.diskCall(
        JSONObject()
            .put("cmd", "diskRemove")
            .put("path", path.joinToString("/"))
            .put("dir", dir),
    ) ?: error("没有连着")
    if (r.has("err")) error(errText(r))
}

private fun deleteRemoteTree(session: RemoteSession, path: List<String>, dir: Boolean) {
    if (dir) {
        val children = listDir(session, path).first
        for (c in children) deleteRemoteTree(session, path + c.name, c.dir)
    }
    remoteRemove(session, path, dir)
}

// ───────────────────────────── 展示辅助 ─────────────────────────────

private fun rowSubtitle(dir: Boolean, mtime: Long, size: Long, ctx: Context): String {
    val t = fmtTime(mtime)
    if (dir) return t
    val s = paneSize(size)
    return if (t == "—") s else "$t · $s"
}

private fun fmtTime(ms: Long): String {
    if (ms <= 0) return "—"
    return SimpleDateFormat("yyyy-MM-dd HH:mm:ss", Locale.getDefault()).format(Date(ms))
}

/** 大小给人看的（这一页用的小号） */
private fun paneSize(n: Long): String = when {
    n >= 1L shl 30 -> String.format("%.1f GB", n / 1073741824.0)
    n >= 1L shl 20 -> String.format("%.1f MB", n / 1048576.0)
    n >= 1L shl 10 -> String.format("%.0f KB", n / 1024.0)
    else -> "$n B"
}