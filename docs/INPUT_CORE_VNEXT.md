# Input Core vNext — Phases 1–4a

**Status:** Local development branch. This work starts the Input Core roadmap;
it does not claim the controller-only desktop milestone is complete.

## Why a new boundary?

Before this phase, the per-frame digital binding function made all four
decisions at once: whether a controller button was newly pressed, whether it
needed an auto-repeat, whether it was released, and which Windows API calls
to send. The same function also marked a binding as pressed even if Windows
rejected its `SendInput` DOWN. The binding then stayed logically held until
the physical button was released, preventing retries.

The vNext boundary separates **decisions**, **delivery**, and **recovery**:

```text
XInput / generic controller
        |
        v
Engine: physical state + modifier/layer matching
        |
        v
engine/input_core.rs         Pure digital transition reducer
        |                   None / Press / Repeat / Release
        v
engine/dispatch.rs           Executes bound actions in Windows
        |                   Reports successful held-key/mouse presses
        v
keys.rs / mouse.rs           Existing reference-counted injected-input owners

engine/recovery.rs           Quiesce, release, nav reset, shutdown
engine/device.rs             Normalized source readings and handoff safety
engine/mode.rs               Pure mode priority and safe transition barrier
engine/output.rs             Acknowledged composite shortcuts and click delivery
```

### Invariants

- A physical hold produces **one** `Press`; only explicitly repeatable key
  actions may generate `Repeat` events.
- A successfully owned press produces **one** `Release`, including when a
  binding is deactivated by layer or modifier changes.
- A rejected native key or mouse-button DOWN **does not claim** the input.
  As long as the physical binding remains active, the next poll may retry.
  No UP is sent for that rejected press.
- An auto-repeat timer resynchronizes after long poll stalls rather than
  queuing hundreds of repeat events.
- The core reducer accepts an explicit repeat policy instead of querying
  the operating system, making transitions deterministic in unit tests.
- Emergency cleanup still uses the existing key/mouse ownership epochs and
  pending-UP retries, and never releases the physical user's input.
- Disabling desktop control, disconnecting a controller, pausing for
  fullscreen, and shutting down share the `Engine` recovery methods.
- **No new global SendInput lock or background thread** is introduced.
  The existing independent key and mouse safety mechanisms stay in place.

## Coverage in this phase

New unit tests verify edge delivery, long holds, repeat without bursts,
suppressed bindings, denied native presses, retries, and a deterministic
10,000-sample mixed input sequence. Existing tests cover multi-owner keys,
mouse buttons, disconnections and engine quiescence.

This phase specifically covers **digital bound key/button presses**. Native
delivery of one-shot multi-key shortcuts, pointer movement and scrolling,
overlay keyboard text input, and the window-layer's direct actions still
use their existing paths. The dispatcher centralizes button-action dispatch
but those other paths are not yet a single universal output queue.

## Phase 2 — controller source normalization and handoff safety

The input loop now gets one `DeviceSnapshot` from `engine/device.rs`:

- `DeviceSource::XInput(slot)` identifies the currently selected XInput slot.
- `DeviceSource::WinMM { id, vendor, product }` identifies the current WinMM
  session (including a VID/PID in case Windows reuses a joystick ID).
- `DeviceSource::Injected` identifies the development/test adapter.
- The snapshot carries an XInput-compatible `XINPUT_GAMEPAD`, an active slot,
  and a display name. The common stick shaping and dead-zone policy remain
  in `Engine`; there is no second conflicting set of thresholds.
- `device_event` distinguishes first connection, unchanged source, source
  switch and confirmed disconnection. Brief missing polls preserve the prior
  source; after ten missing polls, existing input cleanup is still used, and
  the 125-poll wireless debounce remains.
- On a **source switch**, the engine releases the previous controller's
  logical input owners and resets the Guide/Back+Start chord state before
  accepting the new controller.
- Buttons, triggers and sticks that are already physically active in the
  new device's first sample remain suppressed until they are seen neutral
  once. This prevents a newly selected pad from triggering an inherited
  Back+Start toggle, a click, or an unexpected window movement.
- XInput uses a borrowed static display label instead of allocating a
  fresh String on every 125 Hz poll. WinMM only allocates its device name
  where the existing adapter already does so.
- Only a real XInput adapter (or the explicit synthetic XInput test adapter)
  handles the XInput Guide-button power-off action; a generic WinMM pad must
  not accidentally power off an unrelated Xbox controller.

**Identity limitation:** Windows XInput does not expose a persistent serial
number through this API. A different physical controller reusing the same
XInput slot without an observed missing poll is not distinguishable by
`DeviceSource` alone. WinMM's slot/VID/PID tuple is also a session identity,
not a guaranteed hardware identifier. Per-device persistent identity and
GameInput/HID extensions are still future work.

Phase 2 tests cover matching/switching source IDs, WinMM slot recycling,
control normalization, held-button/trigger/stick suppression and an
end-to-end engine handoff followed by a genuinely new press.

## Phase 3 — unified Mode Router

`src/engine/mode.rs` now owns mode priority and the *logical* transition
guard. For one controller polling frame, `select_mode` chooses exactly one:

