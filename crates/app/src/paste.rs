use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use exile_core::search_strings::{Cursor, Entry, TooLong};
#[cfg(windows)]
use exile_platform::game;
use exile_platform::{
    clipboard,
    send::{self, ChatRun, SendRun, Step},
};

use crate::session::{NoticeLevel, Session, UiNotice};

pub struct PasteRequest {
    pub id: u64,
    pub text: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum PasteOutcome {
    Done {
        id: u64,
        restored: bool,
    },
    ModifiersHeld {
        id: u64,
    },
    Cancelled {
        id: u64,
    },
    Failed {
        id: u64,
        error: String,
    },
    Copied {
        id: u64,
        text: Option<String>,
    },
    CopyFailed {
        id: u64,
        error: String,
    },
    CopyCancelled {
        id: u64,
    },
    WriteFailed {
        error: String,
    },
    Written {
        label: &'static str,
    },
    WriteSkipped {
        label: &'static str,
    },
    ChatFailed {
        error: String,
        elevation: Option<UiNotice>,
    },
    InputBlocked {
        id: Option<u64>,
        notice: UiNotice,
    },
    /// 입력 송신 뒤 남은 키 입력이나 클립보드 복원에 문제가 생겼다.
    PostSendWarning {
        notice: UiNotice,
    },
}

impl PasteOutcome {
    pub(crate) fn is_copy(&self) -> bool {
        matches!(
            self,
            Self::Copied { .. } | Self::CopyFailed { .. } | Self::CopyCancelled { .. }
        )
    }

    pub(crate) fn elevation_notice() -> UiNotice {
        UiNotice::new(
            "elevation",
            "키 보내기가 막혔습니다. 게임이 관리자 권한이면 앱도 관리자 권한으로 실행하세요",
            NoticeLevel::Error,
        )
    }

    fn input_blocked(id: Option<u64>) -> Self {
        Self::InputBlocked {
            id,
            notice: Self::elevation_notice(),
        }
    }

