---- MODULE LogCampaignMap ----
EXTENDS Integers, Sequences

\* Separate bounded scenarios avoid multiplying independent schedules.
VARIABLES lane, reader, map, campaign, replay, departure
vars == <<lane, reader, map, campaign, replay, departure>>

Init ==
    /\ lane = "start"
    /\ departure = [step |-> 1, paused |-> FALSE, primed |-> 0, elapsed |-> 0, split |-> -1]
    /\ reader = [gen |-> 0, partial |-> -1, chunk |-> -1, mixed |-> FALSE,
                 deliveredMixed |-> FALSE]
    /\ map = [run |-> 0, key |-> "", location |-> "outside", paused |-> FALSE,
              running |-> FALSE, primed |-> FALSE, illegalTick |-> FALSE,
              awaiting |-> 0, nameFrom |-> 0, nameNotices |-> {}, latchMismatch |-> FALSE,
              nameAfterLeaving |-> FALSE, nameDroppedOnSecond |-> FALSE, cachedVisit |-> FALSE, finishedSeeds |-> {},
              completed |-> {}, reopenedSeed |-> FALSE, reopenedUnseeded |-> FALSE,
              finishedUnseeded |-> FALSE, cachedReopen |-> FALSE,
              reminded |-> FALSE, pending |-> FALSE, csv |-> 0]
    /\ campaign = [timer |-> "new", running |-> FALSE, logPaused |-> FALSE,
                   primed |-> FALSE, illegalTick |-> FALSE,
                   afterLogPause |-> FALSE, tickWithLogPaused |-> FALSE, coreInactiveElapsed |-> FALSE]
    /\ replay = [phase |-> "empty", input |-> "", mapApplied |-> FALSE,
                 campaignApplied |-> FALSE, campaignSampled |-> FALSE, retained |-> FALSE]

Choose(s) ==
    /\ lane = "start"
    /\ lane' = s
    /\ UNCHANGED <<reader, map, campaign, replay, departure>>

\* LogReader set_paused toggles parity. One pause and one resume.
ToggleReader ==
    /\ lane = "reader"
    /\ reader.gen < 2
    /\ reader' = [reader EXCEPT !.gen = @ + 1]
    /\ UNCHANGED <<lane, map, campaign, replay, departure>>

ReadPrefix ==
    /\ lane = "reader"
    /\ reader.chunk = -1
    /\ reader' = [reader EXCEPT !.partial = IF @ = -1 THEN reader.gen ELSE @]
    /\ UNCHANGED <<lane, map, campaign, replay, departure>>

ReadDelimiter ==
    /\ lane = "reader"
    /\ reader.chunk = -1
    /\ LET crosses == reader.partial # -1 /\ reader.partial # reader.gen
       IN reader' = [reader EXCEPT !.partial = -1,
                        !.chunk = IF crosses THEN -1 ELSE reader.gen,
                        !.mixed = IF crosses THEN FALSE ELSE crosses]
    /\ UNCHANGED <<lane, map, campaign, replay, departure>>

ResetTail ==
    /\ lane = "reader"
    /\ reader.chunk = -1
    /\ reader' = [reader EXCEPT !.partial = -1]
    /\ UNCHANGED <<lane, map, campaign, replay, departure>>

Dispatch ==
    /\ lane = "reader"
    /\ reader.chunk # -1
    /\ reader' = [reader EXCEPT !.chunk = -1, !.mixed = FALSE,
        !.deliveredMixed = @ \/ (reader.chunk = reader.gen /\ reader.gen % 2 = 0 /\ reader.mixed)]
    /\ UNCHANGED <<lane, map, campaign, replay, departure>>

