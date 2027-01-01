use std::{
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
    thread,
    time::{Duration, Instant},
};

use exile_core::{
    Diagnostic, Severity,
    datapack::DataPack,
    guide::{
        Guide,
        sources::{SourceDirs, load_guide, try_read_copies, watch_dirs},
        view::act_number,
    },
    search_strings::SearchStrings,
};
use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher as _, event::ModifyKind};

use crate::{
    dirs::{AppDirs, SEARCH_STRINGS_FILE},
    omni,
    session::{NoticeLevel, Session, UiNotice},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Target {
    Guide,
    SearchStrings,
}

pub fn classify(path: &Path, guide_dirs: &[PathBuf], home: &Path) -> Option<Target> {
    let parent = path.parent()?;
    let name = path.file_name()?.to_str()?.to_ascii_lowercase();
    if same_path(parent, home) && name == SEARCH_STRINGS_FILE {
        return Some(Target::SearchStrings);
    }
    if guide_dirs.iter().any(|dir| same_path(parent, dir)) && act_number(&name).is_some() {
        return Some(Target::Guide);
    }
    None
}

fn same_path(left: &Path, right: &Path) -> bool {
    left.components().count() == right.components().count()
        && left
            .components()
            .zip(right.components())
            .all(|(left, right)| left.as_os_str().eq_ignore_ascii_case(right.as_os_str()))
}

pub const QUIET: Duration = Duration::from_millis(300);

pub(crate) fn guide_lock_error(error: std::io::Error) -> Vec<Diagnostic> {
    log::warn!("가이드 사본 잠금 실패: {error}");
    vec![Diagnostic {
        file: PathBuf::new(),
        line: 1,
        column: 1,
        severity: Severity::Error,
        kind: exile_core::DiagnosticKind::Parse,
        message: "가이드 사본 잠금 파일의 접근 권한을 확인하세요".into(),
        suggestions: vec![],
    }]
}

#[derive(Default)]
pub struct Debounce {
    guide: Option<Instant>,
    search: Option<Instant>,
}
impl Debounce {
    pub fn touch(&mut self, t: Target, now: Instant) {
        *match t {
            Target::Guide => &mut self.guide,
            Target::SearchStrings => &mut self.search,
        } = Some(now + QUIET);
    }
    pub fn due(&mut self, now: Instant) -> Vec<Target> {
        let mut due = Vec::new();
        for (target, deadline) in [
            (Target::Guide, &mut self.guide),
            (Target::SearchStrings, &mut self.search),
        ] {
            if deadline.is_some_and(|deadline| deadline <= now) {
                deadline.take();
                due.push(target);
            }
        }
        due
    }
    pub fn next_deadline(&self) -> Option<Instant> {
        self.guide.into_iter().chain(self.search).min()
    }

    fn reload(&mut self, target: Target, cfg: &WatchConfig, now: Instant) -> Option<WatchResult> {
        Some(match target {
            Target::Guide => {
                let copies = AppDirs::guide_copies_path(&cfg.home);
                let _lock = match try_read_copies(&copies) {
                    Ok(lock) => lock,
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        self.touch(target, now);
                        return None;
                    }
                    Err(error) => {
                        return Some(WatchResult::Guide(Err(guide_lock_error(error))));
                    }
                };
                WatchResult::Guide(load_guide(&cfg.sources(), &cfg.pack))
            }
            Target::SearchStrings => {
                let read_at = Instant::now();
                WatchResult::SearchStrings {
                    read_at,
                    result: omni::reload_search_strings(&cfg.search_strings_file),
                }
            }
        })
    }
}

pub enum WatchResult {
    Guide(Result<(Guide, Vec<Diagnostic>), Vec<Diagnostic>>),
    SearchStrings {
        read_at: Instant,
        result: Result<SearchStrings, UiNotice>,
    },
}

pub struct WatchConfig {
    pub guide_dir: Option<PathBuf>,
    pub user_guide: PathBuf,
    pub pack_dir: PathBuf,
    pub home: PathBuf,
    pub search_strings_file: PathBuf,
    pub pack: Arc<DataPack>,
}
impl WatchConfig {
    fn sources(&self) -> SourceDirs<'_> {
        SourceDirs {
            guide_dir: self.guide_dir.as_deref(),
            user_dir: &self.user_guide,
            pack_dir: &self.pack_dir,
        }
    }
}

