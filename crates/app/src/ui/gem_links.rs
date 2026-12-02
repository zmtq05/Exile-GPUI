use std::{cell::Cell, rc::Rc};

use exile_core::{
    datapack::{DataPack, GemKind},
    gem_links::{LinkGroup, LinkTarget},
    geometry::{PhysicalPoint, PhysicalRect, physical_height_ceil},
    guide::SpanKind,
    ids::GemId,
};
use exile_platform::window::{self, WindowMode};
use gpui::{
    AsyncApp, Context, Div, FontWeight, Render, Rgba, SharedString, Window, div, prelude::*, rgb,
};

use super::theme::{self, Theme};
use crate::overlay::{
    OverlayWindow, adopt_overlay, gem_links_rect, open_hidden_overlay, place_overlay_and_measure,
};

struct GemLabel {
    name: SharedString,
    color: Rgba,
    target: bool,
}

impl GemLabel {
    fn new(pack: &DataPack, gem: Option<&GemId>, name_spec: &str, target: bool) -> Self {
        Self {
            name: gem
                .and_then(|gem| pack.names.gems.get(gem))
                .map_or_else(|| name_spec.into(), |name| name.ko.as_str().into()),
            color: gem
                .and_then(|gem| pack.gems.get(gem))
                .map_or(theme::TEXT, |gem| {
                    theme::span_color(SpanKind::Gem(gem.color))
                }),
            target,
        }
    }

    fn chip(&self, theme: &Theme, scale: f32) -> Div {
        div()
            .min_w_0()
            .max_w_full()
            .px(theme.px(5., scale))
            .py(theme.px(1., scale))
            .rounded(theme::px(2., scale))
            .border(theme::px(theme::BORDER_WIDTH, scale))
            .border_color(if self.target {
                theme::ACCENT
            } else {
                theme::BUTTON_BORDER
            })
            .text_color(self.color)
            .when(self.target, |chip| chip.font_weight(FontWeight::BOLD))
            .child(self.name.clone())
    }
}

struct Group {
    heading: SharedString,
    gems: Vec<GemLabel>,
}

fn group_heading(set_title: &str, label: &str) -> SharedString {
    fn truncate(text: &str) -> &str {
        const LIMIT: usize = 80;
        let end = text
            .char_indices()
            .nth(LIMIT)
            .map_or(text.len(), |(byte, _)| byte);
        &text[..end]
    }
    format!("{} · {}", truncate(set_title), truncate(label)).into()
}

pub struct GemLinksView {
    title: GemLabel,
    groups: Vec<Group>,
    remaining: Option<SharedString>,
    width: u32,
    measured: Rc<Cell<u32>>,
}

impl GemLinksView {
    pub(crate) fn new(pack: &DataPack, target: &LinkTarget, groups: Vec<LinkGroup>) -> Self {
        const LIMIT: usize = 6;
        let extra = groups.len().saturating_sub(LIMIT);
        let title = match target {
            LinkTarget::Cut(gem) => GemLabel::new(pack, Some(gem), gem.as_str(), true),
            LinkTarget::Uncut(kind) => {
                let name = match kind {
                    GemKind::Skill => "미가공 스킬 젬",
                    GemKind::Support => "미가공 보조 젬",
                    GemKind::Spirit => "미가공 정신력 젬",
                };
                GemLabel::new(pack, None, name, false)
            }
        };
        Self {
            title,
            groups: groups
                .into_iter()
                .take(LIMIT)
                .map(|group| Group {
                    heading: group_heading(&group.set_title, &group.label),
                    gems: group
                        .gems
                        .into_iter()
                        .map(|gem| {
                            GemLabel::new(pack, gem.gem.as_ref(), &gem.name_spec, gem.target)
                        })
                        .collect(),
                })
                .collect(),
            remaining: (extra > 0).then(|| format!("외 {extra}개").into()),
            width: 0,
            measured: Rc::default(),
        }
    }
}

