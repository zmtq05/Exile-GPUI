use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use exile_core::{
    detect::{CalibrationEntry, CaptureContext, Image},
    game::Game,
    search_strings::{EntryContext, PASSIVE_TREE_ID, SearchStrings, default_toml},
    state::store::{ConditionalSave, recover_backup_if_missing, save_atomic_if_matches},
};

use crate::{
    calibration_store::{LoadedTemplates, TemplateError, load_templates, save_template},
    capture_worker::CaptureResult,
    session::{NoticeLevel, UiNotice},
};

use super::{DetectOutcome, MenuEffect, MenuRequest, MenuState, open};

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
pub fn calibration_targets(search: &SearchStrings, game: Game) -> Vec<CalibrationTarget> {
    search
        .detect_lists()
        .map(|list| CalibrationTarget {
            id: list.id.clone(),
            name: list.name.clone(),
        })
        .chain(
            RUNE_TARGETS
                .into_iter()
                .filter(|_| game == Game::Poe2)
                .map(|(id, name)| CalibrationTarget {
                    id: id.into(),
                    name: name.into(),
                }),
        )
        .chain((game == Game::Poe1).then(|| CalibrationTarget {
            id: PASSIVE_TREE_ID.into(),
            name: "패시브 트리".into(),
        }))
        .collect()
}

#[derive(Clone)]
pub struct CachedTemplate {
    pub entry: CalibrationEntry,
    pub image: Arc<Image>,
}
#[derive(Default)]
pub struct TemplateCache(pub(super) BTreeMap<String, Vec<Result<CachedTemplate, TemplateError>>>);

