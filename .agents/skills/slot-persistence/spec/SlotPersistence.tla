---- MODULE SlotPersistence ----
EXTENDS Naturals, Sequences, FiniteSets

CONSTANT MaxEdits
VARIABLES scenario, slot, queue, csv, phase
vars == <<scenario, slot, queue, csv, phase>>

Empty == [kind |-> "None", gen |-> 0, epoch |-> 0, value |-> 0]
Token(epoch, request, isNew) ==
    [epoch |-> epoch, request |-> request, isNew |-> isNew]
Operation(kind, gen, epoch, value) ==
    [kind |-> kind, gen |-> gen, epoch |-> epoch, value |-> value]

Init ==
    /\ scenario \in {"Edit", "Reuse", "Csv", "Load", "Swap"}
    /\ slot = [epoch |-> 1, value |-> 1, dirty |-> FALSE,
               latest |-> 0, nextRequest |-> 0,
               tokens |-> {}, removal |-> 0, staleImport |-> FALSE,
               retry |-> "None", file |-> [source |-> "pending"]]
    /\ queue = [latest |-> Empty, pending |-> Empty, running |-> Empty,
                acks |-> <<>>, disk |-> 1, diskEpoch |-> 1, diskGen |-> 0,
                failed |-> Empty, failedOp |-> Empty, retried |-> FALSE,
                badRemoval |-> FALSE, badAck |-> FALSE,
                finalGen |-> 0, attempted |-> 0, retryDone |-> 0]
    /\ csv = [work |-> "Idle", retried |-> FALSE, written |-> 0,
              payload |-> 4, observed |-> "Match", offset |-> 0,
              requests |-> <<>>, discard |-> FALSE, taken |-> FALSE,
              rows |-> {"first"}, base |-> {}, edits |-> {},
              skipped |-> {}, saved |-> {}, external |-> FALSE, unsafeRows |-> {},
              mapRows |-> FALSE, recovered |-> FALSE, campaignRecovery |-> FALSE,
              recoveryFrom |-> 0, noteRecovery |-> {}, retryDone |-> FALSE,
              file |-> "missing", backup |-> "none", outcome |-> "none", expected |-> "old"]
    /\ phase = CASE scenario = "Load" -> "Reading" [] scenario = "Swap" -> "Fixture" [] OTHER -> "Live"

LiveSlot == scenario # "Csv" /\ phase = "Live"
HasSlot == slot.value # 0
PresentRunning == queue.running # Empty

Edit ==
    /\ scenario = "Edit" /\ phase = "Live" /\ slot.value <= MaxEdits
    /\ slot' = [slot EXCEPT !.value = @ + 1, !.dirty = TRUE]
    /\ UNCHANGED <<scenario, queue, csv, phase>>

ReserveImport ==
    /\ LiveSlot /\ scenario = "Reuse"
    /\ slot.nextRequest < 2 /\ (HasSlot \/ slot.latest = 0)
    /\ LET request == slot.nextRequest + 1
           token == Token(slot.epoch, request, ~HasSlot)
       IN slot' = [slot EXCEPT !.nextRequest = request, !.latest = request,
                              !.tokens = @ \cup {token}]
    /\ UNCHANGED <<scenario, queue, csv, phase>>

\* 수명과 대상은 뒤늦은 응답을 검출하는 데만 쓴다.
Matches(token) == token.request = slot.latest

FinishImport ==
    /\ LiveSlot /\ scenario = "Reuse"
    /\ \E token \in slot.tokens:
        IF Matches(token)
        THEN slot' = [slot EXCEPT !.tokens = @ \ {token}, !.latest = 0,
                      !.value = @ + 1, !.dirty = TRUE,
                      !.staleImport = @ \/ token.epoch # slot.epoch
                                        \/ token.request # slot.latest
                                        \/ token.isNew = HasSlot]
        ELSE slot' = [slot EXCEPT !.tokens = @ \ {token}]
    /\ UNCHANGED <<scenario, queue, csv, phase>>

\* Cancellation and a rejected import both consume the current job without installing it.
DropImport ==
    /\ LiveSlot /\ scenario = "Reuse" /\ slot.latest # 0
    /\ slot' = [slot EXCEPT !.latest = 0, !.tokens = {t \in @ : t.request # slot.latest}]
    /\ UNCHANGED <<scenario, queue, csv, phase>>

RetireSlot ==
    /\ LiveSlot /\ scenario = "Reuse" /\ HasSlot /\ slot.epoch = 1
    /\ \E replacement \in {0, 1}:
        slot' = [slot EXCEPT !.epoch = @ + 1, !.latest = 0,
                  !.removal = slot.epoch + 1, !.value = replacement,
                  !.dirty = replacement # 0, !.retry = "None"]
    /\ UNCHANGED <<scenario, queue, csv, phase>>

\* Foreground enqueue_slots runs without yielding. Dequeue can occur between
\* its two enqueues, but that is equivalent here to a remove dequeued before
\* the write finishes: DrainSlots explicitly includes that outcome below.
Enqueue(q, op) ==
    [q EXCEPT !.latest = op, !.pending = op, !.failedOp = Empty]