\* Keys distinguish seeded A and B; U represents (area, None).
MapLane == lane \in {"seeded", "unseeded", "names"}
Generate(k) ==
    /\ MapLane /\ ~map.paused
    /\ IF lane = "seeded" THEN k = "A" \/ (k = "B" /\ "A" \in map.finishedSeeds)
       ELSE IF lane = "unseeded" THEN k = "U"
       ELSE IF map.run < 3 THEN k = <<"A", "B", "C">>[map.run + 1] ELSE FALSE
    /\ LET same == map.key = k
           suppressed == k \in map.completed
           fresh == ~same /\ ~suppressed
       IN /\ ~fresh \/ map.run < 3
          /\ map' = IF suppressed THEN [map EXCEPT !.awaiting = 0, !.cachedVisit = TRUE,
                !.location = "outside", !.running = FALSE, !.primed = FALSE] ELSE
             [map EXCEPT !.run = @ + (IF fresh THEN 1 ELSE 0),
                         !.key = k, !.cachedVisit = FALSE, !.location = "map", !.running = TRUE, !.primed = TRUE,
                         !.awaiting = IF fresh THEN IF @ = 0 THEN map.run + 1 ELSE @ ELSE 0, !.nameFrom = IF fresh THEN 0 ELSE @,
                         !.cachedReopen = @ \/ (fresh /\ k \in map.completed),
                         !.reopenedSeed = @ \/ (fresh /\ k \in map.finishedSeeds),
                         !.reopenedUnseeded = @ \/ (fresh /\ k = "U" /\ map.finishedUnseeded),
                         !.pending = IF fresh THEN FALSE ELSE @,
                         !.reminded = IF fresh THEN FALSE ELSE @,
                         !.csv = @ + (IF fresh /\ map.key # "" THEN 1 ELSE 0)]
    /\ UNCHANGED <<lane, reader, campaign, replay, departure>>

EnterName(origin) ==
    /\ lane = "names" /\ ~map.paused /\ map.awaiting # 0
    /\ origin \in 1..map.run /\ origin \notin map.nameNotices
    \* Origin is trace metadata. The Rust event carries no origin field.
    /\ LET AcceptName == map.awaiting = map.run
       IN map' = [map EXCEPT !.awaiting = 0, !.nameNotices = @ \cup {origin},
        !.nameFrom = IF AcceptName THEN origin ELSE @,
        !.nameDroppedOnSecond = @ \/ (map.run = 2 /\ origin = 1 /\ ~AcceptName),
        !.latchMismatch = @ \/ (AcceptName /\ map.awaiting # map.run)]
    /\ UNCHANGED <<lane, reader, campaign, replay, departure>>

LeaveMap ==
    /\ MapLane /\ ~map.paused /\ map.location = "map"
    \* Eligible mechanic already observed; one reminder per run.
    /\ map' = [map EXCEPT !.location = "outside", !.awaiting = 0,
        !.nameAfterLeaving = @ \/ (lane = "names" /\ map.run = 1 /\ map.awaiting = 1),
        !.running = FALSE, !.primed = FALSE, !.pending = ~map.reminded, !.reminded = TRUE]
    /\ UNCHANGED <<lane, reader, campaign, replay, departure>>

DrainReminder ==
    /\ MapLane /\ map.pending
    /\ map' = [map EXCEPT !.pending = FALSE]
    /\ UNCHANGED <<lane, reader, campaign, replay, departure>>

PauseMap ==
    /\ lane = "unseeded" /\ map.key # "" /\ ~map.paused
    /\ map' = [map EXCEPT !.paused = TRUE, !.location = "outside",
                  !.awaiting = 0, !.running = FALSE, !.primed = FALSE]
    /\ UNCHANGED <<lane, reader, campaign, replay, departure>>

ResumeMap ==
    /\ lane = "unseeded" /\ map.paused
    /\ map' = [map EXCEPT !.paused = FALSE]
    /\ UNCHANGED <<lane, reader, campaign, replay, departure>>

SampleMap(fg) ==
    /\ lane = "unseeded"
    /\ LET allowed == ~map.paused /\ map.location = "map" /\ map.key # ""
           credited == ~map.paused /\ map.location # "outside" /\ map.running /\ map.primed
       IN map' = [map EXCEPT !.primed = IF allowed THEN map.running /\ fg ELSE @,
                         !.illegalTick = @ \/ (credited /\ ~allowed)]
    /\ UNCHANGED <<lane, reader, campaign, replay, departure>>

FinishMap ==
    /\ MapLane /\ lane # "names" /\ map.key # "" /\ ~map.paused
    \* A Finish Current command with the matching run_generation.
    /\ map' = [map EXCEPT !.key = "", !.location = "outside",
        !.completed = IF map.key = "U" THEN @ ELSE @ \cup {map.key},
        !.finishedSeeds = IF map.key = "U" THEN @ ELSE @ \cup {map.key},
        !.finishedUnseeded = @ \/ map.key = "U",
        !.running = FALSE, !.primed = FALSE, !.nameFrom = 0,
        !.pending = FALSE, !.reminded = FALSE, !.csv = @ + 1]
    /\ UNCHANGED <<lane, reader, campaign, replay, departure>>

FlushCsv ==
    /\ MapLane /\ map.csv > 0
    /\ map' = [map EXCEPT !.csv = 0]
    /\ UNCHANGED <<lane, reader, campaign, replay, departure>>

StartCampaign ==
    /\ lane \in {"campaign", "core"} /\ ~campaign.running /\ campaign.timer # "finished"
    /\ campaign' = [campaign EXCEPT !.running = TRUE,
                      !.timer = IF @ = "new" THEN "started" ELSE @]
    /\ UNCHANGED <<lane, reader, map, replay, departure>>

