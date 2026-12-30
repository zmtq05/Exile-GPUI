-------------------------- MODULE WheelPasteAcquire --------------------------
EXTENDS Integers, Sequences, FiniteSets

CONSTANTS MaxRequests, MaxChanges, MaxFocusLosses, QueueDepth, ChartSlice
VARIABLES context, paste, jobs, popup, input, violations, offer, reservation

pipeline == <<context, paste, jobs, popup, input, violations>>
vars == <<context, paste, jobs, popup, input, violations, offer, reservation>>
Pipeline == offer < 0 /\ UNCHANGED <<offer, reservation>>

Entries == {"strings", "template", "vendor"}
Origin == [index |-> 0, n |-> 0]
\* search_strings.rs Entry::first. A template opens on its start value, inside the range.
First(entry) == IF entry = "template" THEN [Origin EXCEPT !.n = 6] ELSE Origin
\* search_strings.rs Entry::far_end: where a wheel turning this way enters the entry.
FarEnd(entry, up) ==
    CASE entry = "strings"  -> [Origin EXCEPT !.index = IF up THEN 2 ELSE 0]
      [] entry = "vendor"   -> [Origin EXCEPT !.index = IF up THEN 1 ELSE 0]
      [] entry = "template" -> [Origin EXCEPT !.n = IF up THEN 5 ELSE 7]
Bounds(entry, cursor) ==
    CASE entry = "strings"  -> cursor.index \in 0..2 /\ cursor.n = 0
      [] entry = "vendor"   -> cursor.index \in 0..1 /\ cursor.n = 0
      [] entry = "template" -> cursor.index = 0 /\ cursor.n \in 5..7

\* list: strings and template are both visible entries of one search list. Otherwise the
\* entry is alone: a universal pick, vendor chunks, or the only visible entry.
EmptyWheel == [epoch |-> 0, entry |-> "strings", cursor |-> Origin, list |-> FALSE]
NoSkip == [entry |-> "strings", cursor |-> Origin]
EmptyPopup == [id |-> 0, phase |-> "closed", native |-> FALSE, digits |-> 0,
               measured |-> FALSE, scroll |-> FALSE,
               front |-> FALSE, backed |-> FALSE, marked |-> FALSE, checked |-> FALSE,
               acquired |-> FALSE, auto |-> FALSE,
               view |-> 0, area |-> 0]
NoInput == [id |-> 0, focus |-> 0, source |-> "none"]
FailedReceipt == popup.phase = "visible" /\ ~popup.marked
ReadyForEvent == popup.phase \in {"closed", "hidden", "visible"} /\ ~FailedReceipt
Ids == 1..(MaxRequests + 1)
Status == {"queued", "accepted", "done", "rejected"}
Request == [id : Ids, entry : Entries, cursor : [index : -1..3, n : 0..8],
            list : BOOLEAN, epoch : 0..(MaxRequests + 1), view : 0..MaxChanges, area : 0..MaxChanges,
            status : Status, cancelled : BOOLEAN, purchase : BOOLEAN, ticketValid : BOOLEAN]

Init ==
    \* guide: enabled and not paused (PasteState::purchase checks both).
    /\ \E enabled \in BOOLEAN, guard \in (IF ChartSlice THEN {"free"} ELSE {"free", "live"}) :
        context = [guide |-> enabled, guard |-> guard, view |-> 0, area |-> 0, changes |-> 0, focus |-> TRUE,
                  losses |-> 0, focusEpoch |-> 0, focusHandled |-> TRUE, lastEpoch |-> 0, hook |-> 0, ended |-> 0]
    /\ paste = [lastId |-> 0, pending |-> {}, wheel |-> EmptyWheel,
                workerMode |-> 0, purchase |-> FALSE, skipped |-> NoSkip, hasSkipped |-> FALSE]
    /\ jobs = <<>>
    /\ popup = EmptyPopup
    /\ input = NoInput
    /\ violations = {}
    \* offer 1: the guide already recorded this reward in SlotState.claimed_rewards.
    /\ offer \in (IF ChartSlice THEN {-2, -1} ELSE {-2, -1, 0, 1})
    /\ \E owner \in IF offer = 1 THEN 1..3 ELSE {0} :
        reservation = [prior |-> owner, gem |-> 0, excluded |-> FALSE, selected |-> FALSE]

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
                  !.hasSkipped = FALSE, !.skipped = NoSkip, !.purchase = FALSE]