    pub(crate) fn id(&self) -> Option<u64> {
        match self {
            Self::Done { id, .. }
            | Self::ModifiersHeld { id }
            | Self::Cancelled { id }
            | Self::Failed { id, .. }
            | Self::Copied { id, .. }
            | Self::CopyFailed { id, .. }
            | Self::CopyCancelled { id } => Some(*id),
            Self::InputBlocked { id, .. } => *id,
            Self::WriteFailed { .. }
            | Self::Written { .. }
            | Self::WriteSkipped { .. }
            | Self::ChatFailed { .. }
            | Self::PostSendWarning { .. } => None,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct SetTextError {
    pub error: String,
    pub published: bool,
}

pub trait PasteBackend: Send + 'static {
    type Saved: Send;
    fn wait_modifiers_released(&mut self, timeout_ms: u32) -> bool;
    /// 저장 내용과 같은 클립보드 열기 구간에서 확보한 번호를 반환한다.
    fn save_with_sequence(&mut self) -> Result<(Self::Saved, u32), clipboard::ClipboardError>;
    /// `pid` 게임 프로세스가 지금 전경 창을 가졌는지 확인한다.
    fn game_foreground(&mut self, pid: u32) -> bool;
    /// 저장 번호가 바뀌면 쓰지 않고 `Ok(None)`을 반환한다.
    /// 비운 뒤 게시가 실패하면 닫기 전에 `saved`를 되돌린다.
    fn set_text(
        &mut self,
        saved: &Self::Saved,
        text: &str,
        saved_seq: u32,
    ) -> Result<Option<u32>, SetTextError>;
    /// 키 누름 직전마다 게임 전경과 게시 번호를 확인한다. 다르면 취소하고 누른 키를 뗀다.
    /// V 누름 송신 여부와 전체 송신 결과를 반환한다.
    fn send(&mut self, steps: &[Step], cancel: &AtomicBool, pid: u32, seq: u32) -> (bool, SendRun);
    /// 채팅 명령용 `send`. Enter와 V 누름의 송신 단계 및 전체 송신 결과를 알린다.
    fn send_chat(
        &mut self,
        steps: &[Step],
        cancel: &AtomicBool,
        pid: u32,
        seq: u32,
    ) -> (ChatRun, SendRun);
    fn sleep_ms(&mut self, ms: u32);
    fn now(&self) -> Instant {
        Instant::now()
    }
    fn restore_if_unchanged(
        &mut self,
        saved: &Self::Saved,
        ours: &str,
        seq: u32,
    ) -> Result<bool, clipboard::ClipboardError>;
    /// 키 누름 직전에도 게임 전경과 저장 당시 번호를 확인한다.
    /// C 누름을 송신했다면 이후 취소나 키 뗌 실패에도 true로 알린다.
    fn send_copy(&mut self, steps: &[Step], cancel: &AtomicBool, pid: u32, seq: u32) -> bool;
    fn sequence(&mut self) -> u32;
    /// 같은 열기 구간에서 소유자와 공개 여부를 확인한다. 소유자 없는 내용이 비공개이거나
    /// 읽기에 실패하면 복원을 건너뛰도록 `None`을 반환한다.
    fn read_text_if_public(
        &mut self,
        accept: impl FnOnce(Option<u32>) -> bool,
    ) -> Option<(u32, Option<String>)>;
    /// 공유 클립보드 백엔드는 열기 구간 안에서 읽기 전에 관측한 번호를 확인한다.
    /// 기본 구현은 외부 쓰기가 없는 백엔드에 사용한다.
    fn read_text_if_public_at(
        &mut self,
        _expected_sequence: u32,
        accept: impl FnOnce(Option<u32>) -> bool,
    ) -> Option<(u32, Option<String>)> {
        self.read_text_if_public(accept)
    }
    fn restore_if_sequence(
        &mut self,
        saved: &Self::Saved,
        seq: u32,
    ) -> Result<clipboard::Restore, clipboard::ClipboardError>;
}

#[cfg(windows)]
pub struct Win32Backend;

#[cfg(windows)]
impl PasteBackend for Win32Backend {
    type Saved = clipboard::Saved;

    fn wait_modifiers_released(&mut self, timeout_ms: u32) -> bool {
        let _timer = clipboard::FineTimer::begin();
        send::wait_modifiers_released(timeout_ms)
    }

    fn save_with_sequence(&mut self) -> Result<(Self::Saved, u32), clipboard::ClipboardError> {
        clipboard::Saved::capture_with_sequence()
    }

    fn game_foreground(&mut self, pid: u32) -> bool {
        owns_foreground(pid)
    }

    fn set_text(
        &mut self,
        saved: &Self::Saved,
        text: &str,
        saved_seq: u32,
    ) -> Result<Option<u32>, SetTextError> {
        clipboard::set_private_text_if_sequence(saved, text, saved_seq).map_err(|error| {
            SetTextError {
                published: error.text_was_published(),
                error: error.to_string(),
            }
        })
    }

    fn send(&mut self, steps: &[Step], cancel: &AtomicBool, pid: u32, seq: u32) -> (bool, SendRun) {
        let _timer = clipboard::FineTimer::begin();
        send::run_paste(steps, cancel, || {
            owns_foreground(pid) && clipboard::sequence() == seq && !cancel.load(Ordering::SeqCst)
        })
    }

    fn send_chat(
        &mut self,
        steps: &[Step],
        cancel: &AtomicBool,
        pid: u32,
        seq: u32,
    ) -> (ChatRun, SendRun) {
        let _timer = clipboard::FineTimer::begin();
        send::run_chat(steps, cancel, || {
            owns_foreground(pid) && clipboard::sequence() == seq
        })
    }

    fn sleep_ms(&mut self, ms: u32) {
        let _timer = clipboard::FineTimer::begin();
        thread::sleep(Duration::from_millis(u64::from(ms)));
    }

    fn restore_if_unchanged(
        &mut self,
        saved: &Self::Saved,
        ours: &str,
        seq: u32,
    ) -> Result<bool, clipboard::ClipboardError> {
        clipboard::restore_if_unchanged(saved, ours, seq).map(clipboard::Restore::is_restored)
    }

    fn send_copy(&mut self, steps: &[Step], cancel: &AtomicBool, pid: u32, seq: u32) -> bool {
        let _timer = clipboard::FineTimer::begin();
        send::run_copy(steps, cancel, || {
            owns_foreground(pid) && clipboard::sequence() == seq
        })
    }

    fn sequence(&mut self) -> u32 {
        clipboard::sequence()
    }

    fn read_text_if_public(
        &mut self,
        accept: impl FnOnce(Option<u32>) -> bool,
    ) -> Option<(u32, Option<String>)> {
        self.read_text_if_public_at(clipboard::sequence(), accept)
    }

    fn read_text_if_public_at(
        &mut self,
        expected_sequence: u32,
        accept: impl FnOnce(Option<u32>) -> bool,
    ) -> Option<(u32, Option<String>)> {
        clipboard::read_text_with_sequence(expected_sequence, accept)
    }

    fn restore_if_sequence(
        &mut self,
        saved: &Self::Saved,
        seq: u32,
    ) -> Result<clipboard::Restore, clipboard::ClipboardError> {
        clipboard::restore_if_sequence(saved, seq)
    }
}

#[cfg(windows)]
fn owns_foreground(pid: u32) -> bool {
    game::foreground_pid() == Some(pid)
}

struct State {
    generation: u64,
    purchase_area: u64,
    wheel_epoch: u64,
    wheel_mode: Option<u32>,
    foreground: bool,
    target: Option<u32>,
    active: Option<Active>,
    pending: usize,
    paste_delay_ms: u32,
}

struct PendingGuard<'a>(&'a Mutex<State>);

impl Drop for PendingGuard<'_> {
    fn drop(&mut self) {
        let mut state = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.pending = state.pending.saturating_sub(1);
    }
}

struct Active {
    purchase_area: Option<u64>,
    wheel: bool,
    cancel: Arc<AtomicBool>,
}

impl State {
    fn set_wheel_mode(&mut self, mode: Option<u32>) {
        if mode != self.wheel_mode {
            self.wheel_mode = mode;
            self.wheel_epoch += 1;
            if let Some(active) = &self.active
                && active.wheel
            {
                active.cancel.store(true, Ordering::SeqCst);
            }
        }
    }
}

pub(crate) fn wheel_epoch_ended(active: u32, ended: u32) -> bool {
    ended.wrapping_sub(active) < (1 << 31)
}

enum Request {
    Paste { kind: PasteKind, text: String },
    Copy { id: u64, wait_ms: u32 },
    Write { text: String, label: &'static str },
}

enum PasteKind {
    Search(u64),
    Purchase(u64),
    Chat,
}

enum PasteFailure {
    ModifiersHeld,
    Cancelled,
    Failed(String),
    Stranded { blocked: bool },
    InputBlocked,
}

enum CopyFailure {
    Cancelled,
    Clipboard(clipboard::ClipboardError),
    /// 앱이 보낸 Ctrl+C 뒤 클립보드는 바뀌었지만 게임이 쓴 아이템 글로 받지 않았다.
    Rejected(CopyReject),
}

/// 바뀐 클립보드를 받지 않은 이유. 로그와 알림에 그대로 쓴다.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CopyReject {
    /// 다른 프로세스 창이 가진 내용이다. 0은 소유 창의 PID를 확인하지 못한 경우다.
    Owner(u32),
    /// 소유 창이 없는데 읽는 순간 게임이 전경이 아니다.
    OwnerlessBackground,
    /// 소유 창이 없고 카카오 아이템 글 모양이 아니어서 게임이 쓴 글로 보지 않았다.
    OwnerlessNotItem,
    /// 기다리는 동안 클립보드를 열지 못했거나 읽는 사이 번호가 계속 바뀌었다.
    Busy,
    /// 글을 얻지 못했다. 비공개 표시, 글 형식 없음, 읽기 실패를 플랫폼이 구분해 주지 않는다.
    Unreadable,
}

impl CopyReject {
    fn reason(self) -> &'static str {
        match self {
            Self::Owner(_) => "다른 프로그램이 쓴 클립보드",
            Self::OwnerlessBackground => "게임이 전경이 아님",
            Self::OwnerlessNotItem => "아이템 글이 아님",
            Self::Busy => "클립보드를 열지 못함",
            Self::Unreadable => "클립보드 텍스트를 읽지 못함",
        }
    }

