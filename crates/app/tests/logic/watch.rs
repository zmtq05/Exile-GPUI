use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use exile_app::{
    omni::reload_search_strings,
    watch::{self, Debounce, Target, WatchConfig, WatchResult},
};
use exile_core::{datapack::DataPack, game::Game};

#[test]
fn classify_accepts_only_act_files_in_watched_dirs() {
    let home = Path::new("home");
    let dirs = vec![home.join("guide"), PathBuf::from("pack/guide")];
    for name in ["act-1.toml", "act-3.toml", "act-10.toml", "act-11.toml"] {
        assert_eq!(
            watch::classify(&dirs[0].join(name), &dirs, home),
            Some(Target::Guide)
        );
    }
    for name in [
        "act-0.toml",
        "act-256.toml",
        "act-03.toml",
        "act-3.toml.tmp",
        "backup/act-3.toml.20261117",
        "settings.toml",
        "sub/act-3.toml",
    ] {
        assert_eq!(watch::classify(&dirs[0].join(name), &dirs, home), None);
    }
    assert_eq!(
        watch::classify(&home.join("search_strings.toml"), &dirs, home),
        Some(Target::SearchStrings)
    );
    assert_eq!(
        watch::classify(&dirs[0].join("search_strings.toml"), &dirs, home),
        None
    );
    assert_eq!(
        watch::classify(Path::new("other/act-3.toml"), &dirs, home),
        None
    );
}

#[test]
fn classify_ignores_ascii_case_for_each_watched_path_component() {
    let home = Path::new("Root/Home");
    let dirs = [home.join("Guide"), PathBuf::from("Root/Pack/Guide")];
    for (path, target) in [
        ("ROOT/hOME/gUiDe/aCt-1.ToMl", Some(Target::Guide)),
        ("root/pACK/GUIDE/ACT-10.TOML", Some(Target::Guide)),
        ("root/hoME/Search_Strings.TOML", Some(Target::SearchStrings)),
        ("ROOT/HOME/GUIDE/ACT-11.TOML", Some(Target::Guide)),
        ("ROOT/HOME/GUIDE/ACT-03.TOML", None),
        ("ROOT/HOME/GUIDE/SUB/ACT-1.TOML", None),
    ] {
        assert_eq!(watch::classify(Path::new(path), &dirs, home), target);
    }
}

#[test]
fn poe2_watcher_ignores_poe1_paths() {
    let home = Path::new("home/poe2");
    let dirs = [home.join("guide")];
    for (path, target) in [
        ("home/search_strings.toml", None),
        ("home/poe2/search_strings.toml", Some(Target::SearchStrings)),
        ("home/guide/act-1.toml", None),
        ("home/poe2/guide/act-1.toml", Some(Target::Guide)),
    ] {
        assert_eq!(watch::classify(Path::new(path), &dirs, home), target);
    }
}

#[test]
fn debounce_waits_for_quiet() {
    let now = Instant::now();
    let mut d = Debounce::default();
    d.touch(Target::Guide, now);
    d.touch(Target::Guide, now + Duration::from_millis(200));
    assert_eq!(d.next_deadline(), Some(now + Duration::from_millis(500)));
    assert!(d.due(now + Duration::from_millis(499)).is_empty());
    assert_eq!(d.due(now + Duration::from_millis(500)), [Target::Guide]);
    assert!(d.due(now + Duration::from_secs(1)).is_empty());
    assert_eq!(d.next_deadline(), None);
}

#[test]
fn debounce_targets_independent() {
    let now = Instant::now();
    let mut d = Debounce::default();
    d.touch(Target::Guide, now);
    d.touch(Target::SearchStrings, now + Duration::from_millis(100));
    assert_eq!(d.due(now + Duration::from_millis(300)), [Target::Guide]);
    assert_eq!(
        d.due(now + Duration::from_millis(400)),
        [Target::SearchStrings]
    );
}

