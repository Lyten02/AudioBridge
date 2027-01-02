package app.audiobridge

/** JNI surface of libaudiobridge.so (crates/android-native). Shape fixed by the shared contract. */
object NativeBridge {
    init {
        System.loadLibrary("audiobridge")
    }

    /** Idempotent; starts the runtime and logging (logcat tag "AudioBridge"). */
    external fun init(filesDir: String, deviceName: String, appVersion: String)

    /** Returns JSON `{"id":"<peer_id>","name":"LYTEN"}`, or null if [uri] is not a valid pairing URI. Works before [init]. */
    external fun parsePairing(uri: String): String?

    /** Sets the full set of PCs to stay connected to (JSON array of pairing URIs); `[]` disconnects all. */
    external fun setPeers(urisJson: String)

    /** Sets the full set of PC ids whose audio is muted on the phone (JSON array of ids); `[]` unmutes all. */
    external fun setMuted(idsJson: String)

    /**
     * Phone mic state: [enabled] = the user's mic switch; [ready] = RECORD_AUDIO is granted and the service holds FGS
     * type microphone. Native capture needs both; PCs see both.
     */
    external fun setMicState(enabled: Boolean, ready: Boolean)

    /** Phone media volume in percent (0..100) reported to the PCs; -1 = unknown. */
    external fun setVolume(percent: Int)

    /**
     * Remote control of the connected PC [peerId]: [action] is one of the `PC_*` constants, [value] is 0/1 for the
     * switches, 0..100 for [PC_VOLUME] and a `MEDIA_*` command for [PC_MEDIA]. Dropped (logged) if that PC is not
     * connected.
     */
    external fun controlPc(peerId: String, action: Int, value: Int)

    /** The default network changed: PCs being searched for are retried at once. Does not end the dormant state. */
    external fun networkChanged()

    /** The default network is metered (cellular): unreachable PCs are given up after about 30 s. */
    external fun setMetered(metered: Boolean)

    /**
     * A PC may be reachable now: ends the dormant state and retries PCs waiting for their next attempt. Connected PCs
     * are not disturbed.
     */
    external fun wake()
    external fun renewMic()

    external fun statusJson(): String

    /**
     * Native calls [StatusListener.onStatus] on each status change (debounced ≥250 ms) and the remote-control
     * callbacks as requests arrive, from a native thread.
     */
    external fun setListener(listener: StatusListener?)

    /** The whole [UiFacts.json]. */
    external fun setUiFacts(factsJson: String)

    /** [UiListener.onUiEvent] gets `hello`, the current state and every later one; null stops them. */
    external fun setUiListener(listener: UiListener?)

    /**
     * One request of the UI contract. Returns `{"reply":{…}}`, or with `"action"` and `"failed"` what Kotlin has to do
     * first (see [UiBridge]); null before [init].
     */
    external fun uiCommand(json: String): String?

    // [controlPc] actions; keep in sync with crates/android-native/src/controls.rs.
    const val PC_AUDIO = 0
    const val PC_MIC = 1
    const val PC_MIC_DEFAULT = 2
    const val PC_VOLUME = 3
    const val PC_MUTE = 4
    const val PC_MEDIA = 5

    // [PC_MEDIA] commands; keep in sync with `MediaCommand::code` in crates/core/src/proto.rs.
    const val MEDIA_PLAY = 0
    const val MEDIA_PAUSE = 1
    /** Pause if the PC plays, otherwise play (decided by the PC from its real state). */
    const val MEDIA_PLAY_PAUSE = 2
    const val MEDIA_NEXT = 3
    const val MEDIA_PREVIOUS = 4
}
