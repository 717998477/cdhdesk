# Building

[← Back to README](../README.md) · [简体中文](building.zh-CN.md)

The clients have the **relay server's address and certificate fingerprint** compiled in as defaults, so [deploy the relay server](deploy.md#relay-server) first and note its certificate fingerprint.

## Desktop client

### Requirements

| System | Needs |
|---|---|
| All | A recent stable Rust (edition 2024), Node.js 22.18+, CMake (to build libopus and, on Windows and Linux, libaom) |
| Windows | Windows 10/11. Building libaom requires Perl (included with Git for Windows). NASM is recommended for faster software encoding. WebView2 usually ships with the OS; if it's missing the installer downloads and installs it |
| macOS | macOS 13 or later and the Xcode Command Line Tools with a macOS 14.2+ SDK for microphone forwarding (`xcode-select --install`); CMake can come from `brew install cmake` |
| Linux | Tauri's dependencies, the PulseAudio, PipeWire, and GStreamer development files, and the GStreamer plugins used for hardware encoding and console decoding (see below) |

Debian / Ubuntu:

```bash
sudo apt install build-essential cmake perl nasm pkg-config libssl-dev libwebkit2gtk-4.1-dev \
  libayatana-appindicator3-dev librsvg2-dev libxdo-dev libxkbcommon-dev libpulse-dev libpipewire-0.3-dev \
  libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev \
  gstreamer1.0-plugins-base gstreamer1.0-plugins-good gstreamer1.0-plugins-bad gstreamer1.0-libav
```

Wayland hosts using the desktop portal also need `sudo apt install pipewire gstreamer1.0-pipewire xdg-desktop-portal` at runtime, plus the portal backend for your desktop (e.g. `xdg-desktop-portal-gnome` or `xdg-desktop-portal-kde`). Check `gst-inspect-1.0 pipewiresrc` with `gstreamer1.0-tools` installed. X11 and native wlr capture do not need this plugin. Native keyboard input uses `libxkbcommon0` and `xkb-data`.

### Server address and certificate fingerprint

Set them at build time with the `AIRHAND_SERVER` and `AIRHAND_SERVER_FP` environment variables, or change the defaults in `client/src-tauri/src/config.rs`:

- Without `AIRHAND_SERVER` the client connects to `127.0.0.1:4433`
- A malformed fingerprint (it must be 64 hex digits; `:` and spaces are allowed) fails the build
- These are only defaults: once installed, `server` and `server_fp` in `config.toml` override them (also editable in the console by clicking the server status, see [Configuration file](usage.md#configuration-file)). An invalid `server_fp` there refuses every connection rather than turning verification off

> [!NOTE]
> When `AIRHAND_SERVER_FP` is empty the client remembers the server's certificate on its first connection (`[server_trust]` in `config.toml`) and refuses a different one later (trust on first use; the console's server panel shows "Trust on first use"). Only that first connection is unprotected against a man in the middle, so pin the fingerprint for releases. If the server's certificate changes on purpose, enter the new fingerprint in the console's server panel, or delete `[server_trust]` from `config.toml`.

### Updates

Which GitHub repository's Releases a client checks for [updates](usage.md#updates) is set at build time with the `AIRHAND_UPDATE_REPO` environment variable (`owner/repo`), the same for desktop, Android and iOS. The release workflow (`.github/workflows/release.yml`) sets it to the repository itself, so released clients update from [sqlpxc/airhand](https://github.com/sqlpxc/airhand/releases) (a fork's own releases when run in a fork).

Without it the client doesn't check for updates and has no update options: released packages have the publisher's relay server compiled in, so a client you built for your own server would end up connected to someone else's server after updating from the official releases. To publish updates for your own builds, run the release workflow in your fork (push a tag); clients look for `Airhand_<version>_<platform>` files (see the top of release.yml). A malformed value fails desktop and Android builds (iOS treats it as unset). Android updates must always be signed with the same key, or the system refuses to install them.

#### Enabling update proxies on desktop and Android

Generate a **dedicated update signing key** once per publisher from the repository root. This writes the private key outside the repository without overwriting an existing file and prints only the public key:

```sh
node .github/scripts/sign-update.mjs keygen ../airhand-update-private.pem
```

In the GitHub repository under **Settings → Secrets and variables → Actions**, set:

1. **Variable** `AIRHAND_UPDATE_PUBLIC_KEY` to the single line of Base64 SPKI printed by the command. Desktop and Android embed it at build time. Local builds can use the environment variable of the same name.
2. **Secret** `AIRHAND_UPDATE_PRIVATE_KEY` to the complete PEM file contents, including the delimiters and line breaks. Only the publishing step needs it. Keep a secure offline backup; never commit it or pass it to client builds. This key is separate from the APK signing key and relay certificate.

