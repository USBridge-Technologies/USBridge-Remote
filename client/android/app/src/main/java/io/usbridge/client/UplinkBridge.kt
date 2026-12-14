package io.usbridge.client

import android.Manifest
import android.app.Activity
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.hardware.camera2.CameraCaptureSession
import android.hardware.camera2.CameraCharacteristics
import android.hardware.camera2.CameraDevice
import android.hardware.camera2.CameraManager
import android.media.AudioDeviceInfo
import android.media.AudioManager
import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaFormat
import android.media.midi.MidiDevice
import android.media.midi.MidiDeviceInfo
import android.media.midi.MidiManager
import android.media.midi.MidiOutputPort
import android.media.midi.MidiReceiver
import android.net.Uri
import android.os.Bundle
import android.os.Handler
import android.os.HandlerThread
import android.provider.Settings
import android.util.Log
import android.view.Surface
import androidx.core.app.ActivityCompat
import androidx.core.content.ContextCompat
import java.util.concurrent.ConcurrentHashMap

/**
 * The Android half of the microphone and MIDI uplink (Go:
 * internal/platform/uplink_android.go). The microphone itself is AAudio in
 * native code; here only its permission. MIDI inputs come through
 * android.media.midi: what a device plays is handed to native code by
 * nativeMidiData under the handle the capture was opened with.
 */
object UplinkBridge {
    private const val TAG = "UplinkBridge"
    private const val MIC_PERMISSION_REQUEST_CODE = 5101
    private const val CAMERA_PERMISSION_REQUEST_CODE = 5102

    init {
        try {
            System.loadLibrary("USBridge_Client")
        } catch (e: UnsatisfiedLinkError) {
            Log.e(TAG, "Failed to load USBridge_Client", e)
        }
    }

    @JvmStatic
    external fun nativeMidiData(handle: Int, data: ByteArray, offset: Int, count: Int)

    @JvmStatic
    external fun nativeMicPermissionResult(granted: Boolean)

    @JvmStatic
    external fun nativeCamPermissionResult(granted: Boolean)

    @JvmStatic
    external fun nativeCameraFrame(handle: Int, data: ByteArray, length: Int, keyframe: Boolean)

    private class OpenInput(val device: MidiDevice, val port: MidiOutputPort)

    private val inputs = ConcurrentHashMap<Int, OpenInput>()
    private val wanted = ConcurrentHashMap.newKeySet<Int>()
    private val handler: Handler by lazy {
        Handler(HandlerThread("usbridge-midi").apply { start() }.looper)
    }

    /** Whether RECORD_AUDIO is granted; asks for it when not and [request]. */
    @JvmStatic
    fun micPermission(activity: Activity, request: Boolean): Boolean {
        if (ContextCompat.checkSelfPermission(activity, Manifest.permission.RECORD_AUDIO) ==
            PackageManager.PERMISSION_GRANTED
        ) return true
        if (request) {
            activity.runOnUiThread {
                ActivityCompat.requestPermissions(
                    activity, arrayOf(Manifest.permission.RECORD_AUDIO), MIC_PERMISSION_REQUEST_CODE
                )
            }
        }
        return false
    }

    /** Whether CAMERA is granted; asks for it when not and [request]. */
    @JvmStatic
    fun cameraPermission(activity: Activity, request: Boolean): Boolean {
        if (ContextCompat.checkSelfPermission(activity, Manifest.permission.CAMERA) ==
            PackageManager.PERMISSION_GRANTED
        ) return true
        if (request) {
            activity.runOnUiThread {
                ActivityCompat.requestPermissions(
                    activity, arrayOf(Manifest.permission.CAMERA), CAMERA_PERMISSION_REQUEST_CODE
                )
            }
        }
        return false
    }

    /** MainActivity.onRequestPermissionsResult: true when it was the microphone's or camera's request. */
    @JvmStatic
    fun onPermissionResult(requestCode: Int, grantResults: IntArray): Boolean {
        val granted = grantResults.isNotEmpty() && grantResults[0] == PackageManager.PERMISSION_GRANTED
        return when (requestCode) {
            MIC_PERMISSION_REQUEST_CODE -> {
                Log.i(TAG, "RECORD_AUDIO granted=$granted")
                nativeMicPermissionResult(granted)
                true
            }
            CAMERA_PERMISSION_REQUEST_CODE -> {
                Log.i(TAG, "CAMERA granted=$granted")
                nativeCamPermissionResult(granted)
                true
            }
            else -> false
        }
    }

