package app.airhand.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Edit
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.FilterChip
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.unit.dp
import app.airhand.android.R
import app.airhand.android.core.Codec
import app.airhand.android.core.Preset
import app.airhand.android.core.Quality

@Composable
internal fun presetName(p: Preset): String = stringResource(
    when (p) {
        Preset.SAVER -> R.string.preset_saver
        Preset.BALANCED -> R.string.preset_balanced
        Preset.SMOOTH -> R.string.preset_smooth
        Preset.HD -> R.string.preset_hd
        Preset.NATIVE -> R.string.preset_native
    },
)

internal enum class QualityParameter(val title: Int, val hint: Int, val choices: List<Int>) {
    SHORT(R.string.hud_resolution, R.string.quality_short_hint, listOf(540, 720, 1080, 1440, 2160, 0)),
    FPS(R.string.hud_fps, R.string.quality_fps_hint, listOf(24, 30, 45, 60, 90, 120)),
    BITRATE(R.string.hud_bitrate, R.string.quality_bitrate_hint, listOf(500, 2000, 4000, 8000, 16000, 30000, 50000)),
    ;

    fun value(q: Quality) = when (this) {
        SHORT -> q.maxShort
        FPS -> q.fps
        BITRATE -> q.kbps
    }

    fun input(n: Int) = if (this == BITRATE) Quality.mbps(n) else n.toString()

    fun parse(text: String): Int? = when (this) {
        SHORT -> text.trim().toIntOrNull()?.takeIf { Quality.validShort(it) }
        FPS -> text.trim().toIntOrNull()?.takeIf { it in Quality.FPS }
        BITRATE -> Quality.parseMbps(text)
    }

    fun apply(q: Quality, n: Int) = when (this) {
        SHORT -> q.copy(maxShort = n)
        FPS -> q.copy(fps = n)
        BITRATE -> q.copy(kbps = n)
    }

    @Composable
    fun label(n: Int): String = when (this) {
        SHORT -> if (n == 0) stringResource(R.string.quality_native) else "${n}p"
        FPS -> "$n fps"
        BITRATE -> "${Quality.mbps(n)} Mbps"
    }
}

/** 手机的默认画质与正在播放的会话共用。所有数字都可以直接编辑，预设只是一次填好四个参数。 */
@OptIn(ExperimentalLayoutApi::class)
@Composable
internal fun QualityControls(
    q: Quality,
    preferred: Codec?,
    available: List<Codec>,
    onQuality: (Quality) -> Unit,
    onCodec: (Codec?) -> Unit,
    inSession: Boolean = false,
) {
    val colors = MaterialTheme.colorScheme
    val preset = Preset.match(q)
    var editing by rememberSaveable { mutableStateOf<QualityParameter?>(null) }
    Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp), verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            Text(stringResource(if (inSession) R.string.quality_presets else R.string.default_quality),
                style = MaterialTheme.typography.titleMedium, modifier = Modifier.weight(1f))
            if (preset == null) Text(stringResource(R.string.quality_custom), style = MaterialTheme.typography.labelLarge, color = colors.primary)
        }
        FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            Preset.entries.forEach { p ->
                FilterChip(selected = p == preset, onClick = { onQuality(p.quality(q.codec)) }, label = { Text(presetName(p)) })
            }
        }
        QualityFields(q, inSession) { editing = it }
        ToggleRow(
            title = stringResource(R.string.quality_adaptive),
            desc = stringResource(R.string.quality_adaptive_hint),
            checked = q.adaptive,
            horizontalPadding = 0.dp,
        ) { onQuality(q.copy(adaptive = it)) }
        Text(stringResource(R.string.codec), style = MaterialTheme.typography.titleSmall)
        FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            (listOf<Codec?>(null) + Codec.ANDROID).forEach { c ->
                FilterChip(
                    selected = preferred == c,
                    enabled = c == null || c in available,
                    onClick = { onCodec(c) },
                    label = { Text(when (c) {
                        null -> stringResource(R.string.quality_auto)
                        Codec.H265 -> "HEVC"
                        else -> c.label
                    }) },
                )
            }
        }
        Text(
            if (inSession) stringResource(R.string.quality_live_hint, q.codec.label) else stringResource(R.string.quality_codec_hint),
            color = colors.onSurfaceVariant,
            style = MaterialTheme.typography.bodySmall,
            modifier = Modifier.padding(bottom = 8.dp),
        )
    }
    editing?.let { param ->
        ParameterDialog(param, param.value(q), onDismiss = { editing = null }) {
            editing = null
            onQuality(param.apply(q, it))
        }
    }
}