StopCampaign ==
    /\ lane = "campaign" /\ campaign.running
    /\ campaign' = [campaign EXCEPT !.running = FALSE, !.primed = FALSE]
    /\ UNCHANGED <<lane, reader, map, replay, departure>>

CampaignForeground(fg) ==
    /\ lane = "campaign"
    \* A positive interval with recent input. A background edge closes the
    \* preceding foreground interval; repeated background samples stay zero.
    /\ LET credited == campaign.running /\ campaign.primed
       IN campaign' = IF campaign.logPaused THEN campaign ELSE
          [campaign EXCEPT !.primed = campaign.running /\ fg,
             !.illegalTick = @ \/ (credited /\ (~campaign.running \/ campaign.timer = "new"
                                                 \/ campaign.timer = "finished")),
             !.afterLogPause = FALSE,
             !.tickWithLogPaused = @ \/ (credited /\ (campaign.logPaused \/ campaign.afterLogPause))]
    /\ UNCHANGED <<lane, reader, map, replay, departure>>

CampaignArea ==
    /\ lane \in {"campaign", "core"} /\ campaign.running
    /\ campaign' = IF campaign.timer = "started"
                   THEN [campaign EXCEPT !.timer = "last act"]
                   ELSE [campaign EXCEPT !.timer = "finished", !.running = FALSE, !.primed = FALSE]
    /\ UNCHANGED <<lane, reader, map, replay, departure>>

CampaignLogPause ==
    /\ lane = "campaign"
    /\ campaign' = [campaign EXCEPT !.logPaused = ~@, !.afterLogPause = TRUE, !.primed = IF campaign.logPaused THEN @ ELSE FALSE]
    /\ UNCHANGED <<lane, reader, map, replay, departure>>

CoreElapse ==
    /\ lane = "core"
    /\ LET inactive == campaign.timer \in {"new", "finished"}
           credited == campaign.timer # "new" /\ campaign.timer # "finished"
       IN campaign' = [campaign EXCEPT !.coreInactiveElapsed = @ \/ (inactive /\ credited)]
    /\ UNCHANGED <<lane, reader, map, replay, departure>>

QueueInput(kind) ==
    /\ lane = "replay" /\ replay.phase = "empty"
    /\ replay' = [replay EXCEPT !.phase = "queued", !.input = kind]
    /\ UNCHANGED <<lane, reader, map, campaign, departure>>

ReplayCutoff ==
    /\ lane = "replay" /\ replay.phase = "queued"
    /\ LET log == replay.input \in {"on time", "late", "stale", "paused"}
           matching == replay.input \notin {"stale", "other foreground"}
           beforeClose == replay.input \notin {"late", "late foreground", "late toggle"}
           toggle == replay.input \in {"pause toggle", "late toggle"}
       IN replay' = [replay EXCEPT !.phase = "drained",
              !.mapApplied = matching /\ beforeClose /\ replay.input # "paused",
              !.campaignApplied = log, !.campaignSampled = matching /\ beforeClose /\ ~toggle,
              !.retained = replay.input \in {"other foreground", "late toggle"}]
    /\ UNCHANGED <<lane, reader, map, campaign, departure>>

\* Snapshot after accepting close. Another producer may send while we inspect the snapshot.
BeginInbox ==
    /\ lane = "start"
    /\ lane' = "inbox"
    /\ replay' = [phase |-> "scan", ready |-> <<"close">>, incoming |-> <<"log", "applied">>,
                  left |-> 2, sent |-> FALSE]
    /\ UNCHANGED <<reader, map, campaign, departure>>

PublishSwitch ==
    /\ lane = "inbox" /\ ~replay.sent
    /\ replay' = [replay EXCEPT !.sent = TRUE, !.incoming = Append(@, "switch")]
    /\ UNCHANGED <<lane, reader, map, campaign, departure>>

InspectNext ==
    /\ lane = "inbox" /\ replay.left > 0
    /\ LET item == Head(replay.incoming)
       IN replay' = [replay EXCEPT !.left = @ - 1, !.incoming = Tail(@),
               !.ready = IF item = "log" THEN @ ELSE Append(@, item)]
    /\ UNCHANGED <<lane, reader, map, campaign, departure>>

\* Fixed FIFO traces with an initially primed clock and recent input.
DepartureQueue ==
    IF lane = "pause then split"
    THEN <<"pause", "area", "late toggle", "cutoff">>
    ELSE <<"area", "pause", "resume", "foreground", "cutoff">>
