---------------------------- MODULE ClipboardTransactions ----------------------------
(***************************************************************************)
(* XB-8: clipboard ownership, conditional restore, and synthetic key       *)
(* delivery in Exile-GPUI (synced in SKILL.md).                            *)
(*                                                                         *)
(* One request per behaviour. scen picks which code path runs:             *)
(*   "paste" : paste.rs perform()      (search / purchase paste)           *)
(*   "copy"  : paste.rs perform_copy() (Ctrl+C to the game, poll, restore) *)
(*   "chat"  : perform_chat() after publish, through queue cancellation    *)
(*   "rune"  : long-lived left Ctrl, including release retry              *)
(*   "text"  : delayed cut and queued paste / Enter                      *)
(*   "field", "pob": public writes with independent sequence histories   *)
(* Game scenarios see the successful public publish at the lock boundary; *)
(* the separate public scenarios check which attempts may reach it.       *)
(* Other actors include another process (ExtWrite), PoB (PobWrite),       *)
(* the game answering our Ctrl+C (GameWrite), loss of game foreground      *)
(* (LoseForeground), anything that stops the request (RequestCancel), and  *)
(* a Request::Write behind this request (ClickWrite, QueueWrite, WriteSave, *)
(* WritePublish).                                                          *)
(*                                                                         *)
(* Every action that touches the clipboard under Clipboard::open() is one  *)
(* TLA+ step, because the OS clipboard lock excludes other writers.        *)
(***************************************************************************)
EXTENDS Naturals, FiniteSets, Sequences

CONSTANTS
    Scenarios,               \* subset of {"paste", "copy", "text", "field", "pob", "rune", "chat"} explored from Init
    ExtWrites,               \* budget of writes by other processes
    PobWrites,               \* budget of public PoB writes during a game request
    QueuedWrites,            \* budget of PasteWorker::write requests queued behind this one
    TextEdits,               \* budget of user edits in the text-input scenario
    PermanentReleaseFailure, \* TRUE: SendInput key-up can fail on every retry
    ForeignOwnerlessItems    \* TRUE: another process may write PoE item text with no owner window

VARIABLES
    chat,        \* chat_steps and perform_chat after publish
    scen,        \* one of Scenarios
    phase,       \* worker phase of the one request
    clip,        \* who wrote the current clipboard content
    clipKind,    \* "owned": GetClipboardOwner is a window; "ownerless": NULL owner;
                 \* "ownerlessItem": NULL owner and Kakao item text (header + `--------`)
                 \* "restorer": the owner is the window that restore_saved wrote from
    clipId,      \* ExileGpuiClipboardWriteIdentity write number on the content (0 = none)
    seq,         \* GetClipboardSequenceNumber
    snap,        \* what Saved::capture_between would republish
    snapSeq,     \* sequence captured with the snapshot (saved_seq / seq0)
    pubSeq,      \* paste: finish_write result; copy: seq0, later the read sequence
    observed,    \* copy: observed_seq from polling
    ourWrite,    \* global OUR_WRITE
    ourSeq,      \* global OUR_SEQUENCE
    fg,          \* game owns foreground
    cancel,      \* the request's cancel AtomicBool
    pc,          \* index into the 4 key steps
    held,        \* keys this run pressed and has not released (run_steps `held`)
    keyDowns,    \* payload key (V or C) downs delivered to the game
    sendFail,    \* "none" | "stopped" | "blocked": why run_steps stopped
    finalRelease,\* run_steps is_final_release
    sendRun,     \* SendRun result
    outcome,     \* PasteOutcome kind reported to the UI
    extLeft, pobLeft,
    extFresh,    \* ghost: current content is a foreign write made after our snapshot
    clobbered,   \* ghost: one of our writes destroyed such a foreign write
    gameArmed,   \* copy: the game received C down and may still write
    wPhase,      \* "none" | "clicked" | "queued" | "saved" | "done": the queued Request::Write
    wSeq,        \* its seq: the number seen on request, moved only by advance_writes
    wLeft,
    wFresh,      \* ghost: current content is a foreign write made after that request
    wSnapFresh,  \* ghost: snap holds such a foreign write
    tiRev, tiFocus, tiWatching, tiJob, tiRevAtStart, tiResult, tiEditsLeft, tiBlurLeft,
    public,      \* public copy requests, tracked sequence pairs and result
    runeCtrl, ctrlCount, tiQueue, tiNotify,
    tiStale      \* ghost: a clipboard result was applied to a changed input

clipVars == <<clip, clipKind, clipId, seq, ourWrite, ourSeq, extLeft, pobLeft, extFresh, clobbered>>
sendVars == <<ctrlCount, pc, held, keyDowns, sendFail, finalRelease, sendRun>>
wVars    == <<wPhase, wSeq, wLeft, wFresh, wSnapFresh>>
txVars   == <<snap, snapSeq, pubSeq, observed, gameArmed>>
textVars == <<tiQueue, tiNotify, tiRev, tiFocus, tiWatching, tiJob, tiRevAtStart, tiResult, tiEditsLeft, tiBlurLeft, tiStale>>
tiVars   == <<public, runeCtrl, textVars>>
vars == <<chat, scen, phase, fg, cancel, outcome, clipVars, sendVars, txVars, wVars, tiVars>>

Contents == {"orig", "ours", "ext", "pob", "game", "empty", "partial", "field", "write"}
OurId == 1
WriteId == 3

\* paste_steps / copy_steps reduced to the payload chord: Ctrl down, V|C down, V|C up, Ctrl up.
Steps == <<[k |-> "Ctrl", up |-> FALSE], [k |-> "Key", up |-> FALSE],
           [k |-> "Key", up |-> TRUE],   [k |-> "Ctrl", up |-> TRUE]>>

-----------------------------------------------------------------------------
Public == scen \in {"field", "pob"}
NoReport == [kind |-> "none", reason |-> "none", warning |-> FALSE, lockBusy |-> FALSE]
ChatInit == [step |-> 1, enters |-> 0, stop |-> "none", waited |-> FALSE,
             retries |-> 0, restore |-> "none", cancelled |-> {},
             sameGame |-> TRUE, elevation |-> FALSE, late |-> "absent",
             viewChanged |-> FALSE, lostFocus |-> FALSE]
Init ==
    /\ chat = ChatInit
    /\ scen \in Scenarios
    /\ phase = "idle"
    /\ clip = "orig" /\ clipKind = "owned" /\ clipId = 0 /\ seq \in (IF Public THEN {0, 1} ELSE {1})
    /\ snap = "orig" /\ snapSeq = 0 /\ pubSeq = 0 /\ observed = 0
    /\ ourWrite = 0 /\ ourSeq = 0
    /\ fg = TRUE /\ cancel = FALSE
    /\ pc = 1 /\ held = {} /\ keyDowns = 0 /\ sendFail = "none"
    /\ finalRelease = FALSE /\ sendRun = "none"
    /\ outcome = NoReport
    /\ runeCtrl = FALSE /\ ctrlCount \in (IF scen = "rune" THEN {0,1} ELSE {0})
    /\ tiQueue = <<>> /\ tiNotify = [change |-> "none", notified |-> FALSE, bumped |-> TRUE, composing |-> FALSE]
    /\ public = [expected |-> 1, target |-> 0, history |-> <<>>, left |-> 0,
                 published |-> 0, result |-> "none", success |-> FALSE]
    /\ extLeft = IF scen = "text" THEN 0 ELSE ExtWrites
    /\ pobLeft = IF scen = "text" THEN 0 ELSE PobWrites
    /\ extFresh = FALSE /\ clobbered = FALSE /\ gameArmed = FALSE
    /\ wPhase = "none" /\ wSeq = 0 /\ wFresh = FALSE /\ wSnapFresh = FALSE
    /\ wLeft = IF scen = "text" THEN 0 ELSE QueuedWrites
    /\ tiRev = 0 /\ tiFocus = TRUE /\ tiWatching = FALSE /\ tiJob = "none"
    /\ tiRevAtStart = 0 /\ tiResult = "none"
    /\ tiEditsLeft = IF scen = "text" THEN TextEdits ELSE 0
    /\ tiBlurLeft = IF scen = "text" THEN 1 ELSE 0
    /\ tiStale = FALSE

