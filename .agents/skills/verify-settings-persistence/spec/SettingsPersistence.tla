---- MODULE SettingsPersistence ----
(*
 * Formal model of Exile-GPUI's Settings persistence, restart-apply locking,
 * SaveQueue CSV barrier, and SearchEdits::ReadyState confirmation modals.
 *
 * Synced to HEAD 0689b05:
 *   - crates/app/src/ui/settings_window/mod.rs:138-172 (SettingsStore, SaveState)
 *   - crates/app/src/ui/settings_window/persistence.rs:24-312 (submit_apply, submit_search_save)
 *   - crates/app/src/ui/settings_edit/apply.rs:14-43 (can_apply -> search_blocks_apply)
 *   - crates/app/src/ui/settings_edit/search/actions.rs (SearchEdits modals)
 *   - crates/app/src/ui/settings_edit/search/search/render/tree.rs and search/render.rs (panel visibility)
 *   - crates/app/src/save_queue.rs:147-284 (SaveQueue::Pending, csv_barrier)
 *)
EXTENDS Naturals

VARIABLE life

VARIABLES
    \* SettingsStore apply / search save concurrency
    applying,           \* SettingsStore.applying (TRUE while writing OR after RestartStarted)
    apply_task,         \* SettingsStore.apply_task.is_some()
    search_saving,      \* SettingsStore.search_saving.is_some()
    quitting,           \* SettingsStore.quitting
    \* SaveQueue CSV barrier
    csv_gen,            \* latest enqueued generation (0..2)
    csv_inflight_gen,   \* 0 = none, else generation of in-flight AppendCsv
    csv_barrier_gen,    \* latest superseding Write/Remove generation
    csv_resurrected,    \* TRUE if stale failed AppendCsv re-inserted past barrier
    \* SearchEdits::ReadyState panel selection & confirmation modals
    selected_kind,      \* "list" | "entry" (render.rs:725-860 shows entry OR list panel)
    confirm_del_list,   \* ready.confirm_delete_list
    confirm_del_entry,  \* ready.confirm_delete_entry
    confirm_reload,     \* ready.confirm_reload (footer button visible in both panels)
    confirm_overwrite   \* ready.confirm_overwrite (footer button visible when stale)

persistenceVars == <<applying, apply_task, search_saving, quitting,
          csv_gen, csv_inflight_gen, csv_barrier_gen, csv_resurrected,
          selected_kind, confirm_del_list, confirm_del_entry, confirm_reload, confirm_overwrite>>

TypeOK ==
    /\ applying \in BOOLEAN
    /\ apply_task \in BOOLEAN
    /\ search_saving \in BOOLEAN
    /\ quitting \in BOOLEAN
    /\ csv_gen \in 0..2
    /\ csv_inflight_gen \in 0..2
    /\ csv_barrier_gen \in 0..2
    /\ csv_resurrected \in BOOLEAN
    /\ selected_kind \in {"list", "entry"}
    /\ confirm_del_list \in BOOLEAN
    /\ confirm_del_entry \in BOOLEAN
    /\ confirm_reload \in BOOLEAN
    /\ confirm_overwrite \in BOOLEAN

PersistenceInit ==
    /\ applying = FALSE
    /\ apply_task = FALSE
    /\ search_saving = FALSE
    /\ quitting = FALSE
    /\ csv_gen = 0
    /\ csv_inflight_gen = 0
    /\ csv_barrier_gen = 0
    /\ csv_resurrected = FALSE
    /\ selected_kind = "entry"
    /\ confirm_del_list = FALSE
    /\ confirm_del_entry = FALSE
    /\ confirm_reload = FALSE
    /\ confirm_overwrite = FALSE

\* --- SettingsStore apply / search_saving transitions (apply.rs:28 & persistence.rs:205-312) ---

SubmitApply ==
    /\ life.phase = "off"
    /\ UNCHANGED life
    /\ ~applying
    /\ ~search_saving     \* guarded by SettingsWindow::search_blocks_apply (apply.rs:28)
    /\ ~quitting
    /\ applying' = TRUE
    /\ apply_task' = TRUE
    /\ UNCHANGED <<search_saving, quitting, csv_gen, csv_inflight_gen, csv_barrier_gen,
                   csv_resurrected, selected_kind, confirm_del_list, confirm_del_entry,
                   confirm_reload, confirm_overwrite>>

