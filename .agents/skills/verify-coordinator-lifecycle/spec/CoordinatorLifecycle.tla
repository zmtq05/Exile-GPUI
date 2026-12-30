---- MODULE CoordinatorLifecycle ----
(*
 * Formal model of Exile-GPUI's Coordinator game attachment lifecycle,
 * AutoCloseTimer (disconnect countdown + process liveness probing),
 * Calibration settings-window handoff, and representative window-backed overlay.
 *
 * Rust at 2150aa53:
 *   - crates/app/src/app/coordinator/lifecycle.rs (AutoCloseTimer)
 *   - crates/app/src/app/coordinator/attachment.rs (poll_attachment, detach_game)
 *   - crates/app/src/app/coordinator/calibration.rs (CalibrationPhase, SettingsCalibration)
 *   - crates/app/src/app/coordinator/menu/calibration.rs (settings handoff)
 *   - crates/app/src/app/coordinator/{overlays,tray,qol,map_tracker,panels,hold_view}.rs (OverlaySlot)
 *   - crates/app/src/app/slots.rs (SlotOverlay, guide_select_allowed)
 *)
EXTENDS Naturals, Sequences, FiniteSets

VARIABLES
    health,                 \* hook feedback and recent unexpected exits
    attached,               \* Coordinator.attached.is_some()
    process_alive,          \* game::is_process_running()
    ever_attached,          \* AutoCloseTimer.ever_attached
    disconnected_ticks,     \* 0 = None, 1 = counting, 2 = expired
    probing_process,        \* AutoCloseTimer.probing_process
    blocked,                \* combined auto-close decision, excluding slot selection
    settings_open,          \* SettingsDoor.open.is_some()
    unsettled,              \* pending or failed settings, slots, notes or alarms
    disabled_tick,          \* last detached timer sample used zero minutes
    test_requested,         \* SettingsHandoff::Test fixed at request time
    slots_open,             \* SlotOverlay::is_open(), the slot selection over the game
    quit,                   \* Coordinator main loop exited
    settings_hidden_by_cal, \* originating window is still tracked, not a visibility sample
    cal_stage,              \* "idle" | "fg" | "capture" | "test" | "open" | "restore"
    cal_delivery,           \* separate recipients of restoration and test publication
    overlay_slot,           \* representative OverlaySlot<W>: "closed" | "queued" | "open"
    reconnect_blocked,      \* unexpected hook exit exhausted the restart budget
    restart_failed,         \* game-switch restart failure latch
    probe_ready             \* first probe or interval elapsed

inputs == <<settings_open, unsettled, disabled_tick, test_requested>>
NoDelivery == [restore |-> "none", result |-> "none"]
Recipients == {"none", "original", "replacement"}

core == <<inputs, attached, process_alive, ever_attached, disconnected_ticks, probing_process,
          blocked, slots_open, quit, settings_hidden_by_cal, cal_stage, cal_delivery, overlay_slot, reconnect_blocked, restart_failed, probe_ready>>

vars == <<core, health>>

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
    /\ settings_open \in BOOLEAN
    /\ unsettled \in BOOLEAN
    /\ disabled_tick \in BOOLEAN
    /\ test_requested \in BOOLEAN
    /\ cal_delivery \in [restore: Recipients, result: Recipients]
    /\ overlay_slot \in {"closed", "queued", "open"}

BaseInit ==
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
    /\ cal_delivery = NoDelivery
    /\ settings_open = FALSE
    /\ unsettled = FALSE
    /\ disabled_tick = FALSE
    /\ test_requested = FALSE
    /\ overlay_slot = "closed"

\* Game starts and Coordinator attaches (attach_game)
AttachGame ==
    /\ ~quit
    /\ cal_delivery' = NoDelivery
    /\ disabled_tick' = FALSE
    /\ UNCHANGED <<settings_open, unsettled, test_requested>>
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
    /\ cal_delivery' = NoDelivery
    /\ UNCHANGED inputs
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
    /\ cal_delivery' = NoDelivery
    /\ UNCHANGED inputs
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
    /\ cal_delivery' = NoDelivery
    /\ UNCHANGED inputs
    /\ ~process_alive
    /\ process_alive' = TRUE
    /\ UNCHANGED <<slots_open, attached, ever_attached, disconnected_ticks, probing_process, blocked,
                   quit, settings_hidden_by_cal, cal_stage, overlay_slot, reconnect_blocked, restart_failed, probe_ready>>

