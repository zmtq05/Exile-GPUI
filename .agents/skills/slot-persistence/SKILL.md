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
| `CleanSlotMatchesDiskOrInFlight` | Once the current write has failed and its result has been accepted, a clean slot's current contents must be on disk or covered by a queued or in-flight write. Otherwise the app can lose the edit if it exits abruptly. |
| `ShutdownDrainsAllFinalWrites` | The worker attempts the final slot snapshot and drains pending work, including the eligible shutdown retry, before join returns. An I/O failure may still leave a snapshot unsaved. |
| `PartialCsvResumesOnlyAtMatchingPrefix` | A retry uses a previously written byte offset only when the file still matches. Seeking past a mismatched prefix can skip bytes and corrupt a row. |

## Coverage at `0689b05`

- `crates/app/src/slots.rs:65–85,160–314` and `crates/app/src/session/mod.rs:499–639` cover lifetime, import reservation and completion, retirement, last-slot replacement, and regular and final snapshots. `crates/app/src/session/edits.rs:58` is one example of a foreground edit that marks the slot dirty.
- `crates/app/src/app/startup.rs:128–150` drains removals before requesting snapshots. `crates/app/src/save_queue.rs:147–352` covers per-path generations, pending operation replacement, generation/epoch acknowledgement checks, worker drain, and the single retry pass.
- `crates/app/src/save_queue.rs:26–143` covers partial CSV writes. A matching file resumes at the byte offset and extends the payload with newly batched rows. A mismatch discards the cursor and builds a fresh append against the current file length. An I/O error during the check fails the attempt and retains the partial batch.
- `crates/app/src/app/coordinator/lifecycle.rs:287–352,523–571` handles acknowledgements and waits for the worker at quit. `crates/app/src/app/mod.rs:306–320` routes shutdown through `enqueue_slots(..., true)`.

## Run

Use /statechart to read each result for `spec/SlotPersistence.tla` with `spec/view.mjs`, writing outputs outside the repository. Use `spec/SlotPersistence.cfg` for verification and `spec/SlotPersistenceFlow.cfg` for the smaller visualization. The flow chart folds state-preserving steps and hides the quit arrow while a failed write awaits delivery. The counterexample retains the worker dequeue step.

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

TLC finds `CleanSlotMatchesDiskOrInFlight` failing in five transitions. The other five invariants and TLC's deadlock check hold in the full model.

1. An edit changes a writable slot and sets `dirty = true`.
2. `SlotBank::snapshots(false)` serializes the update and clears `dirty` before disk I/O. `enqueue_slots` queues the bytes and records generation `g` and the slot's epoch. See `slots.rs:299–310` and `startup.rs:135–149`.
3. The worker removes the queued write for `g` and attempts it.
4. The disk write fails before committing the new bytes. The worker sends `SaveDone(Err)`. The failed slot JSON operation leaves no retry entry. See `save_queue.rs:234–236,278–282`.
5. `SaveTracker` accepts `g` for the current epoch. The coordinator displays the error and leaves the slot clean. The disk still holds the prior content and no queued or in-flight write covers the edit. See `lifecycle.rs:329–348`.

An ordinary dirty-only flush skips this slot until a new edit marks it dirty. A graceful quit takes a fresh snapshot of all writable slots, so a successful final write can recover the edit. An abrupt exit loses the unsaved edit. The trace was checked against the source. Live app reproduction [미검증].

## Bounds and maintenance

The full config explores one writable slot path in each slot scenario, with up to two edits for generation overlap or one retirement and up to two import requests for slot reuse. Reuse includes both the immediate default replacement of the final slot at number 1 and recreation through a new-slot import. The worker can take the removal between the foreground's two enqueues. Delivery to the foreground is a separate FIFO event. An abrupt exit ends the model before final saves. The shutdown invariant checks completion at join under terminating I/O. TLC's deadlock check gives no bound on I/O latency.

The CSV scenario represents one path, a first failure at one representative byte offset, one optional newer row, and one shutdown retry pass. It samples identity, size, reopen, prefix and read-error outcomes. Multi-path scheduling, simultaneous CSV reset or replacement, OS atomicity, arbitrary byte sequences, and game behavior are outside the model. The flow config restricts the schedule and inputs for presentation.

Scratch mutations verified that TLC detects accepting a retired or superseded import, enqueuing the snapshot before its old removal, ignoring the save generation, joining with queued work, and resuming over a mismatched CSV prefix. When updating the skill, replay any new trace against the Rust code and rerun representative mutations. Move the sync commit forward only after confirming the model describes the new source. Use /maintain-formal-verification-skill for subsequent synchronization.
