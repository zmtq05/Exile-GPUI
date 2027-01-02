use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use exile_core::geometry::PhysicalPoint;
use exile_core::input::{Bindings, Mode, OmniProfile};

use super::{LEFT_ALT_SCAN, SPACE_SCAN, StashKey, StashKeys, stash_key};
use crate::PhysicalRect;
use exile_core::input::scene::Scene;

pub(super) struct Controls {
    pub(super) mode: AtomicU64,
    pub(super) omni_profile: AtomicU8,
    pub(super) item_menu: MenuWatch,
    pub(super) escape_menu: MenuWatch,
    pub(super) gem_cut: AtomicU64,
    pub(super) stash_keys: RwLock<Option<StashKeys>>,
    /// 북마크가 꺼져 있어도 하위 탭 클릭은 감지한다. 0이면 감지하지 않는다.
    pub(super) stash_tabs: AtomicU64,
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
    pub(super) fn new(mode: Mode) -> Self {
        Self {
            mode: AtomicU64::new(mode as u64),
            omni_profile: AtomicU8::new(OmniProfile::Immediate as u8),
            item_menu: MenuWatch::default(),
            escape_menu: MenuWatch::default(),
            gem_cut: AtomicU64::default(),
            stash_keys: Default::default(),
            stash_tabs: AtomicU64::default(),
            calibration: Default::default(),
            scene_active: Default::default(),
            scene: Default::default(),
            retired_scenes: Default::default(),
            bindings: Default::default(),
        }
    }

    /// 닫는 창의 키를 가로채지 않도록 게시 중에는 새 누름을 게임에 넘긴다.
    pub(super) fn key_scene(&self) -> Option<Arc<Scene>> {
        self.scene.try_read().ok().map(|scene| Arc::clone(&scene))
    }

