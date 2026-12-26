use std::sync::Arc;

use exile_core::{
    anoints::{AnointDatabase, anoint_notes, anointed_amulet},
    datapack::{DataPack, Names, is_hideout},
    detect::CaptureContext,
    game::Game,
    gem_links::{LinkSet, LinkTarget, links_for},
    geometry::PhysicalPoint,
    ids::AreaId,
    input::{ActionPhase, OmniProfile, elapsed_ticks},
    item_menu,
    item_text::{GemItem, ItemText, NotParsed},
    map_info::{parse_map, parse_waystone},
    pob::Pob,
    search_strings::{BETRAYAL_ID, EntryContext, PASSIVE_TREE_ID, SearchStrings},
    settings::{Feature, Settings},
};

use crate::{
    capture_worker::{CaptureResult, DetectTarget},
    copy::notice,
    paste::PasteOutcome,
    session::{NoticeLevel, Session, UiNotice},
};

use super::{
    DetectOutcome, MenuEffect, MenuState, PasteState, TemplateCache, capture_result,
    search::{RUNE_TARGETS, detection_lists, hdr_unknown, hdr_unknown_notice, invalid_notice},
};

/// 표시 중인 가이드 단계가 아니라 마지막 지역 진입 로그의 ID를 사용한다.
pub fn omni_profile(game: Game, area: Option<&AreaId>, names: &Names) -> OmniProfile {
    if game == Game::Poe1
        && area.is_some_and(|area| {
            area.as_str() == "1_3_17_1"
                || is_hideout(area)
                || names.areas.get(area).is_some_and(|entry| entry.is_town)
        })
    {
        OmniProfile::ShortLong
    } else {
        OmniProfile::Immediate
    }
}

