//! 철자가 비슷한 `Id` 후보.

/// 후보는 `(Id, en, ko)`. 점수는 세 문자열과의 편집 거리 중 최소이고,
/// `max(3, query 글자 수 / 3)` 이하인 것만 점수·`Id` 순으로 최대 3개를 돌려준다.
pub fn suggest<'a>(
    query: &str,
    candidates: impl Iterator<Item = (&'a str, &'a str, &'a str)>,
) -> Vec<String> {
    let query_len = query.chars().count();
    let limit = 3.max(query_len / 3);
    let mut scored: Vec<(usize, &str)> = candidates
        .filter_map(|(id, en, ko)| {
            let score = [id, en, ko]
                .into_iter()
                .map(|s| {
                    if s.chars().count().abs_diff(query_len) > limit {
                        usize::MAX
                    } else {
                        strsim::levenshtein(query, s)
                    }
                })
                .min()?;
            (score <= limit).then_some((score, id))
        })
        .collect();
    scored.sort_unstable();
    scored
        .into_iter()
        .take(3)
        .map(|(_, id)| id.to_owned())
        .collect()
}
