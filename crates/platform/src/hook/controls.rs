use std::sync::RwLock;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};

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
}

impl Controls {
    pub(super) fn publish_digits(&self, count: u8, generation: u64) {
        assert!(generation <= u64::MAX >> 4);
        self.digits.store(
            (generation << 4) | u64::from(count.min(9)),
            Ordering::Release,
        );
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