/** 窄屏、大字体和会话侧栏里，三个参数分别占一行，给名称和码率单位留出空间。 */
@Composable
private fun QualityFields(q: Quality, inSession: Boolean, onEdit: (QualityParameter) -> Unit) {
    val colors = MaterialTheme.colorScheme
    BoxWithConstraints(Modifier.fillMaxWidth()) {
        if (inSession || maxWidth < 312.dp * LocalDensity.current.fontScale) {
            Column(Modifier.clip(RoundedCornerShape(14.dp)).background(colors.onSurface.copy(alpha = 0.075f))) {
                QualityParameter.entries.forEach { param ->
                    Row(
                        Modifier.fillMaxWidth().heightIn(min = 48.dp).clickable { onEdit(param) }.padding(horizontal = 12.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        Text(stringResource(param.title), Modifier.weight(1f), style = MaterialTheme.typography.bodyMedium)
                        Text(param.label(param.value(q)), style = MaterialTheme.typography.titleSmall, color = colors.primary)
                        Icon(Icons.Outlined.Edit, null, Modifier.size(16.dp), tint = colors.onSurfaceVariant)
                    }
                }
            }
        } else Row(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            QualityParameter.entries.forEach { param ->
                Surface(
                    onClick = { onEdit(param) },
                    shape = RoundedCornerShape(14.dp),
                    color = colors.surfaceContainerHigh,
                    modifier = Modifier.weight(1f),
                ) {
                    Column(Modifier.padding(horizontal = 9.dp, vertical = 12.dp)) {
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Text(stringResource(param.title), Modifier.weight(1f), style = MaterialTheme.typography.labelMedium, color = colors.onSurfaceVariant)
                            Icon(Icons.Outlined.Edit, null, Modifier.size(14.dp), tint = colors.onSurfaceVariant)
                        }
                        Text(param.label(param.value(q)), Modifier.padding(top = 4.dp), style = MaterialTheme.typography.titleSmall)
                    }
                }
            }
        }
    }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun ParameterDialog(param: QualityParameter, initial: Int, onDismiss: () -> Unit, onApply: (Int) -> Unit) {
    fun selected(n: Int) = param.input(n).let { TextFieldValue(it, TextRange(0, it.length)) }
    var field by rememberSaveable(stateSaver = TextFieldValue.Saver) { mutableStateOf(selected(initial)) }
    val value = param.parse(field.text)
    val focus = remember { FocusRequester() }
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(stringResource(param.title)) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState())) {
                OutlinedTextField(
                    value = field,
                    onValueChange = { field = it },
                    modifier = Modifier.fillMaxWidth().focusRequester(focus),
                    singleLine = true,
                    isError = value == null,
                    label = { Text(when (param) {
                        QualityParameter.SHORT -> stringResource(R.string.quality_short)
                        QualityParameter.FPS -> "fps"
                        QualityParameter.BITRATE -> "Mbps"
                    }) },
                    supportingText = { Text(stringResource(param.hint)) },
                    keyboardOptions = KeyboardOptions(
                        keyboardType = if (param == QualityParameter.BITRATE) KeyboardType.Decimal else KeyboardType.Number,
                        imeAction = ImeAction.Done,
                    ),
                    keyboardActions = KeyboardActions(onDone = { value?.let(onApply) }),
                )
                FlowRow(horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    param.choices.forEach { n ->
                        FilterChip(selected = value == n, onClick = { field = selected(n) }, label = { Text(param.label(n)) })
                    }
                }
            }
            LaunchedEffect(Unit) { focus.requestFocus() }
        },
        confirmButton = { TextButton(enabled = value != null, onClick = { value?.let(onApply) }) { Text(stringResource(R.string.save)) } },
        dismissButton = { TextButton(onClick = onDismiss) { Text(stringResource(R.string.cancel)) } },
    )
}
