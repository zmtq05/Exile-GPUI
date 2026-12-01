//! 미궁 배치 오버레이의 상태: 저장 자료, 추적, 가져오기 감시.

use std::{
    path::Path,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use exile_core::{
    game::Game,
    lab::{self, Tracker},
    log::LogEvent,
};
use exile_platform::instance::open_url;
use gpui::{AsyncApp, Task, WindowId};

use super::Coordinator;
use crate::{
    app::{
        MenuInput,
        lab_import::{ImportJob, ImportUpdate, LabAssets, LabFiles, POELAB},
    },
    session::{NoticeLevel, UiNotice},
    ui::lab::{Action, Snapshot},
};

pub(super) struct LabState {
    /// 설정이 켜져 있고 PoE1이다.
    pub(super) enabled: bool,
    files: Arc<LabFiles>,
    assets: LabAssets,
    loaded: bool,
    loading: Option<(u64, Task<()>)>,
    import: Option<(u64, Task<()>)>,
    token: u64,
    revision: u64,
    tracker: Option<Tracker>,
    /// 마지막 지역 진입 줄의 이름. 지역이 생성되면 비운다.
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
    pub(super) fn new(home: &Path) -> Self {
        Self {
            enabled: false,
            files: Arc::new(LabFiles::new(home)),
            assets: LabAssets::default(),
            loaded: false,
            loading: None,
            import: None,
            token: 0,
            revision: 0,
            tracker: None,
            area_name: None,
        }
    }

    fn next_token(&mut self) -> u64 {
        self.token += 1;
        self.token
    }

    /// 로그는 꺼져 있어도 이름만 따라가 두어 켤 때 바로 위치를 지정할 수 있게 한다.
    pub(super) fn on_log(&mut self, event: &LogEvent) {
        match event {
            LogEvent::AreaGenerated { area, seed, .. } => {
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
            _ => return,
        }
        self.revision += 1;
    }

    /// 켜짐 상태가 바뀌면 자료와 진행을 비운다.
    fn set_enabled(&mut self, enabled: bool) {
        if self.enabled == enabled {
            return;
        }
        self.enabled = enabled;
        if !enabled {
            self.import = None;
            self.reset_assets();
        }
    }

    fn reset_assets(&mut self) {
        self.loading = None;
        self.loaded = false;
        self.assets = LabAssets::default();
        self.tracker = None;
        self.revision += 1;
    }

    pub(super) fn disconnect(&mut self) {
        self.import = None;
        self.area_name = None;
        self.tracker = None;
        self.revision += 1;
    }

    pub(super) fn stamp(&self) -> (u64, u64) {
        (self.revision, utc_day())
    }

    pub(super) fn snapshot(&self) -> Snapshot {
        Snapshot::new(
            self.assets.image.clone(),
            self.assets.compass.as_ref(),
            self.tracker.as_ref(),
            self.area_name.as_deref(),
            utc_day(),
        )
    }
}

impl Coordinator {
    /// 설정을 반영하고, 필요하면 저장 자료를 읽거나 추적을 시작한다.
    pub(super) fn sync_lab(&mut self, cx: &mut AsyncApp) {
        let enabled = self.app_state.game == Game::Poe1
            && self
                .settings_wiring
                .settings
                .read_with(cx, |settings, _| settings.ui().lab_layout);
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
                    .last_area_for_omni()
                    .map(|area| area.as_str().to_owned())
            });
            self.lab.tracker = Some(Tracker::start(
                compass,
                area.as_deref().unwrap_or(""),
                self.lab.area_name.as_deref(),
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

    /// 아이템 링크 메뉴의 poelab.com 선택과 오버레이 아이콘이 쓰는 감시 시작. 이전 감시는 취소한다.
    pub(super) fn start_lab_import(&mut self, cx: &mut AsyncApp) {
        let Some(pid) = self
            .attached
            .as_ref()
            .filter(|_| self.lab.enabled)
            .map(|current| current.game.pid)
        else {
            return;
        };
        let token = self.lab.next_token();
        let job = ImportJob {
            token,
            pid,
            files: Arc::clone(&self.lab.files),
            client: cx.update(|cx| cx.http_client()),
            tx: self.menu_tx.clone(),
        };
        let executor = cx.background_executor().clone();
        self.lab.import = Some((token, executor.spawn(job.run(executor.clone()))));
    }

    /// 파일에 쓴 결과는 감시가 바뀌었어도 반영한다. 화면 밖 동작은 현재 감시의 것만 따른다.
    pub(super) fn lab_import_update(&mut self, token: u64, update: ImportUpdate) {
        let current = self
            .lab
            .import
            .as_ref()
            .is_some_and(|(active, _)| *active == token);
        let (key, text, level) = match update {
            ImportUpdate::Finished => {
                if current {
                    self.lab.import = None;
                }
                return;
            }
            ImportUpdate::Image(image) => {
                self.lab.loading = None;
                self.lab.loaded = true;
                self.lab.assets = LabAssets {
                    image: Some(image),
                    compass: None,
                };
                self.lab.tracker = None;
                self.lab.revision += 1;
                (
                    "lab-image",
                    "미궁 배치 그림을 가져왔습니다",
                    NoticeLevel::Info,
                )
            }
            ImportUpdate::Compass(compass) => {
                if self.lab.assets.image.is_none() {
                    return;
                }
                self.lab.assets.compass = Some(compass);
                self.lab.tracker = None;
                self.lab.revision += 1;
                (
                    "lab-compass",
                    "미궁 추적 자료를 가져왔습니다",
                    NoticeLevel::Info,
                )
            }
            ImportUpdate::OpenBrowser(url) if current => {
                if open_url(&url).is_err() {
                    (
                        "lab-import",
                        "추적 자료 주소를 열지 못했습니다",
                        NoticeLevel::Error,
                    )
                } else {
                    (
                        "lab-import",
                        "추적 자료를 받지 못했습니다. 열린 탭에서 Ctrl+A, Ctrl+C로 복사하세요",
                        NoticeLevel::Error,
                    )
                }
            }
            ImportUpdate::InvalidCompass if current => (
                "lab-import",
                "올바른 미궁 추적 자료가 아닙니다. 열린 탭에서 Ctrl+A, Ctrl+C로 복사하세요",
                NoticeLevel::Error,
            ),
            ImportUpdate::SaveFailed => {
                if current {
                    self.lab.import = None;
                }
                self.lab.reset_assets();
                (
                    "lab-import",
                    "미궁 자료를 저장하지 못했습니다",
                    NoticeLevel::Error,
                )
            }
            ImportUpdate::OpenBrowser(_) | ImportUpdate::InvalidCompass => return,
        };
        self.windows.notices.push(UiNotice::new(key, text, level));
    }

    /// 열려 있는 오버레이 창의 클릭만 받는다.
    pub(super) fn handle_lab_action(
        &mut self,
        cx: &mut AsyncApp,
        window: WindowId,
        action: Action,
    ) {
        if !self.lab.enabled
            || self.overlays.guide_hint.lab_window() != Some(window)
            || !self
                .attached
                .as_ref()
                .is_some_and(|current| current.in_foreground())
        {
            return;
        }
        match action {
            Action::OpenPoelab => match open_url(POELAB) {
                Ok(()) => self.start_lab_import(cx),
                Err(error) => {
                    log::warn!("Poelab 열기 실패: {error}");
                    self.windows.notices.push(UiNotice::new(
                        "lab-import",
                        "주소를 열지 못했습니다",
                        NoticeLevel::Error,
                    ));
                }
            },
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

/// 현재 지역이 미궁(시험 제외)인지.
pub(super) fn in_lab(area: Option<&str>) -> bool {
    area.is_some_and(lab::is_lab_area)
}
