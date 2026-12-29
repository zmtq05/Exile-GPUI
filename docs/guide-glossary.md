# 한국어 게임 용어집

## 범위와 판정

- 조사 기준: 2026-11-17, PoE1 한국어/영어 클라이언트 데이터 `3.29.3.5`를 최우선으로 대조했다. 추가 표는 설치 클라이언트 `3.30.0.2`에서 읽기 전용으로 추출했으며 각 행에 버전을 구분했다. 한국어 웹 자료로 보완하고, 해당 캠페인 비밀방의 한국어 근거를 찾지 못한 경우 영문 플레이 보고·PoE Wiki를 사용했다. 기존 `https://poedb.tw/kr/` 출처는 비교용으로 보존하며 PoE2 자료는 사용하지 않았다.
- 영어 원문(`guide/act-1.toml`~`act-10.toml`)에서 `text`와 `sub`에 직접 적힌 게임 용어를 수집했다. 플레이스홀더로만 등장하는 이름은 수집 대상이 아니며 플레이스홀더를 리터럴로 바꾸지 않았다. 리그 업데이트로 가이드 문장을 고칠 때 이 표의 용어를 쓴다.
- 최초 조사에 기록된 `dc8b829`는 현재 저장소 이력에서 조회되지 않는다. 등장 막을 다시 확인하려면 번역 전 영문 가이드(`bbe5864e`)와 한국어 용어 확정본(`30cad924`)에서 같은 단계 ID의 `text`와 `sub`를 대조한다.
- 중복 등장과 숫자 수량은 합쳤다. 조합법은 단계가 다르면 별도 항목이다. 몬스터명/둥지, 개별 보상/숨겨진 젬 장치처럼 서로 다른 대상을 가리키면 따로 적었다. 이동 방향·지도 형상 같은 일반 설명은 아래 문체 표에만 적었다.
- **총 192개: 클라이언트 확인 187개, 웹 확인 4개, 제안 1개(Boat).** 클라이언트 확인에는 희귀도+장비 종류 등 확인된 요소를 조합한 설명형 항목도 포함하며, 전체가 고정 클릭 표제라는 뜻은 아니다. 작업대 조합법 47개는 전체 영문 표제와 같은 RecipeId의 한국어 표제를 확인했다. 각 행은 가장 우선하는 근거로 한 번만 집계했다.
- `poedb 없음`은 이전 조사에서 대응 표제를 찾지 못했다는 뜻이며, 현재의 확인 여부는 새 **확인 근거** 열을 따른다. 한국어 칸의 **제안**은 공식 클라이언트명 미확정을 뜻한다. 기존 poedb 퀘스트 표현과 클릭 표제가 다른 경우 둘을 비고에서 구분하고 클라이언트의 클릭 표제를 우선했다.
- 기존 표는 `build/raw/3.29.3.5/tables/{English,Korean}/`의 같은 행·키를 대조했다. 추가 표의 해당 패치 및 `3.29.3.4` 미캐시 번들은 공식 CDN이 404여서 설치본 `3.30.0.2`를 사용했다. `RecipeUnlockDisplay`의 47개 RecipeId가 `3.29.3.5 CraftingBenchOptions`에도 있음을 확인했으나 두 버전의 전체 표제가 동일하다고 주장하지 않는다. `RecipeUnlockDisplay`·`Labyrinths`의 행 크기는 스키마와 일치했다. `Chests`는 설치본 325/스키마 321바이트여서 위치가 확인된 앞부분 `Id`·`Name`만 근거로 사용했고, 행 크기가 달라진 설치본 `CraftingBenchOptions`의 뒤쪽 열은 사용하지 않았다.
- 하위 보스방은 `WorldAreas`뿐 아니라 `ClientStrings`의 `ArenaName*` 등으로 확인했다. **The Warden's Quarters → 간수의 숙소**, **The Warden's Chambers → 간수의 방**은 별도 클라이언트 표제다. **Trial of Ascendancy → 전직 시험**, **Trial of Ascendancy Plaque → 전직 시련 기록**도 시험과 기록판을 구분하므로 같은 단어로 합치지 않는다.

## 1. 퀘스트 아이템

