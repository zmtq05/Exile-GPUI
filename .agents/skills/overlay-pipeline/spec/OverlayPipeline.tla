--------------------------- MODULE OverlayPipeline ---------------------------
EXTENDS Naturals

CONSTANTS Profiles, SkipLiveCheck, MoveProfiles
VARIABLE profile, s
vars == <<profile, s>>
Product == {"Anoints", "Alarm", "Fixed", "Notice", "Gem", "OneShot"}
LiveCheck == profile \in Product \ SkipLiveCheck
EntryCheck == profile \in {"Anoints", "Alarm"}
ShownKey == <<"running", 1>>
FailedKey == <<"paused", 1>>
OtherGame == <<"paused", 2>>
Init ==
    /\ profile \in Profiles
    /\ s = [phase |-> IF profile \in Product THEN "start" ELSE "ready",
            live |-> TRUE, owned |-> FALSE, adopted |-> FALSE, atEntry |-> TRUE,
            measured |-> "none", attempts |-> 0, visible |-> FALSE,
            confirmed |-> FALSE, cached |-> "none", request |-> "none", trayOpen |-> FALSE, queue |-> 0,
            latest |-> 0, scheduled |-> FALSE, batch |-> 0,
            generation |-> 1, moved |-> 0, retryShow |-> FALSE,
            tooltip |-> ShownKey, failed |-> <<>>, asked |-> <<>>,
            called |-> FALSE, succeeded |-> FALSE, early |-> FALSE,
            toast |-> [id |-> 1, active |-> TRUE, window |-> 0, visible |-> FALSE,
                       peer |-> FALSE, failures |-> 0, arms |-> 0, first |-> FALSE]]

\* All product paths create hidden. An adopt error closes the transient or
\* aborts fixed-panel startup before a coordinator can show it.
CreateHidden ==
    /\ UNCHANGED profile
    /\ s.phase = "start"
    /\ s' = [s EXCEPT !.phase = "hidden", !.owned = TRUE]
Adopt ==
    /\ UNCHANGED profile
    /\ s.phase = "hidden"
    /\ \E success \in BOOLEAN:
        s' = [s EXCEPT !.adopted = success, !.owned = success,
                !.phase = IF success THEN "adopted" ELSE "adoptFailed"]

\* OS focus can change independently of coordinator event delivery. Fixed
\* starts in the desired=true branch of sync_fixed_windows (cached true).
LoseForeground ==
    /\ UNCHANGED profile
    /\ s.phase \in {"adopted", "queued", "firstMiss", "measured"}
    /\ s.live
    /\ s' = [s EXCEPT !.live = FALSE]

QueuePlacement ==
    /\ UNCHANGED profile
    /\ s.phase \in {"adopted", "adoptFailed"}
    /\ s.adopted
    /\ (~EntryCheck \/ s.live)
    /\ s' = [s EXCEPT !.phase = "queued", !.atEntry = s.live]

\* First round: enqueue, drain outside the App borrow, read outer rect.
\* A mismatch or failed read causes one more attempt. First show requires
\* a matching rectangle after either attempt.
FlushFirst ==
    /\ UNCHANGED profile
    /\ s.phase = "queued"
    /\ \E result \in {"match", "miss", "unreadable"}:
         s' = [s EXCEPT !.attempts = 1, !.measured = result,
                 !.phase = IF result = "match" THEN "measured" ELSE "firstMiss"]
FlushRetry ==
    /\ UNCHANGED profile
    /\ s.phase = "firstMiss"
    /\ \E result \in {"match", "miss", "unreadable"}:
         s' = [s EXCEPT !.attempts = 2, !.measured = result, !.phase = "measured"]

CanShow ==
    /\ (~LiveCheck \/ s.live)
    /\ s.measured = "match"
\* OneShot is try_initial_show and the openers that inline the same checks.
\* They get one attempt: anything but a successful show closes the window in
\* the same call. The other profiles keep a hidden window for the next tick.
KeepsHidden == profile # "OneShot"
SkipShow ==
    /\ UNCHANGED profile
    /\ \/ s.phase = "adopted" /\ EntryCheck /\ ~s.live
       \/ s.phase = "measured" /\ ~CanShow
    /\ s' = [s EXCEPT !.phase = "skipped", !.owned = KeepsHidden]
