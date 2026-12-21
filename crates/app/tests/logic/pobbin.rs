use std::{
    collections::{BTreeMap, VecDeque},
    future::Future,
    io,
    path::PathBuf,
    pin::Pin,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    task::{Context, Poll},
    time::Duration,
};

use exile_app::{
    pobbin::{fetch_raw, import_text},
    session::Session,
    slots::{ImportTarget, ImportedPob, SlotBank},
};
use exile_core::{
    datapack::DataPack,
    guide::{Guide, guide_files_in, read_guide_files},
    http_identity,
    pob::{self, NetworkFailure, PobError, PobbinRef, link},
    settings::Settings,
    state::{Loaded, SlotState},
};
use futures::{
    AsyncRead, FutureExt,
    channel::oneshot,
    future::{BoxFuture, pending},
};
use gpui::{BackgroundExecutor, Task, TestAppContext, TestDispatcher};
use http_client::{
    AsyncBody, HttpClient, Method, RedirectPolicy, Request, Response, Url, http::HeaderValue,
};

const LIMIT: usize = 2 * 1024 * 1024;
const CODE: &str = include_str!("../../../core/tests/fixtures/pob/urlsafe_unpadded.txt");
const XML: &str = include_str!("../../../core/tests/fixtures/pob/fixed_build.xml");
type Reply = anyhow::Result<Response<AsyncBody>>;

struct FakeClient {
    replies: Mutex<VecDeque<BoxFuture<'static, Reply>>>,
    requests: Mutex<Vec<Request<AsyncBody>>>,
    user_agent: HeaderValue,
}

impl FakeClient {
    fn new(replies: Vec<BoxFuture<'static, Reply>>) -> Arc<Self> {
        Arc::new(Self {
            replies: Mutex::new(replies.into()),
            requests: Mutex::new(Vec::new()),
            user_agent: HeaderValue::from_str(
                &http_identity::user_agent(env!("CARGO_PKG_VERSION")).unwrap(),
            )
            .unwrap(),
        })
    }

    fn count(&self) -> usize {
        self.requests.lock().unwrap().len()
    }
}

impl HttpClient for FakeClient {
    fn user_agent(&self) -> Option<&HeaderValue> {
        Some(&self.user_agent)
    }

    fn proxy(&self) -> Option<&Url> {
        None
    }

    fn send(&self, request: Request<AsyncBody>) -> BoxFuture<'static, Reply> {
        self.requests.lock().unwrap().push(request);
        self.replies
            .lock()
            .unwrap()
            .pop_front()
            .expect("unexpected HTTP request; no real network is available")
    }
}

fn response(status: u16, body: impl Into<AsyncBody>) -> Reply {
    Ok(Response::builder()
        .status(status)
        .body(body.into())
        .unwrap())
}

fn immediate(status: u16, body: impl Into<AsyncBody>) -> BoxFuture<'static, Reply> {
    futures::future::ready(response(status, body)).boxed()
}

fn delayed() -> (
    oneshot::Sender<Response<AsyncBody>>,
    BoxFuture<'static, Reply>,
) {
    let (tx, rx) = oneshot::channel();
    (tx, async move { Ok(rx.await?) }.boxed())
}

struct Clock {
    dispatcher: Arc<TestDispatcher>,
    executor: BackgroundExecutor,
}

impl Clock {
    fn new() -> Self {
        let dispatcher = Arc::new(TestDispatcher::new(10));
        let executor = BackgroundExecutor::new(dispatcher.clone());
        Self {
            dispatcher,
            executor,
        }
    }

    // Deliberately do not call BackgroundExecutor::run_until_parked: that helper
    // advances to future timers in this pinned revision.
    fn drain(&self) {
        self.dispatcher.run_until_parked();
    }

    fn advance(&self, duration: Duration) {
        self.dispatcher.advance_clock(duration);
        self.drain();
    }