| 영어 | 한국어(클라이언트) | poedb 비교 URL | 확인 근거(버전·표·행·한국어 또는 웹) | 비고 |
| --- | --- | --- | --- | --- |
| Alira's Amulet | 알리라의 목걸이 | https://poedb.tw/kr/Aliras_Amulet | 클라이언트 확인 · `3.29.3.5 BaseItemTypes[1538] Metadata/Items/QuestItems/BanditAmulets/IntAmulet.Name` = 알리라의 목걸이 | 등장: 2막. |
| Allflame | 올플레임 | https://poedb.tw/kr/Allflame | 클라이언트 확인 · `3.29.3.5 BaseItemTypes[1535] Metadata/Items/QuestItems/AllFlameLantern1.Name` = 올플레임 | 등장: 1막. |
| Ankh of Eternity | 영원의 앙크 | https://poedb.tw/kr/Ankh_of_Eternity | 클라이언트 확인 · `3.29.3.5 BaseItemTypes[1602] Metadata/Items/QuestItems/Act8/AnkhOfEternity.Name` = 영원의 앙크 | 등장: 8막. |
| Baleful Gem | 사악한 젬 | https://poedb.tw/kr/Baleful_Gem | 클라이언트 확인 · `3.29.3.5 BaseItemTypes[1543] Metadata/Items/QuestItems/PoisonSkillGem.Name` = 사악한 젬 | 등장: 2막. |
| Basilisk Acid | 바실리스크의 독 | https://poedb.tw/kr/Basilisk_Acid | 클라이언트 확인 · `3.29.3.5 BaseItemTypes[1610] Metadata/Items/QuestItems/Act9/Ingredient2.Name` = 바실리스크의 독 | 등장: 9막. |
| Black Venom | 검은 독액 | https://poedb.tw/kr/Black_Venom | 클라이언트 확인 · `3.29.3.5 BaseItemTypes[1588] Metadata/Items/QuestItems/Act7/BlackVenom.Name` = 검은 독액 | 등장: 7막. |
| Bottled Storm | 병에 담긴 태풍 | https://poedb.tw/kr/Bottled_Storm | 클라이언트 확인 · `3.29.3.5 BaseItemTypes[1612] Metadata/Items/QuestItems/Act9/BottledStorm.Name` = 병에 담긴 태풍 | 등장: 9막. |
| Deshret's Banner | 데쉬렛의 깃발 | https://poedb.tw/kr/Deshrets_Banner | 클라이언트 확인 · `3.29.3.5 BaseItemTypes[1561] Metadata/Items/QuestItems/Act4/RedBanner.Name` = 데쉬렛의 깃발 | 등장: 4막. |
| Eye of Conquest | 점령자의 눈 | https://poedb.tw/kr/Eye_of_Conquest | 클라이언트 확인 · `3.29.3.5 BaseItemTypes[1576] Metadata/Items/QuestItems/Act6/KaruiEye.Name` = 점령자의 눈 | 등장: 6막. |
| Eyes of Zeal | 열의의 눈 | https://poedb.tw/kr/Eyes_of_Zeal | 클라이언트 확인 · `3.29.3.5 BaseItemTypes[1569] Metadata/Items/QuestItems/Act5/TemplarCourtKey.Name` = 열의의 눈 | 등장: 5막. |
| Firefly | 반딧불이 | https://poedb.tw/kr/Firefly | 클라이언트 확인 · `3.29.3.5 BaseItemTypes[1589] Metadata/Items/QuestItems/Act7/Firefly1.Name` = 반딧불이 | 등장: 7막. |
| Glyph | 상형 문자 | https://poedb.tw/kr/Breaking_Some_Eggs | 클라이언트 확인 · `3.29.3.5 BaseItemTypes[1531] Metadata/Items/QuestItems/Glyphs/Glyph1.Name` = 전복 상형 문자 | 등장: 1막. Haliotis Glyph=전복 상형 문자; 1532 Ammonite Glyph=암모나이트 상형 문자; 1533 Roseus Glyph=고둥 상형 문자. 총칭이며 단일 고유 표제 아님. |
| Golden Hand | 황금의 손 | https://poedb.tw/kr/Golden_Hand | 클라이언트 확인 · `3.29.3.5 BaseItemTypes[1544] Metadata/Items/QuestItems/GoldenHand.Name` = 황금의 손 | 등장: 2막. |
| Golden Page | 황금 책자 | https://poedb.tw/kr/Golden_Page | 클라이언트 확인 · `3.29.3.5 BaseItemTypes[1554] Metadata/Items/QuestItems/GoldenPages/Page1.Name` = 황금 책자 | 등장: 3막. |
| Infernal Talc | 지옥불 활석 | https://poedb.tw/kr/Infernal_Talc | 클라이언트 확인 · `3.29.3.5 BaseItemTypes[1550] Metadata/Items/QuestItems/InfernalTalc.Name` = 지옥불 활석 | 등장: 3막. |
| Kishara's Star | 키샤라의 별 | https://poedb.tw/kr/Kisharas_Star | 클라이언트 확인 · `3.29.3.5 BaseItemTypes[1585] Metadata/Items/QuestItems/Act7/KisharaStar.Name` = 키샤라의 별 | 등장: 7막. |
| Kitava's Torment | 키타바의 고난 | https://poedb.tw/kr/Kitavas_Torments | 클라이언트 확인 · `3.29.3.5 Quest[69] a5q7.Name` = 키타바의 고난 | 등장: 5막. 영문 원문은 단수지만 퀘스트 Kitava's Torments와 같은 세 유물 총칭. |
| Kraityn's Amulet | 크레이틴의 목걸이 | https://poedb.tw/kr/Kraityns_Amulet | 클라이언트 확인 · `3.29.3.5 BaseItemTypes[1539] Metadata/Items/QuestItems/BanditAmulets/DexAmulet.Name` = 크레이틴의 목걸이 | 등장: 2막. |
| Malachai's Entrails | 말라카이의 창자 | https://poedb.tw/kr/Malachais_Entrails | 클라이언트 확인 · `3.29.3.5 BaseItemTypes[1566] Metadata/Items/QuestItems/Act4/Organ3.Name` = 말라카이의 창자 | 등장: 4막. |
| Malachai's Heart | 말라카이의 심장 | https://poedb.tw/kr/Malachais_Heart | 클라이언트 확인 · `3.29.3.5 BaseItemTypes[1565] Metadata/Items/QuestItems/Act4/Organ2.Name` = 말라카이의 심장 | 등장: 4막. |
| Malachai's Lungs | 말라카이의 허파 | https://poedb.tw/kr/Malachais_Lungs | 클라이언트 확인 · `3.29.3.5 BaseItemTypes[1564] Metadata/Items/QuestItems/Act4/Organ1.Name` = 말라카이의 허파 | 등장: 4막. |
| Maligaro's Map | 말리가로의 지도 | https://poedb.tw/kr/Maligaros_Map | 클라이언트 확인 · `3.29.3.5 BaseItemTypes[1583] Metadata/Items/QuestItems/Act7/MaligaroMap.Name` = 말리가로의 지도 | 등장: 7막. |
| Maligaro's Spike | 말리가로의 가시 | https://poedb.tw/kr/Maligaros_Spike | 클라이언트 확인 · `3.29.3.5 BaseItemTypes[1542] Metadata/Items/QuestItems/PoisonSpear.Name` = 말리가로의 가시 | 등장: 2막. |
| Medicine Chest | 약품 상자 | https://poedb.tw/kr/Medicine_Chest | 클라이언트 확인 · `3.29.3.5 BaseItemTypes[1534] Metadata/Items/QuestItems/MedicineSet1.Name` = 약품 상자 | 등장: 1막. |
| Miasmeter | 타락 감지기 | https://poedb.tw/kr/Miasmeter | 클라이언트 확인 · `3.29.3.5 BaseItemTypes[1568] Metadata/Items/QuestItems/Act5/Miasmeter.Name` = 타락 감지기 | 등장: 5막. |
| Moon Orb | 달의 보주 | https://poedb.tw/kr/Moon_Orb | 클라이언트 확인 · `3.29.3.5 BaseItemTypes[1601] Metadata/Items/QuestItems/Act8/LunarisOrb.Name` = 달의 보주 | 등장: 8막. |
| Oak's Amulet | 오크의 목걸이 | https://poedb.tw/kr/Oaks_Amulet | 클라이언트 확인 · `3.29.3.5 BaseItemTypes[1540] Metadata/Items/QuestItems/BanditAmulets/StrAmulet.Name` = 오크의 목걸이 | 등장: 2막. |
| Obsidian Key | 흑요석 열쇠 | https://poedb.tw/kr/Obsidian_Key | 클라이언트 확인 · `3.29.3.5 BaseItemTypes[1584] Metadata/Items/QuestItems/Act7/ObsidianKey.Name` = 흑요석 열쇠 | 등장: 7막. |
| Platinum Bust | 백금 흉상 | https://poedb.tw/kr/Victarios_Secrets | 클라이언트 확인 · `3.29.3.5 NPCTalk[356].DialogueOption` = 백금 흉상 보상 | 등장: 3막. Platinum Bust Reward=백금 흉상 보상; 개별 흉상 이름은 BaseItemTypes 1551~1553. 총칭. |
| Ribbon Spool | 끈 감개 | https://poedb.tw/kr/Ribbon_Spool | 클라이언트 확인 · `3.29.3.5 BaseItemTypes[1547] Metadata/Items/QuestItems/RibbonSpool.Name` = 끈 감개 | 등장: 3막. |
| Sekhema Feather | 세케마의 깃털 | https://poedb.tw/kr/Sekhema_Feather | 클라이언트 확인 · `3.29.3.5 BaseItemTypes[1607] Metadata/Items/QuestItems/Act9/SekhemaFeather.Name` = 세케마의 깃털 | 등장: 9막. |
| Sewer Keys | 하수도 열쇠 | https://poedb.tw/kr/Sewer_Keys | 클라이언트 확인 · `3.29.3.5 BaseItemTypes[1549] Metadata/Items/QuestItems/SewerKeys.Name` = 하수도 열쇠 | 등장: 3막. |
| Sign of Purity | 정화의 징표 | https://poedb.tw/kr/Sign_of_Purity | 클라이언트 확인 · `3.29.3.5 BaseItemTypes[1570] Metadata/Items/QuestItems/Act5/KitavaKey.Name` = 정화의 징표 | 등장: 5막. |
| Silver Locket | 은갑 목걸이 | https://poedb.tw/kr/Silver_Locket | 클라이언트 확인 · `3.29.3.5 BaseItemTypes[1586] Metadata/Items/QuestItems/Act7/SilverLocket.Name` = 은갑 목걸이 | 등장: 7막. |
| Sun Orb | 태양의 보주 | https://poedb.tw/kr/Sun_Orb | 클라이언트 확인 · `3.29.3.5 BaseItemTypes[1600] Metadata/Items/QuestItems/Act8/SolarisOrb.Name` = 태양의 보주 | 등장: 8막. |
| Thaumetic Emblem | 마석의 상징 | https://poedb.tw/kr/Thaumetic_Emblem | 클라이언트 확인 · `3.29.3.5 BaseItemTypes[1560] Metadata/Items/QuestItems/SpikeSealKey.Name` = 마석의 상징 | 등장: 2막. |
| Thaumetic Sulphite | 마석 아황산염 | https://poedb.tw/kr/Thaumetic_Sulphite | 클라이언트 확인 · `3.29.3.5 BaseItemTypes[1545] Metadata/Items/QuestItems/SulphiteFlask.Name` = 마석 아황산염 | 등장: 3막. |
| The Apex | 정점 | https://poedb.tw/kr/The_Apex | 클라이언트 확인 · `3.29.3.5 BaseItemTypes[1541] Metadata/Items/QuestItems/BanditAmulets/CombinedAmulet.Name` = 정점 | 등장: 2막. |
| The Black Flag | 검은 깃발 | https://poedb.tw/kr/The_Black_Flag | 클라이언트 확인 · `3.29.3.5 BaseItemTypes[1578] Metadata/Items/QuestItems/Act6/BlackFlag.Name` = 검은 깃발 | 등장: 6막. |
| The Eye of Desire | 갈망의 눈 | https://poedb.tw/kr/The_Eye_of_Desire | 클라이언트 확인 · `3.29.3.5 BaseItemTypes[1563] Metadata/Items/QuestItems/Act4/DaressoGem.Name` = 갈망의 눈 | 등장: 4막. |
| The Eye of Fury | 광분의 눈 | https://poedb.tw/kr/The_Eye_of_Fury | 클라이언트 확인 · `3.29.3.5 BaseItemTypes[1562] Metadata/Items/QuestItems/Act4/KaomGem.Name` = 광분의 눈 | 등장: 4막. |
| The Staff of Purity | 정화의 지팡이 | https://poedb.tw/kr/The_Staff_of_Purity | 클라이언트 확인 · `3.29.3.5 BaseItemTypes[1618] Metadata/Items/QuestItems/Act10/AvariusStaff.Name` = 정화의 지팡이 | 등장: 10막. |
| The Storm Blade | 태풍의 칼 | https://poedb.tw/kr/Storm_Blade | 클라이언트 확인 · `3.29.3.5 BaseItemTypes[1608] Metadata/Items/QuestItems/Act9/StormSword.Name` = 태풍의 칼 | 등장: 9막. 아이템 영문 표제 Storm Blade; 가이드의 The는 정관사. |
| Tolman's Bracelet | 톨먼의 팔찌 | https://poedb.tw/kr/Tolmans_Bracelet | 클라이언트 확인 · `3.29.3.5 BaseItemTypes[1546] Metadata/Items/QuestItems/TolmanBracelet.Name` = 톨먼의 팔찌 | 등장: 3막. |
| Tower Key | 탑 열쇠 | https://poedb.tw/kr/Tower_Key | 클라이언트 확인 · `3.29.3.5 BaseItemTypes[1548] Metadata/Items/QuestItems/TowerKey.Name` = 탑 열쇠 | 등장: 3막. |
| Trarthan Powder | 트라탄 화약 | https://poedb.tw/kr/Trarthan_Powder | 클라이언트 확인 · `3.29.3.5 BaseItemTypes[1609] Metadata/Items/QuestItems/Act9/Ingredient1.Name` = 트라탄 화약 | 등장: 9막. |

## 2. 장비·화폐·젬

| 영어 | 한국어(클라이언트) | poedb 비교 URL | 확인 근거(버전·표·행·한국어 또는 웹) | 비고 |
| --- | --- | --- | --- | --- |
| currency | 화폐 | https://poedb.tw/kr/Currency | 클라이언트 확인 · `3.29.3.5 ClientStrings[2002] ItemNoteEditorOptionCurrency.Text` = 화폐 | 등장: 3막. |
| Facetor's Lens | 무아지경의 렌즈 | https://poedb.tw/kr/Facetors_Lens | 클라이언트 확인 · `3.29.3.5 BaseItemTypes[329] Metadata/Items/Currency/CurrencyAddGemExperience.Name` = 무아지경의 렌즈 | 등장: 10막. |
| Movement Speed Boots | 이동 속도 장화 | https://poedb.tw/kr/Quicksilver_Flask | 웹 확인 · https://g-money.tistory.com/31 | 등장: 1막. 빠른 레벨업: 이동속도 높은 장화 위주로 착용. 장화의 속성 설명이며 고정 아이템명 아님. |
| Normal Boots | 일반 장화 | https://poedb.tw/kr/Quicksilver_Flask | 클라이언트 확인 · `3.29.3.5 ClientStrings[2058] ItemDisplayStringNormal.Text` = 일반 | 등장: 1막. ItemDisplayStringNormal=일반; ItemClasses[23] Boots=장화. 희귀도와 종류를 합친 설명이며 고정 아이템명 아님. |
| Orb of Augmentation | 확장의 오브 | https://poedb.tw/kr/Orb_of_Augmentation | 클라이언트 확인 · `3.29.3.5 BaseItemTypes[16] Metadata/Items/Currency/CurrencyAddModToMagic.Name` = 확장의 오브 | 등장: 1막. |
| Quicksilver Flask | 수은 플라스크 | https://poedb.tw/kr/Quicksilver_Flask | 클라이언트 확인 · `3.29.3.5 BaseItemTypes[1429] Metadata/Items/Flasks/FlaskUtility6.Name` = 수은 플라스크 | 등장: 1막. |
| skill gems | 스킬 젬 | https://poedb.tw/kr/Skill_Gems | 클라이언트 확인 · `3.29.3.5 ItemClasses[18] Active Skill Gem.Name` = 스킬 젬 | 등장: 3막. |
| Tattoo | 문신 | https://poedb.tw/kr/Tattoo | 클라이언트 확인 · `3.29.3.5 ClientStrings[6950] ItemErrorTooManyTattoos.Text` = 패시브 스킬 트리에 적용할 수 있는 문신은 최대 50개입니다. | 등장: 6막. 문장 안 Tattoos=문신; BaseItemTypes[4841] Tattoo of the Ngamahu Firewalker=나마후 화염보행자의 문신. |

