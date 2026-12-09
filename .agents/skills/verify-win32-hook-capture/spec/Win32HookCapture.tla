---- MODULE Win32HookCapture ----
(*
 * Formal model of Exile-GPUI's Win32 cross-thread protocols (post-seqlock fix):
 *   - hook::MenuWatch 7-atomic seqlock handshake & rect read (controls.rs:106-206)
 *     including panels.rs:335 calling hook.update_item_menu_rect(id, new_rect)
 *   - hook::Dispatcher per-key disposition (dispatch.rs:379-390)
 *   - Mode::Wheel WM_MOUSEWHEEL disposition with held modifiers (mouse.rs handle_mouse)
 *   - Mode::Default gem-links wheel (Controls::links_wheel, HookHandle::set_links_wheel,
 *     mouse.rs links branch, mode.rs sync_mode_at/mouse_watchdog, remove_mouse_hook)
 *   - WgcCapturer session closed flag & cached frame check (capture/wgc.rs:213-320)
 *
 * Synced to HEAD cdb951c (+ Mode::Wheel modifier pass-through and gem-links
 * plain-wheel set stepping, links install-failure watchdog retry and try_read
 * contention pass, 2026-12-09).
 *)
EXTENDS Naturals

VARIABLES
    \* MenuWatch cross-thread atomics (monotonic IDs; seqlock seq 0..6)
    mw_next_id,          \* 1..2 monotonic opening IDs
    mw_requested,        \* 0..2
    mw_ready,            \* 0..2
    mw_id,               \* 0..2
    mw_seq,              \* 0..6 (even = quiescent, odd = store_rect in progress)
    mw_origin_ver,       \* 0..2 (rect generation stored in origin atomic)
    mw_size_ver,         \* 0..2 (rect generation stored in size atomic)
    mw_writer_pc,        \* "idle" | "seq_odd" | "wrote_origin" | "wrote_size" | "seq_even"
    mw_writer_kind,      \* "none" | "activate" | "update"
    mw_writer_id,        \* 0..2
    mw_writer_ver,       \* 0..2
    mw_reader_pc,        \* "idle" | "read_seq" | "read_id" | "read_origin" | "read_size"
    mw_reader_seq,       \* 0..6
    mw_reader_id,        \* 0..2
    mw_reader_origin,    \* 0..2
    mw_reader_size,      \* 0..2
    torn_rect_observed,  \* TRUE if outside() accepts a rect with origin_ver /= size_ver
    \* Dispatcher single-key disposition
    key_blocked,
    key_passed,
    key_latched,
    \* WGC capture session
    wgc_session,         \* "none" | "active" | "closed_flag"
    wgc_has_cache,
    wgc_stale_returned,
    \* Mode::Wheel mouse-hook wheel disposition (mouse.rs handle_mouse)
    wh_mode,             \* "Default" | "Wheel" (Mode::Tree is out of scope here)
    wh_mods,             \* Dispatcher::modifier_bits() != 0 (Ctrl/Shift/Alt/Win held)
    wh_last,             \* "none" | "consumed" | "passed" : last WM_MOUSEWHEEL verdict
    wh_last_mods,        \* modifiers held at the last WM_MOUSEWHEEL
    wh_last_mode,        \* mode observed by the last WM_MOUSEWHEEL
    wh_modified_emitted, \* TRUE if a modified wheel produced MouseEvent::Wheel/LinksWheel
    \* Mode::Default gem-links wheel (controls.rs links_wheel, mouse.rs links branch)
    wh_fg,               \* State::game_foreground
    wh_hook,             \* State::mouse_hook.is_some()
    wh_sync_pending,     \* WM_SYNC_MENUS posted by set_links_wheel, not yet handled
    lw_watch,            \* "off" | "fixed" | "scroll" : links_wheel None / Some((rect,false)) / Some((rect,true))
    wh_last_hooked,      \* hook installed and game foreground at the last WM_MOUSEWHEEL
    wh_last_inside,      \* cursor inside the gem-links rect at the last WM_MOUSEWHEEL
    wh_last_watch,       \* lw_watch observed by the last WM_MOUSEWHEEL
    wh_last_event,       \* "none" | "wheel" | "links" : event emitted by the last WM_MOUSEWHEEL
    wh_install_failed,   \* a wanted hook is missing because SetWindowsHookExW failed; mouse_watchdog retries
    wh_last_contended    \* links_wheel try_read() lost to a writer at the last WM_MOUSEWHEEL

