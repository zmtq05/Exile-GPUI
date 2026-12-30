---- MODULE LogCampaignMap ----
EXTENDS Integers, Sequences

\* Separate bounded scenarios avoid multiplying independent schedules.
VARIABLES lane, reader, map, campaign, replay, departure, login
vars == <<lane, reader, map, campaign, replay, departure, login>>

Init ==
    /\ lane = "start"
    /\ departure = [step |-> 1, paused |-> FALSE, primed |-> 0, elapsed |-> 0, split |-> -1]
    /\ reader = [gen |-> 0, partial |-> -1, chunk |-> -1, mixed |-> FALSE,
                 deliveredMixed |-> FALSE, sent |-> FALSE, open |-> FALSE,
                 scan |-> "idle", rotated |-> FALSE, bytes |-> 0, oversized |-> FALSE, emitted |-> 0]
    /\ map = [run |-> 0, key |-> "", location |-> "outside", paused |-> FALSE,
              running |-> FALSE, primed |-> FALSE, illegalTick |-> FALSE, seconds |-> 0,
              awaiting |-> 0, nameFrom |-> 0, nameNotices |-> {}, latchMismatch |-> FALSE,
              nameAfterLeaving |-> FALSE, nameDroppedOnSecond |-> FALSE, cachedVisit |-> FALSE, finishedSeeds |-> {},
              recent |-> <<>>, seed |-> 0, completed |-> {}, reopenedSeed |-> FALSE, reopenedUnseeded |-> FALSE,
              finishedUnseeded |-> FALSE, cachedReopen |-> FALSE,
              reminded |-> FALSE, pending |-> FALSE, csv |-> 0]
    /\ campaign = [timer |-> "new", running |-> FALSE, logPaused |-> FALSE,
                   primed |-> FALSE, illegalTick |-> FALSE,
                   afterLogPause |-> FALSE, tickWithLogPaused |-> FALSE,
                   coreSeconds |-> 0, coreAttempted |-> FALSE]
    /\ replay = [phase |-> "empty", input |-> "", mapApplied |-> FALSE,
                 campaignApplied |-> FALSE, campaignSampled |-> FALSE, retained |-> FALSE]
    /\ login = [who |-> "own", copy |-> FALSE, done |-> FALSE, copyDone |-> FALSE, held |-> 0,
                runs |-> 0, others |-> {}, recorded |-> {}, dropped |-> {}, misread |-> {}, over |-> FALSE]

Choose(s) ==
    /\ lane = "start"
    /\ lane' = s
    /\ UNCHANGED <<reader, map, campaign, replay, departure, login>>

\* 재개하면 읽던 줄을 버리고 파일 끝에서 다시 시작한다. 파일이 줄 중간에서 끝나면(open)
\* 멈춘 동안 쓴 줄이어도 멈춤 세대로 표시한다. reader.open은 마지막 재개 지점의 파일 상태다.
ToggleReader ==
    /\ lane = "reader"
    /\ reader.gen < 2
    /\ \E open \in BOOLEAN :
        reader' = [reader EXCEPT !.gen = @ + 1,
                      !.open = reader.gen = 1 /\ open,
                      !.partial = IF reader.gen = 0 THEN @ ELSE IF open THEN 1 ELSE -1]
    /\ UNCHANGED <<lane, map, campaign, replay, departure, login>>

ReadPrefix ==
    /\ lane = "reader"
    /\ reader.chunk = -1
    /\ reader' = [reader EXCEPT !.partial = IF @ = -1 THEN reader.gen ELSE @]
    /\ UNCHANGED <<lane, map, campaign, replay, departure, login>>

ReadDelimiter ==
    /\ lane = "reader"
    /\ reader.chunk = -1
    /\ LET crosses == reader.partial # -1 /\ reader.partial # reader.gen
       IN reader' = [reader EXCEPT !.partial = -1,
                        !.chunk = IF crosses THEN -1 ELSE reader.gen,
                        !.mixed = crosses]
    /\ UNCHANGED <<lane, map, campaign, replay, departure, login>>

ResetTail ==
    /\ lane = "reader"
    /\ reader.chunk = -1
    /\ reader' = [reader EXCEPT !.partial = -1]
    /\ UNCHANGED <<lane, map, campaign, replay, departure, login>>

Dispatch ==
    /\ lane = "reader"
    /\ reader.chunk # -1
    /\ reader' = [reader EXCEPT !.chunk = -1, !.mixed = FALSE,
        !.sent = reader.chunk = reader.gen /\ reader.gen % 2 = 0,
        !.deliveredMixed = @ \/ (reader.chunk = reader.gen /\ reader.gen % 2 = 0 /\ reader.mixed)]
    /\ UNCHANGED <<lane, map, campaign, replay, departure, login>>

\* One startup block with a complete patch line. Cancellation precedes the read.
ScanStartup(cancel, eof) ==
    /\ lane = "scan" /\ reader.scan # "ready"
    /\ reader' = [reader EXCEPT !.scan =
         IF cancel THEN "cancelled" ELSE IF eof THEN "short" ELSE "ready"]
    /\ UNCHANGED <<lane, map, campaign, replay, departure, login>>

