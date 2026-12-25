---- MODULE Win32HookCapture ----
(*
 * Formal model of Exile-GPUI's Win32 cross-thread protocols, synced to 74a9590a:
 *   - "menu":  hook::MenuWatch RwLock rect publication and hit_test (outside, contains),
 *              including panels.rs search_repositioned -> hook.update_item_menu_rect and
 *              map_info.rs activation without a rect
 *   - "key":   스캔 코드별 Press와 최초 눌림을 전달한 대상 (dispatch.rs)
 *   - "wgc":   WgcCapturer closed flag vs frame/cached-frame return (capture/wgc.rs)
 *   - "wheel": Mode::Wheel modified-wheel pass-through and Mode::Default gem-links wheel
 *              (controls.rs and thread.rs set_links_wheel, controls.rs links_wheel_passes,
 *              mouse.rs wheel_watch_needs_mouse / remove_mouse_hook / handle_mouse, mode.rs sync_mode_at / mouse_watchdog, foreground.rs)
 *   - "cal":   보정 키 소유권 (keyboard.rs, dispatch.rs의 Press::Calibration)
 *   - "retry": EventRetry for a consumed Omni press under a full hook queue
 *              (dispatch.rs Completion::OmniHold/OmniRelease, EventRetry::emit/flush,
 *              accepts_input, cancel_omni; keyboard.rs trailing Omni Release, emit_deadlines
 *              Long; state.rs observe_mode; foreground.rs watchdog flush; consumer
 *              omni_input.rs omni_down)
 *
 * The parts share no variable. `part` picks one part per behavior, so TLC explores the
 * sum of the parts instead of their product. Every invariant reads one part only, so a
 * state that breaks it in the product projects to a reachable state of that part alone.
 *)
EXTENDS Naturals, Sequences

CONSTANTS
    Parts,           \* subset of {"menu", "key", "wgc", "wheel", "cal", "retry"}
    Modes,           \* subset of {"Default", "Wheel"} reachable by the wheel part
    WatchSet,        \* subset of {"off", "fixed", "scroll"}; must contain "off"
    UseModifiers,    \* Ctrl/Shift/Alt/Win toggles
    UseContention,   \* links_wheel try_read() may lose to a writer
    UseFront,        \* an acquire popup or item menu may lie under the pointer
    UseInstallFail,  \* SetWindowsHookExW may fail in sync_mode_at
    UseForeground    \* game foreground may change

VARIABLES
    part,
    \* mw_rect는 사각형을 발행한 메뉴 ID다. 0이면 영역이 없다(None).
    \* mw_write_id는 쓰기 잠금을 놓기 전에 게시할 ID다.
    mw_next_id, mw_requested, mw_ready, mw_id, mw_lock, mw_rect, mw_version, mw_write_id,
    mw_reader_id, torn_rect_observed,
    \* Dispatcher single-key disposition
    key_press, key_delivery, key_other, \* 현재 소유자와 게임에 넘긴 반대 출처의 눌림.
    \* WGC capture session
    wgc_session,         \* "none" | "active"
    wgc_closed,          \* Session::closed (set by GraphicsCaptureItem::Closed)
    wgc_cache,           \* Session::previous holds a cached frame
    wgc_pc,              \* "idle" | "selected" | "checked" : WgcCapturer::capture_region progress
    wgc_frame,           \* select_capture_frame returned a new frame
    wgc_passed_closed,   \* the post-select check point was passed while closed was set
    wgc_stale_returned,  \* a frame was returned after passing the check point while closed
    \* Mode::Wheel / Mode::Default wheel disposition
    wh_mode,             \* "Default" | "Wheel" (Mode::Tree is out of scope here)
    wh_mods,             \* Dispatcher::modifier_bits() != 0
    wh_fg,               \* State::game_foreground
    wh_hook,             \* State::mouse_hook.is_some()
    wh_sync_pending,     \* WM_SYNC_MENUS posted by set_links_wheel, not yet handled
    wh_install_failed,   \* a wanted hook is missing because SetWindowsHookExW failed
    lw_watch,            \* Controls::links_wheel RwLock: "off" (None) | "fixed" | "scroll"
    lw_active,           \* Controls::links_wheel_active AtomicBool
    lw_writer,           \* publication phase between the flag and RwLock updates
    wh_modified_emitted, \* a modified wheel produced MouseEvent::Wheel/LinksWheel
    wh_last,             \* "none" | "consumed" | "passed" : last WM_MOUSEWHEEL verdict
    wh_last_mods, wh_last_mode, wh_last_hooked, wh_last_inside,
    wh_last_watch,       \* RwLock content seen by the last WM_MOUSEWHEEL
    wh_last_active,      \* links_wheel_active seen by the last WM_MOUSEWHEEL
    wh_last_event,       \* "none" | "wheel" | "links"
    wh_last_contended,
    wh_last_front,       \* window under the pointer: "none" | "popup" (scrollable acquire popup)
                         \* | "menu" | "menu_busy" (item menu whose rect try_read() failed)
    \* Calibration key (one slot, a Save key: Enter)
    cal_release_pending, \* a re-entrant release will be drained at the next callback
    cal_active,          \* calibration_id() != 0 /\ game_foreground
    cal_phys,            \* the key is physically held
    cal_pressed,         \* Press::Up | Press::Passed | Press::Calibration(id)
    cal_game_down,       \* the initial down of the current physical hold passed to the game
    cal_game_up_eaten,   \* the last transition consumed an up paired with a game down
    cal_last,            \* "none" | "consumed" | "passed" : verdict of the last key-down
    cal_last_fresh,      \* the last key-down was a new physical press, not auto-repeat
    cal_last_active,     \* calibration was active at the last key-down
    cal_last_emitted,    \* the last key-down emitted HookEvent::Calibration
    \* EventRetry for one Omni key (queue capacity RtCap)
    rt_queue,            \* hook event channel contents (oldest first)
    rt_pending,          \* EventRetry::completions holding Omni endings (oldest first)
    rt_key,              \* "up" | "owned" (consumed, latched) | "canceled" (consumed, but
                         \* cancel_omni reset the machine) | "passed" (went to the game)
    rt_long,             \* the deadline already emitted Omni Long for this press
    rt_silent,           \* the last consumed press was canceled and has sent no ending
    rt_prev_silent,      \* rt_silent of the consumed press before that one
    rt_app_down,         \* coordinator omni_down: set by Press/Pending, cleared by Short/Release
    rt_table,            \* the coordinator received Long for the current press (essence table)
    rt_press_while_down, \* the coordinator received a press before the previous press ended
    rt_long_after_end    \* the coordinator received Long after that press had ended

