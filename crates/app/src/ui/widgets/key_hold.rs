use exile_core::{
    input::elapsed_ticks,
    settings::{Hotkey, ThemePreset},
};
use exile_platform::hook::ESC_HOLD_MS;
use gpui::{App, Div, Global, canvas, div, prelude::*};
use std::time::Instant;

use super::{
    super::theme::{Radius, Theme},
    controls::keycap,
    hold_outline,
};
use crate::copy::hotkey::HoldKind;

/// 게임이 받은 누름만 전달한다. 길게 누르는 시간은 키를 누른 시각부터 잰다.
#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct KeyHolds {
    pub(crate) omni: Option<(Hotkey, u32, u32)>,
    pub(crate) menu: Option<u32>,
}

struct ActiveKeys {
    input: KeyHolds,
    tick: u32,
    sampled: Instant,
    binding: Option<String>,
}

impl Global for ActiveKeys {}

impl KeyHolds {
    pub(crate) fn publish(self, cx: &mut App, tick: u32) {
        if cx
            .try_global::<ActiveKeys>()
            .map(|keys| keys.input)
            .unwrap_or_default()
            == self
        {
            return;
        }
        cx.set_global(ActiveKeys {
            input: self,
            tick,
            sampled: cx.background_executor().now(),
            binding: self.omni.map(|(key, ..)| key.label()),
        });
    }
}

fn progress(cx: &App, kind: HoldKind, binding: &str) -> Option<f32> {
    let keys = cx.try_global::<ActiveKeys>()?;
    let (start, duration) = match kind {
        HoldKind::Menu => (keys.input.menu?, ESC_HOLD_MS),
        HoldKind::WhileHeld => return (keys.binding.as_deref() == Some(binding)).then_some(1.),
        HoldKind::Long => {
            let (_, at, ms) = keys
                .input
                .omni
                .filter(|_| keys.binding.as_deref() == Some(binding))?;
            (at, ms)
        }
    };
    let since_sample = cx
        .background_executor()
        .now()
        .saturating_duration_since(keys.sampled);
    let ms = elapsed_ticks(start, keys.tick) as f32 + since_sample.as_secs_f32() * 1000.;
    Some((ms / duration.max(1) as f32).min(1.))
}

/// 실제로 계속 누를 키에만 그린다. 키캡 바깥의 배치와 클릭 영역은 그대로 둔다.
fn hold_cap(key: &str, binding: &str, kind: HoldKind, theme: &Theme, scale: f32) -> Div {
    let color = match theme.preset {
        ThemePreset::Carbon => theme.colors.positive_text,
        ThemePreset::Obsidian => theme.colors.accent_text,
    };
    let radius = theme.radius(Radius::Key, scale);
    let width = theme.px(2., scale);
    let binding = binding.to_owned();
    let layer = canvas(
        |_, window, cx| {
            // 표시되는 키캡만 누름과 해제를 구독한다. 진행 중인 프레임은 아래에서 요청한다.
            window.use_keyed_state("hold-key-watch", cx, |_, cx| {
                cx.observe_global::<ActiveKeys>(|_, cx| cx.notify())
            });
        },
        move |bounds, (), window, cx| {
            if let Some(ratio) = progress(cx, kind, &binding) {
                let reduced = cx.reduce_motion();
                if ratio < 1. && !reduced {
                    window.request_animation_frame();
                }
                hold_outline::paint(
                    bounds,
                    radius,
                    width,
                    if reduced { 1. } else { ratio },
                    color,
                    window,
                );
            }
        },
    )
    .size_full();
    keycap(key.to_owned(), theme, scale).relative().child(
        div()
            .absolute()
            .inset_0()
            .debug_selector(|| {
                let name = match kind {
                    HoldKind::Long => "long",
                    HoldKind::WhileHeld => "while",
                    HoldKind::Menu => "menu",
                };
                format!("key-hold:{name}:{key}")
            })
            .child(layer),
    )
}