Game == scen \in {"paste", "copy"}
GameLive == Game /\ (phase # "done" \/ wPhase \notin {"none", "done"})

\* One of our own clipboard writes (publish, rollback, restore). It destroys
\* whatever is current, so the ghost records whether that was a fresh foreign write.
OurWriteGhost ==
    /\ clobbered' = (clobbered \/ extFresh)
    /\ extFresh' = FALSE

\* State::advance_writes: a queued write follows only the numbers the worker itself changed.
AdvanceWrites(from, to) ==
    wSeq' = IF wPhase = "queued" /\ wSeq \in from THEN to ELSE wSeq

-----------------------------------------------------------------------------
(* Other actors *)

\* Another process writes the clipboard.
ExtWrite ==
    /\ GameLive /\ extLeft > 0
    /\ extLeft' = extLeft - 1
    /\ clip' = "ext" /\ clipId' = 0 /\ seq' = seq + 1
    /\ clipKind' \in (IF ForeignOwnerlessItems THEN {"owned", "ownerless", "ownerlessItem"}
                                            ELSE {"owned", "ownerless"})
    /\ extFresh' = (phase # "idle") /\ wFresh' = (wPhase # "none")
    /\ UNCHANGED <<scen, phase, fg, cancel, outcome, ourWrite, ourSeq, pobLeft, clobbered>>
    /\ UNCHANGED <<wPhase, wSeq, wLeft, wSnapFresh>>
    /\ UNCHANGED sendVars /\ UNCHANGED txVars /\ UNCHANGED tiVars

\* Public CF_UNICODETEXT has no private marker and leaves OUR_WRITE / OUR_SEQUENCE alone.
PobWrite ==
    /\ GameLive /\ pobLeft > 0
    /\ pobLeft' = pobLeft - 1
    /\ clip' = "pob" /\ clipKind' = "owned" /\ clipId' = 0 /\ seq' = seq + 1
    /\ UNCHANGED <<ourWrite, ourSeq>>
    /\ extFresh' = (phase # "idle") /\ wFresh' = (wPhase # "none")
    /\ UNCHANGED <<scen, phase, fg, cancel, outcome, extLeft, clobbered>>
    /\ UNCHANGED <<wPhase, wSeq, wLeft, wSnapFresh>>
    /\ UNCHANGED sendVars /\ UNCHANGED txVars /\ UNCHANGED tiVars

\* The game answers a delivered Ctrl+C by writing the clipboard (or never does).
\* Kakao PoE1 writes item text with no owner window (GetClipboardOwner == NULL).
GameWrite ==
    /\ GameLive /\ scen = "copy" /\ gameArmed
    /\ gameArmed' = FALSE
    /\ clip' = "game" /\ clipId' = 0 /\ seq' = seq + 1
    /\ clipKind' \in {"owned", "ownerlessItem"}
    /\ extFresh' = FALSE /\ wFresh' = FALSE
    /\ UNCHANGED <<scen, phase, fg, cancel, outcome, ourWrite, ourSeq, extLeft, pobLeft, clobbered>>
    /\ UNCHANGED <<wPhase, wSeq, wLeft, wSnapFresh>>
    /\ UNCHANGED sendVars /\ UNCHANGED <<snap, snapSeq, pubSeq, observed>> /\ UNCHANGED tiVars

\* The OS foreground changes before the app handles that event and cancels the request.
LoseForeground ==
    /\ Game /\ fg /\ phase # "done"
    /\ fg' = FALSE
    /\ UNCHANGED <<scen, phase, cancel, outcome>> /\ UNCHANGED clipVars /\ UNCHANGED wVars
    /\ UNCHANGED sendVars /\ UNCHANGED txVars /\ UNCHANGED tiVars

\* set_foreground(false), cancel_view_requests, sync_purchase_area, or a wheel end sets the
\* flag. The game may still be in front. A `current` guard that turns false (submit_omni) or
\* a modifier held at a key press (run_steps) has the same effect. 독립 쓰기는 취소하지 않는다.
RequestCancel ==
    /\ Game /\ ~cancel /\ phase # "done"
    /\ cancel' = TRUE
    /\ UNCHANGED <<scen, phase, fg, outcome>> /\ UNCHANGED clipVars /\ UNCHANGED wVars
    /\ UNCHANGED sendVars /\ UNCHANGED txVars /\ UNCHANGED tiVars

\* A copy button reads sequence() at the click and sends it in an event (map_info.rs, map_tracker.rs).
ClickWrite ==
    /\ Game /\ wLeft > 0 /\ phase # "done"
    /\ wLeft' = wLeft - 1 /\ wPhase' = "clicked" /\ wSeq' = seq
    /\ wFresh' = FALSE /\ wSnapFresh' = FALSE
    /\ UNCHANGED <<scen, phase, fg, cancel, outcome>> /\ UNCHANGED clipVars
    /\ UNCHANGED sendVars /\ UNCHANGED txVars /\ UNCHANGED tiVars

\* PasteWorker::write puts the request in the FIFO with the number from the click. Until then
\* advance_writes does not see it, so a change by the worker makes it skip.
QueueWrite ==
    /\ wPhase = "clicked" /\ wPhase' = "queued"
    /\ UNCHANGED <<wSeq, wLeft, wFresh, wSnapFresh>>
    /\ UNCHANGED <<scen, phase, fg, cancel, outcome>> /\ UNCHANGED clipVars
    /\ UNCHANGED sendVars /\ UNCHANGED txVars /\ UNCHANGED tiVars

-----------------------------------------------------------------------------
(* Shared start: publish()/perform_copy() up to save_with_sequence *)

Report(o, reason, warning, lockBusy) ==
    /\ phase' = "done"
    /\ outcome' = [kind |-> o, reason |-> reason, warning |-> warning, lockBusy |-> lockBusy]
Finish(o) == Report(o, "none", FALSE, FALSE)

\* process samples cancel after publish returns. A loss already reported by Failed
\* needs a separate PostSendWarning only when cancellation masks that failure.
PublishError(lost) ==
    /\ phase' = "publishError"
    /\ outcome' = [NoReport EXCEPT !.reason = IF lost THEN "lost" ELSE "safe"]

ClassifyPublish ==
    /\ phase = "publishError"
    /\ Report(IF cancel THEN "Cancelled" ELSE "Failed", outcome.reason,
              cancel /\ outcome.reason = "lost", FALSE)
    /\ UNCHANGED <<scen, fg, cancel, clipVars, sendVars, txVars, wVars, tiVars>>

CancelOutcome == IF scen = "paste" THEN "Cancelled" ELSE "CopyCancelled"
FailOutcome   == IF scen = "paste" THEN "Failed" ELSE "CopyFailed"
\* process() reads the cancel flag once perform_copy returns, and it wins over every copy result.
CopyResult(o) == IF cancel THEN "CopyCancelled" ELSE o
FinishCopy(o) == Finish(CopyResult(o))

\* Saved::capture_between keeps public PoB text. Private input has no formats.
\* Reading delay-rendered content moves the number inside the same open section. Only a write
\* already waiting can notice, so the step is left out otherwise.
Capture ==
    \E late \in (IF wPhase = "queued" /\ clip \in {"orig", "ext"} THEN {0, 1} ELSE {0}) : seq' = seq + late

Save ==
    /\ Game /\ phase = "idle"
    /\ \/ /\ \/ cancel /\ Finish(CancelOutcome)
             \/ ~cancel /\ Finish(IF scen = "paste" THEN "ModifiersHeld" ELSE "CopyFailed")
             \/ ~cancel /\ Finish(FailOutcome)
          /\ UNCHANGED <<snap, snapSeq>> /\ UNCHANGED clipVars /\ UNCHANGED wVars
       \/ /\ ~cancel /\ phase' = "saved" /\ UNCHANGED outcome
          /\ Capture
          /\ snap' \in (IF clip = "orig" THEN {"orig", "empty"} ELSE {clip})
          /\ snapSeq' = seq'
          /\ AdvanceWrites({seq}, seq')
          /\ wSnapFresh' = wFresh
          /\ UNCHANGED <<wPhase, wLeft, wFresh>>
          /\ UNCHANGED <<clip, clipKind, clipId, ourWrite, ourSeq, extLeft, pobLeft, extFresh, clobbered>>
    /\ UNCHANGED <<scen, fg, cancel>>
    /\ UNCHANGED sendVars /\ UNCHANGED <<pubSeq, observed, gameArmed>> /\ UNCHANGED tiVars

-----------------------------------------------------------------------------
(* Paste: set_private_text_if_sequence -> replace / roll_back, one lock *)

Publish ==
    /\ scen = "paste" /\ phase = "saved"
    /\ IF cancel \/ ~fg \/ seq # snapSeq
       THEN Finish("Cancelled") /\ UNCHANGED clipVars /\ UNCHANGED wFresh
       ELSE \/ \* replace(): empty + four formats published; OUR_SEQUENCE=0, OUR_WRITE=write
               /\ clip' = "ours" /\ clipKind' = "owned" /\ clipId' = OurId /\ seq' = seq + 1
               /\ ourWrite' = OurId /\ ourSeq' = 0
               /\ OurWriteGhost /\ wFresh' = FALSE /\ phase' = "closing"
               /\ UNCHANGED <<outcome, extLeft, pobLeft>>
            \/ \* EmptyClipboard failed: ClipboardError::Write, clipboard untouched
               PublishError(FALSE) /\ UNCHANGED clipVars /\ UNCHANGED wFresh
            \/ \* RolledBack, Cleared (private snapshot) or MutatedNotRestored
               /\ \E restored \in BOOLEAN :
                    /\ clip' = (IF restored THEN snap ELSE "empty")
                    /\ wFresh' = (restored /\ wSnapFresh)
                    /\ PublishError(~restored \/ snap = "empty")
               /\ clipKind' = "owned" /\ clipId' = 0 /\ seq' = seq + 1
               /\ OurWriteGhost /\ UNCHANGED <<ourWrite, ourSeq, extLeft, pobLeft>>
    /\ UNCHANGED <<wPhase, wSeq, wLeft, wSnapFresh>>
    /\ UNCHANGED <<scen, fg, cancel>> /\ UNCHANGED sendVars /\ UNCHANGED txVars /\ UNCHANGED tiVars

\* Clipboard::finish_write: CloseClipboard, relock, owner + handle unchanged,
\* then OUR_SEQUENCE = sequence(). Foreign writes can land in the close/relock gap.
FinishWrite ==
    /\ scen = "paste" /\ phase = "closing"
    /\ \/ /\ clip = "ours"
          /\ pubSeq' = seq /\ ourSeq' = seq /\ phase' = "sending"
          /\ AdvanceWrites({snapSeq}, seq)
          /\ UNCHANGED outcome
       \/ \* owner changed, or the relock stayed busy through RECOVERY_DELAYS_MS: PublishedWrite
          /\ PublishError(TRUE) /\ UNCHANGED <<pubSeq, ourSeq, wSeq>>
    /\ UNCHANGED <<wPhase, wLeft, wFresh, wSnapFresh>>
    /\ UNCHANGED <<scen, fg, cancel, clip, clipKind, clipId, seq, ourWrite, extLeft, pobLeft, extFresh, clobbered>>
    /\ UNCHANGED sendVars /\ UNCHANGED <<snap, snapSeq, observed, gameArmed>> /\ UNCHANGED tiVars

-----------------------------------------------------------------------------
(* Copy: perform_copy gate before send_copy *)

CopyGate ==
    /\ scen = "copy" /\ phase = "saved"
    /\ IF cancel \/ ~fg \/ seq # snapSeq
       THEN Finish("CopyCancelled") /\ UNCHANGED pubSeq
       ELSE phase' = "sending" /\ pubSeq' = snapSeq /\ UNCHANGED outcome
    /\ UNCHANGED <<scen, fg, cancel>> /\ UNCHANGED clipVars /\ UNCHANGED wVars
    /\ UNCHANGED sendVars /\ UNCHANGED <<snap, snapSeq, observed, gameArmed>> /\ UNCHANGED tiVars

-----------------------------------------------------------------------------
(* send.rs run_steps: one SendInput per key step *)

\* still_ok in Win32Backend::send / send_copy: game foreground and the sequence unchanged.
StillOk == fg /\ seq = pubSeq

\* HeldKey::new reserves left Ctrl before SendInput. Once inside send,
\* a late cancellation cannot prevent this particular down.
ReserveCtrl ==
    /\ Game /\ phase = "sending" /\ pc = 1 /\ ~cancel /\ StillOk
    /\ phase' = "pressing" /\ ctrlCount' = ctrlCount + 1
    /\ UNCHANGED <<scen, fg, cancel, outcome, clipVars, wVars, txVars, tiVars,
                   pc, held, keyDowns, sendFail, finalRelease, sendRun>>

SendStep ==
    /\ Game /\ phase \in {"sending", "pressing"} /\ pc <= 4
    /\ LET s == Steps[pc] IN
       IF phase # "pressing" /\ cancel
       THEN phase' = "releasing" /\ UNCHANGED <<cancel, pc, held, keyDowns, sendFail, finalRelease, gameArmed>>
       ELSE IF phase # "pressing" /\ ~s.up /\ ~StillOk
       THEN \* still_ok failed: cancel.store(true) and release what is held
            /\ cancel' = TRUE /\ phase' = "releasing"
            /\ UNCHANGED <<pc, held, keyDowns, sendFail, finalRelease, gameArmed>>
       ELSE /\ (pc # 1 \/ phase = "pressing")
            /\ \/ \* SendInput accepted the key
                  /\ held' = IF s.up THEN held \ {s.k} ELSE held \cup {s.k}
                  /\ keyDowns' = keyDowns + (IF ~s.up /\ s.k = "Key" THEN 1 ELSE 0)
                  /\ gameArmed' = (gameArmed \/ (scen = "copy" /\ ~s.up /\ s.k = "Key"))
                  /\ pc' = pc + 1 /\ phase' = "sending"
                  /\ UNCHANGED <<cancel, sendFail, finalRelease>>
               \/ \E kind \in {"stopped", "blocked"} :
                  /\ sendFail' = kind /\ phase' = "releasing"
                  /\ finalRelease' = (pc = 4 /\ s.up /\ held = {s.k})
                  /\ UNCHANGED <<cancel, pc, held, keyDowns, gameArmed>>
    /\ ctrlCount' = IF pc = 4 /\ pc' = 5 THEN ctrlCount - 1 ELSE ctrlCount
    /\ UNCHANGED <<scen, fg, outcome, sendRun>> /\ UNCHANGED clipVars /\ UNCHANGED wVars
    /\ UNCHANGED <<snap, snapSeq, pubSeq, observed>> /\ UNCHANGED tiVars

\* What the caller does once run_paste / run_copy returns.
AfterSend ==
    IF scen = "paste" THEN phase' = "restoring" /\ UNCHANGED outcome
    ELSE IF keyDowns > 0 THEN phase' = "polling" /\ UNCHANGED outcome   \* run_copy: C down sent
    ELSE Finish("CopyCancelled")

\* All steps sent. Steps are balanced, so `held` is empty here.
SendDone ==
    /\ Game /\ phase = "sending" /\ pc = 5
    /\ sendRun' = "Done" /\ AfterSend
    /\ UNCHANGED <<scen, fg, cancel>> /\ UNCHANGED clipVars /\ UNCHANGED wVars
    /\ UNCHANGED <<ctrlCount, pc, held, keyDowns, sendFail, finalRelease>> /\ UNCHANGED txVars /\ UNCHANGED tiVars

\* release_held: key-up for every held key in reverse order, RELEASE_RETRIES extra rounds.
Release ==
    /\ Game /\ phase = "releasing"
    /\ \/ /\ held' = {}
          \* A release retry can itself report a blocked input. A recovered
          \* final key-up still counts as a successful send.
          /\ sendRun' \in IF finalRelease THEN {"Done"}
                         ELSE IF sendFail = "blocked" THEN {"Blocked"}
                         ELSE IF held = {} THEN {"Stopped"} ELSE {"Stopped", "Blocked"}
       \/ /\ PermanentReleaseFailure /\ held # {} /\ UNCHANGED held
          /\ sendRun' = IF sendFail = "blocked" THEN "Blocked" ELSE "Stopped"
    /\ ctrlCount' = IF "Ctrl" \in held \/ (pc = 1 /\ sendFail # "none")
                    THEN ctrlCount - 1 ELSE ctrlCount
    /\ AfterSend
    /\ UNCHANGED <<scen, fg, cancel>> /\ UNCHANGED clipVars /\ UNCHANGED wVars
    \* run_steps has returned. Discard its locals, retaining the actual
    \* held keys, ownership count, delivery count and return value.
    /\ pc' = 5 /\ sendFail' = "none" /\ finalRelease' = FALSE
    /\ UNCHANGED keyDowns /\ UNCHANGED txVars /\ UNCHANGED tiVars

-----------------------------------------------------------------------------
(* Paste: sleep 120ms, retry_restore(restore_if_unchanged), report *)

\* perform(): delivered wins over Blocked and over cancel.
PasteResult ==
    IF keyDowns > 0 THEN "Done"
    ELSE IF sendRun = "Blocked" THEN "InputBlocked"
    ELSE IF cancel THEN "Cancelled"
    ELSE "Failed"

\* restore_when_current + is_current_text: sequence, OUR_SEQUENCE, identity, text.
PasteRestoreGuard ==
    /\ seq = pubSeq
    /\ ourSeq # 0 /\ seq = ourSeq
    /\ ourWrite # 0 /\ clipId = ourWrite
    /\ clip = "ours"

\* restore_prepared runs under one lock. Represent a public snapshot by
\* three prepared slots, including a final text format. No '?' in the loop.
Attempt(batch, i, failed) ==
    [tried |-> batch.tried \cup {i}, error |-> batch.error \/ i \in failed]

Prepared(failed) ==
    LET start == [tried |-> {}, error |-> FALSE]
        first == Attempt(start, 1, failed)
        second == Attempt(first, 2, failed)
    IN Attempt(second, 3, failed)

RestoreOutcome(error, lockBusy) ==
    LET results == IF scen = "paste" THEN {PasteResult}
                   ELSE {CopyResult(o) : o \in {"Copied", "CopyFailed"}}
        interrupted == scen = "paste" /\ keyDowns > 0 /\ sendRun # "Done"
    IN \E result \in results :
        Report(result, IF error THEN "restore" ELSE "sent", error \/ interrupted, lockBusy)

RestoreReport(error) == RestoreOutcome(error, FALSE)

RestoreSaved ==
    /\ clipId' = 0 /\ seq' = seq + 1 /\ OurWriteGhost
    /\ UNCHANGED <<ourWrite, ourSeq, extLeft, pobLeft>>
    /\ \/ /\ clip' = snap /\ clipKind' = "restorer" /\ wFresh' = wSnapFresh
          /\ phase' = "reclosing" /\ UNCHANGED outcome
       \/ /\ snap # "empty"
          /\ clip' = "partial" /\ clipKind' = "owned" /\ wFresh' = wSnapFresh
          /\ RestoreReport(Prepared({1}).error)

NotRestored == UNCHANGED clipVars /\ UNCHANGED wFresh

PasteRestore ==
    /\ scen = "paste" /\ phase = "restoring"
    /\ \/ NotRestored /\ RestoreOutcome(TRUE, TRUE)
       \/ PasteRestoreGuard /\ RestoreSaved
       \/ ~PasteRestoreGuard /\ NotRestored /\ RestoreReport(FALSE)
    /\ UNCHANGED <<wPhase, wSeq, wLeft, wSnapFresh>>
    /\ UNCHANGED <<scen, fg, cancel>> /\ UNCHANGED sendVars /\ UNCHANGED txVars /\ UNCHANGED tiVars

\* finish_restore after the relock, then retry_restore's advance_writes. A foreign write in the
\* close/relock gap changes the owner, so the restore reports no number (Restored(None)).
FinishRestore ==
    /\ Game /\ phase = "reclosing"
    /\ \/ /\ clipKind = "restorer"
          /\ AdvanceWrites(IF scen = "paste" THEN {pubSeq} ELSE {snapSeq, pubSeq}, seq)
       \/ UNCHANGED wSeq
    \* Copied, or CopyFailed (CopyReject::Unreadable) when the game's own content gave no text.
    /\ RestoreReport(FALSE)
    /\ UNCHANGED <<wPhase, wLeft, wFresh, wSnapFresh>>
    /\ UNCHANGED <<scen, fg, cancel>> /\ UNCHANGED clipVars
    /\ UNCHANGED sendVars /\ UNCHANGED txVars /\ UNCHANGED tiVars

-----------------------------------------------------------------------------
(* Copy: poll observed_seq, read_text_with_sequence, restore_if_sequence *)

CopyPoll ==
    /\ scen = "copy" /\ phase = "polling"
    /\ \/ seq # pubSeq /\ observed' = seq /\ phase' = "reading" /\ UNCHANGED outcome
       \/ seq = pubSeq /\ FinishCopy("CopyEmpty") /\ UNCHANGED observed   \* deadline
    /\ UNCHANGED <<scen, fg, cancel>> /\ UNCHANGED clipVars /\ UNCHANGED wVars
    /\ UNCHANGED sendVars /\ UNCHANGED <<snap, snapSeq, pubSeq, gameArmed>> /\ UNCHANGED tiVars

\* Under one lock: sequence still observed_seq, and the owner is the game pid, or there is
\* no owner while the game is foreground. Ownerless text that is not Kakao item text is read
\* but left alone (CopyReject::OwnerlessNotItem). Returns sequence().
\* Only "game" content is owned by the game pid; "ext" content that is "owned" belongs to
\* another process, and our own writes are owned by our window.
CopyAccepts ==
    \/ clip = "game" /\ clipKind = "owned"
    \/ clipKind = "ownerlessItem" /\ fg

CopyRead ==
    /\ scen = "copy" /\ phase = "reading"
    /\ \/ /\ seq = observed /\ CopyAccepts
          \* A delayed rendering can advance the sequence under the same lock.
          \* Only a pending independent write can observe the difference.
          /\ seq' \in (IF wPhase \in {"clicked", "queued"} /\ wSeq = observed
                      THEN {seq, seq + 1} ELSE {seq})
          /\ pubSeq' = seq' /\ phase' = "restoring" /\ UNCHANGED <<outcome, observed>>
       \/ \* lock busy, or the sequence moved again: wait and read the new sequence
          \* (CopyReject::Busy once the deadline passes)
          /\ seq # observed
          /\ \/ observed' = seq /\ UNCHANGED <<phase, outcome>>
             \/ FinishCopy("CopyFailed") /\ UNCHANGED observed
          /\ UNCHANGED <<pubSeq, seq>>
       \/ \* not accepted (Owner, OwnerlessBackground, OwnerlessNotItem), or the lock stayed
          \* busy to the deadline (Busy), or the read failed (Unreadable): nothing is restored
          /\ seq = observed
          /\ FinishCopy("CopyFailed") /\ UNCHANGED <<pubSeq, observed, seq>>
    /\ UNCHANGED <<scen, fg, cancel, clip, clipKind, clipId, ourWrite, ourSeq,
                   extLeft, pobLeft, extFresh, clobbered>> /\ UNCHANGED wVars
    /\ UNCHANGED sendVars /\ UNCHANGED <<snap, snapSeq, gameArmed>> /\ UNCHANGED tiVars

CopyRestore ==
    /\ scen = "copy" /\ phase = "restoring"
    /\ \/ NotRestored /\ RestoreOutcome(TRUE, TRUE)   \* lock busy: warned, not restored
       \/ seq = pubSeq /\ RestoreSaved
       \/ seq # pubSeq /\ NotRestored /\ RestoreReport(FALSE)   \* Restore::Skipped
    /\ UNCHANGED <<wPhase, wSeq, wLeft, wSnapFresh>>
    /\ UNCHANGED <<scen, fg, cancel>> /\ UNCHANGED sendVars /\ UNCHANGED txVars /\ UNCHANGED tiVars

-----------------------------------------------------------------------------
(* Queued Request::Write: perform_write once the request ahead of it is done *)

WriteFrame ==
    /\ UNCHANGED <<scen, phase, fg, cancel, outcome, wLeft, wSnapFresh>>
    /\ UNCHANGED sendVars /\ UNCHANGED txVars /\ UNCHANGED tiVars

WriteSave ==
    /\ phase = "done" /\ wPhase = "queued"
    /\ \/ \* capture failed, or the number moved since the request: WriteSkipped
          /\ wPhase' = "done" /\ UNCHANGED seq /\ UNCHANGED wSeq
       \/ /\ seq = wSeq
          /\ Capture /\ wPhase' = "saved" /\ wSeq' = seq'
    /\ UNCHANGED <<clip, clipKind, clipId, ourWrite, ourSeq, extLeft, pobLeft, extFresh, clobbered, wFresh>>
    /\ WriteFrame

\* set_private_text_if_sequence. A write that fails after emptying destroys the same content.
WritePublish ==
    /\ wPhase = "saved" /\ wPhase' = "done" /\ UNCHANGED wSeq
    /\ IF seq = wSeq
       THEN /\ clip' = "write" /\ clipKind' = "owned" /\ clipId' = WriteId /\ seq' = seq + 1
            /\ ourWrite' = WriteId /\ ourSeq' = seq + 1
            /\ clobbered' = (clobbered \/ wFresh) /\ extFresh' = FALSE /\ wFresh' = FALSE
            /\ UNCHANGED <<extLeft, pobLeft>>
       ELSE UNCHANGED clipVars /\ UNCHANGED wFresh
    /\ WriteFrame

-----------------------------------------------------------------------------
(* Public copy: TextInputClipboard FIFO vs PobCopies::run last_write. *)
\* Overlapping requests see the same starting sequence. For PoB the
\* successor was submitted after the first ticket's second latest check.
PublicFrame == Public /\ UNCHANGED <<scen, fg, cancel, outcome, sendVars, txVars, wVars, textVars, runeCtrl,
                           clipKind, clipId, ourWrite, ourSeq, pobLeft, extFresh>>

PublicStart ==
    /\ PublicFrame
    /\ phase = "idle" /\ phase' = "checking"
    /\ \E expected \in {0, seq} :
        public' = [public EXCEPT !.expected = expected, !.left = IF scen = "field" THEN 3 ELSE 2]
    /\ UNCHANGED <<clip, seq, extLeft, clobbered>>

PublicInterfere ==
    /\ PublicFrame
    /\ phase \in {"checking", "writing", "confirming"} /\ extLeft > 0
    /\ extLeft' = extLeft - 1 /\ seq' = seq + 1 /\ clip' = "ext"
    /\ UNCHANGED <<phase, public, clobbered>>

Follow(n, pair) == IF pair[1] = n THEN pair[2] ELSE n
FieldTarget(n, h) ==
    CASE Len(h) = 0 -> n
      [] Len(h) = 1 -> Follow(n, h[1])
      [] OTHER -> Follow(Follow(n, h[1]), h[2])

PublicCheck ==
    /\ PublicFrame
    /\ phase = "checking"
    /\ LET n == public.expected
           h == public.history
           matches == n # 0 /\ (n = seq \/ h = <<<<n, seq>>>>)
       IN \/ /\ scen = "pob" /\ ~matches
             /\ phase' = "done" /\ public' = [public EXCEPT !.result = "skip", !.success = FALSE]
          \/ /\ (scen = "field" \/ matches)
             /\ phase' = "writing"
             /\ public' = [public EXCEPT !.target = IF scen = "field" THEN FieldTarget(n, h) ELSE seq]
          \/ /\ scen = "pob" /\ phase' = "done" \* superseded before either check
             /\ public' = [public EXCEPT !.result = "superseded", !.success = FALSE]
    /\ UNCHANGED <<clip, seq, extLeft, clobbered>>

PublicPublish ==
    /\ PublicFrame
    /\ phase = "writing" /\ UNCHANGED extLeft
    /\ IF public.target # 0 /\ public.target = seq
       THEN /\ clobbered' = (clobbered \/ clip = "ext")
            /\ seq' = seq + 1
            /\ \/ /\ clip' = scen /\ phase' = "confirming"
                  /\ public' = [public EXCEPT !.published = seq', !.result = "pending", !.success = FALSE]
               \/ /\ clip' = "empty" /\ phase' = "done" \* publish failed after EmptyClipboard
                  /\ public' = [public EXCEPT !.result = "error", !.success = FALSE]
       ELSE /\ phase' = "done" /\ UNCHANGED <<clip, seq, clobbered>>
            /\ public' = [public EXCEPT !.result = "skip", !.success = FALSE]

PublicError ==
    /\ PublicFrame
    /\ phase = "writing" /\ phase' = "done"
    /\ public' = [public EXCEPT !.result = "error", !.success = FALSE]
    /\ UNCHANGED <<clip, seq, extLeft, clobbered>>

PublicConfirm ==
    /\ PublicFrame
    /\ phase = "confirming"
    /\ \E known \in BOOLEAN :
        /\ known => seq = public.published
        /\ LET pair == <<public.target, seq>>
               history == IF known THEN IF scen = "field" THEN Append(public.history, pair) ELSE <<pair>>
                          ELSE IF scen = "field" THEN public.history ELSE <<>>
           IN public' = [public EXCEPT !.result = IF known THEN "known" ELSE "unknown",
                         !.success = TRUE, !.history = history, !.left = @ - 1]
    /\ phase' = IF public.left = 1 THEN "done" ELSE "checking"
    /\ UNCHANGED <<clip, seq, extLeft, clobbered>>

-----------------------------------------------------------------------------
(* TextInput: delayed cut / paste applied only on the same revision *)
TiFrame == UNCHANGED <<public, runeCtrl, scen, phase, fg, cancel, outcome>> /\ UNCHANGED clipVars
           /\ UNCHANGED sendVars /\ UNCHANGED txVars /\ UNCHANGED wVars

\* One accepted cut (after checking the joined line) or paste, with focus and revision tracked.
TiStart ==
    /\ scen = "text" /\ tiJob = "none" /\ tiFocus
    /\ tiJob' \in {"cut", "paste"}
    /\ tiQueue' \in (IF tiJob' = "cut" THEN {<<>>}
                    ELSE {<<>>, <<"submit">>, <<"newline">>, <<"read">>,
                          <<"submit", "read", "submit">>, <<"newline", "read", "newline">>,
                          <<"submit", "submit">>, <<"submit", "submit", "read">>,
                          <<"newline", "newline", "read">>})
    /\ UNCHANGED tiNotify
    /\ tiWatching' = TRUE /\ tiRevAtStart' = tiRev /\ tiResult' = "pending"
    /\ UNCHANGED <<tiRev, tiFocus, tiEditsLeft, tiBlurLeft, tiStale>> /\ TiFrame

