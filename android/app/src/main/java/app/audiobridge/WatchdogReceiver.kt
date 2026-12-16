package app.audiobridge

import android.app.AlarmManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.util.Log
import androidx.core.content.ContextCompat

class WakeReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        // Never forward caller-controlled extras or change any switches.
        if (intent.action == ACTION_WAKE && Prefs.get(context).shouldRun()) wake(context)
    }
}

internal const val ACTION_WAKE = "app.audiobridge.action.WAKE"

private fun wake(context: Context) {
    try {
        ContextCompat.startForegroundService(context, Intent(context, BridgeService::class.java).setAction(ACTION_WAKE))
    } catch (e: RuntimeException) {
        Log.w("AudioBridge", "Background wake refused", e)
    }
}

class WatchdogReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        val enabled = Prefs.get(context).shouldRun()
        // Rearm even if the system refuses this particular start.
        schedule(context, enabled)
        if (WatchdogPolicy.shouldWake(enabled, BridgeService.running, StatusHub.status.value.connectedPeers.isNotEmpty())) {
            wake(context)
        }
    }

    companion object {
        fun schedule(context: Context, shouldRun: Boolean, taskRemoved: Boolean = false) {
            val alarms = context.getSystemService(AlarmManager::class.java)
            val operation = PendingIntent.getBroadcast(
                context, 0, Intent(context, WatchdogReceiver::class.java), PendingIntent.FLAG_IMMUTABLE,
            )
            val delay = WatchdogPolicy.delayMillis(shouldRun, taskRemoved)
            if (delay == null) {
                alarms.cancel(operation)
            } else {
                alarms.setAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, System.currentTimeMillis() + delay, operation)
            }
        }
    }
}
