# 데이터팩과 앱 교체의 관측 범위

| Rust 실행 | 모델의 전이와 관측값 |
| --- | --- |
| 임시 폴더를 `DataPack::load`로 검사하고 버전 파일 확인 | `AcquireLockOk`가 선택한 `live`, `prev`, `app.staged`를 실제 초기 상태로 고정한다. |
| `InstallCancellation`, `extract_and_install` | `UserCancelProgress`, `StageCancelled`, `StageFails`, `CommitSwapOk`에서 반환값, 취소와 커밋 상태, 설치된 팩의 가독성을 대조한다. 손상 ZIP 다음에는 새 취소 핸들로 다시 시도한다. |
| `StagedPack::activate` | `ApplyStaged`와 폴더 이동 후 `CommitSwapOk`에서 정상 백업은 유지하고, 없거나 손상된 백업은 정상인 기존 팩으로 채운다. 표식 파일로 두 정상 팩의 출처도 구분한다. `CancelBeforeStaged`에서 적용 전 취소 시 원본과 예약본이 남는지도 확인한다. |
| 설치와 예약 적용 후 `request_cancel` 호출 | `CloseDuringCommit`에서 취소 거부와 커밋 상태를 확인한다. 창 닫기 이후 작업자를 기다리는 단계는 앱 소스와 원본 모델에서 대조한다. |
| `restore_loadable_backup` | `EnsureBackupRestoreOk`, `RepairFromBackupOk`, `BackupUnavailable`에서 복구 결과, 양쪽 경로와 `committing`을 확인한다. 원본·백업의 누락과 손상을 구분한다. |
| `AppFolder::begin`, `PartialUpdate::unpack`, `finish`, `Drop`, `discard_staged` | `StartAppUpdate`, `AppUnpackFailed`, `AppBytesVerified`, `AppMarkerFailed`, `MarkAppStaged`, `AppUpdateCancelled`에서 현재 파일 내용, 폴더·압축·후보 파일, 고지 파일 수, 최종·임시 표시를 비교한다. |
| `AppFolder::apply_staged`, `Swap::finish`, `Swap::roll_back` | `SwapAppOk`, `SwapAppFails`, `DiscardOldApp`에서 파일 내용, 백업 유무, 업데이트 표시와 예약 파일을 확인한다. 사용자 소유 `.old`에 해당하는 합성 파일도 검사한다. |

테스트가 미니 데이터팩으로 ZIP을 만든다. `retry`의 `RetryPack`은 첫 실행과 같은 게임을 사용한다. 게임 변경 경로는 전체 설정에서 따로 검사한다. 앱 교체에는 실행할 수 없는 짧은 문자열 파일만 쓴다. 프로세스 시작 결과는 입력으로 정하고 네트워크, 인스턴스 잠금, 워커 일정과 폴더 이동 중간 단계는 원본 모델로만 진행한다. Windows 파일 잠금과 동시 변경은 재현하지 않는다.

`app_cancel_download`는 ZIP을 만든 뒤 압축을 풀기 전에 취소한다. `app_cancel_during_marker`는 검증 직후 취소를 요청하고 표시 쓰기를 마친다. `app_cancel_after_marker`는 표시 뒤에 취소한다. 두 경우 모두 취소 처리 뒤 `apply_staged`가 적용 대상을 찾지 못해야 한다. `app_ready`는 정상 대조군이다.

`app_partial_unpack_retry`에는 세 번째 고지 파일 대신 다른 이름의 파일이 들어 있다. `app_marker_retry`와 `app_retry_cancel`은 표시 임시 파일을 선점해 첫 시도를 실패시킨 뒤 성공 또는 취소한다. 압축과 표시는 코어에서 처리한다. 실행 파일의 버전 응답 성공과 앱 작업자의 재시도 선택은 가정이다.