struct Fixture {
    home: tempfile::TempDir,
    pack: Arc<DataPack>,
}
impl Fixture {
    fn new() -> Self {
        let home = tempfile::tempdir().unwrap();
        fs::create_dir_all(home.path().join("guide")).unwrap();
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
        let pack = Arc::new(DataPack::load(&root.join("datapack-mini"), Game::Poe1).unwrap());
        Self { home, pack }
    }
    fn spawn(&self) -> (watch::Watcher, async_channel::Receiver<WatchResult>) {
        self.spawn_at(self.home.path(), self.home.path().join("guide"))
    }
    fn spawn_at(
        &self,
        home: &Path,
        guide: PathBuf,
    ) -> (watch::Watcher, async_channel::Receiver<WatchResult>) {
        watch::spawn(WatchConfig {
            guide_dir: Some(guide),
            user_guide: self.home.path().join("unused"),
            pack_dir: self.home.path().join("pack"),
            home: home.to_path_buf(),
            search_strings_file: home.join("search_strings.toml"),
            pack: self.pack.clone(),
        })
        .unwrap()
    }
    fn write_guide(&self, name: &str) {
        fs::write(
            self.home.path().join("guide").join(name),
            include_str!("../../../core/tests/fixtures/guide/valid/act-1.toml"),
        )
        .unwrap();
    }
}
fn receive(rx: &async_channel::Receiver<WatchResult>) -> WatchResult {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match rx.try_recv() {
            Ok(result) => return result,
            Err(async_channel::TryRecvError::Empty) if Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(10))
            }
            Err(error) => panic!("감시 결과 대기 실패: {error}"),
        }
    }
}
fn assert_quiet(rx: &async_channel::Receiver<WatchResult>) {
    thread::sleep(Duration::from_millis(800));
    assert!(matches!(
        rx.try_recv(),
        Err(async_channel::TryRecvError::Empty)
    ));
}

#[test]
fn rename_into_place_triggers_reload() {
    let f = Fixture::new();
    let (watcher, rx) = f.spawn();
    f.write_guide("act-1.toml.tmp");
    fs::rename(
        f.home.path().join("guide/act-1.toml.tmp"),
        f.home.path().join("guide/act-1.toml"),
    )
    .unwrap();
    assert!(matches!(receive(&rx), WatchResult::Guide(Ok(_))));
    assert_quiet(&rx);
    drop(watcher);
}

#[test]
fn guide_directory_created_after_spawn_reloads_and_stays_watched() {
    let f = Fixture::new();
    let guide_dir = f.home.path().join("guide");
    let staging = f.home.path().join("staging");
    let original = include_str!("../../../core/tests/fixtures/guide/valid/act-1.toml");
    fs::rename(&guide_dir, &staging).unwrap();
    fs::write(staging.join("act-1.toml"), original).unwrap();

    let (_watcher, rx) = f.spawn();
    fs::rename(&staging, &guide_dir).unwrap();
    let WatchResult::Guide(Ok((guide, _))) = receive(&rx) else {
        panic!("가이드 폴더 등록 뒤 첫 갱신이 필요합니다");
    };
    assert_eq!(guide.files[0].meta.act, 1);

    fs::write(
        guide_dir.join("act-1.toml"),
        original.replace("head for the exit", "find the exit"),
    )
    .unwrap();
    let WatchResult::Guide(Ok((guide, _))) = receive(&rx) else {
        panic!("막 파일 수정 뒤 두 번째 갱신이 필요합니다");
    };
    assert!(
        guide.files[0].sections[0].pages[0].steps[0]
            .text
            .contains("find the exit")
    );
}

#[test]
fn replaced_guide_directory_reloads_and_stays_watched() {
    for external in [false, true] {
        check_guide_replacement(external, false);
    }
}

#[test]
fn replacement_after_external_parent_appears_stays_watched() {
    check_guide_replacement(true, true);
}

fn check_guide_replacement(external: bool, missing_parent: bool) {
    let f = Fixture::new();
    let guide_dir = f.home.path().join(if missing_parent {
        "custom/guide"
    } else {
        "guide"
    });
    let staging = f.home.path().join("staging");
    let original = include_str!("../../../core/tests/fixtures/guide/valid/act-1.toml");
    let with_step = |step: &str| original.replace("head for the exit", step);
    fs::create_dir(&staging).unwrap();
    fs::write(staging.join("act-1.toml"), with_step("take the stairs")).unwrap();
    f.write_guide("act-1.toml");
    let home = tempfile::tempdir().unwrap();
    let (_watcher, rx) = f.spawn_at(
        if external { home.path() } else { f.home.path() },
        guide_dir.clone(),
    );
    let receive_step = |step: &str| {
        // 폴더를 다시 거는 동안 같은 내용을 한 번 더 읽을 수 있다.
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            let WatchResult::Guide(Ok((guide, _))) = receive(&rx) else {
                panic!("가이드 갱신이 필요합니다");
            };
            let text = &guide.files[0].sections[0].pages[0].steps[0].text;
            if text.contains(step) {
                return;
            }
        }
        panic!("가이드 단계 갱신 누락: {step}");
    };

    if missing_parent {
        fs::create_dir(guide_dir.parent().unwrap()).unwrap();
        fs::rename(f.home.path().join("guide"), &guide_dir).unwrap();
        receive_step("head for the exit");
    }
    fs::rename(&guide_dir, f.home.path().join("backup")).unwrap();
    fs::rename(&staging, &guide_dir).unwrap();
    receive_step("take the stairs");
    fs::write(guide_dir.join("act-1.toml"), with_step("find the exit")).unwrap();
    receive_step("find the exit");
}

