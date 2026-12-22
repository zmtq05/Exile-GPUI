---
name: verify-settings-persistence
description: "Verify Exile-GPUI settings saves, close warnings, stale close messages, quit draining, and search confirmation modals with TLA+/TLC."
---

# Verify Settings Persistence

## Promises

| Rule | User-visible promise |
| --- | --- |
| `NoSearchSaveStartedWhileRestarting`, `NoConcurrentApplyAndSearchSave` | Search-list writes do not overlap a restart apply or start after a restart is requested. |
| `AtMostOneSearchModal` | Only one search-list confirmation can be armed at a time. |
| `DirtyCloseRequiresDiscard`, `ProtectedDraftCanShowCloseWarning` | Ordinary close must not queue a close for a changed restart setting, invalid field text, or an unsaved search edit. An eligible unarmed window with a protected draft must have a transition that arms the discard warning. |
| `FileErrorAloneDoesNotWarn`, `ApplyInFlightDoesNotWarn` | Check the flags recorded by `WarnOnClose` for a file error alone or an already-submitted setting. The checks do not inspect the warning state directly. |
| `NoImplicitListDraftDiscard`, `ProtectedDraftCanShowCloseWarning` | In the full model, an Add-field draft must have a warning transition and must not queue an ordinary close. The flow model cannot reach an Add-field draft. |
| `FreshSettingsWindowId`, `StaleCloseCannotRemoveCurrentWindow` | Successful opens allocate a fresh ID, and delivering a close with a mismatched ID preserves the current window. `StaleCloseKeepsCurrentWindow` checks the recorded flag. |
| `NoLiveSaveEscapesQuitDrain`, `SettingsClosedForDrain` | Quit drain removes the settings window, rejects late live changes, and cannot finish with a live, apply, or search write still pending. |
| `ApplyCompletionDoesNotRestartDuringQuit`, `NoSearchSubmissionAfterQuit` | An apply cannot enter restart after quit starts in either projection. The persistence projection also rejects new search saves after quit starts. `NoRestartDuringQuit` checks the recorded flag. |
| `SearchCompletionPreservesOtherWindowDraft` | A search save finishing for an earlier window leaves another window's draft unchanged. |
| `SavingApplyRetainsSubmittedDraft` | The submitted draft remains available while the apply write is in flight, even if the window closes. |
| `SafeExternalRestart` | 수동 재시작과 게임 전환은 편집 중인 초안과 창을 닫은 뒤 남은 저장·재시작 요청을 보존한다. |

Warning coverage stops at the availability of the model transition to arm the warning and the recorded outcomes of ordinary close.

## Coverage Record

- 기준 커밋은 `bc679617`다.
- `crates/app/src/ui/settings_window/sections.rs`의 `update_live`가 `persistence.rs`의 `SettingsStore::apply_live`에 변경을 전달한다. `save_pending`에서 쓰기 전후 버전을 대조한다. `submit_apply`, `submit_search_save`, `restart_for_datapack`은 `busy`를 공유한다. `settings_edit/apply.rs`와 `settings_edit/datapack_row.rs`에서 버튼 상태를 확인한다.
- `settings_window/mod.rs`의 `request_close`, `has_unsaved_edits`, `discard_and_close`, `frame.rs`의 경고 버튼, `settings_edit/state.rs`의 `has_unsaved_settings`, `settings_edit/{rows,chat_macro_rows}.rs`의 추가 입력란, `app/settings_door.rs`의 `finish_close`를 확인한다. `app/coordinator/lifecycle.rs`의 `graceful_quit`은 저장 작업을 회수하고 창을 닫은 뒤 처음으로 대기한다.
- 검색 선택과 확인 창은 `crates/app/src/ui/settings_edit/search/{mod,actions,render}.rs`와 `render/tree.rs`에서 확인한다. CSV 재시도는 `slot-persistence`가 검증한다.
- **Files:** `spec/SettingsPersistence.tla` with `SettingsPersistence.cfg` for the full audit and `SettingsPersistenceFlow.cfg` for the main-flow chart. Both charts use `spec/view.mjs`.
- **Sync history:** `cdb951c` made search confirmations mutually exclusive. `2608622` moved the handlers into `search/actions.rs` and `edf963f` moved panel rendering into `search/render/tree.rs`. `a1fbe84` introduced the explicit close confirmation and retained apply snapshot. `0689b05` narrowed the close predicate from apply-band visibility to changed values or invalid text, with the search predicate retained. The committed regression test `apply_band_shows_error_for_a_field_unavailable_in_this_game` expects closing directly while a file error is visible.

