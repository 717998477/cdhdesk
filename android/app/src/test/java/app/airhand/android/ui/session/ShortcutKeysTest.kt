package app.airhand.android.ui.session

import android.view.KeyEvent
import app.airhand.android.controller.KeyMap
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** 无障碍过滤在输入法、窗口之前。返回 true 的事件不会再送给窗口。 */
class ShortcutKeysTest {
    private val keys = ShortcutKeys()
    private val sent = mutableListOf<String>()
    private var swap = false
    private val keyboard = KeyboardController({ swap }) { events ->
        for (event in events) {
            val key = event as JSONObject
            sent += key.getString("code") + if (key.getBoolean("down")) "↓" else "↑"
        }
    }

    private fun down(code: Int, meta: Int = 0, repeats: Int = 0, device: Int = 1) =
        keys.handle(device, code, KeyEvent.ACTION_DOWN, repeats, meta, system = true) {
            keyboard.keyDown(checkNotNull(KeyMap.code(code)), meta, device)
            true
        }

    private fun up(code: Int, meta: Int = 0, device: Int = 1) =
        keys.handle(device, code, KeyEvent.ACTION_UP, 0, meta, system = true) {
            keyboard.keyUp(checkNotNull(KeyMap.code(code)), device)
            true
        }

    @Test
    fun holdAltAndTabTwiceThenReleaseAltFirst() {
        assertTrue(down(KeyEvent.KEYCODE_ALT_RIGHT))
        assertTrue(down(KeyEvent.KEYCODE_TAB, KeyEvent.META_ALT_ON))
        assertTrue(up(KeyEvent.KEYCODE_TAB, KeyEvent.META_ALT_ON))
        assertTrue(down(KeyEvent.KEYCODE_TAB, KeyEvent.META_ALT_ON))
        assertTrue(up(KeyEvent.KEYCODE_ALT_RIGHT))
        assertTrue(up(KeyEvent.KEYCODE_TAB))
        assertFalse(up(KeyEvent.KEYCODE_TAB))
        assertEquals(listOf("AltRight↓", "Tab↓", "Tab↑", "Tab↓", "AltRight↑", "Tab↑"), sent)
    }

    @Test
    fun winAndWinRUsePhysicalKeys() {
        assertTrue(down(KeyEvent.KEYCODE_META_LEFT))
        assertTrue(up(KeyEvent.KEYCODE_META_LEFT))
        assertTrue(down(KeyEvent.KEYCODE_META_LEFT))
        assertTrue(down(KeyEvent.KEYCODE_R, KeyEvent.META_META_ON))
        assertTrue(up(KeyEvent.KEYCODE_R))
        assertTrue(up(KeyEvent.KEYCODE_META_LEFT))
        assertEquals(listOf("MetaLeft↓", "MetaLeft↑", "MetaLeft↓", "KeyR↓", "KeyR↑", "MetaLeft↑"), sent)
    }

    @Test
    fun ctrlSpaceKeepsMacMappingAndReleasesOnFocusLoss() {
        swap = true
        assertTrue(down(KeyEvent.KEYCODE_CTRL_LEFT))
        assertTrue(down(KeyEvent.KEYCODE_SPACE, KeyEvent.META_CTRL_ON))
        keys.clear()
        keyboard.releaseKeys()
        assertFalse(up(KeyEvent.KEYCODE_SPACE))
        assertFalse(up(KeyEvent.KEYCODE_CTRL_LEFT))
        assertEquals(listOf("MetaLeft↓", "Space↓", "Space↑", "MetaLeft↑"), sent)
    }

    @Test
    fun typingAndShiftStayWithImeEvenWhenModifiersChange() {
        assertFalse(down(KeyEvent.KEYCODE_SHIFT_LEFT, KeyEvent.META_SHIFT_ON))
        assertFalse(down(KeyEvent.KEYCODE_A, KeyEvent.META_SHIFT_ON))
        assertFalse(down(KeyEvent.KEYCODE_A, KeyEvent.META_ALT_ON, repeats = 1))
        assertFalse(up(KeyEvent.KEYCODE_A, KeyEvent.META_ALT_ON))
        assertFalse(up(KeyEvent.KEYCODE_SHIFT_LEFT, KeyEvent.META_ALT_ON))
        assertFalse(down(KeyEvent.KEYCODE_TAB))
        assertTrue(sent.isEmpty())
    }

