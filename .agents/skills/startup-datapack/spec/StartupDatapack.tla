---- MODULE StartupDatapack ----
(*
 * Formal model of Exile-GPUI's startup, restart handoff, and datapack install/rollback lifecycle:
 *   Restart token handoff -> single-instance lock -> ensure datapack -> atomic swap & rollback
 *   -> startup window cancel vs commit race -> load/repair budget -> main UI launch, or a failure
 *   screen that retries the whole pack stage or quits.
 *
 * Covered code:
 *   - crates/app/src/restart.rs (RestartRequest, RESTART_ENV, may_check_single_instance)
 *   - crates/app/src/app/mod.rs (run, launch, startup_error)
 *   - crates/app/src/app/pack_startup.rs (prepare, prepare_pack, spawn_prepare)
 *   - crates/app/src/app/startup.rs (load_managed_pack)
 *   - crates/app/src/datapack_update.rs (PackJob, has_user_pack, restore_loadable_backup)
 *   - crates/core/src/datapack/install.rs (extract_and_install, replace_live, begin_commit)
 *)
EXTENDS Naturals

CONSTANT AllowLateCancel

VARIABLES
    phase,                   \* Main thread startup phase
    restart_kind,            \* "none" | "settings" | "switch" (consumed once the pack stage starts)
    parent_wait,             \* "na" | "waiting" | "exited" | "timeout" | "error"
    lock_held,               \* Single-instance mutex Local\Exile-GPUI acquired
    live,                    \* "unseen" | "missing" | "valid" | "damaged"
    prev,                    \* "unseen" | "missing" | "valid" | "damaged"
    downloaded_flag,         \* prepare_pack local `update_attempted`
    download_attempts,       \* PackJob::install invocations in this attempt; Retry starts a new attempt
    dl_caller,               \* "none" | "ensure" (first_install) | "repair"
    worker,                  \* datapack-startup worker thread phase
    progress,                \* "closed" | "open" (startup window still offers Cancel)
    cancel,                  \* Progress window accepted cancellation
    committing,              \* Worker won the atomic transition into the disk swap
    had_live,                \* install.rs:101 / ensure:138 had_live snapshot
    saved_live,              \* Pre-swap content of `live` ("missing" | "valid" | "damaged")
    had_prev,                \* install.rs:102 had_previous snapshot
    displaced,               \* "none" | "in_prev" | "in_staging"
    rollback_attempted,      \* TRUE if install.rs:117 attempted fs::rename(displaced, live)
    install_failed,          \* TRUE if download/stage/swap returned an error
    reported_success         \* TRUE if PackJob::install returned Ok(()) (success notice)

vars == <<
    phase, restart_kind, parent_wait, lock_held, live, prev,
    downloaded_flag, download_attempts, dl_caller, worker, progress,
    cancel, committing, had_live, saved_live, had_prev,
    displaced, rollback_attempted, install_failed, reported_success
>>

TypeOK ==
    /\ phase \in {
        "init", "wait_parent", "acquire_lock", "check_ensure",
        "dl_install", "load_pack", "launch_gpui",
        "pack_failed",
        "running", "already_running", "cancelled_exit", "startup_error"
       }
    /\ restart_kind \in {"none", "settings", "switch"}
    /\ parent_wait \in {"na", "waiting", "exited", "timeout", "error"}
    /\ lock_held \in BOOLEAN
    /\ live \in {"unseen", "missing", "valid", "damaged"}
    /\ prev \in {"unseen", "missing", "valid", "damaged"}
    /\ downloaded_flag \in BOOLEAN
    /\ download_attempts \in 0..2
    /\ dl_caller \in {"none", "ensure", "repair"}
    /\ worker \in {
        "idle", "downloading", "staging", "swapping", "displaced",
        "done_ok", "done_cancelled", "done_failed"
       }
    /\ progress \in {"closed", "open"}
    /\ cancel \in BOOLEAN
    /\ committing \in BOOLEAN
    /\ had_live \in BOOLEAN
    /\ saved_live \in {"missing", "valid", "damaged"}
    /\ had_prev \in BOOLEAN
    /\ displaced \in {"none", "in_prev", "in_staging"}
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

\* --- Stage 1: Restart token handoff & single-instance lock (app/mod.rs:581-594, restart.rs:27-46) ---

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
    /\ \E l \in {"missing", "valid", "damaged"}, p \in {"missing", "valid"} :
        /\ live' = l
        /\ prev' = p
    /\ lock_held' = TRUE
    /\ phase' = "check_ensure"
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