Show ==
    /\ UNCHANGED profile
    /\ s.phase = "measured" /\ CanShow
    /\ \E success \in BOOLEAN:
         s' = [s EXCEPT !.phase = "showReturned", !.visible = success,
                 !.confirmed = success, !.owned = success \/ KeepsHidden]

\* A에서 B로 이동한 뒤 실측한 위치만 기억한다. A 또는 B를 다시 요청할 수 있다.
CanMove == profile \in MoveProfiles /\ profile # "Fixed" /\ s.phase = "showReturned" /\ s.visible
\* A retained hidden window may get one more eligible tick. It must measure again.
NextTick ==
    /\ UNCHANGED profile
    /\ profile \in MoveProfiles /\ s.phase \in {"skipped", "showReturned"}
    /\ s.owned /\ ~s.visible /\ ~s.retryShow
    /\ s' = [s EXCEPT !.phase = "adopted", !.retryShow = TRUE, !.live = TRUE,
                     !.measured = "none", !.attempts = 0]
FixedMove ==
    /\ UNCHANGED profile
    /\ profile = "Fixed" /\ profile \in MoveProfiles /\ s.phase = "showReturned" /\ s.visible
    /\ \E result \in {"match", "miss", "unreadable"}:
         s' = [s EXCEPT !.phase = "fixedMoved", !.measured = result,
                 !.visible = result = "match", !.confirmed = result = "match"]
Reposition ==
    /\ UNCHANGED profile
    /\ CanMove
    /\ \E result \in {"A", "B", "other", "unreadable"}:
         s' = [s EXCEPT !.phase = "repositioned", !.measured = result,
                 !.cached = IF result = "unreadable" THEN "none" ELSE result]
RepeatRequest ==
    /\ UNCHANGED profile
    /\ s.phase = "repositioned"
    /\ \E target \in {"A", "B"}:
         s' = [s EXCEPT !.request = target,
                 !.phase = IF s.cached = target THEN "moveSkipped" ELSE "moveRetried"]

\* Attached with an owned window at the reconciliation boundary. Anoints
\* represents the open-label panels. Alarm has the same label contract.
\* After focus loss during the placement call, sync_panels has already passed
\* the branch that could close the window; the next tick is outside the model.
ReconcileTray ==
    /\ UNCHANGED profile
    /\ profile \in {"Anoints", "Alarm"}
    /\ s.phase \in {"skipped", "showReturned"}
    /\ ~(s.phase = "skipped" /\ s.attempts = 0)
    /\ s' = [s EXCEPT !.trayOpen = TRUE,
            !.phase = IF s.phase = "skipped" THEN "skippedAndSynced" ELSE "shownAndSynced"]

\* One numeric HWND, two lifetimes. Closing purges the TLS entry before
\* destruction. The scheduled task remains and can drain an empty queue.
RequestPlace ==
    /\ UNCHANGED profile
    /\ profile = "Deferred" /\ s.phase = "ready" /\ s.queue = 0
    /\ s' = [s EXCEPT !.queue = 1, !.latest = 1, !.scheduled = TRUE]
ReplacePlacement ==
    /\ UNCHANGED profile
    /\ profile = "Deferred" /\ s.phase = "ready" /\ s.queue = 1 /\ s.latest = 1
    /\ s' = [s EXCEPT !.queue = 2, !.latest = 2]
HideBeforeFlush ==
    /\ UNCHANGED profile
    /\ profile = "Deferred" /\ s.phase = "ready" /\ s.scheduled
    /\ s' = [s EXCEPT !.phase = "hiddenPending", !.queue = 0]
ForgetOnClose ==
    /\ UNCHANGED profile
    /\ profile = "Deferred" /\ s.phase = "ready"
    /\ s' = [s EXCEPT !.phase = "closed", !.queue = 0]
ReuseHwnd ==
    /\ UNCHANGED profile
    /\ profile = "Deferred" /\ s.phase = "closed"
    /\ s' = [s EXCEPT !.phase = "reused", !.generation = 2]
TakeBatch ==
    /\ UNCHANGED profile
    /\ profile = "Deferred" /\ s.phase \in {"ready", "closed", "reused", "hiddenPending"}
    /\ s.scheduled
    /\ s' = [s EXCEPT !.phase = "taken", !.batch = s.queue,
            !.queue = 0, !.scheduled = FALSE]
