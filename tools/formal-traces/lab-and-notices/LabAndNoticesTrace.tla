---- MODULE LabAndNoticesTrace ----
EXTENDS LabAndNotices, RustEvents

TraceInit ==
    /\ Init /\ BeginTrace
    /\ IF RustEvent.op = "RebuildTracker" THEN lab.run /\ lab.assets = "old pair" ELSE copy.guide

\* Tracker::start may replay a prior area and name. A reset call also
\* combines the digest check, backup and metadata update under one lock.
Environment(e) ==
    CASE e.op = "RebuildTracker" -> e.arg /\ (GenerateRoom \/ EnterRoom)
      [] e.op = "ResetCopy" ->
            /\ e.arg \in {"match", "rollback", "conflict"}
            /\ \/ RetryCopy
               \/ CheckCopy /\ copy'.digest = "match"
               \/ e.arg # "conflict" /\ BackupCopy
      [] OTHER -> FALSE

RoomView(s) == <<s.current, 1 \in s.visits, s.entered /\ s.tracker # "none">>

ResetView(s) ==
    <<s.metadataRemoved, ~s.backup /\ s.digest # "unreadable",
      s.backup \/ s.resetError = "conflict", s.metadataRemoved>>

Observe(e) ==
    CASE e.op = "RebuildTracker" ->
            /\ lab.generated = e.arg /\ lab.entered = e.arg
            /\ RebuildTracker /\ e.after = RoomView(lab')
      [] e.op = "ResetLocation" -> ResetLocation /\ lab'.pathChanged = e.arg /\ e.after = RoomView(lab')
      [] e.op = "GenerateRoom" -> GenerateRoom /\ e.after = RoomView(lab')
      [] e.op = "EnterRoom" -> EnterRoom /\ e.after = RoomView(lab')
      [] e.op = "IgnoreName" -> IgnoreName /\ e.after = RoomView(lab')
      [] e.op = "ScanGuide" -> ScanGuide /\ e.arg = copy'.scan /\ e.after = copy'.resolution
      [] e.op = "ResetCopy" ->
            /\ CASE e.arg = "match" -> RemoveMetadata
                 [] e.arg = "rollback" -> RollbackCopy /\ copy'.resetError = "restored"
                 [] e.arg = "conflict" -> BackupConflict
                 [] e.arg \in {"changed", "unreadable"} -> CheckCopy /\ copy'.digest = e.arg
                 [] OTHER -> FALSE
            /\ e.after = ResetView(copy')
      [] OTHER -> FALSE

TraceNext ==
    \/ /\ AdvanceTrace /\ Observe(RustEvent) /\ Next
    \/ /\ traceIndex <= Len(Cases[traceName])
       /\ Environment(RustEvent) /\ Next /\ UNCHANGED <<traceName, traceIndex>>
    \/ /\ EndTrace /\ UNCHANGED vars
====
