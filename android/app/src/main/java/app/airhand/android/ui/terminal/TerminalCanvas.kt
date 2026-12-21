package app.airhand.android.ui.terminal

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Typeface
import android.os.Build
import android.view.GestureDetector
import android.view.MotionEvent
import android.view.ScaleGestureDetector
import android.view.View
import android.widget.OverScroller
import app.airhand.android.R
import app.airhand.android.controller.TerminalSession
import app.airhand.android.core.Native
import app.airhand.android.ui.session.handleTouchpadScroll
import java.nio.ByteBuffer
import java.nio.ByteOrder
import kotlin.math.ceil
import kotlin.math.roundToInt

/** 唯一可见的标签才有 View。行缓存只由 Rust 的增量帧更新，闪烁和键盘动画不取新帧。 */
@SuppressLint("ViewConstructor")
internal class TerminalCanvas(context: Context, private val tab: TerminalSession.Tab) : View(context) {
    private val dp = resources.displayMetrics.density
    private val leftPad = 4 * dp
    private val topPad = 2 * dp
    private val pen = Paint(Paint.ANTI_ALIAS_FLAG or Paint.SUBPIXEL_TEXT_FLAG)
    private val fill = Paint()
    private val faces = Array(4) { Typeface.create(Typeface.MONOSPACE, it) }
    private var font = 0
    private var cw = 1f
    private var ch = 1f
    private var baseline = 0f
    private var inset = 0
    private var shift = 0f
    private var cursorX = 0
    private var cursorY = 0
    private var flags = 0
    private var offset = 0
    private var history = 0
    private var screen = 0L
    private var dirty = true
    private var full = true
    private var blinkOn = true
    private var blinking = false
    private val lines = ArrayList<MutableList<Run>>()

    private data class Run(val x: Int, val cells: Int, val fg: Int, val bg: Int, val style: Int, val text: String)

    private val refresh: () -> Unit = {
        dirty = true
        if (!blinkOn) blinkOn = true
        postInvalidateOnAnimation()
    }

    private val blink = object : Runnable {
        override fun run() {
            if (!blinking) return
            blinkOn = !blinkOn
            invalidate()
            postDelayed(this, 550)
        }
    }

    private fun updateBlink() {
        val on = isShown && windowVisibility == VISIBLE && flags and 3 != 0 && flags and 4 != 0
        if (on == blinking) return
        blinking = on
        blinkOn = true
        removeCallbacks(blink)
        if (on) postDelayed(blink, 550)
    }

