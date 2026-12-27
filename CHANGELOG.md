# 📜 Changelog

All notable changes to the **Reverse Controller** (Reverse Controller — Native Rust Edition) project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

---

## [2.0.9] — 2026-12-28

### Settings Responsiveness & Hang Immunity
- **Off-Thread Controller & Status Polling (`src/gui.rs`)**: Added dedicated `cc-settings-poll` worker thread (cleanly stopped on `Drop` and `on_exit`) to handle `gamepads::list_models()`, `runtime_status::read_recent()`, and `Engine::preview_pad()`. The UI thread now reads snapshots exclusively via `try_lock()`, preventing XInput/WinMM/disk I/O or lock contention from ever freezing the Settings window (`Not Responding`).
- **Removed Active Working-Set Trims**: Removed `trim_working_set()` (`SetProcessWorkingSetSize(-1, -1)`) from Settings startup, frame 3, and every 900 frames so Windows stops paging out live GPU/UI memory while the window is interactive.
- **OpenGL (`Glow`) Default for Settings + Automatic Fallback**: Switched the opaque Settings window to `eframe::Renderer::Glow` by default (`REVERSE_CONTROLLER_SETTINGS_RENDERER=wgpu` opts back into `wgpu`), cutting measured threads from `48–55` to `24` (`-56%`) and handles from `989` to `558` (`-43.6%`), with automatic fallback to the alternate renderer if initialization fails. Added `[settings] starting/exited renderer=...` breadcrumbs to `debug.log`.
- **Safer Window Styling & Adaptive Repaints**: `platform::enforce_window_modern_theme` now verifies `hwnd_belongs_to_our_exe(hwnd)` and uses `DWMSBT_NONE` (`1`) instead of Mica (`2`) on the opaque Settings window. Idle live views now repaint at `125 ms` (bursting to `50 ms` only when controller input changes or during calibration/wizard).
- **Verification**: `cargo fmt`, `cargo clippy --all-targets -D warnings` (GUI & headless), `506` GUI tests, `376` headless tests, and live Windows smoke test side-by-side with the background engine all pass.

## [2.0.8] — 2026-12-28

### Internal Refactoring (Zero Behavior Change)
- **Win32 Wrapper Consolidation (`src/win32.rs`)**: Consolidated 8 duplicated manual Win32 `extern "system"` declarations into shared wrapper functions (one function per commit, zero test files modified):
  - `win32::close_handle` (`CloseHandle`) — removed 5 duplicates in `src/platform.rs`.
  - `win32::post_message` (`PostMessageW`) — unified across `altsnap.rs`, `altsnap/actions.rs`, `install.rs`, `osd.rs`, `platform.rs`, `snap_overlay.rs`, `tray.rs`, and `vkeyboard/mod.rs` (also dropped unused `type WPARAM` in `altsnap.rs`).
  - `win32::set_foreground_window` (`SetForegroundWindow`) — unified across `altsnap.rs`, `platform.rs`, `tray.rs`, and `engine/window.rs`.
  - `win32::get_window_thread_process_id` (`GetWindowThreadProcessId`) — unified across `altsnap.rs`, `file_security.rs`, `install.rs`, `platform.rs`, and `platform/overlay.rs`.
  - `win32::is_window` (`IsWindow`) — reused across `altsnap.rs`, `altsnap/actions.rs`, `install.rs`, and `platform.rs`.
  - `win32::get_current_process` (`GetCurrentProcess`) — unified across `file_security.rs` and `platform.rs`.
  - `win32::open_process` (`OpenProcess`) — unified across `file_security.rs`, `install.rs`, and `platform.rs`.
  - `win32::get_window_rect` (`GetWindowRect`) — unified across `altsnap.rs`, `altsnap/actions.rs`, `platform.rs`, and `engine/window.rs` (keeping `#[cfg(test)] fn GetWindowRect` in `altsnap.rs` so test files remained untouched).
- **Verification**: Every commit passed `cargo clippy --all-targets -- -D warnings` and `cargo test -- --test-threads=1` (`506 passed; 0 failed; 11 ignored`), plus `cargo fmt --all -- --check`.

## [2.0.7] — 2026-12-28

### Typing & Auto-Switch Improvements
- **Expanded Bilingual Dictionaries & Next-Word Bigrams**: Replaced the small inline prediction lists (`187` EN / `140` AR words) with `src/predict_vocab.rs` containing **`1,657` unique English words** and **`875` unique Arabic words**, plus built-in `EN_BIGRAMS` / `AR_BIGRAMS` next-word continuations and learned user bigrams (persisted inside `WordMemory`, guarded by `public_text`, and cleared on "Forget all"). After typing a word and a space, the on-screen keyboard toolbar now suggests up to 3 likely next words.
- **OSK Voice Dictation Shortcut (`Win+H`)**: Added `🎤 Dictate` / `🎤 إملاء` to the on-screen keyboard toolbar. Restores foreground focus to the target app before triggering Windows Voice Typing, with an honest tooltip and updated **Settings → General** privacy note clarifying that while Reverse Controller itself makes no internet connections, `Win+H` uses Microsoft's online speech recognition service.
- **Ready-Made Browser & Media Auto-Switch Profiles**: Added `install_recommended_auto_profiles` and a one-click **Add presets** button in **Settings → Profiles** creating `Browser` (`chrome.exe`, `msedge.exe`, `firefox.exe`, `brave.exe`, `opera.exe`) and `Media Player` (`vlc.exe`, `mpv.exe`, `mpc-hc64.exe`, `wmplayer.exe`, `Microsoft.Media.Player.exe`) profiles from existing presets without overwriting user profiles.

### Fixes, Security & Cleanup
- **Legacy Config Persistence**: `load_resilient` now saves a one-time `.legacy.bak` copy and persists the sanitized config (and refreshes `.bak`) so strict callers never fail; `gui.rs` (`persist_now` / `commit`), the config watcher, and exit save now load existing disk state via `try_load_sanitized` while keeping `save()`, `--validate-config`, and `--doctor` strict.
- **Admin-Only Elevated Shell-Combo Policy**: While elevated, `allow_risky_elevated_combos` in user-writable `config.json` is now ignored. Opt-in is exclusively controlled via `HKLM\SOFTWARE\ReverseController\AllowRiskyElevatedCombos = 1` (DWORD) or `--allow-risky-elevated-combos`. Expanded blocking to cover `Win+R`, `Win+X`, `Win+Pause`, `Win+E`, `Win+S`, `Win+Q`, `Win+I`, `Win+U`, and `Ctrl+Shift+Esc`. Replaced the mutable toggle in **Settings → Advance** with a read-only policy status indicator.
- **Installer Elevation & Account Routing**: Added `platform::relaunch_elevated_and_wait` (`ShellExecuteExW`). Admin users (`can_elevate_same_user() == true`) run `--install` directly with **one** UAC prompt; standard users run `--install --no-launch` and launch the installed app from their own signed-in session without triggering the wrong-account warning.
- **Focus Cache Expiry Fix**: Fixed the `100 ms` vs. `120 ms` poll race by introducing `FOCUS_CACHE_POLL_INTERVAL = 120 ms` and raising `FOCUS_CACHE_MAX_AGE = 350 ms` with a regression test enforcing `MAX_AGE >= 2 * POLL_INTERVAL`.
- **Chord Gate & Overlay Performance**: Widened `ChordGate::WINDOW_SECS` from `65 ms` to `110 ms` for reliable staggered `LB+RB` / `Back+Start` chords; replaced per-frame `bring_to_top` in the on-screen keyboard with `maybe_bring_to_top` (on show, foreground change, or every `500 ms`).
- **Win32 Consolidation**: Centralized `set_window_pos`, `is_window`, `is_iconic`, `is_zoomed`, `HWND_TOPMOST`, and `SWP_*` in `src/win32.rs`, removing duplicate manual `SetWindowPos` / `IsZoomed` / `IsWindow` / `IsIconic` extern declarations across `src/engine/window.rs`, `src/osd.rs`, and `src/snap_overlay.rs`.
- **Verification**: `cargo fmt`, `cargo clippy --all-targets -D warnings` (GUI & headless), `506` GUI tests, and `376` headless tests all pass.

## [2.0.6] — 2026-12-27

### Fixes & Hardening
- **Mouse Hook Dead-Detection Fix**: Replaced the sticky `cursor_moved_while_silent` flag in `src/altsnap.rs` with `update_dead_hook_state` comparing `cb_before` and `cb_after` timestamps across each poll window, eliminating false-positive `WH_MOUSE_LL` reinstalls after normal mouse stops while still catching genuinely frozen callbacks within `1500 ms`.
- **Legacy Config Preservation on Startup**: Added `Config::sanitize_legacy` and `Config::try_load_sanitized` in `src/config.rs` so `load_resilient` clears invalid modifierless legacy hotkeys (e.g. `F1`) and clamps out-of-range values (`snap_distance`, `transparency_step`, `trigger_threshold`) with logged warnings instead of discarding the user's whole config. `try_load` / `validate` remain strict for `--validate-config`, `--doctor`, and GUI Save.
- **Standard-User Auto-Elevation Fix**: Added `platform::can_elevate_same_user()` (`TokenElevationTypeLimited`) so installed copies do not auto-elevate for non-admin accounts into a second-admin-account UAC deadlock; manual elevation remains available from the tray.
- **Elevated Shell-Combo Protection**: Added opt-in `allow_risky_elevated_combos` (default `false`) in `Config` and **Settings → Advance**. Privileged system-shell chords (`Win+R`, `Win+X`, `Win+Pause`) are now blocked while elevated with an OSD notice unless explicitly enabled.
- **Password-Field Learning Defense in Depth**: Added `FOCUS_CACHE_MAX_AGE = 250 ms` timestamp expiry on `CachedTextFocus` and guarded `AcceptPrediction` learning with `self.public_text`.
- **Code Structure**: Extracted `parse_cli_args`, `spawn_text_click_watcher`, `spawn_hotkey_listener`, `spawn_engine_loop`, `spawn_watchdog`, and `spawn_run_watch_safety_net` from `main()` (reduced from `1064` to `632` lines).
- **Verification**: `cargo fmt`, `cargo clippy --all-targets -D warnings` (GUI & headless), `501` GUI tests, and `373` headless tests all pass.

