use std::borrow::Cow;

use crate::{ids::AreaId, map_events, permanent_bonuses::RewardKind};

const AREA_PREFIX: &str = "Generating level ";
const CONNECTION_PREFIX: &str = "Connected to ";
pub(super) const WEB_ROOT_MARKER: &str = "] Web root: ";
const WEB_ROOT_PREFIX: &str = WEB_ROOT_MARKER.split_at("] ".len()).1;

pub fn has_startup_prefix(message: &str) -> bool {
    message.starts_with(AREA_PREFIX)
        || message.starts_with(CONNECTION_PREFIX)
        || message.starts_with(WEB_ROOT_PREFIX)
}

/// 캐릭터명과 일반 채팅의 캐릭터명일 수 있는 `speaker`는 로그에 남기지 않는다.
/// 이 필드들은 `Debug` 출력에서도 숨긴다.
#[derive(Clone, PartialEq, Eq)]
pub enum LogEvent {
    AreaGenerated {
        level: u32,
        area: AreaId,
        seed: Option<u64>,
    },
    AreaEntered {
        name: String,
    },
    LoginServerConnected,
    LevelUp {
        character: String,
        level: u32,
    },
    PlayerDeath {
        character: String,
    },
    PermanentReward {
        character: Option<String>,
        kind: RewardKind,
        delta: u32,
        gained: bool,
    },
    NpcDialogue {
        speaker: String,
    },
    WebRoot {
        patch: String,
    },
    /// PoE1 맵에 은신처가 생겼다는 디버그 줄. 어느 맵인지는 직전 [`LogEvent::AreaGenerated`]로 안다.
    HideoutSpawned,
    /// 악명 높은 용병이 처음 말을 걸었다. 문구는 [`crate::map_events`]가 정한다.
    InfamousMercenary,
    /// 저장한 벌레집 피가 거의 찼거나 다 찼다는 경고. 문구는 [`crate::map_events`]가 정한다.
    GraftbloodWarning,
}

impl LogEvent {
    /// 줄에 적힌 캐릭터 이름. 파티원일 수도 있다.
    pub fn character(&self) -> Option<&str> {
        match self {
            Self::LevelUp { character, .. } | Self::PlayerDeath { character } => Some(character),
            Self::PermanentReward { character, .. } => character.as_deref(),
            Self::AreaGenerated { .. }
            | Self::AreaEntered { .. }
            | Self::LoginServerConnected
            | Self::NpcDialogue { .. }
            | Self::WebRoot { .. }
            | Self::HideoutSpawned
            | Self::InfamousMercenary
            | Self::GraftbloodWarning => None,
        }
    }
}

impl std::fmt::Debug for LogEvent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::AreaGenerated { level, area, seed } => f
                .debug_struct("AreaGenerated")
                .field("level", level)
                .field("area", area)
                .field("seed", seed)
                .finish(),
            Self::AreaEntered { name } => {
                f.debug_struct("AreaEntered").field("name", name).finish()
            }
            Self::LoginServerConnected => f.write_str("LoginServerConnected"),
            Self::LevelUp { level, .. } => f
                .debug_struct("LevelUp")
                .field("level", level)
                .finish_non_exhaustive(),
            Self::PlayerDeath { .. } => f.debug_struct("PlayerDeath").finish_non_exhaustive(),
            Self::PermanentReward {
                kind,
                delta,
                gained,
                ..
            } => f
                .debug_struct("PermanentReward")
                .field("kind", kind)
                .field("delta", delta)
                .field("gained", gained)
                .finish_non_exhaustive(),
            Self::NpcDialogue { .. } => f.debug_struct("NpcDialogue").finish_non_exhaustive(),
            Self::WebRoot { patch } => f.debug_struct("WebRoot").field("patch", patch).finish(),
            Self::HideoutSpawned => f.write_str("HideoutSpawned"),
            Self::InfamousMercenary => f.write_str("InfamousMercenary"),
            Self::GraftbloodWarning => f.write_str("GraftbloodWarning"),
        }
    }
}

