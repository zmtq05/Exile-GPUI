---- MODULE SlotPersistenceTrace ----
EXTENDS SlotPersistence, RustEvents

TraceInit ==
    /\ Init /\ BeginTrace
    /\ scenario = CASE RustEvent.op = "Edit" -> "Edit"
                    [] RustEvent.op = "ReadSlotFile" -> "Load"
                    [] RustEvent.op = "StageSwap" -> "Swap"
                    [] OTHER -> "Csv"

SwapImage(c) == <<c.file, c.backup>>

\* Internal calls are unobserved. No concurrent writer is scheduled inside
\* the Rust API. An interruption is a separate, explicitly staged fixture.
SwapCall(e) ==
    \/ CompareSource(e.arg)
    \/ Displace("same")
    \/ VerifyDisplaced
    \/ InstallSwap(IF e.op = "Swap" THEN "saved" ELSE "interrupt")

\* The queue handoff and interrupted-file setup are abstract. The JSON and conditional CSV writes
\* themselves run in Rust and are read back before the next observation.
Environment(e) ==
    CASE e.op = "RecoverDisplaced" -> StageBackup(e.arg[1], e.arg[2])
      [] e.op \in {"Swap", "InterruptedSwap"} ->
            /\ SwapCall(e) /\ phase' \notin {"Returned", "Interrupted"}
      [] e.op = "FinishOperation" -> SnapshotSlots \/ TakeOperation
      [] e.op = "Edit" -> DeliverSaveDone
      [] e.op = "ReadCsvNotes" /\ csv.work = "Parked" ->
            IF phase = "Live" THEN BeginQuit ELSE RetryOnShutdown
      [] OTHER -> FALSE

PublishView(c) ==
    <<IF c.work = "Done" THEN "saved" ELSE IF c.base # c.rows THEN "stale" ELSE "error",
      "first" \in c.saved, "later" \in c.rows /\ "later" \notin c.saved>>

Observe(e) ==
    CASE e.op = "ReadSlotFile" ->
            /\ ReadSlotFile(e.arg)
            /\ LET file == slot'.file IN
                e.after = <<file.writable, IF file.notice THEN 1 ELSE 0, file.level,
                            file.disk # "missing", file.archived>>
      [] e.op = "ReplaceSlotFile" ->
            /\ ReplaceSlotFile /\ e.after = (slot'.file.disk = "future")
      [] e.op = "UpdateSlotFile" ->
            /\ UpdateSlotFile(e.arg)
            /\ LET file == slot'.file IN
                e.after = <<file.called, file.result, file.disk = slot.file.disk, file.archived>>
      [] e.op = "Edit" ->
            /\ queue.acks = <<>> /\ Edit /\ e.arg = slot'.value /\ e.after = slot'.value
      [] e.op = "FinishOperation" ->
            /\ FinishOperation /\ queue.running.value = e.arg
            /\ e.after = <<queue'.acks[Len(queue'.acks)].ok, queue'.disk>>
      [] e.op \in {"RecoverDisplaced", "CreateIfAbsent"} ->
            /\ IF e.op = "RecoverDisplaced" THEN RecoverDisplaced ELSE CreateIfAbsent
            /\ e.after = <<csv'.outcome, csv'.file>>
      [] e.op = "StageSwap" ->
            /\ StageSwap(e.arg[1], e.arg[2]) /\ e.after = SwapImage(csv')
      [] e.op = "Swap" ->
            /\ SwapCall(e) /\ phase' = "Returned" /\ e.after = <<csv'.outcome, SwapImage(csv')>>
      [] e.op = "InterruptedSwap" ->
            /\ SwapCall(e) /\ phase' = "Interrupted" /\ e.after = SwapImage(csv')
      [] e.op = "RetrySwap" ->
            /\ RetrySwap(e.arg) /\ e.after = SwapImage(csv')
      [] e.op = "ExternalDuplicate" ->
            /\ ExternalDuplicate
            /\ e.after = Cardinality(csv'.rows \cap {"first", "duplicate"})
      [] e.op = "QueueCsvNotes" -> QueueNotes(e.arg) /\ e.after = Cardinality(csv'.edits)
      [] e.op = "ReadCsvNotes" ->
            /\ ReadCsvNotes
            /\ e.after = <<csv'.work = "Editing", "first" \in csv'.edits, "later" \in csv'.edits>>
      [] e.op = "ExternalAppend" -> ExternalAppend /\ e.after = ("later" \in csv'.rows)
      [] e.op = "PublishCsvNotes" -> PublishNotes(e.arg) /\ e.after = PublishView(csv')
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