vars == <<mw_next_id, mw_requested, mw_ready, mw_id, mw_seq, mw_origin_ver, mw_size_ver,
          mw_writer_pc, mw_writer_kind, mw_writer_id, mw_writer_ver,
          mw_reader_pc, mw_reader_seq, mw_reader_id, mw_reader_origin, mw_reader_size,
          torn_rect_observed, key_blocked, key_passed, key_latched,
          wgc_session, wgc_has_cache, wgc_stale_returned,
          wh_mode, wh_mods, wh_last, wh_last_mods, wh_last_mode, wh_modified_emitted,
          wh_fg, wh_hook, wh_sync_pending, lw_watch,
          wh_last_hooked, wh_last_inside, wh_last_watch, wh_last_event,
          wh_install_failed, wh_last_contended>>

wheel_vars == <<wh_mode, wh_mods, wh_last, wh_last_mods, wh_last_mode, wh_modified_emitted,
                wh_fg, wh_hook, wh_sync_pending, lw_watch,
                wh_last_hooked, wh_last_inside, wh_last_watch, wh_last_event,
                wh_install_failed, wh_last_contended>>

last_vars == <<wh_last, wh_last_mods, wh_last_mode, wh_last_hooked, wh_last_inside,
               wh_last_watch, wh_last_event, wh_last_contended>>

Watches == {"off", "fixed", "scroll"}

base_vars == <<mw_next_id, mw_requested, mw_ready, mw_id, mw_seq, mw_origin_ver, mw_size_ver,
               mw_writer_pc, mw_writer_kind, mw_writer_id, mw_writer_ver,
               mw_reader_pc, mw_reader_seq, mw_reader_id, mw_reader_origin, mw_reader_size,
               torn_rect_observed, key_blocked, key_passed, key_latched,
               wgc_session, wgc_has_cache, wgc_stale_returned>>

TypeOK ==
    /\ mw_next_id \in 1..2
    /\ mw_requested \in 0..2
    /\ mw_ready \in 0..2
    /\ mw_id \in 0..2
    /\ mw_seq \in 0..6
    /\ mw_origin_ver \in 0..2
    /\ mw_size_ver \in 0..2
    /\ mw_writer_pc \in {"idle", "seq_odd", "wrote_origin", "wrote_size", "seq_even"}
    /\ mw_writer_kind \in {"none", "activate", "update"}
    /\ mw_writer_id \in 0..2
    /\ mw_writer_ver \in 0..2
    /\ mw_reader_pc \in {"idle", "read_seq", "read_id", "read_origin", "read_size"}
    /\ mw_reader_seq \in 0..6
    /\ mw_reader_id \in 0..2
    /\ mw_reader_origin \in 0..2
    /\ mw_reader_size \in 0..2
    /\ torn_rect_observed \in BOOLEAN
    /\ key_blocked \in BOOLEAN
    /\ key_passed \in BOOLEAN
    /\ key_latched \in BOOLEAN
    /\ wgc_session \in {"none", "active", "closed_flag"}
    /\ wgc_has_cache \in BOOLEAN
    /\ wgc_stale_returned \in BOOLEAN
    /\ wh_mode \in {"Default", "Wheel"}
    /\ wh_mods \in BOOLEAN
    /\ wh_last \in {"none", "consumed", "passed"}
    /\ wh_last_mods \in BOOLEAN
    /\ wh_last_mode \in {"Default", "Wheel"}
    /\ wh_modified_emitted \in BOOLEAN
    /\ wh_fg \in BOOLEAN
    /\ wh_hook \in BOOLEAN
    /\ wh_sync_pending \in BOOLEAN
    /\ lw_watch \in Watches
    /\ wh_last_hooked \in BOOLEAN
    /\ wh_last_inside \in BOOLEAN
    /\ wh_last_watch \in Watches
    /\ wh_last_event \in {"none", "wheel", "links"}
    /\ wh_install_failed \in BOOLEAN
    /\ wh_last_contended \in BOOLEAN

