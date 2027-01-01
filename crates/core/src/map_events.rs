//! PoE1 맵 이벤트 알림. 업스트림 Exile-UI `modules/notifications.ahk`와
//! `modules/client log.ahk`의 map-event notifications를 옮겼다.
//!
//! 로그 줄은 [`crate::log::parse_line`]이 이 모듈의 문구 목록으로 판정하고
//! 원문 없이 이벤트만 넘긴다. 문구를 고칠 때는 이 파일의 목록만 바꾸면 된다.

use crate::{log::LogEvent, map_tracker::MapInstanceKey, settings::MapEventsSettings};

/// 은신처 줄을 본 뒤 같은 맵에 머무는지 확인하고 알릴 때까지의 시간. 업스트림 `SetTimer, Notification, -10000`.
pub const HIDEOUT_DELAY_SECS: u64 = 10;

/// 은신처가 생겼다는 디버그 줄의 시작. 언어와 무관한 영어 디버그 줄이다.
pub const HIDEOUT_SPAWN_PREFIX: &str = "Spawning discoverable Hideout";

/// 악명 높은 용병의 화자 이름에 붙는 가문 표시. 영어는 업스트림 `data/english/client.txt`의 `log_infamous`,
/// 한국어는 게임 데이터 3.30.0.9.2의 `Words`에서 악명 높은 용병에게만 붙는 칭호다.
/// `- 아자디 가문`과 `- 바르디야 가문`은 평범한 용병의 칭호라 넣지 않는다.
///
/// 카카오 로그에서 `이름 - 칭호` 형식의 가문 표시를 1,315건 확인했다. 첫 인사 여부는 대사로 따로 판정한다.
pub const INFAMOUS_SPEAKER_MARKS: &[&str] = &[
    ", the Cyaxan",
    ", the Keitan",
    ", the Azadin",
    ", the Bardiyan",
    " - 사이악산의",
    " - 사이악산 태생",
    " - 케이타의",
    " - 아자디의",
    " - 바르디야의",
    " - 바르디야 태생",
];

