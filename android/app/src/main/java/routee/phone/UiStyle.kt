package routee.phone

import android.content.Context
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import routee.phone.logic.Look

/** The interface style (Routee or Glass), kept on the phone. */
object UiStyle {
    private const val PREFS = "routee_ui"
    var look by mutableStateOf(Look.ROUTEE)
        private set

    fun load(ctx: Context) {
        look = Look.of(ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE).getString("look", null))
    }

    fun set(ctx: Context, to: Look) {
        look = to
        ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE).edit().putString("look", to.saved).apply()
    }
}
