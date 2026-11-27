use std::{cell::RefCell, path::Path, rc::Rc, sync::Arc};

use std::collections::VecDeque;

use exile_app::omni::{DetectOutcome, LastDetect};
use exile_app::ui::debug_sections::{
    DebugClock, DebugInputs, DebugRow, DebugTone, debug_sections, log_time_label, recent_inputs,
    time_of_day_label,
};
use exile_core::detect::{CaptureContext, CaptureMethod};
use exile_core::input::{Action, ActionKey, ActionPhase, OmniProfile};
use exile_core::item_text::NotParsed;
use exile_core::log::LogTime;
use exile_platform::hook::{InputRecord, StatsSnapshot};

fn key_name(index: u16) -> String {
    match index {
        0x3E => "F4".into(),
        0x3A => "CapsLock".into(),
        other => format!("{other:#04X}"),
    }
}

fn stats() -> StatsSnapshot {
    StatsSnapshot {
        last_event_ms: 7,
        overflow: 0,
        reinstalls: 9,
        last_install_error: None,
        mouse_hook_installed: false,
        wheel_active: false,
    }
}

fn record(time: u32) -> InputRecord {
    InputRecord {
        time,
        index: 0x3E,
        pressed: true,
        injected: false,
        consumed: false,
        action: None,
    }
}

struct Fixture {
    hook: Option<StatsSnapshot>,
    screen: Option<CaptureContext>,
    last_detect: Option<LastDetect>,
    records: VecDeque<InputRecord>,
    area: Option<String>,
}

impl Fixture {
    fn empty() -> Self {
        Self {
            hook: None,
            screen: None,
            last_detect: None,
            records: VecDeque::new(),
            area: None,
        }
    }

    fn inputs(&self) -> DebugInputs<'_> {
        DebugInputs {
            hook: self.hook,
            key_start_error: None,
            game_foreground: false,
            log_paused: false,
            force_redraw: false,
            omni_profile: OmniProfile::Immediate,
            screen: self.screen.as_ref(),
            last_detect: self.last_detect.as_ref(),
            area: self.area.as_deref(),
            step: "a1-001",
            max_step: "a1-003",
            target_area: None,
            off_route: None,
            last_log_line: None,
            records: &self.records,
            clock: DebugClock {
                ms_of_day: 0,
                tick: 0,
            },
            key_name,
        }
    }
}

fn row<'a>(rows: &'a [DebugRow], label: &str) -> &'a DebugRow {
    rows.iter()
        .find(|row| row.label == label)
        .unwrap_or_else(|| panic!("{label} 줄이 없다"))
}

fn labels(rows: &[DebugRow]) -> Vec<&'static str> {
    rows.iter().map(|row| row.label).collect()
}

#[test]
fn four_bundles_in_the_designed_order_without_dropped_items() {
    let fixture = Fixture::empty();
    let inputs = fixture.inputs();
    let sections = debug_sections(&inputs);
    assert_eq!(sections.len(), 3);
    assert_eq!(
        labels(&sections[0].rows),
        [
            "키 입력 감시",
            "놓친 입력",
            "입력 모드",
            "omni-key 방식",
            "게임 전경",
            "로그"
        ]
    );
    assert_eq!(labels(&sections[1].rows), ["게임 화면", "마지막 감지"]);
    assert_eq!(
        labels(&sections[2].rows),
        ["지역", "단계", "목표 지역", "경로 밖", "마지막 로그 줄"]
    );
    let table = recent_inputs(&inputs);
    assert_eq!(table.columns, ["시각", "키", "", "막음", "동작"]);
    assert!(table.rows.is_empty());
}

