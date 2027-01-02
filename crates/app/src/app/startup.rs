use std::{collections::BTreeMap, path::Path, sync::Arc};

use anyhow::Result;
use exile_core::{
    datapack::{DATAPACK_FORMAT, DataPack},
    guide::Guide,
    settings::{ParsedSettings, Settings, default_font_size_for_dpi},
    state::{AppState, Loaded, SLOT_NUMBERS, SlotState, load_or_default, slot_path},
};

use super::{GuideFadeWatch, RuntimeAppState};
pub(crate) use crate::dirs::startup_game;
pub use crate::startup_messages::PublicStartupError;
pub(crate) use crate::startup_messages::{settings_save_error, state_recovery_notice};
use crate::{
    dirs::AppDirs,
    save_queue::{SaveQueue, SaveTarget, SaveTracker},
    session::{NoticeLevel, Session, UiNotice},
    slots::SlotBank,
    startup_messages::{io_reason, settings_parse_error, settings_read_error},
};

pub(crate) const FORMAT_NOTICE: &str = "datapack-format";

pub(super) fn load_slots(home: &Path) -> Result<BTreeMap<u8, Loaded<SlotState>>> {
    let mut loaded = BTreeMap::new();
    for slot in SLOT_NUMBERS {
        let path = slot_path(home, slot)?;
        if path.try_exists().unwrap_or(true) {
            loaded.insert(slot, load_or_default::<SlotState>(&path));
        }
    }
    Ok(loaded)
}

fn restore_slot_bank(
    home: &Path,
    active_slot: u8,
    pack: &DataPack,
    guide: &Guide,
    guide_enabled: bool,
) -> Result<SlotBank> {
    let mut loaded = load_slots(home)?;
    let mut notices = Vec::new();
    for (slot, state) in &mut loaded {
        notices.extend(
            state
                .notices
                .drain(..)
                .map(|notice| state_recovery_notice(format!("state-slot-{slot}"), &notice)),
        );
    }
    let mut bank =
        SlotBank::new_with_guide_enabled(loaded, active_slot, pack, guide, guide_enabled)
            .map_err(PublicStartupError)?;
    notices.append(&mut bank.notices);
    bank.notices = notices;
    Ok(bank)
}

pub(super) fn restore_startup_session(
    home: &Path,
    app_state_path: &Path,
    pack: Arc<DataPack>,
    guide: Guide,
    settings: &Settings,
) -> Result<(RuntimeAppState, Session)> {
    let mut app_state = load_or_default::<AppState>(app_state_path);
    let bank = restore_slot_bank(
        home,
        app_state.value.active_slot,
        &pack,
        &guide,
        settings.guide.enabled,
    )?;
    let mut session = Session::new(pack, guide, bank, settings)
        .map_err(|notice| PublicStartupError(notice.text))?;
    session.restore_slot_order(&app_state.value.slot_order);
    app_state.value.slot_order = session.slot_order().to_vec();
    let campaign_runs_file = home.join(exile_core::timer::runs_filename(session.game()));
    let best = match std::fs::read(&campaign_runs_file) {
        Ok(bytes) => {
            let csv = String::from_utf8_lossy(&bytes);
            let best = exile_core::timer::best_run(&csv, session.game());
            session.campaign_history_unreadable =
                best.is_none() && matches!(csv, std::borrow::Cow::Owned(_));
            best
        }
        Err(error) => {
            if error.kind() != std::io::ErrorKind::NotFound {
                log::warn!("캠페인 기록을 읽지 못했습니다: {:?}", error.kind());
                session.campaign_history_unreadable = true;
            }
            None
        }
    };
    session.set_campaign_best(best);
    if app_state.value.paused_guide_slot == Some(session.active_slot())
        && !session.active_state().character_name.is_empty()
    {
        session.pause_guide();
    }
    app_state.value.active_slot = session.active_slot();
    Ok((
        RuntimeAppState {
            game: session.game(),
            saved: app_state,
            guide_fade: GuideFadeWatch::default(),
            debug_open: settings.debug.panel,
        },
        session,
    ))
}

