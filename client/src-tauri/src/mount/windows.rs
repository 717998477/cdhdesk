//! 把被控端共享的盘挂成盘符（WinFsp）：一个远程文件系统，每次回调都问被控端（[`DiskClient`]）。
//!
//! 回调都在 WinFsp 自己的线程上同步地跑：`DiskClient::call_blocking` 在那里等一个往返（`None`：会话断了
//! 或者等太久，换成 `STATUS_IO_TIMEOUT`，Explorer 显示"设备未就绪"而不是一直转圈）。
//!
//! 文件句柄就是 [`DiskMsg::Open`] 返回的编号（[`DiskMsg::Close`] 关掉）；目录也照样开一个（WinFsp 要先 open
//! 再列）。目录的条目列表平时不用缓存，`read_directory` 第一次被调用时整份填进 `DirBuffer` 交给 WinFsp。

use std::collections::HashSet;
use std::ffi::OsStr;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use airhand_link::controller::disk::{CALL_TIMEOUT, CallFail, DiskClient};
use airhand_proto::disk::{DiskEntry, DiskError, DiskMsg, DiskRoot, READ_MAX, WRITE_MAX};
use winfsp::filesystem::{
    DirBuffer, DirInfo, DirMarker, FileInfo, FileSecurity, FileSystemContext, OpenFileInfo,
    VolumeInfo, WideNameInfo,
};
use winfsp::host::{CoarseGuard, FileSystemHost, VolumeParams};
use winfsp::{FspError, U16CStr};

// NTSTATUS：只用到这几个，直接写值，免得再引一份 windows 绑定
const STATUS_OBJECT_NAME_NOT_FOUND: i32 = 0xC000_0034u32 as i32;
const STATUS_OBJECT_NAME_COLLISION: i32 = 0xC000_0035u32 as i32;
const STATUS_ACCESS_DENIED: i32 = 0xC000_0022u32 as i32;
const STATUS_NOT_EMPTY: i32 = 0x8000_000Du32 as i32;
const STATUS_INVALID_PARAMETER: i32 = 0xC000_000Du32 as i32;
const STATUS_DISK_FULL: i32 = 0xC000_007Fu32 as i32;
const STATUS_DEVICE_BUSY: i32 = 0x8000_0011u32 as i32;
const STATUS_UNEXPECTED_IO_ERROR: i32 = 0xC000_00E9u32 as i32;
const STATUS_IO_TIMEOUT: i32 = 0xC000_00B5u32 as i32;
const STATUS_MEDIA_WRITE_PROTECTED: i32 = 0xC000_00A2u32 as i32;

// 文件属性
const FILE_ATTRIBUTE_READONLY: u32 = 0x1;

/// 读写大文件时同时发几块（一条来回要等十几到几十毫秒：一条一条地发 256KB，只有十几 MB/s）。
/// 16 块 = 4 MB 在路上；被控端那边最多同时处理 16 条（`airhand_link::disk` 的 MAX_OPS）
const DEPTH: usize = 32;

/// 写背写的窗口：已经交给网络、还没等到回答的字节数。Windows 一次只给几万字节，一块等一个来回的话
/// 速度就被钉死在「块大小 ÷ 来回时间」（64KB ÷ 2ms ≈ 32MB/s，正好是之前看到的两百多兆位）；
/// 攒到这个窗口再让 `write` 等，前后连续的块就能一起在路上跑。
// 一次攒这么多块（8 块 1MiB = 8MiB 一个来回）：64MiB 那种大批在一条大块通道上排队，
// 只要有一帧晚到就是十几秒没回答、整批超时、文件静默缺块
// 0.6.28：32 → 48MiB——同一批还在路上时下一批就能凑够、先发出去（见 WRITE_PIPE）
const WRITE_WINDOW: usize = 48 * 1024 * 1024;

/// 同一条背写线程同时允许几批在路上（0.6.28）。以前一条线程发完一批要等整批回答才凑下一批：
/// 一个文件只落一条线程，批与批之间链路是空的（实测 ~83–90 MB/s，比双栏互传的 900+ Mbps 慢一截）
const WRITE_PIPE: usize = 2;

/// 背写线程收到第一块之后先等这么久，把这一瞬间攒下来的块凑成一批一起发（一批就是一个来回）。
/// Windows 一块只有 1 MiB，一个来回 27 ms 就只有 300 Mbps；凑满 32 块就是一个来回 32 MiB
const WRITE_LINGER: Duration = Duration::from_micros(800);

/// 一个背写线程一次最多发多少条（被控端 `airhand_link::disk` 那边最多同时处理 32 条，
/// 一条 1MiB，24 条就是一个来回 24MiB）
const WRITE_BATCH: usize = 24;

/// 背写线程数：按句柄 id 分片（同一个文件的块永远落在同一条线程上，保证同一偏移的先后顺序）。
/// 一条线程一个来回只能发一批，等回答的时候是空转的；4 条就能同时有 4 批在路上，
/// 把「一批 24MiB ÷ 来回 40ms」那条上限抬高 4 倍
const WRITE_THREADS: usize = 4;

/// 一次读拆成多大的小块并发去要。一块 1MiB 单独发回来要 178ms（实测，折下来才 5.5MB/s），
/// 拆成 4 块 256KiB 一起要，回来的是同样多字节但几个请求同时在跑
// 0.6.28：256 → 512KiB（协议上限 READ_MAX = 1MiB）：同样一段 4MiB 只要 8 条请求，
// 大块通道上的帧数少一半、一批能多搬一倍
const READ_CHUNK: usize = 512 * 1024;
/// 一次多取最多几块（8MiB）：来回一次能搬多少由它和 RTT 决定。大文件顺序读时 span 会一路涨到这里，
/// 路上同时在跑的请求就多了（被控端 `MAX_OPS` 是 32，DEPTH 也是 32，对得上）
// 一次最多抓 8 块（2MiB）：32 块 8MiB 那种突发会把大块通道排满，画面的帧就排在后面了
const MAX_SPAN_CHUNKS: usize = 8;

/// 前多少次读写还记进 disk.log（之后只记慢的和错的：每块记一行，日志本身就要写盘，大文件越拷越慢）
const LOGGED_OPS: usize = 200;

/// 一次读写等了多久还没回来就记一行（正常的局域网来回是几毫秒）
const SLOW_OP: Duration = Duration::from_millis(500);

/// 删东西时第一次最多等对面多久（0.6.28）：正常几十毫秒就删好了；被控端杀毒/索引扣着刚写的大文件时
/// 与其干等 10 秒超时两次，不如 1.5 秒没回就先跟资源管理器说删好了、交给后台接着删
const REMOVE_WAIT: Duration = Duration::from_millis(1500);

/// 已经记了多少次读写
static DATA_OPS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// 读写速率的体检：每 2 秒往 disk.log 记一行"读/写了多少、每个来回平均多久"。
/// 挂载盘慢的时候，这一行就能分清是"来回太慢"（次数上不去）还是"同一份数据在反复发"（字节数远超文件大小）
mod meter {
    use std::sync::Once;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::Duration;

    static START: Once = Once::new();
    static READ_BYTES: AtomicU64 = AtomicU64::new(0);
    static READ_OPS: AtomicU64 = AtomicU64::new(0);
    static READ_MS: AtomicU64 = AtomicU64::new(0);
    static WRITE_BYTES: AtomicU64 = AtomicU64::new(0);
    static WRITE_OPS: AtomicU64 = AtomicU64::new(0);
    static WRITE_MS: AtomicU64 = AtomicU64::new(0);

    /// 第一次读写时把后台线程叫起来
    fn start() {
        START.call_once(|| {
            std::thread::spawn(|| loop {
                std::thread::sleep(Duration::from_secs(2));
                let rb = READ_BYTES.swap(0, Ordering::Relaxed);
                let ro = READ_OPS.swap(0, Ordering::Relaxed);
                let rms = READ_MS.swap(0, Ordering::Relaxed);
                let wb = WRITE_BYTES.swap(0, Ordering::Relaxed);
                let wo = WRITE_OPS.swap(0, Ordering::Relaxed);
                let wms = WRITE_MS.swap(0, Ordering::Relaxed);
                if rb == 0 && wb == 0 {
                    continue;
                }
                let (direct_frames, relay_frames) = airhand_link::paths::bulk_frames();
                let pipe = airhand_link::paths::pipe_stats();
                super::log_disk(&format!(
                    "速率：读 {:.1} MB/s（{} 批，每个来回平均 {:.0} ms） 写 {:.1} MB/s（{} 批，每个来回平均 {:.0} ms） 大块：直连 {} 帧 / 中转 {} 帧{}",
                    rb as f64 / 2.0 / 1048576.0,
                    ro,
                    if ro == 0 { 0.0 } else { rms as f64 / ro as f64 },
                    wb as f64 / 2.0 / 1048576.0,
                    wo,
                    if wo == 0 { 0.0 } else { wms as f64 / wo as f64 },
                    direct_frames,
                    relay_frames,
                    {
                        let note = airhand_link::paths::bulk_note();
                        if note.is_empty() {
                            String::new()
                        } else {
                            format!("（{note}）")
                        }
                    },
                ));
                // 管道：入队/丢/写出耗时，跟上面那行一起看
                static LAST: std::sync::Mutex<(u64, u64, u64, u64, u64, u64)> =
                    std::sync::Mutex::new((0, 0, 0, 0, 0, 0));
                let (pb, pc, pd, pr) = (pipe.0, pipe.1, pipe.2, pipe.3);
                let (bw, bms, bmax) = (pipe.4, pipe.5, pipe.6);
                let (lb, lc, ld, lr, lw, lms) = *LAST.lock().unwrap();
                *LAST.lock().unwrap() = (pb, pc, pd, pr, bw, bms);
                let (db, dc, dd, dr, dw, dms) =
                    (pb - lb, pc - lc, pd - ld, pr - lr, bw - lw, bms - lms);
                if dw > 0 || dd > 0 || dr > 0 {
                    super::log_disk(&format!(
                        "管道：入队 大块 {} / 控制 {}，排满等待 {}，丢掉 {}；大块写出 {} 帧，平均 {:.0} ms，单帧最长 {} ms",
                        db,
                        dc,
                        dr,
                        dd,
                        dw,
                        if dw == 0 { 0.0 } else { dms as f64 / dw as f64 },
                        bmax,
                    ));
                }
            });
        });
    }

