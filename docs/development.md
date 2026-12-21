# Development

[← Back to README](../README.md) · [简体中文](development.zh-CN.md)

## Tests

```bash
# repository root: protocol + link library + server (debug builds check the order of every server lock, see server/src/broker/lock.rs)
cargo test
# the server only uses airhand-link's wire module (default client feature off); the cargo test above always builds it with client, so check this separately
cargo test -p airhand-link --no-default-features

# crates/airhand-proto/fuzz/ covers the signaling handshake, signaling messages and session headers (nightly and cargo-fuzz)
cargo +nightly fuzz run signal    # also hello, session_header

# web/: web console (WebSocket protocol, password, HTTPS certificate)
cargo test

# client/: UI (jitter buffer and A/V sync simulations, H.264 conversion, UI strings)
npm test

# client/src-tauri/: client Rust (encoders incl. hardware probing, Opus packing, format conversion…)
# with ffmpeg installed, ltr_recovery_decodes_without_the_lost_frames also uses it to check that frames
# recovered from a long-term reference decode bit-identically to the stream without loss
cargo test --lib
# what each hardware encoder reports about long-term reference frames (for investigating new GPUs)
cargo test --lib ltr_probe -- --ignored --nocapture
# audio loopback capture (needs an audio output device; plays a 1.5 s test tone at -60 dBFS, barely audible)
cargo test --lib loopback_captures_tone -- --ignored --nocapture
# Temporarily mute the default output. Run separately: restore after the last session; capture a tone while muted (Windows 11 / Linux)
cargo test --lib mute_until_last_session_leaves -- --ignored
cargo test --lib muted_output_still_captures_tone -- --ignored --nocapture
# Windows: two sessions share one USB keyboard and mouse through usbip-win2 until the last one ends (sends no input)
cargo test --lib plugs_one_keyboard_and_mouse -- --ignored --nocapture
# Windows: the controller's microphone into a USB microphone plugged through airhand-dock (needs usbip-win2), recorded back
# as a 1 kHz tone; still plugged after it's turned off, unplugged when the session ends. AIRHAND_TEST_MIC_SERIAL=<new serial>
# makes it a microphone this computer has never seen (Windows sets it up the first time)
cargo test --lib mic_reaches_airhand_microphone -- --ignored --nocapture
# Windows, usbip-win2 and FFmpeg: verify synthetic 1080p NV12 over local WebSocket → Airhand Screen → DirectShow
cargo test --lib screen_camera_directshow -- --ignored --nocapture
# With a local relay running as below, verify synthetic JPEG from controller → relay → host → Airhand Camera
cargo test --lib e2e_camera -- --ignored --nocapture
# a virtual Xbox 360 gamepad plugged and unplugged through airhand-dock (Windows: needs usbip-win2; Linux: root or access to /dev/uinput)
cargo test --lib plugs_a_virtual_gamepad -- --ignored --nocapture
# macOS 14.2+ / Linux with PipeWire and pactl: crash recovery, disconnect and uninstall during forwarding
cargo test --lib native_mic_cleanup -- --ignored --nocapture
# Windows: list the current displays, which ones are virtual, and the main monitor's mode (read-only, changes nothing)
cargo test --lib list_displays -- --ignored --nocapture
# Unlocked Windows 10 2004+: check black and custom covers over a test window. DXGI and hit testing see the window underneath. No input blocking
cargo test --lib privacy_screen_is_not_captured -- --ignored --nocapture
# macOS privacy mode: blank the main display for a second, read back black and restored; the capture doesn't change
# while it's blank (needs Screen Recording). The local screen goes black briefly
cargo test --lib blanks_and_restores -- --ignored --nocapture
cargo test --lib gamma_is_not_captured -- --ignored --nocapture

# The phone core shared by Android and iOS (crates/airhand-mobile: in-flight control, keyframes, audio fan-out, command format) runs in the root cargo test
# ios/: Swift unit tests (protocol fixture, Annex-B, AV1, Opus, jitter buffer, gestures); end-to-end tests in the simulator are in docs/ios.md#testing
xcodebuild -project Airhand.xcodeproj -scheme Airhand -sdk iphonesimulator -destination 'platform=iOS Simulator,name=iPhone 17' test
# android/: gestures (trackpad / touch / multi-touch / pass-through), keyboard, control codes, strings (every Rust problem / notice / system action has English and Chinese text)
./gradlew testDebugUnitTest -Pairhand.abis=x86_64
```

