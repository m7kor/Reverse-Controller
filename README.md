<div align="center">
  <p>
    <img src="assets/icon.png" alt="Reverse Controller" width="128" height="128">
  </p>
  <h1>Reverse Controller</h1>
  <p>
    <strong>Control your Windows desktop with a gamepad</strong><br>
    Native Rust · Arabic and English keyboard · Window management
  </p>
  <p dir="ltr">
    <a href="https://www.rust-lang.org/"><img src="https://img.shields.io/badge/Rust-2021-DEA584?style=flat-square&amp;logo=rust&amp;logoColor=white" alt="Rust 2021"></a>
    <a href="https://microsoft.com/windows"><img src="https://img.shields.io/badge/Windows-10%20%2F%2011%20x64-0078D4?style=flat-square&amp;logo=windows&amp;logoColor=white" alt="Windows 10 / 11 x64"></a>
    <a href="https://github.com/m7kor/Reverse-Controller/releases/latest"><img src="https://img.shields.io/github/v/release/m7kor/Reverse-Controller?style=flat-square&amp;color=2ea44f" alt="Latest release"></a>
  </p>
  <p dir="ltr">
    <a href="LICENSE"><img src="https://img.shields.io/badge/License-PolyForm%20Noncommercial-orange?style=flat-square" alt="PolyForm Noncommercial license"></a>
  </p>
  <p><strong>v2.0.9 · Noncommercial use only</strong></p>
  <p>
    <a href="https://github.com/m7kor/Reverse-Controller/releases/latest"><strong>Download for Windows</strong></a>
    &nbsp;·&nbsp; <a href="CHANGELOG.md">Changelog</a>
  </p>
  <p><a href="README.ar.md">العربية</a> &nbsp;·&nbsp; <strong>English</strong></p>
</div>

> [!TIP]
> **No Steam dependency · Local settings and word prediction · No telemetry.** Settings and learned words stay on your PC.

---

## Contents