\* request_place during the first drain targets the fresh TLS queue.
QueueDuringFlush ==
    /\ UNCHANGED profile
    /\ profile = "Deferred" /\ s.phase = "taken" /\ s.batch = 1 /\ s.queue = 0
    /\ s' = [s EXCEPT !.queue = 2, !.latest = 2, !.scheduled = TRUE]
ApplyBatch ==
    /\ UNCHANGED profile
    /\ profile = "Deferred" /\ s.phase = "taken"
    /\ s' = [s EXCEPT !.phase = IF s.queue = 0 THEN "applied" ELSE "ready",
                      !.moved = s.batch]

\* A second sync may request the same key, the last success or a new game.
SetTooltip ==
    /\ UNCHANGED profile
    /\ profile = "Tooltip"
    /\ s.phase \in {"ready", "backoff", "due"}
    /\ \E key \in IF s.phase = "ready" THEN {FailedKey} ELSE {FailedKey, OtherGame, ShownKey}:
         LET same == key = s.tooltip
             wait == s.phase = "backoff" /\ s.failed = key
             call == ~same /\ ~wait
         IN \E ok \in IF call THEN BOOLEAN ELSE {FALSE}:
             s' = [s EXCEPT !.asked = key, !.called = call, !.succeeded = ok,
                     !.tooltip = IF ok THEN key ELSE s.tooltip,
                     !.failed = IF ok \/ same THEN <<>> ELSE key,
                     !.early = call /\ s.phase = "backoff" /\ key = s.failed,
                     !.phase = IF ~call THEN "suppressed"
                               ELSE IF ok THEN "tooltipDone"
                               ELSE IF s.phase = "ready" THEN "backoff" ELSE "retryFailed"]
ExpireBackoff ==
    /\ UNCHANGED profile
    /\ profile = "Tooltip" /\ s.phase = "backoff"
    /\ s' = [s EXCEPT !.phase = "due"]

Done ==
    /\ UNCHANGED profile
    /\ \/ s.phase \in {"adoptFailed", "shownAndSynced", "skippedAndSynced",
                       "moveSkipped", "moveRetried", "fixedMoved", "applied",
                       "tooltipDone", "suppressed", "retryFailed"}
       \/ /\ s.phase \in {"skipped", "showReturned"}
          /\ ~CanMove
          /\ (profile \notin {"Anoints", "Alarm"} \/ s.attempts = 0)
       \/ /\ profile = "Deferred" /\ s.phase \in {"closed", "reused"} /\ ~s.scheduled
    /\ UNCHANGED vars

\* One queue key with two possible NoticeIds. The peer is an earlier
\* placement in this batch. Count 5 denotes every count at or above the cap.
ToastProfile == profile \in {"ToastTimed", "ToastPrompt"}
Timed == profile = "ToastTimed"
toast == s.toast
ToastBusy == ToastProfile /\ s.phase # "ready"
ToastPublish ==
    /\ s.phase = "ready" /\ toast.id = 1
    /\ s' = [s EXCEPT !.toast.id = 2, !.toast.active = TRUE,
             !.toast.failures = 0, !.toast.arms = 0]
ToastRemove ==
    /\ s.phase = "ready" /\ toast.active
    /\ s' = [s EXCEPT !.toast.active = FALSE]
ToastChoose ==
    /\ s.phase = "ready"
    /\ \E id \in 1..toast.id, listed \in BOOLEAN:
        LET shown == toast.window = id /\ toast.visible
            take == shown /\ toast.active /\ id = toast.id /\ listed
        IN s' = [s EXCEPT !.phase = "toastClicked", !.asked = <<id, listed>>,
                 !.toast.active = @ /\ ~take]

\* Split sync at the Instant::now sample. No dispatch between the
\* sample and expiry, including when the deadline is exactly now.
ToastSample ==
    /\ s.phase = "ready"
    /\ \E time \in IF toast.active /\ toast.arms = 1 THEN {"before", "at", "after"} ELSE {"none"},
          resize, eligible \in BOOLEAN:
        s' = [s EXCEPT !.phase = "toastSync", !.asked = <<time, resize, eligible>>]

