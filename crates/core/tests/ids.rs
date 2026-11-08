use exile_core::ids::*;

#[test]
fn parses_kinds() {
    assert_eq!(
        TypedRef::parse("area:1_1_3").unwrap(),
        TypedRef::Area(AreaId("1_1_3".into()))
    );
    let n = TypedRef::parse("npc:Metadata/NPC/Act1/Tarkleigh").unwrap();
    assert_eq!((n.kind(), n.id()), ("npc", "Metadata/NPC/Act1/Tarkleigh"));
    assert_eq!(n.to_string(), "npc:Metadata/NPC/Act1/Tarkleigh");
}

#[test]
fn ref_errors() {
    assert_eq!(TypedRef::parse("1_1_3"), Err(RefError::MissingColon));
    assert_eq!(
        TypedRef::parse("item:x"),
        Err(RefError::UnknownKind("item".into()))
    );
    assert_eq!(TypedRef::parse("area:"), Err(RefError::EmptyId));
}

#[test]
fn ids_serialize_as_plain_strings() {
    assert_eq!(
        serde_json::to_string(&AreaId("1_1_1".into())).unwrap(),
        "\"1_1_1\""
    );
}
