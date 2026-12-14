/// 후보는 `(Id, en, ko)`. 점수는 세 문자열과의 편집 거리 중 최소이고,
/// `max(3, query 글자 수 / 3)` 이하인 것만 점수·`Id` 순으로 최대 3개를 돌려준다.
pub fn suggest<'a>(
    query: &str,
    candidates: impl Iterator<Item = (&'a str, &'a str, &'a str)>,
) -> Vec<String> {
    let query_ascii = query.is_ascii();
    let query_bytes = query.as_bytes();
    let mut query_chars: Option<Vec<char>> = (!query_ascii).then(|| query.chars().collect());
    let query_len = if query_ascii {
        query_bytes.len()
    } else {
        query_chars.as_ref().unwrap().len()
    };
    let limit = 3.max(query_len / 3);
    let outside = limit + 1;
    let min_bytes = query_len.saturating_sub(limit);
    let max_chars = query_len + limit;
    let peq = (query_ascii && query_len <= 64).then(|| build_ascii_peq(query_bytes));

    let mut chars = Vec::new();
    let mut previous = vec![0; query_len + 1];
    let mut current = vec![0; query_len + 1];
    let mut best = [(outside, ""); 3];

    for (id, en, ko) in candidates {
        let mut score = outside;
        for name in [id, en, ko] {
            if name.len() < min_bytes {
                continue;
            }
            let d = if query_ascii && name.is_ascii() {
                let nb = name.as_bytes();
                if nb.len().abs_diff(query_len) > limit {
                    outside
                } else if let Some(peq) = &peq {
                    myers_ascii_distance(peq, query_len, nb).min(outside)
                } else {
                    distance(query_bytes, nb, limit, &mut previous, &mut current)
                }
            } else {
                if name.len() > max_chars * 4 {
                    continue;
                }
                let char_len = name
                    .as_bytes()
                    .iter()
                    .filter(|&&b| (b & 0xC0) != 0x80)
                    .count();
                if char_len.abs_diff(query_len) > limit {
                    continue;
                }
                chars.clear();
                chars.extend(name.chars());
                let q_chars = query_chars
                    .get_or_insert_with(|| query_bytes.iter().map(|&b| char::from(b)).collect());
                distance(q_chars, &chars, limit, &mut previous, &mut current)
            };
            score = score.min(d);
            if score == 0 {
                break;
            }
        }
        let entry = (score, id);
        if let Some(at) = best.iter().position(|&other| entry < other) {
            best[at..].rotate_right(1);
            best[at] = entry;
        }
    }

    best.into_iter()
        .take_while(|&(score, _)| score <= limit)
        .map(|(_, id)| id.to_owned())
        .collect()
}

fn build_ascii_peq(query: &[u8]) -> [u64; 128] {
    let mut peq = [0u64; 128];
    for (i, &b) in query.iter().enumerate() {
        peq[usize::from(b)] |= 1u64 << i;
    }
    peq
}

/// Myers' bit-parallel exact Levenshtein distance for ASCII strings with `query_len <= 64`.
fn myers_ascii_distance(peq: &[u64; 128], query_len: usize, candidate: &[u8]) -> usize {
    if query_len == 0 {
        return candidate.len();
    }
    let mut pv = !0u64;
    let mut mv = 0u64;
    let mut score = query_len;
    let high_bit = 1u64 << (query_len - 1);
    for &b in candidate {
        let eq = peq[usize::from(b)];
        let xv = eq | mv;
        let xh = (((eq & pv).wrapping_add(pv)) ^ pv) | eq;
        let mut ph = mv | !(xh | pv);
        let mut mh = pv & xh;
        if (ph & high_bit) != 0 {
            score += 1;
        } else if (mh & high_bit) != 0 {
            score -= 1;
        }
        ph = (ph << 1) | 1;
        mh <<= 1;
        pv = mh | !(xv | ph);
        mv = ph & xv;
    }
    score
}

