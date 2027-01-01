use std::{path::Path, sync::LazyLock};

use exile_core::{
    datapack::{BaseEntry, DataPack},
    detect::CaptureMethod,
    guide::Bandit,
    ids::AreaId,
    input::OmniProfile,
    item_menu::MenuEntry,
    item_text::{self, ItemText, NotParsed},
    pob::Pob,
    search_strings::{BETRAYAL_ID, PASSIVE_TREE_ID},
    settings::Settings,
};

use crate::{capture_worker::CaptureResult, paste::PasteOutcome};

use super::press::{Decision, Hold, OmniJoin, Screen, decide_by, hold_after};
use super::*;

#[test]
fn close_search_disarms_before_the_next_hook_prepare() {
    let mut menu = MenuState {
        open: Some(MenuRequest::All),
        ..Default::default()
    };
    menu.set_search_opening(41);
    menu.exit.entered = true;
    let hook_request = Rc::new(Cell::new(Some(41)));
    let disarm = hook_request.clone();
    menu.arm_search_dismissal(41, move || disarm.set(None));

    assert!(menu.close_search());
    assert_eq!(hook_request.get(), None);
    assert_eq!(menu.open, None);
    assert_eq!(menu.exit.opening_id, None);
    assert!(!menu.exit.entered);
    assert_eq!(menu.search_dismissal(), None);

    hook_request.set(Some(42));
    menu.disarm_search_dismissal();
    drop(menu);
    assert_eq!(hook_request.get(), Some(42));
}

fn decide_for_test<'p>(
    join: &OmniJoin,
    parse: impl FnOnce(&str) -> Result<(ItemText, &'p DataPack), NotParsed>,
    fallback: Fallback,
) -> Decision {
    decide_by(
        Game::Poe1,
        join,
        parse,
        &OmniContext::new(&Settings::default()),
        fallback,
    )
}

static PACK: LazyLock<DataPack> = LazyLock::new(|| {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures/datapack-mini");
    DataPack::load(&root, Game::Poe1).unwrap()
});
const GEM: &str = include_str!("../../../core/tests/fixtures/item_text/gem_active.txt");
const CURRENCY: &str = include_str!("../../../core/tests/fixtures/item_text/currency.txt");
const CHAT: &str = include_str!("../../../core/tests/fixtures/item_text/chat.txt");
const RING: &str = "아이템 종류: 반지\n아이템 희귀도: 일반\n견본 반지\n--------\n";
const MAP: &str = "아이템 종류: 지도
아이템 희귀도: 희귀
견본 이름
견본 지도
--------
지도 등급: 16
--------
몬스터가 물리 피해의 18%를 반사";
const FIREBALL: &str = "Metadata/Items/Gems/SkillGemFireball";

fn join(profile: OmniProfile, text: Option<&str>, capture: CaptureResult, hold: Hold) -> OmniJoin {
    OmniJoin {
        modifiers: OmniModifiers::default(),
        cursor: None,
        id: 1,
        generation: 2,
        profile,
        copy: Some(text.map(str::to_owned)),
        screen: Screen::Completed(screen_context(), capture),
        hold,
    }
}

#[test]
fn omni_opens_notes_only_when_essence_tooltips_are_enabled() {
    let clip = "아이템 종류: 화폐\n아이템 희귀도: 화폐\nShrieking Essence of Misery\n--------";
    let request = join(OmniProfile::Immediate, Some(clip), tree(), Hold::Short);
    let decide = |enabled| {
        let mut settings = Settings::default();
        settings.cheatsheets.essence_tooltip = enabled;
        decide_by(
            Game::Poe1,
            &request,
            item,
            &OmniContext::new(&settings),
            Fallback::Search,
        )
    };
    assert!(
        matches!(decide(true), Decision::Item(MenuEffect::ItemMenu(menu)) if menu.entries.is_empty() && !menu.notes.is_empty())
    );
    assert!(matches!(
        decide(false),
        Decision::Item(MenuEffect::Notice(notice)) if notice.text == "미지원 아이템"
    ));
}

#[test]
fn omni_held_on_poe1_essence_opens_the_table_and_a_short_press_keeps_notes() {
    let clip = "아이템 종류: 화폐\n아이템 희귀도: 화폐\nShrieking Essence of Misery\n--------";
    let decide = |hold, enabled| {
        let mut settings = Settings::default();
        settings.cheatsheets.essence_tooltip = enabled;
        decide_by(
            Game::Poe1,
            &join(OmniProfile::Immediate, Some(clip), tree(), hold),
            item,
            &OmniContext::new(&settings),
            Fallback::Search,
        )
    };
    assert!(matches!(decide(Hold::Down, true), Decision::WaitForHold));
    assert!(matches!(
        decide(Hold::Long, true),
        Decision::Item(MenuEffect::EssenceTable {table, ..}) if table.rows.iter().all(|row| row.current.is_some())
    ));
    assert!(
        matches!(decide(Hold::Short, true), Decision::Item(MenuEffect::ItemMenu(menu)) if !menu.notes.is_empty())
    );
    assert!(matches!(
        decide(Hold::Down, false),
        Decision::Item(MenuEffect::Notice(notice)) if notice.text == "미지원 아이템"
    ));
}

#[test]
fn pending_omni_uses_current_stash_setting_and_original_alt() {
    let clip = "아이템 종류: 화폐\n아이템 희귀도: 화폐\nShrieking Essence of Misery\n--------";
    let decide = |pressed, enabled, alt| {
        let mut settings = Settings::default();
        settings.cheatsheets.enabled = true;
        settings.cheatsheets.essence_tooltip = true;
        settings.stash_ninja.enabled = pressed;
        let mut menu = MenuState::new(Game::Poe1);
        let id = menu.begin_omni(
            1,
            OmniProfile::Immediate,
            100,
            Fallback::Search,
            None,
            OmniModifiers::new(&settings, alt),
        );
        assert!(menu.omni_hold(1, ActionPhase::Release, 400, 200));
        settings.stash_ninja.enabled = enabled;
        assert!(menu.omni_copy(id, 1, Some(clip.into())));
        menu.omni_effect(
            OmniContext::new(&settings),
            1,
            item,
            &SearchStrings { lists: vec![] },
            || unreachable!(),
            &TemplateCache::default(),
        )
    };
    for pressed in [true, false] {
        assert!(matches!(
            decide(pressed, false, false),
            MenuEffect::EssenceTable { .. }
        ));
        assert!(matches!(
            decide(pressed, true, false),
            MenuEffect::StashNinja { name, .. } if name == "Shrieking Essence of Misery"
        ));
        assert!(matches!(
            decide(pressed, true, true),
            MenuEffect::EssenceTable { .. }
        ));
    }
}

#[test]
fn omni_held_on_an_essence_opens_the_table_while_essence_prices_are_shown() {
    let clip = "아이템 종류: 화폐\n아이템 희귀도: 화폐\nShrieking Essence of Misery\n--------";
    let decide = |hold, essence_prices_open, essence_tooltip| {
        let mut settings = Settings::default();
        settings.stash_ninja.enabled = true;
        settings.cheatsheets.essence_tooltip = essence_tooltip;
        decide_by(
            Game::Poe1,
            &join(OmniProfile::Immediate, Some(clip), stash(), hold),
            item,
            &OmniContext {
                essence_prices_open,
                ..OmniContext::new(&settings)
            },
            Fallback::Search,
        )
    };
    assert!(matches!(
        decide(Hold::Down, true, true),
        Decision::WaitForHold
    ));
    assert!(matches!(
        decide(Hold::Long, true, true),
        Decision::Item(MenuEffect::EssenceTable { .. })
    ));
    for (open, tooltip) in [(false, true), (true, false)] {
        assert!(matches!(
            decide(Hold::Long, open, tooltip),
            Decision::Item(MenuEffect::StashNinja { .. })
        ));
    }
}

