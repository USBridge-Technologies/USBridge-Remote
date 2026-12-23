package io.usbridge.client

import android.app.Activity
import android.content.Intent
import android.graphics.Color
import android.graphics.Typeface
import android.os.Bundle
import android.view.Gravity
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.widget.FrameLayout
import android.widget.TextView
import com.google.zxing.BarcodeFormat
import com.journeyapps.barcodescanner.DecoratedBarcodeView
import com.journeyapps.barcodescanner.DefaultDecoderFactory
import com.journeyapps.barcodescanner.camera.CenterCropStrategy

/** The camera, until it sees a QR code. */
class QrScannerActivity : Activity() {
    companion object {
        const val TEXT = "text"
    }

    private lateinit var camera: DecoratedBarcodeView

    @Suppress("DEPRECATION")
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        camera = DecoratedBarcodeView(this).apply {
            barcodeView.setUseTextureView(true)
            barcodeView.previewScalingStrategy = CenterCropStrategy()
            barcodeView.decoderFactory = DefaultDecoderFactory(listOf(BarcodeFormat.QR_CODE))
            viewFinder.setLaserVisibility(false)
            statusView.visibility = android.view.View.GONE
            decodeSingle { found ->
                setResult(RESULT_OK, Intent().putExtra(TEXT, found.text))
                finish()
            }
        }
        val hint = TextView(this).apply {
            text = "Point the camera at the QR code of the agent or the KVM."
            gravity = Gravity.CENTER
        }
        val close = TextView(this).apply {
            text = "✕"
            contentDescription = "Close"
            gravity = Gravity.CENTER
            setOnClickListener { finish() }
        }
        val dp = resources.displayMetrics.density
        for ((label, size) in listOf(hint to 14f, close to 20f)) {
            label.setTextColor(Color.WHITE)
            label.textSize = size
            label.typeface = Typeface.DEFAULT_BOLD
        }
        val side = (24 * dp).toInt()
        val overlay = FrameLayout(this).apply {
            addView(close, FrameLayout.LayoutParams((56 * dp).toInt(), (56 * dp).toInt(), Gravity.TOP or Gravity.END))
            addView(hint, FrameLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT, Gravity.BOTTOM).apply { setMargins(side, side, side, 2 * side) })
            setOnApplyWindowInsetsListener { view, insets ->
                view.setPadding(insets.systemWindowInsetLeft, insets.systemWindowInsetTop, insets.systemWindowInsetRight, insets.systemWindowInsetBottom)
                insets
            }
        }
        setContentView(FrameLayout(this).apply {
            addView(camera, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))
            addView(overlay, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT))
        })
    }

    override fun onResume() {
        super.onResume()
        camera.resume()
    }

    override fun onPause() {
        camera.pause()
        super.onPause()
    }
}
