---- MODULE Win32HookCaptureTrace ----
EXTENDS Win32HookCapture, RustEvents

VARIABLE pressedAt
TraceInit ==
    /\ Init /\ BeginTrace /\ pressedAt = 0
    /\ part = CASE RustEvent.op = "PublishScene" -> "wheel"
                 [] RustEvent.op = "HoldDown" -> "hold"
                 [] OTHER -> "retry"

\* Before a new press, a one-slot channel can drain and retry retained
\* endings. Contention, command posting and mode changes are not core calls.
Environment(e) ==
    CASE e.op = "PublishScene" ->
            BeginSceneWrite \/ (WriteScene /\ sc_shown' = Scene(e.arg[1], e.arg[2]))
      [] e.op = "WheelInput" -> SyncMode
      [] e.op = "PasteInput" -> EnterWheel
      [] e.op = "Down" ->
            rt_key = "up" /\ (RtConsume \/ (rt_queue = <<>> /\ RtWatchdog))
      [] OTHER -> FALSE

Machine(phase) ==
    <<phase, IF rt_key' = "owned" /\ ~rt_long' THEN pressedAt' + 100 ELSE -1, rt_long'>>

Down(e) ==
    /\ IF rt_key = "up" THEN RtPress /\ rt_key' = "owned" /\ pressedAt' = e.arg
       ELSE RtIgnored("repeat") /\ UNCHANGED pressedAt
    /\ e.after = Machine("none")

Deadline(e) ==
    /\ UNCHANGED pressedAt
    /\ IF rt_key # "owned" \/ rt_long THEN RtIgnored("timer") /\ e.after = Machine("none")
       ELSE IF e.arg - pressedAt < 100 THEN RtIgnored("early") /\ e.after = Machine("none")
       ELSE RtDeadline /\ e.after = Machine("long")

\* The raw machine returns no second phase after Long. Dispatcher retains
\* a trailing Release for that press, including Long first detected on Up.
Up(e) ==
    /\ UNCHANGED pressedAt
    /\ IF rt_key = "up" THEN RtIgnored("stray") /\ e.after = Machine("none")
       ELSE LET phase == IF rt_key # "owned" \/ rt_long THEN "none"
                         ELSE IF e.arg - pressedAt < 100 THEN "short" ELSE "long"
                endings == CASE rt_key = "canceled" -> <<>>
                             [] rt_long -> <<"release">>
                             [] phase = "long" -> <<"long", "release">>
                             [] OTHER -> <<"short">>
            IN /\ RtRelease(FALSE)
               /\ rt_queue' \o rt_pending' = rt_queue \o rt_pending \o endings
               /\ e.after = Machine(phase)

Hold(e) ==
    LET due == e.arg - pressedAt >= 100
    IN /\ CASE e.op = "HoldDown" -> HoldDown
            [] e.op = "HoldTimer" -> HoldTimer(due)
            [] e.op = "HoldUp" -> HoldUp(due, TRUE)
            [] OTHER -> HoldCancel
       /\ pressedAt' = IF e.op = "HoldDown" /\ detail.state = "idle" THEN e.arg ELSE pressedAt
       /\ e.after = <<detail'.phase, IF detail'.state = "waiting" THEN pressedAt' + 100 ELSE -1,
                      detail'.state = "open">>

Observe(e) ==
    CASE e.op = "Down" -> Down(e)
      [] e.op \in {"HoldDown", "HoldTimer", "HoldUp", "HoldCancel"} -> Hold(e)
      [] e.op = "Deadline" -> Deadline(e)
      [] e.op = "Reset" -> RtWheelCancel /\ UNCHANGED pressedAt /\ e.after = Machine("none")
      [] e.op = "Up" -> Up(e)
      [] e.op = "PublishScene" ->
            /\ PublishSceneFlag /\ UNCHANGED pressedAt
            /\ sc_shown = Scene(e.arg[1], e.arg[2]) /\ e.after = sc_active'
      [] e.op \in {"WheelInput", "PasteInput"} ->
            /\ ~wh_sync_pending /\ UNCHANGED pressedAt
            /\ wh_mode = (IF e.op = "WheelInput" THEN "Default" ELSE "Wheel")
            /\ WheelInput /\ wh_last_spot' = e.arg /\ wh_last_active' = sc_active
            /\ IF e.op = "WheelInput" THEN e.after = wh_last_event' ELSE e.after = (wh_last' = "passed")
      [] OTHER -> FALSE

TraceNext ==
    \/ /\ AdvanceTrace /\ Observe(RustEvent)
       /\ IF part = "hold" THEN UNCHANGED primary ELSE UNCHANGED detail
    \/ /\ traceIndex <= Len(Cases[traceName])
       /\ Environment(RustEvent) /\ UNCHANGED <<traceName, traceIndex, pressedAt, detail>>
    \/ /\ EndTrace /\ UNCHANGED <<vars, pressedAt>>

ModelStepAllowed == [][Next]_<<vars, traceName, traceIndex>>
ObservationIsChecked == [][CheckedAdvance(Observe)]_<<traceName, traceIndex>>
ReplayCompletes == WF_<<vars, traceName, traceIndex>>(TraceNext) => <>TraceDone
====
