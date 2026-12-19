---- MODULE Win32HookCapture ----
(*
 * Formal model of Exile-GPUI's Win32 cross-thread protocols, synced to HEAD 0689b05:
 *   - "menu":  hook::MenuWatch 7-atomic seqlock handshake & rect read (controls.rs:139-238)
 *              including panels.rs search_repositioned -> hook.update_item_menu_rect
 *   - "key":   hook::Dispatcher per-key latched/blocked/passed disposition (dispatch.rs:387-389)
 *   - "wgc":   WgcCapturer closed flag vs frame/cached-frame return (capture/wgc.rs:228-243, 364-407)
 *   - "wheel": Mode::Wheel modified-wheel pass-through and Mode::Default gem-links wheel
 *              (controls.rs:59-85 set_links_wheel / links_wheel_passes, thread.rs:219-223,
 *              mouse.rs:34-41, 181-238, mode.rs sync_mode_at / mouse_watchdog, foreground.rs)
 *   - "cal":   calibration key ownership (keyboard.rs:95-135 calibration_pressed)
 *   - "retry": EventRetry for a consumed Omni press under a full hook queue
 *              (dispatch.rs Completion::OmniHold/OmniRelease, EventRetry::emit/flush,
 *              accepts_input; keyboard.rs trailing Omni Release, emit_deadlines Long;
 *              foreground.rs watchdog flush; consumer omni_input.rs omni_down)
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
    UseInstallFail,  \* SetWindowsHookExW may fail in sync_mode_at
    UseForeground    \* game foreground may change

VARIABLES
    part,
    \* MenuWatch cross-thread atomics (monotonic IDs; seqlock seq 0..6)
    mw_next_id, mw_requested, mw_ready, mw_id, mw_seq, mw_origin_ver, mw_size_ver,
    mw_writer_pc,        \* "idle" | "seq_odd" | "wrote_origin" | "wrote_size" | "seq_even"
    mw_writer_kind,      \* "none" | "activate" | "update"
    mw_writer_id, mw_writer_ver,
    mw_reader_pc,        \* "idle" | "read_seq" | "read_id" | "read_origin" | "read_size"
    mw_reader_seq, mw_reader_id, mw_reader_origin, mw_reader_size,
    torn_rect_observed,  \* outside() accepted a rect with origin_ver /= size_ver
    \* Dispatcher single-key disposition
    key_blocked, key_passed, key_latched,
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
    \* Calibration key (one slot, a Save key: Enter)
    cal_release_pending, \* a re-entrant release will be drained at the next callback
    cal_active,          \* calibration_id() != 0 /\ game_foreground
    cal_phys,            \* the key is physically held
    cal_pressed,         \* calibration_pressed[slot]: "none" | "zero" (Some(0)) | "owner" (Some(id))
    cal_game_down,       \* the initial down of the current physical hold passed to the game
    cal_game_up_eaten,   \* the last transition consumed an up paired with a game down
    cal_last,            \* "none" | "consumed" | "passed" : verdict of the last key-down
    cal_last_fresh,      \* the last key-down was a new physical press, not auto-repeat
    cal_last_active,     \* calibration was active at the last key-down
    cal_last_emitted,    \* the last key-down emitted HookEvent::Calibration
    \* EventRetry for one Omni key (queue capacity RtCap)
    rt_queue,            \* hook event channel contents (oldest first)
    rt_pending,          \* EventRetry::completions holding Omni endings (oldest first)
    rt_key,              \* "up" | "owned" (consumed, latched) | "passed" (went to the game)
    rt_long,             \* the deadline already emitted Omni Long for this press
    rt_app_down,         \* coordinator omni_down: set by Press/Pending, cleared by Short/Release
    rt_press_while_down, \* the coordinator received a press before the previous press ended
    rt_long_after_end    \* the coordinator received Long after that press had ended

menu_vars == <<mw_next_id, mw_requested, mw_ready, mw_id, mw_seq, mw_origin_ver, mw_size_ver,
               mw_writer_pc, mw_writer_kind, mw_writer_id, mw_writer_ver,
               mw_reader_pc, mw_reader_seq, mw_reader_id, mw_reader_origin, mw_reader_size,
               torn_rect_observed>>
key_vars == <<key_blocked, key_passed, key_latched>>
wgc_vars == <<wgc_session, wgc_closed, wgc_cache, wgc_pc, wgc_frame, wgc_passed_closed,
              wgc_stale_returned>>
wheel_vars == <<wh_mode, wh_mods, wh_fg, wh_hook, wh_sync_pending, wh_install_failed,
                lw_watch, lw_active, lw_writer, wh_modified_emitted,
                wh_last, wh_last_mods, wh_last_mode, wh_last_hooked, wh_last_inside,
                wh_last_watch, wh_last_active, wh_last_event, wh_last_contended>>
cal_vars == <<cal_release_pending, cal_active, cal_phys, cal_pressed, cal_game_down,
              cal_game_up_eaten, cal_last, cal_last_fresh, cal_last_active, cal_last_emitted>>
rt_vars == <<rt_queue, rt_pending, rt_key, rt_long, rt_app_down, rt_press_while_down,
             rt_long_after_end>>
vars == <<part, menu_vars, key_vars, wgc_vars, wheel_vars, cal_vars, rt_vars>>

Watches == {"off", "fixed", "scroll"}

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
    /\ mw_seq \in 0..6
    /\ mw_origin_ver \in 0..2 /\ mw_size_ver \in 0..2
    /\ mw_writer_pc \in {"idle", "seq_odd", "wrote_origin", "wrote_size", "seq_even"}
    /\ mw_writer_kind \in {"none", "activate", "update"}
    /\ mw_writer_id \in 0..2 /\ mw_writer_ver \in 0..2
    /\ mw_reader_pc \in {"idle", "read_seq", "read_id", "read_origin", "read_size"}
    /\ mw_reader_seq \in 0..6
    /\ mw_reader_id \in 0..2 /\ mw_reader_origin \in 0..2 /\ mw_reader_size \in 0..2
    /\ torn_rect_observed \in BOOLEAN
    /\ key_blocked \in BOOLEAN /\ key_passed \in BOOLEAN /\ key_latched \in BOOLEAN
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
    /\ wh_last_contended \in BOOLEAN
    /\ cal_release_pending \in BOOLEAN /\ cal_active \in BOOLEAN /\ cal_phys \in BOOLEAN
    /\ cal_pressed \in {"none", "zero", "owner"}
    /\ cal_game_down \in BOOLEAN /\ cal_game_up_eaten \in BOOLEAN
    /\ cal_last \in {"none", "consumed", "passed"}
    /\ cal_last_fresh \in BOOLEAN /\ cal_last_active \in BOOLEAN /\ cal_last_emitted \in BOOLEAN
    /\ rt_queue \in Seq(RtEvents) /\ Len(rt_queue) <= RtCap
    /\ rt_pending \in Seq(OmniEnding) /\ Len(rt_pending) <= 2
    /\ rt_key \in {"up", "owned", "passed"}
    /\ rt_long \in BOOLEAN /\ rt_app_down \in BOOLEAN
    /\ rt_press_while_down \in BOOLEAN /\ rt_long_after_end \in BOOLEAN

Init ==
    /\ part \in Parts
    /\ mw_next_id = 1
    /\ mw_requested = 0 /\ mw_ready = 0 /\ mw_id = 0 /\ mw_seq = 0
    /\ mw_origin_ver = 0 /\ mw_size_ver = 0
    /\ mw_writer_pc = "idle" /\ mw_writer_kind = "none" /\ mw_writer_id = 0 /\ mw_writer_ver = 0
    /\ mw_reader_pc = "idle" /\ mw_reader_seq = 0 /\ mw_reader_id = 0
    /\ mw_reader_origin = 0 /\ mw_reader_size = 0
    /\ torn_rect_observed = FALSE
    /\ key_blocked = FALSE /\ key_passed = FALSE /\ key_latched = FALSE
    /\ wgc_session = "none" /\ wgc_closed = FALSE /\ wgc_cache = FALSE /\ wgc_pc = "idle"
    /\ wgc_frame = FALSE /\ wgc_passed_closed = FALSE /\ wgc_stale_returned = FALSE
    /\ wh_mode = "Default" /\ wh_mods = FALSE /\ wh_fg = TRUE /\ wh_hook = FALSE
    /\ wh_sync_pending = FALSE /\ wh_install_failed = FALSE
    /\ lw_watch = "off" /\ lw_active = FALSE /\ lw_writer = "idle"
    /\ wh_modified_emitted = FALSE
    /\ wh_last = "none" /\ wh_last_mods = FALSE /\ wh_last_mode = "Default"
    /\ wh_last_hooked = FALSE /\ wh_last_inside = FALSE /\ wh_last_watch = "off"
    /\ wh_last_active = FALSE /\ wh_last_event = "none" /\ wh_last_contended = FALSE
    /\ cal_release_pending = FALSE /\ cal_active = FALSE /\ cal_phys = FALSE /\ cal_pressed = "none"
    /\ cal_game_down = FALSE /\ cal_game_up_eaten = FALSE
    /\ cal_last = "none" /\ cal_last_fresh = FALSE /\ cal_last_active = FALSE
    /\ cal_last_emitted = FALSE
    /\ rt_queue = <<>> /\ rt_pending = <<>> /\ rt_key = "up" /\ rt_long = FALSE
    /\ rt_app_down = FALSE /\ rt_press_while_down = FALSE /\ rt_long_after_end = FALSE

\* ---------------------------------------------------------------------------
\* MenuWatch 7-atomic seqlock protocol (controls.rs:139-238)

PrepareMenu ==
    /\ MenuFrame
    /\ mw_writer_pc = "idle"
    /\ mw_requested = 0
    /\ mw_id = 0
    /\ mw_seq <= 4
    /\ mw_requested' = mw_next_id
    /\ mw_next_id' = IF mw_next_id < 2 THEN mw_next_id + 1 ELSE mw_next_id
    /\ UNCHANGED <<mw_ready, mw_id, mw_seq, mw_origin_ver, mw_size_ver,
                   mw_writer_pc, mw_writer_kind, mw_writer_id, mw_writer_ver,
                   mw_reader_pc, mw_reader_seq, mw_reader_id, mw_reader_origin, mw_reader_size,
                   torn_rect_observed>>

HookConfirmReady ==
    /\ MenuFrame
    /\ mw_requested /= 0
    /\ mw_ready /= mw_requested
    /\ mw_ready' = mw_requested
    /\ UNCHANGED <<mw_next_id, mw_requested, mw_id, mw_seq, mw_origin_ver, mw_size_ver,
                   mw_writer_pc, mw_writer_kind, mw_writer_id, mw_writer_ver,
                   mw_reader_pc, mw_reader_seq, mw_reader_id, mw_reader_origin, mw_reader_size,
                   torn_rect_observed>>

\* MenuWatch::activate -> store_rect begins: seq.fetch_add(1)
ActivateBegin ==
    /\ MenuFrame
    /\ mw_writer_pc = "idle"
    /\ mw_requested /= 0
    /\ mw_ready = mw_requested
    /\ mw_id = 0
    /\ mw_seq <= 4
    /\ mw_seq' = mw_seq + 1
    /\ mw_writer_pc' = "seq_odd"
    /\ mw_writer_kind' = "activate"
    /\ mw_writer_id' = mw_requested
    /\ mw_writer_ver' = 1
    /\ UNCHANGED <<mw_next_id, mw_requested, mw_ready, mw_id, mw_origin_ver, mw_size_ver,
                   mw_reader_pc, mw_reader_seq, mw_reader_id, mw_reader_origin, mw_reader_size,
                   torn_rect_observed>>

\* panels.rs search_repositioned -> hook.update_item_menu_rect(id, rect) -> store_rect
RepositionBegin ==
    /\ MenuFrame
    /\ mw_writer_pc = "idle"
    /\ mw_id /= 0
    /\ mw_origin_ver = 1
    /\ mw_seq <= 4
    /\ mw_seq' = mw_seq + 1
    /\ mw_writer_pc' = "seq_odd"
    /\ mw_writer_kind' = "update"
    /\ mw_writer_id' = mw_id
    /\ mw_writer_ver' = 2
    /\ UNCHANGED <<mw_next_id, mw_requested, mw_ready, mw_id, mw_origin_ver, mw_size_ver,
                   mw_reader_pc, mw_reader_seq, mw_reader_id, mw_reader_origin, mw_reader_size,
                   torn_rect_observed>>

StoreWriteOrigin ==
    /\ MenuFrame
    /\ mw_writer_pc = "seq_odd"
    /\ mw_writer_pc' = "wrote_origin"
    /\ mw_origin_ver' = mw_writer_ver
    /\ UNCHANGED <<mw_next_id, mw_requested, mw_ready, mw_id, mw_seq, mw_size_ver,
                   mw_writer_kind, mw_writer_id, mw_writer_ver,
                   mw_reader_pc, mw_reader_seq, mw_reader_id, mw_reader_origin, mw_reader_size,
                   torn_rect_observed>>

StoreWriteSize ==
    /\ MenuFrame
    /\ mw_writer_pc = "wrote_origin"
    /\ mw_writer_pc' = "wrote_size"
    /\ mw_size_ver' = mw_writer_ver
    /\ UNCHANGED <<mw_next_id, mw_requested, mw_ready, mw_id, mw_seq, mw_origin_ver,
                   mw_writer_kind, mw_writer_id, mw_writer_ver,
                   mw_reader_pc, mw_reader_seq, mw_reader_id, mw_reader_origin, mw_reader_size,
                   torn_rect_observed>>

\* store_rect finishes: seq.fetch_add(1) (now even)
StoreEndSeq ==
    /\ MenuFrame
    /\ mw_writer_pc = "wrote_size"
    /\ mw_seq' = mw_seq + 1
    /\ IF mw_writer_kind = "update"
       THEN /\ mw_writer_pc' = "idle"
            /\ mw_writer_kind' = "none"
            /\ mw_writer_id' = 0
            /\ mw_writer_ver' = 0
       ELSE /\ mw_writer_pc' = "seq_even"
            /\ UNCHANGED <<mw_writer_kind, mw_writer_id, mw_writer_ver>>
    /\ UNCHANGED <<mw_next_id, mw_requested, mw_ready, mw_id, mw_origin_ver, mw_size_ver,
                   mw_reader_pc, mw_reader_seq, mw_reader_id, mw_reader_origin, mw_reader_size,
                   torn_rect_observed>>

\* activate publishes id after store_rect completes
ActivatePublishId ==
    /\ MenuFrame
    /\ mw_writer_pc = "seq_even"
    /\ mw_writer_kind = "activate"
    /\ mw_id' = mw_writer_id
    /\ mw_writer_pc' = "idle"
    /\ mw_writer_kind' = "none"
    /\ mw_writer_id' = 0
    /\ mw_writer_ver' = 0
    /\ UNCHANGED <<mw_next_id, mw_requested, mw_ready, mw_seq, mw_origin_ver, mw_size_ver,
                   mw_reader_pc, mw_reader_seq, mw_reader_id, mw_reader_origin, mw_reader_size,
                   torn_rect_observed>>

ClearMenu ==
    /\ MenuFrame
    /\ mw_writer_pc = "idle"
    /\ (mw_id /= 0 \/ mw_requested /= 0)
    /\ mw_id' = 0
    /\ mw_requested' = 0
    /\ UNCHANGED <<mw_next_id, mw_ready, mw_seq, mw_origin_ver, mw_size_ver,
                   mw_writer_pc, mw_writer_kind, mw_writer_id, mw_writer_ver,
                   mw_reader_pc, mw_reader_seq, mw_reader_id, mw_reader_origin, mw_reader_size,
                   torn_rect_observed>>

\* Hook callback MenuWatch::outside
ReaderReadSeq ==
    /\ MenuFrame
    /\ mw_reader_pc = "idle"
    /\ mw_seq % 2 = 0
    /\ mw_reader_pc' = "read_seq"
    /\ mw_reader_seq' = mw_seq
    /\ UNCHANGED <<mw_next_id, mw_requested, mw_ready, mw_id, mw_seq, mw_origin_ver, mw_size_ver,
                   mw_writer_pc, mw_writer_kind, mw_writer_id, mw_writer_ver,
                   mw_reader_id, mw_reader_origin, mw_reader_size, torn_rect_observed>>

ReaderReadId ==
    /\ MenuFrame
    /\ mw_reader_pc = "read_seq"
    /\ IF mw_id = 0
       THEN /\ mw_reader_pc' = "idle"
            /\ mw_reader_seq' = 0
            /\ mw_reader_id' = 0
       ELSE /\ mw_reader_pc' = "read_id"
            /\ mw_reader_id' = mw_id
            /\ UNCHANGED mw_reader_seq
    /\ UNCHANGED <<mw_next_id, mw_requested, mw_ready, mw_id, mw_seq, mw_origin_ver, mw_size_ver,
                   mw_writer_pc, mw_writer_kind, mw_writer_id, mw_writer_ver,
                   mw_reader_origin, mw_reader_size, torn_rect_observed>>

ReaderReadOrigin ==
    /\ MenuFrame
    /\ mw_reader_pc = "read_id"
    /\ mw_reader_pc' = "read_origin"
    /\ mw_reader_origin' = mw_origin_ver
    /\ UNCHANGED <<mw_next_id, mw_requested, mw_ready, mw_id, mw_seq, mw_origin_ver, mw_size_ver,
                   mw_writer_pc, mw_writer_kind, mw_writer_id, mw_writer_ver,
                   mw_reader_seq, mw_reader_id, mw_reader_size, torn_rect_observed>>

ReaderReadSize ==
    /\ MenuFrame
    /\ mw_reader_pc = "read_origin"
    /\ mw_reader_pc' = "read_size"
    /\ mw_reader_size' = mw_size_ver
    /\ UNCHANGED <<mw_next_id, mw_requested, mw_ready, mw_id, mw_seq, mw_origin_ver, mw_size_ver,
                   mw_writer_pc, mw_writer_kind, mw_writer_id, mw_writer_ver,
                   mw_reader_seq, mw_reader_id, mw_reader_origin, torn_rect_observed>>

ReaderVerifyIdAndSeq ==
    /\ MenuFrame
    /\ mw_reader_pc = "read_size"
    /\ mw_reader_pc' = "idle"
    /\ torn_rect_observed' =
         IF (mw_id = mw_reader_id /\ mw_seq = mw_reader_seq /\ mw_reader_origin /= mw_reader_size)
         THEN TRUE ELSE torn_rect_observed
    /\ mw_reader_seq' = 0
    /\ mw_reader_id' = 0
    /\ mw_reader_origin' = 0
    /\ mw_reader_size' = 0
    /\ UNCHANGED <<mw_next_id, mw_requested, mw_ready, mw_id, mw_seq, mw_origin_ver, mw_size_ver,
                   mw_writer_pc, mw_writer_kind, mw_writer_id, mw_writer_ver>>

MenuNext ==
    \/ PrepareMenu \/ HookConfirmReady \/ ActivateBegin \/ RepositionBegin
    \/ StoreWriteOrigin \/ StoreWriteSize \/ StoreEndSeq \/ ActivatePublishId \/ ClearMenu
    \/ ReaderReadSeq \/ ReaderReadId \/ ReaderReadOrigin \/ ReaderReadSize
    \/ ReaderVerifyIdAndSeq

\* ---------------------------------------------------------------------------
\* Dispatcher per-key disposition (dispatch.rs:387-389, on_key 619-775)

KeyIdle == ~key_blocked /\ ~key_passed /\ ~key_latched

\* dispatch.rs:765-770: a consuming binding latches and blocks.
KeyDownLatchConsume ==
    /\ KeyFrame
    /\ KeyIdle
    /\ key_latched' = TRUE /\ key_blocked' = TRUE
    /\ UNCHANGED key_passed

\* dispatch.rs:765-770: a non-consuming binding (binding.consume = false) latches only;
\* the key reaches the game and the action still fires.
KeyDownLatchPass ==
    /\ KeyFrame
    /\ KeyIdle
    /\ key_latched' = TRUE
    /\ UNCHANGED <<key_blocked, key_passed>>

\* dispatch.rs:737 (acquire digit) and 567 (escape hold): blocked without a latch.
KeyDownBlock ==
    /\ KeyFrame
    /\ KeyIdle
    /\ key_blocked' = TRUE
    /\ UNCHANGED <<key_latched, key_passed>>

\* dispatch.rs:654, 712, 734, 743, 754 and pass_menu_escape 615.
KeyDownPass ==
    /\ KeyFrame
    /\ KeyIdle
    /\ key_passed' = TRUE
    /\ UNCHANGED <<key_latched, key_blocked>>

\* dispatch.rs:777 cancel_key drops the latch; blocked stays until key-up.
KeyCancel ==
    /\ KeyFrame
    /\ key_latched
    /\ key_latched' = FALSE
    /\ UNCHANGED <<key_blocked, key_passed>>

\* dispatch.rs:661-695 key-up; reconcile_held_keys Some(false) (818-823) does the same.
KeyUp ==
    /\ KeyFrame
    /\ (key_blocked \/ key_passed \/ key_latched)
    /\ key_blocked' = FALSE /\ key_passed' = FALSE /\ key_latched' = FALSE

\* dispatch.rs:815-817 reconcile_held_keys Some(true): passes a held key it does not own.
KeyReconcileHeld ==
    /\ KeyFrame
    /\ ~key_blocked /\ ~key_latched
    /\ ~key_passed
    /\ key_passed' = TRUE
    /\ UNCHANGED <<key_blocked, key_latched>>

KeyNext ==
    \/ KeyDownLatchConsume \/ KeyDownLatchPass \/ KeyDownBlock \/ KeyDownPass
    \/ KeyCancel \/ KeyUp \/ KeyReconcileHeld

\* ---------------------------------------------------------------------------
\* WGC session closed flag vs capture (wgc.rs)

\* capture_region -> bind (wgc.rs:384-390): a new Session with closed = false, no cache.
WgcBind ==
    /\ WgcFrame
    /\ wgc_session = "none" /\ wgc_pc = "idle"
    /\ wgc_session' = "active"
    /\ wgc_closed' = FALSE /\ wgc_cache' = FALSE
    /\ UNCHANGED <<wgc_pc, wgc_frame, wgc_passed_closed, wgc_stale_returned>>

\* GraphicsCaptureItem::Closed handler (wgc.rs:317-319), any time.
WgcItemClosed ==
    /\ WgcFrame
    /\ wgc_session = "active" /\ ~wgc_closed
    /\ wgc_closed' = TRUE
    /\ UNCHANGED <<wgc_session, wgc_cache, wgc_pc, wgc_frame, wgc_passed_closed, wgc_stale_returned>>

\* capture (wgc.rs:364-367): a closed session is dropped before capture_region.
WgcCaptureDropClosed ==
    /\ WgcFrame
    /\ wgc_session = "active" /\ wgc_pc = "idle" /\ wgc_closed
    /\ wgc_session' = "none" /\ wgc_cache' = FALSE
    /\ UNCHANGED <<wgc_closed, wgc_pc, wgc_frame, wgc_passed_closed, wgc_stale_returned>>

\* select_capture_frame polls try_next_frame -> check_open (wgc.rs:239-241, 394-404).
\* Closed -> RO_E_CLOSED -> is_session_invalid -> session = None (wgc.rs:369-375).
WgcSelect ==
    /\ WgcFrame
    /\ wgc_session = "active" /\ wgc_pc = "idle"
    /\ IF wgc_closed
       THEN /\ wgc_session' = "none" /\ wgc_cache' = FALSE
            /\ UNCHANGED <<wgc_pc, wgc_frame>>
       ELSE /\ wgc_pc' = "selected" /\ wgc_frame' \in BOOLEAN
            /\ UNCHANGED <<wgc_session, wgc_cache>>
    /\ UNCHANGED <<wgc_closed, wgc_passed_closed, wgc_stale_returned>>

\* session.check_open()? after selection (wgc.rs:406).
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

\* New frame copied into previous (wgc.rs:458-471), or the deadline path returns the
\* cached frame (wgc.rs:478-483); with no cache validate_cached_client_size times out.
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
\* Popup pass-through and WheelGate throttling are abstracted away: a plain wheel that
\* reaches the gate in Mode::Wheel is consumed. Every non-input step clears the snapshot.

ClearLast ==
    /\ wh_last' = "none" /\ wh_last_mods' = FALSE /\ wh_last_mode' = "Default"
    /\ wh_last_hooked' = FALSE /\ wh_last_inside' = FALSE /\ wh_last_watch' = "off"
    /\ wh_last_active' = FALSE /\ wh_last_event' = "none" /\ wh_last_contended' = FALSE

\* mouse.rs:34-36 links_wheel_needs_mouse reads the flag, never the RwLock.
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

\* Mouse button down in Mode::Wheel -> end_mode -> remove_mouse_hook (mouse.rs:38-41).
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

\* foreground.rs:119-147 set_foreground_with.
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

\* mode.rs:59-81 mouse_watchdog. A failed retry is a stutter step.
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
WheelInput ==
    WheelFrame /\
    \E inside \in (IF "scroll" \in WatchSet THEN BOOLEAN ELSE {FALSE}),
       contended \in (IF UseContention THEN BOOLEAN ELSE {FALSE}),
       active \in (IF ~lw_active /\ (lw_writer = "closing" \/ lw_watch = "off")
                   THEN BOOLEAN ELSE {lw_active}) :
        LET hooked == wh_hook /\ wh_fg
            wheel == hooked /\ wh_mode = "Wheel" /\ ~wh_mods
            links == /\ hooked
                     /\ wh_mode = "Default"
                     /\ active
                     /\ lw_watch /= "off"
                     /\ ~wh_mods
                     /\ ~contended
                     /\ ~(lw_watch = "scroll" /\ inside)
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
        /\ wh_modified_emitted' = (wh_modified_emitted \/ (wh_mods /\ (wheel \/ links)))
        /\ UNCHANGED <<wh_mode, wh_mods, wh_fg, wh_hook, wh_sync_pending,
                       lw_watch, lw_active, lw_writer, wh_install_failed>>

WheelNext ==
    \/ EnterWheel \/ EndWheel \/ ToggleModifier \/ ForegroundChange
    \/ SetLinksWheelLock \/ SetLinksWheelFlag
    \/ SyncMode \/ SyncHookFail \/ WatchdogReinstall \/ WheelInput

\* ---------------------------------------------------------------------------
\* Calibration key ownership (keyboard.rs:95-135)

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

\* Key-down seen by the hook (keyboard.rs:127-134). A held key auto-repeats.
CalKeyDown ==
    CalFrame /\
    LET repeat == cal_pressed /= "none" /\ ~cal_release_pending
        owner == IF ~repeat
                 THEN (IF cal_active THEN "owner" ELSE "zero")
                 ELSE cal_pressed
    IN
    /\ cal_phys' = TRUE
    /\ cal_pressed' = owner
    /\ cal_release_pending' = FALSE
    /\ cal_game_down' = IF cal_phys THEN cal_game_down ELSE owner = "zero"
    /\ cal_game_up_eaten' = FALSE
    /\ cal_last' = IF owner = "owner" THEN "consumed" ELSE "passed"
    /\ cal_last_fresh' = ~cal_phys
    /\ cal_last_active' = cal_active
    /\ cal_last_emitted' = (cal_active /\ owner = "owner" /\ ~repeat)
    /\ UNCHANGED cal_active

\* Key-up seen by the hook (keyboard.rs:122-124).
CalKeyUp ==
    /\ CalFrame
    /\ cal_phys
    /\ cal_phys' = FALSE
    /\ cal_pressed' = "none"
    /\ cal_release_pending' = FALSE
    /\ cal_game_up_eaten' = (cal_game_down /\ cal_pressed = "owner")
    /\ cal_game_down' = FALSE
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

\* Complete a foreground transition or an input reconciliation after a hook gap.
\* During the gap the hook may miss an up. Recovery clears ownership only
\* if the sampled physical state is released.
CalRecover ==
    /\ CalFrame
    /\ cal_active' \in BOOLEAN
    /\ cal_phys' \in {cal_phys, FALSE}
    /\ cal_pressed' = IF cal_phys' THEN cal_pressed ELSE "none"
    /\ cal_release_pending' = cal_release_pending
    /\ cal_game_down' = (cal_phys' /\ cal_game_down)
    /\ cal_game_up_eaten' = FALSE
    /\ ClearCal

