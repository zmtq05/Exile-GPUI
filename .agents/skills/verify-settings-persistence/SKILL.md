---
name: verify-settings-persistence
description: "TLC for immediate settings saves, restart apply, search lists, close warnings, stale messages, quit draining and hold-to-discard."
---

# Verify Settings Persistence

## Promises

| Rule | User-visible promise |
| --- | --- |
| `NoSearchSaveStartedWhileRestarting`, `NoConcurrentApplyAndSearchSave` | Search-list writes do not overlap a restart apply or start after a restart is requested. An ordinary settings save may overlap a search-list save. |
| `UnsavedSearchDiscardNeedsHold` | 저장하지 않은 정규식 편집은 0.5초 길게 눌러야 버려진다. 짧게 누르거나 한 번 누르는 단추로는 버려지지 않는다. |
| `AcceptedEditsStayRecoverable` | 저장을 맡긴 설정과 정규식은 저장되거나, 저장을 기다리거나, 실패로 남아 다시 고칠 수 있다. 저장하는 동안 맡은 편집과 창을 닫은 뒤 실패한 저장도 같다. |
| `RestartKeepsUnsavedEdits` | 적용이나 업데이트로 재시작을 시작할 때 저장하지 않은 편집이 남아 있지 않다. |
| `DirtyCloseRequiresDiscard`, `ProtectedDraftCanShowCloseWarning` | Ordinary close must not queue a close for a restart-only change, invalid field text, an unsaved search edit, or a failed save. An eligible unarmed window with a protected draft must have a transition that arms the discard warning. |
| `FileErrorAloneDoesNotWarn`, `ApplyInFlightDoesNotWarn` | Check the flags recorded by `WarnOnClose` for a file error alone or for saves that the store already owns. The checks do not inspect the warning state directly. |
| `NoImplicitListDraftDiscard`, `ProtectedDraftCanShowCloseWarning` | In the full model, an Add-field draft must have a warning transition and must not queue an ordinary close. The flow model cannot reach an Add-field draft. |
| `FreshSettingsWindowId`, `StaleCloseCannotRemoveCurrentWindow` | Successful opens allocate a fresh ID, and delivering a close with a mismatched ID preserves the current window. `StaleCloseKeepsCurrentWindow` records a stale delivery and checks that the post-delivery window ID equals the ID it had before delivery. |
| `NoLiveSaveEscapesQuitDrain`, `SettingsClosedForDrain` | Quit drain removes the settings window, starts the save of text still being typed, rejects late live changes, and cannot finish with a live, settings, or search write still pending. |
| `ApplyCompletionDoesNotRestartDuringQuit`, `NoSubmissionAfterQuit` | An apply cannot enter restart after quit starts, and the store accepts no new settings or search save. `NoRestartDuringQuit` checks the recorded flag. |
| `SearchCompletionPreservesOtherWindowDraft` | A finished search save leaves the open window's draft unchanged, whichever window sent it. |
| `SavingApplyRetainsSubmittedDraft` | The submitted draft remains available while the apply write is in flight, even if the window closes. |
| `LiveSafeAtRestart` | 즉시 반영 설정을 저장 중이거나 저장에 실패한 동안에는 설정 적용, 수동 재시작, 게임 전환, 업데이트 재시작을 시작하지 않는다. |
| `SafeExternalRestart` | 수동 재시작, 게임 전환, 업데이트 자동 재시작은 편집 중인 초안과 창을 닫은 뒤 남은 저장·재시작 요청·저장 실패를 보존한다. |
| `GameSwitchKeepsRetainedInput` | 다른 게임이 켜져 저절로 재시작할 때는 끈 기능의 칸에 남은 글도 보존한다. 직접 닫거나 재시작할 때는 그 글이 막지 않는다. |

일반 닫기와 트레이·메뉴 종료는 열린 창에서 같은 경고 조건을 쓴다. 모델은 경고 전이와 일반 닫기 결과를 검사한다.

## Coverage Record

