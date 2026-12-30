---
name: verify-settings-persistence
description: "TLC for immediate settings saves, restart apply, search lists, close warnings, stale messages, quit draining and hold-to-discard."
---

# Verify Settings Persistence

## Promises

앱과 외부 편집기가 중복 그룹을 추가하거나 삭제하면 화면에 남은 값이 같아도 모델에서는 파일과 초안을 서로 다른 값으로 본다. 이 구분은 `adding_matching_duplicates_in_the_file_and_window_is_a_conflict`와 `deleting_different_duplicates_in_the_file_and_window_is_a_conflict`에서 검사한다.

중복 채팅 그룹은 화면에 보이는 값이 같아도 배열 원문이 바뀌면 `Clashes`의 외부 변경에 해당한다. 충돌 안내 뒤 다시 바뀌면 `ChooseList("changed")`에 해당한다. 모델은 원문을 파싱하지 않는다. 원문 판별과 다른 설정의 부분 저장은 `changed_duplicate_group_comments_block_only_the_group_edit`, 충돌 안내와 재확인은 `externally_reordered_duplicate_chat_groups_show_the_list_conflict`로 검사한다.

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
| `ExitPolicy`, `AutomaticExitSafe`, `AutomaticExitProperty` | 종료 종류에 맞는 차단 사유를 사용하며 닫힌 창의 미완료 저장과 실패도 자동 종료를 막는다. |
| `QuitRetriesFailures`, `NoRepeatedRetry`, `SafeRetryMode`, `DiscardRestoresLive` | 종료 직전 남은 실패를 한 번만 재시도한다. 버린 즉시 반영 값과 이전 덮어쓰기 승인을 되살리지 않는다. |
| `DeliveryCorrect`, `EditorGuards` | 닫힌 창의 실패를 알리고 저장 전 감시 결과를 무시한다. 검색 Enter와 오류 유지, 메모 중복 조건을 검사한다. |
| `SavedBeforeDelivery`, `DeliveryPreservesNewer`, `FollowupSurvives` | 저장소가 결과 전달 전에 실행값을 바꾼다. 늦은 수신이 새 편집을 덮지 않으며 뒤따르는 쓰기를 유지한다. |
| `SearchLineage`, `MemoSafety`, `CheckRelease` | 후속 검색의 파일 기준과 최신 내용, 바뀌었다 돌아온 메모의 버전, 해제 시점의 누르기 유효성을 확인한다. |
| `DrainProgress`, `FlowDrainProgress` | 종료 후 회수할 작업을 계속 진행할 수 있으면 무한히 미루지 않는 조건에서 종료 대기가 끝난다. |
| `TimerButtonTargets` | 저장한 타이머를 누른 뒤 같은 자리에 다른 타이머가 오면 새 타이머를 시작하거나 삭제하지 않는다. |
| `RestartFailureAppliesSavedSettings` | 재시작 실패 후에도 저장된 값 중 실행 중 바꿀 수 있는 설정을 반영한다. |

일반 닫기와 트레이·메뉴 종료는 열린 창에서 같은 경고 조건을 쓴다. 모델은 경고 전이와 일반 닫기 결과를 검사한다.

## Coverage Record

