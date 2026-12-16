package app.airhand.android.ui.tv

import app.airhand.android.core.Codec
import app.airhand.android.core.Preset
import app.airhand.android.core.Quality
import app.airhand.android.ui.QualityParameter
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class TvQualityTest {
    @Test fun allPresetsHaveSelectableValuesWithoutDuplicates() {
        val initial = Preset.DEFAULT.quality(Codec.H265)
        for (param in QualityParameter.entries) {
            val options = param.tvChoices(initial)
            assertEquals(options.distinct(), options)
            assertTrue(options.containsAll(param.choices))
            for (preset in Preset.entries) {
                assertTrue(param.value(preset.quality(initial.codec)) in options)
            }
        }
        assertEquals(0, QualityParameter.SHORT.tvChoices(initial).last())
    }

    @Test fun customValuesStaySelectableAndChangingOneKeepsTheOthers() {
        val initial = Quality(47, 10751, 938, adaptive = false, codec = Codec.AV1)
        for (param in QualityParameter.entries) {
            val options = param.tvChoices(initial)
            assertTrue(param.value(initial) in options)
            val numeric = options.filter { it != 0 }
            assertEquals(numeric.sorted(), numeric)
            for (n in options) {
                val changed = param.apply(initial, n)
                assertEquals(n, param.value(changed))
                assertEquals(initial, param.apply(changed, param.value(initial)))
            }
        }
    }
}