\* --- Stage 2: has_user_pack + checks_pack_update + datapack_update::ensure ---
\* (app/mod.rs:628-646, startup.rs:298-304, datapack_update.rs:129-200)

\* has_user_pack / ensure calls restore_backup when live/meta.json is absent and .prev is loadable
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

\* restore_backup fails in has_user_pack (logged) and again in ensure -> LocalInstall PublicStartupError
EnsureBackupRestoreFail ==
    /\ phase = "check_ensure"
    /\ live = "missing"
    /\ prev = "valid"
    /\ phase' = "pack_failed"
    /\ UNCHANGED <<
        restart_kind, parent_wait, lock_held, live, prev, downloaded_flag,
        download_attempts, dl_caller, worker, progress, cancel,
        committing, had_live, saved_live, had_prev, displaced,
        rollback_attempted, install_failed, reported_success
       >>

\* Settings restart with an existing user pack skips ensure (checks_pack_update = FALSE)
EnsureSkipSettingsRestart ==
    /\ phase = "check_ensure"
    /\ restart_kind = "settings"
    /\ live \in {"valid", "damaged"}
    /\ restart_kind' = "none"
    /\ phase' = "load_pack"
    /\ UNCHANGED <<
        parent_wait, lock_held, live, prev, downloaded_flag,
        download_attempts, dl_caller, worker, progress, cancel,
        committing, had_live, saved_live, had_prev, displaced,
        rollback_attempted, install_failed, reported_success
       >>

\* A user pack exists, so startup goes straight to loading it
EnsureKeepExistingNoDownload ==
    /\ phase = "check_ensure"
    /\ restart_kind /= "settings"
    /\ live \in {"valid", "damaged"}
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
    /\ prev /= "valid"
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
    /\ prev /= "valid"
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

\* The worker sends PackEvent::Finished, after which Cancel has nothing to cancel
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

\* download_zip finishes before any abort takes effect -> downloaded.store(true) -> extract_and_install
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

\* check_cancel(cancel)? inside extract/verify_files/install.rs:97 observes cancel == TRUE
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

\* install.rs:110 fs::rename(&live, &displaced) fails (e.g., locked live pack); live & .prev untouched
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

\* install.rs:103-114 displaces live to .prev (if ~had_prev) or staging/replaced (if had_prev)
DisplaceLiveOk ==
    /\ phase = "dl_install"
    /\ worker = "swapping"
    /\ had_live
    /\ worker' = "displaced"
    /\ live' = "missing"
    /\ IF had_prev THEN
         /\ displaced' = "in_staging"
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

\* install.rs:115 fs::rename(&staged, &live) succeeds, removes .prev (L126)
CommitSwapOk ==
    /\ phase = "dl_install"
    /\ worker = "displaced"
    /\ live' = "valid"
    /\ prev' = "missing"
    /\ displaced' = "none"
    /\ worker' = "done_ok"
    /\ UNCHANGED <<
        phase, restart_kind, parent_wait, lock_held, downloaded_flag,
        download_attempts, dl_caller, progress, cancel, committing,
        had_live, saved_live, had_prev, rollback_attempted, install_failed,
        reported_success
       >>

\* install.rs:115 rename(&staged, &live) fails; if had_live, rollback rename(&displaced, &live) succeeds (L117)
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

\* install.rs:115 rename(&staged, &live) fails AND rollback rename(&displaced, &live) also fails (L117-122).
\* If had_prev, staging.keep() preserves staging/replaced; if ~had_prev, displaced IS .prev on disk.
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

\* Main thread joins worker after progress window closes (datapack_update.rs:470-472, 162-177).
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
            /\ IF had_live THEN
                 /\ downloaded_flag' = TRUE
                 /\ phase' = "load_pack"
               ELSE
                 /\ downloaded_flag' = FALSE
                 /\ phase' = "cancelled_exit"
         [] WorkerOutcome = "done_failed" ->
            /\ reported_success' = FALSE
            /\ IF had_live THEN
                 /\ downloaded_flag' = TRUE
                 /\ phase' = "load_pack"
               ELSE
                 /\ downloaded_flag' = FALSE
                 /\ phase' = "pack_failed"
    /\ UNCHANGED <<
        restart_kind, parent_wait, lock_held, live, prev, download_attempts,
        progress, cancel, committing, install_failed
       >>

\* Main thread joins worker from repair() (datapack_update.rs:235-252, startup.rs:343-352)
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
            /\ prev' = "missing"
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

\* --- Stage 4: load_managed_pack + datapack_update::repair (startup.rs:326-364, datapack_update.rs:211-281) ---

