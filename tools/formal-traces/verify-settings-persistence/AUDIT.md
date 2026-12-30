# 설정 저장과 종료 코드 대조

`2150aa53`의 매니페스트 39개 경로를 대조했다. [Rust 실행](README.md)은 설정 두 키와 메모를 검사한다. 앱의 저장 워커, 창과 코디네이터는 소스와 모델을 대조했다.

| 소스 | Rust의 동작과 대응 전이 |
| --- | --- |
| `core/settings/draft`, `app/ui/pending_settings`, `app/ui/settings_edit/state` | `committable`은 오류가 있거나 재시작이 필요한 키를 보류한다. `commit_edits`의 후속 편집, `Draft::rebase`의 목록 기준 보존, `settle`의 미제출 키 복구를 `CommitSetting`, `RebaseDraft`, `ApplySavedExceptList`와 대조했다. |
| `app/ui/settings_window/persistence` | `commit`은 쓰기 중 마지막 요청의 재시작 여부와 입력 대기를 갱신한다. `save_finished`의 새 요청 판정은 포인터를 비교한다. `ApplySaved`는 최신 값이 이미 파일에 있어도 새 작업을 이어 가며 `FollowupSurvives`가 이 전이를 검사한다. `save_pending`의 즉시 설정은 마지막 버전까지만 저장을 기다린다. |
| `app/app/coordinator/mod`, `app/app/coordinator/menu/mod`, `app/app/coordinator/settings_apply` | `sync_running_settings`는 재시작이 필요한 값은 유지하고, 나머지는 `Applied`와 `RestartFailed`를 보내기 전에 반영한다. `apply_saved_settings`는 수신 시 저장소를 다시 읽는다. 기존의 수신 전 직렬화 가정을 고쳤다. `SavedBeforeDelivery`와 `DeliveryPreservesNewer`가 중간의 제출, 일반 닫기와 종료를 검사한다. 실패 알림은 수신 시 창이 없을 때만 표시한다. |
| `app/ui/settings_edit/search/mod`, `app/ui/settings_edit/search/actions`, `app/ui/settings_edit/search/render` | `ReadyState::restore`는 실패한 덮어쓰기를 재확인한다. `commit_search_edits`와 `save_search_pending`을 대조했다. `SearchLineage`는 두 요청의 모드 9쌍에서 최신 내용을 남기고 성공 시 방금 쓴 바이트, 실패 시 처음 제출한 비교 기준을 보존한다. 종료는 덮어쓰기 승인을 버린다. |
| `app/ui/settings_window/page_hold`, `app/ui/widgets/hold_confirm`, `app/ui/settings_window/messages`, `app/ui/settings_window/frame` | `release`는 500ms 이상이어도 `track`에서 영역, 세대, 창 활성 여부를 다시 본다. `CheckRelease`는 무효 해제와 취소 후 미저장 상태를 보존한다. 화면 변경과 숨은 경고는 누르기를 해제한다. |
| `app/ui/settings_window/mod`, `app/ui/settings_window/exit`, `app/ui/settings_edit/apply`, `app/ui/settings_edit/focus` | `warn_before_close`는 이름 제출부터 시도한다. `blocks_exit`의 사유 16개와 종료 종류 5개, `can_restart`와 `has_input_in_progress`의 시점을 구분했다. 저장 중 새로 시작한 찾기 조합이나 붙여넣기도 `finderInput`으로 닫기와 재시작을 막는다. |
| `app/ui/settings_window/finder`, `app/ui/settings_window/finder_routes`, `app/ui/settings_window/home`, `app/ui/settings_edit/rows`, `app/ui/settings_edit/chat_macro_rows` | `refresh_finder`와 `open_hit`은 저장을 예약하지 않는다. 홈과 설정 행은 기존 스위치와 편집 경로를 사용한다. 추가 전 명령, 배정하지 못한 묶음과 목록 입력은 `listDraft`에 해당한다. |
| `app/ui/settings_window/sections`, `app/ui/settings_window/font_list`, `app/ui/settings_window/window_overrides`, `app/ui/settings_edit/datapack_row`, `app/app/coordinator/panels` | 글꼴, 투명도, 행 복원과 자동 재시작 설정은 `update_live`를 거친다. 패널은 최신 화면 설정과 실행 중인 값을 구분해 읽는다. 업데이트 준비 상태와 사용자가 누른 `RestartToUpdate`의 저장소 검사를 대조했다. |
| `app/ui/character_settings`, `app/ui/settings_window/qol`, `app/ui/settings_window/timer_list`, `app/ui/notepad` | `submit_tracked`는 조합을 기다리고 알람 추가도 붙여넣기 중에는 대기한다. `has_retained_input`, `has_note_input`, `blocks_exit`에서 끈 기능의 입력, 빠른 메모와 저장 대기를 분리한다. |
| `app/ui/settings_window/map_notes`, `core/map_tracker` | `ambiguous_run`은 일치 수가 2 이상인 행을 가려낸다. `edit_run_note`는 정확히 한 행과 달라진 글이 필요하다. `EditorGuards`가 두 조건을 구분한다. `NoteRevisionSafety`가 8개 한도와 삽입 거절을 검사한다. `MemoSafety`는 한 메모를 네 번까지 바꿔 같은 내용으로 돌아와도 오래된 삭제가 실패하는지 검사한다. |
| `app/app/settings_door`, `app/app/coordinator/tray`, `app/app/coordinator/menu/commands`, `app/app/coordinator/lifecycle`, `app/app/coordinator/attachment` | `finish_close`가 지연된 창 ID를 걸러낸다. 트레이 종료, 수동 재시작, 자동 재시작과 `allow_game_switch`의 호출 조건을 구분했다. 게임 전환은 창 갱신 실패나 슬롯 대기에도 보류한다. |

