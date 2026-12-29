use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use exile_core::state::safety::{SafetyCounts, SafetyHistory};
use exile_core::state::{Loaded, to_json_bytes};
use exile_platform::{hook::HookStats, window};

use crate::{
    logging::BUILD_COMMIT,
    paste::PasteWorker,
    save_queue::{SaveDone, SaveQueue, SaveTarget},
};

/// 사람이 기다리는 파일이 아니어서, 계속 실패해도 로그를 채우지 않을 만큼 띄운다.
const RETRY_DELAY: Duration = Duration::from_secs(60);

/// 저장하기 전에 앱이 비정상 종료하면 그동안 센 것은 사라진다. 누계를 보는 파일이라 받아들인다.
pub(super) struct Safety {
    pub path: PathBuf,
    history: Loaded<SafetyHistory>,
    hook: Arc<HookStats>,
    pub save_at: Option<Instant>,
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
            save_at: None,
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
    pub fn save_when_idle(
        &mut self,
        now: Instant,
        worker: &PasteWorker,
        queue: Option<&SaveQueue>,
    ) {
        if self.save_at.is_some_and(|at| now >= at) && !worker.has_pending() {
            self.save_at = None;
            self.add(worker.take_counts());
            self.save(queue);
        }
    }

    pub fn finish_save(&mut self, done: &SaveDone, now: Instant) {
        if let Err(error) = &done.result {
            log::warn!("safety.json: {error}");
            self.save_at = Some(now + RETRY_DELAY);
        }
    }

    pub fn save(&mut self, queue: Option<&SaveQueue>) {
        self.add(self.hook.take_counts());
        self.add(window::take_counts());
        if self.history.writable
            && let Some(queue) = queue
        {
            queue.write(
                SaveTarget::Safety,
                self.path.clone(),
                to_json_bytes(&self.history.value),
            );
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
            let now = Instant::now();
            safety.save_at = Some(now);
            safety.save_when_idle(now, &worker, Some(&queue));
            release.send(()).unwrap();
            while worker.has_pending() {
                std::thread::yield_now();
            }
            safety.save_when_idle(now, &worker, Some(&queue));
            safety.save_when_idle(now, &worker, Some(&queue));
            queue.shutdown();

            let mut saved = load_or_default::<SafetyHistory>(&path).value;
            assert_eq!(saved.current(BUILD_COMMIT).sends, session);
        }
    }

    #[test]
    fn a_failed_save_is_tried_again_while_the_app_keeps_running() {
        let dir = tempfile::tempdir().unwrap();
        // 같은 이름의 폴더가 있으면 파일로 바꿀 수 없다.
        let path = dir.path().join(exile_core::state::safety::FILE);
        let mut safety = Safety::new(path.clone(), load_or_default(&path));
        std::fs::create_dir(&path).unwrap();
        let (worker, _outcomes) = PasteWorker::start(
            ChannelChatBackend {
                gates: Default::default(),
            },
            0,
        );
        let (done, done_rx) = async_channel::unbounded();
        let queue = SaveQueue::start(done);
        let now = Instant::now();
        safety.add(SafetyCounts {
            sends: 4,
            ..Default::default()
        });
        safety.save_at = Some(now);
        safety.save_when_idle(now, &worker, Some(&queue));
        let failed = done_rx.recv_blocking().unwrap();
        assert_eq!(failed.target, SaveTarget::Safety);
        assert!(failed.result.is_err());
        safety.finish_save(&failed, now);
        assert_eq!(safety.save_at, Some(now + RETRY_DELAY));

        std::fs::remove_dir(&path).unwrap();
        safety.save_when_idle(now + RETRY_DELAY, &worker, Some(&queue));
        // 저장 큐는 끝날 때도 다시 쓰므로, 끝내기 전에 결과를 받는다.
        let saved = done_rx.recv_blocking().unwrap();
        assert!(saved.result.is_ok());
        safety.finish_save(&saved, now);
        assert_eq!(safety.save_at, None);
        let mut saved = load_or_default::<SafetyHistory>(&path).value;
        assert_eq!(saved.current(BUILD_COMMIT).sends, 4);
    }
}
