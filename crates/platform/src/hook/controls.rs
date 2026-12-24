use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::{Mutex, RwLock};

use exile_core::geometry::PhysicalPoint;
use exile_core::input::{Bindings, OmniProfile};

use super::{DigitKeys, DigitTarget, OverlayEscapes, StashKeys, TextKeys};
use crate::{PhysicalRect, ScrollRegion};

pub(super) struct Controls {
    pub(super) mode: AtomicU64,
    pub(super) omni_profile: AtomicU8,
    pub(super) digits: RwLock<Option<DigitKeys>>,
    pub(super) text: RwLock<Option<TextKeys>>,
    /// 게임 위에서 적고 있는 빠른 메모. 커서 자리와 상관없이 글쇠를 받는다. 0이면 없다.
    pub(super) quick_note: AtomicU64,
    pub(super) popup: RwLock<Option<ScrollRegion>>,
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
    pub(super) links_wheel_active: AtomicBool,
    pub(super) links_wheel: RwLock<Option<ScrollRegion>>,
    /// 세트 수와 상관없이 보이는 젬 링크 창의 화면 영역. 뒤의 메모가 휠을 가져가지 않게 한다.
    pub(super) links_cover: RwLock<Option<PhysicalRect>>,
    /// 열린 에센스 표의 화면 영역. 표가 스크롤할 휠을 뒤의 메모가 가져가지 않게 한다.
    pub(super) essence_cover: RwLock<Option<PhysicalRect>>,
    pub(super) notepad_wheel_active: AtomicBool,
    /// 페이지가 여럿인 고정 메모마다 그 메모가 차지한 화면 영역과, 메모 앞에 보이는 창들의 영역.
    pub(super) notepad_wheel: RwLock<(Vec<PhysicalRect>, Vec<PhysicalRect>)>,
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

    pub(super) fn set_links_cover(&self, rect: Option<PhysicalRect>) {
        if *self.links_cover.read().expect("links cover") != rect {
            *self.links_cover.write().expect("links cover") = rect;
        }
    }

    pub(super) fn set_essence_cover(&self, rect: Option<PhysicalRect>) {
        if *self.essence_cover.read().expect("essence cover") != rect {
            *self.essence_cover.write().expect("essence cover") = rect;
        }
    }

    /// 젬 링크 창이나 에센스 표가 떠 있고 그 창 안이면 앞에 있는 창이 휠을 받는다.
    /// 세트가 하나인 창도 스크롤하거나 게임에 넘겨야 하므로 메모가 가져가지 않는다.
    pub(super) fn links_wheel_covers(&self, point: PhysicalPoint) -> bool {
        let watched = self.links_wheel_active()
            && self
                .links_wheel
                .try_read()
                .is_ok_and(|watch| watch.is_some_and(|watch| watch.rect.contains(point)));
        // 읽기 잠금을 못 얻으면 메모 페이지를 넘기지 않는 쪽이 안전하다.
        let covers = |cover: &RwLock<Option<PhysicalRect>>| {
            cover
                .try_read()
                .map_or(true, |cover| cover.is_some_and(|rect| rect.contains(point)))
        };
        watched || covers(&self.links_cover) || covers(&self.essence_cover)
    }

    pub(super) fn set_notepad_wheel(
        &self,
        pages: Vec<PhysicalRect>,
        covers: Vec<PhysicalRect>,
    ) -> bool {
        if pages.is_empty() {
            let was_active = self.notepad_wheel_active.swap(false, Ordering::AcqRel);
            *self.notepad_wheel.write().expect("notepad wheel") = Default::default();
            return was_active;
        }
        let watch = (pages, covers);
        if *self.notepad_wheel.read().expect("notepad wheel") != watch {
            *self.notepad_wheel.write().expect("notepad wheel") = watch;
        }
        !self.notepad_wheel_active.swap(true, Ordering::AcqRel)
    }

    pub(super) fn notepad_wheel_active(&self) -> bool {
        self.notepad_wheel_active.load(Ordering::Acquire)
    }

    /// 휠이 넘길 고정 메모의 순번. 앞 창에 가렸거나 잠겨 있으면 메모가 가져가지 않는다.
    pub(super) fn notepad_wheel_target(&self, point: PhysicalPoint) -> Option<usize> {
        let watch = self.notepad_wheel.try_read().ok()?;
        let (pages, covers) = &*watch;
        if covers.iter().any(|rect| rect.contains(point)) {
            return None;
        }
        pages.iter().position(|rect| rect.contains(point))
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

    fn hit_test(&self, point: PhysicalPoint) -> Option<(u64, bool)> {
        let rect = self.rect.try_read().ok()?;
        let id = self.id();
        (id != 0).then_some((id, rect.as_ref()?.contains(point)))
    }

    pub(super) fn outside(&self, point: PhysicalPoint) -> Option<u64> {
        let (id, inside) = self.hit_test(point)?;
        (!inside).then_some(id)
    }

    pub(super) fn contains(&self, point: PhysicalPoint) -> bool {
        matches!(self.hit_test(point), Some((_, true)))
    }
}
