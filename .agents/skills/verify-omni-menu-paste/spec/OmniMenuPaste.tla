---------------------------- MODULE OmniMenuPaste ----------------------------
CONSTANT FlowOnly
VARIABLES m, fg, live, fault
vars == <<m, fg, live, fault>>

Empty == [join |-> "idle", copy |-> "none", cap |-> "none",
          hold |-> "down", calibration |-> FALSE, fullCurrent |-> FALSE,
          menu |-> "none", origin |-> "none", hook |-> "idle", entered |-> FALSE,
          esc |-> "closed", escFront |-> FALSE, searchGuard |-> FALSE,
          holdAttempt |-> FALSE, ignored |-> FALSE]
Init == /\ m = Empty /\ fg = TRUE /\ live = TRUE /\ fault = "none"

ClearJoin(r) == [r EXCEPT !.join = "idle", !.copy = "none", !.cap = "none",
                         !.hold = "down"]
CloseMenu(r) == [r EXCEPT !.menu = "none", !.origin = "none", !.entered = FALSE, !.hook = "idle", !.searchGuard = FALSE, !.ignored = FALSE]
\* Effects that open another panel close the item menu and search, but not map info.
CloseItemAndSearch(r) == IF r.menu \in {"itemWaiting", "item", "search"} THEN CloseMenu(r) ELSE r
\* Purchase and GemCut close only the item menu. A search is never open during a join.
CloseItem(r) == IF r.menu \in {"itemWaiting", "item"} THEN CloseMenu(r) ELSE r
OpenItem(r) == [CloseMenu(r) EXCEPT !.menu = "itemWaiting", !.hook = "prepItem"]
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
\* cap "direct" is a recognized Betrayal or runeshaping screen, "tree" a passive tree.
\* contextOK is FALSE when a completed capture no longer matches the live context (omni_effect).
\* It is also FALSE for a search fallback while the regex feature is off (lists_off)
\* or no regex can be picked (open_all).
\* change is what changed since the press. OmniTarget::validate drops a purchase after either
\* change. apply_menu_effect returns before it closes anything for a tree from an older mode.
\* The other direct screens still close the open menu, and search still opens.
Changes == {"none", "area", "mode"}
Direct == {"direct", "tree"}
Decide(r, contextOK, change) ==
    LET done == ClearJoin(r) IN
    IF r.copy = "none" THEN r
    ELSE IF r.copy = "item" THEN
        OpenItem(done)
    ELSE IF r.copy = "map" THEN
        [CloseMenu(done) EXCEPT !.menu = "mapWaiting", !.origin = "omni", !.hook = "prepMap"]
    \* A short hold on a cut gem opens the item menu. A long hold shows links for a confirmed slot or a notice.
    ELSE IF r.copy = "gem" THEN
        IF r.hold = "down" THEN r ELSE IF r.hold = "short" THEN OpenItem(done) ELSE done
    ELSE IF r.copy = "other" THEN done
    ELSE IF r.cap = "none" THEN r
    ELSE IF r.cap \in Direct THEN
        IF contextOK /\ ~(r.cap = "tree" /\ change = "mode") THEN CloseItemAndSearch(done) ELSE done
    ELSE IF r.join = "shortLong" /\ r.hold = "down" THEN r
    ELSE IF r.join = "shortLong" /\ r.hold = "long" THEN
        IF change # "none" \/ (r.cap = "screen" /\ ~contextOK) THEN done ELSE CloseItem(done)
    ELSE IF r.cap = "error" \/ ~contextOK THEN done
    ELSE [CloseMenu(done) EXCEPT !.menu = "search", !.hook = "prepSearch", !.searchGuard = TRUE,
                                 !.escFront = FALSE]

