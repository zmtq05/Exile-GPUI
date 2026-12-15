use std::{
    cell::Cell,
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

use exile_core::{
    search_strings::SearchStrings,
    settings::{LiveSettings, Settings, save_live_settings, save_settings},
    state::store::{ConditionalSave, save_atomic_bytes, save_atomic_if_matches},
};
use gpui::{AsyncApp, Context, Entity, EventEmitter, WeakEntity};

use super::{
    ApplyResult, DatapackStatus, SaveState, SearchSaveResult, SettingsSection, SettingsStore,
};
use crate::{
    datapack_update::{UpdateControl, UpdateState},
    startup_messages::settings_save_error,
    ui::theme::Theme,
};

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
            running_hotkey: base.hotkeys.toggle_settings,
            base,
            restart,
            applying: false,
            apply_error: None,
            apply_draft: None,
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

    pub(crate) fn has_pending_apply(&self) -> bool {
        self.applying || self.apply_draft.is_some()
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

    /// Restarts so the next start swaps in the staged pack; the window has no unsaved edits.
    pub(super) fn restart_for_datapack(
        &mut self,
        section: SettingsSection,
        cx: &mut Context<Self>,
    ) {
        if self.applying {
            return;
        }
        match (self.restart)(section) {
            Ok(()) => {
                self.applying = true;
                cx.emit(ApplyResult::RestartStarted(section));
            }
            Err(error) => {
                log::warn!(
                    "데이터 팩 적용을 위해 다시 시작하지 못했습니다 ({:?})",
                    error.kind()
                );
                self.set_datapack_restart_failed(cx);
                return;
            }
        }
        cx.notify();
    }

    pub(crate) fn saved_guide_hint_hold_ms(&self) -> u32 {
        self.base.timing.guide_hint_hold_ms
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

    /// An outer `None` overwrites the file. `Some(None)` expects the file to be absent.
    pub(super) fn submit_search_save(
        &mut self,
        draft: SearchStrings,
        expected: Option<Option<Vec<u8>>>,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.is_search_saving() || self.quitting.get() || self.applying {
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
            let result = match expected {
                Some(baseline) => save_atomic_if_matches(&path, baseline.as_deref(), &bytes),
                None => save_atomic_bytes(&path, &bytes).map(|()| ConditionalSave::Saved),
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
        section: SettingsSection,
        cx: &mut Context<Self>,
    ) {
        if self.applying {
            return;
        }
        self.applying = true;
        self.apply_error = None;
        self.apply_draft = Some(pending.clone());
        let (base, pending) = (self.base.clone(), pending.clone());
        let (path, lock) = (self.path.clone(), self.file_write.clone());
        let write = cx.background_executor().spawn(async move {
            let _guard = lock.lock().await;
            save_settings(&path, &base, &pending, exile_platform::keys::resolve)
                .map_err(settings_save_error)
        });
        self.apply_task = Some(cx.spawn(async move |model, cx| {
            let result = write.await;
            let _ = model.update(cx, |model, cx| {
                let outcome = match result {
                    Ok(saved) => {
                        model.base = saved;
                        model.apply_draft = None;
                        if model.quitting.get() {
                            None
                        } else {
                            Some(match (model.restart)(section) {
                                Ok(()) => ApplyResult::RestartStarted(section),
                                Err(error) => {
                                    log::warn!(
                                        "저장 후 앱을 다시 시작하지 못했습니다 ({:?})",
                                        error.kind()
                                    );
                                    ApplyResult::RestartFailed
                                }
                            })
                        }
                    }
                    Err(error) => {
                        log::warn!("설정을 저장하지 못했습니다: {error}");
                        Some(ApplyResult::SaveFailed(error))
                    }
                };
                model.applying = matches!(outcome, Some(ApplyResult::RestartStarted(_)));
                model.apply_task = None;
                if let Some(outcome) = outcome {
                    model.apply_error = outcome.error_message().map(str::to_owned);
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

#[cfg(test)]
mod tests {
    use super::*;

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
            assert!(text.contains("settings.toml:2:"), "{text}");
            assert!(!text.contains("private-dir-xyz"));
            assert!(!text.contains("secret-macro-val"));
        }
    }
}
