---
name: verify-win32-hook-capture
description: "Formally verify Exile-GPUI's Win32 cross-thread MenuWatch seqlock rect read, Dispatcher key disposition, Mode::Wheel modified-wheel pass-through, Mode::Default gem-links wheel (links_wheel lock + flag publication), calibration key ownership (calibration_pressed), EventRetry redelivery of Omni endings under a full hook queue, and WgcCapturer closed-session handling with TLA+/TLC. Use whenever changing crates/platform/src/hook/{controls,dispatch,foreground,keyboard,mode,mouse,state,thread,wheel}.rs, crates/platform/src/capture/wgc.rs, crates/app/src/ui/gem_links.rs (wheel_watch/close), or crates/app/src/app/coordinator/panels.rs."
---

# Verify Win32 Hook MenuWatch, Key Disposition, Wheel, Calibration Keys, Omni Retry, and WGC Session

## Promises

The spec has six independent parts (`part` in `Win32HookCapture.tla`). They share no variable, so TLC checks their sum, not their product; every rule reads one part only.

- **menu — `NoTornMenuWatchRect`:** `MenuWatch::outside` never accepts a `PhysicalRect` whose `origin` and `size` come from different `store_rect` writes. *Harm:* clicks inside a repositioned search menu dismiss it.
- **key — `KeyDispositionExclusive`:** in `Dispatcher`, a `passed` key is never also `blocked` or `latched`. `latched` without `blocked` (non-consuming binding, `dispatch.rs:765-770`) and `blocked` without `latched` (acquire digit `dispatch.rs:737`, escape hold `dispatch.rs:567`, `cancel_key` `dispatch.rs:777`) are legal.
- **wgc — `NoWgcFrameAfterClosed`:** if the closed flag is set when `WgcCapturer::capture_region` calls `Session::check_open` after frame selection, the model returns neither a new frame nor a cached frame.
- **wheel — `NoModifiedWheelConsumed`, `ModifiedWheelKeepsWheelMode`, `PlainWheelConsumedInWheelMode`:** in `Mode::Wheel` a modified wheel reaches the game without ending the mode; a plain wheel is consumed.
- **wheel — `LinksScrollInsidePasses`, `LinksOffPasses`, `LinksPlainWheelStepsSets`, `LinksEventOnlyInDefault`, `LinksOffReleasesHook`, `LinksOnKeepsHook`, `FailedInstallMeansNoHook`, `LinksContentionPasses`:** in `Mode::Default` the gem-links wheel is consumed only while links are visible, never over a scrollable window, never with modifiers, never on a lost `try_read`, and never once `links_wheel` is `None`; the mouse hook follows the links toggle after `WM_SYNC_MENUS`, with only the failed-install-until-watchdog exception.
- **cal — `NoStaleCalibrationSwallow`, `CalibrationPressReachesOverlay`:** a new physical press goes to the game when calibration is inactive, and to the overlay (consumed and emitted once) when it is active.
- **cal — `CalibrationGameKeyUpPasses`, `CalibrationSaveDoesNotRepeat`:** a release paired with a down passed to the game also passes. A held Save key emits only on the first down.
- **retry — `OmniEndNotLost`, `OmniEndBeforeNextPress`, `OmniLongBeforeEnd`, `OmniRetrySlotsSuffice`:** with a full hook queue, the Short or Release of a consumed Omni press is retained by `EventRetry` until sent, so the coordinator's `omni_down` (essence table) clears after the key is up. The coordinator receives that end before the next Omni press, and a retained Long before the Release that follows it. One Short/Long slot and one Release slot suffice, so per-kind dedupe never drops an ending.

## Coverage Record

- **Baseline:** `ea0afc1` plus the working-tree V-1 and V-2 fixes (2026-12-11).
- **Covered code:**
  - `crates/platform/src/hook/controls.rs`: `set_links_wheel`, `links_wheel_passes`, `MenuWatch`.
  - `crates/platform/src/hook/thread.rs`: `HookHandle::set_links_wheel` posts `WM_SYNC_MENUS` after publication.
  - `crates/platform/src/hook/mouse.rs`: `links_wheel_needs_mouse`, `remove_mouse_hook` and the links and wheel branches of `handle_mouse`.
  - `crates/platform/src/hook/mode.rs`: `mouse_watchdog`, `sync_mode_at`.
  - `crates/platform/src/hook/foreground.rs`: `reinstall`, `set_foreground_with`, `reconcile_input`, `reconcile_keyboard`.
  - `crates/platform/src/hook/keyboard.rs`: `calibration_key`, `reconcile_calibration_keys`, and release recovery in `handle_key`. `state.rs` stores `calibration_pressed`.
  - `crates/platform/src/hook/dispatch.rs`: `on_key`, `cancel_key`, `reconcile_held_keys`, escape hold, and `EventRetry` (`emit`, `flush`, `accepts_input`) for the Omni completions `OmniHold` and `OmniRelease`.
  - `crates/platform/src/hook/keyboard.rs`: the trailing Omni Release after a retained Long in `handle_key`, and the Long from `emit_deadlines`. `foreground.rs` `watchdog` flushes `EventRetry`. The consumer is `omni_down` in `crates/app/src/app/coordinator/menu/omni_input.rs`.
  - `crates/platform/src/capture/wgc.rs`: `Session::check_open`, `try_next_frame`, `capture`, `capture_region`.
  - `crates/app/src/app/coordinator/panels.rs` publishes the watch from `GemLinksWindow::wheel_watch`. `GemLinksWindow::close` clears it in `crates/app/src/ui/gem_links.rs`.
