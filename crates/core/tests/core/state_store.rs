use std::{collections::BTreeMap, fs, path::PathBuf};

use exile_core::{
    guide::{Bandit, Conditions},
    ids::{AreaId, GemId, StepId},
    progress::StepPos,
    state::store::{ConditionalSave, recover_backup_if_missing, save_atomic_if_matches},
    state::{
        AppState, GemChoice, GuideCopies, GuideCopy, PobRaw, RectJson, SlotState, StoreError,
        load_or_default, save_atomic, save_atomic_bytes, slot_path, to_json_bytes, update_atomic,
    },
};

struct TestDir(tempfile::TempDir);

#[test]
fn slot_level_round_trips_with_format_two_and_is_omitted_when_unknown() {
    let default = SlotState::default();
    let legacy = serde_json::to_value(&default).unwrap();
    assert_eq!(legacy["format_version"], 2);
    assert!(legacy.get("last_level").is_none());
    assert!(legacy.get("last_league").is_none());
    assert_eq!(
        serde_json::from_value::<SlotState>(legacy).unwrap(),
        default
    );

    let slot = SlotState {
        last_level: Some(42),
        last_league: Some("3.27".into()),
        ..default
    };
    let saved = serde_json::to_value(&slot).unwrap();
    assert_eq!(saved["format_version"], 2);
    assert_eq!(saved["last_level"], 42);
    assert_eq!(saved["last_league"], "3.27");
    assert_eq!(serde_json::from_value::<SlotState>(saved).unwrap(), slot);
}

#[test]
fn split_map_mods_keep_only_legacy_critical_ratings_and_allow_reset() {
    use exile_core::{map_info::ModDanger, state::MapModPresets};
    let mut book: MapModPresets = serde_json::from_value(serde_json::json!({
        "format_version": 1, "active": "default",
        "presets": [
            {"id":"default", "name":"기본", "data":{
                "rare_monsters":"critical", "area_hazards":"critical"
            }},
            {"id":"other", "name":"기타", "data":{
                "rare_monsters":"safe", "area_hazards":"critical", "monster_grasping_vines":"info"
            }}
        ]
    }))
    .unwrap();
    for id in ["rare_volatile_cores", "monster_grasping_vines"] {
        assert_eq!(book.active().data.get(id), Some(&ModDanger::Critical));
        assert!(book.set_active_danger(id, None).unwrap());
    }
    let other = &book.presets()[1].data;
    assert!(!other.contains_key("rare_volatile_cores"));
    assert_eq!(other["monster_grasping_vines"], ModDanger::Info);
    let saved = serde_json::to_value(&book).unwrap();
    assert_eq!(
        serde_json::from_value::<MapModPresets>(saved).unwrap(),
        book
    );
}

#[test]
fn presets_are_separate_from_slots() {
    use exile_core::state::*;
    let slot = serde_json::to_value(SlotState::default()).unwrap();
    assert!(slot.get("map_mod_dangers").is_none() && slot.get("betrayal_ranks").is_none());
    let mut book = MapModPresets::default();
    assert_eq!(
        book.add(" ", Default::default()),
        Err(PresetError::EmptyName)
    );
    assert_eq!(
        book.duplicate(DEFAULT_PRESET_ID, &"가".repeat(25)),
        Err(PresetError::NameTooLong)
    );
    assert_eq!(
        book.delete(DEFAULT_PRESET_ID),
        Err(PresetError::CannotDeleteDefault)
    );
    assert_eq!(
        book.set_active_danger("bad", None),
        Err(PresetError::UnknownMapMod)
    );
    assert_eq!(
        book.set_active_danger("reflect_phys", Some(exile_core::map_info::ModDanger::Safe)),
        Ok(true)
    );
    let id = book.duplicate(DEFAULT_PRESET_ID, " 복사 ").unwrap();
    assert_eq!(book.active_id(), id);
    assert_eq!(book.select(&id), Ok(false));
    assert_eq!(book.select("missing"), Err(PresetError::NotFound));
    assert_eq!(book.select(DEFAULT_PRESET_ID), Ok(true));
    assert_eq!(book.select(&id), Ok(true));
    assert_eq!(book.rename(&id, "복사"), Ok(false));
    assert_eq!(book.reset(&id), Ok(true));
    book.delete(&id).unwrap();
    assert_eq!(book.active_id(), DEFAULT_PRESET_ID);
    assert_eq!(book.active().data.len(), 1);
    assert_eq!(
        book.set_active_danger(
            "reflect_phys",
            exile_core::map_info::default_danger("reflect_phys")
        ),
        Ok(true)
    );
    assert!(book.active().data.is_empty());
    assert_eq!(book.set_active_danger("reflect_phys", None), Ok(false));
    while book.can_add() {
        book.duplicate(DEFAULT_PRESET_ID, "추가").unwrap();
    }
    assert_eq!(book.presets().len(), 9);
    assert_eq!(
        book.duplicate(DEFAULT_PRESET_ID, "초과"),
        Err(PresetError::Full)
    );
}

