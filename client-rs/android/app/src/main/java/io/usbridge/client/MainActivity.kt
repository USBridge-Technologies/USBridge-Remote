package io.usbridge.client

import android.Manifest
import android.app.NativeActivity
import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.ClipboardManager
import android.content.ContentValues
import android.content.Intent
import android.content.pm.ActivityInfo
import android.content.pm.PackageManager
import android.content.res.Configuration
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.provider.MediaStore
import android.view.HapticFeedbackConstants
import android.view.View
import android.view.WindowInsets
import android.view.WindowInsetsController
import androidx.annotation.Keep
import androidx.browser.customtabs.CustomTabsIntent
import java.io.File
import java.io.IOException
import java.util.concurrent.CompletableFuture

/** The app is native; this does for it what only Java can. Rust calls it from its own threads. */
@Keep
class MainActivity : NativeActivity() {
    companion object {
        private const val SCAN = 1
        /** The shorter side, in dp. */
        private const val TABLET = 600
        @Volatile private var current: MainActivity? = null

        init {
            // The system loads it for the activity, but not for `back` to be found in it.
            System.loadLibrary("usbridge")
        }

        /** For the video bridges. */
        @JvmStatic
        fun getInstance(): MainActivity? = current
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        current = this
        super.onCreate(savedInstanceState)
        showBars()
    }

    override fun onConfigurationChanged(config: Configuration) {
        super.onConfigurationChanged(config)
        showBars()
    }

    /** The system shows its bars again for whatever had the focus meanwhile. */
    override fun onWindowFocusChanged(hasFocus: Boolean) {
        super.onWindowFocusChanged(hasFocus)
        if (hasFocus) showBars()
    }

    override fun onDestroy() {
        super.onDestroy()
        scan?.complete(null)
        controls.hide()
        current = null
    }

    override fun onResume() {
        super.onResume()
        isSigningIn = false
        SignInKeepAliveService.stop(this)
    }

    /** Asks the app, which calls [leave] if it has nothing to close. */
    private external fun back()

    /** Nothing in the app had the focus to take the key. */
    @Deprecated("Deprecated in Java")
    override fun onBackPressed() = back()

    @Suppress("DEPRECATION")
    fun leave() = runOnUiThread { super.onBackPressed() }

    private val clipboard get() = getSystemService(ClipboardManager::class.java)

    fun copyText(text: String) = clipboard.setPrimaryClip(ClipData.newPlainText("USBridge", text))

    fun readText(): String? = clipboard.primaryClip?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.coerceToText(this)?.toString()

    /** When something was copied; the system does not count this as reading it. */
    fun clipboardStamp(): Long = clipboard.primaryClipDescription?.timestamp ?: 0

    fun openUrl(url: String): Boolean = try {
        startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url)))
        true
    } catch (_: ActivityNotFoundException) {
        false
    }

    /** From a page being opened to sign in until this is on the screen again. */
    private var isSigningIn = false

    /**
     * Opens the page over the app, in the user's own browser, so that comeBack
     * can close it. Meanwhile the system would freeze the app, which then would
     * not hear that they signed in: the service keeps it awake.
     */
    fun openSignIn(url: String) = runOnUiThread {
        try {
            SignInKeepAliveService.start(this)
            isSigningIn = true
            CustomTabsIntent.Builder().setShowTitle(true).build().launchUrl(this, Uri.parse(url))
        } catch (_: ActivityNotFoundException) {
            isSigningIn = false
            SignInKeepAliveService.stop(this)
        }
    }

    /** They signed in. Whoever came back by hand may be elsewhere by now, and stays there. */
    fun comeBack() = runOnUiThread {
        if (isSigningIn) startActivity(Intent(this, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_SINGLE_TOP))
    }

    /** Something is streamed, or no longer. */
    fun keepStreaming(on: Boolean) = runOnUiThread { if (on) StreamService.start(this) else StreamService.stop(this) }

    /** Returns where the file is, null if it could not be written. */
    fun saveDownload(name: String, content: ByteArray): String? = try {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            val values = ContentValues().apply { put(MediaStore.Downloads.DISPLAY_NAME, name) }
            val uri = contentResolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values)
            val stream = uri?.let { contentResolver.openOutputStream(it) }
            stream?.use { it.write(content) }
            stream?.let { "Downloads/$name" }
        } else {
            // The shared folder would need a permission here.
            File(getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS), name).apply { writeBytes(content) }.path
        }
    } catch (_: IOException) {
        null
    }

    private var scan: CompletableFuture<String?>? = null

    /** Waits for a QR code. Null if none was scanned, empty if the camera may not be used. */
    fun scanQr(): String? {
        val result = CompletableFuture<String?>()
        runOnUiThread {
            scan?.complete(null)
            scan = result
            if (checkSelfPermission(Manifest.permission.CAMERA) == PackageManager.PERMISSION_GRANTED) openScanner()
            else requestPermissions(arrayOf(Manifest.permission.CAMERA), SCAN)
        }
        return result.get()
    }

    @Suppress("DEPRECATION")
    private fun openScanner() = startActivityForResult(Intent(this, QrScannerActivity::class.java), SCAN)

    override fun onRequestPermissionsResult(request: Int, permissions: Array<out String>, grants: IntArray) {
        super.onRequestPermissionsResult(request, permissions, grants)
        if (request != SCAN) return
        if (grants.firstOrNull() == PackageManager.PERMISSION_GRANTED) openScanner() else scan?.complete("")
    }

    @Deprecated("Deprecated in Java")
    override fun onActivityResult(request: Int, result: Int, data: Intent?) {
        @Suppress("DEPRECATION")
        super.onActivityResult(request, result, data)
        if (request == SCAN) scan?.complete(data?.getStringExtra(QrScannerActivity.TEXT))
    }

    /** A finger was held for long enough. */
    fun buzz() = runOnUiThread { window.decorView.performHapticFeedback(HapticFeedbackConstants.LONG_PRESS) }

    private val controls by lazy { GameControls(this) }

    fun showControls(layout: String, x: Int, y: Int, width: Int, height: Int) = runOnUiThread { controls.show(layout, x, y, width, height) }

    fun hideControls() = runOnUiThread { controls.hide() }

    private val isTablet get() = resources.configuration.smallestScreenWidthDp >= TABLET
    private var isFullscreen = false

    /**
     * The clock and the buttons of the system. A phone held sideways has no
     * room for them, and there they would lie over the app's own bar and take
     * its taps. A swipe from the edge brings them for a moment.
     */
    private fun showBars() {
        val hidden = isFullscreen || !isTablet && resources.configuration.orientation == Configuration.ORIENTATION_LANDSCAPE
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            val bars = window.insetsController ?: return
            bars.systemBarsBehavior = WindowInsetsController.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
            if (hidden) bars.hide(WindowInsets.Type.systemBars()) else bars.show(WindowInsets.Type.systemBars())
        } else {
            @Suppress("DEPRECATION")
            val flags = View.SYSTEM_UI_FLAG_IMMERSIVE_STICKY or View.SYSTEM_UI_FLAG_FULLSCREEN or View.SYSTEM_UI_FLAG_HIDE_NAVIGATION
            @Suppress("DEPRECATION")
            window.decorView.apply { systemUiVisibility = if (hidden) systemUiVisibility or flags else systemUiVisibility and flags.inv() }
        }
    }

    /** For the picture on the whole screen. Turns a phone; a tablet has room either way, and stays as it is held. */
    fun setLandscape(on: Boolean) = runOnUiThread {
        isFullscreen = on
        showBars()
        if (isTablet) return@runOnUiThread
        requestedOrientation = if (on) ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE else ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
    }
}
