---- MODULE CoordinatorLifecycle ----
(*
 * Formal model of Exile-GPUI's Coordinator game attachment lifecycle,
 * AutoCloseTimer (disconnect countdown + process liveness probing),
 * Calibration settings-window handoff, and representative window-backed overlay.
 *
 * Source at 9cef00be2d15:
 *   - crates/app/src/app/coordinator/lifecycle.rs (AutoCloseTimer)
 *   - crates/app/src/app/coordinator/attachment.rs (poll_attachment, detach_game)
 *   - crates/app/src/app/coordinator/calibration.rs (CalibrationPhase, SettingsCalibration)
 *   - crates/app/src/app/coordinator/menu/calibration.rs (settings handoff)
 *   - crates/app/src/app/coordinator/{overlays,tray,qol,map_tracker,panels,hold_view}.rs (OverlaySlot)
 *   - crates/app/src/app/slots.rs (SlotOverlay, guide_select_allowed)
 *)
EXTENDS Naturals

VARIABLES
    attached,               \* Coordinator.attached.is_some()
    process_alive,          \* game::is_process_running()
    ever_attached,          \* AutoCloseTimer.ever_attached
    disconnected_ticks,     \* 0 = None, 1 = counting, 2 = expired
    probing_process,        \* AutoCloseTimer.probing_process
    blocked,                \* auto_close_blocked without the slot selection: settings, slot import, failed slot save, note/alarm save pending or failed
    slots_open,             \* SlotOverlay::is_open(), the slot selection over the game
    quit,                   \* Coordinator main loop exited
    settings_hidden_by_cal, \* originating window is still tracked, not a visibility sample
    cal_stage,              \* "idle" | "fg" | "capture" | "test" | "open" | "restore"
    cal_delivery,           \* recipient of a restore or test result
    overlay_slot,           \* representative OverlaySlot<W>: "closed" | "queued" | "open"
    reconnect_blocked,      \* unexpected hook exit exhausted the restart budget
    restart_failed,         \* game-switch restart failure latch
    probe_ready             \* first probe or interval elapsed

vars == <<attached, process_alive, ever_attached, disconnected_ticks, probing_process,
          blocked, slots_open, quit, settings_hidden_by_cal, cal_stage, cal_delivery, overlay_slot, reconnect_blocked, restart_failed, probe_ready>>

TypeOK ==
    /\ reconnect_blocked \in BOOLEAN
    /\ restart_failed \in BOOLEAN
    /\ probe_ready \in BOOLEAN
    /\ attached \in BOOLEAN
    /\ process_alive \in BOOLEAN
    /\ ever_attached \in BOOLEAN
    /\ disconnected_ticks \in 0..2
    /\ probing_process \in BOOLEAN
    /\ blocked \in BOOLEAN
    /\ slots_open \in BOOLEAN
    /\ quit \in BOOLEAN
    /\ settings_hidden_by_cal \in BOOLEAN
    /\ cal_stage \in {"idle", "fg", "capture", "test", "open", "restore"}
    /\ cal_delivery \in {"none", "original", "replacement"}
    /\ overlay_slot \in {"closed", "queued", "open"}

Init ==
    /\ reconnect_blocked = FALSE
    /\ restart_failed = FALSE
    /\ probe_ready = TRUE
    /\ attached = FALSE
    /\ process_alive = FALSE
    /\ ever_attached = FALSE
    /\ disconnected_ticks = 0
    /\ probing_process = FALSE
    /\ blocked = FALSE
    /\ slots_open = FALSE
    /\ quit = FALSE
    /\ settings_hidden_by_cal = FALSE
    /\ cal_stage = "idle"
    /\ cal_delivery = "none"
    /\ overlay_slot = "closed"

