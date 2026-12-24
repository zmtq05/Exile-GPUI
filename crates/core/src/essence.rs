use std::sync::LazyLock;

use crate::{datapack::DataPack, game::Game, item_text::ItemText};

const SPECIAL: [&str; 4] = [
    "Essence of Hysteria",
    "Essence of Insanity",
    "Essence of Horror",
    "Essence of Delirium",
];
const TIERS: [&str; 7] = [
    "Whispering",
    "Muttering",
    "Weeping",
    "Wailing",
    "Screaming",
    "Shrieking",
    "Deafening",
];

/// PoE2 1.0 에센스·합금이 붙이는 속성. poe2db.tw/kr/Essence(1.0.0 기준)를 옮겼다.
/// 한 줄은 `한국어 이름|영어 이름|장비: 효과|…`이다. 한국어 이름이 다르면 데이터 팩의 영어 이름으로 찾는다.
/// 영어 이름은 PoE2DB 주소에서 옮겨 작은따옴표가 빠져 있으므로 비교할 때 작은따옴표를 무시한다.
const POE2_ESSENCES: &str = r#"하위 육신의 에센스|Lesser Essence of the Body|방어구 또는 허리띠: 생명력 최대치 +(30—39)|장신구: 생명력 최대치 +(20—29)
하위 정신의 에센스|Lesser Essence of the Mind|허리띠, 장화, 장갑, 투구 또는 장신구: 마나 최대치 +(25—34)
하위 강화의 에센스|Lesser Essence of Enhancement|방어구: 방어도, 회피, 에너지 보호막 (27—42)% 증가
하위 마모의 에센스|Lesser Essence of Abrasion|한손 근접 무기 또는 활: 물리 피해 (4—6)~(7—11) 추가|양손 근접 무기, 덫 또는 석궁: 물리 피해 (5—8)~(9—14) 추가
하위 화염의 에센스|Lesser Essence of Flames|한손 근접 무기 또는 활: 화염 피해 (4—6)~(7—10) 추가|양손 근접 무기, 덫 또는 석궁: 화염 피해 (5—9)~(9—15) 추가
하위 얼음의 에센스|Lesser Essence of Ice|한손 근접 무기 또는 활: 냉기 피해 (3—5)~(6—9) 추가|양손 근접 무기, 덫 또는 석궁: 냉기 피해 (5—8)~(8—13) 추가
하위 전기의 에센스|Lesser Essence of Electricity|한손 근접 무기 또는 활: 번개 피해 1~(13—19) 추가|양손 근접 무기, 덫 또는 석궁: 번개 피해 (1—2)~(17—25) 추가
하위 폐허의 에센스|Lesser Essence of Ruin|방어구, 허리띠 또는 장신구: 카오스 저항 +(4—7)%
하위 전투의 에센스|Lesser Essence of Battle|무도 무기: 정확도 +(61—84)
하위 마술의 에센스|Lesser Essence of Sorcery|마법봉: 주문 피해 (24—26)% 증폭|집중구: 주문 피해 (13—15)% 증폭|지팡이: 주문 피해 (38—43)% 증폭
하위 가속의 에센스|Lesser Essence of Haste|근접 무기: 공격 속도 (11—13)% 증가|원거리 무기: 공격 속도 (8—10)% 증가
하위 무한의 에센스|Lesser Essence of the Infinite|장비: 힘, 민첩 또는 지능 +(9—12)
육신의 에센스|Essence of the Body|허리띠, 갑옷, 투구 또는 방패: 생명력 최대치 +(100—119)|목걸이, 장화, 장갑 또는 반지: 생명력 최대치 +(80—99)
정신의 에센스|Essence of the Mind|허리띠, 장화, 장갑 또는 투구: 마나 최대치 +(65—79)|장신구: 마나 최대치 +(80—89)
강화의 에센스|Essence of Enhancement|방어구: 방어도, 회피, 에너지 보호막 (56—67)% 증가
마모의 에센스|Essence of Abrasion|한손 근접 무기 또는 활: 물리 피해 (10—15)~(18—26) 추가|양손 근접 무기, 덫 또는 석궁: 물리 피해 (13—20)~(23—34) 추가
화염의 에센스|Essence of Flames|한손 근접 무기 또는 활: 화염 피해 (20—24)~(32—37) 추가|양손 근접 무기, 덫 또는 석궁: 화염 피해 (27—34)~(41—52) 추가
얼음의 에센스|Essence of Ice|한손 근접 무기 또는 활: 냉기 피해 (17—20)~(26—32) 추가|양손 근접 무기, 덫 또는 석궁: 냉기 피해 (23—28)~(35—43) 추가
전기의 에센스|Essence of Electricity|한손 근접 무기 또는 활: 번개 피해 (1—3)~(55—60) 추가|양손 근접 무기, 덫 또는 석궁: 번개 피해 (1—4)~(73—81) 추가
폐허의 에센스|Essence of Ruin|방어구, 허리띠 또는 장신구: 카오스 저항 +(8—11)%
전투의 에센스|Essence of Battle|무도 무기: 정확도 +(124—167)
마술의 에센스|Essence of Sorcery|마법봉: 주문 피해 (32—36)% 증폭|집중구: 주문 피해 (16—17)% 증폭|지팡이: 주문 피해 (51—57)% 증폭
가속의 에센스|Essence of Haste|근접 무기: 공격 속도 (17—19)% 증가|원거리 무기: 공격 속도 (11—13)% 증가
무한의 에센스|Essence of the Infinite|장비: 힘, 민첩 또는 지능 +(17—20)
상위 육신의 에센스|Greater Essence of the Body|허리띠, 갑옷, 투구 또는 방패: 생명력 최대치 +(120—139)|목걸이, 장화 또는 장갑: 생명력 최대치 +(100—119)
상위 정신의 에센스|Greater Essence of the Mind|허리띠, 장화, 장갑 또는 투구: 마나 최대치 +(80—89)|장신구: 마나 최대치 +(90—104)
상위 강화의 에센스|Greater Essence of Enhancement|방어구: 방어도, 회피, 에너지 보호막 (68—79)% 증가
상위 마모의 에센스|Greater Essence of Abrasion|한손 근접 무기 또는 활: 물리 피해 (16—24)~(28—42) 추가|양손 근접 무기, 덫 또는 석궁: 물리 피해 (21—32)~(36—54) 추가
상위 화염의 에센스|Greater Essence of Flames|한손 근접 무기 또는 활: 화염 피해 (35—44)~(56—71) 추가|양손 근접 무기, 덫 또는 석궁: 화염 피해 (51—64)~(77—98) 추가
상위 얼음의 에센스|Greater Essence of Ice|한손 근접 무기 또는 활: 냉기 피해 (31—38)~(47—59) 추가|양손 근접 무기, 덫 또는 석궁: 냉기 피해 (42—53)~(64—81) 추가
상위 전기의 에센스|Greater Essence of Electricity|한손 근접 무기 또는 활: 번개 피해 (1—6)~(85—107) 추가|양손 근접 무기, 덫 또는 석궁: 번개 피해 (1—8)~(117—149) 추가
상위 폐허의 에센스|Greater Essence of Ruin|방어구, 허리띠 또는 장신구: 카오스 저항 +(16—19)%
상위 전투의 에센스|Greater Essence of Battle|무도 무기, 장갑 또는 화살통: 정확도 +(237—346)
상위 마술의 에센스|Greater Essence of Sorcery|마법봉: 주문 피해 (42—46)% 증폭|집중구: 주문 피해 (18—19)% 증폭|지팡이: 주문 피해 (67—76)% 증폭
상위 가속의 에센스|Greater Essence of Haste|근접 무기: 공격 속도 (23—25)% 증가|원거리 무기: 공격 속도 (14—16)% 증가
상위 무한의 에센스|Greater Essence of the Infinite|장비: 힘, 민첩 또는 지능 +(25—27)
완벽한 육신의 에센스|Perfect Essence of the Body|갑옷: 최대 생명력 (8—10)% 증가
완벽한 정신의 에센스|Perfect Essence of the Mind|반지: 최대 마나 (4—6)% 증가
완벽한 강화의 에센스|Perfect Essence of Enhancement|목걸이: 일반 방어도, 회피, 에너지 보호막 (20—30)% 증가
완벽한 마모의 에센스|Perfect Essence of Abrasion|한손 근접 무기 또는 활: 피해의 (15—20)%를 추가 물리 피해로 획득|양손 근접 무기, 덫 또는 석궁: 피해의 (25—33)%를 추가 물리 피해로 획득
완벽한 화염의 에센스|Perfect Essence of Flames|한손 근접 무기 또는 활: 피해의 (15—20)%를 추가 화염 피해로 획득|양손 근접 무기, 덫 또는 석궁: 피해의 (25—33)%를 추가 화염 피해로 획득
완벽한 얼음의 에센스|Perfect Essence of Ice|한손 근접 무기 또는 활: 피해의 (15—20)%를 추가 냉기 피해로 획득|양손 근접 무기, 덫 또는 석궁: 피해의 (25—33)%를 추가 냉기 피해로 획득
완벽한 전기의 에센스|Perfect Essence of Electricity|한손 근접 무기 또는 활: 피해의 (15—20)%를 추가 번개 피해로 획득|양손 근접 무기, 덫 또는 석궁: 피해의 (25—33)%를 추가 번개 피해로 획득
완벽한 폐허의 에센스|Perfect Essence of Ruin|갑옷: 피격 시 물리 피해의 (10—15)%를 카오스 피해로 받음
완벽한 전투의 에센스|Perfect Essence of Battle|한손 근접 무기 또는 활: 모든 공격 스킬 레벨 +2|양손 근접 무기, 덫 또는 석궁: 모든 공격 스킬 레벨 +3
완벽한 마술의 에센스|Perfect Essence of Sorcery|마법봉: 모든 주문 스킬 레벨 +2|지팡이: 모든 주문 스킬 레벨 +3
완벽한 가속의 에센스|Perfect Essence of Haste|무도 무기: 이 무기로 명중시켜 처치 시 (20—25)%의 확률로 맹공 획득
완벽한 무한의 에센스|Perfect Essence of the Infinite|목걸이: 힘, 민첩 또는 지능 (7—10)% 증가
하위 추구의 에센스|Lesser Essence of Seeking|무도 무기: 치명타 확률 (17—26)% 증가|집중구 또는 마법봉: 주문 치명타 명중 확률 (34—39)% 증가|지팡이: 주문 치명타 명중 확률 (50—59)% 증가
추구의 에센스|Essence of Seeking|무도 무기: 치명타 확률 (27—36)% 증가|집중구 또는 마법봉: 주문 치명타 명중 확률 (40—46)% 증가|지팡이: 주문 치명타 명중 확률 (60—69)% 증가
상위 추구의 에센스|Greater Essence of Seeking|무도 무기: 치명타 확률 (37—46)% 증가|집중구 또는 마법봉: 주문 치명타 명중 확률 (47—53)% 증가|지팡이: 주문 치명타 명중 확률 (70—79)% 증가
완벽한 추구의 에센스|Perfect Essence of Seeking|갑옷: 플레이어에 대한 명중의 치명타 피해 보너스 (40—50)% 감소
발작의 에센스|Essence of Hysteria|투구: 모든 소환수 스킬 레벨 +1|갑옷: (64—97)~(98—145) 물리 가시 피해|장갑: 치명타 피해 보너스 (25—29)% 증가|장화: 이동 속도 30% 증가|반지: 마나 재생 속도 (50—59)% 증가|목걸이: 받은 피해의 (19—21)%를 생명력으로 회생|허리띠: 기절 한계치 +(254—304)|방패: 막기 확률 (20—24)% 증가|화살통: 활 스킬로 주는 피해 (36—40)% 증가|집중구: 에너지 보호막 재충전 속도 (20—23)% 증가
섬망의 에센스|Essence of Delirium|갑옷: 무작위 주요 패시브 스킬 할당
경악의 에센스|Essence of Horror|장갑 또는 장화: 장착된 아이템의 효과 60% 증가
광기의 에센스|Essence of Insanity|허리띠: 타락 시 아이템이 인챈트 2개 획득
심연의 에센스|Essence of the Abyss|장비: 심연의 군주의 징표
균열의 에센스|Essence of the Breach|장신구: 최대 퀄리티 +20%
하위 절연의 에센스|Lesser Essence of Insulation|방어구, 허리띠 또는 장신구: 화염 저항 +(11—15)%
절연의 에센스|Essence of Insulation|방어구, 허리띠 또는 장신구: 화염 저항 +(21—25)%
상위 절연의 에센스|Greater Essence of Insulation|방어구, 허리띠 또는 장신구: 화염 저항 +(31—35)%
완벽한 절연의 에센스|Perfect Essence of Insulation|허리띠: 받은 화염 피해의 (26—30)%를 생명력으로 회생
하위 해동의 에센스|Lesser Essence of Thawing|방어구, 허리띠 또는 장신구: 냉기 저항 +(11—15)%
해동의 에센스|Essence of Thawing|방어구, 허리띠 또는 장신구: 냉기 저항 +(21—25)%
상위 해동의 에센스|Greater Essence of Thawing|방어구, 허리띠 또는 장신구: 냉기 저항 +(31—35)%
완벽한 해동의 에센스|Perfect Essence of Thawing|투구: 냉기 피해의 (26—30)%를 생명력으로 회생
하위 접지의 에센스|Lesser Essence of Grounding|방어구, 허리띠 또는 장신구: 번개 저항 +(11—15)%
접지의 에센스|Essence of Grounding|방어구, 허리띠 또는 장신구: 번개 저항 +(21—25)%
상위 접지의 에센스|Greater Essence of Grounding|방어구, 허리띠 또는 장신구: 번개 저항 +(31—35)%
완벽한 접지의 에센스|Perfect Essence of Grounding|장갑: 받은 번개 피해의 (26—30)%를 생명력으로 회생
하위 기민성의 에센스|Lesser Essence of Alacrity|집중구 또는 마법봉: 시전 속도 (13—15)% 증가|지팡이: 시전 속도 (19—23)% 증가
기민성의 에센스|Essence of Alacrity|집중구 또는 마법봉: 시전 속도 (16—18)% 증가|지팡이: 시전 속도 (24—28)% 증가
상위 기민성의 에센스|Greater Essence of Alacrity|집중구 또는 마법봉: 시전 속도 (22—24)% 증가|지팡이: 시전 속도 (34—37)% 증가
완벽한 기민성의 에센스|Perfect Essence of Alacrity|집중구 또는 마법봉: 마나 소모 효율 (18—20)% 증가|지팡이: 마나 소모 효율 (28—32)% 증가
하위 풍요의 에센스|Lesser Essence of Opulence|장화, 장갑, 투구 또는 장신구: 발견하는 아이템 희귀도 (6—10)% 증가
풍요의 에센스|Essence of Opulence|장화, 장갑, 투구 또는 장신구: 발견하는 아이템 희귀도 (11—14)% 증가
상위 풍요의 에센스|Greater Essence of Opulence|장화, 장갑, 투구 또는 장신구: 발견하는 아이템 희귀도 (15—18)% 증가
완벽한 풍요의 에센스|Perfect Essence of Opulence|장갑: 처치한 적이 떨어뜨리는 골드 수량 (10—15)% 증가
하위 지휘의 에센스|Lesser Essence of Command|셉터: 접근해 있는 동료가 주는 피해 (35—44)% 증가
지휘의 에센스|Essence of Command|셉터: 접근해 있는 동료가 주는 피해 (55—64)% 증가
상위 지휘의 에센스|Greater Essence of Command|셉터: 접근해 있는 동료가 주는 피해 (75—89)% 증가
완벽한 지휘의 에센스|Perfect Essence of Command|셉터: 오라 스킬의 강도 (15—20)% 증가
룬 합금|Runic Alloy|반지: 최대 룬 수호 +(37—49)|목걸이: 최대 룬 수호 (6—10)% 증가|허리띠: 룬 수호 재생 속도 (15—20)% 증가
적응형 합금|Adaptive Alloy|지팡이: 룬 수호가 없을 때 피해의 (42—52)%를 추가 화염 피해로 획득|마법봉: 룬 수호가 없을 때 피해의 (21—26)%를 추가 화염 피해로 획득|셉터: 명령 스킬을 사용할 때마다 (30—50)%의 초과 확률로 인형사 중첩 획득|장갑: 룬 수호가 없는 동안 공격 속도 (10—15)% 증가
보호의 합금|Protective Alloy|허리띠: 호신부 사용 시 룬 수호 (32—45)% 회복|무기: 최대 룬 수호 +(51—74)|방패: 막아낼 시 룬 수호 (10—15) 회복
팽창하는 합금|Expansive Alloy|장갑: 잔류물을 (35—50)% 더 먼 곳에서 획득 가능|갑옷: 접근 효과 범위 (35—50)% 증가|투구: 마나 소모 효율 (18—29)% 증가|장화: 소환한 소환수의 일시적 소환수 스킬 제한 +(1—2)
재빠른 합금|Swift Alloy|장갑: 시전 속도 (9—12)% 증가|반지: 공격 속도 (7—9)% 증가|방패 또는 집중구: 토템 설치 속도 (30—49)% 증가
회오리바람 합금|Cyclonic Alloy|갑옷: 디버프의 감속 효력 (15—30)% 감소|장화: 스킬 효과 지속시간 (15—19)% 증가|장갑: 적에게 적용되는 피해를 주는 상태 이상의 지속시간 (20—25)% 증가|투구: 집정관 버프 지속시간 (35—42)% 증가
분광 합금|Prismatic Alloy|장갑: 피해가 (9—15)%의 원소 저항 관통|무도 무기: 플레이어가 유발하는 상태 이상의 강도 (20—30)% 증가|집중구, 지팡이 또는 마법봉: 노출 효과 (40—50)% 증가|셉터: 소환수의 피해를 주는 상태 이상의 강도 (40—49)% 증가
신비한 합금|Mystic Alloy|투구: 주문 스킬의 효과 범위 (10—15)% 증가|장갑: 공격 효과 범위 (10—15)% 증가|장화: 정신력 +(10—15)|화살통: 투사체 공격 시 (25—35)% 확률로 연쇄|시전자 무기: 원소 주입 수치 최대치 +1
군왕의 합금|Sovereign Alloy|무기: 장착된 아이템의 효과 (20—30)% 증가|방어구: 룬 수호 (24—30)% 증가|장신구 또는 허리띠: 비고정 저항 속성 부여 규모 (20—30)% 증가
천공의 합금|Celestial Alloy|지팡이 또는 마법봉: 마나 최대치 +(142—188), 모든 주문 스킬 레벨 +1|무도 무기: 정확도 +(327—427), 치명타 확률 (5—8)% 증가
초월의 합금|Transcendent Alloy|지팡이: 시전 속도 (39—47)% 증가, 원소 피해의 (11—16)%를 추가 냉기 피해로 획득|집중구 또는 마법봉: 시전 속도 (26—31)% 증가, 원소 피해의 (7—11)%를 추가 냉기 피해로 획득|무도 무기: 물리 피해 (15—20)% 증가, 모든 능력치 +(7—10)
룬 결속사의 합금|The Runebinders Alloy|지팡이: 식물이 과성장하면 (25—50)% 확률로 자연의 집정관 획득|마법봉: 원소 스킬 제한 +1|셉터: 인형사 최대 중첩 +(3—4)|석궁: 쇠뇌 토템 수 제한 +2|활: 플레이어의 징표 스킬의 효과 (40—50)% 증가
룬 아버지의 합금|The Runefathers Alloy|철퇴: 스킬 사용 시 (60—75)% 확률로 영광의 40%를 유지|육척봉: 폭풍의 종이 추가 (4—5)회 명중 후 파괴됨|창: 무기 공격 범위 +(8—10)|부적: 명중의 번개 피해가 인화성 및 점화 강도에도 반영
"#;