- 기준 커밋은 `121b4834`이다. 같은 화면의 찾기 결과를 열면 슬롯 편집과 새 창별 설정 행, 삭제한 항목의 되돌리기가 유지된다. 화면을 떠날 때만 이 상태를 정리한다. 저장과 재시도 순서는 같다. 이 탐색 동작은 모델 범위 밖이며 `finder_keys.rs`의 `finder_same_section_*` 테스트에서 확인한다.
- 창별 설정은 별도 화면에서 기존 즉시 저장과 삭제 되돌리기를 사용한다. 단축키를 지정할 때 한 줄에 넣기 어려운 충돌 안내는 하단 띠에 표시한다. 저장 경로는 그대로다.
- 찾기에서 Enter를 누르면 클릭과 같은 경로로 이동한다. 가이드와 슬롯 전환, 업데이트 설정의 위치만 찾아가며 검색이나 이동으로 해당 값을 저장하지 않는다. 한글 조합 중 제출과 Esc 조합 키의 우선순위는 Rust 테스트에서 확인한다.
- 홈의 스위치는 기존 편집 경로를 쓰고 글꼴과 불투명도는 update_live를 거쳐 apply_live로 보낸다. 설정 찾기의 확정된 검색어는 저장할 초안이 아니다. 한글 조합이나 붙여넣기가 끝나지 않았으면 닫기, 외부 재시작, 적용 완료 후 재시작에서 다시 확인한다. 개별 입력과 포커스 전환은 Rust에서 검사한다. 모델의 ApplySaved는 메모와 목록 초안만 구분한다.
- 설정 창은 값을 바꿀 때마다 `settings_edit/state.rs`의 `commit_edits`로 저장할 수 있는 값을 `settings_window/persistence.rs`의 `SettingsStore::commit`에 맡긴다. 창에는 재시작이 필요한 폴더, 오류가 있는 값과 아직 제출하지 않은 입력이 남는다. `ui/pending_settings.rs`의 `committable`, `rebase`, `restore_restart_values`가 저장할 값과 남길 값을 나눈다.
- `persistence.rs`의 `save_wanted`와 `save_finished`는 저장하는 동안 맡은 편집을 이어서 저장한다. `use_file_list`와 `finish_list_choice`는 충돌한 목록을 파일 값으로 되돌린다. `withdraw_typing`은 치던 칸의 글이 잘못되면 아직 쓰지 않은 앞부분만 거둔다. `settings_edit/apply.rs`의 `can_restart`와 `restart_to_apply`는 재시작이 필요한 값을 함께 저장한다. `settings_edit/datapack_row.rs`의 업데이트 줄은 `restart_to_update`를 부른다. 설정 저장 중에도 메모나 알람을 바꿀 수 있다. 저장 완료 때 `QolModel::has_unsaved`나 창의 `has_input_in_progress`가 참이면 설정만 적용한다.
- 검색 목록은 `settings_edit/search/mod.rs`의 `commit_search_edits`와 `save_search`가 `commit_search`에 맡기고 `save_search_pending`이 쓴다. 저장에 실패한 목록은 `search_failed`에 남는다. `ReadyState::restore`는 실패했던 덮어쓰기를 복구해도 사용자가 다시 확인하기 전에는 자동 저장하지 않는다.
- 즉시 반영 설정은 `settings_window/sections.rs`의 `update_live`와 `character_settings.rs`가 `apply_live`에 맡긴다. `save_pending`에서 쓰기 전후 버전을 대조한다.
- 닫기는 `settings_window/mod.rs`의 `request_close`, `warn_before_close`, `has_unsaved_edits`, `discard_and_close`, `settings_window/messages.rs`의 경고 단추, `frame.rs`의 `close_armed` 정리, `settings_edit/state.rs`의 `has_unsaved_settings`와 `list_draft_key`, `settings_window/map_notes.rs`의 새 메모 초안, `character_settings.rs`의 추적 이름 제출·조합·거절, `settings_window/timer_list.rs`의 이름과 시간, `app/settings_door.rs`의 `finish_close`를 확인한다.
- 적용 버튼과 저장소는 `has_unsaved_live_or_search`로 즉시 반영 설정과 정규식의 미완료·실패를 확인한다. 적용 중 새 저장이 남으면 폴더를 저장해도 재시작은 보류한다. 저장소는 재시작 직전에 `QolModel::has_unsaved`와 창의 `has_input_in_progress`(남은 글, 처리 중인 붙여넣기와 한글 조합)도 다시 본다. 외부 재시작은 `SettingsWindow::allow_external_restart`, `SettingsStore::blocks_external_restart`와 `QolModel::has_unsaved`를 확인한다. 창이 닫혀도 최신 메모·알람 저장이 대기 중이거나 실패하면 수동 재시작, 게임 전환과 업데이트 자동 재시작을 미룬다. `coordinator/attachment.rs`와 `coordinator/menu/commands.rs`가 열린 창, 설정 저장소와 메모·알람의 최신 저장 응답을 함께 본다. 게임 전환은 `attachment.rs`의 `allow_game_switch`가 `settings_window/qol.rs`의 `has_retained_input`까지 확인한다. `coordinator/lifecycle.rs`의 `update_restart_blockers`는 설정 저장소와 함께 `coordinator/panels.rs`의 `any_user_window`로 열린 창을 확인하고, `UpdateRestartBlockers::is_blocked`는 메모·알람 저장과 빠른 메모 입력을 확인한다. `lifecycle.rs`의 `graceful_quit`은 `begin_quit`으로 저장 작업을 회수하고 창을 닫은 뒤 처음으로 대기한다.
- 길게 누르기는 `search/render.rs`의 `footer`, `settings_window/page_hold.rs`, `ui/widgets/hold_confirm.rs`에서 확인한다. CSV 재시도는 `slot-persistence`가 검증한다.
- **Files:** `spec/SettingsPersistence.tla` with `SettingsPersistence.cfg` for the full audit and `SettingsPersistenceFlow.cfg` for the main-flow chart. Both use `spec/view.mjs`.
- `SettingsNotHiddenWithoutBlocked` lives in the sibling `verify-coordinator-lifecycle` check and covers calibration window hiding.