#[test]
fn duplicate_keeps_active_unless_source_is_active() {
    use exile_core::state::*;
    let mut book = MapModPresets::default();
    let other = book.add("다른", Default::default()).unwrap();
    book.select(DEFAULT_PRESET_ID).unwrap();
    book.duplicate(&other, "복사").unwrap();
    assert_eq!(book.active_id(), DEFAULT_PRESET_ID);
    let copy = book.duplicate(DEFAULT_PRESET_ID, "활성 복사").unwrap();
    assert_eq!(book.active_id(), copy);
    assert_eq!(book.duplicate("missing", "x"), Err(PresetError::NotFound));
}

#[test]
fn reset_and_can_reset_target_inactive_presets() {
    use exile_core::state::*;
    let mut book = MapModPresets::default();
    book.set_active_danger("reflect_phys", Some(exile_core::map_info::ModDanger::Safe))
        .unwrap();
    let dirty = book.active_id().to_owned();
    book.add("비어 있음", Default::default()).unwrap();
    let clean = book.active_id().to_owned();
    assert!(book.can_reset(&dirty) && !book.can_reset(&clean));
    assert!(!book.can_reset("missing"));
    assert_eq!(book.reset(&clean), Ok(false));
    assert_eq!(book.reset("missing"), Err(PresetError::NotFound));
    assert_eq!(book.reset(&dirty), Ok(true));
    assert!(!book.can_reset(&dirty));
    assert_eq!(book.active_id(), clean);
}

#[test]
fn explicit_empty_ranks_survive_reload() {
    use exile_core::state::{BetrayalPresets, DEFAULT_PRESET_ID};
    let mut book = BetrayalPresets::default();
    assert_eq!(book.active().data, None);
    for key in exile_core::cheatsheets::default_reward_ranks().into_keys() {
        assert!(book.set_active_rank(key, None));
    }
    let mut restored: BetrayalPresets =
        serde_json::from_slice(&serde_json::to_vec(&book).unwrap()).unwrap();
    assert_eq!(restored.active().data, Some(BTreeMap::new()));
    assert_eq!(restored.reset(DEFAULT_PRESET_ID), Ok(true));
    assert_eq!(restored.active().data, None);
    assert_eq!(restored.reset(DEFAULT_PRESET_ID), Ok(false));
}

impl TestDir {
    fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }
    fn file(&self) -> PathBuf {
        self.0.path().join("state/test.json")
    }
}
#[test]
fn missing_file_defaults() {
    let dir = TestDir::new();
    let loaded = load_or_default::<AppState>(&dir.file());
    assert_eq!(loaded.value, AppState::default());
    assert_eq!(loaded.value.format_version, 1);
    assert_eq!(loaded.value.active_slot, 1);
    assert!(loaded.writable);
    assert!(loaded.notices.is_empty());
    assert!(!dir.file().exists());
}

#[test]
fn roundtrip() {
    let dir = TestDir::new();
    let pos = StepPos {
        step: StepId::from("a1.hillock.kill"),
        act: 1,
    };
    let state = SlotState {
        character_name: "TestCharacter".into(),
        conditions: Conditions {
            bandit: Bandit::Alira,
            league_start: false,
            library: true,
            optionals: true,
        },
        pob: Some(PobRaw {
            raw: "encoded".into(),
            imported_at: "2026-11-09T00:00:00Z".into(),
        }),
        skill_set_selection: vec![true, false],
        tree_selection: vec![false, true],
        gem_choices: BTreeMap::from([(GemId::from("Fireball"), GemChoice::Act(2))]),
        acquired: vec![GemId::from("Fireball")],
        progress: exile_core::progress::Progress {
            max: pos.clone(),
            display: pos,
            last_area: Some(AreaId::from("1_1_1")),
            last_manual_at: None,
        },
        tree_stage: 2,
        ..SlotState::default()
    };
    save_atomic(&dir.file(), &state).unwrap();
    let loaded = load_or_default::<SlotState>(&dir.file());
    assert_eq!(loaded.value, state);
    assert!(loaded.writable);
    assert!(loaded.notices.is_empty());
    assert!(!dir.file().with_extension("json.tmp").exists());
    assert_eq!(fs::read(dir.file()).unwrap().last(), Some(&b'\n'));
}

