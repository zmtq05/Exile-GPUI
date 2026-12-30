---- MODULE SettingsPersistence ----
(*
 * Formal model of Exile-GPUI's settings persistence: immediate saves owned by
 * SettingsStore, restart apply, search-list saves, the close warning, quit
 * draining, and the hold that discards unsaved search edits.
 *
 *   - crates/app/src/ui/character_settings.rs, settings_window/timer_list.rs (닫기 전 제출과 미등록 입력)
 *   - crates/app/src/ui/settings_window/{mod,qol,exit,map_notes}.rs (request_close, warn_before_close, has_unsaved_edits, blocks_exit, has_retained_input, discard_and_close)
 *   - crates/app/src/ui/settings_window/persistence.rs (commit, save_finished, use_file_list, withdraw_typing, commit_search, save_search_pending, apply_live, begin_quit)
 *   - crates/app/src/ui/settings_window/{messages,page_hold,frame}.rs (닫기 경고, 길게 누르기)
 *   - crates/app/src/ui/settings_edit/{state,apply,datapack_row}.rs (commit_edits, sync, can_restart, revert_edits)
 *   - crates/app/src/ui/settings_edit/search/{mod,actions,render}.rs (commit_search_edits, save_finished, footer)
 *   - crates/app/src/app/settings_door.rs, app/coordinator/{lifecycle,tray,panels,attachment,menu/commands}.rs
 *)
EXTENDS Naturals

VARIABLE life

VARIABLES
    search_unsaved,     \* SearchEdits::has_unsaved_changes
    hold_target,        \* SettingsWindow.page_hold의 대상. 하나만 담는다.
    hold_ripe,          \* HOLD_DURATION만큼 눌렀는지
    short_discard       \* 길게 누르지 않고 저장하지 않은 편집을 버렸는지

holdVars == <<search_unsaved, hold_target, hold_ripe, short_discard>>

vars == <<search_unsaved, hold_target, hold_ripe, short_discard, life>>

TypeOK ==
    /\ search_unsaved \in BOOLEAN
    /\ hold_target \in {"none", "reload", "revert"}
    /\ hold_ripe \in BOOLEAN
    /\ short_discard \in BOOLEAN

HoldInit ==
    /\ search_unsaved = FALSE
    /\ hold_target = "none"
    /\ hold_ripe = FALSE
    /\ short_discard = FALSE

\* --- 정규식 화면의 `다시 읽기`와 `처음으로 되돌리기` (search/render.rs의 footer, page_hold.rs) ---

HoldView == life.phase = "off" /\ UNCHANGED life

\* 오류, 저장 단추 대기, 바깥 변경 때문에 바로 저장하지 못한 편집이 생긴다.
SearchEditBlocked ==
    /\ HoldView
    /\ ~search_unsaved
    /\ search_unsaved' = TRUE
    /\ UNCHANGED <<hold_target, hold_ripe, short_discard>>

\* 편집을 고쳐 저장을 맡긴다. 단추가 보통 단추로 바뀌어도 이미 시작한 누르기는 남을 수 있다.
SearchEditSettled ==
    /\ HoldView
    /\ search_unsaved
    /\ search_unsaved' = FALSE
    /\ UNCHANGED <<hold_target, hold_ripe, short_discard>>

PressHold ==
    /\ HoldView
    /\ search_unsaved
    /\ hold_target' \in {"reload", "revert"}
    /\ hold_ripe' = FALSE
    /\ UNCHANGED <<search_unsaved, short_discard>>

HoldLongEnough ==
    /\ HoldView
    /\ hold_target # "none" /\ ~hold_ripe
    /\ hold_ripe' = TRUE
    /\ UNCHANGED <<search_unsaved, hold_target, short_discard>>

\* HoldConfirm::release는 충분히 누른 때만 Confirmed를 낸다.
ReleaseHold(valid) ==
    /\ HoldView
    /\ hold_target # "none"
    /\ LET confirmed == hold_ripe /\ valid
       IN /\ search_unsaved' = (search_unsaved /\ ~confirmed)
          /\ short_discard' = (short_discard \/ (search_unsaved /\ confirmed /\ ~hold_ripe))
    /\ hold_target' = "none"
    /\ hold_ripe' = FALSE

\* 포인터가 벗어나거나, 창이 비활성화되거나, 다른 페이지로 간다.
CancelHold ==
    /\ HoldView
    /\ hold_target # "none"
    /\ hold_target' = "none"
    /\ hold_ripe' = FALSE
    /\ UNCHANGED <<search_unsaved, short_discard>>

\* 버릴 편집이 없을 때만 한 번 누르는 단추를 보인다.
ClickDiscard ==
    /\ HoldView
    /\ ~search_unsaved
    /\ search_unsaved' = FALSE
    /\ short_discard' = (short_discard \/ search_unsaved)
    /\ UNCHANGED <<hold_target, hold_ripe>>