### 바뀐 약속

- `88b14174`가 저장할 값을 창의 초안에서 저장소로 옮겼다. 창을 닫아도 맡긴 저장은 끝나므로 경고하지 않는다. 대신 일반 설정의 저장 실패와 `search_failed`는 닫기 경고 대상이다(`56653566`).
- 같은 커밋부터 `busy`는 재시작하지 않는 설정 저장과 검색 저장의 겹침을 막지 않는다. 두 저장은 다른 파일을 쓰고 `file_write`로 순서를 지킨다. `NoConcurrentApplyAndSearchSave`는 재시작 적용만 검사한다.
- `0dc31e7d`가 두 번 눌러 확정하는 확인을 없애 `AtMostOneSearchModal`이 가리키던 상태가 사라졌다. `64254eb7`부터 다시 읽기와 처음으로 되돌리기는 저장하지 않은 편집이 있을 때 길게 눌러야 하며, `UnsavedSearchDiscardNeedsHold`가 이를 검사한다.

- `bbfb392d`와 `19897387`부터 끈 기능의 칸에 남은 글은 닫기, 종료와 직접 재시작을 막지 않는다. `NothingUnsaved`가 이 글(`offDraft`)을 허용한다. `4e4e9065`는 게임 전환만 이 글을 기다리게 했고 `GameSwitchKeepsRetainedInput`이 이를 검사한다.

### 설정과 종료 동기화

저장소가 즉시 적용값과 저장을 맡은 설정을 소유한다. 저장되지 않은 최신 버전이 있으면 같은 작업이 다시 쓴다. 최신 버전의 쓰기가 실패하면 `live = "failed"`로 재시작을 막고 재시도나 변경을 기다린다. 전체 모델은 창이 열려 있지 않아도 즉시 적용값을 받고, 종료가 시작된 뒤에는 창 없이도 설정과 검색 저장을 요청할 수 있다고 가정해 거절을 확인한다. 주 흐름은 열린 창의 조작만 허용한다.

