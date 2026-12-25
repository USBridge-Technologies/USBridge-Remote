package io.usbridge.client

import android.annotation.SuppressLint
import android.app.Activity
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.PixelFormat
import android.graphics.Typeface
import android.os.Build
import android.util.Log
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.view.WindowManager
import android.view.WindowManager.LayoutParams
import androidx.annotation.Keep
import org.json.JSONObject
import kotlin.math.max
import kotlin.math.min

/**
 * The controls for games. The video lies above the app's own window, so they have one that is above the video. It takes every finger on
 * the picture. What the fingers do is up to Rust (`usbridge_core::game`); this only draws.
 */
@Keep
class GameControls(private val activity: Activity) {
    companion object {
        private const val TAG = "GameControls"
        const val DOWN = 0
        const val MOVED = 1
        const val UP = 2
        const val LOST = 3

        init {
            // The activity has loaded it already; this is for `touch` to be found in it.
            System.loadLibrary("usbridge")
        }

        /** At a place in dp. Fills `marks` with what is to be drawn, [MARKS] numbers for each control. */
        @JvmStatic
        external fun touch(finger: Int, phase: Int, x: Float, y: Float, marks: FloatArray)
    }

    private var view: ControlsView? = null

    fun show(layout: String, x: Int, y: Int, width: Int, height: Int) {
        val shown = view
        val look = LayoutParams(
            LayoutParams.TYPE_APPLICATION_PANEL,
            LayoutParams.FLAG_NOT_FOCUSABLE or LayoutParams.FLAG_NOT_TOUCH_MODAL or LayoutParams.FLAG_LAYOUT_NO_LIMITS or
                LayoutParams.FLAG_LAYOUT_IN_SCREEN or LayoutParams.FLAG_SPLIT_TOUCH or LayoutParams.FLAG_HARDWARE_ACCELERATED,
            PixelFormat.TRANSLUCENT,
        )
        val window = activity.window.decorView
        look.token = window.windowToken ?: return
        look.gravity = Gravity.TOP or Gravity.START
        val corner = IntArray(2).also(window::getLocationOnScreen)
        look.x = corner[0] + x
        look.y = corner[1] + y
        look.width = max(width, 1)
        look.height = max(height, 1)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) look.layoutInDisplayCutoutMode = LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES
        try {
            if (shown != null) {
                shown.setLayout(layout)
                activity.windowManager.updateViewLayout(shown, look)
            } else {
                val fresh = ControlsView(activity).apply { setLayout(layout) }
                activity.windowManager.addView(fresh, look)
                view = fresh
            }
        } catch (error: WindowManager.BadTokenException) {
            Log.w(TAG, "the window is gone", error)
        }
    }

    fun hide() {
        view?.let(activity.windowManager::removeViewImmediate)
        view = null
    }
}

/** Numbers that Rust tells of a control: lit, the knob's place, and how far its middle moved. */
private const val MARKS = 5

private class Control(json: JSONObject) {
    val shape: String = json.getString("shape")
    val text: String = json.getString("text")
    val menu = json.getBoolean("menu")
    val strong = json.getBoolean("strong")
    val x = json.getDouble("x").toFloat()
    val y = json.getDouble("y").toFloat()
    val width = json.getDouble("width").toFloat()
    val height = json.getDouble("height").toFloat()
    val radius = json.getDouble("radius").toFloat()
}

/** Everything in it is in dp. */
@SuppressLint("ViewConstructor")
private class ControlsView(activity: Activity) : View(activity) {
    private val density = resources.displayMetrics.density
    private var controls = emptyList<Control>()
    private var looks = JSONObject()
    private var strength = 1f
    private var marks = FloatArray(0)
    private val fingers = HashSet<Int>()

