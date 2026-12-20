use std::{
    cell::Cell,
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

use exile_core::{
    Diagnostic, Severity,
    datapack::DataPack,
    game::Game,
    guide::{
        guide_files_in, read_guide_files,
        sources::{SourceDirs, load_guide},
    },
    paths::datapack_dir,
    search_strings::SearchStrings,
    settings::{LiveSettings, Settings, save_live_settings, save_settings},
    state::store::{ConditionalSave, save_atomic_bytes, save_atomic_if_matches},
};
use gpui::{AsyncApp, Context, Entity, EventEmitter, WeakEntity};

use super::{
    ApplyResult, ApplyState, DatapackStatus, SaveState, SearchSaveResult, SettingsSection,
    SettingsStore,
};
use crate::{
    datapack_update::{UpdateControl, UpdateState, staged_pack_dir},
    dirs::{AppDirs, manages_pack, startup_game},
    startup_messages::settings_save_error,
    ui::theme::Theme,
    watch::diagnostics_text,
};

pub(super) enum SearchSaveMode {
    Overwrite,
    IfUnchanged(Option<Vec<u8>>),
}

impl SaveState {
    pub fn request(&mut self, live: LiveSettings) -> bool {
        self.pending = Some(live);
        !std::mem::replace(&mut self.running, true)
    }

    pub fn take_next(&mut self) -> Option<LiveSettings> {
        let next = self.pending.take();
        self.running = next.is_some();
        next
    }

    pub fn finished(&mut self, result: Result<(), String>) {
        if self.pending.is_none() {
            self.error = result.err().map(|error| format!("저장 실패: {error}"));
        }
    }

    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }
}

impl EventEmitter<ApplyResult> for SettingsStore {}
impl EventEmitter<SearchSaveResult> for SettingsStore {}

impl SettingsStore {
    pub fn new(
        base: Settings,
        path: PathBuf,
        search_strings_file: PathBuf,
        restart: fn(SettingsSection) -> io::Result<()>,
    ) -> Self {
        let queue = SaveState {
            baseline: base.live_settings(),
            ..SaveState::default()
        };
        Self {
            live: base.live_settings(),
            running: base.clone(),
            running_hotkey: base.hotkeys.toggle_settings,
            running_guide_dir: (!base.paths.guide_dir.is_empty())
                .then(|| PathBuf::from(&base.paths.guide_dir)),
            base,
            restart,
            apply_state: ApplyState::Idle,
            apply_task: None,
            search_saving: None,
            quitting: Cell::default(),
            path,
            search_strings_file,
            file_write: Arc::default(),
            queue,
            saving: None,
            datapack: None,
        }
    }

    pub(crate) fn track_datapack_update(&mut self, control: Arc<UpdateControl>) {
        self.datapack = Some(DatapackStatus {
            state: UpdateState::Checking,
            control,
            restart_failed: false,
        });
    }

    pub(crate) fn set_datapack_state(&mut self, state: UpdateState) {
        if let Some(status) = &mut self.datapack {
            status.state = state;
        }
    }

    pub(crate) fn datapack_state(&self) -> Option<&UpdateState> {
        self.datapack.as_ref().map(|status| &status.state)
    }

    pub(crate) fn is_applying(&self) -> bool {
        matches!(
            self.apply_state,
            ApplyState::Saving(_) | ApplyState::Restarting
        )
    }

    pub(super) fn apply_draft(&self) -> Option<&Settings> {
        match &self.apply_state {
            ApplyState::Saving(draft) | ApplyState::SaveFailed { draft, .. } => Some(draft),
            ApplyState::Idle | ApplyState::Restarting | ApplyState::RestartFailed => None,
        }
    }

    pub(super) fn apply_error(&self) -> Option<&str> {
        match &self.apply_state {
            ApplyState::SaveFailed { error, .. } => Some(error),
            ApplyState::RestartFailed => Some(super::RESTART_FAILED),
            ApplyState::Idle | ApplyState::Saving(_) | ApplyState::Restarting => None,
        }
    }

    pub(crate) fn has_pending_apply(&self) -> bool {
        self.is_applying() || self.apply_draft().is_some()
    }

    pub(super) fn discard_failed_apply(&mut self) {
        if matches!(self.apply_state, ApplyState::SaveFailed { .. }) {
            self.apply_state = ApplyState::Idle;
        }
    }

    pub(crate) fn set_datapack_restart_failed(&mut self, cx: &mut Context<Self>) {
        if let Some(status) = &mut self.datapack {
            status.restart_failed = true;
            cx.notify();
        }
    }

    pub(super) fn datapack_restart_failed(&self) -> bool {
        self.datapack
            .as_ref()
            .is_some_and(|status| status.restart_failed)
    }

    pub(super) fn cancel_datapack_update(&self) {
        if let Some(status) = &self.datapack {
            status.control.cancel();
        }
    }