/// 로그 한 줄에서 첫 `"] "` 뒤의 문장만 보고 이벤트를 뽑는다.
pub fn parse_line(line: &str) -> Option<LogEvent> {
    let trimmed = line.trim_end_matches(['\r', '\n']);
    let (_, suffix) = trimmed.split_once(']')?;
    // A normal header ends at the first bracket. Keep the first complete "] "
    // delimiter for lines that have an earlier unmatched bracket.
    let msg = suffix
        .strip_prefix(' ')
        .or_else(|| suffix.split_once("] ").map(|(_, msg)| msg))?;
    if msg.starts_with(WEB_ROOT_PREFIX) {
        return web_root_patch(msg).map(|patch| LogEvent::WebRoot {
            patch: patch.to_owned(),
        });
    }
    if !msg.starts_with(CHAT_PREFIXES) && map_events::is_graftblood_warning(msg) {
        return parse_npc_dialogue(msg).or(Some(LogEvent::GraftbloodWarning));
    }
    match *msg.as_bytes().first()? {
        b'G' => parse_area(msg).or_else(|| parse_npc_dialogue(msg)),
        b'C' if is_login_connection(msg) => Some(LogEvent::LoginServerConnected),
        b':' => parse_notice(msg.strip_prefix(": ")?),
        b'S' if msg.starts_with(map_events::HIDEOUT_SPAWN_PREFIX) => Some(LogEvent::HideoutSpawned),
        _ => parse_npc_dialogue(msg),
    }
}

fn is_login_connection(msg: &str) -> bool {
    msg.strip_prefix(CONNECTION_PREFIX)
        .and_then(|rest| rest.split_whitespace().next())
        .is_some_and(|target| target.contains(".login."))
}

/// 채팅 채널 표시와 화자가 없는 줄의 첫 글자. 이런 줄은 NPC 대사나 게임 알림이 아니다.
const CHAT_PREFIXES: [char; 7] = ['#', '@', '$', '%', '&', '[', '<'];

fn parse_npc_dialogue(msg: &str) -> Option<LogEvent> {
    if msg.starts_with(CHAT_PREFIXES) {
        return None;
    }
    const MAX_SPEAKER: usize = 64;
    let end = msg.floor_char_boundary(MAX_SPEAKER + 2);
    let (speaker, _) = msg[..end].split_once(": ")?;
    if !(1..=MAX_SPEAKER).contains(&speaker.len())
        || speaker.chars().next().is_none_or(char::is_numeric)
        || speaker.chars().any(char::is_control)
    {
        return None;
    }
    if map_events::is_infamous_mercenary(speaker, &msg[speaker.len() + 2..]) {
        return Some(LogEvent::InfamousMercenary);
    }
    Some(LogEvent::NpcDialogue {
        speaker: speaker.to_owned(),
    })
}

fn parse_area(msg: &str) -> Option<LogEvent> {
    let (level, rest) = msg.strip_prefix(AREA_PREFIX)?.split_once(" area \"")?;
    let (area, suffix) = rest.split_once('"')?;
    if area.is_empty() {
        return None;
    }
    let seed = suffix.strip_prefix(" with seed ").and_then(|seed| {
        let end = seed.bytes().take_while(u8::is_ascii_digit).count();
        if seed[end..]
            .chars()
            .next()
            .is_some_and(|ch| !ch.is_whitespace())
        {
            return None;
        }
        seed[..end].parse().ok()
    });
    Some(LogEvent::AreaGenerated {
        level: parse_level(level)?,
        area: AreaId(area.to_owned()),
        seed,
    })
}

fn parse_level(level: &str) -> Option<u32> {
    if !level.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    level.parse().ok()
}

/// 캐릭터 이름 뒤에 오는 사망 문구. 둘째는 자기 피해로 죽었을 때 나온다.
pub const DEATH_SUFFIXES: [&str; 2] = [" 님이 사망했습니다.", " 님이 스스로 목숨을 끊었습니다."];

