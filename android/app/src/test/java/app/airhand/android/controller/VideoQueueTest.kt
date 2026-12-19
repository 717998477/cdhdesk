package app.airhand.android.controller

import app.airhand.android.core.Codec
import org.junit.Assert.*
import org.junit.Test

class VideoQueueTest {
    private val buffers = VideoBuffers()
    private val acks = mutableListOf<Int>()
    private val queue = VideoQueue()

    private fun packet(seq: Int, key: Boolean = false, length: Int = 10): VideoPacket {
        val header = Media.Video(seq, key, Codec.H265, 1088, 2400, seq * 1000L)
        val borrowed = buffers.borrow()
        val data = borrowed ?: ByteArray(Media.HEADER + length)
        data[3] = Media.HEADER.toByte()
        return VideoPacket(header, data, Media.HEADER + length, if (borrowed != null) buffers else null, acks::add)
    }

    @Test fun burstBeforeFirstInputSlotKeepsDecodableFramesAndSkipsBrokenDeltas() {
        repeat(12) { assertTrue(queue.offer(packet(it, key = it == 0), synced = false)) }
        assertTrue(acks.isEmpty())
        assertFalse(queue.offer(packet(12), synced = false))
        assertTrue(queue.needKey)
        assertEquals(12, queue.size)
        assertTrue(queue.removeFirst().also { it.finish() }.key)
        // 即使现在有了空位，第 13 帧仍依赖已经丢掉的第 12 帧。
        assertFalse(queue.offer(packet(13), synced = false))
        val key = packet(14, key = true)
        assertTrue(queue.offer(key, synced = false))
        assertFalse(queue.needKey)
        assertEquals(1, queue.size)
        assertSame(key, queue.removeFirst())
        key.finish()
        assertTrue(queue.offer(packet(15), synced = false))
        queue.removeFirst().finish()
        assertEquals((0..15).toList(), acks)
        assertEquals(16, List(16) { buffers.borrow()!! }.toSet().size)
    }

    @Test fun overflowingBurstCanResumeFromTheNewestQueuedKeyframe() {
        repeat(13) { assertTrue(queue.offer(packet(it, key = it % 5 == 0), synced = false)) }
        assertEquals((0..9).toList(), acks)
        assertFalse(queue.needKey)
        assertEquals(3, queue.size)
        assertTrue(queue.first().key)
        for (seq in 10..12) {
            val p = queue.removeFirst()
            assertEquals(seq * 1000L, p.ptsUs)
            p.finish()
        }
        assertEquals((0..12).toList(), acks)
    }

    @Test fun syncQueueRemainsBoundedAndAnIncomingKeyframeReplacesTheBacklog() {
        repeat(120) { assertTrue(queue.offer(packet(it, key = it == 0), synced = true)) }
        assertEquals(120, queue.size)
        assertEquals((0..119).toList(), acks)
        assertTrue(queue.offer(packet(120, key = true), synced = true))
        assertEquals(1, queue.size)
        queue.removeFirst().finish()
        assertEquals((0..120).toList(), acks)
    }

    @Test fun byteLimitAndReconnectPreserveAckAndKeyframeBoundaries() {
        val small = VideoQueue(maxBytes = 24)
        assertTrue(small.offer(packet(1, key = true), synced = true))
        assertTrue(small.offer(packet(2), synced = true))
        assertFalse(small.offer(packet(3), synced = true))
        assertTrue(small.offer(packet(4, key = true, length = 24), synced = false))
        small.clear(confirm = false)
        assertFalse(small.offer(packet(5), synced = false))
        assertTrue(small.offer(packet(6, key = true, length = 24), synced = false))
        small.removeFirst().finish()
        assertEquals(listOf(1, 2, 3, 5, 6), acks)
    }
}