DepartureTimes ==
    IF lane = "pause then split" THEN <<2, 3, 6, 5>> ELSE <<3, 4, 7, 8, 10>>

DepartureStep ==
    /\ lane \in {"pause then split", "pause then resume"}
    /\ departure.step <= Len(DepartureQueue)
    /\ LET kind == DepartureQueue[departure.step]
           at == DepartureTimes[departure.step]
           toggle == kind \in {"pause", "resume", "late toggle"}
                     /\ at <= DepartureTimes[Len(DepartureQueue)]
           sample == ~departure.paused /\ (toggle \/ kind \in {"area", "foreground", "cutoff"})
           elapsed == departure.elapsed +
                      (IF sample /\ departure.primed >= 0 THEN at - departure.primed ELSE 0)
       IN departure' = [departure EXCEPT !.step = @ + 1,
            !.paused = IF toggle THEN ~@ ELSE @,
            !.elapsed = elapsed,
            !.primed = IF sample THEN IF kind \in {"area", "foreground"} THEN at ELSE -1 ELSE @,
            !.split = IF kind = "area" THEN elapsed ELSE @]
    /\ UNCHANGED <<lane, reader, map, campaign, replay>>

Done == UNCHANGED vars

Next ==
    \/ \E s \in {"reader", "seeded", "unseeded", "names", "campaign", "core", "replay", "pause then split", "pause then resume"} : Choose(s)
    \/ ToggleReader \/ ReadPrefix \/ ReadDelimiter \/ ResetTail \/ Dispatch
    \/ \E k \in {"A", "B", "C", "U"} : Generate(k)
    \/ \E origin \in 1..3 : EnterName(origin)
    \/ LeaveMap \/ DrainReminder \/ PauseMap \/ ResumeMap \/ FinishMap \/ FlushCsv
    \/ \E fg \in BOOLEAN : SampleMap(fg)
    \/ StartCampaign \/ StopCampaign \/ CampaignArea \/ CampaignLogPause \/ CoreElapse
    \/ \E fg \in BOOLEAN : CampaignForeground(fg)
    \/ \E kind \in {"on time", "late", "stale", "paused", "foreground", "late foreground", "other foreground", "pause toggle", "late toggle"} : QueueInput(kind)
    \/ BeginInbox \/ PublishSwitch \/ InspectNext
    \/ ReplayCutoff \/ DepartureStep \/ Done

NoClockTickWhileInactiveOrPaused == ~map.illegalTick /\ ~campaign.illegalTick
FinishedSeededMapNeverReopens == ~map.reopenedSeed
NoCrossGenerationPartialLine == ~reader.deliveredMixed
NameLatchMatchesCurrentRun == ~map.latchMismatch
\* Excluded origin properties remain executable for each known trace.
AwaitingNameMatchesCurrentRun == map.nameFrom = 0 \/ map.nameFrom = map.run
NameOriginAfterTown == ~(map.run = 2 /\ map.nameAfterLeaving /\ map.nameFrom = 1)
NameOriginAfterThirdGeneration ==
    ~(map.run = 3 /\ map.nameDroppedOnSecond /\ map.nameFrom = 2)
CachedVisitSuspendsRetainedRun ==
    ~map.cachedVisit \/ (map.location = "outside" /\ ~map.running /\ ~map.primed)
CampaignReplayHonorsQueuedPause ==
    IF lane = "pause then split" /\ departure.step = 5
    THEN departure.elapsed = 2 /\ departure.split = 2 /\ departure.paused
    ELSE IF lane = "pause then resume" /\ departure.step = 6
    THEN departure.elapsed = 6 /\ departure.split = 3 /\ ~departure.paused
    ELSE TRUE
FinishedUnseededInstanceNeverReopens == ~map.reopenedUnseeded
CachedSeededInstanceStaysClosed == ~map.cachedReopen
CampaignClockHonorsLogPause == ~campaign.tickWithLogPaused
CoreTimerRejectsInactiveElapse == ~campaign.coreInactiveElapsed
MapReplayHonorsCutoff ==
    replay.phase = "drained" => (replay.mapApplied = (replay.input \in {"on time", "foreground", "pause toggle"}))
CampaignReplayHonorsCutoff ==
    replay.phase = "drained" => (replay.campaignSampled = (replay.input \in {"on time", "foreground", "paused"}))
ReplayConsumesSessionLogs ==
    replay.phase = "drained" =>
        /\ replay.campaignApplied = (replay.input \in {"on time", "late", "stale", "paused"})
        /\ replay.retained = (replay.input \in {"other foreground", "late toggle"})
