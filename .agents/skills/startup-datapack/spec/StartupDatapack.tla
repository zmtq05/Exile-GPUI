---- MODULE StartupDatapack ----
(*
 * Formal model of Exile-GPUI's startup, restart handoff, and datapack install/rollback lifecycle:
 *   Restart token handoff -> single-instance lock -> staged app swap -> ensure datapack -> atomic
 *   swap & rollback -> startup window cancel vs commit race -> load/repair budget -> main UI launch,
 *   an app update that the pack requires, or a failure screen that retries the pack stage or quits.
 *
 * Covered code:
 *   - crates/app/src/restart.rs (RestartRequest, RESTART_ENV, may_check_single_instance)
 *   - crates/app/src/app/mod.rs (run, switch_to_staged, hold_instance, load_startup, startup_error)
 *   - crates/app/src/app/pack_startup.rs (prepare, prepare_pack, spawn_prepare)
 *   - crates/app/src/dirs.rs (guide_at_risk, guide_in_managed_pack)
 *   - crates/app/src/pack_loader.rs (PackJob::load_managed)
 *   - crates/app/src/datapack_update.rs (PackJob, UpdateWorker, has_user_pack, restore_backup, apply_staged)
 *   - crates/app/src/download.rs (UpdateControl, Cancelled)
 *   - crates/app/src/app_update.rs (AppSource::stage_update)
 *   - crates/core/src/app_release.rs (AppFolder, previous, recorded_hash, discard_previous, remove_dir_if_present, PartialUpdate, Swap)
 *   - crates/core/src/datapack/install.rs (extract_and_install, StagedPack::load, StagedPack::activate, discard_pack, restore_loadable_backup, replace_live, begin_or_resume_commit)
 *)
EXTENDS Naturals

CONSTANT AllowLateCancel

VARIABLES
    phase,                   \* Main thread startup phase
    restart_kind,            \* "none" | "settings" | "switch" (consumed once the pack stage starts)
    parent_wait,             \* legacy PID, matching timestamp or reused PID, then the wait outcome
    lock_held,               \* Single-instance mutex Local\Exile-GPUI acquired
    live,                    \* "blocked"는 경로 차단과 설정 오류·사용자 가이드로 인한 갱신 보류를 포함한다.
    prev,                    \* 백업도 live와 같은 상태를 사용한다.
    downloaded_flag,         \* 예약 팩 적용이나 최초 설치가 성공했거나 복구 다운로드를 시작했다.
    download_attempts,       \* PackJob::install invocations in this attempt; Retry starts a new attempt
    dl_caller,               \* "none" | "ensure" (first_install) | "repair" | "staged"
    worker,                  \* datapack-startup worker thread phase
    progress,                \* "open"은 취소 가능, "close_queued"는 닫기 입력 대기
    cancel,                  \* Progress window accepted cancellation
    committing,              \* Worker won the atomic transition into the disk swap
    had_live,                \* 교체 전 사용 중인 팩의 존재 여부
    saved_live,              \* Pre-swap content of `live` ("missing" | "valid" | "damaged")
    had_prev,                \* 현재 팩을 옮길 때 백업 자리가 차 있는지 여부
    displaced,               \* "none" | "in_prev" | "in_scratch" | "parked_bad"
    rollback_attempted,      \* 원래 폴더로 되돌리는 이름 변경을 시도했는지 여부
    install_failed,          \* TRUE if download/stage/swap returned an error
    reported_success,        \* 설치 작업이 성공을 반환했다. 이후 팩 읽기와 UI 시작은 별개다.
    app                      \* 앱 자체 업데이트. source는 이번 실행에서 새 앱을 받을 수 있는지,
                             \* staged는 적용 표시, exe와 old는 실행 파일과 앱 소유 백업의 내용이다.

vars == <<
    phase, restart_kind, parent_wait, lock_held, live, prev,
    downloaded_flag, download_attempts, dl_caller, worker, progress,
    cancel, committing, had_live, saved_live, had_prev,
    displaced, rollback_attempted, install_failed, reported_success, app
>>

TypeOK ==
    /\ phase \in {
        "init", "wait_parent", "acquire_lock", "check_app", "check_staged", "check_ensure",
        "check_manifest", "game_restart", "game_switched",
        "dl_install", "load_pack", "launch_gpui",
        "app_update", "app_restart",
        "pack_failed",
        "running", "handed_off", "already_running", "cancelled_exit", "startup_error"
       }
    /\ restart_kind \in {"none", "settings", "switch"}
    /\ parent_wait \in {"na", "waiting", "legacy", "reused", "exited", "timeout", "error"}
    /\ lock_held \in BOOLEAN
    /\ live \in {"unseen", "missing", "valid", "damaged", "blocked"}
    /\ prev \in {"unseen", "missing", "valid", "damaged", "blocked"}
    /\ downloaded_flag \in BOOLEAN
    /\ download_attempts \in 0..2
    /\ dl_caller \in {"none", "ensure", "repair", "staged"}
    /\ worker \in {
        "idle", "downloading", "staging", "swapping", "displaced", "promoted",
        "done_ok", "done_cancelled", "done_failed"
       }
    /\ progress \in {"closed", "open", "close_queued", "closing"}
    /\ cancel \in BOOLEAN
    /\ committing \in BOOLEAN
    /\ had_live \in BOOLEAN
    /\ saved_live \in {"missing", "valid", "damaged"}
    /\ had_prev \in BOOLEAN
    /\ displaced \in {"none", "in_prev", "in_scratch", "parked_bad"}
    /\ rollback_attempted \in BOOLEAN
    /\ install_failed \in BOOLEAN
    /\ reported_success \in BOOLEAN
    /\ app \in [source: BOOLEAN, staged: BOOLEAN, swap_failed: BOOLEAN,
               partial: {"none", "writing", "incomplete", "verified", "failed"},
               exe: {"current", "new", "missing"}, old: {"none", "leftover", "current"}]

Init ==
    /\ phase = "init"
    /\ restart_kind = "none"
    /\ parent_wait = "na"
    /\ lock_held = FALSE
    /\ live = "unseen"
    /\ prev = "unseen"
    /\ downloaded_flag = FALSE
    /\ download_attempts = 0
    /\ dl_caller = "none"
    /\ worker = "idle"
    /\ progress = "closed"
    /\ cancel = FALSE
    /\ committing = FALSE
    /\ had_live = FALSE
    /\ saved_live = "missing"
    /\ had_prev = FALSE
    /\ displaced = "none"
    /\ rollback_attempted = FALSE
    /\ install_failed = FALSE
    /\ reported_success = FALSE
    /\ app = [source |-> FALSE, staged |-> FALSE, swap_failed |-> FALSE, partial |-> "none",
              exe |-> "current", old |-> "none"]

\* --- Stage 1: Restart token handoff & single-instance lock (run, may_check_single_instance) ---

StartCold ==
    /\ phase = "init"
    /\ phase' = "acquire_lock"
    /\ restart_kind' = "none"
    /\ parent_wait' = "na"
    /\ UNCHANGED <<
        app, lock_held, live, prev, downloaded_flag, download_attempts, dl_caller,
        worker, progress, cancel, committing, had_live, saved_live,
        had_prev, displaced, rollback_attempted, install_failed, reported_success
       >>