fn parse_notice(msg: &str) -> Option<LogEvent> {
    if !msg.ends_with('.') {
        return None;
    }
    if let Some(name) = msg.strip_suffix("에 진입했습니다.")
        && !name.is_empty()
        && !name.contains('\n')
    {
        return Some(LogEvent::AreaEntered {
            name: name.to_owned(),
        });
    }
    if let Some(body) = msg.strip_suffix("레벨이 되었습니다.") {
        let (character, rest) = body.split_once('(')?;
        let (class, level) = rest.split_once(") 님이 ")?;
        if character.is_empty() || character.contains(')') || class.contains(['(', ')']) {
            return None;
        }
        return Some(LogEvent::LevelUp {
            level: parse_level(level)?,
            character: character.to_owned(),
        });
    }
    if let Some(reward) = parse_permanent_reward(msg) {
        return Some(reward);
    }
    DEATH_SUFFIXES
        .iter()
        .find_map(|suffix| msg.strip_suffix(suffix))
        .filter(|name| !name.is_empty())
        .map(|name| LogEvent::PlayerDeath {
            character: name.to_owned(),
        })
}

fn parse_permanent_reward(msg: &str) -> Option<LogEvent> {
    use RewardKind::*;

    let body = msg.strip_suffix('.')?;
    if let Some((character, reward)) = body.split_once("님이 ") {
        if character.trim().is_empty() || character.contains(['\r', '\n']) {
            return None;
        }
        let (reward, gained) = if let Some(reward) = reward.strip_suffix(" 획득했습니다") {
            (reward, true)
        } else {
            (reward.strip_suffix(" 잃었습니다")?, false)
        };
        let (kind, delta) = parse_kakao_reward(reward)?;
        return (delta > 0).then(|| LogEvent::PermanentReward {
            character: Some(character.trim().to_owned()),
            kind,
            delta,
            gained,
        });
    }
    if let Some((reward, gained)) = body
        .strip_suffix(" 획득했습니다")
        .map(|reward| (reward, true))
        .or_else(|| {
            body.strip_suffix(" 잃었습니다")
                .map(|reward| (reward, false))
        })
        && let Some((kind, delta)) = parse_kakao_reward(reward)
    {
        return (delta > 0).then_some(LogEvent::PermanentReward {
            character: None,
            kind,
            delta,
            gained,
        });
    }
    let (body, gained) = if let Some(body) = body.strip_prefix("You have gained ") {
        (body, true)
    } else if let Some(body) = body.strip_prefix("You have lost ") {
        (body, false)
    } else if let Some(body) = body
        .strip_suffix("을 획득했습니다")
        .or_else(|| body.strip_suffix("를 획득했습니다"))
    {
        (body, true)
    } else {
        (
            body.strip_suffix("을 잃었습니다")
                .or_else(|| body.strip_suffix("를 잃었습니다"))?,
            false,
        )
    };
    let (number, stat) = body.split_once(' ')?;
    let number = number.strip_prefix('+').unwrap_or(number);
    let delta = parse_level(number.strip_suffix('%').unwrap_or(number))?;
    if delta == 0 {
        return None;
    }
    let stat = stat.strip_prefix("increased ").unwrap_or(stat);
    let stat = stat.to_ascii_lowercase();
    let kind = match stat.as_str() {
        "passive skill point" | "passive skill points" | "패시브 스킬 포인트" => {
            PassivePoint
        }
        "weapon set passive skill point"
        | "weapon set passive skill points"
        | "무기 세트 패시브 스킬 포인트" => WeaponSetPoint,
        "spirit" | "정신력" => Spirit,
        "strength" | "힘" => Strength,
        "dexterity" | "민첩" => Dexterity,
        "intelligence" | "지능" => Intelligence,
        "cold resistance" | "냉기 저항" => ColdResistance,
        "fire resistance" | "화염 저항" => FireResistance,
        "lightning resistance" | "번개 저항" => LightningResistance,
        "all elemental resistances" | "모든 원소 저항" => ElementalResistance,
        "maximum life" | "최대 생명력" => MaximumLife,
        "maximum mana" | "최대 마나" => MaximumMana,
        "charm slot" | "charm slots" | "호신부 슬롯" => CharmSlot,
        "charm charges gained" | "호신부 충전량" => CharmCharges,
        "charm effect duration" | "호신부 효과 지속시간" => CharmDuration,
        "stun threshold" | "기절 한계치" => StunThreshold,
        "elemental ailment threshold" | "원소 상태 이상 한계치" => AilmentThreshold,
        "mana regeneration rate" | "마나 재생 속도" => ManaRegeneration,
        "armour" | "방어력" => Armour,
        "flask recovery" | "플라스크 회복량" => FlaskRecovery,
        "life recovery from flasks" | "플라스크로 얻는 생명력 회복량" => {
            LifeFlaskRecovery
        }
        "mana recovery from flasks" | "플라스크로 얻는 마나 회복량" => {
            ManaFlaskRecovery
        }
        _ => return None,
    };
    Some(LogEvent::PermanentReward {
        character: None,
        kind,
        delta,
        gained,
    })
}