Init ==
    /\ mw_next_id = 1
    /\ mw_requested = 0
    /\ mw_ready = 0
    /\ mw_id = 0
    /\ mw_seq = 0
    /\ mw_origin_ver = 0
    /\ mw_size_ver = 0
    /\ mw_writer_pc = "idle"
    /\ mw_writer_kind = "none"
    /\ mw_writer_id = 0
    /\ mw_writer_ver = 0
    /\ mw_reader_pc = "idle"
    /\ mw_reader_seq = 0
    /\ mw_reader_id = 0
    /\ mw_reader_origin = 0
    /\ mw_reader_size = 0
    /\ torn_rect_observed = FALSE
    /\ key_blocked = FALSE
    /\ key_passed = FALSE
    /\ key_latched = FALSE
    /\ wgc_session = "none"
    /\ wgc_has_cache = FALSE
    /\ wgc_stale_returned = FALSE
    /\ wh_mode = "Default"
    /\ wh_mods = FALSE
    /\ wh_last = "none"
    /\ wh_last_mods = FALSE
    /\ wh_last_mode = "Default"
    /\ wh_modified_emitted = FALSE
    /\ wh_fg = TRUE
    /\ wh_hook = FALSE
    /\ wh_sync_pending = FALSE
    /\ lw_watch = "off"
    /\ wh_last_hooked = FALSE
    /\ wh_last_inside = FALSE
    /\ wh_last_watch = "off"
    /\ wh_last_event = "none"
    /\ wh_install_failed = FALSE
    /\ wh_last_contended = FALSE

\* --- MenuWatch 7-atomic seqlock protocol (controls.rs:117-206) ---

PrepareMenu ==
    /\ mw_writer_pc = "idle"
    /\ mw_requested = 0
    /\ mw_id = 0
    /\ mw_seq <= 4
    /\ mw_requested' = mw_next_id
    /\ mw_next_id' = IF mw_next_id < 2 THEN mw_next_id + 1 ELSE mw_next_id
    /\ UNCHANGED <<mw_ready, mw_id, mw_seq, mw_origin_ver, mw_size_ver,
                   mw_writer_pc, mw_writer_kind, mw_writer_id, mw_writer_ver,
                   mw_reader_pc, mw_reader_seq, mw_reader_id, mw_reader_origin, mw_reader_size,
                   torn_rect_observed, key_blocked, key_passed, key_latched,
                   wgc_session, wgc_has_cache, wgc_stale_returned>>

HookConfirmReady ==
    /\ mw_requested /= 0
    /\ mw_ready /= mw_requested
    /\ mw_ready' = mw_requested
    /\ UNCHANGED <<mw_next_id, mw_requested, mw_id, mw_seq, mw_origin_ver, mw_size_ver,
                   mw_writer_pc, mw_writer_kind, mw_writer_id, mw_writer_ver,
                   mw_reader_pc, mw_reader_seq, mw_reader_id, mw_reader_origin, mw_reader_size,
                   torn_rect_observed, key_blocked, key_passed, key_latched,
                   wgc_session, wgc_has_cache, wgc_stale_returned>>

\* MenuWatch::activate -> store_rect begins: seq.fetch_add(1) (controls.rs:151-177)
ActivateBegin ==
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
                   torn_rect_observed, key_blocked, key_passed, key_latched,
                   wgc_session, wgc_has_cache, wgc_stale_returned>>

\* panels.rs:335 -> hook.update_item_menu_rect(id, new_rect) -> store_rect begins (controls.rs:158-177)
RepositionBegin ==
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
                   torn_rect_observed, key_blocked, key_passed, key_latched,
                   wgc_session, wgc_has_cache, wgc_stale_returned>>

StoreWriteOrigin ==
    /\ mw_writer_pc = "seq_odd"
    /\ mw_writer_pc' = "wrote_origin"
    /\ mw_origin_ver' = mw_writer_ver
    /\ UNCHANGED <<mw_next_id, mw_requested, mw_ready, mw_id, mw_seq, mw_size_ver,
                   mw_writer_kind, mw_writer_id, mw_writer_ver,
                   mw_reader_pc, mw_reader_seq, mw_reader_id, mw_reader_origin, mw_reader_size,
                   torn_rect_observed, key_blocked, key_passed, key_latched,
                   wgc_session, wgc_has_cache, wgc_stale_returned>>

