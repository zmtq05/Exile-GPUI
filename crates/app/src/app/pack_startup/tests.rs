#[path = "../../../tests/race_stress/datapack.rs"]
mod race_stress;

use crate::datapack_update::UpdateControl;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    fs,
    path::PathBuf,
    rc::Rc,
};

use exile_core::game::Game;
use gpui::{AppContext as _, Modifiers, TestAppContext, VisualTestContext};
use reqwest_client::ReqwestClient;

use super::*;

type Events = async_channel::Sender<PackEvent>;
type Attempt = (Arc<UpdateControl>, Events);

/// `prepare`가 시작한 시도마다 작업 스레드 대신 테스트가 사건을 보낸다.
#[derive(Clone, Default)]
struct Attempts(
    Rc<RefCell<VecDeque<Attempt>>>,
    Rc<Cell<bool>>,
    Arc<AtomicUsize>,
);

impl Attempts {
    fn next(&self, cx: &mut TestAppContext) -> Attempt {
        cx.run_until_parked();
        self.0.borrow_mut().pop_front().expect("시작한 시도")
    }

    fn fail_next_at_once(&self) {
        self.1.set(true);
    }

    fn restarts(&self) -> usize {
        self.2.load(Ordering::Relaxed)
    }

    fn none(&self) -> bool {
        self.0.borrow().is_empty()
    }
}

type Outcome = gpui::Task<Result<Option<ReadyToLaunch>>>;

fn source(home: &Path) -> PackSource {
    PackSource {
        home: home.to_owned(),
        game: Game::Poe1,
        client: Arc::new(ReqwestClient::proxy_and_user_agent(None, "exile-gpui-test").unwrap()),
        user_agent: "exile-gpui-test".into(),
        release_url: "http://127.0.0.1:9/".into(),
    }
}

async fn open_test_window(
    cx: &mut AsyncApp,
    view: StartupWindow,
    inputs: async_channel::Sender<StartupInput>,
) -> Result<OverlayWindow<StartupWindow>> {
    OverlayWindow::open_async_test_window(
        cx,
        crate::overlay::WindowTheme::Global,
        move |window, cx| {
            window.on_window_should_close(cx, move |_, _| {
                let _ = inputs.try_send(StartupInput::Close);
                false
            });
            view
        },
    )
    .await
}

fn start(cx: &mut TestAppContext, home: &Path) -> (Outcome, Attempts) {
    start_with(cx, home, open_test_window)
}

fn start_with(
    cx: &mut TestAppContext,
    home: &Path,
    open: impl AsyncFnMut(
        &mut AsyncApp,
        StartupWindow,
        async_channel::Sender<StartupInput>,
    ) -> Result<OverlayWindow<StartupWindow>>
    + 'static,
) -> (Outcome, Attempts) {
    cx.update(|cx| {
        cx.set_quit_mode(gpui::QuitMode::Explicit);
        cx.set_global(crate::ui::fonts::resolve_theme(
            &Settings::default().ui,
            &[],
        ));
    });
    let attempts = Attempts::default();
    let recorded = attempts.clone();
    let restarts = Arc::clone(&attempts.2);
    let source = source(home);
    let task = cx.spawn(async move |mut cx| {
        prepare(
            &mut cx,
            &source,
            open,
            || {
                let control = Arc::new(UpdateControl::new().0);
                let (sender, events) = async_channel::unbounded();
                if recorded.1.take() {
                    sender.try_send(failure("즉시 실패")).unwrap();
                }
                recorded
                    .0
                    .borrow_mut()
                    .push_back((Arc::clone(&control), sender));
                UpdateProgress {
                    control,
                    states: events,
                }
            },
            move || {
                restarts.fetch_add(1, Ordering::Relaxed);
                Ok(())
            },
        )
        .await
    });
    (task, attempts)
}

