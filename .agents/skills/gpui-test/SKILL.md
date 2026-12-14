---
name: gpui-test
description: "Write, debug, or reproduce Exile-GPUI tests of GPUI code: #[gpui::test] arguments, TestAppContext/VisualTestContext, scheduler seeds, SEED/ITERATIONS reproduction, Parking forbidden failures, pending task traces, and leak checks. Adapted to the zed rev pinned in the workspace Cargo.toml."
---

# GPUI Test Debugging

Adapted from `zed-industries/gpui` `.agents/skills/gpui-test` (b0c463b) and checked against the zed rev pinned in the root `Cargo.toml` (`05c93905…`, `crates/gpui`, `crates/gpui_macros`, `crates/scheduler`). When the pin moves, re-check the macro arguments, environment variables, and leak-detection notes below.

Use this skill for `#[gpui::test]`, `TestAppContext` or `VisualTestContext` tests, GPUI seeds or iterations, deterministic scheduler failures, `Parking forbidden`, or a flaky GPUI test.

## Setup in this repository

- Only `exile-app` may depend on GPUI. `tests/logic/invariants.rs` (`crate_dependency_boundaries`) fails if `exile-core`, `exile-platform`, or `datapack-build` gains `gpui` or `gpui_platform`.
- `crates/app/Cargo.toml` already enables `test-support` on the `gpui` **dev-dependency**, from the same workspace pin as the regular dependency. Keep `test-support` out of `[dependencies]`.
- `#[gpui::test]` and `TestAppContext` run on GPUI's test platform and need no `gpui_platform`. The `gpui_platform` `test-support` dev-dependency serves `tests/ui_shots.rs`, which is not a `#[gpui::test]` suite: on Windows it opens real hidden windows through `gpui_platform::application()` (`tools/ui-shots.ps1`); on Linux it drives `gpui::HeadlessAppContext` with the wgpu headless renderer and needs only a Vulkan driver such as lavapipe and a CJK font (`tools/ui-shots.sh`, CI workflow `ui-shots.yml`). Off Windows, `exile-platform` compiles a no-op stand-in (`crates/platform/src/unsupported.rs`) so the UI builds; the app itself still runs only on Windows.
- All Zed crates share one rev (`gpui_pinned_rev_matches_lockfile`). Do not bump the pin to get a test API.

### Where tests live

| Target | Contents |
| --- | --- |
| `cargo test -p exile-app --test ui` | `tests/ui/*.rs` view tests (`mod` list in `tests/ui/main.rs`) |
| `cargo test -p exile-app --test logic` | `tests/logic/*.rs`, including the invariants |
| `cargo test -p exile-app --test paste` | `tests/paste.rs` |
| `cargo test -p exile-app --lib` | `#[cfg(test)]` modules in `src/` (for example `ui/text_input.rs`, `ui/menu_widget.rs`, `ui/gem_cut.rs`, `ui/lab.rs`, `ui/map_tracker/tests.rs`) |

CI runs `cargo test --workspace` (which includes `exile-app`) on `windows-2025`. Run tests on Windows.

## Two styles in this repo

Most existing tests are a plain `#[test]` that builds `TestAppContext::single()`:

```rust
#[test]
fn some_view_test() {
    let mut app = TestAppContext::single();
    let (view, cx) = app.add_window_view(|_, _| MyView::new());
    cx.run_until_parked();
}
```

`single()` always uses seed `0`. `SEED` and `ITERATIONS` do not affect it, and there is no automatic teardown: the test does not run `run_until_parked()` with parking forbidden at the end, so pending work is not reported.

`#[gpui::test]` (for example `tests/ui/icon_cell.rs`) builds the context through the seeded runner, honours `SEED`/`ITERATIONS`, and at teardown runs `run_until_parked()`, forbids parking, quits, and runs again. To sweep seeds or catch leftover tasks in an existing `single()` test, convert it to `#[gpui::test]` with a `cx: &mut TestAppContext` argument first.

## What `#[gpui::test]` does

It expands to a normal `#[test]`, so `cargo test` and `cargo nextest` run it. It wraps the body in GPUI's deterministic test dispatcher and can run it several times with different seeds. The seed controls task interleavings and any injected `StdRng`. Sync and async test functions are both supported.

### Supported function arguments

Arguments are recognized by type name:

| Test kind | Supported arguments |
| --- | --- |
| Sync | `&mut TestAppContext`, `&TestAppContext`, `&mut App`, `&App`, `StdRng` |
| Async | `&mut TestAppContext`, `&TestAppContext`, `StdRng`, `BackgroundExecutor` |

`StdRng` expands to `rand::SeedableRng::seed_from_u64(seed)`, so the test crate needs `rand` as a dev-dependency. `exile-app` does not have one yet; add it, matching the version GPUI uses in `Cargo.lock`, only when a test needs it.

### Attribute arguments

- No arguments: runs once with seed `0`, unless `SEED` is set.
- `seed = N`: runs seed `N` instead of `0`.
- `seeds(a, b, ...)`: runs those seeds instead of `0`.
- `iterations = N`: runs seeds `0..N`. With explicit seeds and `N > 1`, it runs `0..N` and then the explicit seeds; with `N = 1` (the default), only the explicit seeds run.
- `retries = N`: retries a failing seed up to `N` times before surfacing the failure.
- `on_failure = "path::to::function"`: called after the final failure, before the panic resumes.
- `SEED` set: runs `SEED..SEED+iterations` and ignores explicit seeds.
- `failing seed: N` is printed only when more than one seed runs.

## Environment variables

Commands use PowerShell. Clear a variable afterwards with `Remove-Item Env:NAME`, or run it in a child shell.

