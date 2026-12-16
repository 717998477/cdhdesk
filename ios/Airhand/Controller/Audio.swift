import AVFoundation
import Foundation
import os

/// 一个 Opus 包（48 kHz 立体声，20 ms），带着采集时间和到达时刻（抖动缓冲据此量晚到量）
struct AudioPacket {
    var start: Bool
    var ptsUs: Int64
    var data: Data
    var arrivedNs: Int64
}

/// 声音的输入输出：一个 AVAudioEngine 同时负责播放对方的声音和录本机的麦克风
/// （同一个引擎才能做回声消除：对方的声音从扬声器放出来，不会再被录回去）
final class AudioIO {
    static let shared = AudioIO()
    private enum InputError: Error { case invalidFormat }

    // 配置、设备变更和启停都在同一条队列上。实时回调只读延迟和当前图绑定的播放器。
    private let queue = DispatchQueue(label: "airhand.audio.io")
    private var engine: AVAudioEngine?
    private var changes: NSObjectProtocol?
    private var player: AudioPlayer?
    private var mic: MicCapture?
    private var renderLock = os_unfair_lock()
    private var latencyNs: Int64 = 0

    private init() {
        let nc = NotificationCenter.default
        nc.addObserver(forName: AVAudioSession.routeChangeNotification, object: nil, queue: nil) { [weak self] note in
            let reason = note.userInfo?[AVAudioSessionRouteChangeReasonKey] as? UInt
            self?.queue.async { [weak self] in
                self?.updateLatency()
                // setCategory 自己也会触发通知，不能在每次路由变化后都重建引擎。
                if reason == AVAudioSession.RouteChangeReason.newDeviceAvailable.rawValue {
                    self?.resumeIfNeeded()
                }
            }
        }
        nc.addObserver(forName: AVAudioSession.interruptionNotification, object: nil, queue: nil) { [weak self] note in
            guard note.userInfo?[AVAudioSessionInterruptionTypeKey] as? UInt == AVAudioSession.InterruptionType.ended.rawValue,
                  let options = note.userInfo?[AVAudioSessionInterruptionOptionKey] as? UInt,
                  AVAudioSession.InterruptionOptions(rawValue: options).contains(.shouldResume) else { return }
            self?.queue.async { [weak self] in self?.resumeIfNeeded() }
        }
    }

    private func resumeIfNeeded() {
        guard player != nil || mic != nil, engine?.isRunning != true else { return }
        restart()
    }

    func start(_ player: AudioPlayer) {
        queue.async {
            self.player = player
            self.restart()
        }
    }

    func stop(_ player: AudioPlayer) {
        queue.async {
            guard self.player === player else { return }
            self.player = nil
            self.restart()
        }
    }

    func start(_ mic: MicCapture) throws {
        try queue.sync {
            self.mic = mic
            do {
                try configure()
            } catch {
                self.mic = nil
                restart() // 录音启动失败也要恢复原来的播放
                throw error
            }
        }
    }

    func stop(_ mic: MicCapture) {
        queue.sync {
            guard self.mic === mic else { return }
            self.mic = nil
            restart()
        }
    }

    private func restart() {
        do {
            try configure()
        } catch {
            Log.warn("Can't restart the audio engine: \(error)")
            if let mic {
                self.mic = nil
                DispatchQueue.main.async { mic.onFailure(mic) }
                restart()
            } else {
                player?.report(String(describing: error))
                try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
            }
        }
    }

    private func updateLatency() {
        let s = AVAudioSession.sharedInstance()
        let ns = Int64((s.outputLatency + s.ioBufferDuration) * 1e9)
        os_unfair_lock_lock(&renderLock)
        latencyNs = ns
        os_unfair_lock_unlock(&renderLock)
    }

    private func configure() throws {
        if let changes { NotificationCenter.default.removeObserver(changes) }
        changes = nil
        engine?.stop()
        engine = nil
        let s = AVAudioSession.sharedInstance()
        guard player != nil || mic != nil else {
            try? s.setActive(false, options: .notifyOthersOnDeactivation)
            return
        }
        if mic != nil {
            try s.setCategory(.playAndRecord, mode: .voiceChat, options: [.defaultToSpeaker, .allowBluetoothHFP, .allowBluetoothA2DP])
        } else {
            try s.setCategory(.playback, mode: .default, options: [])
        }
        try? s.setPreferredSampleRate(48000)
        try? s.setPreferredIOBufferDuration(0.005)
        try s.setActive(true)
        let next = try makeEngine(player: player, mic: mic)
        next.prepare()
        try next.start()
        engine = next
        changes = NotificationCenter.default.addObserver(forName: .AVAudioEngineConfigurationChange, object: next, queue: nil) { [weak self, weak next] _ in
            self?.queue.async { [weak self, weak next] in
                guard let self, let next, self.engine === next else { return }
                self.restart()
            }
        }
        updateLatency()
        player?.report(nil)
    }

