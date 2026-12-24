use crate::ui::settings_window::{ButtonPress, InputPress};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use exile_core::guide::{
    sources::SourceDirs,
    transfer::{ExportError, ImportError, export_text, import_text},
};
use exile_core::state::store::utc_civil;

use exile_core::settings::{
    AUTO_CLOSE_MINUTES_RANGE, DisplaySettings, FONT_SIZE_RANGE, GUIDE_FADE_SECONDS_RANGE,
    LiveSettings, OVERLAY_OPACITY_RANGE, OverlayFontSizes, OverlayKind, OverlayOpacities,
    SettingKey,
};
use exile_platform::instance::{open_folder, open_url, reveal_file_or_folder};
use gpui::{
    ClickEvent, Context, Div, Focusable as _, ScrollStrategy, SharedString, Window, canvas, div,
    prelude::*, uniform_list,
};

use super::{GuideTab, SettingsSection, SettingsWindow, SizeAnchor, issue};
use crate::copy::{ITEM_MENU_SCOPE_HELP, action, feature, overlay_name, status};
use crate::startup_messages::{LogDetail as _, NoPath, report_error};
use crate::ui::{
    keep_all::keep_all,
    text_input::{COPY_ERROR, TextInput, TextInputClipboard},
    theme::{self, Theme},
    widgets::{self, ButtonKind, TRACK_WIDTH, is_left_click, uniform_list_scrollbar},
};
use crate::watch::diagnostics_text;

const SAMPLE: &str = "가나다 Abc";
const GUIDE_EXPORT: &str = "클립보드로 내보내기";
const GUIDE_IMPORT: &str = "클립보드에서 가져오기";
const GUIDE_EXPORTED: &str = "가이드를 클립보드에 복사했습니다";
const GUIDE_TRANSFER_HELP: &str = "지금 쓰는 가이드 전체를 복사하거나, 복사한 가이드를 검사해 저장합니다. 덮어쓴 파일은 backup 폴더에 남습니다.";

fn font_family_installed(name: &str) -> bool {
    exile_platform::fonts::family_installed(name)
}

/// 전체 값 하나와 오버레이별 값을 함께 두는 설정.
struct OverlayOverrides {
    kinds: &'static [OverlayKind],
    follow: &'static str,
    global: fn(&DisplaySettings) -> u8,
    get: fn(&DisplaySettings, OverlayKind) -> Option<u8>,
    set: fn(&mut DisplaySettings, OverlayKind, Option<u8>),
    format: fn(u8) -> String,
    control: fn(OverlayKind, u8, f32, &Context<SettingsWindow>) -> Div,
}

static OPACITY_OVERRIDES: OverlayOverrides = OverlayOverrides {
    kinds: OverlayOpacities::KINDS,
    follow: "settings-opacity-follow",
    global: |ui| ui.overlay_opacity,
    get: |ui, kind| ui.overlay_opacities.get(kind),
    set: |ui, kind, value| ui.overlay_opacities.set(kind, value),
    format: |value| format!("{value}%"),
    control: |kind, value, scale, cx| SettingsWindow::opacity_slider(Some(kind), value, scale, cx),
};

static FONT_SIZE_OVERRIDES: OverlayOverrides = OverlayOverrides {
    kinds: OverlayFontSizes::KINDS,
    follow: "settings-font-size-follow",
    global: |ui| ui.font_size,
    get: |ui, kind| ui.overlay_font_sizes.get(kind),
    set: |ui, kind, value| ui.overlay_font_sizes.set(kind, value),
    format: |value| value.to_string(),
    control: SettingsWindow::overlay_font_size_stepper,
};

