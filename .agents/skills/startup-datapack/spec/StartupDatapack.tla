---- MODULE StartupDatapack ----
(*
 * Formal model of Exile-GPUI's startup, restart handoff, and datapack install/rollback lifecycle:
 *   Restart token handoff -> single-instance lock -> ensure datapack -> atomic swap & rollback
 *   -> startup window cancel vs commit race -> load/repair budget -> main UI launch, or a failure
 *   screen that retries the whole pack stage or quits.
 *
 * Covered code:
 *   - crates/app/src/restart.rs (RestartRequest, RESTART_ENV, may_check_single_instance)
 *   - crates/app/src/app/mod.rs (run, hold_instance, load_startup, startup_error)
 *   - crates/app/src/app/pack_startup.rs (prepare, prepare_pack, spawn_prepare)
 *   - crates/app/src/pack_loader.rs (PackJob::load_managed)
 *   - crates/app/src/datapack_update.rs (PackJob, has_user_pack, apply_staged)
 *   - crates/core/src/datapack/install.rs (extract_and_install, StagedPack::activate, restore_loadable_backup, replace_live, begin_commit)
 *)
EXTENDS Naturals

CONSTANT AllowLateCancel

VARIABLES
    phase,                   \* Main thread startup phase
    restart_kind,            \* "none" | "settings" | "switch" (consumed once the pack stage starts)
    parent_wait,             \* "na" | "waiting" | "exited" | "timeout" | "error"
    lock_held,               \* Single-instance mutex Local\Exile-GPUI acquired
    live,                    \* "blocked"는 읽을 수 없거나 다른 용도로 쓰는 관리 경로다.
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
    had_prev,                \* 교체 전 백업의 존재 여부
    displaced,               \* "none" | "in_prev" | "in_scratch"
    rollback_attempted,      \* 원래 폴더로 되돌리는 이름 변경을 시도했는지 여부
    install_failed,          \* TRUE if download/stage/swap returned an error
    reported_success         \* 설치 작업이 성공을 반환했다. 이후 팩 읽기와 UI 시작은 별개다.

vars == <<
    phase, restart_kind, parent_wait, lock_held, live, prev,
    downloaded_flag, download_attempts, dl_caller, worker, progress,
    cancel, committing, had_live, saved_live, had_prev,
    displaced, rollback_attempted, install_failed, reported_success
>>

TypeOK ==
    /\ phase \in {
        "init", "wait_parent", "acquire_lock", "check_staged", "check_ensure",
        "dl_install", "load_pack", "launch_gpui",
        "pack_failed",
        "running", "already_running", "cancelled_exit", "startup_error"
       }
    /\ restart_kind \in {"none", "settings", "switch"}
    /\ parent_wait \in {"na", "waiting", "exited", "timeout", "error"}
    /\ lock_held \in BOOLEAN
    /\ live \in {"unseen", "missing", "valid", "damaged", "blocked"}
    /\ prev \in {"unseen", "missing", "valid", "damaged", "blocked"}
    /\ downloaded_flag \in BOOLEAN
    /\ download_attempts \in 0..2
    /\ dl_caller \in {"none", "ensure", "repair", "staged"}
    /\ worker \in {
        "idle", "downloading", "staging", "swapping", "displaced",
        "done_ok", "done_cancelled", "done_failed"
       }
    /\ progress \in {"closed", "open", "close_queued"}
    /\ cancel \in BOOLEAN
    /\ committing \in BOOLEAN
    /\ had_live \in BOOLEAN
    /\ saved_live \in {"missing", "valid", "damaged"}
    /\ had_prev \in BOOLEAN
    /\ displaced \in {"none", "in_prev", "in_scratch"}
    /\ rollback_attempted \in BOOLEAN
    /\ install_failed \in BOOLEAN
    /\ reported_success \in BOOLEAN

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

\* --- Stage 1: Restart token handoff & single-instance lock (run, may_check_single_instance) ---

StartCold ==
    /\ phase = "init"
    /\ phase' = "acquire_lock"
    /\ restart_kind' = "none"
    /\ parent_wait' = "na"
    /\ UNCHANGED <<
        lock_held, live, prev, downloaded_flag, download_attempts, dl_caller,
        worker, progress, cancel, committing, had_live, saved_live,
        had_prev, displaced, rollback_attempted, install_failed, reported_success
       >>