menu_vars == <<mw_next_id, mw_requested, mw_ready, mw_id, mw_lock, mw_rect,
               mw_version, mw_write_id, mw_reader_id, torn_rect_observed>>
key_vars == <<key_press, key_delivery, key_other>>
wgc_vars == <<wgc_session, wgc_closed, wgc_cache, wgc_pc, wgc_frame, wgc_passed_closed,
              wgc_stale_returned>>
wheel_vars == <<wh_mode, wh_mods, wh_fg, wh_hook, wh_sync_pending, wh_install_failed,
                lw_watch, lw_active, lw_writer, wh_modified_emitted,
                wh_last, wh_last_mods, wh_last_mode, wh_last_hooked, wh_last_inside,
                wh_last_watch, wh_last_active, wh_last_event, wh_last_contended, wh_last_front>>
cal_vars == <<cal_release_pending, cal_active, cal_phys, cal_pressed, cal_game_down,
              cal_game_up_eaten, cal_last, cal_last_fresh, cal_last_active, cal_last_emitted>>
rt_vars == <<rt_queue, rt_pending, rt_key, rt_long, rt_silent, rt_prev_silent, rt_app_down,
             rt_table, rt_press_while_down, rt_long_after_end>>
vars == <<part, menu_vars, key_vars, wgc_vars, wheel_vars, cal_vars, rt_vars>>

Watches == {"off", "fixed", "scroll"}
Fronts == {"none", "popup", "menu", "menu_busy"}

MenuFrame == part = "menu" /\ UNCHANGED <<part, key_vars, wgc_vars, wheel_vars, cal_vars, rt_vars>>
KeyFrame == part = "key" /\ UNCHANGED <<part, menu_vars, wgc_vars, wheel_vars, cal_vars, rt_vars>>
WgcFrame == part = "wgc" /\ UNCHANGED <<part, menu_vars, key_vars, wheel_vars, cal_vars, rt_vars>>
WheelFrame == part = "wheel" /\ UNCHANGED <<part, menu_vars, key_vars, wgc_vars, cal_vars, rt_vars>>
CalFrame == part = "cal" /\ UNCHANGED <<part, menu_vars, key_vars, wgc_vars, wheel_vars, rt_vars>>
RetryFrame == part = "retry" /\ UNCHANGED <<part, menu_vars, key_vars, wgc_vars, wheel_vars, cal_vars>>

RtCap == 1
RtEvents == {"press", "short", "long", "release", "other"}
\* Completion::of: the Omni events EventRetry keeps when the queue is full.
OmniEnding == {"short", "long", "release"}
\* Events that end the press for the coordinator (omni_input.rs clears omni_down).
OmniEnd == {"short", "release"}


TypeOK ==
    /\ part \in Parts
    /\ mw_next_id \in 1..2
    /\ mw_requested \in 0..2 /\ mw_ready \in 0..2 /\ mw_id \in 0..2
    /\ mw_lock \in {"free", "read", "write"}
    /\ mw_rect \in 0..2 /\ mw_version \in 0..2
    /\ mw_write_id \in 0..2
    /\ mw_reader_id \in 0..2 /\ torn_rect_observed \in BOOLEAN
    /\ key_press \in {"up", "passed", "blocked", "consume", "observe", "escape", "calibration"}
    /\ key_delivery \in {"up", "game", "hook"} /\ key_other \in BOOLEAN
    /\ wgc_session \in {"none", "active"}
    /\ wgc_closed \in BOOLEAN /\ wgc_cache \in BOOLEAN
    /\ wgc_pc \in {"idle", "selected", "checked"}
    /\ wgc_frame \in BOOLEAN /\ wgc_passed_closed \in BOOLEAN /\ wgc_stale_returned \in BOOLEAN
    /\ wh_mode \in {"Default", "Wheel"}
    /\ wh_mods \in BOOLEAN /\ wh_fg \in BOOLEAN /\ wh_hook \in BOOLEAN
    /\ wh_sync_pending \in BOOLEAN /\ wh_install_failed \in BOOLEAN
    /\ lw_watch \in Watches /\ lw_active \in BOOLEAN /\ lw_writer \in {"idle", "opening", "closing"}
    /\ wh_modified_emitted \in BOOLEAN
    /\ wh_last \in {"none", "consumed", "passed"}
    /\ wh_last_mods \in BOOLEAN /\ wh_last_mode \in {"Default", "Wheel"}
    /\ wh_last_hooked \in BOOLEAN /\ wh_last_inside \in BOOLEAN
    /\ wh_last_watch \in Watches /\ wh_last_active \in BOOLEAN
    /\ wh_last_event \in {"none", "wheel", "links"}
    /\ wh_last_contended \in BOOLEAN /\ wh_last_front \in Fronts
    /\ cal_release_pending \in BOOLEAN /\ cal_active \in BOOLEAN /\ cal_phys \in BOOLEAN
    /\ cal_pressed \in {"up", "passed", "calibration"}
    /\ cal_game_down \in BOOLEAN /\ cal_game_up_eaten \in BOOLEAN
    /\ cal_last \in {"none", "consumed", "passed"}
    /\ cal_last_fresh \in BOOLEAN /\ cal_last_active \in BOOLEAN /\ cal_last_emitted \in BOOLEAN
    /\ rt_queue \in Seq(RtEvents) /\ Len(rt_queue) <= RtCap
    /\ rt_pending \in Seq(OmniEnding) /\ Len(rt_pending) <= 2
    /\ rt_key \in {"up", "owned", "canceled", "passed"}
    /\ rt_long \in BOOLEAN /\ rt_silent \in BOOLEAN /\ rt_prev_silent \in BOOLEAN
    /\ rt_app_down \in BOOLEAN /\ rt_table \in BOOLEAN
    /\ rt_press_while_down \in BOOLEAN /\ rt_long_after_end \in BOOLEAN

