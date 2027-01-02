package io.usbridge.client

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.net.wifi.WifiManager
import android.os.Build
import android.os.IBinder
import android.util.Log

/** Runs while something is streamed: the system freezes or ends an app that is not on the screen, unless it has one. */
class StreamService : Service() {
    companion object {
        private const val TAG = "StreamService"
        private const val CHANNEL = "stream"
        private const val NOTE = 1003

        /** The app has to be on the screen. */
        fun start(context: Context) {
            try {
                context.startService(Intent(context, StreamService::class.java))
            } catch (error: IllegalStateException) {
                Log.w(TAG, "the app is not on the screen", error)
            }
        }

        fun stop(context: Context) {
            context.stopService(Intent(context, StreamService::class.java))
        }
    }

    /** Without it the radio sleeps between packets to save power, and the sound waits for it. */
    private var wifi: WifiManager.WifiLock? = null

    override fun onCreate() {
        super.onCreate()
        @Suppress("DEPRECATION")
        val mode = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) WifiManager.WIFI_MODE_FULL_LOW_LATENCY else WifiManager.WIFI_MODE_FULL_HIGH_PERF
        wifi = applicationContext.getSystemService(WifiManager::class.java)?.createWifiLock(mode, "usbridge:stream")?.apply {
            setReferenceCounted(false)
            acquire()
        }
    }

    override fun onDestroy() {
        wifi?.release()
        super.onDestroy()
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        try {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) startForeground(NOTE, note(), ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK)
            else startForeground(NOTE, note())
        } catch (error: IllegalStateException) {
            Log.w(TAG, "the app may be frozen in the background", error)
            stopSelf()
        }
        return START_NOT_STICKY
    }

    private fun note(): Notification {
        val channel = NotificationChannel(CHANNEL, "Streaming", NotificationManager.IMPORTANCE_LOW).apply { setShowBadge(false) }
        getSystemService(NotificationManager::class.java).createNotificationChannel(channel)
        val open = PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE)
        return Notification.Builder(this, CHANNEL).setContentTitle("Connected to a machine").setSmallIcon(android.R.drawable.ic_media_play).setContentIntent(open).setOngoing(true).build()
    }

    /** The user swiped the app away. */
    override fun onTaskRemoved(intent: Intent?) = stopSelf()

    override fun onBind(intent: Intent?): IBinder? = null
}
