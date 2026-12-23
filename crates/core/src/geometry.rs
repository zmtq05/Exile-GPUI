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
    pub fn size(&self) -> PhysicalSize {
        PhysicalSize {
            width: self.width,
            height: self.height,
        }
    }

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

/// 화면비가 12:5를 넘을 때 게임 창 왼쪽에 생기는 검은 띠의 너비.
pub(crate) fn pillarbox_offset(width: u32, height: u32) -> i32 {
    ((f64::from(width) - f64::from(height) * 12. / 5.).max(0.) / 2.).round() as i32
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

/// `rect`를 `start`에서 `cursor`까지 끈 만큼 옮긴 뒤 `client` 안에 가둔다.
pub fn drag_into(
    rect: PhysicalRect,
    start: PhysicalPoint,
    cursor: PhysicalPoint,
    client: PhysicalRect,
) -> PhysicalRect {
    clamp_into(
        PhysicalRect {
            x: rect.x.saturating_add(cursor.x.saturating_sub(start.x)),
            y: rect.y.saturating_add(cursor.y.saturating_sub(start.y)),
            ..rect
        },
        client,
    )
}

pub fn physical_height_ceil(logical: f32, scale: f32) -> u32 {
    (logical * scale).ceil() as u32
}

#[cfg(test)]
mod tests {
    #[test]
    fn measured_height_rounds_up_at_fractional_scale() {
        assert_eq!(super::physical_height_ceil(16.1, 1.25), 21);
        assert_eq!(super::physical_height_ceil(16., 1.5), 24);
    }
}