## [2.0.5] — 2026-12-27

### Highlights
- **Daily UX, Controller Chords & Import Safety**: Disabled the global `Ctrl+K` hotkey by default with one-time migration for legacy installs, required modifier chords (`Ctrl`/`Alt`/`Shift`/`Win`) with inline + save-time validation, added `ChordGate` (`65ms`) for `LB+RB` and `Back+Start` so staggered chords never misfire while keeping quick taps responsive, dropped the redundant `Start` `ToggleEnabled` binding from defaults, fixed `Action Studio` refusal on `Action::Modifier` bindings, fixed `blueprint` badge when modifier is rebound to `L3`, added `LB+RB` note in Action Studio, added SemVer/prerelease comparison in launch updater checks, fixed quiet uninstall forwarding, and changed `--import-amgp` to merge with atomic backup, preserve `disable_in_fullscreen`, refuse unreadable target configs, and report skipped items.
- **Security Hardening**: Enabled static CRT (`+crt-static`) and `/DEPENDENTLOADFLAG:0x800` plus `SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32)`, added elevated wrong-account SID mismatch checks blocking wrong-user config/task writes, delegated safe `shell_open` targets to `explorer.exe` when elevated, stopped portable copies from auto-elevating, and added `risky_elevated_combos` (`Win+R`, `Win+X`, `Win+Pause`) warnings and privacy notice in `--doctor`.
- **Stability, Performance & CLI**: Fixed task-switcher detection order for explorer-hosted `Alt+Tab` switchers, restored rolled/opacity-adjusted/app-pinned windows on exit and panic, switched `engine/window.rs` to `ShowWindowAsync` with `GetWindowPlacement` restore, offloaded wheel transparency changes and added dropped-hook detection, removed ineffective hook-thread `SetCursor` calls, preserved CLI args + added `--wait-instance` on elevated relaunch, validated `snap_distance`/`transparency_step`/`trigger_threshold` with saturating math, cached UIA `focused_text_context` and `.reset` checks off the render path, throttled `bring_to_top`, offloaded profile loading off the engine lock, resolved Windows Fonts via `SHGetKnownFolderPath`, localized OSD volume notifications, removed duplicate prediction words, fixed CLI error exit codes, and updated `--help` and README docs.
- **Modernized Obsidian + Warm Amber UI/UX**: Elevated palette/surface hierarchy with ambient shadows, modern animated toggle switch, translucent pill badges, sidebar active indicator rail (LTR left / RTL right), refined header/footer bars, upgraded Dashboard walkthrough with numbered completion orbs, logical-order Arabic wrapping (`t_wrapped`), and WCAG contrast + RTL geometry automated verification.
- **Architecture & Zero Dead Code**: Removed all file-level `#![allow(dead_code)]`, unconditional `#[allow(dead_code)]`, and `#[allow(unused...)]` attributes across `src/`, pruned unused Win32/platform helpers, extracted `src/gui/theme.rs` and `src/altsnap/actions.rs`, moved `is_fullscreen()` out of `overlay.rs`, gated GUI-only helpers behind `#[cfg(feature = "gui")]`, renamed `mouse.altsnap_*` to `mouse.precision_*` with serde aliases, replaced duplicate `CloseHandle`/`MoveFileExW` declarations with the `windows` crate, extracted `main.rs` helpers, and fixed `package.yml` provenance glob to `dist/**/*.exe`.
- **Verification**: `cargo fmt`, `cargo clippy --all-targets -D warnings` (GUI & headless), `499` GUI tests, `371` headless tests, WCAG AA/AAA palette tests, `ChordGate` timing matrix, Bluetooth disconnect/reconnect recovery, live `Ctrl+K` migration, `--wait-instance`, `--import-amgp`, and 7/7 safe native Windows integration tests all pass.

## [2.0.4] — 2026-12-13

### Highlights
- **Redesigned Settings UX & Fake 3D Controller**: Replaced flat navigation with a grouped 9-page sidebar (`Getting started`, `Controls`, `System`), removed redundant `Home` and `About` pages (folding privacy/license info into `General`), added a sidebar quick profile switcher, and introduced a Fake 3D controller blueprint in `Buttons` with conflict warnings in the header.
- **Synced Controller Glyphs & Interactive Walkthrough**: Added `ControllerStyle` (`Xbox`, `PlayStation`, `Switch Pro`) synchronization for both the Fake 3D canvas and `Getting started` button glyphs (`PadGlyph`), placed inline alongside each walkthrough step and shortcut explanation.
- **Binding Presets & Advance Page**: Added conflict-free `BindingPreset` layouts (`DesktopDefault`, `MediaSofa`, `Browsing`) in `Buttons`, engineered `AltSnap` / `Windows` presets, and isolated power-user / diagnostic / reset options into a searchable, collapsible `Advance` page.
- **Security, Stability & Dependency Hardening**: Fixed GUI/keyboard edge-case bugs, updated `serde_json` to `1.0.157`, regenerated `THIRD-PARTY-NOTICES.txt`, and verified the full GUI + Headless test suites and clippy checks.

## [Unreleased — v2.0.4-rc.3] — local engineering candidate

### Input Core vNext (local development)
- Audit native AltSnap: controller LB+RB window operations and bindable actions do not require a mouse hook, while physical Alt+Drag is intentionally opt-in. When physical input is enabled, disable the global hook during fullscreen game pass-through or manual engine-off, discard an interrupted drag on unhook, ignore any injected mouse event, and preserve the hook handle if Windows refuses removal. Bound hook retry/log frequency and retain responsiveness if the Windows timer cannot be created. Add native hidden-window move/resize/snap and Win32 hook-installation tests.
- Serialize an entire controller chord, on-screen keyboard shortcut and Unicode batch with one reentrant-per-thread dispatch transaction, so concurrent typing cannot appear between shortcut DOWN/UP events. A shared modifier is no longer misclassified as a partially delivered shortcut, and an already held terminal key cannot falsely complete a one-shot action.
- Recover partial UTF-16 Unicode batches by compensating an unmatched DOWN with its exact scan unit; retry rejected Unicode UP events before any new key or text through the input watchdog. Suppress prediction/learned-word context after incomplete or rejected character/string delivery. Virtual-keyboard shortcuts now require their modifier DOWNs and terminal DOWN to succeed, preventing bare C/Enter from leaking when Ctrl/Shift was rejected; without logging sensitive text.
- Restore automatic desktop-input suspension in the active user settings. During fullscreen, pass Back+Start and Guide entirely to the game; do not execute stale desktop shortcuts when the game closes until those buttons are released. Drop pending controller commands on entry and refresh the fullscreen cache immediately when foreground focus changes.
- Route task-switcher arrow, Enter, Escape and Delete actions through acknowledged key ownership and pending-release recovery; only confirm navigation feedback after delivery.
- Preserve pending key-up recovery after a partially delivered repeated tap, an interrupted repeat, or an epoch-invalidated key press; do not inject another tap before a stale release succeeds.
- Recover a partially accepted raw Guide-key suppression tap through a compensating key-up and the input watchdog.
- Make keyboard pointer mode and drag lock claim mouse-button ownership only after an accepted press. Reject double-click actions that would borrow a drag owner's held button and produce no native click edges.
- Quarantine held controls when a controller reconnects after a confirmed disconnect or a long polling gap, including recovery on the same XInput slot. Consume both Back+Start members until the full toggle gesture is released, and clear stale task-switcher repeat state on recovery.

