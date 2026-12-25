import type { Game } from "./config.ts";

/**
 * minimap은 64px 칸의 [행, 열], sprite는 Art/2DArt/UIImages/ 아래 이름, file은 DDS 경로다.
 * file은 그림 전체를 쓰고, crop이 있으면 그 픽셀 [x, y, 너비, 높이]만 쓴다.
 */
type IconSource =
  | { minimap: readonly [row: number, column: number]; sprite?: never; file?: never }
  | { sprite: string; minimap?: never; file?: never }
  | { file: `Art/${string}.dds`; crop?: readonly [x: number, y: number, width: number, height: number]; minimap?: never; sprite?: never };
/**
 * points는 방향 아이콘 원본이 가리키는 각도고, game이 있으면 그 게임 팩에만 넣는다.
 * optional은 게임에서 사라져도 팩을 만드는 장식 그림이다.
 */
export type Icon = IconSource & { points?: number; game?: Game; optional?: boolean };
export type Icons = Readonly<Record<string, Icon>>;

/** 팩의 `icons/` 파일 이름 → 게임 그림. */
export const ICONS: Icons = {
  quest: { minimap: [0, 5] },
  quest_item: { minimap: [0, 6] },
  waypoint: { minimap: [0, 9] },
  portal: { sprite: "InGame/WorldPanelTownPortalIcon" },
  town: { sprite: "InGame/WorldPanelTownPinIcon" },
  area_move: { minimap: [1, 4] },
  // 임시: 실제 오버레이에서 소유자가 다시 정한다.
  kill: { sprite: "InGame/MonsterDanger" },
  trial: { minimap: [1, 5] },
  buy: { sprite: "Common/FourIconBag" },
  crafting: { minimap: [11, 7] },
  // 원본 화살표는 오른쪽을 가리킨다 (위=0, 시계방향).
  direction: { sprite: "Common/FourIconArrowSmall", points: 90 },
  // 창고 시세 단위 그림(상류 img/GUI/currency/): 카오스·엑잘티드·디바인 오브 아이템 그림.
  currency_chaos: { file: "Art/2DItems/Currency/CurrencyRerollRare.dds" },
  currency_exalted: { file: "Art/2DItems/Currency/CurrencyAddModToRare.dds" },
  currency_divine: { file: "Art/2DItems/Currency/CurrencyModValues.dds" },
  // 설정의 만능 키 안내에 놓는 대표 아이템 그림. 이름은 crates/core/src/item_icons.rs와 같다.
  item_oil: { file: "Art/2DItems/Currency/Oils/GoldenOil.dds", game: "poe1", optional: true },
  // 지역마다 다른 문양을 얹기 전의 지도 바탕이다.
  item_map: { file: "Art/2DItems/Maps/Atlas2Maps/New/Base.dds", game: "poe1", optional: true },
  // 젬 그림은 장식, 색 가림판, 젬 순서로 78px 칸 셋이고 오른쪽에 채움 픽셀이 붙는다.
  item_gem: { file: "Art/2DItems/Gems/Fireball.dds", crop: [156, 0, 78, 78], game: "poe1", optional: true },
  item_essence: { file: "Art/2DItems/Currency/Essence/Greed7.dds", game: "poe1", optional: true },
  item_ring_poe1: { file: "Art/2DItems/Rings/TopazRuby.dds", game: "poe1", optional: true },
  item_emotion: { file: "Art/2DItems/Currency/DistilledEmotions/DistilledParanoia.dds", game: "poe2", optional: true },
  item_waystone: { file: "Art/2DItems/Maps/EndgameMaps/EndgameMap15.dds", game: "poe2", optional: true },
  item_uncut_gem: { file: "Art/2DItems/Gems/UncutSkillGem.dds", game: "poe2", optional: true },
  item_ring_poe2: { file: "Art/2DItems/Rings/Basetypes/SapphireRing.dds", game: "poe2", optional: true },
  // 빠른 이동 목적지: 세계 지도 웨이포인트 핀. game이 있으면 그 게임 팩에만 넣는다.
  travel_hideout: { sprite: "InGame/WorldPanelHideoutWaypointPinIcon" },
  travel_guild: { sprite: "InGame/WorldPanelGuildWaypointPinIcon" },
  travel_kingsmarch: { sprite: "InGame/WorldPanelKingsmarchWaypointPinIcon", game: "poe1" },
  // 균열 리그 허브(Monastery of the Keepers)는 지도에서 균열 핀을 쓴다.
  travel_monastery: { sprite: "InGame/WorldPanelBreachWaypointPinIcon", game: "poe1" },
  travel_menagerie: { sprite: "InGame/WorldPanelBestiaryWaypointPinIcon", game: "poe1" },
  travel_heist: { sprite: "InGame/WorldPanelRogueHarbourWaypointPinIcon", game: "poe1" },
  travel_sanctum: { sprite: "InGame/WorldPanelSanctumWaypointPinIcon", game: "poe1" },
  travel_delve: { sprite: "InGame/WorldPanelDelveWaypointPinIcon", game: "poe1" },
  // 룬형성 시세가 보상 줄의 룬을 알아보는 그림. 이름은 게임 표 Expedition2Runes의 Id다.
  // Bait는 Power와 그림이 같고 이름 없는 보상에만 쓰여 뺐다.
  rune_fire: { sprite: "InGame/Expedition/Tome/TomeRuneFire", game: "poe2" },
  rune_cold: { sprite: "InGame/Expedition/Tome/TomeRuneCold", game: "poe2" },
  rune_lightning: { sprite: "InGame/Expedition/Tome/TomeRuneLightning", game: "poe2" },
  rune_tempest: { sprite: "InGame/Expedition/Tome/TomeRuneTempest", game: "poe2" },
  rune_momentum: { sprite: "InGame/Expedition/Tome/TomeRuneMomentum", game: "poe2" },
  rune_bloodletting: { sprite: "InGame/Expedition/Tome/TomeRuneBloodletting", game: "poe2" },
  rune_stone: { sprite: "InGame/Expedition/Tome/TomeRuneStone", game: "poe2" },
  rune_adaptive: { sprite: "InGame/Expedition/Tome/TomeRuneAdaptive", game: "poe2" },
  rune_arcane: { sprite: "InGame/Expedition/Tome/TomeRuneArcane", game: "poe2" },
  rune_toxic: { sprite: "InGame/Expedition/Tome/TomeRuneToxic", game: "poe2" },
  rune_electrocuting: { sprite: "InGame/Expedition/Tome/TomeRuneElectrocuting", game: "poe2" },
  rune_protective: { sprite: "InGame/Expedition/Tome/TomeRuneProtective", game: "poe2" },
  rune_cyclonic: { sprite: "InGame/Expedition/Tome/TomeRuneCyclonic", game: "poe2" },
  rune_vision: { sprite: "InGame/Expedition/Tome/TomeRuneVision", game: "poe2" },
  rune_tidal: { sprite: "InGame/Expedition/Tome/TomeRuneTidal", game: "poe2" },
  rune_rebirth: { sprite: "InGame/Expedition/Tome/TomeRuneRebirth", game: "poe2" },
  rune_prismatic: { sprite: "InGame/Expedition/Tome/TomeRunePrismatic", game: "poe2" },
  rune_gasp: { sprite: "InGame/Expedition/Tome/TomeRuneGasp", game: "poe2" },
  rune_moon: { sprite: "InGame/Expedition/Tome/TomeRuneMoon", game: "poe2" },
  rune_celestial: { sprite: "InGame/Expedition/Tome/TomeRuneCelestial", game: "poe2" },
  rune_opulent: { sprite: "InGame/Expedition/Tome/TomeRuneOpulent", game: "poe2" },
  rune_rage: { sprite: "InGame/Expedition/Tome/TomeRuneEnrage", game: "poe2" },
  rune_wisdom: { sprite: "InGame/Expedition/Tome/TomeRuneWisdom", game: "poe2" },
  rune_sky: { sprite: "InGame/Expedition/Tome/TomeRareRuneSky", game: "poe2" },
  rune_earth: { sprite: "InGame/Expedition/Tome/TomeRareRuneEarth", game: "poe2" },
  rune_life: { sprite: "InGame/Expedition/Tome/TomeRareRuneLife", game: "poe2" },
  rune_bond: { sprite: "InGame/Expedition/Tome/TomeRareRuneBond", game: "poe2" },
  rune_ward: { sprite: "InGame/Expedition/Tome/TomeRareRuneWard", game: "poe2" },
  rune_soul: { sprite: "InGame/Expedition/Tome/TomeRareRuneSoul", game: "poe2" },
  rune_death: { sprite: "InGame/Expedition/Tome/TomeRareRuneDeath", game: "poe2" },
  rune_oath: { sprite: "InGame/Expedition/Tome/TomeRareRuneOath", game: "poe2" },
  rune_time: { sprite: "InGame/Expedition/Tome/TomeRareRuneTime", game: "poe2" },
  rune_power: { sprite: "InGame/Expedition/Tome/TomeRareRunePower", game: "poe2" },
};