StoreWriteSize ==
    /\ mw_writer_pc = "wrote_origin"
    /\ mw_writer_pc' = "wrote_size"
    /\ mw_size_ver' = mw_writer_ver
    /\ UNCHANGED <<mw_next_id, mw_requested, mw_ready, mw_id, mw_seq, mw_origin_ver,
                   mw_writer_kind, mw_writer_id, mw_writer_ver,
                   mw_reader_pc, mw_reader_seq, mw_reader_id, mw_reader_origin, mw_reader_size,
                   torn_rect_observed, key_blocked, key_passed, key_latched,
                   wgc_session, wgc_has_cache, wgc_stale_returned>>

\* store_rect finishes: seq.fetch_add(1) (now even)
StoreEndSeq ==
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
                   torn_rect_observed, key_blocked, key_passed, key_latched,
                   wgc_session, wgc_has_cache, wgc_stale_returned>>

\* activate publishes id after store_rect completes (controls.rs:155)
ActivatePublishId ==
    /\ mw_writer_pc = "seq_even"
    /\ mw_writer_kind = "activate"
    /\ mw_id' = mw_writer_id
    /\ mw_writer_pc' = "idle"
    /\ mw_writer_kind' = "none"
    /\ mw_writer_id' = 0
    /\ mw_writer_ver' = 0
    /\ UNCHANGED <<mw_next_id, mw_requested, mw_ready, mw_seq, mw_origin_ver, mw_size_ver,
                   mw_reader_pc, mw_reader_seq, mw_reader_id, mw_reader_origin, mw_reader_size,
                   torn_rect_observed, key_blocked, key_passed, key_latched,
                   wgc_session, wgc_has_cache, wgc_stale_returned>>

ClearMenu ==
    /\ mw_writer_pc = "idle"
    /\ (mw_id /= 0 \/ mw_requested /= 0)
    /\ mw_id' = 0
    /\ mw_requested' = 0
    /\ UNCHANGED <<mw_next_id, mw_ready, mw_seq, mw_origin_ver, mw_size_ver,
                   mw_writer_pc, mw_writer_kind, mw_writer_id, mw_writer_ver,
                   mw_reader_pc, mw_reader_seq, mw_reader_id, mw_reader_origin, mw_reader_size,
                   torn_rect_observed, key_blocked, key_passed, key_latched,
                   wgc_session, wgc_has_cache, wgc_stale_returned>>

\* Hook callback MenuWatch::outside (controls.rs:184-205)
ReaderReadSeq ==
    /\ mw_reader_pc = "idle"
    /\ mw_seq % 2 = 0
    /\ mw_reader_pc' = "read_seq"
    /\ mw_reader_seq' = mw_seq
    /\ UNCHANGED <<mw_next_id, mw_requested, mw_ready, mw_id, mw_seq, mw_origin_ver, mw_size_ver,
                   mw_writer_pc, mw_writer_kind, mw_writer_id, mw_writer_ver,
                   mw_reader_id, mw_reader_origin, mw_reader_size, torn_rect_observed,
                   key_blocked, key_passed, key_latched, wgc_session, wgc_has_cache, wgc_stale_returned>>

ReaderReadId ==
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
                   mw_reader_origin, mw_reader_size, torn_rect_observed,
                   key_blocked, key_passed, key_latched, wgc_session, wgc_has_cache, wgc_stale_returned>>

ReaderReadOrigin ==
    /\ mw_reader_pc = "read_id"
    /\ mw_reader_pc' = "read_origin"
    /\ mw_reader_origin' = mw_origin_ver
    /\ UNCHANGED <<mw_next_id, mw_requested, mw_ready, mw_id, mw_seq, mw_origin_ver, mw_size_ver,
                   mw_writer_pc, mw_writer_kind, mw_writer_id, mw_writer_ver,
                   mw_reader_seq, mw_reader_id, mw_reader_size, torn_rect_observed,
                   key_blocked, key_passed, key_latched, wgc_session, wgc_has_cache, wgc_stale_returned>>

