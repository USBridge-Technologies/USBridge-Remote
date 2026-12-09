package org.golang.app

import android.app.NativeActivity
import android.content.Context
import android.content.pm.ActivityInfo
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.text.Editable
import android.text.InputType
import android.text.TextWatcher
import android.text.method.DigitsKeyListener
import android.util.Log
import android.view.InputQueue
import android.view.KeyEvent
import android.view.SurfaceHolder
import android.view.KeyCharacterMap
import android.view.View
import android.view.WindowInsets
import android.view.WindowInsetsController
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputMethodManager
import android.widget.EditText
import android.widget.FrameLayout
import android.widget.TextView
import java.io.File

// Compatibility shim for builds where gomobile bind does not package the
// org.golang.app runtime classes into the consumed AAR.
open class GoNativeActivity : NativeActivity() {
    private var textEdit: EditText? = null
    private var defaultKeyListener: android.text.method.KeyListener? = null
    private var ignoreKey = false
    private var keyboardUp = false

    /** Fyne Entry / sticky IME asked the driver to show the soft keyboard. */
    fun isNativeKeyboardUp(): Boolean = keyboardUp
    /** Last EditText contents while sticky IME is active (for LCP diff). */
    private var lastStickyText = " "

    init {
        goNativeActivity = this
    }