    init {
        contentDescription = context.getString(R.string.terminal)
        setBackgroundColor(BG)
    }

    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        tab.refresh = refresh
        full = true
        refresh()
    }

    override fun onDetachedFromWindow() {
        if (tab.refresh === refresh) tab.refresh = null
        removeCallbacks(blink)
        removeCallbacks(sync)
        removeCallbacks(resize)
        blinking = false
        scroller.forceFinished(true)
        super.onDetachedFromWindow()
    }

    override fun onWindowVisibilityChanged(visibility: Int) {
        super.onWindowVisibilityChanged(visibility)
        updateBlink()
        if (visibility == VISIBLE) refresh()
    }

    fun configure(fontSize: Int, covered: Int) {
        if (covered != inset) {
            inset = covered
            invalidate()
        }
        if (fontSize == font) return
        font = fontSize
        pen.textSize = font * dp
        pen.typeface = faces[0]
        cw = pen.measureText("M")
        val m = pen.fontMetrics
        ch = ceil(maxOf(font * dp * 1.3f, m.descent - m.ascent))
        baseline = (ch - m.descent - m.ascent) / 2f
        fit()
        invalidate()
    }

    override fun onSizeChanged(w: Int, h: Int, oldw: Int, oldh: Int) = fit()

    private val resize = Runnable {
        if (width > 0 && height > 0 && font > 0) tab.resize(
            ((width - leftPad * 2) / cw).toInt().coerceIn(2, 500),
            ((height - topPad * 2) / ch).toInt().coerceIn(1, 300),
        )
    }

    private fun fit() {
        removeCallbacks(resize)
        postDelayed(resize, 80)
    }

    private val sync = Runnable { refresh() }

    // crates/airhand-mobile/src/terminal/frame.rs: u16 fields, u32 ARGB, UTF-8 runs.
    private fun readFrame() {
        if (tab.screen == 0L) return
        val bytes = Native.screenFrame(tab.screen, full || screen != tab.screen)
        if (bytes == null) {
            postInvalidateOnAnimation()
            return
        }
        screen = tab.screen
        full = false
        dirty = false
        val b = ByteBuffer.wrap(bytes).order(ByteOrder.LITTLE_ENDIAN)
        fun word() = b.short.toInt() and 65535
        word() // columns
        val rows = word()
        cursorX = word()
        cursorY = word()
        flags = word()
        offset = word()
        history = word()
        tab.scrolledBack.value = offset > 0
        while (lines.size > rows) lines.removeAt(lines.lastIndex)
        while (lines.size < rows) lines.add(ArrayList())
        while (b.hasRemaining()) {
            val row = lines[word()]
            row.clear()
            repeat(word()) {
                val x = word()
                val cells = word()
                val fg = b.int
                val bg = b.int
                val style = word()
                val len = word()
                val text = String(bytes, b.position(), len, Charsets.UTF_8)
                b.position(b.position() + len)
                row.add(Run(x, cells, fg, bg, style, text))
            }
        }
        removeCallbacks(sync)
        if (flags and 16 != 0) postDelayed(sync, 160)
        updateBlink()
    }

    override fun onDraw(canvas: Canvas) {
        if (dirty) readFrame()
        val visible = (height - inset).coerceAtLeast(1).toFloat()
        val last = if (offset > 0) lines.lastIndex else cursorY
        shift = (topPad + (last + 1) * ch + 3 * dp - visible).coerceIn(0f, inset.toFloat())
        canvas.save()
        canvas.clipRect(0f, 0f, width.toFloat(), visible)
        canvas.translate(leftPad, topPad - shift)
        for (y in lines.indices) {
            val top = y * ch
            if (top + ch < shift - topPad || top >= visible + shift) continue
            val row = lines[y]
            for (i in row.indices) {
                val r = row[i]
                val x = r.x * cw
                val w = r.cells * cw
                if (r.bg != BG) {
                    fill.color = r.bg
                    canvas.drawRect(x, top, x + w, top + ch, fill)
                }
                pen.typeface = faces[r.style and 3]
                pen.isUnderlineText = r.style and 4 != 0
                pen.isStrikeThruText = r.style and 8 != 0
                pen.color = r.fg
                // Fallback fonts (CJK / emoji) can be wider than their terminal cells.
                if (r.text.isNotEmpty() && r.text[0].code > 127) {
                    pen.textScaleX = minOf(1f, w / pen.measureText(r.text).coerceAtLeast(1f))
                }
                canvas.drawText(r.text, x, top + baseline, pen)
                pen.textScaleX = 1f
            }
        }
        if (blinkOn && flags and 3 != 0) {
            val x = cursorX * cw
            val y = cursorY * ch
            fill.color = 0xbbaab8ff.toInt()
            val shape = flags and 3
            canvas.drawRect(x, if (shape == 2) y + ch - 2 * dp else y, x + if (shape == 3) 2 * dp else cw, y + ch, fill)
        }
        canvas.restore()
        if (offset > 0 && history > 0) {
            val h = maxOf(12 * dp, visible * lines.size / (history + lines.size))
            val y = (visible - h) * (1f - offset.toFloat() / history)
            fill.color = 0x99aab8ff.toInt()
            canvas.drawRect(width - 3 * dp, y, width.toFloat(), y + h, fill)
        }
    }

    private var rest = 0f
    private var multi = false
    private var pinchFont = 0f
    private val scale = ScaleGestureDetector(context, object : ScaleGestureDetector.SimpleOnScaleGestureListener() {
        override fun onScaleBegin(detector: ScaleGestureDetector): Boolean {
            pinchFont = font.toFloat()
            return true
        }
        override fun onScale(detector: ScaleGestureDetector): Boolean {
            pinchFont *= detector.scaleFactor
            tab.session.setFont(pinchFont.roundToInt())
            return true
        }
    }).apply { isQuickScaleEnabled = false }

    private fun scroll(dy: Float, x: Float, y: Float) {
        rest += dy
        val n = (rest / ch).toInt()
        if (n == 0) return
        rest -= n * ch
        scrollLines(n, x, y)
    }

    private fun scrollLines(n: Int, x: Float, y: Float) {
        tab.scroll(n, ((x - leftPad) / cw).toInt().coerceAtLeast(0), ((y + shift - topPad) / ch).toInt().coerceAtLeast(0))
    }

    private val wheel = TerminalWheel()
    private var pointerX = 0f
    private var pointerY = 0f

    private fun wheelBy(lines: Float, x: Float, y: Float) {
        if (lines == 0f) return
        scroller.forceFinished(true)
        val n = wheel.add(lines)
        if (n != 0) scrollLines(n, x, y)
    }

    override fun onGenericMotionEvent(event: MotionEvent): Boolean {
        if (touchpadScroll(event)) return true
        if (event.actionMasked == MotionEvent.ACTION_SCROLL) {
            val steps = event.getAxisValue(MotionEvent.AXIS_VSCROLL)
            if (steps != 0f) {
                // 本地历史一格三行；鼠标模式和全屏程序一格只发一次，由程序决定滚多远。
                wheelBy(steps * (if (flags and 8 == 0) 3 else 1), event.x, event.y)
                return true
            }
        }
        return super.onGenericMotionEvent(event)
    }

    override fun onHoverEvent(event: MotionEvent): Boolean {
        if (touchpadScroll(event)) return true
        pointerX = event.x
        pointerY = event.y
        return super.onHoverEvent(event)
    }

    // Android 14+ 的实体触控板也可能发一串合成触摸。坐标是手指位置，用上次的指针位置发滚轮。
    private fun touchpadScroll(event: MotionEvent): Boolean {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.UPSIDE_DOWN_CAKE) return false
        return handleTouchpadScroll(event.actionMasked, event.classification) {
            val axis = MotionEvent.AXIS_GESTURE_SCROLL_Y_DISTANCE
            var dy = event.getAxisValue(axis)
            for (i in 0 until event.historySize) dy += event.getHistoricalAxisValue(axis, i)
            wheelBy(-dy / ch, pointerX, pointerY)
        }
    }

    private val scroller = OverScroller(context)
    private var previousY = 0
    private val gestures = GestureDetector(context, object : GestureDetector.SimpleOnGestureListener() {
        override fun onDown(e: MotionEvent) = true
        override fun onSingleTapUp(e: MotionEvent) = performClick()
        override fun onLongPress(e: MotionEvent) {
            if (!multi) tab.gestures.tryEmit(TerminalSession.Gesture.LONG_PRESS)
        }
        override fun onScroll(e1: MotionEvent?, e2: MotionEvent, distanceX: Float, distanceY: Float): Boolean {
            if (!multi) scroll(-distanceY, e2.x, e2.y)
            return true
        }
        override fun onFling(e1: MotionEvent?, e2: MotionEvent, velocityX: Float, velocityY: Float): Boolean {
            if (multi || flags and 8 != 0) return false
            previousY = 0
            scroller.fling(0, 0, 0, velocityY.toInt(), 0, 0, -(offset * ch).toInt(), ((history - offset) * ch).toInt())
            postInvalidateOnAnimation()
            return true
        }
    })

    override fun computeScroll() {
        if (flags and 8 != 0 || !scroller.computeScrollOffset()) return
        val y = scroller.currY
        scroll((y - previousY).toFloat(), 0f, 0f)
        previousY = y
        postInvalidateOnAnimation()
    }

    override fun performClick(): Boolean {
        super.performClick()
        if (!multi) tab.gestures.tryEmit(TerminalSession.Gesture.TAP)
        return true
    }

    override fun onTouchEvent(event: MotionEvent): Boolean {
        if (touchpadScroll(event)) return true
        if (event.actionMasked == MotionEvent.ACTION_DOWN) {
            multi = false
            rest = 0f
            scroller.forceFinished(true)
        }
        if (event.pointerCount > 1) multi = true
        scale.onTouchEvent(event)
        gestures.onTouchEvent(event)
        return true
    }

    private companion object {
        val BG = 0xff0b0d14.toInt()
    }
}

/** 高精度滚轮和触控板的不足一行部分留到下一次，不和触摸拖动、惯性滚动混用。 */
internal class TerminalWheel {
    private var rest = 0f

    fun add(lines: Float): Int {
        if (!lines.isFinite()) return 0
        if (rest * lines < 0f) rest = 0f
        rest += lines
        val n = rest.toInt()
        rest -= n
        return n
    }
}
