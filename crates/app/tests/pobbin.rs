//! Offline contract tests: only in-memory HTTP and the pinned GPUI manual clock.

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
    state::{Loaded, PobRaw, SlotState, initial_skill_selection},
};
use futures::{
    AsyncRead, FutureExt,
    channel::oneshot,
    future::{BoxFuture, pending},
};
use gpui::{BackgroundExecutor, Task, TestAppContext, TestDispatcher};
use http_client::{
    AsyncBody, HttpClient, Method, RedirectPolicy, Request, Response, Url,
    http::HeaderValue,
};

const LIMIT: usize = 2 * 1024 * 1024;
const CODE: &str = include_str!("../../core/tests/fixtures/pob/urlsafe_unpadded.txt");
const XML: &str = include_str!("../../core/tests/fixtures/pob/fixed_build.xml");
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
    Ok(Response::builder().status(status).body(body.into()).unwrap())
}

fn immediate(status: u16, body: impl Into<AsyncBody>) -> BoxFuture<'static, Reply> {
    futures::future::ready(response(status, body)).boxed()
}

fn delayed() -> (oneshot::Sender<Response<AsyncBody>>, BoxFuture<'static, Reply>) {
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
        Self { dispatcher, executor }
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
            let reference = PobbinRef { user: None, id: "synthetic".into() };
            fetch_raw(client, &reference, &executor).await
        })
    }

    fn import(
        &self,
        text: &str,
        pack: Arc<DataPack>,
        client: Arc<dyn HttpClient>,
    ) -> Task<Result<ImportedPob, PobError>> {
        self.executor.spawn(import_text(text.into(), pack, client, self.executor.clone()))
    }
}

fn completed<T>(task: impl Future<Output = T>) -> T {
    task.now_or_never().expect("manual dispatcher should have completed the operation")
}

fn fixtures() -> (Arc<DataPack>, Guide) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
    let pack = Arc::new(DataPack::load(&root.join("datapack-mini")).unwrap());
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
    let fake = FakeClient::new(vec![immediate(200, CODE), immediate(200, CODE)]);
    cx.update(|cx| cx.set_http_client(fake.clone()));
    let (pack, _) = fixtures();
    for (input, expected_url) in [
        ("https://pobb.in/Ab_12-", "https://pobb.in/Ab_12-/raw"),
        ("http://pobb.in/u/synthetic/Ab_12-/", "https://pobb.in/u/synthetic/Ab_12-/raw"),
    ] {
        let client = cx.read(|cx| cx.http_client());
        let task = clock.import(input, pack.clone(), client);
        clock.drain();
        let imported = completed(task).unwrap();
        assert_eq!(imported.raw, CODE);
        assert_eq!(imported.pob, pob::parse(XML, &pack).unwrap());
        let requests = fake.requests.lock().unwrap();
        let request = requests.last().unwrap();
        assert_eq!(request.uri().to_string(), expected_url);
        assert_eq!(request.method(), Method::GET);
        assert_eq!(request.extensions().get::<RedirectPolicy>(), Some(&RedirectPolicy::NoFollow));
    }
    assert_eq!(fake.count(), 2);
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
            assert!(error.to_string().contains("링크에서 코드를 받지 못함, 코드를 직접 붙여넣어 주세요"));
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
    let fake = FakeClient::new(vec![async move {
        timer_executor.timer(Duration::from_secs(6)).await;
        response(200, AsyncBody::from_reader(body))
    }.boxed()]);
    let mut task = clock.fetch(fake);
    clock.drain();
    assert!(!polled.load(Ordering::SeqCst));
    clock.advance(Duration::from_secs(6));
    assert!(polled.load(Ordering::SeqCst));
    assert!((&mut task).now_or_never().is_none());
    clock.advance(Duration::from_millis(3999));
    assert!((&mut task).now_or_never().is_none());
    clock.advance(Duration::from_millis(1));
    assert_eq!(completed(task), Err(PobError::Network(NetworkFailure::Timeout)));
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
    let fake = FakeClient::new(vec![async move {
        let _guard = guard;
        pending::<Reply>().await
    }.boxed()]);
    let mut task = clock.fetch(fake.clone());
    clock.drain();
    assert_eq!(fake.count(), 1);
    assert!(!dropped.load(Ordering::SeqCst));
    clock.advance(Duration::from_millis(9999));
    assert!((&mut task).now_or_never().is_none());
    clock.advance(Duration::from_millis(1));
    assert_eq!(completed(task), Err(PobError::Network(NetworkFailure::Timeout)));
    assert!(dropped.load(Ordering::SeqCst));
}

