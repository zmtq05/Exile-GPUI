---
name: verify-coordinator-lifecycle
description: "Formally verify Exile-GPUI's game attachment lifecycle, AutoCloseTimer countdown and liveness check, settings-window calibration handoff, and queued overlay cleanup with TLA+/TLC. Use when changing these behaviors in crates/app/src/app/coordinator."
---

# Verify Coordinator Lifecycle, Auto-Close, and Calibration Handoff

## Promise and Harm

- **Promise 1 (`NeverQuitWhileAttachedOrBlocked`):** The app never auto-closes before attaching at least once, while attached to the game, or while blocked by an open settings window / pending slot import.
- **Promise 2 (`NeverQuitWhileProcessAlive`):** Even if the game window handle temporarily disappears (fullscreen reset, hook failure), the app never auto-closes while `game::is_process_running()` is true.
  - *Harm if broken:* The overlay exits mid-play or destroys unsaved settings/slot imports.
- **Promise 3 (`NoPendingOpenWhileDetached`):** After `detach_game`, the representative overlay slot is closed, with no queued open request.
- **Promise 4 (`SettingsNotHiddenWithoutBlocked`):** A settings window hidden for calibration handoff is always tracked as open and blocks auto-close. The model includes restoration after calibration finishes or attachment is lost.
- **Promise 5 (`EarlyLiveProbeResetsCountdown`):** When the detached, unblocked timer is eligible to probe early, a live process resets the countdown, records the probe and preserves the timer's probing mode.

## Coverage Record

- **Sync commit:** `0689b05`
- **Covered files:**
  - `crates/app/src/app/coordinator/lifecycle.rs` (`AutoCloseTimer` L48–120, blocker and attachment reliability sampling L174–193, transient overlay cleanup L279–285)
  - `crates/app/src/app/coordinator/attachment.rs` (unexpected hook exit and reconnect gate L125–145, L211–220, `detach_game` L225–319, game-switch failure latch L329–353 and L516–518)
  - `crates/app/src/app/pumps.rs` (`HookFeedback` and unexpected-exit signal L322–325, L465–471)
  - `crates/app/src/app/coordinator/calibration.rs` (`Calibration`, `SettingsCalibrationStage` L10-67)
  - `crates/app/src/app/coordinator/menu/calibration.rs` (`request_settings_calibration`, `poll_settings_calibration`, `restore_calibration_settings` L127-258)
  - `crates/app/src/app/coordinator/overlays.rs`, `qol.rs`, `map_tracker.rs`, `tray.rs`, `menu/overlay_inputs.rs`, `menu/mod.rs` (representative `OverlaySlot<W>` queue, open, cancellation and close)
- **Spec:** `.agents/skills/verify-coordinator-lifecycle/spec/CoordinatorLifecycle.tla`
- **Config:** `.agents/skills/verify-coordinator-lifecycle/spec/CoordinatorLifecycle.cfg`
- **View:** `.agents/skills/verify-coordinator-lifecycle/spec/view.mjs`
- **Baseline:** Original TLC run had 169 generated states, 46 distinct states and depth 10. The overlay maintenance run before probe coverage had 175 generated states, 46 distinct states and depth 10. Both exited 0.
- **Rerun at 0689b05:** TLC exit 0, 1,109 generated states, 248 distinct states, depth 15. The full /statechart run passed all configured invariants, the probe action property and deadlock checking. It reported 1,108 steps and drew 8 states and 20 arrows, with 781 steps staying inside a chart state.
- **Mutations verified:** Omitting either reconnect lockout or restart failure from the early live-process branch violated `EarlyLiveProbeResetsCountdown` in 3 and 4 transitions respectively (exit 13). Skipping the final process check violated `NeverQuitWhileProcessAlive` in 5 transitions. Omitting queued-request cancellation violated `NoPendingOpenWhileDetached` in 3 transitions (exit 12 for both invariant failures).

Move the sync commit forward only after confirming that `CoordinatorLifecycle.tla` still describes the covered files at the new commit.

## How to Run

Use /statechart to review TLC results with the supplied view. Write chart output to a fresh scratch directory outside the repo.

Run direct TLC from the repo root with `TLA2TOOLS` pointing to `tla2tools.jar` v1.7.4 and Temurin Java 25 on PATH.

```powershell
$spec = (Resolve-Path '.agents/skills/verify-coordinator-lifecycle/spec').Path
$scratch = Join-Path ([IO.Path]::GetTempPath()) ('coordinator-tlc-' + [guid]::NewGuid())
New-Item -ItemType Directory -Path $scratch -ErrorAction Stop | Out-Null
Copy-Item -LiteralPath "$spec/CoordinatorLifecycle.tla","$spec/CoordinatorLifecycle.cfg" -Destination $scratch
Push-Location $scratch
try {
    java -cp "$env:TLA2TOOLS" tlc2.TLC -workers 1 -fp 0 -config CoordinatorLifecycle.cfg CoordinatorLifecycle.tla
} finally {
    Pop-Location
}
```

## Bounds and Exclusions

- **Verified:** Bounded 2-tick auto-close countdown, window-detach vs process-exit distinction, settings-blocking + calibration handoff hiding/restoring, and representative `OverlaySlot<W>` (`closed | queued | open`) clearing on detach.
- **Abstractions:** Attachment folds in the next timer observation. The model assumes enabled auto-close. Probe eligibility becomes available on an abstract elapsed-interval step or when the last sample is cleared. The hook lockout transition assumes the restart budget was exhausted. Settings and slot activity share one blocker. The overlay slot represents successful opens and shared lifecycle transitions across cheatsheets, anoints, map tracker, and alarm.
- **Not covered:** Wall-clock durations, Win32 window or focus failures, window-ID races, per-overlay enablement and open failures, alarm persistence, slot import locking, hook restart arithmetic, and main-loop menu input delivery. Calibration restoration is a modeled transition with no liveness property.
- **Chart detail:** The view folds both attachment failure flags, probe eligibility, process polling, countdown ticks, blocker changes, calibration progress and overlay changes during the handoff into their surrounding chart states.

## Source Finding at 0689b05

An already-detached loop can lose a menu input during successful game-switch restart. The wait at `lifecycle.rs:246` consumes the channel item and stores it at `panels.rs:640–642,672`. In the next iteration, `lifecycle.rs:161–166` polls attachment before draining input. If search is due and finds the other game, `attachment.rs:211–220,345–353` can replace the staged event with `RestartStarted` (assignment introduced in `94befc3`). The menu drain takes that marker and exits into shutdown (`app/mod.rs:415–424`, `menu/mod.rs:88–101,171–172`, `lifecycle.rs:171–172,248`). The displaced event is gone from both the slot and the channel. When detachment occurs in that poll, `attachment.rs:225–240` first takes the staged event into the departing drain. This finding comes from source inspection. Live game-switch reproduction is unverified.

## Interpreting Failures & Updating

- Replay any counterexample against `AutoCloseTimer::should_quit` and `Coordinator::poll_settings_calibration` / `detach_game`.
- If a change intentionally alters auto-close or handoff rules, update `CoordinatorLifecycle.tla` and re-run `/statechart` (or invoke `/maintain-formal-verification-skill`).
