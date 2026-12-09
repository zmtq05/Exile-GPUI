---
name: verify-win32-hook-capture
description: "Formally verify Exile-GPUI's Win32 cross-thread MenuWatch 6-atomic rect read, Dispatcher key disposition exclusivity, and WgcCapturer closed-session handling with TLA+/TLC. Use whenever changing crates/platform/src/hook/{controls,dispatch,mouse,state,thread,wheel}.rs, crates/platform/src/capture/wgc.rs, or crates/app/src/app/coordinator/panels.rs."
---

# Verify Win32 Hook MenuWatch, Key Disposition, and WGC Session

## Promise and Harm

- **Promise 1 (`NoTornMenuWatchRect`):** The Win32 mouse-hook callback (`MenuWatch::outside`) never evaluates click-outside dismissal using a torn `PhysicalRect` combining one menu position's `origin` with another position's `size`.
  - *Harm if broken:* Clicks inside a repositioned search menu spuriously dismiss it (or clicks outside fail to dismiss it), and debug builds panic at `controls.rs:70` (`debug_assert_eq!(self.id(), 0)`).
- **Promise 2 (`KeyDispositionExclusive`):** In `Dispatcher`, no physical key is simultaneously `blocked` and `passed`, and `latched` always implies `blocked`.
- **Promise 3 (`NoWgcFrameAfterClosed`):** After `GraphicsCaptureItem::Closed` fires (`closed = true`), `WgcCapturer` does not return stale cached frames without rebinding.

## Coverage Record

- **Sync commit:** `d175a05` (+ uncommitted working tree audited 2026-12-09)
- **Covered files:**
  - `crates/platform/src/hook/controls.rs` (`MenuWatch` L39-105)
  - `crates/app/src/app/coordinator/panels.rs` (`search_repositioned` -> `hook.activate_item_menu` L334-336)
  - `crates/platform/src/hook/dispatch.rs` (`Dispatcher` `latched`/`blocked`/`passed` L379-390)
  - `crates/platform/src/capture/wgc.rs` (`Session::check_open`, `try_next_frame` L213-320)
- **Spec:** `.agents/skills/verify-win32-hook-capture/spec/Win32HookCapture.tla`
- **Config:** `.agents/skills/verify-win32-hook-capture/spec/Win32HookCapture.cfg`

Move the sync commit forward only after confirming that `Win32HookCapture.tla` still describes the covered files at the new commit.

## How to Run

Read every TLC result with the pstack `/statechart` skill on `.agents/skills/verify-win32-hook-capture/spec/Win32HookCapture.tla` (writing to a fresh `--out` directory outside the repo).

Direct TLC check (reproducible version: `tla2tools.jar` v1.7.4, Temurin Java 25):

```powershell
java -cp "$env:TLA2TOOLS" tlc2.TLC -workers 1 -fp 0 -config .agents/skills/verify-win32-hook-capture/spec/Win32HookCapture.cfg .agents/skills/verify-win32-hook-capture/spec/Win32HookCapture.tla
```

## Status at Sync Commit

All invariants (`TypeOK`, `NoTornMenuWatchRect`, `KeyDispositionExclusive`, `NoWgcFrameAfterClosed`, `NoDeadlock`) **pass** after fixing:
1. `crates/platform/src/hook/controls.rs` (`L44`, `L69-123`) & `thread.rs:234` & `panels.rs:335`: `MenuWatch` now uses a `SeqCst` seqlock counter (`seq: AtomicU64`) around `origin`/`size` writes in `store_rect()`, exposes `update_rect()` / `update_item_menu_rect()` for in-place `search_repositioned` updates, and `outside()` rejects any read overlapping an odd or changed `seq`.

## Bounds and Exclusions

- **Verified:** Fine-grained atomic interleavings of `MenuWatch::activate`/`clear`/`outside` under monotonic opening IDs (1..2) plus in-place reposition, single-key `Dispatcher` disposition transitions, and WGC closed-flag vs capture check.
- **Not covered:** Weak CPU memory ordering below `SeqCst` (Rust code uses `SeqCst` on `MenuWatch` rect/id), Win32 `WH_MOUSE_LL` timeout eviction, `LogReader` file-rotation checkpoint reads, and multi-key modifier chord combinations.

## Interpreting Failures & Updating

- Replay any TLC counterexample directly against `controls.rs` / `panels.rs` / `dispatch.rs` / `wgc.rs`.
- Use `/maintain-formal-verification-skill` whenever `hook/` or `capture/wgc.rs` changes.