UnsavedSearchDiscardNeedsHold == ~short_discard
CheckRelease ==
    [][ life.phase = "off" /\ hold_target # "none" =>
        /\ ReleaseHold(FALSE) => search_unsaved' = search_unsaved
        /\ ReleaseHold(TRUE) => search_unsaved' = (search_unsaved /\ ~hold_ripe)
        /\ CancelHold => search_unsaved' = search_unsaved ]_vars

\* --- 창, 저장소, 종료 ---
\*
\* 창 두 개와 대기 중인 닫기 요청 하나를 다룬다. `edit`은 저장소에 맡기지 못해 창에만 있는 편집이다.
\* `apply`는 ApplyState이고 `unsaved`는 store.draft.seen # store.draft.to다. begin_quit이 가져간 저장 작업도 끝날 때까지
\* 진행 중으로 센다.
SearchModes == {"Overwrite", "IfUnchangedBytes", "IfUnchangedNone"}
LifecycleInit ==
    [phase |-> "running", detail |-> [kind |-> "none"], id |-> 0, lastId |-> 0, closeId |-> 0,
     edit |-> "clean", armed |-> FALSE,
     apply |-> "idle", restart |-> FALSE, next |-> "none", unsaved |-> FALSE,
     runningSynced |-> TRUE, signal |-> "none", source |-> "none", openAtDelivery |-> FALSE,
     readAt |-> 0, savedAt |-> 0, retryMode |-> "none",
     note |-> "saved",
     notes |-> [active |-> FALSE, count |-> 0, rev |-> 0, ok |-> FALSE],
     restartDraft |-> FALSE, restartOwed |-> FALSE,
     search |-> "none", searchNext |-> "none", searchFailMode |-> "none", searchUnsaved |-> FALSE,
     live |-> "idle", watchedLive |-> FALSE,
     lateLive |-> FALSE, lostDraft |-> FALSE,
     staleClosed |-> FALSE, stalePreserved |-> FALSE,
     unexpectedClose |-> FALSE, falseWarning |-> FALSE, restartDuringQuit |-> FALSE,
     autoExit |-> FALSE, externalRestart |-> FALSE, gameSwitch |-> FALSE, warnedWhileApplying |-> FALSE]

LifecycleTypeOK ==
    /\ life.phase \in {"off", "running", "draining", "done"}
    /\ life.id \in 0..2
    /\ life.lastId \in 0..2
    /\ life.closeId \in 0..2
    /\ life.edit \in {"clean", "restartValue", "invalid", "fileError", "listDraft", "quickNote", "finderInput", "offDraft", "searchDirty"}
    /\ life.armed \in BOOLEAN
    /\ life.apply \in {"idle", "typing", "saving", "failed", "restarting", "restartFailed"}
    /\ life.restart \in BOOLEAN        \* ApplyState::Saving.restart.is_some()
    /\ life.note \in {"pending", "failed", "saved"}
    /\ life.runningSynced \in BOOLEAN
    /\ life.source \in {"none", "settings", "live", "searchError", "searchStale", "saved"}
    /\ life.signal \in {"none", "ApplySaveFailed", "SearchSaved", "installed", "ignored",
                       "reloaded", "inWindow", "settings-save-error", "Applied", "RestartFailed"}
    /\ life.openAtDelivery \in BOOLEAN /\ life.readAt \in 0..2 /\ life.savedAt \in 0..1
    /\ life.retryMode \in SearchModes \cup {"none"}
    /\ life.next \in {"none", "now", "typing"}  \* 저장하는 동안 맡은 편집과 그 종류
    /\ life.unsaved \in BOOLEAN
    /\ life.restartDraft \in BOOLEAN   \* ApplyState::SaveFailed.restart_draft.is_some()
    /\ life.restartOwed \in BOOLEAN    \* 재시작하려고 맡긴 폴더가 아직 저장되지 않았는지
    /\ life.search \in {"none", "typing", "writing"}  \* SettingsStore.search_save
    /\ life.searchNext \in {"none", "now", "typing"}  \* 쓰는 동안 새로 맡은 search_pending
    /\ life.searchFailMode \in SearchModes \cup {"none"}   \* SettingsStore.search_failed.is_some()
    /\ life.searchUnsaved \in BOOLEAN  \* 맡긴 검색 목록이 아직 저장되지 않았는지
    /\ life.live \in {"idle", "queued", "writing", "writingQueued", "failed"}
    /\ life.watchedLive \in BOOLEAN
    /\ life.lateLive \in BOOLEAN
    /\ life.lostDraft \in BOOLEAN
    /\ life.staleClosed \in BOOLEAN
    /\ life.stalePreserved \in BOOLEAN
    /\ life.unexpectedClose \in BOOLEAN
    /\ life.falseWarning \in BOOLEAN
    /\ life.restartDuringQuit \in BOOLEAN
    /\ life.autoExit \in BOOLEAN
    /\ life.externalRestart \in BOOLEAN
    /\ life.gameSwitch \in BOOLEAN
    /\ life.warnedWhileApplying \in BOOLEAN

ApplyPending == life.signal \in {"Applied", "RestartFailed"}
Running == life.phase = "running" /\ ~ApplyPending /\ UNCHANGED holdVars
Active == life.phase # "off" /\ ~ApplyPending /\ UNCHANGED holdVars

Interactive == life.phase = "running" /\ life.id # 0
CanEdit == Interactive /\ life.closeId # life.id

\* SettingsStore::is_applying. 재시작하지 않는 저장은 들어가지 않는다.
Applying == (life.apply = "saving" /\ life.restart) \/ life.apply = "restarting"

SearchFailed == life.searchFailMode # "none"

\* SettingsStore::save_failed
SaveFailed == life.apply = "failed" /\ life.unsaved

OpenSettings ==
    /\ Running
    /\ life.id = 0 /\ life.lastId < 2
    /\ life' = [life EXCEPT !.id = life.lastId + 1, !.lastId = life.lastId + 1,
                 !.edit = IF life.restartDraft THEN "restartValue" ELSE "clean", !.armed = FALSE]

NoteWrite ==
    /\ Running /\ CanEdit /\ life.apply # "restarting"
    /\ life' = [life EXCEPT !.note = "pending"]
InputDuringRestartSave ==
    /\ Running /\ CanEdit /\ life.apply = "saving" /\ life.restart
    /\ life.edit = "clean"
    /\ \E edit \in {"listDraft", "quickNote", "finderInput"}: life' = [life EXCEPT !.edit = edit]
NoteDone ==
    /\ Running /\ life.note = "pending"
    /\ \E result \in {"saved", "failed"}:
         life' = [life EXCEPT !.note = result]

\* 바로 저장할 수 없는 편집. 재시작이 필요한 폴더, 잘못된 글, 추가 전 입력, 저장하지 못하는 검색 편집이다.
\* offDraft는 입력한 뒤 기능을 꺼서 칸에 남은 글이다. 닫기와 직접 재시작은 막지 않는다.
EditSettings ==
    /\ Running
    /\ CanEdit /\ ~Applying /\ life.edit = "clean"
    /\ \E edit \in {"restartValue", "invalid", "listDraft", "quickNote", "finderInput", "offDraft", "searchDirty"}:
        life' = [life EXCEPT !.edit = edit]

\* 값을 직접 고치거나 추가 전 입력을 비운다.
ResolveEdit ==
    /\ Running
    /\ CanEdit /\ ~Applying /\ ~life.restartDraft
    /\ life.edit \in {"restartValue", "invalid", "listDraft", "quickNote", "finderInput", "offDraft", "searchDirty"}
    /\ life' = [life EXCEPT !.edit = "clean", !.restartOwed = FALSE]

\* 저장하지 못한 폴더를 고치면 commit_edits가 forget_restart_draft를 부른다.
EditFailedRestartValue ==
    /\ Running
    /\ CanEdit /\ life.restartDraft /\ life.edit = "restartValue"
    /\ \E edit \in {"clean", "restartValue"}:
        life' = [life EXCEPT !.edit = edit, !.restartDraft = FALSE, !.restartOwed = FALSE,
                     !.apply = IF SaveFailed THEN "failed" ELSE "idle"]

LoadFileError ==
    /\ Running
    /\ CanEdit /\ life.edit = "clean" /\ ~Applying
    /\ life' = [life EXCEPT !.edit = "fileError"]

\* --- 설정 저장 ---

\* SettingsStore::commit의 Now와 Typing. 창을 닫은 뒤 늦게 부른 요청도 quitting 검사로 막는다.
CommitSetting ==
    /\ life.phase # "off" /\ UNCHANGED holdVars
    /\ CanEdit \/ life.phase = "draining"
    /\ life.phase = "running"  \* commit의 quitting 검사
    /\ ~Applying
    /\ \E kind \in {"now", "typing"}:
        life' = [life EXCEPT !.unsaved = TRUE, !.restartDraft = FALSE,
                     !.next = IF life.apply = "saving" THEN kind ELSE "none",
                     !.apply = IF life.apply = "saving" \/ kind = "now" THEN "saving" ELSE "typing",
                     !.restart = FALSE]

RebaseDraft ==
    /\ Running /\ CanEdit /\ life.apply = "typing" /\ life.unsaved
    /\ UNCHANGED life

\* TYPING_PAUSE 뒤 start_save
TypingPause ==
    /\ Running
    /\ life.apply = "typing"
    /\ life' = [life EXCEPT !.apply = "saving", !.restart = FALSE, !.next = "none"]

\* 치던 칸의 글이 잘못되면 withdraw_typing이 아직 쓰지 않은 앞부분만 거두고, 글은 창에 남는다.
\* 다른 칸의 편집(others)이 남아 있으면 저장은 예정대로 간다. 쓰기 시작한 값은 거두지 않는다.
WithdrawTyping ==
    /\ Running
    /\ CanEdit /\ ~Applying /\ life.edit = "clean"
    /\ life.apply = "typing" \/ (life.apply = "saving" /\ life.next # "none")
    /\ \E others \in BOOLEAN:
        life' = [life EXCEPT !.edit = "invalid",
                     !.unsaved = life.apply = "saving" \/ others,
                     !.next = IF others THEN @ ELSE "none",
                     !.apply = IF @ = "typing" /\ ~others THEN "idle" ELSE @]

\* restart_to_apply는 can_restart를 다시 확인하고, commit은 즉시 반영 설정이나 검색 목록의 저장이 끝나지 않았거나 실패하면 거절한다.
\* 재시작에 실패한 뒤에는 고친 값이 없어도 다시 누를 수 있다.
ApplyEdit ==
    /\ Running
    /\ CanEdit /\ ~Applying
    /\ life.edit \in {"restartValue", "clean"} /\ life.note = "saved"
    /\ ~SearchFailed /\ life.live = "idle"
    /\ life.search = "none"
    /\ life' = [life EXCEPT !.edit = "clean", !.unsaved = TRUE, !.restartDraft = FALSE,
                     !.restartOwed = life.restartOwed \/ life.edit = "restartValue",
                     !.next = IF life.apply = "saving" THEN "now" ELSE "none",
                     !.apply = "saving", !.restart = TRUE]

