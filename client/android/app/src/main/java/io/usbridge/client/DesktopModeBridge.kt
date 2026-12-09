package io.usbridge.client

import android.app.Activity
import android.content.res.Configuration
import android.os.Build
import android.util.Log
import android.view.Display

/**
 * Tells Go whether the phone is in a desktop mode (Samsung DeX, or a
 * desk dock), where the client shows its desktop layout instead of the
 * phone one.
 */
object DesktopModeBridge {
    private const val TAG = "DesktopModeBridge"

    @JvmStatic
    external fun onDesktopModeChanged(enabled: Boolean)

    /** The window went in or out of fullscreen (also by the DeX caption button). */
    @JvmStatic
    external fun onWindowFullscreenChanged(fullscreen: Boolean)

    private var lastFullscreen: Boolean? = null

    /** Reports to Go when the desktop window enters or leaves fullscreen. */
    @JvmStatic
    fun reportWindowMode(activity: Activity) {
        if (!isDesktopMode(activity)) {
            lastFullscreen = null
            return
        }
        val fs = !activity.isInMultiWindowMode
        if (lastFullscreen == fs) return
        val first = lastFullscreen == null
        lastFullscreen = fs
        Log.i(TAG, "window fullscreen=$fs")
        if (first) return
        try {
            onWindowFullscreenChanged(fs)
        } catch (_: Throwable) {
        }
    }

    /** Detects the mode for [activity] and reports it to Go. */
    @JvmStatic
    fun report(activity: Activity) {
        val on = isDesktopMode(activity)
        Log.i(TAG, "desktop mode=$on display=${try { activity.display?.displayId } catch (_: Throwable) { null }}")
        try {
            onDesktopModeChanged(on)
        } catch (e: UnsatisfiedLinkError) {
            Log.w(TAG, "native library not loaded yet: $e")
        }
    }

    @JvmStatic
    fun isDesktopMode(activity: Activity): Boolean {
        debugOverride()?.let { return it }
        val config = activity.resources.configuration
        // Samsung's documented DeX check: Configuration.semDesktopModeEnabled
        // equals Configuration.SEM_DESKTOP_MODE_ENABLED.
        try {
            val cls = config.javaClass
            val enabled = cls.getField("SEM_DESKTOP_MODE_ENABLED").getInt(cls)
            val current = cls.getField("semDesktopModeEnabled").getInt(config)
            if (enabled == current) return true
        } catch (_: Throwable) {
        }
        // DeX on One UI 8 is Android's desktop windowing: the app runs on the
        // external monitor's display. (Not freeform alone: that is also the
        // phone's own pop-up window, which keeps the phone layout.)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            val display = try { activity.display } catch (_: Throwable) { null }
            if (display != null && display.displayId != Display.DEFAULT_DISPLAY) return true
        }
        return (config.uiMode and Configuration.UI_MODE_TYPE_MASK) == Configuration.UI_MODE_TYPE_DESK
    }

    /** `adb shell setprop debug.usbridge.desktop 1` (or 0) forces the mode, for testing. */
    private fun debugOverride(): Boolean? = try {
        val sp = Class.forName("android.os.SystemProperties")
        when (sp.getMethod("get", String::class.java).invoke(null, "debug.usbridge.desktop") as String) {
            "1" -> true
            "0" -> false
            else -> null
        }
    } catch (_: Throwable) {
        null
    }
}
