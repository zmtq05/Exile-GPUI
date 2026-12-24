use exile_core::{
    game::Game,
    guide::{Icon, Span, SpanKind},
    settings::Settings,
};
use gpui::{
    Context, Div, IntoElement, Pixels, Render, SharedString, TestAppContext, VisualTestContext,
    Window, div, prelude::*, px, size,
};

use super::{
    super::{
        fonts::resolve_theme,
        icon_set::IconSet,
        keep_all::keep_all,
        startup_window::{StartupState, StartupWindow},
        theme::{self, Theme},
    },
    *,
};

const SAMPLE: &str = "가나 다라마바 사아";
const HINT_SAMPLE: &str = "마바 사아자차 카타";

fn init_theme(app: &mut TestAppContext) {
    app.update(|cx| {
        cx.set_global(resolve_theme(&Settings::default().ui, &[]));
    });
}

fn measure_width(text: &str, font_size: f32, window: &Window, theme: &Theme) -> Pixels {
    let scale = window.scale_factor();
    let mut style = window.text_style();
    style.font_family = theme.font_family.clone();
    let text = SharedString::from(text.to_owned());
    window
        .text_system()
        .shape_line(
            text.clone(),
            theme.px(font_size, scale),
            &[style.to_run(text.len())],
            None,
        )
        .width
}

/// `SAMPLE`의 두 단어(`"가나 다라마바"`)가 한 줄에 들어가지 않지만,
/// `keep_all`이 없다면(혹은 단어 중간 줄바꿈이 허용된다면) 전체가 2줄에 들어가고,
/// 단어 중간 줄바꿈이 금지될 때만 정확히 3줄이 되는 폭.
/// (`NoopTextSystem`에서는 `\u{2060}`도 1칸을 차지하므로 `keep_all` 기준 폭을 잡는다.
/// 15글자도 중간에서 자르면 9+6=2줄이지만, 단어 단위로는 4+8+3=3줄이 된다.)
fn mid_word_trap_width(font_size: f32, window: &Window, theme: &Theme) -> Pixels {
    let broken_line = measure_width(&keep_all("가나 다라"), font_size, window, theme);
    let whole_two_words = measure_width(&keep_all("가나 다라마바"), font_size, window, theme);
    let single_long_word = measure_width(&keep_all("다라마바"), font_size, window, theme);
    let width = (broken_line + whole_two_words) * 0.5;
    assert!(width > broken_line && width < whole_two_words);
    assert!(width >= single_long_word);
    width
}

type ProbeBuilder = Box<dyn Fn(&Window, &Theme) -> Div>;

struct ProbeView {
    build: ProbeBuilder,
}

impl Render for ProbeView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>();
        let scale = window.scale_factor();
        div()
            .size_full()
            .font(theme.font())
            .text_size(theme.px(theme::FONT_SIZE, scale))
            .line_height(theme.px(theme::LINE_HEIGHT, scale))
            .child((self.build)(window, theme))
    }
}

fn open_probe(
    app: &mut TestAppContext,
    build: impl Fn(&Window, &Theme) -> Div + 'static,
) -> &mut VisualTestContext {
    init_theme(app);
    let (_, cx) = app.add_window_view(move |_, _| ProbeView {
        build: Box::new(build),
    });
    cx.simulate_resize(size(px(600.), px(400.)));
    cx
}

