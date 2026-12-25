package app.airhand.android.controller

import android.view.InputDevice
import android.view.KeyEvent
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class GamepadsTest {
    private val directions = listOf(
        Triple(KeyEvent.KEYCODE_DPAD_UP, "ArrowUp", XInput.DPAD_UP),
        Triple(KeyEvent.KEYCODE_DPAD_DOWN, "ArrowDown", XInput.DPAD_DOWN),
        Triple(KeyEvent.KEYCODE_DPAD_LEFT, "ArrowLeft", XInput.DPAD_LEFT),
        Triple(KeyEvent.KEYCODE_DPAD_RIGHT, "ArrowRight", XInput.DPAD_RIGHT),
    )

    private val noQuery: (IntArray) -> Boolean = { error("不需要查询设备按键") }

    /** 设备声明了手柄能力：字母键盘的方向键留给键盘，手柄的十字键仍然发给手柄 */
    @Test
    fun keyboardArrowsAndGamepadDpadShareKeyCodes() {
        for ((code, key, bit) in directions) {
            assertNull(key, XInput.keyButton(code, InputDevice.KEYBOARD_TYPE_ALPHABETIC, noQuery))
            assertEquals(key, KeyMap.code(code))
            assertEquals(bit, XInput.keyButton(code, InputDevice.KEYBOARD_TYPE_NON_ALPHABETIC) { false })
            assertEquals(bit, XInput.keyButton(code, InputDevice.KEYBOARD_TYPE_NONE, noQuery))
        }
    }

    /** 刚连上时 Android 可能还没把复合键盘认作字母键盘。手柄上零散的字母快捷键不算。 */
    @Test
    fun nonAlphabeticDeviceWithAFullSetOfLettersKeepsItsArrows() {
        val type = InputDevice.KEYBOARD_TYPE_NON_ALPHABETIC
        val letters = KeyEvent.KEYCODE_A..KeyEvent.KEYCODE_Z
        val shortcuts = setOf(KeyEvent.KEYCODE_W, KeyEvent.KEYCODE_A, KeyEvent.KEYCODE_S, KeyEvent.KEYCODE_D)
        for ((code, key, bit) in directions) {
            assertNull(key, XInput.keyButton(code, type) { it.all(letters::contains) })
            assertEquals(bit, XInput.keyButton(code, type) { it.all(shortcuts::contains) })
        }
    }

    @Test
    fun dedicatedGamepadButtonsStillWorkOnCompositeKeyboards() {
        for (type in listOf(InputDevice.KEYBOARD_TYPE_ALPHABETIC, InputDevice.KEYBOARD_TYPE_NON_ALPHABETIC)) {
            assertEquals(XInput.A, XInput.keyButton(KeyEvent.KEYCODE_BUTTON_A, type, noQuery))
            assertNull(XInput.keyButton(KeyEvent.KEYCODE_A, type, noQuery))
        }
    }
}
