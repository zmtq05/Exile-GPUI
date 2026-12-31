use std::{
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use exile_app::cli::{CliEnv, run};
use exile_core::game::Game;
use exile_core::state::{GuideCopies, load_or_default};

struct Fixture {
    _temp: tempfile::TempDir,
    env: CliEnv,
}

impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let pack_dir = root.join("datapack");
        fs::create_dir_all(pack_dir.join("game")).unwrap();
        fs::create_dir_all(pack_dir.join("guide")).unwrap();
        let mini =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures/datapack-mini");
        for name in [
            "meta.json",
            "game/names.json",
            "game/gems.json",
            "game/quest_rewards.json",
            "game/regex_ko.json",
        ] {
            fs::copy(mini.join(name), pack_dir.join(name)).unwrap();
        }
        for act in 1..=10 {
            fs::write(
                pack_dir.join(format!("guide/act-{act}.toml")),
                format!("act = {act}\n"),
            )
            .unwrap();
        }
        let env = CliEnv {
            home: root.to_owned(),
            game: Game::Poe1,
            user_guide: root.join("guide"),
            guide_copies_file: root.join("state/guide_copies.json"),
            pack_dir,
            override_pack_dir: None,
            guide_dir_set: false,
        };
        Self { _temp: temp, env }
    }

    fn run(&self, args: &[&str]) -> (i32, String) {
        let mut out = Vec::new();
        let args = std::iter::once("exile-gpui")
            .chain(args.iter().copied())
            .map(OsString::from)
            .collect();
        let code = run(args, &self.env, "20261117010203", &mut out);
        (code, String::from_utf8(out).unwrap())
    }

    fn copies(&self) -> GuideCopies {
        let loaded = load_or_default(&self.env.guide_copies_file);
        assert!(loaded.writable);
        assert!(loaded.notices.is_empty());
        loaded.value
    }
}

#[test]
fn diag_reads_displaced_settings_without_restoring_them() {
    let home = tempfile::tempdir().unwrap();
    let backup = home.path().join("settings.toml.saving-backup");
    let settings = "[paths]\ngame_dir = 'D:/PrivateGame'\n";
    fs::write(&backup, settings).unwrap();
    let logs = home.path().join("logs");
    fs::create_dir(&logs).unwrap();
    fs::write(logs.join("exile-gpui.log"), "D:/PrivateGame/log").unwrap();
    let report = home.path().join("report.txt");
    let status = Command::new(env!("CARGO_BIN_EXE_exile-gpui"))
        .args(["diag", "--output"])
        .arg(&report)
        .env("EXILE_GPUI_HOME", home.path())
        .env("USERNAME", "TestPlayer")
        .env("USERPROFILE", home.path().join("TestPlayer"))
        .status()
        .unwrap();
    assert!(status.success());
    assert!(!home.path().join("settings.toml").exists());
    assert_eq!(fs::read_to_string(backup).unwrap(), settings);
    let report = fs::read_to_string(report).unwrap();
    assert!(report.contains("<GAME_DIR>/log"));
}

#[test]
fn diag_ignores_a_corrupt_pack_and_missing_logs() {
    let fixture = Fixture::new();
    fs::write(fixture.env.pack_dir.join("meta.json"), "{").unwrap();
    let (code, report) = fixture.run(&["diag"]);
    assert_eq!(code, 0);
    assert!(report.contains("[exile-gpui.log (tail)]\n(missing)"));
}