#[test]
fn key_watch_status_is_green_when_connected_and_red_when_install_failed() {
    let mut fixture = Fixture::empty();
    let mut inputs = fixture.inputs();
    inputs.key_start_error = Some("오류 1428");
    let disconnected = debug_sections(&inputs);
    let failed = row(&disconnected[0].rows, "키 입력 감시");
    assert_eq!(
        (failed.value.as_str(), failed.tone),
        ("● 연결 실패 (오류 1428)", DebugTone::Error)
    );
    fixture.hook = Some(stats());
    let sections = debug_sections(&fixture.inputs());
    let watch = row(&sections[0].rows, "키 입력 감시");
    assert_eq!(
        (watch.value.as_str(), watch.tone),
        ("● 연결됨", DebugTone::Good)
    );
    // 재연결 횟수와 마지막 키 시각은 어느 줄에도 없다.
    assert!(
        sections
            .iter()
            .flat_map(|section| &section.rows)
            .all(|row| !row.value.contains('9') && !row.value.contains("ms"))
    );

    fixture.hook = Some(StatsSnapshot {
        last_install_error: Some(1428),
        ..stats()
    });
    let sections = debug_sections(&fixture.inputs());
    let watch = row(&sections[0].rows, "키 입력 감시");
    assert_eq!(
        (watch.value.as_str(), watch.tone),
        ("● 연결 실패 (오류 1428)", DebugTone::Error)
    );

    // 재설치가 성공하면 통계의 오류가 지워지고 첫 줄은 다시 `연결됨`(정상)이다.
    fixture.hook = Some(StatsSnapshot {
        last_install_error: None,
        ..fixture.hook.unwrap()
    });
    let sections = debug_sections(&fixture.inputs());
    let watch = row(&sections[0].rows, "키 입력 감시");
    assert_eq!(
        (watch.value.as_str(), watch.tone),
        ("● 연결됨", DebugTone::Good)
    );
}

#[test]
fn missed_inputs_turn_red_only_when_nonzero() {
    let mut fixture = Fixture::empty();
    fixture.hook = Some(stats());
    let sections = debug_sections(&fixture.inputs());
    let missed = row(&sections[0].rows, "놓친 입력");
    assert_eq!(
        (missed.value.as_str(), missed.tone),
        ("0개", DebugTone::Normal)
    );
    fixture.hook = Some(StatsSnapshot {
        overflow: 3,
        ..stats()
    });
    let sections = debug_sections(&fixture.inputs());
    let missed = row(&sections[0].rows, "놓친 입력");
    assert_eq!(
        (missed.value.as_str(), missed.tone),
        ("3개", DebugTone::Error)
    );
}

#[test]
fn before_the_hook_exists_hook_rows_show_a_dash() {
    let fixture = Fixture::empty();
    let sections = debug_sections(&fixture.inputs());
    for label in ["키 입력 감시", "놓친 입력", "입력 모드"] {
        let line = row(&sections[0].rows, label);
        assert_eq!(
            (line.value.as_str(), line.tone),
            ("—", DebugTone::Normal),
            "{label}"
        );
    }
}

#[test]
fn input_mode_and_omni_key_style_are_readable() {
    let mut fixture = Fixture::empty();
    fixture.hook = Some(stats());
    let mut inputs = fixture.inputs();
    inputs.omni_profile = OmniProfile::ShortLong;
    inputs.game_foreground = true;
    inputs.log_paused = true;
    inputs.force_redraw = true;
    let sections = debug_sections(&inputs);
    let status = &sections[0].rows;
    assert_eq!(row(status, "입력 모드").value, "기본 · 마우스 감시 꺼짐");
    assert_eq!(row(status, "omni-key 방식").value, "길게 구분");
    let foreground = row(status, "게임 전경");
    assert_eq!(
        (foreground.value.as_str(), foreground.tone),
        ("예", DebugTone::Good)
    );
    assert_eq!(row(status, "로그").value, "멈춤 · 강제 다시 그리기 켬");

    fixture.hook = Some(StatsSnapshot {
        mouse_hook_installed: true,
        wheel_active: true,
        ..stats()
    });
    let mut inputs = fixture.inputs();
    inputs.omni_profile = OmniProfile::Immediate;
    let sections = debug_sections(&inputs);
    let status = &sections[0].rows;
    assert_eq!(
        row(status, "입력 모드").value,
        "휠 넘기기 · 마우스 감시 연결됨"
    );
    assert_eq!(row(status, "omni-key 방식").value, "바로");
    let foreground = row(status, "게임 전경");
    assert_eq!(
        (foreground.value.as_str(), foreground.tone),
        ("아니요", DebugTone::Normal)
    );
    assert_eq!(row(status, "로그").value, "읽는 중 · 강제 다시 그리기 끔");
}

