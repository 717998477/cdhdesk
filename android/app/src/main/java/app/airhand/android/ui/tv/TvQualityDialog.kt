package app.airhand.android.ui.tv

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.focusGroup
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.defaultMinSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.ExperimentalComposeUiApi
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusDirection
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusProperties
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.focus.onFocusChanged
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import app.airhand.android.R
import app.airhand.android.core.Codec
import app.airhand.android.core.Preset
import app.airhand.android.core.Quality
import app.airhand.android.ui.QualityParameter
import app.airhand.android.ui.presetName

/** 除了手机上的快捷档位，还要能选回每种预设的值（如省流的 1.2 Mbps）和原来的自定义值。原画放最后。 */
internal fun QualityParameter.tvChoices(initial: Quality): List<Int> =
    (choices + Preset.entries.map { value(it.quality(initial.codec)) } + value(initial))
        .distinct().sortedBy { if (it == 0) Int.MAX_VALUE else it }

/** 方向键只移动焦点，确认键才改变画质。所有档位都在这里直接选，不打开输入框。 */
@Composable
internal fun TvQualityDialog(
    q: Quality,
    preferred: Codec?,
    available: List<Codec>,
    onQuality: (Quality) -> Unit,
    onCodec: (Codec?) -> Unit,
    onDismiss: () -> Unit,
) {
    Dialog(onDismissRequest = onDismiss, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        val colors = MaterialTheme.colorScheme
        val preset = Preset.match(q)
        val initialPreset = remember { preset ?: Preset.DEFAULT }
        val focus = remember { FocusRequester() }
        LaunchedEffect(Unit) { focus.requestFocus() }
        Surface(
            modifier = Modifier.padding(20.dp).widthIn(max = 820.dp).fillMaxWidth(),
            shape = RoundedCornerShape(24.dp),
            color = colors.surfaceContainer,
        ) {
            Column(
                Modifier.verticalScroll(rememberScrollState()).padding(horizontal = 24.dp, vertical = 16.dp),
                verticalArrangement = Arrangement.spacedBy(10.dp),
            ) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(stringResource(R.string.menu_quality), style = MaterialTheme.typography.titleLarge)
                    if (preset == null) {
                        Spacer(Modifier.width(12.dp))
                        Text(stringResource(R.string.quality_custom), color = colors.secondary)
                    }
                    Text(
                        stringResource(R.string.tv_quality_hint),
                        Modifier.weight(1f).padding(horizontal = 12.dp),
                        color = colors.onSurfaceVariant,
                        textAlign = TextAlign.End,
                    )
                    TextButton(onClick = onDismiss) { Text(stringResource(R.string.close)) }
                }
                TvOptions(stringResource(R.string.tv_quality_preset)) {
                    Preset.entries.forEach { p ->
                        TvOption(presetName(p), p == preset, if (p == initialPreset) Modifier.focusRequester(focus) else Modifier) {
                            onQuality(p.quality(q.codec))
                        }
                    }
                }
                QualityParameter.entries.forEach { param ->
                    val bitrate = param == QualityParameter.BITRATE
                    val title = stringResource(param.title)
                    // 打开期间保持档位和位置不变，避免改掉旧的自定义值后焦点跳走。
                    val options = remember(param) { param.tvChoices(q) }
                    TvOptions(if (bitrate) "$title (Mbps)" else title) {
                        options.forEach { n ->
                            TvOption(if (bitrate) Quality.mbps(n) else param.label(n), n == param.value(q)) {
                                onQuality(param.apply(q, n))
                            }
                        }
                    }
                }
                TvOptions(stringResource(R.string.quality_adaptive)) {
                    TvOption(stringResource(R.string.on), q.adaptive) { onQuality(q.copy(adaptive = true)) }
                    TvOption(stringResource(R.string.off), !q.adaptive) { onQuality(q.copy(adaptive = false)) }
                }
                TvOptions(stringResource(R.string.codec)) {
                    TvOption(stringResource(R.string.quality_auto), preferred == null) { onCodec(null) }
                    Codec.entries.forEach { c ->
                        TvOption(c.label, preferred == c, enabled = c in available) { onCodec(c) }
                    }
                }
                Text(stringResource(R.string.quality_live_hint, q.codec.label), color = colors.onSurfaceVariant)
            }
        }
    }
}

@OptIn(ExperimentalComposeUiApi::class)
@Composable
internal fun TvOptions(title: String, content: @Composable () -> Unit) {
    Row(verticalAlignment = Alignment.CenterVertically) {
        Text(title, Modifier.width(148.dp), style = MaterialTheme.typography.titleMedium)
        Row(
            Modifier
                // 左右只在当前行选，到头时不要跳到别行或右上角的关闭按钮。
                .focusProperties {
                    exit = {
                        if (it == FocusDirection.Left || it == FocusDirection.Right) FocusRequester.Cancel else FocusRequester.Default
                    }
                }
                .focusGroup()
                .horizontalScroll(rememberScrollState())
                .selectableGroup(),
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) { content() }
    }
}

/** 白框是遥控器焦点，蓝底是当前值。 */
@Composable
internal fun TvOption(text: String, selected: Boolean, modifier: Modifier = Modifier, enabled: Boolean = true, onClick: () -> Unit) {
    var focused by remember { mutableStateOf(false) }
    val colors = MaterialTheme.colorScheme
    val shape = RoundedCornerShape(12.dp)
    Box(
        modifier
            .alpha(if (enabled) 1f else 0.4f)
            .clip(shape)
            .background(if (selected) colors.primary else colors.surfaceContainerHighest)
            .border(2.dp, if (focused) Color.White else Color.Transparent, shape)
            .onFocusChanged { focused = it.isFocused }
            .selectable(selected, enabled = enabled, role = Role.RadioButton, onClick = onClick)
            .defaultMinSize(minWidth = 52.dp, minHeight = 44.dp)
            .padding(horizontal = 12.dp),
        contentAlignment = Alignment.Center,
    ) {
        Text(text, color = Color.White, style = MaterialTheme.typography.titleMedium)
    }
}