    pub fn read(batches: usize, bytes: usize, ms: u128) {
        start();
        READ_OPS.fetch_add(batches as u64, Ordering::Relaxed);
        READ_BYTES.fetch_add(bytes as u64, Ordering::Relaxed);
        READ_MS.fetch_add(ms as u64, Ordering::Relaxed);
    }

    pub fn write(batches: usize, bytes: usize, ms: u128) {
        start();
        WRITE_OPS.fetch_add(batches as u64, Ordering::Relaxed);
        WRITE_BYTES.fetch_add(bytes as u64, Ordering::Relaxed);
        WRITE_MS.fetch_add(ms as u64, Ordering::Relaxed);
    }
}
/// 上一次多取的那一段里有没有这次要的；有就拷进去，返回拷了多少
fn serve_readahead(context: &Handle, out: &mut [u8], offset: u64) -> Option<usize> {
    let slot = context.readahead.lock().ok()?;
    let cache = slot.as_ref()?;
    if offset < cache.start {
        return None;
    }
    let at = (offset - cache.start) as usize;
    if at + out.len() > cache.data.len() {
        return None;
    }
    let n = out.len();
    out.copy_from_slice(&cache.data[at..at + n]);
    Some(n)
}

/// 一次多取的那一段（见 [`Handle::readahead`]）
struct Readahead {
    start: u64,
    data: Vec<u8>,
}

const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
const FILE_ATTRIBUTE_ARCHIVE: u32 = 0x20;

// open 的 create_options / granted_access 里用得着的位
const FILE_DIRECTORY_FILE: u32 = 0x0000_0001;
const FILE_WRITE_DATA: u32 = 0x0000_0002;
const FILE_APPEND_DATA: u32 = 0x0000_0004;
const FILE_WRITE_EA: u32 = 0x0000_0010;
const FILE_WRITE_ATTRIBUTES: u32 = 0x0000_0100;
const DELETE: u32 = 0x0001_0000;

/// 一个打开着的文件 / 目录（WinFsp 的 FileContext）
pub struct Handle {
    id: u32,
    path: String,
    dir: bool,
    /// 目录的条目表（列目录时填一次，之后 WinFsp 自己从里面翻页）
    listing: Option<DirBuffer>,
    /// 关掉时要顺便删掉（`set_delete` 打上的标记，`cleanup` 时删）
    delete: AtomicBool,
    /// 对面的句柄已经关了（删文件得先关：Windows 上还开着的文件删不掉，共享冲突）
    closed: AtomicBool,
    /// 写背写（只有可写的文件才有）：顺序写进来的块先攒着，不一条一条等来回
    write: Option<Arc<HandleWrite>>,
    /// 上一次多取的那一段（最多 4MiB）：调用方一次只要 256KiB，只发一条就永远是一个来回一条，
    /// 实测 45ms 一条、5.5MB/s；多取 4 块一起发，后面的读直接用这里的
    readahead: Mutex<Option<Readahead>>,
    /// 下一段取几块：顺序读时一段一段翻倍（2 → 4 → 8），随机读（图标、小文件）就停在 2 块
    span_hint: AtomicUsize,
    /// 这个句柄一共读出多少字节（关句柄时和文件大小对一下，写进日志：拷出来的文件对不对一目了然）
    read_bytes: AtomicU64,
}

/// 一个写句柄的背写状态
struct HandleWrite {
    disk: DiskClient,
    id: u32,
    /// 已经交给网络、还没等到回答的字节
    inflight: AtomicUsize,
    /// 下一块该写在哪个偏移（`u64::MAX`：还没写过）
    next: AtomicU64,
    /// 出过的错（之后每次 `write` / `flush` 都报它）
    err: Mutex<Option<DiskError>>,
}

impl HandleWrite {
    fn new(disk: DiskClient, id: u32) -> Self {
        Self {
            disk,
            id,
            inflight: AtomicUsize::new(0),
            next: AtomicU64::new(u64::MAX),
            err: Mutex::new(None),
        }
    }

    fn error(&self) -> Option<DiskError> {
        *self.err.lock().unwrap()
    }

    fn fail(&self, e: DiskError) {
        let mut slot = self.err.lock().unwrap();
        if slot.is_none() {
            *slot = Some(e);
        }
    }

    /// 等积压的写全部落地：读同一块、截断、flush、关句柄之前都要（看到自己刚写的东西）
    fn drain(&self) -> winfsp::Result<()> {
        let t0 = std::time::Instant::now();
        while self.inflight.load(Ordering::SeqCst) > 0 {
            if let Some(e) = self.error() {
                return Err(map_err(e));
            }
            if t0.elapsed() > CALL_TIMEOUT * 3 {
                log_disk("Write(背写) → 等回答超时，这块写算失败");
                return Err(nt(STATUS_IO_TIMEOUT));
            }
            std::thread::sleep(Duration::from_micros(200));
        }
        match self.error() {
            Some(e) => Err(map_err(e)),
            None => Ok(()),
        }
    }
}

/// 一条等着发的写
struct Job {
    state: Arc<HandleWrite>,
    offset: u64,
    data: Vec<u8>,
}

/// 几条背写线程：把这段时间攒下来的块凑一批发出去（一批就是一个来回）。
/// 同一个文件的写永远进同一条线程（按句柄 id 分片），不同文件之间互不排队
struct WriteBack {
    txs: Vec<Mutex<mpsc::Sender<Job>>>,
}

impl WriteBack {
    fn new() -> Self {
        let mut txs = Vec::with_capacity(WRITE_THREADS);
        for lane in 0..WRITE_THREADS {
            let (tx, rx) = mpsc::channel::<Job>();
            txs.push(Mutex::new(tx));
            // 这条线程上同时有几批在路上（最多 WRITE_PIPE）：一批发出去之后不等它回答，接着攒下一批
            let gate: Arc<(Mutex<usize>, std::sync::Condvar)> = Arc::new((
                Mutex::new(0usize),
                std::sync::Condvar::new(),
            ));
            let _ = std::thread::Builder::new()
                .name(format!("disk-writeback-{lane}"))
                .spawn(move || {
                loop {
                    // 先等到有空位再攒批（等的时候后面的块先攒在通道里，一次凑满 24 块）
                    {
                        let (lock, cv) = &*gate;
                        let mut slots = lock.lock().unwrap();
                        while *slots >= WRITE_PIPE {
                            slots = cv.wait(slots).unwrap();
                        }
                        *slots += 1;
                    }
                    let first = match rx.recv() {
                        Ok(j) => j,
                        Err(_) => {
                            let (lock, cv) = &*gate;
                            *lock.lock().unwrap() -= 1;
                            cv.notify_all();
                            break;
                        }
                    };
                    let mut jobs = vec![first];
                    // 攒一小会儿：调用方一块一块地给，等不到就直接发（别把小块写拖成慢的）
                    let until = std::time::Instant::now() + WRITE_LINGER;
                    while jobs.len() < WRITE_BATCH {
                        match rx.try_recv() {
                            Ok(j) => jobs.push(j),
                            Err(_) => {
                                if std::time::Instant::now() >= until {
                                    break;
                                }
                                std::thread::sleep(Duration::from_micros(100));
                            }
                        }
                    }
                    let n = jobs.len();
                    // 发这一批（等回答、重试、记账、收尾）放出去做：这边马上回去攒下一批
                    let gate_done = gate.clone();
                    let _ = std::thread::Builder::new()
                        .name("disk-writebatch".into())
                        .spawn(move || {
                    let bytes: usize = jobs.iter().map(|j| j.data.len()).sum();
                    let msgs = |jobs: &[Job]| -> Vec<DiskMsg> {
                        jobs.iter()
                            .map(|j| DiskMsg::Write {
                                req: 0,
                                id: j.state.id,
                                offset: j.offset,
                                data: j.data.clone(),
                            })
                            .collect()
                    };
                    let t0 = std::time::Instant::now();
                    let mut answers = jobs[0].state.disk.call_batch_blocking(msgs(&jobs));
                    // 定位写是幂等的（同一个偏移、同一份数据，再写一遍结果一样）：没回答的整批再发一次，
                    // 一批里只要有一条超时就整批重来，免得大文件拷到一半因为一阵卡顿就把后半个文件丢了
                    if answers.iter().any(|a| a.is_err()) {
                        let again = jobs[0].state.disk.call_batch_blocking(msgs(&jobs));
                        for (a, b) in answers.iter_mut().zip(again) {
                            if a.is_err() {
                                *a = b;
                            }
                        }
                    }
                    meter::write(n, bytes, t0.elapsed().as_millis());
                    // 前几十批记一下攒了多少块：写慢的时候先看这里是一块一个来回还是凑满了
                    static LOGGED: std::sync::atomic::AtomicUsize =
                        std::sync::atomic::AtomicUsize::new(0);
                    if LOGGED.fetch_add(1, Ordering::Relaxed) < 60 {
                        log_disk(&format!("Write 批：{n} 块 {} KB", bytes / 1024));
                    }
                    let mut bad = 0usize;
                    let mut why = String::new();
                    for (job, answer) in jobs.iter().zip(answers) {
                        let want = job.data.len();
                        match answer {
                            Ok(DiskMsg::WriteReply { written, error, .. }) => match error {
                                Some(e) => {
                                    bad += 1;
                                    why = format!("{e:?}");
                                    job.state.fail(e)
                                }
                                None if (written as usize) < want => {
                                    bad += 1;
                                    why = format!("只写了 {written}/{want}");
                                    job.state.fail(DiskError::Io)
                                }
                                None => {}
                            },
                            Ok(_) => {
                                bad += 1;
                                why = "回答不对".into();
                                job.state.fail(DiskError::Io)
                            }
                            Err(_) => {
                                bad += 1;
                                why = "没有回答（超时 / 会话断了）".into();
                                job.state.fail(DiskError::Closed);
                            }
                        }
                        job.state.inflight.fetch_sub(want, Ordering::SeqCst);
                    }
                    if bad > 0 {
                        log_disk(&format!(
                            "Write 批失败：{bad}/{n} 块没写上（偏移 {}，{why}）——这批的数据作废，后面会报错",
                            jobs[0].offset
                        ));
                    }
                    let (lock, cv) = &*gate_done;
                    *lock.lock().unwrap() -= 1;
                    cv.notify_all();
                        });
                }
                });
        }
        Self { txs }
    }

