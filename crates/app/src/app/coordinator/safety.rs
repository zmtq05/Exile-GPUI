use std::path::PathBuf;
use std::sync::Arc;

use exile_core::state::safety::{SafetyCounts, SafetyHistory};
use exile_core::state::{Loaded, to_json_bytes};
use exile_platform::{hook::HookStats, window};

use crate::{logging::BUILD_COMMIT, paste::PasteWorker, save_queue::SaveQueue};

/// 저장하기 전에 앱이 비정상 종료하면 그동안 센 것은 사라진다. 누계를 보는 파일이라 받아들인다.
pub(super) struct Safety {
    pub path: PathBuf,
    history: Loaded<SafetyHistory>,
    hook: Arc<HookStats>,
    pub save_due: bool,
}

impl Safety {
    pub fn new(path: PathBuf, history: Loaded<SafetyHistory>) -> Self {
        for notice in &history.notices {
            log::warn!("safety.json: {}", notice.message);
        }
        Self {
            path,
            history,
            hook: Arc::default(),
            save_due: false,
        }
    }

    pub fn add(&mut self, counts: SafetyCounts) {
        self.history.value.current(BUILD_COMMIT).add(counts);
    }

    pub fn watch(&mut self, hook: Arc<HookStats>) {
        self.add(self.hook.take_counts());
        self.hook = hook;
    }

    /// 게임이 꺼진 뒤에도 붙여넣기 작업자는 클립보드를 되돌리는 중일 수 있다. 그 결과까지 세고 저장한다.
    pub fn save_when_idle(&mut self, worker: &PasteWorker, queue: Option<&SaveQueue>) {
        if self.save_due && !worker.has_pending() {
            self.save_due = false;
            self.add(worker.take_counts());
            self.save(queue);
        }
    }

    pub fn save(&mut self, queue: Option<&SaveQueue>) {
        self.add(self.hook.take_counts());
        self.add(window::take_counts());
        if self.history.writable
            && let Some(queue) = queue
        {
            queue.request(self.path.clone(), to_json_bytes(&self.history.value));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use exile_core::state::load_or_default;

    use super::*;
    use crate::paste::tests::ChannelChatBackend;

    #[test]
    fn a_closed_game_is_saved_once_the_paste_worker_finishes_and_sessions_add_up() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(exile_core::state::safety::FILE);
        for session in [1, 2] {
            let (entered_tx, entered) = mpsc::channel();
            let (release, release_rx) = mpsc::channel();
            let gates = [(entered_tx, release_rx)].into();
            let (worker, _outcomes) = PasteWorker::start(ChannelChatBackend { gates }, 0);
            worker.set_target(Some(1));
            let (done, _done_rx) = async_channel::unbounded();
            let queue = SaveQueue::start(done);
            let mut safety = Safety::new(path.clone(), load_or_default(&path));

            worker.submit_chat("/hideout".into());
            entered.recv().unwrap();
            safety.save_due = true;
            safety.save_when_idle(&worker, Some(&queue));
            release.send(()).unwrap();
            while worker.has_pending() {
                std::thread::yield_now();
            }
            safety.save_when_idle(&worker, Some(&queue));
            safety.save_when_idle(&worker, Some(&queue));
            queue.shutdown();

            let mut saved = load_or_default::<SafetyHistory>(&path).value;
            assert_eq!(saved.current(BUILD_COMMIT).sends, session);
        }
    }
}