## 3. 금고·오브젝트

| 영어 | 한국어(클라이언트) | poedb 비교 URL | 확인 근거(버전·표·행·한국어 또는 웹) | 비고 |
| --- | --- | --- | --- | --- |
| Altar | 제단 | poedb 없음 | 클라이언트 확인 · `3.29.3.5 ClientStrings[949] ObjectDisplayTextAltar.Text` = 제단 | 등장: 2,10막. |
| Beacon | 등대 | https://poedb.tw/kr/The_Brine_King | 클라이언트 확인 · `3.29.3.5 ClientStrings[2717] ObjectDisplayTextBeacon.Text` = 등대 | 등장: 6막. The Beacon. |
| Boat | 배 **(제안)** | poedb 없음 | 미확정 · ClientStrings(3.29.3.5), Chests·MiscObjects(3.30.0.2)에서 직접 대응 클릭 표제 없음 | 등장: 1막. 일반 명사 배를 제안으로 유지한다. 실제 복귀용 배의 존재·행동은 https://www.poewiki.net/wiki/Guide:Campaign_landmarks 의 1막 물에 잠긴 심연 항목으로 확인했으나 공식 한국어 표제는 확정하지 못했다. |
| Chemist's Strongbox | 약제사의 금고 | https://poedb.tw/kr/Chemists_Strongbox | 클라이언트 확인 · `3.30.0.2 Chests[277] Metadata/Chests/StrongBoxes/Chemist.Name` = 약제사의 금고 | 등장: 1막. Id·Name 앞부분만 읽었다. 현 설치본 행 325바이트/고정 스키마 321바이트로 뒤쪽 열은 근거로 사용하지 않는다. |
| Deshret's Seal | 데쉬렛의 봉인 | https://poedb.tw/kr/Breaking_the_Seal | 클라이언트 확인 · `3.29.3.5 ClientStrings[966] ObjectDisplayTextMineEntranceSeal.Text` = 데쉬렛의 봉인 | 등장: 4막. |
| Loose Candle | 헐거워진 촛대 | poedb 없음 | 클라이언트 확인 · `3.29.3.5 ClientStrings[971] ObjectDisplayTextLooseCandle.Text` = 헐거워진 촛대 | 등장: 3막. |
| Map Device | 지도 장치 | https://poedb.tw/kr/Essence_of_the_Artist | 클라이언트 확인 · `3.29.3.5 ClientStrings[954] ObjectDisplayTextMapDevice.Text` = 지도 장치 | 등장: 7막. |
| map icon | 지도 아이콘 | https://poedb.tw/kr/Navigation | 클라이언트 확인 · `3.29.3.5 ClientStrings[3364] TutorialPanelNavigationCaption1.Text` = 세계 지도에서 퀘스트 아이콘을 선택하면 해당 퀘스트까지 경로가 표시됩니다. | 등장: 1막. 세계 지도/퀘스트 아이콘의 설명형 조합; 별도 클릭 표제 아님. |
| Oriath Portal | 오리아스 포탈 | https://poedb.tw/kr/Return_to_Oriath | 클라이언트 확인 · `3.29.3.5 ClientStrings[2530] ObjectDisplayTextOriathPortal.Text` = 오리아스 포탈 | 등장: 4막. 기존 조사 번역 오리아스로 이어지는 포탈 → 오리아스 포탈. poedb 퀘스트의 오리아스로 이어지는 포탈은 설명 문구이며 클릭 표제는 오리아스 포탈이다. |
| Pillar Push | 연료 카트 밀기 | https://poedb.tw/kr/The_Brine_King | 웹 확인 · https://reims.tistory.com/126 | 등장: 6막. 6장 등대: 연료 주변에 머무르면서 따라가기. 행동 설명으로 유지하며 정식 오브젝트 표제라고 단정하지 않음. |
| Rhoa nests | 로아 둥지 | https://poedb.tw/kr/Breaking_Some_Eggs | 클라이언트 확인 · `3.29.3.5 ClientStrings[2333] MapRhoaNestNameString.Text` = 로아 둥지 | 등장: 1막. Rhoa Nest. |
| Sarcophagus | 석관 | https://poedb.tw/kr/Sarcophagus | 클라이언트 확인 · `3.29.3.5 ClientStrings[948] ObjectDisplayTextChestSarcophagus.Text` = 석관 | 등장: 7막. |
| Secret Passage | 비밀 통로 | poedb 없음 | 클라이언트 확인 · `3.29.3.5 ClientStrings[1986] SecretPassage.Text` = 비밀 통로 | 등장: 7막. |
| Statue of the Sisters | 자매의 조각상 | https://poedb.tw/kr/Statue_of_the_Sisters | 클라이언트 확인 · `3.29.3.5 ClientStrings[2843] ObjectDisplayTextSolarisLunaris.Text` = 자매의 조각상 | 등장: 8막. |
| switch | 스위치 | https://poedb.tw/kr/Labyrinth | 클라이언트 확인 · `3.29.3.5 ClientStrings[1782] ObjectDisplayTextSwitch.Text` = 스위치 | 등장: 1,7,9,10막. |
| Thaumetic Seal | 마석의 봉인 | https://poedb.tw/kr/The_Way_Forward | 클라이언트 확인 · `3.29.3.5 ClientStrings[976] ObjectDisplayTextThaumeticSeal.Text` = 마석의 봉인 | 등장: 2막. |
| The Resonator | 공명기 | https://poedb.tw/kr/Return_to_Oriath | 클라이언트 확인 · `3.29.3.5 ClientStrings[2529] ObjectDisplayTextResonator.Text` = 공명기 | 등장: 4막. |
| Tree Roots | 나무 뿌리 | https://poedb.tw/kr/The_Root_of_the_Problem | 클라이언트 확인 · `3.29.3.5 ClientStrings[970] ObjectDisplayTextPoisonTree.Text` = 나무 뿌리 | 등장: 2막. 기존 조사 번역 고대의 나무 → 나무 뿌리. poedb 퀘스트의 고대의 나무는 설명 문맥이며 클릭 표제는 나무 뿌리다. |
| Undying Blockage | 산 송장 장애물 | https://poedb.tw/kr/Fiery_Dust | 클라이언트 확인 · `3.29.3.5 ClientStrings[973] ObjectDisplayTextBlockage.Text` = 산 송장 장애물 | 등장: 3막. |

## 4. NPC·몬스터·종족

| 영어 | 한국어(클라이언트) | poedb 비교 URL | 확인 근거(버전·표·행·한국어 또는 웹) | 비고 |
| --- | --- | --- | --- | --- |
| Abberath, the Cloven One | 발굽 달린 아버라스 | https://poedb.tw/kr/Act_6 | 클라이언트 확인 · `3.29.3.5 MonsterVarieties[6008] Metadata/Monsters/Abberath/Abberath.Name` = 발굽 달린 아버라스 | 등장: 6막. |
| Bannon | 배넌 | https://poedb.tw/kr/Act_5 | 클라이언트 확인 · `3.29.3.5 NPCs[185] Metadata/NPC/Act5/BannonTown.Name` = 배넌 | 등장: 10막. |
| Clarissa | 클라리사 | https://poedb.tw/kr/Act_3 | 클라이언트 확인 · `3.29.3.5 NPCs[24] Metadata/NPC/Act3/ClarissaTown.Name` = 클라리사 | 등장: 3,8막. |
| Corrupted Unique | 타락한 고유 아이템 | poedb 없음 | 웹 확인 · https://www.poewiki.net/wiki/Guide:Campaign_landmarks | 등장: 7막. 7막 부패의 사원 1층: 타락 희귀 무기·갑옷 및 타락 고유 무기 보관함. https://www.reddit.com/r/pathofexile/comments/1rmzpaw/spoilers_328_new_campaign_secrets/ 와 일치. 몬스터가 아닌 아이템; 방향은 영어 원문 유지. 기존 조사 번역 타락한 고유 몬스터 → 타락한 고유 아이템. |
| Deshret | 데쉬렛 | https://poedb.tw/kr/Breaking_the_Seal | 클라이언트 확인 · `3.29.3.5 NPCTalk[544].DialogueOption` = 데쉬렛 | 등장: 4막. |
| Gemling Legionnaires | 마석 군단병 | https://poedb.tw/kr/Gemling_Legionnaire | 클라이언트 확인 · `3.29.3.5 MonsterVarieties[4646] Metadata/Monsters/GemlingLegionnaire/GemlingLegionnaireFireball.Name` = 마석 군단병 | 등장: 8막. Gemling Legionnaire=마석 군단병; 복수형도 동일. |
| Innocence | 이노센스 | https://poedb.tw/kr/Act_5 | 클라이언트 확인 · `3.29.3.5 MonsterVarieties[5769] Metadata/Monsters/KitavaBoss/InnocenceSin/Innocence.Name` = 이노센스 | 등장: 10막. 5막과 10막의 장소명 Sanctum of Innocence는 순결의 지성소로 따로 집계했다. |
| Karui | 카루이 | https://poedb.tw/kr/Kitavas_Torments | 클라이언트 확인 · `3.29.3.5 ClientStrings[989] ObjectDisplayTextHakuSpirit.Text` = 카루이 혼백 | 등장: 5막. Karui Spirit=카루이 혼백에서 종족 부분. 개별 몬스터명으로 치환하지 않음. |
| Lady Dialla | 디알라 부인 | https://poedb.tw/kr/Act_3 | 클라이언트 확인 · `3.29.3.5 NPCs[20] Metadata/NPC/Act3/Dialla.Name` = 디알라 부인 | 등장: 3,4막. |
| Lilly Roth | 릴리 로스 | https://poedb.tw/kr/Act_5 | 클라이언트 확인 · `3.29.3.5 NPCs[189] Metadata/NPC/Act5/Lilly.Name` = 릴리 로스 | 등장: 5,10막. |
| Malachai, The Nightmare | 악몽 같은 자 말라카이 | https://poedb.tw/kr/Act_4 | 클라이언트 확인 · `3.29.3.5 MonsterVarieties[4407] Metadata/Monsters/Malachai/MalachaiBoss.Name` = 악몽 같은 자 말라카이 | 등장: 4막. |
| Piety | 파이어티 | https://poedb.tw/kr/Act_3 | 클라이언트 확인 · `3.29.3.5 MonsterVarieties[1421] Metadata/Monsters/Axis/PietyBoss.Name` = 파이어티 | 등장: 4막. |
| Plaguewing | 역병날개 | https://poedb.tw/kr/Act_10 | 클라이언트 확인 · `3.29.3.5 MonsterVarieties[5521] Metadata/Monster/KitavaDemon/KitavaDemonPlaguewing.Name` = 역병날개 | 등장: 10막. |
| Rhoa | 로아 | https://poedb.tw/kr/Breaking_Some_Eggs | 클라이언트 확인 · `3.29.3.5 ClientStrings[3798] MenagerieRhoa.Text` = 로아 | 등장: 1막. Rhoas. |
| Shakari, Queen of the Sands | 모래의 여왕 샤카리 | https://poedb.tw/kr/Act_9 | 클라이언트 확인 · `3.29.3.5 MonsterVarieties[6275] Metadata/Monsters/Shakari/Shakari.Name` = 모래의 여왕 샤카리 | 등장: 9막. |
| Sin | 씬 | https://poedb.tw/kr/Act_5 | 클라이언트 확인 · `3.29.3.5 MonsterVarieties[5768] Metadata/Monsters/KitavaBoss/InnocenceSin/Sin.Name` = 씬 | 등장: 9,10막. |
| Vaal Oversoul | 바알 신령 | https://poedb.tw/kr/Act_2 | 클라이언트 확인 · `3.29.3.5 MonsterVarieties[158] Metadata/Monsters/IncaShadowBoss/BossIncaShadow.Name` = 바알 신령 | 등장: 2막. |
| Weylam Roth | 웨일럼 로스 | https://poedb.tw/kr/Act_6 | 클라이언트 확인 · `3.29.3.5 NPCs[193] Metadata/NPC/Act6/WeylamBeacon.Name` = 웨일럼 로스 | 등장: 6막. |

