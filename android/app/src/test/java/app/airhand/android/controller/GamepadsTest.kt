package app.airhand.android.controller

import android.view.InputDevice
import android.view.KeyEvent
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class GamepadsTest {
    /** 设备声明了手柄能力：字母键盘的方向键留给键盘，手柄的十字键仍然发给手柄 */
    @Test
    fun keyboardArrowsAndGamepadDpadShareKeyCodes() {
        val directions = listOf(
            Triple(KeyEvent.KEYCODE_DPAD_UP, "ArrowUp", XInput.DPAD_UP),
            Triple(KeyEvent.KEYCODE_DPAD_DOWN, "ArrowDown", XInput.DPAD_DOWN),
            Triple(KeyEvent.KEYCODE_DPAD_LEFT, "ArrowLeft", XInput.DPAD_LEFT),
            Triple(KeyEvent.KEYCODE_DPAD_RIGHT, "ArrowRight", XInput.DPAD_RIGHT),
        )
        for ((code, key, bit) in directions) {
            assertNull(key, XInput.keyButton(code, InputDevice.KEYBOARD_TYPE_ALPHABETIC))
            assertEquals(key, KeyMap.code(code))
            assertEquals(bit, XInput.keyButton(code, InputDevice.KEYBOARD_TYPE_NON_ALPHABETIC))
            assertEquals(bit, XInput.keyButton(code, InputDevice.KEYBOARD_TYPE_NONE))
        }
    }

    @Test
    fun dedicatedGamepadButtonsStillWorkOnCompositeKeyboards() {
        assertEquals(XInput.A, XInput.keyButton(KeyEvent.KEYCODE_BUTTON_A, InputDevice.KEYBOARD_TYPE_ALPHABETIC))
        assertNull(XInput.keyButton(KeyEvent.KEYCODE_A, InputDevice.KEYBOARD_TYPE_ALPHABETIC))
    }
}