\* force는 재시도 시각이 지났거나, 종료할 때 이 슬롯이 활성 슬롯이라는 뜻이다. 종료할 때 활성
\* 슬롯은 늘 쓰고, 다른 슬롯은 바뀌었을 때만 쓴다. 쓰지 않으면 앞서 맡긴 쓰기가 마지막이다.
DrainSlots(final, force) ==
    LET remove == Operation("Remove", queue.latest.gen + 1, slot.removal, 0)
        needsWrite == HasSlot /\ (IF final THEN slot.dirty \/ force
                                  ELSE slot.dirty /\ (slot.retry = "None" \/ force))
        write == Operation("Write", queue.latest.gen + 1 +
                           (IF slot.removal = 0 THEN 0 ELSE 1), slot.epoch, slot.value)
    IN
    /\ IF slot.removal = 0
       THEN queue' = IF needsWrite
                     THEN [Enqueue(queue, write) EXCEPT
                           !.finalGen = IF final THEN write.gen ELSE @]
                     ELSE [queue EXCEPT !.finalGen = IF final THEN queue.latest.gen ELSE @]
       ELSE \E started \in IF needsWrite /\ ~PresentRunning THEN BOOLEAN ELSE {FALSE}:
            LET afterRemove == Enqueue(queue, remove)
                afterTake == IF started
                             THEN [afterRemove EXCEPT !.running = remove, !.pending = Empty]
                             ELSE afterRemove
            IN queue' = IF needsWrite
                        THEN [Enqueue(afterTake, write) EXCEPT
                              !.finalGen = IF final THEN write.gen ELSE @]
                        ELSE afterTake
    /\ slot' = [slot EXCEPT !.removal = 0,
                  !.dirty = IF needsWrite THEN FALSE ELSE @,
                  !.retry = IF needsWrite /\ @ # "None" THEN "InFlight" ELSE @,
                  !.latest = IF final THEN 0 ELSE @,
                  !.tokens = IF final THEN {} ELSE @]

