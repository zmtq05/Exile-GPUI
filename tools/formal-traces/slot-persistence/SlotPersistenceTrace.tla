---- MODULE SlotPersistenceTrace ----
EXTENDS SlotPersistence, RustEvents

TraceInit ==
    /\ Init /\ BeginTrace
    /\ scenario = (IF RustEvent.op = "Edit" THEN "Edit" ELSE "Csv")

\* The queue handoff and interrupted-file setup are abstract. The JSON and conditional CSV writes
\* themselves run in Rust and are read back before the next observation.
Environment(e) ==
    CASE e.op = "RecoverDisplaced" -> StageBackup(e.arg[1], e.arg[2])
      [] e.op = "FinishOperation" -> SnapshotSlots \/ TakeOperation
      [] e.op = "Edit" -> DeliverSaveDone
      [] e.op = "ReadCsvNotes" /\ csv.work = "Parked" ->
            IF phase = "Live" THEN BeginQuit ELSE RetryOnShutdown
      [] OTHER -> FALSE

PublishView(c) ==
    <<IF c.work = "Done" THEN "saved" ELSE IF c.base # c.rows THEN "stale" ELSE "error",
      "first" \in c.saved, "later" \in c.rows /\ "later" \notin c.saved>>

Observe(e) ==
    CASE e.op = "Edit" ->
            /\ queue.acks = <<>> /\ Edit /\ e.arg = slot'.value /\ e.after = slot'.value
      [] e.op = "FinishOperation" ->
            /\ FinishOperation /\ queue.running.value = e.arg
            /\ e.after = <<queue'.acks[Len(queue'.acks)].ok, queue'.disk>>
      [] e.op \in {"RecoverDisplaced", "CreateIfAbsent"} ->
            /\ IF e.op = "RecoverDisplaced" THEN RecoverDisplaced ELSE CreateIfAbsent
            /\ e.after = <<csv'.outcome, csv'.file>>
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
