use std::fmt;

use crate::game::Game;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum XpStatus {
    Safe {
        safe_min: u32,
        display_area: u32,
        safe_max: u32,
    },
    Penalty {
        multiplier_pct: u8,
        safezone_diff: i32,
    },
    /// 현재 지역이 안전 구간보다 높고 다음 목표 지역은 더 높다(Exile-UI 보라 경고).
    UnderleveledNextHigher {
        multiplier_pct: u8,
        safezone_diff: i32,
    },
}

impl fmt::Display for XpStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Safe {
                safe_min,
                display_area,
                safe_max,
            } => write!(f, "{safe_min} | {display_area} | {safe_max}"),
            Self::Penalty {
                multiplier_pct,
                safezone_diff: 0,
            } => write!(f, "{multiplier_pct}%"),
            Self::Penalty {
                multiplier_pct,
                safezone_diff,
            }
            | Self::UnderleveledNextHigher {
                multiplier_pct,
                safezone_diff,
            } => write!(f, "{multiplier_pct}% ({safezone_diff:+})"),
        }
    }
}

/// `next_area_level`은 표시 페이지의 다음 목표 지역 레벨이다.
pub fn calculate_xp(
    game: Game,
    char_level: u32,
    area_level: u32,
    in_safe_area: bool,
    next_area_level: Option<u32>,
) -> Option<XpStatus> {
    if char_level == 0 || area_level == 0 {
        return None;
    }

    let lvl = f64::from(char_level);
    let area = f64::from(area_level);
    let poe2 = game == Game::Poe2;
    let effective_area = if in_safe_area {
        lvl
    } else if !poe2 && area_level > 70 {
        -0.03 * area * area + 5.17 * area - 144.9
    } else {
        area
    };
    let safezone = 3 + char_level / 16;
    let overleveled = poe2 && lvl > effective_area;
    let safe_min = if poe2 {
        char_level
    } else {
        char_level.saturating_sub(safezone).max(1)
    };
    let safe_max = char_level.saturating_add(safezone);
    let safezone_diff = if (f64::from(safe_min)..=f64::from(safe_max)).contains(&effective_area) {
        0
    } else {
        let direction = if effective_area > lvl {
            1.0
        } else if overleveled {
            0.0
        } else {
            -1.0
        };
        (effective_area - (lvl + f64::from(safezone) * direction)).round() as i32
    };
    let allowance = if overleveled {
        0.0
    } else {
        f64::from(safezone)
    };
    let effective_diff = ((lvl - effective_area).abs() - allowance).max(0.0);
    let high_level_penalty = if !poe2 && (95..=99).contains(&char_level) {
        let table = [
            1.069518717,
            1.129943503,
            1.2300123,
            1.393728223,
            1.666666667,
        ];
        (1.0 / (1.0 + 0.1 * (lvl - 94.0))) * (1.0 / table[(char_level - 95) as usize])
    } else {
        1.0
    };
    let exponent = if poe2 { 1.3 } else { 1.5 };
    let exp_multi = if in_safe_area {
        1.0
    } else {
        (((lvl + 5.0) / (lvl + 5.0 + effective_diff.powf(2.5))).powf(exponent) * high_level_penalty)
            .max(0.01)
    };
    let multiplier_pct = (exp_multi * 100.0).round().clamp(1.0, 100.0) as u8;
    Some(if multiplier_pct == 100 {
        XpStatus::Safe {
            safe_min,
            display_area: if in_safe_area { char_level } else { area_level },
            safe_max,
        }
    } else if safezone_diff > 0 && next_area_level.is_some_and(|next| next > area_level) {
        XpStatus::UnderleveledNextHigher {
            multiplier_pct,
            safezone_diff,
        }
    } else {
        XpStatus::Penalty {
            multiplier_pct,
            safezone_diff,
        }
    })
}
