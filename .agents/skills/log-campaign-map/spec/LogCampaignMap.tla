---- MODULE LogCampaignMap ----
EXTENDS Integers

\* Separate bounded scenarios avoid multiplying independent schedules.
VARIABLES lane, reader, map, campaign, replay
vars == <<lane, reader, map, campaign, replay>>

Init ==
    /\ lane = "start"
    /\ reader = [gen |-> 0, partial |-> -1, chunk |-> -1, mixed |-> FALSE,
                 deliveredMixed |-> FALSE]
    /\ map = [run |-> 0, key |-> "", location |-> "outside", paused |-> FALSE,
              running |-> FALSE, primed |-> FALSE, illegalTick |-> FALSE,
              awaiting |-> FALSE, nameFrom |-> 0, finishedSeed |-> FALSE,
              completed |-> "", reopenedSeed |-> FALSE, reopenedUnseeded |-> FALSE,
              finishedUnseeded |-> FALSE, cachedReopen |-> FALSE,
              reminded |-> FALSE, pending |-> FALSE, csv |-> 0]
    /\ campaign = [timer |-> "new", running |-> FALSE, logPaused |-> FALSE,
                   primed |-> FALSE, illegalTick |-> FALSE,
                   tickWithLogPaused |-> FALSE, coreInactiveElapsed |-> FALSE]
    /\ replay = [phase |-> "empty", input |-> "", mapApplied |-> FALSE,
                 campaignApplied |-> FALSE, campaignSampled |-> FALSE, retained |-> FALSE]

Choose(s) ==
    /\ lane = "start"
    /\ lane' = s
    /\ UNCHANGED <<reader, map, campaign, replay>>

\* LogReader set_paused toggles parity. One pause and one resume.
ToggleReader ==
    /\ lane = "reader"
    /\ reader.gen < 2
    /\ reader' = [reader EXCEPT !.gen = @ + 1]
    /\ UNCHANGED <<lane, map, campaign, replay>>

ReadPrefix ==
    /\ lane = "reader"
    /\ reader.chunk = -1
    /\ reader' = [reader EXCEPT !.partial = IF @ = -1 THEN reader.gen ELSE @]
    /\ UNCHANGED <<lane, map, campaign, replay>>

ReadDelimiter ==
    /\ lane = "reader"
    /\ reader.chunk = -1
    /\ LET crosses == reader.partial # -1 /\ reader.partial # reader.gen
       IN reader' = [reader EXCEPT !.partial = -1,
                        !.chunk = IF crosses THEN -1 ELSE reader.gen,
                        !.mixed = IF crosses THEN FALSE ELSE crosses]
    /\ UNCHANGED <<lane, map, campaign, replay>>

ResetTail ==
    /\ lane = "reader"
    /\ reader.chunk = -1
    /\ reader' = [reader EXCEPT !.partial = -1]
    /\ UNCHANGED <<lane, map, campaign, replay>>

Dispatch ==
    /\ lane = "reader"
    /\ reader.chunk # -1
    /\ reader' = [reader EXCEPT !.chunk = -1, !.mixed = FALSE,
        !.deliveredMixed = @ \/ (reader.chunk = reader.gen /\ reader.gen % 2 = 0 /\ reader.mixed)]
    /\ UNCHANGED <<lane, map, campaign, replay>>

