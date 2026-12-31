use std::{
    path::Path,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use exile_core::{
    game::Game,
    ids::AreaId,
    lab::{self, Tracker},
    log::LogEvent,
};
use exile_platform::{clipboard, instance::open_url};
use gpui::{AsyncApp, Task, WindowId};

use super::Coordinator;
use crate::{
    app::{
        MenuInput,
        lab_import::{CompassFailure, ImportJob, ImportUpdate, LabAssets, LabFiles, POELAB},
    },
    copy::notice,
    session::{NoticeLevel, UiNotice},
    ui::lab::{Action, Snapshot},
    ui::lab_import_banner::{CompassStep, LabImportGuide},
};

struct PendingImage {
    image: Arc<gpui::RenderImage>,
    confirm: futures::channel::oneshot::Sender<()>,
}

pub(super) struct LabState {
    guide: Option<LabImportGuide>,
    pending: Option<PendingImage>,
    pub(super) enabled: bool,
    files: Arc<LabFiles>,
    assets: LabAssets,
    loaded: bool,
    loading: Option<(u64, Task<()>)>,
    import: Option<(u64, Task<()>)>,
    token: u64,
    revision: u64,
    tracker: Option<Tracker>,
    generated_area: Option<(AreaId, Option<u64>)>,
    area_name: Option<String>,
}

fn utc_day() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
        / 86_400
}

impl LabState {
    pub(super) fn is_importing(&self) -> bool {
        self.import.is_some()
    }

    pub(super) fn new(home: &Path) -> Self {
        Self {
            guide: None,
            pending: None,
            enabled: false,
            files: Arc::new(LabFiles::new(home)),
            assets: LabAssets::default(),
            loaded: false,
            loading: None,
            import: None,
            token: 0,
            revision: 0,
            tracker: None,
            generated_area: None,
            area_name: None,
        }
    }

    pub(super) fn area_seed(&self, area: &str) -> Option<u64> {
        self.generated_area
            .as_ref()
            .filter(|(generated, _)| generated.as_str() == area)
            .and_then(|(_, seed)| *seed)
    }

    fn next_token(&mut self) -> u64 {
        self.token += 1;
        self.token
    }

    pub(super) fn on_log(&mut self, event: &LogEvent) {
        match event {
            LogEvent::AreaGenerated { area, seed, .. } => {
                self.generated_area = Some((area.clone(), *seed));
                self.area_name = None;
                if let (Some(compass), Some(tracker)) =
                    (self.assets.compass.as_ref(), self.tracker.as_mut())
                    && self.enabled
                {
                    tracker.on_area(compass, area.as_str(), *seed);
                }
            }
            LogEvent::AreaEntered { name } => {
                self.area_name = Some(name.clone());
                if let (Some(compass), Some(tracker)) =
                    (self.assets.compass.as_ref(), self.tracker.as_mut())
                    && self.enabled
                {
                    tracker.on_entered(compass, name);
                }
            }
            LogEvent::LevelUp { .. }
            | LogEvent::PlayerDeath { .. }
            | LogEvent::PermanentReward { .. }
            | LogEvent::NpcDialogue { .. }
            | LogEvent::WebRoot { .. }
            | LogEvent::LoginServerConnected
            | LogEvent::HideoutSpawned
            | LogEvent::InfamousMercenary
            | LogEvent::GraftbloodWarning => return,
        }
        self.revision += 1;
    }

    fn set_enabled(&mut self, enabled: bool) {
        if self.enabled == enabled {
            return;
        }
        self.enabled = enabled;
        if !enabled {
            self.cancel_import();
            self.reset_assets();
        }
    }

    fn begin_import(&mut self) -> u64 {
        let token = self.next_token();
        if self.cancel_import() {
            self.reset_assets();
        }
        self.guide = Some(LabImportGuide::AwaitImage);
        self.files.set_import_token(token);
        token
    }

    pub(super) fn guide(&self) -> Option<LabImportGuide> {
        self.guide
    }

    pub(super) fn clear_saved_guide(&mut self) {
        if matches!(self.guide, Some(LabImportGuide::Saved { .. })) {
            self.guide = None;
        }
    }

    pub(super) fn dismiss_import_guide(&mut self) {
        if self.cancel_import() {
            self.reset_assets();
        }
    }

    fn cancel_import(&mut self) -> bool {
        self.guide = None;
        self.finish_import()
    }

