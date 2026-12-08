# Performance Gate — defer an unused virtual keyboard renderer

Date: December 7, 2026. Branch: `feature/input-core-vnext`. Candidate: `v2.0.4-rc.3` (local only).

## Reproduced cost

Before this change, a normal `--autostart --no-elevate` launch created the
`eframe` keyboard window immediately, even though its native window was
hidden. That initialized the graphics backend, associated driver modules and
GUI threads during controller-only desktop use. On this machine the hidden
renderer remained resident after the initial frame.

The keyboard worker now parks without creating a native window or graphics
device until the **first actual request** to show the keyboard or radial menu.
Its thread is unparked directly by the existing repaint/visibility path; an
application shutdown also wakes the uninitialized worker, allowing normal
thread joining and input cleanup. After the first show, the existing
`eframe` owner thread retains control of placement, DPI reconciliation,
DWM cloaking, rendering and hide/show. This is **deferred initialization**,
not teardown/recreation of a used graphics device.

## Same-machine idle measurements

Samples taken with the same real XInput controller connected on slot 0, the
same settings and no keyboard displayed. CPU is the total increase in process
CPU-seconds divided by wall-clock duration and 12 logical processors.

| Metric | Prior optimized engine | Deferred-renderer engine |
| --- | ---: | ---: |
| Sample window | 15 s, every 3 s | 30 s, every 5 s |
| Working-set RAM | 180.63–180.64 MiB | 11.18–11.29 MiB |
| Private memory | 405.08 MiB | 4.06–4.12 MiB |
| Threads | 59 | 22 |
| Handles | 872 | 284–285 |
| Mean CPU, fraction of total host | 0.106% | 0.091% |

Working-set memory after stabilization is **about 94% lower** (180.63 to
11.29 MiB) *before the first keyboard show*. CPU differences of this size
over short idle windows should not be treated as a material performance gain.
This is not evidence of lower GPU memory or game-frame-time overhead once the
keyboard has been opened. A subsequent keyboard/radial use intentionally
initializes the graphics backend, and its allocations may remain until exit.

## Validation

- `cargo test --locked -- --test-threads=1`: **458 passed, 0 failed, 10 ignored**.
- `cargo test --locked --no-default-features -- --test-threads=1`:
  **348 passed, 0 failed, 7 ignored**.
- Two default-suite tests specifically verify that no rendering begins before
  the first show and that shutdown before the first show terminates cleanly.
- The explicit native interactive test
  `cargo test --locked deferred_keyboard_first_show_then_hide_is_native_and_clean -- --ignored --test-threads=1 --nocapture`
  **passed** (about 2.5 s). It verified *no initial HWND*, actual first
  show of the owned Win32 overlay HWND, native hide and thread shutdown. It
  neither typed nor moved the user's other windows. It is deliberately
  ignored by unattended suites because a real keyboard briefly appears.
- GUI and headless `cargo clippy --locked --all-targets ... -- -D warnings`
  passed, as did `cargo fmt --all -- --check` and `git diff --check`.
- A standalone optimized `target/performance-gate/release/reverse-controller.exe`
  built successfully. SHA-256:
  `C5916677BBA503CAA7F9060B30200504AAD2C21D9ABF6699937D917D1749B5CF`.
  `--validate-config` and `--status` succeeded.
- The previous optimized engine was closed through its verified tray HWND and
  ran the normal cleanup sequence. The new engine started normally as PID
  **13668** with no diagnostic tracing. Its live runtime state was `active`,
  `enabled=true`, `connected=true`, `controller_index=0`, `Default` profile.
  The preexisting installed/older executable was not overwritten.

## Outstanding acceptance / limits

- First keyboard show **latency**, repeated open/hide cycles under mixed DPI,
  multi-monitor moves and renderer memory after first use need interactive
  measurements on the intended desktop. The native smoke proves the first
  lifecycle only, not every graphics driver or gaming overlay.
- Real gameplay p95 input latency and frame time, UAC/elevated windows,
  long-session GPU allocations and multiuser install/uninstall are not covered.
- The feature branch retains other prior uncommitted work. No commit,
  GitHub publication, installer update or stable release was made.