#[test]
fn omni_on_oil_opens_anoints_or_updates_stock_for_poe1_and_poe2() {
    let mut disabled = Settings::default();
    disabled.anoints.enabled = false;
    let poe1_clip =
        "아이템 종류: 화폐\n아이템 희귀도: 화폐\nSepia Oil\n--------\n중첩 개수: 12/5000\n";
    let request = join(OmniProfile::ShortLong, Some(poe1_clip), stash(), Hold::Down);
    assert!(matches!(
        decide_by(
            Game::Poe1,
            &request,
            item,
            &OmniContext::new(&Settings::default()),
            Fallback::Search,
        ),
        Decision::Item(MenuEffect::AnointsStock { tier: 1, count: 12 })
    ));
    assert!(matches!(
        decide_by(
            Game::Poe1,
            &request,
            item,
            &OmniContext {
                anoints_open: true,
                ..OmniContext::new(&Settings::default())
            },
            Fallback::Search,
        ),
        Decision::Item(MenuEffect::AnointsStock { tier: 1, count: 12 })
    ));
    let unread = join(
        OmniProfile::ShortLong,
        Some("아이템 종류: 화폐\n아이템 희귀도: 화폐\nSepia Oil\n--------\n"),
        stash(),
        Hold::Down,
    );
    assert!(matches!(
        decide_by(
            Game::Poe1,
            &unread,
            item,
            &OmniContext {
                anoints_open: true,
                ..OmniContext::new(&Settings::default())
            },
            Fallback::Search,
        ),
        Decision::Item(MenuEffect::Notice(notice)) if notice.key == "anoints-stock"
    ));
    let decision = decide_by(
        Game::Poe1,
        &request,
        item,
        &OmniContext::new(&disabled),
        Fallback::Search,
    );
    assert!(
        matches!(decision, Decision::Item(MenuEffect::ItemMenu(_)))
            || matches!(decision, Decision::Item(MenuEffect::Notice(notice)) if notice.text == "미지원 아이템")
    );

    let mut poe2_pack = PACK.clone();
    poe2_pack.meta.game = Game::Poe2;
    let poe2_clip =
        "아이템 종류: 화폐\n아이템 희귀도: 화폐\nDistilled Greed\n--------\n중첩 개수: 7/100\n";
    let poe2_request = join(
        OmniProfile::Immediate,
        Some(poe2_clip),
        stash(),
        Hold::Short,
    );
    let parse_poe2 = |clip: &str| item_text::parse(clip, &poe2_pack).map(|i| (i, &poe2_pack));
    assert!(matches!(
        decide_by(
            Game::Poe2,
            &poe2_request,
            parse_poe2,
            &OmniContext::new(&Settings::default()),
            Fallback::Search,
        ),
        Decision::Item(MenuEffect::AnointsStock { tier: 2, count: 7 })
    ));
    assert!(matches!(
        decide_by(
            Game::Poe2,
            &poe2_request,
            parse_poe2,
            &OmniContext {
                anoints_open: true,
                ..OmniContext::new(&Settings::default())
            },
            Fallback::Search,
        ),
        Decision::Item(MenuEffect::AnointsStock { tier: 2, count: 7 })
    ));
    assert!(matches!(
        decide_by(
            Game::Poe2,
            &poe2_request,
            parse_poe2,
            &OmniContext {
                anoints_open: true,
                ..OmniContext::new(&disabled)
            },
            Fallback::Search,
        ),
        Decision::Item(MenuEffect::ItemMenu(menu)) if menu.entries[0].urls == ["https://poe2db.tw/kr/Currency"]
    ));
}

fn item(text: &str) -> Result<(ItemText, &'static DataPack), NotParsed> {
    item_text::parse(text, &PACK).map(|item| (item, &*PACK))
}

fn tree() -> CaptureResult {
    CaptureResult::Detected {
        list_id: PASSIVE_TREE_ID.into(),
    }
}

fn stash() -> CaptureResult {
    CaptureResult::Detected {
        list_id: "stash".into(),
    }
}

fn decide_poe2(request: &OmniJoin, pack: &DataPack) -> Decision {
    decide_by(
        Game::Poe2,
        request,
        |clip| item_text::parse(clip, pack).map(|item| (item, pack)),
        &OmniContext::new(&Settings::default()),
        Fallback::Search,
    )
}

#[test]
fn poe2_equipment_links_class_pages_but_gem_hold_still_links() {
    let mut pack = PACK.clone();
    pack.meta.game = Game::Poe2;
    let armour = "아이템 종류: 갑옷\n아이템 희귀도: 희귀\n견본 이름\n견본 갑옷\n--------\n";
    let entry = |label: &str, url: &str| MenuEntry {
        label: label.into(),
        urls: vec![url.into()],
        clipboard_after: None,
    };
    for (clip, expected) in [
        (
            RING,
            vec![
                entry("위키(영문): 반지", "https://www.poe2wiki.net/wiki/Rings"),
                entry(
                    "PoE2DB: 속성 부여",
                    "https://poe2db.tw/kr/Rings#ModifiersCalc",
                ),
            ],
        ),
        (
            armour,
            vec![entry(
                "위키(영문): 갑옷",
                "https://www.poe2wiki.net/wiki/Body_armour",
            )],
        ),
    ] {
        let request = join(OmniProfile::ShortLong, Some(clip), stash(), Hold::Short);
        let Decision::Item(MenuEffect::ItemMenu(menu)) = decide_poe2(&request, &pack) else {
            panic!("expected PoE2 item menu for {clip}");
        };
        assert_eq!(menu.entries, expected);
    }

    let request = join(OmniProfile::ShortLong, Some(GEM), tree(), Hold::Long);
    assert!(matches!(
        decide_poe2(&request, &pack),
        Decision::Item(MenuEffect::GemLinks {target: LinkTarget::Cut(gem),..}) if gem.as_str() == FIREBALL
    ));
}

pub(crate) fn uncut_spirit_gem() -> (DataPack, String) {
    let mut pack = PACK.clone();
    pack.meta.game = Game::Poe2;
    pack.names.item_classes.insert(
        "UncutReservationGemStackable".into(),
        exile_core::datapack::NameEntry {
            en: "Sample Spirit".into(),
            ko: "견본 정신력".into(),
        },
    );
    (pack, CURRENCY.replacen("화폐", "견본 정신력", 1))
}

#[test]
fn gem_cut_is_selected_on_release_but_not_long_hold() {
    let (pack, clip) = uncut_spirit_gem();
    let mut request = join(OmniProfile::Immediate, Some(&clip), tree(), Hold::Down);
    assert!(matches!(
        decide_poe2(&request, &pack),
        Decision::WaitForHold
    ));
    request.hold = hold_after(100, 299, true, 200);
    assert!(matches!(
        decide_poe2(&request, &pack),
        Decision::Item(MenuEffect::GemCut {
            kind: GemKind::Spirit,
            level: None,
            ..
        })
    ));
    request.hold = hold_after(100, 300, true, 200);
    assert!(matches!(
        decide_poe2(&request, &pack),
        Decision::Item(MenuEffect::GemLinks {
            target: LinkTarget::Uncut(GemKind::Spirit),
            ..
        })
    ));

    for hold in [Hold::Short, Hold::Long] {
        request.hold = hold;
        let decision = decide_by(
            Game::Poe2,
            &request,
            |clip| item_text::parse(clip, &pack).map(|item| (item, &pack)),
            &OmniContext {
                character_confirmed: false,
                ..OmniContext::new(&Settings::default())
            },
            Fallback::Search,
        );
        assert!(matches!(decision, Decision::Item(MenuEffect::Notice(n)) if n.key == "gem-slot"));
    }
}

#[test]
fn poe2_passive_tree_detection_does_not_open_diagram() {
    let request = join(OmniProfile::Immediate, None, tree(), Hold::Short);
    assert!(matches!(
        decide_by(
            Game::Poe2,
            &request,
            item,
            &OmniContext::new(&Settings::default()),
            Fallback::Search,
        ),
        Decision::None
    ));
}

#[test]
fn betrayal_board_is_searched_only_for_poe1_with_cheatsheets_on() {
    let search = SearchStrings::parse(std::path::Path::new("search_strings.toml"), "").unwrap();
    for (game, enabled, expected) in [
        (Game::Poe1, true, true),
        (Game::Poe1, false, false),
        (Game::Poe2, true, false),
    ] {
        let mut settings = Settings::default();
        settings.cheatsheets.enabled = enabled;
        let modifiers = OmniModifiers::new(&settings, false);
        assert_eq!(
            super::search::detection_lists(game, &search, modifiers)
                .any(|(id, _)| id == BETRAYAL_ID),
            expected,
            "{game:?} {enabled}"
        );
    }
}

#[test]
fn betrayal_board_opens_its_sheet_even_when_held_in_town() {
    for hold in [Hold::Down, Hold::Short, Hold::Long] {
        let board = CaptureResult::Detected {
            list_id: BETRAYAL_ID.into(),
        };
        let request = join(OmniProfile::ShortLong, None, board, hold);
        assert!(matches!(
            decide_by(
                Game::Poe1,
                &request,
                item,
                &OmniContext::new(&Settings::default()),
                Fallback::Search,
            ),
            Decision::Betrayal
        ));
    }
}

