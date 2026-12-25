package app.audiobridge

import android.content.Context
import android.database.ContentObserver
import android.media.AudioManager
import android.os.Handler
import android.os.Looper
import android.provider.Settings
import android.util.Log
import org.json.JSONObject

/** What a UI request may need from the activity. Settings go to [Prefs], which the service and [UiFacts] observe. */
interface UiHost {
    fun setServiceEnabled(on: Boolean)
    fun setMic(on: Boolean)
    fun setMutedPcs(ids: Set<String>)
    fun setHeadset(settings: HeadsetSettings)
    fun removePc(id: String)

    /** Starts the setup [step] (one of [SetupSteps]); false if Android has no screen for it. */
    fun runSetup(step: String): Boolean
    fun scan()
}

/** Contract events for a UI, called by name from a native thread (see proguard-rules.pro). */
interface UiListener {
    fun onUiEvent(json: String)
}

/**
 * Connects one UI to the contract (docs/UI-CONTRACT.md): [send] takes a request, [sink] gets every event. Native code
 * builds the state, checks requests and controls the PCs; only what needs Android is carried out here. Main thread.
 */
class UiBridge(private val context: Context, private val host: UiHost, private val sink: (String) -> Unit) : UiListener {
    private val main = Handler(Looper.getMainLooper())
    private val volume = MediaVolume(context.getSystemService(AudioManager::class.java))
    private var attached = false

    /** The service watches the volume only while it runs. */
    private val volumeObserver = object : ContentObserver(main) {
        override fun onChange(selfChange: Boolean) = UiFacts.refresh()
    }

    /** `hello` and the current state follow at once. */
    fun attach() {
        if (attached) return
        attached = true
        Native.ensureInit(context)
        UiFacts.refresh()
        context.contentResolver.registerContentObserver(Settings.System.CONTENT_URI, true, volumeObserver)
        NativeBridge.setUiListener(this)
    }

    fun detach() {
        if (!attached) return
        attached = false
        NativeBridge.setUiListener(null)
        context.contentResolver.unregisterContentObserver(volumeObserver)
    }

    fun send(json: String) {
        val answer = JSONObject(NativeBridge.uiCommand(json) ?: return)
        val action = answer.optJSONObject("action")
        val done = action == null || perform(action)
        sink(answer.getJSONObject(if (done) "reply" else "failed").toString())
    }

    override fun onUiEvent(json: String) {
        main.post { if (attached) sink(json) }
    }

    /** `Action` in crates/android-native/src/ui_command.rs. */
    private fun perform(action: JSONObject): Boolean {
        when (val what = action.getString("do")) {
            "service" -> host.setServiceEnabled(action.getBoolean("on"))
            "mic" -> host.setMic(action.getBoolean("on"))
            "volume" -> return volume.set(action.getInt("percent")).also { UiFacts.refresh() }
            "mutedPcs" -> {
                val ids = action.getJSONArray("ids")
                host.setMutedPcs((0 until ids.length()).mapTo(HashSet()) { ids.getString(it) })
            }
            "headset" -> host.setHeadset(HeadsetSettings.fromJson(action.getJSONObject("headset")))
            "unpair" -> host.removePc(action.getString("id"))
            "setup" -> return host.runSetup(action.getString("step"))
            "scan" -> host.scan()
            else -> {
                Log.e("AudioBridge", "unknown ui action $what")
                return false
            }
        }
        return true
    }
}
