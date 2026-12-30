---- MODULE LabAndNoticesTrace ----
EXTENDS LabAndNotices, RustEvents

TraceInit ==
    /\ Init /\ BeginTrace
    /\ CASE RustEvent.op = "RebuildTracker" -> lab.run /\ lab.assets = "old pair"
          [] RustEvent.op = "StartTrial" -> r.phase = "start"
          [] RustEvent.op = "StartPrice" -> copy.price
          [] RustEvent.op = "InspectBroken" -> b.phase = "start"
          [] OTHER -> copy.guide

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

RouteView(s) ==
    <<s.selected, <<1 \in s.marks, 2 \in s.marks, 3 \in s.marks, 4 \in s.marks>>,
      s.phase \in {"found", "placed", "backtrack"}>>

ResetView(s) ==
    <<s.metadataRemoved, ~s.backup /\ s.digest # "unreadable",
      s.backup \/ s.resetError = "conflict", s.metadataRemoved>>

Acts(set) == <<1 \in set, 2 \in set>>
BatchDisk(s) == <<Acts(s.files), Acts(s.metadata), Acts(s.backups)>>
Diagnostics(s) ==
    <<BrokenActs(s) = {} /\ s.kind # "conflict", s.kind = "conflict", Acts(BrokenActs(s))>>

Observe(e) ==
    CASE e.op = "RebuildTracker" ->
            /\ lab.generated = e.arg /\ lab.entered = e.arg
            /\ RebuildTracker /\ e.after = RoomView(lab')
      [] e.op = "ResetLocation" -> ResetLocation /\ lab'.pathChanged = e.arg /\ e.after = RoomView(lab')
      [] e.op = "GenerateRoom" -> GenerateRoom /\ e.after = RoomView(lab')
      [] e.op = "EnterRoom" -> EnterRoom /\ e.after = RoomView(lab')
      [] e.op = "IgnoreName" -> IgnoreName /\ e.after = RoomView(lab')
      [] e.op = "StartTrial" ->
            /\ StartTrial({e.arg[i] : i \in DOMAIN e.arg}) /\ e.after = RouteView(r')
      [] e.op = "LostRoom" -> LostRoom /\ e.after = RouteView(r')
      [] e.op = "FindRoom" -> FindRoom /\ e.after = RouteView(r')
      [] e.op = "PlaceRoom" -> PlaceRoom(e.arg) /\ e.after = <<r'.placed, RouteView(r')>>
      [] e.op = "Backtrack" -> Backtrack /\ e.after = RouteView(r')
      [] e.op = "EnterPlaza" -> EnterPlaza /\ e.after = RouteView(r')
      [] e.op = "StartPrice" ->
            /\ StartPrice /\ copy'.current = e.arg /\ ~copy'.fetching
            /\ e.after = (copy'.current = 0)
      [] e.op = "CancelPrice" -> CancelPrice /\ e.after = (copy'.current = 0)
      [] e.op = "PriceReply" ->
            /\ PriceReply(e.arg, "prices", TRUE)
            /\ e.after = <<copy'.cached = e.arg, copy'.current = 0>>
      [] e.op = "KeepCopy" ->
            /\ KeepCopy(e.arg)
            /\ e.after = <<copy'.kept = "saved", copy'.stale, copy'.backup, copy'.metadataRemoved>>
      [] e.op \in {"InspectBroken", "ReviewBroken", "RecheckBatch"} ->
            /\ CASE e.op = "InspectBroken" -> InspectBroken(e.arg)
                 [] e.op = "ReviewBroken" -> ReviewBroken(e.arg)
                 [] OTHER -> RecheckBatch
            /\ e.after = <<Diagnostics(b'), BatchDisk(b')>>
      [] e.op = "ResetAct" ->
            /\ ResetAct(e.arg[1], e.arg[2])
            /\ e.after = <<e.arg[1] \in b'.backups, BatchDisk(b')>>
      [] e.op = "DismissBroken" ->
            /\ DismissBroken /\ e.after = BatchDisk(b')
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
    \/ /\ AdvanceTrace /\ Observe(RustEvent)
    \/ /\ traceIndex <= Len(Cases[traceName])
       /\ Environment(RustEvent) /\ UNCHANGED <<traceName, traceIndex>>
    \/ /\ EndTrace /\ UNCHANGED vars

ModelStepAllowed == [][Next]_<<vars, traceName, traceIndex>>
ObservationIsChecked == [][CheckedAdvance(Observe)]_<<traceName, traceIndex>>
ReplayCompletes == WF_<<vars, traceName, traceIndex>>(TraceNext) => <>TraceDone
====