fn prepare_in_fixture(
    source: PackSource,
    initial: Option<(Settings, Vec<UiNotice>)>,
    previous_crash: bool,
) -> (UpdateWorker, UpdateProgress<PackEvent>) {
    let exe_dir = source.home.join("bin");
    spawn_prepare_with_dir(source, None, initial, previous_crash, move || Ok(exe_dir))
}

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures/datapack-mini")
}

fn prepared(home: &Path) -> PackEvent {
    let dirs = AppDirs::new(home.to_path_buf(), Game::Poe1);
    dirs.ensure().unwrap();
    let mut settings = Settings::default();
    settings.paths.datapack_dir = fixture().to_str().unwrap().to_owned();
    let (_worker, progress) = prepare_in_fixture(source(home), Some((settings, Vec::new())), false);
    let result = progress.states.recv_blocking().unwrap();
    assert!(matches!(result, PackEvent::Finished(Ok(Some(_)))));
    result
}

fn failure(message: &str) -> PackEvent {
    PackEvent::Failed(PublicStartupError(message.into()).into())
}

fn window(cx: &mut TestAppContext) -> VisualTestContext {
    cx.run_until_parked_with_frame();
    let windows = cx.windows();
    assert_eq!(windows.len(), 1);
    VisualTestContext::from_window(windows[0], cx)
}

fn click(cx: &mut TestAppContext, id: &'static str) {
    let mut view = window(cx);
    let center = view.debug_bounds(id).expect(id).center();
    view.simulate_click(center, Modifiers::default());
    cx.run_until_parked();
}

fn shows(cx: &mut TestAppContext, id: &'static str) -> bool {
    window(cx).debug_bounds(id).is_some()
}

#[gpui::test]
async fn readable_pack_starts_without_a_window(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().unwrap();
    let (task, attempts) = start(cx, home.path());
    let (_, events) = attempts.next(cx);

    events.try_send(prepared(home.path())).unwrap();
    let ready = task.await.unwrap().unwrap();

    assert!(ready.window.is_none());
    assert!(cx.windows().is_empty());
}

#[gpui::test]
async fn download_shows_one_window_and_hands_it_to_the_launch(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().unwrap();
    let (task, attempts) = start(cx, home.path());
    let (_, events) = attempts.next(cx);

    for state in [
        UpdateState::Checking,
        UpdateState::Downloading {
            received: 1,
            total: 2,
        },
        UpdateState::Installing,
    ] {
        events
            .try_send(PackEvent::Progress(UpdateEvent::Pack(state)))
            .unwrap();
        assert!(shows(cx, "startup-close"));
    }
    events.try_send(prepared(home.path())).unwrap();

    assert!(task.await.unwrap().unwrap().window.is_some());
    assert_eq!(cx.windows().len(), 1);
}

#[gpui::test]
async fn cancel_waits_for_the_worker_before_ending_startup(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().unwrap();
    for close in [false, true] {
        let (task, attempts) = start(cx, home.path());
        let (control, events) = attempts.next(cx);
        events
            .try_send(PackEvent::Progress(UpdateEvent::Pack(
                UpdateState::Checking,
            )))
            .unwrap();
        if close {
            assert!(!window(cx).simulate_close(), "닫기는 취소로만 전한다");
        } else {
            click(cx, "startup-close");
        }
        cx.run_until_parked();

        assert!(!control.cancel(), "작업에 취소를 이미 전했다");
        assert!(!task.is_ready());
        events.try_send(PackEvent::Finished(Ok(None))).unwrap();
        assert!(task.await.unwrap().is_none());
        for window in cx.windows() {
            cx.update_window(window, |_, window, _| window.remove_window())
                .unwrap();
        }
    }
}