fn strip_reward_particle(text: &str) -> Option<&str> {
    text.strip_suffix("을(를)")
        .or_else(|| text.strip_suffix('을'))
        .or_else(|| text.strip_suffix('를'))
}

fn normalize_reward_stat(mut text: &str) -> Option<Cow<'_, str>> {
    if !text.contains(['[', ']']) {
        return Some(Cow::Borrowed(text));
    }
    let mut normalized = String::with_capacity(text.len());
    while let Some((plain, marked)) = text.split_once('[') {
        let (markup, rest) = marked.split_once(']')?;
        let (keyword, label) = markup.split_once('|')?;
        if plain.contains(']')
            || markup.contains('[')
            || keyword.is_empty()
            || label.is_empty()
            || label.contains('|')
        {
            return None;
        }
        normalized.push_str(plain);
        normalized.push_str(label);
        text = rest;
    }
    if text.contains(']') {
        return None;
    }
    normalized.push_str(text);
    Some(Cow::Owned(normalized))
}

fn parse_kakao_reward(text: &str) -> Option<(RewardKind, u32)> {
    use RewardKind::*;
    let stat = normalize_reward_stat(text)?;
    if let Some((label, amount)) = stat.rsplit_once(' ')
        && strip_reward_particle(label) == Some("무기 세트 패시브 스킬 포인트")
    {
        return Some((WeaponSetPoint, parse_level(amount)?));
    }
    let stat = strip_reward_particle(&stat)?;
    if stat == "패시브 스킬 포인트" {
        return Some((PassivePoint, 1));
    }
    if let Some(amount) = stat.strip_prefix("패시브 스킬 포인트 ") {
        return Some((PassivePoint, parse_level(amount.strip_suffix("포인트")?)?));
    }
    [
        ("정신력 +", "", Spirit),
        ("힘 +", "", Strength),
        ("민첩 +", "", Dexterity),
        ("지능 +", "", Intelligence),
        ("냉기 저항 +", "%", ColdResistance),
        ("화염 저항 +", "%", FireResistance),
        ("번개 저항 +", "%", LightningResistance),
        ("모든 원소 저항 +", "%", ElementalResistance),
        ("생명력 최대치 +", "", MaximumLife),
        ("최대 생명력 ", "% 증가", MaximumLife),
        ("최대 마나 ", "% 증가", MaximumMana),
        ("호신부 슬롯 +", "개", CharmSlot),
        ("호신부 충전량 ", "% 증가", CharmCharges),
        ("호신부 효과 지속시간 ", "% 증가", CharmDuration),
        ("호신부 지속시간 ", "% 증가", CharmDuration),
        ("기절 한계치 ", "% 증가", StunThreshold),
        ("원소 상태 이상 한계치 ", "% 증가", AilmentThreshold),
        ("마나 재생 속도 ", "% 증가", ManaRegeneration),
        ("플라스크로 회복하는 생명력 ", "% 증가", LifeFlaskRecovery),
        ("플라스크로 얻는 마나 회복 ", "% 증가", ManaFlaskRecovery),
        ("일반 방어도, 회피, 에너지 보호막 ", "% 증가", Armour),
    ]
    .into_iter()
    .find_map(|(prefix, suffix, kind)| {
        let amount = stat.strip_prefix(prefix)?.strip_suffix(suffix)?;
        Some((kind, parse_level(amount)?))
    })
}

