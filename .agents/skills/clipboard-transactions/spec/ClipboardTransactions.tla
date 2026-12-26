---------------------------- MODULE ClipboardTransactions ----------------------------
(***************************************************************************)
(* XB-8: clipboard ownership, conditional restore, and synthetic key       *)
(* delivery in Exile-GPUI (synced in SKILL.md).                            *)
(*                                                                         *)
(* One request per behaviour. scen picks which code path runs:             *)
(*   "paste" : paste.rs perform()      (search / purchase paste)           *)
(*   "copy"  : paste.rs perform_copy() (Ctrl+C to the game, poll, restore) *)
(*   "text"  : ui/text_input.rs copy_selection(cut) / paste()              *)
(* Other actors that interleave at any step: another process writing the   *)
(* clipboard (ExtWrite, also TextInput write_text), the app's PoB copy     *)
(* on a background executor (PobWrite, set_private_text_if_sequence),      *)
(* the game answering our Ctrl+C (GameWrite), loss of game foreground      *)
(* (LoseForeground), anything that stops the request (RequestCancel), and  *)
(* a Request::Write behind this request (ClickWrite, QueueWrite, WriteSave, *)
(* WritePublish).                                                          *)
(*                                                                         *)
(* Every action that touches the clipboard under Clipboard::open() is one  *)
(* TLA+ step, because the OS clipboard lock excludes other writers.        *)
(***************************************************************************)
EXTENDS Naturals, FiniteSets

CONSTANTS
    Scenarios,               \* subset of {"paste", "copy", "text"} explored from Init
    ExtWrites,               \* budget of writes by other processes / write_text
    PobWrites,               \* budget of in-app PoB private writes
    QueuedWrites,            \* budget of PasteWorker::write requests queued behind this one
    TextEdits,               \* budget of user edits in the text-input scenario
    PermanentReleaseFailure, \* TRUE: SendInput key-up can fail on every retry
    ForeignOwnerlessItems    \* TRUE: another process may write PoE item text with no owner window

VARIABLES
    scen,        \* "paste" | "copy" | "text"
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
    tiStale      \* ghost: a clipboard result was applied to a changed input

clipVars == <<clip, clipKind, clipId, seq, ourWrite, ourSeq, extLeft, pobLeft, extFresh, clobbered>>
sendVars == <<pc, held, keyDowns, sendFail, finalRelease, sendRun>>
wVars    == <<wPhase, wSeq, wLeft, wFresh, wSnapFresh>>
txVars   == <<snap, snapSeq, pubSeq, observed, gameArmed>>
tiVars   == <<tiRev, tiFocus, tiWatching, tiJob, tiRevAtStart, tiResult, tiEditsLeft, tiBlurLeft, tiStale>>
vars == <<scen, phase, fg, cancel, outcome, clipVars, sendVars, txVars, wVars, tiVars>>

Contents == {"orig", "ours", "ext", "pob", "game", "empty", "write"}
OurId == 1
PobId == 2
WriteId == 3

\* paste_steps / copy_steps reduced to the payload chord: Ctrl down, V|C down, V|C up, Ctrl up.
Steps == <<[k |-> "Ctrl", up |-> FALSE], [k |-> "Key", up |-> FALSE],
           [k |-> "Key", up |-> TRUE],   [k |-> "Ctrl", up |-> TRUE]>>

-----------------------------------------------------------------------------
Init ==
    /\ scen \in Scenarios
    /\ phase = "idle"
    /\ clip = "orig" /\ clipKind = "owned" /\ clipId = 0 /\ seq = 1
    /\ snap = "orig" /\ snapSeq = 0 /\ pubSeq = 0 /\ observed = 0
    /\ ourWrite = 0 /\ ourSeq = 0
    /\ fg = TRUE /\ cancel = FALSE
    /\ pc = 1 /\ held = {} /\ keyDowns = 0 /\ sendFail = "none"
    /\ finalRelease = FALSE /\ sendRun = "none"
    /\ outcome = "none"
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
Active == phase \notin {"idle", "done"}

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

\* Another process (or TextInput write_text) writes the clipboard.
ExtWrite ==
    /\ Game /\ extLeft > 0
    /\ extLeft' = extLeft - 1
    /\ clip' = "ext" /\ clipId' = 0 /\ seq' = seq + 1
    /\ clipKind' \in (IF ForeignOwnerlessItems THEN {"owned", "ownerless", "ownerlessItem"}
                                            ELSE {"owned", "ownerless"})
    /\ extFresh' = (phase # "idle") /\ wFresh' = (wPhase # "none")
    /\ UNCHANGED <<scen, phase, fg, cancel, outcome, ourWrite, ourSeq, pobLeft, clobbered>>
    /\ UNCHANGED <<wPhase, wSeq, wLeft, wSnapFresh>>
    /\ UNCHANGED sendVars /\ UNCHANGED txVars /\ UNCHANGED tiVars

\* slots.rs CopyPob: set_private_text_if_sequence on the background executor.
\* It overwrites the OUR_WRITE / OUR_SEQUENCE globals the paste request relies on.
PobWrite ==
    /\ Game /\ pobLeft > 0
    /\ pobLeft' = pobLeft - 1
    /\ clip' = "pob" /\ clipKind' = "owned" /\ clipId' = PobId /\ seq' = seq + 1
    /\ ourWrite' = PobId /\ ourSeq' = seq + 1
    /\ extFresh' = (phase # "idle") /\ wFresh' = (wPhase # "none")
    /\ UNCHANGED <<scen, phase, fg, cancel, outcome, extLeft, clobbered>>
    /\ UNCHANGED <<wPhase, wSeq, wLeft, wSnapFresh>>
    /\ UNCHANGED sendVars /\ UNCHANGED txVars /\ UNCHANGED tiVars

\* The game answers a delivered Ctrl+C by writing the clipboard (or never does).
\* Kakao PoE1 writes item text with no owner window (GetClipboardOwner == NULL).
GameWrite ==
    /\ scen = "copy" /\ gameArmed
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

Finish(o) == phase' = "done" /\ outcome' = o

CancelOutcome == IF scen = "paste" THEN "Cancelled" ELSE "CopyCancelled"
FailOutcome   == IF scen = "paste" THEN "Failed" ELSE "CopyFailed"
\* process() reads the cancel flag once perform_copy returns, and it wins over every copy result.
FinishCopy(o) == Finish(IF cancel THEN "CopyCancelled" ELSE o)

\* Saved::capture_between. Our own private write (PoB copy) counts as
\* private content: Saved::private() republishes nothing, so restore only empties.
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
          /\ snap' = (IF clip \in {"pob", "ours"} THEN "empty" ELSE clip)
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
               Finish("Failed") /\ UNCHANGED clipVars /\ UNCHANGED wFresh
            \/ \* a publish failed after empty: roll_back republishes saved (RolledBack;
               \* Cleared when snap is private, which republishes nothing)
               /\ clip' = snap /\ clipKind' = "owned" /\ clipId' = 0 /\ seq' = seq + 1
               /\ OurWriteGhost /\ wFresh' = wSnapFresh /\ Finish("Failed")
               /\ UNCHANGED <<ourWrite, ourSeq, extLeft, pobLeft>>
            \/ \* roll_back failed too: MutatedNotRestored
               /\ clip' = "empty" /\ clipKind' = "owned" /\ clipId' = 0 /\ seq' = seq + 1
               /\ OurWriteGhost /\ wFresh' = FALSE /\ Finish("Failed")
               /\ UNCHANGED <<ourWrite, ourSeq, extLeft, pobLeft>>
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
          /\ Finish("Failed") /\ UNCHANGED <<pubSeq, ourSeq, wSeq>>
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

SendStep ==
    /\ Game /\ phase = "sending" /\ pc <= 4
    /\ LET s == Steps[pc] IN
       IF cancel
       THEN phase' = "releasing" /\ UNCHANGED <<cancel, pc, held, keyDowns, sendFail, finalRelease, gameArmed>>
       ELSE IF ~s.up /\ ~StillOk
       THEN \* still_ok failed: cancel.store(true) and release what is held
            /\ cancel' = TRUE /\ phase' = "releasing"
            /\ UNCHANGED <<pc, held, keyDowns, sendFail, finalRelease, gameArmed>>
       ELSE \/ \* SendInput accepted the key
               /\ held' = IF s.up THEN held \ {s.k} ELSE held \cup {s.k}
               /\ keyDowns' = keyDowns + (IF ~s.up /\ s.k = "Key" THEN 1 ELSE 0)
               /\ gameArmed' = (gameArmed \/ (scen = "copy" /\ ~s.up /\ s.k = "Key"))
               /\ pc' = pc + 1
               /\ UNCHANGED <<phase, cancel, sendFail, finalRelease>>
            \/ \* SendInput failed (blocked = ERROR_ACCESS_DENIED)
               \E kind \in {"stopped", "blocked"} :
               /\ sendFail' = kind /\ phase' = "releasing"
               /\ finalRelease' = (pc = 4 /\ s.up /\ held = {s.k})
               /\ UNCHANGED <<cancel, pc, held, keyDowns, gameArmed>>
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
    /\ UNCHANGED <<pc, held, keyDowns, sendFail, finalRelease>> /\ UNCHANGED txVars /\ UNCHANGED tiVars

\* release_held: key-up for every held key in reverse order, RELEASE_RETRIES extra rounds.
Release ==
    /\ Game /\ phase = "releasing"
    /\ \/ /\ held' = {}
          /\ sendRun' = IF finalRelease THEN "Done"
                        ELSE IF sendFail = "blocked" THEN "Blocked" ELSE "Stopped"
       \/ /\ PermanentReleaseFailure /\ held # {} /\ UNCHANGED held
          /\ sendRun' = IF sendFail = "blocked" THEN "Blocked" ELSE "Stopped"
    /\ AfterSend
    /\ UNCHANGED <<scen, fg, cancel>> /\ UNCHANGED clipVars /\ UNCHANGED wVars
    /\ UNCHANGED <<pc, keyDowns, sendFail, finalRelease>> /\ UNCHANGED txVars /\ UNCHANGED tiVars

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

\* restore_saved, up to CloseClipboard in finish_restore.
RestoreSaved ==
    /\ clip' = snap /\ clipKind' = "restorer" /\ clipId' = 0 /\ seq' = seq + 1
    /\ OurWriteGhost /\ wFresh' = wSnapFresh
    /\ phase' = "reclosing"
    /\ UNCHANGED <<ourWrite, ourSeq, extLeft, pobLeft, outcome>>
NotRestored == UNCHANGED clipVars /\ UNCHANGED wFresh

PasteRestore ==
    /\ scen = "paste" /\ phase = "restoring"
    /\ \/ \* lock stayed busy through every RECOVERY_DELAYS_MS retry
          NotRestored /\ Finish(PasteResult)
       \/ PasteRestoreGuard /\ RestoreSaved
       \/ ~PasteRestoreGuard /\ NotRestored /\ Finish(PasteResult)   \* Restore::Skipped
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
    /\ IF scen = "paste" THEN Finish(PasteResult) ELSE FinishCopy("Copied")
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
          /\ pubSeq' = seq /\ phase' = "restoring" /\ UNCHANGED <<outcome, observed>>
       \/ \* lock busy, or the sequence moved again: wait and read the new sequence
          \* (CopyReject::Busy once the deadline passes)
          /\ seq # observed
          /\ \/ observed' = seq /\ UNCHANGED <<phase, outcome>>
             \/ FinishCopy("CopyFailed") /\ UNCHANGED observed
          /\ UNCHANGED pubSeq
       \/ \* not accepted (Owner, OwnerlessBackground, OwnerlessNotItem), or the lock stayed
          \* busy to the deadline (Busy), or the read failed (Unreadable): nothing is restored
          /\ seq = observed
          /\ FinishCopy("CopyFailed") /\ UNCHANGED <<pubSeq, observed>>
    /\ UNCHANGED <<scen, fg, cancel>> /\ UNCHANGED clipVars /\ UNCHANGED wVars
    /\ UNCHANGED sendVars /\ UNCHANGED <<snap, snapSeq, gameArmed>> /\ UNCHANGED tiVars

CopyRestore ==
    /\ scen = "copy" /\ phase = "restoring"
    /\ \/ NotRestored /\ FinishCopy("Copied")   \* lock busy: warned, not restored
       \/ seq = pubSeq /\ RestoreSaved
       \/ seq # pubSeq /\ NotRestored /\ FinishCopy("Copied")   \* Restore::Skipped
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
(* TextInput: delayed cut / paste applied only on the same revision *)

TiFrame == UNCHANGED <<scen, phase, fg, cancel, outcome>> /\ UNCHANGED clipVars
           /\ UNCHANGED sendVars /\ UNCHANGED txVars /\ UNCHANGED wVars

\* One accepted cut (after checking the joined line) or paste, with focus and revision tracked.
TiStart ==
    /\ scen = "text" /\ tiJob = "none" /\ tiFocus
    /\ tiJob' \in {"cut", "paste"}
    /\ tiWatching' = TRUE /\ tiRevAtStart' = tiRev /\ tiResult' = "pending"
    /\ UNCHANGED <<tiRev, tiFocus, tiEditsLeft, tiBlurLeft, tiStale>> /\ TiFrame

\* Any edit goes through notify_edit, which bumps the revision.
TiUserEdit ==
    /\ scen = "text" /\ tiFocus /\ tiEditsLeft > 0
    /\ tiEditsLeft' = tiEditsLeft - 1 /\ tiRev' = tiRev + 1
    /\ UNCHANGED <<tiFocus, tiWatching, tiJob, tiRevAtStart, tiResult, tiBlurLeft, tiStale>> /\ TiFrame

\* on_blur / window deactivation bump the revision once watch_clipboard_focus ran.
TiBlur ==
    /\ scen = "text" /\ tiFocus /\ tiBlurLeft > 0
    /\ tiBlurLeft' = tiBlurLeft - 1 /\ tiFocus' = FALSE
    /\ tiRev' = IF tiWatching THEN tiRev + 1 ELSE tiRev
    /\ UNCHANGED <<tiWatching, tiJob, tiRevAtStart, tiResult, tiEditsLeft, tiStale>> /\ TiFrame

TiRefocus ==
    /\ scen = "text" /\ ~tiFocus
    /\ tiFocus' = TRUE
    /\ UNCHANGED <<tiRev, tiWatching, tiJob, tiRevAtStart, tiResult, tiEditsLeft, tiBlurLeft, tiStale>> /\ TiFrame

\* TextInputClipboard worker: write_text / try_read_text, or queue full. An empty clipboard
\* text is "fail" too: paste() drops it instead of deleting the selection.
TiWorker ==
    /\ scen = "text" /\ tiResult = "pending"
    /\ tiResult' \in {"ok", "fail"}
    /\ UNCHANGED <<tiRev, tiFocus, tiWatching, tiJob, tiRevAtStart, tiEditsLeft, tiBlurLeft, tiStale>> /\ TiFrame

ClipboardEditIsCurrent == tiRev = tiRevAtStart /\ tiFocus

TiApply ==
    /\ scen = "text" /\ tiJob \in {"cut", "paste"} /\ tiResult \in {"ok", "fail"}
    /\ IF tiResult = "ok" /\ ClipboardEditIsCurrent
       THEN /\ tiStale' = (tiStale \/ tiRev # tiRevAtStart \/ ~tiFocus)
            \* A paste that cannot insert text keeps the revision. A failed paste never triggers deferred Enter.
            /\ tiRev' \in {tiRev, tiRev + 1} /\ tiJob' = "applied"
       ELSE tiJob' = "dropped" /\ UNCHANGED <<tiRev, tiStale>>
    /\ UNCHANGED <<tiFocus, tiWatching, tiRevAtStart, tiResult, tiEditsLeft, tiBlurLeft>> /\ TiFrame

-----------------------------------------------------------------------------
Done ==
    /\ \/ Game /\ phase = "done"
       \/ scen = "text" /\ tiJob \in {"applied", "dropped"}
    /\ UNCHANGED vars

Next ==
    \/ ExtWrite \/ PobWrite \/ GameWrite \/ LoseForeground \/ RequestCancel
    \/ Save \/ Publish \/ FinishWrite \/ CopyGate
    \/ SendStep \/ SendDone \/ Release
    \/ PasteRestore \/ CopyPoll \/ CopyRead \/ CopyRestore \/ FinishRestore
    \/ ClickWrite \/ QueueWrite \/ WriteSave \/ WritePublish
    \/ TiStart \/ TiUserEdit \/ TiBlur \/ TiRefocus \/ TiWorker \/ TiApply
    \/ Done

Spec == Init /\ [][Next]_vars

-----------------------------------------------------------------------------
TypeOK ==
    /\ scen \in {"paste", "copy", "text"}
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
    /\ (scen = "paste" /\ phase = "done" /\ keyDowns > 0) => outcome = "Done"

\* A copy cancelled before process() classified it never reports Copied or CopyFailed.
CancelledCopyReportsCancelled ==
    (scen = "copy" /\ phase = "done" /\ cancel) => outcome = "CopyCancelled"

\* Once a key run has returned, no synthetic key this run pressed is still down.
NoStuckSyntheticKeys ==
    phase \in {"restoring", "reclosing", "polling", "reading", "done"} => held = {}

\* A delayed cut/paste result is applied only to the revision it was started on.
NoStaleClipboardEdit == ~tiStale
=============================================================================