### 외부 재시작 조건

`SettingsWindow::allow_external_restart`는 열린 창의 편집 상태를 확인하고 창이 사라졌으면 `SettingsStore::blocks_external_restart`를 확인한다. `coordinator/attachment.rs`와 `coordinator/menu/commands.rs`가 같은 조건을 사용한다. 전체 모델은 `ExternalRestart`가 실행된 경우에만 `SafeExternalRestart`를 검사한다. 저장·재시작 중 허용, 열린 초안 무시, 닫힌 창의 저장 실패 무시를 각각 주입한 세 사본에서 위반을 검출했다.

`SettingsStore::blocks_external_restart`를 열린 창에서도 확인한다. `ui/settings_edit/datapack_row.rs`는 렌더링과 클릭 때 조건을 확인하고, `ui/settings_edit/apply.rs`는 저장에 실패한 초안을 되돌릴 때 저장소에서도 지운다. `ui/settings_window/map_notes.rs`의 새 메모와 지난 기록 초안은 닫기·적용·재시작 전에 확인한다.

검색 저장의 `searchOwner`는 요청한 창을 가리킨다. 창이 사라져도 쓰기가 끝날 때까지 남는다. 새 창에서 이 조건을 건너뛰거나 종료 시 검색 저장 대기를 생략한 사본은 각각 `SafeExternalRestart`와 `NoLiveSaveEscapesQuitDrain`을 위반했다.

### 설정과 종료 동기화

즉시 적용값은 저장소가 소유한다. 창은 변경 이벤트를 중계하지 않는다. 저장되지 않은 최신 버전이 있으면 같은 작업이 다시 쓴다. 창이 열려 있지 않아도 저장소를 직접 호출할 수 있다고 가정해 종료 뒤 요청 거절을 확인한다. 주 흐름은 열린 창의 조작만 허용한다.

설정 적용은 대기·저장·재시작 요청 상태 중 하나다. 저장 중인 초안과 작업은 `ApplyState::Saving`에 함께 들어간다. `begin_quit`은 새 요청을 막고 즉시 저장·설정 적용·검색 저장 작업을 회수해 대기할 수 있게 한다. 종료 측으로 넘어간 작업도 완료까지 모델에서 진행 중으로 센다.

기록된 규칙은 TLC 1개 작업자와 지문 0으로 전체 1,120개 상태와 주 흐름 47개 상태를 통과했다. 이전 1,425개와 62개에서 창을 닫고 작업을 나중에 회수하는 중간 단계를 없앴다. 종료 뒤 즉시 변경 허용, 즉시 저장 대기 누락, 검색 저장과 적용 중첩 허용, 종료 중 재시작, 검색 저장 대기 누락을 각각 주입한 사본은 모두 종료 코드 12였다. 실제 파일 병합과 실패 시 기준값 보존, 편집 시에만 버전 분리는 Rust 시험으로 확인한다.

### 이전 검사 이력

- **Finding V-8:** The close predicate previously missed Add-field text because the list input observer does not update `PendingSettings`. Closing now requires explicit discard when either macro or executable-name draft has non-whitespace text. The close guard reads the draft fields directly, including while a settings apply is in flight. Only the full configuration explores Add-field drafts.
- A-23 follows the window ID from event emission to `finish_close`. Removing that comparison lets a delayed event close a newer window in the model.
- `SettingsNotHiddenWithoutBlocked` lives in the sibling `verify-coordinator-lifecycle` check and covers calibration window hiding.

### Recorded checks

TLC 2.19 (rev 5a47802), Temurin 25, one worker. Depth includes the initial state.

| Run | Generated / distinct states | Depth | Exit |
| --- | ---: | ---: | --- |
| Full config with the recorded rule set | 5,245 / 1,120 | 13 | TLC 0 |
| Flow config with the recorded rule set | 92 / 47 | 8 | TLC 0 |
| Full V-8 fix | 7,192 / 1,512 | 13 | TLC 0 |
| Flow with V-8 fix | 115 / 62 | 9 | TLC 0 |
| Baseline at the old sync | 4,241 / 640 | 10 | TLC 0 |
| Full audit, first failure | 406 / 157 | 4 | TLC 12, statechart 1 |
| Scratch rerun omitting only the reported rule | 9,043 / 2,070 | 15 | TLC 0 |
| Main-flow configuration through statechart | 115 / 62 | 9 | TLC 0, statechart 0 |
| Committed coordinator model at `0689b05` | 169 / 46 | 10 | TLC 0, including `SettingsNotHiddenWithoutBlocked` |

