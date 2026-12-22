-------------------------- MODULE WheelPasteAcquire --------------------------
EXTENDS Integers, Sequences, FiniteSets

CONSTANTS MaxRequests, MaxChanges, MaxFocusLosses, QueueDepth, ChartSlice
VARIABLES context, paste, jobs, popup, input, violations, offer

pipeline == <<context, paste, jobs, popup, input, violations>>
vars == <<context, paste, jobs, popup, input, violations, offer>>
Pipeline == offer < 0 /\ UNCHANGED offer

Entries == {"strings", "template", "vendor"}
Origin == [index |-> 0, n |-> 0]
First(entry) == IF entry = "template" THEN [Origin EXCEPT !.n = 6] ELSE Origin
Bounds(entry, cursor) ==
    CASE entry = "strings"  -> cursor.index \in 0..2 /\ cursor.n = 0
      [] entry = "vendor"   -> cursor.index \in 0..1 /\ cursor.n = 0
      [] entry = "template" -> cursor.index = 0 /\ cursor.n \in 5..6

EmptyWheel == [epoch |-> 0, entry |-> "strings", cursor |-> Origin]
EmptyPopup == [id |-> 0, phase |-> "closed", native |-> FALSE, digits |-> 0,
               backed |-> FALSE, marked |-> FALSE, checked |-> FALSE,
               acquired |-> FALSE, auto |-> FALSE,
               view |-> 0, area |-> 0]
NoInput == [id |-> 0, focus |-> 0, source |-> "none"]
ReadyForEvent == popup.phase \in {"closed", "hidden", "visible"}
Ids == 1..(MaxRequests + 1)
Status == {"queued", "accepted", "done", "rejected"}
Request == [id : Ids, entry : Entries, cursor : [index : -1..3, n : 0..7],
            epoch : 0..(MaxRequests + 1), view : 0..MaxChanges, area : 0..MaxChanges,
            status : Status, cancelled : BOOLEAN]

Init ==
    /\ \E enabled \in BOOLEAN :
        context = [guide |-> enabled, view |-> 0, area |-> 0, changes |-> 0, focus |-> TRUE,
                  losses |-> 0, focusEpoch |-> 0, focusHandled |-> TRUE, lastEpoch |-> 0, hook |-> 0, ended |-> 0]
    /\ paste = [lastId |-> 0, pending |-> {}, wheel |-> EmptyWheel,
                workerMode |-> 0, purchase |-> FALSE, skipped |-> Origin, hasSkipped |-> FALSE]
    /\ jobs = <<>>
    /\ popup = EmptyPopup
    /\ input = NoInput
    /\ violations = {}
    /\ offer \in (IF ChartSlice THEN {-2, -1} ELSE {-2, -1, 0})

JobIds == {jobs[i].id : i \in DOMAIN jobs}
PendingEpoch(id) == jobs[CHOOSE i \in DOMAIN jobs : jobs[i].id = id].epoch
Current(j) == j.view = context.view /\ j.area = context.area
FreshPopup == popup.view = context.view /\ popup.area = context.area
LiveJob(j) == j.status \in {"queued", "accepted"}
CancelJobs(test(_)) ==
    [i \in DOMAIN jobs |-> IF LiveJob(jobs[i]) /\ test(jobs[i])
                            THEN [jobs[i] EXCEPT !.cancelled = TRUE]
                            ELSE jobs[i]]
ClearPaste ==
    [paste EXCEPT !.pending = {}, !.wheel = EmptyWheel,
                  !.hasSkipped = FALSE, !.skipped = Origin, !.purchase = FALSE]
Room ==
    /\ Len(jobs) < QueueDepth
    /\ paste.lastId < MaxRequests
       \/ (~ChartSlice /\ paste.lastId = MaxRequests /\ context.ended # 0
           /\ paste.wheel.epoch > context.ended /\ paste.workerMode = context.ended)