### Reliability and privacy repairs
- Reduce a confirmed WinMM/DirectInput idle handle leak when no XInput or generic controller is connected. On the test machine, repeat `joyGetDevCapsW`/`joyGetPosEx` probes left registry `Key` handles open under DirectInput calibration paths. Probe WinMM only during bounded startup retries, a sparse capped fallback, or after Windows device-change notifications, instead of every two seconds indefinitely. Preserve immediate XInput scans and generic-pad hotplug recognition. Active generic-controller WinMM polling still needs process isolation or a replacement input backend; do not call this a full driver-leak repair.
- Reliability hardening: after repeated on-screen keyboard show/hide cycles, a hidden eframe event loop could fail to wake for an ordinary `request_repaint` at shutdown, delaying UI-thread join until a native window message arrived. Shutdown now posts asynchronous `WM_CLOSE` only to the verified, process-owned keyboard HWND, then joins normally; it does not send cross-thread synchronous messages or touch foreign windows. An opt-in native 60-cycle stress regression checks each visible/uncloaked and hidden/cloaked transition and requires prompt shutdown.
- Defer virtual keyboard/radial renderer initialization until the overlay is actually requested: an invisible startup no longer allocates an eframe graphics device and swapchain. Wake the parked overlay worker on the first show and at shutdown, preserving the native owner-thread visibility and DPI reconciliation paths. Cover pre-first-show suspension, wakeup and no-renderer shutdown with regression tests.
- Stability Gate: use native screen coordinates for normal AltSnap move/resize rather than workspace-relative restored coordinates that can jump when the taskbar sits on the top or left. Reject invalid geometry instead of using a zero-sized phantom rectangle. Win32 pin/roll actions check `SetWindowPos` results; synchronous same-thread topmost requests additionally check `WS_EX_TOPMOST` actually changed, because Windows can acknowledge a request yet leave a hidden/inactive window unpinned. Foreign-thread requests stay nonblocking and are labelled *requested*, not confirmed. Failed roll requests preserve their remembered original height.
- Exercise 48 repeated controller Window→Fullscreen→Desktop transitions with held LB+RB in the actual engine reducer; ensure no automatic re-grab and no leaked window/input owner. Add native hidden overlapped-window geometry, pin/unpin and roll/unroll tests, accounting for OS-enforced minimum titlebar height. Document the 10-second idle CPU and RAM sampling methodology separately from gameplay or load claims.
- Bind the native keyboard HWND to a verified in-process window property, never to an unrelated window with the same title or a recycled HWND; avoid synchronous GetWindowText requests from non-UI threads.
- Keep DWM's cloak through the first correctly measured keyboard/radial frame before revealing an overlay reopened on another DPI. Add native compositor and close-button event regressions.
- Block automatic keyboard reappearance during fullscreen desktop-input suspension, discard stale text clicks, and recheck the fullscreen gate at the point of showing.
- Retire committed and rolled-back installation journals atomically before recursive cleanup. An interrupted directory delete can no longer cause a completed install to replay old backups.
- Migrate the legacy application-data directory to ReverseController without deleting originals, following junctions, or overwriting newer conflicting files. Preserve legacy single-instance identity while old builds can exist.
- Rename newly created startup Run values and logon tasks. Register scoped per-user logon triggers with the correct SID; preserve an existing task until the replacement has been registered successfully.
- Stage installation folders for uninstall by reversible rename; do not delete their contents before uninstall registration succeeds. Add rollback and recovery regression tests.
- Fix the keyboard overlay's ghost-grey rectangle after hiding: remove the independent DWM Acrylic backdrop from its transparent eframe window, cloak it before asynchronous hide, serialize visibility transitions, and reconcile them on the window thread.
- Remove conflicting native window ownership: the controller/text watcher now queue nonblocking ShowWindowAsync visibility transitions only; the eframe window thread owns all geometry and synchronous native window updates. This prevents a confirmed cross-thread SetWindowPos/visibility-lock deadlock reproduced by concurrent open/close requests.
- Remove the unused global mirrors of keyboard size/preferences, so the UI has one authoritative layout and preference owner instead of a stale parallel copy.
- Stress-test the real eframe/WGPU window against 1,280 concurrent cross-thread visibility requests across eight independent sessions, plus 160 deterministic hide/show cycles.
- Add native Win32 regression coverage for transparency, Topmost/NoActivate/tool-window styles, and 32 consecutive show/hide cycles.
- Align the optional signed accessibility build with administrator-account launch preference using highestAvailable, while reporting actual Windows TokenUIAccess permission in --doctor.
- Serialize mouse button injection with OS acknowledgement, track failed releases independently from active owners, and reconcile watchdog epochs to avoid stuck or phantom mouse clicks after cleanup races.
- Detect failed key injection and rejected key-up events, preserve pending cleanup without leaking a reference count, and retry pending releases without disturbing active holders.
- Repeat emergency input cleanup while the input loop remains stalled, rather than assuming an initial UIPI-denied attempt succeeded.
- Allow users to forget learned words even if the settings process has not yet seen a disk save. Serialize the reset-marker and memory-file changes across processes, so a new-generation flush cannot be deleted by a concurrent reset.
- Make learned-word capacity eviction deterministic for equal-ranked words.
- Stop the installed instance before replaying an interrupted installation, and avoid replacing an already-correct executable held open by another process.
- Keep uninstall registration until startup cleanup and all file removals succeed; preserve the old uninstall path when a tombstone cleanup fails.
- Report failed launch attempts instead of silently exiting, and do not misclassify inaccessible legacy scheduled tasks as absent.

### Release status
- **Not published.** This is a local release candidate, not an assertion that all bugs are eliminated.
- Remaining manual acceptance includes administrator UAC, multiple Windows users, physical controllers, multi-monitor DPI and reboot-time cleanup; tasks belonging to other users require a documented machine-wide cleanup strategy.

## [v2.0.3] — 2026-12-06

### Fixed
- Prevent externally posted Windows command messages from invoking elevated tray commands; retain graceful shutdown and compatibility with the previous updater.
- Preserve the original per-user Windows gamepad navigation setting if backup creation fails, and retain its recovery record if restoration fails. Avoid modifying an unrelated machine-wide preference.
- Restore only keys and mouse buttons injected by this process, without releasing physical buttons or modifiers held by the user.
- Retry failed start-with-Windows reconciliation, distinguish Task Scheduler access failures from absent tasks, and avoid creating duplicate startup entries after task-removal errors.
- Recover interrupted multi-file installations from journaled previous bytes and recover the previous Start-menu shortcut and uninstall registration too; retain recovery records when metadata rollback fails and support extended-length Windows paths.
- Report uninstall failures instead of showing a false success; retire the installation directory before deletion so pending reboot cleanup cannot target a future reinstall.
- Scope updater shutdown to processes running from the installed executable path, wait for real process termination, and leave independent portable sessions untouched.
- Preserve autostart registrations when the main settings file and its backup are corrupt or inaccessible; recover a valid preference from the backup rather than silently disabling it.
- Isolate diagnostic keyboard and synthetic-gamepad runs from Windows gamepad-navigation overrides, startup reconciliation and global AltSnap/hotkey registration.
- Correct the Start-menu shortcut icon path and surface installation startup-registration failures.

### Release
- Publish only the standalone Windows EXE and portable ZIP. The ZIP carries licenses and supporting notices; release notes carry the standalone SHA-256 digests.
- Automated tests do not replace checks of actual installation/UAC, multi-user Windows accounts, physical controllers and monitors, or renderer behaviour.

## [v2.0.2] — 2026-12-06

### Fixed
- Isolate settings-page widget state and use an opaque window background to mitigate navigation flashes. Actual GPU red-flash resolution still requires on-device confirmation.
- Retry brief Windows file-sharing conflicts during atomic replacement and report deferred configuration recovery when restoring the file fails.
- Use SDK-managed MSAA interfaces/VARIANT storage and lifetimes, eliminating the incorrect x64 ABI definition.
- Reject conflicting profile/button saves, apply live split-keyboard preferences, and preserve automatic profiles across unrelated settings updates.
- Share injected key ownership across pressers and retain held state through taps, repeats, and owner destruction.
- Reserve the builtin Default identifier and migrate legacy colliding files without discarding their bytes.
- Preserve damaged configuration bytes in exclusive recovery files before replacement; defer writes when preservation fails.
- Leave app-owned layered rendering untouched and reverse only opacity styles added by this process.
- Read move pacing from the window's monitor and refresh it across monitor/mode changes; remove blocking SendInput retries.
- Enumerate snap targets outside the optional mouse hook and restore foreign windows asynchronously using saved geometry.
- Stage install files and retain recovery journals/backups; restore files, shortcuts and installer-owned registration values on reported failure.
- Migrate eframe/egui to 0.34.3 and winit to 0.30, using the maintained skrifa/vello font stack on Windows and webbrowser 1.2.8. Remove advisory exceptions after a clean Windows OSV scan.
- Handle hidden-keyboard preferences/cancellation/shutdown through eframe's logic callback, and invalidate stale key owners after watchdog cleanup.
- Restore the original profile bytes when its accompanying settings save fails, keep a recovery copy if rollback fails, and serialize profile writers across processes.
- Release single-instance probe handles before retrying and hold the actual instance handle with RAII.
- Persist automatic-rule registration order: newer or changed program rules win, while display-name and button edits preserve priority; legacy ties use a stable filename order.
- Smooth controller window dragging, pace native move requests, wait for the last acknowledged rectangle, bound pending travel, and keep the pointer on the title bar to avoid content hover popups.
- Draw the language key as a vector globe in both languages. Reassert keyboard topmost status without activating the target window.
- Apply Shift to Tab, navigation keys and Ctrl+Shift shortcuts without applying Shift twice to Unicode text.
- Recognize L3+R3 in either order within a 120 ms chord window; keep individual stick actions available on release or timeout.
- Handle split-mode switching from the toolbar and reposition mode, and preserve queued typing/deletion across slow frames with a bounded per-frame drain.
- Cancel retained input on close/reopen and allow effective keyboard fit zoom below the configurable size minimum on small high-DPI screens.

