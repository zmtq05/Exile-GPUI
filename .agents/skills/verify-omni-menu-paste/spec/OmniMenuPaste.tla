---------------------------- MODULE OmniMenuPaste ----------------------------
CONSTANT FlowOnly
VARIABLES m, fg, live, fault
vars == <<m, fg, live, fault>>

Empty == [join |-> "idle", copy |-> "none", cap |-> "none",
          hold |-> "down", calibration |-> FALSE, fullCurrent |-> FALSE,
          menu |-> "none", hook |-> "idle", entered |-> FALSE,
          esc |-> "closed", searchGuard |-> FALSE]
Init == /\ m = Empty /\ fg = TRUE /\ live = TRUE /\ fault = "none"

ClearJoin(r) == [r EXCEPT !.join = "idle", !.copy = "none", !.cap = "none",
                         !.hold = "down"]
CloseMenu(r) == [r EXCEPT !.menu = "none", !.entered = FALSE, !.hook = "idle", !.searchGuard = FALSE]
DropSearch(r) == IF r.menu \in {"search"} THEN CloseMenu(r) ELSE r
NoFault(ok, name) == IF ok THEN fault ELSE name
Update(r, f) == /\ m' = r /\ fault' = f /\ UNCHANGED <<fg, live>>
Set(r) == Update(r, fault)
LiveGate == fg /\ live

\* accepts_action과 Coordinator::game_foreground가 대기 중인 세대와 현재 전경 PID를 확인한다.
\* handle_omni_input closes search instead of joining if it was already open.
\* A new press replaces an outstanding join; map info / item menu close first.
Press(p, cap, current) ==
    /\ fg
    /\ live
    /\ current
    /\ ~m.calibration
    /\ Update(IF m.menu = "search" THEN CloseMenu(ClearJoin(m))
           ELSE [CloseMenu(m) EXCEPT !.join = p, !.copy = "none", !.cap = cap,
                    !.hold = "down"],
              NoFault(current /\ live /\ ~m.calibration, "press"))

PressOmni ==
    \E p \in (IF FlowOnly THEN {"immediate"} ELSE {"immediate", "shortLong"}),
       cap \in (IF FlowOnly THEN {"none"} ELSE {"none", "fallback"}),
       current \in (IF FlowOnly THEN {TRUE} ELSE BOOLEAN):
       Press(p, cap, current)

\* press::decide_by / decide_screen. Outcomes abstract already classified copy
\* text and a valid Search fallback. Resolution is in the input handler turn.
Decide(r, contextOK) ==
    LET done == ClearJoin(r) IN
    IF r.copy = "none" THEN r
    ELSE IF r.copy = "item" THEN
        [DropSearch(done) EXCEPT !.menu = "itemWaiting",
                                !.hook = "prepItem"]
    ELSE IF r.copy = "map" THEN
        [CloseMenu(done) EXCEPT !.menu = "mapWaiting", !.hook = "prepMap"]
    ELSE IF r.copy = "gem" THEN IF r.hold = "down" THEN r ELSE done
    ELSE IF r.copy = "other" THEN done
    ELSE IF r.cap = "none" THEN r
    ELSE IF r.join = "shortLong" /\ r.hold = "down" THEN r
    ELSE IF r.join = "shortLong" /\ r.hold = "long" THEN done
    ELSE IF r.cap = "error" \/ (r.cap = "screen" /\ ~contextOK) THEN done
    ELSE [CloseMenu(done) EXCEPT !.menu = "search", !.hook = "prepSearch", !.searchGuard = TRUE]

