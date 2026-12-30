# 설정 초안과 맵 메모

| Rust 실행 | 모델 전이와 상태 | 검증 |
| --- | --- | --- |
| `Draft::clean`, `edit` | `CommitSetting`, `life.apply`, `life.next`, `life.unsaved` | 즉시 저장과 입력 중 대기, 이미 제출한 뒤 다시 고친 값 |
| `Draft::save`, `settle` | `ApplySaved`, `ApplySavedExceptList`, `ApplyWriteFailed` | 실제 TOML을 다시 읽고 성공, 목록 충돌, 일부 저장과 구문 오류를 구분한다. |
| `discard`, `rebase` | `UseFileList`, `WithdrawTyping`, `RebaseDraft` | 파일의 목록을 선택하거나 입력 대기를 취소했을 때 초안과 비교 기준 |
| 두 목록을 편집한 `Draft::save` | `StartLists`, `SkipConflict`, `SettleLists` | 먼저 보고한 충돌 키와 실제 제출한 목록 두 개의 변경 여부, 파일과 비교 기준, 현재 편집을 확인한다. |
| `SettingKey::same`, `discard`, `rebase` | `ChooseList`, `RetryLists` | 선택 취소, 같은 파일 항목의 재변경, 보류한 목록만 다시 쓰기 |
| `MapNote::fits_in`, `MapTracker::insert_note` | `CanAddNote`, `InsertNote` | 같은 글에 남은 판 수만 다른 메모, 8개 한도와 9번째 거절 |
| `add_note`, `remove_note`, `insert_note` | `AddMemo`, `RemoveMemo`, `UndoMemo`, `ClearMemo` | 같은 글을 지웠다가 되살리거나 판 수를 바꾸고 되돌려도 예전 삭제 요청을 거절한다. |
| `clear_notes_if_unchanged`, `snapshot` | `ClearNotes`, `life.notes` | 빈 목록, 버전 불일치, 내용 불일치, 삭제 성공 뒤 개수와 버전 |

`seen`, `wanted`, `writing`은 각각 초안의 비교 기준, 최신 입력, 제출한 복사본이다. 시간 설정과 자동 교정 목록 하나를 값의 쌍으로 비교한다. 원본 파일과 외부 변경도 임시 디렉터리에 만들고, 각 저장 직전의 파일 내용을 입력으로 준다. `0, invalid`는 파싱 실패다. 오류가 난 파일을 복구하고 다시 저장하는 경로와 외부 편집이 내 목록과 같아 충돌하지 않는 경로를 분리한다. 단축키는 수정하지 않으며 서로 다른 키에 고유 번호를 부여한다.

환경 전이는 창을 여는 `OpenSettings`, 입력 대기가 끝나는 `TypingPause`, 실패 뒤 재제출하는 `RetrySave`, 코디네이터의 `ApplySavedSettings`다. 실제 앱과 키보드, 시간 지연은 실행하지 않는다. 메모는 별도 초기 상태에서 삽입과 조건부 일괄 삭제를 검사한다. 같은 글의 판 수를 갱신하는 `add_note`는 이미 있는 글의 중복 삽입을 거절하는 `insert_note`와 구분한다.

`rebase`는 바깥에서 바뀐 숫자와 목록 위에 편집을 다시 얹는다. 숫자는 새 파일을 기준으로 삼고 아직 다른 목록은 처음 값을 기준으로 삼는다. `untouched_list`는 저장하지 않은 키가 파일을 따라가는지 확인한다. `concurrent_list`와 `matched_list`는 쓰기 중 목록을 고친다. 파일과 편집이 다르면 다음 저장에서 충돌하고 같으면 이미 깨끗한 상태로 한 번 더 처리한다. 각 저장에서 다시 읽은 디스크, `seen`, `to`, 미저장 여부를 모두 비교한다.

두 목록 시나리오에서는 시간 설정을 그대로 두거나 바꾸고, 자동 교정 사전과 실행 파일 이름이 각각 원본(0), 편집본(1), 별도 변경(2)인 18가지 파일을 쓴다. `lists_dismiss`, `lists_reopen`, `lists_changed_twice`, `lists_other_changed`는 일부 저장 후 선택 취소, 재진입, 첫 목록 또는 두 번째 목록 재변경(2와 3)을 검사한다. `SkipConflict`는 공개 호출 안의 반복이고 `RetryLists`는 다음 저장을 시작하는 환경 전이다. 창에서 사용자가 할 선택은 입력이며, 파일 비교와 초안 변경은 core에서 실행한다.

[39개 소스 경로와 정적 대조 결과](AUDIT.md)