#[test]
fn diag_exports_without_a_pack_to_stdout_and_file() {
    let mut fixture = Fixture::new();
    fixture.env.pack_dir = fixture.env.home.join("missing");
    let logs = fixture.env.home.join("logs");
    fs::create_dir_all(&logs).unwrap();
    fs::write(
        logs.join("exile-gpui.log"),
        format!(
            "old\n{}C:/Users/FakeUser/test POESESSID=private\n",
            "ok\n".repeat(299)
        ),
    )
    .unwrap();
    let (code, report) = fixture.run(&["diag"]);
    assert_eq!(code, 0);
    assert!(report.starts_with("[Exile-GPUI Diagnostics]"));
    assert!(!report.contains("old\n"));
    assert_eq!(report.matches("ok\n").count(), 299);
    assert!(report.contains("<USER_DIR>/test POESESSID=<REDACTED>"));

    let path = fixture.env.home.join("exports/report.txt");
    let (code, confirmation) =
        fixture.run(&["diag", "--output", path.to_str().unwrap(), "--lines", "50"]);
    assert_eq!(code, 0);
    assert!(confirmation.contains(path.to_str().unwrap()));
    let report = fs::read_to_string(path).unwrap();
    assert_eq!(report.matches("ok\n").count(), 49);
    assert!(!report.contains("FakeUser"));
    assert!(!report.contains("private"));
}

#[test]
fn help_and_unknown_subcommand_leave_legacy_home_untouched() {
    for (arg, expected_code) in [("--help", 0), ("unknown-subcommand", 2)] {
        let home = tempfile::tempdir().unwrap();
        let slot = home.path().join("state/slots/1.json");
        let contents = "{\"legacy\":true}\n";
        fs::create_dir_all(slot.parent().unwrap()).unwrap();
        fs::write(&slot, contents).unwrap();

        let output = Command::new(env!("CARGO_BIN_EXE_exile-gpui"))
            .arg(arg)
            .env("EXILE_GPUI_HOME", home.path())
            .output()
            .unwrap();

        assert_eq!(
            output.status.code(),
            Some(expected_code),
            "{arg}: {output:?}"
        );
        assert_eq!(fs::read_to_string(&slot).unwrap(), contents, "{arg}");
        assert!(!home.path().join("settings.toml").exists(), "{arg}");
        assert!(!home.path().join("poe1").exists(), "{arg}");
    }
}

#[cfg(windows)]
#[test]
fn copy_and_reset_refuse_managed_guide_destinations() {
    for action in ["copy", "reset"] {
        let mut f = Fixture::new();
        let guide = f._temp.path().join("poe1/guide");
        f.env.user_guide = guide.clone();
        let target = f.env.pack_dir.join("custom");
        fs::create_dir(&target).unwrap();
        let link = if action == "reset" {
            fs::create_dir_all(&guide).unwrap();
            fs::write(guide.join("act-1.toml"), "mine").unwrap();
            guide.join("backup")
        } else {
            fs::create_dir(guide.parent().unwrap()).unwrap();
            guide.clone()
        };
        let with_backslashes = |path: &PathBuf| path.components().collect::<PathBuf>();
        assert!(
            Command::new("cmd.exe")
                .args(["/D", "/C", "mklink", "/J"])
                .args([&link, &target].map(with_backslashes))
                .status()
                .unwrap()
                .success()
        );
        let (code, output) = f.run(&["guide", action, "1"]);
        assert_eq!(code, 1, "{output}");
        assert!(fs::read_dir(&target).unwrap().next().is_none());
        if action == "reset" {
            assert_eq!(fs::read(guide.join("act-1.toml")).unwrap(), b"mine");
        }
    }
}

#[test]
fn copy_one_act_then_reset() {
    let f = Fixture::new();
    assert_eq!(
        f.run(&["guide", "copy", "1"]),
        (0, "복사: act-1.toml\n".into())
    );
    assert_eq!(
        fs::read_to_string(f.env.user_guide.join("act-1.toml")).unwrap(),
        "act = 1\n"
    );
    assert_eq!(f.copies().files["act-1.toml"].pack_patch, "3.29.3.4");
    assert_eq!(
        f.run(&["guide", "reset", "1"]),
        (0, "백업으로 옮김: act-1.toml\n".into())
    );
    assert!(!f.env.user_guide.join("act-1.toml").exists());
    assert_eq!(
        fs::read_to_string(f.env.user_guide.join("backup/act-1.toml.20261117010203")).unwrap(),
        "act = 1\n"
    );
    assert!(f.copies().files.is_empty());
}