\* Game starts and Coordinator attaches (attach_game)
AttachGame ==
    /\ ~quit
    /\ cal_delivery' = "none"
    /\ ~attached
    /\ ~reconnect_blocked
    /\ attached' = TRUE
    /\ process_alive' = TRUE
    /\ ever_attached' = TRUE
    /\ disconnected_ticks' = 0
    /\ probing_process' = FALSE
    /\ probe_ready' = TRUE
    \* A recognized current game clears the latch; an unidentified game preserves it.
    /\ restart_failed' \in {FALSE, restart_failed}
    /\ UNCHANGED <<slots_open, blocked, quit, settings_hidden_by_cal, cal_stage, overlay_slot, reconnect_blocked>>

\* detach_game while the process may stay alive: hook failure, fullscreen reset, or a saved
\* setting that drops the attached executable from the game list (apply_saved_settings)
DetachWindow(blockReconnect) ==
    /\ ~quit
    /\ cal_delivery' = "none"
    /\ attached
    /\ attached' = FALSE
    /\ reconnect_blocked' = blockReconnect
    /\ slots_open' = FALSE
    /\ overlay_slot' = "closed"
    /\ cal_stage' = IF cal_stage \in {"capture", "test", "open"} THEN "restore" ELSE cal_stage
    /\ UNCHANGED <<process_alive, ever_attached, disconnected_ticks, probing_process,
                   blocked, quit, settings_hidden_by_cal, restart_failed, probe_ready>>

DetachWindowProcessAlive == DetachWindow(FALSE)

\* Polling an unexpected hook exit can exhaust the retry budget and detach.
HookReconnectBlocked == DetachWindow(TRUE)

\* An alternate game is detected, but spawning the replacement app fails. Slot imports,
\* failed slot saves, drafts (even for disabled features), pending pastes or note saves defer the spawn.
GameSwitchRestartFailed ==
    /\ ~quit
    /\ cal_delivery' = "none"
    /\ ~attached
    /\ ~reconnect_blocked
    /\ ~restart_failed
    /\ restart_failed' = TRUE
    /\ process_alive' = TRUE
    /\ UNCHANGED <<slots_open, attached, ever_attached, disconnected_ticks, probing_process, blocked,
                   quit, settings_hidden_by_cal, cal_stage, overlay_slot, reconnect_blocked, probe_ready>>

\* A running process can lack a usable window, including during reconnect lockout.
GameProcessStarts ==
    /\ ~quit
    /\ cal_delivery' = "none"
    /\ ~process_alive
    /\ process_alive' = TRUE
    /\ UNCHANGED <<slots_open, attached, ever_attached, disconnected_ticks, probing_process, blocked,
                   quit, settings_hidden_by_cal, cal_stage, overlay_slot, reconnect_blocked, restart_failed, probe_ready>>

\* Window and process both gone. Dropping the only running game from the list looks the same,
\* because is_process_running searches the listed names.
GameExits ==
    /\ ~quit
    /\ cal_delivery' = "none"
    /\ process_alive
    /\ process_alive' = FALSE
    /\ attached' = FALSE
    /\ slots_open' = FALSE
    /\ overlay_slot' = "closed"
    /\ cal_stage' = IF cal_stage \in {"capture", "test", "open"} THEN "restore" ELSE cal_stage
    /\ UNCHANGED <<ever_attached, disconnected_ticks, probing_process,
                   blocked, quit, settings_hidden_by_cal, reconnect_blocked, restart_failed, probe_ready>>

\* First shared auto-close blocker appears (settings, slot import, failed slot save, note or alarm save)
OpenSettings ==
    /\ ~quit
    /\ cal_delivery' = "none"
    /\ ~blocked
    /\ ~settings_hidden_by_cal
    /\ blocked' = TRUE
    /\ UNCHANGED <<slots_open, attached, process_alive, ever_attached, disconnected_ticks, probing_process,
                   quit, settings_hidden_by_cal, cal_stage, overlay_slot, reconnect_blocked, restart_failed, probe_ready>>

\* The last shared blocker clears. Losing the window leaves the handoff pending.
CloseSettings ==
    /\ ~quit
    /\ cal_delivery' = "none"
    /\ blocked
    /\ settings_hidden_by_cal' = FALSE
    /\ blocked' = FALSE
    /\ UNCHANGED <<slots_open, attached, process_alive, ever_attached, disconnected_ticks, probing_process,
                   quit, cal_stage, overlay_slot, reconnect_blocked, restart_failed, probe_ready>>

