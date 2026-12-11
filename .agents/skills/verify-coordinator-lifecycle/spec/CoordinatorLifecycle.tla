---- MODULE CoordinatorLifecycle ----
(*
 * Formal model of Exile-GPUI's Coordinator game attachment lifecycle,
 * AutoCloseTimer (disconnect countdown + process liveness probing),
 * Calibration settings-window handoff, and representative window-backed overlay.
 *
 * Source at 0689b05:
 *   - crates/app/src/app/coordinator/lifecycle.rs:48-120 (AutoCloseTimer)
 *   - crates/app/src/app/coordinator/attachment.rs:118-322 (poll_attachment, detach_game)
 *   - crates/app/src/app/coordinator/calibration.rs:10-67 (Calibration)
 *   - crates/app/src/app/coordinator/menu/calibration.rs:127-258 (settings handoff)
 *   - crates/app/src/app/coordinator/{overlays,tray,qol,map_tracker}.rs (OverlaySlot)
 *)
EXTENDS Naturals

VARIABLES
    attached,               \* Coordinator.attached.is_some()
    process_alive,          \* game::is_process_running()
    ever_attached,          \* AutoCloseTimer.ever_attached
    disconnected_ticks,     \* 0 = None, 1 = counting, 2 = expired
    probing_process,        \* AutoCloseTimer.probing_process
    blocked,                \* settings_door.open.is_some() \/ slots open/import
    quit,                   \* Coordinator main loop exited
    settings_hidden_by_cal, \* settings window hidden for calibration handoff
    cal_stage,              \* "idle" | "fg" | "capture" | "open"
    overlay_slot,           \* representative OverlaySlot<W>: "closed" | "queued" | "open"
    reconnect_blocked,      \* unexpected hook exit exhausted the restart budget
    restart_failed,         \* game-switch restart failure latch
    probe_ready             \* first probe or interval elapsed

vars == <<attached, process_alive, ever_attached, disconnected_ticks, probing_process,
          blocked, quit, settings_hidden_by_cal, cal_stage, overlay_slot, reconnect_blocked, restart_failed, probe_ready>>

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
    /\ quit \in BOOLEAN
    /\ settings_hidden_by_cal \in BOOLEAN
    /\ cal_stage \in {"idle", "fg", "capture", "open"}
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
    /\ quit = FALSE
    /\ settings_hidden_by_cal = FALSE
    /\ cal_stage = "idle"
    /\ overlay_slot = "closed"

\* Game starts and Coordinator attaches (attach_game)
AttachGame ==
    /\ ~quit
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
    /\ UNCHANGED <<blocked, quit, settings_hidden_by_cal, cal_stage, overlay_slot, reconnect_blocked>>

\* Game window disappears while process may stay alive (e.g. hook failure or fullscreen reset)
DetachWindow(blockReconnect) ==
    /\ ~quit
    /\ attached
    /\ attached' = FALSE
    /\ reconnect_blocked' = blockReconnect
    /\ overlay_slot' = "closed"
    /\ cal_stage' = IF cal_stage \in {"capture", "open"} THEN "idle" ELSE cal_stage
    /\ UNCHANGED <<process_alive, ever_attached, disconnected_ticks, probing_process,
                   blocked, quit, settings_hidden_by_cal, restart_failed, probe_ready>>

DetachWindowProcessAlive == DetachWindow(FALSE)

\* Polling an unexpected hook exit can exhaust the retry budget and detach.
HookReconnectBlocked == DetachWindow(TRUE)

\* An alternate game is detected, but spawning the replacement app fails.
GameSwitchRestartFailed ==
    /\ ~quit
    /\ ~attached
    /\ ~reconnect_blocked
    /\ ~restart_failed
    /\ restart_failed' = TRUE
    /\ process_alive' = TRUE
    /\ UNCHANGED <<attached, ever_attached, disconnected_ticks, probing_process, blocked,
                   quit, settings_hidden_by_cal, cal_stage, overlay_slot, reconnect_blocked, probe_ready>>

\* A running process can lack a usable window, including during reconnect lockout.
GameProcessStarts ==
    /\ ~quit
    /\ ~process_alive
    /\ process_alive' = TRUE
    /\ UNCHANGED <<attached, ever_attached, disconnected_ticks, probing_process, blocked,
                   quit, settings_hidden_by_cal, cal_stage, overlay_slot, reconnect_blocked, restart_failed, probe_ready>>

\* Game exits cleanly (window and process both gone)
GameExits ==
    /\ ~quit
    /\ process_alive
    /\ process_alive' = FALSE
    /\ attached' = FALSE
    /\ overlay_slot' = "closed"
    /\ cal_stage' = IF cal_stage \in {"capture", "open"} THEN "idle" ELSE cal_stage
    /\ UNCHANGED <<ever_attached, disconnected_ticks, probing_process,
                   blocked, quit, settings_hidden_by_cal, reconnect_blocked, restart_failed, probe_ready>>

\* User opens settings or starts a slot import (blocks auto-close)
OpenSettings ==
    /\ ~quit
    /\ ~blocked
    /\ ~settings_hidden_by_cal
    /\ blocked' = TRUE
    /\ UNCHANGED <<attached, process_alive, ever_attached, disconnected_ticks, probing_process,
                   quit, settings_hidden_by_cal, cal_stage, overlay_slot, reconnect_blocked, restart_failed, probe_ready>>

\* User closes settings (only when visible, not hidden by calibration handoff)
CloseSettings ==
    /\ ~quit
    /\ blocked
    /\ ~settings_hidden_by_cal
    /\ blocked' = FALSE
    /\ UNCHANGED <<attached, process_alive, ever_attached, disconnected_ticks, probing_process,
                   quit, settings_hidden_by_cal, cal_stage, overlay_slot, reconnect_blocked, restart_failed, probe_ready>>

