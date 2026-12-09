---- MODULE CoordinatorLifecycle ----
(*
 * Formal model of Exile-GPUI's Coordinator game attachment lifecycle,
 * AutoCloseTimer (disconnect countdown + process liveness probing),
 * Calibration settings-window handoff, and pending overlay open flags.
 *
 * Synced to HEAD d175a05 (plus working tree):
 *   - crates/app/src/app/coordinator/lifecycle.rs:48-120 (AutoCloseTimer)
 *   - crates/app/src/app/coordinator/attachment.rs:118-322 (poll_attachment, detach_game)
 *   - crates/app/src/app/coordinator/calibration.rs:10-67 (Calibration)
 *   - crates/app/src/app/coordinator/menu/calibration.rs:127-258 (settings handoff)
 *   - crates/app/src/app/coordinator/qol.rs:67-106 & map_tracker.rs:148-255 (pending_*_open)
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
    overlay_slot            \* representative OverlaySlot<W>: "closed" | "queued" | "open"

vars == <<attached, process_alive, ever_attached, disconnected_ticks, probing_process,
          blocked, quit, settings_hidden_by_cal, cal_stage, overlay_slot>>

TypeOK ==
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
    /\ attached' = TRUE
    /\ process_alive' = TRUE
    /\ ever_attached' = TRUE
    /\ disconnected_ticks' = 0
    /\ probing_process' = FALSE
    /\ UNCHANGED <<blocked, quit, settings_hidden_by_cal, cal_stage, overlay_slot>>

\* Game window disappears while process may stay alive (e.g. hook failure or fullscreen reset)
DetachWindowProcessAlive ==
    /\ ~quit
    /\ attached
    /\ attached' = FALSE
    /\ overlay_slot' = "closed"
    /\ cal_stage' = IF cal_stage \in {"capture", "open"} THEN "idle" ELSE cal_stage
    /\ UNCHANGED <<process_alive, ever_attached, disconnected_ticks, probing_process,
                   blocked, quit, settings_hidden_by_cal>>

\* Game exits cleanly (window and process both gone)
GameExits ==
    /\ ~quit
    /\ process_alive
    /\ process_alive' = FALSE
    /\ attached' = FALSE
    /\ overlay_slot' = "closed"
    /\ cal_stage' = IF cal_stage \in {"capture", "open"} THEN "idle" ELSE cal_stage
    /\ UNCHANGED <<ever_attached, disconnected_ticks, probing_process,
                   blocked, quit, settings_hidden_by_cal>>

\* User opens settings or starts a slot import (blocks auto-close)
OpenSettings ==
    /\ ~quit
    /\ ~blocked
    /\ ~settings_hidden_by_cal
    /\ blocked' = TRUE
    /\ UNCHANGED <<attached, process_alive, ever_attached, disconnected_ticks, probing_process,
                   quit, settings_hidden_by_cal, cal_stage, overlay_slot>>

\* User closes settings (only when visible, not hidden by calibration handoff)
CloseSettings ==
    /\ ~quit
    /\ blocked
    /\ ~settings_hidden_by_cal
    /\ blocked' = FALSE
    /\ UNCHANGED <<attached, process_alive, ever_attached, disconnected_ticks, probing_process,
                   quit, settings_hidden_by_cal, cal_stage, overlay_slot>>

\* User clicks "화면 보정" in Settings window (request_settings_calibration, menu/calibration.rs:179-188)
RequestSettingsCalibration ==
    /\ ~quit
    /\ attached
    /\ blocked
    /\ cal_stage = "idle"
    /\ ~settings_hidden_by_cal
    /\ settings_hidden_by_cal' = TRUE
    /\ cal_stage' = "fg"
    /\ UNCHANGED <<attached, process_alive, ever_attached, disconnected_ticks, probing_process,
                   blocked, quit, overlay_slot>>

\* poll_settings_calibration advances fg -> capture -> open (menu/calibration.rs:203-215)
AdvanceCalibration ==
    /\ ~quit
    /\ attached
    /\ cal_stage \in {"fg", "capture"}
    /\ cal_stage' = IF cal_stage = "fg" THEN "capture" ELSE "open"
    /\ UNCHANGED <<attached, process_alive, ever_attached, disconnected_ticks, probing_process,
                   blocked, quit, settings_hidden_by_cal, overlay_slot>>

\* poll_settings_calibration restores settings window when detached or calibration finishes (menu/calibration.rs:192-228)
FinishOrAbortCalibration ==
    /\ ~quit
    /\ settings_hidden_by_cal
    /\ (~attached \/ cal_stage = "open")
    /\ settings_hidden_by_cal' = FALSE
    /\ cal_stage' = "idle"
    /\ UNCHANGED <<attached, process_alive, ever_attached, disconnected_ticks, probing_process,
                   blocked, quit, overlay_slot>>

\* User queues an overlay open from tray while attached (OverlaySlot::request_tray_toggle)
QueueOverlayOpen ==
    /\ ~quit
    /\ attached
    /\ overlay_slot = "closed"
    /\ overlay_slot' = "queued"
    /\ UNCHANGED <<attached, process_alive, ever_attached, disconnected_ticks, probing_process,
                   blocked, quit, settings_hidden_by_cal, cal_stage>>

\* Foreground sync consumes OverlaySlot::Queued and opens window (OverlaySlot::take_queued -> set_open)
ConsumeOverlayOpen ==
    /\ ~quit
    /\ attached
    /\ overlay_slot = "queued"
    /\ overlay_slot' = "open"
    /\ UNCHANGED <<attached, process_alive, ever_attached, disconnected_ticks, probing_process,
                   blocked, quit, settings_hidden_by_cal, cal_stage>>

\* User closes open overlay or cancels queued overlay (OverlaySlot::take_open / cancel_queued)
CloseOrCancelOverlay ==
    /\ ~quit
    /\ overlay_slot \in {"queued", "open"}
    /\ overlay_slot' = "closed"
    /\ UNCHANGED <<attached, process_alive, ever_attached, disconnected_ticks, probing_process,
                   blocked, quit, settings_hidden_by_cal, cal_stage>>

\* AutoCloseTimer::should_quit tick while detached (lifecycle.rs:76-119)
AutoCloseTick ==
    /\ ~quit
    /\ ~attached
    /\ IF ~ever_attached \/ blocked
       THEN /\ disconnected_ticks' = 0
            /\ UNCHANGED <<probing_process, quit>>
       ELSE IF probing_process
            THEN IF process_alive
                 THEN /\ disconnected_ticks' = 0
                      /\ UNCHANGED <<probing_process, quit>>
                 ELSE IF disconnected_ticks < 2
                      THEN /\ disconnected_ticks' = disconnected_ticks + 1
                           /\ UNCHANGED <<probing_process, quit>>
                      ELSE /\ quit' = TRUE
                           /\ UNCHANGED <<disconnected_ticks, probing_process>>
            ELSE IF disconnected_ticks < 2
                 THEN /\ disconnected_ticks' = disconnected_ticks + 1
                      /\ UNCHANGED <<probing_process, quit>>
                 ELSE IF process_alive
                      THEN /\ probing_process' = TRUE
                           /\ disconnected_ticks' = 0
                           /\ UNCHANGED quit
                      ELSE /\ quit' = TRUE
                           /\ UNCHANGED <<disconnected_ticks, probing_process>>
    /\ UNCHANGED <<attached, process_alive, ever_attached, blocked,
                   settings_hidden_by_cal, cal_stage, overlay_slot>>

\* Terminal absorbing action so TLC does not report deadlock on clean auto-close quit
Done ==
    /\ quit
    /\ UNCHANGED vars

Next ==
    \/ AttachGame
    \/ DetachWindowProcessAlive
    \/ GameExits
    \/ OpenSettings
    \/ CloseSettings
    \/ RequestSettingsCalibration
    \/ AdvanceCalibration
    \/ FinishOrAbortCalibration
    \/ QueueOverlayOpen
    \/ ConsumeOverlayOpen
    \/ CloseOrCancelOverlay
    \/ AutoCloseTick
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
