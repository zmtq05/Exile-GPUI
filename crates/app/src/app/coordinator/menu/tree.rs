use exile_core::{
    geometry::{PhysicalPoint, PhysicalRect},
    input::{Action, Mode},
};
use exile_platform::hook::{MouseButton, TreeWheel};
use gpui::AsyncApp;

use super::Coordinator;
use crate::{
    app::windows::Attached, session::UiNotice, tree_cache::TreeLoaded, ui::tree_view::TreeTarget,
};

impl Coordinator {
    pub(in crate::app::coordinator) fn tree_target<'a>(
        &self,
        cx: &AsyncApp,
        game: &'a Attached,
        generation: u64,
    ) -> Option<TreeTarget<'a>> {
        let font_size = self
            .settings_store
            .read_with(cx, |s, _| s.live().ui.font_size);
        game.tree_target(&self.app_state.saved.value, font_size, generation)
    }

    pub(super) fn handle_tree_mode_ended(&mut self, cx: &mut AsyncApp) {
        let hook = self.attached.as_ref().and_then(|a| a.hook.as_deref());
        if hook.is_none_or(|hook| hook.mode() != Mode::Tree) {
            self.overlays.tree.close(cx, hook);
        }
    }

    pub(super) async fn handle_tree_loaded(&mut self, cx: &mut AsyncApp, data: TreeLoaded) {
        let hook = self.attached.as_ref().and_then(|a| a.hook.as_deref());
        if let Some(target) = self
            .attached
            .as_ref()
            .and_then(|a| self.tree_target(cx, a, self.foreground_epoch.current()))
        {
            let result = self
                .overlays
                .tree
                .loaded(cx, &self.model, data, &target)
                .await;
            self.finish_tree_request(cx, result);
        } else {
            self.overlays.tree.close(cx, hook);
        }
    }

    pub(super) async fn handle_tree_action(
        &mut self,
        cx: &mut AsyncApp,
        action: Action,
        generation: u64,
    ) {
        if !self.overlays.tree.active() {
            return;
        }
        let Some(target) = self
            .attached
            .as_ref()
            .and_then(|a| self.tree_target(cx, a, generation))
        else {
            return;
        };
        let result = self
            .overlays
            .tree
            .action(cx, &self.model, action, &target)
            .await;
        self.finish_tree_request(cx, result);
    }

    pub(super) fn finish_tree_request(
        &mut self,
        cx: &mut AsyncApp,
        result: Result<Option<PhysicalRect>, UiNotice>,
    ) {
        match result {
            Ok(Some(rect)) => {
                self.save_window_rect(cx, "tree", Some(rect));
            }
            Ok(None) => {}
            Err(notice) => self.windows.notices.push(notice),
        }
    }

    pub(super) fn handle_tree_button(
        &mut self,
        cx: &mut AsyncApp,
        button: MouseButton,
        down: bool,
        point: PhysicalPoint,
        generation: u64,
    ) {
        if !self.foreground_epoch.accepts(generation) {
            return;
        }
        let Some(target) = self
            .attached
            .as_ref()
            .and_then(|a| self.tree_target(cx, a, generation))
        else {
            return;
        };
        if let Some(rect) = self.overlays.tree.button(cx, button, down, point, &target) {
            self.save_window_rect(cx, "tree", Some(rect));
        }
    }

    pub(super) fn handle_tree_wheel(
        &mut self,
        cx: &mut AsyncApp,
        kind: TreeWheel,
        up: bool,
        generation: u64,
    ) {
        if !self.foreground_epoch.accepts(generation) {
            return;
        }
        match kind {
            TreeWheel::Resize => {
                if let Some(target) = self
                    .attached
                    .as_ref()
                    .and_then(|a| self.tree_target(cx, a, generation))
                    && let Some((scale, rect)) = self.overlays.tree.zoom(cx, &target, up)
                {
                    self.app_state.saved.value.tree_scale = scale;
                    self.save_window_rect(cx, "tree", Some(rect));
                }
            }
            TreeWheel::Opacity => {
                if self.attached.as_ref().is_some_and(|a| a.in_foreground()) {
                    let opacity = self.app_state.saved.value.tree_opacity;
                    if let Some(next) = self.overlays.tree.set_opacity(cx, opacity, up) {
                        self.app_state.saved.value.tree_opacity = next;
                        self.save_placement(
                            self.model.read_with(cx, |m, _| m.session.active_slot()),
                        );
                    }
                }
            }
        }
    }
}

#[cfg(all(test, windows))]
#[gpui::test]
fn only_a_new_tree_rect_replaces_the_pending_placement(app: &mut gpui::TestAppContext) {
    use crate::save_queue::SaveQueue;
    use exile_core::state::{AppState, load_or_default};

    let mut c = super::super::user_window_tests::coordinator(app);
    let mut cx = app.to_async();
    let dir = tempfile::tempdir().unwrap();
    c.app_file = dir.path().join("app.json");
    let (tx, rx) = async_channel::unbounded();
    *c.saves.queue.borrow_mut() = Some(SaveQueue::start(tx));
    let rect = PhysicalRect {
        x: -200,
        y: 50,
        width: 400,
        height: 300,
    };
    c.app_state.saved.value.tree_scale = 90;
    c.finish_tree_request(&mut cx, Ok(Some(rect)));
    let pending = c.saves.placement_save.unwrap();
    c.finish_tree_request(&mut cx, Ok(None));
    assert_eq!(c.saves.placement_save, Some(pending));
    c.finish_tree_request(
        &mut cx,
        Err(super::super::overlays::overlay_open_failed("tree")),
    );
    assert_eq!(c.saves.placement_save, Some(pending));
    c.saves.queue.borrow_mut().take().unwrap().shutdown();
    let done = rx.try_recv().unwrap();
    done.result.unwrap();
    assert_eq!(done.generation, pending);
    assert!(rx.is_empty());
    let saved = load_or_default::<AppState>(&c.app_file).value;
    assert_eq!(PhysicalRect::from(saved.window_rects["tree"].clone()), rect);
    assert_eq!(saved.tree_scale, 90);
}
