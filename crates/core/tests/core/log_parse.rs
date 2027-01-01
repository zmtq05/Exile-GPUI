use exile_core::ids::AreaId;
use exile_core::log::{LogEvent, LogTime, parse_line, parse_log_time};

const AREA: &str = "2026/10/03 19:11:46 14544687 1186a8a3 [DEBUG Client 6768] Generating level 45 area \"2_6_2\" with seed 1839173563";
const WEB: &str = "2026/10/03 19:10:46 14484312 587ddd6f [INFO Client 6768] Web root: https://poe.gdn.gamecdn.net/live/patch/3.29.3.3/";
const BACKUP: &str = "2026/10/03 19:10:46 14484312 587ddd6e [INFO Client 6768] Backup Web root: https://poe.gdn.gamecdn.net/live/patch/3.29.3.3";
const LEVEL: &str = "2026/10/30 05:03:00 216697953 cffb065b [INFO Client 7616] : 가짜이름(레인저) 님이 2레벨이 되었습니다.";

#[test]
fn three_events() {
    assert_eq!(
        parse_line(AREA),
        Some(LogEvent::AreaGenerated {
            level: 45,
            area: AreaId("2_6_2".into()),
            seed: Some(1839173563),
        })
    );
    assert_eq!(
        parse_line(WEB),
        Some(LogEvent::WebRoot {
            patch: "3.29.3.3".into()
        })
    );
    assert_eq!(
        parse_line(LEVEL),
        Some(LogEvent::LevelUp {
            character: "가짜이름".into(),
            level: 2
        })
    );
}

#[test]
fn log_prefix_uses_first_complete_bracket_delimiter() {
    for ending in ["", "\n", "\r\n"] {
        let line = format!("[합성]앞] : 가상의 회랑에 진입했습니다.{ending}");
        assert_eq!(
            parse_line(&line),
            Some(LogEvent::AreaEntered {
                name: "가상의 회랑".to_owned(),
            })
        );
    }
    assert!(parse_line("[합성]공백없는내용").is_none());
}

#[test]
fn dialogue_search_respects_speaker_byte_limit_and_multibyte_text() {
    let exact = format!("{}abcd", "가".repeat(20));
    let line = format!("[합성] {exact}: 문장…\r\n");
    assert_eq!(
        parse_line(&line),
        Some(LogEvent::NpcDialogue { speaker: exact })
    );

    let over = format!("{}ab", "가".repeat(21));
    assert!(parse_line(&format!("[합성] {over}: 대화")).is_none());
    assert!(parse_line(&format!("[합성] {}", "가".repeat(23))).is_none());
    assert_eq!(
        parse_line("[합성] Synthetic: 뒤의 표식] 과 다른: 내용"),
        Some(LogEvent::NpcDialogue {
            speaker: "Synthetic".to_owned()
        })
    );
}

#[test]
fn area_generation_does_not_require_a_numeric_seed() {
    for (suffix, seed) in [
        ("", None),
        (" with seed 42", Some(42)),
        (" with seed 18446744073709551615 ready", Some(u64::MAX)),
        (" with seed 18446744073709551616", None),
        (" with seed 42x", None),
        (" with seed unavailable", None),
        (" (instance ready)", None),
    ] {
        let line = format!("[DEBUG Client 1] Generating level 6 area \"TrialArea\"{suffix}");
        assert_eq!(
            parse_line(&line),
            Some(LogEvent::AreaGenerated {
                level: 6,
                area: AreaId("TrialArea".to_owned()),
                seed,
            }),
        );
    }
}

#[test]
fn login_connection_requires_the_login_server_as_the_target() {
    assert!(parse_line("[INFO Client 1] Connected to test.login.invalid in 5ms.").is_some());
    for message in [
        "Connected to test.game.invalid in 5ms.",
        "Connected to test.game.invalid via test.login.invalid",
        "#가상 화자: Connected to test.login.invalid in 5ms.",
    ] {
        assert_eq!(parse_line(&format!("[INFO Client 1] {message}")), None);
    }
    assert_eq!(
        parse_line("[INFO Client 1] 가상 화자: Connected to test.login.invalid in 5ms."),
        Some(LogEvent::NpcDialogue {
            speaker: "가상 화자".into(),
        })
    );
}