#[cfg(test)]
mod reward_tests {
    use super::*;

    #[test]
    fn kakao_permanent_rewards_parse_stat_first_with_markup_and_particles() {
        use RewardKind::*;
        for (stat, kind) in [
            ("[Spirit|정신력] +17", Spirit),
            ("[Resistances|냉기] 저항 +17%", ColdResistance),
            ("화염 저항 +17%", FireResistance),
            ("번개 저항 +17%", LightningResistance),
            ("모든 [ElementalDamage|원소] 저항 +17%", ElementalResistance),
            ("생명력 최대치 +17", MaximumLife),
            ("최대 생명력 17% 증가", MaximumLife),
            ("최대 마나 17% 증가", MaximumMana),
            ("[Charm|호신부] 슬롯 +17개", CharmSlot),
            ("호신부 충전량 17% 증가", CharmCharges),
            ("호신부 효과 지속시간 17% 증가", CharmDuration),
            ("호신부 지속시간 17% 증가", CharmDuration),
            ("[StunThreshold|기절 한계치] 17% 증가", StunThreshold),
            ("원소 상태 이상 한계치 17% 증가", AilmentThreshold),
            ("마나 재생 속도 17% 증가", ManaRegeneration),
            (
                "[Flask|플라스크]로 회복하는 생명력 17% 증가",
                LifeFlaskRecovery,
            ),
            ("플라스크로 얻는 마나 회복 17% 증가", ManaFlaskRecovery),
            ("일반 [Armour|방어도], 회피, 에너지 보호막 17% 증가", Armour),
        ] {
            for particle in ["을", "를", "을(를)"] {
                for (verb, gained) in [("획득했습니다", true), ("잃었습니다", false)] {
                    let line = format!("[합성] : 견본인물님이 {stat}{particle} {verb}.");
                    assert_eq!(
                        parse_line(&line),
                        Some(LogEvent::PermanentReward {
                            character: Some("견본인물".into()),
                            kind,
                            delta: 17,
                            gained
                        }),
                        "{line}"
                    );
                }
            }
        }
    }

    #[test]
    fn kakao_permanent_rewards_parse_point_counts_in_each_position() {
        for (text, kind, delta) in [
            (
                "무기 세트 패시브 스킬 포인트를 7",
                RewardKind::WeaponSetPoint,
                7,
            ),
            ("패시브 스킬 포인트 8포인트를", RewardKind::PassivePoint, 8),
            ("패시브 스킬 포인트를", RewardKind::PassivePoint, 1),
        ] {
            for (prefix, character) in [("", None), ("견본인물님이 ", Some("견본인물"))] {
                for (verb, gained) in [("획득했습니다", true), ("잃었습니다", false)] {
                    let line = format!("[합성] : {prefix}{text} {verb}.");
                    assert_eq!(
                        parse_line(&line),
                        Some(LogEvent::PermanentReward {
                            character: character.map(str::to_owned),
                            kind,
                            delta,
                            gained
                        }),
                        "{line}"
                    );
                }
            }
        }
    }