    fn submit(&self, job: Job) -> bool {
        let lane = job.state.id as usize % self.txs.len().max(1);
        self.txs[lane].lock().unwrap().send(job).is_ok()
    }
}

/// 远程文件系统
pub struct RemoteFs {
    disk: DiskClient,
    /// 挂的是对方的哪个共享根（`"C:"`）：发过去的路径都以它开头，一个会话挂好几个盘时被控端靠它找根
    root_name: String,
    /// 本机这边只挂成只读（共享的盘本身也可能是只读，那边还会再拒一次写）
    read_only: bool,
    /// 这个共享根有多大 / 还剩多少（挂载时从被控端问到的）
    size: u64,
    free: u64,
    /// 写背写：一个线程管所有句柄的积压写
    wb: Arc<WriteBack>,
    /// 已经跟资源管理器说"删好了"、其实被控端还没删完的路径（wire 写法）。
    /// 被控端刚写完的大文件常被杀毒/索引扣住，`remove_file` 会卡十几到几十秒（0.6.27 日志：
    /// Remove 20 秒超时、文件 40–90 秒后才消失）。这期间列目录/看属性/打开都当它不存在，
    /// 后台线程每 1.5 秒再叫对面删一次；用户重新写这个路径时撤销登记
    deleting: Arc<Mutex<HashSet<String>>>,
}

fn nt(status: i32) -> FspError {
    FspError::NTSTATUS(status)
}

fn map_err(e: DiskError) -> FspError {
    match e {
        DiskError::NotFound => nt(STATUS_OBJECT_NAME_NOT_FOUND),
        DiskError::Denied => nt(STATUS_ACCESS_DENIED),
        DiskError::Exists => nt(STATUS_OBJECT_NAME_COLLISION),
        DiskError::NotEmpty => nt(STATUS_NOT_EMPTY),
        DiskError::Invalid => nt(STATUS_INVALID_PARAMETER),
        DiskError::Io => nt(STATUS_UNEXPECTED_IO_ERROR),
        DiskError::ReadOnly => nt(STATUS_MEDIA_WRITE_PROTECTED),
        DiskError::TooLarge => nt(STATUS_DISK_FULL),
        DiskError::Busy => nt(STATUS_DEVICE_BUSY),
        DiskError::Closed => nt(STATUS_OBJECT_NAME_NOT_FOUND),
        DiskError::Unknown(_) => nt(STATUS_UNEXPECTED_IO_ERROR),
    }
}

/// WinFsp 给的路径（`\Windows\System32`）换成协议里的（`Windows/System32`）；根是空字符串
fn to_path(name: &U16CStr) -> String {
    let raw = String::from_utf16_lossy(name.as_slice());
    let mut out = raw.trim_start_matches('\\').replace('\\', "/");
    while out.ends_with('/') {
        out.pop();
    }
    // 开头的盘符（`C:`）是共享根的一部分，不要
    let bytes = out.as_bytes();
    if bytes.len() > 2 && bytes[1] == b':' && bytes[2] == b'/' {
        out = out[3..].to_string();
    }
    out
}

/// Unix 毫秒 → Windows 的 FILETIME（1601 年以来的 100ns）
fn filetime(ms: u64) -> u64 {
    116_444_736_000_000_000u64.saturating_add(ms.saturating_mul(10_000))
}

/// 一个条目在 Explorer 里应该有的属性
fn attrs(e: &DiskEntry) -> u32 {
    let mut a = if e.dir {
        FILE_ATTRIBUTE_DIRECTORY
    } else {
        FILE_ATTRIBUTE_ARCHIVE
    };
    if e.readonly {
        a |= FILE_ATTRIBUTE_READONLY;
    }
    if e.hidden {
        a |= FILE_ATTRIBUTE_HIDDEN;
    }
    a
}

/// 把条目填进 WinFsp 的 FileInfo
fn fill(e: &DiskEntry, info: &mut FileInfo) {
    info.file_attributes = attrs(e);
    info.reparse_tag = 0;
    info.allocation_size = e.size_bytes().div_ceil(4096) * 4096;
    info.file_size = e.size_bytes();
    info.creation_time = filetime(if e.ctime == 0 { e.mtime } else { e.ctime });
    info.last_access_time = filetime(e.mtime);
    info.last_write_time = filetime(e.mtime);
    info.change_time = filetime(e.mtime);
    info.index_number = 0;
    info.hard_links = 0;
    info.ea_size = 0;
}

/// 通配符匹配（`*`、`?`，不分大小写）：Explorer 列目录时带着 `dir *.*` 这样的模式
fn matches(pattern: &str, name: &str) -> bool {
    fn go(p: &[u8], n: &[u8]) -> bool {
        match p.split_first() {
            None => n.is_empty(),
            Some((b'*', rest)) => go(rest, n) || (!n.is_empty() && go(p, &n[1..])),
            Some((b'?', rest)) => !n.is_empty() && go(rest, &n[1..]),
            Some((c, rest)) => !n.is_empty() && n[0].eq_ignore_ascii_case(c) && go(rest, &n[1..]),
        }
    }
    go(pattern.as_bytes(), name.as_bytes())
}

impl RemoteFs {
    /// 相对的路径 → 发过去的（`"C:/Users/x"`）
    fn wire(&self, rel: &str) -> String {
        if self.root_name.is_empty() || !self.root_name.ends_with(':') {
            return rel.to_string();
        }
        if rel.is_empty() {
            self.root_name.clone()
        } else {
            format!("{}/{}", self.root_name, rel)
        }
    }

    /// 发一个请求、等回答；会话没了 / 等太久算 SIO_TIMEOUT
    fn call(&self, msg: DiskMsg) -> winfsp::Result<DiskMsg> {
        let tag = tag_of(&msg);
        let started = std::time::Instant::now();
        let r = self.disk.call_blocking(msg);
        let took = started.elapsed();
        // 读写每块都记一行的话，日志自己就在写盘（还有杀毒软件看着），大文件越拷越慢：只记前几次、慢的、错的
        let data = matches!(tag.as_str(), "Read" | "Write");
        if !data
            || r.is_none()
            || took >= SLOW_OP
            || DATA_OPS.fetch_add(1, Ordering::Relaxed) < LOGGED_OPS
        {
            match &r {
                Some(m) => log_disk(&format!(
                    "{tag} → {}（{}ms）",
                    reply_of(m),
                    took.as_millis()
                )),
                None => log_disk(&format!(
                    "{tag} → 没有回答（超时 / 会话断了，{}ms）",
                    took.as_millis()
                )),
            }
        }
        r.ok_or_else(|| nt(STATUS_IO_TIMEOUT))
    }

    /// 这条路径是不是正在后台等着对面删
    fn is_deleting(&self, path: &str) -> bool {
        self.deleting
            .lock()
            .map(|s| s.contains(path))
            .unwrap_or(false)
    }