\* guide_select_allowed and open_for_missing_pob need a game and no active calibration.
\* The foreground wait is not active yet, so the selection can still open there.
OpenSlotSelection ==
    /\ ~quit
    /\ cal_delivery' = "none"
    /\ attached
    /\ ~slots_open
    /\ cal_stage \in {"idle", "fg"}
    /\ slots_open' = TRUE
    /\ UNCHANGED <<attached, process_alive, ever_attached, disconnected_ticks, probing_process, blocked,
                   quit, settings_hidden_by_cal, cal_stage, overlay_slot, reconnect_blocked, restart_failed, probe_ready>>

CloseSlotSelection ==
    /\ ~quit
    /\ cal_delivery' = "none"
    /\ slots_open
    /\ slots_open' = FALSE
    /\ UNCHANGED <<attached, process_alive, ever_attached, disconnected_ticks, probing_process, blocked,
                   quit, settings_hidden_by_cal, cal_stage, overlay_slot, reconnect_blocked, restart_failed, probe_ready>>

\* User clicks "화면 보정" in Settings window (request_settings_calibration, menu/calibration.rs)
RequestSettingsCalibration ==
    /\ ~quit
    /\ cal_delivery' = "none"
    /\ attached
    /\ blocked
    /\ cal_stage = "idle"
    /\ ~settings_hidden_by_cal
    /\ settings_hidden_by_cal' = TRUE
    /\ cal_stage' = "fg"
    /\ overlay_slot' = IF overlay_slot = "open" THEN "closed" ELSE overlay_slot
    /\ UNCHANGED <<slots_open, attached, process_alive, ever_attached, disconnected_ticks, probing_process,
                   blocked, quit, reconnect_blocked, restart_failed, probe_ready>>