/// 용병이 처음 말을 걸 때의 대사. 영어는 업스트림 `data/english/mercenaries.json`, 한국어는 게임 데이터
/// 3.30.0.9.2의 `NPCTextAudio`에서 ID가 `Merc_*FirstApproach*`인 줄이다. 다른 줄에 그대로 들어 있는 짧은 줄만 남겼다.
pub const MERCENARY_GREETINGS: &[&str] = &[
    "'Scuse me - who are you?",
    "Advance. I am ready for you.",
    "Ah luen! Bororon! Bororon!",
    "Ah! Hehehe, boro! Boro!",
    "Ahahaha! Boro, boro boro, boro.",
    "Ahhh hahahahaha! Uh, boro!",
    "Ahhh... bororoen! Boray.",
    "Bah! Another pig without a pen.",
    "By the ire of Innocence, I denounce you!",
    "Choose your next move... very carefully.",
    "Death waits with open arms",
    "Did House Cyaxan send you? No? Then begone!",
    "Ha! You don't stand a chance.",
    "Have we met before?",
    "Hire me or move on. I charge by the minute.",
    "Hold your tongue. I do not wish to hear your voice.",
    "I am the judgment of Innocence, made manifest!",
    "I don't deal in introductions. Just outcomes.",
    "I gave up the cloth. Gave up on God. You should do the same.",
    "I killed the ones who chained me. You're weaker still.",
    "I survived the pits of Trarthus! I'll survive you.",
    "I'll never wear chains again, Keitan or otherwise.",
    "I'm ex-Trarthan militia. You're as good as dead.",
    "I'm of House Cyaxan. That should be warning enough.",
    "Just what I needed - more Wraeclast filth.",
    "Ke un yaja? Eughahgo geoben!",
    "Let me guess - House Azadi sent you to finish what they couldn't?",
    "My gems and I'll make short work of you!",
    "Ni nah guak! Guoah eyai?",
    "Oh, I do so love a good murder. Care to oblige me?",
    "Oi - Exile! Over here. Let's have a word, eh?",
    "Oooh! Kin dan bi bi bah beh.",
    "Think your god's watching? Then you're a greater fool than even I was.",
    "This is not a challenge, but I welcome it nonetheless.",
    "Tran dusan? Ik ti tcha beh.",
    "Turn around. I won't ask twice.",
    "Well, well... what have we got here?",
    "Were we back in Trarthus, you'd already be dead!",
    "Were we back in Trarthus, you'd already be dead! Ha!",
    "Were we back in Trarthus, you'd already be dead! Haha!",
    "You don't stand a chance.",
    "You look soft. House Keita would've broken you by now.",
    "You only get one first impression. Try not to ruin it.",
    "You stain the ground with your presence!",
    "You sure you want to do this?",
    "You'll find no faith here. Keita made sure of that.",
    "You'll see. I am not to be trifled with.",
    "You're either a client or a target. I'll soon know which.",
    "You're not Cyaxan, are you? I'd hate to have to be nice.",
    "Your body is the canvas. My blade, the brush.",
    "Your flesh begs to be studied.",
    "Your skin... I shall wear it.",
    "What are you doing here?",
    "You lost or something?",
    "Choose your next move carefully.",
    "Who approaches?",
    "Another child of the Well",
    "I am a mere servant of Kulemak.",
    "거기 누구냐?",
    "길을 잃기라도 한 건가?",
    "나는 사이악산 가문의 일원이다. 그 정도면 충분히 경고가 됐겠지.",
    "나는 소개 따위 취급하지 않아. 결과만 취급한다.",
    "나는 신앙을 버리고 신도 버렸다. 너도 그러는 게 좋을 거다.",
    "나는 이노센스께서 내리는 심판의 화신일지니!",
    "나는 쿨레막의 종일 뿐이다.",
    "나는 트라투스 민병 출신이다. 넌 죽은 거나 다름없어.",
    "나를 고용하지 않겠다면 지나가라. 나는 분 단위로 요금을 책정하니까.",
    "나이 나 구악! 구오아 에야이?",
    "난 트라투스의 구덩이에서도 살아남았다...! 너도 날 죽일 순 없다.",
    "날 사슬로 묶은 자들은 전부 죽였다. 넌 그보다 약해.",
    "내가 맞혀 볼까. 아자디 가문에서 못다 한 일을 끝내라고 널 보낸 거겠지?",
    "내게 신념 따위는 없다. 케이타 가문 덕분이지.",
    "너는 고객이거나 표적이거나, 둘 중 하나다. 어느 쪽인지는 곧 알려 주지.",
    "네 가죽을... 내가 뒤집어써 주마.",
    "네 육신은 화폭이다. 내 칼날은 붓이고.",
    "네 존재 그 자체가 이 땅을 더럽히는구나!",
    "네 탐스러운 육신을 살펴보고 싶구나.",
    "네게 승산 따위 없어.",
    "다음 행동은 신중하게 선택해라.",
    "다음 행동은... 아주 신중하게 선택해라.",
    "두고 봐라. 나는 얕잡아 볼 상대가 아니야.",
    "또 다른 우물의 자손이로군...",
    "레이클라스트의 오물이라니, 정말 반갑구나.",
    "마석과 내가 널 간단히 처리해 주마!",
    "비록 도전은 아니지만, 얼마든지 환영이다.",
    "사이악산 가문에서 보낸 거냐? 아니라고? 그럼 꺼져라!",
    "사이악산 출신은 아니겠지? 친절하게 대해 주기는 싫은데.",
    "신께서 지켜보고 있다고 생각하나? 생각한 것보다도 멍청하군.",
    "실례지만... 누구신가?",
    "아 루엔! 보로론! 보로론!",
    "아! 헤헤헤, 보로! 보로.",
    "아아 하하하하하! 어, 보로!",
    "아아... 보로로엔! 보레이.",
    "아하하하! 보로, 보로 보로, 보로.",
    "약해 보이는군. 케이타 가문에 있었다면 이미 의지가 꺾였을 거다.",
    "어이, 유배자! 이쪽이야. 얘기 좀 할까?",
    "여기가 트라투스라면 넌 이미 죽었을걸! 하!",
    "여기가 트라투스라면 넌 이미 죽었을걸! 하하!",
    "여기가 트라투스라면, 넌 이미 죽었을 거다!",
    "여기서 뭐 하는 거지?",
    "오, 난 멋진 살상을 정말 좋아한다. 내 뜻대로 해 주겠나?",
    "오오오! 킨 단 비 비 바 베.",
    "온 길로 돌아가라. 마지막 경고야.",
    "우리 만난 적이 있던가?",
    "이노센스의 노여움으로 널 고발한다!",
    "입 다물어라. 네놈 목소리는 듣고 싶지 않으니까.",
    "자, 자... 이게 누구지?",
    "정말 하고 싶은 거냐?",
    "죽음이 두 팔 벌려 기다린다...",
    "진격해라. 난 준비됐다.",
    "첫인상은 한 번뿐이지. 망치지 마라.",
    "케 운 야자? 으가고 게오벤!",
    "케이타 가문한테든 누구한테든, 다시는 사슬에 묶이지 않겠다.",
    "트란 두산? 익 티 차 베.",
    "하! 우리에서 나온 돼지가 또 있었나.",
];