\* Keys distinguish seeded A and B; U represents (area, None).
MapLane == lane \in {"seeded", "unseeded", "names"}
Generate(k) ==
    /\ MapLane /\ ~map.paused
    /\ IF lane = "seeded" THEN k = "A" \/ (k = "B" /\ map.finishedSeed)
       ELSE IF lane = "unseeded" THEN k = "U"
       ELSE (map.run = 0 /\ k = "A") \/ (map.run > 0 /\ k = "B")
    /\ LET same == map.key = k
           suppressed == map.completed = k
           fresh == ~same /\ ~suppressed
       IN /\ ~fresh \/ map.run < 3
          /\ map' = IF suppressed THEN map ELSE
             [map EXCEPT !.run = @ + (IF fresh THEN 1 ELSE 0),
                         !.key = k, !.location = "map", !.running = TRUE, !.primed = TRUE,
                         !.awaiting = fresh, !.nameFrom = IF fresh THEN 0 ELSE @,
                         !.completed = IF fresh THEN "" ELSE @,
                         !.cachedReopen = @ \/ (fresh /\ map.completed = k),
                         !.reopenedSeed = @ \/ (fresh /\ k = "A" /\ map.finishedSeed),
                         !.reopenedUnseeded = @ \/ (fresh /\ k = "U" /\ map.finishedUnseeded),
                         !.pending = IF fresh THEN FALSE ELSE @,
                         !.reminded = IF fresh THEN FALSE ELSE @,
                         !.csv = @ + (IF fresh /\ map.key # "" THEN 1 ELSE 0)]
    /\ UNCHANGED <<lane, reader, campaign, replay>>

EnterName(origin) ==
    /\ lane = "names" /\ ~map.paused /\ map.awaiting
    /\ origin \in 1..map.run
    \* Origin is trace metadata. The Rust event carries no origin field.
    /\ map' = [map EXCEPT !.awaiting = FALSE, !.nameFrom = origin]
    /\ UNCHANGED <<lane, reader, campaign, replay>>

LeaveMap ==
    /\ MapLane /\ ~map.paused /\ map.location = "map"
    \* Eligible mechanic already observed; one reminder per run.
    /\ map' = [map EXCEPT !.location = "outside", !.awaiting = FALSE,
        !.running = FALSE, !.primed = FALSE, !.pending = ~map.reminded, !.reminded = TRUE]
    /\ UNCHANGED <<lane, reader, campaign, replay>>

DrainReminder ==
    /\ MapLane /\ map.pending
    /\ map' = [map EXCEPT !.pending = FALSE]
    /\ UNCHANGED <<lane, reader, campaign, replay>>

PauseMap ==
    /\ lane = "unseeded" /\ map.key # "" /\ ~map.paused
    /\ map' = [map EXCEPT !.paused = TRUE, !.location = "outside",
                  !.awaiting = FALSE, !.running = FALSE, !.primed = FALSE]
    /\ UNCHANGED <<lane, reader, campaign, replay>>

ResumeMap ==
    /\ lane = "unseeded" /\ map.paused
    /\ map' = [map EXCEPT !.paused = FALSE]
    /\ UNCHANGED <<lane, reader, campaign, replay>>

SampleMap(fg) ==
    /\ lane = "unseeded"
    /\ LET allowed == ~map.paused /\ map.location = "map" /\ map.key # ""
           credited == ~map.paused /\ map.location # "outside" /\ map.running /\ map.primed
       IN map' = [map EXCEPT !.primed = IF allowed THEN map.running /\ fg ELSE @,
                         !.illegalTick = @ \/ (credited /\ ~allowed)]
    /\ UNCHANGED <<lane, reader, campaign, replay>>

FinishMap ==
    /\ MapLane /\ map.key # "" /\ ~map.paused
    \* A Finish Current command with the matching run_generation.
    /\ map' = [map EXCEPT !.key = "", !.location = "outside",
        !.completed = IF map.key = "U" THEN "" ELSE map.key,
        !.finishedSeed = @ \/ map.key = "A", !.finishedUnseeded = @ \/ map.key = "U",
        !.running = FALSE, !.primed = FALSE, !.awaiting = FALSE, !.nameFrom = 0,
        !.pending = FALSE, !.reminded = FALSE, !.csv = @ + 1]
    /\ UNCHANGED <<lane, reader, campaign, replay>>

FlushCsv ==
    /\ MapLane /\ map.csv > 0
    /\ map' = [map EXCEPT !.csv = 0]
    /\ UNCHANGED <<lane, reader, campaign, replay>>

StartCampaign ==
    /\ lane = "campaign" /\ ~campaign.running /\ campaign.timer # "finished"
    /\ campaign' = [campaign EXCEPT !.running = TRUE,
                      !.timer = IF @ = "new" THEN "started" ELSE @]
    /\ UNCHANGED <<lane, reader, map, replay>>

StopCampaign ==
    /\ lane = "campaign" /\ campaign.running
    /\ campaign' = [campaign EXCEPT !.running = FALSE, !.primed = FALSE]
    /\ UNCHANGED <<lane, reader, map, replay>>