- 현재 기준은 `9cef00be2d15`이다. [39개 소스 대조와 한계](../../../tools/formal-traces/verify-settings-persistence/AUDIT.md)를 확인한다.
- 이전 기준 커밋은 `b8c3b2ae`이다. `121b4834..b8c3b2ae`에서 매니페스트 39개 경로(앱 37개, 코어 2개)를 대상으로 `git log`를 집계한 결과 64개 커밋에서 34개 파일이 바뀌었다.
- 추가한 다섯 경로에서 저장·종료 규칙에 영향을 주는 변경을 대조했다. 세 코디네이터 파일의 저장 결과 전달과 재시작 실패 처리, `ui/notepad`의 메모·빠른 메모 종료 판정, `map_tracker`의 메모 중복·용량 검사를 아래에서 다룬다. `NoteRevisionSafety`는 삽입과 일괄 삭제에서 거절 시 버전 유지, 두 조건 일치 시에만 삭제를 검사한다. 메모 시계 동작은 Rust의 `clear_notes_requires_the_same_revision_but_ignores_ticks_and_rejected_edits`가 확인한다.
- PR #433(`373509dc`, `9ab5f667`)의 카드 여백과 단축키 클릭 영역, 찾기·접근성·문구·키 반복 처리, 비동기 창 생성의 성공 경로는 저장과 닫기 순서를 바꾸지 않는다. 빈 색상 허용은 유효 입력, 보관함 휠 설정은 일반 설정 변경으로 대표한다. `SaveTarget`별 CSV 처리와 종료 전 보관함 편집 수거는 별도 경로다.
- 같은 화면의 찾기 결과를 열면 슬롯 편집과 새 창별 설정 행, 삭제한 항목의 되돌리기가 유지된다. 화면을 떠날 때만 이 상태를 정리한다. 저장과 재시도 순서는 같다. 이 탐색 동작은 모델 범위 밖이며 `finder_keys.rs`의 `finder_same_section_*` 테스트에서 확인한다.
- 창별 설정은 별도 화면에서 기존 즉시 저장과 삭제 되돌리기를 사용한다. 단축키를 지정할 때 한 줄에 넣기 어려운 충돌 안내는 하단 띠에 표시한다. 저장 경로는 그대로다.
- 찾기에서 Enter를 누르면 클릭과 같은 경로로 이동한다. 가이드와 슬롯 전환, 업데이트 설정의 위치만 찾아가며 검색이나 이동으로 해당 값을 저장하지 않는다. 한글 조합 중 제출과 Esc 조합 키의 우선순위는 Rust 테스트에서 확인한다.
- 홈의 스위치는 기존 편집 경로를 쓰고 글꼴과 불투명도는 update_live를 거쳐 apply_live로 보낸다. 설정 찾기의 확정된 검색어는 저장할 초안이 아니다. 한글 조합이나 붙여넣기가 끝나지 않았으면 닫기, 외부 재시작, 적용 완료 후 재시작에서 다시 확인한다. 개별 입력과 포커스 전환은 Rust에서 검사한다. 모델의 ApplySaved는 목록, 빠른 메모, 찾기 입력을 구분한다.
- 설정 창은 값을 바꿀 때마다 `settings_edit/state.rs`의 `commit_edits`로 저장할 수 있는 값을 `settings_window/persistence.rs`의 `SettingsStore::commit`에 맡긴다. 창에는 재시작이 필요한 폴더, 오류가 있는 값과 아직 제출하지 않은 입력이 남는다. `ui/pending_settings.rs`의 `committable`, `rebase`, `restore_restart_values`가 저장할 값과 남길 값을 나눈다.
- `persistence.rs`의 `save_wanted`와 `save_finished`는 저장하는 동안 맡은 편집을 이어서 저장한다. `use_file_list`와 `finish_list_choice`는 충돌한 목록을 파일 값으로 되돌린다. `withdraw_typing`은 치던 칸의 글이 잘못되면 아직 쓰지 않은 앞부분만 거둔다. `settings_edit/apply.rs`의 `can_restart`와 `restart_to_apply`는 재시작이 필요한 값을 함께 저장한다. `settings_edit/datapack_row.rs`의 업데이트 줄은 `restart_to_update`를 부른다. 설정 저장 중에도 메모나 알람을 바꿀 수 있다. 저장 완료 때 `QolModel::has_unsaved`나 창의 `has_input_in_progress`가 참이면 설정만 적용한다.
- 검색 목록은 `settings_edit/search/mod.rs`의 `commit_search_edits`와 `save_search`가 `commit_search`에 맡기고 `save_search_pending`이 쓴다. 저장에 실패한 목록은 `search_failed`에 남는다. `ReadyState::restore`는 실패했던 덮어쓰기를 복구해도 사용자가 다시 확인하기 전에는 자동 저장하지 않는다.
- 즉시 반영 설정은 `settings_window/sections.rs`의 `update_live`와 `character_settings.rs`가 `apply_live`에 맡긴다. `save_pending`에서 쓰기 전후 버전을 대조한다.
- 닫기는 `settings_window/mod.rs`의 `request_close`, `warn_before_close`, `has_unsaved_edits`, `discard_and_close`, `settings_window/messages.rs`의 경고 단추, `frame.rs`의 `close_armed` 정리, `settings_edit/state.rs`의 `has_unsaved_settings`와 `list_draft_key`, `settings_window/map_notes.rs`의 새 메모 초안, `character_settings.rs`의 추적 이름 제출·조합·거절, `settings_window/timer_list.rs`의 이름과 시간, `app/settings_door.rs`의 `finish_close`를 확인한다.
- `exit.rs`의 `ExitKind::blocks`를 `Blocks`로 옮겼다. `ExitPolicy`는 Rust의 `unsettled_exit_policy_matrix`와 같은 80개 조합을 종료 종류별 허용·차단 집합으로 대조한다. `mod.rs`의 `allow_restart`가 창 갱신에 성공하면 경고는 항상 ManualRestart 기준이고 반환값은 요청 종류의 차단 여부를 뒤집은 값이다. `frame.rs`는 표시 중인 경고가 여전히 유효한지 다시 본다.
- `persistence.rs`의 `blocks_exit`, `mod.rs`의 `blocks_exit`, `notepad.rs`의 `QolModel::blocks_exit`, `coordinator/{attachment,lifecycle,menu/commands,tray}.rs`의 호출을 구분한다. `AutomaticExitSafe`는 자동 종료와 업데이트 자동 재시작 판정을 모든 실행 상태에서 검사한다. `AutomaticExit`는 차단 사유가 없으면 `AutoClose`와 `AutoRestart` 모두 `Draining`으로 보낸다. `AutomaticExitProperty`는 `autoExit`로 일반 종료와 구분하고 전이 직전의 창과 저장 상태를 검사한다. `AutoRestart`는 `externalRestart`를 켜므로 `SafeExternalRestart`도 검사한다. 일반 종료는 열린 창에서만 Quit 경고를 거친다. `graceful_quit`은 `begin_quit`과 창 닫기를 첫 await 전에 끝낸다.
- `coordinator/mod.rs`의 `subscribe_settings_saves`, `subscribe_background_save_failures`와 `coordinator/menu/mod.rs`의 수신을 `EmitResult`와 `DeliverResult`로 나눈다. `WatchResult`는 검색 저장 시각과 감시 읽기 시각을 비교한다.
- `save_finished`가 `ApplySaved`에서 실행값과 재시작 실패를 동기화한다. `ApplySavedSettings`는 코디네이터가 `store.running()`을 읽는 수신 단계다. 이 사이에 `CommitSetting`, `RequestClose`, `DeliverClose`, `QuitAndCloseSettings`가 올 수 있다.
- `app/coordinator/settings_apply.rs`를 바꾼 커밋 5개를 확인했다. 단축키 충돌 해소 후 재연결, 시세 요청 취소와 보관함 시세 반영, 로그 경로 변경 시 미궁 위치 초기화는 저장 후 실행값에 영향을 준다. 새 저장이나 종료 조건은 추가되지 않았다.
- `ui/notepad.rs`의 `AlarmView::start_saved`는 표시한 타이머가 목록에 남아 있는지, `ui/settings_window/timer_list.rs`의 `TimerList::row`는 같은 행에 남아 있는지 확인한다. 다시 그리면 GPUI가 이름과 시간으로 만든 같은 `ElementId`에만 클릭을 보낸다고 가정한다. 실제 누름과 뗌은 `crates/app/tests/race_stress/alarm.rs`에서 확인한다.
- `TimerButtonTargets`는 전체 설정의 `off` 단계에서 시작·삭제, 다시 그리기 전후, 이름 유무를 조합한다. 첫 행의 원래 값, 새 값을 다시 누르기, 시간 변경, 이름 변경, 빈 목록, 둘째 행 이동까지 여섯 경우씩 총 48개를 검사한다. 버튼은 활성 상태이며 알람 실행과 파일 쓰기 결과는 이 결정표 밖이다.
- `EditorGuards`는 입력 조건의 정의를 대조하는 결정표 검사다. 실제 편집 전이는 Rust 테스트로 확인한다. `search_editor.rs`의 `search_enter_does_not_cancel_a_pending_paste`, `search_enter_does_not_advance_during_a_discard_hold`, `search_navigation_does_not_retry_a_failed_save`가 Enter와 오류 유지를 다룬다. `maps_and_presets.rs`의 `duplicate_past_run_keys_cannot_open_an_ambiguous_editor`, `full_map_notes_keep_new_text_and_reject_duplicates`가 기록 키와 메모 조건을 다룬다. 빠른 메모는 `rc01_quick_note_draft_warns_only_when_enabled`가 확인한다.
- 길게 누르기는 `search/render.rs`의 `footer`, `settings_window/page_hold.rs`, `ui/widgets/hold_confirm.rs`에서 확인한다. CSV 재시도는 `slot-persistence`가 검증한다.
- **Files:** `spec/SettingsPersistence.tla` with `SettingsPersistence.cfg` for the full audit and `SettingsPersistenceFlow.cfg` for the main-flow chart. Both use `spec/view.mjs`.
- `SettingsNotHiddenWithoutBlocked` lives in the sibling `verify-coordinator-lifecycle` check and covers calibration window hiding.