## 5. 지역·보스전·지명

| 영어 | 한국어(클라이언트) | poedb 비교 URL | 확인 근거(버전·표·행·한국어 또는 웹) | 비고 |
| --- | --- | --- | --- | --- |
| Altar of Hunger | 허기의 제단 | poedb 없음 | 클라이언트 확인 · `3.29.3.5 ClientStrings[3602] ArenaNameKitava2.Text` = 허기의 제단 | 등장: 10막. 기존 조사 번역 굶주림의 제단 → 허기의 제단. |
| Arakaali's Web | 아라칼리의 거미줄 | poedb 없음 | 클라이언트 확인 · `3.29.3.5 ClientStrings[2839] ArenaNameArakaali.Text` = 아라칼리의 거미줄 | 등장: 7막. |
| Caldera of the King | 왕의 칼데라 | poedb 없음 | 클라이언트 확인 · `3.29.3.5 ClientStrings[1716] KaomArenaName.Text` = 왕의 칼데라 | 등장: 4막. |
| Cathedral Apex | 대성당 꼭대기 | poedb 없음 | 클라이언트 확인 · `3.29.3.5 ClientStrings[2829] ArenaNameKitava.Text` = 대성당 꼭대기 | 등장: 5,10막. 기존 조사 번역 대성당 정상 → 대성당 꼭대기. |
| Den of Despair | 절망의 굴 | poedb 없음 | 클라이언트 확인 · `3.29.3.5 ClientStrings[2827] ArenaNameGruthkul.Text` = 절망의 굴 | 등장: 7막. |
| Doedre's Despair | 도이드리의 절망 | poedb 없음 | 클라이언트 확인 · `3.29.3.5 ClientStrings[3568] UnholySubBossDomainDoedre.Text` = 도이드리의 절망 | 등장: 9막. |
| Eternal Laboratory | 영원한 실험실 | https://poedb.tw/kr/The_Eternal_Laboratory | 클라이언트 확인 · `3.29.3.5 ClientStrings[94] EternalLaboratoryName.Text` = 영원한 실험실 | 등장: 3막. |
| Maligaro's Misery | 말리가로의 비참 | poedb 없음 | 클라이언트 확인 · `3.29.3.5 ClientStrings[3569] UnholySubBossDomainMaligaro.Text` = 말리가로의 비참 | 등장: 9막. 기존 조사 번역 말리가로의 비탄 → 말리가로의 비참. |
| Maligaro's Workshop | 말리가로의 작업장 | poedb 없음 | 클라이언트 확인 · `3.29.3.5 ClientStrings[2837] ArenaNameMaligaro.Text` = 말리가로의 작업장 | 등장: 7막. |
| Merveil's Lair | 머베일의 소굴 | https://poedb.tw/kr/The_Sirens_Cadence | 클라이언트 확인 · `3.29.3.5 ClientStrings[50] MerveilArenaName.Text` = 머베일의 소굴 | 등장: 1막. |
| Oriath | 오리아스 | https://poedb.tw/kr/Return_to_Oriath | 클라이언트 확인 · `3.29.3.5 ClientStrings[2922] EpilogueActName.Text` = 오리아스 | 등장: 4,10막. |
| Prison Rooftop | 수용소 지붕 | poedb 없음 | 클라이언트 확인 · `3.29.3.5 ClientStrings[2831] ArenaNameShavronne.Text` = 수용소 지붕 | 등장: 6막. 기존 조사 번역 수용소 옥상 → 수용소 지붕. |
| Pyramid Apex | 피라미드 최상층 | poedb 없음 | 클라이언트 확인 · `3.29.3.5 ClientStrings[53] OversoulArenaName.Text` = 피라미드 최상층 | 등장: 2막. 기존 조사 번역 피라미드 정상 → 피라미드 최상층. |
| Refinery Tunnels | 제련소 터널 | https://poedb.tw/kr/Refinery_Tunnels | 클라이언트 확인 · `3.29.3.5 WorldAreas[146] 2_9_SubareaRefinery.Name` = 제련소 터널 | 등장: 9막. |
| Resurrection Site | 부활 장소 | poedb 없음 | 클라이언트 확인 · `3.29.3.5 ClientStrings[3605] ArenaNameTolmanAnkh.Text` = 부활 장소 | 등장: 8막. 기존 조사 번역 부활 의식터 → 부활 장소. |
| Sanctum of Innocence | 순결의 지성소 | poedb 없음 | 클라이언트 확인 · `3.29.3.5 ClientStrings[2828] ArenaNameAvarius.Text` = 순결의 지성소 | 등장: 5,10막. 기존 조사 번역 이노센스의 지성소 → 순결의 지성소. |
| Sewer Outlet | 하수도 배출구 | poedb 없음 | 클라이언트 확인 · `3.29.3.5 ClientStrings[2703] MapStairAlternativeSewerOutlet.Text` = 하수도 배출구 | 등장: 8막. 기존 조사 번역 하수도 출구 → 하수도 배출구. |
| Shavronne's Sorrow | 샤브론의 슬픔 | poedb 없음 | 클라이언트 확인 · `3.29.3.5 ClientStrings[3570] UnholySubBossDomainShavronne.Text` = 샤브론의 슬픔 | 등장: 9막. |
| Shrine of the Winds | 바람의 성소 | poedb 없음 | 클라이언트 확인 · `3.29.3.5 ClientStrings[3606] ArenaNameGarukhan.Text` = 바람의 성소 | 등장: 9막. |
| The Black Core | 어둠의 중심부 | poedb 없음 | 클라이언트 확인 · `3.29.3.5 ClientStrings[1723] MalachaiArenaName1.Text` = 어둠의 중심부 | 등장: 4,9막. 기존 조사 번역 검은 핵 → 어둠의 중심부. |
| The Black Heart | 검은 심장 | poedb 없음 | 클라이언트 확인 · `3.29.3.5 ClientStrings[1724] MalachaiArenaName2.Text` = 검은 심장 | 등장: 9막. |
| The Bowels of the Beast | 짐승의 내장 | poedb 없음 | 클라이언트 확인 · `3.29.3.5 ClientStrings[1722] PietyBellyArenaName.Text` = 짐승의 내장 | 등장: 4막. |
| The Brine King's Throne | 염수왕의 옥좌 | poedb 없음 | 클라이언트 확인 · `3.29.3.5 ClientStrings[2836] ArenaNameBrineKing.Text` = 염수왕의 옥좌 | 등장: 6막. 영어 원문의 Bring은 Brine 오기; 클라이언트 The Brine King's Throne=염수왕의 옥좌. 기존 조사 번역 염수왕의 왕좌 → 염수왕의 옥좌. |
| The Cauldron | 가마솥 | poedb 없음 | 클라이언트 확인 · `3.29.3.5 ClientStrings[2841] ArenaNameDoedre.Text` = 가마솥 | 등장: 8막. |
| The Forest Encampment | 숲 야영지 | https://poedb.tw/kr/The_Forest_Encampment | 클라이언트 확인 · `3.29.3.5 WorldAreas[21] 1_2_town.Name` = 숲 야영지 | 등장: 7막. 1_2_town; 7막 리터럴도 같은 지역명 표기. |
| The Pools of Terror | 공포의 웅덩이 | poedb 없음 | 클라이언트 확인 · `3.29.3.5 ClientStrings[2840] ArenaNameYugul.Text` = 공포의 웅덩이 | 등장: 8막. |
| The Ring of Blades | 칼날의 경기장 | poedb 없음 | 클라이언트 확인 · `3.29.3.5 ClientStrings[1717] DaressoArenaName.Text` = 칼날의 경기장 | 등장: 4막. 기존 조사 번역 칼날의 원형 투기장 → 칼날의 경기장. |
| The Sand Pit | 모래 구덩이 | poedb 없음 | 클라이언트 확인 · `3.29.3.5 ClientStrings[3614] ArenaNameShakari.Text` = 모래 구덩이 | 등장: 9막. |
| The Sky Shrine | 하늘의 성소 | poedb 없음 | 클라이언트 확인 · `3.29.3.5 ClientStrings[2842] ArenaNameSolarisLunaris.Text` = 하늘의 성소 | 등장: 8막. |
| The Spawning Ground | 유충 부화장 | poedb 없음 | 클라이언트 확인 · `3.29.3.5 ClientStrings[2835] ArenaNameRyslatha.Text` = 유충 부화장 | 등장: 6막. 기존 조사 번역 산란장 → 유충 부화장. |
| The Warden's Chambers | 간수의 방 | poedb 없음 | 클라이언트 확인 · `3.29.3.5 ClientStrings[51] BrutusArenaName.Text` = 간수의 방 | 등장: 6막. |
| The Warden's Quarters | 간수의 숙소 | poedb 없음 | 클라이언트 확인 · `3.29.3.5 ClientStrings[52] BrutusAreaName.Text` = 간수의 숙소 | 등장: 1막. 1막 간수의 숙소와 The Warden's Chambers(간수의 방)는 별도 클라이언트 표제다. |
| The Weaver's Nest | 거미의 둥지 | poedb 없음 | 클라이언트 확인 · `3.29.3.5 ClientStrings[54] WeaverArenaName.Text` = 거미의 둥지 | 등장: 2막. |
| Tower Rooftop | 탑 지붕 | poedb 없음 | 클라이언트 확인 · `3.29.3.5 ClientStrings[2826] ArenaNameDominus.Text` = 탑 지붕 | 등장: 3막. 기존 조사 번역 탑 옥상 → 탑 지붕. |
| Tukohama's Keep | 투코하마의 성채 | poedb 없음 | 클라이언트 확인 · `3.29.3.5 ClientStrings[2830] ArenaNameTukohama.Text` = 투코하마의 성채 | 등장: 6막. 기존 조사 번역 투코하마의 요새 → 투코하마의 성채. |
| Valley of the Fire Drinker | 화염 흡수자의 계곡 | poedb 없음 | 클라이언트 확인 · `3.29.3.5 ClientStrings[2832] ArenaNameAbberath1.Text` = 화염 흡수자의 계곡 | 등장: 6막. 기존 조사 번역 화염을 마시는 자의 계곡 → 화염 흡수자의 계곡. |
| Wraeclast | 레이클라스트 | https://poedb.tw/kr/Navigation | 클라이언트 확인 · `3.29.3.5 NPCTalk[522].DialogueOption` = 레이클라스트 | 등장: 5막. |

