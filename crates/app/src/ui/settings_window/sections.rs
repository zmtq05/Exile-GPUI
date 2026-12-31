use crate::ui::settings_window::ButtonPress;
use crate::ui::widgets::Pressable as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use exile_core::guide::{
    sources::SourceDirs,
    transfer::{ExportError, ImportError, export_text, import_text},
};
use exile_core::state::store::utc_civil;

use exile_core::settings::{
    AUTO_CLOSE_MINUTES_RANGE, FONT_SIZE_RANGE, Feature, GUIDE_FADE_SECONDS_RANGE, LiveSettings,
    SettingKey, ThemePreset,
};
use exile_platform::instance::{open_folder, open_url, reveal_file_or_folder};
use gpui::{ClickEvent, Context, Div, Window, canvas, div, prelude::*};

use super::finder_routes::{FinderLive, shown_in_game};
use super::{
    GuideTab, SettingsSection, SettingsWindow, SizeAnchor,
    editing::{plain_setting_label, with_help},
};
use crate::copy::{action, display, feature, status};
use crate::startup_messages::{LogDetail as _, NoPath, report_error};
use crate::ui::{
    text_input::{COPY_ERROR, TextInputClipboard},
    theme::{self, Theme},
    widgets::{self, ButtonKind},
};
use crate::watch::diagnostics_text;

const GUIDE_EXPORT: &str = "클립보드로 내보내기";
const GUIDE_IMPORT: &str = "클립보드에서 가져오기";
const GUIDE_EXPORTED: &str = "가이드를 클립보드에 복사했습니다";

impl SettingsWindow {
    pub(super) fn shortcut<Open>(
        &self,
        label: &'static str,
        id: &'static str,
        prepare: impl Fn(&Self, &Context<Self>) -> Result<Open, String> + 'static,
        scale: f32,
        cx: &Context<Self>,
    ) -> gpui::Stateful<Div>
    where
        Open: FnOnce() -> Result<(), String> + Send + 'static,
    {
        Self::bind_button(
            widgets::settings_control(label, ButtonKind::Normal, cx.global::<Theme>(), scale)
                .self_start()
                .debug_selector(move || id.into()),
            id,
            true,
            ButtonPress::Action,
            cx,
            move |this, cx| {
                let open = prepare(this, cx);
                this.run_shortcut(label, open, cx);
            },
        )
    }

