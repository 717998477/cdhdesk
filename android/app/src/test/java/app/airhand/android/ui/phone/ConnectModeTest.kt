package app.airhand.android.ui.phone

import app.airhand.android.controller.RemoteSession.Mode
import app.airhand.android.core.OsKind
import app.airhand.android.data.Settings
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class ConnectModeTest {
    @Test
    fun canAlwaysReturnToTheInitialCodeMode() {
        val modes = listOf(Mode.CONTROL, Mode.VIEW_ONLY, Mode.EXTENSION, null)
        for (initial in modes) {
            var settings = Settings(hostViewOnly = true).withCodeMode(initial)
            for (next in modes) {
                settings = settings.withCodeMode(next)
                assertEquals(next, settings.codeMode)
                settings = Settings.parse(settings.withCodeMode(initial).toJson())
                assertEquals(initial, settings.codeMode)
                assertTrue(settings.hostViewOnly)
            }
        }
    }

    @Test
    fun switchingFromLegacyTerminalClearsOtherFlags() {
        val old = Settings(preferTerminal = true, preferViewOnly = true, preferExtension = true)
        assertEquals(null, old.codeMode)
        assertEquals(Settings(), old.withCodeMode(Mode.CONTROL))
        assertEquals(Settings(preferViewOnly = true), old.withCodeMode(Mode.VIEW_ONLY))
        assertEquals(Settings(preferTerminal = true), old.withCodeMode(null))
    }

    @Test
    fun savedDevicesOpenTheDesktopExceptForViewOnlyAppleMobileHosts() {
        for (os in OsKind.entries) {
            assertEquals(if (os == OsKind.IOS) Mode.VIEW_ONLY else Mode.CONTROL, os.deviceMode)
        }
    }
}
