// 추출할 표, 언어, 한국어 확인용 값(설계 §2.1의 1, §2.2)

export const TABLES = ["BaseItemTypes", "ArmourTypes", "Words", "SkillGems", "WorldAreas", "Quest", "QuestRewards", "QuestRewardOffers", "NPCs", "NPCTalk", "Characters", "Ascendancy", "ItemClasses", "ClientStrings", "MonsterVarieties", "PassiveSkills", "Stats", "Mods", "BlightCraftingItems", "BlightCraftingRecipes", "BlightCraftingResults"] as const;

/** 능력치 줄 문구(성유 / 감정 효과). 앞 파일의 문구가 뒤 파일보다 먼저다. */
export const STAT_DESCRIPTIONS = ["passive_skill_stat_descriptions", "stat_descriptions"] as const;

export const LANGUAGES = ["English", "Korean"] as const;
export type Game = "poe1" | "poe2";

/** 행이 많은 PoE1 표는 쓰는 열만 남긴다. 여기 없는 표는 모든 열을 쓴다. */
export const POE1_COLUMNS: Record<string, readonly string[]> = {
  Stats: ["Id"],
  Mods: ["Id", "StatsKey1", "StatsKey2", "StatsKey3", "StatsKey4", "Stat1Min", "Stat2Min", "Stat3Min", "Stat4Min"],
};

export const POE2_COLUMNS: Record<string, readonly string[]> = {
  WorldAreas: ["Id", "Name", "Act", "IsTown", "AreaLevel"],
  ClientStrings: ["Id", "Text"],
  BaseItemTypes: ["Id", "Name", "ItemClass"],
  ArmourTypes: ["BaseItemType", "Armour", "Evasion", "EnergyShield"],
  Words: ["Wordlist", "Text", "Text2"],
  SkillGems: ["BaseItemType", "IsVaalVariant", "GemType", "GemColour", "MinLevelReq", "Tier", "IsSpiritGem"],
  ItemClasses: ["Id", "Name"],
  Characters: ["Id", "Name"],
  Ascendancy: ["Id", "Name", "Character"],
  NPCs: ["Id", "Name"],
  MonsterVarieties: ["Id", "Name"],
  Quest: ["Id", "Act", "Name"],
  PassiveSkills: ["Id", "Name", "IsNotable", "Stats", "Stat1Value", "Stat2Value", "Stat3Value", "Stat4Value", "Stat5Value", "Stat6Value", "Stat7Value"],
  Stats: ["Id"],
  BlightCraftingItems: ["NameShort"],
  BlightCraftingRecipes: ["Id", "BlightCraftingItems", "BlightCraftingResult"],
  BlightCraftingResults: ["Id", "PassiveSkill", "Mod"],
  Expedition2Runes: ["Id"],
  Expedition2Recipes: ["Runes", "Reward", "RewardCount"],
};

export const KOREAN_CHECKS = {
  poe1: ["화염구", "아이템 종류", "라이온아이 초소"],
  poe2: ["화염구", "아이템 종류", "클리어펠 야영지"],
} as const;
