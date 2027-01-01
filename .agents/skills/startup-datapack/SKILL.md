---
name: startup-datapack
description: "TLC for startup, restart tokens, single-instance locks, app/datapack downloads, install, repair, rollback, cancel vs commit and retry."
---

# Startup, Restart Handoff, and Datapack Install/Rollback Verification

## Promise and Harm

- **Promise 1 (`LockOnlyAfterParentExit`):** If the model records the single-instance lock as held, the recorded parent-wait outcome is either no wait or parent exited. The predicate relies on the recorded wait and lock outcomes.
  - *Harm if broken:* Acquiring the lock while the parent is still running can race the dying instance over user files.
- **Promise 2 (`LiveRestoredOnFailedSwap`):** An install failure or pre-commit cancellation never leaves `live` missing without attempting rollback when `had_live` was true, and if rollback itself fails, the displaced pack remains preserved on disk (`.prev` or `scratch.keep()`).
  - *Harm if broken:* A failed update or antivirus file lock destroys the player's working datapack and leaves the app unable to start offline.
- **Promise 3 (`AtMostOneDownloadAttempt`):** The modeled network install counter stays at one or less per pack attempt. The download-start actions maintain that counter, and Retry resets it. `SuccessfulInstallConsumesRepairBudget` checks that successful staged activation or first install consumes the attempt's repair download budget.
  - *Harm if broken:* A damaged pack with an unreachable or failing download triggers a redundant second download window and doubles startup delay.
- **Promise 4 (`NoSuccessAfterFailure`):** Recorded installation failure and reported installation success cannot coexist. `NoSuccessAfterCancelOrFailure` includes the same failure check. `SuccessfulSwapPublishesLive` also requires the validated pack at the live path when the worker first returns swap success.
  - *Harm if broken:* Startup shows an update-succeeded toast while leaving stale or damaged files behind.
- **Promise 5 (`NoSuccessAfterCancelOrFailure`):** Reported installation success requires both the cancellation and failure flags to be clear.
  - *Harm if broken:* A player can cancel a download or install and still be told the pack was installed.
- **Promise 6 (`CurrentAppNeverLost`):** 앱 exe의 교체, 실행, 되돌리기 중 무엇이 실패해도 지금 버전의 exe는 제자리나 앱 소유 백업에 남는다. exe 자리가 비면 받아 둔 새 exe도 폴더에 남는다(`MissingExeKeepsStagedApp`).
  - *Harm if broken:* 업데이트 실패가 실행할 수 있는 앱을 하나도 남기지 않는다.
- **Promise 7 (`NoAppDownloadAfterFailedSwap`):** 받아 둔 앱을 적용하지 못한 실행은 앱을 다시 받거나 그 때문에 재시작하지 않는다.
  - *Harm if broken:* 같은 교체 실패로 재시작을 반복한다.
- **Promise 8 (`ClosedStartupNeverRestarts`, `CancelledAppUpdateLeavesNoStage`):** 닫기를 먼저 받았으면 새 앱을 띄우지 않고, 받는 중 취소한 앱은 다음 시작 때 적용되지 않는다.
  - *Harm if broken:* 닫은 시작 창이 새 프로세스로 다시 열리거나 취소한 버전이 적용된다.

## Coverage Record

- **Coverage baseline:** `2150aa53`.
- 중복 실행 시 기존 창에 보내는 알림과 글꼴 등록은 모델 범위 밖이다. 인스턴스 잠금과 재시작 인계, 실행 파일과 팩 교체 및 복구, 시작 창의 취소와 재시도 순서는 같다.
- **Covered files:**
  - `crates/app/src/restart.rs` (`RestartRequest`, `RESTART_ENV`, `take_from_env`, `may_check_single_instance`, `restart_token`, `spawn_updated`, `spawn_without_settings`)
  - `crates/app/src/app/mod.rs` (`run`, `switch_to_staged`, `swap_failed`, `hold_instance`, `load_startup`, `single_instance`, `startup_error`)
  - `crates/app/src/app/pack_startup.rs` (`prepare` retry loop, `prepare_pack`, `spawn_prepare`)
  - `crates/app/src/dirs.rs` (`guide_at_risk`, `guide_in_managed_pack`)
  - `crates/app/src/app/startup.rs` (`load_settings`)
  - `crates/app/src/pack_loader.rs` (`PackJob::load_managed`, `load_when_unblocked`)
  - `crates/app/src/datapack_update.rs` (`PackJob`, `UpdateWorker`, `user_pack`, `restore_backup`, `apply_staged`)
  - `crates/app/src/download.rs` (`UpdateControl`, `Cancelled`, `is_cancelled`, `retry_once`, `manifest`, `file`)
  - `crates/app/src/app_update.rs` (`AppSource::stage_update`)
  - `crates/core/src/archive.rs` (`copy_entry`, `EntryError`)
  - `crates/core/src/app_release.rs` (`AppFolder::apply_staged`, `previous`, `recorded_hash`, `discard_previous`, `remove_dir_if_present`, `restore_exe`, `PartialUpdate::finish`, `Swap`)
  - `crates/core/src/datapack/install.rs` (`InstallCancellation`, `extract_and_install`, `begin_or_resume_commit`, `StagedPack::load`, `StagedPack::activate`, `discard_pack`, `restore_loadable_backup`, `discard_backup`, `replace_live`)
  - `crates/platform/src/process.rs` (`wait_process_exit`, `wait_process_instance_exit`) and `crates/platform/src/instance.rs` (`single_instance`)