    fn finish_import(&mut self) -> bool {
        if self.import.is_none() {
            return false;
        }
        if self.pending.take().is_some() {
            self.revision += 1;
        }
        self.files.set_import_token(0);
        self.import = None;
        true
    }

    fn reset_assets(&mut self) {
        self.loading = None;
        self.loaded = false;
        self.assets = LabAssets::default();
        self.tracker = None;
        self.revision += 1;
    }

    pub(super) fn reset_location(&mut self) {
        self.generated_area = None;
        self.area_name = None;
        self.tracker = None;
        self.revision += 1;
    }

    pub(super) fn disconnect(&mut self) {
        if self.cancel_import() {
            self.generated_area = None;
            self.area_name = None;
            self.reset_assets();
        } else {
            self.reset_location();
        }
    }

    pub(super) fn stamp(&self) -> (u64, u64) {
        (self.revision, utc_day())
    }

    pub(super) fn snapshot(&self) -> Snapshot {
        if let (Some(pending), Some((token, _))) = (&self.pending, &self.import) {
            return Snapshot::pending(Arc::clone(&pending.image), *token);
        }
        Snapshot::new(
            self.assets.image.clone(),
            self.assets.compass.as_ref(),
            self.tracker.as_ref(),
            self.area_name.as_deref(),
            utc_day(),
        )
    }
}

impl Drop for LabState {
    fn drop(&mut self) {
        self.cancel_import();
    }
}

impl Coordinator {
    pub(super) fn sync_lab(&mut self, cx: &mut AsyncApp) {
        let enabled = self.settings.guide.enabled
            && self.app_state.game == Game::Poe1
            && self
                .settings_store
                .read_with(cx, |settings, _| settings.live().guide.lab_layout);
        self.lab.set_enabled(enabled);
        if !enabled {
            return;
        }
        if !self.lab.loaded && self.lab.loading.is_none() {
            let token = self.lab.next_token();
            let files = Arc::clone(&self.lab.files);
            let tx = self.menu_tx.clone();
            let task = cx.background_executor().spawn(async move {
                let assets = files.load();
                let _ = tx.try_send(MenuInput::LabLoaded { token, assets });
            });
            self.lab.loading = Some((token, task));
        }
        if self.lab.tracker.is_none()
            && let Some(compass) = &self.lab.assets.compass
        {
            let area = self.model.read_with(cx, |model, _| {
                model
                    .session
                    .area_for_layout()
                    .map(|area| area.as_str().to_owned())
            });
            let seed = area.as_deref().and_then(|area| self.lab.area_seed(area));
            self.lab.tracker = Some(Tracker::start(
                compass,
                area.as_deref().unwrap_or(""),
                self.lab.area_name.as_deref(),
                seed,
            ));
            self.lab.revision += 1;
        }
    }

    pub(super) fn lab_loaded(&mut self, token: u64, assets: LabAssets) {
        if self
            .lab
            .loading
            .as_ref()
            .is_some_and(|(active, _)| *active == token)
        {
            self.lab.loading = None;
            self.lab.loaded = true;
            self.lab.assets = assets;
            self.lab.tracker = None;
            self.lab.revision += 1;
        }
    }

    pub(super) fn start_lab_import(&mut self, cx: &mut AsyncApp, launch_sequence: u32) {
        let Some(pid) = self
            .attached
            .as_ref()
            .filter(|_| self.lab.enabled)
            .map(|current| current.game.pid)
        else {
            return;
        };
        let token = self.lab.begin_import();
        let job = ImportJob {
            token,
            pid,
            launch_sequence,
            files: Arc::clone(&self.lab.files),
            tx: self.menu_tx.clone(),
        };
        let executor = cx.background_executor().clone();
        self.lab.import = Some((token, executor.spawn(job.run(executor.clone()))));
    }

    pub(super) fn lab_import_update(&mut self, token: u64, update: ImportUpdate) {
        let in_game = self
            .attached
            .as_ref()
            .is_some_and(|current| current.in_foreground());
        if let Some(notice) = self.lab.import_update(token, update, in_game) {
            self.windows.notices.push(notice);
        }
    }