/// 상류처럼 살 젬이 있을 때만 길게 누르기를 구매로 쓴다. 없으면 누르는 즉시 정규식을 찾는다.
pub(crate) fn hook_profile(session: &Session) -> OmniProfile {
    let profile = omni_profile(
        session.game(),
        session.last_area_for_omni(),
        &session.pack().names,
    );
    if profile == OmniProfile::ShortLong && session.purchase_targets().is_empty() {
        OmniProfile::Immediate
    } else {
        profile
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Hold {
    Down,
    Short,
    Long,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fallback {
    Search,
    GuideSelect,
}

/// 누를 때 정해지는 키 조합과 감지 대상. 같은 창에서도 누름마다 달라질 수 있다.
#[derive(Clone, Copy, Default)]
pub struct OmniModifiers {
    pub alt: bool,
    pub rune_target: Option<(&'static str, &'static str)>,
    /// 배신 화면을 찾는다. 치트시트를 켰을 때만이다.
    pub betrayal: bool,
    /// 정규식을 꺼서 목록 화면을 찾지 않고 정규식 창도 열지 않는다.
    pub lists_off: bool,
}

impl OmniModifiers {
    pub(crate) fn new(settings: &Settings, alt: bool) -> Self {
        let rune = &settings.rune_ninja;
        Self {
            alt,
            rune_target: rune
                .enabled
                .then_some(RUNE_TARGETS[usize::from(settings.prices.controller_mode)]),
            betrayal: settings.cheatsheets.enabled,
            lists_off: !Feature::SearchStrings.is_on(settings),
        }
    }
}

/// 복사와 화면 감지가 끝났을 때의 설정과 열린 창을 빌려 판정한다.
pub struct OmniContext<'a> {
    pub entries: EntryContext<'a>,
    pub settings: &'a Settings,
    pub character_confirmed: bool,
    pub anoints_open: bool,
    /// 에센스 탭의 창고 시세가 떠 있다. 시세를 또 열 일이 없어 길게 누르면 효과 표를 연다.
    pub essence_prices_open: bool,
    pub recipes: Option<&'a AnointDatabase>,
}

impl<'a> OmniContext<'a> {
    pub fn new(settings: &'a Settings) -> Self {
        Self {
            entries: EntryContext::default(),
            settings,
            character_confirmed: true,
            anoints_open: false,
            essence_prices_open: false,
            recipes: None,
        }
    }
}

pub(super) struct OmniJoin {
    pub(super) modifiers: OmniModifiers,
    pub(super) cursor: Option<PhysicalPoint>,
    pub(super) id: u64,
    pub(super) generation: u64,
    pub(super) profile: OmniProfile,
    pub(super) copy: Option<Option<String>>,
    pub(super) screen: Screen,
    pub(super) hold: Hold,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Unsupported {
    Item,
    /// 데이터 팩에 없는 가공 젬을 길게 눌렀다.
    Gem,
}

impl Unsupported {
    /// 데이터 팩은 앱이 스스로 받으므로 사용자에게 팩을 말하지 않는다.
    fn notice(self) -> UiNotice {
        let text = match self {
            Self::Item => "미지원 아이템",
            Self::Gem => "미지원 젬",
        };
        UiNotice::new("omni-unsupported", text, NoticeLevel::Info)
    }
}

#[expect(
    clippy::large_enum_variant,
    reason = "판정 직후 반환하는 효과를 위해 힙 할당하지 않는다"
)]
pub(super) enum Decision {
    Wait,
    WaitForHold,
    Item(MenuEffect),
    None,
    Tree,
    Betrayal,
    RuneNinja,
    Purchase,
    Search,
    GuideSelect,
}

pub(super) fn decide_by<'p>(
    game: Game,
    join: &OmniJoin,
    parse: impl FnOnce(&str) -> Result<(ItemText, &'p DataPack), NotParsed>,
    context: &OmniContext<'_>,
    fallback: Fallback,
) -> Decision {
    let Some(copy) = &join.copy else {
        return Decision::Wait;
    };
    let cursor = join.cursor;
    if let Some(clip) = copy.as_deref() {
        match parse(clip) {
            Ok((item, pack)) => {
                if let Some(gem) = item.gem.as_ref() {
                    let pob_action = |effect| {
                        Decision::Item(if context.character_confirmed {
                            effect
                        } else {
                            MenuEffect::Notice(UiNotice::new(
                                "gem-slot",
                                notice::CONFIRM_GEM_SLOT,
                                NoticeLevel::Info,
                            ))
                        })
                    };
                    match join.hold {
                        Hold::Down => return Decision::WaitForHold,
                        Hold::Long => {
                            let target = match gem {
                                GemItem::Cut(Some(gem)) => LinkTarget::Cut(gem.clone()),
                                GemItem::Cut(None) => {
                                    return Decision::Item(MenuEffect::Notice(
                                        Unsupported::Gem.notice(),
                                    ));
                                }
                                GemItem::Uncut { kind, .. } => LinkTarget::Uncut(*kind),
                            };
                            return pob_action(MenuEffect::GemLinks { target, cursor });
                        }
                        Hold::Short if let GemItem::Uncut { kind, level } = gem => {
                            return pob_action(MenuEffect::GemCut {
                                cursor,
                                kind: *kind,
                                level: *level,
                            });
                        }
                        Hold::Short => {}
                    }
                }
                let settings = context.settings;
                let essence_tooltip =
                    settings.cheatsheets.enabled && settings.cheatsheets.essence_tooltip;
                // 상류 omni-key.ahk:282: Stash-Ninja를 켜 두면 Alt+Omni일 때만 이 표를 연다.
                // 에센스 시세가 이미 떠 있으면 Alt 없이도 연다.
                if essence_tooltip
                    && (!settings.stash_ninja.enabled
                        || join.modifiers.alt
                        || context.essence_prices_open)
                    && let Some(table) = exile_core::essence::poe1_table(&item, pack)
                {
                    match join.hold {
                        Hold::Down => return Decision::WaitForHold,
                        Hold::Long => {
                            return Decision::Item(MenuEffect::EssenceTable { table, cursor });
                        }
                        Hold::Short => {}
                    }
                }
                let stock = settings
                    .anoints
                    .enabled
                    .then(|| exile_core::anoints::clipboard_stock(clip, pack))
                    .flatten();
                if context.anoints_open
                    && let Some((tier, count)) = stock
                {
                    return Decision::Item(match count {
                        Some(count) => MenuEffect::AnointsStock { tier, count },
                        None => MenuEffect::Notice(UiNotice::new(
                            "anoints-stock",
                            notice::STACK_COUNT_UNREAD,
                            NoticeLevel::Error,
                        )),
                    });
                }
                // 상류 omni-key.ahk 317~326행: 보관함 칸 이름이면 누르고 있는 동안 기다렸다가 연다.
                if settings.stash_ninja.enabled
                    && let Some(name) = stash_name(game, &item, pack)
                {
                    match join.hold {
                        Hold::Down => return Decision::WaitForHold,
                        Hold::Long => {
                            return Decision::Item(MenuEffect::StashNinja { name, cursor });
                        }
                        Hold::Short => {}
                    }
                }
                if let Some((tier, count)) = stock {
                    return Decision::Item(match count {
                        Some(count) => MenuEffect::AnointsStock { tier, count },
                        None => MenuEffect::OpenAnoints,
                    });
                }
                let parse_map_item = match game {
                    Game::Poe1 => parse_map,
                    Game::Poe2 => parse_waystone,
                };
                if let Some(report) = parse_map_item(&item, clip, &settings.map_info) {
                    return Decision::Item(MenuEffect::MapInfo {
                        report,
                        links: item_menu::build_with_options(&item, clip, pack, essence_tooltip),
                    });
                }
                let mut menu = item_menu::build_with_options(&item, clip, pack, essence_tooltip);
                if settings.anoints.enabled
                    && let Some(db) = context.recipes
                {
                    let recipes = anointed_amulet(&item, clip, pack, db);
                    menu.notes.splice(0..0, anoint_notes(&recipes, pack));
                }
                return if menu.entries.is_empty()
                    && menu.notes.is_empty()
                    && menu.stats.is_empty()
                    && menu.mods.is_empty()
                {
                    Decision::Item(MenuEffect::Notice(Unsupported::Item.notice()))
                } else {
                    Decision::Item(MenuEffect::ItemMenu(menu))
                };
            }
            Err(NotParsed::Unresolved) => {
                return Decision::Item(MenuEffect::Notice(Unsupported::Item.notice()));
            }
            Err(NotParsed::NotItem) => {}
        }
    }
    decide_screen(game, join, fallback)
}

/// 이름에 베이스가 따로 없고(화폐 등) 배치 자료 어느 탭에든 칸이 있으면 그 영어 이름.
fn stash_name(game: Game, item: &ItemText, pack: &DataPack) -> Option<String> {
    if item.base.as_ref().is_some_and(|base| *base != item.name) {
        return None;
    }
    let name = exile_core::stash_ninja::english_name(pack, &item.name);
    crate::stash_ninja::layout(game)
        .has_item(name)
        .then(|| name.to_owned())
}

fn decide_screen(game: Game, join: &OmniJoin, fallback: Fallback) -> Decision {
    match &join.screen {
        Screen::Waiting(_) => return Decision::Wait,
        Screen::Completed(_, CaptureResult::RuneNinja(_))
            if game == Game::Poe2 && join.modifiers.rune_target.is_some() =>
        {
            return Decision::RuneNinja;
        }
        Screen::Completed(_, CaptureResult::Detected { list_id }) if list_id == PASSIVE_TREE_ID => {
            return if game == Game::Poe1 {
                Decision::Tree
            } else {
                Decision::None
            };
        }
        Screen::Completed(_, CaptureResult::Detected { list_id }) if list_id == BETRAYAL_ID => {
            return Decision::Betrayal;
        }
        Screen::Completed(_, CaptureResult::FullClient(_)) => unreachable!("보정용 전체 캡처"),
        Screen::HdrUnknown | Screen::NoTargets | Screen::Completed(_, _) => {}
    }
    if game == Game::Poe1 && join.profile == OmniProfile::ShortLong {
        match join.hold {
            Hold::Down => return Decision::Wait,
            Hold::Long => return Decision::Purchase,
            Hold::Short => {}
        }
    }
    match fallback {
        Fallback::Search => Decision::Search,
        Fallback::GuideSelect => Decision::GuideSelect,
    }
}

pub(super) fn hold_after(pressed_at: u32, now: u32, released: bool, long_ms: u32) -> Hold {
    if elapsed_ticks(pressed_at, now) >= long_ms {
        Hold::Long
    } else if released {
        Hold::Short
    } else {
        Hold::Down
    }
}

pub(crate) fn gem_link_groups(
    pob: Option<&Pob>,
    target: &LinkTarget,
    pack: &DataPack,
    guide_enabled: bool,
) -> Result<Vec<LinkSet>, UiNotice> {
    let notice = |text: &str| UiNotice::new("gem-links", text, NoticeLevel::Info);
    let pob = pob.ok_or_else(|| UiNotice::missing_gem_pob(guide_enabled))?;
    let sets = links_for(pob, target, pack);
    if !sets.is_empty() {
        return Ok(sets);
    }
    Err(match target {
        LinkTarget::Cut(gem) => UiNotice::new(
            "gem-links",
            format!("PoB 링크에 없는 젬입니다: {}", pack.names.gems[gem].ko),
            NoticeLevel::Info,
        ),
        LinkTarget::Uncut(_) => notice("PoB에 이 종류의 젬 링크가 없습니다"),
    })
}

pub(crate) fn skill_set_fingerprint(pob: &Pob) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    pob.skill_sets.len().hash(&mut hasher);
    for set in &pob.skill_sets {
        set.id.hash(&mut hasher);
        set.title.hash(&mut hasher);
    }
    hasher.finish()
}