\* Both paths invalidate pending work. Only content calls cx.notify().
TiUserEdit ==
    /\ scen = "text" /\ tiFocus /\ tiEditsLeft > 0
    /\ \E change \in {"selection", "content"}, composing \in BOOLEAN :
        /\ composing => change = "content" /\ tiJob \in {"cut", "paste", "deferred"}
        /\ tiRev' = tiRev + 1
        /\ tiNotify' = [change |-> change, notified |-> change = "content",
                        bumped |-> tiRev' # tiRev, composing |-> composing]
    /\ tiEditsLeft' = tiEditsLeft - 1 /\ tiQueue' = (IF tiJob = "deferred" THEN tiQueue ELSE <<>>)
    /\ UNCHANGED <<tiFocus, tiWatching, tiJob, tiRevAtStart, tiResult, tiBlurLeft, tiStale>> /\ TiFrame

\* on_blur / window deactivation bump the revision once watch_clipboard_focus ran.
TiBlur ==
    /\ scen = "text" /\ tiFocus /\ tiBlurLeft > 0
    /\ tiBlurLeft' = tiBlurLeft - 1 /\ tiFocus' = FALSE
    /\ tiQueue' = (IF tiJob = "deferred" THEN tiQueue ELSE <<>>) /\ UNCHANGED tiNotify
    /\ tiRev' = IF tiWatching THEN tiRev + 1 ELSE tiRev
    /\ UNCHANGED <<tiWatching, tiJob, tiRevAtStart, tiResult, tiEditsLeft, tiStale>> /\ TiFrame

