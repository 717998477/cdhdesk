package app.airhand.android.ui.terminal

import android.view.HapticFeedbackConstants
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Edit
import androidx.compose.material.icons.outlined.KeyboardHide
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.airhand.android.R
import app.airhand.android.ui.session.KeyboardController.Sticky
import kotlinx.coroutines.delay

private val primary = listOf(
    "Esc", "Tab", "Ctrl", "Alt", "⇧Tab", "↑", "⌫",
    "Fn", "Edit", "^C", "↵", "←", "↓", "→",
)
private val widePrimary = listOf("Fn", "Edit", "Esc", "Tab", "⇧Tab", "Ctrl", "Alt", "^C", "←", "↑", "↓", "→", "⌫", "↵")
private val navigation = listOf("Home", "End", "PgUp", "PgDn", "Ins", "Del")
private val controls = listOf("^A", "^E", "^D", "^L", "^R", "^Z", "^W")
private val symbols = listOf("~", "/", "-", "|", "\\", "`", "$")
private val functions = (1..12).map { "F$it" }
private val names = mapOf(
    "Esc" to "Escape", "Tab" to "Tab", "↵" to "Enter", "⌫" to "Backspace",
    "←" to "ArrowLeft", "↑" to "ArrowUp", "↓" to "ArrowDown", "→" to "ArrowRight",
    "Home" to "Home", "End" to "End", "PgUp" to "PageUp", "PgDn" to "PageDown",
    "Ins" to "Insert", "Del" to "Delete",
)
private val repeatable = setOf("←", "↑", "↓", "→", "⌫", "Del", "PgUp", "PgDn")

internal val keyHeight = 46.dp
internal val terminalBar = Color(0xFF151925)

/** 窄屏两排，宽屏一排。主键和方向键不随 Fn 移动，不用横滑寻找。 */
@Composable
internal fun TerminalKeyboard(
    keys: TerminalKeys,
    wide: Boolean,
    expanded: Boolean,
    haptics: Boolean,
    onExpand: () -> Unit,
    onHide: (() -> Unit)?,
    onEdit: () -> Unit,
) {
    Column(Modifier.fillMaxWidth().background(terminalBar).padding(horizontal = 3.dp)) {
        if (expanded) {
            Column(Modifier.weight(1f, fill = false).heightIn(max = if (wide) 138.dp else 230.dp).verticalScroll(rememberScrollState())) {
                val extras = if (wide) listOf(navigation + controls, symbols, functions)
                else listOf(navigation, controls, symbols) + functions.chunked(6)
                extras.forEach { row -> KeyRow(keys, row, expanded, haptics, onExpand, onEdit) }
            }
        }
        val rows = if (wide) listOf(widePrimary) else primary.chunked(7)
        rows.forEachIndexed { i, row ->
            KeyRow(keys, row, expanded, haptics, onExpand, onEdit, if (i == 0) onHide else null)
        }
    }
}

@Composable
private fun KeyRow(
    keys: TerminalKeys,
    row: List<String>,
    expanded: Boolean,
    haptics: Boolean,
    onExpand: () -> Unit,
    onEdit: () -> Unit,
    onHide: (() -> Unit)? = null,
) {
    Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.spacedBy(3.dp)) {
        val labels = if (onHide != null) row + "Hide" else row
        labels.forEach { label ->
            val sticky = when (label) {
                "Ctrl" -> keys.ctrl
                "Alt" -> keys.alt
                else -> Sticky.OFF
            }
            val active = sticky != Sticky.OFF || label == "Fn" && expanded
            val description = when (label) {
                "Fn" -> stringResource(R.string.terminal_more_keys)
                "Edit" -> stringResource(R.string.terminal_edit)
                "Hide" -> stringResource(R.string.hide_keyboard)
                "⇧Tab" -> "Shift+Tab"
                else -> names[label] ?: label.replace("^", "Ctrl+")
            }
            val state = when (sticky) {
                Sticky.ONCE -> stringResource(R.string.terminal_once)
                Sticky.LOCK -> stringResource(R.string.terminal_locked)
                Sticky.OFF -> if (label == "Fn") stringResource(if (expanded) R.string.on else R.string.off) else null
            }
            val source = remember { MutableInteractionSource() }
            val pressed by source.collectIsPressedAsState()
            var repeated by remember { mutableStateOf(false) }
            val send by rememberUpdatedState {
                when (label) {
                    "Ctrl" -> keys.toggleCtrl()
                    "Alt" -> keys.toggleAlt()
                    "Fn" -> onExpand()
                    "Edit" -> onEdit()
                    "Hide" -> onHide?.invoke() ?: Unit
                    "⇧Tab" -> keys.key("Tab", shift = true)
                    in controls, "^C" -> keys.text(label.last().lowercase(), ctrl = true)
                    in symbols -> keys.text(label)
                    else -> keys.key(names[label] ?: label)
                }
            }
            if (label in repeatable) {
                LaunchedEffect(pressed, label) {
                    if (pressed) {
                        repeated = false
                        delay(380)
                        repeated = true
                        while (true) {
                            send()
                            delay(60)
                        }
                    }
                }
            }
            val view = LocalView.current
            val shape = RoundedCornerShape(9.dp)
            val color = when {
                pressed -> Color(0xFF485477)
                active -> Color(0xFF3855CD)
                label == "Edit" || label == "↵" -> Color(0xFF283767)
                else -> Color(0xFF272D3F)
            }
            Column(
                Modifier.weight(1f).height(keyHeight)
                    .semantics {
                        contentDescription = description
                        if (state != null) stateDescription = state
                    }
                    .clickable(interactionSource = source, indication = null, role = Role.Button) {
                        if (!repeated) {
                            send()
                            if (haptics) view.performHapticFeedback(HapticFeedbackConstants.KEYBOARD_TAP)
                        }
                        repeated = false
                    }
                    .padding(vertical = 3.dp)
                    .clip(shape).background(color)
                    .then(if (sticky == Sticky.LOCK) Modifier.border(2.dp, Color.White, shape) else Modifier),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.Center,
            ) {
                if (label == "Edit") Icon(Icons.Outlined.Edit, null, tint = Color.White)
                else if (label == "Hide") Icon(Icons.Outlined.KeyboardHide, null, tint = Color.White)
                else Text(label, maxLines = 1, fontSize = if (label.length == 1) 19.sp else 13.sp,
                    fontWeight = if (active) FontWeight.Bold else FontWeight.Medium, color = Color.White)
            }
        }
    }
}