\* The byte after a full partial line starts discard mode. Further bytes
\* do not produce more warnings. A delimiter ends either kind of line.
MaxPartial == 65536
TailAppend(n) ==
    /\ lane = "tail"
    /\ n = (IF reader.bytes = 0 THEN MaxPartial ELSE 1)
    /\ reader' = [reader EXCEPT
        !.bytes = IF @ > MaxPartial THEN @ ELSE @ + n,
        !.oversized = reader.bytes = MaxPartial, !.emitted = 0]
    /\ UNCHANGED <<lane, map, campaign, replay, departure, login>>

TailNewline ==
    /\ lane = "tail"
    /\ reader' = [reader EXCEPT !.bytes = 0, !.oversized = FALSE,
        !.emitted = IF reader.bytes > MaxPartial THEN 0 ELSE reader.bytes]
    /\ UNCHANGED <<lane, map, campaign, replay, departure, login>>

\* scan_startup reads the last full block first. A patch marker straddles
\* the boundary. The earlier 16-byte block returns three bytes, then the rest.
EarlierSize == 16
StartupSize == MaxPartial + EarlierSize
ReadSuffix ==
    /\ lane = "blocks" /\ reader.scan \in {"idle", "short", "failed", "cancelled"}
    /\ reader' = [reader EXCEPT !.scan = "suffix", !.bytes = MaxPartial, !.open = TRUE]
    /\ UNCHANGED <<lane, map, campaign, replay, departure, login>>

ReadFragment ==
    /\ lane = "blocks" /\ reader.scan = "suffix"
    /\ reader' = [reader EXCEPT !.scan = "partial", !.bytes = @ + 3]
    /\ UNCHANGED <<lane, map, campaign, replay, departure, login>>

FinishBlocks(input) ==
    /\ lane = "blocks" /\ input \in {"cancel", "eof", "error", "ok"}
    /\ reader.scan = (IF input = "cancel" THEN "suffix" ELSE "partial")
    /\ reader' = [reader EXCEPT
        !.scan = CASE input = "cancel" -> "cancelled" [] input = "eof" -> "short"
                   [] input = "error" -> "failed" [] OTHER -> "ready",
        !.open = input = "ok", !.bytes = IF input = "ok" THEN @ + EarlierSize - 3 ELSE 0]
    /\ UNCHANGED <<lane, map, campaign, replay, departure, login>>

ResumeSuffix(change) ==
    /\ lane = "blocks" /\ reader.scan = "ready"
    /\ change \in {"same", "rotate", "truncate"}
    /\ reader' = [reader EXCEPT !.scan = "resumed", !.open = FALSE,
                   !.rotated = change = "rotate",
                   !.bytes = IF change = "same" THEN @ ELSE 0,
                   !.emitted = IF change = "same" /\ reader.open THEN 1 ELSE 0]
    /\ UNCHANGED <<lane, map, campaign, replay, departure, login>>

\* Append "ted to test.login.invalid\r\n" and ask for the original
\* identity again. Only rotation can cause another reset on the return.
ContinuationSize == 27
RevisitSource ==
    /\ lane = "blocks" /\ reader.scan = "resumed"
    /\ reader' = [reader EXCEPT !.scan = "rechecked",
                   !.bytes = IF reader.rotated THEN 0 ELSE @ + ContinuationSize]
    /\ UNCHANGED <<lane, map, campaign, replay, departure, login>>

\* Only a complete scan can hand a nonzero offset and an open tail to follow-up.
BlockHandoff ==
    lane = "blocks" =>
      /\ (reader.open <=> reader.scan \in {"suffix", "partial", "ready"})
      /\ CASE reader.scan = "suffix" -> reader.bytes = MaxPartial
           [] reader.scan = "partial" -> reader.bytes = MaxPartial + 3
           [] reader.scan = "ready" -> reader.bytes = StartupSize
           [] reader.scan = "resumed" ->
                reader.bytes \in {0, StartupSize} /\ (reader.emitted = 1 <=> reader.bytes = StartupSize)
           [] reader.scan = "rechecked" ->
                reader.bytes = (IF reader.rotated THEN 0 ELSE
                                IF reader.emitted = 1 THEN StartupSize + ContinuationSize
                                ELSE ContinuationSize)
           [] OTHER -> reader.bytes = 0

\* Keys distinguish seeded A and B; U represents (area, None).
\* A2 is the area and level of A with another seed.
MapLane == lane \in {"seeded", "unseeded", "names", "respawn", "sanctum"}

\* A PoE2 respawn regenerates the map, and each PoE1 sanctum room has its own seed.
Reseeded(k) ==
    /\ map.key \notin {"", k}
    /\ \/ (lane = "respawn" /\ map.location = "died")
       \/ (lane = "sanctum" /\ map.location = "map")