#[test]
fn poe2_long_hold_never_buys() {
    let request = join(OmniProfile::ShortLong, None, stash(), Hold::Long);
    assert!(matches!(
        decide_by(
            Game::Poe2,
            &request,
            item,
            &OmniContext::new(&Settings::default()),
            Fallback::Search,
        ),
        Decision::Search
    ));
}

#[test]
fn omni_profile_special_cases_are_poe1_only() {
    let names = &PACK.names;
    let town = AreaId("1_1_town".into());
    let library = AreaId("1_3_17_1".into());
    assert_eq!(
        omni_profile(Game::Poe1, Some(&town), names),
        OmniProfile::ShortLong
    );
    assert_eq!(
        omni_profile(Game::Poe1, Some(&library), names),
        OmniProfile::ShortLong
    );
    assert_eq!(
        omni_profile(Game::Poe2, Some(&town), names),
        OmniProfile::Immediate
    );
    assert_eq!(
        omni_profile(Game::Poe2, Some(&library), names),
        OmniProfile::Immediate
    );
}

fn screen_context() -> CaptureContext {
    CaptureContext {
        hdr: false,
        client_size: (1920, 1080),
        scale: 1.0,
        method: CaptureMethod::GraphicsCapture,
    }
}
fn pending_capture(menu: &mut MenuState, id: u64) {
    let join = &mut menu.omni.as_mut().unwrap().join;
    assert_eq!((join.id, join.generation), (id, 1));
    join.screen = Screen::Waiting(Some(screen_context()));
}

#[test]
fn waits_until_copy_result() {
    let mut request = join(OmniProfile::Immediate, None, tree(), Hold::Down);
    request.copy = None;
    assert!(matches!(
        decide_for_test(&request, item, Fallback::Search),
        Decision::Wait
    ));
}

#[test]
fn gem_waits_for_hold() {
    for profile in [OmniProfile::Immediate, OmniProfile::ShortLong] {
        let request = join(profile, Some(GEM), tree(), Hold::Down);
        assert!(matches!(
            decide_for_test(&request, item, Fallback::Search),
            Decision::WaitForHold
        ));
    }
}

#[test]
fn gem_long_press_still_gem_links() {
    let mut request = join(OmniProfile::ShortLong, Some(GEM), tree(), Hold::Long);
    assert!(matches!(
        decide_for_test(&request, item, Fallback::Search),
        Decision::Item(MenuEffect::GemLinks {target: LinkTarget::Cut(gem),..}) if gem.as_str() == FIREBALL
    ));
    request.screen = Screen::Waiting(None);
    assert!(matches!(
        decide_for_test(&request, item, Fallback::Search),
        Decision::Item(MenuEffect::GemLinks { .. })
    ));
}

#[test]
fn gem_short_press_opens_menu() {
    for profile in [OmniProfile::Immediate, OmniProfile::ShortLong] {
        let request = join(profile, Some(GEM), tree(), Hold::Short);
        assert!(matches!(
            decide_for_test(&request, item, Fallback::Search),
            Decision::Item(MenuEffect::ItemMenu(ItemMenu { entries, .. })) if entries == [MenuEntry {
                label: "위키(영문): 스킬 젬".into(),
                urls: vec!["https://www.poewiki.net/wiki/Skill_Gems".into()],
                clipboard_after: None,
            }]
        ));
    }
}

#[test]
fn item_menu_compares_equipment_with_the_saved_gear() {
    use exile_core::gear::{GearView, SavedGear};

    let amulet = |life: u32| {
        format!(
            "아이템 종류: 목걸이\n아이템 희귀도: 희귀\n견본 목걸이\n오닉스 목걸이\n--------\n\
아이템 레벨: 80\n--------\n생명력 최대치 +{life}"
        )
    };
    let decide = |clip: &str, gear: &SavedGear| {
        let request = join(OmniProfile::Immediate, Some(clip), stash(), Hold::Short);
        let settings = Settings::default();
        let context = OmniContext {
            gear,
            ..OmniContext::new(&settings)
        };
        let decision = decide_by(Game::Poe1, &request, item, &context, Fallback::Search);
        let Decision::Item(MenuEffect::ItemMenu(menu)) = decision else {
            panic!("아이템 메뉴가 아님");
        };
        menu.gear.unwrap()
    };
    let mut gear = SavedGear::new();
    let first = decide(&amulet(40), &gear);
    assert!(matches!(
        &first,
        GearView::Other {
            comparison: None,
            ..
        }
    ));
    assert!(first.edits()[0].clone().apply(&mut gear));
    let GearView::Other {
        comparison: Some(comparison),
        ..
    } = decide(&amulet(65), &gear)
    else {
        panic!("비교가 없음");
    };
    assert_eq!(comparison.rows[0].values[0].text, "+25");
}

#[test]
fn missing_pob_gem_notice_offers_guide_selection_only_when_enabled() {
    use crate::{session::NoticeAction, ui::toast::NoticeQueue};

    let request = join(OmniProfile::ShortLong, Some(GEM), tree(), Hold::Long);
    let Decision::Item(MenuEffect::GemLinks { target, .. }) =
        decide_for_test(&request, item, Fallback::Search)
    else {
        panic!("길게 누른 젬이 다른 동작으로 넘어감");
    };

    let notice = gem_link_groups(None, &target, &PACK, true).unwrap_err();
    assert_eq!(
        notice.actions,
        [
            NoticeAction::OpenSlotSelect,
            NoticeAction::DismissMissingPob
        ]
    );
    assert_eq!(NoticeAction::OpenSlotSelect.label(), "슬롯 선택");

    let mut queue = NoticeQueue::default();
    let first = queue.push(notice.clone(), None);
    let latest = queue.push(notice.clone(), None);
    assert_eq!(queue.choose(first, NoticeAction::OpenSlotSelect), None);
    assert_eq!(
        queue.choose(latest, NoticeAction::DismissMissingPob),
        Some(NoticeAction::DismissMissingPob)
    );
    assert_eq!(queue.choose(latest, NoticeAction::OpenSlotSelect), None);
    let latest = queue.push(notice, None);
    assert_eq!(
        queue.choose(latest, NoticeAction::OpenSlotSelect),
        Some(NoticeAction::OpenSlotSelect)
    );

    let guide_disabled = gem_link_groups(None, &target, &PACK, false).unwrap_err();
    assert_eq!(guide_disabled.text, "PoB가 없습니다");
    assert!(guide_disabled.actions.is_empty());
}

#[test]
fn gem_not_in_pob_is_notice_not_fallthrough() {
    let request = join(OmniProfile::ShortLong, Some(GEM), tree(), Hold::Long);
    let Decision::Item(MenuEffect::GemLinks { target, .. }) =
        decide_for_test(&request, item, Fallback::Search)
    else {
        panic!("길게 누른 젬이 다른 동작으로 넘어감");
    };
    let pob = Pob {
        game: Game::Poe1,
        class: "Witch".into(),
        ascendancy: None,
        bandit: Bandit::None,
        active_skill_set: None,
        main_group: None,
        skill_sets: vec![exile_core::pob::SkillSet {
            id: 1,
            title: "기본".into(),
            groups: Vec::new(),
        }],
        active_spec: None,
        specs: Vec::new(),
        warnings: Vec::new(),
    };
    let notice = gem_link_groups(Some(&pob), &target, &PACK, true).unwrap_err();
    assert_eq!(notice.text, "PoB 링크에 없는 젬입니다: 화염구");
    assert!(notice.actions.is_empty());
}

#[test]
fn reused_skill_set_reopens_with_its_later_tree() {
    let raw = r#"<PathOfBuilding><Build className="Witch"/><Skills activeSkillSet="2">
        <SkillSet id="1" title="A {1,3}"><Skill><Gem nameSpec="Fireball"/></Skill></SkillSet>
        <SkillSet id="2" title="B {2}"><Skill><Gem nameSpec="Fireball"/></Skill></SkillSet>
    </Skills><Tree>
        <Spec title="Start {1}" classId="3" ascendClassId="0"/>
        <Spec title="Mid {2}" classId="3" ascendClassId="0"/>
        <Spec title="Final {3}" classId="3" ascendClassId="0"/>
    </Tree></PathOfBuilding>"#;
    let mut pob = exile_core::pob::parse(raw, &PACK).unwrap();
    for (spec, level) in pob.specs.iter_mut().zip([1, 12, 34]) {
        spec.start_level = Some(level);
    }
    let target = LinkTarget::Cut(FIREBALL.into());
    let sets = gem_link_groups(Some(&pob), &target, &PACK, true).unwrap();
    let tab = |level, seen| initial_link_set(&sets, &pob, &[], seen, Some(level));
    assert_eq!(pob.skill_set_start_level(&pob.skill_sets[0]), Some(1));
    assert_eq!(tab(1, None), 0);
    assert_eq!(tab(1, Some(1)), 1);
    assert_eq!(tab(12, Some(0)), 1);
    assert_eq!(tab(33, Some(1)), 1);
    assert_eq!(tab(34, None), 0);
    assert_eq!(tab(34, Some(1)), 0);
    assert_eq!(pob.next_milestone_level(12, &[false; 3], &[]), Some(34));
    assert_eq!(
        pob.level_milestones(34, &[], &[]).skill_sets,
        [(0, "A {1,3}")]
    );
}