StartRestartSettings ==
    /\ phase = "init"
    /\ phase' = "wait_parent"
    /\ restart_kind' = "settings"
    /\ parent_wait' \in {"waiting", "legacy", "reused"}
    /\ UNCHANGED <<
        app, lock_held, live, prev, downloaded_flag, download_attempts, dl_caller,
        worker, progress, cancel, committing, had_live, saved_live,
        had_prev, displaced, rollback_attempted, install_failed, reported_success
       >>

StartRestartSwitch ==
    /\ phase = "init"
    /\ phase' = "wait_parent"
    /\ restart_kind' = "switch"
    /\ parent_wait' \in {"waiting", "legacy", "reused"}
    /\ UNCHANGED <<
        app, lock_held, live, prev, downloaded_flag, download_attempts, dl_caller,
        worker, progress, cancel, committing, had_live, saved_live,
        had_prev, displaced, rollback_attempted, install_failed, reported_success
       >>

\* wait_process_instance_exit compares the creation time on the handle it opened.
\* A different creation time means the token's author is already gone.
ParentReused ==
    /\ phase = "wait_parent" /\ parent_wait = "reused"
    /\ parent_wait' = "exited" /\ phase' = "acquire_lock"
    /\ UNCHANGED <<app, restart_kind, lock_held, live, prev, downloaded_flag,
                   download_attempts, dl_caller, worker, progress, cancel, committing,
                   had_live, saved_live, had_prev, displaced, rollback_attempted,
                   install_failed, reported_success>>

ParentExited ==
    /\ phase = "wait_parent"
    /\ parent_wait \in {"waiting", "legacy"}
    /\ parent_wait' = "exited"
    /\ phase' = "acquire_lock"
    /\ UNCHANGED <<
        app, restart_kind, lock_held, live, prev, downloaded_flag, download_attempts,
        dl_caller, worker, progress, cancel, committing, had_live,
        saved_live, had_prev, displaced, rollback_attempted, install_failed,
        reported_success
       >>

\* wait_process_exit -> Ok(false) -> may_check_single_instance -> Ok(false) -> "이미 실행 중입니다"
ParentWaitTimeout ==
    /\ phase = "wait_parent"
    /\ parent_wait \in {"waiting", "legacy"}
    /\ parent_wait' = "timeout"
    /\ phase' = "already_running"
    /\ UNCHANGED <<
        app, restart_kind, lock_held, live, prev, downloaded_flag, download_attempts,
        dl_caller, worker, progress, cancel, committing, had_live,
        saved_live, had_prev, displaced, rollback_attempted, install_failed,
        reported_success
       >>

\* wait_process_exit -> Err(_) -> may_check_single_instance -> Err(PublicStartupError)
ParentWaitError ==
    /\ phase = "wait_parent"
    /\ parent_wait \in {"waiting", "legacy"}
    /\ parent_wait' = "error"
    /\ phase' = "startup_error"
    /\ UNCHANGED <<
        app, restart_kind, lock_held, live, prev, downloaded_flag, download_attempts,
        dl_caller, worker, progress, cancel, committing, had_live,
        saved_live, had_prev, displaced, rollback_attempted, install_failed,
        reported_success
       >>

\* single_instance -> Ok(Some(guard)); observes initial managed user-folder and app-folder disk state.
\* source가 FALSE이면 직접 빌드한 앱이다. leftover는 지난 교체에서 남은 앱 소유 백업이다.
AcquireLockOk ==
    /\ phase = "acquire_lock"
    /\ \E l \in {"missing", "valid", "damaged", "blocked"}, p \in {"missing", "valid", "damaged", "blocked"} :
        /\ live' = l
        /\ prev' = p
    /\ \E source, staged \in BOOLEAN, old \in {"none", "leftover"} :
        /\ (staged \/ old = "leftover") => source
        /\ app' = [app EXCEPT !.source = source, !.staged = staged, !.old = old]
    /\ lock_held' = TRUE
    /\ phase' = "check_app"
    /\ UNCHANGED <<
        restart_kind, parent_wait, downloaded_flag, download_attempts, dl_caller,
        worker, progress, cancel, committing, had_live, saved_live,
        had_prev, displaced, rollback_attempted, install_failed, reported_success
       >>

\* single_instance -> Ok(None) (ERROR_ALREADY_EXISTS) -> "이미 실행 중입니다"
AcquireLockBusy ==
    /\ phase = "acquire_lock"
    /\ phase' = "already_running"
    /\ UNCHANGED <<
        app, restart_kind, parent_wait, lock_held, live, prev, downloaded_flag,
        download_attempts, dl_caller, worker, progress, cancel,
        committing, had_live, saved_live, had_prev, displaced,
        rollback_attempted, install_failed, reported_success
       >>

\* single_instance -> Err(_) -> PublicStartupError
AcquireLockError ==
    /\ phase = "acquire_lock"
    /\ phase' = "startup_error"
    /\ UNCHANGED <<
        app, restart_kind, parent_wait, lock_held, live, prev, downloaded_flag,
        download_attempts, dl_caller, worker, progress, cancel,
        committing, had_live, saved_live, had_prev, displaced,
        rollback_attempted, install_failed, reported_success
       >>

\* --- 받아 둔 앱 교체 (switch_to_staged, AppFolder::apply_staged, Swap) ---
\* 잠금을 쥔 채 GPUI를 시작하기 전에 끝내므로 취소나 창 닫기가 끼어들 수 없다.

AppUnchanged == <<
    restart_kind, parent_wait, lock_held, live, prev, downloaded_flag,
    download_attempts, dl_caller, worker, progress, cancel, committing,
    had_live, saved_live, had_prev, displaced, rollback_attempted,
    install_failed, reported_success
>>

SkipApp ==
    /\ phase = "check_app"
    /\ ~app.staged
    /\ phase' = "check_staged"
    /\ UNCHANGED <<app, AppUnchanged>>

\* 새 앱은 이 프로세스가 끝나기를 기다린다. 적용 폴더 정리에 실패해도 새 앱이 다시 치운다.
SwapAppOk ==
    /\ phase = "check_app"
    /\ app.staged
    /\ app' = [app EXCEPT !.staged = FALSE, !.exe = "new", !.old = "current"]
    /\ phase' = "handed_off"
    /\ UNCHANGED AppUnchanged

\* A valid marker for the same or an older version is cleaned up without a handoff.
DiscardOldApp ==
    /\ phase = "check_app" /\ app.staged
    /\ app' = [app EXCEPT !.staged = FALSE]
    /\ phase' = "check_staged"
    /\ UNCHANGED AppUnchanged

\* 결과는 실패한 단계와 되돌리기 결과로 나뉜다. 어느 경우든 이번 실행에서는 앱을 다시 받지 않는다.
SwapAppFails ==
    /\ phase = "check_app"
    /\ app.staged
    /\ \E outcome \in {
            [exe |-> "current", old |-> app.old, staged |-> FALSE], \* 백업 경로 충돌 또는 앱 소유 백업 정리 실패
            [exe |-> "current", old |-> "none", staged |-> FALSE],  \* 옮기지 못했거나 모두 되돌렸다
            [exe |-> "current", old |-> "current", staged |-> FALSE], \* 이름을 못 바꿔 `.old`를 복사했다
            [exe |-> "missing", old |-> "current", staged |-> TRUE],  \* 새 exe를 놓거나 실행하지 못하고 되돌리지도 못했다
            [exe |-> "new", old |-> "current", staged |-> TRUE]} :    \* 실행에 실패하고 새 exe도 옮기지 못했다
        app' = [app EXCEPT !.source = FALSE, !.swap_failed = TRUE,
                           !.exe = outcome.exe, !.old = outcome.old, !.staged = outcome.staged]
    /\ phase' = "check_staged"
    /\ UNCHANGED AppUnchanged

