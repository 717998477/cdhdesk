# Android (phones / tablets / TVs)

[← Back to README](../README.md) · [简体中文](android.zh-CN.md)

One APK (`android/`, see [building](building.md#android-apk)) for phones, tablets and TVs. The same app shows a different interface depending on how it's opened:

| Opened from | Interface | What it does |
|---|---|---|
| A phone / tablet home screen | Phone interface (three tabs) | **Control others**: watch and operate computers or other phones<br>**Be controlled**: share this phone's screen so others can watch and operate it |
| A TV home screen (Android TV / Google TV / TV boxes) | TV interface, everything works with the remote | **Watch only** (computers or phones); no control, can't be controlled |

On a TV, the phone entry point also switches to the TV interface.

## Phone: Remote

**Multiple servers**: in **Settings → Relay → Add server**, enter `host:port` and optionally a label and certificate fingerprint. Switch servers above the connection modes on **Remote**. Airhand remembers your selection and keeps devices and certificates separate, even when two servers use the same control code. Open sessions and reconnects keep their original server. **Share screen** always uses the primary server.

Tap a server in Settings to edit it or remove an additional server. Close its sessions before changing the address or fingerprint or removing it. Stop sharing before editing the primary server. Removing a server clears its certificate record; saved devices reappear when you add the same address again.

- Choose a connection type, then enter or paste a **6-digit control code**. The sixth digit starts the connection. Tap **Cancel** to stop it. If the field already contains a complete code, changing the mode won't retry it; tap **Connect** to try again. The remote screen opens once connected. Errors appear below the field.
- **Pairing code**: the first time you connect to a computer or a phone it asks for the 6-digit pairing code shown there (a computer's Airhand home page, a phone's Share screen tab; a dialog pops up, on TVs the keypad switches to the pairing code). Once paired, it remembers this phone. If a device's identity changed since the last connection (reinstalled, or someone impersonating it), you need to enter its current pairing code to pair again. Sessions are end-to-end encrypted: the relay server can't see the screen or what you type
- **My devices**: connected devices are saved automatically. Tap a name to open **Control** (view only for iPhones and iPads). The mode above applies to codes you type or paste. Tap the terminal icon next to a computer for a shell, or use **⋮ More** for View only, Open terminal or Extend display, depending on the host OS. You can also rename a device, copy its code or remove it (with undo). If a device is offline, you can wait or cancel.
- **Start privacy mode when connecting**: select this under **⋮ More** for a Windows PC or Mac. New control sessions request [privacy mode](usage.md#privacy-mode); view-only, terminal and extended display sessions don't. The host chooses the method and can refuse the request. Check that privacy mode is on before working.
- **Mute host speakers when connecting**: select this under **⋮ More** for a computer. New control sessions request [host mute](usage.md#mute-host-speakers) once the host reports support. Playback on your phone is unaffected.
- **Device actions**: use **⋮ More** to **lock the screen, restart or shut down** a paired computer. Check its name and code before confirming. Restarting or shutting down can lose unsaved work. On an Android device sharing its screen with remote input enabled, you can **lock the screen** (Android 9+) or show the **power menu**, not restart or shut down directly. iPhones and iPads do not support device actions.
  - Both devices need a version of Airhand that supports device actions. Requests don't open a desktop or terminal, wait for an offline device or retry after a disconnect. A receipt means the request was submitted; the OS can still block it, for example because of permissions or unsaved work. On a Mac, the first restart or shutdown request may ask for local permission to control System Events.
- A card at the top leads back to a session that's still running
- **View only**: choose this before connecting, or toggle it in the session menu. Watch and listen, adjust quality or switch displays without sending input or syncing the clipboard. You can't resume control while the host allows viewing only.
- **[Extend display](usage.md#wireless-second-display)**: use native pixels, scaled landscape or portrait presets, or a custom width and height. Choose **Left**, **Right**, **Above** or **Below** under **Second display position** on the connection page or in the session menu. In the session menu, tap **To landscape / To portrait** or enable **Rotate the second display with this device**.
- **Terminal**: select this before entering a code, or tap the terminal icon next to a saved computer to open a shell without streaming its screen. Back keeps the terminal running; tap the card at the top to return.

### Remote terminal

- **Tabs**: tap + to open an independent terminal (up to 8 per computer). Tap a tab to switch, hold to rename. Each tab keeps its own draft, command history and scroll position. Return home to open a terminal on another computer.
- **Direct input**: tap to type. Hold arrows to repeat. Tap Ctrl or Alt once for the next key, twice to lock, again to release. Fn opens navigation, shortcuts, symbols and F1–F12. In a short landscape window the header hides and the keyboard toggle moves to the end of the key bar.
- **Local editor**: tap the pencil to draft a command. Enter adds a line locally. Insert pastes the text; Run also sends Enter. Review text with line breaks or control characters before sending: pasting it alone may run commands. The editor remembers up to 40 short single-line commands run in this session, in memory only. Start with a space to skip history. Use direct input for sensitive text; it is never added to this list.
- **Output**: swipe to scroll, tap the down button to return to the bottom. Long-press or tap Copy to filter the last 2,000 lines, select text or copy all matching lines. On a physical keyboard use Ctrl+Shift+C / V to open the copy panel or paste. Pinch to change text size. See also [Remote terminal](usage.md#remote-terminal).

### Remote screen

**Swipe inward** from the thin line at the edge or tap it to open the translucent side panel. Drag the line up or down to reposition it, or hold to switch sides. Swipe outward, tap × or tap outside to close. Back returns to Quick first, then closes the panel.

Choose a category at the side and a tab at the top. **Quick** shows the device name, connection details and safety code, and gives access to the keyboard, sound, rotation, disconnect, input mode, fit screen (when zoomed) and privacy mode. Other actions depend on the device and connection mode:

- **Media → Quality**: choose a preset or tap a value to edit the resolution (short side 64–65535 px, 0 for native), frame rate (1–120 fps) or bitrate (0.1–100 Mbps). Also includes adaptive bitrate, codec preference, stats overlay and auto-rotate. Manual quality changes become the default. Actual output depends on the source, connection and decoder.
- Auto picks the first mutually supported format in order: AV1, HEVC, H.264. Decoder errors, missing output or persistent suspected black AV1 output after a refresh trigger a fallback for this session only. You can also pick H.264 manually.
- **Media → Audio**: sound, host mute and A/V sync. Switch monitors under **Media → Displays** when available.
- **Input → Pointer**: virtual mouse, mouse lock, local cursor, wheel and two-finger scrolling.
- **Input → Keyboard**: double-tap the edge line for the keyboard, shortcuts (system actions when controlling a phone).
- **Input → Clipboard**: send to the remote clipboard or type the text.
- **Game**: game keys and gamepads for computers. For phones, **Keys** controls the navigation bar instead.
- **Help**: gestures for the current input mode.

**Typing in VMware Workstation**: click inside the VM to give it keyboard focus. When the Windows host recognizes the guest console, it automatically converts text from the phone keyboard and **Type it in** to keystrokes. For text that requires an input method, such as Chinese, copy it on the phone, choose **Input → Clipboard → Send to the remote clipboard**, then paste inside the VM (usually `Ctrl+Shift+V` in GNOME Terminal). This requires [VMware clipboard sharing](limitations.md#windows).

Portrait or landscape: by default the screen follows how you hold the phone (the orientation sensor, even with the system's auto-rotate off); with "Auto-rotate screen" off in Settings it follows the remote picture (landscape for computers, portrait for a phone held upright). The menu can switch to the other orientation, which then stays for the rest of the connection. **Extend display** uses its own orientation setting on the connection page or in the session menu.

**Files**: files copied on the other side go on the phone's clipboard, so you can paste them in other apps, and the notification can "Save to Downloads" (the only way for folders). To send files from the phone, use **Share → Send to the other device** in a file manager or the gallery, then paste on the other side (this also works while the phone shares its screen: they go to the device controlling it). Copying only sends a list; the contents travel when you paste (see [Usage → Copying and pasting files](usage.md#copying-and-pasting-files)).

Switch between the two **touch input modes** in the main menu. Set the default in Settings → Input. Automatic uses trackpad for computers and touch for phones. The gestures are explained the first time each mode is used:

| Gesture | Trackpad (computers) | Touch (computers) | Touch (phones) |
|---|---|---|---|
| Slide one finger | Move the pointer (precise when slow, accelerated when fast) | Drag with the left button | Every finger is passed through: taps, long presses, swipes, pinch-to-zoom and multi-finger gestures all happen on the remote phone |
| Tap | Click; tap twice = double-click | Click under the finger | 〃 |
| Long press | Right-click on release | Right-click under the finger | 〃 |
| Hold, then slide | Drag with the left button (select text, move windows or files) | — | 〃 |
| Two-finger tap | Right-click | Right-click | 〃 |
| Two-finger drag | Scroll (natural; speed and momentum after lifting are in Settings, momentum is off by default) | Scroll | 〃 |
| Pinch | Zoom in, the view follows the pointer | Zoom / move the view | 〃 |
| Three-finger tap | Show / hide the keyboard | Same | 〃 (the keyboard is in the menu) |

To drag multiple files in trackpad mode, move the pointer over any selected file **without tapping first**. Hold for about 0.35 seconds, then slide. Lift your finger to drop the files. Devices with haptic feedback give a light tap when you can start dragging.

When the remote phone runs Android 7 (no continuous multi-finger gestures), only one finger is passed through and pinching zooms the local view.

After you pinch to zoom the local view, a moment after your fingers stop the app asks the remote side for a sharper picture (based on the zoomed size, rounded up to 720p / 1080p / 1440p / 4K, at most the remote screen's native resolution, a bit less if this device's decoder can't take it), and goes back to the quality setting's resolution when you zoom out. The bitrate cap stays the same: moving content may look a little softer than before, still content sharpens up within a few frames.

- In trackpad mode the pointer is drawn locally (with the remote shape), so it moves without lag; in touch mode a fading circle shows where you tapped
- **Keyboard**: the picture doesn't shrink: when it fits above the keyboard it moves up there, otherwise (landscape, or a phone held upright on the other side) the part around the pointer moves above the keyboard and follows the pointer, and everything moves back once the keyboard is hidden; in landscape the extra keys row is shorter and the stats overlay is hidden for the time being. A row of extra keys sits on top of the keyboard: Esc, Tab, Ctrl, Alt, Shift, Win (⌘ for Macs), arrows, Home / End, PgUp / PgDn, Del, F1–F12. Modifiers are sticky: tap once for the next key only, again to lock, again to release (tap Ctrl, then type c = Ctrl+C). While an IME composes (pinyin etc.) the text shows above the extra keys and is only sent once chosen
- When controlling a phone, **Back / Home / Recents** keys sit below the picture (can be turned off in Settings), and Input → Keyboard holds system actions: notifications, quick settings, screenshot, lock screen, power menu, volume (whichever the phone supports). For computers it lists shortcuts for the remote OS (Windows / macOS / Linux)
- When controlling a computer, the shortcuts can be changed: add your own key combinations; after tapping Edit, tap a name to change it and its keys, move shortcuts up or down, and delete the ones you added. The list is saved on this device separately for each remote OS (Mac uses ⌘C for Copy, Windows and Linux use Ctrl+C); built-in shortcuts added in later versions show up at the end
- With the keyboard open for a remote computer, **Shortcuts** at the right end of the extra keys row swaps the system keyboard for the same list as buttons (with the same Add and Edit), at the keyboard's height; it turns into **Keyboard**, which switches back. The extra keys stay above both
- A connected mouse and keyboard map directly to the remote mouse and keyboard. Over the picture the mouse shows just the remote cursor, without the system pointer on top; in Settings its wheel can be reversed, set to a speed (5%–200%) and to **Adaptive** (the default: a slow single notch moves half as far, spinning quickly speeds up to twice as far) or **Linear** (the same distance per notch), and **Smooth mouse scrolling** splits each notch into a few small steps about 16 ms apart (the same total; closer to a trackpad on a Mac). Some tablets (firmware on some Huawei MatePads) report the wheel as a one-finger swipe starting at the pointer; it is still sent as the wheel (one notch per 64 dp) rather than moving the remote pointer or clicking. Ctrl / ⌘ shortcuts on the keyboard go to the remote computer even while an input method is active, and keys still held are let go when the menu opens or the app goes to the background. When controlling a Mac, **Swap Ctrl and ⌘ Command** under Input → Keyboard makes the keyboard's Ctrl work as ⌘ and the Win key as Control (copy with Ctrl+C on a Windows keyboard); the extra keys row and the shortcuts in the menu don't change. It's off by default and remembered per computer, as in the desktop console
- **Physical touchpad**: slide one finger to move the pointer. When Android 14 or later recognizes a two-finger scroll, the pointer stays put and the content underneath scrolls using the mouse wheel settings
- **Games**: when the remote computer hides its cursor (turning the camera in a game), trackpad slides and touch drags send how far you moved instead of a position, so the camera turns smoothly and doesn't stop at the edge of the picture; a connected mouse is captured (Android 8+). **Mouse lock** under Input → Pointer does the same all the time, e.g. for Macs, which can't report a hidden cursor. For games played with the keyboard, see game keys below
- **Privacy mode**: available from the main menu on supported Windows and Mac hosts. For automatic activation, choose **Settings → This device → Privacy mode → Turn on when remote desktop starts** on the **host computer**. Wait until the switch reports that privacy mode is on. Failures also appear at the top of the picture. See [Usage → Privacy mode](usage.md#privacy-mode)
- **Stats overlay** (Settings → Media, off by default): above the picture it shows the path (direct / relayed), video format, frame rate, resolution, bitrate, decoder (hardware / software) and how long a frame takes to decode, latency, jitter (how much two latency measurements in a row differ) and stalled frames (the share of recently received frames that waited for a retransmission or arrived but couldn't be decoded; QUIC retransmits, so this isn't the packet loss rate). Touches on it go to the picture underneath
- Back first asks "Disconnect?", so it can't happen by accident. Network drops reconnect automatically; if the device goes offline it says so and reconnects when it's back; if the other side disconnected you or changed its code, it says why and doesn't retry
- In the background the session stays, at 2 fps and without sound, and resumes immediately when you return
- **A/V sync** is off by default. Enable it in the session menu or Settings; the choice is saved. While sound is playing, video follows the actual audio output clock, and audio waits if video stays behind. This is useful for watching videos and adds control latency. Turning sound off, backgrounding and reconnecting reset the clock measurements
- Sound uses adaptive jitter buffering (the same approach as the desktop console): each packet's lateness is measured against its capture time and the buffer grows right away to cover it, and the largest lateness of roughly the last minute is also the floor it shrinks back to, so an occasional hiccup doesn't cause another dropout as soon as the buffer shrinks. Small speed corrections cancel clock drift. Excessive backlog skips old audio; short notification sounds still play

**[Windows virtual display settings](usage.md#windows-virtual-display-settings)**: open **Virtual display settings** on the main session menu. For isolation and headless desktops, follow the phone or tablet’s orientation, choose a preset or enter a size. Adjust Windows scale separately. Choose the size before enabling isolation when possible. The privacy screen does not switch monitors.

### Virtual mouse

When controlling a computer, turn on **Input → Pointer → Virtual mouse**. **Game → Game keys** has the same switch. You don't need to enable game keys or create a layout.

- Tap the left or right button to click at the pointer. To drag, hold the left button and move the pointer with another finger outside the panel. Release the button to drop.
- Swipe up or down on the center wheel to scroll in that direction. Drag the top bar to move just the panel.
- Adjust size and opacity in **Pointer**. The switch, position, size and opacity are saved per computer. The panel is hidden in view-only sessions and when controlling a phone.

### Game keys

When controlling a computer, **Game → Game keys** lets you lay buttons and a joystick over the picture, so games that need a keyboard (WASD to walk, Space to jump, hold Shift to run…) can be played from the phone. It lives only in the controller: it sends the key, mouse button, wheel and relative-motion events the protocol already has, so hosts don't need an update; Windows injects them as scan codes, which games accept. Buttons and sticks can also be those of an on-screen gamepad (an Xbox 360 controller), for games played with a gamepad (see On-screen gamepad below).

- **Buttons**: hold a button to hold its key, let go to release it. A button can press a keyboard key, a mouse button, the wheel (keeps turning while held) or a combination of up to 3 keys (pressed in order, released in reverse, e.g. Ctrl+1). A button can be set to **tap to toggle** (tap to press, tap again to release: auto-run, staying crouched), and shows an accent ring while it is down. Sliding your finger off a button doesn't release it (thumbs drift while firing)
- **Joystick**: WASD or the arrow keys, 8 directions (two keys on diagonals). Both the direction boundaries and the dead zone in the middle have hysteresis, so a thumb resting on a boundary doesn't make keys flicker. It can also press a key when pushed past its edge (Shift to sprint, etc.). By default it centers where your thumb lands, so you don't have to hit the middle
- **Turning the view**: fingers that don't land on a button work as usual (trackpad / touch). When the game hides the cursor, dragging on empty space turns the view: it sends motion only, without holding the left button or accelerating, times the layout's sensitivity. A quick tap is still a left click, but a resting thumb is not a long press (no accidental scope), and a slow release is not a click (no accidental shot). A button can be set to **drag to turn the view**: in the shooter template, holding fire and dragging aims while firing
- **On-screen gamepad**: a button can also press a gamepad button (Gamepad (Xbox) in the key list: A B X Y, LB RB, LT RT (pulled all the way while held), Back, Start, the Xbox button, LS RS (clicking the sticks), the D-pad), and a stick can be the gamepad's D-pad (8 directions) or its left / right stick, which sends how far it's pushed (a small dead zone in the middle, all the way at the edge; past the edge it can also press LS / RS). Together they are one more gamepad of the phone, plugged into the computer as an Xbox 360 controller like a connected one (see [Gamepads](#gamepads) below): it gets its number the first time you press one, and is unplugged when game keys are turned off or the layout has no gamepad controls left; just hiding them (opening the keyboard, editing) puts it at rest without unplugging it. When the game makes it vibrate, the phone vibrates (not if Vibrate on press is off). The computer must be able to take gamepads (Windows: usbip-win2); when it can't, or the Gamepads switch in the menu is off, pressing a button says why
- A key held in several places (the joystick's W and a W button) is released only when all of them let go. Opening the menu, pulling down the notification shade, going to the background, losing the connection, opening the keyboard and switching layouts release every held key (toggles too), so your character doesn't keep walking
- The joystick and buttons are excluded from the system back gesture (with gesture navigation, swiping in from the side means Back), and buttons stay clear of the display cutout
- **Layouts**: three templates to start with — shooter (WASD joystick that sprints past the edge; fire, scope, jump, crouch, reload, E, Q, weapons 1–3, Tab, Esc), skills (MOBA / ARPG: Q W E R, D F, items 1–4, B, Space; tap the picture to click) and arrow keys (platformer / emulator: arrow-key joystick, Z X C, Space, Enter, Esc); creating a layout also offers gamepad (Xbox: left stick, D-pad, right stick, A B X Y, LB RB LT RT, Back, Xbox, Start, LS, RS). You can create new ones (from a template or blank), duplicate, rename and delete them. Each computer remembers whether game keys are on and which layout it uses
- **Edit layout** (Game keys → Edit layout): the picture dims under a dot grid. Drag buttons to move them (they snap to other buttons and the middle of the screen, with an alignment line and a light tick), pinch with two fingers to resize the selected one, and tap a button to open its settings on the other side of the screen (key, text on the button, hold / tap to toggle, drag to turn the view, size; for the joystick: directions (WASD, arrow keys, the gamepad's D-pad, left or right stick), key pressed past the edge, center where you touch, size), or duplicate / delete it. The toolbar has undo (every step can be undone), add (a key, a joystick, the D-pad or a gamepad stick), layout settings (name, opacity, view turning speed, vibrate on press), cancel and done; drag it by the handle on its left when it covers a button. You edit a copy: nothing is saved until Done, and cancelling with changes asks first
- A short explanation is shown the first time

### Gamepads

Gamepads connected to the phone (Bluetooth, USB, the built-in controls of a handheld) are plugged into Windows and Linux computers as Xbox 360 controllers, and games make them vibrate (see [Usage → Gamepads](usage.md#gamepads)). **Game → Gamepads** has the switch and says why when the computer can't take them (for example usbip-win2 isn't installed there). While they're sent, the gamepad's D-pad and buttons only go to the computer; Back and Home still work as usual. The [on-screen gamepad](#game-keys) of game keys counts as one of them and is listed there too.

## Phone: Share screen (be controlled)

Turn on **Share screen → Allow viewing only** to block remote input, clipboard sync and file sharing even when the accessibility service is enabled. This applies to current and future connections and is remembered after you stop sharing.

On the "Share screen" tab, tap **Start sharing screen**: Airhand asks for notification and audio-recording permission (recording is only used to share **what the phone is playing**, never the microphone; the screen is shared even if you decline), then the system asks to confirm screen recording. Once sharing:

- The **control code** is shown in large digits, with copy and share. Like the Windows installation it is **fixed** (saved in the app's own data directory, and the server keeps it for this phone) until you tap "Change control code"
- The **pairing code**, the same as on computers: the control code alone never gets anyone in (the relay server knows every control code), so a device connecting for the first time also has to enter this 6-digit code. It never goes through the server. Once paired, the phone remembers that device (by its public key from the end-to-end handshake, which the relay server can't fake) and the control code is enough from then on, even after sharing stops and starts again. Share sends both codes. After 5 wrong pairing codes pairing is paused until you pick a new one (**New pairing code**). **Forget paired devices** (here or in Settings) makes them enter the pairing code again; **Change control code** also changes the pairing code and forgets them all. "Disconnect all" only disconnects: paired devices can come back
- When a device connects, a **notification** says who it is, whether it can watch or control, from which IP, and the **safety code** (the other device shows the same one; if not, someone is in between), with "Disconnect all". Reconnects of the same device update that notification instead of alerting again, and it stays after they leave, so you can see who was here
- **Who's watching** (name, IP, safety code) is listed, with "Disconnect all"; the sharing notification always shows "Sharing · control code" and "Stop sharing"
- The screen is kept on while someone is watching (nothing can be captured when it's off); with nobody watching nothing is captured or encoded
- Below is a **permission checklist**, each item with its purpose, state and a "Turn on" button:
  - **Remote control** (accessibility service): needed to tap, swipe and type; without it the other side can only watch (and is told so). From Android 13, apps not installed from a store must first be allowed in "App info → ⋮ at the top right → Allow restricted settings"; the guide explains it and links there
  - **Share sound** (Android 10+, audio-recording permission)
  - **Notifications** (Android 13+)
  - **Run in background** (ignore battery optimization): keeps the system from stopping sharing when locked or in the background

Remote input maps to the phone like this: touch points and the left mouse button are fingers (tap, long press, drag, swipe; several at once is multi-touch), the wheel swipes; Back, Home, Recents, notifications, screenshot and so on are **system actions** in the protocol, sent by the controller's navigation keys and shortcut menu (the desktop console's shortcut menu lists them too when the remote side is a phone). For people at a computer, right-click / Esc = Back, middle-click / Win alone = Home, Alt+Tab = Recents, Ctrl+C / V / X / A = copy / paste / cut / select all; typing goes straight into the focused text field (physical keys from desktop consoles are translated with a US layout).

## Phone: Settings

- **Media**: default quality, codec preference, stats overlay, auto-rotate, sound and A/V sync.
- **Input**: default touch mode, local cursor, mouse wheel speed and direction, two-finger scrolling and momentum, double-tap for the keyboard, and navigation keys for phones.
- **Terminal**: text size with preview, open keyboard on entry, haptic feedback and a quick guide.
- **Relay**: server address and certificate fingerprint (leave empty to remember the first certificate and reject changes), device name, control code and paired devices.
- **About**: under **Language / 语言**, choose Follow system (default), English or 简体中文. Changes take effect immediately and sync with Android’s per-app language setting on Android 13 and later. You can also clear saved devices, check the app and protocol versions, [update](#updates) and view the crash log.

**Crash log**: crashes, freezes (ANR) and being killed by the system while in use (in the foreground or sharing the screen) are recorded, up to 10 records. Java / Kotlin exceptions are written down with their stack trace on the spot; native crashes (the Rust library and others), freezes and kills are picked up on the next start from the exit reasons the system keeps (Android 11+; native backtraces need Android 12+, and since the library is stripped they only have offsets and BuildIds). After installing a new version over an old one, crashes from the old version are picked up too, just without a Java stack trace. When there's something new, the app says so once the next time it opens; in Settings → About you can look at it first, then copy or share it (it fits in one GitHub comment, so it can go straight into an issue) or clear it. It contains the app version, phone model, system version and where it went wrong, without screen content or anything typed, and is never uploaded. TVs record it too, but there's nowhere to view it there yet.

## Updates

Like on computers, Airhand checks GitHub Releases ([sqlpxc/airhand](https://github.com/sqlpxc/airhand/releases)) for new versions. The options are in Settings → About (on TVs, at the bottom of Settings):

- **Update channel**: **Stable** (the default) only updates to released versions; **Pre-release** also updates to versions being tested (`-rc.N`). Updates only go forward; switching back to stable doesn't downgrade
- **Check automatically** (on by default): when Airhand opens, at most every 6 hours. When there's a new version, the phone's home screen says so once (tap Update to install it), and the TV shows it on the Settings button
- **Update proxy** (builds with an update public key, including TVs): direct GitHub access by default. Choose GH-Proxy or a custom HTTPS prefix for both checks and downloads. The provider can see your IP, version and platform; see [Updates](usage.md#updates)
- **Installing**: tap "Update to vX.Y.Z" to download the APK. Airhand verifies its size and SHA-256 against the signed manifest before handing it to the system installer. Builds without a public key only use GitHub directly and check its digest. The system asks once (the first time it also asks you to allow Airhand to "install unknown apps"; from Android 12, it may stop asking once Airhand has updated itself). Installing closes Airhand, ending remote sessions and screen sharing; open it again afterwards
- The new APK must be signed with the same key as the installed one (released APKs always are); a copy you built with another key can't be updated over, and you're told to uninstall first and install from the release page. Debug builds (package name ending in `.debug`) don't update themselves and just open the release page
- Only released APKs check for updates; your own builds have no update options by default, see [Building → Updates](building.md#updates)

## TV

- Enter the control code on the left with the remote's number keys or the on-screen keypad; recent devices are on the right (arrow keys to pick, OK to connect); to remove a device, use the delete button next to it, or hold OK / press Menu on it (asks first); Settings (server, fingerprint, device name, [updates](#updates)) is at the top right
- **Settings**: moving with the arrow keys never opens the keyboard. Press OK to edit the server address, certificate fingerprint or device name. In the **Language / 语言** row, use left/right and OK to choose Follow system, English or 简体中文. Select Save to apply your changes. Opening Settings from a new version notice takes you straight to the update button.
- The picture is full screen with sound on. **OK / Menu** opens sound, A/V sync, displays, quality, picture size, connection info and disconnect. **Left / right** switch displays; **Back** closes the menu and asks before disconnecting.
- **Picture size** defaults to **Auto crop**. For example, when a portrait phone plays a landscape video between black bars, the TV zooms in to fill the screen without stretching the video. It readjusts when the phone rotates or leaves the video. If there are no bars or filling the screen would cut off too much, the TV keeps the whole picture visible, so a portrait screen may still have space on either side. Press OK to cycle through Fit, Fill (crop edges) and Stretch. Updates keep your previous choice.
- **Lock current crop**: if checking for black bars makes playback stutter, wait for **Auto crop** to adjust the picture, then turn this on in the menu. The TV keeps the current crop and stops checking. Turn it off to resume detection. A change in video dimensions, switching displays or reconnecting unlocks the crop automatically.
- **Quality**: move up/down between rows and left/right between options. Press OK to apply your choice and save it for future sessions. Choose a preset or select the resolution, frame rate, bitrate, adaptive bitrate and codec individually, without a keyboard.
- **Gamepads** connected to the TV are plugged into Windows and Linux computers (play the computer's games on the TV, see [Usage → Gamepads](usage.md#gamepads)); press **Select + Start** on the gamepad to open the side menu, where it navigates as usual; the menu has a Gamepads switch
- TVs only watch, so there's no warning when the other side hasn't allowed remote control (the phone's accessibility service, the Mac's Accessibility permission)

## Where the data is stored

Settings (`settings.json`), saved devices (`devices.json`), this phone's control code with the secret to reclaim it (`host.json`), its pairing code with the paired devices (`pairing.json`), the game key layouts (`game.json`) and the crash log (`crashes/`) are only kept in the app's private directory (`/data/data/app.airhand.android/files/`), which other apps can't read. Backup and device transfer are disabled in the manifest, and **uninstalling the app deletes all of it** (the crash log too: copy it out first if you want to report a problem). Runtime logs only go to logcat.