ToastSync ==
    /\ s.phase = "toastSync"
    /\ LET keep == toast.active /\ s.asked[1] \in {"none", "before"}
           close == ~keep \/ s.asked[2] \/ toast.window # toast.id
       IN s' = [s EXCEPT !.phase = IF keep /\ s.asked[3] THEN "toastOpen" ELSE "toastHide",
                !.toast.active = keep, !.toast.window = IF close THEN 0 ELSE @,
                !.toast.visible = @ /\ ~close, !.toast.peer = @ /\ ~s.asked[2]]
ToastOpen ==
    /\ s.phase = "toastOpen"
    /\ \E ok \in IF toast.window = 0 THEN BOOLEAN ELSE {TRUE}:
        s' = [s EXCEPT !.phase = IF ok THEN "toastLayout" ELSE "toastFailed",
                 !.toast.window = IF ok THEN toast.id ELSE 0, !.asked = <<>>]
ToastLayout ==
    /\ s.phase = "toastLayout"
    /\ \E place \in {"lost", "omitted", "place"}:
        s' = [s EXCEPT !.phase = CASE place = "lost" -> "toastHide"
                                    [] place = "omitted" -> "toastReturn"
                                    [] OTHER -> "toastPlace",
                 !.toast.peer = place # "lost", !.toast.visible = @ /\ place # "omitted"]
\* A visible window remains Shown even when remeasurement fails. A hidden
\* one needs a measured match, foreground and a successful native call.
ToastPlace ==
    /\ s.phase = "toastPlace"
    /\ \E visible \in IF toast.visible THEN {TRUE} ELSE BOOLEAN:
        s' = [s EXCEPT !.phase = "toastPost", !.toast.visible = visible,
                 !.toast.first = visible /\ ~toast.visible]
ToastPost ==
    /\ s.phase = "toastPost"
    /\ \E live \in BOOLEAN, raiseFailed \in IF toast.visible /\ ~toast.first THEN BOOLEAN ELSE {FALSE}:
        s' = [s EXCEPT !.phase = CASE ~live -> "toastHide"
                                    [] toast.first -> "toastShown"
                                    [] ~toast.visible /\ toast.arms = 0 -> "toastFailed"
                                    [] OTHER -> "toastReturn",
                 !.toast.visible = @ /\ ~(live /\ ~toast.first /\ raiseFailed),
                 !.toast.first = FALSE, !.live = live, !.asked = <<raiseFailed>>]
ToastHide ==
    /\ s.phase = "toastHide"
    /\ s' = [s EXCEPT !.phase = "toastReturn", !.toast.visible = FALSE,
             !.toast.peer = FALSE, !.asked = <<>>]
ToastShown ==
    /\ s.phase = "toastShown"
    /\ s' = [s EXCEPT !.phase = "toastReturn",
             !.toast.arms = IF Timed /\ toast.arms = 0 THEN @ + 1 ELSE @]
ToastFailed ==
    /\ s.phase = "toastFailed"
    /\ LET count == IF toast.failures < 5 THEN toast.failures + 1 ELSE 5
           drop == Timed /\ count = 5
       IN s' = [s EXCEPT !.phase = "toastReturn", !.toast.active = ~drop,
                !.toast.window = IF drop THEN 0 ELSE @, !.toast.failures = count]
ToastReturn ==
    /\ s.phase \in {"toastReturn", "toastClicked"}
    /\ s' = [s EXCEPT !.phase = "ready", !.live = TRUE, !.asked = <<>>]
ToastStep ==
    /\ ToastProfile /\ UNCHANGED profile
    /\ (ToastPublish \/ ToastRemove \/ ToastChoose \/ ToastSample \/ ToastSync \/ ToastOpen
        \/ ToastLayout \/ ToastPlace \/ ToastPost \/ ToastHide \/ ToastShown
        \/ ToastFailed \/ ToastReturn)

Next ==
    \/ ToastStep
    \/ CreateHidden \/ Adopt \/ LoseForeground \/ QueuePlacement
    \/ FlushFirst \/ FlushRetry \/ SkipShow \/ Show \/ ReconcileTray
    \/ NextTick \/ FixedMove \/ Reposition \/ RepeatRequest
    \/ RequestPlace \/ ReplacePlacement \/ ForgetOnClose \/ ReuseHwnd \/ TakeBatch
    \/ HideBeforeFlush \/ QueueDuringFlush \/ ApplyBatch \/ SetTooltip \/ ExpireBackoff \/ Done
Spec == Init /\ [][Next]_vars

