package app.airhand.android.data

import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Test

class SavedDeviceTest {
    @Test
    fun autoPrivacyIsOptInPerDevice() {
        val old = SavedDevice.parse(JSONObject().put("code", "482913").put("hostOs", "Windows 11"))
        assertFalse(old.autoPrivacy)
        val enabled = old.copy(autoPrivacy = true)
        assertEquals(enabled, SavedDevice.parse(enabled.toJson()))
        assertFalse(SavedDevice.parse(enabled.toJson().put("autoPrivacy", "true")).autoPrivacy)
    }

    @Test
    fun autoHostMuteIsOptInAndIndependentOfPrivacy() {
        val old = SavedDevice.parse(JSONObject().put("code", "482913").put("autoPrivacy", true))
        assertFalse(old.autoHostMute)
        val enabled = old.copy(autoPrivacy = false, autoHostMute = true)
        assertEquals(enabled, SavedDevice.parse(enabled.toJson()))
        assertFalse(SavedDevice.parse(enabled.toJson().put("autoHostMute", "true")).autoHostMute)
    }

    /** 互换 Ctrl 和 ⌘：默认关闭（以前保存的设备没有这一项也是关闭），打开之后记得住 */
    @Test
    fun ctrlCommandSwapIsOffByDefaultAndRemembered() {
        val old = SavedDevice.parse(JSONObject().put("code", "482913").put("hostOs", "macOS"))
        assertFalse(old.swapCtrlCommand)
        val on = old.copy(swapCtrlCommand = true)
        assertEquals(on, SavedDevice.parse(on.toJson()))
    }
}