Before uploading, the workflow generates `Airhand-update.json` and signs the UTF-8 bytes of `payload` (repository, version, pre-release flag, installer names, sizes and SHA-256 hashes) using ECDSA P-256 / SHA-256. Clients use the API for discovery only and verify the manifest before offering an update. Even a direct connection never falls back to GitHub digests if the manifest is missing or invalid.

Leaving both unset keeps direct-only updates with no proxy setting. A missing half or mismatched keys block publication. Bootstrap by installing a build with the public key directly or through a trusted channel. Keep the same pair for every release: replacing or losing the private key prevents installed clients from verifying future updates. Older builds still work directly; iOS is unchanged.

### Build

Windows (PowerShell):

```powershell
cd client
npm install
$env:AIRHAND_SERVER    = "relay.example.com:4433"
$env:AIRHAND_SERVER_FP = "<server certificate fingerprint>"
npm run tauri build
```

macOS / Linux:

```bash
cd client
npm install
export AIRHAND_SERVER=relay.example.com:4433
export AIRHAND_SERVER_FP=<server certificate fingerprint>
npm run tauri build
```

The output is under `client/src-tauri/target/release/`:

| System | Files |
|---|---|
| Windows | `bundle/nsis/Airhand_<version>_x64-setup.exe`: the installer |
| macOS | `bundle/macos/Airhand.app` (~8 MB), `bundle/dmg/Airhand_<version>_<arch>.dmg` |
| Linux | `airhand` (single file, ~10 MB), `bundle/deb/Airhand_<version>_amd64.deb` (pulls in the tray, audio and GStreamer dependencies) |

### RIV