\* 예약 팩이 없거나 경로·막 목록·해시 검증에 실패하면 현재 팩을 확인한다.
SkipStaged ==
    /\ phase = "check_staged"
    /\ phase' = "check_ensure"
    /\ UNCHANGED <<
        app, restart_kind, parent_wait, lock_held, live, prev, downloaded_flag,
        download_attempts, dl_caller, worker, progress, cancel, committing,
        had_live, saved_live, had_prev, displaced, rollback_attempted,
        install_failed, reported_success
       >>

\* A retry screen can be closed before StagedPack::activate claims its token.
CancelBeforeStaged ==
    /\ phase = "check_staged" /\ ~committing /\ ~cancel
    /\ cancel' = TRUE /\ phase' = "cancelled_exit"
    /\ UNCHANGED <<app, restart_kind, parent_wait, lock_held, live, prev,
                   downloaded_flag, download_attempts, dl_caller, worker, progress,
                   committing, had_live, saved_live, had_prev, displaced,
                   rollback_attempted, install_failed, reported_success>>

\* 이미 받은 팩은 다운로드 횟수를 늘리지 않고 같은 교체 절차로 들어간다.
ApplyStaged ==
    /\ phase = "check_staged"
    /\ live /= "blocked" /\ prev /= "blocked"
    /\ phase' = "dl_install"
    /\ dl_caller' = "staged"
    /\ had_live' = (live /= "missing")
    /\ saved_live' = live
    /\ had_prev' = (prev /= "missing")
    /\ worker' = IF had_live' THEN "swapping" ELSE "displaced"
    /\ committing' = TRUE
    /\ UNCHANGED <<
        app, restart_kind, parent_wait, lock_held, live, prev, downloaded_flag,
        download_attempts, progress, cancel, displaced,
        rollback_attempted, install_failed, reported_success
       >>

\* 실패하면 원래 팩으로 시작을 계속한다. 성공한 경우에는 새로 내려받지 않는다.
FinishStaged ==
    /\ phase = "dl_install"
    /\ dl_caller = "staged" /\ progress = "closed"
    /\ worker \in {"done_ok", "done_failed"}
    /\ phase' = "check_ensure"
    /\ downloaded_flag' = (worker = "done_ok")
    /\ dl_caller' = "none"
    /\ worker' = "idle"
    /\ had_live' = FALSE
    /\ saved_live' = "missing"
    /\ had_prev' = FALSE
    /\ displaced' = "none"
    /\ rollback_attempted' = FALSE
    /\ install_failed' = FALSE
    /\ UNCHANGED <<
        app, restart_kind, parent_wait, lock_held, live, prev, download_attempts,
        progress, cancel, committing, reported_success
       >>

\* 사용 중인 팩에 메타데이터가 없을 때만 백업을 먼저 확인한다.
EnsureBackupRestoreOk ==
    /\ phase = "check_ensure"
    /\ live = "missing"
    /\ prev = "valid"
    /\ live' = "valid"
    /\ prev' = "missing"
    /\ committing' = TRUE
    /\ UNCHANGED <<
        app, phase, restart_kind, parent_wait, lock_held, downloaded_flag,
        download_attempts, dl_caller, worker, progress, cancel,
        had_live, saved_live, had_prev, displaced,
        rollback_attempted, install_failed, reported_success
       >>

\* 사용할 수 없는 경로나 실패한 백업 복구는 설치를 시작하기 전에 보고한다.
EnsureBackupRestoreFail ==
    /\ phase = "check_ensure"
    /\ (live = "blocked" \/ (live = "missing" /\ prev \in {"valid", "blocked"}))
    /\ phase' = "pack_failed"
    /\ UNCHANGED <<
        app, restart_kind, parent_wait, lock_held, live, prev, downloaded_flag,
        download_attempts, dl_caller, worker, progress, cancel,
        committing, had_live, saved_live, had_prev, displaced,
        rollback_attempted, install_failed, reported_success
       >>

\* 메타데이터가 있으면 팩을 읽는다. 정션처럼 교체는 막혀도 읽을 수 있는 경로가 있다.
EnsureKeepExistingNoDownload ==
    /\ phase = "check_ensure"
    /\ live \in {"valid", "damaged", "blocked"}
    /\ restart_kind' = "none"
    /\ phase' = "load_pack"
    /\ UNCHANGED <<
        app, parent_wait, lock_held, live, prev, downloaded_flag,
        download_attempts, dl_caller, worker, progress, cancel,
        committing, had_live, saved_live, had_prev, displaced,
        rollback_attempted, install_failed, reported_success
       >>

\* user_pack checks for a loadable backup before fetching a first manifest.
BackupUnavailable ==
    /\ phase = "check_ensure" /\ live = "missing" /\ prev \in {"missing", "damaged"}
    /\ phase' = "check_manifest"
    /\ UNCHANGED <<app, AppUnchanged>>

\* First install (no live, no loadable backup) and manifest fetch fails
\* (NeedsNewerApp ends here only when this run cannot update the app)
EnsureManifestFailNoPack ==
    /\ phase = "check_manifest"
    /\ live = "missing"
    /\ prev \in {"missing", "damaged"}
    /\ restart_kind' = "none"
    /\ phase' = "pack_failed"
    /\ UNCHANGED <<
        app, parent_wait, lock_held, live, prev, downloaded_flag,
        download_attempts, dl_caller, worker, progress, cancel,
        committing, had_live, saved_live, had_prev, displaced,
        rollback_attempted, install_failed, reported_success
       >>

\* first_install downloads. An existing pack is never replaced here; updates are staged in the background.
EnsureStartDownload ==
    /\ phase = "check_manifest"
    /\ live = "missing"
    /\ prev \in {"missing", "damaged"}
    /\ download_attempts < 2
    /\ restart_kind' = "none"
    /\ phase' = "dl_install"
    /\ dl_caller' = "ensure"
    /\ download_attempts' = download_attempts + 1
    /\ worker' = "downloading"
    /\ progress' = "open"
    /\ cancel' = FALSE
    /\ committing' = committing
    /\ had_live' = (live /= "missing")
    /\ saved_live' = live
    /\ had_prev' = (prev /= "missing")
    /\ displaced' = "none"
    /\ rollback_attempted' = FALSE
    /\ install_failed' = FALSE
    /\ reported_success' = FALSE
    /\ UNCHANGED <<app, parent_wait, lock_held, live, prev, downloaded_flag>>

\* --- Stage 3: install worker thread racing the startup window ---

\* A Cancel click or window close must win the atomic transition (UpdateControl::cancel).
UserCancelProgress ==
    /\ phase = "dl_install"
    /\ progress = "open"
    /\ progress' = "closed"
    /\ cancel' = TRUE
    /\ (~committing \/ AllowLateCancel)
    /\ UNCHANGED <<
        app, phase, restart_kind, parent_wait, lock_held, live, prev,
        downloaded_flag, download_attempts, dl_caller, worker,
        committing, had_live, saved_live, had_prev, displaced, rollback_attempted,
        install_failed, reported_success
       >>