SnapshotSlots ==
    /\ LiveSlot /\ ((slot.dirty /\ slot.retry = "None") \/ slot.removal # 0)
    /\ DrainSlots(FALSE, FALSE)
    /\ UNCHANGED <<scenario, csv, phase>>

\* Abstract the first polling tick at or after the deadline.
RetryDue ==
    /\ LiveSlot /\ HasSlot /\ slot.dirty /\ slot.retry = "Waiting"
    /\ DrainSlots(FALSE, TRUE)
    /\ UNCHANGED <<scenario, csv, phase>>

\* TLC exploration limit. The retry action itself has no generation cutoff.
BoundedGenerations ==
    phase # "Live" \/ queue.latest.gen <= (IF scenario = "Edit" THEN MaxEdits + 1 ELSE 5)

TakeOperation ==
    /\ scenario # "Csv" /\ phase \in {"Live", "Stopping"}
    /\ queue.pending # Empty /\ ~PresentRunning
    /\ queue' = [queue EXCEPT !.running = queue.pending, !.pending = Empty]
    /\ UNCHANGED <<scenario, slot, csv, phase>>

FinishOperation ==
    /\ scenario # "Csv" /\ phase \in {"Live", "Stopping"} /\ PresentRunning
    /\ LET op == queue.running
       IN \E ok \in BOOLEAN:
          queue' = [queue EXCEPT !.running = Empty,
              !.acks = Append(@, [op |-> op, ok |-> ok]),
              !.disk = IF ok THEN op.value ELSE @,
              !.diskEpoch = IF ok THEN op.epoch ELSE @,
              !.attempted = op.gen,
              !.retryDone = IF queue.retried THEN op.gen ELSE @,
              !.diskGen = IF ok THEN op.gen ELSE @,
              !.badRemoval = @ \/ (ok /\ op.kind = "Remove" /\
                  (queue.diskGen > op.gen /\ queue.diskEpoch = op.epoch /\ queue.disk # 0)),
              !.failedOp = IF ~ok /\ ~queue.retried
                              /\ op.gen = queue.latest.gen THEN op ELSE @]
    /\ UNCHANGED <<scenario, slot, csv, phase>>

Accepts(op) == op.gen = queue.latest.gen /\ op.epoch = slot.epoch

DeliverSaveDone ==
    /\ scenario # "Csv" /\ phase \in {"Live", "Joined"} /\ Len(queue.acks) > 0
    /\ LET done == Head(queue.acks)
           current == HasSlot /\ Accepts(done.op)
           nextSlot == [slot EXCEPT !.dirty = @ \/ (current /\ ~done.ok),
                        !.retry = IF current
                                  THEN IF done.ok THEN "None" ELSE "Waiting"
                                  ELSE @]
           nextFailed == IF current /\ done.op.kind = "Write"
                         THEN IF done.ok THEN Empty ELSE done.op
                         ELSE queue.failed
       IN /\ queue' = [queue EXCEPT !.acks = Tail(@),
           !.failed = nextFailed,
           !.badAck = @ \/ ((~HasSlot \/ done.op.gen # queue.latest.gen \/ done.op.epoch # slot.epoch) /\
                        (nextSlot.dirty # slot.dirty \/ nextSlot.retry # slot.retry \/
                         nextFailed # queue.failed))]
          /\ slot' = nextSlot
    /\ UNCHANGED <<scenario, csv, phase>>

\* CSV models one append path independently of the slot JSON path.
QueueCsv ==
    /\ scenario = "Csv" /\ phase = "Live" /\ csv.work = "Idle"
    /\ \E mapRows \in BOOLEAN:
        csv' = [csv EXCEPT !.work = "Queued", !.mapRows = mapRows]
    /\ UNCHANGED <<scenario, slot, queue, phase>>

\* 두 메모 중 하나는 지금 없고, 읽기와 저장 사이에 그 키를 가진 행이 추가될 수 있다.
QueueNotes(ambiguous) ==
    /\ scenario = "Csv" /\ phase = "Live" /\ csv.work = "Idle"
    /\ csv' = [csv EXCEPT !.work = "Queued", !.edits = {"first", "later"},
               !.unsafeRows = IF ambiguous THEN {"first"} ELSE {}]
    /\ UNCHANGED <<scenario, slot, queue, phase>>
QueueCsvNotes == \E ambiguous \in BOOLEAN : QueueNotes(ambiguous)

\* Duplicate keys and non-UTF-8 rows cannot supply a unique byte range.
ReadCsvNotes ==
    /\ scenario = "Csv" /\ phase \in {"Live", "Stopping"}
    /\ csv.work = "Queued" /\ csv.edits # {}
    /\ LET unsafe == IF "duplicate" \in csv.rows THEN csv.unsafeRows \cup {"first"} ELSE csv.unsafeRows
           targets == (csv.edits \cap csv.rows) \ unsafe
       IN csv' = [csv EXCEPT !.work = IF targets = {} THEN "Done" ELSE "Editing",
                  !.base = csv.rows, !.edits = targets, !.unsafeRows = unsafe,
                  !.retryDone = csv.retried /\ targets = {},
                  !.skipped = @ \cup (csv.edits \ targets)]
    /\ UNCHANGED <<scenario, slot, queue, phase>>

ExternalAppend ==
    /\ scenario = "Csv" /\ phase \in {"Live", "Stopping"}
    /\ csv.work = "Editing" /\ ~csv.external /\ "duplicate" \notin csv.rows
    /\ csv' = [csv EXCEPT !.rows = @ \cup {"later"}, !.external = TRUE]
    /\ UNCHANGED <<scenario, slot, queue, phase>>

ExternalDuplicate ==
    /\ scenario = "Csv" /\ phase \in {"Live", "Stopping"}
    /\ csv.work = "Editing" /\ ~csv.external /\ "duplicate" \notin csv.rows
    /\ csv' = [csv EXCEPT !.rows = @ \cup {"duplicate"}]
    /\ UNCHANGED <<scenario, slot, queue, phase>>

DuplicateNeverSaved == "duplicate" \in csv.rows => "first" \notin csv.saved

PublishNotes(ok) ==
    /\ scenario = "Csv" /\ phase \in {"Live", "Stopping"}
    /\ csv.work = "Editing"
    /\ LET publish == ok /\ csv.base = csv.rows
            targets == csv.edits \cap csv.base
        IN csv' = [csv EXCEPT !.work = IF publish THEN "Done" ELSE "Parked",
                   !.rows = IF publish THEN csv.base ELSE @,
                   !.edits = IF publish THEN {} ELSE targets,
                   !.saved = IF publish THEN targets ELSE @,
                   !.retryDone = csv.retried,
                   !.noteRecovery = IF csv.retried /\ ~publish THEN targets ELSE {}]
    /\ UNCHANGED <<scenario, slot, queue, phase>>

PublishCsvNotes == \E ok \in BOOLEAN : PublishNotes(ok)

FirstCsvAttempt ==
    /\ scenario = "Csv" /\ phase \in {"Live", "Stopping"}
    /\ csv.work = "Queued" /\ csv.written = 0 /\ csv.edits = {}
    /\ \E ok \in BOOLEAN:
        csv' = [csv EXCEPT !.work = IF ok THEN "Done" ELSE "Parked",
                           !.written = IF ok THEN csv.payload ELSE 2]
    /\ UNCHANGED <<scenario, slot, queue, phase>>

ObserveCsvFile ==
    /\ scenario = "Csv" /\ phase \in {"Live", "Stopping"}
    /\ csv.work \in {"Parked", "Queued"} /\ csv.written = 2
    /\ csv.observed = "Match" /\ ~csv.recovered /\ ~csv.campaignRecovery
    /\ \E observed \in {"Identity", "Length", "Missing", "ReopenedIdentity",
                        "ReopenedLength", "Prefix", "Growth", "FinalLength", "ReadError"}:
        csv' = [csv EXCEPT !.observed = observed]
    /\ UNCHANGED <<scenario, slot, queue, phase>>

\* 첫 메모 저장 중 또는 실패 후 같은 경로에 들어온 요청이다. 실제 큐에는 마지막 작업과
\* discard_retry만 남고, requests는 원래 명령 순서와 결과를 대조하기 위해 별도로 기록한다.
QueueFollowingSave ==
    /\ scenario = "Csv" /\ phase = "Live" /\ csv.work \in {"Editing", "Parked"}
    /\ csv.edits # {} /\ csv.payload = 4 /\ ~csv.taken /\ Len(csv.requests) < 2
    /\ \E op \in {"Replace", "Append"}:
        csv' = [csv EXCEPT !.requests = Append(@, op), !.discard = @ \/ op = "Replace"]
    /\ UNCHANGED <<scenario, slot, queue, phase>>

HasFollowingSave == ~csv.taken /\ csv.requests # <<>>

TakeFollowingSave ==
    /\ scenario = "Csv" /\ phase \in {"Live", "Stopping"} /\ HasFollowingSave
    /\ csv.work \in {"Parked", "Done"}
    /\ LET merge == csv.work = "Parked" /\ ~csv.discard /\ csv.requests[Len(csv.requests)] = "Append"
       IN csv' = [csv EXCEPT !.taken = TRUE, !.payload = 5,
                  !.work = IF merge THEN "Queued" ELSE "Done",
                  !.edits = IF merge THEN @ ELSE {}]
    /\ UNCHANGED <<scenario, slot, queue, phase>>

NoCsvResurrection ==
    (csv.taken /\ \E i \in DOMAIN csv.requests : csv.requests[i] = "Replace") => csv.edits = {}

AddCsvRow ==
    /\ scenario = "Csv" /\ phase = "Live" /\ csv.work = "Parked"
    /\ csv.payload = 4 /\ ~HasFollowingSave
    /\ csv' = [csv EXCEPT !.work = "Queued", !.payload = 5]
    /\ UNCHANGED <<scenario, slot, queue, phase>>

