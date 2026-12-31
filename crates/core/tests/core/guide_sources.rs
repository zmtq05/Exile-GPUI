use exile_core::datapack::DataPack;
use exile_core::game::Game;
use exile_core::guide::sources::{
    CopyOutcome, Origin, SourceDirs, copy_act, keep_copy, load_guide, reset_act,
    reset_act_if_matches, resolve_all, review_broken_guide, stale_copies, watch_dirs,
};
use exile_core::state::guide_copies::{GuideCopies, GuideCopy};
use exile_core::state::store::load_or_default;
use exile_core::{DiagnosticKind, Severity};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Barrier, mpsc},
    thread,
    time::Duration,
};

const ABC_HASH: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

struct Temp(tempfile::TempDir, PathBuf, PathBuf, PathBuf);
impl Temp {
    fn new(name: &str) -> Self {
        let temp = tempfile::Builder::new().prefix(name).tempdir().unwrap();
        let path = temp.path();
        std::fs::create_dir_all(path.join("pack/guide")).unwrap();
        std::fs::create_dir_all(path.join("custom")).unwrap();
        std::fs::create_dir_all(path.join("user")).unwrap();
        let custom = path.join("custom");
        let user = path.join("user");
        let pack = path.join("pack");
        Self(temp, custom, user, pack)
    }
    fn put(&self, name: &str, text: &str) {
        std::fs::write(self.0.path().join(name), text).unwrap();
    }
    fn dirs(&self, custom: bool) -> SourceDirs<'_> {
        SourceDirs {
            guide_dir: custom.then_some(self.1.as_path()),
            user_dir: &self.2,
            pack_dir: &self.3,
        }
    }
    fn copies_file(&self) -> PathBuf {
        self.0.path().join("guide_copies.json")
    }
    fn copies(&self) -> GuideCopies {
        let loaded = load_or_default(&self.copies_file());
        assert!(loaded.writable);
        assert!(loaded.notices.is_empty());
        loaded.value
    }
    fn copy(&self, act: u8) -> Result<CopyOutcome, String> {
        copy_act(
            act,
            &self.0.path().join("user"),
            &self.0.path().join("pack"),
            &self.copies_file(),
            "3.27.0",
        )
    }
    fn reset(&self, act: u8) -> Result<bool, String> {
        reset_act(
            act,
            &self.0.path().join("user"),
            &self.copies_file(),
            "20261117101500",
        )
    }
}
fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

#[test]
fn guide_dir_wins_and_ignores_user_copy() {
    let temp = Temp::new("exclusive");
    temp.put("custom/act-1.toml", "");
    temp.put("user/act-1.toml", "");
    temp.put("pack/guide/act-1.toml", "");
    let files = resolve_all(&temp.dirs(true)).unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].name, "act-1.toml");
    assert_eq!(files[0].origin, Origin::GuideDir);
    assert_eq!(files[0].path, temp.0.path().join("custom/act-1.toml"));
}

#[test]
fn guide_dir_missing_file_not_filled_from_pack() {
    let temp = Temp::new("exclusive-missing");
    temp.put("user/act-2.toml", "");
    temp.put("pack/guide/act-2.toml", "");
    assert!(resolve_all(&temp.dirs(true)).unwrap().is_empty());
}

#[test]
fn user_copy_before_pack() {
    let temp = Temp::new("user-priority");
    temp.put("user/act-1.toml", "");
    temp.put("pack/guide/act-1.toml", "");
    let file = resolve_all(&temp.dirs(false))
        .unwrap()
        .into_iter()
        .find(|file| file.name == "act-1.toml")
        .unwrap();
    assert_eq!(file.origin, Origin::UserCopy);
    assert_eq!(file.path, temp.0.path().join("user/act-1.toml"));
}

#[test]
fn pack_when_unset() {
    let temp = Temp::new("pack");
    for n in (1..=10).rev() {
        temp.put(&format!("pack/guide/act-{n}.toml"), "");
    }
    std::fs::create_dir(temp.0.path().join("pack/guide/act-12.toml")).unwrap();
    let files = resolve_all(&temp.dirs(false)).unwrap();
    assert_eq!(
        files.iter().map(|f| f.name.clone()).collect::<Vec<_>>(),
        (1..=10)
            .map(|n| format!("act-{n}.toml"))
            .collect::<Vec<_>>()
    );
    assert!(files.iter().all(|f| f.origin == Origin::Pack));
    assert_eq!(files[0].path, temp.0.path().join("pack/guide/act-1.toml"));
}

#[test]
fn extra_acts_use_numeric_order_and_user_overrides() {
    let temp = Temp::new("extra-acts");
    for n in [2, 10, 11, 100] {
        temp.put(&format!("pack/guide/act-{n}.toml"), "");
    }
    temp.put("user/act-11.toml", "");
    temp.put("user/act-15.toml", "");
    temp.put("user/act-015.toml", "");
    let files = resolve_all(&temp.dirs(false)).unwrap();
    assert_eq!(
        files
            .iter()
            .map(|f| (f.name.as_str(), f.origin))
            .collect::<Vec<_>>(),
        [
            ("act-2.toml", Origin::Pack),
            ("act-10.toml", Origin::Pack),
            ("act-11.toml", Origin::UserCopy),
            ("act-15.toml", Origin::UserCopy),
            ("act-100.toml", Origin::Pack),
        ]
    );
}

#[test]
fn resolve_follows_creation() {
    let temp = Temp::new("creation");
    temp.put("pack/guide/act-1.toml", "");
    assert_eq!(
        resolve_all(&temp.dirs(false))
            .unwrap()
            .into_iter()
            .find(|file| file.name == "act-1.toml")
            .unwrap()
            .origin,
        Origin::Pack
    );
    assert!(resolve_all(&temp.dirs(true)).unwrap().is_empty());
    temp.put("custom/act-1.toml", "");
    assert_eq!(
        resolve_all(&temp.dirs(true))
            .unwrap()
            .into_iter()
            .find(|file| file.name == "act-1.toml")
            .unwrap()
            .origin,
        Origin::GuideDir
    );
}