/// 저장한 벌레집 피가 거의 찼거나 다 찼다는 경고. 게임 데이터 3.30.0.9.2의 `ClientStrings`에서
/// `BrequelResourceAlmostFullWarning`과 `BrequelResourceFull`이다.
///
/// 카카오 3.27 로그에서 기생체 경고 두 종류가 `<brequelwarning>{...}`으로 기록됐다.
/// 3.28부터는 벌레집 피(Hiveblood)로 바뀌었다. 태그와 무관하게 경고 본문을 찾는다.
pub const GRAFTBLOOD_MARKS: &[&str] = &[
    "장착한 기생체가 거의 가득 참",
    "장착 중인 기생체가 가득 찼으므로 피를 더 획득할 수 없습니다",
    "Stored Hiveblood is almost at the maximum",
    "Cannot store any more Hiveblood",
    "저장된 벌레집 피가 거의 한도에 도달했습니다",
    "벌레집 피를 더 저장할 수 없습니다",
];

/// 은신처가 나올 수 있는 맵과 그 은신처 등급. 업스트림 `Notification_Hideout`의 표.
const HIDEOUT_MAPS: &[(&str, u8)] = &[
    ("MapWorldsTerrace", 1),
    ("MapWorldsHauntedMansion", 1),
    ("MapWorldsMoonTemple", 1),
    ("MapWorldsTortureChamber", 1),
    ("MapWorldsDig", 1),
    ("MapWorldsCrimsonTemple", 1),
    ("MapWorldsSunkenCity", 1),
    ("MapWorldsSummit", 2),
    ("MapWorldsTower", 2),
    ("MapWorldsIceberg", 2),
    ("MapWorldsOrchard", 2),
    ("MapWorldsArcade", 3),
    ("MapWorldsPromenade", 3),
    ("MapWorldsAtoll", 3),
    ("MapWorldsMoonTempleUnique", 3),
    ("MapWorldsAcademy", 3),
    ("MapWorldsIvoryTemple", 3),
    ("MapWorldsGraveyard", 3),
];

/// 맵 ID로 은신처 등급(1~3)을 찾는다. 업스트림처럼 대소문자를 가리지 않는다.
pub fn hideout_tier(area: &str) -> Option<u8> {
    HIDEOUT_MAPS
        .iter()
        .find(|(id, _)| id.eq_ignore_ascii_case(area))
        .map(|&(_, tier)| tier)
}

/// 화자 이름에 가문 표시가 있고 대사가 첫 인사이면 악명 높은 용병이다.
pub(crate) fn is_infamous_mercenary(speaker: &str, text: &str) -> bool {
    INFAMOUS_SPEAKER_MARKS
        .iter()
        .any(|mark| speaker.contains(mark))
        && MERCENARY_GREETINGS
            .iter()
            .any(|greeting| text.contains(greeting))
}

