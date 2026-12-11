---
name: verify-settings-persistence
description: "Verify Exile-GPUI settings saves, close warnings, stale close messages, quit draining, the SaveQueue CSV barrier, and search confirmation modals with TLA+/TLC."
---

# Verify Settings Persistence

## Promises

| Rule | User-visible promise |
| --- | --- |
| `NoSearchSaveStartedWhileRestarting`, `NoConcurrentApplyAndSearchSave` | Search-list writes do not overlap a restart apply or start after a restart is requested. |
| `NoCsvResurrection` | Retrying a failed CSV append cannot restore rows superseded by a later write or removal. |
| `AtMostOneSearchModal` | Only one search-list confirmation can be armed at a time. |
| `DirtyCloseRequiresDiscard` | A changed restart setting, invalid field text, or an unsaved search edit prompts for explicit discard. Pressing close again still requires that choice. |
| `FileErrorAloneDoesNotWarn`, `ApplyInFlightDoesNotWarn` | A pre-existing file error or a restart setting already submitted for saving does not by itself prompt for discard. |
| `NoImplicitListDraftDiscard` | Text in a macro or executable-name Add field is not discarded by closing without confirmation. |
| `StaleCloseKeepsCurrentWindow` | A delayed close event cannot close a newer settings window. |
| `NoLiveSaveEscapesQuitDrain`, `NoRestartDuringQuit` | Quit closes the settings producer, waits for its captured live-save and apply jobs, and suppresses a restart from an apply that completes during shutdown. |

## Coverage Record

- **Sync commit:** `0689b05`
- **Persistence and quit:** `crates/app/src/ui/settings_window/persistence.rs` (`SaveState`, `UiSettings::apply`, `begin_quit`, `drain_saves`, `submit_search_save`, `submit_apply`), `crates/app/src/ui/settings_edit/apply.rs` (`can_apply`, `search_blocks_apply`), and `crates/app/src/app/coordinator/lifecycle.rs` (`graceful_quit`, window close before the first await and save drain).
- **Close:** `crates/app/src/ui/settings_window/mod.rs` (`request_close`, `has_unsaved_edits`, `discard_and_close`), `frame.rs` in that directory (warning buttons), `settings_edit/state.rs` (`EditInput`, `SettingsEdits::has_unsaved_changes`), `settings_edit/{rows,chat_macro_rows}.rs` (list Add controls), and `crates/app/src/app/settings_door.rs` (`SettingsClose(id)` and `finish_close`).
- **Search and CSV:** `crates/app/src/ui/settings_edit/search/{mod,actions,render}.rs` and `render/tree.rs` under that directory (`ReadyState`, `search_action`, panel visibility), and `crates/app/src/save_queue.rs` (`Pending`, `csv_barrier`).
- **Files:** `spec/SettingsPersistence.tla` with `SettingsPersistence.cfg` for the full audit and `SettingsPersistenceFlow.cfg` for the main-flow chart. Both charts use `spec/view.mjs`.
- **Sync history:** `cdb951c` made search confirmations mutually exclusive. `2608622` moved the handlers into `search/actions.rs` and `edf963f` moved panel rendering into `search/render/tree.rs`. `a1fbe84` introduced the explicit close confirmation and retained apply snapshot. `0689b05` narrowed the close predicate from apply-band visibility to changed values or invalid text, with the search predicate retained. The committed regression test `apply_band_shows_error_for_a_field_unavailable_in_this_game` expects closing directly while a file error is visible.

### Status at sync

- The original invariants and the new close, stale-event and shutdown checks pass except for `NoImplicitListDraftDiscard`. The full configuration intentionally keeps that requirement enabled. TLC's shortest counterexample opens a clean window, types in an Add field, and requests close. The list input observer updates the field text without updating `PendingSettings`, so the window emits `Close` without showing a warning.
- S-03 follows the coordinator call order. `UiSettings::apply` accepts live changes, but its only production caller is the settings window event subscription, which is dropped before the settings task handles are taken. Saves queued while the worker already runs are handled by that worker.
- A-23 follows the window ID from event emission to `finish_close`. Removing that comparison lets a delayed event close a newer window in the model.
- `SettingsNotHiddenWithoutBlocked` lives in the sibling `verify-coordinator-lifecycle` check and covers calibration window hiding.

### Recorded checks

TLC 2.19 (rev 5a47802), Temurin 25, one worker. Depth includes the initial state.

| Run | Generated / distinct states | Depth | Exit |
| --- | ---: | ---: | --- |
| Baseline at the old sync | 4,241 / 640 | 10 | TLC 0 |
| Full audit, first failure | 406 / 157 | 4 | TLC 12, statechart 1 |
| Scratch rerun omitting only the reported rule | 9,043 / 2,070 | 15 | TLC 0 |
| Main-flow configuration through statechart | 115 / 62 | 9 | TLC 0, statechart 0 |
| Committed coordinator model at `0689b05` | 169 / 46 | 10 | TLC 0, including `SettingsNotHiddenWithoutBlocked` |