    private val fill = Paint(Paint.ANTI_ALIAS_FLAG)
    private val edge = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.STROKE; strokeWidth = 1f }
    private val lines = Paint(Paint.ANTI_ALIAS_FLAG).apply { style = Paint.Style.STROKE; strokeWidth = 1.5f; strokeCap = Paint.Cap.ROUND }
    private val ink = Paint(Paint.ANTI_ALIAS_FLAG).apply { textAlign = Paint.Align.CENTER; typeface = Typeface.DEFAULT_BOLD }

    fun setLayout(layout: String) {
        looks = JSONObject(layout)
        strength = looks.getDouble("strength").toFloat()
        val list = looks.getJSONArray("controls")
        controls = List(list.length()) { Control(list.getJSONObject(it)) }
        marks = FloatArray(controls.size * MARKS)
        // Rust has let go of them, too.
        fingers.clear()
        invalidate()
    }

    @SuppressLint("ClickableViewAccessibility")
    override fun onTouchEvent(event: MotionEvent): Boolean {
        when (event.actionMasked) {
            MotionEvent.ACTION_DOWN, MotionEvent.ACTION_POINTER_DOWN -> {
                fingers += event.getPointerId(event.actionIndex)
                tell(event, event.actionIndex, GameControls.DOWN)
            }
            MotionEvent.ACTION_MOVE -> for (i in 0 until event.pointerCount) tell(event, i, GameControls.MOVED)
            MotionEvent.ACTION_UP, MotionEvent.ACTION_POINTER_UP -> tell(event, event.actionIndex, GameControls.UP)
            MotionEvent.ACTION_CANCEL -> for (i in 0 until event.pointerCount) tell(event, i, GameControls.LOST)
        }
        invalidate()
        return true
    }

    private fun tell(event: MotionEvent, index: Int, phase: Int) {
        val finger = event.getPointerId(index)
        if (finger !in fingers) return
        if (phase >= GameControls.UP) fingers -= finger
        GameControls.touch(finger, phase, event.getX(index) / density, event.getY(index) / density, marks)
    }

    private fun color(name: String, strength: Float): Int {
        val color = looks.getInt(name)
        return Color.argb(min(255, (Color.alpha(color) * strength).toInt()), Color.red(color), Color.green(color), Color.blue(color))
    }

    /** All of a control is inside. */
    private fun middle(share: Float, size: Float, all: Float) = if (size >= all) all / 2 else (share * all).coerceIn(size / 2, all - size / 2)

    override fun onDraw(canvas: Canvas) {
        canvas.scale(density, density)
        controls.forEachIndexed { i, control -> draw(canvas, control, i * MARKS) }
    }

    private fun draw(canvas: Canvas, control: Control, mark: Int) {
        val lit = marks[mark] != 0f
        val strength = if (lit) max(1f, strength) else strength
        val kind = if (lit) "Lit" else if (control.strong) "Strong" else ""
        val x = middle(control.x, control.width, width / density) + marks[mark + 3]
        val y = middle(control.y, control.height, height / density) + marks[mark + 4]
        val (halfWidth, halfHeight) = control.width / 2 to control.height / 2
        fill.color = color("fill$kind", strength)
        edge.color = color("edge$kind", strength)
        canvas.drawRoundRect(x - halfWidth, y - halfHeight, x + halfWidth, y + halfHeight, control.radius, control.radius, fill)
        canvas.drawRoundRect(x - halfWidth, y - halfHeight, x + halfWidth, y + halfHeight, control.radius, control.radius, edge)
        if (control.shape == "stick") {
            fill.color = color("knob", strength)
            canvas.drawCircle(x + marks[mark + 1], y + marks[mark + 2], halfWidth * 0.42f, fill)
        }
        if (control.menu) {
            lines.color = color("ink", strength)
            for (line in -1..1) canvas.drawLine(x - 6, y + line * 5, x + 6, y + line * 5, lines)
        } else if (control.text.isNotEmpty()) {
            ink.color = color("ink", strength)
            ink.textSize = (control.height * 0.3f).coerceIn(10f, 15f)
            // A long one such as "CTRL+G" is made to fit.
            val room = control.width - 6
            val wide = ink.measureText(control.text)
            if (wide > room) ink.textSize *= room / wide
            canvas.drawText(control.text, x, y - (ink.ascent() + ink.descent()) / 2, ink)
        }
    }
}
