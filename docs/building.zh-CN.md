# 构建

[← 返回 README](../README.zh-CN.md) · [English](building.md)

客户端会把**中转服务器的地址和证书指纹**编译进去作为默认值，所以请先[部署中转服务器](deploy.zh-CN.md#中转服务器)，记下证书指纹。

## 桌面客户端

### 依赖

| 系统 | 需要 |
|---|---|
| 所有系统 | 较新的 stable Rust（edition 2024）、Node.js 22.18+、CMake（编译 libopus，在 Windows 和 Linux 上还编译 libaom） |
| Windows | Windows 10/11。编译 libaom 需 Perl（可用 Git for Windows 自带的），推荐安装 NASM 加速软件编码。WebView2 一般是系统自带的，没有时安装程序会自动下载安装 |
| macOS | macOS 13 及以上，Xcode 命令行工具（需 macOS 14.2 或更新的 SDK 来编译麦克风转发，`xcode-select --install`）；CMake 可以用 `brew install cmake` 安装 |
| Linux | Tauri 的依赖、PulseAudio / PipeWire / GStreamer 开发库，以及硬编与控制台解码视频用的 GStreamer 插件（见下） |

Debian / Ubuntu：

```bash
sudo apt install build-essential cmake perl nasm pkg-config libssl-dev libwebkit2gtk-4.1-dev \
  libayatana-appindicator3-dev librsvg2-dev libxdo-dev libxkbcommon-dev libpulse-dev libpipewire-0.3-dev \
  libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev \
  gstreamer1.0-plugins-base gstreamer1.0-plugins-good gstreamer1.0-plugins-bad gstreamer1.0-libav
```

Wayland 被控端走桌面门户时还需要 `sudo apt install pipewire gstreamer1.0-pipewire xdg-desktop-portal`，以及与桌面匹配的门户后端（如 `xdg-desktop-portal-gnome` 或 `xdg-desktop-portal-kde`）。装了 `gstreamer1.0-tools` 后可用 `gst-inspect-1.0 pipewiresrc` 检查采集插件。X11 和原生 wlr 采集不需要这个插件。原生键盘使用 `libxkbcommon0` 和 `xkb-data`。

### 服务器地址和证书指纹

构建时用环境变量 `AIRHAND_SERVER` 和 `AIRHAND_SERVER_FP` 设置，也可以直接修改 `client/src-tauri/src/config.rs` 里的默认值：

- 不设置 `AIRHAND_SERVER` 时连接 `127.0.0.1:4433`
- 指纹的格式不对（不是 64 位十六进制，允许用 `:` 或空格分隔）时构建会直接报错
- 它们只是默认值，装好之后 `config.toml` 里的 `server`、`server_fp` 优先（也可以在控制台里点服务器状态修改，见[配置文件](usage.zh-CN.md#配置文件)）。那里的 `server_fp` 写错了会拒绝所有连接，而不是不校验

> [!NOTE]
> `AIRHAND_SERVER_FP` 留空时，客户端第一次连上服务器时记住它的证书（`config.toml` 里的 `[server_trust]`），之后证书变了就拒绝连接（首次连接时信任，控制台的服务器详情里显示“首次连接时信任”）。只有第一次连接防不了中间人，正式发布时请固定指纹。服务器有意换了证书时，在控制台的服务器详情里填上新证书的指纹，或者删掉 `config.toml` 里的 `[server_trust]`。

### 自动更新

客户端从哪个 GitHub 仓库的 Releases 检查[更新](usage.zh-CN.md#自动更新)，由构建时的环境变量 `AIRHAND_UPDATE_REPO`（`owner/repo`）决定，桌面版、Android、iOS 都一样。发布流程（`.github/workflows/release.yml`）把它设成仓库自己，所以发布的客户端从 [sqlpxc/airhand](https://github.com/sqlpxc/airhand/releases) 更新（在 fork 里运行就是 fork 自己的发布）。

不设置时不检查更新，也没有更新的选项：发布的安装包里编译进去的是发布者的中转服务器，自己部署了服务器、自己构建的客户端如果从官方发布更新，就连到别人的服务器上去了。要给自己的构建发布更新，在 fork 里运行发布流程（推一个 tag）就行；客户端按 `Airhand_<版本>_<平台>` 的文件名找安装包（见 release.yml 开头）。格式不对时桌面版、Android 的构建直接报错（iOS 当作没有设置）。Android 的更新要一直用同一个密钥签名，否则系统装不上。

#### 给桌面和 Android 启用更新加速

在仓库根目录生成一对**专用于更新清单**的 P-256 密钥（每个发布者只做一次）。以下命令把私钥写在仓库外，已有文件不会覆盖；标准输出只有公钥：

```sh
node .github/scripts/sign-update.mjs keygen ../airhand-update-private.pem
```

在 GitHub 仓库的 **Settings → Secrets and variables → Actions** 配置：

1. **Variable** `AIRHAND_UPDATE_PUBLIC_KEY`：命令输出的一行 Base64 公钥（SPKI）。桌面和 Android 构建把它编进客户端；本地构建可用同名环境变量。
2. **Secret** `AIRHAND_UPDATE_PRIVATE_KEY`：上面生成的整个 PEM 文件内容（包含首尾标记和换行），只供发布任务签名。妥善离线备份，不提交、不放进构建参数；它和 Android 的 APK 签名密钥、中转服务器证书无关。

发布流程在上传前生成 `Airhand-update.json`，用 ECDSA P-256 / SHA-256 签名 `payload` 的 UTF-8 原文（仓库、版本、预发布标记、各安装包名、大小和 SHA-256）。客户端只用 API 发现候选版本，验证清单后才提示可更新。无论是否走加速，清单缺失或验签失败都不回退到 GitHub 的摘要。

两项都不配仍可发布，但只支持直连，不显示加速选项；只配了一项或密钥不匹配会阻止发布。首次启用要先通过直连或可信渠道安装内置公钥的版本。以后每次发版都要沿用同一对密钥；更换或丢失私钥后，已发布客户端将无法验证后续更新。旧客户端仍可直连，iOS 不受影响。

### 构建

Windows（PowerShell）：

```powershell
cd client
npm install
$env:AIRHAND_SERVER    = "relay.example.com:4433"
$env:AIRHAND_SERVER_FP = "<服务器证书指纹>"
npm run tauri build
```

macOS / Linux：

```bash
cd client
npm install
export AIRHAND_SERVER=relay.example.com:4433
export AIRHAND_SERVER_FP=<服务器证书指纹>
npm run tauri build
```

生成的文件都在 `client/src-tauri/target/release/` 下：

| 系统 | 文件 |
|---|---|
| Windows | `bundle/nsis/Airhand_<版本>_x64-setup.exe`：安装程序 |
| macOS | `bundle/macos/Airhand.app`（约 8 MB）、`bundle/dmg/Airhand_<版本>_<架构>.dmg` |
| Linux | `airhand`（单个文件，约 10 MB）、`bundle/deb/Airhand_<版本>_amd64.deb`（会自动装上托盘、声音、GStreamer 依赖） |

### RIV

桌面版默认包含 [RIV](https://github.com/sqlpxc/riv)，不需要额外的编译参数或 Wasm 工具链。桌面控制端用原生 Rust 解无损层；Windows / Linux 被控端支持 RIV 编码，Windows x64 还包含 `riv-gpu`，可用 NVIDIA D3D11 / NVENC 加速。连接后在**画质与带宽 → 编码格式**里选 **RIV**。自动选码优先使用 AV1、HEVC 或 H.264；都不可用时可选双方支持的 RIV，视频能力为空时只传无损桌面。

网页控制台的 `npm run dev`、`npm run build`、`npm test` 和 Docker 构建会自动准备 `riv_web.wasm`。构建时会核对 `src-tauri/Cargo.lock` 中的 RIV 修订，下载对应的 GitHub 发布包，分别校验压缩包和解码器的 SHA-256。浏览器从网页控制台加载解码器，不访问 GitHub。离线开发前可在 `client/` 运行 `npm run riv:web` 预先缓存。

升级 RIV 时，一起更新 `client/src-tauri/Cargo.toml` 里的两个 Git 标签、Cargo 锁文件以及 `client/scripts/build-riv-web.mjs` 里的版本、提交和校验值。

要与本地 RIV 联调，把两仓库放在同一父目录，在 `client/.cargo/config.toml`（不提交）中覆盖 Git 依赖。从 `client/` 或其子目录运行 Cargo，才能读到这份配置：

```toml
[patch."https://github.com/sqlpxc/riv"]
riv-hybrid = { path = "../../riv/hybrid" }
riv-gpu = { path = "../../riv/gpu" }
```

执行 `cargo check --manifest-path src-tauri/Cargo.toml` 更新锁文件。使用本地覆盖时，网页构建和前端测试改从本地源码编译 `riv-web`，需先执行 `rustup target add wasm32-unknown-unknown`。提交或构建 Docker 镜像前，移除覆盖并再执行一次上述 Cargo 命令，确认锁文件恢复为 Git 版本。

用 `cargo test --manifest-path src-tauri/Cargo.toml --lib ::riv` 测原生路径，`npm test` 测浏览器解码。支持 AV1、HEVC 和 H.264 NVENC 的 Windows x64 机器可单独跑硬件测试：`cargo test --manifest-path src-tauri/Cargo.toml --lib host::encoder::riv::gpu::tests -- --ignored --test-threads=1`。实际连接时看画质面板的编码器名称，`D3D11 + NVENC` 后面是协商的视频格式，`OpenH264` 表示软件路径。双显卡电脑以采集显示器所在的显卡为准。

### Windows 说明

- 安装程序可以为所有用户安装并注册系统服务，也可以仅为当前用户安装（见 [Windows 安装版](usage.zh-CN.md#windows-安装版)），附加步骤在 `client/src-tauri/windows/hooks.nsh`
- 远程终端随包使用微软的 [ConPTY](https://www.nuget.org/packages/Microsoft.Windows.Console.ConPTY/)（MIT）。`tauri dev` 和 `tauri build` 在编译前运行 `client/scripts/fetch-conpty.mjs`，用 Windows 自带的 `tar.exe` 提取到 `client/src-tauri/windows/conpty/`。版本、包和各文件的 SHA-256 固定在 `windows/conpty.json`，打包前再次核对，校验失败会停止构建。首次下载后可离线复用，不提交二进制文件。直接用 Cargo 开发时，先在 `client/` 运行 `node scripts/fetch-conpty.mjs`；缺少这些文件时程序会回退到系统 ConPTY
- 虚拟显示器驱动（MttVDD，见[虚拟显示器](usage.zh-CN.md#虚拟显示器)）在 `client/src-tauri/windows/vdd/` 里，打包时放进安装目录的 `vdd\`（`tauri.windows.conf.json` 的 `resources`）。这几个文件原样取自它的发布包、带着签名，不要改；更新方法见那里的 `README.md`
- 手柄驱动 usbip-win2（见[手柄](usage.zh-CN.md#手柄)）是把它自己的安装程序（约 25 MB）打进安装包，不放在仓库里：打包之前 `tauri build` 会运行 `client/scripts/fetch-usbip-win2.mjs`（`tauri.windows.conf.json` 的 `beforeBundleCommand`），把固定版本下载到 `client/src-tauri/windows/usbip/`、核对 SHA-256（只下一次，之后的构建接着用）。下载不了时 CI 报错；本机构建只警告，打出来的安装包不带 usbip-win2（安装时也就不问）。更新方法见那里的 `README.md`
- `npm run tauri build -- --no-bundle` 只生成 `airhand.exe`，但发布版没有安装时不能运行
- C 运行时是静态链接的，不需要装 VC++ 运行库
- Media Foundation 是延迟加载的，Windows N 版（没装媒体功能包）也能运行，会改用软件编码

### macOS 说明

- 只要 .app 时用 `npm run tauri build -- --bundles app`；构建的是本机的架构（Apple 芯片是 arm64）
- 程序只做了临时签名（ad-hoc），没有经过 Apple 公证：下载或隔空投送到别的 Mac 上会打不开（提示“已损坏”或“无法验证”，在访达里右键 → 打开也没用），要先执行一次 `xattr -dr com.apple.quarantine /Applications/Airhand.app`
- 系统按签名记住授予的权限，而临时签名每次构建都会变：重新构建后要在“系统设置 → 隐私与安全性”里把 Airhand 删掉再重新授权。长期使用的话，在 `client/src-tauri/tauri.macos.conf.json` 里把 `signingIdentity` 换成自己的开发者证书
- 打包时默认开启 Hardened Runtime，权利（entitlements）写在 `client/src-tauri/Entitlements.plist` 里。少了 `com.apple.security.device.audio-input` 的话，系统会直接拒绝麦克风，也不弹授权框

## Android（APK）

需要：JDK 17 及以上（Android Studio 自带的就行）、Android SDK（Platform 36.1）和 NDK 27、Rust 的 Android 目标、[cargo-ndk](https://github.com/bbqsrc/cargo-ndk)：

```bash
# Android SDK 里的 sdkmanager（或者在 Android Studio 的 SDK Manager 里勾选）
sdkmanager "platforms;android-36.1" "build-tools;36.0.0" "ndk;27.2.12479018"
rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android
cargo install cargo-ndk
```

在 `android/` 里构建。Gradle 会用 cargo-ndk 编译 `android/native` 里的 Rust 核心（包括原生终端模拟器），无需安装桌面客户端的依赖。服务器地址和指纹和桌面版一样是编译进去的默认值，装好后可以在应用的“设置”里改。

Windows（PowerShell）：

```powershell
cd android
# 告诉 Gradle Android SDK 在哪里（或者设置环境变量 ANDROID_HOME）
"sdk.dir=C\:/Users/<你>/AppData/Local/Android/Sdk" | Out-File -Encoding ascii local.properties
$env:AIRHAND_SERVER    = "relay.example.com:4433"
$env:AIRHAND_SERVER_FP = "<服务器证书指纹>"
./gradlew assembleRelease
```

macOS / Linux：

```bash
cd android
export ANDROID_HOME=~/Library/Android/sdk   # Linux 上一般是 ~/Android/Sdk
export AIRHAND_SERVER=relay.example.com:4433
export AIRHAND_SERVER_FP=<服务器证书指纹>
./gradlew assembleRelease
```

生成 `android/app/build/outputs/apk/release/Airhand-<版本>-release.apk`（约 12 MB，含 arm64-v8a / armeabi-v7a / x86_64）。

- 一个 APK 同时支持手机和电视（Android 7.0 及以上）；只要某一种 CPU 时用 `-Pairhand.abis=arm64-v8a` 可以编得更快、更小
- **签名**：设置了 `AIRHAND_KEYSTORE`（以及 `AIRHAND_KEYSTORE_PASSWORD`、`AIRHAND_KEY_ALIAS`、`AIRHAND_KEY_PASSWORD`）就用你的密钥签名；没设置时用本机的调试密钥签名，生成的 APK 也能直接安装。要发给别人长期使用（覆盖安装升级），请始终用同一个自己的密钥
- `./gradlew assembleDebug` 生成调试版（包名 `app.airhand.android.debug`，可以和正式版同时安装）
- 指纹写错了构建会直接报错（规则和桌面版相同）