pub(super) fn hold_key(key: &str, binding: &str, kind: HoldKind, theme: &Theme, scale: f32) -> Div {
    div().flex().flex_shrink_0().items_center().child(
        hold_cap(key, binding, kind, theme, scale).debug_selector(|| format!("keycap:{key}:{key}")),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::theme;
    use gpui::{TestAppContext, px, size};
    use std::time::Duration;

    #[gpui::test]
    fn hold_progress_uses_the_binding_and_original_tick(app: &mut TestAppContext) {
        let binding = "Ctrl+Shift+`";
        let pressed = u32::MAX - 19;
        let active = KeyHolds {
            omni: Some((Hotkey::parse(binding).unwrap(), pressed, 200)),
            menu: Some(20),
        };
        let read =
            |app: &mut TestAppContext, kind, label| app.update(|cx| progress(cx, kind, label));
        app.update(|cx| active.publish(cx, 20));
        assert_eq!(read(app, HoldKind::Long, binding), Some(0.2));
        assert_eq!(read(app, HoldKind::Long, "`"), None);
        assert_eq!(read(app, HoldKind::Long, "Ctrl"), None);
        assert_eq!(read(app, HoldKind::WhileHeld, binding), Some(1.));
        assert_eq!(read(app, HoldKind::Menu, "ESC"), Some(0.));
        app.advance_clock(Duration::from_millis(80));
        app.update(|cx| active.publish(cx, 100));
        assert_eq!(read(app, HoldKind::Long, binding), Some(0.6));
        app.advance_clock(Duration::from_millis(200));
        assert_eq!(read(app, HoldKind::Long, binding), Some(1.));
        assert_eq!(read(app, HoldKind::Menu, "ESC"), Some(1.));
        assert_eq!(read(app, HoldKind::WhileHeld, binding), Some(1.));
        app.update(|cx| KeyHolds::default().publish(cx, 301));
        assert_eq!(read(app, HoldKind::Long, binding), None);
        assert_eq!(read(app, HoldKind::Menu, "ESC"), None);
        assert_eq!(read(app, HoldKind::WhileHeld, binding), None);
    }

    #[gpui::test]
    fn hold_frames_stop_after_completion_and_release(app: &mut TestAppContext) {
        use gpui::{Context, IntoElement, Render, Window};
        struct Hint;
        impl Render for Hint {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let theme = cx.global::<Theme>();
                hold_cap("F8", "Ctrl+F8", HoldKind::Long, theme, 1.)
            }
        }
        theme::install_test_theme(app, theme::FONT_FAMILY, 14);
        let (_, ref mut cx) = app.add_window_view(|_, _| Hint);
        cx.simulate_resize(size(px(180.), px(60.)));
        cx.run_until_parked_with_frame();
        let frames = |cx: &mut gpui::VisualTestContext| {
            cx.update(|window, cx| window.run_next_frame_callbacks(cx))
        };
        frames(cx);
        let active = KeyHolds {
            omni: Some((Hotkey::parse("Ctrl+F8").unwrap(), 100, 200)),
            ..Default::default()
        };
        cx.update(|_, cx| active.publish(cx, 100));
        cx.run_until_parked_with_frame();
        cx.advance_clock(Duration::from_millis(100));
        assert!(frames(cx) > 0);
        cx.run_until_parked_with_frame();
        cx.advance_clock(Duration::from_millis(100));
        assert!(frames(cx) > 0);
        cx.run_until_parked_with_frame();
        assert_eq!(frames(cx), 0);
        cx.update(|_, cx| KeyHolds::default().publish(cx, 301));
        cx.run_until_parked_with_frame();
        assert_eq!(frames(cx), 0);

        cx.update(|_, cx| {
            cx.set_reduce_motion(true);
            active.publish(cx, 100);
        });
        cx.run_until_parked_with_frame();
        assert_eq!(frames(cx), 0);
    }
}