Init ==
    /\ part \in Parts
    /\ mw_next_id = 1
    /\ mw_requested = 0 /\ mw_ready = 0 /\ mw_id = 0
    /\ mw_lock = "free" /\ mw_rect = 0 /\ mw_version = 0
    /\ mw_write_id = 0 /\ mw_reader_id = 0 /\ torn_rect_observed = FALSE
    /\ key_press = "up" /\ key_delivery = "up" /\ key_other = FALSE
    /\ wgc_session = "none" /\ wgc_closed = FALSE /\ wgc_cache = FALSE /\ wgc_pc = "idle"
    /\ wgc_frame = FALSE /\ wgc_passed_closed = FALSE /\ wgc_stale_returned = FALSE
    /\ wh_mode = "Default" /\ wh_mods = FALSE /\ wh_fg = TRUE /\ wh_hook = FALSE
    /\ wh_sync_pending = FALSE /\ wh_install_failed = FALSE
    /\ lw_watch = "off" /\ lw_active = FALSE /\ lw_writer = "idle"
    /\ wh_modified_emitted = FALSE
    /\ wh_last = "none" /\ wh_last_mods = FALSE /\ wh_last_mode = "Default"
    /\ wh_last_hooked = FALSE /\ wh_last_inside = FALSE /\ wh_last_watch = "off"
    /\ wh_last_active = FALSE /\ wh_last_event = "none" /\ wh_last_contended = FALSE
    /\ wh_last_front = "none"
    /\ cal_release_pending = FALSE /\ cal_active = FALSE /\ cal_phys = FALSE /\ cal_pressed = "up"
    /\ cal_game_down = FALSE /\ cal_game_up_eaten = FALSE
    /\ cal_last = "none" /\ cal_last_fresh = FALSE /\ cal_last_active = FALSE
    /\ cal_last_emitted = FALSE
    /\ rt_queue = <<>> /\ rt_pending = <<>> /\ rt_key = "up" /\ rt_long = FALSE
    /\ rt_silent = FALSE /\ rt_prev_silent = FALSE /\ rt_app_down = FALSE /\ rt_table = FALSE
    /\ rt_press_while_down = FALSE /\ rt_long_after_end = FALSE

\* ---------------------------------------------------------------------------
\* 쓰기 중 try_read 실패는 관찰 상태를 바꾸지 않는다.
\* The coordinator closes one item-menu owner before it prepares or activates another.
PrepareMenu ==
    /\ MenuFrame
    /\ mw_requested = 0 /\ mw_id = 0 /\ mw_lock # "write"
    /\ mw_requested' = mw_next_id
    /\ mw_next_id' = IF mw_next_id < 2 THEN 2 ELSE mw_next_id
    /\ UNCHANGED <<mw_ready, mw_id, mw_lock, mw_rect, mw_version, mw_write_id, mw_reader_id,
                   torn_rect_observed>>

HookConfirmReady ==
    /\ MenuFrame
    /\ mw_requested # 0
    /\ mw_ready' = mw_requested
    /\ UNCHANGED <<mw_next_id, mw_requested, mw_id, mw_lock, mw_rect, mw_version, mw_write_id,
                   mw_reader_id, torn_rect_observed>>

\* MenuWatch::activate with a rect, then MenuWatch::update_rect for the same ID.
WriteRect ==
    /\ MenuFrame
    /\ mw_lock = "free"
    /\ mw_requested # 0 /\ mw_ready = mw_requested
    /\ mw_id = 0 \/ (mw_id = mw_requested /\ mw_version = 1)
    /\ mw_lock' = "write"
    /\ mw_rect' = mw_requested
    /\ mw_version' = IF mw_id = 0 THEN 1 ELSE 2
    /\ mw_write_id' = mw_requested
    /\ UNCHANGED <<mw_next_id, mw_requested, mw_ready, mw_id, mw_reader_id, torn_rect_observed>>

\* MenuWatch::activate(id, None): a held map-info window takes Esc but ignores clicks
\* outside it (map_info.rs), so it neither prepares the watch nor waits for the mouse hook.
ActivateWithoutRect ==
    /\ MenuFrame
    /\ mw_lock = "free"
    /\ mw_requested = 0 /\ mw_id = 0
    /\ mw_lock' = "write"
    /\ mw_rect' = 0
    /\ mw_version' = 1
    /\ mw_write_id' = mw_next_id
    /\ mw_next_id' = IF mw_next_id < 2 THEN 2 ELSE mw_next_id
    /\ UNCHANGED <<mw_requested, mw_ready, mw_id, mw_reader_id, torn_rect_observed>>

PublishMenu ==
    /\ MenuFrame
    /\ mw_lock = "write"
    /\ mw_id' = mw_write_id /\ mw_lock' = "free" /\ mw_write_id' = 0
    /\ UNCHANGED <<mw_next_id, mw_requested, mw_ready, mw_rect, mw_version, mw_reader_id, torn_rect_observed>>

ClearMenu ==
    /\ MenuFrame
    /\ mw_lock # "write"
    /\ mw_id' = 0 /\ mw_requested' = 0
    /\ UNCHANGED <<mw_next_id, mw_ready, mw_lock, mw_rect, mw_version, mw_write_id, mw_reader_id,
                   torn_rect_observed>>

\* MenuWatch::hit_test, shared by outside (clicks) and contains (gem-links wheel).
ReadMenu ==
    /\ MenuFrame
    /\ mw_lock = "free"
    /\ mw_lock' = "read" /\ mw_reader_id' = mw_id
    /\ UNCHANGED <<mw_next_id, mw_requested, mw_ready, mw_id, mw_rect, mw_version, mw_write_id, torn_rect_observed>>

