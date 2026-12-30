package app.audiobridge

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class PowerPolicyTest {
    private val ready = PowerPolicy(enabled = true)
    private val unplugged = ready.update(false, 10)
    private val paused = unplugged.update(false, 300_010)

    @Test
    fun repeatedStartsKeepTheOriginalFiveMinutes() {
        assertEquals(300_010L, unplugged.deadline)
        assertEquals(unplugged, unplugged.update(false, 300_009))
        assertTrue(paused.paused)
        assertEquals(paused, paused.update(false, 900_000))
    }

    @Test
    fun powerCancelsTheDeadlineOrResumesAnAutomaticPause() {
        assertEquals(ready, unplugged.update(true, 299_000))
        assertEquals(ready, unplugged.update(true, 310_000))
        assertEquals(ready, paused.update(true, 310_000))
        assertEquals(610_000L, ready.update(false, 310_000).deadline)
    }

    @Test
    fun manualOnLastsUntilTheNextCharge() {
        val manual = paused.update(false, 310_000, switch = true)
        assertTrue(manual.manual)
        assertFalse(manual.paused)
        assertEquals(manual, manual.update(false, 900_000))
        val charged = manual.update(true, 901_000)
        assertEquals(ready, charged)
        assertTrue(charged.update(false, 902_000).update(false, 1_202_000).paused)
    }

    @Test
    fun manualOffNeverResumes() {
        val off = paused.update(false, 310_000, switch = false)
        assertEquals(PowerPolicy(false), off)
        assertEquals(off, off.update(true, 320_000).update(false, 330_000))
        assertEquals(ready, off.update(true, 340_000, switch = true))
    }
}
