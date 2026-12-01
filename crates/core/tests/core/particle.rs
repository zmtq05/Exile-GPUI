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

#[test]
fn typed_names_keep_color_and_particle_is_plain() {
    use std::{collections::BTreeMap, path::Path};

    use exile_core::{
        datapack::{DataPack, GemColor, NameEntry},
        guide::{SpanKind, parse_template, render_spans},
        ids::GemId,
    };

    let mut pack = DataPack::load(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/datapack-mini"),
        exile_core::game::Game::Poe1,
    )
    .unwrap();
    let fireball = GemId::from("Metadata/Items/Gems/SkillGemFireball");
    pack.gems.get_mut(&fireball).unwrap().color = GemColor::Int;
    pack.names.gems.insert(
        "no-color".into(),
        NameEntry {
            ko: "무속성 젬".into(),
            en: "Uncolored Gem".into(),
        },
    );
    let refs = [
        ("area", "area:1_1_town"),
        ("quest", "quest:a1q1"),
        ("npc", "npc:Metadata/NPC/Act1/Tarkleigh"),
        (
            "boss",
            "monster:Metadata/Monsters/ZombieBoss/ZombieBossHillockNormal",
        ),
        ("fireball", "gem:Metadata/Items/Gems/SkillGemFireball"),
        ("white", "gem:no-color"),
        ("bad", "monster:missing"),
        ("invalid", "not-a-ref"),
    ]
    .map(|(key, value)| (key.into(), value.into()));
    let refs = BTreeMap::from(refs);
    let pieces = parse_template(
        "➞ {area} {quest} {npc} {boss:을} {fireball:과} {white} {bad:은} {invalid:을} {absent:이}",
    )
    .unwrap();
    let spans = render_spans(&pieces, &refs, &pack);
    assert_eq!(
        spans.iter().map(|s| s.text.as_str()).collect::<String>(),
        "➞ 라이온아이 초소 눈 앞의 적 타클레이 힐록을 화염구와 무속성 젬 {bad} {invalid} {absent}"
    );
    assert_eq!(
        spans
            .iter()
            .filter(|s| s.kind != SpanKind::Plain)
            .map(|s| s.kind)
            .collect::<Vec<_>>(),
        [
            SpanKind::Area,
            SpanKind::Quest,
            SpanKind::Npc,
            SpanKind::Monster,
            SpanKind::Gem(GemColor::Int),
            SpanKind::Gem(GemColor::White),
        ]
    );
    let by_character = spans
        .iter()
        .flat_map(|s| s.text.chars().map(|c| (c, s.kind)))
        .collect::<Vec<_>>();
    for text in ["을 ", "와 ", " {bad} {invalid} {absent}"] {
        let expected: Vec<_> = text.chars().map(|c| (c, SpanKind::Plain)).collect();
        assert!(by_character.windows(expected.len()).any(|w| w == expected));
    }
}
