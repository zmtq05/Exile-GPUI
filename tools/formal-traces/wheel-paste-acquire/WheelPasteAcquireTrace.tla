---- MODULE WheelPasteAcquireTrace ----
EXTENDS WheelPasteAcquire, RustEvents

TraceInit ==
    /\ Init /\ BeginTrace /\ context.guide /\ context.guard = "free"
    /\ offer = CASE RustEvent.op = "ReserveOffer" -> IF RustEvent.arg[1] # 0 THEN 1 ELSE 0
                 [] RustEvent.arg = "vendor" -> -2
                 [] OTHER -> -1
    /\ (RustEvent.op = "ReserveOffer" => reservation.prior = RustEvent.arg[1])

\* The coordinator supplies the outcome of native placement, focus and
\* edit attempts. Rust observes the scene the hook would receive.
Environment(e) ==
    IF jobs # <<>> THEN
        \/ WorkerAccept
        \/ WorkerSend
        \/ /\ HandleResult
           /\ (offer = -2 =>
                  /\ popup'.phase = "hidden"
                  /\ popup'.auto = (IF e.op = "ShowPopup" THEN e.arg[1] ELSE FALSE))
    ELSE CASE e.op = "ShowPopup" -> (PlacePopup \/ PlaceAgain) /\ popup'.phase = "placed"
           [] e.op = "LoseBeforePublish" -> LoseFocus
           [] e.op = "Recover" -> NoticeFocusLoss
           [] e.op = "GrantDigits" -> RecheckFront
           [] e.op = "BeginHide" ->
                 \/ ConfirmPopup /\ (popup'.marked <=> e.arg # "edit")
                 \/ (e.arg = "focus" /\ popup.phase = "visible" /\ LoseFocus)
                 \/ (e.arg = "close" /\ RequestClose)
           [] OTHER -> FALSE

EntryKind(shape) == CASE shape = "sparse" -> "strings"
                      [] shape \in {"lower", "upper"} -> "template"
                      [] OTHER -> shape

\* Translate the model's three visible pages to the fixture's physical indices.
\* Decimal strings let TLC check i32::MIN without computing it as a TLC integer.
CursorView(c) ==
    LET shape == Cases[traceName][1].arg
        index == IF shape = "sparse" THEN <<1, 3, 6>>[c.index + 1] ELSE c.index
        number == CASE shape = "lower" -> <<"-2147483648", "-2147483647", "-2147483646">>[c.n - 4]
                    [] shape = "upper" -> <<"2147483645", "2147483646", "2147483647">>[c.n - 4]
                    [] OTHER -> ToString(c.n)
        label == CASE EntryKind(shape) = "template" -> number
                   [] shape = "vendor" -> <<"1/2", "2/2">>[c.index + 1]
                   [] OTHER -> <<"1/3", "2/3", "3/3">>[c.index + 1]
    IN <<index, number, label>>

SceneView(p) ==
    LET published == p.phase \in {"presented", "visible"}
    IN << <<p.digits, FALSE, FALSE>>, published, published, p.scroll, FALSE, FALSE >>

Observe(e) ==
    /\ jobs = <<>>
    /\ CASE e.op = "Pick" ->
              /\ Pick /\ jobs'[1].entry = EntryKind(e.arg) /\ ~jobs'[1].list
              /\ LET j == jobs'[1] IN
                 e.after = <<CursorView(j.cursor), CanRender(j.entry, j.cursor)>>
         [] e.op = "Wheel" ->
              /\ (Scroll \/ SkipLongString)
              /\ Moved = Step(FALSE, BasePosition, e.arg)
              /\ e.after = <<Bounds(BasePosition.entry, Adjacent(BasePosition, e.arg)),
                             CursorView(Moved.cursor), Submitted>>
         [] e.op = "MeasureError" ->
              /\ e.arg = popup.id /\ PlacePopup /\ popup' = EmptyPopup
              /\ e.after = SceneView(popup')
         [] e.op = "ShowPopup" ->
              /\ ShowPopup /\ popup.auto = e.arg[1] /\ popup'.native = e.arg[2]
              /\ e.after = SceneView(popup')
         [] e.op = "LoseBeforePublish" ->
              /\ e.arg = popup.id /\ ~context.focus /\ RecheckFront
              /\ popup'.phase = "hidden" /\ e.after = SceneView(popup')
         [] e.op = "Recover" ->
              /\ e.arg = popup.id /\ GainFocus /\ e.after = SceneView(popup')
         [] e.op = "GrantDigits" ->
              /\ GrantDigits /\ e.arg = <<popup.id, popup'.scroll>>
              /\ e.after = SceneView(popup')
         [] e.op = "BeginHide" ->
              /\ BeginHide /\ (FailedReceipt <=> e.arg = "edit")
              /\ (~context.focus <=> e.arg = "focus") /\ e.after = SceneView(popup')
         [] e.op = "FinishHide" ->
              /\ e.arg = popup.id /\ FinishHide /\ e.after = SceneView(popup')
         [] e.op = "ReserveOffer" ->
              /\ reservation.prior = e.arg[1]
              /\ ReserveGem(e.arg[3], e.arg[2])
              /\ e.after = <<offer' - offer, reservation'.selected>>
         [] OTHER -> FALSE

TraceNext ==
    \/ /\ AdvanceTrace /\ Observe(RustEvent)
    \/ /\ traceIndex <= Len(Cases[traceName])
       /\ Environment(RustEvent) /\ UNCHANGED <<traceName, traceIndex>>
    \/ /\ EndTrace /\ UNCHANGED vars

ModelStepAllowed == [][Next]_<<vars, traceName, traceIndex>>
ObservationIsChecked == [][CheckedAdvance(Observe)]_<<traceName, traceIndex>>
ReplayCompletes == WF_<<vars, traceName, traceIndex>>(TraceNext) => <>TraceDone
====
