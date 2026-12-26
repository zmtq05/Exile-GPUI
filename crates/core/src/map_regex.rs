use std::cmp::Reverse;

use crate::game::Game;
use crate::map_info::{MapModOverrides, ModDanger, effective_danger, rules};
use crate::search_strings::MAX_STRING_CHARS;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MapRegexOptions {
    pub min_danger: ModDanger,
    pub max_chars: usize,
}

impl Default for MapRegexOptions {
    fn default() -> Self {
        Self {
            min_danger: ModDanger::Critical,
            max_chars: MAX_STRING_CHARS,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapRegexOutput {
    pub patterns: Vec<String>,
    pub included_ids: Vec<&'static str>,
    pub skipped_ids: Vec<&'static str>,
}

pub fn generate_avoid_regex(
    game: Game,
    overrides: &MapModOverrides,
    options: MapRegexOptions,
) -> MapRegexOutput {
    let mut selected: Vec<_> = rules(game)
        .iter()
        .map(|rule| (effective_danger(rule, overrides), rule))
        .filter(|(danger, _)| *danger >= options.min_danger)
        .collect();
    selected.sort_by_key(|(danger, _)| Reverse(*danger));

    let limit = options.max_chars.min(MAX_STRING_CHARS).saturating_sub(3);
    let mut output = MapRegexOutput {
        patterns: Vec::new(),
        included_ids: Vec::new(),
        skipped_ids: Vec::new(),
    };
    let mut body = String::new();
    for (_, rule) in selected {
        let group = rule_tokens(rule.patterns);
        let len = group.chars().count();
        if group.is_empty() || len > limit {
            output.skipped_ids.push(rule.id);
            continue;
        }
        if !body.is_empty() {
            if body.chars().count() + 1 + len > limit {
                output.patterns.push(format!("!\"{body}\""));
                body.clear();
            } else {
                body.push('|');
            }
        }
        body.push_str(&group);
        output.included_ids.push(rule.id);
    }
    if !body.is_empty() {
        output.patterns.push(format!("!\"{body}\""));
    }
    output
}

fn rule_tokens(patterns: &[&str]) -> String {
    let korean = |pattern: &str| pattern.chars().any(|c| ('가'..='힣').contains(&c));
    let prefer_korean = patterns.iter().any(|p| korean(p));
    let mut kept: Vec<&str> = Vec::new();
    for &pattern in patterns {
        if pattern.is_empty() || pattern.contains('"') || (prefer_korean && !korean(pattern)) {
            continue;
        }
        if !kept.iter().any(|&earlier| pattern.contains(earlier)) {
            kept.push(pattern);
        }
    }
    kept.into_iter()
        .map(|p| {
            p.split('#')
                .map(::regex::escape)
                .collect::<Vec<_>>()
                .join("[0-9+-]+ *")
        })
        .collect::<Vec<_>>()
        .join("|")
}

#[cfg(test)]
mod tests {
    use super::*;
    use ::regex::Regex;

    #[test]
    fn tokens_prefer_korean_and_escape_fallback_literals() {
        assert_eq!(
            rule_tokens(&["피해 #", "피해 #", "추가 피해 # 증가", "damage #"]),
            rule_tokens(&["피해 #"])
        );
        let fallback = rule_tokens(&["", "a\"b", "a+b (#)"]);
        let re = Regex::new(&fallback).unwrap();
        assert!(re.is_match("a+b (10-20)"));
        assert!(!re.is_match("aaab 10"));
        assert!(!fallback.contains('"'));
    }

    #[test]
    fn exact_fit_counts_the_wrapper_in_unicode_characters() {
        let game = Game::Poe2;
        let text = "플레이어 저항 최대치";
        let options = MapRegexOptions {
            max_chars: text.chars().count() + 3,
            ..Default::default()
        };
        let output = generate_avoid_regex(game, &MapModOverrides::new(), options);
        assert_eq!(output.patterns.first().unwrap(), &format!("!\"{text}\""));
    }

    fn compile(output: &MapRegexOutput, limit: usize) -> Vec<Regex> {
        output
            .patterns
            .iter()
            .map(|chunk| {
                assert!(chunk.chars().count() <= limit, "{chunk}");
                let body = chunk
                    .strip_prefix("!\"")
                    .unwrap()
                    .strip_suffix('"')
                    .unwrap();
                assert!(!body.contains('"') && !body.split('|').any(str::is_empty));
                Regex::new(body).unwrap()
            })
            .collect()
    }

    fn check_matches(game: Game, output: &MapRegexOutput, limit: usize) {
        let chunks = compile(output, limit);
        for id in &output.included_ids {
            let rule = rules(game).iter().find(|rule| rule.id == *id).unwrap();
            for pattern in rule.patterns {
                if pattern.chars().any(|c| ('가'..='힣').contains(&c)) {
                    for number in ["18", "60", "-30", "10-20"] {
                        let text = pattern.replace('#', number);
                        assert!(chunks.iter().any(|re| re.is_match(&text)), "{id}: {text}");
                    }
                }
            }
        }
        let benign = "아이템 희귀도: 희귀\n해변 지도\n지역 내 몬스터 무리 규모 +24%";
        assert!(chunks.iter().all(|re| !re.is_match(benign)));
    }

    #[test]
    fn all_safe_selects_nothing() {
        for game in [Game::Poe1, Game::Poe2] {
            let overrides = rules(game)
                .iter()
                .map(|rule| (rule.id.to_owned(), ModDanger::Safe))
                .collect();
            let output = generate_avoid_regex(game, &overrides, MapRegexOptions::default());
            assert!(output.patterns.is_empty());
            assert!(output.included_ids.is_empty());
            assert!(output.skipped_ids.is_empty());
        }
    }

    #[test]
    fn presets_cover_korean_patterns_in_danger_order() {
        for game in [Game::Poe1, Game::Poe2] {
            for min_danger in [ModDanger::Critical, ModDanger::Warn] {
                let options = MapRegexOptions {
                    min_danger,
                    ..Default::default()
                };
                let output = generate_avoid_regex(game, &MapModOverrides::new(), options);
                let expected: Vec<_> = [ModDanger::Critical, ModDanger::Warn]
                    .into_iter()
                    .filter(|tier| *tier >= min_danger)
                    .flat_map(|tier| {
                        rules(game)
                            .iter()
                            .filter(move |rule| rule.default_danger == tier)
                    })
                    .map(|rule| rule.id)
                    .collect();
                assert_eq!(output.included_ids, expected);
                assert!(output.skipped_ids.is_empty());
                check_matches(game, &output, 250);
            }
        }
    }

    #[test]
    fn thorns_match_with_or_without_space_after_the_number() {
        let output = generate_avoid_regex(Game::Poe1, &MapModOverrides::new(), Default::default());
        let chunks = compile(&output, 250);
        for kind in ["물리", "원소"] {
            for amount in ["800", "800 "] {
                let text =
                    format!("희귀 몬스터가 {kind} 가시를 보유하고 {amount}의 {kind} 피해 반사");
                assert!(chunks.iter().any(|re| re.is_match(&text)), "{text}");
            }
        }
    }

    #[test]
    fn overrides_change_selection_and_matches() {
        let overrides = MapModOverrides::from([
            ("reflect_phys".into(), ModDanger::Safe),
            ("less_leech_cap".into(), ModDanger::Critical),
        ]);
        let output = generate_avoid_regex(Game::Poe1, &overrides, MapRegexOptions::default());
        assert!(!output.included_ids.contains(&"reflect_phys"));
        assert!(output.included_ids.contains(&"less_leech_cap"));
        let chunks = compile(&output, 250);
        assert!(
            chunks
                .iter()
                .all(|re| !re.is_match("몬스터가 물리 피해의 18%를 반사"))
        );
        assert!(
            chunks
                .iter()
                .any(|re| re.is_match("흡수당 총 회복량 최대치 18% 감소"))
        );
    }

    #[test]
    fn small_budget_keeps_rules_whole() {
        let options = MapRegexOptions {
            min_danger: ModDanger::Warn,
            max_chars: 60,
        };
        let output = generate_avoid_regex(Game::Poe1, &MapModOverrides::new(), options);
        assert!(output.patterns.len() > 1);
        assert!(output.skipped_ids.contains(&"reflect_phys"));
        assert!(output.included_ids.contains(&"void_on_death"));
        assert!(
            compile(&output, 60)
                .iter()
                .all(|re| !re.is_match("몬스터가 물리 피해의 18%를 반사"))
        );
        check_matches(Game::Poe1, &output, 60);
    }

    #[test]
    fn insufficient_wrapper_space_skips_every_selected_rule() {
        let options = MapRegexOptions {
            max_chars: 0,
            ..Default::default()
        };
        let output = generate_avoid_regex(Game::Poe2, &MapModOverrides::new(), options);
        assert!(output.patterns.is_empty());
        assert!(output.included_ids.is_empty());
        assert!(output.skipped_ids.contains(&"poe2_max_res"));
    }
}
