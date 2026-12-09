package io.usbridge.client

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Rect
import android.net.ConnectivityManager
import android.net.Uri
import android.net.VpnService
import android.os.Build
import android.os.Bundle
import com.google.android.play.core.review.ReviewManagerFactory
import com.google.firebase.analytics.FirebaseAnalytics
import android.provider.MediaStore
import android.util.Log
import android.os.SystemClock
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.inputmethod.InputMethodManager
import android.window.OnBackInvokedCallback
import android.window.OnBackInvokedDispatcher
import androidx.browser.customtabs.CustomTabsIntent
import androidx.core.app.ActivityCompat
import androidx.core.content.ContextCompat
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import org.golang.app.GoNativeActivity
import java.net.NetworkInterface
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/**
 * Main Activity extending GoNativeActivity for Fyne
 * Handles SAF (Storage Access Framework) file picker results and QR code scanning
 */
class MainActivity : GoNativeActivity() {

    companion object {
        private const val TAG = "MainActivity"
        const val SAF_PICK_REQUEST_CODE = 1001
        const val FYNE_FILE_OPEN_REQUEST_CODE = 1002
        const val FYNE_FILE_SAVE_REQUEST_CODE = 1003
        const val CAMERA_REQUEST_CODE = 3001
        const val QR_SCAN_REQUEST_CODE = 4001
        const val VPN_PREPARE_REQUEST_CODE = 4501
        private const val CAMERA_PERMISSION_REQUEST_CODE = 5001
        private const val CAMERA_LAUNCH_PERMISSION_REQUEST_CODE = 5002

        // Singleton instance for accessing from Go via JNI
        @Volatile
        private var instance: MainActivity? = null

        @JvmStatic
        fun getInstance(): MainActivity? = instance

        /**
         * Called by Fyne's Android driver via JNI to open a file picker.
         * Fyne resolves this with GetStaticMethodID (see android.c in
         * fyne.io/fyne/v2/internal/driver/mobile/app) and aborts the whole
         * process the first time it invokes a method it couldn't resolve —
         * so this MUST be a static method matching that signature exactly,
         * not an instance method. Confirmed by device testing
         * (tests/test_android_ui_stress.sh): as an instance method the JNI
         * lookup failed silently at startup ("cannot find method showFileOpen
         * (Ljava/lang/String;)V"), which is otherwise invisible until
         * something actually triggers the file picker.
         */
        @JvmStatic
        fun showFileOpen(mimeType: String) {
            val activity = instance ?: return
            Log.i(TAG, "showFileOpen: mimeType=$mimeType")
            activity.runOnUiThread {
                val intent = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
                    addCategory(Intent.CATEGORY_OPENABLE)
                    type = mimeType.ifEmpty { "*/*" }
                    putExtra(Intent.EXTRA_MIME_TYPES, arrayOf(
                        "application/octet-stream",
                        "application/x-iso9660-image",
                        "application/x-raw-disk-image",
                        "application/x-cd-image"
                    ))
                }
                try {
                    activity.startActivityForResult(intent, FYNE_FILE_OPEN_REQUEST_CODE)
                } catch (e: Exception) {
                    Log.e(TAG, "showFileOpen: failed to start picker", e)
                    NbdBridge.onSAFPickerError("File picker unavailable: ${e.message}")
                }
            }
        }