JoinDecision(r, contextOK, change) ==
    LET result == Decide(r, contextOK, change)
        purchase == r.join = "shortLong" /\ r.hold = "long" /\ r.cap \notin Direct \cup {"none"}
        staleTree == r.cap = "tree" /\ change = "mode"
    IN
    [state |-> result, error |-> NoFault(
        /\ (r.copy = "gem" /\ r.hold = "down" => result.join # "idle")
        /\ (r.copy = "empty" /\ r.cap = "none" => result.join # "idle")
        /\ (r.copy = "empty" /\ r.cap \notin Direct \cup {"none"} /\ r.join = "shortLong" /\ r.hold = "down"
            => result.join # "idle")
        /\ (r.copy = "empty" /\ r.cap \in Direct => result.join = "idle" /\ result.menu # "search")
        /\ (r.copy = "empty" /\ r.cap \in Direct /\ contextOK
            => result.menu = IF staleTree THEN r.menu ELSE CloseItemAndSearch(r).menu)
        /\ (r.copy = "empty" /\ purchase /\ (change # "none" \/ (r.cap = "screen" /\ ~contextOK))
            => result.menu = r.menu)
        /\ (r.copy = "empty" /\ ~purchase /\ ~contextOK => result.menu = r.menu)
        /\ (r.copy = "empty" /\ ~contextOK => result.menu # "search"),
        "join")]

CopyResult(kind, sameId, current, contextOK, change) ==
    /\ LiveGate /\ m.join # "idle" /\ m.copy = "none"
    /\ sameId /\ current
    /\ IF kind = "failed" THEN Update(ClearJoin(m), NoFault(sameId /\ current, "copy"))
       ELSE LET d == JoinDecision([m EXCEPT !.copy = kind], contextOK, change) IN
            Update(d.state, IF sameId /\ current THEN d.error ELSE "copy")

CopyItem == CopyResult("item", TRUE, TRUE, TRUE, "none")
CopyEmpty == \E ctx \in (IF FlowOnly THEN {TRUE} ELSE BOOLEAN),
       change \in (IF FlowOnly THEN {"none"} ELSE Changes): CopyResult("empty", TRUE, TRUE, ctx, change)
OtherCopy ==
    /\ ~FlowOnly
    /\ \E kind \in {"gem", "map", "other", "failed"}: CopyResult(kind, TRUE, TRUE, TRUE, "none")

\* CalibrationPhase::take_reply consumes matching stale IDs without opening the editor.
\* MenuState::complete_capture accepts only the waiting press in the current epoch.
CalibrationRoute(sameId) == m.calibration /\ sameId
DetectRoute(sameId, current) ==
    /\ ~CalibrationRoute(sameId)
    /\ LiveGate /\ m.join # "idle" /\ sameId /\ current /\ m.cap = "none"
CaptureResult(kind, sameId, current, contextOK, change) ==
    /\ DetectRoute(sameId, current)
    /\ LET d == JoinDecision([m EXCEPT !.cap = kind], contextOK, change) IN
       Update(d.state, IF sameId /\ current /\ m.cap = "none" /\ ~m.calibration
                       THEN d.error ELSE "detect")

CaptureScreen == \E ctx \in (IF FlowOnly THEN {TRUE} ELSE BOOLEAN),
       change \in (IF FlowOnly THEN {"none"} ELSE Changes): CaptureResult("screen", TRUE, TRUE, ctx, change)
CaptureDirect == ~FlowOnly /\ \E kind \in Direct, ctx \in BOOLEAN, change \in Changes:
    CaptureResult(kind, TRUE, TRUE, ctx, change)
CaptureError == ~FlowOnly /\ \E ctx \in BOOLEAN, change \in Changes: CaptureResult("error", TRUE, TRUE, ctx, change)
StaleReply ==
    /\ ~FlowOnly
    /\ \E sameId, current \in BOOLEAN:
       /\ ~(sameId /\ current)
       /\ (CopyResult("empty", sameId, current, TRUE, "none") \/ CaptureResult("screen", sameId, current, TRUE, "none"))

HoldResult(h, timer, contextOK, change) ==
    /\ LiveGate /\ m.join # "idle" /\ m.hold = "down"
    /\ ~m.calibration
    /\ (~timer \/ (m.join = "immediate" /\ m.copy = "gem" /\ h = "long"))
    /\ LET d == JoinDecision([m EXCEPT !.hold = h], contextOK, change) IN
       Update(d.state, IF ~timer \/ (m.join = "immediate" /\ m.copy = "gem" /\ h = "long")
                       THEN d.error ELSE "hold")
ReleaseOmni == ~FlowOnly /\ \E h \in {"short", "long"}, ctx \in BOOLEAN, change \in Changes: HoldResult(h, FALSE, ctx, change)
OmniDeadline == ~FlowOnly /\ HoldResult("long", TRUE, TRUE, "none")

\* Calibration editor is abstracted as completion. Revision rebase preserves
\* FullClient and invalidation discards detection. ID and epoch are independent.
BeginCalibration ==
    /\ ~FlowOnly /\ LiveGate /\ ~m.calibration /\ m.menu = "none"
    /\ Set([CloseMenu(ClearJoin(m)) EXCEPT !.calibration = TRUE, !.fullCurrent = TRUE])
\* finish_reload closes every foreground overlay, also while a calibration capture waits.
ReloadSearch ==
    /\ ~FlowOnly /\ LiveGate
    /\ Set([CloseMenu(ClearJoin(m)) EXCEPT !.esc = "closed", !.escFront = FALSE])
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
       Set([closed EXCEPT !.esc = "closed", !.escFront = FALSE, !.menu = "itemWaiting",
                          !.hook = "prepItem"])
ShowItemMenu ==
    /\ LiveGate /\ m.menu = "itemWaiting" /\ m.hook = "prepItem"
    /\ Set([m EXCEPT !.menu = "item", !.hook = "actItem", !.escFront = FALSE])
ItemPlacementFailed ==
    /\ ~FlowOnly /\ m.menu \in {"itemWaiting", "item"}
    /\ Set(CloseMenu(m))
ActivateSearchDismissal ==
    /\ LiveGate /\ m.menu = "search" /\ m.hook = "prepSearch"
    /\ Update([m EXCEPT !.hook = "actSearch"], NoFault(m.hook # "actSearch", "activate"))
RepositionActiveSearch ==
    /\ LiveGate /\ m.menu = "search" /\ m.hook = "actSearch"
    /\ \E placed \in (IF FlowOnly THEN {TRUE} ELSE BOOLEAN):
         Update(IF placed THEN m ELSE [m EXCEPT !.hook = "prepSearch"], fault)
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
\* An outside click uses the visible ID, for search and map also the epoch.
DismissShared(sameId, current) ==
    /\ sameId
    /\ CASE m.menu = "item" -> TRUE
         [] m.menu = "search" -> current /\ m.hook = "actSearch"
         [] m.menu = "map" -> current
         [] OTHER -> FALSE
    /\ Update(CloseMenu(m), NoFault(sameId /\ (m.menu = "item" \/ current), "dismiss"))
\* A held map publishes coverage with outside-click dismissal disabled.
IgnoreSurface ==
    /\ ~FlowOnly /\ fg
    /\ Set([m EXCEPT !.ignored = ~@])

OutsideClick ==
    IF m.menu = "map" /\ m.hook = "escMap" THEN IgnoreSurface
    ELSE (m.menu # "map" \/ m.hook = "actMap") /\ DismissShared(TRUE, TRUE)
\* ESC goes to the window raised last (Scene::escape). close_surface checks only the
\* opening ID, so losing the foreground after the press does not drop the dismissal.
EscapeDismiss ==
    /\ ~m.escFront
    /\ m.menu \in {"item", "search", "map"}
    /\ Set(CloseMenu(m))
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
           ELSE /\ sameId
                /\ Update(CloseMenu(m), NoFault(sameId /\ current, "opening"))
CloseSearchHeader ==
    /\ ~FlowOnly /\ m.menu = "search"
    /\ \E sameOpening, current \in BOOLEAN:
       /\ sameOpening /\ current
       /\ Update(CloseMenu(m), NoFault(sameOpening /\ current, "opening"))

\* A successful map open cancels wheel paste. The hold view skips the map while an item menu,
\* gem links, search or map is open and during pending and active paste state (ready_hold_views).
\* Gem links and paste state are outside this model; HoldViewKeepsOpenMenu covers modeled menus.
\* Explicit recall cancels the Omni join, queued game copy and first pending paste.
\* Origin "hold" covers the hold view and recall_hold. Both ignore outside clicks.
RecallMap ==
    /\ ~FlowOnly /\ LiveGate
    /\ \E held \in BOOLEAN:
        Set(IF ~held /\ m.origin = "recall" THEN CloseMenu(m)
            ELSE [ClearJoin(CloseMenu(m)) EXCEPT !.menu = "mapWaiting",
                      !.origin = IF held THEN "hold" ELSE "recall",
                      !.hook = IF held THEN "idle" ELSE "prepMap"])
HoldMap ==
    /\ ~FlowOnly /\ LiveGate
    /\ IF m.menu = "none"
          THEN Set([CloseMenu(m) EXCEPT !.menu = "mapWaiting", !.origin = "hold",
                    !.holdAttempt = ~m.holdAttempt])
          ELSE Set([m EXCEPT !.holdAttempt = ~m.holdAttempt])
ReleaseHoldMap ==
    /\ ~FlowOnly /\ m.origin = "hold"
    /\ Set(CloseMenu(m))

\* map_info::place: clear and prepare again before arming a moved rectangle.
\* Failure turns off outside-click monitoring yet permits the window to show.
\* A held map updates its coverage without rearming the watch.
PlaceMap ==
    /\ ~FlowOnly /\ LiveGate
    /\ (m.hook = "prepMap" \/ (m.origin = "hold" /\ m.menu = "mapWaiting"))
    /\ Update([m EXCEPT !.menu = "map",
                         !.escFront = @ /\ m.menu = "map",
                         !.hook = IF m.origin = "hold" THEN "escMap" ELSE "actMap"],
              NoFault(m.hook \notin {"actMap", "escMap"}, "activate"))
MoveMap ==
    /\ ~FlowOnly /\ LiveGate /\ m.menu = "map" /\ m.hook = "actMap"
    /\ Set([m EXCEPT !.hook = "prepMap"])
MapHookFailed ==
    /\ ~FlowOnly /\ LiveGate /\ m.hook = "prepMap"
    /\ Set([m EXCEPT !.menu = "map", !.hook = "idle", !.escFront = @ /\ m.menu = "map"])
MapLinks ==
    /\ ~FlowOnly /\ LiveGate /\ m.menu = "map"
    /\ Set(OpenItem(m))

\* OpenMenuWidget uses a separate escape_menu watch. Cursor-leave during
\* primary-button submenu selection can keep the window placed. escFront tells whether
\* the widget was raised after the shared menu. Only a first show raises a window.
\* The quick menu key closes an open item menu first. A long ESC opens nothing over one.
OpenEscapeWidget ==
    /\ ~FlowOnly /\ LiveGate /\ m.esc = "closed"
    /\ Set([CloseItem(m) EXCEPT !.esc = "prepared"])
ShowEscapeWidget ==
    /\ ~FlowOnly /\ LiveGate /\ m.esc = "prepared"
    /\ Set([m EXCEPT !.esc = "shown", !.escFront = TRUE])
CloseEscapeWidget ==
    /\ ~FlowOnly /\ m.esc = "shown"
    /\ \E sameId \in BOOLEAN:
       /\ sameId
       /\ Update([m EXCEPT !.esc = "closed", !.escFront = FALSE],
                 NoFault(sameId, "escapeWidget"))
\* Keyboard asks the shared scene for has_item_menu and then escape.
\* The optional front surface is not itself owned by the shared watch.
SharedVisible(r) == r.menu \in {"item", "search", "map"}
EscapeOwner(r, layer, otherMode) ==
    IF layer = "first" THEN "first"
    ELSE IF layer = "after" /\ ~otherMode /\ ~SharedVisible(r) THEN "after"
    ELSE IF r.esc = "shown" /\ (r.escFront \/ ~SharedVisible(r)) THEN "widget"
    ELSE IF SharedVisible(r) THEN r.menu ELSE "none"

\* A delayed close must also match the kind and opening in the current scene.
SurfaceEscape(layer, otherMode, sameOpening) ==
    LET owner == EscapeOwner(m, layer, otherMode)
    IN  IF ~sameOpening \/ owner \in {"none", "first", "after"} THEN IgnoreSurface
        ELSE IF owner = "widget" THEN CloseEscapeWidget ELSE EscapeDismiss

EscapePlacementFailed ==
    /\ ~FlowOnly /\ m.esc = "prepared"
    /\ Set([m EXCEPT !.esc = "closed"])

\* The OS PID may change before the hook event is consumed. NoOverlayInBackground
\* is evaluated after foreground-loss cleanup, as in the previous model.
LivePidLost == ~FlowOnly /\ fg /\ live /\ live' = FALSE /\ UNCHANGED <<m, fg, fault>>
LoseForeground == ~FlowOnly /\ fg /\ ~live /\ fg' = FALSE /\ m' = Empty /\ UNCHANGED <<live, fault>>
GainForeground == ~FlowOnly /\ ~fg /\ fg' = TRUE /\ live' = TRUE /\ UNCHANGED <<m, fault>>

Next ==
    \/ PressOmni \/ CopyItem \/ CopyEmpty \/ OtherCopy \/ CaptureScreen \/ CaptureDirect \/ CaptureError \/ StaleReply
    \/ ReleaseOmni \/ OmniDeadline \/ BeginCalibration \/ ReloadSearch \/ InvalidateCalibrationEpoch \/ FinishCalibration
    \/ OpenChatMacroMenu \/ ShowItemMenu \/ ItemPlacementFailed
    \/ ActivateSearchDismissal \/ RepositionActiveSearch \/ SearchHookFailed
    \/ EnterSearch \/ CursorExit \/ SyncPanelsDisarmStaleSearch \/ OutsideClick
    \/ EscapeDismiss \/ StaleDismiss \/ PickMenu \/ CloseSearchHeader
    \/ SurfaceEscape("none", FALSE, FALSE) \/ SurfaceEscape("none", FALSE, TRUE)
    \/ RecallMap \/ HoldMap \/ ReleaseHoldMap \/ PlaceMap \/ MoveMap \/ MapHookFailed \/ MapLinks
    \/ OpenEscapeWidget \/ ShowEscapeWidget \/ CloseEscapeWidget \/ EscapePlacementFailed
    \/ LivePidLost \/ LoseForeground \/ GainForeground

Spec == Init /\ [][Next]_vars
TypeOK ==
    /\ fg \in BOOLEAN /\ live \in BOOLEAN /\ m.entered \in BOOLEAN /\ m.calibration \in BOOLEAN
    /\ m.fullCurrent \in BOOLEAN /\ m.searchGuard \in BOOLEAN
    /\ m.holdAttempt \in BOOLEAN /\ m.ignored \in BOOLEAN
    /\ m.join \in {"idle", "immediate", "shortLong"}
    /\ m.copy \in {"none", "empty", "item", "map", "gem", "other"}
    /\ m.cap \in {"none", "fallback", "screen", "direct", "tree", "error"}
    /\ m.hold \in {"down", "short", "long"}
    /\ m.menu \in {"none", "itemWaiting", "item", "search", "mapWaiting", "map"}
    /\ m.origin \in {"none", "omni", "recall", "hold"}
    /\ m.hook \in {"idle", "prepItem", "actItem", "prepSearch", "actSearch", "prepMap", "actMap", "escMap"}
    /\ m.esc \in {"closed", "prepared", "shown"}
    /\ m.escFront \in BOOLEAN /\ (m.escFront => m.esc = "shown")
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
    /\ (m.hook = "prepMap" => m.menu \in {"mapWaiting", "map"})
    /\ (m.hook \in {"actMap", "escMap"} => m.menu = "map")
    /\ (m.origin # "none" <=> m.menu \in {"mapWaiting", "map"})

\* Clicking to move must not close a map shown only while a key is down. ESC still does.
HeldMapWatchesOnlyEscape ==
    (m.origin = "hold" /\ m.menu = "map") => m.hook = "escMap"

\* The delivered click itself: it may not close a held map.
HeldMapSurvivesOutsideClick ==
    [][(OutsideClick /\ m.origin = "hold") => m'.menu = m.menu]_vars

ScenePriority ==
    /\ EscapeOwner(m, "first", FALSE) = "first"
    /\ EscapeOwner(m, "never", FALSE) = EscapeOwner(m, "none", FALSE)
    /\ EscapeOwner(m, "after", TRUE) = EscapeOwner(m, "none", TRUE)
    /\ SharedVisible(m) =>
         EscapeOwner(m, "after", FALSE) = (IF m.escFront THEN "widget" ELSE m.menu)
    /\ ~SharedVisible(m) => EscapeOwner(m, "after", FALSE) = "after"
    /\ ~SharedVisible(m) /\ m.esc = "shown" => EscapeOwner(m, "none", FALSE) = "widget"

StaleSurfaceKeepsOpening ==
    [][SurfaceEscape("none", FALSE, FALSE) =>
           /\ m'.ignored # m.ignored
           /\ UNCHANGED <<m.menu, m.hook, m.searchGuard, m.esc, m.escFront, m.origin>>]_vars

\* Visible menus accept ESC even while the mouse watch is pending or failed.
VisibleMenuClosesOnEscape ==
    (m.menu \in {"item", "search", "map"} /\ ~m.escFront)
        => ENABLED (EscapeDismiss /\ m'.menu = "none")

\* ESC must not close a menu behind a widget that was raised after it.
EscapeTakesFrontWindow ==
    [][m.escFront /\ m.menu # "none" => ~EscapeDismiss]_vars

CopyDelivered(kind) ==
    \E sameId, current, contextOK \in BOOLEAN, change \in Changes: CopyResult(kind, sameId, current, contextOK, change)
AnyCopyDelivered ==
    \E kind \in {"item", "empty", "gem", "map", "other", "failed"}: CopyDelivered(kind)
DetectionDelivered ==
    \E kind \in {"screen", "direct", "tree", "error"}, sameId, current, contextOK \in BOOLEAN,
       change \in Changes:
        CaptureResult(kind, sameId, current, contextOK, change)
HoldDelivered == ReleaseOmni \/ OmniDeadline

RecallClearsJoin == [][RecallMap => m'.join = "idle"]_vars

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
        \/ (PickMenu /\ m.menu = "item") \/ MapLinks \/ RecallMap \/ HoldMap) => fg /\ live]_vars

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

\* A recognized direct screen resolves on the empty copy without waiting for the hold.
DirectScreenSkipsHold ==
    [][((CopyDelivered("empty") /\ m.cap \in Direct)
        \/ (m.copy = "empty" /\ CaptureDirect)) =>
        /\ m'.join = "idle"
        /\ m'.menu # "search"]_vars

\* The empty-copy long branch selects purchase instead of search in ShortLong.
\* Only a valid purchase closes the item menu opened during the join.
LongHoldSkipsSearch ==
    [][(m.join = "shortLong" /\
        ((m.hold = "long" /\ (CopyDelivered("empty") \/ (DetectionDelivered /\ m.copy = "empty")))
         \/ (m.copy = "empty" /\ (\E contextOK \in BOOLEAN, change \in Changes: HoldResult("long", FALSE, contextOK, change))))) =>
        m'.menu \in {m.menu, CloseItem(m).menu}]_vars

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

\* Opening the ESC widget never leaves an item menu under it.
WidgetOpensWithoutItemMenu ==
    [][OpenEscapeWidget => m'.menu \notin {"itemWaiting", "item"}]_vars

\* The map preview in the hold view does not replace a menu the user is reading.
HoldViewKeepsOpenMenu ==
    [][(HoldMap /\ m.menu # "none") =>
        /\ m'.menu = m.menu
        /\ m'.holdAttempt # m.holdAttempt]_vars
=============================================================================