| Section | What you'll find |
| :--- | :--- |
| [Install](#-install) | Download, install, uninstall |
| [Overview](#-overview) | What it does and who it is for |
| [Controller guide](#-controller-guide) | Every button in desktop, keyboard and shortcut modes |
| [On-screen keyboard](#%EF%B8%8F-on-screen-keyboard) | Typing in Arabic and English with a controller |
| [Settings](#%EF%B8%8F-settings) | The settings window, page by page |
| [Profiles](#-profiles) | Button sets per app, switched automatically |
| [Troubleshooting](#-troubleshooting) | The diagnostics report and common fixes |
| [Building](#%EF%B8%8F-building-from-source) | Toolchain, tests and command-line options |

---

## 📥 Install

Requires **Windows 10/11 x64**, a controller exposed by Windows through XInput or the Windows joystick API, and graphics drivers capable of running the WGPU settings interface. Hardware compatibility depends on the device and its driver; a matching controller name alone is not a guarantee.

The MSVC release build links the C runtime statically (`+crt-static`), so no separate Visual C++ Redistributable (`VCRUNTIME140.dll`) installation is required. This applies to both the standalone EXE and portable ZIP.

### Release downloads

| Asset | Contents / purpose |
| :--- | :--- |
| `ReverseController.exe` | Standalone Windows x64 application with a built-in install/update/uninstall option |
| `ReverseController-v2.0.9-windows-x64.zip` | The same EXE, English and Arabic guides, noncommercial license, third-party notices, and changelog |

The EXE and portable ZIP run the same program. There is no separate MSI or setup executable. GitHub's automatic **Source code** archives contain source, not a built Windows application.

### Install, update or run portable

1. Download `ReverseController.exe` (or the portable zip) from [Releases](https://github.com/m7kor/Reverse-Controller/releases/latest).
2. Run it. It offers to install for everyone on the PC: Windows asks for administrator approval once, then the app lives in `%ProgramFiles%\Reverse Controller`, appears in the Start menu, and can be removed from **Settings → Apps → Installed apps**. Installing there is deliberate: the elevated logon task only ever points at a folder normal users cannot write to.
3. Choose **No** to run it as a portable copy instead (you won't be asked again). A portable copy still works without automatic elevation; "Start with Windows" uses a normal per-user entry in that case. Use **Restart as administrator** from the tray (or `--elevate`) only if you need to control elevated windows.

Release builds also restrict DLL loading to System32 via `/DEPENDENTLOADFLAG:0x800` and `SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32)`, and delegate safe links, files, and folders opened from an elevated process to `explorer.exe`.

> **Security note:** Settings (`config.json` and `profiles/`) live in `%APPDATA%` (user-writable) even when the installed copy runs elevated. Avoid leaving untrusted software running under your account, and review any `Win+R` / `Win+X` / `Win+Pause` shortcuts flagged by `--doctor` or startup logs. Code signing requires an owner-provided Authenticode certificate; release CI attests build provenance for both the ZIP and standalone EXE.
4. On the first start, Settings opens on **Getting started**: a one-minute tutorial that ticks off each step as you do it on the controller.

A downloaded copy can offer to update an installed copy only when its semantic version (including prerelease tags) is strictly newer than the installed copy (one administrator prompt). If you previously chose portable mode, use Settings → General or `--install` to install/update explicitly. Quit the app from the tray before replacing a portable EXE. Uninstall through Windows Installed apps or `--uninstall [--quiet]` (which only suppresses prompts when `--quiet` is explicitly passed); user settings are kept.

**Portable means no installation, not no writes.** Settings, profiles, learned words and logs still use the app's existing data directory inside `%APPDATA%`. The choice to skip installation is remembered there in `portable.flag`. Portable startup uses a per-user Run entry; installed startup uses an elevated logon task pointing at the protected Program Files copy.

A normal **installed** launch requests administrator rights to control elevated windows. **Portable** copies do not auto-elevate; choose **Restart as administrator** from the tray or pass `--elevate` when you need elevated window control. `ReverseController.exe --no-elevate` skips automatic elevation; it does not skip the install offer. Elevation under a different administrator account than the signed-in session user is detected via SID comparison and refuses to write config or logon tasks to the wrong account. Windows features and installed drivers remain necessary. No Steam, .NET runtime or speech model download is required.

### Verify a download

Compare the SHA-256 hash of your file with the digest published in the release notes:

```powershell
Get-FileHash .\ReverseController.exe -Algorithm SHA256
Get-FileHash .\ReverseController-v2.0.9-windows-x64.zip -Algorithm SHA256
```

Extract the ZIP before running the EXE. The ZIP includes `LICENSE`, `NOTICE` and `THIRD-PARTY-NOTICES.txt`; keep these when sharing the package for a permitted noncommercial purpose.

---

## 📖 Overview

**Reverse Controller** is a source-available, noncommercial native Rust re-engineering of *Reverse Controller* for Windows. It provides desktop pointer and keyboard control using devices already exposed by Windows:

| Controller | How it connects | Notes |
| :--- | :--- | :--- |
| Xbox Series / One / 360 and Xbox-mode pads | XInput | Vibration and battery level |
| PlayStation 5 — DualSense, DualSense Edge | Windows joystick API | Analog triggers, PS button = Guide |
| PlayStation 4 — DualShock 4 | Windows joystick API | Analog triggers, PS button = Guide |
| Nintendo Switch Pro | Windows joystick API | Buttons by position (bottom = A) |
| Other USB / Bluetooth gamepads | Windows joystick API | Standard DirectInput layout |

Built-in layouts map buttons by position; the Controller page provides a mapping wizard for different layouts. XInput is preferred over the generic joystick fallback. Rumble, battery reporting, Guide and power-off are device/API dependent; the generic backend does not provide XInput battery and rumble features.

What it does:

- 🖱️ **Pointer and scrolling** with dead zones, acceleration, a sustained-push cruise curve, LT *sniper* slow-down, optional fine-movement slowdown at full tilt, and a **smart pointer** that eases off over links and buttons so small targets are easy to hit (a full push still sweeps past at full speed).
- ⌨️ **On-screen keyboard** for Arabic and English: D-pad or pointer typing, a split two-stick mode, word suggestions that learn your words, and an editing panel.
- 🪟 **Window and desktop control**: snap, maximise, minimise, close, task switcher assist, virtual desktops, window moving (right stick) and resizing (left stick), radial quick menu.
- 📚 **A library of 80+ shortcuts** you can put on any button: browser tabs, copy/paste/save/find, screenshot, emoji panel, clipboard history, Run, Search, File Explorer, lock, Task Manager, magnifier, cursor-to-next-monitor and more.
- 🎮 **Fullscreen pause**: a foreground-window heuristic pauses desktop control for fullscreen applications, with exceptions for common browsers and players. Add executable names to the exception list when needed; this is not a game-recognition guarantee.
- 🌐 **Bilingual app**: the whole settings window is available in English and Arabic (right-to-left), selectable at any time.

---

## 🎮 Controller guide

### 1. Desktop mode (default buttons)

| Button | Action |
| :--- | :--- |
| **Left stick** | Move the pointer |
| **Right stick** | Scroll (vertical and horizontal) |
| **A** | Left click (hold to drag) |
| **X** | Right click |
| **B** | Backspace |
| **Y** | Play / pause media |
| **D-pad** | Arrow keys (repeat while held) |
| **LB / RB** | Previous / next track |
| **LT** | Ctrl — squeezing it also slows the pointer (sniper mode) |
| **RT** | Shift — e.g. RT + D-pad selects text |
| **L3** | Open / close the on-screen keyboard |
| **R3** | Middle click |
| **Start** | Enter |
| **Back** | Hold for the second layer (below) |
| **Guide** | Start menu · hold 2.5 s for best-effort wireless-controller power-off |

Edit normal and second-layer bindings on **Buttons**. The emergency **Back + Start** chord stays reserved even if you change the modifier binding. The global keyboard toggle shortcut is off (empty) by default so it never steals keys like **Ctrl+K**; configure a modifier chord (such as **Ctrl+Alt+F8**) in **Advance**.

### 2. Second layer (hold Back)

| Combination | Action |
| :--- | :--- |
| **Back + Start** | Turn desktop control on/off (always works, even while off) |
| **Back + B** | Escape |
| **Back + X** | Minimise all windows (Win+M) |
| **Back + D-pad ← / →** | Snap window left / right |
| **Back + D-pad ↑ / ↓** | Volume up / down (with on-screen meter) |
| **Back + LB** | Mute |
| **Back + RB** or **Back + RT** | Window switcher (Ctrl+Alt+Tab) |
| **Back + LT** | Previous track |
| **Back + L3** | Drag-lock (keeps the left button held) |
| **Back + R3** | Radial quick menu |
| **Back + right stick** | Move the window under the pointer |
| **Back + left stick** | Resize the window under the pointer |
| **Back + A / Back + Y** | Display: external only / PC screen only |
| **Back + Guide** | Turn the controller off |

Add a second-layer shortcut to any free button from the Buttons page.

### 2b. Window mode (hold LB + RB)

While both bumpers are held the pad controls the window under the pointer. Nothing else is sent, so no keys or clicks leak while you work on a window.

| Input | Action |
| :--- | :--- |
| **Right stick** | Move the window |
| **Left stick** | Grab a side or corner: push toward it, then away to grow or back to shrink |
| **A** | Pin / unpin always-on-top |
| **B** | Close the window |
| **X** | Roll up / shade to the title bar |
| **Y** | Cycle transparency |
| **Start** | Maximize / restore |
| **D-pad ← / →** | Snap to the left / right half |
| **D-pad ↑ / ↓** | Maximize / minimize |

Release the bumpers to leave the layer; an in-progress move or resize stops where the window is. Rolled-up, opacity-adjusted, and app-pinned windows are restored on normal exit and panic recovery. **Back** puts a window that is being handled back where it was picked up. Both `LB + RB` and `Back + Start` use a short `65 ms` chord gate so staggered presses never fire single-button bindings while quick single taps still run on release.

### 3. Task switcher assist

While Alt+Tab or Task View is open: **D-pad / left stick / LB / RB** move between windows, **A** opens, **B** cancels, **X** closes the highlighted window.

### 4. Radial quick menu (Back + R3)

Steer with the left stick, press **A** (or click): Keyboard · Volume up · Task View · Volume down · Desktop · Paste · Close app · Screenshot. The centre cancels.

---

## ⌨️ On-screen keyboard

Opens with **L3**, from the tray, or automatically when you click a text box with the controller's **A** button. Physical mouse clicks never request automatic opening. It opens on the monitor you are working on, at the size and edge you chose, and remembers where you moved it.

| Button | While the keyboard is open |
| :--- | :--- |
| **D-pad** | Move between keys (**A** presses the highlighted key) |
| **Left stick + A** | Point at any key and click it |
| **Up from the top row** | Word suggestions and clipboard actions |
| **X / Y** | Backspace / Space (repeat while held) |
| **RT + X / RT + Y** | Delete word / accept the top suggestion |
| **LB / RB** | Move the text cursor left / right |
| **LT** | Numbers and symbols |
| **RT** | Shift (double-tap the Shift key for caps lock) |
| **Start / RT + Start** | Enter / new line without sending (Shift+Enter) |
| **Back** | Switch language (EN ⇄ ع) |
| **R3** | Move mode: place the keyboard with the right stick, R3 again to lock |
| **L3 + R3** | Split mode: each stick moves its own cursor, **LT/RT** type the left/right key |
| **B / L3** | Close |

**Typing aids**

- **Arabic layout** follows the Windows Arabic (101) keyboard, including Shift diacritics and the lam-alef keys (لا · لأ · لإ · لآ) sent as real letters.
- **English layout** mirrors whatever Windows layout is active (QWERTZ, AZERTY …).
- **✂ Edit panel**: copy, paste, cut, select all, undo, redo, delete word, Home/End, arrows.
- **Toolbar**: live preview, three suggestions, copy, paste, new line.
- **Word learning**: words you type twice become suggestions. Stored only in `learned_words.json` next to your settings; turn it off or clear it on the Keyboard page.

---

## ⚙️ Settings

Left-click the tray icon (or run `ReverseController.exe --settings`). The window features a modern **Obsidian + Warm Amber** theme with a grouped 9-page sidebar, live status & profile switcher, segmented language switcher, and full **English / العربية (RTL)** support with logical-order Arabic wrapping.

| Group | Page | Highlights |
| :--- | :--- | :--- |
| **Start** | **Getting started** | Interactive 8-step walkthrough with synced controller glyphs, numbered completion orbs, progress bar, and quick controls summary |
| **Controls** | **Buttons** | Fake 3D controller blueprint with live presses and stick positions, presets (`DesktopDefault`, `MediaSofa`, `Browsing`), per-control **Action Studio** (press-to-bind recorder, searchable 80+ shortcut library, stick roles, `Action::Modifier` protection, `LB + RB` tip), one-click left-handed swap, second-layer editor (`Start` stays editable when modifier is rebound to `L3`), and header conflict warnings |
| **Controls** | **Pointer** | Presets (Precision / Balanced / Large display / Fast), speed, acceleration, sniper, fine movement (`precision_enabled`, `precision_zone`, `precision_speed`), live stick curve, scrolling |
| **Controls** | **Windows** | Window control (`LB + RB`), snapping, transparency, auto-maximize, presets, and optional physical mouse/keyboard compatibility |
| **Controls** | **Controller** | Supported controllers, live button/trigger/stick monitor, **button-mapping wizard** for any non-Xbox pad, 4-second drift calibration, dead zones, trigger press point, vibration, low-battery warning |
| **Controls** | **Keyboard** | Position, size, remembered spot, caret avoidance, auto-open, split by default, sound effects, word learning |
| **System** | **Profiles** | Activate, duplicate, delete (with confirmation), create from current buttons with program rules, import `.amgp` |
| **System** | **General** | Language, start with Windows, install/uninstall, fullscreen pause and its exception list, license & privacy summary |
| **System** | **Advance** | Searchable, collapsible power-user controls: fine-tuning, OSD notifications, global toggle shortcut (off by default, validated modifier chord such as `Ctrl+Alt+F8`), tutorial reset, diagnostics report, config folder, reload, and factory reset |

Edits are saved with **Save changes** (or `Ctrl+S`); invalid toggle shortcuts block saving with a clear bilingual error. Closing with unsaved changes asks first, and the background engine picks up saved changes immediately.

The **tray icon** uses the golden gamepad artwork. A green badge means active, blue means paused for fullscreen, and red means desktop control is off. Disabled/disconnected states desaturate the artwork; the tooltip shows mode, profile and battery. **Restart as administrator** preserves your original CLI flags and uses `--wait-instance` so handoff waits cleanly for the previous instance lock.

---

## 🗂 Profiles

A profile is a saved set of buttons. Give it program names (e.g. `vlc.exe, chrome.exe`) and it takes over while one of those programs is focused, then hands back to the profile you chose — automatic switches are never saved over your own choice. Profiles live in the `profiles` subfolder of the app's existing data directory inside `%APPDATA%`. AntiMicroX `.amgp` files can be imported from Settings or with `--convert`.

---

## 🩺 Troubleshooting

Run **Diagnostics report** from the tray menu or Settings → **Advance** (or `ReverseController.exe --doctor`). It checks the settings file, button conflicts, risky elevated shortcuts (`Win+R` / `Win+X` / `Win+Pause`), every profile, XInput and connected controllers, administrator rights, `TokenUIAccess`, monitors, and fullscreen pause state, then saves `diagnostics.txt` (UTF-8 BOM) next to your settings with a privacy reminder before sharing.

| Symptom | Fix |
| :--- | :--- |
| Nothing moves | Press **Back + Start**; check the tray tooltip and the report |
| Paused in a browser or player | Add the program on **General** → *Keep control in these fullscreen programs* |
| Pointer drifts | **Controller** page → *Measure stick drift* → use the suggestion → Save |
| Can't click an admin window | Tray → *Restart as administrator* (or `--elevate`) |
| Need a keyboard toggle shortcut | **Advance** → set a modifier chord like `Ctrl+Alt+F8` (empty keeps it off) |

---

## 🛠️ Building from source

Requirements:

- Windows 10/11 x64.
- [rustup](https://rustup.rs/); `rust-toolchain.toml` pins **Rust 1.98.1** with Clippy and rustfmt.
- Visual Studio 2022 Build Tools: **Desktop development with C++**, the x64 MSVC tools, and a Windows 10/11 SDK. The SDK resource compiler embeds the icon and package version; without `rc.exe` the build warns and omits those resources.
- Internet access for the first dependency/toolchain download. Normal local operation does not download dependencies.

```powershell
git clone https://github.com/m7kor/Reverse-Controller.git
cd Reverse-Controller
cargo build --locked --release --target x86_64-pc-windows-msvc
# target\x86_64-pc-windows-msvc\release\reverse-controller.exe
powershell -File scripts\check.ps1    # tests + strict Clippy, GUI and headless builds
```

The Cargo package and build output are named `reverse-controller`; release downloads rename the binary to `ReverseController.exe`.

| Cargo features | Result |
| :--- | :--- |
| Default (`gui`) | Settings, on-screen keyboard, Arabic shaping and the native tray/engine |
| `--no-default-features` | Tray and engine without the settings window or on-screen keyboard |

```powershell
cargo build --locked --release --target x86_64-pc-windows-msvc --no-default-features
```

There is no `voice` Cargo feature. Voice Typing (`Win+H`) and Emoji Panel (`Win+.`) are shortcuts to Windows features, not a bundled offline speech engine or emoji browser.

The same test and strict-Clippy gate runs on Windows in `.github/workflows/ci.yml` for pushes, pull requests and manual dispatches. Tagged pushes (`v*`) trigger `.github/workflows/package.yml`, which builds, runs `check.ps1`, runs dependency advisory checks, packages the ZIP/EXE, and attests build provenance for both `dist/*.zip` and `dist/**/*.exe`. The compiler version is pinned in `rust-toolchain.toml`, so local and CI builds match.

**Command-line options**

| Option | Purpose |
| :--- | :--- |
| `--config <path>` | Use another settings file |
| `--write-default` / `--print-default` | Write or print the default settings (`exit 1` on write failure) |
| `--status` | Print XInput controller slots and battery |
| `--validate-config` | Validate a settings file without starting input |
| `--doctor` | Write the diagnostics report (`diagnostics.txt`) next to `config.json` |
| `--import-amgp <path>` | Merge buttons and present stick settings from an `.amgp` file (atomic backup, preserves `disable_in_fullscreen`, refuses unreadable config, prints skipped items) |
| `--convert <in> [out]` | Convert an `.amgp` profile to a native JSON profile |
| `--settings` / `--page <name>` | Open the standalone Settings window (optionally on a specific page) |
| `--no-elevate` / `--elevate` | Start without automatic elevation, or request elevation via UAC and relaunch |
| `--autostart` / `--install-task` | Quiet logon startup mode, or register/update the Windows logon task and exit |
| `--wait-instance` | Wait longer for an existing instance to release its lock (used by elevated relaunch) |
| `--trace-pad` / `--inject-pad <s>` | Controller diagnostics (`lx,ly,rx,ry[,buttons]`) |
| `--install` / `--uninstall [--quiet]` | Install per-machine to Program Files, or remove while keeping settings |
| `--help` | Show CLI usage |

An installed launch asks for administrator rights at start (so it can control elevated windows); portable copies do not auto-elevate. Use `--no-elevate` to skip or `--elevate` to elevate explicitly. With **Start with Windows** enabled, installed sign-in uses one elevated Scheduled Task pointing at the protected Program Files copy.

### Data and diagnostics

The default folder is the app's existing data directory inside `%APPDATA%`:

| File / folder | Purpose |
| :--- | :--- |
| `config.json`, `config.json.bak` | Settings and last good backup |
| `profiles/` | Saved profiles and imported mappings |
| `learned_words.json` | Local keyboard word learning; disable/clear it in Keyboard settings |
| `debug.log` | Diagnostics, rotated at 1 MB |
| `diagnostics.txt` | Report produced by `--doctor` |
| `portable.flag` | Remembers declining installation |

`--config <path>` selects a different settings file; profiles still use the default profiles folder. Review a diagnostics report before sharing it: it contains local configuration and system details.

### Limits and troubleshooting

- Secure-desktop/UAC interaction and Xbox chatpad support are not implemented; elevation does not provide secure-desktop access.
- Guide and wireless power-off rely on optional XInput exports. They can be unavailable even when normal buttons work.
- Window control depends on the target application's window behavior. Some protected or custom windows cannot be manipulated.
- The optional physical mouse compatibility hook is off by default. Avoid enabling competing window tools on the same inputs.
- Windows' built-in gamepad navigation is temporarily disabled for the current user while the engine runs and restored on normal shutdown. For a leftover machine-wide override from older releases, see `cleanup-legacy-gamepad-nav.cmd`; current installation also performs legacy cleanup.
- Unit tests and build checks do not establish real-controller ergonomics, Bluetooth compatibility, fullscreen behavior in every game, or mixed-DPI behavior on every monitor setup.

### Project layout and images

`src/engine.rs` owns input and mode state, while `src/engine/` divides pointer, keyboard, window, [digital input planning and dispatch](docs/INPUT_CORE_VNEXT.md), and recovery. `src/gui.rs` owns settings state; `src/gui/` divides `theme.rs`, pages, widgets, blueprint, and the action catalog. `src/altsnap.rs` and `src/altsnap/actions.rs` own window dragging/resizing/actions. `src/platform.rs` and `src/platform/` separate core OS helpers from GUI-only `overlay.rs` and `registry.rs`; `src/vkeyboard/` contains the keyboard. There are no file-level `#![allow(dead_code)]` attributes anywhere in `src/`. Read the [source architecture guide](docs/ARCHITECTURE.md) for module boundaries and ownership rules. `scripts/check.ps1` is the verification gate. Historical design/review documents live in `docs/` and may describe older versions.

`assets/icon-source.png` is the golden controller artwork prepared from the supplied reference, with transparent exterior corners. `assets/make_icon.py` encodes ten ICO sizes (16–256 px), a 256 px PNG and the 32 px tray asset. The EXE, settings window and tray share this identity. Run `python assets/make_icon.py` with Pillow installed to regenerate the encoded assets. The image above is the application icon; no application screenshots are currently tracked.

---

## 📜 License

**PolyForm Noncommercial License 1.0.0** — see [LICENSE](LICENSE) and [NOTICE](NOTICE), copyright © 2026 Reverse Controller Contributors.

Noncommercial use, modification and redistribution are allowed under the official terms. Selling the application, selling repackaged copies and other commercial exploitation by individuals or businesses are not permitted by this license. The license explicitly permits its listed personal and noncommercial-organization uses. Commercial permission requires a separate agreement with the relevant rightsholders.

The project is source-available for noncommercial use. Third-party dependencies and bundled fonts retain their own licenses, reproduced in `THIRD-PARTY-NOTICES.txt`. See [licensing details](docs/LICENSING.md).

This is an independent reimplementation without Steam integration; see [port notes](docs/PORT_NOTES.md) for origins and scope.