\* A menu without a rect yields no hit-test result.
FinishRead ==
    /\ MenuFrame
    /\ mw_lock = "read"
    /\ torn_rect_observed' = (torn_rect_observed
           \/ (mw_reader_id # 0 /\ mw_rect # 0 /\ mw_reader_id # mw_rect))
    /\ mw_lock' = "free" /\ mw_reader_id' = 0
    /\ UNCHANGED <<mw_next_id, mw_requested, mw_ready, mw_id, mw_rect, mw_version, mw_write_id>>

MenuNext ==
    \/ PrepareMenu \/ HookConfirmReady \/ WriteRect \/ ActivateWithoutRect \/ PublishMenu
    \/ ClearMenu \/ ReadMenu \/ FinishRead

\* ---------------------------------------------------------------------------
\* Dispatcher::reconcile_key는 처음 확인한 누름만 게임에 맡긴다.
ReconcilePress(press, down) ==
    IF ~down THEN "up" ELSE IF press = "up" THEN "passed" ELSE press

\* "blocked"는 검색칸과 빠른 메모의 글쇠, 북마크 키, 숫자 키, 오버레이를 닫는 Esc도 뜻한다.
KeyDown(press, recipient) ==
    /\ KeyFrame
    /\ key_press = "up"
    /\ key_press' = press
    /\ key_delivery' = recipient
    /\ UNCHANGED key_other

\* 판정을 취소해도 반복과 뗌의 전달 대상은 유지한다.
KeyCancel ==
    /\ KeyFrame
    /\ key_press \in {"consume", "observe", "escape"}
    /\ key_press' = IF key_press = "observe" THEN "passed" ELSE "blocked"
    /\ UNCHANGED <<key_delivery, key_other>>

\* 먼저 누른 쪽이 동작을 맡는다. 반대 출처는 반복과 뗌까지 게임으로 보낸다.
KeyOverlap ==
    /\ KeyFrame
    /\ key_press /= "up"
    /\ key_other' = ~key_other
    /\ UNCHANGED <<key_press, key_delivery>>

KeyPassedDuringReentry ==
    /\ KeyFrame
    /\ key_press' = "passed"
    /\ key_delivery' = "game"
    /\ UNCHANGED key_other

KeyUp ==
    /\ KeyFrame
    /\ key_press /= "up"
    /\ key_press' = IF key_other THEN "passed" ELSE "up"
    /\ key_delivery' = IF key_other THEN "game" ELSE "up"
    /\ key_other' = FALSE

KeyReconcileHeld ==
    /\ KeyFrame
    /\ key_press' = ReconcilePress(key_press, TRUE)
    /\ key_delivery' = IF key_delivery = "up" THEN "game" ELSE key_delivery
    /\ UNCHANGED key_other

KeyNext ==
    \/ KeyDown("consume", "hook") \/ KeyDown("observe", "game")
    \/ KeyDown("blocked", "hook") \/ KeyDown("passed", "game")
    \/ KeyDown("escape", "hook") \/ KeyDown("calibration", "hook")
    \/ KeyCancel \/ KeyUp \/ KeyReconcileHeld \/ KeyOverlap \/ KeyPassedDuringReentry

\* ---------------------------------------------------------------------------
\* WGC session closed flag vs capture (wgc.rs)

\* capture_region -> bind: a new Session with closed = false, no cache.
WgcBind ==
    /\ WgcFrame
    /\ wgc_session = "none" /\ wgc_pc = "idle"
    /\ wgc_session' = "active"
    /\ wgc_closed' = FALSE /\ wgc_cache' = FALSE
    /\ UNCHANGED <<wgc_pc, wgc_frame, wgc_passed_closed, wgc_stale_returned>>

\* GraphicsCaptureItem::Closed handler registered by bind, any time.
WgcItemClosed ==
    /\ WgcFrame
    /\ wgc_session = "active" /\ ~wgc_closed
    /\ wgc_closed' = TRUE
    /\ UNCHANGED <<wgc_session, wgc_cache, wgc_pc, wgc_frame, wgc_passed_closed, wgc_stale_returned>>

\* capture_with_timing: a closed session is dropped before capture_region.
WgcCaptureDropClosed ==
    /\ WgcFrame
    /\ wgc_session = "active" /\ wgc_pc = "idle" /\ wgc_closed
    /\ wgc_session' = "none" /\ wgc_cache' = FALSE
    /\ UNCHANGED <<wgc_closed, wgc_pc, wgc_frame, wgc_passed_closed, wgc_stale_returned>>

\* select_capture_frame polls try_next_frame -> check_open.
\* Closed -> RO_E_CLOSED -> is_session_invalid -> session = None (capture_with_timing).
WgcSelect ==
    /\ WgcFrame
    /\ wgc_session = "active" /\ wgc_pc = "idle"
    /\ IF wgc_closed
       THEN /\ wgc_session' = "none" /\ wgc_cache' = FALSE
            /\ UNCHANGED <<wgc_pc, wgc_frame>>
       ELSE /\ wgc_pc' = "selected" /\ wgc_frame' \in BOOLEAN
            /\ UNCHANGED <<wgc_session, wgc_cache>>
    /\ UNCHANGED <<wgc_closed, wgc_passed_closed, wgc_stale_returned>>

\* session.check_open()? after selection (capture_region).
WgcCheckOpen ==
    /\ WgcFrame
    /\ wgc_pc = "selected"
    /\ IF wgc_closed
       THEN /\ wgc_session' = "none" /\ wgc_cache' = FALSE /\ wgc_pc' = "idle"
            /\ wgc_frame' = FALSE
            /\ UNCHANGED wgc_passed_closed
       ELSE /\ wgc_pc' = "checked" /\ wgc_passed_closed' = wgc_closed
            /\ UNCHANGED <<wgc_session, wgc_cache, wgc_frame>>
    /\ UNCHANGED <<wgc_closed, wgc_stale_returned>>

\* New frame copied into previous (capture_region), or the deadline path returns the
\* cached frame; with no cache validate_cached_client_size times out.
WgcReturn ==
    /\ WgcFrame
    /\ wgc_pc = "checked"
    /\ wgc_pc' = "idle" /\ wgc_frame' = FALSE
    /\ wgc_cache' = (wgc_cache \/ wgc_frame)
    /\ wgc_stale_returned' = (wgc_stale_returned \/ ((wgc_frame \/ wgc_cache) /\ wgc_passed_closed))
    /\ UNCHANGED <<wgc_session, wgc_closed, wgc_passed_closed>>

WgcNext ==
    \/ WgcBind \/ WgcItemClosed \/ WgcCaptureDropClosed \/ WgcSelect \/ WgcCheckOpen \/ WgcReturn

\* ---------------------------------------------------------------------------
\* Mode::Wheel / Mode::Default gem-links wheel (mouse.rs handle_mouse)
\* WheelGate throttling is abstracted away: a plain wheel that reaches the gate in
\* Mode::Wheel is consumed. Every non-input step clears the snapshot.

ClearLast ==
    /\ wh_last' = "none" /\ wh_last_mods' = FALSE /\ wh_last_mode' = "Default"
    /\ wh_last_hooked' = FALSE /\ wh_last_inside' = FALSE /\ wh_last_watch' = "off"
    /\ wh_last_active' = FALSE /\ wh_last_event' = "none" /\ wh_last_contended' = FALSE
    /\ wh_last_front' = "none"

\* mouse.rs wheel_watch_needs_mouse reads the flag, never the RwLock. The pinned-note
\* flag it also reads is not modeled.
LinksNeedsMouse(fg, active) == fg /\ active

\* sync_mode_at: Mode::Wheel always wants the hook; Mode::Default only for links.
HookWanted(mode, fg, active) == mode = "Wheel" \/ LinksNeedsMouse(fg, active)

EnterWheel ==
    /\ WheelFrame
    /\ "Wheel" \in Modes
    /\ wh_mode = "Default"
    /\ wh_mode' = "Wheel"
    /\ wh_hook' = TRUE
    /\ wh_install_failed' = FALSE
    /\ ClearLast
    /\ UNCHANGED <<wh_mods, wh_modified_emitted, wh_fg, wh_sync_pending,
                   lw_watch, lw_active, lw_writer>>

\* A mouse button (mouse.rs) or an exit key (keyboard.rs verdict.ends_mode) in Mode::Wheel
\* -> end_mode -> remove_mouse_hook.
EndWheel ==
    /\ WheelFrame
    /\ wh_mode = "Wheel"
    /\ wh_mode' = "Default"
    /\ wh_hook' = (wh_hook /\ LinksNeedsMouse(wh_fg, lw_active))
    /\ ClearLast
    /\ UNCHANGED <<wh_mods, wh_modified_emitted, wh_fg, wh_sync_pending,
                   lw_watch, lw_active, lw_writer, wh_install_failed>>

ToggleModifier ==
    /\ WheelFrame
    /\ UseModifiers
    /\ wh_mods' = ~wh_mods
    /\ ClearLast
    /\ UNCHANGED <<wh_mode, wh_modified_emitted, wh_fg, wh_hook, wh_sync_pending,
                   lw_watch, lw_active, lw_writer, wh_install_failed>>

\* foreground.rs set_foreground_with.
ForegroundChange ==
    /\ WheelFrame
    /\ UseForeground
    /\ wh_fg' = ~wh_fg
    /\ IF wh_fg
       THEN /\ wh_mode' = "Default"
            /\ wh_hook' = FALSE
       ELSE /\ wh_hook' = HookWanted(wh_mode, TRUE, lw_active)
            /\ UNCHANGED wh_mode
    /\ wh_install_failed' = (wh_install_failed /\ wh_fg)
    /\ ClearLast
    /\ UNCHANGED <<wh_mods, wh_modified_emitted, wh_sync_pending, lw_watch, lw_active, lw_writer>>

\* Publish the watch before enabling. On close, remove it after clearing the flag.
SetLinksWheelLock ==
    /\ WheelFrame
    /\ \/ /\ lw_writer = "idle"
          /\ lw_watch' \in WatchSet \ {"off", lw_watch}
          /\ lw_writer' = IF lw_active THEN "idle" ELSE "opening"
          /\ UNCHANGED wh_sync_pending
       \/ /\ lw_writer = "closing"
          /\ lw_watch' = "off"
          /\ lw_writer' = "idle"
          /\ wh_sync_pending' = TRUE
    /\ ClearLast
    /\ UNCHANGED <<wh_mode, wh_mods, wh_modified_emitted, wh_fg, wh_hook,
                   wh_install_failed, lw_active>>

\* WM_SYNC_MENUS is posted after both publications on a toggle.
SetLinksWheelFlag ==
    /\ WheelFrame
    /\ \/ /\ lw_writer = "opening"
          /\ lw_active' = TRUE
          /\ lw_writer' = "idle"
          /\ wh_sync_pending' = TRUE
       \/ /\ lw_writer = "idle" /\ lw_active
          /\ lw_active' = FALSE
          /\ lw_writer' = "closing"
          /\ UNCHANGED wh_sync_pending
    /\ ClearLast
    /\ UNCHANGED <<wh_mode, wh_mods, wh_modified_emitted, wh_fg, wh_hook, wh_install_failed,
                   lw_watch>>

\* Hook thread handles WM_SYNC_MENUS -> sync_mode -> sync_mode_at.
SyncMode ==
    /\ WheelFrame
    /\ wh_sync_pending
    /\ wh_sync_pending' = FALSE
    /\ wh_hook' = HookWanted(wh_mode, wh_fg, lw_active)
    /\ wh_install_failed' = FALSE
    /\ ClearLast
    /\ UNCHANGED <<wh_mode, wh_mods, wh_modified_emitted, wh_fg, lw_watch, lw_active, lw_writer>>

\* sync_mode_at needs a new hook but SetWindowsHookExW fails.
SyncHookFail ==
    /\ WheelFrame
    /\ UseInstallFail
    /\ wh_sync_pending
    /\ ~wh_hook
    /\ HookWanted(wh_mode, wh_fg, lw_active)
    /\ wh_sync_pending' = FALSE
    /\ wh_install_failed' = TRUE
    /\ ClearLast
    /\ UNCHANGED <<wh_mode, wh_mods, wh_modified_emitted, wh_fg, wh_hook,
                   lw_watch, lw_active, lw_writer>>

\* mode.rs mouse_watchdog. A failed retry is a stutter step.
WatchdogReinstall ==
    /\ WheelFrame
    /\ wh_hook /= HookWanted(wh_mode, wh_fg, lw_active)
    /\ wh_hook' = HookWanted(wh_mode, wh_fg, lw_active)
    /\ wh_install_failed' = FALSE
    /\ ClearLast
    /\ UNCHANGED <<wh_mode, wh_mods, wh_modified_emitted, wh_fg, wh_sync_pending,
                   lw_watch, lw_active, lw_writer>>

\* The callback enters on the flag and then takes the RwLock. An in-flight
\* callback may still have sampled TRUE before close. None always passes.
\* front is the window under the pointer. A scrollable popup takes the wheel in both modes
\* (popup_passes), an item menu only in Mode::Default (item_menu.contains). contains returns
\* FALSE when try_read() on the menu rect fails ("menu_busy"), so the links branch goes on.
WheelInput ==
    WheelFrame /\
    \E inside \in (IF "scroll" \in WatchSet THEN BOOLEAN ELSE {FALSE}),
       contended \in (IF UseContention THEN BOOLEAN ELSE {FALSE}),
       front \in (IF UseFront THEN Fronts ELSE {"none"}),
       active \in (IF ~lw_active /\ (lw_writer = "closing" \/ lw_watch = "off")
                   THEN BOOLEAN ELSE {lw_active}) :
        LET hooked == wh_hook /\ wh_fg
            wheel == hooked /\ wh_mode = "Wheel" /\ ~wh_mods /\ front /= "popup"
            links == /\ hooked
                     /\ wh_mode = "Default"
                     /\ active
                     /\ lw_watch /= "off"
                     /\ ~wh_mods
                     /\ ~contended
                     /\ ~(lw_watch = "scroll" /\ inside)
                     /\ front \notin {"popup", "menu"}
        IN
        /\ wh_last' = IF wheel \/ links THEN "consumed" ELSE "passed"
        /\ wh_last_event' = IF wheel THEN "wheel" ELSE IF links THEN "links" ELSE "none"
        /\ wh_last_mods' = wh_mods
        /\ wh_last_mode' = wh_mode
        /\ wh_last_hooked' = hooked
        /\ wh_last_inside' = inside
        /\ wh_last_watch' = lw_watch
        /\ wh_last_active' = active
        /\ wh_last_contended' = contended
        /\ wh_last_front' = front
        /\ wh_modified_emitted' = (wh_modified_emitted \/ (wh_mods /\ (wheel \/ links)))
        /\ UNCHANGED <<wh_mode, wh_mods, wh_fg, wh_hook, wh_sync_pending,
                       lw_watch, lw_active, lw_writer, wh_install_failed>>

WheelNext ==
    \/ EnterWheel \/ EndWheel \/ ToggleModifier \/ ForegroundChange
    \/ SetLinksWheelLock \/ SetLinksWheelFlag
    \/ SyncMode \/ SyncHookFail \/ WatchdogReinstall \/ WheelInput

\* ---------------------------------------------------------------------------
\* 보정 저장 키의 반복과 뗌 (keyboard.rs, dispatch.rs)

ClearCal ==
    /\ cal_last' = "none" /\ cal_last_fresh' = FALSE
    /\ cal_last_active' = FALSE /\ cal_last_emitted' = FALSE

\* HookHandle::watch_calibration(Some/None) preserves ownership of held keys.
CalToggle ==
    /\ CalFrame
    /\ cal_active' = ~cal_active
    /\ ClearCal
    /\ cal_game_up_eaten' = FALSE
    /\ UNCHANGED <<cal_phys, cal_pressed, cal_release_pending, cal_game_down>>

\* 보정 키도 최초 눌림에서만 소유자를 결정한다.
CalKeyDown ==
    CalFrame /\
    LET repeat == cal_pressed /= "up" /\ ~cal_release_pending
        owner == IF ~repeat
                 THEN (IF cal_active THEN "calibration" ELSE "passed")
                 ELSE cal_pressed
    IN
    /\ cal_phys' = TRUE
    /\ cal_pressed' = owner
    /\ cal_release_pending' = FALSE
    /\ cal_game_down' = IF cal_phys THEN cal_game_down ELSE owner = "passed"
    /\ cal_game_up_eaten' = FALSE
    /\ cal_last' = IF owner = "calibration" THEN "consumed" ELSE "passed"
    /\ cal_last_fresh' = ~cal_phys
    /\ cal_last_active' = cal_active
    /\ cal_last_emitted' = (cal_active /\ owner = "calibration" /\ ~repeat)
    /\ UNCHANGED cal_active

\* 키를 떼면 일반 키와 같은 슬롯을 비운다.
CalKeyUp ==
    /\ CalFrame
    /\ cal_phys
    /\ cal_phys' = FALSE
    /\ cal_pressed' = "up"
    /\ cal_release_pending' = FALSE
    /\ cal_game_up_eaten' = (cal_game_down /\ cal_pressed = "calibration")
    /\ cal_game_down' = FALSE
    /\ ClearCal
    /\ UNCHANGED cal_active

\* 재진입 중 게임이 받은 누름은 다음 판정 전에 복구한다. 반복이어도 뗌은 게임 몫이다.
CalKeyDownLost ==
    /\ CalFrame
    /\ cal_phys' = TRUE
    /\ cal_pressed' = "passed"
    /\ cal_release_pending' = FALSE
    /\ cal_game_down' = TRUE
    /\ cal_game_up_eaten' = FALSE
    /\ ClearCal
    /\ UNCHANGED cal_active

\* A re-entrant key-up records a release even when State is already borrowed.
CalKeyUpLost ==
    /\ CalFrame
    /\ cal_phys
    /\ cal_phys' = FALSE
    /\ cal_release_pending' = TRUE
    /\ cal_game_down' = FALSE
    /\ cal_game_up_eaten' = FALSE
    /\ ClearCal
    /\ UNCHANGED <<cal_active, cal_pressed>>

\* 재진입 때 기록한 뗌을 먼저 적용한다. 복구 시 처음 관측한 누름은 게임 몫이다.
CalRecover ==
    /\ CalFrame
    /\ cal_active' \in BOOLEAN
    /\ cal_phys' \in BOOLEAN
    /\ cal_pressed' = ReconcilePress(IF cal_release_pending THEN "up" ELSE cal_pressed, cal_phys')
    /\ cal_release_pending' = FALSE
    /\ cal_game_down' = (cal_phys' /\ (~cal_phys \/ cal_game_down))
    /\ cal_game_up_eaten' = FALSE
    /\ ClearCal