#[test]
fn copy_then_resolve_switches_to_user_copy() {
    let temp = Temp::new("copy-resolve");
    temp.put("pack/guide/act-3.toml", "abc");
    assert_eq!(
        resolve_all(&temp.dirs(false))
            .unwrap()
            .into_iter()
            .find(|file| file.name == "act-3.toml")
            .unwrap()
            .origin,
        Origin::Pack
    );
    assert_eq!(temp.copy(3).unwrap(), CopyOutcome::Copied);
    assert_eq!(
        std::fs::read(temp.0.path().join("user/act-3.toml")).unwrap(),
        b"abc"
    );
    assert_eq!(
        resolve_all(&temp.dirs(false))
            .unwrap()
            .into_iter()
            .find(|file| file.name == "act-3.toml")
            .unwrap()
            .origin,
        Origin::UserCopy
    );
    assert_eq!(
        std::fs::read_dir(temp.0.path().join("user"))
            .unwrap()
            .count(),
        1
    );
}

#[test]
fn reset_then_resolve_switches_back_to_pack() {
    let temp = Temp::new("reset-resolve");
    temp.put("pack/guide/act-3.toml", "abc");
    temp.copy(3).unwrap();
    assert!(temp.reset(3).unwrap());
    assert_eq!(
        resolve_all(&temp.dirs(false))
            .unwrap()
            .into_iter()
            .find(|file| file.name == "act-3.toml")
            .unwrap()
            .origin,
        Origin::Pack
    );
    assert!(!temp.copies().files.contains_key("act-3.toml"));
}

#[test]
fn copy_writes_base_hash_and_patch() {
    let temp = Temp::new("copy-metadata");
    temp.put("pack/guide/act-3.toml", "abc");
    temp.copy(3).unwrap();
    let copies = temp.copies();
    assert_eq!(copies.files.len(), 1);
    assert_eq!(copies.files["act-3.toml"].base_hash, ABC_HASH);
    assert_eq!(copies.files["act-3.toml"].pack_patch, "3.27.0");
}

#[test]
fn copy_does_not_overwrite_existing_copy() {
    let temp = Temp::new("copy-existing");
    temp.put("pack/guide/act-3.toml", "abc");
    temp.put("user/act-3.toml", "사용자 수정");
    assert_eq!(temp.copy(3).unwrap(), CopyOutcome::SkippedExists);
    assert_eq!(
        std::fs::read_to_string(temp.0.path().join("user/act-3.toml")).unwrap(),
        "사용자 수정"
    );
    assert!(!temp.copies_file().exists());
    assert_eq!(
        std::fs::read_dir(temp.0.path().join("user"))
            .unwrap()
            .count(),
        1
    );
}

#[test]
fn copy_preserves_other_entries() {
    let temp = Temp::new("copy-preserve");
    temp.put("pack/guide/act-2.toml", "이전 팩");
    temp.copy(2).unwrap();
    let previous = temp.copies().files["act-2.toml"].clone();
    temp.put("pack/guide/act-3.toml", "abc");
    temp.copy(3).unwrap();
    assert_eq!(temp.copies().files["act-2.toml"], previous);
}

#[test]
fn copy_without_pack_file_errors() {
    let temp = Temp::new("copy-no-pack");
    assert!(temp.copy(3).is_err());
    assert!(!temp.0.path().join("user/act-3.toml").exists());
    assert!(!temp.copies_file().exists());
}

#[test]
fn reset_moves_to_backup_with_stamp() {
    let temp = Temp::new("reset-backup");
    temp.put("user/act-3.toml", "사용자 수정");
    assert!(temp.reset(3).unwrap());
    assert!(!temp.0.path().join("user/act-3.toml").exists());
    assert_eq!(
        std::fs::read_to_string(temp.0.path().join("user/backup/act-3.toml.20261117101500"))
            .unwrap(),
        "사용자 수정"
    );
}

#[test]
fn reset_existing_backup_preserves_backup_copy_and_metadata() {
    let temp = Temp::new("reset-existing-backup");
    temp.put("pack/guide/act-3.toml", "abc");
    temp.copy(3).unwrap();
    temp.put("user/act-3.toml", "지금 사본");
    std::fs::create_dir(temp.0.path().join("user/backup")).unwrap();
    temp.put("user/backup/act-3.toml.20261117101500", "이전 백업");
    let before = std::fs::read(temp.copies_file()).unwrap();
    assert!(temp.reset(3).is_err());
    assert_eq!(
        std::fs::read_to_string(temp.0.path().join("user/backup/act-3.toml.20261117101500"))
            .unwrap(),
        "이전 백업"
    );
    assert_eq!(
        std::fs::read_to_string(temp.0.path().join("user/act-3.toml")).unwrap(),
        "지금 사본"
    );
    assert_eq!(std::fs::read(temp.copies_file()).unwrap(), before);
}

#[test]
fn reset_without_copy_or_entry_does_not_create_metadata() {
    let temp = Temp::new("reset-empty");
    assert!(!temp.reset(3).unwrap());
    assert!(!temp.copies_file().try_exists().unwrap());
}

#[test]
fn reset_without_copy_or_entry_leaves_other_metadata_byte_for_byte() {
    let temp = Temp::new("reset-unrelated");
    temp.put("pack/guide/act-2.toml", "abc");
    temp.copy(2).unwrap();
    let metadata = serde_json::to_string(&temp.copies()).unwrap();
    temp.put("guide_copies.json", &metadata);

    assert!(!temp.reset(3).unwrap());
    assert_eq!(fs::read_to_string(temp.copies_file()).unwrap(), metadata);
}

#[test]
fn reset_without_copy_still_reports_unreadable_metadata() {
    let temp = Temp::new("reset-unreadable");
    fs::create_dir(temp.copies_file()).unwrap();
    assert!(temp.reset(3).unwrap_err().contains("읽기 전용 상태 파일"));
    assert!(temp.copies_file().is_dir());
}

