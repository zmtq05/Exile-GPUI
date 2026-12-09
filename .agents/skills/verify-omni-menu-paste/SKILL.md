---
name: verify-omni-menu-paste
description: "Formally verify Exile-GPUI's Omni-key 3-way join, SearchMenu/CursorExit dismissal lifecycle, and shared Win32 item_menu hook ownership with TLA+/TLC. Use whenever changing crates/app/src/omni/*, crates/app/src/app/coordinator/menu/{effects,commands,omni_input}.rs, crates/app/src/app/coordinator/panels.rs, or crates/app/src/app/coordinator/attachment.rs."
---

# Verify Omni Key, Search Menu, and Shared Hook Ownership

## Promise and Harm

- **Promise 1 (`ItemMenuHookNotClobbered`):** While an `OpenItemMenu` is waiting for mouse-hook preparation or visible on screen, no stale `SearchDismissal` drop guard from a previously open `SearchMenu` wipes the shared `hook.controls.item_menu` watcher.
  - *Harm if broken:* Opening a chat-macro menu while a search menu is open leaves `OpenItemMenu` stuck waiting forever or silently drops click-outside dismissal.
- **Promise 2 (`NoDoubleActivateHook`):** `hook.activate_item_menu` is only called when `controls.item_menu.id == 0`.
  - *Harm if broken:* Repositioning an already-active `SearchMenu` trips `debug_assert_eq!(self.id(), 0)` in debug builds and races `MenuWatch::outside()` in release builds.
- **Promise 3 (`NoOverlayInBackground`):** Once the game loses foreground, no in-flight omni join, search menu, item menu, or mouse-hook dismissal remains active.

## Coverage Record

- **Sync commit:** `d175a05` (+ uncommitted working tree audited 2026-12-09)
- **Covered files:**
  - `crates/app/src/omni/mod.rs` (`MenuState`, `CursorExit`, `SearchDismissal`, `CaptureState`, `ForegroundEpoch`)
  - `crates/app/src/omni/press.rs` (`OmniPress`, `OmniJoin`, `decide_by`)
  - `crates/app/src/app/coordinator/menu/effects.rs` (`MenuEffect::Open`, `MenuEffect::ItemMenu`)
  - `crates/app/src/app/coordinator/menu/commands.rs` (`handle_chat_macro_action` L270-279)
  - `crates/app/src/app/coordinator/panels.rs` (`sync_panels` L322-343, L415-436)
  - `crates/platform/src/hook/controls.rs` (`MenuWatch::activate` L68-80)
- **Spec:** `.agents/skills/verify-omni-menu-paste/spec/OmniMenuPaste.tla`
- **Config:** `.agents/skills/verify-omni-menu-paste/spec/OmniMenuPaste.cfg`
- **View:** `.agents/skills/verify-omni-menu-paste/spec/view.mjs`

Move the sync commit forward only after confirming that `OmniMenuPaste.tla` still describes the covered files at the new commit.

## How to Run

Check the model and inspect every result with the pstack `/statechart` skill on `.agents/skills/verify-omni-menu-paste/spec/OmniMenuPaste.tla` (using `--view .agents/skills/verify-omni-menu-paste/spec/view.mjs` and a fresh `--out` directory outside the repo).

Direct TLC check (reproducible version: `tla2tools.jar` v1.7.4, Temurin Java 25):

```powershell
java -cp "$env:TLA2TOOLS" tlc2.TLC -workers 1 -fp 0 -config .agents/skills/verify-omni-menu-paste/spec/OmniMenuPaste.cfg .agents/skills/verify-omni-menu-paste/spec/OmniMenuPaste.tla
```

## Status at Sync Commit

All invariants (`TypeOK`, `ItemMenuHookNotClobbered`, `NoDoubleActivateHook`, `NoOverlayInBackground`, `NoDeadlock`) **pass** after fixing:
1. `commands.rs:270` (plus `attachment.rs:173` and `lifecycle.rs:204`): now calls `self.menu_state.close_search()` instead of direct `self.menu_state.open = None`, dropping `SearchDismissal` before `OpenItemMenu::open_commands` prepares the shared hook.
2. `panels.rs:335`: now calls `hook.update_item_menu_rect(id, self.windows.menu_rect)` on `search_repositioned` instead of re-calling `activate_item_menu`.

## Bounds and Exclusions

- **Verified:** All interleavings of omni press, clipboard copy, screen capture, search/item menu open/close/reposition, chat-macro menu override, and foreground loss/gain (single active omni request).
- **Not covered:** Multi-step wheel paste queue (`PasteState.pending` / `PasteWorker` OS SendInput timing), Win32 pixel coordinates, DPI scaling math, and `AcquireWindow` drag physics.

## Interpreting Failures & Updating

- If a covered file changed since the sync commit, first check whether the spec drifted or product code introduced a new interleaving. Replay any TLC counterexample against the real Rust code step by step.
- Never weaken an invariant to make TLC pass. If behavior intentionally changed, update the TLA+ actions and invariants, re-run `/statechart`, and update the sync commit. Use `/maintain-formal-verification-skill` for routine resyncs.