Generate(k) ==
    /\ MapLane /\ ~map.paused
    /\ IF lane = "seeded" THEN k = "A" \/ (k = "B" /\ "A" \in map.finishedSeeds)
       ELSE IF lane = "unseeded" THEN k = "U"
       ELSE IF lane \in {"respawn", "sanctum"} THEN k \in {"A", "A2"}
       ELSE IF map.run < 3 THEN k = <<"A", "B", "C">>[map.run + 1] ELSE FALSE
    /\ LET same == map.key = k \/ Reseeded(k)
           suppressed == k \in map.completed
           fresh == ~same /\ ~suppressed
       IN /\ ~fresh \/ map.run < 3
          /\ map' = IF suppressed THEN [map EXCEPT !.awaiting = 0, !.cachedVisit = TRUE,
                !.location = "outside", !.running = FALSE, !.primed = FALSE] ELSE
             [map EXCEPT !.run = @ + (IF fresh THEN 1 ELSE 0),
                         !.key = k, !.seconds = IF fresh THEN 0 ELSE @,
                         !.cachedVisit = FALSE, !.location = "map", !.running = TRUE, !.primed = TRUE,
                         !.awaiting = IF fresh THEN IF @ = 0 THEN map.run + 1 ELSE @ ELSE 0, !.nameFrom = IF fresh THEN 0 ELSE @,
                         !.cachedReopen = @ \/ (fresh /\ k \in map.completed),
                         !.reopenedSeed = @ \/ (fresh /\ k \in map.finishedSeeds),
                         !.reopenedUnseeded = @ \/ (fresh /\ k = "U" /\ map.finishedUnseeded),
                         !.pending = IF fresh THEN FALSE ELSE @,
                         !.reminded = IF fresh THEN FALSE ELSE @,
                         !.csv = @ + (IF fresh /\ map.key # "" THEN 1 ELSE 0)]
    /\ UNCHANGED <<lane, reader, campaign, replay, departure, login>>

EnterName(origin) ==
    /\ lane = "names" /\ ~map.paused /\ map.awaiting # 0
    /\ origin \in 1..map.run /\ origin \notin map.nameNotices
    \* Origin is trace metadata. The Rust event carries no origin field.
    /\ LET AcceptName == map.awaiting = map.run
       IN map' = [map EXCEPT !.awaiting = 0, !.nameNotices = @ \cup {origin},
        !.nameFrom = IF AcceptName THEN origin ELSE @,
        !.nameDroppedOnSecond = @ \/ (map.run = 2 /\ origin = 1 /\ ~AcceptName),
        !.latchMismatch = @ \/ (AcceptName /\ map.awaiting # map.run)]
    /\ UNCHANGED <<lane, reader, campaign, replay, departure, login>>

\* PoE2 PlayerDeath in the map. The clock keeps running until the area changes.
DieInMap ==
    /\ lane = "respawn" /\ ~map.paused /\ map.location = "map"
    /\ map' = [map EXCEPT !.location = "died"]
    /\ UNCHANGED <<lane, reader, campaign, replay, departure, login>>

\* A login line suspends the run without the exit step's portal reminder. Changing the log
\* path (suspend_for_new_log) goes through the same on_log_paused.
ConnectLogin ==
    /\ MapLane /\ ~map.paused
    /\ map' = [map EXCEPT !.location = "outside", !.awaiting = 0,
        !.nameAfterLeaving = @ \/ (lane = "names" /\ map.run = 1 /\ map.awaiting = 1),
        !.running = FALSE, !.primed = FALSE]
    /\ UNCHANGED <<lane, reader, campaign, replay, departure, login>>

LeaveMap ==
    /\ MapLane /\ ~map.paused /\ map.location # "outside"
    \* Eligible mechanic already observed; one reminder per run.
    /\ map' = [map EXCEPT !.location = "outside", !.awaiting = 0,
        !.nameAfterLeaving = @ \/ (lane = "names" /\ map.run = 1 /\ map.awaiting = 1),
        !.running = FALSE, !.primed = FALSE, !.pending = ~map.reminded, !.reminded = TRUE]
    /\ UNCHANGED <<lane, reader, campaign, replay, departure, login>>

DrainReminder ==
    /\ MapLane /\ map.pending
    /\ map' = [map EXCEPT !.pending = FALSE]
    /\ UNCHANGED <<lane, reader, campaign, replay, departure, login>>

PauseMap ==
    /\ lane = "unseeded" /\ map.key # "" /\ ~map.paused
    /\ map' = [map EXCEPT !.paused = TRUE, !.location = "outside",
                  !.awaiting = 0, !.running = FALSE, !.primed = FALSE]
    /\ UNCHANGED <<lane, reader, campaign, replay, departure, login>>

ResumeMap ==
    /\ lane = "unseeded" /\ map.paused
    /\ map' = [map EXCEPT !.paused = FALSE]
    /\ UNCHANGED <<lane, reader, campaign, replay, departure, login>>