#[gpui::test]
async fn failure_stays_open_and_retry_reads_the_settings_again(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().unwrap();
    let (task, attempts) = start(cx, home.path());
    let (_, events) = attempts.next(cx);
    events.try_send(failure("첫 실패")).unwrap();
    assert!(shows(cx, "startup-retry"));
    assert!(!shows(cx, "startup-releases"));
    assert!(!task.is_ready());

    let dirs = AppDirs::new(home.path().to_path_buf(), Game::Poe1);
    dirs.ensure().unwrap();
    let path = home.path().join("player's pack");
    copy_dir(&fixture(), &path);
    fs::write(
        &dirs.settings_file,
        format!(
            "[paths]\ngame_exe_names = []\ndatapack_dir = {}\n",
            toml_edit::Value::from(path.to_str().unwrap())
        ),
    )
    .unwrap();
    click(cx, "startup-retry");
    let (_, events) = attempts.next(cx);
    let (_worker, progress) = prepare_in_fixture(source(home.path()), None, true);
    events
        .try_send(progress.states.recv_blocking().unwrap())
        .unwrap();
    let ready = task.await.unwrap().unwrap();
    assert_eq!(
        ready.startup.settings.paths.datapack_dir,
        path.to_str().unwrap()
    );
    assert!(
        ready
            .startup
            .files
            .notices
            .iter()
            .any(|notice| notice.key == super::super::crash_notice().key)
    );
    assert!(ready.window.is_some());
    assert!(attempts.none());
}

#[gpui::test]
async fn retry_restarts_before_downloading_for_the_wrong_game(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().unwrap();
    fs::write(
        AppDirs::settings_path(home.path()),
        "[paths]\ngame_exe_names = []\ngame_dir = 'D:/Games/Path of Exile 2'\n",
    )
    .unwrap();
    let (task, attempts, _, events) = failed_once(cx, home.path()).await;
    let (_worker, progress) = prepare_in_fixture(source(home.path()), None, false);
    let first = progress.states.recv_blocking().unwrap();
    assert!(matches!(&first, PackEvent::Restart(error)
        if error.downcast_ref::<PublicStartupError>().is_some()));
    events.try_send(first).unwrap();

    assert!(task.await.unwrap().is_none());
    assert_eq!(attempts.restarts(), 1);
}

#[gpui::test]
async fn quitting_after_a_failure_or_a_dead_worker_ends_startup(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().unwrap();
    let (task, attempts) = start(cx, home.path());
    let (_, events) = attempts.next(cx);

    drop(events);
    click(cx, "startup-close");

    assert!(task.await.unwrap().is_none());
    assert!(attempts.none());
}

