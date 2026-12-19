//! 키보드 훅 판정기. Win32 호출이 없는 순수 로직이며 `on_key`·`on_deadline`·`next_deadline`은 할당하지 않는다.

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, AtomicU32, Ordering};

use exile_core::input::{
    Action, ActionKey, ActionPhase, Binding, BindingKind, Bindings, KEYS, KeyMachine,
    MODIFIER_SETS, Mode, OmniProfile, RawKey,
};
use exile_core::settings::Modifiers;

use super::wheel::{MouseButton, MouseEvent};

pub(super) const ESC_SCAN: u16 = 0x01;
const ESC_HOLD_MS: u32 = 250;

pub(super) enum EscapeEffect {
    None,
    InvalidateTree,
    SkipModifiedReplay,
    Open,
    Dismiss,
}

/// 창고 시세가 북마크에 쓰는 키(상류 `Stash_Hotkeys`). `id`가 0이면 아무 키도 보지 않는다.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StashKeys {
    pub id: u64,
    /// Shift나 Ctrl과 함께 누른 1~5로 북마크 묶음을 고른다.
    pub sets: bool,
    /// 커서가 아이템 칸 위에 있다. Space는 막아 +1, 왼쪽 Alt는 게임에 넘기며 -1로 알린다.
    pub item: bool,
}

impl StashKeys {
    pub(crate) fn pack(self) -> u64 {
        assert!(self.id <= u64::MAX >> 2);
        (self.id << 2) | u64::from(self.sets) | (u64::from(self.item) << 1)
    }

    pub(crate) fn unpack(value: u64) -> Self {
        Self {
            id: value >> 2,
            sets: value & 1 != 0,
            item: value & 2 != 0,
        }
    }
}

/// Space와 왼쪽 Alt의 스캔 코드.
pub const SPACE_SCAN: u16 = 0x39;
pub const LEFT_ALT_SCAN: u16 = 0x38;

/// 상류 `Stash_Hotkeys`의 키 판단. 숫자 `1`~`5`(스캔 2~6)는 Shift나 Ctrl만 함께 눌렸을 때,
/// Space는 수정키 없이, 왼쪽 Alt는 언제나 커서가 아이템 칸 위일 때만 본다.
pub fn stash_key(keys: StashKeys, index: u16, modifiers: u8) -> Option<StashKey> {
    use exile_core::settings::Modifiers;
    if keys.id == 0 {
        return None;
    }
    let shift_or_ctrl = modifiers != 0 && modifiers & !(Modifiers::SHIFT | Modifiers::CTRL) == 0;
    match index {
        2..=6 if keys.sets && shift_or_ctrl => Some(StashKey::Bookmark(index as u8 - 1)),
        SPACE_SCAN if keys.item && modifiers == 0 => Some(StashKey::Add),
        LEFT_ALT_SCAN if keys.item => Some(StashKey::Remove),
        _ => None,
    }
}

