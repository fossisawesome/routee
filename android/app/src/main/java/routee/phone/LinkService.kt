package routee.phone

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ServiceInfo
import android.os.IBinder
import android.util.Log
import androidx.core.app.ServiceCompat
import androidx.core.content.ContextCompat
import uniffi.routee_phone.relayHost
import uniffi.routee_phone.Link
import uniffi.routee_phone.PhoneException

/**
 * Keeps the link to routee up while the phone is paired, so routee can ring it (docs/phone.md,
 * "Connection"). A foreground service: Android would otherwise close the socket once the app is
 * in the background.
 *
 * Reconnects with backoff (2 s doubling to 60 s). If routee refuses the phone (revoked from the
 * PC), the pairing is useless: the service stops and says so instead of retrying forever.
 */
class LinkService : Service() {
    @Volatile private var running = false
    private var thread: Thread? = null
    private val wake = Object()

    private val lockWatcher = object : BroadcastReceiver() {
        override fun onReceive(ctx: Context, intent: Intent) = Phone.reportLock()
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        instance = this
        val ch = NotificationChannel(CHANNEL_LINK, getString(R.string.channel_link), NotificationManager.IMPORTANCE_MIN)
        getSystemService(NotificationManager::class.java)?.createNotificationChannel(ch)
        // System broadcasts still reach a not-exported receiver.
        val filter = IntentFilter().apply {
            addAction(Intent.ACTION_SCREEN_ON)
            addAction(Intent.ACTION_SCREEN_OFF)
            addAction(Intent.ACTION_USER_PRESENT)
        }
        ContextCompat.registerReceiver(this, lockWatcher, filter, ContextCompat.RECEIVER_NOT_EXPORTED)
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        goForeground(inCall = Phone.callState == Phone.CallState.ACTIVE)
        if (!running) {
            running = true
            thread = Thread(::connectLoop, "routee-link").also { it.start() }
        } else {
            poke()
        }
        return START_STICKY
    }

    override fun onDestroy() {
        running = false
        poke()
        instance = null
        Phone.disconnect()
        unregisterReceiver(lockWatcher)
        super.onDestroy()
    }

    private fun goForeground(inCall: Boolean) {
        val open = PendingIntent.getActivity(
            this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE,
        )
        val n = Notification.Builder(this, CHANNEL_LINK)
            .setSmallIcon(R.drawable.ic_routee)
            .setContentTitle(if (inCall) "On a call with routee" else "Connected to routee")
            .setContentIntent(open)
            .setColor(Palette.accent)
            .setOngoing(true)
            .build()
        // During a call the service also holds the microphone and the call types, so recording
        // keeps going with the screen off. Android refuses those types if the permission or
        // the call isn't there: fall back to the link alone rather than crash.
        val types = ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE or
            if (inCall) ServiceInfo.FOREGROUND_SERVICE_TYPE_PHONE_CALL or ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE else 0
        try {
            ServiceCompat.startForeground(this, NOTIFICATION, n, types)
        } catch (e: Exception) {
            Log.w(TAG, "foreground types refused ($e), keeping the link only")
            ServiceCompat.startForeground(this, NOTIFICATION, n, ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE)
        }
    }

    private fun poke() = synchronized(wake) { wake.notifyAll() }

    private fun pause(ms: Long) = synchronized(wake) { if (running) wake.wait(ms) }

    private fun connectLoop() {
        var backoff = MIN_BACKOFF
        while (running) {
            val saved = SecureStore(this).load()
            if (saved == null) {
                Phone.setStatus("not paired")
                stopSelf()
                return
            }
            if (Phone.link?.isOpen() == true) {
                pause(MAX_BACKOFF)
                continue
            }
            Phone.setStatus("connecting to ${saved.pcName}…")
            try {
                val link = Link.connect(saved.identity, saved.credentials, Phone)
                if (!running) {
                    // Stopped (or the PC forgotten) while connecting.
                    link.disconnect()
                    return
                }
                Phone.attached(link)
                backoff = MIN_BACKOFF
                // Wait until the link ends ([linkEnded] wakes us).
                while (running && link.isOpen()) pause(MAX_BACKOFF)
            } catch (e: PhoneException.Denied) {
                Phone.setStatus("routee no longer knows this phone: pair it again")
                stopSelf()
                return
            } catch (e: PhoneException) {
                val relay = saved.credentials.relay
                Phone.setStatus(if (relay != null) "can't reach routee via ${relayHost(relay)}, retrying" else "routee is offline, retrying")
                Log.i(TAG, "connect failed: ${e.message}")
                pause(backoff)
                backoff = (backoff * 2).coerceAtMost(MAX_BACKOFF)
            }
        }
    }

    companion object {
        private const val TAG = "routee"
        const val CHANNEL_LINK = "link"
        private const val NOTIFICATION = 1
        private const val MIN_BACKOFF = 2_000L
        private const val MAX_BACKOFF = 60_000L

        @Volatile private var instance: LinkService? = null

        fun start(ctx: Context) {
            ctx.startForegroundService(Intent(ctx, LinkService::class.java))
        }

        fun stop(ctx: Context) {
            ctx.stopService(Intent(ctx, LinkService::class.java))
        }

        /** The link closed: reconnect now rather than at the next timeout. */
        fun linkEnded() {
            instance?.poke()
        }

        fun callStarted(ctx: Context) {
            instance?.goForeground(inCall = true)
        }

        fun callEnded(ctx: Context) {
            instance?.goForeground(inCall = false)
        }
    }
}