TiRefocus ==
    /\ scen = "text" /\ ~tiFocus
    /\ tiFocus' = TRUE
    /\ UNCHANGED <<tiQueue, tiNotify, tiRev, tiWatching, tiJob, tiRevAtStart, tiResult, tiEditsLeft, tiBlurLeft, tiStale>> /\ TiFrame

TiWorker ==
    /\ scen = "text" /\ tiResult = "pending" /\ tiJob \in {"cut", "paste"}
    /\ tiResult' \in (IF tiJob = "cut" THEN {"known", "unknown", "skip"} ELSE {"insert", "empty", "fail"})
    /\ UNCHANGED <<tiQueue, tiNotify, tiRev, tiFocus, tiWatching, tiJob, tiRevAtStart, tiEditsLeft, tiBlurLeft, tiStale>> /\ TiFrame

CanApplyEdit(same, focused, composing) == same /\ focused /\ ~composing
ClipboardEditIsCurrent == CanApplyEdit(tiRev = tiRevAtStart, tiFocus, tiNotify.composing)

\* finish_paste + continue_paste inside one GPUI update. A successful
\* Submit yields to the subscriber before await_paste captures a new revision.
TiApply ==
    /\ scen = "text" /\ tiJob \in {"cut", "paste"} /\ tiResult # "pending"
    /\ LET current == ClipboardEditIsCurrent
           written == tiResult \in {"known", "unknown"}
           inserted == tiResult = "insert"
           enter == IF tiQueue = <<>> THEN "none" ELSE Head(tiQueue)
           tail == IF enter \in {"submit", "newline"} THEN Tail(tiQueue) ELSE tiQueue
           submit == enter = "submit" /\ inserted /\ current
           newline == enter = "newline" /\ inserted /\ current
           twice == tail # <<>> /\ Head(tail) \in {"submit", "newline"}
           rest == IF twice /\ ~submit THEN Tail(tail) ELSE tail
           more == current /\ rest # <<>>
           applied == current /\ (written \/ inserted)
       IN /\ tiRev' = tiRev + (IF applied THEN 1 ELSE 0) + (IF newline THEN IF twice THEN 2 ELSE 1 ELSE 0)
          /\ tiQueue' = IF ~more THEN <<>> ELSE IF submit THEN rest ELSE Tail(rest)
          /\ tiJob' = IF more THEN IF submit THEN "deferred" ELSE "paste"
                      ELSE IF applied THEN "applied" ELSE "dropped"
          /\ tiRevAtStart' = IF tiJob' = "paste" THEN tiRev' ELSE tiRevAtStart
          /\ tiStale' = (tiStale \/ (applied /\ (tiRev # tiRevAtStart \/ ~tiFocus \/ tiNotify.composing))
                         \/ ((newline \/ submit) /\ ~inserted)
                         \/ (current /\ enter = "submit" /\ inserted /\ ~submit)
                         \/ (current /\ tiJob = "cut" /\ (applied # (tiResult \in {"known","unknown"})))
                         \/ (more /\ enter = "submit" /\ inserted /\ tiJob' # "deferred")
                         \/ (more /\ ~submit /\ tiRevAtStart' # tiRev'))
          /\ tiResult' = IF tiJob' = "paste" THEN "pending" ELSE tiResult
    /\ UNCHANGED <<tiNotify, tiFocus, tiWatching, tiEditsLeft, tiBlurLeft>> /\ TiFrame

TiResume ==
    /\ scen = "text" /\ tiJob = "deferred"
    /\ \E composing \in BOOLEAN, cleared \in BOOLEAN :
        /\ tiRev' = tiRev + (IF cleared THEN 1 ELSE 0)
        /\ tiJob' = IF ~tiFocus \/ composing \/ tiNotify.composing THEN "dropped"
                    ELSE IF Head(tiQueue) = "read" THEN "paste"
                    ELSE IF Len(tiQueue) = 1 THEN "applied" ELSE "deferred"
        /\ tiRevAtStart' = tiRev'
        /\ tiStale' = (tiStale \/ (tiJob' = "paste" /\
                        (~tiFocus \/ composing \/ tiNotify.composing \/ tiRevAtStart' # tiRev')))
    /\ tiResult' = IF tiJob' = "paste" THEN "pending" ELSE tiResult
    /\ tiQueue' = IF tiJob' = "dropped" THEN <<>> ELSE Tail(tiQueue)
    /\ UNCHANGED <<tiNotify, tiFocus, tiWatching, tiEditsLeft, tiBlurLeft>> /\ TiFrame

