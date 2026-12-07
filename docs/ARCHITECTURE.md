# Reverse Controller — Source Architecture

This document describes the ownership and module boundaries used by the
Windows Rust application. The first extraction is a **behavior-preserving
refactor**: it does not introduce a new runtime service, thread, dependency,
input pathway, user-data format, or Windows privilege requirement.

## Source layout

```text
src/
  main.rs                    Startup, lifecycle, watchdog and CLI
  engine.rs                  Engine state, input pipeline and synchronization
  engine/
    device.rs                XInput/WinMM snapshot normalization and safe handoff
    mode.rs                  Pure priority, mode ownership and neutral barriers
    input_core.rs            Pure digital press/release/repeat reducer
    dispatch.rs              Native bound-action delivery and acknowledgements
    output.rs                Composite key/click transactions and rollback tests
    recovery.rs              Quiesce, release, nav reset and shutdown
    window.rs                Controller-driven window gestures and snapping
    pointer.rs               Mouse acceleration, movement and scrolling
    keyboard.rs              Keyboard navigation and task-switcher assistance
    validation.rs            Engine regression tests (test builds only)
  gui.rs                     Settings application state and native lifecycle
  gui/
    dashboard.rs             Home screen and onboarding
    pointer.rs               Pointer and window-motion settings
    controller.rs            Live controller diagnostics and calibration
    keyboard.rs              Keyboard settings
    buttons.rs               Binding editor, layers and action studio
    profiles.rs              Profile management and import
    general.rs               General settings, troubleshooting and About
    catalog.rs               Action catalog and shortcut categories
    blueprint.rs             Controller diagrams and tutorial interactions
    widgets.rs               Shared visualizations and controls
    validation.rs            GUI regression tests (test builds only)
  platform.rs                Windows integration, shared Win32 types and APIs
  platform/
    overlay.rs               Native overlay/DWM lifecycle and compositor tests
    registry.rs              Registry helpers and reversible navigation state
    validation.rs            Windows integration tests (test builds only)
  vkeyboard/mod.rs           Live keyboard app state and renderer orchestration
  vkeyboard/
    layout.rs                Layouts and key definitions
    render.rs                Keycap/chrome rendering
    nav.rs                   Grid navigation
    radial.rs                Radial controls
    toolbar.rs               Predictions and toolbar
    validation.rs            Keyboard regression tests (test builds only)
  altsnap.rs                 Window-motion hooks, bounds and interactions
  altsnap/validation.rs      Window-motion tests (test builds only)
```

Other top-level source files (such as `config.rs`, `keys.rs`,
`mouse.rs`, `install.rs`, `storage.rs`, and `taskscheduler.rs`) retain
their current responsibilities and public entry points.

## Ownership rules

1. **Controller state:** `Engine` owns live controller state, the selected
   profile, action bindings, movement state and transition flags. Its
   submodules define additional `impl Engine` methods and do not own copies
   of these values.
   The first vNext input boundary is described in
   [Input Core vNext](INPUT_CORE_VNEXT.md).
   `engine/device.rs` normalizes the source into one gamepad-shaped sample
   before routing; it also prevents buttons held during a controller handoff
   from generating new OS input until they return to neutral.
   `engine/mode.rs` chooses a single active mode before the input reaches
   the other subsystems and blocks stale held controls across mode changes.
   `engine/output.rs` is the acknowledged delivery boundary for composite
   shortcuts and double-clicks; it owns only a scoped list of successfully
   pressed keys and never claims or releases the physical user's input.
2. **Settings state:** `SettingsApp` owns the mutable draft and its
   commit/reconciliation logic. Page modules define `impl SettingsApp`
   methods; they do not create a second settings model or save user data
   independently.
3. **Native keyboard window:** The overlay state machine stays in
   `vkeyboard/mod.rs`, and native HWND/DWM calls stay in
   `platform/overlay.rs`. Keep the existing serialized nonblocking
   visibility requests and the single UI-thread geometry owner.
4. **Windows registry:** `platform/registry.rs` contains the reversible
   gamepad-navigation changes and their low-level helpers; call sites use the
   same `platform::...` functions as before.
5. **Tests:** Test-only modules use `#[cfg(test)]`. Opt-in interactive
   tests continue to be marked `#[ignore]`; an ordinary unit-test run
   must never install, uninstall or change protected Windows settings.

## How to extend the project

- Add a new settings page to `src/gui/<page>.rs`, with a method on
  `SettingsApp`. Keep shared widgets in `widgets.rs` and actions in
  `catalog.rs`.
- Add a pointer behavior to `src/engine/pointer.rs`; add window or
  keyboard navigation to the corresponding `engine` module. Keep routing,
  profile selection and lifecycle coordination in `engine.rs`. Mode
  priority and held-control suppression belong in `engine/mode.rs`. Digital
  edge decisions belong in `engine/input_core.rs`; native bound-action
  delivery belongs in `engine/dispatch.rs`, and release/recovery belongs
  in `engine/recovery.rs`. Composite shortcuts use `engine/output.rs`
  rather than hand-written sequences that ignore SendInput failures.
- Add HWND/DWM logic to `platform/overlay.rs` only if it does not violate
  the native-window owner and nonblocking-request rules. Reuse the real
  overlay regression test for changes to visibility.
- Put tests adjacent to the behavior they exercise or in the relevant
  `validation.rs`. Name tests for the observable invariant, not the fix.

## Verification before publication

From the repository root on Windows:

```powershell
cargo fmt --all -- --check
cargo test --locked -- --test-threads=1
cargo test --locked --no-default-features -- --test-threads=1
cargo clippy --locked --all-targets -- -D warnings
cargo clippy --locked --all-targets --no-default-features -- -D warnings
```

The repository's `scripts/check.ps1` performs the full project gate,
including the release build and its legal/security checks. Hardware-specific
tests, dual-monitor DPI transitions, UIAccess signing and UAC integration
still require separate acceptance: a source-only refactor does not close
those existing gates.