### Accessibility distribution
- Add an opt-in UIAccess manifest and signing/verification parameters for packaging. Above-Start behaviour requires a trusted signature, a protected installation and hardware acceptance; ordinary unsigned portable builds do not claim it.
- Keep keyboard auto-opening exclusive to controller text clicks; physical mouse use no longer opens it.
- Restore the actual language/layer window size on every opening, including hide/show between UI frames, and fit oversized keyboard zoom to the monitor work area.
- Keep non-XInput controller polling active, restore acceleration, share the response curve with the engine, prioritize modified stick bindings, and deterministically ignore duplicate bindings.
- Do not preview or learn text unless UI Automation identifies a public text field; clear context across fields/navigation and remove typed characters from diagnostic tracing.
- Replace leaked prediction strings with owned frame results; propagate forget requests across processes even for unsaved words.
- Apply Windows display topology presets and inspect path activity using the proper flag.
- Preserve live controller toggles and profile choices across unrelated saves, distinguish explicit settings commands, persist edited profiles, reload changed automatic profiles, and convert legacy AMGP profiles before editing.
- Handle self-closing AMGP buttons and the negative XInput axis limit correctly.
- Scope haptic pulses to their controller slot and pin the DLL throughout asynchronous calls; do not override a game's rumble.
- Retire the running image to a unique name before delayed removal, report installation failures, and remember portable mode on a fresh account.
- Keep Settings-only launches from modifying Windows gamepad navigation; use actual filesystem ACLs and per-user task identities for elevated autostart.
- Resolve joystick USB IDs from the OEM registry identity rather than assuming multimedia IDs are USB IDs.

### Build and distribution
- Isolate test files and make registry, global hook and Task Scheduler integration tests opt-in.
- Gate formatting, both test/Clippy configurations, release builds, dependency advisories and generated notices; pin GitHub actions to immutable commits.
- Embed and install dependency/font notices; add local extraction and an About button. Add packaging manifests, hashes and a build-provenance workflow without publishing a release.
- Update url to 2.5.9, rustix to 1.1.6 and tokio to 1.53.3; verify the locked Windows graph without accepted advisory exceptions.
- Provide an explicit Glow compatibility renderer through REVERSE_CONTROLLER_RENDERER=glow.

Maintainer clarification: the application was built from scratch in Rust; behavioral compatibility is not source reuse. See docs/PROVENANCE.md.

Interactive controller, graphics, multi-monitor and install/reboot acceptance remain necessary; see [repair acceptance](docs/REPAIR_ACCEPTANCE.md) for what still needs hardware confirmation.


## [v2.0.1] — 2026-12-06

### Licensing and identity
- Adopt the unmodified PolyForm Noncommercial License 1.0.0 for the current release, following the owner's confirmation of relicensing authority. Third-party dependencies retain their own licenses.
- Replace the executable, settings-window and tray artwork with the supplied golden controller identity; preserve the tray's existing status indicators.
- Provide a reproducible icon encoder with ten ICO resolutions and transparent PNG/RGBA assets.
- Update both README guides, About/license labels, executable copyright metadata, and licensing-transition documentation.
- Withdraw previous GitHub release entries/downloads after verified replacement packaging.

Controller input, bindings, keyboard behavior and installation logic are unchanged.


## [v2.0.0] — 2026-12-06

Release packaging of the existing main-branch application, with updated English and Arabic installation/build documentation. No application behavior changes were introduced during release preparation. The changes below were already present on main since v1.3.7.


### A live Buttons page
- **The Buttons page is now an exploded blueprint.** Every physical control sits in a callout around a drawn controller: leader lines tie each card to its button, a press glows on the pad, and both sticks show their live position. The three layers have their own tabs and a badge that names the layer the pad is physically in right now.
- **Click any control to open Action Studio.** Buttons and triggers get a press-to-bind keyboard recorder that accepts single keys and chords, a **Repeat while held** switch, and a searchable two-column shortcut library with category filters. Sticks get role cards with invert and flip toggles. The studio stays open while the role is adjusted, and every change lands in the page immediately.
- **The second layer is edited in place.** Existing shortcuts carry their modifier prefix and a remove button, missing ones are offered as a dashed **Add shortcut** row, and the reserved `Back + Start` chord is called out. Swap sticks and restore defaults sit next to the view switch; a conflict card names any button that is bound twice.
- **The page is live.** Home, Buttons and Pointer now refresh while a controller is connected, not only the Controller and Getting started pages, so presses, stick positions and the response curve move as you play.
- **The Pointer page draws the response curve.** A 260×130 graph shades the dead zone, cruise, fine-movement and saturation ranges and puts a live dot on the curve for the left stick.
- **Blueprint or list.** The view switch keeps the spatial blueprint for wide windows and a compact list for narrow ones; below 620 px the list takes over on its own, with the header renamed to match.
- **Arabic mirrors all of it.** The blueprint columns, callout text and remove buttons, the Action Studio header, stick cards, recorder, search, filter pills, catalog columns and checkboxes all follow the right-to-left reading order.
- The sidebar now scrolls at the minimum window height, so the language switcher at the bottom of the rail stays reachable instead of being clipped.

### Controller-first window control
- **New window mode: hold `LB + RB`.** The pad becomes a window layer with no mouse involved: right stick moves, left stick resizes, `A` pins, `B` closes, `X` rolls up, `Y` cycles transparency, `Start` maximizes/restores, and the D-pad snaps or maximizes/minimizes. Entering and leaving the layer releases everything the normal bindings held, so no key or click can stick. Both sticks must return to centre once after entering, so a stick already pushed cannot grab a window by accident.
- **Window mode shows what it is about to do.** A resize outlines the window and picks out the edges that are moving, and a short toast names the side that was grabbed and how to grow or shrink it. `Back` cancels an in-progress move or resize and puts the window back where it was picked up (a maximized window goes back to being maximized).
- Window management runs entirely from the controller: `Back + right stick` moves the window under the cursor, `Back + left stick` resizes it, `Back + D-pad` snaps, and pin, roll up, transparency, send-to-back, close, minimize and quadrant snap are bindable actions. No physical mouse or keyboard modifier is required.
- The low-level mouse hook is now a **physical-only compatibility layer, off by default**, so an installed AltSnap or PowerToys keeps working. Opt in under *Windows → Let a physical mouse & keyboard use window control too*.
- The feature is presented as **Window Management**; the "AltSnap" name is no longer used in the UI.

### Settings window
- **The second layer is named after the button that actually opens it.** Its card, its rows, the shortcut dropdown and the conflict warnings used to say "Back + …" even after the modifier was moved to another button; they now follow the bindings, including the side of the conflict that belongs to the second layer. The reserved `Back + Start` chord, which the engine always reads literally, still says so.
- **Numbers mean something now.** Dead zones, trigger travel, cruise, saturation and fine-movement zones read as a percentage of the stick or trigger; pointer, axis, sniper and scroll speeds carry `px/s` or `ticks/s`; fine-movement and sniper speeds read as a percentage of the pointer speed. Controls that had no explanation got one.
- **The pointer presets only change speed and acceleration.** They used to clear the per-axis speeds, the fine-movement toggle and the 8-way gate as a side effect, which silently threw away settings the user had made.
- **Windows page corrected:** the window mode text said "Back + …" for the `LB + RB` layer, and *Maximize on Top Drag* looked like a controller feature although only a physical mouse can trigger it.
- The sidebar language switch gained **Auto** to match the General page.
- **The Arabic sidebar keeps the same padding on both sides.** The pane's width is applied to what it contains, so the frame's margin pushed the mirrored (right-hand) sidebar outward instead of inward: the selected item sat against the window edge and the long language choices widened the pane, squeezing the page beside it. The padding now lives inside the pane, and the language choices are compact and ordered right-to-left so they fit it.
- **The language names read correctly while the window is in English.** The Arabic entry on the General page was drawn backwards and unjoined, because it was the one label that went out without being reshaped for the text renderer. Each language is now named in its own script in both modes.
- The AlSnap page's *Magnetic Edge Snapping* and *Transparency* cards are greyed out while **Window control** is off, instead of accepting settings that nothing reads.
- The tray menu is no longer written in two languages at once: it follows the chosen language, calls the toggle *Desktop control* and shows its state as a check mark; the status line says desktop control instead of repeating old branding. The tooltip follows the same language, including the profile and battery words.
- On-screen messages follow the settings language too: the enable/disable banner, the snap result, the drag-lock toggle, the window-mode, resize and cancel toasts, the window-action toasts (pin, roll up, send to back, transparency), the battery and profile messages, the volume fallback and the damaged-settings notice no longer come out in English while the rest of the program is in Arabic. The engine sets the language from the saved configuration, so a run without the settings window (logon task, portable copy) is covered as well.

### Install & startup
- The app now installs per machine into `%ProgramFiles%\Reverse Controller` behind a single administrator prompt. Previous `%LOCALAPPDATA%` installs migrate on the next run; the old folder, Start-menu shortcut and Installed-apps entry are removed.
- **Start with Windows** registers one elevated Scheduled Task and no per-user Run entry. The task only ever points at the protected install folder, so a standard user cannot swap the binary and inherit its rights. Sign-in no longer shows a consent prompt, and two copies no longer race for the single-instance lock.
- A portable copy keeps working; its **Start with Windows** uses the ordinary per-user entry and never elevates.
- The logon task is not disabled while on battery and has no three-day execution limit, so unplugging a laptop or leaving it running for a long time no longer stops it.
- `--install` and `--uninstall` request elevation themselves; `--autostart` never raises a prompt.

### Windows' own interfaces, used directly
- The **logon task** is made through the Task Scheduler's own interface instead of the `schtasks` command line program. The path of the program and its argument are handed over as they are, so no command line is built at all. Registering a task still needs administrator rights, exactly as before.
- The **display layout** (PC screen only, external only, extend, duplicate) is changed through the display configuration interface Windows documents, instead of `displayswitch.exe`. Windows is asked whether the layout is possible before it is asked to do it, so a layout the computer cannot do is refused with a message rather than attempted, and the screens are read back afterwards to confirm the change happened. The computer's own screen is recognised by what Windows reports about it, not by its name.
- The **Start-menu shortcut** is written through Microsoft's own bindings for the shell's interface, so the shapes of the calls come from the SDK rather than from this program.
- No command line is built anywhere in the program now, so the code that quoted arguments for one has gone with it.

