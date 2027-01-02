use std::{
    path::{Path, PathBuf},
    sync::Mutex,
};

use exile_core::{
    detect::{CalibrationEntry, CaptureContext, Image},
    game::Game,
    search_strings::{BETRAYAL_ID, EntryContext, PASSIVE_TREE_ID, SearchStrings, default_toml},
    state::store::{ConditionalSave, recover_backup_if_missing, save_atomic_if_matches},
};

use crate::{
    calibration_store::{LoadedTemplates, Template, load_templates, save_template},
    capture_worker::{CaptureResult, DetectTarget},
    session::{NoticeAction, NoticeLevel, UiNotice},
    startup_messages::{LogDetail as _, search_read_error},
};

use super::{DetectOutcome, MenuEffect, MenuRequest, MenuState, OmniModifiers, open};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalibrationNeed {
    Ready,
    NotCalibrated,
    ContextMismatch,
    FileMissing,
    InvalidCalibration,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CalibrationTarget {
    pub id: String,
    pub name: String,
}

pub(super) const RUNE_TARGETS: [(&str, &str); 2] = [
    (exile_core::rune_ninja::RUNESHAPING_ID, "룬형성"),
    (
        exile_core::rune_ninja::RUNESHAPING_CONTROLLER_ID,
        "룬형성 (컨트롤러)",
    ),
];
const POE1_TARGETS: [(&str, &str); 2] = [(PASSIVE_TREE_ID, "패시브 트리"), (BETRAYAL_ID, "배신")];

impl CalibrationTarget {
    fn builtins(game: Game) -> &'static [(&'static str, &'static str)] {
        match game {
            Game::Poe1 => &POE1_TARGETS,
            Game::Poe2 => &RUNE_TARGETS,
        }
    }

    pub(crate) fn is_builtin(id: &str) -> bool {
        Game::ALL
            .into_iter()
            .flat_map(Self::builtins)
            .any(|&(target, _)| target == id)
    }

    pub(crate) fn for_game(
        search: &SearchStrings,
        game: Game,
    ) -> impl Iterator<Item = (&str, &str)> {
        search
            .detect_lists()
            .map(|list| (list.id.as_str(), list.name.as_str()))
            .chain(Self::builtins(game).iter().copied())
    }
}

pub fn calibration_targets(search: &SearchStrings, game: Game) -> Vec<CalibrationTarget> {
    CalibrationTarget::for_game(search, game)
        .map(|(id, name)| CalibrationTarget {
            id: id.into(),
            name: name.into(),
        })
        .collect()
}

#[derive(Default)]
pub struct TemplateCache(pub LoadedTemplates);

impl TemplateCache {
    pub(crate) fn detect_target(&self, id: &str, context: &CaptureContext) -> Option<DetectTarget> {
        let template = self.get_for(id, context)?;
        Some(DetectTarget {
            list_id: id.to_owned(),
            rect: template.entry.rect.clone().into(),
            template: template.image.clone(),
        })
    }

    pub fn get_for(&self, id: &str, context: &CaptureContext) -> Option<&Template> {
        self.0
            .get(id)?
            .iter()
            .filter_map(|template| template.as_ref().ok())
            .find(|template| template.entry.is_valid(context))
    }

    pub(crate) fn same_detection(
        &self,
        previous: &Self,
        id: &str,
        context: &CaptureContext,
    ) -> bool {
        self.get_for(id, context)
            .zip(previous.get_for(id, context))
            .is_some_and(|(new, old)| new.entry.rect == old.entry.rect && new.image == old.image)
    }

    pub(super) fn has_entries(&self, id: &str) -> bool {
        self.0.get(id).is_some_and(|entries| !entries.is_empty())
    }

    pub(crate) fn needs_calibration(&self, id: &str, context: Option<&CaptureContext>) -> bool {
        match context {
            Some(context) => self.calibration_need(id, context) != CalibrationNeed::Ready,
            None => !self
                .0
                .get(id)
                .is_some_and(|entries| entries.iter().any(Result::is_ok)),
        }
    }