The recorded mutation runs used the full config with only the named rule. All model changes were made in scratch copies.

| Mutation | Checked rule | Distinct states | Depth | TLC exit |
| --- | --- | ---: | ---: | ---: |
| Warn for a file error alone | FileErrorAloneDoesNotWarn | 76 | 4 | 12 |
| Ignore invalid field text | DirtyCloseRequiresDiscard | 63 | 4 | 12 |
| Ignore changed settings count | DirtyCloseRequiresDiscard | 58 | 4 | 12 |
| Ignore unsaved search edits | DirtyCloseRequiresDiscard | 71 | 4 | 12 |
| Ignore Add-field text | NoImplicitListDraftDiscard | 67 | 4 | 12 |
| Warn for a submitted apply | ApplyInFlightDoesNotWarn | 108 | 5 | 12 |
| Discard on a second close request | DirtyCloseRequiresDiscard | 104 | 5 | 12 |
| Omit the current-window ID comparison | StaleCloseKeepsCurrentWindow | 242 | 6 | 12 |
| Accept a live change after quit starts | NoLiveSaveEscapesQuitDrain | 40 | 3 | 12 |
| Keep the settings window open into quit drain | NoLiveSaveEscapesQuitDrain | 1,457 | 14 | 0 |
| Skip waiting for the live writer | NoLiveSaveEscapesQuitDrain | 95 | 4 | 12 |
| Skip waiting for restart apply | NoLiveSaveEscapesQuitDrain | 198 | 6 | 12 |
| Allow restart during quit | NoRestartDuringQuit | 198 | 6 | 12 |

`NoLiveSaveEscapesQuitDrain` checks late live changes and unfinished writes. `SettingsClosedForDrain` separately checks that the coordinator removed the window before draining.

Live GUI reproduction [미검증].

## Run

Use a fresh local scratch directory and set `TLA2TOOLS` to the TLC jar. This command copies only the spec, configs and view. Run it from the repo root.

```powershell
$work = Join-Path $env:TEMP ('verify-settings-persistence-' + [guid]::NewGuid())
New-Item -ItemType Directory $work | Out-Null
Copy-Item .agents/skills/verify-settings-persistence/spec/* $work
Push-Location $work
try {
    java -XX:+UseParallelGC -cp "$env:TLA2TOOLS" tlc2.TLC -metadir "$work/full-meta" -workers 1 -fp 0 -config SettingsPersistence.cfg SettingsPersistence.tla
    $fullExit = $LASTEXITCODE
    java -XX:+UseParallelGC -cp "$env:TLA2TOOLS" tlc2.TLC -metadir "$work/flow-meta" -workers 1 -fp 0 -config SettingsPersistenceFlow.cfg SettingsPersistence.tla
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

The flow configuration explores one window, one representative valid restart change, live save, explicit dirty close and graceful quit. The view merges request and delivery for ordinary closes and merges shutdown setup with draining. It collapses transitions that retain the same label.

## Bounds and assumptions

- The full config explores two independent projections. The persistence projection tracks search confirmation flags plus apply/search save concurrency. Successful reopen, close warnings, live-write coalescing and quit draining are checked in the window projection with two IDs, one pending close event and one representative edit kind at a time. The projections do not establish cross-projection interleaving properties.
- 창 모델의 검색 저장은 동시에 한 건이며 원래 창과 다시 연 창을 구분한다. 종료를 완료하려면 작업이 끝나야 한다. 검색 저장과 설정 적용의 상호 배제는 별도 투영에서 검사한다. 저장 중 입력 이벤트의 전체 순서, 종료 중 작업 핸들을 가져가는 개별 단계와 여러 종류의 초안을 동시에 편집하는 상황은 생략했다.
- Native window loss is an external input for stale-event verification. The single-message bound, successful opens, valid apply inputs, one worker per save type, and abstract file errors exclude queue failures, OS focus and calibration behavior, IME timing, simultaneous edit combinations, file contents, partial CSV writes, and filesystem atomicity.

## Maintain

Replay a reported path against the current Rust entry points, one action at a time. Run any mutation on a scratch copy and restore the production predicates in the checked-in spec. Use `maintain-formal-verification-skill` after covered changes and advance the sync commit only after source review and TLC.