Standard desktop builds include [RIV](https://github.com/sqlpxc/riv). Desktop controllers decode the lossless layer in native Rust. Windows and Linux hosts can encode RIV; Windows x64 also includes `riv-gpu` for NVIDIA D3D11/NVENC acceleration. No extra build flags or Wasm target are needed. Select **Quality & bandwidth → Codec → RIV** during a session. Automatic selection favors AV1, HEVC and H.264, then tries RIV if both endpoints support it. An empty RIV video capability set selects a lossless desktop.

For the web console, `npm run dev`, `npm run build`, `npm test` and the Docker build automatically prepare `riv_web.wasm`. The build checks the RIV revision in `src-tauri/Cargo.lock` and verifies the SHA-256 of both the GitHub release archive and the decoder. The browser loads it from the web console, not GitHub. Run `npm run riv:web` in `client/` to populate the local cache before working offline.

When upgrading RIV, update both Git tags in `client/src-tauri/Cargo.toml`, the Cargo lockfile and the release pins in `client/scripts/build-riv-web.mjs` together.

For local development, put both repositories side by side and override the Git dependencies in `client/.cargo/config.toml` (not committed). Run Cargo from `client/` or a subdirectory so it reads the override:

```toml
[patch."https://github.com/sqlpxc/riv"]
riv-hybrid = { path = "../../riv/hybrid" }
riv-gpu = { path = "../../riv/gpu" }
```

Run `cargo check --manifest-path src-tauri/Cargo.toml` to update the lockfile. With a local override, web builds and tests compile `riv-web` from that checkout instead of downloading it, so first run `rustup target add wasm32-unknown-unknown`. Remove the override and run the same Cargo command again to restore the Git revision before committing or building a Docker image.

Test native support with `cargo test --manifest-path src-tauri/Cargo.toml --lib ::riv` and browser decoding with `npm test`. On Windows x64 with AV1, HEVC and H.264 NVENC, run `cargo test --manifest-path src-tauri/Cargo.toml --lib host::encoder::riv::gpu::tests -- --ignored --test-threads=1`. The quality panel shows `D3D11 + NVENC` followed by the negotiated video codec for the accelerated path or `OpenH264` for software. On multi-GPU systems this depends on the adapter capturing the display.

### Windows notes

- The installer installs for all users and registers the system service, or installs just for the current user (see [Windows installation](usage.md#windows-installation)); its extra steps are in `client/src-tauri/windows/hooks.nsh`
- Remote terminals use Microsoft's redistributable [ConPTY](https://www.nuget.org/packages/Microsoft.Windows.Console.ConPTY/) (MIT). Before compilation, `tauri dev` and `tauri build` run `client/scripts/fetch-conpty.mjs`, which uses Windows' `tar.exe` to extract files into `client/src-tauri/windows/conpty/`. `windows/conpty.json` pins the version and SHA-256 of the package and each file. Bundling rechecks the files and fails if verification fails. Cached binaries work offline and aren't committed. For direct Cargo builds run `node scripts/fetch-conpty.mjs` in `client/` first; without those files the app falls back to the system ConPTY
- The virtual display driver (MttVDD, see [Virtual display](usage.md#virtual-display)) is in `client/src-tauri/windows/vdd/` and is packaged into `vdd\` in the install directory (`resources` in `tauri.windows.conf.json`). The files are taken unchanged from its release and carry its signature, so don't edit them; the `README.md` there explains how to update them
- The gamepad driver usbip-win2 (see [Gamepads](usage.md#gamepads)) goes into the installer as its own installer (about 25 MB), which isn't in the repository: before bundling, `tauri build` runs `client/scripts/fetch-usbip-win2.mjs` (`beforeBundleCommand` in `tauri.windows.conf.json`), which downloads the pinned release into `client/src-tauri/windows/usbip/` and checks its SHA-256 (only once; later builds reuse it). If the download fails, CI fails, while a local build only warns and produces an installer without usbip-win2 (which then doesn't offer it). The `README.md` there explains how to update it
- `npm run tauri build -- --no-bundle` only builds `airhand.exe`, but a release build refuses to run until installed
- The C runtime is statically linked, so the VC++ redistributable isn't needed
- Media Foundation is delay-loaded, so Windows N editions (without the Media Feature Pack) still run and use software encoding

### macOS notes

- For just the .app use `npm run tauri build -- --bundles app`; it is built for the machine's own architecture (arm64 on Apple silicon)
- The app is only ad-hoc signed, not notarized: a copy downloaded or AirDropped to another Mac won't open ("damaged" / "can't be verified"; right-click → Open doesn't help either), so run `xattr -dr com.apple.quarantine /Applications/Airhand.app` once first
- macOS remembers granted permissions by code signature, and an ad-hoc signature changes with every build: after rebuilding, remove Airhand in System Settings → Privacy & Security and grant the permissions again. For long-term use, put your own Developer ID in `signingIdentity` in `client/src-tauri/tauri.macos.conf.json`
- Bundles are signed with the Hardened Runtime, using the entitlements in `client/src-tauri/Entitlements.plist`. Without `com.apple.security.device.audio-input`, macOS denies the microphone silently, without asking

## Android (APK)

Requirements: JDK 17 or later (the one bundled with Android Studio works), the Android SDK (platform 36.1) and NDK 27, Rust's Android targets and [cargo-ndk](https://github.com/bbqsrc/cargo-ndk):

```bash
# sdkmanager from the Android SDK (or tick them in Android Studio's SDK Manager)
sdkmanager "platforms;android-36.1" "build-tools;36.0.0" "ndk;27.2.12479018"
rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android
cargo install cargo-ndk
```

Build in `android/`. Gradle uses cargo-ndk to build the Rust core in `android/native`, including the native terminal emulator. No desktop client dependencies are needed. As on the desktop, the server address and fingerprint are compiled-in defaults that can be changed later in the app's Settings.

Windows (PowerShell):

```powershell
cd android
# tell Gradle where the Android SDK is (or set ANDROID_HOME)
"sdk.dir=C\:/Users/<you>/AppData/Local/Android/Sdk" | Out-File -Encoding ascii local.properties
$env:AIRHAND_SERVER    = "relay.example.com:4433"
$env:AIRHAND_SERVER_FP = "<server certificate fingerprint>"
./gradlew assembleRelease
```

macOS / Linux:

```bash
cd android
export ANDROID_HOME=~/Library/Android/sdk   # usually ~/Android/Sdk on Linux
export AIRHAND_SERVER=relay.example.com:4433
export AIRHAND_SERVER_FP=<server certificate fingerprint>
./gradlew assembleRelease
```

This produces `android/app/build/outputs/apk/release/Airhand-<version>-release.apk` (~12 MB, arm64-v8a / armeabi-v7a / x86_64).

- One APK for phones and TVs (Android 7.0 or later); `-Pairhand.abis=arm64-v8a` builds just one CPU type, faster and smaller
- **Signing**: with `AIRHAND_KEYSTORE` (plus `AIRHAND_KEYSTORE_PASSWORD`, `AIRHAND_KEY_ALIAS`, `AIRHAND_KEY_PASSWORD`) set, the APK is signed with your key; otherwise with this machine's debug key, which still installs fine. For APKs you hand out and update over time, always use the same key of your own
- `./gradlew assembleDebug` builds a debug version (package `app.airhand.android.debug`, installable next to the release)
- A malformed fingerprint fails the build (same rule as the desktop)
