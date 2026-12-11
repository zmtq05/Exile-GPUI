---
name: log-campaign-map
description: "Check Exile-GPUI log framing, campaign timing, and map-run identity with TLA+ and TLC. Use when changing LogReader or TailState, campaign timing, tracker pause and replay, or MapTracker area identity and name attribution."
---

# Log, Campaign Timer, and Map Tracker

Sync commit `0689b05`. Check the affected Rust transitions against the model before moving this commit forward. Use `/maintain-formal-verification-skill` for routine resyncs.

## Run

Inspect the invariant results and shortest traces with `/statechart`. Use `spec/LogCampaignMap.tla` and `spec/view.mjs` from this skill and a fresh output directory outside the checkout.

From the repository root, with `TLA2TOOLS` set to the TLC jar (verified with TLC 2.19 and Temurin Java 25):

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

TLC exits 12 on the first invariant failure. Inspect each rule with `/statechart`, or select individual invariants in a scratch config. A trace is a sequence of model states. For instance, a depth of four shows three transitions after initialization.

## Coverage record

| Source at the sync commit | Modeled behavior |
| --- | --- |
| `crates/platform/src/log_reader.rs` `set_paused`, `seek_tail`, `read_chunk`, `dispatch_chunk` | Odd generation blocks delivery, a captured even generation must still match at dispatch, and a partial from an older generation is consumed through its delimiter. Rotation drains the outgoing file before resetting framing for the replacement. Truncation or a mismatched checkpoint also discards the old framing. |
| `crates/core/src/log/tail.rs` `next_offset`, `on_bytes` | Track whether there is an unfinished line, its original generation, and the effect of seeking back to zero. |
| `crates/core/src/map_tracker.rs` `on_log`, `on_log_paused`, `sample`, `finish_active_generation`, `finalize_active` | Equal area and optional seed resume the existing run, a different key replaces it, fresh runs arm the name latch, and the next name consumes it. Model the outside clock stop, pause and re-entry, a reminder per eligible run, the single completed-seed marker, and CSV draining. |
| `crates/core/src/timer.rs` `CampaignClock::{sample,stop}`, `CampaignTimer::{start,enter_area,elapse}`; `crates/app/src/session/campaign.rs` `toggle_campaign_timer`, `sample_campaign_timer`, `campaign_enter_area` | Manual start, pause and resume, ordinary act advance, final act completion and clock stop, foreground priming, and direct elapsed-time addition. |
| `crates/app/src/app/coordinator/map_tracker.rs` `accepts_tracker_input`, `finish_departing_tracker`, `toggle_tracker_log_pause`; `crates/app/src/app/pumps.rs` `apply_sampled_log_event`, `drain_departing_campaign`; `crates/app/src/app/coordinator/tray.rs` `sync_log_pause` | Map replay gates by attachment, pause state, and observation cutoff. Matching departing foreground inputs and consumed pause toggles are removed, and log inputs are retained by the map drain. Campaign replay still applies session logs and selects samples by attachment ID. A tray log pause does not stop the campaign clock. |

## Safety rules

| Invariant | Operator expectation |
| --- | --- |
| `NoClockTickWhileInactiveOrPaused` | A paused, outside, or absent map accrues no time. A manually paused, unstarted, or completed campaign accrues no time through the session path. A foreground-loss sample may close the prior foreground interval. |
| `NoCrossGenerationPartialLine` | A dispatched line cannot join bytes across a reader pause or resume. |
| `CachedSeededInstanceStaysClosed` | A repeat of the completed seeded map is suppressed while its marker is cached. |
| `MapReplayHonorsCutoff` | Map replay cannot apply a departing input observed after cutoff. |
| `FinishedSeededMapNeverReopens` | A manually finished seeded instance stays closed even across a different run. |
| `FinishedUnseededInstanceNeverReopens` | A repeat of the same manually finished seedless instance stays closed. |
| `AwaitingNameMatchesCurrentRun` | A delayed name from an earlier run cannot replace the current map name. |
| `CampaignClockHonorsLogPause` | Campaign elapsed time stays fixed during the tray log pause. |
| `CoreTimerRejectsInactiveElapse` | An unstarted campaign timer rejects direct elapsed-time addition. |
| `CampaignReplayHonorsCutoff` | A departing campaign sample is bounded by the same observation cutoff as map replay. |

## Expected findings at 0689b05

- Finish seeded map A, generate B, then generate A with the original seed. Starting B clears `completed_instance` so A opens again. The immediate repeat is still suppressed.
- Finish a seedless map, then generate the same area with no seed. The finished marker is absent, so a new run opens. The event stream cannot distinguish a duplicate observation from a genuinely new seedless instance.
- Generate A, generate a different B, then deliver a nonempty distinct name belonging to A. B takes the name and consumes its latch. The model preserves FIFO delivery and treats name origin as metadata for the assertion. It assumes the producer can emit a late name. A naturally occurring game sequence still needs verification.
- Start the campaign clock and leave it running during tray log pause. Foreground samples can still credit time. The manual timer pause stops the clock separately.
- Call core `elapse` with positive duration before starting the timer. It credits the duration. The normal session path obtains elapsed time from the running clock.
- Let a matching departing `AreaGenerated` arrive during teardown with an observation after cutoff. The campaign drain samples it before the final cutoff sample. The tracker drain skips it.

The first four safety rules in the table pass within the bounds. For mutation checks, copy the module and config outside the repo and enable only the invariant under test. Remove the partial-generation delimiter discard for `NoCrossGenerationPartialLine`, bypass the cached marker comparison for `CachedSeededInstanceStaysClosed`, or remove the map cutoff condition for `MapReplayHonorsCutoff`. Restore each guard and confirm its baseline passes.

## Bounds

The model runs independent bounded scenarios with up to three runs, two seeded keys, one seedless key, one pause/resume reader cycle, and one representative teardown input at a time. Clock samples abstract an interval with recent input, including a foreground edge. The log scenario separates framing from dispatch to allow a pause between them. The map scenario abstracts a matching Finish Current command and a known eligible mechanic for reminder production. The chart groups in-map, outside, and paused states with a retained run under Map run open. It omits the redundant seeded-reopen arrow when B has also been finished. CSV, reminders, and unchanged clock samples stay in the model.

Inspect the Rust source for disabled side-area tracking, timer settings and save state, idle deadline arithmetic, startup scanning, oversized lines, channel backpressure, check-to-send races, exact rotating-file I/O, stale UI actions, full FIFO teardown ordering, and durable CSV writes. Replay any new trace through the affected Rust calls before changing a rule.