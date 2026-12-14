// 추출할 표, 언어, 한국어 확인용 값(설계 §2.1의 1, §2.2)

export const TABLES = ["BaseItemTypes", "ArmourTypes", "Words", "SkillGems", "WorldAreas", "Quest", "QuestRewards", "QuestRewardOffers", "NPCs", "NPCTalk", "Characters", "Ascendancy", "ItemClasses", "ClientStrings", "MonsterVarieties", "PassiveSkills"] as const;

export const LANGUAGES = ["English", "Korean"] as const;
export type Game = "poe1" | "poe2";

export const POE2_COLUMNS: Record<string, readonly string[]> = {
  WorldAreas: ["Id", "Name", "Act", "IsTown", "AreaLevel"],
  ClientStrings: ["Id", "Text"],
  BaseItemTypes: ["Id", "Name", "ItemClass"],
  ArmourTypes: ["BaseItemType", "Armour", "Evasion", "EnergyShield"],
  CurrencyItems: ["BaseItemType", "Description"],
  Words: ["Wordlist", "Text", "Text2"],
  SkillGems: ["BaseItemType", "IsVaalVariant", "GemType", "GemColour", "MinLevelReq", "IsSpiritGem"],
  ItemClasses: ["Id", "Name"],
  Characters: ["Id", "Name"],
  Ascendancy: ["Id", "Name", "Character"],
  NPCs: ["Id", "Name"],
  MonsterVarieties: ["Id", "Name"],
  Quest: ["Id", "Act", "Name"],
  PassiveSkills: ["Id", "Name", "IsNotable"],
};

export const KOREAN_CHECKS = {
  poe1: ["화염구", "아이템 종류", "라이온아이 초소"],
  poe2: ["화염구", "아이템 종류", "클리어펠 야영지"],
} as const;
