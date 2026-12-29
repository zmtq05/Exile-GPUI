---- MODULE LogCampaignMapTrace ----
EXTENDS LogCampaignMap, RustEvents

TimerView(c) ==
    <<c.timer # "new", c.timer = "finished", c.coreSeconds,
      CASE c.timer = "last act" -> 5 [] c.timer = "finished" -> 6 [] OTHER -> 0>>

MapView(m) ==
    <<m.run, IF lane = "sanctum" THEN "SanctumRoom" ELSE IF m.key = "B" THEN "MapB"
             ELSE IF m.key = "C" THEN "MapC" ELSE "MapA",
      m.location # "outside", m.nameFrom, m.csv>>

Observe(e) ==
    CASE e.op = "Choose" -> Choose(e.arg) /\ e.after = lane'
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
      [] e.op = "Generate" -> Generate(e.arg) /\ e.after = MapView(map')
      [] e.op = "EnterName" ->
          /\ EnterName(IF e.arg = "first" THEN 1 ELSE 2) /\ e.after = MapView(map')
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

TraceInit == Init /\ BeginTrace
TraceNext ==
    \/ /\ AdvanceTrace /\ Observe(RustEvent)
    \/ /\ EndTrace /\ UNCHANGED vars

ModelStepAllowed == [][Next]_<<vars, traceName, traceIndex>>
ObservationIsChecked == [][CheckedAdvance(Observe)]_<<traceName, traceIndex>>
ReplayCompletes == WF_<<vars, traceName, traceIndex>>(TraceNext) => <>TraceDone
====