InboxPreservesOrder ==
    lane = "inbox" =>
        /\ SelectSeq(replay.ready \o replay.incoming, LAMBDA item: item # "log")
              = <<"close", "applied">> \o (IF replay.sent THEN <<"switch">> ELSE <<>>)
        /\ Len(replay.incoming) = replay.left + (IF replay.sent THEN 1 ELSE 0)

\* Extending an unfinished line cannot relabel its first bytes.
PartialLineKeepsGeneration ==
    [][(ReadPrefix /\ reader.partial # -1) =>
        reader'.partial = reader.partial]_vars

\* A newline consumes the partial line; a mixed-generation line is discarded.
DelimiterConsumesPartialLine ==
    [][ReadDelimiter =>
        /\ reader'.partial = -1
        /\ (reader.partial \notin {-1, reader.gen} => reader'.chunk = -1)]_vars

\* Outside runs have no live clock; paused or finished runs cannot be inside.
MapLocationMatchesClock ==
    /\ (map.running <=> map.location = "map")
    /\ (map.location = "outside" => ~map.primed)
    /\ ((map.paused \/ map.key = "") => map.location = "outside")

\* A suspended run cannot accept a name on its old latch.
OutsideRunHasNoNameLatch ==
    (map.key # "" /\ map.location = "outside") => map.awaiting = 0

\* An instance still in the finish cache cannot become the active run.
CompletedKeyIsNeverActive == map.key \notin map.completed

\* Opening a different run advances its identity; re-entry preserves it.
MapGenerationTracksRun ==
    [][map'.run = map.run +
        (IF map'.key \notin {"", map.key} THEN 1 ELSE 0)]_vars

\* Queue one finished row for each retired run, including manual finishes.
MapCsvTracksRetiredRuns ==
    [][~FlushCsv =>
        map'.csv = map.csv +
            (IF map.key # "" /\ map'.key # map.key THEN 1 ELSE 0)]_vars

\* Entry clears the latch on a revisit and preserves an outstanding latch on replacement.
MapEntryMaintainsNameLatch ==
    [][(\E k \in {"A", "B", "C", "U"} : Generate(k)) =>
        IF map'.key = map.key THEN map'.awaiting = 0
        ELSE IF map.awaiting = 0 THEN map'.awaiting = map'.run
        ELSE map'.awaiting = map.awaiting]_vars

\* A notice consumes its latch and can update only the run that armed it.
NameNoticeConsumesMatchingLatch ==
    [][(\E origin \in 1..3 : EnterName(origin)) =>
        /\ map'.awaiting = 0
        /\ (map'.nameFrom # map.nameFrom => map.awaiting = map.run)]_vars

\* Entering from a stopped clock primes it on the modeled foreground sample.
MapEntryPrimesStoppedClock ==
    [][((\E k \in {"A", "B", "C", "U"} : Generate(k)) /\
        map'.location = "map" /\ (~map.running \/ map'.key # map.key)) =>
        map'.primed]_vars

\* A new run clears reminder history; record the eligible portal reminder modeled at exit.
MapReminderFollowsRun ==
    [][/\ (map'.key \notin {"", map.key} => ~map'.reminded)
       /\ ((LeaveMap /\ ~map.reminded) => map'.pending /\ map'.reminded)]_vars

\* Suspending the run also records the session pause that blocks subsequent input.
MapPauseSetsPaused ==
    [][PauseMap => map'.paused]_vars

\* Starting or stopping the campaign timer switches its clock on or off.
CampaignCommandsSetClock ==
    [][/\ (StartCampaign => campaign'.running)
       /\ (StopCampaign => ~campaign'.running)]_vars

\* Area events cannot advance a stopped campaign or complete it early.
CampaignAreaRespectsProgress ==
    [][CampaignArea =>
        /\ (campaign'.timer # campaign.timer => campaign.running)
        /\ (campaign'.timer = "finished" => campaign.timer = "last act")
        /\ ((campaign.running /\ campaign.timer = "last act") =>
            campaign'.timer = "finished")]_vars

\* A stopped clock cannot carry a sample into the next interval.
StoppedCampaignHasNoSample == ~campaign.running => ~campaign.primed

\* A handled tracker toggle changes the session pause state.
CampaignPauseFlipsState ==
    [][CampaignLogPause => campaign'.logPaused # campaign.logPaused]_vars

\* Paused replay cannot leave a sample that would span the pause.
PausedDepartureHasNoSample == departure.paused => departure.primed = -1

\* Logs consumed during inspection do not return to the command queue.
InspectedLogsAreNotRetained ==
    lane = "inbox" => \A i \in 1..Len(replay.ready) : replay.ready[i] # "log"
====
