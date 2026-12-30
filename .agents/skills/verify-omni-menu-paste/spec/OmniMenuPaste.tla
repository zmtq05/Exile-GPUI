---------------------------- MODULE OmniMenuPaste ----------------------------
EXTENDS Naturals
CONSTANT FlowOnly
VARIABLES m, fg, live, fault
vars == <<m, fg, live, fault>>

DelayKinds == {"search", "map", "widget"}
NoClose == <<"none", 0>>
EmptyDelay == [enabled |-> FALSE, pending |-> "none", id |-> 0,
               second |-> NoClose, draining |-> FALSE,
               version |-> [k \in DelayKinds |-> 0]]
Empty == [delay |-> EmptyDelay, join |-> "idle", copy |-> "none", cap |-> "none",
          hold |-> "down", calibration |-> FALSE, fullCurrent |-> FALSE,
          menu |-> "none", origin |-> "none", hook |-> "idle", entered |-> FALSE,
          esc |-> "closed", escFront |-> FALSE, searchGuard |-> FALSE,
          holdAttempt |-> FALSE, ignored |-> FALSE]
DelayStart == [Empty EXCEPT !.delay.enabled = TRUE]
DelayInit == m = DelayStart /\ fg = TRUE /\ live = TRUE /\ fault = "none"
Init == (m = Empty /\ fg = TRUE /\ live = TRUE /\ fault = "none") \/ (~FlowOnly /\ DelayInit)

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
\* A pending ShortLong press can arrive after the area log has already changed the profile.
Changes == {"none", "area", "mode", "profile"}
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
        IF change # "none" \/ (r.cap \in {"screen", "single"} /\ ~contextOK)
        THEN done ELSE CloseItem(done)
    ELSE IF r.cap = "error" \/ ~contextOK THEN done
    \* capture_result returns PasteNow only for one visible entry in the detected list.
    ELSE IF r.cap = "single" THEN
        IF change \in {"mode", "area"} THEN done ELSE CloseItem(done)
    ELSE [CloseMenu(done) EXCEPT !.menu = "search", !.hook = "prepSearch", !.searchGuard = TRUE,
                                 !.escFront = FALSE]

