//! 화면, 복사 문구, 데이터 팩의 숫자 표기.

/// 소수점 아래 최대 `places`자리까지 표시한다. 정수의 0은 보존하고 음의 0은 0으로 쓴다.
/// 거래 시세처럼 별도 반올림 규칙이 있는 값은 먼저 그 규칙을 적용한다.
pub fn decimal(value: impl Into<f64>, places: usize) -> String {
    // 모든 유한한 f64는 2⁻¹⁰⁷⁴의 정수배여서 그 뒤의 소수 자리는 전부 0이다.
    let places = places.min(1074);
    let mut text = format!("{:.*}", places, value.into());
    if places > 0 {
        text.truncate(text.trim_end_matches('0').trim_end_matches('.').len());
    }
    if text == "-0" {
        text.remove(0);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_fractional_zeros_are_optional() {
        assert_eq!(decimal(1200., 0), "1200");
        assert_eq!(decimal(1200., 3), "1200");
        assert_eq!(decimal(9.99, 1), "10");
        assert_eq!(decimal(1.205, 3), "1.205");
        assert_eq!(decimal(-1.2, 2), "-1.2");
        assert_eq!(decimal(-0.004, 2), "0");
        assert_eq!(decimal(-0., 0), "0");
        assert_eq!(decimal(11.25_f32, 1), "11.2");
    }
}