- **Spec:** `.agents/skills/startup-datapack/spec/StartupDatapack.tla`
- **Config:** `.agents/skills/startup-datapack/spec/StartupDatapack.cfg`
- **View:** `.agents/skills/startup-datapack/spec/view.mjs`

Advance the coverage baseline after confirming that the model describes the covered files at the new commit.

## How to Run

`bash tools/formal-traces/run.sh --negative startup-datapack`은 합성 ZIP과 임시 폴더에서 관측한 결과([Rust 시험](../../../crates/core/tests/formal_traces/startup_datapack.rs))를 재생한다.

Read every TLC result and render the state diagram with the pstack `/statechart` skill on `.agents/skills/startup-datapack/spec/StartupDatapack.tla` using the companion view `.agents/skills/startup-datapack/spec/view.mjs`, writing output to a fresh scratch directory outside the repository.

Direct TLC check (reproducible toolchain: `tla2tools.jar` TLC2 v2.19, Temurin Java 25; copy the spec to a scratch directory, because TLC does not find the module through a path from the repository root):

```powershell
$spec = Resolve-Path .agents/skills/startup-datapack/spec
$run = Join-Path $env:TEMP ("startup-datapack-" + [guid]::NewGuid())
New-Item -ItemType Directory -Path $run | Out-Null
Copy-Item "$spec/StartupDatapack.tla","$spec/StartupDatapack.cfg" $run
Push-Location $run
try {
    java -cp "$env:TLA2TOOLS" tlc2.TLC -workers 1 -fp 0 -config StartupDatapack.cfg StartupDatapack.tla
} finally {
    Pop-Location
}
```

## Cancel and commit

- Cancellation stays available during download, extraction, and validation. Just before the first disk rename, the worker atomically claims the commit state. A cancellation that wins first prevents the swap.
- Once commit starts, button clicks and window-close requests cannot claim cancellation. `UpdateControl::cancel` then returns false. Rust lets the swap finish and exits startup if it received a close request. The model disables `UserCancelProgress` after commit with `AllowLateCancel = FALSE`. `QueuedCloseWins` covers closes queued at the failure screen or before launch. `CloseDuringCommit` keeps the abort signal separate from an accepted cancellation. `JoinAfterClose` waits for the disk decision and leaves startup. `CloseProgress` covers both accepted cancellation and remembered close requests.
- `PreCommitCloseRecordsCancellation` checks that closing progress during download or validation records cancellation. Check the normal configuration with `AllowLateCancel = FALSE` and use `AllowLateCancel = TRUE` in a scratch config to exercise the `NoSuccessAfterCancelOrFailure` violation. Manual click timing at the swap boundary [미검증].

## 재시작과 진행 조건

- `ParentWaitRespectsIdentity`는 생성 시각이 다른 PID를 재사용으로 처리한다. 기존 PID 토큰에는 생성 시각이 없어 해당 PID를 그대로 기다린다. `LockOnlyAfterParentExit`는 두 형식 모두에 적용된다.
- `CommitIsSticky`는 예약 팩 교체가 실패한 뒤 같은 토큰으로 새 설치를 시도해도 커밋 상태를 유지하는지 검사한다. `RetryStartsFresh`는 새 시도에서만 취소 상태와 설치 기회를 초기화한다. `CloseWaitsForWorker`는 교체 중 닫기가 작업 결과를 앞지르지 않게 한다.
- `BackupBeforeDownload`는 정상 백업을 먼저 확인한다. `StagedBackupUntilReload`는 교체 결과에서 다시 읽기 전까지의 백업 보존을, `CancelledStageKeepsFiles`는 적용 직전 취소를 검사한다. `OlderAppLeavesExeIntact`는 같은 버전이나 구버전에 의한 교체를 막는다.
- 실패 화면에서 게임 변경을 감지하면 `RestartForGame`으로 먼저 재시작한다. `GameSwitchSkipsPack`은 이전 게임의 설치가 시작되지 않았는지 검사한다. `AttemptProgress`와 `CloseProgress`는 `Next`의 약한 공정성을 가정한다. 사용자가 실패 화면에서 다시 시도하거나 앱이 시작에 성공하는 것은 요구하지 않는다.