ReaderReadSize ==
    /\ mw_reader_pc = "read_origin"
    /\ mw_reader_pc' = "read_size"
    /\ mw_reader_size' = mw_size_ver
    /\ UNCHANGED <<mw_next_id, mw_requested, mw_ready, mw_id, mw_seq, mw_origin_ver, mw_size_ver,
                   mw_writer_pc, mw_writer_kind, mw_writer_id, mw_writer_ver,
                   mw_reader_seq, mw_reader_id, mw_reader_origin, torn_rect_observed,
                   key_blocked, key_passed, key_latched, wgc_session, wgc_has_cache, wgc_stale_returned>>

ReaderVerifyIdAndSeq ==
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
                   mw_writer_pc, mw_writer_kind, mw_writer_id, mw_writer_ver,
                   key_blocked, key_passed, key_latched, wgc_session, wgc_has_cache, wgc_stale_returned>>

\* --- Dispatcher key disposition (dispatch.rs:387-389) ---

KeyDownLatch ==
    /\ ~key_blocked /\ ~key_passed
    /\ key_blocked' = TRUE
    /\ key_latched' = TRUE
    /\ UNCHANGED <<mw_next_id, mw_requested, mw_ready, mw_id, mw_seq, mw_origin_ver, mw_size_ver,
                   mw_writer_pc, mw_writer_kind, mw_writer_id, mw_writer_ver,
                   mw_reader_pc, mw_reader_seq, mw_reader_id, mw_reader_origin, mw_reader_size,
                   torn_rect_observed, key_passed, wgc_session, wgc_has_cache, wgc_stale_returned>>

KeyDownPass ==
    /\ ~key_blocked /\ ~key_passed
    /\ key_passed' = TRUE
    /\ UNCHANGED <<mw_next_id, mw_requested, mw_ready, mw_id, mw_seq, mw_origin_ver, mw_size_ver,
                   mw_writer_pc, mw_writer_kind, mw_writer_id, mw_writer_ver,
                   mw_reader_pc, mw_reader_seq, mw_reader_id, mw_reader_origin, mw_reader_size,
                   torn_rect_observed, key_blocked, key_latched, wgc_session, wgc_has_cache, wgc_stale_returned>>

KeyUp ==
    /\ (key_blocked \/ key_passed)
    /\ key_blocked' = FALSE
    /\ key_passed' = FALSE
    /\ key_latched' = FALSE
    /\ UNCHANGED <<mw_next_id, mw_requested, mw_ready, mw_id, mw_seq, mw_origin_ver, mw_size_ver,
                   mw_writer_pc, mw_writer_kind, mw_writer_id, mw_writer_ver,
                   mw_reader_pc, mw_reader_seq, mw_reader_id, mw_reader_origin, mw_reader_size,
                   torn_rect_observed, wgc_session, wgc_has_cache, wgc_stale_returned>>

\* --- WGC session closed & cached frame check (wgc.rs:228-243) ---

WgcBind ==
    /\ wgc_session = "none"
    /\ wgc_session' = "active"
    /\ wgc_has_cache' = FALSE
    /\ UNCHANGED <<mw_next_id, mw_requested, mw_ready, mw_id, mw_seq, mw_origin_ver, mw_size_ver,
                   mw_writer_pc, mw_writer_kind, mw_writer_id, mw_writer_ver,
                   mw_reader_pc, mw_reader_seq, mw_reader_id, mw_reader_origin, mw_reader_size,
                   torn_rect_observed, key_blocked, key_passed, key_latched, wgc_stale_returned>>

WgcCacheFrame ==
    /\ wgc_session = "active"
    /\ ~wgc_has_cache
    /\ wgc_has_cache' = TRUE
    /\ UNCHANGED <<mw_next_id, mw_requested, mw_ready, mw_id, mw_seq, mw_origin_ver, mw_size_ver,
                   mw_writer_pc, mw_writer_kind, mw_writer_id, mw_writer_ver,
                   mw_reader_pc, mw_reader_seq, mw_reader_id, mw_reader_origin, mw_reader_size,
                   torn_rect_observed, key_blocked, key_passed, key_latched, wgc_session, wgc_stale_returned>>

