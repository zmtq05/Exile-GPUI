use std::{
    collections::BTreeMap,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};

use exile_app::omni::{Fallback, MenuEffect, MenuState, OmniContext, PasteState, TemplateCache};
use exile_app::paste::{
    PasteBackend, PasteOutcome, PasteRequest, PasteSelection, PasteWorker, SetTextError,
    WheelSession,
};
use exile_app::{
    session::{NoticeLevel, Session, UiNotice},
    slots::SlotBank,
};
use exile_core::{
    datapack::DataPack,
    game::Game,
    guide::{guide_files_in, read_guide_files},
    input::{ActionPhase, OmniProfile},
    log::LogEvent,
    search_strings::{Entry, EntryBody, NumberRange, SearchStrings},
    settings::Settings,
    state::safety::SafetyCounts,
};
use exile_platform::clipboard::{ClipboardError, Restore};
use exile_platform::send::{ChatRun, SendRun, Step, chat_steps, copy_steps, paste_steps};
use gpui::scheduler::{TestRuntime, TestSchedulerConfig};

#[derive(Debug, PartialEq)]
enum Call {
    Wait(u32),
    Save,
    Foreground(u32),
    Set(String),
    Send(Vec<Step>, u32),
    Chat(Vec<Step>, u32),
    Sleep(u32),
    Restore(String),
    Copy(Vec<Step>, u32),
    Sequence(u32),
    ReadPublic,
    RestoreBusy(u32),
    RestoreSequence(u32, Restore),
}

const GAME: u32 = 4242;

struct Fake {
    calls: Arc<Mutex<Vec<Call>>>,
    modifiers: bool,
    modifiers_blocked: Option<(mpsc::Sender<()>, mpsc::Receiver<()>)>,
    save_error: Option<ClipboardError>,
    set_error: Option<&'static str>,
    post_publish_error: bool,
    set_blocked: Option<(mpsc::Sender<()>, mpsc::Receiver<()>)>,
    send_run: (bool, SendRun),
    restored: Result<bool, ClipboardError>,
    restore_busy: u32,
    replace_while_restore_busy: bool,
    blocked: Option<(mpsc::Sender<()>, mpsc::Receiver<()>)>,
    sleep_blocked: Option<(mpsc::Sender<()>, mpsc::Receiver<()>)>,
    until_cancelled: bool,
    cancel_seen: Arc<AtomicBool>,
    game_foreground: Arc<AtomicBool>,
    sequence: u32,
    clipboard: Arc<Mutex<Option<&'static str>>>,
    copied: Option<&'static str>,
    copy_sends: bool,
    private_copy: bool,
    replace_after_read: bool,
    sequence_at_read: Option<u32>,
    cancel_after_copy: bool,
    background_after_copy: bool,
    read_busy: u32,
    owner: Option<u32>,
    foreign_before_read: bool,
    image: Arc<Mutex<Option<Vec<u8>>>>,
    privacy_mark: Arc<AtomicBool>,
    private_saved: bool,
    set_restored: Option<bool>,
    now: std::time::Instant,
    rendered_on_save: u32,
    replace_after_save: bool,
    replace_after_publish: bool,
    replace_after_sleep: bool,
    chat_run: (ChatRun, SendRun),
}
impl Fake {
    fn new() -> Self {
        Self {
            calls: Arc::default(),
            modifiers: true,
            modifiers_blocked: None,
            save_error: None,
            set_error: None,
            send_run: (true, SendRun::Done),
            restored: Ok(true),
            restore_busy: 0,
            replace_while_restore_busy: false,
            blocked: None,
            sleep_blocked: None,
            until_cancelled: false,
            cancel_seen: Arc::default(),
            post_publish_error: false,
            set_blocked: None,
            game_foreground: Arc::new(AtomicBool::new(true)),
            sequence: 5,
            clipboard: Arc::new(Mutex::new(Some("previous"))),
            copied: Some("item"),
            copy_sends: true,
            private_copy: false,
            replace_after_read: false,
            sequence_at_read: None,
            cancel_after_copy: false,
            background_after_copy: false,
            read_busy: 0,
            owner: Some(GAME),
            foreign_before_read: false,
            image: Arc::default(),
            privacy_mark: Arc::default(),
            private_saved: false,
            set_restored: None,
            now: TestRuntime::new(TestSchedulerConfig::with_seed(0))
                .scheduler()
                .background()
                .now(),
            rendered_on_save: 0,
            replace_after_save: false,
            replace_after_publish: false,
            replace_after_sleep: false,
            chat_run: (ChatRun::Sent, SendRun::Done),
        }
    }
    fn record(&self, call: Call) {
        self.calls.lock().unwrap().push(call);
    }
}
impl PasteBackend for Fake {
    type Saved = Option<&'static str>;
    fn wait_modifiers_released(&mut self, ms: u32) -> bool {
        self.record(Call::Wait(ms));
        if let Some((entered, release)) = self.modifiers_blocked.take() {
            entered.send(()).unwrap();
            release.recv_timeout(Duration::from_secs(10)).unwrap();
        }
        self.modifiers
    }
    fn save_with_sequence(&mut self) -> Result<(Self::Saved, [u32; 2]), ClipboardError> {
        self.record(Call::Save);
        if let Some(error) = self.save_error {
            Err(error)
        } else {
            let saved = *self.clipboard.lock().unwrap();
            let opened = self.sequence;
            self.sequence += std::mem::take(&mut self.rendered_on_save);
            let seq = [opened, self.sequence];
            if self.replace_after_save {
                *self.clipboard.lock().unwrap() = Some("new user copy");
                self.sequence = 7;
            }
            Ok((saved, seq))
        }
    }
    fn game_foreground(&mut self, pid: u32) -> bool {
        self.record(Call::Foreground(pid));
        self.game_foreground.load(Ordering::SeqCst)
    }
    fn is_private(&self, _: &Self::Saved) -> bool {
        self.private_saved
    }
    fn set_text(
        &mut self,
        _: &Self::Saved,
        text: &str,
        saved_seq: u32,
    ) -> Result<Option<u32>, SetTextError> {
        if let Some((entered, release)) = self.set_blocked.take() {
            entered.send(()).unwrap();
            release.recv_timeout(Duration::from_secs(10)).unwrap();
        }
        if saved_seq == 0 || self.sequence != saved_seq {
            return Ok(None);
        }
        self.record(Call::Set(text.into()));
        if let Some(error) = self
            .set_error
            .or(self.post_publish_error.then_some("set failed"))
        {
            Err(SetTextError {
                error: error.into(),
                published: self.post_publish_error,
                restored: self.set_restored,
            })
        } else {
            self.sequence += 1;
            let published = self.sequence;
            *self.clipboard.lock().unwrap() = Some("published text");
            if self.replace_after_publish {
                *self.clipboard.lock().unwrap() = Some("new user copy");
                self.sequence += 1;
            }
            Ok(Some(published))
        }
    }
    fn send(
        &mut self,
        steps: &[Step],
        cancel: &AtomicBool,
        pid: u32,
        seq: u32,
        current: &dyn Fn() -> bool,
    ) -> (bool, SendRun) {
        self.record(Call::Send(steps.to_vec(), pid));
        if let Some((entered, release)) = self.blocked.take() {
            entered.send(()).unwrap();
            release.recv_timeout(Duration::from_secs(10)).unwrap();
        }
        let start = std::time::Instant::now();
        while self.until_cancelled && !cancel.load(Ordering::SeqCst) {
            assert!(start.elapsed() < Duration::from_secs(10), "취소되지 않음");
            std::thread::yield_now();
        }
        if !self.game_foreground.load(Ordering::SeqCst) || self.sequence != seq || !current() {
            cancel.store(true, Ordering::SeqCst);
        }
        let cancelled = cancel.load(Ordering::SeqCst);
        self.cancel_seen.store(cancelled, Ordering::SeqCst);
        if cancelled {
            (false, SendRun::Stopped)
        } else {
            self.send_run
        }
    }
    fn send_chat(
        &mut self,
        steps: &[Step],
        cancel: &AtomicBool,
        pid: u32,
        _: u32,
    ) -> (ChatRun, SendRun) {
        self.record(Call::Chat(steps.to_vec(), pid));
        if let Some((entered, release)) = self.blocked.take() {
            entered.send(()).unwrap();
            release.recv_timeout(Duration::from_secs(10)).unwrap();
        }
        self.cancel_seen
            .store(cancel.load(Ordering::SeqCst), Ordering::SeqCst);
        self.chat_run
    }
    fn now(&self) -> std::time::Instant {
        self.now
    }
    fn sleep_ms(&mut self, ms: u32) {
        self.record(Call::Sleep(ms));
        if let Some((entered, release)) = self.sleep_blocked.take() {
            entered.send(()).unwrap();
            release.recv_timeout(Duration::from_secs(10)).unwrap();
        }
        self.now += Duration::from_millis(u64::from(ms));
        if std::mem::take(&mut self.replace_after_sleep) {
            self.now += Duration::from_millis(150);
            *self.clipboard.lock().unwrap() = Some("new user copy");
            self.sequence = 7;
        }
    }
    fn restore_if_unchanged(
        &mut self,
        saved: &Self::Saved,
        ours: &str,
        seq: u32,
    ) -> Result<Restore, ClipboardError> {
        self.record(Call::Restore(ours.into()));
        if self.restore_busy > 0 {
            self.restore_busy -= 1;
            if std::mem::take(&mut self.replace_while_restore_busy) {
                *self.clipboard.lock().unwrap() = Some("new user copy");
                self.sequence += 1;
            }
            return Err(ClipboardError::Open);
        }
        if self.sequence != seq || !self.restored? {
            return Ok(Restore::Skipped);
        }
        *self.clipboard.lock().unwrap() = *saved;
        self.sequence += 1;
        Ok(Restore::Restored(Some(self.sequence)))
    }

    fn send_copy(&mut self, steps: &[Step], cancel: &AtomicBool, pid: u32, seq: u32) -> bool {
        if !self.copy_sends || self.sequence != seq {
            return false;
        }
        if cancel.load(Ordering::SeqCst) {
            return false;
        }
        self.record(Call::Copy(steps.to_vec(), pid));
        if let Some(text) = self.copied {
            *self.clipboard.lock().unwrap() = Some(text);
            self.sequence += 1;
        }
        if self.copied.is_none() && self.foreign_before_read {
            self.sequence = 7;
        }
        if self.cancel_after_copy {
            cancel.store(true, Ordering::SeqCst);
        }
        if self.background_after_copy {
            self.game_foreground.store(false, Ordering::SeqCst);
        }
        true
    }

    fn sequence(&mut self) -> u32 {
        self.record(Call::Sequence(self.sequence));
        self.sequence
    }

    fn read_text_if_public(
        &mut self,
        accept: impl FnOnce(Option<u32>) -> bool,
    ) -> Option<(u32, Option<String>)> {
        if self.read_busy > 0 {
            // 클립보드를 열지 못했다: 소유자를 확인하기 전에 None.
            self.read_busy -= 1;
            return None;
        }
        if self.foreign_before_read {
            self.sequence = 7;
            *self.clipboard.lock().unwrap() = self
                .image
                .lock()
                .unwrap()
                .is_none()
                .then_some("replacement");
        }
        if !accept(self.owner) {
            return None;
        }
        // read_text_with_sequence: 소유 창이 없는 비공개 내용은 읽지 않고 None.
        if self.owner.is_none() && self.private_copy {
            return None;
        }
        self.record(Call::ReadPublic);
        let mut clipboard = self.clipboard.lock().unwrap();
        self.sequence = self.sequence_at_read.unwrap_or(self.sequence);
        let seq = self.sequence;
        let text = if self.private_copy {
            None
        } else {
            clipboard.map(str::to_owned)
        };
        if self.replace_after_read {
            *clipboard = Some("new user copy");
            self.sequence = 7;
        }
        Some((seq, text))
    }

