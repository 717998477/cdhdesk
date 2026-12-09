package app.airhand.android.ui.phone

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.airhand.android.AirhandApp
import app.airhand.android.core.AccountApi
import app.airhand.android.core.Code
import app.airhand.android.data.AccountDevice
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/**
 * 账号（同账号的设备互相看得见）：没登录时是登录 / 注册表单，登录后是同账号的设备列表，点一下直接连。
 * 接口见 core/AccountApi.kt；不登录照样能输控制码。
 */
@Composable
fun AccountCard(modifier: Modifier = Modifier, onConnect: (String, String?) -> Unit) {
    val app = AirhandApp.instance
    val scope = rememberCoroutineScope()
    val account by app.account.flow.collectAsState()
    val devices by app.account.devices.collectAsState()

    var user by remember { mutableStateOf("") }
    var password by remember { mutableStateOf("") }
    var url by remember { mutableStateOf(account.url) }
    var editingUrl by remember { mutableStateOf(false) }
    var signingUp by remember { mutableStateOf(false) }
    var busy by remember { mutableStateOf(false) }
    var problem by remember { mutableStateOf<String?>(null) }
    /** 正在等哪一台把共享打开（点一下那一行之后） */
    var waking by remember { mutableStateOf<String?>(null) }
    /** 正在改名的设备（null = 没在改） */
    var renaming by remember { mutableStateOf<AccountDevice?>(null) }
    /** 正在确认删除的设备（null = 没在删） */
    var deleting by remember { mutableStateOf<AccountDevice?>(null) }
    /** 账号设置（改用户名 / 改密码）开着吗 */
    var profile by remember { mutableStateOf(false) }

    /**
     * 点一下同账号的一台：
     * * 它开着共享 → 直接连；
     * * 没开（比如另一台手机）→ 请它打开共享（对方会弹出系统的"开始共享"确认），这边等它开好再连。
     */
    fun tap(d: AccountDevice) {
        val token = account.token ?: return
        if (!d.online || waking != null) return
        val ready = Code.parse(d.code)
        if (d.hosting && ready != null) {
            // 同账号：带着对方报上来的配对码连，对方直接放行（不用再让人输配对码）
            onConnect(ready, d.pairing.takeIf { it.isNotBlank() })
            return
        }
        scope.launch {
            waking = d.id
            problem = null
            runCatching { AccountApi.wake(account.url, token, d.id) }
                .onSuccess { app.account.setDevices(it) }
                .onFailure { problem = it.message; waking = null; return@launch }
            // 等它开好（最多 40 秒；对方要点一下系统那个确认框）
            val until = System.currentTimeMillis() + 40_000
            while (System.currentTimeMillis() < until) {
                delay(2_000)
                val list = runCatching { AccountApi.devices(account.url, token) }.getOrNull() ?: continue
                app.account.setDevices(list)
                val now = list.firstOrNull { it.id == d.id }
                val code = now?.takeIf { it.hosting }?.let { Code.parse(it.code) }
                if (code != null) {
                    waking = null
                    onConnect(code, now?.pairing?.takeIf { it.isNotBlank() })
                    return@launch
                }
            }
            waking = null
            problem = "对方没有打开共享（要那台手机上点一下系统的\"开始共享\"确认）"
        }
    }

    // 登录之后（包括换服务器的重新登录）拉一次列表
    LaunchedEffect(account.token) {
        val token = account.token ?: return@LaunchedEffect
        runCatching { AccountApi.devices(account.url, token) }
            .onSuccess { app.account.setDevices(it) }
            .onFailure { problem = it.message }
    }

    fun submit() {
        if (busy) return
        scope.launch {
            busy = true
            problem = null
            try {
                val (token, name) = AccountApi.signIn(url.trim().ifBlank { account.url }, user.trim(), password, signingUp)
                app.account.setUrl(url.trim().ifBlank { account.url })
                app.account.signedIn(token, name)
                password = ""
                app.account.setDevices(AccountApi.devices(url.trim().ifBlank { account.url }, token))
            } catch (e: Exception) {
                problem = e.message ?: "出错了"
            } finally {
                busy = false
            }
        }
    }

    Card(
        modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp),
        shape = RoundedCornerShape(24.dp),
        colors = CardDefaults.cardColors(containerColor = MaterialTheme.colorScheme.surfaceContainer),
    ) {
        Column(Modifier.padding(20.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text("账号", style = MaterialTheme.typography.titleMedium, modifier = Modifier.weight(1f))
                if (account.signedIn) {
                    Text(
                        account.username ?: "",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    Spacer(Modifier.width(4.dp))
                    TextButton(onClick = { profile = true }, modifier = Modifier.height(32.dp)) {
                        Text("账号设置", style = MaterialTheme.typography.labelSmall)
                    }
                }
            }
            Spacer(Modifier.height(4.dp))
            Text(
                if (account.signedIn) "同账号的设备，点一下就连" else "登录后，同账号的电脑和手机互相看得见",
                style = MaterialTheme.typography.bodyMedium,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
            Spacer(Modifier.height(12.dp))

            if (!account.signedIn) {
                OutlinedTextField(
                    value = user,
                    onValueChange = { user = it },
                    label = { Text("用户名") },
                    singleLine = true,
                    modifier = Modifier.fillMaxWidth(),
                )
                Spacer(Modifier.height(8.dp))
                OutlinedTextField(
                    value = password,
                    onValueChange = { password = it },
                    label = { Text("密码") },
                    singleLine = true,
                    visualTransformation = PasswordVisualTransformation(),
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password),
                    modifier = Modifier.fillMaxWidth(),
                )
                Spacer(Modifier.height(10.dp))
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                    OutlinedButton(
                        onClick = { submit() },
                        enabled = !busy && user.isNotBlank() && password.isNotEmpty(),
                        modifier = Modifier.weight(1f),
                    ) {
                        if (busy) CircularProgressIndicator(Modifier.size(16.dp), strokeWidth = 2.dp)
                        else Text(if (signingUp) "注册" else "登录")
                    }
                    TextButton(onClick = { signingUp = !signingUp; problem = null }) {
                        Text(if (signingUp) "去登录" else "注册一个")
                    }
                }
            } else {
                if (devices.isEmpty()) {
                    Text(
                        "同账号还没有别的设备登录过。在另一台电脑上登录同一个账号，它就会出现在这里。",
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                } else {
                    devices.forEach { d ->
                        AccountDeviceRow(
                            d = d,
                            waiting = waking == d.id,
                            onOpen = { tap(d) },
                            onRename = { renaming = d },
                            onDelete = { deleting = d },
                        )
                    }
                }
                Spacer(Modifier.height(6.dp))
                TextButton(
                    onClick = {
                        scope.launch {
                            runCatching { AccountApi.devices(account.url, account.token!!) }
                                .onSuccess { app.account.setDevices(it) }
                                .onFailure { problem = it.message }
                        }
                    },
                ) { Text("刷新") }
                TextButton(onClick = { app.account.signOut() }) { Text("退出登录") }
            }

            renaming?.let { d ->
                var text by remember(d.id) { mutableStateOf(d.name) }
                androidx.compose.material3.AlertDialog(
                    onDismissRequest = { renaming = null },
                    title = { Text("给这台设备改个名字") },
                    text = {
                        OutlinedTextField(
                            value = text,
                            onValueChange = { text = it },
                            singleLine = true,
                            label = { Text("名字（留空恢复默认）") },
                        )
                    },
                    confirmButton = {
                        TextButton(onClick = {
                            val token = account.token
                            renaming = null
                            if (token != null) {
                                scope.launch {
                                    runCatching { AccountApi.rename(account.url, token, d.id, text.trim()) }
                                        .onSuccess { app.account.setDevices(it) }
                                        .onFailure { problem = it.message }
                                }
                            }
                        }) { Text("保存") }
                    },
                    dismissButton = { TextButton(onClick = { renaming = null }) { Text("取消") } },
                )
            }

            deleting?.let { d ->
                androidx.compose.material3.AlertDialog(
                    onDismissRequest = { deleting = null },
                    title = { Text("从列表里删掉这台设备？") },
                    text = { Text("它下次心跳还会回来（除非那台也退出登录）。") },
                    confirmButton = {
                        TextButton(onClick = {
                            val token = account.token
                            deleting = null
                            if (token != null) {
                                scope.launch {
                                    runCatching { AccountApi.forget(account.url, token, d.id) }
                                        .onSuccess { app.account.setDevices(it) }
                                        .onFailure { problem = it.message }
                                }
                            }
                        }) { Text("删除") }
                    },
                    dismissButton = { TextButton(onClick = { deleting = null }) { Text("取消") } },
                )
            }

            if (profile) {
                var name by remember { mutableStateOf("") }
                var now by remember { mutableStateOf("") }
                var next by remember { mutableStateOf("") }
                androidx.compose.material3.AlertDialog(
                    onDismissRequest = { profile = false },
                    title = { Text("账号设置") },
                    text = {
                        Column {
                            OutlinedTextField(
                                value = name,
                                onValueChange = { name = it },
                                singleLine = true,
                                label = { Text("新用户名（留空不改）") },
                                modifier = Modifier.fillMaxWidth(),
                            )
                            Spacer(Modifier.height(8.dp))
                            OutlinedTextField(
                                value = now,
                                onValueChange = { now = it },
                                singleLine = true,
                                label = { Text("现在密码") },
                                visualTransformation = PasswordVisualTransformation(),
                                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password),
                                modifier = Modifier.fillMaxWidth(),
                            )
                            Spacer(Modifier.height(8.dp))
                            OutlinedTextField(
                                value = next,
                                onValueChange = { next = it },
                                singleLine = true,
                                label = { Text("新密码（留空不改）") },
                                visualTransformation = PasswordVisualTransformation(),
                                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password),
                                modifier = Modifier.fillMaxWidth(),
                            )
                        }
                    },
                    confirmButton = {
                        TextButton(onClick = {
                            val token = account.token ?: return@TextButton
                            if (busy) return@TextButton
                            if (next.isNotEmpty() && now.isEmpty()) {
                                problem = "要改密码得先填现在的密码"
                                return@TextButton
                            }
                            profile = false
                            scope.launch {
                                busy = true
                                problem = null
                                try {
                                    if (name.isNotBlank()) {
                                        val fresh = AccountApi.renameAccount(account.url, token, name.trim())
                                        app.account.signedIn(token, fresh)
                                    }
                                    if (next.isNotEmpty()) {
                                        AccountApi.changePassword(account.url, token, now, next)
                                    }
                                } catch (e: Exception) {
                                    problem = e.message ?: "出错了"
                                } finally {
                                    busy = false
                                }
                            }
                        }) { Text("保存") }
                    },
                    dismissButton = { TextButton(onClick = { profile = false }) { Text("取消") } },
                )
            }

            problem?.let {
                Spacer(Modifier.height(6.dp))
                Text(it, color = MaterialTheme.colorScheme.error, style = MaterialTheme.typography.bodySmall)
            }

            Spacer(Modifier.height(4.dp))
            Row(verticalAlignment = Alignment.CenterVertically) {
                Text(
                    "账号服务器",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                Spacer(Modifier.width(8.dp))
                if (editingUrl) {
                    OutlinedTextField(
                        value = url,
                        onValueChange = { url = it },
                        singleLine = true,
                        modifier = Modifier.weight(1f),
                    )
                    TextButton(onClick = {
                        app.account.setUrl(url)
                        editingUrl = false
                        problem = null
                    }) { Text("保存") }
                } else {
                    Text(
                        account.url,
                        style = MaterialTheme.typography.bodySmall,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f),
                    )
                    TextButton(onClick = { url = account.url; editingUrl = true }) { Text("改") }
                }
            }
        }
    }
}

