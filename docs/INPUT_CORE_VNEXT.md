# Input Core vNext — Phase 1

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

## Remaining phases

1. **Controller normalization:** define a single `DeviceSnapshot` covering
   XInput and generic HID adapters with explicit connect/disconnect events,
   dead-zone processing and stable device identity.
2. **Mode routing:** a testable state machine for desktop, keyboard, window,
   task-switcher and fullscreen-pass-through modes; eliminate scattered
   implicit suppression and duplicate edge trackers.
3. **Output transactions:** testable acknowledgement/rollback for composite
   shortcuts, direct pointer operations and keyboard-generated actions;
   controlled recovery from partial native deliveries.
4. **Windows accessibility layer:** an optional, signed UIAccess companion
   for supported elevated UI interactions; never bypass UAC secure desktop.
5. **Controller-only acceptance:** physical controller tests, mixed-DPI
   monitors, reliable keyboard close/reopen, long-running latency/CPU/RAM
   measurements, and signed installer tests on multiple Windows accounts.

The existing UI/feature behavior and persistence formats must remain
compatible until individual replacement paths pass their own acceptance
gates. A build or unit-test pass is **not** proof of UIAccess, physical HID,
or multi-monitor compatibility.