`497dead0`의 [시작 버튼](../../../crates/app/src/ui/notepad.rs#L839)은 타이머가 여전히 목록에 있는지 확인하고, [삭제 버튼](../../../crates/app/src/ui/settings_window/timer_list.rs#L241)은 같은 행에 남아 있는지 확인한다. 다시 그린 뒤 GPUI가 같은 버튼 ID에만 클릭을 보낸다고 가정한다. ID에서 이름이나 시간을 빼면 각각 `TimerButtonTargets`가 초기 상태에서 실패했다.

## 활성 조건과 한계

`DrainProgress`와 `FlowDrainProgress`는 종료 후 계속 가능한 작업을 영원히 미루지 않으면 작업 회수가 끝남을 확인한다. 종료 중 실패한 쓰기는 다시 제출하지 않는다. 파일 쓰기의 성공은 요구하지 않는다. 진행 중 쓰기, 뒤따르는 한 요청과 결과 한 건을 추적한다. 채널 폐쇄, 여러 메시지의 임의 재정렬, 여러 종류의 창 초안 동시 보존, 운영체제 입력 타이밍은 이 범위에 포함하지 않았다. 검색 쓰기 모드와 메모 이력은 창 상태와 분리했다.

해제 유효성, 미발견 기록, 메모 버전, 재시작 직전 입력, 실행값 동기화와 전달, 후속 쓰기를 각각 바꿔 반례를 확인했다. 검색 저장에서는 비교 기준을 잘못 고르거나 최신 내용을 잃거나 승인을 재사용하면 실패한다. `FinishDrain`을 정지로 바꾸면 안전성 검사만 통과하고 활성 검사에서 정지 반례가 나온다.

## 2차 감사에서 확인한 복수 목록 충돌

`settings/fields.rs::changed_values`가 열거하는 키 중 자동 교정 사전이 실행 파일 목록보다 앞선다. `settings/save.rs::save_settings`는 충돌한 첫 목록을 돌려준다. `settings/draft.rs::Draft::save`는 그 목록을 쓰기 사본에서만 빼고 다시 시도한다. 두 목록이 다 충돌해도 시간 설정이 남으면 쓴다. 남은 키가 없으면 최초 충돌을 반환한다. 성공 시 `settle`은 제외된 목록의 원래 비교 기준을 보존한다. `ListCopiesSafe`와 `ListChoiceIsLocal`은 첫 충돌, 파일 보호, 취소와 다른 편집의 보존을 검사한다.

`ui/settings_window/persistence.rs::use_file_list`가 제시한 파일과 현재 파일의 해당 키를 다시 비교한다. `finish_list_choice`는 성공할 때만 `discard`와 `rebase`를 호출하며 `keep_editing`은 충돌 표시만 지운다. Rust 시험은 이 순서로 core API를 호출한다. 비동기 뷰 수명과 포인터 검사, 쓰기 내부의 파일 재변경은 이 시나리오에서 분리했다. `ListSaveReturns`는 선택 보류를 허용하고 각 저장의 반환만 검사한다.

쓰기 중에 `TwoListNext` 호출만 막으면 내부 동작은 실행 가능하게 보여도 첫 저장부터 멈춘다. 공정성을 `Next`로 한정한 `ListSaveReturns`는 이 변형에서 충돌 선택까지 진행하지 못하는 반례를 세 번째 단계에서 검출했다.
