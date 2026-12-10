package routee.phone

import android.content.ComponentName
import android.content.Context
import android.content.pm.PackageManager

/**
 * The launcher icon follows the desktop's palette. The manifest has one `activity-alias` per
 * palette, each the same screen under a different icon; this keeps exactly one of them enabled.
 * A theme with no icon of its own (a custom theme, say) gets the wisteria one.
 */
object AppIcon {
    private const val DEFAULT = "wisteria"

    /** Palette id -> alias class name, as declared in AndroidManifest.xml. */
    private val ALIASES = mapOf(
        "wisteria" to "IconWisteria",
        "caput-mortuum" to "IconCaputMortuum",
        "baker-miller" to "IconBakerMiller",
        "eigengrau" to "IconEigengrau",
        "yinmn" to "IconYinmn",
    )

    /** The palette whose icon a theme uses: "yinmn-light" is "yinmn"; anything unknown is wisteria. */
    fun paletteOf(themeName: String): String {
        val id = themeName.removeSuffix("-light")
        return if (id in ALIASES) id else DEFAULT
    }

    /** Enables the alias for [themeName]'s palette and disables the others; a no-op when it already is. */
    fun sync(ctx: Context, themeName: String) {
        val want = paletteOf(themeName)
        val pm = ctx.packageManager
        fun component(id: String) = ComponentName(ctx.packageName, "routee.phone.${ALIASES.getValue(id)}")
        fun on(id: String) = when (pm.getComponentEnabledSetting(component(id))) {
            PackageManager.COMPONENT_ENABLED_STATE_ENABLED -> true
            PackageManager.COMPONENT_ENABLED_STATE_DISABLED -> false
            else -> id == DEFAULT // never set: the manifest's own default
        }
        fun set(id: String, enabled: Boolean) = pm.setComponentEnabledSetting(
            component(id),
            if (enabled) PackageManager.COMPONENT_ENABLED_STATE_ENABLED else PackageManager.COMPONENT_ENABLED_STATE_DISABLED,
            PackageManager.DONT_KILL_APP,
        )
        if (on(want) && ALIASES.keys.all { it == want || !on(it) }) return
        // Turn the new one on first, so the launcher never has no entry for routee.
        if (!on(want)) set(want, true)
        for (id in ALIASES.keys) if (id != want && on(id)) set(id, false)
    }
}
