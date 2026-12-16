package app.airhand.android.ui.session

import app.airhand.android.controller.RemoteSession.Mode
import app.airhand.android.core.OsKind
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class SessionMenuTest {
    @Test
    fun viewerHasNoInputTabsEvenIfHostSupportsGamepads() {
        val tabs = sessionPages(Mode.VIEW_ONLY, OsKind.WINDOWS, displays = 2, gamepads = true)
        assertEquals(listOf(SessionTab.QUICK, SessionTab.MEDIA), tabs.keys.toList())
        assertEquals(listOf(SessionPage.VIDEO, SessionPage.AUDIO, SessionPage.DISPLAYS), tabs[SessionTab.MEDIA])
    }

    @Test
    fun extendDisplayAndSingleScreenOmitTheDisplayPicker() {
        for ((mode, count) in listOf(Mode.CONTROL to 1, Mode.EXTENSION to 2)) {
            val tabs = sessionPages(mode, OsKind.MAC, count, gamepads = false)
            assertEquals(listOf(SessionPage.VIDEO, SessionPage.AUDIO), tabs[SessionTab.MEDIA])
            assertEquals(listOf(SessionPage.GAME), tabs[SessionTab.GAME])
        }
    }

    @Test
    fun phoneHasNavigationKeysInsteadOfGameControls() {
        for (os in listOf(OsKind.ANDROID, OsKind.IOS)) {
            val tabs = sessionPages(Mode.CONTROL, os, displays = 1, gamepads = true)
            assertFalse(SessionTab.GAME in tabs)
            assertEquals(listOf(SessionPage.NAVIGATION), tabs[SessionTab.KEYS])
            assertEquals(listOf(SessionPage.MOUSE_TOUCH, SessionPage.KEYBOARD, SessionPage.CLIPBOARD), tabs[SessionTab.INPUT])
        }
        val desktop = sessionPages(Mode.CONTROL, OsKind.WINDOWS, displays = 2, gamepads = true)
        assertFalse(SessionTab.KEYS in desktop)
        assertEquals(listOf(SessionPage.GAME, SessionPage.GAMEPADS), desktop[SessionTab.GAME])
        assertTrue(SessionTab.HELP in desktop)
    }
}
