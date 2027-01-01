use std::collections::HashSet;

use exile_core::cheatsheets::{
    Highlight, RewardRank, RewardRanks, SheetTab, cell_rank, default_reward_ranks, filter_tab_rows,
    quick_filters, retain_typed_rows, reward_key, sheet,
};
use exile_core::typed_text::TypedText;

#[test]
fn all_tabs_expose_complete_tables_in_tab_order() {
    for (tab, label, minimum) in [
        (SheetTab::Betrayal, "배신", 15),
        (SheetTab::Incursion, "침공", 10),
        (SheetTab::VendorRecipes, "상인 레시피", 10),
        (SheetTab::HeistExpedition, "강탈 / 탐험", 13),
    ] {
        let table = sheet(tab);
        assert!(SheetTab::ALL.contains(&tab));
        assert_eq!(tab.label(), label);
        assert_eq!(table.tab, tab);
        assert!(!table.title.is_empty() && !table.summary.is_empty());
        assert!(table.rows.len() >= minimum);
        let mut names = HashSet::new();
        for row in table.rows {
            assert!(names.insert(row.name));
            assert!(!row.name.is_empty() && !row.subtitle.is_empty());
            assert!(!row.cells.is_empty());
            assert!(
                row.cells
                    .iter()
                    .all(|cell| !cell.header.is_empty() && !cell.text.is_empty())
            );
        }
    }
    assert_eq!(
        SheetTab::ALL,
        [
            SheetTab::Betrayal,
            SheetTab::Incursion,
            SheetTab::VendorRecipes,
            SheetTab::HeistExpedition
        ]
    );
}

#[test]
fn betrayal_summary_explains_rank_sharing_by_preset() {
    let summary = sheet(SheetTab::Betrayal).summary;
    assert!(summary.contains("현재 프리셋에 저장"));
    assert!(summary.contains("같은 프리셋"));
    assert!(summary.contains("모든 캐릭터가 공유"));
    assert!(!summary.contains("캐릭터별"));
}

#[test]
fn betrayal_recommends_at_least_one_of_four_divisions_per_member() {
    for row in sheet(SheetTab::Betrayal).rows {
        assert_eq!(
            row.cells.iter().map(|cell| cell.header).collect::<Vec<_>>(),
            ["수송", "방어", "연구", "개입"]
        );
        assert!(
            row.cells
                .iter()
                .any(|cell| cell.highlight == Highlight::High)
        );
    }
}

#[test]
fn filter_matches_names_subtitles_headers_and_cell_text_ignoring_case_and_space() {
    let tab = SheetTab::Betrayal;
    assert_eq!(
        filter_tab_rows(tab, false, Some(" 그라 비시 우스 "), None)[0].name,
        "그라비시우스"
    );
    assert_eq!(
        filter_tab_rows(tab, false, Some(" GrAv ICIuS "), None)[0].name,
        "그라비시우스"
    );
    assert_eq!(
        filter_tab_rows(tab, false, Some("GrA\u{3000}vI\tcIus"), None),
        filter_tab_rows(tab, false, Some("gravicius"), None)
    );
    let rows = &sheet(tab).rows;
    assert_eq!(
        filter_tab_rows(tab, false, Some(" 연 구 "), None).as_slice(),
        rows.iter().collect::<Vec<_>>()
    );
    assert_eq!(
        filter_tab_rows(tab, false, Some(" 완성\t세트 "), None)[0].name,
        "그라비시우스"
    );
    assert_eq!(
        filter_tab_rows(tab, false, Some("\n\t \u{3000}"), None).as_slice(),
        rows.iter().collect::<Vec<_>>()
    );
    assert!(filter_tab_rows(tab, false, Some("unexpected entry"), None).is_empty());
    assert!(filter_tab_rows(SheetTab::VendorRecipes, false, Some("Gravicius"), None).is_empty());
}

