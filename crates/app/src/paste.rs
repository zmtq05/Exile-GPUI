//! 상주 작업자 하나가 요청을 제출 순서대로 끝까지 처리한다.
//!
//! 전경 상실은 세대와 진행 중인 요청의 취소 플래그를 함께 바꾼다.
//! 이미 게시한 텍스트는 취소되어도 마지막 송신 뒤 120ms를 기다려 조건부 복원한다.
//! 게시 후 쓰기 마무리가 실패해도 송신만 건너뛰고 대기와 조건부 복원을 수행한다.
//! 텍스트 게시 전 실패는 platform이 같은 열기 구간에서 저장 내용을 되돌린 뒤 실패로 알린다.
//! 개인정보 판정과 원문 일치 비교는 platform에 맡기며 로그에는 label과 결과 종류만 남긴다.

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicU64, Ordering},
    mpsc,
};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use exile_core::search_strings::{Cursor, Entry, TooLong};
use exile_platform::{
    clipboard,
    send::{self, Step},
};

pub struct PasteRequest {
    pub id: u64,
    pub text: String,
    pub label: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum PasteOutcome {
    Done { id: u64, restored: bool },
    ModifiersHeld { id: u64 },
    Cancelled { id: u64 },
    Failed { id: u64, error: String },
}

/// 클립보드 게시 후 실패도 복원 경로로 보낼 수 있도록 게시 여부를 보존한다.
#[derive(Debug, PartialEq, Eq)]
pub struct SetTextError {
    pub error: String,
    pub published: bool,
}

pub trait PasteBackend: Send + 'static {
    type Saved: Send;
    fn wait_modifiers_released(&mut self, timeout_ms: u32) -> bool;
    fn save(&mut self) -> Result<Self::Saved, String>;
    /// 비운 뒤 게시가 실패하면 닫기 전에 `saved`를 되돌린다.
    fn set_text(&mut self, saved: &Self::Saved, text: &str) -> Result<(), SetTextError>;
    fn send(&mut self, steps: &[Step], cancel: &AtomicBool) -> bool;
    fn sleep_ms(&mut self, ms: u32);
    fn restore_if_unchanged(&mut self, saved: &Self::Saved, ours: &str) -> Result<bool, String>;
}

pub struct Win32Backend;

impl PasteBackend for Win32Backend {
    type Saved = clipboard::Saved;

    fn wait_modifiers_released(&mut self, timeout_ms: u32) -> bool {
        let _timer = clipboard::FineTimer::begin();
        send::wait_modifiers_released(timeout_ms)
    }

    fn save(&mut self) -> Result<Self::Saved, String> {
        clipboard::Saved::capture().map_err(|error| error.to_string())
    }

    fn set_text(&mut self, saved: &Self::Saved, text: &str) -> Result<(), SetTextError> {
        clipboard::set_private_text(saved, text).map_err(|error| SetTextError {
            published: error.text_was_published(),
            error: error.to_string(),
        })
    }

    fn send(&mut self, steps: &[Step], cancel: &AtomicBool) -> bool {
        let _timer = clipboard::FineTimer::begin();
        send::run(steps, cancel)
    }

    fn sleep_ms(&mut self, ms: u32) {
        let _timer = clipboard::FineTimer::begin();
        thread::sleep(Duration::from_millis(u64::from(ms)));
    }

    fn restore_if_unchanged(&mut self, saved: &Self::Saved, ours: &str) -> Result<bool, String> {
        clipboard::restore_if_unchanged(saved, ours)
            .map(|result| result == clipboard::Restore::Restored)
            .map_err(|error| error.to_string())
    }
}

struct State {
    foreground: bool,
    active: Option<Arc<AtomicBool>>,
}

struct Shared {
    generation: AtomicU64,
    state: Mutex<State>,
}

struct Queued {
    request: PasteRequest,
    generation: u64,
    foreground: bool,
}

enum Message {
    Request(Queued),
    Stop,
}

pub struct PasteWorker {
    shared: Arc<Shared>,
    queue: mpsc::Sender<Message>,
    worker: Option<JoinHandle<()>>,
}