    pub(super) fn run_shortcut(
        &mut self,
        label: &'static str,
        open: Result<impl FnOnce() -> Result<(), String> + Send + 'static, String>,
        cx: &mut Context<Self>,
    ) {
        if self.shortcut_task.is_some() {
            return;
        }
        self.shortcut_error = None;
        let section = self.section.get();
        // 네트워크 경로 조회가 지연되거나 셸 호출 중에 창 메시지가 처리될 수 있다.
        let result = cx
            .background_executor()
            .spawn(async move { open.and_then(|open| open()) });
        self.shortcut_task = Some(cx.spawn(async move |view, cx| {
            // 셸 오류의 글에는 연 폴더의 경로가 들어 있다.
            let message = result.await.is_err().then(|| {
                log::warn!("{label} 실패");
                format!("{label}에 실패했습니다. 다시 시도하세요")
            });
            let _ = view.update(cx, |view, cx| {
                view.shortcut_task = None;
                if view.section.get() == section {
                    view.shortcut_error = message;
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn guide_transfer_row(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let button = |label: &'static str, id: &'static str, import: bool, help| {
            with_help(
                Self::bind_button(
                    widgets::settings_control(label, ButtonKind::Normal, theme, scale)
                        .debug_selector(move || id.into()),
                    id,
                    true,
                    ButtonPress::Action,
                    cx,
                    move |this, cx| this.transfer_guide(import, cx),
                ),
                help,
            )
        };
        widgets::settings_card_row(theme, scale).child(
            div()
                .flex()
                .flex_wrap()
                .gap(theme.px(theme::SETTINGS_GAP, scale))
                .child(button(
                    GUIDE_EXPORT,
                    "settings-guide-export",
                    false,
                    "현재 가이드 전체를 복사합니다.",
                ))
                .child(button(
                    GUIDE_IMPORT,
                    "settings-guide-import",
                    true,
                    "가이드를 검사해 저장합니다. 덮어쓸 파일만 backup 폴더에 복사합니다.",
                ))
                .children(self.guide_transfer_done.clone().map(|done| {
                    widgets::settings_field_message(
                        "settings-guide-transfer-done",
                        crate::session::NoticeLevel::Success,
                        done,
                        theme,
                        scale,
                    )
                    .justify_start()
                    .debug_selector(|| "settings-guide-transfer-done".into())
                })),
        )
    }

    /// 지금 읽히는 가이드를 클립보드로 보내거나, 클립보드 텍스트를 검사해 가이드 폴더에 쓴다.
    pub(super) fn transfer_guide(&mut self, import: bool, cx: &mut Context<Self>) {
        let label = if import { GUIDE_IMPORT } else { GUIDE_EXPORT };
        if self.shortcut_task.is_some() {
            return;
        }
        self.shortcut_error = None;
        self.guide_transfer_done = None;
        let home = match self.game_home(cx) {
            Ok(home) => home,
            Err(reason) => {
                self.shortcut_error = Some(format!("{label} 실패: {reason}"));
                cx.notify();
                return;
            }
        };
        let settings = self.settings.read(cx);
        let guide_dir = settings.running_guide_dir().map(Path::to_path_buf);
        let app_home = settings.path.parent().unwrap_or(Path::new("")).to_owned();
        let pack = Arc::clone(self.session.read(cx).session.pack());
        let clipboard = import.then(|| TextInputClipboard::read_text(cx));
        let background = cx.background_executor().clone();
        let section = self.section.get();
        self.shortcut_task = Some(cx.spawn(async move |view, cx| {
            let user_dir = home.join("guide");
            let copies_file = home.join("state").join("guide_copies.json");
            let run = move |text: Option<String>| {
                let dirs = SourceDirs {
                    guide_dir: guide_dir.as_deref(),
                    user_dir: &user_dir,
                    pack_dir: &pack.dir,
                };
                let Some(text) = text else {
                    return export_text(&dirs).map_err(|reason| match &reason {
                        ExportError::Read(source) => {
                            log::warn!("{reason} ({})", source.log_detail());
                            reason.to_string()
                        }
                        ExportError::NoGuide
                        | ExportError::InvalidFile(_)
                        | ExportError::DuplicateAct(_) => {
                            format!("{label} 실패: {reason}")
                        }
                    });
                };
                let target = dirs.guide_dir.unwrap_or(dirs.user_dir);
                super::persistence::check_guide_destination(&app_home, target)?;
                let (y, m, d, h, min, s) = utc_civil(SystemTime::now());
                let stamp = format!("{y:04}{m:02}{d:02}{h:02}{min:02}{s:02}");
                import_text(&text, &dirs, &pack, &copies_file, &stamp)
                    .map(|acts| {
                        let acts: Vec<_> = acts.iter().map(u8::to_string).collect();
                        format!("{}막을 가져왔습니다", acts.join(", "))
                    })
                    .map_err(|error| match error {
                        ImportError::Io(_) => report_error(
                            "가이드를 저장하지 못했습니다. 가이드 폴더의 파일과 백업을 확인하세요",
                            NoPath("파일 입출력 실패".into()),
                        )
                        .to_owned(),
                        ImportError::Rollback(_) => {
                            log::warn!("{label} 실패: {error}");
                            error.to_string()
                        }
                        ImportError::Diagnostics(diagnostics) => diagnostics_text(&diagnostics),
                        other @ (ImportError::NoGuide
                        | ImportError::DuplicateAct(_)
                        | ImportError::FileConflict(_)
                        | ImportError::Separators) => other.to_string(),
                    })
            };
            let result = match clipboard {
                Some(read) => match read.await {
                    Ok(Some(text)) => background.spawn(async move { run(Some(text)) }).await,
                    Ok(None) => Err(ImportError::NoGuide.to_string()),
                    Err(_) => Err(crate::copy::notice::CLIPBOARD_READ_FAILED.to_owned()),
                }
                .map_err(|reason| format!("{label} 실패: {reason}")),
                None => match background.spawn(async move { run(None) }).await {
                    Ok(text) => {
                        let Ok(written) =
                            view.update(cx, |_, cx| TextInputClipboard::copy_text(text, cx))
                        else {
                            return;
                        };
                        if written.await {
                            Ok(GUIDE_EXPORTED.to_owned())
                        } else {
                            Err(format!("{label} 실패: {COPY_ERROR}"))
                        }
                    }
                    Err(error) => Err(error),
                },
            };
            let _ = view.update(cx, |view, cx| {
                view.shortcut_task = None;
                if view.section.get() == section {
                    match result {
                        Ok(done) => view.guide_transfer_done = Some(done),
                        Err(message) => view.shortcut_error = Some(message),
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub(super) fn game_home(&self, cx: &Context<Self>) -> Result<PathBuf, String> {
        self.settings
            .read(cx)
            .search_strings_file()
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .ok_or_else(|| "게임 설정 폴더를 찾을 수 없습니다".into())
    }

    /// 정규식을 만드는 사이트를 브라우저로 여는 링크.
    pub(super) fn poe_re_link(&self, scale: f32, cx: &Context<Self>) -> impl IntoElement + use<> {
        let theme = cx.global::<Theme>();
        let (site, url, label) = if self.poe1 {
            ("poe.re", "https://poe.re", "poe.re 열기")
        } else {
            ("poe2.re", "https://poe2.re", "poe2.re 열기")
        };
        Self::bind_button(
            widgets::settings_control(site, ButtonKind::Quiet, theme, scale)
                .h(theme.px(22., scale))
                .px(theme.px(4., scale))
                .gap(theme.px(5., scale))
                .text_size(theme.px(theme::TEXT_SUB, scale))
                .child(
                    widgets::icon(widgets::Icon::Browser, theme.px(14., scale))
                        .text_color(theme.colors.muted_text),
                )
                .debug_selector(|| "settings-open-poe-re".into()),
            "settings-open-poe-re",
            true,
            ButtonPress::Action,
            cx,
            move |this, cx| this.run_shortcut(label, Ok(move || open_url(url)), cx),
        )
    }

    /// 스마트키 안내와 고급 화면이 함께 쓰는 정규식 보정 수 (완료, 대상).
    pub(super) fn search_calibration_counts(&self) -> (usize, usize) {
        use exile_core::{
            rune_ninja::{RUNESHAPING_CONTROLLER_ID, RUNESHAPING_ID},
            search_strings::{BETRAYAL_ID, PASSIVE_TREE_ID},
        };
        let lists = self
            .search
            .calibration
            .iter()
            .filter(|(id, _)| {
                !matches!(
                    id.as_str(),
                    RUNESHAPING_ID | RUNESHAPING_CONTROLLER_ID | PASSIVE_TREE_ID | BETRAYAL_ID
                )
            })
            .map(|(_, value)| value);
        let total = lists.clone().count();
        let ready = lists
            .filter(|(need, _)| *need == crate::omni::CalibrationNeed::Ready)
            .count();
        (ready, total)
    }

    fn calibration_summary(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let (ready, total) = self.search_calibration_counts();
        let summary = if !self.search.calibration_loaded {
            "정규식에서 확인".into()
        } else if total == 0 {
            "보정 대상 없음".into()
        } else {
            format!("보정 완료 {ready}/{total}")
        };
        widgets::settings_card_row(theme, scale).child(
            widgets::settings_single_row(theme, scale)
                .child(
                    widgets::settings_secondary(&summary, theme, scale)
                        .debug_selector(|| format!("settings-calibration-summary:{summary}")),
                )
                .child(
                    widgets::settings_control(feature::REGEX, ButtonKind::Normal, theme, scale)
                        .debug_selector(|| "settings-open-search-calibration".into())
                        .pressable(
                            "settings-open-search-calibration",
                            true,
                            cx.listener(|this, _, window, cx| {
                                this.select_section(SettingsSection::SearchStrings, window, cx);
                            }),
                        ),
                ),
        )
    }

    pub(super) fn update_live(&self, cx: &mut Context<Self>, edit: impl FnOnce(&mut LiveSettings)) {
        self.settings.update(cx, |store, cx| {
            let mut live = store.live().clone();
            edit(&mut live);
            store.apply_live(live, cx);
        });
    }

    fn typed_font_size(&self, cx: &Context<Self>) -> Option<u8> {
        let text = self.size_input.read(cx).text();
        text.trim()
            .parse()
            .ok()
            .filter(|size| FONT_SIZE_RANGE.contains(size))
    }

    pub(super) fn submit_font_size(&mut self, cx: &mut Context<Self>) {
        match self.typed_font_size(cx) {
            Some(size) => self.set_font_size(size, cx),
            None => {
                self.size_error = true;
                cx.notify();
            }
        }
    }

    pub(super) fn leave_font_size(&mut self, cx: &mut Context<Self>) {
        let size = self
            .typed_font_size(cx)
            .unwrap_or(self.live(cx).ui.font_size);
        self.set_font_size(size, cx);
    }

    fn step_font_size(&mut self, delta: i8, cx: &mut Context<Self>) {
        let size = self
            .typed_font_size(cx)
            .unwrap_or(self.live(cx).ui.font_size)
            .saturating_add_signed(delta)
            .clamp(*FONT_SIZE_RANGE.start(), *FONT_SIZE_RANGE.end());
        self.set_font_size(size, cx);
    }

    fn set_font_size(&mut self, size: u8, cx: &mut Context<Self>) {
        let text = size.to_string();
        if self.size_input.read(cx).text() != text {
            self.size_input
                .update(cx, |input, cx| input.set_text(text, cx));
        }
        self.update_live(cx, |live| live.ui.font_size = size);
    }

    pub(super) fn toggle_datapack_auto_restart(&mut self, cx: &mut Context<Self>) {
        self.update_live(cx, |live| {
            live.app.datapack_auto_restart = !live.app.datapack_auto_restart
        });
    }

    fn step_guide_fade_seconds(&mut self, delta: i8, cx: &mut Context<Self>) {
        let seconds = self
            .live(cx)
            .guide
            .guide_fade_seconds
            .saturating_add_signed(delta)
            .clamp(
                *GUIDE_FADE_SECONDS_RANGE.start(),
                *GUIDE_FADE_SECONDS_RANGE.end(),
            );
        self.update_live(cx, |live| live.guide.guide_fade_seconds = seconds);
    }

    fn step_auto_close(&mut self, delta: i8, cx: &mut Context<Self>) {
        let auto_close_minutes = self
            .live(cx)
            .app
            .auto_close_minutes
            .saturating_add_signed(i16::from(delta))
            .clamp(
                *AUTO_CLOSE_MINUTES_RANGE.start(),
                *AUTO_CLOSE_MINUTES_RANGE.end(),
            );
        self.update_live(cx, |live| live.app.auto_close_minutes = auto_close_minutes);
    }

    pub(super) fn step_button(
        delta: i8,
        enabled: bool,
        selector: &'static str,
        step: fn(&mut Self, i8, &mut Context<Self>),
        scale: f32,
        cx: &Context<Self>,
    ) -> gpui::Stateful<Div> {
        let theme = cx.global::<Theme>();
        Self::bind_button(
            widgets::settings_stepper_button(delta > 0, enabled, theme, scale)
                .debug_selector(move || selector.into()),
            selector,
            enabled,
            ButtonPress::Action,
            cx,
            move |this, cx| step(this, delta, cx),
        )
    }

    pub(super) fn display_card(&self, window: &Window, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let selected = self.live(cx).ui.theme_preset;
        let choices = widgets::joined_group(widgets::Surface::Settings, theme, scale).children(
            ThemePreset::ALL.map(|preset| {
                Self::bind_button(
                    widgets::joined_cell(
                        display::preset_name(preset),
                        preset == selected,
                        true,
                        widgets::Surface::Settings,
                        theme,
                        scale,
                    )
                    .debug_selector(move || format!("settings-theme-{}", preset.token())),
                    preset.token(),
                    true,
                    ButtonPress::Action,
                    cx,
                    move |this, cx| this.update_live(cx, |live| live.ui.theme_preset = preset),
                )
            }),
        );
        let preset = widgets::settings_card_row(theme, scale).child(
            widgets::settings_single_row(theme, scale)
                .child(plain_setting_label(
                    display::THEME,
                    Some("설정 창과 오버레이의 색과 모서리 모양을 함께 바꿉니다."),
                ))
                .child(choices),
        );
        let font = widgets::settings_card_row(theme, scale)
            .gap(theme.px(theme::SETTINGS_GAP, scale))
            .child(
                widgets::settings_single_row(theme, scale)
                    .child(self.setting_label("글꼴", None, theme, scale))
                    .child(self.font_dropdown(window, scale, cx)),
            );
        let size = widgets::settings_card_row(theme, scale).child(
            widgets::settings_single_row(theme, scale)
                .child(
                    div()
                        .flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap(theme.px(8., scale))
                        .child(
                            plain_setting_label("글자 크기", Some("오버레이 전체에 적용"))
                                .flex_shrink_0(),
                        )
                        .when(!self.size_error, |row| {
                            row.child(
                                widgets::settings_secondary("오버레이 전체에 적용", theme, scale)
                                    .truncate(),
                            )
                        })
                        .when(self.size_error, |row| {
                            row.child(
                                widgets::settings_field_message(
                                    "settings-size-error",
                                    crate::session::NoticeLevel::Error,
                                    format!(
                                        "{}~{} 사이여야 합니다",
                                        FONT_SIZE_RANGE.start(),
                                        FONT_SIZE_RANGE.end()
                                    ),
                                    theme,
                                    scale,
                                )
                                .debug_selector(|| "settings-size-error".into()),
                            )
                        }),
                )
                .child(self.font_size_control(scale, cx)),
        );
        let opacity = widgets::settings_card_row(theme, scale)
            .py_0()
            .child(
                widgets::settings_single_row(theme, scale)
                    .min_h(theme.px(36., scale))
                    .child(self.setting_label(display::OPACITY, None, theme, scale))
                    .child(self.shared_opacity(scale, cx)),
            )
            .child(
                widgets::settings_secondary(
                    "60% 아래에서는 밝은 화면에서 글자가 흐릴 수 있습니다",
                    theme,
                    scale,
                )
                .debug_selector(|| "settings-opacity-hint".into()),
            );
        let rows = [
            (FinderLive::Theme, preset),
            (FinderLive::Font, font),
            (FinderLive::Size, size),
            (FinderLive::Opacity, opacity),
        ]
        .map(|(field, row)| self.live_row(field, row));
        let controls = widgets::settings_card()
            .px(theme.px(14., scale))
            .py(theme.px(8., scale))
            .children(rows);
        super::preview::display_card(controls, window, theme, scale)
            .debug_selector(|| "settings-display-card".into())
    }

    pub(super) fn general_section(&self, window: &Window, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let minutes = self.live(cx).app.auto_close_minutes;
        let auto_close = widgets::settings_card_row(theme, scale).child(
            widgets::settings_single_row(theme, scale)
                .child(self.setting_label("게임 종료 후 자동 종료", None, theme, scale))
                .child(widgets::number_stepper(
                    Self::step_button(
                        -5,
                        minutes > *AUTO_CLOSE_MINUTES_RANGE.start(),
                        "settings-auto-close-minus",
                        Self::step_auto_close,
                        scale,
                        cx,
                    ),
                    widgets::settings_stepper_value(theme, scale).child(if minutes == 0 {
                        status::OFF.into()
                    } else {
                        format!("{minutes}분")
                    }),
                    Self::step_button(
                        5,
                        minutes < *AUTO_CLOSE_MINUTES_RANGE.end(),
                        "settings-auto-close-plus",
                        Self::step_auto_close,
                        scale,
                        cx,
                    ),
                    theme,
                    scale,
                )),
        );
        let auto_close = self.live_row(FinderLive::AutoClose, auto_close);
        let [league, controller_mode] = self.price_rows(window, scale, cx);
        let windows = self.window_settings_link(scale, cx);
        let [features, hotkeys] = self.home_cards(window, scale, cx);
        widgets::settings_groups(
            [
                self.display_card(window, scale, cx),
                features,
                div()
                    .flex()
                    .flex_col()
                    .flex_shrink_0()
                    .gap(theme.px(6., scale))
                    .child(hotkeys)
                    .child(self.live_row(FinderLive::Hold, self.hold_view_card(scale, cx))),
                widgets::settings_card_section(
                    "게임",
                    [auto_close, league, controller_mode, windows],
                    theme,
                    scale,
                ),
            ],
            theme,
            scale,
        )
    }

    fn font_size_control(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let button = |selector: &'static str, index: usize, delta: i8, limit: u8| {
            let enabled = self.live(cx).ui.font_size != limit
                || self.typed_font_size(cx).is_some_and(|size| size != limit);
            let painted = self.size_steps[index].clone();
            let anchor = painted.clone();
            widgets::settings_stepper_button(delta > 0, enabled, theme, scale)
                .relative()
                .child(
                    canvas(move |bounds, _, _| painted.set(bounds), |_, _, _, _| {})
                        .absolute()
                        .size_full(),
                )
                .debug_selector(move || selector.into())
                .capture_any_mouse_down(|_, window, _| window.prevent_default())
                .pressable(
                    selector,
                    enabled,
                    cx.listener(move |this, click: &ClickEvent, _, cx| {
                        let before = this.live(cx).ui.font_size;
                        this.step_font_size(delta, cx);
                        this.size_anchor = (this.live(cx).ui.font_size != before)
                            .then(|| SizeAnchor::new(anchor.clone(), click.position()));
                    }),
                )
        };

        widgets::number_stepper(
            button("settings-size-minus", 0, -1, *FONT_SIZE_RANGE.start()),
            widgets::settings_stepper_value(theme, scale)
                .debug_selector(|| "settings-size-input".into())
                .child(self.size_input.read(cx).validated(
                    div().flex().size_full().child(self.size_input.clone()),
                    self.size_error,
                    theme,
                    scale,
                )),
            button("settings-size-plus", 1, 1, *FONT_SIZE_RANGE.end()),
            theme,
            scale,
        )
    }

    pub(super) fn open_map_runs_shortcut(
        &self,
        id: &'static str,
        scale: f32,
        cx: &Context<Self>,
    ) -> gpui::Stateful<Div> {
        self.shortcut(
            action::OPEN_MAP_RUNS_FOLDER,
            id,
            |this, cx| {
                let home = this.game_home(cx)?;
                Ok(move || reveal_file_or_folder(&home.join("map-runs.csv"), &home))
            },
            scale,
            cx,
        )
    }

    pub(super) fn advanced_section(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let settings_folder = widgets::settings_card_row(theme, scale).child(self.shortcut(
            action::OPEN_SETTINGS_FOLDER,
            "settings-open-folder",
            |this, cx| {
                let dir = this
                    .settings
                    .read(cx)
                    .path
                    .parent()
                    .filter(|path| !path.as_os_str().is_empty())
                    .ok_or("설정 폴더를 찾을 수 없습니다")?
                    .to_path_buf();
                Ok(move || open_folder(&dir))
            },
            scale,
            cx,
        ));
        let campaign = widgets::settings_card_row(theme, scale).child(with_help(
            self.shortcut(
                "캠페인 기록 폴더 열기",
                "settings-open-campaign-runs",
                |this, cx| {
                    let home = this.game_home(cx)?;
                    let game = this.session.read(cx).session.game();
                    Ok(move || {
                        reveal_file_or_folder(
                            &home.join(exile_core::timer::runs_filename(game)),
                            &home,
                        )
                    })
                },
                scale,
                cx,
            ),
            "캠페인 완료 시간 CSV를 확인하거나 백업하세요. 완료 기록이 없으면 파일이 없을 수 있습니다.",
        ));
        let map_runs = widgets::settings_card_row(theme, scale).child(with_help(
            self.open_map_runs_shortcut("settings-open-advanced-map-runs", scale, cx),
            "맵 완료 기록 CSV를 확인하거나 백업하세요. 완료 기록이 없으면 파일이 없을 수 있습니다.",
        ));
        let copy_label = "진단 정보 복사";
        let copied = self.diagnostics_feedback.copied();
        let feedback = widgets::stable_label(
            copied,
            div()
                .text_color(theme.colors.positive_text)
                .child(status::COPIED),
            copy_label,
        );
        let diagnostics = widgets::settings_card_row(theme, scale).child(
            div()
                .flex()
                .items_center()
                .gap(theme.px(8., scale))
                .min_w_0()
                .child(
                    div()
                        .when(copied, |done| {
                            done.debug_selector(|| "settings-copy-diagnostics-done".into())
                        })
                        .child(Self::bind_button(
                            widgets::settings_control_content(
                                feedback,
                                ButtonKind::Normal,
                                theme,
                                scale,
                            )
                            .debug_selector(|| "settings-copy-diagnostics".into()),
                            "settings-copy-diagnostics",
                            true,
                            ButtonPress::Action,
                            cx,
                            Self::copy_diagnostics,
                        )),
                )
                .when(self.diagnostics_feedback.failed(), |row| {
                    row.child(
                        widgets::settings_field_message(
                            "settings-copy-diagnostics-error",
                            crate::session::NoticeLevel::Error,
                            COPY_ERROR,
                            theme,
                            scale,
                        )
                        .justify_start()
                        .debug_selector(|| "settings-copy-diagnostics-error".into()),
                    )
                }),
        );
        let guide = widgets::settings_card_section(
            "가이드 파일",
            [
                self.guide_folder_row(scale, cx),
                widgets::settings_card_row(theme, scale).child(self.shortcut(
                    "폴더 열기",
                    "settings-open-guide-folder",
                    |this, cx| {
                        let configured = &this.edits.pending.pending().paths.guide_dir;
                        let dir = if configured.is_empty() {
                            this.game_home(cx)?.join("guide")
                        } else {
                            PathBuf::from(configured)
                        };
                        Ok(move || open_folder(&dir))
                    },
                    scale,
                    cx,
                )),
                self.guide_transfer_row(scale, cx),
            ],
            theme,
            scale,
        );
        let others = [
            widgets::settings_card_section("기록", [campaign, map_runs], theme, scale),
            widgets::settings_card_section(
                "입력 간격",
                self.timing_fields(scale, cx),
                theme,
                scale,
            ),
            widgets::settings_card_section(
                "화면 감지",
                self.screen_fields(scale, cx)
                    .into_iter()
                    .chain([self.calibration_summary(scale, cx)]),
                theme,
                scale,
            ),
            widgets::settings_key_section(
                feature::DEBUG,
                self.debug_flags(scale, cx).map(Into::into).chain([
                    self.key_row(SettingKey::ToggleDebug, scale, cx),
                    diagnostics.into(),
                ]),
                theme,
                scale,
            ),
        ];
        let [pack, client] = self.client_groups(scale, cx);
        widgets::settings_groups(
            [pack, guide, client]
                .into_iter()
                .chain(others)
                .chain([settings_folder]),
            theme,
            scale,
        )
    }

    pub(super) fn guide_section(&self, scale: f32, cx: &Context<Self>) -> Div {
        use widgets::Disable;
        let theme = cx.global::<Theme>();
        let enabled = self.feature_on(Feature::Guide);
        let selected = self.section.guide_tab;
        let tabs = [
            (
                GuideTab::Character,
                crate::copy::feature::SLOT,
                "settings-guide-tab-character",
            ),
            (
                GuideTab::General,
                "가이드 설정",
                "settings-guide-tab-general",
            ),
        ];
        div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap(theme.px(theme::SETTINGS_GROUP_GAP, scale))
            .child(
                div()
                    .flex()
                    .gap(theme.px(theme::SETTINGS_GAP, scale))
                    .border_b(theme::border_width(scale))
                    .border_color(theme.colors.line)
                    .children(tabs.into_iter().map(|(tab, label, id)| {
                        widgets::settings_tab(label, selected == tab, true, theme, scale)
                            .debug_selector(move || id.into())
                            .pressable(
                                id,
                                true,
                                cx.listener(move |this, _, window, cx| {
                                    if this.section.guide_tab == tab {
                                        return;
                                    }
                                    this.close_floating(window, cx);
                                    this.conditions_hold.clear();
                                    this.section.guide_tab = tab;
                                    this.content_scroll
                                        .set_offset(gpui::point(gpui::px(0.), gpui::px(0.)));
                                    cx.notify();
                                }),
                            )
                            .disabled(!enabled && tab == GuideTab::General)
                    })),
            )
            .when(selected == GuideTab::General, |content| {
                content.child(self.guide_general(scale, cx).disabled(!enabled))
            })
            .when(selected != GuideTab::General, |content| {
                content.child(self.character.clone())
            })
    }

    fn guide_general(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let seconds = self.live(cx).guide.guide_fade_seconds;
        let fade_label = if seconds == 0 {
            status::OFF.to_owned()
        } else {
            format!("{seconds}초")
        };
        let ready = !self.feature_is_off(SettingsSection::Guide) && !self.is_applying(cx);
        let toggle_row = |field, label, checked, id: &'static str, edit: fn(&mut LiveSettings)| {
            let switch = Self::bind_button(
                widgets::settings_toggle(checked, theme, scale).debug_selector(move || id.into()),
                id,
                ready,
                ButtonPress::Action,
                cx,
                move |this, cx| this.update_live(cx, edit),
            );
            let row = widgets::settings_card_row(theme, scale).child(
                widgets::settings_single_row(theme, scale)
                    .child(label)
                    .child(self.option_switch(switch, label, checked, ready, scale, cx)),
            );
            self.live_row(field, row)
        };
        let step = |delta, enabled, id| {
            Self::step_button(delta, enabled, id, Self::step_guide_fade_seconds, scale, cx)
        };
        let fade = widgets::settings_card_row(theme, scale).child(
            widgets::settings_single_row(theme, scale)
                .child(self.setting_label(
                    "자동 숨김",
                    Some("0초로 설정하면 자동으로 숨기지 않습니다."),
                    theme,
                    scale,
                ))
                .child(widgets::number_stepper(
                    step(-1, seconds > 0, "settings-guide-fade-minus"),
                    widgets::settings_stepper_value(theme, scale)
                        .w(theme.px(78., scale))
                        .child(fade_label.clone())
                        .debug_selector(move || format!("settings-guide-fade-value:{fade_label}")),
                    step(
                        1,
                        seconds < *GUIDE_FADE_SECONDS_RANGE.end(),
                        "settings-guide-fade-plus",
                    ),
                    theme,
                    scale,
                )),
        );
        let display_rows = [
            self.live_row(FinderLive::GuideFade, fade),
            toggle_row(
                FinderLive::CampaignTimer,
                "캠페인 타이머",
                self.live(cx).guide.campaign_timer,
                "settings-campaign-timer",
                |live| live.guide.campaign_timer = !live.guide.campaign_timer,
            ),
            toggle_row(
                FinderLive::XpPenalty,
                "경험치 패널티",
                self.live(cx).guide.guide_xp_penalty,
                "settings-guide-xp-penalty",
                |live| live.guide.guide_xp_penalty = !live.guide.guide_xp_penalty,
            ),
            toggle_row(
                FinderLive::ZoneLayouts,
                feature::ZONE_LAYOUT,
                self.live(cx).guide.zone_layouts,
                "settings-zone-layouts",
                |live| live.guide.zone_layouts = !live.guide.zone_layouts,
            ),
        ]
        .into_iter()
        .chain(self.poe1.then(|| {
            toggle_row(
                FinderLive::LabLayout,
                "미궁 배치 오버레이",
                self.live(cx).guide.lab_layout,
                "settings-lab-layout",
                |live| live.guide.lab_layout = !live.guide.lab_layout,
            )
        }));
        let progress_rows = [self.guide_progress_row(scale, cx)].into_iter().chain(
            shown_in_game(self.game(), SettingKey::VendorAlert)
                .then(|| self.vendor_alert_rows(scale, cx))
                .into_iter()
                .flatten(),
        );
        widgets::settings_groups(
            [
                widgets::settings_key_section(
                    "단축키",
                    self.guide_hotkey_rows(scale, cx),
                    theme,
                    scale,
                ),
                widgets::settings_card_section("표시", display_rows, theme, scale),
                widgets::settings_card_section(
                    "그림 크기",
                    self.picture_size_rows(scale, cx),
                    theme,
                    scale,
                )
                .debug_selector(|| "settings-picture-card".into()),
                widgets::settings_card_section("진행", progress_rows, theme, scale),
            ],
            theme,
            scale,
        )
    }
}