impl Render for GemLinksView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = window.scale_factor();
        let theme = cx.global::<Theme>();
        let measured = Rc::clone(&self.measured);
        let panel = theme::panel(theme, scale)
            .flex_shrink_0()
            .w(theme::px(self.width as f32, scale))
            .child(
                div()
                    .font_weight(FontWeight::BOLD)
                    .text_color(self.title.color)
                    .child(self.title.name.clone()),
            )
            .children(self.groups.iter().flat_map(|group| {
                [
                    div()
                        .w_full()
                        .h(theme::px(1., scale))
                        .bg(rgb(0x3A3A3A))
                        .flex_shrink_0(),
                    div()
                        .flex()
                        .flex_col()
                        .gap(theme.px(3., scale))
                        .child(
                            div()
                                .text_color(theme::MUTED_TEXT)
                                .child(group.heading.clone()),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap_x(theme.px(theme::GAP, scale))
                                .gap_y(theme.px(3., scale))
                                .children(group.gems.iter().map(|gem| gem.chip(theme, scale))),
                        ),
                ]
            }))
            .children(
                self.remaining
                    .iter()
                    .map(|remaining| div().text_color(theme::MUTED_TEXT).child(remaining.clone())),
            );
        div()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .on_children_prepainted(move |bounds, _, _| {
                measured.set(physical_height_ceil(bounds[0].size.height.into(), scale));
            })
            .child(panel)
    }
}

pub(crate) struct GemLinksWindow {
    window: OverlayWindow<GemLinksView>,
    measured: Rc<Cell<u32>>,
    font_size: u8,
    cursor: Option<PhysicalPoint>,
    width: u32,
    placed: Option<PhysicalRect>,
}

impl GemLinksWindow {
    pub fn open(
        cx: &mut AsyncApp,
        mut view: GemLinksView,
        client: PhysicalRect,
        scale: f32,
        cursor: Option<PhysicalPoint>,
    ) -> anyhow::Result<Self> {
        let measured = Rc::clone(&view.measured);
        let (opened, font_size, width) = cx.update(|cx| {
            let font_size = cx.global::<Theme>().font_size;
            let initial = gem_links_rect(client, font_size, 1, cursor);
            view.width = initial.width;
            open_hidden_overlay(cx, initial, scale, |_, _| view)
                .map(|opened| (opened, font_size, initial.width))
        })?;
        if let Err(error) = adopt_overlay(opened.hwnd(), WindowMode::Passive) {
            opened.close(cx);
            return Err(error);
        }
        if measured.get() == 0 {
            opened.close(cx);
            anyhow::bail!("젬 링크 창의 내용 높이를 측정하지 못했습니다");
        }
        Ok(Self {
            window: opened,
            measured,
            font_size,
            cursor,
            width,
            placed: None,
        })
    }

    pub fn place(
        &mut self,
        cx: &mut AsyncApp,
        client: PhysicalRect,
        foreground: impl Fn() -> bool,
    ) -> bool {
        let rect = gem_links_rect(client, self.font_size, self.measured.get(), self.cursor);
        if self.width != rect.width {
            self.width = rect.width;
            let _ = self.window.handle().update(cx, |view, _, cx| {
                view.width = rect.width;
                cx.notify();
            });
        }
        if self.placed == Some(rect) {
            return false;
        }
        if self.placed.is_some() {
            window::place(self.window.hwnd(), rect);
            window::flush_deferred();
            self.placed = Some(rect);
            return false;
        }
        let _ = place_overlay_and_measure(self.window.hwnd(), rect);
        if !foreground() {
            return false;
        }
        window::show(self.window.hwnd());
        self.placed = Some(rect);
        true
    }

    pub fn close(self, cx: &mut AsyncApp) {
        if self.placed.is_some() {
            window::hide(self.window.hwnd());
        }
        self.window.close(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::group_heading;

    #[test]
    fn group_heading_limits_both_fields_at_utf8_boundaries() {
        let title = "제".repeat(4_096);
        let label = "💎".repeat(4_096);
        let expected = format!("{} · {}", "제".repeat(80), "💎".repeat(80));
        assert_eq!(&*group_heading(&title, &label), expected);
        assert_eq!(&*group_heading("세트", "보조"), "세트 · 보조");
    }
}