    pub fn calibration_need(&self, id: &str, context: &CaptureContext) -> CalibrationNeed {
        let entries = match self.0.get(id) {
            Some(entries) if !entries.is_empty() => entries,
            _ => return CalibrationNeed::NotCalibrated,
        };
        for entry in entries {
            match entry {
                Ok(template) if template.entry.is_valid(context) => return CalibrationNeed::Ready,
                Err(error) if error.context == *context => {
                    return if error.missing {
                        CalibrationNeed::FileMissing
                    } else {
                        CalibrationNeed::InvalidCalibration
                    };
                }
                Ok(_) | Err(_) => {}
            }
        }
        CalibrationNeed::ContextMismatch
    }
}

pub(crate) struct TemplateUpdate {
    pub(super) revision: u64,
    pub(super) templates: TemplateCache,
    pub(super) notices: Vec<UiNotice>,
}

pub(crate) struct TemplateStore {
    state_dir: PathBuf,
    revision: Mutex<u64>,
}

impl TemplateStore {
    pub(crate) fn new(state_dir: PathBuf) -> Self {
        Self {
            state_dir,
            revision: Mutex::new(0),
        }
    }

    pub(crate) fn reload_templates(&self) -> TemplateUpdate {
        let mut revision = self
            .revision
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        self.read_locked(&mut revision)
    }

    pub(crate) fn save(
        &self,
        entry: CalibrationEntry,
        image: &Image,
    ) -> Result<TemplateUpdate, String> {
        let mut revision = self
            .revision
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        save_template(&self.state_dir, entry, image)?;
        Ok(self.read_locked(&mut revision))
    }

    fn read_locked(&self, revision: &mut u64) -> TemplateUpdate {
        *revision += 1;
        let (templates, notices) = load_templates(&self.state_dir);
        TemplateUpdate {
            revision: *revision,
            templates: TemplateCache(templates),
            notices,
        }
    }
}

#[derive(Default)]
pub(crate) struct TemplateRevision(u64);

impl TemplateRevision {
    pub(crate) fn apply(
        &mut self,
        update: TemplateUpdate,
        templates: &mut TemplateCache,
    ) -> Option<(TemplateCache, Vec<UiNotice>)> {
        if update.revision <= self.0 {
            return None;
        }
        self.0 = update.revision;
        let previous = std::mem::replace(templates, update.templates);
        Some((previous, update.notices))
    }
}

pub(super) fn detection_lists(
    game: Game,
    search: &SearchStrings,
    modifiers: OmniModifiers,
) -> impl Iterator<Item = (&str, &str)> {
    let rune = modifiers.rune_target.filter(|_| game == Game::Poe2);
    POE1_TARGETS
        .into_iter()
        .filter(move |(id, _)| game == Game::Poe1 && (*id != BETRAYAL_ID || modifiers.betrayal))
        .chain(rune)
        .chain(
            search
                .detect_lists()
                .filter(move |_| !modifiers.lists_off)
                .map(|list| (list.id.as_str(), list.name.as_str())),
        )
}

pub(super) fn invalid_notice(state: &mut MenuState, names: &[String]) {
    if !names.is_empty() {
        state.notices.push(UiNotice::new(
            "calibration-invalid",
            format!("다시 보정 필요: {}", names.join(", ")),
            NoticeLevel::Error,
        ));
    }
}

pub fn open_calibration_targets(state: &mut MenuState, search: &SearchStrings) -> MenuEffect {
    state.clear_omni();
    if calibration_targets(search, state.game).is_empty() {
        state.open = None;
        state.exit.reset();
        return MenuEffect::Notice(UiNotice::new(
            "calibration-empty",
            "보정할 화면 감지 대상이 없습니다",
            NoticeLevel::Info,
        ));
    }
    let request = MenuRequest::CalibrationTargets(state.game);
    open(state, request)
}

pub(super) fn hdr_unknown_notice() -> UiNotice {
    UiNotice::new(
        "hdr",
        "HDR 상태를 확인하지 못해 화면 감지를 건너뜁니다",
        NoticeLevel::Error,
    )
}

pub(super) fn hdr_unknown(
    context: EntryContext<'_>,
    state: &mut MenuState,
    search: &SearchStrings,
) -> MenuEffect {
    state.notices.push(hdr_unknown_notice());
    state.outcome = Some(DetectOutcome::CaptureError);
    open_all(context, state, search)
}

/// 고를 정규식이 하나도 없으면 도구 줄만 남은 창을 열지 않는다. 도구는 퀵메뉴에도 있다.
fn open_all(
    context: EntryContext<'_>,
    state: &mut MenuState,
    search: &SearchStrings,
) -> MenuEffect {
    let any = search
        .enabled_lists()
        .any(|list| list.visible_entries(context).next().is_some());
    if any {
        open(state, MenuRequest::All)
    } else {
        MenuEffect::None
    }
}

