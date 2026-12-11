---
name: overlay-pipeline
description: "Model-check Exile-GPUI's hidden HWND creation, native adopt, deferred placement, first show, and tray reconciliation. Use when changing overlay.rs, platform window placement, PanelVisibility, transient overlay placement, or tray labels and tooltip retries."
---

# Overlay pipeline

## Promises

| TLC rule | What it protects |
| --- | --- |
| `AdoptBeforePlacement` | Product windows enter the first placement path only after native initialization succeeds. |
| `FirstPlacementInForeground` | A panel that samples live foreground at entry skips placement if the game is already behind another app. |
| `RetriedMismatch` | The initial placement path gives a mismatched or unreadable rectangle a second attempt. |
| `VerifiedPlacementBeforeShow` | The first show uses the requested physical rectangle. A misplaced overlay can cover the wrong part of the game. |
| `LiveForegroundBeforeShow` | The first show uses the live foreground at the last decision point. A topmost overlay can otherwise appear above another app. |
| `ConfirmedMeansVisible` | A first show that fails and hides the window must leave it eligible to retry. Saving the success flag can suppress both a retry and a notice. |
| `TrayReflectsOwnedWindow` | After reconciliation of an attached, owned transient window, the tray offers its close action even if placement or show was deferred. |
| `NoQueuedPlacementAfterClose`, `NoOldPlacementOnReusedHwnd` | Closing removes the old placement while it is still in TLS. A later scheduled flush must not move a replacement with that old rectangle. |
| `LastRequestWins`, `PendingPlacementIsScheduled` | The newest request supplies the rectangle, and a pending TLS entry has a scheduled drain in the `request_place` scenario. |
| `NoEarlyTooltipRetry` | A failed tooltip update for the same status/game key waits until the retry deadline. |

## Coverage at `0689b05`

- `crates/platform/src/window.rs:60–62,80–144,181–288` covers the thread-local queue, native style and subclass adoption, queue replacement and draining, close/hide cleanup, physical rectangle reads, and topmost show failure. The model abstracts the native call outcomes.
- `crates/app/src/overlay.rs:17–19,397–445,448–455,466–473,489–551,569–615` covers hidden creation, native adoption, the one retry after measurement, close cleanup, and scheduled drains. `open_overlay` is the demo path used at `crates/app/examples/overlay_check.rs:266–298`. Its immediate `Ok` acknowledges hidden creation before detached native adoption. The detached task logs and closes on failure. The model starts with the product paths, whose adoption errors return to their opener or abort startup.
- `crates/app/src/app/coordinator/mod.rs:129,167–241,588–623`, `crates/app/src/app/coordinator/panels.rs:163–216,295–352,383–418`, and `crates/app/src/app/windows.rs:124–225,378–424,439–442` cover fixed-panel startup, cached foreground, desired versus applied visibility, and the separate live check used for transient panels.
- `crates/app/src/ui/anoints.rs:472–520,548–582`, `cheatsheets.rs:611–660,671–705`, and `map_tracker.rs:787–921,937–943` share the first-show result handling represented by `Anoints`. Map tracker uses a layout height when available and falls back to its normal rectangle. `notepad.rs:237–282,292–319` supplies the checked `Alarm` path. `toast.rs:359–451,458–528,794–809` supplies `Notice`, where layout size, requested rectangle, and reported first show are separate values.
- `crates/app/src/app/coordinator/panels.rs:42–77,94–122`, `coordinator/lifecycle.rs:210–246`, `coordinator/overlays.rs:112–120`, `coordinator/tray.rs:87–120`, `coordinator/qol.rs:33–41`, and `crates/app/src/tray.rs:47–153,298–365,381–409` cover tray updates. Overlay actions use changing labels derived from ownership. The debug and pinned-notepad checkmarks report toggles or eligibility. The status line is updated independently of the tooltip, whose success and retry state is keyed by status and game.

## Run

Use $statechart on `spec/OverlayPipeline.tla` with `spec/OverlayPipelineFlow.cfg` and `spec/view.mjs`. Copy the inputs into scratch and use a fresh output directory. The flow config shows the four product paths. The full config also checks the deferred-close and tooltip cases.

