---
name: gpui-test
description: "Pinned GPUI tests: #[gpui::test], TestAppContext, VisualTestContext, SEED/ITERATIONS, Parking forbidden, pending traces and leak checks."
---

# GPUI tests

Adapted from `zed-industries/gpui` at `b0c463b`. Use the `gpui` revision in the root `Cargo.toml`. When it changes, recheck `crates/gpui/src/{test.rs,seeds.rs,app/test_context.rs,app/entity_map.rs}`, `crates/gpui/build.rs`, `crates/gpui_macros/src/test.rs` and `crates/gpui_scheduler/src/test_scheduler.rs` in that checkout. Don't change the pin to get a test API (`gpui_pinned_rev_matches_lockfile`).

## Choose a test

- `TestAppContext::single()` uses `SEED` or 0 and ignores `ITERATIONS`. Use `TestAppContext::builder().with_seed(n).build()` for a fixed seed. `let (view, mut cx) = app.add_window_view(...);` returns an owned `VisualTestContext`. `cx.run_until_parked()` drains ready tasks without advancing time or drawing a frame. Use `cx.run_until_parked_with_frame()` to deliver one scheduled display tick too.
- Use `#[gpui::test]` for seed sweeps or teardown checks. Replace `single()` with a `cx: &mut TestAppContext` argument. The macro emits a normal `#[test]` for cargo or nextest. After the test returns, it drains work, forbids parking, quits and drains again. `TestRuntime::finish()` cancels pending tasks and checks for nondeterminism. Dropping a standalone runtime cancels tasks without that check.
- Both sync and async accept `&mut TestAppContext`, `&TestAppContext` and `StdRng`. Only sync accepts `&mut App` or `&App`; only async accepts `BackgroundExecutor`. `StdRng` uses the scheduler seed; add a `rand` dev-dependency matching GPUI's lockfile version only if needed.

## Seeds and failures

`iterations = N` defaults to 1. `ITERATIONS` overrides N. The runner chooses seeds in this order:

1. If `SEED` is set, run N consecutive seeds from `SEED`, ignoring explicit seeds. It also seeds property-test case generation.
2. Otherwise, run `0..N` (exclusive end) if N > 1 or no explicit seeds were given. Then run `seed = n` or `seeds(a, b, ...)` in order.

Only multi-seed runs print `failing seed: N`. `retries = N` retries a failing seed before `on_failure = "path::to::function"` runs and the panic resumes. Don't add or raise retries without an owner request or documented tolerance. Use iterations only to test interleavings.

## Reproduce on Windows

Use a fresh PowerShell for each case or clear overrides with `Remove-Item Env:SEED, Env:ITERATIONS, Env:PENDING_TRACES -ErrorAction SilentlyContinue`. Set only the variables needed, then run the narrowest test:

```powershell
$env:SEED='<seed>'; $env:ITERATIONS=1
cargo test -q -p exile-app --test ui '<test_name>' -- --nocapture
```

- Unknown flaky seed: unset `SEED`, set `$env:ITERATIONS=100`, then isolate the failing seed. Keep scheduler-sensitive awaits and record any randomized scenario as you minimize it.
- `Parking forbidden`: set `$env:PENDING_TRACES=1` (or `true`). Check dropped tasks, missing awaits or detaches, waiting receivers and timers. Drain async work with `cx.run_until_parked()`. Use `cx.background_executor().timer(duration).await` and `cx.advance_clock(duration)`, not wall-clock sleeps or external timers.
- Wrong thread or nondeterminism: keep threads, other runtimes and Win32 workers outside the scheduler path. For sweep-only failures check globals (`Theme`, `IconSet`, settings), leaked entities and state left by earlier tests.
- Diagnostics: `GPUI_RUN_UNTIL_PARKED_LOG=1` logs parking, `DEBUG_SCHEDULER=1` logs clock and timers. Use `RUST_BACKTRACE=1` or `full`, and `RUST_LOG` if logging is initialized.
- Leaks: build with `$env:GPUI_LEAK_DETECTION=1` or GPUI's `leak-detection` feature. Without it `App::leak_detector_snapshot()` and `App::assert_no_new_leaks(&snapshot)` check nothing and `WeakEntity::assert_released()` only checks strong references. With detection enabled, `LEAK_BACKTRACE=1` traces handle creation.

## Regression checks

Reproduce the failure before fixing it. Drive real events (`simulate_keystrokes`, `simulate_click`, `debug_bounds`) with synthetic fixtures, never real logs, accounts, characters or chat. Prefer `cx.is_test()` to a cargo feature, one-off trait or OS mock. Recheck the seed, then sweep 20 iterations for scheduler changes. Run the affected target for shared behavior and mark skipped checks `[미검증]`.

For `cargo test -p exile-app`, use `--test ui` for views (`tests/ui/main.rs`), `--test invariants` for source and dependency rules, `--test logic` for non-UI modules, `--test paste` for paste or `--lib` for inline tests. CI runs the workspace on `windows-2025`. Before a full build check disk space. For locked outputs stop only `target/` copies of `exile-gpui.exe`, never installed copies. Don't switch `CARGO_TARGET_DIR`.

Only `exile-app` may depend on GPUI for regular or build dependencies (`crate_dependency_boundaries`). Keep GPUI `test-support` on the dev-dependency. These tests don't need `gpui_platform`; its dev support serves `tests/ui_shots.rs` (real hidden windows on Windows, headless wgpu with Vulkan and a CJK font on Linux). `exile-platform` uses `unsupported.rs` off Windows; the app runs only on Windows.