#[test]
fn text_filters_keep_fields_and_tabs_separate() {
    let trials = SheetTab::AscendancyTrials;
    let campaign = SheetTab::CampaignRewards;
    let query = Some(" BrAn DeD\u{3000} BalBaLAKh ");
    let trial_match = filter_tab_rows(trials, true, query, None);
    assert_eq!(trial_match.len(), 1);
    assert_eq!(trial_match[0].name, "명예 회복 금지");
    assert!(filter_tab_rows(campaign, false, query, None).is_empty());

    assert!(filter_tab_rows(trials, false, Some("위험 시련 도중"), None).is_empty());
    assert_eq!(filter_tab_rows(trials, false, query, None), trial_match);
    assert_eq!(
        filter_tab_rows(campaign, false, Some(" 클리어 펠 "), None)[0].name,
        "초반 고정 보상"
    );
    assert!(filter_tab_rows(campaign, true, Some("클리어펠"), None).is_empty());
}

#[test]
fn quick_filters_match_rows_in_each_tab() {
    for (tab, expected) in [
        (SheetTab::Betrayal, &["수송", "방어", "연구", "개입"][..]),
        (SheetTab::Incursion, &["타락", "화폐", "지도", "제작"]),
        (SheetTab::VendorRecipes, &["화폐", "장비", "젬", "지도"]),
        (SheetTab::HeistExpedition, &["탐험", "강탈"]),
    ] {
        assert_eq!(quick_filters(tab), expected);
        for category in expected {
            assert!(
                !filter_tab_rows(tab, false, Some(category), None).is_empty(),
                "{tab:?} {category}"
            );
        }
    }
}

#[test]
fn incursion_corruption_filter_includes_map_device() {
    let tab = SheetTab::Incursion;
    let filter = Some("타락");
    let room = filter_tab_rows(tab, false, filter, None)
        .into_iter()
        .find(|row| row.name == "아틀라스의 세계")
        .expect("타락 필터에 아틀라스의 세계 누락");
    let effect = room
        .cells
        .iter()
        .find(|cell| cell.header == "효과")
        .unwrap();
    assert!(effect.text.contains("지도 보상 상자"));
    assert!(effect.text.contains("이미 타락한 지도를 한 번 더 타락"));
    assert!(effect.text.contains("장치를 여러 번"));
    assert!(typed_names(tab, filter, "dlwndxkfkr").contains(&room.name)); // 이중 타락
    assert!(filter_tab_rows(tab, false, Some("지도"), None).contains(&room));
    assert!(!filter_tab_rows(tab, true, filter, None).contains(&room));
}

#[test]
fn vendor_currency_filter_only_lists_recipes_that_reward_currency() {
    let names = |high_only| {
        filter_tab_rows(SheetTab::VendorRecipes, high_only, Some("화폐"), None)
            .into_iter()
            .map(|row| row.name)
            .collect::<Vec<_>>()
    };

    assert_eq!(
        names(false),
        [
            "카오스 세트",
            "리갈 세트",
            "퀄리티 40%: 장비와 플라스크",
            "퀄리티 40%: 세공사의 프리즘",
            "3색 연결",
            "6홈",
        ]
    );
    assert_eq!(
        names(true),
        [
            "카오스 세트",
            "퀄리티 40%: 세공사의 프리즘",
            "3색 연결",
            "6홈"
        ]
    );
}

#[test]
fn vendor_equipment_filter_includes_weapon_recipes() {
    let tab = SheetTab::VendorRecipes;
    let filter = Some("장비");
    let all = filter_tab_rows(tab, false, filter, None);
    let recommended = filter_tab_rows(tab, true, filter, None);
    for (name, high) in [
        ("물리 피해 무기", true),
        ("주문 피해 무기", false),
        ("주문 스킬 젬 레벨 +1 무기", true),
    ] {
        let row = all.iter().find(|row| row.name == name).expect(name);
        assert_eq!(recommended.contains(row), high, "{name}");
    }
    assert_eq!(typed_names(tab, filter, "anffl"), ["물리 피해 무기"]); // 물리
}