    fn restore_if_sequence(
        &mut self,
        saved: &Self::Saved,
        seq: u32,
    ) -> Result<Restore, ClipboardError> {
        if self.restore_busy > 0 {
            self.restore_busy -= 1;
            self.record(Call::RestoreBusy(seq));
            return Err(ClipboardError::Open);
        }
        let result = if self.sequence == seq {
            self.image.lock().unwrap().take();
            self.privacy_mark.store(false, Ordering::SeqCst);
            *self.clipboard.lock().unwrap() = *saved;
            self.sequence += 1;
            Restore::Restored(Some(self.sequence))
        } else {
            Restore::Skipped
        };
        self.record(Call::RestoreSequence(seq, result));
        Ok(result)
    }
}
fn request(id: u64, text: &str) -> PasteRequest {
    PasteRequest {
        id,
        text: text.into(),
    }
}
fn start(fake: Fake) -> (PasteWorker, async_channel::Receiver<PasteOutcome>) {
    let (worker, rx) = PasteWorker::start(fake, 100);
    worker.set_target(Some(GAME));
    (worker, rx)
}
fn expected(text: &str) -> Vec<Call> {
    vec![
        Call::Wait(500),
        Call::Save,
        Call::Foreground(GAME),
        Call::Set(text.into()),
        Call::Send(paste_steps(100).to_vec(), GAME),
        Call::Foreground(GAME),
        Call::Sleep(120),
        Call::Restore(text.into()),
    ]
}
fn post_send_warning(text: &str) -> PasteOutcome {
    PasteOutcome::PostSendWarning {
        notice: UiNotice::new("post-send", text, NoticeLevel::Error),
    }
}

fn copy_rejected(id: u64, reason: &str) -> PasteOutcome {
    PasteOutcome::CopyFailed {
        id,
        error: format!("복사한 아이템을 읽지 못했습니다 ({reason})"),
    }
}

/// 카카오 PoE1이 Ctrl+C에 쓰는 글의 모양(소유 창 없음).
const KAKAO_ITEM: &str = "아이템 종류: 지도 조각\r\n아이템 희귀도: 일반\r\n의식 실낱\r\n--------\r\n중첩 개수: 1/100\r\n";

fn receive(rx: &async_channel::Receiver<PasteOutcome>) -> PasteOutcome {
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap()
        .block_on(async { tokio::time::timeout(Duration::from_secs(10), rx.recv()).await })
        .expect("worker outcome timed out")
        .expect("worker closed before outcome")
}

#[test]
fn write_publishes_without_keys_even_when_backgrounded() {
    let fake = Fake::new();
    fake.game_foreground.store(false, Ordering::SeqCst);
    let calls = fake.calls.clone();
    let (worker, rx) = start(fake);
    worker.set_target(None);
    worker.set_foreground(false);
    worker.write("레벨 12".into(), "아이템 레벨을", 5);
    worker.stop();

    assert_eq!(
        *calls.lock().unwrap(),
        [Call::Save, Call::Set("레벨 12".into())]
    );
    assert_eq!(
        receive(&rx),
        PasteOutcome::Written {
            label: "아이템 레벨을"
        }
    );
    assert_eq!(rx.try_recv(), Err(async_channel::TryRecvError::Closed));
}

#[test]
fn write_failure_reports_write_failed() {
    let mut fake = Fake::new();
    fake.set_error = Some("쓰기 실패");
    let (worker, rx) = start(fake);
    worker.write("레벨 12".into(), "아이템 레벨을", 5);
    worker.stop();

    assert_eq!(
        receive(&rx),
        PasteOutcome::WriteFailed {
            error: "쓰기 실패".into(),
        }
    );
    assert_eq!(rx.try_recv(), Err(async_channel::TryRecvError::Closed));
}

#[test]
fn write_skipped_reports_newer_clipboard_without_touching_it() {
    let mut fake = Fake::new();
    fake.replace_after_save = true;
    let calls = fake.calls.clone();
    let clipboard = fake.clipboard.clone();
    let (worker, rx) = start(fake);
    worker.write("완료 맵 2".into(), "세션 요약을", 5);
    assert_eq!(
        receive(&rx),
        PasteOutcome::WriteSkipped {
            label: "세션 요약을"
        }
    );
    worker.stop();
    assert_eq!(*calls.lock().unwrap(), [Call::Save]);
    assert_eq!(*clipboard.lock().unwrap(), Some("new user copy"));
}

#[test]
fn queued_write_keeps_a_new_user_copy_but_follows_our_restore() {
    for (seq, replaced) in [(6, true), (6, false), (5, false), (5, true)] {
        let mut fake = Fake::new();
        let clipboard = fake.clipboard.clone();
        let (entered, waiting) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        if seq == 5 {
            fake.modifiers_blocked = Some((entered, gate));
        } else {
            fake.sleep_blocked = Some((entered, gate));
        }
        fake.replace_after_sleep = replaced;
        let (worker, rx) = start(fake);
        worker.submit(request(1, "chaos"));
        waiting.recv_timeout(Duration::from_secs(10)).unwrap();
        let label = "세션 요약을";
        worker.write("완료 맵 2".into(), label, seq);
        release.send(()).unwrap();
        assert_eq!(
            receive(&rx),
            PasteOutcome::Done {
                id: 1,
                restored: !replaced,
            }
        );
        worker.stop();
        let outcome = receive(&rx);
        if replaced {
            assert_eq!(outcome, PasteOutcome::WriteSkipped { label });
            assert_eq!(*clipboard.lock().unwrap(), Some("new user copy"));
        } else {
            assert_eq!(outcome, PasteOutcome::Written { label });
            assert_eq!(*clipboard.lock().unwrap(), Some("published text"));
        }
    }
}

// 지연 게시한 프로그램의 내용은 저장하며 읽을 때 번호가 바뀐다.
#[test]
fn writes_follow_a_clipboard_rendered_while_it_was_saved() {
    let mut fake = Fake::new();
    fake.rendered_on_save = 2;
    let (worker, rx) = start(fake);
    worker.write("맵 요약".into(), "요약을", 5);
    assert_eq!(receive(&rx), PasteOutcome::Written { label: "요약을" });

    for copy in [false, true] {
        let mut fake = Fake::new();
        fake.rendered_on_save = 2;
        let (entered, waiting) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        fake.modifiers_blocked = Some((entered, gate));
        let (worker, rx) = start(fake);
        if copy {
            worker.copy(1, 0);
        } else {
            worker.submit(request(1, "chaos"));
        }
        waiting.recv_timeout(Duration::from_secs(10)).unwrap();
        worker.write("맵 요약".into(), "요약을", 5);
        release.send(()).unwrap();
        receive(&rx);
        worker.stop();
        assert_eq!(
            receive(&rx),
            PasteOutcome::Written { label: "요약을" },
            "복사 {copy}"
        );
    }
}

#[test]
fn stale_write_rendering_the_clipboard_keeps_newer_writes_valid() {
    let mut fake = Fake::new();
    fake.rendered_on_save = 2;
    fake.modifiers = false;
    let (entered, waiting) = mpsc::channel();
    let (release, gate) = mpsc::channel();
    fake.modifiers_blocked = Some((entered, gate));
    let (worker, rx) = start(fake);
    worker.submit(request(1, "blocked"));
    waiting.recv_timeout(Duration::from_secs(10)).unwrap();
    worker.write("stale".into(), "old", 4);
    worker.write("first".into(), "one", 5);
    worker.write("second".into(), "two", 5);
    release.send(()).unwrap();
    assert_eq!(receive(&rx), PasteOutcome::ModifiersHeld { id: 1 });
    worker.stop();
    assert_eq!(receive(&rx), PasteOutcome::WriteSkipped { label: "old" });
    for label in ["one", "two"] {
        assert_eq!(receive(&rx), PasteOutcome::Written { label });
    }
}

#[test]
fn queued_writes_follow_a_verified_omni_restore_and_each_other() {
    for replaced in [false, true] {
        let mut fake = Fake::new();
        fake.replace_after_read = replaced;
        let clipboard = fake.clipboard.clone();
        let (entered, waiting) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        fake.modifiers_blocked = Some((entered, gate));
        let (worker, rx) = start(fake);
        worker.copy(1, 0);
        waiting.recv_timeout(Duration::from_secs(10)).unwrap();
        worker.write("stale".into(), "old", 4);
        worker.write("first".into(), "one", 5);
        worker.write("second".into(), "two", 5);
        release.send(()).unwrap();
        assert!(matches!(receive(&rx), PasteOutcome::Copied { id: 1, .. }));
        worker.stop();
        assert_eq!(receive(&rx), PasteOutcome::WriteSkipped { label: "old" });
        for label in ["one", "two"] {
            if replaced {
                assert_eq!(receive(&rx), PasteOutcome::WriteSkipped { label });
            } else {
                assert_eq!(receive(&rx), PasteOutcome::Written { label });
            }
        }
        if replaced {
            assert_eq!(*clipboard.lock().unwrap(), Some("new user copy"));
        }
    }
}

#[test]
fn queued_paste_uses_delay_at_execution() {
    let mut fake = Fake::new();
    let calls = fake.calls.clone();
    let (entered, waiting) = mpsc::channel();
    let (release, gate) = mpsc::channel();
    fake.blocked = Some((entered, gate));
    let (worker, rx) = start(fake);
    worker.submit(request(1, "one"));
    waiting.recv_timeout(Duration::from_secs(10)).unwrap();
    worker.submit(request(2, "two"));
    worker.set_paste_delay_ms(250);
    release.send(()).unwrap();
    for id in [1, 2] {
        assert!(
            matches!(rx.recv_blocking().unwrap(), PasteOutcome::Done { id: actual, .. } if actual == id)
        );
    }
    worker.stop();
    let calls = calls.lock().unwrap();
    let mut sends = calls.iter().filter(|call| matches!(call, Call::Send(..)));
    for delay in [100, 250] {
        assert_eq!(
            sends.next(),
            Some(&Call::Send(paste_steps(delay).to_vec(), GAME))
        );
    }
    assert_eq!(sends.next(), None);
}

#[test]
fn backlog_foreground_loss_keeps_writes_and_cancels_game_jobs() {
    let mut fake = Fake::new();
    let (entered, waiting) = mpsc::channel();
    let (release, gate) = mpsc::channel();
    fake.modifiers_blocked = Some((entered, gate));
    let (worker, rx) = start(fake);
    worker.submit_wheel(request(0, "purchase"), 1, true);
    waiting.recv_timeout(Duration::from_secs(10)).unwrap();
    for id in 1..=1000 {
        worker.submit(request(id, "search"));
    }
    worker.set_foreground(false);
    worker.set_foreground(true);
    worker.write("keep".into(), "write", 5);
    release.send(()).unwrap();
    for id in 0..=1000 {
        assert_eq!(rx.recv_blocking().unwrap(), PasteOutcome::Cancelled { id });
    }
    worker.stop();
    assert_eq!(
        rx.recv_blocking().unwrap(),
        PasteOutcome::Written { label: "write" }
    );
}