\* Window and process both gone. Dropping the only running game from the list looks the same,
\* because is_process_running searches the listed names.
GameExits ==
    /\ ~quit
    /\ cal_delivery' = NoDelivery
    /\ UNCHANGED inputs
    /\ process_alive
    /\ process_alive' = FALSE
    /\ attached' = FALSE
    /\ slots_open' = FALSE
    /\ overlay_slot' = "closed"
    /\ cal_stage' = IF cal_stage \in {"capture", "test", "open"} THEN "restore" ELSE cal_stage
    /\ UNCHANGED <<ever_attached, disconnected_ticks, probing_process,
                   blocked, quit, settings_hidden_by_cal, reconnect_blocked, restart_failed, probe_ready>>

\* The editor and outstanding saves can block independently.
OpenSettings ==
    /\ ~quit
    /\ cal_delivery' = NoDelivery
    /\ ~settings_open
    /\ settings_open' = TRUE
    /\ blocked' = TRUE
    /\ UNCHANGED <<unsettled, disabled_tick, test_requested>>
    /\ UNCHANGED <<slots_open, attached, process_alive, ever_attached, disconnected_ticks, probing_process,
                   quit, settings_hidden_by_cal, cal_stage, overlay_slot, reconnect_blocked, restart_failed, probe_ready>>

\* Losing the window leaves the handoff pending and does not clear a save.
CloseSettings ==
    /\ ~quit
    /\ cal_delivery' = NoDelivery
    /\ settings_open
    /\ settings_open' = FALSE
    /\ settings_hidden_by_cal' = FALSE
    /\ blocked' = unsettled
    /\ UNCHANGED <<unsettled, disabled_tick, test_requested>>
    /\ UNCHANGED <<slots_open, attached, process_alive, ever_attached, disconnected_ticks, probing_process,
                   quit, cal_stage, overlay_slot, reconnect_blocked, restart_failed, probe_ready>>

ChangeUnsettled ==
    /\ ~quit
    /\ cal_delivery' = NoDelivery
    /\ unsettled' = ~unsettled
    /\ blocked' = (settings_open \/ unsettled')
    /\ UNCHANGED <<settings_open, disabled_tick, test_requested, slots_open, attached, process_alive,
                   ever_attached, disconnected_ticks, probing_process, quit, settings_hidden_by_cal,
                   cal_stage, overlay_slot, reconnect_blocked, restart_failed, probe_ready>>

\* guide_select_allowed and open_for_missing_pob need a game and no active calibration.
\* The foreground wait is not active yet, so the selection can still open there.
OpenSlotSelection ==
    /\ ~quit
    /\ cal_delivery' = NoDelivery
    /\ UNCHANGED inputs
    /\ attached
    /\ ~slots_open
    /\ cal_stage \in {"idle", "fg"}
    /\ slots_open' = TRUE
    /\ UNCHANGED <<attached, process_alive, ever_attached, disconnected_ticks, probing_process, blocked,
                   quit, settings_hidden_by_cal, cal_stage, overlay_slot, reconnect_blocked, restart_failed, probe_ready>>

CloseSlotSelection ==
    /\ ~quit
    /\ cal_delivery' = NoDelivery
    /\ UNCHANGED inputs
    /\ slots_open
    /\ slots_open' = FALSE
    /\ UNCHANGED <<attached, process_alive, ever_attached, disconnected_ticks, probing_process, blocked,
                   quit, settings_hidden_by_cal, cal_stage, overlay_slot, reconnect_blocked, restart_failed, probe_ready>>