WgcItemClosedCallback ==
    /\ wgc_session = "active"
    /\ wgc_session' = "closed_flag"
    /\ UNCHANGED <<mw_next_id, mw_requested, mw_ready, mw_id, mw_seq, mw_origin_ver, mw_size_ver,
                   mw_writer_pc, mw_writer_kind, mw_writer_id, mw_writer_ver,
                   mw_reader_pc, mw_reader_seq, mw_reader_id, mw_reader_origin, mw_reader_size,
                   torn_rect_observed, key_blocked, key_passed, key_latched, wgc_has_cache, wgc_stale_returned>>

WgcCaptureAttempt ==
    /\ wgc_session = "closed_flag"
    /\ wgc_session' = "none"
    /\ wgc_has_cache' = FALSE
    /\ UNCHANGED <<mw_next_id, mw_requested, mw_ready, mw_id, mw_seq, mw_origin_ver, mw_size_ver,
                   mw_writer_pc, mw_writer_kind, mw_writer_id, mw_writer_ver,
                   mw_reader_pc, mw_reader_seq, mw_reader_id, mw_reader_origin, mw_reader_size,
                   torn_rect_observed, key_blocked, key_passed, key_latched, wgc_stale_returned>>

\* --- Mode::Wheel / Mode::Default gem-links wheel disposition (mouse.rs handle_mouse) ---
\* Popup pass-through and WheelGate throttling are abstracted away: a plain wheel
\* that reaches the gate in Mode::Wheel is consumed (the gate either emits or swallows it).
\* Every non-input step clears the last-input snapshot to keep the product small.

ClearLast ==
    /\ wh_last' = "none"
    /\ wh_last_mods' = FALSE
    /\ wh_last_mode' = "Default"
    /\ wh_last_hooked' = FALSE
    /\ wh_last_inside' = FALSE
    /\ wh_last_watch' = "off"
    /\ wh_last_event' = "none"
    /\ wh_last_contended' = FALSE

\* remove_mouse_hook keeps the hook for held tree buttons (abstracted away) and for
\* links_wheel_needs_mouse = game_foreground /\ links_wheel_active.
LinksNeedsMouse(fg, watch) == fg /\ watch /= "off"

\* sync_mode_at: Mode::Wheel always wants the hook; Mode::Default only for links.
HookWanted(mode, fg, watch) == mode = "Wheel" \/ LinksNeedsMouse(fg, watch)

\* store_mode + WM_SET_MODE -> sync_mode_at installs the hook.
EnterWheel ==
    /\ wh_mode = "Default"
    /\ wh_mode' = "Wheel"
    /\ wh_hook' = TRUE
    /\ wh_install_failed' = FALSE
    /\ ClearLast
    /\ UNCHANGED <<wh_mods, wh_modified_emitted, wh_fg, wh_sync_pending, lw_watch>>

\* Mouse button down in Mode::Wheel -> end_mode -> remove_mouse_hook (unless menus/links need it).
\* remove_mouse_hook never installs: a hook missing after a failed install stays missing.
EndWheel ==
    /\ wh_mode = "Wheel"
    /\ wh_mode' = "Default"
    /\ wh_hook' = (wh_hook /\ LinksNeedsMouse(wh_fg, lw_watch))
    /\ ClearLast
    /\ UNCHANGED <<wh_mods, wh_modified_emitted, wh_fg, wh_sync_pending, lw_watch,
                   wh_install_failed>>

\* Ctrl/Shift/Alt/Win down or up updates Dispatcher sides; neither ends Mode::Wheel.
ToggleModifier ==
    /\ wh_mods' = ~wh_mods
    /\ ClearLast
    /\ UNCHANGED <<wh_mode, wh_modified_emitted, wh_fg, wh_hook, wh_sync_pending, lw_watch,
                   wh_install_failed>>

\* foreground.rs set_foreground_with: leaving ends the mode and removes the hook
\* (game_foreground is already FALSE, so links no longer need it); returning runs
\* reinstall -> sync_mode, which installs the hook again when links are visible.
ForegroundChange ==
    /\ wh_fg' = ~wh_fg
    /\ IF wh_fg
       THEN /\ wh_mode' = "Default"
            /\ wh_hook' = FALSE
       ELSE /\ wh_hook' = HookWanted(wh_mode, TRUE, lw_watch)
            /\ UNCHANGED wh_mode
    /\ wh_install_failed' = (wh_install_failed /\ wh_fg)
    /\ ClearLast
    /\ UNCHANGED <<wh_mods, wh_modified_emitted, wh_sync_pending, lw_watch>>

