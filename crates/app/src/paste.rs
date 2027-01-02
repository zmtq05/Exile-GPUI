use std::collections::VecDeque;
use std::sync::{
    Arc, Condvar, Mutex, MutexGuard, PoisonError,
    atomic::{AtomicBool, Ordering},
};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use exile_core::search_strings::{Cursor, Entry, TooLong};
use exile_core::state::safety::SafetyCounts;
#[cfg(windows)]
use exile_platform::game;
use exile_platform::{
    clipboard,
    send::{self, ChatRun, SendRun, Step},
};

use crate::session::{NoticeLevel, Session, UiNotice};

const PASTE_SETTLE_MS: u32 = 120;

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
    /// 후속 키 입력이나 클립보드 복원 오류. 취소돼도 복원 실패는 알린다.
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
    /// 클립보드를 이미 바꿨다면 원래 내용을 되돌렸는지. 바꾸기 전에 실패했으면 `None`.
    pub restored: Option<bool>,
}

pub trait PasteBackend: Send + 'static {
    type Saved: Send;
    fn wait_modifiers_released(&mut self, timeout_ms: u32) -> bool;
    /// 저장 내용과 같은 클립보드 열기 구간에서 저장하기 전과 뒤에 확보한 번호를 반환한다.
    fn save_with_sequence(&mut self) -> Result<(Self::Saved, [u32; 2]), clipboard::ClipboardError>;
    /// `pid` 게임 프로세스가 지금 전경 창을 가졌는지 확인한다.
    fn game_foreground(&mut self, pid: u32) -> bool;
    /// 개인정보라 원문을 보관하지 않았다. 복원에 성공해도 클립보드를 비울 뿐이다.
    fn is_private(&self, saved: &Self::Saved) -> bool;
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
    fn send(
        &mut self,
        steps: &[Step],
        cancel: &AtomicBool,
        pid: u32,
        seq: u32,
        current: &dyn Fn() -> bool,
    ) -> (bool, SendRun);
    /// 채팅 명령을 직접 입력하고 채팅창 열기와 제출 여부를 알린다.
    fn send_chat(
        &mut self,
        text: &str,
        delay: u32,
        cancel: &AtomicBool,
        pid: u32,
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
    ) -> Result<clipboard::Restore, clipboard::ClipboardError>;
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

    fn save_with_sequence(&mut self) -> Result<(Self::Saved, [u32; 2]), clipboard::ClipboardError> {
        clipboard::Saved::capture_between()
    }

    fn game_foreground(&mut self, pid: u32) -> bool {
        owns_foreground(pid)
    }

    fn is_private(&self, saved: &Self::Saved) -> bool {
        saved.private
    }

    fn set_text(
        &mut self,
        saved: &Self::Saved,
        text: &str,
        saved_seq: u32,
    ) -> Result<Option<u32>, SetTextError> {
        clipboard::set_private_text_if_sequence(saved, text, saved_seq).map_err(|error| {
            use clipboard::ClipboardError::*;
            SetTextError {
                published: error.text_was_published(),
                restored: match error {
                    RolledBack => Some(true),
                    Cleared | MutatedNotRestored | PublishedWrite => Some(false),
                    Open | Write | Read | TooLarge => None,
                },
                error: error.to_string(),
            }
        })
    }

    fn send(
        &mut self,
        steps: &[Step],
        cancel: &AtomicBool,
        pid: u32,
        seq: u32,
        current: &dyn Fn() -> bool,
    ) -> (bool, SendRun) {
        let _timer = clipboard::FineTimer::begin();
        send::run_paste(steps, cancel, || {
            owns_foreground(pid)
                && clipboard::sequence() == seq
                && !cancel.load(Ordering::SeqCst)
                && current()
        })
    }

    fn send_chat(
        &mut self,
        text: &str,
        delay: u32,
        cancel: &AtomicBool,
        pid: u32,
    ) -> (ChatRun, SendRun) {
        let _timer = clipboard::FineTimer::begin();
        send::run_chat(text, delay, cancel, || owns_foreground(pid))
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
    ) -> Result<clipboard::Restore, clipboard::ClipboardError> {
        clipboard::restore_if_unchanged(saved, ours, seq)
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

struct Job {
    request: Request,
    target: Option<u32>,
    wheel: bool,
    cancel: AtomicBool,
}

#[derive(Default)]
struct State {
    jobs: VecDeque<Arc<Job>>,
    unrestored_search: u32,
    closing: bool,
    purchase_area: u64,
    wheel_mode: Option<u32>,
    foreground: bool,
    target: Option<u32>,
    paste_delay_ms: u32,
    counts: SafetyCounts,
}

impl State {
    // 작업자가 직접 바꾼 번호만 이어받아 새로 복사한 내용을 지킨다.
    fn advance_writes(&mut self, from: &[u32], to: u32) {
        // 실행 중인 맨 앞 작업만 작업자와 공유한다.
        for job in self.jobs.iter_mut().skip(1).filter_map(Arc::get_mut) {
            if let Request::Write { seq, .. } = &mut job.request
                && from.contains(seq)
            {
                *seq = to;
            }
        }
    }

    fn cancel(&self, matches: impl Fn(&Job) -> bool) {
        for job in &self.jobs {
            if matches(job) {
                job.cancel.store(true, Ordering::SeqCst);
            }
        }
    }

    fn set_wheel_mode(&mut self, mode: Option<u32>) {
        if mode != self.wheel_mode {
            self.wheel_mode = mode;
            self.cancel(|job| job.wheel);
        }
    }
}

/// 잠근 채 패닉하는 코드는 없지만, `Drop`에서도 쓰므로 오염된 잠금에도 패닉하지 않는다.
fn lock(shared: &Mutex<State>) -> MutexGuard<'_, State> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn wheel_epoch_ended(active: u32, ended: u32) -> bool {
    ended.wrapping_sub(active) < (1 << 31)
}

