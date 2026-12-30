---- MODULE LabAndNotices ----
EXTENDS Naturals, FiniteSets

CONSTANT AllowCopyLoss
VARIABLES lab, copy, tpl
vars == <<lab, copy, tpl>>

\* Each initial state selects one scenario. Asset strings encode the
\* coherent pair on disk or in memory: empty, image only, image + compass.
Init ==
    \E scenario \in {"lab", "replace", "copy", "template", "search", "guide",
                    "price", "toggle", "route", "interrupted", "batch"}:
      LET old == scenario = "replace"
          initial == IF old THEN "old pair" ELSE "empty"
      IN
        /\ lab = [run |-> scenario \in {"lab", "replace"}, phase |-> "idle",
                   token |-> 0, away |-> FALSE, lastSequence |-> 0,
                   hasImage |-> FALSE, valid |-> FALSE, confirmed |-> FALSE,
                   retries |-> 4, failure |-> "none", reason |-> "none",
                   preview |-> FALSE, uiPreview |-> FALSE, authorized |-> FALSE,
                   initial |-> initial, disk |-> initial, assets |-> initial, loaded |-> TRUE,
                   badPublish |-> FALSE, badApply |-> FALSE,
                   generated |-> FALSE, entered |-> FALSE, gap |-> FALSE, pathChanged |-> FALSE,
                   tracker |-> "none", current |-> 0, visits |-> {},
                   awaitingName |-> FALSE, revision |-> 0,
                   stamp |-> <<0, 0>>, uiImage |-> old, uiCurrent |-> 0,
                   recovery |-> IF scenario = "interrupted" THEN "pending" ELSE "off",
                   pendingImage |-> scenario = "interrupted", compassFile |-> "new",
                   readCompass |-> "none",
                   route |-> [phase |-> IF scenario = "route" THEN "start" ELSE "off",
                             exits |-> {}, selected |-> 0, marks |-> {}, placed |-> FALSE]]
        /\ copy = [run |-> scenario \in {"copy", "toggle"}, stale |-> TRUE, visible |-> FALSE,
                    enabled |-> TRUE, toggle |-> scenario = "toggle", reenabled |-> FALSE,
                    kept |-> "none", price |-> scenario = "price", issued |-> 0,
                    current |-> 0, replies |-> {}, fetching |-> FALSE, error |-> FALSE, cached |-> 0,
                    awaiting |-> FALSE, work |-> "none",
                    guide |-> scenario = "guide", scan |-> "idle", resolution |-> "idle",
                    digest |-> "unchecked", backup |-> FALSE, metadataRemoved |-> FALSE,
                    retried |-> FALSE, resetError |-> "none",
                    batch |-> [phase |-> IF scenario = "batch" THEN "start" ELSE "off",
                               kind |-> "none", files |-> {1, 2}, metadata |-> {1, 2},
                               fixed |-> {}, pending |-> {}, backups |-> {}],
                    fileNotices |-> FALSE, plainPublications |-> 0]
        /\ tpl = [run |-> scenario = "template", search |-> scenario = "search",
                   readAt |-> 0, savedAt |-> 0, result |-> "none", strings |-> "original",
                   recovered |-> FALSE, failed |-> FALSE, notices |-> 0, now |-> 0, deadline |-> 0,
                   lastTouch |-> 0, stage |-> "idle", revision |-> 0,
                   disk |-> 0, readRev |-> 0, readContent |-> 0, saveRev |-> 0,
                   readArrived |-> FALSE, saveArrived |-> FALSE,
                   applied |-> 0, cache |-> 0, early |-> FALSE]

\* Drop worker locals after their last use, retaining the reason through Pending.
L(n) ==
    /\ lab' = IF n.phase \in {"browser", "away"} THEN n
              ELSE [n EXCEPT !.retries = 0, !.lastSequence = 0,
                    !.failure = IF n.phase \in {"pending result", "pending"} THEN @ ELSE "none",
                    !.reason = IF n.phase \in {"pending result", "pending"} THEN @ ELSE "none"]
    /\ UNCHANGED <<copy, tpl>>
C(n) == copy' = n /\ UNCHANGED <<lab, tpl>>

OpenBrowser ==
    /\ lab.run /\ lab.phase = "idle"
    /\ L([lab EXCEPT !.phase = "browser", !.token = 1, !.retries = 4])

ObserveAway ==
    /\ lab.run /\ lab.phase = "browser" /\ lab.token = 1
    /\ L([lab EXCEPT !.phase = "away", !.away = TRUE])

Polling == lab.phase = "away" /\ lab.away
Pending(n) == [n EXCEPT !.phase = "pending result", !.reason = n.failure]
EndPoll(n) == IF n.hasImage THEN Pending(n) ELSE [n EXCEPT !.phase = "return result"]

\* A new sequence can be inspected on the last foreground observation too.
ReadImage ==
    /\ Polling /\ ~lab.hasImage /\ lab.lastSequence # 1
    /\ LET n == [lab EXCEPT !.hasImage = TRUE, !.lastSequence = 1]
       IN L(n) \/ L(Pending(n))