\* The abort signal can win after request_cancel returns false. The UI waits for
\* the worker. Observe a close racing displacement immediately after the rename.
CloseDuringCommit ==
    /\ phase \in {"dl_install", "app_update"} /\ committing /\ ~cancel
    /\ worker # "swapping" /\ progress \in {"open", "closed"}
    /\ progress' = "closing"
    /\ UNCHANGED <<app, phase, restart_kind, parent_wait, lock_held, live, prev,
                   downloaded_flag, download_attempts, dl_caller, worker, cancel,
                   committing, had_live, saved_live, had_prev, displaced,
                   rollback_attempted, install_failed, reported_success>>

JoinAfterClose ==
    /\ phase = "dl_install" /\ progress = "closing"
    /\ worker \in {"done_ok", "done_failed", "done_cancelled"}
    /\ phase' = "cancelled_exit" /\ worker' = "idle" /\ dl_caller' = "none"
    /\ UNCHANGED <<app, restart_kind, parent_wait, lock_held, live, prev,
                   downloaded_flag, download_attempts, progress, cancel, committing,
                   had_live, saved_live, had_prev, displaced, rollback_attempted,
                   install_failed, reported_success>>

\* 설치 결과를 확정하면 이후의 창 닫기는 설치를 되돌리지 않고 시작만 중단한다.
ProgressWindowClosesOnDone ==
    /\ phase = "dl_install"
    /\ progress = "open"
    /\ worker \in {"done_ok", "done_cancelled", "done_failed"}
    /\ progress' = "closed"
    /\ UNCHANGED <<
        app, phase, restart_kind, parent_wait, lock_held, live, prev,
        downloaded_flag, download_attempts, dl_caller, worker, cancel,
        committing, had_live, saved_live, had_prev, displaced,
        rollback_attempted, install_failed, reported_success
       >>

\* UpdateControl::cancel aborts the pending request
DownloadAborted ==
    /\ phase = "dl_install"
    /\ worker = "downloading"
    /\ ((cancel /\ progress = "closed") \/ progress = "closing")
    /\ worker' = "done_cancelled"
    /\ UNCHANGED <<
        app, phase, restart_kind, parent_wait, lock_held, live, prev,
        downloaded_flag, download_attempts, dl_caller, progress, cancel,
        committing, had_live, saved_live, had_prev, displaced,
        rollback_attempted, install_failed, reported_success
       >>

\* download_zip fails (network/size/hash/write)
DownloadFails ==
    /\ phase = "dl_install"
    /\ worker = "downloading"
    /\ worker' = "done_failed"
    /\ install_failed' = TRUE
    /\ UNCHANGED <<
        app, phase, restart_kind, parent_wait, lock_held, live, prev,
        downloaded_flag, download_attempts, dl_caller, progress, cancel,
        committing, had_live, saved_live, had_prev, displaced,
        rollback_attempted, reported_success
       >>

\* 취소 전에 다운로드가 완료되어 설치 검증으로 들어간다.
DownloadSucceeds ==
    /\ phase = "dl_install"
    /\ worker = "downloading"
    /\ worker' = "staging"
    /\ UNCHANGED <<
        app, phase, restart_kind, parent_wait, lock_held, live, prev,
        downloaded_flag, download_attempts, dl_caller, progress, cancel,
        committing, had_live, saved_live, had_prev, displaced,
        rollback_attempted, install_failed, reported_success
       >>

\* 압축 해제나 검증, 교체 준비 중 취소 요청을 확인한다.
StageCancelled ==
    /\ phase = "dl_install"
    /\ worker = "staging"
    /\ cancel
    /\ worker' = "done_cancelled"
    /\ UNCHANGED <<
        app, phase, restart_kind, parent_wait, lock_held, live, prev,
        downloaded_flag, download_attempts, dl_caller, progress, cancel,
        committing, had_live, saved_live, had_prev, displaced,
        rollback_attempted, install_failed, reported_success
       >>

\* Extraction, validation, or live/backup metadata lookup fails before the swap.
StageFails ==
    /\ phase = "dl_install"
    /\ worker = "staging"
    /\ worker' = "done_failed"
    /\ install_failed' = TRUE
    /\ UNCHANGED <<
        app, phase, restart_kind, parent_wait, lock_held, live, prev,
        downloaded_flag, download_attempts, dl_caller, progress, cancel,
        committing, had_live, saved_live, had_prev, displaced,
        rollback_attempted, reported_success
       >>

\* begin_commit atomically claims the swap before the first rename.
BeginCommit ==
    /\ phase = "dl_install"
    /\ worker = "staging"
    /\ ~cancel
    /\ committing' = TRUE
    /\ worker' = IF had_live THEN "swapping" ELSE "displaced"
    /\ UNCHANGED <<
        app, phase, restart_kind, parent_wait, lock_held, live, prev,
        downloaded_flag, download_attempts, dl_caller, progress, cancel,
        had_live, saved_live, had_prev, displaced,
        rollback_attempted, install_failed, reported_success
       >>

\* should_promote_live_to_previous: move the damaged backup to scratch
\* before naming the only loadable copy .prev. A failed move leaves both intact.
NeedsPromotion == live = "valid" /\ prev = "damaged"
ParkDamagedBackup ==
    /\ phase = "dl_install" /\ worker = "swapping" /\ NeedsPromotion
    /\ prev' = "missing" /\ had_prev' = FALSE /\ displaced' = "parked_bad"
    /\ UNCHANGED <<app, phase, restart_kind, parent_wait, lock_held, live,
                   downloaded_flag, download_attempts, dl_caller, worker, progress,
                   cancel, committing, had_live, saved_live, rollback_attempted,
                   install_failed, reported_success>>

\* If restoring the damaged backup also fails, scratch.keep() retains it.
RestoredBackup == {"damaged", "missing"}
DisplaceLiveFails ==
    /\ phase = "dl_install"
    /\ worker = "swapping"
    /\ had_live
    /\ worker' = "done_failed"
    /\ install_failed' = TRUE
    /\ prev' \in (IF displaced = "parked_bad" THEN RestoredBackup ELSE {prev})
    /\ displaced' = "none"
    /\ UNCHANGED <<
        app, phase, restart_kind, parent_wait, lock_held, live,
        downloaded_flag, download_attempts, dl_caller, progress, cancel,
        committing, had_live, saved_live, had_prev,
        rollback_attempted, reported_success
       >>

\* 백업이 있으면 원본을 별도 임시 폴더로 옮긴다.
DisplaceLiveOk ==
    /\ phase = "dl_install"
    /\ worker = "swapping"
    /\ had_live
    /\ ~NeedsPromotion
    /\ worker' = IF displaced = "parked_bad" THEN "promoted" ELSE "displaced"
    /\ live' = "missing"
    /\ IF had_prev THEN
         /\ displaced' = "in_scratch"
         /\ UNCHANGED prev
       ELSE
         /\ displaced' = "in_prev"
         /\ prev' = saved_live
    /\ UNCHANGED <<
        app, phase, restart_kind, parent_wait, lock_held, downloaded_flag,
        download_attempts, dl_caller, progress, cancel, committing,
        had_live, saved_live, had_prev, rollback_attempted, install_failed,
        reported_success
       >>