### 바뀐 약속

- `4f730ca7` 이전에는 설정 창이 닫히면 저장 실패가 자동 종료를 막지 않았다. 이제 일반 설정 실패와 즉시 반영·검색 저장 실패(외부 변경 포함)가 자동 종료를 막고, 수신 시 창이 없으면 `settings-save-error` 알림을 큐에 넣는다. 근거는 `lifecycle.rs`의 `rc01_closed_settings_*` 세 테스트다.
- 종료 때 입력 대기만 처리하던 경로가 기존 실패도 한 번 재시도한다. 재시작 초안은 실행 없이 저장하고 검색 덮어쓰기 승인은 재사용하지 않는다. 열린 창에서는 즉시 반영 실패도 경고하며 버리면 저장된 값으로 복원한다. `apply_lifetime_tests.rs`의 `rc01_quit_*`와 `rc01_live_failure_warns_before_tray_quit`가 근거다.
- `4f730ca7`부터 켜진 빠른 메모의 공백 아닌 글은 `list_draft_key`에 들어가 닫기와 종료를 경고하고 적용 후 재시작도 막는다. 끈 기능의 글은 게임 전환만 막는다(`rc01_quick_note_draft_warns_only_when_enabled`). 별도 빠른 메모 창의 QuickNote 사유와 구분한다.
- `b6abbe8d`에서 종료 판정을 통합했다. 저장 후 재시작이 실패하면 이전 실행값을 그대로 두던 경로가 즉시 적용 가능한 값만 반영한다. D08-08의 근거는 `failed_restart_applies_saved_timing_but_keeps_the_running_pack`이다.
- `b6abbe8d`의 검색 편집기는 붙여넣는 동안 Enter를 소비하고 길게 누르는 동안 검색 Enter 처리를 건너뛴다. 접기와 선택은 복사 피드백만 지운다. 실패한 초안이 실제로 달라지면 오류를 지울 수 있다. `766d32a8`부터 직접 전달된 검색 저장보다 먼저 읽은 감시 결과만 무시한다(`saved_search_survives_a_stale_watcher_read`).
- `7eb7a339`의 `ambiguous_run`은 시작 시각과 지역 ID가 같은 기록이 둘 이상이면 편집 시작과 수정을 거절한다. 새 메모도 `MapNote::fits_in`으로 같은 글과 용량 초과를 거절한다.