## 앱 교체와 팩이 요구한 업데이트

- 잠금을 얻고 GPUI를 시작하기 전에 `switch_to_staged`가 받아 둔 exe로 바꾼다. 성공하면 새 앱을 띄우고 이 프로세스를 끝낸다(`handed_off`). 새 앱은 재시작 토큰으로 이 프로세스의 종료를 기다린다. 실패하면 지금 앱으로 계속하고 `source`를 비운다.
- `SwapAppFails`는 백업 경로 충돌이나 앱 소유 백업 정리 실패, exe 이동, 새 exe 배치, 새 앱 실행, 되돌리기 가운데 실패한 단계의 디스크 결과를 한 단계로 고른다. `source`가 비면 `discard_previous`도 실행하지 않아 백업을 보존한다.
- 팩 목록이나 현재 팩·복구할 백업의 형식이 더 새 앱을 요구하면 같은 작업 스레드가 앱을 받는다. `PartialUpdate::finish`가 적용 표시를 쓴 뒤 취소를 다시 확인한다. 준비되면 닫기 입력을 확인하고 재시작한다. 받지 못하면 원래 팩 오류를 실패 화면에 보인다.
- 앱 파일을 쓰는 중, 마지막 고지 파일 누락으로 압축을 일부만 푼 상태, 검증 직후, 표시 작성 실패를 구분한다. `AppStageReturns`는 `Next`에 포함된 내부 단계의 약한 공정성 아래 각 시도가 재시작 대기, 오류 또는 취소로 끝나는지 확인한다. 검증 뒤 취소가 표시 쓰기와 겹치면 취소 처리가 예약을 지운다.
- 앱 준비가 확정된 뒤 온 닫기는 재시작만 막는다. 받아 둔 앱은 남아 다음 시작 때 적용된다. 새 프로세스를 띄우는 도중 온 닫기는 되돌리지 못한다.

## Bounds and Exclusions

### 트레이스가 가정하는 것

- 앱 교체에는 실행할 수 없는 짧은 문자열 파일을 쓴다. 새 프로세스의 시작 결과, 실행 파일의 버전 응답 성공, 작업자의 재시도 선택은 시험이 정한 입력이다.
- 네트워크, 인스턴스 잠금, 작업자 일정과 폴더 이동의 중간 단계는 모델로만 진행한다. Windows 파일 잠금과 동시 변경은 재현하지 않는다.
- 취소 시점은 셋으로 나눈다. 압축을 풀기 전, 검증 직후 표시를 쓰는 동안, 표시를 쓴 뒤다. 첫 경우는 취소 처리 뒤 남은 파일만 확인한다. 뒤의 두 경우는 `apply_staged`가 적용할 대상을 찾지 못하는지도 확인한다.

### 모델의 범위


