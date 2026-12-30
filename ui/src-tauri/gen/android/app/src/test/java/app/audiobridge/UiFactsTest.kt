package app.audiobridge

import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test

class UiFactsTest {
    private val headset = HeadsetSettings(
        enabled = true, singleEarbud = true, doubleTap = TapAction.PlayPause, tripleTap = TapAction.VolumeUp, targetId = "a",
    )

    /** The shape `ui_state.rs` parses in its own test. */
    @Test
    fun `facts have the native shape and no pairing uri`() {
        val json = UiFacts.json(
            service = true, batteryPaused = false,
            pcs = listOf(PairedPc("a", "PC", "audiobridge://pair?secret", muted = true)),
            mic = true, micReady = false, micPermission = true, volume = null, headset = headset,
            setup = listOf(SetupSteps.MICROPHONE),
        )
        assertFalse(json.contains("audiobridge://"))
        val expected = """{"service":true,"batteryPaused":false,"pcs":[{"id":"a","name":"PC","muted":true}],"mic":true,"micReady":false,
            "micPermission":true,"volume":null,"headset":{"enabled":true,"single":true,"double":"play_pause",
            "triple":"volume_up","target":"a"},"setup":["microphone"]}"""
        assertEquals(JSONObject(expected).toString(), JSONObject(json).toString())
    }

    @Test
    fun `headset settings survive the contract form`() {
        assertEquals(headset, HeadsetSettings.fromJson(JSONObject(headset.toJson().toString())))
        val automatic = headset.copy(targetId = null, doubleTap = TapAction.Nothing)
        assertEquals(automatic, HeadsetSettings.fromJson(JSONObject(automatic.toJson().toString())))
    }
}