StartRestartSettings ==
    /\ phase = "init"
    /\ phase' = "wait_parent"
    /\ restart_kind' = "settings"
    /\ parent_wait' = "waiting"
    /\ UNCHANGED <<
        lock_held, live, prev, downloaded_flag, download_attempts, dl_caller,
        worker, progress, cancel, committing, had_live, saved_live,
        had_prev, displaced, rollback_attempted, install_failed, reported_success
       >>

StartRestartSwitch ==
    /\ phase = "init"
    /\ phase' = "wait_parent"
    /\ restart_kind' = "switch"
    /\ parent_wait' = "waiting"
    /\ UNCHANGED <<
        lock_held, live, prev, downloaded_flag, download_attempts, dl_caller,
        worker, progress, cancel, committing, had_live, saved_live,
        had_prev, displaced, rollback_attempted, install_failed, reported_success
       >>

ParentExited ==
    /\ phase = "wait_parent"
    /\ parent_wait = "waiting"
    /\ parent_wait' = "exited"
    /\ phase' = "acquire_lock"
    /\ UNCHANGED <<
        restart_kind, lock_held, live, prev, downloaded_flag, download_attempts,
        dl_caller, worker, progress, cancel, committing, had_live,
        saved_live, had_prev, displaced, rollback_attempted, install_failed,
        reported_success
       >>

\* wait_process_exit -> Ok(false) -> may_check_single_instance -> Ok(false) -> "이미 실행 중입니다"
ParentWaitTimeout ==
    /\ phase = "wait_parent"
    /\ parent_wait = "waiting"
    /\ parent_wait' = "timeout"
    /\ phase' = "already_running"
    /\ UNCHANGED <<
        restart_kind, lock_held, live, prev, downloaded_flag, download_attempts,
        dl_caller, worker, progress, cancel, committing, had_live,
        saved_live, had_prev, displaced, rollback_attempted, install_failed,
        reported_success
       >>

\* wait_process_exit -> Err(_) -> may_check_single_instance -> Err(PublicStartupError)
ParentWaitError ==
    /\ phase = "wait_parent"
    /\ parent_wait = "waiting"
    /\ parent_wait' = "error"
    /\ phase' = "startup_error"
    /\ UNCHANGED <<
        restart_kind, lock_held, live, prev, downloaded_flag, download_attempts,
        dl_caller, worker, progress, cancel, committing, had_live,
        saved_live, had_prev, displaced, rollback_attempted, install_failed,
        reported_success
       >>

\* single_instance -> Ok(Some(guard)); observes initial managed user-folder disk state
AcquireLockOk ==
    /\ phase = "acquire_lock"
    /\ \E l \in {"missing", "valid", "damaged", "blocked"}, p \in {"missing", "valid", "damaged", "blocked"} :
        /\ live' = l
        /\ prev' = p
    /\ lock_held' = TRUE
    /\ phase' = "check_staged"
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
        restart_kind, parent_wait, lock_held, live, prev, downloaded_flag,
        download_attempts, dl_caller, worker, progress, cancel,
        committing, had_live, saved_live, had_prev, displaced,
        rollback_attempted, install_failed, reported_success
       >>

\* single_instance -> Err(_) -> PublicStartupError
AcquireLockError ==
    /\ phase = "acquire_lock"
    /\ phase' = "startup_error"
    /\ UNCHANGED <<
        restart_kind, parent_wait, lock_held, live, prev, downloaded_flag,
        download_attempts, dl_caller, worker, progress, cancel,
        committing, had_live, saved_live, had_prev, displaced,
        rollback_attempted, install_failed, reported_success
       >>

\* 예약 팩이 없거나 경로·내용 검증에 실패하면 현재 팩을 확인한다.
SkipStaged ==
    /\ phase = "check_staged"
    /\ phase' = "check_ensure"
    /\ UNCHANGED <<
        restart_kind, parent_wait, lock_held, live, prev, downloaded_flag,
        download_attempts, dl_caller, worker, progress, cancel, committing,
        had_live, saved_live, had_prev, displaced, rollback_attempted,
        install_failed, reported_success
       >>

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
    /\ UNCHANGED <<
        restart_kind, parent_wait, lock_held, live, prev, downloaded_flag,
        download_attempts, progress, cancel, committing, displaced,
        rollback_attempted, install_failed, reported_success
       >>

\* 실패하면 원래 팩으로 시작을 계속한다. 성공한 경우에는 새로 내려받지 않는다.
FinishStaged ==
    /\ phase = "dl_install"
    /\ dl_caller = "staged"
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
        restart_kind, parent_wait, lock_held, live, prev, download_attempts,
        progress, cancel, committing, reported_success
       >>