/// 등급 접두어 없이 희귀 아이템 속성을 바꾸는 특수 에센스.
const POE2_SPECIAL: [&str; 6] = [
    "발작의 에센스",
    "섬망의 에센스",
    "경악의 에센스",
    "광기의 에센스",
    "심연의 에센스",
    "균열의 에센스",
];
const POE2_UPGRADE: &str = "마법 아이템을 희귀로 올리며 아래 속성 1개를 확정으로 붙입니다.";
const POE2_REPLACE: &str = "희귀 아이템의 무작위 속성 1개를 지우고 아래 속성을 붙입니다.";

fn without_apostrophes(text: &str) -> impl Iterator<Item = char> + '_ {
    text.chars()
        .filter(|&ch| ch != '\'' && ch != '’')
        .flat_map(char::to_lowercase)
}

fn poe2_notes(korean: &str, english: Option<&str>) -> Vec<String> {
    static ROWS: LazyLock<Vec<(&str, &str, &str)>> = LazyLock::new(|| {
        POE2_ESSENCES
            .lines()
            .filter_map(|line| {
                let mut fields = line.splitn(3, '|');
                Some((fields.next()?, fields.next()?, fields.next()?))
            })
            .collect()
    });
    let found = ROWS.iter().find_map(|&(ko, en, effects)| {
        (ko == korean
            || english
                .is_some_and(|english| without_apostrophes(en).eq(without_apostrophes(english))))
        .then_some((ko, effects))
    });
    let Some((name, effects)) = found else {
        return Vec::new();
    };
    let (label, action) = if name.ends_with("합금") {
        ("합금", POE2_REPLACE)
    } else if name == "균열의 에센스" {
        (
            "특수 에센스",
            "희귀 아이템의 무작위 속성 1개를 지우고 분열된 제작 속성으로 아래 속성을 붙입니다.",
        )
    } else if POE2_SPECIAL.contains(&name) {
        ("특수 에센스", POE2_REPLACE)
    } else if name.starts_with("완벽한 ") {
        ("에센스 등급: 완벽", POE2_REPLACE)
    } else if name.starts_with("상위 ") {
        ("에센스 등급: 상위", POE2_UPGRADE)
    } else if name.starts_with("하위 ") {
        ("에센스 등급: 하위", POE2_UPGRADE)
    } else {
        ("에센스 등급: 일반", POE2_UPGRADE)
    };
    [label, action]
        .into_iter()
        .chain(effects.split('|'))
        .map(str::to_owned)
        .collect()
}