#[test]
fn screen_and_last_detection_show_the_latest_context_and_outcome() {
    let mut fixture = Fixture::empty();
    let sections = debug_sections(&fixture.inputs());
    assert_eq!(row(&sections[1].rows, "게임 화면").value, "—");
    assert_eq!(row(&sections[1].rows, "마지막 감지").value, "—");

    fixture.screen = Some(CaptureContext {
        method: CaptureMethod::GraphicsCapture,
        hdr: false,
        client_size: (3840, 2160),
        scale: 1.5,
    });
    let at_ms_of_day = (21 * 3600 + 13 * 60 + 58) * 1000 + 204;
    let detect = |outcome| LastDetect {
        at_ms_of_day,
        outcome,
    };
    let expected = [
        (DetectOutcome::List("상인".into()), "21:13:58.204 · 상인"),
        (DetectOutcome::NotFound, "21:13:58.204 · 감지 실패"),
        (
            DetectOutcome::NeedsCalibration(vec!["상인".into(), "보관함".into()]),
            "21:13:58.204 · 보정 필요: 상인, 보관함",
        ),
        (DetectOutcome::CaptureError, "21:13:58.204 · 캡처 오류"),
    ];
    for (outcome, text) in expected {
        fixture.last_detect = Some(detect(outcome));
        let sections = debug_sections(&fixture.inputs());
        assert_eq!(
            row(&sections[1].rows, "게임 화면").value,
            "3840×2160 · 150% · SDR · GraphicsCapture"
        );
        assert_eq!(row(&sections[1].rows, "마지막 감지").value, text);
    }
    fixture.screen = Some(CaptureContext {
        method: CaptureMethod::PrintWindow,
        hdr: true,
        client_size: (1920, 1080),
        scale: 1.0,
    });
    let sections = debug_sections(&fixture.inputs());
    assert_eq!(
        row(&sections[1].rows, "게임 화면").value,
        "1920×1080 · 100% · HDR · PrintWindow"
    );
}

#[test]
fn progress_rows_show_values_or_a_dash_and_the_game_log_time() {
    let mut fixture = Fixture::empty();
    fixture.area = Some("1_2_town".into());
    let mut inputs = fixture.inputs();
    inputs.target_area = Some("1_2_4");
    inputs.last_log_line = Some(LogTime {
        year: 2026,
        month: 10,
        day: 3,
        hour: 21,
        minute: 13,
        second: 40,
    });
    let sections = debug_sections(&inputs);
    let progress = &sections[2].rows;
    assert_eq!(row(progress, "지역").value, "1_2_town");
    assert_eq!(row(progress, "단계").value, "a1-001 / 최대 a1-003");
    assert_eq!(row(progress, "목표 지역").value, "1_2_4");
    assert_eq!(row(progress, "경로 밖").value, "—");
    assert_eq!(row(progress, "마지막 로그 줄").value, "21:13:40");

    let fixture = Fixture::empty();
    let sections = debug_sections(&fixture.inputs());
    let progress = &sections[2].rows;
    assert_eq!(row(progress, "지역").value, "—");
    assert_eq!(row(progress, "마지막 로그 줄").value, "—");
}