    pub(super) fn set_scene(&self, scene: Arc<Scene>) -> bool {
        let active = scene.needs_mouse();
        let mut retired = self
            .retired_scenes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        retired.retain(|scene| Arc::strong_count(scene) > 1);
        if *self
            .scene
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            != scene
        {
            let old = std::mem::replace(
                &mut *self
                    .scene
                    .write()
                    .unwrap_or_else(std::sync::PoisonError::into_inner),
                scene,
            );
            if !retired.iter().any(|entry| Arc::ptr_eq(entry, &old)) {
                retired.push(old);
            }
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

    pub(super) fn stash_uncovered(&self, point: PhysicalPoint) -> bool {
        // 메뉴가 표시된 뒤 다음 장면이 발행되기 전에도 메뉴의 누름은 제외한다.
        self.menus().iter().all(|menu| !menu.covers(point))
            && self
                .scene
                .try_read()
                .is_ok_and(|scene| scene.stash_uncovered(point))
    }

    pub(super) fn stash_press(
        &self,
        index: u16,
        modifiers: u8,
        cursor: impl FnOnce() -> Option<PhysicalPoint>,
    ) -> Option<(u64, StashKey, Option<PhysicalPoint>)> {
        if !matches!(index, 2..=6 | SPACE_SCAN | LEFT_ALT_SCAN) {
            return None;
        }
        let watch = self.stash_keys.try_read().ok()?;
        let keys = watch.as_ref()?;
        let id = keys.id;
        if (2..=6).contains(&index) {
            return Some((id, stash_key(keys, index, modifiers, None)?, None));
        }
        // 커서를 읽는 동안 잠금을 놓는다. 탭은 빌려서만 보고 훅에서 해제하지 않는다.
        drop(watch);
        let point = cursor()?;
        if !self.stash_uncovered(point) {
            return None;
        }
        let watch = self.stash_keys.try_read().ok()?;
        let keys = watch.as_ref().filter(|keys| keys.id == id)?;
        Some((
            id,
            stash_key(keys, index, modifiers, Some(point))?,
            Some(point),
        ))
    }

    pub(super) fn watch_stash_keys(&self, keys: Option<StashKeys>) {
        *self
            .stash_keys
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = keys;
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
pub(super) struct MenuRect {
    bounds: Option<PhysicalRect>,
    dismiss_outside: bool,
}

#[derive(Default)]
pub(super) struct MenuWatch {
    pub(super) requested: AtomicU64,
    pub(super) ready: AtomicU64,
    pub(super) failed: AtomicU64,
    id: AtomicU64,
    pub(super) rect: RwLock<MenuRect>,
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
        let mut current = self
            .rect
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let bounds = rect.into();
        *current = MenuRect {
            bounds,
            dismiss_outside: bounds.is_some(),
        };
        self.id.store(id, Ordering::SeqCst);
    }

    pub(super) fn update_rect(&self, id: u64, rect: PhysicalRect) {
        debug_assert_ne!(id, 0);
        let mut current = self
            .rect
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if self.id() == id {
            current.bounds = Some(rect);
        }
    }

    pub(super) fn deactivate_owner(&self, owner: u64) {
        debug_assert_ne!(owner, 0);
        let _ = self
            .id
            .compare_exchange(owner, 0, Ordering::SeqCst, Ordering::SeqCst);
    }

    #[cfg(test)]
    pub(super) fn deactivate(&self) {
        self.id.store(0, Ordering::SeqCst);
    }

    #[cfg(test)]
    pub(super) fn clear(&self) -> bool {
        self.deactivate();
        self.requested.swap(0, Ordering::AcqRel) != 0
    }

    pub(super) fn clear_owner(&self, owner: u64) -> bool {
        self.deactivate_owner(owner);
        self.requested
            .compare_exchange(owner, 0, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }

    /// 누르고 있는 맵 정보도 바깥 클릭과 무관하게 아래의 창고를 가린다.
    fn covers(&self, point: PhysicalPoint) -> bool {
        self.id() != 0
            && self.rect.try_read().map_or(true, |rect| {
                rect.bounds.is_some_and(|rect| rect.contains(point))
            })
    }

    pub(super) fn outside(&self, point: PhysicalPoint) -> Option<u64> {
        let rect = self.rect.try_read().ok()?;
        let id = self.id();
        (id != 0 && rect.dismiss_outside && !rect.bounds?.contains(point)).then_some(id)
    }
}

#[test]
fn stale_menu_close_preserves_new_owner_and_bounds() {
    let menu = MenuWatch::default();
    let old = 41;
    let new = 42;
    menu.prepare(old);
    menu.prepare(new);
    menu.activate(
        new,
        PhysicalRect {
            x: 10,
            y: 10,
            width: 30,
            height: 20,
        },
    );
    assert!(!menu.clear_owner(old));
    assert_eq!(menu.requested_id(), new);
    assert_eq!(menu.outside(PhysicalPoint { x: 0, y: 0 }), Some(new));
    assert!(menu.covers(PhysicalPoint { x: 15, y: 15 }));
    assert!(menu.clear_owner(new));
    assert!(!menu.is_requested());
    assert_eq!(menu.id(), 0);
}

#[test]
fn stale_deactivation_preserves_active_menu() {
    let menu = MenuWatch::default();
    menu.prepare(42);
    menu.activate(42, None);
    menu.deactivate_owner(41);
    assert_eq!(menu.id(), 42);
    menu.deactivate_owner(42);
    assert_eq!(menu.id(), 0);
    assert_eq!(menu.requested_id(), 42);
}

#[test]
fn closing_active_menu_keeps_next_preparation() {
    let menu = MenuWatch::default();
    menu.prepare(41);
    menu.activate(41, None);
    menu.prepare(42);
    assert!(!menu.clear_owner(41));
    assert_eq!(menu.id(), 0);
    assert_eq!(menu.requested_id(), 42);
    assert!(menu.clear_owner(42));
}
