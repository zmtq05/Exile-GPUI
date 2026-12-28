use crate::copy::feature;

pub(super) fn former_label(label: &str) -> Option<String> {
    let mut former = None;
    for (current, old) in [
        (feature::OMNI_KEY, "만능 키"),
        (feature::HOLD_VIEW, "모아 보기"),
        (feature::QUICK_MENU, "빠른 메뉴"),
        (feature::QUICK_NOTE, "빠른 메모"),
        (feature::GUIDE_HINT, "그림 힌트"),
        (feature::RUNE_PRICES, "룬형성 시세"),
    ] {
        if label.contains(current) {
            former = Some(former.as_deref().unwrap_or(label).replace(current, old));
        }
    }
    former
}