#[test]
fn word_joiner_keeps_measured_width_unchanged_and_prevents_mid_word_wrap() {
    let mut app = TestAppContext::single();
    let cx = open_probe(&mut app, |_, _| div());
    cx.update(|window, cx| {
        let theme = cx.global::<Theme>();
        let scale = window.scale_factor();
        let joined = keep_all(SAMPLE);
        let mut style = window.text_style();
        style.font_family = theme.font_family.clone();

        // NoopTextSystem에서도 trap 폭에서 원문은 2줄(단어 중간 절단), keep_all은 공백에서만 끊겨 3줄.
        let trap_w = mid_word_trap_width(theme::FONT_SIZE, window, theme);
        let raw_shaped = window
            .text_system()
            .shape_text(
                SAMPLE.into(),
                theme.px(theme::FONT_SIZE, scale),
                &[style.to_run(SAMPLE.len())],
                Some(trap_w),
                None,
            )
            .unwrap();
        let joined_shaped = window
            .text_system()
            .shape_text(
                joined.clone(),
                theme.px(theme::FONT_SIZE, scale),
                &[style.to_run(joined.len())],
                Some(trap_w),
                None,
            )
            .unwrap();
        assert_eq!(raw_shaped[0].wrap_boundaries().len(), 1);
        assert_eq!(joined_shaped[0].wrap_boundaries().len(), 2);

        #[cfg(windows)]
        {
            let platform = gpui_platform::current_platform(false);
            let dw = gpui::WindowTextSystem::new(std::sync::Arc::new(gpui::TextSystem::new(
                platform.text_system(),
            )));
            let font_size = theme.px(theme::FONT_SIZE, scale);
            let dw_raw = dw
                .shape_line(
                    SAMPLE.into(),
                    font_size,
                    &[style.to_run(SAMPLE.len())],
                    None,
                )
                .width;
            let dw_joined = dw
                .shape_line(
                    joined.clone(),
                    font_size,
                    &[style.to_run(joined.len())],
                    None,
                )
                .width;
            assert_eq!(
                dw_joined, dw_raw,
                "DirectWrite에서 WORD_JOINER가 글자 폭 측정에 영향을 주면 안 된다"
            );

            let dw_broken = dw
                .shape_line(
                    "가나 다라".into(),
                    font_size,
                    &[style.to_run("가나 다라".len())],
                    None,
                )
                .width;
            let dw_two = dw
                .shape_line(
                    "가나 다라마바".into(),
                    font_size,
                    &[style.to_run("가나 다라마바".len())],
                    None,
                )
                .width;
            let dw_trap = (dw_broken + dw_two) * 0.5;
            let dw_raw_wrap = dw
                .shape_text(
                    SAMPLE.into(),
                    font_size,
                    &[style.to_run(SAMPLE.len())],
                    Some(dw_trap),
                    None,
                )
                .unwrap();
            let dw_joined_wrap = dw
                .shape_text(
                    joined.clone(),
                    font_size,
                    &[style.to_run(joined.len())],
                    Some(dw_trap),
                    None,
                )
                .unwrap();
            assert_eq!(dw_raw_wrap[0].wrap_boundaries().len(), 1);
            assert_eq!(dw_joined_wrap[0].wrap_boundaries().len(), 2);
        }
    });
}

#[test]
fn settings_secondary_keeps_korean_words_whole_at_narrow_width() {
    let mut app = TestAppContext::single();
    let cx = open_probe(&mut app, |window, theme| {
        let scale = window.scale_factor();
        let w = mid_word_trap_width(theme::TEXT_MD, window, theme);
        div()
            .w(w)
            .child(settings_secondary(SAMPLE, theme, scale).debug_selector(|| "probe".into()))
    });
    let height = cx.debug_bounds("probe").unwrap().size.height;
    let two_lines =
        cx.update(|window, cx| cx.global::<Theme>().px(16., window.scale_factor()) * 2.5);
    assert!(
        height > two_lines,
        "settings_secondary가 단어 중간에서 끊겼다: height={height:?}, expected > {two_lines:?}"
    );
}

#[test]
fn settings_notice_keeps_korean_words_whole_plain_and_with_mixed_children() {
    let mut app = TestAppContext::single();
    let cx = open_probe(&mut app, |window, theme| {
        let scale = window.scale_factor();
        let text_w = mid_word_trap_width(theme::FONT_SIZE, window, theme);
        // settings_notice: px(10) * 2 + border_l(2)
        let box_w = text_w + theme.px(22., scale);
        let button_w = theme.px(50., scale);
        let gap = theme.px(6., scale);
        div()
            .flex()
            .flex_col()
            .child(
                div().w(box_w).child(
                    settings_notice(crate::session::NoticeLevel::Warning, SAMPLE, theme, scale)
                        .debug_selector(|| "plain".into()),
                ),
            )
            .child(
                div().w(box_w + gap + button_w).child(
                    settings_notice(crate::session::NoticeLevel::Warning, SAMPLE, theme, scale)
                        .flex()
                        .items_center()
                        .gap(gap)
                        .debug_selector(|| "mixed".into())
                        .child(div().flex_shrink_0().w(button_w).h(theme.px(20., scale))),
                ),
            )
    });
    let threshold = cx.update(|window, cx| {
        let theme = cx.global::<Theme>();
        let scale = window.scale_factor();
        // py(6)*2 + 2.5 * LINE_HEIGHT
        theme.px(12., scale) + theme.px(theme::LINE_HEIGHT, scale) * 2.5
    });
    for selector in ["plain", "mixed"] {
        let height = cx.debug_bounds(selector).unwrap().size.height;
        assert!(
            height > threshold,
            "settings_notice({selector})가 단어 중간에서 끊겼다: height={height:?}, expected > {threshold:?}"
        );
    }
}