JoinDecision(r, contextOK, change) ==
    LET result == Decide(r, contextOK, change)
        purchase == r.join = "shortLong" /\ r.hold = "long" /\ r.cap \notin Direct \cup {"none"}
        staleTree == r.cap = "tree" /\ change = "mode"
        ready == r.join = "immediate" \/ r.hold = "short"
        single == r.cap = "single" /\ ready
        valid == IF purchase THEN change = "none" /\ (contextOK \/ r.cap \in {"fallback", "error"})
                 ELSE contextOK /\ change \in {"none", "profile"}
        targetOK == r.copy = "empty" /\ (purchase \/ single) =>
                      /\ result.join = "idle"
                      /\ result.menu = (IF valid THEN CloseItem(r).menu ELSE r.menu)
                      /\ result.hook = (IF valid THEN CloseItem(r).hook ELSE r.hook)
    IN
    [state |-> result, error |-> IF ~targetOK THEN "target" ELSE NoFault(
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

CopyRoute(sameId, current) ==
    LiveGate /\ m.join # "idle" /\ m.copy = "none" /\ sameId /\ current
CopyResult(kind, sameId, current, contextOK, change) ==
    /\ CopyRoute(sameId, current)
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
CaptureSingle == ~FlowOnly /\ \E ctx \in BOOLEAN, change \in Changes:
    CaptureResult("single", TRUE, TRUE, ctx, change)
CaptureDirect == ~FlowOnly /\ \E kind \in Direct, ctx \in BOOLEAN, change \in Changes:
    CaptureResult(kind, TRUE, TRUE, ctx, change)
CaptureError == ~FlowOnly /\ \E ctx \in BOOLEAN, change \in Changes: CaptureResult("error", TRUE, TRUE, ctx, change)
\* An ignored input is visible even when no window or request changes.
IgnoreSurface ==
    /\ ~FlowOnly /\ fg
    /\ Set([m EXCEPT !.ignored = ~@])

\* Keep attempting the actual handlers too. Dropping an ID, generation or
\* one-shot guard must make the violating outcome reachable.
StaleReply ==
    /\ ~FlowOnly /\ fg
    /\ \/ IgnoreSurface
       \/ \E sameId, current \in BOOLEAN:
          \/ /\ ~sameId \/ ~current \/ m.copy # "none"
             /\ CopyResult("empty", sameId, current, TRUE, "none")
          \/ /\ ~sameId \/ ~current \/ m.cap # "none"
             /\ CaptureResult("screen", sameId, current, TRUE, "none")

HoldActive == LiveGate /\ m.join # "idle" /\ m.hold = "down" /\ ~m.calibration
HoldResult(h, timer, contextOK, change) ==
    /\ HoldActive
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
Select(sameId, current, rowOK) ==
    /\ current /\ sameId
    /\ IF m.menu = "search" THEN
          Update(CloseMenu(m), NoFault(sameId /\ current, "opening"))
       ELSE /\ m.menu = "item" /\ LiveGate /\ rowOK
            /\ Update(CloseMenu(m), NoFault(sameId /\ current /\ LiveGate, "itemPick"))

Header(sameOpening, current) ==
    /\ m.menu = "search" /\ sameOpening /\ current
    /\ Update(CloseMenu(m), NoFault(sameOpening /\ current, "opening"))

PickMenu == Select(TRUE, TRUE, TRUE)
CloseSearchHeader == ~FlowOnly /\ Header(TRUE, TRUE)

\* Search consumes its valid opening before checking entry context. Only item
\* choices require a placed window, a live PID and an in-bounds index.
RejectedPick ==
    /\ ~FlowOnly /\ fg /\ m.menu \in {"itemWaiting", "item", "search"}
    /\ \/ IgnoreSurface
       \/ \E sameId, current, rowOK \in BOOLEAN:
          \/ /\ ~sameId \/ ~current
             /\ Header(sameId, current)
          \/ /\ ~sameId \/ ~current \/ m.menu = "itemWaiting"
                \/ (m.menu = "item" /\ (~live \/ ~rowOK))
             /\ Select(sameId, current, rowOK)

\* A successful map open cancels wheel paste. The hold view skips the map while an item menu,
\* gem links, search or map is open and during pending and active paste state (ready_hold_views).
\* Non-menu blockers are sampled by ready_hold_views at the time of the attempt.
\* Explicit recall cancels the Omni join, queued game copy and first pending paste.
\* Origin "hold" covers the hold view and recall_hold. Both ignore outside clicks.
RecallMap ==
    /\ ~FlowOnly /\ LiveGate
    /\ \E held \in BOOLEAN:
        Set(IF ~held /\ m.origin = "recall" THEN CloseMenu(m)
            ELSE [ClearJoin(CloseMenu(m)) EXCEPT !.menu = "mapWaiting",
                      !.origin = IF held THEN "hold" ELSE "recall",
                      !.hook = IF held THEN "idle" ELSE "prepMap"])
\* show_map_info closes the previous item/map first. An opening failure
\* returns from finish_map_info_open before clearing the search watch or join.
FailedRecall ==
    /\ ~FlowOnly /\ LiveGate
    /\ LET kept == IF m.menu = "search" THEN m ELSE CloseMenu(m)
       IN Set([kept EXCEPT !.ignored = ~m.ignored])

HoldPreview(blocker) ==
    /\ ~FlowOnly /\ LiveGate
    /\ IF m.menu = "none" /\ blocker = "none"
          THEN Set([CloseMenu(m) EXCEPT !.menu = "mapWaiting", !.origin = "hold",
                    !.holdAttempt = ~m.holdAttempt])
          ELSE Set([m EXCEPT !.holdAttempt = ~m.holdAttempt])
HoldBlockers == {"links", "pending", "wheel", "noMap"}
BlockedPreview == \E blocker \in HoldBlockers: HoldPreview(blocker)
HoldMap == HoldPreview("none") \/ BlockedPreview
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
LinkRequest(sameId, current, hasLinks) ==
    /\ ~FlowOnly /\ m.menu = "map"
    /\ IF sameId /\ current THEN
           Set(IF LiveGate /\ hasLinks THEN OpenItem(m) ELSE CloseMenu(m))
       ELSE IgnoreSurface
MapLinks == LiveGate /\ LinkRequest(TRUE, TRUE, TRUE)
MapWithoutLinks == LinkRequest(TRUE, TRUE, FALSE) \/ (~live /\ LinkRequest(TRUE, TRUE, TRUE))
StaleLinks == LinkRequest(FALSE, TRUE, TRUE) \/ LinkRequest(TRUE, FALSE, TRUE)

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

\* A deadline asks escape(false), so an AfterMenus layer in front can now
\* receive ESC even with a shared menu behind it.
DeadlineOwner(r, layer) ==
    IF layer = "after" THEN layer ELSE EscapeOwner(r, layer, FALSE)
StashUncovered(r, inside) == ~inside \/ ~(SharedVisible(r) \/ r.esc = "shown")

\* Unlike the quick menu key, a delayed long ESC rechecks scene.escape(false)
\* and must not replace an item that is not yet visible.
LongEscape(layer, eligible) ==
    /\ ~FlowOnly /\ LiveGate
    /\ IF eligible /\ DeadlineOwner(m, layer) = "none" /\ m.menu # "itemWaiting"
              /\ m.esc = "closed"
       THEN OpenEscapeWidget ELSE IgnoreSurface
LongEscapeKey == \E layer \in {"none", "first", "after"}, eligible \in BOOLEAN:
    LongEscape(layer, eligible)

EscapePlacementFailed ==
    /\ ~FlowOnly /\ m.esc = "prepared"
    /\ Set([m EXCEPT !.esc = "closed"])

\* The OS PID may change before the hook event is consumed. NoOverlayInBackground
\* is evaluated after foreground-loss cleanup, as in the previous model.
LivePidLost == ~FlowOnly /\ fg /\ live /\ live' = FALSE /\ UNCHANGED <<m, fg, fault>>
LoseForeground == ~FlowOnly /\ fg /\ ~live /\ fg' = FALSE /\ m' = Empty /\ UNCHANGED <<live, fault>>
GainForeground == ~FlowOnly /\ ~fg /\ fg' = TRUE /\ live' = TRUE /\ UNCHANGED <<m, fault>>

\* Test the shared route before expanding the reply and context choices.
CopyService == CopyRoute(TRUE, TRUE) /\ (CopyItem \/ CopyEmpty \/ OtherCopy)
Completion ==
    \/ DetectRoute(TRUE, TRUE) /\ (CaptureScreen \/ CaptureDirect \/ CaptureSingle \/ CaptureError)
    \/ HoldActive /\ (ReleaseOmni \/ OmniDeadline)

\* HookEvent::Close captures an opening. Another handler may change the
\* visible stack before the coordinator checks scene.contains(id).
delay == m.delay
Shown(r, kind) == IF kind = "widget" THEN r.esc = "shown" ELSE r.menu = kind
DelayTop(r) == EscapeOwner(r, "none", FALSE)
DelayVersion(r, kind) == IF kind = "none" THEN 0 ELSE r.delay.version[kind]
ClearWidget(r) == [r EXCEPT !.esc = "closed", !.escFront = FALSE]

DelayShow(kind, armed) ==
    /\ LiveGate /\ delay.version[kind] < 2
    /\ IF kind = "widget" THEN m.esc = "closed" /\ armed ELSE m.menu = "none"
    /\ LET raised ==
             CASE kind = "widget" -> [m EXCEPT !.esc = "shown", !.escFront = TRUE]
               [] kind = "search" -> [m EXCEPT !.menu = "search", !.escFront = FALSE,
                    !.hook = IF armed THEN "actSearch" ELSE "idle", !.searchGuard = armed]
               [] OTHER -> [m EXCEPT !.menu = "map", !.escFront = FALSE,
                    !.hook = IF armed THEN "actMap" ELSE "idle", !.origin = "recall"]
       IN Set([raised EXCEPT !.delay.version[kind] = @ + 1])

DelayWithdraw(kind) ==
    /\ LiveGate /\ Shown(m, kind)
    /\ Set(IF kind = "widget" THEN ClearWidget(m) ELSE CloseMenu(m))

\* Up to two fresh presses before dispatch. Once the second moves to the
\* head, drain this burst before considering a new one.
DelayPress(admit) ==
    /\ LiveGate /\ DelayTop(m) # "none" /\ delay.second = NoClose /\ ~delay.draining
    /\ IF ~admit THEN IgnoreSurface
       ELSE IF delay.pending = "none"
            THEN Set([m EXCEPT !.delay.pending = DelayTop(m),
                               !.delay.id = DelayVersion(m, DelayTop(m))])
            ELSE Set([m EXCEPT !.delay.second = <<DelayTop(m), DelayVersion(m, DelayTop(m))>>])

DelayPresent == Shown(m, delay.pending) /\ DelayVersion(m, delay.pending) = delay.id
DelayDeliver ==
    /\ delay.enabled /\ delay.pending # "none"
    /\ LET result == IF ~DelayPresent THEN m
                     ELSE IF delay.pending = "widget" THEN ClearWidget(m) ELSE CloseMenu(m)
       IN Set([result EXCEPT !.delay.pending = delay.second[1], !.delay.id = delay.second[2],
                !.delay.second = NoClose, !.delay.draining = delay.second # NoClose])

DelayNext ==
    \/ DelayDeliver
    \/ \E k \in DelayKinds: DelayWithdraw(k) \/ \E armed \in BOOLEAN: DelayShow(k, armed)
    \/ \E admit \in BOOLEAN: DelayPress(admit)
    \/ delay.pending # "none" /\ LivePidLost
    \/ LoseForeground
    \/ /\ delay.pending = "none" /\ DelayTop(m) = "none"
       /\ \A k \in DelayKinds: delay.version[k] = 2
       /\ UNCHANGED vars

DelayOwnership ==
    /\ delay.enabled \in BOOLEAN /\ delay.pending \in DelayKinds \cup {"none"}
    /\ delay.id \in 0..2 /\ delay.version \in [DelayKinds -> 0..2]
    /\ (delay.pending = "none" <=> delay.id = 0)
    /\ delay.draining \in BOOLEAN
    /\ (delay.draining => delay.second = NoClose /\ delay.pending # "none")
    /\ (delay.second # NoClose =>
          /\ delay.pending # "none" /\ delay.second[1] \in DelayKinds
          /\ delay.second[2] \in 1..delay.version[delay.second[1]])
    /\ (delay.pending # "none" => delay.enabled /\ delay.id <= delay.version[delay.pending])
    /\ delay.enabled => \A k \in DelayKinds: Shown(m, k) => delay.version[k] > 0

DelayTargetOnly ==
    [][delay.enabled =>
        /\ (DelayPress(FALSE) => UNCHANGED <<delay, m.menu, m.esc, m.hook>>)
        /\ (DelayPress(TRUE) =>
              LET target == <<DelayTop(m), delay.version[DelayTop(m)]>>
              IN IF delay.pending = "none"
                 THEN <<delay'.pending, delay'.id>> = target /\ delay'.second = NoClose
                 ELSE delay'.second = target)
        /\ (delay.second # NoClose /\ fg' /\ ~DelayDeliver => UNCHANGED delay.second)
        /\ (delay.pending # "none" /\ fg' /\ ~DelayDeliver =>
              UNCHANGED <<delay.pending, delay.id>>)
        /\ (DelayDeliver =>
              /\ <<delay'.pending, delay'.id>> = delay.second /\ delay'.second = NoClose
              /\ delay'.draining = (delay.second # NoClose) /\ UNCHANGED delay.version
              /\ \A k \in DelayKinds:
                   Shown(m', k) = (Shown(m, k) /\ (k # delay.pending \/ delay.version[k] # delay.id))
              /\ (delay.pending # m.menu \/ delay.id # DelayVersion(m, m.menu) =>
                    UNCHANGED <<m.menu, m.hook, m.searchGuard, m.origin>>)
              /\ (delay.pending # "widget" \/ delay.id # delay.version["widget"] =>
                    UNCHANGED <<m.esc, m.escFront>>))]_vars

ImmediateNext ==
    \/ PressOmni \/ CopyService \/ Completion \/ StaleReply
    \/ BeginCalibration \/ ReloadSearch \/ InvalidateCalibrationEpoch \/ FinishCalibration
    \/ OpenChatMacroMenu \/ ShowItemMenu \/ ItemPlacementFailed
    \/ ActivateSearchDismissal \/ RepositionActiveSearch \/ SearchHookFailed
    \/ EnterSearch \/ CursorExit \/ SyncPanelsDisarmStaleSearch \/ OutsideClick
    \/ EscapeDismiss \/ StaleDismiss \/ PickMenu \/ CloseSearchHeader \/ RejectedPick
    \/ SurfaceEscape("none", FALSE, FALSE) \/ SurfaceEscape("none", FALSE, TRUE)
    \/ RecallMap \/ HoldMap \/ ReleaseHoldMap \/ PlaceMap \/ MoveMap \/ MapHookFailed \/ MapLinks
    \/ FailedRecall \/ MapWithoutLinks \/ StaleLinks \/ LongEscapeKey
    \/ OpenEscapeWidget \/ ShowEscapeWidget \/ CloseEscapeWidget \/ EscapePlacementFailed
    \/ LivePidLost \/ LoseForeground \/ GainForeground

Next == IF delay.enabled THEN DelayNext ELSE ImmediateNext

Spec == Init /\ [][Next]_vars
TypeOK ==
    /\ fg \in BOOLEAN /\ live \in BOOLEAN /\ m.entered \in BOOLEAN /\ m.calibration \in BOOLEAN
    /\ m.fullCurrent \in BOOLEAN /\ m.searchGuard \in BOOLEAN
    /\ m.holdAttempt \in BOOLEAN /\ m.ignored \in BOOLEAN
    /\ m.join \in {"idle", "immediate", "shortLong"}
    /\ m.copy \in {"none", "empty", "item", "map", "gem", "other"}
    /\ m.cap \in {"none", "fallback", "screen", "single", "direct", "tree", "error"}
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
    /\ (m.join = "idle" => m.cap = "none" /\ m.copy = "none" /\ m.hold = "down")
    /\ (m.copy = "gem" => m.hold = "down")
    /\ (m.copy = "empty" => m.cap = "none" \/
        (m.join = "shortLong" /\ m.hold = "down" /\ m.cap \notin Direct))
    /\ (m.menu = "search" => m.join = "idle")

\* A closed search cannot carry cursor entry into the next opening.
CursorEntryBelongsToSearch == m.entered => m.menu = "search"

\* Shared watches need an owner. Search preparation also needs its disarm guard.
SharedWatchHasOwner ==
    /\ (m.hook \in {"prepSearch", "actSearch"} <=> m.searchGuard)
    /\ (m.searchGuard => m.menu = "search")
    /\ (m.hook = "prepItem" => m.menu = "itemWaiting")
    /\ (m.hook = "actItem" => m.menu = "item")
    /\ (m.hook = "escMap" => m.origin = "hold")
    /\ (m.origin = "hold" => m.hook \in {"idle", "escMap"})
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
    /\ DeadlineOwner(m, "after") = "after"
    /\ StashUncovered(m, FALSE)
    /\ ((SharedVisible(m) \/ m.escFront) => ~StashUncovered(m, TRUE))
    /\ (m.esc = "shown" => ~StashUncovered(m, TRUE))
    /\ (~SharedVisible(m) /\ m.esc # "shown" => StashUncovered(m, TRUE))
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

\* Only an empty copy reaches the screen fallback. For every other copy
\* class, Decide is independent of context and target changes.
CopyDelivered(kind) ==
    \E sameId, current \in BOOLEAN:
        /\ CopyRoute(sameId, current)
        /\ IF kind = "empty"
           THEN \E ctx \in BOOLEAN, change \in Changes: CopyResult(kind, sameId, current, ctx, change)
           ELSE CopyResult(kind, sameId, current, TRUE, "none")
AnyCopyDelivered ==
    \E kind \in {"item", "empty", "gem", "map", "other", "failed"}: CopyDelivered(kind)
DetectionDelivered ==
    \E sameId, current \in BOOLEAN:
        /\ DetectRoute(sameId, current)
        /\ \E kind \in {"screen", "single", "direct", "tree", "error"}, ctx \in BOOLEAN, change \in Changes:
               CaptureResult(kind, sameId, current, ctx, change)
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
    [][LiveGate \/
       ~(PressOmni \/ AnyCopyDelivered \/ DetectionDelivered \/ HoldDelivered
         \/ (PickMenu /\ m.menu = "item") \/ MapLinks \/ RecallMap \/ HoldMap \/ FailedRecall)]_vars

\* Check the postcondition first to avoid enumerating irrelevant event payloads.
JoinInputsAcceptedOnce ==
    [][/\ (m.copy = "none" \/ ~AnyCopyDelivered)
       /\ (m.cap = "none" \/ ~DetectionDelivered)
       /\ (m.hold = "down" \/ ~HoldDelivered)]_vars

\* Detection and hold can arrive first, but neither can resolve without copy.
JoinWaitsForCopy ==
    [][m.copy # "none" \/ (m'.join = m.join /\ m'.menu = m.menu)
       \/ ~(DetectionDelivered \/ HoldDelivered)]_vars

\* Classified copy takes priority over the screen fallback.
ClassifiedCopySelectsOutcome ==
    [][/\ (m'.menu = "itemWaiting" \/ ~CopyDelivered("item"))
       /\ (m'.menu = "mapWaiting" \/ ~CopyDelivered("map"))
       /\ (m'.menu = m.menu \/ ~CopyDelivered("other"))]_vars

\* A recognized direct screen resolves on the empty copy without waiting for the hold.
DirectScreenSkipsHold ==
    [][(m'.join = "idle" /\ m'.menu # "search")
       \/ ~((m.cap \in Direct /\ CopyDelivered("empty"))
            \/ (m.copy = "empty" /\ CaptureDirect))]_vars

\* The empty-copy long branch selects purchase instead of search in ShortLong.
\* Only a valid purchase closes the item menu opened during the join.
LongHoldSkipsSearch ==
    [][m'.menu \in {m.menu, CloseItem(m).menu} \/ m.join # "shortLong" \/
        ~((m.hold = "long" /\ (CopyDelivered("empty") \/ (m.copy = "empty" /\ DetectionDelivered)))
         \/ (m.copy = "empty" /\ (\E contextOK \in BOOLEAN, change \in Changes: HoldResult("long", FALSE, contextOK, change))))]_vars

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

EffectMatchesTarget == fault # "target"

RejectedInputPreservesState ==
    [][(m'.ignored # m.ignored /\ m' = [m EXCEPT !.ignored = ~@])
       \/ ~(StaleReply \/ RejectedPick \/ StaleLinks)]_vars
FailedRecallKeepsSearch ==
    [][FailedRecall =>
        /\ UNCHANGED <<m.join, m.cap, m.copy, m.hold, m.entered, m.searchGuard>>
        /\ (m.menu = "search" => m'.menu = "search" /\ m'.hook = m.hook)
        /\ (m.menu # "search" => m'.menu = "none" /\ m'.hook = "idle")
        /\ m'.ignored # m.ignored]_vars
ReadingBlocksPreview ==
    [][BlockedPreview => m' = [m EXCEPT !.holdAttempt = ~@]]_vars
LinkFallbackAvailable ==
    m.menu = "map" =>
        /\ ENABLED (LinkRequest(TRUE, TRUE, FALSE) /\ m'.menu = "none")
        /\ (~live => ENABLED (LinkRequest(TRUE, TRUE, TRUE) /\ m'.menu = "none"))
LinkFallbackClosesMap ==
    [][MapWithoutLinks => m'.menu = "none" /\ m'.hook = "idle"]_vars
LongEscapeRespectsScene ==
    [][(m'.esc = "prepared" /\ m.esc # "prepared" /\ LongEscapeKey) =>
        /\ m.menu \notin {"itemWaiting", "item", "search", "map"}
        /\ ~LongEscape("after", TRUE) /\ ~LongEscape("first", TRUE)
        /\ ~LongEscape("none", FALSE)]_vars

DelayReturns ==
    WF_vars(delay.enabled /\ DelayDeliver /\ Next) => ((delay.pending # "none") ~> (delay.pending = "none"))

\* A new press cancels a prior join. Service of copy and any remaining
\* capture/hold is assumed only while the corresponding action stays enabled.
WaitingCopy == m.join # "idle" /\ m.copy = "none"
JoinProgress ==
    (WF_vars(CopyService /\ Next) /\ WF_vars(m.copy # "none" /\ Completion /\ Next)
     /\ WF_vars(LoseForeground /\ Next))
        => /\ (WaitingCopy ~> ~WaitingCopy)
           /\ (m.copy # "none" ~> m.copy = "none")
           /\ (fg /\ ~live ~> ~fg)
=============================================================================
