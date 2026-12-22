---
name: startup-datapack
description: "Formally verify Exile-GPUI's restart token handoff, single-instance lock, managed datapack ensure/repair download budget, atomic swap/rollback, and startup-window cancel-vs-commit race, and failure-screen retry with TLA+/TLC. Use whenever changing crates/app/src/restart.rs, crates/app/src/app/{mod,startup,pack_startup}.rs, crates/app/src/pack_loader.rs, crates/app/src/datapack_update.rs, crates/core/src/datapack/install.rs, or crates/platform/src/{instance,process}.rs."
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

## Coverage Record

- **Coverage baseline:** `bc679617`.
- **Covered files:**
  - `crates/app/src/restart.rs` (`RestartRequest`, `RESTART_ENV`, `take_from_env`, `may_check_single_instance`)
  - `crates/app/src/app/mod.rs` (`run`, `hold_instance`, `load_startup`, `single_instance`, `startup_error`)
  - `crates/app/src/app/pack_startup.rs` (`prepare` retry loop, `prepare_pack`, `spawn_prepare`)
  - `crates/app/src/app/startup.rs` (`load_settings`)
  - `crates/app/src/pack_loader.rs` (`PackJob::load_managed`)
  - `crates/app/src/datapack_update.rs` (`PackJob`, `UpdateControl`, `UpdateWorker::spawn`, `has_user_pack`, `apply_staged`)
  - `crates/core/src/datapack/install.rs` (`InstallCancellation`, `extract_and_install`, `begin_commit`, `StagedPack::activate`, `restore_loadable_backup`, `discard_backup`, `replace_live`)
  - `crates/platform/src/process.rs` (`wait_process_exit`) and `crates/platform/src/instance.rs` (`single_instance`)
- **Spec:** `.agents/skills/startup-datapack/spec/StartupDatapack.tla`
- **Config:** `.agents/skills/startup-datapack/spec/StartupDatapack.cfg`
- **View:** `.agents/skills/startup-datapack/spec/view.mjs`

Advance the coverage baseline after confirming that the model describes the covered files at the new commit.

## How to Run

Read every TLC result and render the state diagram with the pstack `/statechart` skill on `.agents/skills/startup-datapack/spec/StartupDatapack.tla` using the companion view `.agents/skills/startup-datapack/spec/view.mjs`, writing output to a fresh scratch directory outside the repository.

Direct TLC check (reproducible toolchain: `tla2tools.jar` TLC2 v2.19, Temurin Java 25; pass `-metadir <scratch-dir>` to keep TLC metadata out of the working tree):

```powershell
java -cp "$env:TLA2TOOLS" tlc2.TLC -workers 1 -fp 0 -config .agents/skills/startup-datapack/spec/StartupDatapack.cfg .agents/skills/startup-datapack/spec/StartupDatapack.tla
```

## Cancel and commit

- Cancellation stays available during download, extraction, and validation. Just before the first disk rename, the worker atomically claims the commit state. A cancellation that wins first prevents the swap.
- Once commit starts, button clicks and window-close requests cannot claim cancellation. `UpdateControl::cancel` then returns false. Rust lets the swap finish and exits startup if it received a close request. The model disables `UserCancelProgress` after commit with `AllowLateCancel = FALSE`. `QueuedCloseWins` covers closes queued at the failure screen or before launch. Carrying a close received during commit through to startup exit is outside the model.
- `PreCommitCloseRecordsCancellation` checks that closing progress during download or validation records cancellation. Check the normal configuration with `AllowLateCancel = FALSE` and use `AllowLateCancel = TRUE` in a scratch config to exercise the `NoSuccessAfterCancelOrFailure` violation. Manual click timing at the swap boundary [미검증].

## Bounds and Exclusions

