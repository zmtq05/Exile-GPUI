//! 철자가 비슷한 `Id` 후보.

/// 두 문자열의 글자 단위 편집 거리.
fn distance(a: &[char], b: &[char]) -> usize {
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0; b.len() + 1];
    for (i, ca) in a.iter().enumerate() {
        cur[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let sub = prev[j] + usize::from(ca != cb);
            cur[j + 1] = sub.min(prev[j + 1] + 1).min(cur[j] + 1);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

/// 후보는 `(Id, en, ko)`. 점수는 세 문자열과의 편집 거리 중 최소이고,
/// `max(3, query 글자 수 / 3)` 이하인 것만 점수·`Id` 순으로 최대 3개를 돌려준다.
pub fn suggest<'a>(
    query: &str,
    candidates: impl Iterator<Item = (&'a str, &'a str, &'a str)>,
) -> Vec<String> {
    let q: Vec<char> = query.chars().collect();
    let limit = 3.max(q.len() / 3);
    let mut scored: Vec<(usize, &str)> = candidates
        .filter_map(|(id, en, ko)| {
            let score = [id, en, ko]
                .into_iter()
                .map(|s| {
                    let s: Vec<char> = s.chars().collect();
                    if s.len().abs_diff(q.len()) > limit {
                        usize::MAX
                    } else {
                        distance(&q, &s)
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
