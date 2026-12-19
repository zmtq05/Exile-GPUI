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
| `RetryFailedMove`, `SkipVerifiedMove` | For visible gem links, gem cutting and notices, the next identical request retries a failed, mismatched or unreadable move and skips a verified move. |
| `LiveForegroundBeforeShow` | The first show uses the live foreground at the last decision point. A topmost overlay can otherwise appear above another app. |
| `ConfirmedMeansVisible` | A first show that fails and hides the window must leave it eligible to retry. Saving the success flag can suppress both a retry and a notice. |
| `TrayReflectsOwnedWindow` | After reconciliation of an attached, owned transient window, the tray offers its close action even if placement or show was deferred. |
| `NoQueuedPlacementAfterClose`, `NoOldPlacementOnReusedHwnd` | Closing removes the old placement while it is still in TLS. A later scheduled flush must not move a replacement with that old rectangle. |
| `LastRequestWins`, `PendingPlacementIsScheduled` | The newest request supplies the rectangle, and a pending TLS entry has a scheduled drain in the `request_place` scenario. |
| `NoEarlyTooltipRetry` | A failed tooltip update for the same status/game key waits until the retry deadline. |

## Coverage

- `crates/platform/src/window.rs:60–62,80–144,181–288` covers the thread-local queue, native style and subclass adoption, queue replacement and draining, close/hide cleanup, physical rectangle reads, and topmost show failure. The model abstracts the native call outcomes.
- `crates/app/src/overlay.rs:17–19,397–445,448–455,466–473,489–551,569–615` covers hidden creation, native adoption, the one retry after measurement, close cleanup, and scheduled drains. `open_overlay` is the demo path used at `crates/app/examples/overlay_check.rs:266–298`. Its immediate `Ok` acknowledges hidden creation before detached native adoption. The detached task logs and closes on failure. The model starts with the product paths, whose adoption errors return to their opener or abort startup.
- `crates/app/src/app/coordinator/mod.rs:129,167–241,588–623`, `crates/app/src/app/coordinator/panels.rs:163–216,295–352,383–418`, and `crates/app/src/app/windows.rs:124–225,378–424,439–442` cover fixed-panel startup, cached foreground, desired versus applied visibility, and the separate live check used for transient panels.
- First-show handling in `anoints.rs:548`, `cheatsheets.rs:671`, and `map_tracker.rs:877` records placement after `try_show` succeeds. The model represents these callers with `Anoints`. Map tracker uses a layout height when available and falls back to its normal rectangle. `notepad.rs:292` supplies the checked `Alarm` path.
- `Gem` covers the shared placement contract of `GemLinksWindow::place` in `crates/app/src/ui/gem_links.rs` and `GemCutWindow::place` in `crates/app/src/ui/gem_cut.rs`. `Notice` covers one eligible window in `NoticeWindows::sync` in `crates/app/src/ui/toast.rs`. Notice lifetime starts on successful first show. Both profiles check the final measured rectangle before first show and model whether a later placement is remembered for the next refresh.
- `crates/app/src/app/coordinator/panels.rs:42–77,94–122`, `coordinator/lifecycle.rs:210–246`, `coordinator/overlays.rs:112–120`, `coordinator/tray.rs:87–120`, `coordinator/qol.rs:33–41`, and `crates/app/src/tray.rs:47–153,298–365,381–409` cover tray updates. Overlay actions use changing labels derived from ownership. The debug and pinned-notepad checkmarks report toggles or eligibility. The status line is updated independently of the tooltip, whose success and retry state is keyed by status and game.

## Run

Use $statechart on `spec/OverlayPipeline.tla` with `spec/OverlayPipelineFlow.cfg` and `spec/view.mjs`. Copy the inputs into scratch and use a fresh output directory. The flow config shows first show for five product profiles (`MoveProfiles = {}`). The full config also checks visible moves, deferred close and tooltip retries.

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

- **ConfirmedMeansVisible.** A failed native show leaves the initial show eligible to retry. The model records confirmation only on native success.
- **LiveForegroundBeforeShow.** Fixed panels use cached foreground for desired visibility, measure placement, then sample live foreground immediately before the native show. If focus was lost, the show callback returns false and leaves the panel eligible to retry. See `panels.rs` (`sync_panels`) and `windows.rs` (`show_panel`, `confirm_panel_placement`).
- **VerifiedPlacementBeforeShow.** A final mismatch or unreadable rectangle defers first show. In scratch, allowing `Gem` through `CanShow` without a match reproduces the six-transition violation after `FlushRetry`.
- **RetryFailedMove / SkipVerifiedMove.** In separate scratch copies of the full model, setting `cachedNew` unconditionally to `TRUE` for `Gem` or `Notice` reproduces the previous failure: show A, fail to move to B, then skip B on the next refresh. Setting it unconditionally to `FALSE` repeats even a verified move. TLC reports each violation at `RepeatRequest` after seven transitions.

Both TLC configurations passed with `SkipLiveCheck = {}`. In a scratch config, set `SkipLiveCheck = {"Fixed"}` to reproduce the six-transition `LiveForegroundBeforeShow` counterexample in either configuration. In-game focus changes and native show failures [미검증].

The product tray close label can legitimately appear before native visibility because it represents ownership, including after a failed measurement. The pinned-notepad and debug checkmarks correspond to toggles, so treating them as direct window observations introduces a false invariant. The draft's arbitrary close between batch take and apply also introduces a schedule absent from the normal single-thread drain. Synchronous native callbacks can occur during the drain, but no in-scope path was found that destroys and recreates a later batch member from those callbacks. The local vector has no generation check. Reentrant destruction and reuse require separate evidence.

## Bounds and maintenance

The toast batch checks live foreground before opening its windows and again after placement. It can continue to place after losing focus during opening. The five product profiles cover one first-show attempt each, one live foreground loss, up to two initial rectangle outcomes, and one tray reconciliation where applicable. They start with an eligible layout and a valid nonzero rectangle. The foreground check and immediate show represent the last decision point together.

For `Gem` and `Notice`, the full model continues after successful show at A with one move to a different rectangle B and one more eligible refresh requesting B. `Reposition` abstracts the final outcome after any immediate correction. `cachedNew` distinguishes B from any other cache state. `RepeatRequest` checks the placement decision, not eventual native success. The window stays visible and foreground remains eligible. Changes back to A, further moves, hide/raise, Alt and hook handling, layout timing, OS focus changes between sampling and show, and coordinator scheduling are outside the bound. The essence table uses a separate asynchronous placement path and is not modeled.

`Deferred` explores one scheduled drain, two requests to one numeric HWND, a close before drain, and one optional reuse before drain. Multiple HWNDs, reentrant destruction or new placement, duplicate-task scheduling, repeated drains and native handle allocation are outside this scenario. `Tooltip` models one changed key and at most one eligible retry with a before/at-deadline distinction. Key changes, status priority, native tooltip contents, and wall time are outside the state space. The flow view folds equal-label transitions and terminal stutter. It preserves the focus-loss step on the shortest path.

Mutate scratch copies one at a time and check the affected rule. Replay the source path when covered code changes and update the model to match.