\* 예약 팩을 적용할 때는 다시 읽기에 성공할 때까지 백업을 보관한다.
CommitSwapOk ==
    /\ phase = "dl_install"
    /\ worker \in {"displaced", "promoted"}
    /\ live' = "valid"
    /\ prev' \in (IF dl_caller = "staged" THEN {prev} ELSE {prev, "missing"})
    /\ displaced' = "none"
    /\ worker' = "done_ok"
    /\ UNCHANGED <<
        app, phase, restart_kind, parent_wait, lock_held, downloaded_flag,
        download_attempts, dl_caller, progress, cancel, committing,
        had_live, saved_live, had_prev, rollback_attempted, install_failed,
        reported_success
       >>

\* 새 팩 이동이 실패해도 원본을 제자리로 돌려놓는다.
CommitSwapFailsRollbackOk ==
    /\ phase = "dl_install"
    /\ worker \in {"displaced", "promoted"}
    /\ worker' = "done_failed"
    /\ install_failed' = TRUE
    /\ IF had_live THEN
         /\ live' = saved_live
         /\ rollback_attempted' = TRUE
         /\ displaced' = "none"
         /\ prev' \in (IF worker = "promoted" THEN RestoredBackup
                         ELSE IF had_prev THEN {prev} ELSE {"missing"})
       ELSE
         UNCHANGED <<app, live, prev, displaced, rollback_attempted>>
    /\ UNCHANGED <<
        app, phase, restart_kind, parent_wait, lock_held, downloaded_flag,
        download_attempts, dl_caller, progress, cancel, committing,
        had_live, saved_live, had_prev, reported_success
       >>

\* 원복에도 실패하면 원본을 옮긴 경로가 남아야 한다.
CommitSwapFailsRollbackFails ==
    /\ phase = "dl_install"
    /\ worker \in {"displaced", "promoted"}
    /\ had_live
    /\ worker' = "done_failed"
    /\ install_failed' = TRUE
    /\ rollback_attempted' = TRUE
    /\ UNCHANGED <<
        app, phase, restart_kind, parent_wait, lock_held, live, prev,
        downloaded_flag, download_attempts, dl_caller, progress, cancel,
        committing, had_live, saved_live, had_prev, displaced,
        reported_success
       >>

\* An accepted cancellation (PackJob::cancelled_first) takes precedence
\* over pre-commit worker errors. Rename failures retain their outcome.
WorkerOutcome ==
    IF worker = "done_failed" /\ cancel /\ ~committing
    THEN "done_cancelled"
    ELSE worker

\* Main thread joins worker after progress window closes.
\* Keep the attempt's cancellation and commit decisions for the outcome invariant.
JoinWorkerFromEnsure ==
    /\ phase = "dl_install"
    /\ dl_caller = "ensure"
    /\ progress = "closed"
    /\ worker \in {"done_ok", "done_cancelled", "done_failed"}
    /\ dl_caller' = "none"
    /\ worker' = "idle"
    /\ had_live' = FALSE
    /\ saved_live' = "missing"
    /\ had_prev' = FALSE
    /\ displaced' = "none"
    /\ rollback_attempted' = FALSE
    /\ CASE WorkerOutcome = "done_ok" ->
            /\ downloaded_flag' = TRUE
            /\ reported_success' = TRUE
            /\ phase' = "load_pack"
         [] WorkerOutcome = "done_cancelled" ->
            /\ reported_success' = FALSE
            /\ downloaded_flag' = FALSE
            /\ phase' = "cancelled_exit"
         [] WorkerOutcome = "done_failed" ->
            /\ reported_success' = FALSE
            /\ downloaded_flag' = FALSE
            /\ phase' = "pack_failed"
    /\ UNCHANGED <<
        app, restart_kind, parent_wait, lock_held, live, prev, download_attempts,
        progress, cancel, committing, install_failed
       >>

\* Managed load handles the repair download result
JoinWorkerFromRepair ==
    /\ phase = "dl_install"
    /\ dl_caller = "repair"
    /\ progress = "closed"
    /\ worker \in {"done_ok", "done_cancelled", "done_failed"}
    /\ dl_caller' = "none"
    /\ worker' = "idle"
    /\ had_live' = FALSE
    /\ saved_live' = "missing"
    /\ had_prev' = FALSE
    /\ displaced' = "none"
    /\ rollback_attempted' = FALSE
    /\ CASE WorkerOutcome = "done_ok" ->
            /\ reported_success' = TRUE
            /\ prev' \in (IF live = "valid" THEN {prev, "missing"} ELSE {prev})
            /\ phase' = IF live = "valid" THEN "launch_gpui" ELSE "pack_failed"
         [] WorkerOutcome = "done_cancelled" ->
            /\ reported_success' = FALSE
            /\ UNCHANGED prev
            /\ phase' = "cancelled_exit"
         [] WorkerOutcome = "done_failed" ->
            /\ reported_success' = FALSE
            /\ UNCHANGED prev
            /\ phase' = "pack_failed"
    /\ UNCHANGED <<
        app, restart_kind, parent_wait, lock_held, live, downloaded_flag,
        download_attempts, progress, cancel, committing, install_failed
       >>

\* --- Stage 4: PackJob::load_managed ---

\* 설치 직후 다시 읽을 때 파일이 사라졌거나 손상으로 판정될 수 있다.
InstalledPackChanged ==
    /\ live = "valid"
    /\ \/ (phase = "load_pack" /\ downloaded_flag)
       \/ (phase = "dl_install" /\ dl_caller = "repair" /\ worker = "done_ok")
    /\ live' \in {"missing", "damaged"}
    /\ UNCHANGED <<
        app, phase, restart_kind, parent_wait, lock_held, prev, downloaded_flag,
        download_attempts, dl_caller, worker, progress, cancel, committing,
        had_live, saved_live, had_prev, displaced, rollback_attempted,
        install_failed, reported_success
       >>

\* 현재 팩을 읽었어도 현재 경로나 백업 경로가 관리 대상이 아니면 백업을 보존한다.
LoadPackOk ==
    /\ phase = "load_pack"
    /\ live \in {"valid", "blocked"}
    /\ prev' \in (IF live = "blocked" \/ prev = "blocked" THEN {prev} ELSE {prev, "missing"})
    /\ phase' = "launch_gpui"
    /\ UNCHANGED <<
        app, restart_kind, parent_wait, lock_held, live, downloaded_flag,
        download_attempts, dl_caller, worker, progress, cancel,
        committing, had_live, saved_live, had_prev, displaced,
        rollback_attempted, install_failed, reported_success
       >>

\* Live pack failed to load; repair restores a loadable .prev without network
RepairFromBackupOk ==
    /\ phase = "load_pack"
    /\ live \in {"missing", "damaged"}
    /\ prev = "valid"
    /\ live' = "valid"
    /\ prev' = "missing"
    /\ phase' = "launch_gpui"
    /\ committing' = TRUE
    /\ UNCHANGED <<
        app, restart_kind, parent_wait, lock_held, downloaded_flag,
        download_attempts, dl_caller, worker, progress, cancel,
        had_live, saved_live, had_prev, displaced,
        rollback_attempted, install_failed, reported_success
       >>