pub(crate) fn initial_link_set(
    sets: &[LinkSet],
    pob: &Pob,
    selection: &[bool],
    last_seen: Option<usize>,
    level: Option<u32>,
) -> usize {
    let active = pob
        .active_skill_set
        .and_then(|id| pob.skill_sets.iter().position(|set| set.id == id));
    let selected = selection.iter().position(|&selected| selected);
    let for_level = level
        .and_then(|level| pob.skill_set_for_level(level, selection))
        .filter(|&index| sets.iter().any(|set| set.set_index == index));
    let start = |index: usize| {
        pob.skill_sets
            .get(index)
            .and_then(|set| pob.skill_set_start_at(set, level?))
            .unwrap_or(0)
    };
    let last_seen = last_seen.filter(|&seen| for_level.is_none_or(|set| start(seen) >= start(set)));
    [last_seen, for_level, active, selected]
        .into_iter()
        .flatten()
        .find_map(|index| sets.iter().position(|set| set.set_index == index))
        .unwrap_or(0)
}

pub(super) struct OmniPress {
    pub(super) join: OmniJoin,
    pressed_at: u32,
    fallback: Fallback,
    timer_armed: bool,
    invalid: Vec<String>,
}

pub(super) enum Screen {
    Waiting(Option<CaptureContext>),
    HdrUnknown,
    NoTargets,
    Completed(CaptureContext, CaptureResult),
}

