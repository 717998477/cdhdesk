# 开发

[← 返回 README](../README.zh-CN.md) · [English](development.md)

## 测试

```bash
# 仓库根目录：协议 + 链路库 + 服务器（调试构建里服务器的每次加锁都检查先后，见 server/src/broker/lock.rs）
cargo test
# 服务器只用 airhand-link 的 wire（关掉了默认的 client）：上面的 cargo test 总是带着 client 编译它，这里单独检查一下
cargo test -p airhand-link --no-default-features

# crates/airhand-proto/fuzz/：信令握手、信令消息和会话头；
# 需要 nightly 和 cargo-fuzz
cargo +nightly fuzz run signal    # 还有 hello、session_header

# web/：网页控制台（WebSocket 协议、访问密码、HTTPS 证书）
cargo test

# client/：界面（抖动缓冲和音画同步仿真、H.264 格式转换、界面文案）
npm test

# client/src-tauri/：客户端 Rust 部分（编码器含硬件探测、Opus 打包、格式转换等）
# 装了 ffmpeg 的话，ltr_recovery_decodes_without_the_lost_frames 还会用它检查长期参考帧恢复解出来的画面和不丢帧时逐位相同
cargo test --lib
# 每个硬件编码器的长期参考帧报告了什么（调查新显卡用）
cargo test --lib ltr_probe -- --ignored --nocapture
# 声音环回采集（需要声音输出设备，会以 -60 dBFS 播放 1.5 秒测试音，几乎听不见）
cargo test --lib loopback_captures_tone -- --ignored --nocapture
# 被控端静音（临时静音默认输出，单独运行）：多会话释放后恢复；Windows 11 / Linux 下静音期间仍能采集测试音
cargo test --lib mute_until_last_session_leaves -- --ignored
cargo test --lib muted_output_still_captures_tone -- --ignored --nocapture
# Windows：两个会话经 usbip-win2 共用一套 USB 键鼠，最后一个会话结束后拔掉（不发送按键或移动）
cargo test --lib plugs_one_keyboard_and_mouse -- --ignored --nocapture
# Windows：控制端的麦克风写进经 airhand-dock 插上的 USB 麦克风（要装好 usbip-win2），从它的录音设备录回 1 kHz 的声音；
# 关掉之后还插着，会话结束了才拔掉。AIRHAND_TEST_MIC_SERIAL=<新的序列号> 当作这台电脑没见过的麦克风（Windows 要先装好它）
cargo test --lib mic_reaches_airhand_microphone -- --ignored --nocapture
# Windows + usbip-win2 + FFmpeg：1080p 合成帧经本机 WebSocket → Airhand Screen → DirectShow，逐字节检查
cargo test --lib screen_camera_directshow -- --ignored --nocapture
# 经 airhand-dock 插上、拔掉一个虚拟的 Xbox 360 手柄（Windows 要装好 usbip-win2；Linux 要 root 或者能用 /dev/uinput）
cargo test --lib plugs_a_virtual_gamepad -- --ignored --nocapture
# macOS 14.2+ / Linux（PipeWire、pactl）：检查强退后的清理、断开和转发期间卸载
cargo test --lib native_mic_cleanup -- --ignored --nocapture
# Windows：列出现在的显示器、哪些是虚拟显示器、本机主显示器的分辨率（只读，不改显示设置）
cargo test --lib list_displays -- --ignored --nocapture
# Windows 10 2004+ 已解锁桌面：仅遮盖测试窗口，检查黑底和图片在本机可见、DXGI 和鼠标命中仍是下层窗口，不拦截键鼠
cargo test --lib privacy_screen_is_not_captured -- --ignored --nocapture
# macOS 防窥：主显示器调黑 1 秒，读回来是黑的、恢复之后不是；调黑时采集到的画面不变（需要屏幕录制权限）。本机屏幕会黑一下
cargo test --lib blanks_and_restores -- --ignored --nocapture
cargo test --lib gamma_is_not_captured -- --ignored --nocapture

# 手机核心（Android 和 iOS 共用，crates/airhand-mobile：在途控制、关键帧、声音分发、命令格式）在仓库根目录的 cargo test 里
# ios/：Swift 单元测试（协议样例、Annex-B、AV1、Opus、抖动缓冲、手势），以及模拟器里的端到端测试，见 docs/ios.zh-CN.md 的“测试”
xcodebuild -project Airhand.xcodeproj -scheme Airhand -sdk iphonesimulator -destination 'platform=iOS Simulator,name=iPhone 17' test
# android/：手势（触控板 / 触屏 / 多点触摸 / 直通）、键盘、控制码、文案（Rust 的每种问题 / 提示 / 系统操作都有中英文文案）
./gradlew testDebugUnitTest -Pairhand.abis=x86_64
```