#[test]
fn web_root_accepts_only_patch_versions() {
    for patch in ["3.29", "3.25.3", "3.25.3b", "0.4.2.1", "1.0.0.3.3"] {
        assert_eq!(
            parse_line(&WEB.replace("3.29.3.3", patch)),
            Some(LogEvent::WebRoot {
                patch: patch.into()
            })
        );
    }
    for invalid in [
        "host/patch/private",
        "host/patch/3.25.3?key=secret",
        "host/patch/3.25.3#private",
        "user:secret@host/patch/3.25.3",
        "host/dispatch/3.25.3",
        "host/patch/3",
        "host/patch/3..2",
        "host/patch/3.4294967296",
        "host/patch/3.25.3beta",
        "host/patch/3.25.3/private",
    ] {
        let line = format!("[INFO Client 1] Web root: https://{invalid}");
        assert_eq!(parse_line(&line), None, "{invalid}");
    }
}

#[test]
fn web_root_preserves_poe2_patch_version() {
    let line = "[INFO Client 1] Web root: https://example.invalid/production/patch/1.0.0.3.3/";
    assert_eq!(
        parse_line(line),
        Some(LogEvent::WebRoot {
            patch: "1.0.0.3.3".to_owned(),
        }),
    );
}

#[test]
fn ignores_others() {
    assert!(!matches!(
        parse_line(BACKUP),
        Some(LogEvent::WebRoot { .. })
    ));
    assert_eq!(
        parse_line(
            "2026/10/30 05:03:00 1 a [INFO Client 1] #가짜: Generating level 1 area \"1_1_1\" with seed 1"
        ),
        None
    );
    assert_eq!(
        parse_line("2026/10/30 05:03:00 1 a [INFO Client 1] : 가짜이름 님이 지역에 들어왔습니다."),
        None
    );
    assert_eq!(
        parse_line("2026/10/30 05:03:00 1 a [INFO Client 1] @From 가짜: 안녕"),
        None
    );
}

#[test]
fn entered_area_requires_the_local_system_message() {
    assert_eq!(
        parse_line("[INFO Client 1] : 가상의 회랑에 진입했습니다.\r\n"),
        Some(LogEvent::AreaEntered {
            name: "가상의 회랑".to_owned(),
        })
    );
    for message in [
        "* (안내) : 가짜이름 님이 첫 번째로 가상의 회랑에 진입했습니다!",
        ": 가상의 회랑에 진입했습니다. (안내)",
    ] {
        assert!(!matches!(
            parse_line(&format!("[INFO Client 1] {message}")),
            Some(LogEvent::AreaEntered { .. })
        ));
    }
}

#[test]
fn player_death_keeps_the_name_for_both_kakao_messages() {
    for message in ["사망했습니다.", "스스로 목숨을 끊었습니다."] {
        for ending in ["", "\n", "\r\n"] {
            let event = parse_line(&format!(
                "[INFO Client 1] : 가짜인물 님이 {message}{ending}"
            ));
            assert_eq!(
                event,
                Some(LogEvent::PlayerDeath {
                    character: "가짜인물".into()
                })
            );
            assert!(!format!("{event:?}").contains("가짜인물"));
        }
    }
}

#[test]
fn player_death_requires_the_entire_local_system_message() {
    for message in [
        "가짜접두사 : 가짜인물 님이 사망했습니다.",
        ": 가짜인물 님이 사망했습니다. 가짜접미사",
        ":  님이 사망했습니다.",
        ":  님이 스스로 목숨을 끊었습니다.",
        "가짜접두사 : 가짜인물 님이 스스로 목숨을 끊었습니다.",
        ": 가짜인물 님이 사망했습니다",
    ] {
        assert!(!matches!(
            parse_line(&format!("[INFO Client 1] {message}")),
            Some(LogEvent::PlayerDeath { .. })
        ));
    }
    assert!(matches!(parse_line(LEVEL), Some(LogEvent::LevelUp { .. })));
    assert_eq!(
        parse_line("[INFO Client 1] : 가짜맵에 진입했습니다."),
        Some(LogEvent::AreaEntered {
            name: "가짜맵".to_owned(),
        })
    );
}

#[test]
fn hex_id_and_date_do_not_matter() {
    let swapped = AREA.replace(
        "2026/10/03 19:11:46 14544687 1186a8a3",
        "2025/01/01 00:00:00 1 ffffffff",
    );
    assert_eq!(parse_line(&swapped), parse_line(AREA));
    assert_eq!(parse_line(&format!("{AREA}\r")), parse_line(AREA));
}