    pub(super) fn handle_lab_action(
        &mut self,
        cx: &mut AsyncApp,
        window: WindowId,
        action: Action,
    ) {
        if !self.lab.enabled
            || !self.overlays.guide_hint.owns_lab_window(window)
            || !self
                .attached
                .as_ref()
                .is_some_and(|current| current.in_foreground())
        {
            return;
        }
        match action {
            Action::OpenPoelab => {
                let launch_sequence = clipboard::sequence();
                match open_url(POELAB) {
                    Ok(()) => self.start_lab_import(cx, launch_sequence),
                    Err(error) => {
                        log::warn!("Poelab 열기 실패: {error}");
                        self.windows.notices.push(UiNotice::new(
                            "lab-import",
                            notice::OPEN_URL_FAILED,
                            NoticeLevel::Error,
                        ));
                    }
                }
            }
            Action::ConfirmImage(token) => self.lab.decide_image(token, true),
            Action::DiscardImage(token) => self.lab.decide_image(token, false),
            Action::Place(index) => {
                let lab = &mut self.lab;
                if let (Some(compass), Some(tracker), Some(name)) = (
                    lab.assets.compass.as_ref(),
                    lab.tracker.as_mut(),
                    lab.area_name.as_deref(),
                ) && tracker.place(compass, index, name)
                {
                    lab.revision += 1;
                }
            }
        }
    }
}

impl LabState {
    fn decide_image(&mut self, token: u64, confirm: bool) {
        if self.import.as_ref().map(|(active, _)| *active) != Some(token) {
            return;
        }
        if let Some(pending) = self.pending.take() {
            self.revision += 1;
            if confirm {
                let _ = pending.confirm.send(());
            } else {
                self.cancel_import();
            }
        }
    }

    fn import_update(
        &mut self,
        token: u64,
        update: ImportUpdate,
        in_game: bool,
    ) -> Option<UiNotice> {
        let current = self
            .import
            .as_ref()
            .is_some_and(|(active, _)| *active == token);
        if !current {
            return None;
        }
        let (key, text, level) = match update {
            ImportUpdate::ImageCopied => {
                self.guide = Some(LabImportGuide::AwaitCompass(CompassStep::Copy));
                return None;
            }
            ImportUpdate::Finished => {
                self.finish_import();
                if !matches!(self.guide, Some(LabImportGuide::Saved { .. })) {
                    self.guide = None;
                }
                return None;
            }
            ImportUpdate::ReturnedWithoutImage => {
                self.cancel_import();
                (
                    "lab-import",
                    "미궁 배치 그림을 받지 못해 가져오기를 중단했습니다",
                    NoticeLevel::Error,
                )
            }
            ImportUpdate::Pending(image, confirm, failure) => {
                self.guide = None;
                self.pending = Some(PendingImage { image, confirm });
                self.revision += 1;
                let (text, level) = match failure {
                    None => (
                        "추적 자료가 없습니다. 그림만 저장하거나 취소 후 Poelab을 다시 여세요",
                        NoticeLevel::Info,
                    ),
                    Some(CompassFailure::LinkOnly(_)) => (
                        "추적 자료의 링크만 복사했습니다. 그림만 저장하거나 취소 후 Poelab을 다시 여세요",
                        NoticeLevel::Info,
                    ),
                    Some(CompassFailure::Invalid) => (
                        "올바른 미궁 추적 자료가 아닙니다. 그림만 저장하거나 취소 후 Poelab을 다시 여세요",
                        NoticeLevel::Error,
                    ),
                };
                ("lab-import", text, level)
            }
            ImportUpdate::Saved(assets) => {
                self.guide = (!in_game).then_some(LabImportGuide::Saved {
                    with_compass: assets.compass.is_some(),
                });
                self.loading = None;
                self.loaded = true;
                self.assets = assets;
                self.tracker = None;
                self.revision += 1;
                let text = if self.assets.compass.is_some() {
                    "미궁 배치 그림과 추적 자료를 가져왔습니다"
                } else {
                    "미궁 배치 그림을 가져왔습니다"
                };
                ("lab-import", text, NoticeLevel::Success)
            }
            ImportUpdate::CompassFailed(_) if in_game => return None,
            ImportUpdate::CompassFailed(CompassFailure::LinkOnly(url)) => {
                let opened = open_url(&url).is_ok();
                self.guide = Some(LabImportGuide::AwaitCompass(if opened {
                    CompassStep::CopyOpenedTab
                } else {
                    CompassStep::OpenFailed
                }));
                if !opened {
                    (
                        "lab-import",
                        "추적 자료 주소를 열지 못했습니다",
                        NoticeLevel::Error,
                    )
                } else {
                    (
                        "lab-import",
                        "추적 자료를 브라우저에서 열었습니다. 열린 탭의 내용을 모두 복사하세요",
                        NoticeLevel::Info,
                    )
                }
            }
            ImportUpdate::CompassFailed(CompassFailure::Invalid) => {
                self.guide = Some(LabImportGuide::AwaitCompass(CompassStep::Invalid));
                (
                    "lab-import",
                    "올바른 미궁 추적 자료가 아닙니다. 게임으로 돌아오기 전에 추적 자료를 다시 복사하세요",
                    NoticeLevel::Error,
                )
            }
            ImportUpdate::SaveFailed => {
                self.cancel_import();
                self.reset_assets();
                (
                    "lab-import",
                    "미궁 자료를 저장하지 못했습니다",
                    NoticeLevel::Error,
                )
            }
        };
        Some(UiNotice::new(key, text, level))
    }
}