#[test]
fn recent_inputs_list_the_newest_twenty_with_readable_cells() {
    let mut fixture = Fixture::empty();
    for time in 0..25 {
        fixture.records.push_back(record(time));
    }
    fixture.records.push_back(InputRecord {
        time: 100,
        index: 0x3A,
        pressed: false,
        injected: false,
        consumed: true,
        action: Some(Action {
            key: ActionKey::GuidePrev,
            phase: ActionPhase::Release,
        }),
    });
    fixture.records.push_back(InputRecord {
        time: 101,
        index: 0x3E,
        pressed: true,
        injected: false,
        consumed: true,
        action: Some(Action {
            key: ActionKey::Omni,
            phase: ActionPhase::Long,
        }),
    });
    let mut inputs = fixture.inputs();
    inputs.clock = DebugClock {
        ms_of_day: 10 * 3_600_000,
        tick: 101,
    };
    let table = recent_inputs(&inputs);
    assert_eq!(table.rows.len(), 20);
    assert_eq!(
        table.rows[0],
        ["10:00:00.000", "F4", "누름", "예", "Omni (Long)"]
    );
    assert_eq!(
        table.rows[1],
        ["09:59:59.999", "CapsLock", "뗌", "예", "GuidePrev"]
    );
    assert_eq!(table.rows[2][3..], ["아니요", "—"]);
    // 20번째 줄은 시각 7(총 27개 중 최신 20개)이다.
    assert_eq!(table.rows[19][0], time_of_day_label(inputs.clock, 7));
    assert_eq!(fixture.records.len(), 27);
}

#[test]
fn input_time_is_the_clock_minus_the_age_in_ticks() {
    let clock = DebugClock {
        ms_of_day: 36_000_500,
        tick: 5_000,
    };
    assert_eq!(time_of_day_label(clock, 5_000), "10:00:00.500");
    assert_eq!(time_of_day_label(clock, 4_000), "09:59:59.500");
    // 32비트 tick이 한 바퀴 돈 뒤: 기록은 u32 끝 근처, 지금은 5 ms.
    let wrapped = DebugClock {
        ms_of_day: 36_000_500,
        tick: 5,
    };
    assert_eq!(
        time_of_day_label(wrapped, u32::MAX - 994),
        "09:59:59.500",
        "1000 ms 전"
    );
    // 자정 직후에 본 직전 입력은 전날 밤 시각이다.
    let after_midnight = DebugClock {
        ms_of_day: 200,
        tick: 10_000,
    };
    assert_eq!(time_of_day_label(after_midnight, 9_000), "23:59:59.200");
    // 25시간 전 기록은 1시간 전과 같은 24시간 시계 시각이다.
    let long_ago = DebugClock {
        ms_of_day: 1_000,
        tick: 90_000_000,
    };
    assert_eq!(time_of_day_label(long_ago, 0), "23:00:01.000");
}

#[test]
fn game_log_time_shows_hours_minutes_seconds() {
    let time = LogTime {
        year: 2026,
        month: 1,
        day: 2,
        hour: 5,
        minute: 3,
        second: 9,
    };
    assert_eq!(log_time_label(time), "05:03:09");
}

#[test]
fn mono_font_is_the_first_installed_candidate() {
    use exile_app::ui::debug_sections::mono_family;
    assert_eq!(mono_family(|_| true), Some("Consolas"));
    assert_eq!(
        mono_family(|name| name == "Courier New"),
        Some("Courier New")
    );
    assert_eq!(mono_family(|_| false), None);
}

fn context(hdr: bool) -> CaptureContext {
    CaptureContext {
        method: CaptureMethod::GraphicsCapture,
        hdr,
        client_size: (1920, 1080),
        scale: 1.5,
    }
}

fn search(lists: &[(&str, &str)]) -> exile_core::search_strings::SearchStrings {
    use exile_core::search_strings::{List, SearchStrings};
    SearchStrings {
        lists: lists
            .iter()
            .map(|(id, name)| List {
                id: (*id).into(),
                name: (*name).into(),
                entries: Vec::new(),
            })
            .collect(),
    }
}