NewRequest(entry, cursor, epoch) ==
    [id |-> paste.lastId + 1, entry |-> entry, cursor |-> cursor, epoch |-> epoch,
     view |-> context.view, area |-> context.area, status |-> "queued", cancelled |-> FALSE]

\* omni/paste.rs: pick_snapshot clears before request; only a vendor's first request opens a popup.
Pick ==
    /\ Pipeline
    /\ ReadyForEvent /\ context.focus /\ Room /\ paste.lastId < MaxRequests
    /\ (~ChartSlice \/ paste.lastId = 0)
    /\ (offer # -2 \/ paste.lastId < 2)
    /\ \E entry \in (IF offer = -2 THEN {"vendor"}
                   ELSE IF ChartSlice THEN {"strings"} ELSE {"strings", "template"}) :
        \* PasteState::purchase clears first. Err(None) submits no worker job.
        IF entry = "vendor" /\ ~context.guide
        THEN /\ paste' = ClearPaste
             /\ UNCHANGED <<jobs, popup>>
        ELSE LET j == NewRequest(entry, First(entry), 0) IN
             /\ paste' = [ClearPaste EXCEPT !.lastId = j.id, !.pending = {j.id},
                          !.purchase = entry = "vendor"]
             /\ jobs' = Append(jobs, j)
             /\ popup' = [popup EXCEPT !.backed = FALSE]
    /\ UNCHANGED <<context, input, violations>>

BaseCursor ==
    IF paste.hasSkipped THEN paste.skipped
    ELSE IF paste.pending = {} THEN paste.wheel.cursor
    ELSE LET id == CHOOSE id \in paste.pending : \A other \in paste.pending : other <= id
             j == jobs[CHOOSE i \in DOMAIN jobs : jobs[i].id = id]
         IN IF j.epoch = paste.wheel.epoch THEN j.cursor ELSE paste.wheel.cursor
Move(entry, cursor, direction) ==
    IF entry = "template" THEN [cursor EXCEPT !.n = @ - direction]
                          ELSE [cursor EXCEPT !.index = @ + direction]
CanScroll ==
    /\ Pipeline
    /\ ReadyForEvent /\ context.focus
    /\ context.hook # 0 /\ context.hook = paste.wheel.epoch
CanRender(entry, cursor) == entry # "strings" \/ cursor.index # 1