测试 Android 被控端不需要第二台手机：`android/native` 里有一个协议级的控制端，在电脑上连上手机的控制码，统计画面 / 声音，还可以点一下、打字。每次运行都是新的控制端身份，所以要带上手机“共享本机”页里的配对码：

```bash
# android/native/（模拟器里的应用把服务器设为 10.0.2.2:4433 就能连到本机的服务器）
cargo run --example probe -- <手机的控制码> 8 --tap 0.5,0.5 --text hello --audio --pairing <配对码>
# 多点触摸和系统操作：双指张开、打开快捷设置
cargo run --example probe -- <手机的控制码> 6 --pinch --action QuickSettings --pairing <配对码>
```

macOS 上，屏幕 / 声音采集（`sck_capture`、`loopback_captures_tone`、端到端测试里的画面和声音）和键鼠注入（`mac_move_to_center`）的测试需要先在“系统设置 → 隐私与安全性”里给运行测试的终端授予“屏幕与系统录音”和“辅助功能”权限。没有权限时 `sck_capture`、`loopback_captures_tone`、`mac_move_to_center` 会直接跳过；端到端测试会检查被控端发来的是“缺少权限”的提示而不是“采集失败”，然后跳过画面和声音的检查（剪贴板、Ping、断开等其余部分照常检查）。

端到端测试（真实服务器、带屏幕采集和编码的真实被控端、协议级控制端）：

```bash
# 仓库根目录：启动一个不固定证书的服务器
cargo build -p airhand-server
AIRHAND_CERT=target/e2e/cert.pem AIRHAND_KEY=target/e2e/key.pem ./target/debug/airhand-server &

# client/src-tauri/
cargo test --lib e2e_roundtrip -- --ignored --nocapture   # 视频帧流/ 编码切换 / 剪贴板 / 声音 / Ping / 断开
cargo test --lib e2e_reconnect -- --ignored --nocapture   # 服务器重启后取回控制码、更换控制码
cargo test --lib e2e_multi_display -- --ignored --nocapture  # 同时看两个显示器、再改回只看一个（只有一个显示器时跳过）
cargo test --lib e2e_mic -- --ignored --nocapture         # 从录音设备录回 1 kHz。Mac 用系统 Swift 工具，Linux 用 pipewire-pulse 和 parec，Windows 要装好 usbip-win2
cargo test --lib e2e_camera -- --ignored --nocapture      # Windows + usbip-win2 + FFmpeg：合成 JPEG 经控制端、中转、被控端，到 Airhand Camera 读回
cargo test --lib e2e_terminal -- --ignored --nocapture    # 远程终端：关掉时被拒绝，打开后跑一条命令、退出
```

剪贴板里的文件用的是本机真的剪贴板，测试会换掉剪贴板里的东西，所以也默认跳过（一个一个跑）：

```bash
# client/src-tauri/（都会替换当前剪贴板；Linux 可在命令前加 xvfb-run -a，使用隔离的剪贴板）
cargo test --lib system_clipboard_roundtrips_a_bitmap -- --ignored
cargo test --lib clipfiles -- --ignored --test-threads=1
# Windows：虚拟文件放进剪贴板，再让资源管理器真的粘贴到一个临时目录（explorer_pastes_the_virtual_files）
# Linux：要 FUSE 和 X11（WSLg 也行），挂载之后读文件、看剪贴板里的 text/uri-list
```

## 调试工具

