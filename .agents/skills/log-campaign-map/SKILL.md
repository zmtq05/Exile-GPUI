---
name: log-campaign-map
description: "Check Exile-GPUI log framing, campaign timing, and map-run identity with TLA+ and TLC. Use when changing LogReader or TailState, campaign timing, tracker pause and replay, or MapTracker area identity and name attribution."
---

# Log, Campaign Timer, and Map Tracker

Source baseline `0aee57b` plus the campaign timing and map identity fixes in the working tree. Recheck the Rust transitions when updating the model. Use `/maintain-formal-verification-skill` for routine resyncs.

## Run

Use `spec/LogCampaignMap.tla` and `spec/view.mjs` with `/statechart` to inspect invariant results and traces. Run TLC in a fresh temporary directory with `TLA2TOOLS` set to the TLC jar (verified with TLC 2.19 and Temurin Java 25).

```powershell
$spec = Join-Path $PWD '.agents/skills/log-campaign-map/spec'
$metadata = Join-Path $env:TEMP ("log-campaign-map-tlc-" + [guid]::NewGuid())
New-Item -ItemType Directory -Path $metadata | Out-Null
Copy-Item -LiteralPath "$spec/LogCampaignMap.tla","$spec/LogCampaignMap.cfg" -Destination $metadata
Push-Location -LiteralPath $metadata
try {
    java -cp "$env:TLA2TOOLS" tlc2.TLC -workers 1 -fp 0 -config LogCampaignMap.cfg LogCampaignMap.tla
} finally {
    Pop-Location
}
```

TLC exits 12 on the first invariant violation. For a mutation check, use a scratch config with `INIT Init`, `NEXT Next`, and one `INVARIANT` line naming the rule under test. Apply one mutation at a time.

## Coverage

| Source | Modeled behavior |
| --- | --- |
| `crates/platform/src/log_reader.rs` and `crates/core/src/log/tail.rs` | Pause generation parity, framing and dispatch across one reader pause/resume cycle, and discard of old partial framing on reset. |
| `crates/core/src/map_tracker.rs` | Same-key re-entry, replacement by a different key, clock stop and re-entry, manual finish, cached seeded finishes, a generation-bound name latch, three successive fresh maps with delayed names and town visits, reminders, and CSV draining. Rust caches the latest 64 finished seeded instances in FIFO order. A visit to a cached completed instance settles and suspends the retained run. The seeded cache scenario uses two keys and does not reach eviction. |
| `crates/core/src/timer.rs`, `crates/app/src/session/campaign.rs`, and `crates/app/src/app/coordinator/tray.rs` | Campaign start, manual stop and resume, act advance, final completion, direct core elapse, foreground priming, and the tray log pause. The pause closes the current sample interval. Samples during pause cannot accrue time or prime a new interval. Outside the model, a start-area guide pause stops the campaign clock and blocks both toggle and reset until the guide resumes. |
| `crates/app/src/app/coordinator/map_tracker.rs` and `crates/app/src/app/pumps.rs` | Replay gates by attachment and observation cutoff. The map path also gates by pause and consumes departure foreground inputs and applicable pause toggles. Campaign replay applies retained session logs and only offers matching on-time observations to the campaign clock. Both drains replay on-time pause toggles independently. Campaign replay has separate FIFO scenarios with an act split while paused and with resume followed by a foreground sample. |

## Findings

TLC explored 572 distinct states, generated 2,278 states, and exited 0 with all eleven configured invariants. Each mutation below failed its corresponding invariant independently with exit 12.

| Invariant | Behavior checked and mutation |
| --- | --- |
| `CampaignClockHonorsLogPause` | Samples accrue no time during the tray pause or across resume. Bypass the pause gate in `CampaignForeground`, or preserve priming on pause in `CampaignLogPause`. |
| `CampaignReplayHonorsCutoff` | Late log and foreground observations cannot sample the departing clock. Remove either kind from the cutoff in `campaignBeforeClose`. |
| `CoreTimerRejectsInactiveElapse` | Direct elapse rejects both unstarted and finished timers. Remove either timer-state check in `CoreElapse`. |
| `FinishedSeededMapNeverReopens` | A manually finished seeded map stays closed across other runs within the cache window. Clear `completed` on each fresh generation, or bypass membership in `suppressed`. |
| `NameLatchMatchesCurrentRun` | An accepted name must have a latch for the current generation. Bypass the generation comparison in `EnterName`. |
| `CachedVisitSuspendsRetainedRun` | Visiting a cached finished instance suspends the retained run. Remove the Outside transition or preserve the running and primed clock. |
| `CampaignReplayHonorsQueuedPause` | The pause/split trace records 2 seconds total with a split at 2. The pause/resume trace records 6 seconds total with a split at 3. Skip the pause, skip the resume, or accept the toggle observed after cutoff. |

`NoClockTickWhileInactiveOrPaused`, `NoCrossGenerationPartialLine`, `CachedSeededInstanceStaysClosed`, and `MapReplayHonorsCutoff` also passed with the updated model.

## Known limitations

`AwaitingNameMatchesCurrentRun` is excluded from the default config. `AreaEntered` carries only a localized name. The data pack maps area IDs to English and Korean names, which are shared across instances of the same area. A matching name therefore cannot establish the seed or run generation. The latch comparison only guards the generation that armed the latch. It can accept a delayed name when a fresh latch is present.

- `NameOriginAfterTown` fails on A generated, leave for town, B generated, then A's late name. The town transition clears A's latch and B arms a new one.
- `NameOriginAfterThirdGeneration` fails on A generated, B generated, discard A's late name, C generated, then B's late name. Discarding A's name consumes the outstanding latch and C arms a new one.

Each origin rule reproduces its counterexample with exit 12 when run separately. The natural in-game delivery order remains unverified.

`FinishedUnseededInstanceNeverReopens` is explicitly excluded in the default config. Re-enabling it alone reproduces the counterexample with exit 12. The parser supplies area and level plus an optional seed. A generation for the same area and level with no seed can describe either an old instance or a new one. The tracker still allows it to open a run.

## Bounds

The model runs independent scenarios with up to three map runs, two seeded keys, one seedless key, one reader pause/resume cycle, and one representative cutoff input or a fixed FIFO pause/split or pause/resume trace per teardown. The name scenario allows up to three successive fresh generations and intervening town visits, with at most one first name notice per generation. Notice origin is trace metadata. Clock samples abstract intervals with recent input, including a foreground-loss edge. The model abstracts matching Finish Current commands and eligible mechanics. The chart groups map, outside, and paused locations with a retained run under Map run open.

Review the Rust source for side-area configuration, timer settings and save state, idle deadline arithmetic, startup scanning, oversized lines, channel backpressure, check-to-send races, exact rotating-file I/O, stale UI actions, full FIFO teardown ordering, and durable CSV writes.