CanResume == csv.observed = "Match"

CheckFailed == csv.observed \in {"ReadError", "FinalLength"}
\* 위치 1에서 첫 행이 끝나고 2에서 다음 행의 일부를 썼다. 뒤에 다른 행이 붙으면 완성 행만 뺀다.
RetryCsvAttempt ==
    /\ scenario = "Csv" /\ phase \in {"Live", "Stopping"}
    /\ csv.work = "Queued" /\ csv.written = 2
    /\ \E ok \in BOOLEAN:
        csv' = [csv EXCEPT !.work = IF ok /\ ~CheckFailed
                                   THEN "Done" ELSE "Parked",
                           !.retryDone = csv.retried,
                           !.campaignRecovery = csv.retried /\ ~csv.mapRows /\ ~(ok /\ ~CheckFailed),
                           !.recovered = csv.retried /\ csv.mapRows
                                         /\ ~(ok /\ ~CheckFailed),
                           !.recoveryFrom = IF csv.observed \in {"Match", "Growth"} THEN 1 ELSE 0,
                           !.offset = IF CheckFailed THEN 3 ELSE IF CanResume THEN csv.written
                                      ELSE IF csv.observed = "Growth" THEN 1 ELSE 0]
    /\ UNCHANGED <<scenario, slot, queue, phase>>

\* Interrupted conditional publication before a CSV append. Recovery never replaces
\* a file already present. A directory in the backup path is not a data file.
StageBackup(file, backup) ==
    /\ scenario = "Csv" /\ phase = "Live" /\ csv.work = "Idle"
    /\ file \in {"missing", "foreign"} /\ backup \in {"none", "regular", "directory"}
    /\ csv' = [csv EXCEPT !.work = "Interrupted", !.file = file, !.backup = backup]
    /\ UNCHANGED <<scenario, slot, queue, phase>>

RecoverDisplaced ==
    /\ scenario = "Csv" /\ phase = "Live" /\ csv.work = "Interrupted"
    /\ LET restore == csv.file = "missing" /\ csv.backup = "regular"
           invalid == csv.file = "missing" /\ csv.backup = "directory"
       IN csv' = [csv EXCEPT !.work = "Recovered",
                    !.file = IF restore THEN "old" ELSE @,
                    !.outcome = IF invalid THEN "error" ELSE IF restore THEN "restored" ELSE "noop"]
    /\ UNCHANGED <<scenario, slot, queue, phase>>

CreateIfAbsent ==
    /\ scenario = "Csv" /\ phase = "Live" /\ csv.work = "Recovered"
    /\ LET create == csv.outcome # "error" /\ csv.file = "missing"
       IN csv' = [csv EXCEPT !.work = "Done", !.file = IF create THEN "new" ELSE @,
                    !.outcome = IF create THEN "saved" ELSE IF @ = "error" THEN @ ELSE "stale"]
    /\ UNCHANGED <<scenario, slot, queue, phase>>

\* save_atomic_if_matches(Some(expected)). Bytes are labels. Only the
\* conditional API is under test here, not the SaveQueue schedule.
SwapFiles == {"missing", "old", "foreign"}
SwapBackups == {"none", "old", "directory"}
StageSwap(file, backup) ==
    /\ scenario = "Swap" /\ phase = "Fixture"
    /\ file \in SwapFiles /\ backup \in SwapBackups
    /\ csv' = [csv EXCEPT !.file = file, !.backup = backup]
    /\ phase' = "Ready"
    /\ UNCHANGED <<scenario, slot, queue>>

CompareSource(expected) ==
    /\ scenario = "Swap" /\ phase = "Ready" /\ expected \in {"old", "foreign"}
    /\ LET restore == csv.file = "missing" /\ csv.backup \in {"old", "foreign"}
           source == IF restore THEN csv.backup ELSE csv.file
           invalid == csv.file = "missing" /\ csv.backup = "directory"
       IN /\ phase' = IF source = expected THEN "Compared" ELSE "Returned"
          /\ csv' = [csv EXCEPT !.expected = expected, !.file = source,
                !.backup = IF restore THEN "none" ELSE @,
                !.outcome = IF invalid THEN "error" ELSE IF source # expected THEN "stale" ELSE "none"]
    /\ UNCHANGED <<scenario, slot, queue>>

\* External change after the first read, before rename. The bytes that
\* actually moved must pass the second comparison before publication.
Displace(change) ==
    /\ scenario = "Swap" /\ phase = "Compared"
    /\ change \in {"same", "replace", "remove"}
    /\ LET blocked == csv.backup = "directory"
           moved == IF change = "replace" THEN "arrival" ELSE csv.file
       IN /\ phase' = IF blocked \/ change = "remove" THEN "Returned" ELSE "Moved"
          /\ csv' = [csv EXCEPT
                !.file = IF blocked /\ change # "remove" THEN moved ELSE "missing",
                !.backup = IF blocked \/ change = "remove" THEN @ ELSE moved,
                !.outcome = IF change = "remove" THEN "stale" ELSE IF blocked THEN "error" ELSE "none"]
    /\ UNCHANGED <<scenario, slot, queue>>

VerifyDisplaced ==
    /\ scenario = "Swap" /\ phase = "Moved"
    /\ IF csv.backup = csv.expected
       THEN /\ phase' = "Verified" /\ UNCHANGED csv
       ELSE /\ phase' = "Returned"
            /\ csv' = [csv EXCEPT !.file = csv.backup, !.backup = "none", !.outcome = "stale"]
    /\ UNCHANGED <<scenario, slot, queue>>