Testing the Android host doesn't need a second phone: `android/native` has a protocol-level controller that connects to the phone's code from a computer, counts frames / audio, and can tap and type. Each run is a new controller identity, so pass the pairing code from the phone's Share screen tab:

```bash
# android/native/ (an app in the emulator reaches a server on this computer at 10.0.2.2:4433)
cargo run --example probe -- <phone's control code> 8 --tap 0.5,0.5 --text hello --audio --pairing <pairing code>
# multi-touch and system actions: pinch out, open quick settings
cargo run --example probe -- <phone's control code> 6 --pinch --action QuickSettings --pairing <pairing code>
```

On macOS the screen / audio capture tests (`sck_capture`, `loopback_captures_tone`, video and audio in the end-to-end test) and the input injection test (`mac_move_to_center`) need the Screen & System Audio Recording and Accessibility permissions for the terminal that runs them (System Settings → Privacy & Security). Without them `sck_capture`, `loopback_captures_tone` and `mac_move_to_center` skip themselves; the end-to-end test checks that the host reports the missing permission (rather than a capture failure) and then skips the video and audio checks (clipboard, ping, disconnect and the rest are still checked).

End to end (a real server, a real host with screen capture and encoding, and a protocol-level controller):

```bash
# repository root: start a server without certificate pinning
cargo build -p airhand-server
AIRHAND_CERT=target/e2e/cert.pem AIRHAND_KEY=target/e2e/key.pem ./target/debug/airhand-server &

# client/src-tauri/
cargo test --lib e2e_roundtrip -- --ignored --nocapture   # video frame streams / codec switching / clipboard / audio / ping / disconnect
cargo test --lib e2e_reconnect -- --ignored --nocapture   # getting the code back after a server restart, changing the code
cargo test --lib e2e_multi_display -- --ignored --nocapture  # showing two displays at once, then one (skipped with a single display)
cargo test --lib e2e_mic -- --ignored --nocapture         # record a 1 kHz tone from the OS device (Swift on Mac, pipewire-pulse and parec on Linux, usbip-win2 on Windows)
cargo test --lib e2e_terminal -- --ignored --nocapture    # remote terminal: refused when turned off, then run a command and exit
```

The clipboard file tests use this computer's real clipboard and replace what's on it, so they're skipped by default too (run them one at a time):

```bash
# client/src-tauri/ — also replaces clipboard contents (use xvfb-run -a on Linux for a private clipboard)
cargo test --lib system_clipboard_roundtrips_a_bitmap -- --ignored
cargo test --lib clipfiles -- --ignored --test-threads=1
# Windows: puts virtual files on the clipboard, then has Explorer really paste them into a temporary folder (explorer_pastes_the_virtual_files)
# Linux: needs FUSE and X11 (WSLg works); mounts, reads the files and checks text/uri-list on the clipboard
```

## Debugging tools

```bash
# client/: controller-only debug build: opens the console right away and doesn't start this computer's host
# (so it doesn't fight the headless_host below over the same control code); AIRHAND_LOG sets the log level
AIRHAND_DEV_CONTROLLER=1 AIRHAND_LOG=debug npm run tauri dev
# client/: A/V sync measurement (the host plays a white flash + short beep; usage at the top of the script)
node scripts/measure-avsync.mjs <control-code> [pairing-code]

# client/src-tauri/: headless host, for testing the controller on the same machine
# (mute the controller, otherwise the played-back audio is captured again and echoes)
cargo run --release --example headless_host
# client/src-tauri/: encoder benchmark (captures the real screen and compares the encoders)
cargo run --release --example encode_bench
# macOS: log of the helper that pauses AirDrop during remote control (src/awdl/helper.c, runs as root). While it pauses, `ifconfig awdl0` shows no UP flag
# (cargo test --lib awdl runs the embedded helper as an ordinary user and only checks the protocol: without root it can't take awdl0 down)
log stream --predicate 'subsystem == "app.airhand.awdl"' --level debug

# macOS login item (#194): run the packaged Airhand.app from Applications, then leave only the menu bar icon.
# Look for bursts of reads every ~2 seconds: there should be none. Repeat with Settings → This device open and idle.
sudo fs_usage -w -f filesys -t 30 backgroundtaskmanagementd | grep -F 'Contents/MacOS/airhand'
```

