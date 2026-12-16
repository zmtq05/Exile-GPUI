// Windows 밖에서는 앱 실행 쪽이 빠져 그쪽에서만 쓰는 항목이 남는다.
#![cfg_attr(not(windows), allow(dead_code, unused_imports))]

// 앱 실행(게임 연결, 트레이, 명령줄)은 Windows 전용이다. 나머지 UI는 Windows 밖에서도
// 빌드되어 게임 없이 렌더링할 수 있다(`tools/ui-shots.sh`).
#[cfg(windows)]
pub mod app;
pub mod calibration_store;
pub mod capture_worker;
#[cfg(windows)]
pub mod cli;
mod copy;
mod datapack_update;
#[cfg(windows)]
mod dev_reload;
pub mod dirs;
pub mod logging;
pub mod omni;
pub mod overlay;
pub mod paste;
pub mod pobbin;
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