\* User clicks "화면 보정" in Settings window (request_settings_calibration, menu/calibration.rs)
RequestSettingsCalibration ==
    /\ ~quit
    /\ cal_delivery' = NoDelivery
    /\ UNCHANGED <<settings_open, unsettled, disabled_tick>>
    /\ attached
    /\ settings_open
    /\ test_requested' \in BOOLEAN
    /\ (slots_open => test_requested')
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
    /\ cal_delivery' = NoDelivery
    /\ UNCHANGED inputs
    /\ attached
    /\ cal_stage \in {"fg", "capture"}
    /\ cal_stage' = (IF cal_stage = "capture" THEN "open"
                     ELSE IF test_requested THEN "test" ELSE "capture")
    /\ (cal_stage' = "capture" => ~slots_open)
    /\ UNCHANGED <<slots_open, attached, process_alive, ever_attached, disconnected_ticks, probing_process,
                   blocked, quit, settings_hidden_by_cal, overlay_slot, reconnect_blocked, restart_failed, probe_ready>>

\* Only the door, not an unrelated save, can supply a recipient.
CurrentRecipient ==
    IF ~settings_open THEN "none" ELSE IF settings_hidden_by_cal THEN "original" ELSE "replacement"

EndHandoff(deliverResult) ==
    /\ ~quit
    /\ cal_stage # "idle"
    /\ LET restore == settings_hidden_by_cal
           publish == deliverResult /\ settings_hidden_by_cal
       IN cal_delivery' = [restore |-> IF restore THEN CurrentRecipient ELSE "none",
                           result |-> IF publish THEN CurrentRecipient ELSE "none"]
    /\ test_requested' = FALSE
    /\ UNCHANGED <<settings_open, unsettled, disabled_tick>>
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
    /\ cal_delivery' = NoDelivery
    /\ UNCHANGED inputs
    /\ attached
    /\ overlay_slot = "closed"
    /\ overlay_slot' = "queued"
    /\ UNCHANGED <<slots_open, attached, process_alive, ever_attached, disconnected_ticks, probing_process,
                   blocked, quit, settings_hidden_by_cal, cal_stage, reconnect_blocked, restart_failed, probe_ready>>

\* take_queued clears the request before opening, even if creating a window fails.
ConsumeOverlayOpen ==
    /\ ~quit
    /\ cal_delivery' = NoDelivery
    /\ UNCHANGED inputs
    /\ attached
    /\ overlay_slot = "queued"
    /\ overlay_slot' \in {"open", "closed"}
    /\ UNCHANGED <<slots_open, attached, process_alive, ever_attached, disconnected_ticks, probing_process,
                   blocked, quit, settings_hidden_by_cal, cal_stage, reconnect_blocked, restart_failed, probe_ready>>

\* Tray toggle in foreground opens immediately (OverlayToggle::OpenNow).
OpenOverlayNow ==
    /\ ~quit
    /\ cal_delivery' = NoDelivery
    /\ UNCHANGED inputs
    /\ attached
    /\ overlay_slot = "closed"
    /\ overlay_slot' = "open"
    /\ UNCHANGED <<slots_open, attached, process_alive, ever_attached, disconnected_ticks, probing_process,
                   blocked, quit, settings_hidden_by_cal, cal_stage, reconnect_blocked, restart_failed, probe_ready>>

\* Toggle, window close, or foreground loss closes an open slot; a queued request can be canceled.
CloseOrCancelOverlay ==
    /\ ~quit
    /\ cal_delivery' = NoDelivery
    /\ UNCHANGED inputs
    /\ overlay_slot \in {"queued", "open"}
    /\ overlay_slot' = "closed"
    /\ UNCHANGED <<slots_open, attached, process_alive, ever_attached, disconnected_ticks, probing_process,
                   blocked, quit, settings_hidden_by_cal, cal_stage, reconnect_blocked, restart_failed, probe_ready>>

\* A sampled probe becomes eligible again after the abstract interval.
ProbeIntervalElapsed ==
    /\ ~quit
    /\ cal_delivery' = NoDelivery
    /\ UNCHANGED inputs
    /\ ~probe_ready
    /\ probe_ready' = TRUE
    /\ UNCHANGED <<slots_open, attached, process_alive, ever_attached, disconnected_ticks, probing_process,
                   blocked, quit, settings_hidden_by_cal, cal_stage, overlay_slot,
                   reconnect_blocked, restart_failed>>

EarlyProbeDue == (reconnect_blocked \/ restart_failed \/ probing_process) /\ probe_ready

\* AutoCloseTimer::should_quit while detached (lifecycle.rs).
AutoCloseTick ==
    /\ ~quit
    /\ cal_delivery' = NoDelivery
    /\ disabled_tick' = FALSE
    /\ UNCHANGED <<settings_open, unsettled, test_requested>>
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

\* A zero-minute sample resets the timer but preserves process-monitoring mode.
DisabledTick ==
    /\ ~quit /\ ~attached
    /\ cal_delivery' = NoDelivery
    /\ disabled_tick' = TRUE
    /\ disconnected_ticks' = 0 /\ probe_ready' = TRUE
    /\ UNCHANGED <<settings_open, unsettled, test_requested, slots_open, attached, process_alive,
                   ever_attached, probing_process, blocked, quit, settings_hidden_by_cal, cal_stage,
                   overlay_slot, reconnect_blocked, restart_failed>>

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