\* restore_loadable_backup hit Io/Replace error; keeps backup, does not download
RepairFromBackupFail ==
    /\ phase = "load_pack"
    /\ live \in {"missing", "damaged"}
    /\ prev \in {"valid", "blocked"}
    /\ phase' = "pack_failed"
    /\ UNCHANGED <<
        app, restart_kind, parent_wait, lock_held, live, prev, downloaded_flag,
        download_attempts, dl_caller, worker, progress, cancel,
        committing, had_live, saved_live, had_prev, displaced,
        rollback_attempted, install_failed, reported_success
       >>

\* No loadable backup and download budget not yet spent (~downloaded_flag): repair downloads once
RepairStartDownload ==
    /\ phase = "load_pack"
    /\ live \in {"missing", "damaged"}
    /\ prev \in {"missing", "damaged"}
    /\ ~downloaded_flag
    /\ download_attempts < 2
    /\ phase' = "dl_install"
    /\ dl_caller' = "repair"
    /\ downloaded_flag' = TRUE
    /\ download_attempts' = download_attempts + 1
    /\ worker' = "downloading"
    /\ progress' = "open"
    /\ cancel' = FALSE
    /\ committing' = committing
    /\ had_live' = (live /= "missing")
    /\ saved_live' = live
    /\ had_prev' = (prev /= "missing")
    /\ displaced' = "none"
    /\ rollback_attempted' = FALSE
    /\ install_failed' = FALSE
    /\ reported_success' = FALSE
    /\ UNCHANGED <<app, restart_kind, parent_wait, lock_held, live, prev>>

\* Repair manifest fetch fails before PackJob::install
RepairManifestFails ==
    /\ phase = "load_pack"
    /\ live \in {"missing", "damaged"}
    /\ prev \in {"missing", "damaged"}
    /\ ~downloaded_flag
    /\ downloaded_flag' = TRUE
    /\ phase' = "pack_failed"
    /\ UNCHANGED <<
        app, restart_kind, parent_wait, lock_held, live, prev,
        download_attempts, dl_caller, worker, progress, cancel,
        committing, had_live, saved_live, had_prev, displaced,
        rollback_attempted, install_failed, reported_success
       >>

\* No loadable backup and ensure already spent the download budget (downloaded_flag = TRUE)
RepairBudgetExhausted ==
    /\ phase = "load_pack"
    /\ live \in {"missing", "damaged"}
    /\ prev \in {"missing", "damaged"}
    /\ downloaded_flag
    /\ phase' = "pack_failed"
    /\ UNCHANGED <<
        app, restart_kind, parent_wait, lock_held, live, prev, downloaded_flag,
        download_attempts, dl_caller, worker, progress, cancel,
        committing, had_live, saved_live, had_prev, displaced,
        rollback_attempted, install_failed, reported_success
       >>

\* --- 팩이 요구한 앱 업데이트 (spawn_prepare, AppSource::stage_update, prepare) ---

\* 목록, 현재 팩 또는 복구할 백업이 새 앱을 요구한다. 새 형식의 백업은 blocked에 포함한다.
StartAppUpdate ==
    /\ app.source
    /\ \/ (phase = "check_manifest" /\ live = "missing" /\ prev \in {"missing", "damaged"})
       \/ (phase = "check_ensure" /\ live = "blocked")
       \/ (phase = "check_ensure" /\ live = "missing" /\ prev = "blocked")
       \/ (phase = "load_pack" /\ live = "damaged" /\ prev = "blocked")
       \/ (phase = "load_pack" /\ live \in {"missing", "damaged"}
              /\ prev \in {"missing", "damaged"} /\ ~downloaded_flag)
    /\ phase' = "app_update"
    /\ progress' = "open"
    /\ app' = [app EXCEPT !.staged = FALSE, !.partial = "writing"] \* AppFolder::begin이 알려진 업데이트 파일만 정리한다
    /\ UNCHANGED <<
        restart_kind, parent_wait, lock_held, live, prev, downloaded_flag,
        download_attempts, dl_caller, worker, cancel, committing, had_live,
        saved_live, had_prev, displaced, rollback_attempted, install_failed,
        reported_success
       >>

\* 팩 교체를 시작한 적이 없을 때에만 같은 작업의 취소 토큰을 획득한다.
CancelAppUpdate ==
    /\ phase = "app_update" /\ ~committing
    /\ progress = "open"
    /\ progress' = "closed"
    /\ cancel' = TRUE
    /\ UNCHANGED <<
        app, phase, restart_kind, parent_wait, lock_held, live, prev,
        downloaded_flag, download_attempts, dl_caller, worker, committing,
        had_live, saved_live, had_prev, displaced, rollback_attempted,
        install_failed, reported_success
       >>

\* app_update::verify checks cancellation again before returning. A cancel
\* after this point can race PartialUpdate::finish, even during marker I/O.
AppBytesVerified ==
    /\ phase = "app_update" /\ app.partial = "writing" /\ ~cancel
    /\ app' = [app EXCEPT !.partial = "verified"]
    /\ UNCHANGED <<phase, AppUnchanged>>

\* The last notice was absent after the exe and two entries were extracted.
AppUnpackFailed ==
    /\ phase = "app_update" /\ app.partial = "writing"
    /\ app' = [app EXCEPT !.partial = "incomplete"]
    /\ UNCHANGED <<phase, AppUnchanged>>

AppMarkerFailed ==
    /\ phase = "app_update" /\ app.partial = "verified"
    /\ app' = [app EXCEPT !.partial = "failed"]
    /\ UNCHANGED <<phase, AppUnchanged>>

\* PartialUpdate::finish가 적용 표시를 쓴다. 이때까지 온 취소는 아직 확인하지 않았다.
MarkAppStaged ==
    /\ phase = "app_update"
    /\ ~app.staged /\ app.partial = "verified"
    /\ app' = [app EXCEPT !.staged = TRUE, !.partial = "none"]
    /\ UNCHANGED <<phase, AppUnchanged>>

\* 표시를 쓴 뒤 cancelled_first로 취소를 다시 확인한다.
AppUpdateReady ==
    /\ phase = "app_update"
    /\ app.staged /\ ~cancel
    /\ phase' = "app_restart"
    /\ progress' = IF progress = "closing" THEN "close_queued" ELSE "closed"
    /\ UNCHANGED <<
        app, restart_kind, parent_wait, lock_held, live, prev, downloaded_flag,
        download_attempts, dl_caller, worker, cancel, committing, had_live,
        saved_live, had_prev, displaced, rollback_attempted, install_failed,
        reported_success
       >>

AppUpdateCancelled ==
    /\ phase = "app_update"
    /\ (cancel \/ (progress = "closing" /\ ~app.staged))
    /\ app' = [app EXCEPT !.staged = FALSE, !.partial = "none"]
    /\ phase' = "cancelled_exit"
    /\ UNCHANGED AppUnchanged

\* 받지 못했거나 더 새 앱이 없으면 원래 팩 오류를 보인다.
AppUpdateFails ==
    /\ phase = "app_update"
    /\ ~app.staged /\ ~cancel /\ progress # "closing"
    /\ app' = [app EXCEPT !.partial = "none"]
    /\ phase' = "pack_failed"
    /\ progress' = "closed"
    /\ UNCHANGED <<
        restart_kind, parent_wait, lock_held, live, prev, downloaded_flag,
        download_attempts, dl_caller, worker, cancel, committing, had_live,
        saved_live, had_prev, displaced, rollback_attempted, install_failed,
        reported_success
       >>