Room ==
    /\ (context.guard = "free" \/ paste.lastId = 0)
    /\ Len(jobs) < QueueDepth
    /\ paste.lastId < MaxRequests
       \/ (~ChartSlice /\ paste.lastId = MaxRequests /\ context.ended # 0
           /\ paste.wheel.epoch > context.ended /\ paste.workerMode = context.ended)
NewRequest(at, list, epoch) ==
    [id |-> paste.lastId + 1, entry |-> at.entry, cursor |-> at.cursor, list |-> list, epoch |-> epoch,
     view |-> context.view, area |-> context.area, status |-> "queued", cancelled |-> FALSE,
     purchase |-> IF epoch = 0 THEN at.entry = "vendor" ELSE paste.purchase,
     ticketValid |-> epoch = 0 /\ context.hook = 0]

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
        ELSE \E list \in (IF ChartSlice \/ entry = "vendor" THEN {FALSE} ELSE BOOLEAN) :
             LET j == NewRequest([entry |-> entry, cursor |-> First(entry)], list, 0) IN
             /\ paste' = [ClearPaste EXCEPT !.lastId = j.id, !.pending = {j.id},
                          !.purchase = entry = "vendor"]
             /\ jobs' = Append(jobs, j)
             /\ popup' = [popup EXCEPT !.backed = FALSE]
    /\ UNCHANGED <<context, input, violations>>

BasePosition ==
    LET wheel == [entry |-> paste.wheel.entry, cursor |-> paste.wheel.cursor] IN
    IF paste.hasSkipped THEN paste.skipped
    ELSE IF paste.pending = {} THEN wheel
    ELSE LET id == CHOOSE id \in paste.pending : \A other \in paste.pending : other <= id
             j == jobs[CHOOSE i \in DOMAIN jobs : jobs[i].id = id]
         IN IF j.epoch = paste.wheel.epoch THEN [entry |-> j.entry, cursor |-> j.cursor] ELSE wheel

\* paste.rs WheelSession::step_search. Entry::wheel first. Past its end, next_visible goes
\* round the list, and an entry with no visible neighbour goes round inside itself.
Adjacent(at, up) ==
    IF at.entry = "template"
    THEN [at.cursor EXCEPT !.n = IF up THEN @ + 1 ELSE @ - 1]
    ELSE [at.cursor EXCEPT !.index = IF up THEN @ - 1 ELSE @ + 1]

Step(list, at, up) ==
    LET inside == Adjacent(at, up)
        other == IF at.entry = "strings" THEN "template" ELSE "strings"
    IN IF Bounds(at.entry, inside) THEN [at EXCEPT !.cursor = inside]
       ELSE IF list THEN [entry |-> other, cursor |-> IF up THEN FarEnd(other, up) ELSE First(other)]
       ELSE [at EXCEPT !.cursor = FarEnd(at.entry, up)]
Armed ==
    /\ offer < 0
    /\ ReadyForEvent /\ context.focus
    /\ context.hook # 0 /\ context.hook = paste.wheel.epoch
CanScroll == Pipeline /\ Armed
CanRender(entry, cursor) == entry # "strings" \/ cursor.index # 1