#[test]
fn wheel_replacement_does_not_revive_old_mode_or_cancel_search() {
    let mut fake = Fake::new();
    let (entered, waiting) = mpsc::channel();
    let (release, gate) = mpsc::channel();
    fake.modifiers_blocked = Some((entered, gate));
    let (worker, rx) = start(fake);
    worker.submit_wheel(request(1, "first"), 1, true);
    waiting.recv_timeout(Duration::from_secs(10)).unwrap();
    worker.submit_wheel(request(2, "queued"), 1, true);
    worker.submit_wheel(request(3, "other"), 2, false);
    worker.submit(request(4, "direct"));
    worker.submit_wheel(request(5, "again"), 1, true);
    release.send(()).unwrap();
    for id in 1..=3 {
        assert_eq!(rx.recv_blocking().unwrap(), PasteOutcome::Cancelled { id });
    }
    for id in [4, 5] {
        assert_eq!(
            rx.recv_blocking().unwrap(),
            PasteOutcome::Done { id, restored: true }
        );
    }
}

#[test]
fn request_runs_in_design_order() {
    let fake = Fake::new();
    let calls = fake.calls.clone();
    let (worker, rx) = start(fake);
    worker.submit(request(1, "x"));
    assert!(matches!(
        receive(&rx),
        PasteOutcome::Done {
            id: 1,
            restored: true
        }
    ));
    worker.stop();
    assert_eq!(*calls.lock().unwrap(), expected("x"));
}

#[test]
fn queued_chat_keeps_the_first_command_during_settling() {
    for run in [
        (ChatRun::Sent, SendRun::Done),
        (ChatRun::Stranded { v_down_sent: true }, SendRun::Stopped),
    ] {
        let mut fake = Fake::new();
        fake.chat_run = run;
        let calls = fake.calls.clone();
        let (entered, waiting) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        fake.blocked = Some((entered, gate));
        let (settling, reading) = mpsc::channel();
        let (resume, consumed) = mpsc::channel();
        fake.sleep_blocked = Some((settling, consumed));
        let (worker, rx) = start(fake);
        worker.submit_chat("/hideout".into());
        waiting.recv_timeout(Duration::from_secs(10)).unwrap();
        worker.submit_chat("/dnd".into());
        // 채팅 대기가 빠져도 마지막 검색의 대기에서 확인할 수 있다.
        worker.submit(request(1, "chaos"));
        release.send(()).unwrap();
        reading.recv_timeout(Duration::from_secs(10)).unwrap();
        let second = Call::Set("/dnd".into());
        let held_first = {
            let calls = calls.lock().unwrap();
            calls.last() == Some(&Call::Sleep(120)) && !calls.contains(&second)
        };
        resume.send(()).unwrap();
        assert!(held_first);
        let stranded = matches!(run.0, ChatRun::Stranded { .. });
        if stranded {
            assert!(matches!(receive(&rx), PasteOutcome::ChatFailed { .. }));
            assert_eq!(receive(&rx), PasteOutcome::Cancelled { id: 1 });
        } else {
            assert!(matches!(receive(&rx), PasteOutcome::Done { id: 1, .. }));
        }
        worker.stop();
        assert_eq!(calls.lock().unwrap().contains(&second), !stranded);
        assert_eq!(rx.try_recv(), Err(async_channel::TryRecvError::Closed));
    }
}

#[test]
fn chat_command_waits_after_opening_and_is_not_restored() {
    let mut fake = Fake::new();
    let (entered, waiting) = mpsc::channel();
    let (release, gate) = mpsc::channel();
    fake.blocked = Some((entered, gate));
    let calls = fake.calls.clone();
    let (worker, rx) = start(fake);
    worker.submit_chat("/exit".into());
    waiting.recv_timeout(Duration::from_secs(10)).unwrap();
    release.send(()).unwrap();
    worker.stop();
    assert_eq!(
        *calls.lock().unwrap(),
        vec![
            Call::Wait(500),
            Call::Save,
            Call::Foreground(GAME),
            Call::Set("/exit".into()),
            Call::Chat(chat_steps(100).to_vec(), GAME),
            Call::Foreground(GAME),
            Call::Sleep(120),
        ]
    );
    assert!(rx.try_recv().is_err());
}

#[test]
fn chat_cancelled_after_opening_restores_clipboard_and_notifies() {
    let mut fake = Fake::new();
    fake.chat_run = (ChatRun::Stranded { v_down_sent: false }, SendRun::Stopped);
    let calls = fake.calls.clone();
    let clipboard = fake.clipboard.clone();
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    fake.blocked = Some((entered_tx, release_rx));
    let (worker, rx) = start(fake);
    worker.submit_chat("/exit".into());
    entered_rx.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(*clipboard.lock().unwrap(), Some("published text"));
    worker.set_foreground(false);
    release_tx.send(()).unwrap();
    assert!(matches!(
        receive(&rx),
        PasteOutcome::ChatFailed { error, elevation: None }
            if error == "채팅 명령 전송이 중단됐습니다. 채팅 입력란을 확인하세요"
    ));
    worker.stop();
    assert_eq!(
        calls.lock().unwrap().last(),
        Some(&Call::Restore("/exit".into()))
    );
    assert_eq!(*clipboard.lock().unwrap(), Some("previous"));
}

#[test]
fn chat_without_any_key_restores_clipboard() {
    let mut fake = Fake::new();
    fake.chat_run = (ChatRun::Untouched, SendRun::Stopped);
    let calls = fake.calls.clone();
    let (worker, rx) = start(fake);
    worker.submit_chat("/exit".into());
    assert!(matches!(receive(&rx), PasteOutcome::ChatFailed { .. }));
    worker.stop();
    assert_eq!(
        calls.lock().unwrap().last(),
        Some(&Call::Restore("/exit".into()))
    );
}

#[test]
fn blocked_chat_notices_and_restoration_follow_progress() {
    for run in [
        ChatRun::Untouched,
        ChatRun::Stranded { v_down_sent: false },
        ChatRun::Stranded { v_down_sent: true },
        ChatRun::Sent,
    ] {
        let mut fake = Fake::new();
        fake.chat_run = (run, SendRun::Blocked);
        let calls = fake.calls.clone();
        let (worker, rx) = start(fake);
        worker.submit_chat("/exit".into());
        let elevation = || {
            UiNotice::new(
                "elevation",
                "키 보내기가 막혔습니다. 게임이 관리자 권한이면 앱도 관리자 권한으로 실행하세요",
                NoticeLevel::Error,
            )
        };
        match run {
            ChatRun::Untouched => assert_eq!(
                receive(&rx),
                PasteOutcome::InputBlocked {
                    id: None,
                    notice: elevation()
                }
            ),
            ChatRun::Stranded { .. } => assert_eq!(
                receive(&rx),
                PasteOutcome::ChatFailed {
                    error: "채팅 명령 전송이 중단됐습니다. 채팅 입력란을 확인하세요".into(),
                    elevation: Some(elevation()),
                }
            ),
            ChatRun::Sent => assert_eq!(
                receive(&rx),
                post_send_warning("채팅 명령 입력을 보냈습니다. 후속 키 입력이 차단됐습니다."),
            ),
        }
        worker.stop();
        assert!(rx.try_recv().is_err(), "{run:?}");
        assert_eq!(
            calls
                .lock()
                .unwrap()
                .contains(&Call::Restore("/exit".into())),
            matches!(
                run,
                ChatRun::Untouched | ChatRun::Stranded { v_down_sent: false }
            ),
            "{run:?}"
        );
    }
}

#[test]
fn late_cancellation_preserves_sent_chat_and_warns_only_if_input_stopped() {
    for sent in [SendRun::Done, SendRun::Stopped] {
        let mut fake = Fake::new();
        fake.chat_run = (ChatRun::Sent, sent);
        let calls = fake.calls.clone();
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        fake.blocked = Some((entered_tx, release_rx));
        let (worker, rx) = start(fake);
        worker.submit_chat("/exit".into());
        entered_rx.recv_timeout(Duration::from_secs(10)).unwrap();
        worker.set_foreground(false);
        release_tx.send(()).unwrap();
        worker.stop();
        if sent == SendRun::Stopped {
            assert_eq!(
                receive(&rx),
                post_send_warning("채팅 명령 입력을 보냈습니다. 후속 키 입력이 중단됐습니다."),
            );
        }
        assert_eq!(rx.try_recv(), Err(async_channel::TryRecvError::Closed));
        let calls = calls.lock().unwrap();
        assert!(calls.ends_with(&[
            Call::Chat(chat_steps(100).to_vec(), GAME),
            Call::Foreground(GAME),
            Call::Sleep(120),
        ]));
    }
}

#[test]
fn omni_warns_after_exhausted_restore_even_if_cancelled_or_unreadable() {
    for (cancel, private, expected) in [
        (
            false,
            false,
            PasteOutcome::Copied {
                id: 1,
                text: Some("item".into()),
            },
        ),
        (true, false, PasteOutcome::CopyCancelled { id: 1 }),
        (false, true, copy_rejected(1, "클립보드 텍스트를 읽지 못함")),
    ] {
        let mut fake = Fake::new();
        fake.cancel_after_copy = cancel;
        fake.private_copy = private;
        fake.restore_busy = 4;
        let calls = fake.calls.clone();
        let clipboard = fake.clipboard.clone();
        let (worker, rx) = start(fake);
        worker.copy(1, 0);
        assert_eq!(receive(&rx), expected);
        worker.stop();
        assert_eq!(*clipboard.lock().unwrap(), Some("item"));
        assert!(calls.lock().unwrap().ends_with(&[
            Call::RestoreBusy(6),
            Call::Sleep(50),
            Call::RestoreBusy(6),
            Call::Sleep(100),
            Call::RestoreBusy(6),
            Call::Sleep(150),
            Call::RestoreBusy(6),
        ]));
        assert_eq!(
            rx.try_recv().unwrap(),
            post_send_warning(
                "복사 입력을 보냈습니다. 클립보드 복원 실패: 클립보드를 열 수 없습니다"
            )
        );
        assert_eq!(rx.try_recv(), Err(async_channel::TryRecvError::Closed));
    }
}

#[test]
fn copy_reads_new_text_and_restores_previous() {
    let fake = Fake::new();
    let calls = fake.calls.clone();
    let clipboard = fake.clipboard.clone();
    let (worker, rx) = start(fake);
    worker.copy(1, 0);
    assert_eq!(
        receive(&rx),
        PasteOutcome::Copied {
            id: 1,
            text: Some("item".into())
        }
    );
    assert_eq!(*clipboard.lock().unwrap(), Some("previous"));
    assert_eq!(
        *calls.lock().unwrap(),
        [
            Call::Wait(500),
            Call::Save,
            Call::Foreground(GAME),
            Call::Sequence(5),
            Call::Copy(copy_steps().to_vec(), GAME),
            Call::Foreground(GAME),
            Call::Sequence(6),
            Call::Foreground(GAME),
            Call::ReadPublic,
            Call::RestoreSequence(6, Restore::Restored(Some(7))),
        ]
    );
}

#[test]
fn copy_restores_using_the_sequence_from_the_read_session() {
    let mut fake = Fake::new();
    fake.sequence_at_read = Some(8);
    let calls = fake.calls.clone();
    let clipboard = fake.clipboard.clone();
    let (worker, rx) = start(fake);
    worker.copy(1, 100);
    assert!(matches!(
        receive(&rx),
        PasteOutcome::Copied {
            id: 1,
            text: Some(_)
        }
    ));
    assert_eq!(*clipboard.lock().unwrap(), Some("previous"));
    assert!(calls.lock().unwrap().ends_with(&[
        Call::Sequence(6),
        Call::Foreground(GAME),
        Call::ReadPublic,
        Call::RestoreSequence(8, Restore::Restored(Some(9))),
    ]));
}