CampaignForeground(fg) ==
    /\ lane = "campaign"
    \* A positive interval with recent input. A background edge closes the
    \* preceding foreground interval; repeated background samples stay zero.
    /\ LET credited == campaign.running /\ campaign.primed
       IN campaign' = [campaign EXCEPT !.primed = campaign.running /\ fg,
             !.illegalTick = @ \/ (credited /\ (~campaign.running \/ campaign.timer = "new"
                                                 \/ campaign.timer = "finished")),
             !.tickWithLogPaused = @ \/ (credited /\ campaign.logPaused)]
    /\ UNCHANGED <<lane, reader, map, replay>>

CampaignArea ==
    /\ lane = "campaign" /\ campaign.running
    /\ campaign' = IF campaign.timer = "started"
                   THEN [campaign EXCEPT !.timer = "last act"]
                   ELSE [campaign EXCEPT !.timer = "finished", !.running = FALSE, !.primed = FALSE]
    /\ UNCHANGED <<lane, reader, map, replay>>

CampaignLogPause ==
    /\ lane = "campaign"
    /\ campaign' = [campaign EXCEPT !.logPaused = ~@]
    /\ UNCHANGED <<lane, reader, map, replay>>

CoreElapse ==
    /\ lane = "core"
    /\ campaign' = [campaign EXCEPT !.coreInactiveElapsed = TRUE]
    /\ UNCHANGED <<lane, reader, map, replay>>

QueueInput(kind) ==
    /\ lane = "replay" /\ replay.phase = "empty"
    /\ replay' = [replay EXCEPT !.phase = "queued", !.input = kind]
    /\ UNCHANGED <<lane, reader, map, campaign>>

ReplayCutoff ==
    /\ lane = "replay" /\ replay.phase = "queued"
    /\ LET log == replay.input \in {"on time", "late", "stale", "paused"}
           matching == replay.input # "stale"
           beforeClose == replay.input # "late"
           accepted == matching /\ beforeClose /\ replay.input # "paused"
       IN replay' = [replay EXCEPT !.phase = "drained", !.mapApplied = accepted \/ replay.input = "pause toggle",
              !.campaignApplied = log, !.campaignSampled = matching /\ replay.input # "pause toggle",
              !.retained = log]
    /\ UNCHANGED <<lane, reader, map, campaign>>

Done == UNCHANGED vars

Next ==
    \/ \E s \in {"reader", "seeded", "unseeded", "names", "campaign", "core", "replay"} : Choose(s)
    \/ ToggleReader \/ ReadPrefix \/ ReadDelimiter \/ ResetTail \/ Dispatch
    \/ \E k \in {"A", "B", "U"} : Generate(k)
    \/ \E origin \in 1..3 : EnterName(origin)
    \/ LeaveMap \/ DrainReminder \/ PauseMap \/ ResumeMap \/ FinishMap \/ FlushCsv
    \/ \E fg \in BOOLEAN : SampleMap(fg)
    \/ StartCampaign \/ StopCampaign \/ CampaignArea \/ CampaignLogPause \/ CoreElapse
    \/ \E fg \in BOOLEAN : CampaignForeground(fg)
    \/ \E kind \in {"on time", "late", "stale", "paused", "foreground", "pause toggle"} : QueueInput(kind)
    \/ ReplayCutoff \/ Done

NoClockTickWhileInactiveOrPaused == ~map.illegalTick /\ ~campaign.illegalTick
FinishedSeededMapNeverReopens == ~map.reopenedSeed
NoCrossGenerationPartialLine == ~reader.deliveredMixed
AwaitingNameMatchesCurrentRun == map.nameFrom = 0 \/ map.nameFrom = map.run
FinishedUnseededInstanceNeverReopens == ~map.reopenedUnseeded
CachedSeededInstanceStaysClosed == ~map.cachedReopen
CampaignClockHonorsLogPause == ~campaign.tickWithLogPaused
CoreTimerRejectsInactiveElapse == ~campaign.coreInactiveElapsed
MapReplayHonorsCutoff == replay.phase # "drained" \/ replay.input # "late" \/ ~replay.mapApplied
CampaignReplayHonorsCutoff == replay.phase # "drained" \/ replay.input # "late" \/ ~replay.campaignSampled
====