package app.audiobridge

import org.junit.Assert.*
import org.junit.Test

class WatchdogPolicyTest {
    @Test fun promotionRequiresEveryPermissionAndSwitch() {
        for (mask in 0..63) {
            fun bit(n: Int) = mask and (1 shl n) != 0
            assertEquals(
                "mask=$mask", mask == 63,
                WatchdogPolicy.shouldPromoteMic(bit(0), bit(1), bit(2), !bit(3), bit(4), !bit(5), 0L, null),
            )
        }
    }

    @Test fun refusedLaunchAlsoConsumesCooldown() {
        fun allowed(now: Long) = WatchdogPolicy.shouldPromoteMic(true, true, true, false, true, false, now, 100L)
        assertFalse(allowed(15_099L))
        assertTrue(allowed(15_100L))
    }

    @Test fun singleAlarmFollowsServiceSwitch() {
        assertNull(WatchdogPolicy.delayMillis(false, false))
        assertNull(WatchdogPolicy.delayMillis(false, true))
        assertEquals(3_000L, WatchdogPolicy.delayMillis(true, true))
        assertEquals(900_000L, WatchdogPolicy.delayMillis(true, false))
    }

    @Test fun watchdogSkipsHealthyConnectionsAndDisabledService() {
        assertFalse(WatchdogPolicy.shouldWake(false, false, false))
        assertFalse(WatchdogPolicy.shouldWake(true, true, true))
        assertTrue(WatchdogPolicy.shouldWake(true, false, true))
        assertTrue(WatchdogPolicy.shouldWake(true, true, false))
    }
}
