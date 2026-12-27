---
name: lab-and-notices
description: "Model-check Exile-GPUI Lab import, room tracking, guide-copy notices, and search-template reload ordering with TLA+/TLC. Use when changing Lab import tokens or snapshots, NoticeQueue reconciliation, or watcher and calibration template reloads."
---

# Lab, Notices, and Template Reloads

Source baseline `7bdb5598`. Recheck the source-to-model mapping before advancing it.

알림의 수명 막대를 없애도 처음 표시한 시점과 만료 기한은 같다. 가이드 복사 알림 조정과 템플릿 교체 순서도 유지한다. 알림 모양과 프레임 수는 Rust에서 검사한다.

## Coverage

| Area | Source and model boundary |
| --- | --- |
| XB-15 Lab import | `crates/app/src/app/lab_import.rs` (`ImportJob::watch`, `inspect_clipboard`, `LabFiles::lock_for_import`, `publish_image`, `read_snapshot`). The worker observes the game lose foreground, reads a new clipboard sequence, checks the import token under the disk lock, publishes, and sends a result. If the game returns to the foreground before an image is published, it sends `ReturnedWithoutImage` and stops. |
| XB-15 coordinator and view | `crates/app/src/app/coordinator/lab.rs` (`cancel_import`, `disconnect`, `reset_location`, `lab_loaded`, `import_update`, `on_log`, `sync_lab`), `crates/core/src/lab.rs` (`Tracker::start`, `on_area`, `on_entered`), and `crates/app/src/ui/lab.rs` (`LabWindow::sync`). Publication and coordinator acceptance have independent token checks. `ReturnedWithoutImage` passes the same acceptance check, releases the token, keeps the assets, and pushes the warning. Resuming the log (`sync_log_pause` in `coordinator/tray.rs`) or disconnecting without an import calls `reset_location`, which drops the area and the tracker but keeps the assets and a running import. The window stamp belongs to `LabWindow` and combines the coordinator revision and UTC day. |
| XB-16 copy choices | `crates/app/src/ui/toast.rs` (`NoticeQueue::choose`, `reconcile_copies`), `crates/app/src/app/coordinator/menu/mod.rs` (`NoticeChoice`, `CopyNotices`), and `crates/app/src/app/pumps.rs` (`copy_notice_pump`). |
| XB-18 file reloads | `crates/app/src/watch.rs` (`Debounce::touch`, `due`, `reload`), `crates/app/src/app/pumps.rs` (`watch_pump`, `publish_search_reload`), `crates/app/src/omni/search.rs` (`TemplateStore::save`, `reload_templates`, `read_locked`, `TemplateRevision::apply`), and the result handlers in coordinator `menu/mod.rs` and `menu/search.rs`. Attachment reload shares the same store and application guard. |

## Checks

- `PublishWasAuthorized` and `OnlyCurrentImportApplies` check the recorded `badPublish` and `badApply` flags for publication without lock-time authorization and application after ownership is lost. A worker authorized before cancellation can publish under the held lock. `FinishedImportReleasesToken` checks that an import that has ended holds no token, whether it ended by completion, cancellation, an empty return, or the time limit. `CompassResultHasPublishedPair` catches success reported without a complete pair on disk. `ReloadInstallsDiskSnapshot` checks that an accepted reload installs the disk snapshot, which may be empty, image-only, or a complete pair.
- `TrackerMatchesCompass` checks that a tracker has a compass pair, a nonzero current room belongs to the visit set, and a name wait belongs to a generated room with a tracker and no entry yet. `TrackerAwaitsNameForGeneratedRoom` catches a missing wait for a tracked generated room. `TrackedRoomMatchesEntry` catches a missing current room after matching entry or a premature visit in the one-room scenario. `NoRoomBeforeGeneratedArea` checks that no room is marked after a log gap until the next generated area. `CurrentStampMatchesSnapshot` compares image presence and the current-room marker when the stamp is current.
- `CopyWaitHasWork` and `ChoiceHiddenWhileWaiting` check that a registered wait has pending work and hides the choice. `PendingCopyRequiresAwaitingResult` catches pending work without a registered wait. `StableFileNoticePublishedOnce` bounds the recorded publication count for one unchanged plain notice key to at most one.
- `SearchReloadWaitsForQuiet` checks the recorded `early` flag for dispatch before the latest touch has settled. `CompletedWatcherReadHasRevision` catches completed watcher reads with a zero revision. `TemplateSnapshotMatchesReadOrder` compares the snapshot to calibration save order for nonzero read revisions. `NewestDeliveredTemplatesStayApplied` checks that the cache represents the greatest delivered revision even if the older result arrives last.