#[test]
fn recommended_filter_uses_the_selected_betrayal_division() {
    let tab = SheetTab::Betrayal;
    let research = filter_tab_rows(tab, true, Some(" 연 구 "), None);
    assert!(!research.is_empty());
    assert!(research.len() < sheet(tab).rows.len());
    assert_eq!(
        research.len(),
        sheet(tab)
            .rows
            .iter()
            .filter(|row| row.cells[2].highlight == Highlight::High)
            .count()
    );
    assert!(
        research
            .iter()
            .all(|row| row.cells[2].highlight == Highlight::High)
    );

    let vagan = research
        .iter()
        .find(|row| row.name == "베이건")
        .and_then(|row| row.cells.iter().find(|cell| cell.header == "연구"))
        .expect("연구 추천 목록에 베이건의 보상이 있어야 합니다");
    for term in ["카오스 오브", "분열의 오브", "작업대"] {
        assert!(
            vagan.text.contains(term),
            "베이건 연구 보상 ‘{}’에 ‘{term}’ 누락",
            vagan.text
        );
    }
}

#[test]
fn socket_recommendations_must_match_the_selected_equipment_slot() {
    let tab = SheetTab::SocketAugments;
    for (query, expected) in [
        (" 무\u{3000}기 ", &["철 룬"][..]),
        ("방어구", &["육신 룬", "상위 폭풍 룬"]),
        ("방패", &["소 우상"]),
        ("장화", &[]),
        ("투구", &[]),
        ("셉터", &["영장류 우상"]),
        ("마법봉, 지팡이", &["철 룬"]),
    ] {
        let rows = filter_tab_rows(tab, true, Some(query), None);
        assert_eq!(
            rows.iter().map(|row| row.name).collect::<Vec<_>>(),
            expected,
            "{query}"
        );
    }
    assert_eq!(filter_tab_rows(tab, false, Some("무기"), None).len(), 4);
    assert_eq!(filter_tab_rows(tab, false, Some("투구"), None).len(), 2);
    assert_eq!(filter_tab_rows(tab, false, Some("셉터"), None).len(), 3);
    assert_eq!(
        filter_tab_rows(tab, false, Some("마법봉, 지팡이"), None).len(),
        3
    );
    assert_eq!(
        filter_tab_rows(tab, false, Some("회생 효과"), None)[0].name,
        "에스타준티의 요양의 영혼 핵"
    );
}

#[test]
fn recommended_filter_combines_with_non_division_queries() {
    let tab = SheetTab::HeistExpedition;
    let high_rows = filter_tab_rows(tab, true, None, None);
    assert!(high_rows.len() < sheet(tab).rows.len());
    assert!(high_rows.iter().all(|row| {
        row.cells
            .iter()
            .any(|cell| cell.highlight == Highlight::High)
    }));
    let exploration = filter_tab_rows(tab, true, Some("탐험"), None);
    assert!(!exploration.is_empty());
    assert!(
        exploration
            .iter()
            .all(|row| high_rows.contains(row) && row.subtitle.contains("탐험"))
    );
    assert_eq!(
        filter_tab_rows(tab, true, Some("검은 낫"), None)[0].name,
        "투젠"
    );
    assert!(filter_tab_rows(tab, true, Some("Gwennen"), None).is_empty());
}

#[test]
fn poe2_cheatsheets_have_searchable_slot_trial_and_campaign_choices() {
    use exile_core::game::Game;

    assert_eq!(SheetTab::for_game(Game::Poe1), &SheetTab::ALL);
    let tabs = SheetTab::for_game(Game::Poe2);
    assert_eq!(tabs.len(), 4);
    assert!(tabs.iter().all(|tab| !SheetTab::ALL.contains(tab)));
    let [sockets, trials, campaign, endgame] = tabs else {
        unreachable!()
    };
    for (tab, filters) in [
        (
            *sockets,
            &[
                "무기",
                "방어구",
                "갑옷",
                "투구",
                "장갑",
                "장화",
                "방패",
                "마법봉, 지팡이",
                "셉터",
            ][..],
        ),
        (*trials, &["세케마", "혼돈"]),
        (*campaign, &["1막", "2막", "3막", "4막", "5막"]),
        (*endgame, &["균열", "의식", "환영", "탐험", "심연"]),
    ] {
        assert_eq!(quick_filters(tab), filters);
        for query in filters {
            let filtered = filter_tab_rows(tab, false, Some(query), None);
            assert!(
                !filtered.is_empty() && filtered.len() < sheet(tab).rows.len(),
                "{tab:?} {query}"
            );
        }
    }
    for name in quick_filters(*endgame) {
        let rows: Vec<_> = filter_tab_rows(*endgame, false, Some(name), None)
            .iter()
            .map(|row| row.name)
            .collect();
        assert_eq!(rows, [*name]);
    }
    let act5: Vec<_> = filter_tab_rows(*campaign, false, Some("5막"), None)
        .iter()
        .map(|row| row.name)
        .collect();
    assert_eq!(act5, ["수수께끼의 시약", "젬껍질 해골"]);
    assert!(!filter_tab_rows(*campaign, false, Some("변경 가능"), None).is_empty());
    assert!(filter_tab_rows(*campaign, false, Some("변경 불가"), None).is_empty());
}