#[test]
fn reset_without_copy_clears_entry_and_returns_false() {
    let temp = Temp::new("reset-no-copy");
    temp.put("pack/guide/act-3.toml", "abc");
    temp.copy(3).unwrap();
    std::fs::remove_file(temp.0.path().join("user/act-3.toml")).unwrap();
    assert!(!temp.reset(3).unwrap());
    assert!(!temp.copies().files.contains_key("act-3.toml"));
}

#[test]
fn reset_preserves_other_entries() {
    let temp = Temp::new("reset-preserve");
    for act in [2, 3] {
        temp.put(&format!("pack/guide/act-{act}.toml"), "abc");
        temp.copy(act).unwrap();
    }
    let previous = temp.copies().files["act-2.toml"].clone();
    temp.reset(3).unwrap();
    assert_eq!(temp.copies().files.len(), 1);
    assert_eq!(temp.copies().files["act-2.toml"], previous);
}

#[test]
fn broken_guide_reset_only_moves_copies_matching_the_reviewed_bytes() {
    let temp = Temp::new("reviewed-copies");
    let pack = DataPack::load(&fixture("datapack-mini"), Game::Poe1).unwrap();
    for act in [1, 2] {
        let name = format!("guide/act-{act}.toml");
        fs::copy(
            fixture(&format!("guide/valid/act-{act}.toml")),
            temp.3.join(name),
        )
        .unwrap();
        temp.copy(act).unwrap();
    }
    fs::write(temp.2.join("act-1.toml"), [0xff]).unwrap();
    temp.put("user/act-2.toml", "[meta");
    let review = review_broken_guide(&temp.dirs(false), &pack).unwrap();
    let reset =
        |act| reset_act_if_matches(act, &temp.2, &temp.copies_file(), "01", review.copies[&act]);
    assert!(reset(1).unwrap());
    assert_eq!(
        fs::read(temp.2.join("backup/act-1.toml.01")).unwrap(),
        [0xff]
    );
    assert!(!temp.copies().files.contains_key("act-1.toml"));

    let fixed = fs::read(temp.3.join("guide/act-2.toml")).unwrap();
    let metadata = fs::read(temp.copies_file()).unwrap();
    fs::write(temp.2.join("act-2.toml"), &fixed).unwrap();
    assert!(reset(2).is_err());
    assert_eq!(fs::read(temp.2.join("act-2.toml")).unwrap(), fixed);
    assert!(!temp.2.join("backup/act-2.toml.01").exists());
    assert_eq!(fs::read(temp.copies_file()).unwrap(), metadata);
    assert!(review_broken_guide(&temp.dirs(false), &pack).is_none());
}

#[test]
fn guide_copy_operations_wait_for_the_same_lock() {
    let temp = Temp::new("guide-copies-lock");
    temp.put("pack/guide/act-1.toml", "act 1");
    temp.put("pack/guide/act-2.toml", "abc");
    temp.put("pack/guide/act-3.toml", "old act 3");
    temp.copy(1).unwrap();
    temp.copy(3).unwrap();
    let copies_file = temp.copies_file();
    let initial_metadata = fs::read(&copies_file).unwrap();
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(temp.0.path().join("guide_copies.json.lock"))
        .unwrap();
    lock.lock().unwrap();

    let operations: [fn(&Temp); 3] = [
        |temp| assert_eq!(temp.copy(2).unwrap(), CopyOutcome::Copied),
        |temp| assert!(temp.reset(1).unwrap()),
        |temp| keep_copy(3, &temp.3, &temp.copies_file()).unwrap(),
    ];
    let start = Barrier::new(operations.len() + 1);
    let (finished, completion) = mpsc::channel();
    thread::scope(|scope| {
        for operation in operations {
            let (temp, start, finished) = (&temp, &start, finished.clone());
            scope.spawn(move || {
                start.wait();
                operation(temp);
                finished.send(()).unwrap();
            });
        }
        drop(finished);
        start.wait();
        let pending = completion.recv_timeout(Duration::from_millis(200));
        let act1_exists = temp.2.join("act-1.toml").exists();
        let act2_exists = temp.2.join("act-2.toml").exists();
        let metadata = fs::read(&copies_file);
        let pack_update = fs::write(temp.3.join("guide/act-3.toml"), "abc");
        drop(lock);

        assert_eq!(pending, Err(mpsc::RecvTimeoutError::Timeout));
        assert!(act1_exists);
        assert!(!act2_exists);
        assert_eq!(metadata.unwrap(), initial_metadata);
        pack_update.unwrap();
    });
    assert_eq!(completion.try_iter().count(), 3);

    let copies = temp.copies();
    assert_eq!(copies.files.len(), 2);
    assert_eq!(copies.files["act-2.toml"].base_hash, ABC_HASH);
    assert_eq!(copies.files["act-3.toml"].base_hash, ABC_HASH);
    assert_eq!(copies.files["act-3.toml"].pack_patch, "3.27.0");
}

#[test]
fn stale_when_pack_changed() {
    let temp = Temp::new("stale-changed");
    for act in [11, 10, 2, 3] {
        temp.put(&format!("pack/guide/act-{act}.toml"), "이전 팩");
        temp.copy(act).unwrap();
        temp.put(&format!("pack/guide/act-{act}.toml"), "abc");
    }
    let dirs = temp.dirs(false);
    let stale = stale_copies(&temp.copies(), dirs.user_dir, dirs.pack_dir);
    assert_eq!(
        stale.iter().map(|s| s.act).collect::<Vec<_>>(),
        [2, 3, 10, 11]
    );
    assert!(stale.iter().all(|s| s.pack_hash == ABC_HASH));
}

#[test]
fn not_stale_when_same() {
    let temp = Temp::new("stale-same");
    temp.put("pack/guide/act-3.toml", "abc");
    temp.copy(3).unwrap();
    temp.put("user/act-3.toml", "사용자 수정");
    let dirs = temp.dirs(false);
    assert!(stale_copies(&temp.copies(), dirs.user_dir, dirs.pack_dir).is_empty());
}