pub(super) fn in_lab(area: Option<&str>) -> bool {
    area.is_some_and(lab::is_lab_area)
}

#[cfg(all(test, windows))]
#[path = "../../../tests/race_stress/lab.rs"]
mod race_stress;

#[cfg(test)]
mod tests {
    use super::*;
    use exile_core::lab::Compass;
    use gpui::RenderImage;
    use image::{Frame, RgbaImage};

    #[test]
    fn disconnect_with_an_active_import_requires_reloading_cached_assets() {
        let dir = tempfile::tempdir().unwrap();
        let mut lab = LabState::new(dir.path());
        lab.set_enabled(true);
        lab.loaded = true;
        lab.assets.image = Some(Arc::new(RenderImage::new([Frame::new(RgbaImage::new(
            1, 1,
        ))])));
        let token = lab.next_token();
        lab.files.set_import_token(token);
        lab.import = Some((token, Task::ready(())));

        lab.disconnect();

        assert!(lab.import.is_none());
        assert!(!lab.loaded);
        assert!(lab.assets.image.is_none());
        let delayed_image = Arc::new(RenderImage::new([Frame::new(RgbaImage::new(2, 2))]));
        assert!(
            lab.import_update(
                token,
                ImportUpdate::Saved(LabAssets {
                    image: Some(delayed_image),
                    compass: None
                }),
                false
            )
            .is_none()
        );
        assert!(lab.assets.image.is_none());
    }

    fn importing_lab() -> (LabState, u64) {
        let mut lab = LabState::new(Path::new("."));
        lab.set_enabled(true);
        let token = lab.begin_import();
        lab.import = Some((token, Task::ready(())));
        (lab, token)
    }

    #[test]
    fn import_guide_tracks_copy_retries_and_keeps_success_until_return() {
        use LabImportGuide::*;
        let (mut lab, token) = importing_lab();
        assert_eq!(lab.guide(), Some(AwaitImage));
        assert!(
            lab.import_update(token + 1, ImportUpdate::ImageCopied, false)
                .is_none()
        );
        assert_eq!(lab.guide(), Some(AwaitImage));
        assert!(
            lab.import_update(token, ImportUpdate::ImageCopied, false)
                .is_none()
        );
        lab.clear_saved_guide();
        assert_eq!(lab.guide(), Some(AwaitCompass(CompassStep::Copy)));
        for (reason, expected) in [
            (
                CompassFailure::LinkOnly("http://example.invalid/".into()),
                CompassStep::OpenFailed,
            ),
            (CompassFailure::Invalid, CompassStep::Invalid),
        ] {
            assert!(
                lab.import_update(token, ImportUpdate::CompassFailed(reason), false)
                    .is_some()
            );
            assert_eq!(lab.guide(), Some(AwaitCompass(expected)));
        }
        let assets = LabAssets {
            image: None,
            compass: Some(Compass {
                date: None,
                difficulty: "Normal".into(),
                rooms: Vec::new(),
            }),
        };
        lab.import_update(token, ImportUpdate::Saved(assets), false);
        assert_eq!(lab.guide(), Some(Saved { with_compass: true }));
        lab.import_update(token, ImportUpdate::Finished, false);
        assert!(!lab.is_importing());
        lab.import_update(token, ImportUpdate::ImageCopied, false);
        assert_eq!(lab.guide(), Some(Saved { with_compass: true }));
        lab.clear_saved_guide();
        assert_eq!(lab.guide(), None);
    }

