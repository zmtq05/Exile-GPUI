use exile_core::{
    geometry::PhysicalPoint,
    input::{Action, Mode},
    state::AppState,
};
use exile_platform::hook::{MouseButton, TreeWheel};
use gpui::AsyncApp;

use super::Coordinator;
use crate::tree_cache::TreeLoaded;

impl Coordinator {
    pub(super) fn handle_tree_mode_ended(&mut self, cx: &mut AsyncApp) {
        let hook = self.attached.as_ref().and_then(|a| a.hook.as_deref());
        if hook.is_none_or(|hook| hook.mode() != Mode::Tree) {
            self.overlays.tree.close(cx, hook);
        }
    }

    pub(super) fn handle_tree_loaded(&mut self, cx: &mut AsyncApp, data: TreeLoaded) {
        let hook = self.attached.as_ref().and_then(|a| a.hook.as_deref());
        let font_size = self
            .settings_wiring
            .settings
            .read_with(cx, |s, _| s.live().ui.font_size);
        if let Some(target) = self.attached.as_ref().and_then(|a| {
            a.tree_target(
                &self.app_state.saved.value,
                font_size,
                self.foreground_epoch.current(),
            )
        }) {
            match self.overlays.tree.loaded(cx, &self.model, data, &target) {
                Ok(Some(rect)) => {
                    self.save_tree(cx, |saved| {
                        saved.window_rects.insert("tree".into(), rect.into());
                    });
                }
                Ok(None) => {}
                Err(notice) => self.windows.notices.push(notice),
            }
        } else {
            self.overlays.tree.close(cx, hook);
        }
    }

    pub(super) fn handle_tree_action(
        &mut self,
        cx: &mut AsyncApp,
        action: Action,
        generation: u64,
    ) {
        if self.overlays.tree.active() {
            let font_size = self
                .settings_wiring
                .settings
                .read_with(cx, |s, _| s.live().ui.font_size);
            if let Some(target) = self
                .attached
                .as_ref()
                .and_then(|a| a.tree_target(&self.app_state.saved.value, font_size, generation))
            {
                match self.overlays.tree.action(cx, &self.model, action, &target) {
                    Ok(Some(rect)) => {
                        self.save_tree(cx, |saved| {
                            saved.window_rects.insert("tree".into(), rect.into());
                        });
                    }
                    Ok(None) => {}
                    Err(notice) => self.windows.notices.push(notice),
                }
            }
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
        if self.foreground_epoch.accepts(generation) {
            let font_size = self
                .settings_wiring
                .settings
                .read_with(cx, |s, _| s.live().ui.font_size);
            if let Some(target) = self
                .attached
                .as_ref()
                .and_then(|a| a.tree_target(&self.app_state.saved.value, font_size, generation))
                && let Some(rect) = self.overlays.tree.button(cx, button, down, point, &target)
            {
                self.save_tree(cx, |saved| {
                    saved.window_rects.insert("tree".into(), rect.into());
                });
            }
        }
    }

    pub(super) fn handle_tree_wheel(
        &mut self,
        cx: &mut AsyncApp,
        kind: TreeWheel,
        up: bool,
        generation: u64,
    ) {
        if self.foreground_epoch.accepts(generation) {
            match kind {
                TreeWheel::Resize => {
                    let font_size = self
                        .settings_wiring
                        .settings
                        .read_with(cx, |s, _| s.live().ui.font_size);
                    if let Some(target) = self.attached.as_ref().and_then(|a| {
                        a.tree_target(&self.app_state.saved.value, font_size, generation)
                    }) && let Some((scale, rect)) = self.overlays.tree.zoom(cx, &target, up)
                    {
                        self.save_tree(cx, |saved| {
                            saved.window_rects.insert("tree".into(), rect.into());
                            saved.tree_scale = scale;
                        });
                    }
                }
                TreeWheel::Opacity => {
                    if self.attached.as_ref().is_some_and(|a| a.in_foreground()) {
                        let opacity = self.app_state.saved.value.tree_opacity;
                        if let Some(next) = self.overlays.tree.set_opacity(cx, opacity, up) {
                            self.save_tree(cx, |saved| saved.tree_opacity = next);
                        }
                    }
                }
            }
        }
    }

    fn save_tree(&mut self, cx: &mut AsyncApp, edit: impl FnOnce(&mut AppState)) {
        let active_slot = self.model.read_with(cx, |m, _| m.session.active_slot());
        edit(&mut self.app_state.saved.value);
        self.saves.placement_save = self.app_state.save_placement(
            active_slot,
            &self.app_file,
            self.saves.queue.borrow().as_ref(),
        );
    }
}