CalNext == CalToggle \/ CalKeyDown \/ CalKeyUp \/ CalKeyUpLost \/ CalRecover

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
    /\ UNCHANGED <<rt_pending, rt_key, rt_long, rt_app_down, rt_press_while_down,
                   rt_long_after_end>>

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
       ELSE /\ rt_queue' = f[1]
            /\ rt_pending' = f[2]
            /\ rt_key' = "passed"
    /\ rt_long' = FALSE
    /\ UNCHANGED <<rt_app_down, rt_press_while_down, rt_long_after_end>>

\* emit_deadlines: the Omni long-press deadline (ShortLong profile).
RtDeadline ==
    /\ RetryFrame
    /\ rt_key = "owned" /\ ~rt_long
    /\ LET r == Emit(rt_queue, rt_pending, "long") IN
       rt_queue' = r[1] /\ rt_pending' = r[2]
    /\ rt_long' = TRUE
    /\ UNCHANGED <<rt_key, rt_app_down, rt_press_while_down, rt_long_after_end>>

\* A received Omni key-up. Owned: after a deadline Long only Release; otherwise
\* Short, or Long + trailing Release, or Immediate's Release. reconcile_held_keys
\* resets the Omni state without sending Release and is not modelled here.
RtRelease ==
    /\ RetryFrame
    /\ rt_key /= "up"
    /\ IF rt_key = "passed"
       THEN UNCHANGED <<rt_queue, rt_pending>>
       ELSE \E r \in IF rt_long
                     THEN {Emit(rt_queue, rt_pending, "release")}
                     ELSE {Emit(rt_queue, rt_pending, "short"),
                           Emit(rt_queue, rt_pending, "release"),
                           Emit2(rt_queue, rt_pending, "long", "release")}:
                /\ rt_queue' = r[1] /\ rt_pending' = r[2]
    /\ rt_key' = "up"
    /\ rt_long' = FALSE
    /\ UNCHANGED <<rt_app_down, rt_press_while_down, rt_long_after_end>>