SampleMap(fg) ==
    /\ lane = "unseeded"
    /\ LET allowed == ~map.paused /\ map.location # "outside" /\ map.key # ""
           credited == ~map.paused /\ map.location # "outside" /\ map.running /\ map.primed
       IN map' = [map EXCEPT !.primed = IF allowed THEN map.running /\ fg ELSE @,
                         !.seconds = IF credited /\ @ < 3 THEN @ + 1 ELSE @,
                         !.illegalTick = @ \/ (credited /\ ~allowed)]
    /\ UNCHANGED <<lane, reader, campaign, replay, departure, login>>

FinishMap ==
    /\ MapLane /\ lane # "names" /\ map.key # "" /\ ~map.paused
    \* A Finish Current command with the matching run_generation.
    /\ map' = [map EXCEPT !.key = "", !.location = "outside",
        !.completed = IF map.key = "U" THEN @ ELSE @ \cup {map.key},
        !.finishedSeeds = IF map.key = "U" THEN @ ELSE @ \cup {map.key},
        !.finishedUnseeded = @ \/ map.key = "U",
        !.running = FALSE, !.primed = FALSE, !.nameFrom = 0,
        !.pending = FALSE, !.reminded = FALSE, !.csv = @ + 1]
    /\ UNCHANGED <<lane, reader, campaign, replay, departure, login>>

\* Finish Current remembers a seeded instance. Closing the log only settles it.
EndTracking ==
    /\ MapLane /\ map.key # "" /\ ~map.paused
    /\ map' = [map EXCEPT !.key = "", !.location = "outside", !.awaiting = 0,
        !.running = FALSE, !.primed = FALSE, !.nameFrom = 0,
        !.pending = FALSE, !.reminded = FALSE, !.csv = @ + 1]
    /\ UNCHANGED <<lane, reader, campaign, replay, departure, login>>

\* Fill the real 64-entry FIFO using consecutive seeds in one area. Between
\* finishes probe any old seed, or the first seed in a different area.
CacheSize == 64
CacheVisit(area, seed) ==
    /\ lane = "fifo" /\ map.key = ""
    /\ seed \in 1..(CacheSize + 1) /\ seed <= map.csv + 1
    /\ area = "MapA" \/ (area = "MapB" /\ seed = 1)
    /\ LET hit == \E i \in DOMAIN map.recent : map.recent[i] = <<area, seed>>
       IN map' = IF hit THEN [map EXCEPT !.cachedVisit = TRUE, !.awaiting = 0]
                 ELSE [map EXCEPT !.run = @ + 1, !.key = area, !.seed = seed,
                        !.cachedVisit = FALSE, !.location = "map", !.running = TRUE,
                        !.primed = TRUE, !.awaiting = IF @ = 0 THEN map.run + 1 ELSE @]
    /\ UNCHANGED <<lane, reader, campaign, replay, departure, login>>

CacheFinish ==
    /\ lane = "fifo" /\ map.key = "MapA" /\ map.seed = map.csv + 1
    /\ LET kept == IF Len(map.recent) = CacheSize THEN Tail(map.recent) ELSE map.recent
       IN map' = [map EXCEPT !.recent = Append(kept, <<map.key, map.seed>>),
                   !.key = "", !.location = "outside", !.running = FALSE, !.primed = FALSE,
                   !.csv = @ + 1]
    /\ UNCHANGED <<lane, reader, campaign, replay, departure, login>>

\* A button from a previous generation cannot finish its replacement.
FinishRequest(g) ==
    /\ MapLane /\ lane # "names" /\ ~map.paused
    /\ IF map.key # "" /\ g = map.run THEN FinishMap ELSE UNCHANGED vars

FlushCsv ==
    /\ MapLane /\ map.csv > 0
    /\ map' = [map EXCEPT !.csv = 0]
    /\ UNCHANGED <<lane, reader, campaign, replay, departure, login>>

StartCampaign ==
    /\ lane \in {"campaign", "core"} /\ ~campaign.running /\ campaign.timer # "finished"
    /\ campaign' = [campaign EXCEPT !.running = TRUE,
                      !.timer = IF @ = "new" THEN "started" ELSE @]
    /\ UNCHANGED <<lane, reader, map, replay, departure, login>>

StopCampaign ==
    /\ lane = "campaign" /\ campaign.running
    /\ campaign' = [campaign EXCEPT !.running = FALSE, !.primed = FALSE]
    /\ UNCHANGED <<lane, reader, map, replay, departure, login>>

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
    /\ UNCHANGED <<lane, reader, map, replay, departure, login>>

CampaignArea ==
    /\ lane \in {"campaign", "core"} /\ campaign.running
    /\ campaign' = IF campaign.timer = "started"
                   THEN [campaign EXCEPT !.timer = "last act"]
                   ELSE [campaign EXCEPT !.timer = "finished", !.running = FALSE, !.primed = FALSE]
    /\ UNCHANGED <<lane, reader, map, replay, departure, login>>

CampaignLogPause ==
    /\ lane = "campaign"
    /\ campaign' = [campaign EXCEPT !.logPaused = ~@, !.afterLogPause = TRUE, !.primed = IF campaign.logPaused THEN @ ELSE FALSE]
    /\ UNCHANGED <<lane, reader, map, replay, departure, login>>