#[test]
fn initial_link_set_restores_the_last_tab_when_the_level_set_lacks_the_gem() {
    let raw = r#"<PathOfBuilding><Build className="Witch"/><Skills activeSkillSet="4">
        <SkillSet id="1" title="Level 1"><Skill><Gem nameSpec="Fireball"/></Skill></SkillSet>
        <SkillSet id="2" title="Level 12"><Skill><Gem nameSpec="Fireball"/></Skill></SkillSet>
        <SkillSet id="3" title="Level 20"><Skill><Gem nameSpec="Freezing Pulse"/></Skill></SkillSet>
        <SkillSet id="4" title="Level 60"><Skill><Gem nameSpec="Fireball"/></Skill></SkillSet>
    </Skills></PathOfBuilding>"#;
    let mut pob = exile_core::pob::parse(raw, &PACK).unwrap();
    // PoE2 세트는 제목에서 시작 레벨을 읽는다.
    pob.game = Game::Poe2;
    let target = LinkTarget::Cut(FIREBALL.into());
    let sets = gem_link_groups(Some(&pob), &target, &PACK, true).unwrap();
    let selected = initial_link_set(&sets, &pob, &[true; 4], Some(1), Some(20));
    assert_eq!(
        &*sets[selected].set_title, "Level 12",
        "20레벨 세트에 화염구가 없으면 마지막으로 고른 탭을 다시 열어야 한다"
    );
}

#[test]
fn initial_link_set_prefers_last_seen_then_active_then_selection() {
    use exile_core::gem_links::LinkSet;
    let skill_set = |id: u32| exile_core::pob::SkillSet {
        id,
        title: format!("세트 {id}").into(),
        groups: Vec::new(),
    };
    let mut pob = Pob {
        game: Game::Poe1,
        class: "Witch".into(),
        ascendancy: None,
        bandit: Bandit::None,
        active_skill_set: Some(30),
        main_group: None,
        skill_sets: vec![skill_set(10), skill_set(20), skill_set(30)],
        active_spec: None,
        specs: Vec::new(),
        warnings: Vec::new(),
    };
    let link_set = |set_index| LinkSet {
        set_index,
        set_title: format!("세트 {set_index}").into(),
        groups: Vec::new(),
    };
    let sets = [1, 2].map(link_set);
    let selection = [false, true, false];
    assert_eq!(initial_link_set(&sets, &pob, &selection, Some(1), None), 0);
    assert_eq!(initial_link_set(&sets, &pob, &selection, Some(0), None), 1);
    assert_eq!(initial_link_set(&sets, &pob, &selection, Some(9), None), 1);
    pob.active_skill_set = Some(10);
    assert_eq!(initial_link_set(&sets, &pob, &selection, None, None), 0);
    pob.active_skill_set = Some(99);
    assert_eq!(
        initial_link_set(&sets, &pob, &[false, false, true], None, None),
        1
    );
    assert_eq!(initial_link_set(&sets, &pob, &[true], None, None), 0);
    assert_eq!(initial_link_set(&sets, &pob, &[], None, None), 0);

    let print = skill_set_fingerprint(&pob);
    pob.active_skill_set = Some(10);
    assert_eq!(skill_set_fingerprint(&pob), print);
    let mut renamed = pob.clone();
    renamed.skill_sets[1].title = "다른 세트".into();
    let mut reordered = pob.clone();
    reordered.skill_sets.swap(0, 1);
    let mut shorter = pob.clone();
    shorter.skill_sets.pop();
    for changed in [renamed, reordered, shorter] {
        assert_ne!(skill_set_fingerprint(&changed), print);
    }

    for (set, title) in pob
        .skill_sets
        .iter_mut()
        .zip(["Level 1", "Level 12", "Level 30"])
    {
        set.title = title.into();
    }
    pob.game = Game::Poe2;
    let all = [true; 3];
    assert_eq!(initial_link_set(&sets, &pob, &all, Some(1), Some(35)), 1);
    assert_eq!(initial_link_set(&sets, &pob, &all, Some(2), Some(15)), 1);
    assert_eq!(initial_link_set(&sets, &pob, &all, None, Some(40)), 1);
    assert_eq!(initial_link_set(&sets, &pob, &all, Some(2), Some(5)), 1);

    pob.active_skill_set = Some(30);
    pob.skill_sets[2].title = "Level 60".into();
    let sets = [0, 2].map(link_set);
    assert_eq!(initial_link_set(&sets, &pob, &all, Some(0), Some(20)), 0);
    assert_eq!(initial_link_set(&sets, &pob, &all, Some(1), Some(20)), 1);
    let sets = [0, 1, 2].map(link_set);
    assert_eq!(initial_link_set(&sets, &pob, &all, Some(0), Some(20)), 1);
}

#[test]
fn item_copy_opens_menu_without_waiting_for_capture() {
    let mut menu = MenuState::default();
    let search = SearchStrings { lists: Vec::new() };
    let templates = TemplateCache::default();
    let id = menu.begin_omni(
        1,
        OmniProfile::ShortLong,
        100,
        Fallback::Search,
        None,
        Default::default(),
    );
    pending_capture(&mut menu, id);
    assert!(menu.omni_copy(id, 1, Some(RING.into())));
    let effect = menu.omni_effect(
        OmniContext::new(&Default::default()),
        1,
        item,
        &search,
        || unreachable!(),
        &templates,
    );
    assert!(matches!(
        effect,
        MenuEffect::ItemMenu(menu) if menu.entries.first().is_some_and(|entry|
            entry.urls == ["https://www.poewiki.net/wiki/Rings"])
    ));
    assert!(menu.omni.is_none());
    assert!(!menu.complete_capture(id, 1, stash()));
    assert!(!menu.omni_hold(1, ActionPhase::Long, 300, 200));
}

#[test]
fn korean_poe1_map_copy_opens_map_info_with_item_links() {
    let mut menu = MenuState::new(Game::Poe1);
    let id = menu.begin_omni(
        1,
        OmniProfile::ShortLong,
        100,
        Fallback::Search,
        None,
        Default::default(),
    );
    pending_capture(&mut menu, id);
    assert!(menu.omni_copy(id, 1, Some(MAP.into())));
    let effect = menu.omni_effect(
        OmniContext::new(&Default::default()),
        1,
        item,
        &SearchStrings { lists: Vec::new() },
        || unreachable!(),
        &TemplateCache::default(),
    );
    let MenuEffect::MapInfo { report, links } = effect else {
        panic!("한국어 지도 복사에서 위험도 보고서를 열어야 합니다");
    };
    assert_eq!(report.tier, Some(16));
    assert_eq!(report.mods[0].label, "물리 피해 반사");
    assert!(
        links
            .entries
            .iter()
            .any(|entry| entry.label == "위키(영문): 지도")
    );
    assert!(menu.omni.is_none());
}

/// 3.30 팩은 `Map`과 `MapKey`의 표시 이름이 모두 "지도"이고, 일반 지도 베이스는 `MapKey`다.
#[test]
fn poe1_map_key_copy_opens_map_info() {
    let mut pack = PACK.clone();
    let label = pack.names.item_classes[&"Map".into()].clone();
    pack.names.item_classes.insert("MapKey".into(), label);
    pack.items.bases.insert(
        "MapKeyTier7".into(),
        BaseEntry {
            en: "Map (Tier 7)".into(),
            ko: "지도 (7등급)".into(),
            class: "MapKey".into(),
            armour: false,
            evasion: false,
            energy_shield: false,
        },
    );
    let clip = "아이템 종류: 지도
아이템 희귀도: 희귀
견본 돌
지도 (7등급)
--------
아이템 희귀도: +35% (augmented)
--------
몬스터에게 걸리는 저주 효과 40% 감폭
";
    assert_eq!(
        item_text::parse(clip, &pack).unwrap().class.as_str(),
        "MapKey"
    );
    let request = join(OmniProfile::Immediate, Some(clip), stash(), Hold::Short);
    let decision = decide_for_test(
        &request,
        |clip| item_text::parse(clip, &pack).map(|item| (item, &pack)),
        Fallback::Search,
    );
    let Decision::Item(MenuEffect::MapInfo { report, .. }) = decision else {
        panic!("3.30 지도 복사에서 위험도 보고서를 열어야 합니다");
    };
    assert_eq!(report.tier, Some(7));
    assert_eq!(report.mods[0].id, "monster_less_curse");
}

