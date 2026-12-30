---- MODULE MapLogTrace ----
EXTENDS LogCampaignMap, MapLogWindows, TLC

\* The file provides observations only. The first two entries of each trial
\* are hypothetical local notice origins. The third is a click AFTER event n.
VARIABLES windowNo, trial, pos, clicked, prior, emptyMap
allVars == <<vars, windowNo, trial, pos, clicked, prior, emptyMap>>
\* Reuse the original initial record, overriding only the window boundary.
Base == INSTANCE LogCampaignMap WITH map <- emptyMap
W == Windows[windowNo]
Rows == W.events
First == Rows[1]
Last == Rows[Len(Rows)]
NamesWindow == W.kind \in {"exit", "third"}
LocalLane == IF NamesWindow THEN "names" ELSE W.kind
Active(m) == IF m.key = "" THEN 0 ELSE First.run - 1 + m.run

Trials ==
    CASE W.kind = "exit" -> {<<1,0,0>>, <<2,0,0>>}
      [] W.kind = "third" -> {<<1,2,0>>, <<1,3,0>>, <<2,1,0>>, <<2,3,0>>}
      [] OTHER -> {<<0,0,n>> : n \in {0, First.n, Last.n, W.probeAt, W.extra}}

PairKey == IF W.kind = "unseeded" THEN "U" ELSE "A"

\* Keep local run numbers 1..3 for the original diagnostics. An older
\* owner is tagged with its negative report number so it cannot alias A.
Owner(r) == IF r = First.run THEN 1 ELSE -r
BoundaryMap ==
    LET retained == ~First.fresh
        inside == retained \/ prior # 0
    IN [emptyMap EXCEPT
        !.run = IF retained THEN 1 ELSE 0,
        !.key = IF retained THEN PairKey ELSE IF inside THEN "previous" ELSE "",
        !.location = IF inside THEN "map" ELSE "outside",
        !.running = inside, !.primed = inside, !.awaiting = Owner(prior)]

TraceInit ==
    /\ Base!Init
    /\ windowNo \in DOMAIN Windows
    /\ trial \in Trials
    /\ prior \in IF NamesWindow THEN {W.awaitingRun, 0} ELSE {W.awaitingRun}
    /\ map = BoundaryMap
    /\ pos = 0 /\ clicked = FALSE