FinishApplyRestart ==
    /\ life.phase = "off"
    /\ UNCHANGED life
    /\ apply_task
    /\ ~quitting
    /\ apply_task' = FALSE
    /\ applying' = TRUE   \* persistence.rs:225 keeps applying=TRUE on RestartStarted
    /\ UNCHANGED <<search_saving, quitting, csv_gen, csv_inflight_gen, csv_barrier_gen,
                   csv_resurrected, selected_kind, confirm_del_list, confirm_del_entry,
                   confirm_reload, confirm_overwrite>>

FinishApplyFailed ==
    /\ life.phase = "off"
    /\ UNCHANGED life
    /\ apply_task
    /\ apply_task' = FALSE
    /\ applying' = FALSE
    /\ UNCHANGED <<search_saving, quitting, csv_gen, csv_inflight_gen, csv_barrier_gen,
                   csv_resurrected, selected_kind, confirm_del_list, confirm_del_entry,
                   confirm_reload, confirm_overwrite>>

SubmitSearchSave ==
    /\ life.phase = "off"
    /\ UNCHANGED life
    /\ ~search_saving
    /\ ~quitting
    /\ ~applying
    /\ search_saving' = TRUE
    /\ UNCHANGED <<applying, apply_task, quitting, csv_gen, csv_inflight_gen, csv_barrier_gen,
                   csv_resurrected, selected_kind, confirm_del_list, confirm_del_entry,
                   confirm_reload, confirm_overwrite>>

FinishSearchSave ==
    /\ life.phase = "off"
    /\ UNCHANGED life
    /\ search_saving
    /\ search_saving' = FALSE
    /\ UNCHANGED <<applying, apply_task, quitting, csv_gen, csv_inflight_gen, csv_barrier_gen,
                   csv_resurrected, selected_kind, confirm_del_list, confirm_del_entry,
                   confirm_reload, confirm_overwrite>>

BeginQuit ==
    /\ life.phase = "off"
    /\ UNCHANGED life
    /\ ~quitting
    /\ quitting' = TRUE
    /\ UNCHANGED <<applying, apply_task, search_saving, csv_gen, csv_inflight_gen, csv_barrier_gen,
                   csv_resurrected, selected_kind, confirm_del_list, confirm_del_entry,
                   confirm_reload, confirm_overwrite>>

\* --- SaveQueue AppendCsv vs Remove barrier (save_queue.rs:237-263) ---

StartCsvAppend ==
    /\ life.phase = "off"
    /\ UNCHANGED life
    /\ csv_inflight_gen = 0
    /\ csv_gen < 2
    /\ csv_gen' = csv_gen + 1
    /\ csv_inflight_gen' = csv_gen + 1
    /\ UNCHANGED <<applying, apply_task, search_saving, quitting, csv_barrier_gen,
                   csv_resurrected, selected_kind, confirm_del_list, confirm_del_entry,
                   confirm_reload, confirm_overwrite>>

EnqueueSupersedingRemove ==
    /\ life.phase = "off"
    /\ UNCHANGED life
    /\ csv_gen < 2
    /\ csv_gen' = csv_gen + 1
    /\ csv_barrier_gen' = csv_gen + 1
    /\ UNCHANGED <<applying, apply_task, search_saving, quitting, csv_inflight_gen,
                   csv_resurrected, selected_kind, confirm_del_list, confirm_del_entry,
                   confirm_reload, confirm_overwrite>>

FailCsvAppend ==
    /\ life.phase = "off"
    /\ UNCHANGED life
    /\ csv_inflight_gen > 0
    /\ csv_inflight_gen' = 0
    /\ csv_resurrected' = IF (csv_barrier_gen > csv_inflight_gen) THEN FALSE ELSE csv_resurrected
    /\ UNCHANGED <<applying, apply_task, search_saving, quitting, csv_gen, csv_barrier_gen,
                   selected_kind, confirm_del_list, confirm_del_entry, confirm_reload, confirm_overwrite>>

\* --- SearchEdits::ReadyState confirmation modals (search/actions.rs) ---

