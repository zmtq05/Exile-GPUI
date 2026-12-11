---
name: startup-datapack
description: "Formally verify Exile-GPUI's restart token handoff, single-instance lock, managed datapack ensure/repair download budget, atomic swap/rollback, and progress-window cancel-vs-commit race with TLA+/TLC. Use whenever changing crates/app/src/restart.rs, crates/app/src/app/{mod,startup}.rs, crates/app/src/datapack_update.rs, crates/core/src/datapack/install.rs, or crates/platform/src/{progress,instance,process}.rs."
---

# Startup, Restart Handoff, and Datapack Install/Rollback Verification

## Promise and Harm

- **Promise 1 (`LockOnlyAfterParentExit`):** During a restart (`EXILE_GPUI_RESTART`), the child never acquires `Local\Exile-GPUI` before the parent process exits.
  - *Harm if broken:* A timed-out or failing parent wait either races the dying instance over user files or misreports a wait failure as a duplicate launch.
- **Promise 2 (`LiveRestoredOnFailedSwap`):** An install failure or pre-commit cancellation never leaves `live` missing without attempting rollback when `had_live` was true, and if rollback itself fails, the displaced pack remains preserved on disk (`.prev` or `staging.keep()`).
  - *Harm if broken:* A failed update or antivirus file lock destroys the player's working datapack and leaves the app unable to start offline.
- **Promise 3 (`AtMostOneDownloadAttempt`):** A single startup makes at most one network `download_and_install` attempt across `ensure` and `repair`.
  - *Harm if broken:* A damaged pack with an unreachable or failing download triggers a redundant second download window and doubles startup delay.
- **Promise 4 (`NoSuccessAfterFailure`):** A failed download, extraction, validation, or swap never reports installed-success.
  - *Harm if broken:* Startup shows an update-succeeded toast while leaving stale or damaged files behind.
- **Promise 5 (`NoSuccessAfterCancelOrFailure`):** An accepted cancellation or installation failure never produces an installed-success outcome.
  - *Harm if broken:* A player can cancel a download or install and still be told the pack was installed.

## Coverage Record

- **Coverage baseline:** `0689b05`. The model includes the atomic cancel/commit fix.
- **Covered files:**
  - `crates/app/src/restart.rs` (`RestartRequest`, `RESTART_ENV`, `take_from_env`, `may_check_single_instance`)
  - `crates/app/src/app/mod.rs` (`run` L580-726: restart wait, `single_instance`, `managed`, `downloaded`, `startup_error`)
  - `crates/app/src/app/startup.rs` (`checks_pack_update`, `manages_pack`, `load_managed_pack` L298-364)
  - `crates/app/src/datapack_update.rs` (`Ensured`, `ensure`, `has_user_pack`, `repair`, `RepairOutcome`, `restore_loadable_backup`, `SignalDone`, `download_and_install` L121-281, L393-474)
  - `crates/core/src/datapack/install.rs` (`InstallCancellation`, `extract_and_install`, `begin_commit`, swap and rollback)
  - `crates/platform/src/progress.rs` (`run_progress`, `pump`, cancel button and close handling, 200 ms timer)
  - `crates/platform/src/process.rs` (`wait_process_exit` L31-50) and `crates/platform/src/instance.rs` (`single_instance` L27-38)
- **Spec:** `.agents/skills/startup-datapack/spec/StartupDatapack.tla`
- **Config:** `.agents/skills/startup-datapack/spec/StartupDatapack.cfg`
- **View:** `.agents/skills/startup-datapack/spec/view.mjs`

Advance the coverage baseline after confirming that the model describes the covered files at the new commit.

## How to Run

Read every TLC result and render the state diagram with the pstack `/statechart` skill on `.agents/skills/startup-datapack/spec/StartupDatapack.tla` using the companion view `.agents/skills/startup-datapack/spec/view.mjs`, writing output to a fresh scratch directory outside the repository.

Direct TLC check (reproducible toolchain: `tla2tools.jar` TLC2 v2.19, Temurin Java 25; pass `-metadir <scratch-dir>` to keep TLC metadata out of the working tree):

```powershell
java -cp "$env:TLA2TOOLS" tlc2.TLC -workers 1 -fp 0 -config .agents/skills/startup-datapack/spec/StartupDatapack.cfg .agents/skills/startup-datapack/spec/StartupDatapack.tla
```

## Cancel and commit

- Cancellation stays available during download, extraction, and validation. Just before the first disk rename, the worker atomically claims the commit state. A cancellation that wins first prevents the swap.
- Once commit starts, button clicks and window-close requests cannot claim cancellation. The progress window disables the Cancel button on its next refresh. The atomic check also covers clicks queued before that refresh and the interval between a successful swap and progress-window cleanup.
- TLC passes all configured invariants with `AllowLateCancel = FALSE`. Set `AllowLateCancel = TRUE` in a scratch config to reproduce the `NoSuccessAfterCancelOrFailure` violation. Manual Win32 click timing at the swap boundary [미검증].

## Bounds and Exclusions

- **Verified:** All interleavings of cold/settings-restart/switch-restart handoff, parent wait exit/timeout/error, single-instance lock acquired/busy/error, all 6 initial managed `(live, prev)` disk states (`missing`/`valid`/`damaged` x `missing`/`valid`), `has_user_pack` backup restore, `checks_pack_update` skip, concurrent `download_and_install` worker + Win32 progress window `cancel`/`done`, atomic swap/displace/rollback (including `had_previous` -> `staging.keep()`), single download budget across `ensure` and `repair`, and GPUI startup publish vs `startup_error`.
- **Not covered:** Unmanaged packs (bundled beside exe or `[paths] datapack_dir`), Windows PID reuse during `OpenProcess`, ZIP-slip/SHA-256 validation internals, `restore_loadable_backup`'s own double-rename `trash.keep()` branch, OS filesystem rename atomicity, and post-launch coordinator lifecycle.
- **Diagram:** `spec/view.mjs` folds internal states and hides secondary exit shortcuts. TLC explores the underlying transitions.

## Interpreting Failures & Updating

- If a covered file changed since the sync commit, first check whether product code changed behavior or the spec drifted. Replay any TLC counterexample step by step against the real Rust code (`restart.rs`, `app/mod.rs`, `startup.rs`, `datapack_update.rs`, `install.rs`, `progress.rs`).
- Preserve the accepted-cancellation invariant when changing the swap boundary. Recheck the normal and late-cancel configurations after changing the Rust code or model.
- Use `/maintain-formal-verification-skill` for routine resyncs after commits touching covered files.