## 6. UI·전직·미궁

| 영어 | 한국어(클라이언트) | poedb 비교 URL | 확인 근거(버전·표·행·한국어 또는 웹) | 비고 |
| --- | --- | --- | --- | --- |
| /passives | /passives | poedb 없음 | 웹 확인 · https://swallow91.tistory.com/537 | 등장: 10막. 명령어 및 단축키: /passives : /패시브, 패시브 포인트 확인. 명령 자체는 번역하지 않음. |
| Ascend (cruel) | 전직(잔혹한 미궁) | https://poedb.tw/kr/The_Lords_Labyrinth | 클라이언트 확인 · `3.30.0.2 Labyrinths[1] Tier=2.Name` = 잔혹한 미궁 | 등장: 7막. 난이도 명칭은 해당 Tier의 Name; 전직은 가이드 행동 설명(ClientStrings AscendancyClassSelectorWindowDescription). |
| Ascend (merciless) | 전직(무자비한 미궁) | https://poedb.tw/kr/The_Lords_Labyrinth | 클라이언트 확인 · `3.30.0.2 Labyrinths[2] Tier=3.Name` = 무자비한 미궁 | 등장: 10막. 난이도 명칭은 해당 Tier의 Name; 전직은 가이드 행동 설명(ClientStrings AscendancyClassSelectorWindowDescription). |
| Ascend (normal) | 전직(미궁) | https://poedb.tw/kr/The_Lords_Labyrinth | 클라이언트 확인 · `3.30.0.2 Labyrinths[0] Tier=1.Name` = 미궁 | 등장: 4막. 난이도 명칭은 해당 Tier의 Name; 전직은 가이드 행동 설명(ClientStrings AscendancyClassSelectorWindowDescription). 1차의 공식 미궁 표제에는 일반이 붙지 않는다. 기존 조사 번역 전직(일반 미궁) → 전직(미궁). |
| Crafting | 조합법 | https://poedb.tw/kr/Legion_challenges | 클라이언트 확인 · `3.29.3.5 ClientStrings[4320] IncursionRecipeUnlockTitle.Text` = 조합법 | 등장: 2,3,4,5,6,7,8,9,10막. 가이드의 Crafting은 해금하는 조합법을 뜻한다. Crafting Bench는 작업대, Crafting Bench Recipe는 작업대 조합법으로 구분한다. 기존 조사 번역 제작법 → 조합법. |
| Hidden Gem: Facetor's Lens | 숨겨진 젬: 무아지경의 렌즈 | poedb 없음 | 클라이언트 확인 · `3.30.0.2 Chests[2215] Metadata/Chests/Trial/TrialHiddenChest03.Name` = 숨겨진 젬 | 등장: 10막. 클릭 표제는 세 행 모두 숨겨진 젬이며 콜론 뒤는 가이드의 보상 설명(BaseItemTypes[329] CurrencyAddGemExperience.Name=무아지경의 렌즈, 3.29.3.5). 보상·위치는 https://www.poewiki.net/wiki/Guide:Campaign_landmarks 참조. Chests의 Id·Name 앞부분만 사용. 보상별 ChestId 대응은 검증하지 않았으며 콜론 전체를 공식 클릭 표제라고 주장하지 않는다. |
| Hidden Gem: Quality | 숨겨진 젬: 퀄리티 | poedb 없음 | 클라이언트 확인 · `3.30.0.2 Chests[2213] Metadata/Chests/Trial/TrialHiddenChest01.Name` = 숨겨진 젬 | 등장: 7막. 클릭 표제는 세 행 모두 숨겨진 젬이며 콜론 뒤는 가이드의 보상 설명(ClientStrings[185] Quality=퀄리티, 3.29.3.5). 보상·위치는 https://www.poewiki.net/wiki/Guide:Campaign_landmarks 참조. Chests의 Id·Name 앞부분만 사용. 보상별 ChestId 대응은 검증하지 않았으며 콜론 전체를 공식 클릭 표제라고 주장하지 않는다. |
| Hidden Gem: Transfigured | 숨겨진 젬: 변성 | poedb 없음 | 클라이언트 확인 · `3.30.0.2 Chests[2214] Metadata/Chests/Trial/TrialHiddenChest02.Name` = 숨겨진 젬 | 등장: 9막. 클릭 표제는 세 행 모두 숨겨진 젬이며 콜론 뒤는 가이드의 보상 설명(ClientStrings[7258] ItemPopupAlternateGemItem=변성, 3.29.3.5). 보상·위치는 https://www.poewiki.net/wiki/Guide:Campaign_landmarks 참조. Chests의 Id·Name 앞부분만 사용. 보상별 ChestId 대응은 검증하지 않았으며 콜론 전체를 공식 클릭 표제라고 주장하지 않는다. |
| inventory | 소지품창 | https://poedb.tw/kr/Quest_Items | 클라이언트 확인 · `3.29.3.5 ClientStrings[77] ActionOpenInventoryPanel.Text` = 소지품창 | 등장: 3막. |
| Logout | 로그아웃 | poedb 없음 | 클라이언트 확인 · `3.29.3.5 ClientStrings[681] CharacterSelectionLogoutButtonText.Text` = 로그아웃 | 등장: 1,2,3,4,5,6,7,8,9,10막. 영문 UI Log Out=로그아웃; 가이드 Logout은 동작 별칭. |
| Pantheons | 판테온 | https://poedb.tw/kr/Pantheon | 클라이언트 확인 · `3.29.3.5 ClientStrings[2874] PatheonTabName.Text` = 판테온 | 등장: 6막. 영문 UI The Pantheon=판테온; 복수형도 동일. |
| passives | 패시브 스킬 포인트 | https://poedb.tw/kr/Victarios_Secrets | 클라이언트 확인 · `3.29.3.5 ClientStrings[7] PassiveInfoQuestTotal.Text` = 퀘스트를 완료하여 획득한 패시브 스킬 포인트: {0}포인트 | 등장: 10막. Passive Skill Points from quests=퀘스트를 완료하여 획득한 패시브 스킬 포인트. |
| Portal | 포탈 | https://poedb.tw/kr/Portal | 클라이언트 확인 · `3.29.3.5 BaseItemTypes[1691] Metadata/Items/Gems/SkillGemPortal.Name` = 포탈 | 등장: 2,4,6,7,8,9,10막. |
| Rank | 단계 | https://poedb.tw/kr/Legion_challenges | 클라이언트 확인 · `3.29.3.5 ClientStrings[4539] ModDescriptionLineRank.Text` =  (단계: {0}) | 등장: 2,3,4,5,6,7,8,9,10막. ModDescriptionLineRank=(단계: {0}); 제작 속성 단계 문맥. LadderColumnRank=순위는 순위표 문맥이라 제외. |
| Trial of Ascendancy | 전직 시험 | https://poedb.tw/kr/The_Lords_Labyrinth | 클라이언트 확인 · `3.29.3.5 ClientStrings[1767] ObjectDisplayTextLabyrinthTrialDoor.Text` = 전직 시험 | 등장: 1,2,3,6,7,8,9,10막. |
| Trial of Ascendancy Plaque | 전직 시련 기록 | https://poedb.tw/kr/The_Lords_Labyrinth | 클라이언트 확인 · `3.29.3.5 ClientStrings[995] ObjectDisplayTextTrialOfAscendancyPlaque.Text` = 전직 시련 기록 | 등장: 7,9막. 기존 조사 번역 시련의 기록 → 전직 시련 기록. 시험 자체(전직 시험)와 완료 기록판(전직 시련 기록)을 구분해 7·9막에 같은 표제를 적용한다. |
| Waypoint | 거점 | https://poedb.tw/kr/Navigation | 클라이언트 확인 · `3.29.3.5 ClientStrings[962] ObjectDisplayTextWaypoint.Text` = 거점 | 등장: 1,2,3,4,5,6,7,8,9,10막. |

## 7. 작업대 조합법