impl MenuState {
    /// 복사와 감지가 번호를 공유한다. 캡처 없이도 번호는 재사용하지 않는다.
    pub fn begin_omni(
        &mut self,
        generation: u64,
        profile: OmniProfile,
        pressed_at: u32,
        fallback: Fallback,
        cursor: Option<PhysicalPoint>,
        modifiers: OmniModifiers,
    ) -> u64 {
        let id = self.reserve_capture_id();
        self.omni = Some(OmniPress {
            join: OmniJoin {
                modifiers,
                cursor,
                id,
                generation,
                profile,
                copy: None,
                screen: Screen::Waiting(None),
                hold: Hold::Down,
            },
            pressed_at,
            fallback,
            timer_armed: false,
            invalid: Vec::new(),
        });
        id
    }

    pub fn prepare_detection(
        &mut self,
        current: Result<CaptureContext, String>,
        search: &SearchStrings,
        templates: &TemplateCache,
    ) -> Option<Vec<DetectTarget>> {
        let press = self.omni.as_mut().expect("omni 누름");
        let Ok(current) = current else {
            press.join.screen = Screen::HdrUnknown;
            return None;
        };
        self.last_context = Some(current.clone());
        let mut targets = Vec::new();
        for (id, name) in detection_lists(self.game, search, press.join.modifiers) {
            if let Some(template) = templates.get_for(id, &current) {
                targets.push(DetectTarget {
                    list_id: id.to_owned(),
                    rect: template.entry.rect.clone().into(),
                    template: Arc::clone(&template.image),
                });
            } else if templates.has_entries(id) {
                press.invalid.push(name.to_owned());
            }
        }
        if targets.is_empty() {
            press.join.screen = Screen::NoTargets;
            None
        } else {
            press.join.screen = Screen::Waiting(Some(current));
            Some(targets)
        }
    }

    pub fn omni_copy(&mut self, id: u64, generation: u64, text: Option<String>) -> bool {
        let Some(join) = self.waiting_copy(id, generation) else {
            return false;
        };
        join.copy = Some(text);
        true
    }