enum Input {
    Event(notify::Result<notify::Event>),
    Stop,
}

/// 해제는 중단 메시지만 보낸다. notify 해제와 작업 종료는 작업 스레드가 맡는다.
pub struct Watcher {
    input: mpsc::Sender<Input>,
    _worker: thread::JoinHandle<()>,
}
impl Drop for Watcher {
    fn drop(&mut self) {
        let _ = self.input.send(Input::Stop);
    }
}

fn watch_paths(guide_dirs: &[PathBuf], home: &Path) -> Vec<PathBuf> {
    let mut dirs = guide_dirs.to_vec();
    // 폴더 자체의 이름 변경은 그 상위 폴더에서 온다. 사용자 지정 경로는 홈 밖일 수 있다.
    for path in std::iter::once(home).chain(guide_dirs.iter().filter_map(|dir| dir.parent())) {
        if !dirs.iter().any(|dir| same_path(dir, path)) {
            dirs.push(path.to_path_buf());
        }
    }
    dirs
}

pub fn spawn(
    mut cfg: WatchConfig,
) -> Result<(Watcher, async_channel::Receiver<WatchResult>), String> {
    let absolute = |path: &Path| {
        std::path::absolute(path).map_err(|_| "감시 경로를 확인할 수 없습니다".to_owned())
    };
    cfg.guide_dir = cfg.guide_dir.as_deref().map(absolute).transpose()?;
    cfg.user_guide = absolute(&cfg.user_guide)?;
    cfg.pack_dir = absolute(&cfg.pack_dir)?;
    cfg.home = absolute(&cfg.home)?;
    cfg.search_strings_file = absolute(&cfg.search_strings_file)?;
    let guide_dirs = watch_dirs(&cfg.sources());
    let (input, events) = mpsc::channel();
    let callback = input.clone();
    let mut watcher: RecommendedWatcher = notify::recommended_watcher(move |event| {
        let _ = callback.send(Input::Event(event));
    })
    .map_err(|_| "파일 변경 감시를 시작할 수 없습니다".to_owned())?;
    let mut missing_dirs = Vec::new();
    for dir in watch_paths(&guide_dirs, &cfg.home) {
        if !dir.is_dir() {
            log::warn!("감시 폴더가 아직 없습니다");
            missing_dirs.push(dir);
            continue;
        }
        if watcher.watch(&dir, RecursiveMode::NonRecursive).is_err() {
            if dir == cfg.home || guide_dirs.contains(&dir) {
                return Err("감시 폴더를 등록할 수 없습니다".to_owned());
            }
            log::warn!("가이드 상위 폴더를 감시하지 못해 폴더 교체를 감지할 수 없습니다");
        }
    }
    let (done, results) = async_channel::unbounded();
    let worker = thread::Builder::new()
        .name("guide-watch".into())
        .spawn(move || {
            let mut debounce = Debounce::default();
            let check_closed = Duration::from_millis(100);
            let retry_interval = Duration::from_millis(300);
            let mut retry_at = Instant::now() + retry_interval;
            while !done.is_closed() {
                let wait = debounce.next_deadline().map_or(check_closed, |deadline| {
                    deadline
                        .saturating_duration_since(Instant::now())
                        .min(check_closed)
                });
                match events.recv_timeout(wait) {
                    Ok(Input::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    Ok(Input::Event(Ok(event))) => {
                        let now = Instant::now();
                        let moved = matches!(
                            event.kind,
                            EventKind::Create(_)
                                | EventKind::Remove(_)
                                | EventKind::Modify(ModifyKind::Name(_))
                        );
                        for path in event.paths {
                            // 폴더를 통째로 바꾸면 감시는 옛 폴더를 따라간다. 풀어 두고 아래에서 다시 건다.
                            if moved
                                && let Some(dir) = guide_dirs.iter().find(|d| same_path(d, &path))
                                && !missing_dirs.contains(dir)
                            {
                                let _ = watcher.unwatch(dir);
                                missing_dirs.push(dir.clone());
                            }
                            if let Some(target) = classify(&path, &guide_dirs, &cfg.home) {
                                debounce.touch(target, now);
                            }
                        }
                    }
                    Ok(Input::Event(Err(_))) => log::warn!("파일 변경 감시 오류"),
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                }
                if !missing_dirs.is_empty() && Instant::now() >= retry_at {
                    missing_dirs.retain(|dir| {
                        if !dir.is_dir() {
                            return true;
                        }
                        if watcher.watch(dir, RecursiveMode::NonRecursive).is_err() {
                            log::debug!("감시 폴더 등록 재시도 실패");
                            return true;
                        }
                        if guide_dirs.contains(dir) {
                            debounce.touch(Target::Guide, Instant::now());
                        }
                        false
                    });
                    retry_at = Instant::now() + retry_interval;
                }
                let now = Instant::now();
                for target in debounce.due(now) {
                    if let Some(result) = debounce.reload(target, &cfg, now)
                        && done.send_blocking(result).is_err()
                    {
                        return;
                    }
                }
            }
        })
        .map_err(|_| "파일 변경 감시 작업을 시작할 수 없습니다".to_owned())?;
    Ok((
        Watcher {
            input,
            _worker: worker,
        },
        results,
    ))
}

pub(crate) fn diagnostics_text(diagnostics: &[Diagnostic]) -> String {
    // 가이드를 막은 오류가 경고에 밀려 잘리지 않게 앞에 둔다.
    let mut ordered: Vec<_> = diagnostics.iter().collect();
    ordered.sort_by_key(|d| d.severity != Severity::Error);
    let mut text = ordered
        .into_iter()
        .take(5)
        .map(|d| {
            let act = d
                .file
                .file_name()
                .and_then(|name| name.to_str())
                .and_then(act_number);
            match act {
                Some(act) => format!("act-{act}.toml:{}: {}", d.line, d.message),
                None => d.message.clone(),
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    if diagnostics.len() > 5 {
        text.push_str(&format!("\n외 {}개", diagnostics.len() - 5));
    }
    text
}

pub(crate) fn apply_guide_reload(
    session: &mut Session,
    result: Result<(Guide, Vec<Diagnostic>), Vec<Diagnostic>>,
) -> UiNotice {
    let failure = "가이드를 다시 읽지 못해 이전 내용을 유지합니다";
    let (mut text, diagnostics, level) = match result {
        Ok((guide, warnings)) => match session.reload_guide(guide) {
            Ok(()) => (
                "가이드를 다시 읽었습니다".to_owned(),
                warnings,
                NoticeLevel::Info,
            ),
            Err(error) => (
                format!("{failure}\n{}", error.text),
                warnings,
                NoticeLevel::Error,
            ),
        },
        Err(errors) => (
            format!("{failure}. 아래 오류를 고쳐 저장하면 다시 읽습니다"),
            errors,
            NoticeLevel::Error,
        ),
    };
    for diagnostic in &diagnostics {
        log::warn!(
            "가이드 다시 읽기 진단: {}",
            diagnostics_text(std::slice::from_ref(diagnostic))
        );
    }
    if !diagnostics.is_empty() {
        text.push('\n');
        text.push_str(&diagnostics_text(&diagnostics));
    }
    log::info!("{text}");
    UiNotice::new("guide-reload", text, level)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{session::Session, slots::SlotBank};
    use exile_core::{game::Game, guide::parse_file, settings::Settings};

    #[test]
    fn guide_reload_waits_for_import_without_blocking_search() {
        let mut session = session();
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let cfg = WatchConfig {
            guide_dir: None,
            user_guide: home.join("guide"),
            pack_dir: home.join("pack"),
            home: home.into(),
            search_strings_file: home.join("search_strings.toml"),
            pack: session.pack().clone(),
        };
        std::fs::create_dir(home.join("state")).unwrap();
        std::fs::create_dir(&cfg.user_guide).unwrap();
        let lock = std::fs::File::create(home.join("state/guide_copies.json.lock")).unwrap();
        lock.lock().unwrap();
        let write_act = |act, id| {
            std::fs::write(
                cfg.user_guide.join(format!("act-{act}.toml")),
                format!("[meta]\nformat_version=3\nact={act}\ndatapack_min='3.29'\n[[section]]\nid='act-{act}'\n[[section.page]]\narea='1_1_1'\n[[section.page.step]]\nid='{id}'\ntext='step'\n"),
            ).unwrap();
        };
        // 첫 막만 바뀌어도 유효하지만 원래 단계가 아직 다른 막에 없다.
        write_act(1, "new-start");
        assert!(load_guide(&cfg.sources(), &cfg.pack).is_ok());
        let now = gpui::TestAppContext::single().background_executor().now();
        let mut debounce = Debounce::default();
        assert!(
            debounce.reload(Target::Guide, &cfg, now).is_none(),
            "가져오는 중간 상태가 전달됨"
        );
        assert!(matches!(
            debounce.reload(Target::SearchStrings, &cfg, now),
            Some(WatchResult::SearchStrings { .. })
        ));
        write_act(2, "a1-001");
        drop(lock);
        assert_eq!(debounce.due(now + QUIET), [Target::Guide]);
        let Some(WatchResult::Guide(Ok((guide, _)))) =
            debounce.reload(Target::Guide, &cfg, now + QUIET)
        else {
            panic!("가져오기가 끝난 가이드를 읽지 못함");
        };
        session.reload_guide(guide).unwrap();
        let save = session.take_slot_saves().pop().unwrap();
        let saved: exile_core::state::SlotState = serde_json::from_slice(&save.bytes).unwrap();
        for pos in [saved.progress.display, saved.progress.max] {
            assert_eq!((pos.step.as_str(), pos.act), ("a1-001", 2));
        }
    }

    #[test]
    fn guide_replacement_is_watched_outside_home_too() {
        let home = Path::new("home");
        let external = Path::new("custom");
        let guide = external.join("guide");
        let paths = watch_paths(std::slice::from_ref(&guide), home);
        assert!(paths.iter().any(|path| path == external));
        assert!(paths.contains(&guide));
        assert!(paths.contains(&home.to_path_buf()));
        assert_eq!(watch_paths(&[home.join("guide")], home).len(), 2);
    }

    fn session() -> Session {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
        let pack = Arc::new(DataPack::load(&root.join("datapack-mini"), Game::Poe1).unwrap());
        let guide = Guide::new(vec![
            parse_file(
                Path::new("act-1.toml"),
                include_str!("../../core/tests/fixtures/guide/valid/act-1.toml"),
            )
            .unwrap(),
        ]);
        let bank = SlotBank::new(Default::default(), 1, &pack, &guide).unwrap();
        Session::new(pack, guide, bank, &Settings::default()).unwrap()
    }

    #[test]
    fn guide_results_apply_in_order_and_errors_keep_last_good_content() {
        let mut session = session();
        for text in ["첫 변경", "마지막 변경"] {
            let guide = Guide::new(vec![parse_file(Path::new("act-1.toml"), &format!(
                "[meta]\nformat_version=3\nact=1\ndatapack_min=\"3.29\"\n[[section]]\nid=\"test\"\n[[section.page]]\narea=\"1_1_1\"\n[[section.page.step]]\nid=\"a1-001\"\ntext=\"{text}\"\n"
            )).unwrap()]);
            let notice = apply_guide_reload(&mut session, Ok((guide, Vec::new())));
            assert_eq!(notice.key, "guide-reload");
            assert_eq!(
                session.displayed().lines[0]
                    .text
                    .iter()
                    .map(|s| s.text.as_str())
                    .collect::<String>(),
                text
            );
        }
        let errors = parse_file(Path::new("act-1.toml"), "[meta]\nact = [\n").unwrap_err();
        let notice = apply_guide_reload(&mut session, Err(errors));
        assert!(notice.text.contains("이전 내용을 유지합니다"));
        assert!(notice.text.contains("act-1.toml:2:"));
        assert_eq!(
            session.displayed().lines[0]
                .text
                .iter()
                .map(|s| s.text.as_str())
                .collect::<String>(),
            "마지막 변경"
        );
        let notice = apply_guide_reload(&mut session, Ok((Guide::new(Vec::new()), Vec::new())));
        assert!(
            notice
                .text
                .contains("현재 조건에 보이는 가이드 단계가 없습니다")
        );
        assert_eq!(
            session.displayed().lines[0]
                .text
                .iter()
                .map(|s| s.text.as_str())
                .collect::<String>(),
            "마지막 변경"
        );
    }

    #[test]
    fn guide_reload_notice_and_log_text_omit_rejected_toml_key() {
        let file = Path::new("private-dir-xyz/act-1.toml");
        let original = include_str!("../../core/tests/fixtures/guide/valid/act-1.toml");
        let text = original
            .replace("\r\n", "\n")
            .replace("[meta]\n", "[meta]\n'private-key-xyz' = 1\n");
        let errors = parse_file(file, &text).unwrap_err();
        let log_text = diagnostics_text(&errors);
        let notice = apply_guide_reload(&mut session(), Err(errors));
        for text in [&log_text, &notice.text] {
            assert!(text.contains("act-1.toml:2:"));
            assert!(!text.contains("private-key-xyz"));
            assert!(!text.contains("private-dir-xyz"));
        }
        assert!(notice.text.contains("이전 내용을 유지합니다"));
    }

    #[test]
    fn guide_reload_notices_redact_directory_and_read_error() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
        let pack_dir = root.join("datapack-mini");
        let pack = DataPack::load(&pack_dir, Game::Poe1).unwrap();
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("private-user-dir-xyz");
        std::fs::create_dir(&dir).unwrap();
        let dirs = SourceDirs {
            guide_dir: Some(&dir),
            user_dir: temp.path(),
            pack_dir: &pack_dir,
        };
        let mut session = session();

        let notice = apply_guide_reload(&mut session, load_guide(&dirs, &pack));
        assert_eq!(notice.level, NoticeLevel::Error);
        assert!(!notice.text.contains("private-user-dir-xyz"));
        assert!(notice.text.contains("가이드 파일이 없습니다"));

        let file = dir.join("act-1.toml");
        std::fs::write(&file, [0xff]).unwrap();
        let io_error = std::fs::read_to_string(&file).unwrap_err().to_string();
        let notice = apply_guide_reload(&mut session, load_guide(&dirs, &pack));
        assert_eq!(notice.level, NoticeLevel::Error);
        assert!(!notice.text.contains("private-user-dir-xyz"));
        assert!(!notice.text.contains(io_error.as_str()));
        assert!(
            notice
                .text
                .contains("act-1.toml:1: 가이드 파일을 읽을 수 없습니다")
        );

        let private = r"C:\Users\synthetic-private-user\secret.png";
        let original = include_str!("../../core/tests/fixtures/guide/valid/act-1.toml");
        let text = original.replace(
            "recommended_level = 1",
            &format!("sub = ['{{@hint:그림}}']\nhint = '{private}'\nrecommended_level = 1"),
        );
        let line = text
            .lines()
            .position(|line| line.starts_with("hint ="))
            .unwrap()
            + 1;
        std::fs::write(&file, text).unwrap();
        let notice = apply_guide_reload(&mut session, load_guide(&dirs, &pack));
        assert_eq!(notice.level, NoticeLevel::Error);
        assert!(notice.text.contains(&format!("act-1.toml:{line}: hint")));
        for private in [
            private,
            "synthetic-private-user",
            "secret.png",
            "private-user-dir-xyz",
        ] {
            assert!(!notice.text.contains(private));
        }
    }

    #[test]
    fn receiver_loss_stops_idle_worker() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
        let (watcher, rx) = spawn(WatchConfig {
            guide_dir: Some(root.join("missing-watch-guide")),
            user_guide: root.join("unused"),
            pack_dir: root.clone(),
            home: root.join("missing-watch-home"),
            search_strings_file: root.join("missing-watch-home/search_strings.toml"),
            pack: Arc::new(DataPack::load(&root.join("datapack-mini"), Game::Poe1).unwrap()),
        })
        .unwrap();
        assert!(!watcher._worker.is_finished());
        drop(rx);
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if watcher._worker.is_finished() {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "전경 수신자가 없으면 작업자를 끝내야 합니다"
            );
            thread::sleep(Duration::from_millis(10));
        }
    }
}
