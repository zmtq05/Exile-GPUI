---- MODULE SettingsPersistence ----
(*
 * Formal model of Exile-GPUI's Settings persistence, restart-apply locking,
 * and SearchEdits::ReadyState confirmation modals.
 *
 * 재시작 조건은 bc679617와 대조했다.
 *   - crates/app/src/ui/settings_window/{mod,sections}.rs (SettingsStore, update_live)
 *   - crates/app/src/ui/settings_window/persistence.rs (apply_live, save_pending, begin_quit, submit_apply, submit_search_save)
 *   - crates/app/src/ui/settings_edit/{apply,state,datapack_row}.rs (can_apply, has_unsaved_settings)
 *   - crates/app/src/ui/settings_edit/search/actions.rs (SearchEdits modals)
 *   - crates/app/src/ui/settings_edit/search/render/tree.rs and search/render.rs (panel visibility)
 *)
EXTENDS Naturals

VARIABLE life

VARIABLES
    \* SettingsStore apply / search save concurrency
    application,        \* 설정 적용 작업 또는 재시작 요청. 종료 때 회수한 작업도 완료까지 센다.
    search_saving,      \* SettingsStore.search_saving.is_some()
    quitting,           \* SettingsStore.quitting
    \* SearchEdits::ReadyState panel selection & confirmation modals
    selected_kind,      \* "list" | "entry" (render/tree.rs editor shows entry OR list panel)
    confirm_reload,     \* ready.prompt = Some(Prompt::Reload) (footer button visible in both panels)
    confirm_overwrite   \* ready.prompt = Some(Prompt::Overwrite) (footer button visible when stale)

persistenceVars == <<application, search_saving, quitting,
          selected_kind, confirm_reload, confirm_overwrite>>

TypeOK ==
    /\ application \in {"idle", "saving", "restarting"}
    /\ search_saving \in BOOLEAN
    /\ quitting \in BOOLEAN
    /\ selected_kind \in {"list", "entry"}
    /\ confirm_reload \in BOOLEAN
    /\ confirm_overwrite \in BOOLEAN

PersistenceInit ==
    /\ application = "idle"
    /\ search_saving = FALSE
    /\ quitting = FALSE
    /\ selected_kind = "entry"
    /\ confirm_reload = FALSE
    /\ confirm_overwrite = FALSE

\* SettingsStore::busy는 적용과 검색 저장을 동시에 받지 않는다.

SubmitApply ==
    /\ life.phase = "off"
    /\ UNCHANGED life
    /\ application = "idle"
    /\ ~search_saving
    /\ ~quitting
    /\ application' = "saving"
    /\ UNCHANGED <<search_saving, quitting, selected_kind, confirm_reload, confirm_overwrite>>

FinishApplyRestart ==
    /\ life.phase = "off"
    /\ UNCHANGED life
    /\ application = "saving"
    /\ ~quitting
    /\ application' = "restarting"
    /\ UNCHANGED <<search_saving, quitting, selected_kind, confirm_reload, confirm_overwrite>>

\* 재시작이 없는 성공과 저장 실패는 이 투영에서 같은 상태다.
FinishApply ==
    /\ life.phase = "off"
    /\ UNCHANGED life
    /\ application = "saving"
    /\ application' = "idle"
    /\ UNCHANGED <<search_saving, quitting, selected_kind, confirm_reload, confirm_overwrite>>

SubmitSearchSave ==
    /\ life.phase = "off"
    /\ UNCHANGED life
    /\ ~search_saving
    /\ ~quitting
    /\ application = "idle"
    /\ search_saving' = TRUE
    /\ UNCHANGED <<application, quitting, selected_kind, confirm_reload, confirm_overwrite>>

FinishSearchSave ==
    /\ life.phase = "off"
    /\ UNCHANGED life
    /\ search_saving
    /\ search_saving' = FALSE
    /\ UNCHANGED <<application, quitting, selected_kind, confirm_reload, confirm_overwrite>>

