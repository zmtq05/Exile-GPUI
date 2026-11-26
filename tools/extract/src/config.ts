// 추출할 표, 언어, 한국어 확인용 값(설계 §2.1의 1, §2.2)

export const TABLES = ["BaseItemTypes", "ArmourTypes", "Words", "SkillGems", "WorldAreas", "Quest", "QuestRewards", "QuestRewardOffers", "NPCs", "NPCTalk", "Characters", "Ascendancy", "ItemClasses", "ClientStrings", "MonsterVarieties"] as const;

export const LANGUAGES = ["English", "Korean"] as const;

export const KOREAN_CHECKS = ["화염구", "아이템 종류", "라이온아이 초소"] as const;
