> Maintainer clarification (2026-12-06): the application was implemented from
> scratch in Rust. References below to decompilation describe behavioral
> analysis of the reference application, not reuse of its source code or
> redistribution of its executable. See [PROVENANCE.md](PROVENANCE.md).

# Port Notes — Controller Companion → Rust

This documents where the Rust implementation came from, what it covers,
what was deliberately left out, and what is best-effort.

## 1. How the analysis was done

### Decompilation
`ilspycmd` (ILSpy CLI) was used to decompile `ControllerCompanion.exe` and
`ControllerCompanion.Lib.dll` (a .NET Framework 4.5.1, CIL/anyCPU assembly) into
C#. Output lives in `../decompiled/`. This recovered the exact per-frame logic:
`ControllerLoop`, `BindingSet`, `ButtonBindingEntry`, `MouseMovementBinding`,
`MouseScrollBinding`, `XInput` dead-zone math, `SendInputKeyPresser`,
`KeyRepeater`, `DefaultBindings`, and the settings model.

### REA (Reverse Engineer Anything)
[REA](https://github.com/morluto/rea) was installed (`npm i -g rea-agents`) and
used for evidence-backed managed analysis (its `rea-dotnet-static` provider runs with
**no** native engine required):

| REA command | Result |
|-------------|--------|
| `rea inspect-managed-artifact ControllerCompanion.exe` | PE/CLI identity: format `pe`, arch `x86`, runtime `.NET Framework 2.5/4.0.30319`, entry metadata-token, sha256 digest, section/CLI-header evidence. |
| `rea inspect-managed-native-boundaries ControllerCompanion.Lib.dll` | **Full P/Invoke inventory with evidence** — 125 `ImplMap` rows, module refs (`user32`, `kernel32`, `shell32`, `winmm`, `setupapi`, `xinput1_4/1_3/9_1_0`), entry points (`SendInput`, `SetWindowsHookEx`, `XInputGetState`, `XInputGetBatteryInformation`, `Shell_NotifyIconGetRect`, …). |
| `rea inspect-managed-members *.exe/*.dll` | Type/member inventories (the Lib.dll exceeded a representation budget, so it fell back to the boundary scan). |

REA's extracted P/Invoke surface is mirrored in `src/win32.rs` (raw
`extern "system"` + `#[repr(C)]` structs with a compile-time `INPUT == 40 bytes`
assertion), so the Rust FFI matches the original byte-for-byte on x64.

## 2. Feature inventory

### Implemented & verified in Rust
- **XInput reading** — dynamic load (`xinput1_4` → `xinput1_3` → `xinput9_1_0`),
  4 slots, radial **dead zones** (L 7849 / R 8689, exact original formula),
  battery info. The library is loaded from `%SystemRoot%\System32` by absolute
  path, so a copy planted next to the app cannot be loaded instead.
- **Non-XInput controllers** — the Windows joystick API covers PlayStation,
  Switch Pro and generic pads, with a button-mapping wizard for pads that do
  not follow the XInput layout.
- **Mouse injection** — relative movement with **speed + acceleration +
  threshold + leftover-pixel accumulation** (port of `MouseMovementBinding`),
  buttons, wheel scroll (port of `MouseScrollBinding`).
- **Keyboard injection** — VK + `MapVirtualKeyW` scan codes, `EXTENDEDKEY`/
  `SCANCODE` flags (port of `SendInputKeyPresser`), OS-driven **auto-repeat**
  timing via `SystemParametersInfoW` (port of `KeyRepeater`), Unicode input for
  the OSK.
- **Default binding set** — exact port of `GetMouseModeBindings()` with the
  **`Back` modifier layer** (second-function row), double-buffered modifier
  state, and the original per-frame edge/dedup ordering.
- **Commands** — Win+M, Ctrl+Alt+Tab, the display layout (PC screen only, external
  only, extend, duplicate), controller power-off (best-effort). The display
  layout is changed through the display configuration interface Windows
  documents; the original called `displayswitch.exe`.
- **Media/volume keys.**
- **Profiles** — JSON config save + **live reload**; default profile emitted via
  `--write-default` / `--print-default`. Profiles are switched automatically when
  a program named in their rules takes focus.
- **Tray icon** — native `Shell_NotifyIconW` context menu: Enable/Disable,
  Settings, Reload, **Virtual Keyboard**, **Quit** (with a force-exit watchdog so
  Quit reliably ends the process).
- **Settings window** — egui/eframe: all mouse/controller tunables, enable,
  fullscreen-disable, autostart, live status/battery, binding overview. It runs
  in a separate process to avoid winit's event-loop conflict with the overlay.
- **Fullscreen auto-disable** — borderless-fullscreen foreground heuristic
  (port of `FullScreenLoopDisabler`), with an exception list for browsers and
  players.
- **On-screen virtual keyboard** — an overlay with English and Arabic layouts,
  word prediction, a split two-stick mode, a radial quick menu and an editing
  panel. See §3.