\* foreground.rs watchdog: EventRetry::flush.
RtWatchdog ==
    /\ RetryFrame
    /\ rt_pending /= <<>>
    /\ LET f == Flush(rt_queue, rt_pending) IN
       rt_queue' = f[1] /\ rt_pending' = f[2]
    /\ UNCHANGED <<rt_key, rt_long, rt_app_down, rt_press_while_down, rt_long_after_end>>

\* The coordinator receives the oldest event (omni_input.rs handle_omni_input).
RtConsume ==
    /\ RetryFrame
    /\ rt_queue /= <<>>
    /\ LET e == Head(rt_queue) IN
       /\ rt_queue' = Tail(rt_queue)
       /\ rt_app_down' = IF e = "press" THEN TRUE
                         ELSE IF e \in OmniEnd THEN FALSE ELSE rt_app_down
       /\ rt_press_while_down' = (rt_press_while_down \/ (e = "press" /\ rt_app_down))
       /\ rt_long_after_end' = (rt_long_after_end \/ (e = "long" /\ ~rt_app_down))
    /\ UNCHANGED <<rt_pending, rt_key, rt_long>>

RetryNext == RtOther \/ RtPress \/ RtDeadline \/ RtRelease \/ RtWatchdog \/ RtConsume

\* ---------------------------------------------------------------------------