#[test]
fn poe2_waystone_copy_opens_map_info() {
    let mut pack = PACK.clone();
    pack.meta.game = Game::Poe2;
    // 견본 팩의 `Map` 종류 이름은 PoE1의 "지도"다. 실제 PoE2 팩에서는 "경로석"이다.
    let clip = "아이템 종류: 지도
아이템 희귀도: 희귀
견본 경로석
경로석 (15등급)
--------
경로석 등급: 15
경로석 출현 확률: +170% (augmented)
--------
플레이어 저항 최대치 -8%
";
    let request = join(OmniProfile::Immediate, Some(clip), stash(), Hold::Short);
    let decision = decide_poe2(&request, &pack);
    let Decision::Item(MenuEffect::MapInfo { report, .. }) = decision else {
        panic!("PoE2 경로석 복사에서 위험도 보고서를 열어야 합니다");
    };
    assert_eq!(report.tier, Some(15));
    assert_eq!(report.waystone.unwrap().waystone_chance, Some(170));
    assert_eq!(report.mods[0].id, "poe2_max_res");
}

#[test]
fn disabled_map_info_keeps_the_poe1_item_menu() {
    let mut settings = Settings::default();
    settings.map_info.enabled = false;
    let mut menu = MenuState::new(Game::Poe1);
    let id = menu.begin_omni(
        1,
        OmniProfile::Immediate,
        100,
        Fallback::Search,
        None,
        Default::default(),
    );
    assert!(menu.omni_copy(id, 1, Some(MAP.into())));
    let effect = menu.omni_effect(
        OmniContext::new(&settings),
        1,
        item,
        &SearchStrings { lists: Vec::new() },
        || unreachable!(),
        &TemplateCache::default(),
    );
    assert!(matches!(
        effect,
        MenuEffect::ItemMenu(links) if links.entries.iter().any(|entry| entry.label == "위키(영문): 지도")
    ));
}

#[test]
fn item_with_no_entries_says_it_is_unsupported() {
    let request = join(OmniProfile::Immediate, Some(CURRENCY), stash(), Hold::Down);
    assert!(matches!(
        decide_for_test(&request, item, Fallback::Search),
        Decision::Item(MenuEffect::Notice(notice)) if notice.text == "미지원 아이템"
    ));
}

#[test]
fn gem_class_without_id_waits_then_menu_or_unsupported_notice() {
    let text = GEM.replace("화염구", "미등록 젬");
    for profile in [OmniProfile::Immediate, OmniProfile::ShortLong] {
        let decision = |hold| {
            decide_for_test(
                &join(profile, Some(&text), tree(), hold),
                item,
                Fallback::Search,
            )
        };
        assert!(matches!(decision(Hold::Down), Decision::WaitForHold));
        assert!(matches!(
            decision(Hold::Short),
            Decision::Item(MenuEffect::ItemMenu(ItemMenu { entries, .. })) if entries[0].label == "위키(영문): 스킬 젬"
        ));
        assert!(matches!(
            decision(Hold::Long),
            Decision::Item(MenuEffect::Notice(notice)) if notice.text == "미지원 젬"
        ));
    }
}

const UNKNOWN_CLASS: &str =
    "아이템 종류: 견본 새 종류\n아이템 희귀도: 일반\n견본 아이템\n--------\n";

#[test]
fn unknown_class_item_on_stash_short_press_says_it_is_unsupported() {
    let request = join(
        OmniProfile::ShortLong,
        Some(UNKNOWN_CLASS),
        stash(),
        Hold::Short,
    );
    assert!(matches!(
        decide_for_test(&request, item, Fallback::Search),
        Decision::Item(MenuEffect::Notice(notice)) if notice.text == "미지원 아이템"
    ));
}

#[test]
fn unknown_class_item_long_press_in_town_never_purchases() {
    let request = join(
        OmniProfile::ShortLong,
        Some(UNKNOWN_CLASS),
        CaptureResult::NoMatch,
        Hold::Long,
    );
    assert!(matches!(
        decide_for_test(&request, item, Fallback::Search),
        Decision::Item(MenuEffect::Notice(notice)) if notice.text == "미지원 아이템"
    ));
}

#[test]
fn unknown_class_item_omni_shows_a_short_unsupported_notice() {
    let mut menu = MenuState::default();
    let search = SearchStrings { lists: Vec::new() };
    let templates = TemplateCache::default();
    let id = menu.begin_omni(
        1,
        OmniProfile::Immediate,
        100,
        Fallback::Search,
        None,
        Default::default(),
    );
    pending_capture(&mut menu, id);
    assert!(menu.complete_capture(id, 1, stash()));
    assert!(menu.omni_copy(id, 1, Some(UNKNOWN_CLASS.into())));
    let effect = menu.omni_effect(
        OmniContext::new(&Default::default()),
        1,
        item,
        &search,
        || panic!("아이템에 화면 감지 맥락을 검사함"),
        &templates,
    );
    assert!(matches!(
        effect,
        MenuEffect::Notice(notice) if notice.text == "미지원 아이템"
    ));
}

#[test]
fn stash_item_short_press_never_searches() {
    let mut menu = MenuState::default();
    let search = SearchStrings { lists: Vec::new() };
    let templates = TemplateCache::default();
    let id = menu.begin_omni(
        1,
        OmniProfile::ShortLong,
        100,
        Fallback::Search,
        None,
        Default::default(),
    );
    pending_capture(&mut menu, id);
    assert!(menu.complete_capture(id, 1, stash()));
    assert!(menu.omni_hold(1, ActionPhase::Short, 150, 200));
    assert!(menu.omni_copy(id, 1, Some(RING.into())));
    let effect = menu.omni_effect(
        OmniContext::new(&Default::default()),
        1,
        item,
        &search,
        || panic!("아이템에 화면 감지 맥락을 검사함"),
        &templates,
    );
    assert!(matches!(effect, MenuEffect::ItemMenu(_)));
    assert_eq!(menu.take_detect_outcome(), None);
}

fn resolve_search(request: OmniJoin) -> MenuEffect {
    use exile_core::search_strings::{Entry, EntryBody, List};
    let entry = Entry {
        name: "a".into(),
        body: EntryBody::Strings(vec!["a".into()]),
        when: vec![],
    };
    let search = SearchStrings {
        lists: vec![List {
            enabled: true,
            id: "stash".into(),
            name: "보관함".into(),
            entries: vec![entry.clone(), entry],
        }],
    };
    let mut menu = MenuState::default();
    menu.begin_omni(
        2,
        request.profile,
        0,
        Fallback::Search,
        None,
        request.modifiers,
    );
    menu.omni.as_mut().unwrap().join = request;
    menu.omni_effect(
        OmniContext::new(&Default::default()),
        2,
        item,
        &search,
        || Ok(screen_context()),
        &TemplateCache::default(),
    )
}

/// 정규식을 끄면 스마트키는 목록 화면을 찾지도, 정규식 창을 열지도 않는다. 나머지 일은 그대로 한다.
#[test]
fn regex_switch_keeps_the_omni_key_from_opening_the_window() {
    let search = SearchStrings::parse(
        Path::new("search_strings.toml"),
        "[[list]]\nid = 'stash'\nname = '보관함'\n",
    )
    .unwrap();
    let mut settings = Settings::default();
    for (enabled, opens) in [(true, true), (false, false)] {
        settings.search_strings.enabled = enabled;
        let modifiers = OmniModifiers::new(&settings, false);
        let targets: Vec<_> = super::search::detection_lists(Game::Poe1, &search, modifiers)
            .map(|(id, _)| id)
            .collect();
        assert_eq!(targets.contains(&"stash"), enabled);
        assert!(targets.contains(&PASSIVE_TREE_ID) && targets.contains(&BETRAYAL_ID));

        let press = |clip, screen, hold| {
            resolve_search(OmniJoin {
                modifiers,
                screen,
                ..join(OmniProfile::ShortLong, clip, CaptureResult::NoMatch, hold)
            })
        };
        let completed = |result| Screen::Completed(screen_context(), result);
        assert!(!matches!(
            press(None, completed(CaptureResult::NoMatch), Hold::Short),
            MenuEffect::Notice(_)
        ));
        for screen in [
            completed(CaptureResult::NoMatch),
            completed(stash()),
            Screen::HdrUnknown,
            Screen::NoTargets,
        ] {
            assert_eq!(
                matches!(press(None, screen, Hold::Short), MenuEffect::Open(_)),
                opens
            );
        }
        assert!(matches!(
            press(None, completed(tree()), Hold::Short),
            MenuEffect::Tree
        ));
        assert!(matches!(
            press(None, completed(CaptureResult::NoMatch), Hold::Long),
            MenuEffect::Purchase
        ));
        assert!(matches!(
            press(
                None,
                completed(CaptureResult::Error("x".into())),
                Hold::Short
            ),
            MenuEffect::Notice(_)
        ));
        assert!(matches!(
            press(Some(MAP), completed(CaptureResult::NoMatch), Hold::Short),
            MenuEffect::MapInfo { .. }
        ));
    }
}