impl TemplateCache {
    pub fn get_for(&self, id: &str, context: &CaptureContext) -> Option<&CachedTemplate> {
        self.0
            .get(id)?
            .iter()
            .filter_map(|template| template.as_ref().ok())
            .find(|template| template.entry.is_valid(context))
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

pub fn cache_templates(templates: LoadedTemplates) -> TemplateCache {
    TemplateCache(
        templates
            .into_iter()
            .map(|(id, templates)| {
                let cached = templates
                    .into_iter()
                    .map(|template| {
                        template.map(|template| CachedTemplate {
                            entry: template.entry,
                            image: Arc::new(template.image),
                        })
                    })
                    .collect();
                (id, cached)
            })
            .collect(),
    )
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
        let mut revision = self.revision.lock().expect("보정 저장소 잠금");
        self.read_locked(&mut revision)
    }

    pub(crate) fn save(
        &self,
        entry: CalibrationEntry,
        image: &Image,
    ) -> Result<TemplateUpdate, String> {
        let mut revision = self.revision.lock().expect("보정 저장소 잠금");
        save_template(&self.state_dir, entry, image)?;
        Ok(self.read_locked(&mut revision))
    }

    fn read_locked(&self, revision: &mut u64) -> TemplateUpdate {
        *revision += 1;
        let (templates, notices) = load_templates(&self.state_dir);
        TemplateUpdate {
            revision: *revision,
            templates: cache_templates(templates),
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
    ) -> Vec<UiNotice> {
        if update.revision <= self.0 {
            return Vec::new();
        }
        self.0 = update.revision;
        *templates = update.templates;
        update.notices
    }
}

pub(super) fn detection_lists<'a>(
    game: Game,
    search: &'a SearchStrings,
    rune: Option<(&'static str, &'static str)>,
) -> impl Iterator<Item = (&'a str, &'a str)> {
    let rune = rune.filter(|_| game == Game::Poe2);
    (game == Game::Poe1)
        .then_some((PASSIVE_TREE_ID, "패시브 트리"))
        .into_iter()
        .chain(rune)
        .chain(
            search
                .detect_lists()
                .filter(|list| list.id != PASSIVE_TREE_ID)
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
    state.capture.clear();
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

pub(super) fn hdr_unknown(state: &mut MenuState) -> MenuEffect {
    state.notices.push(UiNotice::new(
        "hdr",
        "HDR 상태를 확인하지 못해 화면 감지를 건너뜁니다",
        NoticeLevel::Error,
    ));
    state.outcome = Some(DetectOutcome::CaptureError);
    open(state, MenuRequest::All)
}
pub fn capture_result(
    context: EntryContext<'_>,
    state: &mut MenuState,
    result: CaptureResult,
    search: &SearchStrings,
) -> MenuEffect {
    match result {
        CaptureResult::Detected { list_id } => {
            let Some(list) = search
                .lists
                .iter()
                .find(|list| list.enabled && list.id == list_id)
            else {
                return MenuEffect::None;
            };
            state.outcome = Some(DetectOutcome::List(list.name.clone()));
            let mut usable = list
                .entries
                .iter()
                .enumerate()
                .filter(|(_, entry)| entry.visible(context));
            let Some((entry_index, _)) = usable.next() else {
                return MenuEffect::Notice(UiNotice::new(
                    "search-empty",
                    format!("{}에 항목이 없습니다", list.name),
                    NoticeLevel::Info,
                ));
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
            state.notices.push(UiNotice::new(
                "detect-failed",
                "감지 실패",
                NoticeLevel::Error,
            ));
            open(state, MenuRequest::All)
        }
        CaptureResult::Error(error) => {
            state.outcome = Some(DetectOutcome::CaptureError);
            MenuEffect::Notice(UiNotice::new(
                "capture-error",
                format!("화면 캡처 실패: {error}"),
                NoticeLevel::Error,
            ))
        }
        CaptureResult::FullClient(_) | CaptureResult::RuneNinja(_) => MenuEffect::None,
    }
}

pub fn load_search_strings(path: &Path, game: Game) -> (SearchStrings, Option<UiNotice>) {
    let defaults = default_toml(game);
    let parsed = (|| {
        if !path.exists()
            && !recover_backup_if_missing(path).map_err(|e| {
                crate::startup_messages::backup_recovery_error("search_strings.toml", e.kind())
            })?
            && save_atomic_if_matches(path, None, defaults.as_bytes())
                .map_err(|_| "search_strings.toml: 기본 파일 저장 실패".to_owned())?
                == ConditionalSave::Saved
        {
            log::info!("search_strings: 기본 파일 생성");
        }
        read_search_strings(path)
    })();
    match parsed {
        Ok(search) => (search, None),
        Err(error) => {
            log::warn!("{error}");
            (
                SearchStrings::parse(path, defaults).expect("내장 검색 목록"),
                Some(UiNotice::new(
                    "search_strings",
                    format!("{error}\n내장 기본값을 씁니다"),
                    NoticeLevel::Error,
                )),
            )
        }
    }
}

fn read_search_strings(path: &Path) -> Result<SearchStrings, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("search_strings.toml: 파일 읽기 실패 ({:?})", e.kind()))?;
    SearchStrings::parse(path, &text).map_err(|d| {
        format!(
            "search_strings.toml:{}:{}: 검색 문자열 TOML 형식이 올바르지 않습니다",
            d.line, d.column
        )
    })
}

/// 외부 편집 결과만 읽는다. 실패해도 파일을 만들거나 고치지 않는다.
pub fn reload_search_strings(path: &Path) -> Result<SearchStrings, UiNotice> {
    read_search_strings(path).map_err(|error| {
        UiNotice::new(
            "search-reload",
            format!("검색 문자열을 다시 읽지 못해 이전 내용을 유지합니다\n{error}"),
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
            detection_lists(Game::Poe2, &search, None).collect::<Vec<_>>(),
            [("vendor", "Vendor"), ("flasks", "Flasks")],
        );
    }

    #[test]
    fn search_read_and_parse_failures_omit_path_and_rejected_value() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("private-dir-xyz/custom-name.toml");
        for (source, location) in [
            (None, "search_strings.toml: 파일 읽기 실패 (NotFound)"),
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
