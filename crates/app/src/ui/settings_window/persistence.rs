use std::{
    io,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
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
    settings::{
        Draft, ListConflict, LiveSettings, SavedDraft, SettingKey, Settings, SettingsSaveError,
        save_live_settings,
    },
    state::store::{ConditionalSave, save_atomic_bytes, save_atomic_if_matches},
};
use futures::lock::Mutex;
use gpui::{AsyncApp, Context, EventEmitter, Task, WeakEntity};

use super::{
    ApplyResult, ApplyState, FailedSearch, PendingSearch, SearchSave, SearchSaveResult,
    SettingsSection, SettingsStore, SettingsWindow, UpdateStatus,
};
use crate::{
    app_update::AppUpdateState,
    copy::notice,
    datapack_update::{UpdateControl, UpdateState},
    dirs::{AppDirs, guide_in_managed_pack, startup_game},
    startup_messages::settings_save_error,
    ui::theme::Theme,
    watch::diagnostics_text,
};

#[derive(Clone)]
pub(super) enum SearchSaveMode {
    Overwrite,
    IfUnchanged(Option<Vec<u8>>),
}

impl SearchSaveMode {
    fn without_overwrite_confirmation(self) -> Self {
        match self {
            Self::Overwrite => Self::IfUnchanged(None),
            mode => mode,
        }
    }
}

/// 입력칸의 글은 이만큼 멈추면 저장한다. 치는 동안의 값으로 로그 읽기나 단축키를 바꾸지 않는다.
const TYPING_PAUSE: Duration = Duration::from_millis(500);

pub(super) enum Commit {
    /// 버튼·스위치·단축키처럼 한 번에 끝나는 편집.
    Now,
    /// 입력칸에 치는 중인 편집.
    Typing,
    /// 재시작이 필요한 값까지 저장하고 재시작한다.
    Restart(SettingsSection),
}

impl EventEmitter<ApplyResult> for SettingsStore {}
impl EventEmitter<SearchSaveResult> for SettingsStore {}

struct BackgroundSaveFailed(String);
impl EventEmitter<BackgroundSaveFailed> for SettingsStore {}

impl SettingsStore {
    pub(crate) fn subscribe_save_failures(
        store: &gpui::Entity<Self>,
        cx: &mut gpui::App,
        on_failure: impl Fn(String) + 'static,
    ) -> gpui::Subscription {
        cx.subscribe(store, move |_, failure: &BackgroundSaveFailed, _| {
            on_failure(failure.0.clone());
        })
    }
}