enum Request {
    Paste {
        kind: PasteKind,
        text: String,
        current: Option<Box<dyn Fn() -> bool + Send + Sync>>,
    },
    Copy {
        id: u64,
        wait_ms: u32,
    },
    Write {
        text: String,
        label: &'static str,
        seq: u32,
    },
}

enum PasteKind {
    Search(u64),
    Purchase(u64),
    Chat,
}

impl PasteKind {
    fn for_selection(id: u64, purchase: bool) -> Self {
        if purchase {
            Self::Purchase(id)
        } else {
            Self::Search(id)
        }
    }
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
    ModifiersHeld,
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

pub struct PasteWorker {
    shared: Arc<Mutex<State>>,
    ready: Arc<Condvar>,
    worker: Mutex<Option<JoinHandle<()>>>,
    done: async_channel::Sender<PasteOutcome>,
}

impl PasteWorker {
    pub fn start(
        mut backend: impl PasteBackend,
        paste_delay_ms: u32,
    ) -> (PasteWorker, async_channel::Receiver<PasteOutcome>) {
        let shared = Arc::new(Mutex::new(State {
            foreground: true,
            paste_delay_ms,
            ..State::default()
        }));
        let ready = Arc::new(Condvar::new());
        let wake = ready.clone();
        let (done, outcomes) = async_channel::unbounded();
        let completion = done.clone();
        let worker_shared = Arc::clone(&shared);
        let worker = thread::spawn(move || {
            let mut state = lock(&worker_shared);
            loop {
                while state.jobs.is_empty() {
                    if state.closing {
                        return;
                    }
                    state = wake.wait(state).unwrap_or_else(PoisonError::into_inner);
                }
                let delay = state.paste_delay_ms;
                let Some(job) = state.jobs.front().cloned() else {
                    continue;
                };
                drop(state);
                let mut counts = SafetyCounts::default();
                process(
                    &mut backend,
                    &worker_shared,
                    &done,
                    &job,
                    delay,
                    &mut counts,
                );
                state = lock(&worker_shared);
                state.counts.add(counts);
                state.jobs.pop_front();
            }
        });
        (
            Self {
                shared,
                ready,
                worker: Mutex::new(Some(worker)),
                done: completion,
            },
            outcomes,
        )
    }

    pub fn submit(&self, req: PasteRequest) {
        self.enqueue_paste(PasteKind::Search(req.id), req.text, None);
    }

    pub fn submit_omni(
        &self,
        req: PasteRequest,
        purchase: bool,
        current: impl Fn() -> bool + Send + Sync + 'static,
    ) {
        self.enqueue(
            Request::Paste {
                kind: PasteKind::for_selection(req.id, purchase),
                text: req.text,
                current: Some(Box::new(current)),
            },
            None,
        );
    }

    pub fn submit_purchase(&self, req: PasteRequest) {
        self.enqueue_paste(PasteKind::Purchase(req.id), req.text, None);
    }

    pub fn submit_wheel(&self, req: PasteRequest, mode: u32, purchase: bool) {
        self.enqueue_paste(
            PasteKind::for_selection(req.id, purchase),
            req.text,
            Some(mode),
        );
    }

