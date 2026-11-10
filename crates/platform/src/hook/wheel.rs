//! 휠 전송 간격과 무입력 만료 판정. 콜백에서 할당하거나 기다리지 않는다.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseEvent {
    Wheel { up: bool },
}

pub struct WheelGate {
    throttle_ms: u32,
    last_sent: Option<u32>,
    last_input: u32,
}

impl WheelGate {
    pub fn new(throttle_ms: u32, now: u32) -> Self {
        Self {
            throttle_ms,
            last_sent: None,
            last_input: now,
        }
    }

    /// 반환값이 없어도 호출자는 휠 입력을 막는다.
    pub fn on_wheel(&mut self, up: bool, now: u32) -> Option<MouseEvent> {
        self.last_input = now;
        if self
            .last_sent
            .is_some_and(|last| now.wrapping_sub(last) < self.throttle_ms)
        {
            return None;
        }
        self.last_sent = Some(now);
        Some(MouseEvent::Wheel { up })
    }

    pub fn idle_expired(&self, now: u32) -> bool {
        now.wrapping_sub(self.last_input) >= 10_000
    }
}
