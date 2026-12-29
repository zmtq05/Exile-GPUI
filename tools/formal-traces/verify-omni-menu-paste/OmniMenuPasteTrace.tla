---- MODULE OmniMenuPasteTrace ----
EXTENDS OmniMenuPaste, RustEvents

VARIABLES menuId, widgetId, captured
openings == <<menuId, widgetId, captured>>

TraceInit ==
    /\ Init /\ BeginTrace
    /\ menuId = 0 /\ widgetId = 0 /\ captured = <<"none", 0>>

Environment(e) ==
    /\ e.op = "Publish"
    /\ CASE e.arg[1] = "item" -> m.menu = "none" /\ OpenChatMacroMenu
         [] e.arg[1] = "search" -> m.join = "idle" /\ Press("immediate", "fallback", TRUE)
         [] e.arg[1] \in {"map", "noHook"} ->
               m.menu = "none" /\ RecallMap /\ m'.origin = "recall"
         [] e.arg[1] = "held" -> m.menu = "none" /\ HoldMap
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

Escape(e) ==
    LET owner == EscapeOwner(m, e.arg[1], e.arg[2])
        id == CASE owner = "widget" -> widgetId
                [] owner = "none" -> 0
                [] owner \in {"first", "after"} -> 9
                [] OTHER -> menuId
    IN  /\ SurfaceEscape(e.arg[1], e.arg[2], TRUE)
        /\ e.after = <<SharedVisible(m), owner, id, owner # "none">>
        /\ captured' = IF owner = "none" THEN captured ELSE <<owner, id>>
        /\ UNCHANGED <<menuId, widgetId>>

Stale(e) ==
    LET present == (SharedVisible(m) /\ captured = <<m.menu, menuId>>) \/
                   (m.esc = "shown" /\ captured = <<"widget", widgetId>>)
    IN  /\ e.arg = captured /\ ~present /\ e.after = present
        /\ SurfaceEscape("none", FALSE, present) /\ UNCHANGED openings

Observe(e) ==
    CASE e.op = "Publish" -> Publish(e)
      [] e.op = "Escape" -> Escape(e)
      [] e.op = "Stale" -> Stale(e)
      [] OTHER -> FALSE

TraceNext ==
    \/ /\ AdvanceTrace /\ Observe(RustEvent) /\ Next
    \/ /\ traceIndex <= Len(Cases[traceName])
       /\ Environment(RustEvent) /\ Next /\ UNCHANGED <<traceName, traceIndex, openings>>
    \/ /\ EndTrace /\ UNCHANGED <<vars, openings>>
====