- 일반 시작과 설정·게임 전환 재시작, 부모 대기, 단일 실행 잠금, 진행 창의 취소와 교체 경쟁, 시도별 다운로드 횟수, 실패 뒤 재시도·종료를 검사한다. 사용 중인 팩의 없음·정상·손상·경로 차단과 백업의 없음·정상·손상·경로 차단을 조합한다. `BlockedBackupPreserved`는 현재 경로나 백업 경로가 교체 대상이 아니면 백업이 보존되는지 검사한다. 설정을 읽지 못하거나 가이드·백업이 관리 경로에 있으면 갱신과 복구를 보류한다. 이 경우와 읽을 수 있는 정션은 `live = "blocked"`에서 시작에 성공할 수 있다. 다시 시도하면 예약 팩부터 확인한다.
- 예약 팩의 검증에 성공하면 설치와 같은 교체·원복 전이를 쓴다. `StagedSwapKeepsBackup`은 예약 팩 교체가 성공을 반환한 상태에서 백업이 남는지 확인한다. `FinishStaged`에서 `StagedBackupUntilReload`가 같은 백업을 다시 확인한다. `ExistingBackupSurvivesDisplacement`는 현재 팩을 별도 임시 폴더로 옮길 때 기존 백업이 그대로 남는지 검사한다. `LiveRestoredOnFailedSwap`은 원복 실패 시 원본을 옮긴 바로 그 위치를 검사한다. 기존 백업이 있는 경우 원본은 별도 임시 폴더에 남아야 한다. `NoDownloadOnBlockedPath`는 시작 시 현재 팩이나 백업 경로가 막혔을 때의 다운로드와 교체를 금지한다.
- `should_promote_live_to_previous`가 현재 팩만 읽을 수 있다고 판단하면 손상된 백업부터 임시 폴더로 옮긴다. `ParkDamagedBackup` 이후 백업 자리가 비므로 `had_prev`가 거짓이 되고 정상 팩을 `.prev`에 보관한다. `HealthyLiveBecomesBackup`이 이 순서와 정상 팩의 위치를 확인한다. `DiskSwapOwnsCommit`은 예약 적용과 백업 복구에서도 취소보다 커밋이 먼저 확정됐는지 검사한다.
- `StagedPack::open`은 Windows에서 정션을 거부하고 핸들을 유지해 다운로드·읽기·적용·정리 중에 예약 폴더가 이동하지 않게 한다. `checked_root`는 하위 팩과 백업을 검사한다. `staged_root_is_pinned_*`, `downloading_does_not_follow_*`, `staged_cleanup_*`에서 이 경계를 확인한다. 모델은 예약 팩이 없거나 막 목록·해시 등 검증에 실패하거나 더 오래된 경우를 `SkipStaged`로 묶는다.
- 예약 팩은 임시 폴더로 옮긴 뒤 지운다. Windows 읽기 잠금은 재시도할 사본을 보존하고, UTF-8이 깨진 내용은 손상으로 처리한다. `staged_read_lock_*`, `damaged_staged_files_*`, `corrupt_text_in_a_backup_*`에서 이 차이를 확인한다. `reading_through_a_junction_*`은 로컬 백업 보존을, `only_a_loadable_current_pack_*`은 손상된 현재 팩과 최신 백업의 우선순위를 확인한다. 버전 비교, 경로 식별과 개별 파일 정리 규칙은 Rust 시험 범위다.
- 모델은 HTTP 요청이 아니라 설치 호출 횟수를 센다. 목록과 ZIP 전송은 끊기면 각각 한 번 다시 받을 수 있다.
- 목록의 응답 전·본문 수신 중 시간 제한과 중단은 `manifest_timeout_covers_*`와 `held_manifest_requests_*`에서 검사한다. 모델은 실패·취소가 반환된 뒤의 처리를 다룬다.
- `QueuedCloseWins`는 실패 화면의 다시 시도나 세션 준비 결과와 함께 닫기가 대기하면 종료만 허용한다. `RetryPack`이나 `RestartIntoNewApp`, `RestartForGame`의 `progress /= "close_queued"` 조건을 빼면 위반한다. 창이 열린 경로를 포함하기 위해 세션 준비 시 닫기가 올 수 있다고 가정한다. 창을 실제로 열었는지, 첫 설정과 재시도 설정의 내용, 실제 스레드의 종료 순서는 Rust 시험에서 확인한다.
- `InstalledPackChanged`는 예약 팩 적용, 최초 설치, 복구 설치 뒤 팩을 다시 읽을 때 누락이나 손상을 발견하는 경우다. 백업을 임시 폴더로 옮기지 못하면 성공한 교체 뒤에도 백업이 남는다. 옮긴 뒤 삭제가 끊기면 백업 경로는 비고 임시 폴더만 남는다. `reported_success`는 설치 결과만 나타낸다. `NoRepairDownloadAfterUpdate`는 예약 팩 적용으로 이번 시도의 다운로드 기회를 이미 썼다면 네트워크 호출이 아직 0회여도 복구 설치를 시작하지 못하게 한다. 임시 모델의 `RepairStartDownload`에서 `~downloaded_flag`를 지우면 이 규칙의 반례를 확인할 수 있다.
- 지정 폴더와 번들의 선택은 `bundled_pack_loads_from_the_directory_used_to_decide_management`와 `bundled_or_configured_packs_are_never_managed`가 검사한다. 모델의 실행 잠금은 부모 종료 후 획득까지이며 작업자 종료와 잠금 해제 순서는 Rust 시험 범위다.
- [미검증] 하위 경로 검사와 이름 변경 사이의 동시 접근 및 이름 변경의 원자성, 백업을 복원할 때의 두 번 연속 이름 변경 실패, 손상과 메타데이터 부재의 모든 조합, 예약 폴더 정리와 백그라운드 다운로드, 압축·해시 검증 내부, 이전 화면 입력과 창 생성 오류, 지정·번들 팩, 프로세스 핸들의 실시간 재사용, 시작 후 수명 주기는 모델 밖이다.
- 앱 교체 도중 프로세스가 강제로 끝나는 경우, 취소했거나 적용에 실패한 앱의 알려진 업데이트 파일을 지우지 못하는 경우, 목록·해시·버전 확인 내부, 앱 폴더 쓰기 권한, 시작 후 배경에서 앱과 팩을 차례로 받는 `spawn_updates`는 모델 밖이다. `app_release.rs`, `app_update.rs`, `download.rs`의 Rust 시험과 코드 대조로 확인한다. 실제 exe 교체와 재시작 [미검증].
- 앱은 표시와 해시가 일치하는 백업만 지운다. 표시 없는 `.old`는 남기고 `.exile-gpui.old`를 쓴다. 백업 이름을 되돌리지 못하면 `restore_exe`가 임시 파일로 복사한 뒤 exe 자리에 놓는다. 이때 백업이 남으므로 `was_updated`는 소유를 확인한 백업과 현재 exe의 내용이 다를 때만 업데이트로 본다. 복사도 실패하면 exe 자리가 비고, `swap_failed`가 이름을 되돌리라고 알린다. `CurrentAppNeverLost`는 파일이 남는지만 확인한다.
- **Diagram:** `spec/view.mjs` folds internal states and hides secondary exit shortcuts. TLC explores the underlying transitions. 상태가 500개를 넘으므로 `/statechart`는 통과할 때 규칙 결과만 쓰고, 규칙이 깨지면 그 경로만 그린다.