\* Switching between list and entry calls rebind_selection (search/mod.rs:657-658)
SwitchSelection ==
    /\ life.phase = "off"
    /\ UNCHANGED life
    /\ selected_kind' = IF selected_kind = "entry" THEN "list" ELSE "entry"
    /\ confirm_del_list' = FALSE
    /\ confirm_del_entry' = FALSE
    /\ confirm_reload' = FALSE
    /\ confirm_overwrite' = FALSE
    /\ UNCHANGED <<applying, apply_task, search_saving, quitting, csv_gen, csv_inflight_gen,
                   csv_barrier_gen, csv_resurrected>>

\* Entry panel "항목 삭제" button (render/tree.rs -> actions.rs:220-222)
ArmDeleteEntry ==
    /\ life.phase = "off"
    /\ UNCHANGED life
    /\ selected_kind = "entry"
    /\ ~confirm_del_entry
    /\ confirm_del_entry' = TRUE
    /\ confirm_del_list' = FALSE
    /\ confirm_reload' = FALSE
    /\ confirm_overwrite' = FALSE
    /\ UNCHANGED <<applying, apply_task, search_saving, quitting, csv_gen, csv_inflight_gen,
                   csv_barrier_gen, csv_resurrected, selected_kind>>

\* List panel "목록 삭제" button (render/tree.rs -> actions.rs:330-332)
ArmDeleteList ==
    /\ life.phase = "off"
    /\ UNCHANGED life
    /\ selected_kind = "list"
    /\ ~confirm_del_list
    /\ confirm_del_list' = TRUE
    /\ confirm_del_entry' = FALSE
    /\ confirm_reload' = FALSE
    /\ confirm_overwrite' = FALSE
    /\ UNCHANGED <<applying, apply_task, search_saving, quitting, csv_gen, csv_inflight_gen,
                   csv_barrier_gen, csv_resurrected, selected_kind>>

\* Footer "다시 불러오기" button (render.rs -> actions.rs:72-74):
\* Clears both confirm_delete_list and confirm_delete_entry.
ArmReload ==
    /\ life.phase = "off"
    /\ UNCHANGED life
    /\ ~confirm_reload
    /\ confirm_reload' = TRUE
    /\ confirm_del_list' = FALSE
    /\ confirm_del_entry' = FALSE
    /\ confirm_overwrite' = FALSE
    /\ UNCHANGED <<applying, apply_task, search_saving, quitting, csv_gen, csv_inflight_gen,
                   csv_barrier_gen, csv_resurrected, selected_kind>>

\* Footer "덮어쓰기" button (render.rs -> actions.rs:99-101):
\* Clears both confirm_delete_list and confirm_delete_entry.
ArmOverwrite ==
    /\ life.phase = "off"
    /\ UNCHANGED life
    /\ ~confirm_overwrite
    /\ confirm_overwrite' = TRUE
    /\ confirm_del_list' = FALSE
    /\ confirm_del_entry' = FALSE
    /\ confirm_reload' = FALSE
    /\ UNCHANGED <<applying, apply_task, search_saving, quitting, csv_gen, csv_inflight_gen,
                   csv_barrier_gen, csv_resurrected, selected_kind>>

ClearModals ==
    /\ life.phase = "off"
    /\ UNCHANGED life
    /\ (confirm_del_list \/ confirm_del_entry \/ confirm_reload \/ confirm_overwrite)
    /\ confirm_del_list' = FALSE
    /\ confirm_del_entry' = FALSE
    /\ confirm_reload' = FALSE
    /\ confirm_overwrite' = FALSE
    /\ UNCHANGED <<applying, apply_task, search_saving, quitting, csv_gen, csv_inflight_gen,
                   csv_barrier_gen, csv_resurrected, selected_kind>>

Done ==
    /\ life.phase = "off"
    /\ UNCHANGED life
    /\ quitting /\ ~apply_task /\ ~search_saving /\ csv_inflight_gen = 0
    /\ UNCHANGED persistenceVars

vars == <<applying, apply_task, search_saving, quitting,
          csv_gen, csv_inflight_gen, csv_barrier_gen, csv_resurrected,
          selected_kind, confirm_del_list, confirm_del_entry, confirm_reload, confirm_overwrite,
          life>>