pub fn capture_result(
    context: EntryContext<'_>,
    state: &mut MenuState,
    result: CaptureResult,
    search: &SearchStrings,
) -> MenuEffect {
    match result {
        CaptureResult::Detected { list_id } => {
            let Some(list) = search.enabled_list(&list_id) else {
                return MenuEffect::None;
            };
            state.outcome = Some(DetectOutcome::List(list.name.clone()));
            let mut usable = list.visible_entries(context);
            let Some((entry_index, _)) = usable.next() else {
                let mut conditions = list
                    .entries
                    .iter()
                    .filter(|entry| entry.enabled())
                    .flat_map(|entry| &entry.when);
                // 조건의 최저 레벨에서 마을과 이전 지역도 맞을 때만 레벨을 안내한다.
                if context.level.is_none()
                    && conditions.any(|condition| {
                        let Some(range) = condition.level else {
                            return false;
                        };
                        let level = range.min.unwrap_or(1).max(1);
                        level <= 100
                            && condition.matches(EntryContext {
                                level: Some(level),
                                ..context
                            })
                    })
                {
                    return MenuEffect::Notice(UiNotice::new(
                        "search-level",
                        crate::copy::notice::SEARCH_LEVEL_UNKNOWN,
                        NoticeLevel::Info,
                    ));
                }
                let mut notice = UiNotice::new(
                    "search-empty",
                    format!("{}에 항목이 없습니다", list.name),
                    NoticeLevel::Info,
                );
                notice.actions = vec![NoticeAction::OpenRegexSettings];
                return MenuEffect::Notice(notice);
            };
            if usable.next().is_none() {
                return MenuEffect::PasteNow {
                    list_id,
                    entry_index,
                };
            }
            open(state, MenuRequest::Detected(list_id))
        }
        CaptureResult::NoMatch => {
            state.outcome = Some(DetectOutcome::NotFound);
            open_all(context, state, search)
        }
        CaptureResult::Error(error) => {
            state.outcome = Some(DetectOutcome::CaptureError);
            MenuEffect::Notice(UiNotice::failure(
                "capture-error",
                crate::copy::notice::CAPTURE_FAILED,
                crate::startup_messages::NoPath(error),
            ))
        }
        CaptureResult::FullClient(_) | CaptureResult::RuneNinja(_) => MenuEffect::None,
    }
}

pub fn load_search_strings(path: &Path, game: Game) -> (SearchStrings, Option<UiNotice>) {
    let defaults = default_toml(game);
    let parsed = (|| {
        if !path.exists()
            && !recover_backup_if_missing(path).map_err(|error| {
                log::warn!("정규식 백업 복구 실패: {}", error.log_detail());
                crate::startup_messages::backup_recovery_error("search_strings.toml", error.kind())
            })?
            && save_atomic_if_matches(path, None, defaults.as_bytes()).map_err(|error| {
                crate::startup_messages::report_error(
                    "정규식 기본 파일을 저장하지 못했습니다. 폴더의 쓰기 권한을 확인하세요",
                    error,
                )
            })? == ConditionalSave::Saved
        {
            log::info!("search_strings: 기본 파일 생성");
        }
        read_search_strings(path)
    })();
    match parsed {
        Ok(search) => (search, None),
        Err(message) => (
            SearchStrings::parse(path, defaults).unwrap_or_else(|_| {
                log::error!("내장 검색식을 읽지 못했습니다");
                SearchStrings { lists: Vec::new() }
            }),
            Some(UiNotice::new(
                "search_strings",
                format!("{message}\n내장 기본값을 씁니다"),
                NoticeLevel::Error,
            )),
        ),
    }
}

fn read_search_strings(path: &Path) -> Result<SearchStrings, String> {
    let text = std::fs::read_to_string(path).map_err(search_read_error)?;
    SearchStrings::parse(path, &text).map_err(|d| {
        log::warn!("정규식 형식 오류: {}행 {}열", d.line, d.column);
        format!(
            "search_strings.toml:{}:{}: 정규식 TOML 형식이 올바르지 않습니다",
            d.line, d.column
        )
    })
}