/// PoE1 에센스 장비별 효과. `tools/essences/poe1.py`가 RePoE 한국어 추출본에서 만든다.
const POE1_TABLE: &str = include_str!("../data/essences-poe1.txt");

/// PoE1 에센스 위에서 Omni를 누르는 동안 띄우는 표 한 줄. 상류 `EssenceTooltip`처럼
/// 지금 등급 효과를 보이고, 다음 등급에만 있는 장비 줄은 `current`가 비어 있다.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EssenceRow {
    pub label: String,
    pub current: Option<String>,
    pub next: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EssenceTable {
    /// 현재 에센스 등급(1~7).
    pub tier: u8,
    pub rows: Vec<EssenceRow>,
}

impl EssenceTable {
    pub fn next_tier(&self) -> Option<u8> {
        (usize::from(self.tier) < TIERS.len()).then_some(self.tier + 1)
    }
}

fn poe1_english<'a>(item: &'a ItemText, pack: &'a DataPack) -> &'a str {
    let base = |name: &str| pack.base_in_class(name, &item.class);
    base(&item.name)
        .or_else(|| item.base.as_deref().and_then(base))
        .map_or(item.name.as_str(), |base| base.en.as_str())
}

/// 상류 `omni-key.ahk:282`·`qol tools.ahk:392`의 PoE1 에센스 표. 등급이 붙은 계열만 표가 있고
/// 특수 에센스와 타락의 잔재는 상류처럼 없다.
pub fn poe1_table(item: &ItemText, pack: &DataPack) -> Option<EssenceTable> {
    match pack.meta.game {
        Game::Poe1 => poe1_table_for(poe1_english(item, pack)),
        Game::Poe2 => None,
    }
}

