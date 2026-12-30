---- MODULE StartupDatapackTrace ----
EXTENDS StartupDatapack, RustEvents

\* Only the cold-start path is used. Read initial disk observations at lock acquisition.
Environment(e) ==
    CASE phase = "init" -> StartCold
      [] phase = "check_app" -> SkipApp
      [] phase = "check_staged" /\ e.op # "CancelActivation" ->
           IF e.op = "Activate" THEN ApplyStaged ELSE SkipStaged
      [] phase = "check_ensure" /\ e.op = "Restore" -> EnsureKeepExistingNoDownload
      [] phase = "check_ensure" -> BackupUnavailable
      [] phase = "check_manifest" /\ e.op # "BeginApp" -> EnsureStartDownload
      [] phase = "pack_failed" -> RetryPack /\ phase' = "check_staged"  \* fixture keeps Game::Poe1
      [] worker = "downloading" -> DownloadSucceeds
      [] worker = "staging" /\ e.op = "Install" /\ ~cancel -> BeginCommit
      [] worker = "swapping" -> ParkDamagedBackup \/ DisplaceLiveOk
      [] worker = "done_failed" -> ProgressWindowClosesOnDone \/ JoinWorkerFromEnsure
      [] OTHER -> FALSE

AppDisk(a) ==
    LET staging == a.partial \in {"writing", "verified", "incomplete"}
    IN <<a.exe, staging \/ a.staged, staging,
         a.partial \in {"verified", "incomplete"} \/ a.staged,
         CASE a.partial = "incomplete" -> 2
           [] a.partial = "verified" \/ a.staged -> 3
           [] OTHER -> 0,
         a.staged, FALSE>>

Observe(e) ==
    CASE e.op = "Inspect" ->
           /\ AcquireLockOk /\ app'.source /\ app'.old = "none"
           /\ e.after = <<live', prev', app'.staged>>
      [] e.op \in {"SwapApp", "DiscardOldApp"} ->
           /\ IF e.op = "DiscardOldApp" THEN DiscardOldApp
              ELSE IF e.arg THEN SwapAppOk ELSE SwapAppFails
           /\ e.after = <<app'.exe, app'.old = "current", app'.exe = "new", app'.staged>>
      [] e.op = "BeginApp" ->
           /\ StartAppUpdate /\ e.after = AppDisk(app')
      [] e.op = "UnpackApp" ->
           /\ (IF e.arg THEN AppBytesVerified ELSE AppUnpackFailed)
           /\ e.after = <<app'.partial = "verified", AppDisk(app')>>
      [] e.op = "FinishApp" ->
           /\ (IF e.arg THEN MarkAppStaged ELSE AppMarkerFailed)
           /\ e.after = <<app'.staged, AppDisk(app')>>
      [] e.op = "CancelApp" ->
           /\ CancelAppUpdate /\ e.after = <<cancel' # cancel, cancel', committing'>>
      [] e.op = "DiscardApp" ->
           /\ AppUpdateCancelled /\ e.after = AppDisk(app')
      [] e.op = "FailedApp" ->
           /\ AppUpdateFails /\ e.after = AppDisk(app')
      [] e.op = "AppReady" ->
           /\ AppUpdateReady /\ e.after = <<cancel', AppDisk(app')>>
      [] e.op = "Activate" ->
           /\ CommitSwapOk
           /\ e.after = <<worker' = "done_ok", committing', live', prev',
                          IF displaced = "in_prev" THEN "live" ELSE "backup">>
      [] e.op = "CancelActivation" ->
           /\ CancelBeforeStaged
           /\ e.after = <<cancel' # cancel, cancel', committing', live', prev'>>
      [] e.op = "CloseDuringCommit" ->
           /\ CloseDuringCommit
           /\ e.after = <<cancel' # cancel, cancel', committing'>>
      [] e.op = "Restore" ->
           /\ (EnsureBackupRestoreOk \/ RepairFromBackupOk \/ BackupUnavailable)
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
    \/ /\ AdvanceTrace /\ Observe(RustEvent)
    \/ /\ traceIndex <= Len(Cases[traceName])
       /\ Environment(RustEvent) /\ UNCHANGED <<traceName, traceIndex>>
    \/ /\ EndTrace /\ UNCHANGED vars

ModelStepAllowed == [][Next]_<<vars, traceName, traceIndex>>
ObservationIsChecked == [][CheckedAdvance(Observe)]_<<traceName, traceIndex>>
ReplayCompletes == WF_<<vars, traceName, traceIndex>>(TraceNext) => <>TraceDone
====