#[test]
fn atomic_saves_do_not_reuse_another_writers_temporary() {
    use std::io::{Seek, SeekFrom, Write};

    let dir = TestDir::new();
    let path = dir.file();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let temporary = path.with_extension("json.tmp");
    let long = b"{\"value\":\"a much longer JSON document\"}\n";
    let short = b"{}\n";
    for bytes in [short.as_slice(), long.as_slice()] {
        let mut other = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
            .unwrap();
        other.write_all(long).unwrap();
        save_atomic_bytes(&path, bytes).unwrap();
        other.seek(SeekFrom::Start(0)).unwrap();
        other.write_all(long).unwrap();
        drop(other);
        assert_eq!(fs::read(&path).unwrap(), bytes);
        assert_eq!(fs::read(&temporary).unwrap(), long);
        fs::remove_file(&temporary).unwrap();
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
    }
}

#[test]
fn atomic_save_removes_temporary_after_rename_failure() {
    let dir = TestDir::new();
    let path = dir.file();
    fs::create_dir_all(&path).unwrap();
    assert!(matches!(
        save_atomic_bytes(&path, b"{}\n"),
        Err(StoreError::Io(_))
    ));
    let entries = fs::read_dir(path.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect::<Vec<_>>();
    assert_eq!(entries, vec![path]);
}

#[test]
fn conditional_save_respects_external_changes() {
    use ConditionalSave::{Saved, Stale};
    let loaded = Some(&b"loaded"[..]);
    let external = Some(&b"external"[..]);
    let draft = Some(&b"draft"[..]);
    for (observed, current, outcome, final_bytes) in [
        (None, None, Saved, draft),
        (None, external, Stale, external),
        (loaded, loaded, Saved, draft),
        (loaded, external, Stale, external),
        (loaded, None, Stale, None),
    ] {
        let dir = TestDir::new();
        let path = dir.file();
        if let Some(bytes) = observed {
            save_atomic_bytes(&path, bytes).unwrap();
        }
        if current != observed {
            match current {
                Some(bytes) => save_atomic_bytes(&path, bytes).unwrap(),
                None => fs::remove_file(&path).unwrap(),
            }
        }
        assert_eq!(
            save_atomic_if_matches(&path, observed, b"draft").unwrap(),
            outcome
        );
        match final_bytes {
            Some(bytes) => assert_eq!(fs::read(&path).unwrap(), bytes),
            None => assert!(!path.exists()),
        }
        assert_eq!(
            fs::read_dir(path.parent().unwrap()).unwrap().count(),
            usize::from(final_bytes.is_some())
        );
    }
}

fn saving_backup(path: &std::path::Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".saving-backup");
    PathBuf::from(name)
}

#[test]
fn recovery_does_not_move_a_directory_into_a_settings_file() {
    let dir = TestDir::new();
    let path = dir.file();
    let backup = saving_backup(&path);
    fs::create_dir_all(&backup).unwrap();
    fs::write(backup.join("keep"), b"unrelated").unwrap();
    let result = recover_backup_if_missing(&path);
    assert!(
        backup.is_dir(),
        "백업 자리에 있던 폴더를 설정 파일 경로로 옮겼다"
    );
    assert!(!path.exists());
    assert_eq!(fs::read(backup.join("keep")).unwrap(), b"unrelated");
    assert!(result.is_err());
    assert!(save_atomic_if_matches(&path, None, b"draft").is_err());
    assert!(!path.exists());
}

#[test]
fn interrupted_conditional_save_backup_is_restored() {
    let dir = TestDir::new();
    let path = dir.file();
    let backup = saving_backup(&path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&backup, b"loaded").unwrap();

    assert!(recover_backup_if_missing(&path).unwrap());
    assert_eq!(fs::read(&path).unwrap(), b"loaded");
    assert!(!backup.exists());
    assert!(!recover_backup_if_missing(&path).unwrap());
}

#[test]
fn backup_recovery_never_overwrites_a_present_file() {
    let dir = TestDir::new();
    let path = dir.file();
    let backup = saving_backup(&path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, b"newer").unwrap();
    fs::write(&backup, b"older").unwrap();

    assert!(!recover_backup_if_missing(&path).unwrap());
    assert_eq!(fs::read(&path).unwrap(), b"newer");

    assert_eq!(
        save_atomic_if_matches(&path, Some(b"newer"), b"draft").unwrap(),
        ConditionalSave::Saved
    );
    assert_eq!(fs::read(&path).unwrap(), b"draft");
    assert!(!backup.exists());
}

#[test]
fn conditional_save_restores_an_interrupted_backup_before_comparing() {
    let dir = TestDir::new();
    let path = dir.file();
    let backup = saving_backup(&path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&backup, b"loaded").unwrap();

    assert_eq!(
        save_atomic_if_matches(&path, Some(b"other"), b"draft").unwrap(),
        ConditionalSave::Stale
    );
    assert_eq!(fs::read(&path).unwrap(), b"loaded");
    assert_eq!(
        save_atomic_if_matches(&path, Some(b"loaded"), b"draft").unwrap(),
        ConditionalSave::Saved
    );
    assert_eq!(fs::read(&path).unwrap(), b"draft");
    assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 1);
}

