package io.usbridge.client

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.PixelFormat
import android.graphics.RectF
import android.os.Build
import android.os.SystemClock
import android.util.Log
import android.view.Gravity
import android.view.HapticFeedbackConstants
import android.view.MotionEvent
import android.view.View
import android.view.WindowInsets
import android.view.WindowManager
import androidx.core.view.WindowInsetsCompat
import org.json.JSONObject
import kotlin.math.hypot
import kotlin.math.min

/**
 * Game controls overlay (Go: internal/gui/touchctl, controller/touch_overlay*.go).
 *
 * The video is a setZOrderOnTop SurfaceView (VulkanOverlayBridge), so no
 * view of the activity window can draw above it. The overlay is therefore
 * its own panel window over the video rect. It owns every touch in that
 * rect: presses on controls and on the free area all go to Go through
 * nativeTouch, which turns them into keys / mouse / pad input. This side
 * only draws and hit-tests; it redraws on state changes only, and it never
 * touches the video surface, so the renderer pays nothing for it.
 */
object TouchOverlayBridge {
    private const val TAG = "TouchOverlay"

    @JvmStatic
    external fun nativeTouch(id: Int, phase: Int, x: Float, y: Float, ctl: Int, viewW: Float, viewH: Float)

    /** Long press on the overlay's menu button: Go opens the layout menu. */
    @JvmStatic
    external fun nativeMenuLongPress()

    private var view: OverlayView? = null
    private var lastRect = intArrayOf(0, 0, 1, 1)

    @JvmStatic
    fun show(json: String, x: Int, y: Int, w: Int, h: Int) {
        val activity = MainActivity.getInstance() ?: return
        activity.runOnUiThread {
            lastRect = intArrayOf(x, y, w, h)
            val existing = view
            if (existing != null) {
                existing.setLayout(json)
                applyRect(activity, existing)
                return@runOnUiThread
            }
            val token = activity.window?.decorView?.windowToken
            if (token == null) {
                Log.w(TAG, "show: activity window has no token yet")
                return@runOnUiThread
            }
            val v = OverlayView(activity)
            v.setLayout(json)
            val lp = WindowManager.LayoutParams(
                WindowManager.LayoutParams.TYPE_APPLICATION_PANEL,
                WindowManager.LayoutParams.FLAG_NOT_FOCUSABLE or
                    WindowManager.LayoutParams.FLAG_NOT_TOUCH_MODAL or
                    WindowManager.LayoutParams.FLAG_LAYOUT_NO_LIMITS or
                    WindowManager.LayoutParams.FLAG_LAYOUT_IN_SCREEN or
                    WindowManager.LayoutParams.FLAG_SPLIT_TOUCH or
                    WindowManager.LayoutParams.FLAG_HARDWARE_ACCELERATED,
                PixelFormat.TRANSLUCENT,
            )
            lp.token = token
            lp.gravity = Gravity.TOP or Gravity.START
            lp.title = "USBridgeTouchOverlay"
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
                lp.layoutInDisplayCutoutMode =
                    WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES
            }
            fillRect(activity, lp)
            try {
                activity.windowManager.addView(v, lp)
                view = v
                Log.i(TAG, "show: ${lp.width}x${lp.height} at (${lp.x},${lp.y})")
            } catch (e: Exception) {
                Log.e(TAG, "show: addView failed", e)
            }
        }
    }

    @JvmStatic
    fun setLayout(json: String) {
        val activity = MainActivity.getInstance() ?: return
        activity.runOnUiThread { view?.setLayout(json) }
    }

    @JvmStatic
    fun setRect(x: Int, y: Int, w: Int, h: Int) {
        val activity = MainActivity.getInstance() ?: return
        activity.runOnUiThread {
            lastRect = intArrayOf(x, y, w, h)
            view?.let { applyRect(activity, it) }
        }
    }

    @JvmStatic
    fun hide() {
        val activity = MainActivity.getInstance() ?: return
        activity.runOnUiThread {
            val v = view ?: return@runOnUiThread
            view = null
            v.cancelAll()
            try {
                activity.windowManager.removeViewImmediate(v)
            } catch (e: Exception) {
                Log.w(TAG, "hide: removeView failed", e)
            }
        }
    }

    /** Lets taps fall through the overlay window (soft keyboard up). */
    fun setTouchable(v: View, touchable: Boolean) {
        val activity = MainActivity.getInstance() ?: return
        val lp = v.layoutParams as? WindowManager.LayoutParams ?: return
        lp.flags = if (touchable) {
            lp.flags and WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE.inv()
        } else {
            lp.flags or WindowManager.LayoutParams.FLAG_NOT_TOUCHABLE
        }
        try {
            activity.windowManager.updateViewLayout(v, lp)
        } catch (e: Exception) {
            Log.w(TAG, "setTouchable: updateViewLayout failed", e)
        }
    }

    /** The rect from Go is relative to the decor view (like the video SurfaceView's margins). */
    private fun fillRect(activity: MainActivity, lp: WindowManager.LayoutParams) {
        val loc = IntArray(2)
        activity.window?.decorView?.getLocationOnScreen(loc)
        lp.x = loc[0] + lastRect[0]
        lp.y = loc[1] + lastRect[1]
        lp.width = lastRect[2].coerceAtLeast(1)
        lp.height = lastRect[3].coerceAtLeast(1)
    }

    private fun applyRect(activity: MainActivity, v: View) {
        val lp = v.layoutParams as? WindowManager.LayoutParams ?: return
        fillRect(activity, lp)
        try {
            activity.windowManager.updateViewLayout(v, lp)
        } catch (e: Exception) {
            Log.w(TAG, "setRect: updateViewLayout failed", e)
        }
    }
}