AttemptedShow == s.phase \in {"showReturned", "shownAndSynced"}
PlacementStarted == s.phase \in {"queued", "firstMiss", "measured"} \/ AttemptedShow
AdoptBeforePlacement == PlacementStarted => s.adopted
FirstPlacementInForeground == EntryCheck /\ PlacementStarted => s.atEntry
RetriedMismatch == s.phase = "measured" /\ s.measured # "match" => s.attempts = 2
VerifiedPlacementBeforeShow == AttemptedShow => s.measured = "match"
LiveForegroundBeforeShow == AttemptedShow => s.live
ConfirmedMeansVisible == s.confirmed => s.visible
\* Dropping the handle does not close a GPUI window, so a one-shot opener that
\* does not show its window must close it.
OneShotOwnsOnlyShownWindow ==
    profile = "OneShot" /\ s.phase \in {"adoptFailed", "skipped", "showReturned"} =>
        s.owned = s.visible
\* A hidden window must still go through the first-show path.
VisibleBeforeReposition ==
    s.phase \in {"repositioned", "moveSkipped", "moveRetried"} => s.visible
RetryFailedMove == s.phase = "moveSkipped" => s.measured = s.request
SkipVerifiedMove == s.phase = "moveRetried" => s.measured # s.request
TrayReflectsOwnedWindow == s.phase \in {"shownAndSynced", "skippedAndSynced"} => s.trayOpen
NoQueuedPlacementAfterClose == s.phase \in {"closed", "reused"} => s.queue = 0
NoOldPlacementOnReusedHwnd == s.phase = "applied" /\ s.generation = 2 => s.moved = 0
LastRequestWins == s.phase = "applied" /\ s.moved # 0 => s.moved = s.latest
PendingPlacementIsScheduled == s.queue # 0 => s.scheduled
\* Scheduling a drain for an open window must retain its pending rectangle.
ScheduledPlacementRetainsRequest ==
    profile = "Deferred" /\ s.phase = "ready" /\ s.scheduled =>
        s.queue # 0 /\ s.queue = s.latest
