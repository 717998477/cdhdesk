package app.airhand.android.controller

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class TerminalCommandsTest {
    @Test fun previewEvenTrailingReturnsAndInvisibleControls() {
        for (text in listOf("echo 1\r", "\n", "a\r\nb", "a\u001bb", "\u0003", "\t", "\u2028")) {
            assertTrue(TerminalCommands.needsReview(text))
        }
        assertFalse(TerminalCommands.needsReview("echo 'Hello 世界 🌱'"))
    }

    @Test fun localHistoryIsBoundedRecentAndDoesNotCaptureDraftsOrPrivateCommands() {
        val editor = TerminalCommands()
        editor.draft = "still editing"
        listOf("", " private", "line1\nline2", "a\tb", "a".repeat(1025)).forEach(editor::submitted)
        assertTrue(editor.suggestions().isEmpty())
        repeat(45) { editor.submitted("echo $it") }
        editor.submitted("echo 41")
        assertEquals(40, editor.suggestions().size)
        assertEquals(listOf("echo 41", "echo 44", "echo 43", "echo 42", "echo 40"), editor.suggestions("ECHO 4"))
        assertTrue(TerminalCommands().suggestions().isEmpty())
        editor.clearHistory()
        assertTrue(editor.suggestions().isEmpty())
        assertEquals("still editing", editor.draft)
    }
}
