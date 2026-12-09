---- MODULE Win32HookCapture ----
(*
 * Formal model of Exile-GPUI's Win32 cross-thread protocols (post-seqlock fix):
 *   - hook::MenuWatch 7-atomic seqlock handshake & rect read (controls.rs:39-124)
 *     including panels.rs:335 calling hook.update_item_menu_rect(id, new_rect)
 *   - hook::Dispatcher per-key disposition (dispatch.rs:379-390)
 *   - WgcCapturer session closed flag & cached frame check (capture/wgc.rs:213-320)
 *
 * Synced to HEAD d175a05 (+ verified fixes 2026-12-09).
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
    wgc_stale_returned

vars == <<mw_next_id, mw_requested, mw_ready, mw_id, mw_seq, mw_origin_ver, mw_size_ver,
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

\* --- MenuWatch 7-atomic seqlock protocol (controls.rs:54-123) ---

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

\* MenuWatch::activate -> store_rect begins: seq.fetch_add(1) (controls.rs:69-85)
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

\* panels.rs:335 -> hook.update_item_menu_rect(id, new_rect) -> store_rect begins (controls.rs:76-85)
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

\* activate publishes id after store_rect completes (controls.rs:73)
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

\* Hook callback MenuWatch::outside (controls.rs:102-123)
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

Next ==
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

Spec == Init /\ [][Next]_vars

\* --- Invariants ---

NoTornMenuWatchRect ==
    ~torn_rect_observed

KeyDispositionExclusive ==
    /\ ~(key_blocked /\ key_passed)
    /\ (key_latched => key_blocked)

NoWgcFrameAfterClosed ==
    ~wgc_stale_returned

====