`apply`는 `ApplyState`를, `restart`와 `next`는 `ApplyState::Saving`의 재시작 여부와 저장하는 동안 맡은 편집을 나타낸다. `unsaved`는 저장소의 `Draft`에 저장하지 않은 편집이 있다는 뜻이다. `Draft`는 키마다 처음 고칠 때 본 값(`seen`)과 저장할 값(`to`)을 담으며, 둘이 다르면 저장하지 않은 편집이다. 바깥에서 바뀐 목록이 있으면 `Draft::save`가 그 목록만 남기고 나머지를 저장하고, `ApplySavedExceptList`가 이를 나타낸다. `SaveFailed`에서 나가는 길은 다시 저장, 되돌리기, 새 편집, 그리고 충돌한 목록의 초안만 버리는 `use_file_list`다. `begin_quit`은 치던 글의 저장을 시작하고, 새 요청을 막고, 즉시 저장·설정 저장·검색 저장 작업을 회수해 대기할 수 있게 한다. 종료 측으로 넘어간 작업도 완료까지 모델에서 진행 중으로 센다. 실제 파일 병합, 목록을 `Draft::seen`과 견주는 충돌 검사, 읽는 동안 바뀐 파일을 거절하는 규칙, 실패 시 기준값 보존은 Rust 시험으로 확인한다.

### Recorded checks

TLC 2.19 (rev 5a47802), Temurin 25, one worker, fingerprint 0. Depth includes the initial state.

| Run | Generated / distinct states | Depth | Exit |
| --- | ---: | ---: | --- |
| Full config | 908,774 / 72,412 | 20 | TLC 0 |
| Flow config | 93 / 45 | 8 | TLC 0 |

The recorded mutation runs used the full config with only the named rule. All model changes were made in scratch copies. TLC exits 12 for an invariant and 13 for an action property. 상태 수는 마지막 일곱 줄만 지금 모델의 기록이다. 목록 충돌에 대한 세 줄은 즉시 반영 설정 실패를 추가하기 전 기록이고, 그 이전 줄은 `ApplySavedExceptList`와 `UseFileList`를 넣기 전 모델의 기록이다.