fn omni_press(
    menu: &mut exile_app::omni::MenuState,
    search: &exile_core::search_strings::SearchStrings,
    context: Result<CaptureContext, String>,
    templates: &exile_app::omni::TemplateCache,
) -> exile_app::omni::MenuEffect {
    use exile_app::omni::Fallback;
    let id = menu.begin_omni(0, OmniProfile::Immediate, 0, Fallback::Search, None);
    assert!(menu.prepare_detection(context, search, templates).is_none());
    assert!(menu.omni_copy(id, 0, None));
    menu.omni_effect(
        0,
        |_| Err(NotParsed::NotItem),
        search,
        || panic!("캡처가 없으면 맥락을 다시 읽지 않는다"),
        templates,
    )
}

fn template_for(id: &str, context: CaptureContext) -> exile_app::omni::TemplateCache {
    use exile_app::calibration_store::Template;
    use exile_core::{
        detect::{CalibrationEntry, Image},
        state::RectJson,
    };
    let entry = CalibrationEntry {
        id: id.into(),
        rect: RectJson {
            x: 1,
            y: 1,
            width: 2,
            height: 1,
        },
        context,
        saved_at: "2026-11-17T01:02:03Z".into(),
    };
    let image = Image::new(2, 1, vec![1; 8]).unwrap();
    exile_app::omni::cache_templates([(id.to_owned(), vec![Ok(Template { entry, image })])].into())
}

#[test]
fn omni_press_without_calibration_records_failure_and_the_screen_context() {
    use exile_app::omni::{MenuState, TemplateCache};
    let mut menu = MenuState::default();
    let search = search(&[("vendor", "상인")]);
    omni_press(
        &mut menu,
        &search,
        Ok(context(false)),
        &TemplateCache::default(),
    );
    assert_eq!(menu.last_context, Some(context(false)));
    assert_eq!(menu.take_detect_outcome(), Some(DetectOutcome::NotFound));
    assert_eq!(menu.take_detect_outcome(), None, "한 번만 가져간다");

    // 보정은 있으나 지금 맥락에서 쓸 수 없으면 그 목록 이름을 남긴다.
    let stale = template_for("vendor", context(true));
    menu.open = None; // 두 번째 누름이 목록을 닫는 대신 감지하도록 닫아 둔다.
    omni_press(&mut menu, &search, Ok(context(false)), &stale);
    assert_eq!(
        menu.take_detect_outcome(),
        Some(DetectOutcome::NeedsCalibration(vec!["상인".into()]))
    );
}

#[test]
fn failed_context_lookup_keeps_the_last_context_and_records_a_capture_error() {
    use exile_app::omni::{MenuState, TemplateCache};
    let mut menu = MenuState::default();
    let search = search(&[("vendor", "상인")]);
    let templates = TemplateCache::default();
    omni_press(&mut menu, &search, Ok(context(true)), &templates);
    menu.take_detect_outcome();
    menu.open = None;
    omni_press(
        &mut menu,
        &search,
        Err("HDR 상태 알 수 없음".into()),
        &templates,
    );
    assert_eq!(menu.last_context, Some(context(true)));
    assert_eq!(
        menu.take_detect_outcome(),
        Some(DetectOutcome::CaptureError)
    );
}