pub(super) fn enqueue_slots(
    session: &mut Session,
    home: &Path,
    queue: &SaveQueue,
    tracker: &mut SaveTracker,
    final_save: bool,
) {
    for removal in session.take_slot_removals() {
        let Ok(path) = slot_path(home, removal.slot) else {
            log::error!("잘못된 슬롯 번호: {}", removal.slot);
            continue;
        };
        let target = SaveTarget::Slot {
            id: removal.slot,
            epoch: removal.epoch,
        };
        let generation = queue.remove(target, path.clone());
        tracker.record(path, generation, target);
    }
    let snapshots = if final_save {
        session.final_slot_saves()
    } else {
        session.take_slot_saves()
    };
    for snapshot in snapshots {
        let Ok(path) = slot_path(home, snapshot.slot) else {
            log::error!("잘못된 슬롯 번호: {}", snapshot.slot);
            continue;
        };
        let target = SaveTarget::Slot {
            id: snapshot.slot,
            epoch: snapshot.epoch,
        };
        let generation = queue.write(target, path.clone(), snapshot.bytes);
        tracker.record(path, generation, target);
    }
}

/// 설정을 읽지 못해 기본 설정으로 시작했다는 알림.
pub(super) const SETTINGS_ERROR_KEY: &str = "settings";

pub(super) fn load_settings(path: &Path, notices: &mut Vec<UiNotice>) -> Settings {
    let parsed = std::fs::read_to_string(path)
        .map_err(|error| {
            format!(
                "{}. 설정 > 고급 설정 > 설정 폴더 열기로 파일을 확인한 뒤 재시작하세요",
                settings_read_error(error.kind())
            )
        })
        .and_then(|text| {
            Settings::parse_reporting(path, &text).map_err(|d| {
                format!(
                    "{}. 그 줄을 고친 뒤 재시작하세요",
                    settings_parse_error(d.line, d.column)
                )
            })
        });
    match parsed {
        Ok(ParsedSettings {
            settings,
            hint_warning,
            group_warning,
            ignored_keys,
        }) => {
            if !ignored_keys.is_empty() {
                notices.push(UiNotice::new(
                    "settings-ignored-keys",
                    format!(
                        "settings.toml에서 모르는 항목을 건너뛰었습니다 ({}). 오타면 고치고, 쓰지 않는 항목이면 지우세요",
                        ignored_keys.join(", ")
                    ),
                    NoticeLevel::Info,
                ));
            }
            for (key, message) in [
                ("settings-guide-hint", hint_warning),
                ("settings-chat-group", group_warning),
            ] {
                if let Some(message) = message {
                    notices.push(UiNotice::new(key, message, NoticeLevel::Info));
                }
            }
            settings
        }
        Err(message) => {
            notices.push(UiNotice::new(
                SETTINGS_ERROR_KEY,
                format!("기본 설정으로 시작했습니다\n{message}"),
                NoticeLevel::Error,
            ));
            Settings::default()
        }
    }
}

pub(crate) fn startup_settings(home: &Path, notices: &mut Vec<UiNotice>) -> Result<Settings> {
    let file = AppDirs::settings_path(home);
    std::fs::create_dir_all(home).map_err(|error| {
        PublicStartupError(format!(
            "설정 폴더를 만들지 못했습니다 ({}). 폴더 쓰기 권한과 백신 차단을 확인하세요",
            io_reason(error.kind())
        ))
    })?;
    let initial_font_size = exile_platform::window::settings_work_area(None)
        .map_or(14, |(_, scale)| default_font_size_for_dpi(scale));
    Settings::ensure_file_with_font_size(&file, initial_font_size)
        .map_err(|error| PublicStartupError(settings_save_error(error)))?;
    Ok(load_settings(&file, notices))
}

