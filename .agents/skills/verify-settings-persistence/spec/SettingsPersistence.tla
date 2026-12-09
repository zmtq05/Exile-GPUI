---- MODULE SettingsPersistence ----
(*
 * Formal model of Exile-GPUI's Settings persistence, restart-apply locking,
 * SaveQueue CSV barrier, and SearchEdits::ReadyState confirmation modals.
 *
 * Synced to HEAD d175a05 (plus uncommitted working tree):
 *   - crates/app/src/ui/settings_window/mod.rs:132-155 (UiSettings, SaveState)
 *   - crates/app/src/ui/settings_window/persistence.rs:18-235 (submit_apply, submit_search_save)
 *   - crates/app/src/ui/settings_edit/apply.rs:14-43 (can_apply -> search_blocks_apply)
 *   - crates/app/src/ui/settings_edit/search/mod.rs:884-962, 1076-1186 (SearchEdits modals)
 *   - crates/app/src/ui/settings_edit/search/render.rs:725-860, 1324-1341 (panel visibility)
 *   - crates/app/src/save_queue.rs:147-284 (SaveQueue::Pending, csv_barrier)
 *)
EXTENDS Naturals

VARIABLES
    \* UiSettings apply / search save concurrency
    applying,           \* UiSettings.applying (TRUE while writing OR after RestartStarted)
    apply_task,         \* UiSettings.apply_task.is_some()
    search_saving,      \* UiSettings.search_saving.is_some()
    quitting,           \* UiSettings.quitting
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

vars == <<applying, apply_task, search_saving, quitting,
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

Init ==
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

\* --- UiSettings apply / search_saving transitions (apply.rs:28 & persistence.rs:128-234) ---

SubmitApply ==
    /\ ~applying
    /\ ~search_saving     \* guarded by SettingsWindow::search_blocks_apply (apply.rs:28)
    /\ ~quitting
    /\ applying' = TRUE
    /\ apply_task' = TRUE
    /\ UNCHANGED <<search_saving, quitting, csv_gen, csv_inflight_gen, csv_barrier_gen,
                   csv_resurrected, selected_kind, confirm_del_list, confirm_del_entry,
                   confirm_reload, confirm_overwrite>>

FinishApplyRestart ==
    /\ apply_task
    /\ ~quitting
    /\ apply_task' = FALSE
    /\ applying' = TRUE   \* persistence.rs:225 keeps applying=TRUE on RestartStarted
    /\ UNCHANGED <<search_saving, quitting, csv_gen, csv_inflight_gen, csv_barrier_gen,
                   csv_resurrected, selected_kind, confirm_del_list, confirm_del_entry,
                   confirm_reload, confirm_overwrite>>

FinishApplyFailed ==
    /\ apply_task
    /\ apply_task' = FALSE
    /\ applying' = FALSE
    /\ UNCHANGED <<search_saving, quitting, csv_gen, csv_inflight_gen, csv_barrier_gen,
                   csv_resurrected, selected_kind, confirm_del_list, confirm_del_entry,
                   confirm_reload, confirm_overwrite>>

SubmitSearchSave ==
    /\ ~search_saving
    /\ ~quitting
    /\ ~applying
    /\ search_saving' = TRUE
    /\ UNCHANGED <<applying, apply_task, quitting, csv_gen, csv_inflight_gen, csv_barrier_gen,
                   csv_resurrected, selected_kind, confirm_del_list, confirm_del_entry,
                   confirm_reload, confirm_overwrite>>

FinishSearchSave ==
    /\ search_saving
    /\ search_saving' = FALSE
    /\ UNCHANGED <<applying, apply_task, quitting, csv_gen, csv_inflight_gen, csv_barrier_gen,
                   csv_resurrected, selected_kind, confirm_del_list, confirm_del_entry,
                   confirm_reload, confirm_overwrite>>

BeginQuit ==
    /\ ~quitting
    /\ quitting' = TRUE
    /\ UNCHANGED <<applying, apply_task, search_saving, csv_gen, csv_inflight_gen, csv_barrier_gen,
                   csv_resurrected, selected_kind, confirm_del_list, confirm_del_entry,
                   confirm_reload, confirm_overwrite>>

\* --- SaveQueue AppendCsv vs Remove barrier (save_queue.rs:237-263) ---

StartCsvAppend ==
    /\ csv_inflight_gen = 0
    /\ csv_gen < 2
    /\ csv_gen' = csv_gen + 1
    /\ csv_inflight_gen' = csv_gen + 1
    /\ UNCHANGED <<applying, apply_task, search_saving, quitting, csv_barrier_gen,
                   csv_resurrected, selected_kind, confirm_del_list, confirm_del_entry,
                   confirm_reload, confirm_overwrite>>