-----------------------------------------------------------------------------
\* hold_lcontrol_with / release_lcontrol_with. A separate HeldKey may
\* already own Ctrl. Sample its count without changing it during this run.
RuneFrame ==
    /\ scen = "rune"
    /\ UNCHANGED <<scen, fg, cancel, outcome, clipVars, sendVars, txVars, wVars, public, textVars>>

RuneReserve ==
    /\ RuneFrame /\ phase = "idle"
    /\ runeCtrl' = TRUE /\ phase' = "holding"

RunePress ==
    /\ RuneFrame /\ phase = "holding"
    /\ \/ phase' = "held" /\ UNCHANGED runeCtrl
       \/ phase' = "done" /\ runeCtrl' = FALSE

RuneRelease ==
    /\ RuneFrame /\ phase \in {"held", "retry"}
    /\ \E taken, sent \in BOOLEAN :
        IF taken \/ sent THEN phase' = "done" /\ runeCtrl' = FALSE
        ELSE phase' = "retry" /\ UNCHANGED runeCtrl

Done ==
    /\ ((phase = "done" /\ ~GameLive) \/ (scen = "text" /\ tiJob \in {"applied", "dropped"}))
    /\ UNCHANGED vars

-----------------------------------------------------------------------------
(* perform_chat after a successful private publish. A second chat, a search
 * and (in the full config) a Write already wait behind this request. *)
