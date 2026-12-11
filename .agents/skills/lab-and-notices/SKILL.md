---
name: lab-and-notices
description: "Model-check Exile-GPUI Lab import, room tracking, alarm persistence, alarm and guide-copy notices, and search-template reload ordering with TLA+/TLC. Use when changing Lab import tokens or snapshots, AlarmClock saves, NoticeQueue reconciliation, or watcher and calibration template reloads."
---

# Lab, Notices, and Template Reloads

Sync commit `0689b05`. Recheck the source-to-model mapping before advancing it.

## Coverage

| Area | Source and model boundary |
| --- | --- |
| XB-15 Lab import | `crates/app/src/app/lab_import.rs` (`ImportJob::watch`, `inspect_clipboard`, `LabFiles::lock_for_import`, `publish_image`, `read_snapshot`). The worker observes the game lose foreground, reads a new clipboard sequence, checks the import token under the disk lock, publishes, and sends a result. |
| XB-15 coordinator and view | `crates/app/src/app/coordinator/lab.rs` (`cancel_import`, `disconnect`, `lab_loaded`, `import_update`, `on_log`, `sync_lab`), `crates/core/src/lab.rs` (`Tracker::start`, `on_area`, `on_entered`), and `crates/app/src/ui/lab.rs` (`LabWindow::sync`). Publication and coordinator acceptance have independent token checks. The window stamp belongs to `LabWindow` and combines the coordinator revision and UTC day. |
| XB-16 alarms | `crates/core/src/notepad.rs` (`AlarmClock`), `crates/app/src/ui/notepad.rs` (`QolModel::persist_alarms`, `save`, start/cancel handlers), and `crates/app/src/app/coordinator/qol.rs` (`tick_alarms`, `deliver_alarm_notices`). |
| XB-16 copy choices | `crates/app/src/ui/toast.rs` (`NoticeQueue::choose`, `reconcile_copies`), `crates/app/src/app/coordinator/menu/mod.rs` (`NoticeChoice`, `CopyNotices`), and `crates/app/src/app/pumps.rs` (`copy_notice_pump`). |
| XB-18 file reloads | `crates/app/src/watch.rs` (`Debounce::touch`, `due`), `crates/app/src/app/pumps.rs` (`watch_pump`, `publish_search_reload`), `crates/app/src/omni/search.rs` (`TemplateStore::save`, `reload_templates`, `read_locked`, `TemplateRevision::apply`), and the result handlers in coordinator `menu/mod.rs` and `menu/search.rs`. Attachment reload shares the same store and application guard. |

## Invariants

- `PublishWasAuthorized` and `OnlyCurrentImportApplies` require current authorization at disk-lock acquisition and current ownership at coordinator delivery, respectively. A worker authorized before cancellation can publish under the held lock. The next load sees the completed pair, and the cancelled result cannot overwrite coordinator memory.
- `TrackerMatchesCompass` and `CurrentStampMatchesSnapshot` check tracker ownership, visited room membership, name handoff, and whether a current window stamp represents the current layout and room marker.
- `PersistedAlarmsMatchMemory` requires the disk and clock to agree after a save attempt. `ExpirationDeliveredOnce` accounts for an expiration exactly once across the coordinator's pending and handed-off notices.
- `CopyWaitHasWork` requires pending work for every outstanding copy selection. `ChoiceHiddenWhileWaiting` checks suppression while the work is pending. `StableFileNoticePublishedOnce` checks deduplication of one unchanged plain file notice.
- `SearchReloadWaitsForQuiet` requires dispatch after the most recent touch plus the quiet period. `TemplateSnapshotMatchesReadOrder` ties the watcher snapshot to whether its locked read occurred before or after calibration save. `NewestDeliveredTemplatesStayApplied` requires the UI cache to represent the greatest delivered revision even if the older result arrives last.

## Run and interpret

Use /statechart on `spec/LabAndNotices.tla` with `spec/view.mjs` and a fresh scratch destination outside the repository. For a direct check from the repo root, use TLC 2.19 (rev 5a47802) and Java 25.

```powershell
$env:TLA2TOOLS = $env:TLA2TOOLS.Trim()
$spec = '.agents/skills/lab-and-notices/spec'
$meta = Join-Path ([IO.Path]::GetTempPath()) ('lab-and-notices-' + [guid]::NewGuid())
java -cp "$env:TLA2TOOLS" tlc2.TLC -workers 1 -fp 0 -metadir $meta -config "$spec/LabAndNotices.cfg" "$spec/LabAndNotices.tla"
```

**V-10 is reproducible in the model.** Starting an alarm mutates `clock` before `persist_alarms`. If `save` fails, the warning at `notepad.rs:46` leaves that alarm in memory and absent from the saved file. The same ordering leaves a previously saved entry on disk after failed cancellation or expiry persistence. A later reload can lose the new alarm or restore the removed alarm. Direct TLC stops at the one-step violation with exit 12. /statechart checks the remaining rules in a subsequent run.

**Copy completion loss is conditional.** With `AllowCopyLoss = TRUE` in a scratch config, a failed action enqueue or lost completion leaves `awaiting_copy_result` set. Reconciliation clears it only upon a matching completion, including when the file operation itself failed. Both production channels are unbounded. The source establishes the persistent queue state under the injected fault, with no normal-operation receiver-loss path demonstrated. To isolate this experiment, omit the known alarm invariant from that scratch config and retain the production config intact.

Replay counterexamples against the cited source before changing the model. To test the guards in scratch, remove the token check in `LockForImport` or `ApplyImport`, or bypass the revision gate in `ApplyTemplate`. With the known alarm failure omitted from the scratch config, these must fail their corresponding invariants. Use /maintain-formal-verification-skill after changes to the covered paths.

## Bounds

Independent initial scenarios avoid a cross product of unrelated workflows. Lab uses one import token, a successful image write and optional valid compass write, one cancellation/reset and uncontested reload, one matching room name, and a fixed UTC day. It samples the compass only after the image result is accepted. Replacement imports, other load races, disk I/O failures, name/seed ambiguity, and window-update failures are outside this bound. Alarm models one ID and its expiry handoff through the coordinator. Copy models one act and one stable plain notice key. Template reload models one successful watcher reload, up to two touches of the search file, and one successful calibration write. Filesystem notification delivery, parsing failures, multiple watcher generations, and external template writes are outside this bound.

The chart omits internal clipboard/lock/message steps, watcher return without a copy, reloads with no compass, alarm failures after the initial set path, foreground bookkeeping, and template clock/read/save details. The configuration checks the underlying states and transitions.
