//! 키보드 훅 판정기. Win32 호출이 없는 순수 로직이며 `on_key`·`on_deadline`·`next_deadline`은 할당하지 않는다.

use std::num::NonZeroU64;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use exile_core::geometry::{PhysicalPoint, PhysicalRect};
use exile_core::input::scene::{DigitRow, DigitTarget, SurfaceId, TextTarget};
use exile_core::input::{
    Action, ActionKey, ActionPhase, Binding, BindingKind, Bindings, KEYS, KeyMachine, Mode,
    OmniProfile, RawKey,
};
use exile_core::settings::Modifiers;
use exile_core::stash_ninja::view::OpenTab;
use exile_core::state::safety::SafetyCounts;
use exile_core::tree::{ASCENDANCY_COUNT, ASCENDANCY_NUMBERS};

use super::wheel::{MouseButton, MouseEvent};

pub(super) const ESC_SCAN: u16 = 0x01;
pub const ESC_HOLD_MS: u32 = 250;

// 한/영·한자는 오른쪽 Alt·Ctrl과 스캔 코드를 공유하지만 누름과 뗌의 소유자는 별개다.
pub(super) const HANGUL_SLOT: u16 = KEYS as u16;
pub(super) const HANJA_SLOT: u16 = HANGUL_SLOT + 1;
pub(super) const KEY_SLOTS: usize = HANJA_SLOT as usize + 1;

pub(super) enum EscapeEffect {
    None,
    InvalidateTree,
    SkipModifiedReplay,
    Open,
    Dismiss,
}

/// 창고 시세가 북마크에 쓰는 키(상류 `Stash_Hotkeys`). `id`가 0이면 아무 키도 보지 않는다.
#[derive(Debug)]
pub struct StashKeys {
    pub id: u64,
    pub rect: PhysicalRect,
    pub tab: Arc<OpenTab>,
}

/// Space와 왼쪽 Alt의 스캔 코드.
pub const SPACE_SCAN: u16 = 0x39;
pub const LEFT_ALT_SCAN: u16 = 0x38;