1. `Disabled` when the user has turned desktop control off
2. `GamePassThrough` when a fullscreen application needs native controller input
3. `Keyboard` while the on-screen keyboard is visible
4. `KeyboardExit` for a single cleanup frame after the keyboard closes
5. `TaskSwitcher` for Windows task-switcher navigation
6. `Window` while a window gesture is held or both bumpers request it
7. `Desktop` for ordinary mouse, key and shortcut bindings

`Disconnected` is the initial/reset state when there is no live controller.
The existing `Back+Start` recovery toggle is deliberately processed before
the mode router so it remains available while desktop control is disabled.

On potentially unsafe transitions, the router uses the established neutral
barrier from Phase 2. A held button, analog trigger or stick cannot become a
fresh action after a fullscreen game closes, a keyboard hides, or the task
switcher releases control, until that control first returns to neutral.
Entering the task switcher also seeds a barrier to prevent an already-held
A/B/X from immediately selecting, dismissing or deleting an item. The global
`Back+Start` recovery shortcut remains active while disabled; when it turns
desktop control back on, other buttons held during that shortcut are still
quarantined until physically released.

**The router never owns an HWND or sends SendInput.** Actual keyboard
navigation remains in `engine/keyboard.rs`, window gesture entry/exit in
`engine/window.rs`, and quiescence and release in `engine/recovery.rs`.
The router selects the allowed owner first and existing engine modules then
carry out the operation. Active window mode remains active until the window
layer's own exit logic has run; an earlier regression erroneously forced
an active Window frame back to Desktop and was caught by existing tests.

Tests now cover the priority matrix, sustained active-window frames,
fullscreen return with held bumpers/triggers/sticks, task-switcher entry
with held face buttons, keyboard close with held inputs, and an end-to-end
keyboard-to-desktop test showing that only a **fresh** button press becomes
an input edge. Another engine-level regression checks that enabling the
desktop with `Back+Start` cannot simultaneously trigger a held A binding.

**Still future work:** Some keyboard and window modes retain their internal
navigation repeat timers; centralizing those without changing interaction
semantics needs its own testing phase. This is not a replacement for signed
Windows UIAccess.

## Phase 4a — acknowledged composite keyboard actions

The native `engine/dispatch.rs` now routes all its multi-key shortcuts
(custom `Action::Combo`, Win+D, Alt+F4, Task View, Win+H,
virtual desktop navigation, and keyboard-based window snapping) through
`engine/output.rs`. The dispatcher also uses the same delivery-result
contract for double-click actions.

`output.rs` has three possible outcomes:

- **Rejected:** the first DOWN was not accepted by Windows. No ownership
  was claimed; the engine can retry if the physical binding remains held.
- **Partial:** an earlier DOWN succeeded but a later one failed. Already
  owned keys are released in reverse order, and the engine consumes the
  action instead of automatically retrying a partially executed shortcut.
- **Complete:** all requested DOWN events succeeded and the corresponding
  UP events were attempted. Failed UP events enter the existing pending-UP
  retry mechanism in `keys.rs` or `mouse.rs`.

A scoped rollback guard releases every successfully claimed key in reverse
order even if Rust unwinds before the chord completes. Ownership remains
reference-counted: a shortcut may not release another binding's held Win
or Ctrl key. Double-click uses balanced press/release ownership and treats
partial delivery as an action that must not be repeated automatically.

The unit-test Win32 adapter can now simulate a specific result for each
SendInput call without sending any input to the user's desktop. Regression
tests cover rejection at every position in a chord, native Win32 rejection
on the first and second key, release rejection followed by pending-UP
recovery, shared ownership of modifiers, duplicate keys, unwinding,
partial double-click, and dispatch through the actual `Action::Combo` path.

**Limitations:** SendInput is not a reversible OS transaction. If Windows
accepted a prefix of an action, the receiving application could already
have reacted; compensation releases claimed input but cannot undo the
application's side effect. The native key release can itself be rejected,
and is then retried by the existing pending-release logic. Commands emitted
by the on-screen keyboard, UI Automation actions, direct pointer movement,
and standalone Win32 `send_tap` call sites have not yet been migrated
through this transaction boundary. No global keyboard-injection lock,
additional process or new Windows permission was introduced.

## Remaining phases

1. **Extended controller identity:** support GameInput/HID hotplug event
   identities when available; do not claim a permanent identity from XInput
   or WinMM alone.
2. **Consolidate per-mode navigation state:** refactor existing internal
   keyboard/switcher/window repeat deadlines and suppression flags after
   parity tests are available; avoid replacing known-good behavior en masse.
3. **Output transactions expansion:** migrate remaining on-screen keyboard
   shortcuts, standalone `send_tap` sites, direct pointer operations and
   text-input actions to acknowledgement and safe recovery, with focused
   parity tests rather than one risky wholesale replacement.
4. **Windows accessibility layer:** an optional, signed UIAccess companion
   for supported elevated UI interactions; never bypass UAC secure desktop.
5. **Controller-only acceptance:** physical controller tests, mixed-DPI
   monitors, reliable keyboard close/reopen, long-running latency/CPU/RAM
   measurements, and signed installer tests on multiple Windows accounts.

The existing UI/feature behavior and persistence formats must remain
compatible until individual replacement paths pass their own acceptance
gates. A build or unit-test pass is **not** proof of UIAccess, physical HID,
or multi-monitor compatibility.
