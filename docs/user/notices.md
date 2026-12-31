# 데이터 출처 및 라이선스 고지

[← README로 돌아가기](../../README.md)

## 비공식 도구 고지

Exile-GPUI는 **비공식 팬 프로젝트**이며 Grinding Gear Games(GGG) 및 카카오게임즈와 제휴하거나 승인받은 프로그램이 아닙니다.

## 소스 코드 라이선스

Exile-GPUI 자체 소스 코드는 `MIT OR Apache-2.0`으로 배포합니다. [LICENSE-MIT](../../LICENSE-MIT)와 [LICENSE-APACHE](../../LICENSE-APACHE) 중 하나를 선택할 수 있습니다.

## 데이터 팩 출처 및 조건

앱은 GitHub의 `datapack` 릴리스에서 데이터 팩을 내려받습니다.

- **PoE Wiki 상인 판매 자료 (`vendor/vendor_rewards.ko.json`):** [Path of Exile Wiki](https://www.poewiki.net/) Cargo 자료를 변환했으며 [CC BY-NC-SA 3.0](https://creativecommons.org/licenses/by-nc-sa/3.0/legalcode)이 적용됩니다. 이 자료를 포함한 배포판은 **비상업용**이며, 재배포 시 `vendor/LICENSE-vendor-data`의 출처·변환 고지와 동일조건변경허락(SA) 조건을 지켜야 합니다.
- **게임 추출 자료 · 패시브 트리:** 이름 사전, 성유·감정 조합과 효과 문구(`game/anoints.json`), 룬형태 조합(`game/runeshapes.json`), 아이콘(`icons/`), 패시브 트리(`skilltree-export`)는 **Grinding Gear Games(GGG)** 자료이며 데이터 팩 루트의 `NOTICE-GGG.txt`에 출처를 표기합니다.
- **Path of Building 궤도 각도:** PoE1 팩의 `tree/orbits.json`에 사용하는 40칸 궤도 각도 표는 [Path of Building Community의 `PassiveTree.lua`](https://github.com/PathOfBuildingCommunity/PathOfBuilding/blob/3dbca4463c0a59079d9f7f032d8240cf868e09da/src/Classes/PassiveTree.lua)에서 가져왔습니다. 저작권 고지와 MIT 라이선스 전문은 `NOTICE-PathOfBuilding.txt`에 포함합니다.
- **캠페인 가이드 · 이미지 가이드 · 지역 배치도:** [Exile-UI](https://github.com/Lailloken/Exile-UI) 및 u/xebtria 자료(MIT)를 바탕으로 하며, `NOTICE-Exile-UI.txt`·`NOTICE-Exile-UI-hints.txt`·`NOTICE-Exile-UI-layouts.txt`·`NOTICE-exile-leveling.txt`를 데이터 팩 루트에 포함합니다.

## 앱에 들어 있는 게임 자료

- **실행 파일·트레이 아이콘 (`crates/app/assets/mavens-writ.ico`)**은 Grinding Gear Games의 [메이븐의 문서 원화](https://web.poecdn.com/image/Art/2DItems/Currency/Atlas/MavenKey.png)를 ICO로 변환한 파일입니다. 앱 소스 코드의 라이선스는 이 그림에 적용되지 않습니다.
- **PoE1 에센스 장비별 효과 (`crates/core/data/essences-poe1.txt`):** [RePoE](https://github.com/repoe-fork/repoe-fork.github.io) 한국어 추출본(PoE 3.30, 커밋 `d106df2`)에서 `tools/essences/poe1.py`로 만들었습니다. 문구는 **Grinding Gear Games(GGG)** 게임 자료입니다. 표 구성은 [Exile-UI](https://github.com/Lailloken/Exile-UI)의 에센스 표(MIT)를 따릅니다.
- **화면 보정 참고 그림 (`crates/app/assets/screen-checks/`):** **Grinding Gear Games(GGG)**의 한국어 게임 화면(PoE1 「스킬」, PoE2 「룬형태 조합」)을 이미지 생성 도구로 편집해 보정할 영역에 빨간 테두리를 표시했습니다. 화면 감지에는 이 그림을 쓰지 않습니다.

## README 화면 그림

`docs/user/images/`의 그림은 앱의 UI 갤러리로 그렸습니다. `image-guide.jpg`는 데이터 팩에 있는 [Exile-UI](https://github.com/Lailloken/Exile-UI) 이미지 가이드(MIT)를 표시한 화면이며, 배경은 **Grinding Gear Games(GGG)** 게임 화면입니다.

## 제3자 크레이트 고지

저장소의 [THIRD_PARTY_NOTICES.md](../../THIRD_PARTY_NOTICES.md)에는 앱 아이콘과 직접 차용한 소스 코드의 고지가 들어 있습니다.
전체 Rust 크레이트 의존성 고지는 릴리스 빌드 시 `cargo-about`으로 생성해 배포 ZIP의 `THIRD_PARTY_NOTICES.md`에 함께 싣습니다.