pub(crate) fn is_graftblood_warning(msg: &str) -> bool {
    GRAFTBLOOD_MARKS.iter().any(|mark| msg.contains(mark))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapEvent {
    Hideout { tier: u8 },
    InfamousMercenary,
    Graftblood,
}

impl MapEvent {
    /// 알림 키마다 하나씩. 은신처는 등급마다 따로 끌 수 있어 등급별로 둔다.
    pub const ALL: [MapEvent; 5] = [
        Self::Hideout { tier: 1 },
        Self::Hideout { tier: 2 },
        Self::Hideout { tier: 3 },
        Self::InfamousMercenary,
        Self::Graftblood,
    ];

    /// 같은 종류의 알림이 겹치지 않게 쓰는 키.
    pub fn notice_key(self) -> &'static str {
        match self {
            Self::Hideout { tier: 1 } => "map-event-hideout-1",
            Self::Hideout { tier: 2 } => "map-event-hideout-2",
            Self::Hideout { .. } => "map-event-hideout-3",
            Self::InfamousMercenary => "map-event-infamous",
            Self::Graftblood => "map-event-graftblood",
        }
    }

    /// 지금 설정으로 이 알림을 보여도 되는지.
    pub fn is_enabled(self, settings: &MapEventsSettings) -> bool {
        settings.enabled
            && match self {
                Self::Hideout { tier } => settings.hideout && settings.tier(tier),
                Self::InfamousMercenary => settings.infamous,
                Self::Graftblood => settings.graftblood,
            }
    }
}

/// [`MapEvents::on_log`]가 돌려주는 할 일.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapEventStep {
    Show(MapEvent),
    /// [`HIDEOUT_DELAY_SECS`] 뒤 [`MapEvents::hideout_due`]에 이 번호를 넘긴다.
    CheckHideoutLater(u64),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PendingHideout {
    instance: MapInstanceKey,
    tier: u8,
    generation: u64,
}

/// 맵 이벤트 감지 상태. 같은 맵(지역 ID와 시드)에서 은신처는 한 번만 알린다.
#[derive(Debug, Default)]
pub struct MapEvents {
    current: Option<MapInstanceKey>,
    hideout: Option<PendingHideout>,
    generation: u64,
}

impl MapEvents {
    pub fn is_current_area(&self, area: &str, seed: Option<u64>, level: u32) -> bool {
        self.current.as_ref() == Some(&MapInstanceKey::new(area, seed, level))
    }

    pub fn on_log(
        &mut self,
        event: &LogEvent,
        settings: &MapEventsSettings,
    ) -> Option<MapEventStep> {
        let show = |event: MapEvent| {
            event
                .is_enabled(settings)
                .then_some(MapEventStep::Show(event))
        };
        match event {
            LogEvent::AreaGenerated { area, seed, level } => {
                self.current = Some(MapInstanceKey::new(area.as_str(), *seed, *level));
                None
            }
            LogEvent::LoginServerConnected => {
                self.reset();
                None
            }
            LogEvent::HideoutSpawned => {
                let instance = self.current.clone()?;
                if self
                    .hideout
                    .as_ref()
                    .is_some_and(|pending| pending.instance == instance)
                {
                    return None;
                }
                let tier = hideout_tier(&instance.area)
                    .filter(|&tier| MapEvent::Hideout { tier }.is_enabled(settings))?;
                self.generation += 1;
                self.hideout = Some(PendingHideout {
                    instance,
                    tier,
                    generation: self.generation,
                });
                Some(MapEventStep::CheckHideoutLater(self.generation))
            }
            LogEvent::InfamousMercenary => show(MapEvent::InfamousMercenary),
            LogEvent::GraftbloodWarning => show(MapEvent::Graftblood),
            LogEvent::AreaEntered { .. }
            | LogEvent::LevelUp { .. }
            | LogEvent::PlayerDeath { .. }
            | LogEvent::PermanentReward { .. }
            | LogEvent::NpcDialogue { .. }
            | LogEvent::WebRoot { .. } => None,
        }
    }

    /// 예약한 확인 시각이 되면 부른다. 아직 같은 맵에 있으면 알릴 은신처를 돌려준다.
    pub fn hideout_due(&mut self, generation: u64) -> Option<MapEvent> {
        let pending = self
            .hideout
            .as_ref()
            .filter(|pending| pending.generation == generation)?;
        if self.current.as_ref() == Some(&pending.instance) {
            return Some(MapEvent::Hideout { tier: pending.tier });
        }
        self.hideout = None;
        None
    }

