package app.audiobridge

import android.app.Activity
import androidx.appcompat.app.AppCompatActivity
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Channel
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin

@InvokeArg
class OpenArgs {
    lateinit var events: Channel
}

@InvokeArg
class SendArgs {
    lateinit var json: String
}

/**
 * Carries the UI contract (docs/UI-CONTRACT.md) between the web screen and [UiBridge]. Called by name from
 * ui/src-tauri/src/link_android.rs; the events are its `LinkEvent`. Lines flow only while the screen is visible.
 * Main thread.
 */
@TauriPlugin
class UiPlugin(private val activity: Activity) : Plugin(activity) {
    private var events: Channel? = null
    private val bridge = UiBridge(activity.applicationContext, activity as UiHost) { line ->
        events?.send(JSObject().put("kind", "line").put("line", line))
    }

    /** A reloaded page opens the link again: the old page's channel is dropped. */
    @Command
    fun open(invoke: Invoke) {
        val channel = invoke.parseArgs(OpenArgs::class.java).events
        bridge.detach()
        events = channel
        channel.send(JSObject().put("kind", "up"))
        bridge.attach()
        invoke.resolve()
    }

    @Command
    fun send(invoke: Invoke) {
        bridge.send(invoke.parseArgs(SendArgs::class.java).json)
        invoke.resolve()
    }

    override fun onStop(activity: AppCompatActivity) {
        if (activity === this.activity) bridge.detach()
    }

    /** Back on the screen: `hello` and the current state follow at once. */
    override fun onRestart(activity: AppCompatActivity) {
        if (activity === this.activity && events != null) bridge.attach()
    }

    override fun onDestroy(activity: AppCompatActivity) {
        if (activity !== this.activity) return
        bridge.detach()
        events = null
    }
}
