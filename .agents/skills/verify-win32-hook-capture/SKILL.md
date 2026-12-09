---
name: verify-win32-hook-capture
description: "Formally verify Exile-GPUI's Win32 cross-thread MenuWatch 7-atomic seqlock rect read, Dispatcher key disposition exclusivity, Mode::Wheel modified-wheel pass-through, Mode::Default gem-links plain-wheel set stepping (links_wheel), and WgcCapturer closed-session handling with TLA+/TLC. Use whenever changing crates/platform/src/hook/{controls,dispatch,keyboard,mode,mouse,state,thread,wheel}.rs, crates/platform/src/capture/wgc.rs, crates/app/src/ui/gem_links.rs (wheel_watch/close), or crates/app/src/app/coordinator/panels.rs."
---

# Verify Win32 Hook MenuWatch, Key Disposition, Wheel Modifiers, and WGC Session

## Promise and Harm

- **Promise 1 (`NoTornMenuWatchRect`):** The Win32 mouse-hook callback (`MenuWatch::outside`) never evaluates click-outside dismissal using a torn `PhysicalRect` combining one menu position's `origin` with another position's `size`.
  - *Harm if broken:* Clicks inside a repositioned search menu spuriously dismiss it (or clicks outside fail to dismiss it), and debug builds panic at `controls.rs:153` (`debug_assert_eq!(self.id(), 0)`).
- **Promise 2 (`KeyDispositionExclusive`):** In `Dispatcher`, no physical key is simultaneously `blocked` and `passed`, and `latched` always implies `blocked`.
- **Promise 3 (`NoModifiedWheelConsumed`, `ModifiedWheelKeepsWheelMode`, `PlainWheelConsumedInWheelMode`):** In `Mode::Wheel`, a `WM_MOUSEWHEEL` with any modifier held (`Dispatcher::modifier_bits() != 0`) is passed to the game without emitting `MouseEvent::Wheel` and without ending `Mode::Wheel`; once modifiers are released a plain wheel is consumed through `WheelGate` again.
  - *Harm if broken:* `Ctrl+wheel` stash-tab switching, `Shift+wheel`, and `Alt+wheel` stop working in the game while the acquire popup is open, and the app scrolls its own list instead.
- **Promise 5 (`LinksScrollInsidePasses`, `LinksOffPasses`, `LinksPlainWheelStepsSets`, `LinksEventOnlyInDefault`, `LinksOffReleasesHook`, `LinksOnKeepsHook`, `FailedInstallMeansNoHook`, `LinksContentionPasses`; `NoModifiedWheelConsumed` also covers this branch):** In `Mode::Default`, while multi-set gem links are visible (`Controls::links_wheel = Some((rect, scrollable))`) and the game is foreground, a plain `WM_MOUSEWHEEL` is consumed and emits exactly one `MouseEvent::LinksWheel`, except over a `scrollable` window (body scroll / tab wheel go to GPUI). A modified wheel always passes, and so does a wheel whose `Controls::links_wheel_passes` loses `try_read()` to the `set_links_wheel` writer (it never judges by the stale hook-thread cache). With links off the wheel passes; once the `WM_SYNC_MENUS` posted by `set_links_wheel` (None <-> Some) is handled the mouse hook is gone, and while links are on and the game is foreground every sync path (`end_mode`, foreground return, `mouse_watchdog`) keeps the hook installed. The only exception is a failed `SetWindowsHookExW` in `sync_mode_at` (`SyncHookFail`): the hook stays missing until the next `mouse_watchdog` reinstalls it (`WatchdogReinstall`, because `links_wheel_needs_mouse` is part of its `wanted`), and `end_mode` never installs a hook in between.
  - *Harm if broken:* `Ctrl+wheel` stash-tab switching is eaten while the gem-links overlay is open, the scrollable body cannot be scrolled, the low-level mouse hook lingers after the overlay closes, a wheel during a watch rewrite is consumed by an outdated rect/scrollable decision, or one failed hook install disables set stepping until the overlay is reopened.
- **Promise 4 (`NoWgcFrameAfterClosed`):** After `GraphicsCaptureItem::Closed` fires (`closed = true`), `WgcCapturer` does not return stale cached frames without rebinding.

## Coverage Record

