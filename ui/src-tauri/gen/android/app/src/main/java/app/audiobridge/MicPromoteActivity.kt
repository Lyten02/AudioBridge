package app.audiobridge

import android.app.Activity
import android.app.KeyguardManager
import android.provider.Settings
import android.util.Log

/** Brief while-in-use context. Never request permissions or change the user's mic setting. */
class MicPromoteActivity : Activity() {
    @Suppress("DEPRECATION")
    override fun onResume() {
        super.onResume()
        try {
            val prefs = Prefs.get(this)
            if (prefs.shouldRun() && prefs.micEnabled.value && Settings.canDrawOverlays(this) &&
                !getSystemService(KeyguardManager::class.java).isKeyguardLocked
            ) {
                BridgeService.start(this, fromForeground = true)
            }
        } catch (e: RuntimeException) {
            Log.w("AudioBridge", "Mic promotion refused", e)
        } finally {
            finish()
            overridePendingTransition(0, 0)
        }
    }
}