\* User clicks "화면 보정" in Settings window (request_settings_calibration, menu/calibration.rs:179-188)
RequestSettingsCalibration ==
    /\ ~quit
    /\ attached
    /\ blocked
    /\ cal_stage = "idle"
    /\ ~settings_hidden_by_cal
    /\ settings_hidden_by_cal' = TRUE
    /\ cal_stage' = "fg"
    /\ overlay_slot' = IF overlay_slot = "open" THEN "closed" ELSE overlay_slot
    /\ UNCHANGED <<attached, process_alive, ever_attached, disconnected_ticks, probing_process,
                   blocked, quit, reconnect_blocked, restart_failed, probe_ready>>

\* poll_settings_calibration advances fg -> capture -> open (menu/calibration.rs:203-215)
AdvanceCalibration ==
    /\ ~quit
    /\ attached
    /\ cal_stage \in {"fg", "capture"}
    /\ cal_stage' = IF cal_stage = "fg" THEN "capture" ELSE "open"
    /\ UNCHANGED <<attached, process_alive, ever_attached, disconnected_ticks, probing_process,
                   blocked, quit, settings_hidden_by_cal, overlay_slot, reconnect_blocked, restart_failed, probe_ready>>

\* poll_settings_calibration restores settings window when detached or calibration finishes (menu/calibration.rs:192-228)
FinishOrAbortCalibration ==
    /\ ~quit
    /\ settings_hidden_by_cal
    /\ (~attached \/ cal_stage = "open")
    /\ settings_hidden_by_cal' = FALSE
    /\ cal_stage' = "idle"
    /\ UNCHANGED <<attached, process_alive, ever_attached, disconnected_ticks, probing_process,
                   blocked, quit, overlay_slot, reconnect_blocked, restart_failed, probe_ready>>

\* User queues an overlay open from tray while attached (OverlaySlot::request_tray_toggle)
QueueOverlayOpen ==
    /\ ~quit
    /\ attached
    /\ overlay_slot = "closed"
    /\ overlay_slot' = "queued"
    /\ UNCHANGED <<attached, process_alive, ever_attached, disconnected_ticks, probing_process,
                   blocked, quit, settings_hidden_by_cal, cal_stage, reconnect_blocked, restart_failed, probe_ready>>

\* Foreground sync consumes OverlaySlot::Queued and opens window (OverlaySlot::take_queued -> set_open)
ConsumeOverlayOpen ==
    /\ ~quit
    /\ attached
    /\ overlay_slot = "queued"
    /\ overlay_slot' = "open"
    /\ UNCHANGED <<attached, process_alive, ever_attached, disconnected_ticks, probing_process,
                   blocked, quit, settings_hidden_by_cal, cal_stage, reconnect_blocked, restart_failed, probe_ready>>

\* Tray toggle in foreground opens immediately (OverlayToggle::OpenNow).
OpenOverlayNow ==
    /\ ~quit
    /\ attached
    /\ overlay_slot = "closed"
    /\ overlay_slot' = "open"
    /\ UNCHANGED <<attached, process_alive, ever_attached, disconnected_ticks, probing_process,
                   blocked, quit, settings_hidden_by_cal, cal_stage, reconnect_blocked, restart_failed, probe_ready>>

\* Toggle, window close, or foreground loss closes an open slot; a queued request can be canceled.
CloseOrCancelOverlay ==
    /\ ~quit
    /\ overlay_slot \in {"queued", "open"}
    /\ overlay_slot' = "closed"
    /\ UNCHANGED <<attached, process_alive, ever_attached, disconnected_ticks, probing_process,
                   blocked, quit, settings_hidden_by_cal, cal_stage, reconnect_blocked, restart_failed, probe_ready>>

\* A sampled probe becomes eligible again after the abstract interval.
ProbeIntervalElapsed ==
    /\ ~quit
    /\ ~probe_ready
    /\ probe_ready' = TRUE
    /\ UNCHANGED <<attached, process_alive, ever_attached, disconnected_ticks, probing_process,
                   blocked, quit, settings_hidden_by_cal, cal_stage, overlay_slot,
                   reconnect_blocked, restart_failed>>

EarlyProbeDue == (reconnect_blocked \/ restart_failed \/ probing_process) /\ probe_ready

\* AutoCloseTimer::should_quit while detached (lifecycle.rs:76-119).
AutoCloseTick ==
    /\ ~quit
    /\ ~attached
    /\ IF ~ever_attached \/ blocked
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
    /\ UNCHANGED <<attached, process_alive, ever_attached, blocked,
                   settings_hidden_by_cal, cal_stage, overlay_slot, reconnect_blocked, restart_failed>>

\* A due live-process sample resets the timer before it can advance.
EarlyLiveProbeResetsCountdown ==
    [][(AutoCloseTick /\ ever_attached /\ ~blocked /\ EarlyProbeDue /\ process_alive)
        => (disconnected_ticks' = 0 /\ ~probe_ready' /\ probing_process' = probing_process)]_vars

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
    \/ RequestSettingsCalibration
    \/ AdvanceCalibration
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
    quit => (~attached /\ ~blocked /\ ever_attached)

NeverQuitWhileProcessAlive ==
    quit => ~process_alive

NoPendingOpenWhileDetached ==
    ~attached => overlay_slot = "closed"

SettingsNotHiddenWithoutBlocked ==
    settings_hidden_by_cal => blocked

====
