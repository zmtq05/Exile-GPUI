---
name: wheel-paste-acquire
description: "Model-check Exile-GPUI search and vendor wheel paste, worker cancellation, acquire-popup presentation and input, and quest reward capacity. Use when changing Cursor, WheelSession, PasteState, PasteWorker, ShownPurchase, AcquireWindow, or offer_capacity."
---

# Wheel paste and acquire popup

## Promises

| TLC rule | What it protects |
| --- | --- |
| `CursorWithinViewBounds` | Every pending or active cursor stays inside the entry snapshot that will render it, including the cursor used to skip oversized text. |
| `PendingHasJob` | Every pending request points to a modeled worker job or undelivered result. |
| `OnlyCurrentPasteResult` | Only a matching, current, successful paste can advance the wheel. |
| `NoCancelledSend` | At the modeled send decision, the target is foreground and the worker has not observed cancellation. |
| `NoStaleWheelClobber` | A delayed wheel-end leaves newer wheel state and unrelated direct pastes intact. |
| `NoDigitsWhileHidden` | A hidden acquire popup leaves the game's number keys available. |
| `NoStaleOrHiddenPurchaseCommit` | A current automatic acquisition is recorded once, after successful native presentation. |
| `OnlyCurrentPopupInput` | A checkbox edit belongs to the currently placed and confirmed popup, foreground epoch, view and area. |
| `CheckedMatchesAcquired` | A successful popup toggle keeps the checkbox and acquisition record in agreement while the confirmed popup is live. |
| `OfferReservedAtMostOnce` | Two outstanding gems cannot each reserve the same quest reward. Acquired and skipped gems do not consume capacity. |

## Coverage at `0689b05`

- `crates/core/src/search_strings.rs:68–98,424–502` defines the cursor, range, rendering and movement. `crates/app/src/paste.rs:922–939` moves against the retained selection. `crates/app/src/omni/paste.rs:219–372` clones the entry, queues snapshots, skips oversized text and processes outcomes.
- `crates/app/src/omni/mod.rs:271–285,399–409,425–448` covers view invalidation, foreground loss, wheel-end and pending state. `crates/app/src/omni/paste.rs:45–129,176–216` covers purchase snapshots, result matching and clearing on area changes or wheel-end. `crates/app/src/app/pumps.rs:576–592` invalidates before replacing the search list.
- `crates/app/src/paste.rs:288–321,408–488,573–675` covers worker admission, wheel tickets, cancellation and successful delivery. `crates/app/src/app/coordinator/menu/search.rs:67–79,146–160` routes epochs to the worker and foreground state. `crates/platform/src/hook/mode.rs:132–158` ends the hook token before publishing the notification.
- `crates/app/src/app/coordinator/menu/omni_input.rs:135–223` opens the window hidden, handles paste results, and forwards accepted checkbox edits. `crates/app/src/omni/paste.rs:15–41,131–173` checks freshness, presentation receipt, duplicate confirmation and input. `crates/app/src/app/coordinator/panels.rs:210–271` places, confirms and hides or closes the popup.
- `crates/app/src/ui/acquire_popup.rs:83–118,175–195,381–430,448–616` covers initial checkbox state, placement, drag, and digit publication. The model represents the initial placement gate. Drag geometry and persistence are outside its scope. `crates/platform/src/window.rs:239–287` shows the native error and hide boundary.
- `crates/platform/src/hook/thread.rs:210–212`, `hook/keyboard.rs:170–175,274–275`, `hook/dispatch.rs:725–740`, `crates/app/src/app/pumps.rs:385–417` and `crates/app/src/app/coordinator/menu/overlay_inputs.rs:361–381` connect digit ownership to a generation-checked input. The abbreviated `hook/` paths are under `crates/platform/src/`.
- `crates/app/src/session/edits.rs:328–345,356–393` applies acquisition changes. `crates/core/src/acquire.rs:165–172,193–248,256–280,293–353` selects vendor targets and allocates one quest reward per offer.

## Run

Use $statechart with `spec/WheelPasteAcquire.tla` and `spec/view.mjs`. Use `spec/WheelPasteAcquire.cfg` for verification and `spec/WheelPasteAcquireFlow.cfg` for the bounded overview. The view folds steps that retain the same operator label. The shortest paths retain worker acceptance, send and initial placement.

Direct TLC from the repository root with `TLA2TOOLS` set to the JAR. The recorded run used TLC 2.19, revision `5a47802`, and Temurin 25.0.5.1. Exit 12 is an invariant violation. Flow with `-continue` reports both violations and exhausts its queue. Inspect the log even when that invocation exits 0.