    /// 用户又碰了这条路径（新建 / 打开写）：它不再是"等着删"的了，后台也不再删它
    fn undelete(&self, path: &str) {
        if let Ok(mut s) = self.deleting.lock() {
            s.remove(path);
        }
    }

    /// 登记一条"对面还没删完"的路径，起个后台线程每隔 1.5 秒再叫对面删一次，删掉（或发现没了）就撤销登记
    fn remove_in_background(&self, path: String) {
        if let Ok(mut s) = self.deleting.lock() {
            s.insert(path.clone());
        }
        let disk = self.disk.clone();
        let deleting = self.deleting.clone();
        let _ = std::thread::Builder::new()
            .name("disk-rm-retry".into())
            .spawn(move || {
                let started = std::time::Instant::now();
                loop {
                    std::thread::sleep(Duration::from_millis(1500));
                    let still = deleting.lock().map(|s| s.contains(&path)).unwrap_or(false);
                    if !still {
                        return; // 用户又写回这个路径了
                    }
                    let r = disk.call_blocking_within(
                        DiskMsg::Remove { req: 0, path: path.clone(), dir: false },
                        CALL_TIMEOUT,
                    );
                    match r {
                        Ok(DiskMsg::Reply { error: None, .. }) => {
                            if let Ok(mut s) = deleting.lock() {
                                s.remove(&path);
                            }
                            log_disk(&format!(
                                "Remove → 后台删好了 {path}（等了 {} ms）",
                                started.elapsed().as_millis()
                            ));
                            return;
                        }
                        Ok(DiskMsg::Reply { error: Some(DiskError::NotFound), .. }) => {
                            if let Ok(mut s) = deleting.lock() {
                                s.remove(&path);
                            }
                            log_disk(&format!(
                                "Remove → 后台看已经没了 {path}（等了 {} ms）",
                                started.elapsed().as_millis()
                            ));
                            return;
                        }
                        Ok(DiskMsg::Reply { error: Some(e), .. }) => {
                            if let Ok(mut s) = deleting.lock() {
                                s.remove(&path);
                            }
                            log_disk(&format!(
                                "Remove → 后台删不掉 {path}：{e:?}（等了 {} ms）",
                                started.elapsed().as_millis()
                            ));
                            return;
                        }
                        _ => {
                            if started.elapsed() > Duration::from_secs(300) {
                                if let Ok(mut s) = deleting.lock() {
                                    s.remove(&path);
                                }
                                log_disk(&format!(
                                    "Remove → 后台等了 5 分钟对面还没删掉 {path}，不管了"
                                ));
                                return;
                            }
                        }
                    }
                }
            });
    }

    /// 看一项东西（`path` 是发过去的写法，`"C:/Users"`）
    fn stat_wire(&self, path: &str) -> winfsp::Result<DiskEntry> {
        // 已经在后台等着对面删掉的路径：当它不存在（不然资源管理器刷新一下又冒出来）
        if self.is_deleting(path) {
            return Err(nt(STATUS_OBJECT_NAME_NOT_FOUND));
        }
        match self.call(DiskMsg::Stat {
            req: 0,
            path: path.to_string(),
        })? {
            DiskMsg::StatReply { entry, error, .. } => match (entry, error) {
                (_, Some(e)) => Err(map_err(e)),
                (Some(e), None) => Ok(e),
                (None, None) => Err(nt(STATUS_OBJECT_NAME_NOT_FOUND)),
            },
            _ => Err(nt(STATUS_UNEXPECTED_IO_ERROR)),
        }
    }

    /// 一般请求：成了就返回条目，不成就返回错误
    fn simple(&self, msg: DiskMsg) -> winfsp::Result<Option<DiskEntry>> {
        match self.call(msg)? {
            DiskMsg::Reply { entry, error, .. } => match error {
                Some(e) => Err(map_err(e)),
                None => Ok(entry),
            },
            _ => Err(nt(STATUS_UNEXPECTED_IO_ERROR)),
        }
    }

    /// 往目录的条目表里写一项
    fn write_entry(
        lock: &winfsp::filesystem::DirBufferLock<'_>,
        name: &str,
        e: &DiskEntry,
    ) -> bool {
        let mut info = DirInfo::<255>::new();
        if info.set_name(name).is_err() {
            return true;
        }
        fill(e, info.file_info_mut());
        lock.write(&mut info).is_ok()
    }

    /// 取一段：从 `offset` 所在的 1MiB 对齐处开始，一次发 4 块 256KiB（一起等，来回只等一次），
    /// 整段留在 `context.readahead`，这次要的那部分先拷进 `out`。返回拷了多少（少于 `out.len()` 就是到底了）
    fn fetch_span(&self, context: &Handle, offset: u64, out: &mut [u8]) -> winfsp::Result<usize> {
        let mut span = READ_CHUNK
            * context
                .span_hint
                .load(Ordering::Relaxed)
                .clamp(1, MAX_SPAN_CHUNKS);
        // 这次要的比一段还多（Explorer 拷文件一次要 1MiB、几 MiB）：把它一次取回来，
        // 不然要分好几趟、每趟一个来回。上限还是 MAX_SPAN_CHUNKS 块
        while span < out.len() && span < READ_CHUNK * MAX_SPAN_CHUNKS {
            span *= 2;
        }
        let span = span.min(READ_CHUNK * MAX_SPAN_CHUNKS);
        let start = offset - offset % span as u64;
        let mut batch: Vec<(usize, usize)> = Vec::with_capacity(DEPTH);
        let mut next = 0usize;
        while batch.len() < DEPTH && next < span {
            batch.push((next, READ_CHUNK));
            next += READ_CHUNK;
        }
        let msgs: Vec<DiskMsg> = batch
            .iter()
            .map(|(at, len)| DiskMsg::Read {
                req: 0,
                id: context.id,
                offset: start + *at as u64,
                len: *len as u32,
            })
            .collect();
        let batch_bytes: usize = batch.iter().map(|(_, len)| *len).sum();
        let t0 = std::time::Instant::now();
        let answers = self.disk.call_batch_blocking(msgs);
        meter::read(batch.len(), batch_bytes, t0.elapsed().as_millis());
        let mut data = vec![0u8; next];
        let mut filled = 0usize;
        for ((at, len), answer) in batch.iter().zip(answers) {
            let mut got = match answer {
                Ok(DiskMsg::ReadReply { data, error, .. }) => match error {
                    Some(e) => return Err(map_err(e)),
                    None => data,
                },
                Ok(_) => return Err(nt(STATUS_UNEXPECTED_IO_ERROR)),
                Err(_) => {
                    log_disk("Read → 没有回答（超时 / 会话断了）");
                    return Err(nt(STATUS_IO_TIMEOUT));
                }
            };
            if got.is_empty() {
                break; // 真的是文件末尾
            }
            let n = got.len().min(*len);
            data[*at..*at + n].copy_from_slice(&got[..n]);
            filled = *at + n;
            if n < *len {
                // 短读：以前这里当"到底了"直接收工，大文件读到一半就当成结束了——拷出来的文件
                // 只有前一半、后面的全是旧数据/空洞。补着读完这一块，读不到再说
                let mut have = *at + n;
                let end = *at + *len;
                while have < end {
                    let want = end - have;
                    let again = self.disk.call_batch_blocking(vec![DiskMsg::Read {
                        req: 0,
                        id: context.id,
                        offset: start + have as u64,
                        len: want as u32,
                    }]);
                    let more = match again.into_iter().next() {
                        Some(Ok(DiskMsg::ReadReply {
                            data, error: None, ..
                        })) if !data.is_empty() => data,
                        Some(Ok(DiskMsg::ReadReply { error: Some(e), .. })) => {
                            return Err(map_err(e));
                        }
                        Some(_) | None => break,
                    };
                    let m = more.len().min(want);
                    data[have..have + m].copy_from_slice(&more[..m]);
                    have += m;
                    filled = have;
                    if m < want {
                        break;
                    }
                }
                if have < end {
                    break; // 补也补不到：就到这儿
                }
            }
        }
        data.truncate(filled);
        let mut slot = context.readahead.lock().unwrap();
        *slot = Some(Readahead {
            start,
            data: data.clone(),
        });
        let at = (offset - start) as usize;
        if at >= data.len() {
            return Ok(0);
        }
        let n = (data.len() - at).min(out.len());
        out[..n].copy_from_slice(&data[at..at + n]);
        Ok(n)
    }
}

impl FileSystemContext for RemoteFs {
    type FileContext = Handle;

    fn get_security_by_name(
        &self,
        file_name: &U16CStr,
        _security_descriptor: Option<&mut [std::ffi::c_void]>,
        _resolve_reparse_points: impl FnOnce(&U16CStr) -> Option<FileSecurity>,
    ) -> winfsp::Result<FileSecurity> {
        let entry = self.stat_wire(&self.wire(&to_path(file_name)))?;
        Ok(FileSecurity {
            reparse: false,
            sz_security_descriptor: 0,
            attributes: attrs(&entry),
        })
    }