Scroll ==
    /\ CanScroll /\ Room /\ (~ChartSlice \/ paste.wheel.entry # "vendor")
    /\ \E up \in BOOLEAN :
        LET next == Step(paste.wheel.list, BasePosition, up)
            epoch == paste.wheel.epoch
            j == NewRequest(next, paste.wheel.list, epoch)
        IN /\ CanRender(next.entry, next.cursor)
           /\ paste' = [paste EXCEPT !.lastId = j.id, !.pending = @ \cup {j.id},
                         !.workerMode = epoch, !.hasSkipped = FALSE, !.skipped = NoSkip]
           /\ jobs' = Append(IF paste.workerMode = epoch THEN jobs
                             ELSE CancelJobs(LAMBDA old : old.epoch # 0), j)
           /\ popup' = [popup EXCEPT !.backed = FALSE]
    /\ UNCHANGED <<context, input, violations>>

SkipLongString ==
    /\ Pipeline
    /\ CanScroll
    /\ \E up \in BOOLEAN :
        LET next == Step(paste.wheel.list, BasePosition, up) IN
            /\ ~CanRender(next.entry, next.cursor)
            /\ paste' = [paste EXCEPT !.hasSkipped = TRUE, !.skipped = next]
    /\ UNCHANGED <<context, jobs, popup, input, violations>>

\* paste.rs: the worker runs State.jobs in FIFO order. A cancelled job yields its result without sending.
WorkerIndex == CHOOSE i \in DOMAIN jobs :
    LiveJob(jobs[i]) /\ \A k \in 1..(i-1) : ~LiveJob(jobs[k])

WorkerAccept ==
    /\ Pipeline
    /\ (\E i \in DOMAIN jobs : LiveJob(jobs[i])) /\ jobs[WorkerIndex].status = "queued"
    /\ ~jobs[WorkerIndex].cancelled /\ context.focus
    /\ context.guard # "revoked"
    /\ (~jobs[WorkerIndex].purchase \/ jobs[WorkerIndex].area = context.area)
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
    /\ context.guard # "revoked"
    /\ jobs' = [jobs EXCEPT ![WorkerIndex].status = "done"]
    /\ violations' = IF jobs[WorkerIndex].cancelled \/ ~context.focus THEN violations \cup {"worker"} ELSE violations
    /\ UNCHANGED <<context, paste, popup, input>>

InitialDone ==
    /\ Len(jobs) > 0
    /\ LET j == jobs[1] IN
       /\ j.status = "done" /\ j.epoch = 0 /\ j.id \in paste.pending
       /\ context.focus /\ Current(j)

ExpireModeTicket ==
    /\ Pipeline /\ ~ChartSlice /\ context.guard = "free" /\ InitialDone /\ jobs[1].ticketValid
    /\ jobs' = [jobs EXCEPT ![1].ticketValid = FALSE]
    /\ UNCHANGED <<context, paste, popup, input, violations>>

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
                      /\ (j.epoch # 0 \/ j.ticketValid)
           epoch == IF commits /\ j.epoch = 0 THEN context.lastEpoch + 1 ELSE j.epoch
           remaining == paste.pending \ {j.id}
       IN /\ jobs' = Tail(jobs)
          /\ paste' = IF matches /\ stale THEN ClearPaste
                       ELSE [paste EXCEPT !.pending = remaining,
                        !.wheel = IF commits THEN [epoch |-> epoch, entry |-> j.entry,
                                                    cursor |-> j.cursor, list |-> j.list] ELSE @,
                        !.hasSkipped = IF matches /\ ~done /\ remaining = {} THEN FALSE ELSE @,
                        !.skipped = IF matches /\ ~done /\ remaining = {} THEN NoSkip ELSE @]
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
                        !.skipped = IF stopWheel THEN NoSkip ELSE @,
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

\* menu/effects.rs recalls the map: finish_map_info_open cancels search and purchase jobs,
\* then clears the local snapshots and the wheel. The acquire popup stays.
RecallMap ==
    /\ Pipeline
    /\ ReadyForEvent /\ context.focus /\ context.changes < MaxChanges /\ context.losses = 0
    /\ paste.lastId # 0
    /\ context' = [context EXCEPT !.changes = @ + 1, !.hook = 0]
    /\ jobs' = CancelJobs(LAMBDA j : TRUE)
    /\ paste' = ClearPaste
    /\ UNCHANGED <<popup, input, violations>>

\* 가이드 화면 변경과 검색 목록 갱신 모두 검색과 구매를 취소한다. 채팅과 독립 쓰기는 모델 밖이다.
ChangeView ==
    /\ Pipeline
    /\ ReadyForEvent /\ context.changes < MaxChanges /\ context.losses = 0 /\ paste.lastId # 0
    /\ \E reload \in BOOLEAN :
        /\ context' = [context EXCEPT !.view = IF reload THEN @ ELSE @ + 1, !.changes = @ + 1, !.hook = 0,
                         !.focusEpoch = IF reload THEN @ + 1 ELSE @]
        /\ jobs' = CancelJobs(LAMBDA j : TRUE)
    /\ paste' = ClearPaste
    /\ popup' = [popup EXCEPT !.backed = FALSE]
    /\ UNCHANGED <<input, violations>>

ChangeArea ==
    /\ Pipeline
    /\ ReadyForEvent /\ context.changes < MaxChanges /\ context.losses = 0 /\ paste.purchase
    /\ context' = [context EXCEPT !.area = @ + 1, !.changes = @ + 1,
                     !.hook = IF paste.purchase /\ paste.wheel.epoch # 0 THEN 0 ELSE @]
    /\ jobs' = CancelJobs(LAMBDA j : j.purchase \/ context.guard # "free")
    /\ paste' = IF paste.purchase THEN ClearPaste ELSE paste
    /\ popup' = [popup EXCEPT !.backed = FALSE]
    /\ UNCHANGED <<input, violations>>

SearchAreaChanged ==
    /\ Pipeline /\ offer = -1 /\ Len(jobs) = 1 /\ jobs[1].epoch = 0
    /\ ReadyForEvent /\ context.changes < MaxChanges /\ context.losses = 0
    /\ context' = [context EXCEPT !.area = @ + 1, !.changes = @ + 1]
    /\ jobs' = CancelJobs(LAMBDA j : j.purchase \/ context.guard # "free")
    /\ UNCHANGED <<paste, popup, input, violations>>

RevokeTicket ==
    /\ Pipeline /\ context.guard = "live" /\ Len(jobs) = 1
    /\ context' = [context EXCEPT !.guard = "revoked"]
    /\ jobs' = [jobs EXCEPT ![1].ticketValid = FALSE]
    /\ UNCHANGED <<paste, popup, input, violations>>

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
    /\ ~popup.measured
    /\ \E success \in BOOLEAN :
        popup' = IF success THEN [popup EXCEPT !.phase = "placed", !.measured = TRUE]
                 ELSE EmptyPopup
    /\ UNCHANGED <<context, paste, jobs, input, violations>>

PlaceAgain ==
    /\ Pipeline
    /\ popup.phase = "hidden" /\ popup.backed /\ context.focus /\ popup.measured
    /\ popup' = [popup EXCEPT !.phase = "placed"]
    /\ UNCHANGED <<context, paste, jobs, input, violations>>

\* ShownPurchase::present checks the foreground again after the native show. Without it the
\* window is hidden and no digit was ever published.
RecheckFront ==
    /\ Pipeline
    /\ popup.phase = "nativeShown"
    /\ popup' = IF context.focus THEN [popup EXCEPT !.phase = "inFront", !.front = context.focus]
                ELSE [popup EXCEPT !.phase = "hidden", !.native = FALSE]
    /\ UNCHANGED <<context, paste, jobs, input, violations>>

\* UnpublishedPurchase::publish. The foreground is not checked again before popup_shown.
GrantDigits ==
    /\ Pipeline
    /\ popup.phase = "inFront"
    /\ \E clipped \in BOOLEAN :
        popup' = [popup EXCEPT !.phase = "presented", !.digits = popup.id, !.scroll = clipped]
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
        popup' = IF shown THEN [popup EXCEPT !.phase = "nativeShown", !.native = TRUE, !.front = FALSE]
                 ELSE [popup EXCEPT !.phase = "hidden"]
    /\ UNCHANGED <<context, paste, jobs, input, violations>>

\* Only a show that was still in front afterwards reaches digit publication and confirmation.
ConfirmPopup ==
    /\ Pipeline
    /\ popup.phase = "presented"
    /\ \E writable \in (IF ~popup.auto \/ popup.marked THEN {TRUE} ELSE BOOLEAN) :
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
    /\ popup.phase = "visible" /\ (~context.focus \/ ~popup.backed)
    /\ popup' = [popup EXCEPT !.phase = "hiding", !.digits = 0, !.scroll = FALSE]
    /\ UNCHANGED <<context, paste, jobs, input, violations>>

FinishHide ==
    /\ Pipeline
    /\ popup.phase = "hiding"
    /\ popup' = IF popup.backed THEN [popup EXCEPT !.phase = "hidden", !.native = FALSE, !.front = FALSE]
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


\* Two outstanding gems competing for one offer. An excluded gem never reserves it. It may
\* still show an offer that this plan reserved, but not one the guide recorded for another gem.
\* acquire.rs plan() starts its claimed set from the rewards the guide recorded.
ReserveGem(gem, excluded) ==
    /\ offer \in {0, 1} /\ gem \in {1, 2}
    /\ LET selectable == IF excluded THEN reservation.prior \in {0, gem} ELSE offer = 0
       IN /\ offer' = IF selectable /\ ~excluded THEN offer + 1 ELSE offer
          /\ reservation' = [reservation EXCEPT !.gem = gem, !.excluded = excluded,
                                                 !.selected = selectable]
    /\ UNCHANGED pipeline