#[test]
fn completed_detection_records_the_list_name_or_the_capture_error() {
    use exile_app::{
        capture_worker::CaptureResult,
        omni::{Fallback, MenuState},
    };
    let search = search(&[("vendor", "상인")]);
    let templates = template_for("vendor", context(false));
    let mut menu = MenuState::default();
    let mut complete = |result| {
        let id = menu.begin_omni(0, OmniProfile::Immediate, 0, Fallback::Search, None);
        assert!(
            menu.prepare_detection(Ok(context(false)), &search, &templates)
                .is_some()
        );
        assert!(menu.omni_copy(id, 0, None));
        assert!(menu.complete_capture(id, 0, result));
        menu.omni_effect(
            0,
            |_| Err(NotParsed::NotItem),
            &search,
            || Ok(context(false)),
            &templates,
        );
        menu.take_detect_outcome()
    };
    assert_eq!(
        complete(CaptureResult::Detected {
            list_id: "vendor".into()
        }),
        Some(DetectOutcome::List("상인".into()))
    );
    assert_eq!(
        complete(CaptureResult::NoMatch),
        Some(DetectOutcome::NotFound)
    );
    // 오류 문구(경로 등)는 남기지 않는다.
    assert_eq!(
        complete(CaptureResult::Error("C:\\Users\\누군가\\x".into())),
        Some(DetectOutcome::CaptureError)
    );
}

#[test]
fn result_for_a_changed_screen_is_not_recorded_as_a_detection() {
    use exile_app::{
        capture_worker::CaptureResult,
        omni::{Fallback, MenuState, TemplateCache},
    };
    let search = search(&[("vendor", "상인")]);
    // 요청 때(SDR)의 보정만 있고 지금(HDR)은 없다.
    let templates = template_for("vendor", context(false));
    let mut menu = MenuState::default();
    let id = menu.begin_omni(0, OmniProfile::Immediate, 0, Fallback::Search, None);
    assert!(
        menu.prepare_detection(Ok(context(false)), &search, &templates)
            .is_some()
    );
    assert!(menu.complete_capture(
        id,
        0,
        CaptureResult::Detected {
            list_id: "vendor".into()
        },
    ));
    assert!(menu.omni_copy(id, 0, None));
    menu.omni_effect(
        0,
        |_| Err(NotParsed::NotItem),
        &search,
        || Ok(context(true)),
        &templates,
    );
    assert_eq!(menu.last_context, Some(context(true)));
    assert_eq!(
        menu.take_detect_outcome(),
        Some(DetectOutcome::NeedsCalibration(vec!["상인".into()])),
        "옛 맥락의 `감지됨`이 최신 결과로 남지 않는다"
    );
    // 쓸 수 없게 된 목록이 없으면 아무 결과도 남기지 않는다.
    let mut menu = MenuState::default();
    let id = menu.begin_omni(0, OmniProfile::Immediate, 0, Fallback::Search, None);
    assert!(
        menu.prepare_detection(Ok(context(false)), &search, &templates)
            .is_some()
    );
    assert!(menu.complete_capture(id, 0, CaptureResult::NoMatch,));
    assert!(menu.omni_copy(id, 0, None));
    menu.omni_effect(
        0,
        |_| Err(NotParsed::NotItem),
        &search,
        || Ok(context(true)),
        &TemplateCache::default(),
    );
    assert_eq!(menu.take_detect_outcome(), None);
    assert_eq!(menu.last_context, Some(context(true)));
}

#[test]
fn debug_state_stamps_the_detection_when_it_is_applied() {
    use exile_app::ui::DebugState;
    let mut debug = DebugState::default();
    assert!(!debug.record_detect(None, None, 5));
    assert!(debug.record_detect(Some(context(false)), None, 5));
    assert!(
        !debug.record_detect(Some(context(false)), None, 6),
        "같은 맥락"
    );
    assert_eq!(debug.last_detect, None);
    let at = (21 * 3600 + 13 * 60 + 58) * 1000 + 204;
    assert!(debug.record_detect(None, Some(DetectOutcome::NotFound), at));
    assert_eq!(
        debug.last_detect,
        Some(LastDetect {
            at_ms_of_day: at,
            outcome: DetectOutcome::NotFound
        })
    );
    assert_eq!(
        debug.capture_context,
        Some(context(false)),
        "결과만 와도 맥락은 남는다"
    );

    let hook = None;
    let inputs = DebugInputs {
        hook,
        key_start_error: None,
        game_foreground: true,
        log_paused: false,
        force_redraw: false,
        omni_profile: OmniProfile::Immediate,
        screen: debug.capture_context.as_ref(),
        last_detect: debug.last_detect.as_ref(),
        area: None,
        step: "a",
        max_step: "a",
        target_area: None,
        off_route: None,
        last_log_line: debug.last_log_line,
        records: &debug.records,
        clock: DebugClock {
            ms_of_day: 0,
            tick: 0,
        },
        key_name,
    };
    let sections = debug_sections(&inputs);
    assert_eq!(
        row(&sections[1].rows, "마지막 감지").value,
        "21:13:58.204 · 감지 실패"
    );
    assert_eq!(
        row(&sections[1].rows, "게임 화면").value,
        "1920×1080 · 150% · SDR · GraphicsCapture"
    );
}

