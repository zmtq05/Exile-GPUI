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
- **Promise 5 (`NoSuccessAfterCancelOrFailure`):** Clicking Cancel or closing the progress window before `fs::rename(&staged, &live)` commits never ends in an installed-success outcome.
  - *Harm if broken:* A user who cancels a first install or update before commit still gets the pack installed and the app launched with an installed-success notice instead of cancelling cleanly.

## Coverage Record

- **Sync commit:** `0689b05`
- **Covered files:**
  - `crates/app/src/restart.rs` (`RestartRequest`, `RESTART_ENV`, `take_from_env`, `may_check_single_instance`)
  - `crates/app/src/app/mod.rs` (`run` L580-726: restart wait, `single_instance`, `managed`, `downloaded`, `startup_error`)
  - `crates/app/src/app/startup.rs` (`checks_pack_update`, `manages_pack`, `load_managed_pack` L298-364)
  - `crates/app/src/datapack_update.rs` (`Ensured`, `ensure`, `has_user_pack`, `repair`, `RepairOutcome`, `restore_loadable_backup`, `SignalDone`, `download_and_install` L121-281, L393-474)
  - `crates/core/src/datapack/install.rs` (`extract_and_install`, `check_cancel`, `had_live`, `had_previous`, `displaced`, rollback & `staging.keep` L69-136)
  - `crates/platform/src/progress.rs` (`run_progress`, `pump`, `WM_TIMER` 200ms poll, `cancel`/`done` L27-218)
  - `crates/platform/src/process.rs` (`wait_process_exit` L31-50) and `crates/platform/src/instance.rs` (`single_instance` L27-38)
- **Spec:** `.agents/skills/startup-datapack/spec/StartupDatapack.tla`
- **Config:** `.agents/skills/startup-datapack/spec/StartupDatapack.cfg`
- **View:** `.agents/skills/startup-datapack/spec/view.mjs`

Move the sync commit forward only after confirming that `StartupDatapack.tla` still describes the covered files at the new commit.

## How to Run

Read every TLC result and render the state diagram with the pstack `/statechart` skill on `.agents/skills/startup-datapack/spec/StartupDatapack.tla` using the companion view `.agents/skills/startup-datapack/spec/view.mjs`, writing output to a fresh scratch directory outside the repository.

Direct TLC check (reproducible toolchain: `tla2tools.jar` TLC2 v2.19, Temurin Java 25; pass `-metadir <scratch-dir>` to keep TLC metadata out of the working tree):

```powershell
java -cp "$env:TLA2TOOLS" tlc2.TLC -workers 1 -fp 0 -config .agents/skills/startup-datapack/spec/StartupDatapack.cfg .agents/skills/startup-datapack/spec/StartupDatapack.tla
```

## Status at Sync Commit (`0689b05`)

- **Holding invariants (verified across all 451 distinct reachable states / 736 transitions):**
  - `TypeOK`, `LockOnlyAfterParentExit`, `LiveRestoredOnFailedSwap`, `AtMostOneDownloadAttempt`, `NoSuccessAfterFailure`, `NoDeadlock` all **pass**.
- **Real finding — `NoSuccessAfterCancelOrFailure` breaks (shortest counterexample: 8 steps):**
  1. Cold start acquires `Local\Exile-GPUI` with no existing pack (`live = missing`, `prev = missing`).
  2. `ensure` enters `download_and_install`, opening the Win32 progress window (`progress::pump`, `done = false`) and spawning `datapack-install`.
  3. Worker finishes `download_zip` and enters `extract_and_install`.
  4. Worker passes the final `check_cancel(cancel)?` at `crates/core/src/datapack/install.rs:97` while `cancel == false`.
  5. **Race before commit:** While the worker is running `directory_exists` (L101-102) and—when `had_live` is true—`fs::rename(&live, &displaced)` (L110), `done` is still `false` and the progress window stays clickable. The user clicks Cancel or closes the window (`crates/platform/src/progress.rs:182, 206`), setting `cancel = true` and breaking out of `pump`. `download_and_install` calls `abort.abort()` (`datapack_update.rs:468`), which is a no-op because `download_zip` already completed, and blocks on `worker.join()`.
  6. Worker does not re-check `cancel` after L97, executes `fs::rename(&staged, &live)` (`install.rs:115`), removes `.prev` (L126), drops `SignalDone` (`done = true`), and returns `Ok(())`.
  7. `download_and_install` returns `worker.join()` (`Ok(())`) without checking `cancel`, so `ensure` (`datapack_update.rs:163-167`) reports installed-success (`"데이터 팩을 패치 ...로 갱신했습니다"`) and launches the app instead of cancelling startup.
- **Additional post-commit cancel overlap (documented behavior):**
  - Even after `fs::rename(&staged, &live)` commits at `install.rs:115`, `done` stays `false` during `remove_dir_all(&previous)` (L126), and once `SignalDone::drop` stores `done = true` (`datapack_update.rs:398`), `progress::pump` (`progress.rs:171-208`) waits up to 200ms for the next `WM_TIMER` to re-check `!done.load()`. A Cancel click delivered by `GetMessageW` during that window still sets `cancel = true` while `download_and_install` returns `Ok(())`.

## Bounds and Exclusions

- **Verified:** All interleavings of cold/settings-restart/switch-restart handoff, parent wait exit/timeout/error, single-instance lock acquired/busy/error, all 6 initial managed `(live, prev)` disk states (`missing`/`valid`/`damaged` x `missing`/`valid`), `has_user_pack` backup restore, `checks_pack_update` skip, concurrent `download_and_install` worker + Win32 progress window `cancel`/`done`, atomic swap/displace/rollback (including `had_previous` -> `staging.keep()`), single download budget across `ensure` and `repair`, and GPUI startup publish vs `startup_error`.
- **Not covered:** Unmanaged packs (bundled beside exe or `[paths] datapack_dir`), Windows PID reuse during `OpenProcess`, ZIP-slip/SHA-256 validation internals, `restore_loadable_backup`'s own double-rename `trash.keep()` branch, OS filesystem rename atomicity, and post-launch coordinator lifecycle.
- **Steps hidden in `spec/view.mjs` (to keep the chart at 12 states / 19 arrows):** Secondary error/exit shortcuts from `부모 종료 대기`, `데이터 팩 확인`, `팩 로드 및 복구`, and `정상 실행` to `시작 종료`, swap-failure fallback from `취소 후 교체 계속 진행` to `설치 중단`, and the direct `폴더 교체 진행` -> `정상 실행` repair shortcut (82 model transitions hidden; all remain checked by TLC).

## Interpreting Failures & Updating

- If a covered file changed since the sync commit, first check whether product code changed behavior or the spec drifted. Replay any TLC counterexample step by step against the real Rust code (`restart.rs`, `app/mod.rs`, `startup.rs`, `datapack_update.rs`, `install.rs`, `progress.rs`).
- Never weaken an invariant to make TLC pass. If the cancel-vs-commit race is later fixed in Rust (for example, by closing/disabling cancel before the rename boundary or rolling back when `cancel` wins before commit), update `StartupDatapack.tla` to match the real code, re-verify with `/statechart`, and advance the sync commit.
- Use `/maintain-formal-verification-skill` for routine resyncs after commits touching covered files.