\* 사용 중인 팩에 메타데이터가 없을 때만 백업을 먼저 확인한다.
EnsureBackupRestoreOk ==
    /\ phase = "check_ensure"
    /\ live = "missing"
    /\ prev = "valid"
    /\ live' = "valid"
    /\ prev' = "missing"
    /\ UNCHANGED <<
        phase, restart_kind, parent_wait, lock_held, downloaded_flag,
        download_attempts, dl_caller, worker, progress, cancel,
        committing, had_live, saved_live, had_prev, displaced,
        rollback_attempted, install_failed, reported_success
       >>

\* 사용할 수 없는 경로나 실패한 백업 복구는 설치를 시작하기 전에 보고한다.
EnsureBackupRestoreFail ==
    /\ phase = "check_ensure"
    /\ (live = "blocked" \/ (live = "missing" /\ prev \in {"valid", "blocked"}))
    /\ phase' = "pack_failed"
    /\ UNCHANGED <<
        restart_kind, parent_wait, lock_held, live, prev, downloaded_flag,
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
        parent_wait, lock_held, live, prev, downloaded_flag,
        download_attempts, dl_caller, worker, progress, cancel,
        committing, had_live, saved_live, had_prev, displaced,
        rollback_attempted, install_failed, reported_success
       >>

\* First install (no live, no loadable backup) and manifest fetch fails or needs newer app
EnsureManifestFailNoPack ==
    /\ phase = "check_ensure"
    /\ live = "missing"
    /\ prev \in {"missing", "damaged"}
    /\ restart_kind' = "none"
    /\ phase' = "pack_failed"
    /\ UNCHANGED <<
        parent_wait, lock_held, live, prev, downloaded_flag,
        download_attempts, dl_caller, worker, progress, cancel,
        committing, had_live, saved_live, had_prev, displaced,
        rollback_attempted, install_failed, reported_success
       >>

\* first_install downloads. An existing pack is never replaced here; updates are staged in the background.
EnsureStartDownload ==
    /\ phase = "check_ensure"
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
    /\ committing' = FALSE
    /\ had_live' = (live /= "missing")
    /\ saved_live' = live
    /\ had_prev' = (prev /= "missing")
    /\ displaced' = "none"
    /\ rollback_attempted' = FALSE
    /\ install_failed' = FALSE
    /\ reported_success' = FALSE
    /\ UNCHANGED <<parent_wait, lock_held, live, prev, downloaded_flag>>

\* --- Stage 3: install worker thread racing the startup window ---

\* A Cancel click or window close must win the atomic transition (UpdateControl::cancel).
UserCancelProgress ==
    /\ phase = "dl_install"
    /\ progress = "open"
    /\ progress' = "closed"
    /\ cancel' = TRUE
    /\ (~committing \/ AllowLateCancel)
    /\ UNCHANGED <<
        phase, restart_kind, parent_wait, lock_held, live, prev,
        downloaded_flag, download_attempts, dl_caller, worker,
        committing, had_live, saved_live, had_prev, displaced, rollback_attempted,
        install_failed, reported_success
       >>

\* 설치 결과를 확정하면 이후의 창 닫기는 설치를 되돌리지 않고 시작만 중단한다.
ProgressWindowClosesOnDone ==
    /\ phase = "dl_install"
    /\ progress = "open"
    /\ worker \in {"done_ok", "done_cancelled", "done_failed"}
    /\ progress' = "closed"
    /\ UNCHANGED <<
        phase, restart_kind, parent_wait, lock_held, live, prev,
        downloaded_flag, download_attempts, dl_caller, worker, cancel,
        committing, had_live, saved_live, had_prev, displaced,
        rollback_attempted, install_failed, reported_success
       >>

\* UpdateControl::cancel aborts the pending request
DownloadAborted ==
    /\ phase = "dl_install"
    /\ worker = "downloading"
    /\ cancel
    /\ progress = "closed"
    /\ worker' = "done_cancelled"
    /\ UNCHANGED <<
        phase, restart_kind, parent_wait, lock_held, live, prev,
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
        phase, restart_kind, parent_wait, lock_held, live, prev,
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
        phase, restart_kind, parent_wait, lock_held, live, prev,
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
        phase, restart_kind, parent_wait, lock_held, live, prev,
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
        phase, restart_kind, parent_wait, lock_held, live, prev,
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
        phase, restart_kind, parent_wait, lock_held, live, prev,
        downloaded_flag, download_attempts, dl_caller, progress, cancel,
        had_live, saved_live, had_prev, displaced,
        rollback_attempted, install_failed, reported_success
       >>