| Mutation | Checked rule | Distinct states | Depth | TLC exit |
| --- | --- | ---: | ---: | ---: |
| Warn for a file error alone | `FileErrorAloneDoesNotWarn` | 62 | 4 | 12 |
| Ignore invalid field text | `DirtyCloseRequiresDiscard` | 46 | 4 | 12 |
| Ignore a restart-only change | `DirtyCloseRequiresDiscard` | 40 | 4 | 12 |
| Ignore unsaved search edits | `DirtyCloseRequiresDiscard` | 56 | 4 | 12 |
| Ignore Add-field text | `NoImplicitListDraftDiscard` | 52 | 4 | 12 |
| Ignore a failed settings save | `DirtyCloseRequiresDiscard` | 266 | 5 | 12 |
| Ignore a failed search save | `DirtyCloseRequiresDiscard` | 339 | 5 | 12 |
| Warn for saves the store owns | `ApplyInFlightDoesNotWarn` | 68 | 4 | 12 |
| Discard on a second close request | `DirtyCloseRequiresDiscard` | 146 | 5 | 12 |
| Omit the current-window ID comparison | `StaleCloseKeepsCurrentWindow` | 942 | 6 | 12 |
| Omit the current-window ID comparison | `StaleCloseCannotRemoveCurrentWindow` | 942 | 6 | 13 |
| Reuse a window ID | `FreshSettingsWindowId` | 102 | 4 | 13 |
| Leave the warning unarmed | `ProtectedDraftCanShowCloseWarning` | 10 | 3 | 12 |
| Accept a live change after quit starts | `NoLiveSaveEscapesQuitDrain` | 29 | 3 | 12 |
| Accept a settings save after quit starts | `NoSubmissionAfterQuit` | 29 | 3 | 13 |
| Accept a search save after quit starts | `NoSubmissionAfterQuit` | 29 | 3 | 13 |
| Drop settings text still being typed at quit | `NoLiveSaveEscapesQuitDrain` | 248 | 5 | 12 |
| Drop search text still being typed at quit | `NoLiveSaveEscapesQuitDrain` | 327 | 5 | 12 |
| Skip waiting for the live writer | `NoLiveSaveEscapesQuitDrain` | 117 | 4 | 12 |
| Skip waiting for the settings writer | `NoLiveSaveEscapesQuitDrain` | 248 | 5 | 12 |
| Skip waiting for the search writer | `NoLiveSaveEscapesQuitDrain` | 326 | 5 | 12 |
| Keep the settings window open into quit drain | `SettingsClosedForDrain` | 23 | 3 | 12 |
| Allow restart during quit | `NoRestartDuringQuit` | 316 | 5 | 12 |
| Allow restart during quit | `ApplyCompletionDoesNotRestartDuringQuit` | 316 | 5 | 13 |
| Accept a search save during restart apply | `NoConcurrentApplyAndSearchSave` | 83 | 4 | 12 |
| Accept a search save after restart is requested | `NoSearchSaveStartedWhileRestarting` | 111 | 4 | 12 |
| Start restart apply during a search save | `NoConcurrentApplyAndSearchSave` | 88 | 4 | 12 |
| Start restart apply with a failed search save | `RestartKeepsUnsavedEdits` | 921 | 6 | 12 |
| Allow edits during restart apply | `RestartKeepsUnsavedEdits` | 115 | 4 | 12 |
| Drop a newer edit when a save succeeds | `AcceptedEditsStayRecoverable` | 254 | 5 | 12 |
| Drop a newer edit when a save fails | `AcceptedEditsStayRecoverable` | 254 | 5 | 12 |
| Do not keep a failed restart draft | `AcceptedEditsStayRecoverable` | 436 | 6 | 12 |
| Do not keep a failed search list | `AcceptedEditsStayRecoverable` | 95 | 4 | 12 |
| Clear a failed search list when the window closes | `AcceptedEditsStayRecoverable` | 922 | 6 | 12 |
| Restart to update without the store check | `RestartKeepsUnsavedEdits` | 72 | 4 | 12 |
| Restart externally without the store check while a window is open | `SafeExternalRestart` | 72 | 4 | 12 |
| Restart externally while typing waits | `SafeExternalRestart` | 72 | 4 | 12 |
| Restart externally over an open draft | `SafeExternalRestart` | 42 | 4 | 12 |
| Restart externally over a failed search save | `SafeExternalRestart` | 921 | 6 | 12 |
| Drop the submitted draft at apply | `SavingApplyRetainsSubmittedDraft` | 37 | 4 | 12 |
| Clear the window draft when a search save finishes | `SearchCompletionPreservesOtherWindowDraft` | 140 | 5 | 13 |
| Confirm a short hold | `UnsavedSearchDiscardNeedsHold` | 33 | 4 | 12 |
| Discard unsaved search edits with one click | `UnsavedSearchDiscardNeedsHold` | 10 | 3 | 12 |
| 즉시 반영 설정을 저장 중이거나 실패해도 외부 재시작 허용 | `LiveSafeAtRestart` | 28 | 3 | 13 |
| Restart while a list conflict remains | `RestartKeepsUnsavedEdits` | 75 | 4 | 12 |
| Forget a conflicting list after saving the rest | `AcceptedEditsStayRecoverable` | 75 | 4 | 12 |
| Forget the other drafts when the file's list is used | `AcceptedEditsStayRecoverable` | 264 | 5 | 12 |
| Forget the other drafts when typing is withdrawn | `AcceptedEditsStayRecoverable` | 94 | 4 | 12 |
| Withdraw a value that is already being written | `AcceptedEditsStayRecoverable` | 388 | 5 | 12 |
| Withdraw typing during restart apply | `RestartKeepsUnsavedEdits` | 1,247 | 6 | 12 |
| Switch games over text left in a disabled feature | `GameSwitchKeepsRetainedInput` | 69 | 4 | 12 |
| Switch games over an open draft | `SafeExternalRestart` | 47 | 4 | 12 |
| Switch games without the store check | `SafeExternalRestart` | 101 | 4 | 12 |
| Switch games while a note save is pending | `SafeExternalRestart` | 85 | 4 | 12 |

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

