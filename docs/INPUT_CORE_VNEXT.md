# Input Core vNext — Phases 1–4b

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
the mode router so it remains available while desktop control is manually
disabled **outside fullscreen**. Native games have priority: Back+Start,
Guide-hold and pending desktop commands cannot fire while a fullscreen game
is foreground. After exiting fullscreen, those shortcut buttons must first
return to neutral before they can trigger a new desktop action.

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
by the on-screen keyboard, UI Automation actions and direct pointer movement
were not covered by the Phase 4a transaction boundary. Phase 4c below adds
serialized on-screen keyboard shortcuts and Unicode recovery without
introducing another process or new Windows permission.

## Phase 4b — task-switcher output and rejected-release recovery

Task-switcher arrows and A/B/X actions now use single-key deliveries through
`output::deliver_chord` and the engine's existing `KeyPresser` owner. Feedback
is only played after an accepted action. Rejected DOWN events leave no phantom
UP, and a rejected UP is retained for the watchdog to retry. Directional
arrows now get the correct extended-key flags from `Key`.

The on-screen keyboard's pointer mode and the engine's drag lock claim a
mouse-button hold only if the first native DOWN was accepted. A double-click
requires an unshared left-button owner; when a drag owner already holds the
button, a borrowed reference would not produce real click edges, so the
one-shot action is rejected for a later retry.

Legacy batched key taps now preserve a pending UP when compensating a partially
accepted batch fails. Before another tap for that key, the stale UP must be
successfully flushed. A repeat injected just as an emergency cleanup changes
the ownership epoch is also compensated, with failed release retained for
retry. The raw unassigned `0xE8` Guide-key suppression tap has a dedicated
compensating UP and watchdog retry because it has no `KeyPresser` mapping.

Tests simulate rejected native DOWN and UP events for switcher actions,
partially delivered Backspace/Delete batches, the synthetic raw Guide tap,
and double-clicks while a drag owner exists. The physical task switcher,
controller disconnect/reconnect timing, and mixed desktop processes still
need real-device acceptance testing.

Phase 4b also re-arms the neutral barrier when an input session resumes after
11 consecutive missing XInput polls or after a confirmed disconnect. This
protects against a controller reconnecting into the very same numeric slot
with A, Guide, triggers or sticks held. The Back+Start toggle consumes both
buttons until *both* have returned to neutral, including alternating partial
releases and re-presses. Engine recovery resets task-switcher navigation and
repeat deadlines; an already visible task switcher takes ownership directly
when leaving keyboard/window modes, after quarantining held controls.

## Phase 4c — serialized shortcut and Unicode delivery

`keys::with_key_dispatch` now owns a transaction boundary around each entire
controller chord and the on-screen keyboard's multi-key shortcuts. Its normal
mutex serializes across threads; a thread-local scoped marker permits the
existing per-key ownership calls to share that lock without recursive-lock
deadlocks. The marker resets on unwind. This prevents text from another thread
landing after Ctrl/Win DOWN but before the chord's terminal DOWN or UP.

Each successfully acquired chord key is now marked as either a *real* native
DOWN edge or a shared logical reference to an existing key. If the next key
is rejected after only shared references, the action is **Rejected** rather
than falsely **Partial**. A preheld terminal key is rejected before sending
modifiers, because sharing that terminal produces no new action. Shared
modifiers remain valid and are never released while another holder owns them.

Unicode text now retains the exact UTF-16 scan unit of an accepted DOWN if
Windows rejects the remaining portion of the SendInput batch. A compensating
UP is attempted immediately. If refused, a bounded in-memory pending release
is retried by the existing watchdog and must clear before another Unicode
batch or fresh native key press can start. We never blindly resend a partially accepted string, and
never record any typed character in diagnostic logs. The virtual keyboard's
text/prediction buffer is cleared when a Unicode injection is incomplete or
rejected; otherwise it could learn or erase text the target never received.
The virtual keyboard's Ctrl/Win/Shift editing shortcuts also check every
modifier DOWN before sending their terminal key; denied modifiers cannot
produce a naked C, V, Enter or editing command in the focused application.

Regression tests cover shared modifiers, held terminal keys, a concurrent
chord-versus-Unicode barrier, partial Arabic Unicode batches, refused UP
compensation, and a non-BMP surrogate pair. On-screen keyboard tests verify
that rejected or partial typing does not contaminate prediction context.
Additional tests cover denied Ctrl+C and Shift+Enter and prevent stale Unicode
releases from leaking into the next virtual-keyboard shortcut.

**Boundaries:** Windows may accept a prefix but a target window may still
ignore its characters; no Win32 API acknowledgement proves the character was
actually displayed. We preserve accepted prefixes rather than auto-duplicating
text. A release may stay pending until Windows permits injection. Real-device
tests across elevated windows, UIAccess, fullscreen and display changes are
still needed. The native pointer/mouse and some UI shortcut paths are not
claimed to be fully transactional.

## Remaining phases

The native AltSnap/window-control integration and hook-lifecycle audit is
documented separately in [`ALTSNAP_AUDIT.md`](ALTSNAP_AUDIT.md).

1. **Extended controller identity:** support GameInput/HID hotplug event
   identities when available; do not claim a permanent identity from XInput
   or WinMM alone.
2. **Consolidate per-mode navigation state:** refactor existing internal
   keyboard/switcher/window repeat deadlines and suppression flags after
   parity tests are available; avoid replacing known-good behavior en masse.
3. **Output transactions expansion:** extend acknowledgement to remaining
   one-shot virtual-keyboard navigation, text deletion, direct pointer
   operations and integration tests for actual foreground-window outcomes.
4. **Windows accessibility layer:** an optional, signed UIAccess companion
   for supported elevated UI interactions; never bypass UAC secure desktop.
5. **Controller-only acceptance:** physical controller tests, mixed-DPI
   monitors, reliable keyboard close/reopen, long-running latency/CPU/RAM
   measurements, and signed installer tests on multiple Windows accounts.

The existing UI/feature behavior and persistence formats must remain
compatible until individual replacement paths pass their own acceptance
gates. A build or unit-test pass is **not** proof of UIAccess, physical HID,
or multi-monitor compatibility.