- **Window management** — the pad can move and resize the window under the
  pointer, snap it, pin it, roll it up, cycle its transparency and close it.
  This is native (no mouse involved) and does not need the compatibility hook
  below.
- **Installation** — the app copies itself into `%ProgramFiles%\Reverse
  Controller`, registers a Start-menu entry and an entry in Windows "Installed
  apps", and offers to update an installed copy when a newer one is started.
  "Start with Windows" registers one elevated Scheduled Task rather than a
  per-user Run entry, so the binary that starts with the highest rights is the
  one in the protected folder.

### Removed (per the user's request) — all Steam integration
| Feature | Original symbols |
|---------|------------------|
| Steam Workshop profile sharing (download/upload/cache) | `SteamAPI`, `SteamHelper`, `ISteamWorkshopAPI`, `ProfileWorkshopUploader`, `WorkshopProfileProvider`, `WorkshopItemCache`, `WorkshopImageGenerator`, `WorkshopProfileApprovalPersister` |
| Steam Big Picture / client shortcuts | `steam://open/bigpicture`, `steam://open/main`, `steam://open/friends`, `SteamBigPicture`, `SteamOpen`, `SteamFriends` |
| Steam launch/overlay + uninstall hook | `steam_appid.txt` (367670), `SteamAppInstaller`, `uninstall.vdf` |
| Steam-aware Guide behaviour | `FileAssociation.IsAssociated("steam")` in `GetMouseModeBindings` |
| Steam settings | `SteamSettings` |

> The program does **not** require Steam to run; these were optional, Steam-tied
> extras. The port is fully standalone. In the default bindings, `Guide` now
> always opens the Windows Start menu (the Big Picture branch is gone).

### Not ported (documented, honest boundaries)
- **Chatpad (Xbox chatpad over the wireless receiver)** — requires the
  `libusb-win32` filter-driver stack (`LibUsbBin/*`, `install-filter.exe`,
  kernel filter) and a custom USB packet protocol. Porting is possible with
  `rusb`, but cannot be verified without the hardware/driver; excluded from this
  build to keep it honest.
- **Ease of Access registration / secure desktop** — `EaseOfAccessInstaller`,
  `AssistiveTechnologyRegistration`, secure-desktop profile sources.
- **x360ce emulator** installer/downloader.
- **Voice dictation and the emoji browser** — an earlier revision had a
  microphone pipeline and an on-screen emoji picker. Both were removed to keep
  the build free of a speech runtime; the shortcut slots they used are now
  other actions.

## 3. The on-screen virtual keyboard (new)

The original *spiral* keyboard (`SpiralKeyboard`, `VirtualKeyboard*`) was not
rebuilt verbatim. It was replaced by a **modern grid overlay** in
`src/vkeyboard/` (`mod.rs` drives it; `layout.rs` holds the key tables,
`render.rs` the painting, `toolbar.rs` the prediction bar, `radial.rs` the
quick menu):

- **English + Arabic** layouts (data-driven rows), Unicode injection so Arabic
  types correctly in any app. The Arabic layout follows the Windows Arabic
  (101) key positions, and the layout is recognised as Arabic by asking the
  active Windows layout what it produces — not by reading the layout id, which
  only identifies Saudi Arabia.
- **Topmost, no-activate** (`WS_EX_NOACTIVATE` via `enforce_overlay_style`) so
  it never steals focus from the target app.
- **D-pad or pointer typing**, a split two-stick mode, a word-prediction bar
  that learns the words you type, and an editing panel (copy, paste, cut,
  select all, undo, redo, delete word, Home/End, arrows).
- **Radial quick menu** for the common actions.
- **Optional auto-show** on a detected text caret, or explicitly with L3.

## 4. Known limitations

- **Guide button** and dedicated power-off use XInput's ordinal-only exports
  (`GetStateEx #100`, `PowerOffController` #103) when the installed XInput DLL exposes
  them. They remain unavailable on DLLs without those exports.
- **Settings** run in a separate process to avoid an event-loop conflict with the
  virtual keyboard. A short-lived runtime snapshot shares the background
  engine's connection, mode, battery, and active profile with that window.
- **The window-management compatibility hook** — letting a *physical* mouse drive
  the same window operations, the way the original AltSnap did — is off by
  default. It is a system-wide low-level mouse hook, so it is only installed
  while the setting is on, and it needs AltSnap or PowerToys to be out of the
  way.
- **Windows' own gamepad navigation** is turned off for the current user while
  the app runs, so the pad keeps full pointer control inside the Start menu and
  Settings. The previous value is restored when the app stops.

## 5. Build / run

```powershell
cargo build --release                     # with GUI + virtual keyboard
cargo build --release --no-default-features   # headless (no egui), tray + engine only
powershell -File scripts\check.ps1          # tests + strict clippy, both feature sets
```

See `README.md` for CLI flags and the config file.