ChatGames == {"nextChat", "search"}
ChatQueue == ChatGames \cup (IF QueuedWrites > 0 THEN {"write"} ELSE {})
ChatKeys == <<"Enter", "Enter", "wait", "Ctrl", "A", "A", "V", "V", "Ctrl", "Enter", "Enter">>
ChatDowns == {1, 4, 5, 7, 10}
ChatBegin ==
    /\ phase = "idle" /\ phase' = "sending"
    /\ snapSeq' = seq /\ seq' = seq + 1 /\ pubSeq' = seq' /\ ourSeq' = seq'
    /\ clip' = "ours" /\ clipId' = OurId /\ ourWrite' = OurId
    /\ UNCHANGED <<fg, cancel, outcome, chat, sendVars, snap, observed, gameArmed,
                   clipKind, extLeft, pobLeft, extFresh, clobbered>>

ChatExternal ==
    /\ phase \notin {"idle", "done"} /\ extLeft > 0
    /\ extLeft' = extLeft - 1 /\ clip' = "ext" /\ clipId' = 0
    /\ clipKind' = "owned" /\ seq' = seq + 1 /\ extFresh' = TRUE
    /\ UNCHANGED <<phase, fg, cancel, outcome, chat, sendVars, txVars,
                   ourWrite, ourSeq, pobLeft, clobbered>>

\* View changes cancel queued searches but leave chat and writes alone.
ChatViewChanged ==
    /\ phase \notin {"idle", "done"} /\ ~chat.viewChanged
    /\ chat' = [chat EXCEPT !.viewChanged = TRUE, !.cancelled = @ \cup {"search"}]
    /\ UNCHANGED <<phase, fg, cancel, outcome, sendVars, clipVars, txVars>>

ChatFocusBack ==
    /\ phase \notin {"idle", "done"} /\ ~fg
    /\ fg' = TRUE
    /\ UNCHANGED <<phase, chat, cancel, outcome, sendVars, clipVars, txVars>>

ChatFocusLost ==
    /\ phase \notin {"idle", "done"} /\ fg /\ ~chat.lostFocus
    /\ fg' = FALSE /\ cancel' = TRUE /\ chat' = [chat EXCEPT !.lostFocus = TRUE,
                                       !.cancelled = ChatGames,
                                       !.late = IF @ = "active" THEN "cancelled" ELSE @]
    /\ UNCHANGED <<phase, outcome, sendVars, clipVars, txVars>>

\* The wait can be cancelled. Only downs check the current sequence and
\* modifiers. One Key is held at a time besides Ctrl (Enter, A or V).
ChatStep ==
    /\ phase = "sending" /\ chat.step <= Len(ChatKeys)
    /\ LET i == chat.step
           down == i \in ChatDowns
           key == IF ChatKeys[i] = "Ctrl" THEN "Ctrl" ELSE "Key"
           choices == IF cancel \/ (down /\ ~StillOk) THEN {"cancel"}
                      ELSE IF i = 3 THEN {"ok"}
                      ELSE {"ok", "stopped", "blocked"} \cup (IF down THEN {"cancel"} ELSE {})
       IN \E result \in choices:
            /\ cancel' = (cancel \/ result = "cancel")
            /\ IF result = "ok"
               THEN /\ chat' = [chat EXCEPT !.step = i + 1, !.enters = @ +
                             (IF down /\ ChatKeys[i] = "Enter" THEN 1 ELSE 0)]
                    /\ keyDowns' = keyDowns + (IF down /\ ChatKeys[i] = "V" THEN 1 ELSE 0)
                    /\ held' = IF i = 3 THEN held ELSE IF down THEN held \cup {key} ELSE held \ {key}
                    /\ phase' = IF i = Len(ChatKeys) THEN "chatSettle" ELSE "sending"
                    /\ sendRun' = IF i = Len(ChatKeys) THEN "Done" ELSE sendRun
               ELSE /\ chat' = [chat EXCEPT !.stop = result] /\ phase' = "releasing"
                    /\ UNCHANGED <<held, keyDowns, sendRun>>
    /\ ctrlCount' = IF "Ctrl" \in held' THEN 1 ELSE 0
    /\ UNCHANGED <<pc, sendFail, finalRelease, fg, outcome, clipVars, txVars>>

