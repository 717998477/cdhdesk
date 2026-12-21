package app.airhand.android.ui.terminal

import org.junit.Assert.assertEquals
import org.junit.Test

class TerminalWheelTest {
    @Test
    fun highResolutionWheelKeepsFractions() {
        val wheel = TerminalWheel()
        assertEquals(0, wheel.add(0.25f))
        assertEquals(2, wheel.add(2.5f))
        assertEquals(1, wheel.add(0.25f))
        assertEquals(-3, wheel.add(-3f))
    }

    @Test
    fun reversingDirectionDropsPreviousRemainder() {
        val wheel = TerminalWheel()
        assertEquals(0, wheel.add(0.75f))
        assertEquals(0, wheel.add(-0.5f))
        assertEquals(-1, wheel.add(-0.5f))
        assertEquals(0, wheel.add(Float.NaN))
        assertEquals(1, wheel.add(1f))
    }
}
