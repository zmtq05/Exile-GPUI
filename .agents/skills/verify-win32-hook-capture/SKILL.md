---
name: verify-win32-hook-capture
description: "Formally verify Exile-GPUI's Win32 cross-thread MenuWatch seqlock rect read, Dispatcher key disposition, Mode::Wheel modified-wheel pass-through, Mode::Default gem-links wheel (links_wheel lock + flag publication), calibration key ownership (calibration_pressed), and WgcCapturer closed-session handling with TLA+/TLC. Use whenever changing crates/platform/src/hook/{controls,dispatch,foreground,keyboard,mode,mouse,state,thread,wheel}.rs, crates/platform/src/capture/wgc.rs, crates/app/src/ui/gem_links.rs (wheel_watch/close), or crates/app/src/app/coordinator/panels.rs."
---

# Verify Win32 Hook MenuWatch, Key Disposition, Wheel, Calibration Keys, and WGC Session

## Promises

The spec has five independent parts (`part` in `Win32HookCapture.tla`). They share no variable, so TLC checks their sum, not their product; every rule reads one part only.

- **menu — `NoTornMenuWatchRect`:** `MenuWatch::outside` never accepts a `PhysicalRect` whose `origin` and `size` come from different `store_rect` writes. *Harm:* clicks inside a repositioned search menu dismiss it.
- **key — `KeyDispositionExclusive`:** in `Dispatcher`, a `passed` key is never also `blocked` or `latched`. `latched` without `blocked` (non-consuming binding, `dispatch.rs:765-770`) and `blocked` without `latched` (acquire digit `dispatch.rs:737`, escape hold `dispatch.rs:567`, `cancel_key` `dispatch.rs:777`) are legal.
- **wgc — `NoWgcFrameAfterClosed`:** `capture_region` never returns a new or cached frame after passing its post-select `check_open` (`wgc.rs:406`) on a closed session.
- **wheel — `NoModifiedWheelConsumed`, `ModifiedWheelKeepsWheelMode`, `PlainWheelConsumedInWheelMode`:** in `Mode::Wheel` a modified wheel reaches the game without ending the mode; a plain wheel is consumed.
- **wheel — `LinksScrollInsidePasses`, `LinksOffPasses`, `LinksPlainWheelStepsSets`, `LinksEventOnlyInDefault`, `LinksOffReleasesHook`, `LinksOnKeepsHook`, `FailedInstallMeansNoHook`, `LinksContentionPasses`:** in `Mode::Default` the gem-links wheel is consumed only while links are visible, never over a scrollable window, never with modifiers, never on a lost `try_read`, and never once `links_wheel` is `None`; the mouse hook follows the links toggle after `WM_SYNC_MENUS`, with only the failed-install-until-watchdog exception.
- **cal — `NoStaleCalibrationSwallow`, `CalibrationPressReachesOverlay`:** a new physical press goes to the game when calibration is inactive, and to the overlay (consumed and emitted once) when it is active.

## Coverage Record

- **Sync commit:** `0689b05` (2026-12-11). Hook code is unchanged since `12ebcdf`; commits read: `12ebcdf`, `9f153f4`, `f47b6e9`, `3433863`, `d389035`, `381826e`, `a81d0bd` (`git log cdb951c..0689b05` on the covered paths).
- **Covered code:**
  - `crates/platform/src/hook/controls.rs`: `set_links_wheel` L59-67 (lock first, flag second), `links_wheel_passes` L73-85, `MenuWatch` L139-238.
  - `crates/platform/src/hook/thread.rs`: `HookHandle::set_links_wheel` L219-223 (posts `WM_SYNC_MENUS` after the swap).
  - `crates/platform/src/hook/mouse.rs`: `links_wheel_needs_mouse` L34-36, `remove_mouse_hook` L38-41, `handle_mouse` links branch L181-202 and `Mode::Wheel` branch L203-238.
  - `crates/platform/src/hook/mode.rs`: `mouse_watchdog`, `sync_mode_at`; `foreground.rs`: `reinstall` L44-69, `set_foreground_with` L119-147, `reconcile_input` L38-42.
  - `crates/platform/src/hook/keyboard.rs`: `calibration_key` L95-135, `handle_key` L155-169; `state.rs` `calibration_pressed`.
  - `crates/platform/src/hook/dispatch.rs`: `on_key` L619-775, `cancel_key` L776-778, `reconcile_held_keys` L812-830, escape hold L520-575.
  - `crates/platform/src/capture/wgc.rs`: `Session::check_open`/`try_next_frame` L228-243, `capture` L364-376, `capture_region` L378-484.
  - `crates/app/src/app/coordinator/panels.rs` (`hook.set_links_wheel(..wheel_watch)` L441-446), `crates/app/src/ui/gem_links.rs` (`wheel_watch` L591, `close` -> `set_links_wheel(None)` L599).