## Mutation checks

별도 사본에서 하나씩 바꾸면 다음 규칙이 실패한다.

| 변경 | 위반한 규칙 |
| --- | --- |
| 표시 작성에 실패해도 예약 완료로 표시 | `PartialAppIsPrivate` |
| 검증되지 않은 파일에 적용 표시 | `MarkerRequiresVerification` |
| 표시 실패 뒤 오류 반환 차단 | `AppStageReturns` |
| 재사용된 PID를 대기 시간 초과로 간주 | `ParentWaitRespectsIdentity` |
| 첫 설치 때 같은 토큰의 커밋 상태를 초기화 | `CommitIsSticky` |
| 창을 닫을 때 작업자 결과를 기다리지 않음 | `CloseWaitsForWorker` |
| 닫기 뒤 결과 회수 단계 삭제 | `AttemptProgress`, `CloseProgress`가 검사하는 진행 조건 |
| 재시도 때 이전 커밋 상태 유지 | `RetryStartsFresh` |
| `DisplaceLiveOk`에서 `~NeedsPromotion` 제거 | `HealthyLiveBecomesBackup` |
| `RestartIntoNewApp`에서 닫기 조건 제거 | `QueuedCloseWins` |
| `AppUpdateReady`에서 `~cancel` 제거 | `ClosedStartupNeverRestarts` |
| `AppUpdateCancelled`가 `staged`를 유지 | `CancelledAppUpdateLeavesNoStage` |
| exe 자리가 빈 채 받아 둔 앱을 지움 | `MissingExeKeepsStagedApp` |
| `SwapAppFails`가 `source`를 유지 | `NoAppDownloadAfterFailedSwap`, 이 규칙을 빼면 `MissingExeKeepsStagedApp` |
| `SwapAppOk`가 `old`를 남기지 않음 | `CurrentAppNeverLost` |
| `BeginCommit`에서 `~cancel` 제거 또는 `AllowLateCancel = TRUE` | `NoSuccessAfterCancelOrFailure` |
| `RepairStartDownload`에서 `~downloaded_flag` 제거 | `NoRepairDownloadAfterUpdate` |

## Interpreting Failures & Updating

- If a covered file changed since the sync commit, first check whether product code changed behavior or the spec drifted. Replay any TLC counterexample step by step against the real Rust code (`restart.rs`, `app/mod.rs`, `startup.rs`, `pack_startup.rs`, `pack_loader.rs`, `datapack_update.rs`, `download.rs`, `app_update.rs`, `app_release.rs`, `install.rs`).
- Preserve the accepted-cancellation invariant when changing the swap boundary. Recheck the normal and late-cancel configurations after changing the Rust code or model.
- Use `/maintain-formal-verification-skill` for routine resyncs after commits touching covered files.