CalNext == CalToggle \/ CalKeyDown \/ CalKeyDownLost \/ CalKeyUp \/ CalKeyUpLost \/ CalRecover

\* ---------------------------------------------------------------------------
\* EventRetry and one Omni key (dispatch.rs EventRetry, keyboard.rs handle_key)

\* EventRetry::flush: send retained events oldest first until the queue is full.
RECURSIVE Flush(_, _)
Flush(q, p) ==
    IF p = <<>> \/ Len(q) >= RtCap THEN <<q, p>>
    ELSE Flush(Append(q, Head(p)), Tail(p))

\* EventRetry::emit: flush first; a new event goes out only behind every retained one.
\* An unsent Omni ending is retained; any other unsent event is dropped (overflow).
Emit(q, p, e) ==
    LET f == Flush(q, p) IN
    IF f[2] = <<>> /\ Len(f[1]) < RtCap THEN <<Append(f[1], e), f[2]>>
    ELSE <<f[1], IF e \in OmniEnding THEN Append(f[2], e) ELSE f[2]>>

\* keyboard.rs: Long and its trailing Release from one key-up. The Release follows
\* even when Long was only retained.
Emit2(q, p, e1, e2) ==
    LET a == Emit(q, p, e1) IN Emit(a[1], a[2], e2)