#[test]
fn burst_of_writes_coalesces() {
    let f = Fixture::new();
    let (watcher, rx) = f.spawn();
    for _ in 0..5 {
        f.write_guide("act-1.toml");
        thread::sleep(Duration::from_millis(15));
    }
    assert!(matches!(receive(&rx), WatchResult::Guide(Ok(_))));
    assert_quiet(&rx);
    drop(watcher);
}

#[test]
fn broken_guide_reports_err_with_line() {
    let f = Fixture::new();
    let (watcher, rx) = f.spawn();
    fs::write(
        f.home.path().join("guide/act-1.toml"),
        "[meta]\nformat_version = 2\nact = [\n",
    )
    .unwrap();
    let WatchResult::Guide(Err(errors)) = receive(&rx) else {
        panic!("가이드 오류가 필요합니다")
    };
    assert!(
        errors
            .iter()
            .any(|d| d.line >= 3 && d.file.ends_with("act-1.toml"))
    );
    drop(watcher);
}

#[test]
fn rejected_hint_path_is_absent_from_watcher_diagnostics() {
    let f = Fixture::new();
    let (_watcher, rx) = f.spawn();
    let private = r"C:\Users\synthetic-private-user\secret.png";
    let text = format!(
        "[meta]\nformat_version = 3\nact = 1\ndatapack_min = '3.29'\n\
         [[section]]\nid = 'test'\n[[section.page]]\narea = '1_1_1'\n\
         [[section.page.step]]\nid = 'a1-001'\ntext = '{{@hint:그림}}'\nhint = '{private}'\n"
    );
    fs::write(f.home.path().join("guide/act-1.toml"), text).unwrap();
    let WatchResult::Guide(Err(errors)) = receive(&rx) else {
        panic!("가이드 오류가 필요합니다")
    };
    let [diagnostic] = errors.as_slice() else {
        panic!("{errors:?}");
    };
    assert!(diagnostic.file.ends_with("act-1.toml"));
    assert_eq!(diagnostic.line, 12);
    assert!(diagnostic.message.contains("hint"));
    for private in [private, "synthetic-private-user", "secret.png"] {
        assert!(!diagnostic.message.contains(private));
    }
}

#[test]
fn rejected_toml_key_is_absent_from_watcher_diagnostics() {
    let f = Fixture::new();
    let (_watcher, rx) = f.spawn();
    let original = include_str!("../../../core/tests/fixtures/guide/valid/act-1.toml");
    let text = original
        .replace("\r\n", "\n")
        .replace("[meta]\n", "[meta]\n'private-key-xyz' = 1\n");
    fs::write(f.home.path().join("guide/act-1.toml"), text).unwrap();

    let WatchResult::Guide(Err(errors)) = receive(&rx) else {
        panic!("가이드 오류가 필요합니다");
    };
    let [diagnostic] = errors.as_slice() else {
        panic!("{errors:?}");
    };
    assert!(diagnostic.file.ends_with("act-1.toml"));
    assert_eq!(diagnostic.line, 2);
    assert!(!diagnostic.message.contains("private-key-xyz"));
}

#[test]
fn dropping_watcher_closes_results_promptly() {
    let f = Fixture::new();
    let (watcher, rx) = f.spawn();
    drop(watcher);
    let deadline = Instant::now() + Duration::from_secs(5);
    while !rx.is_closed() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(10));
    }
    assert!(rx.is_closed());
}

#[test]
fn search_save_reloads_and_missing_file_is_not_recreated() {
    let f = Fixture::new();
    let (watcher, rx) = f.spawn();
    let path = f.home.path().join("search_strings.toml");
    fs::write(
        &path,
        exile_core::search_strings::DEFAULT_SEARCH_STRINGS_TOML,
    )
    .unwrap();
    assert!(matches!(
        receive(&rx),
        WatchResult::SearchStrings { result: Ok(_), .. }
    ));
    fs::remove_file(&path).unwrap();
    assert!(matches!(
        receive(&rx),
        WatchResult::SearchStrings { result: Err(_), .. }
    ));
    assert!(!path.exists());
    drop(watcher);
}

#[test]
fn reload_search_strings_error_has_line_and_creates_no_file() {
    let f = Fixture::new();
    let path = f.home.path().join("search_strings.toml");
    let error = reload_search_strings(&path).unwrap_err();
    assert!(error.text.contains("정규식을 읽지 못했습니다 (파일 없음)"));
    assert_eq!(error.key, "search-reload");
    assert!(!path.exists());
    fs::write(&path, "# 시험\n[list\n").unwrap();
    let error = reload_search_strings(&path).unwrap_err();
    assert!(error.text.contains("search_strings.toml:2:"));
    assert_eq!(fs::read_to_string(path).unwrap(), "# 시험\n[list\n");
}
