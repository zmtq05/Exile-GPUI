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
            called |-> FALSE, succeeded |-> FALSE, early |-> FALSE]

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

Next ==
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
=============================================================================