    // The input queue and surface NativeActivity last handed to Go for this
    // instance (see reattachNative).
    private var nativeInputQueue: InputQueue? = null
    private var nativeSurface: SurfaceHolder? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        liveActivity = this
        loadLibraryFromManifest()
        preloadNativeRuntime()
        // Before Go builds its first screen: DeX gets the desktop layout.
        io.usbridge.client.DesktopModeBridge.report(this)
        super.onCreate(savedInstanceState)
        applySystemChrome()
        setupEntry()
        setupSafeAreaInsets()
    }

    override fun onInputQueueCreated(queue: InputQueue) {
        nativeInputQueue = queue
        super.onInputQueueCreated(queue)
    }

    override fun onInputQueueDestroyed(queue: InputQueue) {
        if (nativeInputQueue === queue) nativeInputQueue = null
        super.onInputQueueDestroyed(queue)
    }

    override fun surfaceCreated(holder: SurfaceHolder) {
        nativeSurface = holder
        super.surfaceCreated(holder)
    }

    override fun surfaceDestroyed(holder: SurfaceHolder) {
        if (nativeSurface === holder) nativeSurface = null
        super.surfaceDestroyed(holder)
    }

    // A relaunch over a live instance (singleTask + clear-task: Samsung's
    // post-update "open" button, a launcher tap racing a restart) creates the
    // new activity before the old one is destroyed. Fyne's Go side keeps ONE
    // input queue and ONE window, so the old instance's teardown -- its
    // surface and input queue "destroyed" callbacks -- clears the NEW
    // instance's: no touch is read any more (ANR "Input dispatching timed
    // out") and the EGL surface is gone. Once the stale instance is down,
    // hand the live one's queue and surface to Go again.
    override fun onDestroy() {
        super.onDestroy()
        val live = liveActivity
        if (live === this) {
            liveActivity = null
        } else if (live != null && !live.isDestroyed) {
            Log.w(TAG, "stale activity destroyed under a live one: re-attaching the live one's input and surface")
            Handler(Looper.getMainLooper()).post { live.reattachNative() }
        }
    }

    private fun reattachNative() {
        if (isDestroyed) return
        nativeInputQueue?.let { super.onInputQueueCreated(it) }
        nativeSurface?.let { h ->
            if (!h.surface.isValid) return@let
            val f = h.surfaceFrame
            super.surfaceCreated(h)
            super.surfaceChanged(h, android.graphics.PixelFormat.RGBA_8888, f.width(), f.height())
            super.surfaceRedrawNeeded(h)
        }
    }

    open fun launchQRScanner() = Unit

    fun getTmpdir(): String = cacheDir.absolutePath

    private external fun keyboardTyped(text: String)
    private external fun keyboardDelete()
    private external fun backPressed()

    // Matches design.ColorGray900 (header) / ColorGray950 (footer + nav strip).
    private val headerBarColor = 0xFF181C1F.toInt()
    private val footerBarColor = 0xFF0B0F12.toInt()

    /**
     * While the mobile keyboard stack is open, report top/side insets as 0 and
     * hide the status bar so special keys sit in that band (safe-area lift).
     */
    @Volatile
    private var keyboardIgnoresTopSafeArea = false

    private fun applySystemChrome() {
        try {
            // Edge-to-edge so cutout/status insets are reported to Fyne instead
            // of being swallowed by a Fullscreen theme (top inset=0 under camera).
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                window.setDecorFitsSystemWindows(false)
            }
            window.statusBarColor = headerBarColor
            // Match AppFooter — the system nav band below Fyne's bottom inset
            // reads as a continuation of the footer, not a foreign grey strip.
            window.navigationBarColor = footerBarColor
            @Suppress("DEPRECATION")
            var flags = window.decorView.systemUiVisibility
            flags = flags or View.SYSTEM_UI_FLAG_LAYOUT_STABLE or
                View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN or
                View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION
            flags = flags and View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR.inv()
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                flags = flags and View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR.inv()
            }
            window.decorView.systemUiVisibility = flags
            applyImmersiveSystemBars(isLandscape())
        } catch (_: Throwable) {
        }
    }

    private fun isLandscape(): Boolean {
        return resources.configuration.orientation == Configuration.ORIENTATION_LANDSCAPE
    }

    // Landscape: hide status + nav bars (immersive sticky) so our Fyne chrome
    // owns the full screen. Portrait keeps system bars for the camera cutout,
    // except while the keyboard stack ignores the top safe area.
    private fun applyImmersiveSystemBars(landscape: Boolean) {
        try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                val controller = window.insetsController ?: return
                val status = WindowInsets.Type.statusBars()
                val nav = WindowInsets.Type.navigationBars()
                if (landscape) {
                    controller.hide(status or nav)
                    controller.systemBarsBehavior =
                        WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
                } else if (keyboardIgnoresTopSafeArea) {
                    // Free the status/cutout band for special keys; keep nav.
                    controller.hide(status)
                    controller.show(nav)
                    controller.systemBarsBehavior =
                        WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
                } else {
                    controller.show(status or nav)
                }
                return
            }
            @Suppress("DEPRECATION")
            var flags = window.decorView.systemUiVisibility
            if (landscape) {
                flags = flags or View.SYSTEM_UI_FLAG_FULLSCREEN or
                    View.SYSTEM_UI_FLAG_HIDE_NAVIGATION or
                    View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY
            } else if (keyboardIgnoresTopSafeArea) {
                flags = flags or View.SYSTEM_UI_FLAG_FULLSCREEN or
                    View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY
                flags = flags and View.SYSTEM_UI_FLAG_HIDE_NAVIGATION.inv()
            } else {
                flags = flags and View.SYSTEM_UI_FLAG_FULLSCREEN.inv() and
                    View.SYSTEM_UI_FLAG_HIDE_NAVIGATION.inv() and
                    View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY.inv()
            }
            @Suppress("DEPRECATION")
            window.decorView.systemUiVisibility = flags
        } catch (_: Throwable) {
        }
    }

    /**
     * Open keyboard stack: zero top/side safe insets and hide the status bar
     * so special keys own that band. Close stack: restore normal insets/bars.
     */
    fun setKeyboardIgnoresTopSafeArea(ignore: Boolean) {
        runOnUiThread {
            if (keyboardIgnoresTopSafeArea == ignore) {
                return@runOnUiThread
            }
            keyboardIgnoresTopSafeArea = ignore
            Log.i(TAG, "⌨️ keyboardIgnoresTopSafeArea=$ignore")
            applyImmersiveSystemBars(isLandscape())
            try {
                window.decorView.requestApplyInsets()
            } catch (_: Throwable) {
            }
            updateLayout()
        }
    }

    fun isKeyboardIgnoresTopSafeArea(): Boolean = keyboardIgnoresTopSafeArea

    // Fullscreen theme used to hide the status bar and report top inset=0 even
    // with a camera cutout, so Fyne laid content under the notch. Always fold
    // display-cutout + system-bars (incl. ignoring visibility) into the insets
    // we push to Go / InteractiveArea.
    private fun setupSafeAreaInsets() {
        val decor = window.decorView
        decor.setOnApplyWindowInsetsListener { v, insets ->
            pushSafeAreaInsets(insets)
            v.onApplyWindowInsets(insets)
        }
        decor.requestApplyInsets()
        // First layout may arrive before the listener fires.
        decor.post { updateLayout() }
    }

    private fun updateLayout() {
        try {
            val insets = window.decorView.rootWindowInsets ?: return
            pushSafeAreaInsets(insets)
        } catch (_: Throwable) {
        }
    }

    /** Set by MainActivity.setWindowFullscreen while the client is fullscreen. */
    @JvmField
    protected var captionInsetOff = false

    private fun pushSafeAreaInsets(insets: WindowInsets) {
        var top: Int
        var bottom: Int
        var left: Int
        var right: Int
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            val bars = insets.getInsetsIgnoringVisibility(
                WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout(),
            )
            val cutout = insets.getInsets(WindowInsets.Type.displayCutout())
            top = maxOf(bars.top, cutout.top)
            bottom = maxOf(bars.bottom, cutout.bottom)
            left = maxOf(bars.left, cutout.left)
            right = maxOf(bars.right, cutout.right)
        } else {
            @Suppress("DEPRECATION")
            top = insets.systemWindowInsetTop
            @Suppress("DEPRECATION")
            bottom = insets.systemWindowInsetBottom
            @Suppress("DEPRECATION")
            left = insets.systemWindowInsetLeft
            @Suppress("DEPRECATION")
            right = insets.systemWindowInsetRight
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
                val cutout = insets.displayCutout
                if (cutout != null) {
                    top = maxOf(top, cutout.safeInsetTop)
                    bottom = maxOf(bottom, cutout.safeInsetBottom)
                    left = maxOf(left, cutout.safeInsetLeft)
                    right = maxOf(right, cutout.safeInsetRight)
                }
            }
        }
        // Bottom inset stays 0 in portrait: Fyne paints under the nav chrome;
        // Connections grows its own footer pad instead of a system safe-zone.
        bottom = 0
        // Landscape immersive: zero ALL insets so Fyne chrome draws edge-to-
        // edge. Leaving cutout left/right pads painted only ColorNameBackground
        // (no header hairline / wrong footer tone) and shifted the layout.
        if (isLandscape()) {
            top = 0
            left = 0
            right = 0
            bottom = 0
        }
        // Keyboard stack open: drop top/side safe pad so special keys rise into
        // the former status-bar / cutout band (status bar is hidden separately).
        if (keyboardIgnoresTopSafeArea) {
            top = 0
            left = 0
            right = 0
        }
        // A desktop-mode window (Samsung DeX) has a caption bar over the top
        // of the edge-to-edge content: always keep clear of it, landscape or
        // not (the DeX window is landscape, so the header was hidden under
        // it). A phone has none: 0.
        // Not in the client's fullscreen: the video spans the whole window
        // there, and the offset moved the mouse off the host's pointer.
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R && !captionInsetOff) {
            try {
                top = maxOf(top, insets.getInsets(WindowInsets.Type.captionBar()).top)
            } catch (_: Throwable) {
            }
        }
        try {
            insetsChanged(top, bottom, left, right)
        } catch (_: Throwable) {
        }
    }

    override fun onMultiWindowModeChanged(isInMultiWindowMode: Boolean, newConfig: Configuration) {
        super.onMultiWindowModeChanged(isInMultiWindowMode, newConfig)
        io.usbridge.client.DesktopModeBridge.reportWindowMode(this)
    }

    override fun onConfigurationChanged(newConfig: Configuration) {
        super.onConfigurationChanged(newConfig)
        io.usbridge.client.DesktopModeBridge.report(this)
        io.usbridge.client.DesktopModeBridge.reportWindowMode(this)
        // Orientation / size class changes swap which edges are status vs
        // nav / cutout. Re-apply chrome and push fresh insets so the header
        // does not keep a stale portrait top pad in landscape (and vice versa).
        applySystemChrome()
        try {
            window.decorView.requestApplyInsets()
            window.decorView.post { updateLayout() }
        } catch (_: Throwable) {
        }
    }

    private external fun insetsChanged(top: Int, bottom: Int, left: Int, right: Int)

    private fun setupEntry() {
        runOnUiThread {
            if (textEdit != null) {
                return@runOnUiThread
            }

            val edit = EditText(goNativeActivity)
            edit.visibility = View.GONE
            edit.inputType = DEFAULT_INPUT_TYPE
            // Hidden IME bridge only — never a real form field. Autofill
            // dumping a saved password into this EditText on focus was
            // forwarding those chars into Fyne PasswordEntry via
            // keyboardTyped ("starts typing by itself" on Account sync
            // passphrase and other mobile entries).
            edit.importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO
            defaultKeyListener = edit.keyListener

            val layoutParams = FrameLayout.LayoutParams(
                FrameLayout.LayoutParams.WRAP_CONTENT,
                FrameLayout.LayoutParams.WRAP_CONTENT,
            )
            edit.layoutParams = layoutParams
            addContentView(edit, layoutParams)

            ignoreKey = true
            edit.setText(" ")
            edit.setSelection(edit.text.length)
            ignoreKey = false
            lastStickyText = " "

            edit.addTextChangedListener(object : TextWatcher {
                override fun onTextChanged(s: CharSequence, start: Int, before: Int, count: Int) {
                    if (ignoreKey || count <= 0) {
                        return
                    }
                    // Sticky IME uses afterTextChanged diff → KeyboardBridge.
                    if (io.usbridge.client.MainActivity.getInstance()?.isStickyIME() == true) {
                        return
                    }
                    keyboardTyped(s.subSequence(start, start + count).toString())
                }

                override fun beforeTextChanged(s: CharSequence, start: Int, count: Int, after: Int) {
                    if (ignoreKey || count <= 0) {
                        return
                    }
                    if (io.usbridge.client.MainActivity.getInstance()?.isStickyIME() == true) {
                        return
                    }
                    repeat(count) {
                        keyboardDelete()
                    }
                }

                override fun afterTextChanged(s: Editable) {
                    if (ignoreKey) {
                        return
                    }
                    if (s.length < 1) {
                        // Soft IME deleted the last local character (often our
                        // sentinel space). Mirror deletes to the host: typed
                        // chars after the sentinel, or one BKSP into remote
                        // text that never lived in this EditText.
                        val prev = lastStickyText
                        ignoreKey = true
                        edit.setText(" ")
                        edit.setSelection(edit.text.length)
                        ignoreKey = false
                        lastStickyText = " "
                        if (io.usbridge.client.MainActivity.getInstance()?.isStickyIME() == true) {
                            val del = when {
                                prev.startsWith(" ") -> {
                                    val typed = prev.length - 1
                                    if (typed > 0) typed else 1
                                }
                                prev.isEmpty() -> 1
                                else -> prev.length
                            }
                            Log.i(TAG, "⌨️ stickyIME empty-buffer del=$del (was '$prev')")
                            try {
                                io.usbridge.client.KeyboardBridge.onIMETextInput(del, "")
                            } catch (e: Exception) {
                                Log.e(TAG, "onIMETextInput failed", e)
                            }
                        }
                        return
                    }
                    if (io.usbridge.client.MainActivity.getInstance()?.isStickyIME() != true) {
                        return
                    }
                    val cur = s.toString()
                    val prev = lastStickyText
                    var i = 0
                    val lim = minOf(prev.length, cur.length)
                    while (i < lim && prev[i] == cur[i]) {
                        i++
                    }
                    val del = prev.length - i
                    val ins = cur.substring(i)
                    lastStickyText = cur
                    if (del > 0 || ins.isNotEmpty()) {
                        Log.i(TAG, "⌨️ stickyIME diff del=$del ins='$ins' (prev='$prev' cur='$cur')")
                        try {
                            io.usbridge.client.KeyboardBridge.onIMETextInput(del, ins)
                        } catch (e: Exception) {
                            Log.e(TAG, "onIMETextInput failed", e)
                        }
                    }
                }
            })

            textEdit = edit
        }
    }

    private fun doShowKeyboard(keyboardType: Int) {
        runOnUiThread {
            val edit = textEdit ?: return@runOnUiThread
            var imeOptions = EditorInfo.IME_FLAG_NO_ENTER_ACTION
            var inputType = DEFAULT_INPUT_TYPE
            var keys: String? = null

            when (keyboardType) {
                DEFAULT_KEYBOARD_CODE -> Unit
                SINGLELINE_KEYBOARD_CODE -> imeOptions = EditorInfo.IME_ACTION_DONE
                NUMBER_KEYBOARD_CODE -> {
                    imeOptions = EditorInfo.IME_ACTION_DONE
                    inputType = InputType.TYPE_CLASS_NUMBER or InputType.TYPE_NUMBER_VARIATION_NORMAL
                    keys = "0123456789.,-' "
                }
                PASSWORD_KEYBOARD_CODE -> {
                    imeOptions = EditorInfo.IME_ACTION_DONE
                    // Password + no-suggestions; avoid autofill/composition
                    // dumping into the Fyne Entry on focus (Account passphrase).
                    inputType = InputType.TYPE_CLASS_TEXT or
                        InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD or
                        InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
                }
                else -> Log.e(TAG, "unknown keyboard type, use default")
            }

            edit.imeOptions = imeOptions or EditorInfo.IME_FLAG_NO_FULLSCREEN
            // Visible-password + no-suggestions strongly reduces GBoard composition
            // (whole-word replaces) that caused duplicated host input.
            if (io.usbridge.client.MainActivity.getInstance()?.isStickyIME() == true) {
                inputType = InputType.TYPE_CLASS_TEXT or
                    InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD or
                    InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
            }
            edit.inputType = inputType
            edit.keyListener = if (keys != null) {
                DigitsKeyListener.getInstance(keys)
            } else {
                defaultKeyListener
            }
            edit.setOnEditorActionListener(TextView.OnEditorActionListener { _, actionId, event: KeyEvent? ->
                val sticky = io.usbridge.client.MainActivity.getInstance()?.isStickyIME() == true
                if (sticky) {
                    // Sticky (type 0) has NO_ENTER_ACTION: the IME's Enter
                    // arrives as IME_NULL with the key's down and up events.
                    // Press Enter once and keep the keyboard open.
                    if (event == null || event.action == KeyEvent.ACTION_DOWN) {
                        io.usbridge.client.KeyboardBridge.onIMETextInput(0, "\n")
                    }
                    return@OnEditorActionListener true
                }
                if (actionId == EditorInfo.IME_ACTION_DONE) {
                    keyboardTyped("\n")
                }
                false
            })

            ignoreKey = true
            edit.setText(" ")
            edit.setSelection(edit.text.length)
            ignoreKey = false
            lastStickyText = " "

            edit.visibility = View.VISIBLE
            edit.bringToFront()
            edit.requestFocus()
            val imm = getSystemService(Context.INPUT_METHOD_SERVICE) as? InputMethodManager
            imm?.showSoftInput(edit, 0)
        }
    }

    private fun doHideKeyboard() {
        val imm = getSystemService(Context.INPUT_METHOD_SERVICE) as? InputMethodManager
        val view = findViewById<View>(android.R.id.content)?.rootView
        if (imm != null && view != null) {
            imm.hideSoftInputFromWindow(view.windowToken, 0)
        }
        runOnUiThread {
            textEdit?.visibility = View.GONE
        }
    }

    override fun onBackPressed() {
        if (keyboardUp) {
            hideKeyboard()
            return
        }
        backPressed()
    }

    private fun preloadNativeRuntime() {
        val nativeDir = applicationInfo?.nativeLibraryDir ?: return
        val files = File(nativeDir)
            .listFiles { file -> file.isFile && file.name.endsWith(".so") }
            ?.sortedWith(compareBy<File>({ libraryLoadRank(it.name) }, { it.name }))
            ?: return

        for (file in files) {
            if (file.name == APP_LIBRARY) {
                continue
            }
            if (libraryLoadRank(file.name) > MAX_PRELOAD_RANK) {
                continue
            }
            try {
                System.load(file.absolutePath)
                Log.d(TAG, "Preloaded ${file.name}")
            } catch (e: UnsatisfiedLinkError) {
                Log.w(TAG, "Failed to preload ${file.name}", e)
            }
        }
    }

    private fun libraryLoadRank(name: String): Int = when (name) {
        "libc++_shared.so" -> 0
        "libgojni.so" -> 80
        else -> 70
    }

    companion object {
        private const val TAG = "GoNativeActivity"
        private const val APP_LIBRARY = "libUSBridge_Client.so"
        private const val MAX_PRELOAD_RANK = 50
        private const val DEFAULT_INPUT_TYPE = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
        private const val DEFAULT_KEYBOARD_CODE = 0
        private const val SINGLELINE_KEYBOARD_CODE = 1
        private const val NUMBER_KEYBOARD_CODE = 2
        private const val PASSWORD_KEYBOARD_CODE = 3
        @Volatile
        private var goNativeActivity: GoNativeActivity? = null
        /** The newest created instance (main thread). */
        private var liveActivity: GoNativeActivity? = null

        @JvmStatic
        fun getRune(deviceId: Int, keyCode: Int, metaState: Int): Int {
            return try {
                val rune = KeyCharacterMap.load(deviceId).get(keyCode, metaState)
                if (rune == 0) -1 else rune
            } catch (_: KeyCharacterMap.UnavailableException) {
                -1
            } catch (t: Throwable) {
                Log.e(TAG, "exception reading KeyCharacterMap", t)
                -1
            }
        }

        @JvmStatic
        fun showKeyboard(keyboardType: Int) {
            goNativeActivity?.doShowKeyboard(keyboardType)
            goNativeActivity?.keyboardUp = true
        }

        @JvmStatic
        fun hideKeyboard() {
            goNativeActivity?.doHideKeyboard()
            goNativeActivity?.keyboardUp = false
        }
    }

    private fun loadLibraryFromManifest() {
        try {
            val component = intent?.component
            if (component == null) {
                Log.e(TAG, "loadLibrary failed: intent.component is null")
                return
            }
            val ai: ActivityInfo = packageManager.getActivityInfo(
                component,
                PackageManager.GET_META_DATA,
            )
            val libName = ai.metaData?.getString("android.app.lib_name")
            if (libName.isNullOrBlank()) {
                Log.e(TAG, "loadLibrary: no manifest metadata found")
                return
            }
            System.loadLibrary(libName)
        } catch (t: Throwable) {
            Log.e(TAG, "loadLibrary failed", t)
        }
    }

}
