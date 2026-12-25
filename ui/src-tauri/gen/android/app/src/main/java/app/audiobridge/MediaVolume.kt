package app.audiobridge

import android.media.AudioManager
import android.os.Build
import android.util.Log
import kotlin.math.roundToInt

/** The phone's media (STREAM_MUSIC) volume in percent of its range. */
class MediaVolume(private val audio: AudioManager) {
    private val min =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) audio.getStreamMinVolume(AudioManager.STREAM_MUSIC) else 0
    private val max = audio.getStreamMaxVolume(AudioManager.STREAM_MUSIC)

    /** Null if it cannot be read or changed. */
    fun percent(): Int? {
        if (audio.isVolumeFixed || max <= min) return null
        val index = audio.getStreamVolume(AudioManager.STREAM_MUSIC)
        return ((index - min) * 100f / (max - min)).roundToInt().coerceIn(0, 100)
    }

    /** False if Android refused. */
    fun set(percent: Int): Boolean {
        val index = (min + (max - min) * percent.coerceIn(0, 100) / 100f).roundToInt()
        return try {
            audio.setStreamVolume(AudioManager.STREAM_MUSIC, index, 0)
            true
        } catch (e: SecurityException) {
            // Do Not Disturb policy may refuse volume changes.
            Log.w("AudioBridge", "media volume change refused", e)
            false
        }
    }
}