    pub fn omni_copy_outcome(&mut self, outcome: PasteOutcome, generation: u64) -> bool {
        let (id, error) = match outcome {
            PasteOutcome::Copied { id, text } => return self.omni_copy(id, generation, text),
            PasteOutcome::CopyFailed { id, error } => (id, Some(error)),
            PasteOutcome::CopyCancelled { id } => (id, None),
            PasteOutcome::Done { .. }
            | PasteOutcome::ModifiersHeld { .. }
            | PasteOutcome::Cancelled { .. }
            | PasteOutcome::Failed { .. }
            | PasteOutcome::WriteFailed { .. }
            | PasteOutcome::Written { .. }
            | PasteOutcome::WriteSkipped { .. }
            | PasteOutcome::ChatFailed { .. }
            | PasteOutcome::InputBlocked { .. }
            | PasteOutcome::PostSendWarning { .. } => return false,
        };
        if self.waiting_copy(id, generation).is_none() {
            return false;
        }
        self.clear_omni();
        if let Some(error) = error {
            self.notices
                .push(UiNotice::new("paste", error, NoticeLevel::Error));
        }
        true
    }

    fn waiting_copy(&mut self, id: u64, generation: u64) -> Option<&mut OmniJoin> {
        self.omni
            .as_mut()
            .map(|press| &mut press.join)
            .filter(|join| join.id == id && join.generation == generation && join.copy.is_none())
    }

    pub fn complete_capture(&mut self, id: u64, generation: u64, result: CaptureResult) -> bool {
        let Some(press) = self
            .omni
            .as_mut()
            .filter(|press| press.join.id == id && press.join.generation == generation)
        else {
            return false;
        };
        if let Screen::Waiting(context) = &mut press.join.screen
            && let Some(request) = context.take()
        {
            press.join.screen = Screen::Completed(request, result);
            return true;
        }
        false
    }

    pub fn omni_hold(
        &mut self,
        generation: u64,
        phase: ActionPhase,
        now: u32,
        long_ms: u32,
    ) -> bool {
        let Some(press) = self.waiting_hold(generation) else {
            return false;
        };
        press.join.hold = match (press.join.profile, phase) {
            (OmniProfile::ShortLong, ActionPhase::Short) => Hold::Short,
            (OmniProfile::ShortLong, ActionPhase::Long) => Hold::Long,
            (OmniProfile::Immediate, ActionPhase::Release) => {
                hold_after(press.pressed_at, now, true, long_ms)
            }
            _ => return false,
        };
        press.timer_armed = false;
        true
    }

    pub(crate) fn omni_timer(&mut self, generation: u64, now: u32, long_ms: u32) -> bool {
        let Some(press) = self
            .waiting_hold(generation)
            .filter(|press| press.timer_armed)
        else {
            return false;
        };
        press.join.hold = hold_after(press.pressed_at, now, false, long_ms);
        press.timer_armed = press.join.hold == Hold::Down;
        !press.timer_armed
    }

    fn waiting_hold(&mut self, generation: u64) -> Option<&mut OmniPress> {
        self.omni
            .as_mut()
            .filter(|press| press.join.generation == generation && press.join.hold == Hold::Down)
    }

    pub(crate) fn omni_delay(&self, generation: u64, now: u32, long_ms: u32) -> Option<u32> {
        let press = self
            .omni
            .as_ref()
            .filter(|press| press.timer_armed && press.join.generation == generation)?;
        Some(long_ms.saturating_sub(elapsed_ticks(press.pressed_at, now)))
    }