    // 访问一次 inputNode 就可能让引擎一直要求录音。只播放时必须用没碰过输入节点的新图，
    // 即使系统已授予麦克风权限，也不能在 .playback 下查询输入格式、移除 tap 或检查回声消除。
    func makeEngine(player: AudioPlayer?, mic: MicCapture?) throws -> AVAudioEngine {
        let engine = AVAudioEngine()
        let format = AVAudioFormat(standardFormatWithSampleRate: 48000, channels: 2)!
        let source = AVAudioSourceNode(format: format) { [unowned self, weak player] _, ts, frames, list in
            let abl = UnsafeMutableAudioBufferListPointer(list)
            guard abl.count >= 2, let l = abl[0].mData?.assumingMemoryBound(to: Float.self),
                  let r = abl[1].mData?.assumingMemoryBound(to: Float.self) else { return noErr }
            let n = Int(frames)
            let host = ts.pointee.mFlags.contains(.hostTimeValid) ? Clock.hostTimeToNs(ts.pointee.mHostTime) : Clock.nowNs
            os_unfair_lock_lock(&self.renderLock)
            let lat = self.latencyNs
            os_unfair_lock_unlock(&self.renderLock)
            if let player {
                player.render(n, l, r, host + lat)
            } else {
                for i in 0..<n { l[i] = 0; r[i] = 0 }
            }
            return noErr
        }
        engine.attach(source)
        engine.connect(source, to: engine.mainMixerNode, format: format)
        if let mic {
            let input = engine.inputNode
            let hardware = input.inputFormat(forBus: 0)
            guard hardware.sampleRate > 0, hardware.channelCount > 0 else { throw InputError.invalidFormat }
            try? input.setVoiceProcessingEnabled(true)
            let fmt = input.outputFormat(forBus: 0)
            guard fmt.sampleRate > 0, fmt.channelCount > 0 else { throw InputError.invalidFormat }
            input.installTap(onBus: 0, bufferSize: 480, format: fmt) { [weak mic] buf, _ in mic?.onBuffer(buf) }
        }
        return engine
    }
}

/// Opus 解码 → 自适应 PCM 抖动缓冲 → 声卡（和 Android 的 AudioPlayer.kt 一样）
final class AudioPlayer {
    private let sync: AvSync
    private let token: Int64
    private let queue = DispatchQueue(label: "airhand.audio.decode", qos: .userInteractive)
    private let decoder: OpusDecoder
    private let onStatus: (AudioPlayer, String?) -> Void
    private var lock = os_unfair_lock()
    private let jitter = JitterBuffer()
    private var lastPcmNs = Clock.nowNs
    private var lastClockNs = Int64.min
    private var running = true
    #if DEBUG
    private var decodedFrames = 0, loggedFrames = 0, peak = 0, playedFrames = 0
    #endif

    init(sync: AvSync, token: Int64, onStatus: @escaping (AudioPlayer, String?) -> Void) throws {
        self.sync = sync
        self.token = token
        self.onStatus = onStatus
        decoder = try OpusDecoder(channels: 2)
    }

    fileprivate func report(_ error: String?) {
        DispatchQueue.main.async { self.onStatus(self, error) }
    }

    func submit(_ p: AudioPacket) {
        guard running else { return }
        queue.async { self.decode(p) }
    }

    func release() {
        running = false
        AudioIO.shared.stop(self)
    }