Next == MenuNext \/ KeyNext \/ WgcNext \/ WheelNext \/ CalNext \/ RetryNext

Spec == Init /\ [][Next]_vars

\* ---------------------------------------------------------------------------
\* Invariants

NoTornMenuWatchRect ==
    ~torn_rect_observed

\* dispatch.rs: blocked, passed and latched are separate flags. A passed key is never
\* also blocked or latched; latched without blocked (non-consuming binding) and blocked
\* without latched (acquire digit, escape hold, cancel_key) are both legal.
KeyDispositionExclusive ==
    /\ ~(key_blocked /\ key_passed)
    /\ ~(key_latched /\ key_passed)

\* A frame is never returned after the capture passed its open check on a closed session.
NoWgcFrameAfterClosed ==
    ~wgc_stale_returned

NoModifiedWheelConsumed ==
    /\ (wh_last = "consumed" => ~wh_last_mods)
    /\ ~wh_modified_emitted

ModifiedWheelKeepsWheelMode ==
    (wh_last = "passed" /\ wh_last_mods /\ wh_last_mode = "Wheel") => wh_mode = "Wheel"

PlainWheelConsumedInWheelMode ==
    (wh_last /= "none" /\ wh_last_hooked /\ wh_last_mode = "Wheel" /\ ~wh_last_mods)
        => wh_last = "consumed"