\* save_finished의 Ok. 저장하는 동안 새 편집을 맡았으면 재시작하지 않고 이어서 저장한다.
ApplySaved ==
    /\ Active
    /\ life.apply = "saving"
    /\ IF life.next = "none"
       THEN \E result \in (IF life.restart /\ life.phase = "running" /\ life.live = "idle"
                               /\ life.note = "saved" /\ life.edit \notin {"listDraft", "quickNote", "finderInput"}
                           THEN {"idle", "restarting", "restartFailed"} ELSE {"idle"}):
            life' = [life EXCEPT !.apply = result,
                         !.runningSynced = result # "restarting", !.restart = FALSE,
                         !.signal = CASE result = "restartFailed" -> "RestartFailed"
                                      [] result = "idle" -> "Applied"
                                      [] OTHER -> "none",
                         !.unsaved = FALSE, !.restartOwed = FALSE,
                         !.armed = life.armed /\ result = "idle",
                         !.restartDuringQuit = life.restartDuringQuit \/
                            (result = "restarting" /\ life.phase # "running")]
       ELSE
            \E same \in (IF life.restart \/ life.restartOwed THEN {FALSE} ELSE BOOLEAN):
                life' = [life EXCEPT !.next = "none", !.runningSynced = TRUE, !.signal = "Applied",
                             !.unsaved = life.unsaved /\ ~same,
                             !.apply = IF life.next = "typing" /\ life.phase = "running"
                                       THEN "typing" ELSE "saving"]

\* save_finished의 Ok에 바깥에서 바뀐 목록이 충돌로 남은 경우. 재시작하려던 폴더를 포함해 나머지는
\* 파일에 있다. 재시작하면 목록 편집이 사라지므로 사용자가 고를 때까지 재시작하지 않는다.
ApplySavedExceptList ==
    /\ Active
    /\ life.apply = "saving" /\ life.next = "none" /\ life.unsaved
    /\ life' = [life EXCEPT !.apply = "failed", !.restart = FALSE, !.armed = FALSE,
                     !.unsaved = TRUE, !.restartOwed = FALSE,
                     !.runningSynced = TRUE, !.signal = "Applied"]

\* save_finished의 Err. 새 편집을 맡았으면 이어서 다시 저장한다. 재시작하려던 값은 저장소가 맡지 않고
\* 창에 돌려준다. 종료 중에는 상태를 이미 넘겼으므로 돌려줄 창이 없다.
ApplyWriteFailed ==
    /\ Active
    /\ life.apply = "saving"
    /\ IF life.next # "none"
       THEN life' = [life EXCEPT !.next = "none",
                         !.apply = IF life.next = "typing" /\ life.phase = "running"
                                   THEN "typing" ELSE "saving"]
       ELSE LET returned == life.restart /\ life.phase = "running"
            IN \E unsaved \in (IF returned THEN BOOLEAN ELSE {life.unsaved}):
                life' = [life EXCEPT !.apply = "failed", !.restart = FALSE, !.armed = FALSE,
                             !.unsaved = unsaved,
                             !.restartDraft = returned /\ life.restartOwed,
                             !.edit = IF returned /\ life.restartOwed /\ life.id # 0
                                      THEN "restartValue" ELSE @]

\* retry_save. 저장소는 재시작하려던 값을 놓지만 창에는 남아 있다.
RetrySave ==
    /\ Running
    /\ CanEdit /\ SaveFailed
    /\ life' = [life EXCEPT !.apply = "saving", !.restart = FALSE, !.next = "none",
                     !.restartDraft = FALSE]

\* use_file_list는 충돌한 목록의 초안만 버린다. 다른 초안과 재시작하려던 값은 남는다.
\* 모델은 저장 실패의 원인을 나누지 않고, 모든 실패에서 목록을 고를 수 있다고 넓게 본다.
UseFileList ==
    /\ Running
    /\ CanEdit /\ SaveFailed
    /\ \E others \in BOOLEAN:
        life' = [life EXCEPT !.unsaved = others,
                     !.apply = IF others \/ life.restartDraft THEN "failed" ELSE "idle"]

\* 하단 막대의 되돌리기(revert_edits)
RevertEdits ==
    /\ Running
    /\ CanEdit /\ ~Applying
    /\ life.edit \in {"restartValue", "invalid"} \/ life.apply = "failed"
    /\ life' = [life EXCEPT !.edit = IF @ \in {"restartValue", "invalid", "listDraft"}
                                     THEN "clean" ELSE @,
                     !.apply = IF @ = "failed" THEN "idle" ELSE @,
                     !.unsaved = life.unsaved /\ life.apply # "failed",
                     !.restartDraft = FALSE, !.restartOwed = FALSE]

\* --- 검색 목록 저장 ---

\* SettingsStore::commit_search. 재시작하지 않는 설정 저장과는 겹칠 수 있다.
CommitSearch ==
    /\ Active
    /\ CanEdit \/ life.phase = "draining"
    /\ life.phase = "running"  \* busy의 quitting 검사
    /\ ~Applying
    /\ \E kind \in {"now", "typing"}:
        life' = [life EXCEPT !.searchFailMode = "none", !.searchUnsaved = TRUE,
                     !.edit = IF @ = "searchDirty" THEN "clean" ELSE @,
                     !.searchNext = IF life.search = "writing" THEN kind ELSE "none",
                     !.search = IF life.search = "writing" \/ kind = "now"
                                THEN "writing" ELSE "typing"]

SearchTypingPause ==
    /\ Running
    /\ life.search = "typing"
    /\ life' = [life EXCEPT !.search = "writing"]

SearchSaved ==
    /\ Active
    /\ life.search = "writing"
    /\ life' = [life EXCEPT !.searchNext = "none", !.armed = FALSE,
                     !.searchUnsaved = life.searchNext # "none",
                     !.search = IF life.searchNext = "none" THEN "none"
                                ELSE IF life.searchNext = "typing" /\ life.phase = "running"
                                     THEN "typing" ELSE "writing"]

\* 바깥에서 바꾼 파일이나 쓰지 못한 파일. 그동안 맡은 최신 목록을 search_failed에 남긴다.
SearchSaveFailed ==
    /\ Active
    /\ life.search = "writing"
    /\ \E mode \in (IF life.retryMode = "none" THEN SearchModes ELSE {life.retryMode}):
        life' = [life EXCEPT !.search = "none", !.searchNext = "none", !.armed = FALSE,
                         !.searchFailMode = mode]

\* 길게 눌러 버리는 다시 읽기. 누르기 규칙은 위의 투영에서 확인한다.
DiscardSearchEdits ==
    /\ Running
    /\ CanEdit /\ ~Applying
    /\ SearchFailed \/ life.edit = "searchDirty"
    /\ life' = [life EXCEPT !.searchFailMode = "none",
                     !.searchUnsaved = life.search # "none",
                     !.edit = IF @ = "searchDirty" THEN "clean" ELSE @]

\* --- 닫기 ---

\* settings_window/exit.rs. 각 호출자는 자신이 관찰하는 사유만 전달한다.
Exits == {"AutoClose", "AutoRestart", "GameSwitch", "ManualRestart", "Quit"}
Blocks(exit, reason) ==
    CASE reason \in {"Draft", "TextDraft", "LiveFailed", "SearchFailed"} -> TRUE
      [] reason \in {"SettingsPending", "SettingsFailed", "LivePending", "SearchPending", "Notes"} -> exit # "Quit"
      [] reason = "OffGameDraft" -> exit = "GameSwitch"
      [] reason = "QuickNote" -> exit \in {"AutoRestart", "GameSwitch"}
      [] reason = "Slots" -> exit \in {"AutoClose", "AutoRestart", "GameSwitch"}
      [] reason \in {"Calibration", "ActiveSession"} -> exit = "AutoRestart"
      [] reason = "RestartInput" -> exit \in {"ManualRestart", "GameSwitch"}
      [] reason = "EditorOpen" -> exit \in {"AutoClose", "AutoRestart"}