CoreElapse ==
    /\ lane = "core"
    /\ ~campaign.coreAttempted
    /\ LET inactive == campaign.timer \in {"new", "finished"}
       IN campaign' = [campaign EXCEPT
              !.coreSeconds = @ + (IF inactive THEN 0 ELSE 1),
              !.coreAttempted = TRUE]
    /\ UNCHANGED <<lane, reader, map, replay, departure, login>>

QueueInput(kind) ==
    /\ lane = "replay" /\ replay.phase = "empty"
    /\ replay' = [replay EXCEPT !.phase = "queued", !.input = kind]
    /\ UNCHANGED <<lane, reader, map, campaign, departure, login>>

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
    /\ UNCHANGED <<lane, reader, map, campaign, departure, login>>

\* Snapshot after accepting close. Another producer may send while we inspect the snapshot.
BeginInbox ==
    /\ lane = "start"
    /\ lane' = "inbox"
    /\ replay' = [phase |-> "scan", ready |-> <<"close">>, incoming |-> <<"log", "applied">>,
                  left |-> 2, sent |-> FALSE]
    /\ UNCHANGED <<reader, map, campaign, departure, login>>

PublishSwitch ==
    /\ lane = "inbox" /\ ~replay.sent
    /\ replay' = [replay EXCEPT !.sent = TRUE, !.incoming = Append(@, "switch")]
    /\ UNCHANGED <<lane, reader, map, campaign, departure, login>>

InspectNext ==
    /\ lane = "inbox" /\ replay.left > 0
    /\ LET item == Head(replay.incoming)
       IN replay' = [replay EXCEPT !.left = @ - 1, !.incoming = Tail(@),
               !.ready = IF item = "log" THEN @ ELSE Append(@, item)]
    /\ UNCHANGED <<lane, reader, map, campaign, departure, login>>

\* Fixed FIFO traces with an initially primed clock and recent input.
DepartureQueue ==
    IF lane = "pause then split"
    THEN <<"pause", "area", "late toggle", "cutoff">>
    ELSE IF lane = "late area" THEN <<"area", "cutoff">>
    ELSE <<"area", "pause", "resume", "foreground", "cutoff">>
DepartureTimes ==
    IF lane = "pause then split" THEN <<2, 3, 6, 5>>
    ELSE IF lane = "late area" THEN <<7, 5>> ELSE <<3, 4, 7, 8, 10>>

DepartureStep ==
    /\ lane \in {"pause then split", "pause then resume", "late area"}
    /\ departure.step <= Len(DepartureQueue)
    /\ LET kind == DepartureQueue[departure.step]
           observed == DepartureTimes[departure.step]
           cutoff == DepartureTimes[Len(DepartureQueue)]
           lateArea == kind = "area" /\ observed > cutoff
           at == IF lateArea THEN cutoff ELSE observed
           toggle == kind \in {"pause", "resume", "late toggle"}
                     /\ observed <= cutoff
           sample == ~departure.paused /\ (toggle \/ kind \in {"area", "foreground", "cutoff"})
           elapsed == departure.elapsed +
                      (IF sample /\ departure.primed >= 0 THEN at - departure.primed ELSE 0)
       IN departure' = [departure EXCEPT !.step = @ + 1,
            !.paused = IF toggle THEN ~@ ELSE @,
            !.elapsed = elapsed,
            !.primed = IF sample THEN IF ~lateArea /\ kind \in {"area", "foreground"} THEN at ELSE -1 ELSE @,
            !.split = IF kind = "area" THEN elapsed ELSE @]
    /\ UNCHANGED <<lane, reader, map, campaign, replay, login>>

\* 접속한 뒤 이름이 나오기 전에 끝난 캠페인. who는 실제로 접속한 캐릭터이고 Rust는 이름이
\* 나올 때까지 모른다. 로그의 이름은 파티원의 것일 수도 있어 who와 다를 수 있다. others는 다른
\* 슬롯의 캐릭터가 끝낸 기록 번호, misread는 내가 접속했는데 다른 슬롯의 이름을 읽어 버린 번호다.
LoginLane == lane = "login" /\ ~login.over
Settled(l) ==
    [l EXCEPT !.recorded = IF l.held = 0 THEN @ ELSE @ \cup {l.held}, !.held = 0]

\* 접속 줄, 로그 연결, 로그 멈춤 해제, 활성 슬롯 삭제에서 begin_login을 부른다.
TakeLoginCopy(who) ==
    /\ LoginLane
    /\ login' = [Settled(login) EXCEPT !.who = who, !.copy = TRUE, !.copyDone = login.done]
    /\ UNCHANGED <<lane, reader, map, campaign, replay, departure>>