\* An unrelated hook event (DismissItemMenu, wheel, ...) takes the free slot.
RtOther ==
    /\ RetryFrame
    /\ Len(rt_queue) < RtCap
    /\ rt_queue' = Append(rt_queue, "other")
    /\ UNCHANGED <<rt_pending, rt_key, rt_long, rt_silent, rt_prev_silent, rt_app_down,
                   rt_table, rt_press_while_down, rt_long_after_end>>

\* A new Omni down: accepts_input consumes it only after every retained event is sent
\* and a slot is still free; otherwise the key goes to the game.
RtPress ==
    /\ RetryFrame
    /\ rt_key = "up"
    /\ LET f == Flush(rt_queue, rt_pending) IN
       IF f[2] = <<>> /\ Len(f[1]) < RtCap
       THEN /\ rt_queue' = Append(f[1], "press")
            /\ rt_pending' = f[2]
            /\ rt_key' = "owned"
            /\ rt_silent' = FALSE /\ rt_prev_silent' = rt_silent
       ELSE /\ rt_queue' = f[1]
            /\ rt_pending' = f[2]
            /\ rt_key' = "passed"
            /\ UNCHANGED <<rt_silent, rt_prev_silent>>
    /\ rt_long' = FALSE
    /\ UNCHANGED <<rt_app_down, rt_table, rt_press_while_down, rt_long_after_end>>