#[gpui::test]
async fn newer_pack_offers_the_new_app(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().unwrap();
    let (_task, attempts) = start(cx, home.path());
    let (_, events) = attempts.next(cx);
    let pack = home.path().join(datapack_dir_name(Game::Poe1));
    fs::create_dir(&pack).unwrap();
    fs::write(pack.join("meta.json"), r#"{"format_version":9999}"#).unwrap();
    let error = run_prepare(home.path(), &home.path().join("exe"), "").unwrap_err();

    events.try_send(PackEvent::Failed(error)).unwrap();

    assert!(shows(cx, "startup-releases"));
}

fn run_prepare(home: &Path, exe_dir: &Path, datapack_dir: &str) -> Result<Option<PreparedPack>> {
    let source = source(home);
    let (control, cancelled) = UpdateControl::new();
    let job = PackJob::new(&source, &control, cancelled, &|_| {});
    let paths = Paths {
        datapack_dir: datapack_dir.into(),
        ..Paths::default()
    };
    prepare_pack(&job, exe_dir, &paths, false)
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}

#[test]
fn blocked_pack_paths_stop_before_the_manifest_request() {
    let exe = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let live = home.path().join(datapack_dir_name(Game::Poe1));
    for file in [live.clone(), live.with_extension("prev")] {
        fs::write(&file, b"not a pack").unwrap();
        let source = source(home.path());
        let (control, cancelled) = UpdateControl::new();
        let job = PackJob::new(&source, &control, cancelled, &|state| {
            panic!("설치 경로가 막혀 있는데 다운로드를 시작했습니다 {state:?}");
        });

        let error = prepare_pack(&job, exe.path(), &Paths::default(), false).unwrap_err();
        let text = &error.downcast_ref::<PublicStartupError>().unwrap().0;
        assert!(
            text.starts_with("PoE1 데이터 팩을 설치하지 못했습니다"),
            "{text}"
        );
        assert!(text.contains("datapack.prev"), "{text}");
        assert!(text.contains("이름을 바꾼 뒤"), "{text}");
        assert_eq!(fs::read(&file).unwrap(), b"not a pack");
        fs::remove_file(file).unwrap();
    }
}

#[test]
fn a_cancelled_retry_leaves_the_staged_pack_for_next_start() {
    let exe = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let name = datapack_dir_name(Game::Poe1);
    let staged = home.path().join(format!("{name}.staged")).join(name);
    copy_dir(&fixture(), &staged);
    let source = source(home.path());
    let (control, cancelled) = UpdateControl::new();
    let job = PackJob::new(&source, &control, cancelled, &|_| unreachable!());
    assert!(control.cancel());
    let result = prepare_pack(&job, exe.path(), &Paths::default(), false).unwrap();
    assert!(
        staged.join("meta.json").is_file(),
        "취소한 재시도가 예약 팩을 옮겼다"
    );
    assert!(!home.path().join(name).exists());
    assert!(result.is_none());
}

#[test]
fn bundled_pack_loads_from_the_directory_used_to_decide_management() {
    let exe = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let name = datapack_dir_name(Game::Poe1);
    copy_dir(&fixture(), &exe.path().join(name));

    let ready = run_prepare(home.path(), exe.path(), "").unwrap().unwrap();
    assert_eq!(ready.pack_source, "실행 파일 옆 폴더");
    assert!(!ready.check_for_update);
    assert!(!home.path().join(name).exists());

    let configured = run_prepare(
        home.path(),
        exe.path(),
        exe.path().join(name).to_str().unwrap(),
    )
    .unwrap()
    .unwrap();
    assert_eq!(configured.pack_source, ready.pack_source);
    assert!(!configured.check_for_update);
}

#[test]
fn unreadable_settings_suspend_staged_updates() {
    let home = tempfile::tempdir().unwrap();
    let dirs = AppDirs::new(home.path().to_owned(), Game::Poe1);
    dirs.ensure().unwrap();
    let live = home.path().join("datapack");
    copy_dir(&fixture(), &live);
    copy_dir(&fixture(), &home.path().join("datapack.staged/datapack"));
    let guide = live.join("custom");
    fs::create_dir(&guide).unwrap();
    fs::write(guide.join("act-1.toml"), "mine").unwrap();
    fs::write(
        &dirs.settings_file,
        format!(
            "[paths]\nguide_dir = {}\nbroken =",
            toml_edit::Value::from(guide.to_str().unwrap())
        ),
    )
    .unwrap();
    // 재시도 시에는 실행 중인 게임을 다시 감지하므로, 첫 시작처럼 팩과 같은 게임을 지정한다.
    let source = source(home.path());
    let mut notices = Vec::new();
    let mut settings = load_settings(&dirs.settings_file, &mut notices);
    settings.game = source.game;
    let (_worker, progress) = prepare_in_fixture(source, Some((settings, notices)), false);
    let PackEvent::Finished(Ok(Some(startup))) = progress.states.recv_blocking().unwrap() else {
        panic!("설정을 읽지 못해도 기존 데이터 팩으로 시작해야 합니다");
    };
    assert!(!startup.check_for_update);
    assert!(
        startup
            .files
            .notices
            .iter()
            .any(|notice| notice.text == notice::SETTINGS_UPDATE_PAUSED)
    );
    assert_eq!(fs::read(guide.join("act-1.toml")).unwrap(), b"mine");
    assert!(
        home.path()
            .join("datapack.staged/datapack/meta.json")
            .is_file()
    );
}

#[test]
fn interrupted_swap_preserves_the_guide_in_the_previous_pack() {
    let home = tempfile::tempdir().unwrap();
    let previous = home.path().join("datapack.prev");
    copy_dir(&fixture(), &previous);
    copy_dir(&fixture(), &home.path().join("datapack.staged/datapack"));
    fs::write(previous.join("guide/act-1.toml"), "mine").unwrap();
    let source = source(home.path());
    let (control, cancelled) = UpdateControl::new();
    let job = PackJob::new(&source, &control, cancelled, &|_| unreachable!());
    let paths = Paths {
        guide_dir: home.path().join("datapack/guide").to_str().unwrap().into(),
        ..Paths::default()
    };
    let result = prepare_pack(&job, &home.path().join("exe"), &paths, false);
    assert_eq!(
        fs::read(previous.join("guide/act-1.toml")).unwrap(),
        b"mine"
    );
    assert!(result.unwrap_err().to_string().contains("가이드"));
}

#[cfg(windows)]
#[test]
fn default_guide_junction_suspends_staged_updates() {
    let home = tempfile::tempdir().unwrap();
    let live = home.path().join("datapack");
    copy_dir(&fixture(), &live);
    copy_dir(&fixture(), &home.path().join("datapack.staged/datapack"));
    let dirs = AppDirs::new(home.path().to_owned(), Game::Poe1);
    fs::create_dir(&dirs.game_home).unwrap();
    let target = live.join("custom");
    fs::create_dir(&target).unwrap();
    fs::write(target.join("act-1.toml"), "mine").unwrap();
    assert!(std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-Command", "New-Item -ItemType Junction -Path $env:LINK -Target $env:DEST -ErrorAction Stop | Out-Null"])
        .env("LINK", &dirs.user_guide).env("DEST", &target)
        .status().unwrap().success());
    let ready = run_prepare(home.path(), &home.path().join("exe"), "")
        .unwrap()
        .unwrap();
    assert_eq!(fs::read(target.join("act-1.toml")).unwrap(), b"mine");
    assert!(!ready.check_for_update);
}

#[test]
fn a_saved_guide_survives_startup_with_a_staged_pack() {
    let home = tempfile::tempdir().unwrap();
    let live = home.path().join("datapack");
    let staged = home.path().join("datapack.staged/datapack");
    copy_dir(&fixture(), &live);
    copy_dir(&fixture(), &staged);
    let guide = live.join("guide");
    fs::create_dir_all(guide.join("backup")).unwrap();
    fs::write(guide.join("act-1.toml"), b"edited").unwrap();
    fs::write(guide.join("backup/original"), b"original").unwrap();
    let source = source(home.path());
    let (control, cancelled) = UpdateControl::new();
    let job = PackJob::new(&source, &control, cancelled, &|_| unreachable!());
    let mut paths = Paths {
        guide_dir: guide.to_str().unwrap().into(),
        ..Paths::default()
    };
    let exe = home.path().join("exe");
    let ready = prepare_pack(&job, &exe, &paths, false).unwrap().unwrap();
    assert!(!ready.check_for_update);
    assert!(ready.notices[0].text.contains("가이드"));
    assert_eq!(fs::read(guide.join("act-1.toml")).unwrap(), b"edited");
    assert_eq!(
        fs::read(guide.join("backup/original")).unwrap(),
        b"original"
    );
    assert!(staged.join("meta.json").is_file());

    fs::remove_file(live.join("game/names.json")).unwrap();
    let error = prepare_pack(&job, &exe, &paths, false).unwrap_err();
    let text = &error.downcast_ref::<PublicStartupError>().unwrap().0;
    assert!(
        text.contains("names.json") && text.contains("guide_dir"),
        "{text}"
    );
    assert!(!text.contains("받습니다"), "{text}");

    let outside = home.path().join("datapack-custom");
    fs::rename(guide, &outside).unwrap();
    paths.guide_dir = outside.to_str().unwrap().into();
    prepare_pack(&job, &exe, &paths, false).unwrap().unwrap();
    assert!(!staged.exists());
    assert_eq!(fs::read(outside.join("act-1.toml")).unwrap(), b"edited");
}

#[test]
fn only_an_untouched_managed_pack_is_checked_for_updates() {
    let exe = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let name = datapack_dir_name(Game::Poe1);
    let staging = home.path().join(format!("{name}.staged"));
    copy_dir(&fixture(), &home.path().join(name));

    let ready = run_prepare(home.path(), exe.path(), "").unwrap().unwrap();
    assert!(ready.check_for_update);
    assert!(ready.notices.is_empty());

    copy_dir(&fixture(), &staging.join(name));
    let applied = run_prepare(home.path(), exe.path(), "").unwrap().unwrap();
    assert!(!applied.check_for_update);
    assert_eq!(applied.notices.len(), 1);

    copy_dir(&fixture(), &staging.join(name));
    fs::remove_file(staging.join(name).join("game/names.json")).unwrap();
    let rejected = run_prepare(home.path(), exe.path(), "").unwrap().unwrap();
    assert!(!rejected.check_for_update);
    assert_eq!(rejected.notices.len(), 1);

    let pack = fixture();
    let configured = run_prepare(home.path(), exe.path(), pack.to_str().unwrap())
        .unwrap()
        .unwrap();
    assert!(!configured.check_for_update);
}

#[gpui::test]
async fn downloaded_app_restarts_unless_the_user_already_closed_startup(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().unwrap();
    for close in [false, true] {
        let (task, attempts) = start(cx, home.path());
        let (_, events) = attempts.next(cx);
        events
            .try_send(PackEvent::Progress(UpdateEvent::App(
                AppUpdateState::Verifying,
            )))
            .unwrap();
        cx.run_until_parked();
        // 닫기와 결과가 한 번에 도착한다.
        if close {
            window(cx).simulate_close();
        }
        events
            .try_send(PackEvent::Restart(anyhow!("새 앱 필요")))
            .unwrap();
        cx.run_until_parked();
        assert!(task.await.unwrap().is_none());
        assert_eq!(attempts.restarts(), usize::from(!close));
        for window in cx.windows() {
            cx.update_window(window, |_, window, _| window.remove_window())
                .unwrap();
        }
    }
}

async fn failed_once(
    cx: &mut TestAppContext,
    home: &Path,
) -> (Outcome, Attempts, Arc<UpdateControl>, Events) {
    let (task, attempts) = start(cx, home);
    let (_, events) = attempts.next(cx);
    events.try_send(failure("첫 실패")).unwrap();
    click(cx, "startup-retry");
    let (control, events) = attempts.next(cx);
    (task, attempts, control, events)
}

#[gpui::test]
async fn closing_a_silent_retry_ends_startup_whatever_the_worker_returns(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().unwrap();
    for result in [prepared as fn(&Path) -> PackEvent, |_| failure("늦은 실패")] {
        let (task, attempts, control, events) = failed_once(cx, home.path()).await;
        window(cx).simulate_close();
        cx.run_until_parked();
        assert!(!control.cancel(), "작업에 취소를 이미 전했다");
        assert!(!task.is_ready(), "작업이 끝나기 전에 나갔다");

        events.try_send(result(home.path())).unwrap();
        cx.run_until_parked();

        assert!(task.is_ready(), "종료했는데 시작 창이 남았다");
        assert!(task.await.unwrap().is_none());
        assert!(attempts.none());
        for window in cx.windows() {
            cx.update_window(window, |_, window, _| window.remove_window())
                .unwrap();
        }
    }
}

fn dispatch_click(
    window: &mut gpui::Window,
    cx: &mut gpui::App,
    position: gpui::Point<gpui::Pixels>,
) {
    let button = gpui::MouseButton::Left;
    for event in [
        gpui::PlatformInput::MouseDown(gpui::MouseDownEvent {
            button,
            position,
            click_count: 1,
            ..Default::default()
        }),
        gpui::PlatformInput::MouseUp(gpui::MouseUpEvent {
            button,
            position,
            click_count: 1,
            ..Default::default()
        }),
    ] {
        window.dispatch_event(event, cx);
    }
}

#[gpui::test]
fn a_click_that_started_on_an_earlier_screen_answers_only_with_close(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.set_global(crate::ui::fonts::resolve_theme(
            &Settings::default().ui,
            &[],
        ));
    });
    let failed = |message: &str| StartupState::Failed {
        message: message.into(),
        needs_newer_app: false,
    };
    let (sender, inputs) = async_channel::unbounded();
    let handle = cx.add_window(|_, _| StartupWindow::new(Game::Poe1, failed("첫 실패"), sender));
    let view = handle.entity(cx).unwrap();
    let mut cx = VisualTestContext::from_window(handle.into(), cx);
    cx.run_until_parked_with_frame();
    let [retry, close] =
        ["startup-retry", "startup-close"].map(|id| cx.debug_bounds(id).unwrap().center());

    cx.update(|window, cx| {
        view.update(cx, |view, cx| view.set_state(failed("다음 실패"), cx));
        dispatch_click(window, cx, retry);
        assert!(
            inputs.is_empty(),
            "그리지 않은 실패가 이전 화면의 클릭을 받았다"
        );
        dispatch_click(window, cx, close);
        assert_eq!(inputs.try_recv(), Ok(StartupInput::Close));
    });

    cx.run_until_parked_with_frame();
    cx.update(|window, cx| dispatch_click(window, cx, retry));
    assert_eq!(inputs.try_recv(), Ok(StartupInput::Retry));

    // 한 화면에서 누르고 다음 화면이 그려진 뒤에 뗀다.
    for (button, expected) in [(retry, None), (close, Some(StartupInput::Close))] {
        cx.simulate_mouse_down(button, gpui::MouseButton::Left, Modifiers::default());
        view.update(&mut cx, |view, cx| view.set_state(failed("또 실패"), cx));
        cx.run_until_parked_with_frame();
        cx.simulate_mouse_up(button, gpui::MouseButton::Left, Modifiers::default());
        assert_eq!(inputs.try_recv().ok(), expected);
    }
}