    /** The app's page in Settings, where a microphone refused for good is allowed again. */
    @JvmStatic
    fun openAppSettings(activity: Activity) {
        activity.runOnUiThread {
            try {
                activity.startActivity(
                    Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", activity.packageName, null))
                        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                )
            } catch (e: Exception) {
                Log.w(TAG, "app settings could not be opened", e)
            }
        }
    }

    private fun midiManager(ctx: Context): MidiManager? {
        if (!ctx.packageManager.hasSystemFeature(PackageManager.FEATURE_MIDI)) return null
        return ctx.getSystemService(Context.MIDI_SERVICE) as? MidiManager
    }

    /**
     * The microphones for the Devices picker, one "key\tid\tname" line each.
     * id is AudioDeviceInfo's, for AAudio, and changes when a device comes
     * back; key (type:product:address) doesn't, so the choice is saved by it.
     */
    @JvmStatic
    fun listMicInputs(ctx: Context): String {
        val am = ctx.getSystemService(Context.AUDIO_SERVICE) as? AudioManager ?: return ""
        val sb = StringBuilder()
        for (d in am.getDevices(AudioManager.GET_DEVICES_INPUTS)) {
            val kind = when (d.type) {
                AudioDeviceInfo.TYPE_BUILTIN_MIC -> "Built-in microphone"
                AudioDeviceInfo.TYPE_WIRED_HEADSET -> "Wired headset"
                AudioDeviceInfo.TYPE_USB_DEVICE, AudioDeviceInfo.TYPE_USB_HEADSET,
                AudioDeviceInfo.TYPE_USB_ACCESSORY -> "USB"
                AudioDeviceInfo.TYPE_BLUETOOTH_SCO, TYPE_BLE_HEADSET -> "Bluetooth"
                AudioDeviceInfo.TYPE_LINE_ANALOG, AudioDeviceInfo.TYPE_LINE_DIGITAL -> "Line in"
                else -> continue // telephony, FM/TV tuners, remote submix, echo reference...
            }
            val product = d.productName?.toString()?.trim().orEmpty()
            val address = d.address.orEmpty()
            val name = when {
                d.type == AudioDeviceInfo.TYPE_BUILTIN_MIC && address.isNotBlank() -> "$kind ($address)"
                d.type == AudioDeviceInfo.TYPE_BUILTIN_MIC || product.isBlank() -> kind
                else -> "$kind: $product"
            }
            val key = "${d.type}:$product:$address"
            sb.append(key.replace('\t', ' ').replace('\n', ' ')).append('\t').append(d.id).append('\t')
                .append(name.replace('\t', ' ').replace('\n', ' ')).append('\n')
        }
        return sb.toString()
    }

    private const val TYPE_BLE_HEADSET = 26 // AudioDeviceInfo.TYPE_BLE_HEADSET, API 31

    /** Every MIDI output port (what a device plays), one "id\tname" line each; id is "device:port". */
    @JvmStatic
    fun listMidiInputs(ctx: Context): String {
        val mm = midiManager(ctx) ?: return ""
        val sb = StringBuilder()
        @Suppress("DEPRECATION")
        for (info in mm.devices) {
            val name = info.properties.getString(MidiDeviceInfo.PROPERTY_NAME)
                ?: info.properties.getString(MidiDeviceInfo.PROPERTY_PRODUCT)
                ?: "MIDI ${info.id}"
            for (port in info.ports) {
                if (port.type != MidiDeviceInfo.PortInfo.TYPE_OUTPUT) continue
                val label = when {
                    info.outputPortCount <= 1 -> name
                    port.name.isNotBlank() -> "$name ${port.name}"
                    else -> "$name ${port.portNumber + 1}"
                }
                sb.append(info.id).append(':').append(port.portNumber).append('\t')
                    .append(label.replace('\t', ' ').replace('\n', ' ')).append('\n')
            }
        }
        return sb.toString()
    }