- **Files:** `spec/Win32HookCapture.tla`, `spec/Win32HookCapture.cfg` (full), `spec/Win32HookCaptureFlow.cfg` (chart, wheel + cal parts only), `spec/labels.mjs` (Korean labels), `spec/view.mjs` (flow chart view), `spec/view-full.mjs` (full view, nothing hidden).

Move the sync commit forward only after confirming that the spec still describes the covered code at the new commit.

## How to Run

Read every TLC result with the pstack `/statechart` skill, writing to a fresh `--out` directory outside the repo:

- Full: `Win32HookCapture.tla --config Win32HookCapture.cfg --view view-full.mjs` (1,968 states > 500: draws bug paths only).
- Flow chart: `Win32HookCapture.tla --config Win32HookCaptureFlow.cfg --view view.mjs` (43 states, 13 chart states, 20 arrows).

Direct TLC (tla2tools 1.7.4, Temurin 25; under 2 s on one worker):

```powershell
java -cp "$env:TLA2TOOLS" tlc2.TLC -workers 1 -fp 0 -continue -config .agents/skills/verify-win32-hook-capture/spec/Win32HookCapture.cfg .agents/skills/verify-win32-hook-capture/spec/Win32HookCapture.tla
```

## Status at Sync Commit — updated + bug

Full config: 1,968 distinct states, depth 26. Holds: `TypeOK`, `NoTornMenuWatchRect`, `KeyDispositionExclusive`, `NoWgcFrameAfterClosed`, `NoModifiedWheelConsumed`, `ModifiedWheelKeepsWheelMode`, `PlainWheelConsumedInWheelMode`, `LinksScrollInsidePasses`, `LinksPlainWheelStepsSets`, `LinksEventOnlyInDefault`, `LinksOffReleasesHook`, `LinksOnKeepsHook`, `FailedInstallMeansNoHook`, `LinksContentionPasses`, `NoDeadlock`. **Breaks (real code bugs, open):** `LinksOffPasses`, `NoStaleCalibrationSwallow`, `CalibrationPressReachesOverlay`. Do not weaken these rules; they turn green only after the product fix.

### Bug V-2: closing gem links can eat one wheel tick (`LinksOffPasses`, since `12ebcdf`)

1. Gem links open: `set_links_wheel(Some)` writes the lock, swaps `links_wheel_active = true`, posts `WM_SYNC_MENUS`; the hook thread installs the mouse hook.
2. `GemLinksWindow::close` calls `set_links_wheel(None)`; `controls.rs:62` writes `None` to `links_wheel`.
3. Before `controls.rs:64-66` swaps the flag to `false`, `WM_MOUSEWHEEL` arrives: `mouse.rs:184` reads `links_wheel_active() == true`.
4. `links_wheel_passes` (`controls.rs:80-84`) wins `try_read`, sees `None`, and `cache.is_some_and(..)` returns `false`.
5. `mouse.rs:195-199` consumes the wheel and emits `LinksWheel`; the app drops it because the window is gone (`coordinator/menu/mod.rs:461-468`).

*Harm:* one plain wheel tick never reaches the game while the links window closes. Fix probe (scratch only): clearing the flag before writing `None` on close makes `LinksOffPasses` hold with every other rule still passing.

### Bug V-1: a missed calibration key-up keeps a stale owner (`NoStaleCalibrationSwallow`, `CalibrationPressReachesOverlay`, since `ce82cb6`)

1. Calibration active; Enter down: `keyboard.rs:130` stores `calibration_pressed[4] = Some(id)` and consumes it.
2. Enter is released while the hook does not see it: `reinstall` unhook/install gap (`foreground.rs:46-53`), re-entrant callback (`keyboard.rs:156-158`), hook eviction, or secure desktop. `reconcile_input` (`foreground.rs:38-42`) and `set_foreground_with` (`foreground.rs:137-139`) reset the `Dispatcher` and tree buttons only; nothing clears `calibration_pressed`.
3. Calibration ends (`watch_calibration(None)`).
4. The next physical Enter down: `repeat = pressed.is_some()` is true, `owner` stays the old id, `keyboard.rs:134` returns `owner != 0` and the game's Enter is swallowed (`NoStaleCalibrationSwallow`).
   - Same root, other outcomes: with calibration still active, the next Save press is consumed but not emitted because `repeat` is true (`CalibrationPressReachesOverlay`); a `Some(0)` left from an inactive press makes the next calibration press go to the game.