### Security
- `xinput*.dll` is loaded from `System32` only. With no external tool started by name, a same-named program or library planted next to a portable copy, or in the folder the program was launched from, no longer runs with the program's rights — which may be administrator rights.

### Fixed
- **The pointer stays on the window that is being moved.** It was parked 15 px below the window's top edge and only put back after the window had travelled 32 px, so dragging downwards (or quickly) left the pointer just above the window — over whatever was there instead. It is now parked on the window's centre, and the distance it may lag by shrinks with the window, so even a small window cannot slide out from under it. Holding the stick still leaves the pointer inside, and a window that is let go has the pointer put back on it if it had drifted off during a resize.
- **Letting go and pushing the stick again no longer grabs a different window.** The engine now remembers the window it was just moving and picks that one up again while the pointer is still on it, instead of asking what is under the pointer: a window that happened to be over that spot, or the lagging pointer, was picked up instead, and the drag looked like it jumped to another window.
- **A window no longer gets dropped when the stick sweeps through the middle.** Changing direction used to dip the stick inside the release threshold for a frame or two, which let the window go; the next frame then picked up whatever was under the pointer — sometimes a different window, since the window had moved out from under it. Letting go now requires the stick to stay inside the threshold for a moment. Nothing moves while it is in there, so the wait is not felt. Resizing had the same problem with both axes.
- **Moving a window no longer needs both sticks centred at once.** Entering window mode while the mouse stick was still held — for example while aiming at the window you wanted to move — left the move stick dead until the other stick was centred. Each stick now arms on its own, so holding one does not block the other.
- **A window that is being moved or resized no longer jumps.** The stick has to come back well inside the dead zone before the window is let go, instead of the window being put down and picked straight back up whenever the stick sat at the edge of the dead zone.
- **A window is not resized larger than the screen it is on.** It could be made arbitrarily large before, which left a window that could not be reached and could not be put back.
- **A window cannot be dragged out of reach.** A strip of it is kept on the screen, so that it can still be picked up with the controller.
- **Moving and resizing a window no longer falls behind.** The window is only asked to move once it has got there, so the requests cannot pile up behind a program that is slow to move or redraw its window. Measured on a window in another program: 120 requests left 108 of them still waiting, and the window trailed further and further behind while it was being dragged.
- **Moving and resizing no longer fight over the same window.** Only the stick that picked the window up drives it; before, the resize overwrote the move's position every frame, and a move parked the pointer on the title bar so the next resize always took the top edge.
- **Resizing no longer yanks a window that is already larger than the screen, or smaller than the usable minimum, to the limit.** The limits only bound the change now, so the first twitch of the stick leaves the window alone.
- **Window snapping lines the visible frame up with the screen.** Windows 10/11 windows have an invisible resize border, so halves, quarters and drag-to-edge used to leave a strip of desktop along the edge. The border is measured per side and compensated, for the stick, the mouse and interactive resizing alike.
- **Centring a maximized window gives back the window's previous size** instead of centring it at the size of the screen.
- **A window that is closed while it is being moved or resized is let go.** Its handle used to stay grabbed, and the pointer kept being warped to a window that no longer existed. The stick cannot immediately take hold of the window that is now underneath it either, so it has to be released before it grabs again.
- **Resize snapping follows the window's own screen**, not the pointer's, and moving a window on a monitor above the primary one no longer parks the pointer on the top of the main screen. Monitors to the left or above the primary one, with their negative coordinates, were checked against the geometry tests too.
- **Dragging between monitors with different scaling follows the window's new size.** Windows resizes a window when it moves to a screen with another scale factor; the drag kept using the size from before, so the drop zones and the keep-on-screen clamp were worked out for the wrong shape.
- **Dragging a window into a top corner takes the quarter instead of maximising.** The corner zones were previously reachable only by stopping 1–40 px short of the top edge; a window wider or taller than the screen also read as being at an edge wherever it was, so it could be half-snapped by accident.
- **Moving a window with the stick is free movement, with a light grip at the screen edges and corners.** The stick no longer picks a half or a quarter for you: there is no snap-zone preview and the window is not tiled when it is let go; snapping and maximizing are what the D-pad is for. A window that comes up to the edge of the screen is lined up with it and stays lined up while the stick is still; pushing the stick towards the edge still carries the window past it to the next monitor, but a window that is already lined up now has to be pulled a little way out before it comes off, so a nudge no longer undoes the line-up. The grip band grows with the distance travelled in a frame, so a window moving at full stick cannot jump over it, and once one axis is gripped the other is caught from a wider corner band, so a window aimed at a corner sticks in it instead of sliding past. The grip is only ever drawn, never written back as the window's position. The window still stays reachable on the screen and can be carried to another monitor, where it is kept on that screen.
- **The stick move glides instead of stepping.** The window's free position was rounded back to whole pixels every frame, so a gentle push lost its fraction and the window crept in one-pixel steps, or not at all, until the stick was pushed harder. The fraction is now kept, so fine positioning is smooth.
- **Moving and resizing start from a standstill.** The stick's travel used to be measured from the centre, so the window set off at a quarter of its top speed the moment the stick left the dead zone and the first part of the travel was unusable for fine positioning. It is now measured from the edge of the dead zone, with a slight curve, so a light push creeps and a full push reaches a higher top speed (1200 pixels per second for the move, against 900).
- **The stick move no longer warps the pointer on every frame.** It is moved only when the window has travelled a few dozen pixels, which takes a constant stream of system-wide mouse moves out of the loop.
- **Resizing grabs a side and keeps it.** Push the stick in the direction of the side or corner to grab it, then push away from the window to grow it and pull back toward the window to shrink it. The opposite motion used to grab the opposite side and grow the window the other way, so there was no way to make a window smaller. Releasing the stick and pushing again grabs a different side. A short toast names the side that was grabbed (`Top edge`, `Bottom-right corner`) and how to grow or shrink it, because the coloured outline alone did not say which way the window would move.
- **Resizing is quicker and the outline follows the window, not the request.** The resize moved at 900 pixels per second, about a screen width every two seconds; it is now 1500. The outline was drawn from the requested rectangle at 30 Hz, so it ran ahead of the window by however far the window was behind and stuttered; it now follows the window's real rectangle at 60 Hz.
- **A side stops dead at the edge of the screen.** Pushing up stops at the top of the screen and does not go past it, whatever the stick does; the same for the other three sides. A window that arrived larger than the screen can be pulled in, but not pushed further out. The window never shrinks below a usable 160×100.
- **Resizing follows the side that was grabbed, not the pointer.** The pointer is a poor guide here because window mode parks it on the window it is working on, so every resize used to take the top edge.
- **Window mode acts on the window it is handling.** The D-pad snaps the window that is being moved or resized, or the one under the pointer when none is, instead of sending `Win+Arrow` to whatever window happened to be focused. A face button or the D-pad pressed while a window is held ends the gesture first, so the stick cannot pull the window straight back from the snap. The pointer can drift off a window as a resize grows it; the actions still go to that window.
- Window actions that move, roll up or close the window now always end the stick gesture, so the held rectangle cannot fight the action on the next frame.
- The physical-mouse compatibility hook no longer swallows every mouse move while Escape is held with the modifier but no drag is in progress.
- A second mouse button pressed while a physical-hook move or resize is in progress no longer replaces that gesture with a new one.
- Releasing a mouse button that did not start the physical-hook drag no longer ends the gesture in progress, and Escape puts a window that was maximized before the drag back maximized instead of leaving it restored.
- **A plugged-in screen that is off can be turned back on.** *External only*, *Extend* and *Duplicate* used to keep only the screens that were already on, so a projector that was connected but switched off stayed off; every connected screen the chosen layout asks for is now turned on.
- **Uninstalling removes the program itself.** The running executable and its folder are now removed at the next restart; before, the protected copy in `Program Files` was left behind.
- Two bindings holding the same key (for example `LT` and a `Ctrl+…` combo) no longer release it while the other is still held; key presses are reference-counted.
- Auto-repeat resyncs after a stalled frame instead of firing a burst to catch up.
- `Back + L3` drag lock and profile Next/Previous fire once per press edge instead of toggling twice.
- Disabling, disconnecting, or pausing for a fullscreen app now releases any in-progress stick window move or resize.
- `ActivateProfile` rejects names that could escape the profiles folder.
- Loading a damaged config now restores the backup or resets to defaults and logs the outcome, instead of silently returning defaults.
- The dynamically loaded XInput library clears its cached function pointers before unloading.
- A crash, panic, stalled input loop, or forced exit now releases **every** injected key (not just modifiers) and stops rumble; entering window mode also releases a drag-locked click.
- The on-screen keyboard no longer writes typed characters — including passwords — to `debug.log`.
- Input blocked by an elevated foreground window (UIPI) no longer makes the loop retry for 5 ms per call, and the failure is logged at most once every five seconds.
- Starting the app from a terminal no longer hides the terminal, and result-printing flags such as `--validate-config` and `--print-default` stay visible.
- Reloading settings no longer reads and parses `config.json` while holding the engine lock.
- The input loop requests a 1 ms timer while running, so its 8 ms frames reach ~125 Hz instead of rounding up to Windows' ~15.6 ms tick (~64 Hz); pointer motion and window dragging are smoother.

