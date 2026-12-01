use super::placeholder::Particle;

pub fn choose(word: &str, p: Particle) -> &'static str {
    let last = word
        .chars()
        .rev()
        .find(|c| !matches!(c, ')' | ']' | '}' | '\'' | '"' | '’' | '”' | '.'));
    let jong = match last {
        Some(c @ '\u{AC00}'..='\u{D7A3}') => Some((u32::from(c) - 0xAC00) % 28),
        Some('0' | '3' | '6') => Some(1),
        Some('1' | '7' | '8') => Some(8),
        Some('2' | '4' | '5' | '9') => Some(0),
        _ => None,
    };
    let (batchim, no_batchim, unknown) = match p {
        Particle::Eul => ("을", "를", "을(를)"),
        Particle::I => ("이", "가", "이(가)"),
        Particle::Eun => ("은", "는", "은(는)"),
        Particle::Gwa => ("과", "와", "과(와)"),
        Particle::Euro => ("으로", "로", "으로(로)"),
        Particle::A => ("아", "야", "아(야)"),
    };
    match jong {
        None => unknown,
        Some(0) => no_batchim,
        Some(8) if p == Particle::Euro => no_batchim,
        Some(_) => batchim,
    }
}