- `88b14174`가 저장할 값을 창의 초안에서 저장소로 옮겼다. 창을 닫아도 맡긴 저장은 끝나므로 경고하지 않는다. 대신 일반 설정의 저장 실패와 `search_failed`는 닫기 경고 대상이다(`56653566`).
- 같은 커밋부터 `busy`는 재시작하지 않는 설정 저장과 검색 저장의 겹침을 막지 않는다. 두 저장은 다른 파일을 쓰고 `file_write`로 순서를 지킨다. `NoConcurrentApplyAndSearchSave`는 재시작 적용만 검사한다.
- `0dc31e7d`가 두 번 눌러 확정하는 확인을 없애 `AtMostOneSearchModal`이 가리키던 상태가 사라졌다. `64254eb7`부터 다시 읽기와 처음으로 되돌리기는 저장하지 않은 편집이 있을 때 길게 눌러야 하며, `UnsavedSearchDiscardNeedsHold`가 이를 검사한다.

- `bbfb392d`와 `19897387`부터 끈 기능의 칸에 남은 글은 닫기, 종료와 직접 재시작을 막지 않는다. `NothingUnsaved`가 이 글(`offDraft`)을 허용한다. `4e4e9065`는 게임 전환만 이 글을 기다리게 했고 `GameSwitchKeepsRetainedInput`이 이를 검사한다.