To draw the main flow, run the following from that scratch directory. Set `$statechart` to the pstack statechart skill's `scripts/statechart.ts`. Use a new output directory for each rerun.

```powershell
node --disable-warning=ExperimentalWarning $statechart SettingsPersistence.tla --config SettingsPersistenceFlow.cfg --view view.mjs --out flow-chart
```

The full config passes through the same command, but it exceeds the 500-state chart budget, so the command writes only a report.

The flow configuration explores one window, one representative restart-only change, one button edit, live save, explicit dirty close and graceful quit. It leaves out failed saves, typing pauses and search saves. The view merges request and delivery for ordinary closes and merges shutdown setup with draining. It collapses transitions that retain the same label.

## Bounds and assumptions

- The full config explores two independent projections. One tracks the hold that discards unsaved search edits. The other tracks settings, search and live saves, close warnings, restarts and quit draining, with two window IDs, one pending close event and one representative window-held edit kind at a time. The projections do not establish cross-projection interleaving properties.
- 창에만 남는 편집은 종류마다 대표 하나로 본다. `listDraft`는 추가 전 목록 입력과 묶음을 찾지 못한 채팅 명령, 메모 편집기의 미제출 초안, 맵 기록이 켜져 있을 때의 새 맵 메모, 알람이 켜져 있을 때의 추가 전 알람, 제출되지 않은 추적 이름을 나타낸다. `offDraft`는 입력한 뒤 기능을 꺼서 남은 맵 메모와 알람 글을 나타낸다. 즉시 반영 설정 저장 실패는 failed로 남고, 재시도는 ChangeLiveSetting으로 나타낸다. 이미 큐에 보낸 메모와 알람의 저장 대기·실패는 창 밖에서도 `note`에 남는다. 저장하는 동안 여러 번 맡은 편집은 마지막 종류만 남긴다. 여러 종류의 초안을 동시에 편집하는 상황과 저장 중 입력 이벤트의 전체 순서, 종료 중 작업 핸들을 가져가는 개별 단계는 생략했다.
- 재시작 적용을 저장하는 동안에는 `RejectedNoteEdit` 하나가 새로 생기는 초안을 대표한다. 맵 메모, 알람, 추적 이름 칸의 글과 처리 중인 붙여넣기는 `restart_to_apply_keeps_text_typed_during_the_settings_write`와 `restart_to_apply_waits_for_a_paste_started_during_the_settings_write`가 검사한다.
- 다시 연 창은 진행 중인 검색 저장이 끝나야 목록을 읽지만, 모델은 그 전에도 새 검색 저장을 허용한다. 실제보다 넓은 가정이다.
- Native window loss is an external input for stale-event verification. The single-message bound, successful opens, valid apply inputs, one worker per save type, and abstract file errors exclude queue failures, OS focus and calibration behavior, IME timing, simultaneous edit combinations, file contents, partial CSV writes, and filesystem atomicity.

## Not covered

- 설정 창이 닫힌 뒤 실패한 설정·정규식·즉시 반영 설정 저장은 종료를 막지 않는다. 모델은 이때의 알림을 검사하지 않는다.
- 프리셋 이름, 슬롯 이름, 한글 조합, 켜 둔 기능의 빠른 메모 입력은 외부 재시작을 막지만 모델에 없다. 게임 전환이 따로 확인하는 붙여넣기 대기, 빠른 메모 창, 메모 색과 보관함 범위 입력, 슬롯 가져오기와 저장 실패도 모델에 없다. 빠른 메모 입력, 메모 색 입력, 확정하지 않은 진행 조건은 닫기 경고 대상이 아니다.
- 길게 누르기의 포인터 위치와 시간 측정, 정규식 화면 밖의 길게 누르기는 확인하지 않는다.

## Maintain

Replay a reported path against the current Rust entry points, one action at a time. Run any mutation on a scratch copy and restore the production predicates in the checked-in spec. Use `maintain-formal-verification-skill` after covered changes and advance the sync commit only after source review and TLC.
