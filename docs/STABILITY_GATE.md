# Stability Gate — stage-one local engineering checks

## Scope

This gate is about **deterministic controller input ownership, native window
state transitions, and idle overhead**. It is not an assertion that an
automated suite can prove the absence of all Windows integration bugs.

## Automated evidence

1. The live Windows AltSnap configuration has native controller window
   management enabled, physical mouse interception disabled by default,
   fullscreen desktop-input pause enabled, and an XInput controller connected.
   Historic runtime debug logs confirm real controller-window grab/release
   transitions. Logs are not evidence of every requested geometry being applied.
2. A dedicated Engine/ModeRouter test repeats **48 complete cycles** of
   Window→Fullscreen→Desktop with LB+RB physically held during the boundary.
   The fullscreen transition quiesces desktop input, clears window gesture
   ownership, drops the controller-only mode, and leaves held bumpers unable
   to initiate a new window drag until physical neutral.
3. Native Win32 smoke tests create only hidden owned windows; they verify
   actual `GetWindowRect` results after moving, resizing, snapping, rolling,
   and restoring. Topmost pin/unpin is verified when Windows permits the
   change; otherwise the test asserts the app does not falsely report it as
   completed. `SetWindowPos` can return nonzero on a hidden, inactive HWND
   whose native `WS_EX_TOPMOST` never actually changes. Tests never activate
   or rearrange the user's existing windows. They also cover screen-space vs
   workspace-space coordinates and OS minimum window-height enforcement.
4. Isolated tests cover AltSnap physical-hook eligibility, opting into mouse
   input, cleaning up an interrupted drag and removing the global hook.
   Hardware-assisted physical Alt+mouse drag is not yet certified.
5. Unicode rejection, shared modifiers, window-layer focus transition,
   keyboard reopening, mouse button ownership and installer rollback retain
   the existing automated Rust regression coverage.

### Latest repeatability check (December 7, 2026)

- Full GUI suite: **20 consecutive passes**, each **456 passed / 0 failed /
  9 ignored**, using `cargo test --locked -- --test-threads=1`.
- Without default features: **348 passed / 0 failed / 7 ignored**, using
  `cargo test --locked --no-default-features -- --test-threads=1`.
- `cargo fmt --all -- --check`, Clippy with `-D warnings` for both feature
  modes, `cargo check --locked --release`, and `git diff --check` passed.
- Earlier full-suite runs genuinely reproduced an unreliable topmost request:
  Win32 returned success yet left `WS_EX_TOPMOST` unset for a hidden test
  window. Own-thread requests now check the actual native flag before
  announcing a change. Cross-thread requests remain nonblocking and are
  explicitly reported as requests rather than confirmed changes. The test
  validates both successful native pinning and correctly rejected pinning,
  then independently exercises roll/unroll and height restoration.
- The ignored tests include interactive/system-changing cases, so these
  counts **must not** be interpreted as complete live-device certification.

## Idle process sample (non-gameplay)

On the actual Windows machine with **12 logical processors**, two running
`reverse-controller.exe` processes were sampled every second for 10.21 seconds.
CPU was calculated as the change in process CPU-seconds divided by wall-clock
seconds and logical processor count. Results are fractions of total host CPU:

| Process | Host-wide mean CPU | Working-set RAM range |
| --- | ---: | ---: |
| Input engine | 0.115% | 20.0–20.1 MiB |
| Settings window | 0.026% | 23.1–23.3 MiB |

All sampled processes reported `Responding=true`. These are **short idle
samples**, not peak-memory, p95 input-latency, GPU occupancy, real gameplay
or frame-rate-impact measurements. Loaded assets and GPU allocations can grow
outside these values.

### New standalone Release candidate and live check

The latest source compiled successfully as a separate optimized executable at
`target/stability-gate/release/reverse-controller.exe` while the prior Settings
window remained open. This avoided overwriting an in-use executable or
discarding possibly unsaved GUI edits. SHA-256:
`44DDB59A1DD981F7BCCB831090E1FCCA659A8981E48E89F0DED32F81CBDADA2A`.

The prior engine was closed through its authenticated tray HWND and ran normal
input cleanup. The new engine started on the real Windows host, remained
responsive, loaded native AltSnap enabled with physical mouse hook disabled,
and preserved `disable_in_fullscreen=true`. Its runtime state was
`mode=disconnected`, because no XInput controller was connected during this
verification; this does **not** count as live controller acceptance. The
previous Settings GUI was deliberately kept open after declining a regular
close request; user edits were not discarded or automatically saved.

A fresh **30-second** idle sample of the new engine showed **0.186%** mean CPU
across 12 logical processors, **179.1–179.2 MiB** working set, and approximately
**405.0 MiB** private bytes, with no material growth over those six 5-second
intervals. These figures must not be compared as a regression verdict against
the earlier 20 MiB measurement, which came from an older process at a different
stage of runtime. The WGPU/overlay allocation footprint and real-game FPS
impact still require separate profiling.

## Manual acceptance still outstanding

- Move/resize and snap real non-test apps on every connected display,
  including a monitor with a different DPI or a taskbar on top/left.
- Confirm actual UI state and native key/button release when an application
  becomes exclusive fullscreen or borderless fullscreen during a drag.
- Exercise elevated windows, UAC prompts, signed UIAccess and multiuser
  startup/upgrade/uninstall flows without touching protected desktops.
- Measure minimum, median and p95 input latency and CPU/RAM over a sustained
  real-game workload, including a game running fullscreen and alt-tabbing.
- Verify controlled shutdown and relaunch do not leave outstanding key-up,
  pointer-button, native hook or virtual keyboard overlay state behind.

**Release decision:** passing this stage-one gate is not permission to publish
an unattended stable release. Complete the manual acceptance matrix first.