    /** Opens the port [id] (see listMidiInputs); false when it is gone. The device opens asynchronously. */
    @JvmStatic
    fun openMidiInput(ctx: Context, id: String, handle: Int): Boolean {
        val mm = midiManager(ctx) ?: return false
        val deviceId = id.substringBefore(':').toIntOrNull() ?: return false
        val portNumber = id.substringAfter(':').toIntOrNull() ?: return false
        @Suppress("DEPRECATION")
        val info = mm.devices.firstOrNull { it.id == deviceId } ?: return false
        wanted.add(handle)
        mm.openDevice(info, { device ->
            if (device == null) {
                Log.w(TAG, "MIDI device $id could not be opened")
                return@openDevice
            }
            val port = device.openOutputPort(portNumber)
            if (port == null || !wanted.contains(handle)) {
                port?.close()
                device.close()
                return@openDevice
            }
            port.connect(object : MidiReceiver() {
                override fun onSend(msg: ByteArray, offset: Int, count: Int, timestamp: Long) {
                    if (count > 0) nativeMidiData(handle, msg, offset, count)
                }
            })
            inputs[handle] = OpenInput(device, port)
        }, handler)
        return true
    }

    @JvmStatic
    fun closeMidiInput(handle: Int) {
        wanted.remove(handle)
        // Runs after a pending openDevice callback, which then sees it unwanted.
        handler.post {
            inputs.remove(handle)?.let {
                it.port.close()
                it.device.close()
            }
        }
    }

    private class OpenCamera(
        var device: CameraDevice? = null,
        var session: CameraCaptureSession? = null,
        var codec: MediaCodec? = null,
        var surface: Surface? = null,
        var configBytes: ByteArray? = null
    )

    private val cameras = ConcurrentHashMap<Int, OpenCamera>()
    private val camWanted = ConcurrentHashMap.newKeySet<Int>()
    private val camHandler: Handler by lazy {
        Handler(HandlerThread("usbridge-cam").apply { start() }.looper)
    }

    @JvmStatic
    fun listCameras(ctx: Context): String {
        val cm = ctx.getSystemService(Context.CAMERA_SERVICE) as? CameraManager ?: return ""
        val sb = StringBuilder()
        try {
            for (id in cm.cameraIdList) {
                val chars = cm.getCameraCharacteristics(id)
                val facing = chars.get(CameraCharacteristics.LENS_FACING)
                val label = when (facing) {
                    CameraCharacteristics.LENS_FACING_FRONT -> "Front camera ($id)"
                    CameraCharacteristics.LENS_FACING_BACK -> "Back camera ($id)"
                    CameraCharacteristics.LENS_FACING_EXTERNAL -> "External camera ($id)"
                    else -> "Camera $id"
                }
                sb.append(id.replace('\t', ' ').replace('\n', ' ')).append('\t')
                    .append(label).append('\n')
            }
        } catch (e: Exception) {
            Log.w(TAG, "listCameras failed", e)
        }
        return sb.toString()
    }

