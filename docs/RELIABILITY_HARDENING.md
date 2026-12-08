# Reliability hardening: hidden virtual-keyboard shutdown

Date: December 7, 2026. Local development, `v2.0.4-rc.3`, branch `feature/input-core-vnext`.

## Reproduction

An opt-in test created a real `eframe`/WGPU keyboard window on the Windows
interactive desktop, ran **60 show/hide cycles**, and verified each actual
Win32 visibility transition and DWM compositor cloak/uncloak. All 60 visual
state checks passed. However, shutting down the hidden renderer by dropping
`running` and calling `request_vkeyboard_repaint` could stall the UI thread's
`join`. A native `WM_CLOSE` posted to the *test process's own overlay HWND*
then released the thread. The test took **139.74 seconds** before this fix,
including the external diagnostic intervention. This was a real shutdown
defect, not evidence that the 60 visual transitions failed.

## Root cause and repair

The hidden native eframe/winit window did not reliably dispatch egui repaint
requests when shutting down after rapid repeated visibility changes. Waiting
for a final egui frame to notice `running=false` was not reliable. The prior
hidden-GUI code path did not have a separately queued native close event.

`vkeyboard::request_vkeyboard_shutdown()` now sends a repaint/unpark request
and then **posts `WM_CLOSE` asynchronously** to the verified in-process native
overlay window (if it already exists). It uses `platform::overlay_hwnd()`;
that function verifies the process ID and a Win32 identity property rather
than matching a title from another process. There is no synchronous
`SendMessage`, no forced process termination, and no touch to unrelated
windows. The main shutdown invokes this before joining the UI thread.

If the overlay has never been shown, the parked worker simply exits after
the `running` flag drops and is unparked, without creating any renderer.

## Regression tests

The interactive native stress test
`repeated_native_show_hide_remains_owned_and_hidden_after_each_cycle`:

- Performs 60 native show/hide cycles, verifying real HWND visibility and
  DWM cloaking at every transition;
- Asserts the owned HWND is not silently replaced during those cycles;
- Requests normal overlay shutdown and asserts UI-thread termination in
  under five seconds;
- Runs only with `--ignored`, to avoid briefly presenting a topmost overlay
  to users during unattended builds.

After the fix, this exact **60-cycle** test completed successfully in
**6.55 seconds total**, with no external intervention. The total time includes
renderer initialization and repeated visibility transitions, not only
shutdown. It did not inject keystrokes or relocate user application windows.

Three additional runs of the same test each passed (about **4.43 s**, **5.20 s**
and **4.23 s**), giving **240 native show/hide cycles across these four runs**.
The latest full Rust suites passed: **460 passed / 0 failed / 11 ignored** with
the GUI feature (including two later WinMM scan-policy regressions), and
**350 passed / 0 failed / 7 ignored** without default features. Clippy with
`-D warnings` passed for both feature modes, as did Rust format and diff checks.

An additional run monitored the standalone **Debug test executable** during
60 cycles: the peak working set was **214.94 MiB**, and the last sampled
working set after the 60th hide was **28.86 MiB**. Private bytes reached
**433.90 MiB** and remained committed at the last sample. This is the live
graphics backend retaining its allocations; it must not be reported as 11 MiB
post-use memory, as an unbounded leak, or as a Release-engine memory benchmark.
The test completed successfully in **3.99 s**, bringing the verified total to
**300 native show/hide cycles**. More controlled repeated-open
long-duration samples are needed to distinguish caching from allocation growth.

The optimized Release was built successfully at
`target/release/reverse-controller.exe` (11,080,704 bytes), SHA-256:
`82E9E753F37B01C875267461227EF91C691C8C46C41412A07A355AE443FBBB1D`.
Its `--validate-config` passed. The previous engine closed cleanly and the
new build launched as PID **16784** with a hidden deferred renderer; at first
live check the engine was responsive, working set **10.25 MiB**, private
memory **4.16 MiB**. The controller was **disconnected** at this later check;
therefore this particular release launch is *not* a fresh connected-pad
acceptance test. The older binaries remain untouched, and nothing was pushed.

## Outstanding acceptance

### Disconnected-controller WinMM native-handle investigation

With the XInput controller disconnected, the live engine's Win32 handle count
grew over time (for example **878 → 1032** in 15 seconds, and **1208 → 1274**
in a later eight-second sample). System handle enumeration isolated the growth
to object type **Key**, not GUI windows or renderer handles. Duplicating and
querying a representative process-owned handle showed native paths such as
`\REGISTRY\USER\...\System\CurrentControlSet\Control\MediaProperties\PrivateProperties\DirectInput\...\Calibration\0`.

Independent, isolated PowerShell/WinMM experiments confirmed the machine's
native API behavior: **240 calls** to `joyGetDevCapsW` increased the sampled
process handle count from roughly **553 to 949**; another **240 calls** to
`joyGetPosEx` increased it to roughly **1279**. Repeating `joyGetNumDevs`
alone had no comparable growth. Calling `joyConfigChanged(0)` did not release
the already accumulated registry handles.

For an **absent generic pad**, `GenericPads` now performs limited initial
discovery retries, a sparse (10-minute) fallback with a finite 24-scan budget,
and immediate rescan when a Windows `WM_DEVICECHANGE` notice is received by
the existing tray window. Ordinary XInput probing is unchanged. Unit tests
verify the idle scan budget and hardware-change wakeup without opening WinMM.
This is a *bounded idle mitigation*, not an ownership-safe means of closing
WinMM's internal registry handles.

**Local post-change validation:** the optimized
`target/performance-gate/release/reverse-controller.exe` rebuilt with these
changes (SHA-256
`5575DDB34316FCCFFA7D08053E39332A382F4DE9A65F5E5B033FB246D6D61BFF`).
The previous engine, which had risen to **7012 handles**, exited cleanly via
its verified tray HWND. The new engine started as PID **13872** with the
controller still disconnected; across a 24-second idle sample, handles held
at **371–372** (delta +1), working-set RAM **11.48–11.52 MiB**, private memory
**4.26–4.34 MiB**, 22 threads and approximately **0.087% of host CPU**. In
contrast, the previous build accumulated dozens to hundreds of native
registry-key handles within similar time windows. This directly confirms
the disconnected/idle mitigation on the tested machine, **not** a resolution
of WinMM's active-controller leak or a real hotplug acceptance test.

When a **generic DirectInput controller is actively in use**, its continuous
`joyGetPosEx` path can still accumulate native handles on affected drivers.
That requires isolating WinMM polling in a restartable subprocess or replacing
the legacy backend with a better-supported HID/GameInput reader. Do not
silently close handles owned by WinMM: ownership and lifetime are unknown.
Manual hotplug acceptance and active generic-pad performance remain open.

- Repeat stress runs and monitor working-set, private bytes, thread and
  handle counts while the graphics device is initialized. Distinguish driver
  caches from true unbounded allocation growth.
- Test multiple monitors with different DPI and fullscreen transitions
  while the keyboard is open, plus actual controller button ownership.
- Do not infer that an unattended suite can certify UAC, multiuser installs,
  every GPU driver, game FPS or absence of all input leaks.
- No commit, push, release or installer deployment was authorized or made.