Scroll ==
    /\ CanScroll /\ Room /\ (~ChartSlice \/ paste.wheel.entry # "vendor")
    /\ \E direction \in {-1, 1} :
        LET entry == paste.wheel.entry
            next == Move(entry, BaseCursor, direction)
            epoch == paste.wheel.epoch
            j == NewRequest(entry, next, epoch)
        IN /\ Bounds(entry, next) /\ CanRender(entry, next)
           /\ paste' = [paste EXCEPT !.lastId = j.id, !.pending = @ \cup {j.id},
                         !.workerMode = epoch, !.hasSkipped = FALSE, !.skipped = Origin]
           /\ jobs' = Append(IF paste.workerMode = epoch THEN jobs
                             ELSE CancelJobs(LAMBDA old : old.epoch # 0), j)
           /\ popup' = [popup EXCEPT !.backed = FALSE]
    /\ UNCHANGED <<context, input, violations>>

SkipLongString ==
    /\ Pipeline
    /\ CanScroll
    /\ \E direction \in {-1, 1} :
        LET next == Move(paste.wheel.entry, BaseCursor, direction) IN
            /\ Bounds(paste.wheel.entry, next) /\ ~CanRender(paste.wheel.entry, next)
            /\ paste' = [paste EXCEPT !.hasSkipped = TRUE, !.skipped = next]
    /\ UNCHANGED <<context, jobs, popup, input, violations>>

\* paste.rs: the worker runs State.jobs in FIFO order. A cancelled job yields its result without sending.
WorkerIndex == CHOOSE i \in DOMAIN jobs :
    LiveJob(jobs[i]) /\ \A k \in 1..(i-1) : ~LiveJob(jobs[k])

WorkerAccept ==
    /\ Pipeline
    /\ (\E i \in DOMAIN jobs : LiveJob(jobs[i])) /\ jobs[WorkerIndex].status = "queued"
    /\ ~jobs[WorkerIndex].cancelled /\ context.focus
    /\ (jobs[WorkerIndex].entry # "vendor" \/ jobs[WorkerIndex].area = context.area)
    /\ jobs' = [jobs EXCEPT ![WorkerIndex].status = "accepted"]
    /\ UNCHANGED <<context, paste, popup, input, violations>>

WorkerReject ==
    /\ Pipeline
    /\ (\E i \in DOMAIN jobs : LiveJob(jobs[i])) /\ jobs[WorkerIndex].status \in {"queued", "accepted"}
    /\ jobs' = [jobs EXCEPT ![WorkerIndex].status = "rejected"]
    /\ UNCHANGED <<context, paste, popup, input, violations>>

WorkerSend ==
    /\ Pipeline
    /\ (\E i \in DOMAIN jobs : LiveJob(jobs[i])) /\ jobs[WorkerIndex].status = "accepted"
    /\ context.focus /\ ~jobs[WorkerIndex].cancelled
    /\ jobs' = [jobs EXCEPT ![WorkerIndex].status = "done"]
    /\ violations' = IF jobs[WorkerIndex].cancelled \/ ~context.focus THEN violations \cup {"worker"} ELSE violations
    /\ UNCHANGED <<context, paste, popup, input>>

\* A done outcome still reaches the UI after cancellation if the V-down was sent.
HandleResult ==
    /\ Pipeline
    /\ ReadyForEvent /\ Len(jobs) > 0 /\ jobs[1].status \in {"done", "rejected"}
    /\ LET j == jobs[1]
           matches == j.id \in paste.pending
           stale == ~context.focus \/ j.view # context.view
                    \/ (j.entry = "vendor" /\ j.epoch = 0 /\ ~Current(j))
           done == j.status = "done"
           commits == matches /\ done /\ ~stale /\ j.epoch = paste.wheel.epoch
           epoch == IF commits /\ j.epoch = 0 THEN context.lastEpoch + 1 ELSE j.epoch
           remaining == paste.pending \ {j.id}
       IN /\ jobs' = Tail(jobs)
          /\ paste' = IF matches /\ stale THEN ClearPaste
                       ELSE [paste EXCEPT !.pending = remaining,
                        !.wheel = IF commits THEN [epoch |-> epoch, entry |-> j.entry,
                                                    cursor |-> j.cursor] ELSE @,
                        !.hasSkipped = IF matches /\ ~done /\ remaining = {} THEN FALSE ELSE @,
                        !.skipped = IF matches /\ ~done /\ remaining = {} THEN Origin ELSE @]
          /\ context' = IF commits /\ j.epoch = 0
                        THEN [context EXCEPT !.lastEpoch = epoch, !.hook = epoch] ELSE context
          /\ IF matches /\ ~stale /\ done /\ j.entry = "vendor"
                           /\ j.epoch = 0 /\ remaining = {}
                        THEN \E choice \in (IF ChartSlice THEN {"auto"} ELSE {"manual", "auto", "openFailed"}) :
                            popup' = IF choice = "openFailed" THEN EmptyPopup
                                      ELSE [EmptyPopup EXCEPT !.id = j.id, !.phase = "hidden",
                                            !.auto = choice = "auto", !.checked = choice = "auto",
                                            !.backed = TRUE, !.view = j.view, !.area = j.area]
                        ELSE popup' = popup
          /\ violations' = IF commits /\ (~matches \/ ~done \/ stale \/ j.epoch # paste.wheel.epoch)
                            THEN violations \cup {"result"} ELSE violations
    /\ UNCHANGED input

\* The hook can end its token before the coordinator handles that notification.
HookEnds ==
    /\ Pipeline
    /\ context.hook # 0 /\ context.ended = 0
    /\ context' = [context EXCEPT !.ended = context.hook, !.hook = 0]
    /\ UNCHANGED <<paste, jobs, popup, input, violations>>

\* No wrap within the bound. This is wheel_epoch_ended's half-range ordering.
Ended(active) == active # 0 /\ active <= context.ended
HandleWheelEnd ==
    /\ Pipeline
    /\ ReadyForEvent /\ context.ended # 0
    /\ LET stopWorker == Ended(paste.workerMode)
           stopWheel == Ended(paste.wheel.epoch)
       IN /\ paste' = [paste EXCEPT !.workerMode = IF stopWorker THEN 0 ELSE @,
                        !.wheel = IF stopWheel THEN EmptyWheel ELSE @,
                        !.hasSkipped = IF stopWheel THEN FALSE ELSE @,
                        !.skipped = IF stopWheel THEN Origin ELSE @,
                        !.pending = {id \in @ : ~Ended(PendingEpoch(id))}]
          /\ jobs' = IF stopWorker THEN CancelJobs(LAMBDA j : j.epoch # 0) ELSE jobs
          /\ violations' =
              IF (paste.wheel.epoch > context.ended /\ paste'.wheel # paste.wheel)
                 \/ (paste.workerMode > context.ended /\ paste'.workerMode # paste.workerMode)
                 \/ ~({id \in paste.pending : PendingEpoch(id) = 0
                                                \/ PendingEpoch(id) > context.ended}
                       \subseteq paste'.pending)
              THEN violations \cup {"wheel"} ELSE violations
    /\ context' = [context EXCEPT !.ended = 0]
    /\ UNCHANGED <<popup, input>>

\* View invalidation clears local snapshots. Search reload also cancels the worker.
ChangeView ==
    /\ Pipeline
    /\ ReadyForEvent /\ context.changes < MaxChanges /\ context.losses = 0 /\ paste.lastId # 0
    /\ \E reload \in BOOLEAN :
        /\ context' = [context EXCEPT !.view = IF reload THEN @ ELSE @ + 1, !.changes = @ + 1, !.hook = 0,
                         !.focusEpoch = IF reload THEN @ + 1 ELSE @]
        /\ jobs' = IF reload THEN CancelJobs(LAMBDA j : TRUE) ELSE jobs
    /\ paste' = ClearPaste
    /\ popup' = [popup EXCEPT !.backed = FALSE]
    /\ UNCHANGED <<input, violations>>

ChangeArea ==
    /\ Pipeline
    /\ ReadyForEvent /\ context.changes < MaxChanges /\ context.losses = 0 /\ paste.purchase
    /\ context' = [context EXCEPT !.area = @ + 1, !.changes = @ + 1,
                     !.hook = IF paste.purchase /\ paste.wheel.epoch # 0 THEN 0 ELSE @]
    /\ jobs' = CancelJobs(LAMBDA j : j.entry = "vendor")
    /\ paste' = IF paste.purchase THEN ClearPaste ELSE paste
    /\ popup' = [popup EXCEPT !.backed = FALSE]
    /\ UNCHANGED <<input, violations>>

LoseFocus ==
    /\ Pipeline
    /\ context.focus /\ context.losses < MaxFocusLosses /\ context.changes = 0
    /\ paste.lastId # 0
    /\ context' = [context EXCEPT !.focus = FALSE, !.focusEpoch = @ + 1,
                     !.focusHandled = FALSE, !.hook = 0, !.losses = @ + 1]
    /\ jobs' = CancelJobs(LAMBDA j : TRUE)
    /\ UNCHANGED <<paste, popup, input, violations>>

NoticeFocusLoss ==
    /\ Pipeline
    /\ ReadyForEvent /\ ~context.focusHandled
    /\ context' = [context EXCEPT !.focusHandled = TRUE]
    /\ paste' = ClearPaste
    /\ UNCHANGED <<jobs, popup, input, violations>>

GainFocus ==
    /\ Pipeline
    /\ ~context.focus /\ context.focusHandled /\ ReadyForEvent
    /\ context' = [context EXCEPT !.focus = TRUE]
    /\ UNCHANGED <<paste, jobs, popup, input, violations>>

\* The UI thread runs place/show/confirm straight through. Only the worker, native
\* focus, and the hook's digit sampling can interleave during that call.
PlacePopup ==
    /\ Pipeline
    /\ popup.phase = "hidden" /\ popup.backed /\ context.focus
    /\ \E success \in (IF ChartSlice THEN {TRUE} ELSE BOOLEAN) :
        popup' = IF success THEN [popup EXCEPT !.phase = "placed"] ELSE EmptyPopup
    /\ UNCHANGED <<context, paste, jobs, input, violations>>

GrantDigits ==
    /\ Pipeline
    /\ popup.phase = "nativeShown"
    /\ popup' = [popup EXCEPT !.phase = "presented", !.digits = popup.id]
    /\ UNCHANGED <<context, paste, jobs, input, violations>>

SkipShow ==
    /\ Pipeline
    /\ popup.phase = "placed" /\ ~context.focus
    /\ popup' = [popup EXCEPT !.phase = "hidden"]
    /\ UNCHANGED <<context, paste, jobs, input, violations>>

ShowPopup ==
    /\ Pipeline
    /\ popup.phase = "placed" /\ context.focus
    /\ \E shown \in BOOLEAN :
        popup' = IF shown THEN [popup EXCEPT !.phase = "nativeShown", !.native = TRUE]
                 ELSE [popup EXCEPT !.phase = "hidden"]
    /\ UNCHANGED <<context, paste, jobs, input, violations>>

\* Only a successful native show reaches digit publication and confirmation.
ConfirmPopup ==
    /\ Pipeline
    /\ popup.phase = "presented" /\ context.focus
    /\ \E writable \in (IF ChartSlice \/ ~popup.auto \/ popup.marked THEN {TRUE} ELSE BOOLEAN) :
        LET confirm == popup.backed /\ FreshPopup /\ ~popup.marked IN
        /\ popup' = [popup EXCEPT !.phase = "visible",
                      !.backed = @ /\ writable,
                      !.marked = @ \/ (confirm /\ writable),
                      !.acquired = IF confirm /\ writable /\ popup.auto THEN TRUE ELSE @]
        /\ violations' = IF confirm /\ writable /\ popup.auto
                             /\ (~popup.native \/ ~FreshPopup \/ popup.marked)
                         THEN violations \cup {"purchase"} ELSE violations
    /\ UNCHANGED <<context, paste, jobs, input>>

BeginHide ==
    /\ Pipeline
    /\ (popup.phase = "presented" /\ ~context.focus)
       \/ (popup.phase = "visible" /\ (~context.focus \/ ~popup.backed))
    /\ popup' = [popup EXCEPT !.phase = "hiding", !.digits = 0]
    /\ UNCHANGED <<context, paste, jobs, input, violations>>

FinishHide ==
    /\ Pipeline
    /\ popup.phase = "hiding"
    /\ popup' = IF popup.backed THEN [popup EXCEPT !.phase = "hidden", !.native = FALSE]
                ELSE EmptyPopup
    /\ UNCHANGED <<context, paste, jobs, input, violations>>

CloseHidden ==
    /\ Pipeline
    /\ popup.phase = "hidden" /\ ~popup.backed
    /\ popup' = EmptyPopup
    /\ UNCHANGED <<context, paste, jobs, input, violations>>

RequestClose ==
    /\ Pipeline
    /\ popup.phase = "visible" /\ popup.backed /\ context.focus
    /\ popup' = [popup EXCEPT !.backed = FALSE]
    /\ UNCHANGED <<context, paste, jobs, input, violations>>

QueueAcquireInput ==
    /\ Pipeline
    /\ input = NoInput /\ context.focus
    /\ \/ /\ popup.digits # 0
          /\ input' = [id |-> popup.digits, focus |-> context.focusEpoch, source |-> "digit"]
       \/ /\ popup.phase = "visible" /\ popup.native
          /\ input' = [id |-> popup.id, focus |-> context.focusEpoch, source |-> "click"]
    /\ UNCHANGED <<context, paste, jobs, popup, violations>>

HandleAcquireInput ==
    /\ Pipeline
    /\ ReadyForEvent /\ input # NoInput
    /\ LET accepted == context.focus /\ input.focus = context.focusEpoch
                       /\ popup.backed /\ popup.phase = "visible"
                       /\ input.id = popup.id /\ popup.marked /\ FreshPopup
       IN \E editOk \in (IF accepted THEN BOOLEAN ELSE {FALSE}) :
           /\ popup' = IF editOk THEN [popup EXCEPT !.acquired = ~@, !.checked = ~@] ELSE popup
           /\ violations' = IF editOk /\ (input.id # popup.id \/ input.focus # context.focusEpoch
                                          \/ ~FreshPopup \/ ~popup.marked \/ popup.phase # "visible"
                                          \/ ~context.focus \/ ~popup.backed)
                            THEN violations \cup {"input"} ELSE violations
    /\ input' = NoInput
    /\ UNCHANGED <<context, paste, jobs>>