#[test]
fn broken_file_moved_aside() {
    let dir = TestDir::new();
    let bytes = b"{\"format_version\": 1,";
    save_atomic_bytes(&dir.file(), bytes).unwrap();
    let loaded = load_or_default::<AppState>(&dir.file());
    assert_eq!(loaded.value, AppState::default());
    assert!(loaded.writable);
    assert_eq!(loaded.notices.len(), 1);
    assert_eq!(loaded.notices[0].file, dir.file());
    assert!(!dir.file().exists());
    let entries: Vec<_> = fs::read_dir(dir.file().parent().unwrap())
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(entries.len(), 1);
    let name = entries[0].file_name().unwrap().to_str().unwrap();
    let message = &loaded.notices[0].message;
    assert!(message.contains(name));
    assert!(!message.contains(dir.0.path().to_str().unwrap()));
    let stamp = name.strip_prefix("test.json.broken-").unwrap();
    assert_eq!(stamp.len(), 16);
    assert_eq!(&stamp[8..9], "T");
    assert_eq!(&stamp[15..], "Z");
    assert!(
        stamp[..8]
            .bytes()
            .chain(stamp[9..15].bytes())
            .all(|b| b.is_ascii_digit())
    );
    assert_eq!(fs::read(&entries[0]).unwrap(), bytes);
}

#[test]
fn newer_format_untouched() {
    let dir = TestDir::new();
    for version in [2_u64, u64::MAX] {
        let bytes = format!("{{\"format_version\": {version}, \"x\": 1}}");
        save_atomic_bytes(&dir.file(), bytes.as_bytes()).unwrap();
        let loaded = load_or_default::<AppState>(&dir.file());
        assert_eq!(loaded.value, AppState::default());
        assert!(!loaded.writable);
        assert_eq!(loaded.notices.len(), 1);
        assert_eq!(loaded.notices[0].file, dir.file());
        assert!(loaded.notices[0].message.contains('1'));
        assert!(
            matches!(update_atomic::<AppState>(&dir.file(), |_| panic!("must not mutate")), Err(StoreError::NotWritable(p)) if p == dir.file())
        );
        let copies = load_or_default::<GuideCopies>(&dir.file());
        assert!(!copies.writable);
        assert_eq!(copies.notices.len(), 1);
        assert_eq!(fs::read(dir.file()).unwrap(), bytes.as_bytes());
    }
}

#[test]
fn update_rereads() {
    let dir = TestDir::new();
    let _stale = load_or_default::<GuideCopies>(&dir.file());
    let mut other = GuideCopies::default();
    other.files.insert(
        "guide/act-1.toml".into(),
        GuideCopy {
            base_hash: "first".into(),
            pack_patch: "3.29".into(),
        },
    );
    save_atomic(&dir.file(), &other).unwrap();
    let updated = update_atomic::<GuideCopies>(&dir.file(), |value| {
        value.files.insert(
            "guide/act-2.toml".into(),
            GuideCopy {
                base_hash: "second".into(),
                pack_patch: "3.29".into(),
            },
        );
    })
    .unwrap();
    assert_eq!(updated.files.len(), 2);
    assert_eq!(updated.files["guide/act-1.toml"].base_hash, "first");
    assert_eq!(updated.files["guide/act-2.toml"].base_hash, "second");
    assert_eq!(load_or_default::<GuideCopies>(&dir.file()).value, updated);
}

#[test]
fn slot_range() {
    let dir = TestDir::new();
    for n in [0, 10, 255] {
        assert!(matches!(slot_path(dir.0.path(), n), Err(StoreError::SlotOutOfRange(v)) if v == n));
    }
    assert_eq!(
        slot_path(dir.0.path(), 9).unwrap(),
        dir.0.path().join("state/slots/9.json")
    );
    assert_eq!(
        slot_path(dir.0.path(), 1).unwrap(),
        dir.0.path().join("state/slots/1.json")
    );
}

#[test]
fn slot_json_shape() {
    let json: serde_json::Value =
        serde_json::from_slice(&to_json_bytes(&SlotState::default())).unwrap();
    assert_eq!(
        json,
        serde_json::json!({
            "format_version": 2, "character_name": "",
            "conditions": { "bandit": "none", "league_start": true, "library": false, "optionals": false },
            "pob": null, "skill_set_selection": [], "tree_selection": [], "gem_choices": {},
            "acquired": [], "tree_stage": 0,
            "campaign_timer": {
                "started_at": null, "splits": [], "act_index": 0,
                "current": { "secs": 0, "nanos": 0 }, "completed": false
            }
        })
    );
}