/// 영어 이름(`Wailing Essence of Hatred`)으로 표를 찾는다.
pub fn poe1_table_for(english: &str) -> Option<EssenceTable> {
    let lower = english.trim().to_ascii_lowercase();
    let (tier, family) = lower.split_once(" essence of ")?;
    let tier = TIERS
        .iter()
        .position(|label| label.eq_ignore_ascii_case(tier))?;
    let lines = POE1_TABLE
        .lines()
        .skip_while(|line| {
            !line
                .strip_prefix('@')
                .is_some_and(|name| name.eq_ignore_ascii_case(family))
        })
        .skip(1)
        .take_while(|line| !line.starts_with('@'));
    let text = |fields: &[&str], index: usize| {
        fields
            .get(index + 1)
            .filter(|text| !text.is_empty())
            .map(|text| (*text).to_owned())
    };
    let rows: Vec<EssenceRow> = lines
        .filter_map(|line| {
            let fields: Vec<&str> = line.split('|').collect();
            let current = text(&fields, tier);
            let next = text(&fields, tier + 1);
            (current.is_some() || next.is_some()).then(|| EssenceRow {
                label: fields[0].to_owned(),
                current,
                next,
            })
        })
        .collect();
    // 상류처럼 지금 등급 줄을 먼저, 다음 등급에만 있는 줄을 그 뒤에 둔다.
    let (mut rows, added): (Vec<_>, Vec<_>) =
        rows.into_iter().partition(|row| row.current.is_some());
    rows.extend(added);
    (!rows.is_empty()).then_some(EssenceTable {
        tier: (tier + 1) as u8,
        rows,
    })
}