\* Launch a FullClient capture or a detection test. Only FullClient opens an editor.
\* begin_calibration repeats SettingsHandoff::check_slots, so a selection opened during
\* the foreground wait refuses the capture. That refusal is FinishOrAbortCalibration.
AdvanceCalibration ==
    /\ ~quit
    /\ cal_delivery' = "none"
    /\ attached
    /\ cal_stage \in {"fg", "capture"}
    /\ cal_stage' \in (IF cal_stage = "fg" THEN {"capture", "test"} ELSE {"open"})
    /\ (cal_stage' = "capture" => ~slots_open)
    /\ UNCHANGED <<slots_open, attached, process_alive, ever_attached, disconnected_ticks, probing_process,
                   blocked, quit, settings_hidden_by_cal, overlay_slot, reconnect_blocked, restart_failed, probe_ready>>

\* Conservatively treat a new blocker after window loss as a replacement window.
CurrentRecipient ==
    IF ~blocked THEN "none" ELSE IF settings_hidden_by_cal THEN "original" ELSE "replacement"

EndHandoff(deliverResult) ==
    /\ ~quit
    /\ cal_stage # "idle"
    /\ LET restore == settings_hidden_by_cal
           publish == deliverResult /\ settings_hidden_by_cal
       IN cal_delivery' = IF restore \/ publish THEN CurrentRecipient ELSE "none"
    /\ settings_hidden_by_cal' = FALSE
    /\ cal_stage' = "idle"
    /\ UNCHANGED <<slots_open, attached, process_alive, ever_attached, disconnected_ticks, probing_process,
                   blocked, quit, overlay_slot, reconnect_blocked, restart_failed, probe_ready>>

CompleteCalibrationTest ==
    /\ attached
    /\ cal_stage = "test"
    /\ EndHandoff(TRUE)

\* Includes foreground/capture timeout, launch failure, cancellation, invalid token,
\* editor close and restoration after detach. These paths do not publish a result.
FinishOrAbortCalibration == EndHandoff(FALSE)

\* User queues an overlay open from tray while attached (OverlaySlot::request_tray_toggle)
QueueOverlayOpen ==
    /\ ~quit
    /\ cal_delivery' = "none"
    /\ attached
    /\ overlay_slot = "closed"
    /\ overlay_slot' = "queued"
    /\ UNCHANGED <<slots_open, attached, process_alive, ever_attached, disconnected_ticks, probing_process,
                   blocked, quit, settings_hidden_by_cal, cal_stage, reconnect_blocked, restart_failed, probe_ready>>

\* Foreground sync consumes OverlaySlot::Queued and opens window (OverlaySlot::take_queued -> set_open)
ConsumeOverlayOpen ==
    /\ ~quit
    /\ cal_delivery' = "none"
    /\ attached
    /\ overlay_slot = "queued"
    /\ overlay_slot' = "open"
    /\ UNCHANGED <<slots_open, attached, process_alive, ever_attached, disconnected_ticks, probing_process,
                   blocked, quit, settings_hidden_by_cal, cal_stage, reconnect_blocked, restart_failed, probe_ready>>

\* Tray toggle in foreground opens immediately (OverlayToggle::OpenNow).
OpenOverlayNow ==
    /\ ~quit
    /\ cal_delivery' = "none"
    /\ attached
    /\ overlay_slot = "closed"
    /\ overlay_slot' = "open"
    /\ UNCHANGED <<slots_open, attached, process_alive, ever_attached, disconnected_ticks, probing_process,
                   blocked, quit, settings_hidden_by_cal, cal_stage, reconnect_blocked, restart_failed, probe_ready>>

\* Toggle, window close, or foreground loss closes an open slot; a queued request can be canceled.
CloseOrCancelOverlay ==
    /\ ~quit
    /\ cal_delivery' = "none"
    /\ overlay_slot \in {"queued", "open"}
    /\ overlay_slot' = "closed"
    /\ UNCHANGED <<slots_open, attached, process_alive, ever_attached, disconnected_ticks, probing_process,
                   blocked, quit, settings_hidden_by_cal, cal_stage, reconnect_blocked, restart_failed, probe_ready>>

\* A sampled probe becomes eligible again after the abstract interval.
ProbeIntervalElapsed ==
    /\ ~quit
    /\ cal_delivery' = "none"
    /\ ~probe_ready
    /\ probe_ready' = TRUE
    /\ UNCHANGED <<slots_open, attached, process_alive, ever_attached, disconnected_ticks, probing_process,
                   blocked, quit, settings_hidden_by_cal, cal_stage, overlay_slot,
                   reconnect_blocked, restart_failed>>

EarlyProbeDue == (reconnect_blocked \/ restart_failed \/ probing_process) /\ probe_ready

\* AutoCloseTimer::should_quit while detached (lifecycle.rs).
AutoCloseTick ==
    /\ ~quit
    /\ cal_delivery' = "none"
    /\ ~attached
    /\ IF ~ever_attached \/ blocked \/ slots_open
       THEN /\ disconnected_ticks' = 0
            /\ probe_ready' = TRUE
            /\ UNCHANGED <<probing_process, quit>>
       ELSE IF EarlyProbeDue /\ process_alive
            THEN /\ disconnected_ticks' = 0
                 /\ probe_ready' = FALSE
                 /\ UNCHANGED <<probing_process, quit>>
            ELSE IF ~EarlyProbeDue /\ probing_process /\ disconnected_ticks = 0
                 THEN UNCHANGED <<disconnected_ticks, probe_ready, probing_process, quit>>
                 ELSE IF disconnected_ticks < 2
                      THEN /\ disconnected_ticks' = disconnected_ticks + 1
                           /\ probe_ready' = (probe_ready /\ ~EarlyProbeDue)
                           /\ UNCHANGED <<probing_process, quit>>
                      ELSE /\ probe_ready' = FALSE
                           /\ IF process_alive
                              THEN /\ probing_process' = TRUE
                                   /\ disconnected_ticks' = 0
                                   /\ UNCHANGED quit
                              ELSE /\ quit' = TRUE
                                   /\ UNCHANGED <<disconnected_ticks, probing_process>>
    /\ UNCHANGED <<slots_open, attached, process_alive, ever_attached, blocked,
                   settings_hidden_by_cal, cal_stage, overlay_slot, reconnect_blocked, restart_failed>>

\* A due live-process sample resets the timer before it can advance.
EarlyLiveProbeResetsCountdown ==
    [][(AutoCloseTick /\ ever_attached /\ ~blocked /\ ~slots_open /\ EarlyProbeDue /\ process_alive)
        => (disconnected_ticks' = 0 /\ ~probe_ready' /\ probing_process' = probing_process)]_vars

\* A due probe must remain possible even if a missing probe leaves the timer unchanged.
EligibleLiveProbeCanResetAndRecord ==
    (/\ ~quit /\ ~attached /\ ever_attached /\ ~blocked /\ ~slots_open
     /\ process_alive /\ probe_ready
     /\ (reconnect_blocked \/ restart_failed \/ probing_process))
    => ENABLED (/\ AutoCloseTick
                /\ disconnected_ticks' = 0
                /\ ~probe_ready'
                /\ probing_process' = probing_process)

\* A blocker or a live process at expiry cancels the old countdown.
BlockedOrLiveExpiryTickResetsCountdown ==
    [][(AutoCloseTick /\ (blocked \/ slots_open \/ (process_alive /\ disconnected_ticks = 2)))
        => disconnected_ticks' = 0]_vars

\* Losing the last hook retry must make attachment unreliable.
HookBudgetExhaustionSetsReconnectBlock ==
    [][HookReconnectBlocked => reconnect_blocked']_vars

\* A failed game-switch spawn must make attachment unreliable.
RestartFailureSetsLatch ==
    [][GameSwitchRestartFailed => restart_failed']_vars

\* Terminal absorbing action so TLC does not report deadlock on clean auto-close quit
Done ==
    /\ quit
    /\ UNCHANGED vars

Next ==
    \/ AttachGame
    \/ DetachWindowProcessAlive
    \/ HookReconnectBlocked
    \/ GameSwitchRestartFailed
    \/ GameProcessStarts
    \/ GameExits
    \/ OpenSettings
    \/ CloseSettings
    \/ OpenSlotSelection
    \/ CloseSlotSelection
    \/ RequestSettingsCalibration
    \/ AdvanceCalibration
    \/ CompleteCalibrationTest
    \/ FinishOrAbortCalibration
    \/ QueueOverlayOpen
    \/ ConsumeOverlayOpen
    \/ OpenOverlayNow
    \/ CloseOrCancelOverlay
    \/ AutoCloseTick
    \/ ProbeIntervalElapsed
    \/ Done

Spec == Init /\ [][Next]_vars

\* --- Invariants ---

NeverQuitWhileAttachedOrBlocked ==
    quit => (~attached /\ ~blocked /\ ~slots_open /\ ever_attached)

NeverQuitWhileProcessAlive ==
    quit => ~process_alive

\* Do not carry time from an earlier disconnection into an attachment.
AttachedTimerIsReset ==
    attached => disconnected_ticks = 0

\* Auto-close must wait for the disconnect countdown to expire.
QuitRequiresExpiredCountdown ==
    quit => disconnected_ticks = 2

NoPendingOpenWhileDetached ==
    ~attached => overlay_slot = "closed"

\* Detaching closes the slot selection, so it cannot hold auto-close or calibration later.
SlotSelectionNeedsGame ==
    slots_open => attached

\* The full-client editor never opens under or over the slot selection.
EditorExcludesSlotSelection ==
    cal_stage \in {"capture", "open"} => ~slots_open

SettingsNotHiddenWithoutBlocked ==
    settings_hidden_by_cal => blocked

CalibrationOnlyToOriginalWindow ==
    cal_delivery # "replacement"

TestNeverOpensEditor ==
    [][cal_stage = "test" => cal_stage' # "open"]_vars

\* Only a completed full-client capture can open the editor.
EditorRequiresCaptureStage ==
    [][(cal_stage # "open" /\ cal_stage' = "open") => cal_stage = "capture"]_vars

====
