use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use exile_core::geometry::PhysicalPoint;
use exile_core::input::{Bindings, OmniProfile};

use super::StashKeys;
use crate::PhysicalRect;
use exile_core::input::scene::Scene;

pub(super) struct Controls {
    pub(super) mode: AtomicU64,
    pub(super) omni_profile: AtomicU8,
    pub(super) item_menu: MenuWatch,
    pub(super) escape_menu: MenuWatch,
    pub(super) gem_cut: AtomicU64,
    /// 창고 시세 북마크 키. `StashKeys::pack`, 0이면 없다.
    pub(super) stash_keys: AtomicU64,
    pub(super) calibration: AtomicU64,
    pub(super) scene_active: AtomicBool,
    pub(super) scene: RwLock<Arc<Scene>>,
    /// 콜백이 아직 쥐고 있을 수 있는 옛 화면. 다음 게시가 해제해 콜백에서는 메모리를 해제하지 않는다.
    pub(super) retired_scenes: Mutex<Vec<Arc<Scene>>>,
    /// 훅 스레드가 다음 `WM_SET_BINDINGS`에서 가져갈 새 단축키·시간.
    pub(super) bindings: Mutex<Option<Box<NewBindings>>>,
}

pub(super) struct NewBindings {
    pub(super) tables: [Bindings; 3],
    pub(super) long_press_ms: u32,
    pub(super) omni_long_press_ms: u32,
    pub(super) guide_hint_hold_ms: u32,
    pub(super) wheel_throttle_ms: u32,
}

impl Controls {
    /// 닫는 창의 키를 가로채지 않도록 게시 중에는 새 누름을 게임에 넘긴다.
    pub(super) fn key_scene(&self) -> Option<Arc<Scene>> {
        self.scene.try_read().ok().map(|scene| Arc::clone(&scene))
    }

    pub(super) fn set_scene(&self, scene: Arc<Scene>) -> bool {
        let active = scene.needs_mouse();
        if *self.scene.read().expect("scene") != scene {
            let old = std::mem::replace(&mut *self.scene.write().expect("scene"), scene);
            let mut retired = self.retired_scenes.lock().expect("retired scenes");
            retired.retain(|scene| Arc::strong_count(scene) > 1);
            retired.push(old);
        }
        self.scene_active.swap(active, Ordering::AcqRel) != active
    }

    /// 쓰는 중이면 마지막으로 읽은 화면으로 판정한다. 콜백이 기다리거나 할당·해제하지 않는다.
    pub(super) fn read_scene<'a>(&self, cache: &'a mut Arc<Scene>) -> &'a Scene {
        if let Ok(scene) = self.scene.try_read() {
            *cache = Arc::clone(&scene);
        }
        cache
    }

    pub(super) fn menus(&self) -> [&MenuWatch; 2] {
        [&self.item_menu, &self.escape_menu]
    }

    pub(super) fn any_menu_requested(&self) -> bool {
        self.menus().into_iter().any(MenuWatch::is_requested)
    }

    pub(super) fn any_menu_active(&self) -> bool {
        self.menus().into_iter().any(|menu| menu.id() != 0)
    }

    pub(super) fn clear_menu_ready(&self) {
        for menu in self.menus() {
            menu.ready.store(0, Ordering::Release);
        }
    }

    pub(super) fn gem_cut_id(&self) -> u64 {
        self.gem_cut.load(Ordering::Acquire)
    }

    pub(super) fn watch_gem_cut(&self, id: Option<u64>) {
        self.gem_cut.store(id.unwrap_or(0), Ordering::Release);
    }

    pub(super) fn stash_keys(&self) -> StashKeys {
        StashKeys::unpack(self.stash_keys.load(Ordering::Acquire))
    }

    pub(super) fn watch_stash_keys(&self, keys: StashKeys) {
        self.stash_keys.store(keys.pack(), Ordering::Release);
    }

    pub(super) fn calibration_id(&self) -> u64 {
        self.calibration.load(Ordering::Acquire)
    }

    pub(super) fn watch_calibration(&self, id: Option<u64>) {
        self.calibration.store(id.unwrap_or(0), Ordering::Release);
    }

    pub(super) fn omni_profile(&self) -> OmniProfile {
        if self.omni_profile.load(Ordering::Relaxed) == OmniProfile::ShortLong as u8 {
            OmniProfile::ShortLong
        } else {
            OmniProfile::Immediate
        }
    }
}

#[derive(Default)]
pub(super) struct MenuWatch {
    pub(super) requested: AtomicU64,
    pub(super) ready: AtomicU64,
    pub(super) failed: AtomicU64,
    id: AtomicU64,
    pub(super) rect: RwLock<Option<PhysicalRect>>,
}

impl MenuWatch {
    pub(super) fn id(&self) -> u64 {
        self.id.load(Ordering::SeqCst)
    }

    pub(super) fn requested_id(&self) -> u64 {
        self.requested.load(Ordering::Acquire)
    }

    pub(super) fn is_requested(&self) -> bool {
        self.requested_id() != 0
    }

    pub(super) fn report_prepared(&self, id: u64, installed: bool) {
        let result = if installed { &self.ready } else { &self.failed };
        result.store(id, Ordering::Release);
    }

    pub(super) fn prepare(&self, id: u64) {
        debug_assert_ne!(id, 0);
        self.requested.store(id, Ordering::Release);
    }

    pub(super) fn prepared(&self, id: u64) -> Option<bool> {
        if self.ready.load(Ordering::Acquire) == id {
            Some(true)
        } else if self.failed.load(Ordering::Acquire) == id {
            Some(false)
        } else {
            None
        }
    }

    pub(super) fn activate(&self, id: u64, rect: impl Into<Option<PhysicalRect>>) {
        debug_assert_ne!(id, 0);
        debug_assert_eq!(self.id(), 0);
        let mut current = self.rect.write().expect("menu rect poisoned");
        *current = rect.into();
        self.id.store(id, Ordering::SeqCst);
    }

    pub(super) fn update_rect(&self, id: u64, rect: PhysicalRect) {
        debug_assert_ne!(id, 0);
        let mut current = self.rect.write().expect("menu rect poisoned");
        if self.id() == id {
            *current = Some(rect);
        }
    }

    pub(super) fn clear(&self) -> bool {
        self.id.store(0, Ordering::SeqCst);
        self.requested.swap(0, Ordering::AcqRel) != 0
    }

    pub(super) fn outside(&self, point: PhysicalPoint) -> Option<u64> {
        let rect = self.rect.try_read().ok()?;
        let id = self.id();
        (id != 0 && !rect.as_ref()?.contains(point)).then_some(id)
    }
}
