use std::sync::Arc;

use exile_core::{
    anoints::{AnointDatabase, anoint_notes, anointed_amulet},
    datapack::{DataPack, GemKind, Names, is_hideout},
    detect::CaptureContext,
    essence::EssenceTable,
    game::Game,
    gem_links::{LinkSet, LinkTarget, links_for},
    geometry::PhysicalPoint,
    ids::AreaId,
    input::{ActionPhase, OmniProfile, elapsed_ticks},
    item_menu::{self, ItemMenu},
    item_text::{GemItem, ItemText, NotParsed},
    map_info::{MapReport, parse_map, parse_waystone},
    pob::{Pob, milestones::title_level},
    search_strings::{EntryContext, PASSIVE_TREE_ID, SearchStrings},
    settings::Settings,
};

use crate::{
    capture_worker::{CaptureResult, DetectTarget},
    paste::PasteOutcome,
    session::{NoticeLevel, UiNotice},
};

use super::{
    CaptureKind, DetectOutcome, MenuEffect, MenuState, PasteState, TemplateCache, capture_result,
    search::{RUNE_TARGETS, detection_lists, hdr_unknown, invalid_notice},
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
}

impl OmniModifiers {
    pub(crate) fn new(settings: &Settings, alt: bool) -> Self {
        let rune = &settings.rune_ninja;
        Self {
            alt,
            rune_target: rune
                .enabled
                .then_some(RUNE_TARGETS[usize::from(rune.controller_mode)]),
        }
    }
}

/// 복사와 화면 감지가 끝났을 때의 설정과 열린 창을 빌려 판정한다.
pub struct OmniContext<'a> {
    pub entries: EntryContext<'a>,
    pub settings: &'a Settings,
    pub anoints_open: bool,
    pub recipes: Option<&'a AnointDatabase>,
}

impl<'a> OmniContext<'a> {
    pub fn new(settings: &'a Settings) -> Self {
        Self {
            entries: EntryContext::default(),
            settings,
            anoints_open: false,
            recipes: None,
        }
    }
}

