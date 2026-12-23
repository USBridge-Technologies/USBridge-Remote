package io.usbridge.client

import android.app.NativeActivity
import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.ClipboardManager
import android.content.ContentValues
import android.content.Intent
import android.content.pm.ActivityInfo
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.Environment
import android.provider.MediaStore
import androidx.annotation.Keep
import java.io.File
import java.io.IOException

/** The app is native; this does for it what only Java can. Rust calls it from its own threads. */
@Keep
class MainActivity : NativeActivity() {
    companion object {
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
        current = null
    }

    private val clipboard get() = getSystemService(ClipboardManager::class.java)

    fun copyText(text: String) = clipboard.setPrimaryClip(ClipData.newPlainText("USBridge", text))

    fun readText(): String? = clipboard.primaryClip?.takeIf { it.itemCount > 0 }?.getItemAt(0)?.coerceToText(this)?.toString()

    fun openUrl(url: String): Boolean = try {
        startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url)))
        true
    } catch (_: ActivityNotFoundException) {
        false
    }

    /** Returns where the file is, null if it could not be written. */
    fun saveDownload(name: String, text: String): String? = try {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            val values = ContentValues().apply { put(MediaStore.Downloads.DISPLAY_NAME, name) }
            val uri = contentResolver.insert(MediaStore.Downloads.EXTERNAL_CONTENT_URI, values)
            val stream = uri?.let { contentResolver.openOutputStream(it) }
            stream?.use { it.write(text.toByteArray()) }
            stream?.let { "Downloads/$name" }
        } else {
            // The shared folder would need a permission here.
            File(getExternalFilesDir(Environment.DIRECTORY_DOWNLOADS), name).apply { writeText(text) }.path
        }
    } catch (_: IOException) {
        null
    }

    fun setLandscape(on: Boolean) = runOnUiThread {
        requestedOrientation = if (on) ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE else ActivityInfo.SCREEN_ORIENTATION_UNSPECIFIED
    }
}
