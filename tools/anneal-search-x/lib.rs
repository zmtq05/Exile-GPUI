/// 한쪽 x 경계를 [0, limit]에 고정한다. limit은 0 이상이어야 한다.
pub fn clip_x(raw: i64, limit: i64) -> i64 {
    if raw < 0 {
        0
    } else if raw > limit {
        limit
    } else {
        raw
    }
}