pub fn notes(item: &ItemText, pack: &DataPack) -> Vec<String> {
    match pack.meta.game {
        Game::Poe1 => {}
        Game::Poe2 => {
            if !matches!(item.class.as_str(), "Currency" | "StackableCurrency") {
                return Vec::new();
            }
            let korean = item.name.trim();
            let english = pack
                .base_in_class(korean, &item.class)
                .map(|base| base.en.as_str());
            return poe2_notes(korean, english);
        }
    }
    let name = poe1_english(item, pack);
    if name.eq_ignore_ascii_case("Remnant of Corruption") {
        return vec![
            "에센스에 갇힌 몬스터를 타락시키던 화폐입니다.".into(),
            "3.27부터는 바알 오브를 사용합니다.".into(),
        ];
    }
    if SPECIAL
        .iter()
        .any(|special| name.eq_ignore_ascii_case(special))
    {
        return vec!["에센스 몬스터 타락으로 얻는 특수 에센스입니다.".into()];
    }
    let english = name.to_ascii_lowercase();
    let Some((tier, family)) = english.split_once(" essence of ") else {
        return Vec::new();
    };
    let Some(index) = TIERS
        .iter()
        .position(|label| label.eq_ignore_ascii_case(tier))
    else {
        return Vec::new();
    };
    // 등급 낱말은 카카오 아이템 이름에 이미 보이므로 영어 등급 이름 대신 순번만 적는다.
    let mut notes = vec![format!("에센스 등급 {}/{}", index + 1, TIERS.len())];
    if matches!(family, "misery" | "envy" | "dread" | "scorn") {
        notes.push("몬스터 타락 시 특수 에센스로 변환 가능".into());
        for english in SPECIAL {
            let name = pack
                .items
                .bases
                .values()
                .find(|base| base.en.eq_ignore_ascii_case(english) && !base.ko.is_empty())
                .map_or(english, |base| base.ko.as_str());
            notes.push(name.into());
        }
    } else {
        // 최고 등급은 더 오르지 않지만 종류는 바뀔 수 있다.
        notes.push(if index + 1 < TIERS.len() {
            "타락 시 등급 상승 또는 종류 변경 가능".into()
        } else {
            "타락 시 종류 변경 가능".into()
        });
        notes.push("특수 에센스로는 변환되지 않습니다.".into());
    }
    notes
}