    #[test]
    fn kakao_permanent_rewards_reject_malformed_or_unrelated_notices() {
        for text in [
            "견본인물님이 [Spirit|정신력 +17을 획득했습니다.",
            "견본인물님이 정신력 +0을 획득했습니다.",
            "견본인물님이 정신력 +4294967296을 획득했습니다.",
            "견본인물님이 정신력 +17%를 획득했습니다.",
            "견본인물님이 예시 아이템을 획득했습니다.",
            "견본인물님이 무기 세트 패시브 스킬 포인트를 -3 획득했습니다.",
            "님이 정신력 +17을 획득했습니다.",
        ] {
            assert_eq!(parse_line(&format!("[합성] : {text}")), None, "{text}");
        }
    }

    #[test]
    fn synthetic_reward_notices() {
        assert_eq!(
            parse_line("[synthetic] : You have gained 30 Spirit."),
            Some(LogEvent::PermanentReward {
                character: None,
                kind: RewardKind::Spirit,
                delta: 30,
                gained: true,
            })
        );
        assert_eq!(
            parse_line("[synthetic] : 10% 냉기 저항을 잃었습니다."),
            Some(LogEvent::PermanentReward {
                character: None,
                kind: RewardKind::ColdResistance,
                delta: 10,
                gained: false,
            })
        );
        assert_eq!(
            parse_line("[synthetic] @Example: You have gained 30 Spirit."),
            None
        );
    }
}

fn web_root_patch(msg: &str) -> Option<&str> {
    let url = msg.strip_prefix(WEB_ROOT_PREFIX)?;
    let url = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    if url.contains(['?', '#', '@']) || url.contains(char::is_whitespace) {
        return None;
    }
    let (host, path) = url.split_once('/')?;
    let (prefix, patch) = path.strip_suffix('/').unwrap_or(path).rsplit_once('/')?;
    if host.is_empty() || prefix.rsplit('/').next() != Some("patch") {
        return None;
    }
    let numeric = patch
        .strip_suffix(|c: char| c.is_ascii_lowercase())
        .unwrap_or(patch);
    crate::patch::PatchVersion::parse(numeric).ok()?;
    Some(patch)
}

pub(crate) fn parse_web_root_bytes(line: &[u8]) -> Option<String> {
    let at = line
        .iter()
        .enumerate()
        .find_map(|(at, &byte)| (byte == b']' && line.get(at + 1) == Some(&b' ')).then_some(at))?;
    if !line[at..].starts_with(WEB_ROOT_MARKER.as_bytes()) {
        return None;
    }
    let msg = String::from_utf8_lossy(&line[at + 2..]);
    web_root_patch(msg.trim_end_matches(['\r', '\n'])).map(str::to_owned)
}

/// 로그 줄 앞머리의 게임 시각 `YYYY/MM/DD HH:MM:SS`. 줄의 나머지는 읽지도 보관하지도 않는다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LogTime {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

/// 이벤트가 아닌 줄도 시각은 읽는다. 앞머리가 맞지 않으면 `None`이다.
pub fn parse_log_time(line: &str) -> Option<LogTime> {
    let bytes = line.as_bytes();
    if bytes.len() < 19 || bytes.get(19).is_some_and(|&b| b != b' ') {
        return None;
    }
    for (at, sep) in [(4, b'/'), (7, b'/'), (10, b' '), (13, b':'), (16, b':')] {
        if bytes[at] != sep {
            return None;
        }
    }
    let number = |from: usize, to: usize| -> Option<u16> {
        bytes[from..to].iter().try_fold(0u16, |acc, &b| {
            b.is_ascii_digit().then(|| acc * 10 + u16::from(b - b'0'))
        })
    };
    let year = number(0, 4)?;
    let (month, day) = (number(5, 7)?, number(8, 10)?);
    jiff::civil::Date::new(year as i16, month as i8, day as i8).ok()?;
    let (hour, minute, second) = (number(11, 13)?, number(14, 16)?, number(17, 19)?);
    if hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    Some(LogTime {
        year,
        month: month as u8,
        day: day as u8,
        hour: hour as u8,
        minute: minute as u8,
        second: second as u8,
    })
}