JoinDecision(r, contextOK) ==
    LET result == Decide(r, contextOK) IN
    [state |-> result, error |-> NoFault(
        /\ (r.copy = "gem" /\ r.hold = "down" => result.join # "idle")
        /\ (r.copy = "empty" /\ r.cap = "none" => result.join # "idle")
        /\ (r.copy = "empty" /\ r.cap # "none" /\ r.join = "shortLong" /\ r.hold = "down"
            => result.join # "idle")
        /\ (r.copy = "empty" /\ r.cap = "screen" /\ ~contextOK => result.menu = r.menu),
        "join")]

CopyResult(kind, sameId, current, contextOK) ==
    /\ LiveGate /\ m.join # "idle" /\ m.copy = "none"
    /\ sameId /\ current
    /\ IF kind = "failed" THEN Update(ClearJoin(m), NoFault(sameId /\ current, "copy"))
       ELSE LET d == JoinDecision([m EXCEPT !.copy = kind], contextOK) IN
            Update(d.state, IF sameId /\ current THEN d.error ELSE "copy")

CopyItem == CopyResult("item", TRUE, TRUE, TRUE)
CopyEmpty == \E ctx \in (IF FlowOnly THEN {TRUE} ELSE BOOLEAN): CopyResult("empty", TRUE, TRUE, ctx)
OtherCopy ==
    /\ ~FlowOnly
    /\ \E kind \in {"gem", "map", "other", "failed"}: CopyResult(kind, TRUE, TRUE, TRUE)

\* CalibrationPhase::take_reply consumes matching stale IDs without opening the editor.
\* MenuState::complete_capture accepts only the waiting press in the current epoch.
CalibrationRoute(sameId) == m.calibration /\ sameId
DetectRoute(sameId, current) ==
    /\ ~CalibrationRoute(sameId)
    /\ LiveGate /\ m.join # "idle" /\ sameId /\ current /\ m.cap = "none"
CaptureResult(kind, sameId, current, contextOK) ==
    /\ DetectRoute(sameId, current)
    /\ LET d == JoinDecision([m EXCEPT !.cap = kind], contextOK) IN
       Update(d.state, IF sameId /\ current /\ m.cap = "none" /\ ~m.calibration
                       THEN d.error ELSE "detect")

CaptureScreen == \E ctx \in (IF FlowOnly THEN {TRUE} ELSE BOOLEAN): CaptureResult("screen", TRUE, TRUE, ctx)
CaptureError == ~FlowOnly /\ CaptureResult("error", TRUE, TRUE, TRUE)
StaleReply ==
    /\ ~FlowOnly
    /\ \E sameId, current \in BOOLEAN:
       /\ ~(sameId /\ current)
       /\ (CopyResult("empty", sameId, current, TRUE) \/ CaptureResult("screen", sameId, current, TRUE))

HoldResult(h, timer, contextOK) ==
    /\ LiveGate /\ m.join # "idle" /\ m.hold = "down"
    /\ ~m.calibration
    /\ (~timer \/ (m.join = "immediate" /\ m.copy = "gem" /\ h = "long"))
    /\ LET d == JoinDecision([m EXCEPT !.hold = h], contextOK) IN
       Update(d.state, IF ~timer \/ (m.join = "immediate" /\ m.copy = "gem" /\ h = "long")
                       THEN d.error ELSE "hold")
ReleaseOmni == ~FlowOnly /\ \E h \in {"short", "long"}, ctx \in BOOLEAN: HoldResult(h, FALSE, ctx)
OmniDeadline == ~FlowOnly /\ HoldResult("long", TRUE, TRUE)

\* Calibration editor is abstracted as completion. Revision rebase preserves
\* FullClient and invalidation discards detection. ID and epoch are independent.
BeginCalibration ==
    /\ ~FlowOnly /\ LiveGate /\ ~m.calibration /\ m.menu = "none"
    /\ Set([CloseMenu(ClearJoin(m)) EXCEPT !.calibration = TRUE, !.fullCurrent = TRUE])
ReloadSearch ==
    /\ ~FlowOnly /\ LiveGate
    /\ Set(IF m.calibration THEN m ELSE CloseMenu(ClearJoin(m)))
InvalidateCalibrationEpoch ==
    /\ ~FlowOnly /\ m.calibration /\ m.fullCurrent
    /\ Set([m EXCEPT !.fullCurrent = FALSE])
FinishCalibration ==
    /\ ~FlowOnly
    /\ \E sameId \in BOOLEAN:
        /\ CalibrationRoute(sameId)
        /\ LET opens == m.fullCurrent /\ live IN
           Update([m EXCEPT !.calibration = FALSE, !.fullCurrent = FALSE],
                  NoFault(sameId /\ (~opens \/ (m.fullCurrent /\ live)), "calibration"))

\* Shared MenuWatch, including the cleanup that made the original model useful.
OpenChatMacroMenu ==
    /\ ~FlowOnly /\ LiveGate
    /\ LET closed == CloseMenu(m) IN
       Set([closed EXCEPT !.esc = "closed", !.menu = "itemWaiting",
                          !.hook = "prepItem"])
ShowItemMenu ==
    /\ LiveGate /\ m.menu = "itemWaiting" /\ m.hook = "prepItem"
    /\ Set([m EXCEPT !.menu = "item", !.hook = "actItem"])
ItemPlacementFailed ==
    /\ ~FlowOnly /\ m.menu \in {"itemWaiting", "item"}
    /\ Set(CloseMenu(m))
ActivateSearchDismissal ==
    /\ LiveGate /\ m.menu = "search" /\ m.hook = "prepSearch"
    /\ Update([m EXCEPT !.hook = "actSearch"], NoFault(m.hook # "actSearch", "activate"))
RepositionActiveSearch ==
    /\ LiveGate /\ m.menu = "search" /\ m.hook = "actSearch"
    /\ Update(m, fault)
SearchHookFailed ==
    /\ ~FlowOnly /\ m.menu = "search" /\ m.hook = "prepSearch"
    /\ Set([m EXCEPT !.hook = "idle", !.searchGuard = FALSE])
EnterSearch ==
    /\ m.menu = "search" /\ ~m.entered
    /\ Set([m EXCEPT !.entered = TRUE])
CursorExit ==
    /\ m.menu = "search" /\ m.entered
    /\ Update(CloseMenu(m), NoFault(m.entered, "cursor"))
SyncPanelsDisarmStaleSearch ==
    /\ m.searchGuard /\ m.menu # "search"
    /\ Set([m EXCEPT !.searchGuard = FALSE, !.hook = "idle"])

\* Matching visible/opening IDs are abstracted as a Boolean on delivery.
\* Item and ESC-widget hook dismissal use visible ID, search and map also epoch.
DismissShared(sameId, current) ==
    /\ sameId
    /\ CASE m.menu = "item" -> TRUE
         [] m.menu = "search" -> current /\ m.hook = "actSearch"
         [] m.menu = "map" -> current
         [] OTHER -> FALSE
    /\ Update(CloseMenu(m), NoFault(sameId /\ (m.menu = "item" \/ current), "dismiss"))
OutsideClick == /\ (m.menu # "map" \/ m.hook = "actMap") /\ DismissShared(TRUE, TRUE)
EscapeDismiss == /\ m.esc # "shown" /\ OutsideClick
StaleDismiss ==
    /\ ~FlowOnly
    /\ \E sameId, current \in BOOLEAN:
       /\ ~sameId \/ ~current
       /\ DismissShared(sameId, current)
PickMenu ==
    /\ m.menu \in {"item", "search"}
    /\ \E current, sameId \in (IF FlowOnly THEN {TRUE} ELSE BOOLEAN):
        /\ current
        /\ IF m.menu = "item" THEN
            /\ sameId /\ LiveGate
            /\ Update(CloseMenu(m), NoFault(sameId /\ current /\ LiveGate, "itemPick"))
           ELSE Set(CloseMenu(m))
CloseSearchHeader ==
    /\ ~FlowOnly /\ m.menu = "search"
    /\ \E sameOpening, current \in BOOLEAN:
       /\ sameOpening /\ current
       /\ Update(CloseMenu(m), NoFault(sameOpening /\ current, "opening"))

\* map_info::place: clear and prepare again before arming a moved rectangle.
\* Failure turns off outside-click monitoring yet permits the window to show.
PlaceMap ==
    /\ ~FlowOnly /\ LiveGate /\ m.hook = "prepMap"
    /\ Update([m EXCEPT !.menu = "map", !.hook = "actMap"],
              NoFault(m.hook # "actMap", "activate"))
MoveMap ==
    /\ ~FlowOnly /\ LiveGate /\ m.menu = "map" /\ m.hook = "actMap"
    /\ Set([m EXCEPT !.hook = "prepMap"])
MapHookFailed ==
    /\ ~FlowOnly /\ LiveGate /\ m.hook = "prepMap"
    /\ Set([m EXCEPT !.menu = "map", !.hook = "idle"])
MapLinks ==
    /\ ~FlowOnly /\ LiveGate /\ m.menu = "map"
    /\ Set([CloseMenu(m) EXCEPT !.menu = "itemWaiting", !.hook = "prepItem"])

\* OpenMenuWidget uses a separate escape_menu watch. Cursor-leave during
\* primary-button submenu selection can keep the window placed.
OpenEscapeWidget ==
    /\ ~FlowOnly /\ LiveGate /\ m.esc = "closed"
    /\ m.menu \notin {"itemWaiting", "item"}
    /\ Set([m EXCEPT !.esc = "prepared"])
ShowEscapeWidget ==
    /\ ~FlowOnly /\ LiveGate /\ m.esc = "prepared"
    /\ Set([m EXCEPT !.esc = "shown"])
CloseEscapeWidget ==
    /\ ~FlowOnly /\ m.esc = "shown"
    /\ \E sameId \in BOOLEAN:
       /\ sameId
       /\ Update([m EXCEPT !.esc = "closed"], NoFault(sameId, "escapeWidget"))
EscapePlacementFailed ==
    /\ ~FlowOnly /\ m.esc = "prepared"
    /\ Set([m EXCEPT !.esc = "closed"])

\* The OS PID may change before the hook event is consumed. NoOverlayInBackground
\* is evaluated after foreground-loss cleanup, as in the previous model.
LivePidLost == ~FlowOnly /\ fg /\ live /\ live' = FALSE /\ UNCHANGED <<m, fg, fault>>
LoseForeground == ~FlowOnly /\ fg /\ ~live /\ fg' = FALSE /\ m' = Empty /\ UNCHANGED <<live, fault>>
GainForeground == ~FlowOnly /\ ~fg /\ fg' = TRUE /\ live' = TRUE /\ UNCHANGED <<m, fault>>

Next ==
    \/ PressOmni \/ CopyItem \/ CopyEmpty \/ OtherCopy \/ CaptureScreen \/ CaptureError \/ StaleReply
    \/ ReleaseOmni \/ OmniDeadline \/ BeginCalibration \/ ReloadSearch \/ InvalidateCalibrationEpoch \/ FinishCalibration
    \/ OpenChatMacroMenu \/ ShowItemMenu \/ ItemPlacementFailed
    \/ ActivateSearchDismissal \/ RepositionActiveSearch \/ SearchHookFailed
    \/ EnterSearch \/ CursorExit \/ SyncPanelsDisarmStaleSearch \/ OutsideClick
    \/ EscapeDismiss \/ StaleDismiss \/ PickMenu \/ CloseSearchHeader
    \/ PlaceMap \/ MoveMap \/ MapHookFailed \/ MapLinks
    \/ OpenEscapeWidget \/ ShowEscapeWidget \/ CloseEscapeWidget \/ EscapePlacementFailed
    \/ LivePidLost \/ LoseForeground \/ GainForeground

Spec == Init /\ [][Next]_vars
TypeOK ==
    /\ fg \in BOOLEAN /\ live \in BOOLEAN /\ m.entered \in BOOLEAN /\ m.calibration \in BOOLEAN
    /\ m.fullCurrent \in BOOLEAN /\ m.searchGuard \in BOOLEAN
    /\ m.join \in {"idle", "immediate", "shortLong"}
    /\ m.copy \in {"none", "empty", "item", "map", "gem", "other"}
    /\ m.cap \in {"none", "fallback", "screen", "error"}
    /\ m.hold \in {"down", "short", "long"}
    /\ m.menu \in {"none", "itemWaiting", "item", "search", "mapWaiting", "map"}
    /\ m.hook \in {"idle", "prepItem", "actItem", "prepSearch", "actSearch", "prepMap", "actMap"}
    /\ m.esc \in {"closed", "prepared", "shown"}
ItemMenuHookNotClobbered ==
    /\ (m.menu = "itemWaiting" => m.hook = "prepItem")
    /\ (m.menu = "item" => m.hook = "actItem")
NoDoubleActivateHook == fault # "activate"
NoOverlayInBackground == ~fg => (m = Empty /\ ~live)
InputGuardsHold == fault = "none"
CaptureOwnership ==
    /\ (m.calibration => m.join = "idle")
    /\ (m.fullCurrent => m.calibration)
    /\ (m.join = "idle" => m.cap = "none")

\* A closed search cannot carry cursor entry into the next opening.
CursorEntryBelongsToSearch == m.entered => m.menu = "search"

\* Shared watches need an owner. Search preparation also needs its disarm guard.
SharedWatchHasOwner ==
    /\ (m.hook \in {"prepSearch", "actSearch"} <=> m.searchGuard)
    /\ (m.searchGuard => m.menu = "search")
    /\ (m.hook = "prepItem" => m.menu = "itemWaiting")
    /\ (m.hook = "actMap" => m.menu = "map")

CopyDelivered(kind) ==
    \E sameId, current, contextOK \in BOOLEAN: CopyResult(kind, sameId, current, contextOK)
AnyCopyDelivered ==
    \E kind \in {"item", "empty", "gem", "map", "other", "failed"}: CopyDelivered(kind)
DetectionDelivered ==
    \E kind \in {"screen", "error"}, sameId, current, contextOK \in BOOLEAN:
        CaptureResult(kind, sameId, current, contextOK)
HoldDelivered == ReleaseOmni \/ OmniDeadline

\* A repeat press discards the old join, or only closes an open search.
OmniPressResetsJoin ==
    [][\A profile \in {"immediate", "shortLong"},
          initialCap \in {"none", "fallback"}, current \in BOOLEAN:
        Press(profile, initialCap, current) =>
            /\ m'.menu = "none"
            /\ IF m.menu = "search" THEN m'.join = "idle"
               ELSE /\ m'.join = profile
                    /\ m'.copy = "none"
                    /\ m'.cap = initialCap
                    /\ m'.hold = "down"]_vars

\* A queued input can arrive after the OS has moved focus to another PID.
InputNeedsLiveForeground ==
    [][(PressOmni \/ AnyCopyDelivered \/ DetectionDelivered \/ HoldDelivered
        \/ (PickMenu /\ m.menu = "item") \/ MapLinks) => fg /\ live]_vars

\* Duplicate deliveries cannot overwrite a result or settle the join again.
JoinInputsAcceptedOnce ==
    [][/\ (AnyCopyDelivered => m.copy = "none")
       /\ (HoldDelivered => m.hold = "down")]_vars

\* Detection and hold can arrive first, but neither can resolve without copy.
JoinWaitsForCopy ==
    [][((DetectionDelivered \/ HoldDelivered) /\ m.copy = "none") =>
        /\ m'.join = m.join
        /\ m'.menu = m.menu]_vars

\* Classified copy takes priority over the screen fallback.
ClassifiedCopySelectsOutcome ==
    [][/\ (CopyDelivered("item") => m'.menu = "itemWaiting")
       /\ (CopyDelivered("map") => m'.menu = "mapWaiting")
       /\ (CopyDelivered("other") => m'.menu = m.menu)]_vars

\* The empty-copy long branch selects purchase instead of search in ShortLong.
LongHoldSkipsSearch ==
    [][(m.join = "shortLong" /\
        ((m.hold = "long" /\ (CopyDelivered("empty") \/ (DetectionDelivered /\ m.copy = "empty")))
         \/ (m.copy = "empty" /\ (\E contextOK \in BOOLEAN: HoldResult("long", FALSE, contextOK))))) =>
        m'.menu = m.menu]_vars

\* Even a stale reply with the matching ID retires the pending request.
MatchedCalibrationReplyConsumesRequest ==
    [][FinishCalibration => ~m'.calibration]_vars

\* A failed preparation must not leave a request that can later be armed.
FailedMapPreparationClearsHook ==
    [][MapHookFailed => m'.hook = "idle"]_vars

\* Only a map popup can hand off to its item links.
MapLinksRequiresMap ==
    [][MapLinks => m.menu \in {"mapWaiting", "map"}]_vars

\* Opening a new ESC widget cannot replace an existing widget's watch.
EscapePreparationRequiresClosedWidget ==
    [][(m'.esc = "prepared" /\ m'.esc # m.esc) => m.esc = "closed"]_vars
=============================================================================
