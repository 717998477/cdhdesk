package app.airhand.android.controller

import app.airhand.android.core.Codec
import org.junit.Assert.*
import org.junit.Test

class VideoBuffersTest {
    private val header = Media.Video(19, true, Codec.H264, 1920, 1080, 45_000)

    @Test
    fun earlyAckDoesNotReleaseAnUndecodedFrame() {
        val buffers = VideoBuffers()
        val borrowed = List(16) { buffers.borrow()!! }
        assertEquals(16, borrowed.toSet().size)
        assertTrue(borrowed.sumOf { it.size } <= 1024 * 1024)
        val acks = mutableListOf<Int>()
        val b = borrowed.first()
        b[3] = Media.HEADER.toByte()
        val packet = VideoPacket(header, b, Media.HEADER + 8, buffers, acks::add)
        packet.ack()
        assertEquals(listOf(19), acks)
        assertNull(buffers.borrow())
        packet.finish()
        packet.finish()
        assertEquals(listOf(19), acks)
        assertSame(b, buffers.borrow())
        assertNull(buffers.borrow())
    }

    @Test
    fun usesTheActualPayloadLengthEvenWhenAnOldFrameLeftParameterSetsInTheBuffer() {
        val buffers = VideoBuffers()
        val b = buffers.borrow()!!
        b[3] = 30 // 扩展包头
        val payload = byteArrayOf(0, 0, 1, 0x67, 1, 0, 0, 1, 0x68, 2)
        payload.copyInto(b, 30)
        byteArrayOf(0, 0, 1, 0x65, 3).copyInto(b, 30 + payload.size)
        val acks = mutableListOf<Int>()
        val packet = VideoPacket(header, b, 30 + payload.size, buffers, acks::add)
        assertEquals(30, packet.offset)
        assertEquals(payload.size, packet.length)
        assertArrayEquals(byteArrayOf(0, 0, 0, 1, 0x68, 2), VideoDecoder.csd(packet)[1])
        packet.finish()
        assertEquals(listOf(19), acks)
        val next = VideoPacket(header, buffers.borrow()!!, 35, buffers, acks::add)
        assertTrue(VideoDecoder.csd(next).isEmpty())
        next.finish(confirm = false) // 断线重连时不再确认旧会话
        assertSame(b, buffers.borrow())
        assertEquals(listOf(19), acks)
    }
}