    #[test]
    fn guide_closes_on_timeout_failure_preview_or_in_game_save() {
        let image = Arc::new(RenderImage::new([Frame::new(RgbaImage::new(1, 1))]));
        for update in [
            ImportUpdate::Finished,
            ImportUpdate::ReturnedWithoutImage,
            ImportUpdate::SaveFailed,
            ImportUpdate::Saved(LabAssets::default()),
            ImportUpdate::Pending(image, futures::channel::oneshot::channel().0, None),
        ] {
            let (mut lab, token) = importing_lab();
            lab.import_update(token + 1, ImportUpdate::Finished, false);
            assert_eq!(lab.guide(), Some(LabImportGuide::AwaitImage));
            lab.import_update(token, update, true);
            assert_eq!(lab.guide(), None);
        }
    }

    #[test]
    fn dismissal_disable_and_disconnect_clear_active_and_saved_guides() {
        for saved in [false, true] {
            for close in [
                LabState::dismiss_import_guide,
                LabState::disconnect,
                |lab: &mut LabState| lab.set_enabled(false),
            ] {
                let (mut lab, token) = importing_lab();
                if saved {
                    lab.import_update(token, ImportUpdate::Saved(LabAssets::default()), false);
                    lab.import_update(token, ImportUpdate::Finished, false);
                    assert_eq!(
                        lab.guide(),
                        Some(LabImportGuide::Saved {
                            with_compass: false
                        })
                    );
                }
                close(&mut lab);
                assert!(!lab.is_importing());
                lab.import_update(token, ImportUpdate::ImageCopied, false);
                assert_eq!(lab.guide(), None);
            }
        }
    }

    #[test]
    fn dismissing_an_active_import_reloads_files_a_running_save_may_replace() {
        let (mut lab, token) = importing_lab();
        lab.loaded = true;
        lab.dismiss_import_guide();
        lab.import_update(token, ImportUpdate::Saved(LabAssets::default()), false);
        assert!(!lab.loaded);

        let (mut lab, token) = importing_lab();
        lab.import_update(token, ImportUpdate::Saved(LabAssets::default()), false);
        lab.import_update(token, ImportUpdate::Finished, false);
        lab.dismiss_import_guide();
        assert!(lab.loaded);
    }

    #[test]
    fn link_copied_on_return_has_one_actionable_notice() {
        check_return_notice("https://www.poelab.com/layout.json", "링크만 복사했습니다");
    }

