use std::{collections::BTreeSet, fmt, rc::Rc, sync::Arc};

use exile_core::{
    input::ActionPhase,
    state::{TREE_OPACITY_MAX, TREE_OPACITY_MIN, TREE_SCALE_MAX, TREE_SCALE_MIN},
    tree::{
        data::TreeData,
        sets::{ascendancy_views, diff},
        stage::StagePair,
        version::{TreeRef, changed_nodes},
    },
};
use gpui::{
    App, Context, Entity, Pixels, Render, Rgba, SharedString, TextRun, Window, canvas, div,
    prelude::*,
};

use super::{TreeScreen, diagram::Diagram};
use crate::ui::widgets::{key_combo, single_line};
use crate::{overlay::tree_physical_scale, session::Session, ui::theme};

const HEADER_PADDING: f32 = 8.;
const STAGE_CUE_WIDTH: f32 = 40.;
const OVERVIEW_PADDING: f32 = 6.;

impl TreeScreen {
    fn ascendancy_index(n: u8) -> Option<usize> {
        (1..=4).contains(&n).then(|| usize::from(n - 1))
    }
}

fn league_label(version: &str) -> impl fmt::Display + '_ {
    fmt::from_fn(move |f| match version.split_once('_') {
        Some((major, minor)) => write!(f, "{major}.{minor}"),
        None => f.write_str(version),
    })
}

pub(super) fn header_warnings(
    missing: usize,
    changed: usize,
    legacy: bool,
) -> [Option<SharedString>; 3] {
    [
        (missing > 0).then(|| format!("누락 {missing}").into()),
        (changed > 0).then(|| format!("변경 {changed}").into()),
        (legacy && (changed > 0 || missing > 0)).then(|| "새 PoB 필요".into()),
    ]
}

pub(super) struct StageDiagram {
    pub(super) main: Rc<Diagram>,
    title: SharedString,
    pub(super) counter: SharedString,
    navigation: [bool; 2],
    replacement: Option<SharedString>,
    warnings: [Option<SharedString>; 3],
}

pub(super) struct TreeView {
    data: Arc<TreeData>,
    cur: usize,
    pub(super) stage: StageDiagram,
    ascendancy: [Option<Rc<Diagram>>; 4],
    pub(super) held: Vec<TreeScreen>,
    pub(super) opacity: u8,
    pub(super) tree_scale: u8,
    pub(super) client_height: u32,
}

impl TreeView {
    pub(super) fn new(
        session: &Session,
        pair: StagePair,
        tref: &TreeRef,
        data: Arc<TreeData>,
        opacity: u8,
        tree_scale: u8,
        client_height: u32,
    ) -> Self {
        let changed = changed_nodes(tref, session.pack());
        Self {
            stage: Self::stage(session, pair, tref, &data, changed),
            cur: pair.cur,
            ascendancy: Self::ascendancy(session, pair.cur, &data, changed),
            data,
            held: Vec::new(),
            opacity: opacity.clamp(TREE_OPACITY_MIN, TREE_OPACITY_MAX),
            tree_scale: tree_scale.clamp(TREE_SCALE_MIN, TREE_SCALE_MAX),
            client_height,
        }
    }

    pub(super) fn set_stage(
        &mut self,
        session: &Session,
        pair: StagePair,
        tref: &TreeRef,
        data: Arc<TreeData>,
    ) {
        let changed = changed_nodes(tref, session.pack());
        self.stage = Self::stage(session, pair, tref, &data, changed);
        let specs = &session.active_pob().expect("검사한 PoB").specs;
        let old = std::mem::replace(&mut self.cur, pair.cur);
        if !Arc::ptr_eq(&self.data, &data)
            || specs[old].tree_version != specs[pair.cur].tree_version
        {
            self.ascendancy = Self::ascendancy(session, pair.cur, &data, changed);
            self.held.retain(|screen| match *screen {
                TreeScreen::Ascendancy(n) => self.ascendancy[usize::from(n - 1)].is_some(),
                TreeScreen::Main | TreeScreen::Overview => true,
            });
            self.data = data;
        }
    }

    fn stage(
        session: &Session,
        pair: StagePair,
        tref: &TreeRef,
        data: &TreeData,
        changed: Option<&BTreeSet<u32>>,
    ) -> StageDiagram {
        let specs = &session.active_pob().expect("검사한 PoB").specs;
        let orbits = session.pack().orbits.as_ref().expect("검사한 각도 자료");
        let prev = pair.prev.map(|index| &specs[index]);
        let cur = &specs[pair.cur];
        let sets = diff(prev, cur, data);
        let main = Diagram::new(&sets, data, orbits, changed);
        let warnings = header_warnings(sets.missing, main.changed_count, tref.legacy.is_some());
        StageDiagram {
            main: Rc::new(main),
            title: if cur.title.contains(['\r', '\n']) {
                single_line(&cur.title).into()
            } else {
                cur.title.as_str().into()
            },
            counter: format!("{}/{}", pair.position + 1, pair.count).into(),
            navigation: [pair.position > 0, pair.position + 1 < pair.count],
            replacement: tref.legacy.as_deref().map(|legacy| {
                format!(
                    "{} {} {}",
                    league_label(legacy),
                    theme::glyph::ARROW,
                    league_label(&tref.version)
                )
                .into()
            }),
            warnings,
        }
    }