Done == UNCHANGED vars


\* Two outstanding gems competing for one offer. Excluded gems may
\* inspect the offer without using it, even after it has been reserved.
ReserveOffer ==
    /\ offer \in {0, 1}
    /\ \E excluded \in BOOLEAN :
        LET selectable == excluded \/ offer = 0 IN
        offer' = IF selectable /\ ~excluded THEN offer + 1 ELSE offer
    /\ UNCHANGED pipeline


Next ==
    \/ Pick
    \/ Scroll
    \/ SkipLongString
    \/ WorkerAccept
    \/ WorkerReject
    \/ WorkerSend
    \/ HandleResult
    \/ HookEnds
    \/ HandleWheelEnd
    \/ ChangeView
    \/ ChangeArea
    \/ LoseFocus
    \/ NoticeFocusLoss
    \/ GainFocus
    \/ PlacePopup
    \/ SkipShow
    \/ ShowPopup
    \/ GrantDigits
    \/ ConfirmPopup
    \/ BeginHide
    \/ FinishHide
    \/ CloseHidden
    \/ RequestClose
    \/ QueueAcquireInput
    \/ HandleAcquireInput
    \/ ReserveOffer
    \/ Done

Spec == Init /\ [][Next]_vars

GuideOffBlocksPurchase ==
    ~context.guide =>
        /\ ~paste.purchase /\ paste.wheel.entry # "vendor"
        /\ \A i \in DOMAIN jobs : jobs[i].entry # "vendor"
        /\ popup = EmptyPopup