#[gpui::test]
async fn a_close_queued_with_retry_prevents_another_attempt(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().unwrap();
    let (task, attempts) = start(cx, home.path());
    let (_, events) = attempts.next(cx);
    events.try_send(failure("첫 실패")).unwrap();
    let mut view = window(cx);
    let [retry, close] =
        ["startup-retry", "startup-close"].map(|id| view.debug_bounds(id).unwrap().center());
    view.update(|window, cx| {
        dispatch_click(window, cx, retry);
        dispatch_click(window, cx, close);
    });
    cx.run_until_parked();
    assert!(attempts.none(), "종료 입력이 있는데 새 작업을 시작했다");
    assert!(task.is_ready());
    assert!(task.await.unwrap().is_none());
}

#[gpui::test]
async fn a_second_retry_click_does_not_answer_the_next_failure(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().unwrap();
    let (_task, attempts) = start(cx, home.path());
    let (_, events) = attempts.next(cx);
    events.try_send(failure("첫 실패")).unwrap();

    // 다음 시도의 실패와 두 번째 클릭이 같은 차례에 도착한다.
    attempts.fail_next_at_once();
    let mut view = window(cx);
    let center = view.debug_bounds("startup-retry").unwrap().center();
    view.update(|window, cx| {
        for _ in 0..2 {
            dispatch_click(window, cx, center);
        }
    });

    attempts.next(cx);
    assert!(
        attempts.none(),
        "한 화면의 두 번째 클릭이 세 번째 시도를 시작했다"
    );
    assert!(shows(cx, "startup-retry"));
}

