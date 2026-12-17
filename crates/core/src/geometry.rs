#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PhysicalPoint {
    pub x: i32,
    pub y: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PhysicalRect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PhysicalSize {
    pub width: u32,
    pub height: u32,
}

impl PhysicalRect {
    pub fn center(&self) -> PhysicalPoint {
        PhysicalPoint {
            x: (self.x as i64 + (self.width / 2) as i64) as i32,
            y: (self.y as i64 + (self.height / 2) as i64) as i32,
        }
    }

    pub fn contains(&self, point: PhysicalPoint) -> bool {
        let x = i64::from(point.x) - i64::from(self.x);
        let y = i64::from(point.y) - i64::from(self.y);
        (0..i64::from(self.width)).contains(&x) && (0..i64::from(self.height)).contains(&y)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LogicalRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

pub fn physical_to_logical(physical: f32, scale: f32) -> f32 {
    physical / scale
}

pub fn to_logical(rect: PhysicalRect, scale: f32) -> LogicalRect {
    LogicalRect {
        x: physical_to_logical(rect.x as f32, scale),
        y: physical_to_logical(rect.y as f32, scale),
        width: physical_to_logical(rect.width as f32, scale),
        height: physical_to_logical(rect.height as f32, scale),
    }
}

pub fn to_physical(rect: LogicalRect, scale: f32) -> PhysicalRect {
    PhysicalRect {
        x: (rect.x * scale).round() as i32,
        y: (rect.y * scale).round() as i32,
        width: (rect.width * scale).round() as u32,
        height: (rect.height * scale).round() as u32,
    }
}

/// 크기를 먼저 `client` 이하로 줄이고, 그다음 위치를 `client` 안으로 민다.
pub fn clamp_into(rect: PhysicalRect, client: PhysicalRect) -> PhysicalRect {
    let width = rect.width.min(client.width);
    let height = rect.height.min(client.height);
    let max_x = client.x as i64 + (client.width - width) as i64;
    let max_y = client.y as i64 + (client.height - height) as i64;
    PhysicalRect {
        x: (rect.x as i64).clamp(client.x as i64, max_x) as i32,
        y: (rect.y as i64).clamp(client.y as i64, max_y) as i32,
        width,
        height,
    }
}

pub fn physical_height_ceil(logical: f32, scale: f32) -> u32 {
    (logical * scale).ceil() as u32
}

/// 게임 클라이언트 영역이 모니터 전체와 같으면(테두리 없는 전체 화면) `Some(true)`, 다르면(창 모드)
/// `Some(false)`. 최소화되어 크기가 0이면 판단하지 않는다. 독점 전체 화면도 모니터 전체를 덮으므로
/// 여기서는 테두리 없는 전체 화면과 구별하지 않는다.
pub fn fills_monitor(client: PhysicalRect, monitor: PhysicalRect) -> Option<bool> {
    (client.width != 0 && client.height != 0).then_some(client == monitor)
}

#[cfg(test)]
mod tests {
    #[test]
    fn fills_monitor_only_when_the_client_matches_the_whole_monitor() {
        use super::{PhysicalRect, fills_monitor};
        let monitor = PhysicalRect {
            x: 1920,
            y: 0,
            width: 2560,
            height: 1440,
        };
        assert_eq!(fills_monitor(monitor, monitor), Some(true));
        let windowed = PhysicalRect {
            x: 1928,
            y: 31,
            width: 2544,
            height: 1401,
        };
        assert_eq!(fills_monitor(windowed, monitor), Some(false));
        let other_monitor = PhysicalRect { x: 0, ..monitor };
        assert_eq!(fills_monitor(other_monitor, monitor), Some(false));
        let minimized = PhysicalRect {
            x: -32000,
            y: -32000,
            width: 0,
            height: 0,
        };
        assert_eq!(fills_monitor(minimized, monitor), None);
    }

    #[test]
    fn measured_height_rounds_up_at_fractional_scale() {
        assert_eq!(super::physical_height_ceil(16.1, 1.25), 21);
        assert_eq!(super::physical_height_ceil(16., 1.5), 24);
    }
}