CoordinatorNext ==
    \/ AttachGame
    \/ DetachWindowProcessAlive
    \/ HookReconnectBlocked
    \/ GameSwitchRestartFailed
    \/ GameProcessStarts
    \/ GameExits
    \/ OpenSettings
    \/ CloseSettings
    \/ ChangeUnsettled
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
    \/ DisabledTick
    \/ ProbeIntervalElapsed
    \/ Done

\* One hook at a time. A delayed poll can cross the 300-second boundary.
HookTimes == {0, 10, 20, 299, 300, 310, 600}
HookStart(mode) == [phase |-> mode, history |-> <<>>, at |-> 0, earliest |-> 0]
HookInit == BaseInit /\ health = HookStart("search")
Init == (BaseInit /\ health = HookStart("main")) \/ HookInit

HookFind ==
    /\ health.phase = "search" /\ ~quit /\ ~reconnect_blocked
    /\ IF process_alive THEN UNCHANGED core ELSE GameProcessStarts
    /\ health' = [health EXCEPT !.phase = "starting"]
\* A lost game stops the temporary handle before publication. An install
\* error with a live game still publishes an attachment without feedback.
HookInstall ==
    /\ health.phase = "starting"
    /\ \/ /\ GameExits
          /\ health' = [health EXCEPT !.phase = "search"]
       \/ /\ AttachGame
          /\ \E mode \in {"hook", "fallback"}:
               health' = [health EXCEPT !.phase = mode]
HookSignal ==
    /\ health.phase = "hook"
    /\ UNCHANGED core
    /\ \E at \in HookTimes:
        /\ at >= health.earliest
        /\ health' = [health EXCEPT !.phase = "reported", !.at = at, !.earliest = at + 1]
\* An intentional stop, loss of the weak handle or settings detachment
\* before the next poll leaves no report on the next attachment.
HookDetach ==
    /\ health.phase \in {"hook", "fallback", "reported"}
    /\ DetachWindowProcessAlive
    /\ health' = [health EXCEPT !.phase = "search", !.at = 0]
HookTake ==
    /\ health.phase = "reported"
    /\ UNCHANGED core
    /\ \E delay \in 0..1:
        health' = [health EXCEPT !.phase = "taken", !.earliest = @ + delay]
HookRecord ==
    /\ health.phase = "taken"
    /\ LET prev == health.history
           recent == {i \in 1..Len(prev): health.at < prev[i] + 300}
           stop == Cardinality(recent) >= 3
           keep == IF Len(prev) = 3 THEN Tail(prev) ELSE prev
       IN /\ DetachWindow(stop)
          /\ health' = [health EXCEPT !.phase = IF stop THEN "locked" ELSE "search",
                    !.history = IF stop THEN prev ELSE Append(keep, health.at), !.at = 0]
HookTimer ==
    /\ health.phase \in {"search", "locked"}
    /\ UNCHANGED health
    /\ (GameExits \/ GameProcessStarts \/ AutoCloseTick \/ ProbeIntervalElapsed \/ Done)
HookStep ==
    \/ HookFind \/ HookInstall \/ HookSignal \/ HookDetach
    \/ HookTake \/ HookRecord \/ HookTimer
Next ==
    \/ /\ health.phase = "main" /\ UNCHANGED health
       /\ CoordinatorNext
    \/ HookStep