    fn open(
        &self,
        file_name: &U16CStr,
        create_options: u32,
        granted_access: u32,
        file_info: &mut OpenFileInfo,
    ) -> winfsp::Result<Self::FileContext> {
        let path = to_path(file_name);
        let dir = create_options & FILE_DIRECTORY_FILE != 0;
        // 打开目录只当读：Explorer 会带着写/删的意图来开目录，对着只读的共享盘就被拒，
        // 结果整个盘显示"位置不可用"（要写的东西走 create / write 那些回调）
        let write = !self.read_only
            && !dir
            && granted_access
                & (FILE_WRITE_DATA
                    | FILE_APPEND_DATA
                    | FILE_WRITE_EA
                    | FILE_WRITE_ATTRIBUTES
                    | DELETE)
                != 0;
        let wire = self.wire(&path);
        if self.is_deleting(&wire) {
            if write {
                // 用户又要写它（重新复制一份）：撤销"等着删"
                self.undelete(&wire);
            } else {
                return Err(nt(STATUS_OBJECT_NAME_NOT_FOUND));
            }
        }
        let (id, entry) = match self.call(DiskMsg::Open {
            req: 0,
            path: wire.clone(),
            write,
            create: false,
            dir,
            truncate: false,
        })? {
            DiskMsg::OpenReply {
                id, entry, error, ..
            } => match (id, entry, error) {
                (_, _, Some(e)) => return Err(map_err(e)),
                (Some(id), Some(e), None) => (id, e),
                _ => return Err(nt(STATUS_UNEXPECTED_IO_ERROR)),
            },
            _ => return Err(nt(STATUS_UNEXPECTED_IO_ERROR)),
        };
        fill(&entry, file_info.as_mut());
        let dir = dir || entry.dir;
        Ok(Handle {
            id,
            dir,
            path: wire,
            listing: dir.then(DirBuffer::new),
            delete: AtomicBool::new(false),
            closed: AtomicBool::new(false),
            write: (write && !dir).then(|| Arc::new(HandleWrite::new(self.disk.clone(), id))),
            readahead: Mutex::new(None),
            span_hint: AtomicUsize::new(2),
            read_bytes: AtomicU64::new(0),
        })
    }

    fn close(&self, context: Self::FileContext) {
        // 关之前把背写的都发完（不然最后几块跟着句柄一起没了）
        if let Some(w) = context.write.as_ref() {
            let _ = w.drain();
            // 落地的字节数对不上就记一行：这时候文件已经写坏了，日志里得看得见
            let want = w.next.load(Ordering::SeqCst);
            if let Ok(entry) = self.stat_wire(&context.path)
                && want != u64::MAX
                && entry.size < want
            {
                log_disk(&format!(
                    "Write → 关句柄时不全：应该 {} 字节，对面只有 {}",
                    want, entry.size
                ));
            }
        }
        if !context.closed.swap(true, Ordering::SeqCst) {
            self.disk.close_handle(context.id);
        }
        let read = context.read_bytes.load(Ordering::Relaxed);
        if !context.dir && read > 0 {
            // 拷出去的日志凭据：这个句柄读了多少、对面文件多大。对不上就是读的方向出了问题
            let size = self
                .stat_wire(&context.path)
                .map(|e| e.size)
                .unwrap_or(u64::MAX);
            log_disk(&format!(
                "Read → 关句柄 {}：读出 {read} 字节，对面文件 {size} 字节{}",
                context.path,
                if size != u64::MAX && read < size {
                    "（没读完）"
                } else {
                    ""
                }
            ));
        }
    }

    fn create(
        &self,
        file_name: &U16CStr,
        create_options: u32,
        _granted_access: u32,
        file_attributes: u32,
        _security_descriptor: Option<&[std::ffi::c_void]>,
        _allocation_size: u64,
        _extra_buffer: Option<&[u8]>,
        _extra_buffer_is_reparse_point: bool,
        file_info: &mut OpenFileInfo,
    ) -> winfsp::Result<Self::FileContext> {
        if self.read_only {
            return Err(nt(STATUS_MEDIA_WRITE_PROTECTED));
        }
        let path = to_path(file_name);
        let dir = file_attributes & FILE_ATTRIBUTE_DIRECTORY != 0
            || create_options & FILE_DIRECTORY_FILE != 0;
        let wire = self.wire(&path);
        // 同名的旧文件要是在后台等着删，现在用户重新建了：不再删它（后台线程会自己退）
        self.undelete(&wire);
        let (id, entry) = match self.call(DiskMsg::Open {
            req: 0,
            path: wire.clone(),
            write: true,
            create: true,
            dir,
            truncate: false,
        })? {
            DiskMsg::OpenReply {
                id, entry, error, ..
            } => match (id, entry, error) {
                (_, _, Some(e)) => return Err(map_err(e)),
                (Some(id), Some(e), None) => (id, e),
                _ => return Err(nt(STATUS_UNEXPECTED_IO_ERROR)),
            },
            _ => return Err(nt(STATUS_UNEXPECTED_IO_ERROR)),
        };
        fill(&entry, file_info.as_mut());
        let dir = dir || entry.dir;
        Ok(Handle {
            id,
            dir,
            path,
            listing: dir.then(DirBuffer::new),
            delete: AtomicBool::new(false),
            closed: AtomicBool::new(false),
            write: (!dir).then(|| Arc::new(HandleWrite::new(self.disk.clone(), id))),
            readahead: Mutex::new(None),
            span_hint: AtomicUsize::new(2),
            read_bytes: AtomicU64::new(0),
        })
    }

    fn cleanup(&self, context: &Handle, _file_name: Option<&U16CStr>, flags: u32) {
        if let Some(w) = context.write.as_ref() {
            let _ = w.drain();
        }
        // 删之前先把对面的句柄关掉：Windows 上还开着的文件删不掉（共享冲突），
        // 以前没关就删，删失败了还把错误吞掉——Explorer 以为删掉了，刷新一下又回来了
        // FspCleanupDelete 就在 flags 里（0x01）：WinFsp 用 FileDispositionInformationEx 的时候
        // 我们自己的 set_delete 可能根本没被调到，只看那个标志就会"删了又回来"
        let deleting = context.delete.load(Ordering::Relaxed) || flags & 0x01 != 0;
        if flags & 0x01 != 0 && !context.delete.load(Ordering::Relaxed) {
            // 这种情况在 0.5.3 及以前是**不删**的：Explorer 里就是"删掉了，一刷新又回来"
            log_disk(&format!(
                "Cleanup：{} 只有 flags 里的删除标记（{}），照删",
                context.path, flags
            ));
        }
        if deleting {
            context.closed.store(true, Ordering::SeqCst);
            self.disk.close_handle(context.id);
            let path = context.path.clone();
            let dir = context.dir;
            // 先短等（1.5 秒）而不是一上来等 10 秒：对面杀毒扣着的时候不能把资源管理器干等 20 秒
            let mut result = self
                .disk
                .call_blocking_within(DiskMsg::Remove { req: 0, path: path.clone(), dir }, REMOVE_WAIT);
            // 对面刚关句柄那一会儿可能还没落地：等一下再试一次
            if result.is_err() {
                std::thread::sleep(Duration::from_millis(60));
                result = self.disk.call_blocking_within(
                    DiskMsg::Remove { req: 0, path: path.clone(), dir },
                    REMOVE_WAIT,
                );
            }
            let timed_out = matches!(result, Err(CallFail::Timeout));
            match result {
                Ok(DiskMsg::Reply { error: None, .. }) => {
                    self.undelete(&path);
                    log_disk(&format!("Remove → 删好了 {path}"));
                }
                Ok(DiskMsg::Reply { error: Some(e), .. }) => {
                    log_disk(&format!("Remove → 删不掉 {path}：{e:?}"));
                }
                _ if timed_out && !dir => {
                    // 对面（被控端）还没删完：资源管理器这边先当删好了，后台接着叫它删
                    log_disk(&format!(
                        "Remove → {} 还在被对面占着（等了 {}ms 没删完），先当删好了，后台接着删",
                        path,
                        REMOVE_WAIT.as_millis()
                    ));
                    self.remove_in_background(path);
                }
                Err(e) => log_disk(&format!("Remove → 删不掉 {path}：{e:?}")),
                Ok(_) => log_disk(&format!("Remove → 删不掉 {path}：回答不对")),
            }
        }
    }

    fn set_delete(
        &self,
        context: &Handle,
        _file_name: &U16CStr,
        delete_file: bool,
    ) -> winfsp::Result<()> {
        if delete_file && self.read_only {
            return Err(nt(STATUS_MEDIA_WRITE_PROTECTED));
        }
        if delete_file {
            log_disk(&format!("SetDelete {}", context.path));
        }
        context.delete.store(delete_file, Ordering::Relaxed);
        Ok(())
    }