```powershell
$wheelSpec = Resolve-Path .agents/skills/wheel-paste-acquire/spec
$wheelRun = Join-Path $env:TEMP ("wheel-paste-acquire-" + [guid]::NewGuid())
New-Item -ItemType Directory -Path $wheelRun | Out-Null
Copy-Item "$wheelSpec/*" $wheelRun
Push-Location $wheelRun
try {
    java -cp "$env:TLA2TOOLS" tlc2.TLC -workers 1 -fp 0 -config WheelPasteAcquire.cfg WheelPasteAcquire.tla
    java -cp "$env:TLA2TOOLS" tlc2.TLC -workers 1 -fp 0 -continue -config WheelPasteAcquireFlow.cfg WheelPasteAcquire.tla
} finally {
    Pop-Location
}
```

For the full sweep on this TLC revision, check each known violation with $statechart and run direct TLC again using a scratch config that omits the two reported rules. The full `-continue` run can hit `ArrayIndexOutOfBoundsException` while reporting repeated violations. The separate full sweep leaves the transition relation and all bounds intact. Its result covers all other invariants and TLC's deadlock check. The chart tool caps full reruns after the first violation at 100,000 distinct states.

## Findings

**U-01 · `NoDigitsWhileHidden` · 6 transitions.** 1. Select the vendor search paste. 2. The worker accepts it. 3. The paste is sent. 4. The result opens a hidden acquire window. 5. Initial placement succeeds. 6. Digit ownership is published while the window is hidden. The hook can sample that publication and consume an eligible digit. When topmost placement fails, the window is hidden again and the reservation can persist until cleanup. See `acquire_popup.rs:458,531–547,583–615`, `hook/keyboard.rs:170–175`, `hook/dispatch.rs:725–740` and `window.rs:239–287`.

**A-21 · `NoStaleOrHiddenPurchaseCommit` · 8 transitions.** 1–6. Follow U-01 with a writable slot and act 2 or later. 7. The native show fails to set topmost, re-hides the window and returns through a logging-only wrapper. 8. The foreground check succeeds, `ShownPurchase` is issued and the current purchase is recorded. See `window.rs:239–266`, `omni/paste.rs:25–40,132–151`, and `coordinator/panels.rs:236–246`. A paste result alone only prepares the popup.

A scratch Rust test ran the source bodies of `change_visibility`, `ShownPurchase::present` and `PasteState::popup_shown` with a stub acquisition store and an injected native show failure. It observed digit publication before visibility and the subsequent hidden commit. Live Win32 failure and an in-game swallowed digit [미검증].

- **C-12:** The wheel uses the original owned entry and search reload clears the foreground cursor. Mixing the old cursor with the new list would be model drift. See `omni/paste.rs:234–246,285–299,326–346` and `pumps.rs:576–585`.
- **A-20/W-15:** The foreground wheel, each pending wheel snapshot and the worker mode compare epochs. A wheel end preserves epoch-less direct requests. See `omni/paste.rs:205–216` and `paste.rs:319–321,590–598`.
- **U-03:** The coordinator applies the session edit first, then flips the view only for `Ok(true)`. Dropping the view update creates divergence in the mutation. `AcquireWindow::toggle` discards the fallible GPUI result, so failure would leave the session edit applied. Reachability of that failure on a live current window [미검증]. See `coordinator/menu/omni_input.rs:196–223` and `acquire_popup.rs:192–195,501–505`.

## Bounds and exclusions

Full runs separate search, purchase and offer scenarios. The search case admits three requests plus one extra scroll for overlapping old and new wheel epochs. The purchase case admits two requests. The outstanding work and result FIFO holds at most two requests. A scenario can have one list/view/area change or one foreground-loss episode. Strings use three entries with one oversized entry, vendor strings use two chunks, and the number template uses 5–6. The purchase case models one representative row, successful and failed initial creation/placement, native show outcomes, act 1 versus later acts and permission failure at edit time. The offer case models two candidates competing for a single offer with acquired/skipped exclusion. Flow omits changes, focus loss and offer allocation, and limits the outstanding FIFO to one.

The model folds cancellation generations into job flags, coalesces admission failures, and treats the final worker check and send decision as one step. It excludes the native check-to-send interval, wraparound, mixed search/vendor sequences, competing digit owners, real hook queue saturation, GPUI window update errors, drag geometry and persistence, and full PoB candidate ranking. Deadlock checking includes a wait action because the operator can stop providing input.

Run mutations only on scratch copies. The checks have detected cursor-bound removal, each of the three wheel-end guard changes, stale or failed result acceptance, pending removal omission, cancelled send, mismatched popup or foreground epoch input, a dropped checkbox acknowledgement, repeated confirmation, missing digit revocation, and both offer capacity guard changes. A synthetic boundary probe isolates input guards that overlap with scheduling guards. Compare each new counterexample to the source and replay it before moving the sync commit. Use $maintain-formal-verification-skill for later synchronization.