#[test]
fn stale_ignores_missing_user_copy() {
    let temp = Temp::new("stale-no-user");
    temp.put("pack/guide/act-3.toml", "이전 팩");
    temp.copy(3).unwrap();
    temp.put("pack/guide/act-3.toml", "abc");
    std::fs::remove_file(temp.0.path().join("user/act-3.toml")).unwrap();
    let dirs = temp.dirs(false);
    assert!(stale_copies(&temp.copies(), dirs.user_dir, dirs.pack_dir).is_empty());
}

#[test]
fn stale_ignores_missing_pack_and_non_act_keys() {
    let temp = Temp::new("stale-invalid");
    temp.put("user/act-3.toml", "사용자 수정");
    let mut copies = GuideCopies::default();
    for name in ["act-3.toml", "act-0.toml", "act-11.toml", "other.toml"] {
        copies.files.insert(name.into(), GuideCopy::default());
    }
    let dirs = temp.dirs(false);
    assert!(stale_copies(&copies, dirs.user_dir, dirs.pack_dir).is_empty());
}

#[test]
fn keep_copy_updates_base_hash_and_clears_stale() {
    let temp = Temp::new("keep");
    for act in [2, 3] {
        temp.put(&format!("pack/guide/act-{act}.toml"), "이전 팩");
        temp.copy(act).unwrap();
    }
    let previous = temp.copies().files["act-2.toml"].clone();
    temp.put("pack/guide/act-3.toml", "abc");
    keep_copy(3, &temp.0.path().join("pack"), &temp.copies_file()).unwrap();
    let copies = temp.copies();
    assert_eq!(copies.files["act-3.toml"].base_hash, ABC_HASH);
    assert_eq!(copies.files["act-3.toml"].pack_patch, "3.27.0");
    assert_eq!(copies.files["act-2.toml"], previous);
    assert_eq!(
        std::fs::read_to_string(temp.0.path().join("user/act-3.toml")).unwrap(),
        "이전 팩"
    );
    let dirs = temp.dirs(false);
    assert!(stale_copies(&copies, dirs.user_dir, dirs.pack_dir).is_empty());
}

#[test]
fn watch_dirs_with_and_without_guide_dir() {
    let temp = Temp::new("watch");
    assert_eq!(watch_dirs(&temp.dirs(true)), [temp.0.path().join("custom")]);
    assert_eq!(
        watch_dirs(&temp.dirs(false)),
        [temp.0.path().join("user"), temp.0.path().join("pack/guide")]
    );
    let missing = temp.0.path().join("missing");
    assert_eq!(
        watch_dirs(&SourceDirs {
            guide_dir: Some(&missing),
            ..temp.dirs(false)
        }),
        [missing]
    );
}