#[cfg(windows)]
pub(crate) fn long_press_without_item(profile: OmniProfile) -> MenuEffect {
    resolve_search(join(profile, None, CaptureResult::NoMatch, Hold::Long))
}

#[test]
fn non_item_copy_goes_to_screen_branch() {
    let request = join(OmniProfile::Immediate, Some(CHAT), stash(), Hold::Down);
    assert!(matches!(
        resolve_search(request),
        MenuEffect::Open(MenuRequest::Detected(list_id)) if list_id == "stash"
    ));
}

#[test]
fn item_long_press_in_town_no_purchase() {
    let request = join(
        OmniProfile::ShortLong,
        Some(RING),
        CaptureResult::NoMatch,
        Hold::Long,
    );
    assert!(matches!(
        decide_for_test(&request, item, Fallback::Search),
        Decision::Item(MenuEffect::ItemMenu(_))
    ));
}

#[test]
fn empty_copy_goes_to_screen_branch() {
    for clip in [None, Some("")] {
        let mut request = join(
            OmniProfile::Immediate,
            clip,
            CaptureResult::NoMatch,
            Hold::Down,
        );
        assert!(matches!(
            resolve_search(join(
                request.profile,
                clip,
                CaptureResult::NoMatch,
                request.hold
            )),
            MenuEffect::Open(MenuRequest::All)
        ));
        request.screen = Screen::Waiting(None);
        assert!(matches!(
            decide_for_test(&request, item, Fallback::Search),
            Decision::Wait
        ));
    }
}

#[test]
fn tree_detected_beats_long_purchase() {
    let request = join(OmniProfile::ShortLong, None, tree(), Hold::Long);
    assert!(matches!(
        decide_for_test(&request, item, Fallback::Search),
        Decision::Tree
    ));
}

#[test]
fn shortlong_waits_for_short_or_long_when_not_item_or_tree() {
    let mut request = join(
        OmniProfile::ShortLong,
        None,
        CaptureResult::NoMatch,
        Hold::Down,
    );
    assert!(matches!(
        decide_for_test(&request, item, Fallback::Search),
        Decision::Wait
    ));
    request.hold = Hold::Long;
    assert!(matches!(
        decide_for_test(&request, item, Fallback::Search),
        Decision::Purchase
    ));
    request.hold = Hold::Short;
    assert!(matches!(
        resolve_search(request),
        MenuEffect::Open(MenuRequest::All)
    ));
}

#[test]
fn guide_select_fallback_opens_guide_select_after_no_match() {
    let request = join(
        OmniProfile::Immediate,
        None,
        CaptureResult::NoMatch,
        Hold::Down,
    );
    assert!(matches!(
        decide_for_test(&request, item, Fallback::GuideSelect),
        Decision::GuideSelect
    ));
}

#[test]
fn capture_error_is_search_error() {
    let request = join(
        OmniProfile::Immediate,
        None,
        CaptureResult::Error("DXGI_ERROR_DEVICE_REMOVED private-dir-xyz".into()),
        Hold::Down,
    );
    let MenuEffect::Notice(notice) = resolve_search(request) else {
        panic!("캡처 오류 알림이 없습니다");
    };
    assert_eq!(
        notice.text,
        "게임 화면을 캡처하지 못했습니다. 게임 창을 활성화하고 다시 시도하세요"
    );
}

#[test]
fn capture_failure_is_silenced_only_for_a_known_stale_context() {
    let request = CaptureContext {
        hdr: false,
        client_size: (1920, 1080),
        scale: 1.0,
        method: CaptureMethod::GraphicsCapture,
    };
    let resized = CaptureContext {
        client_size: (1280, 720),
        ..request.clone()
    };
    let search = SearchStrings { lists: Vec::new() };
    let templates = TemplateCache::default();

    for (live, stale) in [
        (Ok(resized.clone()), true),
        (Ok(request), false),
        (Err("현재 화면 정보를 읽을 수 없습니다".into()), false),
    ] {
        let mut menu = MenuState::default();
        let id = menu.begin_omni(
            1,
            OmniProfile::Immediate,
            100,
            Fallback::Search,
            None,
            Default::default(),
        );
        pending_capture(&mut menu, id);
        assert!(menu.complete_capture(id, 1, CaptureResult::Error("캡처 오류".into())));
        assert!(menu.omni_copy(id, 1, None));
        let effect = menu.omni_effect(
            OmniContext::new(&Default::default()),
            1,
            item,
            &search,
            || live,
            &templates,
        );

        if stale {
            assert!(matches!(effect, MenuEffect::None));
            assert_eq!(menu.last_context, Some(resized.clone()));
            assert_eq!(menu.take_detect_outcome(), None);
        } else {
            assert!(
                matches!(effect, MenuEffect::Notice(notice) if notice.text == "게임 화면을 캡처하지 못했습니다. 게임 창을 활성화하고 다시 시도하세요")
            );
            assert_eq!(
                menu.take_detect_outcome(),
                Some(DetectOutcome::CaptureError)
            );
        }
        assert!(menu.open.is_none());
        assert!(!menu.complete_capture(id, 1, CaptureResult::NoMatch));
    }
}

#[test]
fn capture_error_does_not_gate_purchase_or_guide_fallback() {
    let search = SearchStrings { lists: Vec::new() };
    let templates = TemplateCache::default();
    for (profile, fallback) in [
        (OmniProfile::ShortLong, Fallback::Search),
        (OmniProfile::Immediate, Fallback::GuideSelect),
    ] {
        let mut menu = MenuState::default();
        let id = menu.begin_omni(1, profile, 100, fallback, None, Default::default());
        pending_capture(&mut menu, id);
        assert!(menu.complete_capture(id, 1, CaptureResult::Error("캡처 오류".into())));
        assert!(menu.omni_copy(id, 1, None));
        if profile == OmniProfile::ShortLong {
            assert!(menu.omni_hold(1, ActionPhase::Long, 300, 200));
        }
        let effect = menu.omni_effect(
            OmniContext::new(&Default::default()),
            1,
            item,
            &search,
            || panic!("구매와 가이드 폴백에는 캡처 오류를 표시하지 않는다"),
            &templates,
        );
        assert!(matches!(
            (profile, effect),
            (OmniProfile::ShortLong, MenuEffect::Purchase)
                | (OmniProfile::Immediate, MenuEffect::GuideSelect)
        ));
    }
}

#[test]
fn hold_after_boundaries() {
    assert_eq!(hold_after(1000, 1199, false, 200), Hold::Down);
    assert_eq!(hold_after(1000, 1200, false, 200), Hold::Long);
    assert_eq!(hold_after(1000, 1150, true, 200), Hold::Short);
    assert_eq!(hold_after(1000, 1200, true, 200), Hold::Long);
    assert_eq!(hold_after(u32::MAX - 50, 148, false, 200), Hold::Down);
    assert_eq!(hold_after(u32::MAX - 50, 149, false, 200), Hold::Long);
    assert_eq!(hold_after(1000, 999, false, 200), Hold::Down);
    assert_eq!(hold_after(1000, 999, true, 200), Hold::Short);
}

#[test]
fn omni_timer_delay_handles_wrapped_and_reversed_ticks() {
    let mut menu = MenuState::default();
    let pressed = u32::MAX - 50;
    let id = menu.begin_omni(
        1,
        OmniProfile::Immediate,
        pressed,
        Fallback::Search,
        None,
        Default::default(),
    );
    assert!(menu.omni_copy(id, 1, Some(GEM.into())));
    assert!(matches!(
        menu.omni_effect(
            OmniContext::new(&Default::default()),
            1,
            item,
            &SearchStrings { lists: Vec::new() },
            || unreachable!(),
            &TemplateCache::default(),
        ),
        MenuEffect::None
    ));
    assert_eq!(menu.omni_delay(1, pressed - 1, 200), Some(200));
    assert!(!menu.omni_timer(1, pressed - 1, 200));
    assert_eq!(menu.omni_delay(1, 148, 200), Some(1));
    assert!(menu.omni_timer(1, 149, 200));
}

