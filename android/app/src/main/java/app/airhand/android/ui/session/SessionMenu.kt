package app.airhand.android.ui.session

import android.graphics.drawable.GradientDrawable
import android.os.Build
import android.view.Gravity
import androidx.activity.compose.BackHandler
import androidx.compose.animation.Crossfade
import androidx.compose.animation.core.tween
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.gestures.detectDragGestures
import androidx.compose.foundation.gestures.detectHorizontalDragGestures
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.interaction.collectIsFocusedAsState
import androidx.compose.foundation.interaction.collectIsHoveredAsState
import androidx.compose.foundation.interaction.collectIsPressedAsState
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawing
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.union
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.systemGestureExclusion
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.HelpOutline
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.Dashboard
import androidx.compose.material.icons.outlined.Mouse
import androidx.compose.material.icons.outlined.Smartphone
import androidx.compose.material.icons.outlined.SportsEsports
import androidx.compose.material.icons.outlined.VideoSettings
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LocalContentColor
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.setValue
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.platform.LocalLayoutDirection
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.LayoutDirection
import androidx.compose.ui.unit.dp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.compose.ui.window.DialogWindowProvider
import app.airhand.android.R
import app.airhand.android.controller.RemoteSession
import app.airhand.android.core.OsKind
import app.airhand.android.ui.theme.Brand
import kotlin.math.abs
import kotlin.math.roundToInt

/** 只有细线附近拦截触摸和系统返回手势。横向拉开菜单、纵向调整高度，长按换边。 */
@OptIn(ExperimentalFoundationApi::class)
@Composable
internal fun MenuEdgeLine(
    atEnd: Boolean,
    visible: Boolean,
    bottomInset: Dp,
    onOpen: () -> Unit,
    onSwapSide: () -> Unit,
    onDoubleTap: (() -> Unit)?,
) {
    var yFraction by rememberSaveable { mutableFloatStateOf(0.35f) }
    if (!visible) return
    val right = atEnd == (LocalLayoutDirection.current == LayoutDirection.Ltr)
    val interaction = remember { MutableInteractionSource() }
    val pressed by interaction.collectIsPressedAsState()
    val hovered by interaction.collectIsHoveredAsState()
    val focused by interaction.collectIsFocusedAsState()
    val open by rememberUpdatedState(onOpen)
    val label = stringResource(R.string.menu)
    BoxWithConstraints(
        Modifier.fillMaxSize().windowInsetsPadding(WindowInsets.safeDrawing.union(WindowInsets(bottom = bottomInset))),
    ) {
        val height = 72.dp
        val travel = with(LocalDensity.current) { (maxHeight - height).toPx().coerceAtLeast(0f) }
        var dragging by remember(right, travel) { mutableStateOf(false) }
        val lit = dragging || pressed || hovered || focused
        Box(
            Modifier
                .align(if (atEnd) Alignment.TopEnd else Alignment.TopStart)
                .offset { IntOffset(0, (travel * yFraction).roundToInt()) }
                .size(24.dp, height)
                .systemGestureExclusion()
                .pointerInput(right, travel) {
                    var vertical: Boolean? = null
                    var inward = 0f
                    detectDragGestures(
                        onDragStart = {
                            dragging = true
                            vertical = null
                            inward = 0f
                        },
                        onDragCancel = { dragging = false },
                        onDragEnd = {
                            dragging = false
                            if (inward >= 16.dp.toPx()) open()
                        },
                    ) { change, delta ->
                        change.consume()
                        if (vertical == null && delta != Offset.Zero) vertical = abs(delta.y) > abs(delta.x)
                        if (vertical == true) {
                            if (travel > 0f) yFraction = (yFraction + delta.y / travel).coerceIn(0f, 1f)
                        } else {
                            inward += if (right) -delta.x else delta.x
                        }
                    }
                }
                .semantics { contentDescription = label }
                .combinedClickable(
                    interactionSource = interaction, indication = null, role = Role.Button,
                    onClick = onOpen, onDoubleClick = onDoubleTap,
                    onLongClickLabel = stringResource(R.string.menu_swap_edge), onLongClick = onSwapSide,
                )
                .padding(horizontal = 3.dp),
            contentAlignment = if (atEnd) Alignment.CenterEnd else Alignment.CenterStart,
        ) {
            Box(
                Modifier.size(6.dp, 54.dp).clip(CircleShape)
                    .background(if (lit) Brand.gradient else Brush.verticalGradient(listOf(Color(0xEFF6FBFF), Color(0xCE9FC7FF))))
                    .border(1.dp, Color.Black.copy(alpha = 0.42f), CircleShape),
            )
        }
    }
}