#[test]
fn foreign_owner_preserves_replacement_before_read_and_as_first_change() {
    for game_wrote in [true, false] {
        for format in ["text", "private", "image"] {
            let mut fake = Fake::new();
            fake.foreign_before_read = true;
            fake.owner = Some(GAME + 1);
            fake.copied = game_wrote.then_some("game");
            fake.private_copy = format == "private";
            let (image, mark) = (fake.image.clone(), fake.privacy_mark.clone());
            let pixels = (format == "image").then_some(vec![1, 2, 3]);
            *image.lock().unwrap() = pixels.clone();
            mark.store(fake.private_copy, Ordering::SeqCst);
            let board = fake.clipboard.clone();
            let calls = fake.calls.clone();
            let (worker, rx) = start(fake);
            worker.copy(1, 100);
            assert_eq!(
                receive(&rx),
                copy_rejected(1, "다른 프로그램이 쓴 클립보드")
            );
            assert_eq!(
                *board.lock().unwrap(),
                (format != "image").then_some("replacement")
            );
            assert_eq!(*image.lock().unwrap(), pixels);
            assert_eq!(mark.load(Ordering::SeqCst), format == "private");
            assert!(
                !calls
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|c| matches!(c, Call::ReadPublic | Call::RestoreSequence(..)))
            );
        }
    }
}

#[test]
fn ownerless_non_item_text_or_file_list_is_preserved() {
    for file_list in [false, true] {
        let mut fake = Fake::new();
        fake.owner = None;
        fake.foreign_before_read = true;
        fake.copied = (!file_list).then_some("item");
        let (clipboard, other_formats) = (fake.clipboard.clone(), fake.image.clone());
        let file_bytes = file_list.then_some(vec![1, 2, 3]);
        *other_formats.lock().unwrap() = file_bytes.clone();
        let calls = fake.calls.clone();
        let (worker, rx) = start(fake);
        worker.copy(1, 100);
        assert_eq!(receive(&rx), copy_rejected(1, "아이템 글이 아님"));
        assert_eq!(
            *clipboard.lock().unwrap(),
            (!file_list).then_some("replacement")
        );
        assert_eq!(*other_formats.lock().unwrap(), file_bytes);
        assert!(
            !calls
                .lock()
                .unwrap()
                .iter()
                .any(|call| matches!(call, Call::RestoreSequence(..)))
        );
    }
}

#[test]
fn ownerless_private_copy_is_neither_read_nor_restored() {
    let mut fake = Fake::new();
    fake.owner = None;
    fake.private_copy = true;
    let calls = fake.calls.clone();
    let board = fake.clipboard.clone();
    let (worker, rx) = start(fake);
    worker.copy(1, 0);
    assert_eq!(
        receive(&rx),
        copy_rejected(1, "클립보드 텍스트를 읽지 못함")
    );
    assert_eq!(*board.lock().unwrap(), Some("item"));
    assert!(
        !calls
            .lock()
            .unwrap()
            .iter()
            .any(|call| matches!(call, Call::ReadPublic | Call::RestoreSequence(..)))
    );
}

#[test]
fn ownerless_item_text_from_the_foreground_game_is_read_and_restored() {
    let mut fake = Fake::new();
    fake.owner = None;
    fake.copied = Some(KAKAO_ITEM);
    let calls = fake.calls.clone();
    let clipboard = fake.clipboard.clone();
    let (worker, rx) = start(fake);
    worker.copy(1, 100);
    assert_eq!(
        receive(&rx),
        PasteOutcome::Copied {
            id: 1,
            text: Some(KAKAO_ITEM.into())
        }
    );
    assert_eq!(*clipboard.lock().unwrap(), Some("previous"));
    assert!(calls.lock().unwrap().ends_with(&[
        Call::Sequence(6),
        Call::Foreground(GAME),
        Call::ReadPublic,
        Call::RestoreSequence(6, Restore::Restored(Some(7))),
    ]));
}

#[test]
fn ownerless_item_text_is_not_read_after_the_game_loses_foreground() {
    let mut fake = Fake::new();
    fake.owner = None;
    fake.copied = Some(KAKAO_ITEM);
    fake.background_after_copy = true;
    let calls = fake.calls.clone();
    let clipboard = fake.clipboard.clone();
    let (worker, rx) = start(fake);
    worker.copy(1, 100);
    assert_eq!(receive(&rx), copy_rejected(1, "게임이 전경이 아님"));
    assert_eq!(*clipboard.lock().unwrap(), Some(KAKAO_ITEM));
    assert!(
        !calls
            .lock()
            .unwrap()
            .iter()
            .any(|call| matches!(call, Call::ReadPublic | Call::RestoreSequence(..)))
    );
}

#[test]
fn busy_clipboard_is_retried_until_the_copy_deadline() {
    for (busy, wait_ms) in [(1, 100), (u32::MAX, 100), (1, 0)] {
        let mut fake = Fake::new();
        fake.read_busy = busy;
        let calls = fake.calls.clone();
        let clipboard = fake.clipboard.clone();
        let (worker, rx) = start(fake);
        worker.copy(1, wait_ms);
        let read = busy == 1 && wait_ms > 0;
        let expected = if read {
            PasteOutcome::Copied {
                id: 1,
                text: Some("item".into()),
            }
        } else {
            copy_rejected(1, "클립보드를 열지 못함")
        };
        assert_eq!(receive(&rx), expected);
        assert_eq!(
            *clipboard.lock().unwrap(),
            Some(if read { "previous" } else { "item" })
        );
        let calls = calls.lock().unwrap();
        assert_eq!(calls.contains(&Call::ReadPublic), read);
        let waited: u32 = calls
            .iter()
            .filter_map(|call| match call {
                Call::Sleep(ms) => Some(ms),
                Call::Wait(_)
                | Call::Save
                | Call::Foreground(_)
                | Call::Set(_)
                | Call::Send(..)
                | Call::Chat(..)
                | Call::Restore(_)
                | Call::Copy(..)
                | Call::Sequence(_)
                | Call::ReadPublic
                | Call::RestoreBusy(..)
                | Call::RestoreSequence(..) => None,
            })
            .sum();
        assert!(waited <= wait_ms, "waited {waited} ms");
    }
}

#[test]
fn rejected_copy_stops_omni_instead_of_purchase_or_search() {
    for phase in [ActionPhase::Long, ActionPhase::Short] {
        let mut fake = Fake::new();
        fake.owner = Some(GAME + 1);
        let (worker, rx) = start(fake);
        let mut menu = MenuState::new(Game::Poe1);
        let search = SearchStrings { lists: Vec::new() };
        let templates = TemplateCache::default();
        let id = menu.begin_omni(
            1,
            OmniProfile::ShortLong,
            100,
            Fallback::Search,
            None,
            Default::default(),
        );
        menu.prepare_detection(Err("no capture".into()), &search, &templates);
        assert!(menu.omni_hold(1, phase, 400, 200));
        worker.copy(id, 100);
        let outcome = receive(&rx);
        assert_eq!(outcome, copy_rejected(id, "다른 프로그램이 쓴 클립보드"));
        assert!(menu.omni_copy_outcome(outcome, 1));
        let effect = menu.omni_effect(
            OmniContext::new(&Default::default()),
            1,
            |_| unreachable!("거절한 복사는 아이템으로 읽지 않는다"),
            &search,
            || unreachable!("거절한 복사는 화면 감지로 넘어가지 않는다"),
            &templates,
        );
        assert!(matches!(effect, MenuEffect::None));
        assert_eq!(
            menu.take_notices(),
            [UiNotice::new(
                "paste",
                "복사한 아이템을 읽지 못했습니다 (다른 프로그램이 쓴 클립보드)",
                NoticeLevel::Error,
            )]
        );
    }
}

#[test]
fn copy_with_a_modifier_still_held_says_to_release_it_and_sends_nothing() {
    let mut fake = Fake::new();
    fake.modifiers = false;
    let calls = fake.calls.clone();
    let (worker, rx) = start(fake);
    worker.copy(1, 100);
    assert_eq!(
        receive(&rx),
        PasteOutcome::CopyFailed {
            id: 1,
            error: "수정키를 모두 떼고 다시 누르세요".into(),
        }
    );
    assert!(
        !calls
            .lock()
            .unwrap()
            .iter()
            .any(|call| matches!(call, Call::Copy(..)))
    );
}

#[test]
fn cancelled_copy_releases_worker_within_cleanup_budget() {
    let mut fake = Fake::new();
    fake.cancel_after_copy = true;
    fake.copied = None;
    let calls = fake.calls.clone();
    let (worker, rx) = start(fake);
    worker.copy(1, 3_600_000);
    assert_eq!(
        rx.recv_blocking().unwrap(),
        PasteOutcome::CopyCancelled { id: 1 }
    );
    let waited: u32 = calls
        .lock()
        .unwrap()
        .iter()
        .filter_map(|c| match c {
            Call::Sleep(ms) => Some(ms),
            Call::Wait(_)
            | Call::Save
            | Call::Foreground(_)
            | Call::Set(_)
            | Call::Send(..)
            | Call::Chat(..)
            | Call::Restore(_)
            | Call::Copy(..)
            | Call::Sequence(_)
            | Call::ReadPublic
            | Call::RestoreBusy(..)
            | Call::RestoreSequence(..) => None,
        })
        .sum();
    assert!((1..=125).contains(&waited), "waited {waited} ms");
}

#[test]
fn cancelled_copy_restores_if_the_copy_key_was_sent() {
    let mut fake = Fake::new();
    fake.cancel_after_copy = true;
    let clipboard = fake.clipboard.clone();
    let (worker, rx) = start(fake);
    worker.copy(1, 100);
    assert_eq!(receive(&rx), PasteOutcome::CopyCancelled { id: 1 });
    assert_eq!(*clipboard.lock().unwrap(), Some("previous"));
}

#[test]
fn copy_without_change_does_not_restore_and_returns_none() {
    let mut fake = Fake::new();
    fake.copied = None;
    let calls = fake.calls.clone();
    let clipboard = fake.clipboard.clone();
    let (worker, rx) = start(fake);
    worker.copy(1, 100);
    assert_eq!(receive(&rx), PasteOutcome::Copied { id: 1, text: None });
    assert_eq!(*clipboard.lock().unwrap(), Some("previous"));
    let calls = calls.lock().unwrap();
    let after_send = &calls[6..];
    assert!(after_send.contains(&Call::Sleep(5)));
    assert!(
        after_send
            .iter()
            .all(|call| matches!(call, Call::Sequence(5) | Call::Sleep(1..=5)))
    );
}

#[test]
fn copy_rejects_change_observed_after_polling_deadline() {
    let mut fake = Fake::new();
    fake.copied = None;
    fake.replace_after_sleep = true;
    let calls = fake.calls.clone();
    let clipboard = fake.clipboard.clone();
    let (worker, rx) = start(fake);
    worker.copy(1, 100);
    assert_eq!(receive(&rx), PasteOutcome::Copied { id: 1, text: None });
    assert_eq!(*clipboard.lock().unwrap(), Some("new user copy"));
    let calls = calls.lock().unwrap();
    assert!(calls.iter().any(|c| matches!(c, Call::Sleep(1..=5))));
    assert!(
        !calls
            .iter()
            .any(|call| matches!(call, Call::ReadPublic | Call::RestoreSequence(..)))
    );
}

#[test]
fn copy_does_not_send_when_saved_clipboard_was_replaced() {
    let mut fake = Fake::new();
    fake.replace_after_save = true;
    let calls = fake.calls.clone();
    let clipboard = fake.clipboard.clone();
    let (worker, rx) = start(fake);
    worker.copy(1, 100);
    assert_eq!(receive(&rx), PasteOutcome::CopyCancelled { id: 1 });
    assert_eq!(*clipboard.lock().unwrap(), Some("new user copy"));
    assert!(!calls.lock().unwrap().iter().any(|call| matches!(
        call,
        Call::Copy(..) | Call::ReadPublic | Call::RestoreSequence(..)
    )));
}

