use std::{
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

use exile_core::{
    Diagnostic, Severity,
    datapack::{DataPack, install::StagedPack},
    game::Game,
    guide::{
        guide_files_in, read_guide_files,
        sources::{SourceDirs, load_guide},
    },
    paths::{bundled_datapack_dir, datapack_dir_name},
    search_strings::SearchStrings,
    settings::{LiveSettings, Settings, save_live_settings, save_settings},
    state::store::{ConditionalSave, save_atomic_bytes, save_atomic_if_matches},
};
use gpui::{AsyncApp, Context, EventEmitter, WeakEntity};

use super::{
    ApplyResult, ApplyState, SearchSaveResult, SettingsSection, SettingsStore, UpdateStatus,
};
use crate::{
    app_update::AppUpdateState,
    datapack_update::{UpdateControl, UpdateState},
    dirs::{AppDirs, startup_game},
    startup_messages::settings_save_error,
    ui::theme::Theme,
    watch::diagnostics_text,
};

pub(super) enum SearchSaveMode {
    Overwrite,
    IfUnchanged(Option<Vec<u8>>),
}

impl EventEmitter<ApplyResult> for SettingsStore {}
impl EventEmitter<SearchSaveResult> for SettingsStore {}

impl SettingsStore {
    pub fn new(
        base: impl Into<Arc<Settings>>,
        path: PathBuf,
        search_strings_file: PathBuf,
        restart: fn(SettingsSection) -> io::Result<()>,
    ) -> Self {
        let base = base.into();
        let live = Arc::new(base.live_settings());
        Self {
            saved_live: live.clone(),
            live,
            running: base.clone(),
            base,
            restart,
            apply_state: ApplyState::Idle,
            search_saving: None,
            quitting: false,
            path,
            search_strings_file,
            file_write: Arc::default(),
            save_error: None,
            saving: None,
            updates: None,
        }
    }

    pub(crate) fn track_updates(&mut self, control: Arc<UpdateControl>) {
        self.updates = Some(UpdateStatus {
            app: None,
            datapack: None,
            control,
            restart_failed: false,
        });
    }

    pub(crate) fn set_datapack_state(&mut self, state: UpdateState) {
        if let Some(status) = &mut self.updates {
            status.datapack = Some(state);
        }
    }

    pub(crate) fn set_app_state(&mut self, state: AppUpdateState) {
        if let Some(status) = &mut self.updates {
            status.app = Some(state);
        }
    }

    pub(crate) fn app_state(&self) -> Option<&AppUpdateState> {
        self.updates.as_ref()?.app.as_ref()
    }

    pub(crate) fn datapack_state(&self) -> Option<&UpdateState> {
        self.updates.as_ref()?.datapack.as_ref()
    }

    pub(crate) fn is_applying(&self) -> bool {
        matches!(
            self.apply_state,
            ApplyState::Saving { .. } | ApplyState::Restarting
        )
    }

    pub(super) fn apply_draft(&self) -> Option<&Arc<Settings>> {
        match &self.apply_state {
            ApplyState::Saving { draft, .. } | ApplyState::SaveFailed { draft, .. } => Some(draft),
            ApplyState::Idle | ApplyState::Restarting | ApplyState::RestartFailed => None,
        }
    }

    pub(super) fn apply_error(&self) -> Option<&str> {
        match &self.apply_state {
            ApplyState::SaveFailed { error, .. } => Some(error),
            ApplyState::RestartFailed => Some(super::RESTART_FAILED),
            ApplyState::Idle | ApplyState::Saving { .. } | ApplyState::Restarting => None,
        }
    }

    pub(crate) fn blocks_external_restart(&self) -> bool {
        self.busy() || self.apply_draft().is_some()
    }

    pub(super) fn busy(&self) -> bool {
        self.quitting || self.is_applying() || self.is_search_saving()
    }

    pub(super) fn discard_failed_apply(&mut self) {
        if matches!(self.apply_state, ApplyState::SaveFailed { .. }) {
            self.apply_state = ApplyState::Idle;
        }
    }

    pub(crate) fn set_update_restart_failed(&mut self, cx: &mut Context<Self>) {
        if let Some(status) = &mut self.updates {
            status.restart_failed = true;
            cx.notify();
        }
    }

    pub(super) fn update_restart_failed(&self) -> bool {
        self.updates
            .as_ref()
            .is_some_and(|status| status.restart_failed)
    }

    pub(super) fn cancel_updates(&self) {
        if let Some(status) = &self.updates {
            status.control.cancel();
        }
    }

    pub(super) fn restart_to_update(&mut self, section: SettingsSection, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        match (self.restart)(section) {
            Ok(()) => {
                self.apply_state = ApplyState::Restarting;
                cx.emit(ApplyResult::RestartStarted(section));
            }
            Err(error) => {
                log::warn!(
                    "업데이트를 적용하려고 재시작하지 못했습니다 ({:?})",
                    error.kind()
                );
                self.set_update_restart_failed(cx);
                return;
            }
        }
        cx.notify();
    }

    pub(crate) fn running_guide_hint_hold_ms(&self) -> u32 {
        self.running.timing.guide_hint_hold_ms
    }

    /// 실행 중인 앱과 파일 감시가 가이드를 읽는 폴더. 저장한 설정이 바뀌어도 재시작 전까지 그대로다.
    pub(super) fn running_guide_dir(&self) -> Option<&Path> {
        let dir = &self.running.paths.guide_dir;
        (!dir.is_empty()).then(|| Path::new(dir))
    }

    /// 실행 중인 앱이 따르는 설정. 재시작이 필요한 값은 저장했어도 재시작 전까지 이전 값이다.
    pub(crate) fn running(&self) -> &Arc<Settings> {
        &self.running
    }

    pub fn live(&self) -> &LiveSettings {
        &self.live
    }

    pub fn search_strings_file(&self) -> &Path {
        &self.search_strings_file
    }

    pub fn save_error(&self) -> Option<&str> {
        self.save_error.as_deref()
    }

    pub fn apply_live(&mut self, live: LiveSettings, cx: &mut Context<Self>) {
        if self.quitting || live == *self.live {
            return;
        }
        let font_changed = live.ui.font_family != self.live.ui.font_family;
        if live.ui != self.live.ui {
            let theme = cx.global_mut::<Theme>();
            if font_changed {
                theme.font_family = live.ui.font_family.clone().into();
            }
            theme.font_size = live.ui.font_size;
            theme.overlay_opacity = live.ui.overlay_opacity;
            theme.overlay_opacities = live.ui.overlay_opacities;
            theme.overlay_font_sizes = live.ui.overlay_font_sizes;
            cx.refresh_windows();
        }
        self.live = Arc::new(live);
        if self.saving.is_none() {
            self.saving = Some(cx.spawn(Self::save_pending));
        }
        cx.notify();
    }

    /// 새 요청을 닫고 이미 받은 저장을 한 번에 회수한다. 창을 닫기 전에 호출한다.
    pub(crate) fn begin_quit(&mut self) -> impl Future<Output = ()> + use<> {
        self.quitting = true;
        self.cancel_updates();
        let live = self.saving.take();
        let apply = std::mem::replace(&mut self.apply_state, ApplyState::Idle);
        let search = self.search_saving.take();
        async move {
            if let Some(task) = live {
                task.await;
            }
            if let ApplyState::Saving { task, .. } = apply {
                task.await;
            }
            if let Some(task) = search {
                task.await;
            }
        }
    }

    pub fn is_search_saving(&self) -> bool {
        self.search_saving.is_some()
    }

    pub(super) fn submit_search_save(
        &mut self,
        draft: SearchStrings,
        mode: SearchSaveMode,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.busy() {
            return false;
        }
        let path = self.search_strings_file.clone();
        let lock = self.file_write.clone();
        let write = cx.background_executor().spawn(async move {
            let toml = draft.to_toml();
            match SearchStrings::parse(&path, &toml) {
                Ok(parsed) if parsed == draft => {}
                Ok(_) => {
                    return SearchSaveResult::Error(
                        "search_strings.toml: 저장할 검색 목록을 다시 읽을 수 없습니다".into(),
                    );
                }
                Err(d) => {
                    return SearchSaveResult::Error(format!(
                        "search_strings.toml:{}:{}: 저장할 검색 목록을 다시 읽을 수 없습니다",
                        d.line, d.column
                    ));
                }
            }
            let bytes = toml.into_bytes();
            let _write = lock.lock().await;
            let result = match mode {
                SearchSaveMode::IfUnchanged(baseline) => {
                    save_atomic_if_matches(&path, baseline.as_deref(), &bytes)
                }
                SearchSaveMode::Overwrite => {
                    save_atomic_bytes(&path, &bytes).map(|()| ConditionalSave::Saved)
                }
            };
            match result {
                Ok(ConditionalSave::Saved) => SearchSaveResult::Saved(bytes),
                Ok(ConditionalSave::Stale) => SearchSaveResult::Stale,
                Err(_) => {
                    SearchSaveResult::Error("search_strings.toml: 검색 목록 저장 실패".into())
                }
            }
        });
        self.search_saving = Some(cx.spawn(async move |model, cx| {
            let outcome = write.await;
            let _ = model.update(cx, |model, cx| {
                model.search_saving = None;
                cx.emit(outcome);
                cx.notify();
            });
        }));
        cx.notify();
        true
    }

    pub(super) fn submit_apply(
        &mut self,
        pending: Arc<Settings>,
        pack: Arc<DataPack>,
        section: SettingsSection,
        cx: &mut Context<Self>,
    ) {
        if self.busy() {
            return;
        }
        let draft = pending.clone();
        let base = self.base.clone();
        let (path, lock) = (self.path.clone(), self.file_write.clone());
        let update_running = self.datapack_state().is_some_and(UpdateState::is_running);
        let write = cx.background_executor().spawn(async move {
            let home = path.parent().unwrap_or_else(|| Path::new(""));
            validate_custom_guide(&base, &pending, &pack, home, update_running)?;
            let _guard = lock.lock().await;
            save_settings(&path, &base, &pending, exile_platform::keys::resolve)
                .map_err(settings_save_error)
        });
        let submitted = draft.clone();
        let task = cx.spawn(async move |model, cx| {
            let result = write.await;
            let _ = model.update(cx, |model, cx| {
                let outcome = match result {
                    Ok(saved) => {
                        let restart = model.running.needs_restart(&saved);
                        model.base = Arc::new(saved);
                        model.apply_state = ApplyState::Idle;
                        if !restart {
                            model.running.clone_from(&model.base);
                            Some(ApplyResult::Applied)
                        } else if model.quitting {
                            None
                        } else {
                            Some(match (model.restart)(section) {
                                Ok(()) => {
                                    model.apply_state = ApplyState::Restarting;
                                    ApplyResult::RestartStarted(section)
                                }
                                Err(error) => {
                                    log::warn!(
                                        "저장 후 앱을 재시작하지 못했습니다 ({:?})",
                                        error.kind()
                                    );
                                    model.apply_state = ApplyState::RestartFailed;
                                    ApplyResult::RestartFailed
                                }
                            })
                        }
                    }
                    Err(error) => {
                        log::warn!("설정을 저장하지 못했습니다: {error}");
                        model.apply_state = ApplyState::SaveFailed {
                            draft: submitted,
                            error: error.clone(),
                        };
                        Some(ApplyResult::SaveFailed(error))
                    }
                };
                if let Some(outcome) = outcome {
                    cx.emit(outcome);
                }
                cx.notify();
            });
        });
        self.apply_state = ApplyState::Saving { draft, task };
        cx.notify();
    }

    async fn save_pending(this: WeakEntity<Self>, cx: &mut AsyncApp) {
        loop {
            let Ok((baseline, live, path, file_write)) = this.update(cx, |store, _| {
                (
                    store.saved_live.clone(),
                    store.live.clone(),
                    store.path.clone(),
                    store.file_write.clone(),
                )
            }) else {
                return;
            };
            let (live, result) = cx
                .background_executor()
                .spawn(async move {
                    let _write = file_write.lock().await;
                    let result =
                        save_live_settings(&path, &baseline, &live).map_err(settings_save_error);
                    (live, result)
                })
                .await;
            let more = this.update(cx, |store, cx| {
                // 쓰는 동안 다른 값으로 바꿨다 되돌려도 새 요청을 놓치지 않는다.
                let newer = !Arc::ptr_eq(&store.live, &live);
                if result.is_ok() {
                    store.saved_live = live;
                }
                if !newer {
                    store.saving = None;
                    store.save_error = result.err().map(|error| {
                        log::warn!("실시간 설정 저장 실패: {error}");
                        format!("저장 실패: {error}")
                    });
                    cx.notify();
                }
                newer
            });
            if !matches!(more, Ok(true)) {
                return;
            }
        }
    }
}

fn validate_custom_guide(
    base: &Settings,
    pending: &Settings,
    active_pack: &Arc<DataPack>,
    home: &Path,
    update_running: bool,
) -> Result<(), String> {
    let folder = &pending.paths.guide_dir;
    if !pending.guide.enabled
        || folder.is_empty()
        || (base.guide.enabled
            && *folder == base.paths.guide_dir
            && base.paths.datapack_dir == pending.paths.datapack_dir)
        || startup_game(home, &pending.paths).0 != Game::Poe1
    {
        return Ok(());
    }

    let guide_dir = Path::new(folder);
    // 새 팩을 적용하면 이전 팩 폴더를 통째로 지우므로 그 안의 편집본과 백업도 사라진다.
    let managed = home.join(datapack_dir_name(Game::Poe1));
    if let (Ok(guide), Ok(managed)) = (guide_dir.canonicalize(), managed.canonicalize())
        && guide.starts_with(managed)
    {
        return Err(
            "사용자 가이드 폴더: 데이터 팩을 갱신하면 지워지는 폴더입니다. 데이터 팩 밖의 폴더를 지정하세요"
                .into(),
        );
    }
    let invalid = |mut errors: Vec<Diagnostic>| {
        errors.retain(|d| d.severity == Severity::Error);
        format!("사용자 가이드 폴더: {}", diagnostics_text(&errors))
    };
    if let Some(pack) = guide_pack_for_restart(
        home,
        &pending.paths.datapack_dir,
        active_pack,
        update_running,
    ) {
        let dirs = SourceDirs {
            guide_dir: Some(guide_dir),
            user_dir: &AppDirs::new(home.to_path_buf(), Game::Poe1).user_guide,
            pack_dir: &pack.dir,
        };
        return load_guide(&dirs, &pack).map(|_| ()).map_err(invalid);
    }

    // 팩을 아직 확인할 수 없을 때는 이전 팩 대신 가이드 파일만 검사한다.
    let files = guide_files_in(guide_dir);
    if files.is_empty() {
        return Err("사용자 가이드 폴더: 가이드 파일이 없습니다".into());
    }
    read_guide_files(&files).map(|_| ()).map_err(invalid)
}

fn guide_pack_for_restart(
    home: &Path,
    configured: &str,
    active: &Arc<DataPack>,
    update_running: bool,
) -> Option<Arc<DataPack>> {
    let game = Game::Poe1;
    let installed = if configured.is_empty() {
        let exe = std::env::current_exe().ok()?;
        let exe_dir = exe.parent()?;
        if let Some(bundled) = bundled_datapack_dir(exe_dir, game) {
            bundled
        } else {
            if update_running {
                return None;
            }
            if let Ok(Some(staged)) = StagedPack::open(home, game)
                && let Ok(Some(pack)) = staged.load()
            {
                return Some(Arc::new(pack));
            }
            home.join(datapack_dir_name(game))
        }
    } else {
        PathBuf::from(configured)
    };

    if active.meta.game == game && active.dir == installed {
        Some(Arc::clone(active))
    } else {
        DataPack::load(&installed, game).ok().map(Arc::new)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_guide_uses_the_pending_pack_if_loadable() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
        let pack_dir = root.join("datapack-mini");
        let mut active_pack = DataPack::load(&pack_dir, Game::Poe1).unwrap();
        active_pack.meta.patch = "3.30".into();
        active_pack.dir = pack_dir.join("active");
        let active_pack = Arc::new(active_pack);
        let folder = tempfile::tempdir().unwrap();
        let act = folder.path().join("act-1.toml");
        std::fs::copy(root.join("guide/datapack_too_old.toml"), &act).unwrap();
        let mut base = Settings::default();
        base.paths.game_exe_names.clear(); // 이 PC에서 실행 중인 게임을 찾지 않는다.
        base.paths.datapack_dir = active_pack.dir.to_str().unwrap().into();
        let mut pending = base.clone();
        pending.paths.guide_dir = folder.path().to_str().unwrap().into();
        let validate = |pending: &Settings| {
            validate_custom_guide(&base, pending, &active_pack, folder.path(), false)
        };
        assert!(validate(&pending).is_ok());

        pending.paths.datapack_dir = pack_dir.to_str().unwrap().into();
        assert!(validate(&pending).unwrap_err().contains("3.30"));

        pending.paths.datapack_dir = folder.path().join("missing-pack").to_str().unwrap().into();
        assert!(validate(&pending).is_ok());
        std::fs::write(&act, "[invalid").unwrap();
        assert!(validate(&pending).unwrap_err().contains("act-1.toml:1:"));
    }

    #[test]
    fn in_progress_managed_update_checks_the_guide_without_the_stale_pack_version() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/fixtures");
        let home = tempfile::tempdir().unwrap();
        let mut active = DataPack::load(&root.join("datapack-mini"), Game::Poe1).unwrap();
        active.dir = home.path().join("datapack");
        let active = Arc::new(active);
        let mut base = Settings::default();
        base.paths.game_exe_names.clear(); // 이 PC에서 실행 중인 게임을 찾지 않는다.
        let mut pending = base.clone();
        pending.paths.guide_dir = home.path().to_str().unwrap().into();
        let guide = home.path().join("act-1.toml");
        std::fs::copy(root.join("guide/datapack_too_old.toml"), &guide).unwrap();

        let validate = |update_running| {
            validate_custom_guide(&base, &pending, &active, home.path(), update_running)
        };
        assert!(validate(false).unwrap_err().contains("3.30"));
        assert!(validate(true).is_ok());
        std::fs::write(&guide, "[invalid").unwrap();
        assert!(validate(true).unwrap_err().contains("act-1.toml:1:"));
    }

    #[test]
    fn settings_save_failure_omits_private_path_and_rejected_toml_value() {
        let dir = tempfile::tempdir().unwrap();
        let private = dir.path().join("private-dir-xyz");
        std::fs::create_dir(&private).unwrap();
        let path = private.join("settings.toml");
        std::fs::write(&path, "[chat_macros]\ncustom = 'secret-macro-val'\n").unwrap();
        let live = LiveSettings::default();
        let mut next = live.clone();
        next.ui.font_size += 1;
        let error = save_live_settings(&path, &live, &next).unwrap_err();
        let detail = settings_save_error(error);
        let log_text = format!("설정을 저장하지 못했습니다: {detail}");
        for text in [log_text.as_str(), detail.as_str()] {
            assert!(text.contains("settings.toml 2행 "), "{text}");
            assert!(!text.contains("private-dir-xyz"));
            assert!(!text.contains("secret-macro-val"));
        }
    }
}