\* unsettled_exit_policy_matrix를 종료 종류별 집합으로 독립 표기한다.
Common == {"Draft", "TextDraft", "LiveFailed", "SearchFailed"}
Waiting == Common \cup {"SettingsPending", "SettingsFailed", "LivePending", "SearchPending", "Notes"}
Expected == [Quit |-> Common, ManualRestart |-> Waiting \cup {"RestartInput"},
    GameSwitch |-> Waiting \cup {"OffGameDraft", "QuickNote", "Slots", "RestartInput"},
    AutoClose |-> Waiting \cup {"Slots", "EditorOpen"},
    AutoRestart |-> Waiting \cup {"QuickNote", "Slots", "Calibration", "ActiveSession", "EditorOpen"}]

\* SettingsWindow::allow_restart의 update 성공 분기
RestartDecision(manualBlocked, requestedBlocked) ==
    [warn |-> manualBlocked, allowed |-> ~requestedBlocked]

ExitPolicy ==
    life.phase = "off" =>
      \A e \in Exits, r \in UNION {Expected[k] : k \in Exits}:
        /\ Blocks(e, r) = (r \in Expected[e])
        /\ RestartDecision(Blocks("ManualRestart", r), Blocks(e, r)) =
             [warn |-> r \in Expected.ManualRestart, allowed |-> r \notin Expected[e]]

StoreBlocks(exit) ==
    \/ (life.apply \in {"typing", "saving", "restarting"} \/ life.phase = "draining") /\ Blocks(exit, "SettingsPending")
    \/ life.apply = "failed" /\ Blocks(exit, "SettingsFailed")
    \/ life.live \notin {"idle", "failed"} /\ Blocks(exit, "LivePending")
    \/ life.live = "failed" /\ Blocks(exit, "LiveFailed")
    \/ life.search # "none" /\ Blocks(exit, "SearchPending")
    \/ SearchFailed /\ Blocks(exit, "SearchFailed")

QuickDraft(enabled, nonblank) == enabled /\ nonblank
TextDraft == life.edit \in {"searchDirty", "listDraft", "finderInput"} \/
             (life.edit = "quickNote" /\ QuickDraft(TRUE, TRUE))

WindowBlocks(exit) ==
    \/ StoreBlocks(exit)
    \/ ~Applying /\ (life.edit \in {"restartValue", "invalid"} \/ SaveFailed) /\ Blocks(exit, "Draft")
    \/ TextDraft /\ Blocks(exit, "TextDraft")
    \/ life.note # "saved" /\ Blocks(exit, "Notes")
    \/ life.edit = "offDraft" /\ Blocks(exit, "OffGameDraft")

CloseBlocked == WindowBlocks("Quit")

AllowsRestart(exit) ==
    IF life.id = 0 THEN ~StoreBlocks(exit)
    ELSE RestartDecision(WindowBlocks("ManualRestart"), WindowBlocks(exit)).allowed

AutomaticBlocked(exit) ==
    StoreBlocks(exit) \/ (life.id # 0 /\ Blocks(exit, "EditorOpen")) \/
    (life.note # "saved" /\ Blocks(exit, "Notes"))

AutomaticExitSafe ==
    life.phase = "running" =>
      \A e \in {"AutoClose", "AutoRestart"}:
        AutomaticBlocked(e) = (life.id # 0 \/ life.note # "saved" \/ life.live # "idle" \/
          life.search # "none" \/ SearchFailed \/ life.apply \notin {"idle", "restartFailed"})

\* 저장소에 맡긴 값은 창을 닫아도 저장이 끝나므로 경고하지 않는다.
OnlySavingRemains ==
    /\ life.edit = "clean" /\ ~SaveFailed /\ ~SearchFailed /\ life.live # "failed"
    /\ life.apply \in {"typing", "saving", "restarting"} \/ life.search # "none" \/ life.live # "idle"

WarnOnClose ==
    /\ Running
    /\ CanEdit /\ CloseBlocked
    /\ life' = [life EXCEPT !.armed = TRUE,
                 !.falseWarning = life.falseWarning \/
                    (life.edit = "fileError" /\ ~SaveFailed /\ ~SearchFailed /\ life.live # "failed"),
                 !.warnedWhileApplying = life.warnedWhileApplying \/ OnlySavingRemains]

\* discard_and_close는 저장하지 못한 값만 버린다. 진행 중인 저장은 저장소에 남는다.
Closing == [life EXCEPT !.live = IF @ = "failed" THEN "idle" ELSE @,
                 !.closeId = life.id, !.armed = FALSE,
                 !.apply = IF @ = "failed" THEN "idle" ELSE @,
                 !.unsaved = life.unsaved /\ life.apply # "failed",
                 !.restartDraft = FALSE,
                 !.searchFailMode = "none",
                 !.searchUnsaved = life.searchUnsaved /\ ~SearchFailed]

\* A close notification does not remove the window until the coordinator
\* consumes Settings(id, SettingsEvent::Close). A single message bounds this queue projection.
RequestClose ==
    /\ life.phase = "running" /\ UNCHANGED holdVars
    /\ CanEdit /\ life.closeId = 0 /\ ~CloseBlocked
    /\ life' = [Closing EXCEPT
                 !.lostDraft = life.lostDraft \/ life.edit \in {"listDraft", "quickNote", "finderInput"},
                 !.unexpectedClose = life.unexpectedClose \/
                    life.edit \in {"restartValue", "invalid", "searchDirty"} \/
                    SaveFailed \/ SearchFailed \/ life.live = "failed"]

KeepEditing ==
    /\ Running
    /\ CanEdit /\ life.armed
    /\ life' = [life EXCEPT !.armed = FALSE]

\* 경고 띠는 close_armed이면서 버릴 편집이 있을 때만 보인다.
DiscardAndClose ==
    /\ Running
    /\ CanEdit /\ life.armed /\ CloseBlocked /\ life.closeId = 0
    /\ life' = [Closing EXCEPT !.restartOwed = Applying /\ life.restartOwed]

\* 창에만 있던 편집은 창과 함께 사라진다.
WindowGone == [life EXCEPT !.id = 0, !.armed = FALSE, !.edit = "clean"]

DeliverClose ==
    /\ life.phase = "running" /\ UNCHANGED holdVars
    /\ life.closeId # 0
    /\ LET stale == life.id # 0 /\ life.id # life.closeId
           after == IF life.id = life.closeId THEN WindowGone ELSE life
       IN life' = [after EXCEPT !.closeId = 0,
                    !.staleClosed = stale,
                    !.stalePreserved = stale /\ after.id = life.id]

\* SettingsDoor::is_open reaps a dead native window. Native loss is external
\* to the close-warning protocol and may leave a queued notification behind.
ReapWindow ==
    /\ Running
    /\ Interactive
    /\ life' = [WindowGone EXCEPT !.restartOwed = @ /\ (life.restartDraft \/ Applying)]

\* --- 즉시 반영 설정 ---

\* 전체 검사에서는 창이 없어도 저장소로 늦은 입력을 보낼 수 있다.
\* 새 요청이 나타나면 쓰기 중인 버전과 달라진다. 값을 되돌린 경우도 마찬가지다.
ChangeLiveSetting ==
    /\ Active
    /\ life.phase = "running"  \* apply_live의 종료 검사
    /\ life' = [life EXCEPT !.live = IF life.live = "writing" \/ life.live = "writingQueued"
                                    THEN "writingQueued" ELSE "queued",
                 !.lateLive = life.lateLive \/ life.phase # "running"]

StartLiveWrite ==
    /\ Active
    /\ life.live = "queued"
    /\ life' = [life EXCEPT !.live = "writing"]

FinishLiveWrite ==
    /\ Active
    /\ life.live \in {"writing", "writingQueued"}
    /\ life' = [life EXCEPT !.live = IF life.live = "writingQueued" THEN "queued" ELSE "idle",
                 !.watchedLive = life.watchedLive /\ life.live = "writingQueued"]

