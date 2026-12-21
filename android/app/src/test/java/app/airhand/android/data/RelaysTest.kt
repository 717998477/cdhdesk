package app.airhand.android.data

import org.json.JSONArray
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class RelaysTest {
    private val home = "home:4433"
    private val work = "work:4433"
    private val a = "ab".repeat(32)
    private val b = "12".repeat(32)

    @Test fun selectionAndTrustAreIndependentOfTheHost() {
        val old = Settings.parse(JSONObject().put("server", home).put("fingerprint", "")
            .put("trustedServer", home).put("trustedFp", a))
        assertEquals(home, old.selectedRelay.server)
        val added = old.withRelay(null, " $work ", "", " Work ")
        assertEquals(work, added.selectedRelay.server)
        assertEquals("Work", added.selectedRelay.label)
        assertEquals(old.primaryRelay, added.primaryRelay)
        assertEquals(JSONObject.NULL, added.selectedRelay.trustJson())

        val learned = added.withTrust(work, b)
        assertFalse(added.selectedRelay.needsRestart(learned.selectedRelay))
        assertEquals(learned, learned.withTrust(work, a))
        val renamed = learned.withRelay(work, work, "", "Office")
        assertFalse(learned.selectedRelay.needsRestart(renamed.selectedRelay))
        assertEquals(renamed, Settings.parse(renamed.toJson()))
        assertEquals(b, (renamed.selectedRelay.trustJson() as JSONObject).getString("fp"))
        assertEquals(a, (renamed.primaryRelay.trustJson() as JSONObject).getString("fp"))
        val switched = renamed.selectRelay(home)
        assertEquals(old.primaryRelay, switched.selectedRelay)
        assertEquals(renamed, switched.selectRelay(work))
        assertEquals(renamed, renamed.selectRelay("unknown:1"))
        val movedHost = renamed.withRelay(home, "new:4433", "")
        assertNull(movedHost.primaryRelay.remembered)
        assertEquals(renamed.selectedRelay, movedHost.selectedRelay)
        val reset = renamed.withRelay(work, work, "", forget = true)
        assertTrue(renamed.selectedRelay.needsRestart(reset.selectedRelay))
        assertNull(reset.selectedRelay.remembered)
        val pinned = renamed.withRelay(work, work, List(32) { "AB" }.joinToString(":"))
        assertEquals(a, pinned.selectedRelay.fingerprint)
        assertEquals(pinned, pinned.withTrust(work, b))
        assertEquals(JSONObject.NULL, pinned.selectedRelay.trustJson())
        val moved = renamed.withRelay(work, "[::1]:4433", "")
        assertEquals("[::1]:4433", moved.selectedRelay.server)
        assertNull(moved.selectedRelay.remembered)
        assertEquals(moved, moved.withTrust(work, b))
        val removed = moved.withoutRelay("[::1]:4433")
        assertEquals(old, removed)
        assertEquals(old, removed.withTrust("[::1]:4433", b))
    }

    @Test fun rejectDuplicateInvalidAndDamagedServers() {
        val settings = Settings(server = home).withRelay(null, work, "")
        for (address in listOf(" HOME:4433", "Work:4433", "r:0", "r:+80", "a b:1", "2001:db8::1:123", "no-port")) {
            assertEquals(settings, settings.withRelay(null, address, ""))
        }
        assertEquals(settings, settings.withRelay(home, work, ""))
        assertEquals(settings, settings.withRelay(work, home, ""))
        assertEquals(settings, settings.withRelay(null, "other:4433", "ab"))
        val damaged = settings.toJson().put("relays", JSONArray().put(Relay(work, remembered = "bad").toJson()))
        assertEquals(home, Settings.parse(damaged).selectedRelay.server)
        assertTrue(Settings.parse(damaged).relays.isEmpty())
    }

    @Test fun legacyDevicesAreMigratedOnceAndSameCodesNeverShareCredentialsOrPreferences() {
        val code = "123456"
        var file = """[{"code":"123456","hostKey":"key1","resume":"token1","alias":"Desk"}]"""
        val old = DeviceStore(home, file) { file = it }
        val homeId = deviceKey(home, code)
        val workId = deviceKey(work, code)
        val desk = old.get(homeId)!!
        assertEquals(home, desk.server)
        val store = DeviceStore(work, file) { file = it }
        assertNull(store.get(workId))
        store.connected(work, code, "Laptop", "macOS", "token2", "key2")
        store.rename(workId, "Office")
        store.setAutoPrivacy(workId, true)
        store.setAutoHostMute(workId, true)
        store.setSwapCtrlCommand(workId, true)
        store.connected(home, code, "", "", "renewed", null)
        val saved = DeviceStore(work, file) { file = it }
        assertEquals("renewed", saved.get(homeId)?.resume)
        assertEquals("key1", saved.get(homeId)?.hostKey)
        assertFalse(saved.get(homeId)!!.autoPrivacy)
        val laptop = saved.get(workId)!!
        assertEquals("Office", laptop.title())
        assertEquals("key2", laptop.hostKey)
        assertEquals("token2", laptop.resume)
        assertTrue(laptop.swapCtrlCommand && laptop.autoHostMute && laptop.autoPrivacy)
        saved.delete(homeId)
        assertNull(saved.get(homeId))
        saved.restore(desk)
        assertEquals(laptop, saved.get(workId))
        assertEquals(desk, saved.get(homeId))
    }
}