```bash
# client/：只当控制端的调试构建：直接打开控制台，不启动本机的被控端（免得和下面的 headless_host 抢同一个控制码）；
# AIRHAND_LOG 控制日志级别
AIRHAND_DEV_CONTROLLER=1 AIRHAND_LOG=debug npm run tauri dev
# client/：音画同步实测（被控端播放闪白 + 短音，用法见脚本开头）
node scripts/measure-avsync.mjs <控制码> [配对码]

# client/src-tauri/：无界面被控端，用来在同一台机器上调试控制端
#（请在控制端静音，否则播放出的声音会被再次采集，形成回声）
cargo run --release --example headless_host
# client/src-tauri/：编码性能测试（抓真实屏幕，对比各编码器）
cargo run --release --example encode_bench
# macOS：远程控制时暂停隔空投送的组件（src/awdl/helper.c，以 root 运行）的日志。暂停着的时候 `ifconfig awdl0` 的 flags 里没有 UP
# （cargo test --lib awdl 以普通用户运行编译进来的组件，只检查协议：不是 root 关不上 awdl0）
log stream --predicate 'subsystem == "app.airhand.awdl"' --level debug

# macOS 登录项（#194）：从“应用程序”运行打包的 Airhand.app，启动完成后只留菜单栏图标。
# 空闲时不应每隔约 2 秒就出现一批读取。停在“设置 → 本机”不操作时再测一次，结果应相同。
sudo fs_usage -w -f filesys -t 30 backgroundtaskmanagementd | grep -F 'Contents/MacOS/airhand'
```

在 macOS 系统设置中关掉 Airhand 的“登录时打开”，切回 Airhand 的“设置 → 本机”，确认开关随之关闭，重启 Airhand 后也不会自行打开。`npm run tauri dev` 不从 App 包运行，无法验证登录项。

测画面流畅度或音画同步时请用 release 构建：被控端回退到 CPU 缩放时，调试构建从 4K 缩到 1080p 每帧可能要约 0.5 秒。

**macOS 控制端的 Metal 验证（#188）**：用 120 Hz 屏幕，主窗口只看一个显示器，关闭画面增强和音画同步，选择 4K / 120 fps、HEVC 和持续运动的测试画面。工具栏显示的是**接收**帧率，指向它时 `Metal: … fps` 提示显示的是 **drawable 实际呈现**速率（不是解码或提交次数；静止桌面可以为 0）。确认缩放、全屏、切标签、重连、移动到另一块屏幕后，光标、标注和画面仍对齐。打开增强或音画同步应退回 Canvas，关闭后应恢复 Metal，静止桌面也要能切换。完全退出后用 `AIRHAND_DISABLE_METAL=1 /Applications/Airhand.app/Contents/MacOS/airhand` 启动同一版本，以相同设置对照。

## 调试 Windows 服务

先在已解锁的普通用户桌面测试两种窗口采集路径和终端助手（PowerShell，`client/src-tauri/`）。用当前用户的令牌启动实际的助手，不注册或停止服务。采集测试只使用测试自己的窗口，检查完全遮挡、同尺寸更新、调整大小、窗口身份不符和退出：

```powershell
node ../scripts/fetch-conpty.mjs
cargo test --lib bundled_conpty_forwards_tui_requests -- --ignored
cargo build --bin airhand
$env:AIRHAND_TEST_EXE = (Resolve-Path .\target\debug\airhand.exe).Path
cargo test --lib -- window_capture_ terminal_helper_runs_a_shell --ignored --test-threads=1
```

验证实际服务时，在为所有用户安装的被控端登录 Windows，打开两个测试窗口。连接远程应用，检查选择、切换、锁屏后重新选择和断开；`--agent` 应以 SYSTEM 运行，`--capture-window` 以登录用户运行，结束采集后退出。桌面连接仍应能显示锁屏。

调试构建在托盘进程里运行被控端，`npm run tauri dev` 不需要安装。要调试服务本身，可以装上安装程序，或者在管理员终端里直接注册某个构建：

```powershell
# client/src-tauri/
target\release\airhand.exe --install       # 注册服务，开启自动启动时启动服务（在程序旁生成 config.toml）
target\release\airhand.exe --stop          # 重新构建之前先停止服务和托盘：exe 正在使用
target\release\airhand.exe --uninstall     # 删除服务和开机启动项
```

服务和被控端的日志用 `OutputDebugString` 输出：以管理员身份运行 Sysinternals 的 DebugView，勾选 Capture → Capture Global Win32。要改日志级别，在 `HKLM\SYSTEM\CurrentControlSet\Services\Airhand` 下新建多字符串值 `Environment`，写入 `AIRHAND_LOG=debug`，然后重启服务。服务装着的时候，从别处启动的调试构建仍然在自己的进程里运行被控端（有自己的 `config.toml` 和控制码）。

验证 Windows 快速启动（#105）：在为所有用户安装的电脑上启用 Windows 快速启动，关闭 Airhand 的**开机自动启动**。分别在托盘仍运行和已选**退出 Airhand** 两种情况下，从开始菜单关机再开机（不是重启）。登录前、登录后都用已配对的设备尝试连接，应始终连不上；登录后 `Get-Service Airhand` 应显示 `Stopped`。手动打开 Airhand 后应能连接，锁屏不影响连接。再打开开机自动启动，关机再开机，登录前应可连接。