#[test]
fn unsuccessful_copy_never_becomes_a_long_omni_purchase() {
    for (save_error, replace_after_save, copy_sends) in [
        (Some(ClipboardError::Open), false, true),
        (None, true, true),
        (None, false, false),
        (None, false, true),
    ] {
        let mut fake = Fake::new();
        fake.save_error = save_error;
        fake.replace_after_save = replace_after_save;
        fake.copy_sends = copy_sends;
        fake.copied = None;
        let calls = fake.calls.clone();
        let (worker, rx) = start(fake);
        let mut menu = MenuState::new(Game::Poe1);
        let search = SearchStrings { lists: Vec::new() };
        let templates = TemplateCache::default();
        let id = menu.begin_omni(
            1,
            OmniProfile::ShortLong,
            100,
            Fallback::Search,
            None,
            Default::default(),
        );
        menu.prepare_detection(Err("no capture".into()), &search, &templates);
        assert!(menu.omni_hold(1, ActionPhase::Long, 400, 200));
        worker.copy(id, 100);
        let outcome = receive(&rx);
        let expected = match save_error {
            Some(error) => PasteOutcome::CopyFailed {
                id,
                error: error.to_string(),
            },
            None if replace_after_save || !copy_sends => PasteOutcome::CopyCancelled { id },
            None => PasteOutcome::Copied { id, text: None },
        };
        assert_eq!(outcome, expected);
        assert!(menu.omni_copy_outcome(outcome, 1));
        let effect = menu.omni_effect(
            OmniContext::new(&Default::default()),
            1,
            |_| unreachable!(),
            &search,
            || unreachable!(),
            &templates,
        );
        let sent = save_error.is_none() && !replace_after_save && copy_sends;
        assert_eq!(matches!(effect, MenuEffect::Purchase), sent);
        if !sent {
            assert!(matches!(effect, MenuEffect::None));
        }
        assert_eq!(
            calls
                .lock()
                .unwrap()
                .iter()
                .any(|call| matches!(call, Call::Copy(..))),
            sent
        );
        assert!(!menu.omni_copy(id, 1, None));
    }
}

#[test]
fn copy_warns_after_item_when_restore_fails() {
    let copied = PasteOutcome::Copied {
        id: 1,
        text: Some("item".into()),
    };
    for (cancel, private, expected) in [
        (false, false, copied),
        (true, false, PasteOutcome::CopyCancelled { id: 1 }),
        (false, true, copy_rejected(1, "클립보드 텍스트를 읽지 못함")),
    ] {
        let mut fake = Fake::new();
        fake.restore_busy = 4;
        fake.cancel_after_copy = cancel;
        fake.private_copy = private;
        let (worker, rx) = start(fake);
        worker.copy(1, 100);
        assert_eq!(rx.recv_blocking().unwrap(), expected);
        worker.stop();
        assert_eq!(
            rx.try_recv().unwrap(),
            post_send_warning(
                "복사 입력을 보냈습니다. 클립보드 복원 실패: 클립보드를 열 수 없습니다"
            )
        );
        assert!(rx.is_empty());
    }
}

#[test]
fn user_copy_during_read_is_not_overwritten() {
    let mut fake = Fake::new();
    fake.replace_after_read = true;
    let calls = fake.calls.clone();
    let clipboard = fake.clipboard.clone();
    let (worker, rx) = start(fake);
    worker.copy(1, 100);
    assert!(matches!(
        rx.recv_blocking().unwrap(),
        PasteOutcome::Copied {
            id: 1,
            text: Some(_)
        }
    ));
    worker.stop();
    assert!(rx.is_empty());
    assert_eq!(*clipboard.lock().unwrap(), Some("new user copy"));
    let calls = calls.lock().unwrap();
    assert_eq!(
        calls[calls.len() - 2..],
        [Call::ReadPublic, Call::RestoreSequence(6, Restore::Skipped)]
    );
}

#[test]
fn private_clipboard_is_not_read() {
    let mut fake = Fake::new();
    fake.private_copy = true;
    let calls = fake.calls.clone();
    let clipboard = fake.clipboard.clone();
    let (worker, rx) = start(fake);
    worker.copy(1, 100);
    assert_eq!(
        receive(&rx),
        copy_rejected(1, "클립보드 텍스트를 읽지 못함")
    );
    assert_eq!(*clipboard.lock().unwrap(), Some("previous"));
    assert!(calls.lock().unwrap().ends_with(&[
        Call::ReadPublic,
        Call::RestoreSequence(6, Restore::Restored(Some(7))),
    ]));
}

#[test]
fn game_not_foreground_sends_nothing() {
    let fake = Fake::new();
    fake.game_foreground.store(false, Ordering::SeqCst);
    let calls = fake.calls.clone();
    let (worker, rx) = start(fake);
    worker.copy(1, 100);
    assert_eq!(receive(&rx), PasteOutcome::CopyCancelled { id: 1 });
    assert_eq!(
        *calls.lock().unwrap(),
        [Call::Wait(500), Call::Save, Call::Foreground(GAME)]
    );
}

#[test]
fn copy_and_paste_requests_are_serialized() {
    let mut fake = Fake::new();
    let calls = fake.calls.clone();
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    fake.blocked = Some((entered_tx, release_rx));
    let (worker, rx) = start(fake);
    worker.submit(request(1, "x"));
    entered_rx.recv_timeout(Duration::from_secs(10)).unwrap();
    worker.copy(2, 100);
    assert_eq!(calls.lock().unwrap().len(), 5);
    release_tx.send(()).unwrap();
    assert!(matches!(receive(&rx), PasteOutcome::Done { id: 1, .. }));
    assert!(matches!(
        receive(&rx),
        PasteOutcome::Copied {
            id: 2,
            text: Some(_)
        }
    ));
    assert_eq!(
        calls.lock().unwrap()[7..10],
        [Call::Restore("x".into()), Call::Wait(500), Call::Save]
    );
}

#[test]
fn copy_logs_reasons_but_never_copied_text() {
    struct Capture(Mutex<Vec<String>>);
    impl log::Log for Capture {
        fn enabled(&self, _: &log::Metadata<'_>) -> bool {
            true
        }

        fn log(&self, record: &log::Record<'_>) {
            self.0.lock().unwrap().push(record.args().to_string());
        }

        fn flush(&self) {}
    }
    static LOG: Capture = Capture(Mutex::new(Vec::new()));
    const TEXT: &str = "copy-test-text-not-for-logging";
    log::set_logger(&LOG).unwrap();
    log::set_max_level(log::LevelFilter::Trace);
    let mut fake = Fake::new();
    fake.copied = Some(TEXT);
    let (worker, rx) = start(fake);
    worker.copy(1, 100);
    assert!(
        matches!(receive(&rx), PasteOutcome::Copied { id: 1, text: Some(text) } if text == TEXT)
    );
    worker.stop();

    let mut fake = Fake::new();
    fake.copied = Some(TEXT);
    fake.owner = Some(GAME + 1);
    let (worker, rx) = start(fake);
    worker.copy(2, 100);
    assert!(matches!(
        receive(&rx),
        PasteOutcome::CopyFailed { id: 2, .. }
    ));
    worker.stop();

    let mut fake = Fake::new();
    fake.copied = None;
    let (worker, rx) = start(fake);
    worker.copy(3, 100);
    assert_eq!(receive(&rx), PasteOutcome::Copied { id: 3, text: None });
    worker.stop();

    let lines = LOG.0.lock().unwrap();
    for expected in [
        "outcome=Copied",
        "복사 거절: 다른 프로그램이 쓴 클립보드 (owner_pid=4243)",
        "outcome=CopyFailed",
        "복사: 클립보드 번호가 바뀌지 않았습니다",
        "outcome=CopyEmpty",
    ] {
        assert!(
            lines.iter().any(|line| line.contains(expected)),
            "로그에 {expected:?}가 없습니다"
        );
    }
    assert!(lines.iter().all(|line| !line.contains(TEXT)));
}

#[test]
fn copy_outcome_does_not_consume_pending_paste() {
    let mut paste = PasteState::default();
    let request = paste
        .pick_generated("상인 정규식".into(), vec!["^(first)$".into()])
        .unwrap()
        .unwrap();
    assert!(
        paste
            .outcome(PasteOutcome::Copied {
                id: request.id,
                text: None,
            })
            .is_none()
    );
    assert_eq!(paste.pending_id(), Some(request.id));
}

#[test]
fn requests_run_one_at_a_time_in_order() {
    let mut fake = Fake::new();
    let calls = fake.calls.clone();
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    fake.blocked = Some((entered_tx, release_rx));
    let (worker, rx) = start(fake);
    worker.submit(request(1, "x"));
    entered_rx.recv_timeout(Duration::from_secs(10)).unwrap();
    worker.submit(request(2, "y"));
    assert_eq!(calls.lock().unwrap().len(), 5);
    release_tx.send(()).unwrap();
    assert!(matches!(receive(&rx), PasteOutcome::Done { id: 1, .. }));
    assert!(matches!(receive(&rx), PasteOutcome::Done { id: 2, .. }));
    worker.stop();
    assert_eq!(
        *calls.lock().unwrap(),
        expected("x")
            .into_iter()
            .chain(expected("y"))
            .collect::<Vec<_>>()
    );
}

fn foreground_loss(return_foreground: bool) {
    let mut fake = Fake::new();
    let calls = fake.calls.clone();
    let cancel_seen = fake.cancel_seen.clone();
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    fake.blocked = Some((entered_tx, release_rx));
    let (worker, rx) = start(fake);
    worker.submit(request(1, "x"));
    entered_rx.recv_timeout(Duration::from_secs(10)).unwrap();
    worker.submit(request(2, "y"));
    worker.set_foreground(false);
    if return_foreground {
        worker.set_foreground(true);
    }
    release_tx.send(()).unwrap();
    assert!(matches!(receive(&rx), PasteOutcome::Cancelled { id: 1 }));
    assert!(matches!(receive(&rx), PasteOutcome::Cancelled { id: 2 }));
    assert!(cancel_seen.load(Ordering::SeqCst));
    assert_eq!(*calls.lock().unwrap(), expected("x"));
    if return_foreground {
        worker.submit(request(3, "z"));
        assert!(matches!(
            receive(&rx),
            PasteOutcome::Done {
                id: 3,
                restored: true
            }
        ));
        assert!(
            !cancel_seen.load(Ordering::SeqCst),
            "새 요청의 취소 플래그는 새로 만든다"
        );
    }
    worker.stop();
}
#[test]
fn escape_during_automatic_paste_stops_the_next_key() {
    for purchase in [false, true] {
        let mut fake = Fake::new();
        let calls = fake.calls.clone();
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        fake.blocked = Some((entered_tx, release_rx));
        let (worker, rx) = start(fake);
        let current = Arc::new(AtomicBool::new(true));
        let ticket = current.clone();
        worker.submit_omni(request(1, "x"), purchase, move || {
            ticket.load(Ordering::Acquire)
        });
        entered_rx.recv().unwrap();
        current.store(false, Ordering::Release);
        release_tx.send(()).unwrap();
        assert_eq!(receive(&rx), PasteOutcome::Cancelled { id: 1 });
        assert_eq!(*calls.lock().unwrap(), expected("x"));
    }
}

#[test]
fn foreground_loss_drops_queued_requests() {
    foreground_loss(false);
}