FinishRun ==
    /\ LoginLane /\ ~login.done /\ login.runs < 2
    /\ LET id == login.runs + 1
           finished == [login EXCEPT !.done = TRUE, !.runs = id, !.held = id,
                          !.others = IF login.who = "other" THEN @ \cup {id} ELSE @]
       IN login' = IF login.copy THEN finished ELSE Settled(finished)
    /\ UNCHANGED <<lane, reader, map, campaign, replay, departure>>

\* 직접 슬롯을 고르거나 진행을 고치면 접속을 확정한다.
SettleByHand(reset) ==
    /\ LoginLane
    /\ login' = [Settled(login) EXCEPT !.copy = FALSE, !.done = @ /\ ~reset]
    /\ UNCHANGED <<lane, reader, map, campaign, replay, departure>>

\* follow_character는 이름이 접속한 캐릭터의 것인지 확인하지 못한다. 이 슬롯의 이름이면 확정한다.
ReadOwnName ==
    /\ LoginLane
    /\ login' = [Settled(login) EXCEPT !.copy = FALSE]
    /\ UNCHANGED <<lane, reader, map, campaign, replay, departure>>

\* 다른 슬롯이 추적하는 이름이면 사본을 되돌리고 슬롯을 바꾼다.
ReadOtherName ==
    /\ LoginLane
    /\ login' = IF login.copy
         THEN [login EXCEPT !.over = TRUE, !.copy = FALSE, !.done = login.copyDone, !.held = 0,
                 !.dropped = IF login.held = 0 THEN @ ELSE @ \cup {login.held},
                 !.misread = IF login.held = 0 \/ login.who = "other" THEN @ ELSE @ \cup {login.held}]
         ELSE [Settled(login) EXCEPT !.over = TRUE]
    /\ UNCHANGED <<lane, reader, map, campaign, replay, departure>>

QuitWithHeldRun ==
    /\ LoginLane
    /\ login' = [Settled(login) EXCEPT !.over = TRUE]
    /\ UNCHANGED <<lane, reader, map, campaign, replay, departure>>

Done == UNCHANGED vars

Next ==
    \/ \E s \in {"reader", "scan", "blocks", "tail", "fifo", "seeded", "unseeded", "names", "respawn", "sanctum", "login", "campaign", "core", "replay", "pause then split", "pause then resume", "late area"} : Choose(s)
    \/ \E cancel, eof \in BOOLEAN : ScanStartup(cancel, eof)
    \/ \E n \in {1, MaxPartial} : TailAppend(n)
    \/ ReadSuffix \/ ReadFragment \/ RevisitSource
    \/ \E fault \in {"cancel", "eof", "error", "ok"} : FinishBlocks(fault)
    \/ \E change \in {"same", "rotate", "truncate"} : ResumeSuffix(change)
    \/ TailNewline
    \/ ToggleReader \/ ReadPrefix \/ ReadDelimiter \/ ResetTail \/ Dispatch
    \/ \E k \in {"A", "A2", "B", "C", "U"} : Generate(k)
    \/ \E origin \in 1..3 : EnterName(origin)
    \/ DieInMap \/ ConnectLogin \/ EndTracking
    \/ CacheFinish \/ CacheVisit("MapB", 1)
    \/ /\ lane = "fifo" /\ map.key = ""
       /\ \E seed \in 1..(CacheSize + 1) : CacheVisit("MapA", seed)
    \/ LeaveMap \/ DrainReminder \/ PauseMap \/ ResumeMap \/ FlushCsv
    \/ \E g \in 0..3 : FinishRequest(g)
    \/ \E fg \in BOOLEAN : SampleMap(fg)
    \/ StartCampaign \/ StopCampaign \/ CampaignArea \/ CampaignLogPause \/ CoreElapse
    \/ \E fg \in BOOLEAN : CampaignForeground(fg)
    \/ \E kind \in {"on time", "late", "stale", "paused", "foreground", "late foreground", "other foreground", "pause toggle", "late toggle"} : QueueInput(kind)
    \/ \E who \in {"own", "other"} : TakeLoginCopy(who)
    \/ \E reset \in BOOLEAN : SettleByHand(reset)
    \/ FinishRun \/ ReadOwnName \/ ReadOtherName \/ QuitWithHeldRun
    \/ BeginInbox \/ PublishSwitch \/ InspectNext
    \/ ReplayCutoff \/ DepartureStep \/ Done

