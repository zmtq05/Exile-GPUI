use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use std::time::Duration;

use exile_app::omni::PasteState;
use exile_app::paste::{
    PasteBackend, PasteOutcome, PasteRequest, PasteSelection, PasteWorker, SetTextError, WheelSession,
};
use exile_core::search_strings::{Entry, EntryBody, NumberRange};
use exile_platform::send::{Step, paste_steps};

#[derive(Debug, PartialEq)]
enum Call {
    Wait(u32),
    Save,
    Foreground(u32),
    Set(String),
    Send(Vec<Step>, u32),
    Sleep(u32),
    Restore(String),
}

const GAME: u32 = 4242;

struct Fake {
    calls: Arc<Mutex<Vec<Call>>>,
    modifiers: bool,
    save_error: bool,
    set_error: bool,
    post_publish_error: bool,
    set_blocked: Option<(mpsc::Sender<()>, mpsc::Receiver<()>)>,
    send_ok: bool,
    restored: Result<bool, String>,
    blocked: Option<(mpsc::Sender<()>, mpsc::Receiver<()>)>,
    cancel_seen: Arc<AtomicBool>,
    /// 게임 프로세스가 실제 전경인지. UI 전경 알림과 따로 바꾼다.
    game_foreground: Arc<AtomicBool>,
}
impl Fake {
    fn new() -> Self {
        Self {
            calls: Arc::default(),
            modifiers: true,
            save_error: false,
            set_error: false,
            send_ok: true,
            restored: Ok(true),
            blocked: None,
            cancel_seen: Arc::default(),
            post_publish_error: false,
            set_blocked: None,
            game_foreground: Arc::new(AtomicBool::new(true)),
        }
    }
    fn record(&self, call: Call) {
        self.calls.lock().unwrap().push(call);
    }
}
impl PasteBackend for Fake {
    type Saved = ();
    fn wait_modifiers_released(&mut self, ms: u32) -> bool {
        self.record(Call::Wait(ms));
        self.modifiers
    }
    fn save(&mut self) -> Result<(), String> {
        self.record(Call::Save);
        if self.save_error {
            Err("save failed".into())
        } else {
            Ok(())
        }
    }
    fn game_foreground(&mut self, pid: u32) -> bool {
        self.record(Call::Foreground(pid));
        self.game_foreground.load(Ordering::SeqCst)
    }
    fn set_text(&mut self, _: &(), text: &str) -> Result<(), SetTextError> {
        self.record(Call::Set(text.into()));
        if let Some((entered, release)) = self.set_blocked.take() {
            entered.send(()).unwrap();
            release.recv_timeout(Duration::from_secs(10)).unwrap();
        }
        if self.set_error || self.post_publish_error {
            Err(SetTextError {
                error: "set failed".into(),
                published: self.post_publish_error,
            })
        } else {
            Ok(())
        }
    }
    fn send(&mut self, steps: &[Step], cancel: &AtomicBool, pid: u32) -> bool {
        self.record(Call::Send(steps.to_vec(), pid));
        if let Some((entered, release)) = self.blocked.take() {
            entered.send(()).unwrap();
            release.recv_timeout(Duration::from_secs(10)).unwrap();
        }
        // platform::send::run처럼 키 누름 직전 대상 확인이 실패하면 취소로 기록한다.
        if !self.game_foreground.load(Ordering::SeqCst) {
            cancel.store(true, Ordering::SeqCst);
        }
        let cancelled = cancel.load(Ordering::SeqCst);
        self.cancel_seen.store(cancelled, Ordering::SeqCst);
        self.send_ok && !cancelled
    }
    fn sleep_ms(&mut self, ms: u32) {
        self.record(Call::Sleep(ms));
    }
    fn restore_if_unchanged(&mut self, _: &(), ours: &str) -> Result<bool, String> {
        self.record(Call::Restore(ours.into()));
        self.restored.clone()
    }
}
fn request(id: u64, text: &str) -> PasteRequest {
    PasteRequest {
        id,
        text: text.into(),
        label: format!("vendor/{id}"),
    }
}
/// 게임에 연결된 작업자. 대상이 없으면 요청을 실행하지 않는다.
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
        Call::Send(paste_steps(100), GAME),
        Call::Sleep(120),
        Call::Restore(text.into()),
    ]
}
fn receive(rx: &async_channel::Receiver<PasteOutcome>) -> PasteOutcome {
    let start = std::time::Instant::now();
    loop {
        match rx.try_recv() {
            Ok(outcome) => return outcome,
            Err(async_channel::TryRecvError::Closed) => panic!("worker closed before outcome"),
            Err(async_channel::TryRecvError::Empty) => {
                assert!(
                    start.elapsed() < Duration::from_secs(10),
                    "worker outcome timed out"
                );
                std::thread::sleep(Duration::from_millis(1));
            }
        }
    }
}