### GPUI test runner and scheduler

- `SEED=<u64>`: chooses the seed. Use it to reproduce `failing seed: N`. Also seeds `StdRng` arguments and, for `#[gpui::property_test]`, proptest case generation.
- `ITERATIONS=<n>`: overrides `iterations = ...` at runtime.
- `PENDING_TRACES=1` (or `true`): prints pending task traces when the scheduler panics with `Parking forbidden`. Without it, the panic says to re-run with this variable.
- `GPUI_RUN_UNTIL_PARKED_LOG=1`: logs when `allow_parking()` is enabled.
- `DEBUG_SCHEDULER=1`: prints clock/timer debugging from `scheduler::TestScheduler`.

### General Rust test debugging

- `RUST_BACKTRACE=1` or `full`.
- `RUST_LOG=<filter>` when the test initializes logging.

Prefer environment variables over editing the test while narrowing a reproduction.

## Reproducing a test

Before building, follow `AGENTS.md`: stop only an `exile-gpui.exe` running from inside `target/`, never one installed elsewhere (for example `%LOCALAPPDATA%\Exile-GPUI`), do not bypass a locked binary with a separate `CARGO_TARGET_DIR`, and check free space on Z: before a full build.

1. Find the target and test name, then run the narrowest filter. Skip to 2 if a failing seed is known.

   ```powershell
   cargo test -q -p exile-app --test ui <test_name> -- --nocapture
   ```

2. Re-run a known seed.

   ```powershell
   $env:SEED=<seed>; cargo test -q -p exile-app --test ui <test_name> -- --nocapture
   ```

3. Sweep seeds when the failure is flaky and no seed is known. The test must be `#[gpui::test]`.

   ```powershell
   $env:ITERATIONS=100; cargo test -q -p exile-app --test ui <test_name> -- --nocapture
   ```

   When it prints `failing seed: <seed>`, switch to `SEED=<seed>`.

4. On `Parking forbidden`, re-run with pending traces, with the seed if known.

   ```powershell
   $env:SEED=<seed>; $env:PENDING_TRACES=1; cargo test -q -p exile-app --test ui <test_name> -- --nocapture
   ```

   Look for a task that was spawned but not awaited, detached, completed, or deliberately allowed to park.

5. For timing, use GPUI timers so the scheduler can see and advance them:

   ```rust
   cx.background_executor().timer(duration).await;
   cx.executor().advance_clock(duration); // or VisualTestContext::advance_clock
   ```

   Avoid `std::thread::sleep`, `async_io::Timer`, or any wall-clock timer in code a test drives with `run_until_parked()`.

6. Minimize: keep the failing `SEED`, drop `ITERATIONS` once a seed is known, remove unrelated setup only after the same seed still fails, keep scheduler-sensitive awaits/yields, and log or assert the generated scenario if `StdRng` drives it.

7. Validate the fix: run the fixed seed, then a modest sweep such as `ITERATIONS=20` if the failure was scheduler-sensitive, then the whole target (`--test ui`, `--test logic`, or `--lib`) if shared behaviour changed. Report any step you did not run as `[미검증]`.

## Common diagnoses

### Seed-dependent assertion failure

A scheduler interleaving or `StdRng` data. Fix `SEED`, reproduce, and find which task or scenario differs.

### `Parking forbidden`

A foreground or background task is still pending when the scheduler expected progress or the end of the test. Look for:

- a task that should be awaited but was dropped, or should be detached with error logging;
- a timer or receiver waiting forever;
- a missing `cx.run_until_parked()` after triggering async work;
- a missing `advance_clock(...)` for debounced work;
- non-GPUI timers or executors.

Re-run with `PENDING_TRACES=1` before changing code.

### Non-determinism or wrong thread

Work escaped GPUI's executors: direct thread spawns, another async runtime, or a platform worker. Code that calls Win32 through `exile-platform` is not driven by the test scheduler; keep it out of the path under test.

### Passes alone, fails in a sweep

Use the failing seed. Do not assume test order. Check globals (`Theme`, `IconSet`, settings) set with `cx.set_global`, leaked entities or tasks, and state that test setup does not reset.

## Writing tests

- When fixing a bug, write the regression test first and confirm it fails, then fix and confirm it passes. Drive the real event sequence (`simulate_keystrokes`, `simulate_click`, `debug_bounds`) instead of calling the fixed function directly.
- Prefer `#[gpui::test]` for new tests that need fake time, scheduler interleavings, or teardown checks. `TestAppContext::single()` is fine for a single synchronous render check, as in the existing UI tests.
- Add `iterations = N` only when the test deliberately checks interleavings.
- Use `StdRng` when randomized data should follow the scheduler seed (needs `rand`, see above).
- If code must behave differently under test, branch on `cx.is_test()` at runtime rather than a cargo feature. Per `AGENTS.md`, do not add a single-implementation trait, wrapper, or large OS mock just for a test.
- Leak checks: `cx.leak_detector_snapshot()` with `assert_no_new_leaks(&snapshot)`, or `WeakEntity::assert_released()`. `test-support` does not compile leak detection in: without it the snapshot pair checks nothing, and `assert_released` only checks that no strong handle remains, without listing handles. Turn it on by building with `$env:GPUI_LEAK_DETECTION=1` or by enabling gpui's `leak-detection` feature on the dev-dependency. Changing either rebuilds gpui. Add `LEAK_BACKTRACE=1` to see where each leaked handle was created.
- Do not add or raise `retries` to make a test pass unless the owner asks, or the test already documents why tolerance is intended.
- Use synthetic fixtures only. Never copy real game logs, character names, accounts, or chat into tests (`AGENTS.md`).
