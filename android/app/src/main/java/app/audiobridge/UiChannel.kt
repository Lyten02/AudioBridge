package app.audiobridge

import android.content.Context
import io.flutter.plugin.common.BinaryMessenger
import io.flutter.plugin.common.EventChannel
import io.flutter.plugin.common.MethodChannel

/**
 * Carries the UI contract (docs/UI-CONTRACT.md) between the Flutter screen and [UiBridge] as JSON strings: requests
 * come through a method channel, `hello`, `state` and answers leave through an event channel. Main thread.
 */
class UiChannel(messenger: BinaryMessenger, context: Context, host: UiHost) : EventChannel.StreamHandler {
    private var events: EventChannel.EventSink? = null
    private val bridge = UiBridge(context.applicationContext, host) { events?.success(it) }
    private val requests = MethodChannel(messenger, "audiobridge/ui")
    private val state = EventChannel(messenger, "audiobridge/ui/state")

    init {
        requests.setMethodCallHandler { call, result ->
            val json = call.arguments as? String
            if (call.method != "send" || json == null) {
                result.notImplemented()
            } else {
                bridge.send(json)
                result.success(null)
            }
        }
        state.setStreamHandler(this)
    }

    override fun onListen(arguments: Any?, sink: EventChannel.EventSink) {
        events = sink
        bridge.attach()
    }

    override fun onCancel(arguments: Any?) {
        bridge.detach()
        events = null
    }

    fun close() {
        onCancel(null)
        requests.setMethodCallHandler(null)
        state.setStreamHandler(null)
    }
}