HookState ==
    health.phase # "main" =>
        /\ health.phase \in {"search", "starting", "hook", "fallback", "reported", "taken", "locked"}
        /\ (attached <=> health.phase \in {"hook", "fallback", "reported", "taken"})
        /\ (reconnect_blocked <=> health.phase = "locked")
        /\ Len(health.history) <= 3 /\ health.at \in HookTimes
        /\ \A i \in 1..Len(health.history):
            /\ health.history[i] \in HookTimes
            /\ health.history[i] < health.earliest
            /\ (i > 1 => health.history[i-1] < health.history[i])
        /\ (health.phase \notin {"reported", "taken"} => health.at = 0)
        /\ (health.phase = "search" /\ ~quit => ENABLED (Next /\ health'.phase = "starting"))
        /\ (health.phase = "starting" =>
            /\ ENABLED (Next /\ health'.phase = "hook")
            /\ ENABLED (Next /\ health'.phase = "fallback")
            /\ ENABLED (Next /\ health'.phase = "search" /\ ~process_alive'))
        /\ (health.phase = "fallback" => ~ENABLED (Next /\ health'.phase = "reported"))
        /\ (health.phase = "hook" =>
             \A at \in HookTimes: at >= health.earliest =>
                 ENABLED (Next /\ health'.phase = "reported" /\ health'.at = at))
        /\ (health.phase = "reported" =>
            /\ ENABLED (Next /\ health'.phase = "search" /\ ~attached')
            /\ \A delay \in 0..1:
                ENABLED (Next /\ health'.phase = "taken" /\ health'.earliest = health.at + delay + 1))
\* Independent oracle: with at most three ordered times only the oldest
\* determines exhaustion. The retained suffix must be the two newest.
HookWindowPolicy ==
    [][(health.phase # "main") =>
        LET prev == health.history
            full == Len(prev) = 3
            lock == full /\ prev[1] + 300 > health.at
        IN IF health.phase = "taken"
           THEN /\ ~attached' /\ reconnect_blocked' = lock
                /\ health'.history =
                    IF lock THEN prev
                    ELSE IF full THEN <<prev[2], prev[3], health.at>>
                    ELSE Append(prev, health.at)
           ELSE /\ health'.history = prev
                /\ reconnect_blocked' = reconnect_blocked
                /\ (health'.phase = "reported" => health.phase = "hook" /\ health'.at >= health.earliest)
                /\ (health.phase = "starting" /\ ~process_alive' => ever_attached' = ever_attached)
                /\ (health.phase = "locked" => health'.phase = "locked")
                /\ (health'.phase = "taken" =>
                     health.phase = "reported" /\ health'.at = health.at)]_vars
HookBusy == health.phase \in {"starting", "reported", "taken"}
HookProgress ==
    WF_vars(HookBusy /\ Next) =>
        /\ (health.phase = "starting" ~> (attached \/ health.phase = "search"))
        /\ (health.phase \in {"reported", "taken"} ~> ~attached)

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
    /\ cal_delivery.restore # "replacement"
    /\ cal_delivery.result # "replacement"

TestNeverOpensEditor ==
    [][cal_stage = "test" => cal_stage' # "open"]_vars

\* Only a completed full-client capture can open the editor.
EditorRequiresCaptureStage ==
    [][(cal_stage # "open" /\ cal_stage' = "open") => cal_stage = "capture"]_vars

QueuedOpenConsumed ==
    overlay_slot = "queued" =>
        /\ ENABLED (ConsumeOverlayOpen /\ overlay_slot' = "closed")
        /\ ENABLED (ConsumeOverlayOpen /\ overlay_slot' = "open")
AllBlockersCount == blocked = (settings_open \/ unsettled)
DisabledClearsTimer == disabled_tick => disconnected_ticks = 0 /\ probe_ready /\ ~quit
HandoffHasOrigin == settings_hidden_by_cal => settings_open /\ cal_stage # "idle"
RequestKindPreserved ==
    /\ (cal_stage \in {"capture", "open"} => ~test_requested)
    /\ (cal_stage = "test" => test_requested)
CheckSlotsAtRequest ==
    [][(cal_stage = "idle" /\ cal_stage' = "fg" /\ slots_open) => test_requested']_vars
RestorationMatchesOrigin ==
    [][(cal_stage # "idle" /\ cal_stage' = "idle") =>
       cal_delivery'.restore = (IF settings_hidden_by_cal THEN "original" ELSE "none")]_vars
ValidTestCanPublish ==
    cal_stage = "test" /\ settings_hidden_by_cal =>
        ENABLED (CompleteCalibrationTest /\ cal_delivery'.result = "original")
OnlyTestPublishes ==
    [][cal_delivery'.result # "none" =>
       (cal_stage = "test" /\ settings_hidden_by_cal /\ cal_stage' = "idle")]_vars

\* With no new blockers or game, periodic enabled ticks and interval expiry suffice.
CanExpire == ever_attached /\ ~attached /\ ~process_alive /\ ~blocked /\ ~slots_open /\ ~disabled_tick
TimerProgress ==
    (WF_vars(~disabled_tick /\ AutoCloseTick /\ Next) /\ WF_vars(ProbeIntervalElapsed /\ Next)) =>
        (CanExpire ~> (quit \/ ~CanExpire))

\* The user may keep an editor open indefinitely. Waiting and cleanup have a deadline
\* or a ready-to-restore poll, assuming the coordinator continues servicing them.
PollHandoff == cal_stage # "open" /\ FinishOrAbortCalibration /\ Next
HandoffProgress ==
    WF_vars(PollHandoff) =>
        (settings_hidden_by_cal ~> (~settings_hidden_by_cal \/ cal_stage = "open"))
====