Run direct TLC from the repository root with `TLA2TOOLS` set. TLC 2.19 (rev `5a47802`) and Temurin 25.0.5.1 were used. `-continue` drains the queue despite invariant violations and can exit zero with findings. Read all invariant errors as well as the exit code.

```powershell
$overlaySpec = Resolve-Path .agents/skills/overlay-pipeline/spec
$overlayRun = Join-Path $env:TEMP ("overlay-pipeline-" + [guid]::NewGuid())
New-Item -ItemType Directory -Path $overlayRun | Out-Null
Copy-Item "$overlaySpec/OverlayPipeline.tla","$overlaySpec/OverlayPipeline.cfg" $overlayRun
Push-Location $overlayRun
try {
    java -cp "$env:TLA2TOOLS" tlc2.TLC -workers 1 -fp 0 -continue -config OverlayPipeline.cfg OverlayPipeline.tla
} finally {
    Pop-Location
}
```

## Findings

- **ConfirmedMeansVisible, 5 transitions.** Create hidden → adopt → queue → first placement matches → topmost show fails and hides the window. `window::show` logs the error, but Anoints sets `placed = Some(rect)` and reports first show. The next attempt at the same rectangle short-circuits. See `window.rs:240–267` and `anoints.rs:557–574`. Cheatsheets and map tracker share the branch at `cheatsheets.rs:682–697` and `map_tracker.rs:906–921`. A notice also starts its lifetime and sets `visible` after the logging wrapper returns (`toast.rs:439–449)).
- **LiveForegroundBeforeShow, 6 transitions.** Create hidden → adopt → game loses focus before the cached flag changes → queue → first placement matches → fixed panel calls show. The guide's desired flag comes from the cache, and the show callback checks the rectangle and topmost result with no fresh game foreground check. See `panels.rs:178–180,204–208,295–345` and `windows.rs:213–223,387–424`.
- **VerifiedPlacementBeforeShow, 6 transitions.** Create hidden → adopt → queue → first placement misses → correction also misses → the notice calls show while the game is still foreground. The correction has no final measurement check. If topmost succeeds the notice can show at the wrong rectangle. If topmost fails the same path also records a false first show. See `toast.rs:407–449`.

All three traces were replayed with the relevant Rust branches extracted into a scratch test and controlled foreground and Win32 outcomes. Full app and actual OS reproduction [미검증].

The product tray close label can legitimately appear before native visibility because it represents ownership, including after a failed measurement. The pinned-notepad and debug checkmarks correspond to toggles, so treating them as direct window observations introduces a false invariant. The draft's arbitrary close between batch take and apply also introduces a schedule absent from the normal single-thread drain. Synchronous native callbacks can occur during the drain, but no in-scope path was found that destroys and recreates a later batch member from those callbacks. The local vector has no generation check. Reentrant destruction and reuse require separate evidence.

## Bounds and maintenance

The toast batch checks live foreground before opening its windows and again after placement. It can continue to place after losing focus during opening. The four product profiles cover one first-show attempt each, one live foreground loss, up to two rectangle outcomes, and one tray reconciliation where applicable. They sample a valid nonzero rectangle. `Notice` begins with an eligible layout; its second rectangle is an observer in the model. The real caller never reads it. The foreground check and immediate show represent the last decision point together. OS focus changes between the sample and the native call, later repositions, later coordinator ticks, content/layout timing, failure duration, and the coordinator slot state machine are outside the bound.

`Deferred` explores one scheduled drain, two requests to one numeric HWND, a close before drain, and one optional reuse before drain. Multiple HWNDs, reentrant destruction or new placement, duplicate-task scheduling, repeated drains and native handle allocation are outside this scenario. `Tooltip` models one changed key and at most one eligible retry with a before/at-deadline distinction. Key changes, status priority, native tooltip contents, and wall time are outside the state space. The flow view folds equal-label transitions and terminal stutter. It preserves the focus-loss step on the shortest path.

Mutate scratch copies one at a time and check the affected rule. For rules already broken in the full model, use the `Alarm` profile to check dropping the final measurement, final foreground sample, or checked show return. Keep existing findings when the source still admits their traces. When covered code changes, replay the paths against that code and move the coverage commit only after confirming the model follows it. Use $maintain-formal-verification-skill for resynchronization.