#[test]
fn anonymized_scene_parses() {
    let scene = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/logs/act1_scene.txt"
    ))
    .expect("anonymized act 1 scene fixture");
    let mut first_area = None;
    for (index, line) in scene.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let event = parse_line(line).unwrap_or_else(|| panic!("unparsed scene line {}", index + 1));
        if let LogEvent::AreaGenerated { area, .. } = event {
            first_area.get_or_insert(area);
        }
    }
    assert_eq!(first_area, Some(AreaId("1_1_1".into())));
}

fn time(year: u16, month: u8, day: u8, hour: u8, minute: u8, second: u8) -> LogTime {
    LogTime {
        year,
        month,
        day,
        hour,
        minute,
        second,
    }
}

#[test]
fn game_time_comes_from_every_line_not_only_events() {
    assert_eq!(parse_log_time(AREA), Some(time(2026, 10, 3, 19, 11, 46)));
    assert_eq!(parse_log_time(LEVEL), Some(time(2026, 10, 30, 5, 3, 0)));
    let synthetic = "2026/10/30 23:59:58 1 a [INFO Client 1] 합성 줄\r\n";
    assert_eq!(parse_line(synthetic), None);
    assert_eq!(
        parse_log_time(synthetic),
        Some(time(2026, 10, 30, 23, 59, 58))
    );
}

#[test]
fn game_time_rejects_lines_without_a_valid_prefix() {
    for line in [
        "",
        "[test] Generating level 2 area \"x\" with seed 1",
        "2026/10/30 05:03",
        "2026-10-30 05:03:00 1 a [INFO Client 1] x",
        "2026/13/30 05:03:00 1 a [INFO Client 1] x",
        "2026/10/32 05:03:00 1 a [INFO Client 1] x",
        "2026/10/30 24:03:00 1 a [INFO Client 1] x",
        "2026/10/30 05:60:00 1 a [INFO Client 1] x",
        "2026/10/30 05:03:60 1 a [INFO Client 1] x",
        "2026/10/30 05:03:001 a [INFO Client 1] x",
        "2026/10/30 05:03:0é 1 a [INFO Client 1] x",
    ] {
        assert_eq!(parse_log_time(line), None, "{line:?}");
    }
}

pub(super) fn synthetic_events(poe2: bool) -> [(String, LogEvent); 4] {
    let (patch, area) = if poe2 {
        ("1.0.0.3.3", "G1_1")
    } else {
        ("3.29.3.4", "1_1_1")
    };
    [
        (
            format!("[INFO Client 1] Web root: https://example.invalid/live/patch/{patch}/"),
            LogEvent::WebRoot {
                patch: patch.into(),
            },
        ),
        (
            format!("[DEBUG Client 1] Generating level 6 area \"{area}\" with seed 42"),
            LogEvent::AreaGenerated {
                level: 6,
                area: area.into(),
                seed: Some(42),
            },
        ),
        (
            "[INFO Client 1] : 한글😀 회랑에 진입했습니다.".into(),
            LogEvent::AreaEntered {
                name: "한글😀 회랑".into(),
            },
        ),
        (
            "[INFO Client 1] : 합성인물(레인저) 님이 7레벨이 되었습니다.".into(),
            LogEvent::LevelUp {
                character: "합성인물".into(),
                level: 7,
            },
        ),
    ]
}

#[test]
fn synthetic_event_payloads_survive_mixed_endings() {
    for (case, poe2) in [false, true].into_iter().enumerate() {
        for (step, (line, expected)) in synthetic_events(poe2).into_iter().enumerate() {
            for end in ["", "\n", "\r\n"] {
                assert_eq!(
                    parse_line(&format!("{line}{end}")),
                    Some(expected.clone()),
                    "case={case} step={step}"
                );
            }
        }
    }
}

#[test]
fn npc_dialogue_falls_back_and_redacts_speaker() {
    for speaker in [
        "Gwennen, the Gambler",
        "Gravicius Reborn",
        "West Fixture",
        "가상 화자",
    ] {
        let event = parse_line(&format!("[synthetic] {speaker}: Example: text\r\n")).unwrap();
        assert_eq!(
            event,
            LogEvent::NpcDialogue {
                speaker: speaker.into()
            }
        );
        assert!(!format!("{event:?}").contains(speaker));
    }
    for prefix in ['#', '@', '$', '%', '&', '[', '<', ':', '0', '１'] {
        assert_eq!(
            parse_line(&format!("[synthetic] {prefix}Fixture: Text")),
            None
        );
    }
    for speaker in ["", "Fixture\tNPC", "Fixture\nNPC", &"한".repeat(22)] {
        assert_eq!(parse_line(&format!("[synthetic] {speaker}: Text")), None);
    }
    let boundary = "A".repeat(64);
    assert!(matches!(
        parse_line(&format!("[synthetic] {boundary}: Text")),
        Some(LogEvent::NpcDialogue { .. })
    ));
}