\* --- Invariants ---

NoSearchSaveStartedWhileRestarting ==
    (applying /\ ~apply_task) => ~search_saving

NoConcurrentApplyAndSearchSave ==
    ~(apply_task /\ search_saving)

NoCsvResurrection ==
    ~csv_resurrected

ModalCount ==
    (IF confirm_del_list THEN 1 ELSE 0)
    + (IF confirm_del_entry THEN 1 ELSE 0)
    + (IF confirm_reload THEN 1 ELSE 0)
    + (IF confirm_overwrite THEN 1 ELSE 0)

AtMostOneSearchModal ==
    ModalCount <= 1


\* Window, close event, and shutdown projection. Two doors, one pending close
\* event, and one representative edit at a time. Jobs retain their identity
\* until completion even after drain_saves has taken their Task handles.
LifecycleInit ==
    [phase |-> "running", id |-> 0, lastId |-> 0, closeId |-> 0,
     edit |-> "clean", armed |-> FALSE, apply |-> "idle",
     retained |-> FALSE, live |-> "idle", watchedLive |-> FALSE,
     lateLive |-> FALSE, lostDraft |-> FALSE, staleClosed |-> FALSE,
     unexpectedClose |-> FALSE, falseWarning |-> FALSE, restartDuringQuit |-> FALSE, warnedWhileApplying |-> FALSE]

LifecycleTypeOK ==
    /\ life.phase \in {"off", "running", "closing", "draining", "done"}
    /\ life.id \in 0..2
    /\ life.lastId \in 0..2
    /\ life.closeId \in 0..2
    /\ life.edit \in {"clean", "dirty", "invalid", "fileError", "listDraft", "searchDirty"}
    /\ life.armed \in BOOLEAN
    /\ life.apply \in {"idle", "saving", "restarting"}
    /\ life.live \in {"idle", "queued", "writing", "writingQueued"}
    /\ life.retained \in BOOLEAN
    /\ life.watchedLive \in BOOLEAN
    /\ life.lateLive \in BOOLEAN
    /\ life.lostDraft \in BOOLEAN
    /\ life.staleClosed \in BOOLEAN
    /\ life.unexpectedClose \in BOOLEAN
    /\ life.falseWarning \in BOOLEAN
    /\ life.restartDuringQuit \in BOOLEAN
    /\ life.warnedWhileApplying \in BOOLEAN

Interactive == life.phase = "running" /\ life.id # 0
CanEdit == Interactive /\ life.closeId # life.id

OpenSettings ==
    /\ life.phase # "off"
    /\ UNCHANGED persistenceVars
    /\ life.phase = "running" /\ life.id = 0 /\ life.lastId < 2
    /\ life' = [life EXCEPT !.id = life.lastId + 1, !.lastId = life.lastId + 1,
                 !.edit = IF life.retained THEN "dirty" ELSE "clean", !.armed = FALSE]

EditSettings ==
    /\ life.phase # "off"
    /\ UNCHANGED persistenceVars
    /\ CanEdit /\ life.apply = "idle" /\ life.edit = "clean"
    /\ \E edit \in {"dirty", "invalid", "listDraft", "searchDirty"}:
        life' = [life EXCEPT !.edit = edit]

LoadFileError ==
    /\ life.phase # "off"
    /\ UNCHANGED persistenceVars
    /\ CanEdit /\ life.edit = "clean" /\ life.apply = "idle"
    /\ life' = [life EXCEPT !.edit = "fileError"]

\* SettingsEdits::has_unsaved_changes and SettingsWindow::has_unsaved_edits.
CloseBlocked ==
    \/ life.edit \in {"dirty", "invalid"} /\ life.apply = "idle"
    \/ life.edit \in {"searchDirty", "listDraft"}

WarnOnClose ==
    /\ life.phase # "off"
    /\ UNCHANGED persistenceVars
    /\ CanEdit /\ CloseBlocked
    /\ life' = [life EXCEPT !.armed = TRUE,
                 !.falseWarning = life.falseWarning \/ life.edit = "fileError",
                 !.warnedWhileApplying = life.warnedWhileApplying \/
                    (life.edit = "dirty" /\ life.apply = "saving")]

