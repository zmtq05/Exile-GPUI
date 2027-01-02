#![cfg_attr(
    not(test),
    warn(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable,
        clippy::exit,
    )
)]
#![cfg_attr(
    not(windows),
    allow(
        dead_code,
        unused_imports,
        reason = "앱 실행부가 Windows 전용이라 비-Windows 빌드에서 공용 항목이 미사용으로 보임"
    )
)]

#[cfg(windows)]
pub mod app;
pub mod app_update;
pub mod calibration_store;
pub mod capture_worker;
#[cfg(windows)]
pub mod cli;
mod copy;
mod datapack_update;
pub mod diag_export;
pub mod dirs;
pub mod download;
mod http_body;
pub mod logging;
pub mod omni;
pub mod overlay;
mod pack_loader;
pub mod paste;
pub mod pobbin;
mod poe_ninja;
pub mod presets;
pub mod restart;
pub mod save_queue;
pub mod session;
pub mod slots;
pub mod startup_messages;
#[cfg(windows)]
mod tray;
mod tree_cache;
pub mod ui;
pub mod watch;
mod window_mover;

pub mod rune_ninja;
pub mod stash_ninja;