#[test]
fn copy_rolls_back_when_metadata_is_newer_or_unreadable() {
    for (name, unreadable) in [("copy-newer", false), ("copy-unreadable", true)] {
        let temp = Temp::new(name);
        temp.put("pack/guide/act-3.toml", "abc");
        if unreadable {
            std::fs::create_dir(temp.copies_file()).unwrap();
        } else {
            temp.put("guide_copies.json", r#"{"format_version":999,"files":{}}"#);
        }
        let error = temp.copy(3).unwrap_err();
        assert!(error.contains("읽기 전용 상태 파일"), "{error}");
        assert!(
            std::fs::read_dir(temp.0.path().join("user"))
                .unwrap()
                .next()
                .is_none()
        );
        if !unreadable {
            assert_eq!(
                std::fs::read_to_string(temp.copies_file()).unwrap(),
                r#"{"format_version":999,"files":{}}"#
            );
        }
    }
}

#[test]
fn reset_restores_active_copy_when_metadata_is_newer() {
    let temp = Temp::new("reset-newer");
    let custom = "# 사용자 수정\r\n";
    let metadata = "{\r\n  \"format_version\": 999, \"files\": {}\r\n}\r\n";
    temp.put("user/act-3.toml", custom);
    temp.put("guide_copies.json", metadata);
    assert!(temp.reset(3).unwrap_err().contains("읽기 전용 상태 파일"));
    assert_eq!(
        std::fs::read(temp.0.path().join("user/act-3.toml")).unwrap(),
        custom.as_bytes()
    );
    assert_eq!(
        std::fs::read(temp.copies_file()).unwrap(),
        metadata.as_bytes()
    );
    assert!(
        !temp
            .0
            .path()
            .join("user/backup/act-3.toml.20261117101500")
            .exists()
    );
}

#[test]
fn reset_move_failure_preserves_metadata() {
    let temp = Temp::new("reset-move-error");
    temp.put("pack/guide/act-3.toml", "abc");
    temp.copy(3).unwrap();
    let before = std::fs::read(temp.copies_file()).unwrap();
    temp.put("user/backup", "폴더 아님");
    assert!(temp.reset(3).is_err());
    assert!(temp.0.path().join("user/act-3.toml").is_file());
    assert_eq!(std::fs::read(temp.copies_file()).unwrap(), before);
}

#[test]
fn keep_copy_preserves_newer_metadata() {
    let temp = Temp::new("keep-newer");
    temp.put("pack/guide/act-3.toml", "abc");
    temp.put("guide_copies.json", r#"{"format_version":999,"files":{}}"#);
    let error = keep_copy(3, &temp.0.path().join("pack"), &temp.copies_file()).unwrap_err();
    assert!(error.contains("읽기 전용 상태 파일"), "{error}");
    assert_eq!(
        std::fs::read_to_string(temp.copies_file()).unwrap(),
        r#"{"format_version":999,"files":{}}"#
    );
}

#[test]
fn load_guide_rejects_errors() {
    let temp = Temp::new("load");
    let pack = DataPack::load(&fixture("datapack-mini"), Game::Poe1).unwrap();
    let path = temp.0.path().join("custom/act-1.toml");
    std::fs::copy(fixture("guide/unknown_id.toml"), &path).unwrap();
    assert!(
        load_guide(&temp.dirs(true), &pack)
            .unwrap_err()
            .iter()
            .any(|d| d.kind == DiagnosticKind::UnknownId)
    );
    std::fs::copy(fixture("guide/valid/act-1.toml"), &path).unwrap();
    let (guide, diagnostics) = load_guide(&temp.dirs(true), &pack).unwrap();
    assert_eq!(guide.files.len(), 1);
    assert!(diagnostics.iter().all(|d| d.severity == Severity::Warning));
    std::fs::remove_file(&path).unwrap();
    assert!(
        load_guide(&temp.dirs(true), &pack)
            .unwrap_err()
            .iter()
            .any(|d| d.kind == DiagnosticKind::Parse)
    );
}

#[test]
fn user_guide_with_nine_lines_still_loads() {
    let temp = Temp::new("long-page");
    let pack = DataPack::load(&fixture("datapack-mini"), Game::Poe1).unwrap();
    let text = r#"
[meta]
format_version = 3
act = 1
datapack_min = "3.29"

[[section]]
id = "start"

[[section.page]]
area = "1_1_1"

[[section.page.step]]
id = "long-page"
text = "첫 단계"
sub = ["a", "b", "c", "d", "e", "f", "g", "h"]
"#;
    temp.put("user/act-1.toml", text);
    temp.put("custom/act-1.toml", text);

    for custom in [false, true] {
        let (guide, diagnostics) = load_guide(&temp.dirs(custom), &pack).unwrap();
        assert_eq!(guide.files[0].sections[0].pages[0].steps[0].sub.len(), 8);
        assert!(
            diagnostics
                .iter()
                .any(|d| d.kind == DiagnosticKind::PageTooLong)
        );
        assert!(diagnostics.iter().all(|d| d.severity == Severity::Warning));
    }
}

#[test]
fn load_guide_collects_parse_and_check_diagnostics() {
    let temp = Temp::new("all-diagnostics");
    temp.put("custom/act-1.toml", "not valid TOML");
    std::fs::copy(
        fixture("guide/unknown_id.toml"),
        temp.0.path().join("custom/act-2.toml"),
    )
    .unwrap();
    let pack = DataPack::load(&fixture("datapack-mini"), Game::Poe1).unwrap();
    let diagnostics = load_guide(&temp.dirs(true), &pack).unwrap_err();
    assert!(diagnostics.iter().any(|d| d.kind == DiagnosticKind::Parse));
    assert!(
        diagnostics
            .iter()
            .any(|d| d.kind == DiagnosticKind::UnknownId)
    );
}

#[test]
fn empty_resolution_is_an_error() {
    let temp = Temp::new("empty");
    let pack = DataPack::load(&fixture("datapack-mini"), Game::Poe1).unwrap();
    let dir = temp.0.path().join("private-user-dir-xyz");
    fs::create_dir(&dir).unwrap();
    let dirs = SourceDirs {
        guide_dir: Some(&dir),
        ..temp.dirs(true)
    };
    let diagnostics = load_guide(&dirs, &pack).unwrap_err();
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(diagnostics[0].severity, Severity::Error);
    assert_eq!(diagnostics[0].kind, DiagnosticKind::Parse);
    assert!(diagnostics[0].file.as_os_str().is_empty());
    assert_eq!(diagnostics[0].message, "가이드 파일이 없습니다");
}

#[test]
fn unreadable_guide_error_message_uses_no_path_or_io_error() {
    let temp = Temp::new("unreadable");
    let dir = temp.0.path().join("private-user-dir-xyz");
    let file = dir.join("act-1.toml");
    fs::create_dir_all(&file).unwrap();
    let io_error = fs::read_to_string(&file).unwrap_err().to_string();
    let diagnostics = exile_core::guide::read_guide_files(&[file]).unwrap_err();
    assert_eq!(diagnostics.len(), 1);
    let message = &diagnostics[0].message;
    assert_eq!(message, "가이드 파일을 읽을 수 없습니다");
    assert!(!message.contains("private-user-dir-xyz"));
    assert!(!message.contains(io_error.as_str()));
}

#[test]
fn poe2_without_guide_files_is_not_an_error() {
    let temp = Temp::new("poe2-empty");
    let mut pack = DataPack::load(&fixture("datapack-mini"), Game::Poe1).unwrap();
    pack.meta.game = Game::Poe2;
    std::fs::remove_dir(temp.3.join("guide")).unwrap();
    let (guide, diagnostics) = load_guide(&temp.dirs(false), &pack).unwrap();
    assert!(guide.files.is_empty());
    assert!(diagnostics.is_empty());
}

mod transfer {
    use super::*;
    use exile_core::guide::transfer::{
        ExportError, ImportError, SEPARATOR, export_text, import_text,
    };

    const STAMP: &str = "20261218090000";

    fn pack() -> DataPack {
        DataPack::load(&fixture("datapack-mini"), Game::Poe1).unwrap()
    }

    fn valid(act: u8) -> String {
        fs::read_to_string(fixture(&format!("guide/valid/act-{act}.toml"))).unwrap()
    }

    fn parse_ok(text: &str) -> bool {
        exile_core::guide::parse_file(Path::new("act.toml"), text).is_ok()
    }

    fn bundle(files: &[(u8, &str)]) -> String {
        files
            .iter()
            .map(|(act, body)| {
                let lines = body.split_inclusive('\n').count();
                format!("{SEPARATOR}act-{act}.toml lines={lines} ====\n{body}")
            })
            .collect()
    }

    fn import(temp: &Temp, custom: bool, text: &str) -> Result<Vec<u8>, ImportError> {
        import_text(
            text,
            &temp.dirs(custom),
            &pack(),
            &temp.copies_file(),
            STAMP,
        )
    }

    #[cfg(windows)]
    #[test]
    fn mixed_case_user_copy_wins_on_load_and_export() {
        let temp = Temp::new("mixed-case");
        let dirs = temp.dirs(false);
        temp.put("user/ACT-01.TOML", "");
        temp.put("user/ACT-0.TOML", "");
        assert!(resolve_all(&dirs).unwrap().is_empty());

        let original = valid(1);
        let edited = original.replace("head for the exit", "출구로 이동");
        temp.put("pack/guide/act-1.toml", &original);
        temp.put("user/aCt-1.ToMl", &edited);
        let files = resolve_all(&dirs).unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].origin, Origin::UserCopy);
        assert_eq!(files[0].path, dirs.user_dir.join("aCt-1.ToMl"));

        let (guide, _) = load_guide(&dirs, &pack()).unwrap();
        let step = &guide.files[0].sections[0].pages[0].steps[0];
        assert!(step.text.contains("출구로 이동"));
        assert!(export_text(&dirs).unwrap().contains("출구로 이동"));
    }

    #[test]
    fn import_locks_before_checking_existing_act_conflicts() {
        let temp = Temp::new("import-lock");
        temp.put("user/act-1.toml", &valid(2));
        let lock = temp.copies_file().with_added_extension("lock");
        fs::create_dir(&lock).unwrap();
        let result = import(&temp, false, &valid(1));
        assert!(matches!(result, Err(ImportError::Io(_))), "{result:?}");

        fs::remove_dir(lock).unwrap();
        assert!(matches!(
            import(&temp, false, &valid(1)),
            Err(ImportError::FileConflict(_))
        ));
        assert!(!temp.2.join("backup").exists());
    }

    #[test]
    fn load_distinguishes_missing_and_unreadable_user_directories() {
        let temp = Temp::new("load-overrides");
        temp.put("pack/guide/act-1.toml", &valid(1));
        let overrides = temp.0.path().join("overrides");
        let dirs = SourceDirs {
            user_dir: &overrides,
            ..temp.dirs(false)
        };
        assert_eq!(load_guide(&dirs, &pack()).unwrap().0.files.len(), 1);

        temp.put("overrides", "");
        let errors = load_guide(&dirs, &pack()).unwrap_err();
        assert_eq!(errors[0].kind, DiagnosticKind::ReadBlocked);
        assert_eq!(errors[0].file, overrides);
        let reason = fs::read_dir(&overrides).unwrap_err().to_string();
        assert!(errors[0].message.contains(&reason), "{errors:?}");
    }

    #[test]
    fn import_refuses_to_write_when_the_pack_directory_cannot_be_read() {
        let temp = Temp::new("import-unreadable-pack");
        fs::remove_dir(temp.3.join("guide")).unwrap();
        temp.put("pack/guide", "");
        let error = import(&temp, false, &valid(1)).unwrap_err();
        assert!(matches!(error, ImportError::Io(_)), "{error:?}");
        let reason = fs::read_dir(temp.3.join("guide")).unwrap_err().to_string();
        assert!(error.to_string().contains(&reason), "{error}");
        assert!(!temp.2.join("act-1.toml").exists());
        assert!(!temp.copies_file().exists());
    }

    #[test]
    fn export_never_substitutes_pack_text_for_an_unreadable_user_directory() {
        let temp = Temp::new("export-overrides");
        temp.put("pack/guide/act-1.toml", &valid(1));
        let overrides = temp.0.path().join("overrides");
        let mut dirs = temp.dirs(false);
        dirs.user_dir = &overrides;
        assert!(export_text(&dirs).unwrap().contains(valid(1).trim()));

        temp.put("overrides", "");
        assert!(matches!(export_text(&dirs), Err(ExportError::Read(_))));

        temp.put("user/act-1.toml", &format!("# 수정본\n{}", valid(1)));
        assert!(export_text(&temp.dirs(false)).unwrap().contains("# 수정본"));
    }

    #[test]
    fn export_then_import_round_trips_every_act() {
        let from = Temp::new("export");
        from.put("pack/guide/act-1.toml", &valid(1));
        from.put("user/act-2.toml", &valid(2));
        let text = export_text(&from.dirs(false)).unwrap();
        assert_eq!(text.matches("[meta]").count(), 2);

        let to = Temp::new("import");
        assert_eq!(import(&to, false, &text).unwrap(), [1, 2]);
        for act in [1, 2] {
            let written = fs::read_to_string(to.2.join(format!("act-{act}.toml"))).unwrap();
            assert_eq!(written.trim_end(), valid(act).trim_end());
        }
        assert_eq!(
            export_text(&to.dirs(false)).unwrap(),
            text,
            "imported files export the same text"
        );
    }

    #[test]
    fn single_act_file_overwrites_copy_with_backup_and_leaves_pack_tracking() {
        let temp = Temp::new("overwrite");
        temp.put("pack/guide/act-1.toml", &valid(1));
        temp.put("pack/guide/act-2.toml", &valid(2));
        temp.copy(1).unwrap();
        temp.copy(2).unwrap();
        let edited = valid(1).replacen("[meta]", "# 수정본\n[meta]", 1);
        assert_eq!(import(&temp, false, &edited).unwrap(), [1]);

        assert_eq!(
            fs::read_to_string(temp.2.join("act-1.toml")).unwrap(),
            edited
        );
        assert_eq!(
            fs::read_to_string(temp.2.join(format!("backup/act-1.toml.{STAMP}"))).unwrap(),
            valid(1)
        );
        let copies = temp.copies();
        assert!(!copies.files.contains_key("act-1.toml"));
        assert!(
            copies.files.contains_key("act-2.toml"),
            "other acts stay tracked"
        );
    }

    #[test]
    fn reset_and_import_preserve_the_same_existing_backup() {
        let temp = Temp::new("backup-collision");
        let original = valid(1);
        let edited = format!("# 수정본\n{original}");
        temp.put("user/act-1.toml", &original);
        import(&temp, false, &edited).unwrap();

        let reset = reset_act(1, &temp.2, &temp.copies_file(), STAMP).unwrap_err();
        let retry = import(&temp, false, &original).unwrap_err();
        let backup = temp.2.join("backup").join(format!("act-1.toml.{STAMP}"));
        assert_eq!(
            reset,
            format!("백업 파일이 이미 있습니다: {}", backup.display())
        );
        assert!(matches!(retry, ImportError::Io(message) if message == reset));
        assert_eq!(fs::read_to_string(backup).unwrap(), original);
        assert_eq!(
            fs::read_to_string(temp.2.join("act-1.toml")).unwrap(),
            edited
        );
    }

    #[test]
    fn writes_into_guide_dir_when_set() {
        let temp = Temp::new("custom-import");
        assert_eq!(import(&temp, true, &valid(1)).unwrap(), [1]);
        assert!(temp.1.join("act-1.toml").is_file());
        assert!(!temp.2.join("act-1.toml").exists());
    }

    #[test]
    fn rejects_bad_text_without_writing() {
        let temp = Temp::new("reject");
        temp.put("user/act-1.toml", &valid(1));
        let unknown = fs::read_to_string(fixture("guide/unknown_id.toml")).unwrap();
        let broken = valid(2).replacen("act = 2", "act = 2\n[[[", 1);
        let cases = [
            ("", "empty"),
            ("아무 글", "not a guide"),
            (unknown.as_str(), "unknown id"),
            (broken.as_str(), "syntax"),
        ];
        for (text, why) in cases {
            assert!(import(&temp, false, text).is_err(), "{why}");
        }
        assert!(matches!(
            import(&temp, false, &bundle(&[(2, &valid(2)), (2, &valid(2))])),
            Err(ImportError::DuplicateAct(2))
        ));
        let Err(ImportError::Diagnostics(diagnostics)) = import(&temp, false, &broken) else {
            panic!("syntax error is a diagnostic");
        };
        assert!(diagnostics[0].file.ends_with("act-2.toml"));
        assert_eq!(
            fs::read_to_string(temp.2.join("act-1.toml")).unwrap(),
            valid(1)
        );
        assert!(!temp.2.join("act-2.toml").exists());
        assert!(!temp.2.join("backup").exists());
    }

    #[test]
    fn act_comes_from_parsed_meta_and_meta_lines_inside_strings_do_not_split() {
        let temp = Temp::new("meta-comment");
        let commented = valid(1).replacen("[meta]", "[meta] # 1막 안내", 1);
        assert_eq!(import(&temp, false, &commented).unwrap(), [1]);
        assert_eq!(
            fs::read_to_string(temp.2.join("act-1.toml")).unwrap(),
            commented
        );

        let with_meta_line = valid(1).replacen(
            r#"sub = ["Take the broken bridge if it is open.", "Skip the side cave."]"#,
            &format!("sub = [\"\"\"\n[meta]\n{SEPARATOR}act-9.toml ====\n\"\"\"]"),
            1,
        );
        assert_ne!(with_meta_line, valid(1));
        let text = bundle(&[(1, &with_meta_line), (2, &valid(2))]);
        let to = Temp::new("meta-in-string");
        assert_eq!(import(&to, false, &text).unwrap(), [1, 2]);
        assert_eq!(
            fs::read_to_string(to.2.join("act-1.toml")).unwrap(),
            with_meta_line
        );
        assert_eq!(
            import(
                &Temp::new("reimport"),
                false,
                &export_text(&to.dirs(false)).unwrap()
            )
            .unwrap(),
            [1, 2]
        );

        let from = Temp::new("commented-export");
        from.put("user/act-1.toml", &valid(1));
        from.put(
            "user/act-2.toml",
            &valid(2).replacen("[meta]", "[meta] # 안내", 1),
        );
        let exported = export_text(&from.dirs(false)).unwrap();
        assert_eq!(
            import(&Temp::new("commented-import"), false, &exported).unwrap(),
            [1, 2],
            "a commented header in a later act still round-trips"
        );
    }

    #[test]
    fn separator_like_comments_inside_an_act_stay_in_that_act() {
        let marker = |line: &str| {
            valid(1).replacen(
                "id = \"coast-to-prison\"",
                &format!("id = \"coast-to-prison\"\n{line}"),
                1,
            )
        };
        // 2막: 마을 구간을 [meta]보다 앞에 두고 그 사이에 구분 줄과 같은 주석을 둔다.
        let town_first = {
            let act2 = valid(2);
            let section = act2.find("[[section]]").unwrap();
            format!(
                "{}{SEPARATOR}act-2.toml lines=1 ====\n{}",
                &act2[section..],
                &act2[..section]
            )
        };
        assert!(parse_ok(&town_first), "the reordered act 2 is a valid file");
        let cases = [
            (marker(&format!("{SEPARATOR}정리")), valid(2)),
            (
                marker(&format!("{SEPARATOR}act-2.toml lines=3 ====")),
                valid(2),
            ),
            (
                marker(&format!("{SEPARATOR}act-1.toml lines=1 ====")),
                valid(2),
            ),
            (valid(1), town_first),
        ];
        for (act1, act2) in cases {
            let from = Temp::new("separator-comment");
            from.put("user/act-1.toml", &act1);
            from.put("user/act-2.toml", &act2);
            let to = Temp::new("separator-comment-import");
            let text = export_text(&from.dirs(false)).unwrap();
            assert_eq!(import(&to, false, &text).unwrap(), [1, 2], "{text}");
            for (act, body) in [(1, &act1), (2, &act2)] {
                let written = fs::read_to_string(to.2.join(format!("act-{act}.toml"))).unwrap();
                assert_eq!(written.trim_end(), body.trim_end());
            }
        }
    }

    #[test]
    fn mismatched_separator_act_is_rejected() {
        let temp = Temp::new("separator-mismatch");
        for text in [
            bundle(&[(3, &valid(1))]),
            format!("{SEPARATOR}act-1.toml lines=2 ====\n{}", valid(1)),
        ] {
            assert!(matches!(
                import(&temp, false, &text),
                Err(ImportError::Separators)
            ));
        }
        assert!(!temp.2.join("act-1.toml").exists());
    }

    #[test]
    fn failed_write_restores_the_acts_already_written() {
        let temp = Temp::new("rollback");
        temp.put("pack/guide/act-1.toml", &valid(1));
        temp.copy(1).unwrap();
        fs::create_dir(temp.2.join("act-2.toml")).unwrap();
        let edited = valid(1).replacen("[meta]", "# 수정본\n[meta]", 1);
        let text = bundle(&[(1, &edited), (2, &valid(2))]);
        let Err(ImportError::Io(error)) = import(&temp, false, &text) else {
            panic!("writing over a folder fails");
        };
        assert!(
            error.ends_with("가이드 파일은 바뀌지 않았습니다"),
            "{error}"
        );
        assert_eq!(
            fs::read_to_string(temp.2.join("act-1.toml")).unwrap(),
            valid(1)
        );
        assert!(temp.copies().files.contains_key("act-1.toml"));

        let fresh = Temp::new("rollback-new");
        fs::create_dir(fresh.2.join("act-2.toml")).unwrap();
        assert!(import(&fresh, false, &text).is_err());
        assert!(!fresh.2.join("act-1.toml").exists(), "new acts are removed");
    }

    #[test]
    fn export_rejects_duplicate_meta_acts() {
        let from = Temp::new("duplicate-export");
        from.put("user/act-1.toml", &valid(1));
        from.put("user/act-99.toml", &valid(1));
        let error = export_text(&from.dirs(false)).unwrap_err();
        assert_eq!(error.to_string(), "1막이 두 번 들어 있습니다");
    }

    #[test]
    fn export_titles_each_act_by_its_meta_act() {
        let from = Temp::new("renamed-export");
        from.put("user/act-3.toml", &valid(2));
        let text = export_text(&from.dirs(false)).unwrap();
        assert!(
            text.starts_with(&format!("{SEPARATOR}act-2.toml lines=")),
            "{text}"
        );
        let to = Temp::new("renamed-import");
        assert_eq!(import(&to, false, &text).unwrap(), [2]);

        from.put("user/act-4.toml", "[[[");
        assert!(
            export_text(&from.dirs(false))
                .unwrap_err()
                .to_string()
                .starts_with("act-4.toml: ")
        );
    }

    #[test]
    fn reimporting_an_export_replaces_acts_in_their_renamed_files() {
        let temp = Temp::new("renamed-reimport");
        temp.put("user/act-1.toml", &valid(1));
        temp.put("user/act-3.toml", &valid(2));
        let text = export_text(&temp.dirs(false)).unwrap();
        assert_eq!(import(&temp, false, &text).unwrap(), [1, 2]);
        assert!(!temp.2.join("act-2.toml").exists());
        assert_eq!(
            fs::read_to_string(temp.2.join(format!("backup/act-3.toml.{STAMP}"))).unwrap(),
            valid(2)
        );
        assert!(load_guide(&temp.dirs(false), &pack()).is_ok());
    }

    #[test]
    fn two_acts_bound_for_one_file_are_refused_without_writing() {
        let temp = Temp::new("file-conflict");
        temp.put("user/act-2.toml", &valid(1));
        let text = bundle(&[(1, &valid(1)), (2, &valid(2))]);
        assert!(matches!(
            import(&temp, false, &text),
            Err(ImportError::FileConflict(name)) if name == "act-2.toml"
        ));
        assert_eq!(
            fs::read_to_string(temp.2.join("act-2.toml")).unwrap(),
            valid(1)
        );
        assert!(!temp.2.join("act-1.toml").exists());
    }

    #[test]
    fn a_default_name_holding_another_act_is_refused_without_writing() {
        let temp = Temp::new("default-name-conflict");
        let act3 = valid(1).replacen("act = 1", "act = 3", 1);
        temp.put("user/act-1.toml", &act3);
        temp.put("user/act-4.toml", &valid(2));
        let text = bundle(&[(1, &valid(1)), (2, &valid(2))]);
        assert!(matches!(
            import(&temp, false, &text),
            Err(ImportError::FileConflict(name)) if name == "act-1.toml"
        ));
        assert_eq!(fs::read_to_string(temp.2.join("act-1.toml")).unwrap(), act3);
        assert!(!temp.2.join("backup").exists());
    }

    #[test]
    fn act_zero_is_refused_by_load_export_and_import_alike() {
        let zero = valid(1).replacen("act = 1", "act = 0", 1);
        let temp = Temp::new("act-zero");
        temp.put("user/act-1.toml", &zero);
        assert!(load_guide(&temp.dirs(false), &pack()).is_err());
        assert!(
            export_text(&temp.dirs(false))
                .unwrap_err()
                .to_string()
                .starts_with("act-1.toml: ")
        );
        let Err(ImportError::Diagnostics(diagnostics)) =
            import(&Temp::new("act-zero-import"), false, &zero)
        else {
            panic!("act 0 is a guide diagnostic");
        };
        assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
        assert_eq!(diagnostics[0].line, 3);
    }

    #[test]
    fn export_read_failure_hides_decoder_details() {
        let temp = Temp::new("export-encoding");
        temp.put("user/act-1.toml", "");
        std::fs::write(temp.dirs(false).user_dir.join("act-1.toml"), [0xff]).unwrap();
        let message = export_text(&temp.dirs(false)).unwrap_err().to_string();
        assert_eq!(
            message,
            "가이드를 내보내지 못했습니다. 가이드 파일을 확인하세요"
        );
    }

    #[test]
    fn export_needs_a_guide_file() {
        assert_eq!(
            export_text(&Temp::new("export-empty").dirs(false))
                .unwrap_err()
                .to_string(),
            "내보낼 가이드 파일이 없습니다"
        );
    }
}