internal enum class SessionTab(val title: Int, val icon: ImageVector) {
    QUICK(R.string.menu_quick, Icons.Outlined.Dashboard),
    MEDIA(R.string.settings_media, Icons.Outlined.VideoSettings),
    INPUT(R.string.settings_input, Icons.Outlined.Mouse),
    GAME(R.string.menu_gaming, Icons.Outlined.SportsEsports),
    KEYS(R.string.menu_keys, Icons.Outlined.Smartphone),
    HELP(R.string.menu_gestures, Icons.AutoMirrored.Outlined.HelpOutline),
}

internal enum class SessionPage(val tab: SessionTab, val title: Int) {
    QUICK(SessionTab.QUICK, R.string.menu_quick),
    VIDEO(SessionTab.MEDIA, R.string.menu_quality),
    AUDIO(SessionTab.MEDIA, R.string.cat_audio),
    DISPLAYS(SessionTab.MEDIA, R.string.menu_displays),
    MOUSE_TOUCH(SessionTab.INPUT, R.string.menu_pointer),
    KEYBOARD(SessionTab.INPUT, R.string.menu_keyboard),
    CLIPBOARD(SessionTab.INPUT, R.string.menu_clipboard),
    GAME(SessionTab.GAME, R.string.game_tips_title),
    GAMEPADS(SessionTab.GAME, R.string.gamepads),
    NAVIGATION(SessionTab.KEYS, R.string.cat_on_screen_keys),
    HELP(SessionTab.HELP, R.string.menu_help),
}

/** 设备能力决定两级页签，只有一个子页时不再显示一排选项。 */
internal fun sessionPages(
    mode: RemoteSession.Mode,
    os: OsKind,
    displays: Int,
    gamepads: Boolean,
    virtualDisplays: Boolean = false,
) = buildList {
    add(SessionPage.QUICK)
    add(SessionPage.VIDEO)
    add(SessionPage.AUDIO)
    if ((displays > 1 || virtualDisplays) && mode != RemoteSession.Mode.EXTENSION) add(SessionPage.DISPLAYS)
    if (mode != RemoteSession.Mode.VIEW_ONLY) {
        add(SessionPage.MOUSE_TOUCH)
        add(SessionPage.KEYBOARD)
        add(SessionPage.CLIPBOARD)
        if (os == OsKind.ANDROID || os == OsKind.IOS) {
            add(SessionPage.NAVIGATION)
        } else {
            add(SessionPage.GAME)
            if (gamepads) add(SessionPage.GAMEPADS)
        }
        add(SessionPage.HELP)
    }
}.groupBy { it.tab }