    #[test]
    fn invalid_json_on_return_has_one_actionable_notice() {
        check_return_notice(r#"{"difficulty":}"#, "올바른 미궁 추적 자료가 아닙니다");
    }

    fn check_return_notice(text: &str, reason: &str) {
        let (mut lab, _) = importing_lab();
        let mut notices = Vec::new();
        for input in crate::app::lab_import::tests::compass_on_return(text) {
            if let MenuInput::LabImport { token, update } = input {
                notices.extend(lab.import_update(token, update, true));
            }
        }
        assert_eq!(notices.len(), 1);
        let message = &notices[0].text;
        assert!(message.contains(reason) && message.contains("취소") && message.contains("Poelab"));
        assert!(!message.contains("돌아오기 전에"));
        assert!(lab.pending.is_some() && lab.is_importing());
    }

    #[test]
    fn returning_after_copying_non_image_warns_once_and_keeps_the_layout() {
        use crate::app::lab_import::tests::watch_first_outside_observation;

        let (mut lab, token) = importing_lab();
        let image = Arc::new(RenderImage::new([Frame::new(RgbaImage::new(1, 1))]));
        lab.loaded = true;
        lab.assets.image = Some(Arc::clone(&image));

        let mut notices = Vec::new();
        for input in watch_first_outside_observation(11, 11, || Ok((11, None))) {
            if let MenuInput::LabImport { token, update } = input {
                notices.extend(lab.import_update(token, update, true));
            }
        }
        notices.extend(lab.import_update(token, ImportUpdate::Finished, true));

        assert_eq!(
            notices.len(),
            1,
            "새 그림 없이 복귀하면 중단 안내가 한 번 떠야 합니다"
        );
        assert_eq!(notices[0].level, NoticeLevel::Error);
        assert_eq!(
            notices[0].text,
            "미궁 배치 그림을 받지 못해 가져오기를 중단했습니다"
        );
        assert!(Arc::ptr_eq(lab.assets.image.as_ref().unwrap(), &image));
    }

    #[test]
    fn stale_decision_cannot_confirm_and_discard_preserves_the_live_image() {
        let (mut lab, token) = importing_lab();
        let old = Arc::new(RenderImage::new([Frame::new(RgbaImage::new(1, 1))]));
        lab.assets.image = Some(old.clone());
        let new = Arc::new(RenderImage::new([Frame::new(RgbaImage::new(2, 2))]));
        let (confirm, mut decision) = futures::channel::oneshot::channel();
        lab.import_update(token, ImportUpdate::Pending(new, confirm, None), true);
        lab.decide_image(token + 1, true);
        assert_eq!(decision.try_recv().unwrap(), None);
        lab.decide_image(token, false);
        assert!(decision.try_recv().is_err());
        assert!(!lab.is_importing());
        assert!(lab.pending.is_none());
        assert!(Arc::ptr_eq(lab.assets.image.as_ref().unwrap(), &old));
    }

    #[test]
    fn a_saved_compass_replaces_the_earlier_failure_notice() {
        let (mut lab, token) = importing_lab();
        lab.assets.image = Some(Arc::new(RenderImage::new([Frame::new(RgbaImage::new(
            1, 1,
        ))])));
        let failed = lab
            .import_update(
                token,
                ImportUpdate::CompassFailed(CompassFailure::Invalid),
                false,
            )
            .unwrap();
        let compass = Compass {
            date: None,
            difficulty: "Normal".into(),
            rooms: Vec::new(),
        };
        let saved = lab
            .import_update(
                token,
                ImportUpdate::Saved(LabAssets {
                    image: lab.assets.image.clone(),
                    compass: Some(compass),
                }),
                false,
            )
            .unwrap();
        assert_eq!(saved.key, failed.key);
    }

    #[test]
    fn a_copied_link_does_not_open_the_browser_over_the_game() {
        let (mut lab, token) = importing_lab();
        // HTTPS가 아닌 주소는 열려고 하면 실패하므로 문구로 열기를 시도했는지 가른다.
        let mut text = |in_game| {
            let update = ImportUpdate::CompassFailed(CompassFailure::LinkOnly(
                "http://example.invalid/".into(),
            ));
            lab.import_update(token, update, in_game)
                .map(|notice| notice.text)
        };
        assert_eq!(text(false).unwrap(), "추적 자료 주소를 열지 못했습니다");
        assert!(text(true).is_none());
    }

    #[test]
    fn stale_import_updates_leave_assets_and_the_current_job_untouched() {
        let mut lab = LabState::new(Path::new("."));
        lab.set_enabled(true);
        let stale = lab.next_token();
        let current = lab.next_token();
        lab.files.set_import_token(current);
        lab.import = Some((current, Task::ready(())));
        let image = Arc::new(RenderImage::new([Frame::new(RgbaImage::new(1, 1))]));
        let compass = Compass {
            date: None,
            difficulty: "existing".into(),
            rooms: Vec::new(),
        };
        let stale_image = Arc::new(RenderImage::new([Frame::new(RgbaImage::new(2, 2))]));
        let stale_compass = Compass {
            difficulty: "stale".into(),
            ..compass.clone()
        };

        for active in [Some(current), None] {
            if active.is_none() {
                lab.set_enabled(false);
            }
            lab.loaded = true;
            lab.assets = LabAssets {
                image: Some(Arc::clone(&image)),
                compass: Some(compass.clone()),
            };
            let revision = lab.revision;
            for update in [
                ImportUpdate::Pending(
                    Arc::clone(&stale_image),
                    futures::channel::oneshot::channel().0,
                    None,
                ),
                ImportUpdate::Saved(LabAssets {
                    image: Some(Arc::clone(&stale_image)),
                    compass: Some(stale_compass.clone()),
                }),
                ImportUpdate::SaveFailed,
                ImportUpdate::ReturnedWithoutImage,
            ] {
                assert!(lab.import_update(stale, update, false).is_none());
                assert!(lab.loaded);
                assert!(Arc::ptr_eq(lab.assets.image.as_ref().unwrap(), &image));
                assert_eq!(lab.assets.compass.as_ref(), Some(&compass));
                assert_eq!(lab.revision, revision);
                assert_eq!(lab.import.as_ref().map(|(token, _)| *token), active);
            }
        }
    }
}