#[test]
fn slot_without_campaign_timer_can_begin_at_act_one() {
    let mut json = serde_json::to_value(SlotState::default()).unwrap();
    json.as_object_mut().unwrap().remove("campaign_timer");
    let mut slot: SlotState = serde_json::from_value(json).unwrap();
    assert!(slot.campaign_timer.start(|| "2026-01-01T00:00:00Z".into()));
    let game = exile_core::game::Game::Poe1;
    assert_eq!(slot.campaign_timer.display(game, true).act, "1막");
    slot.campaign_timer
        .elapse(std::time::Duration::from_millis(1_234));
    slot.campaign_timer.enter_area(game, 2, false);
    let reloaded: SlotState = serde_json::from_slice(&to_json_bytes(&slot)).unwrap();
    assert_eq!(reloaded.campaign_timer, slot.campaign_timer);
    assert_eq!(reloaded.campaign_timer.display(game, false).act, "2막");
}

#[test]
fn unknown_fields_are_accepted() {
    let dir = TestDir::new();
    let mut json = serde_json::to_value(AppState::default()).unwrap();
    json["extra"] = serde_json::json!({ "future": true });
    save_atomic(&dir.file(), &json).unwrap();
    let loaded = load_or_default::<AppState>(&dir.file());
    assert_eq!(loaded.value, AppState::default());
    assert!(loaded.notices.is_empty());
    assert!(dir.file().exists());
}

#[test]
fn invalid_schema_is_broken() {
    let dir = TestDir::new();
    save_atomic_bytes(
        &dir.file(),
        b"{\"format_version\":1,\"active_slot\":\"wrong\"}",
    )
    .unwrap();
    let loaded = load_or_default::<AppState>(&dir.file());
    assert_eq!(loaded.value, AppState::default());
    assert!(loaded.writable);
    assert_eq!(loaded.notices.len(), 1);
    assert!(!dir.file().exists());
}

#[test]
fn io_failure_does_not_allow_overwrite() {
    let dir = TestDir::new();
    let loaded = load_or_default::<AppState>(dir.0.path());
    assert!(!loaded.writable);
    assert_eq!(loaded.notices.len(), 1);
    assert!(matches!(
        save_atomic_bytes(&dir.0.path().join("missing/file"), b"test"),
        Ok(())
    ));
    let blocker = dir.0.path().join("blocker");
    fs::write(&blocker, b"file").unwrap();
    assert!(matches!(
        save_atomic(&blocker.join("child"), &AppState::default()),
        Err(StoreError::Io(_))
    ));
}

#[test]
fn serialization_failure_returns_json_error() {
    let dir = TestDir::new();
    let invalid = BTreeMap::from([((1, 2), true)]);
    assert!(matches!(
        save_atomic(&dir.file(), &invalid),
        Err(StoreError::Json(_))
    ));
    assert!(!dir.file().exists());
}

#[test]
fn calibration_json_shape() {
    use exile_core::detect::{CalibrationEntry, CaptureContext, CaptureMethod};
    use exile_core::state::calibration::{Calibration, StoredCalibration};

    let state = Calibration {
        entries: BTreeMap::from([(
            "상인".into(),
            vec![StoredCalibration {
                entry: CalibrationEntry {
                    id: "상인".into(),
                    rect: RectJson {
                        x: 10,
                        y: 20,
                        width: 2,
                        height: 1,
                    },
                    context: CaptureContext {
                        method: CaptureMethod::GraphicsCapture,
                        hdr: false,
                        client_size: (1920, 1080),
                        scale: 1.5,
                    },
                    saved_at: "2026-11-17T01:02:03Z".into(),
                },
                png: "상인-20261117010203.png".into(),
            }],
        )]),
        ..Calibration::default()
    };
    let json: serde_json::Value = serde_json::from_slice(&to_json_bytes(&state)).unwrap();
    assert_eq!(
        json,
        serde_json::json!({
            "format_version": 2,
            "entries": {
                "상인": [{
                    "id": "상인",
                    "rect": { "x": 10, "y": 20, "width": 2, "height": 1 },
                    "context": {
                        "method": "graphics_capture", "hdr": false,
                        "client_size": [1920, 1080], "scale": 1.5
                    },
                    "saved_at": "2026-11-17T01:02:03Z",
                    "png": "상인-20261117010203.png"
                }]
            }
        })
    );
    let dir = TestDir::new();
    save_atomic(&dir.file(), &state).unwrap();
    assert_eq!(load_or_default::<Calibration>(&dir.file()).value, state);
}