    fn flush(
        &self,
        context: Option<&Self::FileContext>,
        _file_info: &mut FileInfo,
    ) -> winfsp::Result<()> {
        // 背写的都落地了才算 flush 完（Explorer 复制完、程序 fflush 都走这里）。
        // 落地之后再看一眼对面的大小：写超时、会话断过的话会有几块没写上，这时候宁可让复制报错，
        // 也不能让它以为复制成功了（文件是坏的，用户拿去用才发现）
        if let Some(ctx) = context {
            if let Some(w) = ctx.write.as_ref() {
                w.drain()?;
                let want = w.next.load(Ordering::SeqCst);
                if want != u64::MAX
                    && let Ok(entry) = self.stat_wire(&ctx.path)
                    && entry.size < want
                {
                    log_disk(&format!(
                        "Write → 落地不全：应该是 {} 字节，对面只有 {}",
                        want, entry.size
                    ));
                    return Err(nt(STATUS_UNEXPECTED_IO_ERROR));
                }
            }
        }
        Ok(())
    }

    fn get_file_info(&self, context: &Handle, file_info: &mut FileInfo) -> winfsp::Result<()> {
        let entry = self.stat_wire(&context.path)?;
        fill(&entry, file_info);
        Ok(())
    }

    fn overwrite(
        &self,
        context: &Handle,
        _file_attributes: u32,
        _replace_file_attributes: bool,
        allocation_size: u64,
        _extra_buffer: Option<&[u8]>,
        _file_info: &mut FileInfo,
    ) -> winfsp::Result<()> {
        if self.read_only {
            return Err(nt(STATUS_MEDIA_WRITE_PROTECTED));
        }
        if let Some(w) = context.write.as_ref() {
            w.drain()?;
        }
        self.simple(DiskMsg::Truncate {
            req: 0,
            id: context.id,
            size: allocation_size,
        })?;
        Ok(())
    }

    fn read_directory(
        &self,
        context: &Handle,
        pattern: Option<&U16CStr>,
        marker: DirMarker,
        buffer: &mut [u8],
    ) -> winfsp::Result<u32> {
        let Some(listing) = context.listing.as_ref() else {
            return Err(nt(STATUS_INVALID_PARAMETER));
        };
        if marker.is_none() {
            let entries = match self.call(DiskMsg::List {
                req: 0,
                path: context.path.clone(),
            })? {
                DiskMsg::ListReply { entries, error, .. } => match error {
                    Some(e) => return Err(map_err(e)),
                    None => entries,
                },
                _ => return Err(nt(STATUS_UNEXPECTED_IO_ERROR)),
            };
            let lock = listing.acquire(true, Some(entries.len() as u32))?;
            let me = self.stat_wire(&context.path).ok();
            let parent = match context.path.rfind('/') {
                Some(i) => self.stat_wire(&context.path[..i]).ok(),
                None => me.clone(),
            };
            if let Some(entry) = &me {
                let _ = Self::write_entry(&lock, ".", entry);
            }
            if let Some(entry) = &parent {
                let _ = Self::write_entry(&lock, "..", entry);
            }
            for entry in &entries {
                if let Some(p) = pattern
                    && !matches(&String::from_utf16_lossy(p.as_slice()), &entry.name)
                {
                    continue;
                }
                // 后台等着对面删掉的条目：先不列出来
                if self.is_deleting(&format!("{}/{}", context.path, entry.name)) {
                    continue;
                }
                if !Self::write_entry(&lock, &entry.name, entry) {
                    break;
                }
            }
            drop(lock);
        }
        Ok(listing.read(marker, buffer))
    }

    fn rename(
        &self,
        context: &Handle,
        _file_name: &U16CStr,
        new_file_name: &U16CStr,
        replace_if_exists: bool,
    ) -> winfsp::Result<()> {
        if self.read_only {
            return Err(nt(STATUS_MEDIA_WRITE_PROTECTED));
        }
        let to = self.wire(&to_path(new_file_name));
        let r = self.simple(DiskMsg::Rename {
            req: 0,
            from: context.path.clone(),
            to: to.clone(),
            replace: replace_if_exists,
        });
        match &r {
            Ok(_) => log_disk(&format!("Rename {} → {} 好了", context.path, to)),
            Err(e) => log_disk(&format!("Rename {} → {} 失败：{e:?}", context.path, to)),
        }
        r?;
        Ok(())
    }

    fn set_basic_info(
        &self,
        _context: &Handle,
        _file_attributes: u32,
        _creation_time: u64,
        _last_access_time: u64,
        _last_write_time: u64,
        _last_change_time: u64,
        _file_info: &mut FileInfo,
    ) -> winfsp::Result<()> {
        // 属性 / 时间的修改不往下传（自用先用着）：改时间失败比整个复制失败强
        Ok(())
    }

    fn set_file_size(
        &self,
        context: &Handle,
        new_size: u64,
        _set_allocation_size: bool,
        _file_info: &mut FileInfo,
    ) -> winfsp::Result<()> {
        if self.read_only {
            return Err(nt(STATUS_MEDIA_WRITE_PROTECTED));
        }
        if let Some(w) = context.write.as_ref() {
            w.drain()?;
        }
        if let Ok(mut slot) = context.readahead.lock() {
            *slot = None;
        }
        match self.call(DiskMsg::Truncate {
            req: 0,
            id: context.id,
            size: new_size,
        })? {
            DiskMsg::Reply { error, .. } => match error {
                Some(e) => Err(map_err(e)),
                None => Ok(()),
            },
            _ => Err(nt(STATUS_UNEXPECTED_IO_ERROR)),
        }
    }

    fn get_volume_info(&self, out: &mut VolumeInfo) -> winfsp::Result<()> {
        out.total_size = if self.size == 0 { 1 << 40 } else { self.size };
        out.free_size = if self.free == 0 { 1 << 40 } else { self.free };
        out.set_volume_label("CDHDesk");
        Ok(())
    }

    fn read(
        &self,
        context: &Self::FileContext,
        buffer: &mut [u8],
        offset: u64,
    ) -> winfsp::Result<u32> {
        // 刚写进去的东西还在路上：先等它落地，不然读回来的是旧内容
        if let Some(w) = context.write.as_ref() {
            w.drain()?;
        }
        let total = buffer.len();
        let mut done = 0usize;
        while done < total {
            let at = offset + done as u64;
            // 上一次多取的那一段里要是有，直接拷（不占网络）
            if let Some(n) = serve_readahead(context, &mut buffer[done..], at) {
                // 一直顺着往下读：下一段取大一点（2 → 4 → 8 块），一个来回搬得更多
                let cur = context.span_hint.load(Ordering::Relaxed);
                if cur < MAX_SPAN_CHUNKS {
                    context
                        .span_hint
                        .store((cur * 2).min(MAX_SPAN_CHUNKS), Ordering::Relaxed);
                }
                done += n;
                if n < total - (done - n) {
                    break; // 到底了
                }
                continue;
            }
            // 不是接着上一段的末尾（跳着读）就退回小块，别为看个图标把 2MiB 拖下来
            let adjacent = context
                .readahead
                .lock()
                .map(|c| {
                    c.as_ref()
                        .map(|r| r.start + r.data.len() as u64 == at)
                        .unwrap_or(true)
                })
                .unwrap_or(true);
            if !adjacent {
                context.span_hint.store(2, Ordering::Relaxed);
            }
            let n = self.fetch_span(context, at, &mut buffer[done..])?;
            if n == 0 {
                break; // 真的到文件末尾了
            }
            // 关键：拿回来的比要的少**不是**文件结束。以前这里直接 break，WinFsp 把这次读当成
            // 读到头了——Explorer 拷大文件就在那儿收工（"传到一半就完成了"），或者后半段留着空洞
            // （文件大小对、内容是坏的）。现在接着往后取，直到取满或者真读到 0
            done += n;
        }
        context.read_bytes.fetch_add(done as u64, Ordering::Relaxed);
        Ok(done as u32)
    }