#[test]
fn campaign_rewards_show_changeable_choices() {
    let tab = SheetTab::CampaignRewards;
    let rows = filter_tab_rows(tab, false, Some("변경 가능"), None);
    for name in [
        "혈족 유물",
        "정의의 여신",
        "독액 영약",
        "상어 지느러미",
        "타호아의 문신",
        "타살리오의 문신",
        "나마후의 문신",
    ] {
        let row = rows.iter().find(|row| row.name == name).expect(name);
        let has_header = |header: &str| row.cells.iter().any(|cell| cell.header == header);
        assert!(has_header("변경 가능"), "{name}");
        assert!(!has_header("변경 불가"), "{name}");
    }
    assert!(sheet(tab).summary.contains("패시브 스킬 화면"));
}

#[test]
fn matrix_columns_and_versions_match_all_tabs() {
    for (tab, headers) in [
        (SheetTab::Betrayal, &["수송", "방어", "연구", "개입"][..]),
        (
            SheetTab::Incursion,
            &["1티어", "2티어", "3티어", "효과"][..],
        ),
        (SheetTab::VendorRecipes, &["판매 재료", "결과"][..]),
        (SheetTab::HeistExpedition, &["전문 분야", "보상, 특전"][..]),
    ] {
        assert_eq!(sheet(tab).matrix_headers().as_deref(), Some(headers));
        assert_eq!(sheet(tab).data_version, "3.30");
    }
    for &tab in SheetTab::for_game(exile_core::game::Game::Poe2) {
        let headers =
            (tab == SheetTab::EndgameMechanics).then(|| vec!["진행", "모으는 것", "정점"]);
        assert_eq!(sheet(tab).matrix_headers(), headers, "{tab:?}");
        assert_eq!(sheet(tab).data_version, "1.0", "{tab:?}");
    }
}

#[test]
fn betrayal_reward_keys_are_unique_and_survive_korean_renames() {
    let table = sheet(SheetTab::Betrayal);
    let keys: HashSet<_> = table
        .rows
        .iter()
        .flat_map(|row| row.cells.iter().map(move |cell| reward_key(row, cell)))
        .collect();
    assert_eq!(keys.len(), table.rows.len() * 4);
    let tora = table
        .rows
        .iter()
        .find(|row| row.subtitle == "Tora")
        .unwrap();
    assert_eq!(reward_key(tora, &tora.cells[2]), "Tora/research");
    assert!(keys.iter().all(|key| key.is_ascii()));
}

#[test]
fn default_ranking_puts_every_built_in_recommendation_first() {
    let defaults = default_reward_ranks();
    for row in sheet(SheetTab::Betrayal).rows {
        for cell in row.cells {
            let expected = match cell.highlight {
                Highlight::High => Some(RewardRank::First),
                Highlight::Muted => Some(RewardRank::Avoid),
                Highlight::Normal => None,
            };
            assert_eq!(cell_rank(SheetTab::Betrayal, None, row, cell), expected);
            assert_eq!(
                cell_rank(SheetTab::Betrayal, Some(&defaults), row, cell),
                expected
            );
        }
    }
    let muted_cell = exile_core::cheatsheets::SheetColumn {
        header: "효과",
        text: "기피 예시",
        highlight: Highlight::Muted,
    };
    let sample_row = &sheet(SheetTab::Incursion).rows[0];
    assert_eq!(
        cell_rank(SheetTab::Incursion, None, sample_row, &muted_cell),
        None
    );
}