| 영어 | 한국어(클라이언트) | poedb 비교 URL | 확인 근거(버전·표·행·한국어 또는 웹) | 비고 |
| --- | --- | --- | --- | --- |
| Accuracy - Rank 1 | 정확도 - 1단계 | https://poedb.tw/kr/Legion_challenges | 클라이언트 확인 · `3.30.0.2 RecipeUnlockDisplay[14] RecipeId=183.Description` = 정확도 - 1단계 | 등장: 5막. 영문 전체 Description 정확 일치; 같은 RecipeId의 한국어 Description. 이 RecipeId는 3.29.3.5 CraftingBenchOptions에도 존재한다. |
| Accuracy - Rank 2 | 정확도 - 2단계 | https://poedb.tw/kr/Crafting_Bench | 클라이언트 확인 · `3.30.0.2 RecipeUnlockDisplay[22] RecipeId=185.Description` = 정확도 - 2단계 | 등장: 10막. 영문 전체 Description 정확 일치; 같은 RecipeId의 한국어 Description. 이 RecipeId는 3.29.3.5 CraftingBenchOptions에도 존재한다. |
| Ailment, Stun and Curse Mitigation - Rank 1 | 상태 이상, 기절 및 저주 완화 - 1단계 | https://poedb.tw/kr/Crafting_Bench | 클라이언트 확인 · `3.30.0.2 RecipeUnlockDisplay[68] RecipeId=194.Description` = 상태 이상, 기절 및 저주 완화 - 1단계 | 등장: 4막. 영문 전체 Description 정확 일치; 같은 RecipeId의 한국어 Description. 이 RecipeId는 3.29.3.5 CraftingBenchOptions에도 존재한다. |
| All Attributes - Rank 1 | 전체 능력치 - 1단계 | https://poedb.tw/kr/Crafting_Bench | 클라이언트 확인 · `3.30.0.2 RecipeUnlockDisplay[38] RecipeId=144.Description` = 전체 능력치 - 1단계 | 등장: 3막. 영문 전체 Description 정확 일치; 같은 RecipeId의 한국어 Description. 이 RecipeId는 3.29.3.5 CraftingBenchOptions에도 존재한다. 기존 조사 번역 모든 능력치 - 1단계 → 전체 능력치 - 1단계. |
| All Attributes - Rank 2 | 전체 능력치 - 2단계 | https://poedb.tw/kr/Crafting_Bench | 클라이언트 확인 · `3.30.0.2 RecipeUnlockDisplay[43] RecipeId=145.Description` = 전체 능력치 - 2단계 | 등장: 9막. 영문 전체 Description 정확 일치; 같은 RecipeId의 한국어 Description. 이 RecipeId는 3.29.3.5 CraftingBenchOptions에도 존재한다. 기존 조사 번역 모든 능력치 - 2단계 → 전체 능력치 - 2단계. |
| All Resistances - Rank 1 | 모든 저항 - 1단계 | https://poedb.tw/kr/Crafting_Bench | 클라이언트 확인 · `3.30.0.2 RecipeUnlockDisplay[33] RecipeId=139.Description` = 모든 저항 - 1단계 | 등장: 4막. 영문 전체 Description 정확 일치; 같은 RecipeId의 한국어 Description. 이 RecipeId는 3.29.3.5 CraftingBenchOptions에도 존재한다. |
| Attack and Cast Speed - Rank 2 | 공격 및 시전 속도 - 2단계 | https://poedb.tw/kr/Crafting_Bench | 클라이언트 확인 · `3.30.0.2 RecipeUnlockDisplay[28] RecipeId=169.Description` = 공격 및 시전 속도 - 2단계 | 등장: 9막. 영문 전체 Description 정확 일치; 같은 RecipeId의 한국어 Description. 이 RecipeId는 3.29.3.5 CraftingBenchOptions에도 존재한다. |
| Attack, Cast and Warcry Speed - Rank 1 | 공격, 시전 및 함성 속도 - 1단계 | https://poedb.tw/kr/Crafting_Bench | 클라이언트 확인 · `3.30.0.2 RecipeUnlockDisplay[10] RecipeId=168.Description` = 공격, 시전 및 함성 속도 - 1단계 | 등장: 4막. 영문 전체 Description 정확 일치; 같은 RecipeId의 한국어 Description. 이 RecipeId는 3.29.3.5 CraftingBenchOptions에도 존재한다. |
| Attributes - Rank 2 | 능력치 - 2단계 | https://poedb.tw/kr/Crafting_Bench | 클라이언트 확인 · `3.30.0.2 RecipeUnlockDisplay[9] RecipeId=141.Description` = 능력치 - 2단계 | 등장: 6막. 9막의 전체 능력치 - 2단계는 RecipeId=145로 구분한다. 영문 전체 Description과 같은 RecipeId의 한국어 Description을 확인했다. 이 RecipeId는 3.29.3.5 CraftingBenchOptions에도 존재한다. |
| Chaos Damage - Rank 1 | 카오스 피해 - 1단계 | https://poedb.tw/kr/Crafting_Bench | 클라이언트 확인 · `3.30.0.2 RecipeUnlockDisplay[11] RecipeId=180.Description` = 카오스 피해 - 1단계 | 등장: 7막. 영문 전체 Description 정확 일치; 같은 RecipeId의 한국어 Description. 이 RecipeId는 3.29.3.5 CraftingBenchOptions에도 존재한다. |
| Chaos Damage - Rank 2 | 카오스 피해 - 2단계 | https://poedb.tw/kr/Crafting_Bench | 클라이언트 확인 · `3.30.0.2 RecipeUnlockDisplay[30] RecipeId=181.Description` = 카오스 피해 - 2단계 | 등장: 10막. 영문 전체 Description 정확 일치; 같은 RecipeId의 한국어 Description. 이 RecipeId는 3.29.3.5 CraftingBenchOptions에도 존재한다. |
| Cold Damage - Rank 1 | 냉기 피해 - 1단계 | https://poedb.tw/kr/Crafting_Bench | 클라이언트 확인 · `3.30.0.2 RecipeUnlockDisplay[6] RecipeId=173.Description` = 냉기 피해 - 1단계 | 등장: 4막. 영문 전체 Description 정확 일치; 같은 RecipeId의 한국어 Description. 이 RecipeId는 3.29.3.5 CraftingBenchOptions에도 존재한다. |
| Cold Damage - Rank 2 | 냉기 피해 - 2단계 | https://poedb.tw/kr/Crafting_Bench | 클라이언트 확인 · `3.30.0.2 RecipeUnlockDisplay[20] RecipeId=174.Description` = 냉기 피해 - 2단계 | 등장: 7막. 영문 전체 Description 정확 일치; 같은 RecipeId의 한국어 Description. 이 RecipeId는 3.29.3.5 CraftingBenchOptions에도 존재한다. |
| Damage over Time - Rank 1 | 지속 피해 - 1단계 | https://poedb.tw/kr/Crafting_Bench | 클라이언트 확인 · `3.30.0.2 RecipeUnlockDisplay[40] RecipeId=164.Description` = 지속 피해 - 1단계 | 등장: 7막. 영문 전체 Description 정확 일치; 같은 RecipeId의 한국어 Description. 이 RecipeId는 3.29.3.5 CraftingBenchOptions에도 존재한다. |
| Defences - Rank 1 | 방어력 - 1단계 | https://poedb.tw/kr/Crafting_Bench | 클라이언트 확인 · `3.30.0.2 RecipeUnlockDisplay[18] RecipeId=187.Description` = 방어력 - 1단계 | 등장: 3막. 영문 전체 Description 정확 일치; 같은 RecipeId의 한국어 Description. 이 RecipeId는 3.29.3.5 CraftingBenchOptions에도 존재한다. |
| Defences - Rank 2 | 방어력 - 2단계 | https://poedb.tw/kr/Legion_challenges | 클라이언트 확인 · `3.30.0.2 RecipeUnlockDisplay[31] RecipeId=188.Description` = 방어력 - 2단계 | 등장: 6막. 영문 전체 Description 정확 일치; 같은 RecipeId의 한국어 Description. 이 RecipeId는 3.29.3.5 CraftingBenchOptions에도 존재한다. |
| Double Resistances - Rank 1 | 이중 저항 - 1단계 | https://poedb.tw/kr/Crafting_Bench | 클라이언트 확인 · `3.30.0.2 RecipeUnlockDisplay[39] RecipeId=136.Description` = 이중 저항 - 1단계 | 등장: 6막. 영문 전체 Description 정확 일치; 같은 RecipeId의 한국어 Description. 이 RecipeId는 3.29.3.5 CraftingBenchOptions에도 존재한다. |
| Double Resistances - Rank 2 | 이중 저항 - 2단계 | https://poedb.tw/kr/Crafting_Bench | 클라이언트 확인 · `3.30.0.2 RecipeUnlockDisplay[34] RecipeId=137.Description` = 이중 저항 - 2단계 | 등장: 7막. 영문 전체 Description 정확 일치; 같은 RecipeId의 한국어 Description. 이 RecipeId는 3.29.3.5 CraftingBenchOptions에도 존재한다. |
| Double Resistances - Rank 3 | 이중 저항 - 3단계 | https://poedb.tw/kr/Crafting_Bench | 클라이언트 확인 · `3.30.0.2 RecipeUnlockDisplay[35] RecipeId=138.Description` = 이중 저항 - 3단계 | 등장: 10막. 영문 전체 Description 정확 일치; 같은 RecipeId의 한국어 Description. 이 RecipeId는 3.29.3.5 CraftingBenchOptions에도 존재한다. |
| Elemental Damage with Attacks - Rank 1 | 공격 시 원소 피해 - 1단계 | https://poedb.tw/kr/Crafting_Bench | 클라이언트 확인 · `3.30.0.2 RecipeUnlockDisplay[37] RecipeId=166.Description` = 공격 시 원소 피해 - 1단계 | 등장: 3막. 영문 전체 Description 정확 일치; 같은 RecipeId의 한국어 Description. 이 RecipeId는 3.29.3.5 CraftingBenchOptions에도 존재한다. 기존 조사 번역 공격 스킬의 원소 피해 - 1단계 → 공격 시 원소 피해 - 1단계. |
| Elemental Resistances - Rank 2 | 원소 저항 - 2단계 | https://poedb.tw/kr/Crafting_Bench | 클라이언트 확인 · `3.30.0.2 RecipeUnlockDisplay[8] RecipeId=133.Description` = 원소 저항 - 2단계 | 등장: 4막. 영문 전체 Description 정확 일치; 같은 RecipeId의 한국어 Description. 이 RecipeId는 3.29.3.5 CraftingBenchOptions에도 존재한다. |
| Elemental Resistances - Rank 3 | 원소 저항 - 3단계 | https://poedb.tw/kr/Crafting_Bench | 클라이언트 확인 · `3.30.0.2 RecipeUnlockDisplay[23] RecipeId=135.Description` = 원소 저항 - 3단계 | 등장: 8막. 영문 전체 Description 정확 일치; 같은 RecipeId의 한국어 Description. 이 RecipeId는 3.29.3.5 CraftingBenchOptions에도 존재한다. |
| Fire Damage - Rank 1 | 화염 피해 - 1단계 | https://poedb.tw/kr/Crafting_Bench | 클라이언트 확인 · `3.30.0.2 RecipeUnlockDisplay[4] RecipeId=170.Description` = 화염 피해 - 1단계 | 등장: 3막. 영문 전체 Description 정확 일치; 같은 RecipeId의 한국어 Description. 이 RecipeId는 3.29.3.5 CraftingBenchOptions에도 존재한다. |
| Fire Damage - Rank 2 | 화염 피해 - 2단계 | https://poedb.tw/kr/Crafting_Bench | 클라이언트 확인 · `3.30.0.2 RecipeUnlockDisplay[19] RecipeId=171.Description` = 화염 피해 - 2단계 | 등장: 7막. 영문 전체 Description 정확 일치; 같은 RecipeId의 한국어 Description. 이 RecipeId는 3.29.3.5 CraftingBenchOptions에도 존재한다. |
| Flask Duration - Rank 1 | 플라스크 지속시간 - 1단계 | https://poedb.tw/kr/Crafting_Bench | 클라이언트 확인 · `3.30.0.2 RecipeUnlockDisplay[42] RecipeId=192.Description` = 플라스크 지속시간 - 1단계 | 등장: 8막. 영문 전체 Description 정확 일치; 같은 RecipeId의 한국어 Description. 이 RecipeId는 3.29.3.5 CraftingBenchOptions에도 존재한다. |
| Life and Mana - Rank 2 | 생명력 및 마나 - 2단계 | https://poedb.tw/kr/Crafting_Bench | 클라이언트 확인 · `3.30.0.2 RecipeUnlockDisplay[16] RecipeId=149.Description` = 생명력 및 마나 - 2단계 | 등장: 6막. 영문 전체 Description 정확 일치; 같은 RecipeId의 한국어 Description. 이 RecipeId는 3.29.3.5 CraftingBenchOptions에도 존재한다. |
| Life and Mana - Rank 3 | 생명력 및 마나 - 3단계 | https://poedb.tw/kr/Crafting_Bench | 클라이언트 확인 · `3.30.0.2 RecipeUnlockDisplay[29] RecipeId=150.Description` = 생명력 및 마나 - 3단계 | 등장: 10막. 영문 전체 Description 정확 일치; 같은 RecipeId의 한국어 Description. 이 RecipeId는 3.29.3.5 CraftingBenchOptions에도 존재한다. |
| Life and Mana Regeneration - Rank 1 | 생명력 및 마나 재생 - 1단계 | https://poedb.tw/kr/Crafting_Bench | 클라이언트 확인 · `3.30.0.2 RecipeUnlockDisplay[5] RecipeId=214.Description` = 생명력 및 마나 재생 - 1단계 | 등장: 3막. 영문 전체 Description 정확 일치; 같은 RecipeId의 한국어 Description. 이 RecipeId는 3.29.3.5 CraftingBenchOptions에도 존재한다. |
| Lightning Damage - Rank 1 | 번개 피해 - 1단계 | https://poedb.tw/kr/Crafting_Bench | 클라이언트 확인 · `3.30.0.2 RecipeUnlockDisplay[7] RecipeId=176.Description` = 번개 피해 - 1단계 | 등장: 3막. 영문 전체 Description 정확 일치; 같은 RecipeId의 한국어 Description. 이 RecipeId는 3.29.3.5 CraftingBenchOptions에도 존재한다. |
| Lightning Damage - Rank 2 | 번개 피해 - 2단계 | https://poedb.tw/kr/Crafting_Bench | 클라이언트 확인 · `3.30.0.2 RecipeUnlockDisplay[21] RecipeId=178.Description` = 번개 피해 - 2단계 | 등장: 7막. 영문 전체 Description 정확 일치; 같은 RecipeId의 한국어 Description. 이 RecipeId는 3.29.3.5 CraftingBenchOptions에도 존재한다. |
| Mana Regen - Rank 1 | 마나 재생 -1단계 | https://poedb.tw/kr/Crafting_Bench | 클라이언트 확인 · `3.30.0.2 RecipeUnlockDisplay[41] RecipeId=156.Description` = 마나 재생 -1단계 | 등장: 7막. 영문 전체 Description 정확 일치; 같은 RecipeId의 한국어 Description. 이 RecipeId는 3.29.3.5 CraftingBenchOptions에도 존재한다. 하이픈 뒤 공백이 없는 원문을 그대로 사용한다. 기존 조사 번역 마나 재생 - 1단계 → 마나 재생 -1단계. |
| Minions - Rank 1 | 소환수 - 1단계 | https://poedb.tw/kr/Crafting_Bench | 클라이언트 확인 · `3.30.0.2 RecipeUnlockDisplay[24] RecipeId=228.Description` = 소환수 - 1단계 | 등장: 8막. 영문 전체 Description 정확 일치; 같은 RecipeId의 한국어 Description. 이 RecipeId는 3.29.3.5 CraftingBenchOptions에도 존재한다. |
| Movement Speed - Rank 1 | 이동 속도 - 1단계 | https://poedb.tw/kr/Legion_challenges | 클라이언트 확인 · `3.30.0.2 RecipeUnlockDisplay[0] RecipeId=146.Description` = 이동 속도 - 1단계 | 등장: 3막. 영문 전체 Description 정확 일치; 같은 RecipeId의 한국어 Description. 이 RecipeId는 3.29.3.5 CraftingBenchOptions에도 존재한다. |
| Movement Speed and Exerted Attacks - Rank 2 | 이동 속도 및 전력 공격 - 2단계 | https://poedb.tw/kr/Crafting_Bench | 클라이언트 확인 · `3.30.0.2 RecipeUnlockDisplay[12] RecipeId=147.Description` = 이동 속도 및 전력 공격 - 2단계 | 등장: 5막. 영문 전체 Description 정확 일치; 같은 RecipeId의 한국어 Description. 이 RecipeId는 3.29.3.5 CraftingBenchOptions에도 존재한다. |
| Movement Speed and Flask Enchantments - Rank 3 | 이동 속도 및 플라스크 인챈트 - 3단계 | https://poedb.tw/kr/Crafting_Bench | 클라이언트 확인 · `3.30.0.2 RecipeUnlockDisplay[32] RecipeId=148.Description` = 이동 속도 및 플라스크 인챈트 - 3단계 | 등장: 10막. 영문 전체 Description 정확 일치; 같은 RecipeId의 한국어 Description. 이 RecipeId는 3.29.3.5 CraftingBenchOptions에도 존재한다. |
| Physical Damage - Rank 1 | 물리 피해 - 1단계 | https://poedb.tw/kr/Crafting_Bench | 클라이언트 확인 · `3.30.0.2 RecipeUnlockDisplay[3] RecipeId=158.Description` = 물리 피해 - 1단계 | 등장: 3막. 영문 전체 Description 정확 일치; 같은 RecipeId의 한국어 Description. 이 RecipeId는 3.29.3.5 CraftingBenchOptions에도 존재한다. |
| Physical Damage - Rank 2 | 물리 피해 - 2단계 | https://poedb.tw/kr/Crafting_Bench | 클라이언트 확인 · `3.30.0.2 RecipeUnlockDisplay[13] RecipeId=159.Description` = 물리 피해 - 2단계 | 등장: 5막. 영문 전체 Description 정확 일치; 같은 RecipeId의 한국어 Description. 이 RecipeId는 3.29.3.5 CraftingBenchOptions에도 존재한다. |
| Physical Damage - Rank 3 | 물리 피해 - 3단계 | https://poedb.tw/kr/Legion_challenges | 클라이언트 확인 · `3.30.0.2 RecipeUnlockDisplay[26] RecipeId=160.Description` = 물리 피해 - 3단계 | 등장: 9막. 영문 전체 Description 정확 일치; 같은 RecipeId의 한국어 Description. 이 RecipeId는 3.29.3.5 CraftingBenchOptions에도 존재한다. |
| Socket Colours | 홈 색상 | https://poedb.tw/kr/Crafting_Bench | 클라이언트 확인 · `3.30.0.2 RecipeUnlockDisplay[50] RecipeId=244.Description` = 홈 색상 | 등장: 4막. 영문 전체 Description 정확 일치; 같은 RecipeId의 한국어 Description. 이 RecipeId는 3.29.3.5 CraftingBenchOptions에도 존재한다. 기존 조사 번역 홈 색깔 → 홈 색상. |
| Socket Links - 2 to 4 Linked Sockets | 홈 연결부 - 연결된 홈 2~4개 | https://poedb.tw/kr/Crafting_Bench | 클라이언트 확인 · `3.30.0.2 RecipeUnlockDisplay[47] RecipeId=239.Description` = 홈 연결부 - 연결된 홈 2~4개 | 등장: 4막. 영문 전체 Description 정확 일치; 같은 RecipeId의 한국어 Description. 이 RecipeId는 3.29.3.5 CraftingBenchOptions에도 존재한다. 기존 조사 번역 홈 연결 - 연결된 홈 2~4개 → 홈 연결부 - 연결된 홈 2~4개. |
| Socket Numbers - 2 to 4 Sockets | 홈 개수 - 홈 2~4개 | https://poedb.tw/kr/Crafting_Bench | 클라이언트 확인 · `3.30.0.2 RecipeUnlockDisplay[44] RecipeId=234.Description` = 홈 개수 - 홈 2~4개 | 등장: 4막. 영문 전체 Description 정확 일치; 같은 RecipeId의 한국어 Description. 이 RecipeId는 3.29.3.5 CraftingBenchOptions에도 존재한다. |
| Spell Damage - Rank 1 | 주문 피해 - 1단계 | https://poedb.tw/kr/Legion_challenges | 클라이언트 확인 · `3.30.0.2 RecipeUnlockDisplay[1] RecipeId=161.Description` = 주문 피해 - 1단계 | 등장: 2막. 영문 전체 Description 정확 일치; 같은 RecipeId의 한국어 Description. 이 RecipeId는 3.29.3.5 CraftingBenchOptions에도 존재한다. |
| Spell Damage - Rank 2 | 주문 피해 - 2단계 | https://poedb.tw/kr/Crafting_Bench | 클라이언트 확인 · `3.30.0.2 RecipeUnlockDisplay[17] RecipeId=162.Description` = 주문 피해 - 2단계 | 등장: 6막. 영문 전체 Description 정확 일치; 같은 RecipeId의 한국어 Description. 이 RecipeId는 3.29.3.5 CraftingBenchOptions에도 존재한다. |
| Spell Damage - Rank 3 | 주문 피해 - 3단계 | https://poedb.tw/kr/Legion_challenges | 클라이언트 확인 · `3.30.0.2 RecipeUnlockDisplay[27] RecipeId=163.Description` = 주문 피해 - 3단계 | 등장: 9막. 영문 전체 Description 정확 일치; 같은 RecipeId의 한국어 Description. 이 RecipeId는 3.29.3.5 CraftingBenchOptions에도 존재한다. |
| Traps and Mines - Rank 1 | 덫 및 지뢰 - 1단계 | https://poedb.tw/kr/Crafting_Bench | 클라이언트 확인 · `3.30.0.2 RecipeUnlockDisplay[25] RecipeId=230.Description` = 덫 및 지뢰 - 1단계 | 등장: 8막. 영문 전체 Description 정확 일치; 같은 RecipeId의 한국어 Description. 이 RecipeId는 3.29.3.5 CraftingBenchOptions에도 존재한다. |
| Trigger a Socketed Spell when you Use a Skill or Focus | 스킬 또는 집중 사용 시 장착된 주문 발동 | https://poedb.tw/kr/Crafting_Bench | 클라이언트 확인 · `3.30.0.2 RecipeUnlockDisplay[89] RecipeId=223.Description` = 스킬 또는 집중 사용 시 장착된 주문 발동 | 등장: 9막. 영문 전체 Description 정확 일치; 같은 RecipeId의 한국어 Description. 이 RecipeId는 3.29.3.5 CraftingBenchOptions에도 존재한다. 기존 조사 번역 스킬을 사용하거나 집중할 때 장착된 주문 발동 → 스킬 또는 집중 사용 시 장착된 주문 발동. |
| Vaal Skill Damage - Rank 1 | 바알 스킬 피해 - 1단계 | https://poedb.tw/kr/Crafting_Bench | 클라이언트 확인 · `3.30.0.2 RecipeUnlockDisplay[2] RecipeId=213.Description` = 바알 스킬 피해 - 1단계 | 등장: 2막. 영문 전체 Description 정확 일치; 같은 RecipeId의 한국어 Description. 이 RecipeId는 3.29.3.5 CraftingBenchOptions에도 존재한다. |