LinksScrollInsidePasses ==
    (wh_last /= "none" /\ wh_last_mode = "Default" /\ wh_last_watch = "scroll" /\ wh_last_inside)
        => wh_last = "passed"

\* Without a multi-set gem-links window (links_wheel = None), Mode::Default never takes the wheel.
LinksOffPasses ==
    (wh_last /= "none" /\ wh_last_mode = "Default" /\ wh_last_watch = "off")
        => wh_last = "passed"

\* With the flag on and a watch set, a plain wheel outside the window (or over an
\* unscrollable one) steps sets exactly once, unless try_read() lost to a writer.
LinksPlainWheelStepsSets ==
    (/\ wh_last /= "none" /\ wh_last_hooked /\ wh_last_mode = "Default"
     /\ wh_last_active /\ wh_last_watch /= "off" /\ ~wh_last_mods /\ ~wh_last_contended
     /\ ~(wh_last_watch = "scroll" /\ wh_last_inside))
        => (wh_last = "consumed" /\ wh_last_event = "links")

LinksEventOnlyInDefault ==
    (wh_last_event = "links" => wh_last_mode = "Default")
    /\ (wh_last_event = "wheel" => wh_last_mode = "Wheel")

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

HasEnd(s) == \E i \in 1..Len(s) : s[i] \in OmniEnd

\* Once a received key-up ends the consumed Omni press, its Short or Release is queued,
\* retained, or has already cleared omni_down: a received end event is never lost.
\* The table may stay open while that end event waits in the queue or retry slots.
OmniEndNotLost ==
    (rt_key /= "owned" /\ ~HasEnd(rt_queue) /\ ~HasEnd(rt_pending)) => ~rt_app_down

\* The coordinator sees the previous press end before the next press starts.
OmniEndBeforeNextPress == ~rt_press_while_down

\* A retained Long reaches the coordinator before the Release that follows it.
OmniLongBeforeEnd == ~rt_long_after_end

\* OMNI_ENDINGS: at most one Short/Long and one Release wait, so per-kind dedupe
\* (discard_completion) never drops a needed ending.
OmniRetrySlotsSuffice ==
    /\ Len(SelectSeq(rt_pending, LAMBDA e : e = "release")) <= 1
    /\ Len(SelectSeq(rt_pending, LAMBDA e : e \in {"short", "long"})) <= 1

====