BeginQuit ==
    /\ life.phase = "off"
    /\ UNCHANGED life
    /\ ~quitting
    /\ quitting' = TRUE
    /\ UNCHANGED <<application, search_saving, selected_kind, confirm_reload, confirm_overwrite>>

\* --- SearchEdits::ReadyState confirmation modals (search/actions.rs) ---

\* search_action takes ready.prompt first, so switching between list and entry clears it
SwitchSelection ==
    /\ life.phase = "off"
    /\ UNCHANGED life
    /\ selected_kind' = IF selected_kind = "entry" THEN "list" ELSE "entry"
    /\ confirm_reload' = FALSE
    /\ confirm_overwrite' = FALSE
    /\ UNCHANGED <<application, search_saving, quitting>>

\* Footer "다시 불러오기" button (render.rs -> search_action, Action::Reload):
ArmReload ==
    /\ life.phase = "off"
    /\ UNCHANGED life
    /\ ~confirm_reload
    /\ confirm_reload' = TRUE
    /\ confirm_overwrite' = FALSE
    /\ UNCHANGED <<application, search_saving, quitting, selected_kind>>

\* Footer "덮어쓰기" button (render.rs -> search_action, Action::Overwrite):
ArmOverwrite ==
    /\ life.phase = "off"
    /\ UNCHANGED life
    /\ ~confirm_overwrite
    /\ confirm_overwrite' = TRUE
    /\ confirm_reload' = FALSE
    /\ UNCHANGED <<application, search_saving, quitting, selected_kind>>

ClearModals ==
    /\ life.phase = "off"
    /\ UNCHANGED life
    /\ (confirm_reload \/ confirm_overwrite)
    /\ confirm_reload' = FALSE
    /\ confirm_overwrite' = FALSE
    /\ UNCHANGED <<application, search_saving, quitting, selected_kind>>

Done ==
    /\ life.phase = "off"
    /\ UNCHANGED life
    /\ quitting /\ application # "saving" /\ ~search_saving
    /\ UNCHANGED persistenceVars

vars == <<application, search_saving, quitting,
          selected_kind, confirm_reload, confirm_overwrite,
          life>>

\* --- Invariants ---

NoSearchSaveStartedWhileRestarting ==
    application = "restarting" => ~search_saving

NoConcurrentApplyAndSearchSave ==
    ~(application = "saving" /\ search_saving)

ModalCount ==
    (IF confirm_reload THEN 1 ELSE 0)
    + (IF confirm_overwrite THEN 1 ELSE 0)

AtMostOneSearchModal ==
    ModalCount <= 1


\* Window, close event, and shutdown projection. Two doors, one pending close
\* event, and one representative edit at a time. Jobs retain their identity
\* until completion even after begin_quit has taken their Task handles.
LifecycleInit ==
    [phase |-> "running", id |-> 0, lastId |-> 0, closeId |-> 0,
     edit |-> "clean", armed |-> FALSE, apply |-> "idle",
     retained |-> FALSE, searchOwner |-> 0, live |-> "idle", watchedLive |-> FALSE,
     lateLive |-> FALSE, lostDraft |-> FALSE, staleClosed |-> FALSE,
     unexpectedClose |-> FALSE, falseWarning |-> FALSE, restartDuringQuit |-> FALSE,
     externalRestart |-> FALSE, warnedWhileApplying |-> FALSE]

LifecycleTypeOK ==
    /\ life.phase \in {"off", "running", "draining", "done"}
    /\ life.id \in 0..2
    /\ life.lastId \in 0..2
    /\ life.closeId \in 0..2
    /\ life.edit \in {"clean", "dirty", "invalid", "fileError", "listDraft", "searchDirty"}
    /\ life.armed \in BOOLEAN
    /\ life.apply \in {"idle", "saving", "restarting"}
    /\ life.live \in {"idle", "queued", "writing", "writingQueued"}
    /\ life.retained \in BOOLEAN
    /\ life.searchOwner \in 0..2
    /\ life.watchedLive \in BOOLEAN
    /\ life.lateLive \in BOOLEAN
    /\ life.lostDraft \in BOOLEAN
    /\ life.staleClosed \in BOOLEAN
    /\ life.unexpectedClose \in BOOLEAN
    /\ life.falseWarning \in BOOLEAN
    /\ life.restartDuringQuit \in BOOLEAN
    /\ life.externalRestart \in BOOLEAN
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
\* consumes Settings(id, SettingsEvent::Close). A single message bounds this queue projection.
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