## 网页控制台

```bash
# 先构建界面，再在 web/ 里启动服务（默认连接 127.0.0.1:4433 的服务器，网页取自 ../client/dist），浏览器打开 http://localhost:8080
(cd client && npm run build)
cd web && cargo run
# 修改界面时：在 client/ 里 npm run dev，浏览器打开 http://localhost:1420（/ws 会转给 8080 端口上的 airhand-web）
```

`crates/airhand-link/src/console.rs` 开头写了控制台和控制端服务之间的 WebSocket 协议（桌面版和浏览器一样）。

## Linux / WSL

`bash client/scripts/linux-test.sh` 一次跑完上面所有测试（单元、X11 采集与输入注入、声音环回、端到端、前端）。X11 相关测试会开全屏窗口、注入键鼠，所以脚本自己开一个 Xvfb 虚拟屏幕，不影响当前桌面；没有 PulseAudio / PipeWire 时跳过声音测试。需要 `sudo apt install xvfb x11-apps`。

在登录的 Wayland 桌面上，从 `client/src-tauri/` 运行 `cargo test --lib wayland_capture -- --ignored --nocapture`，在系统提示里选一块屏并允许共享。测试打印门户授予的设备和实际首帧尺寸，不发送输入。启动本地中转服务器后，还可以在同一桌面运行 `cargo test --lib e2e_roundtrip -- --ignored --nocapture` 验证授权、编码和传输（Wayland 下跳过剪贴板检查）。用另一个控制端实测时，检查拒绝不会反复弹窗、缩放后鼠标位置准确、从系统停止共享后控制端断开。

`cargo test --lib portal_restore -- --ignored` 使用私有 `dbus-daemon` 和模拟门户检查授权参数及令牌轮换。`cargo test --lib wlr_headless -- --ignored` 需要 `sway` 和 `swaymsg`，在单独启动的无头桌面上检查双屏、缩放、仅观看、键鼠和布局变化，不操作当前桌面。

在 Windows 上可以用 WSL2（Ubuntu 24.04 测过，WSLg 自带 PulseAudio）：

```bash
# 先把仓库复制到 WSL 自己的磁盘上（在 /mnt/c、/mnt/d 下编译慢很多）
rsync -a --exclude target --exclude node_modules /mnt/<盘符>/<仓库路径>/airhand/ ~/airhand/
cd ~/airhand && bash client/scripts/linux-test.sh
```

- 控制台可以在 WSLg 里运行：`AIRHAND_DEV_CONTROLLER=1 npm run tauri dev`，窗口出现在 Windows 桌面上
- 运行被控端：`Xvfb :99 &`，然后 `XDG_SESSION_TYPE=x11 WAYLAND_DISPLAY= DISPLAY=:99 cargo run --example headless_host`（WSLg 自己的桌面是 Wayland）
- WSL2 默认是 NAT 网络：Windows 上的程序要通过 WSL 的 IP（`ip addr show eth0`）连 WSL 里的服务器，例如 `AIRHAND_SERVER=172.30.x.x:4433`

## 约定

### PR 标题

