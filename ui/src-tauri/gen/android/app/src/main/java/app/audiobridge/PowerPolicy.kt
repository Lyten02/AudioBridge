package app.audiobridge

/** The user's switch is independent of the pause. Deadlines use elapsed time within one boot. */
internal data class PowerPolicy(
    val enabled: Boolean,
    val paused: Boolean = false,
    val manual: Boolean = false,
    val deadline: Long? = null,
) {
    fun update(plugged: Boolean, now: Long, switch: Boolean? = null): PowerPolicy = when {
        switch != null -> PowerPolicy(enabled = switch, manual = switch && !plugged)
        !enabled || plugged -> PowerPolicy(enabled)
        manual || paused -> this
        deadline == null -> copy(deadline = now + 300_000L)
        now >= deadline -> copy(paused = true, deadline = null)
        else -> this
    }
}