### On-screen keyboard
- **The Size setting now changes the keys, not just the window.** It used to multiply the window while the layout stayed put, so a smaller setting grew a bigger window around the same small keys; the overlay now zooms the whole keyboard (keys, glyphs, padding) and the window follows. The slider now offers the same 50%-300% range the settings file already accepted; it used to stop at 150%.
- **Changing the size while the keyboard is open no longer resizes it around a stale layout.** The zoom is applied on the next frame, so the window and the keys change together instead of showing one frame of keys drawn for the old size.
- **The keyboard keeps its place on a multi-monitor desktop.** Dragging it and remembering where it was used one scale factor for the whole desktop, so on displays with different scaling it drifted, and the saved position was read back in the wrong unit. Both the drag and the saved position are now in physical pixels, looked up per monitor.
- **Moving it with the stick is time-based.** The speed depended on the frame rate, so a slow frame made the keyboard jump; the travel is now measured in seconds and a resting stick moves nothing.
- **Dragging it no longer switches on "Remember where I move it".** A manual drag used to rewrite the setting, so the keyboard stayed wherever it was last nudged even if the user had asked it not to be remembered.
- **The language key switches to the matching layout instead of tapping `Win+Space`.** `Win+Space` cycles blindly through every layout and could land on a third one; the overlay now asks Windows for the installed Arabic (or non-Arabic) layout directly.
- **Close hides the keyboard at once**, instead of leaving the window on screen for up to a second and a half.
- **`Clear` and accepting a prediction send one batch of backspaces** instead of a stream of separate key events with a click sound per character.
- **The toolbar and the controller navigate the same list of buttons**, so the highlighted column and the button that gets pressed cannot drift apart.
- **The cheat sheet keeps its margins at every size.** The hint badges were laid out against a natural-size panel while the window could be shrunk around them, so they overflowed; the panel now keeps its natural size and the whole overlay is zoomed, so the badges stay inside.
- **Moving the keyboard with the stick now feels like moving a window.** Both use one shared stick-to-travel function, so the keyboard starts at the same push: it used to ignore the configured right-stick dead zone and start moving at about half of it. The curve, direction normalisation and frame-time cap are shared too.
- **Reopening after a Windows scaling change uses the new scale.** The window was placed while it was still hidden, and Windows only re-evaluates a window's DPI when a visible window is moved, so the keys kept the old size until the keyboard was moved again. It is now shown before it is placed.
- **It opens at its true size** instead of growing 20 px wider on the first frame. The size the placement code clamped against was the key layout without the 10 px padding that is drawn around it.
- **A keyboard that is shown and hidden before the next frame is put away.** The off-screen parking latch was not cleared when another thread showed the window, so a keyboard that was switched off again in the same tick could stay on screen.
- **A click on its title bar without moving it no longer counts as a drag.** It used to keep the keyboard where it was for the rest of the session even when the user had not asked for the position to be remembered.
- **Quitting from anywhere but the tray menu closes the app at once.** The tray's message loop waited in `GetMessageW` for a message that never came, so a quit from the console, `--stdin-exit` or the controller could only end the process through the 3.5-second safety-net timeout.

### Tooling
- Added `rust-toolchain.toml` (pinned compiler) and a Windows CI workflow that runs `scripts/check.ps1`.
- `scripts/check.ps1` no longer aborts on the first line of cargo's progress output: cargo writes to stderr, which PowerShell turns into a `NativeCommandError` when the error preference is `Stop`.

### Controller-only gaps closed
- **The system tray is reachable.** `Win+B` focuses the hidden-icons flyout — the only door to the notification area, and the one place the app's own pointer control could not reach, because the built-in gamepad navigation it relies on is turned off. It is in the shortcut library as *System Tray Icons (Win+B)*.
- **The keyboard no longer stops appearing on its own.** A click made with the controller to point at something left the "a click is in progress" flag set, and while it was set every later click was ignored — so the keyboard appeared exactly once per session. The flag is now cleared when the button comes up, and a flag that is somehow left behind stops counting after two seconds.
- **A quick double-tap of A types two characters.** The engine counts the presses, because it runs faster than the overlay does and two taps can land in one frame; the overlay was treating the count as a yes-or-no.
- **L3 and R3 together switch the split keyboard mode.** The two are almost never pressed inside the same 8 ms frame, so the chord was unreachable: pressing L3 first closed the keyboard. L3 on its own now waits one frame to see whether R3 joins it.
- **The on-screen keyboard now places itself in one unit**, so it is centred and the right size on a display that is not at 100% instead of landing off to one side.
- The cheat sheet on the keyboard (`?`) opens again. The button reported a click on the press *and* on the release, so the toggle cancelled itself out.
- A click on the empty ring around the radial menu dismisses it. It used to re-run the action that was selected a moment earlier, and a click anywhere else in the app did the same.
- The Arabic layout is recognised on **every** Arabic variant. The check read the low bits of the keyboard layout id — which are the sublanguage, so only Saudi Arabia matched; Arabic (Egypt), (Iraq) and the rest were mistaken for a Latin layout and opened labelled "EN".
- The letter **ذ** can be typed from the Arabic layout again. It was drawn at the head of the bottom letter row, where it pushed the ten letters below it one key to the left of their real positions.
- Clicking into a text box with a **real mouse** now brings the keyboard up, the way clicking with the controller always did. The code claimed this worked but had nothing behind the claim.

### Fixed
- The app is explicit about being per-monitor DPI aware, so a window follows the cursor when it is dragged on a scaled display. The HUD is drawn at the display's own resolution instead of being stretched by Windows, so it stays the same apparent size and is no longer soft.
- The system-wide mouse hook is only installed while the physical-mouse compatibility layer is switched on. It used to be installed always, so every mouse event on the machine was routed into the app for nothing.
- Right-clicking in the middle of a window now resizes it from the nearest edge instead of always from the bottom-right corner.
- Magnetic snapping to another window now picks the nearest neighbour, instead of whichever one Windows happened to enumerate last.
- Uninstalling now removes the install folder. The removal command was quoted in a way `cmd.exe` could not read, so the folder survived every uninstall while the app reported that it was gone.
- The gamepad-navigation override is written to the current user only, is remembered, and is put back when the app stops or is uninstalled. It used to be written machine-wide and never restored, so it stayed off for good.
- A panic inside the mouse hook can no longer abort the app: the two maps it uses recover from a poisoned lock instead of unwrapping it.
- The settings window no longer rebuilds the whole shortcut library, and no longer turns both configurations into JSON, on every frame.
- The keyboard no longer opens on a click that landed on something that cannot take text. A click anywhere in a browser page, or on the menu bar of an app that had a text field open, counted as a click into a text field.
- The keyboard and the mouse no longer fight: a click outside the keyboard used to put it away even when it had only just opened, and showing and hiding it in the same tick made it flicker.
- A key the engine was still holding is let go of when the task switcher takes over, instead of staying down for as long as the switcher was open.

### Toolchain and tests
- The engine tests no longer depend on which window happens to be focused when they run: the engine pauses itself when the foreground window looks fullscreen, and a maximised window passes the same check. The suite used to go red at random.
- The shortcut library and the configuration now have a `PartialEq`, so "has anything changed?" is answered without building any JSON.

---
## [v1.3.3] — 2026-10-18

### 🚀 Highlights & Critical Bug Fixes
- **Strict Virtual Keyboard Z-Order & Taskbar Suppression**:
  - **Start Menu & Search Layering**: The virtual keyboard (`CCVKbd`) now strictly renders on top of the Windows 11 Start Menu (`StartMenuExperienceHost.exe`) and Search flyouts (`SearchHost.exe`). Eliminated faulty `HWND_TOP` (`0 as HWND`) demotions and foreign process owner bindings (`GWLP_HWNDPARENT`) that allowed shell hosts to cover the keyboard.
  - **Taskbar Window Suppression**: Explicitly cleared `WS_EX_APPWINDOW` (`0x0004_0000`) so the virtual keyboard overlay never appears in the Windows taskbar, alt-tab, or thumbnail previews.
- **Continuous Gamepad Control in Settings**:
  - Fixed gamepad desktop mouse control freezing/pausing whenever the Reverse Controller Settings window was opened or maximized.
  - Reverse Controller's own executables and Settings windows are now explicitly excluded from fullscreen game pause checks (`is_fullscreen()` and `fullscreen_paused()`).
- **Eliminated Controller Dropouts ("اليد تفصل فجأة")**:
  - Added a 15-consecutive-poll (~120ms) debounce counter to XInput polling, absorbing momentary wireless, Bluetooth, and 2.4GHz packet jitter without falsely declaring disconnection, rumble resets, or OSD battery popups.
  - Moved profile disk I/O outside of the engine mutex lock to eliminate input loop stalls and watchdog input releases.
- **Auto-Show Virtual Keyboard on Text Box Click**:
  - Resolved race condition where `take_text_click()` consumed the click while the controller button was held down.
  - Added zero-latency I-Beam cursor shape detection (`IDC_IBEAM` handle, shared image, and centered hotspot geometry) and focused-control detection, allowing instant virtual keyboard popups when clicking text boxes in Chrome, Edge, Discord, Telegram, VS Code, Windows 11 Settings, and Start Menu.