TryReserve(excluded) == \E gem \in {1, 2} : ReserveGem(gem, excluded)
ReserveOffer == \E excluded \in BOOLEAN : TryReserve(excluded)


ServiceQueue == WorkerAccept \/ WorkerReject \/ WorkerSend \/ HandleResult \/ FinishHide
Next ==
    \/ Pick
    \/ Scroll
    \/ SkipLongString
    \/ ServiceQueue
    \/ ExpireModeTicket
    \/ HookEnds
    \/ HandleWheelEnd
    \/ ChangeView
    \/ RecallMap
    \/ ChangeArea
    \/ SearchAreaChanged
    \/ RevokeTicket
    \/ LoseFocus
    \/ NoticeFocusLoss
    \/ GainFocus
    \/ PlacePopup \/ PlaceAgain
    \/ SkipShow
    \/ ShowPopup
    \/ RecheckFront
    \/ GrantDigits
    \/ ConfirmPopup
    \/ BeginHide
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
    /\ paste.wheel.epoch # 0 /\ paste.hasSkipped => Bounds(paste.skipped.entry, paste.skipped.cursor)
    /\ \A i \in DOMAIN jobs :
        jobs[i].id \in paste.pending => Bounds(jobs[i].entry, jobs[i].cursor)
PendingHasJob == paste.pending \subseteq JobIds /\ \A i \in DOMAIN jobs : jobs[i] \in Request
OnlyCurrentPasteResult == "result" \notin violations
NoCancelledSend == "worker" \notin violations
OnlyCurrentPopupInput == "input" \notin violations
CheckedMatchesAcquired == (popup.backed /\ popup.marked) => popup.checked = popup.acquired
OfferReservedAtMostOnce == offer # 2
OfferAvailableToEligibleGem == offer = 0 => ENABLED (TryReserve(FALSE) /\ offer' = 1)
ExcludedGemPreservesOffer == [][TryReserve(TRUE) => offer' = offer]_vars
PublishedDigitsIdentifyPopup ==
    /\ (popup.digits # 0 <=> popup.phase \in {"presented", "visible"})
    /\ (popup.digits # 0 => popup.digits = popup.id /\ popup.front)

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
                    /\ j.ticketValid = (context.hook = 0)
                    /\ paste'.purchase = (j.entry = "vendor")
               ELSE /\ paste'.workerMode = j.epoch
                    /\ ~paste'.hasSkipped /\ paste'.skipped = NoSkip]_vars

\* The promised page order, written out instead of derived from Step. Turning past the last
\* visible page reaches the first one, and an entry without a visible neighbour goes round alone.
Page(entry, index, n) == [entry |-> entry, cursor |-> [index |-> index, n |-> n]]
S0 == Page("strings", 0, 0)
S1 == Page("strings", 1, 0)
S2 == Page("strings", 2, 0)
T5 == Page("template", 0, 5)
T6 == Page("template", 0, 6)
T7 == Page("template", 0, 7)
Ring(list, entry, up) ==
    CASE entry = "vendor"               -> <<Page("vendor", 0, 0), Page("vendor", 1, 0)>>
      [] entry # "vendor" /\ list /\ up -> <<S2, S1, S0, T5, T6, T7>>
      [] entry # "vendor" /\ list /\ ~up -> <<S0, S1, S2, T6, T5>>
      [] entry = "strings" /\ ~list     -> IF up THEN <<S2, S1, S0>> ELSE <<S0, S1, S2>>
      [] entry = "template" /\ ~list    -> IF up THEN <<T5, T6, T7>> ELSE <<T7, T6, T5>>
\* Entering a template downwards starts at its start value, so T7 is off the downward ring.
NextPage(list, at, up) ==
    IF list /\ ~up /\ at = T7 THEN T6
    ELSE LET ring == Ring(list, at.entry, up)
             i == CHOOSE i \in DOMAIN ring : ring[i] = at
         IN ring[(i % Len(ring)) + 1]

\* The last attempted position, even with a result in flight.
Retained ==
    LET wheel == Page(paste.wheel.entry, paste.wheel.cursor.index, paste.wheel.cursor.n)
        pending == {i \in DOMAIN jobs : jobs[i].id \in paste.pending}
    IN IF paste.hasSkipped THEN paste.skipped
       ELSE IF pending = {} THEN wheel
       ELSE LET last == jobs[CHOOSE i \in pending : \A k \in pending : k <= i]
            IN IF last.epoch = paste.wheel.epoch
               THEN Page(last.entry, last.cursor.index, last.cursor.n) ELSE wheel
Submitted == Len(jobs') > Len(jobs)
Moved ==
    IF Submitted
    THEN LET j == jobs'[Len(jobs')] IN Page(j.entry, j.cursor.index, j.cursor.n)
    ELSE paste'.skipped

\* Move one modeled page from the retained position.
ScrollFollowsSelection ==
    [][(Scroll \/ SkipLongString) =>
        /\ (Submitted =>
               /\ paste.wheel.epoch # 0 /\ jobs'[Len(jobs')].epoch = paste.wheel.epoch
               /\ jobs'[Len(jobs')].list = paste.wheel.list)
        /\ \E up \in BOOLEAN : Moved = NextPage(paste.wheel.list, Retained, up)]_vars