\* A close notification does not remove the window until the coordinator
\* consumes SettingsClose(id). A single message bounds this queue projection.
RequestClose ==
    /\ life.phase # "off"
    /\ UNCHANGED persistenceVars
    /\ CanEdit /\ life.closeId = 0 /\ ~CloseBlocked
    /\ life' = [life EXCEPT !.closeId = life.id, !.armed = FALSE,
                 !.retained = life.retained /\ life.apply # "idle",
                 !.lostDraft = life.lostDraft \/ life.edit = "listDraft",
                 !.unexpectedClose = life.unexpectedClose \/
                    ((life.edit \in {"dirty", "invalid"} /\ life.apply = "idle") \/
                     life.edit = "searchDirty")]

KeepEditing ==
    /\ life.phase # "off"
    /\ UNCHANGED persistenceVars
    /\ CanEdit /\ life.armed
    /\ life' = [life EXCEPT !.armed = FALSE]

DiscardAndClose ==
    /\ life.phase # "off"
    /\ UNCHANGED persistenceVars
    /\ CanEdit /\ life.armed /\ life.closeId = 0
    /\ life' = [life EXCEPT !.closeId = life.id, !.armed = FALSE,
                 !.retained = life.retained /\ life.apply # "idle"]

DeliverClose ==
    /\ life.phase # "off"
    /\ UNCHANGED persistenceVars
    /\ life.phase = "running" /\ life.closeId # 0
    /\ LET matches == life.id # 0 /\ life.id = life.closeId
       IN life' = [life EXCEPT !.closeId = 0,
                    !.id = IF matches THEN 0 ELSE life.id,
                    !.staleClosed = life.staleClosed \/ (matches /\ life.id # life.closeId)]

\* SettingsDoor::is_open reaps a dead native window. Native loss is external
\* to the close-warning protocol and may leave a queued notification behind.
ReapWindow ==
    /\ life.phase # "off"
    /\ UNCHANGED persistenceVars
    /\ Interactive
    /\ life' = [life EXCEPT !.id = 0, !.armed = FALSE]

ApplyEdit ==
    /\ life.phase # "off"
    /\ UNCHANGED persistenceVars
    /\ CanEdit /\ life.edit = "dirty" /\ life.apply = "idle"
    /\ life' = [life EXCEPT !.apply = "saving", !.retained = TRUE]

ApplySaved ==
    /\ life.phase # "off"
    /\ UNCHANGED persistenceVars
    /\ life.apply = "saving"
    /\ \E restarted \in (IF life.phase = "running" THEN BOOLEAN ELSE {FALSE}):
        life' = [life EXCEPT !.apply = IF restarted THEN "restarting" ELSE "idle",
                     !.edit = "clean", !.retained = FALSE,
                     !.restartDuringQuit = restarted /\ life.phase # "running"]

ApplyWriteFailed ==
    /\ life.phase # "off"
    /\ UNCHANGED persistenceVars
    /\ life.apply = "saving"
    /\ life' = [life EXCEPT !.apply = "idle"]

\* Changed -> SettingsStore::apply_live -> SaveState::request. The handler itself
\* has no quitting check. The coordinator removes its window/subscriptions.
ChangeLiveSetting ==
    /\ life.phase # "off"
    /\ UNCHANGED persistenceVars
    /\ life.id # 0 /\ life.closeId # life.id
    /\ life' = [life EXCEPT !.live = IF life.live = "writing" \/ life.live = "writingQueued"
                                    THEN "writingQueued" ELSE "queued",
                 !.lateLive = life.lateLive \/
                    (life.phase \in {"draining", "done"} /\ ~life.watchedLive)]

StartLiveWrite ==
    /\ life.phase # "off"
    /\ UNCHANGED persistenceVars
    /\ life.live = "queued"
    /\ life' = [life EXCEPT !.live = "writing"]

FinishLiveWrite ==
    /\ life.phase # "off"
    /\ UNCHANGED persistenceVars
    /\ life.live \in {"writing", "writingQueued"}
    /\ life' = [life EXCEPT !.live = IF life.live = "writingQueued" THEN "queued" ELSE "idle",
                 !.watchedLive = life.watchedLive /\ life.live = "writingQueued"]