\* panels.rs sync_panels / GemLinksWindow::close -> HookHandle::set_links_wheel.
\* Only a None <-> Some change posts WM_SYNC_MENUS (rect/scroll updates do not).
SetLinksWheel ==
    \E w \in Watches :
        /\ w /= lw_watch
        /\ lw_watch' = w
        /\ wh_sync_pending' = (wh_sync_pending \/ ((w = "off") /= (lw_watch = "off")))
        /\ ClearLast
        /\ UNCHANGED <<wh_mode, wh_mods, wh_modified_emitted, wh_fg, wh_hook, wh_install_failed>>

\* Hook thread handles WM_SYNC_MENUS -> sync_mode -> sync_mode_at.
SyncMode ==
    /\ wh_sync_pending
    /\ wh_sync_pending' = FALSE
    /\ wh_hook' = HookWanted(wh_mode, wh_fg, lw_watch)
    /\ wh_install_failed' = FALSE
    /\ ClearLast
    /\ UNCHANGED <<wh_mode, wh_mods, wh_modified_emitted, wh_fg, lw_watch>>

\* sync_mode_at needs a new hook but install_mouse_hook (SetWindowsHookExW) fails:
\* finish_mouse_install leaves mouse_hook None and the message is consumed.
SyncHookFail ==
    /\ wh_sync_pending
    /\ ~wh_hook
    /\ HookWanted(wh_mode, wh_fg, lw_watch)
    /\ wh_sync_pending' = FALSE
    /\ wh_install_failed' = TRUE
    /\ ClearLast
    /\ UNCHANGED <<wh_mode, wh_mods, wh_modified_emitted, wh_fg, wh_hook, lw_watch>>

\* mode.rs mouse_watchdog: a wanted hook that is missing (failed install) or silent is
\* reinstalled because links_wheel_needs_mouse is part of `wanted`; Default mode re-syncs.
\* A failed retry is a stutter step, so it is left out.
WatchdogReinstall ==
    /\ wh_hook /= HookWanted(wh_mode, wh_fg, lw_watch)
    /\ wh_hook' = HookWanted(wh_mode, wh_fg, lw_watch)
    /\ wh_install_failed' = FALSE
    /\ ClearLast
    /\ UNCHANGED <<wh_mode, wh_mods, wh_modified_emitted, wh_fg, wh_sync_pending, lw_watch>>

\* WM_MOUSEWHEEL. Without an installed hook or with the game in the background the
\* callback does nothing. Mode::Wheel: mouse.rs `WM_MOUSEWHEEL if modifier_bits() != 0 => {}`.
\* Mode::Default: links branch consumes only a plain wheel that is not over a scrollable window.
\* `contended`: Controls::links_wheel_passes lost try_read() to set_links_wheel's writer and
\* passes the wheel instead of judging by the stale cache.
WheelInput ==
    \E inside, contended \in BOOLEAN :
        LET hooked == wh_hook /\ wh_fg
            wheel == hooked /\ wh_mode = "Wheel" /\ ~wh_mods
            links == /\ hooked
                     /\ wh_mode = "Default"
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
        /\ wh_last_contended' = contended
        /\ wh_modified_emitted' = (wh_modified_emitted \/ (wh_mods /\ (wheel \/ links)))
        /\ UNCHANGED <<wh_mode, wh_mods, wh_fg, wh_hook, wh_sync_pending, lw_watch,
                       wh_install_failed>>

WheelNext ==
    \/ EnterWheel
    \/ EndWheel
    \/ ToggleModifier
    \/ ForegroundChange
    \/ SetLinksWheel
    \/ SyncMode
    \/ SyncHookFail
    \/ WatchdogReinstall
    \/ WheelInput