### 설정과 종료 동기화

저장소가 즉시 적용값과 저장을 맡은 설정을 소유한다. 저장되지 않은 최신 버전이 있으면 같은 작업이 다시 쓴다. 최신 버전의 쓰기가 실패하면 `live = "failed"`로 재시작을 막고 재시도나 변경을 기다린다. 전체 모델은 창이 열려 있지 않아도 즉시 적용값을 받고, 종료가 시작된 뒤에는 창 없이도 설정과 검색 저장을 요청할 수 있다고 가정해 거절을 확인한다. 주 흐름은 열린 창의 조작만 허용한다.

`apply`는 `ApplyState`를, `restart`와 `next`는 `ApplyState::Saving`의 재시작 여부와 저장하는 동안 맡은 편집을 나타낸다. `unsaved`는 저장소의 `Draft`에 저장하지 않은 편집이 있다는 뜻이다. `Draft`는 키마다 처음 고칠 때 본 값(`seen`)과 저장할 값(`to`)을 담으며, 둘이 다르면 저장하지 않은 편집이다. 바깥에서 바뀐 목록이 있으면 `Draft::save`가 그 목록만 남기고 나머지를 저장하고, `ApplySavedExceptList`가 이를 나타낸다. `SaveFailed`에서 나가는 길은 다시 저장, 되돌리기, 새 편집, 그리고 충돌한 목록의 초안만 버리는 `use_file_list`다. `begin_quit`은 치던 글의 저장을 시작하고, 새 요청을 막고, 즉시 저장·설정 저장·검색 저장 작업을 회수해 대기할 수 있게 한다. 종료 측으로 넘어간 작업도 완료까지 모델에서 진행 중으로 센다. 실제 파일 병합, 목록을 `Draft::seen`과 견주는 충돌 검사, 읽는 동안 바뀐 파일을 거절하는 규칙, 실패 시 기준값 보존은 Rust 시험으로 확인한다.

### 코어 리플레이

Java 21에서 `bash tools/formal-traces/run.sh --negative verify-settings-persistence`로 [설정 초안과 맵 메모](../../../tools/formal-traces/verify-settings-persistence/README.md)를 재생한다. 전체 모델에서 메모를 8개까지 넣고 조건부 삭제를 시도한다. `MemoInit`은 별도로 삭제 후 복원과 판 수 변경을 검사한다. 버전 비교를 생략한 변이는 `NoteRevisionSafety`가 검출했다. 일부 저장 뒤에 실패를 지우는 변이는 `AcceptedEditsStayRecoverable`이 검출했다.

