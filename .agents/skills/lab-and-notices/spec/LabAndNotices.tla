---- MODULE LabAndNotices ----
EXTENDS Naturals

CONSTANT AllowCopyLoss
VARIABLES lab, copy, tpl
vars == <<lab, copy, tpl>>

\* Each initial state selects one scenario. Asset strings encode the
\* coherent pair on disk or in memory: empty, image only, image + compass.
Init ==
    \E scenario \in {"lab", "copy", "template"}:
        /\ lab = [run |-> scenario = "lab", phase |-> "idle",
                   token |-> 0, away |-> FALSE, lastSequence |-> 0,
                   hasImage |-> FALSE, authorized |-> FALSE,
                   disk |-> "empty", assets |-> "empty", loaded |-> TRUE,
                   badPublish |-> FALSE, badApply |-> FALSE,
                   generated |-> FALSE, entered |-> FALSE, gap |-> FALSE,
                   tracker |-> "none", current |-> 0, visits |-> {},
                   awaitingName |-> FALSE, revision |-> 0,
                   stamp |-> <<0, 0>>, uiImage |-> FALSE, uiCurrent |-> 0]
        /\ copy = [run |-> scenario = "copy", stale |-> TRUE, visible |-> FALSE,
                    awaiting |-> FALSE, work |-> "none",
                    fileNotices |-> FALSE, plainPublications |-> 0]
        /\ tpl = [run |-> scenario = "template", now |-> 0, deadline |-> 0,
                   lastTouch |-> 0, stage |-> "idle", revision |-> 0,
                   disk |-> 0, readRev |-> 0, readContent |-> 0, saveRev |-> 0,
                   readArrived |-> FALSE, saveArrived |-> FALSE,
                   applied |-> 0, cache |-> 0, early |-> FALSE]

L(n) == lab' = n /\ UNCHANGED <<copy, tpl>>
C(n) == copy' = n /\ UNCHANGED <<lab, tpl>>

OpenBrowser ==
    /\ lab.run /\ lab.phase = "idle"
    /\ L([lab EXCEPT !.phase = "browser", !.token = 1])

ObserveAway ==
    /\ lab.run /\ lab.phase = "browser" /\ lab.token = 1
    /\ L([lab EXCEPT !.phase = "away", !.away = TRUE])

\* Successful reads return one new sequence per clipboard item. A busy
\* clipboard, unchanged sequence, or oversized image leaves this projection unchanged.
ReadImage ==
    /\ lab.run /\ lab.phase = "away" /\ lab.away
    /\ ~lab.hasImage /\ lab.lastSequence # 1
    /\ L([lab EXCEPT !.phase = "image staged", !.lastSequence = 1])

ReadCompass ==
    /\ lab.run /\ lab.phase = "image accepted" /\ lab.away
    /\ lab.hasImage /\ lab.lastSequence # 2
    /\ L([lab EXCEPT !.phase = "compass staged", !.lastSequence = 2])

LockForImport ==
    /\ lab.run /\ lab.phase \in {"image staged", "compass staged"}
    /\ lab.token = 1
    /\ L([lab EXCEPT !.phase = IF lab.phase = "image staged"
                              THEN "image locked" ELSE "compass locked",
                      !.authorized = lab.token = 1])

\* This runs under the guard obtained above. Cancellation stores zero
\* without taking that mutex, so it can run before this successful write.
\* Unlock and enqueue are projected together, with delivery modeled separately.
Publish ==
    /\ lab.run /\ lab.phase \in {"image locked", "compass locked"}
    /\ LET image == lab.phase = "image locked" IN
        L([lab EXCEPT !.phase = IF image THEN "image result" ELSE "compass result",
                      !.disk = IF image THEN "image" ELSE "pair",
                      !.hasImage = TRUE, !.badPublish = @ \/ ~lab.authorized,
                      !.authorized = FALSE])

CancelImport ==
    /\ lab.run /\ lab.token = 1
    /\ lab.phase \in {"image staged", "image locked", "image result",
                      "image accepted", "compass staged", "compass locked",
                      "compass result", "return result"}
    /\ L([lab EXCEPT !.token = 0, !.assets = "empty", !.loaded = FALSE,
                      !.generated = FALSE, !.entered = FALSE,
                      !.tracker = "none", !.current = 0, !.visits = {},
                      !.awaitingName = FALSE, !.revision = @ + 1,
                      !.phase = IF @ = "image accepted" THEN "done" ELSE @])

RejectStaged ==
    /\ lab.run /\ lab.token = 0
    /\ lab.phase \in {"image staged", "compass staged"}
    /\ L([lab EXCEPT !.phase = "done"])

