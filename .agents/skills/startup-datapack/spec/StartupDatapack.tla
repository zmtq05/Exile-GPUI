---- MODULE StartupDatapack ----
(*
 * Formal model of Exile-GPUI's startup, restart handoff, and datapack install/rollback lifecycle:
 *   Restart token handoff -> single-instance lock -> ensure datapack -> atomic swap & rollback
 *   -> progress window cancel vs commit race -> load/repair budget -> GPUI launch or startup error.
 *
 * Synced to HEAD 0689b05:
 *   - crates/app/src/restart.rs (RestartRequest, RESTART_ENV, may_check_single_instance)
 *   - crates/app/src/app/mod.rs:580-726 (run, downloaded budget, startup_error)
 *   - crates/app/src/app/startup.rs:298-364 (checks_pack_update, manages_pack, load_managed_pack)
 *   - crates/app/src/datapack_update.rs:121-281, 393-474 (Ensured, ensure, has_user_pack, repair,
 *       restore_loadable_backup, SignalDone, download_and_install)
 *   - crates/core/src/datapack/install.rs:69-136 (extract_and_install, check_cancel, had_live,
 *       had_previous, displaced, rollback, staging.keep)
 *   - crates/platform/src/progress.rs:27-218 (run_progress, pump, WM_TIMER, cancel/done)
 *)
EXTENDS Naturals

VARIABLES
    phase,                   \* Main thread startup phase
    restart_kind,            \* "none" | "settings" | "switch" (consumed after checks_pack_update)
    parent_wait,             \* "na" | "waiting" | "exited" | "timeout" | "error"
    lock_held,               \* Single-instance mutex Local\Exile-GPUI acquired
    live,                    \* "unseen" | "missing" | "valid" | "damaged"
    prev,                    \* "unseen" | "missing" | "valid" | "damaged"
    downloaded_flag,         \* app::run local `downloaded` (Ensured.downloaded)
    download_attempts,       \* Total download_and_install invocations in this startup
    dl_caller,               \* "none" | "ensure" | "repair"
    worker,                  \* Scoped datapack-install worker thread phase
    progress,                \* "closed" | "open" (Win32 progress window pump)
    cancel,                  \* Shared AtomicBool `cancel`
    cancelled_before_commit, \* TRUE if user clicked Cancel before fs::rename(staged, live)
    had_live,                \* install.rs:101 / ensure:138 had_live snapshot
    saved_live,              \* Pre-swap content of `live` ("missing" | "valid" | "damaged")
    had_prev,                \* install.rs:102 had_previous snapshot
    displaced,               \* "none" | "in_prev" | "in_staging"
    rollback_attempted,      \* TRUE if install.rs:117 attempted fs::rename(displaced, live)
    install_failed,          \* TRUE if download/stage/swap returned an error
    reported_success         \* TRUE if download_and_install returned Ok(()) (success notice)

vars == <<
    phase, restart_kind, parent_wait, lock_held, live, prev,
    downloaded_flag, download_attempts, dl_caller, worker, progress,
    cancel, cancelled_before_commit, had_live, saved_live, had_prev,
    displaced, rollback_attempted, install_failed, reported_success
>>