    private func decode(_ p: AudioPacket) {
        guard running else { return }
        let frames = p.data.withUnsafeBytes { decoder.decode($0) }
        guard frames > 0 else { return }
        #if DEBUG
        decodedFrames += frames
        peak = max(peak, decoder.pcm[0..<frames * 2].map { abs(Int($0)) }.max() ?? 0)
        if decodedFrames - loggedFrames >= 48000 * 2 {
            loggedFrames = decodedFrames
            Log.info("audio: decoded \(decodedFrames) frames, peak \(peak), played \(playedFrames)")
            peak = 0
        }
        #endif
        // 第一包会裁掉编码器前瞻：裁掉的是开头的采样
        let skipped = max(960 - frames, 0)
        // 在解码队列取同步目标，声卡的实时回调不必每次都等视频统计的锁。
        let extra = sync.extraMs
        decoder.pcm.withUnsafeBufferPointer { pcm in
            os_unfair_lock_lock(&lock)
            jitter.setExtraDelay(extra)
            jitter.push(pcm, frames: frames, start: p.start, hostUs: p.ptsUs + Int64(skipped) * 1_000_000 / 48000,
                        arrivedMs: Double(p.arrivedNs) / 1e6)
            lastPcmNs = Clock.nowNs
            os_unfair_lock_unlock(&lock)
        }
    }

    fileprivate func render(_ n: Int, _ l: UnsafeMutablePointer<Float>, _ r: UnsafeMutablePointer<Float>, _ outNs: Int64) {
        let now = Clock.nowNs
        os_unfair_lock_lock(&lock)
        let clock = jitter.pull(left: l, right: r, frames: n, finishBurst: now - lastPcmNs > 100_000_000)
        #if DEBUG
        if clock != nil { playedFrames += n }
        #endif
        os_unfair_lock_unlock(&lock)
        if let clock, lastClockNs == .min || now - lastClockNs >= 100_000_000 {
            sync.onAudioClock(token: token, hostUs: clock.hostUs, localNs: outNs, appliedMs: clock.appliedMs, nowNs: now)
            lastClockNs = now
        }
    }
}

/// 本机麦克风 → 48 kHz 单声道 → Opus（32 kbps，每包 20 ms）→ 声音包，交给被控端的虚拟麦克风
final class MicCapture {
    private let deliver: (Data) -> Void
    fileprivate let onFailure: (MicCapture) -> Void
    private var encoder: OpusEncoder?
    private var converter: AVAudioConverter?
    private let target = AVAudioFormat(commonFormat: .pcmFormatInt16, sampleRate: 48000, channels: 1, interleaved: true)!
    private var pending: [Int16] = []
    private var seq: UInt32 = 0
    private var first = true
    private let queue = DispatchQueue(label: "airhand.mic", qos: .userInteractive)

    init(onFailure: @escaping (MicCapture) -> Void, deliver: @escaping (Data) -> Void) {
        self.onFailure = onFailure
        self.deliver = deliver
    }

    static func requestPermission(_ done: @escaping (Bool) -> Void) {
        AVAudioApplication.requestRecordPermission { ok in DispatchQueue.main.async { done(ok) } }
    }

    func start() throws {
        encoder = try OpusEncoder(channels: 1, bitrate: 32000)
        try AudioIO.shared.start(self)
    }

    func stop() {
        AudioIO.shared.stop(self)
        queue.async { self.encoder = nil }
    }

    fileprivate func onBuffer(_ buf: AVAudioPCMBuffer) {
        if converter == nil || converter?.inputFormat != buf.format {
            converter = AVAudioConverter(from: buf.format, to: target)
        }
        guard let converter else { return }
        let cap = AVAudioFrameCount(Double(buf.frameLength) * 48000 / buf.format.sampleRate) + 32
        guard let out = AVAudioPCMBuffer(pcmFormat: target, frameCapacity: cap) else { return }
        var given = false
        var err: NSError?
        converter.convert(to: out, error: &err) { _, status in
            if given {
                status.pointee = .noDataNow
                return nil
            }
            given = true
            status.pointee = .haveData
            return buf
        }
        guard err == nil, let ch = out.int16ChannelData else { return }
        let samples = Array(UnsafeBufferPointer(start: ch[0], count: Int(out.frameLength)))
        let captureUs = UInt64(Clock.nowNs / 1000)
        queue.async { self.append(samples, captureUs) }
    }

    private func append(_ s: [Int16], _ captureUs: UInt64) {
        guard let encoder else { return }
        pending.append(contentsOf: s)
        while pending.count >= 960 {
            let frame = Array(pending.prefix(960))
            pending.removeFirst(960)
            guard let opus = frame.withUnsafeBufferPointer({ encoder.encode($0) }) else { continue }
            seq &+= 1
            let packet = Media.audioPacket(seq: seq, start: first, captureUs: captureUs, opus: opus)
            first = false
            deliver(packet)
        }
    }
}
