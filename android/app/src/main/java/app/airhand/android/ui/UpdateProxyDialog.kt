package app.airhand.android.ui

import androidx.compose.foundation.layout.Column
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.KeyboardType
import app.airhand.android.AirhandApp
import app.airhand.android.R
import app.airhand.android.core.UpdateProxy

@Composable
internal fun updateProxyName(prefix: String): String = when (prefix) {
    "" -> stringResource(R.string.update_proxy_direct)
    UpdateProxy.GH_PROXY -> "GH-Proxy"
    else -> stringResource(R.string.update_proxy_custom)
}

/** 手机、平板和电视共用。选自定义时先编辑，通过校验、保存后才切换。 */
@Composable
internal fun UpdateProxyDialog(current: String, onDismiss: () -> Unit) {
    var editing by remember { mutableStateOf(false) }
    val selected = current.takeIf { it.isEmpty() || it == UpdateProxy.GH_PROXY }
    fun save(prefix: String) {
        onDismiss()
        AirhandApp.instance.updateSettings { it.copy(updateProxy = prefix) }
    }
    if (editing) {
        val format = stringResource(R.string.update_proxy_format)
        EditTextDialog(
            title = stringResource(R.string.update_proxy_custom),
            initial = if (selected == null) current else "",
            label = stringResource(R.string.update_proxy_label),
            placeholder = "https://proxy.example.com/",
            supporting = format,
            keyboardType = KeyboardType.Uri,
            validate = { if (UpdateProxy.normalize(it).isNullOrEmpty()) format else null },
            onDismiss = { editing = false },
            onSave = { UpdateProxy.normalize(it)?.takeIf(String::isNotEmpty)?.let(::save) },
        )
        return
    }
    ChoiceDialog(
        title = stringResource(R.string.update_proxy),
        options = listOf("", UpdateProxy.GH_PROXY, null),
        selected = selected,
        label = { prefix ->
            Column {
                Text(if (prefix == null) stringResource(R.string.update_proxy_custom) else updateProxyName(prefix))
                val detail = when (prefix) {
                    UpdateProxy.GH_PROXY -> "${UpdateProxy.GH_PROXY}\n${stringResource(R.string.update_proxy_hint)}"
                    null -> if (selected == null) current else stringResource(R.string.update_proxy_label)
                    else -> null
                }
                if (detail != null) Text(detail, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.onSurfaceVariant)
            }
        },
        onDismiss = onDismiss,
        onSelect = { if (it == null) editing = true else save(it) },
    )
}