#[test]
fn reading_v1_calibration_preserves_file_until_next_save() {
    use exile_core::state::calibration::Calibration;

    let dir = TestDir::new();
    let bytes = br#"{
        "format_version": 1,
        "entries": {
            "vendor": {
                "id": "vendor",
                "rect": { "x": 10, "y": 20, "width": 2, "height": 1 },
                "context": {
                    "method": "graphics_capture", "hdr": false,
                    "client_size": [1920, 1080], "scale": 1.5
                },
                "saved_at": "2026-11-17T01:02:03Z",
                "png": "vendor-20261117010203.png"
            }
        }
    }"#;
    save_atomic_bytes(&dir.file(), bytes).unwrap();
    let loaded = load_or_default::<Calibration>(&dir.file());
    assert!(loaded.writable);
    assert!(loaded.notices.is_empty());
    assert_eq!(fs::read(dir.file()).unwrap(), bytes);
    assert_eq!(loaded.value.format_version, 2);

    save_atomic(&dir.file(), &loaded.value).unwrap();
    let saved: serde_json::Value = serde_json::from_slice(&fs::read(dir.file()).unwrap()).unwrap();
    let mut expected: serde_json::Value = serde_json::from_slice(bytes).unwrap();
    expected["format_version"] = serde_json::json!(2);
    let entry = expected["entries"]["vendor"].take();
    expected["entries"]["vendor"] = serde_json::json!([entry]);
    assert_eq!(saved, expected);
}

#[test]
fn newer_calibration_format_untouched() {
    use exile_core::state::calibration::Calibration;

    let dir = TestDir::new();
    let bytes = b"{\"format_version\":3,\"future\":true}";
    save_atomic_bytes(&dir.file(), bytes).unwrap();
    let loaded = load_or_default::<Calibration>(&dir.file());
    assert!(!loaded.writable);
    assert_eq!(loaded.value, Calibration::default());
    assert_eq!(loaded.notices.len(), 1);
    assert!(matches!(
        update_atomic::<Calibration>(&dir.file(), |_| panic!("must not mutate")),
        Err(StoreError::NotWritable(_))
    ));
    assert_eq!(fs::read(dir.file()).unwrap(), bytes);
}

#[test]
fn utc_civil_known_times() {
    use exile_core::state::store::utc_civil;
    use std::time::{Duration, UNIX_EPOCH};

    assert_eq!(utc_civil(UNIX_EPOCH), (1970, 1, 1, 0, 0, 0));
    assert_eq!(
        utc_civil(UNIX_EPOCH + Duration::from_secs(1_709_251_199)),
        (2024, 2, 29, 23, 59, 59)
    );
}

#[test]
fn slot_preserves_raw_progress_choices() {
    let dir = TestDir::new();
    let bytes = br#"{
        "format_version": 2,
        "tree_selection": [],
        "character_name": "",
        "conditions": {"bandit":"alira","league_start":false,"library":true},
        "pob": {"raw":"  synthetic-export\nunchanged  ","imported_at":"2026-11-17T00:00:00Z"},
        "skill_set_selection": [false,true,false],
        "gem_choices": {"Fireball":{"act":2},"Arc":{"act":10}},
        "acquired": ["Fireball"],
        "progress": {
            "max":{"step":"a2.saved.max","act":2},
            "display":{"step":"a1.saved.display","act":1},
            "last_area":"1_1_1"
        },
        "tree_stage": 7
    }"#;
    save_atomic_bytes(&dir.file(), bytes).unwrap();
    let loaded = load_or_default::<SlotState>(&dir.file());
    assert!(loaded.writable);
    assert!(loaded.notices.is_empty());
    assert_eq!(loaded.value.format_version, 2);
    assert_eq!(
        loaded.value.gem_choices[&GemId::from("Fireball")],
        GemChoice::Act(2)
    );
    assert_eq!(
        fs::read(dir.file()).unwrap(),
        bytes,
        "load must not autosave"
    );
    let mut expected: serde_json::Value = serde_json::from_slice(bytes).unwrap();
    expected["conditions"]["optionals"] = serde_json::json!(false);
    expected["campaign_timer"] = serde_json::json!({
        "act_index": 0,
        "completed": false,
        "current": {"secs": 0, "nanos": 0},
        "splits": [],
        "started_at": null
    });
    assert_eq!(serde_json::to_value(&loaded.value).unwrap(), expected);
    save_atomic(&dir.file(), &loaded.value).unwrap();
    let saved: serde_json::Value = serde_json::from_slice(&fs::read(dir.file()).unwrap()).unwrap();
    assert_eq!(saved, expected);
    assert_eq!(
        load_or_default::<SlotState>(&dir.file()).value,
        loaded.value
    );
}