### Recorded checks

Java 21에서 전체 설정 2,343,453개 생성, 257,077개 고유 상태, 주 흐름 128개 생성, 63개 고유 상태가 통과했다. 41개 Rust 시나리오에서 143개 이벤트를 재생했다. 충돌 보고 순서를 뒤집으면 `ListCopiesSafe`, 취소를 파일 선택으로 처리하면 `ListChoiceIsLocal`, 저장 완료를 막으면 `ListSaveReturns`가 실패했다.

이전 검사에서 메모와 일부 저장을 보강한 전체 설정은 1,478,951개 생성, 135,259개 고유 상태, 주 흐름은 110개 생성, 58개 고유 상태로 통과했다. 아래는 이전 기준 기록이다.

TLC 2.19 (rev 5a47802), Temurin 25, one worker, fingerprint 0. Depth includes the initial state.

| Run | Generated / distinct states | Depth | Exit |
| --- | ---: | ---: | --- |
| Full config | 1,469,860 / 126,301 | 21 | TLC 0 |
| Flow config | 110 / 58 | 8 | TLC 0 |

깊이는 같은 설정으로 임시 복사본에서 확인했다.

이전 모델은 전체 908,774 / 72,412, 주 흐름 93 / 45로 통과했다. 재시도를 넣은 첫 모델은 빈 초안 재시도 뒤 목록 충돌을 만들어 `NoSubmissionAfterQuit`가 실패했다. `Draft::save`는 제출한 변경이 있어야 목록 충돌을 만들며 일반 쓰기 오류는 초안 차이를 만들지 않는다. 이 두 전이를 수정하고 속성은 유지했다.

임시 복사본에서 해당 규칙만 남기고 한 번에 한 조건을 바꿨다. 기본은 전체 설정이며 주 흐름은 별도 표시했다. 종료 코드 12는 불변식, 13은 전이 속성 위반이다.

| 변이 | 검출 규칙 | TLC 종료 코드 |
| --- | --- | ---: |
| 게임 전환에서 꺼진 기능의 글 무시, 경고 기준을 요청 종류로 변경, 반환 기준을 수동 재시작으로 고정(각각) | `ExitPolicy` | 12 |
| 창이 열려 있어도 `AutoClose`, `AutoRestart`를 각각 허용(전체·주 흐름, 깊이 3) | `AutomaticExitProperty` | 13 |
| 자동 종료에서 저장소 무시(전체·주 흐름) | `AutomaticExitSafe` | 12 |
| 창이 닫힌 실패 알림 누락, 검색 성공 전달 누락, 저장과 동시인 감시 읽기 무시(각각) | `DeliveryCorrect` | 12 |
| 버튼 ID에서 이름이나 시간 제거, 시작·삭제 시 현재 목록 대조 생략(각각) | `TimerButtonTargets` | 12 |
| 붙여넣기 또는 길게 누르는 중 Enter 허용, 탐색으로 오류 지우기, 같은 키 두 건 편집 허용(각각) | `EditorGuards` | 12 |
| 즉시 반영·일반 설정·검색의 종료 재시도 각각 생략 | `QuitRetriesFailures` | 13 |
| 종료 대기 완료 시 실패한 즉시 반영 저장을 다시 예약 | `NoRepeatedRetry` | 13 |
| 종료 때 검색 덮어쓰기 유지(생성 6,808개, 고유 1,986개, 깊이 6) | `SafeRetryMode` | 13 |
| 버린 즉시 반영 실패를 남김 | `DiscardRestoresLive` | 13 |
| 빠른 메모 또는 즉시 반영 실패 경고 제거 | `ProtectedDraftCanShowCloseWarning` | 12 |
| 재시작 실패 후 저장값 동기화 생략(생성 1,490개, 고유 613개, 깊이 5) | `RestartFailureAppliesSavedSettings` | 12 |

