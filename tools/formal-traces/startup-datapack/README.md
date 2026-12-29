# 데이터팩과 앱 교체의 관측 범위

| Rust 실행 | 모델의 전이와 관측값 |
| --- | --- |
| 임시 폴더를 `DataPack::load`로 검사하고 버전 파일 확인 | `AcquireLockOk`가 선택한 `live`, `prev`, `app.staged`를 실제 초기 상태로 고정한다. |
| `InstallCancellation`, `extract_and_install` | `UserCancelProgress`, `StageCancelled`, `StageFails`, `CommitSwapOk`에서 반환값, 취소와 커밋 상태, 설치된 팩의 가독성을 대조한다. 손상 ZIP 다음에는 새 취소 핸들로 다시 시도한다. |
| `StagedPack::activate` | `ApplyStaged`와 폴더 이동 후 `CommitSwapOk`에서 정상 백업은 유지하고, 없거나 손상된 백업은 정상인 기존 팩으로 채운다. 표식 파일로 두 정상 팩의 출처도 구분한다. |
| `restore_loadable_backup` | `EnsureBackupRestoreOk`에서 복구 후 양쪽 경로와 `committing`을 확인한다. |
| `AppFolder::apply_staged`, `Swap::finish`, `Swap::roll_back` | `SwapAppOk`와 `SwapAppFails`에서 파일 내용, 백업 유무, 업데이트 표시와 예약 파일을 확인한다. |

테스트가 미니 데이터팩으로 ZIP을 만든다. 앱 교체에는 실행할 수 없는 짧은 문자열 파일만 쓴다. 프로세스 시작 결과는 입력으로 정하고 네트워크, 인스턴스 잠금, 워커 일정과 폴더 이동 중간 단계는 원본 모델로만 진행한다. Windows 파일 잠금과 동시 변경은 재현하지 않는다.