#[test]
fn slot_with_utf8_bom_loads_without_rewriting() {
    let dir = TestDir::new();
    let slot = SlotState {
        last_level: Some(42),
        ..SlotState::default()
    };
    let mut bytes = b"\xEF\xBB\xBF".to_vec();
    serde_json::to_writer(&mut bytes, &slot).unwrap();
    save_atomic_bytes(&dir.file(), &bytes).unwrap();

    let loaded = load_or_default::<SlotState>(&dir.file());
    assert_eq!(loaded.value, slot);
    assert!(loaded.writable);
    assert!(loaded.notices.is_empty());
    assert_eq!(fs::read(dir.file()).unwrap(), bytes);
}

#[test]
fn newer_slot_with_utf8_bom_stays_read_only() {
    let dir = TestDir::new();
    let bytes = b"\xEF\xBB\xBF{\"format_version\":3}";
    save_atomic_bytes(&dir.file(), bytes).unwrap();

    let loaded = load_or_default::<SlotState>(&dir.file());
    assert!(!loaded.writable);
    assert_eq!(fs::read(dir.file()).unwrap(), bytes);
}

#[test]
fn newer_slot_is_untouched() {
    let dir = TestDir::new();
    for version in [3_u64, u64::MAX] {
        let bytes = format!("{{\"format_version\":{version},\"gem_choices\":false}}\r\n");
        save_atomic_bytes(&dir.file(), bytes.as_bytes()).unwrap();
        let loaded = load_or_default::<SlotState>(&dir.file());
        assert!(!loaded.writable);
        assert_eq!(loaded.value, SlotState::default());
        assert_eq!(loaded.notices.len(), 1);
        assert!(loaded.notices[0].message.contains('2'));
        assert!(matches!(
            update_atomic::<SlotState>(&dir.file(), |_| panic!("must not mutate")),
            Err(StoreError::NotWritable(_))
        ));
        assert_eq!(fs::read(dir.file()).unwrap(), bytes.as_bytes());
        assert_eq!(
            fs::read_dir(dir.file().parent().unwrap()).unwrap().count(),
            1
        );
    }
}

fn assert_duplicate_slot_choice_is_broken(choice: &str) {
    for version in [1, 2] {
        let dir = TestDir::new();
        let bytes = format!(
            r#"{{
                "format_version": {version},
                "character_name": "",
                "conditions": {{"bandit":"none","league_start":true,"library":false}},
                "pob": null,
                "skill_set_selection": [],
                "gem_choices": {{"Fireball":{choice}}},
                "acquired": [],
                "tree_selection": [],
                "tree_stage": 0
            }}"#
        );
        save_atomic_bytes(&dir.file(), bytes.as_bytes()).unwrap();
        let loaded = load_or_default::<SlotState>(&dir.file());
        assert_eq!(loaded.value, SlotState::default());
        assert!(loaded.writable);
        assert_eq!(loaded.notices.len(), 1);
        assert!(!dir.file().exists());
        let entries: Vec<_> = fs::read_dir(dir.file().parent().unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        assert_eq!(entries.len(), 1);
        assert!(
            entries[0]
                .file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .starts_with("test.json.broken-")
        );
        assert_eq!(fs::read(&entries[0]).unwrap(), bytes.as_bytes());
    }
}