#[test]
fn warning_banner_keeps_korean_words_whole_at_narrow_width() {
    let mut app = TestAppContext::single();
    let cx = open_probe(&mut app, |window, theme| {
        let scale = window.scale_factor();
        let text_w = mid_word_trap_width(theme::TEXT_MD, window, theme);
        // warning_banner: px(8) * 2 + border(1) * 2
        let box_w = text_w + theme.px(16., scale) + theme::px(theme::BORDER_WIDTH, scale) * 2.;
        div()
            .w(box_w)
            .child(warning_banner(SAMPLE, theme, scale).debug_selector(|| "probe".into()))
    });
    let height = cx.debug_bounds("probe").unwrap().size.height;
    let threshold = cx.update(|window, cx| {
        let theme = cx.global::<Theme>();
        let scale = window.scale_factor();
        // py(4)*2 + border(1)*2 + 2.5 * LINE_HEIGHT
        theme.px(8., scale)
            + theme::px(theme::BORDER_WIDTH, scale) * 2.
            + theme.px(theme::LINE_HEIGHT, scale) * 2.5
    });
    assert!(
        height > threshold,
        "warning_banner가 단어 중간에서 끊겼다: height={height:?}, expected > {threshold:?}"
    );
}

#[test]
fn empty_state_and_hint_keep_korean_words_whole_without_leaking_joiner_into_selector() {
    let mut app = TestAppContext::single();
    let cx = open_probe(&mut app, |window, theme| {
        let scale = window.scale_factor();
        let main_w = mid_word_trap_width(theme::FONT_SIZE, window, theme);
        let hint_w = mid_word_trap_width(theme::TEXT_SM, window, theme);
        div()
            .flex()
            .flex_col()
            .child(div().w(main_w).child(empty_state(SAMPLE, theme, scale)))
            .child(div().w(hint_w).child(empty_state_with_hint(
                "비어 있음",
                HINT_SAMPLE,
                theme,
                scale,
            )))
    });
    // debug_selector에 WORD_JOINER가 섞이면 원문으로 찾을 수 없다.
    let main_bounds = cx
        .debug_bounds(SAMPLE)
        .expect("empty_state debug_selector는 원문을 유지해야 한다");
    let hint_bounds = cx
        .debug_bounds(HINT_SAMPLE)
        .expect("empty_state_with_hint debug_selector는 원문을 유지해야 한다");
    let (main_threshold, hint_threshold) = cx.update(|window, cx| {
        let theme = cx.global::<Theme>();
        let scale = window.scale_factor();
        (
            theme.px(32., scale) + theme.px(theme::LINE_HEIGHT, scale) * 2.5,
            theme.px(4., scale) + theme.px(theme::LINE_HEIGHT, scale) * 2.5,
        )
    });
    assert!(
        main_bounds.size.height > main_threshold,
        "empty_state가 단어 중간에서 끊겼다: height={:?}, expected > {main_threshold:?}",
        main_bounds.size.height
    );
    assert!(
        hint_bounds.size.height > hint_threshold,
        "empty_state_with_hint가 단어 중간에서 끊겼다: height={:?}, expected > {hint_threshold:?}",
        hint_bounds.size.height
    );
}

#[test]
fn read_only_lines_keeps_korean_words_whole_at_narrow_width() {
    let mut app = TestAppContext::single();
    let cx = open_probe(&mut app, |window, theme| {
        let scale = window.scale_factor();
        let text_w = mid_word_trap_width(theme::FONT_SIZE, window, theme);
        let inset = settings_field_inset(theme, scale);
        div().w(text_w + inset * 2.).child(
            read_only_lines([SAMPLE.to_owned()], theme, scale).debug_selector(|| "probe".into()),
        )
    });
    let height = cx.debug_bounds("probe").unwrap().size.height;
    let threshold = cx.update(|window, cx| {
        let theme = cx.global::<Theme>();
        let scale = window.scale_factor();
        let inset = settings_field_inset(theme, scale);
        inset * 2. + theme.px(theme::LINE_HEIGHT, scale) * 2.5
    });
    assert!(
        height > threshold,
        "read_only_lines가 단어 중간에서 끊겼다: height={height:?}, expected > {threshold:?}"
    );
}