*Harm:* one Enter / arrow / Esc press is eaten from the game (or one calibration Save is lost) after a missed key-up.

## Model Changes at 0689b05

- **Drift fixed (V-2):** `SetLinksWheel` was one atomic step; it is now `SetLinksWheelLock` (`controls.rs:61-63`) then `SetLinksWheelFlag` (`controls.rs:64-66` + `thread.rs:220-222`). `lw_active` is the flag; `HookWanted`, `EndWheel`, `ForegroundChange`, `WatchdogReinstall` and the links branch read the flag, `links_wheel_passes` reads the lock. The old pass of `LinksOffPasses` was on a stale description.
- **Property wording (V-2 split):** `LinksOffReleasesHook` and `LinksOnKeepsHook` now require `lw_writer = "idle"` (the promise is about a returned `set_links_wheel` call, a state the atomic step always gave); `LinksPlainWheelStepsSets` now requires `wh_last_active`, because on open the lock is written before the flag and a wheel in between passes (the safe direction, `mouse.rs:184`).
- **Drift fixed (V-16):** `KeyDispositionExclusive` said `latched => blocked`, but `dispatch.rs:765-770` latches non-consuming bindings without blocking, and `dispatch.rs:567/737/777` block without latching; `dispatch.rs:699` handles blocked-without-latch explicitly. Old: `~(blocked /\ passed) /\ (latched => blocked)`. New: `~(blocked /\ passed) /\ ~(latched /\ passed)`. Added `KeyDownLatchPass`, `KeyDownBlock`, `KeyCancel`, `KeyReconcileHeld`.
- **New coverage (V-1):** calibration part (`CalToggle`, `CalKeyDown`, `CalKeyUp`, `CalKeyUpLost`) and its two rules.
- **Vacuity fixed (WGC):** the old model never set `wgc_stale_returned`, so `NoWgcFrameAfterClosed` could not fail. The WGC part now walks `capture` -> select (`try_next_frame`) -> `check_open` -> return, with a ghost for "passed the check while closed".
- **State space:** the five parts are a sum (`part`), so the full config dropped from 5,228,100 product states (61 s on 4 workers) to 1,968 with no bound reduced.

## Mutations (each caught, then dropped)

- `KeyReconcileHeld` ignores the latch guard (`dispatch.rs:815`) -> `KeyDispositionExclusive`.
- Links branch ignores `modifier_bits()` (`mouse.rs:189`) -> `NoModifiedWheelConsumed`.
- No post-select `check_open` (`wgc.rs:406`) -> `NoWgcFrameAfterClosed`.
- `MenuWatch::outside` skips the seq recheck -> `NoTornMenuWatchRect`.
- Old `latched => blocked` added back -> `KeyDispositionExclusive` (shows the old wording contradicts `dispatch.rs:765-770`).

## Bounds and Exclusions

- **Verified:** MenuWatch atomic interleavings (IDs 1..2, seq 0..6, reposition), single-key `Dispatcher` disposition, `Mode::Wheel` enter/end with modifiers, gem-links lock/flag publication with `WM_SYNC_MENUS`, foreground loss/return, watchdog resync, failed install on the `WM_SYNC_MENUS` path, `try_read` contention at any wheel, one calibration Save key with a single calibration id, WGC closed vs select/check/return.
- **Flow chart hides (view.mjs only):** steps out of calibration bug states other than Enter up; re-presses into "Enter 누르는 중" from leftover states; steps out of the game-owned leftover other than the press that breaks `CalibrationPressReachesOverlay`; ending calibration from "보정 켜짐"; Enter up back to "보정 켜짐"; starting calibration from the calibration-owned leftover; hook install/remove out of "닫는 중 휠을 삼킴".
- **Not covered:** memory ordering below `SeqCst`, `WH_MOUSE_LL` timeout eviction timing, `Mode::Tree` wheel, `WheelGate` throttling/popup pass-through, `EventRetry` back-pressure, failed install on foreground return or `EnterWheel`, the gap between the flag swap and the post (merged into `SetLinksWheelFlag`), several calibration ids, adjust keys' repeat emission, the GPUI side of `step_set`, and the WGC closed callback after `check_open` (accepted linearization point).

## Interpreting Failures & Updating

- Replay any TLC counterexample against the covered files, one action per code step.
- Use `/maintain-formal-verification-skill` whenever `hook/` or `capture/wgc.rs` changes.
