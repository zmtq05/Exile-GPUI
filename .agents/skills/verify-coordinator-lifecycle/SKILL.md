---
name: verify-coordinator-lifecycle
description: "Formally verify Exile-GPUI's game attachment lifecycle, AutoCloseTimer disconnect/probe countdown, settings-window calibration handoff, and pending_*_open overlay flags with TLA+/TLC. Use whenever changing crates/app/src/app/coordinator/{lifecycle,attachment,calibration,qol,map_tracker}.rs or menu/calibration.rs."
---

# Verify Coordinator Lifecycle, Auto-Close, and Calibration Handoff

## Promise and Harm

- **Promise 1 (`NeverQuitWhileAttachedOrBlocked`):** The app never auto-closes before attaching at least once, while attached to the game, or while blocked by an open settings window / pending slot import.
- **Promise 2 (`NeverQuitWhileProcessAlive`):** Even if the game window handle temporarily disappears (fullscreen reset, hook failure), the app never auto-closes while `game::is_process_running()` is true.
  - *Harm if broken:* The overlay exits mid-play or destroys unsaved settings/slot imports.
- **Promise 3 (`NoPendingOpenWhileDetached`):** After `detach_game`, no `pending_*_open` overlay flag remains armed.
- **Promise 4 (`SettingsNotHiddenWithoutBlocked`):** A settings window hidden for calibration handoff is always tracked as open/blocking auto-close and restored when calibration finishes or detaches.

## Coverage Record

- **Sync commit:** `d175a05` (+ uncommitted working tree audited 2026-12-09)
- **Covered files:**
  - `crates/app/src/app/coordinator/lifecycle.rs` (`AutoCloseTimer` L48-120)
  - `crates/app/src/app/coordinator/attachment.rs` (`poll_attachment`, `detach_game` L118-322)
  - `crates/app/src/app/coordinator/calibration.rs` (`Calibration`, `SettingsCalibrationStage` L10-67)
  - `crates/app/src/app/coordinator/menu/calibration.rs` (`request_settings_calibration`, `poll_settings_calibration`, `restore_calibration_settings` L127-258)
  - `crates/app/src/app/coordinator/overlays.rs`, `qol.rs`, `map_tracker.rs`, `tray.rs` (`OverlaySlot<W>`: `Closed | Queued | Open(W)`)
- **Spec:** `.agents/skills/verify-coordinator-lifecycle/spec/CoordinatorLifecycle.tla`
- **Config:** `.agents/skills/verify-coordinator-lifecycle/spec/CoordinatorLifecycle.cfg`

Move the sync commit forward only after confirming that `CoordinatorLifecycle.tla` still describes the covered files at the new commit.

## How to Run

Read every TLC result with the pstack `/statechart` skill on `.agents/skills/verify-coordinator-lifecycle/spec/CoordinatorLifecycle.tla` (writing to a fresh `--out` directory outside the repo).

Direct TLC check (reproducible version: `tla2tools.jar` v1.7.4, Temurin Java 25):

```powershell
java -cp "$env:TLA2TOOLS" tlc2.TLC -workers 1 -fp 0 -config .agents/skills/verify-coordinator-lifecycle/spec/CoordinatorLifecycle.cfg .agents/skills/verify-coordinator-lifecycle/spec/CoordinatorLifecycle.tla
```

## Bounds and Exclusions

- **Verified:** Bounded 2-tick auto-close countdown, window-detach vs process-exit distinction, settings-blocking + calibration handoff hiding/restoring, and representative `OverlaySlot<W>` (`closed | queued | open`) clearing on detach.
- **Not covered:** Wall-clock `Instant` durations (`LIVENESS_PROBE_INTERVAL` = 3s, `auto_close_minutes`), Win32 `FindWindow`/`SetForegroundWindow` failures, `LabState` disk import locking, and `hook_restarts` 5-minute sliding window arithmetic.

## Interpreting Failures & Updating

- Replay any counterexample against `AutoCloseTimer::should_quit` and `Coordinator::poll_settings_calibration` / `detach_game`.
- If a change intentionally alters auto-close or handoff rules, update `CoordinatorLifecycle.tla` and re-run `/statechart` (or invoke `/maintain-formal-verification-skill`).
