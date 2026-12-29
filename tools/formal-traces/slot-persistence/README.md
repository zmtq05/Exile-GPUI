# 슬롯과 메모 저장의 관측 범위

| Rust 실행 | 모델의 전이와 관측값 |
| --- | --- |
| `SlotState::last_level`을 바꾸고 `save_atomic` 후 `load_or_default`로 다시 읽기 | `Edit`의 `slot.value`와 `FinishOperation`의 기록 성공 및 `queue.disk`. 성공한 저장마다 슬롯 전체가 같은지 Rust에서 확인한다. |
| 키 두 개로 `apply_map_run_notes` 실행 | `QueueNotes`와 `ReadCsvNotes`의 `edits`에 남은 키와 편집 결과 유무. 7열, 9열, 중복, UTF-8 손상, 없는 행을 포함한다. |
| 메모 게시 전 외부에서 한 행 추가 | `ExternalAppend`로 `rows`와 `base`가 달라진다. |
| `save_atomic_if_matches` 후 실제 파일 다시 읽기 | `PublishNotes`에서 성공, 충돌, 입출력 오류를 구별한다. `saved`와 외부 행의 빈 메모를 확인한다. 백업 이름으로 임시 디렉터리를 만들어 교체에 실패하게 한다. |
| `recover_backup_if_missing`과 `save_atomic_if_matches(path, None, ...)` | `StageBackup`으로 실제 시험의 원본과 백업 종류를 넣고 `RecoverDisplaced`와 `CreateIfAbsent`에서 반환값과 파일을 다시 읽은 값을 함께 확인한다. 백업만 남은 경우, 원본 교체, 잘못된 디렉터리, 새 경로를 구별한다. |

슬롯 큐 인계와 저장 응답, 종료 재시도 일정은 원본 액션으로만 진행한다. 재시도는 첫 읽기에서 살아남은 메모만 사용한다. 파일은 테스트별 임시 디렉터리에 둔다. 실제 사용자 데이터나 앱 작업자에 접근하지 않는다.