pub(super) struct OmniJoin {
    pub(super) modifiers: OmniModifiers,
    pub(super) id: u64,
    pub(super) generation: u64,
    pub(super) profile: OmniProfile,
    pub(super) copy: Option<Option<String>>,
    pub(super) capture: Option<CaptureResult>,
    pub(super) hold: Hold,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Unsupported {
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

pub(super) enum Decision<C> {
    Wait,
    WaitForHold,
    Gem(LinkTarget),
    EssenceTable(EssenceTable),
    GemCut {
        kind: GemKind,
        level: Option<u32>,
    },
    OpenAnoints,
    AnointsStock {
        tier: usize,
        count: u32,
    },
    ItemMenu(ItemMenu),
    MapInfo {
        report: MapReport,
        links: ItemMenu,
    },
    /// 아이템 글이지만 보여 줄 것이 없다. 아무 반응이 없으면 키가 안 먹힌 것처럼 보여 알린다.
    Unsupported(Unsupported),
    None,
    Tree,
    RuneNinja,
    /// 배치 자료의 영어 이름.
    StashNinja(String),
    Purchase,
    Search(C),
    GuideSelect,
}

pub(super) fn decide_by<'p, C>(
    game: Game,
    join: &OmniJoin,
    parse: impl FnOnce(&str) -> Result<(ItemText, &'p DataPack), NotParsed>,
    context: &OmniContext<'_>,
    fallback: Fallback,
    search_result: impl FnOnce(&CaptureResult) -> C,
) -> Decision<C> {
    let Some(copy) = &join.copy else {
        return Decision::Wait;
    };
    if let Some(clip) = copy.as_deref() {
        match parse(clip) {
            Ok((item, pack)) => {
                if let Some(gem) = item.gem.as_ref() {
                    match join.hold {
                        Hold::Down => return Decision::WaitForHold,
                        Hold::Long => {
                            return match gem {
                                GemItem::Cut(Some(gem)) => {
                                    Decision::Gem(LinkTarget::Cut(gem.clone()))
                                }
                                GemItem::Cut(None) => Decision::Unsupported(Unsupported::Gem),
                                GemItem::Uncut { kind, .. } => {
                                    Decision::Gem(LinkTarget::Uncut(*kind))
                                }
                            };
                        }
                        Hold::Short if let GemItem::Uncut { kind, level } = gem => {
                            return Decision::GemCut {
                                kind: *kind,
                                level: *level,
                            };
                        }
                        Hold::Short => {}
                    }
                }
                let settings = context.settings;
                let essence_tooltip =
                    settings.cheatsheets.enabled && settings.cheatsheets.essence_tooltip;
                // 상류 omni-key.ahk:282: Stash-Ninja를 켜 두면 Alt+Omni일 때만 이 표를 연다.
                if essence_tooltip
                    && (!settings.stash_ninja.enabled || join.modifiers.alt)
                    && let Some(table) = exile_core::essence::poe1_table(&item, pack)
                {
                    match join.hold {
                        Hold::Down => return Decision::WaitForHold,
                        Hold::Long => return Decision::EssenceTable(table),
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
                    return Decision::AnointsStock { tier, count };
                }
                // 상류 omni-key.ahk 317~326행: 보관함 칸 이름이면 누르고 있는 동안 기다렸다가 연다.
                if settings.stash_ninja.enabled
                    && let Some(name) = stash_name(game, &item, pack)
                {
                    match join.hold {
                        Hold::Down => return Decision::WaitForHold,
                        Hold::Long => return Decision::StashNinja(name),
                        Hold::Short => {}
                    }
                }
                if stock.is_some() {
                    return Decision::OpenAnoints;
                }
                let parse_map_item = match game {
                    Game::Poe1 => parse_map,
                    Game::Poe2 => parse_waystone,
                };
                if let Some(report) = parse_map_item(&item, clip, &settings.map_info) {
                    return Decision::MapInfo {
                        report,
                        links: item_menu::build_with_options(&item, clip, pack, essence_tooltip),
                    };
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
                    Decision::Unsupported(Unsupported::Item)
                } else {
                    Decision::ItemMenu(menu)
                };
            }
            Err(NotParsed::Unresolved) => return Decision::Unsupported(Unsupported::Item),
            Err(NotParsed::NotItem) => {}
        }
    }
    decide_screen(game, join, fallback, search_result)
}

/// 이름에 베이스가 따로 없고(화폐 등) 배치 자료 어느 탭에든 칸이 있으면 그 영어 이름.
fn stash_name(game: Game, item: &ItemText, pack: &DataPack) -> Option<String> {
    if item.base.as_ref().is_some_and(|base| *base != item.name) {
        return None;
    }
    let name = exile_core::stash_ninja::english_name(&pack.items, &item.name);
    crate::stash_ninja::layout(game)
        .has_item(name)
        .then(|| name.to_owned())
}

fn decide_screen<C>(
    game: Game,
    join: &OmniJoin,
    fallback: Fallback,
    search_result: impl FnOnce(&CaptureResult) -> C,
) -> Decision<C> {
    let Some(capture) = &join.capture else {
        return Decision::Wait;
    };
    if game == Game::Poe2
        && join.modifiers.rune_target.is_some()
        && matches!(capture, CaptureResult::RuneNinja(_))
    {
        return Decision::RuneNinja;
    }
    if matches!(capture, CaptureResult::Detected { list_id } if list_id == PASSIVE_TREE_ID) {
        return if game == Game::Poe1 {
            Decision::Tree
        } else {
            Decision::None
        };
    }
    if game == Game::Poe1 && join.profile == OmniProfile::ShortLong {
        match join.hold {
            Hold::Down => return Decision::Wait,
            Hold::Long => return Decision::Purchase,
            Hold::Short => {}
        }
    }
    match (fallback, capture) {
        (_, CaptureResult::FullClient(_)) => {
            unreachable!("omni 감지에 보정 이미지가 들어왔습니다")
        }
        (Fallback::Search, _) => Decision::Search(search_result(capture)),
        (Fallback::GuideSelect, _) => Decision::GuideSelect,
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
    let for_level = level.and_then(|level| pob.skill_set_for_level(level, selection));
    let start = |index: usize| {
        pob.skill_sets
            .get(index)
            .and_then(|set| title_level(set.title.trim()))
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
    cursor: Option<PhysicalPoint>,
    fallback: Fallback,
    timer_armed: bool,
    screen: ScreenState,
    invalid: Vec<String>,
}

enum ScreenState {
    Normal,
    Captured(CaptureContext),
    CaptureFailed(CaptureContext),
    NoTargets,
    HdrUnknown,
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
        self.capture.clear();
        let id = self.capture.reserve_id();
        self.omni = Some(OmniPress {
            join: OmniJoin {
                modifiers,
                id,
                generation,
                profile,
                copy: None,
                capture: None,
                hold: Hold::Down,
            },
            pressed_at,
            cursor,
            fallback,
            timer_armed: false,
            screen: ScreenState::Normal,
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
            press.screen = ScreenState::HdrUnknown;
            press.join.capture = Some(CaptureResult::NoMatch);
            return None;
        };
        self.last_context = Some(current.clone());
        let mut targets = Vec::new();
        for (id, name) in detection_lists(self.game, search, press.join.modifiers.rune_target) {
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
            press.screen = ScreenState::NoTargets;
            press.join.capture = Some(CaptureResult::NoMatch);
            None
        } else {
            self.capture.pending = Some((
                press.join.id,
                CaptureKind::Detect(current),
                press.join.generation,
            ));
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
            _ => return false,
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
        let Some(CaptureKind::Detect(request)) = self.capture.finish(id, generation) else {
            return false;
        };
        press.screen = if matches!(result, CaptureResult::Error(_)) {
            ScreenState::CaptureFailed(request)
        } else {
            ScreenState::Captured(request)
        };
        press.join.capture = Some(result);
        true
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
        let decision = decide_by(
            self.game,
            &press.join,
            parse,
            &context,
            press.fallback,
            |_| (),
        );
        if matches!(decision, Decision::Wait | Decision::WaitForHold) {
            press.timer_armed = press.join.profile == OmniProfile::Immediate
                && matches!(decision, Decision::WaitForHold);
            return MenuEffect::None;
        }

        let capture_failed = matches!(press.screen, ScreenState::CaptureFailed(_));
        let revalidate = match &decision {
            Decision::Search(()) => true,
            Decision::Tree | Decision::RuneNinja | Decision::Purchase | Decision::GuideSelect => {
                !capture_failed
            }
            Decision::Wait
            | Decision::WaitForHold
            | Decision::Gem(_)
            | Decision::EssenceTable(_)
            | Decision::GemCut { .. }
            | Decision::OpenAnoints
            | Decision::AnointsStock { .. }
            | Decision::ItemMenu(_)
            | Decision::MapInfo { .. }
            | Decision::StashNinja(_)
            | Decision::Unsupported(_)
            | Decision::None => false,
        };
        if revalidate
            && let ScreenState::Captured(request) | ScreenState::CaptureFailed(request) =
                &press.screen
        {
            let live = current();
            let valid = live
                .as_ref()
                .map_or(capture_failed, |current| current == request);
            if let Ok(current) = live {
                if !valid {
                    let invalid: Vec<_> =
                        detection_lists(self.game, search, press.join.modifiers.rune_target)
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
            press.screen = ScreenState::Normal;
        }

        let mut press = self.omni.take().expect("판정한 omni 요청");
        self.capture.clear();
        match decision {
            Decision::Gem(target) => MenuEffect::GemLinks {
                target,
                cursor: press.cursor,
            },
            Decision::EssenceTable(table) => MenuEffect::EssenceTable {
                table,
                cursor: press.cursor,
            },
            Decision::GemCut { kind, level } => MenuEffect::GemCut {
                kind,
                level,
                cursor: press.cursor,
            },
            Decision::OpenAnoints => MenuEffect::OpenAnoints,
            Decision::AnointsStock { tier, count } => MenuEffect::AnointsStock { tier, count },
            Decision::ItemMenu(menu) => MenuEffect::ItemMenu(menu),
            Decision::MapInfo { report, links } => MenuEffect::MapInfo { report, links },
            Decision::Unsupported(kind) => MenuEffect::Notice(kind.notice()),
            Decision::None => MenuEffect::None,
            Decision::RuneNinja => {
                let Some(CaptureResult::RuneNinja(capture)) = press.join.capture else {
                    unreachable!("missing runeshaping image")
                };
                MenuEffect::RuneNinja {
                    id: press.join.id,
                    capture,
                }
            }
            Decision::StashNinja(name) => MenuEffect::StashNinja {
                name,
                cursor: press.cursor,
            },
            Decision::Tree => {
                self.outcome = Some(DetectOutcome::List("패시브 트리".into()));
                MenuEffect::Tree
            }
            Decision::Purchase => MenuEffect::Purchase,
            Decision::GuideSelect => MenuEffect::GuideSelect,
            Decision::Search(()) => {
                let result = press.join.capture.take().expect("검색에 사용할 감지 결과");
                self.search_effect(context.entries, result, press, search)
            }
            Decision::Wait | Decision::WaitForHold => unreachable!(),
        }
    }

    fn search_effect(
        &mut self,
        context: exile_core::search_strings::EntryContext<'_>,
        result: CaptureResult,
        press: OmniPress,
        search: &SearchStrings,
    ) -> MenuEffect {
        match press.screen {
            ScreenState::HdrUnknown => hdr_unknown(self),
            ScreenState::Normal | ScreenState::NoTargets => {
                let needs_calibration =
                    !press.invalid.is_empty() && matches!(press.screen, ScreenState::NoTargets);
                invalid_notice(self, &press.invalid);
                let effect = capture_result(context, self, result, search);
                if needs_calibration {
                    self.outcome = Some(DetectOutcome::NeedsCalibration(press.invalid));
                }
                effect
            }
            ScreenState::Captured(_) | ScreenState::CaptureFailed(_) => {
                unreachable!("검사하지 않은 검색 결과")
            }
        }
    }

    pub(crate) fn clear_omni(&mut self) {
        if self.omni.take().is_some() {
            self.capture.clear();
        }
    }

    pub(crate) fn disconnect(
        &mut self,
        paste: &mut PasteState,
        generation: u64,
        calibrating: bool,
    ) -> Option<UiNotice> {
        let live =
            self.capture.pending.as_ref().is_some_and(|(_, kind, g)| {
                *g == generation && matches!(kind, CaptureKind::Detect(_))
            }) || self.omni.as_ref().is_some_and(|p| {
                p.join.generation == generation && matches!(p.screen, ScreenState::Captured(_))
            });
        self.invalidate(paste);
        (calibrating || live).then(|| {
            UiNotice::new(
                "capture-error",
                "화면 캡처 실패: 게임 연결이 끊겼습니다",
                NoticeLevel::Error,
            )
        })
    }
}
