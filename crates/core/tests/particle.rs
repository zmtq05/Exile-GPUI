use exile_core::guide::Particle::{A, Eul, Eun, Euro, Gwa, I};
use exile_core::guide::particle::choose;

#[test]
fn batchim_and_no_batchim() {
    for (particle, batchim, no_batchim) in [
        (Eul, "을", "를"),
        (I, "이", "가"),
        (Eun, "은", "는"),
        (Gwa, "과", "와"),
        (A, "아", "야"),
    ] {
        assert_eq!(choose("힐록", particle), batchim);
        assert_eq!(choose("네사", particle), no_batchim);
    }
}

#[test]
fn rieul_takes_ro() {
    assert_eq!(choose("동굴", Euro), "로");
    assert_eq!(choose("해안", Euro), "으로");
    assert_eq!(choose("네사", Euro), "로");
}

#[test]
fn digits_read_in_korean() {
    for (word, eul, euro) in [
        ("0", "을", "으로"),
        ("1", "을", "로"),
        ("2", "를", "로"),
        ("3", "을", "으로"),
        ("4", "를", "로"),
        ("5", "를", "로"),
        ("6", "을", "으로"),
        ("7", "을", "로"),
        ("8", "을", "로"),
        ("9", "를", "로"),
    ] {
        assert_eq!(choose(word, Eul), eul, "{word}");
        assert_eq!(choose(word, Euro), euro, "{word}");
    }
}

#[test]
fn latin_gives_both_forms() {
    for (particle, both) in [
        (Eul, "을(를)"),
        (I, "이(가)"),
        (Eun, "은(는)"),
        (Gwa, "과(와)"),
        (Euro, "으로(로)"),
        (A, "아(야)"),
    ] {
        assert_eq!(choose("Hillock", particle), both);
    }
    assert_eq!(choose("", I), "이(가)");
    assert_eq!(choose(")", Euro), "으로(로)");
}

#[test]
fn trailing_closers_skipped() {
    assert_eq!(choose("힐록(보스)", Eul), "를");
    assert_eq!(choose("\"동굴\".", Euro), "로");
    assert_eq!(choose("네사’", Gwa), "와");
    assert_eq!(choose("힐록)]}'\"’”.", Eul), "을");
    assert_eq!(choose(")]}'\"’”.", Eul), "을(를)");
}

#[test]
fn only_hangul_syllables_and_digits_have_known_endings() {
    assert_eq!(choose("가", Eul), "를");
    assert_eq!(choose("힣", Eul), "을");
    for word in ["ㄹ", "ᄀ", "힤", "힐록!", "힐록 ", "７", "🦀"] {
        assert_eq!(choose(word, Eul), "을(를)", "{word}");
    }
}