#[test]
fn body_read_failure_is_transport_error() {
    let clock = Clock::new();
    let fake = FakeClient::new(vec![immediate(200, AsyncBody::from_reader(reader(7, false, true)))]);
    let task = clock.fetch(fake);
    clock.drain();
    assert_eq!(completed(task), Err(PobError::Network(NetworkFailure::Transport)));
}

#[test]
fn dropping_import_cancels_pending_network() {
    let clock = Clock::new();
    let dropped = Arc::new(AtomicBool::new(false));
    let guard = DropFlag(dropped.clone());
    let fake = FakeClient::new(vec![async move {
        let _guard = guard;
        pending::<Reply>().await
    }.boxed()]);
    let (pack, _) = fixtures();
    let task = clock.import("https://pobb.in/synthetic", pack, fake);
    clock.drain();
    assert!(!dropped.load(Ordering::SeqCst));
    drop(task);
    clock.drain();
    assert!(dropped.load(Ordering::SeqCst));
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
    session.delete_slot(token.slot).unwrap();
    assert_ne!(session.slot_epoch(token.slot), Some(token.epoch));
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
    assert_eq!(session.slot_state(first.slot).unwrap().pob.as_ref().unwrap().raw, CODE);
}

#[test]
fn stored_raw_is_reparsed_without_network() {
    let clock = Clock::new();
    let cx = TestAppContext::build((*clock.dispatcher).clone(), None);
    let fake = FakeClient::new(Vec::new());
    cx.update(|cx| cx.set_http_client(fake.clone()));
    let (pack, guide) = fixtures();
    let state = SlotState {
        pob: Some(PobRaw { raw: CODE.into(), imported_at: "stored".into() }),
        skill_set_selection: initial_skill_selection(&pob::parse(CODE, &pack).unwrap()),
        ..SlotState::default()
    };
    let loaded = Loaded { value: state.clone(), writable: true, notices: Vec::new() };
    let mut restored = session(pack, guide, BTreeMap::from([(1, loaded)]));
    assert!(restored.build_plan().is_some());
    assert_eq!(restored.slot_state(1).unwrap(), &state);
    assert!(restored.take_slot_saves().is_empty());
    assert_eq!(fake.count(), 0);
    cx.quit();
}

#[test]
fn direct_code_import_needs_no_contact() {
    let clock = Clock::new();
    let (pack, _) = fixtures();
    let fake = FakeClient::new(Vec::new());
    for input in [CODE, XML] {
        let mut future = Box::pin(import_text(
            input.into(), pack.clone(), fake.clone(), clock.executor.clone(),
        ));
        // A synchronous parse in the caller would return Ready here. Parsing
        // must instead be scheduled on the background executor and awaited.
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
        "https://pobb.in:443/id",
        "https://POBB.IN/id",
        "HTTPS://pobb.in/id",
        "ftp://pobb.in/id",
        "https://pobb.in/id?query=1",
        "https://pobb.in/id#fragment",
        "https://pobb.in/id/raw",
        "https://pobb.in/",
    ] {
        let task = clock.import(input, pack.clone(), fake.clone());
        clock.drain();
        assert!(matches!(completed(task), Err(PobError::InvalidLink)), "invalid synthetic URL accepted");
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
    // No timer needs advancing for an immediately available response.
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
