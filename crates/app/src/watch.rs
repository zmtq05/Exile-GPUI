use std::{
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
    thread,
    time::{Duration, Instant},
};

use exile_core::{
    Diagnostic,
    datapack::DataPack,
    guide::{
        Guide,
        sources::{SourceDirs, load_guide, watch_dirs},
        view::act_number,
    },
    search_strings::SearchStrings,
};
use notify::{RecommendedWatcher, RecursiveMode, Watcher as _};

use crate::{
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
    if same_path(parent, home) && name == "search_strings.toml" {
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
}

pub enum WatchResult {
    Guide(Result<(Guide, Vec<Diagnostic>), Vec<Diagnostic>>),
    SearchStrings(Result<SearchStrings, UiNotice>),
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

pub fn spawn(
    mut cfg: WatchConfig,
) -> Result<(Watcher, async_channel::Receiver<WatchResult>), String> {
    let absolute = |path: &Path| std::path::absolute(path).map_err(|error| error.to_string());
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
    .map_err(|error| error.to_string())?;
    let mut dirs = guide_dirs.clone();
    if !dirs.contains(&cfg.home) {
        dirs.push(cfg.home.clone());
    }
    let mut missing_guide_dirs = Vec::new();
    for dir in dirs {
        if !dir.is_dir() {
            log::warn!("감시 폴더가 아직 없습니다: {}", dir.display());
            if guide_dirs.contains(&dir) {
                missing_guide_dirs.push(dir);
            }
            continue;
        }
        watcher
            .watch(&dir, RecursiveMode::NonRecursive)
            .map_err(|error| format!("{}: {error}", dir.display()))?;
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
                        for path in event.paths {
                            if let Some(target) = classify(&path, &guide_dirs, &cfg.home) {
                                debounce.touch(target, now);
                            }
                        }
                    }
                    Ok(Input::Event(Err(error))) => log::warn!("파일 변경 감시 오류: {error}"),
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                }
                if !missing_guide_dirs.is_empty() && Instant::now() >= retry_at {
                    missing_guide_dirs.retain(|dir| {
                        if !dir.is_dir() {
                            return true;
                        }
                        if let Err(error) = watcher.watch(dir, RecursiveMode::NonRecursive) {
                            log::debug!("감시 폴더 등록 재시도 실패: {}: {error}", dir.display());
                            return true;
                        }
                        // Pick up files created before the directory could be watched.
                        debounce.touch(Target::Guide, Instant::now());
                        false
                    });
                    retry_at = Instant::now() + retry_interval;
                }
                for target in debounce.due(Instant::now()) {
                    let result = match target {
                        Target::Guide => WatchResult::Guide(load_guide(&cfg.sources(), &cfg.pack)),
                        Target::SearchStrings => WatchResult::SearchStrings(
                            omni::reload_search_strings(&cfg.search_strings_file),
                        ),
                    };
                    if done.send_blocking(result).is_err() {
                        return;
                    }
                }
            }
        })
        .map_err(|error| error.to_string())?;
    Ok((
        Watcher {
            input,
            _worker: worker,
        },
        results,
    ))
}

pub(crate) fn diagnostics_text(diagnostics: &[Diagnostic]) -> String {
    let mut text = diagnostics
        .iter()
        .take(5)
        .map(|d| {
            let name = d
                .file
                .file_name()
                .unwrap_or(d.file.as_os_str())
                .to_string_lossy();
            format!("{name}:{}: {}", d.line, d.message)
        })
        .collect::<Vec<_>>()
        .join("\n");
    if diagnostics.len() > 5 {
        text.push_str(&format!("\n외 {}건", diagnostics.len() - 5));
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
        Err(errors) => (failure.to_owned(), errors, NoticeLevel::Error),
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