    @Test
    fun releaseAndRepeatsBelongToOriginalKeyboard() {
        assertTrue(down(KeyEvent.KEYCODE_TAB, KeyEvent.META_ALT_ON))
        assertFalse(up(KeyEvent.KEYCODE_TAB, device = 2))
        assertTrue(down(KeyEvent.KEYCODE_TAB, repeats = 1))
        assertTrue(up(KeyEvent.KEYCODE_TAB))
        assertFalse(down(KeyEvent.KEYCODE_TAB, KeyEvent.META_ALT_ON, repeats = 2))
    }

    @Test
    fun unplugReleasesOnlyThatKeyboardAndForgetsItsShortcut() {
        assertTrue(down(KeyEvent.KEYCODE_CTRL_RIGHT, device = 2))
        assertTrue(down(KeyEvent.KEYCODE_META_LEFT))
        assertTrue(down(KeyEvent.KEYCODE_R, KeyEvent.META_META_ON))
        keys.removeDevice(1)
        keyboard.releaseKeys(1)
        assertFalse(up(KeyEvent.KEYCODE_R))
        assertFalse(up(KeyEvent.KEYCODE_META_LEFT))
        assertTrue(up(KeyEvent.KEYCODE_CTRL_RIGHT, device = 2))
        assertEquals(listOf("ControlRight↓", "MetaLeft↓", "KeyR↓", "KeyR↑", "MetaLeft↑", "ControlRight↑"), sent)
    }

    @Test
    @Suppress("DEPRECATION") // ACTION_MULTIPLE 也要原样交还系统。
    fun localKeysAndUnmappedEventsAreNotConsumed() {
        for (key in listOf(
            KeyEvent.KEYCODE_BACK, KeyEvent.KEYCODE_HOME, KeyEvent.KEYCODE_APP_SWITCH, KeyEvent.KEYCODE_POWER,
            KeyEvent.KEYCODE_VOLUME_UP, KeyEvent.KEYCODE_VOLUME_DOWN, KeyEvent.KEYCODE_VOLUME_MUTE,
            KeyEvent.KEYCODE_BUTTON_A, KeyEvent.KEYCODE_UNKNOWN,
        )) {
            assertFalse(down(key, KeyEvent.META_META_ON))
            assertFalse(up(key))
        }
        assertFalse(keys.handle(1, KeyEvent.KEYCODE_CTRL_LEFT, KeyEvent.ACTION_MULTIPLE, 0, 0, system = true) { true })
        assertTrue(sent.isEmpty())
    }

    @Test
    fun failedForwardDoesNotClaimTheRelease() {
        assertFalse(keys.handle(1, KeyEvent.KEYCODE_ALT_LEFT, KeyEvent.ACTION_DOWN, 0, 0, system = true) { false })
        assertFalse(up(KeyEvent.KEYCODE_ALT_LEFT))
    }

    @Test
    fun beforeImeAltOnlyJoinsWhenCapturing() {
        assertFalse(isShortcut(KeyEvent.KEYCODE_ALT_LEFT, 0, system = false))
        assertFalse(isShortcut(KeyEvent.KEYCODE_TAB, KeyEvent.META_ALT_ON, system = false))
        assertTrue(isShortcut(KeyEvent.KEYCODE_ALT_LEFT, KeyEvent.META_CTRL_ON, system = false))
        assertTrue(isShortcut(KeyEvent.KEYCODE_C, KeyEvent.META_META_ON, system = false))
        assertTrue(isShortcut(KeyEvent.KEYCODE_TAB, KeyEvent.META_ALT_ON, system = true))
    }
}