#[test]
fn same_act_area_change_cancels_queued_purchase_and_purchase_waiting_for_modifiers() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
    let pack = Arc::new(DataPack::load(&root.join("datapack-mini"), Game::Poe1).unwrap());
    let guide = read_guide_files(&guide_files_in(&root.join("guide/valid"))).unwrap();
    let bank = SlotBank::new(BTreeMap::new(), 1, &pack, &guide).unwrap();
    let mut session = Session::new(pack, guide, bank, &Settings::default()).unwrap();
    let area_event = |id: &str| LogEvent::AreaGenerated {
        area: id.into(),
        level: 2,
        seed: None,
    };
    session.apply_log(&area_event("1_1_2"), 0);
    let view = session.view_generation();
    let act = session.displayed().act;

    let mut fake = Fake::new();
    let calls = fake.calls.clone();
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    fake.modifiers_blocked = Some((entered_tx, release_rx));
    let (worker, rx) = start(fake);
    worker.sync_purchase_area(&session);
    worker.submit_purchase(request(1, "old purchase"));
    entered_rx.recv_timeout(Duration::from_secs(10)).unwrap();
    worker.submit_purchase(request(2, "old queued purchase"));
    worker.submit(request(3, "search"));
    worker.submit_omni(request(4, "old detected search"), false, || true);

    session.apply_log(&area_event("1_1_3"), 1);
    assert_eq!(session.view_generation(), view);
    assert_eq!(session.displayed().act, act);
    worker.sync_purchase_area(&session);
    release_tx.send(()).unwrap();

    assert_eq!(receive(&rx), PasteOutcome::Cancelled { id: 1 });
    assert_eq!(receive(&rx), PasteOutcome::Cancelled { id: 2 });
    assert_eq!(
        receive(&rx),
        PasteOutcome::Done {
            id: 3,
            restored: true
        }
    );
    assert_eq!(receive(&rx), PasteOutcome::Cancelled { id: 4 });
    assert_eq!(
        *calls.lock().unwrap(),
        std::iter::once(Call::Wait(500))
            .chain(expected("search"))
            .collect::<Vec<_>>()
    );
}
#[test]
fn foreground_return_does_not_revive_cancelled_request() {
    foreground_loss(true);
}

#[test]
fn stop_during_active_request_cancels_queue_and_waits_for_restore() {
    let mut fake = Fake::new();
    let calls = fake.calls.clone();
    let cancel_seen = fake.cancel_seen.clone();
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    fake.blocked = Some((entered_tx, release_rx));
    // 보내기는 stop이 취소할 때까지 끝나지 않는다.
    fake.until_cancelled = true;
    // 복원 전에 다른 스레드를 한 번 거쳐, 기다리지 않는 stop이 먼저 돌아오게 한다.
    let (cleanup_tx, cleanup_rx) = mpsc::channel();
    let (finish_tx, finish_rx) = mpsc::channel();
    fake.sleep_blocked = Some((cleanup_tx, finish_rx));
    let helper = std::thread::spawn(move || {
        cleanup_rx.recv().unwrap();
        finish_tx.send(()).unwrap();
    });
    let (worker, rx) = start(fake);
    worker.submit(request(1, "x"));
    entered_rx.recv_timeout(Duration::from_secs(10)).unwrap();
    worker.submit(request(2, "y"));
    release_tx.send(()).unwrap();
    worker.stop();
    assert_eq!(
        *calls.lock().unwrap(),
        expected("x"),
        "stop은 복원 뒤에 돌아온다"
    );
    helper.join().unwrap();
    assert!(cancel_seen.load(Ordering::SeqCst));
    assert!(matches!(receive(&rx), PasteOutcome::Cancelled { id: 1 }));
    assert!(matches!(receive(&rx), PasteOutcome::Cancelled { id: 2 }));
}

#[test]
fn background_submission_is_not_revived() {
    let fake = Fake::new();
    let calls = fake.calls.clone();
    let (worker, rx) = start(fake);
    worker.set_foreground(false);
    worker.submit(request(1, "x"));
    worker.set_foreground(true);
    assert!(matches!(receive(&rx), PasteOutcome::Cancelled { id: 1 }));
    worker.stop();
    assert!(calls.lock().unwrap().is_empty());
}

#[test]
fn requests_without_target_run_nothing() {
    let fake = Fake::new();
    let calls = fake.calls.clone();
    let (worker, rx) = PasteWorker::start(fake, 100);
    worker.submit(request(1, "x"));
    assert!(matches!(receive(&rx), PasteOutcome::Cancelled { id: 1 }));
    assert!(calls.lock().unwrap().is_empty());
    worker.set_target(Some(GAME));
    worker.submit(request(2, "y"));
    assert!(matches!(receive(&rx), PasteOutcome::Done { id: 2, .. }));
    worker.set_target(None);
    worker.submit(request(3, "z"));
    assert!(matches!(receive(&rx), PasteOutcome::Cancelled { id: 3 }));
    worker.stop();
    assert_eq!(*calls.lock().unwrap(), expected("y"));
}

#[test]
fn game_not_foreground_before_write_cancels_without_touching_clipboard() {
    let fake = Fake::new();
    fake.game_foreground.store(false, Ordering::SeqCst);
    let calls = fake.calls.clone();
    let (worker, rx) = start(fake);
    worker.submit(request(1, "x"));
    assert!(matches!(receive(&rx), PasteOutcome::Cancelled { id: 1 }));
    worker.stop();
    assert_eq!(
        *calls.lock().unwrap(),
        vec![Call::Wait(500), Call::Save, Call::Foreground(GAME)]
    );
}

#[test]
fn game_foreground_lost_at_key_down_cancels_and_restores_without_ui_event() {
    let mut fake = Fake::new();
    let calls = fake.calls.clone();
    let cancel_seen = fake.cancel_seen.clone();
    let game_foreground = fake.game_foreground.clone();
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    fake.blocked = Some((entered_tx, release_rx));
    let (worker, rx) = start(fake);
    worker.submit(request(1, "x"));
    entered_rx.recv_timeout(Duration::from_secs(10)).unwrap();
    worker.submit(request(2, "y"));
    game_foreground.store(false, Ordering::SeqCst);
    release_tx.send(()).unwrap();
    assert!(matches!(receive(&rx), PasteOutcome::Cancelled { id: 1 }));
    assert!(matches!(receive(&rx), PasteOutcome::Cancelled { id: 2 }));
    assert!(cancel_seen.load(Ordering::SeqCst));
    worker.stop();
    let mut expected = expected("x");
    expected.extend([Call::Wait(500), Call::Save, Call::Foreground(GAME)]);
    assert_eq!(*calls.lock().unwrap(), expected);
}

#[test]
fn clipboard_replaced_after_publication_cancels_send_and_checks_restore() {
    let mut fake = Fake::new();
    fake.replace_after_publish = true;
    let calls = fake.calls.clone();
    let cancel_seen = fake.cancel_seen.clone();
    let (worker, rx) = start(fake);
    worker.submit(request(1, "x"));
    assert_eq!(receive(&rx), PasteOutcome::Cancelled { id: 1 });
    assert!(cancel_seen.load(Ordering::SeqCst));
    worker.stop();
    assert_eq!(*calls.lock().unwrap(), expected("x"));
}

#[test]
fn clipboard_replaced_after_capture_cancels_before_writing_or_sending() {
    let mut fake = Fake::new();
    fake.replace_after_save = true;
    let calls = fake.calls.clone();
    let clipboard = fake.clipboard.clone();
    let (worker, rx) = start(fake);
    worker.submit(request(1, "x"));
    assert_eq!(receive(&rx), PasteOutcome::Cancelled { id: 1 });
    assert_eq!(*clipboard.lock().unwrap(), Some("new user copy"));
    assert_eq!(
        *calls.lock().unwrap(),
        [Call::Wait(500), Call::Save, Call::Foreground(GAME)]
    );
}

#[test]
fn paste_restores_only_the_sequence_published_by_its_request() {
    let mut fake = Fake::new();
    fake.replace_after_sleep = true;
    let calls = fake.calls.clone();
    let clipboard = fake.clipboard.clone();
    let (worker, rx) = start(fake);
    worker.submit(request(1, "x"));
    assert_eq!(
        receive(&rx),
        PasteOutcome::Done {
            id: 1,
            restored: false
        }
    );
    assert_eq!(*clipboard.lock().unwrap(), Some("new user copy"));
    assert_eq!(*calls.lock().unwrap(), expected("x"));
}

#[test]
fn modifiers_held_aborts_without_touching_clipboard() {
    let mut fake = Fake::new();
    fake.modifiers = false;
    let calls = fake.calls.clone();
    let (worker, rx) = start(fake);
    worker.submit(request(1, "x"));
    assert!(matches!(
        receive(&rx),
        PasteOutcome::ModifiersHeld { id: 1 }
    ));
    worker.stop();
    assert_eq!(*calls.lock().unwrap(), vec![Call::Wait(500)]);
}
#[test]
fn set_text_failure_skips_send() {
    let mut fake = Fake::new();
    fake.set_error = Some("set failed");
    let calls = fake.calls.clone();
    let (worker, rx) = start(fake);
    worker.submit(request(1, "x"));
    assert!(matches!(receive(&rx), PasteOutcome::Failed { id: 1, error } if error == "set failed"));
    worker.stop();
    assert_eq!(
        *calls.lock().unwrap(),
        vec![
            Call::Wait(500),
            Call::Save,
            Call::Foreground(GAME),
            Call::Set("x".into())
        ]
    );
}

#[test]
fn post_publish_failure_waits_without_restoring_with_an_unknown_sequence() {
    let mut fake = Fake::new();
    fake.post_publish_error = true;
    let calls = fake.calls.clone();
    let (worker, rx) = start(fake);
    worker.submit(request(1, "x"));
    assert!(matches!(receive(&rx), PasteOutcome::Failed { id: 1, error } if error == "set failed"));
    worker.stop();
    assert_eq!(
        *calls.lock().unwrap(),
        vec![
            Call::Wait(500),
            Call::Save,
            Call::Foreground(GAME),
            Call::Set("x".into()),
            Call::Sleep(120),
        ]
    );
}

#[test]
fn cancellation_after_publication_skips_send_but_waits_and_restores() {
    let mut fake = Fake::new();
    let calls = fake.calls.clone();
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    fake.set_blocked = Some((entered_tx, release_rx));
    let (worker, rx) = start(fake);
    worker.submit(request(1, "x"));
    entered_rx.recv_timeout(Duration::from_secs(10)).unwrap();
    worker.set_foreground(false);
    release_tx.send(()).unwrap();
    assert!(matches!(receive(&rx), PasteOutcome::Cancelled { id: 1 }));
    worker.stop();
    assert_eq!(
        *calls.lock().unwrap(),
        vec![
            Call::Wait(500),
            Call::Save,
            Call::Foreground(GAME),
            Call::Set("x".into()),
            Call::Sleep(120),
            Call::Restore("x".into()),
        ]
    );
}

#[test]
fn ending_wheel_mode_cancels_in_flight_and_queued_pastes_and_restores_clipboard() {
    let mut fake = Fake::new();
    let calls = fake.calls.clone();
    let clipboard = fake.clipboard.clone();
    let cancel_seen = fake.cancel_seen.clone();
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    fake.blocked = Some((entered_tx, release_rx));
    fake.restore_busy = 1;
    let (worker, rx) = start(fake);
    worker.submit_wheel(request(1, "first"), 10, false);
    entered_rx.recv_timeout(Duration::from_secs(10)).unwrap();
    assert_eq!(*clipboard.lock().unwrap(), Some("published text"));
    worker.submit_wheel(request(2, "purchase"), 10, true);
    worker.cancel_wheel(10);
    release_tx.send(()).unwrap();
    for id in [1, 2] {
        assert_eq!(receive(&rx), PasteOutcome::Cancelled { id });
    }
    assert!(cancel_seen.load(Ordering::SeqCst));
    assert_eq!(*clipboard.lock().unwrap(), Some("previous"));
    let mut expected = expected("first");
    expected.extend([Call::Sleep(50), Call::Restore("first".into())]);
    assert_eq!(*calls.lock().unwrap(), expected);

    worker.submit_wheel(request(3, "new mode"), 11, false);
    worker.cancel_wheel(10);
    assert_eq!(
        receive(&rx),
        PasteOutcome::Done {
            id: 3,
            restored: true
        }
    );
    worker.stop();
}