#[test]
fn guide_copy_uses_the_default_pack_when_the_override_is_for_another_game() {
    let mut f = Fixture::new();
    let override_dir = f._temp.path().join("override");
    fs::create_dir(&override_dir).unwrap();
    let meta = fs::read_to_string(f.env.pack_dir.join("meta.json")).unwrap();
    fs::write(
        override_dir.join("meta.json"),
        format!("{{\"game\":\"poe2\",{}", meta.strip_prefix('{').unwrap()),
    )
    .unwrap();
    f.env.override_pack_dir = Some(override_dir);

    assert_eq!(
        f.run(&["guide", "copy", "1"]),
        (0, "복사: act-1.toml\n".into())
    );
    assert_eq!(
        fs::read_to_string(f.env.user_guide.join("act-1.toml")).unwrap(),
        "act = 1\n"
    );
}

#[test]
fn copy_all_reports_each_act() {
    let f = Fixture::new();
    let (code, out) = f.run(&["guide", "copy", "all"]);
    assert_eq!(code, 0);
    assert_eq!(
        out,
        "복사: act-1.toml\n복사: act-2.toml\n복사: act-3.toml\n복사: act-4.toml\n복사: act-5.toml\n복사: act-6.toml\n복사: act-7.toml\n복사: act-8.toml\n복사: act-9.toml\n복사: act-10.toml\n"
    );
    assert_eq!(f.copies().files.len(), 10);
    for act in 1..=10 {
        assert!(f.env.user_guide.join(format!("act-{act}.toml")).is_file());
    }
}

#[test]
fn copy_all_distinguishes_an_empty_guide_directory_from_an_enumeration_error() {
    let mut f = Fixture::new();
    let meta = f.env.pack_dir.join("meta.json");
    let text = fs::read_to_string(&meta).unwrap();
    fs::write(
        meta,
        format!("{{\"game\":\"poe2\",{}", text.strip_prefix('{').unwrap()),
    )
    .unwrap();
    f.env.game = Game::Poe2;
    let guide_dir = f.env.pack_dir.join("guide");
    fs::remove_dir_all(&guide_dir).unwrap();
    fs::create_dir(&guide_dir).unwrap();
    assert_eq!(
        f.run(&["guide", "copy", "all"]),
        (0, "가이드 파일이 없습니다\n".into())
    );

    fs::remove_dir(&guide_dir).unwrap();
    fs::write(&guide_dir, b"regular file").unwrap();
    assert_eq!(
        f.run(&["guide", "copy", "all"]),
        (1, "가이드 폴더를 열거하지 못했습니다\n".into())
    );
}

#[cfg(windows)]
#[test]
fn copy_all_reports_metadata_failure_for_a_matching_act_entry() {
    let f = Fixture::new();
    let guide = f.env.pack_dir.join("guide");
    let act = guide.join("act-1.toml");
    let target = guide.join("junction-target");
    fs::remove_file(&act).unwrap();
    fs::create_dir(&target).unwrap();
    let output = Command::new("cmd.exe")
        .args(["/D", "/C", "mklink", "/J", "act-1.toml", "junction-target"])
        .current_dir(&guide)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "mklink failed: {:?}",
        output.status
    );
    fs::remove_dir(&target).unwrap();
    assert!(
        fs::read_dir(&guide)
            .unwrap()
            .any(|entry| entry.unwrap().path() == act)
    );
    assert_eq!(
        fs::metadata(&act).unwrap_err().kind(),
        std::io::ErrorKind::NotFound
    );

    assert_eq!(
        f.run(&["guide", "copy", "all"]),
        (1, "가이드 폴더를 열거하지 못했습니다\n".into())
    );
    assert!(!f.env.user_guide.exists());
    fs::remove_dir(&act).unwrap();
}

