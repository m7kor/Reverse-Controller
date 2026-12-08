# AltSnap runtime audit — local engineering candidate

## What AltSnap means in this application

Reverse Controller integrates *window-management functionality*, not an
external AltSnap executable or DLL. It has two separate paths:

- **Controller-native:** `config.altsnap.enabled` enables the LB+RB window
  mode. The right stick moves a window, the left stick resizes, and the D-pad
  snaps; face buttons expose pin/roll/opacity/maximize/close actions. The
  controller calls Win32 window APIs directly from `engine/window.rs` and
  `engine/dispatch.rs`; it never needs `WH_MOUSE_LL` to perform these actions.
- **Optional physical Alt+mouse:** `config.altsnap.allow_physical_input`
  explicitly opts into a low-level global mouse hook. It is **off by
  default**, allowing an external AltSnap or PowerToys to remain installed.
  When the setting is off, the application must not install this hook.

The similarly named `config.mouse.altsnap_enabled` controls the pointer's
fine-motion response curve; it is **not** the window-management enable flag.

## Confirmed checks

- Window mode is selected by `ModeRouter` and dispatched through the normal
  controller input loop. The debug log from a live desktop session has recorded
  successful window *grab/release transitions*, confirming that the path is
  reached. Those log records do not independently prove every requested
  window geometry was accepted by Windows.
- A non-interactive Win32 integration test creates its own **hidden** top-level
  window, then checks actual native move, resize, and snap rectangle changes.
  It never shows or activates the test window and destroys it afterward.
- The opt-in Windows hook-installation smoke test verifies that Windows accepts
  `WH_MOUSE_LL` registration and deregistration; it does not synthesize user
  mouse drags or claim success across all elevated and fullscreen windows.
- Tests cover relative window geometry, snapping on multiple monitors,
  fullscreen/disabled hook eligibility, physical-only filtering, interrupted
  drag ownership cleanup, and partial gesture release.
- Ordinary top-level windows use `GetWindowRect` (screen coordinates) for
  relative movement and resizing. `WINDOWPLACEMENT::rcNormalPosition` can
  instead be workspace-relative and shift windows on a top/left taskbar;
  maximized windows use their restored rectangle after coordinate conversion.
- Native hidden overlapped-window tests cover pin/unpin *where Windows permits
  it*, and always cover roll/unroll and the original height restored. Windows
  can reject topmost Z-order changes for an inactive/hidden test HWND even when
  `SetWindowPos` returns nonzero; the test checks that the reported state
  matches the real `WS_EX_TOPMOST` flag instead of demanding unconditional
  topmost permission. Windows may also clamp the requested 32px roll height to
  its minimum system frame (observed as 39px).
- For own-thread HWNDs, topmost changes now verify the native style after
  `SetWindowPos` returns; they never report success when it remains unchanged.
  Foreign-thread HWNDs use nonblocking queued requests, and the OSD describes
  them as requests rather than completed changes. An aborted roll/unroll
  retains its original-height record instead of falsely toggling it.

## Reliability invariants

1. A user-allowed physical hook is eligible only when AltSnap itself, physical
   mouse input, and desktop control are all enabled. Entering a fullscreen
   game or manually disabling desktop control removes its permission to act;
   the next hook-thread poll unhooks it, without intercepting foreground input.
2. A drag abandoned by settings changes or hook shutdown drops native drag
   ownership and restores the drag cursor. Re-enabling the feature cannot
   inherit a stale left/right-button gesture.
3. Mouse events marked `LLMHF_INJECTED` (from our process **or other apps**)
   never start a physical AltSnap drag. Controller inputs use direct Win32
   operations rather than replaying through the hook.
4. Failed hook registration/removal is logged with a bounded retry frequency.
   Failed removal does not silently lose the handle or install duplicates.
   A missing Win32 timer falls back to low-frequency message polling.
5. When native geometry lookup for an ordinary window fails, its physical
   click is forwarded, not swallowed to initiate a drag from fake coordinates.

## Deliberately not claimed

Hardware/controller-based acceptance, live physical Alt+mouse drag across
elevated windows, hardware DPI changes, focus changes during a real drag,
Windows UAC secure desktop, and gaming FPS impact require on-device manual
verification. UIAccess is subject to Windows security/signing rules; native
window-management APIs are best-effort, and a foreign app may reject a window
move, resize, or activation request.

No external AltSnap executable is installed, downloaded, or started by this
module. The enabled/disabled UI state always refers to the native integration.

See [`STABILITY_GATE.md`](STABILITY_GATE.md) for the reproducible stage-one
validation matrix and remaining real-device acceptance requirements.