#[test]
fn capture_read_failure_skips_clipboard_writes_and_key_sends() {
    let mut fake = Fake::new();
    fake.save_error = Some(ClipboardError::Read);
    let calls = fake.calls.clone();
    let (worker, rx) = start(fake);
    worker.submit(request(1, "x"));
    assert!(
        matches!(receive(&rx), PasteOutcome::Failed { id: 1, error } if error == ClipboardError::Read.to_string())
    );
    worker.copy(2, 100);
    assert_eq!(
        receive(&rx),
        PasteOutcome::CopyFailed {
            id: 2,
            error: ClipboardError::Read.to_string()
        }
    );
    worker.stop();
    assert_eq!(
        *calls.lock().unwrap(),
        [Call::Wait(500), Call::Save, Call::Wait(500), Call::Save]
    );
}

#[test]
fn oversized_capture_reports_copy_failure_without_sending_keys() {
    let mut fake = Fake::new();
    fake.save_error = Some(ClipboardError::TooLarge);
    let calls = fake.calls.clone();
    let (worker, rx) = start(fake);
    worker.copy(1, 100);
    assert_eq!(
        receive(&rx),
        PasteOutcome::CopyFailed {
            id: 1,
            error: "클립보드 내용이 너무 커서 보존할 수 없어 작업하지 않았습니다".into(),
        }
    );
    worker.stop();
    assert_eq!(*calls.lock().unwrap(), [Call::Wait(500), Call::Save]);
}

#[test]
fn send_failure_still_waits_and_restores() {
    let mut fake = Fake::new();
    fake.send_run = (false, SendRun::Stopped);
    let calls = fake.calls.clone();
    let (worker, rx) = start(fake);
    worker.submit(request(1, "x"));
    assert!(matches!(receive(&rx), PasteOutcome::Failed { id: 1, .. }));
    worker.stop();
    assert_eq!(*calls.lock().unwrap(), expected("x"));
}

#[test]
fn blocked_v_down_still_reports_input_blocked_and_restores_once() {
    let mut fake = Fake::new();
    fake.send_run = (false, SendRun::Blocked);
    let calls = fake.calls.clone();
    let (worker, rx) = start(fake);
    worker.submit(request(1, "x"));
    assert!(matches!(
        receive(&rx),
        PasteOutcome::InputBlocked { id: Some(1), .. }
    ));
    worker.stop();
    assert_eq!(*calls.lock().unwrap(), expected("x"));
    assert_eq!(rx.try_recv(), Err(async_channel::TryRecvError::Closed));
}

#[test]
fn a_block_from_a_game_that_is_gone_does_not_warn_about_elevation() {
    for next in [None, Some(GAME + 1)] {
        for (chat, run, expected) in [
            (
                false,
                ChatRun::Untouched,
                Some(PasteOutcome::Cancelled { id: 1 }),
            ),
            (true, ChatRun::Untouched, None),
            (
                true,
                ChatRun::Stranded { v_down_sent: false },
                Some(PasteOutcome::ChatFailed {
                    error: "채팅 명령 전송이 중단됐습니다. 채팅 입력란을 확인하세요".into(),
                    elevation: None,
                }),
            ),
        ] {
            let (entered_tx, entered) = mpsc::channel();
            let (release, release_rx) = mpsc::channel();
            let mut fake = Fake::new();
            fake.send_run = (false, SendRun::Blocked);
            fake.chat_run = (run, SendRun::Blocked);
            fake.blocked = Some((entered_tx, release_rx));
            let (worker, rx) = start(fake);
            if chat {
                worker.submit_chat("/exit".into());
            } else {
                worker.submit(request(1, "x"));
            }
            entered.recv_timeout(Duration::from_secs(10)).unwrap();
            worker.set_target(next);
            release.send(()).unwrap();
            worker.stop();
            assert_eq!(rx.try_recv().ok(), expected, "{next:?} {run:?}");
        }
    }
}

#[test]
fn delivered_paste_with_interrupted_release_reports_done_and_restores_once() {
    for (sent, warning) in [
        (
            SendRun::Blocked,
            "붙여넣기 입력을 보냈습니다. 후속 키 입력이 차단됐습니다.",
        ),
        (
            SendRun::Stopped,
            "붙여넣기 입력을 보냈습니다. 후속 키 입력이 중단됐습니다.",
        ),
    ] {
        let mut fake = Fake::new();
        fake.send_run = (true, sent);
        let calls = fake.calls.clone();
        let (worker, rx) = start(fake);
        worker.submit(request(1, "x"));
        assert_eq!(
            receive(&rx),
            PasteOutcome::Done {
                id: 1,
                restored: true
            }
        );
        assert_eq!(receive(&rx), post_send_warning(warning));
        worker.stop();
        assert_eq!(*calls.lock().unwrap(), expected("x"));
        assert_eq!(rx.try_recv(), Err(async_channel::TryRecvError::Closed));
    }
}