    fn fetch(&self, client: Arc<dyn HttpClient>) -> Task<Result<String, PobError>> {
        let executor = self.executor.clone();
        self.executor.spawn(async move {
            let reference = PobbinRef {
                user: None,
                id: "synthetic".into(),
            };
            fetch_raw(client, &reference, &executor).await
        })
    }

    fn import(
        &self,
        text: &str,
        pack: Arc<DataPack>,
        client: Arc<dyn HttpClient>,
    ) -> Task<Result<ImportedPob, PobError>> {
        self.executor.spawn(import_text(
            text.into(),
            pack,
            client,
            self.executor.clone(),
        ))
    }
}

fn completed<T>(task: impl Future<Output = T>) -> T {
    task.now_or_never()
        .expect("manual dispatcher should have completed the operation")
}

fn fixtures() -> (Arc<DataPack>, Guide) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
    let pack = Arc::new(
        DataPack::load(&root.join("datapack-mini"), exile_core::game::Game::Poe1).unwrap(),
    );
    let guide = read_guide_files(&guide_files_in(&root.join("guide/valid"))).unwrap();
    (pack, guide)
}

fn session(pack: Arc<DataPack>, guide: Guide, loaded: BTreeMap<u8, Loaded<SlotState>>) -> Session {
    let bank = SlotBank::new(loaded, 1, &pack, &guide).unwrap();
    Session::new(pack, guide, bank, &Settings::default()).unwrap()
}

