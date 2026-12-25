use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use exile_core::geometry::PhysicalPoint;
use exile_core::input::{Bindings, OmniProfile};

use super::{DigitKeys, DigitTarget, OverlayEscapes, StashKeys, TextKeys};
use crate::PhysicalRect;
use exile_core::input::scene::Scene;

pub(super) struct Controls {
    pub(super) mode: AtomicU64,
    pub(super) omni_profile: AtomicU8,
    pub(super) digits: RwLock<Option<DigitKeys>>,
    pub(super) text: RwLock<Option<TextKeys>>,
    /// 게임 위에서 적고 있는 빠른 메모. 커서 자리와 상관없이 글쇠를 받는다. 0이면 없다.
    pub(super) quick_note: AtomicU64,
    pub(super) item_menu: MenuWatch,
    pub(super) escape_menu: MenuWatch,
    pub(super) gem_cut: AtomicU64,
    /// ESC로 닫는 오버레이. 0이면 없다.
    pub(super) overlay_escape: AtomicU64,
    /// 트리 도식, 아이템 메뉴, 휠 넘기기 중에도 ESC로 닫는 오버레이. 0이면 없다.
    pub(super) overlay_escape_over_menus: AtomicU64,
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
    pub(super) fn publish_digits(&self, keys: Option<DigitKeys>) {
        if *self.digits.read().expect("digits") != keys {
            *self.digits.write().expect("digits") = keys;
        }
    }

    /// 커서 조회는 잠금을 놓은 뒤에 한다. 쓰는 중이면 게임에 키를 넘긴다.
    pub(super) fn digits_at(
        &self,
        cursor: impl FnOnce() -> Option<PhysicalPoint>,
    ) -> Option<(u8, DigitTarget)> {
        let keys = (*self.digits.try_read().ok()?)?;
        (keys.count != 0
            && keys
                .region
                .is_none_or(|rect| cursor().is_some_and(|p| rect.contains(p))))
        .then_some((keys.count, keys.target))
    }

    pub(super) fn publish_text(&self, keys: Option<TextKeys>) {
        if *self.text.read().expect("text keys") != keys {
            *self.text.write().expect("text keys") = keys;
        }
    }

    /// 글쇠를 받을 검색칸의 ID. `digits_at`처럼 쓰는 중이거나 커서가 창 밖이면 게임에 넘긴다.
    pub(super) fn text_at(&self, cursor: impl FnOnce() -> Option<PhysicalPoint>) -> Option<u64> {
        let keys = (*self.text.try_read().ok()?)?;
        cursor()
            .is_some_and(|point| keys.region.contains(point))
            .then_some(keys.id)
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

    /// `escape_is_free`는 ESC를 먼저 받을 트리 도식이나 메뉴가 없다는 뜻이다.
    pub(super) fn overlay_escape_id(&self, escape_is_free: bool) -> u64 {
        if escape_is_free {
            self.overlay_escape.load(Ordering::Acquire)
        } else {
            self.overlay_escape_over_menus.load(Ordering::Acquire)
        }
    }

    pub(super) fn quick_note_id(&self) -> Option<u64> {
        Some(self.quick_note.load(Ordering::Acquire)).filter(|id| *id != 0)
    }

    pub(super) fn watch_quick_note(&self, id: Option<u64>) {
        self.quick_note.store(id.unwrap_or(0), Ordering::Release);
    }

    pub(super) fn stash_keys(&self) -> StashKeys {
        StashKeys::unpack(self.stash_keys.load(Ordering::Acquire))
    }

    pub(super) fn watch_stash_keys(&self, keys: StashKeys) {
        self.stash_keys.store(keys.pack(), Ordering::Release);
    }

    pub(super) fn watch_overlay_escape(&self, watch: OverlayEscapes) {
        let OverlayEscapes { top, over_menus } = watch;
        self.overlay_escape
            .store(top.unwrap_or(0), Ordering::Release);
        self.overlay_escape_over_menus
            .store(over_menus.unwrap_or(0), Ordering::Release);
    }

    pub(super) fn calibration_id(&self) -> u64 {
        self.calibration.load(Ordering::Acquire)
    }

    pub(super) fn watch_calibration(&self, id: Option<u64>) {
        self.calibration.store(id.unwrap_or(0), Ordering::Release);
    }

    pub(super) fn has_active_overlay_blocker(&self) -> bool {
        self.any_menu_active() || self.gem_cut_id() != 0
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