/// 외부 편집 결과만 읽는다. 실패해도 파일을 만들거나 고치지 않는다.
pub fn reload_search_strings(path: &Path) -> Result<SearchStrings, UiNotice> {
    read_search_strings(path).map_err(|message| {
        UiNotice::new(
            "search-reload",
            format!("정규식을 다시 읽지 못해 이전 내용을 유지합니다\n{message}"),
            NoticeLevel::Error,
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use exile_core::search_strings::DEFAULT_SEARCH_STRINGS_TOML;
    use std::fs;

    #[test]
    fn search_detection_skips_disabled_lists_and_keeps_enabled_order() {
        let search = SearchStrings::parse(
            Path::new("search_strings.toml"),
            "[[list]]
id = 'vendor'
name = 'Vendor'
             [[list]]
id = 'maps'
name = 'Maps'
enabled = false
             [[list]]
id = 'flasks'
name = 'Flasks'
",
        )
        .unwrap();
        assert_eq!(
            detection_lists(Game::Poe2, &search, OmniModifiers::default()).collect::<Vec<_>>(),
            [("vendor", "Vendor"), ("flasks", "Flasks")],
        );
        for game in Game::ALL {
            let lists = CalibrationTarget::for_game(&search, game)
                .filter(|(id, _)| !CalibrationTarget::is_builtin(id))
                .collect::<Vec<_>>();
            assert_eq!(lists, [("vendor", "Vendor"), ("flasks", "Flasks")]);
        }
    }

    #[test]
    fn search_read_and_parse_failures_omit_path_and_rejected_value() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("private-dir-xyz/custom-name.toml");
        for (source, location) in [
            (None, "정규식을 읽지 못했습니다 (파일 없음)"),
            (
                Some("# comment\nlist = 'secret-macro-val'\n"),
                "search_strings.toml:2:8:",
            ),
        ] {
            if let Some(source) = source {
                fs::create_dir(path.parent().unwrap()).unwrap();
                fs::write(&path, source).unwrap();
            }
            let detail = read_search_strings(&path).unwrap_err();
            let reload_notice = reload_search_strings(&path).unwrap_err();
            for text in [&detail, &reload_notice.text] {
                assert!(text.contains(location), "{text}");
                assert!(!text.contains("private-dir-xyz"));
                assert!(!text.contains("custom-name.toml"));
                assert!(!text.contains("secret-macro-val"));
            }
            assert!(reload_notice.text.contains("이전 내용을 유지합니다"));
            if source.is_some() {
                let (_, notice) = load_search_strings(&path, Game::Poe1);
                assert_eq!(
                    notice.unwrap().text,
                    format!("{detail}\n내장 기본값을 씁니다")
                );
            }
        }
    }

    #[test]
    fn startup_restores_search_strings_after_interrupted_save() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("search_strings.toml");
        let backup = path.with_extension("toml.saving-backup");
        let original = format!("{DEFAULT_SEARCH_STRINGS_TOML}\n# Original user comment\n");
        fs::write(&path, &original).unwrap();
        fs::rename(&path, &backup).unwrap();

        let (_, notice) = load_search_strings(&path, Game::Poe1);

        assert!(notice.is_none());
        assert_eq!(fs::read(&path).unwrap(), original.as_bytes());
    }

    #[test]
    fn search_backup_directory_is_preserved_and_named_in_the_notice() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("search_strings.toml");
        let backup = path.with_extension("toml.saving-backup");
        fs::create_dir(&backup).unwrap();
        let (_, notice) = load_search_strings(&path, Game::Poe1);
        let text = notice.unwrap().text;
        assert!(text.contains("search_strings.toml.saving-backup"), "{text}");
        assert!(text.contains("일반 파일"), "{text}");
        assert!(backup.is_dir());
        assert!(!path.exists());
    }

    #[test]
    fn startup_keeps_published_search_strings_when_backup_exists() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("search_strings.toml");
        let backup = path.with_extension("toml.saving-backup");
        let replacement = format!("{DEFAULT_SEARCH_STRINGS_TOML}\n# Published user comment\n");
        fs::write(&backup, DEFAULT_SEARCH_STRINGS_TOML).unwrap();
        fs::write(&path, &replacement).unwrap();

        let (_, notice) = load_search_strings(&path, Game::Poe1);

        assert!(notice.is_none());
        assert_eq!(fs::read(&path).unwrap(), replacement.as_bytes());
    }
}