\* 닫기를 확인한 뒤 새 프로세스를 띄운다. 띄우는 도중 온 닫기는 되돌리지 못한다.
RestartIntoNewApp ==
    /\ phase = "app_restart"
    /\ progress /= "close_queued"
    /\ phase' \in {"handed_off", "pack_failed"}
    /\ UNCHANGED <<app, AppUnchanged>>

\* A retry can select a different game before touching its pack directory.
RestartForGame ==
    /\ phase = "game_restart" /\ progress # "close_queued"
    /\ phase' \in {"game_switched", "pack_failed"}
    /\ UNCHANGED <<app, AppUnchanged>>

\* --- Failure screen (pack_startup.rs prepare) ---

\* 실패 화면의 재시도, 또는 팩·세션 준비 결과와 같은 차례에 닫기가 대기한다.
QueueClose ==
    /\ phase \in {"pack_failed", "launch_gpui", "app_restart", "game_restart"}
    /\ progress = "closed"
    /\ progress' = "close_queued"
    /\ UNCHANGED <<
        app, phase, restart_kind, parent_wait, lock_held, live, prev,
        downloaded_flag, download_attempts, dl_caller, worker, cancel,
        committing, had_live, saved_live, had_prev, displaced,
        rollback_attempted, install_failed, reported_success
       >>

\* 다시 시도하면 새 취소 핸들과 다운로드 기회로 예약 팩부터 다시 확인한다.
RetryPack ==
    /\ phase = "pack_failed"
    /\ progress /= "close_queued"
    /\ phase' \in {"check_staged", "game_restart"}
    /\ downloaded_flag' = FALSE
    /\ download_attempts' = 0
    /\ cancel' = FALSE
    /\ committing' = FALSE
    /\ install_failed' = FALSE
    /\ reported_success' = FALSE
    /\ UNCHANGED <<
        app, restart_kind, parent_wait, lock_held, live, prev, dl_caller, worker,
        progress, had_live, saved_live, had_prev, displaced, rollback_attempted
       >>

QuitStartup ==
    /\ \/ phase = "pack_failed"
       \/ (phase \in {"launch_gpui", "app_restart", "game_restart"} /\ progress = "close_queued")
    /\ phase' = "cancelled_exit"
    /\ UNCHANGED <<
        app, restart_kind, parent_wait, lock_held, live, prev, downloaded_flag,
        download_attempts, dl_caller, worker, progress, cancel,
        committing, had_live, saved_live, had_prev, displaced,
        rollback_attempted, install_failed, reported_success
       >>

\* 세션 준비 중 받은 닫기는 세션 결과보다 우선한다.

\* 새 앱이 세션 준비까지 마쳤으므로 옛 exe를 지운다(discard_previous).
LaunchGpuiOk ==
    /\ phase = "launch_gpui"
    /\ progress /= "close_queued"
    /\ phase' = "running"
    /\ app' \in (IF app.source THEN {app, [app EXCEPT !.old = "none"]} ELSE {app})
    /\ UNCHANGED <<
        restart_kind, parent_wait, lock_held, live, prev, downloaded_flag,
        download_attempts, dl_caller, worker, progress, cancel,
        committing, had_live, saved_live, had_prev, displaced,
        rollback_attempted, install_failed, reported_success
       >>

LaunchGpuiError ==
    /\ phase = "launch_gpui"
    /\ progress /= "close_queued"
    /\ phase' = "startup_error"
    /\ UNCHANGED <<
        app, restart_kind, parent_wait, lock_held, live, prev, downloaded_flag,
        download_attempts, dl_caller, worker, progress, cancel,
        committing, had_live, saved_live, had_prev, displaced,
        rollback_attempted, install_failed, reported_success
       >>

\* Valid terminal states stutter so TLC deadlock checking only flags stuck intermediate states
Finished == phase \in {"running", "handed_off", "game_switched", "already_running", "cancelled_exit", "startup_error"}
StartupDone ==
    /\ Finished
    /\ UNCHANGED vars

Next ==
    \/ StartCold
    \/ StartRestartSettings
    \/ StartRestartSwitch
    \/ ParentReused
    \/ ParentExited
    \/ ParentWaitTimeout
    \/ ParentWaitError
    \/ AcquireLockOk
    \/ AcquireLockBusy
    \/ AcquireLockError
    \/ SkipApp
    \/ DiscardOldApp
    \/ SwapAppOk
    \/ SwapAppFails
    \/ SkipStaged
    \/ CancelBeforeStaged
    \/ ApplyStaged
    \/ FinishStaged
    \/ EnsureBackupRestoreOk
    \/ EnsureBackupRestoreFail
    \/ EnsureKeepExistingNoDownload
    \/ EnsureManifestFailNoPack
    \/ BackupUnavailable
    \/ EnsureStartDownload
    \/ UserCancelProgress
    \/ CloseDuringCommit
    \/ JoinAfterClose
    \/ ProgressWindowClosesOnDone
    \/ DownloadAborted
    \/ DownloadFails
    \/ DownloadSucceeds
    \/ StageCancelled
    \/ StageFails
    \/ BeginCommit
    \/ ParkDamagedBackup
    \/ DisplaceLiveFails
    \/ DisplaceLiveOk
    \/ CommitSwapOk
    \/ CommitSwapFailsRollbackOk
    \/ CommitSwapFailsRollbackFails
    \/ JoinWorkerFromEnsure
    \/ JoinWorkerFromRepair
    \/ InstalledPackChanged
    \/ LoadPackOk
    \/ RepairFromBackupOk
    \/ RepairFromBackupFail
    \/ RepairStartDownload
    \/ RepairManifestFails
    \/ RepairBudgetExhausted
    \/ StartAppUpdate
    \/ CancelAppUpdate
    \/ AppUnpackFailed
    \/ AppBytesVerified
    \/ AppMarkerFailed
    \/ MarkAppStaged
    \/ AppUpdateReady
    \/ AppUpdateCancelled
    \/ AppUpdateFails
    \/ RestartIntoNewApp
    \/ RestartForGame
    \/ RetryPack
    \/ QueueClose
    \/ QuitStartup
    \/ LaunchGpuiOk
    \/ LaunchGpuiError
    \/ StartupDone

Spec == Init /\ [][Next]_vars

\* --- Safety Invariants ---

\* 1. Single-instance lock is never acquired during a restart before the parent process exits.
LockOnlyAfterParentExit ==
    lock_held => (parent_wait \in {"na", "exited"})

\* 2. Install failure or pre-commit cancel never leaves live missing with rollback unattempted
\*    when had_live was true (and on double-rename failure, backup remains on disk).
LiveRestoredOnFailedSwap ==
    (worker \in {"done_failed", "done_cancelled"} /\ had_live) =>
        (live = saved_live \/
            (live = "missing" /\ rollback_attempted /\
                IF had_prev THEN displaced = "in_scratch"
                ELSE displaced = "in_prev" /\ prev = saved_live))

StagedSwapKeepsBackup ==
    (dl_caller = "staged" /\ worker = "done_ok") =>
        (IF had_prev THEN prev /= "missing" ELSE prev = saved_live)

