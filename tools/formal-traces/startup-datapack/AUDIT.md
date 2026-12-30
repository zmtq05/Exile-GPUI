# 시작과 데이터팩 대조

`2150aa53`에서 재시작 요청부터 세션 인계까지 13개 경로를 대조했다. [Rust 리플레이](README.md)는 임시 폴더에 만든 ZIP과 실행할 수 없는 짧은 파일을 사용한다. 네이티브 핸들, 창과 네트워크는 소스 대조 범위다.

| 소스 | 구현과 검증 범위 |
| --- | --- |
| `app/restart`, `platform/process` | `take_from_env`는 토큰을 한 번 소비한다. `parse`가 받아들이는 PID만 있는 구형 요청과 생성 시각을 가진 요청을 구별한다. `wait_process_instance_exit`는 같은 핸들로 시각을 확인하고 다르면 즉시 성공한다. `ParentReused`가 이 경우다. 이전 형식은 PID를 기다린다. |
| `app/app/mod`, `platform/instance` | `run`은 15초 대기 시간 초과와 대기 오류를 구분한다. `single_instance`의 기존 뮤텍스·생성 오류·성공을 분리했다. `switch_to_staged`가 실패하면 이 실행의 앱 다운로드를 끈다. `hold_instance`가 작업자를 먼저 해제하는 실제 순서는 모델 밖이다. |
| `app/app/startup`, `app/dirs` | `load_settings` 실패 통지나 `guide_at_risk`가 관리 경로와 백업 안의 가이드를 발견하면 갱신을 보류한다. `blocked`에서는 읽기 성공을 허용하되 교체와 팩 다운로드를 막는다. |
| `app/app/pack_startup` | `spawn_prepare_with_dir`는 재시도 설정의 게임이 다르면 팩을 건드리기 전에 재시작한다. `prepare`는 닫기 상태와 대기 중인 입력을 결과보다 먼저 확인한다. `RestartForGame`도 이 순서를 지킨다. 실제 창이 열린 시점은 추상화했다. |
| `app/pack_loader`, `app/datapack_update` | `load_after_stage`의 `user_pack`이 백업을 복원하지 못하고 현 팩도 없을 때 첫 설치를 시작한다. `BackupUnavailable`은 정상 백업이 없는 경우에만 목록 단계로 간다. 예약 적용 또는 최초 설치 후 손상 시 추가 다운로드는 금지한다. 읽기 잠금의 100·300·600ms 대기는 결과 한 건으로 묶었다. |
| `app/download`, `core/datapack/install` | `UpdateControl::cancel`은 `request_cancel`이 거절돼도 중단 신호를 보낸다. `begin_or_resume_commit`은 같은 토큰의 커밋을 이어 간다. `CloseDuringCommit`은 이 신호를 저장하고 `JoinAfterClose`가 교체나 원복 후 종료한다. 첫 이동과 경합하는 닫기는 그 이동 직후에 관찰한다. `retry_once`의 전송 횟수와 한 시도의 설치 횟수는 별개다. |
| `app/app_update`, `core/app_release` | `stage_update`가 `PartialUpdate::finish` 뒤에도 취소를 확인한다. `AppFolder::apply_staged`는 같은 버전이나 이전 버전을 정리한다. `Swap::roll_back`은 새 파일을 옮기고 기존 파일 복원 후 정리한다. `previous`가 사용자 소유의 이전 파일을 보존하는지 실제 바이트로도 확인했다. |

## 독립 검사

- 약한 공정성 `WF_vars(Next)` 아래에서 `AttemptProgress`는 각 시도가 실패 화면이나 종료 상태에 도착하는지, `CloseProgress`는 수락한 취소와 닫기 요청이 실제 종료로 이어지는지 검사한다. 실패 화면에 머무르는 사용자에게 선택을 강제하지 않는다. 전체 설정에서 구별한 상태는 1차 감사 때 16,114개, 앱 준비 경로를 추가한 뒤 16,606개다.
- 사본에서 생성 시각 불일치를 시간 초과로 바꾸거나 이전 커밋 상태를 설치 때 지우거나 재시도까지 남기면 각각 `ParentWaitRespectsIdentity`, `CommitIsSticky`, `RetryStartsFresh`가 실패한다. 게임 변경 직전 닫기를 무시하면 `ClosedStartupNeverRestarts`가 실패한다.
- 정상 백업을 복원하지 않고 지우는 경우, 예약 적용 직전 취소 후 파일 삭제, 적용 후 재확인 전 백업 삭제, 이전 버전의 표시를 남기는 변형을 각각 검출했다. `AllowLateCancel = TRUE`에서는 기존 `NoSuccessAfterCancelOrFailure`가 여전히 실패한다.
- 작업자 완료 전 닫기를 처리하면 `CloseWaitsForWorker`가 실패한다. 반대로 닫기 후 완료 수신을 제거하면 교체 실패 후 아홉 번째 상태부터 멈춘다. 시간 상한, 강제 종료, 복구 중 연속 이름 변경 실패와 운영체제의 정리 실패는 보장하지 않는다.

## 2차 대조에서 확인한 앱 파일 준비

[압축 풀기](../../../crates/core/src/app_release.rs#L226)는 실행 파일부터 한 파일씩 꺼낸다. 마지막 고지 파일이 없으면 앞서 푼 파일 세 개가 남아 있다가 [Drop](../../../crates/core/src/app_release.rs#L284)에서 지워진다. [적용 표시](../../../crates/core/src/app_release.rs#L265)는 ZIP을 지우고 임시 표시를 새로 만든 뒤 이름을 바꾼다. 임시 표시가 이미 있으면 적용 표시를 만들지 못한다.

[앱의 검증 끝](../../../crates/app/src/app_update.rs#L232)과 [호출 뒤의 취소 확인](../../../crates/app/src/app_update.rs#L166) 사이에는 취소와 표시 작성이 겹칠 수 있다. 모델은 그 사이에만 취소한 시도의 표시가 새로 생기는 것을 허용한다. 취소 시 [알려진 파일들을 지우는 동작](../../../crates/core/src/app_release.rs#L373)이 성공한다고 가정한다. 삭제 자체가 실패하면 앱이 실패를 보고하며 이 경로에서 파일이 사라진다는 보장은 없다.

검증 없이 표시를 허용한 경우와 쓰기 실패 후 표시를 남긴 경우에 각각 동작 속성과 불변식이 실패했다. 오류 반환을 막으면 `AppStageReturns`가 실패했다. 앱 실행과 실시간 경합은 시험하지 않았다.

`AppStageReturns`는 `Next`에서 실행 가능한 내부 동작만 공정성 대상으로 삼는다. 실패 뒤 돌아오는 동작이 정의돼 있어도 전이 목록에서 호출하지 않으면 활성 반례가 나온다. 기존 가정은 정의된 동작이 실제로 선택되는지 구별하지 않아 같은 변형을 통과시켰다.