    fn ascendancy(
        session: &Session,
        cur: usize,
        data: &TreeData,
        changed: Option<&BTreeSet<u32>>,
    ) -> [Option<Rc<Diagram>>; 4] {
        let specs = &session.active_pob().expect("검사한 PoB").specs;
        let version = &specs[cur].tree_version;
        let orbits = session.pack().orbits.as_ref().expect("검사한 각도 자료");
        ascendancy_views(specs.iter().filter(|s| &s.tree_version == version), data)
            .map(|view| view.map(|sets| Rc::new(Diagram::new(&sets, data, orbits, changed))))
    }

    pub(super) fn hold(&mut self, screen: TreeScreen, phase: ActionPhase) -> bool {
        match phase {
            ActionPhase::Press => {
                if let TreeScreen::Ascendancy(n) = screen
                    && TreeScreen::ascendancy_index(n).is_none_or(|i| self.ascendancy[i].is_none())
                {
                    return false;
                }
                self.held.retain(|&held| held != screen);
                self.held.push(screen);
                true
            }
            ActionPhase::Release => {
                let was_visible = self.held.last() == Some(&screen);
                self.held.retain(|&held| held != screen);
                was_visible
            }
            ActionPhase::Pending | ActionPhase::Short | ActionPhase::Long => false,
        }
    }

    pub(super) fn screen(&self) -> TreeScreen {
        self.held.last().copied().unwrap_or(TreeScreen::Main)
    }
}

impl Render for TreeView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<theme::Theme>();
        let screen = self.screen();
        let diagram = Rc::clone(match screen {
            TreeScreen::Main | TreeScreen::Overview => &self.stage.main,
            TreeScreen::Ascendancy(n) => self.ascendancy[usize::from(n - 1)]
                .as_ref()
                .expect("선택한 전직 화면"),
        });
        let overview = screen == TreeScreen::Overview;
        // The overview panel has a fixed size, so the diagram is fitted inside it.
        let phys_scale =
            (!overview).then(|| tree_physical_scale(self.client_height, self.tree_scale));
        let frame = div().size_full().overflow_hidden();
        let frame = if overview {
            let scale = window.scale_factor();
            frame
                .bg(theme.colors.background)
                .border(theme::px(2., scale))
                .border_color(theme.colors.line_strong)
                .p(theme::px(OVERVIEW_PADDING, scale))
        } else {
            frame.opacity(f32::from(self.opacity) / 100.)
        };
        frame.child(
            canvas(
                |_, _, _| (),
                move |area, (), window, cx| diagram.paint(area, window, cx, phys_scale),
            )
            .size_full(),
        )
    }
}

pub(super) struct TreeHeaderView {
    pub(super) tree: Entity<TreeView>,
}

enum HeaderPart {
    Text(SharedString),
    Previous,
    Next,
}