\* Live pack loads cleanly; drops any leftover .prev backup (startup.rs:354-362)
LoadPackOk ==
    /\ phase = "load_pack"
    /\ live = "valid"
    /\ prev' = "missing"
    /\ phase' = "launch_gpui"
    /\ UNCHANGED <<
        restart_kind, parent_wait, lock_held, live, downloaded_flag,
        download_attempts, dl_caller, worker, progress, cancel,
        committing, had_live, saved_live, had_prev, displaced,
        rollback_attempted, install_failed, reported_success
       >>

\* Live pack failed to load; repair restores a loadable .prev without network (datapack_update.rs:219-226)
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

\* restore_loadable_backup hit Io/Replace error; keeps backup, does not download (datapack_update.rs:230-233)
RepairFromBackupFail ==
    /\ phase = "load_pack"
    /\ live \in {"missing", "damaged"}
    /\ prev = "valid"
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
    /\ prev /= "valid"
    /\ ~downloaded_flag
    /\ download_attempts < 2
    /\ phase' = "dl_install"
    /\ dl_caller' = "repair"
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
    /\ UNCHANGED <<restart_kind, parent_wait, lock_held, live, prev, downloaded_flag>>

\* Repair manifest fetch fails before download_and_install
RepairManifestFails ==
    /\ phase = "load_pack"
    /\ live \in {"missing", "damaged"}
    /\ prev /= "valid"
    /\ ~downloaded_flag
    /\ phase' = "pack_failed"
    /\ UNCHANGED <<
        restart_kind, parent_wait, lock_held, live, prev, downloaded_flag,
        download_attempts, dl_caller, worker, progress, cancel,
        committing, had_live, saved_live, had_prev, displaced,
        rollback_attempted, install_failed, reported_success
       >>

\* No loadable backup and ensure already spent the download budget (downloaded_flag = TRUE)
RepairBudgetExhausted ==
    /\ phase = "load_pack"
    /\ live \in {"missing", "damaged"}
    /\ prev /= "valid"
    /\ downloaded_flag
    /\ phase' = "pack_failed"
    /\ UNCHANGED <<
        restart_kind, parent_wait, lock_held, live, prev, downloaded_flag,
        download_attempts, dl_caller, worker, progress, cancel,
        committing, had_live, saved_live, had_prev, displaced,
        rollback_attempted, install_failed, reported_success
       >>

\* --- Failure screen (pack_startup.rs prepare) ---

\* "다시 시도" reruns prepare_pack from scratch with a fresh UpdateControl and download budget
RetryPack ==
    /\ phase = "pack_failed"
    /\ phase' = "check_ensure"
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

QuitAfterPackFailure ==
    /\ phase = "pack_failed"
    /\ phase' = "cancelled_exit"
    /\ UNCHANGED <<
        restart_kind, parent_wait, lock_held, live, prev, downloaded_flag,
        download_attempts, dl_caller, worker, progress, cancel,
        committing, had_live, saved_live, had_prev, displaced,
        rollback_attempted, install_failed, reported_success
       >>

\* --- Stage 5: main UI launch or startup_error (app/mod.rs launch) ---

LaunchGpuiOk ==
    /\ phase = "launch_gpui"
    /\ phase' = "running"
    /\ UNCHANGED <<
        restart_kind, parent_wait, lock_held, live, prev, downloaded_flag,
        download_attempts, dl_caller, worker, progress, cancel,
        committing, had_live, saved_live, had_prev, displaced,
        rollback_attempted, install_failed, reported_success
       >>

LaunchGpuiError ==
    /\ phase = "launch_gpui"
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
    \/ EnsureBackupRestoreOk
    \/ EnsureBackupRestoreFail
    \/ EnsureSkipSettingsRestart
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
    \/ LoadPackOk
    \/ RepairFromBackupOk
    \/ RepairFromBackupFail
    \/ RepairStartDownload
    \/ RepairManifestFails
    \/ RepairBudgetExhausted
    \/ RetryPack
    \/ QuitAfterPackFailure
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
        (live /= "missing" \/ (rollback_attempted /\ (prev /= "missing" \/ displaced = "in_staging")))

\* 3. At most one network install attempt is made per pack attempt.
AtMostOneDownloadAttempt ==
    download_attempts <= 1

\* 4. Failed installs never report installed-success.
NoSuccessAfterFailure ==
    reported_success => ~install_failed

\* 5. An accepted cancellation or failed install cannot report success.
NoSuccessAfterCancelOrFailure ==
    reported_success => (~cancel /\ ~install_failed)

====
