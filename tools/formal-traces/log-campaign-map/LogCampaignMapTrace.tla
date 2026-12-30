---- MODULE LogCampaignMapTrace ----
EXTENDS LogCampaignMap, RustEvents

VARIABLE delivery

TimerView(c) ==
    <<c.timer # "new", c.timer = "finished", c.coreSeconds,
      CASE c.timer = "last act" -> 5 [] c.timer = "finished" -> 6 [] OTHER -> 0>>

MapView(m) ==
    IF m.key = "" THEN <<0, "", FALSE, 0, m.csv>> ELSE
    <<m.run, IF lane = "sanctum" THEN "SanctumRoom" ELSE IF m.key = "B" THEN "MapB"
             ELSE IF m.key = "C" THEN "MapC" ELSE "MapA",
      m.location # "outside", m.nameFrom, m.csv>>

Observe(e) ==
    CASE e.op = "Choose" -> Choose(e.arg) /\ e.after = lane'
      [] e.op = "ReadSuffix" ->
          /\ ReadSuffix /\ e.after = <<EarlierSize, MaxPartial, reader'.bytes, 1>>
      [] e.op = "ReadFragment" ->
          /\ ReadFragment /\ e.after = <<0, EarlierSize, reader'.bytes - reader.bytes, 2>>
      [] e.op = "FinishBlocks" ->
          /\ FinishBlocks(e.arg)
          /\ e.after = <<reader'.scan, 2, IF reader.scan = "suffix" THEN 1 ELSE 3,
                         reader'.scan = "ready">>
      [] e.op = "ResumeSuffix" ->
          /\ ResumeSuffix(e.arg) /\ e.after = <<reader'.bytes, 1, reader'.emitted>>
      [] e.op = "RevisitSource" ->
          /\ RevisitSource /\ e.arg = ContinuationSize /\ e.after = reader'.bytes
      [] e.op = "ScanStartup" -> ScanStartup(e.arg[1], e.arg[2]) /\ e.after = reader'.scan
      [] e.op \in {"TailAppend", "TailNewline"} ->
          /\ IF e.op = "TailAppend" THEN TailAppend(e.arg) ELSE TailNewline
          /\ e.after = <<IF reader'.oversized THEN 1 ELSE 0, reader'.emitted>>
      [] e.op = "ReadPrefix" -> ReadPrefix /\ e.after = (IF reader'.chunk = -1 THEN 0 ELSE 1)
      [] e.op = "ResetTail" -> ResetTail /\ e.after = 0 /\ reader'.partial = -1
      [] e.op = "ReadDelimiter" -> ReadDelimiter /\ e.after = (IF reader'.chunk = -1 THEN 0 ELSE 1)
      [] e.op = "StartCampaign" -> StartCampaign /\ e.after = TimerView(campaign')
      [] e.op = "CoreElapse" -> CoreElapse /\ e.arg = 1 /\ e.after = TimerView(campaign')
      [] e.op = "CampaignArea" ->
          /\ CampaignArea /\ e.arg = (IF campaign.timer = "started" THEN 6 ELSE 10)
          /\ e.after = TimerView(campaign')
      [] e.op = "Generate" -> Generate(e.arg) /\ e.after = <<e.arg # "U", MapView(map')>>
      [] e.op = "EnterName" ->
          \* With no pending latch Rust consumes the line without a map change.
          /\ lane = "names" /\ ~map.paused /\ e.arg \in 0..map.run
          /\ IF map.awaiting = 0 THEN Done ELSE EnterName(e.arg)
          /\ e.after = <<map'.nameFrom # map.nameFrom, MapView(map')>>
      [] e.op = "LeaveMap" -> LeaveMap /\ e.after = MapView(map')
      [] e.op = "ConnectLogin" -> ConnectLogin /\ e.after = MapView(map')
      [] e.op = "DieInMap" -> DieInMap /\ e.after = MapView(map')
      [] e.op = "CacheVisit" ->
          /\ CacheVisit(e.arg[1], e.arg[2]) /\ e.arg[3] \in {80, 81}
          /\ LET opened == map'.key # "" IN
              e.after = <<opened, IF opened THEN map'.run ELSE 0, map'.key,
                          IF opened THEN e.arg[3] ELSE 0, map'.csv>>
      [] e.op \in {"FinishMap", "CacheFinish", "EndTracking"} ->
          /\ CASE e.op = "FinishMap" -> FinishRequest(e.arg)
               [] e.op = "CacheFinish" -> CacheFinish /\ e.arg = map.run
               [] OTHER -> EndTracking
          /\ e.after = <<map'.csv = map.csv + 1, map'.key # "", map'.csv>>
      [] e.op = "SampleMap" ->
          /\ SampleMap(e.arg)
          /\ e.after = <<map'.seconds # map.seconds, map'.seconds, map'.location # "outside">>
      [] e.op = "PauseMap" ->
          /\ PauseMap
          /\ e.after = <<map.location # "outside", map'.seconds, map'.location # "outside">>
      [] e.op = "FlushCsv" -> FlushCsv /\ e.after = map.csv
      [] OTHER -> FALSE

\* These are diagnostic witnesses, outside the default safety configuration.
\* A missing witness, or a failure in an ordered control, must also fail replay.
ExitWitnesses == {"name_after_town", "name_after_login"}
ThirdWitnesses == {"name_after_third_map"}
SeedlessWitnesses == {"seedless_reentry", "malformed_seed_reentry"}
Controls ==
    {"name_in_town_order", "name_during_town", "name_before_login",
     "name_during_login", "name_in_order", "name_first_late",
     "name_second_late", "name_all_last", "late_name",
     "seeded_after_finish", "seedless_before_finish"}
DeliveryCases == ExitWitnesses \cup ThirdWitnesses \cup SeedlessWitnesses \cup Controls

DiagnosticWitnesses ==
    /\ DeliveryCases \subseteq DOMAIN Cases
    /\ TraceDone =>
        /\ (~NameOriginAfterTown <=> traceName \in ExitWitnesses)
        /\ (~NameOriginAfterThirdGeneration <=> traceName \in ThirdWitnesses)
        /\ (~FinishedUnseededInstanceNeverReopens <=> traceName \in SeedlessWitnesses)

TraceInit == Init /\ BeginTrace
TraceNext ==
    \/ /\ AdvanceTrace /\ Observe(RustEvent)
    \/ /\ EndTrace /\ UNCHANGED vars

ModelStepAllowed == [][Next]_<<vars, traceName, traceIndex>>
ObservationIsChecked == [][CheckedAdvance(Observe)]_<<traceName, traceIndex>>
ReplayCompletes == WF_<<vars, traceName, traceIndex>>(TraceNext) => <>TraceDone

\* Trace indices identify occurrences, including two identical generation lines.
\* Choose and FlushCsv are test boundaries, FinishMap comes from the UI.
Events == Cases[traceName]
NextMenuIndex == traceIndex + Len(delivery.ready) + Len(delivery.menu)
LogsFrom(start) ==
    SelectSeq([i \in 1..(Len(Events) - start) |-> start + i - 1],
              LAMBDA i: Events[i].op # "FinishMap")
InDelivery == traceName \in DeliveryCases /\ traceIndex \in 2..(Len(Events) - 1)

DeliveryInit ==
    /\ TraceInit
    /\ delivery = [unread |-> IF traceName \in DeliveryCases THEN LogsFrom(2) ELSE <<>>,
                   readerQ |-> <<>>, menu |-> <<>>, ready |-> <<>>]

\* A single reader may run ahead of the pump. Only the order of successful
\* menu submissions is fixed by the position of the click in the Rust trace.
Enqueue ==
    \/ /\ delivery.unread # <<>> /\ Len(delivery.readerQ) < 1024
       /\ delivery' = [delivery EXCEPT !.readerQ = Append(@, Head(delivery.unread)),
                                        !.unread = Tail(@)]
    \/ /\ NextMenuIndex < Len(Events)
       /\ IF Events[NextMenuIndex].op = "FinishMap"
          THEN /\ map.key # "" /\ Events[NextMenuIndex].arg = map.run
               /\ delivery' = [delivery EXCEPT !.menu = Append(@, NextMenuIndex)]
          ELSE /\ delivery.readerQ # <<>>
               /\ delivery' = [delivery EXCEPT !.menu = Append(@, Head(delivery.readerQ)),
                                                !.readerQ = Tail(@)]

\* Inbox::wait takes one command. A retain_commands inspection visits ready
\* first and moves the current channel snapshot to its back.
StageCommands ==
    /\ delivery.menu # <<>>
    /\ \/ /\ delivery.ready = <<>>
          /\ delivery' = [delivery EXCEPT !.ready = <<Head(delivery.menu)>>, !.menu = Tail(@)]
       \/ delivery' = [delivery EXCEPT !.ready = @ \o delivery.menu, !.menu = <<>>]

Consume ==
    /\ AdvanceTrace
    /\ IF delivery.ready # <<>>
       THEN /\ Observe(Events[Head(delivery.ready)])
            /\ delivery' = [delivery EXCEPT !.ready = Tail(@)]
       ELSE /\ delivery.menu # <<>>
            /\ Observe(Events[Head(delivery.menu)])
            /\ delivery' = [delivery EXCEPT !.menu = Tail(@)]

DeliveryNext ==
    IF InDelivery
    THEN \/ /\ (Enqueue \/ StageCommands)
            /\ UNCHANGED <<vars, traceName, traceIndex>>
         \/ Consume
    ELSE TraceNext /\ UNCHANGED delivery

DeliveryInputs ==
    traceName \in DeliveryCases =>
        /\ Events[1].op = "Choose" /\ Events[Len(Events)].op = "FlushCsv"
        /\ \A i \in 2..(Len(Events) - 1):
            Events[i].op \in {"Generate", "EnterName", "ConnectLogin", "LeaveMap", "FinishMap"}

DeliveryOrder ==
    traceName \in DeliveryCases /\ traceIndex > 1 =>
        /\ (delivery.ready \o delivery.menu) =
               [i \in 1..(NextMenuIndex - traceIndex) |-> traceIndex + i - 1]
        /\ (delivery.readerQ \o delivery.unread) = LogsFrom(NextMenuIndex)
        /\ (traceIndex >= Len(Events) => NextMenuIndex = traceIndex)

\* This subset uses a live window and a valid click after the first run is visible.
FinishTargetsOpenRun ==
    traceName \in DeliveryCases =>
        \A i \in traceIndex..(NextMenuIndex - 1):
            Events[i].op = "FinishMap" => map.key # "" /\ map.run = Events[i].arg

\* In the names lane A, B and C are fresh, distinct runs. Count only
\* generations preceding this notice in the file, independent of the latch.
GenerationCount(i) ==
    Len(SelectSeq(SubSeq(Events, 1, i - 1), LAMBDA e: e.op = "Generate"))

WrongNameRequiresLateInput ==
    traceName \in DeliveryCases /\ lane = "names" =>
        /\ map.run = GenerationCount(traceIndex)
        /\ ~AwaitingNameMatchesCurrentRun =>
            \E i \in 2..(traceIndex - 1):
                /\ Events[i].op = "EnterName" /\ Events[i].arg = map.nameFrom
                /\ GenerationCount(i) > map.nameFrom

ReopenRequiresFinishBetweenLines ==
    traceName \in DeliveryCases /\ lane = "unseeded" =>
        (~FinishedUnseededInstanceNeverReopens <=>
            \E i, j \in 2..(traceIndex - 1):
                /\ i < j /\ Events[i].op = "FinishMap" /\ GenerationCount(i) > 0
                /\ Events[j].op = "Generate" /\ Events[j].arg = "U")

DeliveryCompletes ==
    WF_<<vars, traceName, traceIndex, delivery>>(DeliveryNext) => <>TraceDone
====