\* 최신 버전이 실패하면 다시 저장하거나 값을 바꿀 때까지 재시작을 막는다.
FailLiveWrite ==
    /\ Active
    /\ life.live = "writing"
    /\ life' = [life EXCEPT !.live = "failed", !.watchedLive = FALSE]

\* --- 종료와 외부 재시작 ---

\* begin_quit은 실패한 쓰기와 입력 대기를 먼저 제출하고 quitting을 설정한 뒤 작업을 회수한다.
RetryMode(mode) == IF mode = "Overwrite" THEN "IfUnchangedNone" ELSE mode
Draining == [life EXCEPT !.phase = "draining", !.id = 0, !.armed = FALSE,
               !.apply = IF @ \in {"typing", "failed"} THEN "saving" ELSE @,
               !.unsaved = life.unsaved \/ life.restartDraft, !.restartDraft = FALSE,
               !.search = IF @ = "typing" \/ SearchFailed THEN "writing" ELSE @,
               !.retryMode = IF SearchFailed THEN RetryMode(life.searchFailMode) ELSE "none",
               !.searchFailMode = "none",
               !.live = IF @ = "failed" THEN "queued" ELSE @,
               !.watchedLive = life.live # "idle"]

\* 트레이와 메뉴의 종료도 열린 창에 미저장 입력이 있으면 WarnOnClose로 간다.
QuitAndCloseSettings ==
    /\ life.phase = "running" /\ UNCHANGED holdVars
    /\ life.id = 0 \/ ~CloseBlocked
    /\ life' = [Draining EXCEPT !.edit = "clean"]

AutomaticExitProperty ==
    [][ (life.phase = "running" /\ life'.phase = "draining" /\ life'.autoExit) =>
        (life.id = 0 /\ life.note = "saved" /\ life.live = "idle" /\
         life.search = "none" /\ ~SearchFailed /\ life.apply \in {"idle", "restartFailed"}) ]_vars

AutomaticExit ==
    /\ Running
    /\ \E e \in {"AutoClose", "AutoRestart"}:
        /\ ~AutomaticBlocked(e)
        /\ life' = [Draining EXCEPT !.autoExit = TRUE, !.externalRestart = (e = "AutoRestart")]

ExternalRestart ==
    /\ Running
    /\ AllowsRestart("ManualRestart") /\ life.note = "saved"
    /\ life' = [Draining EXCEPT !.externalRestart = TRUE]

\* allow_game_switch. 사용자가 누르지 않은 재시작이므로 끈 기능의 칸에 남은 글도 기다린다.
\* 빠른 메모 창, 붙여넣기 대기와 슬롯 검사는 제외한다.
GameSwitch ==
    /\ Running
    /\ AllowsRestart("GameSwitch") /\ life.note = "saved"
    /\ life' = [Draining EXCEPT !.externalRestart = TRUE, !.gameSwitch = TRUE]

\* 업데이트 줄의 지금 재시작(restart_to_update). 코디네이터가 RestartStarted를 받아 종료한다.
RestartToUpdate ==
    /\ Running
    /\ CanEdit /\ ~WindowBlocks("ManualRestart") /\ life.note = "saved"
    /\ life' = [life EXCEPT !.apply = "restarting", !.armed = FALSE]

FinishDrain ==
    /\ Active
    /\ life.phase = "draining" /\ ~life.watchedLive /\ life.apply # "saving"
    /\ life.search # "writing"
    /\ life' = [life EXCEPT !.phase = "done"]

LifecycleDone ==
    /\ Active
    /\ life.phase = "done"
    /\ UNCHANGED life

\* coordinator/mod.rs의 구독과 menu/mod.rs의 수신은 별도 단계다.
\* 메시지 하나만 추적하고, 수신 시점에 설정 창이 열려 있는지 선택한다.
FailureEvent(source) == IF source = "settings" THEN "SaveFailed" ELSE "BackgroundSaveFailed"
Forward(event) ==
    CASE event \in {"SaveFailed", "BackgroundSaveFailed"} -> "ApplySaveFailed"
      [] event = "Saved" -> "SearchSaved"
      [] OTHER -> "dropped"

EmitResult ==
    /\ life.phase = "off" /\ life.signal = "none"
    /\ UNCHANGED holdVars
    /\ \E source \in {"settings", "live", "searchError", "searchStale", "saved"}:
        LET event == IF source = "saved" THEN "Saved" ELSE FailureEvent(source)
        IN life' = [life EXCEPT !.source = source, !.signal = Forward(event),
                            !.savedAt = IF event = "Saved" THEN 1 ELSE 0]

DeliverResult ==
    /\ life.phase = "off" /\ life.signal \in {"ApplySaveFailed", "SearchSaved"}
    /\ UNCHANGED holdVars
    /\ \E open \in BOOLEAN:
        life' = [life EXCEPT !.openAtDelivery = open,
            !.signal = IF life.signal = "SearchSaved" THEN "installed"
                       ELSE IF open THEN "inWindow" ELSE "settings-save-error"]

WatchResult ==
    /\ life.phase = "off" /\ life.signal = "installed"
    /\ UNCHANGED holdVars
    /\ \E readAt \in 0..2:
        life' = [life EXCEPT !.readAt = readAt,
                 !.signal = IF readAt < life.savedAt THEN "ignored" ELSE "reloaded"]

DeliveryCorrect ==
    life.phase = "off" =>
      IF life.source = "saved"
      THEN /\ life.savedAt = 1
           /\ life.signal \in {"SearchSaved", "installed", "ignored", "reloaded"}
           /\ life.signal \in {"ignored", "reloaded"} =>
                (life.signal = "ignored") = (life.readAt = 0)
      ELSE life.source # "none" =>
           life.signal \in {"ApplySaveFailed", IF life.openAtDelivery THEN "inWindow" ELSE "settings-save-error"}

\* frame.rs, search/{mod,actions}.rs, map_notes.rs
EnterResult(pasting) ==
    IF hold_target # "none" THEN "skip" ELSE IF pasting THEN "consume" ELSE "advance"
AfterNavigation(action, status) ==
    IF action \in {"ToggleCollapsed", "Select"} THEN status ELSE "clear"
CanEditRun(matches) == matches < 2
WriteRun(matches, changed) == CanEditRun(matches) /\ matches > 0 /\ changed
CanAddNote(duplicate, capacity) == ~duplicate /\ capacity
EditorGuards ==
    life.phase = "off" =>
      /\ EnterResult(FALSE) = IF hold_target = "none" THEN "advance" ELSE "skip"
      /\ EnterResult(TRUE) = IF hold_target = "none" THEN "consume" ELSE "skip"
      /\ \A action \in {"ToggleCollapsed", "Select"}: AfterNavigation(action, "Error") = "Error"
      /\ \A n \in 0..2: CanEditRun(n) = (n \in {0, 1})
      /\ \A n \in 0..2, changed \in BOOLEAN: WriteRun(n, changed) = (n = 1 /\ changed)
      /\ \A dup, room \in BOOLEAN: CanAddNote(dup, room) = (room /\ ~dup)
      /\ \A on, text \in BOOLEAN: QuickDraft(on, text) = (on /\ text)