## 1막 초안의 동사·문체 판정

이 표는 위 192개 용어 수에 포함하지 않는다. 완성형 명령문으로 길게 늘리지 않고 기존의 짧은 메모체를 유지한다.

| 초안 표현 | 판정·적용 | 출처 URL 또는 확인 상태 |
| --- | --- | --- |
| 찾아 처치 / 처치 | 유지. 퀘스트 본문도 처치를 사용하나 '찾아 처치'라는 축약 문장 자체는 가이드 문체다. | https://poedb.tw/kr/The_Caged_Brute |
| 완료 보고 | 유지. 클라이언트는 상황마다 '대화하기', '전하십시오', '보상을 받으십시오'를 사용한다. 일괄 고유 UI 표제가 아니다. | https://poedb.tw/kr/Breaking_the_Seal |
| 획득 | 유지. 퀘스트 안내에도 획득 용례가 있다. | https://poedb.tw/kr/The_Brine_King |
| 웨이포인트 / 웨이포인트 획득 | **거점 / 거점 활성화**로 변경. 도움말이 '거점'과 '활성화'를 명시한다. | https://poedb.tw/kr/Navigation |
| 로그아웃 | 유지. Log Out의 클라이언트 표제는 로그아웃이다. | 클라이언트 확인 · `3.29.3.5 ClientStrings[681] CharacterSelectionLogoutButtonText` |
| ← 방향으로 이동 / 돌아서 → 방향으로 이동 | 유지. 일반 경로 설명이며 화살표를 바꾸지 않는다. | poedb 없음 |
| 대개 / 드물게 | 유지. 빈도 설명이며 게임 고유 용어가 아니다. | poedb 없음 |
| 권장 레벨 | 유지. 가이드의 권장값이며 지역 레벨/요구 사항 레벨이라는 클라이언트 수치와 혼동하지 않는다. | poedb 없음 |
| 배 이용 | 일반 행동 설명으로 유지하되 Boat의 공식 한국어 클릭 표제는 제안으로 남긴다. | https://www.poewiki.net/wiki/Guide:Campaign_landmarks ; 직접 한국어 표제 미확정 |
| 전직 시험 완료 | 유지. 시험은 전직 시험, 완료 기록판은 전직 시련 기록이다. | 클라이언트 확인 · `3.29.3.5 ClientStrings[1767] ObjectDisplayTextLabyrinthTrialDoor` ; `[995] ObjectDisplayTextTrialOfAscendancyPlaque` |
| 상인에게 … 판매 | 유지. 상점 조합법 안내의 축약체다. | https://poedb.tw/kr/Quicksilver_Flask |
| 지도 아이콘 / 스위치 | 유지. 도움말과 벽 스위치의 용례에 맞는다. | https://poedb.tw/kr/Navigation ; https://poedb.tw/kr/Labyrinth |
| 상형 문자 / 올플레임 | 유지. 추측 번역이 아니라 퀘스트/아이템 명칭과 일치한다. | https://poedb.tw/kr/Breaking_Some_Eggs ; https://poedb.tw/kr/Allflame |
| 수은 플라스크 / 확장의 오브 / 일반 장화 / 이동 속도 장화 | 유지. 플라스크·오브 표제와 상점 조합법의 재료·속성 표현에 맞는다. | https://poedb.tw/kr/Quicksilver_Flask ; https://poedb.tw/kr/Orb_of_Augmentation |