private class OverlayCtl(
    val type: String,
    val x: Float,
    val y: Float,
    val size: Float,
    val w: Float,
    val h: Float,
    val label: String,
    val mode: String,
    val lock2tap: Boolean,
    val floating: Boolean,
) {
    // Visual state only; behaviour (and the source of truth) is in Go.
    var pressers = 0
    var latched = false
    var lastDown = 0L
    var knobX = 0f
    var knobY = 0f
    var baseX = Float.NaN
    var baseY = Float.NaN
}

@SuppressLint("ViewConstructor")
private class OverlayView(context: Context) : View(context) {
    private val density = resources.displayMetrics.density
    private var ctls: List<OverlayCtl> = emptyList()
    private var opacity = 0.6f
    private var minimized = false
    private val owner = HashMap<Int, Int>() // pointer id -> control index (-1 free, -2 menu)

    // Menu button: a tap folds the controls away, a long press asks Go for
    // the layout menu (pick / edit a profile).
    private var menuLongPressed = false
    private val menuLongPress = Runnable {
        menuLongPressed = true
        performHapticFeedback(HapticFeedbackConstants.LONG_PRESS)
        TouchOverlayBridge.nativeMenuLongPress()
    }

    private val fill = Paint(Paint.ANTI_ALIAS_FLAG)
    private val stroke = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        style = Paint.Style.STROKE
        strokeWidth = 2f * resources.displayMetrics.density
    }
    private val text = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        color = Color.WHITE
        textAlign = Paint.Align.CENTER
        isFakeBoldText = true
    }
    private val rect = RectF()

    init {
        isFocusable = false
        setLayerType(LAYER_TYPE_HARDWARE, null)
    }

    fun setLayout(json: String) {
        cancelAll()
        try {
            val o = JSONObject(json)
            opacity = o.optDouble("opacity", 0.6).toFloat().coerceIn(0.1f, 1f)
            val arr = o.optJSONArray("controls")
            val out = ArrayList<OverlayCtl>()
            if (arr != null) {
                for (i in 0 until arr.length()) {
                    val c = arr.getJSONObject(i)
                    out.add(
                        OverlayCtl(
                            type = c.optString("type"),
                            x = c.optDouble("x", 0.5).toFloat(),
                            y = c.optDouble("y", 0.5).toFloat(),
                            size = c.optDouble("size", 64.0).toFloat(),
                            w = c.optDouble("w", 0.0).toFloat(),
                            h = c.optDouble("h", 0.0).toFloat(),
                            label = c.optString("label"),
                            mode = c.optString("mode"),
                            lock2tap = c.optBoolean("lock2tap"),
                            floating = c.optBoolean("floating"),
                        ),
                    )
                }
            }
            ctls = out
        } catch (e: Exception) {
            Log.e("TouchOverlay", "bad layout json", e)
            ctls = emptyList()
        }
        invalidate()
    }

    /** Ends every pointer (Go releases its side on hide / layout change itself). */
    fun cancelAll() {
        removeCallbacks(menuLongPress)
        for ((id, ci) in owner) {
            if (ci != -2) send(id, PHASE_CANCEL, 0f, 0f, -1)
        }
        owner.clear()
        for (c in ctls) {
            c.pressers = 0
            c.latched = false
            c.baseX = Float.NaN
        }
    }

    // Safe area inside the window: the navigation bar (reserved even while
    // immersive hides it, so controls don't jump when it swipes in) and the
    // camera cutout. Controls are laid out, hit-tested and reported to Go
    // relative to this area.
    private var insL = 0
    private var insT = 0
    private var insR = 0
    private var insB = 0
    private var imeVisible = false

    private val cw get() = (width - insL - insR).coerceAtLeast(1)
    private val ch get() = (height - insT - insB).coerceAtLeast(1)

    override fun onApplyWindowInsets(insets: WindowInsets): WindowInsets {
        val c = WindowInsetsCompat.toWindowInsetsCompat(insets, this)
        val bars = c.getInsetsIgnoringVisibility(WindowInsetsCompat.Type.navigationBars())
        val cut = c.getInsets(WindowInsetsCompat.Type.displayCutout())
        insL = maxOf(bars.left, cut.left)
        insT = maxOf(bars.top, cut.top)
        insR = maxOf(bars.right, cut.right)
        insB = maxOf(bars.bottom, cut.bottom)
        // The panel sits above the soft keyboard: step aside while it is
        // up, or the controls would cover the keys and eat their taps.
        val ime = c.isVisible(WindowInsetsCompat.Type.ime())
        if (ime != imeVisible) {
            imeVisible = ime
            if (ime) cancelAll()
            TouchOverlayBridge.setTouchable(this, !ime)
            visibility = if (ime) INVISIBLE else VISIBLE
        }
        invalidate()
        return insets
    }

    private fun cx(c: OverlayCtl) = insL + c.x * cw
    private fun cy(c: OverlayCtl) = insT + c.y * ch
    private fun radius(c: OverlayCtl) = c.size * density / 2f

    private fun hit(px: Float, py: Float): Int {
        for (i in ctls.indices.reversed()) {
            val c = ctls[i]
            if (minimized && c.type != "menu") continue
            if (c.type == "lookpad") {
                val hw = c.w * density / 2f
                val hh = c.h * density / 2f
                if (px in cx(c) - hw..cx(c) + hw && py in cy(c) - hh..cy(c) + hh) return i
                continue
            }
            // Sticks get a generous zone so a thumb landing off-centre still grabs them.
            val slack = if (c.type == "joystick" || c.type == "pad_stick") 1.4f else 1.15f
            if (hypot(px - cx(c), py - cy(c)) <= radius(c) * slack) return i
        }
        return -1
    }

    private fun send(id: Int, phase: Int, px: Float, py: Float, ctl: Int) {
        TouchOverlayBridge.nativeTouch(id, phase, (px - insL) / density, (py - insT) / density, ctl, cw / density, ch / density)
    }

    @SuppressLint("ClickableViewAccessibility")
    override fun onTouchEvent(ev: MotionEvent): Boolean {
        when (ev.actionMasked) {
            MotionEvent.ACTION_DOWN, MotionEvent.ACTION_POINTER_DOWN -> {
                val idx = ev.actionIndex
                val id = ev.getPointerId(idx)
                val px = ev.getX(idx)
                val py = ev.getY(idx)
                val ci = hit(px, py)
                if (ci >= 0 && ctls[ci].type == "menu") {
                    owner[id] = -2
                    menuLongPressed = false
                    removeCallbacks(menuLongPress)
                    postDelayed(menuLongPress, MENU_LONG_PRESS_MS)
                    return true
                }
                owner[id] = ci
                if (ci >= 0) visualDown(ctls[ci], px, py)
                send(id, PHASE_DOWN, px, py, ci)
            }
            MotionEvent.ACTION_MOVE -> {
                var dirty = false
                for (i in 0 until ev.pointerCount) {
                    val id = ev.getPointerId(i)
                    val ci = owner[id] ?: continue
                    if (ci == -2) continue
                    val px = ev.getX(i)
                    val py = ev.getY(i)
                    if (ci >= 0) dirty = visualMove(ctls[ci], px, py) || dirty
                    send(id, PHASE_MOVE, px, py, ci)
                }
                if (dirty) invalidate()
            }
            MotionEvent.ACTION_UP, MotionEvent.ACTION_POINTER_UP, MotionEvent.ACTION_CANCEL -> {
                val cancel = ev.actionMasked == MotionEvent.ACTION_CANCEL
                val indices = if (cancel) (0 until ev.pointerCount).toList() else listOf(ev.actionIndex)
                for (idx in indices) {
                    val id = ev.getPointerId(idx)
                    val ci = owner.remove(id) ?: continue
                    val px = ev.getX(idx)
                    val py = ev.getY(idx)
                    if (ci == -2) {
                        removeCallbacks(menuLongPress)
                        if (!cancel && !menuLongPressed) {
                            minimized = !minimized
                            invalidate()
                        }
                        continue
                    }
                    if (ci >= 0) visualUp(ctls[ci])
                    send(id, if (cancel) PHASE_CANCEL else PHASE_UP, px, py, ci)
                }
            }
        }
        return true
    }

    private fun visualDown(c: OverlayCtl, px: Float, py: Float) {
        val now = SystemClock.uptimeMillis()
        when {
            c.mode == "toggle" -> c.latched = !c.latched
            c.latched -> c.latched = false // tap on a locked hold/turbo button unlocks it
            c.lock2tap && now - c.lastDown < 300 -> { c.latched = true; c.lastDown = 0 }
            else -> c.lastDown = now
        }
        c.pressers++
        if (c.type == "joystick" || c.type == "pad_stick") {
            if (c.floating) {
                c.baseX = px
                c.baseY = py
            }
            visualMove(c, px, py)
        }
        invalidate()
    }

    private fun visualMove(c: OverlayCtl, px: Float, py: Float): Boolean {
        if (c.type != "joystick" && c.type != "pad_stick") return false
        val bx = if (c.baseX.isNaN()) cx(c) else c.baseX
        val by = if (c.baseY.isNaN()) cy(c) else c.baseY
        var dx = px - bx
        var dy = py - by
        val r = radius(c)
        val d = hypot(dx, dy)
        if (d > r) {
            dx = dx / d * r
            dy = dy / d * r
        }
        c.knobX = dx
        c.knobY = dy
        return true
    }

    private fun visualUp(c: OverlayCtl) {
        if (c.pressers > 0) c.pressers--
        if (c.pressers == 0) {
            c.knobX = 0f
            c.knobY = 0f
            c.baseX = Float.NaN
            c.baseY = Float.NaN
        }
        invalidate()
    }

    override fun onDraw(canvas: Canvas) {
        val baseAlpha = (opacity * 255).toInt()
        for (c in ctls) {
            if (minimized && c.type != "menu") continue
            val active = c.pressers > 0 || c.latched
            val a = if (active) min(255, baseAlpha + 90) else baseAlpha
            val bx = if (c.baseX.isNaN()) cx(c) else c.baseX
            val by = if (c.baseY.isNaN()) cy(c) else c.baseY
            val r = radius(c)
            when (c.type) {
                "joystick", "pad_stick" -> {
                    fill.color = Color.argb(a * 2 / 5, 20, 20, 24)
                    canvas.drawCircle(bx, by, r, fill)
                    stroke.color = Color.argb(a, 255, 255, 255)
                    canvas.drawCircle(bx, by, r, stroke)
                    fill.color = Color.argb(a, if (active) 90 else 200, if (active) 170 else 200, 255)
                    canvas.drawCircle(bx + c.knobX, by + c.knobY, r * 0.42f, fill)
                    if (c.label.isNotEmpty()) drawLabel(canvas, c.label, bx, by - r - 4 * density, r * 0.5f, a)
                }
                "lookpad" -> {
                    val hw = c.w * density / 2f
                    val hh = c.h * density / 2f
                    rect.set(bx - hw, by - hh, bx + hw, by + hh)
                    fill.color = Color.argb(a / 4, 20, 20, 24)
                    canvas.drawRoundRect(rect, 16 * density, 16 * density, fill)
                    stroke.color = Color.argb(a / 2, 255, 255, 255)
                    canvas.drawRoundRect(rect, 16 * density, 16 * density, stroke)
                    drawLabel(canvas, c.label.ifEmpty { "◎" }, bx, by, min(hw, hh) * 0.4f, a)
                }
                else -> {
                    fill.color = if (active) Color.argb(a, 70, 140, 255) else Color.argb(a * 3 / 5, 20, 20, 24)
                    canvas.drawCircle(bx, by, r, fill)
                    stroke.color = Color.argb(a, 255, 255, 255)
                    canvas.drawCircle(bx, by, r, stroke)
                    drawLabel(canvas, if (c.type == "menu" && minimized) "🎮" else c.label, bx, by, r, a)
                }
            }
        }
    }

    private fun drawLabel(canvas: Canvas, s: String, x: Float, y: Float, r: Float, a: Int) {
        if (s.isEmpty()) return
        // Shrink long labels ("CTRL+G") to fit the button.
        text.textSize = r * 0.8f
        val tw = text.measureText(s)
        if (tw > r * 1.7f) text.textSize *= r * 1.7f / tw
        text.alpha = min(255, a + 60)
        canvas.drawText(s, x, y - (text.ascent() + text.descent()) / 2f, text)
    }

    companion object {
        const val PHASE_DOWN = 0
        const val PHASE_MOVE = 1
        const val PHASE_UP = 2
        const val PHASE_CANCEL = 3
        const val MENU_LONG_PRESS_MS = 450L
    }
}