Mutation runs use the window projection and check the named rule individually. All model changes were made in scratch copies.

| Mutation | Checked rule | Distinct states | Depth | TLC exit |
| --- | --- | ---: | ---: | ---: |
| Warn for a file error alone | FileErrorAloneDoesNotWarn | 31 | 4 | 12 |
| Ignore invalid field text | DirtyCloseRequiresDiscard | 19 | 4 | 12 |
| Ignore changed settings count | DirtyCloseRequiresDiscard | 14 | 4 | 12 |
| Ignore unsaved search edits | DirtyCloseRequiresDiscard | 27 | 4 | 12 |
| Warn for a submitted apply | ApplyInFlightDoesNotWarn | 47 | 5 | 12 |
| Discard on a second close request | DirtyCloseRequiresDiscard | 44 | 5 | 12 |
| Omit the current-window ID comparison | StaleCloseKeepsCurrentWindow | 177 | 6 | 12 |
| Keep the settings window open into quit drain | NoLiveSaveEscapesQuitDrain | 111 | 5 | 12 |
| Skip waiting for the live writer | NoLiveSaveEscapesQuitDrain | 215 | 6 | 12 |
| Skip waiting for restart apply | NoLiveSaveEscapesQuitDrain | 255 | 7 | 12 |
| Allow restart during quit | NoRestartDuringQuit | 126 | 6 | 12 |
| Include Add-field text in the close predicate | NoImplicitListDraftDiscard | 872 | 13 | 0 |

The audit chart has 4 nodes and 3 arrows. The flow chart has 9 nodes and 20 arrows, with 65 transitions folded into identical labels. Counts exclude the initial marker. Scratch folders under the requested run directory are `statecharts/verify-settings-persistence-{full,flow}` and `mutations/verify-settings-persistence-{audit,guards}`.

The finding was replayed against the Rust source. Live GUI reproduction and Rust test execution were outside the final verification scope.

## Run

Use a fresh local scratch directory and set `TLA2TOOLS` to the TLC jar. This command copies only the spec, configs and view. Run it from the repo root.

```powershell
$work = Join-Path $env:TEMP ('verify-settings-persistence-' + [guid]::NewGuid())
New-Item -ItemType Directory $work | Out-Null
Copy-Item .agents/skills/verify-settings-persistence/spec/* $work
Push-Location $work
try {
    java -XX:+UseParallelGC -cp "$env:TLA2TOOLS" tlc2.TLC -workers 1 -fp 0 -config SettingsPersistence.cfg SettingsPersistence.tla
    $fullExit = $LASTEXITCODE
    java -XX:+UseParallelGC -cp "$env:TLA2TOOLS" tlc2.TLC -workers 1 -fp 0 -config SettingsPersistenceFlow.cfg SettingsPersistence.tla
    $flowExit = $LASTEXITCODE
    "Full TLC exit $fullExit, flow TLC exit $flowExit"
} finally {
    Pop-Location
}
```

To generate both charts, run the following from that scratch directory. Set `$statechart` to the pstack statechart skill's `scripts/statechart.ts`. Use a new output directory for each rerun.

```powershell
node --disable-warning=ExperimentalWarning $statechart SettingsPersistence.tla --config SettingsPersistence.cfg --view view.mjs --out audit-chart
node --disable-warning=ExperimentalWarning $statechart SettingsPersistence.tla --config SettingsPersistenceFlow.cfg --view view.mjs --out flow-chart
```

The full chart lists the shortest counterexample and checks the other rules in a rerun. The flow configuration explores one window, one representative valid restart change, live save, explicit dirty close and graceful quit. The view merges request and delivery for ordinary closes and merges shutdown setup with draining. It collapses transitions that retain the same label.

## Bounds and assumptions

- The full config explores two independent projections. The original persistence projection bounds CSV generations to two and tracks search confirmation flags plus apply/search save concurrency. Successful reopen, close warnings, live-write coalescing and quit draining are checked in the window projection with two IDs, one pending close event and one representative edit kind at a time. The projections do not establish cross-projection interleaving properties.
- Search-save completion lives in the original persistence projection. The window projection treats an unsaved or saving search editor as dirty and follows live/apply jobs through quit, without modeling the search task handle or join order there. `submit_apply` itself has no quitting or search-saving guard. The model relies on window teardown and on `can_apply` for those constraints.
- Native window loss is an external input for stale-event verification. The single-message bound, successful opens, valid apply inputs, one worker per save type, and abstract file errors exclude queue failures, OS focus and calibration behavior, IME timing, simultaneous edit combinations, file contents, partial CSV writes, and filesystem atomicity.

## Maintain

Replay a reported path against the current Rust entry points, one action at a time. Run any mutation on a scratch copy and restore the production predicates in the checked-in spec. Use `maintain-formal-verification-skill` after covered changes and advance the sync commit only after source review and TLC.