PR 用 squash 合并，PR 标题就是 main 上的提交标题，也是发布说明里的那一行。标题按 [Conventional Commits](https://www.conventionalcommits.org/zh-hans/) 的格式写（`.github/workflows/pr-title.yml` 会检查），尽量用英文。

```text
type(scope): subject

fix(macos): keep the picture sharp after closing the lid
feat(android): copy crash logs from settings
feat(android,ios): add a privacy mode switch
feat(proto)!: bump SIGNAL_VERSION to 11
ci: build all platforms when a tag is pushed
```

- **type**：`feat`（新功能）、`fix`（修复）、`perf`（性能）、`refactor`（重构）、`docs`、`test`、`build`、`ci`、`chore`、`style`、`revert`
- **scope**（可省略，多个用逗号隔开）：

  | scope | 范围 |
  |---|---|
  | `windows`、`macos`、`linux` | 只和这个系统有关的桌面端代码（被控端或控制端） |
  | `android`、`ios` | Android / iOS 应用 |
  | `client` | 桌面客户端整体（`client/`）：界面、控制台、跨平台的被控端和控制端代码 |
  | `web` | 网页控制台服务（`web/`） |
  | `server` | 中转服务器（`server/`） |
  | `proto`、`link`、`mobile` | `crates/airhand-proto`、`crates/airhand-link`、`crates/airhand-mobile` |
  | `clipboard`、`privacy`、`audio`、`video`、`input`、`update` | 跨平台的功能：剪贴板和复制文件、防窥模式、声音和麦克风、采集 / 编码 / 显示、键盘 / 鼠标 / 触控、自动更新 |
  | `deps` | 依赖更新 |

- **subject**：写用户能感觉到的变化，而不是怎么改的；用祈使句，除了以名称开头（`fix(windows): HDR capture …`）都用小写开头，结尾不加句号
- **不兼容的改动**（比如升级协议版本，旧版本连不上）在冒号前加 `!`
- 合并别人的 PR 时，可以在点 *Squash and merge* 之前先改标题；改了标题检查会重新运行

### 协议版本

有两个版本号（`crates/airhand-proto/src/lib.rs`），分别精确校验，不做版本区间或协议能力位协商：

- `SIGNAL_VERSION`（10）：客户端和中转交换 `ClientHello` / `ServerHello`，各报一个版本。不同就不处理后续请求。
- `SESSION_VERSION`（1）：被控端和控制端在端到端握手里校验，中转不看。不匹配就不建立会话。

v10 开发阶段可以调整线上格式，不保留旧客户端分支。测试或部署时，请从同一版源码更新中转、桌面、Android 和网页服务，不要混用早期 v10 构建。编解码约定见[协议的演进](architecture.zh-CN.md#协议的演进)。

中转延迟基准（本机回环，真实 QUIC，不包含编解码）：

```bash
cargo test --release -p airhand-server relay_video_bench -- --ignored --nocapture
```

### 一份协议，四份实现

`crates/airhand-proto/tests/v10.rs` 固定当前 v10 的握手、流头、控制消息和媒体包头的线上字节。

Rust、控制台（TypeScript）、Android（Kotlin）和 iOS（Swift）用同一套格式：媒体包（`crates/airhand-proto/src/media.rs`）、输入事件、界面命令、连接选项（`airhand_link::controller::Command`、`ConnectOptions`）。界面和 Rust 之间的 JSON 全都是 camelCase：字段名、枚举值（`"h264"`、`"android"`、`"quickSettings"`），带字段的联合类型用一个字段标明是哪一种（命令 `cmd`、事件和输入 `type`、问题和提示 `kind`）。`crates/airhand-link/tests/protocol.json` 是 Rust 测试生成的样例；`npm test`（`tests/protocol.test.ts`）、`./gradlew testDebugUnitTest`（`ProtocolTest`）和 iOS 的 `xcodebuild test`（`ios/Tests/ProtocolTests.swift`）用同一个文件检查各自的解析和拼装。改了格式之后用 `AIRHAND_UPDATE_FIXTURES=1 cargo test -p airhand-link --test protocol` 重新生成，再让另外三边的测试通过。

`client/tests/protocol-contract.ts` 由同一 Rust 测试生成字面量，并用 `satisfies` 和正式的 TypeScript 类型检查每个字段；`npm test` 会先运行 `tsc`。它不能替换成 `JSON.parse()` 后的类型标注，因为 `any` 会绕过检查。

### 消息是类型，不是文字

凡是经过网络、或者从 Rust 端传给界面、可能显示给用户的内容，都是枚举（`ConnectError`、`Notice`、`ByeReason`、`Problem` 等），由界面按用户的语言变成文字：

- 控制台的文案在 `client/src/locales/zh.ts`（全部词条以它为准）和 `en.ts`
- 托盘的文案用 `tray.rs` 里的 `tr!`（`client/src-tauri/src/tray.rs`）
- 某个 Rust 的 `Problem` / `NoticeView` 在任一语言里没有文案时，`npm test` 会失败
- Android 的文案在 `android/app/src/main/res/values/strings.xml`（英文，默认）和 `values-zh/strings.xml`，类型和文案的对应关系在 `Messages.kt`。Rust 的 `Problem` / `NoticeView` 在 Android 上没有文案、带 `detail` 的文案没有显示它、或者两种语言的词条和参数不一致时，`./gradlew testDebugUnitTest` 会失败（`MessagesTest`）
- 日志和内部错误一律用英文

### 图标

源文件是 `assets/icon.svg`。修改后在 `client/` 下运行 `npx tauri icon ../assets/icon.svg -o src-tauri/icons`，然后把 `src-tauri/icons/32x32.png` 复制为 `src-tauri/icons/tray.png`。