ApplyImport ==
    /\ lab.run /\ lab.phase \in {"image result", "compass result"}
    /\ lab.token = 1
    /\ LET image == lab.phase = "image result" IN
        /\ image \/ lab.assets # "empty"
        /\ L([lab EXCEPT !.phase = IF image THEN "image accepted" ELSE "done",
                         !.token = IF image THEN lab.token ELSE 0,
                         !.assets = IF image THEN "image" ELSE "pair",
                         !.loaded = TRUE, !.revision = @ + 1,
                         !.badApply = @ \/ lab.token # 1])

\* The game returns to the foreground before any image was published. The
\* worker sends ReturnedWithoutImage and stops. The Finished message that
\* follows finds no import after this one is applied.
ReturnWithoutImage ==
    /\ lab.run /\ lab.phase = "away" /\ ~lab.hasImage
    /\ L([lab EXCEPT !.phase = "return result"])

ApplyReturn ==
    /\ lab.run /\ lab.phase = "return result"
    /\ lab.token = 1
    /\ L([lab EXCEPT !.phase = "done", !.token = 0,
                      !.badApply = @ \/ lab.token # 1])

DropStaleResult ==
    /\ lab.run /\ lab.token = 0
    /\ lab.phase \in {"image result", "compass result", "return result"}
    /\ L([lab EXCEPT !.phase = "done"])

\* The time limit ends the watch from any of these phases. A return to the
\* game ends it silently only once the image has been accepted.
FinishWatch ==
    /\ lab.run /\ lab.token = 1
    /\ lab.phase \in {"browser", "away", "image accepted"}
    /\ L([lab EXCEPT !.phase = "done", !.token = 0])

\* One uncontested reload after cancellation. The mutex excludes
\* reading a partly published pair. There is no competing load result.
Reload ==
    /\ lab.run /\ lab.phase = "done" /\ ~lab.loaded
    /\ L([lab EXCEPT !.assets = lab.disk, !.loaded = TRUE, !.revision = @ + 1])

\* One generated room and one matching entered name, with no prior visit.
\* Tracker::start replays available area/name, like the event handlers.
GenerateRoom ==
    /\ lab.run /\ lab.assets = "pair" /\ ~lab.generated
    /\ L([lab EXCEPT !.generated = TRUE,
                      !.awaitingName = lab.tracker # "none", !.revision = @ + 1])

EnterRoom ==
    /\ lab.run /\ lab.generated /\ ~lab.entered
    /\ L([lab EXCEPT !.entered = TRUE, !.awaitingName = FALSE, !.revision = @ + 1,
                      !.current = IF lab.awaitingName THEN 1 ELSE @,
                      !.visits = IF lab.awaitingName THEN {1} ELSE @])

RebuildTracker ==
    /\ lab.run /\ lab.assets = "pair" /\ lab.tracker = "none"
    /\ L([lab EXCEPT !.tracker = "pair", !.revision = @ + 1,
                      !.awaitingName = lab.generated /\ ~lab.entered,
                      !.current = IF lab.entered THEN 1 ELSE 0,
                      !.visits = IF lab.entered THEN {1} ELSE {}])

\* Resuming the log, or disconnecting without an import, forgets the area and the
\* tracker. The assets and a running import stay. One gap per trace,
\* after an area: before one, the reset only bumps the revision.
ResetLocation ==
    /\ lab.run /\ lab.generated /\ ~lab.gap
    /\ L([lab EXCEPT !.gap = TRUE, !.generated = FALSE, !.entered = FALSE,
                      !.tracker = "none", !.current = 0, !.visits = {},
                      !.awaitingName = FALSE, !.revision = @ + 1])

\* Successful LabWindow::sync with a fixed UTC day and no placement error.
RefreshSnapshot ==
    /\ lab.run /\ lab.stamp # <<lab.revision, 0>>
    /\ L([lab EXCEPT !.stamp = <<lab.revision, 0>>,
                      !.uiImage = lab.assets # "empty", !.uiCurrent = lab.current])

\* One stale act and one stable plain file-notice key. Recheck does not
\* acknowledge a choice. Completion acknowledges both success and failure.
Reconcile(n, completed, stale) ==
    LET waiting == n.awaiting /\ ~completed IN
        [n EXCEPT !.stale = stale, !.awaiting = waiting,
                  !.visible = stale /\ ~waiting, !.fileNotices = TRUE,
                  !.plainPublications = @ + (IF n.fileNotices THEN 0 ELSE 1)]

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

Wait == UNCHANGED vars

Next ==
    \/ OpenBrowser \/ ObserveAway \/ ReadImage \/ ReadCompass
    \/ LockForImport \/ Publish \/ CancelImport \/ RejectStaged
    \/ ApplyImport \/ ReturnWithoutImage \/ ApplyReturn
    \/ DropStaleResult \/ FinishWatch \/ Reload
    \/ GenerateRoom \/ EnterRoom \/ RebuildTracker \/ ResetLocation \/ RefreshSnapshot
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
    /\ lab.tracker # "none" => lab.assets = "pair"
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
        /\ lab.uiImage = (lab.assets # "empty")
        /\ lab.uiCurrent = lab.current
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
====