fn guide(text: &str) -> exile_core::guide::Guide {
    use exile_core::guide::{Guide, parse_file};
    let source = format!(
        "[meta]\nformat_version=2\nact=1\ndatapack_min=\"3.29\"\n[[section]]\nid=\"test\"\n[[section.step]]\nid=\"s1\"\ntext=\"{text}\"\n"
    );
    Guide::new(vec![parse_file(Path::new("act-1.toml"), &source).unwrap()])
}

#[test]
fn panel_height_fits_the_content_and_stops_growing_at_twenty_inputs() {
    use exile_app::{
        session::Session,
        slots::SlotBank,
        ui::{DebugPanel, DebugState, SessionModel, debug_panel::DebugPanelEvent, theme::Theme},
    };
    use exile_core::{datapack::DataPack, settings::Settings};
    use gpui::{AppContext, TestAppContext, px, size};
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures/datapack-mini");
    let pack = Arc::new(DataPack::load(&dir).unwrap());
    let guide = guide("짧은 문장");
    let bank = SlotBank::new(Default::default(), 1, &pack, &guide).unwrap();
    let session = Session::new(pack, guide, bank, &Settings::default()).unwrap();
    let mut app = TestAppContext::single();
    app.update(|cx| {
        cx.set_global(Theme {
            font_family: "Malgun Gothic".into(),
            font_size: 14,
        })
    });
    let model = app.new(|_| SessionModel {
        session,
        debug: DebugState::default(),
        force_redraw: false,
    });
    let heights = Rc::new(RefCell::new(Vec::new()));
    let sink = heights.clone();
    let (_, cx) = app.add_window_view(|_, cx| {
        cx.subscribe(&cx.entity(), move |_, _, event: &DebugPanelEvent, _| {
            let DebugPanelEvent::ContentHeight(height) = *event;
            sink.borrow_mut().push(height);
        })
        .detach();
        DebugPanel::new(model.clone(), cx)
    });
    cx.simulate_scale_factor_change(1.5);
    cx.simulate_resize(size(px(640.), px(20.)));
    cx.run_until_parked();
    let empty = *heights.borrow().last().expect("내용 높이를 알린다");
    assert!(empty > 60, "세 묶음과 표 머리글은 보인다: {empty}");

    let push = |cx: &mut gpui::VisualTestContext, count: u32| {
        model.update(cx, |model, cx| {
            for time in 0..count {
                model.debug.push_record(record(time));
            }
            cx.notify();
        });
        cx.run_until_parked();
    };
    push(cx, 10);
    let ten = *heights.borrow().last().unwrap();
    assert!(
        ten > empty + 10 * 10,
        "줄마다 높이가 는다: {empty} -> {ten}"
    );
    push(cx, 10);
    let twenty = *heights.borrow().last().unwrap();
    assert!(twenty > ten);
    let events = heights.borrow().len();
    push(cx, 5);
    assert_eq!(
        heights.borrow().len(),
        events,
        "스무 줄이 넘어도 높이는 그대로다"
    );
}