#[cfg(test)]
mod tests {
    use super::{EssenceRow, EssenceTable, POE1_TABLE, TIERS, poe1_table_for, poe2_notes};

    fn row(label: &str, current: Option<&str>, next: Option<&str>) -> EssenceRow {
        EssenceRow {
            label: label.into(),
            current: current.map(Into::into),
            next: next.map(Into::into),
        }
    }

    #[test]
    fn poe1_table_shows_current_tier_and_next_tier_per_slot() {
        let table = poe1_table_for("Wailing Essence of Hatred").expect("증오 표");
        assert_eq!(table.tier, 4);
        assert_eq!(table.next_tier(), Some(5));
        assert_eq!(table.rows.len(), 4);
        assert_eq!(
            table.rows[2],
            row(
                "방어구, 화살통, 허리띠",
                Some("냉기 저항 +(24-29)%"),
                Some("냉기 저항 +(36-41)%"),
            )
        );
        let top = poe1_table_for("DEAFENING ESSENCE OF HATRED").expect("최고 등급");
        assert_eq!(top.tier, 7);
        assert_eq!(top.next_tier(), None);
        assert!(top.rows.iter().all(|row| row.next.is_none()));
    }

    #[test]
    fn poe1_table_puts_next_tier_only_slots_last() {
        // 열성 계열은 Wailing 등급부터 있다.
        let table = poe1_table_for("Weeping Essence of Zeal").expect("열성 표");
        assert!(table.rows.iter().all(|row| row.current.is_none()));
        let EssenceTable { rows, .. } = poe1_table_for("Wailing Essence of Zeal").expect("열성 표");
        assert_eq!(
            rows[0],
            row(
                "활, 마법봉",
                Some("공격 속도 (11-12)% 증가"),
                Some("공격 속도 (13-14)% 증가")
            )
        );
    }

