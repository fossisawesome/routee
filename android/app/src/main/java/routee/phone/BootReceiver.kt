package routee.phone

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.util.Log

/** Brings the link back after a reboot or an update, if the phone is paired. */
class BootReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != Intent.ACTION_BOOT_COMPLETED && intent.action != Intent.ACTION_MY_PACKAGE_REPLACED) return
        if (SecureStore(context).load() == null) return
        try {
            LinkService.start(context)
        } catch (e: Exception) {
            Log.w("routee", "couldn't reconnect after boot: $e")
        }
    }
}