/// 창고 시세 북마크 키 하나.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StashKey {
    /// Shift나 Ctrl과 함께 누른 1~5. 1부터 센다.
    Bookmark(u8),
    /// Space: 커서 아래 아이템 +1.
    Add,
    /// 왼쪽 Alt: 커서 아래 아이템 -1.
    Remove,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HookEvent {
    /// 키의 Win32 타임스탬프, 또는 훅이 길게 누름을 판정한 시각.
    Action {
        action: Action,
        at: u32,
    },
    AcquireDigit {
        row: u8,
        generation: u64,
    },
    /// 관찰한 입력은 게임으로 통과시키며, ID는 입력 당시 보이던 메뉴의 것이다.
    DismissItemMenu {
        id: u64,
    },
    EscapeLongPress,
    Calibration {
        id: u64,
        key: CalibrationKey,
    },
    DismissEscapeMenu {
        id: u64,
    },
    GemCutEscape {
        id: u64,
    },
    OverlayEscape {
        id: u64,
    },
    /// `cursor`는 Space와 왼쪽 Alt를 누른 때의 커서(화면 물리 좌표)다. 처리할 때가 아니라
    /// 누른 때의 칸을 고르려고 함께 보낸다.
    StashKey {
        id: u64,
        key: StashKey,
        cursor: Option<exile_core::geometry::PhysicalPoint>,
    },
    GemCutAlt {
        id: u64,
        held: bool,
    },
    Foreground(bool),
    Mouse(MouseEvent),
    ModeEnded(EndedMode),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalibrationKey {
    Adjust { x: i32, y: i32, resize: bool },
    Save,
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndedMode {
    Tree,
    /// 이 세대까지 종료됐다. 큐 포화 중에는 가장 최근 종료로 합쳐질 수 있다.
    Wheel {
        epoch: u32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyEvent {
    pub index: u16,
    pub pressed: bool,
    pub time: u32,
    pub injected: bool,
    pub ours: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InputRecord {
    pub time: u32,
    pub index: u16,
    pub pressed: bool,
    pub injected: bool,
    pub consumed: bool,
    pub action: Option<Action>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReplayTap {
    pub scan: u16,
    pub modifiers: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Verdict {
    pub consume: bool,
    pub(super) ends_mode: bool,
    pub action: Option<Action>,
    /// 기한 알림보다 긴 뗌이 먼저 도착하면 열고 바로 닫는다.
    pub trailing_action: Option<Action>,
    pub replay_tap: Option<ReplayTap>,
    pub acquire_digit: Option<(u8, u64)>,
    pub record: InputRecord,
}

#[derive(Default)]
pub struct HookStats {
    /// Last keyboard callback, used by the keyboard watchdog.
    pub last_event_ms: AtomicU32,
    pub overflow: AtomicU32,
    pub passthrough: AtomicU32,
    pub reinstalls: AtomicU32,
    pub last_install_error: AtomicU32,
    /// 비트 0은 마우스 훅 설치, 비트 1은 휠 게이트 활성 상태다.
    pub mouse_state: AtomicU8,
}

/// 훅 콜백에서 쓰므로 기다리지 않는다. 가득 차면 버리고 `overflow`를 올린다.
pub fn emit(tx: &async_channel::Sender<HookEvent>, ev: HookEvent, stats: &HookStats) -> bool {
    if tx.try_send(ev).is_err() {
        stats.overflow.fetch_add(1, Ordering::Relaxed);
        return false;
    }
    true
}

#[derive(Default, PartialEq, Eq)]
enum ForegroundRetry {
    #[default]
    None,
    Lost,
    Restore,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Completion {
    Tree,
    Wheel,
    Drag,
    TreeHide,
    TreeHold(u8),
    TreeOverview,
    GemCutAlt,
    OmniHold,
    OmniRelease,
}

impl Completion {
    fn of(event: HookEvent) -> Option<Self> {
        match event {
            HookEvent::ModeEnded(EndedMode::Tree) => Some(Self::Tree),
            HookEvent::ModeEnded(EndedMode::Wheel { .. }) => Some(Self::Wheel),
            HookEvent::Mouse(MouseEvent::Button {
                button: MouseButton::Right,
                down: false,
                ..
            }) => Some(Self::Drag),
            HookEvent::Action {
                action:
                    Action {
                        key: ActionKey::TreeHide,
                        ..
                    },
                ..
            } => Some(Self::TreeHide),
            HookEvent::Action {
                action:
                    Action {
                        key: ActionKey::TreeAscendancy(row @ 1..=4),
                        phase: ActionPhase::Release,
                    },
                ..
            } => Some(Self::TreeHold(row)),
            HookEvent::Action {
                action:
                    Action {
                        key: ActionKey::TreeOverview,
                        phase: ActionPhase::Release,
                    },
                ..
            } => Some(Self::TreeOverview),
            HookEvent::GemCutAlt { .. } => Some(Self::GemCutAlt),
            HookEvent::Action {
                action:
                    Action {
                        key: ActionKey::Omni,
                        phase: ActionPhase::Short | ActionPhase::Long,
                    },
                ..
            } => Some(Self::OmniHold),
            HookEvent::Action {
                action:
                    Action {
                        key: ActionKey::Omni,
                        phase: ActionPhase::Release,
                    },
                ..
            } => Some(Self::OmniRelease),
            _ => None,
        }
    }
}

const MODE_AND_DRAG_ENDINGS: usize = 3;
const TREE_HIDE_RELEASES: usize = 2;
const ASCENDANCY_RELEASES: usize = 4;
const OVERVIEW_RELEASES: usize = 1;
const GEM_CUT_ALT_SLOTS: usize = 1;
/// 소비한 Omni 누름 하나의 판정(Short·Long)과 Release. 새 Omni 누름은 대기 중인
/// 이벤트를 모두 보낸 뒤에만 소비하므로 두 누름의 종료가 함께 쌓이지 않는다.
const OMNI_ENDINGS: usize = 2;
const RETRY_SLOTS: usize = MODE_AND_DRAG_ENDINGS
    + TREE_HIDE_RELEASES
    + ASCENDANCY_RELEASES
    + OVERVIEW_RELEASES
    + GEM_CUT_ALT_SLOTS
    + OMNI_ENDINGS;

#[derive(Default)]
pub(super) struct EventRetry {
    foreground: ForegroundRetry,
    completions: [Option<HookEvent>; RETRY_SLOTS],
}

impl EventRetry {
    pub(super) fn emit_tree_alt(
        &mut self,
        tx: &async_channel::Sender<HookEvent>,
        event: HookEvent,
        stats: &HookStats,
        game: bool,
    ) -> bool {
        self.discard_completion(Completion::TreeHide);
        self.emit(tx, event, stats, game)
    }

    pub(super) fn foreground_pending(&self) -> bool {
        self.foreground != ForegroundRetry::None
    }

    pub(super) fn accepts_input(
        &mut self,
        tx: &async_channel::Sender<HookEvent>,
        stats: &HookStats,
        game: bool,
    ) -> bool {
        let ready = self.flush(tx, game) && !tx.is_full();
        if !ready {
            stats.passthrough.fetch_add(1, Ordering::Relaxed);
        }
        ready
    }

    pub(super) fn flush(&mut self, tx: &async_channel::Sender<HookEvent>, game: bool) -> bool {
        if !self.flush_foreground(tx, game) {
            return false;
        }
        while let Some(event) = self.completions[0] {
            if tx.try_send(event).is_err() {
                return false;
            }
            self.completions.rotate_left(1);
            self.completions[RETRY_SLOTS - 1] = None;
        }
        true
    }

    fn flush_foreground(&mut self, tx: &async_channel::Sender<HookEvent>, game: bool) -> bool {
        if self.foreground == ForegroundRetry::Lost {
            if tx.try_send(HookEvent::Foreground(false)).is_err() {
                return false;
            }
            self.foreground = ForegroundRetry::Restore;
        }
        if self.foreground == ForegroundRetry::Restore {
            if game && tx.try_send(HookEvent::Foreground(true)).is_err() {
                return false;
            }
            self.foreground = ForegroundRetry::None;
        }
        true
    }

    fn discard_completion(&mut self, kind: Completion) {
        if let Some(index) = self
            .completions
            .iter()
            .position(|old| old.and_then(Completion::of) == Some(kind))
        {
            self.completions[index..].rotate_left(1);
            self.completions[RETRY_SLOTS - 1] = None;
        }
    }

    pub(super) fn emit(
        &mut self,
        tx: &async_channel::Sender<HookEvent>,
        event: HookEvent,
        stats: &HookStats,
        game: bool,
    ) -> bool {
        if let HookEvent::Foreground(on) = event {
            if self.foreground_pending() {
                return self.flush_foreground(tx, game);
            }
            let sent = emit(tx, event, stats);
            if !sent {
                self.foreground = if on {
                    ForegroundRetry::Restore
                } else {
                    ForegroundRetry::Lost
                };
            }
            return sent;
        }

        let kind = Completion::of(event);
        if kind == Some(Completion::GemCutAlt) {
            self.discard_completion(Completion::GemCutAlt);
        }
        let sent = if self.flush(tx, game) {
            emit(tx, event, stats)
        } else {
            stats.overflow.fetch_add(1, Ordering::Relaxed);
            false
        };
        if !sent && let Some(kind) = kind {
            if !matches!(kind, Completion::TreeHide | Completion::GemCutAlt) {
                self.discard_completion(kind);
            }
            *self
                .completions
                .iter_mut()
                .find(|slot| slot.is_none())
                .expect("대기 중인 유형별 최대 이벤트 수 이내") = Some(event);
        }
        sent
    }
}

#[derive(Clone, Copy)]
struct ModifierKey {
    index: u16,
    bit: u8,
    side: u8,
}

const MODIFIER_KEYS: [ModifierKey; 8] = [
    ModifierKey {
        index: 0x1D,
        bit: 1,
        side: 1,
    },
    ModifierKey {
        index: 0x11D,
        bit: 1,
        side: 2,
    },
    ModifierKey {
        index: 0x2A,
        bit: 2,
        side: 1,
    },
    ModifierKey {
        index: 0x36,
        bit: 2,
        side: 2,
    },
    ModifierKey {
        index: 0x38,
        bit: 4,
        side: 1,
    },
    ModifierKey {
        index: 0x138,
        bit: 4,
        side: 2,
    },
    ModifierKey {
        index: 0x15B,
        bit: 8,
        side: 1,
    },
    ModifierKey {
        index: 0x15C,
        bit: 8,
        side: 2,
    },
];

fn bit_slot(bit: u8) -> usize {
    bit.trailing_zeros() as usize
}

pub(super) fn modifier_bits_from_sides(sides: [u8; 4]) -> u8 {
    let mut bits = 0;
    for (slot, held) in sides.into_iter().enumerate() {
        if held != 0 {
            bits |= 1 << slot;
        }
    }
    bits
}

struct EscapeHold {
    deadline: u32,
    modified: bool,
}

pub struct Dispatcher {
    pub(super) guide_hint_hold_ms: Arc<AtomicU32>,
    tables: [Bindings; 3],
    /// 표를 만들 때 쓴 길게 누르기·Omni·그림 힌트 시간.
    timing: [u32; 3],
    acquire_digits: (u8, u64),
    escape_hold: Option<EscapeHold>,
    escape_opens_widget: bool,
    omni_machine: KeyMachine,
    machines: Vec<(ActionKey, KeyMachine)>,
    sides: [u8; 4],
    tree_alt_held: bool,
    latched: Box<[Option<(Binding, u8)>; KEYS]>,
    blocked: Box<[bool; KEYS]>,
    passed: Box<[bool; KEYS]>,
}

fn machines_for(
    tables: &[Bindings; 3],
    long_press_ms: u32,
    omni_long_press_ms: u32,
    guide_hint_hold_ms: u32,
) -> (Vec<(ActionKey, KeyMachine)>, bool) {
    let mut machines: Vec<(ActionKey, KeyMachine)> = Vec::new();
    for table in tables {
        for index in 0..KEYS as u16 {
            for modifiers in 0..MODIFIER_SETS as u8 {
                let Some(b) = table.get(index, modifiers) else {
                    continue;
                };
                if !matches!(b.kind, BindingKind::ShortLong | BindingKind::HoldTap)
                    || b.action == ActionKey::Omni
                    || machines.iter().any(|(k, _)| *k == b.action)
                {
                    continue;
                }
                let timeout = match (b.kind, b.action) {
                    (BindingKind::HoldTap, _) => guide_hint_hold_ms,
                    (_, ActionKey::FastTravel | ActionKey::CustomMacros) => omni_long_press_ms,
                    _ => long_press_ms,
                };
                machines.push((b.action, KeyMachine::new(b.action, timeout)));
            }
        }
    }
    let escape_opens_widget = !(0..KEYS as u16).any(|index| {
        (0..MODIFIER_SETS as u8).any(|modifiers| {
            tables[Mode::Default as usize]
                .get(index, modifiers)
                .is_some_and(|b| b.action == ActionKey::MenuWidget)
        })
    });
    (machines, escape_opens_widget)
}

impl Dispatcher {
    pub fn new(
        tables: [Bindings; 3],
        long_press_ms: u32,
        omni_long_press_ms: u32,
        guide_hint_hold_ms: u32,
    ) -> Self {
        let (machines, escape_opens_widget) = machines_for(
            &tables,
            long_press_ms,
            omni_long_press_ms,
            guide_hint_hold_ms,
        );
        Dispatcher {
            guide_hint_hold_ms: Arc::new(AtomicU32::new(guide_hint_hold_ms)),
            tables,
            timing: [long_press_ms, omni_long_press_ms, guide_hint_hold_ms],
            acquire_digits: (0, 0),
            escape_hold: None,
            escape_opens_widget,
            omni_machine: KeyMachine::new(ActionKey::Omni, omni_long_press_ms),
            machines,
            sides: [0; 4],
            tree_alt_held: false,
            latched: Box::new([None; KEYS]),
            blocked: Box::new([false; KEYS]),
            passed: Box::new([false; KEYS]),
        }
    }

    /// 표나 판정 시간이 지금과 다른지.
    pub fn bindings_differ(
        &self,
        tables: &[Bindings; 3],
        long_press_ms: u32,
        omni_long_press_ms: u32,
        guide_hint_hold_ms: u32,
    ) -> bool {
        self.tables != *tables
            || self.timing != [long_press_ms, omni_long_press_ms, guide_hint_hold_ms]
    }

    /// 저장한 단축키·시간으로 바꾼다. 진행 중인 시간 판정은 취소한다.
    /// 눌린 키는 누를 때의 배정으로 뗀다. 새 표에 그 동작의 판정기가 없으면
    /// 누를 때 막은 키의 떼기도 막기만 한다.
    pub fn replace_bindings(
        &mut self,
        tables: [Bindings; 3],
        long_press_ms: u32,
        omni_long_press_ms: u32,
        guide_hint_hold_ms: u32,
    ) {
        let (machines, escape_opens_widget) = machines_for(
            &tables,
            long_press_ms,
            omni_long_press_ms,
            guide_hint_hold_ms,
        );
        self.reset();
        self.tables = tables;
        self.timing = [long_press_ms, omni_long_press_ms, guide_hint_hold_ms];
        self.machines = machines;
        self.escape_opens_widget = escape_opens_widget;
        self.omni_machine = KeyMachine::new(ActionKey::Omni, omni_long_press_ms);
        self.guide_hint_hold_ms
            .store(guide_hint_hold_ms, Ordering::Relaxed);
        for slot in 0..KEYS {
            let orphaned = self.latched[slot].is_some_and(|(binding, _)| {
                matches!(binding.kind, BindingKind::ShortLong | BindingKind::HoldTap)
                    && binding.action != ActionKey::Omni
                    && !self.machines.iter().any(|(key, _)| *key == binding.action)
            });
            if orphaned {
                self.latched[slot] = None;
            }
        }
    }

    pub fn set_acquire_digits(&mut self, count: u8, generation: u64) {
        self.acquire_digits = (count.min(9), generation);
    }

    pub(super) fn sync_modifiers(&mut self, sides: [u8; 4]) {
        self.sides = sides;
    }

    pub(super) fn modifier_bits(&self) -> u8 {
        modifier_bits_from_sides(self.sides)
    }

    pub(super) fn tree_alt_state(&mut self) -> Action {
        self.tree_alt_held = self.modifier_bits() & Modifiers::ALT != 0;
        Action {
            key: ActionKey::TreeHide,
            phase: if self.tree_alt_held {
                ActionPhase::Press
            } else {
                ActionPhase::Release
            },
        }
    }

    pub(super) fn new_tree_close_key(&self, index: u16) -> bool {
        let slot = usize::from(index);
        slot < KEYS
            && !self.passed[slot]
            && !self.blocked[slot]
            && self.latched[slot].is_none()
            && self.tables[Mode::Tree as usize]
                .get(index, self.modifier_bits())
                .is_some_and(|b| b.action == ActionKey::TreeClose)
    }

    fn machine(&mut self, key: ActionKey) -> Option<&mut KeyMachine> {
        if key == ActionKey::Omni {
            return Some(&mut self.omni_machine);
        }
        self.machines
            .iter_mut()
            .find(|(k, _)| *k == key)
            .map(|(_, m)| m)
    }

    fn feed(&mut self, binding: Binding, pressed: bool, time: u32) -> Option<Action> {
        match binding.kind {
            BindingKind::ShortLong | BindingKind::HoldTap => {
                let raw = if pressed { RawKey::Down } else { RawKey::Up };
                let machine = self.machine(binding.action)?;
                // 길게 누름이 이미 나간 Omni는 떼기도 알린다. 누르는 동안만 보이는
                // 에센스 표(상류 `omni-key.ahk:62`)가 마을·은신처에서도 닫혀야 한다.
                if !pressed && binding.action == ActionKey::Omni && machine.is_hold_open() {
                    machine.reset();
                    return Some(Action {
                        key: ActionKey::Omni,
                        phase: ActionPhase::Release,
                    });
                }
                let result = machine.on_event(raw, time);
                if pressed && binding.action == ActionKey::Omni {
                    Some(Action {
                        key: ActionKey::Omni,
                        phase: ActionPhase::Pending,
                    })
                } else {
                    result
                }
            }
            BindingKind::PressRelease | BindingKind::Observe => Some(Action {
                key: binding.action,
                phase: if pressed {
                    ActionPhase::Press
                } else {
                    ActionPhase::Release
                },
            }),
        }
    }

    fn verdict(ev: KeyEvent, consume: bool, action: Option<Action>) -> Option<Verdict> {
        Some(Verdict {
            consume,
            ends_mode: false,
            action,
            trailing_action: None,
            replay_tap: None,
            acquire_digit: None,
            record: InputRecord {
                time: ev.time,
                index: ev.index,
                pressed: ev.pressed,
                injected: ev.injected,
                consumed: consume,
                action,
            },
        })
    }

    pub(super) fn widget_escape(
        &mut self,
        ev: KeyEvent,
        game: bool,
        default_without_item_menu: bool,
        widget_open: bool,
        accepts_input: impl FnOnce() -> bool,
    ) -> Option<(Verdict, EscapeEffect)> {
        let slot = usize::from(ESC_SCAN);
        let can_open =
            game && default_without_item_menu && !widget_open && self.escape_opens_widget;
        let mut replay_tap = None;
        let effect = if !ev.pressed {
            let hold = self.escape_hold.take()?;
            self.blocked[slot] = false;
            if !can_open {
                EscapeEffect::None
            } else if (ev.time.wrapping_sub(hold.deadline) as i32) < 0 {
                if hold.modified {
                    EscapeEffect::SkipModifiedReplay
                } else {
                    replay_tap = Some(ReplayTap {
                        scan: ev.index,
                        modifiers: 0,
                    });
                    EscapeEffect::None
                }
            } else {
                EscapeEffect::Open
            }
        } else {
            if !game
                || (!widget_open && !can_open)
                || self.modifier_bits() != 0
                || self.passed[slot]
                || self.blocked[slot]
                || self.latched[slot].is_some()
            {
                return None;
            }
            if !accepts_input() {
                self.passed[slot] = true;
                let effect = if can_open {
                    EscapeEffect::InvalidateTree
                } else {
                    EscapeEffect::None
                };
                return Self::verdict(ev, false, None).map(|verdict| (verdict, effect));
            }
            self.blocked[slot] = true;
            if widget_open {
                EscapeEffect::Dismiss
            } else {
                self.escape_hold = Some(EscapeHold {
                    deadline: ev.time.wrapping_add(ESC_HOLD_MS),
                    modified: false,
                });
                EscapeEffect::InvalidateTree
            }
        };
        Self::verdict(ev, true, None).map(|mut verdict| {
            verdict.replay_tap = replay_tap;
            (verdict, effect)
        })
    }

    /// 창고 시세 북마크 키: 새로 누른 키면 막고 뗄 때까지 막는다. 이미 막았거나 넘긴 키,
    /// 다른 단축키가 잡은 키는 `None`이라 평소 처리로 간다. 큐가 가득 차면 게임에 넘긴다.
    pub(super) fn take_stash_key(
        &mut self,
        ev: KeyEvent,
        accepts_input: impl FnOnce() -> bool,
    ) -> Option<Verdict> {
        let slot = ev.index as usize;
        if ev.ours || !ev.pressed || !self.is_fresh(ev.index) {
            return None;
        }
        if !accepts_input() {
            self.passed[slot] = true;
            return Self::verdict(ev, false, None);
        }
        self.blocked[slot] = true;
        Self::verdict(ev, true, None)
    }

    /// 이 키가 눌린 채가 아니다(자동 반복이 아닌 새 누름).
    pub(super) fn is_fresh(&self, index: u16) -> bool {
        let slot = usize::from(index);
        slot < KEYS && !self.passed[slot] && !self.blocked[slot] && self.latched[slot].is_none()
    }

    pub(super) fn cancel_escape(&mut self) {
        self.escape_hold = None;
    }

    pub(super) fn cancel_picture(&mut self, key: ActionKey) -> Option<Action> {
        self.machine(key)?.cancel_hold()
    }

    pub(super) fn expire_escape(&mut self, now: u32) -> bool {
        if self
            .escape_hold
            .as_ref()
            .is_some_and(|hold| now.wrapping_sub(hold.deadline) as i32 >= 0)
        {
            self.cancel_escape();
            true
        } else {
            false
        }
    }

    pub(super) fn pass_menu_escape(&mut self, ev: KeyEvent) -> Option<Verdict> {
        let slot = ev.index as usize;
        if ev.ours
            || self.passed[slot]
            || self.blocked[slot]
            || self.latched[slot].is_some()
            || self.modifier_bits() != 0
        {
            return None;
        }
        self.passed[slot] = true;
        Self::verdict(ev, false, None)
    }

    pub fn on_key(
        &mut self,
        ev: KeyEvent,
        game_foreground: bool,
        mode: Mode,
        profile: OmniProfile,
        accepts_input: impl FnOnce() -> bool,
    ) -> Option<Verdict> {
        if ev.ours {
            return None;
        }
        if mode == Mode::Wheel {
            self.cancel_omni();
        }
        let slot = ev.index as usize;
        let in_range = slot < KEYS;

        let modifier = MODIFIER_KEYS.iter().find(|m| m.index == ev.index);
        if let Some(m) = modifier {
            let sides = &mut self.sides[bit_slot(m.bit)];
            if ev.pressed {
                *sides |= m.side;
                if let Some(hold) = &mut self.escape_hold {
                    hold.modified = true;
                }
            } else {
                *sides &= !m.side;
            }
            if m.bit != Modifiers::ALT {
                return Self::verdict(ev, false, None);
            }
            if (game_foreground && mode == Mode::Tree || self.tree_alt_held)
                && !self.blocked[slot]
                && self.latched[slot].is_none()
            {
                self.passed[slot] = ev.pressed;
                let held = *sides != 0;
                let action = (self.tree_alt_held != held).then(|| self.tree_alt_state());
                return Self::verdict(ev, false, action);
            }
        }

        if !ev.pressed && in_range {
            if let Some((binding, modifiers)) = self.latched[slot].take() {
                let consume = std::mem::take(&mut self.blocked[slot]);
                if binding.kind != BindingKind::HoldTap {
                    let action = self.feed(binding, false, ev.time);
                    let mut verdict = Self::verdict(ev, consume, action)?;
                    // 기한 타이머보다 긴 떼기가 먼저 오면 Omni는 길게 누름과 떼기를 함께
                    // 알린다. 누르는 동안만 보이는 에센스 표가 남지 않게 한다.
                    if binding.action == ActionKey::Omni
                        && action.is_some_and(|action| action.phase == ActionPhase::Long)
                    {
                        verdict.trailing_action = Some(Action {
                            key: ActionKey::Omni,
                            phase: ActionPhase::Release,
                        });
                    }
                    return Some(verdict);
                }
                let machine = self.machine(binding.action)?;
                let was_open = machine.is_hold_open();
                let action = machine.on_hold_event(RawKey::Up, ev.time);
                let release = Action {
                    key: binding.action,
                    phase: ActionPhase::Release,
                };
                let mut verdict = Self::verdict(ev, consume, action)?;
                match action.map(|action| action.phase) {
                    Some(ActionPhase::Short) => {
                        verdict.action = was_open.then_some(release);
                        verdict.record.action = verdict.action;
                        verdict.replay_tap = game_foreground.then_some(ReplayTap {
                            scan: ev.index,
                            modifiers,
                        });
                    }
                    Some(ActionPhase::Long) => verdict.trailing_action = Some(release),
                    _ => {}
                }
                return Some(verdict);
            }
            if std::mem::take(&mut self.blocked[slot]) {
                return Self::verdict(ev, true, None);
            }
            if std::mem::take(&mut self.passed[slot]) {
                return Self::verdict(ev, false, None);
            }
        }

        if ev.pressed && in_range {
            if self.blocked[slot] && self.latched[slot].is_none() {
                return Self::verdict(ev, true, None);
            }
            if self.latched[slot].is_some() {
                return Self::verdict(ev, self.blocked[slot], None);
            }
            if self.passed[slot] {
                return Self::verdict(ev, false, None);
            }
        }

        if !game_foreground || !in_range {
            if ev.pressed && in_range {
                self.passed[slot] = true;
            }
            return Self::verdict(ev, false, None);
        }

        if !ev.pressed {
            return Self::verdict(ev, false, None);
        }
        let modifiers = if modifier.is_some() {
            0
        } else {
            self.modifier_bits()
        };
        let binding = self.tables[mode as usize].get(ev.index, modifiers);
        if modifiers == 0
            && (2..2 + u16::from(self.acquire_digits.0)).contains(&ev.index)
            && !matches!(
                binding.map(|b| b.action),
                Some(ActionKey::TreeAscendancy(_) | ActionKey::GuideHint | ActionKey::ZoneLayout)
            )
        {
            if !accepts_input() {
                self.passed[slot] = true;
                return Self::verdict(ev, false, None);
            }
            self.blocked[slot] = true;
            let mut verdict = Self::verdict(ev, true, None)?;
            verdict.acquire_digit = Some((ev.index as u8 - 1, self.acquire_digits.1));
            return Some(verdict);
        }
        let Some(mut binding) = binding else {
            self.passed[slot] = true;
            return Self::verdict(ev, false, None);
        };
        let ends_mode = matches!(
            (mode, binding.action),
            (
                Mode::Wheel,
                ActionKey::WheelExit | ActionKey::Omni | ActionKey::Universal
            ) | (Mode::Tree, ActionKey::Omni | ActionKey::TreeClose)
        );
        if binding.consume && !accepts_input() {
            self.passed[slot] = true;
            let mut verdict = Self::verdict(ev, false, None)?;
            verdict.ends_mode = ends_mode;
            return Some(verdict);
        }
        if binding.action == ActionKey::Omni
            && mode == Mode::Default
            && profile == OmniProfile::ShortLong
        {
            binding.kind = BindingKind::ShortLong;
        }
        if binding.kind == BindingKind::HoldTap {
            let ms = self.guide_hint_hold_ms.load(Ordering::Relaxed);
            *self.machine(binding.action)? = KeyMachine::new(binding.action, ms);
        }
        self.latched[slot] = Some((binding, modifiers));
        let action = self.feed(binding, true, ev.time);

        if binding.consume {
            self.blocked[slot] = true;
        }
        let mut verdict = Self::verdict(ev, binding.consume, action)?;
        verdict.ends_mode = ends_mode;
        Some(verdict)
    }

    pub(super) fn cancel_key(&mut self, index: u16) {
        self.latched[index as usize] = None;
    }

    pub(super) fn cancel_omni(&mut self) {
        self.omni_machine.reset();
    }

    pub fn on_deadline(&mut self, now: u32, mut out: impl FnMut(Action)) {
        for (_, m) in &mut self.machines {
            if let Some(a) = m.on_deadline(now) {
                out(a);
            }
        }
        if let Some(a) = self.omni_machine.on_deadline(now) {
            out(a);
        }
    }

    /// 가장 이른 길게 누르기 기한. 부호 있는 거리(`d - now`)로 비교해 순환을 처리하고 이미 지난 기한을 먼저 돌려준다.
    /// 돌려준 기한이 `now` 이전이거나 같으면 즉시 `on_deadline`을 불러야 한다는 뜻이다.
    pub fn next_deadline(&self, now: u32) -> Option<u32> {
        self.machines
            .iter()
            .filter_map(|(_, m)| m.deadline())
            .chain(self.omni_machine.deadline())
            .chain(self.escape_hold.as_ref().map(|hold| hold.deadline))
            .min_by_key(|d| d.wrapping_sub(now) as i32)
    }

    pub(super) fn seed_held_keys(&mut self, mut is_down: impl FnMut(u16) -> bool) {
        for (slot, passed) in self.passed.iter_mut().enumerate() {
            *passed = is_down(slot as u16);
        }
    }

    /// Drops keys that were released while the hook missed it. A tree hold screen (`1`~`4`, `W`)
    /// stays on until its release arrives, so its release goes to `release`.
    pub(super) fn reconcile_held_keys(
        &mut self,
        mut is_down: impl FnMut(u16) -> Option<bool>,
        mut release: impl FnMut(Action),
    ) {
        for slot in 0..KEYS {
            match is_down(slot as u16) {
                Some(true) if !self.blocked[slot] && self.latched[slot].is_none() => {
                    self.passed[slot] = true;
                }
                Some(false) => {
                    self.passed[slot] = false;
                    self.blocked[slot] = false;
                    let Some((binding, _)) = self.latched[slot].take() else {
                        continue;
                    };
                    if matches!(
                        binding.action,
                        ActionKey::TreeAscendancy(_) | ActionKey::TreeOverview
                    ) {
                        release(Action {
                            key: binding.action,
                            phase: ActionPhase::Release,
                        });
                    }
                    if let Some(machine) = self.machine(binding.action) {
                        machine.reset();
                    }
                }
                _ => {}
            }
        }
    }

    /// Cancel timed judgments, not physical key state: modifiers are observed
    /// even outside the game and remain held across foreground transitions.
    pub fn reset(&mut self) {
        self.cancel_omni();
        self.cancel_escape();
        for (_, m) in &mut self.machines {
            m.reset();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exile_core::{input::build_tables, settings::Settings};

    #[test]
    fn shortlong_omni_released_past_threshold_before_the_timer_closes_right_after_long() {
        let tables = build_tables(&Settings::default(), crate::keys::resolve).unwrap();
        let mut dispatcher = Dispatcher::new(tables, 1000, 200, 200);
        let mut key = |pressed, time| {
            let ev = KeyEvent {
                index: 0x3a,
                pressed,
                time,
                injected: false,
                ours: false,
            };
            dispatcher
                .on_key(ev, true, Mode::Default, OmniProfile::ShortLong, || true)
                .unwrap()
        };
        let omni = |phase| {
            Some(Action {
                key: ActionKey::Omni,
                phase,
            })
        };

        assert_eq!(key(true, 100).action, omni(ActionPhase::Pending));
        // 기한 타이머가 돌기 전에 기준 시간을 넘긴 떼기가 먼저 온다.
        let up = key(false, 301);
        assert_eq!(up.action, omni(ActionPhase::Long));
        assert_eq!(up.trailing_action, omni(ActionPhase::Release));
    }

    #[test]
    fn full_queue_preserves_both_tree_hide_releases_and_each_tree_hold_release() {
        let (tx, rx) = async_channel::bounded(1);
        let mut retry = EventRetry::default();
        let stats = HookStats::default();
        let filler = HookEvent::DismissItemMenu { id: 1 };
        tx.try_send(filler).unwrap();

        let releases = [
            ActionKey::TreeHide,
            ActionKey::TreeAscendancy(1),
            ActionKey::TreeHide,
            ActionKey::TreeAscendancy(4),
            ActionKey::TreeOverview,
        ]
        .into_iter()
        .enumerate()
        .map(|(at, key)| HookEvent::Action {
            action: Action {
                key,
                phase: ActionPhase::Release,
            },
            at: at as u32,
        })
        .collect::<Vec<_>>();
        for &release in &releases {
            assert!(!retry.emit(&tx, release, &stats, true));
        }

        assert_eq!(rx.try_recv(), Ok(filler));
        for release in releases {
            assert!(!retry.accepts_input(&tx, &stats, true));
            assert_eq!(rx.try_recv(), Ok(release));
        }
        assert!(retry.accepts_input(&tx, &stats, true));
    }

    #[test]
    fn full_queue_delivers_latest_gem_cut_alt_release_before_new_input() {
        let (tx, rx) = async_channel::bounded(1);
        let mut retry = EventRetry::default();
        let stats = HookStats::default();
        let filler = HookEvent::DismissItemMenu { id: 1 };
        let release = HookEvent::GemCutAlt { id: 2, held: false };
        tx.try_send(filler).unwrap();
        assert!(!retry.emit(
            &tx,
            HookEvent::GemCutAlt { id: 2, held: true },
            &stats,
            true
        ));
        assert!(!retry.emit(&tx, release, &stats, true));

        assert_eq!(rx.try_recv(), Ok(filler));
        assert!(!retry.accepts_input(&tx, &stats, true));
        assert_eq!(rx.try_recv(), Ok(release));
        assert!(retry.accepts_input(&tx, &stats, true));
    }

    #[test]
    fn gem_cut_alt_release_replaces_pending_press_when_a_slot_opens() {
        let (tx, rx) = async_channel::bounded(1);
        let mut retry = EventRetry::default();
        let stats = HookStats::default();
        let filler = HookEvent::DismissItemMenu { id: 1 };
        let release = HookEvent::GemCutAlt { id: 2, held: false };
        tx.try_send(filler).unwrap();
        assert!(!retry.emit(
            &tx,
            HookEvent::GemCutAlt { id: 2, held: true },
            &stats,
            true
        ));
        assert_eq!(rx.try_recv(), Ok(filler));

        assert!(retry.emit(&tx, release, &stats, true));
        assert_eq!(rx.try_recv(), Ok(release));
        assert!(retry.accepts_input(&tx, &stats, true));
    }
}
