use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::{Mutex, RwLock};

use exile_core::geometry::PhysicalPoint;
use exile_core::input::{Bindings, OmniProfile};

use crate::{PhysicalRect, ScrollRegion};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct AcquireDigits {
    pub(super) count: u8,
    pub(super) generation: u64,
}

impl AcquireDigits {
    const COUNT_BITS: u32 = 4;
    const COUNT_MASK: u64 = (1 << Self::COUNT_BITS) - 1;

    fn pack(self) -> u64 {
        assert!(self.generation <= u64::MAX >> Self::COUNT_BITS);
        (self.generation << Self::COUNT_BITS) | u64::from(self.count.min(9))
    }

    fn unpack(value: u64) -> Self {
        Self {
            count: (value & Self::COUNT_MASK) as u8,
            generation: value >> Self::COUNT_BITS,
        }
    }
}

pub(super) struct Controls {
    pub(super) mode: AtomicU64,
    pub(super) omni_profile: AtomicU8,
    pub(super) digits: AtomicU64,
    pub(super) popup: RwLock<Option<ScrollRegion>>,
    pub(super) item_menu: MenuWatch,
    pub(super) escape_menu: MenuWatch,
    pub(super) gem_cut: AtomicU64,
    /// ESC로 닫는 오버레이(창고 시세). 0이면 없다.
    pub(super) overlay_escape: AtomicU64,
    pub(super) calibration: AtomicU64,
    pub(super) links_wheel_active: AtomicBool,
    pub(super) links_wheel: RwLock<Option<ScrollRegion>>,
    pub(super) digits_rect: RwLock<Option<PhysicalRect>>,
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
    pub(super) fn publish_digits(&self, count: u8, generation: u64, region: Option<PhysicalRect>) {
        let packed = AcquireDigits { count, generation }.pack();
        self.publish_with_region(region, || self.digits.store(packed, Ordering::Release));
    }

    pub(super) fn publish_with_region(&self, region: Option<PhysicalRect>, publish: impl FnOnce()) {
        let changed = *self.digits_rect.read().expect("digits rect") != region;
        if changed && region.is_some() {
            *self.digits_rect.write().expect("digits rect") = region;
        }
        publish();
        if changed && region.is_none() {
            *self.digits_rect.write().expect("digits rect") = None;
        }
    }

    pub(super) fn digits_cursor_allowed(
        &self,
        cursor: impl FnOnce() -> Option<PhysicalPoint>,
    ) -> bool {
        match self.digits_rect.try_read() {
            Ok(rect) => rect.is_none_or(|rect| cursor().is_some_and(|point| rect.contains(point))),
            Err(_) => false,
        }
    }

    pub(super) fn acquire_digits(&self) -> AcquireDigits {
        AcquireDigits::unpack(self.digits.load(Ordering::Acquire))
    }

    pub(super) fn set_popup(&self, popup: Option<ScrollRegion>) {
        if *self.popup.read().expect("popup rect") != popup {
            *self.popup.write().expect("popup rect") = popup;
        }
    }

    pub(super) fn popup_passes(
        &self,
        cache: &mut Option<ScrollRegion>,
        point: PhysicalPoint,
        click: bool,
    ) -> bool {
        if let Ok(popup) = self.popup.try_read() {
            *cache = *popup;
        }
        cache.is_some_and(|watch| (watch.scrollable || click) && watch.rect.contains(point))
    }

    pub(super) fn set_links_wheel(&self, watch: Option<ScrollRegion>) -> bool {
        let was_active = watch.is_none() && self.links_wheel_active.swap(false, Ordering::AcqRel);
        if *self.links_wheel.read().expect("links wheel") != watch {
            *self.links_wheel.write().expect("links wheel") = watch;
        }
        if watch.is_some() {
            !self.links_wheel_active.swap(true, Ordering::AcqRel)
        } else {
            was_active
        }
    }

    pub(super) fn links_wheel_active(&self) -> bool {
        self.links_wheel_active.load(Ordering::Acquire)
    }

    pub(super) fn links_wheel_passes(&self, point: PhysicalPoint) -> bool {
        let Ok(watch) = self.links_wheel.try_read() else {
            return true;
        };
        watch.is_none_or(|watch| watch.scrollable && watch.rect.contains(point))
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

    pub(super) fn overlay_escape_id(&self) -> u64 {
        self.overlay_escape.load(Ordering::Acquire)
    }

    pub(super) fn watch_overlay_escape(&self, id: Option<u64>) {
        self.overlay_escape
            .store(id.unwrap_or(0), Ordering::Release);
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
    pub(super) seq: AtomicU64,
    origin: AtomicU64,
    size: AtomicU64,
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

    pub(super) fn activate(&self, id: u64, rect: PhysicalRect) {
        debug_assert_ne!(id, 0);
        debug_assert_eq!(self.id(), 0);
        self.store_rect(rect);
        self.id.store(id, Ordering::SeqCst);
    }

    pub(super) fn update_rect(&self, id: u64, rect: PhysicalRect) {
        debug_assert_ne!(id, 0);
        debug_assert_eq!(self.id(), id);
        if self.id() == id {
            self.store_rect(rect);
        }
    }

    fn store_rect(&self, rect: PhysicalRect) {
        self.seq.fetch_add(1, Ordering::SeqCst);
        self.origin.store(
            u64::from(rect.x as u32) << 32 | u64::from(rect.y as u32),
            Ordering::SeqCst,
        );
        self.size.store(
            u64::from(rect.width) << 32 | u64::from(rect.height),
            Ordering::SeqCst,
        );
        self.seq.fetch_add(1, Ordering::SeqCst);
    }

    pub(super) fn clear(&self) -> bool {
        self.id.store(0, Ordering::SeqCst);
        self.requested.swap(0, Ordering::AcqRel) != 0
    }

    pub(super) fn outside(&self, point: PhysicalPoint) -> Option<u64> {
        let seq = self.seq.load(Ordering::SeqCst);
        if seq & 1 != 0 {
            return None;
        }
        let id = self.id();
        if id == 0 {
            return None;
        }
        let origin = self.origin.load(Ordering::SeqCst);
        let size = self.size.load(Ordering::SeqCst);
        if id != self.id() || seq != self.seq.load(Ordering::SeqCst) {
            return None;
        }
        let rect = PhysicalRect {
            x: (origin >> 32) as i32,
            y: origin as i32,
            width: (size >> 32) as u32,
            height: size as u32,
        };
        (!rect.contains(point)).then_some(id)
    }
}

#[cfg(test)]
mod digit_tests {
    use super::AcquireDigits;

    #[test]
    fn packed_digits_preserve_generation_and_cap_count() {
        for generation in [0, 1, 73, u64::MAX >> AcquireDigits::COUNT_BITS] {
            for count in 0..=u8::MAX {
                let digits = AcquireDigits { count, generation };
                assert_eq!(
                    AcquireDigits::unpack(digits.pack()),
                    AcquireDigits {
                        count: count.min(9),
                        generation
                    }
                );
            }
        }
    }

    #[test]
    #[should_panic]
    fn generation_must_fit_above_count() {
        AcquireDigits {
            count: 0,
            generation: (u64::MAX >> AcquireDigits::COUNT_BITS) + 1,
        }
        .pack();
    }
}