- **AltSnap Polish (RamonUnch-style Experience)**:
  - **Proportional Cursor Pinning**: Restoring/unmaximizing maximized windows by dragging now pins the cursor proportionally to the restored window width, exactly matching original AltSnap and Windows titlebar dragging.
  - **Authentic Cursor Shape Feedback**: Dynamically displays `IDC_SIZEALL` during window move, directional resize cursors (`IDC_SIZENWSE`, `IDC_SIZENESW`, `IDC_SIZEWE`, `IDC_SIZENS`) during resizing, and cleanly restores to `IDC_ARROW` on release or `Esc`.
  - **Window-to-Window Snapping**: Added magnetic border snapping against other visible top-level windows in addition to screen borders.

---

## [v1.3.2] — 2026-10-18

### 🚀 Highlights & Critical Bug Fixes
- **AltSnap Hook Installation & Drag Lifecycle Overhaul**:
  - **Fixed Low-Level Hook Installation Failure**: Resolved `ERROR_HOOK_NEEDS_HMOD` (Win32 error 1428) where passing a null module handle caused `SetWindowsHookExW(WH_MOUSE_LL)` to fail silently, completely disabling AltSnap on Windows. Hook now correctly registers with `GetModuleHandleW(std::ptr::null())`.
  - **Fixed Premature Mouse Move Cancellation**: Removed aggressive `GetAsyncKeyState(0x01)` check inside `WM_MOUSEMOVE` that caused false negatives on initial drag frames and terminated mouse drags before movement started. The drag lifecycle is now strictly governed by `WM_LBUTTONDOWN` -> `WM_MOUSEMOVE` -> `WM_LBUTTONUP` (and right click for resize).
  - **Comprehensive Modifier Key Detection**: Expanded modifier key checks to explicitly support generic and distinct physical keys (`VK_MENU`, `VK_LMENU`, `VK_RMENU` / AltGr for Alt; `VK_CONTROL`, `VK_LCONTROL`, `VK_RCONTROL` for Ctrl; `VK_SHIFT`, `VK_LSHIFT`, `VK_RSHIFT` for Shift; `VK_LWIN`, `VK_RWIN` for Win) across multilingual and Arabic keyboards.
  - **UWP / Modern App Dragging**: Removed overly restrictive `Windows.UI.Core.CoreWindow` filter so modern Windows 10/11 apps (Calculator, Settings, Terminal, modern Explorer tabs) can now be smoothly dragged, snapped, and resized.
  - **Escape Key Drag Cancellation**: Pressing `Esc` during an active window drag or resize immediately cancels the operation and snaps the window back to its original position.

---
## [v1.3.1] — 2026-10-18

### 🚀 Highlights & Bug Fixes
- **AltSnap Polish & Stutter-Free Window Dragging**:
  - Eliminated mouse cursor freezes, lag, and jitter during window movement.
  - Fixed axis-locking bug where windows could become locked vertically and only move horizontally.
  - Fixed unmaximize edge trapping: restoring maximized windows by dragging now includes an automatic grace margin, preventing immediate re-snapping or accidental re-maximizing.
  - Minimized Win32 GDI calls by caching monitor work areas, updating only when crossing monitor bounds.
  - Decoupled X and Y movement axes for zero-latency, buttery-smooth window movement.
  - Enhanced controller stick window drag to track true window bounds and pin cursor to the titlebar.
- **Start Menu & System Shell Overlay**:
  - The virtual keyboard now renders directly in front of (on top of) the Windows 11 Start Menu and system flyouts (`StartMenuExperienceHost.exe` & `SearchHost.exe`) at its natural position without dodging away or getting buried underneath.
  - Automatically manages Win32 Z-order hierarchy (`HWND_TOPMOST` and `HWND_TOP`) and shell foreground ownership so keystrokes type seamlessly into Start and Search.
- **Virtual Keyboard & Radial Menu Refinements**:
  - Eliminated unwanted yellow focus boxes/borders appearing on keys when opening keyboard or clicking from the Radial Menu (focus borders only activate on intentional D-pad arrow grid navigation).
  - Fixed Radial Menu 430x430 clipping when transitioning to the full virtual keyboard.
  - Radial Menu volume up/down slices stay open for smooth, continuous adjustment.
  - Cleaned up clipboard paste actions to avoid duplicated paste events.

---

## [v1.3.0] — 2026-10-18