\* An armed wheel never stops at an end: either direction reaches its next page.
TurnsTo(up) == (Scroll \/ SkipLongString) /\ Moved = NextPage(paste.wheel.list, Retained, up)
WheelGoesRound ==
    (Armed /\ Room /\ ~ChartSlice) => (ENABLED TurnsTo(TRUE) /\ ENABLED TurnsTo(FALSE))

\* Oversized text belongs to the skip path, never to a worker request.
QueuedSnapshotsCanRender ==
    \A i \in DOMAIN jobs : CanRender(jobs[i].entry, jobs[i].cursor)

\* A skipped cursor belongs to a wheel and represents an oversized page.
SkipBelongsToWheel ==
    paste.hasSkipped =>
        /\ paste.wheel.epoch # 0 /\ ~CanRender(paste.skipped.entry, paste.skipped.cursor)
        /\ (paste.wheel.list \/ paste.skipped.entry = paste.wheel.entry)

\* A result must not install an unrelated snapshot or reuse an unissued epoch.
WheelResultMatchesSnapshot ==
    [][(HandleResult /\ paste'.wheel # paste.wheel /\ paste'.wheel # EmptyWheel) =>
        LET j == jobs[1] IN
            /\ j.id \in paste.pending /\ j.status = "done"
            /\ context.focus /\ j.view = context.view
            /\ (j.entry = "vendor" /\ j.epoch = 0 => j.area = context.area)
            /\ j.epoch = paste.wheel.epoch
            /\ paste'.wheel.entry = j.entry /\ paste'.wheel.cursor = j.cursor
            /\ paste'.wheel.list = j.list
            /\ IF j.epoch = 0
               THEN /\ paste'.wheel.epoch > context.lastEpoch
                    /\ paste'.wheel.epoch = context'.lastEpoch
                    /\ context'.hook = paste'.wheel.epoch
               ELSE paste'.wheel.epoch = j.epoch]_vars

ModeTicketControlsWheel ==
    [][(InitialDone /\ HandleResult) =>
        /\ jobs[1].id \notin paste'.pending
        /\ IF jobs[1].ticketValid
           THEN paste'.wheel.epoch > context.lastEpoch
           ELSE /\ paste'.wheel = EmptyWheel
                /\ UNCHANGED <<context.hook, context.lastEpoch>>]_vars

PurchasePopupAvailable ==
    (ReadyForEvent /\ InitialDone /\ jobs[1].entry = "vendor") =>
        ENABLED (HandleResult /\ popup'.backed /\ popup'.id = jobs[1].id)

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
            => (~paste'.hasSkipped /\ paste'.skipped = NoSkip)]_vars

\* End only the reported wheel and older snapshots, including their skip state.
WheelEndKeepsOtherSnapshots ==
    [][HandleWheelEnd =>
        /\ IF paste.wheel.epoch \in 1..context.ended
           THEN /\ paste'.wheel = EmptyWheel
                /\ ~paste'.hasSkipped /\ paste'.skipped = NoSkip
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

\* View invalidation, a map recall and leaving a purchase area retire local snapshots.
\* All but the recall retire popup backing too.
InvalidationClearsSnapshots ==
    [][(ChangeView \/ ChangeArea \/ RecallMap) =>
        /\ paste'.pending = {} /\ paste'.wheel = EmptyWheel
        /\ ~paste'.hasSkipped /\ paste'.skipped = NoSkip
        /\ (RecallMap \/ ~popup'.backed)]_vars

\* 화면 변경과 새로고침, 맵 정보 다시 열기가 대기 중이거나 실행 중인 검색과 구매를 취소한다.
ReloadCancelsLiveJobs ==
    [][(ChangeView \/ RecallMap) =>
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

\* A focus change during native show must not authorize automatic acquisition, and the hook
\* must already own the digits, so a press during the edit does not reach the game.
AutomaticAcquisitionRequiresFocus ==
    [][(ConfirmPopup /\ ~popup.acquired /\ popup'.acquired) =>
        /\ popup.front /\ popup.digits = popup.id /\ popup.native /\ popup.backed
        /\ popup.view = context.view /\ popup.area = context.area]_vars
ReservationRespectsOwner ==
    [][offer >= 0 =>
        /\ reservation'.prior = reservation.prior
        /\ IF reservation'.excluded
           THEN (reservation'.selected <=> (reservation.prior = 0 \/ reservation.prior = reservation'.gem))
           ELSE /\ (reservation'.selected <=> offer = 0)
                /\ offer' = 1]_vars
JobsMatchSelection ==
    \A i \in DOMAIN jobs :
        /\ (jobs[i].purchase <=> jobs[i].entry = "vendor")
        /\ (jobs[i].purchase <=> offer = -2)
        /\ (i > 1 => jobs[i - 1].id < jobs[i].id)
AreaChangeCancelsGuardedSearch ==
    [][SearchAreaChanged =>
        jobs'[1].cancelled =
            (jobs[1].cancelled \/ (LiveJob(jobs[1]) /\ context.guard # "free"))]_vars
RevokedTicketCannotSend ==
    [][(context.guard = "revoked" /\ Len(jobs') = 1 /\ Len(jobs) = 1 /\ LiveJob(jobs[1])) =>
        jobs'[1].status # "done"]_vars
RevokedTicketCannotArm ==
    context.guard = "revoked" => context.hook = 0 /\ paste.wheel = EmptyWheel
CaptureCurrentPopup ==
    [][(input = NoInput /\ input' # NoInput) =>
        /\ input'.id = popup.id /\ input'.focus = context.focusEpoch /\ context.focus
        /\ IF input'.source = "digit" THEN popup.digits = popup.id /\ popup.digits # 0
           ELSE input'.source = "click" /\ popup.phase = "visible" /\ popup.native]_vars
EditRequiresVisibleReceipt ==
    [][(input # NoInput /\ input' = NoInput /\ popup'.checked # popup.checked) =>
        /\ popup.phase = "visible" /\ popup.native /\ popup.backed /\ popup.marked
        /\ popup.id = input.id /\ popup.view = context.view /\ popup.area = context.area
        /\ context.focus /\ input.focus = context.focusEpoch
        /\ popup'.acquired # popup.acquired]_vars
QueueProgress == WF_vars(ServiceQueue /\ Next) => (Len(jobs) > 0 ~> jobs = <<>>)

PopupCustody ==
    /\ (popup.native \/ popup.phase = "placed") => popup.measured
    /\ popup.scroll => popup.native /\ popup.digits = popup.id /\ popup.id # 0
    /\ FailedReceipt => popup.auto /\ ~popup.backed /\ ~popup.acquired

ReentryKeepsReceipt ==
    [][(popup.id # 0 /\ popup'.id = popup.id) =>
        /\ (popup.measured => popup'.measured)
        /\ (popup.marked => popup'.marked)
        /\ ((popup.marked /\ popup.phase = "presented") =>
             /\ popup'.acquired = popup.acquired /\ popup'.checked = popup.checked)]_vars

PresentationStep ==
    SkipShow \/ ShowPopup \/ RecheckFront \/ GrantDigits \/ ConfirmPopup
    \/ (BeginHide /\ FailedReceipt) \/ FinishHide
PresentationReturns ==
    WF_vars(PresentationStep /\ Next) =>
        /\ (~ReadyForEvent ~> ReadyForEvent)
        /\ (FailedReceipt ~> (popup = EmptyPopup))
=============================================================================