\* state.rs observe_mode (new Wheel epoch) or on_key in Mode::Wheel -> cancel_omni.
\* A machine that already fired Long keeps its state so that the key-up sends Release.
RtWheelCancel ==
    /\ RetryFrame
    /\ rt_key = "owned" /\ ~rt_long
    /\ rt_key' = "canceled"
    /\ rt_silent' = TRUE
    /\ UNCHANGED <<rt_queue, rt_pending, rt_long, rt_prev_silent, rt_app_down, rt_table,
                   rt_press_while_down, rt_long_after_end>>

\* emit_deadlines: the Omni long-press deadline (ShortLong profile).
RtDeadline ==
    /\ RetryFrame
    /\ rt_key = "owned" /\ ~rt_long
    /\ LET r == Emit(rt_queue, rt_pending, "long") IN
       rt_queue' = r[1] /\ rt_pending' = r[2]
    /\ rt_long' = TRUE
    /\ UNCHANGED <<rt_key, rt_silent, rt_prev_silent, rt_app_down, rt_table,
                   rt_press_while_down, rt_long_after_end>>

\* 정상 뗌과 달리 물리 상태로 복구한 뗌은 짧게 누르기를 실행하지 않는다.
\* 휠 모드가 판정을 취소한 키는 정상 뗌에서 아무것도 보내지 않고, 복구한 뗌은 Release를 보낸다.
RtRelease(recovered) ==
    /\ RetryFrame
    /\ rt_key /= "up"
    /\ IF rt_key = "passed" \/ (rt_key = "canceled" /\ ~recovered)
       THEN UNCHANGED <<rt_queue, rt_pending>>
       ELSE \E r \in IF recovered \/ rt_long
                     THEN {Emit(rt_queue, rt_pending, "release")}
                     ELSE {Emit(rt_queue, rt_pending, "short"),
                           Emit(rt_queue, rt_pending, "release"),
                           Emit2(rt_queue, rt_pending, "long", "release")}:
                /\ rt_queue' = r[1] /\ rt_pending' = r[2]
    /\ rt_silent' = (rt_silent /\ ~(rt_key = "canceled" /\ recovered))
    /\ rt_key' = "up"
    /\ rt_long' = FALSE
    /\ UNCHANGED <<rt_prev_silent, rt_app_down, rt_table, rt_press_while_down, rt_long_after_end>>

\* foreground.rs watchdog: EventRetry::flush.
RtWatchdog ==
    /\ RetryFrame
    /\ rt_pending /= <<>>
    /\ LET f == Flush(rt_queue, rt_pending) IN
       rt_queue' = f[1] /\ rt_pending' = f[2]
    /\ UNCHANGED <<rt_key, rt_long, rt_silent, rt_prev_silent, rt_app_down, rt_table,
                   rt_press_while_down, rt_long_after_end>>

\* The coordinator receives the oldest event (omni_input.rs handle_omni_input).
RtConsume ==
    /\ RetryFrame
    /\ rt_queue /= <<>>
    /\ LET e == Head(rt_queue) IN
       /\ rt_queue' = Tail(rt_queue)
       /\ rt_app_down' = IF e = "press" THEN TRUE
                         ELSE IF e \in OmniEnd THEN FALSE ELSE rt_app_down
       /\ rt_table' = IF e = "long" THEN rt_app_down
                      ELSE IF e = "press" \/ e \in OmniEnd THEN FALSE ELSE rt_table
       /\ rt_press_while_down' = (rt_press_while_down
              \/ (e = "press" /\ rt_app_down /\ ~rt_prev_silent))
       /\ rt_long_after_end' = (rt_long_after_end \/ (e = "long" /\ ~rt_app_down))
    /\ UNCHANGED <<rt_pending, rt_key, rt_long, rt_silent, rt_prev_silent>>

RetryNext == RtOther \/ RtPress \/ RtWheelCancel \/ RtDeadline \/ RtRelease(FALSE) \/ RtRelease(TRUE)
             \/ RtWatchdog \/ RtConsume

\* ---------------------------------------------------------------------------

Next == MenuNext \/ KeyNext \/ WgcNext \/ WheelNext \/ CalNext \/ RetryNext

Spec == Init /\ [][Next]_vars

\* ---------------------------------------------------------------------------
\* Invariants

NoTornMenuWatchRect ==
    ~torn_rect_observed

\* 키를 뗄 때까지 처음 전달한 쪽과 Press::consumed의 판정이 일치해야 한다.
KeyDispositionExclusive ==
    /\ (key_other => key_press /= "up")
    /\ (key_delivery = "up" <=> key_press = "up")
    /\ (key_delivery = "game" <=> key_press \in {"passed", "observe"})
    /\ (key_delivery = "hook" <=> key_press \in {"blocked", "consume", "escape", "calibration"})

\* 반복 눌림은 키를 게임에 넘겼는지 다시 판정하지 않는다.
KeyDownPreservesHeldDisposition ==
    [][(KeyDown(key_press', key_delivery') /\ key_delivery /= "up") =>
        (UNCHANGED key_vars)]_vars

\* 먼저 누른 키를 떼면 게임에 넘긴 반대 출처만 남고 겹침 기록은 비운다.
KeyUpHandsOffOverlap ==
    [][KeyUp =>
        (~key_other' /\ (key_other => key_delivery' = "game"))]_vars

\* A frame is never returned after the capture passed its open check on a closed session.
NoWgcFrameAfterClosed ==
    ~wgc_stale_returned