#[test]
fn user_ranking_replaces_built_in_recommendations_in_the_ranked_filter() {
    let tab = SheetTab::Betrayal;
    let table = sheet(tab);
    let vorici = table
        .rows
        .iter()
        .find(|row| row.subtitle == "Vorici")
        .unwrap();
    let ranks = RewardRanks::from([(reward_key(vorici, &vorici.cells[3]), RewardRank::Third)]);

    let ranked: Vec<_> = filter_tab_rows(tab, true, None, Some(&ranks))
        .iter()
        .map(|row| row.subtitle)
        .collect();
    assert_eq!(ranked, ["Vorici"]);
    assert_eq!(
        filter_tab_rows(tab, true, Some("개입"), Some(&ranks)).len(),
        1
    );
    assert!(filter_tab_rows(tab, true, Some("방어"), Some(&ranks)).is_empty());
    assert!(filter_tab_rows(tab, true, None, Some(&RewardRanks::new())).is_empty());
    assert_eq!(
        filter_tab_rows(tab, true, None, None),
        filter_tab_rows(tab, true, None, Some(&default_reward_ranks()))
    );
    assert_eq!(
        filter_tab_rows(SheetTab::Incursion, true, None, Some(&RewardRanks::new())),
        filter_tab_rows(SheetTab::Incursion, true, None, None)
    );
    let avoid_only = RewardRanks::from([(reward_key(vorici, &vorici.cells[3]), RewardRank::Avoid)]);
    assert!(
        filter_tab_rows(tab, true, None, Some(&avoid_only)).is_empty(),
        "추천만 필터는 1~3순위만 세고 기피(4)는 제외해야 합니다"
    );
    assert!(
        filter_tab_rows(tab, true, Some("개입"), None).is_empty(),
        "기본 기피 칸만 있는 개입 열은 추천만 필터에서 빠져야 합니다"
    );
}

#[test]
fn reward_rank_numbers_are_one_to_four() {
    assert_eq!(RewardRank::ALL.map(RewardRank::number), [1, 2, 3, 4]);
    assert_eq!(RewardRank::try_from(4), Ok(RewardRank::Avoid));
    for bad in [0, 5] {
        let err = RewardRank::try_from(bad).unwrap_err();
        assert!(err.contains("1~4"), "{err}");
    }
}

fn typed(keys: &str) -> TypedText {
    let mut text = TypedText::default();
    keys.chars().for_each(|key| text.push(key));
    text
}

fn typed_names(tab: SheetTab, filter: Option<&str>, keys: &str) -> Vec<&'static str> {
    let mut rows = filter_tab_rows(tab, false, filter, None);
    retain_typed_rows(tab, &mut rows, filter, &typed(keys));
    rows.into_iter().map(|row| row.name).collect()
}

#[test]
fn typed_names_need_no_apostrophe_key() {
    assert_eq!(
        typed_names(SheetTab::Incursion, None, "doryanis institute"),
        ["도리아니의 학회"]
    );
}

#[test]
fn hidden_rewards_do_not_choose_the_search_language() {
    let tab = SheetTab::Betrayal;
    let filter = Some("수송");
    let query = typed("gr");
    let mut rows = filter_tab_rows(tab, false, filter, None);
    let reading = retain_typed_rows(tab, &mut rows, filter, &query);
    assert_eq!(reading.label(&query), "gr");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].name, "그라비시우스");
}

#[test]
fn typed_keys_find_rows_by_korean_initials_or_english_name() {
    let tab = SheetTab::Betrayal;
    for keys in ["rmfkqltldntm", "rmfkq", "rfqtdt", "gravicius"] {
        assert_eq!(typed_names(tab, None, keys), ["그라비시우스"], "{keys}");
    }
    for (keys, label) in [("rmfk", "그라"), ("Gravi", "gravi")] {
        let mut rows = filter_tab_rows(tab, false, None, None);
        let query = typed(keys);
        let reading = retain_typed_rows(tab, &mut rows, None, &query);
        assert_eq!(reading.label(&query), label);
    }
    assert_eq!(typed_names(tab, None, " ").len(), sheet(tab).rows.len());
    assert!(typed_names(tab, None, "zzzz").is_empty());
}