pub(super) fn old_pack_format_notice(pack: &DataPack) -> Option<UiNotice> {
    let found = pack.meta.format_version;
    (found < DATAPACK_FORMAT).then(|| {
        UiNotice::new(
            FORMAT_NOTICE,
            format!(
                "데이터 팩 형식이 앱의 지원 형식보다 오래되었습니다 (팩 {found}, 앱 {DATAPACK_FORMAT}). 아이템 링크가 비어 있을 수 있으니 새 데이터 팩으로 교체하세요"
            ),
            NoticeLevel::Info,
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use exile_core::game::Game;
    use std::fs;

    #[test]
    fn settings_startup_notice_omits_private_path_and_rejected_value() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("private-dir-xyz");
        fs::create_dir(&home).unwrap();
        let path = home.join("settings.toml");
        let mut notices = Vec::new();

        load_settings(&path, &mut notices);
        fs::write(&path, "[chat_macros]\ngroups = 'secret-macro-val'\n").unwrap();
        load_settings(&path, &mut notices);

        assert_eq!(notices.len(), 2);
        assert!(
            notices[0]
                .text
                .contains("settings.toml을 읽지 못했습니다 (파일 없음)")
        );
        assert!(notices[1].text.contains("settings.toml 2행 "));
        assert!(notices[1].text.contains("그 줄을 고친 뒤 재시작하세요"));
        for notice in notices {
            assert_eq!(notice.key, "settings");
            assert!(notice.text.starts_with("기본 설정으로 시작했습니다\n"));
            assert!(!notice.text.contains("private-dir-xyz"));
            assert!(!notice.text.contains("secret-macro-val"));
        }
    }

    #[test]
    fn unknown_settings_keys_keep_the_other_settings_and_become_one_notice() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        fs::write(
            &path,
            "[qol]\nalarm_enabled = false\nold_a = 1\nold_b = 2\n",
        )
        .unwrap();
        let mut notices = Vec::new();

        let settings = load_settings(&path, &mut notices);

        assert!(!settings.qol.alarm_enabled);
        assert_eq!(notices.len(), 1);
        assert_eq!(notices[0].level, NoticeLevel::Info);
        assert!(notices[0].text.contains("(qol.old_a, qol.old_b)"));
    }

    #[test]
    fn preserved_tab_warning_becomes_a_startup_notice() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        fs::write(&path, "[hotkeys]\ntoggle_guide = 'tab'\n").unwrap();
        let mut notices = Vec::new();

        let settings = load_settings(&path, &mut notices);

        assert_eq!(settings.hotkeys.guide_hint, None);
        assert_eq!(
            notices,
            [UiNotice::new(
                "settings-guide-hint",
                "기존 Tab 단축키를 유지하기 위해 퀵뷰 키를 배정하지 않았습니다",
                NoticeLevel::Info,
            )]
        );
    }

    #[test]
    fn a_taken_f5_becomes_a_startup_notice_only_while_chat_macros_are_on() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.toml");
        for (enabled, expected) in [
            (
                true,
                vec![UiNotice::new(
                    "settings-chat-group",
                    "기존 F5 단축키를 유지하기 위해 빠른 이동에는 키를 배정하지 않았습니다",
                    NoticeLevel::Info,
                )],
            ),
            (false, Vec::new()),
        ] {
            fs::write(
                &path,
                format!("[hotkeys]\nguide_prev = 'F5'\n[chat_macros]\nenabled = {enabled}\n"),
            )
            .unwrap();
            let mut notices = Vec::new();

            let settings = load_settings(&path, &mut notices);

            assert_eq!(settings.chat_macros.groups[0].key, None);
            assert_eq!(notices, expected);
        }
    }

    #[test]
    fn app_and_slot_state_recovery_shows_only_the_backup_basename() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("private-dir-xyz");
        let app = home.join("state/app.json");
        let slot = slot_path(&home, 1).unwrap();
        fs::create_dir_all(slot.parent().unwrap()).unwrap();
        for path in [&app, &slot] {
            fs::write(path, b"invalid JSON").unwrap();
        }
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
        let pack = Arc::new(DataPack::load(&root.join("datapack-mini"), Game::Poe1).unwrap());
        let guide = Guide::new(vec![
            exile_core::guide::parse_file(
                Path::new("act-1.toml"),
                include_str!("../../../core/tests/fixtures/guide/valid/act-1.toml"),
            )
            .unwrap(),
        ]);
        let (app_state, mut session) =
            restore_startup_session(&home, &app, pack, guide, &Settings::default()).unwrap();
        let app_notice = state_recovery_notice("state-app", &app_state.saved.notices[0]);
        let slot_notice = session
            .take_notices()
            .into_iter()
            .find(|notice| notice.key == "state-slot-1")
            .unwrap();
        assert_eq!(app_notice.key, "state-app");

        for (path, notice) in [(&app, app_notice), (&slot, slot_notice)] {
            let prefix = format!("{}.broken-", path.file_name().unwrap().to_str().unwrap());
            let backup = fs::read_dir(path.parent().unwrap())
                .unwrap()
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .find(|name| name.starts_with(&prefix))
                .unwrap();
            assert!(notice.text.contains(&backup));
            assert!(!notice.text.contains("private-dir-xyz"));
        }
    }
}
