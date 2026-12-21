package app.airhand.android.ui.session

import app.airhand.android.data.GameBind
import app.airhand.android.data.VirtualMouse
import kotlin.math.abs
import kotlin.math.hypot

/** 绘制和触摸共用的分区。顶栏只用于移动，下面三个区域等宽，最小宽度各 48dp。 */
enum class MousePart(val bind: String? = null) {
    GRIP, LEFT(GameBind.mouse("left")), WHEEL, RIGHT(GameBind.mouse("right")),
}

class MouseFrame(geo: GameGeometry, val mouse: VirtualMouse) {
    private val scale = minOf(geo.density * mouse.size / 100f, geo.width / 180f, geo.height / 96f)
    val width = 180f * scale
    val height = 96f * scale
    private val travelX = (geo.width - width).coerceAtLeast(0f)
    private val travelY = (geo.height - height).coerceAtLeast(0f)
    val left = geo.left + mouse.x * travelX
    val top = geo.top + mouse.y * travelY
    val right = left + width
    val bottom = top + height
    val buttonsTop = top + height / 3

    fun hit(x: Float, y: Float): MousePart? = when {
        x < left || x >= right || y < top || y >= bottom -> null
        y < buttonsTop -> MousePart.GRIP
        x < left + width / 3 -> MousePart.LEFT
        x >= right - width / 3 -> MousePart.RIGHT
        else -> MousePart.WHEEL
    }

    fun drag(dx: Float, dy: Float) = mouse.copy(
        x = if (travelX > 0) (mouse.x + dx / travelX).coerceIn(0f, 1f) else mouse.x,
        y = if (travelY > 0) (mouse.y + dy / travelY).coerceIn(0f, 1f) else mouse.y,
    )
}

/** 从按下到松开始终归同一个区，滑出滚轮也不会按到旁边的键。 */
internal class MouseTouch(val frame: MouseFrame, val part: MousePart, private val x0: Float, private val y0: Float) {
    private var moved = false
    private var sent = 0

    fun drag(x: Float, y: Float, slop: Float): VirtualMouse? {
        if (!moved && hypot(x - x0, y - y0) < slop) return null
        moved = true
        return frame.drag(x - x0, y - y0)
    }

    /** 向上拨为正，24dp 一格（120）。从起点算累计值，不因分成很多次小移动而丢掉小数。 */
    fun scroll(y: Float, density: Float): Int {
        val dp = (y0 - y) / density
        if (!moved && abs(dp) < 4f) return 0
        moved = true
        val total = (dp * 5f).toInt()
        val delta = total - sent
        sent = total
        return delta
    }
}
