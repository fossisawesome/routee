package routee.phone

import android.app.Application

class RouteeApp : Application() {
    override fun onCreate() {
        super.onCreate()
        // The theme routee sent last; "nothing" until a PC has sent one.
        Palette.load(this)
        Phone.init(this)
        Phone.notice = { Notifier.handle(this, it) }
        CallService.register(this)
        // Paired already: keep the link up from the start, so routee can ring.
        if (SecureStore(this).load() != null) {
            try {
                LinkService.start(this)
            } catch (_: Exception) {
                // Started from the background (e.g. after an update): the app's screen starts it.
            }
        }
    }
}
