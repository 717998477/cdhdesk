<p align="center"><img src="assets/icon.svg" width="96" alt="Airhand"></p>

<h1 align="center">Airhand</h1>

<p align="center"><b>High-performance, low-latency remote desktop</b><br>QUIC transport · hardware encoding and decoding · up to 120 fps<br>Windows · macOS · Linux · Android · iOS · browser</p>

<p align="center"><b>English</b> · <a href="README.zh-CN.md">简体中文</a></p>

---

Airhand is a **high-performance, low-latency** remote desktop: the screen is encoded on the GPU (AV1 / HEVC / H.264) at up to 120 fps and sent over QUIC; when the network slows down it skips to the latest frame instead of letting lag pile up; and the mouse pointer is drawn locally, so it moves without delay.

The same program is both the **host** (the device being controlled) and the **controller** (the device you control it from). The two sides meet through a **relay server** that you deploy yourself. It's small, and Docker Compose deploys it with one command. Enter the other side's 6-digit **control code** to connect.

> [!NOTE]
> **Work in progress.** Build the relay, clients and web service from the same v10 revision; earlier builds cannot be mixed. Video uses one QUIC stream per frame. [Protocol versions](docs/development.md#protocol-versions)

## Performance

Every stage from capture to display is built for low latency:

- **Hardware encoding and decoding**: the host encodes on the GPU (Windows Media Foundation NVENC / Quick Sync / AMF, macOS VideoToolbox, Linux GStreamer VA-API / NVENC, Android MediaCodec) in low-latency mode without B-frames; the controller decodes on the GPU (WebCodecs / MediaCodec). Measured with a 4K screen streamed at 1080p, hardware AV1 encoding takes about 7 ms per frame (RTX graphics card)
- **The best format**: AV1 > HEVC > H.264, automatically picking the most efficient format both sides support; scaling and color conversion use SIMD, and all buffers are reused
- **[RIV Hybrid](https://github.com/sqlpxc/riv)**: select RIV in the desktop or web console for a Windows or Linux host. It favors lossless desktop updates and can encode a moving window separately in AV1, HEVC or H.264, keeping nearby text sharp
- **No lag build-up**: the host limits the bytes in flight (≈ bitrate × (RTT + 50 ms)) and skips to the latest frame on a slow network; the bitrate follows the measured queueing delay and bandwidth on every acknowledgement, backing off within a few hundred milliseconds and recovering gradually
- **Direct path**: bidirectional hole punching and IPv4 / IPv6 mapping discovery. Choose Automatic, Prefer direct or Relay only. Click Direct / Relayed for path latency and selection details. If the direct path drops, the relay takes over
- **QUIC + BBR**: BBR congestion control is steadier than Cubic on lossy networks such as Wi-Fi or long-distance links; control messages, audio and video are queued separately, so mouse input and pings never wait behind a large frame; the relay only forwards bytes and never parses the video
- **Loss doesn't stall the picture**: each frame travels on its own QUIC stream, so a lost packet only holds up that frame. A frame that keeps not arriving is abandoned (no more retransmitting stale data) and the encoder continues from a long-term reference frame the controller already has (reference invalidation) instead of sending a large keyframe (Windows H.264, NVIDIA AV1; other encoders send a keyframe)
- **Decode and show**: the decoder runs in low-latency mode, and each frame is drawn to a desynchronized canvas as soon as it's decoded, without waiting for vsync
- **Local pointer**: the remote cursor's shape is mirrored locally, and moving it happens locally
- **Low bandwidth**: no frames are sent while the screen is still, so an idle desktop uses almost nothing; sessions that aren't on screen drop to 5 fps

See [How it works → Video](docs/architecture.md#video) for details.

## Features

- **Windows system service**: the lock screen, the sign-in screen and UAC prompts can be seen and controlled, and the computer can be reached after boot, before anyone signs in
- **Works with the monitor off** (Windows): when the host's monitor is switched off (or there's none), a virtual display fills in automatically; while a controller is connected the screen doesn't turn off and the computer doesn't sleep. On a Mac the same goes for a closed laptop lid (on a power adapter) or a Mac mini with no display
- **Smooth on a Mac's Wi-Fi** (macOS): AirDrop's Wi-Fi peer-to-peer link (AWDL) keeps borrowing a Mac's wireless card, which makes remote control over Wi-Fi stutter now and then. The controller says so when it happens, and an option in the menu pauses AWDL while a remote session runs on Wi-Fi (as host or controller) and resumes it afterwards
- **[Wireless second display](docs/usage.md#wireless-second-display)** (Windows, macOS): drag windows onto a phone, tablet or another computer while continuing to use the main screen. This extends the desktop rather than mirroring it
- **[Privacy mode](docs/usage.md#privacy-mode)** (Windows, macOS): hides the desktop locally and by default blocks the host keyboard and mouse until you disconnect, optionally locking the screen first. Windows 10 2004 and later default to a privacy screen that preserves your monitor layout and supports a custom image. Physical display isolation is also available
- **Fixed control codes**: they survive restarts, upgrades and even server restarts until you change them yourself
- **One window for both directions**: the home page keeps the connection form alongside this computer's control code, pairing code and active controllers; light and dark appearance (or follow the system). Browser-style tabs control several computers at once, plus a multi-screen overview to watch them all. Computers you've connected to are saved and reconnect with one click; if one is offline, it connects as soon as it comes back
- **Web console**: the controller can also run in Docker and be used from a browser, with nothing to install on the computer you control from
- **View only**: switch before or during a session to watch and listen without sending input or syncing the clipboard. Hosts can also enforce view-only access. [Details](docs/usage.md#controller)
- **Remote app**: choose an open window on a Windows host and control it in its own local window from the desktop or web console, without streaming the desktop. [Details](docs/usage.md#remote-app)
- **Remote terminal**: when you only want to run command-line programs such as `claude`, `codex` or `pi` on the other computer, open just a terminal there instead of the screen (Windows / macOS / Linux hosts, running as the signed-in user), from the desktop app or from a phone (Android / iOS): next to no bandwidth, and after a dropped connection you get the same terminal back with its programs still running. [Details](docs/usage.md#remote-terminal)
- **Android**: control computers and phones from a phone as a trackpad or touchscreen, or share your own screen to get help (a device needs the pairing code shown on the phone the first time, and you're notified whenever one connects); watch on a TV with the remote
- **iPhone / iPad**: the same remote control as on Android (trackpad / touch gestures, keyboard, mouse with pointer lock on iPad, game controls), or share the screen through the system screen broadcast (view only: iOS doesn't let apps be controlled)
- **Audio**: the host's system audio plays on the controller (Opus + adaptive jitter buffer), with optional A/V sync for watching videos. The other way, the controller can send its microphone to meeting apps and voice typing on Windows, macOS 14.2+ and Linux (PipeWire) hosts, where it's the recording device **Airhand Microphone**: on Windows a virtual USB microphone plugged through [airhand-dock](https://github.com/sqlpxc/airhand-dock) and usbip-win2, like gamepads. [Details](docs/usage.md#microphone)
- **USB video**: choose **Airhand Screen** in local OBS to capture the remote desktop, or forward your webcam to the host as **Airhand Camera**. Independent switches; no OBS plugin needed. [Details](docs/usage.md#usb-video)
- **USB keyboard and mouse** (Windows): hosts with usbip-win2 use [airhand-dock](https://github.com/sqlpxc/airhand-dock) to plug in a virtual USB keyboard and mouse. Ordinary remote control still works without the driver. [Details](docs/usage.md#windows-installation)
- **Gamepads**: gamepads on the controller (desktop and web consoles, Android phones and TVs, iPhone / iPad) are plugged into Windows and Linux hosts as wired Xbox 360 controllers through [airhand-dock](https://github.com/sqlpxc/airhand-dock), so every game sees a real gamepad, and games make your gamepad vibrate. Game keys on phones can be an on-screen gamepad too. Windows hosts need the [usbip-win2](https://github.com/vadimgrn/usbip-win2) driver, which the Airhand installer includes and offers to install. [Details](docs/usage.md#gamepads)
- **Handy tools**: two-way clipboard sync (text, images between desktop apps, plus files and folders sent when you paste), typing the clipboard as keystrokes, system shortcuts (Win, Alt+Tab, Ctrl+Shift+Esc…), multiple monitors (switch between them, show and control several at once, or give each its own window to put on your own screens in full screen), keyboard lock in fullscreen (also in a window on the Windows desktop app), quality presets
- **Secure by default**: sessions are end-to-end encrypted, so the relay server can't see the screen or keystrokes; the first connection needs the pairing code shown on the other computer's Airhand home page (it never goes through the server), and its identity is recognized afterwards; TLS 1.3 with certificate pinning, brute-force protection for control codes; the host always sees who is connected and can disconnect them with one click
- **Leaves nothing behind**: when the window is closed the host is just a tray icon and doesn't keep a WebView running; settings are in `config.toml` (the main window size, floating toolbar preferences, Home wallpaper and optional privacy image are stored separately), other runtime files are deleted on exit, and nothing is left after [uninstalling](docs/usage.md#uninstalling) (Windows has an uninstaller, where you choose whether the virtual display driver goes too; macOS has "Uninstall Airhand…" in Settings → About, Linux takes two commands)
- **Automatic updates**: released builds check GitHub Releases for new versions, on the stable (default) or pre-release channel; computers download, verify and install them with one click (Windows, macOS, Linux), Android hands them to the system installer, iOS opens the download page. [Details](docs/usage.md#updates)
- **English and Chinese**: follows the system language; notices from the other computer and the server also appear in **your** language

## Platforms

| Platform | Host | Controller | Notes |
|---|:-:|:-:|---|
| Windows 10 / 11 | ✅ | ✅ | Installed; for all users the host runs as a system service |
| macOS 13+ | ✅ | ✅ | The host needs the Screen & System Audio Recording and Accessibility permissions |
| Linux | ✅ | ✅ | X11 and [Wayland](docs/usage.md#host-default) (asks each time by default, optional saved portal approvals or native wlr); GStreamer VA-API / NVENC with OpenH264 fallback |
| Android 7+ phones / tablets | ✅ | ✅ | Can only be watched until the accessibility service is turned on; the controller connects to one device at a time |
| Android TV / Google TV | — | View only | Operated entirely with the remote |
| iOS / iPadOS 17+ | View only | ✅ | Sharing uses the system screen broadcast; iOS doesn't allow controlling the device |
| Browser (web console) | — | ✅ | Chrome / Edge, Safari 16.4+, Firefox 130+ |

See [Known limitations](docs/limitations.md) for platform-specific caveats.

## How it works

```mermaid
flowchart LR
    host["Host<br>Windows / macOS / Linux / Android / iOS"]
    relay["Relay server<br>airhand-server (Docker)"]
    ctrl["Controller<br>desktop console / web console / Android / iOS"]
    host <-->|"QUIC · UDP 4433"| relay
    relay <-->|"QUIC · UDP 4433"| ctrl
    host -. "direct (when possible)" .- ctrl
```

The host connects to the relay server and gets a 6-digit control code; the controller uses that code to find it. The server only registers codes, pairs sessions and forwards bytes; sessions are end-to-end encrypted, so it can't see their content. Both the host and the controller connect out to the server, so neither needs an open port or a public IP. Once a session starts, the two ends also try to punch a direct path. If it works and its latency is comparable to or lower than the relay's, video and audio bypass the server. See [How it works](docs/architecture.md) for details.

## Quick start

You need:

- A machine both sides can reach, with Docker and **UDP 4433** open
- Rust, Node.js 22.18+ and CMake to build the client (per-platform requirements in [Building](docs/building.md#requirements))

### 1. Deploy the relay server

```bash
git clone https://github.com/sqlpxc/airhand.git
cd airhand
docker compose up -d
docker compose logs airhand | grep fingerprint   # note the certificate's SHA-256 fingerprint
```

The certificate and the control-code database live in `data/`. **Keep that directory**: with a new certificate, clients you've already built can no longer connect. Server settings are in [Deployment](docs/deploy.md#relay-server).

### 2. Build the client

Compile in the server address and the fingerprint from step 1.

Windows (PowerShell):

```powershell
cd client
npm install
$env:AIRHAND_SERVER    = "relay.example.com:4433"
$env:AIRHAND_SERVER_FP = "<fingerprint from step 1>"
npm run tauri build
```

macOS / Linux:

```bash
cd client
npm install
export AIRHAND_SERVER=relay.example.com:4433
export AIRHAND_SERVER_FP=<fingerprint from step 1>
npm run tauri build
```

The packages are under `client/src-tauri/target/release/bundle/`:

| System | Package |
|---|---|
| Windows | `nsis/Airhand_<version>_x64-setup.exe` |
| macOS | `macos/Airhand.app`, `dmg/Airhand_<version>_<arch>.dmg` |
| Linux | `deb/Airhand_<version>_amd64.deb` |

The server address and fingerprint can also be changed later in the app (Settings → Server; it takes effect right away) or in [`config.toml`](docs/usage.md#configuration-file). For the Android APK, see [Building → Android](docs/building.md#android-apk).

### 3. Connect

1. Install Airhand on both computers (on Windows run the installer: installing for all users needs administrator rights, installing just for yourself doesn't but can't control the lock screen and UAC prompts; on macOS grant the permissions it asks for the first time)
2. On the computer **to be controlled**, open Airhand: its 6-digit **control code** is on the home page (also on the first line of the tray menu)
3. On **your** computer, open Airhand and enter that code under "Connect to another device" on the home page (this computer can still be controlled meanwhile). The first time you connect to that computer, also enter the 6-digit **pairing code** shown under its control code; after that it isn't needed

The full guide is in [Usage](docs/usage.md).

### Without installing a client: the web console

Start the web console on any machine with Docker and use it from a browser:

```bash
cd web
AIRHAND_SERVER=relay.example.com:4433 AIRHAND_SERVER_FP=<fingerprint> docker compose up -d
```

Open `http://localhost:8080` on that machine, or `https://<its address>:8080` from other computers. For the access password, the HTTPS certificate and reverse proxies, see [Deployment → Web console](docs/deploy.md#web-console-docker).

## Documentation

| Document | Contents |
|---|---|
| [Usage](docs/usage.md) | Host, Windows installation, configuration file, uninstalling, console, quality, language |
| [Deployment](docs/deploy.md) | Relay server settings, web console, reverse proxies |
| [Android](docs/android.md) | Controlling from a phone, sharing the phone, gestures, TVs |
| [iOS](docs/ios.md) | iPhone / iPad: controlling, sharing the screen, building the IPA |
| [Building](docs/building.md) | Per-platform requirements and packages, signing, APK |
| [How it works](docs/architecture.md) | Architecture, source layout, Windows service, video and audio pipelines, A/V sync, files on disk |
| [Security](docs/security.md) | Encryption and pinning, brute-force protection, control codes and resume tokens |
| [Known limitations](docs/limitations.md) | Known issues by platform |
| [Development](docs/development.md) | Tests, debugging tools, project conventions |

## Security notes

- Everything runs over TLS 1.3 (QUIC), and clients verify the server by its certificate fingerprint. A client built without a fingerprint remembers the server's certificate on its first connection and refuses a different one later, so only that first connection is unprotected; pin the fingerprint for releases
- **End-to-end encryption**: the picture, sound, keyboard and mouse input and the clipboard are encrypted between the host and the controller, so the relay server can neither read nor alter them; it only knows who connected to whom, when, and how much traffic flowed. The web console is where end-to-end encryption ends, so the machine running it can see the picture
- **Control code + pairing code**: the server knows every control code, so the first connection also needs the pairing code shown in the host's Airhand window (it never goes through the server, and pairing pauses after 5 wrong codes); the host then remembers that controller. The Windows host runs as SYSTEM, so whoever can connect controls the computer with administrator rights; the host's Airhand home page always shows who is connected and lets you disconnect them or change the control code or pairing code (the tray menu also shows when someone is connected)

See [Security](docs/security.md) for details.

## Contributing

| Directory | Contents |
|---|---|
| `crates/` | The protocol (`airhand-proto`), the client-to-relay link (`airhand-link`) and the phone core shared by Android and iOS (`airhand-mobile`) |
| `server/` | Relay server |
| `web/` | Web console service |
| `client/` | Desktop client: Tauri (Rust) + React UI, which the web console uses too |
| `android/` | Android app (Kotlin + Jetpack Compose) and its JNI wrapper of the phone core |
| `ios/` | iOS / iPadOS app (SwiftUI + UIKit), screen broadcast extension and the C ABI wrapper of the phone core |

How to run the tests, the debugging tools and the project conventions (PR titles, protocol versions, UI strings…) are in [Development](docs/development.md).

## License

[MIT](LICENSE)