NoteStep(accepted, count) ==
    /\ life.notes.active /\ UNCHANGED holdVars
    /\ life' = [life EXCEPT !.notes.ok = accepted,
                    !.notes.count = IF accepted THEN count ELSE @,
                    !.notes.rev = IF accepted THEN @ + 1 ELSE @]

InsertNote(duplicate) ==
    /\ life.notes.rev = life.notes.count
    /\ duplicate => life.notes.count > 0
    /\ NoteStep(CanAddNote(duplicate, life.notes.count < 8), life.notes.count + 1)

ClearNotes(fresh, same) ==
    NoteStep(fresh /\ same /\ life.notes.count > 0, 0)

NoteBounds ==
    /\ life.notes.count \in 0..8 /\ life.notes.rev \in 0..9
    /\ life.notes.count # 0 => life.notes.rev = life.notes.count

NoteRevisionSafety ==
    [][life.notes.active =>
        /\ life'.notes.rev = life.notes.rev + (IF life'.notes.ok THEN 1 ELSE 0)
        /\ ~life'.notes.ok => life'.notes.count = life.notes.count
        /\ \A dup \in BOOLEAN:
            InsertNote(dup) =>
                /\ life'.notes.ok = (~dup /\ life.notes.count < 8)
                /\ life'.notes.ok => life'.notes.count = life.notes.count + 1
        /\ \A fresh, same \in BOOLEAN:
            ClearNotes(fresh, same) =>
                /\ life'.notes.ok = (life.notes.count # 0 /\ fresh /\ same)
                /\ life'.notes.ok => life'.notes.count = 0]_vars

BatchInit(mode, pending) ==
    [LifecycleInit EXCEPT !.phase = "off",
      !.detail = [kind |-> "batch", stage |-> "writing", submitted |-> mode,
                  pending |-> pending, basis |-> mode, latest |-> FALSE]]

BatchResult(saved) ==
    /\ life.detail.kind = "batch" /\ life.detail.stage = "writing" /\ UNCHANGED holdVars
    /\ life' = [life EXCEPT !.detail.stage = IF saved THEN "ready" ELSE "failed",
                 !.detail.latest = TRUE,
                 !.detail.basis = IF saved THEN "writtenBytes" ELSE life.detail.submitted]

RetryBatch ==
    /\ life.detail.kind = "batch" /\ life.detail.stage = "failed" /\ UNCHANGED holdVars
    /\ life' = [life EXCEPT !.detail.stage = "quit", !.detail.basis = RetryMode(@)]

BatchNext ==
    \/ \E saved \in BOOLEAN: BatchResult(saved)
    \/ RetryBatch
    \/ life.detail.stage \in {"ready", "quit"} /\ UNCHANGED vars

SearchLineage ==
    LET b == life.detail
    IN b.kind = "batch" =>
        /\ b.pending \in SearchModes /\ b.submitted \in SearchModes
        /\ b.latest = (b.stage # "writing")
        /\ CASE b.stage = "ready" -> b.basis = "writtenBytes"
             [] b.stage = "quit" -> b.basis = (IF b.submitted = "Overwrite"
                                                 THEN "IfUnchangedNone" ELSE b.submitted)
             [] OTHER -> b.basis = b.submitted

MemoInit ==
    [LifecycleInit EXCEPT !.phase = "off",
      !.detail = [kind |-> "memo", value |-> 0, rev |-> 0, ok |-> FALSE]]

MemoStep(value, accepted) ==
    /\ life.detail.kind = "memo" /\ life.detail.rev < 4 /\ UNCHANGED holdVars
    /\ life' = [life EXCEPT !.detail.ok = accepted,
                 !.detail.value = IF accepted THEN value ELSE @,
                 !.detail.rev = IF accepted THEN @ + 1 ELSE @]