#[test]
fn generic_reward_notices_read_every_stat_alias() {
    use exile_core::permanent_bonuses::RewardKind::*;
    let aliases = [
        ("passive skill point", "패시브 스킬 포인트", PassivePoint),
        ("passive skill points", "패시브 스킬 포인트", PassivePoint),
        (
            "weapon set passive skill point",
            "무기 세트 패시브 스킬 포인트",
            WeaponSetPoint,
        ),
        (
            "weapon set passive skill points",
            "무기 세트 패시브 스킬 포인트",
            WeaponSetPoint,
        ),
        ("Spirit", "정신력", Spirit),
        ("Strength", "힘", Strength),
        ("Dexterity", "민첩", Dexterity),
        ("Intelligence", "지능", Intelligence),
        ("Cold Resistance", "냉기 저항", ColdResistance),
        ("Fire Resistance", "화염 저항", FireResistance),
        ("Lightning Resistance", "번개 저항", LightningResistance),
        (
            "all Elemental Resistances",
            "모든 원소 저항",
            ElementalResistance,
        ),
        ("increased maximum Life", "최대 생명력", MaximumLife),
        ("increased maximum Mana", "최대 마나", MaximumMana),
        ("Charm Slot", "호신부 슬롯", CharmSlot),
        ("Charm Slots", "호신부 슬롯", CharmSlot),
        (
            "increased Charm Charges gained",
            "호신부 충전량",
            CharmCharges,
        ),
        (
            "increased Charm Effect Duration",
            "호신부 효과 지속시간",
            CharmDuration,
        ),
        ("increased Stun Threshold", "기절 한계치", StunThreshold),
        (
            "increased Elemental Ailment Threshold",
            "원소 상태 이상 한계치",
            AilmentThreshold,
        ),
        (
            "increased Mana Regeneration Rate",
            "마나 재생 속도",
            ManaRegeneration,
        ),
        ("increased Armour", "방어력", Armour),
        ("increased Flask Recovery", "플라스크 회복량", FlaskRecovery),
        (
            "increased Life Recovery from Flasks",
            "플라스크로 얻는 생명력 회복량",
            LifeFlaskRecovery,
        ),
        (
            "increased Mana Recovery from Flasks",
            "플라스크로 얻는 마나 회복량",
            ManaFlaskRecovery,
        ),
    ];
    for (english, korean, kind) in aliases {
        let event = |gained| {
            Some(LogEvent::PermanentReward {
                character: None,
                kind,
                delta: 12,
                gained,
            })
        };
        for (verb, gained) in [("gained", true), ("lost", false)] {
            let line = format!("[synthetic] : You have {verb} +12% {english}.");
            assert_eq!(parse_line(&line), event(gained), "{line}");
        }
        for particle in ["을", "를"] {
            for (verb, gained) in [("획득했습니다", true), ("잃었습니다", false)] {
                let line = format!("[synthetic] : 12 {korean}{particle} {verb}.");
                assert_eq!(parse_line(&line), event(gained), "{line}");
            }
        }
    }
}

#[test]
fn generic_reward_notices_reject_zero_unknown_or_unnumbered_rewards() {
    for message in [
        "You have gained 0 Spirit.",
        "You have gained 12 Example Stat.",
        "You have gained Spirit.",
        "You have gained twelve Spirit.",
        "You have found 12 Spirit.",
        "12 예시 능력치를 획득했습니다.",
        "12 정신력을 얻었습니다.",
    ] {
        assert_eq!(
            parse_line(&format!("[synthetic] : {message}")),
            None,
            "{message}"
        );
    }
}

