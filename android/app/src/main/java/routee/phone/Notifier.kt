package routee.phone

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import routee.phone.logic.noticeLine
import routee.phone.logic.shouldPost
import routee.phone.ui.Nav
import routee.phone.ui.Route
import uniffi.routee_phone.Message

/**
 * One notification for each chat that wants you: finished, failed, a question or an approval.
 * It only opens the chat. Nothing is answered from a notification, and the lock screen doesn't
 * show which chat it is.
 */
object Notifier {
    private const val CHANNEL = "chats"
    private const val TAG = "chat"

    /** The app is in front. */
    var visible = false

    private fun manager(context: Context) = context.getSystemService(NotificationManager::class.java)

    fun handle(context: Context, m: Message) {
        when (m) {
            is Message.Notify -> post(context, m)
            is Message.Clear -> cancel(context, m.sessionId)
            // routee is ringing about these: the call replaces their notifications.
            is Message.Ring -> m.items.forEach { cancel(context, it.sessionId) }
            else -> {}
        }
    }

    fun cancel(context: Context, sessionId: String) {
        manager(context)?.cancel(TAG, sessionId.hashCode())
    }

    fun cancelAll(context: Context) {
        val nm = manager(context) ?: return
        nm.activeNotifications.filter { it.tag == TAG }.forEach { nm.cancel(TAG, it.id) }
    }

    private fun post(context: Context, m: Message.Notify) {
        val onScreen = if (visible && Nav.route == Route.CHAT) Nav.chat else null
        if (!shouldPost(m.sessionId, onScreen)) return
        val nm = manager(context) ?: return
        nm.createNotificationChannel(
            NotificationChannel(CHANNEL, context.getString(R.string.channel_chats), NotificationManager.IMPORTANCE_DEFAULT),
        )
        val id = m.sessionId.hashCode()
        val open = PendingIntent.getActivity(
            context, id,
            Intent(context, MainActivity::class.java)
                .addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP or Intent.FLAG_ACTIVITY_NEW_TASK)
                .putExtra(MainActivity.EXTRA_CHAT, m.sessionId),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
        fun base() = Notification.Builder(context, CHANNEL)
            .setSmallIcon(R.drawable.ic_routee)
            .setColor(Palette.accent)
        val locked = base().setContentTitle("routee").setContentText(noticeLine(m.reason)).build()
        nm.notify(
            TAG, id,
            base()
                .setContentTitle(noticeLine(m.reason))
                .setContentText(m.title)
                .setContentIntent(open)
                .setAutoCancel(true)
                .setVisibility(Notification.VISIBILITY_PRIVATE)
                .setPublicVersion(locked)
                .build(),
        )
    }
}