    fn notice(self) -> String {
        format!("복사한 아이템을 읽지 못했습니다 ({})", self.reason())
    }
}

/// 카카오 PoE가 복사한 아이템 글: `아이템 종류:`, `아이템 희귀도: `, 이름 줄로 시작하고
/// `--------` 구분선 줄이 있다. 소유 창이 없는 글은 이 모양일 때만 게임이 쓴 것으로 본다.
fn looks_like_kakao_item(text: &str) -> bool {
    let mut lines = text.lines().map(str::trim_end);
    lines
        .next()
        .is_some_and(|line| line.starts_with("아이템 종류:"))
        && lines
            .next()
            .is_some_and(|line| line.starts_with("아이템 희귀도: "))
        && lines.next().is_some_and(|line| !line.trim().is_empty())
        && lines.any(|line| line.trim() == "--------")
}

struct Queued {
    request: Request,
    generation: u64,
    purchase_area: Option<u64>,
    wheel_epoch: Option<u64>,
    foreground: bool,
    target: Option<u32>,
}

enum Message {
    Request(Queued),
    Stop,
}

pub struct PasteWorker {
    shared: Arc<Mutex<State>>,
    queue: mpsc::Sender<Message>,
    worker: Option<JoinHandle<()>>,
}

impl PasteWorker {
    pub fn start(
        mut backend: impl PasteBackend,
        paste_delay_ms: u32,
    ) -> (PasteWorker, async_channel::Receiver<PasteOutcome>) {
        let shared = Arc::new(Mutex::new(State {
            generation: 0,
            purchase_area: 0,
            wheel_epoch: 0,
            wheel_mode: None,
            foreground: true,
            target: None,
            active: None,
            pending: 0,
            paste_delay_ms,
        }));
        let (queue, requests) = mpsc::channel();
        let (done, outcomes) = async_channel::unbounded();
        let worker_shared = Arc::clone(&shared);
        let worker = thread::spawn(move || {
            let mut steps_delay_ms = paste_delay_ms;
            let mut paste_steps = send::paste_steps(paste_delay_ms);
            let mut chat_steps = send::chat_steps(paste_delay_ms);
            let copy_steps = send::copy_steps();
            while let Ok(Message::Request(queued)) = requests.recv() {
                let _pending = PendingGuard(&worker_shared);
                if let Request::Write { text, label } = &queued.request {
                    let outcome = match perform_write(&mut backend, text) {
                        Ok(true) => {
                            log::info!("클립보드 쓰기 outcome=Written");
                            PasteOutcome::Written { label }
                        }
                        Ok(false) => {
                            log::info!("클립보드 쓰기 outcome=WriteSkipped");
                            PasteOutcome::WriteSkipped { label }
                        }
                        Err(error) => {
                            log::info!("클립보드 쓰기 outcome=WriteFailed");
                            PasteOutcome::WriteFailed { error }
                        }
                    };
                    let _ = done.send_blocking(outcome);
                    continue;
                }
                let cancel = Arc::new(AtomicBool::new(false));
                {
                    let mut state = worker_shared.lock().expect("paste state poisoned");
                    if state.paste_delay_ms != steps_delay_ms {
                        steps_delay_ms = state.paste_delay_ms;
                        paste_steps = send::paste_steps(steps_delay_ms);
                        chat_steps = send::chat_steps(steps_delay_ms);
                    }
                    if !queued.foreground
                        || !state.foreground
                        || queued.target.is_none()
                        || queued.generation != state.generation
                        || queued
                            .purchase_area
                            .is_some_and(|area| area != state.purchase_area)
                        || queued
                            .wheel_epoch
                            .is_some_and(|epoch| epoch != state.wheel_epoch)
                    {
                        cancel.store(true, Ordering::SeqCst);
                    }
                    state.active = Some(Active {
                        purchase_area: queued.purchase_area,
                        wheel: queued.wheel_epoch.is_some(),
                        cancel: Arc::clone(&cancel),
                    });
                }
                let finish = || {
                    let mut state = worker_shared.lock().expect("paste state poisoned");
                    state.active = None;
                    cancel.load(Ordering::SeqCst)
                };
                let (operation, outcome) = match &queued.request {
                    Request::Paste { kind, text } => {
                        let (operation, result) = match kind {
                            PasteKind::Search(_) | PasteKind::Purchase(_) => (
                                "붙여넣기",
                                perform(&mut backend, text, queued.target, &paste_steps, &cancel),
                            ),
                            PasteKind::Chat => (
                                "채팅 명령",
                                perform_chat(
                                    &mut backend,
                                    text,
                                    queued.target,
                                    &chat_steps,
                                    &cancel,
                                )
                                .map(|warning| (false, warning)),
                            ),
                        };
                        let cancelled = finish();
                        let failure = match result {
                            Ok((restored, warning)) => {
                                log::info!("{operation} outcome=Done");
                                if let PasteKind::Search(id) | PasteKind::Purchase(id) = kind {
                                    let _ = done
                                        .send_blocking(PasteOutcome::Done { id: *id, restored });
                                }
                                if let Some(notice) = warning {
                                    log::warn!("{operation} outcome=PostSendWarning");
                                    let _ = done
                                        .send_blocking(PasteOutcome::PostSendWarning { notice });
                                }
                                continue;
                            }
                            Err(failure)
                                if cancelled
                                    && !matches!(
                                        failure,
                                        PasteFailure::Stranded { .. } | PasteFailure::InputBlocked
                                    ) =>
                            {
                                PasteFailure::Cancelled
                            }
                            Err(failure) => failure,
                        };
                        let outcome = match kind {
                            PasteKind::Search(id) | PasteKind::Purchase(id) => match failure {
                                PasteFailure::Cancelled => PasteOutcome::Cancelled { id: *id },
                                PasteFailure::ModifiersHeld => {
                                    PasteOutcome::ModifiersHeld { id: *id }
                                }
                                PasteFailure::Failed(error) => {
                                    PasteOutcome::Failed { id: *id, error }
                                }
                                PasteFailure::InputBlocked => {
                                    PasteOutcome::input_blocked(Some(*id))
                                }
                                PasteFailure::Stranded { .. } => {
                                    unreachable!("검색 붙여넣기는 채팅 입력란을 열지 않는다")
                                }
                            },
                            PasteKind::Chat => match failure {
                                PasteFailure::Cancelled => {
                                    log::info!("{operation} outcome=Cancelled");
                                    continue;
                                }
                                PasteFailure::ModifiersHeld => PasteOutcome::ChatFailed {
                                    error: "수정키가 눌려 있어 전송하지 않았습니다".into(),
                                    elevation: None,
                                },
                                PasteFailure::Failed(error) => PasteOutcome::ChatFailed {
                                    error,
                                    elevation: None,
                                },
                                PasteFailure::Stranded { blocked } => PasteOutcome::ChatFailed {
                                    error:
                                        "채팅 명령 전송이 중단됐습니다. 채팅 입력란을 확인하세요"
                                            .into(),
                                    elevation: blocked.then(PasteOutcome::elevation_notice),
                                },
                                PasteFailure::InputBlocked => PasteOutcome::input_blocked(None),
                            },
                        };
                        (operation, outcome)
                    }
                    Request::Copy { id, wait_ms } => {
                        let result = perform_copy(
                            &mut backend,
                            queued.target,
                            &copy_steps,
                            *wait_ms,
                            &cancel,
                        );
                        let outcome = match (finish(), result) {
                            (true, _) | (_, Err(CopyFailure::Cancelled)) => {
                                PasteOutcome::CopyCancelled { id: *id }
                            }
                            (false, Ok(text)) => PasteOutcome::Copied { id: *id, text },
                            (false, Err(CopyFailure::Clipboard(error))) => {
                                PasteOutcome::CopyFailed {
                                    id: *id,
                                    error: error.to_string(),
                                }
                            }
                            (false, Err(CopyFailure::Rejected(reject))) => {
                                PasteOutcome::CopyFailed {
                                    id: *id,
                                    error: reject.notice(),
                                }
                            }
                        };
                        ("복사", outcome)
                    }
                    Request::Write { .. } => unreachable!(),
                };
                let kind = outcome_kind(&outcome);
                log::info!("{operation} outcome={kind}");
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
        self.enqueue_paste(PasteKind::Search(req.id), req.text, None);
    }

    pub fn submit_purchase(&self, req: PasteRequest) {
        self.enqueue_paste(PasteKind::Purchase(req.id), req.text, None);
    }

    pub fn submit_wheel(&self, req: PasteRequest, mode: u32, purchase: bool) {
        let kind = if purchase {
            PasteKind::Purchase(req.id)
        } else {
            PasteKind::Search(req.id)
        };
        self.enqueue_paste(kind, req.text, Some(mode));
    }

    pub fn cancel_wheel(&self, mode: u32) {
        let mut state = self.shared.lock().expect("paste state poisoned");
        if state
            .wheel_mode
            .is_some_and(|active| wheel_epoch_ended(active, mode))
        {
            state.set_wheel_mode(None);
        }
    }

    pub fn submit_chat(&self, text: String) {
        self.enqueue_paste(PasteKind::Chat, text, None);
    }

    fn enqueue_paste(&self, kind: PasteKind, text: String, wheel_mode: Option<u32>) {
        self.enqueue(Request::Paste { kind, text }, wheel_mode);
    }

    pub fn copy(&self, id: u64, copy_wait_ms: u32) {
        self.enqueue(
            Request::Copy {
                id,
                wait_ms: copy_wait_ms,
            },
            None,
        );
    }

    /// 게임 키 입력 없이 클립보드에 비공개 문자열을 쓴다. 다른 요청과 같은 순서로 처리한다.
    /// 브라우저가 전경을 가져가도 써야 하므로 전경·세대·대상 검사를 하지 않는다.
    /// 쓰기를 건너뛰거나 실패하면 결과를 알린다.
    pub fn write(&self, text: String, label: &'static str) {
        self.enqueue(Request::Write { text, label }, None);
    }

    fn enqueue(&self, request: Request, wheel_mode: Option<u32>) {
        let mut state = self.shared.lock().expect("paste state poisoned");
        if wheel_mode.is_some() {
            state.set_wheel_mode(wheel_mode);
        }
        let purchase_area = matches!(
            request,
            Request::Paste {
                kind: PasteKind::Purchase(_),
                ..
            }
        )
        .then_some(state.purchase_area);
        let queued = Queued {
            request,
            generation: state.generation,
            purchase_area,
            wheel_epoch: wheel_mode.map(|_| state.wheel_epoch),
            foreground: state.foreground,
            target: state.target,
        };
        state.pending += 1;
        self.queue
            .send(Message::Request(queued))
            .expect("paste worker stopped");
    }

    pub fn has_pending(&self) -> bool {
        self.shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .pending
            > 0
    }

    pub fn set_foreground(&self, on: bool) {
        let mut state = self
            .shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.foreground = on;
        if !on {
            state.generation = state.generation.wrapping_add(1);
            if let Some(active) = &state.active {
                active.cancel.store(true, Ordering::SeqCst);
            }
        }
    }

    /// 지역이 바뀌면 이전 지역의 구매 요청을 취소한다.
    pub fn sync_purchase_area(&self, session: &Session) {
        let mut state = self.shared.lock().expect("paste state poisoned");
        state.purchase_area = session.area_generation();
        if let Some(active) = &state.active
            && active
                .purchase_area
                .is_some_and(|area| area != state.purchase_area)
        {
            active.cancel.store(true, Ordering::SeqCst);
        }
    }

    /// 다음 요청부터 쓸 붙여넣기 지연.
    pub fn set_paste_delay_ms(&self, ms: u32) {
        self.shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .paste_delay_ms = ms;
    }

    /// 붙여넣을 게임 프로세스. 게임 연결 때 정하고 끊길 때 지운다.
    /// 제출 때의 대상을 요청에 묶으며 대상이 없으면 실행하지 않는다.
    pub fn set_target(&self, pid: Option<u32>) {
        let mut state = self.shared.lock().expect("paste state poisoned");
        if state.target != pid {
            state.set_wheel_mode(None);
        }
        state.target = pid;
    }

    /// 게임 복사·붙여넣기를 취소하고, 조건부 복원과 대기 중인 문자열 쓰기가 끝날 때까지 기다린다.
    pub fn stop(self) {}
}

impl Drop for PasteWorker {
    fn drop(&mut self) {
        self.set_foreground(false);
        let _ = self.queue.send(Message::Stop);
        if let Some(worker) = self.worker.take()
            && worker.join().is_err()
        {
            log::error!("paste worker panicked");
        }
    }
}

/// 로그에 남기는 결과 이름. 클립보드가 바뀌지 않은 복사는 `Copied`로 적지 않는다.
fn outcome_kind(outcome: &PasteOutcome) -> &'static str {
    match outcome {
        PasteOutcome::Done { .. } => "Done",
        PasteOutcome::ModifiersHeld { .. } => "ModifiersHeld",
        PasteOutcome::Cancelled { .. } => "Cancelled",
        PasteOutcome::Failed { .. } => "Failed",
        PasteOutcome::Copied { text: Some(_), .. } => "Copied",
        PasteOutcome::Copied { text: None, .. } => "CopyEmpty",
        PasteOutcome::CopyFailed { .. } => "CopyFailed",
        PasteOutcome::CopyCancelled { .. } => "CopyCancelled",
        PasteOutcome::WriteFailed { .. } => "WriteFailed",
        PasteOutcome::Written { .. } => "Written",
        PasteOutcome::WriteSkipped { .. } => "WriteSkipped",
        PasteOutcome::ChatFailed { .. } => "ChatFailed",
        PasteOutcome::InputBlocked { .. } => "InputBlocked",
        PasteOutcome::PostSendWarning { .. } => "PostSendWarning",
    }
}

fn publish<B: PasteBackend>(
    backend: &mut B,
    text: &str,
    target: Option<u32>,
    cancel: &AtomicBool,
) -> Result<(B::Saved, u32, u32), PasteFailure> {
    let cancelled = || cancel.load(Ordering::SeqCst);
    if cancelled() {
        return Err(PasteFailure::Cancelled);
    }
    let released = backend.wait_modifiers_released(500);
    if cancelled() {
        return Err(PasteFailure::Cancelled);
    }
    if !released {
        return Err(PasteFailure::ModifiersHeld);
    }
    let (saved, saved_seq) = backend
        .save_with_sequence()
        .map_err(|error| PasteFailure::Failed(error.to_string()))?;
    let Some(pid) = target.filter(|&pid| !cancelled() && backend.game_foreground(pid)) else {
        return Err(PasteFailure::Cancelled);
    };
    match backend.set_text(&saved, text, saved_seq) {
        Ok(Some(seq)) => Ok((saved, seq, pid)),
        Ok(None) => Err(PasteFailure::Cancelled),
        Err(error) => {
            if error.published {
                backend.sleep_ms(120);
            }
            Err(PasteFailure::Failed(error.error))
        }
    }
}

fn perform(
    backend: &mut impl PasteBackend,
    text: &str,
    target: Option<u32>,
    steps: &[Step],
    cancel: &AtomicBool,
) -> Result<(bool, Option<UiNotice>), PasteFailure> {
    let (saved, seq, pid) = publish(backend, text, target, cancel)?;
    let (delivered, sent) = if cancel.load(Ordering::SeqCst) {
        (false, SendRun::Stopped)
    } else {
        backend.send(steps, cancel, pid, seq)
    };
    backend.sleep_ms(120);
    let restored = retry_restore(backend, |backend| {
        backend.restore_if_unchanged(&saved, text, seq)
    })
    .map_err(|error| error.to_string());
    if delivered {
        let warning = post_send_warning(
            "붙여넣기",
            sent,
            restored.as_ref().err().map(String::as_str),
        );
        return Ok((restored.unwrap_or(false), warning));
    }
    if sent == SendRun::Blocked {
        return Err(PasteFailure::InputBlocked);
    }
    if cancel.load(Ordering::SeqCst) {
        return Err(PasteFailure::Cancelled);
    }
    match restored {
        Err(error) => Err(PasteFailure::Failed(error)),
        Ok(_) => Err(PasteFailure::Failed("키 송신에 실패했습니다".into())),
    }
}

fn perform_chat(
    backend: &mut impl PasteBackend,
    text: &str,
    target: Option<u32>,
    steps: &[Step],
    cancel: &AtomicBool,
) -> Result<Option<UiNotice>, PasteFailure> {
    let (saved, seq, pid) = publish(backend, text, target, cancel)?;
    let (run, sent) = if cancel.load(Ordering::SeqCst) {
        (ChatRun::Untouched, SendRun::Stopped)
    } else {
        backend.send_chat(steps, cancel, pid, seq)
    };
    match run {
        ChatRun::Sent => Ok(post_send_warning("채팅 명령", sent, None)),
        ChatRun::Stranded { v_down_sent } => {
            if !v_down_sent
                && let Err(error) = retry_restore(backend, |backend| {
                    backend.restore_if_unchanged(&saved, text, seq)
                })
            {
                log::warn!("채팅 클립보드 복원 실패: {error}");
            }
            Err(PasteFailure::Stranded {
                blocked: sent == SendRun::Blocked,
            })
        }
        ChatRun::Untouched => {
            let restored = retry_restore(backend, |backend| {
                backend.restore_if_unchanged(&saved, text, seq)
            });
            if sent == SendRun::Blocked {
                return Err(PasteFailure::InputBlocked);
            }
            restored.map_err(|error| PasteFailure::Failed(error.to_string()))?;
            if cancel.load(Ordering::SeqCst) {
                Err(PasteFailure::Cancelled)
            } else {
                Err(PasteFailure::Failed("키 송신에 실패했습니다".into()))
            }
        }
    }
}

fn retry_restore<B: PasteBackend, T>(
    backend: &mut B,
    mut restore: impl FnMut(&mut B) -> Result<T, clipboard::ClipboardError>,
) -> Result<T, clipboard::ClipboardError> {
    let mut result = restore(backend);
    for delay in clipboard::RECOVERY_DELAYS_MS {
        if !matches!(result, Err(clipboard::ClipboardError::Open)) {
            break;
        }
        backend.sleep_ms(delay);
        result = restore(backend);
    }
    result
}

fn post_send_warning(
    operation: &str,
    sent: SendRun,
    restore_error: Option<&str>,
) -> Option<UiNotice> {
    let input = match sent {
        SendRun::Done => None,
        SendRun::Stopped => Some("후속 키 입력이 중단됐습니다."),
        SendRun::Blocked => Some("후속 키 입력이 차단됐습니다."),
    };
    let details = match (input, restore_error) {
        (None, None) => return None,
        (Some(input), None) => input.into(),
        (None, Some(error)) => format!("클립보드 복원 실패: {error}"),
        (Some(input), Some(error)) => format!("{input} 클립보드 복원 실패: {error}"),
    };
    Some(UiNotice::new(
        "post-send",
        format!("{operation} 입력을 보냈습니다. {details}"),
        NoticeLevel::Error,
    ))
}

fn perform_copy(
    backend: &mut impl PasteBackend,
    target: Option<u32>,
    steps: &[Step],
    wait_ms: u32,
    cancel: &AtomicBool,
) -> Result<Option<String>, CopyFailure> {
    let cancelled = || cancel.load(Ordering::SeqCst);
    if cancelled() || !backend.wait_modifiers_released(500) || cancelled() {
        return Err(CopyFailure::Cancelled);
    }
    let (saved, seq0) = backend
        .save_with_sequence()
        .map_err(CopyFailure::Clipboard)?;
    let Some(pid) = target.filter(|&pid| !cancelled() && backend.game_foreground(pid)) else {
        return Err(CopyFailure::Cancelled);
    };
    if seq0 == 0 || backend.sequence() != seq0 || !backend.send_copy(steps, cancel, pid, seq0) {
        return Err(CopyFailure::Cancelled);
    }

    let mut deadline = backend.now() + Duration::from_millis(u64::from(wait_ms));
    let mut observed_seq = backend.sequence();
    while observed_seq == 0 || observed_seq == seq0 {
        if !wait_copy(backend, &mut deadline, cancel) {
            log::info!("복사: 클립보드 번호가 바뀌지 않았습니다");
            return Ok(None);
        }
        observed_seq = backend.sequence();
    }
    // 카카오 PoE1은 소유 창 없이(GetClipboardOwner == NULL) 클립보드를 쓴다.
    // 앱이 보낸 Ctrl+C 뒤 번호가 바뀌었고 게임이 전경이면 소유자 없는 아이템 글도 받는다.
    // 다른 프로세스 창이 가진 내용은 받지 않는다.
    let (seq, text, ownerless) = loop {
        let foreground = backend.game_foreground(pid);
        let mut seen = None;
        let read = backend.read_text_if_public_at(observed_seq, |owner| {
            seen = Some(owner);
            owner == Some(pid) || (owner.is_none() && foreground)
        });
        match (seen, read) {
            (Some(owner), Some((seq, text))) => break (seq, text, owner.is_none()),
            (None, _) => {
                // 열지 못했거나 열기 전에 번호가 또 바뀌었다. 게임이 여러 번에 나눠 쓸 수 있다.
                if !wait_copy(backend, &mut deadline, cancel) {
                    return Err(reject(CopyReject::Busy));
                }
                observed_seq = backend.sequence();
            }
            (Some(Some(owner)), None) if owner != pid => {
                return Err(reject(CopyReject::Owner(owner)));
            }
            (Some(None), None) if !foreground => {
                return Err(reject(CopyReject::OwnerlessBackground));
            }
            (Some(_), None) => return Err(reject(CopyReject::Unreadable)),
        }
    };
    if seq == 0 || seq == seq0 {
        return Err(reject(CopyReject::Unreadable));
    }
    if ownerless && !text.as_deref().is_some_and(looks_like_kakao_item) {
        // 다른 프로그램이 소유 창 없이 쓴 글일 수 있으니 복원하지 않고 그대로 둔다.
        return Err(reject(CopyReject::OwnerlessNotItem));
    }
    if retry_restore(backend, |backend| backend.restore_if_sequence(&saved, seq)).is_err() {
        log::warn!("복사 클립보드를 복원하지 못했습니다");
    }
    match text {
        Some(text) => Ok(Some(text)),
        None => Err(reject(CopyReject::Unreadable)),
    }
}

/// 남은 시간 안에서 한 번 쉰다. 시간이 다 됐으면 false. 취소되면 정리 시간 120ms만 남긴다.
fn wait_copy(backend: &mut impl PasteBackend, deadline: &mut Instant, cancel: &AtomicBool) -> bool {
    let now = backend.now();
    if cancel.load(Ordering::SeqCst) {
        *deadline = (*deadline).min(now + Duration::from_millis(120));
    }
    let remaining = deadline.saturating_duration_since(now);
    if remaining.is_zero() {
        return false;
    }
    backend.sleep_ms(remaining.as_millis().clamp(1, 5) as u32);
    backend.now() < *deadline
}

fn reject(reason: CopyReject) -> CopyFailure {
    match reason {
        CopyReject::Owner(owner) => {
            log::info!("복사 거절: {} (owner_pid={owner})", reason.reason());
        }
        CopyReject::OwnerlessBackground
        | CopyReject::OwnerlessNotItem
        | CopyReject::Busy
        | CopyReject::Unreadable => log::info!("복사 거절: {}", reason.reason()),
    }
    CopyFailure::Rejected(reason)
}

fn perform_write(backend: &mut impl PasteBackend, text: &str) -> Result<bool, String> {
    let (saved, saved_seq) = backend
        .save_with_sequence()
        .map_err(|error| error.to_string())?;
    backend
        .set_text(&saved, text, saved_seq)
        .map(|seq| seq.is_some())
        .map_err(|error| error.error)
}

pub struct PasteSelection {
    pub search: Option<(Arc<exile_core::search_strings::List>, usize)>,
    pub label: String,
    pub entry: Entry,
}

#[derive(Clone)]
pub struct WheelSession {
    pub selection: Arc<PasteSelection>,
    pub cursor: Cursor,
    pub epoch: Option<u32>,
}

impl WheelSession {
    pub(crate) fn step_search(
        &mut self,
        up: bool,
        context: exile_core::search_strings::EntryContext<'_>,
    ) -> Option<Result<String, TooLong>> {
        if self.selection.entry.visible(context)
            && let Some(text) = self.step(up)
        {
            return Some(text);
        }
        let (list, index) = self.selection.search.as_ref()?;
        let visible = |(_, entry): &(usize, &Entry)| entry.visible(context);
        let (index, entry) = if up {
            list.entries
                .iter()
                .enumerate()
                .take(*index)
                .rfind(visible)?
        } else {
            list.entries
                .iter()
                .enumerate()
                .skip(index + 1)
                .find(visible)?
        };
        self.cursor = entry.first();
        self.selection = Arc::new(PasteSelection {
            label: format!("{}/{}", list.name, entry.name),
            entry: entry.clone(),
            search: Some((Arc::clone(list), index)),
        });
        Some(self.selection.entry.render(self.cursor))
    }

    pub(crate) fn position(
        &self,
        context: exile_core::search_strings::EntryContext<'_>,
    ) -> Option<String> {
        let entry = &self.selection.entry;
        if !entry.visible(context) {
            return None;
        }
        let mut label = entry.name.clone();
        let mut scrollable = entry.scrollable();
        if let Some((list, index)) = &self.selection.search {
            let mut count = 0;
            let mut position = 0;
            for (index_in_list, entry) in list.entries.iter().enumerate() {
                if entry.visible(context) {
                    count += 1;
                    if index_in_list == *index {
                        position = count;
                    }
                }
            }
            if count > 1 {
                label.push_str(&format!(" {position}/{count}"));
                scrollable = true;
            }
        }
        if entry.scrollable() {
            label.push(' ');
            label.push_str(&entry.position_label(self.cursor));
        }
        scrollable.then_some(label)
    }

    pub fn step(&mut self, up: bool) -> Option<Result<String, TooLong>> {
        let entry = &self.selection.entry;
        let next = entry.wheel(self.cursor, up)?;
        self.cursor = next;
        Some(entry.render(next))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    #[test]
    fn unchanged_clipboard_is_not_logged_as_copied() {
        assert_eq!(
            outcome_kind(&PasteOutcome::Copied {
                id: 1,
                text: Some("아이템".into()),
            }),
            "Copied"
        );
        assert_eq!(
            outcome_kind(&PasteOutcome::Copied { id: 1, text: None }),
            "CopyEmpty"
        );
    }

    #[test]
    fn ownerless_text_must_look_like_a_kakao_item() {
        assert!(looks_like_kakao_item(
            "아이템 종류: 지도 조각\r\n아이템 희귀도: 일반\r\n의식 실낱\r\n--------\r\n중첩 개수: 1/100\r\n"
        ));
        assert!(!looks_like_kakao_item(
            "Item Class: Skill Gems\nRarity: Gem\nFireball\n--------\nLevel: 1"
        ));
        assert!(!looks_like_kakao_item(
            "아이템 종류: 지도 조각\n아이템 희귀도: 일반\n의식 실낱"
        ));
        assert!(!looks_like_kakao_item(
            "메모\n아이템 종류: 지도 조각\n아이템 희귀도: 일반\n의식 실낱\n--------"
        ));
        assert!(!looks_like_kakao_item("가격\n--------\n협상"));
    }

    #[test]
    fn chat_commands_report_pending_while_queued_and_sending() {
        struct ChannelChatBackend {
            gates: VecDeque<(mpsc::Sender<()>, mpsc::Receiver<()>)>,
        }

        impl PasteBackend for ChannelChatBackend {
            type Saved = ();

            fn wait_modifiers_released(&mut self, _: u32) -> bool {
                true
            }
            fn save_with_sequence(
                &mut self,
            ) -> Result<(Self::Saved, u32), clipboard::ClipboardError> {
                Ok(((), 1))
            }
            fn game_foreground(&mut self, _: u32) -> bool {
                true
            }
            fn set_text(
                &mut self,
                _: &Self::Saved,
                _: &str,
                _: u32,
            ) -> Result<Option<u32>, SetTextError> {
                Ok(Some(2))
            }
            fn send(&mut self, _: &[Step], _: &AtomicBool, _: u32, _: u32) -> (bool, SendRun) {
                unreachable!()
            }
            fn send_chat(
                &mut self,
                _: &[Step],
                _: &AtomicBool,
                _: u32,
                _: u32,
            ) -> (ChatRun, SendRun) {
                if let Some((entered, release)) = self.gates.pop_front() {
                    entered.send(()).unwrap();
                    let _ = release.recv();
                }
                (ChatRun::Sent, SendRun::Done)
            }
            fn sleep_ms(&mut self, _: u32) {}
            fn restore_if_unchanged(
                &mut self,
                _: &Self::Saved,
                _: &str,
                _: u32,
            ) -> Result<bool, clipboard::ClipboardError> {
                Ok(true)
            }
            fn send_copy(&mut self, _: &[Step], _: &AtomicBool, _: u32, _: u32) -> bool {
                unreachable!()
            }
            fn sequence(&mut self) -> u32 {
                2
            }
            fn read_text_if_public(
                &mut self,
                _: impl FnOnce(Option<u32>) -> bool,
            ) -> Option<(u32, Option<String>)> {
                unreachable!()
            }
            fn restore_if_sequence(
                &mut self,
                _: &Self::Saved,
                _: u32,
            ) -> Result<clipboard::Restore, clipboard::ClipboardError> {
                Ok(clipboard::Restore::Restored(None))
            }
        }

        let (entered1_tx, entered1_rx) = mpsc::channel();
        let (release1_tx, release1_rx) = mpsc::channel();
        let (entered2_tx, entered2_rx) = mpsc::channel();
        let (release2_tx, release2_rx) = mpsc::channel();
        let backend = ChannelChatBackend {
            gates: [(entered1_tx, release1_rx), (entered2_tx, release2_rx)].into(),
        };
        let (worker, _outcomes) = PasteWorker::start(backend, 0);
        let (release1_tx, release2_tx) = (release1_tx, release2_tx);
        let shared = Arc::clone(&worker.shared);
        worker.set_target(Some(1));
        assert!(!worker.has_pending());

        worker.submit_chat("/hideout".into());
        entered1_rx.recv_timeout(Duration::from_secs(10)).unwrap();
        worker.submit_chat("/dnd".into());
        assert!(worker.has_pending());
        assert_eq!(shared.lock().unwrap().pending, 2);

        release1_tx.send(()).unwrap();
        entered2_rx.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(worker.has_pending());
        assert_eq!(shared.lock().unwrap().pending, 1);

        release2_tx.send(()).unwrap();
        worker.stop();
        assert_eq!(shared.lock().unwrap().pending, 0);
    }
}