struct DropFlag(Arc<AtomicBool>);
impl Drop for DropFlag {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

struct BodyReader {
    remaining: usize,
    read: Arc<AtomicUsize>,
    polled: Arc<AtomicBool>,
    dropped: DropFlag,
    stall: bool,
    fail: bool,
}

impl AsyncRead for BodyReader {
    fn poll_read(
        mut self: Pin<&mut Self>,
        _: &mut Context<'_>,
        buffer: &mut [u8],
    ) -> Poll<io::Result<usize>> {
        self.polled.store(true, Ordering::SeqCst);
        if self.remaining != 0 {
            let count = buffer.len().min(self.remaining);
            buffer[..count].fill(b'x');
            self.remaining -= count;
            self.read.fetch_add(count, Ordering::SeqCst);
            return Poll::Ready(Ok(count));
        }
        if self.fail {
            Poll::Ready(Err(io::Error::other("synthetic body failure")))
        } else if self.stall {
            Poll::Pending
        } else {
            Poll::Ready(Ok(0))
        }
    }
}

fn reader(length: usize, stall: bool, fail: bool) -> BodyReader {
    BodyReader {
        remaining: length,
        read: Arc::new(AtomicUsize::new(0)),
        polled: Arc::new(AtomicBool::new(false)),
        dropped: DropFlag(Arc::new(AtomicBool::new(false))),
        stall,
        fail,
    }
}

#[test]
fn normal_and_user_raw_url_use_registered_client() {
    let clock = Clock::new();
    let cx = TestAppContext::build((*clock.dispatcher).clone(), None);
    let canonical = "https://pobb.in/Ab_12-/raw";
    let cases = [
        ("https://pobb.in/Ab_12-", canonical),
        (
            "http://pobb.in/u/synthetic/Ab_12-/",
            "https://pobb.in/u/synthetic/Ab_12-/raw",
        ),
        (
            "https://pobb.in/u/합성/Ab_12-",
            "https://pobb.in/u/%ED%95%A9%EC%84%B1/Ab_12-/raw",
        ),
        (
            "https://pobb.in/u/%ED%95%A9%EC%84%B1/Ab_12-",
            "https://pobb.in/u/%ED%95%A9%EC%84%B1/Ab_12-/raw",
        ),
        (
            "PoBB.In/u/%ed%95%a9%ec%84%b1%20test/Ab_12-/#build",
            "https://pobb.in/u/%ED%95%A9%EC%84%B1%20test/Ab_12-/raw",
        ),
        (
            "https://pobb.in/u/합성 예제/Ab_12-",
            "https://pobb.in/u/%ED%95%A9%EC%84%B1%20%EC%98%88%EC%A0%9C/Ab_12-/raw",
        ),
        (
            "https://pobb.in/u/합성 예제/Ab_12-#build",
            "https://pobb.in/u/%ED%95%A9%EC%84%B1%20%EC%98%88%EC%A0%9C/Ab_12-/raw",
        ),
        ("pobb.in/Ab_12-", canonical),
        ("\u{2003}PoBB.In/Ab_12-#build\u{00a0}", canonical),
        ("https://pobb.in/Ab_12-#build", canonical),
        ("\u{00a0}https://pobb.in/Ab_12-#build\u{2003}", canonical),
    ];
    let fake = FakeClient::new(cases.iter().map(|_| immediate(200, CODE)).collect());
    cx.update(|cx| cx.set_http_client(fake.clone()));
    let (pack, _) = fixtures();
    for (input, expected_url) in cases {
        let client = cx.read(|cx| cx.http_client());
        let task = clock.import(input, pack.clone(), client);
        clock.drain();
        let imported = completed(task).unwrap();
        assert_eq!(imported.raw, CODE);
        assert_eq!(imported.pob, pob::parse(XML, &pack).unwrap());
        let requests = fake.requests.lock().unwrap();
        let request = requests.last().unwrap();
        assert_eq!(request.uri().to_string(), expected_url, "{input:?}");
        assert_eq!(request.method(), Method::GET);
        assert_eq!(
            request.extensions().get::<RedirectPolicy>(),
            Some(&RedirectPolicy::NoFollow)
        );
    }
    assert_eq!(fake.count(), cases.len());
    cx.quit();
}

#[test]
fn not_found_network_and_status_errors_are_distinct() {
    let clock = Clock::new();
    let fake = FakeClient::new(vec![
        immediate(404, "synthetic missing"),
        futures::future::ready(Err(anyhow::anyhow!("synthetic transport failure"))).boxed(),
        immediate(503, "synthetic unavailable"),
        immediate(302, "synthetic redirect"),
    ]);
    for expected in [
        PobError::NotFound,
        PobError::Network(NetworkFailure::Transport),
        PobError::Network(NetworkFailure::Http(503)),
        PobError::Network(NetworkFailure::Http(302)),
    ] {
        let task = clock.fetch(fake.clone());
        clock.drain();
        let error = completed(task).unwrap_err();
        assert_eq!(error, expected);
        if matches!(error, PobError::Network(_)) {
            assert!(
                error
                    .to_string()
                    .contains("링크에서 코드를 받지 못함, 코드를 직접 붙여넣어 주세요")
            );
        }
    }
    assert_eq!(fake.count(), 4);
}

#[test]
fn body_stall_times_out_whole_request() {
    let clock = Clock::new();
    let body = reader(7, true, false);
    let polled = body.polled.clone();
    let dropped = body.dropped.0.clone();
    let timer_executor = clock.executor.clone();
    let fake = FakeClient::new(vec![
        async move {
            timer_executor.timer(Duration::from_secs(6)).await;
            response(200, AsyncBody::from_reader(body))
        }
        .boxed(),
    ]);
    let mut task = clock.fetch(fake);
    clock.drain();
    assert!(!polled.load(Ordering::SeqCst));
    clock.advance(Duration::from_secs(6));
    assert!(polled.load(Ordering::SeqCst));
    assert!((&mut task).now_or_never().is_none());
    clock.advance(Duration::from_millis(3999));
    assert!((&mut task).now_or_never().is_none());
    clock.advance(Duration::from_millis(1));
    assert_eq!(
        completed(task),
        Err(PobError::Network(NetworkFailure::Timeout))
    );
    assert!(dropped.load(Ordering::SeqCst));
}

#[test]
fn exact_two_mib_allowed_plus_one_rejected() {
    let clock = Clock::new();
    for (length, accepted) in [(LIMIT, true), (LIMIT + 1, false), (LIMIT + 4096, false)] {
        let body = reader(length, false, false);
        let read = body.read.clone();
        let fake = FakeClient::new(vec![immediate(200, AsyncBody::from_reader(body))]);
        let task = clock.fetch(fake);
        clock.drain();
        let result = completed(task);
        if accepted {
            let raw = result.unwrap();
            assert_eq!(raw.len(), LIMIT);
            assert!(raw.bytes().all(|byte| byte == b'x'));
        } else {
            assert_eq!(result, Err(PobError::TooLarge { limit: LIMIT }));
        }
        assert_eq!(read.load(Ordering::SeqCst), length.min(LIMIT + 1));
    }
}

#[test]
fn timeout_drops_pending_request() {
    let clock = Clock::new();
    let dropped = Arc::new(AtomicBool::new(false));
    let guard = DropFlag(dropped.clone());
    let fake = FakeClient::new(vec![
        async move {
            let _guard = guard;
            pending::<Reply>().await
        }
        .boxed(),
    ]);
    let mut task = clock.fetch(fake.clone());
    clock.drain();
    assert_eq!(fake.count(), 1);
    assert!(!dropped.load(Ordering::SeqCst));
    clock.advance(Duration::from_millis(9999));
    assert!((&mut task).now_or_never().is_none());
    clock.advance(Duration::from_millis(1));
    assert_eq!(
        completed(task),
        Err(PobError::Network(NetworkFailure::Timeout))
    );
    assert!(dropped.load(Ordering::SeqCst));
}

#[test]
fn body_read_failure_is_transport_error() {
    let clock = Clock::new();
    let fake = FakeClient::new(vec![immediate(
        200,
        AsyncBody::from_reader(reader(7, false, true)),
    )]);
    let task = clock.fetch(fake);
    clock.drain();
    assert_eq!(
        completed(task),
        Err(PobError::Network(NetworkFailure::Transport))
    );
}

#[test]
fn dropping_import_cancels_pending_network() {
    let clock = Clock::new();
    let dropped = Arc::new(AtomicBool::new(false));
    let guard = DropFlag(dropped.clone());
    let fake = FakeClient::new(vec![
        async move {
            let _guard = guard;
            pending::<Reply>().await
        }
        .boxed(),
    ]);
    let (pack, _) = fixtures();
    let task = clock.import("https://pobb.in/synthetic", pack, fake);
    clock.drain();
    assert!(!dropped.load(Ordering::SeqCst));
    drop(task);
    clock.drain();
    assert!(dropped.load(Ordering::SeqCst));
}

#[test]
fn guide_picker_starts_only_one_import_while_a_link_is_pending() {
    use exile_app::app::{ImportOrigin, SlotImportError, SlotOverlay};

    let clock = Clock::new();
    let (pack, guide) = fixtures();
    let mut session = session(pack.clone(), guide, BTreeMap::new());
    let mut slots = SlotOverlay::default();
    slots.open(&mut Default::default(), &mut Default::default());
    let (reply, delayed_body) = delayed();
    let fake = FakeClient::new(vec![delayed_body, immediate(200, CODE)]);
    let (tx, rx) = async_channel::unbounded();
    let spawn = |token| {
        let task = clock.import("https://pobb.in/synthetic", pack.clone(), fake.clone());
        let tx = tx.clone();
        clock.executor.spawn(async move {
            let _ = tx.try_send((token, task.await.map_err(SlotImportError::Pob)));
        })
    };

    for _ in 0..2 {
        slots
            .start_import(&mut session, ImportOrigin::Guide, ImportTarget::New, spawn)
            .unwrap();
        clock.drain();
    }
    reply.send(response(200, CODE).unwrap()).ok().unwrap();
    clock.drain();
    assert!(slots.pending_guide_import(&session).is_some());
    while let Ok((token, result)) = rx.try_recv() {
        slots
            .finish_import(&mut session, token, result, "synthetic")
            .unwrap()
            .unwrap();
    }
    assert_eq!(
        session.slot_state(2).unwrap().pob.as_ref().unwrap().raw,
        CODE
    );
    assert!(
        session.slot_state(3).is_none(),
        "one link occupied two slots"
    );
    assert_eq!(fake.count(), 1);
    assert!(slots.pending_guide_import(&session).is_none());
}

#[test]
fn newer_import_wins_on_same_slot() {
    let clock = Clock::new();
    let (pack, guide) = fixtures();
    let mut session = session(pack.clone(), guide, BTreeMap::new());
    let (old_tx, old_reply) = delayed();
    let (new_tx, new_reply) = delayed();
    let fake = FakeClient::new(vec![old_reply, new_reply]);
    let old_token = session.begin_import(ImportTarget::Current).unwrap();
    let old_task = clock.import("https://pobb.in/old-synthetic", pack.clone(), fake.clone());
    clock.drain();
    let new_token = session.begin_import(ImportTarget::Current).unwrap();
    let new_task = clock.import("https://pobb.in/new-synthetic", pack, fake.clone());
    clock.drain();
    new_tx.send(response(200, CODE).unwrap()).ok().unwrap();
    clock.drain();
    assert!(session.finish_import(new_token, completed(new_task), "new"));
    old_tx.send(response(200, XML).unwrap()).ok().unwrap();
    clock.drain();
    assert!(!session.finish_import(old_token, completed(old_task), "old"));
    let saved = session.slot_state(1).unwrap().pob.as_ref().unwrap();
    assert_eq!(saved.raw, CODE);
    assert_eq!(saved.imported_at, "new");
    assert_eq!(fake.count(), 2);
}

#[test]
fn deleted_slot_rejects_late_import() {
    let clock = Clock::new();
    let (pack, guide) = fixtures();
    let mut session = session(pack.clone(), guide, BTreeMap::new());
    let (tx, reply) = delayed();
    let fake = FakeClient::new(vec![reply]);
    let token = session.begin_import(ImportTarget::Current).unwrap();
    let task = clock.import("https://pobb.in/synthetic", pack, fake);
    clock.drain();
    let epoch = session.slot_epoch(token.slot);
    session.delete_slot(token.slot).unwrap();
    assert_ne!(session.slot_epoch(token.slot), epoch);
    tx.send(response(200, CODE).unwrap()).ok().unwrap();
    clock.drain();
    assert!(!session.finish_import(token, completed(task), "late"));
    assert!(session.slot_state(1).unwrap().pob.is_none());
}

#[test]
fn other_slot_selection_does_not_retarget_result() {
    let clock = Clock::new();
    let (pack, guide) = fixtures();
    let mut session = session(pack.clone(), guide, BTreeMap::new());
    let fake = FakeClient::new(vec![immediate(200, XML)]);
    let second = session.begin_import(ImportTarget::New).unwrap();
    let second_task = clock.import("https://pobb.in/second-synthetic", pack.clone(), fake);
    clock.drain();
    assert!(session.finish_import(second, completed(second_task), "second"));
    let second_state = session.slot_state(second.slot).unwrap().clone();
    let (tx, reply) = delayed();
    let fake = FakeClient::new(vec![reply]);
    let first = session.begin_import(ImportTarget::Current).unwrap();
    let first_task = clock.import("https://pobb.in/first-synthetic", pack, fake);
    clock.drain();
    session.select_slot(second.slot).unwrap();
    tx.send(response(200, CODE).unwrap()).ok().unwrap();
    clock.drain();
    assert!(session.finish_import(first, completed(first_task), "first"));
    assert_eq!(session.active_slot(), second.slot);
    assert_eq!(session.slot_state(second.slot).unwrap(), &second_state);
    let pob = session
        .slot_state(first.slot)
        .unwrap()
        .pob
        .as_ref()
        .unwrap();
    assert_eq!(pob.raw, CODE);
    assert_eq!(pob.imported_at, "first");
}

#[test]
fn direct_code_import_needs_no_contact() {
    let clock = Clock::new();
    let (pack, _) = fixtures();
    let fake = FakeClient::new(Vec::new());
    for input in [
        CODE,
        XML,
        &format!("\t {CODE}\r\n"),
        &format!("\t {XML}\r\n"),
    ] {
        let mut future = Box::pin(import_text(
            input.into(),
            pack.clone(),
            fake.clone(),
            clock.executor.clone(),
        ));
        assert!((&mut future).now_or_never().is_none());
        clock.drain();
        let imported = completed(future).unwrap();
        assert_eq!(imported.raw, input);
        assert_eq!(imported.pob, pob::parse(XML, &pack).unwrap());
    }
    assert_eq!(fake.count(), 0);
}

#[test]
fn invalid_link_never_requests_another_host() {
    let clock = Clock::new();
    let (pack, _) = fixtures();
    let fake = FakeClient::new(Vec::new());
    for input in [
        "https://example.invalid/id",
        "https://pobb.in.evil.invalid/id",
        "https://pobb.in@evil.invalid/id",
        "https://user@pobb.in/id#build",
        "https://pobb.in:443/id",
        "https://POBB.IN/id",
        "HTTPS://pobb.in/id",
        "ftp://pobb.in/id",
        "https://pobb.in/id?query=1#build",
        "https://pobb.in/u/synthetic?query=1/id",
        "https://pobb.in/u/%2e/id",
        "pobb.in/u/.%2E/id#build",
        "https://pobb.in/u/a%2Fb/id",
        "https://pobb.in/u/a%5cb/id",
        "https://pobb.in/u/a%3Fb/id",
        "https://pobb.in/u/a%23b/id",
        "https://pobb.in/u/a%00b/id",
        "https://pobb.in/u/%FF/id",
        "https://pobb.in/u/%ED%95%A9/%41b",
        "pobb.in/id?query=1#build",
        "pobb.in/u/synthetic?query=1/id#build",
        "https://pobb.in/u/합성 예제/id#build note",
        "pobb.in/u/합성 예제/id#build",
        "https://pobb.in/id#build note",
        "pobb.in/id#build\u{2003}note",
        "https://pobb.in/id/raw",
        "pobb.in/bad.id#build",
        "PoBB.In/한글#build",
        "https://pobb.in/",
        "pobb.in:8443/id",
    ] {
        let task = clock.import(input, pack.clone(), fake.clone());
        clock.drain();
        assert!(
            matches!(completed(task), Err(PobError::InvalidLink)),
            "expected an invalid-link error for {input:?}"
        );
    }
    for input in ["evilpobb.in/id", "pobb.in.evil.com/id", "user@pobb.in/id"] {
        let task = clock.import(input, pack.clone(), fake.clone());
        clock.drain();
        assert!(completed(task).is_err(), "invalid URL accepted: {input:?}");
    }
    assert_eq!(fake.count(), 0);
}

#[test]
fn invalid_direct_code_preserves_parser_error_without_network() {
    let clock = Clock::new();
    let (pack, _) = fixtures();
    let fake = FakeClient::new(Vec::new());
    for (input, expected) in [("", PobError::Empty), ("!", PobError::Base64 { offset: 0 })] {
        let task = clock.import(input, pack.clone(), fake.clone());
        clock.drain();
        assert!(matches!(completed(task), Err(error) if error == expected));
    }
    assert_eq!(fake.count(), 0);
}

#[test]
fn fetch_raw_does_not_parse_or_replace_received_body() {
    let clock = Clock::new();
    let fake = FakeClient::new(vec![immediate(200, " \r\nnot a PoB export\t ")]);
    let reference = link::parse_pobbin("https://pobb.in/synthetic").unwrap();
    let mut future = Box::pin(fetch_raw(fake.clone(), &reference, &clock.executor));
    let result = match (&mut future).now_or_never() {
        Some(result) => result,
        None => {
            clock.drain();
            completed(future)
        }
    };
    assert_eq!(result.unwrap(), " \r\nnot a PoB export\t ");
    assert_eq!(fake.count(), 1);
}