/// Banded Levenshtein distance capped at `limit + 1`. `previous` and `current`
/// need `query.len() + 1` cells and may hold stale values from an earlier call.
fn distance<'a, T: PartialEq>(
    query: &[T],
    candidate: &[T],
    limit: usize,
    mut previous: &'a mut [usize],
    mut current: &'a mut [usize],
) -> usize {
    let outside = limit + 1;
    let width = query.len();
    if candidate.len().abs_diff(width) > limit {
        return outside;
    }

    for (column, cell) in previous.iter_mut().take(limit + 2).enumerate() {
        *cell = column;
    }
    for (index, ch) in candidate.iter().enumerate() {
        let row = index + 1;
        let left = row.saturating_sub(limit);
        let right = (row + limit).min(width);
        current[left.saturating_sub(1)] = if left == 0 { row } else { outside };
        if right < width {
            current[right + 1] = outside;
        }
        let mut minimum = current[left.saturating_sub(1)];
        for column in left.max(1)..=right {
            let cost = usize::from(query[column - 1] != *ch);
            current[column] = (previous[column - 1] + cost)
                .min(previous[column] + 1)
                .min(current[column - 1] + 1);
            minimum = minimum.min(current[column]);
        }
        if minimum > limit {
            return outside;
        }
        std::mem::swap(&mut previous, &mut current);
    }
    previous[width].min(outside)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn banded_distance_matches_unicode_reference_with_reused_rows() {
        let words = [
            "",
            "a",
            "지도",
            "지하도",
            "ab지도",
            "ab🗺️",
            "aabb",
            "aaaa",
            "bbbb",
            "길게 쓴 지도",
        ];
        for query in words {
            let chars: Vec<_> = query.chars().collect();
            let mut previous = vec![0; chars.len() + 1];
            let mut current = previous.clone();
            for limit in 0..=4 {
                for candidate in words {
                    let candidate_chars: Vec<_> = candidate.chars().collect();
                    assert_eq!(
                        distance(&chars, &candidate_chars, limit, &mut previous, &mut current),
                        strsim::levenshtein(query, candidate).min(limit + 1),
                        "{query:?} versus {candidate:?}, limit {limit}",
                    );
                }
            }
        }
    }

    #[test]
    fn banded_distance_matches_reference_for_long_ascii_bytes() {
        // Queries over 64 bytes skip the bit-parallel path and use the banded rows.
        let base = "Synthetic_Quest_Step_With_A_Deliberately_Long_Identifier_Name_0001";
        let words = [
            base.to_owned(),
            base.replace("0001", "0002"),
            base.replace("Quest", "Qeust"),
            base.replace("_With_", "_"),
            format!("{base}_extra"),
            base[..40].to_owned(),
            base.chars().rev().collect(),
            String::new(),
        ];
        for query in &words {
            let mut previous = vec![0; query.len() + 1];
            let mut current = previous.clone();
            for limit in 0..=8 {
                for candidate in &words {
                    assert_eq!(
                        distance(
                            query.as_bytes(),
                            candidate.as_bytes(),
                            limit,
                            &mut previous,
                            &mut current
                        ),
                        strsim::levenshtein(query, candidate).min(limit + 1),
                        "{query:?} versus {candidate:?}, limit {limit}",
                    );
                }
            }
        }
    }

    #[test]
    fn long_ascii_queries_still_rank_suggestions() {
        let base = "Synthetic_Quest_Step_With_A_Deliberately_Long_Identifier_Name_0001";
        let near = base.replace("0001", "0002");
        let far = "z".repeat(base.len());
        let swapped = base.replace("Quest", "Qeust");
        let rows = [
            (far.as_str(), "", ""),
            (swapped.as_str(), "", ""),
            (near.as_str(), "", ""),
        ];
        assert_eq!(
            suggest(&format!("{base}x"), rows.into_iter()),
            [near.as_str(), swapped.as_str()]
        );
    }

    #[test]
    fn myers_ascii_matches_reference() {
        let words = [
            "",
            "a",
            "ab",
            "abc",
            "abcd",
            "axcy",
            "kitten",
            "sitting",
            "Synthetic Gem 0012",
            "Synthetik Gem 0012",
            "SkillGemFireballSupport",
        ];
        for query in words {
            let peq = build_ascii_peq(query.as_bytes());
            for candidate in words {
                assert_eq!(
                    myers_ascii_distance(&peq, query.len(), candidate.as_bytes()),
                    strsim::levenshtein(query, candidate),
                    "{query:?} versus {candidate:?}",
                );
            }
        }
    }
}
