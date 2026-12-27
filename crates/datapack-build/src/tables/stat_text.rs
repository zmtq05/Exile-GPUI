use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use anyhow::{Context, bail, ensure};
use exile_core::item_info::strip_markup;

/// 앞 파일의 문구가 뒤 파일보다 먼저다. `tools/extract/src/config.ts`의 `STAT_DESCRIPTIONS`와 같다.
const FILES: [&str; 2] = ["passive_skill_stat_descriptions", "stat_descriptions"];

/// 능력치 묶음 하나의 문구. 예: `최소 피해`·`최대 피해` 두 능력치가 한 줄이 된다.
struct Description {
    stats: Vec<String>,
    english: Vec<Variant>,
    korean: Vec<Variant>,
}

/// 값 범위 하나에 쓰는 글. 예: `1|# "{0}% 증가"`, `#|-1 "{0}% 감소" negate 1`.
struct Variant {
    ranges: Vec<String>,
    text: String,
    handlers: Vec<String>,
}

/// 게임의 능력치 문구 사전. 능력치 Id와 값으로 게임 화면의 한 줄을 만든다.
pub(super) struct StatText {
    descriptions: Vec<Description>,
    by_stat: HashMap<String, usize>,
}

impl StatText {
    pub(super) fn load(raw_dir: &Path) -> anyhow::Result<Self> {
        let mut this = Self {
            descriptions: Vec::new(),
            by_stat: HashMap::new(),
        };
        for file in FILES {
            let path = raw_dir.join(format!("tables/StatDescriptions/{file}.csd"));
            let text = std::fs::read_to_string(&path)
                .with_context(|| format!("{}을 읽을 수 없습니다", path.display()))?;
            this.parse(&text)
                .with_context(|| format!("{} 해석 실패", path.display()))?;
        }
        Ok(this)
    }

    fn parse(&mut self, text: &str) -> anyhow::Result<()> {
        let mut lines = text.lines().map(str::trim).peekable();
        while let Some(line) = lines.next() {
            if line.split_whitespace().next() != Some("description") {
                continue;
            }
            let header = lines.next().context("description 뒤에 능력치가 없습니다")?;
            let stats: Vec<String> = header
                .split_whitespace()
                .skip(1)
                .map(str::to_owned)
                .collect();
            let mut english = Vec::new();
            let mut korean = Vec::new();
            let mut language = "English";
            loop {
                let count: usize = lines
                    .next()
                    .and_then(|line| line.parse().ok())
                    .with_context(|| format!("{header}: 문구 수를 읽을 수 없습니다"))?;
                for _ in 0..count {
                    let line = lines
                        .next()
                        .with_context(|| format!("{header}: 문구가 모자랍니다"))?;
                    let target = match language {
                        "English" => &mut english,
                        "Korean" => &mut korean,
                        _ => continue,
                    };
                    target.push(
                        Variant::parse(line).with_context(|| {
                            format!("{header}: 문구 {line:?}를 읽을 수 없습니다")
                        })?,
                    );
                }
                let Some(next) = lines
                    .peek()
                    .and_then(|line| line.strip_prefix("lang \"")?.strip_suffix('"'))
                else {
                    break;
                };
                language = next;
                lines.next();
            }
            let index = self.descriptions.len();
            for stat in &stats {
                self.by_stat.entry(stat.clone()).or_insert(index);
            }
            self.descriptions.push(Description {
                stats,
                english,
                korean,
            });
        }
        Ok(())
    }