The model leaves omissions in the publication counter and the three violation flags unchecked.

## Run and interpret

Use /statechart on `spec/LabAndNotices.tla` with `spec/view.mjs` and a fresh scratch destination outside the repository. For a direct check from the repo root, set `TLA2TOOLS` to the jar and use TLC 2.19 (rev 5a47802) and Java 25. Run it from a copy, because this TLC cannot open an absolute `-config` path on Windows.

```powershell
$labSpec = Resolve-Path .agents/skills/lab-and-notices/spec
$labRun = Join-Path $env:TEMP ("lab-and-notices-" + [guid]::NewGuid())
New-Item -ItemType Directory -Path $labRun | Out-Null
Copy-Item "$labSpec/LabAndNotices.tla","$labSpec/LabAndNotices.cfg" $labRun
Push-Location $labRun
try {
    java -cp "$env:TLA2TOOLS" tlc2.TLC -workers 1 -fp 0 -config LabAndNotices.cfg LabAndNotices.tla
} finally {
    Pop-Location
}
```

**Copy completion loss is conditional.** With `AllowCopyLoss = TRUE` in a scratch config, a failed action enqueue or lost completion leaves `awaiting_copy_result` set. Reconciliation clears it only upon a matching completion, including when the file operation itself failed. Both production channels are unbounded. The source establishes the persistent queue state under the injected fault, with no normal-operation receiver-loss path demonstrated.

Replay counterexamples against the cited source before changing the model. To test the guards in scratch, remove the token check in `LockForImport` or `ApplyImport`, or bypass the revision gate in `ApplyTemplate`. These must fail their corresponding invariants. Removing the token check in `ApplyReturn` violates `OnlyCurrentImportApplies`, and keeping the token there or in `FinishWatch` violates `FinishedImportReleasesToken`. In `ResetLocation`, keeping the tracker violates `TrackedRoomMatchesEntry`, keeping `entered` violates `NoRoomBeforeGeneratedArea`, and leaving `revision` unchanged violates `CurrentStampMatchesSnapshot`. The passing run reaches 389 distinct states at depth 21. Use /maintain-formal-verification-skill after changes to the covered paths.

## Bounds

Independent initial scenarios avoid a cross product of unrelated workflows. Lab uses one import token, a successful image write and optional valid compass write, one cancellation/reset and uncontested reload, one matching room name, one log gap after an area, and a fixed UTC day. `Session::area_for_layout` in `session/guide.rs` withholds the saved area while the log is paused and until the first area after a gap. The model takes that as given, and Rust tests in `session/follow_tests.rs` check it. Changing the log path does not call `reset_location`, so the tracker keeps its last room until the next area; the model does not cover this. The choice of a room after a trial when the position was lost needs several rooms and is checked by the Rust tests in `core/tests/core/lab.rs`. It samples the compass only after the image result is accepted. A Rust test in `coordinator/lab.rs`, not the model, checks the text of the empty-return warning and that it appears once. The model folds the `Finished` message that follows. After a compass that message releases the token, which the model does in `ApplyImport`, and after an empty return it finds no import. Replacement imports, failed or invalid compass messages, turning the feature off, manual room placement, other load races, disk I/O failures, name/seed ambiguity, and window-update failures are outside this bound. Copy models one act and one stable plain notice key while the guide stays on. Turning the guide off withdraws the copy notices and forgets the plain keys (`settings_apply.rs`, `apply_guide_switch`), so a later recheck can publish them again. This is outside the bound. Template reload models one successful watcher reload, up to two touches of the search file, and one successful calibration write. Guide reloads, including the wait for the import lock, filesystem notification delivery, parsing failures, multiple watcher generations, and external template writes are outside this bound.

The chart omits internal clipboard/lock/message steps, reloads with no compass, and template clock/read/save details. The configuration checks the underlying states and transitions.
