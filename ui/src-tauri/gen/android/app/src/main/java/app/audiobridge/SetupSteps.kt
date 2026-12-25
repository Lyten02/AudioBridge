package app.audiobridge

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.os.Build
import android.os.PowerManager
import androidx.core.content.ContextCompat

/** Setup steps by their contract names (docs/UI-CONTRACT.md, `setup`). */
object SetupSteps {
    const val NOTIFICATIONS = "notifications"
    const val MICROPHONE = "microphone"
    const val BATTERY = "battery"
    const val AUTOSTART = "autostart"

    /** The steps still missing, in the order to show them. */
    fun missing(context: Context, autostartDone: Boolean): List<String> = buildList {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
            !hasPermission(context, Manifest.permission.POST_NOTIFICATIONS)
        ) add(NOTIFICATIONS)
        if (!hasPermission(context, Manifest.permission.RECORD_AUDIO)) add(MICROPHONE)
        if (!context.getSystemService(PowerManager::class.java).isIgnoringBatteryOptimizations(context.packageName)) {
            add(BATTERY)
        }
        if (isXiaomi() && !autostartDone) add(AUTOSTART)
    }

    fun hasPermission(context: Context, permission: String): Boolean =
        ContextCompat.checkSelfPermission(context, permission) == PackageManager.PERMISSION_GRANTED

    private fun isXiaomi(): Boolean {
        val vendors = setOf("xiaomi", "redmi", "poco")
        return Build.MANUFACTURER.lowercase() in vendors || Build.BRAND.lowercase() in vendors
    }
}