\* 사용 중인 폴더의 이동에 실패하면 두 경로를 그대로 둔다.
DisplaceLiveFails ==
    /\ phase = "dl_install"
    /\ worker = "swapping"
    /\ had_live
    /\ worker' = "done_failed"
    /\ install_failed' = TRUE
    /\ UNCHANGED <<
        phase, restart_kind, parent_wait, lock_held, live, prev,
        downloaded_flag, download_attempts, dl_caller, progress, cancel,
        committing, had_live, saved_live, had_prev, displaced,
        rollback_attempted, reported_success
       >>

\* 백업이 있으면 원본을 별도 임시 폴더로 옮긴다.
DisplaceLiveOk ==
    /\ phase = "dl_install"
    /\ worker = "swapping"
    /\ had_live
    /\ worker' = "displaced"
    /\ live' = "missing"
    /\ IF had_prev THEN
         /\ displaced' = "in_scratch"
         /\ UNCHANGED prev
       ELSE
         /\ displaced' = "in_prev"
         /\ prev' = saved_live
    /\ UNCHANGED <<
        phase, restart_kind, parent_wait, lock_held, downloaded_flag,
        download_attempts, dl_caller, progress, cancel, committing,
        had_live, saved_live, had_prev, rollback_attempted, install_failed,
        reported_success
       >>

\* 예약 팩을 적용할 때는 다시 읽기에 성공할 때까지 백업을 보관한다.
CommitSwapOk ==
    /\ phase = "dl_install"
    /\ worker = "displaced"
    /\ live' = "valid"
    /\ prev' \in (IF dl_caller = "staged" THEN {prev} ELSE {prev, "missing"})
    /\ displaced' = "none"
    /\ worker' = "done_ok"
    /\ UNCHANGED <<
        phase, restart_kind, parent_wait, lock_held, downloaded_flag,
        download_attempts, dl_caller, progress, cancel, committing,
        had_live, saved_live, had_prev, rollback_attempted, install_failed,
        reported_success
       >>

\* 새 팩 이동이 실패해도 원본을 제자리로 돌려놓는다.
CommitSwapFailsRollbackOk ==
    /\ phase = "dl_install"
    /\ worker = "displaced"
    /\ worker' = "done_failed"
    /\ install_failed' = TRUE
    /\ IF had_live THEN
         /\ live' = saved_live
         /\ rollback_attempted' = TRUE
         /\ displaced' = "none"
         /\ prev' = IF had_prev THEN prev ELSE "missing"
       ELSE
         UNCHANGED <<live, prev, displaced, rollback_attempted>>
    /\ UNCHANGED <<
        phase, restart_kind, parent_wait, lock_held, downloaded_flag,
        download_attempts, dl_caller, progress, cancel, committing,
        had_live, saved_live, had_prev, reported_success
       >>

\* 원복에도 실패하면 원본을 옮긴 경로가 남아야 한다.
CommitSwapFailsRollbackFails ==
    /\ phase = "dl_install"
    /\ worker = "displaced"
    /\ had_live
    /\ worker' = "done_failed"
    /\ install_failed' = TRUE
    /\ rollback_attempted' = TRUE
    /\ UNCHANGED <<
        phase, restart_kind, parent_wait, lock_held, live, prev,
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
        restart_kind, parent_wait, lock_held, live, prev, download_attempts,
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
        restart_kind, parent_wait, lock_held, live, downloaded_flag,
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
        phase, restart_kind, parent_wait, lock_held, prev, downloaded_flag,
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
        restart_kind, parent_wait, lock_held, live, downloaded_flag,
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
    /\ UNCHANGED <<
        restart_kind, parent_wait, lock_held, downloaded_flag,
        download_attempts, dl_caller, worker, progress, cancel,
        committing, had_live, saved_live, had_prev, displaced,
        rollback_attempted, install_failed, reported_success
       >>