\* 검색 작업은 저장소가 소유한다. 작업을 시작한 창이 사라져도 새 창에서는 저장 중이다.
StartWindowSearchSave ==
    /\ CanEdit /\ life.edit = "searchDirty" /\ life.searchOwner = 0 /\ life.apply = "idle"
    /\ UNCHANGED persistenceVars
    /\ life' = [life EXCEPT !.searchOwner = life.id]

FinishWindowSearchSave ==
    /\ life.searchOwner # 0
    /\ UNCHANGED persistenceVars
    /\ \E ok \in BOOLEAN:
        life' = [life EXCEPT !.searchOwner = 0,
                 !.edit = IF ok /\ life.id = life.searchOwner THEN "clean" ELSE @]

ApplyEdit ==
    /\ life.searchOwner = 0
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

RevertFailedApply ==
    /\ CanEdit /\ life.apply = "idle" /\ life.retained
    /\ UNCHANGED persistenceVars
    /\ life' = [life EXCEPT !.retained = FALSE, !.edit = "clean", !.armed = FALSE]

ApplyWriteFailed ==
    /\ life.phase # "off"
    /\ UNCHANGED persistenceVars
    /\ life.apply = "saving"
    /\ life' = [life EXCEPT !.apply = "idle"]

\* 전체 검사에서는 창이 없어도 저장소로 늦은 입력을 보낼 수 있다.
\* 새 요청이 나타나면 쓰기 중인 버전과 달라진다. 값을 되돌린 경우도 마찬가지다.
ChangeLiveSetting ==
    /\ life.phase # "off"
    /\ UNCHANGED persistenceVars
    /\ life.phase = "running"  \* apply_live의 종료 검사
    /\ life' = [life EXCEPT !.live = IF life.live = "writing" \/ life.live = "writingQueued"
                                    THEN "writingQueued" ELSE "queued",
                 !.lateLive = life.lateLive \/ life.phase # "running"]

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

\* begin_quit은 첫 대기 전에 입력을 막고 작업을 회수한다. 이어서 설정 창을 닫는다.
Draining == [life EXCEPT !.phase = "draining", !.id = 0, !.armed = FALSE,
                       !.watchedLive = life.live # "idle"]

QuitAndCloseSettings ==
    /\ life.phase # "off"
    /\ UNCHANGED persistenceVars
    /\ life.phase = "running"
    /\ life' = Draining

\* 수동 재시작과 게임 전환은 입력을 처리할 때 열린 창이나 창을 닫은 뒤의 저장소를 본다.
ExternalRestart ==
    /\ UNCHANGED persistenceVars
    /\ life.phase = "running"
    /\ life.apply = "idle"
    /\ life.searchOwner = 0
    /\ ~life.retained /\ (life.id = 0 \/ ~CloseBlocked)
    /\ life' = [Draining EXCEPT !.externalRestart = TRUE,
                 !.edit = IF life.id = 0 THEN "clean" ELSE life.edit]

FinishDrain ==
    /\ life.phase # "off"
    /\ UNCHANGED persistenceVars
    /\ life.phase = "draining" /\ ~life.watchedLive /\ life.apply # "saving"
    /\ life.searchOwner = 0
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
    \/ FinishApply
    \/ SubmitSearchSave
    \/ FinishSearchSave
    \/ BeginQuit
    \/ SwitchSelection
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
    \/ StartWindowSearchSave
    \/ FinishWindowSearchSave
    \/ ApplyEdit
    \/ ApplySaved
    \/ ApplyWriteFailed
    \/ RevertFailedApply
    \/ ChangeLiveSetting
    \/ StartLiveWrite
    \/ FinishLiveWrite
    \/ QuitAndCloseSettings
    \/ ExternalRestart
    \/ FinishDrain
    \/ LifecycleDone

