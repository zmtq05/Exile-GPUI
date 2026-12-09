---
name: verify-settings-persistence
description: "Formally verify Exile-GPUI's UiSettings save/restart locking, SaveQueue CSV barrier, and SearchEdits::ReadyState confirmation modal exclusivity with TLA+/TLC. Use whenever changing crates/app/src/ui/settings_window/{mod,persistence}.rs, crates/app/src/ui/settings_edit/{apply,search/mod}.rs, or crates/app/src/save_queue.rs."
---

# Verify Settings Persistence, SaveQueue Barrier, and Search Modals

## Promise and Harm

- **Promise 1 (`NoSearchSaveStartedWhileRestarting` & `NoConcurrentApplyAndSearchSave`):** Once a restart-apply write begins or a restart process is spawned (`applying = true`), no `search_strings.toml` save runs concurrently or starts afterwards.
  - *Harm if broken:* Partial or racing TOML writes during app restart corrupt user search strings or silently drop edits.
- **Promise 2 (`NoCsvResurrection`):** A failed in-flight `SaveQueue` `AppendCsv` never resurrects deleted rows after a superseding `Write`/`Remove` (`csv_barrier > generation`).
- **Promise 3 (`AtMostOneSearchModal`):** In `SearchEdits::ReadyState`, at most one destructive confirmation prompt (`confirm_delete_list`, `confirm_delete_entry`, `confirm_reload`, `confirm_overwrite`) is active at a time.
  - *Harm if broken:* Overlapping confirmation bars confuse the user and allow accidental deletion or discard.

## Coverage Record

- **Sync commit:** `d175a05` (+ uncommitted working tree audited 2026-12-09)
- **Covered files:**
  - `crates/app/src/ui/settings_window/mod.rs` (`UiSettings`, `SaveState` L132-155)
  - `crates/app/src/ui/settings_window/persistence.rs` (`submit_search_save`, `submit_apply` L128-235)
  - `crates/app/src/ui/settings_edit/apply.rs` (`can_apply`, `search_blocks_apply` L14-43)
  - `crates/app/src/ui/settings_edit/search/mod.rs` (`ReadyState`, `search_action` L167-196, L884-962, L1076-1186)
  - `crates/app/src/save_queue.rs` (`Pending`, `csv_barrier` L147-284)
- **Spec:** `.agents/skills/verify-settings-persistence/spec/SettingsPersistence.tla`
- **Config:** `.agents/skills/verify-settings-persistence/spec/SettingsPersistence.cfg`

Move the sync commit forward only after confirming that `SettingsPersistence.tla` still describes the covered files at the new commit.

## How to Run

Read every TLC result with the pstack `/statechart` skill on `.agents/skills/verify-settings-persistence/spec/SettingsPersistence.tla` (writing to a fresh `--out` directory outside the repo).

Direct TLC check (reproducible version: `tla2tools.jar` v1.7.4, Temurin Java 25):

```powershell
java -cp "$env:TLA2TOOLS" tlc2.TLC -workers 1 -fp 0 -config .agents/skills/verify-settings-persistence/spec/SettingsPersistence.cfg .agents/skills/verify-settings-persistence/spec/SettingsPersistence.tla
```

## Status at Sync Commit

All invariants (`TypeOK`, `NoSearchSaveStartedWhileRestarting`, `NoConcurrentApplyAndSearchSave`, `NoCsvResurrection`, `AtMostOneSearchModal`, `NoDeadlock`) **pass** after fixing:
1. `crates/app/src/ui/settings_edit/search/mod.rs` (`L933`, `L960`, `L1081`, `L1191`): `Action::Reload` and `Action::Overwrite` now clear both `confirm_delete_list` and `confirm_delete_entry`, and arming either delete confirmation clears the other.
2. **Design note on `UiSettings::submit_apply`:** `NoConcurrentApplyAndSearchSave` holds because `SettingsWindow::can_apply` (`apply.rs:28`) checks `is_search_saving()`. `UiSettings::submit_apply` itself (`persistence.rs:187`) does not enforce `~is_search_saving()`.

## Bounds and Exclusions

- **Verified:** Save/apply/quit concurrency, 2-generation `SaveQueue` CSV barrier ordering, and `SearchEdits::ReadyState` panel-aware confirmation modal transitions.
- **Not covered:** Partial byte-offset CSV write resumption (`PartialCsvWrite::can_resume`), OS filesystem rename atomicity, TOML parse/roundtrip validation, and `PathProbe` 300ms timer jitter.

## Interpreting Failures & Updating

- Replay any TLC counterexample against `SearchEdits::search_action`, `UiSettings`, or `SaveQueue`.
- Use `/maintain-formal-verification-skill` to keep the spec synchronized after intentional code changes.
