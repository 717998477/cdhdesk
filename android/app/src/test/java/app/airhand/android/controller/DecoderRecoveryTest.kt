package app.airhand.android.controller

import app.airhand.android.controller.DecodeWatchdog.Action
import app.airhand.android.core.Codec
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class DecoderRecoveryTest {
    private val host = Codec.entries
    private val selection = CodecSelection(host)
    private val watch = DecodeWatchdog()

    @Test fun desktopOnlyCodecsAreNeverSelectedEvenWhenTheHostOffersThem() {
        assertEquals(listOf(Codec.AV1, Codec.H265, Codec.H264), selection.available(host))
        for (codec in listOf(Codec.AV1_HIGH, Codec.RIV)) {
            assertFalse(codec in Codec.ANDROID)
            assertEquals(Codec.AV1, selection.pick(host, codec))
            assertEquals(Codec.H264, selection.pick(listOf(codec, Codec.H264), null))
        }
    }

    @Test fun handshakeAndReconnectUseTheSamePriorityAndRespectFailures() {
        assertEquals(Codec.AV1, selection.pick(host, null))
        assertEquals(Codec.H264, selection.pick(host, Codec.H264))
        assertEquals(Codec.H265, selection.reject(Codec.AV1, host))
        assertTrue(selection.rejected(Codec.AV1))
        assertEquals(Codec.H265, selection.pick(host, Codec.AV1))
        assertEquals(Codec.H264, selection.reject(Codec.H265, host))
        assertEquals(Codec.H264, selection.pick(host, null))
        assertEquals(Codec.H264, selection.reject(Codec.H264, host))
        assertFalse(selection.rejected(Codec.H264))
        selection.retry(Codec.AV1)
        assertEquals(Codec.AV1, selection.pick(host, Codec.AV1))
    }

    @Test fun fallbackRequiresBothEndsAndNeverUpgradesAFailedPreference() {
        assertEquals(Codec.H264, selection.reject(Codec.H265, host))
        assertEquals(Codec.H264, selection.pick(host, Codec.H265))
        val noHevc = listOf(Codec.AV1, Codec.H264)
        assertEquals(Codec.H264, CodecSelection(noHevc).reject(Codec.AV1, host))
        assertEquals(Codec.H264, CodecSelection(host).reject(Codec.AV1, noHevc))
    }

    @Test fun singleKeyframeAndContinuousInputBothTimeOutWithoutOutput() {
        for (count in listOf(1, 60)) {
            watch.reset()
            repeat(count) { watch.input(it * 20L) }
            assertEquals(Action.WAIT, watch.check(1499))
            assertEquals(Action.PROBE, watch.check(1500))
            assertEquals(Action.WAIT, watch.check(3999))
            assertEquals(Action.FAIL, watch.check(4000))
        }
    }

    @Test fun idleSurfaceChangeAndLateOutputDoNotTriggerFallback() {
        watch.input(0)
        watch.progress()
        assertEquals(Action.STOP, watch.check(5000))
        watch.input(6000)
        assertEquals(Action.PROBE, watch.check(7500))
        assertEquals(Action.STOP, watch.check(10000))
        watch.input(11000)
        watch.input(12000)
        assertEquals(Action.PROBE, watch.check(12500))
        watch.progress()
        assertEquals(Action.STOP, watch.check(16000))
        watch.input(17000)
        watch.reset()
        assertEquals(Action.STOP, watch.check(22000))
    }

    @Test fun burstsAndRecoveryKeyframesDoNotRestartTheTimeoutOrFailEarly() {
        repeat(8) { burst ->
            repeat(32) { watch.input(burst * 500L + it) }
            assertEquals(if (burst == 3) Action.PROBE else Action.WAIT, watch.check(burst * 500L + 32, queued = true))
        }
        assertEquals(Action.FAIL, watch.check(4000, queued = true))
    }

    @Test fun lateOutputDoesNotHideAStuckInputQueueAfterTheSenderStops() {
        watch.input(0)
        watch.progress()
        assertEquals(Action.WAIT, watch.check(1500, queued = true))
        assertEquals(Action.PROBE, watch.check(3000, queued = true))
        assertEquals(Action.FAIL, watch.check(5500, queued = true))
        watch.progress()
        assertEquals(Action.STOP, watch.check(6000, queued = false))
    }

    @Test fun missingAndRewrittenOutputTimestampsOnlyAgeOutTimingSamples() {
        val times = DecodeTimes()
        repeat(1000) {
            val pts = it * 33_333L
            times[pts] = it.toLong()
            times.remove(pts / 1000 * 1000)
        }
        assertEquals(32, times.size)
        assertFalse(times.containsKey(33_333L))
        assertEquals(999L, times.remove(999 * 33_333L))
        assertEquals(998L, times.remove(998 * 33_333L))
    }

    @Test fun transientBlackAndStaticBlackAreNotProofOfDecoderFailure() {
        val blank = intArrayOf(0xff000000.toInt(), 0xff030402.toInt())
        val check = Av1StartupCheck()
        check.input(25000)
        check.input(18000)
        assertEquals(Av1StartupCheck.Action.PROBE, check.sample(blank))
        check.input(200)
        assertEquals(Av1StartupCheck.Action.RETEST, check.sample(blank))
        assertEquals(Av1StartupCheck.Action.DONE, check.sample(blank))
        val working = Av1StartupCheck()
        working.input(10000)
        working.sample(blank)
        working.input(12000)
        assertEquals(Av1StartupCheck.Action.DONE, working.sample(blank + 0xff123456.toInt()))
    }

    @Test fun blackDespiteRenderingAndNewKeyframeIsAFailure() {
        val check = Av1StartupCheck()
        val blank = intArrayOf(0xff000000.toInt())
        check.input(10000)
        assertEquals(Av1StartupCheck.Action.PROBE, check.sample(blank))
        check.input(20000)
        assertEquals(Av1StartupCheck.Action.RETEST, check.sample(blank))
        assertEquals(Av1StartupCheck.Action.FAIL, check.sample(blank))
    }
}