    @JvmStatic
    fun openCamera(ctx: Context, id: String, handle: Int, bitrate: Int): Boolean {
        if (ContextCompat.checkSelfPermission(ctx, Manifest.permission.CAMERA) != PackageManager.PERMISSION_GRANTED) {
            return false
        }
        val cm = ctx.getSystemService(Context.CAMERA_SERVICE) as? CameraManager ?: return false
        val camId = if (id.isNotBlank()) id else cm.cameraIdList.firstOrNull() ?: return false
        camWanted.add(handle)

        val oc = OpenCamera()
        cameras[handle] = oc
        try {
            val fmt = MediaFormat.createVideoFormat(MediaFormat.MIMETYPE_VIDEO_AVC, 1280, 720).apply {
                setInteger(MediaFormat.KEY_COLOR_FORMAT, MediaCodecInfo.CodecCapabilities.COLOR_FormatSurface)
                setInteger(MediaFormat.KEY_BIT_RATE, bitrate)
                setInteger(MediaFormat.KEY_FRAME_RATE, 30)
                setInteger(MediaFormat.KEY_I_FRAME_INTERVAL, 2)
            }
            val codec = MediaCodec.createEncoderByType(MediaFormat.MIMETYPE_VIDEO_AVC)
            codec.setCallback(object : MediaCodec.Callback() {
                override fun onInputBufferAvailable(mc: MediaCodec, index: Int) {}
                override fun onOutputBufferAvailable(mc: MediaCodec, index: Int, info: MediaCodec.BufferInfo) {
                    try {
                        val buf = mc.getOutputBuffer(index) ?: return
                        if (info.size > 0 && camWanted.contains(handle)) {
                            buf.position(info.offset)
                            buf.limit(info.offset + info.size)
                            val chunk = ByteArray(info.size)
                            buf.get(chunk)
                            val isConfig = (info.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG) != 0
                            val isKey = (info.flags and MediaCodec.BUFFER_FLAG_KEY_FRAME) != 0
                            if (isConfig) {
                                oc.configBytes = chunk
                            } else if (isKey && oc.configBytes != null) {
                                val cfg = oc.configBytes!!
                                val combined = ByteArray(cfg.size + chunk.size)
                                System.arraycopy(cfg, 0, combined, 0, cfg.size)
                                System.arraycopy(chunk, 0, combined, cfg.size, chunk.size)
                                nativeCameraFrame(handle, combined, combined.size, true)
                            } else {
                                nativeCameraFrame(handle, chunk, chunk.size, isKey)
                            }
                        }
                    } finally {
                        try { mc.releaseOutputBuffer(index, false) } catch (_: Exception) {}
                    }
                }
                override fun onError(mc: MediaCodec, e: MediaCodec.CodecException) {
                    Log.w(TAG, "MediaCodec error", e)
                }
                override fun onOutputFormatChanged(mc: MediaCodec, format: MediaFormat) {}
            }, camHandler)
            codec.configure(fmt, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
            val surface = codec.createInputSurface()
            codec.start()
            oc.codec = codec
            oc.surface = surface

            cm.openCamera(camId, object : CameraDevice.StateCallback() {
                override fun onOpened(device: CameraDevice) {
                    if (!camWanted.contains(handle)) {
                        device.close()
                        return
                    }
                    oc.device = device
                    try {
                        @Suppress("DEPRECATION")
                        device.createCaptureSession(listOf(surface), object : CameraCaptureSession.StateCallback() {
                            override fun onConfigured(session: CameraCaptureSession) {
                                if (!camWanted.contains(handle)) {
                                    session.close()
                                    return
                                }
                                oc.session = session
                                try {
                                    val req = device.createCaptureRequest(CameraDevice.TEMPLATE_RECORD).apply {
                                        addTarget(surface)
                                    }
                                    session.setRepeatingRequest(req.build(), null, camHandler)
                                } catch (e: Exception) {
                                    Log.w(TAG, "setRepeatingRequest failed", e)
                                }
                            }
                            override fun onConfigureFailed(session: CameraCaptureSession) {
                                Log.w(TAG, "createCaptureSession failed")
                            }
                        }, camHandler)
                    } catch (e: Exception) {
                        Log.w(TAG, "createCaptureSession exception", e)
                    }
                }
                override fun onDisconnected(device: CameraDevice) { device.close() }
                override fun onError(device: CameraDevice, error: Int) { device.close() }
            }, camHandler)
            return true
        } catch (e: Exception) {
            Log.e(TAG, "openCamera failed", e)
            closeCamera(handle)
            return false
        }
    }

    @JvmStatic
    fun forceCameraKeyframe(handle: Int) {
        cameras[handle]?.codec?.let { codec ->
            try {
                codec.setParameters(Bundle().apply {
                    putInt(MediaCodec.PARAMETER_KEY_REQUEST_SYNC_FRAME, 0)
                })
            } catch (_: Exception) {}
        }
    }

    @JvmStatic
    fun closeCamera(handle: Int) {
        camWanted.remove(handle)
        camHandler.post {
            cameras.remove(handle)?.let { oc ->
                try { oc.session?.close() } catch (_: Exception) {}
                try { oc.device?.close() } catch (_: Exception) {}
                try { oc.codec?.stop() } catch (_: Exception) {}
                try { oc.codec?.release() } catch (_: Exception) {}
                try { oc.surface?.release() } catch (_: Exception) {}
            }
        }
    }
}