impl SettingsWindow {
    pub(super) fn shortcut<Open>(
        &self,
        label: &'static str,
        id: &'static str,
        prepare: impl Fn(&Self, &Context<Self>) -> Result<Open, String> + 'static,
        scale: f32,
        cx: &Context<Self>,
    ) -> impl IntoElement
    where
        Open: FnOnce() -> Result<(), String> + Send + 'static,
    {
        Self::bind_button(
            widgets::settings_control(label, ButtonKind::Normal, cx.global::<Theme>(), scale)
                .self_start()
                .id(id)
                .debug_selector(move || id.into()),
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
        let button = |label: &'static str, id: &'static str, import: bool| {
            Self::bind_button(
                widgets::settings_control(label, ButtonKind::Normal, theme, scale)
                    .id(id)
                    .debug_selector(move || id.into()),
                true,
                ButtonPress::Action,
                cx,
                move |this, cx| this.transfer_guide(import, cx),
            )
        };
        widgets::settings_card_row(theme, scale)
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap(theme.px(theme::SETTINGS_GAP, scale))
                    .child(button(GUIDE_EXPORT, "settings-guide-export", false))
                    .child(button(GUIDE_IMPORT, "settings-guide-import", true)),
            )
            .child(widgets::settings_secondary(theme, scale).child(keep_all(GUIDE_TRANSFER_HELP)))
            .when_some(self.guide_transfer_done.clone(), |row, done| {
                row.child(
                    div()
                        .text_color(theme::MUTED_TEXT)
                        .debug_selector(|| "settings-guide-transfer-done".into())
                        .child(done),
                )
            })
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
        let guide_dir = self
            .settings
            .read(cx)
            .running_guide_dir()
            .map(Path::to_path_buf);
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
                        ExportError::NoGuide | ExportError::InvalidFile(_) => {
                            format!("{label} 실패: {reason}")
                        }
                    });
                };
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
                        ImportError::Diagnostics(diagnostics) => diagnostics_text(&diagnostics),
                        other @ (ImportError::NoGuide
                        | ImportError::DuplicateAct(_)
                        | ImportError::FileConflict(_)
                        | ImportError::Separators) => other.to_string(),
                    })
            };
            let result = match clipboard {
                Some(read) => match read.await {
                    Some(text) => background.spawn(async move { run(Some(text)) }).await,
                    None => Err(ImportError::NoGuide.to_string()),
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

    pub(super) fn search_controls(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let (site, label) = if self.poe1 {
            ("https://poe.re", "poe.re 열기")
        } else {
            ("https://poe2.re", "poe2.re 열기")
        };
        div()
            .flex()
            .items_center()
            .flex_shrink_0()
            .gap(theme.px(theme::SETTINGS_GAP, scale))
            .child(self.key_row(SettingKey::Universal, scale, cx).flex_1())
            .child(div().child(self.shortcut(
                label,
                "settings-open-poe-re",
                move |_, _| Ok(move || open_url(site)),
                scale,
                cx,
            )))
    }

    fn calibration_summary(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        use exile_core::rune_ninja::{RUNESHAPING_CONTROLLER_ID, RUNESHAPING_ID};
        let lists = self
            .search
            .calibration
            .iter()
            .filter(|(id, _)| !matches!(id.as_str(), RUNESHAPING_ID | RUNESHAPING_CONTROLLER_ID))
            .map(|(_, value)| value);
        let total = lists.clone().count();
        let ready = lists
            .filter(|(need, _)| *need == crate::omni::CalibrationNeed::Ready)
            .count();
        let summary = if !self.search.calibration_loaded {
            "검색 목록에서 확인".into()
        } else if total == 0 {
            "보정 대상 없음".into()
        } else {
            format!("보정 완료 {ready}/{total}")
        };
        widgets::settings_card_row(theme, scale).child(
            widgets::settings_single_row(theme, scale)
                .child(
                    widgets::settings_secondary(theme, scale)
                        .debug_selector(|| format!("settings-calibration-summary:{summary}"))
                        .child(summary),
                )
                .child(
                    widgets::settings_control(
                        feature::SEARCH_LISTS,
                        ButtonKind::Normal,
                        theme,
                        scale,
                    )
                    .id("settings-open-search-calibration")
                    .debug_selector(|| "settings-open-search-calibration".into())
                    .capture_any_mouse_down(cx.listener(Self::block_composing_press))
                    .on_click(cx.listener(|this, click, window, cx| {
                        if (is_left_click(click) || matches!(click, ClickEvent::Keyboard(_)))
                            && !this.any_composing(cx)
                        {
                            this.select_section(SettingsSection::SearchStrings, window, cx);
                        }
                    })),
                ),
        )
    }

    pub(super) fn update_font_filter(&mut self, input: &TextInput) -> bool {
        if input.is_composing() || input.text() == self.font_query {
            return false;
        }
        input.text().clone_into(&mut self.font_query);
        let query = self.font_query.to_lowercase();
        self.filtered_fonts.clear();
        self.filtered_fonts.extend(
            self.font_search_keys
                .iter()
                .enumerate()
                .filter_map(|(index, name)| name.contains(query.as_str()).then_some(index)),
        );
        if !self.filtered_fonts.is_empty() {
            self.font_list.scroll_to_item(0, ScrollStrategy::Top);
        }
        true
    }

    fn scroll_to_current_font(&mut self, cx: &Context<Self>) {
        let family = &self.live(cx).ui.font_family;
        if let Some(index) = self
            .filtered_fonts
            .iter()
            .position(|&index| self.fonts[index].eq_ignore_ascii_case(family))
        {
            self.font_list
                .scroll_to_item(index, ScrollStrategy::Nearest);
        }
    }

    fn update_live(&self, cx: &mut Context<Self>, edit: impl FnOnce(&mut LiveSettings)) {
        self.settings.update(cx, |store, cx| {
            let mut live = store.live().clone();
            edit(&mut live);
            store.apply_live(live, cx);
        });
    }

    pub(super) fn apply_typed(&mut self, cx: &mut Context<Self>) {
        if self.any_composing(cx) {
            return;
        }
        let name = self.input.read(cx).text().trim().to_owned();
        self.apply_font(&name, cx);
    }

    fn apply_font(&mut self, name: &str, cx: &mut Context<Self>) {
        let family = match self
            .fonts
            .iter()
            .find(|font| font.eq_ignore_ascii_case(name))
        {
            Some(listed) => listed.to_string(),
            None if font_family_installed(name) => name.to_owned(),
            None => {
                self.font_error = true;
                cx.notify();
                return;
            }
        };
        self.font_error = false;
        self.update_live(cx, |live| live.ui.font_family = family);
        cx.notify();
    }

    pub(super) fn close_font_dropdown(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.font_open = false;
        self.pending_input_focus = None;
        window.focus(&self.focus_handle, cx);
        cx.notify();
    }

    fn pick_font(&mut self, name: SharedString, window: &mut Window, cx: &mut Context<Self>) {
        self.close_font_dropdown(window, cx);
        str::clone_into(&name, &mut self.font_query);
        self.input
            .update(cx, |input, cx| input.set_text(name.to_string(), cx));
        self.apply_font(&name, cx);
    }

    fn typed_font_size(&self, cx: &Context<Self>) -> Option<u8> {
        let text = self.size_input.read(cx).text();
        text.trim()
            .parse()
            .ok()
            .filter(|size| FONT_SIZE_RANGE.contains(size))
    }

    pub(super) fn submit_font_size(&mut self, cx: &mut Context<Self>) {
        if self.any_composing(cx) {
            return;
        }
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

    fn toggle_campaign_timer(&mut self, cx: &mut Context<Self>) {
        self.update_live(cx, |live| {
            live.guide.campaign_timer = !live.guide.campaign_timer
        });
    }

    fn toggle_guide_xp_penalty(&mut self, cx: &mut Context<Self>) {
        self.update_live(cx, |live| {
            live.guide.guide_xp_penalty = !live.guide.guide_xp_penalty
        });
    }

    pub(super) fn toggle_datapack_auto_restart(&mut self, cx: &mut Context<Self>) {
        self.update_live(cx, |live| {
            live.app.datapack_auto_restart = !live.app.datapack_auto_restart
        });
    }

    fn toggle_zone_layouts(&mut self, cx: &mut Context<Self>) {
        self.update_live(cx, |live| {
            live.guide.zone_layouts = !live.guide.zone_layouts
        });
    }

    fn toggle_lab_layout(&mut self, cx: &mut Context<Self>) {
        self.update_live(cx, |live| live.guide.lab_layout = !live.guide.lab_layout);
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
                .debug_selector(move || selector.into())
                .id(selector),
            enabled,
            ButtonPress::Left,
            cx,
            move |this, cx| step(this, delta, cx),
        )
    }

    fn font_dropdown(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let gap = theme.px(theme::SETTINGS_GAP, scale);
        let row_height = theme.px(32., scale);
        let fonts = if self.filtered_fonts.is_empty() {
            widgets::empty_state("일치 없음", theme, scale)
                .p(gap)
                .text_left()
                .text_color(theme::SETTINGS_LABEL)
                .text_size(theme.px(theme::TEXT_MD, scale))
                .line_height(theme.px(16., scale))
                .debug_selector(|| "settings-font-empty".into())
                .into_any_element()
        } else {
            uniform_list(
                "settings-fonts",
                self.filtered_fonts.len(),
                cx.processor(move |this, range: std::ops::Range<usize>, window, cx| {
                    let scale = window.scale_factor();
                    let theme = cx.global::<Theme>();
                    this.filtered_fonts[range]
                        .iter()
                        .map(|&index| {
                            let name = &this.fonts[index];
                            let selected = name.eq_ignore_ascii_case(&this.live(cx).ui.font_family);
                            let picked = name.clone();
                            let selector = format!("settings-font-row:{name}");
                            widgets::settings_control_hover(
                                widgets::settings_choice(selected, theme, scale),
                                selected,
                            )
                            .w_full()
                            .h(row_height)
                            .gap(theme.px(10., scale))
                            .debug_selector(move || selector)
                            .child(div().flex_1().min_w_0().truncate().child(name.clone()))
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .font_family(name.clone())
                                    .text_color(theme::SETTINGS_LABEL)
                                    .child(SAMPLE),
                            )
                            .id(name.clone())
                            .capture_any_mouse_down(cx.listener(Self::block_composing_press))
                            .on_click(cx.listener(
                                move |this, click, window, cx| {
                                    if is_left_click(click) && !this.any_composing(cx) {
                                        this.pick_font(picked.clone(), window, cx);
                                    }
                                },
                            ))
                        })
                        .collect()
                }),
            )
            .debug_selector(|| "settings-font-list".into())
            .track_scroll(&self.font_list)
            .flex_1()
            .min_h_0()
            .into_any_element()
        };
        let composing = self.any_composing(cx);
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(gap)
            .p(gap)
            .bg(theme::SETTINGS_INSET)
            .rounded(theme.px(theme::SETTINGS_RADIUS, scale))
            .border(theme::px(theme::BORDER_WIDTH, scale))
            .border_color(theme::SETTINGS_INSET_BORDER)
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(gap)
                    .child(
                        widgets::input_with_placeholder(self.input.clone(), None, theme, scale)
                            .debug_selector(|| "settings-font-input".into())
                            .capture_any_mouse_down(Self::input_press(
                                &self.input,
                                InputPress::Any,
                                cx,
                            )),
                    )
                    .child(Self::bind_button(
                        widgets::settings_control(
                            action::APPLY,
                            if composing {
                                ButtonKind::Disabled
                            } else {
                                ButtonKind::Normal
                            },
                            theme,
                            scale,
                        )
                        .debug_selector(|| "settings-font-apply".into())
                        .id("settings-font-apply"),
                        !composing,
                        ButtonPress::Left,
                        cx,
                        Self::apply_typed,
                    )),
            )
            .when(self.font_error, |section| {
                section.child(
                    widgets::settings_notice(crate::session::NoticeLevel::Error, theme, scale)
                        .debug_selector(|| "settings-font-error".into())
                        .child(div().flex_1().min_w_0().child("미설치 글꼴")),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_shrink_0()
                    .h(row_height * 5.)
                    .relative()
                    .pr(theme::px(TRACK_WIDTH, scale))
                    .id("settings-font-viewport")
                    .on_scroll(|_, _, cx| cx.stop_propagation())
                    .child(fonts)
                    .when(!self.filtered_fonts.is_empty(), |list| {
                        list.child(uniform_list_scrollbar(
                            &self.font_list,
                            "settings-fonts",
                            scale,
                        ))
                    }),
            )
    }

    pub(super) fn general_section(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let font = widgets::settings_card_row(theme, scale)
            .gap(theme.px(theme::SETTINGS_GAP, scale))
            .child(
                widgets::settings_single_row(theme, scale)
                    .child(self.setting_label("글꼴", None, theme, scale))
                    .child(
                        widgets::select_box(
                            self.live(cx).ui.font_family.clone(),
                            self.font_open,
                            theme,
                            scale,
                        )
                        .id("settings-font-select")
                        .debug_selector(|| "settings-font-select".into())
                        .capture_any_mouse_down(cx.listener(Self::block_composing_press))
                        .on_click(cx.listener(
                            |this, click, window, cx| {
                                if !(matches!(click, ClickEvent::Keyboard(_))
                                    || is_left_click(click))
                                    || this.any_composing(cx)
                                {
                                    return;
                                }
                                if this.font_open {
                                    this.close_font_dropdown(window, cx);
                                } else {
                                    this.font_open = true;
                                    this.scroll_to_current_font(cx);
                                    let target = this.input.read(cx).focus_handle(cx);
                                    if !this.defer_input_focus(&target, window, cx) {
                                        window.focus(&target, cx);
                                    }
                                    cx.notify();
                                }
                            },
                        )),
                    ),
            )
            .when(self.font_open, |row| {
                row.child(self.font_dropdown(scale, cx))
            });
        let size = widgets::settings_card_row(theme, scale)
            .child(
                widgets::settings_single_row(theme, scale)
                    .flex_wrap()
                    .child(self.overridable_label(
                        self.setting_label("글자 크기", Some("오버레이 전체에 적용"), theme, scale),
                        self.size_overrides_open,
                        "settings-font-size-expand",
                        |this| &mut this.size_overrides_open,
                        scale,
                        cx,
                    ))
                    .child(self.font_size_control(scale, cx)),
            )
            .when(self.size_error, |row| {
                row.child(
                    issue(
                        format!(
                            "{}~{} 사이여야 합니다",
                            FONT_SIZE_RANGE.start(),
                            FONT_SIZE_RANGE.end()
                        )
                        .into(),
                        false,
                    )
                    .debug_selector(|| "settings-size-error".into()),
                )
            })
            .when(self.size_overrides_open, |row| {
                row.child(self.overlay_override_rows(&FONT_SIZE_OVERRIDES, scale, cx))
            });
        let opacity = widgets::settings_card_row(theme, scale)
            .child(
                widgets::settings_single_row(theme, scale)
                    .flex_wrap()
                    .child(self.overridable_label(
                        self.setting_label("오버레이 불투명도", None, theme, scale),
                        self.opacity_open,
                        "settings-overlay-opacity-expand",
                        |this| &mut this.opacity_open,
                        scale,
                        cx,
                    ))
                    .child(Self::opacity_slider(
                        None,
                        self.live(cx).ui.overlay_opacity,
                        scale,
                        cx,
                    )),
            )
            .when(self.opacity_open, |row| {
                row.child(self.overlay_override_rows(&OPACITY_OVERRIDES, scale, cx))
            });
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
        div()
            .flex()
            .flex_col()
            .gap(theme.px(theme::SETTINGS_GROUP_GAP, scale))
            .child(
                widgets::settings_card_rows([font, size, opacity, auto_close], theme, scale)
                    .debug_selector(|| "settings-display-card".into()),
            )
            .child(self.common_hotkeys(scale, cx))
            .child(self.hold_view_card(scale, cx))
            .child(widgets::settings_card_rows(
                [
                    widgets::settings_card_row(theme, scale).child(self.shortcut(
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
                    )),
                ],
                theme,
                scale,
            ))
    }

    fn opacity_slider(kind: Option<OverlayKind>, value: u8, scale: f32, cx: &Context<Self>) -> Div {
        widgets::percent_slider(
            kind.map_or("overlay-opacity", OverlayKind::name),
            value.into(),
            (*OVERLAY_OPACITY_RANGE.start()).into(),
            5,
            cx.global::<Theme>(),
            scale,
            cx.listener(move |this, value: &u32, _, cx| {
                if !this.any_composing(cx) {
                    this.update_live(cx, |live| match kind {
                        Some(kind) => live.ui.overlay_opacities.set(kind, Some(*value as u8)),
                        None => live.ui.overlay_opacity = *value as u8,
                    });
                }
            }),
        )
        .capture_any_mouse_down(cx.listener(Self::block_composing_press))
    }

    fn overlay_font_size_stepper(
        kind: OverlayKind,
        value: u8,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        let button = |name: &'static str, delta: i8, limit: u8| {
            Self::bind_button(
                widgets::settings_stepper_button(delta > 0, value != limit, theme, scale)
                    .id((name, kind as usize))
                    .debug_selector(move || format!("{name}-{}", kind.name())),
                value != limit,
                ButtonPress::Left,
                cx,
                move |this, cx| {
                    this.update_live(cx, |live| {
                        let size = value.saturating_add_signed(delta);
                        live.ui.overlay_font_sizes.set(kind, Some(size));
                    });
                },
            )
        };
        widgets::number_stepper(
            button("settings-font-size-minus", -1, *FONT_SIZE_RANGE.start()),
            widgets::settings_stepper_value(theme, scale).child(value.to_string()),
            button("settings-font-size-plus", 1, *FONT_SIZE_RANGE.end()),
            theme,
            scale,
        )
    }

    /// 전체 값 옆에 오버레이별 목록을 여닫는 버튼을 둔 이름표.
    fn overridable_label(
        &self,
        label: Div,
        open: bool,
        selector: &'static str,
        flag: fn(&mut Self) -> &mut bool,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let arrow = if open {
            theme::glyph::EXPANDED
        } else {
            theme::glyph::COLLAPSED
        };
        div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap(cx.global::<Theme>().px(theme::SETTINGS_GAP, scale))
            .child(label)
            .child(self.settings_button_kind(
                selector,
                format!("{arrow} 개별 설정"),
                ButtonKind::Quiet,
                scale,
                cx,
                move |this, cx| {
                    let open = flag(this);
                    *open = !*open;
                    cx.notify();
                },
            ))
    }

    fn overlay_override_rows(
        &self,
        spec: &'static OverlayOverrides,
        scale: f32,
        cx: &Context<Self>,
    ) -> Div {
        let theme = cx.global::<Theme>();
        let inherited = (spec.format)((spec.global)(&self.live(cx).ui));
        // 이름 길이와 개별 값 유무에 상관없이 각 열이 같은 폭에서 줄바꿈되게 한다.
        let label_width = theme.px(96., scale);
        let column = || {
            widgets::settings_single_row(theme, scale)
                .w(label_width * 2. + theme.px(theme::SETTINGS_GROUP_GAP, scale))
                .min_w_0()
                .min_h(theme.px(theme::SETTINGS_CONTROL_HEIGHT, scale))
                .flex_grow(1.)
                .justify_end()
        };
        let rows = spec.kinds.iter().map(|&kind| {
            let value = (spec.get)(&self.live(cx).ui, kind);
            let toggle = Self::bind_button(
                widgets::settings_control_hover(
                    widgets::settings_toggle(value.is_none(), theme, scale)
                        .gap(theme.px(theme::SETTINGS_GAP, scale))
                        .child(widgets::settings_secondary(theme, scale).child("전체 따름")),
                    false,
                )
                .id((spec.follow, kind as usize))
                .debug_selector(move || format!("{}-{}", spec.follow, kind.name())),
                true,
                ButtonPress::Left,
                cx,
                move |this, cx| {
                    this.update_live(cx, |live| {
                        let next = value.is_none().then_some((spec.global)(&live.ui));
                        (spec.set)(&mut live.ui, kind, next);
                    });
                },
            );
            let control = match value {
                Some(value) => (spec.control)(kind, value, scale, cx),
                None => div()
                    .text_color(theme::SETTINGS_LABEL)
                    .child(inherited.clone()),
            };
            widgets::settings_card_row(theme, scale).child(
                widgets::settings_single_row(theme, scale)
                    .flex_wrap()
                    .gap_y(theme.px(theme::SETTINGS_GAP, scale))
                    .child(
                        column()
                            .flex_wrap()
                            .child(
                                self.setting_label(
                                    overlay_name(kind),
                                    matches!(kind, OverlayKind::ItemMenu)
                                        .then_some(ITEM_MENU_SCOPE_HELP),
                                    theme,
                                    scale,
                                )
                                .w(label_width)
                                .flex_grow(1.),
                            )
                            .child(toggle),
                    )
                    .child(column().child(control)),
            )
        });
        widgets::settings_card_rows(rows, theme, scale)
            .pl(theme.px(theme::SETTINGS_GROUP_GAP, scale))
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
                .id(selector)
                .debug_selector(move || selector.into())
                .capture_any_mouse_down(cx.listener(|this, _, window, cx| {
                    window.prevent_default();
                    if this.any_composing(cx) {
                        cx.stop_propagation();
                    }
                }))
                .when(enabled, |button| {
                    button.on_click(cx.listener(move |this, click: &ClickEvent, _, cx| {
                        if is_left_click(click) && !this.any_composing(cx) {
                            let before = this.live(cx).ui.font_size;
                            this.step_font_size(delta, cx);
                            this.size_anchor = (this.live(cx).ui.font_size != before)
                                .then(|| SizeAnchor::new(anchor.clone(), click.position()));
                        }
                    }))
                })
        };

        widgets::number_stepper(
            button("settings-size-minus", 0, -1, *FONT_SIZE_RANGE.start()),
            widgets::settings_stepper_value(theme, scale)
                .debug_selector(|| "settings-size-input".into())
                .capture_any_mouse_down(Self::input_press(&self.size_input, InputPress::Left, cx))
                .child(self.size_input.clone()),
            button("settings-size-plus", 1, 1, *FONT_SIZE_RANGE.end()),
            theme,
            scale,
        )
    }

    pub(super) fn advanced_section(&self, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        const CAMPAIGN_HELP: &str = "완료한 캠페인 시간 기록(CSV)을 확인하거나 백업합니다. 완료 기록이 없으면 파일이 아직 없을 수 있습니다.";
        let campaign = widgets::settings_card_row(theme, scale)
            .gap(theme.px(4., scale))
            .child(self.shortcut(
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
            ))
            .child(widgets::settings_secondary(theme, scale).child(keep_all(CAMPAIGN_HELP)));
        let diagnostics = widgets::settings_card_row(theme, scale)
            .child(Self::bind_button(
                widgets::settings_control("진단 정보 복사", ButtonKind::Normal, theme, scale)
                    .self_start()
                    .id("settings-copy-diagnostics")
                    .debug_selector(|| "settings-copy-diagnostics".into()),
                true,
                ButtonPress::Left,
                cx,
                Self::copy_diagnostics,
            ))
            .when(self.diagnostics_feedback.copied(), |section| {
                section.child(
                    div()
                        .text_color(theme::MUTED_TEXT)
                        .debug_selector(|| "settings-copy-diagnostics-done".into())
                        .child(status::COPIED),
                )
            })
            .when(self.diagnostics_feedback.failed(), |section| {
                section.child(
                    widgets::settings_notice(crate::session::NoticeLevel::Error, theme, scale)
                        .debug_selector(|| "settings-copy-diagnostics-error".into())
                        .child(div().flex_1().min_w_0().child(COPY_ERROR)),
                )
            });
        let gap = theme.px(theme::SETTINGS_GROUP_GAP, scale);
        div()
            .flex()
            .flex_col()
            .gap(gap)
            .children(self.client_groups(scale, cx))
            .child(widgets::settings_card_rows(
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
            ))
            .child(widgets::settings_card_rows([campaign], theme, scale))
            .child(widgets::settings_card_rows(
                self.timing_fields(scale, cx),
                theme,
                scale,
            ))
            .child(
                div()
                    .flex()
                    .items_stretch()
                    .gap(gap)
                    .child(
                        widgets::settings_card_rows(
                            self.screen_fields(scale, cx)
                                .into_iter()
                                .chain([self.calibration_summary(scale, cx)]),
                            theme,
                            scale,
                        )
                        .flex_1(),
                    )
                    .child(
                        widgets::settings_card_rows(
                            self.debug_flags(scale, cx).chain([
                                self.key_row(SettingKey::ToggleDebug, scale, cx),
                                diagnostics,
                            ]),
                            theme,
                            scale,
                        )
                        .flex_1(),
                    ),
            )
    }

    pub(crate) fn guide_enabled(&self) -> bool {
        self.edits.pending.pending().guide.enabled
    }

    pub(super) fn guide_section(&self, wide: bool, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let enabled = self.guide_enabled();
        let selected = self.section.guide_tab;
        let tabs = [
            (
                GuideTab::General,
                "가이드 설정",
                "settings-guide-tab-general",
            ),
            (
                GuideTab::Character,
                "캐릭터 / PoB",
                "settings-guide-tab-character",
            ),
        ];
        div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap(theme.px(theme::SETTINGS_GROUP_GAP, scale))
            .child(self.module_switch(SettingKey::GuideEnabled, scale, cx))
            .child(
                div()
                    .flex()
                    .gap(theme.px(theme::SETTINGS_GAP, scale))
                    .border_b(theme::px(1., scale))
                    .border_color(theme::LINE)
                    .children(tabs.into_iter().map(|(tab, label, id)| {
                        widgets::ledger_tab(label, selected == tab, true, theme, scale)
                            .id(id)
                            .debug_selector(move || id.into())
                            .capture_any_mouse_down(cx.listener(Self::block_composing_press))
                            .on_click(cx.listener(move |this, click, _, cx| {
                                if !(matches!(click, ClickEvent::Keyboard(_))
                                    || is_left_click(click))
                                    || this.section.guide_tab == tab
                                    || this.any_composing(cx)
                                {
                                    return;
                                }
                                this.close_character_modal(cx);
                                this.close_menu(cx);
                                this.section.guide_tab = tab;
                                this.edits.cancel_recording();
                                this.content_scroll
                                    .set_offset(gpui::point(gpui::px(0.), gpui::px(0.)));
                                cx.notify();
                            }))
                    })),
            )
            .when(selected == GuideTab::General, |content| {
                content.child(
                    self.guide_general(wide, scale, cx)
                        .when(!enabled, |group| group.opacity(0.55)),
                )
            })
            .when(selected != GuideTab::General, |content| {
                content.child(self.character.clone())
            })
    }

    fn guide_general(&self, wide: bool, scale: f32, cx: &Context<Self>) -> Div {
        let theme = cx.global::<Theme>();
        let seconds = self.live(cx).guide.guide_fade_seconds;
        let fade_label = if seconds == 0 {
            status::OFF.to_owned()
        } else {
            format!("{seconds}초")
        };
        let gap = theme.px(theme::SETTINGS_GROUP_GAP, scale);
        let toggle = |checked, id: &'static str, toggle: fn(&mut Self, &mut Context<Self>)| {
            Self::bind_button(
                widgets::settings_control_hover(
                    widgets::settings_toggle(checked, theme, scale),
                    false,
                )
                .id(id)
                .debug_selector(move || id.into()),
                true,
                ButtonPress::Left,
                cx,
                toggle,
            )
        };
        let toggle_row = |label, checked, id, action| {
            widgets::settings_card_row(theme, scale).child(
                widgets::settings_single_row(theme, scale)
                    .child(label)
                    .child(toggle(checked, id, action)),
            )
        };
        let step = |delta, enabled, id| {
            Self::step_button(delta, enabled, id, Self::step_guide_fade_seconds, scale, cx)
        };
        let fade = widgets::settings_card_row(theme, scale).child(
            widgets::settings_single_row(theme, scale)
                .child(self.setting_label(
                    "자동 숨김",
                    Some("끔(0초)으로 설정하면 가이드가 계속 표시됩니다."),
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
            fade,
            toggle_row(
                "캠페인 타이머",
                self.live(cx).guide.campaign_timer,
                "settings-campaign-timer",
                Self::toggle_campaign_timer,
            ),
        ]
        .into_iter()
        .chain([
            toggle_row(
                "경험치 패널티",
                self.live(cx).guide.guide_xp_penalty,
                "settings-guide-xp-penalty",
                Self::toggle_guide_xp_penalty,
            ),
            toggle_row(
                "지역 배치도",
                self.live(cx).guide.zone_layouts,
                "settings-zone-layouts",
                Self::toggle_zone_layouts,
            ),
        ])
        .chain(self.poe1.then(|| {
            toggle_row(
                "미궁 배치 오버레이",
                self.live(cx).guide.lab_layout,
                "settings-lab-layout",
                Self::toggle_lab_layout,
            )
        }));
        let progress_rows = [self.guide_progress_row(scale, cx)].into_iter().chain(
            (!self.poe1)
                .then(|| self.vendor_alert_rows(scale, cx))
                .into_iter()
                .flatten(),
        );
        div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .gap(gap)
            .pb(gap)
            .child(
                div()
                    .flex()
                    .when(!wide, |group| group.flex_col())
                    .gap(gap)
                    .child(
                        widgets::settings_card_rows(
                            self.guide_hotkey_rows(scale, cx),
                            theme,
                            scale,
                        )
                        .when(wide, |group| group.flex_1()),
                    )
                    .child(
                        widgets::settings_card_rows(display_rows, theme, scale)
                            .when(wide, |group| group.flex_1()),
                    ),
            )
            .child(
                widgets::settings_card_rows(self.picture_size_rows(scale, cx), theme, scale)
                    .debug_selector(|| "settings-picture-card".into()),
            )
            .child(widgets::settings_card_rows(progress_rows, theme, scale))
    }
}