StartupReadRespectsCancellation ==
    [][(\E eof \in BOOLEAN : ScanStartup(TRUE, eof)) => reader'.scan = "cancelled"]_vars
TailLimitAndRecovery ==
    [][/\ (TailAppend(1) => reader'.oversized = (reader.bytes = MaxPartial))
       /\ (TailNewline => /\ reader'.bytes = 0 /\ ~reader'.oversized
                          /\ reader'.emitted = (IF reader.bytes = MaxPartial THEN MaxPartial ELSE 0))]_vars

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
CoreTimerRejectsInactiveElapse ==
    [][(CoreElapse /\ campaign.timer \in {"new", "finished"}) =>
        campaign'.coreSeconds = campaign.coreSeconds]_vars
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

\* Extending an unfinished line cannot relabel its first bytes. A file that ends mid-line at the
\* resume point leaves a pause-generation line, so its rest is dropped; a finished one leaves none.
PartialLineKeepsGeneration ==
    /\ [][(ReadPrefix /\ reader.partial # -1) =>
           reader'.partial = reader.partial]_vars
    /\ [][(ToggleReader /\ reader.gen = 1) =>
           reader'.partial = (IF reader'.open THEN reader.gen ELSE -1)]_vars

\* A newline consumes the partial line; a mixed-generation line is discarded.
DelimiterConsumesPartialLine ==
    [][ReadDelimiter =>
        /\ reader'.partial = -1
        /\ (reader.partial \notin {-1, reader.gen} => reader'.chunk = -1)]_vars

\* Outside runs have no live clock; paused or finished runs cannot be inside.
MapLocationMatchesClock ==
    /\ (map.running <=> map.location # "outside")
    /\ (map.location = "outside" => ~map.primed)
    /\ ((map.paused \/ map.key = "") => map.location = "outside")

\* A suspended run cannot accept a name on its old latch.
OutsideRunHasNoNameLatch ==
    (map.key # "" /\ map.location = "outside") => map.awaiting = 0

\* An instance still in the finish cache cannot become the active run.
CompletedKeyIsNeverActive == map.key \notin map.completed

\* Opening a different run advances its identity. Re-entry, a PoE2 respawn, and the
\* next sanctum room preserve it.
MapGenerationTracksRun ==
    [][map'.run = map.run +
        (IF map'.key \notin {"", map.key} /\ ~Reseeded(map'.key) THEN 1 ELSE 0)]_vars

\* A new seed for the same area keeps the run only while the player is still in place.
\* Leaving, logging in, or a new PoE2 seed without a death starts another run.
NewSeedKeepsRunOnlyInPlace ==
    [][(lane \in {"respawn", "sanctum"} /\ map.key # "" /\ map'.key \notin {"", map.key}) =>
        ((map'.run = map.run) <=>
            (map.location = "died" \/ (lane = "sanctum" /\ map.location = "map")))]_vars

\* A login line stops the clock and the name latch but keeps the run and its rows.
LoginSuspendsRun ==
    [][ConnectLogin =>
        /\ map'.location = "outside" /\ ~map'.running /\ ~map'.primed /\ map'.awaiting = 0
        /\ map'.key = map.key /\ map'.run = map.run /\ map'.csv = map.csv]_vars

\* Queue one finished row for each retired run, including manual finishes.
MapCsvTracksRetiredRuns ==
    [][~FlushCsv =>
        map'.csv = map.csv +
            (IF map.key # "" /\ (map'.key = "" \/ map'.run # map.run) THEN 1 ELSE 0)]_vars

\* Entry clears the latch on a revisit and preserves an outstanding latch on replacement.
MapEntryMaintainsNameLatch ==
    [][(\E k \in {"A", "A2", "B", "C", "U"} : Generate(k)) =>
        IF map'.run = map.run THEN map'.awaiting = 0
        ELSE IF map.awaiting = 0 THEN map'.awaiting = map'.run
        ELSE map'.awaiting = map.awaiting]_vars

\* A notice consumes its latch and can update only the run that armed it.
NameNoticeConsumesMatchingLatch ==
    [][(\E origin \in 1..3 : EnterName(origin)) =>
        /\ map'.awaiting = 0
        /\ (map'.nameFrom # map.nameFrom => map.awaiting = map.run)]_vars

\* Entering from a stopped clock primes it on the modeled foreground sample.
MapEntryPrimesStoppedClock ==
    [][((\E k \in {"A", "A2", "B", "C", "U"} : Generate(k)) /\
        map'.location = "map" /\ (~map.running \/ map'.key # map.key)) =>
        map'.primed]_vars

\* A new run clears reminder history; record the eligible portal reminder modeled at exit.
MapReminderFollowsRun ==
    [][/\ (map'.run # map.run => ~map'.reminded)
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

\* 끝난 캠페인은 보류, 기록, 버림 가운데 정확히 한 곳에 있다.
FinishedRunHasOneOutcome ==
    lane = "login" => \A i \in 1..login.runs :
        LET places == {p \in {"held", "recorded", "dropped"} :
                (p = "held" /\ login.held = i) \/ (p = "recorded" /\ i \in login.recorded)
                \/ (p = "dropped" /\ i \in login.dropped)}
        IN \E only \in {"held", "recorded", "dropped"} : places = {only}

\* 슬롯을 바꾸며 버리는 기록은 다른 캐릭터가 끝낸 것이거나, 접속한 채 다른 슬롯에 등록된
\* 파티원의 이름을 읽어 버린 것뿐이다.
OwnRunDroppedOnlyOnMisreadName == login.dropped \subseteq (login.others \cup login.misread)

\* 사본이 있는 동안에는 누구의 기록인지 모르므로 저장하지 않는다.
UnnamedRunIsHeld ==
    [][(login.copy /\ FinishRun) => login'.recorded = login.recorded]_vars

\* 이름으로 슬롯을 바꾸면 접속한 뒤 끝난 기록을 저장하지 않는다.
SwitchDiscardsHeldRun ==
    [][(ReadOtherName /\ login.copy) =>
        (login'.held = 0 /\ login'.recorded = login.recorded)]_vars
LogCloseKeepsCache ==
    [][EndTracking =>
        /\ map'.completed = map.completed /\ map'.finishedSeeds = map.finishedSeeds
        /\ map'.key = "" /\ map'.awaiting = 0 /\ map'.csv = map.csv + 1]_vars

\* Independently derive the suffix and admissible probes from the number of
\* successful manual finishes. A cache hit must not promote the key.
FinishCacheInOrder ==
    lane = "fifo" =>
        /\ map.csv \in 0..65
        /\ Len(map.recent) = (IF map.csv > 64 THEN 64 ELSE map.csv)
        /\ \A i \in DOMAIN map.recent :
                map.recent[i] = <<"MapA", map.csv - Len(map.recent) + i>>
        /\ map.run = map.csv + (IF map.key = "" THEN 0 ELSE 1)
        /\ (map.key = "MapA" => map.seed > map.csv \/ map.seed <= map.csv - 64)
FinishCacheAtCapacity ==
    lane = "fifo" =>
        IF map.key = "" THEN
            /\ ENABLED (CacheVisit("MapB", 1) /\ map'.key = "MapB")
            /\ \A seed \in 1..65 : seed <= map.csv + 1 =>
                ENABLED (CacheVisit("MapA", seed) /\
                    (map'.key = "" <=> (seed <= map.csv /\ seed > map.csv - 64)))
        ELSE (map.key = "MapA" /\ map.seed = map.csv + 1) => ENABLED CacheFinish

TailResetClearsPrefix ==
    lane = "reader" /\ reader.chunk = -1 /\ reader.partial # -1 =>
        ENABLED (ResetTail /\ reader'.partial = -1)
DispatchHonorsGeneration ==
    [][(lane = "reader" /\ reader.chunk # -1 /\ reader'.chunk = -1) =>
        (reader'.sent <=> (reader.chunk = reader.gen /\ reader.chunk \in {0, 2}))]_vars
StaleFinishStaysPut ==
    MapLane /\ lane # "names" /\ ~map.paused =>
        \A g \in 0..3 : (map.key = "" \/ g # map.run) =>
             ENABLED (FinishRequest(g) /\ UNCHANGED map)
\* Each sample represents one second of recent input. Saturate the observation at 3.
MapClockFollowsPreviousFocus ==
    [][(\E fg \in BOOLEAN : SampleMap(fg)) =>
        map'.seconds = map.seconds +
            (IF map.primed /\ map.seconds < 3 THEN 1 ELSE 0)]_vars
MapSamplePrimesNextInterval ==
    [][\A fg \in BOOLEAN : SampleMap(fg) =>
        (map'.primed <=> (fg /\ map.running))]_vars
LateAreaSplitsAtCutoff ==
    lane = "late area" /\ departure.step > 1 =>
        departure.split = 5 /\ departure.elapsed = 5 /\ departure.primed = -1
PendingWork ==
    CASE lane = "reader" -> reader.chunk # -1
      [] lane = "inbox" -> replay.left > 0
      [] lane = "replay" -> replay.phase = "queued"
      [] lane \in {"late area", "pause then split", "pause then resume"} ->
             departure.step <= Len(DepartureQueue)
      [] OTHER -> FALSE
DrainProgress == WF_vars(Next) => (PendingWork ~> ~PendingWork)

\* A returning scan could otherwise lose one of the failure or retry
\* routes. Rotation and truncation reset the offset but differ on revisit.
BlockAlternatives ==
    lane = "blocks" =>
        /\ (reader.scan \in {"cancelled", "short", "failed"} =>
             ENABLED (Next /\ reader'.scan = "suffix"))
        /\ (reader.scan = "suffix" =>
             \A result \in {"cancelled", "partial"}: ENABLED (Next /\ reader'.scan = result))
        /\ (reader.scan = "partial" =>
             \A result \in {"short", "failed", "ready"}: ENABLED (Next /\ reader'.scan = result))
        /\ (reader.scan = "ready" =>
             \A change \in {"same", "rotate", "truncate"}:
                 ENABLED (ResumeSuffix(change) /\ Next /\
                          reader'.rotated = (change = "rotate") /\
                          reader'.bytes = (IF change = "same" THEN StartupSize ELSE 0)))

BlockScanReturns ==
    WF_vars(Next) =>
        /\ ((lane = "blocks" /\ reader.scan \in {"suffix", "partial"})
             ~> (reader.scan \in {"cancelled", "short", "failed", "ready"}))
        /\ ((lane = "blocks" /\ reader.scan = "ready") ~> (reader.scan = "resumed"))
        /\ ((lane = "blocks" /\ reader.scan = "resumed") ~> (reader.scan = "rechecked"))
====