#[test]
fn duplicate_act_in_loaded_slot_is_broken_not_last_value() {
    assert_duplicate_slot_choice_is_broken(r#"{"act":2,"act":3}"#);
}

#[test]
fn duplicate_skip_in_loaded_slot_is_broken_not_last_value() {
    assert_duplicate_slot_choice_is_broken(r#"{"skip":false,"skip":true}"#);
}

#[test]
fn format_zero_and_out_of_range_active_slot_are_treated_as_broken() {
    for (name, raw) in [
        (
            "app_format_zero",
            r#"{"format_version":0,"active_slot":1,"window_rects":{},"dismissed_notices":[]}"#,
        ),
        (
            "app_slot_zero",
            r#"{"format_version":1,"active_slot":0,"window_rects":{},"dismissed_notices":[]}"#,
        ),
        (
            "app_slot_ten",
            r#"{"format_version":1,"active_slot":10,"window_rects":{},"dismissed_notices":[]}"#,
        ),
    ] {
        let dir = TestDir::new();
        save_atomic_bytes(&dir.file(), raw.as_bytes()).unwrap();
        let loaded = load_or_default::<AppState>(&dir.file());
        assert_eq!(loaded.value, AppState::default(), "{name}");
        assert_eq!(loaded.value.format_version, 1, "{name}");
        assert_eq!(loaded.value.active_slot, 1, "{name}");
        assert!(loaded.writable, "{name}");
        assert_eq!(loaded.notices.len(), 1, "{name}");
        assert!(!dir.file().exists(), "{name}");
        let entries: Vec<_> = fs::read_dir(dir.file().parent().unwrap())
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        assert_eq!(entries.len(), 1, "{name}");
        assert!(
            entries[0]
                .file_name()
                .unwrap()
                .to_str()
                .unwrap()
                .starts_with("test.json.broken-"),
            "{name}"
        );
    }

    let dir = TestDir::new();
    let raw = br#"{"format_version":0,"files":{}}"#;
    save_atomic_bytes(&dir.file(), raw).unwrap();
    let loaded = load_or_default::<GuideCopies>(&dir.file());
    assert_eq!(loaded.value, GuideCopies::default());
    assert_eq!(loaded.value.format_version, 1);
    assert!(loaded.writable);
    assert_eq!(loaded.notices.len(), 1);
    assert!(!dir.file().exists());
    let entries: Vec<_> = fs::read_dir(dir.file().parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    assert_eq!(entries.len(), 1);
    assert!(
        entries[0]
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("test.json.broken-")
    );
}

#[test]
fn campaign_timer_sum_boundary_uses_broken_slot_path() {
    use exile_core::timer::CampaignTimer;
    use std::time::Duration;

    let split = Duration::MAX - Duration::from_nanos(2);
    for (step, (splits, current, valid)) in [
        (
            vec![split, Duration::from_nanos(1)],
            Duration::from_nanos(1),
            true,
        ),
        (
            vec![split, Duration::from_nanos(1)],
            Duration::from_nanos(2),
            false,
        ),
        (
            vec![Duration::MAX, Duration::from_nanos(1)],
            Duration::ZERO,
            false,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let dir = TestDir::new();
        let mut slot = serde_json::to_value(SlotState::default()).unwrap();
        slot["campaign_timer"]["splits"] = serde_json::json!(splits);
        slot["campaign_timer"]["current"] = serde_json::json!(current);
        assert_eq!(
            serde_json::from_value::<CampaignTimer>(slot["campaign_timer"].clone()).is_ok(),
            valid,
            "step={step}"
        );
        let bytes = serde_json::to_vec(&slot).unwrap();
        let path = dir.file();
        save_atomic_bytes(&path, &bytes).unwrap();
        let loaded = load_or_default::<SlotState>(&path);
        assert!(loaded.writable, "step={step}");
        if valid {
            assert!(loaded.notices.is_empty(), "step={step}");
            assert_eq!(
                loaded
                    .value
                    .campaign_timer
                    .display(exile_core::game::Game::Poe1, false)
                    .total,
                u64::MAX,
                "step={step}"
            );
            assert_eq!(fs::read(&path).unwrap(), bytes, "step={step}");
        } else {
            assert_eq!(loaded.value, SlotState::default(), "step={step}");
            assert_eq!(loaded.notices.len(), 1, "step={step}");
            assert!(!path.exists(), "step={step}");
            let backup = fs::read_dir(path.parent().unwrap())
                .unwrap()
                .next()
                .unwrap()
                .unwrap();
            assert!(
                backup
                    .file_name()
                    .to_string_lossy()
                    .starts_with("test.json.broken-"),
                "step={step}"
            );
            assert_eq!(fs::read(backup.path()).unwrap(), bytes, "step={step}");
        }
    }
}

#[test]
fn invalid_preset_books_are_rejected_and_broken_files_preserved() {
    use exile_core::state::MapModPresets;
    use serde_json::json;
    let valid = serde_json::to_value(MapModPresets::default()).unwrap();
    let entry = &valid["presets"][0];
    let mut oversized = vec![entry.clone()];
    for n in 1..10 {
        let mut extra = entry.clone();
        extra["id"] = json!(format!("p{n}"));
        oversized.push(extra);
    }
    for (field, value) in [
        ("format_version", json!(3)),
        ("presets", json!([])),
        ("presets", json!(oversized)),
        ("presets", json!([entry, entry])),
        ("active", json!("missing")),
    ] {
        let mut invalid = valid.clone();
        invalid[field] = value;
        assert!(
            serde_json::from_value::<MapModPresets>(invalid).is_err(),
            "{field}"
        );
    }
    let mut invalid = valid;
    invalid["active"] = json!("other");
    invalid["presets"][0]["id"] = json!("other");
    let dir = TestDir::new();
    let bytes = serde_json::to_vec(&invalid).unwrap();
    save_atomic_bytes(&dir.file(), &bytes).unwrap();
    let loaded = load_or_default::<MapModPresets>(&dir.file());
    assert_eq!(loaded.value, MapModPresets::default());
    assert!(!dir.file().exists());
    let backup = fs::read_dir(dir.file().parent().unwrap())
        .unwrap()
        .next()
        .unwrap()
        .unwrap();
    assert!(
        backup
            .file_name()
            .to_str()
            .unwrap()
            .starts_with("test.json.broken-")
    );
    assert_eq!(fs::read(backup.path()).unwrap(), bytes);
}