/** 一台同账号的设备：名字、控制码、在不在线；连着就跳过去 */
@Composable
private fun AccountDeviceRow(
    d: AccountDevice,
    waiting: Boolean,
    onOpen: () -> Unit,
    onRename: () -> Unit,
    onDelete: () -> Unit,
) {
    Row(
        Modifier
            .fillMaxWidth()
            .padding(vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(
            Modifier
                .clickable(enabled = d.online, onClick = onOpen)
                .size(8.dp)
                .background(
                    if (d.online) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.outline,
                    CircleShape,
                ),
        )
        Spacer(Modifier.width(10.dp))
        Column(
            Modifier
                .weight(1f)
                .clickable(enabled = d.online, onClick = onOpen),
        ) {
            Text(d.name.ifBlank { Code.format(Code.parse(d.code) ?: "000000") }, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Text(
                when {
                    !d.online -> "离线"
                    waiting -> "正在请对方打开共享…"
                    d.hosting && Code.parse(d.code) != null -> "${Code.format(Code.parse(d.code) ?: "")} · 在线，点一下连"
                    else -> "在线，点一下请对方打开共享"
                },
                style = MaterialTheme.typography.bodySmall,
                color = MaterialTheme.colorScheme.onSurfaceVariant,
            )
        }
        TextButton(onClick = onRename, modifier = Modifier.height(32.dp)) {
            Text("改名", style = MaterialTheme.typography.labelSmall)
        }
        TextButton(onClick = onDelete, modifier = Modifier.height(32.dp)) {
            Text("删除", style = MaterialTheme.typography.labelSmall)
        }
    }
}