\* Between the arming row and the boundary every v1 row must be a new run.
\* Check the run independently from its distance, then check both sides of
\* the first Generate, before any hypothetical click.
LatchRestored ==
    LET previousRun == IF First.fresh THEN First.run - 1 ELSE First.run
        restored == IF map.awaiting <= 0 THEN -map.awaiting ELSE First.run - 1 + map.awaiting
        after == IF ~First.fresh THEN 0 ELSE IF prior = 0 THEN First.run ELSE prior
    IN /\ IF W.armedAt = 0 THEN W.awaitingRun = 0
          ELSE /\ W.armedAt < First.n /\ W.awaitingRun > 0
               /\ previousRun - W.awaitingRun = First.n - W.armedAt - 1
       /\ (pos = 0 => restored = prior)
       /\ (pos = 0 /\ prior # 0 => Active(map) = previousRun)
       /\ (pos = 1 /\ ~clicked => restored = after)

SameKey(a,b) ==
    /\ a.area = b.area /\ a.seed = b.seed
    /\ a.seed = 0 => a.level = b.level

WindowShape ==
    /\ First.kind = "map"
    /\ IF NamesWindow THEN
          /\ First.fresh /\ Last.kind = "entered"
          /\ IF W.kind = "exit" THEN
                /\ Rows[2].kind \in {"town", "login"}
                /\ Rows[Len(Rows)-1].kind = "map"
                /\ ~SameKey(First, Rows[Len(Rows)-1])
             ELSE
                /\ Len(Rows) = 5 /\ Rows[2].kind = "map"
                /\ Rows[3].kind = "entered" /\ Rows[4].kind = "map"
                /\ ~SameKey(First, Rows[2]) /\ ~SameKey(Rows[2], Rows[4])
       ELSE
          /\ Last.kind = "map" /\ SameKey(First, Last)
          /\ (First.seed = 0 <=> W.kind = "unseeded")
          /\ \A i \in 2..(Len(Rows)-1) : Rows[i].kind # "map"

\* A changed display requires an accepted, nonblank label. A known different
\* pack label must change on acceptance. With no pack, an opaque area ID can
\* already equal the notice. The report also trims pack labels, unlike Rust.
DisplayChange(e, accepted, expected) ==
    /\ e.renamed => accepted /\ e.label # 0
    /\ (accepted /\ e.label # 0 /\ expected # 0 /\ e.label # expected) => e.renamed

Notice(e) ==
    IF NamesWindow THEN
        IF map.awaiting = 0
        THEN Done /\ ~e.renamed
        ELSE /\ EnterName(IF map.run = 2 THEN trial[1] ELSE trial[2])
             /\ DisplayChange(e, map'.nameFrom # map.nameFrom, Rows[pos].expected)
    ELSE
        \* Identity lanes have no EnterName. Only the immediate successor
        \* can use a live latch belonging to the retained generation.
        /\ Done
        /\ ~clicked => DisplayChange(e, pos = 1 /\ map.awaiting = map.run, First.expected)

ObservedStep(e) ==
    /\ e.n = First.n + pos
    /\ CASE e.kind = "map" ->
              Generate(IF NamesWindow THEN <<"A","B","C">>[map.run+1]
                       ELSE PairKey)
          [] e.kind = "login" -> ConnectLogin
          [] e.kind \in {"town","hideout","other"} ->
              IF map.location = "outside" THEN Done ELSE LeaveMap
          [] e.kind = "entered" -> Notice(e)
          [] e.kind = "side" -> ~NamesWindow /\ Done
          [] OTHER -> FALSE
    \* After an intervention the unmodified Rust stream is checked only on
    \* the no-click path. The separate Rust probe constrains its own branch.
    /\ IF ~clicked THEN
           /\ Active(map') = e.run
           /\ e.fresh = (map'.run # map.run)
       ELSE (trial[3] = W.probeAt /\ e.n = Last.n) => Active(map') = W.probeRun

ClickDue == ~clicked /\ trial[3] # 0 /\ pos > 0 /\ Rows[pos].n = trial[3]
Complete == pos = Len(Rows) /\ ~ClickDue

\* Progress alone cannot certify an assumption: the model must consume each
\* chosen origin, and the simulated click cannot slide past its boundary.
AssumptionsApplied ==
    /\ (NamesWindow =>
         map.nameNotices =
             (IF W.kind = "third" /\ pos >= 3 THEN {trial[1]} ELSE {})
             \cup (IF pos = Len(Rows)
                   THEN {IF W.kind = "exit" THEN trial[1] ELSE trial[2]} ELSE {}))
    /\ (clicked => trial[3] # 0 /\ pos > 0 /\ Rows[pos].n >= trial[3])
    /\ (trial[3] # 0 /\ pos > 0 /\ Rows[pos].n > trial[3] => clicked)
    /\ (Complete => (clicked <=> trial[3] # 0))

\* Report the actual three diagnostic predicates, not a classification
\* computed from the input rule name. The driver requires every terminal.
DiagnosticMask ==
    (IF NameOriginAfterTown THEN 0 ELSE 1)
    + (IF NameOriginAfterThirdGeneration THEN 0 ELSE 2)
    + (IF FinishedUnseededInstanceNeverReopens THEN 0 ELSE 4)

TraceNext ==
    /\ UNCHANGED <<windowNo, trial, prior, emptyMap>>
    /\ CASE lane = "start" -> Choose(LocalLane) /\ UNCHANGED <<pos, clicked>>
          [] ClickDue ->
                /\ map.key # "" /\ Active(map) = First.run
                /\ FinishRequest(map.run) /\ map'.key = ""
                /\ clicked' = TRUE /\ UNCHANGED pos
          [] Complete ->
                /\ Done /\ UNCHANGED <<pos, clicked>>
                /\ PrintT(<<"result", windowNo, prior, trial[1], trial[2], trial[3],
                            DiagnosticMask, Active(map), map.nameFrom>>)
          [] OTHER ->
                /\ ObservedStep(Rows[pos+1])
                /\ pos' = pos + 1 /\ UNCHANGED clicked

ModelStepAllowed == [][Next]_allVars
ReplayCompletes == WF_allVars(TraceNext) => <>Complete
====