type HeaderLabel = (&'static str, HeaderPart, Option<Rgba>);

#[derive(Clone, Copy, PartialEq, Eq)]
enum HeaderLayout {
    Full,
    WithoutCues,
    Compact,
}

impl TreeHeaderView {
    fn gap(tree: &TreeView) -> f32 {
        if tree.stage.replacement.is_some() {
            4.
        } else {
            theme::GAP
        }
    }

    fn labels(
        tree: &TreeView,
        layout: HeaderLayout,
        colors: &theme::Palette,
    ) -> impl Iterator<Item = HeaderLabel> {
        use HeaderPart::{Next, Previous, Text};

        let mode = match tree.screen() {
            TreeScreen::Main => None,
            TreeScreen::Overview => Some("전체"),
            TreeScreen::Ascendancy(n) => {
                Some(["전직 1", "전직 2", "전직 3", "전직 4"][usize::from(n - 1)])
            }
        };
        let context = layout != HeaderLayout::Compact;
        let cues = layout == HeaderLayout::Full;
        let [prev, next] = tree.stage.navigation;
        let [missing, changed, legacy] = &tree.stage.warnings;
        let muted = |id, part| (id, part, Some(colors.muted_text));
        let warning = |id, text: &SharedString| (id, Text(text.clone()), Some(colors.warning_text));
        [
            mode.filter(|_| context)
                .map(|text| muted("tree-header-mode", Text(text.into()))),
            context.then(|| ("tree-header-title", Text(tree.stage.title.clone()), None)),
            tree.stage
                .replacement
                .as_ref()
                .filter(|_| context)
                .map(|text| muted("tree-header-replacement", Text(text.clone()))),
            (prev && cues).then(|| muted("tree-header-prev", Previous)),
            Some(muted(
                "tree-header-counter",
                Text(tree.stage.counter.clone()),
            )),
            (next && cues).then(|| muted("tree-header-next", Next)),
            missing
                .as_ref()
                .map(|text| warning("tree-header-missing", text)),
            changed
                .as_ref()
                .map(|text| warning("tree-header-changed", text)),
            legacy
                .as_ref()
                .filter(|_| context)
                .map(|text| warning("tree-header-legacy", text)),
        ]
        .into_iter()
        .flatten()
    }

    #[cfg(test)]
    pub(super) fn label_colors(
        tree: &TreeView,
        colors: &theme::Palette,
    ) -> Vec<(&'static str, Option<gpui::Rgba>)> {
        Self::labels(tree, HeaderLayout::Full, colors)
            .map(|(id, _, color)| (id, color))
            .collect()
    }

    pub(super) fn content_width(tree: &TreeView, window: &Window, cx: &App, scale: f32) -> u32 {
        let theme = cx.global::<theme::Theme>();
        let width = Self::measure_width(tree, window, theme, scale, HeaderLayout::Full);
        (f32::from(width) * scale).ceil() as u32
    }

    fn measure_width(
        tree: &TreeView,
        window: &Window,
        theme: &theme::Theme,
        scale: f32,
        layout: HeaderLayout,
    ) -> Pixels {
        let font_size = theme.px(theme::FONT_SIZE, scale);
        let gap = theme.px(Self::gap(tree), scale);
        let mut width = theme.px(2. * HEADER_PADDING, scale);
        let mut run = TextRun {
            len: 0,
            font: theme.font(),
            color: theme.colors.text.into(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        for (index, (_, part, color)) in Self::labels(tree, layout, &theme.colors).enumerate() {
            if index != 0 {
                width += gap;
            }
            let HeaderPart::Text(text) = part else {
                width += theme.px(STAGE_CUE_WIDTH, scale);
                continue;
            };
            if !text.is_empty() && (color.is_some() || layout == HeaderLayout::Full) {
                run.len = text.len();
                width += window
                    .text_system()
                    .layout_line(text, font_size, std::slice::from_ref(&run), None)
                    .width
                    .ceil();
            }
        }
        width
    }
}

impl Render for TreeHeaderView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tree = self.tree.read(cx);
        let theme = &cx.global::<theme::Theme>().for_game(tree.opacity);
        let scale = window.scale_factor();
        let width = window.viewport_size().width;
        let layout = if tree.stage.navigation.contains(&true)
            && Self::measure_width(tree, window, theme, scale, HeaderLayout::Full) <= width
        {
            HeaderLayout::Full
        } else if Self::measure_width(tree, window, theme, scale, HeaderLayout::WithoutCues)
            <= width
        {
            HeaderLayout::WithoutCues
        } else {
            HeaderLayout::Compact
        };
        let (gap, padding) = if layout == HeaderLayout::Compact {
            (2., 4.)
        } else {
            (Self::gap(tree), HEADER_PADDING)
        };
        let cue = || {
            div()
                .flex()
                .items_center()
                .justify_center()
                .w(theme.px(STAGE_CUE_WIDTH, scale))
                .gap(theme.px(4., scale))
        };
        div()
            .size_full()
            .overflow_hidden()
            .flex()
            .items_center()
            .gap(theme.px(gap, scale))
            .px(theme.px(padding, scale))
            .bg(theme.background())
            .rounded(theme.radius(theme::Radius::Card, scale))
            .text_size(theme.px(theme::FONT_SIZE, scale))
            .line_height(theme.px(theme::FONT_SIZE * 1.35, scale))
            .text_color(theme.colors.text)
            .whitespace_nowrap()
            .children(
                Self::labels(tree, layout, &theme.colors).map(|(id, part, color)| {
                    let label = match part {
                        HeaderPart::Text(text) => div().child(text),
                        HeaderPart::Previous => {
                            cue().child(key_combo("Q", theme, scale)).child("‹")
                        }
                        HeaderPart::Next => cue().child("›").child(key_combo("E", theme, scale)),
                    }
                    .debug_selector(move || id.into());
                    match color {
                        Some(color) => label.flex_shrink_0().text_color(color),
                        None => label.flex_1().min_w_0().truncate(),
                    }
                }),
            )
    }
}

#[cfg(debug_assertions)]
fn gallery_tree(session: &Session, data: TreeData, client_height: u32) -> TreeView {
    let (pair, tref) = super::selected_tree(session, None).expect("견본 PoB의 트리");
    TreeView::new(session, pair, &tref, data.into(), 100, 100, client_height)
}

/// `tests/ui_shots.rs`가 게임 없이 그리는 패시브 트리.
#[cfg(debug_assertions)]
pub fn gallery(
    session: &Session,
    data: TreeData,
    screen: TreeScreen,
    client_height: u32,
) -> impl Render + use<> {
    let mut view = gallery_tree(session, data, client_height);
    let shown = screen == TreeScreen::Main || view.hold(screen, ActionPhase::Press);
    assert!(shown, "견본 PoB에 없는 화면: {screen:?}");
    view
}

#[cfg(debug_assertions)]
pub fn gallery_header(session: &Session, data: TreeData, cx: &mut App) -> impl Render + use<> {
    let view = gallery_tree(session, data, 1080);
    TreeHeaderView {
        tree: cx.new(|_| view),
    }
}