#[test]
fn rich_line_keeps_korean_words_whole_at_narrow_width() {
    let dir = tempfile::tempdir().unwrap();
    let icon_path = dir.path().join(Icon::Waypoint.pack_path());
    std::fs::create_dir_all(icon_path.parent().unwrap()).unwrap();
    let mut img = image::RgbaImage::new(1, 1);
    img.put_pixel(0, 0, image::Rgba([255, 255, 255, 255]));
    img.save(&icon_path).unwrap();
    let icons = std::rc::Rc::new(IconSet::load(dir.path()));

    let mut app = TestAppContext::single();
    let icons_for_view = icons.clone();
    let cx = open_probe(&mut app, move |window, theme| {
        let scale = window.scale_factor();
        let text_w = mid_word_trap_width(theme::FONT_SIZE, window, theme);
        let plain_spans = vec![
            Span {
                kind: SpanKind::Plain,
                text: "가나 ".into(),
            },
            Span {
                kind: SpanKind::Area,
                text: "다라마바".into(),
            },
            Span {
                kind: SpanKind::Plain,
                text: " 사아".into(),
            },
        ];
        let icon_spans = vec![
            Span {
                kind: SpanKind::Icon(Icon::Waypoint),
                text: String::new(),
            },
            Span {
                kind: SpanKind::Area,
                text: "가나".into(),
            },
            Span {
                kind: SpanKind::Plain,
                text: " 다라마바 사아".into(),
            },
        ];
        div()
            .flex()
            .flex_col()
            .child(
                div().w(text_w).child(
                    rich_line(plain_spans, false, false, &icons_for_view, theme, scale)
                        .debug_selector(|| "plain".into()),
                ),
            )
            .child(
                div().w(text_w).child(
                    rich_line(icon_spans, false, false, &icons_for_view, theme, scale)
                        .debug_selector(|| "with-icon".into()),
                ),
            )
    });
    let three_line_min = cx.update(|window, cx| {
        cx.global::<Theme>()
            .px(theme::LINE_HEIGHT, window.scale_factor())
            * 2.5
    });
    for selector in ["plain", "with-icon"] {
        let height = cx.debug_bounds(selector).unwrap().size.height;
        assert!(
            height > three_line_min,
            "rich_line({selector})가 단어 중간에서 끊겼다: height={height:?}, expected > {three_line_min:?}"
        );
    }
}

#[test]
fn startup_window_working_and_failed_bodies_keep_korean_words_whole() {
    for state in [
        StartupState::Working {
            text: SAMPLE.into(),
            progress: Some(0.5),
            can_cancel: true,
        },
        StartupState::Failed {
            message: SAMPLE.into(),
            needs_newer_app: false,
        },
    ] {
        let mut app = TestAppContext::single();
        init_theme(&mut app);
        let (tx, _rx) = async_channel::unbounded();
        let (_, cx) = app.add_window_view(move |_, _| StartupWindow::new(Game::Poe1, state, tx));
        let (window_w, threshold) = cx.update(|window, cx| {
            let theme = cx.global::<Theme>();
            let scale = window.scale_factor();
            let text_w = mid_word_trap_width(theme::FONT_SIZE, window, theme);
            // overlay_panel border(1)*2 + startup-body p(14)*2
            let w = text_w + theme.px(28., scale) + theme::px(theme::BORDER_WIDTH, scale) * 2.;
            let h = theme.px(theme::LINE_HEIGHT, scale) * 2.5;
            (w, h)
        });
        cx.simulate_resize(size(window_w, px(300.)));
        let body_text = cx.debug_bounds("startup-body-text").unwrap();
        assert!(
            body_text.size.height > threshold,
            "StartupWindow 본문이 단어 중간에서 끊겼다: height={:?}, expected > {threshold:?}",
            body_text.size.height
        );
    }
}
