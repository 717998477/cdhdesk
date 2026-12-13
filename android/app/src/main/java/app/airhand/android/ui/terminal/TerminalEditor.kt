package app.airhand.android.ui.terminal

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.History
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import app.airhand.android.R
import app.airhand.android.controller.TerminalCommands
import app.airhand.android.controller.TerminalSession
import app.airhand.android.ui.theme.Mono

/** 草稿、确认和历史都不进 SavedState，也不会跨终端复用。回车只在本机换行。 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
internal fun TerminalEditor(
    commands: TerminalCommands,
    field: TextFieldValue,
    change: (TextFieldValue) -> Unit,
    compact: Boolean,
    onClose: () -> Unit,
    onSend: (String, Boolean) -> Unit,
) {
    val focus = remember { FocusRequester() }
    val ime = LocalSoftwareKeyboardController.current
    var history by remember { mutableStateOf(false) }
    fun atEnd(s: String) = TextFieldValue(s, TextRange(s.length))
    LaunchedEffect(history) {
        if (!history) {
            focus.requestFocus()
            ime?.show()
        }
    }
    Column(Modifier.fillMaxWidth().background(terminalBar).padding(horizontal = 8.dp)) {
        if (field.text.isNotBlank() && !compact) {
            Row(Modifier.horizontalScroll(rememberScrollState())) {
                commands.suggestions(field.text).filterNot { it == field.text }.take(4).forEach { suggestion ->
                    TextButton(onClick = { change(atEnd(suggestion)) }) {
                        Text(suggestion.take(56), fontFamily = Mono, maxLines = 1)
                    }
                }
            }
        }
        Row(verticalAlignment = Alignment.CenterVertically) {
            OutlinedTextField(
                value = field,
                onValueChange = change,
                modifier = Modifier.weight(1f).focusRequester(focus),
                maxLines = if (compact) 2 else 4,
                textStyle = MaterialTheme.typography.bodyMedium.copy(fontFamily = Mono),
                label = { Text(stringResource(R.string.terminal_draft), maxLines = 1) },
                keyboardOptions = KeyboardOptions(autoCorrectEnabled = false),
            )
            if (compact) EditorActions(field, onClose, { history = true }, onSend, compact = true)
        }
        if (!compact) EditorActions(field, onClose, { history = true }, onSend)
    }
    if (history) {
        ModalBottomSheet(
            onDismissRequest = { history = false },
            sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
        ) {
            val items = commands.suggestions()
            Column(Modifier.fillMaxWidth().padding(horizontal = 20.dp).padding(bottom = 16.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(stringResource(R.string.terminal_history), Modifier.weight(1f), style = MaterialTheme.typography.titleMedium)
                    TextButton(enabled = items.isNotEmpty(), onClick = { commands.clearHistory(); history = false }) {
                        Text(stringResource(R.string.clear))
                    }
                }
                Text(stringResource(R.string.terminal_history_hint), style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant)
                if (items.isEmpty()) Text(stringResource(R.string.terminal_history_empty), Modifier.padding(vertical = 20.dp))
                LazyColumn {
                    items(items) { item ->
                        Text(item, Modifier.fillMaxWidth().clickable { change(atEnd(item)); history = false }.padding(vertical = 14.dp),
                            fontFamily = Mono, maxLines = 3, overflow = TextOverflow.Ellipsis)
                    }
                }
            }
        }
    }
}

@Composable
private fun EditorActions(
    field: TextFieldValue,
    onClose: () -> Unit,
    onHistory: () -> Unit,
    onSend: (String, Boolean) -> Unit,
    compact: Boolean = false,
) {
    Row(Modifier.padding(vertical = 4.dp), horizontalArrangement = Arrangement.spacedBy(4.dp), verticalAlignment = Alignment.CenterVertically) {
        IconButton(onClick = onClose) { Icon(Icons.Outlined.Close, stringResource(R.string.terminal_direct)) }
        IconButton(onClick = onHistory) { Icon(Icons.Outlined.History, stringResource(R.string.terminal_history)) }
        if (!compact) Spacer(Modifier.weight(1f))
        TextButton(enabled = field.text.isNotEmpty(), onClick = { onSend(field.text, false) }) {
            Text(stringResource(R.string.terminal_insert))
        }
        Button(enabled = field.text.isNotBlank(), onClick = { onSend(field.text, true) }) {
            Text(stringResource(R.string.terminal_run))
        }
    }
}

@Composable
internal fun PasteReview(text: String, enter: Boolean, onCancel: () -> Unit, onConfirm: () -> Unit) {
    val parts = remember(text) { TerminalSession.chunks(text, 4096) }
    AlertDialog(
        onDismissRequest = onCancel,
        title = { Text(stringResource(R.string.terminal_paste_review)) },
        text = {
            LazyColumn(Modifier.heightIn(max = 360.dp)) {
                item {
                    Text(stringResource(R.string.terminal_paste_warning), Modifier.padding(bottom = 12.dp), color = MaterialTheme.colorScheme.error)
                }
                // 大段文字按需排版，不能只展示开头，却执行未展示的后半段。
                items(parts) { part ->
                    val preview = buildString {
                        part.forEach { ch ->
                            when {
                                ch == '\n' -> append("↵\n")
                                ch == '\r' -> append("␍")
                                ch.isISOControl() -> append("\\x${ch.code.toString(16).padStart(2, '0')}")
                                else -> append(ch)
                            }
                        }
                    }
                    Text(preview, Modifier.fillMaxWidth().background(terminalBar).padding(horizontal = 12.dp, vertical = 6.dp),
                        fontFamily = Mono, style = MaterialTheme.typography.bodySmall)
                }
            }
        },
        confirmButton = {
            TextButton(onClick = onConfirm) {
                Text(stringResource(if (enter) R.string.terminal_run else R.string.terminal_insert))
            }
        },
        dismissButton = { TextButton(onClick = onCancel) { Text(stringResource(R.string.cancel)) } },
    )
}