BaseNext ==
    \/ PrepareMenu
    \/ HookConfirmReady
    \/ ActivateBegin
    \/ RepositionBegin
    \/ StoreWriteOrigin
    \/ StoreWriteSize
    \/ StoreEndSeq
    \/ ActivatePublishId
    \/ ClearMenu
    \/ ReaderReadSeq
    \/ ReaderReadId
    \/ ReaderReadOrigin
    \/ ReaderReadSize
    \/ ReaderVerifyIdAndSeq
    \/ KeyDownLatch
    \/ KeyDownPass
    \/ KeyUp
    \/ WgcBind
    \/ WgcCacheFrame
    \/ WgcItemClosedCallback
    \/ WgcCaptureAttempt

Next ==
    \/ BaseNext /\ UNCHANGED wheel_vars
    \/ WheelNext /\ UNCHANGED base_vars

Spec == Init /\ [][Next]_vars

\* --- Invariants ---

NoTornMenuWatchRect ==
    ~torn_rect_observed

KeyDispositionExclusive ==
    /\ ~(key_blocked /\ key_passed)
    /\ (key_latched => key_blocked)

NoWgcFrameAfterClosed ==
    ~wgc_stale_returned

\* Ctrl+wheel (stash tab switch), Shift+wheel, Alt+wheel reach the game in Mode::Wheel.
NoModifiedWheelConsumed ==
    /\ (wh_last = "consumed" => ~wh_last_mods)
    /\ ~wh_modified_emitted

\* A modified wheel passes without leaving Mode::Wheel.
ModifiedWheelKeepsWheelMode ==
    (wh_last = "passed" /\ wh_last_mods /\ wh_last_mode = "Wheel") => wh_mode = "Wheel"

\* Once modifiers are released, a plain wheel in Mode::Wheel is consumed again.
PlainWheelConsumedInWheelMode ==
    (wh_last /= "none" /\ wh_last_hooked /\ wh_last_mode = "Wheel" /\ ~wh_last_mods)
        => wh_last = "consumed"

\* Over a scrollable gem-links window the plain wheel reaches GPUI (body scroll, tab wheel).
LinksScrollInsidePasses ==
    (wh_last /= "none" /\ wh_last_mode = "Default" /\ wh_last_watch = "scroll" /\ wh_last_inside)
        => wh_last = "passed"

\* Without a multi-set gem-links window, Mode::Default never takes the wheel.
LinksOffPasses ==
    (wh_last /= "none" /\ wh_last_mode = "Default" /\ wh_last_watch = "off")
        => wh_last = "passed"

\* Outside the window (or over an unscrollable one) a plain wheel steps sets exactly once,
\* unless the watch was being rewritten (lock contention passes it).
LinksPlainWheelStepsSets ==
    (/\ wh_last /= "none" /\ wh_last_hooked /\ wh_last_mode = "Default"
     /\ wh_last_watch /= "off" /\ ~wh_last_mods /\ ~wh_last_contended
     /\ ~(wh_last_watch = "scroll" /\ wh_last_inside))
        => (wh_last = "consumed" /\ wh_last_event = "links")

\* Only the links branch emits LinksWheel, and only in Mode::Default.
LinksEventOnlyInDefault ==
    (wh_last_event = "links" => wh_last_mode = "Default")
    /\ (wh_last_event = "wheel" => wh_last_mode = "Wheel")

\* After WM_SYNC_MENUS is handled, closing gem links leaves no hook in Mode::Default.
LinksOffReleasesHook ==
    (~wh_sync_pending /\ wh_mode = "Default" /\ lw_watch = "off") => ~wh_hook

\* While the game is foreground and multi-set gem links are visible, the hook stays
\* installed once the toggle has been synced (end_mode, foreground return, watchdog),
\* except between a failed install and the mouse_watchdog retry.
LinksOnKeepsHook ==
    (~wh_sync_pending /\ ~wh_install_failed /\ wh_fg /\ lw_watch /= "off") => wh_hook

\* The failed-install exemption above lasts only until a hook is installed again
\* (WatchdogReinstall, SyncMode, EnterWheel, foreground return all clear it).
FailedInstallMeansNoHook ==
    wh_install_failed => ~wh_hook

\* Losing try_read() to a writer never consumes the wheel with a stale cache.
LinksContentionPasses ==
    (wh_last /= "none" /\ wh_last_mode = "Default" /\ wh_last_contended)
        => wh_last = "passed"

====