    #[test]
    fn poe1_table_skips_specials_remnant_and_unknown_names() {
        for name in [
            "Essence of Hysteria",
            "Remnant of Corruption",
            "Loud Essence of Hatred",
            "Deafening Essence of Nothing",
        ] {
            assert_eq!(poe1_table_for(name), None, "{name}");
        }
    }

    #[test]
    fn poe1_table_data_has_seven_tiers_per_row() {
        let mut families = 0;
        for line in POE1_TABLE.lines().filter(|line| !line.starts_with('#')) {
            if line.starts_with('@') {
                families += 1;
            } else {
                assert_eq!(line.split('|').count(), TIERS.len() + 1, "{line}");
            }
        }
        assert_eq!(families, 20);
    }

    #[test]
    fn poe2_essence_preserves_english_aliases_and_first_matching_row() {
        let alloy = poe2_notes("룬 아버지의 합금", None);
        assert!(!alloy.is_empty());
        for name in ["The Runefather’s Alloy", "THE RUNEFATHER'S ALLOY"] {
            assert_eq!(poe2_notes("다른 이름", Some(name)), alloy);
        }
        assert_eq!(
            poe2_notes("룬 아버지의 합금", Some("Lesser Essence of the Body")),
            poe2_notes("하위 육신의 에센스", None)
        );
    }
}