\* restore_loadable_backup hit Io/Replace error; keeps backup, does not download
RepairFromBackupFail ==
    /\ phase = "load_pack"
    /\ live \in {"missing", "damaged"}
    /\ prev \in {"valid", "blocked"}
    /\ phase' = "pack_failed"
    /\ UNCHANGED <<
        restart_kind, parent_wait, lock_held, live, prev, downloaded_flag,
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
    /\ committing' = FALSE
    /\ had_live' = (live /= "missing")
    /\ saved_live' = live
    /\ had_prev' = (prev /= "missing")
    /\ displaced' = "none"
    /\ rollback_attempted' = FALSE
    /\ install_failed' = FALSE
    /\ reported_success' = FALSE
    /\ UNCHANGED <<restart_kind, parent_wait, lock_held, live, prev>>

\* Repair manifest fetch fails before PackJob::install
RepairManifestFails ==
    /\ phase = "load_pack"
    /\ live \in {"missing", "damaged"}
    /\ prev \in {"missing", "damaged"}
    /\ ~downloaded_flag
    /\ downloaded_flag' = TRUE
    /\ phase' = "pack_failed"
    /\ UNCHANGED <<
        restart_kind, parent_wait, lock_held, live, prev,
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
        restart_kind, parent_wait, lock_held, live, prev, downloaded_flag,
        download_attempts, dl_caller, worker, progress, cancel,
        committing, had_live, saved_live, had_prev, displaced,
        rollback_attempted, install_failed, reported_success
       >>

\* --- Failure screen (pack_startup.rs prepare) ---

\* 실패 화면의 재시도, 또는 팩·세션 준비 결과와 같은 차례에 닫기가 대기한다.
QueueClose ==
    /\ phase \in {"pack_failed", "launch_gpui"}
    /\ progress = "closed"
    /\ progress' = "close_queued"
    /\ UNCHANGED <<
        phase, restart_kind, parent_wait, lock_held, live, prev,
        downloaded_flag, download_attempts, dl_caller, worker, cancel,
        committing, had_live, saved_live, had_prev, displaced,
        rollback_attempted, install_failed, reported_success
       >>

\* 다시 시도하면 새 취소 핸들과 다운로드 기회로 예약 팩부터 다시 확인한다.
RetryPack ==
    /\ phase = "pack_failed"
    /\ progress /= "close_queued"
    /\ phase' = "check_staged"
    /\ downloaded_flag' = FALSE
    /\ download_attempts' = 0
    /\ cancel' = FALSE
    /\ committing' = FALSE
    /\ install_failed' = FALSE
    /\ reported_success' = FALSE
    /\ UNCHANGED <<
        restart_kind, parent_wait, lock_held, live, prev, dl_caller, worker,
        progress, had_live, saved_live, had_prev, displaced, rollback_attempted
       >>

QuitStartup ==
    /\ \/ phase = "pack_failed"
       \/ (phase = "launch_gpui" /\ progress = "close_queued")
    /\ phase' = "cancelled_exit"
    /\ UNCHANGED <<
        restart_kind, parent_wait, lock_held, live, prev, downloaded_flag,
        download_attempts, dl_caller, worker, progress, cancel,
        committing, had_live, saved_live, had_prev, displaced,
        rollback_attempted, install_failed, reported_success
       >>

\* 세션 준비 중 받은 닫기는 세션 결과보다 우선한다.

LaunchGpuiOk ==
    /\ phase = "launch_gpui"
    /\ progress /= "close_queued"
    /\ phase' = "running"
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
        restart_kind, parent_wait, lock_held, live, prev, downloaded_flag,
        download_attempts, dl_caller, worker, progress, cancel,
        committing, had_live, saved_live, had_prev, displaced,
        rollback_attempted, install_failed, reported_success
       >>

\* Valid terminal states stutter so TLC deadlock checking only flags stuck intermediate states
StartupDone ==
    /\ phase \in {"running", "already_running", "cancelled_exit", "startup_error"}
    /\ UNCHANGED vars

Next ==
    \/ StartCold
    \/ StartRestartSettings
    \/ StartRestartSwitch
    \/ ParentExited
    \/ ParentWaitTimeout
    \/ ParentWaitError
    \/ AcquireLockOk
    \/ AcquireLockBusy
    \/ AcquireLockError
    \/ SkipStaged
    \/ ApplyStaged
    \/ FinishStaged
    \/ EnsureBackupRestoreOk
    \/ EnsureBackupRestoreFail
    \/ EnsureKeepExistingNoDownload
    \/ EnsureManifestFailNoPack
    \/ EnsureStartDownload
    \/ UserCancelProgress
    \/ ProgressWindowClosesOnDone
    \/ DownloadAborted
    \/ DownloadFails
    \/ DownloadSucceeds
    \/ StageCancelled
    \/ StageFails
    \/ BeginCommit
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

====