    /// 능력치 값들을 게임 화면의 한국어 줄로 만든다. 한국어 문구가 없는 줄은 영어로 쓰고
    /// `english_fallback`에 적는다. 화면에 보이지 않는 능력치는 줄이 없다.
    pub(super) fn lines(
        &self,
        stats: &[(&str, i32)],
        english_fallback: &mut Vec<String>,
    ) -> anyhow::Result<Vec<String>> {
        let values: BTreeMap<&str, i32> = stats.iter().copied().collect();
        let mut shown = Vec::new();
        let mut lines = Vec::new();
        for (stat, _) in stats {
            let Some(&index) = self.by_stat.get(*stat) else {
                continue;
            };
            if shown.contains(&index) {
                continue;
            }
            shown.push(index);
            let description = &self.descriptions[index];
            let values: Vec<i32> = description
                .stats
                .iter()
                .map(|stat| values.get(stat.as_str()).copied().unwrap_or(0))
                .collect();
            let render = |variants: &[Variant]| {
                variants
                    .iter()
                    .find(|variant| variant.applies(&values))
                    .map(|variant| variant.render(&values))
                    .transpose()
                    .with_context(|| format!("능력치 {stat} 문구"))
            };
            let line = match render(&description.korean)? {
                Some(line) => line,
                None => match render(&description.english)? {
                    Some(line) if !line.is_empty() => {
                        english_fallback.push(format!("StatDescriptions {stat}: {line}"));
                        line
                    }
                    _ => continue,
                },
            };
            if !line.is_empty() {
                lines.push(line);
            }
        }
        Ok(lines)
    }
}

impl Variant {
    fn parse(line: &str) -> Option<Self> {
        let (ranges, rest) = line.split_once('"')?;
        let (text, handlers) = rest.rsplit_once('"')?;
        Some(Self {
            ranges: ranges.split_whitespace().map(str::to_owned).collect(),
            text: text.to_owned(),
            handlers: handlers.split_whitespace().map(str::to_owned).collect(),
        })
    }

    fn applies(&self, values: &[i32]) -> bool {
        self.ranges
            .iter()
            .zip(values)
            .all(|(range, &value)| in_range(range, value))
    }

    fn render(&self, values: &[i32]) -> anyhow::Result<String> {
        let mut values: Vec<f64> = values.iter().copied().map(f64::from).collect();
        let mut decimals = vec![2; values.len()];
        let mut handlers = self.handlers.iter().map(String::as_str);
        while let Some(handler) = handlers.next() {
            match handler {
                "canonical_line" => continue,
                "reminderstring" | "canonical_stat" => {
                    handlers.next();
                    continue;
                }
                _ => {}
            }
            let index = handlers
                .next()
                .and_then(|index| index.parse::<usize>().ok()?.checked_sub(1))
                .filter(|&index| index < values.len())
                .with_context(|| format!("{handler}의 값 번호를 읽을 수 없습니다"))?;
            // `_0dp`, `_2dp_if_required`: 소수점 아래 자릿수.
            let (base, places) = handler
                .trim_end_matches("_if_required")
                .strip_suffix("dp")
                .and_then(|rest| rest.rsplit_once('_'))
                .map_or((handler, 2), |(base, places)| {
                    (base, places.parse().unwrap_or(2))
                });
            let value = &mut values[index];
            *value *= match base {
                "negate" => -1.,
                "double" => 2.,
                "negate_and_double" => -2.,
                "per_minute_to_per_second" => 1. / 60.,
                "milliseconds_to_seconds" => 1. / 1000.,
                "divide_by_ten" | "locations_to_metres" => 1. / 10.,
                "divide_by_one_hundred" => 1. / 100.,
                _ => bail!("알 수 없는 값 변환 {handler}"),
            };
            decimals[index] = places;
        }
        fill(&self.text, &values, &decimals).map(|text| strip_markup(&text).replace("\\n", "\n"))
    }
}

/// `{0}`, `{0:+d}`, `{}` 자리에 값을 넣는다.
fn fill(text: &str, values: &[f64], decimals: &[usize]) -> anyhow::Result<String> {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    let mut next = 0;
    while let Some((before, after)) = rest.split_once('{') {
        let (slot, after) = after
            .split_once('}')
            .with_context(|| format!("닫히지 않은 자리: {text:?}"))?;
        let (index, format) = slot.split_once(':').unwrap_or((slot, ""));
        let index = if index.is_empty() {
            next += 1;
            next - 1
        } else {
            index
                .parse()
                .with_context(|| format!("값 자리 {slot:?}: {text:?}"))?
        };
        ensure!(
            index < values.len(),
            "값 자리 {slot:?}가 능력치 수를 넘습니다: {text:?}"
        );
        let number = exile_core::number::decimal(values[index], decimals[index]);
        out.push_str(before);
        if format.starts_with('+') && values[index] >= 0. {
            out.push('+');
        }
        out.push_str(&number);
        rest = after;
    }
    out.push_str(rest);
    Ok(out)
}