TypeOK ==
    /\ phase \in {
        "init", "wait_parent", "acquire_lock", "check_ensure",
        "dl_install", "load_pack", "launch_gpui",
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
    /\ cancelled_before_commit \in BOOLEAN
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
    /\ cancelled_before_commit = FALSE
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
        worker, progress, cancel, cancelled_before_commit, had_live, saved_live,
        had_prev, displaced, rollback_attempted, install_failed, reported_success
       >>

StartRestartSettings ==
    /\ phase = "init"
    /\ phase' = "wait_parent"
    /\ restart_kind' = "settings"
    /\ parent_wait' = "waiting"
    /\ UNCHANGED <<
        lock_held, live, prev, downloaded_flag, download_attempts, dl_caller,
        worker, progress, cancel, cancelled_before_commit, had_live, saved_live,
        had_prev, displaced, rollback_attempted, install_failed, reported_success
       >>

StartRestartSwitch ==
    /\ phase = "init"
    /\ phase' = "wait_parent"
    /\ restart_kind' = "switch"
    /\ parent_wait' = "waiting"
    /\ UNCHANGED <<
        lock_held, live, prev, downloaded_flag, download_attempts, dl_caller,
        worker, progress, cancel, cancelled_before_commit, had_live, saved_live,
        had_prev, displaced, rollback_attempted, install_failed, reported_success
       >>

ParentExited ==
    /\ phase = "wait_parent"
    /\ parent_wait = "waiting"
    /\ parent_wait' = "exited"
    /\ phase' = "acquire_lock"
    /\ UNCHANGED <<
        restart_kind, lock_held, live, prev, downloaded_flag, download_attempts,
        dl_caller, worker, progress, cancel, cancelled_before_commit, had_live,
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
        dl_caller, worker, progress, cancel, cancelled_before_commit, had_live,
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
        dl_caller, worker, progress, cancel, cancelled_before_commit, had_live,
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
        worker, progress, cancel, cancelled_before_commit, had_live, saved_live,
        had_prev, displaced, rollback_attempted, install_failed, reported_success
       >>

\* single_instance -> Ok(None) (ERROR_ALREADY_EXISTS) -> "이미 실행 중입니다"
AcquireLockBusy ==
    /\ phase = "acquire_lock"
    /\ phase' = "already_running"
    /\ UNCHANGED <<
        restart_kind, parent_wait, lock_held, live, prev, downloaded_flag,
        download_attempts, dl_caller, worker, progress, cancel,
        cancelled_before_commit, had_live, saved_live, had_prev, displaced,
        rollback_attempted, install_failed, reported_success
       >>

\* single_instance -> Err(_) -> PublicStartupError
AcquireLockError ==
    /\ phase = "acquire_lock"
    /\ phase' = "startup_error"
    /\ UNCHANGED <<
        restart_kind, parent_wait, lock_held, live, prev, downloaded_flag,
        download_attempts, dl_caller, worker, progress, cancel,
        cancelled_before_commit, had_live, saved_live, had_prev, displaced,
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
        cancelled_before_commit, had_live, saved_live, had_prev, displaced,
        rollback_attempted, install_failed, reported_success
       >>

\* restore_backup fails in has_user_pack (logged) and again in ensure -> LocalInstall PublicStartupError
EnsureBackupRestoreFail ==
    /\ phase = "check_ensure"
    /\ live = "missing"
    /\ prev = "valid"
    /\ phase' = "startup_error"
    /\ UNCHANGED <<
        restart_kind, parent_wait, lock_held, live, prev, downloaded_flag,
        download_attempts, dl_caller, worker, progress, cancel,
        cancelled_before_commit, had_live, saved_live, had_prev, displaced,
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
        cancelled_before_commit, had_live, saved_live, had_prev, displaced,
        rollback_attempted, install_failed, reported_success
       >>

\* Manifest matches live meta.json OR manifest fetch fails while a user pack exists (keep existing)
EnsureKeepExistingNoDownload ==
    /\ phase = "check_ensure"
    /\ restart_kind /= "settings"
    /\ live \in {"valid", "damaged"}
    /\ restart_kind' = "none"
    /\ phase' = "load_pack"
    /\ UNCHANGED <<
        parent_wait, lock_held, live, prev, downloaded_flag,
        download_attempts, dl_caller, worker, progress, cancel,
        cancelled_before_commit, had_live, saved_live, had_prev, displaced,
        rollback_attempted, install_failed, reported_success
       >>

\* First install (no live, no backup) and manifest fetch fails or needs newer app
EnsureManifestFailNoPack ==
    /\ phase = "check_ensure"
    /\ live = "missing"
    /\ prev = "missing"
    /\ restart_kind' = "none"
    /\ phase' = "startup_error"
    /\ UNCHANGED <<
        parent_wait, lock_held, live, prev, downloaded_flag,
        download_attempts, dl_caller, worker, progress, cancel,
        cancelled_before_commit, had_live, saved_live, had_prev, displaced,
        rollback_attempted, install_failed, reported_success
       >>

\* ensure enters download_and_install (first install OR remote meta_sha256 differs from live)
EnsureStartDownload ==
    /\ phase = "check_ensure"
    /\ ~(live = "missing" /\ prev = "valid")
    /\ (restart_kind /= "settings" \/ live = "missing")
    /\ download_attempts < 2
    /\ restart_kind' = "none"
    /\ phase' = "dl_install"
    /\ dl_caller' = "ensure"
    /\ download_attempts' = download_attempts + 1
    /\ worker' = "downloading"
    /\ progress' = "open"
    /\ cancel' = FALSE
    /\ cancelled_before_commit' = FALSE
    /\ had_live' = (live /= "missing")
    /\ saved_live' = live
    /\ had_prev' = (prev /= "missing")
    /\ displaced' = "none"
    /\ rollback_attempted' = FALSE
    /\ install_failed' = FALSE
    /\ reported_success' = FALSE
    /\ UNCHANGED <<parent_wait, lock_held, live, prev, downloaded_flag>>

\* --- Stage 3: Concurrent download_and_install + progress window + extract_and_install ---
\* (datapack_update.rs:426-474, install.rs:69-136, progress.rs:171-215)

\* User clicks Cancel button or closes progress window (progress.rs:182, 206).
\* Note: while progress = "open", GetMessageW can still deliver Cancel even if worker just finished
\* (before the 200ms WM_TIMER checks !done.load()).
UserCancelProgress ==
    /\ phase = "dl_install"
    /\ progress = "open"
    /\ progress' = "closed"
    /\ cancel' = TRUE
    /\ cancelled_before_commit' =
        (cancelled_before_commit \/ (worker \in {"downloading", "staging", "swapping", "displaced"}))
    /\ UNCHANGED <<
        phase, restart_kind, parent_wait, lock_held, live, prev,
        downloaded_flag, download_attempts, dl_caller, worker,
        had_live, saved_live, had_prev, displaced, rollback_attempted,
        install_failed, reported_success
       >>

\* Progress window 200ms WM_TIMER observes done == TRUE (SignalDone::drop) and exits pump
ProgressWindowClosesOnDone ==
    /\ phase = "dl_install"
    /\ progress = "open"
    /\ worker \in {"done_ok", "done_cancelled", "done_failed"}
    /\ progress' = "closed"
    /\ UNCHANGED <<
        phase, restart_kind, parent_wait, lock_held, live, prev,
        downloaded_flag, download_attempts, dl_caller, worker, cancel,
        cancelled_before_commit, had_live, saved_live, had_prev, displaced,
        rollback_attempted, install_failed, reported_success
       >>

\* Main thread called abort.abort() after show_progress returned with cancel == TRUE (datapack_update.rs:468)
DownloadAborted ==
    /\ phase = "dl_install"
    /\ worker = "downloading"
    /\ cancel
    /\ progress = "closed"
    /\ worker' = "done_cancelled"
    /\ UNCHANGED <<
        phase, restart_kind, parent_wait, lock_held, live, prev,
        downloaded_flag, download_attempts, dl_caller, progress, cancel,
        cancelled_before_commit, had_live, saved_live, had_prev, displaced,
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
        cancelled_before_commit, had_live, saved_live, had_prev, displaced,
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
        cancelled_before_commit, had_live, saved_live, had_prev, displaced,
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
        cancelled_before_commit, had_live, saved_live, had_prev, displaced,
        rollback_attempted, install_failed, reported_success
       >>

\* extract / meta hash / DataPack::load / verify_files fails before touching live
StageFails ==
    /\ phase = "dl_install"
    /\ worker = "staging"
    /\ worker' = "done_failed"
    /\ install_failed' = TRUE
    /\ UNCHANGED <<
        phase, restart_kind, parent_wait, lock_held, live, prev,
        downloaded_flag, download_attempts, dl_caller, progress, cancel,
        cancelled_before_commit, had_live, saved_live, had_prev, displaced,
        rollback_attempted, reported_success
       >>

\* Last cancel check at install.rs:97 passes (~cancel); worker enters swap critical section.
\* If had_live, next step is install.rs:110 rename(live, displaced); if ~had_live, install.rs:115 rename(staged, live).
StagePassesCancelCheck ==
    /\ phase = "dl_install"
    /\ worker = "staging"
    /\ ~cancel
    /\ worker' = IF had_live THEN "swapping" ELSE "displaced"
    /\ UNCHANGED <<
        phase, restart_kind, parent_wait, lock_held, live, prev,
        downloaded_flag, download_attempts, dl_caller, progress, cancel,
        cancelled_before_commit, had_live, saved_live, had_prev, displaced,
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
        cancelled_before_commit, had_live, saved_live, had_prev, displaced,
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
        download_attempts, dl_caller, progress, cancel, cancelled_before_commit,
        had_live, saved_live, had_prev, rollback_attempted, install_failed,
        reported_success
       >>

\* install.rs:115 fs::rename(&staged, &live) succeeds, removes .prev (L126), SignalDone drops (done=TRUE)
CommitSwapOk ==
    /\ phase = "dl_install"
    /\ worker = "displaced"
    /\ live' = "valid"
    /\ prev' = "missing"
    /\ displaced' = "none"
    /\ worker' = "done_ok"
    /\ UNCHANGED <<
        phase, restart_kind, parent_wait, lock_held, downloaded_flag,
        download_attempts, dl_caller, progress, cancel, cancelled_before_commit,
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
        download_attempts, dl_caller, progress, cancel, cancelled_before_commit,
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
        cancelled_before_commit, had_live, saved_live, had_prev, displaced,
        reported_success
       >>

\* Main thread joins worker after progress window closes (datapack_update.rs:470-472, 162-177).
\* Local stack variables of download_and_install/extract_and_install drop on return.
JoinWorkerFromEnsure ==
    /\ phase = "dl_install"
    /\ dl_caller = "ensure"
    /\ progress = "closed"
    /\ worker \in {"done_ok", "done_cancelled", "done_failed"}
    /\ dl_caller' = "none"
    /\ worker' = "idle"
    /\ cancel' = FALSE
    /\ had_live' = FALSE
    /\ saved_live' = "missing"
    /\ had_prev' = FALSE
    /\ displaced' = "none"
    /\ rollback_attempted' = FALSE
    /\ CASE worker = "done_ok" ->
            /\ downloaded_flag' = TRUE
            /\ reported_success' = TRUE
            /\ phase' = "load_pack"
         [] worker = "done_cancelled" ->
            /\ reported_success' = FALSE
            /\ IF had_live THEN
                 /\ downloaded_flag' = TRUE
                 /\ phase' = "load_pack"
               ELSE
                 /\ downloaded_flag' = FALSE
                 /\ phase' = "cancelled_exit"
         [] worker = "done_failed" ->
            /\ reported_success' = FALSE
            /\ IF had_live THEN
                 /\ downloaded_flag' = TRUE
                 /\ phase' = "load_pack"
               ELSE
                 /\ downloaded_flag' = FALSE
                 /\ phase' = "startup_error"
    /\ UNCHANGED <<
        restart_kind, parent_wait, lock_held, live, prev, download_attempts,
        progress, cancelled_before_commit, install_failed
       >>

\* Main thread joins worker from repair() (datapack_update.rs:235-252, startup.rs:343-352)
JoinWorkerFromRepair ==
    /\ phase = "dl_install"
    /\ dl_caller = "repair"
    /\ progress = "closed"
    /\ worker \in {"done_ok", "done_cancelled", "done_failed"}
    /\ dl_caller' = "none"
    /\ worker' = "idle"
    /\ cancel' = FALSE
    /\ had_live' = FALSE
    /\ saved_live' = "missing"
    /\ had_prev' = FALSE
    /\ displaced' = "none"
    /\ rollback_attempted' = FALSE
    /\ CASE worker = "done_ok" ->
            /\ reported_success' = TRUE
            /\ prev' = "missing"
            /\ phase' = IF live = "valid" THEN "launch_gpui" ELSE "startup_error"
         [] worker = "done_cancelled" ->
            /\ reported_success' = FALSE
            /\ UNCHANGED prev
            /\ phase' = "cancelled_exit"
         [] worker = "done_failed" ->
            /\ reported_success' = FALSE
            /\ UNCHANGED prev
            /\ phase' = "startup_error"
    /\ UNCHANGED <<
        restart_kind, parent_wait, lock_held, live, downloaded_flag,
        download_attempts, progress, cancelled_before_commit, install_failed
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
        cancelled_before_commit, had_live, saved_live, had_prev, displaced,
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
        cancelled_before_commit, had_live, saved_live, had_prev, displaced,
        rollback_attempted, install_failed, reported_success
       >>

\* restore_loadable_backup hit Io/Replace error; keeps backup, does not download (datapack_update.rs:230-233)
RepairFromBackupFail ==
    /\ phase = "load_pack"
    /\ live \in {"missing", "damaged"}
    /\ prev = "valid"
    /\ phase' = "startup_error"
    /\ UNCHANGED <<
        restart_kind, parent_wait, lock_held, live, prev, downloaded_flag,
        download_attempts, dl_caller, worker, progress, cancel,
        cancelled_before_commit, had_live, saved_live, had_prev, displaced,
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
    /\ cancelled_before_commit' = FALSE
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
    /\ phase' = "startup_error"
    /\ UNCHANGED <<
        restart_kind, parent_wait, lock_held, live, prev, downloaded_flag,
        download_attempts, dl_caller, worker, progress, cancel,
        cancelled_before_commit, had_live, saved_live, had_prev, displaced,
        rollback_attempted, install_failed, reported_success
       >>

\* No loadable backup and ensure already spent the download budget (downloaded_flag = TRUE)
RepairBudgetExhausted ==
    /\ phase = "load_pack"
    /\ live \in {"missing", "damaged"}
    /\ prev /= "valid"
    /\ downloaded_flag
    /\ phase' = "startup_error"
    /\ UNCHANGED <<
        restart_kind, parent_wait, lock_held, live, prev, downloaded_flag,
        download_attempts, dl_caller, worker, progress, cancel,
        cancelled_before_commit, had_live, saved_live, had_prev, displaced,
        rollback_attempted, install_failed, reported_success
       >>

\* --- Stage 5: GPUI runtime publish or startup_error (app/mod.rs:705-725) ---

LaunchGpuiOk ==
    /\ phase = "launch_gpui"
    /\ phase' = "running"
    /\ UNCHANGED <<
        restart_kind, parent_wait, lock_held, live, prev, downloaded_flag,
        download_attempts, dl_caller, worker, progress, cancel,
        cancelled_before_commit, had_live, saved_live, had_prev, displaced,
        rollback_attempted, install_failed, reported_success
       >>

LaunchGpuiError ==
    /\ phase = "launch_gpui"
    /\ phase' = "startup_error"
    /\ UNCHANGED <<
        restart_kind, parent_wait, lock_held, live, prev, downloaded_flag,
        download_attempts, dl_caller, worker, progress, cancel,
        cancelled_before_commit, had_live, saved_live, had_prev, displaced,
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
    \/ StagePassesCancelCheck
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

\* 3. At most one network download_and_install attempt is made per startup.
AtMostOneDownloadAttempt ==
    download_attempts <= 1

\* 4. Failed installs never report installed-success.
NoSuccessAfterFailure ==
    reported_success => ~install_failed

\* 5. Progress window / install never reports installed-success when install failed
\*    or was cancelled before commit (fs::rename(staged, live) at install.rs:115).
\*    NOTE: Real code at HEAD 0689b05 checks cancel last at install.rs:97 before directory_exists
\*    and rename(live, displaced) / rename(staged, live); TLC checks whether cancel can win that race.
NoSuccessAfterCancelOrFailure ==
    reported_success => (~cancelled_before_commit /\ ~install_failed)

====
