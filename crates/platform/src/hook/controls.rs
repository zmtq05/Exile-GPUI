use std::sync::RwLock;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};

use exile_core::geometry::PhysicalPoint;
use exile_core::input::OmniProfile;

use crate::PhysicalRect;

pub(super) struct Controls {
    pub(super) mode: AtomicU64,
    pub(super) omni_profile: AtomicU8,
    pub(super) digits: AtomicU64,
    pub(super) popup: RwLock<Option<(PhysicalRect, bool)>>,
    pub(super) item_menu: MenuWatch,
    pub(super) escape_menu: MenuWatch,
    pub(super) gem_cut: AtomicU64,
    pub(super) calibration: AtomicU64,
    /// 다중 세트 젬 링크가 보이는 동안 켠다. 모드 동기화가 잠금 없이 읽는다.
    pub(super) links_wheel_active: AtomicBool,
    /// `Some((창 영역, 본문 스크롤 가능))`.
    pub(super) links_wheel: RwLock<Option<(PhysicalRect, bool)>>,
    /// 숫자 키를 빌린 창 영역. 있으면 커서가 이 안에 있을 때만 숫자 키를 가로챈다.
    pub(super) digits_rect: RwLock<Option<PhysicalRect>>,
    /// 가이드 캠페인 타이머 위 왼쪽 클릭을 가로채는 동안 켠다. 모드 동기화가 잠금 없이 읽는다.
    pub(super) guide_click_active: AtomicBool,
    /// 가이드 캠페인 타이머의 화면 영역.
    pub(super) guide_click: RwLock<Option<PhysicalRect>>,
}

impl Controls {
    pub(super) fn publish_digits(&self, count: u8, generation: u64) {
        assert!(generation <= u64::MAX >> 4);
        self.digits.store(
            (generation << 4) | u64::from(count.min(9)),
            Ordering::Release,
        );
    }

    pub(super) fn set_digits_rect(&self, rect: Option<PhysicalRect>) {
        *self.digits_rect.write().expect("digits rect") = rect;
    }

    /// 숫자 키 영역이 없거나 커서가 그 안에 있으면 true. 잠금을 얻지 못하거나
    /// 커서를 읽지 못하면 키를 게임에 넘기도록 false다.
    pub(super) fn digits_cursor_allowed(
        &self,
        cursor: impl FnOnce() -> Option<PhysicalPoint>,
    ) -> bool {
        match self.digits_rect.try_read() {
            Ok(rect) => rect.is_none_or(|rect| cursor().is_some_and(|point| rect.contains(point))),
            Err(_) => false,
        }
    }

    /// `publish_digits`가 묶은 (개수, 세대)를 푼다.
    pub(super) fn acquire_digits(&self) -> (u8, u64) {
        let digits = self.digits.load(Ordering::Acquire);
        ((digits & 15) as u8, digits >> 4)
    }

    pub(super) fn set_popup(&self, popup: Option<(PhysicalRect, bool)>) {
        if *self.popup.read().expect("popup rect") != popup {
            *self.popup.write().expect("popup rect") = popup;
        }
    }

    /// 휠은 넘치는 팝업 위에서만, 왼쪽 클릭은 팝업 위면 항상 게임에 넘긴다.
    /// 잠금을 얻지 못하면 훅 스레드가 마지막으로 본 `cache`로 판정한다.
    pub(super) fn popup_passes(
        &self,
        cache: &mut Option<(PhysicalRect, bool)>,
        point: PhysicalPoint,
        click: bool,
    ) -> bool {
        if let Ok(popup) = self.popup.try_read() {
            *cache = *popup;
        }
        cache.is_some_and(|(rect, overflow)| (overflow || click) && rect.contains(point))
    }

    /// 젬 링크 휠 감시를 갱신하고 켜짐/꺼짐이 바뀌었는지 돌려준다.
    pub(super) fn set_links_wheel(&self, watch: Option<(PhysicalRect, bool)>) -> bool {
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

    /// 본문이 스크롤되는 젬 링크 창 위의 휠은 창이 직접 받도록 넘긴다.
    /// 감시를 바꾸는 중이라 잠금을 얻지 못하면 낡은 `cache`로 소비하지 않고 넘긴다.
    pub(super) fn links_wheel_passes(
        &self,
        cache: &mut Option<(PhysicalRect, bool)>,
        point: PhysicalPoint,
    ) -> bool {
        let Ok(watch) = self.links_wheel.try_read() else {
            return true;
        };
        *cache = *watch;
        // The callback may have read the active flag before close cleared it.
        cache.is_none_or(|(rect, scrollable)| scrollable && rect.contains(point))
    }

    /// 가이드 타이머 감시를 갱신하고 켜짐/꺼짐이 바뀌었는지 돌려준다.
    pub(super) fn set_guide_click(&self, rect: Option<PhysicalRect>) -> bool {
        if *self.guide_click.read().expect("guide click") != rect {
            *self.guide_click.write().expect("guide click") = rect;
        }
        self.guide_click_active
            .swap(rect.is_some(), Ordering::AcqRel)
            != rect.is_some()
    }

    pub(super) fn guide_click_active(&self) -> bool {
        self.guide_click_active.load(Ordering::Acquire)
    }

    /// 왼쪽 클릭이 가이드 타이머 위인지. 감시를 바꾸는 중이라 잠금을 얻지 못하면
    /// 클릭을 게임에 넘기도록 false다.
    pub(super) fn guide_click_hit(&self, point: PhysicalPoint) -> bool {
        self.guide_click
            .try_read()
            .is_ok_and(|rect| rect.is_some_and(|rect| rect.contains(point)))
    }

    pub(super) fn menus(&self) -> [&MenuWatch; 2] {
        [&self.item_menu, &self.escape_menu]
    }

    /// 마우스 훅 설치를 요청한 메뉴가 있다.
    pub(super) fn any_menu_requested(&self) -> bool {
        self.menus().into_iter().any(MenuWatch::is_requested)
    }

    /// 화면에 보이며 바깥 클릭을 관찰 중인 메뉴가 있다.
    pub(super) fn any_menu_active(&self) -> bool {
        self.menus().into_iter().any(|menu| menu.id() != 0)
    }

    /// 마우스 훅을 해제하면 설치 완료 표시를 지운다.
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

    pub(super) fn calibration_id(&self) -> u64 {
        self.calibration.load(Ordering::Acquire)
    }

    pub(super) fn watch_calibration(&self, id: Option<u64>) {
        self.calibration.store(id.unwrap_or(0), Ordering::Release);
    }

    /// 메뉴나 젬 세공 패널이 ESC를 먼저 가져가므로 길게 누르기를 열지 않는다.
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

    /// 훅 스레드가 마우스 훅 설치 결과를 알린다.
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