#[gpui::test]
async fn startup_ends_with_the_reason_when_its_window_cannot_be_shown(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().unwrap();
    for (event, reason) in [
        (failure("팩 실패 이유"), "팩 실패 이유"),
        (
            PackEvent::Progress(UpdateEvent::Pack(UpdateState::Checking)),
            "시작 창을 표시하지 못했습니다",
        ),
    ] {
        let (task, attempts) =
            start_with(cx, home.path(), async |_, _, _| Err(anyhow!("표시 실패")));
        let (_, events) = attempts.next(cx);
        events.try_send(event).unwrap();
        cx.run_until_parked();

        assert!(task.is_ready(), "보이지 않는 창의 입력을 기다린다");
        let error = task.await.err().unwrap();
        assert_eq!(
            error
                .downcast_ref::<PublicStartupError>()
                .unwrap()
                .to_string(),
            reason
        );
    }
}

#[test]
fn startup_spawn_failure_disconnects_for_retry() {
    let (sender, events) = async_channel::unbounded();
    startup_spawn_error(std::io::Error::other("spawn"), sender);
    assert!(matches!(
        events.try_recv(),
        Err(async_channel::TryRecvError::Closed)
    ));
}

fn show_state(
    cx: &mut TestAppContext,
    state: StartupState,
) -> (VisualTestContext, async_channel::Receiver<StartupInput>) {
    crate::ui::theme::install_test_theme(cx, crate::ui::theme::FONT_FAMILY, 14);
    let (sender, inputs) = async_channel::unbounded();
    let handle = cx.add_window(|_, _| StartupWindow::new(Game::Poe1, state, sender));
    let cx = VisualTestContext::from_window(handle.into(), cx);
    cx.run_until_parked_with_frame();
    (cx, inputs)
}

