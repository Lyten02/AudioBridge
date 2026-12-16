package app.audiobridge

internal object WatchdogPolicy {
    fun delayMillis(shouldRun: Boolean, taskRemoved: Boolean): Long? = when {
        !shouldRun -> null
        taskRemoved -> 3_000L
        else -> 15 * 60_000L
    }

    fun shouldWake(shouldRun: Boolean, running: Boolean, connected: Boolean) =
        shouldRun && (!running || !connected)

    fun shouldPromoteMic(
        shouldRun: Boolean,
        enabled: Boolean,
        granted: Boolean,
        ready: Boolean,
        overlay: Boolean,
        locked: Boolean,
        now: Long,
        lastAttempt: Long?,
    ) = shouldRun && enabled && granted && !ready && overlay && !locked &&
        (lastAttempt == null || now - lastAttempt >= 15_000L)
}