\* Taking the TLS queue must hand its rectangle off to the drain.
TakePreservesPendingRectangle ==
    [][(s.phase # "taken" /\ s'.phase = "taken") => s'.batch = s.queue]_vars
\* Every taken rectangle must be passed to the native placement call.
AppliedBatchMatchesTakenBatch ==
    profile = "Deferred" /\ s.phase = "applied" => s.moved = s.batch
NoEarlyTooltipRetry == ~s.early
FixedMoveRequiresMatch ==
    s.phase = "fixedMoved" => (s.visible <=> s.measured = "match")
HiddenCancelsMove == s.phase = "hiddenPending" => s.queue = 0
ReplacementPossible ==
    profile = "Deferred" /\ s.phase = "ready" /\ s.queue = 1 =>
        ENABLED (ReplacePlacement /\ s'.queue = 2 /\ s'.latest = 2)
SecondDrainKeepsFirstBatch ==
    [][(s.phase = "taken" /\ s.queue # 0) =>
        /\ s'.phase = "ready" /\ s'.moved = s.batch
        /\ s'.queue = s.queue /\ s'.scheduled]_vars
TooltipRetryEnabled ==
    profile = "Tooltip" /\ s.phase = "due" =>
        ENABLED (SetTooltip /\ s'.asked = s.failed /\ s'.called /\ s'.phase = "retryFailed")
TooltipRetryPolicy ==
    [][(profile = "Tooltip" /\ s'.phase \in {"backoff", "suppressed", "tooltipDone", "retryFailed"}) =>
        /\ (s'.called <=> (s'.asked # s.tooltip /\ (s.phase # "backoff" \/ s'.asked # s.failed)))
        /\ s'.tooltip = (IF s'.succeeded THEN s'.asked ELSE s.tooltip)
        /\ s'.failed = (IF s'.succeeded \/ s'.asked = s.tooltip THEN <<>> ELSE s'.asked)]_vars
\* Fair dispatch, with at most one competing request during flush.
PlacementProgress ==
    WF_vars(Next) =>
        /\ (s.phase = "firstMiss" ~> s.phase = "measured")
        /\ ((s.scheduled \/ s.phase = "taken") ~> s.phase = "applied")
ToastState ==
    ToastProfile =>
        /\ toast.failures \in 0..5 /\ toast.window \in 0..toast.id
        /\ toast.arms \in IF Timed THEN 0..1 ELSE {0}
        /\ (toast.first => s.phase = "toastPost" /\ toast.visible)
        /\ (toast.visible => toast.window # 0)
        /\ (toast.active /\ Timed => toast.failures < 5)
        /\ (s.phase = "toastOpen" => toast.active /\ toast.window \in {0, toast.id})
        /\ (s.phase = "toastFailed" => ~toast.visible /\ (toast.window = 0 \/ toast.arms = 0))
        /\ (s.phase \in {"toastLayout", "toastPlace", "toastPost", "toastShown"} =>
            toast.active /\ toast.window = toast.id)
        /\ (s.phase = "toastShown" => toast.visible)
        /\ (s.phase = "ready" /\ toast.active =>
            \A time \in IF toast.arms = 1 THEN {"before", "at", "after"} ELSE {"none"}:
                ENABLED (Next /\ s'.phase = "toastSync" /\ s'.asked = <<time, FALSE, TRUE>>))
        /\ (s.phase = "toastSync" =>
            ENABLED (Next /\ s'.phase =
                IF toast.active /\ s.asked[1] \notin {"at", "after"} /\ s.asked[3]
                THEN "toastOpen" ELSE "toastHide"))
        /\ (s.phase = "toastReturn" /\ toast.visible /\ Timed => toast.arms = 1)
        /\ (s.phase = "toastReturn" /\ ~toast.active => toast.window = 0)
        /\ (s.phase = "toastPost" =>
            /\ ENABLED (Next /\ ~s'.live)
            /\ ENABLED (Next /\ s'.live))
ToastQueuePolicy ==
    [][ToastProfile =>
        /\ (toast.id # toast'.id =>
            toast'.active /\ toast'.failures = 0 /\ toast'.arms = 0)
        /\ (s'.phase = "toastClicked" =>
            LET valid == toast.visible /\ toast.window = toast.id
                         /\ s'.asked = <<toast.id, TRUE>>
            IN toast'.active = (toast.active /\ ~valid))
        /\ (s'.phase = "toastSync" => UNCHANGED s.toast)
        /\ (s.phase = "toastSync" =>
            /\ toast'.active = (toast.active /\ s.asked[1] \notin {"at", "after"})
            /\ ((~toast'.active \/ s.asked[2] \/ toast.window # toast.id) => toast'.window = 0))
        /\ (s.phase = "toastFailed" =>
            /\ toast'.active = (~Timed \/ toast.failures < 4)
            /\ toast'.failures = (IF toast.failures = 5 THEN 5 ELSE toast.failures + 1))]_vars
ToastPresentationPolicy ==
    [][ToastProfile =>
        /\ (s.phase = "toastHide" => ~toast'.visible /\ ~toast'.peer)
        /\ (s.phase = "toastPost" =>
            /\ (s'.phase = "toastHide" <=> ~s'.live)
            /\ (s'.live /\ toast.visible => toast'.visible = ~s'.asked[1]))
        /\ (s.phase = "toastPost" /\ s'.phase # "toastHide" =>
             /\ (s'.phase = "toastShown" <=> toast.first)
             /\ (s'.phase = "toastFailed" <=> ~toast.visible /\ toast.arms = 0))
        /\ (toast.id = toast'.id =>
            /\ (s.phase # "toastShown" => toast'.arms = toast.arms)
            /\ (s.phase # "toastFailed" => toast'.failures = toast.failures))]_vars
ToastReturns ==
    WF_vars(ToastBusy /\ Next) => (ToastBusy ~> s.phase = "ready")
ToastExpires ==
    WF_vars(ToastBusy /\ Next) =>
        ((ToastProfile /\ s.phase = "toastSync" /\ s.asked[1] \in {"at", "after"})
            ~> (s.phase = "ready" /\ ~toast.active /\ toast.window = 0))
\* No assumption that focus returns or wall time advances. Repeated
\* chargeable attempts must settle even if native operations always fail.
ToastResolves ==
    (WF_vars(ToastBusy /\ Next) /\ []<>(s.phase \in {"toastFailed", "toastShown"})) =>
        ((Timed /\ toast.active /\ toast.arms = 0) ~> (~toast.active \/ toast.arms = 1))
=============================================================================