#[test]
fn immediate_timer_arms_only_while_a_gem_is_held() {
    let mut menu = MenuState::default();
    let search = SearchStrings { lists: Vec::new() };
    // 보여 줄 것이 없는 화폐는 기다리지 않고 바로 미지원 알림을 낸다.
    for (text, expected, notice) in [
        (None, None, false),
        (Some(CURRENCY), None, true),
        (Some(GEM), Some(150), false),
    ] {
        let id = menu.begin_omni(
            1,
            OmniProfile::Immediate,
            100,
            Fallback::Search,
            None,
            Default::default(),
        );
        assert_eq!(menu.omni_delay(1, 150, 200), None);
        assert!(menu.omni_copy(id, 1, text.map(str::to_owned)));
        let effect = menu.omni_effect(
            OmniContext::new(&Default::default()),
            1,
            item,
            &search,
            || unreachable!(),
            &TemplateCache::default(),
        );
        assert_eq!(matches!(effect, MenuEffect::Notice(_)), notice);
        assert!(notice || matches!(effect, MenuEffect::None));
        assert_eq!(menu.omni_delay(1, 150, 200), expected);
        assert_eq!(menu.omni_delay(2, 150, 200), None);
    }
    assert!(!menu.omni_timer(1, 299, 200));
    assert!(menu.omni_timer(1, 300, 200));
    assert!(matches!(
        menu.omni_effect(
            OmniContext::new(&Default::default()),
            1,
            item,
            &search,
            || unreachable!(),
            &TemplateCache::default()
        ),
        MenuEffect::GemLinks { .. }
    ));
    assert_eq!(menu.omni_delay(1, 300, 200), None);
}

#[test]
fn immediate_release_before_copy_never_arms_long_hold() {
    let mut menu = MenuState::default();
    let search = SearchStrings { lists: Vec::new() };
    let id = menu.begin_omni(
        1,
        OmniProfile::Immediate,
        100,
        Fallback::GuideSelect,
        None,
        Default::default(),
    );
    assert!(menu.omni_hold(1, ActionPhase::Release, 299, 200));
    assert!(
        menu.prepare_detection(Err("HDR".into()), &search, &TemplateCache::default(),)
            .is_none()
    );
    assert!(menu.omni_copy(id, 1, Some(GEM.into())));
    assert!(matches!(
        menu.omni_effect(
            OmniContext::new(&Default::default()),
            1,
            item,
            &search,
            || unreachable!(),
            &TemplateCache::default()
        ),
        MenuEffect::ItemMenu(_)
    ));
    assert!(!menu.omni_timer(1, 301, 200));
}

#[test]
fn stale_join_results_cannot_replace_or_reopen_a_request() {
    let mut state = MenuState::default();
    let search = SearchStrings { lists: Vec::new() };
    let mut paste = PasteState::default();
    let first = state.begin_omni(
        1,
        OmniProfile::ShortLong,
        100,
        Fallback::Search,
        None,
        Default::default(),
    );
    let latest = state.begin_omni(
        2,
        OmniProfile::ShortLong,
        200,
        Fallback::Search,
        None,
        Default::default(),
    );
    assert!(!state.omni_copy(first, 2, Some(GEM.into())));
    assert!(!state.omni_copy(latest, 1, Some(GEM.into())));
    assert!(!state.omni_copy_outcome(PasteOutcome::CopyCancelled { id: first }, 2));
    assert!(!state.omni_copy_outcome(
        PasteOutcome::CopyFailed {
            id: latest,
            error: "clipboard unavailable".into(),
        },
        1
    ));
    assert!(state.take_notices().is_empty());
    assert!(!state.omni_hold(1, ActionPhase::Long, 400, 200));
    assert!(state.omni_copy(latest, 2, Some(GEM.into())));
    assert!(state.omni_hold(2, ActionPhase::Long, 400, 200));
    assert!(matches!(
        state.omni_effect(
            OmniContext::new(&Default::default()),
            2,
            item,
            &search,
            || unreachable!(),
            &TemplateCache::default()
        ),
        MenuEffect::GemLinks { .. }
    ));
    assert!(!state.omni_copy(latest, 2, None));
    assert!(!state.omni_hold(2, ActionPhase::Short, 410, 200));
    assert!(matches!(
        state.omni_effect(
            OmniContext::new(&Default::default()),
            2,
            item,
            &search,
            || unreachable!(),
            &TemplateCache::default()
        ),
        MenuEffect::None
    ));

    let next = state.begin_omni(
        2,
        OmniProfile::Immediate,
        500,
        Fallback::Search,
        None,
        Default::default(),
    );
    assert!(state.sync_view_generation(&mut paste, 1));
    assert!(!state.omni_copy(next, 2, Some(GEM.into())));
}

#[test]
fn anointed_amulet_menu_leads_with_the_oil_recipe() {
    let db = exile_core::anoints::AnointDatabase::parse(
        Game::Poe1,
        r#"{"amulets":[{"name":"Doom","oils":[1,2,3],"stats":[]}],"rings":[]}"#,
    )
    .unwrap();
    let clip = "아이템 종류: 목걸이
아이템 희귀도: 희귀
파멸 부적
견본 목걸이
--------
아이템 레벨: 84
--------
Allocates Doom (enchant)
--------
최대 생명력 +40
";
    let request = join(OmniProfile::Immediate, Some(clip), stash(), Hold::Short);
    let decide = |enabled: bool| {
        let mut settings = Settings::default();
        settings.anoints.enabled = enabled;
        decide_by(
            Game::Poe1,
            &request,
            |clip: &str| item_text::parse(clip, &PACK).map(|i| (i, &*PACK)),
            &OmniContext {
                recipes: Some(&db),
                ..OmniContext::new(&settings)
            },
            Fallback::Search,
        )
    };
    let Decision::Item(MenuEffect::ItemMenu(menu)) = decide(true) else {
        panic!("도유한 목걸이는 아이템 메뉴를 열어야 합니다");
    };
    assert_eq!(
        menu.notes.first().map(String::as_str),
        Some("성유: Clear, Sepia, Amber")
    );
    let off = decide(false);
    assert!(
        !matches!(&off, Decision::Item(MenuEffect::ItemMenu(menu)) if menu.notes.iter().any(|note| note.starts_with("성유"))),
        "성유 / 감정 기능을 끄면 조합을 적지 않습니다"
    );
}

#[test]
fn rune_ninja_routing() {
    use exile_core::rune_ninja::{RUNESHAPING_CONTROLLER_ID, RUNESHAPING_ID};
    let search = SearchStrings::parse(
        std::path::Path::new("search_strings.toml"),
        "[[list]]
id='runeshaping'
name='Legacy'
[[list]]
id='runeshaping_controller'
name='Legacy2'",
    )
    .unwrap();
    for (controller, id) in [(false, RUNESHAPING_ID), (true, RUNESHAPING_CONTROLLER_ID)] {
        for (game, enabled, active) in [
            (Game::Poe2, true, true),
            (Game::Poe2, false, false),
            (Game::Poe1, true, false),
        ] {
            let mut menu = MenuState::new(game);
            let mut settings = Settings::default();
            settings.rune_ninja.enabled = enabled;
            settings.prices.controller_mode = controller;
            let modifiers = OmniModifiers::new(&settings, false);
            assert_eq!(
                super::search::detection_lists(game, &search, modifiers)
                    .filter(|(key, _)| *key == id)
                    .count(),
                usize::from(active)
            );
            assert_eq!(
                super::search::detection_lists(game, &search, modifiers)
                    .filter(|(_, name)| name.starts_with("Legacy"))
                    .count(),
                2
            );
            let j = join(
                OmniProfile::Immediate,
                None,
                CaptureResult::Detected { list_id: id.into() },
                Hold::Short,
            );
            if !active {
                assert!(matches!(
                    decide_by(
                        game,
                        &j,
                        item,
                        &OmniContext::new(&settings),
                        Fallback::Search,
                    ),
                    Decision::Search
                ));
            }
            let request = menu.begin_omni(
                1,
                OmniProfile::Immediate,
                100,
                Fallback::Search,
                None,
                modifiers,
            );
            pending_capture(&mut menu, request);
            let image = exile_core::detect::Image::new(2, 1, vec![42; 8]).unwrap();
            assert!(menu.complete_capture(
                request,
                1,
                CaptureResult::RuneNinja(crate::capture_worker::RuneCapture {
                    image: image.clone(),
                    controller_mode: controller
                })
            ));
            assert!(menu.omni_copy(request, 1, None));
            let effect = menu.omni_effect(
                OmniContext::new(&Default::default()),
                1,
                item,
                &search,
                || {
                    Ok(CaptureContext {
                        hdr: false,
                        client_size: (1920, 1080),
                        scale: 1.,
                        method: CaptureMethod::GraphicsCapture,
                    })
                },
                &TemplateCache::default(),
            );
            if !active {
                assert!(!matches!(effect, MenuEffect::RuneNinja { .. }));
                continue;
            }
            let MenuEffect::RuneNinja { id, capture } = effect else {
                panic!("missing Rune Ninja effect")
            };
            assert_eq!(id, request);
            assert_eq!(capture.image, image);
            assert_eq!(capture.controller_mode, controller);
            let app = gpui::TestAppContext::single();
            let cx = app.to_async();
            let mut ninja = crate::rune_ninja::RuneNinjaController::default();
            ninja.on_omni_press(1, false);
            let (tx, rx) = std::sync::mpsc::channel();
            ninja.start(
                &cx,
                crate::rune_ninja::Target {
                    generation: 1,
                    rect: exile_core::geometry::PhysicalRect {
                        x: 0,
                        y: 0,
                        width: 1920,
                        height: 1080,
                    },
                    scale: 1.,
                    pid: 0,
                },
                id,
                capture,
                &Settings {
                    rune_ninja: exile_core::settings::RuneNinjaSettings {
                        hold_ctrl: false,
                        ..settings.rune_ninja.clone()
                    },
                    ..settings.clone()
                },
                move |token, result| tx.send((token, result)).unwrap(),
            );
            app.run_until_parked();
            let (token, result) = rx.try_recv().unwrap();
            assert_eq!(token, request);
            if !exile_platform::ocr::available_languages().is_empty() {
                let output = result.unwrap();
                assert!(output.rows.is_empty());
                assert!(output.debug.is_none());
            }
        }
    }
}