@Composable
internal fun SessionMenu(
    session: RemoteSession,
    os: OsKind,
    atEnd: Boolean,
    gameOn: Boolean,
    onDismiss: () -> Unit,
    content: @Composable (SessionPage) -> Unit,
) {
    val displays by session.displays.collectAsState()
    val pads by session.gamepadState.collectAsState()
    val mouseLock by session.mouseLock.collectAsState()
    val access by session.access.collectAsState()
    val virtualDisplayMax by session.virtualDisplayMax.collectAsState()
    val groups = sessionPages(
        if (access.viewOnly) RemoteSession.Mode.VIEW_ONLY else session.mode,
        os,
        displays.size,
        pads != null,
        virtualDisplayMax > 0,
    )
    var selected by remember { mutableStateOf(SessionTab.QUICK) }
    val lastPage = remember { mutableStateMapOf<SessionTab, SessionPage>() }
    val tab = selected.takeIf { it in groups } ?: SessionTab.QUICK
    val pages = groups.getValue(tab)
    val page = lastPage[tab]?.takeIf { it in pages } ?: pages.first()

    GlassSidePanel(onDismiss, atEnd) { compact ->
        BackHandler(enabled = tab != SessionTab.QUICK) { selected = SessionTab.QUICK }
        val rail = @Composable {
            Column(
                Modifier.fillMaxHeight().width(64.dp).background(Color.White.copy(alpha = 0.055f)).padding(4.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                IconButton(onClick = onDismiss) { Icon(Icons.Outlined.Close, stringResource(R.string.close)) }
                Column(
                    Modifier.weight(1f).verticalScroll(rememberScrollState()).selectableGroup(),
                    verticalArrangement = Arrangement.spacedBy(if (compact) 0.dp else 6.dp, Alignment.CenterVertically),
                ) {
                    for (item in groups.keys) {
                        val marked = (item == SessionTab.GAME && gameOn) || (item == SessionTab.INPUT && mouseLock)
                        RailTab(item, item == tab, marked, compact) { selected = item }
                    }
                }
            }
        }
        Row(Modifier.fillMaxSize()) {
            if (!atEnd) rail()
            Column(Modifier.weight(1f)) {
                if (pages.size > 1) {
                    PageTabs(pages, page) { lastPage[tab] = it }
                } else if (tab != SessionTab.QUICK) {
                    Text(stringResource(page.title), Modifier.padding(16.dp), style = MaterialTheme.typography.titleMedium)
                }
                val holder = rememberSaveableStateHolder()
                Crossfade(page, Modifier.weight(1f), animationSpec = tween(120), label = "sessionPage") { p ->
                    holder.SaveableStateProvider(p) {
                        Column(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(bottom = 16.dp)) {
                            content(p)
                        }
                    }
                }
            }
            if (atEnd) rail()
        }
    }
}

@Composable
private fun RailTab(tab: SessionTab, selected: Boolean, marked: Boolean, compact: Boolean, onClick: () -> Unit) {
    val shape = RoundedCornerShape(16.dp)
    val highlight = if (selected) Modifier
        .background(Brush.linearGradient(listOf(Brand.c1.copy(alpha = 0.6f), Brand.c2.copy(alpha = 0.52f), Brand.c3.copy(alpha = 0.28f))))
        .border(1.dp, Color.White.copy(alpha = 0.22f), shape) else Modifier
    val tint = if (selected) Color.White else MaterialTheme.colorScheme.onSurfaceVariant
    Column(
        Modifier.fillMaxWidth().clip(shape).then(highlight)
            .selectable(selected, role = Role.Tab, onClick = onClick)
            .padding(vertical = if (compact) 3.dp else 4.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(if (compact) 0.dp else 2.dp),
    ) {
        Box {
            Icon(tab.icon, null, Modifier.size(if (compact) 18.dp else 22.dp), tint = tint)
            if (marked) Box(Modifier.align(Alignment.TopEnd).size(7.dp).background(Brand.good, CircleShape))
        }
        Text(stringResource(tab.title), color = tint, style = MaterialTheme.typography.labelSmall, textAlign = TextAlign.Center)
    }
}

@Composable
private fun PageTabs(pages: List<SessionPage>, current: SessionPage, onSelect: (SessionPage) -> Unit) {
    Row(
        Modifier.fillMaxWidth().padding(12.dp).background(Color.Black.copy(alpha = 0.22f), RoundedCornerShape(16.dp))
            .padding(3.dp).selectableGroup(),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        for (page in pages) {
            val active = page == current
            Box(
                Modifier.weight(1f).heightIn(min = 42.dp).clip(RoundedCornerShape(13.dp))
                    .background(if (active) Color.White.copy(alpha = 0.16f) else Color.Transparent)
                    .selectable(active, role = Role.Tab) { onSelect(page) },
                contentAlignment = Alignment.Center,
            ) {
                Text(
                    stringResource(page.title), textAlign = TextAlign.Center,
                    color = if (active) Color.White else MaterialTheme.colorScheme.onSurfaceVariant,
                    style = if (pages.size == 3) MaterialTheme.typography.labelSmall else MaterialTheme.typography.labelMedium,
                    fontWeight = if (active) FontWeight.Bold else FontWeight.Medium,
                )
            }
        }
    }
}

private val LocalPanelAtEnd = staticCompositionLocalOf { true }

/**
 * 独立窗口只占面板大小：系统隔离触摸、键盘和手柄，RemoteView 失焦时会松开按键、释放鼠标。
 * Android 12 起让系统只模糊圆角窗口背后的画面；不支持模糊时仍有半透明深色底保证对比度。
 */
@Composable
internal fun GlassSidePanel(
    onDismiss: () -> Unit,
    atEnd: Boolean = LocalPanelAtEnd.current,
    content: @Composable (compact: Boolean) -> Unit,
) {
    Dialog(onDismissRequest = onDismiss, properties = DialogProperties(usePlatformDefaultWidth = false)) {
        val window = (LocalView.current.parent as DialogWindowProvider).window
        val density = LocalDensity.current
        val right = atEnd == (LocalLayoutDirection.current == LayoutDirection.Ltr)
        val radius = 24.dp
        // 第一次布局前就要设好方位和进场动画，否则系统会先在屏幕中央淡入。
        DisposableEffect(window, atEnd, right, density) {
            window.attributes = window.attributes.apply {
                gravity = Gravity.CENTER_VERTICAL or if (atEnd) Gravity.END else Gravity.START
                x = with(density) { 8.dp.roundToPx() }
                windowAnimations = if (right) R.style.PanelRight else R.style.PanelLeft
                dimAmount = 0.14f
            }
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                window.setBackgroundDrawable(GradientDrawable().apply {
                    cornerRadius = with(density) { radius.toPx() }
                    setColor(android.graphics.Color.TRANSPARENT)
                })
                window.setBackgroundBlurRadius(with(density) { 24.dp.roundToPx() })
            }
            onDispose { }
        }
        val colors = MaterialTheme.colorScheme.copy(
            primary = Color(0xFFACD6FF), onPrimary = Color(0xFF112342),
            onSurface = Color(0xFFF5F8FF), onSurfaceVariant = Color(0xFFCAD3E5),
            outline = Color(0x66D6E5FF), outlineVariant = Color(0x2ED6E5FF),
            error = Color(0xFFFF9EA6),
        )
        val dismiss by rememberUpdatedState(onDismiss)
        BoxWithConstraints {
            val shape = RoundedCornerShape(radius)
            val height = (maxHeight - 16.dp).coerceIn(0.dp, 552.dp)
            Box(
                Modifier.size((maxWidth - 36.dp).coerceIn(0.dp, 440.dp), height)
                    .clip(shape)
                    .background(Brush.linearGradient(listOf(Color(0xDA27324B), Color(0xCF0E1525), Color(0xD21B2041))))
                    .border(1.dp, Brush.linearGradient(listOf(Color(0x7FFFFFFF), Color(0x22FFFFFF), Color(0x55ACCFFF))), shape)
                    .pointerInput(right) {
                        var outward = 0f
                        detectHorizontalDragGestures(
                            onDragStart = { outward = 0f },
                            onDragEnd = { if (outward > 40.dp.toPx()) dismiss() },
                        ) { _, dx -> outward += if (right) dx else -dx }
                    },
            ) {
                MaterialTheme(colorScheme = colors) {
                    CompositionLocalProvider(LocalContentColor provides colors.onSurface, LocalPanelAtEnd provides atEnd) {
                        content(height < 320.dp)
                    }
                }
            }
        }
    }
}
