//! 키보드 훅 판정기. Win32 호출이 없는 순수 로직이며 `on_key`·`on_deadline`·`next_deadline`은 할당하지 않는다.

use std::sync::atomic::{AtomicU8, AtomicU32, Ordering};

use exile_core::input::{
    Action, ActionKey, ActionPhase, Binding, BindingKind, Bindings, KEYS, KeyMachine,
    MODIFIER_SETS, Mode, OmniProfile, RawKey,
};
use exile_core::settings::Modifiers;

use super::wheel::{MouseButton, MouseEvent};

pub(super) const ESC_SCAN: u16 = 0x01;
const ESC_HOLD_MS: u32 = 250;
const GUIDE_HINT_HOLD_MS: u32 = 200;

pub(super) enum EscapeEffect {
    None,
    InvalidateTree,
    SkipModifiedReplay,
    Open,
    Dismiss,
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
    DismissEscapeMenu {
        id: u64,
    },
    GemCutEscape {
        id: u64,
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
            _ => None,
        }
    }
}

#[derive(Default)]
pub(super) struct EventRetry {
    foreground: ForegroundRetry,
    // 종류별 마지막 종료만 남긴다. 새 드래그를 받기 전에 이전 뗌을 먼저 보낸다.
    completions: [Option<HookEvent>; 3],
}

impl EventRetry {
    pub(super) fn foreground_pending(&self) -> bool {
        self.foreground != ForegroundRetry::None
    }