\* Main-flow scenario uses one successful window and one committed restart
\* edit. It keeps close, live save, restart, and graceful quit interleavings.
FlowEdit ==
    /\ EditSettings
    /\ life'.edit = "dirty" /\ life.live = "idle"

FlowOpen == OpenSettings /\ life.lastId = 0
FlowApplySaved == ApplySaved /\ (life.phase # "running" \/ life'.apply = "restarting")
FlowChangeLive == CanEdit /\ ChangeLiveSetting /\ life.edit = "clean" /\ life.apply = "idle"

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
    \/ FinishDrain
    \/ LifecycleDone

Spec == Init /\ [][Next]_vars

\* Check the close decision and the two asynchronous boundaries independently
\* of the implementation predicates used by the corresponding actions.
DirtyCloseRequiresDiscard == ~life.unexpectedClose
FileErrorAloneDoesNotWarn == ~life.falseWarning
ApplyInFlightDoesNotWarn == ~life.warnedWhileApplying
NoRestartDuringQuit == ~life.restartDuringQuit
SafeExternalRestart ==
    life.externalRestart => (life.searchOwner = 0 /\ life.apply = "idle" /\ ~life.retained /\ life.edit \in {"clean", "fileError"})
NoImplicitListDraftDiscard == ~life.lostDraft
StaleCloseKeepsCurrentWindow == ~life.staleClosed
NoLiveSaveEscapesQuitDrain == ~life.lateLive /\ (life.phase = "done" => life.searchOwner = 0 /\ life.live = "idle" /\ life.apply # "saving")

\* A save that finishes after quit starts cannot request a restart.
ApplyCompletionDoesNotRestartDuringQuit ==
    [][ (quitting \/ life.phase = "draining") =>
        (/\ (application' = "restarting" => application = "restarting")
         /\ (life'.apply = "restarting" => life.apply = "restarting"))
    ]_vars

\* Quit takes the pending jobs and rejects new search saves.
NoSearchSubmissionAfterQuit ==
    [][ (quitting /\ ~search_saving) => ~search_saving' ]_vars

\* A new window gets a fresh ID before any close event can refer to it.
FreshSettingsWindowId ==
    [][ OpenSettings => (life'.id > life.lastId /\ life'.lastId = life'.id) ]_vars

\* A delayed notification must leave the current window in place.
StaleCloseCannotRemoveCurrentWindow ==
    [][ (DeliverClose /\ life.closeId # life.id) => life'.id = life.id ]_vars

\* A user must be able to bring up the discard warning for a protected draft.
ArmsCloseWarning == WarnOnClose /\ life'.armed

ProtectedDraftCanShowCloseWarning ==
    (/\ life.phase = "running"
     /\ life.id # 0
     /\ life.closeId # life.id
     /\ ~life.armed
     /\ (\/ (life.edit \in {"dirty", "invalid"} /\ life.apply = "idle")
         \/ life.edit \in {"listDraft", "searchDirty"}))
    => ENABLED ArmsCloseWarning

\* Search save completion must leave edits in another window alone.
SearchCompletionPreservesOtherWindowDraft ==
    [][ (FinishWindowSearchSave /\ life.searchOwner # life.id)
        => life'.edit = life.edit ]_vars

\* An in-flight apply keeps its submitted draft even if the window closes.
SavingApplyRetainsSubmittedDraft ==
    life.apply = "saving" => life.retained

\* The coordinator closes the settings window before waiting for shutdown.
SettingsClosedForDrain ==
    life.phase \in {"draining", "done"} => life.id = 0

====
