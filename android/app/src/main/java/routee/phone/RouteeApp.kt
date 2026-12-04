package routee.phone

import android.app.Application

class RouteeApp : Application() {
    override fun onCreate() {
        super.onCreate()
        Phone.init(this)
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