#[test]
fn late_cancellation_keeps_delivered_search_and_purchase_done() {
    for submit in [PasteWorker::submit, PasteWorker::submit_purchase] {
        let mut fake = Fake::new();
        let calls = fake.calls.clone();
        let (entered_tx, entered_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        fake.sleep_blocked = Some((entered_tx, release_rx));
        let (worker, rx) = start(fake);
        submit(&worker, request(1, "x"));
        entered_rx.recv_timeout(Duration::from_secs(10)).unwrap();
        worker.set_foreground(false);
        release_tx.send(()).unwrap();
        assert_eq!(
            receive(&rx),
            PasteOutcome::Done {
                id: 1,
                restored: true
            }
        );
        worker.stop();
        assert_eq!(*calls.lock().unwrap(), expected("x"));
        assert_eq!(rx.try_recv(), Err(async_channel::TryRecvError::Closed));
    }
}

#[test]
fn skipped_restore_is_reported_without_failure() {
    let mut fake = Fake::new();
    fake.restored = Ok(false);
    let (worker, rx) = start(fake);
    worker.submit(request(1, "x"));
    assert!(matches!(
        receive(&rx),
        PasteOutcome::Done {
            id: 1,
            restored: false
        }
    ));
    worker.stop();
}

#[test]
fn restore_retries_open_contention_and_preserves_a_copy_made_during_it() {
    for replaced in [false, true] {
        let mut fake = Fake::new();
        fake.restore_busy = 2;
        fake.replace_while_restore_busy = replaced;
        let calls = fake.calls.clone();
        let clipboard = fake.clipboard.clone();
        let (worker, rx) = start(fake);
        worker.submit(request(1, "x"));
        assert_eq!(
            receive(&rx),
            PasteOutcome::Done {
                id: 1,
                restored: !replaced
            }
        );
        worker.stop();
        let mut expected = expected("x");
        expected.extend([
            Call::Sleep(50),
            Call::Restore("x".into()),
            Call::Sleep(100),
            Call::Restore("x".into()),
        ]);
        assert_eq!(*calls.lock().unwrap(), expected);
        let current = if replaced {
            "new user copy"
        } else {
            "previous"
        };
        assert_eq!(*clipboard.lock().unwrap(), Some(current));
    }
}

#[test]
fn restore_stops_retrying_after_three_backoffs() {
    let mut fake = Fake::new();
    fake.restore_busy = 4;
    let calls = fake.calls.clone();
    let (worker, rx) = start(fake);
    worker.submit(request(1, "x"));
    assert_eq!(
        receive(&rx),
        PasteOutcome::Done {
            id: 1,
            restored: false
        }
    );
    let error = ClipboardError::Open;
    assert_eq!(
        receive(&rx),
        post_send_warning(&format!(
            "붙여넣기 입력을 보냈습니다. 클립보드 복원 실패: {error}"
        ))
    );
    assert!(worker.is_unrestored_search(6));
    assert!(!worker.is_unrestored_search(7));
    worker.stop();
    let mut expected = expected("x");
    for delay in [50, 100, 150] {
        expected.extend([Call::Sleep(delay), Call::Restore("x".into())]);
    }
    assert_eq!(*calls.lock().unwrap(), expected);
}

/// 요청 하나를 끝까지 돌리고 센 것을 `(빌림, 못 되돌림, 보냄, 전경 잃음)`으로 돌려준다.
fn counted(fake: Fake, submit: impl FnOnce(&PasteWorker)) -> (u64, u64, u64, u64) {
    let (worker, _rx) = start(fake);
    submit(&worker);
    // 종료가 요청을 취소하지 않게 끝난 뒤에 멈춘다.
    while worker.has_pending() {
        std::thread::yield_now();
    }
    let SafetyCounts {
        clipboard_borrowed,
        clipboard_not_restored,
        sends,
        sends_focus_changed,
        ..
    } = worker.stop();
    (
        clipboard_borrowed,
        clipboard_not_restored,
        sends,
        sends_focus_changed,
    )
}

#[test]
fn only_a_clipboard_that_did_not_come_back_counts_as_not_restored() {
    let paste = |change: fn(&mut Fake)| {
        let mut fake = Fake::new();
        change(&mut fake);
        counted(fake, |worker| worker.submit(request(1, "x")))
    };
    assert_eq!(paste(|_| {}), (1, 0, 1, 0));
    assert_eq!(paste(|fake| fake.restore_busy = 4), (1, 1, 1, 0));
    assert_eq!(paste(|fake| fake.restore_busy = 3), (1, 0, 1, 0));
    assert_eq!(paste(|fake| fake.private_saved = true), (1, 1, 1, 0));
    // 다른 프로그램이 새로 쓴 내용은 남기는 것이 맞다.
    assert_eq!(paste(|fake| fake.restored = Ok(false)), (1, 0, 1, 0));
    assert_eq!(paste(|fake| fake.set_error = Some("x")), (0, 0, 0, 0));
    let lost = paste(|fake| {
        fake.set_error = Some("x");
        fake.set_restored = Some(false);
    });
    assert_eq!(lost, (1, 1, 0, 0));
    let rolled_back = paste(|fake| {
        fake.set_error = Some("x");
        fake.set_restored = Some(true);
    });
    assert_eq!(rolled_back, (1, 0, 0, 0));
    assert_eq!(
        counted(Fake::new(), |worker| worker.submit_chat("/hideout".into())),
        (0, 0, 1, 0)
    );
}

#[test]
fn a_game_that_left_the_foreground_while_sending_is_counted() {
    let mut fake = Fake::new();
    fake.background_after_copy = true;
    assert_eq!(counted(fake, |worker| worker.copy(1, 150)), (1, 0, 1, 1));
    assert_eq!(
        counted(Fake::new(), |worker| worker.copy(1, 150)),
        (1, 0, 1, 0)
    );
}

#[test]
fn restore_error_after_delivery_reports_done_and_preserves_all_diagnostics() {
    let error = ClipboardError::Write;
    for (sent, warning) in [
        (
            SendRun::Done,
            format!("붙여넣기 입력을 보냈습니다. 클립보드 복원 실패: {error}"),
        ),
        (
            SendRun::Blocked,
            format!(
                "붙여넣기 입력을 보냈습니다. 후속 키 입력이 차단됐습니다. 클립보드 복원 실패: {error}"
            ),
        ),
    ] {
        let mut fake = Fake::new();
        fake.send_run = (true, sent);
        fake.restored = Err(error);
        let calls = fake.calls.clone();
        let (worker, rx) = start(fake);
        worker.submit(request(1, "x"));
        assert_eq!(
            receive(&rx),
            PasteOutcome::Done {
                id: 1,
                restored: false
            }
        );
        assert_eq!(receive(&rx), post_send_warning(&warning));
        worker.stop();
        assert_eq!(*calls.lock().unwrap(), expected("x"));
        assert_eq!(rx.try_recv(), Err(async_channel::TryRecvError::Closed));
    }
}
#[test]
fn wheel_session_stops_at_end_and_keeps_cursor() {
    let entry = Entry {
        when: Vec::new(),
        name: "항목".into(),
        body: EntryBody::Strings(vec!["a".into(), "b".into()]),
    };
    let mut session = WheelSession {
        cursor: entry.first(),
        epoch: None,
        selection: Arc::new(PasteSelection {
            search: None,
            label: "상인/항목".into(),
            entry,
        }),
    };
    let start = session.cursor;
    assert_eq!(session.step(true), None);
    assert_eq!(session.cursor, start);
    assert_eq!(session.step(false), Some(Ok("b".into())));
    let end = session.cursor;
    assert_eq!(session.step(false), None);
    assert_eq!(session.cursor, end);
    assert_eq!(session.step(true), Some(Ok("a".into())));
}
#[test]
fn wheel_session_renders_template_and_propagates_length_error() {
    let entry = Entry {
        when: Vec::new(),
        name: "숫자".into(),
        body: EntryBody::Template {
            template: format!("{}{{n}}", "x".repeat(249)),
            n: NumberRange {
                start: 9,
                min: 9,
                max: 10,
            },
        },
    };
    let mut session = WheelSession {
        cursor: entry.first(),
        epoch: None,
        selection: Arc::new(PasteSelection {
            search: None,
            label: "상인/숫자".into(),
            entry,
        }),
    };
    assert_eq!(session.step(true).unwrap().unwrap_err().chars, 251);
    assert_eq!(session.cursor.n, 10);
    assert_eq!(session.step(true), None);
}

#[test]
fn regex_wheel_owns_generated_entry() {
    let strings = vec!["^(first)$".into(), "^(second)$".into()];
    let original_allocation = strings.as_ptr();
    let mut paste = PasteState::default();
    let request = paste
        .pick_generated("상인 정규식".into(), strings)
        .unwrap()
        .unwrap();
    assert_eq!(request.text, "^(first)$");
    assert!(paste.wheel.is_none(), "wheel must wait for Done");
    let done = |id| PasteOutcome::Done { id, restored: true };
    let pasted = paste.outcome(done(request.id)).unwrap();
    assert_eq!(pasted.key, "wheel");
    assert_eq!(pasted.level, NoticeLevel::Success);
    let snapshot = Arc::clone(&paste.wheel.as_ref().unwrap().selection);
    let EntryBody::Strings(strings) = &snapshot.entry.body else {
        panic!("generated strings must use the shared strings entry");
    };
    assert_eq!(
        strings.as_ptr(),
        original_allocation,
        "move the generated vector"
    );
    let step = paste.step(false).unwrap().unwrap();
    assert_eq!(step.text, "^(second)$");
    paste.outcome(done(step.id)).unwrap();
    assert!(Arc::ptr_eq(
        &snapshot,
        &paste.wheel.as_ref().unwrap().selection
    ));
}

#[test]
fn single_pattern_does_not_start_wheel() {
    let mut paste = PasteState::default();
    let request = paste
        .pick_generated("상인 정규식".into(), vec!["^(single)$".into()])
        .unwrap()
        .unwrap();
    assert!(
        paste
            .outcome(PasteOutcome::Done {
                id: request.id,
                restored: true,
            })
            .is_none()
    );
    assert!(paste.wheel.is_none());
    assert!(paste.step(false).is_none());
}

#[test]
fn oversized_generated_pattern_does_not_submit() {
    let mut paste = PasteState::default();
    let notice = paste
        .pick_generated("상인 정규식".into(), vec!["가".repeat(251)])
        .unwrap()
        .err()
        .unwrap();
    assert_eq!(notice.text, "상인 정규식: 250자를 넘습니다(251자)");
    assert!(paste.pending_id().is_none());
    assert!(paste.wheel.is_none());
}

#[test]
fn generated_patterns_use_same_clipboard_restore_worker() {
    let fake = Fake::new();
    let calls = fake.calls.clone();
    let (worker, rx) = start(fake);
    let mut paste = PasteState::default();
    let first = "^(first)$";
    let second = "^(second)$";
    let request = paste
        .pick_generated("상인 정규식".into(), vec![first.into(), second.into()])
        .unwrap()
        .unwrap();
    worker.submit(request);
    let outcome = receive(&rx);
    assert!(matches!(outcome, PasteOutcome::Done { restored: true, .. }));
    assert_eq!(paste.outcome(outcome).unwrap().key, "wheel");
    worker.submit(paste.step(false).unwrap().unwrap());
    let outcome = receive(&rx);
    assert!(matches!(outcome, PasteOutcome::Done { restored: true, .. }));
    assert_eq!(paste.outcome(outcome).unwrap().key, "wheel");
    worker.stop();
    assert_eq!(
        *calls.lock().unwrap(),
        expected(first)
            .into_iter()
            .chain(expected(second))
            .collect::<Vec<_>>()
    );
}

fn cancel_at_send(
    mut fake: Fake,
    submit: impl FnOnce(&PasteWorker),
) -> async_channel::Receiver<PasteOutcome> {
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    fake.blocked = Some((entered_tx, release_rx));
    let (worker, rx) = start(fake);
    submit(&worker);
    entered_rx.recv_timeout(Duration::from_secs(10)).unwrap();
    worker.set_foreground(false);
    release_tx.send(()).unwrap();
    worker.stop();
    rx
}

fn uncancelled_publish_loss(
    published: bool,
    submit: impl FnOnce(&PasteWorker),
) -> Vec<PasteOutcome> {
    let mut fake = Fake::new();
    fake.set_error = Some("set failed");
    fake.post_publish_error = published;
    fake.set_restored = Some(false);
    let (worker, rx) = start(fake);
    submit(&worker);
    let first = receive(&rx);
    worker.stop();
    std::iter::once(first)
        .chain(std::iter::from_fn(|| rx.try_recv().ok()))
        .collect()
}

#[test]
fn uncancelled_publish_loss_only_reports_paste_failure() {
    for submit in [PasteWorker::submit, PasteWorker::submit_purchase] {
        for published in [false, true] {
            assert_eq!(
                uncancelled_publish_loss(published, |w| submit(w, request(1, "x"))),
                [PasteOutcome::Failed {
                    id: 1,
                    error: "set failed".into()
                }]
            );
        }
    }
}

#[test]
fn uncancelled_publish_loss_only_reports_chat_failure() {
    for published in [false, true] {
        assert_eq!(
            uncancelled_publish_loss(published, |w| w.submit_chat("/exit".into())),
            [PasteOutcome::ChatFailed {
                error: "set failed".into(),
                elevation: None
            }]
        );
    }
}

fn cancel_during_publish(
    published: bool,
    restored: Option<bool>,
    submit: impl FnOnce(&PasteWorker),
) -> Vec<PasteOutcome> {
    let mut fake = Fake::new();
    fake.set_error = Some("set failed");
    fake.post_publish_error = published;
    fake.set_restored = restored;
    let (entered_tx, entered_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    fake.set_blocked = Some((entered_tx, release_rx));
    let (worker, rx) = start(fake);
    submit(&worker);
    entered_rx.recv_timeout(Duration::from_secs(10)).unwrap();
    worker.set_foreground(false);
    release_tx.send(()).unwrap();
    worker.stop();
    std::iter::from_fn(|| rx.try_recv().ok()).collect()
}

#[test]
fn cancelled_paste_keeps_publish_loss_warning() {
    for submit in [PasteWorker::submit, PasteWorker::submit_purchase] {
        for published in [false, true] {
            assert_eq!(
                cancel_during_publish(published, Some(false), |w| submit(w, request(1, "x"))),
                [
                    PasteOutcome::Cancelled { id: 1 },
                    post_send_warning("클립보드 내용을 복원하지 못했습니다"),
                ]
            );
        }
    }
}

#[test]
fn cancelled_chat_keeps_publish_loss_warning() {
    let chat = |w: &PasteWorker| w.submit_chat("/exit".into());
    for published in [false, true] {
        assert_eq!(
            cancel_during_publish(published, Some(false), chat),
            [post_send_warning("클립보드 내용을 복원하지 못했습니다")]
        );
    }
    for restored in [None, Some(true)] {
        assert!(cancel_during_publish(false, restored, chat).is_empty());
    }
}

#[test]
fn cancelled_paste_warns_once_when_clipboard_restore_fails() {
    for submit in [PasteWorker::submit, PasteWorker::submit_purchase] {
        let mut fake = Fake::new();
        let calls = fake.calls.clone();
        fake.restored = Err(ClipboardError::Open);
        let rx = cancel_at_send(fake, |worker| submit(worker, request(1, "x")));
        let calls = calls.lock().unwrap();
        assert_eq!(
            calls
                .iter()
                .filter(|call| matches!(call, Call::Restore(_)))
                .count(),
            4
        );
        assert_eq!(rx.try_recv().unwrap(), PasteOutcome::Cancelled { id: 1 });
        assert_eq!(
            rx.try_recv().unwrap(),
            post_send_warning("클립보드 내용을 복원하지 못했습니다")
        );
        assert_eq!(rx.try_recv(), Err(async_channel::TryRecvError::Closed));
    }
}

#[test]
fn cancelled_chat_keeps_restore_warning_even_after_opening_chat() {
    for (run, sent) in [
        (ChatRun::Untouched, SendRun::Stopped),
        (ChatRun::Untouched, SendRun::Blocked),
        (ChatRun::Stranded { v_down_sent: false }, SendRun::Stopped),
    ] {
        let mut fake = Fake::new();
        fake.chat_run = (run, sent);
        fake.restored = Err(ClipboardError::Write);
        let rx = cancel_at_send(fake, |worker| worker.submit_chat("/exit".into()));
        if matches!(run, ChatRun::Stranded { .. }) {
            assert!(matches!(rx.try_recv(), Ok(PasteOutcome::ChatFailed { .. })));
        } else if sent == SendRun::Blocked {
            assert!(matches!(
                rx.try_recv(),
                Ok(PasteOutcome::InputBlocked { id: None, .. })
            ));
        }
        assert_eq!(
            rx.try_recv().unwrap(),
            post_send_warning("클립보드 내용을 복원하지 못했습니다")
        );
        assert_eq!(rx.try_recv(), Err(async_channel::TryRecvError::Closed));
    }
}

#[test]
fn guide_view_change_preserves_in_flight_chat() {
    let mut fake = Fake::new();
    let cancelled = fake.cancel_seen.clone();
    let (entered, waiting) = mpsc::channel();
    let (release, gate) = mpsc::channel();
    fake.blocked = Some((entered, gate));
    let (worker, rx) = start(fake);
    worker.submit_chat("/hideout".into());
    waiting.recv_timeout(Duration::from_secs(10)).unwrap();
    worker.copy(1, 100);
    worker.submit(request(2, "search"));
    worker.submit_purchase(request(3, "purchase"));
    worker.write("keep".into(), "write", 6);
    worker.cancel_view_requests();
    release.send(()).unwrap();
    assert_eq!(receive(&rx), PasteOutcome::CopyCancelled { id: 1 });
    assert_eq!(receive(&rx), PasteOutcome::Cancelled { id: 2 });
    assert_eq!(receive(&rx), PasteOutcome::Cancelled { id: 3 });
    assert_eq!(receive(&rx), PasteOutcome::Written { label: "write" });
    assert!(!cancelled.load(Ordering::SeqCst));
}
