#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionKey {
    GuidePrev,
    GuideNext,
    GuideHint,
    ZoneLayout,
    Omni,
    RuneNinjaDebug,
    Universal,
    ToggleGuide,
    ToggleGuideSelect,
    ToggleSettings,
    MenuWidget,
    ToggleDebug,
    ToggleCheatSheet,
    ToggleAnoints,
    ToggleNotepad,
    QuickNote,
    ToggleAlarm,
    ToggleMapTracker,
    MapInfoRecall,
    PortalReminder,
    ChatMacro(crate::chat_macros::ChatGroupId),
    TreePrev,
    TreeNext,
    TreeAscendancy(u8),
    TreeOverview,
    TreeHide,
    TreeClose,
    WheelExit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionPhase {
    Press,
    Release,
    /// 짧게/길게 판정할 omni의 누름 알림. 판정 결과는 나중에 따로 온다.
    Pending,
    Short,
    Long,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Action {
    pub key: ActionKey,
    pub phase: ActionPhase,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RawKey {
    Down,
    Up,
}

#[derive(Clone, Copy, Debug)]
enum State {
    Idle,
    Down { t0: u32 },
    LongFired { t0: u32 },
}

/// 32비트 틱 순환을 허용하고, 시작보다 앞선 시각의 경과값은 0으로 본다.
pub fn elapsed_ticks(started: u32, now: u32) -> u32 {
    (now.wrapping_sub(started) as i32).max(0) as u32
}

/// 짧게/길게 누르기 판정. 시각은 32비트 밀리초이며 순환은 `wrapping_sub`로 처리한다.
#[derive(Clone, Debug)]
pub struct KeyMachine {
    key: ActionKey,
    long_press_ms: u32,
    state: State,
}

impl KeyMachine {
    /// `long_press_ms`는 2^31 미만이어야 한다(부호 있는 거리로 비교한다). 설정은 1..=60000으로 제한한다.
    pub fn new(key: ActionKey, long_press_ms: u32) -> Self {
        KeyMachine {
            key,
            long_press_ms,
            state: State::Idle,
        }
    }

    pub fn key(&self) -> ActionKey {
        self.key
    }

    fn action(&self, phase: ActionPhase) -> Option<Action> {
        Some(Action {
            key: self.key,
            phase,
        })
    }

    pub fn on_event(&mut self, ev: RawKey, now: u32) -> Option<Action> {
        match (self.state, ev) {
            (State::Idle, RawKey::Down) => {
                self.state = State::Down { t0: now };
                None
            }
            (State::Down { t0 }, RawKey::Up) => {
                self.state = State::Idle;
                let phase = if elapsed_ticks(t0, now) < self.long_press_ms {
                    ActionPhase::Short
                } else {
                    ActionPhase::Long
                };
                self.action(phase)
            }
            (State::LongFired { .. }, RawKey::Up) => {
                self.state = State::Idle;
                None
            }
            _ => None,
        }
    }

    /// 뗌이 늦게 배달되더라도 입력 시각이 기한 전이면 짧은 탭이다.
    pub fn on_hold_event(&mut self, ev: RawKey, now: u32) -> Option<Action> {
        if let (State::LongFired { t0 }, RawKey::Up) = (self.state, ev) {
            self.reset();
            return self.action(if elapsed_ticks(t0, now) < self.long_press_ms {
                ActionPhase::Short
            } else {
                ActionPhase::Release
            });
        }
        self.on_event(ev, now)
    }

    pub fn is_hold_open(&self) -> bool {
        matches!(self.state, State::LongFired { .. })
    }

    /// 누름 판정을 취소하고, 이미 열린 동작만 닫는다.
    pub fn cancel_hold(&mut self) -> Option<Action> {
        let opened = self.is_hold_open();
        self.reset();
        if opened {
            self.action(ActionPhase::Release)
        } else {
            None
        }
    }

    pub fn on_deadline(&mut self, now: u32) -> Option<Action> {
        match self.state {
            State::Down { t0 } if elapsed_ticks(t0, now) >= self.long_press_ms => {
                self.state = State::LongFired { t0 };
                self.action(ActionPhase::Long)
            }
            State::Idle | State::Down { .. } | State::LongFired { .. } => None,
        }
    }

    pub fn deadline(&self) -> Option<u32> {
        match self.state {
            State::Down { t0 } => Some(t0.wrapping_add(self.long_press_ms)),
            State::Idle | State::LongFired { .. } => None,
        }
    }

    pub fn reset(&mut self) {
        self.state = State::Idle;
    }
}