\* 기존 백업이 있으면 원본을 별도 임시 폴더로 옮기고 백업을 건드리지 않는다.
ExistingBackupSurvivesDisplacement ==
    [][(worker = "swapping" /\ worker' = "displaced" /\ prev \in {"valid", "damaged"})
       => (prev' = prev /\ displaced' = "in_scratch")]_vars

HealthyLiveBecomesBackup ==
    /\ [][(worker = "swapping" /\ live = "valid" /\ prev = "damaged"
           /\ worker' # "done_failed") =>
          (live' = live /\ prev' = "missing" /\ displaced' = "parked_bad")]_vars
    /\ [][(displaced = "parked_bad" /\ DisplaceLiveOk) =>
          (worker' = "promoted" /\ prev' = "valid" /\ displaced' = "in_prev")]_vars

DiskSwapOwnsCommit ==
    [][(ApplyStaged \/ EnsureBackupRestoreOk \/ RepairFromBackupOk
        \/ DisplaceLiveOk \/ ParkDamagedBackup \/ CommitSwapOk) => committing']_vars

NoDownloadOnBlockedPath ==
    (live = "blocked" \/ prev = "blocked") => (download_attempts = 0 /\ dl_caller = "none")

BlockedBackupPreserved ==
    [][(live = "blocked" \/ prev = "blocked") => prev' = prev]_vars

\* 3. At most one network install attempt is made per pack attempt.
AtMostOneDownloadAttempt ==
    download_attempts <= 1

\* 예약 팩을 적용한 뒤에는 네트워크 횟수가 0이어도 추가 설치를 시작하지 않는다.
NoRepairDownloadAfterUpdate ==
    [][(phase = "load_pack" /\ downloaded_flag) => dl_caller' /= "repair"]_vars

\* 예약 팩 적용이나 최초 설치가 성공하면 이번 시도의 복구 다운로드 기회를 소진한다.
SuccessfulInstallConsumesRepairBudget ==
    [][(phase = "dl_install" /\ worker = "done_ok" /\ phase' \in {"check_ensure", "load_pack"})
       => downloaded_flag']_vars

QueuedCloseWins ==
    [][progress = "close_queued" => phase' = "cancelled_exit"]_vars

\* 4. Failed installs never report installed-success.
NoSuccessAfterFailure ==
    reported_success => ~install_failed

\* 교체가 성공을 반환하는 순간 검증한 새 팩이 live에 있어야 한다.
SuccessfulSwapPublishesLive ==
    [][(worker /= "done_ok" /\ worker' = "done_ok") => live' = "valid"]_vars

\* 다운로드나 검증 중 닫기를 받으면 교체 전에 취소를 기록한다.
PreCommitCloseRecordsCancellation ==
    (worker \in {"downloading", "staging"} /\ progress = "closed") => cancel

\* 5. An accepted cancellation or failed install cannot report success.
NoSuccessAfterCancelOrFailure ==
    reported_success => (~cancel /\ ~install_failed)

\* 6. 앱 교체와 되돌리기가 모두 실패해도 지금 앱의 exe는 앱 소유 백업에 남는다.
CurrentAppNeverLost ==
    app.exe /= "current" => app.old = "current"

\* exe 자리가 비면 받아 둔 새 exe도 남긴다.
MissingExeKeepsStagedApp ==
    app.exe = "missing" => app.staged

\* 7. 교체에 실패한 실행은 앱을 다시 받지 않는다. 받으면 같은 실패로 재시작을 반복한다.
NoAppDownloadAfterFailedSwap ==
    app.swap_failed => phase \notin {"app_update", "app_restart", "handed_off"}

\* 8. 시작 창의 닫기를 받은 뒤에는 새 앱을 띄우지 않는다.
ClosedStartupNeverRestarts ==
    phase \in {"handed_off", "game_switched"} => (~cancel /\ progress /= "close_queued")

\* 9. 받는 중에 취소한 앱은 다음 시작 때 적용되지 않는다.
CancelledAppUpdateLeavesNoStage ==
    [][(phase = "app_update" /\ phase' = "cancelled_exit") => ~app'.staged]_vars

CancelledStageKeepsFiles ==
    [][CancelBeforeStaged =>
        (cancel' /\ ~committing' /\ UNCHANGED <<live, prev, app>>)]_vars

StagedBackupUntilReload ==
    [][(dl_caller = "staged" /\ worker = "done_ok" /\ phase' = "check_ensure") =>
        (prev' = prev /\ live' = live /\ downloaded_flag')]_vars

ParentWaitRespectsIdentity ==
    [][(phase = "wait_parent" /\ parent_wait = "reused") =>
        (phase' = "acquire_lock" /\ parent_wait' = "exited" /\ ~lock_held')]_vars

CommitIsSticky ==
    [][(committing /\ ~RetryPack) => committing']_vars

CloseWaitsForWorker ==
    [][(phase = "dl_install" /\ progress = "closing") =>
        /\ progress' = "closing" /\ committing' /\ ~cancel'
        /\ (phase' = "dl_install" \/
            (phase' = "cancelled_exit" /\ worker' = "idle" /\
             worker \in {"done_ok", "done_failed", "done_cancelled"}))]_vars

OlderAppLeavesExeIntact ==
    [][DiscardOldApp =>
        (~app'.staged /\ app'.source /\ app'.exe = app.exe /\ app'.old = app.old)]_vars

RetryStartsFresh ==
    [][RetryPack =>
        /\ ~committing' /\ ~cancel' /\ ~downloaded_flag' /\ download_attempts' = 0
        /\ progress' = "closed" /\ worker' = "idle"
        /\ UNCHANGED <<live, prev, app>>]_vars

GameSwitchSkipsPack ==
    phase \in {"game_restart", "game_switched"} =>
        (download_attempts = 0 /\ ~committing /\ worker = "idle" /\ dl_caller = "none")

BackupBeforeDownload ==
    [][(phase = "check_ensure" /\ live = "missing" /\ prev = "valid") =>
       ((phase' = "pack_failed" /\ prev' = prev) \/
        (phase' = "check_ensure" /\ live' = "valid" /\ prev' = "missing" /\ committing'))]_vars

PartialAppIsPrivate ==
    /\ (app.partial # "none" =>
            phase = "app_update" /\ app.source /\ app.exe = "current" /\ ~app.staged)
    /\ (phase = "app_update" => (app.staged <=> app.partial = "none"))
    /\ (phase = "app_restart" => app.staged /\ ~cancel)

MarkerRequiresVerification ==
    [][(phase = "app_update" /\ ~app.staged /\ app'.staged) =>
        app.partial = "verified" /\ app'.partial = "none" /\ phase' = "app_update"]_vars

AppStageStep ==
    AppUnpackFailed \/ AppBytesVerified \/ AppMarkerFailed \/ MarkAppStaged
    \/ AppUpdateReady \/ AppUpdateCancelled \/ AppUpdateFails
AppStageReturns ==
    WF_vars(AppStageStep /\ Next) =>
        /\ ((phase = "app_update") ~> (phase \in {"app_restart", "pack_failed", "cancelled_exit"}))
        /\ ((phase = "app_update" /\ cancel) ~> (phase = "cancelled_exit" /\ ~app.staged))

\* The user can stay at the failure screen indefinitely. Every individual attempt
\* returns to a choice or a terminal state if enabled internal work progresses.
AtRest == Finished \/ phase = "pack_failed"
AttemptProgress == WF_vars(Next) => (~AtRest ~> AtRest)
CloseProgress ==
    WF_vars(Next) => ((cancel \/ progress \in {"closing", "close_queued"}) ~> (phase = "cancelled_exit"))
====