#[test]
fn typed_search_ignores_columns_the_chip_hides() {
    let tab = SheetTab::Betrayal;
    let row = &sheet(tab).rows[0];
    // 머리글은 모든 행에 있으므로, 숨긴 열의 머리글로 찾으면 아무 행도 남지 않아야 한다.
    assert_eq!(typed_names(tab, None, "tnthd").len(), sheet(tab).rows.len());
    assert_eq!(row.cells[0].header, "수송");
    assert!(
        typed_names(tab, Some("연구"), "tnthd").len() < sheet(tab).rows.len(),
        "숨긴 수송 열의 머리글까지 찾았다"
    );
}

#[test]
fn every_keystroke_of_a_name_keeps_its_row() {
    // 받침이 다음 음절로 넘어가는 순간을 포함해 조합 중에도 행이 사라지지 않아야 한다.
    for (tab, name, keys) in [
        (SheetTab::Betrayal, "그라비시우스", "rmfkqltldntm"),
        (SheetTab::Betrayal, "베이건", "qpdlrjs"),
        (SheetTab::Betrayal, "힐록", "glffhr"),
        (SheetTab::HeistExpedition, "투젠", "xnwps"),
    ] {
        for end in 1..=keys.len() {
            assert!(
                typed_names(tab, None, &keys[..end]).contains(&name),
                "{name}: {}",
                &keys[..end]
            );
        }
    }
}

#[test]
fn reward_rank_accepts_four_and_default_ranks_include_avoid_cells() {
    assert!(RewardRank::try_from(4).is_ok());
    let err = RewardRank::try_from(5).unwrap_err();
    assert!(err.contains("1~4"), "{err}");
    let defaults = default_reward_ranks();
    assert!(
        defaults.contains_key("Gravicius/intervention"),
        "기본 순위표에 고정 기피 칸이 포함되어야 합니다"
    );
}

#[test]
fn saved_betrayal_preset_without_avoid_loads_unchanged() {
    use exile_core::state::BetrayalPresets;
    let json = r#"{
        "format_version": 1,
        "active": "default",
        "presets": [{
            "id": "default",
            "name": "기본",
            "data": {
                "Gravicius/transportation": 1,
                "Tora/research": 2,
                "Vorici/fortification": 3
            }
        }]
    }"#;
    let presets: BetrayalPresets = serde_json::from_str(json).unwrap();
    let ranks = presets.active().data.as_ref().unwrap();
    assert_eq!(ranks.len(), 3);
    assert_eq!(ranks["Gravicius/transportation"], RewardRank::First);
    assert_eq!(ranks["Tora/research"], RewardRank::Second);
    assert_eq!(ranks["Vorici/fortification"], RewardRank::Third);
    assert!(!ranks.contains_key("Gravicius/intervention"));

    // 기피(4)를 포함한 프리셋도 그대로 저장되고 다시 읽힌다.
    let mut presets = presets;
    assert!(presets.set_active_rank("Gravicius/intervention".into(), Some(RewardRank::Avoid)));
    let roundtrip: BetrayalPresets =
        serde_json::from_str(&serde_json::to_string(&presets).unwrap()).unwrap();
    assert_eq!(
        roundtrip.active().data.as_ref().unwrap()["Gravicius/intervention"],
        RewardRank::Avoid
    );

    // 이전 버전은 4를 몰라 파일을 손상으로 보고 치운다. 더 새 형식으로 적으면 읽기 전용으로 둔다.
    let saved: serde_json::Value = serde_json::to_value(&presets).unwrap();
    assert_eq!(saved["format_version"], 2);
    let map_presets = exile_core::state::MapModPresets::default();
    let map_presets = serde_json::to_value(&map_presets).unwrap();
    assert_eq!(map_presets["format_version"], 1);
}
