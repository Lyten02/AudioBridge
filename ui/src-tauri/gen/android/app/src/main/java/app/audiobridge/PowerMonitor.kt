package app.audiobridge

import android.app.AlarmManager
import android.app.PendingIntent
import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.BroadcastReceiver
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.os.BatteryManager
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.provider.Settings
import android.util.Log
import androidx.core.content.ContextCompat

/** Main thread. Listen while the app lives; a one-shot charging job also works after process death. */
internal object PowerMonitor {
    private const val JOB = 17
    private var listening = false
    private var armed: Long? = null
    private val main = Handler(Looper.getMainLooper())
    private var awakeDeadline: Runnable? = null
    private var lastPlugged: Boolean? = null

    private fun plugged(battery: Intent?) = (battery?.getIntExtra(BatteryManager.EXTRA_PLUGGED, 0) ?: 0) != 0

    private val receiver = object : BroadcastReceiver() {
        override fun onReceive(context: Context, intent: Intent) {
            // POWER_DISCONNECTED can arrive before Android updates the sticky battery snapshot.
            if (plugged(intent) != lastPlugged) reconcile(context)
        }
    }

    fun refresh(context: Context, switch: Boolean? = null): Boolean {
        val app = context.applicationContext
        val prefs = Prefs.get(app)
        val active = prefs.pcs.value.isNotEmpty() && (switch ?: prefs.power.value.enabled)
        if (active != listening) {
            if (active) {
                val filter = IntentFilter(Intent.ACTION_BATTERY_CHANGED)
                ContextCompat.registerReceiver(app, receiver, filter, ContextCompat.RECEIVER_NOT_EXPORTED)
            } else {
                app.unregisterReceiver(receiver)
            }
            listening = active
        }
        val battery = app.registerReceiver(null, IntentFilter(Intent.ACTION_BATTERY_CHANGED))
        val plugged = plugged(battery)
        lastPlugged = plugged
        val boot = Settings.Global.getInt(app.contentResolver, Settings.Global.BOOT_COUNT, -1)
        val state = prefs.updatePower(plugged || prefs.pcs.value.isEmpty(), SystemClock.elapsedRealtime(), boot, switch)
        val deadline = state.deadline.takeIf { active }
        if (deadline == null || deadline != armed) {
            val alarms = app.getSystemService(AlarmManager::class.java)
            val operation = PendingIntent.getBroadcast(
                app, 0, Intent(app, PowerDeadline::class.java), PendingIntent.FLAG_IMMUTABLE,
            )
            awakeDeadline?.let { main.removeCallbacks(it) }
            awakeDeadline = null
            if (deadline == null) {
                alarms.cancel(operation)
            } else {
                // Inexact alarms can be batched even with a recording lock held. Keep the awake path punctual.
                alarms.setAndAllowWhileIdle(AlarmManager.ELAPSED_REALTIME_WAKEUP, deadline, operation)
                awakeDeadline = Runnable { reconcile(app) }.also {
                    main.postDelayed(it, deadline - SystemClock.elapsedRealtime())
                }
            }
            armed = deadline
        }
        val jobs = app.getSystemService(JobScheduler::class.java)
        if (active && state.paused) {
            if (jobs.getPendingJob(JOB) == null) {
                val job = JobInfo.Builder(JOB, ComponentName(app, ChargingJob::class.java))
                    .setRequiresCharging(true).build()
                if (jobs.schedule(job) != JobScheduler.RESULT_SUCCESS) Log.w("AudioBridge", "Charging job refused")
            }
        } else {
            jobs.cancel(JOB)
        }
        return prefs.shouldRun()
    }

    fun reconcile(context: Context) {
        if (!refresh(context)) {
            BridgeService.stop(context)
        } else if (!BridgeService.running) {
            try {
                BridgeService.start(context, fromForeground = false)
            } catch (e: RuntimeException) {
                Log.w("AudioBridge", "Power transition start refused", e)
                WatchdogReceiver.schedule(context, true)
            }
        }
    }
}

class PowerDeadline : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) = PowerMonitor.reconcile(context)
}

class ChargingJob : JobService() {
    override fun onStartJob(params: JobParameters): Boolean {
        PowerMonitor.reconcile(this)
        // The cable may already have been removed by the time Android delivers the job.
        if (Prefs.get(this).power.value.paused) {
            jobFinished(params, true)
            return true
        }
        return false
    }

    override fun onStopJob(params: JobParameters) = Prefs.get(this).power.value.paused
}