    pub fn cancel_wheel(&self, mode: u32) {
        let mut state = lock(&self.shared);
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
        self.enqueue(
            Request::Paste {
                kind,
                text,
                current: None,
            },
            wheel_mode,
        );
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
    /// 브라우저가 전경을 가져가도 써야 하므로 전경·대상 검사를 하지 않는다.
    /// 요청할 때 본 번호에서 작업자 외의 변경이 있으면 쓰지 않는다.
    pub fn write(&self, text: String, label: &'static str, seq: u32) {
        self.enqueue(Request::Write { text, label, seq }, None);
    }

    fn enqueue(&self, request: Request, wheel_mode: Option<u32>) {
        let mut state = lock(&self.shared);
        if state.closing || !self.is_running() {
            drop(state);
            log::error!("붙여넣기 작업자가 중단됐습니다");
            let error = String::from("클립보드 작업자가 중단되었습니다. 앱을 다시 시작하세요");
            let outcome = match request {
                Request::Paste {
                    kind: PasteKind::Search(id) | PasteKind::Purchase(id),
                    ..
                } => PasteOutcome::Failed { id, error },
                Request::Paste {
                    kind: PasteKind::Chat,
                    ..
                } => PasteOutcome::ChatFailed {
                    error,
                    elevation: None,
                },
                Request::Copy { id, .. } => PasteOutcome::CopyFailed { id, error },
                Request::Write { .. } => PasteOutcome::WriteFailed { error },
            };
            let _ = self.done.try_send(outcome);
            return;
        }
        if wheel_mode.is_some() {
            state.set_wheel_mode(wheel_mode);
        }
        let target = state.target;
        let game = !matches!(request, Request::Write { .. });
        let cancelled = game && (!state.foreground || target.is_none());
        state.jobs.push_back(Arc::new(Job {
            request,
            target,
            wheel: wheel_mode.is_some(),
            cancel: AtomicBool::new(cancelled),
        }));
        self.ready.notify_one();
    }

    pub fn has_pending(&self) -> bool {
        self.is_running() && !lock(&self.shared).jobs.is_empty()
    }

    /// 복원을 포기한 검색어는 작업이 끝나도 클립보드에 남을 수 있다.
    pub fn is_unrestored_search(&self, seq: u32) -> bool {
        seq != 0 && lock(&self.shared).unrestored_search == seq
    }

    fn is_running(&self) -> bool {
        self.worker
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .is_some_and(|worker| !worker.is_finished())
    }

    pub fn set_foreground(&self, on: bool) {
        let mut state = lock(&self.shared);
        state.foreground = on;
        if !on {
            state.cancel(|job| !matches!(job.request, Request::Write { .. }));
        }
    }

    /// 화면 전환으로 채팅 명령을 취소하면 게임의 채팅 입력란이 열린 채 남을 수 있다.
    pub fn cancel_view_requests(&self) {
        lock(&self.shared).cancel(|job| match &job.request {
            Request::Copy { .. } => true,
            Request::Paste { kind, .. } => match kind {
                PasteKind::Search(_) | PasteKind::Purchase(_) => true,
                PasteKind::Chat => false,
            },
            Request::Write { .. } => false,
        });
    }

    /// 지역이 바뀌면 이전 지역의 구매와 자동 검색을 취소한다.
    pub fn sync_purchase_area(&self, session: &Session) {
        let mut state = lock(&self.shared);
        if state.purchase_area != session.area_generation() {
            state.purchase_area = session.area_generation();
            state.cancel(|job| {
                matches!(
                    job.request,
                    Request::Paste {
                        kind: PasteKind::Purchase(_),
                        ..
                    } | Request::Paste {
                        current: Some(_),
                        ..
                    }
                )
            });
        }
    }

    /// 다음 요청부터 쓸 붙여넣기 지연.
    pub fn set_paste_delay_ms(&self, ms: u32) {
        lock(&self.shared).paste_delay_ms = ms;
    }

    /// 붙여넣을 게임 프로세스. 게임 연결 때 정하고 끊길 때 지운다.
    /// 제출 때의 대상을 요청에 묶으며 대상이 없으면 실행하지 않는다.
    pub fn set_target(&self, pid: Option<u32>) {
        let mut state = lock(&self.shared);
        if state.target != pid {
            state.set_wheel_mode(None);
        }
        state.target = pid;
    }

    pub(crate) fn request_stop(&self) -> Option<JoinHandle<()>> {
        self.set_foreground(false);
        lock(&self.shared).closing = true;
        self.ready.notify_one();
        self.worker
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }
    /// 게임 복사·붙여넣기를 취소하고, 조건부 복원과 대기 중인 문자열 쓰기가 끝날 때까지 기다린다.
    pub fn stop(self) -> SafetyCounts {
        let shared = Arc::clone(&self.shared);
        drop(self);
        std::mem::take(&mut lock(&shared).counts)
    }

    /// 끝난 요청에서 센 것을 꺼낸다.
    pub(crate) fn take_counts(&self) -> SafetyCounts {
        std::mem::take(&mut lock(&self.shared).counts)
    }
}

impl Drop for PasteWorker {
    fn drop(&mut self) {
        if let Some(worker) = self.request_stop()
            && worker.join().is_err()
        {
            log::error!("paste worker panicked");
        }
    }
}

/// 요청 하나를 처리하며 작업자와 나누는 상태와, 결과와 따로 알릴 경고.
struct Run<'a> {
    shared: &'a Mutex<State>,
    counts: &'a mut SafetyCounts,
    warning: Option<UiNotice>,
    publish_lost_clipboard: bool,
}

fn process(
    backend: &mut impl PasteBackend,
    shared: &Mutex<State>,
    done: &async_channel::Sender<PasteOutcome>,
    job: &Job,
    delay: u32,
    counts: &mut SafetyCounts,
) {
    let target = job.target;
    let cancel = &job.cancel;
    if let Request::Write { text, label, seq } = &job.request {
        let outcome = match perform_write(backend, shared, text, *seq) {
            Ok(Some(_)) => {
                log::info!("클립보드 쓰기 outcome=Written");
                PasteOutcome::Written { label }
            }
            Ok(None) => {
                log::info!("클립보드 쓰기 outcome=WriteSkipped");
                PasteOutcome::WriteSkipped { label }
            }
            Err(error) => {
                log::info!("클립보드 쓰기 outcome=WriteFailed");
                PasteOutcome::WriteFailed { error }
            }
        };
        let _ = done.send_blocking(outcome);
        return;
    }
    let mut run = Run {
        shared,
        counts,
        warning: None,
        publish_lost_clipboard: false,
    };
    let (operation, outcome) = match &job.request {
        Request::Paste {
            kind,
            text,
            current,
        } => {
            let (operation, result) = match kind {
                PasteKind::Search(_) | PasteKind::Purchase(_) => (
                    "붙여넣기",
                    perform(backend, text, target, delay, cancel, &mut run, &|| {
                        current.as_ref().is_none_or(|valid| valid())
                    }),
                ),
                PasteKind::Chat => (
                    crate::copy::feature::CHAT_COMMANDS,
                    perform_chat(backend, text, target, delay, cancel, &mut run)
                        .map(|warning| (false, warning)),
                ),
            };
            let cancelled = cancel.load(Ordering::SeqCst);
            let failure = match result {
                Ok((restored, warning)) => {
                    log::info!("{operation} outcome=Done");
                    if let PasteKind::Search(id) | PasteKind::Purchase(id) = kind {
                        let _ = done.send_blocking(PasteOutcome::Done { id: *id, restored });
                    }
                    if let Some(notice) = warning {
                        log::warn!("{operation} outcome=PostSendWarning");
                        let _ = done.send_blocking(PasteOutcome::PostSendWarning { notice });
                    }
                    return;
                }
                Err(failure)
                    if cancelled
                        && !matches!(
                            failure,
                            PasteFailure::Stranded { .. } | PasteFailure::InputBlocked
                        ) =>
                {
                    if run.publish_lost_clipboard
                        && let PasteFailure::Failed(error) = failure
                    {
                        run.warning = Some(restore_failed(&error));
                    }
                    PasteFailure::Cancelled
                }
                // 그사이 꺼진 게임의 권한은 새로 연결한 게임과 상관없다.
                Err(PasteFailure::InputBlocked) if lock(shared).target != target => {
                    PasteFailure::Cancelled
                }
                Err(PasteFailure::Stranded { blocked }) => PasteFailure::Stranded {
                    blocked: blocked && lock(shared).target == target,
                },
                Err(failure) => failure,
            };
            let outcome = match kind {
                PasteKind::Search(id) | PasteKind::Purchase(id) => match failure {
                    PasteFailure::Cancelled => PasteOutcome::Cancelled { id: *id },
                    PasteFailure::ModifiersHeld => PasteOutcome::ModifiersHeld { id: *id },
                    PasteFailure::Failed(error) => PasteOutcome::Failed { id: *id, error },
                    PasteFailure::InputBlocked => PasteOutcome::input_blocked(Some(*id)),
                    PasteFailure::Stranded { blocked: true } => {
                        PasteOutcome::input_blocked(Some(*id))
                    }
                    PasteFailure::Stranded { blocked: false } => PasteOutcome::Failed {
                        id: *id,
                        error: "붙여넣기가 중단됐습니다".into(),
                    },
                },
                PasteKind::Chat => match failure {
                    PasteFailure::Cancelled => {
                        log::info!("{operation} outcome=Cancelled");
                        return;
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
                        error: "채팅 명령 전송이 중단됐습니다. 채팅 입력란을 확인하세요".into(),
                        elevation: blocked.then(PasteOutcome::elevation_notice),
                    },
                    PasteFailure::InputBlocked => PasteOutcome::input_blocked(None),
                },
            };
            (operation, outcome)
        }
        Request::Copy { id, wait_ms } => {
            let result = perform_copy(backend, target, *wait_ms, cancel, &mut run);
            let outcome = match (cancel.load(Ordering::SeqCst), result) {
                (true, _) | (_, Err(CopyFailure::Cancelled)) => {
                    PasteOutcome::CopyCancelled { id: *id }
                }
                (false, Ok(text)) => PasteOutcome::Copied { id: *id, text },
                (false, Err(CopyFailure::ModifiersHeld)) => PasteOutcome::CopyFailed {
                    id: *id,
                    error: "수정키를 모두 떼고 다시 누르세요".into(),
                },
                (false, Err(CopyFailure::Clipboard(error))) => PasteOutcome::CopyFailed {
                    id: *id,
                    error: error.to_string(),
                },
                (false, Err(CopyFailure::Rejected(reject))) => PasteOutcome::CopyFailed {
                    id: *id,
                    error: reject.notice(),
                },
            };
            (crate::copy::action::COPY, outcome)
        }
        Request::Write { .. } => return,
    };
    let kind = outcome_kind(&outcome);
    log::info!("{operation} outcome={kind}");
    let _ = done.send_blocking(outcome);
    if let Some(notice) = run.warning {
        let _ = done.send_blocking(PasteOutcome::PostSendWarning { notice });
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

fn wait_for_modifiers<E>(
    backend: &mut impl PasteBackend,
    cancel: &AtomicBool,
    cancelled: E,
    held: E,
) -> Result<(), E> {
    if cancel.load(Ordering::SeqCst) {
        return Err(cancelled);
    }
    let released = backend.wait_modifiers_released(500);
    if cancel.load(Ordering::SeqCst) {
        return Err(cancelled);
    }
    if !released {
        return Err(held);
    }
    Ok(())
}

fn save_clipboard<B: PasteBackend>(
    backend: &mut B,
    shared: &Mutex<State>,
) -> Result<(B::Saved, [u32; 2]), clipboard::ClipboardError> {
    let (saved, [opened, saved_seq]) = backend.save_with_sequence()?;
    lock(shared).advance_writes(&[opened], saved_seq);
    Ok((saved, [opened, saved_seq]))
}

fn publish_text<B: PasteBackend>(
    backend: &mut B,
    shared: &Mutex<State>,
    saved: &B::Saved,
    text: &str,
    saved_seq: u32,
) -> Result<Option<u32>, SetTextError> {
    let published = backend.set_text(saved, text, saved_seq)?;
    if let Some(next) = published {
        lock(shared).advance_writes(&[saved_seq], next);
    }
    Ok(published)
}

fn publish<B: PasteBackend>(
    backend: &mut B,
    text: &str,
    target: Option<u32>,
    cancel: &AtomicBool,
    run: &mut Run<'_>,
) -> Result<(B::Saved, u32, u32), PasteFailure> {
    wait_for_modifiers(
        backend,
        cancel,
        PasteFailure::Cancelled,
        PasteFailure::ModifiersHeld,
    )?;
    let (saved, [_, saved_seq]) = save_clipboard(backend, run.shared)
        .map_err(|error| PasteFailure::Failed(error.to_string()))?;
    let Some(pid) =
        target.filter(|&pid| !cancel.load(Ordering::SeqCst) && backend.game_foreground(pid))
    else {
        return Err(PasteFailure::Cancelled);
    };
    match publish_text(backend, run.shared, &saved, text, saved_seq) {
        Ok(Some(seq)) => Ok((saved, seq, pid)),
        Ok(None) => Err(PasteFailure::Cancelled),
        Err(error) => {
            if let Some(restored) = error.restored {
                run.counts.clipboard_borrowed += 1;
                run.counts.clipboard_not_restored += u64::from(!restored);
                run.publish_lost_clipboard = !restored;
            }
            if error.published {
                backend.sleep_ms(PASTE_SETTLE_MS);
            }
            Err(PasteFailure::Failed(error.error))
        }
    }
}

fn perform(
    backend: &mut impl PasteBackend,
    text: &str,
    target: Option<u32>,
    delay: u32,
    cancel: &AtomicBool,
    run: &mut Run<'_>,
    current: &dyn Fn() -> bool,
) -> Result<(bool, Option<UiNotice>), PasteFailure> {
    if !current() {
        return Err(PasteFailure::Cancelled);
    }
    let (saved, seq, pid) = publish(backend, text, target, cancel, run)?;
    let (delivered, sent) = if cancel.load(Ordering::SeqCst) {
        (false, SendRun::Stopped)
    } else {
        let sent = backend.send(&send::paste_steps(delay), cancel, pid, seq, current);
        count_send(backend, pid, run.counts);
        sent
    };
    backend.sleep_ms(PASTE_SETTLE_MS);
    let restored = retry_restore(backend, &saved, run, &[seq], |backend| {
        backend.restore_if_unchanged(&saved, text, seq)
    })
    .map_err(|error| error.to_string());
    if !matches!(restored, Ok(true)) {
        lock(run.shared).unrestored_search = seq;
    }
    if delivered {
        let warning = post_send_warning(
            "붙여넣기",
            sent,
            restored.as_ref().err().map(String::as_str),
        );
        return Ok((restored.unwrap_or(false), warning));
    }
    if let Err(error) = restored {
        run.warning = Some(restore_failed(&error));
    }
    Err(send_failure(sent))
}

fn send_failure(sent: SendRun) -> PasteFailure {
    if sent == SendRun::Blocked {
        PasteFailure::InputBlocked
    } else {
        PasteFailure::Failed("키 송신에 실패했습니다".into())
    }
}

fn restore_failed(error: &str) -> UiNotice {
    log::warn!("클립보드 복원 실패: {error}");
    UiNotice::new(
        "post-send",
        crate::copy::notice::RESTORE_FAILED,
        NoticeLevel::Error,
    )
}

fn perform_chat(
    backend: &mut impl PasteBackend,
    text: &str,
    target: Option<u32>,
    delay: u32,
    cancel: &AtomicBool,
    run: &mut Run<'_>,
) -> Result<Option<UiNotice>, PasteFailure> {
    wait_for_modifiers(
        backend,
        cancel,
        PasteFailure::Cancelled,
        PasteFailure::ModifiersHeld,
    )?;
    let Some(pid) = target.filter(|&pid| backend.game_foreground(pid)) else {
        return Err(PasteFailure::Cancelled);
    };
    let (chat, sent) = backend.send_chat(text, delay, cancel, pid);
    count_send(backend, pid, run.counts);
    match chat {
        ChatRun::Sent => Ok(post_send_warning(
            crate::copy::feature::CHAT_COMMANDS,
            sent,
            None,
        )),
        ChatRun::Stranded => {
            // 다음 명령의 첫 Enter가 열린 채팅 입력란을 전송하지 않도록 한다.
            lock(run.shared).cancel(|job| !matches!(job.request, Request::Write { .. }));
            Err(PasteFailure::Stranded {
                blocked: sent == SendRun::Blocked,
            })
        }
        ChatRun::Untouched => Err(send_failure(sent)),
    }
}

fn count_send(backend: &mut impl PasteBackend, pid: u32, counts: &mut SafetyCounts) {
    counts.sends += 1;
    counts.sends_focus_changed += u64::from(!backend.game_foreground(pid));
}

fn retry_restore<B: PasteBackend>(
    backend: &mut B,
    saved: &B::Saved,
    run: &mut Run<'_>,
    from: &[u32],
    mut restore: impl FnMut(&mut B) -> Result<clipboard::Restore, clipboard::ClipboardError>,
) -> Result<bool, clipboard::ClipboardError> {
    let mut result = restore(backend);
    for delay in clipboard::RECOVERY_DELAYS_MS {
        if !matches!(result, Err(clipboard::ClipboardError::Open)) {
            break;
        }
        backend.sleep_ms(delay);
        result = restore(backend);
    }
    if let Ok(clipboard::Restore::Restored(Some(next))) = result {
        lock(run.shared).advance_writes(from, next);
    }
    let result = result.map(clipboard::Restore::is_restored);
    run.counts.clipboard_borrowed += 1;
    let lost = result.map_or(true, |restored| restored && backend.is_private(saved));
    run.counts.clipboard_not_restored += u64::from(lost);
    result
}

fn post_send_warning(
    operation: &str,
    sent: SendRun,
    restore_error: Option<&str>,
) -> Option<UiNotice> {
    let input = match sent {
        SendRun::Done => None,
        SendRun::Stopped => Some("후속 키 입력이 중단됐습니다"),
        SendRun::Blocked => Some("후속 키 입력이 차단됐습니다"),
    };
    let details = match (input, restore_error) {
        (None, None) => return None,
        (Some(input), None) => input.into(),
        (None, Some(error)) => format!("클립보드 복원 실패: {error}"),
        (Some(input), Some(error)) => format!("{input}. 클립보드 복원 실패: {error}"),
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
    wait_ms: u32,
    cancel: &AtomicBool,
    run: &mut Run<'_>,
) -> Result<Option<String>, CopyFailure> {
    wait_for_modifiers(
        backend,
        cancel,
        CopyFailure::Cancelled,
        CopyFailure::ModifiersHeld,
    )?;
    let (saved, [_, seq0]) = save_clipboard(backend, run.shared).map_err(CopyFailure::Clipboard)?;
    let Some(pid) =
        target.filter(|&pid| !cancel.load(Ordering::SeqCst) && backend.game_foreground(pid))
    else {
        return Err(CopyFailure::Cancelled);
    };
    if seq0 == 0 || backend.sequence() != seq0 {
        return Err(CopyFailure::Cancelled);
    }
    let sent = backend.send_copy(&send::copy_steps(), cancel, pid, seq0);
    count_send(backend, pid, run.counts);
    if !sent {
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
    // 복원 번호를 확인한 뒤에만 Ctrl+C 전후에 들어온 쓰기를 모두 이어 간다.
    // Ctrl+C 뒤 요청이 취소되거나 글을 읽지 못해도 복원 실패는 따로 알린다.
    if let Err(error) = retry_restore(backend, &saved, run, &[seq0, seq], |backend| {
        backend.restore_if_sequence(&saved, seq)
    }) {
        log::warn!("복사 클립보드를 복원하지 못했습니다: {error}");
        run.warning = post_send_warning(
            crate::copy::action::COPY,
            SendRun::Done,
            Some(&error.to_string()),
        );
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

fn perform_write(
    backend: &mut impl PasteBackend,
    shared: &Mutex<State>,
    text: &str,
    expected: u32,
) -> Result<Option<u32>, String> {
    let (saved, [opened, saved_seq]) =
        save_clipboard(backend, shared).map_err(|error| error.to_string())?;
    if expected == 0 || expected != opened {
        return Ok(None);
    }
    publish_text(backend, shared, &saved, text, saved_seq).map_err(|error| error.error)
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

/// `from` 다음으로 휠이 갈 항목. 목록의 끝을 지나 돌지만 `from`으로는 돌아오지 않는다.
fn next_visible(
    entries: &[Entry],
    from: usize,
    up: bool,
    context: exile_core::search_strings::EntryContext<'_>,
) -> Option<usize> {
    let len = entries.len();
    (1..len)
        .map(|step| (from + if up { len - step } else { step }) % len)
        .find(|&index| entries[index].visible(context))
}

impl WheelSession {
    /// 휠 한 칸. 항목의 끝에서 보이는 다음 항목으로 넘어가고, 그런 항목이 없으면 항목 안에서 돈다.
    pub(crate) fn step_search(
        &mut self,
        up: bool,
        context: exile_core::search_strings::EntryContext<'_>,
    ) -> Option<Result<String, TooLong>> {
        let visible = self.selection.entry.visible(context);
        if visible && let Some(text) = self.step(up) {
            return Some(text);
        }
        if let Some((list, index)) = &self.selection.search
            && let Some(next) = next_visible(&list.entries, *index, up, context)
        {
            let entry = &list.entries[next];
            self.cursor = if up { entry.far_end(up) } else { entry.first() };
            self.selection = Arc::new(PasteSelection {
                label: format!("{}/{}", list.name, entry.name),
                entry: entry.clone(),
                search: Some((Arc::clone(list), next)),
            });
        } else if visible && self.selection.entry.scrollable() {
            self.cursor = self.selection.entry.far_end(up);
        } else {
            return None;
        }
        Some(self.selection.entry.render(self.cursor))
    }

    pub(crate) fn position(
        &self,
        context: exile_core::search_strings::EntryContext<'_>,
    ) -> Option<String> {
        let entry = &self.selection.entry;
        let (position, count) = match &self.selection.search {
            Some((list, index)) => list.wheel_position(*index, context)?,
            None if entry.visible(context) && entry.scrollable() => (1, 1),
            None => return None,
        };
        let mut label = entry.name.clone();
        if count > 1 {
            label.push_str(&format!(" {position}/{count}"));
        }
        if entry.scrollable() {
            label.push(' ');
            label.push_str(&entry.position_label(self.cursor));
        }
        Some(label)
    }

    pub fn step(&mut self, up: bool) -> Option<Result<String, TooLong>> {
        let entry = &self.selection.entry;
        let next = entry.wheel(self.cursor, up)?;
        self.cursor = next;
        Some(entry.render(next))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use exile_core::search_strings::{EntryContext, SearchStrings};
    use std::sync::mpsc;

    const LOW: EntryContext<'static> = EntryContext {
        level: Some(1),
        current_town: None,
        previous_area: None,
    };

    /// `start`번 항목을 붙여넣은 뒤 휠을 돌려 나온 글을 순서대로 모은다.
    fn roll(entries: &str, list_id: &str, start: usize, up: bool, turns: usize) -> Vec<String> {
        let source = format!("[[list]]\nid = '{list_id}'\nname = '목록'\n{entries}");
        let search = SearchStrings::parse(std::path::Path::new("search_strings.toml"), &source)
            .unwrap_or_else(|error| panic!("{}", error.message));
        let mut paste = crate::omni::PasteState::default();
        paste.pick(LOW, &search, list_id, start).unwrap().unwrap();
        let mut session = paste.last_snapshot();
        (0..turns)
            .map_while(|_| session.step_search(up, LOW).map(Result::unwrap))
            .collect()
    }

    const TWO: &str = "[[list.entry]]
name = '첫째'
strings = ['a1', ' ', 'a2']
[[list.entry]]
name = '빈 항목'
strings = ['']
[[list.entry]]
name = '숨은 항목'
strings = ['hidden']
[[list.entry.when]]
level = { min = 50 }
[[list.entry]]
name = '둘째'
strings = ['b1', 'b2']
";
    const RANGE: &str = "[[list.entry]]
name = '숫자'
template = 'n{n}'
n = { start = 2, min = 1, max = 3 }
";
    const ONE: &str = "[[list.entry]]
name = '하나'
strings = ['only']
";

    #[test]
    fn wheel_position_counts_only_visible_siblings_outside_universal() {
        let source = format!("[[list]]\nid = 'vendor'\nname = '목록'\n{ONE}{TWO}");
        let mut search =
            SearchStrings::parse(std::path::Path::new("search_strings.toml"), &source).unwrap();
        let list = &mut search.lists[0];
        assert_eq!(list.wheel_position(0, LOW), Some((1, 3)));
        assert_eq!(list.wheel_position(2, LOW), None);
        assert_eq!(list.wheel_position(3, LOW), None);
        assert_eq!(list.wheel_position(4, LOW), Some((3, 3)));

        list.entries.retain(|entry| entry.when.is_empty());
        list.id = "universal".into();
        assert_eq!(list.wheel_position(0, LOW), None);
        assert_eq!(list.wheel_position(1, LOW), Some((1, 1)));
        list.enabled = false;
        assert_eq!(list.wheel_position(1, LOW), None);
    }

    #[test]
    fn wheel_goes_round_over_the_visible_entries_both_ways() {
        assert_eq!(
            roll(TWO, "vendor", 0, false, 5),
            ["a2", "b1", "b2", "a1", "a2"]
        );
        assert_eq!(
            roll(TWO, "vendor", 0, true, 5),
            ["b2", "b1", "a2", "a1", "b2"]
        );
        // 숨은 항목은 조건이 맞지 않는 동안 건너뛴다.
        assert_eq!(roll(TWO, "vendor", 3, false, 2), ["b2", "a1"]);
    }

    #[test]
    fn wheel_leaves_a_number_range_at_either_end_and_enters_it_from_the_far_end() {
        let mixed = format!("{RANGE}{ONE}");
        // 아래로는 1에서, 위로는 3에서 범위를 벗어난다. 아래로 들어오면 정한 시작 값부터 본다.
        assert_eq!(
            roll(&mixed, "vendor", 0, false, 5),
            ["n1", "only", "n2", "n1", "only"]
        );
        assert_eq!(
            roll(&mixed, "vendor", 0, true, 6),
            ["n3", "only", "n1", "n2", "n3", "only"]
        );
    }

    #[test]
    fn wheel_goes_round_inside_the_only_visible_entry_and_inside_universal() {
        let hidden = TWO.replace(
            "name = '둘째'\nstrings = ['b1', 'b2']",
            "name = '끔'\nstrings = ['']",
        );
        for (entries, list_id) in [(hidden.as_str(), "vendor"), (TWO, "universal")] {
            let entries = if list_id == "universal" {
                // 범용에는 조건을 쓸 수 없다.
                entries.replace("[[list.entry.when]]\nlevel = { min = 50 }\n", "")
            } else {
                entries.to_owned()
            };
            assert_eq!(
                roll(&entries, list_id, 0, false, 3),
                ["a2", "a1", "a2"],
                "{list_id}"
            );
            assert_eq!(
                roll(&entries, list_id, 0, true, 3),
                ["a2", "a1", "a2"],
                "{list_id}"
            );
        }
        for list_id in ["vendor", "universal"] {
            assert_eq!(roll(RANGE, list_id, 0, false, 4), ["n1", "n3", "n2", "n1"]);
            assert_eq!(roll(RANGE, list_id, 0, true, 4), ["n3", "n1", "n2", "n3"]);
        }
    }

    #[test]
    fn wheel_does_nothing_for_a_single_string_or_number() {
        let fixed = "[[list.entry]]\nname = '고정'\ntemplate = 'n{n}'\nn = { start = 2, min = 2, max = 2 }\n";
        for (entries, list_id) in [
            (ONE, "vendor"),
            (ONE, "universal"),
            (fixed, "vendor"),
            (fixed, "universal"),
        ] {
            for up in [false, true] {
                assert!(
                    roll(entries, list_id, 0, up, 1).is_empty(),
                    "{list_id} {up}"
                );
            }
        }
    }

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

    /// 채팅 명령을 보낼 때마다 문 하나를 기다린다.
    pub(crate) struct ChannelChatBackend {
        pub(crate) gates: VecDeque<(mpsc::Sender<()>, mpsc::Receiver<()>)>,
    }

    impl PasteBackend for ChannelChatBackend {
        type Saved = ();

        fn wait_modifiers_released(&mut self, _: u32) -> bool {
            true
        }
        fn save_with_sequence(
            &mut self,
        ) -> Result<(Self::Saved, [u32; 2]), clipboard::ClipboardError> {
            Ok(((), [1; 2]))
        }
        fn game_foreground(&mut self, _: u32) -> bool {
            true
        }
        fn is_private(&self, (): &Self::Saved) -> bool {
            false
        }
        fn set_text(
            &mut self,
            _: &Self::Saved,
            _: &str,
            _: u32,
        ) -> Result<Option<u32>, SetTextError> {
            Ok(Some(2))
        }
        fn send(
            &mut self,
            _: &[Step],
            _: &AtomicBool,
            _: u32,
            _: u32,
            _: &dyn Fn() -> bool,
        ) -> (bool, SendRun) {
            (true, SendRun::Done)
        }
        fn send_chat(&mut self, _: &str, _: u32, _: &AtomicBool, _: u32) -> (ChatRun, SendRun) {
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
        ) -> Result<clipboard::Restore, clipboard::ClipboardError> {
            Ok(clipboard::Restore::Restored(None))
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

    #[test]
    fn chat_commands_report_pending_while_queued_and_sending() {
        let (entered1_tx, entered1_rx) = mpsc::channel();
        let (release1_tx, release1_rx) = mpsc::channel();
        let (entered2_tx, entered2_rx) = mpsc::channel();
        let (release2_tx, release2_rx) = mpsc::channel();
        let backend = ChannelChatBackend {
            gates: [
                (entered1_tx, release1_rx),
                (entered2_tx, release2_rx),
                (mpsc::channel().0, mpsc::channel().1),
            ]
            .into(),
        };
        let (worker, outcomes) = PasteWorker::start(backend, 0);
        let (release1_tx, release2_tx) = (release1_tx, release2_tx);
        worker.set_target(Some(1));
        assert!(!worker.has_pending());

        worker.submit_chat("/hideout".into());
        entered1_rx.recv_timeout(Duration::from_secs(10)).unwrap();
        worker.submit_chat("/dnd".into());
        assert!(worker.has_pending());

        release1_tx.send(()).unwrap();
        entered2_rx.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(worker.has_pending());

        release2_tx.send(()).unwrap();
        // 세 번째 작업은 받는 쪽이 없는 신호를 보내다 패닉한다. 죽은 작업자는 재시작을 막지 않는다.
        worker.submit_chat("/exit".into());
        while worker.is_running() {
            thread::yield_now();
        }
        assert!(!worker.has_pending());
        worker.submit_chat("/exit".into());
        assert!(matches!(
            outcomes.try_recv(),
            Ok(PasteOutcome::ChatFailed { .. })
        ));
        worker.stop();
    }
}
