package app.audiobridge

internal object WatchdogPolicy {
    fun delayMillis(shouldRun: Boolean, taskRemoved: Boolean): Long? = when {
        !shouldRun -> null
        taskRemoved -> 3_000L
        else -> 15 * 60_000L
    }

    /** Only restores a killed process: a running service that finds no PC rests on purpose to save battery. */
    fun shouldRestart(shouldRun: Boolean, running: Boolean) = shouldRun && !running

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