## 가이드 적용 내역

- Rhoa → **로아**, Medicine Chest → **약품 상자**, The Warden's Quarters → **간수의 숙소**, Merveil's Lair → **머베일의 소굴**을 클라이언트로 재확인했다. 1막 문자열은 이번 교차 확인에서 바꿀 필요가 없었다.
- 약제사의 금고·거점·로그아웃을 클라이언트로 확인했고, 시험 기록판은 7·9막 모두 **전직 시련 기록**으로 맞췄다. 1차 미궁의 공식 표제는 **미궁**이므로 `전직(일반 미궁)`을 `전직(미궁)`으로 바꿨다.
- 조합법 전체 표제 47개를 대조해 **전체 능력치**, **공격 시 원소 피해**, **홈 색상**, **홈 연결부**, **스킬 또는 집중 사용 시 장착된 주문 발동**을 적용했다. **마나 재생 -1단계**는 클라이언트의 하이픈 뒤 공백 없는 표기를 그대로 쓴다. 나머지 보스방·오브젝트 정정은 각 행에 이전 번역과 함께 기록했다.
- `a7.2_7_11.fb96ac`의 Corrupted Unique는 몬스터가 아니라 **타락한 고유 아이템**이다. 부패의 사원 1층 곁방의 보관함 설명과 직접 플레이 보고가 일치한다. `a9.2_9_7.0cbf72`는 **전직 시련 기록에 도달하기 전, 시험 구역 끝부분 모서리 벽의 스위치**로 명확히 썼다. 원문의 정확한 중간 지점·입구 반대편 배치는 독립 근거가 부족해 확정하지 않았다. 근거: https://www.poewiki.net/wiki/Guide:Campaign_landmarks ; https://www.reddit.com/r/pathofexile/comments/1rmzpaw/spoilers_328_new_campaign_secrets/ ; https://www.reddit.com/r/pathofexile/comments/1rnto1s/psa_in_act_9_tunnels_before_waypoint_lab_trial/
- 수정 파일은 `guide/act-2.toml`~`act-10.toml`이다. `text`·`sub`의 문자열 내용만 변경했으며 문장 순서·메모체·플레이스홀더 이름·화살표·나머지 필드는 보존했다. `guide/act-1.toml`, `dist/`, `build/`, 설치 클라이언트 및 제품 코드는 수정하지 않았다.

## 실행한 검사

저장소 밖 일회성 Python 검사로 10개 막 전체를 조사 당시 HEAD와 대조했다. 각 문장의 플레이스홀더 이름 집합·화살표 순서·`{{`/`}}` 개수, `text`/`sub`의 문자열 내용을 제외한 모든 문자, UTF-8 무BOM/LF를 검사했다. 작업 전 사본과도 비교해 기존 변경을 보존했음을 확인했다. **변경 문장 74개, 수정 가이드 9개, 1막 변경 없음**이다.

용어집 192행의 출처 열과 집계(클라이언트 187·웹 4·제안 1), 조합법 47개 전체 표제가 실제 가이드 47개 위치와 일치함도 검사했다.

```text
PASS glossary: 192 rows, client=187, web=4, proposal=1; 47 full recipe titles, 47 occurrences
HEAD CHANGED SENTENCES: 74
ACCEPTANCE CHECK EXIT CODE: 0
```

2026-11-17 조사 때 `dist/exile-gpui-data-3.29.3.4` 전체를 저장소 밖 임시 폴더로 복사하고 사본의 `guide/`에 그때의 `guide/act-1.toml`~`act-10.toml` 전부를 복사했다. `cargo run -p datapack-build -- check --pack <temp>`를 실행했으며 결과는 다음과 같다.

```text
datapack-build check 표준 출력: 비어 있음
오류·경고 진단: 없음
CARGO EXIT CODE: 0
```

표준 오류에는 Cargo 컴파일 진행과 실행 명령만 출력되었다(`Finished dev profile ... in 20.27s`). 임시 팩, 일회성 검사 스크립트, 추가 표 추출 JSON·번들은 모두 삭제했다. `dist/`·`build/`·설치본에는 쓰지 않았고 커밋·스테이징·푸시는 하지 않았다.

미확정은 **Boat → 배(제안)** 한 항목이다. 공식 한국어 클릭 표제는 찾지 못했으며 다른 선박 고유명이나 PoE2 명칭으로 대체하지 않았다.