impl PasteWorker {
    pub fn start(
        mut backend: impl PasteBackend,
        paste_delay_ms: u32,
    ) -> (PasteWorker, async_channel::Receiver<PasteOutcome>) {
        let shared = Arc::new(Shared {
            generation: AtomicU64::new(0),
            state: Mutex::new(State {
                foreground: true,
                active: None,
            }),
        });
        let (queue, requests) = mpsc::channel();
        let (done, outcomes) = async_channel::unbounded();
        let worker_shared = Arc::clone(&shared);
        let worker = thread::spawn(move || {
            let steps = send::paste_steps(paste_delay_ms);
            while let Ok(Message::Request(queued)) = requests.recv() {
                // 등록과 전경 상실을 같은 잠금으로 직렬화하여 취소 신호 유실을 막는다.
                let cancel = Arc::new(AtomicBool::new(false));
                {
                    let mut state = worker_shared.state.lock().expect("paste state poisoned");
                    if !queued.foreground
                        || !state.foreground
                        || queued.generation != worker_shared.generation.load(Ordering::SeqCst)
                    {
                        cancel.store(true, Ordering::SeqCst);
                    }
                    state.active = Some(Arc::clone(&cancel));
                }
                let mut outcome = perform(&mut backend, &queued.request, &steps, &cancel);
                {
                    let mut state = worker_shared.state.lock().expect("paste state poisoned");
                    // 완료와 전경 상실의 경계도 같은 잠금에서 결정한다.
                    if cancel.load(Ordering::SeqCst) {
                        outcome = PasteOutcome::Cancelled {
                            id: queued.request.id,
                        };
                    }
                    state.active = None;
                }
                let kind = match &outcome {
                    PasteOutcome::Done { .. } => "Done",
                    PasteOutcome::ModifiersHeld { .. } => "ModifiersHeld",
                    PasteOutcome::Cancelled { .. } => "Cancelled",
                    PasteOutcome::Failed { .. } => "Failed",
                };
                log::info!("붙여넣기 label={} outcome={kind}", queued.request.label);
                // 수신자가 닫혀도 대기 중인 요청의 처리와 복원은 계속한다.
                let _ = done.send_blocking(outcome);
            }
        });
        (
            Self {
                shared,
                queue,
                worker: Some(worker),
            },
            outcomes,
        )
    }

    pub fn submit(&self, req: PasteRequest) {
        let state = self.shared.state.lock().expect("paste state poisoned");
        let queued = Queued {
            request: req,
            generation: self.shared.generation.load(Ordering::SeqCst),
            foreground: state.foreground,
        };
        self.queue
            .send(Message::Request(queued))
            .expect("paste worker stopped");
    }

    pub fn set_foreground(&self, on: bool) {
        let mut state = self.shared.state.lock().expect("paste state poisoned");
        state.foreground = on;
        if !on {
            self.shared.generation.fetch_add(1, Ordering::SeqCst);
            if let Some(cancel) = &state.active {
                cancel.store(true, Ordering::SeqCst);
            }
        }
    }

    /// 진행 중인 요청과 대기 요청을 취소하고 조건부 복원이 끝날 때까지 기다린다.
    pub fn stop(self) {
        // Drop과 같은 종료 경로를 쓴다.
    }
}

impl Drop for PasteWorker {
    fn drop(&mut self) {
        self.set_foreground(false);
        let _ = self.queue.send(Message::Stop);
        if let Some(worker) = self.worker.take() {
            worker.join().expect("paste worker panicked");
        }
    }
}

fn perform(
    backend: &mut impl PasteBackend,
    request: &PasteRequest,
    steps: &[Step],
    cancel: &AtomicBool,
) -> PasteOutcome {
    let id = request.id;
    let cancelled = || cancel.load(Ordering::SeqCst);
    if cancelled() {
        return PasteOutcome::Cancelled { id };
    }
    let released = backend.wait_modifiers_released(500);
    if cancelled() {
        return PasteOutcome::Cancelled { id };
    }
    if !released {
        return PasteOutcome::ModifiersHeld { id };
    }
    let saved = match backend.save() {
        Ok(saved) => saved,
        Err(error) => return PasteOutcome::Failed { id, error },
    };
    if cancelled() {
        return PasteOutcome::Cancelled { id };
    }
    let write_error = match backend.set_text(&saved, &request.text) {
        Ok(()) => None,
        Err(error) if !error.published => {
            return PasteOutcome::Failed {
                id,
                error: error.error,
            };
        }
        Err(error) => Some(error.error),
    };
    let sent = write_error.is_none() && !cancelled() && backend.send(steps, cancel);
    backend.sleep_ms(120);
    let restored = backend.restore_if_unchanged(&saved, &request.text);
    if cancelled() {
        return PasteOutcome::Cancelled { id };
    }
    if let Some(error) = write_error {
        return PasteOutcome::Failed { id, error };
    }
    match restored {
        Err(error) => PasteOutcome::Failed { id, error },
        Ok(_) if !sent => PasteOutcome::Failed {
            id,
            error: "키 송신에 실패했습니다".into(),
        },
        Ok(restored) => PasteOutcome::Done { id, restored },
    }
}

pub struct WheelSession {
    pub list_id: String,
    pub entry_index: usize,
    pub cursor: Cursor,
}

impl WheelSession {
    pub fn step(&mut self, entry: &Entry, up: bool) -> Option<Result<String, TooLong>> {
        let next = entry.wheel(self.cursor, up)?;
        self.cursor = next;
        Some(entry.render(next))
    }
}
