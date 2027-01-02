package app.airhand.android.host

import android.content.Context
import android.util.Log
import java.io.IOException
import java.io.OutputStream
import java.net.InetAddress
import java.net.ServerSocket
import java.net.Socket
import java.util.concurrent.CopyOnWriteArrayList

/**
 * 把控制端手机发来的摄像头画面（JPEG 帧）转给被控手机上装了 Airhand LSPosed 模块的目标 App。
 *
 * 目标 App 进程里的模块通过本地套接字连接这里：
 * - 优先使用 Linux 抽象命名空间 LocalSocket（不需要 INTERNET 权限）
 * - 同时监听 127.0.0.1 的 TCP 端口做兜底（目标 App 有 INTERNET 权限时可用）
 * 协议：4 字节大端长度 + 一帧 baseline JPEG，循环发送最新帧。
 */
internal object CameraRelay {
    private const val TAG = "airhand"
    private const val SOCKET_NAME = "airhand_camera_stream"
    private const val TCP_PORT = 53671

    private val clients = CopyOnWriteArrayList<Client>()
    private val lock = Object()
    private var latest: ByteArray? = null
    private var version = 0L
    private var running = false
    private var localServer: android.net.LocalServerSocket? = null
    private var tcpServer: ServerSocket? = null

    @Synchronized
    fun start(context: Context) {
        if (running) return
        running = true
        try {
            val ls = android.net.LocalServerSocket(SOCKET_NAME)
            localServer = ls
            Thread({ acceptLocal(ls) }, "airhand-camera-local").apply { isDaemon = true; start() }
        } catch (e: Throwable) {
            Log.w(TAG, "camera relay local socket failed: ${e.message}")
        }
        try {
            val ss = ServerSocket(TCP_PORT, 8, InetAddress.getByName("127.0.0.1"))
            tcpServer = ss
            Thread({ acceptTcp(ss) }, "airhand-camera-tcp").apply { isDaemon = true; start() }
        } catch (e: Throwable) {
            Log.w(TAG, "camera relay tcp socket failed: ${e.message}")
        }
    }

    @Synchronized
    fun stop() {
        running = false
        runCatching { localServer?.close() }
        runCatching { tcpServer?.close() }
        localServer = null
        tcpServer = null
        for (c in clients) c.close()
        clients.clear()
        synchronized(lock) {
            latest = null
            version++
            lock.notifyAll()
        }
    }

    fun offer(jpeg: ByteArray) {
        if (jpeg.size < 4 || jpeg.size > 512 * 1024) return
        if (jpeg[0] != 0xFF.toByte() || jpeg[1] != 0xD8.toByte()) return
        synchronized(lock) {
            latest = jpeg
            version++
            lock.notifyAll()
        }
    }

    private fun acceptLocal(server: android.net.LocalServerSocket) {
        while (running) {
            val s = try { server.accept() } catch (e: Throwable) { break }
            addClient(Client(s.inputStream, s.outputStream) { runCatching { s.close() } })
        }
    }

    private fun acceptTcp(server: ServerSocket) {
        while (running) {
            val s = try { server.accept() } catch (e: Throwable) { break }
            addClient(Client(s.getInputStream(), s.getOutputStream()) { runCatching { s.close() } })
        }
    }

    private fun addClient(c: Client) {
        if (!running) { c.close(); return }
        clients.add(c)
        c.start()
    }

    private inner class Client(
        private val input: java.io.InputStream,
        private val out: OutputStream,
        private val closeSocket: () -> Unit,
    ) {
        @Volatile private var closed = false

        fun start() {
            Thread({
                var sent = -1L
                try {
                    while (!closed && running) {
                        var frame: ByteArray? = null
                        var v = 0L
                        var done = false
                        synchronized(lock) {
                            while (!closed && running && (latest == null || version == sent)) {
                                lock.wait(500)
                            }
                            if (!running || closed) {
                                done = true
                            } else {
                                frame = latest
                                v = version
                            }
                        }
                        if (done) break
                        val data = frame ?: continue
                        sent = v
                        val len = data.size
                        val head = byteArrayOf(
                            (len ushr 24).toByte(), (len ushr 16).toByte(),
                            (len ushr 8).toByte(), len.toByte(),
                        )
                        out.write(head)
                        out.write(data)
                        out.flush()
                    }
                } catch (_: Throwable) {
                } finally {
                    close()
                }
            }, "airhand-camera-client").apply { isDaemon = true; start() }
        }

        fun close() {
            if (closed) return
            closed = true
            runCatching { input.close() }
            runCatching { out.close() }
            closeSocket()
            clients.remove(this)
            synchronized(lock) { lock.notifyAll() }
        }
    }
}