#[test]
fn map_event_lines_become_events_without_their_text() {
    use exile_core::map_events::{GRAFTBLOOD_MARKS, HIDEOUT_SPAWN_PREFIX, MERCENARY_GREETINGS};

    let header = "2026/01/01 00:00:00 1 00000000";
    assert_eq!(
        parse_line(&format!(
            "{header} [DEBUG Client 1] {HIDEOUT_SPAWN_PREFIX} SyntheticHideout"
        )),
        Some(LogEvent::HideoutSpawned)
    );
    assert_eq!(
        parse_line(&format!(
            "{header} [INFO Client 1] Example, the Bardiyan: {}",
            MERCENARY_GREETINGS[0]
        )),
        Some(LogEvent::InfamousMercenary)
    );
    assert_eq!(
        parse_line(&format!(
            "{header} [INFO Client 1] Example: {}",
            MERCENARY_GREETINGS[0]
        )),
        Some(LogEvent::NpcDialogue {
            speaker: "Example".into()
        })
    );
    assert_eq!(
        parse_line(&format!(
            "{header} [INFO Client 1] : Your {} are almost full.",
            GRAFTBLOOD_MARKS[0]
        )),
        Some(LogEvent::GraftbloodWarning)
    );
    for chat in ["#", "@", "%", "&", "$", "[", "<"] {
        let line = format!(
            "{header} [INFO Client 1] {chat}Example: {}",
            GRAFTBLOOD_MARKS[0]
        );
        assert_eq!(parse_line(&line), None, "{line}");
    }
}

/// 카카오 클라이언트의 문구는 게임 데이터 표(3.30.0.9.2)의 한국어 값이다. 이름은 합성했다.
#[test]
fn korean_infamous_mercenary_needs_a_house_title_and_a_first_greeting() {
    for (speaker, greeting) in [
        (
            "견본 - 사이악산의 딸",
            "나는 사이악산 가문의 일원이다. 그 정도면 충분히 경고가 됐겠지.",
        ),
        ("견본 - 사이악산 태생", "네게 승산 따위 없어."),
        (
            "견본 - 케이타의 사슬 파괴자",
            "날 사슬로 묶은 자들은 전부 죽였다. 넌 그보다 약해.",
        ),
        (
            "견본 - 아자디의 사형 집행자",
            "온 길로 돌아가라. 마지막 경고야.",
        ),
        (
            "견본 - 바르디야의 장미",
            "다음 행동은... 아주 신중하게 선택해라.",
        ),
        ("견본 - 바르디야 태생", "첫인상은 한 번뿐이지. 망치지 마라."),
    ] {
        let line = |speaker: &str, text: &str| format!("[합성] {speaker}: {text}");
        assert_eq!(
            parse_line(&line(speaker, greeting)),
            Some(LogEvent::InfamousMercenary),
            "{speaker}"
        );
        for (speaker, text) in [
            (speaker, "합성 대사입니다."),
            // 평범한 용병도 같은 인사를 한다. 가문 이름만 붙은 칭호는 악명 높은 용병이 아니다.
            ("견본 - 자유를 찾은 자", greeting),
            ("견본 - 아자디 가문", greeting),
            ("견본 - 바르디야 가문", greeting),
        ] {
            assert_eq!(
                parse_line(&line(speaker, text)),
                Some(LogEvent::NpcDialogue {
                    speaker: speaker.to_owned()
                }),
                "{speaker}"
            );
        }
    }
}

#[test]
fn kakao_infamous_speakers_require_a_greeting() {
    for speaker in [
        "트라셀 - 아자디의 가학자",
        "드라즈고르 - 케이타의 집행자",
        "타타니아 - 사이악산 태생",
    ] {
        let line = format!("[합성] {speaker}: 진격해라. 난 준비됐다.");
        assert_eq!(parse_line(&line), Some(LogEvent::InfamousMercenary));
    }
}

#[test]
fn hiveblood_warnings_are_read_with_and_without_markup() {
    for text in [
        "<brequelwarning>{장착한 기생체가 거의 가득 참!}",
        "<brequelwarning>{장착 중인 기생체가 가득 찼으므로 피를 더 획득할 수 없습니다.}",
        "저장된 벌레집 피가 거의 한도에 도달했습니다!",
        "<brequelwarning>{저장된 벌레집 피가 거의 한도에 도달했습니다!}",
        "벌레집 피를 더 저장할 수 없습니다! 기원의 나무로 가서 벌레집 피를 소모하십시오.",
        "Stored Hiveblood is almost at the maximum!",
        "Cannot store any more Hiveblood! Go to the Genesis Tree to consume it.",
    ] {
        assert_eq!(
            parse_line(&format!("[합성] : {text}")),
            Some(LogEvent::GraftbloodWarning),
            "{text}"
        );
        assert_eq!(parse_line(&format!("[합성] #견본: {text}")), None, "{text}");
        assert_eq!(
            parse_line(&format!("[합성] Example: {text}")),
            Some(LogEvent::NpcDialogue {
                speaker: "Example".into()
            })
        );
    }
    assert_eq!(parse_line("[합성] : 총 벌레집 피: 100"), None);
    assert_eq!(parse_line("[합성] : <brequelwarning>{다른 안내}"), None);
}