#### 이전 동기화의 변이 기록

아래 상태 수와 깊이는 각 변이를 실행한 당시 모델 기준이다.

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

저장소 루트에서 실행한다. 스크립트가 임시 폴더를 만들고 정리한다. Java와 Git Bash가 필요하다. 로컬 JAR을 쓰려면 `TLA2TOOLS`에 경로를 설정한다.

```powershell
$env:PATH = "C:\Program Files\Git\usr\bin;C:\Program Files\Git\bin;" + $env:PATH
& "C:\Program Files\Git\bin\bash.exe" tools/check-formal-models.sh verify-settings-persistence
python -B .github/scripts/formal_coverage.py check
```

To draw the main flow, run the following from a fresh scratch copy of the spec directory. Set `$statechart` to the pstack statechart skill's `scripts/statechart.ts`. Use a new output directory for each rerun.

```powershell
node --disable-warning=ExperimentalWarning $statechart SettingsPersistence.tla --config SettingsPersistenceFlow.cfg --view view.mjs --out flow-chart
```

The full config passes through the same command, but it exceeds the 500-state chart budget, so the command writes only a report.

The flow configuration explores one window, one representative restart-only change, one button edit, live save, explicit dirty close, automatic close, automatic update restart and graceful quit. It leaves out failed saves, typing pauses and search saves. The view merges request and delivery for ordinary closes and merges shutdown setup with draining. It collapses transitions that retain the same label.

## 두 목록을 함께 저장할 때

`ListInit`은 시간 설정 한 개와 자동 교정 사전, 실행 파일 목록을 다룬다. `SkipConflict`는 쓰기 사본에서만 먼저 충돌한 키를 뺀다. `SettleLists`는 나머지 키를 쓰고 충돌을 보고한다. `ChooseList`에서 취소하거나 같은 키의 파일 내용이 또 바뀌면 두 편집을 보존한다. 파일 선택이 유효하면 고른 키만 버린다. `ListSaveReturns`는 쓰기 중 `Next`가 실제로 허용하는 단계에만 약한 공정성을 적용해 결과를 돌려주는지 확인한다. 사용자가 선택하거나 재시도한다는 가정은 없다.

쓰기 처리를 정의한 채 `Next`에서 `TwoListNext` 호출만 막아도 `ListSaveReturns`가 실패한다. 한 번의 `Draft::save` 안에서 파일은 고정하고, 파일을 선택하기 직전에 같은 키가 바뀔 수 있다.

## Bounds and assumptions

