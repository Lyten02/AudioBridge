package app.audiobridge

import android.Manifest
import android.annotation.SuppressLint
import android.content.Context
import android.media.AudioManager
import kotlinx.coroutines.MainScope
import kotlinx.coroutines.flow.merge
import kotlinx.coroutines.launch
import org.json.JSONArray
import org.json.JSONObject

/**
 * Hands native code what only Android knows; it builds the UI state from it and reports the headphone settings to the
 * PCs. Published on every change of the settings; what Android does not announce (permissions, volume) is re-read by
 * [refresh]. Main thread only.
 */
@SuppressLint("StaticFieldLeak") // the application context
object UiFacts {
    private var context: Context? = null
    private var published: String? = null

    /** Idempotent; the first facts are published before it returns. Requires [NativeBridge.init]. */
    fun start(anyContext: Context) {
        if (context != null) return
        context = anyContext.applicationContext
        refresh()
        val prefs = Prefs.get(anyContext)
        MainScope().launch {
            merge(
                prefs.pcs, prefs.micEnabled, prefs.headset, prefs.power, prefs.autostartDone,
                StatusHub.micForeground,
            ).collect { refresh() }
        }
    }

    /** Publishes the current facts if they changed. */
    fun refresh() {
        val context = context ?: return
        val prefs = Prefs.get(context)
        val json = json(
            service = prefs.power.value.enabled && !prefs.power.value.paused,
            batteryPaused = prefs.power.value.paused,
            pcs = prefs.pcs.value,
            mic = prefs.micEnabled.value,
            micReady = StatusHub.micForeground.value,
            micPermission = SetupSteps.hasPermission(context, Manifest.permission.RECORD_AUDIO),
            volume = MediaVolume(context.getSystemService(AudioManager::class.java)).percent(),
            headset = prefs.headset.value,
            setup = SetupSteps.missing(context, prefs.autostartDone.value),
        )
        if (json == published) return
        published = json
        NativeBridge.setUiFacts(json)
    }

    /** `UiFacts` in crates/android-native/src/ui_state.rs. The pairing URIs stay out of it. */
    fun json(
        service: Boolean,
        batteryPaused: Boolean,
        pcs: List<PairedPc>,
        mic: Boolean,
        micReady: Boolean,
        micPermission: Boolean,
        volume: Int?,
        headset: HeadsetSettings,
        setup: List<String>,
    ): String = JSONObject()
        .put("service", service)
        .put("batteryPaused", batteryPaused)
        .put(
            "pcs",
            JSONArray().apply {
                pcs.forEach { put(JSONObject().put("id", it.id).put("name", it.name).put("muted", it.muted)) }
            },
        )
        .put("mic", mic)
        .put("micReady", micReady)
        .put("micPermission", micPermission)
        .put("volume", volume ?: JSONObject.NULL)
        .put("headset", headset.toJson())
        .put("setup", JSONArray(setup))
        .toString()
}