/// `#`(모두), `100`, `1|99`, `#|-1`, `!0`.
fn in_range(range: &str, value: i32) -> bool {
    if let Some(range) = range.strip_prefix('!') {
        return !in_range(range, value);
    }
    let bound = |text: &str| text.parse::<i32>().ok();
    match range.split_once('|') {
        Some((low, high)) => {
            (low == "#" || bound(low).is_some_and(|low| low <= value))
                && (high == "#" || bound(high).is_some_and(|high| value <= high))
        }
        None => range == "#" || bound(range) == Some(value),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render(text: &str, stats: &[(&str, i32)]) -> anyhow::Result<(Vec<String>, Vec<String>)> {
        let mut dictionary = StatText {
            descriptions: Vec::new(),
            by_stat: HashMap::new(),
        };
        dictionary.parse(text)?;
        let mut fallback = Vec::new();
        Ok((dictionary.lines(stats, &mut fallback)?, fallback))
    }

    #[test]
    fn picks_the_korean_variant_for_the_value_and_converts_it() {
        let text = r#"
no_description hidden
description
	1 speed_+%
	2
		1|# "{0}% increased Speed"
		#|-1 "{0}% reduced Speed" negate 1
	lang "Korean"
	2
		1|# "[Speed|속도] {0}% 증가" reminderstring ReminderSpeed
		#|-1 "[Speed|속도] {0}% 감소" negate 1
	lang "Thai"
	1
		# "x"

description named
	2 regen_per_minute regen_while_moving
	2
		# 0 "Regenerate {0} per second" per_minute_to_per_second_2dp_if_required 1
		# !0 "Regenerate {0} per second while moving" per_minute_to_per_second_2dp_if_required 1
	lang "Korean"
	2
		# 0 "초당 {0} 재생" per_minute_to_per_second_2dp_if_required 1
		# !0 "이동 중 초당 {0} 재생\n멈추면 끝" per_minute_to_per_second_2dp_if_required 1 canonical_line
"#;
        let lines = |stats: &[(&str, i32)]| render(text, stats).unwrap().0;
        assert_eq!(lines(&[("speed_+%", 5)]), ["속도 5% 증가"]);
        assert_eq!(lines(&[("speed_+%", -5)]), ["속도 5% 감소"]);
        assert_eq!(
            lines(&[("speed_+%", 0), ("hidden", 1)]),
            Vec::<String>::new()
        );
        assert_eq!(lines(&[("regen_per_minute", 100)]), ["초당 1.67 재생"]);
        assert_eq!(
            lines(&[("regen_per_minute", 120), ("regen_while_moving", 1)]),
            ["이동 중 초당 2 재생\n멈추면 끝"],
            "두 능력치가 한 줄이 된다"
        );
    }

    #[test]
    fn signs_values_and_reports_lines_left_in_english() {
        let text = r#"
description
	1 armour
	1
		# "{0:+d} to Armour"
"#;
        assert_eq!(
            render(text, &[("armour", 20)]).unwrap(),
            (
                vec!["+20 to Armour".to_owned()],
                vec!["StatDescriptions armour: +20 to Armour".to_owned()]
            )
        );
        assert_eq!(
            render(text, &[("armour", -20)]).unwrap().0,
            ["-20 to Armour"]
        );
    }

    #[test]
    fn stat_text_preserves_integer_zeros_and_omits_negative_zero() {
        assert_eq!(
            fill(
                "{0:+d}% / {1} / {2} / {3}",
                &[120., 1.20, -0.001, 50.],
                &[2, 2, 2, 0]
            )
            .unwrap(),
            "+120% / 1.2 / 0 / 50"
        );
    }

    #[test]
    fn an_unknown_conversion_stops_the_build_instead_of_showing_a_wrong_number() {
        let text = "description\n\t1 a\n\t1\n\t\t# \"{0}\" times_twenty 1\n";
        assert!(render(text, &[("a", 1)]).is_err());
        assert!(render(text, &[("b", 1)]).is_ok());
    }
}