/// 상류 `Stash_Hotkeys`의 키 판단. 숫자 `1`~`5`(스캔 2~6)는 Shift나 Ctrl만 함께 눌렸을 때,
/// Space는 수정키 없이, 왼쪽 Alt는 언제나 커서가 아이템 칸 위일 때만 본다.
pub fn stash_key(
    keys: &StashKeys,
    index: u16,
    modifiers: u8,
    cursor: Option<PhysicalPoint>,
) -> Option<StashKey> {
    if keys.id == 0 {
        return None;
    }
    let shift_or_ctrl = modifiers != 0 && modifiers & !(Modifiers::SHIFT | Modifiers::CTRL) == 0;
    let item = cursor.and_then(|p| keys.tab.item_at(keys.rect, p));
    match index {
        2..=6 if shift_or_ctrl => Some(StashKey::Bookmark(index as u8 - 1)),
        SPACE_SCAN if modifiers == 0 && item.is_some() => Some(StashKey::Add),
        LEFT_ALT_SCAN if item.is_some() => Some(StashKey::Remove),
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
pub enum TextKey {
    /// 영문 자판의 글자. Shift와 함께 누른 글자는 대문자다.
    Char(char),
    Backspace,
    Enter,
    Escape,
    /// 한/영 키. 퀵메모만 받는다.
    Language,
}

/// 검색칸이 받는 키. Ctrl·Alt·Win과 함께 누른 키와 나머지 키는 게임이나 단축키에 맡긴다.
pub fn text_key(index: u16, modifiers: u8) -> Option<TextKey> {
    if modifiers & !Modifiers::SHIFT != 0 {
        return None;
    }
    let (row, first) = match index {
        0x0e => return Some(TextKey::Backspace),
        0x1c | 0x11c => return Some(TextKey::Enter),
        ESC_SCAN => return Some(TextKey::Escape),
        SPACE_SCAN => return Some(TextKey::Char(' ')),
        0x02..=0x0b => (b"1234567890".as_slice(), 0x02),
        0x10..=0x19 => (b"qwertyuiop".as_slice(), 0x10),
        0x1e..=0x26 => (b"asdfghjkl".as_slice(), 0x1e),
        0x2c..=0x32 => (b"zxcvbnm".as_slice(), 0x2c),
        _ => return None,
    };
    let key = char::from(row[usize::from(index - first)]);
    Some(TextKey::Char(if modifiers == 0 {
        key
    } else {
        key.to_ascii_uppercase()
    }))
}

/// 퀵메모가 받는 키. 검색칸이 받는 키에 문장 부호를 더한다.
pub fn note_key(index: u16, modifiers: u8) -> Option<TextKey> {
    const SYMBOLS: [(u16, char, char); 11] = [
        (0x0c, '-', '_'),
        (0x0d, '=', '+'),
        (0x1a, '[', '{'),
        (0x1b, ']', '}'),
        (0x27, ';', ':'),
        (0x28, '\'', '"'),
        (0x29, '`', '~'),
        (0x2b, '\\', '|'),
        (0x33, ',', '<'),
        (0x34, '.', '>'),
        (0x35, '/', '?'),
    ];
    let shifted = modifiers == Modifiers::SHIFT;
    if shifted && (0x02..=0x0b).contains(&index) {
        return Some(TextKey::Char(char::from(
            b"!@#$%^&*()"[usize::from(index - 0x02)],
        )));
    }
    match SYMBOLS.iter().find(|(scan, ..)| *scan == index) {
        Some(&(_, plain, shift)) if modifiers & !Modifiers::SHIFT == 0 => {
            Some(TextKey::Char(if shifted { shift } else { plain }))
        }
        Some(_) => None,
        None => text_key(index, modifiers),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HookEvent {
    Action {
        action: Action,
        /// 키의 Win32 타임스탬프, 또는 훅이 길게 누름을 판정한 시각.
        at: u32,
        /// 훅이 동작을 판정할 때의 Alt 상태. Omni는 Press·Pending 때의 값을 쓴다.
        alt: bool,
        /// 훅에서 판정한 뒤 대기열에서 ESC를 넘겼는지 확인한다.
        mode_ticket: u64,
    },
    Digit {
        row: u8,
        target: DigitTarget,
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
    ClickOutsideWidget {
        id: u64,
    },
    Close(SurfaceId),
    /// `cursor`는 Space와 왼쪽 Alt를 누른 때의 커서(화면 물리 좌표)다. 처리할 때가 아니라
    /// 누른 때의 칸을 고르려고 함께 보낸다.
    StashKey {
        id: u64,
        key: StashKey,
        cursor: Option<exile_core::geometry::PhysicalPoint>,
    },
    Text {
        target: TextTarget,
        key: TextKey,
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
    pub digit: Option<DigitTarget>,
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
    pub digit: Option<(u8, DigitTarget)>,
    pub record: InputRecord,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PrimaryPress {
    pub time: u32,
    pub point: PhysicalPoint,
}

pub(super) enum PrimaryEvent {
    Down(PrimaryPress),
    Up(PhysicalPoint),
    Cancel,
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PrimaryButtons {
    pub held: Option<PrimaryPress>,
    releases: [Option<(PrimaryPress, PhysicalPoint)>; 4],
}

impl PrimaryButtons {
    pub fn release(&mut self, point: PhysicalPoint) {
        if let Some(press) = self.held.take() {
            self.releases.rotate_right(1);
            self.releases[0] = Some((press, point));
        }
    }

    pub fn released(&self, press: PrimaryPress) -> Option<PhysicalPoint> {
        self.releases
            .iter()
            .flatten()
            .find_map(|&(start, up)| (start == press).then_some(up))
    }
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
    primary: Mutex<PrimaryButtons>,
    primary_lost: AtomicBool,
    pub(super) focus_taken: AtomicU64,
    pub(super) keys_consumed: AtomicU64,
    pub(super) releases_recovered: AtomicU64,
}

impl HookStats {
    pub(super) fn primary_button(&self, event: PrimaryEvent) {
        let Ok(mut buttons) = self.primary.try_lock() else {
            self.primary_lost.store(true, Ordering::Release);
            return;
        };
        if self.primary_lost.swap(false, Ordering::AcqRel) {
            *buttons = PrimaryButtons::default();
        }
        match event {
            PrimaryEvent::Down(press) => {
                for release in &mut buttons.releases {
                    if release.is_some_and(|(start, _)| start == press) {
                        *release = None;
                    }
                }
                buttons.held = Some(press);
            }
            PrimaryEvent::Up(point) => buttons.release(point),
            PrimaryEvent::Cancel => buttons.held = None,
        }
    }

    pub fn primary_buttons(&self) -> PrimaryButtons {
        let buttons = self
            .primary
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if self.primary_lost.load(Ordering::Acquire) {
            return PrimaryButtons::default();
        }
        let mut snapshot = *buttons;
        if !self.mouse_hook_installed() {
            snapshot.held = None;
        }
        snapshot
    }

    pub fn mouse_hook_installed(&self) -> bool {
        self.mouse_state.load(Ordering::Acquire) & 1 != 0
    }

    pub fn take_counts(&self) -> SafetyCounts {
        let take = |count: &AtomicU64| count.swap(0, Ordering::Relaxed);
        SafetyCounts {
            focus_taken: take(&self.focus_taken),
            keys_consumed: take(&self.keys_consumed),
            releases_recovered: take(&self.releases_recovered),
            ..Default::default()
        }
    }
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
    MapInfoRecall,
    GuideHint,
    ZoneLayout,
    EscapeLongPress,
    CalibrationSave,
    CalibrationCancel,
}

impl Completion {
    fn of(event: HookEvent) -> Option<Self> {
        match event {
            HookEvent::EscapeLongPress => Some(Self::EscapeLongPress),
            HookEvent::Calibration { key, .. } => match key {
                CalibrationKey::Save => Some(Self::CalibrationSave),
                CalibrationKey::Cancel => Some(Self::CalibrationCancel),
                CalibrationKey::Adjust { .. } => None,
            },
            HookEvent::ModeEnded(EndedMode::Tree) => Some(Self::Tree),
            HookEvent::ModeEnded(EndedMode::Wheel { .. }) => Some(Self::Wheel),
            HookEvent::Mouse(
                MouseEvent::CancelDrag
                | MouseEvent::Button {
                    button: MouseButton::Right,
                    down: false,
                    ..
                },
            ) => Some(Self::Drag),
            HookEvent::GemCutAlt { .. } => Some(Self::GemCutAlt),
            HookEvent::Action {
                action: Action { key, phase },
                ..
            } => {
                let released = phase == ActionPhase::Release;
                match key {
                    ActionKey::TreeHide => Some(Self::TreeHide),
                    ActionKey::TreeAscendancy(n) => {
                        (released && ASCENDANCY_NUMBERS.contains(&n)).then_some(Self::TreeHold(n))
                    }
                    ActionKey::TreeOverview => released.then_some(Self::TreeOverview),
                    ActionKey::MapInfoRecall => released.then_some(Self::MapInfoRecall),
                    ActionKey::GuideHint => released.then_some(Self::GuideHint),
                    ActionKey::ZoneLayout => released.then_some(Self::ZoneLayout),
                    ActionKey::Omni => match phase {
                        ActionPhase::Short | ActionPhase::Long => Some(Self::OmniHold),
                        ActionPhase::Release => Some(Self::OmniRelease),
                        ActionPhase::Pending | ActionPhase::Press => None,
                    },
                    ActionKey::RuneNinjaDebug => released.then_some(Self::OmniRelease),
                    ActionKey::GuidePrev
                    | ActionKey::GuideNext
                    | ActionKey::Universal
                    | ActionKey::ToggleGuide
                    | ActionKey::ToggleGuideSelect
                    | ActionKey::ToggleSettings
                    | ActionKey::MenuWidget
                    | ActionKey::ToggleDebug
                    | ActionKey::ToggleCheatSheet
                    | ActionKey::ToggleAnoints
                    | ActionKey::ToggleNotepad
                    | ActionKey::QuickNote
                    | ActionKey::ToggleAlarm
                    | ActionKey::ToggleMapTracker
                    | ActionKey::PortalReminder
                    | ActionKey::ChatMacro(_)
                    | ActionKey::TreePrev
                    | ActionKey::TreeNext
                    | ActionKey::TreeClose
                    | ActionKey::WheelExit => None,
                }
            }
            HookEvent::Mouse(..)
            | HookEvent::Foreground(..)
            | HookEvent::Digit { .. }
            | HookEvent::DismissItemMenu { .. }
            | HookEvent::ClickOutsideWidget { .. }
            | HookEvent::Close(_)
            | HookEvent::StashKey { .. }
            | HookEvent::Text { .. } => None,
        }
    }
}

const MODE_AND_DRAG_ENDINGS: usize = 3;
const TREE_HIDE_RELEASES: usize = 2;
const OVERVIEW_RELEASES: usize = 1;
const GEM_CUT_ALT_SLOTS: usize = 1;
/// 소비한 Omni 누름 하나의 판정(Short·Long)과 Release. 새 Omni 누름은 대기 중인
/// 이벤트를 모두 보낸 뒤에만 소비하므로 두 누름의 종료가 함께 쌓이지 않는다.
const OMNI_ENDINGS: usize = 2;
// 전경을 잃으면 무효가 되는 명령은 각각 한 건만 보류한다.
const FOREGROUND_COMMANDS: [Completion; 6] = [
    Completion::MapInfoRecall,
    Completion::GuideHint,
    Completion::ZoneLayout,
    Completion::EscapeLongPress,
    Completion::CalibrationSave,
    Completion::CalibrationCancel,
];
const RETRY_SLOTS: usize = MODE_AND_DRAG_ENDINGS
    + TREE_HIDE_RELEASES
    + ASCENDANCY_COUNT
    + OVERVIEW_RELEASES
    + GEM_CUT_ALT_SLOTS
    + OMNI_ENDINGS
    + FOREGROUND_COMMANDS.len();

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

    // 모드 종료도 전송 대기열을 비우므로 그 전에 이전 화면의 명령을 버린다.
    pub(super) fn lost_foreground(&mut self) {
        for kind in FOREGROUND_COMMANDS {
            self.discard_completion(kind);
        }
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
            // 같은 보정의 취소를 다시 눌러도 앞선 취소가 저장 뒤로 밀리지 않게 한다.
            if matches!(event, HookEvent::Calibration { .. })
                && self.completions.contains(&Some(event))
            {
                return false;
            }
            if !matches!(kind, Completion::TreeHide | Completion::GemCutAlt) {
                self.discard_completion(kind);
            }
            if let Some(slot) = self.completions.iter_mut().find(|slot| slot.is_none()) {
                *slot = Some(event);
            } else {
                stats.overflow.fetch_add(1, Ordering::Relaxed);
            }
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

#[derive(Clone, Copy, Default)]
pub(super) struct ModifierSample {
    pub reported: [u8; 4],
    pub owned: [u8; 4],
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

fn other_enter(index: u16) -> Option<usize> {
    match index {
        0x1c => Some(0x11c),
        0x11c => Some(0x1c),
        _ => None,
    }
}

/// 반복과 뗌은 처음 누름을 처리한 쪽이 맡는다. 모드가 바뀌어도 소유자는 하나다.
#[derive(Clone, Copy, Default)]
enum Press {
    #[default]
    Up,
    // 훅 공백에 처음 본 누름은 아직 물리 입력인지 주입인지 알 수 없다.
    Seeded,
    Passed,
    Blocked,
    Text(TextTarget),
    Bound(Binding, u8),
    Escape {
        deadline: u32,
        modified: bool,
    },
    Calibration(NonZeroU64),
}

impl Press {
    fn consumed(self) -> bool {
        match self {
            Self::Up | Self::Seeded | Self::Passed => false,
            Self::Blocked | Self::Text(_) | Self::Escape { .. } | Self::Calibration(_) => true,
            Self::Bound(binding, _) => binding.consume,
        }
    }

    fn cancel_binding(&mut self) {
        if let Self::Bound(binding, _) = *self {
            *self = if binding.consume {
                Self::Blocked
            } else {
                Self::Passed
            };
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum KeySync {
    Foreground,
    Recovery,
}

#[derive(Clone, Copy, Default)]
struct KeySlot {
    press: Press,
    injected: bool,
    other_down: bool,
}

impl KeySlot {
    fn pass(&mut self, pressed: bool) -> Press {
        if pressed {
            std::mem::replace(&mut self.press, Press::Passed)
        } else {
            self.release()
        }
    }

    fn release(&mut self) -> Press {
        // 겹친 쪽의 첫 누름은 게임에 넘겼다. 그쪽 뗌까지 반복도 넘긴다.
        if std::mem::take(&mut self.other_down) {
            self.injected = !self.injected;
            std::mem::replace(&mut self.press, Press::Passed)
        } else {
            std::mem::take(&mut self.press)
        }
    }
}

/// 길게 눌러도 띄울 것이 없는 키. 앱이 미리 알려 두면 누르는 순간 게임에 넘긴다.
#[derive(Default)]
pub(super) struct EmptyHolds {
    pub(super) guide_hint: AtomicBool,
    pub(super) zone_layout: AtomicBool,
}

impl EmptyHolds {
    fn contains(&self, key: ActionKey) -> bool {
        (key == ActionKey::GuideHint && self.guide_hint.load(Ordering::Relaxed))
            || (key == ActionKey::ZoneLayout && self.zone_layout.load(Ordering::Relaxed))
    }
}

/// 퀵메뉴용 ESC를 누른 시각. 0은 대기 중인 키가 없음을 나타내고, 시각은 1을 더해 저장한다.
#[derive(Default)]
pub(super) struct EscapeHold(AtomicU64);

impl EscapeHold {
    pub(super) fn pressed_at(&self) -> Option<u32> {
        self.0
            .load(Ordering::Relaxed)
            .checked_sub(1)
            .map(|at| at as u32)
    }
}

pub struct Dispatcher {
    pub(super) guide_hint_hold_ms: Arc<AtomicU32>,
    pub(super) empty_holds: Arc<EmptyHolds>,
    pub(super) escape_hold: Arc<EscapeHold>,
    tables: [Bindings; 3],
    /// 표를 만들 때 쓴 길게 누르기·Omni·이미지 가이드 시간.
    timing: [u32; 3],
    escape_opens_widget: bool,
    machines: Vec<KeyMachine>,
    sides: [u8; 4],
    stash_remainder: i32,
    tree_alt_held: bool,
    slots: Box<[KeySlot; KEY_SLOTS]>,
}

fn machines_for(
    tables: &[Bindings; 3],
    long_press_ms: u32,
    omni_long_press_ms: u32,
    guide_hint_hold_ms: u32,
) -> (Vec<KeyMachine>, bool) {
    // Omni는 표를 바꾸지 않고도 즉시 실행에서 길게 누르기로 바뀐다.
    let mut machines = vec![KeyMachine::new(ActionKey::Omni, omni_long_press_ms)];
    let mut escape_opens_widget = true;
    for (mode, table) in tables.iter().enumerate() {
        for binding in table.assigned() {
            let key = binding.action;
            if mode == Mode::Default as usize && key == ActionKey::MenuWidget {
                escape_opens_widget = false;
            }
            if !matches!(binding.kind, BindingKind::ShortLong | BindingKind::HoldTap)
                || machines.iter().any(|m| m.key() == key)
            {
                continue;
            }
            let timeout = if binding.kind == BindingKind::HoldTap {
                guide_hint_hold_ms
            } else if matches!(key, ActionKey::ChatMacro(_)) {
                omni_long_press_ms
            } else {
                long_press_ms
            };
            machines.push(KeyMachine::new(key, timeout));
        }
    }
    // 동시에 만료되면 일반 단축키 다음에 Omni, 가이드 그림, 지역 배치도 순으로 보낸다.
    let last = [ActionKey::Omni, ActionKey::GuideHint, ActionKey::ZoneLayout];
    machines.sort_by_key(|m| last.iter().position(|&key| key == m.key()));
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
            empty_holds: Arc::default(),
            escape_hold: Arc::default(),
            tables,
            timing: [long_press_ms, omni_long_press_ms, guide_hint_hold_ms],
            escape_opens_widget,
            machines,
            sides: [0; 4],
            stash_remainder: 0,
            tree_alt_held: false,
            slots: Box::new([KeySlot::default(); KEY_SLOTS]),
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
    /// 앞선 키 뗌이 새 배정을 종료하지 않도록 기존 동작을 여기서 끝낸다.
    pub fn replace_bindings(
        &mut self,
        tables: [Bindings; 3],
        long_press_ms: u32,
        omni_long_press_ms: u32,
        guide_hint_hold_ms: u32,
    ) -> Vec<Action> {
        let mut releases = Vec::new();
        self.cancel_escape();
        for slot in 0..KEYS {
            let press = self.slots[slot].press;
            self.slots[slot].press.cancel_binding();
            if let Some(action) = self.end_press(press) {
                releases.push(action);
            }
        }
        (self.machines, self.escape_opens_widget) = machines_for(
            &tables,
            long_press_ms,
            omni_long_press_ms,
            guide_hint_hold_ms,
        );
        self.stash_remainder = 0;
        self.tables = tables;
        self.timing = [long_press_ms, omni_long_press_ms, guide_hint_hold_ms];
        self.guide_hint_hold_ms
            .store(guide_hint_hold_ms, Ordering::Relaxed);
        releases
    }

    pub(super) fn sync_modifiers(&mut self, sample: ModifierSample) {
        for (index, held) in self.sides.iter_mut().enumerate() {
            let owned = sample.owned[index];
            *held = (*held & owned) | (sample.reported[index] & !owned);
        }
        self.stash_remainder = 0;
    }

    pub(super) fn modifier_down(&self, index: u16) -> Option<bool> {
        let key = MODIFIER_KEYS.iter().find(|key| key.index == index)?;
        Some(self.sides[bit_slot(key.bit)] & key.side != 0)
    }

    pub(super) fn stash_wheel(&self) -> bool {
        self.tables[Mode::Default as usize].stash_wheel && self.modifier_bits() == Modifiers::CTRL
    }

    pub(super) fn clear_stash_remainder(&mut self) {
        self.stash_remainder = 0;
    }

    pub(super) fn stash_steps(&mut self, delta: i16) -> u16 {
        const WHEEL_DELTA: i32 = 120;
        let total = self.stash_remainder + i32::from(delta);
        self.stash_remainder = total % WHEEL_DELTA;
        (total / WHEEL_DELTA).unsigned_abs() as u16
    }

    pub(super) fn stash_arrow(&self, up: bool) -> u16 {
        let left = up != self.tables[Mode::Default as usize].stash_wheel_reverse;
        if left { 0x14b } else { 0x14d }
    }

    pub(super) fn modifier_bits(&self) -> u8 {
        modifier_bits_from_sides(self.sides)
    }

    pub(super) fn tree_alt_state(&mut self) -> Action {
        self.tree_alt_held = self.alt_held();
        Action {
            key: ActionKey::TreeHide,
            phase: if self.tree_alt_held {
                ActionPhase::Press
            } else {
                ActionPhase::Release
            },
        }
    }

    pub(super) fn tree_alt_change(&mut self, in_tree: bool) -> Option<Action> {
        ((in_tree || self.tree_alt_held) && self.tree_alt_held != self.alt_held())
            .then(|| self.tree_alt_state())
    }

    /// `Shift+N` 같은 퀵메모 단축키는 글자로 적지 않고 입력을 그만두는 데 쓴다. 수정키 없는
    /// 글자 키는 그 글자를 적을 수 있어야 하므로 예외로 두지 않는다.
    pub(super) fn ends_quick_note(&self, mode: Mode, index: u16) -> bool {
        let modifiers = self.modifier_bits();
        modifiers != 0
            && self.tables[mode as usize]
                .get(index, modifiers)
                .is_some_and(|binding| binding.action == ActionKey::QuickNote)
    }

    pub(super) fn new_tree_close_key(&self, index: u16) -> bool {
        self.is_fresh(index)
            && self.tables[Mode::Tree as usize]
                .get(index, self.modifier_bits())
                .is_some_and(|b| b.action == ActionKey::TreeClose)
    }

    fn machine(&mut self, key: ActionKey) -> Option<&mut KeyMachine> {
        self.machines.iter_mut().find(|m| m.key() == key)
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
            digit: None,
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
            let Press::Escape { deadline, modified } = self.slots[slot].press else {
                return None;
            };
            self.slots[slot].release();
            if !can_open {
                EscapeEffect::None
            } else if (ev.time.wrapping_sub(deadline) as i32) < 0 {
                if modified {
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
                || !self.is_fresh(ev.index)
            {
                return None;
            }
            if !accepts_input() {
                self.slots[slot].press = Press::Passed;
                // 게임이 ESC를 받으므로, 닫을 창이 있어도 기다리던 트리 도식은 열지 않는다.
                let effect = if default_without_item_menu {
                    EscapeEffect::InvalidateTree
                } else {
                    EscapeEffect::None
                };
                return Self::verdict(ev, false, None).map(|verdict| (verdict, effect));
            }
            if widget_open {
                self.slots[slot].press = Press::Blocked;
                EscapeEffect::Dismiss
            } else {
                self.slots[slot].press = Press::Escape {
                    deadline: ev.time.wrapping_add(ESC_HOLD_MS),
                    modified: false,
                };
                EscapeEffect::InvalidateTree
            }
        };
        self.publish_escape();
        Self::verdict(ev, true, None).map(|mut verdict| {
            verdict.replay_tap = replay_tap;
            (verdict, effect)
        })
    }

    pub(super) fn take_key(
        &mut self,
        ev: KeyEvent,
        text: Option<TextTarget>,
        accepts_input: impl FnOnce() -> bool,
    ) -> Option<Verdict> {
        let slot = ev.index as usize;
        if ev.ours || !ev.pressed || !self.is_fresh(ev.index) {
            return None;
        }
        if !accepts_input() {
            self.slots[slot].press = Press::Passed;
            return Self::verdict(ev, false, None);
        }
        self.slots[slot].press = text.map_or(Press::Blocked, Press::Text);
        Self::verdict(ev, true, None)
    }

    /// 이 키가 눌린 채가 아니다(자동 반복이 아닌 새 누름).
    pub(super) fn is_fresh(&self, index: u16) -> bool {
        self.slots
            .get(usize::from(index))
            .is_some_and(|slot| matches!(slot.press, Press::Up))
    }

    pub(super) fn repeats_text(&self, index: u16, id: TextTarget) -> bool {
        matches!(self.slots[usize::from(index)].press, Press::Text(owner) if owner == id)
    }

    /// 외부 주입과 물리 입력이 겹치면 먼저 누른 쪽만 자신의 키를 뗄 수 있다.
    pub(super) fn accepts_source(&mut self, index: u16, injected: bool, pressed: bool) -> bool {
        let Some(slot) = self.slots.get_mut(usize::from(index)) else {
            return false;
        };
        if matches!(slot.press, Press::Up | Press::Seeded) {
            slot.injected = injected;
        } else if slot.injected != injected {
            slot.other_down = pressed;
            return false;
        }
        if matches!(slot.press, Press::Seeded) {
            slot.press = Press::Passed;
            // 두 Enter가 공유하는 VK_RETURN을 실제로 누른 쪽만 남긴다.
            if let Some(other) = other_enter(index)
                && matches!(self.slots[other].press, Press::Seeded)
            {
                self.slots[other].press = Press::Up;
            }
        }
        true
    }

    /// 보정이 받은 키면 원래 보정 ID와 반복 여부를 돌려준다.
    pub(super) fn calibration_press(
        &mut self,
        index: u16,
        active: Option<NonZeroU64>,
    ) -> Option<(NonZeroU64, bool)> {
        let press = &mut self.slots.get_mut(usize::from(index))?.press;
        match *press {
            Press::Up => {
                let id = active?;
                *press = Press::Calibration(id);
                Some((id, false))
            }
            Press::Calibration(id) => Some((id, true)),
            Press::Seeded
            | Press::Passed
            | Press::Blocked
            | Press::Text(_)
            | Press::Bound(..)
            | Press::Escape { .. } => None,
        }
    }

    fn escape_deadline(&self) -> Option<u32> {
        if let Press::Escape { deadline, .. } = self.slots[usize::from(ESC_SCAN)].press {
            Some(deadline)
        } else {
            None
        }
    }

    fn publish_escape(&self) {
        let encoded = self.escape_deadline().map_or(0, |deadline| {
            u64::from(deadline.wrapping_sub(ESC_HOLD_MS)) + 1
        });
        self.escape_hold.0.store(encoded, Ordering::Relaxed);
    }

    pub(super) fn cancel_escape(&mut self) {
        let press = &mut self.slots[usize::from(ESC_SCAN)].press;
        if matches!(press, Press::Escape { .. }) {
            *press = Press::Blocked;
            self.publish_escape();
        }
    }

    // 그림 키를 떼고 다음 화면이 게시되기 전에는 숫자키를 가로채지 않는다.
    pub(super) fn picture_held(&self, owner: ActionKey) -> bool {
        self.machines
            .iter()
            .any(|m| m.key() == owner && m.is_hold_open())
    }

    pub(super) fn cancel_picture(&mut self, key: ActionKey) -> Option<Action> {
        self.machine(key)?.cancel_hold()
    }

    pub(super) fn expire_escape(&mut self, now: u32) -> bool {
        if self
            .escape_deadline()
            .is_some_and(|deadline| now.wrapping_sub(deadline) as i32 >= 0)
        {
            self.cancel_escape();
            true
        } else {
            false
        }
    }

    fn update_modifier(&mut self, index: u16, pressed: bool) -> Option<u8> {
        let m = MODIFIER_KEYS.iter().find(|m| m.index == index)?;
        let sides = &mut self.sides[bit_slot(m.bit)];
        if pressed {
            *sides |= m.side;
            if let Press::Escape { modified, .. } = &mut self.slots[usize::from(ESC_SCAN)].press {
                *modified = true;
            }
        } else if !self.slots[usize::from(index)].other_down {
            *sides &= !m.side;
        }
        if self.modifier_bits() != Modifiers::CTRL {
            self.stash_remainder = 0;
        }
        Some(m.bit)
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
        if slot >= KEY_SLOTS {
            return Self::verdict(ev, false, None);
        }

        let modifier = self.update_modifier(ev.index, ev.pressed);
        let in_tree = game_foreground && mode == Mode::Tree;
        let tree_alt = modifier == Some(Modifiers::ALT)
            && (in_tree || self.tree_alt_held)
            && matches!(self.slots[slot].press, Press::Up | Press::Passed);
        if tree_alt || modifier.is_some_and(|bit| bit != Modifiers::ALT) {
            self.slots[slot].pass(ev.pressed);
            let action = if tree_alt {
                self.tree_alt_change(in_tree)
            } else {
                None
            };
            return Self::verdict(ev, false, action);
        }

        if !ev.pressed {
            let press = self.slots[slot].release();
            if matches!(press, Press::Escape { .. }) {
                self.publish_escape();
            }
            if let Press::Bound(binding, modifiers) = press {
                return self.release_binding(ev, binding, modifiers, game_foreground);
            }
            return Self::verdict(ev, press.consumed(), None);
        }
        if !self.is_fresh(ev.index) {
            return Self::verdict(ev, self.slots[slot].press.consumed(), None);
        }
        if !game_foreground || slot >= KEYS {
            self.slots[slot].press = Press::Passed;
            return Self::verdict(ev, false, None);
        }
        let modifiers = if modifier.is_some() {
            0
        } else {
            self.modifier_bits()
        };
        let binding = self.tables[mode as usize].get(ev.index, modifiers);
        if let Some(target) = ev.digit
            && let Some(row) = DigitRow::from_scan(ev.index)
            && (modifiers == 0 || (target.takes_modifiers() && binding.is_none()))
            && !binding.is_some_and(|b| {
                b.kind == BindingKind::HoldTap
                    || matches!(
                        b.action,
                        ActionKey::TreeAscendancy(_) | ActionKey::TreePrev | ActionKey::TreeNext
                    )
            })
        {
            let mut verdict = self.take_key(ev, None, accepts_input)?;
            verdict.digit = verdict.consume.then_some((row, target));
            return Some(verdict);
        }
        let Some(mut binding) = binding else {
            self.slots[slot].press = Press::Passed;
            return Self::verdict(ev, false, None);
        };
        if binding.kind == BindingKind::HoldTap && self.empty_holds.contains(binding.action) {
            self.slots[slot].press = Press::Passed;
            return Self::verdict(ev, false, None);
        }
        let ends_mode = matches!(
            (mode, binding.action),
            (
                Mode::Wheel,
                ActionKey::WheelExit | ActionKey::Omni | ActionKey::Universal
            ) | (Mode::Tree, ActionKey::Omni | ActionKey::TreeClose)
        );
        if binding.consume && !accepts_input() {
            self.slots[slot].press = Press::Passed;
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
        self.slots[slot].press = Press::Bound(binding, modifiers);
        let action = self.feed(binding, true, ev.time);
        let mut verdict = Self::verdict(ev, binding.consume, action)?;
        verdict.ends_mode = ends_mode;
        Some(verdict)
    }

    fn release_binding(
        &mut self,
        ev: KeyEvent,
        binding: Binding,
        modifiers: u8,
        game_foreground: bool,
    ) -> Option<Verdict> {
        if binding.kind != BindingKind::HoldTap {
            let action = self.feed(binding, false, ev.time);
            let mut verdict = Self::verdict(ev, binding.consume, action)?;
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
        let mut verdict = Self::verdict(ev, binding.consume, action)?;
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
            Some(ActionPhase::Pending | ActionPhase::Press | ActionPhase::Release) | None => {}
        }
        Some(verdict)
    }

    pub(super) fn cancel_key(&mut self, index: u16) {
        self.slots[usize::from(index)].press.cancel_binding();
    }

    pub(super) fn cancel_omni(&mut self) {
        // 휠 모드에서도 이미 보낸 Long은 키를 뗄 때 Release로 끝낸다.
        if let Some(machine) = self.machine(ActionKey::Omni)
            && !machine.is_hold_open()
        {
            machine.reset();
        }
    }

    pub fn on_deadline(&mut self, now: u32, mut out: impl FnMut(Action)) {
        for m in &mut self.machines {
            if let Some(a) = m.on_deadline(now) {
                out(a);
            }
        }
    }

    /// 가장 이른 길게 누르기 기한. 부호 있는 거리(`d - now`)로 비교해 순환을 처리하고 이미 지난 기한을 먼저 돌려준다.
    /// 돌려준 기한이 `now` 이전이거나 같으면 즉시 `on_deadline`을 불러야 한다는 뜻이다.
    pub fn next_deadline(&self, now: u32) -> Option<u32> {
        self.machines
            .iter()
            .filter_map(KeyMachine::deadline)
            .chain(self.escape_deadline())
            .min_by_key(|d| d.wrapping_sub(now) as i32)
    }

    pub(super) fn due_deadline(&self, now: u32) -> Option<u32> {
        self.next_deadline(now)
            .filter(|d| d.wrapping_sub(now) as i32 <= 0)
    }

    pub(super) fn seed_held_keys(&mut self, mut is_down: impl FnMut(u16) -> bool) {
        for index in 0..KEY_SLOTS as u16 {
            if self.modifier_down(index).unwrap_or_else(|| is_down(index)) {
                self.reconcile_key(index, true, KeySync::Recovery);
            }
        }
    }

    /// 게임에 넘긴 키를 아직 누르고 있다고 알고 있다.
    pub(super) fn is_passed(&self, index: u16) -> bool {
        let press = self.slots[usize::from(index)].press;
        !matches!(press, Press::Up) && !press.consumed()
    }

    /// 훅 공백 중 처음 누른 키는 게임에 맡긴다. 놓친 뗌은 화면만 닫고 탭을 재생하지 않는다.
    pub(super) fn reconcile_key(
        &mut self,
        index: u16,
        down: bool,
        sync: KeySync,
    ) -> Option<Action> {
        if down
            && let Some(other) = other_enter(index)
            && !matches!(self.slots[other].press, Press::Up | Press::Seeded)
        {
            return None;
        }
        let slot = self.slots.get_mut(usize::from(index))?;
        if down {
            if matches!(slot.press, Press::Up) {
                slot.press = Press::Seeded;
            }
            return None;
        }
        // 차단한 누름은 전경이 바뀌어도 비동기 키 상태에 잡히지 않을 수 있다.
        if sync == KeySync::Foreground && slot.press.consumed() {
            return None;
        }
        slot.other_down = false;
        let previous = slot.release();
        self.end_press(previous)
    }

    pub(super) fn alt_held(&self) -> bool {
        self.modifier_bits() & Modifiers::ALT != 0
    }

    /// 재진입 중 반복이라도 게임에 전달됐으면 뗌도 게임으로 보내야 한다.
    pub(super) fn missed_key(
        &mut self,
        index: u16,
        injected: bool,
        pressed: bool,
    ) -> Option<Action> {
        if !self.accepts_source(index, injected, pressed) {
            return None;
        }
        self.update_modifier(index, pressed);
        let previous = self.slots[usize::from(index)].pass(pressed);
        self.end_press(previous)
    }

    fn end_press(&mut self, previous: Press) -> Option<Action> {
        if matches!(previous, Press::Escape { .. }) {
            self.publish_escape();
        }
        let Press::Bound(binding, _) = previous else {
            return None;
        };
        if binding.kind == BindingKind::HoldTap {
            return self.cancel_picture(binding.action);
        }
        if let Some(machine) = self.machine(binding.action) {
            machine.reset();
        }
        matches!(
            binding.action,
            ActionKey::TreeAscendancy(_)
                | ActionKey::TreeOverview
                | ActionKey::MapInfoRecall
                | ActionKey::Omni
                | ActionKey::RuneNinjaDebug
        )
        .then_some(Action {
            key: binding.action,
            phase: ActionPhase::Release,
        })
    }

    /// 시간 판정만 취소한다. 전경이 바뀌어도 눌린 키와 수정키 상태는 유지한다.
    pub fn reset(&mut self) {
        self.stash_remainder = 0;
        self.cancel_escape();
        for m in &mut self.machines {
            m.reset();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exile_core::{
        input::{build_tables, reserved_hold_digits},
        settings::{Hotkey, Settings},
    };

    #[test]
    fn purchase_keycaps_match_digit_dispatch() {
        let mut settings = Settings::default();
        settings.hotkeys.guide_hint = Some(Hotkey::parse("7").unwrap());
        settings.hotkeys.toggle_settings = Some(Hotkey::parse("6").unwrap());
        for (layout, guide, expected) in [
            ("5", true, &[5, 7][..]),
            ("Ctrl+5", true, &[7][..]),
            ("5", false, &[7][..]),
        ] {
            settings.guide.enabled = guide;
            settings.hotkeys.zone_layout = Some(Hotkey::parse(layout).unwrap());
            let reserved = reserved_hold_digits(&settings);
            assert_eq!(reserved, expected.iter().copied().collect::<DigitRow>());
            let tables = build_tables(&settings, crate::keys::resolve).unwrap();
            let mut dispatcher = Dispatcher::new(tables, 1000, 200, 200);
            for row in 1..=9 {
                let target = DigitTarget::Purchase(73);
                let event = KeyEvent {
                    index: u16::from(row) + 1,
                    pressed: true,
                    time: 100,
                    injected: false,
                    ours: false,
                    digit: Some(target),
                };
                let verdict = dispatcher
                    .on_key(event, true, Mode::Default, OmniProfile::Immediate, || true)
                    .unwrap();
                assert_eq!(
                    verdict.digit,
                    (!reserved.contains(row)).then_some((row, target))
                );
            }
        }
    }

    #[test]
    fn rejected_digit_passes_repeats_and_release_until_a_new_press() {
        let tables = build_tables(&Settings::default(), crate::keys::resolve).unwrap();
        let mut dispatcher = Dispatcher::new(tables, 1000, 200, 200);
        let target = DigitTarget::Purchase(73);
        for (pressed, ready, consumed) in [
            (true, false, false),
            (true, true, false),
            (false, true, false),
            (true, true, true),
            (false, false, true),
        ] {
            let event = KeyEvent {
                index: 2,
                pressed,
                time: 100,
                injected: false,
                ours: false,
                digit: Some(target),
            };
            let verdict = dispatcher
                .on_key(event, true, Mode::Default, OmniProfile::Immediate, || ready)
                .unwrap();
            assert_eq!(verdict.consume, consumed);
            assert_eq!(verdict.digit, (pressed && consumed).then_some((1, target)));
        }
    }

    #[test]
    fn identical_press_after_reinstall_does_not_inherit_a_release() {
        let stats = HookStats::default();
        let press = PrimaryPress {
            time: 4,
            point: PhysicalPoint { x: -40, y: 60 },
        };
        stats.mouse_state.store(1, Ordering::Release);
        stats.primary_button(PrimaryEvent::Down(press));
        stats.primary_button(PrimaryEvent::Up(press.point));
        stats.primary_button(PrimaryEvent::Cancel);
        stats.mouse_state.store(0, Ordering::Release);
        assert_eq!(stats.primary_buttons().released(press), Some(press.point));
        stats.mouse_state.store(1, Ordering::Release);
        stats.primary_button(PrimaryEvent::Down(press));
        let buttons = stats.primary_buttons();
        assert_eq!(buttons.held, Some(press));
        assert_eq!(buttons.released(press), None);
        stats.primary_button(PrimaryEvent::Cancel);
        assert_eq!(stats.primary_buttons().released(press), None);
    }

    #[test]
    fn missed_primary_release_invalidates_the_press_without_blocking_the_hook() {
        let stats = HookStats::default();
        stats.mouse_state.store(1, Ordering::Release);
        let press = PrimaryPress {
            time: 4,
            point: PhysicalPoint { x: -40, y: 60 },
        };
        stats.primary_button(PrimaryEvent::Down(press));
        let read = stats.primary.lock().unwrap();
        stats.primary_button(PrimaryEvent::Up(press.point));
        drop(read);
        assert_eq!(stats.primary_buttons(), PrimaryButtons::default());
        assert!(stats.mouse_hook_installed());
        let next = PrimaryPress { time: 8, ..press };
        stats.primary_button(PrimaryEvent::Down(next));
        assert_eq!(stats.primary_buttons().held, Some(next));
    }

    #[test]
    fn escape_hold_publishes_only_the_pending_menu_press() {
        let tables = build_tables(&Settings::default(), crate::keys::resolve).unwrap();
        let mut dispatcher = Dispatcher::new(tables, 1000, 200, 200);
        let hold = Arc::clone(&dispatcher.escape_hold);
        let key = |dispatcher: &mut Dispatcher, pressed, time, widget_open| {
            let ev = KeyEvent {
                index: ESC_SCAN,
                pressed,
                time,
                injected: false,
                ours: false,
                digit: None,
            };
            dispatcher.widget_escape(ev, true, true, widget_open, || true)
        };

        assert_eq!(hold.pressed_at(), None);
        key(&mut dispatcher, true, 0, false).unwrap();
        assert_eq!(hold.pressed_at(), Some(0));
        assert!(key(&mut dispatcher, true, 5, false).is_none());
        assert_eq!(hold.pressed_at(), Some(0));
        let (tap, _) = key(&mut dispatcher, false, 10, false).unwrap();
        assert!(tap.replay_tap.is_some());
        assert_eq!(hold.pressed_at(), None);

        let start = u32::MAX;
        key(&mut dispatcher, true, start, false).unwrap();
        assert_eq!(hold.pressed_at(), Some(start));
        let deadline = start.wrapping_add(ESC_HOLD_MS);
        assert_eq!(dispatcher.due_deadline(start), None);
        assert_eq!(dispatcher.due_deadline(deadline), Some(deadline));
        assert_eq!(dispatcher.due_deadline(deadline + 1), Some(deadline));
        assert!(dispatcher.expire_escape(deadline));
        assert_eq!(hold.pressed_at(), None);
        dispatcher.reconcile_key(ESC_SCAN, false, KeySync::Recovery);
        key(&mut dispatcher, true, 300, false).unwrap();
        dispatcher.reset();
        assert_eq!(hold.pressed_at(), None);
        dispatcher.reconcile_key(ESC_SCAN, false, KeySync::Recovery);
        key(&mut dispatcher, true, 320, false).unwrap();
        dispatcher.reconcile_key(ESC_SCAN, false, KeySync::Recovery);
        assert_eq!(hold.pressed_at(), None);
        key(&mut dispatcher, true, 350, false).unwrap();
        dispatcher.missed_key(ESC_SCAN, false, false);
        assert_eq!(hold.pressed_at(), None);
        key(&mut dispatcher, true, 400, true).unwrap();
        assert_eq!(hold.pressed_at(), None);
    }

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
                digit: None,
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
            ActionKey::TreeAscendancy(2),
            ActionKey::TreeAscendancy(3),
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
            alt: false,
            mode_ticket: 0,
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
