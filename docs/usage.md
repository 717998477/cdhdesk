# Usage guide

[← Back to README](../README.md) · [简体中文](usage.zh-CN.md)

## Host (default)

Double-click to run (on Windows install it first, see [Windows installation](#windows-installation)). Airhand's **main window** opens, and a tray icon appears in the bottom-right corner (on macOS in the menu bar at the top of the screen, on Linux in the top bar / panel status area). Grey means not connected to the server, coloured means connected. Closing the main window keeps Airhand running in the tray, so the computer can still be controlled; when Airhand starts with Windows (or at sign-in) it only goes to the tray, without opening the window. Opening Airhand again while it's running brings the main window back.

When you reopen the main window from the tray or restart Airhand, it returns to the last size you set. Maximizing, minimizing or going full screen doesn't change the saved size.

On the desktop **Home** page, **This device** shows the details needed to connect to this computer. To connect to another device, see [Controller](#controller).

On desktop and in the web console, **Settings → General → Home wallpaper** lets you pick a preset or a local image (PNG, JPEG or WebP, up to 32 MB). The desktop app saves the wallpaper for the signed-in user and restores it when you reopen the window from the tray or restart the app. The web console stores it in the current browser. Switching back to a preset removes the saved copy, not the original image. This does not change the remote desktop or the host's privacy screen.

The pairing code is hidden by default. Click the eye to reveal it for 30 seconds or until the window loses focus. You can also copy it without revealing it. Only share these codes with someone you trust.

- Whether this computer can be controlled right now (Ready / Connecting to the server / Not connected…), and anything that needs fixing (missing macOS permissions, the host service not running and so on), with a button to fix it
- The **control code** (in large digits, click to copy) and the **pairing code**: a controller that hasn't paired with this computer needs it, besides the control code, the first time it connects (see "Pairing" below). The buttons next to them **change the control code** (after confirming: the old code stops working immediately and connected controllers are disconnected; the pairing code changes too and all paired controllers are forgotten) and **change the pairing code**
- Who is controlling this computer right now (name, IP and **safety code**, marked "Remote terminal" for terminals), and **Disconnect all**. While someone controls this computer, an amber "Being controlled" badge stays on the right of the tab bar; clicking it goes back to Home

This computer's options are under **Settings → This device** in the main window: **Start with Windows** (Windows; **Start when you sign in** when installed just for you) / **Start when you sign in** (macOS), **Lock the screen when remote control ends** (see below), **Allow remote terminal** (see [Remote terminal](#remote-terminal)), **Prevent automatic sleeping** (macOS, see below), **Pause AirDrop during remote control** (macOS, see below), plus changing the control and pairing codes and **Forget all** paired devices (they'll need the pairing code again). **Settings → About** has **Quit Airhand** and **Uninstall Airhand…** (macOS, see [Uninstalling](#uninstalling)).

The tray menu shows this computer's control code on the first line, then **Open Airhand**, **Copy control code**, **Disconnect all controllers** while someone is connected, a hint when something needs attention, **Update** when there's a new version, and **Quit Airhand**. On macOS the menu also has **Uninstall Airhand…**, which asks for confirmation first. On Windows and Linux a click on the tray icon opens the main window.

You can toggle **Lock the screen when remote control ends** in the tray menu without opening the main window. On macOS the menu bar also offers **Prevent automatic sleeping** and **Pause AirDrop during remote control**. The checkmarks stay in sync with **Settings → This device**. A checkmark enables the AirDrop option; the menu says “AirDrop is paused” only while it's actually paused.

After a network drop the host reconnects automatically with exponential backoff and **gets its old control code back**, even after a server restart. The code is **fixed**: it's saved in `config.toml`, and the server keeps it for this computer however long it stays offline (codes unused for 180 days are released), so it stays the same across restarts and upgrades until you change it.

**Pairing**: the relay server assigns control codes, so it knows all of them; the control code alone therefore doesn't get anyone in (otherwise the server could connect by itself). The first time a controller connects to this computer it has to enter the 6-digit **pairing code** from this computer's Home page; the pairing code never goes through the server. After that this computer remembers the controller and the control code is enough. After 5 wrong pairing codes in a row pairing is paused (Home and the tray menu say so) until you pick a new pairing code. There's no way to turn pairing off. See [Security → End-to-end encryption](security.md#end-to-end-encryption).

**Allow viewing only**: turn this on in **Settings → This device → Remote access**. It applies immediately to current and future desktop sessions, including paired devices. It blocks input, clipboard sync, file sharing, microphone forwarding and device actions such as locking the screen. It ends all remote terminals (even detached ones) and disconnects remote apps and wireless displays. Turning it off lets viewers switch back to control; it doesn't grant control automatically.

**[Privacy mode](#privacy-mode)** (Windows and macOS): in Settings → This device, choose manual activation (default), automatic activation when remote desktop starts, or disallow it. Set this once on the host for connections from phones, computers and the web.

**Lock the screen when remote control ends** (off by default): turn this on in Settings → This device to lock this computer as soon as the last controller disconnects. If the connection drops, Airhand waits 30 seconds for the controller to reconnect before locking. Disconnecting all controllers or quitting Airhand while a controller is connected locks it too. In [privacy mode](#privacy-mode), the screen locks before the monitors come back. Changes take effect right away (saved as `lock_on_end` in `config.toml`, see [Configuration file](#configuration-file)).

**Linux Wayland**: run Airhand in a logged-in desktop session. Choose a mode on the host under **Settings → This device → Wayland desktop sharing**. Changes apply to new connections. Remote terminals do not request screen sharing.

- **Ask every time** (default): select screens and allow keyboard and mouse access locally for each connection. A ScreenCast portal without RemoteDesktop is view-only.
- **Remember approval**: the first connection still needs approval. If the portal supports and allows it, the same paired device can restore the previous selection. View-only and control sessions have separate grants. Changing modes, forgetting a pairing or changing the control code clears the corresponding saved grants. The portal can refuse restoration or ask again.
- **Native wlr**: for compositors such as Hyprland and Sway that expose the required protocols. **Authenticated controllers can view all screens, including newly attached ones, and use supported input devices without local confirmation.** Only enable this for devices you trust. Without native screen capture support, Airhand asks through the portal each time.

Cancelling or stopping sharing in the portal disconnects that controller without switching backends. Changing modes does not end existing sessions; disconnect the controllers locally to stop them immediately. If sharing fails, check the [runtime dependencies](building.md#requirements).

> On Linux the tray icon uses AppIndicator. It works out of the box on Ubuntu, KDE, Xfce and similar; stock GNOME needs the "AppIndicator and KStatusNotifierItem Support" extension. Without an AppIndicator library the program still runs as a host and prints the control code to the log (stderr).

> On macOS the host needs two system permissions: **Screen & System Audio Recording** (to capture the screen and sound) and **Accessibility** (to control the keyboard and mouse). At startup Airhand requests screen recording first. It asks for Accessibility once it detects that screen recording is allowed. "This device" on the Home page lists missing permissions, and the tray menu shows a hint. Click **Open Settings** for either permission to request it again and open the matching page in System Settings → Privacy & Security. If Airhand still isn't listed under Screen & System Audio Recording, click **+** below the list and select `Airhand.app` in Applications. After allowing screen recording, quit and reopen Airhand. A connected controller also sees which permission is missing (in the controller's own language), and the message goes away once it is granted. Airhand normally lives in the menu bar only (the main window opens the first time it runs) and shows up in the Dock while the main window is open; opening Airhand again from Finder or Launchpad opens the main window.

> **Start when you sign in** on macOS (switched in Settings → This device): after you log in, Airhand starts in the menu bar by itself, so the Mac can still be controlled after a restart (on macOS programs can only run after login, and the login window can't be captured anyway; with automatic login it amounts to starting at boot). It is the same entry as "Open at Login" in System Settings → General → Login Items ("Login Items & Extensions" on some versions of macOS), so turning it off there works too and Settings follows. **It's turned on the first time Airhand runs from the Applications folder** (macOS shows a "Login Item Added" notification), and only that once: if you turn it off, it stays off and Airhand never turns it back on by itself. Only an Airhand in the Applications folder (`/Applications` or `~/Applications`) can turn it on: when it's opened straight from Downloads or a disk image, macOS runs it from a temporary location that won't be there next time, so Settings asks you to move it to the Applications folder first.

> **Lock screen and sleep** on macOS: while a controller is connected the Mac doesn't turn its display off or go to sleep because nobody touches the keyboard and mouse. A locked Mac can still be controlled: if its display is off, Airhand wakes it when a controller connects, you see the lock screen and typing the password unlocks it (with **Lock screen when remote control ends** on, it locks again after you disconnect). But a Mac that is **asleep** is offline (programs are frozen and the connection to the server drops), so controllers can't reach it until it wakes up. To keep it reachable, turn on **Prevent automatic sleeping** in Settings → This device (off by default, takes effect right away, saved as `prevent_sleep` in `config.toml`): while Airhand runs as a host on a power adapter the Mac doesn't sleep when idle or when you close a laptop's lid, and the display still turns off; on battery it sleeps as usual. It works much like "Prevent automatic sleeping when the display is off" in System Settings (under Energy on desktops, Battery → Options on laptops), except that it only applies while Airhand runs, also covers a closed lid and doesn't change your settings. Choosing Sleep from the Apple menu, closing the lid on battery and a low battery still put it to sleep.
>
> **Privacy mode**: when a controller turns it on (see [Privacy mode](#privacy-mode)), all of this Mac's displays go black (the backlight stays on) with a black window over each of them, and its keyboard, mouse and trackpad stop working, while the controller still sees and controls everything. Airhand needs the **Accessibility** permission for it (the host needs it to control the keyboard and mouse anyway); without it the controller's switch is greyed out. No display settings are changed: when Airhand quits (or crashes) the displays, keyboard and mouse come back right away.
>
> **Closing the lid during remote control** (MacBook): on a power adapter the Mac keeps running and stays under control. While a controller is connected to a MacBook on power with no external display (and, with **Prevent automatic sleeping** on, all the time Airhand runs as a host, so a controller connecting after the lid has been closed gets a picture too), Airhand keeps a virtual display ready that mirrors the built-in one ("Airhand" in System Settings → Displays; the screen may flash once when it's added and when it's removed). While it mirrors, a 120 Hz display may run at 60 Hz. You won't notice it, and the controller still sees one display. Close the lid and macOS switches to it: the windows move onto it and the controller keeps seeing and controlling the desktop, with sound. Open the lid and macOS switches back. A Mac with no display connected (a Mac mini) gets a virtual display too. Without **Prevent automatic sleeping**, the virtual display stays for 30 seconds after the last controller disconnects (in case it reconnects); after that a Mac with its lid closed goes to sleep as usual. On battery a closed lid still puts the Mac to sleep.

> **Periodic stutter over Wi-Fi** (macOS): AirDrop, AirPlay, Sidecar, Universal Control and similar features use a Wi-Fi peer-to-peer link (AWDL) that shares the Mac's wireless card with Wi-Fi. While it's on, it keeps switching the card to its own channel for a moment, and meanwhile the remote control's picture and input just wait. When the Mac being controlled is on Wi-Fi with AWDL on, the controller shows a notice (click it to dismiss; it doesn't come back in that tab). There are three ways out:
>
> - **Use an Ethernet cable** (best): it doesn't go through the wireless card, so nothing interferes.
> - Turn on **Pause AirDrop during remote control** in Settings → This device (off by default, takes effect right away, saved as `pause_awdl` in `config.toml`): while this Mac is on Wi-Fi and is being controlled or controls another computer, Airhand pauses AWDL, and resumes it 20 seconds after the last connection ends (so reconnecting doesn't flip it back and forth); on Ethernet nothing is paused. While it's paused Settings says "AirDrop is paused", and this Mac's AirDrop, AirPlay to this Mac, Sidecar, Universal Control, Continuity Camera, iPhone Mirroring and the like don't work. The first time you turn it on, Airhand explains this and then installs a small helper that does only this: it runs with system privileges, so you enter an administrator password once. macOS then notifies you that a background item was added; the helper is listed under "Allow in the Background" in System Settings → General → Login Items & Extensions, and if you turn it off there nothing can be paused (Settings says so, with **Reinstall**). Turning the option off keeps the helper (it doesn't run when there's no remote control); it's removed when you uninstall Airhand (see [Uninstalling](#uninstalling)).
> - Set the router's 5 GHz channel to **149** (or 44; 6 on 2.4 GHz): those are the channels AWDL uses anyway, and switching costs much less when Wi-Fi is on the same one. iPhones and iPads can't pause their own AWDL when they're the controller, so this helps them too.

## Windows installation

On Windows Airhand is installed with its installer, either for all users or just for you:

| | For all users (recommended) | Just for me |
|---|---|---|
| Administrator rights | Needed | Not needed |
| Installed into | `C:\Program Files\Airhand`, shared by all users | `%LOCALAPPDATA%\Programs\Airhand`, only for you |
| Host | A system service: the lock screen, the sign-in screen and UAC prompts can be controlled too | Inside the tray process, running as you: the lock screen, the sign-in screen and UAC prompts can't be controlled, and windows running as administrator can only be viewed |
| Starts automatically | With Windows, so the computer can be controlled before anyone signs in | When you sign in |
| Install folder | Only inside Program Files: the service runs the program there as SYSTEM, and elsewhere ordinary users might be able to change it | Not inside Program Files or the Windows folder: settings are saved next to the program |

- **First install**: administrator accounts choose in the installer (for all users by default). For other accounts the installer asks first: Yes runs it again as administrator (you'll need an administrator password) to install for all users; No installs just for you
- **Upgrading, reinstalling**: the installer keeps the way Airhand was installed and doesn't ask again. The copy installed for all users needs administrator rights; other accounts get an explanation and then a prompt for an administrator password. If the tray was open before the upgrade, it opens again afterwards (when you upgrade someone's computer remotely, the connection comes back)
- **Switching between the two**: uninstall first, then install again
- **Virtual USB device driver**: the installer offers [usbip-win2](https://github.com/vadimgrn/usbip-win2) if it's not already installed (both installation modes). It's required for [gamepads](#gamepads), [microphone forwarding](#microphone) and [USB video](#usb-video), but not for ordinary keyboard and mouse control
- **Keyboard and mouse**: **Settings → This device → Prefer USB HID keyboard and mouse** is on by default on the host. With the driver installed, Airhand attaches a virtual USB keyboard and mouse when remote control starts and unplugs them after the last controller disconnects. It uses software input while the devices aren't ready, if the driver is unavailable or while blocking local input, and for Unicode text and absolute positioning across multiple monitors. To use USB HID with the privacy screen, see [Privacy mode](#privacy-mode)
  - If Windows stops reading the virtual keyboard and mouse, Airhand discards queued input, unplugs the devices and switches to software input. It tries USB HID again on the next connection after all controllers disconnect
  - If you can still see the desktop but can't control it, or if a game stops responding to a local gamepad after you disconnect, try turning this off. **The change applies on the next connection after all controllers disconnect.** Airhand then uses software input (`SendInput`) without plugging or unplugging a virtual keyboard and mouse. This doesn't affect gamepad or microphone forwarding. Software input can't send `Ctrl+Alt+Del`

### For all users

The host runs as the system service **Airhand**, as SYSTEM in the session of whoever is at the screen, so it keeps working on the lock screen, the sign-in screen and UAC prompts, and follows when users are switched. The tray icon is an ordinary program that shows the service's status and controls it:

- Opening Airhand starts the service. When you choose **Quit Airhand** in the tray menu or Settings → About, the tray waits for the service to stop. If it can't confirm that the service stopped, Airhand warns you that the computer may still be controlled remotely
- **Start with Windows** (Settings → This device, on by default): the service starts at boot, so the computer can be controlled before anyone signs in, and the tray icon appears after signing in (without opening the window). Disabling Airhand under Startup apps in Task Manager only keeps the tray from opening after sign-in (the service still starts at boot), and the switch in Settings doesn't follow it: turn Start with Windows off and on again in Settings to bring it back
- **With Start with Windows off**, remote control is available only while Airhand is running in the current user's tray. Closing the main window or locking the screen doesn't close the tray. After sign-out or shutdown (including Windows Fast Startup), you need to open Airhand again before even a paired device can connect
- The configuration file `config.toml` is in the install directory (created on installation, see [Configuration file](#configuration-file)) and maintained by the service; edit it as administrator
- **Uninstalling** (Settings → Apps) stops and removes the service, the startup entry, `config.toml` and the program; nothing is left behind (you choose whether the virtual display driver goes too, see [Uninstalling](#uninstalling)). Installing a new version over an old one keeps `config.toml`, and with it the control code and My devices, even if you choose to uninstall the old version first
- **Virtual display driver**: the first install asks whether to install it, see [Virtual display](#virtual-display) below

### Just for me

- The host runs inside the tray process: after **Quit Airhand** the computer can't be controlled, but it keeps running when the main window is closed, the same as when installed for all users. Settings → This device says "Installed just for you"
- **Start when you sign in** (Settings → This device, on by default): Airhand starts in the tray by itself after you sign in. If you disabled Airhand under Startup apps in Task Manager, the switch in Settings doesn't follow it: turn it off and on again in Settings to bring it back
- The configuration file `config.toml` is in the install directory too (see [Configuration file](#configuration-file)), maintained by the tray; you can edit it directly
- Uninstalling and upgrading work the same as for all users (see [Uninstalling](#uninstalling))
- If someone else then installs Airhand for all users, the copy installed just for you stops running (two hosts would run at the same time) and no longer starts when you sign in, and asks whether to uninstall it. This also happens while it's running: its host stops as soon as it notices

### Virtual display

When installing for all users, the installer asks whether to install the **virtual display driver** (from the open-source [Virtual Display Driver](https://github.com/VirtualDrivers/Virtual-Display-Driver) project, MIT license, shipped with the installer). It stays disabled and shows nothing until the host needs it for one of these features:

- **Remote control with the monitor switched off**: many monitors (DisplayPort ones especially) disappear from Windows when switched off, leaving no desktop to capture. With the driver, whenever a controller is connected and no monitor is on the desktop (switched off, unplugged, or none at all), Airhand turns on a virtual display at the resolution of the monitor that was there; the controller's picture moves to it a few seconds later. It turns off again once a monitor is back, or 30 seconds after the last controller disconnects
- **Physical display isolation**: an optional [privacy method](#privacy-mode). Local monitors lose their signal and the local keyboard and mouse stop working. The privacy screen doesn't need the virtual display driver
- **[Multiple virtual displays](#multiple-virtual-displays)**: add monitors to a regular remote desktop, each with its own resolution, scale and position
- **[Wireless second display](#wireless-second-display)**: adds a monitor for the controller without turning off this computer's displays

On a computer with multiple GPUs, Airhand prefers a GPU that can encode AV1 in hardware, then HEVC, and lets the driver choose if neither works. On the host, go to **Settings → This device → Virtual display GPU** to pick a GPU, **Automatic** or **Driver default**. Airhand saves the choice automatically and applies it the next time the virtual display is enabled, without interrupting the current session or changing which GPU drives a physical monitor.

Also, while a controller is connected Windows doesn't turn the screen off or go to sleep for lack of keyboard and mouse activity (this part doesn't need the driver): with the screen off the picture freezes, and on computers with Modern Standby, screen off means standby and the connection drops. Closing a laptop's lid or pressing the power button still puts it to sleep; to control a laptop with its lid closed, choose "Do nothing" under Power Options → Choose what closing the lid does.

- **Installing**: asked once on the first install for all users (not again on upgrades). After you choose Yes, Windows may also ask whether to install device software from "SignPath Foundation" (the driver isn't signed by Microsoft): choose Install. If you skipped it, run `"C:\Program Files\Airhand\airhand.exe" --install-vdd` as administrator later (then quit Airhand from the tray and open it again); it isn't available when installed just for you (turning the device on and off needs administrator rights)
- **Uninstalling**: uninstalling Airhand has a page with "Also remove the virtual display driver", unticked by default (if you keep it, reinstalling doesn't need it again). It's disabled either way, so no extra display is left. You can remove a kept driver later in Device Manager under "Display adapters" (tick "Delete the driver software for this device")
- If another program (Sunshine, for example) already installed a Virtual Display Driver on this computer, Airhand leaves it alone, and these features are unavailable
- The driver's settings are in `%ProgramData%\Airhand\VirtualDisplay`, maintained by Airhand

A bare `airhand.exe` doesn't run without being installed: release builds ask you to run the installer. Debug builds (`npm run tauri dev`) run the host inside the tray process, like on macOS and Linux, with `config.toml` next to the program (`client/src-tauri/target/debug/`)

## Updates

Released builds of Airhand check GitHub Releases ([sqlpxc/airhand](https://github.com/sqlpxc/airhand/releases)) for new versions, tell you when there is one, and download and install it with one click. These options are under **Settings → Updates** in the main window (for Android and iOS see [Android](android.md#updates) and [iOS](ios.md#updates)):

- **Channel**: **Stable** (the default) only updates to released versions; **Pre-release** also updates to versions being tested (`-rc.N`, marked Pre-release on GitHub): new features sooner, possibly unstable. Updates only go forward: switching from pre-release back to stable doesn't downgrade, you get the next stable version that's newer than yours
- **Check automatically** (on by default): a minute after starting, then every 6 hours; **Check for updates now** works any time. It uses GitHub's API without signing in (60 requests per hour per IP). If GitHub needs a proxy, set `HTTPS_PROXY`; on Windows the system proxy settings work too
- **Update proxy** (builds with an update public key): **GitHub (direct)** by default. If GitHub is unreachable, choose **GH-Proxy** (`https://gh-proxy.org/`) or a **Custom** HTTPS prefix. The proxy must accept both `https://api.github.com/…` and `https://github.com/…/releases/download/…` appended to the prefix. Checks, signed manifests and installer downloads go through it; release pages still open on GitHub. Use a service you trust: it can see your IP, version and platform, and may serve stale results or hide updates
- **When there's a new version**: "Update to vX.Y.Z" shows in the tray menu, in the tray icon's tooltip and as a dot on the main window's gear. Nothing installs by itself: installing stops Airhand, which ends the remote control sessions in progress (controllers reconnect afterwards)
- **Installing**: builds with an update public key verify the publisher signature on `Airhand-update.json` and check the installer size and SHA-256, even when connecting directly. Missing or invalid manifests and mismatched installers stop the update. Builds without a key connect directly and use GitHub's SHA-256 (or `SHA256SUMS.txt`):
  - Windows: the installer runs in passive mode (a progress bar, no questions) and upgrades the existing installation the same way it was installed. Installed for all users, it needs administrator rights, so User Account Control asks (you can answer it remotely too); the tray reopens afterwards
  - macOS: the new version replaces `Airhand.app`, and Airhand reopens. The app must be somewhere you can write to (the Applications folder of an administrator account is fine), otherwise you're asked to download it yourself. Releases are ad-hoc signed, so macOS can't carry permissions over to a new version. The updater clears the old entries after Airhand quits and before the new version opens. This removes Airhand from the lists, and you'll need to allow screen recording and Accessibility again. When updating by hand, clear the old entries yourself as shown in step 2 of [Uninstalling](#macos)
  - Linux (deb): installed with `pkexec apt-get install` (a dialog asks for an administrator password), then Airhand reopens
  - Copies that can't update themselves (debug builds, not installed from a package): Update opens the release page to download it yourself
- The channel, proxy and automatic checks are saved as `update_channel`, `update_proxy` and `check_updates` in `config.toml` (shared by all accounts when installed for all users). Downloads go to the temporary folder and are deleted on a later start
- Only released builds (built by GitHub Actions) check for updates; your own builds don't by default and have no update options, see [Building → Updates](building.md#updates)

## Configuration file

Settings are saved in `config.toml` (with comments). On Windows, an optional privacy image is stored alongside it. Settings → About in the main window also shows where the configuration file is:

| System | Location |
|---|---|
| Windows | The install directory: `C:\Program Files\Airhand\config.toml`, or `%LOCALAPPDATA%\Programs\Airhand\config.toml` when installed just for you (next to the program for debug builds that aren't installed) |
| macOS | `~/Library/Application Support/app.airhand.client/config.toml` |
| Linux | `$XDG_CONFIG_HOME/airhand/config.toml`, by default `~/.config/airhand/config.toml` |

The main window size (`window-size.json`), floating toolbar preferences (`toolbar.json`) and Home wallpaper (`wallpaper`) are saved per user under `%LOCALAPPDATA%\app.airhand.client\` on Windows or alongside `config.toml` on macOS and Linux. Resetting the wallpaper deletes the `wallpaper` file.

| Key | Description |
|---|---|
| `server` | Relay server `host:port`; without it, the address built into the program. Can also be changed in Settings → Server (see "Relay server" under [Controller](#controller)), taking effect right away; changing it back to the built-in address removes this line |
| `server_fp` | Relay certificate fingerprint; `""` means no fixed fingerprint: the server's certificate is remembered on the first connection (`[server_trust]`) and a different one is refused later; without it, the built-in fingerprint. Can also be changed in Settings → Server, as above |
| `[server_trust]` | Written by Airhand: the relay's certificate fingerprint remembered on the first connection (when no fingerprint is set). Delete it if the relay really gets a new certificate, or enter the new certificate's fingerprint in Settings → Server |
| `[[relay]]` | One entry for each additional relay in the desktop controller (up to 16). Set `server` to `host:port`, with an optional `name` and pinned `fingerprint`. Without a pin, Airhand saves the first certificate fingerprint as `remembered` in this entry |
| `autostart` | Windows: start with Windows, or when you sign in when installed just for you (also in Settings → This device). macOS: a record of Open at login; System Settings is what counts, so editing only this line has no effect. Without it, Open at login hasn't been turned on by default yet (see above) |
| `language` | UI language, `"zh"` or `"en"`: written when you pick one in Settings (see [Language](#language)). Without it, the system language. On Windows installed for all users it applies to every account on the computer (the file is shared) |
| `play_remote_sound` | Controller: play remote sound locally on new connections. Defaults to `true`. Change it in Settings → General |
| `privacy_mode` | Windows, macOS: allow [privacy mode](#privacy-mode), `true` by default. `false` blocks both manual and automatic activation, overriding `privacy_on_start` |
| `privacy_on_start` | Windows, macOS: try to enable privacy mode when remote desktop control begins, `false` by default. Set together with `privacy_mode` in Settings → This device → Privacy mode |
| `privacy_saver` | Windows: `true` for the privacy screen, `false` for physical display isolation. Defaults to the privacy screen on Windows 10 2004 or later and isolation on earlier versions. Saved choices are preserved |
| `usb_keyboard_mouse` | Windows host: `true` by default to prefer USB HID. Set to `false` to skip attaching a virtual keyboard and mouse, including with the privacy screen |
| `privacy_saver_usb` | Windows privacy screen: only applies when `usb_keyboard_mouse` is on. `true` allows USB HID and local input when ready. Defaults to `false` (block local input). Doesn't affect physical display isolation |
| `virtual_display_gpu` | Windows: the GPU that renders the [virtual display](#virtual-display), selected in Settings → This device. Omit or leave blank for automatic selection. When editing by hand, put the full DXGI name (case-insensitive) before the first table (such as `[code]`), e.g. `virtual_display_gpu = "NVIDIA GeForce RTX 4080"`. Set it to `"default"` to let the driver choose. If the name doesn't match, Airhand logs a warning and lets the driver choose |
| `theme` | The main window's appearance: `"system"`, `"light"` or `"dark"` (default), written when you switch it in Settings → General |
| `lock_on_end` | Lock the screen when the remote control ends (see [Host](#host-default)): written when you switch **Lock the screen when remote control ends** in the tray menu or Settings → This device. Without it Airhand doesn't lock the screen (`false`) |
| `remote_terminal` | Allow the [remote terminal](#remote-terminal): written when you switch **Allow remote terminal** in Settings → This device. Without it, allowed (`true`) |
| `host_view_only` | Allow viewing only. Defaults to `false`. When on, overrides individual permissions such as `remote_terminal` |
| `terminal_shell` | The shell in the [remote terminal](#remote-terminal). On Windows a whole command line (for example `'"C:\Program Files\Git\bin\bash.exe" --login -i'`), on macOS / Linux the shell's path (for example `"/bin/zsh"`). Without it: PowerShell 7 (if installed) or Windows PowerShell on Windows, the signed-in user's own shell on macOS / Linux. Restart Airhand after changing it |
| `prevent_sleep` | macOS: prevent automatic sleeping (see "Lock screen and sleep" under [Host](#host-default)): written when you switch **Prevent automatic sleeping** in the menu bar or Settings → This device. On a power adapter the Mac then doesn't sleep when idle or with the lid closed. Without it the Mac sleeps as usual (`false`) |
| `pause_awdl` | macOS: pause AirDrop during remote control (see "Periodic stutter over Wi-Fi" under [Host](#host-default)): written when you switch **Pause AirDrop during remote control** in the menu bar or Settings → This device. Without it nothing is paused (`false`). Setting it to `true` by hand doesn't install the helper; turn it on in Airhand |
| `update_channel` | The [update](#updates) channel: `"stable"` or `"prerelease"`, written when you switch it in Settings → Updates. Without it, stable |
| `update_proxy` | HTTPS [update proxy](#updates) prefix, e.g. `"https://gh-proxy.org/"`. Empty or omitted means direct GitHub access. Only used by builds with an update public key |
| `check_updates` | Check for updates automatically, written when you switch it in Settings → Updates. Without it, `true` |
| `wayland_mode` | Linux host: `"portal"` (ask each time, default), `"remember"` (save portal approvals), or `"wlr"` (native sharing of all screens). Set before the first table and restart after manual edits. Portal tokens are stored in the corresponding `[[paired]]` entries. Do not share your config file |
| `hw_encoder` | Linux: hardware encoder backend (`"auto"`, `"vaapi"`, `"nvenc"`, or `"software"`). Without it, `"auto"` (prefers the GPU driving the active display). Can also be overridden with `AIRHAND_HW_ENCODER`; restart Airhand after editing |
| `vaapi_device` | Linux: specific VA-API DRM render node (e.g. `"/dev/dri/renderD128"`). Without it, Airhand selects the display-owning non-NVIDIA render node. Can also be overridden with `AIRHAND_VAAPI_DEVICE`; restart Airhand after editing |
| `[code]` | This computer's control code, and the secret that gets it back. Delete `code` and `secret` to get a new code |
| `[host]` | Maintained by Airhand: this computer's end-to-end identity as a host (`key`), the pairing code and whether pairing is paused, all stored encrypted. Deleting `key` creates a new identity: controllers that connected before will warn that this computer's identity changed |
| `[[paired]]` | Maintained by Airhand: paired controllers (public key, name, when they paired); they connect without the pairing code. Delete an entry to forget that controller |
| `[controller]` | Maintained by Airhand: the main window's (the controller's) end-to-end identity (stored encrypted, one per account on Windows). Paired computers recognize this controller by it; delete it and you'll have to pair again |
| `[[device]]` | **My devices** on Home: names, quality, automatic privacy mode `auto_privacy` and host speaker mute `auto_host_mute` (both off by default), view style `view_style`, virtual display settings `virtual_display`, last connection time, public key `host_key` and resume token are stored per relay address `server` and control code `code`, up to 50 devices in total. To add one by hand, write the 6 digits as `code`. Older entries without `server` belong to the primary relay |

- Restart Airhand after editing settings by hand (Quit, then open it again); settings changed in the main window's Settings take effect right away. Airhand keeps your edits and comments when it saves the code or devices
- **Deleted by accident** (the file or the whole directory): it's recreated with the default settings at startup, and within a few seconds while running. If the running app has a copy of the previous configuration, it restores settings including this computer's control code, the server address and fingerprint, autostart (on macOS, the record of Open at login), the UI language, privacy policy and method, end-to-end identities, paired controllers and My devices
- A control code is enough to control its computer, so treat it like a key. On macOS / Linux only your account can read and write the file (mode 600, directory 700). On Windows the file is in the install directory, readable by every account on the computer when installed for all users: this computer's secret is encrypted with DPAPI for the SYSTEM account (your account when installed just for you), and the codes in My devices with the Windows account that saved them, so other accounts and other computers can't read them (each account on the same computer only sees its own devices)
- Windows removes it when uninstalling; on macOS / Linux it stays after the program is removed (as is customary there), so remove it too, see [Uninstalling](#uninstalling)

## Uninstalling

After these steps nothing of Airhand is left on the computer (except two things on macOS that the system protects and Airhand can't remove, see the end of [macOS](#macos)). The configuration file holds this computer's control code and the codes of the computers in My devices (they work like keys), so do delete it if you stop using Airhand.

### Windows

Settings → Apps → Airhand → Uninstall. The uninstaller stops and removes the Airhand service (when installed just for you, it closes the tray instead) and the startup entry (including whether it was enabled or disabled under Startup apps in Task Manager; otherwise it would still be disabled after reinstalling), and deletes the install directory (including `config.toml`), the registry keys the installer wrote, the Windows Firewall rules added for `airhand.exe`, and the console's temporary directories. Nothing else to do by hand.

If the [virtual display](#virtual-display) driver was installed, a page before the confirmation offers "Also remove the virtual display driver", unticked by default: unticked keeps the disabled driver (with the record that recognizes it, `HKLM\SOFTWARE\Airhand\VirtualDisplay`, and its settings in `%ProgramData%\Airhand\VirtualDisplay`) for a later reinstall; ticked removes it too.

The [virtual USB device driver usbip-win2](#gamepads), if it was installed with Airhand, is a separate program and stays when Airhand is uninstalled; uninstall USBip under Settings → Apps if you no longer need it (all USB devices disconnect for a moment, and it recommends restarting afterwards).

(Choosing "uninstall the old version first" during an upgrade isn't an uninstall: `config.toml` is kept, see [Windows installation](#windows-installation).)

### macOS

macOS apps have no uninstaller, and moving the app to the Trash only removes the program itself. Besides the program, Airhand leaves these behind on macOS (in the order they're removed):

| Item | Where | Notes |
|---|---|---|
| Incomplete file transfer | `.airhand-receive-<random ID>` in the selected folder, referenced by `pending-receive-<random ID>` in the configuration directory | Cancelling, quitting or uninstalling cleans up partial transfers and keeps completed items. After a forced quit, cleanup runs at the next launch. Reconnect any drive removed during a transfer first. |
| Helper that pauses AirDrop | `/Library/PrivilegedHelperTools/app.airhand.awdl`, `/Library/LaunchDaemons/app.airhand.awdl.plist` | Only there if you turned on **Pause AirDrop during remote control**. Owned by root, so removing it needs an administrator password: uninstalling from the menu asks for it. If `/Library/PrivilegedHelperTools` was created by the install (nothing from other programs is in it), it goes too. The `app.airhand.awdl` entry under System Settings → General → Login Items & Extensions → Allow in the Background is kept by macOS; it usually disappears once the files are gone, sometimes only after a restart |
| Airhand Microphone | Core Audio input device and its tap | Removed on quit. Startup and the uninstall menu also remove this user’s objects after a forced quit. |
| Open at login | System Settings → General → Login Items ("Login Items & Extensions" on some versions of macOS), under both "Open at Login" and "App Background Activity" | Has to be unregistered by Airhand itself: if you delete the app first, a dead Airhand entry stays in both places |
| Permissions | System Settings → Privacy & Security: Screen & System Audio Recording, Accessibility and so on | Can only be cleared while the app is still there; once it's deleted macOS can't find it any more |
| Configuration | `~/Library/Application Support/app.airhand.client/` | Holds the control codes, so be sure to delete it |
| Caches macOS created for it | `*app.airhand.client` in the system's cache and temporary directories (`getconf DARWIN_USER_CACHE_DIR`, `DARWIN_USER_TEMP_DIR`) | Created by Metal and WebKit under Airhand's name; mostly empty, at most a small GPU shader cache. WebKit's ones in the temporary directory can't be removed, see the end |
| Crash reports | `~/Library/Logs/DiagnosticReports/airhand-*.ips`, `~/Library/Application Support/CrashReporter/airhand_*.plist` | Only there if Airhand has crashed |
| Menu bar icon settings | `~/Library/Preferences/app.airhand.client.plist` | Airhand doesn't use this file and it normally doesn't exist: macOS writes it when you ⌘-drag the menu bar icon (its position) or turn it off in System Settings → Menu Bar (hidden). If it stays, the icon is still hidden after installing Airhand again |

**Uninstalling from the menu**: click the Airhand icon in the menu bar and choose **Uninstall Airhand…**. After you confirm, it removes everything in the table in that order (skipping what the system protects, see the end), moves Airhand to the Trash and quits; empty the Trash to delete it for good. If an item didn't work out, the final message lists it; finish it with the matching command under "Uninstalling by hand" below.

**Uninstalling by hand**: if Airhand won't open, or you'd rather do it yourself. The first two steps have to come before the app is deleted, **in this order**.

1. In Airhand's Settings → This device, **turn off "Start when you sign in"**, then choose **Quit Airhand** from the menu bar icon's menu (older versions don't have this option and never registered a login item, so just quit).
2. Open Terminal and clear the permissions (only Airhand's):

   ```bash
   tccutil reset All app.airhand.client
   ```

   It should say `Successfully reset All approval status for app.airhand.client`. If it says `No such bundle identifier`, the app is already gone, see "Already deleted the app" below.
3. If the app was force-quit during a transfer, reopen it once to clean up and then quit. For manual cleanup, `find "$HOME/Library/Application Support/app.airhand.client" -maxdepth 1 -type l -name 'pending-receive-*' -exec readlink {} \;` shows the hidden folder for that transfer. You can remove that folder in Finder. Keep the completed files alongside it.
4. Delete the rest and the program:

   ```bash
   rm -rf ~/Library/Application\ Support/app.airhand.client
   find "$(getconf DARWIN_USER_CACHE_DIR)" "$(getconf DARWIN_USER_TEMP_DIR)" -maxdepth 1 -name '*app.airhand.client' -exec rm -rf {} + 2>/dev/null
   find ~/Library/Logs/DiagnosticReports ~/Library/Application\ Support/CrashReporter -maxdepth 1 -name 'airhand[-_]*' -delete 2>/dev/null
   defaults delete app.airhand.client 2>/dev/null; rm -f ~/Library/Preferences/app.airhand.client.plist
   rm -rf /Applications/Airhand.app ~/Applications/Airhand.app
   ```

   If you turned on **Pause AirDrop during remote control**, also remove its helper (this needs an administrator password; on `bootout` it resumes AWDL if it had paused it, then exits; the last line only removes the directory if it's empty):

   ```bash
   sudo launchctl bootout system/app.airhand.awdl
   sudo rm -f /Library/LaunchDaemons/app.airhand.awdl.plist /Library/PrivilegedHelperTools/app.airhand.awdl
   sudo rmdir /Library/PrivilegedHelperTools 2>/dev/null
   ```

   The first block has one line per item: the configuration, the caches macOS created for it, the crash reports, the menu bar icon settings and the program. Instead of the last line you can also drag Airhand from the Applications folder to the Trash (and empty it). `find` runs into other apps' protected directories; those errors are silenced and don't affect the result. The menu bar icon settings are first deleted through the system's preferences service (`defaults delete`), which leaves an empty file behind for `rm` to delete.

**Check**: if these commands print nothing except WebKit's empty directories in the temporary directory (they can't be removed, see the end), and neither System Settings → General → Login Items (including `app.airhand.awdl` under Allow in the Background, which may need a restart to disappear right after removal) nor Privacy & Security → Screen & System Audio Recording / Accessibility lists Airhand, it's all gone.

```bash
ls -d ~/Library/Application\ Support/app.airhand.client ~/Library/Preferences/app.airhand.client.plist /Applications/Airhand.app ~/Applications/Airhand.app 2>/dev/null
ls -d /Library/PrivilegedHelperTools/app.airhand.awdl /Library/LaunchDaemons/app.airhand.awdl.plist 2>/dev/null
find "$(getconf DARWIN_USER_CACHE_DIR)" "$(getconf DARWIN_USER_TEMP_DIR)" -maxdepth 1 -name '*app.airhand.client' 2>/dev/null
find ~/Library/Logs/DiagnosticReports ~/Library/Application\ Support/CrashReporter -maxdepth 1 -name 'airhand[-_]*' 2>/dev/null
```

**Already deleted the app** (without steps 1 and 2 first): put Airhand.app back where it was (for example drag it from the downloaded `.dmg` into the Applications folder again), open it, and start again from step 1. macOS still remembers the login item, and turning it off in Settings removes both entries, under "Open at Login" and "App Background Activity". If you'd rather not install it again, remove them by hand: select Airhand under "Open at Login" in Login Items and click "−", do the same in Privacy & Security → Screen & System Audio Recording / Accessibility, then follow steps 3 and 4.

**What Airhand can't remove**: the system protects these two.

- WebKit's directories `com.apple.WebKit.*+app.airhand.client` in the system's temporary directory (only there if you've opened the main window): they're under System Integrity Protection (SIP), so nobody can remove them; deleting them says `Operation not permitted`, and uninstalling from the menu skips them. They're empty; every app that uses WebKit (Safari included) has directories like these there.
- On macOS 26 and later, the list of apps allowed in the menu bar (System Settings → Menu Bar → Allow in the Menu Bar) may still show Airhand. The system keeps that list in a protected file and offers no way to remove a single app from it; you can only reset the whole list as described below. It's only a record and does nothing if you leave it; if you install Airhand again and had turned it off there before, its icon won't appear in the menu bar until you turn it back on there.

**Resetting the menu bar app list** (optional, macOS 26 and later): the list is the `trackedApplications` entry in `~/Library/Group Containers/group.com.apple.controlcenter/Library/Preferences/group.com.apple.controlcenter.plist`. Once that entry is deleted and you've logged out and back in, the list is empty; apps with a menu bar icon are added again as they run, and deleted apps don't come back. This isn't something Apple provides, it edits the system's own file, and **it clears the choices for every app in the list**: menu bar icons you turned off will show up again, and you'll have to turn them off again in System Settings → Menu Bar.

1. Give Terminal Full Disk Access: turn on Terminal in System Settings → Privacy & Security → Full Disk Access (if it isn't listed, click "+" and add Applications → Utilities → Terminal), then quit Terminal and open it again. The file is in a protected directory and can't be read or changed without this.
2. Quit System Settings, then in Terminal back the file up and delete the entry:

   ```bash
   cd ~/Library/Group\ Containers/group.com.apple.controlcenter/Library/Preferences
   cp group.com.apple.controlcenter.plist ~/group.com.apple.controlcenter.plist.bak
   defaults delete "$PWD/group.com.apple.controlcenter.plist" trackedApplications
   ```

   Delete it with `defaults` rather than editing the file: the system's preferences service still has it cached, and an edited file may get the old contents written back.
3. Log out and back in (or restart), then have a look at System Settings → Menu Bar.
4. Turn Terminal off again under Full Disk Access.

To get the old list back: in a Terminal with Full Disk Access, run `defaults import ~/Library/Group\ Containers/group.com.apple.controlcenter/Library/Preferences/group.com.apple.controlcenter.plist ~/group.com.apple.controlcenter.plist.bak`, then log out and back in.

### Linux

```bash
sudo apt remove airhand     # stops the packaged app and releases its PipeWire microphone
rm -rf "${XDG_CONFIG_HOME:-$HOME/.config}/airhand"  # remove this user's configuration and pairings
```

There's no startup entry and no system permission to clean up on Linux. The tray icon's and the console's temporary directories (`$XDG_RUNTIME_DIR/airhand-run-*`, `/tmp/airhand-webview-*`) are deleted when Airhand quits, and the FUSE mount holding files copied on the other side (`$XDG_RUNTIME_DIR/airhand-clip/<pid>`) is unmounted then too; they're only left behind if the process was killed (they're cleaned up at the next start), and the system usually clears them when you log out or reboot. To clean up by hand (unmount first, then delete): `fusermount3 -uz "$XDG_RUNTIME_DIR"/airhand-clip/* 2>/dev/null; rm -rf "$XDG_RUNTIME_DIR"/airhand-run-* "$XDG_RUNTIME_DIR"/airhand-clip /tmp/airhand-webview-*`.

### Android

Uninstall the app in the system: the settings, saved devices and this phone's control code are all in the app's private directory, which the system deletes (see [Android → Where the data is stored](android.md#where-the-data-is-stored)); the accessibility service used for remote control goes with the app.

## Controller

Under **Connect to another device** on Home, choose **Remote desktop**, enter the other device's 6-digit control code (pasting `123 456` works), then click **Connect** or press Enter. To use this device as a second monitor, choose [Extend display](#wireless-second-display). For one window on Windows, choose [Remote app](#remote-app). For command-line access only, choose [Terminal](#remote-terminal). In the web console, **Recent connections** clears when you reload or close the page.

In **My devices** or **Recent connections**, a green dot means the device is online on the selected relay. Gray means it's known to be offline. No dot means the status is unknown, for example if the relay is disconnected or the reconnect token is no longer valid. Viewing the list doesn't start a session. You can still select an offline device to connect automatically when it comes back.

**View only**: choose this before connecting or click the eye in the remote desktop toolbar. Click again to resume control without disconnecting. On phones and tablets, use the session menu. You can watch the screen and remote pointer, listen to audio, change quality, select displays and go fullscreen. The session sends no keyboard, mouse, touch, shortcut or gamepad input. Clipboard and file sharing, microphone forwarding, privacy mode and wireless display extension are unavailable. Separate display windows and reconnects use the current mode.

If you see “Host allows viewing only”, only the host can lift the restriction. Older hosts require reconnecting to switch modes. Linux Wayland may ask for local permission again when switching to control.

Both devices need a version that supports this mode. Pairing works as usual. The host rejects control requests in this session, but a paired device can still open a separate control session. To control the device, reconnect using **Remote desktop**.

On desktop, the host keeps running, so this computer can still be controlled while you control others. Closing the main window only disconnects the connections in it, and Airhand keeps running in the tray.

- **Connection preference** in **Settings → Server** is saved on the controller for new connections and reconnects, without interrupting current sessions. **Automatic** (default) compares latency and favors direct when close. **Prefer direct** uses a stable direct path for video and audio even when the relay is faster, falling back if it drops. **Relay only** skips candidate exchange and hole punching entirely. Even on direct, the relay carries a copy of control messages.
- **Connection details**: click **Direct / Relayed** in the session toolbar. The label shows the actual media path, not whether punching succeeded. The panel distinguishes missing UDP probes, an incomplete direct handshake after receiving peer traffic, and a usable direct path when the relay is faster. Each path has its own latency measurement; the toolbar uses the first ping reply. The panel shows the address families seen by the relay, not IPs. In the web console the controller is the web service, not the browser. On mobile and TV, choose the preference in settings and check the session menu or status display for details.
- It works like a browser: **Home** is always on the left, and each connected computer gets a **tab** that you can drag to reorder and close (= disconnect) with × or a middle click. Click **+** (or Ctrl+T) to go Home and enter another control code. With two or more connections a **Multi-screen overview** tab appears
- **First connection to a computer or phone**: it asks for a pairing code (every host does), and the Home page shows a "Pairing code" field: enter the 6-digit pairing code shown there (a computer's Airhand Home page, a phone's Share screen tab in Airhand) and connect again (or paste all 12 digits at once: control code + pairing code). Once paired, it remembers this console
- **End-to-end encryption**: sessions are encrypted end to end, so the relay server can't see the screen or keystrokes. The console remembers a computer's identity the first time it connects; if the identity changes later (reinstalled, or someone impersonating it), the console warns and doesn't reconnect by itself. Once you've confirmed it was reinstalled, enter its current pairing code (from its Airhand Home page, or a phone's Share screen tab) to pair again. Hover the control code in the toolbar to see the **safety code**: if the remote device shows the same one (a computer under "controlling this computer" on its Home page, a phone in its list of who's watching), nobody is in between
- **My devices**: computers you connect to are saved in `config.toml`. Clicking a device always opens **Remote desktop** with the last quality settings, regardless of the connection type selected on the right. Click the terminal icon for quick access, or use **…** for View only, Open terminal, Extend display or Remote app, depending on the host OS. You can also rename or remove devices (with undo), and search when there are many. If one is offline, there's no error: its tab opens and waits, and connects as soon as it's back (using the saved reconnect token, which doesn't count as code guessing)
- Drag an empty part of the tab bar to move the window, or double-click to maximize. Click the server status (Online, Connecting or Offline) for **Settings → Server**. Click the gear or press Ctrl+, for **Settings**, including appearance, language, host options and updates. Esc or Back returns to where you were. Closing the window while connections are open (including from the taskbar or Alt+F4) asks first
- **Use multiple relays at once (desktop)**: in **Settings → Server → Add server**, enter `host:port` and optionally a name and certificate fingerprint. On Home, choose a relay under **Connect to another device**, then enter a code or select a saved device. Switching changes the target for new connections and the device list. Existing desktops, apps and terminals keep their own relay, including on reconnect and when reopening a tab. The same code on different relays identifies different devices. Close a relay’s tabs before editing or removing it. Removal deletes its certificate record and hides its saved devices until you add the same address again.
- **Primary server (this host)**: this computer registers only on the primary relay. Selecting a different relay on Home doesn't change its control code or interrupt incoming connections. To move the host, click **Change** next to the primary server in **Settings → Server**. Saving disconnects incoming sessions and the new server assigns a control code. **Restore defaults** fills in the built-in address and fingerprint. When installed for all Windows users, the service saves the server settings for the whole computer.
- **Certificate fingerprints**: preferably enter the 64 hex digits from the server log. If left blank, Airhand remembers the first certificate separately for each server and refuses a different certificate later. Click **Change** to compare it with the log and **Pin it**. See [Configuration file](#configuration-file).
- Shortcuts (when not controlling a computer): Ctrl+T go Home for a new control code, Ctrl+W close tab, Ctrl+, open / close Settings, Ctrl+Tab / Ctrl+Shift+Tab switch tabs, Ctrl+1–9, Ctrl+Shift+T reopen the last closed connection. While the remote screen has focus, every key goes to the remote computer
- Toolbar (like an address bar): remote name, control code, frame rate / bitrate / latency, encoder; displays ([Multiple displays](#multiple-displays)), **Quality**, shortcuts, clipboard (two-way sync / type as keystrokes), sound (mute / A/V sync), microphone (only when the remote computer can take it, see [Microphone](#microphone) below), privacy mode (Windows and Mac hosts only, see [Privacy mode](#privacy-mode) below), mouse (see [Mouse](#mouse) below), view style (fit window / actual size / local zoom), fullscreen, disconnect
- Scroll style: when the picture at actual size exceeds the window, choose one in the View style menu. The setting is saved on this computer and applies to all sessions
  - **Auto scroll** (default): the picture scrolls according to the pointer's relative position in the window
  - **Scrollbar**: scroll with the scrollbars only. Hover over the vertical scrollbar and use the mouse wheel to move up or down; hover over the horizontal scrollbar to move left or right
  - **Edge scroll**: the picture scrolls toward an edge while the pointer is within the edge area. In the desktop app, it scrolls by the distance the pointer moves into the area and the pointer returns to the inner side of the area, so scrolling continues even when the window is at the screen edge. The web console and Linux Wayland cannot move the system pointer; there the picture scrolls continuously while the pointer stays in the edge area, faster closer to the edge
- **Windows desktop app**: to use Win, Win+R or Alt+Tab in a window, open **Send shortcut → Send system shortcuts to remote**, select **When the remote screen has focus**, then click the picture. Clicking the toolbar or switching to another window returns shortcuts to your computer. You can also **hold Esc for one second** to release them, then click the picture to resume. This setting applies only to the current connection and its separate windows. The default is **Only in fullscreen**. Select **Never** to keep system shortcuts local even in fullscreen. If capture is unavailable, you can still send shortcuts from the menu.
- **If the Windows lock screen asks you to press Ctrl+Alt+Delete**, choose **Send shortcut → Ctrl + Alt + Del** in the toolbar. On a Windows controller, pressing the keys opens the local security screen even in fullscreen. The host needs [Airhand installed for all users](#windows-installation) and an active USB HID keyboard (requires usbip-win2). The shortcut won't work with software input or while privacy mode blocks local input.
- **Send shortcut → Swap Ctrl and ⌘ Command**: When controlling a Windows desktop from a Mac, turn this on to copy and paste with ⌘C and ⌘V (sent as Ctrl+C and Ctrl+V) and use Control as the Win key. When controlling a Mac, the same switch sends Ctrl+C as ⌘C and the Win key as Control. Menu shortcuts are unchanged. The switch is off by default and remembered per device in the desktop console; the web console forgets it on refresh.
- **Floating toolbar**: in a window or in fullscreen, hover over or tap the short line at the center of the top edge of the picture. Move away to hide the toolbar. Click the pin to keep it visible without resizing the picture; click again to restore auto-hide. Use the position button next to the pin or **Settings → General → Floating toolbar position** to choose the top, bottom, left or right edge. The console remembers both choices across remote desktops, terminals and separate display windows.
- In fullscreen the tab bar is hidden; click the remote name in the toolbar to switch to another connection without leaving fullscreen. By default the console tries to lock the keyboard while you control the remote screen in fullscreen, so system shortcuts such as the Win key and Alt+Tab go to the remote computer. The web console requires a browser with Keyboard Lock support and can only capture system shortcuts in fullscreen. On macOS fullscreen doesn't open a separate desktop Space, and the menu bar and Dock stay hidden (so they don't cover the toolbar or the remote taskbar; they come back while you're in another app); leave fullscreen with the toolbar button. The window's green button enters the system's own fullscreen, with the menu bar and Dock as usual
- **Playing games**: the default Auto mode locks the mouse by itself when the remote computer hides its cursor (turning the camera in a game); on a computer you mostly play games on, switch to Game mode, see [Mouse](#mouse) below
- Network hiccups reconnect automatically. If the user at the host disconnects you, the console says so and doesn't reconnect
- If the remote computer goes offline (shut down, asleep, network gone), the console shows "Waiting for the remote computer to come back" and reconnects as soon as it's back with its old code. It doesn't keep retrying in the meantime, and the server doesn't mistake the reconnects for code guessing
- A phone needs no one to tap anything once you're paired; it shows a notification with your device's name and the safety code when you connect. With a phone, the shortcut menu holds system actions such as Back, Home and notifications

**Quality panel**: presets from Data saver (720p / 24 fps / 1.2 Mbps) through Balanced (1080p / 30 fps / 4 Mbps), Smooth (1080p / 60 fps / 8 Mbps) and HD (1440p / 60 fps / 16 Mbps) to Original (native resolution / 60 fps / 30 Mbps), or set the resolution cap, frame rate (15–120), bitrate cap (0.5–100 Mbps), codec and adaptive bitrate yourself. Only codecs supported by both ends are selectable. The console falls back automatically if encoding or decoding fails. The toolbar shows the encoder actually in use.

**True color 4:4:4**: for small colored text and fine lines, select this option manually under **Quality & bandwidth → Codec**. Each pixel has its own color samples, so red strokes don't have to share color with a white background. Compression is still lossy. For best results use native resolution and 1:1 display. Requires a Windows or Linux host and a desktop or web console that can decode AV1 High. No AV1-capable GPU is required. Software encoding usually takes more CPU and bandwidth; switch back to regular AV1, HEVC or H.264 for smoother motion.

**RIV**: select **Quality & bandwidth → Codec → RIV** in the desktop or web console when connected to a Windows or Linux host. The option is disabled if either side lacks support. RIV favors lossless desktop updates and sends nothing for unchanged frames. It can encode a moving window separately, for example when watching a video next to a document. Detection is heuristic and the entire screen can switch to lossy video when the lossless update exceeds its budget. Lossless refers to the picture after scaling. On Windows x64, D3D11 + NVENC on the NVIDIA capture adapter tries AV1, HEVC and H.264 in that order, subject to decoder support. OpenH264 is available when the controller supports H.264. Without a shared video codec, the session stays lossless (`Lossless`), which may use more bandwidth and reduce frame rates during motion.

**View style menu**: to see the whole desktop in a small window while receiving a high-resolution stream, choose **Original** under **Quality**, then **Fit window (keep stream resolution)**. All view styles respect the resolution cap under Quality.

The desktop app remembers the view style and zoom level per device for both remote desktop and view-only sessions. The web console remembers them until you refresh or close the page. Remote apps and second displays don’t use this preference.

- **Fit window** (default): when the window is smaller than the remote screen, the host scales the picture to the displayed size to avoid scaling twice and save bandwidth. If you drag the window border, the resolution changes once you stop.
- **Fit window (keep stream resolution)**: the controller scales the entire picture to fit without stretching or scrollbars. Resizing the window doesn't change the stream resolution. This can use more bandwidth and decoding power than the default. Second display sessions already work this way, so they don't list this option separately.
- **Actual size (1:1)**: each received pixel maps to one local display pixel. If the picture exceeds the window, the scroll styles above apply.
- **Zoom to 50%, 75% or 150%–400%**: shrink or enlarge the picture locally by a fixed factor. Switching zoom levels keeps the center of the visible picture in view. Use the scrollbars if the picture still exceeds the window. As with 1:1, the window doesn't limit the stream resolution.

When the remote screen is larger than the requested resolution, the host scales it on the GPU when possible to keep latency low. CPU scaling is an automatic fallback.

QUIC retransmits lost video packets. If a frame takes too long, the host resumes from a reference frame already at the controller or sends a keyframe.

**Enhance (this device)**: Off / Low / Medium / High, off by default. When shrinking to fit the window or displaying at 50% or 75%, the controller automatically uses Lanczos3 resampling to reduce jagged edges on text and thin lines. Turn on Enhance to sharpen text after downscaling. When enlarging to fit the window, Enhance uses Catmull-Rom upscaling before sharpening. At 1:1 and fixed zoom levels above 100%, it sharpens the original picture only. Stronger settings can make compression artifacts more visible, so try Low at low bitrates.

This processing runs locally without changing stream resolution or using more bandwidth. The setting applies to all connections, but overview thumbnails are skipped. If WebGL2 is unavailable, the controller uses the browser's high-quality scaling without sharpening.

### Screen annotations

From the desktop app or web console, connect to a Windows, macOS or Linux (X11) desktop. Click the pencil **Annotate screen** beside **Quality**. Choose the pen, line, arrow, rectangle or ellipse and drag on the picture. You see a local preview as you drag. Release to show the mark on the host's screen. For arrows, drag from the tail to the point you want to highlight.

- Change the color or stroke width, or move the toolbar to the opposite edge. **Ctrl+Z** (**⌘Z** on Mac) undoes the last stroke. The trash button clears this session's marks.
- Drawing won't send clicks to the host. The person at the host can still use the windows underneath. Marks stay in place when windows move and don't modify files. Each stroke stays on the display it started on, including in separate display windows.
- Click **End annotation** or press **Esc** to clear the marks and resume control. During a drag, the first **Esc** cancels just that stroke. Switching displays, switching to view only or disconnecting also clears the marks.

Annotations aren't available in view only, privacy mode, remote apps or second display sessions. If the pencil is missing, check that both ends are up to date and that the host desktop is supported.

### Mouse

The mouse button in the toolbar (its icon follows the mode) picks how the mouse works. The choice is remembered per device, so the next connection to that computer uses it again:

- **Auto** (default): follows this computer's pointer, so the remote cursor is wherever you point, with no delay. When the remote computer hides its cursor (holding the right button to turn the camera in World of Warcraft, first-person games), the local pointer is locked to the picture and the mouse sends "how far it moved" instead, so it never stops at the edge of the screen; it's freed again when the remote cursor comes back (if a mouse button is held, once you let go, so turning the camera is never cut off halfway)
- **Desktop**: always follows this computer's pointer and never locks it. Use it when a program on the remote computer hides the cursor but shouldn't lock the mouse: videos, drawing, some design software
- **Game**: the local pointer stays locked and the mouse always sends "how far it moved"; the remote computer draws its own cursor into the picture, so what you see is exactly where its cursor is. Turning the camera and clicking the game's interface need no switching, and the pointer is locked only once (the browser's "press Esc to show your cursor" notice appears only then). The cursor arrives with the picture, a round trip behind your hand, and a low frame rate makes it less smooth, so a 60 fps quality setting works better. Also the mode to use when the remote computer is a Mac (it can't report a hidden cursor) or the game doesn't hide the cursor

While the pointer is locked, **hold Esc** (about a second) to free the mouse (in fullscreen the keyboard is locked, so a short Esc still goes to the remote computer, where games need it). In Auto mode it then won't lock by itself until your next click; in Game mode the mouse isn't sent to the remote computer until you click the picture again (a hint at the bottom says so), and that click only locks the pointer, it isn't sent, so nothing gets clicked in the game by accident. **Ctrl+Alt+Shift+M** switches Game mode on and off (off goes back to the mode you had before).

**Fullscreen pointer on Windows**: to avoid a frozen or missing pointer on some graphics drivers, the Windows desktop client draws the pointer locally over the remote desktop, floating toolbar and menus in fullscreen. It restores the system pointer when you exit fullscreen. This happens automatically in Auto and Desktop modes, independently for the main window and each popout.

Desktop clients respect explicit settings from earlier versions. To override the default, set `software_cursor = true` (always draw locally) or `false` (always use the system pointer) at the top level of `config.toml`. Remove the entry to restore automatic selection. Restart the client after editing.

**Show my cursor when the picture has one** (in the mouse menu, on by default): a Windows host draws its cursor straight into the picture while a window is being dragged or resized. On: this computer's cursor stays visible and follows your hand with no delay, next to the (slightly slower) one in the picture. Off: only the one in the picture is shown. Either way the mouse keeps working by position and isn't locked. Not used in Game mode. Applies to all connections and is remembered on this computer.

### Windows virtual display settings

Install Airhand for all users with the [virtual display driver](#virtual-display) on the Windows host and update both ends. In a session, choose **Virtual display** on the desktop or web toolbar, **Virtual display settings** on the main Android phone/tablet menu, or **Virtual display settings** in the iPhone/iPad session menu.

- **Desktop resolution** defaults to the host primary display. **Follow this screen** uses the controller screen’s pixel dimensions and orientation. **Custom** offers scaled presets or manual width and height (320–8192 each, at most 8192 × 4320 pixels total). Video quality limits only affect the stream.
- **Windows display scale** starts as close as possible to the host primary display’s scale before switching, or Windows’ recommendation if the primary scale is unknown. Choose the recommended value or 100%, 125%, 150%, 175% or 200% to resize text and controls independently of local zoom. Available steps depend on Windows and the resolution. Per-display scaling may be unavailable, especially with custom system scaling. Check the actual values reported in the menu.
- Choose **Apply to virtual display**. In a desktop session you can do this before enabling [physical display isolation](#privacy-mode). The same settings apply when filling in for a missing monitor. This does not enable privacy, modify physical displays or change the privacy screen. Active virtual displays try to switch in place. A headless display may briefly disconnect to add a new size. **Airhand won’t remove an isolated display to resize it**: a size missing from the driver’s list takes effect next time you enable isolation in this session. Turning isolation off makes the local desktop visible again.
- **Remembered per device**: the desktop app saves the resolution and Windows scale you choose when you click **Apply to virtual display** and restores them the next time you control that computer. Each controller keeps its own preferences. **Follow this screen** uses the current screen size. To reset, choose **Match host primary display** for both settings and apply. The web console remembers these choices until you refresh or close the page.
- Viewers and controllers sharing a display cannot make changes. Automatic restore waits for exclusive control and doesn’t turn on privacy mode. A [wireless second display](#wireless-second-display) doesn’t use these desktop preferences. Choose its resolution before connecting; you can adjust Windows scale separately in the session.

#### Multiple virtual displays

Connect to a Windows **Remote desktop** from the **desktop app or web console**. Physical monitors can stay on and privacy mode isn’t required. The host needs the bundled MttVDD 26.12.3 or later. If you only see single-display settings, update the host and check that you installed the new [virtual display driver](#virtual-display).

1. Choose **Virtual display → Add virtual display** on the toolbar. Select each display in the list to set its dimensions, Windows scale and position. For example, put a `1080 × 1920` portrait display to the right of a `2560 × 1440` display. You can add 1–4 displays, 320–8192 pixels per side, with a combined limit of 8192 × 4320 pixels.
2. Choose **Apply layout**. Each display is attached to the outer edge of the desktop in list order. With no physical displays the first virtual one becomes primary. These are separate monitors on one Windows desktop, so you can drag windows between them. Use the [display menu](#multiple-displays) to switch, open separate windows or view up to four physical and virtual displays together.
3. To remove one, select it, remove it and apply. **Remove all and use auto** clears the layout and restores the single-display behavior above. Displays are removed when control ends, with a grace period for reconnecting after a network outage. The layout is restored next time you control this device. The web console remembers it until you refresh the page.

Adding or removing displays or introducing a new size may briefly pause video. For **physical display isolation**, apply the layout before enabling isolation. Changes that require restarting the driver wait until isolation ends; **ending isolation makes physical displays visible again**. Viewers, multiple controllers sharing the desktop and sessions using the privacy screen cannot change the layout. Remove manually added displays before using a wireless second display.

### Wireless second display

Use a phone, tablet or another computer as an extra monitor. The computer's main screen, keyboard and mouse keep working, and each screen can show different windows.

1. **On the host computer**, keep the main monitor on. On Windows install Airhand for all users with the [virtual display driver](#virtual-display). Macs need no extra driver. Linux and mobile hosts don't offer this feature.
2. Choose **Extend display** on the connection page of the phone, tablet, desktop or web console. **Match this screen** uses the controller's pixel dimensions and defaults to **Auto-rotate**. You can also lock it to **Landscape** or **Portrait**. **Custom** offers both orientations at native resolution and smaller sizes with the same aspect ratio, or you can enter a width and height. For example, a `1080 × 2400` phone offers `2400 × 1080`, `1600 × 720` and their portrait equivalents. The resolution limit under Quality affects the video stream, not the size of the display.
3. Under **Second display position**, choose **Left**, **Right** (default), **Above** or **Below** to match where the device sits. If the computer has several monitors, the new display touches the outermost one on that side.
4. Enter the computer's control code or choose **Extend display** from a saved computer's menu. Pair the first time. After a few seconds you may see an empty desktop. Drag a window past the corresponding edge with the computer's mouse. On Windows you can also move a window with `Win + Shift + ←/→`.

**Move or rotate while connected**: Update both devices, then click **Extend display** in the desktop or web toolbar, or open the session menu on a phone or tablet. Change **Second display position**, switch orientation manually or choose **Auto-rotate**. Rotation swaps the width and height without changing the chosen side. The picture may pause briefly and windows may move. Choosing a custom preset or typing a size locks its orientation by default. To fine-tune the alignment, drag the display in **Settings → System → Display** on the computer (**System Settings → Displays → Arrange** on a Mac).

This session shows only the new display. Controllers using the same resolution can share it. Additional controllers use the existing position. Position and orientation are locked while sharing. The display goes away when the last controller disconnects. To change the long or short edge length, disconnect all second display sessions and connect at the new size. Automatic reconnects use the last confirmed size and position. Privacy mode ends the extension, except for the Windows privacy screen, which requires disconnecting the extension first. **Disconnecting still respects the host's lock-on-end setting**.

### Multiple displays

When the remote computer has more than one display, the toolbar has a display button. By default you see one display: pick another in its menu to switch. Turn on **Show all displays at once** at the bottom of the menu to see all of them together, arranged the way they are on the remote desktop (side by side, stacked or offset, just like over there) and scaled to fit the window. Whichever one the mouse is over is the display you're controlling, and moving from one onto the next works like on the remote computer; keyboard, clipboard and sound work as with a single display. Click a display in the menu to go back to just that one.

- Each display is its own video stream: encoded separately, with its own bitrate control and its own loss recovery, so one doesn't hold up another. The quality settings apply to each stream, so two displays take about twice the bandwidth (adaptive bitrate turns each one down when the network can't keep up). By default, each stream's resolution follows the size it's shown at in the window. Local scaling in the main window doesn't affect separate windows or overview thumbnails
- Up to 4 displays at once (a phone only has one)
- Plugging displays in and out on the remote computer is followed: a display that goes away disappears, and a new one is added while showing all displays
- Fullscreen, actual size (1:1, scrollable) and the overview thumbnails all work as usual; Enhance processes each display separately

**Separate windows**: when you have several screens too, you can put the remote displays in windows of their own, one window per local screen, each in full screen. Click the button next to a display in the display menu and it moves to a new window (the desktop app puts it on a screen the main window isn't on); the main window shows the rest. Use the new window's floating toolbar to enter fullscreen or move the display back to the main window. Closing the window also moves the display back.

- No extra connection: it's the same connection, that display's stream is just drawn in another window, so the bandwidth is the same as showing several displays at once
- With a single display shown you can still put another one in its own window (that adds a stream); at least one display stays in the main window
- The mouse and keyboard control the display in whichever window they're in; quality, sound, shortcuts and so on are in the main window's toolbar
- In a browser, allow pop-ups for the site

### Pasting screenshots and images

With clipboard sync on, take a screenshot **to the clipboard** or use **Copy image** after connecting. Between desktop apps (Windows, macOS and Linux/X11), the image transfers as soon as you copy it. Once it arrives, paste it directly into a chat, document or image editor. Copying a PNG in a file manager still copies **the file**, not its pixels.

Images are sent as lossless PNGs (up to 32 MiB encoded, 16,384 pixels per side and 64 MiB of RGBA pixels). The relay's file limit also applies when there is no direct connection. For larger images, save and copy the file instead. The web console, phones and older clients with file transfer receive `clipboard.png` through their existing file workflow rather than syncing a bitmap.

### Copying and pasting files

While clipboard sync is on (the clipboard button in the toolbar, on by default), files and folders can be copied and pasted too, in both directions: copy them on this computer and paste in the remote file manager, or copy them over there and paste here.

- Copying only sends a list; the transfer starts when you paste, and the progress bar and Cancel button are the pasting file manager's own. Nothing is transferred if you copy and never paste
- While the two ends have a direct path (see [How it works → Direct path](architecture.md#direct-path)) any size goes. When everything has to go through the relay server, one paste is limited to what the server allows (50 MiB by default, see `AIRHAND_MAX_FILE_SIZE` in the deployment guide), and you're told when it's over
- Files changed after you copied them can't be transferred: copy them again
- Shortcuts and symbolic links inside a folder don't bring along what they point to
- **Web console**: press Ctrl+V (⌘V on a Mac) on the remote screen to paste files copied locally, or drop files and folders on it. When the other side copies files a banner appears above the picture: click **Download** to fetch them (Chrome / Edge let you pick a folder to save into)
- **Android**: files copied on the other side go on the phone's clipboard, so you can paste them in other apps, and the notification can **Save to Downloads** (the only way for folders). To send files from the phone, use **Share → Send to the other device** in a file manager or the gallery, then paste on the other side
- **Receiving on a Mac**: copy files or folders on Windows or another connected device, then open **Airhand → Receive files to…** in the Mac menu bar. Pick a folder and click **Receive**. You can cancel from the same menu. Each top-level item appears once complete. Name conflicts get a numbered suffix. Files copied on the Mac can still be pasted in the other device’s file manager.

See [Known limitations](limitations.md) for the details.

### Play remote sound when connecting

To start quietly, turn off **Settings → General → Play remote sound when connecting** (on by default) in the desktop or web console. New connections won't request audio until you turn playback on. The desktop console saves this in `config.toml`, the web console in your browser.

**Sound → Play remote sound** in the toolbar affects only the current session, including reconnects. Remote apps still start with sound off. This setting doesn't change the host's speakers or turn on microphone forwarding.

### Mute host speakers

Choose **Sound → Mute host speakers** in the controller toolbar, or use the session menu on a phone or TV. Leave **Play remote sound** on to listen on your device only. Turning off playback or switching tabs won’t turn the host’s speakers back on.

**To mute a specific computer automatically**, choose **My devices → … → Mute host speakers when connecting** on the controller (off by default). On Android phones tap **⋮**; on iPhone or iPad long-press the device. In the web console, use **Recent connections**. Reloading the page clears this preference. It applies to new remote desktop control sessions only, not view-only, remote app, extended display or terminal sessions. Reconnects use the current session’s setting. Toggling mute in a session doesn’t change the saved preference.

Available with Windows 11 (build 20348 or later), macOS and Linux hosts, not in view-only or application sessions or on mobile hosts. It mutes the default output without changing the volume. If several controllers request mute, the original mute state is restored when the last one turns it off or disconnects.

**Sound may play briefly when connecting or reconnecting.** The controller waits for the host to report support before requesting mute. Before playing audio, check the Sound menu for confirmation and any errors. [Device limitations](limitations.md#general)

### USB video

Click the camera on the remote desktop toolbar. Both switches are off by default and reset on switching connections, disconnect or reconnect. Install the driver **where the camera should appear**: usbip-win2 on Windows, or `vhci-hcd`, `uvcvideo` and USB/IP attach privileges on Linux. The unprivileged `uinput` backend cannot attach cameras.

- **Send this computer’s camera** requires support on both ends and control permission. Choose **Airhand Camera** in the remote app. The controller captures and sends encrypted 720p video at up to 30 fps only while an app reads it. The desktop console skips the extra permission prompt, but your operating system may still ask for access. On the web, your browser manages camera permissions and needs a secure context and WebCodecs. Switching to view-only stops forwarding.
- **Use the remote screen as a local camera** is available on Windows and Linux desktop consoles. Add a Video Capture Device in OBS and choose **Airhand Screen** with device defaults. It includes the first remote display, not the toolbar, local pointer or other windows. The initial resolution is retained (up to 1080p60); later changes are scaled to fit. Minimizing the console does not pause the output. Decoded pixels stay local, with no second network stream.

Other apps with camera access can also read these devices. Allow a few seconds for first-time setup. Each direction can be used by one connection at a time. For voice, enable the microphone separately.

### Microphone

Send this device's microphone to the remote computer: programs there (meetings, voice typing, voice messages) hear you when they record from its virtual microphone. Forwarding is off by default, enabled per connection and only active while you're viewing that connection. On a computer, use the microphone button in the toolbar → **Send this computer's microphone**. The browser asks for microphone access the first time (the desktop console doesn't).

On [Android phones and tablets](android.md#remote-screen) and [iPhone or iPad](ios.md#remote-screen), open **Media → Audio** in the session menu and allow microphone access when prompted. Backgrounding the app, switching to view only or losing the connection turns forwarding off. Mobile hosts cannot receive a forwarded microphone.

- **Windows hosts** plug in **Airhand Microphone**, a virtual USB microphone that Windows drives with its own audio driver, through the same [usbip-win2](https://github.com/vadimgrn/usbip-win2) driver as [gamepads](#gamepads) (the Airhand installer offers it; the microphone menu says so when the remote computer doesn't have it, and there's no need to restart Airhand after installing it). Nothing else to install, no administrator rights, no sound settings changed. It's plugged in when you first turn on forwarding and is ready about a second later (about 6 s the very first time on a computer, while Windows sets it up). Turning forwarding off or switching to another connection doesn't unplug it, so a meeting app that chose it doesn't switch to the remote computer's own microphone: it just records silence. It's unplugged when you disconnect (30 s after a dropped connection that doesn't come back)
- In programs on the remote computer, choose "Microphone (Airhand Microphone)" as the recording device, or make it the default under Sound settings → Input there, so programs that use the default microphone (such as Windows voice typing, Win+H) hear you directly. Windows remembers it, so the choice sticks the next time it's plugged in
- Only one controller at a time. Desktop and web consoles can wait to take over when the other controller stops. On mobile, turn forwarding on once the microphone is free.
- **macOS 14.2+ and Linux with PipeWire** publish **Airhand Microphone** when forwarding starts. Choose it as the input in the remote app. macOS may ask for permission for that app to record system audio. Turning forwarding off or disconnecting removes the device. PipeWire also removes it when Airhand exits. After a forced quit on Mac, reopening Airhand or choosing **Uninstall Airhand…** cleans up any leftover device and tap.

### Privacy mode

Privacy mode hides the desktop locally and by default blocks the host keyboard and mouse while you keep controlling the computer. Linux and mobile hosts don't offer this switch.

**For a specific computer from this controller**, open **My devices → … → Start privacy mode when connecting** next to a Windows PC or Mac (off by default). On Android tap **⋮**; on iPhone or iPad long-press the device. In the web console, use **Recent connections**. Like the device list, this preference lasts only until you reload the page.

New remote desktop connections will request privacy mode using the host's chosen method. If you turn it off during a session, reconnecting won't request it again, but the next new session will. Turning off this preference doesn't override automatic activation on the host.

On the **Windows or Mac host**, go to **Settings → This device → Privacy mode**:

- **Turn on manually** (default): accepts per-device requests from the controller. You can also use the toolbar shield → **Privacy mode**. On a phone, tap the thin line at the edge of the picture and choose **Privacy mode**.
- **Turn on when remote desktop starts**: the host tries once when the first remote desktop controller confirms the connection. If you turn it off, joining from another device or reconnecting within the 30-second grace period won't turn it back on. Disconnect all remote desktop sessions normally and the next connection will try again.
- **Disallow**: turns privacy mode off immediately and prevents controllers from turning it on. Switching between manual and automatic leaves the current state unchanged.

View only, wireless display, remote app and remote terminal sessions don't trigger automatic activation. It won't disconnect an existing wireless display. **Automatic activation can fail**: a missing driver, missing permission or the desktop state may leave the screen visible without preventing the connection. Wait until the controller reports that privacy mode is on before doing anything sensitive.

On the **Windows host**, choose **Settings → This device → Privacy method**. Changes apply the next time you turn privacy mode on, without restarting Airhand:

- **Privacy screen** (default on Windows 10 2004 or later, no driver required): enable it on the unlocked desktop. A black window covers each monitor while you keep seeing the original desktop, without switching displays or changing resolution, refresh rate or layout. Disconnect any wireless display extensions first. **The lock screen and UAC secure desktop aren't covered**. The pointer and some system windows may also be visible. If Windows can't exclude the cover from capture, Airhand reports a failure rather than switching to a virtual display.
- **Physical display isolation** (default on earlier versions of Windows) requires Airhand installed for all users with the [virtual display driver](#virtual-display). The desktop moves to a virtual display. Local monitors lose their signal, hiding even the lock screen, UAC prompts and pointer. Switching takes a few seconds and may move windows.
- With **Prefer USB HID keyboard and mouse** enabled (requires usbip-win2) and Privacy screen selected, you can check **Allow USB HID keyboard and mouse with the privacy screen**. Windows input hooks can't tell virtual USB devices from local hardware. Once USB is ready, **the screen stays covered but the local keyboard and mouse also work**, and controllers see a warning. While USB is unavailable, waiting for reconnect or on the secure desktop, Airhand blocks local input and uses software input instead. Leave this unchecked if local input must stay blocked.
- With Privacy screen selected, use **Choose image** (PNG, JPEG or WebP, up to 32 MB). The image is centered and scaled to fit, with black behind transparent areas and in the margins. **Remove image** restores plain black. Airhand saves a local copy as `airhand-privacy.png` next to `config.toml`, shared across accounts for all-user installations. A missing or corrupt image falls back to black. Windows removes the windows and input hooks if Airhand quits or crashes.

**Mac hosts** require Accessibility permission for Airhand; otherwise the switch is disabled. You keep seeing and controlling the Mac's own displays, unchanged. At the Mac they go fully black (the backlight stays on), with a black window over each of them as well. The keyboard, mouse and trackpad (media keys and gestures included) are blocked. For what it can't block, see [Known limitations](limitations.md#macos).

**On both systems**:

- One switch per computer: several connected controllers see the same state, and any of them can turn it off
- **Turns off by itself** when the remote control ends (right away when you disconnect; after 30 seconds if your connection dropped and didn't come back). By default the remote monitors come back without Airhand locking the screen. If **Lock the screen when remote control ends** is on at the remote computer, Airhand locks the screen first (see [Host](#host-default)). When a connection drops and comes back, the console asks for privacy mode as part of reconnecting, so the remote screen doesn't show in between
- If the controller goes away without disconnecting (Airhand swiped away on the phone, for example), the remote computer notices the connection is gone after about 10 seconds. Then a key press or a click at the remote computer ends it right away instead of after 30 seconds; a press before it noticed counts too
- Someone at the remote computer can end it by disconnecting that computer from the network and pressing a key once the session has dropped, or by restarting it (on Windows Airhand restores the monitors when it starts; on a Mac they come back as soon as Airhand quits)

### Gamepads

Gamepads connected to the computer or phone you control from (Xbox, PlayStation, Switch Pro, the built-in pad of a handheld…) are plugged into the remote computer as wired **Xbox 360 controllers**: games see a real USB gamepad (XInput, DirectInput, Windows.Gaming.Input, SDL, Steam, evdev), and when a game makes it vibrate, your gamepad vibrates. On by default; each connection has its own switch.

- **Windows hosts** need [usbip-win2](https://github.com/vadimgrn/usbip-win2) (a free, open-source USB/IP driver, BSD license, signed by Microsoft; the [microphone](#microphone) uses it too) installed once, and **the Airhand installer comes with it**: when it isn't installed yet and the computer runs x64 Windows 10 1903 or later, installing Airhand asks whether to install it (also when installing just for you; Windows then asks for administrator rights). While it installs, the computer's USB devices disconnect for a second or two; usbip-win2 recommends restarting once afterwards
  - If you said No, running the Airhand installer again asks again; you can also install it from its [Releases](https://github.com/vadimgrn/usbip-win2/releases). Silent (`/S`) and passive (`/P`, used by updates) installs don't ask and don't install it; add `/USBIP` to the command line to install it without asking
  - It's a separate program (USBip under Settings → Apps): an existing installation is left alone, and uninstalling Airhand keeps it. No administrator rights are needed afterwards, and it also works for the lock screen and the system service. Airhand notices when it gets installed, no restart needed
- **Linux hosts** use the kernel's `vhci-hcd` when Airhand runs as root, otherwise `uinput`: Airhand needs access to `/dev/uinput`. Steam's controller rules (`steam-devices`) already grant it to the user at the seat; otherwise add a udev rule:
  ```bash
  echo 'KERNEL=="uinput", SUBSYSTEM=="misc", TAG+="uaccess", OPTIONS+="static_node=uinput"' | sudo tee /etc/udev/rules.d/60-airhand-uinput.rules
  sudo udevadm control --reload && sudo udevadm trigger --name-match=uinput
  ```
- **macOS, Android and iOS hosts** can't take gamepads (macOS has no way for an app to plug in a virtual gamepad)
- **Console** (desktop and web): the gamepad button appears in the toolbar once a gamepad has been used here (browsers only report gamepads after a button press). Its menu has the switch, says why when the remote computer can't take gamepads (for example "needs usbip-win2"), and lists the gamepads. Gamepads go to the connection you're viewing; switching tabs puts the remote gamepads back to rest
- **Android**: menu → **Keyboard & input** → **Gamepads**. On a TV, gamepads are sent too (play the computer's games on the TV); press **Select + Start** on the gamepad to open the menu, where the gamepad navigates as usual
- **iPhone / iPad**: menu → **Gamepads**
- **On-screen gamepad** (Android, iPhone / iPad): game keys can have gamepad buttons and sticks (the Gamepad (Xbox) template is a whole Xbox 360 controller). They count as one more gamepad of the phone: plugged in with its own number the first time you press one, unplugged when you turn game keys off or switch to a layout without them. When a game makes it vibrate, the phone vibrates (not if Vibrate on press is off in the layout). The switch above covers it too. See [Android → Game keys](android.md#game-keys)
- Up to four gamepads per controller. Buttons map by position (A at the bottom, as on an Xbox pad), whatever the labels on yours. When a gamepad is unplugged here, the remote one is unplugged too. If the connection drops, the remote gamepads stay plugged for 30 seconds so a reconnect doesn't make the game see them disconnect; disconnecting unplugs them right away

### Remote app

From the desktop or web console, control **one already-open window** on a Windows host. Both ends need an updated Airhand. The host needs Windows 10 (1903 or later) or 11 with Windows Graphics Capture support. Both installation types work. Sign in to Windows and unlock the host desktop first. Window capture runs as the signed-in user even with an all-users installation.

1. On Home, choose **Remote app**, enter the control code and pairing code if prompted, and select **Choose a remote app**. You can also use **… → Remote app** next to a saved Windows device. The window icon in a desktop session starts a **separate** app session, leaving that desktop connected.
2. Search by window title and click a result, or press Enter for a single match. Open an app on the host and click **Refresh** if needed. The desktop console defaults to **Open like a local app**, without a second title bar or an Airhand toolbar. On the web, **Open in a new window** uses a browser popup. Turn off the switch to use the tab instead. Blocked popups also fall back to the tab.
3. On desktop, drag a blank part of the app’s title bar to move the local window. For borderless apps, try dragging near the **top center** or **Alt-drag** anywhere. Dragging an edge resizes the actual remote window within the limits of the host work area and the app. For older hosts, fixed-size windows and maximized apps, this scales the picture proportionally instead. After minimizing the app you can restore it from the local taskbar.
4. Click a text field in the remote app and type with **your local input method**. Both consoles let you compose and select candidates locally and send only the confirmed text, without clipboard sync. Outside composition, arrow keys, Backspace and shortcuts still go to the remote app.
5. **The app’s × closes the remote window.** To keep the app open, choose **Move back to the main window** in the Airhand tab. Use **Switch app** to choose another window, or close the tab to disconnect. You can also open more app sessions for the same host.

An app session starts without streaming the desktop. It sends the list of window titles and sizes, then captures only the selected window, even if covered. You can restore a minimized remote window. Closing it, locking Windows or reconnecting requires a fresh selection, never a fallback to the desktop. Separate menus, dialogs and new windows aren't part of the picture; try selecting a titled dialog separately. Capture-protected windows may be unavailable or black.

**This is a viewing mode, not an access restriction.** The app still runs on the remote PC and shares its mouse, keyboard and foreground focus. If Windows denies activation, ask the host user to bring the window forward. System audio, clipboard sync and virtual peripherals are off for app sessions. Only pair with controllers you trust to access the whole device.

### Remote terminal

On Home, select **Terminal**, enter the control code and click **Open terminal** or press Enter. For a saved computer, click the terminal icon to the left of **…** or use **… → Open terminal**. The terminal opens in a new tab for command-line programs, builds or logs. Nothing is captured or encoded, so it uses next to no bandwidth, and the remote screen doesn't wake up.

- The terminal runs as the **signed-in user** on the remote computer, just like a terminal they open themselves (same `PATH`, home directory and settings): PowerShell 7 (if installed) or Windows PowerShell on Windows, their usual shell on macOS / Linux (as a login shell, so `~/.zprofile` and `~/.bash_profile` are read). To use another shell, set `terminal_shell` in the remote `config.toml` (see [Configuration file](#configuration-file)). When Airhand is installed for all users on Windows, the host is a system service (SYSTEM): it starts a helper process as the signed-in user to run the terminal, so it can't open one while nobody is signed in
- Authentication is the same as for remote control: only paired controllers can open one, the first time with the remote pairing code. The person at the remote computer can turn off **Allow remote terminal** in Settings → This device: terminal connections are then refused and open terminals end right away. In the Home page's list of who is controlling the computer, controllers with a terminal are marked "Remote terminal"
- **Copy and paste**: select text and press Ctrl+C (⌘C on macOS) to copy; without a selection Ctrl+C interrupts as usual. Ctrl+V (⌘V) or right-click pastes (right-click copies when text is selected). The toolbar changes the text size and has full screen
- **Disconnect without stopping work**: close the tab or controller window, or click Disconnect. Programs keep running on the host. Open Terminal on that computer again from the same controller to resume. If several terminals are detached, choose one by number or start a new one. Network drops still trigger automatic reconnection. The host keeps the latest 1 MiB of output per terminal in memory; older output can't be replayed
- **View on the host**: on Home under This device, click **View local terminals**. Switch by number and controller name, even after the controller disconnects. The viewer is read-only and doesn't take over input or resize the terminal
- **End a terminal**: exit the shell with `exit`, or choose **End terminal** in the controller toolbar or the host viewer and confirm. Disconnecting all controllers on the host, changing its control code, turning off remote terminals or quitting Airhand on the host also ends the terminals. They don't survive a host restart
- You can open several terminals on the same computer (one per tab). A phone can't be the remote side of a terminal (it has no shell to offer), but it can open one, see below
- With a lot of output (say, `cat` on a big file) the remote side only sends as much as the console has shown, so nothing piles up and Ctrl+C takes effect right away

**From a phone (Android / iOS)**: on the Remote tab, tap **Terminal** before entering the control code. In My devices, tapping a computer's name opens its desktop. For a terminal, tap the terminal icon next to the computer or choose **More → Open terminal**. The terminal opens in a native full-screen view:

- Tap **+** to open an independent shell (up to 8 per computer). Tap a tab to switch, hold it to rename, or use Ctrl+Tab / Ctrl+Shift+Tab on a physical keyboard. A green dot means new output. Switching keeps each tab's running programs and scroll position
- Tap the terminal to bring up the keyboard; Chinese and other input methods work as usual (the text being composed shows above the key bar). The key bar has Esc, Tab, ⇧Tab, Ctrl, Alt, the arrows, ^C, Home / End, PgUp / PgDn, a few symbols and F1–F12; Ctrl and Alt apply to the next key, tap twice to lock (Ctrl then `c` on the keyboard is Ctrl+C). A hardware keyboard works directly
- The keyboard doesn't resize the terminal: it covers the bottom and the terminal shifts up so the line with the cursor stays visible above it. Programs like claude or codex don't redraw every time the keyboard comes and goes
- Swipe, use an external mouse wheel or scroll with two fingers on a trackpad to see earlier output. Programs that request mouse input (such as Pi in fullscreen mode) receive wheel events; other full-screen programs receive arrow keys. Pinch to change the text size (remembered), long-press (or **Copy text** in the menu) for a page with the recent output where you can select part of it or copy it all. Paste is on the key bar and in the menu
- Back keeps the connection open. Use the home cards to switch computers. **Disconnect and keep all terminals** in the menu or **Disconnect** on the home card detaches all tabs on that computer. They resume automatically next time. **End terminal** ends only the selected tab

## Language

The main window and the tray menu are available in **English** and **Simplified Chinese**. By default the client follows the system display language: Chinese if it is Chinese, English otherwise. Switch any time under Language / 语言 in Settings → General. The choice is saved in `config.toml` (`language`) and used from then on; delete that line to follow the system language again.

Notices and errors from the other computer or the server are sent as message types, not text, so they always appear in **your** language. Logs (client and server) are always in English.
