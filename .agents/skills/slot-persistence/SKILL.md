---
name: slot-persistence
description: "Model-check Exile-GPUI slot imports, dirty snapshots, save acknowledgements, slot deletion and reuse, and SaveQueue shutdown and partial CSV retries. Use when changing SlotBank, Session slot edits or imports, enqueue_slots, SaveTracker, SaveQueue, or graceful_quit."
---

# Slot persistence

## Promises

| TLC rule | What it protects |
| --- | --- |
| `NoStaleImportApplied` | Only the current import request for the slot lifetime and reservation can apply. An older result could install the wrong build in a reused slot. |
| `RemovalNeverDeletesRecreatedSlot` | An older removal can neither supersede the replacement's queued snapshot nor remove its newer on-disk write. Reversing the enqueue order can leave a live slot with no file. |
| `NoStaleSaveDoneAccepted` | Only the latest generation for the path and current slot epoch can affect foreground save handling. An old error could otherwise be shown for the replacement slot. |
| `CleanSlotMatchesDiskOrInFlight` | After an accepted write failure in the current slot epoch, a clean slot's current contents must be on disk, queued, running, or covered by the current write's result awaiting delivery. The foreground resolves that last case when it handles the acknowledgement. |
| `ShutdownDrainsAllFinalWrites` | The worker attempts the final slot snapshot and drains pending work, including the eligible shutdown retry, before join returns. An I/O failure may still leave a snapshot unsaved. |
| `PartialCsvResumesOnlyAtMatchingPrefix` | A retry uses a previously written byte offset only when the file still matches. Seeking past a mismatched prefix can skip bytes and corrupt a row. |

## Coverage at `ea0afc1` with the V-13 fix

- `crates/app/src/slots.rs` (`SlotLifetime`, `SaveRetry`, `SlotBank::snapshots`) and `crates/app/src/session/mod.rs` (slot imports, deletion, and save handling) cover epoch changes, import reservation and completion, retirement, last-slot replacement, and regular and final snapshots. An import into the same slot epoch keeps its retry state. `crates/app/src/session/edits.rs:58` is one example of a foreground edit that marks the slot dirty.
- `crates/app/src/app/startup.rs:128–150` drains removals before requesting snapshots. `crates/app/src/save_queue.rs:147–352` covers per-path generations, pending operation replacement, generation/epoch acknowledgement checks, worker drain, and the single retry pass.
- `crates/app/src/save_queue.rs:26–143` covers partial CSV writes. A matching file resumes at the byte offset and extends the payload with newly batched rows. A mismatch discards the cursor and builds a fresh append against the current file length. An I/O error during the check fails the attempt and retains the partial batch.
- `crates/app/src/app/coordinator/lifecycle.rs` (`drain_save_and_notices`, `poll_campaign_timer`, `graceful_quit`) handles acknowledgements, wakes the save observer when an idle retry becomes due, and waits for the worker at quit. `SaveTracker::current_slot` checks generation and epoch before a result can change retry state. `crates/app/src/app/mod.rs:306–320` routes shutdown through `enqueue_slots(..., true)`.

## Run

Use /statechart to read each result for `spec/SlotPersistence.tla` with `spec/view.mjs`, writing outputs outside the repository. Use `spec/SlotPersistence.cfg` for verification and `spec/SlotPersistenceFlow.cfg` for the smaller visualization. The flow chart folds state-preserving steps and hides the quit arrow while a failed write awaits delivery.

Direct TLC from the repository root with `TLA2TOOLS` pointing to the JAR. The recorded run used TLC 2.19 (rev `5a47802`) and Temurin 25.0.5.1.

```powershell
$slotSpec = Resolve-Path .agents/skills/slot-persistence/spec
$slotRun = Join-Path $env:TEMP ("slot-persistence-" + [guid]::NewGuid())
New-Item -ItemType Directory -Path $slotRun | Out-Null
Copy-Item "$slotSpec/SlotPersistence.tla","$slotSpec/SlotPersistence.cfg" $slotRun
Push-Location $slotRun
try {
    java -cp "$env:TLA2TOOLS" tlc2.TLC -workers 1 -fp 0 -config SlotPersistence.cfg SlotPersistence.tla
} finally {
    Pop-Location
}
```

## Finding V-13

Before the fix, a failed write could leave the slot clean after its snapshot. A matching failure now restores `dirty` and sets a three-second retry deadline. The existing one-second coordinator tick can wake the save observer when a retry is due, even while the campaign timer is idle. Normal notifications respect the deadline and the in-flight retry. Only the first failure in a streak displays an error. An accepted success or a new slot epoch clears retry state. Shutdown bypasses the deadline for its final snapshot and logs failures after the worker joins.

The invariant keeps an accepted failure in scope across later write generations for the same epoch, including the shutdown join. If a later write finishes before its acknowledgement is delivered, its current completion covers the slot until foreground handling observes the result. An accepted failure clears that coverage and must restore `dirty`.

TLC 2.19 with one worker and fingerprint polynomial 0 exited 0 for both configs. The full config reached 33,817 distinct states at depth 35. The flow config reached 352 at depth 25. In scratch copies with only the dirty restoration removed, both configs violated `CleanSlotMatchesDiskOrInFlight` at the first failure acknowledgement, with exit 12 and depth 6. Live app reproduction [미검증].

## Bounds and maintenance

The full config explores one writable slot path in each slot scenario, with up to two edits for generation overlap or one retirement and up to two import requests for slot reuse. Both configs use the TLC state constraint `BoundedGenerations`, which prunes live states above generation three for the full edit scenario, two for the flow edit scenario, and five for slot reuse. The actions and invariant have no generation cutoff. TLC explores shutdown from in-bound live states, with later live generations outside this check. Reuse includes both the immediate default replacement of the final slot at number 1 and recreation through a new-slot import. The worker can take the removal between the foreground's two enqueues. Delivery to the foreground is a separate FIFO event. An abrupt exit ends the model before final saves. The shutdown invariant checks completion at join under terminating I/O.

`RetryDue` abstracts the polling tick at or after the deadline. The model checks reachable safety states, with no fairness or elapsed-time guarantee for ticks and no model of notice rendering. Rust checks and source review cover the deadline and first-failure notice decision.

The CSV scenario represents one path, a first failure at one representative byte offset, one optional newer row, and one shutdown retry pass. It samples identity, size, reopen, prefix and read-error outcomes. Multi-path scheduling, simultaneous CSV reset or replacement, OS atomicity, arbitrary byte sequences, and game behavior are outside the model. The flow config restricts the schedule and inputs for presentation.

Scratch mutations verified that TLC detects accepting a retired or superseded import, enqueuing the snapshot before its old removal, ignoring the save generation, joining with queued work, and resuming over a mismatched CSV prefix. When updating the skill, replay any new trace against the Rust code and rerun representative mutations. Move the sync commit forward only after confirming the model describes the new source. Use /maintain-formal-verification-skill for subsequent synchronization.