    fn write(
        &self,
        context: &Self::FileContext,
        buffer: &[u8],
        offset: u64,
        _write_to_eof: bool,
        _constrained_io: bool,
        file_info: &mut FileInfo,
    ) -> winfsp::Result<u32> {
        if self.read_only {
            return Err(nt(STATUS_MEDIA_WRITE_PROTECTED));
        }
        if let Ok(mut slot) = context.readahead.lock() {
            *slot = None; // 写进去的内容会让多取的那段过期
        }
        let total = buffer.len();
        if total == 0 {
            return Ok(0);
        }
        // 顺序写（复制大文件就是这样）：塞进背写队列立刻答应，几块攒在一起凑一个来回。
        // Windows 一次只给几十 KB，等一个来回就是一整块的时间——这就是之前只有两百多兆位的原因。
        if let Some(w) = context.write.as_ref() {
            if let Some(e) = w.error() {
                return Err(map_err(e));
            }
            let next = w.next.load(Ordering::SeqCst);
            if next == u64::MAX || next == offset {
                w.next.store(offset, Ordering::SeqCst);
                let mut at = 0usize;
                while at < total {
                    let len = (total - at).min(WRITE_MAX as usize);
                    // 积压到窗口上限就等一下（回压：不然后面全堆在内存里）
                    while w.inflight.load(Ordering::SeqCst) >= WRITE_WINDOW {
                        if let Some(e) = w.error() {
                            return Err(map_err(e));
                        }
                        std::thread::sleep(Duration::from_micros(300));
                    }
                    w.inflight.fetch_add(len, Ordering::SeqCst);
                    w.next
                        .store(offset + at as u64 + len as u64, Ordering::SeqCst);
                    if !self.wb.submit(Job {
                        state: w.clone(),
                        offset: offset + at as u64,
                        data: buffer[at..at + len].to_vec(),
                    }) {
                        w.inflight.fetch_sub(len, Ordering::SeqCst);
                        w.fail(DiskError::Closed);
                        return Err(nt(STATUS_IO_TIMEOUT));
                    }
                    at += len;
                }
                return Ok(total as u32);
            }
            // 不是接在后面的随机写：先把积压的写完（保证覆盖顺序对得上），再照样进队列
            w.drain()?;
            w.next.store(offset, Ordering::SeqCst);
            let mut at = 0usize;
            while at < total {
                let len = (total - at).min(WRITE_MAX as usize);
                while w.inflight.load(Ordering::SeqCst) >= WRITE_WINDOW {
                    if let Some(e) = w.error() {
                        return Err(map_err(e));
                    }
                    std::thread::sleep(Duration::from_micros(300));
                }
                w.inflight.fetch_add(len, Ordering::SeqCst);
                w.next
                    .store(offset + at as u64 + len as u64, Ordering::SeqCst);
                if !self.wb.submit(Job {
                    state: w.clone(),
                    offset: offset + at as u64,
                    data: buffer[at..at + len].to_vec(),
                }) {
                    w.inflight.fetch_sub(len, Ordering::SeqCst);
                    w.fail(DiskError::Closed);
                    return Err(nt(STATUS_IO_TIMEOUT));
                }
                at += len;
            }
            return Ok(total as u32);
        }
        let mut done = 0usize;
        while done < total {
            // 一批（最多 DEPTH 块）同时发出去：一条一条等来回，大文件只有十几 MB/s
            let mut batch: Vec<(usize, usize)> = Vec::with_capacity(DEPTH);
            let mut next = done;
            while batch.len() < DEPTH && next < total {
                let len = (total - next).min(WRITE_MAX as usize);
                batch.push((next, len));
                next += len;
            }
            let msgs: Vec<DiskMsg> = batch
                .iter()
                .map(|(at, len)| DiskMsg::Write {
                    req: 0,
                    id: context.id,
                    offset: offset + *at as u64,
                    data: buffer[*at..*at + *len].to_vec(),
                })
                .collect();
            let batch_bytes: usize = batch.iter().map(|(_, len)| *len).sum();
            let t0 = std::time::Instant::now();
            let answers = self.disk.call_batch_blocking(msgs);
            meter::write(batch.len(), batch_bytes, t0.elapsed().as_millis());
            let mut short = false;
            for ((at, len), answer) in batch.iter().zip(answers) {
                let (written, entry) = match answer {
                    Ok(DiskMsg::WriteReply {
                        written,
                        entry,
                        error,
                        ..
                    }) => match error {
                        Some(e) => return Err(map_err(e)),
                        None => (written as usize, entry),
                    },
                    Ok(_) => return Err(nt(STATUS_UNEXPECTED_IO_ERROR)),
                    Err(_) => {
                        log_disk("Write → 没有回答（超时 / 会话断了）");
                        return Err(nt(STATUS_IO_TIMEOUT));
                    }
                };
                if written == 0 {
                    short = true;
                    break;
                }
                if let Some(entry) = &entry {
                    fill(entry, file_info);
                }
                done = *at + written.min(*len);
                if written < *len {
                    short = true;
                    break;
                }
            }
            if short {
                break;
            }
        }
        // 随机写完之后，后面的顺序写从这儿接着算
        if let Some(w) = context.write.as_ref() {
            w.next.store(offset + done as u64, Ordering::SeqCst);
        }
        Ok(done as u32)
    }
}

/// 挂着的盘：要卸载时通知挂载线程，等它退出来
pub struct Mounted {
    pub letter: String,
    pub root: String,
    pub read_only: bool,
    stop: mpsc::Sender<()>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Mounted {
    pub fn unmount(&mut self) {
        let _ = self.stop.send(());
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        forget(&self.letter);
    }
}

impl Drop for Mounted {
    fn drop(&mut self) {
        self.unmount();
    }
}

/// 找一个空着的盘符（从 Z 往下找）
/// 本进程已经挂着的盘符：WinFsp 挂上的盘用 `exists()` 认不出来（根上的 stat 走的是我们的回调），
/// 只看 `exists()` 会挑到刚挂上的那个，第二次挂就报"对象名已存在"
static USED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

fn used(letter: &str) -> bool {
    USED.lock()
        .map(|v| v.iter().any(|l| l == letter))
        .unwrap_or(false)
}

fn remember(letter: &str) {
    if let Ok(mut v) = USED.lock() {
        if !v.iter().any(|l| l == letter) {
            v.push(letter.to_string());
        }
    }
}

fn forget(letter: &str) {
    if let Ok(mut v) = USED.lock() {
        v.retain(|l| l != letter);
    }
}

/// 找一个空着的盘符（从 Z 往下找），跳过这个进程已经挂着的和试过的
fn find_free_drive(except: &[String]) -> Option<String> {
    for c in (b'D'..=b'Z').rev() {
        let letter = format!("{}:", c as char);
        if used(&letter) || except.iter().any(|l| l == &letter) {
            continue;
        }
        let root = format!("{letter}\\");
        if std::path::Path::new(&root).exists() {
            continue;
        }
        return Some(letter);
    }
    None
}

/// 挂上去：起一个线程跑 WinFsp，等它真的挂上了再返回（挂不上就把错误带回来）
pub fn mount(
    disk: DiskClient,
    root: DiskRoot,
    letter: Option<String>,
    read_only: bool,
) -> std::result::Result<Mounted, String> {
    let want = letter.filter(|l| !l.is_empty());
    let mut tried: Vec<String> = Vec::new();
    // 最多试几个盘符：要求的那个被占用（以前挂过没卸干净、别的程序占了）就往后找空的
    for attempt in 0..4 {
        let letter = if attempt == 0 {
            match &want {
                Some(l) => l.clone(),
                None => {
                    find_free_drive(&tried).ok_or_else(|| "没有空闲的盘符可以挂".to_string())?
                }
            }
        } else {
            find_free_drive(&tried).ok_or_else(|| "没有空闲的盘符可以挂".to_string())?
        };
        tried.push(letter.clone());
        match mount_one(disk.clone(), root.clone(), letter, read_only) {
            Ok(m) => {
                remember(&m.letter);
                return Ok(m);
            }
            // 盘符被别人用着：换一个再挂
            Err(e)
                if attempt < 3
                    && (e.contains("已存在")
                        || e.contains("ALREADY")
                        || e.contains("0xD0000035")) =>
            {
                continue;
            }
            Err(e) => return Err(e),
        }
    }
    Err("没有空闲的盘符可以挂".to_string())
}

/// 按一个盘符试挂
fn mount_one(
    disk: DiskClient,
    root: DiskRoot,
    letter: String,
    read_only: bool,
) -> std::result::Result<Mounted, String> {
    let label = root.name.clone();
    let (ready_tx, ready_rx) = mpsc::channel::<std::result::Result<String, String>>();
    let (stop_tx, stop_rx) = mpsc::channel::<()>();
    let mount_letter = letter.clone();
    let root_name = root.name.clone();
    let fs = RemoteFs {
        root_name: root_name.clone(),
        read_only: read_only || !root.write,
        disk,
        size: root.size,
        free: root.free,
        wb: Arc::new(WriteBack::new()),
        deleting: Arc::new(Mutex::new(HashSet::new())),
    };
    let thread = std::thread::Builder::new()
        .name(format!("winfsp {mount_letter}"))
        .spawn(move || run(fs, &mount_letter, stop_rx, ready_tx))
        .map_err(|e| format!("起不了挂载线程：{e}"))?;
    match ready_rx.recv_timeout(Duration::from_secs(15)) {
        Ok(Ok(_)) => {
            log_disk(&format!("挂上 {label} → {letter}"));
            Ok(Mounted {
                letter,
                root: label,
                read_only,
                stop: stop_tx,
                thread: Some(thread),
            })
        }
        Ok(Err(e)) => {
            log_disk(&format!("挂不上 {label} → {letter}：{e}"));
            let _ = stop_tx.send(());
            Err(e)
        }
        Err(_) => {
            let _ = stop_tx.send(());
            Err("等 WinFsp 挂载超时（装好 WinFsp 了吗？）".to_string())
        }
    }
}

/// 往 %ProgramData%\Airhand\disk.log 记一行（远程磁盘出问题时能看出是哪一步、对方怎么答的）
pub fn log_disk(msg: &str) {
    use std::io::Write;
    let dir = std::env::var_os("ProgramData")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(r"C:\ProgramData"))
        .join("Airhand");
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("disk.log"))
    {
        let _ = writeln!(f, "[{:?}] {msg}", std::time::SystemTime::now());
    }
}