- **Sync commit:** `cdb951c` (+ uncommitted `Mode::Wheel` modifier pass-through, `Controls` helper refactor, and gem-links `links_wheel` incl. install-failure watchdog retry and `try_read` contention pass, 2026-12-09)
- **Covered files:**
  - `crates/platform/src/hook/controls.rs` (`MenuWatch` L106-206; `Controls::menus`/`any_menu_requested`/`any_menu_active`/`clear_menu_ready` L55-74 only route to it)
  - `crates/platform/src/hook/controls.rs` (`set_links_wheel` / `links_wheel_active` / `links_wheel_passes`)
  - `crates/platform/src/hook/mouse.rs` (`handle_mouse` `Mode::Default` links branch and `Mode::Wheel` branch with modifier guards; `links_wheel_needs_mouse`, `remove_mouse_hook`)
  - `crates/platform/src/hook/mode.rs` (`sync_mode_at`, `mouse_watchdog`, `end_mode`), `foreground.rs` (`set_foreground_with`), `thread.rs` (`HookHandle::set_links_wheel`)
  - `crates/app/src/app/coordinator/panels.rs` (`hook.set_links_wheel(GemLinksWindow::wheel_watch)`), `crates/app/src/ui/gem_links.rs` (`wheel_watch`, `close`)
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

All invariants (`TypeOK`, `NoTornMenuWatchRect`, `KeyDispositionExclusive`, `NoWgcFrameAfterClosed`, `NoModifiedWheelConsumed`, `ModifiedWheelKeepsWheelMode`, `PlainWheelConsumedInWheelMode`, `LinksScrollInsidePasses`, `LinksOffPasses`, `LinksPlainWheelStepsSets`, `LinksEventOnlyInDefault`, `LinksOffReleasesHook`, `LinksOnKeepsHook`, `FailedInstallMeansNoHook`, `LinksContentionPasses`, `NoDeadlock`) **pass** (TLC 2.19, Temurin 25: 5,228,100 distinct states, depth 37, ~60 s with 4 workers). Mutations checked: dropping the links modifier guard -> `NoModifiedWheelConsumed`; dropping the scrollable-inside pass -> `LinksScrollInsidePasses`; making `end_mode` always remove the hook -> `LinksOnKeepsHook`; judging a contended `try_read` by the stale cache -> `LinksContentionPasses`; a silent `SyncHookFail` that does not await the watchdog -> `LinksOnKeepsHook`. The watchdog retry itself is a safety-only model here (no fairness/liveness); `links_wheel_first_install_failure_is_retried_by_the_mouse_watchdog` in `crates/platform/src/hook/tests.rs` covers it in Rust. Earlier fixes:
1. `crates/platform/src/hook/controls.rs` (`L112`, `L151-205`) & `thread.rs:233` & `panels.rs:335`: `MenuWatch` now uses a `SeqCst` seqlock counter (`seq: AtomicU64`) around `origin`/`size` writes in `store_rect()`, exposes `update_rect()` / `update_item_menu_rect()` for in-place `search_repositioned` updates, and `outside()` rejects any read overlapping an odd or changed `seq`.
2. `crates/platform/src/hook/mouse.rs:191`: `Mode::Wheel` passes `WM_MOUSEWHEEL` when `modifier_bits() != 0` instead of feeding it to `WheelGate`. Mutating `WheelInput` back to ignore `wh_mods` makes TLC report `NoModifiedWheelConsumed` violated.

## Bounds and Exclusions

- **Verified:** Fine-grained atomic interleavings of `MenuWatch::activate`/`clear`/`outside` under monotonic opening IDs (1..2) plus in-place reposition, single-key `Dispatcher` disposition transitions, `Mode::Wheel` enter/end with modifier press/release and wheel input, gem-links watch off/fixed/scroll toggles with the asynchronous `WM_SYNC_MENUS`, foreground loss/return and `mouse_watchdog` resync, links hook install failure in `sync_mode_at` followed by the watchdog retry, `links_wheel` `try_read` contention at any wheel, cursor inside/outside the window, and WGC closed-flag vs capture check.
- **Not covered:** Weak CPU memory ordering below `SeqCst` (Rust code uses `SeqCst` on `MenuWatch` rect/id), Win32 `WH_MOUSE_LL` timeout eviction, `LogReader` file-rotation checkpoint reads, multi-key modifier chord combinations, `Mode::Tree` wheel handling, `WheelGate` throttling/popup pass-through (abstracted as "plain wheel is consumed"), `EventRetry` back-pressure on `LinksWheel` (a full queue passes the wheel), a failed install on foreground return or `EnterWheel` (only the `WM_SYNC_MENUS` path is modeled; a failed watchdog retry is a stutter step), menu-owned hooks, and the GPUI side of `step_set` (covered by `crates/app/tests/ui/gem_links.rs`).

## Interpreting Failures & Updating

- Replay any TLC counterexample directly against `controls.rs` / `mouse.rs` / `panels.rs` / `dispatch.rs` / `wgc.rs`.
- Use `/maintain-formal-verification-skill` whenever `hook/` or `capture/wgc.rs` changes.