#[test]
fn copy_all_and_reset_discover_additional_acts() {
    let f = Fixture::new();
    fs::write(f.env.pack_dir.join("guide/act-12.toml"), "act = 12\n").unwrap();
    let (code, out) = f.run(&["guide", "copy", "all"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.ends_with("복사: act-10.toml\n복사: act-12.toml\n"));
    fs::remove_file(f.env.pack_dir.join("guide/act-12.toml")).unwrap();
    let (code, out) = f.run(&["guide", "reset", "12"]);
    assert_eq!(code, 0, "{out}");
    assert_eq!(out, "백업으로 옮김: act-12.toml\n");
}

#[test]
fn copy_existing_returns_1_and_keeps_file() {
    let f = Fixture::new();
    assert_eq!(f.run(&["guide", "copy", "1"]).0, 0);
    let target = f.env.user_guide.join("act-1.toml");
    fs::write(&target, "사용자 수정").unwrap();
    assert_eq!(
        f.run(&["guide", "copy", "all"]),
        (
            1,
            format!(
                "이미 사본이 있습니다: {}\n복사: act-2.toml\n복사: act-3.toml\n복사: act-4.toml\n복사: act-5.toml\n복사: act-6.toml\n복사: act-7.toml\n복사: act-8.toml\n복사: act-9.toml\n복사: act-10.toml\n",
                target.display()
            )
        )
    );
    assert_eq!(fs::read_to_string(target).unwrap(), "사용자 수정");
}

#[test]
fn reset_without_copy_says_none() {
    let f = Fixture::new();
    assert_eq!(
        f.run(&["guide", "reset", "2"]),
        (0, "사본이 없습니다: 2막\n".into())
    );
}

#[test]
fn reset_all_reports_each_act_and_preserves_backup_collision() {
    let f = Fixture::new();
    assert_eq!(f.run(&["guide", "copy", "1"]).0, 0);
    let (code, out) = f.run(&["guide", "reset", "all"]);
    assert_eq!(code, 0);
    assert_eq!(
        out,
        "백업으로 옮김: act-1.toml\n사본이 없습니다: 2막\n사본이 없습니다: 3막\n사본이 없습니다: 4막\n사본이 없습니다: 5막\n사본이 없습니다: 6막\n사본이 없습니다: 7막\n사본이 없습니다: 8막\n사본이 없습니다: 9막\n사본이 없습니다: 10막\n"
    );
    assert_eq!(f.run(&["guide", "copy", "1"]).0, 0);
    let (code, out) = f.run(&["guide", "reset", "1"]);
    assert_eq!(code, 1);
    assert!(out.contains("백업 파일이 이미 있습니다"), "{out}");
    assert!(f.env.user_guide.join("act-1.toml").is_file());
}

#[test]
fn act_out_of_range_is_usage_error() {
    let f = Fixture::new();
    for command in ["copy", "reset"] {
        for act in ["11", "0", "x"] {
            let (code, out) = f.run(&["guide", command, act]);
            assert_eq!(code, 2, "{command} {act}: {out}");
            assert!(out.contains("error:") && out.contains(act), "{out}");
        }
    }
    assert!(!f.env.user_guide.exists());
}

#[test]
fn id_finds_korean_and_english_substring() {
    let f = Fixture::new();
    for query in ["황혼", "tWiLiGhT"] {
        assert_eq!(
            f.run(&["id", query]),
            (0, "area:1_1_1\t황혼의 해안\tThe Twilight Strand\n".into())
        );
    }
}

#[test]
fn id_searches_all_five_kinds_in_kind_and_id_order() {
    let f = Fixture::new();
    fs::write(f.env.pack_dir.join("game/names.json"), r#"{
        "WorldAreas":{"z":{"en":"Match Z","ko":"지역 나","act":1,"is_town":false},"a":{"en":"Match A","ko":"지역 가","act":1,"is_town":false}},
        "Quest":{"q":{"en":"Match Quest","ko":"퀘스트","act":1}},
        "NPCs":{"n":{"en":"Match NPC","ko":"인물"}},
        "BaseItemTypes":{"g":{"en":"Match Gem","ko":"젬"}},
        "MonsterVarieties":{"m":{"en":"Match Monster","ko":"몬스터"}},
        "ItemClasses":{},"Characters":{},"Ascendancy":{},"ClientStrings":{}
    }"#).unwrap();
    assert_eq!(f.run(&["id", "match"]), (0, "area:a\t지역 가\tMatch A\narea:z\t지역 나\tMatch Z\ngem:g\t젬\tMatch Gem\nmonster:m\t몬스터\tMatch Monster\nnpc:n\t인물\tMatch NPC\nquest:q\t퀘스트\tMatch Quest\n".into()));
}

#[test]
fn id_no_match_suggests_and_returns_1() {
    let f = Fixture::new();
    let (code, out) = f.run(&["id", "The Twilighx Strand"]);
    assert_eq!(code, 1);
    assert!(out.lines().count() <= 3);
    assert!(
        out.contains("area:1_1_1\t황혼의 해안\tThe Twilight Strand\n"),
        "{out}"
    );
}

#[test]
fn id_caps_at_20_lines() {
    let f = Fixture::new();
    let (code, out) = f.run(&["id", "The "]);
    assert_eq!(code, 0);
    let lines: Vec<_> = out.lines().collect();
    assert_eq!(lines.len(), 21);
    assert_eq!(lines[0], "area:1_1_1\t황혼의 해안\tThe Twilight Strand");
    assert_eq!(lines[19], "area:1_2_13\t공포의 잡목림\tThe Dread Thicket");
    assert_eq!(lines[20], "외 39개");
}

#[test]
fn guide_dir_set_adds_note() {
    let mut f = Fixture::new();
    f.env.guide_dir_set = true;
    assert_eq!(
        f.run(&["guide", "copy", "1"]),
        (
            0,
            "복사: act-1.toml\n사용자 가이드 폴더를 지정해 두어 기본 폴더의 사본은 읽지 않습니다\n"
                .into()
        )
    );
    assert_eq!(
        f.run(&["guide", "reset", "1"]),
        (
            0,
            "백업으로 옮김: act-1.toml\n사용자 가이드 폴더를 지정해 두어 기본 폴더의 사본은 읽지 않습니다\n"
                .into()
        )
    );
}

#[test]
fn help_and_usage_do_not_require_datapack() {
    let f = Fixture::new();
    fs::remove_file(f.env.pack_dir.join("meta.json")).unwrap();
    for args in [
        &["--help"][..],
        &["guide", "--help"],
        &["guide", "copy", "--help"],
    ] {
        let (code, out) = f.run(args);
        assert_eq!(code, 0);
        assert!(out.contains("Usage:"), "{out}");
    }
    assert_eq!(f.run(&["guide", "copy", "11"]).0, 2);
    for args in [
        &["id", "황혼"][..],
        &["guide", "copy", "1"],
        &["guide", "reset", "1"],
    ] {
        let (code, out) = f.run(args);
        assert_eq!(code, 1);
        assert!(out.contains("데이터 팩 파일이 없습니다"), "{out}");
    }
}

#[test]
fn single_act_commands_report_missing_datapack_when_pack_directory_is_absent() {
    let f = Fixture::new();
    fs::remove_dir_all(&f.env.pack_dir).unwrap();

    for command in ["copy", "reset"] {
        let (code, out) = f.run(&["guide", command, "1"]);
        assert_eq!(code, 1, "{command}: {out}");
        assert!(out.contains("데이터 팩 파일이 없습니다"), "{out}");
    }
}