    pub(super) fn restart_for_datapack(
        &mut self,
        section: SettingsSection,
        cx: &mut Context<Self>,
    ) {
        if self.is_applying() {
            return;
        }
        match (self.restart)(section) {
            Ok(()) => {
                self.apply_state = ApplyState::Restarting;
                cx.emit(ApplyResult::RestartStarted(section));
            }
            Err(error) => {
                log::warn!(
                    "데이터 팩 적용을 위해 재시작하지 못했습니다 ({:?})",
                    error.kind()
                );
                self.set_datapack_restart_failed(cx);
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
        self.running_guide_dir.as_deref()
    }

    /// 실행 중인 앱이 따르는 설정. 재시작이 필요한 값은 저장했어도 재시작 전까지 이전 값이다.
    pub(crate) fn running(&self) -> &Settings {
        &self.running
    }

    pub fn live(&self) -> &LiveSettings {
        &self.live
    }

    pub fn search_strings_file(&self) -> &Path {
        &self.search_strings_file
    }

    pub fn save_error(&self) -> Option<&str> {
        self.queue.error()
    }

    pub fn apply_live(&mut self, live: LiveSettings, cx: &mut Context<Self>) {
        let font_changed = live.ui.font_family != self.live.ui.font_family;
        if live.ui != self.live.ui {
            let theme = cx.global_mut::<Theme>();
            if font_changed {
                theme.font_family = live.ui.font_family.clone().into();
            }
            theme.font_size = live.ui.font_size;
            theme.overlay_opacity = live.ui.overlay_opacity;
            theme.overlay_opacities = live.ui.overlay_opacities;
            cx.refresh_windows();
        }
        self.live = live.clone();
        if self.queue.request(live) {
            self.saving = Some(cx.spawn(Self::save_pending));
        }
        cx.notify();
    }

    pub(crate) fn begin_quit(&self) {
        self.quitting.set(true);
        self.cancel_datapack_update();
    }

    pub(crate) async fn drain_saves(model: &Entity<Self>, cx: &mut AsyncApp) {
        let saves = model.update(cx, |model, _| {
            [
                model.saving.take(),
                model.apply_task.take(),
                model.search_saving.take(),
            ]
        });
        for save in saves.into_iter().flatten() {
            save.await;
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
        if self.is_search_saving() || self.quitting.get() || self.is_applying() {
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
        pending: &Settings,
        pack: Arc<DataPack>,
        section: SettingsSection,
        cx: &mut Context<Self>,
    ) {
        if self.is_applying() {
            return;
        }
        self.apply_state = ApplyState::Saving(pending.clone());
        let (base, pending) = (self.base.clone(), pending.clone());
        let (path, lock) = (self.path.clone(), self.file_write.clone());
        let update_running = self.datapack_state().is_some_and(UpdateState::is_running);
        let write = cx.background_executor().spawn(async move {
            let home = path.parent().unwrap_or_else(|| Path::new(""));
            validate_custom_guide(&base, &pending, &pack, home, update_running)?;
            let _guard = lock.lock().await;
            save_settings(&path, &base, &pending, exile_platform::keys::resolve)
                .map_err(settings_save_error)
        });
        self.apply_task = Some(cx.spawn(async move |model, cx| {
            let result = write.await;
            let _ = model.update(cx, |model, cx| {
                let outcome = match result {
                    Ok(saved) => {
                        let restart = model.running.needs_restart(&saved);
                        model.base = saved;
                        model.apply_state = ApplyState::Idle;
                        if !restart {
                            model.running.clone_from(&model.base);
                            model.running_hotkey = model.running.hotkeys.toggle_settings;
                            Some(ApplyResult::Applied)
                        } else if model.quitting.get() {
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
                        let ApplyState::Saving(draft) =
                            std::mem::replace(&mut model.apply_state, ApplyState::Idle)
                        else {
                            unreachable!()
                        };
                        model.apply_state = ApplyState::SaveFailed {
                            draft,
                            error: error.clone(),
                        };
                        Some(ApplyResult::SaveFailed(error))
                    }
                };
                model.apply_task = None;
                if let Some(outcome) = outcome {
                    cx.emit(outcome);
                }
                cx.notify();
            });
        }));
    }

    async fn save_pending(this: WeakEntity<Self>, cx: &mut AsyncApp) {
        loop {
            let job = this.update(cx, |settings, _| {
                settings.queue.take_next().map(|live| {
                    (
                        settings.queue.baseline.clone(),
                        live,
                        settings.path.clone(),
                        settings.file_write.clone(),
                    )
                })
            });
            let Ok(Some((baseline, live, path, file_write))) = job else {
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
            if let Err(error) = &result {
                log::warn!("실시간 설정 저장 실패: {error}");
            }
            let updated = this.update(cx, |settings, cx| {
                if result.is_ok() {
                    settings.queue.baseline = live;
                }
                settings.queue.finished(result);
                cx.notify();
            });
            if updated.is_err() {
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
        || (base.guide.enabled && *folder == base.paths.guide_dir)
        || startup_game(home, &pending.paths).0 != Game::Poe1
    {
        return Ok(());
    }

    let guide_dir = Path::new(folder);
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
        if manages_pack(exe_dir, None, game) {
            if update_running {
                return None;
            }
            let staged = staged_pack_dir(home, game);
            if staged.join("meta.json").is_file()
                && let Ok(pack) = DataPack::load(&staged, game)
            {
                return Some(Arc::new(pack));
            }
        }
        datapack_dir(exe_dir, home, game)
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
        let outcome = ApplyResult::SaveFailed(detail);
        for text in [log_text.as_str(), outcome.error_message().unwrap()] {
            assert!(text.contains("settings.toml 2행 "), "{text}");
            assert!(!text.contains("private-dir-xyz"));
            assert!(!text.contains("secret-macro-val"));
        }
    }
}