\* A failed final Enter-up recovers to Done when release_held succeeds.
\* Cancellation before that same up is Stopped, even after cleanup.
ChatRelease ==
    /\ phase = "releasing"
    /\ \/ /\ held' = {}
          /\ sendRun' \in IF chat.step = 11 /\ chat.stop # "cancel" THEN {"Done"}
                          ELSE IF chat.stop = "blocked" THEN {"Blocked"}
                          ELSE IF held = {} THEN {"Stopped"} ELSE {"Stopped", "Blocked"}
       \/ /\ PermanentReleaseFailure /\ held # {} /\ UNCHANGED held
          /\ sendRun' = IF chat.stop = "blocked" THEN "Blocked" ELSE "Stopped"
    /\ ctrlCount' = 0
    /\ phase' = IF keyDowns = 1 THEN "chatSettle" ELSE "restoring"
    /\ UNCHANGED <<chat, pc, sendFail, finalRelease, fg, cancel, keyDowns, outcome, clipVars, txVars>>

AfterChat == IF chat.enters = 1 THEN "chatAbort" ELSE "chatReport"
ChatSettle ==
    /\ phase = "chatSettle" /\ phase' = AfterChat
    /\ chat' = [chat EXCEPT !.waited = TRUE]
    /\ UNCHANGED <<fg, cancel, outcome, sendVars, clipVars, txVars>>

\* retry_restore retries Open three times. A later foreign write may
\* invalidate the guard on any attempt. Partial publication is terminal.
ChatRestore ==
    /\ phase = "restoring"
    /\ \E result \in IF PasteRestoreGuard THEN {"busy", "restored", "partial"} ELSE {"busy", "skip"}:
        /\ LET retry == result = "busy" /\ chat.retries < 3
           IN /\ chat' = IF retry THEN [chat EXCEPT !.retries = @ + 1]
                         ELSE [chat EXCEPT !.restore = result]
              /\ phase' = IF retry THEN "restoring" ELSE AfterChat
        /\ IF result \in {"restored", "partial"}
           THEN /\ clip' = IF result = "restored" THEN snap ELSE "partial"
                /\ clipKind' = IF result = "restored" THEN "restorer" ELSE "owned"
                /\ clipId' = 0 /\ seq' = seq + 1 /\ OurWriteGhost
                /\ UNCHANGED <<ourWrite, ourSeq, extLeft, pobLeft>>
           ELSE UNCHANGED clipVars
    /\ UNCHANGED <<fg, cancel, outcome, sendVars, txVars>>

\* State::cancel scans only the jobs already in the deque. A later
\* submission under the same lock gets its own cancellation token.
ChatAbort ==
    /\ phase = "chatAbort" /\ phase' = "chatReport" /\ cancel' = TRUE
    /\ chat' = [chat EXCEPT !.cancelled = ChatQueue \ {"write"}]
    /\ UNCHANGED <<fg, sendVars, outcome, clipVars, txVars>>

ChatReenter ==
    /\ phase = "chatReport" /\ chat.enters = 1 /\ fg /\ chat.late = "absent"
    /\ chat' = [chat EXCEPT !.late = "active"]
    /\ UNCHANGED <<phase, cancel, fg, sendVars, outcome, clipVars, txVars>>