// 대기값, 단계 순서, 복원 누락을 검출한다.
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
fn foreground_loss_drops_queued_requests() {
    foreground_loss(false);
}
#[test]
fn foreground_return_does_not_revive_cancelled_request() {
    foreground_loss(true);
}

// 진행 중에 stop을 부르면 대기 요청은 백엔드를 부르지 않고 취소된다.
// stop은 진행 중 요청이 송신을 멈추고 대기와 조건부 복원을 마친 뒤에 돌아온다.
#[test]
fn stop_during_active_request_cancels_queue_and_waits_for_restore() {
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
    let (stopped_tx, stopped_rx) = mpsc::channel();
    let calls_at_stop = calls.clone();
    let stopper = std::thread::spawn(move || {
        worker.stop();
        stopped_tx
            .send(calls_at_stop.lock().unwrap().len())
            .unwrap();
    });
    assert!(
        stopped_rx.recv_timeout(Duration::from_millis(200)).is_err(),
        "송신이 막힌 동안 stop이 돌아오면 안 된다"
    );
    release_tx.send(()).unwrap();
    let recorded = stopped_rx.recv_timeout(Duration::from_secs(10)).unwrap();
    stopper.join().unwrap();
    assert_eq!(recorded, expected("x").len(), "stop은 복원 뒤에 돌아온다");
    assert_eq!(*calls.lock().unwrap(), expected("x"));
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

// 게임에 연결되지 않은 작업자는 요청을 받아도 백엔드를 부르지 않는다.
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

// UI의 전경 알림이 늦거나 사라져도 클립보드를 바꾸기 직전에 실제 전경을 확인한다.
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

// 송신 중 게임이 전경을 잃으면 UI 알림 없이도 남은 키를 멈추고 복원하며, 대기 요청은 클립보드를 건드리지 않는다.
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
    fake.set_error = true;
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
fn post_publish_failure_waits_and_restores_before_failed_outcome() {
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
            Call::Restore("x".into()),
        ]
    );
}

#[test]
fn post_publish_failure_with_skipped_restore_keeps_failed_outcome() {
    let mut fake = Fake::new();
    fake.post_publish_error = true;
    fake.restored = Ok(false);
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
            Call::Restore("x".into()),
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
fn save_failure_skips_write() {
    let mut fake = Fake::new();
    fake.save_error = true;
    let calls = fake.calls.clone();
    let (worker, rx) = start(fake);
    worker.submit(request(1, "x"));
    assert!(matches!(receive(&rx), PasteOutcome::Failed { id: 1, .. }));
    worker.stop();
    assert_eq!(*calls.lock().unwrap(), vec![Call::Wait(500), Call::Save]);
}
#[test]
fn send_failure_still_waits_and_restores() {
    let mut fake = Fake::new();
    fake.send_ok = false;
    let calls = fake.calls.clone();
    let (worker, rx) = start(fake);
    worker.submit(request(1, "x"));
    assert!(matches!(receive(&rx), PasteOutcome::Failed { id: 1, .. }));
    worker.stop();
    assert_eq!(*calls.lock().unwrap(), expected("x"));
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
fn restore_error_is_reported() {
    let mut fake = Fake::new();
    fake.restored = Err("restore failed".into());
    let (worker, rx) = start(fake);
    worker.submit(request(1, "x"));
    assert!(
        matches!(receive(&rx), PasteOutcome::Failed { id: 1, error } if error == "restore failed")
    );
    worker.stop();
}
#[test]
fn wheel_session_stops_at_end_and_keeps_cursor() {
    let entry = Entry {
        name: "항목".into(),
        body: EntryBody::Strings(vec!["a".into(), "b".into()]),
    };
    let mut session = WheelSession {
        cursor: entry.first(),
        selection: Arc::new(PasteSelection {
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
        selection: Arc::new(PasteSelection {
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
    assert_eq!(request.label, "상인 정규식");
    assert!(paste.wheel.is_none(), "wheel must wait for Done");
    let done = |id| PasteOutcome::Done {
        id,
        restored: true,
    };
    assert_eq!(paste.outcome(done(request.id)).unwrap().key, "wheel");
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