        /** Same static-binding requirement as showFileOpen above. */
        @JvmStatic
        fun showFileSave(mimeType: String, filename: String) {
            val activity = instance ?: return
            Log.i(TAG, "showFileSave: mimeType=$mimeType, filename=$filename")
            activity.runOnUiThread {
                val intent = Intent(Intent.ACTION_CREATE_DOCUMENT).apply {
                    addCategory(Intent.CATEGORY_OPENABLE)
                    type = mimeType.ifEmpty { "*/*" }
                    putExtra(Intent.EXTRA_TITLE, filename)
                }
                try {
                    activity.startActivityForResult(intent, FYNE_FILE_SAVE_REQUEST_CODE)
                } catch (e: Exception) {
                    Log.e(TAG, "showFileSave: failed to start saver", e)
                }
            }
        }
    }

    /**
     * Called by Fyne's Android driver via JNI (instance GetMethodID) when it
     * needs to terminate the activity — e.g. the system back button routes
     * through Fyne's native code, which calls this to close the window.
     * This method did not exist at all before this fix: Fyne's JNI lookup
     * failed silently at startup ("cannot find method finishActivity ()V")
     * and the first time anything actually invoked it (reproduced 100% of
     * the time on the first back-button press in
     * tests/test_android_ui_stress.sh, phase 4) the JNI runtime aborted the
     * whole process with "mid == null" — a hard native crash, not a graceful
     * exit.
     */
    fun finishActivity() {
        finish()
    }

    // Camera capture result
    @Volatile
    private var capturedImageData: ByteArray? = null

    @Volatile
    private var vpnPermissionState: Int = 0

    /** When true, re-show the soft keyboard if Android dismisses it (system/auto mode). */
    @Volatile
    private var stickyIME: Boolean = false

    // Cached from setupIMEListener so Back can hide a form IME (Add/Edit
    // connection) before moveTaskToBack. lastImeHeightPx is max(IME, nav);
    // lastVisibleImeHeightPx is the uncovered strip below the visible frame.
    @Volatile private var lastImeHeightPx: Int = -1
    @Volatile private var lastNavBarHeightPx: Int = 0
    @Volatile private var lastVisibleImeHeightPx: Int = 0

    private val gyroSensorManager: GyroSensorManager by lazy { GyroSensorManager(this) }

    // Two-finger: mode locked at second-finger down by spacing.
    // Close → scroll only; far → pinch zoom only. Never both in one gesture.
    // One-finger canvas pan is the Control footer move button.
    private val gestureTracker: TwoFingerGestureTracker by lazy {
        val dm = resources.displayMetrics
        val minDimensionPx = minOf(dm.widthPixels, dm.heightPixels)
        TwoFingerGestureTracker(
            panZoomThresholdPx = minDimensionPx * 0.30f,
            onActiveChanged = { active ->
                GestureBridge.onViewportGestureStateChanged(active)
            },
            onPanZoom = { scale, focusX, focusY, dx, dy ->
                GestureBridge.onViewportGestureUpdate(scale, focusX, focusY, dx, dy)
            },
            onScroll = { scrollDy ->
                GestureBridge.onScrollGesture(scrollDy)
            },
        )
    }

    private lateinit var connectivityManager: ConnectivityManager
    private val networkCallback = object : ConnectivityManager.NetworkCallback() {
        override fun onAvailable(network: android.net.Network) {
            Log.i(TAG, "🌐 [NETWORK] Network available: $network")
            NetworkBridge.onNetworkChanged()
        }

        override fun onLost(network: android.net.Network) {
            Log.i(TAG, "🌐 [NETWORK] Network lost: $network")
            NetworkBridge.onNetworkChanged()
        }

        override fun onCapabilitiesChanged(network: android.net.Network, capabilities: android.net.NetworkCapabilities) {
            Log.d(TAG, "🌐 [NETWORK] Network capabilities changed: $network")
            // This is often triggered when WiFi signal strength changes or switching between 4G/5G
            // We notify Go to ensure Tailscale/netmon stays up to date
            NetworkBridge.onNetworkChanged()
        }
    }

    private val inputMethodReceiver = object : android.content.BroadcastReceiver() {
        override fun onReceive(context: android.content.Context?, intent: android.content.Intent?) {
            if (intent?.action == Intent.ACTION_INPUT_METHOD_CHANGED) {
                Log.d(TAG, "⌨️ [IME] Input method changed")
                reportLanguage()
            }
        }
    }


    private var lastReportedLang = ""

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        instance = this
        Log.i(TAG, "MainActivity created")
        // Parent paints status/nav to header/footer colors; re-apply after
        // Fyne's NativeActivity setup so OEM overlays don't reset them.
        window.statusBarColor = 0xFF181C1F.toInt()
        window.navigationBarColor = 0xFF0B0F12.toInt()
        setupIMEListener()

        connectivityManager = getSystemService(ConnectivityManager::class.java)
        connectivityManager.registerDefaultNetworkCallback(networkCallback)

        val filter = android.content.IntentFilter(Intent.ACTION_INPUT_METHOD_CHANGED)
        registerReceiver(inputMethodReceiver, filter)

        gyroSensorManager.start()

        clipboardManager.addPrimaryClipChangedListener { clipChangeCount++ }
        setupSystemBack()
    }

    private val reviewGate by lazy {
        InAppReviewGate(getSharedPreferences("in_app_review", MODE_PRIVATE))
    }
    private var reviewAskStarted = false

    override fun onResume() {
        super.onResume()
        // Back in the app (by hand or after the sign-in): nothing to keep alive.
        SignInKeepAliveService.stop(this)
        reviewGate.onForeground(SystemClock.elapsedRealtime())
        if (!reviewAskStarted && reviewGate.shouldAsk()) {
            reviewAskStarted = true
            reviewGate.markAsked()
            Log.i(TAG, "in-app review: asking (${reviewGate.status()})")
            window.decorView.post { requestInAppReview() }
        }
    }

    override fun onPause() {
        reviewGate.onBackground(SystemClock.elapsedRealtime())
        super.onPause()
    }

    // A usbridge:// link opened while the app is running (singleTask) comes
    // here, not to onCreate: getIntent() would keep returning the old intent.
    // Go picks it up once through takeOpenedUri (platform.TakeOpenedURL), so
    // the same link opened again is handled again.
    @Volatile private var openedUri: String? = null

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        val data = intent.data
        if (data != null && data.scheme == "usbridge") {
            Log.i(TAG, "link opened while running: ${data.scheme}://${data.host}")
            openedUri = data.toString()
        }
    }

    /** Called from Go via JNI. */
    fun takeOpenedUri(): String? {
        val u = openedUri
        openedUri = null
        return u
    }

    private fun requestInAppReview() {
        val manager = ReviewManagerFactory.create(this)
        Log.i(TAG, "in-app review: requesting flow")
        manager.requestReviewFlow().addOnCompleteListener { task ->
            if (!task.isSuccessful) {
                Log.w(TAG, "in-app review: request failed", task.exception)
                return@addOnCompleteListener
            }
            Log.i(TAG, "in-app review: launching flow")
            manager.launchReviewFlow(this@MainActivity, task.result).addOnCompleteListener {
                // Play does not say whether the user rated or the sheet was skipped.
                Log.i(TAG, "in-app review: flow finished")
            }
        }
    }

    // Gesture-nav Back on API 33+ never reaches onBackPressed; without this
    // Samsung just backgrounds the activity and fullscreen cannot be exited.
    private var backInvokedCallback: Any? = null
    @Volatile private var lastSystemBackAt = 0L

    private fun setupSystemBack() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) {
            return
        }
        val cb = OnBackInvokedCallback {
            handleSystemBack()
        }
        backInvokedCallback = cb
        onBackInvokedDispatcher.registerOnBackInvokedCallback(
            OnBackInvokedDispatcher.PRIORITY_OVERLAY,
            cb,
        )
        Log.i(TAG, "OnBackInvokedCallback registered")
    }

    /** True when Go consumed Back (fullscreen / keyboard / popup). */
    private fun handleSystemBack(): Boolean {
        val now = SystemClock.elapsedRealtime()
        if (now - lastSystemBackAt < 350) {
            return true
        }
        lastSystemBackAt = now
        // Predictive Back / 3-button nav is consumed here, so the IME never
        // sees KEYCODE_BACK on some OEMs. Hide the keyboard first; only the
        // next Back (no IME) may dismiss a popup or background the app.
        if (isSoftImeVisible()) {
            Log.i(TAG, "⬅️ System Back: hiding soft IME")
            hideSoftIme()
            return true
        }
        try {
            if (BackBridge.onSystemBack()) {
                Log.i(TAG, "⬅️ System Back consumed by Go")
                return true
            }
        } catch (e: Throwable) {
            Log.e(TAG, "⬅️ onSystemBack JNI failed: ${e.message}")
        }
        if (stickyIME || isKeyboardIgnoresTopSafeArea()) {
            Log.i(TAG, "⬅️ System Back: dismissing sticky IME")
            try {
                KeyboardBridge.onIMEUserDismissed()
            } catch (e: Exception) {
                Log.e(TAG, "⬅️ IME dismiss fallback failed: ${e.message}")
                stickyIME = false
                org.golang.app.GoNativeActivity.hideKeyboard()
            }
            return true
        }
        Log.i(TAG, "⬅️ System Back: moveTaskToBack")
        moveTaskToBack(true)
        return true
    }

    private fun isSoftImeVisible(): Boolean {
        if (isNativeKeyboardUp()) {
            return true
        }
        try {
            val insets = ViewCompat.getRootWindowInsets(window.decorView)
            if (insets != null && insets.isVisible(WindowInsetsCompat.Type.ime())) {
                return true
            }
        } catch (e: Exception) {
            Log.d(TAG, "⬅️ IME inset check failed: ${e.message}")
        }
        // Nav bar is ~20-50dp; a real GBoard/Samsung IME is well above 80px.
        return lastVisibleImeHeightPx > lastNavBarHeightPx + 80
    }

    private fun hideSoftIme() {
        if (stickyIME) {
            setStickyIME(false)
        } else {
            try {
                org.golang.app.GoNativeActivity.hideKeyboard()
            } catch (e: Exception) {
                Log.e(TAG, "⬅️ hideKeyboard failed: ${e.message}")
            }
            try {
                val imm = getSystemService(InputMethodManager::class.java)
                val token = (currentFocus ?: window.decorView).windowToken
                imm?.hideSoftInputFromWindow(token, 0)
            } catch (e: Exception) {
                Log.e(TAG, "⬅️ IMM hideSoftInput failed: ${e.message}")
            }
            currentFocus?.clearFocus()
        }
        try {
            KeyboardBridge.onIMEUserDismissed()
        } catch (e: Exception) {
            Log.e(TAG, "⬅️ onIMEUserDismissed failed: ${e.message}")
        }
    }

    private fun reportLanguage() {
        try {
            val imm = getSystemService(android.view.inputmethod.InputMethodManager::class.java)
            val ims = imm?.currentInputMethodSubtype
            
            var lang = ""
            if (ims != null) {
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.N) {
                    lang = ims.languageTag.ifEmpty { ims.locale }
                } else {
                    @Suppress("DEPRECATION")
                    lang = ims.locale
                }
            }
            
            if (lang.isEmpty()) {
                lang = java.util.Locale.getDefault().toString()
            }
            
            if (lang == lastReportedLang) return
            lastReportedLang = lang
            
            Log.i(TAG, "⌨️ [IME] Current language detected: $lang (subtype: ${ims?.mode}, extra: ${ims?.extraValue})")
            KeyboardBridge.onLanguageChanged(lang)
        } catch (e: Exception) {
            Log.e(TAG, "❌ [IME] Error reporting language", e)
        }
    }

    /**
     * Tracks the Android system keyboard (IME) height via ViewTreeObserver.
     *
     * With the Fullscreen theme, `windowSoftInputMode=adjustResize` doesn't work (an Android
     * limitation), so we manually measure the IME height in pixels and pass the exact value to
     * Go via KeyboardBridge.onIMEHeightChanged(). Go converts pixels to Fyne units
     * proportionally to screen height and sets the bottom margin under our keyboard panel.
     *
     * Additionally, when the IME hides (imeHeight becomes 0):
     *  - we call GoNativeActivity.hideKeyboard() to reset keyboardUp=false
     *    → otherwise the "Back" button doesn't exit fullscreen (it sees keyboardUp=true and
     *      hides the keyboard again instead)
     *  - this also sets textEdit.visibility=GONE, which triggers Fyne to relayout
     *    → otherwise in normal mode the layout doesn't return to place while the input field
     *      still has focus
     */
    private fun setupIMEListener() {
        val decorView = window.decorView

        // ViewCompat.getRootWindowInsets(decorView), called fresh from inside the global
        // layout listener below, can transiently return null or a stale/interim insets
        // object — e.g. right after the window is reattached, during a resize on
        // freeform/desktop-mode-capable devices, or while an insets animation (predictive
        // back, IME transition) is still in flight. Each global layout pass previously
        // fell back to `?: 0` on a null read, which was indistinguishable from "this device
        // genuinely has no nav bar" — silently reporting navBarHeight=0 for one frame and
        // pushing the click-to-type panel down onto the nav buttons until the next inset
        // dispatch (e.g. opening the IME) corrected it.
        //
        // setOnApplyWindowInsetsListener is the framework's authoritative, race-free signal
        // for "these are the current insets for this window" — cache the latest one here and
        // read from the cache below instead of re-querying decorView on every layout pass.
        var latestInsets: WindowInsetsCompat? = null
        ViewCompat.setOnApplyWindowInsetsListener(decorView) { _, insets ->
            latestInsets = insets
            insets
        }
        ViewCompat.requestApplyInsets(decorView)

        decorView.viewTreeObserver.addOnGlobalLayoutListener {
            val rect = Rect()
            decorView.getWindowVisibleDisplayFrame(rect)
            val screenHeight = decorView.height
            if (screenHeight == 0) return@addOnGlobalLayoutListener

            val visibleImeHeight = (screenHeight - rect.bottom).coerceAtLeast(0)

            // In edge-to-edge / fullscreen mode, getWindowVisibleDisplayFrame doesn't account
            // for the navigation bar (the window occupies the full screen). Read its height
            // from the last authoritatively-dispatched WindowInsets (see comment above) so the
            // toolbar with the buttons always sits above the visible nav bar without racing
            // against null/stale insets.
            val navBarHeight = (latestInsets ?: ViewCompat.getRootWindowInsets(decorView))
                ?.getInsets(WindowInsetsCompat.Type.navigationBars())
                ?.bottom ?: 0

            // Use the max of IME height or nav bar height.
            // This guarantees a correct margin both in normal mode and in fullscreen edge-to-edge mode.
            val imeHeight = maxOf(visibleImeHeight, navBarHeight)
            lastNavBarHeightPx = navBarHeight
            lastVisibleImeHeightPx = visibleImeHeight

            // Always check the language when the keyboard is open,
            // since switching layouts may not change the window height.
            if (imeHeight > 0) {
                reportLanguage()
            }

            if (imeHeight != lastImeHeightPx) {
                val wasKeyboardVisible = lastImeHeightPx > navBarHeight
                val isInitialLayout = lastImeHeightPx < 0
                lastImeHeightPx = imeHeight
                Log.d(TAG, "⌨️ [IME] height changed: imeHeight=$imeHeight (visible=$visibleImeHeight, navBar=$navBarHeight) screenHeight=$screenHeight")

                if (visibleImeHeight == 0 && wasKeyboardVisible) {
                    // Soft IME went away (system Back, GBoard ↓, focus loss, …).
                    // Always collapse our sticky + special-keys stack in Go —
                    // do not re-show: Back used to clear only the soft IME and
                    // leave the header keys + footer toggle stuck on.
                    Log.i(TAG, "⌨️ [IME] soft keyboard hidden — dismissing Go keyboard stack")
                    stickyIME = false
                    try {
                        org.golang.app.GoNativeActivity.hideKeyboard()
                    } catch (e: Exception) {
                        Log.e(TAG, "❌ [IME] hideKeyboard failed: ${e.message}")
                    }
                    currentFocus?.let {
                        Log.d(TAG, "⌨️ [IME] clearing focus from ${it.javaClass.simpleName}")
                        it.clearFocus()
                    }
                    try {
                        KeyboardBridge.onIMEUserDismissed()
                    } catch (e: Exception) {
                        Log.e(TAG, "❌ [IME] onIMEUserDismissed failed: ${e.message}")
                    }
                } else if (imeHeight == 0 && isInitialLayout) {
                    // First launch: Fyne uses the full canvas including the nav bar.
                    // hideKeyboard() forces Fyne to recompute the canvas size without the nav
                    // bar, so buttons and input fields start in the correct position.
                    // The delay gives Fyne time to finish initializing textEdit.
                    Log.d(TAG, "⌨️ [IME] first layout — scheduling initial hideKeyboard()")
                    decorView.postDelayed({
                        try {
                            org.golang.app.GoNativeActivity.hideKeyboard()
                            Log.d(TAG, "⌨️ [IME] initial hideKeyboard() done")
                        } catch (e: Exception) {
                            Log.e(TAG, "❌ [IME] initial hideKeyboard() failed: ${e.message}")
                        }
                    }, 600)
                }

                try {
                    KeyboardBridge.onIMEHeightChanged(imeHeight, screenHeight)
                } catch (e: Exception) {
                    Log.e(TAG, "❌ [IME] Error calling KeyboardBridge", e)
                }
            }
        }
    }

    override fun onDestroy() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            (backInvokedCallback as? OnBackInvokedCallback)?.let {
                onBackInvokedDispatcher.unregisterOnBackInvokedCallback(it)
            }
            backInvokedCallback = null
        }
        try {
            unregisterReceiver(inputMethodReceiver)
        } catch (e: Exception) {
            Log.e(TAG, "Failed to unregister input method receiver", e)
        }
        try {
            connectivityManager.unregisterNetworkCallback(networkCallback)
        } catch (e: Exception) {
            Log.e(TAG, "Failed to unregister network callback", e)
        }
        gyroSensorManager.stop()
        gestureTracker.cancel()
        super.onDestroy()
        // A relaunch creates the new instance before this one goes: keep it.
        if (instance === this) instance = null
        Log.i(TAG, "MainActivity destroyed")
    }

    override fun dispatchKeyEvent(event: KeyEvent): Boolean {
        // 3-button Back still arrives as KEYCODE_BACK. Consume it so Fyne
        // does not treat unfocused Back as finish()/GoBack.
        if (event.keyCode == KeyEvent.KEYCODE_BACK) {
            if (event.action == KeyEvent.ACTION_DOWN) {
                handleSystemBack()
            }
            return true
        }
        // In GyroMouse mode intercept volume buttons as LMB/RMB instead of changing volume.
        if (GyroBridge.isGyroMouseModeActive()) {
            when (event.keyCode) {
                KeyEvent.KEYCODE_VOLUME_UP -> {
                    GyroBridge.onVolumeButton(1, event.action == KeyEvent.ACTION_DOWN)
                    return true
                }
                KeyEvent.KEYCODE_VOLUME_DOWN -> {
                    GyroBridge.onVolumeButton(2, event.action == KeyEvent.ACTION_DOWN)
                    return true
                }
            }
        }
        return super.dispatchKeyEvent(event)
    }

    override fun dispatchTouchEvent(ev: MotionEvent): Boolean {
        gestureTracker.onTouchEvent(ev)
        return super.dispatchTouchEvent(ev)
    }

    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        val startTime = System.currentTimeMillis()
        val threadName = Thread.currentThread().name
        val threadId = Thread.currentThread().id

        Log.i(TAG, "═══════════════════════════════════════════════════════════════")
        Log.i(TAG, "🎯 [ACTIVITY-RESULT] onActivityResult called in MainActivity")
        Log.i(TAG, "📍 [ACTIVITY-RESULT] Thread: $threadName (ID: $threadId)")
        Log.i(TAG, "📍 [ACTIVITY-RESULT] Request code: $requestCode")
        Log.i(TAG, "📍 [ACTIVITY-RESULT] Result code: $resultCode")
        Log.i(TAG, "📍 [ACTIVITY-RESULT] Has data: ${data != null}")
        if (data != null) {
            Log.i(TAG, "📍 [ACTIVITY-RESULT] Data URI: ${data.data}")
        }
        Log.i(TAG, "═══════════════════════════════════════════════════════════════")

        super.onActivityResult(requestCode, resultCode, data)

        when (requestCode) {
            SAF_PICK_REQUEST_CODE -> {
                Log.i(TAG, "📤 [ACTIVITY-RESULT] Forwarding to NbdBridge.handleActivityResult()...")
                NbdBridge.handleActivityResult(requestCode, resultCode, data, contentResolver)
                val elapsed = System.currentTimeMillis() - startTime
                Log.i(TAG, "✅ [ACTIVITY-RESULT] NbdBridge.handleActivityResult() returned after ${elapsed}ms")
            }
            FYNE_FILE_OPEN_REQUEST_CODE -> {
                Log.i(TAG, "📤 [ACTIVITY-RESULT] Fyne showFileOpen result — forwarding to NbdBridge...")
                NbdBridge.handleActivityResult(SAF_PICK_REQUEST_CODE, resultCode, data, contentResolver)
                val elapsed = System.currentTimeMillis() - startTime
                Log.i(TAG, "✅ [ACTIVITY-RESULT] Fyne showFileOpen handled in ${elapsed}ms")
            }
            FYNE_FILE_SAVE_REQUEST_CODE -> {
                Log.i(TAG, "📤 [ACTIVITY-RESULT] Fyne showFileSave result: code=$resultCode, uri=${data?.data}")
            }
            CAMERA_REQUEST_CODE -> {
                Log.i(TAG, "📤 [ACTIVITY-RESULT] Handling camera result...")
                handleCameraResult(resultCode, data)
                val elapsed = System.currentTimeMillis() - startTime
                Log.i(TAG, "✅ [ACTIVITY-RESULT] Camera result handled in ${elapsed}ms")
            }
            QR_SCAN_REQUEST_CODE -> {
                Log.i(TAG, "📤 [ACTIVITY-RESULT] Handling QR scan result...")
                handleQRScanResult(resultCode, data)
                val elapsed = System.currentTimeMillis() - startTime
                Log.i(TAG, "✅ [ACTIVITY-RESULT] QR scan result handled in ${elapsed}ms")
            }
            VPN_PREPARE_REQUEST_CODE -> {
                val granted = resultCode == android.app.Activity.RESULT_OK
                vpnPermissionState = if (granted) 1 else -1
                Log.i(TAG, "🔐 [VPN] VpnService permission result: granted=$granted")
            }
            else -> {
                Log.d(TAG, "⏭️ [ACTIVITY-RESULT] Ignoring unknown request code: $requestCode")
            }
        }
    }

    fun requestVpnPermission() {
        vpnPermissionState = 0
        runOnUiThread {
            try {
                val intent = VpnService.prepare(this@MainActivity)
                if (intent == null) {
                    vpnPermissionState = 1
                    Log.i(TAG, "🔐 [VPN] Permission already granted")
                    return@runOnUiThread
                }
                Log.i(TAG, "🔐 [VPN] Requesting VpnService permission")
                startActivityForResult(intent, VPN_PREPARE_REQUEST_CODE)
            } catch (e: Exception) {
                vpnPermissionState = -1
                Log.e(TAG, "❌ [VPN] Failed to request VpnService permission", e)
            }
        }
    }

    fun openExternalUrl(rawUrl: String): Boolean {
        val latch = CountDownLatch(1)
        var opened = false

        runOnUiThread {
            try {
                // A Custom Tab: the sign-in shows over the app, in the user's
                // own browser (its cookies, so already signed in to Google),
                // and bringAppToFront closes it once the sign-in is done.
                // Browsers without Custom Tabs just open the link.
                val uri = Uri.parse(rawUrl)
                SignInKeepAliveService.start(this)
                try {
                    CustomTabsIntent.Builder().setShowTitle(true).build().launchUrl(this, uri)
                } catch (e: Exception) {
                    Log.w(TAG, "🌐 [BROWSER] Custom Tab failed, opening the browser", e)
                    startActivity(Intent(Intent.ACTION_VIEW, uri).apply {
                        addCategory(Intent.CATEGORY_BROWSABLE)
                    })
                }
                opened = true
                Log.i(TAG, "🌐 [BROWSER] External URL opened: $rawUrl")
            } catch (e: Exception) {
                Log.e(TAG, "❌ [BROWSER] Failed to open external URL: $rawUrl", e)
            } finally {
                latch.countDown()
            }
        }

        latch.await(5, TimeUnit.SECONDS)
        return opened
    }

    /**
     * Called from Go when the Tailscale sign-in finished: brings the app back
     * over the Custom Tab (or browser) it was opened in. MainActivity is
     * singleTask, so CLEAR_TOP also closes the Custom Tab sitting above it in
     * this task.
     */
    fun bringAppToFront() {
        runOnUiThread {
            SignInKeepAliveService.stop(this)
            try {
                startActivity(Intent(this, MainActivity::class.java).apply {
                    addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP)
                })
                Log.i(TAG, "🌐 [BROWSER] back to the app after sign-in")
            } catch (e: Exception) {
                Log.e(TAG, "❌ [BROWSER] could not bring the app back", e)
            }
        }
    }

    /**
     * Copies a file under the app's cache dir into the public Downloads
     * folder (MediaStore on Android 10+, so no storage permission). Returns
     * where it landed ("Downloads/<name>"), "" on failure. Used by the
     * benchmark's Save: the Fyne save dialog left a 0-byte file on Android.
     */
    fun saveToDownloads(path: String, name: String, mimeType: String): String {
        return try {
            val src = java.io.File(path)
            if (android.os.Build.VERSION.SDK_INT >= 29) {
                val values = android.content.ContentValues().apply {
                    put(MediaStore.MediaColumns.DISPLAY_NAME, name)
                    put(MediaStore.MediaColumns.MIME_TYPE, mimeType)
                    put(MediaStore.MediaColumns.RELATIVE_PATH, android.os.Environment.DIRECTORY_DOWNLOADS)
                }
                val uri = contentResolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values)
                    ?: return ""
                contentResolver.openOutputStream(uri)?.use { out ->
                    src.inputStream().use { it.copyTo(out) }
                } ?: return ""
                "Downloads/$name"
            } else {
                val dir = getExternalFilesDir(android.os.Environment.DIRECTORY_DOWNLOADS) ?: return ""
                dir.mkdirs()
                src.copyTo(java.io.File(dir, name), overwrite = true)
                java.io.File(dir, name).absolutePath
            }
        } catch (e: Exception) {
            Log.e(TAG, "saveToDownloads failed", e)
            ""
        }
    }

    /**
     * Opens the system share sheet (messengers, mail, ...) for a file under
     * the app's cache dir, through the FileProvider like clipboardSetFile.
     */
    fun shareFile(path: String, mimeType: String, title: String): Boolean {
        return try {
            val file = java.io.File(path)
            val uri = androidx.core.content.FileProvider.getUriForFile(
                this, "io.usbridge.client.fileprovider", file
            )
            val send = Intent(Intent.ACTION_SEND).apply {
                type = mimeType
                putExtra(Intent.EXTRA_STREAM, uri)
                putExtra(Intent.EXTRA_SUBJECT, file.name)
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            }
            val chooser = Intent.createChooser(send, title).apply {
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            }
            runOnUiThread { startActivity(chooser) }
            true
        } catch (e: Exception) {
            Log.e(TAG, "shareFile failed", e)
            false
        }
    }

    fun getActiveNetworkInterfaceName(): String? {
        return try {
            val connectivity = getSystemService(ConnectivityManager::class.java) ?: return null
            val activeNetwork = connectivity.activeNetwork ?: return null
            val linkProperties = connectivity.getLinkProperties(activeNetwork) ?: return null
            val ifName = linkProperties.interfaceName
            Log.i(TAG, "🌐 [NETWORK] Active interface: ${ifName ?: "null"}")
            ifName
        } catch (e: Exception) {
            Log.e(TAG, "❌ [NETWORK] Failed to get active interface name", e)
            null
        }
    }

    fun getInterfacesAsString(): String {
        return try {
            val lines = mutableListOf<String>()
            val interfaces = NetworkInterface.getNetworkInterfaces() ?: return ""
            while (interfaces.hasMoreElements()) {
                val iface = interfaces.nextElement() ?: continue
                val addrs = iface.interfaceAddresses
                    ?.mapNotNull { addr -> addr?.address?.hostAddress?.let { "$it/${addr.networkPrefixLength}" } }
                    ?.joinToString(" ")
                    ?: ""
                lines += listOf(
                    iface.name ?: "",
                    iface.index.toString(),
                    iface.mtu.toString(),
                    iface.isUp.toString(),
                    iface.supportsMulticast().toString(),
                    iface.isLoopback.toString(),
                    iface.isPointToPoint.toString(),
                    iface.supportsMulticast().toString(),
                ).joinToString(" ") + "|" + addrs
            }
            val result = lines.joinToString("\n")
            Log.i(TAG, "🌐 [NETWORK] Interfaces snapshot lines=${lines.size}")
            result
        } catch (e: Exception) {
            Log.e(TAG, "❌ [NETWORK] Failed to enumerate interfaces", e)
            ""
        }
    }

    // Binds a raw native socket fd to whichever active network can actually
    // route to destHost. Plain source-IP binding (Go's net.Dialer.LocalAddr)
    // picks an address but Android still routes the socket through whatever
    // network ConnectivityManager assigned to this app's UID -- e.g. mobile
    // data, even with a Wi-Fi-only address bound -- so a LAN destination on
    // Wi-Fi gets ENETUNREACH the moment mobile data is also up. This is the
    // Android equivalent of macOS's IP_BOUND_IF trick in direct_dialer_darwin.go.
    //
    // FileDescriptor's backing int can only be set reflectively -- there's no
    // public constructor/setter for an arbitrary fd -- but Network.bindSocket
    // only reads that int to do the actual (kernel-level) binding, so this
    // doesn't take ownership of or duplicate the fd; the Go side still owns
    // and closes it normally.
    fun bindSocketToBestNetwork(fd: Int, destHost: String): Boolean {
        return try {
            val connectivity = getSystemService(ConnectivityManager::class.java) ?: return false
            val destAddr = try {
                java.net.InetAddress.getByName(destHost)
            } catch (e: Exception) {
                null
            }

            var target: android.net.Network? = null
            var wifiFallback: android.net.Network? = null
            for (network in connectivity.allNetworks) {
                val caps = connectivity.getNetworkCapabilities(network) ?: continue
                if (!caps.hasCapability(android.net.NetworkCapabilities.NET_CAPABILITY_INTERNET)) continue
                val linkProperties = connectivity.getLinkProperties(network)
                // Match against the network's own assigned subnet (address +
                // prefix length), not LinkProperties.routes -- RouteInfo.matches()
                // also matches a plain default route (0.0.0.0/0), which every
                // network with internet access has, so it would happily "match"
                // a private LAN destination on the mobile network too and pick
                // whichever network happened to be listed first.
                if (destAddr != null && linkProperties != null &&
                    linkProperties.linkAddresses.any { isInSameSubnet(it.address, it.prefixLength, destAddr) }
                ) {
                    target = network
                    break
                }
                if (wifiFallback == null && caps.hasTransport(android.net.NetworkCapabilities.TRANSPORT_WIFI)) {
                    wifiFallback = network
                }
            }
            if (target == null) target = wifiFallback
            if (target == null) {
                Log.w(TAG, "🔗 [NETBIND] No network with a route to $destHost")
                return false
            }

            val fdField = java.io.FileDescriptor::class.java.getDeclaredField("descriptor")
            fdField.isAccessible = true
            val fileDescriptor = java.io.FileDescriptor()
            fdField.set(fileDescriptor, fd)

            target.bindSocket(fileDescriptor)
            Log.i(TAG, "🔗 [NETBIND] Bound fd=$fd to network for dest=$destHost")
            true
        } catch (e: Exception) {
            Log.e(TAG, "❌ [NETBIND] Failed to bind fd=$fd for dest=$destHost", e)
            false
        }
    }

    // Whether dest falls within the local/prefixLength subnet of local --
    // compares raw address bytes rather than using RouteInfo, so it isn't
    // fooled by a default route (see bindSocketToBestNetwork above).
    private fun isInSameSubnet(local: java.net.InetAddress, prefixLength: Int, dest: java.net.InetAddress): Boolean {
        val a = local.address
        val b = dest.address
        if (a.size != b.size) return false
        val fullBytes = prefixLength / 8
        val remainingBits = prefixLength % 8
        for (i in 0 until fullBytes) {
            if (a[i] != b[i]) return false
        }
        if (remainingBits > 0 && fullBytes < a.size) {
            val mask = (0xFF shl (8 - remainingBits)) and 0xFF
            if ((a[fullBytes].toInt() and mask) != (b[fullBytes].toInt() and mask)) return false
        }
        return true
    }

    fun requestLanguageReport() {
        runOnUiThread {
            reportLanguage()
        }
    }

    /**
     * Sticky system soft keyboard: show and keep open until setStickyIME(false).
     * Used by the Control footer "System keyboard" mode.
     */
    fun setStickyIME(enabled: Boolean) {
        stickyIME = enabled
        Log.i(TAG, "⌨️ [IME] sticky=$enabled")
        // Drop Fyne top/side safe pad + hide status bar so special keys rise
        // into that band. Restored when sticky turns off.
        setKeyboardIgnoresTopSafeArea(enabled)
        runOnUiThread {
            if (enabled) {
                window.decorView.post {
                    if (stickyIME) {
                        try {
                            org.golang.app.GoNativeActivity.showKeyboard(0)
                        } catch (e: Exception) {
                            Log.e(TAG, "❌ [IME] sticky show failed: ${e.message}")
                        }
                    }
                }
            } else {
                try {
                    org.golang.app.GoNativeActivity.hideKeyboard()
                } catch (e: Exception) {
                    Log.e(TAG, "❌ [IME] sticky hide failed: ${e.message}")
                }
                currentFocus?.clearFocus()
            }
        }
    }

    fun isStickyIME(): Boolean = stickyIME

    @Deprecated("Deprecated in Java")
    override fun onBackPressed() {
        handleSystemBack()
    }

    fun getVpnPermissionState(): Int = vpnPermissionState

    fun getNativeLibraryDir(): String {
        return applicationInfo.nativeLibraryDir
    }

    fun getFilesDirAbsolutePath(): String {
        return filesDir.absolutePath
    }

    fun getCacheDirAbsolutePath(): String {
        return cacheDir.absolutePath
    }


    /**
     * Start SAF file picker
     * Called from Kotlin or Go via JNI
     */
    fun startSAFPicker() {
        val callerThread = Thread.currentThread().name
        val callerThreadId = Thread.currentThread().id

        Log.i(TAG, "═══════════════════════════════════════════════════════════════")
        Log.i(TAG, "🚀 [SAF-PICKER-START] startSAFPicker() called")
        Log.i(TAG, "📍 [SAF-PICKER-START] Caller thread: $callerThread (ID: $callerThreadId)")
        Log.i(TAG, "═══════════════════════════════════════════════════════════════")

        runOnUiThread {
            val uiThread = Thread.currentThread().name
            val uiThreadId = Thread.currentThread().id
            val startTime = System.currentTimeMillis()

            Log.i(TAG, "🧵 [SAF-PICKER-UI] Running on UI thread: $uiThread (ID: $uiThreadId)")

            val intent = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
                addCategory(Intent.CATEGORY_OPENABLE)
                type = "*/*"
                putExtra(Intent.EXTRA_MIME_TYPES, arrayOf(
                    "application/octet-stream",
                    "application/x-iso9660-image",
                    "application/x-raw-disk-image",
                    "application/x-cd-image"
                ))
            }

            Log.i(TAG, "📄 [SAF-PICKER-INTENT] Intent created:")
            Log.i(TAG, "📄 [SAF-PICKER-INTENT]   Action: ${intent.action}")
            Log.i(TAG, "📄 [SAF-PICKER-INTENT]   Type: ${intent.type}")
            Log.i(TAG, "📄 [SAF-PICKER-INTENT]   MIME types: ${intent.getStringArrayExtra(Intent.EXTRA_MIME_TYPES)?.joinToString()}")

            try {
                Log.i(TAG, "📤 [SAF-PICKER-LAUNCH] Calling startActivityForResult()...")
                startActivityForResult(intent, SAF_PICK_REQUEST_CODE)
                val elapsed = System.currentTimeMillis() - startTime
                Log.i(TAG, "✅ [SAF-PICKER-LAUNCH] SAF picker started successfully in ${elapsed}ms")
            } catch (e: Exception) {
                val elapsed = System.currentTimeMillis() - startTime
                Log.e(TAG, "❌ [SAF-PICKER-ERROR] Failed to start SAF picker after ${elapsed}ms")
                Log.e(TAG, "❌ [SAF-PICKER-ERROR] Exception: ${e.javaClass.simpleName}: ${e.message}", e)
                // Notify Go about error
                NbdBridge.onSAFPickerError("Failed to start SAF picker: ${e.message}")
            }
        }
    }

    /**
     * Launch QR code scanner - like Telegram
     * 1. Requests the CAMERA permission if needed (Android 6+)
     * 2. Tries ZXing Barcode Scanner (in-app camera view) if installed
     * 3. Falls back to system camera to take photo if ZXing not available
     */
    override fun launchQRScanner() {
        Log.i(TAG, "═══════════════════════════════════════════════════════════════")
        Log.i(TAG, "📷 [QR-SCANNER] launchQRScanner() called")
        Log.i(TAG, "═══════════════════════════════════════════════════════════════")

        runOnUiThread {
            try {
                // Check and request the camera permission (Android 6+)
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.M) {
                    when (ContextCompat.checkSelfPermission(this@MainActivity, Manifest.permission.CAMERA)) {
                        PackageManager.PERMISSION_GRANTED -> {
                            Log.i(TAG, "✅ [QR-SCANNER] Camera permission already granted")
                            doLaunchQRScanner()
                        }
                        else -> {
                            Log.i(TAG, "📋 [QR-SCANNER] Requesting CAMERA permission...")
                            ActivityCompat.requestPermissions(
                                this@MainActivity,
                                arrayOf(Manifest.permission.CAMERA),
                                CAMERA_PERMISSION_REQUEST_CODE
                            )
                        }
                    }
                } else {
                    doLaunchQRScanner()
                }
            } catch (e: Exception) {
                Log.e(TAG, "❌ [QR-SCANNER] Exception", e)
                callGoQRCancel()
            }
        }
    }

    override fun onRequestPermissionsResult(
        requestCode: Int,
        permissions: Array<out String>,
        grantResults: IntArray
    ) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        if (UplinkBridge.onPermissionResult(requestCode, grantResults)) return
        when (requestCode) {
            CAMERA_PERMISSION_REQUEST_CODE -> {
                if (grantResults.isNotEmpty() && grantResults[0] == PackageManager.PERMISSION_GRANTED) {
                    Log.i(TAG, "✅ [QR-SCANNER] Camera permission granted")
                    doLaunchQRScanner()
                } else {
                    Log.w(TAG, "⚠️ [QR-SCANNER] Camera permission denied")
                    callGoQRCancel()
                }
            }
            CAMERA_LAUNCH_PERMISSION_REQUEST_CODE -> {
                if (grantResults.isNotEmpty() && grantResults[0] == PackageManager.PERMISSION_GRANTED) {
                    doLaunchCamera()
                }
            }
        }
    }

    private fun doLaunchQRScanner() {
        try {
            // In-app window with a live viewfinder — point the camera at the QR code, it scans automatically (like Telegram)
            Log.i(TAG, "✅ [QR-SCANNER] Launching in-app QR scanner (live viewfinder)...")
            startActivityForResult(Intent(this@MainActivity, QRScannerActivity::class.java), QR_SCAN_REQUEST_CODE)
        } catch (e: Exception) {
            Log.e(TAG, "❌ [QR-SCANNER] Exception", e)
            callGoQRCancel()
        }
    }

    /** Delivers the cancellation to the main app via JNI (without libgojni) */
    private fun callGoQRCancel() {
        try {
            QRResultBridge.deliverQRCancel()
        } catch (e: Exception) {
            Log.e(TAG, "❌ Error calling deliverQRCancel: ${e.message}", e)
        }
    }

    private fun handleQRScanResult(resultCode: Int, data: Intent?) {
        if (resultCode == android.app.Activity.RESULT_OK && data != null) {
            val contents = data.getStringExtra(QRScannerActivity.EXTRA_QR_CONTENTS)
            if (!contents.isNullOrBlank()) {
                Log.i(TAG, "✅ [QR-RESULT] Scanned: $contents")
                // Copy the string so it doesn't stay tied to the Intent
                val contentsCopy = String(contents.toCharArray())
                callGoQRSuccess(contentsCopy)
            } else {
                Log.w(TAG, "⚠️ [QR-RESULT] Empty QR contents")
                callGoQRCancel()
            }
        } else {
            Log.w(TAG, "⚠️ [QR-RESULT] User cancelled or no data")
            callGoQRCancel()
        }
    }

    /** Delivers the result to the main app via JNI (without libgojni) */
    private fun callGoQRSuccess(contents: String) {
        try {
            QRResultBridge.deliverQRResult(contents)
        } catch (e: Exception) {
            Log.e(TAG, "❌ Error calling deliverQRResult: ${e.message}", e)
        }
    }

    /**
     * Launch camera to capture image
     * Called from Go via JNI
     */
    fun launchCamera() {
        Log.i(TAG, "═══════════════════════════════════════════════════════════════")
        Log.i(TAG, "🚀 [CAMERA-LAUNCH] launchCamera() called")
        Log.i(TAG, "═══════════════════════════════════════════════════════════════")

        capturedImageData = null

        runOnUiThread {
            try {
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.M) {
                    when (ContextCompat.checkSelfPermission(this@MainActivity, Manifest.permission.CAMERA)) {
                        PackageManager.PERMISSION_GRANTED -> doLaunchCamera()
                        else -> ActivityCompat.requestPermissions(
                            this@MainActivity,
                            arrayOf(Manifest.permission.CAMERA),
                            CAMERA_LAUNCH_PERMISSION_REQUEST_CODE
                        )
                    }
                } else {
                    doLaunchCamera()
                }
            } catch (e: Exception) {
                Log.e(TAG, "❌ [CAMERA-LAUNCH] Exception", e)
            }
        }
    }

    private fun doLaunchCamera() {
        val cameraIntent = Intent(android.provider.MediaStore.ACTION_IMAGE_CAPTURE)
        if (cameraIntent.resolveActivity(packageManager) != null) {
            startActivityForResult(cameraIntent, CAMERA_REQUEST_CODE)
        } else {
            Log.e(TAG, "❌ [CAMERA-LAUNCH] No camera app available")
        }
    }

    /**
     * Handle camera result
     */
    private fun handleCameraResult(resultCode: Int, data: android.content.Intent?) {
        Log.i(TAG, "═══════════════════════════════════════════════════════════════")
        Log.i(TAG, "📥 [CAMERA-RESULT] handleCameraResult called")
        Log.i(TAG, "📍 [CAMERA-RESULT] Result code: $resultCode")
        Log.i(TAG, "📍 [CAMERA-RESULT] Has data: ${data != null}")
        Log.i(TAG, "═══════════════════════════════════════════════════════════════")

        if (resultCode != android.app.Activity.RESULT_OK) {
            Log.w(TAG, "⚠️ [CAMERA-RESULT] Camera cancelled or failed")
            capturedImageData = null
            return
        }

        if (data == null) {
            Log.e(TAG, "❌ [CAMERA-RESULT] No data returned")
            capturedImageData = null
            return
        }

        try {
            val extras = data.extras
            val bitmap = extras?.get("data") as? android.graphics.Bitmap
            if (bitmap == null) {
                Log.e(TAG, "❌ [CAMERA-RESULT] No bitmap in extras")
                capturedImageData = null
                return
            }

            Log.i(TAG, "✅ [CAMERA-RESULT] Bitmap received: ${bitmap.width}x${bitmap.height}")
            val stream = java.io.ByteArrayOutputStream()
            bitmap.compress(android.graphics.Bitmap.CompressFormat.PNG, 100, stream)
            capturedImageData = stream.toByteArray()
        } catch (e: Exception) {
            Log.e(TAG, "❌ [CAMERA-RESULT] Exception processing camera result", e)
            capturedImageData = null
        }
    }

    /**
     * Get captured image data
     * Called from Go via JNI
     */
    fun getCapturedImage(): ByteArray? {
        val data = capturedImageData
        Log.i(TAG, "📍 [CAMERA-GET] getCapturedImage() called, data size: ${data?.size ?: 0}")

        // Note: Don't clear data here as Go might call this multiple times while polling
        // Data will be cleared when launchCamera() is called again

        return data
    }

    /**
     * Clear captured image data
     * Called from Go via JNI after successfully receiving the image
     */
    fun clearCapturedImage() {
        Log.i(TAG, "🗑️ [CAMERA-CLEAR] Clearing captured image data")
        capturedImageData = null
    }

    // ---- Clipboard bridge ----
    // Called from Go via JNI, see internal/clipboard/backend_android.go.
    // Note: since Android 10 (API 29) the platform blocks getPrimaryClip()
    // for apps that aren't in the foreground (privacy restriction) — reads
    // will just see an empty/unchanged clipboard while backgrounded, same as
    // every other remote-clipboard app on Android.

    private val clipboardManager: android.content.ClipboardManager by lazy {
        getSystemService(android.content.ClipboardManager::class.java)
    }

    @Volatile private var clipChangeCount: Int = 0
    @Volatile private var clipReadText: String = ""
    @Volatile private var clipReadMime: String = ""
    @Volatile private var clipReadName: String = ""
    @Volatile private var clipReadFd: Int = -1

    fun clipboardChangeCount(): Int = clipChangeCount

    /**
     * Resolves the current primary clip and returns "text"|"image"|"file"|
     * "none"|"blocked". For image/file kinds, clipboardReadFd() returns a
     * detached fd (transferred to native code, same detachFd() pattern as
     * NbdBridge.handleActivityResult) that the Go side reads to EOF and
     * closes; for text, clipboardReadText() carries it directly.
     *
     * "blocked" vs "none": Android 10+ returns a null primaryClip for any app
     * that isn't currently focused, indistinguishable from a genuinely empty
     * clipboard. clipChangeCount (see addPrimaryClipChangedListener above)
     * still increments correctly while backgrounded though, so if Go treated
     * a focus-gated null the same as "genuinely nothing to sync" it would
     * mark that change-stamp as handled and never come back to it — the
     * clipboard update that happened while USBridge was in the background
     * would be lost for good instead of picked up next time it's read
     * successfully. Reporting "blocked" instead lets the Go side (see
     * manager.go's Run loop) treat this as a transient read failure and
     * retry the same stamp later, instead of silently dropping it.
     */
    fun clipboardRead(): String {
        return try {
            val clip = clipboardManager.primaryClip
            if (clip == null || clip.itemCount == 0) {
                return if (!hasWindowFocus()) "blocked" else "none"
            }
            val item = clip.getItemAt(0)
            val uri = item.uri
            if (uri != null) {
                val mimeType = clip.description
                    ?.takeIf { it.mimeTypeCount > 0 }
                    ?.getMimeType(0)
                    ?: contentResolver.getType(uri)
                    ?: "application/octet-stream"
                val pfd = contentResolver.openFileDescriptor(uri, "r") ?: return "none"
                clipReadFd = pfd.detachFd()
                clipReadName = queryDisplayName(uri) ?: uri.lastPathSegment ?: "file"
                clipReadMime = mimeType
                return if (mimeType.startsWith("image/")) "image" else "file"
            }
            val text = item.coerceToText(this)?.toString()
            if (!text.isNullOrEmpty()) {
                clipReadText = text
                return "text"
            }
            "none"
        } catch (e: Exception) {
            Log.e(TAG, "clipboardRead failed", e)
            "none"
        }
    }

    fun clipboardReadText(): String = clipReadText
    fun clipboardReadMime(): String = clipReadMime
    fun clipboardReadFileName(): String = clipReadName
    fun clipboardReadFd(): Int = clipReadFd

    // Called from Go. Empty keys are skipped. A failure here must not
    // affect the save or the connection that triggered the event.
    fun logAnalyticsEvent(name: String, key1: String, value1: String, key2: String, value2: String) {
        try {
            val bundle = Bundle()
            if (key1.isNotEmpty()) bundle.putString(key1, value1)
            if (key2.isNotEmpty()) bundle.putString(key2, value2)
            FirebaseAnalytics.getInstance(this).logEvent(name, bundle)
        } catch (t: Throwable) {
            Log.w(TAG, "analytics event failed", t)
        }
    }

    fun clipboardSetText(text: String): Boolean {
        return try {
            clipboardManager.setPrimaryClip(android.content.ClipData.newPlainText("USBridge", text))
            true
        } catch (e: Exception) {
            Log.e(TAG, "clipboardSetText failed", e)
            false
        }
    }

    /**
     * path must already be a file under this app's cache dir (the Go
     * clipboard backend writes the peer's bytes there first — see
     * file_paths.xml's cache-path covering the whole cache dir). Exposing it
     * as a content:// URI through the existing FileProvider lets Android
     * automatically extend a read-permission grant to whichever app performs
     * the paste (FileProvider's grantUriPermissions="true" in the manifest
     * is what makes that automatic grant possible).
     */
    fun clipboardSetFile(path: String, mimeType: String): Boolean {
        return try {
            val file = java.io.File(path)
            val uri = androidx.core.content.FileProvider.getUriForFile(
                this, "io.usbridge.client.fileprovider", file
            )
            val clip = android.content.ClipData(
                file.name,
                arrayOf(mimeType),
                android.content.ClipData.Item(uri)
            )
            clipboardManager.setPrimaryClip(clip)
            true
        } catch (e: Exception) {
            Log.e(TAG, "clipboardSetFile failed", e)
            false
        }
    }

    // ── Desktop-mode fullscreen ─────────────────────────────────────────────
    // Called from Go (platform.SetWindowFullscreen) only in desktop mode
    // (Samsung DeX): the client's fullscreen filled only the window it had.
    // Android 15+ lets a freeform window ask to go fullscreen and back.
    fun setWindowFullscreen(enter: Boolean) {
        Log.i(TAG, "window fullscreen request enter=$enter multiWindow=$isInMultiWindowMode")
        runOnUiThread {
            captionInsetOff = enter
            try {
                window.decorView.requestApplyInsets()
            } catch (_: Throwable) {
            }
            if (Build.VERSION.SDK_INT >= 35) {
                val request = if (enter) FULLSCREEN_MODE_REQUEST_ENTER else FULLSCREEN_MODE_REQUEST_EXIT
                Log.i(TAG, "window fullscreen: requestFullscreenMode($request) sdk=${Build.VERSION.SDK_INT} focus=${hasWindowFocus()}")
                try {
                    requestFullscreenMode(request, object : android.os.OutcomeReceiver<Void?, Throwable> {
                        override fun onResult(result: Void?) {
                            Log.i(TAG, "window fullscreen enter=$enter: done")
                        }
                        override fun onError(error: Throwable) {
                            Log.w(TAG, "window fullscreen enter=$enter: $error")
                        }
                    })
                } catch (e: Throwable) {
                    Log.w(TAG, "window fullscreen enter=$enter failed: $e")
                }
            } else {
                Log.i(TAG, "window fullscreen: sdk ${Build.VERSION.SDK_INT} has no requestFullscreenMode")
            }

            try {
                val c = window.insetsController ?: return@runOnUiThread
                if (enter) {
                    c.systemBarsBehavior = android.view.WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
                    c.hide(android.view.WindowInsets.Type.systemBars())
                } else {
                    c.show(android.view.WindowInsets.Type.systemBars())
                }
            } catch (_: Throwable) {
            }
        }
    }

    /**
     * Self-update (internal/update/apply_android.go): path must already be
     * a file this app owns (the update package downloads it under its own
     * cache/temp dir — see file_paths.xml's cache-path covering the whole
     * cache dir, same as clipboardSetFile above), already verified against
     * the Ed25519-signed manifest's SHA-256 by the time this is called.
     * Hands it to the system PackageInstaller directly via a content://
     * URI (F-Droid's approach) instead of redirecting to a browser
     * download — the OS still independently enforces that the APK is
     * signed with the same signing certificate as the currently-installed
     * app before it lets the install proceed, so this doesn't weaken that
     * guarantee, it just skips a redundant manual re-download.
     */
    fun installApk(path: String): Boolean {
        return try {
            val file = java.io.File(path)
            val uri = androidx.core.content.FileProvider.getUriForFile(
                this, "io.usbridge.client.fileprovider", file
            )
            val intent = android.content.Intent(android.content.Intent.ACTION_VIEW).apply {
                setDataAndType(uri, "application/vnd.android.package-archive")
                addFlags(
                    android.content.Intent.FLAG_ACTIVITY_NEW_TASK or
                        android.content.Intent.FLAG_GRANT_READ_URI_PERMISSION
                )
            }
            startActivity(intent)
            true
        } catch (e: Exception) {
            Log.e(TAG, "installApk failed", e)
            false
        }
    }

    /**
     * Android 8+ (API 26+) requires this app to hold the
     * REQUEST_INSTALL_PACKAGES permission — granted per-app by the user
     * via Settings, not a runtime prompt — before the PackageInstaller
     * will accept an APK installApk hands it. Pre-8 devices have no such
     * per-app grant (just a single global "Unknown sources" toggle the
     * installer itself prompts for), so this is vacuously true there.
     */
    fun canRequestPackageInstalls(): Boolean {
        return if (android.os.Build.VERSION.SDK_INT >= android.os.Build.VERSION_CODES.O) {
            packageManager.canRequestPackageInstalls()
        } else {
            true
        }
    }

    /**
     * Opens this app's "Install unknown apps" settings screen so the user
     * can grant REQUEST_INSTALL_PACKAGES — there is no runtime permission
     * dialog for it, Settings is the only way. No-op before API 26 (see
     * canRequestPackageInstalls).
     */
    fun requestInstallPermission() {
        if (android.os.Build.VERSION.SDK_INT >= android.os.Build.VERSION_CODES.O) {
            val intent = android.content.Intent(
                android.provider.Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
                Uri.parse("package:$packageName")
            )
            startActivity(intent)
        }
    }

    private fun queryDisplayName(uri: Uri): String? {
        return try {
            contentResolver.query(uri, null, null, null, null)?.use { cursor ->
                val idx = cursor.getColumnIndex(android.provider.OpenableColumns.DISPLAY_NAME)
                if (idx >= 0 && cursor.moveToFirst()) cursor.getString(idx) else null
            }
        } catch (e: Exception) {
            null
        }
    }
}