ReadCompass ==
    /\ Polling /\ lab.hasImage
    /\ L([lab EXCEPT !.phase = "compass staged", !.valid = TRUE,
                      !.lastSequence = lab.lastSequence + 1])

\* One failed compass followed by a possible fresh valid copy.
FailCompass ==
    /\ Polling /\ lab.hasImage /\ lab.lastSequence = 1
    /\ \E reason \in {"download", "invalid"}:
        LET n == [lab EXCEPT !.failure = reason, !.lastSequence = 2]
        IN L(n) \/ L(Pending(n))

\* Open/Read leaves the changed sequence unconsumed. The budget is shared.
BusyOnReturn ==
    /\ Polling
    /\ L(IF lab.retries > 0 THEN [lab EXCEPT !.retries = @ - 1]
         ELSE EndPoll(lab))

\* Unchanged sequence, no usable content, or consumed TooLarge.
ReturnToGame ==
    /\ Polling
    /\ L(EndPoll(lab))

FinishWatch ==
    /\ lab.run /\ lab.phase \in {"browser", "away"}
    /\ L(IF lab.hasImage THEN Pending(lab) ELSE [lab EXCEPT !.phase = "finished"])

ApplyPending ==
    /\ lab.phase = "pending result" /\ lab.token = 1
    /\ L([lab EXCEPT !.phase = "pending", !.preview = TRUE, !.revision = @ + 1,
                      !.badApply = @ \/ lab.token # 1])

DecideImage ==
    /\ lab.phase = "pending"
    /\ \E clicked \in {1, 2}, confirm \in BOOLEAN:
        IF clicked # lab.token THEN L(lab)
        ELSE L([lab EXCEPT !.preview = FALSE, !.revision = @ + 1,
                !.badApply = @ \/ clicked # lab.token,
                !.confirmed = confirm, !.token = IF confirm THEN 1 ELSE 0,
                !.phase = IF confirm THEN "image staged" ELSE "done"])

LockForImport ==
    /\ lab.phase \in {"image staged", "compass staged"}
    /\ lab.token = 1
    /\ L([lab EXCEPT !.phase = IF lab.valid THEN "compass locked" ELSE "image locked",
                      !.authorized = lab.token = 1])

\* Successful publish and Saved enqueue under the same mutex. Disconnect
\* can revoke ownership after lock acquisition without taking that mutex.
Publish ==
    /\ lab.phase \in {"image locked", "compass locked"}
    /\ L([lab EXCEPT !.phase = IF lab.valid THEN "compass result" ELSE "image result",
                      !.disk = IF lab.valid THEN "pair" ELSE "image",
                      !.badPublish = @ \/ ~lab.authorized, !.authorized = FALSE])

\* A staging error or a failed publish followed by successful rollback keeps
\* the original disk pair. SaveFailed invalidates cached assets before a reload.
FailPublish ==
    /\ lab.phase \in {"image staged", "compass staged", "image locked", "compass locked"}
    /\ L([lab EXCEPT !.phase = "save failed", !.authorized = FALSE])

ApplySaveFailure ==
    /\ lab.phase = "save failed" /\ lab.token = 1
    /\ L([lab EXCEPT !.phase = "done", !.token = 0, !.loaded = FALSE,
                     !.assets = "empty", !.tracker = "none", !.current = 0,
                     !.awaitingName = FALSE, !.visits = {}, !.revision = @ + 1])

\* Crash after compass replacement, before the pending PNG becomes live.
\* read_snapshot suppresses the compass if recovery itself fails.
RecoverPair ==
    /\ lab.recovery = "pending"
    /\ \E ok \in BOOLEAN:
         L([lab EXCEPT !.recovery = IF ok THEN "restored" ELSE "blocked",
                        !.pendingImage = ~ok, !.compassFile = IF ok THEN "old" ELSE @,
                        !.readCompass = IF ok THEN "old" ELSE "none"])

CancelImport ==
    /\ lab.run /\ lab.token = 1
    /\ L([lab EXCEPT !.token = 0, !.assets = "empty", !.loaded = FALSE,
                      !.preview = FALSE, !.generated = FALSE, !.entered = FALSE,
                      !.tracker = "none", !.current = 0, !.visits = {},
                      !.awaitingName = FALSE, !.revision = @ + 1,
                      !.phase = IF @ \in {"browser", "away", "pending"} THEN "done" ELSE @])

RejectStaged ==
    /\ lab.token = 0 /\ lab.phase \in {"image staged", "compass staged"}
    /\ L([lab EXCEPT !.phase = "done"])

ApplyImport ==
    /\ lab.phase \in {"image result", "compass result"}
    /\ lab.token = 1
    /\ L([lab EXCEPT !.phase = "finished", !.assets = lab.disk,
                      !.tracker = "none", !.current = 0, !.visits = {},
                      !.awaitingName = FALSE, !.loaded = TRUE, !.revision = @ + 1,
                      !.badApply = @ \/ lab.token # 1])

ApplyReturn ==
    /\ lab.phase = "return result" /\ lab.token = 1
    /\ L([lab EXCEPT !.phase = "done", !.token = 0,
                      !.badApply = @ \/ lab.token # 1])

ApplyFinished ==
    /\ lab.phase = "finished" /\ lab.token = 1
    /\ L([lab EXCEPT !.phase = "done", !.token = 0,
                      !.badApply = @ \/ lab.token # 1])

DropStaleResult ==
    /\ lab.token = 0
    /\ lab.phase \in {"image result", "compass result", "return result",
                      "pending result", "save failed", "finished"}
    /\ L([lab EXCEPT !.phase = "done"])

\* One uncontested reload after cancellation. The mutex excludes
\* reading a partly published pair. There is no competing load result.
Reload ==
    /\ lab.run /\ lab.phase = "done" /\ ~lab.loaded
    /\ L([lab EXCEPT !.assets = lab.disk, !.loaded = TRUE, !.revision = @ + 1])

\* One generated room and one matching entered name, with no prior visit.
\* Tracker::start replays available area/name, like the event handlers.
GenerateRoom ==
    /\ lab.run /\ lab.assets \in {"pair", "old pair"} /\ ~lab.generated
    /\ L([lab EXCEPT !.generated = TRUE,
                      !.awaitingName = lab.tracker # "none", !.revision = @ + 1])

EnterRoom ==
    /\ lab.run /\ lab.generated /\ ~lab.entered
    /\ L([lab EXCEPT !.entered = TRUE, !.awaitingName = FALSE, !.revision = @ + 1,
                      !.current = IF lab.awaitingName THEN 1 ELSE @,
                      !.visits = IF lab.awaitingName THEN {1} ELSE @])

IgnoreName ==
    /\ lab.run /\ ~lab.awaitingName
    /\ UNCHANGED vars

RebuildTracker ==
    /\ lab.run /\ lab.assets \in {"pair", "old pair"} /\ lab.tracker = "none"
    /\ L([lab EXCEPT !.tracker = "pair", !.revision = @ + 1,
                      !.awaitingName = lab.generated /\ ~lab.entered,
                      !.current = IF lab.entered THEN 1 ELSE 0,
                      !.visits = IF lab.entered THEN {1} ELSE {}])

\* Changing log path, resuming, or disconnecting without an import, forgets the area and the
\* tracker. The assets and a running import stay. One gap per trace,
\* after an area: before one, the reset only bumps the revision.
ResetLocation ==
    /\ lab.run /\ lab.generated /\ ~lab.gap
    /\ \E changed \in BOOLEAN:
        L([lab EXCEPT !.pathChanged = changed, !.gap = TRUE,
                      !.generated = FALSE, !.entered = FALSE,
                      !.tracker = "none", !.current = 0, !.visits = {},
                      !.awaitingName = FALSE, !.revision = @ + 1])

\* Successful LabWindow::sync with a fixed UTC day and no placement error.
RefreshSnapshot ==
    /\ lab.run /\ lab.stamp # <<lab.revision, 0>>
    /\ L([lab EXCEPT !.stamp = <<lab.revision, 0>>,
                      !.uiPreview = lab.preview, !.uiImage = lab.preview \/ lab.assets # "empty",
                      !.uiCurrent = IF lab.preview THEN 0 ELSE lab.current])

\* The last trial has exits into zero, one or two identically named rooms.
\* Exit 4 is the next trial. Its exit to room 3 cannot be used for recovery.
Layouts == {{2, 4}, {2, 3, 4}, {4}}
Route(r) == L([lab EXCEPT !.route = r])
r == lab.route
StartTrial(exits) ==
    /\ r.phase = "start" /\ exits \in Layouts
    /\ Route([r EXCEPT !.phase = "trial", !.exits = exits, !.selected = 1, !.marks = {1}])

LostRoom ==
    /\ r.phase = "trial"
    /\ Route([r EXCEPT !.phase = "lost", !.selected = 0])

FindRoom ==
    /\ r.phase = "lost"
    /\ LET candidates == r.exits \cap {2, 3}
           one == IF Cardinality(candidates) = 1 THEN CHOOSE i \in candidates : TRUE ELSE 0
       IN Route([r EXCEPT !.phase = "found", !.selected = one,
                          !.marks = IF one = 0 THEN @ ELSE @ \cup {one}])

PlaceRoom(i) ==
    /\ r.phase = "found" /\ i \in 1..5
    /\ LET valid == i \in {2, 3}
       IN Route([r EXCEPT !.phase = "placed", !.placed = valid,
                          !.selected = IF valid THEN i ELSE @,
                          !.marks = IF valid THEN (@ \ {r.selected}) \cup {i} ELSE @])

\* Re-enter with the same name and seed, then return to the plaza.
Backtrack ==
    /\ r.phase = "placed" /\ r.selected # 0
    /\ Route([r EXCEPT !.phase = "backtrack",
         !.selected = CHOOSE i \in r.marks : i \in {2, 3}])

EnterPlaza ==
    /\ r.phase \in {"placed", "backtrack"}
    /\ Route([r EXCEPT !.phase = "plaza", !.selected = 1, !.marks = {1}])

\* One stale act and one stable plain file-notice key. Recheck does not
\* acknowledge a choice. Completion acknowledges both success and failure.
Reconcile(n, completed, stale) ==
    LET waiting == n.awaiting /\ ~completed IN
        [n EXCEPT !.stale = stale, !.awaiting = waiting,
                  !.visible = n.enabled /\ stale /\ ~waiting, !.fileNotices = ~n.toggle,
                  !.plainPublications = @ + (IF n.fileNotices \/ n.toggle THEN 0 ELSE 1)]

DisableGuide ==
    /\ copy.toggle /\ copy.enabled /\ ~copy.reenabled
    /\ C([copy EXCEPT !.enabled = FALSE, !.visible = FALSE])

EnableGuide ==
    /\ copy.toggle /\ ~copy.enabled
    /\ C([copy EXCEPT !.enabled = TRUE, !.reenabled = TRUE])

RecheckFiles ==
    /\ copy.run /\ copy.work # "lost"
    /\ C(Reconcile(copy, FALSE, copy.stale))

ChooseCopy ==
    /\ copy.run /\ copy.visible
    /\ C([copy EXCEPT !.visible = FALSE, !.awaiting = TRUE, !.work = "pending"])

CompleteCopy ==
    /\ copy.run /\ copy.work = "pending"
    /\ \E stale \in BOOLEAN:
        C(Reconcile([copy EXCEPT !.work = "none"], TRUE, stale))

\* Fault injection: the action send fails after choose() changes the queue.
\* The live channels are unbounded. Receiver loss ends this pump.
LoseCopyWork ==
    /\ copy.run /\ AllowCopyLoss /\ copy.visible
    /\ C([copy EXCEPT !.visible = FALSE, !.awaiting = TRUE, !.work = "lost"])

\* A worker accepted the choice but no completion reaches the queue.
LoseCopyResult ==
    /\ copy.run /\ AllowCopyLoss /\ copy.work = "pending"
    /\ C([copy EXCEPT !.work = "lost"])


\* One price group, at most two batches. Cancel drops the pending request,
\* while its background result may still arrive after a new request.
StartPrice ==
    /\ copy.price /\ copy.current = 0 /\ copy.issued < 2
    /\ \E notify \in BOOLEAN:
         C([copy EXCEPT !.issued = @ + 1, !.current = copy.issued + 1,
                         !.replies = @ \cup {copy.issued + 1}, !.fetching = notify])

CancelPrice ==
    /\ copy.price /\ copy.current # 0
    /\ C([copy EXCEPT !.current = 0, !.fetching = FALSE])

PriceReply(id, outcome, visible) ==
    /\ copy.price /\ id \in copy.replies
    /\ LET accepted == copy.current = id
           fresh == accepted /\ outcome = "prices"
       IN C([copy EXCEPT !.replies = @ \ {id},
                     !.current = IF accepted THEN 0 ELSE @,
                     !.cached = IF fresh THEN id ELSE @,
                     !.fetching = ~accepted /\ @,
                     !.error = IF fresh THEN FALSE ELSE @ \/ (accepted /\ outcome = "failed" /\ visible)])

FinishPrice ==
    \E id \in copy.replies, outcome \in {"prices", "unchanged", "failed"}, visible \in BOOLEAN :
        PriceReply(id, outcome, visible)

\* The clock uses 150 ms ticks. One search-file touch at tick 0 may be
\* followed by another at tick 1. A separate calibration save can acquire
\* the store before or after the watcher read. Their UI deliveries race.
T(n) == tpl' = n /\ UNCHANGED <<lab, copy>>

TouchSearch ==
    /\ tpl.run
    /\ \/ tpl.stage = "idle" /\ tpl.now = 0
       \/ tpl.stage = "quiet" /\ tpl.now = 1 /\ tpl.lastTouch = 0
    /\ T([tpl EXCEPT !.deadline = tpl.now + 2, !.lastTouch = tpl.now,
                      !.stage = "quiet"])

TickQuiet ==
    /\ tpl.run /\ tpl.stage = "quiet" /\ tpl.now < tpl.deadline
    /\ T([tpl EXCEPT !.now = @ + 1])

PublishSearchReload ==
    /\ tpl.run /\ tpl.stage = "quiet" /\ tpl.now >= tpl.deadline
    /\ T([tpl EXCEPT !.stage = "search sent",
                      !.early = tpl.now < tpl.lastTouch + 2])

ReadTemplates ==
    /\ tpl.run /\ tpl.stage = "search sent"
    /\ T([tpl EXCEPT !.stage = "templates read", !.revision = @ + 1,
                      !.readRev = tpl.revision + 1, !.readContent = tpl.disk])

SaveCalibration ==
    /\ tpl.run /\ tpl.saveRev = 0
    /\ T([tpl EXCEPT !.disk = 1, !.revision = @ + 1, !.saveRev = tpl.revision + 1])

ApplyTemplate(n, revision, content) ==
    IF revision > tpl.applied
    THEN [n EXCEPT !.applied = revision, !.cache = content]
    ELSE n

ReceiveWatchTemplates ==
    /\ tpl.run /\ tpl.stage = "templates read" /\ ~tpl.readArrived
    /\ T(ApplyTemplate([tpl EXCEPT !.readArrived = TRUE], tpl.readRev, tpl.readContent))

ReceiveSavedTemplates ==
    /\ tpl.run /\ tpl.saveRev # 0 /\ ~tpl.saveArrived
    /\ T(ApplyTemplate([tpl EXCEPT !.saveArrived = TRUE], tpl.saveRev, 1))

\* ResetCopy carries the digest taken when the notice was created.
\* The copies lock protects the check and the subsequent backup/metadata write.
KeepCopy(available) ==
    /\ copy.guide /\ copy.digest = "unchecked" /\ copy.scan = "idle"
    /\ copy.kept = "none" /\ ~copy.retried
    /\ C([copy EXCEPT !.kept = IF available THEN "saved" ELSE "error",
                      !.stale = ~available])

\* reset_broken_guide re-reads on every click. A broken first act can
\* conceal a conflict between the pack's first act and the user's second.
b == copy.batch
Batch(next) == C([copy EXCEPT !.batch = next])
BrokenActs(s) ==
    CASE s.kind = "conflict" -> {}
      [] s.kind = "latent" /\ 1 \in s.files -> {1}
      [] OTHER -> s.files \ s.fixed

InspectBroken(kind) ==
    /\ b.phase = "start" /\ kind \in {"both", "latent", "conflict"}
    /\ Batch([b EXCEPT !.kind = kind,
              !.phase = IF kind = "conflict" THEN "refused" ELSE "choice"])

\* A user may fix one file between receiving the notice and acting on it.
ReviewBroken(fixed) ==
    /\ b.phase = "choice" /\ (fixed = 0 \/ (b.kind = "both" /\ fixed \in BrokenActs(b)))
    /\ LET now == [b EXCEPT !.fixed = IF fixed = 0 THEN @ ELSE @ \cup {fixed}]
           targets == BrokenActs(now)
       IN Batch([now EXCEPT !.pending = targets,
                  !.phase = IF targets = {} THEN "done" ELSE "reset"])

DismissBroken ==
    /\ b.phase = "choice" /\ Batch([b EXCEPT !.phase = "dismissed"])

ResetAct(i, conflict) ==
    /\ b.phase = "reset" /\ i \in b.pending /\ \A j \in b.pending : i <= j
    /\ IF conflict
       THEN Batch([b EXCEPT !.phase = "choice", !.pending = {}])
       ELSE Batch([b EXCEPT !.phase = IF b.pending = {i} THEN "recheck" ELSE "reset",
                   !.pending = @ \ {i}, !.files = @ \ {i}, !.metadata = @ \ {i},
                   !.backups = @ \cup {i}])

RecheckBatch ==
    /\ b.phase = "recheck"
    /\ Batch([b EXCEPT !.phase = IF BrokenActs(b) = {} THEN "done" ELSE "choice"])

BatchWork == RecheckBatch \/ \E i \in 1..2, conflict \in BOOLEAN : ResetAct(i, conflict)
BatchStep ==
    /\ b.phase # "off"
    /\ \/ \E kind \in {"both", "latent", "conflict"} : InspectBroken(kind)
       \/ \E fixed \in 0..2 : ReviewBroken(fixed)
       \/ DismissBroken \/ BatchWork

BatchKeepsOtherActs ==
    b.phase # "off" =>
        /\ b.metadata = b.files /\ b.backups = {1, 2} \ b.files
        /\ b.fixed \subseteq b.files
        /\ (b.phase = "done" => BrokenActs(b) = {})
        /\ (b.kind = "conflict" => b.files = {1, 2} /\ b.phase = "refused")

BatchFollowsReview ==
    [][(b.phase # "off" /\ b'.files # b.files) =>
         /\ b.phase = "reset" /\ b'.files \subseteq b.files
         /\ b.files \ b'.files = {IF 1 \in b.pending THEN 1 ELSE 2}
         /\ b.files \ b'.files \subseteq BrokenActs(b)]_vars

BatchReturns ==
    WF_vars(b.phase \in {"reset", "recheck"} /\ BatchStep) =>
        ((b.phase \in {"reset", "recheck"}) ~> (b.phase \in {"choice", "done"}))

CheckCopy ==
    /\ copy.guide /\ copy.kept = "none" /\ copy.digest = "unchecked" /\ copy.scan = "idle"
    /\ \E digest \in {"match", "changed", "unreadable"}:
        C([copy EXCEPT !.digest = digest])

RetryCopy ==
    /\ copy.guide /\ copy.digest = "changed" /\ ~copy.retried
    /\ C([copy EXCEPT !.digest = "unchecked", !.retried = TRUE])

CanBackup == copy.guide /\ copy.digest = "match" /\ ~copy.backup /\ copy.resetError = "none"

BackupConflict ==
    /\ CanBackup
    /\ C([copy EXCEPT !.resetError = "conflict"])

BackupCopy ==
    /\ CanBackup
    /\ C([copy EXCEPT !.backup = TRUE])

CommitCopy == copy.guide /\ copy.backup /\ ~copy.metadataRemoved /\ copy.resetError = "none"

\* persist_noclobber can fail, and cleanup can fail after a successful restore.
RollbackCopy ==
    /\ CommitCopy
    /\ \E outcome \in {"restored", "restore failed", "cleanup failed"}:
        C([copy EXCEPT !.resetError = outcome, !.backup = outcome # "restored"])

RemoveMetadata ==
    /\ CommitCopy
    /\ C([copy EXCEPT !.metadataRemoved = TRUE])

ScanGuide ==
    /\ copy.guide /\ copy.kept = "none" /\ ~copy.retried /\ copy.digest = "unchecked" /\ copy.scan = "idle"
    /\ \E issue \in {"missing dir", "missing entry", "dir error", "entry error"}:
        C([copy EXCEPT !.scan = issue,
          !.resolution = IF issue \in {"missing dir", "missing entry"}
                         THEN "continue" ELSE "ReadBlocked"])

\* Relative timestamps: 1 before save, 2 equal, 3 later. A read can
\* already be queued when SearchSaved is processed. One follow-up recovery.
ReadSearch ==
    /\ tpl.search /\ tpl.readAt = 0
    /\ \E at \in 1..3, value \in {"original", "external", "error"}:
        /\ tpl.savedAt = 0 \/ at >= tpl.savedAt
        /\ T([tpl EXCEPT !.readAt = at, !.result = value])

ReloadSearch(n, value) ==
    IF ~n.failed /\ value = n.strings THEN n
    ELSE [n EXCEPT !.failed = value = "error", !.notices = @ + 1,
                    !.strings = IF value = "error" THEN @ ELSE value]

ReceiveSave ==
    /\ tpl.search /\ tpl.savedAt = 0
    /\ T(ReloadSearch([tpl EXCEPT !.savedAt = 2], "saved"))

ReceiveSearch ==
    /\ tpl.search /\ tpl.result # "none"
    /\ LET n == [tpl EXCEPT !.result = "none"]
       IN T(IF tpl.readAt < tpl.savedAt THEN n ELSE ReloadSearch(n, tpl.result))

RecoverSearch ==
    /\ tpl.search /\ tpl.failed /\ ~tpl.recovered
    /\ T(ReloadSearch([tpl EXCEPT !.recovered = TRUE], tpl.strings))

Wait == UNCHANGED vars

Next ==
    \/ BatchStep
    \/ CheckCopy \/ RetryCopy \/ BackupConflict \/ BackupCopy \/ RollbackCopy \/ RemoveMetadata \/ ScanGuide
    \/ ReadSearch \/ ReceiveSave \/ ReceiveSearch \/ RecoverSearch
    \/ OpenBrowser \/ ObserveAway \/ ReadImage \/ ReadCompass
    \/ LockForImport \/ Publish \/ FailPublish \/ ApplySaveFailure \/ RecoverPair
    \/ CancelImport \/ RejectStaged
    \/ \E exits \in Layouts : StartTrial(exits)
    \/ LostRoom \/ FindRoom \/ Backtrack \/ EnterPlaza
    \/ \E i \in 1..5 : PlaceRoom(i)
    \/ DisableGuide \/ EnableGuide
    \/ StartPrice \/ FinishPrice \/ CancelPrice
    \/ \E available \in BOOLEAN : KeepCopy(available)
    \/ ApplyImport \/ ApplyReturn \/ ApplyFinished \/ ApplyPending \/ DecideImage
    \/ FailCompass \/ BusyOnReturn \/ ReturnToGame
    \/ DropStaleResult \/ FinishWatch \/ Reload
    \/ GenerateRoom \/ EnterRoom \/ IgnoreName \/ RebuildTracker \/ ResetLocation \/ RefreshSnapshot
    \/ RecheckFiles \/ ChooseCopy \/ CompleteCopy \/ LoseCopyWork \/ LoseCopyResult
    \/ TouchSearch \/ TickQuiet \/ PublishSearchReload \/ ReadTemplates
    \/ SaveCalibration \/ ReceiveWatchTemplates \/ ReceiveSavedTemplates \/ Wait

PublishWasAuthorized == ~lab.badPublish
OnlyCurrentImportApplies == ~lab.badApply

\* A finished import must not keep a token that a later message could match.
FinishedImportReleasesToken == lab.phase = "done" => lab.token = 0

\* A successful compass result means both files have been published.
CompassResultHasPublishedPair ==
    lab.phase = "compass result" => lab.disk = "pair"

\* An accepted reload must install the assets from its disk snapshot.
ReloadInstallsDiskSnapshot ==
    [][Reload => lab.assets' = lab.disk]_vars

TrackerMatchesCompass ==
    /\ lab.tracker # "none" => lab.assets \in {"pair", "old pair"}
    /\ (lab.current # 0) => lab.current \in lab.visits
    /\ lab.awaitingName => lab.tracker # "none" /\ lab.generated /\ ~lab.entered

\* A generated room must start the name wait when a tracker exists.
TrackerAwaitsNameForGeneratedRoom ==
    (lab.tracker # "none" /\ lab.generated /\ ~lab.entered) => lab.awaitingName

\* In this one-room scenario, entry selects the matching room and records its visit.
TrackedRoomMatchesEntry ==
    LET matched == lab.tracker # "none" /\ lab.entered
    IN /\ matched => lab.current = 1
       /\ (1 \in lab.visits) => matched

\* After a log gap the last room is unknown until the next generated area.
NoRoomBeforeGeneratedArea ==
    ~lab.generated => lab.current = 0 /\ lab.visits = {}

CurrentStampMatchesSnapshot ==
    lab.stamp = <<lab.revision, 0>> =>
        /\ lab.uiPreview = lab.preview
        /\ lab.uiImage = (lab.preview \/ lab.assets # "empty")
        /\ lab.uiCurrent = (IF lab.preview THEN 0 ELSE lab.current)
CopyWaitHasWork == copy.awaiting => copy.work = "pending"
ChoiceHiddenWhileWaiting == copy.awaiting => ~copy.visible

\* Register pending copy work so a recheck cannot show the choice again.
PendingCopyRequiresAwaitingResult ==
    copy.work = "pending" => copy.awaiting

StableFileNoticePublishedOnce == copy.plainPublications <= 1
SearchReloadWaitsForQuiet == ~tpl.early
TemplateSnapshotMatchesReadOrder ==
    tpl.readRev # 0 => tpl.readContent =
        (IF tpl.saveRev # 0 /\ tpl.saveRev < tpl.readRev THEN 1 ELSE 0)

\* A completed watcher read must carry a nonzero revision.
CompletedWatcherReadHasRevision ==
    tpl.stage = "templates read" => tpl.readRev > 0

NewestDeliveredTemplatesStayApplied ==
    LET watchRev == IF tpl.readArrived THEN tpl.readRev ELSE 0
        savedRev == IF tpl.saveArrived THEN tpl.saveRev ELSE 0
    IN /\ tpl.applied = (IF watchRev > savedRev THEN watchRev ELSE savedRev)
       /\ tpl.cache = (IF watchRev > savedRev THEN tpl.readContent
                       ELSE IF savedRev # 0 THEN 1 ELSE 0)
StagedFilesStayLive ==
    /\ lab.disk # lab.initial => lab.hasImage /\
        ((lab.disk = "pair" /\ lab.valid) \/ (lab.disk = "image" /\ lab.confirmed))
    /\ lab.loaded /\ lab.disk = lab.initial => lab.assets = lab.initial
    /\ lab.phase \in {"pending result", "pending"} =>
        lab.hasImage /\ lab.reason = lab.failure /\ lab.disk = lab.initial
    /\ lab.preview = (lab.phase = "pending")
    /\ lab.phase = "pending" => lab.token = 1
    /\ lab.phase = "return result" => ~lab.hasImage
    /\ lab.phase = "browser" => lab.retries = 4
    /\ lab.phase = "image result" => lab.confirmed /\ lab.disk = "image"

ImportTransitions ==
    [][ /\ ApplyImport => lab'.assets = lab.disk /\ lab'.loaded /\ lab'.token = 1
        /\ ReturnToGame => lab'.phase = (IF lab.hasImage THEN "pending result" ELSE "return result")
        /\ FinishWatch => lab.phase \in {"browser", "away"} /\
             lab'.phase = (IF lab.hasImage THEN "pending result" ELSE "finished")
        /\ BusyOnReturn =>
             IF lab.retries > 0 THEN lab'.phase = "away" /\ lab'.retries + 1 = lab.retries
                                      /\ lab'.lastSequence = lab.lastSequence
             ELSE lab'.phase = (IF lab.hasImage THEN "pending result" ELSE "return result")
        /\ lab.phase = "pending" /\ lab'.phase # "pending" =>
             DecideImage \/ CancelImport ]_vars

LocationResetKeepsImport ==
    [][ResetLocation => /\ ~lab'.generated /\ ~lab'.entered /\ lab'.tracker = "none"
                         /\ UNCHANGED <<lab.assets, lab.token, lab.phase, lab.preview>>]_vars

CopyRequiresMatchingDigest ==
    /\ copy.backup => copy.digest = "match"
    /\ copy.metadataRemoved => copy.backup

FailedResetProtectsCopy ==
    copy.resetError # "none" =>
        /\ ~copy.metadataRemoved /\ copy.digest = "match"
        /\ copy.backup = (copy.resetError \in {"restore failed", "cleanup failed"})

RetryRechecksDigest ==
    [][RetryCopy => copy'.retried /\ copy'.digest = "unchecked" /\ ~copy'.backup]_vars

ScanReportsIoErrors ==
    copy.scan # "idle" =>
        (IF copy.scan \in {"dir error", "entry error"}
         THEN copy.resolution = "ReadBlocked" ELSE copy.resolution = "continue")

SearchDelivery ==
    [][ /\ ReceiveSave => tpl'.savedAt = 2 /\ tpl'.strings = "saved" /\ ~tpl'.failed
        /\ ReceiveSearch =>
            IF tpl.savedAt > tpl.readAt THEN UNCHANGED <<tpl.strings, tpl.failed, tpl.notices>>
            ELSE /\ tpl'.strings = (IF tpl.result = "error" THEN tpl.strings ELSE tpl.result)
                 /\ tpl'.failed = (tpl.result = "error")
                 /\ tpl'.notices = tpl.notices +
                     (IF tpl.result = tpl.strings /\ ~tpl.failed THEN 0 ELSE 1)
        /\ RecoverSearch => ~tpl'.failed /\ tpl'.strings = tpl.strings
                            /\ tpl'.notices = tpl.notices + 1 ]_vars
SaveFailureRetainsDisk ==
    [][ /\ FailPublish => lab'.disk = lab.initial /\ ~lab'.authorized
        /\ ApplySaveFailure => lab'.token = 0 /\ ~lab'.loaded /\ lab'.assets = "empty"
                              /\ lab'.tracker = "none" /\ lab'.disk = lab.initial ]_vars

RecoveryNeverMixesGenerations ==
    /\ lab.recovery = "blocked" => lab.pendingImage /\ lab.readCompass = "none"
    /\ lab.recovery = "restored" =>
       (~lab.pendingImage /\ lab.compassFile = "old" /\ lab.readCompass = "old")

TrialRecoveryIsUnique ==
    /\ r.phase = "found" =>
           r.selected = (IF r.exits = {2, 4} THEN 2 ELSE 0)
    /\ (r.selected # 0 => r.selected \in r.marks)
    /\ r.phase = "plaza" => r.marks = {1} /\ r.selected = 1

ManualPlacementAndSeed ==
    [][ /\ (\A i \in 1..5 : PlaceRoom(i) =>
             IF i \in {2, 3} THEN r'.placed /\ r'.selected = i /\ r'.marks = {1, i}
             ELSE ~r'.placed /\ UNCHANGED <<r.selected, r.marks>>)
        /\ Backtrack => UNCHANGED <<r.selected, r.marks>> ]_vars

KeepRetainsUserCopy ==
    copy.kept # "none" =>
        (~copy.backup /\ ~copy.metadataRemoved /\ copy.stale = (copy.kept = "error"))

DisabledHidesChoices == ~copy.enabled => ~copy.visible

PriceNoticesMatchRequest ==
    /\ copy.fetching => copy.current \in copy.replies
    /\ copy.current # 0 => copy.current = copy.issued /\ copy.current \in copy.replies

PriceResultIsolation ==
    [][ /\ CancelPrice => ~copy'.fetching /\ UNCHANGED <<copy.cached, copy.error>>
        /\ (\A id \in copy.replies, outcome \in {"prices", "failed", "unchanged"}, visible \in BOOLEAN :
            PriceReply(id, outcome, visible) =>
              IF id # copy.current
              THEN UNCHANGED <<copy.cached, copy.error, copy.fetching, copy.current>>
              ELSE /\ ~copy'.fetching /\ copy'.current = 0
                   /\ CASE outcome = "prices" -> ~copy'.error /\ copy'.cached = id
                         [] outcome = "failed" /\ visible -> copy'.error /\ copy'.cached = copy.cached
                         [] OTHER -> UNCHANGED <<copy.error, copy.cached>>)]_vars

\* No user response is required while polling or awaiting image approval.
AwaitingResult ==
    \/ lab.phase \in {"pending result", "return result", "image staged", "compass staged",
                      "image locked", "compass locked", "image result", "compass result",
                      "save failed", "finished"}
    \/ copy.awaiting \/ copy.replies # {} \/ CommitCopy
    \/ tpl.result # "none" \/ tpl.stage \in {"quiet", "search sent"}
    \/ (tpl.readRev > 0 /\ ~tpl.readArrived) \/ (tpl.saveRev > 0 /\ ~tpl.saveArrived)
ResultProgress == WF_vars(Next) => (AwaitingResult ~> ~AwaitingResult)
====