- **Files:** `spec/Win32HookCapture.tla`, `spec/Win32HookCapture.cfg` (full), `spec/Win32HookCaptureFlow.cfg` (chart, wheel + cal parts only), `spec/labels.mjs` (Korean labels), `spec/view.mjs` (flow chart view), `spec/view-full.mjs` (full view, nothing hidden).

Move the sync commit forward only after confirming that the spec still describes the covered code at the new commit.

## How to Run

On Linux, run this model (or omit the skill name to check all models) from the repository root with Java, curl and GNU coreutils:

```bash
bash tools/check-formal-models.sh verify-win32-hook-capture
```

The script checks the SHA-256 digest of the TLA+ tools v1.7.4 release before it runs TLC. For an offline run, set `TLA2TOOLS` to a local copy of the same JAR. The check covers the modeled transitions, not the Rust implementation or a running Windows session.

On Windows, copy the spec and both configs to a temporary directory and run each config there. To generate a statechart, use `view-full.mjs` with the full config or `view.mjs` with the flow config.

```powershell
java -cp "$env:TLA2TOOLS" tlc2.TLC -workers 1 -fp 0 -config Win32HookCapture.cfg Win32HookCapture.tla
java -cp "$env:TLA2TOOLS" tlc2.TLC -workers 1 -fp 0 -config Win32HookCaptureFlow.cfg Win32HookCapture.tla
```

## Findings

Both configs passed all configured invariants, including `LinksOffPasses`, all four calibration invariants and all four retry invariants. TLC 2.19 with Temurin 25 returned exit 0 for both. The full config explored 2,206 distinct states at depth 26. The flow config explored 51 distinct states at depth 8.

- **Omni ending loss fixed (2026-12-19).** `Completion` had no Omni kind, so with a full queue the Short/Release of a consumed Omni press was dropped and `omni_down` stayed set. A Long that could not be sent also suppressed its trailing Release. `Completion::OmniHold` and `Completion::OmniRelease` now retain them, and the trailing Release follows a retained Long.

- **V-2 fixed.** Closing gem links clears the active flag before removing the watch. Opening publishes the watch before enabling the flag. A callback that sampled the old active flag before close passes the wheel when the lock returns `None`. The model separates the flag and lock updates and allows the in-flight flag read.
- **V-1 fixed at the modeled recovery boundaries.** Foreground transitions with a known foreground PID and input reconciliation clear only slots whose async key-state sample says released. A re-entrant physical key-up records the affected slot, and the next callback clears that slot before checking ownership. In the model, recovery after a hook gap uses the sampled physical state. The model tracks which route took the first down independently of the recorded slot, so it can detect a game key-up consumed after a repeat changed ownership.

## Mutations (each caught, then dropped)

- Restoring `cal_pressed' = "none"` in `CalRecover` violates both new invariants. Separate temporary flow runs with one invariant each returned exit 12. For `CalibrationGameKeyUpPasses`, a game down survives physically through recovery, the next repeat becomes calibration-owned, and the up is consumed. For `CalibrationSaveDoesNotRepeat`, recovery clears a held Save, so the next repeat emits Save again.
- `KeyReconcileHeld` ignores the latch guard (`dispatch.rs:815`) -> `KeyDispositionExclusive`.
- Links branch ignores `modifier_bits()` (`mouse.rs:189`) -> `NoModifiedWheelConsumed`.
- Letting `WgcCheckOpen` accept a closed session violates `NoWgcFrameAfterClosed`.
- `MenuWatch::outside` skips the seq recheck -> `NoTornMenuWatchRect`.
- Old `latched => blocked` added back -> `KeyDispositionExclusive` (shows the old wording contradicts `dispatch.rs:765-770`).
- `Emit` drops unsent Omni endings (the code before the fix) -> `OmniEndNotLost`.
- Trailing Release only after a sent Long (the old `emit_action(..) &&` guard) -> `OmniEndNotLost`.
- `RtPress` checks only queue room without flushing first -> `OmniRetrySlotsSuffice`; with that invariant removed, `OmniEndBeforeNextPress`.
- `Flush` sends the newest retained event first -> `OmniLongBeforeEnd`.

## Bounds and Exclusions

- **Verified:** MenuWatch atomic interleavings (IDs 1..2, seq 0..6, reposition), single-key `Dispatcher` disposition, one Omni key through a one-slot hook queue with unrelated events, deadline Long, Short / Long + Release / Immediate Release at key-up, watchdog flush and coordinator receipt, `Mode::Wheel` enter/end with modifiers, gem-links lock/flag publication with `WM_SYNC_MENUS`, foreground loss/return, watchdog resync, failed install on the `WM_SYNC_MENUS` path, `try_read` contention at any wheel, one calibration Save key with a single calibration id through recovery, repeat and release, deferred re-entrant release, WGC closed vs select/check/return.
- **Not covered:** memory ordering below `SeqCst`, `WH_MOUSE_LL` timeout eviction timing, `Mode::Tree` wheel, `WheelGate` throttling/popup pass-through, `EventRetry` back-pressure for anything but Omni endings (foreground, mode, drag, tree and gem-cut completions), Omni bound to two keys, failed install on foreground return or `EnterWheel`, the gap between final publication and the sync post, a lost key-up with no re-entrant notification or input recovery, incorrect async key-state samples or virtual-key aliases, several calibration ids, adjust keys' repeat emission, the GPUI side of `step_set`, and the WGC closed callback after `check_open` (accepted linearization point).

## Interpreting Failures & Updating

- Replay any TLC counterexample against the covered files, one action per code step.
- Use `/maintain-formal-verification-skill` whenever `hook/` or `capture/wgc.rs` changes.