- 전체 검사는 저장 수명 주기와 편집기·메시지 검사를 분리한다. 창 ID 두 개, 닫기 메시지 한 개, 창 초안 한 종류, 저장 종류별 작업 한 개와 후속 요청 한 개가 상한이다. 기존 상한은 줄이지 않았다. 주 흐름은 창 하나와 성공 경로만 쓰며 `AutomaticExitSafe`와 `AutomaticExitProperty`도 검사한다.
- 별도 검사에서는 저장 결과 한 개를 전달한다. 저장 시각은 1, 읽기 시각은 0·1·2이며 창 존재 여부는 수신 시 결정한다. Enter는 검색 입력에 초점이 있고 편집 가능한 경우만 다룬다. 맵 기록 키 일치 수는 0·1·2로 대표한다. `SearchSaveFailed`는 실패한 쓰기의 모드를 `searchFailMode`에 기록한다. 별도 `BatchInit`이 쓰기 중 최신 내용과 처음 제출한 모드를 함께 보존하는지 검사한다. `SafeRetryMode`는 종료 전후를 비교해 `Overwrite`가 `IfUnchangedNone`으로 바뀌고 `IfUnchangedBytes`와 `IfUnchangedNone`은 유지되는지 검사한다.
- 창에만 남는 편집은 종류마다 대표 하나로 본다. `listDraft`는 추가 전 목록 입력과 묶음을 찾지 못한 채팅 명령, 메모 편집기의 미제출 초안, 맵 기록이 켜져 있을 때의 새 맵 메모, 알람이 켜져 있을 때의 추가 전 알람, 제출되지 않은 추적 이름을 나타낸다. `quickNote`는 활성화된 빠른 메모의 미제출 글이다. `offDraft`는 입력한 뒤 기능을 꺼서 남은 빠른 메모, 맵 메모와 알람 글을 나타낸다. 즉시 반영 설정 저장 실패는 failed로 남고, 재시도는 ChangeLiveSetting으로 나타낸다. 이미 큐에 보낸 메모와 알람의 저장 대기·실패는 창 밖에서도 `note`에 남는다. 저장하는 동안 여러 번 맡은 편집은 마지막 종류만 남긴다. 여러 종류의 초안을 동시에 편집하는 상황과 저장 중 입력 이벤트의 전체 순서, 종료 중 작업 핸들을 가져가는 개별 단계는 생략했다.
- 재시작 적용을 저장하는 동안에는 `InputDuringRestartSave`가 목록, 빠른 메모 또는 진행 중인 찾기 입력을 만든다. 맵 메모, 알람, 추적 이름 칸의 글과 처리 중인 붙여넣기는 `restart_to_apply_keeps_text_typed_during_the_settings_write`와 `restart_to_apply_waits_for_a_paste_started_during_the_settings_write`가 검사한다.
- 다시 연 창은 진행 중인 검색 저장이 끝나야 목록을 읽지만, 모델은 그 전에도 새 검색 저장을 허용한다. 실제보다 넓은 가정이다.
- 저장 완료와 코디네이터 수신 사이에는 후속 편집과 닫기, 종료를 허용한다. 수신 대기 중 두 번째 완료는 넣지 않는다. `ApplySavedExceptList`도 저장한 값은 반영한다. `PartialSaveKeepsConflict`는 이때 미해결 목록을 실패 상태로 유지하는지 확인한다.
- Native window loss is an external input for stale-event verification. The single-message bound, successful opens, valid apply inputs, one worker per save type, and abstract file errors exclude queue failures, OS focus and calibration behavior, IME timing, simultaneous edit combinations, file contents, partial CSV writes, and filesystem atomicity.

## Not covered

- `RestartInput`, `QuickNote`(별도 빠른 메모 창), `Slots`, `Calibration`, `ActiveSession`은 `ExitPolicy`의 결정표(종료 종류 5개 × 사유 16개, 총 80개 조합)에서만 검사한다. `WindowBlocks`, `GameSwitch`, `AutomaticExit` 전이에서는 이 다섯 사유로 종료를 차단하지 않는다. 실제 사유 생성, 프리셋과 슬롯 이름, 조합 중 글, 창 갱신 실패 시 게임 전환 보류, 비동기 창 열기 실패, 보관함 편집 수거와 CSV 저장은 범위 밖이다.
- 여러 저장 결과 전달과 쓰기 작업의 모든 교차 순서, 채널 전송 실패, 알림 표시·소멸, 여러 감시 결과의 순서, 오류 문구, 검색 초안 내용과 편집 후 오류 해제 시점은 검사하지 않는다. 재시작 실패의 동기화 여부만 검사하며 설정 항목별 병합과 실제 데이터팩 유지는 Rust 시험 범위다.
- 길게 누르기의 포인터 위치와 시간 측정, 정규식 화면 밖의 길게 누르기는 확인하지 않는다.

## Maintain

Replay a reported path against the current Rust entry points, one action at a time. Run any mutation on a scratch copy and restore the production predicates in the checked-in spec. Use `maintain-formal-verification-skill` after covered changes and advance the sync commit only after source review and TLC.