- 일반 시작과 설정·게임 전환 재시작, 부모 대기, 단일 실행 잠금, 진행 창의 취소와 교체 경쟁, 시도별 다운로드 횟수, 실패 뒤 재시도·종료를 검사한다. 사용 중인 팩의 없음·정상·손상·경로 차단과 백업의 없음·정상·손상·경로 차단을 조합한다. `BlockedBackupPreserved`는 현재 경로나 백업 경로가 교체 대상이 아니면 백업이 보존되는지 검사한다. 읽을 수 있는 정션은 `blocked`에서 시작에 성공할 수 있다. 다시 시도하면 예약 팩부터 확인한다.
- 예약 팩의 검증에 성공하면 설치와 같은 교체·원복 전이를 쓴다. `StagedSwapKeepsBackup`은 예약 팩 교체가 성공을 반환한 상태에서 백업이 남는지 확인한다. `FinishStaged` 이후 다시 읽기까지의 보존은 이 규칙의 범위 밖이다. `ExistingBackupSurvivesDisplacement`는 현재 팩을 별도 임시 폴더로 옮길 때 기존 백업이 그대로 남는지 검사한다. `LiveRestoredOnFailedSwap`은 원복 실패 시 원본을 옮긴 바로 그 위치를 검사한다. 기존 백업이 있는 경우 원본은 별도 임시 폴더에 남아야 한다. `NoDownloadOnBlockedPath`는 시작 시 현재 팩이나 백업 경로가 막혔을 때의 다운로드와 교체를 금지한다.
- `StagedPack::open`은 Windows에서 정션을 거부하고 핸들을 유지해 다운로드·읽기·적용·정리 중에 예약 폴더가 이동하지 않게 한다. `checked_root`는 하위 팩과 백업을 검사한다. `staged_root_is_pinned_*`, `downloading_does_not_follow_*`, `staged_cleanup_*`에서 이 경계를 확인한다. 모델은 예약 팩이 없거나 검증에 실패하거나 더 오래된 경우를 `SkipStaged`로 묶는다.
- Windows 읽기 잠금은 재시도할 사본을 보존하고, UTF-8이 깨진 내용은 손상으로 처리한다. `staged_read_lock_*`, `damaged_staged_files_*`, `corrupt_text_in_a_backup_*`에서 이 차이를 확인한다. `reading_through_a_junction_*`은 로컬 백업 보존을, `only_a_loadable_current_pack_*`은 손상된 현재 팩과 최신 백업의 우선순위를 확인한다. 버전 비교, 경로 식별과 개별 파일 정리 규칙은 Rust 시험 범위다.
- 목록의 응답 전·본문 수신 중 시간 제한과 중단은 `manifest_timeout_covers_*`와 `held_manifest_requests_*`에서 검사한다. 모델은 실패·취소가 반환된 뒤의 처리를 다룬다.
- `QueuedCloseWins`는 실패 화면의 다시 시도나 세션 준비 결과와 함께 닫기가 대기하면 종료만 허용한다. `RetryPack`의 `progress /= "close_queued"` 조건을 빼면 6단계에서 위반한다. 창이 열린 경로를 포함하기 위해 세션 준비 시 닫기가 올 수 있다고 가정한다. 창을 실제로 열었는지, 첫 설정과 재시도 설정의 내용, 스레드의 종료 순서는 Rust 시험에서 확인한다.
- `InstalledPackChanged`는 예약 팩 적용, 최초 설치, 복구 설치 뒤 팩을 다시 읽을 때 누락이나 손상을 발견하는 경우다. 백업 정리에 실패하면 성공한 교체 뒤에도 백업이 남는다. `reported_success`는 설치 결과만 나타낸다. `NoRepairDownloadAfterUpdate`는 예약 팩 적용으로 이번 시도의 다운로드 기회를 이미 썼다면 네트워크 호출이 아직 0회여도 복구 설치를 시작하지 못하게 한다. 임시 모델의 `RepairStartDownload`에서 `~downloaded_flag`를 지우면 이 규칙의 반례를 확인할 수 있다.
- 지정 폴더와 번들의 선택은 `bundled_pack_loads_from_the_directory_used_to_decide_management`와 `bundled_or_configured_packs_are_never_managed`가 검사한다. 모델의 실행 잠금은 부모 종료 후 획득까지이며 작업자 종료와 잠금 해제 순서는 Rust 시험 범위다.
- [미검증] 하위 경로 검사와 이름 변경 사이의 동시 접근 및 이름 변경의 원자성, 백업을 복원할 때의 두 번 연속 이름 변경 실패, 손상과 메타데이터 부재의 모든 조합, 예약 폴더 정리와 백그라운드 다운로드, 압축·해시 검증 내부, 이전 화면 입력과 창 생성 오류, 지정·번들 팩, PID 재사용, 시작 후 수명 주기는 모델 밖이다.
- **Diagram:** `spec/view.mjs` folds internal states and hides secondary exit shortcuts. TLC explores the underlying transitions.

## Interpreting Failures & Updating

- If a covered file changed since the sync commit, first check whether product code changed behavior or the spec drifted. Replay any TLC counterexample step by step against the real Rust code (`restart.rs`, `app/mod.rs`, `startup.rs`, `pack_startup.rs`, `pack_loader.rs`, `datapack_update.rs`, `install.rs`).
- Preserve the accepted-cancellation invariant when changing the swap boundary. Recheck the normal and late-cancel configurations after changing the Rust code or model.
- Use `/maintain-formal-verification-skill` for routine resyncs after commits touching covered files.