    pub fn omni_effect<'p>(
        &mut self,
        context: OmniContext<'_>,
        generation: u64,
        parse: impl FnOnce(&str) -> Result<(ItemText, &'p DataPack), NotParsed>,
        search: &SearchStrings,
        current: impl FnOnce() -> Result<CaptureContext, String>,
        templates: &TemplateCache,
    ) -> MenuEffect {
        let Some(press) = self
            .omni
            .as_mut()
            .filter(|press| press.join.generation == generation)
        else {
            return MenuEffect::None;
        };
        let decision = decide_by(self.game, &press.join, parse, &context, press.fallback);
        if matches!(decision, Decision::Wait | Decision::WaitForHold) {
            press.timer_armed = press.join.profile == OmniProfile::Immediate
                && matches!(decision, Decision::WaitForHold);
            return MenuEffect::None;
        }

        if let Screen::Completed(request, result) = &press.join.screen
            && !matches!(decision, Decision::Item(_) | Decision::None)
            && (matches!(decision, Decision::Search) || !matches!(result, CaptureResult::Error(_)))
        {
            let capture_failed = matches!(result, CaptureResult::Error(_));
            let live = current();
            let valid = live
                .as_ref()
                .map_or(capture_failed, |current| current == request);
            if let Ok(current) = live {
                if !valid {
                    let invalid: Vec<_> = detection_lists(self.game, search, press.join.modifiers)
                        .filter(|(id, _)| {
                            templates.get_for(id, request).is_some()
                                && templates.get_for(id, &current).is_none()
                        })
                        .map(|(_, name)| name.to_owned())
                        .collect();
                    if !invalid.is_empty() {
                        self.outcome = Some(DetectOutcome::NeedsCalibration(invalid));
                    }
                }
                self.last_context = Some(current);
            }
            if !valid {
                self.clear_omni();
                return MenuEffect::None;
            }
        }

        let press = self.omni.take().expect("판정한 omni 요청");
        match decision {
            Decision::Item(effect) => effect,
            Decision::None => MenuEffect::None,
            Decision::RuneNinja => {
                let Screen::Completed(_, CaptureResult::RuneNinja(capture)) = press.join.screen
                else {
                    unreachable!("missing runeshaping image")
                };
                MenuEffect::RuneNinja {
                    id: press.join.id,
                    capture,
                }
            }
            Decision::Tree => {
                self.outcome = Some(DetectOutcome::List("패시브 트리".into()));
                MenuEffect::Tree
            }
            Decision::Betrayal => {
                self.outcome = Some(DetectOutcome::List("배신".into()));
                MenuEffect::BetrayalSheet
            }
            Decision::Purchase => MenuEffect::Purchase,
            Decision::GuideSelect => MenuEffect::GuideSelect,
            Decision::Search if press.join.modifiers.lists_off => {
                invalid_notice(self, &press.invalid);
                match press.join.screen {
                    Screen::HdrUnknown => MenuEffect::Notice(hdr_unknown_notice()),
                    Screen::Completed(_, result @ CaptureResult::Error(_)) => {
                        capture_result(context.entries, self, result, search)
                    }
                    Screen::Completed(
                        _,
                        CaptureResult::NoMatch
                        | CaptureResult::Detected { .. }
                        | CaptureResult::RuneNinja(_)
                        | CaptureResult::FullClient(_),
                    )
                    | Screen::NoTargets => MenuEffect::None,
                    Screen::Waiting(_) => unreachable!("감지 대기 중 검색"),
                }
            }
            Decision::Search => {
                let needs_calibration =
                    !press.invalid.is_empty() && matches!(press.join.screen, Screen::NoTargets);
                let result = match press.join.screen {
                    Screen::HdrUnknown => return hdr_unknown(context.entries, self, search),
                    Screen::NoTargets => CaptureResult::NoMatch,
                    Screen::Completed(_, result) => result,
                    Screen::Waiting(_) => unreachable!("감지 대기 중 검색"),
                };
                invalid_notice(self, &press.invalid);
                let effect = capture_result(context.entries, self, result, search);
                if needs_calibration {
                    self.outcome = Some(DetectOutcome::NeedsCalibration(press.invalid));
                }
                effect
            }
            Decision::Wait | Decision::WaitForHold => unreachable!(),
        }
    }

    pub(crate) fn clear_omni(&mut self) {
        self.omni = None;
    }

    pub(crate) fn disconnect(
        &mut self,
        paste: &mut PasteState,
        generation: u64,
        calibration_live: bool,
    ) -> Option<UiNotice> {
        let live = self.omni.as_ref().is_some_and(|p| {
            p.join.generation == generation
                && match &p.join.screen {
                    Screen::Waiting(context) => context.is_some(),
                    Screen::Completed(_, result) => !matches!(result, CaptureResult::Error(_)),
                    Screen::HdrUnknown | Screen::NoTargets => false,
                }
        });
        self.invalidate(paste);
        (calibration_live || live).then(|| {
            UiNotice::new(
                "capture-error",
                "화면 캡처 실패: 게임 연결이 끊겼습니다",
                NoticeLevel::Error,
            )
        })
    }
}