Turn off Airhand under Open at Login in macOS System Settings. Switch back to Settings → This device in Airhand and check that the switch turns off and stays off after restarting Airhand. `npm run tauri dev` doesn't run from an app bundle, so it can't exercise login items.

Use release builds when judging smoothness or A/V sync: if the host falls back to CPU scaling, a debug build can take about 0.5 s per frame to shrink 4K to 1080p.

**Checking Metal on the macOS controller (#188):** use a 120 Hz screen, one display in the main window, enhancement and A/V sync off, and a continuously moving 4K / 120 fps HEVC source. The toolbar shows **received** fps. Hover over it for `Metal: … fps`, the rate of **presented drawables**, not decoded or submitted frames (it can reach zero on a static desktop). Check cursor and annotation alignment after resizing, entering fullscreen, moving between screens, switching tabs and reconnecting. Toggle enhancement or A/V sync to switch to Canvas and back, including on a static desktop. For a comparison, quit the app completely and launch the same build with `AIRHAND_DISABLE_METAL=1 /Applications/Airhand.app/Contents/MacOS/airhand` and identical settings.

## Debugging the Windows service

Test both window capture paths and the terminal helper from an unlocked desktop (PowerShell, `client/src-tauri/`). These tests launch the actual helpers with the current user's token without registering or stopping a service. The capture tests use only their own windows and cover occlusion, same-size updates, resizing, mismatched window identity and exit:

```powershell
node ../scripts/fetch-conpty.mjs
cargo test --lib bundled_conpty_forwards_tui_requests -- --ignored
cargo build --bin airhand
$env:AIRHAND_TEST_EXE = (Resolve-Path .\target\debug\airhand.exe).Path
cargo test --lib -- window_capture_ terminal_helper_runs_a_shell --ignored --test-threads=1
```

To verify the service itself, sign in on an all-users installation and open two test windows. Start a remote app session, switch windows, lock and unlock, select again and disconnect. `--agent` should run as SYSTEM, `--capture-window` as the signed-in user and exit when capture stops. A desktop session should still show the lock screen.

Debug builds run the host inside the tray process, so `npm run tauri dev` needs no installation. To work on the service itself, install the installer, or register a build directly from an administrator terminal:

```powershell
# client/src-tauri/
target\release\airhand.exe --install       # register the service and start it if autostart is on (creates config.toml next to the exe)
target\release\airhand.exe --stop          # stop the service and the tray before rebuilding: the exe is in use
target\release\airhand.exe --uninstall     # remove the service and the startup entry
```

The service and the host log with `OutputDebugString`: run Sysinternals DebugView as administrator and enable Capture → Capture Global Win32. For a different log level, add `AIRHAND_LOG=debug` to the multi-string value `Environment` under `HKLM\SYSTEM\CurrentControlSet\Services\Airhand` and restart the service. While the service is installed, a debug build started from elsewhere still runs its own in-process host (with its own `config.toml` and control code).

To test Windows Fast Startup (#105), enable it on an all-users installation and turn off **Start with Windows** in Airhand. Shut down from the Start menu (not Restart) and power back on, once with Airhand still in the tray and once after choosing **Quit Airhand**. A paired device should be unable to connect both before and after sign-in, and `Get-Service Airhand` should show `Stopped` after sign-in. Open Airhand manually and check that the device can connect even when the screen is locked. Turn **Start with Windows** back on and repeat the shutdown and power-on; connecting before sign-in should work again.

## Web console

```bash
# build the UI, then start the service in web/ (connects to a server on 127.0.0.1:4433, serves ../client/dist); open http://localhost:8080
(cd client && npm run build)
cd web && cargo run
# while working on the UI: npm run dev in client/ and open http://localhost:1420 (/ws is proxied to airhand-web on port 8080)
```

The WebSocket protocol between the console and the controller service (the same for the desktop console and the browser) is described at the top of `crates/airhand-link/src/console.rs`.

## Linux / WSL

In a logged-in Wayland desktop, run `cargo test --lib wayland_capture -- --ignored --nocapture` from `client/src-tauri/` and approve a monitor in the system dialog. The test prints the granted devices and first frame size without sending input. With the local relay running, use `cargo test --lib e2e_roundtrip -- --ignored --nocapture` on the same desktop to check authorization, encoding and delivery (clipboard checks are skipped on Wayland). With a separate controller, check that cancelling does not trigger repeated prompts, pointer coordinates work on scaled displays and stopping sharing from the desktop disconnects the controller.

`cargo test --lib portal_restore -- --ignored` uses a private `dbus-daemon` and mock portal to check persistence options and token rotation. `cargo test --lib wlr_headless -- --ignored` requires `sway` and `swaymsg`. It checks dual monitors, scaling, view-only access, keyboard and pointer input and layout changes on its own headless desktop without controlling your current desktop.

`bash client/scripts/linux-test.sh` runs all of the tests above (unit, X11 capture and input injection, audio loopback, end to end, frontend). The X11 tests open fullscreen windows and inject input, so the script starts its own Xvfb screen and leaves your desktop alone; audio tests are skipped without PulseAudio / PipeWire. It needs `sudo apt install xvfb x11-apps`.

On Windows you can use WSL2 (tested on Ubuntu 24.04; WSLg ships with PulseAudio):

```bash
# Copy the repository to WSL's own disk first (building under /mnt/c or /mnt/d is much slower)
rsync -a --exclude target --exclude node_modules /mnt/<drive>/<path-to>/airhand/ ~/airhand/
cd ~/airhand && bash client/scripts/linux-test.sh
```

- The console works in WSLg: `AIRHAND_DEV_CONTROLLER=1 npm run tauri dev` opens it on the Windows desktop
- To run a host: `Xvfb :99 &`, then `XDG_SESSION_TYPE=x11 WAYLAND_DISPLAY= DISPLAY=:99 cargo run --example headless_host` (WSLg's own desktop is Wayland)
- WSL2 uses NAT networking by default: Windows programs reach a server inside WSL through WSL's IP (`ip addr show eth0`), e.g. `AIRHAND_SERVER=172.30.x.x:4433`

## Conventions

### PR titles

PRs are squash-merged and the PR title becomes the commit title on main and the line in the release notes. Titles follow [Conventional Commits](https://www.conventionalcommits.org/), which `.github/workflows/pr-title.yml` checks, and are written in English where possible.

```text
type(scope): subject

fix(macos): keep the picture sharp after closing the lid
feat(android): copy crash logs from settings
feat(android,ios): add a privacy mode switch
feat(proto)!: bump SIGNAL_VERSION to 11
ci: build all platforms when a tag is pushed
```

- **Type**: `feat` (new feature), `fix` (bug fix), `perf`, `refactor`, `docs`, `test`, `build`, `ci`, `chore`, `style`, `revert`
- **Scope** (optional, several separated by commas):

  | Scope | Area |
  |---|---|
  | `windows`, `macos`, `linux` | Desktop code specific to that OS (host or controller) |
  | `android`, `ios` | The Android / iOS app |
  | `client` | The desktop client in general (`client/`): UI, console, cross-platform host and controller code |
  | `web` | Web console service (`web/`) |
  | `server` | Relay server (`server/`) |
  | `proto`, `link`, `mobile` | `crates/airhand-proto`, `crates/airhand-link`, `crates/airhand-mobile` |
  | `clipboard`, `privacy`, `audio`, `video`, `input`, `update` | Features across platforms: clipboard and file copying, privacy mode, sound and microphone, capture / encoding / display, keyboard / mouse / touch, auto-update |
  | `deps` | Dependency updates |

- **Subject**: what changes for the user, not how; imperative, lowercase unless it starts with a name (`fix(windows): HDR capture …`), no trailing period
- **Breaking changes** (e.g. a protocol version bump, which older builds can't talk to) add `!` before the colon
- When merging someone else's PR, the title can be fixed before clicking *Squash and merge*; editing it re-runs the check

### Protocol versions

There are two version numbers (`crates/airhand-proto/src/lib.rs`). Each must match exactly; there are no version ranges or protocol capability bits:

- `SIGNAL_VERSION` (10): the client and relay each report one version in `ClientHello` / `ServerHello`. The relay does not process further requests if it differs.
- `SESSION_VERSION` (1): the host and controller check it in the authenticated end-to-end handshake. The relay does not see it; a mismatch prevents admission.

During v10 development the wire format can change without keeping paths for older clients. Build the relay, desktop, Android and web service from the same revision rather than mixing earlier v10 builds. See [Protocol evolution](architecture.md#protocol-evolution) for codec conventions.

Relay latency benchmark (local loopback over real QUIC, excluding media encode and decode):

```bash
cargo test --release -p airhand-server relay_video_bench -- --ignored --nocapture
```

### One protocol, four implementations

`crates/airhand-proto/tests/v10.rs` pins the current v10 wire bytes for handshakes, stream headers, control messages and media headers.

The Rust side, the console (TypeScript), Android (Kotlin) and iOS (Swift) all speak the same formats: media packets (`crates/airhand-proto/src/media.rs`), input events, UI commands and connect options (`airhand_link::controller::Command`, `ConnectOptions`). All the JSON between the UIs and Rust is camelCase: field names, enum values (`"h264"`, `"android"`, `"quickSettings"`), and a field naming the variant of tagged unions (`cmd` for commands, `type` for events and input, `kind` for problems and notices). `crates/airhand-link/tests/protocol.json` holds samples of each, generated by a Rust test; `npm test` (`tests/protocol.test.ts`), `./gradlew testDebugUnitTest` (`ProtocolTest`) and iOS's `xcodebuild test` (`ios/Tests/ProtocolTests.swift`) check their parsers and builders against the same file. After changing a format, regenerate it with `AIRHAND_UPDATE_FIXTURES=1 cargo test -p airhand-link --test protocol`, then make the other three pass.

`client/tests/protocol-contract.ts` contains literals generated by the same Rust test. `satisfies` checks every field against the actual TypeScript types, and `npm test` runs `tsc` first. A type annotation on `JSON.parse()` cannot replace this check because its `any` result bypasses validation.

### Messages are types, not text

Anything the user may see that crosses the network or comes from the Rust side is an enum (`ConnectError`, `Notice`, `ByeReason`, `Problem`…). The UI turns it into text in the user's language:

- Console strings live in `client/src/locales/zh.ts` (the full list of keys) and `en.ts`
- Tray strings use `tr!` in `client/src-tauri/src/tray.rs`
- `npm test` fails if a Rust `Problem` / `NoticeView` variant has no string in either language
- Android strings live in `android/app/src/main/res/values/strings.xml` (English, the default) and `values-zh/strings.xml`; `Messages.kt` maps the types to them. `./gradlew testDebugUnitTest` (`MessagesTest`) fails if a Rust `Problem` / `NoticeView` has no Android string, a string for a variant with `detail` doesn't show it, or the two languages differ in keys or placeholders
- Logs and internal errors are English

### Icon

The source is `assets/icon.svg`. After editing it, run `npx tauri icon ../assets/icon.svg -o src-tauri/icons` in `client/`, then copy `src-tauri/icons/32x32.png` to `src-tauri/icons/tray.png`.
