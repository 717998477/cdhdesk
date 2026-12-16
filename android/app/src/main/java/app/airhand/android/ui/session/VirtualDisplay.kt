package app.airhand.android.ui.session

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import app.airhand.android.R
import app.airhand.android.controller.RemoteSession
import app.airhand.android.core.ExtensionResolution
import app.airhand.android.ui.screenResolution

@Composable
internal fun VirtualDisplayRow(session: RemoteSession, display: RemoteSession.VirtualDisplay) {
    var open by remember { mutableStateOf(false) }
    val title = stringResource(R.string.virtual_title)
    val current = if (display.width == 0) "" else "${display.width} × ${display.height}" +
        (if (display.actualScale > 0) " · ${display.actualScale}%" else "") + "\n"
    val hint = current + stringResource(when (display.state) {
        "prepared" -> R.string.virtual_prepared
        "applying" -> R.string.virtual_applying
        "ready" -> R.string.virtual_ready
        "shared" -> R.string.virtual_shared
        "deferred" -> R.string.virtual_deferred
        "scaleFailed" -> R.string.virtual_scale_failed
        else -> R.string.virtual_failed
    })
    MenuRow(title, hint) { open = true }
    if (!open) return
    val screen = screenResolution()
    val primary = stringResource(R.string.virtual_primary)
    val sizes = screen.presets()
    val choices = listOf(primary, "${stringResource(R.string.virtual_follow)} · ${screen.width} × ${screen.height}",
        stringResource(R.string.extension_custom)) + sizes.map { "${it.width} × ${it.height}" }
    val scales = listOf(0, 1, 100, 125, 150, 175, 200)
    val labels = listOf(primary, stringResource(R.string.virtual_recommended)) + scales.drop(2).map { "$it%" }
    var mode by remember(display.size) { mutableStateOf(if (display.size.follow) 1 else if (display.size.valid) 2 else 0) }
    val initial = display.size.takeIf { it.valid } ?: screen
    var width by remember(display.size) { mutableStateOf(initial.width.toString()) }
    var height by remember(display.size) { mutableStateOf(initial.height.toString()) }
    var scale by remember(display.scale) { mutableStateOf(display.scale) }
    var error by remember { mutableStateOf(false) }
    AlertDialog(
        onDismissRequest = { open = false },
        title = { Text(title) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                Text(hint, style = MaterialTheme.typography.bodySmall)
                if (session.extension == null) {
                    Text(stringResource(R.string.virtual_resolution))
                    Choice(choices, mode) { index ->
                        error = false
                        mode = index.coerceAtMost(2)
                        sizes.getOrNull(index - 3)?.let {
                            width = it.width.toString()
                            height = it.height.toString()
                        }
                    }
                    if (mode == 2) Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        for (wide in listOf(true, false)) {
                            OutlinedTextField(
                                value = if (wide) width else height,
                                onValueChange = { next ->
                                    if (next.length <= 5 && next.all(Char::isDigit)) {
                                        if (wide) width = next else height = next
                                        error = false
                                    }
                                },
                                modifier = Modifier.weight(1f),
                                label = { Text(stringResource(if (wide) R.string.extension_width else R.string.extension_height)) },
                                keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                                singleLine = true, isError = error,
                            )
                        }
                    }
                    if (error) Text(stringResource(R.string.extension_invalid), color = MaterialTheme.colorScheme.error)
                }
                Text(stringResource(R.string.virtual_scale))
                Choice(labels, scales.indexOf(scale).coerceAtLeast(0)) { scale = scales[it] }
            }
        },
        confirmButton = {
            TextButton(enabled = display.editable, onClick = {
                val size = when (mode) {
                    0 -> ExtensionResolution(0, 0)
                    1 -> screen.copy(follow = true)
                    else -> ExtensionResolution(width.toIntOrNull() ?: 0, height.toIntOrNull() ?: 0)
                }
                if (mode != 0 && !size.valid) error = true else {
                    session.configureVirtualDisplay(size, scale)
                    open = false
                }
            }) { Text(stringResource(R.string.virtual_apply)) }
        },
        dismissButton = { TextButton(onClick = { open = false }) { Text(stringResource(R.string.cancel)) } },
    )
}

@Composable
private fun Choice(labels: List<String>, selected: Int, select: (Int) -> Unit) {
    var expanded by remember { mutableStateOf(false) }
    Box {
        OutlinedButton(onClick = { expanded = true }, modifier = Modifier.fillMaxWidth()) { Text(labels[selected]) }
        DropdownMenu(expanded, onDismissRequest = { expanded = false }) {
            labels.forEachIndexed { index, text ->
                DropdownMenuItem(text = { Text(text) }, onClick = { expanded = false; select(index) })
            }
        }
    }
}