impl SettingsWindow {
    pub(super) fn use_file_list(&mut self, cx: &mut Context<Self>) {
        let store = self.settings.read(cx);
        let Some(ListConflict { key, file: shown }) = store.list_conflict().cloned() else {
            return;
        };
        let path = store.path.clone();
        let lock = store.file_write.clone();
        let base = store.base.clone();
        let before = self.edits.pending.snapshot();
        let expected = shown.clone();
        let read = cx.background_executor().spawn(async move {
            let _guard = lock.lock().await;
            let text = std::fs::read_to_string(&path)
                .map_err(|error| settings_save_error(SettingsSaveError::Read(error)))?;
            let mut file = Settings::parse(&path, &text)
                .map_err(|error| settings_save_error(SettingsSaveError::InvalidSettings(error)))?;
            file.game = base.game;
            if !key.same_list_source(&expected, &file) {
                return Err(notice::FILE_CHANGED_AGAIN.to_owned());
            }
            file.check_for_apply(&base, exile_platform::keys::resolve)
                .map_err(settings_save_error)?;
            Ok(file)
        });
        cx.spawn(async move |view, cx| {
            let result = read.await;
            let _ = view.update(cx, |view, cx| {
                if !Arc::ptr_eq(&before, &view.edits.pending.snapshot()) {
                    return;
                }
                view.settings.update(cx, |store, cx| {
                    if !store
                        .list_conflict()
                        .is_some_and(|conflict| Arc::ptr_eq(&conflict.file, &shown))
                    {
                        return;
                    }
                    if result.is_ok() {
                        // 오류 때문에 아직 저장소에 맡기지 못한 같은 목록도 선택에 포함된다.
                        view.edits.pending.discard(key);
                    }
                    store.finish_list_choice(key, result, cx);
                });
                // 저장을 막은 편집을 버리면서 행 순서가 바뀌면 다음 rebase 전에 입력도 맞춘다.
                if before.chat_macros.groups != view.edits.pending.pending().chat_macros.groups {
                    view.edits
                        .sync_chat_group_inputs(&before.chat_macros.groups, cx);
                }
            });
        })
        .detach();
    }
}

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
            draft: Draft::clean(base.clone()),
            pack: None,
            exe_dir: crate::pack_loader::executable_directory().ok(),
            base,
            restart,
            qol: None,
            window: None,
            apply_state: ApplyState::Idle,
            search_save: None,
            search_pending: None,
            search_failed: None,
            quitting: false,
            path,
            search_strings_file,
            file_write: Arc::default(),
            save_error: None,
            saving: None,
            updates: None,
        }
    }

    pub fn with_executable_dir(mut self, dir: PathBuf) -> Self {
        self.exe_dir = Some(dir);
        self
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
            ApplyState::Saving {
                restart: Some(_),
                ..
            } | ApplyState::Restarting
        )
    }

    /// 저장을 맡은 최신 설정. 저장 중이거나 저장하지 못한 값도 들어 있다.
    pub(super) fn wanted(&self) -> &Arc<Settings> {
        &self.draft.to
    }

    /// 맡은 값을 저장하지 못했는지. 재시작하려던 값만 저장하지 못했으면 `false`다.
    pub(super) fn save_failed(&self) -> bool {
        matches!(self.apply_state, ApplyState::SaveFailed { .. })
            && self.draft.seen != self.draft.to
    }

    pub(super) fn restart_draft(&self) -> Option<&Settings> {
        match &self.apply_state {
            ApplyState::SaveFailed { restart_draft, .. } => restart_draft.as_deref(),
            ApplyState::Idle
            | ApplyState::Typing { .. }
            | ApplyState::Saving { .. }
            | ApplyState::Restarting
            | ApplyState::RestartFailed => None,
        }
    }

    pub(super) fn apply_error(&self) -> Option<&str> {
        match &self.apply_state {
            ApplyState::SaveFailed { error, .. } => Some(error),
            ApplyState::RestartFailed => Some(super::RESTART_FAILED),
            ApplyState::Idle
            | ApplyState::Typing { .. }
            | ApplyState::Saving { .. }
            | ApplyState::Restarting => None,
        }
    }

    pub(super) fn list_conflict(&self) -> Option<&ListConflict> {
        if let ApplyState::SaveFailed { conflict, .. } = &self.apply_state {
            conflict.as_ref()
        } else {
            None
        }
    }

    fn finish_list_choice(
        &mut self,
        key: SettingKey,
        result: Result<Settings, String>,
        cx: &mut Context<Self>,
    ) {
        let ApplyState::SaveFailed {
            error,
            conflict,
            restart_draft,
        } = &mut self.apply_state
        else {
            return;
        };
        *conflict = None;
        cx.notify();
        let file = match result {
            Ok(file) => file,
            Err(message) => {
                *error = message;
                return;
            }
        };
        self.base = Arc::new(file);
        self.draft.discard(key);
        self.draft.rebase(self.base.clone());
        if self.draft.seen == self.draft.to && restart_draft.is_none() {
            self.apply_state = ApplyState::Idle;
        } else {
            *error = notice::NOT_SAVED.into();
        }
        self.sync_running_settings();
        cx.emit(ApplyResult::Applied);
    }

    pub(super) fn keep_editing(&mut self, cx: &mut Context<Self>) {
        if let ApplyState::SaveFailed { conflict, .. } = &mut self.apply_state {
            *conflict = None;
            cx.notify();
        }
    }

    pub(crate) fn shutting_down(&self) -> bool {
        self.quitting || matches!(self.apply_state, ApplyState::Restarting)
    }

    pub(crate) fn blocks_external_restart(&self) -> bool {
        self.blocks_exit(super::ExitKind::ManualRestart)
    }

    pub(crate) fn blocks_exit(&self, exit: super::ExitKind) -> bool {
        use super::Unsettled::*;
        let pending = self.shutting_down()
            || matches!(
                self.apply_state,
                ApplyState::Typing { .. } | ApplyState::Saving { .. }
            );
        (pending && exit.blocks(SettingsPending))
            || (matches!(self.apply_state, ApplyState::SaveFailed { .. })
                && exit.blocks(SettingsFailed))
            || self.live_or_search_blocks(exit)
    }

    fn live_or_search_blocks(&self, exit: super::ExitKind) -> bool {
        use super::Unsettled::*;
        (self.saving.is_some() && exit.blocks(LivePending))
            || (self.save_error.is_some() && exit.blocks(LiveFailed))
            || (self.is_search_saving() && exit.blocks(SearchPending))
            || (self.search_failed.is_some() && exit.blocks(SearchFailed))
    }

    /// 재시작 적용으로 함께 저장할 수 없는 별도 쓰기다.
    pub(super) fn has_unsaved_live_or_search(&self) -> bool {
        self.live_or_search_blocks(super::ExitKind::ManualRestart)
    }

    pub(super) fn busy(&self) -> bool {
        self.quitting || self.is_applying()
    }

    pub(super) fn discard_failed_save(&mut self) {
        if matches!(self.apply_state, ApplyState::SaveFailed { .. }) {
            self.draft = Draft::clean(self.base.clone());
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
        if self.blocks_external_restart() {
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

    fn sync_running_settings(&mut self) {
        self.running = Arc::new(self.running.applying_without_restart(&self.base));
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
        self.set_live(Arc::new(live), cx);
        if self.saving.is_none() {
            self.saving = Some(cx.spawn(Self::save_pending));
        }
    }

    pub(super) fn discard_failed_live(&mut self, cx: &mut Context<Self>) {
        if !self.quitting && self.saving.is_none() && self.save_error.take().is_some() {
            self.set_live(self.saved_live.clone(), cx);
        }
    }

    fn set_live(&mut self, live: Arc<LiveSettings>, cx: &mut Context<Self>) {
        if live.ui != self.live.ui {
            let theme = cx.global_mut::<Theme>();
            let family = if live.ui.font_family != self.live.ui.font_family {
                live.ui.font_family.clone().into()
            } else {
                theme.font_family.clone()
            };
            *theme = Theme::new(family, &live.ui);
            cx.refresh_windows();
        }
        self.live = live;
        cx.notify();
    }

    /// 새 요청을 닫고 이미 받은 저장을 한 번에 회수한다. 창을 닫기 전에 호출한다.
    pub(crate) fn begin_quit(
        &mut self,
        cx: &mut Context<Self>,
    ) -> impl Future<Output = ()> + use<> {
        self.retry_live_save(cx);
        if let Some(restart) = self.restart_draft() {
            self.draft.to = Arc::new(restart.applying_without_restart(&self.draft.to));
        }
        if matches!(
            self.apply_state,
            ApplyState::Typing { .. } | ApplyState::SaveFailed { .. }
        ) {
            self.start_save(None, cx);
        }
        if let Some(failed) = self.search_failed.take() {
            let mode = failed.mode.without_overwrite_confirmation();
            self.commit_search(failed.strings, mode, false, cx);
        }
        if matches!(self.search_save, Some(SearchSave::Typing { .. })) {
            self.start_search_save(cx);
        }
        self.quitting = true;
        // 종료로 창을 바로 닫기 전에 프리셋 이름을 모델에 반영한다.
        cx.notify();
        self.cancel_updates();
        let live = self.saving.take();
        let apply = std::mem::replace(&mut self.apply_state, ApplyState::Idle);
        let search = self.search_save.take();
        async move {
            if let Some(task) = live {
                task.await;
            }
            if let ApplyState::Saving { task, .. } = apply {
                task.await;
            }
            if let Some(SearchSave::Writing(task)) = search {
                task.await;
            }
        }
    }

    pub fn is_search_saving(&self) -> bool {
        self.search_save.is_some()
    }

    /// 검색 목록 저장을 맡는다. 파일을 바꾸는 저장은 한 번에 하나이며, 그동안 맡은 목록은 이어서 저장한다.
    pub(super) fn commit_search(
        &mut self,
        strings: Arc<SearchStrings>,
        mode: SearchSaveMode,
        typing: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.busy() {
            return false;
        }
        self.search_failed = None;
        self.search_pending = Some(PendingSearch {
            strings,
            mode,
            typing,
        });
        if !matches!(self.search_save, Some(SearchSave::Writing(_))) {
            if typing {
                self.wait_search_typing(cx);
            } else {
                self.start_search_save(cx);
            }
        }
        cx.notify();
        true
    }

    fn wait_search_typing(&mut self, cx: &mut Context<Self>) {
        self.search_save = Some(SearchSave::Typing {
            _pause: after_typing(cx, Self::start_search_save),
        });
    }

    fn start_search_save(&mut self, cx: &mut Context<Self>) {
        self.search_save = Some(SearchSave::Writing(cx.spawn(Self::save_search_pending)));
    }

    async fn save_search_pending(this: WeakEntity<Self>, cx: &mut AsyncApp) {
        loop {
            let Ok(Some((submitted, path, lock))) = this.update(cx, |store, _| {
                let pending = store.search_pending.take()?;
                let path = store.search_strings_file.clone();
                Some((pending, path, store.file_write.clone()))
            }) else {
                return;
            };
            let strings = submitted.strings.clone();
            let mode = submitted.mode.clone();
            let result = cx
                .background_executor()
                .spawn(async move { write_search_strings(strings, mode, &path, &lock).await })
                .await;
            let more = this.update(cx, |store, cx| {
                // 밖에서 바꾼 파일이나 쓰지 못한 파일은 사용자가 고른 뒤 다시 저장한다.
                let error = match &result {
                    SearchSaveResult::Saved { bytes, .. } => {
                        if let Some(pending) = &mut store.search_pending {
                            pending.mode = SearchSaveMode::IfUnchanged(Some(bytes.clone()));
                        }
                        None
                    }
                    SearchSaveResult::Stale => Some(None),
                    SearchSaveResult::Error(message) => Some(Some(message.clone())),
                };
                if let Some(error) = error {
                    cx.emit(BackgroundSaveFailed(error.clone().unwrap_or_else(|| {
                        "편집 중에 정규식 파일이 바뀌어 저장하지 못했습니다".into()
                    })));
                    let latest = store.search_pending.take();
                    store.search_failed = Some(FailedSearch {
                        strings: latest.map_or(submitted.strings, |pending| pending.strings),
                        mode: submitted.mode,
                        error,
                    });
                }
                let more = match &store.search_pending {
                    Some(pending) if pending.typing && !store.quitting => {
                        store.wait_search_typing(cx);
                        false
                    }
                    Some(_) => true,
                    None => {
                        store.search_save = None;
                        false
                    }
                };
                cx.emit(result);
                cx.notify();
                more
            });
            if !matches!(more, Ok(true)) {
                return;
            }
        }
    }

    /// 설정 창에서 `from`을 `to`로 바꾼 만큼 저장을 맡는다. 창을 닫아도 저장은 여기서 끝난다.
    /// 파일을 바꾸는 저장은 한 번에 하나이며, 그동안 맡은 값은 이어서 저장한다.
    pub(super) fn commit(
        &mut self,
        from: &Settings,
        to: &Settings,
        kind: Commit,
        pack: Arc<DataPack>,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.busy() || (matches!(kind, Commit::Restart(_)) && self.has_unsaved_live_or_search())
        {
            return false;
        }
        self.draft.edit(from, to);
        self.pack = Some(pack);
        let restart = match kind {
            Commit::Restart(section) => Some(section),
            Commit::Now | Commit::Typing => None,
        };
        if let ApplyState::Saving {
            restart: pending,
            typing,
            ..
        } = &mut self.apply_state
        {
            *pending = restart;
            *typing = matches!(kind, Commit::Typing);
        } else if matches!(kind, Commit::Typing) {
            self.wait_typing(cx);
        } else {
            self.start_save(restart, cx);
        }
        cx.notify();
        true
    }

    pub(super) fn forget_restart_draft(&mut self, cx: &mut Context<Self>) {
        if self.save_failed() {
            if let ApplyState::SaveFailed { restart_draft, .. } = &mut self.apply_state {
                *restart_draft = None;
            }
        } else {
            self.apply_state = ApplyState::Idle;
        }
        cx.notify();
    }

    pub(super) fn retry_save(&mut self, cx: &mut Context<Self>) {
        if self.save_failed() && !self.quitting {
            self.start_save(None, cx);
            cx.notify();
        }
    }

    pub(super) fn retry_live_save(&mut self, cx: &mut Context<Self>) {
        if self.save_error.is_some() && !self.quitting && self.saving.is_none() {
            self.save_error = None;
            self.saving = Some(cx.spawn(Self::save_pending));
            cx.notify();
        }
    }

    /// 쓰기 시작한 값은 유지하고 그 뒤에 입력한 앞부분만 거둔다.
    pub(super) fn withdraw_typing(&mut self, key: SettingKey, cx: &mut Context<Self>) {
        match &self.apply_state {
            ApplyState::Typing { .. } => {
                self.draft.discard(key);
                if self.draft.seen == self.draft.to {
                    self.apply_state = ApplyState::Idle;
                }
            }
            ApplyState::Saving { submitted, .. } => {
                if key.same(submitted, &self.draft.to) {
                    return;
                }
                key.copy(submitted, Arc::make_mut(&mut self.draft.to));
                if self.draft.to == *submitted {
                    self.draft.to = submitted.clone();
                }
            }
            ApplyState::Idle
            | ApplyState::SaveFailed { .. }
            | ApplyState::Restarting
            | ApplyState::RestartFailed => return,
        }
        cx.notify();
    }

    fn wait_typing(&mut self, cx: &mut Context<Self>) {
        self.apply_state = ApplyState::Typing {
            _pause: after_typing(cx, |store, cx| store.start_save(None, cx)),
        };
    }

    fn start_save(&mut self, restart: Option<SettingsSection>, cx: &mut Context<Self>) {
        let task = cx.spawn(Self::save_wanted);
        self.apply_state = ApplyState::Saving {
            task,
            submitted: self.draft.to.clone(),
            restart,
            typing: false,
        };
    }

    async fn save_wanted(this: WeakEntity<Self>, cx: &mut AsyncApp) {
        loop {
            let Ok((submitted, pack, path, lock, update_running, exe_dir)) =
                this.update(cx, |store, _| {
                    if let ApplyState::Saving { submitted, .. } = &mut store.apply_state {
                        *submitted = store.draft.to.clone();
                    }
                    (
                        store.draft.clone(),
                        store.pack.clone(),
                        store.path.clone(),
                        store.file_write.clone(),
                        store.datapack_state().is_some_and(UpdateState::is_running),
                        store.exe_dir.clone(),
                    )
                })
            else {
                return;
            };
            let draft = submitted.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    if let Some(pack) = pack {
                        let home = path.parent().unwrap_or_else(|| Path::new(""));
                        validate_custom_guide(
                            &draft.seen,
                            &draft.to,
                            &pack,
                            home,
                            update_running,
                            exe_dir.as_deref(),
                        )
                        .map_err(|error| (error, None))?;
                    }
                    let _guard = lock.lock().await;
                    draft
                        .save(&path, exile_platform::keys::resolve)
                        .map_err(|error| {
                            let conflict = if let SettingsSaveError::ListChanged(conflict) = &error
                            {
                                Some(conflict.clone())
                            } else {
                                None
                            };
                            (settings_save_error(error), conflict)
                        })
                })
                .await;
            let more = this.update(cx, |store, cx| store.save_finished(&submitted, result, cx));
            if !matches!(more, Ok(true)) {
                return;
            }
        }
    }

    /// 이어서 바로 저장할 값이 있으면 `true`.
    fn save_finished(
        &mut self,
        submitted: &Draft,
        result: Result<SavedDraft, (String, Option<ListConflict>)>,
        cx: &mut Context<Self>,
    ) -> bool {
        let newer = !Arc::ptr_eq(&self.draft.to, &submitted.to);
        // 종료 중에는 상태를 이미 넘겼으므로 기다리지 않고 이어서 저장한다.
        let typing = newer && matches!(self.apply_state, ApplyState::Saving { typing: true, .. });
        cx.notify();
        let conflict = match result {
            Ok(saved) => {
                self.base = Arc::new(saved.settings);
                self.draft.settle(&saved.written, self.base.clone());
                saved.conflict
            }
            Err(_) if typing => {
                self.wait_typing(cx);
                return false;
            }
            Err(_) if newer => return true,
            Err((error, conflict)) => {
                let restarting = self.is_applying();
                if restarting {
                    self.draft.to = Arc::new(self.base.applying_without_restart(&submitted.to));
                }
                let restart_draft = restarting.then(|| submitted.to.clone());
                self.fail_save(error, conflict, restart_draft, cx);
                return false;
            }
        };
        if !newer
            && conflict.is_none()
            && let ApplyState::Saving {
                restart: Some(section),
                ..
            } = self.apply_state
            && self.running.needs_restart(&self.base)
            // 적용을 맡긴 뒤에도 화면 설정을 바꿀 수 있다.
            && !self.has_unsaved_live_or_search()
            && !self.quitting
            && !self
                .qol
                .as_ref()
                .and_then(WeakEntity::upgrade)
                .is_some_and(|model| model.read(cx).blocks_exit(super::ExitKind::ManualRestart))
            && !self
                .window
                .as_ref()
                .and_then(WeakEntity::upgrade)
                .is_some_and(|view| view.read(cx).has_input_in_progress(cx))
        {
            match (self.restart)(section) {
                Ok(()) => {
                    self.apply_state = ApplyState::Restarting;
                    cx.emit(ApplyResult::RestartStarted(section));
                }
                Err(error) => {
                    log::warn!("저장 후 앱을 재시작하지 못했습니다 ({:?})", error.kind());
                    self.apply_state = ApplyState::RestartFailed;
                    self.sync_running_settings();
                    cx.emit(ApplyResult::RestartFailed);
                }
            }
            return false;
        }
        self.sync_running_settings();
        cx.emit(ApplyResult::Applied);
        if typing {
            self.wait_typing(cx);
        } else if newer {
            return true;
        } else if let Some(conflict) = conflict {
            let error = settings_save_error(SettingsSaveError::ListChanged(conflict.clone()));
            self.fail_save(error, Some(conflict), None, cx);
        } else {
            self.apply_state = ApplyState::Idle;
        }
        false
    }

    fn fail_save(
        &mut self,
        error: String,
        conflict: Option<ListConflict>,
        restart_draft: Option<Arc<Settings>>,
        cx: &mut Context<Self>,
    ) {
        log::warn!("설정을 저장하지 못했습니다: {error}");
        self.apply_state = ApplyState::SaveFailed {
            error: error.clone(),
            conflict,
            restart_draft,
        };
        cx.emit(ApplyResult::SaveFailed(error));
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
                    store.save_error = result.err().map(|message| {
                        log::warn!("실시간 설정 저장 실패: {message}");
                        let error = format!("저장 실패: {message}");
                        cx.emit(BackgroundSaveFailed(error.clone()));
                        error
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

fn after_typing(
    cx: &mut Context<SettingsStore>,
    save: fn(&mut SettingsStore, &mut Context<SettingsStore>),
) -> Task<()> {
    let timer = cx.background_executor().timer(TYPING_PAUSE);
    cx.spawn(async move |store, cx| {
        timer.await;
        let _ = store.update(cx, save);
    })
}

async fn write_search_strings(
    strings: Arc<SearchStrings>,
    mode: SearchSaveMode,
    path: &Path,
    lock: &Mutex<()>,
) -> SearchSaveResult {
    let toml = strings.to_toml();
    match SearchStrings::parse(path, &toml) {
        Ok(parsed) if parsed == *strings => {}
        Ok(_) => {
            return SearchSaveResult::Error(
                "search_strings.toml: 저장할 정규식을 다시 읽을 수 없습니다".into(),
            );
        }
        Err(d) => {
            return SearchSaveResult::Error(format!(
                "search_strings.toml:{}:{}: 저장할 정규식을 다시 읽을 수 없습니다",
                d.line, d.column
            ));
        }
    }
    let bytes = toml.into_bytes();
    let _write = lock.lock().await;
    let result = match mode {
        SearchSaveMode::IfUnchanged(baseline) => {
            save_atomic_if_matches(path, baseline.as_deref(), &bytes)
        }
        SearchSaveMode::Overwrite => {
            save_atomic_bytes(path, &bytes).map(|()| ConditionalSave::Saved)
        }
    };
    match result {
        Ok(ConditionalSave::Saved) => SearchSaveResult::Saved {
            strings,
            bytes,
            saved_at: Instant::now(),
        },
        Ok(ConditionalSave::Stale) => SearchSaveResult::Stale,
        Err(_) => SearchSaveResult::Error("search_strings.toml: 정규식 저장 실패".into()),
    }
}

pub(super) fn check_guide_destination(home: &Path, guide_dir: &Path) -> Result<(), String> {
    if guide_in_managed_pack(home, guide_dir, &Game::ALL) {
        return Err(crate::copy::notice::GUIDE_IN_DATAPACK.into());
    }
    Ok(())
}

fn validate_custom_guide(
    base: &Settings,
    pending: &Settings,
    active_pack: &Arc<DataPack>,
    home: &Path,
    update_running: bool,
    exe_dir: Option<&Path>,
) -> Result<(), String> {
    let folder = &pending.paths.guide_dir;
    let changed = *folder != base.paths.guide_dir;
    let check_contents = pending.guide.enabled
        && (changed
            || !base.guide.enabled
            || base.paths.datapack_dir != pending.paths.datapack_dir);
    if folder.is_empty() || (!changed && !check_contents) {
        return Ok(());
    }

    let guide_dir = Path::new(folder);
    check_guide_destination(home, guide_dir)?;
    if !check_contents || startup_game(home, &pending.paths).0 != Game::Poe1 {
        return Ok(());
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
        exe_dir,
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
    exe_dir: Option<&Path>,
) -> Option<Arc<DataPack>> {
    let game = Game::Poe1;
    let installed = if configured.is_empty() {
        if let Some(bundled) = bundled_datapack_dir(exe_dir?, game) {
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
            validate_custom_guide(&base, pending, &active_pack, folder.path(), false, None)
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
            validate_custom_guide(
                &base,
                &pending,
                &active,
                home.path(),
                update_running,
                Some(&home.path().join("bin")),
            )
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
        std::fs::write(&path, "[chat_macros]\ngroups = 'secret-macro-val'\n").unwrap();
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
