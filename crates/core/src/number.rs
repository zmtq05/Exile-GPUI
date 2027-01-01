//! 화면, 복사 문구, 데이터 팩의 숫자 표기.

pub(crate) fn parse_digits(text: &str) -> Option<u64> {
    text.bytes()
        .all(|byte| byte.is_ascii_digit())
        .then(|| text.parse().ok())
        .flatten()
}

pub(crate) fn clock_seconds<'a>(parts: impl Iterator<Item = &'a str>) -> Option<u64> {
    let mut seconds = 0u64;
    let mut count = 0;
    for part in parts {
        count += 1;
        if count > 3 {
            return None;
        }
        seconds = seconds.checked_mul(60)?.checked_add(parse_digits(part)?)?;
    }
    (count >= 2).then_some(seconds)
}

pub(crate) fn parse_grouped<T: std::str::FromStr>(text: &str) -> Option<T> {
    if !text.contains(',') {
        return text.parse().ok();
    }
    let unsigned = text.strip_prefix(['+', '-']).unwrap_or(text);
    let integer = match unsigned.split_once('.') {
        Some((_, fraction)) if fraction.contains(',') => return None,
        Some((whole, _)) => whole,
        None => unsigned,
    };
    for (i, group) in integer.split(',').enumerate() {
        let valid_len = if i == 0 {
            (1..=3).contains(&group.len())
        } else {
            group.len() == 3
        };
        if !valid_len || !group.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
    }
    text.replace(',', "").parse().ok()
}

pub(crate) fn leading_number<T: std::str::FromStr>(text: &str) -> Option<T> {
    let text = text.trim_start();
    let digits = text.strip_prefix(['+', '-']).unwrap_or(text);
    let len = digits
        .bytes()
        .take_while(|c| c.is_ascii_digit() || matches!(c, b',' | b'.'))
        .count();
    let end = text.len() - digits.len() + len;
    parse_grouped(&text[..end])
}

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