EnqueueSupersedingRemove ==
    /\ csv_gen < 2
    /\ csv_gen' = csv_gen + 1
    /\ csv_barrier_gen' = csv_gen + 1
    /\ UNCHANGED <<applying, apply_task, search_saving, quitting, csv_inflight_gen,
                   csv_resurrected, selected_kind, confirm_del_list, confirm_del_entry,
                   confirm_reload, confirm_overwrite>>

FailCsvAppend ==
    /\ csv_inflight_gen > 0
    /\ csv_inflight_gen' = 0
    /\ csv_resurrected' = IF (csv_barrier_gen > csv_inflight_gen) THEN FALSE ELSE csv_resurrected
    /\ UNCHANGED <<applying, apply_task, search_saving, quitting, csv_gen, csv_barrier_gen,
                   selected_kind, confirm_del_list, confirm_del_entry, confirm_reload, confirm_overwrite>>

\* --- SearchEdits::ReadyState confirmation modals (search/mod.rs:657, 884-962, 1076, 1184) ---

\* Switching between list and entry calls rebind_selection (search/mod.rs:657-658)
SwitchSelection ==
    /\ selected_kind' = IF selected_kind = "entry" THEN "list" ELSE "entry"
    /\ confirm_del_list' = FALSE
    /\ confirm_del_entry' = FALSE
    /\ confirm_reload' = FALSE
    /\ confirm_overwrite' = FALSE
    /\ UNCHANGED <<applying, apply_task, search_saving, quitting, csv_gen, csv_inflight_gen,
                   csv_barrier_gen, csv_resurrected>>

\* Entry panel "항목 삭제" button (render.rs:757 -> search/mod.rs:885, 1079-1081)
ArmDeleteEntry ==
    /\ selected_kind = "entry"
    /\ ~confirm_del_entry
    /\ confirm_del_entry' = TRUE
    /\ confirm_del_list' = FALSE
    /\ confirm_reload' = FALSE
    /\ confirm_overwrite' = FALSE
    /\ UNCHANGED <<applying, apply_task, search_saving, quitting, csv_gen, csv_inflight_gen,
                   csv_barrier_gen, csv_resurrected, selected_kind>>

\* List panel "목록 삭제" button (render.rs:842 -> search/mod.rs:885, 1189-1191)
ArmDeleteList ==
    /\ selected_kind = "list"
    /\ ~confirm_del_list
    /\ confirm_del_list' = TRUE
    /\ confirm_del_entry' = FALSE
    /\ confirm_reload' = FALSE
    /\ confirm_overwrite' = FALSE
    /\ UNCHANGED <<applying, apply_task, search_saving, quitting, csv_gen, csv_inflight_gen,
                   csv_barrier_gen, csv_resurrected, selected_kind>>

\* Footer "다시 불러오기" button (render.rs:1324 -> search/mod.rs:931-933):
\* Clears both confirm_delete_list and confirm_delete_entry.
ArmReload ==
    /\ ~confirm_reload
    /\ confirm_reload' = TRUE
    /\ confirm_del_list' = FALSE
    /\ confirm_del_entry' = FALSE
    /\ confirm_overwrite' = FALSE
    /\ UNCHANGED <<applying, apply_task, search_saving, quitting, csv_gen, csv_inflight_gen,
                   csv_barrier_gen, csv_resurrected, selected_kind>>

\* Footer "덮어쓰기" button (render.rs:1341 -> search/mod.rs:958-960):
\* Clears both confirm_delete_list and confirm_delete_entry.
ArmOverwrite ==
    /\ ~confirm_overwrite
    /\ confirm_overwrite' = TRUE
    /\ confirm_del_list' = FALSE
    /\ confirm_del_entry' = FALSE
    /\ confirm_reload' = FALSE
    /\ UNCHANGED <<applying, apply_task, search_saving, quitting, csv_gen, csv_inflight_gen,
                   csv_barrier_gen, csv_resurrected, selected_kind>>

ClearModals ==
    /\ (confirm_del_list \/ confirm_del_entry \/ confirm_reload \/ confirm_overwrite)
    /\ confirm_del_list' = FALSE
    /\ confirm_del_entry' = FALSE
    /\ confirm_reload' = FALSE
    /\ confirm_overwrite' = FALSE
    /\ UNCHANGED <<applying, apply_task, search_saving, quitting, csv_gen, csv_inflight_gen,
                   csv_barrier_gen, csv_resurrected, selected_kind>>

Done ==
    /\ quitting /\ ~apply_task /\ ~search_saving /\ csv_inflight_gen = 0
    /\ UNCHANGED vars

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

Spec == Init /\ [][Next]_vars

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

====