AddMemo(value) == MemoStep(value, value # life.detail.value)
UndoMemo(value) == MemoStep(value, life.detail.value = 0)
RemoveMemo == MemoStep(0, life.detail.value # 0)
ClearMemo(rev, expected) ==
    MemoStep(0, rev = life.detail.rev /\ expected # 0 /\ expected = life.detail.value)

MemoNext ==
    \/ \E value \in 1..2: AddMemo(value) \/ UndoMemo(value)
    \/ RemoveMemo
    \/ \E rev \in 0..4, expected \in 0..2: ClearMemo(rev, expected)
    \/ life.detail.rev = 4 /\ UNCHANGED vars

MemoSafety ==
    [][ life.detail.kind = "memo" =>
         LET before == life.detail
             after == life'.detail
         IN /\ after.ok = (before.value # after.value)
            /\ after.rev = before.rev + (IF after.ok THEN 1 ELSE 0)
            /\ \A value \in 1..2:
                /\ AddMemo(value) => after.value = value
                /\ UndoMemo(value) => after.ok = (before.value = 0)
            /\ RemoveMemo => after.value = 0
            /\ \A rev \in 0..4, expected \in 0..2:
                ClearMemo(rev, expected) =>
                    after.ok = (rev = before.rev /\ expected = before.value /\ before.value # 0)
    ]_vars

ListKeys == 1..2
PairDraft ==
    [LifecycleInit EXCEPT !.phase = "off",
      !.detail = [kind |-> "lists", stage |-> "edit", seen |-> <<0, 0>>, wanted |-> <<1, 1>>,
          file |-> <<0, 0>>, ms |-> 100, savedMs |-> 100, writing |-> {}, first |-> 0,
          status |-> "none"]]
ld == life.detail
PairStep(after) == life' = [life EXCEPT !.detail = after] /\ UNCHANGED holdVars

StartLists(ms, file) ==
    /\ ld.kind = "lists" /\ ld.stage = "edit"
    /\ ms \in {100, 170} /\ file \in [ListKeys -> 0..2]
    /\ PairStep([ld EXCEPT !.stage = "writing", !.file = file, !.ms = ms, !.writing = ListKeys])

DirtyLists(s) == {i \in ListKeys : s.seen[i] # s.wanted[i]}
Clashes(s) == {i \in s.writing : s.file[i] \notin {s.seen[i], s.wanted[i]}}

SkipConflict ==
    /\ ld.kind = "lists" /\ ld.stage = "writing" /\ Clashes(ld) # {}
    /\ LET key == IF 1 \in Clashes(ld) THEN 1 ELSE 2
       IN PairStep([ld EXCEPT !.writing = @ \ {key},
                      !.first = IF @ = 0 THEN key ELSE @])

SettleLists ==
    /\ ld.kind = "lists" /\ ld.stage = "writing" /\ Clashes(ld) = {}
    /\ LET nothing == ld.writing = {} /\ ld.ms = ld.savedMs
           apply(values) == [i \in ListKeys |-> IF i \in ld.writing THEN ld.wanted[i] ELSE values[i]]
       IN PairStep([ld EXCEPT !.stage = IF ld.first = 0 THEN "done" ELSE "choice",
             !.status = IF nothing THEN "conflict" ELSE IF ld.first = 0 THEN "saved" ELSE "partial",
             !.savedMs = ld.ms, !.file = apply(@), !.seen = apply(@)])

ChooseList(mode) ==
    /\ ld.kind = "lists" /\ ld.stage = "choice"
    /\ mode \in {"take", "changed", "cancel"}
    /\ LET take == mode = "take"
           file == IF mode = "changed" THEN [ld.file EXCEPT ![ld.first] = IF @ = 3 THEN 2 ELSE 3]
                   ELSE ld.file
           next(values) == IF take THEN [values EXCEPT ![ld.first] = file[ld.first]] ELSE values
       IN PairStep([ld EXCEPT !.file = file, !.seen = next(@), !.wanted = next(@),
             !.first = 0, !.stage = IF next(ld.seen) = next(ld.wanted) THEN "done" ELSE "pending"])

RetryLists ==
    /\ ld.kind = "lists" /\ ld.stage = "pending"
    /\ PairStep([ld EXCEPT !.stage = "writing", !.writing = DirtyLists(ld), !.status = "none"])

ListWork == SkipConflict \/ SettleLists
TwoListNext ==
    \/ \E ms \in {100, 170}, file \in [ListKeys -> 0..2] : StartLists(ms, file)
    \/ ListWork
    \/ \E mode \in {"take", "changed", "cancel"} : ChooseList(mode)
    \/ RetryLists
    \/ ld.stage \in {"choice", "pending", "done"} /\ UNCHANGED vars

ListCopiesSafe ==
    ld.kind = "lists" =>
        /\ (ld.stage = "done" => ld.seen = ld.file /\ ld.wanted = ld.file)
        /\ (ld.stage = "choice" =>
              /\ ld.first = (IF 1 \in DirtyLists(ld) THEN 1 ELSE 2)
              /\ ld.first \in DirtyLists(ld) /\ ld.savedMs = ld.ms)
        /\ \A i \in DirtyLists(ld): ld.seen[i] = 0 /\ ld.wanted[i] = 1

ListChoiceIsLocal ==
    [][ld.kind = "lists" =>
        /\ (ld.stage = "writing" =>
            \A i \in ListKeys : ld.file[i] \in {2, 3} => ld'.file[i] = ld.file[i])
        /\ (ld.stage = "choice" =>
            \A i \in ListKeys :
                (i # ld.first \/ ld'.file # ld.file) =>
                 ld'.seen[i] = ld.seen[i] /\ ld'.wanted[i] = ld.wanted[i])
        /\ (ChooseList("cancel") => ld'.seen = ld.seen /\ ld'.wanted = ld.wanted)]_vars

\* 첫 줄을 누르고 같은 자리에서 뗀다. 다시 그리기 전에는 이전 콜백이 남고,
\* 다시 그린 뒤에는 GPUI가 같은 ElementId에만 클릭을 전달한다고 가정한다.
TimerButtonId(timer) == <<timer.name, timer.secs>>
TimerClick(action, pressed, rows, redraw) ==
    IF redraw /\ 1 \notin DOMAIN rows THEN FALSE
    ELSE LET shown == IF redraw THEN rows[1] ELSE pressed
         IN /\ TimerButtonId(pressed) = TimerButtonId(shown)
            /\ IF action = "start"
               THEN \E i \in DOMAIN rows: rows[i] = shown
               ELSE 1 \in DOMAIN rows /\ rows[1] = shown

TimerButtonTargets ==
    life.phase = "off" =>
      \A action \in {"start", "delete"}, redraw \in BOOLEAN, name \in {"map", ""}:
        LET pressed == [name |-> name, secs |-> 60]
            edited == [pressed EXCEPT !.secs = 120]
            other == [pressed EXCEPT !.name = "boss"]
        IN /\ TimerClick(action, pressed, <<pressed, other>>, redraw)
           /\ TimerClick(action, edited, <<edited, other>>, redraw)
           /\ ~TimerClick(action, pressed, <<edited, other>>, redraw)
           /\ ~TimerClick(action, pressed, <<other>>, redraw)
           /\ ~TimerClick(action, pressed, <<>>, redraw)
           /\ TimerClick(action, pressed, <<other, pressed>>, redraw)
              = (action = "start" /\ ~redraw)

FlowInit == HoldInit /\ life = LifecycleInit

ListInit == HoldInit /\ life = PairDraft

Init ==
    \/ ListInit
    \/ /\ HoldInit
       /\ life \in {LifecycleInit, [LifecycleInit EXCEPT !.phase = "off"], MemoInit,
                    [LifecycleInit EXCEPT !.phase = "off", !.notes.active = TRUE]}
                  \cup {BatchInit(m, p) : m \in SearchModes, p \in SearchModes}

ApplySavedSettings ==
    /\ ApplyPending /\ UNCHANGED holdVars
    /\ life' = [life EXCEPT !.signal = "none"]

SavedBeforeDelivery ==
    [][ life.apply = "saving" /\ life'.apply # "restarting" /\ (ApplySaved \/ ApplySavedExceptList) =>
          /\ life'.runningSynced
          /\ life'.signal \in {"Applied", "RestartFailed"}
          /\ (life'.signal = "RestartFailed") = (life'.apply = "restartFailed") ]_vars
DeliveryPreservesNewer ==
    [][ ApplyPending /\ ApplySavedSettings => life' = [life EXCEPT !.signal = "none"] ]_vars

FollowupSurvives ==
    [][ life.next # "none" /\ (ApplySaved \/ ApplyWriteFailed) =>
          /\ life'.next = "none"
          /\ life'.apply = IF life.phase = "running" /\ life.next = "typing"
                           THEN "typing" ELSE "saving" ]_vars

PartialSaveKeepsConflict ==
    [][ /\ ApplySavedExceptList =>
             life'.signal = "Applied" /\ life'.unsaved /\ life'.apply = "failed" /\ ~life'.restart
        /\ ApplySavedSettings /\ SaveFailed =>
             life'.runningSynced /\ life'.unsaved /\ life'.apply = "failed" ]_vars

StoreNext ==
    \/ ApplySavedSettings
    \/ EmitResult \/ DeliverResult \/ WatchResult
    \/ SearchEditBlocked
    \/ SearchEditSettled
    \/ PressHold
    \/ HoldLongEnough
    \/ \E valid \in BOOLEAN: ReleaseHold(valid)
    \/ CancelHold
    \/ ClickDiscard
    \/ OpenSettings
    \/ EditSettings
    \/ ResolveEdit
    \/ EditFailedRestartValue
    \/ NoteWrite \/ InputDuringRestartSave \/ NoteDone
    \/ LoadFileError
    \/ CommitSetting
    \/ RebaseDraft
    \/ TypingPause
    \/ WithdrawTyping
    \/ ApplyEdit
    \/ ApplySaved
    \/ ApplySavedExceptList
    \/ ApplyWriteFailed
    \/ RetrySave
    \/ UseFileList
    \/ RevertEdits
    \/ CommitSearch
    \/ SearchTypingPause
    \/ SearchSaved
    \/ SearchSaveFailed
    \/ DiscardSearchEdits
    \/ WarnOnClose
    \/ RequestClose
    \/ KeepEditing
    \/ DiscardAndClose
    \/ DeliverClose
    \/ ReapWindow
    \/ ChangeLiveSetting
    \/ StartLiveWrite
    \/ FinishLiveWrite
    \/ FailLiveWrite
    \/ QuitAndCloseSettings
    \/ AutomaticExit
    \/ ExternalRestart
    \/ GameSwitch
    \/ RestartToUpdate
    \/ FinishDrain
    \/ LifecycleDone

Next ==
    \/ /\ ~life.notes.active /\ life.detail.kind = "none" /\ StoreNext
    \/ life.detail.kind = "batch" /\ BatchNext
    \/ life.detail.kind = "memo" /\ MemoNext
    \/ life.detail.kind = "lists" /\ TwoListNext
    \/ /\ life.notes.active
       /\ \/ \E dup \in BOOLEAN: InsertNote(dup)
          \/ \E fresh, same \in BOOLEAN: ClearNotes(fresh, same)

\* Main-flow scenario uses one successful window, one restart-only edit, and one
\* button edit at a time. It keeps close, live save, restart, and quit interleavings.
FlowOpen == OpenSettings /\ life.lastId = 0
FlowEdit ==
    /\ EditSettings
    /\ life'.edit = "restartValue" /\ life.live = "idle" /\ life.apply = "idle"
FlowCommit ==
    /\ CommitSetting
    /\ life.edit = "clean" /\ life.live = "idle" /\ life.apply = "idle"
    /\ life'.apply = "saving"
\* 닫기 경고가 떠 있는 동안에는 적용 단추가 있는 띠가 보이지 않는다.
FlowApplyEdit == ApplyEdit /\ life.edit = "restartValue" /\ ~life.armed
FlowApplySaved ==
    /\ ApplySaved
    /\ life.restart /\ life.phase = "running" => life'.apply = "restarting"
FlowChangeLive == CanEdit /\ ChangeLiveSetting /\ life.edit = "clean" /\ life.apply = "idle"

FlowNext ==
    \/ ApplySavedSettings
    \/ FlowOpen
    \/ FlowEdit
    \/ FlowCommit
    \/ WarnOnClose
    \/ RequestClose
    \/ KeepEditing
    \/ DiscardAndClose
    \/ DeliverClose
    \/ FlowApplyEdit
    \/ FlowApplySaved
    \/ FlowChangeLive
    \/ StartLiveWrite
    \/ FinishLiveWrite
    \/ QuitAndCloseSettings
    \/ AutomaticExit
    \/ FinishDrain
    \/ LifecycleDone

ListSaveReturns ==
    WF_vars(ld.kind = "lists" /\ ld.stage = "writing" /\ Next) =>
        ((ld.kind = "lists" /\ ld.stage = "writing")
            ~> (ld.kind = "lists" /\ ld.stage \in {"choice", "done"}))

Spec == Init /\ [][Next]_vars

DrainEnds == (life.phase = "draining") ~> (life.phase = "done")
DrainProgress == WF_vars(life.phase = "draining" /\ Next) => DrainEnds
FlowDrainProgress == WF_vars(life.phase = "draining" /\ FlowNext) => DrainEnds

\* Check the close decision and the asynchronous boundaries independently
\* of the implementation predicates used by the corresponding actions.
DirtyCloseRequiresDiscard == ~life.unexpectedClose
FileErrorAloneDoesNotWarn == ~life.falseWarning
ApplyInFlightDoesNotWarn == ~life.warnedWhileApplying
NoRestartDuringQuit == ~life.restartDuringQuit
NoImplicitListDraftDiscard == ~life.lostDraft
StaleCloseKeepsCurrentWindow == ~life.staleClosed \/ life.stalePreserved

\* 재시작하지 않는 설정 저장은 다른 파일을 쓰므로 검색 저장과 겹칠 수 있다.
NoConcurrentApplyAndSearchSave ==
    (life.apply = "saving" /\ life.restart) => life.search = "none"

NoSearchSaveStartedWhileRestarting ==
    life.apply = "restarting" => life.search = "none"

\* 저장되지 않은 편집이 어디에도 없는 상태. 끈 기능의 칸에 남은 글은 사용자가 고른 재시작에서 버린다.
NothingUnsaved ==
    /\ ~life.unsaved /\ ~life.restartOwed /\ ~life.restartDraft /\ life.note = "saved"
    /\ ~life.searchUnsaved /\ life.search = "none" /\ ~SearchFailed
    /\ life.edit \in {"clean", "fileError", "offDraft"}

LiveSafeAtRestart ==
    [][ ((~life.externalRestart /\ life'.externalRestart) \/
         (~life.restart /\ life'.restart) \/
         (life.apply # "restarting" /\ life'.apply = "restarting")) => life.live = "idle" ]_vars

SafeExternalRestart ==
    life.externalRestart => (life.apply \in {"idle", "restartFailed"} /\ NothingUnsaved)

GameSwitchKeepsRetainedInput ==
    life.gameSwitch => life.edit \in {"clean", "fileError"}

RestartKeepsUnsavedEdits ==
    (life.phase = "running" /\ life.apply = "restarting") => NothingUnsaved

\* 맡긴 편집은 저장되거나, 저장을 기다리거나, 실패로 남아 다시 고칠 수 있다.
AcceptedEditsStayRecoverable ==
    /\ life.unsaved => life.apply \in {"typing", "saving", "failed"}
    /\ life.searchUnsaved => (life.search # "none" \/ SearchFailed)
    /\ (life.phase = "running" /\ life.restartOwed) =>
        ((life.apply = "saving" /\ life.restart) \/ life.restartDraft \/ life.edit = "restartValue")

NoLiveSaveEscapesQuitDrain ==
    /\ ~life.lateLive
    /\ life.phase = "done" =>
        (life.search = "none" /\ life.live \in {"idle", "failed"} /\ life.apply \notin {"typing", "saving"})

\* A save that finishes after quit starts cannot request a restart.
ApplyCompletionDoesNotRestartDuringQuit ==
    [][ life.phase = "draining" =>
        (life'.apply = "restarting" => life.apply = "restarting") ]_vars

\* 종료가 시작되면 새 설정 저장과 검색 저장을 받지 않는다.
NoSubmissionAfterQuit ==
    [][ life.phase \in {"draining", "done"} =>
        (/\ (life'.unsaved => life.unsaved)
         /\ (life'.next # "none" => life.next # "none")
         /\ (life'.searchUnsaved => life.searchUnsaved)
         /\ (life'.searchNext # "none" => life.searchNext # "none"))
    ]_vars

\* A new window gets a fresh ID before any close event can refer to it.
FreshSettingsWindowId ==
    [][ OpenSettings => (life'.id > life.lastId /\ life'.lastId = life'.id) ]_vars

\* A delayed notification must leave the current window in place.
StaleCloseCannotRemoveCurrentWindow ==
    [][ (DeliverClose /\ life.closeId # life.id) => life'.id = life.id ]_vars

\* A user must be able to bring up the discard warning for a protected draft.
ArmsCloseWarning == WarnOnClose /\ life'.armed

ProtectedDraftCanShowCloseWarning ==
    (/\ life.phase = "running" /\ ~ApplyPending
     /\ life.id # 0
     /\ life.closeId # life.id
     /\ ~life.armed
     /\ (\/ life.edit \in {"restartValue", "invalid", "listDraft", "quickNote", "finderInput", "searchDirty"}
         \/ (life.apply = "failed" /\ life.unsaved)
         \/ SearchFailed \/ life.live = "failed"))
    => ENABLED ArmsCloseWarning

\* A finished search save must leave every window's draft alone, whichever window sent it.
SearchCompletionPreservesOtherWindowDraft ==
    [][ (SearchSaved \/ SearchSaveFailed) => life'.edit = life.edit ]_vars

\* An in-flight apply keeps its submitted draft even if the window closes.
SavingApplyRetainsSubmittedDraft ==
    (life.apply = "saving" /\ life.restartOwed /\ life.restart) => life.unsaved

\* The coordinator closes the settings window before waiting for shutdown.
SettingsClosedForDrain ==
    life.phase \in {"draining", "done"} => life.id = 0

RestartFailureAppliesSavedSettings ==
    life.apply = "restartFailed" => life.runningSynced

QuitRetriesFailures ==
    [][ (life.phase = "running" /\ life'.phase = "draining") =>
        (/\ life.apply = "failed" => (life'.apply = "saving" /\ ~life'.restart)
         /\ life.restartDraft => life'.unsaved
         /\ SearchFailed => (life'.search = "writing" /\ life'.searchFailMode = "none" /\ life'.retryMode # "none")
         /\ life.live = "failed" => (life'.live = "queued" /\ life'.watchedLive)
         /\ life.live = "idle" => life'.live = "idle")
    ]_vars

NoRepeatedRetry ==
    [][ life.phase = "draining" =>
        (/\ life.live = "failed" => life'.live = "failed"
         /\ life.apply = "failed" => life'.apply = "failed"
         /\ SearchFailed => life'.searchFailMode # "none")
    ]_vars

DiscardRestoresLive ==
    [][ (life.closeId = 0 /\ life'.closeId # 0 /\ life.live = "failed") =>
          life'.live = "idle" ]_vars

SafeRetryMode ==
    [][ (life.phase = "running" /\ life'.phase = "draining" /\ SearchFailed) =>
          life'.retryMode = (IF life.searchFailMode = "Overwrite"
                             THEN "IfUnchangedNone" ELSE life.searchFailMode) ]_vars

====