InstallSwap(result) ==
    /\ scenario = "Swap" /\ phase = "Verified"
    /\ result \in {"saved", "collision", "error", "interrupt"}
    /\ phase' = IF result = "interrupt" THEN "Interrupted" ELSE "Returned"
    /\ csv' = [csv EXCEPT
          !.file = CASE result = "saved" -> "new" [] result = "collision" -> "arrival"
                     [] result = "error" -> csv.backup [] OTHER -> "missing",
          !.backup = IF result \in {"saved", "error"} THEN "none" ELSE @,
          !.outcome = IF result = "collision" THEN "stale" ELSE result]
    /\ UNCHANGED <<scenario, slot, queue>>

RetrySwap(change) ==
    /\ scenario = "Swap" /\ phase \in {"Returned", "Interrupted"}
    /\ ~csv.retried /\ csv.outcome # "saved"
    /\ \/ change = "same"
       \/ change = "unblock" /\ csv.backup = "directory"
       \/ change = "replace" /\ csv.file = "missing"
    /\ phase' = "Ready"
    /\ csv' = [csv EXCEPT !.retried = TRUE, !.outcome = "none",
               !.file = IF change = "replace" THEN "foreign" ELSE @,
               !.backup = IF change = "unblock" THEN "none" ELSE @]
    /\ UNCHANGED <<scenario, slot, queue>>

AdvanceSwap ==
    \/ \E change \in {"same", "replace", "remove"} : Displace(change)
    \/ VerifyDisplaced
    \/ \E result \in {"saved", "collision", "error", "interrupt"} : InstallSwap(result)

SwapStep ==
    /\ scenario = "Swap"
    /\ \/ \E file \in SwapFiles, backup \in SwapBackups : StageSwap(file, backup)
       \/ \E expected \in {"old", "foreign"} : CompareSource(expected)
       \/ AdvanceSwap
       \/ \E change \in {"same", "replace", "unblock"} : RetrySwap(change)
       \/ (phase \in {"Returned", "Interrupted"} /\ UNCHANGED vars)

SwapCustody ==
    scenario = "Swap" =>
        /\ (phase \in {"Verified", "Interrupted"} =>
             csv.file = "missing" /\ csv.backup = csv.expected)
        /\ (phase = "Returned" =>
             /\ (csv.outcome = "saved" <=> csv.file = "new")
             /\ (csv.outcome = "saved" => csv.backup = "none")
             /\ (csv.outcome = "error" => csv.file = csv.expected \/ csv.backup = "directory"))

SwapPreservesArrivals ==
    [][(scenario = "Swap" /\ phase' = "Returned") =>
        /\ (phase = "Moved" => csv'.file = csv.backup /\ csv'.outcome = "stale")
        /\ (phase = "Ready" /\ csv.file # "missing" => csv'.file = csv.file)
        /\ (phase = "Verified" /\ csv'.outcome = "stale" =>
             csv'.file = "arrival" /\ csv'.backup = csv.expected)]_vars

\* Independent store API exercise. The app reads SlotState and propagates
\* writable to SlotBank. update_atomic re-reads before invoking its callback.
FileKinds == {"missing", "current", "legacy", "bom", "future", "unreadable",
              "invalid", "duplicate", "archiveFailed"}

ReadSlotFile(kind) ==
    /\ scenario = "Load" /\ phase = "Reading" /\ kind \in FileKinds
    /\ LET valid == kind \in {"current", "legacy", "bom"}
           archived == kind \in {"invalid", "duplicate"}
       IN slot' = [slot EXCEPT !.file =
            [source |-> kind, level |-> IF valid THEN 7 ELSE 0,
             writable |-> valid \/ archived \/ kind = "missing",
             notice |-> ~valid /\ kind # "missing", archived |-> archived,
             disk |-> IF archived THEN "missing" ELSE kind,
             called |-> FALSE, result |-> "none"]]
    /\ phase' = "Loaded"
    /\ UNCHANGED <<scenario, queue, csv>>

ReplaceSlotFile ==
    /\ scenario = "Load" /\ phase = "Loaded" /\ slot.file.writable
    /\ slot' = [slot EXCEPT !.file.disk = "future"]
    /\ phase' = "Replaced"
    /\ UNCHANGED <<scenario, queue, csv>>

UpdateSlotFile(invalid) ==
    /\ scenario = "Load" /\ phase \in {"Loaded", "Replaced", "Retry"}
    /\ phase = "Retry" => ~invalid
    /\ LET ok == slot.file.disk \notin {"future", "unreadable", "archiveFailed"}
       IN /\ slot' = [slot EXCEPT !.file.called = ok,
                  !.file.result = IF ~ok THEN "denied" ELSE IF invalid THEN "error" ELSE "saved",
                  !.file.disk = IF ok /\ ~invalid THEN "new" ELSE @]
          /\ phase' = IF ok /\ invalid THEN "Retry" ELSE "Checked"
    /\ UNCHANGED <<scenario, queue, csv>>

StoreStep ==
    /\ scenario = "Load"
    /\ \/ \E kind \in FileKinds : ReadSlotFile(kind)
       \/ ReplaceSlotFile
       \/ \E invalid \in BOOLEAN : UpdateSlotFile(invalid)
       \/ (phase = "Checked" /\ UNCHANGED vars)

BeginQuit ==
    /\ phase = "Live"
    /\ IF scenario = "Csv" THEN UNCHANGED <<slot, queue>>
       ELSE \E active \in BOOLEAN: DrainSlots(TRUE, active)
    /\ phase' = "Stopping"
    /\ UNCHANGED <<scenario, csv>>

