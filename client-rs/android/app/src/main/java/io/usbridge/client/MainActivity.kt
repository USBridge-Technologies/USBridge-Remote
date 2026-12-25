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
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.provider.MediaStore
import androidx.annotation.Keep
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

        /** For the video bridges. */
        @JvmStatic
        fun getInstance(): MainActivity? = current
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        current = this
        super.onCreate(savedInstanceState)
    }

    override fun onDestroy() {
        super.onDestroy()
        scan?.complete(null)
        controls.hide()
        current = null
    }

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

    private val controls by lazy { GameControls(this) }

    fun showControls(layout: String, x: Int, y: Int, width: Int, height: Int) = runOnUiThread { controls.show(layout, x, y, width, height) }

    fun hideControls() = runOnUiThread { controls.hide() }

    /** Turns a phone. A tablet has room either way, and stays as it is held. */
    fun setLandscape(on: Boolean) = runOnUiThread {
        if (resources.configuration.smallestScreenWidthDp >= TABLET) return@runOnUiThread
        requestedOrientation = if (on) ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE else ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
    }
}
