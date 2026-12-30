---- MODULE OmniMenuPasteTrace ----
EXTENDS OmniMenuPaste, RustEvents

VARIABLES menuId, widgetId, captured
openings == <<menuId, widgetId, captured>>

TraceInit ==
    /\ Init /\ BeginTrace /\ delay.enabled = (RustEvent.op = "DelayShow")
    /\ menuId = 0 /\ widgetId = 0 /\ captured = <<"none", 0>>

Environment(e) ==
    /\ e.op = "Publish"
    /\ CASE e.arg[1] = "item" -> m.menu = "none" /\ OpenChatMacroMenu
         [] e.arg[1] = "search" -> m.join = "idle" /\ Press("immediate", "fallback", TRUE)
         [] e.arg[1] \in {"map", "noHook"} ->
               m.menu = "none" /\ RecallMap /\ m'.origin = "recall"
         [] e.arg[1] = "held" -> m.menu = "none" /\ HoldPreview("none")
         [] e.arg[1] \in {"widget", "failed"} -> OpenEscapeWidget
         [] OTHER -> FALSE

Publish(e) ==
    LET kind == e.arg[1]
    IN  /\ CASE kind = "item" -> ShowItemMenu
             [] kind = "search" -> CopyResult("empty", TRUE, TRUE, TRUE, "none")
             [] kind \in {"map", "held"} -> PlaceMap
             [] kind = "noHook" -> MapHookFailed
             [] kind = "widget" -> ShowEscapeWidget
             [] kind = "failed" -> EscapePlacementFailed
             [] OTHER -> FALSE
        /\ menuId' = IF kind \in {"item", "search", "map", "held", "noHook"} THEN e.arg[2] ELSE menuId
        /\ widgetId' = IF kind = "widget" THEN e.arg[2] ELSE widgetId
        /\ UNCHANGED captured
        /\ e.after = <<SharedVisible(m'), IF kind \in {"widget", "failed"}
                         THEN m'.esc = "shown" ELSE SharedVisible(m')>>

Opening(owner) ==
    CASE owner = "widget" -> widgetId
      [] owner = "none" -> 0
      [] owner \in {"first", "after"} -> 9
      [] OTHER -> menuId

Escape(e) ==
    LET owner == EscapeOwner(m, e.arg[1], e.arg[2])
        id == Opening(owner)
    IN  /\ SurfaceEscape(e.arg[1], e.arg[2], TRUE)
        /\ e.after = <<SharedVisible(m), owner, id, owner # "none">>
        /\ captured' = IF owner = "none" THEN captured ELSE <<owner, id>>
        /\ UNCHANGED <<menuId, widgetId>>

Stale(e) ==
    LET present == (SharedVisible(m) /\ captured = <<m.menu, menuId>>) \/
                   (m.esc = "shown" /\ captured = <<"widget", widgetId>>)
    IN  /\ e.arg = captured /\ ~present /\ e.after = present
        /\ SurfaceEscape("none", FALSE, present) /\ UNCHANGED openings

Deadline(e) ==
    LET owner == DeadlineOwner(m, e.arg[1])
    IN  /\ LongEscape(e.arg[1], e.arg[2])
        /\ e.after = <<owner, Opening(owner), m'.esc = "prepared" /\ m.esc # "prepared">>
        /\ UNCHANGED openings

Covered(e) ==
    LET inside == e.arg[1] \in 1..20 /\ e.arg[2] \in 1..20
    IN  /\ IgnoreSurface
        /\ e.after = StashUncovered(m, inside)
        /\ UNCHANGED openings

Dormant(e) ==
    LET owner == EscapeOwner(m, "never", FALSE)
    IN  /\ m.menu = "none" /\ e.arg = 9
        /\ IgnoreSurface
        /\ e.after = <<TRUE, SharedVisible(m), owner, Opening(owner)>>
        /\ UNCHANGED openings

StackView(r) ==
    LET top == DelayTop(r)
    IN <<SharedVisible(r), top, DelayVersion(r, top)>>

Delayed(e) ==
    /\ delay.enabled /\ UNCHANGED openings
    /\ CASE e.op = "DelayShow" ->
              /\ DelayShow(e.arg[1], e.arg[3])
              /\ delay'.version[e.arg[1]] = e.arg[2]
              /\ e.after = StackView(m')
         [] e.op = "DelayWithdraw" ->
              /\ DelayWithdraw(e.arg[1]) /\ delay.version[e.arg[1]] = e.arg[2]
              /\ e.after = StackView(m')
         [] e.op = "DelayPress" -> DelayPress(e.arg) /\ e.after = StackView(m)
         [] e.op = "DelayPidLost" ->
              /\ delay.pending # "none" /\ LivePidLost /\ e.after = StackView(m')
         [] e.op = "DelayDeliver" ->
              /\ e.arg = <<delay.pending, delay.id>> /\ DelayDeliver
              /\ e.after = <<DelayPresent, StackView(m), StackView(m')>>
         [] OTHER -> FALSE

Observe(e) ==
    CASE delay.enabled -> Delayed(e)
      [] e.op = "Publish" -> Publish(e)
      [] e.op = "Escape" -> Escape(e)
      [] e.op = "Stale" -> Stale(e)
      [] e.op = "Deadline" -> Deadline(e)
      [] e.op = "Covered" -> Covered(e)
      [] e.op = "Dormant" -> Dormant(e)
      [] OTHER -> FALSE

TraceNext ==
    \/ /\ AdvanceTrace /\ Observe(RustEvent)
    \/ /\ traceIndex <= Len(Cases[traceName])
       /\ Environment(RustEvent) /\ UNCHANGED <<traceName, traceIndex, openings>>
    \/ /\ EndTrace /\ UNCHANGED <<vars, openings>>

ModelStepAllowed == [][Next]_<<vars, traceName, traceIndex>>
ObservationIsChecked == [][CheckedAdvance(Observe)]_<<traceName, traceIndex>>
ReplayCompletes == WF_<<vars, traceName, traceIndex>>(TraceNext) => <>TraceDone
====