\* Leaving frame selection without passing the open check discards the session and cache.
WgcUncheckedSelectionAborts ==
    [][(part = "wgc" /\ wgc_pc = "selected" /\ wgc_pc' = "idle") =>
        (wgc_session' = "none" /\ ~wgc_cache')]_vars

NoModifiedWheelConsumed ==
    /\ (wh_last = "consumed" => ~wh_last_mods)
    /\ ~wh_modified_emitted

ModifiedWheelKeepsWheelMode ==
    (wh_last = "passed" /\ wh_last_mods /\ wh_last_mode = "Wheel") => wh_mode = "Wheel"

PlainWheelConsumedInWheelMode ==
    (wh_last /= "none" /\ wh_last_hooked /\ wh_last_mode = "Wheel" /\ ~wh_last_mods
     /\ wh_last_front /= "popup")
        => wh_last = "consumed"

\* The scrollable acquire popup under the pointer gets the wheel in either mode.
PopupWheelPasses ==
    (wh_last /= "none" /\ wh_last_front = "popup") => wh_last = "passed"

\* A wheel over an item menu or search list belongs to that window, not to the gem-links sets.
LinksMenuPasses ==
    (wh_last /= "none" /\ wh_last_mode = "Default" /\ wh_last_front = "menu")
        => wh_last = "passed"

\* A button ending Wheel or a foreground loss resets Wheel even if the hook stays installed.
WheelExitResetsMode ==
    [][(EndWheel \/ (part = "wheel" /\ wh_mode = "Wheel" /\ wh_fg /\ ~wh_fg')) =>
        wh_mode' = "Default"]_vars

\* A dispatched wheel event must suppress the original wheel input.
WheelEventRequiresConsumption ==
    (wh_last_event /= "none") => wh_last = "consumed"

LinksScrollInsidePasses ==
    (wh_last /= "none" /\ wh_last_mode = "Default" /\ wh_last_watch = "scroll" /\ wh_last_inside)
        => wh_last = "passed"

\* Without a multi-set gem-links window (links_wheel = None), Mode::Default never takes the wheel.
LinksOffPasses ==
    (wh_last /= "none" /\ wh_last_mode = "Default" /\ wh_last_watch = "off")
        => wh_last = "passed"

\* With the flag on and a watch set, a plain wheel outside the window (or over an
\* unscrollable one) steps sets exactly once, unless try_read() lost to a writer or an
\* acquire popup or item menu lies under the pointer.
LinksPlainWheelStepsSets ==
    (/\ wh_last /= "none" /\ wh_last_hooked /\ wh_last_mode = "Default"
     /\ wh_last_active /\ wh_last_watch /= "off" /\ ~wh_last_mods /\ ~wh_last_contended
     /\ ~(wh_last_watch = "scroll" /\ wh_last_inside) /\ wh_last_front = "none")
        => (wh_last = "consumed" /\ wh_last_event = "links")

LinksEventOnlyInDefault ==
    (wh_last_event = "links" => wh_last_mode = "Default")
    /\ (wh_last_event = "wheel" => wh_last_mode = "Wheel")

\* A links callback that sampled the flag off cannot dispatch a links event.
LinksEventRequiresActiveSample ==
    (wh_last_event = "links") => wh_last_active

\* After set_links_wheel(None) returns and its WM_SYNC_MENUS is handled, no hook in Mode::Default.
LinksOffReleasesHook ==
    (lw_writer = "idle" /\ ~wh_sync_pending /\ wh_mode = "Default" /\ lw_watch = "off") => ~wh_hook

\* After set_links_wheel(Some) returns and is synced, the hook stays while the game is
\* foreground, except between a failed install and the mouse_watchdog retry.
LinksOnKeepsHook ==
    (lw_writer = "idle" /\ ~wh_sync_pending /\ ~wh_install_failed /\ wh_fg /\ lw_watch /= "off")
        => wh_hook

FailedInstallMeansNoHook ==
    wh_install_failed => ~wh_hook

LinksContentionPasses ==
    (wh_last /= "none" /\ wh_last_mode = "Default" /\ wh_last_contended)
        => wh_last = "passed"

\* A new physical press while calibration is inactive reaches the game.
NoStaleCalibrationSwallow ==
    (cal_last = "consumed" /\ cal_last_fresh) => cal_last_active

\* A new physical press while calibration is active goes to the overlay and fires once.
CalibrationPressReachesOverlay ==
    (cal_last /= "none" /\ cal_last_fresh /\ cal_last_active)
        => (cal_last = "consumed" /\ cal_last_emitted)

CalibrationGameKeyUpPasses == ~cal_game_up_eaten

CalibrationSaveDoesNotRepeat == cal_last_emitted => cal_last_fresh

\* 재진입으로 뗌을 기록한 동안만 해제된 키의 소유자가 남을 수 있다.
CalibrationOwnerStable ==
    /\ (cal_phys => cal_pressed = (IF cal_game_down THEN "passed" ELSE "calibration"))
    /\ (~cal_phys /\ ~cal_release_pending => cal_pressed = "up")

HasEnd(s) == \E i \in 1..Len(s) : s[i] \in OmniEnd
HasLong(s) == \E i \in 1..Len(s) : s[i] = "long"

\* Once a received key-up ends the consumed Omni press, its Short or Release is queued,
\* retained, or has already cleared omni_down: a received end event is never lost.
\* The table may stay open while that end event waits in the queue or retry slots.
\* Only a press that Wheel mode canceled before Long may leave omni_down set: it opens no
\* table, and the next press overwrites omni_down.
OmniEndNotLost ==
    (rt_key /= "owned" /\ ~HasEnd(rt_queue) /\ ~HasEnd(rt_pending)) =>
        /\ ~rt_table /\ ~HasLong(rt_queue) /\ ~HasLong(rt_pending)
        /\ (rt_app_down => rt_silent)

\* The coordinator sees the previous press end before the next press starts, unless
\* Wheel mode canceled the previous press before Long.
OmniEndBeforeNextPress == ~rt_press_while_down

\* A retained Long reaches the coordinator before the Release that follows it.
OmniLongBeforeEnd == ~rt_long_after_end

\* Flushing moves events into the channel without duplicating, dropping, or reordering them.
OmniFlushPreservesEvents ==
    [][(RtWatchdog \/ (RtPress /\ rt_key' = "passed")) =>
        (rt_queue' \o rt_pending' = rt_queue \o rt_pending)]_vars

\* A deadline adds one Long behind existing events, retaining it when the channel is full.
OmniDeadlineQueuesLong ==
    [][RtDeadline =>
        (rt_queue' \o rt_pending' = Append(rt_queue \o rt_pending, "long"))]_vars

\* OMNI_ENDINGS: at most one Short/Long and one Release wait, so per-kind dedupe
\* (discard_completion) never drops a needed ending.
OmniRetrySlotsSuffice ==
    /\ Len(SelectSeq(rt_pending, LAMBDA e : e = "release")) <= 1
    /\ Len(SelectSeq(rt_pending, LAMBDA e : e \in {"short", "long"})) <= 1

====
