---- MODULE SettingsPersistenceTrace ----
EXTENDS SettingsPersistence, RustEvents

\* Two setting keys, a scalar and a list. Keep the submitted value apart
\* from subsequent edits made while the same writer still owns the save.
VARIABLES seen, wanted, writing
draft == <<seen, wanted, writing>>
Base == <<100, "a=>a">>

TraceInit ==
    /\ Init /\ BeginTrace
    /\ CASE RustEvent.op = "CommitSetting" -> life.phase = "running"
         [] RustEvent.op = "StartLists" -> life.detail.kind = "lists"
         [] RustEvent.op = "AddMemo" -> life.detail.kind = "memo"
         [] OTHER -> life.notes.active
    /\ seen = Base /\ wanted = Base /\ writing = Base

Environment(e) ==
    \/ e.op = "CommitSetting" /\ OpenSettings
    \/ e.op = "Save" /\ (RetrySave \/ TypingPause)
    \/ e.op = "SettleLists" /\ (RetryLists \/ SkipConflict)
    \/ ApplySavedSettings

Commit(e) ==
    /\ CommitSetting
    /\ wanted' = e.arg[1] /\ seen' = seen
    /\ writing' = IF life.apply = "saving" THEN writing ELSE wanted'
    /\ life'.apply = (IF e.arg[2] THEN "typing" ELSE "saving")
    /\ life'.next = (IF life.apply = "saving" THEN "now" ELSE "none")
    /\ e.after = <<life'.unsaved, wanted'>>

Rebase(e) ==
    LET file == e.arg
    IN  /\ RebaseDraft
        /\ wanted' = [i \in 1..2 |-> IF wanted[i] = seen[i] THEN file[i] ELSE wanted[i]]
        /\ seen' = <<file[1], IF wanted'[2] = file[2] THEN file[2] ELSE seen[2]>>
        /\ writing' = wanted'
        /\ e.after = <<life'.unsaved, seen', wanted'>>

Save(e) ==
    LET file == e.arg
        invalid == file = <<0, "invalid">>
        conflict == writing[2] # seen[2] /\ file[2] \notin {seen[2], writing[2]}
        scalar == writing[1] # seen[1]
        status == IF invalid THEN "error" ELSE IF ~conflict THEN "saved"
                  ELSE IF scalar THEN "partial" ELSE "conflict"
        failed == status \in {"error", "conflict"}
        written == IF failed THEN file
                   ELSE <<IF scalar THEN writing[1] ELSE file[1],
                          IF conflict \/ writing[2] = seen[2] THEN file[2] ELSE writing[2]>>
        sent == <<writing[1], IF conflict THEN seen[2] ELSE writing[2]>>
        keep(i) == wanted[i] # sent[i] /\ wanted[i] # written[i]
    IN  /\ CASE failed -> ApplyWriteFailed
             [] status = "partial" /\ life.next = "none" -> ApplySavedExceptList
             [] OTHER -> ApplySaved
        /\ seen' = IF failed THEN seen ELSE
              [i \in 1..2 |-> IF keep(i) /\ sent[i] = seen[i] THEN seen[i] ELSE written[i]]
        /\ wanted' = IF failed THEN wanted ELSE
              [i \in 1..2 |-> IF keep(i) THEN wanted[i] ELSE written[i]]
        /\ writing' = wanted'
        /\ life'.unsaved = (seen' # wanted')
        /\ e.after = <<status, life'.unsaved, written, seen', wanted'>>

PairView(s) ==
    << <<s.savedMs, s.file>>, <<s.savedMs, s.seen>>, <<s.ms, s.wanted>> >>

Observe(e) ==
    CASE e.op = "CommitSetting" -> Commit(e)
      [] e.op = "RebaseDraft" -> Rebase(e)
      [] e.op = "Save" -> Save(e)
      [] e.op = "StartLists" ->
            /\ StartLists(e.arg[1], e.arg[2]) /\ UNCHANGED draft
            /\ e.after = PairView(ld')
      [] e.op = "SettleLists" ->
            /\ e.arg = <<ld.savedMs, ld.file>>
            /\ SettleLists /\ UNCHANGED draft
            /\ e.after = <<ld'.status, ld'.first, <<1 \in ld'.writing, 2 \in ld'.writing>>,
                           PairView(ld')>>
      [] e.op = "ChooseList" ->
            /\ ChooseList(e.arg) /\ UNCHANGED draft
            /\ e.after = <<ld'.file = ld.file, PairView(ld')>>
      [] e.op \in {"AddMemo", "RemoveMemo", "UndoMemo", "ClearMemo"} ->
            /\ CASE e.op = "AddMemo" -> AddMemo(e.arg)
                 [] e.op = "RemoveMemo" -> RemoveMemo
                 [] e.op = "UndoMemo" -> UndoMemo(e.arg)
                 [] OTHER -> ClearMemo(e.arg[1], e.arg[2])
            /\ UNCHANGED draft
            /\ e.after = <<life'.detail.ok, life'.detail.value, life'.detail.rev>>
      [] e.op = "UseFileList" ->
            /\ UseFileList /\ seen' = e.arg /\ wanted' = e.arg /\ writing' = e.arg
            /\ life'.apply = "idle" /\ e.after = <<life'.unsaved, seen', wanted'>>
      [] e.op = "WithdrawTyping" ->
            /\ WithdrawTyping /\ wanted' = seen /\ writing' = seen /\ UNCHANGED seen
            /\ life'.apply = "idle" /\ e.after = <<life'.unsaved, wanted'>>
      [] e.op = "InsertNote" ->
            /\ InsertNote(e.arg) /\ UNCHANGED draft
            /\ e.after = <<CanAddNote(e.arg, life.notes.count < 8), life'.notes.ok,
                           life'.notes.count, life'.notes.rev>>
      [] e.op = "ClearNotes" ->
            /\ ClearNotes(e.arg[1] = life.notes.rev, e.arg[2]) /\ UNCHANGED draft
            /\ e.after = <<life'.notes.ok, life'.notes.count, life'.notes.rev>>
      [] OTHER -> FALSE

TraceNext ==
    \/ /\ AdvanceTrace /\ Observe(RustEvent)
    \/ /\ traceIndex <= Len(Cases[traceName])
       /\ Environment(RustEvent) /\ UNCHANGED <<traceName, traceIndex, draft>>
    \/ /\ EndTrace /\ UNCHANGED <<vars, draft>>

ModelStepAllowed == [][Next]_<<vars, traceName, traceIndex>>
ObservationIsChecked == [][CheckedAdvance(Observe)]_<<traceName, traceIndex>>
ReplayCompletes == WF_<<vars, traceName, traceIndex>>(TraceNext) => <>TraceDone
====