fn tag_of(m: &DiskMsg) -> String {
    match m {
        DiskMsg::Roots { .. } => "Roots".into(),
        DiskMsg::Stat { path, .. } => format!("Stat {path}"),
        DiskMsg::List { path, .. } => format!("List {path}"),
        DiskMsg::Open { path, .. } => format!("Open {path}"),
        DiskMsg::Read { .. } => "Read".into(),
        DiskMsg::Write { .. } => "Write".into(),
        DiskMsg::Truncate { size, .. } => format!("Truncate {size}"),
        DiskMsg::Rename { from, to, .. } => format!("Rename {from} → {to}"),
        DiskMsg::Remove { path, .. } => format!("Remove {path}"),
        DiskMsg::Mkdir { path, .. } => format!("Mkdir {path}"),
        DiskMsg::Close { .. } => "Close".into(),
        _ => "其它".into(),
    }
}

fn reply_of(m: &DiskMsg) -> String {
    match m {
        DiskMsg::RootsReply { roots, error, .. } => format!("{} 个根，错 {error:?}", roots.len()),
        DiskMsg::StatReply { entry, error, .. } => {
            format!(
                "错 {error:?}，{}",
                if entry.is_some() {
                    "有这项"
                } else {
                    "没这项"
                }
            )
        }
        DiskMsg::ListReply { entries, error, .. } => format!("错 {error:?}，{} 项", entries.len()),
        DiskMsg::OpenReply {
            entry,
            error,
            id,
            detail,
            ..
        } => format!(
            "错 {error:?}，句柄 {}，{}{}",
            if id.is_some() { "有" } else { "无" },
            match entry {
                Some(e) => format!("条目（{}）", if e.dir { "目录" } else { "文件" }),
                None => "没条目".to_string(),
            },
            match detail {
                Some(d) => format!("；{d}"),
                None => String::new(),
            }
        ),
        DiskMsg::Reply { error, .. } => format!("错 {error:?}"),
        _ => "其它答复".into(),
    }
}

/// 把系统装的 WinFsp DLL 先按完整路径加载进来。
///
/// winfsp crate 只会按名字（`winfsp-x64.dll`）在程序目录和 DLL 搜索路径里找，装了 WinFsp 的机器上
/// 这个 DLL 在 `WinFsp\bin` 里，按名字找不到 → 报"没装 WinFsp"。同名模块已经加载的话，后面它再按
/// 名字找拿到的是同一份。
fn preload() {
    use windows::Win32::System::LibraryLoader::LoadLibraryW;
    use windows::core::PCWSTR;
    let dir = winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE)
        .open_subkey(r"SOFTWARE\WOW6432Node\WinFsp")
        .or_else(|_| {
            winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE)
                .open_subkey(r"SOFTWARE\WinFsp")
        })
        .and_then(|k| k.get_value::<String, _>("InstallDir"));
    let Ok(dir) = dir else { return };
    let dll = format!(r"{dir}\bin\winfsp-x64.dll");
    if !std::path::Path::new(&dll).is_file() {
        return;
    }
    let wide: Vec<u16> = dll.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let _ = LoadLibraryW(PCWSTR::from_raw(wide.as_ptr()));
    }
}

/// 挂载线程：初始化、挂、开始收请求（挂上就告诉调用方，之后一直跑到让停）
fn run(
    fs: RemoteFs,
    letter: &str,
    stop: mpsc::Receiver<()>,
    ready: mpsc::Sender<std::result::Result<String, String>>,
) {
    let fail = |ready: &mpsc::Sender<std::result::Result<String, String>>, e: String| {
        let _ = ready.send(Err(e));
    };
    // WinFsp 的 DLL：先找程序目录里的，再找系统装的那份
    preload();
    let hold = match winfsp::winfsp_init() {
        Ok(h) => h,
        Err(e) => {
            return fail(
                &ready,
                format!(
                    "这台电脑没装 WinFsp（远程磁盘要用它）：重新运行 Airhand 的安装程序，或者到 winfsp.dev 下载安装。{e}"
                ),
            );
        }
    };
    let _init = hold;
    let mut params = VolumeParams::new();
    params
        .filesystem_name("CDHDesk")
        .sector_size(512)
        .sectors_per_allocation_unit(1)
        .max_component_length(255)
        .case_preserved_names(true)
        .unicode_on_disk(true)
        .file_info_timeout(1000)
        .volume_creation_time(filetime(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0),
        ))
        .volume_serial_number(0x4344_4850);
    if fs.read_only {
        params.read_only_volume(true);
    }
    let mut host = match FileSystemHost::<RemoteFs, CoarseGuard>::new(params, fs) {
        Ok(h) => h,
        Err(e) => {
            return fail(&ready, format!("WinFsp 建不了文件系统：{e}"));
        }
    };
    if let Err(e) = host.mount(OsStr::new(letter)) {
        return fail(&ready, format!("挂不到 {}：{e}", letter));
    }
    if let Err(e) = host.start() {
        let _ = host.unmount();
        return fail(&ready, format!("WinFsp 开始收请求失败：{e}"));
    }
    // 真的挂上了（start 只是把分发线程拉起来，不等它返回）
    let _ = ready.send(Ok(letter.to_string()));
    let _ = stop.recv();
    host.stop();
    // 停掉分发线程之后摘挂载点；Explorer 还握着文件时第一次会失败，重试几秒
    let probe = format!("{letter}\\");
    let mut tries = 0;
    while tries < 20 {
        host.unmount();
        if !std::path::Path::new(&probe).exists() {
            break;
        }
        tries += 1;
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// 反向共享：对方（控制端）共享过来的盘逐个挂成本机的盘符；对方随时可能开/关，隔几秒对一次表
///
/// 诊断（`%ProgramData%\Airhand\disk.log`）：开始、每次对表的结果、失败是"发不出去"还是"没人回答"、
/// 每个根挂上/挂不上、会话结束。出问题时先看这个日志。
pub fn reverse(session_id: u64, disk: DiskClient) {
    let _ = std::thread::Builder::new()
        .name(format!("reverse disk {session_id}"))
        .spawn(move || {
            log_disk(&format!("reverse[{session_id}]: 开始盯对方的共享盘"));
            std::thread::sleep(Duration::from_secs(3));
            let mut mounted: Vec<Mounted> = Vec::new();
            let mut misses = 0u32;
            // 上一次对方共享的是哪几个盘：没变就不记（每 5 秒问一次，一直记会把日志撑到几十 MB）
            let mut last: Vec<String> = Vec::new();
            loop {
                let t = std::time::Instant::now();
                let answered = disk.call_blocking_reason(DiskMsg::Roots { req: 0 });
                let took = t.elapsed().as_millis();
                match answered {
                    Ok(DiskMsg::RootsReply { roots, .. }) => {
                        misses = 0;
                        let names: Vec<String> = roots.iter().map(|r| r.name.clone()).collect();
                        if names != last {
                            if names.is_empty() {
                                log_disk(&format!("reverse[{session_id}]: 对方现在没共享盘（{took}ms）"));
                            } else {
                                log_disk(&format!("reverse[{session_id}]: 对方共享了 {names:?}（{took}ms）"));
                            }
                            last = names.clone();
                        }
                        // 对方撤掉的：卸
                        mounted.retain(|m| {
                            if names.iter().any(|n| *n == m.root) {
                                true
                            } else {
                                log_disk(&format!(
                                    "reverse[{session_id}]: 对方撤了 {}，卸 {}",
                                    m.root, m.letter
                                ));
                                false
                            }
                        });
                        // 新出现的：挂
                        for root in roots {
                            if mounted.iter().any(|m| m.root == root.name) {
                                continue;
                            }
                            let ro = !root.write;
                            match mount(disk.clone(), root.clone(), None, ro) {
                                Ok(m) => {
                                    log_disk(&format!(
                                        "reverse[{session_id}]: 挂上了 {} 当 {}（{}）",
                                        root.name,
                                        m.letter,
                                        if ro { "只读" } else { "读写" }
                                    ));
                                    mounted.push(m);
                                }
                                Err(e) => log_disk(&format!(
                                    "reverse[{session_id}]: 挂不上 {}：{e}",
                                    root.name
                                )),
                            }
                        }
                    }
                    // 发不出去：这条会话的发送任务没了（连上之前、或者会话已经结束）
                    Ok(_) => log_disk(&format!("reverse[{session_id}]: 对方回了个看不懂的磁盘消息")),
                    Err(CallFail::Closed) => {
                        // 会话断了才会这样：这时候再问也没有意义，收工（挂上的盘跟着会话卸）
                        misses += 1;
                        log_disk(&format!(
                            "reverse[{session_id}]: 发不出去（会话没连上或者已结束），第 {misses} 次，退出"
                        ));
                        break;
                    }
                    // 发出去了但对方没回答：再多问几次（对方可能正忙着，或者版本太旧不支持）
                    Err(CallFail::Timeout) => {
                        misses += 1;
                        // 头几次每次都记，之后每 6 次记一次，别把日志撑爆
                        if misses <= 12 || misses % 6 == 0 {
                            log_disk(&format!(
                                "reverse[{session_id}]: 对方 {} 秒内没回答共享列表（{took}ms，第 {misses} 次）",
                                CALL_TIMEOUT.as_secs()
                            ));
                        }
                    }
                }
                // 前 12 次每 5 秒问一次（刚开始会话可能还没通），之后放慢到 15 秒
                let wait = if misses > 12 { 15 } else { 5 };
                std::thread::sleep(Duration::from_secs(wait));
            }
        });
}