fn working_state(progress: Option<f32>, can_cancel: bool) -> StartupState {
    StartupState::Working {
        text: "준비".into(),
        progress,
        can_cancel,
    }
}

#[gpui::test]
fn a_close_button_that_cannot_cancel_sends_nothing(cx: &mut TestAppContext) {
    let (mut cx, inputs) = show_state(cx, working_state(None, false));
    let close = cx.debug_bounds("startup-close").unwrap().center();
    cx.simulate_click(close, Modifiers::default());
    assert!(inputs.try_recv().is_err(), "취소할 수 없는데 닫기를 보냈다");
}

#[gpui::test]
fn an_unknown_amount_of_work_draws_no_progress_bar(cx: &mut TestAppContext) {
    let (mut cx, _) = show_state(cx, working_state(None, true));
    assert!(cx.debug_bounds("startup-progress").is_none());
}

#[gpui::test]
fn a_known_amount_of_work_draws_the_progress_bar(cx: &mut TestAppContext) {
    let (mut cx, _) = show_state(cx, working_state(Some(0.5), true));
    assert!(cx.debug_bounds("startup-progress").is_some());
}

#[gpui::test]
fn a_failure_title_carries_the_error_icon(cx: &mut TestAppContext) {
    let state = StartupState::Failed {
        message: "다시 시도하세요".into(),
        needs_newer_app: false,
    };
    let (mut cx, _) = show_state(cx, state);
    assert!(cx.debug_bounds("notice-icon:error").is_some());
}

#[gpui::test]
fn a_newer_pack_title_carries_the_caution_icon(cx: &mut TestAppContext) {
    let state = StartupState::Failed {
        message: "업데이트하세요".into(),
        needs_newer_app: true,
    };
    let (mut cx, _) = show_state(cx, state);
    assert!(cx.debug_bounds("notice-icon:warning").is_some());
    assert!(cx.debug_bounds("notice-icon:error").is_none());
}

#[gpui::test]
async fn missing_settings_folder_shows_an_error_in_place_until_retry(cx: &mut TestAppContext) {
    let home = tempfile::tempdir().unwrap();
    let (task, attempts) = start(cx, &home.path().join("missing"));
    let (_, events) = attempts.next(cx);
    events
        .try_send(failure("데이터 팩을 읽지 못했습니다"))
        .unwrap();
    click(cx, "startup-folder");
    assert!(shows(cx, "startup-link-failed"));
    assert!(shows(cx, "startup-body-text"));
    click(cx, "startup-retry");
    let (_, events) = attempts.next(cx);
    assert!(!shows(cx, "startup-link-failed"));
    click(cx, "startup-close");
    drop(events);
    assert!(task.await.unwrap().is_none());
}