### 🚀 Highlights
- **AltSnap native window management**: integrated full [AltSnap](https://github.com/RamonUnch/AltSnap) capabilities directly into the engine. Alt+Left Click anywhere moves windows with auto-maximize snapping; Alt+Right Click dynamically resizes windows based on cursor position relative to the 8 quadrant zones; Alt+Middle Click toggles maximize; Alt+Scroll cycles transparency. Magnetic edge snapping aligns windows to screen boundaries and taskbars. Toggles for Always-on-Top (pin), Roll Up / Shade, and Lower to back are supported via shortcuts and game controller mappings (analog stick `WindowResize` / `WindowDrag`). Fully customizable in Settings with dedicated English & Arabic UI.
- **Installer built in**: running the downloaded `.exe` offers a per-user install (no administrator rights) to `%LOCALAPPDATA%\Programs\Reverse Controller`, with a Start-menu shortcut and an entry in Windows Installed apps; a newer download updates it; `--uninstall` removes it and keeps settings. Declining is remembered (portable use). The executable now carries an app icon and version information.
- **Getting started tutorial**: opens on first launch; six steps (move, click, scroll, aim, type, quick menu) tick off as they are done on the controller.
- **Smart pointer**: the pointer eases off over links and buttons (detected from the hand cursor, without accessibility queries that would slow browsers) so small targets are easy to stop on; a full push still sweeps past. Adjustable on the Pointer page.
- **Button-mapping wizard**: teaches the app any non-Xbox controller's layout, button by button, saved per controller model.
- **Every kind of controller**: besides Xbox/XInput pads, PlayStation 5 (DualSense, DualSense Edge), PlayStation 4 (DualShock 4), Nintendo Switch Pro and generic USB/Bluetooth gamepads now work without extra drivers, through the Windows joystick API. Buttons map by position, PlayStation triggers stay analog, the PS/Home button acts as Guide. Settings, the tray tooltip and the diagnostics report name the controller in use. XInput pads are preferred, and a third-party Xbox-mode pad is never read twice.
- **Redesigned Settings window**: sidebar navigation, card layout, toggle switches and a dark theme that matches the keyboard. Eight pages (Home, Pointer, Controller, Keyboard, Buttons, Profiles, General, About), fully in **English and Arabic** with right-to-left layout and an Auto / English / العربية language choice. Unsaved-changes indicator, Ctrl+S, and a prompt before closing with unsaved edits.
- **Shortcut library**: 86 actions in seven groups for any button — browser tabs, copy/paste/save/find, snip, emoji panel, clipboard history, Run, Search, File Explorer, lock, Task Manager, magnifier, display modes and more. New actions: double click, cursor to next monitor, centre cursor on window, next/previous profile.
- **Buttons page**: stick roles with a one-click left-handed swap, add or remove second-layer (Back) shortcuts, conflict warnings, restore defaults.
- **Fullscreen exceptions**: browsers and video players keep desktop control in fullscreen; the list is editable.
- **Word learning**: words typed twice become keyboard suggestions, stored locally; can be turned off or cleared.
- **Keyboard toolbar**: shortcut buttons shrink to icons while word suggestions are shown.
- **Live tray icon**: a gamepad drawn in code, coloured by state, with mode, profile and battery in the tooltip; Diagnostics Report in the menu.
- **Diagnostics report** (`--doctor`, tray, Settings): settings, conflicts, profiles, XInput, controllers, elevation, monitors and fullscreen state, saved to `diagnostics.txt`.
- **Low-battery warning** once per connection for wireless pads.
- **Multi-monitor keyboard**: opens on the monitor you are working on and keeps a moved keyboard on its own monitor.

### 🐛 Fixes
- **0xc0000005 GPF exit crash fix**: resolved access violation popup on process termination by gracefully closing the WGPU/eframe graphics pipeline before exit, uninitializing STA COM threads cleanly, unhooking low-level hooks, and suppressing Windows GPF modal dialogs (`SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX`).
- **Physical keyboard lockout fix**: replaced low-level `WH_KEYBOARD_LL` hook with native Win32 `RegisterHotKey`, completely preventing system-wide physical keyboard freezes and latency.
- **Overlay focus stealing fix**: enforced `with_active(false)` and `WS_EX_NOACTIVATE` on virtual keyboard creation so off-screen overlays never steal input focus from active desktop apps.
- **Window title lookup & controller click bounds**: fixed overlay title mismatch (`CCVKbd` vs `Reverse Controller Keyboard`) and bounded controller click tracking so physical mouse clicks properly dismiss the overlay.
- **Trigger threshold drift protection**: added lower bound safety and hysteresis to prevent analog trigger drift from latching held `Ctrl` or `Shift` modifier keys.
- **Strict fullscreen detection restored**: reverted overly broad `QUNS_APP`/`QUNS_BUSY` states and coordinate tolerance back to strict exclusive D3D (`QUNS_RUNNING_D3D_FULL_SCREEN`) and exact monitor dimensions, preventing windowed apps from pausing controller input.
- **Text selection & auto-show fix**: removed false-positive `is_cursor_ibeam()` checks and added mouse drag tracking so selecting/highlighting text across documents or web pages behaves like a regular mouse and no longer triggers the on-screen virtual keyboard.
- Quitting while an app-specific profile was active saved its bindings over your own; exit now writes back only on/off, a profile you chose from the controller, and the keyboard position.
- Auto-switching returned to *Default* instead of your chosen profile, switched when focusing the app's own windows, and stopped re-applying after a settings reload.
- `ActivateProfile`, `NextVirtualDesktop`, `PrevVirtualDesktop` and voice typing actions did nothing.
- While a fullscreen game was focused the engine zeroed every controller motor 125 times a second, cancelling the game's own rumble; idle states now release input once and leave the motors alone.
- Each haptic pulse spawned a thread that could cut newer pulses short; one watchdog now serves all pulses.
- Split keyboard mode could not type: the triggers now type the left/right key, both sticks move the cursors, and neither moves the pointer.
- The editing panel had no entry key (the bottom row had two Ctrl keys); the right Ctrl is now ✂ Edit.
- Arabic Shift+T / Shift+G sent presentation-form glyphs instead of لإ / لأ.
- The keyboard ignored size and edge preferences when opened from L3, the tray or a text click, never saved a moved position, moved twice per frame in R3 mode, and jumped back when switching language.
- Radial menu: the left stick also moved the pointer, clicking a slice left the menu open, the centre did not cancel, and choosing *Keyboard* with the controller closed the overlay.
- A changed toggle shortcut took effect only after a restart.
- The runtime status file was rewritten with write-through twice a second; it is now written on change plus a light heartbeat.
- Turning off *Start with Windows* left the elevated logon task in place; elevation relaunch broke paths containing spaces.
- Volume notifications showed the level from before the key press; menu sounds ignored the sound setting; `debug.log` grew without limit (now rotated at 1 MB).
- Analog triggers bound to Ctrl/Shift could chatter at the threshold (hysteresis added).
- Registry calls declared a 64-bit return value for a 32-bit `LONG`, so a success could be misread as an error.
- A hand-edited `{"WindowDrag": null}` binding failed to load.
- Third-party pads reporting an unknown battery showed "Empty" and could trigger a false low-battery warning.
- *Show controls when opened* was saved but never applied.
- README described features that are not in the app (offline Whisper voice, emoji browser, a `voice` build feature) and the wrong default buttons; both READMEs were rewritten from the code.

### 🛡️ Stability
- Clicking with A no longer runs a cross-process accessibility query on the input thread; text-box detection moved to a background thread, so an unresponsive window can never freeze the controller.
- Window dragging and showing the keyboard from other threads use asynchronous window calls, so a hung app or a busy overlay cannot stall input.
- The status snapshot uses cached connection and battery data instead of querying the controller every 250 ms under the engine lock (removes a periodic pointer stutter).
- Empty XInput slots are scanned at most twice a second while no controller is connected.
- Console output can no longer crash the app when its terminal is closed (release builds abort on panic).
- If the app ever crashes, the panic handler releases held modifiers, mouse buttons and rumble; startup also clears input left stuck by a previous crash.
- A disconnect while holding A in keyboard pointer mode no longer leaves the left mouse button down.
- Holding Guide to power the controller off no longer opens the Start menu.
- A released scroll stick no longer leaves a fractional tick that fires on the next touch.
- Startup registrations (`schtasks`) run in the background instead of delaying input.
- Starting the app again while it runs opens (or focuses) the Settings window instead of exiting silently; startup entries pass `--autostart` so sign-in launches stay quiet.
- A damaged `config.json` no longer stops the app from starting: the last good copy (`config.json.bak`) or the defaults are used, the damaged file is kept aside as `config.broken-<time>.json`, and a notification explains what happened.
- An input-loop watchdog releases held keys and buttons if the loop ever stops ticking for 2 seconds, and logs the stall.
- Unit tests no longer type or click into the focused window or write to the user's debug log.
- Emoji and voice-typing toolbar buttons removed; the keyboard's mixed Arabic labels (✂ تحرير) render correctly; edit-panel labels use one size; the radial menu no longer shows a grey square behind the circle.

### 🧪 Quality
- 181 tests in the full build and 135 in the headless build; strict Clippy is clean for both, and `scripts/check.ps1` now checks both.

---

## [v1.2.3] — 2026-10-17

### 🚀 Highlights
- **Gamepad Mouse Pointer Clicking via Button A**: Re-engineered controller input while the keyboard is visible so Button A acts as a native mouse left click when using the left stick to steer the pointer, allowing direct click-to-type on any key, toolbar button, or window with zero dropped inputs.
- **Dynamic D-Pad Grid Highlight**: The yellow selection box is completely hidden while using the mouse pointer and only appears when the user explicitly navigates with the D-pad arrow keys, seamlessly switching between mouse aiming and discrete grid typing.
- **Direct Shortcuts on Keyboard & Toolbar**: Added dedicated **Copy (`نسخ`)** and **Paste (`لصق`)** buttons directly to the bottom row of the keyboard layout, alongside a full suite of editing shortcuts in the top action toolbar (**Copy**, **Paste**, **Cut**, **Undo**, **Select All**).
- **Physical Mouse Clicking on Virtual Keyboard**: Completely overhauled virtual keyboard key interactions (`paint_key`) to seamlessly handle physical mouse and touch clicks with zero latency.
- **Inverted L1 and R1 Caret Movement**: Swapped shoulder bumper navigation (`LB` -> moves right, `RB` -> moves left) matching natural user thumb expectations.
- **Dedicated Shift+Enter Key on Keyboard**: Replaced duplicate bottom-row Enter with a dedicated `Shift+Enter` (`⇧↵`) key, allowing users to insert newlines in messaging applications (Discord, WhatsApp, Telegram, ChatGPT) without triggering accidental sends.
- **Gamepad Shift+Enter Shortcut (`RT + Start`)**: Introduced controller shortcut for `Shift+Enter`: holding `RT` (physical Shift trigger) while pressing `Start` (Enter) instantly sends `Shift+Enter` anywhere.
- **Foreground Target Sync on Text Click**: Added `platform::push_foreground()` to text click detection so virtual keyboard keystrokes and shortcuts always target the focused text window.

---

## [v1.2.2] — 2026-10-16

### 🚀 Highlights
- **OSK Text Box Flash & Dismissal Glitch Resolved**: Eliminated single-click dismissal when clicking into text fields and search inputs.
- **R3 Analog Keyboard Repositioning**: Click Right Stick (R3) to enter move mode, reposition the keyboard anywhere across monitors using the right stick, and press R3 again to lock.
- **Offline AI Voice Dictation Overhaul**: Upgraded local Whisper STT engine with Soft AGC, DC offset filter, greedy deterministic decoding (`temperature = 0.0`), expanded VAD timeout, and vocabulary biasing.
- **Dedicated Voice & AI Settings Page**: Live microphone VU meter, Whisper model diagnostics, language picker, VAD pause duration slider, and custom vocabulary editor.
- **Expanded Natural Voice Macros**: Natural punctuation and command triggers including "ارسل" (Enter), "سطر جديد" (newline), "فاصلة" (،), "نقطتان" (:), "بين قوسين" (()), and more.
- **Native Classified Emoji Picker & Edit Layer**: 100% offline emoji browser and one-tap editing actions (Copy, Paste, Cut, Undo, Redo, Select All).

### 🛠️ Changes & Improvements
- Added `clear_close_and_hide()` in `vknav.rs` and `vkeyboard.rs` to purge lingering signals on window surface.
- Extended external click immunity to 800ms to guarantee single-click focus into text controls.
- Added `normalize_audio()` in `voice.rs` with Soft AGC (up to 12.0× dynamic gain) and DC offset removal.
- Configured Whisper parameters with deterministic decoding, language domain priors, and single segment isolation.
- Added `VoiceSettings` struct in `config.rs` with JSON serialization, deserialization, and strict validation.
- Enhanced `process_voice_macros()` with macro enablement toggle and expanded Arabic/English punctuation replacements.
- Added bilingual repositioning guidance banner in `vkeyboard.rs`.
- Total unit tests increased to 131 with 100% pass rate and 0 Clippy warnings.

---

## [v1.2.1] — 2026-10-15

### 🚀 Highlights
- **Arabic Text Reshaping & BiDi**: Added full right-to-left layout shaping, ligature joining, and diacritics (tashkeel).
- **Taskbar Restart Resilience**: Registered `TaskbarCreated` Win32 message to automatically restore the notification tray icon if `explorer.exe` restarts.
- **Multi-Monitor Display Bounds**: Fixed virtual keyboard positioning to properly respect virtual desktop coordinates and per-monitor DPI.

---

## [v1.2.0] — 2026-10-14

### 🚀 Highlights
- **Offline Voice Typing**: Integrated `whisper-rs` with CPAL capture for 100% private CPU-based speech-to-text without Windows Voice Typing (Win+H) or cloud services.
- **Dual-Stick Split Keyboard**: Added Steam Deck-style split mode (L3+R3) allowing two-thumb simultaneous typing.
- **Custom Shoulder Triggers**: L1/R1 for smooth caret navigation, L2 for symbols, R2 for capitalization and Arabic diacritics.

---

## [v1.1.0] — 2026-10-13

### 🚀 Highlights
- **Pure Native Rust Core**: Complete rewrite of Reverse Controller in Rust 2021 edition.
- **125 Hz Real-Time Engine**: Sub-pixel mouse physics with configurable curves, deadzones, and acceleration.
- **Zero Steam Dependency**: Completely standalone, portable binary without external runtimes.
- **AltSnap Window Dragging**: Smooth window snapping and movement using gamepad thumbsticks.