\* Search stays available in both modes. Enabled vendors can still enqueue.
AllowedPickAvailable ==
    ((offer = -1 \/ (offer = -2 /\ context.guide))
     /\ paste.lastId = 0 /\ context.focus /\ context.losses = 0)
        => ENABLED (Pick /\ paste'.lastId = 1)

NoDigitsWhileHidden == ~popup.native => popup.digits = 0
NoStaleOrHiddenPurchaseCommit == "purchase" \notin violations
NoStaleWheelClobber == "wheel" \notin violations
CursorWithinViewBounds ==
    /\ paste.wheel.epoch # 0 => Bounds(paste.wheel.entry, paste.wheel.cursor)
    /\ paste.wheel.epoch # 0 /\ paste.hasSkipped => Bounds(paste.wheel.entry, paste.skipped)
    /\ \A i \in DOMAIN jobs :
        jobs[i].id \in paste.pending => Bounds(jobs[i].entry, jobs[i].cursor)
PendingHasJob == paste.pending \subseteq JobIds /\ \A i \in DOMAIN jobs : jobs[i] \in Request
OnlyCurrentPasteResult == "result" \notin violations
NoCancelledSend == "worker" \notin violations
OnlyCurrentPopupInput == "input" \notin violations
CheckedMatchesAcquired == (popup.backed /\ popup.marked) => popup.checked = popup.acquired
OfferReservedAtMostOnce == offer # 2

\* Foreground loss and an area change must reach jobs already accepted by the worker.
InvalidJobsAreCancelled ==
    \A i \in DOMAIN jobs :
        (LiveJob(jobs[i]) /\ (~context.focus
            \/ (jobs[i].entry = "vendor" /\ jobs[i].area # context.area)))
        => jobs[i].cancelled

\* Every submitted request gets a fresh ID and retires the prior popup.
RequestsReplacePopup ==
    [][Len(jobs') > Len(jobs) =>
        LET j == jobs'[Len(jobs')] IN
            /\ j.id > paste.lastId /\ j.id = paste'.lastId
            /\ j.id \in paste'.pending
            /\ ~popup'.backed
            /\ IF j.epoch = 0
               THEN /\ paste'.wheel = EmptyWheel
                    /\ paste'.purchase = (j.entry = "vendor")
               ELSE /\ paste'.workerMode = j.epoch
                    /\ ~paste'.hasSkipped /\ paste'.skipped = Origin]_vars

\* Move one modeled page from the last attempted position, even with a result in flight.
ScrollFollowsSelection ==
    [][(Scroll \/ SkipLongString) =>
        LET submitted == Len(jobs') > Len(jobs)
            base == IF paste.hasSkipped THEN paste.skipped
                    ELSE LET pending == {i \in DOMAIN jobs : jobs[i].id \in paste.pending}
                         IN IF pending = {} THEN paste.wheel.cursor
                            ELSE LET last == jobs[CHOOSE i \in pending : \A k \in pending : k <= i]
                                 IN IF last.epoch = paste.wheel.epoch
                                    THEN last.cursor ELSE paste.wheel.cursor
            next == IF submitted THEN jobs'[Len(jobs')].cursor ELSE paste'.skipped
        IN /\ (submitted =>
                  (paste.wheel.epoch # 0 /\ jobs'[Len(jobs')].epoch = paste.wheel.epoch))
           /\ IF paste.wheel.entry = "template"
              THEN next.index = base.index /\ next.n - base.n \in {-1, 1}
              ELSE next.n = base.n /\ next.index - base.index \in {-1, 1}]_vars

\* Oversized text belongs to the skip path, never to a worker request.
QueuedSnapshotsCanRender ==
    \A i \in DOMAIN jobs : CanRender(jobs[i].entry, jobs[i].cursor)

\* A skipped cursor belongs to a wheel and represents an oversized page.
SkipBelongsToWheel ==
    paste.hasSkipped =>
        (paste.wheel.epoch # 0 /\ ~CanRender(paste.wheel.entry, paste.skipped))

\* A result must not install an unrelated snapshot or reuse an unissued epoch.
WheelResultMatchesSnapshot ==
    [][(HandleResult /\ paste'.wheel # paste.wheel /\ paste'.wheel # EmptyWheel) =>
        LET j == jobs[1] IN
            /\ j.id \in paste.pending /\ j.status = "done"
            /\ context.focus /\ j.view = context.view
            /\ (j.entry = "vendor" /\ j.epoch = 0 => j.area = context.area)
            /\ j.epoch = paste.wheel.epoch
            /\ paste'.wheel.entry = j.entry /\ paste'.wheel.cursor = j.cursor
            /\ IF j.epoch = 0
               THEN /\ paste'.wheel.epoch > context.lastEpoch
                    /\ paste'.wheel.epoch = context'.lastEpoch
                    /\ context'.hook = paste'.wheel.epoch
               ELSE paste'.wheel.epoch = j.epoch]_vars

\* A delayed result must not rearm a token the hook already ended.
EndedHookStaysDisarmed ==
    context.ended # 0 => context.hook # context.ended

\* Only a current, delivered initial purchase supplies a new popup and its ID.
PopupMatchesPurchaseResult ==
    [][(HandleResult /\ popup'.backed /\ popup' # popup) =>
        LET j == jobs[1] IN
            /\ j.status = "done" /\ j.entry = "vendor" /\ j.epoch = 0
            /\ j.id \in paste.pending
            /\ \A id \in paste.pending : id <= j.id
            /\ context.focus /\ j.view = context.view /\ j.area = context.area
            /\ popup'.id = j.id]_vars

\* A failed latest request leaves no skipped position to retry.
LatestRejectionClearsSkip ==
    [][HandleResult =>
        LET j == jobs[1] IN
            (j.status = "rejected" /\ j.id \in paste.pending
             /\ (\A id \in paste.pending : id <= j.id))
            => (~paste'.hasSkipped /\ paste'.skipped = Origin)]_vars

\* End only the reported wheel and older snapshots, including their skip state.
WheelEndKeepsOtherSnapshots ==
    [][HandleWheelEnd =>
        /\ IF paste.wheel.epoch \in 1..context.ended
           THEN /\ paste'.wheel = EmptyWheel
                /\ ~paste'.hasSkipped /\ paste'.skipped = Origin
           ELSE /\ paste'.wheel = paste.wheel
                /\ paste'.hasSkipped = paste.hasSkipped /\ paste'.skipped = paste.skipped
        /\ paste'.pending =
            {id \in paste.pending : PendingEpoch(id) \notin 1..context.ended}]_vars

\* A delayed end must neither send ended work nor cancel a newer wheel's jobs.
WheelEndCancelsSelectedJobs ==
    [][HandleWheelEnd =>
        LET stopping == paste.workerMode \in 1..context.ended IN
            /\ paste'.workerMode = (IF stopping THEN 0 ELSE paste.workerMode)
            /\ \A i \in DOMAIN jobs :
                jobs'[i].cancelled =
                    (jobs[i].cancelled \/ (stopping /\ LiveJob(jobs[i]) /\ jobs[i].epoch # 0))]_vars

\* View invalidation and leaving a purchase area retire local snapshots and popup backing.
InvalidationClearsSnapshots ==
    [][(ChangeView \/ ChangeArea) =>
        /\ paste'.pending = {} /\ paste'.wheel = EmptyWheel
        /\ ~paste'.hasSkipped /\ paste'.skipped = Origin
        /\ ~popup'.backed]_vars

\* Reload must cancel submitted work as well as clear the UI's copy.
ReloadCancelsLiveJobs ==
    [][(ChangeView /\ context'.view = context.view) =>
        \A i \in DOMAIN jobs : LiveJob(jobs[i]) => jobs'[i].cancelled]_vars

\* Focus loss invalidates queued digit input.
FocusLossInvalidatesInput ==
    [][LoseFocus => context'.focusEpoch > context.focusEpoch]_vars

\* Do not resume accepting results until the loss handler has cleared pending work.
FocusRecoveryRequiresCleanup ==
    /\ context.focus => context.focusHandled
    /\ (~context.focus /\ context.focusHandled) => paste.pending = {}

\* A failed write must not leave an acquisition without its confirmation.
AutomaticAcquisitionHasConfirmation ==
    (popup.auto /\ popup.acquired) => popup.marked

\* A focus change during native show must not authorize automatic acquisition.
AutomaticAcquisitionRequiresFocus ==
    [][(ConfirmPopup /\ ~popup.acquired /\ popup'.acquired) =>
        /\ context.focus /\ popup.native /\ popup.backed
        /\ popup.view = context.view /\ popup.area = context.area]_vars
=============================================================================
