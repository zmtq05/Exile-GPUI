---- MODULE StartupDatapackTrace ----
EXTENDS StartupDatapack, RustEvents

\* Only the cold-start path is used. Read initial disk observations at lock acquisition.
Environment(e) ==
    CASE phase = "init" -> StartCold
      [] phase = "check_app" -> SkipApp
      [] phase = "check_staged" -> IF e.op = "Activate" THEN ApplyStaged ELSE SkipStaged
      [] phase = "check_ensure" /\ e.op # "Restore" -> EnsureStartDownload
      [] phase = "pack_failed" -> RetryPack
      [] worker = "downloading" -> DownloadSucceeds
      [] worker = "staging" /\ e.op = "Install" /\ ~cancel -> BeginCommit
      [] worker = "swapping" -> ParkDamagedBackup \/ DisplaceLiveOk
      [] worker = "done_failed" -> ProgressWindowClosesOnDone \/ JoinWorkerFromEnsure
      [] OTHER -> FALSE

Observe(e) ==
    CASE e.op = "Inspect" ->
           /\ AcquireLockOk /\ app'.source /\ app'.old = "none"
           /\ e.after = <<live', prev', app'.staged>>
      [] e.op = "SwapApp" ->
           /\ IF e.arg THEN SwapAppOk ELSE SwapAppFails
           /\ e.after = <<app'.exe, app'.old = "current", app'.exe = "new", app'.staged>>
      [] e.op = "Activate" ->
           /\ CommitSwapOk
           /\ e.after = <<worker' = "done_ok", committing', live', prev',
                          IF displaced = "in_prev" THEN "live" ELSE "backup">>
      [] e.op = "Restore" ->
           /\ EnsureBackupRestoreOk
           /\ e.after = <<live' = "valid", committing', live', prev'>>
      [] e.op = "Cancel" ->
           /\ worker = "staging" /\ UserCancelProgress
           /\ e.after = <<cancel' # cancel, cancel', committing'>>
      [] e.op = "ArchiveError" ->
           /\ StageFails /\ e.after = <<install_failed', committing', live'>>
      [] e.op = "Install" ->
           /\ IF e.arg THEN StageCancelled ELSE CommitSwapOk
           /\ e.after = <<IF worker' = "done_ok" THEN "installed" ELSE "cancelled",
                          committing', cancel', live'>>
      [] OTHER -> FALSE

TraceInit == Init /\ BeginTrace
TraceNext ==
    \/ /\ AdvanceTrace /\ Observe(RustEvent) /\ Next
    \/ /\ traceIndex <= Len(Cases[traceName])
       /\ Environment(RustEvent) /\ Next /\ UNCHANGED <<traceName, traceIndex>>
    \/ /\ EndTrace /\ UNCHANGED vars
====
