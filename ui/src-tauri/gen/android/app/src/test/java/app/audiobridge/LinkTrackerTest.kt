package app.audiobridge

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class LinkTrackerTest {
    private val tracker = LinkTracker()

    private fun change(joinedWifi: Boolean, metered: Boolean, first: Boolean = false) =
        LinkTracker.Change(first, joinedWifi, metered)

    @Test fun firstNetworkIsOnlyRemembered() {
        assertEquals(change(first = true, joinedWifi = false, metered = false), tracker.update(wifi = true, metered = false))
        assertNull(tracker.update(wifi = true, metered = false))
    }

    @Test fun comingHomeJoinsWifiOnce() {
        tracker.update(wifi = false, metered = true)
        assertEquals(change(joinedWifi = true, metered = false), tracker.update(wifi = true, metered = false))
        assertNull(tracker.update(wifi = true, metered = false))
        assertEquals(change(joinedWifi = false, metered = true), tracker.update(wifi = false, metered = true))
    }

    @Test fun wifiAfterALostNetworkCounts() {
        tracker.update(wifi = true, metered = false)
        tracker.lost()
        assertEquals(change(joinedWifi = true, metered = false), tracker.update(wifi = true, metered = false))
    }

    @Test fun meteredFlagAloneIsNotANewWifi() {
        tracker.update(wifi = true, metered = false)
        assertEquals(change(joinedWifi = false, metered = true), tracker.update(wifi = true, metered = true))
    }
}