RetryOnShutdown ==
    /\ phase = "Stopping"
    /\ IF scenario = "Csv"
       THEN /\ csv.work = "Parked" /\ ~csv.retried /\ ~HasFollowingSave
            /\ csv' = [csv EXCEPT !.work = "Queued", !.retried = TRUE]
            /\ UNCHANGED queue
       ELSE /\ queue.pending = Empty /\ ~PresentRunning
            /\ queue.failedOp # Empty /\ ~queue.retried
            /\ queue' = [queue EXCEPT !.pending = queue.failedOp,
                         !.failedOp = Empty, !.retried = TRUE]
            /\ UNCHANGED csv
    /\ UNCHANGED <<scenario, slot, phase>>

JoinWorker ==
    /\ phase = "Stopping"
    /\ IF scenario = "Csv"
       THEN ~HasFollowingSave /\ csv.work \notin {"Queued", "Editing"} /\ (csv.work # "Parked" \/ csv.retried)
       ELSE queue.pending = Empty /\ ~PresentRunning /\ queue.failedOp = Empty
    /\ phase' = "Joined"
    /\ UNCHANGED <<scenario, slot, queue, csv>>

Crash ==
    /\ phase = "Live"
    /\ phase' = "Crashed"
    /\ UNCHANGED <<scenario, slot, queue, csv>>

Terminal ==
    /\ phase \in {"Crashed", "Joined"}
    /\ UNCHANGED vars

Next ==
    \/ StoreStep \/ SwapStep
    \/ Edit \/ ReserveImport \/ FinishImport \/ DropImport \/ RetireSlot \/ SnapshotSlots \/ RetryDue
    \/ TakeOperation \/ FinishOperation \/ DeliverSaveDone
    \/ QueueCsv \/ FirstCsvAttempt \/ ObserveCsvFile \/ AddCsvRow \/ RetryCsvAttempt
    \/ QueueCsvNotes \/ ReadCsvNotes \/ ExternalAppend \/ ExternalDuplicate \/ PublishCsvNotes
    \/ QueueFollowingSave \/ TakeFollowingSave
    \/ \E file \in {"missing", "foreign"}, backup \in {"none", "regular", "directory"} :
           StageBackup(file, backup)
    \/ RecoverDisplaced \/ CreateIfAbsent
    \/ BeginQuit \/ RetryOnShutdown \/ JoinWorker \/ Crash \/ Terminal

NoStaleImportApplied == ~slot.staleImport
NoStaleSaveDoneAccepted == ~queue.badAck

\* Even if the worker coalesces both requests before I/O, a removal may
\* never supersede a write of the replacement at the same path.
RemovalNeverDeletesRecreatedSlot ==
    /\ ~queue.badRemoval
    /\ ~(HasSlot /\ slot.epoch > 1 /\ ~slot.dirty /\ queue.latest.kind = "Remove")

\* A vacant cell is reserved until its pending import is taken or cancelled.
UniqueNewSlotReservation ==
    Cardinality({t \in slot.tokens : t.epoch = slot.epoch /\ t.isNew}) <= 1

\* Taking an import must not leave its consumed request current.
CurrentImportHasToken ==
    slot.latest = 0 \/ (\E t \in slot.tokens : t.request = slot.latest)

\* A vacant retirement must keep its deletion until it reaches the worker queue.
VacantRetirementTracksRemoval ==
    (~HasSlot /\ slot.epoch > 1) =>
        slot.removal = slot.epoch \/
        (queue.latest.kind = "Remove" /\ queue.latest.epoch = slot.epoch)

\* A replacement must not inherit retry state from the retired slot.
RetirementClearsRetry ==
    [][slot'.epoch # slot.epoch => slot'.retry = "None"]_vars

\* Once snapshotted, a retry is in flight rather than waiting on dirty work.
WaitingRetryHasDirtyContents ==
    slot.retry = "Waiting" => slot.dirty

\* A polling tick must not enqueue another live save before the retry result.
InFlightRetryBlocksLiveEnqueue ==
    [][(phase = "Live" /\ phase' = "Live" /\ slot.retry = "InFlight") =>
        queue.latest' = queue.latest]_vars

\* Coalescing must keep pending work newer than the operation already taken.
RunningGenerationPrecedesPending ==
    (PresentRunning /\ queue.pending # Empty) => queue.running.gen < queue.pending.gen

\* Stale results leave foreground state alone. A current slot result, including a removal, resolves its retry.
SlotSaveDoneUpdatesRetry ==
    [][DeliverSaveDone =>
        LET done == Head(queue.acks)
        IN IF done.op.gen # queue.latest.gen \/ done.op.epoch # slot.epoch \/ ~HasSlot
           THEN /\ slot'.dirty = slot.dirty
                /\ slot'.retry = slot.retry
           ELSE IF done.ok
               THEN /\ slot'.retry = "None"
                    /\ slot'.dirty = slot.dirty
               ELSE /\ slot'.retry = "Waiting"
                    /\ slot'.dirty]_vars

\* A successful write result must represent bytes actually written to disk.
SuccessfulSlotWriteReachesDisk ==
    [][FinishOperation =>
        LET op == queue.running
            done == queue'.acks[Len(queue'.acks)]
        IN (op.kind = "Write" /\ done.ok) =>
            (queue.diskEpoch' = op.epoch /\ queue.disk' = op.value)]_vars

\* Retain an unsuperseded first failure, write or removal, for the worker's final pass.
WorkerRetainsFailedSave ==
    [][FinishOperation =>
        LET op == queue.running
            done == queue'.acks[Len(queue'.acks)]
        IN (~done.ok /\ op.gen = queue.latest.gen /\ ~queue.retried) =>
                queue.failedOp' = op]_vars

\* 마지막 스냅샷이나 슬롯의 값이 디스크에 없으면 작업자가 종료 재시도까지 마친 것이다.
FinalWriteFailureWasRetried ==
    (scenario # "Csv" /\ phase = "Joined" /\ HasSlot
        /\ (queue.diskGen # queue.finalGen \/ queue.disk # slot.value))
        => queue.retried

CoversSlot(op) == op.kind = "Write" /\ op.epoch = slot.epoch /\ op.value = slot.value
AwaitingCurrentCompletion ==
    \E i \in 1..Len(queue.acks):
        LET op == queue.acks[i].op IN CoversSlot(op) /\ Accepts(op)

CleanSlotMatchesDiskOrInFlight ==
    (HasSlot /\ ~slot.dirty /\ phase # "Crashed" /\
        queue.failed.kind = "Write" /\ queue.failed.epoch = slot.epoch)
    => (queue.diskEpoch = slot.epoch /\ queue.disk = slot.value)
       \/ CoversSlot(queue.running) \/ CoversSlot(queue.pending)
       \/ AwaitingCurrentCompletion

ShutdownDrainsAllFinalWrites ==
    phase = "Joined" =>
        IF scenario = "Csv"
        THEN ~HasFollowingSave /\ csv.work \notin {"Queued", "Editing"} /\ (csv.work # "Parked" \/ csv.retried)
        ELSE /\ queue.pending = Empty /\ ~PresentRunning /\ queue.failedOp = Empty
             /\ (HasSlot => queue.attempted = queue.finalGen)

\* 종료할 때까지 쓰지 못한 맵 기록 행은 복구 파일에 남긴다. 캠페인 기록은 별도 파일에 보존한다.
UnwrittenMapRowsReachRecovery ==
    (scenario = "Csv" /\ phase = "Joined") =>
        /\ (csv.recovered <=> (csv.work = "Parked" /\ csv.mapRows))
        /\ (csv.recovered => csv.recoveryFrom = (IF csv.observed \in {"Match", "Growth"} THEN 1 ELSE 0))
        /\ csv.noteRecovery = csv.edits

\* The final pass hands parked work back to the worker once the queue drains.
ShutdownRetryDispatchesOnce ==
    [][RetryOnShutdown =>
        /\ phase = "Stopping"
        /\ IF scenario = "Csv"
           THEN /\ (csv.taken \/ csv.requests = <<>>)
                /\ ~csv.retried /\ csv.retried'
                /\ csv.work' = "Queued"
           ELSE /\ ~queue.retried /\ queue.retried'
                /\ queue.pending' # Empty
                /\ queue.pending' = queue.failedOp]_vars

\* The flow chart samples one edit, one new-slot import, map-run rows, and one CSV
\* prefix mismatch. The main configuration checks every Next branch.
FlowReserveImport == ReserveImport /\ ~HasSlot
FlowRetireSlot == RetireSlot /\ slot'.value = 0
FlowSnapshotSlots == SnapshotSlots /\ (scenario = "Edit" \/ HasSlot)
FlowFinishOperation == FinishOperation /\ (scenario = "Edit" \/ queue'.acks[Len(queue'.acks)].ok)
FlowQueueCsv == QueueCsv /\ csv'.mapRows
FlowObserveCsvFile == ObserveCsvFile /\ csv'.observed = "Prefix"
FlowBeginQuit == BeginQuit /\ (scenario # "Reuse" \/ (slot.epoch = 2 /\ HasSlot))
FlowCrash == Crash /\ (scenario = "Edit" /\ slot.dirty)

FlowNext ==
    \/ StoreStep
    \/ (SwapStep /\ (phase # "Fixture" \/ (csv'.file = "old" /\ csv'.backup = "none")))
    \/ Edit \/ FlowReserveImport \/ FinishImport \/ FlowRetireSlot
    \/ FlowSnapshotSlots \/ RetryDue \/ TakeOperation \/ FlowFinishOperation \/ DeliverSaveDone
    \/ FlowQueueCsv \/ FirstCsvAttempt \/ FlowObserveCsvFile \/ AddCsvRow \/ RetryCsvAttempt
    \/ QueueCsvNotes \/ ReadCsvNotes \/ ExternalAppend \/ ExternalDuplicate \/ PublishCsvNotes
    \/ FlowBeginQuit \/ RetryOnShutdown \/ JoinWorker \/ FlowCrash \/ Terminal

OnlyUniqueNotesSurviveRead ==
    /\ (csv.work = "Editing" => csv.edits # {} /\ csv.edits \subseteq csv.base)
    /\ (csv.work \in {"Editing", "Parked", "Done"} =>
        (csv.edits \cup csv.saved) \cap (csv.skipped \cup csv.unsafeRows) = {})
StalePublishPreservesRows ==
    [][(PublishCsvNotes /\ csv.base # csv.rows) =>
        /\ csv'.work = "Parked" /\ csv'.rows = csv.rows
        /\ csv'.edits = csv.edits /\ csv'.saved = csv.saved]_vars

ExternalCsvRowPreserved == csv.external => "later" \in csv.rows
SkippedCsvNoteNeverRetargeted == csv.saved \cap csv.skipped = {}

PartialCsvResumesOnlyAtMatchingPrefix ==
    (scenario = "Csv" /\ csv.work = "Done" /\ csv.written = 2) =>
        csv.offset = (IF csv.observed = "Match" THEN 2 ELSE IF csv.observed = "Growth" THEN 1 ELSE 0)

\* 게시에 실패해 유효한 메모가 남아 있으면 묶음을 완료할 수 없다.
CompletedCsvWorkHasNoPendingEdits ==
    csv.work = "Done" => csv.edits = {}

\* 일부 바이트를 기록한 뒤 실패하면 다음 쓰기에 기록 위치를 넘긴다.
PartialAppendRetainsProgress ==
    [][(FirstCsvAttempt /\ csv.work' = "Parked") =>
        (csv.written' > csv.written /\ csv.written' < csv.payload)]_vars

\* 새 행을 받아들인 추가 작업은 그 행을 쓰기 묶음에 포함한다.
CsvAppendCarriesAddedRow ==
    [][(AddCsvRow \/
        (TakeFollowingSave /\ csv.requests[Len(csv.requests)] = "Append")) =>
        csv.payload' > csv.payload]_vars

\* 추가끼리 합칠 때는 유효한 메모를 유지하고, 교체를 건너뛰어 살리지 않는다.
FailedCsvNotesRespectQueue ==
    [][(csv.work = "Parked" /\ (TakeFollowingSave \/ AddCsvRow)) =>
        IF \E i \in DOMAIN csv.requests : csv.requests[i] = "Replace"
        THEN csv.edits' = {}
        ELSE csv.edits' = csv.edits]_vars

CancellationPreservesSlot ==
    [][DropImport =>
        /\ slot'.latest = 0 /\ ~(\E t \in slot'.tokens : t.request = slot.latest)
        /\ UNCHANGED <<slot.value, slot.epoch, slot.dirty, slot.retry>>]_vars

CleanResidentHasCopy ==
    (HasSlot /\ ~slot.dirty /\ phase # "Crashed") =>
        (queue.diskEpoch = slot.epoch /\ queue.disk = slot.value)
        \/ CoversSlot(queue.running) \/ CoversSlot(queue.pending) \/ AwaitingCurrentCompletion

ShutdownRetryWasAttempted ==
    phase = "Joined" =>
        /\ (queue.retried => queue.retryDone # 0 /\ queue.retryDone = queue.latest.gen)
        /\ (csv.retried => csv.retryDone)

UnwrittenCampaignRowsReachRecovery ==
    (scenario = "Csv" /\ phase = "Joined") =>
        /\ (csv.campaignRecovery <=> (csv.work = "Parked" /\ ~csv.mapRows /\ csv.written > 0))
        /\ (csv.campaignRecovery => csv.recoveryFrom = (IF csv.observed \in {"Match", "Growth"} THEN 1 ELSE 0))

SlotReadProtectsOriginal ==
    scenario = "Load" /\ phase = "Loaded" =>
        LET f == slot.file IN
        CASE f.source = "missing" ->
                /\ f.writable /\ ~f.notice /\ f.level = 0 /\ f.disk = "missing" /\ ~f.archived
          [] f.source \in {"current", "legacy", "bom"} ->
                /\ f.writable /\ ~f.notice /\ f.level = 7 /\ f.disk = f.source /\ ~f.archived
          [] f.source \in {"invalid", "duplicate"} ->
                /\ f.writable /\ f.notice /\ f.level = 0 /\ f.disk = "missing" /\ f.archived
          [] OTHER ->
                /\ ~f.writable /\ f.notice /\ f.level = 0 /\ f.disk = f.source /\ ~f.archived

ReadOnlySlotSkipsUpdate ==
    [][(scenario = "Load" /\ phase \in {"Loaded", "Replaced", "Retry"} /\
        phase' \in {"Retry", "Checked"}) =>
        /\ slot.file'.archived = slot.file.archived
        /\ IF ~slot.file.writable \/ phase = "Replaced"
           THEN /\ ~slot.file'.called /\ slot.file'.result = "denied"
                /\ slot.file'.disk = slot.file.disk /\ phase' = "Checked"
           ELSE /\ slot.file'.called
                /\ IF phase' = "Retry"
                   THEN slot.file'.result = "error" /\ slot.file'.disk = slot.file.disk
                   ELSE slot.file'.result = "saved" /\ slot.file'.disk = "new"]_vars
SlotSerializationFailureKeepsFile ==
    [][(UpdateSlotFile(TRUE) /\ slot.file.writable /\ phase = "Loaded") =>
        slot.file'.disk = slot.file.disk /\ phase' = "Retry"]_vars

BackupRespectsDestination ==
    [][RecoverDisplaced =>
        CASE csv.file # "missing" -> csv'.file = csv.file /\ csv'.outcome = "noop"
          [] csv.backup = "directory" -> csv'.file = "missing" /\ csv'.outcome = "error"
          [] csv.backup = "regular" -> csv'.file = "old" /\ csv'.outcome = "restored"
          [] OTHER -> csv'.file = "missing" /\ csv'.outcome = "noop"]_vars
ExclusiveCreation ==
    [][CreateIfAbsent =>
        CASE csv.file # "missing" -> csv'.file = csv.file /\ csv'.outcome = "stale"
          [] csv.backup = "directory" -> csv'.file = csv.file /\ csv'.outcome = "error"
          [] OTHER -> csv'.file = "new" /\ csv'.outcome = "saved"]_vars

SwapSettles ==
    (scenario = "Swap" /\ phase \in {"Compared", "Moved", "Verified"})
        ~> (phase \in {"Returned", "Interrupted"})
SwapReturns == WF_vars(AdvanceSwap /\ Next) => SwapSettles
FlowSwapReturns == WF_vars(AdvanceSwap /\ FlowNext) => SwapSettles

\* Generations are bounded only in Live. Once stopping, the finite worker and ACK
\* queues must drain even if every I/O attempt fails.
DrainShutdown == phase = "Stopping" ~> (phase = "Joined" /\ queue.acks = <<>>)
ShutdownProgress == WF_vars(Next) => DrainShutdown
FlowShutdownProgress == WF_vars(FlowNext) => DrainShutdown
====