#[test]
fn long_omni_on_a_stash_tab_item_opens_stash_prices_when_enabled() {
    let clip =
        "아이템 종류: 화폐\n아이템 희귀도: 화폐\nOrb of Transmutation\n--------\n중첩 개수: 7/40\n";
    let decide = |game, enabled, hold| {
        let mut pack = PACK.clone();
        pack.meta.game = game;
        let parse = |clip: &str| item_text::parse(clip, &pack).map(|i| (i, &pack));
        let request = join(OmniProfile::ShortLong, Some(clip), stash(), hold);
        let mut settings = Settings::default();
        settings.stash_ninja.enabled = enabled;
        decide_by(
            game,
            &request,
            parse,
            &OmniContext::new(&settings),
            Fallback::Search,
        )
    };
    for game in Game::ALL {
        assert!(matches!(
            decide(game, true, Hold::Down),
            Decision::WaitForHold
        ));
        // 두 게임 배치 자료 모두 화폐 탭에 변화의 오브가 있다.
        assert!(matches!(
            decide(game, true, Hold::Long),
            Decision::Item(MenuEffect::StashNinja {name,..}) if name == "Orb of Transmutation"
        ));
    }
    for (game, enabled, hold) in [
        (Game::Poe2, true, Hold::Short),
        (Game::Poe2, false, Hold::Long),
        (Game::Poe1, false, Hold::Long),
    ] {
        assert!(!matches!(
            decide(game, enabled, hold),
            Decision::Item(MenuEffect::StashNinja { .. }) | Decision::WaitForHold
        ));
    }
}

#[test]
fn stash_prices_skip_items_whose_base_differs_from_the_name() {
    let mut pack = PACK.clone();
    pack.meta.game = Game::Poe2;
    let request = join(OmniProfile::ShortLong, Some(RING), stash(), Hold::Long);
    let mut settings = Settings::default();
    settings.stash_ninja.enabled = true;
    let parse = |clip: &str| item_text::parse(clip, &pack).map(|i| (i, &pack));
    assert!(!matches!(
        decide_by(
            Game::Poe2,
            &request,
            parse,
            &OmniContext::new(&settings),
            Fallback::Search,
        ),
        Decision::Item(MenuEffect::StashNinja { .. }) | Decision::WaitForHold
    ));
}

#[test]
fn omni_alt_is_kept_for_the_press_that_started_it() {
    let mut menu = MenuState::default();
    for alt in [true, false] {
        let modifiers = OmniModifiers {
            alt,
            ..Default::default()
        };
        let id = menu.begin_omni(
            7,
            OmniProfile::ShortLong,
            100,
            Fallback::Search,
            None,
            modifiers,
        );
        assert!(!menu.omni_copy(id, 6, None));
        assert_eq!(menu.omni.as_ref().unwrap().join.modifiers.alt, alt);
    }
}

#[test]
fn screen_without_valid_targets_keeps_invalid_names() {
    let mut menu = MenuState::default();
    let search = SearchStrings::parse(
        Path::new("search_strings.toml"),
        "[[list]]\nid='stash'\nname='보관함'",
    )
    .unwrap();
    let context = screen_context();
    let error = crate::calibration_store::TemplateError {
        context: context.clone(),
        missing: true,
        message: "PNG".into(),
    };
    let templates = TemplateCache([("stash".into(), vec![Err(error)])].into());
    let id = menu.begin_omni(
        1,
        OmniProfile::Immediate,
        0,
        Fallback::Search,
        None,
        Default::default(),
    );
    assert!(
        menu.prepare_detection(Ok(context), &search, &templates)
            .is_none()
    );
    assert!(menu.omni_copy(id, 1, None));
    let effect = menu.omni_effect(
        OmniContext::new(&Default::default()),
        1,
        item,
        &search,
        || unreachable!(),
        &templates,
    );
    assert!(matches!(effect, MenuEffect::None));
    assert_eq!(
        menu.take_detect_outcome(),
        Some(DetectOutcome::NeedsCalibration(vec!["보관함".into()]))
    );
    assert!(
        menu.take_notices()
            .iter()
            .any(|n| n.text == "다시 보정 필요: 보관함")
    );
}

#[test]
fn screen_hdr_unknown_still_allows_long_purchase() {
    let mut menu = MenuState::default();
    let search = SearchStrings { lists: vec![] };
    let templates = TemplateCache::default();
    let id = menu.begin_omni(
        1,
        OmniProfile::ShortLong,
        0,
        Fallback::Search,
        None,
        Default::default(),
    );
    assert!(
        menu.prepare_detection(Err("HDR".into()), &search, &templates)
            .is_none()
    );
    assert!(menu.omni_copy(id, 1, None));
    assert!(menu.omni_hold(1, ActionPhase::Long, 500, 200));
    let effect = menu.omni_effect(
        OmniContext::new(&Default::default()),
        1,
        item,
        &search,
        || unreachable!(),
        &templates,
    );
    assert!(matches!(effect, MenuEffect::Purchase));
    assert!(menu.take_notices().is_empty());
}

#[test]
fn screen_change_after_detection_rejects_tree() {
    let mut menu = MenuState::default();
    let id = menu.begin_omni(
        1,
        OmniProfile::Immediate,
        0,
        Fallback::Search,
        None,
        Default::default(),
    );
    pending_capture(&mut menu, id);
    assert!(menu.complete_capture(id, 1, tree()));
    assert!(menu.omni_copy(id, 1, None));
    let resized = CaptureContext {
        client_size: (800, 600),
        ..screen_context()
    };
    let effect = menu.omni_effect(
        OmniContext::new(&Default::default()),
        1,
        item,
        &SearchStrings { lists: vec![] },
        || Ok(resized.clone()),
        &TemplateCache::default(),
    );
    assert!(matches!(effect, MenuEffect::None));
    assert_eq!(menu.last_context, Some(resized));
    assert_eq!(menu.take_detect_outcome(), None);
    assert!(!menu.complete_capture(id, 1, tree()));
}

#[test]
fn screen_replacement_a_b_a_rejects_first_reply() {
    let mut menu = MenuState::default();
    let [first, middle, latest] = [false, true, false].map(|alt| {
        let id = menu.begin_omni(
            1,
            OmniProfile::Immediate,
            0,
            Fallback::Search,
            None,
            OmniModifiers {
                alt,
                ..Default::default()
            },
        );
        pending_capture(&mut menu, id);
        id
    });
    assert!(!menu.complete_capture(first, 1, tree()));
    assert!(!menu.complete_capture(middle, 1, tree()));
    assert!(!menu.complete_capture(latest, 2, tree()));
    assert!(menu.complete_capture(latest, 1, stash()));
    assert!(!menu.complete_capture(latest, 1, tree()));
}