\* The coordinator's begin_quit through door.close runs synchronously with
\* respect to settings input. Drain takes the handles only after that close.
QuitAndCloseSettings ==
    /\ life.phase # "off"
    /\ UNCHANGED persistenceVars
    /\ life.phase = "running"
    /\ life' = [life EXCEPT !.phase = "closing", !.id = 0, !.armed = FALSE]

TakeSaveHandles ==
    /\ life.phase # "off"
    /\ UNCHANGED persistenceVars
    /\ life.phase = "closing"
    /\ life' = [life EXCEPT !.phase = "draining", !.watchedLive = life.live # "idle"]

FinishDrain ==
    /\ life.phase # "off"
    /\ UNCHANGED persistenceVars
    /\ life.phase = "draining" /\ ~life.watchedLive /\ life.apply # "saving"
    /\ life' = [life EXCEPT !.phase = "done"]

LifecycleDone ==
    /\ life.phase # "off"
    /\ UNCHANGED persistenceVars
    /\ life.phase = "done"
    /\ UNCHANGED life

FlowInit == PersistenceInit /\ life = LifecycleInit

Init ==
    /\ PersistenceInit
    /\ life \in {LifecycleInit, [LifecycleInit EXCEPT !.phase = "off"]}

Next ==
    \/ SubmitApply
    \/ FinishApplyRestart
    \/ FinishApplyFailed
    \/ SubmitSearchSave
    \/ FinishSearchSave
    \/ BeginQuit
    \/ StartCsvAppend
    \/ EnqueueSupersedingRemove
    \/ FailCsvAppend
    \/ SwitchSelection
    \/ ArmDeleteEntry
    \/ ArmDeleteList
    \/ ArmReload
    \/ ArmOverwrite
    \/ ClearModals
    \/ Done
    \/ OpenSettings
    \/ EditSettings
    \/ LoadFileError
    \/ WarnOnClose
    \/ RequestClose
    \/ KeepEditing
    \/ DiscardAndClose
    \/ DeliverClose
    \/ ReapWindow
    \/ ApplyEdit
    \/ ApplySaved
    \/ ApplyWriteFailed
    \/ ChangeLiveSetting
    \/ StartLiveWrite
    \/ FinishLiveWrite
    \/ QuitAndCloseSettings
    \/ TakeSaveHandles
    \/ FinishDrain
    \/ LifecycleDone

\* Main-flow scenario uses one successful window and one committed restart
\* edit. It keeps close, live save, restart, and graceful quit interleavings.
FlowEdit ==
    /\ EditSettings
    /\ life'.edit = "dirty" /\ life.live = "idle"

FlowOpen == OpenSettings /\ life.lastId = 0
FlowApplySaved == ApplySaved /\ (life.phase # "running" \/ life'.apply = "restarting")
FlowChangeLive == ChangeLiveSetting /\ life.edit = "clean" /\ life.apply = "idle"

FlowNext ==
    \/ FlowOpen
    \/ FlowEdit
    \/ WarnOnClose
    \/ RequestClose
    \/ KeepEditing
    \/ DiscardAndClose
    \/ DeliverClose
    \/ ApplyEdit
    \/ FlowApplySaved
    \/ FlowChangeLive
    \/ StartLiveWrite
    \/ FinishLiveWrite
    \/ QuitAndCloseSettings
    \/ TakeSaveHandles
    \/ FinishDrain
    \/ LifecycleDone

Spec == Init /\ [][Next]_vars

\* Check the close decision and the two asynchronous boundaries independently
\* of the implementation predicates used by the corresponding actions.
DirtyCloseRequiresDiscard == ~life.unexpectedClose
FileErrorAloneDoesNotWarn == ~life.falseWarning
ApplyInFlightDoesNotWarn == ~life.warnedWhileApplying
NoRestartDuringQuit == ~life.restartDuringQuit
NoImplicitListDraftDiscard == ~life.lostDraft
StaleCloseKeepsCurrentWindow == ~life.staleClosed
NoLiveSaveEscapesQuitDrain == ~life.lateLive /\ (life.phase = "done" => life.live = "idle" /\ life.apply # "saving")

====