    /// 대기 중인 전경·종료 알림을 먼저 보내고 새로 막을 입력의 자리를 확인한다.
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
            self.completions[2] = None;
        }
        true
    }

    fn flush_foreground(&mut self, tx: &async_channel::Sender<HookEvent>, game: bool) -> bool {
        if self.foreground == ForegroundRetry::Lost {
            if tx.try_send(HookEvent::Foreground(false)).is_err() {
                return false;
            }
            // 빈 자리가 하나씩 생겨도 다음에는 복귀 알림을 보낼 수 있다.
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

        let sent = if self.flush(tx, game) {
            emit(tx, event, stats)
        } else {
            stats.overflow.fetch_add(1, Ordering::Relaxed);
            false
        };
        if !sent && let Some(kind) = Completion::of(event) {
            if let Some(index) = self
                .completions
                .iter()
                .position(|old| old.and_then(Completion::of) == Some(kind))
            {
                self.completions[index..].rotate_left(1);
                self.completions[2] = None;
            }
            *self
                .completions
                .iter_mut()
                .find(|slot| slot.is_none())
                .expect("종류별 종료 한 건") = Some(event);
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

// 수정키 비트: Ctrl=1, Shift=2, Alt=4, Win=8. side는 좌(1)·우(2).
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
    tables: [Bindings; 3],
    acquire_digits: (u8, u64),
    escape_hold: Option<EscapeHold>,
    /// omni는 표의 종류와 무관하게 하나를 미리 만든다.
    omni_machine: KeyMachine,
    /// 그 외 짧게/길게 바인딩된 `ActionKey`마다 하나. 만든 뒤에는 늘리지 않는다.
    machines: Vec<(ActionKey, KeyMachine)>,
    /// 수정키 종류(Ctrl, Shift, Alt, Win)별 좌우 눌림 비트(좌=1, 우=2).
    sides: [u8; 4],
    /// 누름 때 고정한 바인딩과 수정키 조합. 뗌까지 유지한다.
    latched: Box<[Option<(Binding, u8)>; KEYS]>,
    blocked: Box<[bool; KEYS]>,
    /// 전달하기로 한 채 눌려 있는 키. 뗌까지 계속 전달한다.
    passed: Box<[bool; KEYS]>,
}

impl Dispatcher {
    pub fn new(tables: [Bindings; 3], long_press_ms: u32, omni_long_press_ms: u32) -> Self {
        let mut machines: Vec<(ActionKey, KeyMachine)> = Vec::new();
        for table in &tables {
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
                        (BindingKind::HoldTap, _) => GUIDE_HINT_HOLD_MS,
                        (_, ActionKey::FastTravel | ActionKey::CustomMacros) => omni_long_press_ms,
                        _ => long_press_ms,
                    };
                    machines.push((b.action, KeyMachine::new(b.action, timeout)));
                }
            }
        }
        Dispatcher {
            tables,
            acquire_digits: (0, 0),
            escape_hold: None,
            omni_machine: KeyMachine::new(ActionKey::Omni, omni_long_press_ms),
            machines,
            sides: [0; 4],
            latched: Box::new([None; KEYS]),
            blocked: Box::new([false; KEYS]),
            passed: Box::new([false; KEYS]),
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
                let result = self.machine(binding.action)?.on_event(raw, time);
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
        let can_open = game && default_without_item_menu && !widget_open;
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
                // Windows 타이머보다 뗌이 먼저 배달되어도 입력 시각을 기준으로 판정한다.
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

    pub(super) fn cancel_escape(&mut self) {
        self.escape_hold = None;
    }

    pub(super) fn cancel_guide_hint(&mut self) -> Option<Action> {
        self.machine(ActionKey::GuideHint)?.cancel_hold()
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

    /// 이미 판정한 반복과 뗌은 첫 누름과 같은 경로를 따른다.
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
        // 1. 우리가 보낸 입력은 판정하지 않는다.
        if ev.ours {
            return None;
        }
        // 휠 전환 메시지보다 키가 먼저 와도 이전 omni 판정은 끝낸다.
        if mode == Mode::Wheel {
            self.cancel_omni();
        }
        let slot = ev.index as usize;
        let in_range = slot < KEYS;

        // 관찰 바인딩으로 뗌을 처리하기 전에도 좌우 수정키 상태부터 갱신한다.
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
        }

        // 2. 고정된 바인딩이 있는 키의 뗌은 전경·모드와 상관없이 마무리한다.
        if !ev.pressed && in_range {
            if let Some((binding, modifiers)) = self.latched[slot].take() {
                let consume = std::mem::take(&mut self.blocked[slot]);
                if binding.kind != BindingKind::HoldTap {
                    let action = self.feed(binding, false, ev.time);
                    return Self::verdict(ev, consume, action);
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
                        // 타이머가 먼저 열린 경우에도 실제로는 짧은 탭이다.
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

        // 자동 반복: 처음 내린 판정(고정 바인딩 또는 전달)을 그대로 따르고 다시 판정하지 않는다.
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

        // 3. 게임이 전경이 아니면 전달한다. 누른 채 전경이 바뀌어도 계속 전달하도록 표시한다.
        if !game_foreground || !in_range {
            if ev.pressed && in_range {
                self.passed[slot] = true;
            }
            return Self::verdict(ev, false, None);
        }

        // 4. 누름: 바인딩을 찾아 뗌까지 고정한다.
        if !ev.pressed {
            return Self::verdict(ev, false, None);
        }
        // Alt 자체는 다른 수정키와 무관하게 관찰하고, Q/W/E·숫자 등은 정확히 일치시킨다.
        let modifiers = if modifier.is_some() {
            0
        } else {
            self.modifier_bits()
        };
        let binding = self.tables[mode as usize].get(ev.index, modifiers);
        // 트리 전직과 그림 힌트 단축키는 획득함보다 우선한다.
        if modifiers == 0
            && (2..2 + u16::from(self.acquire_digits.0)).contains(&ev.index)
            && !matches!(
                binding.map(|b| b.action),
                Some(ActionKey::TreeAscendancy(_) | ActionKey::GuideHint)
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
        self.latched[slot] = Some((binding, modifiers));
        // 5. 판정.
        let action = self.feed(binding, true, ev.time);

        // 6. 막을 키는 뗌에서도 막도록 표시한다.
        if binding.consume {
            self.blocked[slot] = true;
        }
        let mut verdict = Self::verdict(ev, binding.consume, action)?;
        verdict.ends_mode = ends_mode;
        Some(verdict)
    }

    /// 모드를 끝내기만 하는 막힌 키는 뗌까지 막되 동작을 더 보내지 않는다.
    pub(super) fn cancel_key(&mut self, index: u16) {
        self.latched[index as usize] = None;
    }

    /// 휠과 함께 남아 있던 omni 판정만 끝낸다. 눌린 키의 뗌 차단은 유지한다.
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

    /// 훅이 없을 때 이미 게임으로 전달된 누름은 첫 뗌까지 통과한다.
    pub(super) fn seed_held_keys(&mut self, mut is_down: impl FnMut(u16) -> bool) {
        for (slot, passed) in self.passed.iter_mut().enumerate() {
            *passed = is_down(slot as u16);
        }
    }

    /// 통과한 키의 뗌이 확인되면 동작을 보내지 않고 소유권과 판정을 정리한다.
    pub(super) fn reconcile_released_keys(&mut self, mut is_released: impl FnMut(u16) -> bool) {
        for slot in 0..KEYS {
            if self.blocked[slot]
                || (self.latched[slot].is_none() && !self.passed[slot])
                || !is_released(slot as u16)
            {
                continue;
            }
            self.passed[slot] = false;
            self.latched[slot] = None;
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
        // Keep modifier sides and the first-down ownership until their matching up.
    }
}