ChatReport ==
    /\ phase = "chatReport"
    /\ \E same \in BOOLEAN:
       LET stranded == chat.enters = 1
           blocked == sendRun = "Blocked"
           lost == chat.restore \in {"busy", "partial"}
           kind == CASE chat.enters = 2 -> "Sent"
                     [] stranded -> "Stranded"
                     [] blocked -> IF same THEN "InputBlocked" ELSE "Cancelled"
                     [] cancel -> "Cancelled"
                     [] OTHER -> "ChatFailed"
       IN /\ Report(kind, IF lost THEN "restore" ELSE "chat",
                    lost \/ (kind = "Sent" /\ sendRun # "Done"), chat.restore = "busy")
          /\ chat' = [chat EXCEPT !.sameGame = same,
                !.elevation = blocked /\ same /\ kind \in {"Stranded", "InputBlocked"}]
          /\ UNCHANGED cancel
    /\ UNCHANGED <<fg, sendVars, clipVars, txVars>>

ChatNext ==
    /\ UNCHANGED <<scen, wVars, tiVars>>
    /\ \/ ChatBegin \/ ChatExternal \/ ChatFocusLost \/ ChatFocusBack \/ ChatViewChanged \/ ChatStep
       \/ ChatRelease \/ ChatSettle \/ ChatRestore \/ ChatAbort \/ ChatReenter \/ ChatReport \/ Done

ChatProgressSafe ==
    scen = "chat" =>
        /\ chat.step \in 1..12 /\ chat.retries \in 0..3
        /\ chat.enters = (IF chat.step = 1 THEN 0 ELSE IF chat.step <= 10 THEN 1 ELSE 2)
        /\ keyDowns = (IF chat.step > 7 THEN 1 ELSE 0)
        /\ (phase \in {"sending", "releasing"} =>
               /\ ("Key" \in held) = (chat.step \in {2, 6, 8, 11})
               /\ ("Ctrl" \in held) = (chat.step \in 5..9))
        /\ (phase = "restoring" => keyDowns = 0)
        /\ (chat.late # "absent" => chat.enters = 1)
        /\ (chat.late = "active" => fg)
        /\ (chat.late = "cancelled" => chat.lostFocus)
        /\ (~fg => chat.lostFocus)
        /\ (chat.lostFocus => cancel /\ chat.cancelled = ChatGames)
        /\ (chat.viewChanged => "search" \in chat.cancelled)
        /\ (phase \in {"chatAbort", "chatReport", "done"} =>
              /\ held = {} /\ chat.waited = (keyDowns = 1)
              /\ (chat.restore # "none") = (keyDowns = 0)
              /\ (chat.restore = "busy" => chat.retries = 3)
              /\ (chat.step = 11 /\ chat.stop # "cancel" => sendRun = "Done"))
        /\ (phase = "done" =>
              /\ (outcome.kind = "Stranded") = (chat.enters = 1)
              /\ (outcome.kind = "Sent") = (chat.enters = 2)
              /\ chat.cancelled = (IF chat.enters = 1 \/ chat.lostFocus THEN ChatGames
                                   ELSE IF chat.viewChanged THEN {"search"} ELSE {})
              /\ (chat.enters = 1 => cancel)
              /\ chat.elevation = (sendRun = "Blocked" /\ chat.sameGame /\ chat.enters < 2)
              /\ (chat.enters = 0 /\ sendRun = "Blocked" =>
                    outcome.kind = (IF chat.sameGame THEN "InputBlocked" ELSE "Cancelled"))
              /\ (chat.enters = 0 /\ sendRun # "Blocked" =>
                    outcome.kind = (IF cancel THEN "Cancelled" ELSE "ChatFailed"))
              /\ outcome.warning = (chat.restore \in {"partial", "busy"} \/
                                    (chat.enters = 2 /\ sendRun # "Done")))

ChatRestoreOrder ==
    [][scen = "chat" =>
        /\ (phase = "restoring" /\ seq' # seq /\ clip' # "ext" => PasteRestoreGuard /\ keyDowns = 0)
        /\ (chat'.retries # chat.retries =>
             phase = "restoring" /\ phase' = "restoring" /\ UNCHANGED clipVars)
        /\ (chat'.waited # chat.waited => phase = "chatSettle" /\ keyDowns = 1)
        /\ (phase = "chatAbort" /\ phase' = "chatReport" =>
                cancel' /\ chat'.cancelled = ChatGames)
        /\ (phase = "sending" /\ chat'.step > chat.step =>
                ~cancel /\ (chat.step \in ChatDowns => StillOk))
        /\ (phase = "chatReport" => chat'.step = chat.step)]_vars

ChatCancellation ==
    [][scen = "chat" =>
        /\ (chat.viewChanged # chat'.viewChanged =>
               /\ UNCHANGED <<phase, fg, cancel, held, chat.step, chat.late>>
               /\ chat'.cancelled = chat.cancelled \cup {"search"})
        /\ (~fg /\ fg' => cancel' /\ UNCHANGED <<chat.cancelled, chat.late>>)
        /\ (chat.late = "absent" /\ chat'.late # "absent" =>
              fg /\ chat'.late = "active" /\ cancel')
        /\ (chat.late = "active" /\ ~fg' => chat'.late = "cancelled")
        /\ (chat.late = "cancelled" => chat'.late = "cancelled") ]_vars

OtherNext ==
    \/ ExtWrite \/ PobWrite \/ GameWrite \/ LoseForeground \/ RequestCancel
    \/ Save \/ Publish \/ ClassifyPublish \/ FinishWrite \/ CopyGate
    \/ ReserveCtrl \/ SendStep \/ SendDone \/ Release
    \/ PasteRestore \/ CopyPoll \/ CopyRead \/ CopyRestore \/ FinishRestore
    \/ ClickWrite \/ QueueWrite \/ WriteSave \/ WritePublish

    \/ TiStart \/ TiUserEdit \/ TiBlur \/ TiRefocus \/ TiWorker \/ TiApply \/ TiResume
    \/ PublicStart \/ PublicCheck \/ PublicPublish \/ PublicError \/ PublicConfirm \/ PublicInterfere
    \/ RuneReserve \/ RunePress \/ RuneRelease \/ Done

Next == IF scen = "chat" THEN ChatNext ELSE UNCHANGED chat /\ OtherNext

ChatReturns ==
    WF_vars(scen = "chat" /\ Next) =>
        /\ ((scen = "chat" /\ phase \in {"sending", "releasing"})
              ~> (phase \in {"restoring", "chatSettle"}))
        /\ ((scen = "chat" /\ phase \in {"restoring", "chatSettle", "chatAbort", "chatReport"}) ~> (phase = "done"))

Spec == Init /\ [][Next]_vars

-----------------------------------------------------------------------------
TypeOK ==
    /\ scen \in {"paste", "copy", "text", "field", "pob", "rune", "chat"}
    /\ (phase \in {"idle", "saved", "closing", "publishError", "pressing", "sending",
                  "releasing", "polling", "reading", "restoring", "reclosing", "done",
                  "holding", "held", "retry", "checking", "writing", "confirming"}
       \/ (scen = "chat" /\ phase \in {"chatSettle", "chatAbort", "chatReport"}))
    /\ tiJob \in {"none", "cut", "paste", "deferred", "applied", "dropped"}
    /\ tiQueue \in Seq({"read", "submit", "newline"})
    /\ tiNotify.composing \in BOOLEAN
    /\ ctrlCount \in 0..1
    /\ outcome.warning \in BOOLEAN /\ outcome.lockBusy \in BOOLEAN
    /\ clip \in Contents /\ snap \in Contents
    /\ clipKind \in {"owned", "ownerless", "ownerlessItem", "restorer"}
    /\ wPhase \in {"none", "clicked", "queued", "saved", "done"}
    /\ held \subseteq {"Ctrl", "Key"}
    /\ pc \in 1..5
    /\ sendRun \in {"none", "Done", "Stopped", "Blocked"}

\* Our publish or restore never destroys a clipboard value that another
\* process (or the app's PoB copy) wrote after we took our snapshot. A queued write
\* never destroys one written after the player asked for it.
NeverClobberExternalClipboard == ~clobbered

\* The payload key reaches the game at most once per request, and once it has,
\* the request is reported as Done (nothing upstream treats it as undelivered).
NoDuplicatePasteAfterDelivery ==
    /\ keyDowns <= 1
    /\ (scen = "paste" /\ phase = "done" /\ keyDowns > 0) => outcome.kind = "Done"

\* A copy cancelled before process() classified it never reports Copied or CopyFailed.
CancelledCopyReportsCancelled ==
    (scen = "copy" /\ phase = "done" /\ cancel) => outcome.kind = "CopyCancelled"

\* Once a key run has returned, no synthetic key this run pressed is still down.
NoStuckSyntheticKeys ==
    phase \in {"restoring", "reclosing", "polling", "reading", "done"} => held = {}

\* A delayed cut/paste result is applied only to the revision it was started on.
NoStaleClipboardEdit == ~tiStale

PublicCopySafe ==
    /\ (Game /\ clip = "pob") => (clipId = 0 /\ ourWrite \in {0, OurId, WriteId})
    /\ (Game /\ phase = "saved" /\ clip = "pob" /\ seq = snapSeq) => snap = "pob"
    /\ Public =>
        /\ public.success = (public.result \in {"known", "unknown"})
        /\ (phase = "confirming" \/ public.success \/ clip = "empty") => public.expected # 0
        /\ public.result = "known" =>
            /\ public.history # <<>>
            /\ (scen = "pob" => Len(public.history) = 1)
            /\ (scen = "field" => Len(public.history) + 1 = public.published)
            /\ public.history[Len(public.history)][2] = public.published
        /\ public.result = "unknown" =>
            /\ (scen = "pob" => public.history = <<>>)
            /\ (scen = "field" => Len(public.history) + 2 = public.published)
            /\ \A i \in DOMAIN public.history : public.history[i][2] < public.published
        /\ phase = "writing" /\ public.expected = 1 /\ clip # "ext" /\ public.result = "known"
            => public.target = seq
        /\ phase = "writing" /\ public.result = "unknown" => public.target # public.published
        /\ phase = "done" /\ public.result = "skip" /\ public.expected = 1 /\ clip # "ext"
            => public.published > Len(public.history) + 1

AllFormatsAttempted == phase # "idle" \/ (
    \A failed \in SUBSET {1,2,3} :
        /\ Prepared(failed).tried = {1,2,3}
        /\ Prepared(failed).error = (failed # {}))

WarningPreserved ==
    /\ (phase = "done" /\ outcome.reason \in {"lost","safe"}) =>
        /\ outcome.kind = (IF cancel THEN "Cancelled" ELSE "Failed")
        /\ outcome.warning = (cancel /\ outcome.reason = "lost")
    /\ (phase = "done" /\ (clip = "partial" \/ outcome.lockBusy)) =>
        (outcome.reason = "restore" /\ outcome.warning)
    /\ outcome.reason = "restore" => outcome.warning
    /\ outcome.reason = "sent" =>
        outcome.warning = (scen = "paste" /\ keyDowns > 0 /\ sendRun # "Done")

OwnsLeftCtrl == runeCtrl \/ ctrlCount # 0
ModifierOwnership ==
    IF scen = "rune"
    THEN /\ runeCtrl = (phase \in {"holding", "held", "retry"})
         /\ OwnsLeftCtrl = (runeCtrl \/ ctrlCount > 0)
    ELSE ctrlCount = (IF phase = "pressing" \/ "Ctrl" \in held
                    \/ (phase = "releasing" /\ pc = 1 /\ sendFail # "none")
                 THEN 1 ELSE 0)

ReadSequenceIsCurrent ==
    [][ /\ CopyRead /\ phase' = "restoring" =>
             /\ observed = seq /\ pubSeq' = seq' /\ pubSeq' > snapSeq
             /\ ((clip = "game" /\ clipKind = "owned") \/ (fg /\ clipKind = "ownerlessItem"))
        /\ CopyRestore /\ seq' # seq => seq = pubSeq
        /\ PasteRestore /\ seq' # seq =>
             seq = pubSeq /\ seq = ourSeq /\ ourSeq # 0 /\ clipId = ourWrite /\ clip = "ours" ]_vars

DeferredInputOrder ==
    /\ tiJob = "deferred" => tiQueue # <<>> /\ tiResult = "insert"
    /\ tiJob \in {"applied", "dropped"} => tiQueue = <<>>
    /\ \A same, focused, composing \in BOOLEAN:
         CanApplyEdit(same, focused, composing) = (same /\ focused /\ ~composing)

SubmitBeforeRead ==
    [][ /\ TiResume /\ Head(tiQueue) = "submit" => tiJob' # "paste"
        /\ TiResume /\ tiJob' = "paste" => tiRevAtStart' = tiRev'
        /\ TiApply /\ tiJob' = "paste" => tiRevAtStart' = tiRev'
        /\ TiApply /\ ClipboardEditIsCurrent /\ tiResult = "insert"
            /\ tiQueue = <<"newline", "newline", "read">> => tiRev' = tiRev + 3 ]_vars

\* With finitely many interfering writes, non-stuttering worker progress
\* drains queued work. Holding rune Ctrl does not require a user release.
Settled == (phase = "done" /\ ~GameLive) \/ (scen = "text" /\ tiJob \in {"applied", "dropped"})
PendingWork == Game \/ scen = "chat" \/ Public \/ (scen = "text" /\ tiJob # "none")
               \/ (scen = "rune" /\ phase = "retry")
WorkerProgress == WF_vars(Next) => (PendingWork ~> Settled)

SelectionNotification ==
    tiNotify.bumped /\ tiNotify.notified = (tiNotify.change = "content")
=============================================================================