    /// 게임 연결이나 로그 감시가 바뀌면 부른다. 현재 맵과 예약한 은신처 확인을 버린다.
    /// 번호는 이어서 늘려 이전에 예약한 확인이 새 예약과 겹치지 않게 한다.
    pub fn reset(&mut self) {
        self.current = None;
        self.hideout = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::AreaId;

    fn area(id: &str, seed: u64) -> LogEvent {
        LogEvent::AreaGenerated {
            level: 83,
            area: AreaId(id.into()),
            seed: Some(seed),
        }
    }

    fn enabled() -> MapEventsSettings {
        MapEventsSettings {
            enabled: true,
            hideout: true,
            infamous: true,
            graftblood: true,
            ..MapEventsSettings::default()
        }
    }

    #[test]
    fn hideout_is_shown_once_per_map_after_the_check() {
        let settings = enabled();
        let mut events = MapEvents::default();
        events.on_log(&area("MapWorldsSummit", 7), &settings);
        let Some(MapEventStep::CheckHideoutLater(generation)) =
            events.on_log(&LogEvent::HideoutSpawned, &settings)
        else {
            panic!("hideout check was not scheduled");
        };
        assert_eq!(events.on_log(&LogEvent::HideoutSpawned, &settings), None);
        assert_eq!(
            events.hideout_due(generation),
            Some(MapEvent::Hideout { tier: 2 })
        );
    }

    #[test]
    fn hideout_is_dropped_when_the_map_changed_before_the_check() {
        let settings = enabled();
        let mut events = MapEvents::default();
        events.on_log(&area("mapworldsgraveyard", 7), &settings);
        let Some(MapEventStep::CheckHideoutLater(generation)) =
            events.on_log(&LogEvent::HideoutSpawned, &settings)
        else {
            panic!("hideout check was not scheduled");
        };
        events.on_log(&area("HideoutFelled", 1), &settings);
        assert_eq!(events.hideout_due(generation), None);
        events.on_log(&area("MapWorldsGraveyard", 7), &settings);
        assert!(matches!(
            events.on_log(&LogEvent::HideoutSpawned, &settings),
            Some(MapEventStep::CheckHideoutLater(next)) if next != generation
        ));
        assert_eq!(events.hideout_due(generation), None);
    }

    #[test]
    fn login_cancels_the_hideout_check_even_if_the_same_map_is_reentered() {
        let settings = enabled();
        let mut events = MapEvents::default();
        let map = area("MapWorldsSummit", 7);
        events.on_log(&map, &settings);
        let Some(MapEventStep::CheckHideoutLater(generation)) =
            events.on_log(&LogEvent::HideoutSpawned, &settings)
        else {
            panic!("은신처 확인이 예약되지 않았습니다");
        };
        let line = "[INFO Client 1] Connected to test.login.invalid in 5ms.";
        if let Some(event) = crate::log::parse_line(line) {
            events.on_log(&event, &settings);
        }
        assert_eq!(events.on_log(&LogEvent::HideoutSpawned, &settings), None);
        events.on_log(&map, &settings);
        assert_eq!(events.hideout_due(generation), None);
    }

    #[test]
    fn reset_drops_the_scheduled_hideout_and_the_current_map() {
        let settings = enabled();
        let mut events = MapEvents::default();
        events.on_log(&area("MapWorldsSummit", 7), &settings);
        let Some(MapEventStep::CheckHideoutLater(generation)) =
            events.on_log(&LogEvent::HideoutSpawned, &settings)
        else {
            panic!("hideout check was not scheduled");
        };
        events.reset();
        assert_eq!(events.hideout_due(generation), None);
        assert_eq!(events.on_log(&LogEvent::HideoutSpawned, &settings), None);
        events.on_log(&area("MapWorldsSummit", 7), &settings);
        assert!(matches!(
            events.on_log(&LogEvent::HideoutSpawned, &settings),
            Some(MapEventStep::CheckHideoutLater(next)) if next != generation
        ));
        assert_eq!(events.hideout_due(generation), None);
    }

    #[test]
    fn each_event_follows_its_own_switch_and_has_its_own_key() {
        let mut settings = enabled();
        settings.hideout_t2 = false;
        let shown: Vec<_> = MapEvent::ALL
            .into_iter()
            .filter(|event| event.is_enabled(&settings))
            .collect();
        assert_eq!(
            shown,
            [
                MapEvent::Hideout { tier: 1 },
                MapEvent::Hideout { tier: 3 },
                MapEvent::InfamousMercenary,
                MapEvent::Graftblood,
            ]
        );
        settings.hideout = false;
        assert!(!MapEvent::Hideout { tier: 1 }.is_enabled(&settings));
        let mut keys: Vec<_> = MapEvent::ALL.map(MapEvent::notice_key).to_vec();
        keys.dedup();
        assert_eq!(keys.len(), MapEvent::ALL.len());
    }

    #[test]
    fn hideout_respects_tiers_maps_and_switch() {
        let mut settings = enabled();
        settings.hideout_t3 = false;
        let mut events = MapEvents::default();
        for (map, expected) in [
            ("MapWorldsAtoll", false),
            ("MapWorldsBeach", false),
            ("MapWorldsTerrace", true),
        ] {
            events.on_log(&area(map, 1), &settings);
            assert_eq!(
                events
                    .on_log(&LogEvent::HideoutSpawned, &settings)
                    .is_some(),
                expected,
                "{map}"
            );
        }
        settings.hideout = false;
        events.on_log(&area("MapWorldsSummit", 2), &settings);
        assert_eq!(events.on_log(&LogEvent::HideoutSpawned, &settings), None);
        assert_eq!(
            MapEvents::default().on_log(&LogEvent::HideoutSpawned, &enabled()),
            None
        );
    }

    #[test]
    fn disabled_tier_does_not_reserve_an_instance_before_it_is_enabled() {
        let mut settings = enabled();
        let mut events = MapEvents::default();
        events.on_log(&area("MapWorldsSummit", 7), &settings);
        settings.hideout_t2 = false;
        assert_eq!(events.on_log(&LogEvent::HideoutSpawned, &settings), None);
        settings.hideout_t2 = true;
        assert!(matches!(
            events.on_log(&LogEvent::HideoutSpawned, &settings),
            Some(MapEventStep::CheckHideoutLater(_))
        ));
    }

    #[test]
    fn main_switch_silences_every_notice() {
        let mut settings = enabled();
        settings.enabled = false;
        assert!(
            MapEvent::ALL
                .iter()
                .all(|event| !event.is_enabled(&settings))
        );
        let mut events = MapEvents::default();
        events.on_log(&area("MapWorldsTerrace", 1), &settings);
        for event in [
            LogEvent::HideoutSpawned,
            LogEvent::InfamousMercenary,
            LogEvent::GraftbloodWarning,
        ] {
            assert_eq!(events.on_log(&event, &settings), None);
        }
        settings.enabled = true;
        assert!(
            events
                .on_log(&LogEvent::HideoutSpawned, &settings)
                .is_some()
        );
    }

    #[test]
    fn mercenary_and_graftblood_follow_their_switches() {
        let mut settings = enabled();
        let mut events = MapEvents::default();
        assert_eq!(
            events.on_log(&LogEvent::InfamousMercenary, &settings),
            Some(MapEventStep::Show(MapEvent::InfamousMercenary))
        );
        assert_eq!(
            events.on_log(&LogEvent::GraftbloodWarning, &settings),
            Some(MapEventStep::Show(MapEvent::Graftblood))
        );
        settings.infamous = false;
        settings.graftblood = false;
        assert_eq!(events.on_log(&LogEvent::InfamousMercenary, &settings), None);
        assert_eq!(events.on_log(&LogEvent::GraftbloodWarning, &settings), None);
    }

    #[test]
    fn infamous_needs_both_house_mark_and_first_greeting() {
        let greeting = MERCENARY_GREETINGS[1];
        assert!(is_infamous_mercenary("Example, the Keitan", greeting));
        assert!(!is_infamous_mercenary("Example", greeting));
        assert!(!is_infamous_mercenary(
            "Example, the Keitan",
            "Hello there."
        ));
    }

    #[test]
    fn hideout_without_any_tier_is_not_an_enabled_notice() {
        let mut settings = MapEventsSettings::default();
        assert!(!settings.any());
        settings.hideout = true;
        assert!(settings.any());
        settings.hideout_t1 = false;
        settings.hideout_t2 = false;
        settings.hideout_t3 = false;
        assert!(!settings.any());
        settings.graftblood = true;
        assert!(settings.any());
    }
}
