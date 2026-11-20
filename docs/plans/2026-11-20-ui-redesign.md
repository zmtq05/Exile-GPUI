# UI 개편 Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Phase 4와 Phase 5 사이에 게임과 한 화면처럼 보이는 오버레이를 만들고, 가이드 읽기·젬 획득·보정·캐릭터 전환을 새 UI에서 끝까지 할 수 있게 한다.

**Architecture:** `datapack-build`는 같은 게임 패치에서 젬 색·아이콘·글꼴을 만들고 `core`는 검증·진행·영속 상태와 표시용 데이터를 맡는다. `app`은 공통 `Theme`와 창별 뷰를, `platform`은 물리 배치·비활성 창 정책·게임 입력 훅 및 설정 창 전용 활성화를 맡는다.

**Tech Stack:** Rust 1.98.1(workspace `core`·`platform`·`app`·`datapack-build`), GPUI(Zed `b54cc1d0acc8fe3f7581721ee1195516e7581f9d`), Node 22+와 `pathofexile-dat@16.0.1`.

**Spec:** [UI 개편 설계](../designs/2026-11-20-ui-redesign.md)가 유일한 기준이다. 기존 [Exile-GPUI 설계](../designs/exile-gpui.md)의 변경점은 마지막 작업에서 맞춘다. 아래 새 경로·함수·타입은 구현 계획이다.

## Global Constraints

- [AGENTS.md](../../AGENTS.md)와 [GPUI 실전 가이드](../gpui-guide.md)를 먼저 읽는다. GPUI API는 고정 SHA 소스(로컬 `~/.cargo/git/checkouts/zed-a70e2ad075855582/b54cc1d/`)가 기준이다. 예제나 다른 앱의 사용례는 이 앱의 동작 보증이 아니다.
- 게임 중 오버레이는 `WS_EX_NOACTIVATE`를 유지한다. `Passive`는 클릭 통과, `Interactive`는 클릭을 받되 `MA_NOACTIVATE`. **일반 설정 창만** 트레이와 단축키 양쪽에서 `platform`의 전용 Win32 함수로 활성화한다. `clippy.toml`의 `App::activate`·`Window::activate_window` 금지는 예외 없이 유지한다. Win32는 `platform`, GPUI는 `app`, 순수 데이터·판정은 `core`에 둔다.
- 오버레이는 숨김·비포커스로 만들고 첫 **표시** 전에 `adopt`와 배치를 끝낸다. 사각형 변경은 `request_place` 경로로만 보내고 동기 `SetWindowPos`·`ShowWindow`는 `App`을 대여하지 않은 메인 스레드 구간에서만 한다(render/update/observer/`defer`/next-frame 안에서 직접 부르지 않음). 숨김 축소 창은 표시 직전 크기를 복원한다. 동적 창의 지연 작업은 닫힐 때 취소하거나 창 세대를 검증하고 `forget`으로 대기 배치를 지운다.
- 창마다 뷰·구독을 소유하고 `notify`·구독 수명을 명시한다. 여러 창이 읽는 엔티티에 `observe_in`·`subscribe_in`·`defer_in`을 두고 특정 창에 고정된다고 가정하지 않는다. 파일 I/O·캡처를 렌더에서 하지 않는다. 물리 단위는 `physical_to_logical` 계열 기존 경로로 한 번만 바꾼다. 테스트는 동작·영속 데이터·실제 배치에 단언하고 문구·배선·테스트 전용 제품 분기는 만들지 않는다.
- F3/F4·범용 키·휠·omni 길게 판정은 기존 경로로 유지한다. 입력 변경은 구매·획득함 숫자·해안 분기와 §5.15의 네 창 토글이다. 토글은 `[hotkeys]`에 두고 기본은 빈 문자열(끔)이다. F6·F9·채팅 매크로, 사용자 테마 색, 팝업 외 사용자 창 이동, Phase 5 트리 도식·젬 링크와 Phase 6 편집·추가 설정 항목(단축키 설정 화면 포함)은 범위 밖이다.
- 게임 에셋은 게임 CDN에서만 가져오고 무시되는 `build/`·`dist/` 산출물에만 둔다. Exile-UI 그림을 복사하거나 바이너리에 내장하지 않는다. `concepts_brief*.md`, `research/`, `Exile-UI/`, `KakaoClient*.txt`, `docs/reviews/`는 고치지 않는다. 실제 로그 원문·캐릭터명·계정·채팅은 문서·시험·로그·커밋에 넣지 않는다.
- 공개 심볼 변경 전 LSP references로 호출부를 찾고, 옛 창·시그니처·경로는 호출부와 함께 제거한다. 수정 허용 여부를 잃은 영속 파일은 덮어쓰거나 지우지 않는다. 같은 경로 저장·삭제는 직렬화한다.
- 아래 명령은 **구현 시** 실행한다. 각 코드 작업은 해당 시험으로 RED → 구현 → 동일 시험 GREEN을 확인한다. 서브에이전트는 중간 검사를 중복 실행하지 않고 실행 관리자가 RED/GREEN과 웨이브 통합을 기록한다. 빌드·시험·UI·IME·게임을 실행하지 않았으면 [미검증]으로 적는다. 요청 없이 커밋·푸시하지 않는다.

## 파일 책임과 실행 웨이브

| 웨이브 | 작업(직접 의존) | 파일 책임 |
| --- | --- | --- |
| A (병렬) | 1 (-), 2 (-), 3 (-), 4 (-), 5 (-) | 각각 팩 스키마·표 / Node 추출 / 줄 수 검사 / 설정·키와 §5.15의 네 토글 대응표 / 맥락별 보정 저장·조회 |
| B (병렬) | 6 (1–3), 7 (1) | Rust 에셋 포장 / 가이드 문장·획득 계획·진행 |
| C | 8 (4, 6, 7) | 공통 테마와 가이드 창·토글 |
| D | 9 (5, 8) | 두 알림 창 및 생성자 전체 |
| E | 10 (4, 9) | 일반 설정 창·입력·토글(활성 창 자체 닫기) |
| F | 11 (4, 7, 9, 10) | 바로 붙여넣기·획득함 팝업·숫자 훅 우선 |
| G | 12 (4, 7, 10, 11) | 설정 캐릭터 항목·가이드 선택 창과 토글·트리 선택 |
| H | 13 (5, 12) | 검색 목록·보정 조작 창 |
| I | 14 (4, 11, 13) | 디버그 정보 수집·표시·트레이와 공유하는 토글 |
| J | 15 (14) | 문서 정리·전체 검사·소유자 인계 |

병렬 작업은 표와 각 작업의 파일만 소유한다. `app.rs`·`ui/mod.rs`·공유 이벤트/시험은 웨이브별 한 작업만 고친다. A의 보정 저장 작업은 보정 조회와 그 통합만, B의 가이드 모델 작업은 판정과 진행만 고친다. 새 창은 `app.rs`에 렌더를 넣지 않고 `ui/`의 창별 파일에 두며, 그 창을 만드는 작업이 해당 이벤트·표시 정책도 끝낸다.

## Review Focus

| 사용자에게 보이는 실패 | 막는 시험 |
| --- | --- |
| 예전 팩이나 한 아이콘 누락 때문에 글자까지 사라짐 | Task 1 `v1_gems_default_to_white`, Task 8 `missing_asset_does_not_remove_other_icons` |
| 조건에 숨은 단계가 페이지 경계로 잘못 남아 9줄짜리 기본 가이드가 배포됨 | Task 3 `hidden_boundary_combines_into_nine_lines` |
| 2막 팝업이 자동 체크하며 자기 구매 휠을 깨거나, 이전 붙여넣기 완료가 다른 캐릭터를 획득함 처리 | Task 11 `auto_check_keeps_its_wheel_snapshot`, `stale_completion_does_not_mark_acquired` |
| HDR·DPI를 바꾸고 돌아올 때 이미 저장된 원본 보정이 덮어써짐 | Task 5 `round_trip_context_reuses_its_own_png`, `v1_png_survives_first_v2_save` |
| 설정에서 삭제 버튼을 누르다 Alt+Tab 또는 선택 변경 후 다른 캐릭터가 삭제됨 | Task 12 `stale_delete_never_removes_a_slot` |
| 닫힌 가이드가 자동 진행까지 멈추거나, 활성 설정 창에서 같은 키로 닫을 수 없음 | Task 8 `hidden_guide_keeps_log_progress`, Task 10 `active_settings_closes_on_its_own_hotkey` |
| 창 토글 키가 게임 밖에서 막히거나 획득함 팝업을 건너뛰고 창부터 토글됨 | Task 4 `window_toggles_consume_only_in_game_foreground`, Task 11 `acquire_digit_takes_precedence_over_window_toggle` |

---

### Task 1: 젬 색과 데이터 팩 형식 2

**Review:** per-task — persisted format.

**목표·의존:** §5.2, §5.6. A / 없음. 형식 1·2를 읽고 새로 만드는 팩에는 젬 색을 쓴다.

**Files:** `crates/core/src/datapack/{gems,meta,load,mod}.rs`, `crates/datapack-build/src/tables.rs`; `crates/core/tests/{datapack_load,pob_import,regex_gen}.rs`, `crates/datapack-build/tests/tables.rs`(기존 `GemEntry` 리터럴도 이행).

**Interfaces:** 새 `GemColor { Str, Dex, Int, White }`는 각각 `"str"`, `"dex"`, `"int"`, `"white"`; `GemEntry.color`의 serde 기본값은 `White`. `DATAPACK_FORMAT = 2`.

- [ ] **RED:** `v1_gems_default_to_white`, `v2_gems_keep_color`, `later_format_is_rejected_before_gem_parse`(형식 3을 젬 파싱보다 먼저 거절). `gem_color_maps_known_gems`는 화염구=지능, 방패 돌진=힘, 서리 칼날=민첩과 무속성 행을 확인한다. `cargo test -p exile-core --test datapack_load` 및 `cargo test -p datapack-build --test tables`에서 기대한 실패를 본다.
- [ ] **구현:** §5.6대로 형식 1·2를 허용하고 `deny_unknown_fields`를 유지한다. `SkillGems.GemColour` 값의 대응은 같은 패치의 원시 표에서 알려진 젬으로 확인해 근거를 적고, 확인하지 않은 값은 추정해서 매핑하지 않는다. 항상 색을 포함해 `game/gems.json`을 쓴다.
- [ ] **끝내기:** 자동 — RED 명령 두 개 GREEN. 소유자 — 형식 1의 무속성·형식 2의 색 실제 표시는 Task 8 점검과 함께 [미검증].

### Task 2: 게임 번들에서 아이콘 원본·PoE1 글꼴 추출

**목표·의존:** §5.5–§5.7. A / 없음. 표와 같은 패치의 원본을 Node에서 찾아 전달한다.

**Files:** 새 `tools/datapack/icons.toml`, `tools/extract/src/{assets,icon_spec,icon_spec.test,bundles}.ts`; 기존 `tools/extract/src/tables.ts`, `tools/extract/package.json`(새 `assets` 스크립트).

**Interfaces:** `npm run assets -- --patch <P>` → `build/raw/<P>/icons/manifest.json`의 `{patch, icons:[{kind,sheet,x,y,width,height,points?}]}`, `icons/sheets/`의 원본과 `fonts/spoqahansansneo-regular-poe.ttf`. `sheet`는 manifest 디렉터리 기준 상대 경로다. `icons.toml`은 종류별 `minimap = [r,c]` 또는 `sprite = "이름"`, 방향만 원본 각도 `points`(위=0, 시계방향)를 둔다(빌더 결정: 빌드 간 전달 형식).

- [ ] **RED:** `npm test`(`tools/extract`): 합성 `[1,4]` → `(x=256,y=64,w=64,h=64)`, 서로 다른 x/y의 sprite 좌표가 뒤집히지 않음, 이름/시트 누락 시 추출 실패. 실제 게임 바이트를 시험에 넣지 않는다.
- [ ] **구현:** `tables.ts`의 패치 검사·인덱스·캐시·게임 파일 읽기를 공용화한다. 64px 미니맵 `art/2dart/minimap/player.dds`에서 `quest=[0,5]`, `waypoint=[0,9]`, `area_move=[1,4]`, `trial=[1,5]`, `crafting=[11,7]`; `Art/UIImages1.txt`에서 `portal=InGame/WorldPanelTownPortalIcon`, `town=InGame/WorldPanelTownPinIcon`, `kill=InGame/MonsterDanger`(임시), `buy=Common/FourIconBag`, `direction=Common/FourIconArrowSmall`. 원본 방향과 파서 축 순서는 고정 추출기 버전·그림에서 확인한다. 이름이나 시트가 패치에 없으면 패치·누락 경로로 실패한다. `art/2dart/fonts/spoqahansansneo-regular-poe.ttf`만 추출한다(PoE2 Noto 제외).
- [ ] **끝내기:** 자동 — `npm test` GREEN. 소유자 패치 대조 — Task 6과 함께 실제 원본·글꼴 경로 확인 [미검증]. CDN에 없으면 다른 패치로 몰래 대체하지 않는다.

### Task 3: 가이드 파일 8줄·16조건 검사

**목표·의존:** §5.3. A / 없음. 사용자 가이드에는 경고, 배포 가이드에는 오류.

**Files:** `crates/core/src/lib.rs`(`DiagnosticKind`), `crates/core/src/guide/{check,mod}.rs`, `crates/datapack-build/src/check.rs`; `crates/core/tests/{guide_check,guide_sources}.rs`, 새 `crates/datapack-build/tests/guide_limits.rs`. 앱 시작·다시 읽기가 사용하는 `guide::load_guide`의 경고 경로를 확인한다(`app.rs`, `watch.rs`는 읽기만).

**Interfaces:** 새 `DiagnosticKind::PageTooLong`, `MAX_PAGE_GUIDE_LINES: usize = 8`. `read_checked`에서 이 진단을 배포 실패로 처리한다.

- [ ] **RED:** `hidden_boundary_combines_into_nine_lines`는 특정 조건에서만 중간 지역 단계가 숨겨져 9줄인 경우를 만들고 페이지·해당 조건을 식별한다. `eight_lines_are_allowed`는 단계+`sub` 합계 8이면 정상. `user_guide_with_nine_lines_still_loads`는 사용자 입력이 경고와 함께 열림, `pack_check_rejects_nine_guide_lines`는 같은 입력을 제작 도구가 거절함을 확인한다. `cargo test -p exile-core --test guide_check --test guide_sources`, `cargo test -p datapack-build --test guide_limits`.
- [ ] **구현:** 기존 16조건 각각에 `visible_steps(..., None)`과 `page`를 써서 마지막까지 센다. 조건으로 숨은 단계는 경계를 남기지 않는다. 가이드 파일 `sub`는 세되, 패치 경고·구조화 권장 레벨·동적 획득 줄은 세지 않는다. 사용자 사본은 경고, `check`와 `pack`은 초과 페이지와 조건을 알려주고 실패한다.
- [ ] **끝내기:** 자동 — RED 명령 GREEN, 기본 `guide/` 16조합 대조. 한 페이지라도 상한을 넘으면 해당 막·페이지·조건을 보고하고 **소유자가 문장 축소/페이지 경계 중 정하기 전에는 배포 작업을 진행하지 않는다**. 소유자 — 경고만 난 사본·PoB 조건으로 합쳐진 페이지 표시(Task 8) [미검증].

### Task 4: `[ui]` 저장·백틱 키·네 창 토글 대응표

**Review:** per-task — persisted settings, hook input ownership.

**목표·의존:** §5.7–§5.8, §5.15. A / 없음. 설정의 다른 항목을 보존하며 `[ui]`를 저장하고, 백틱은 이름 파싱과 실제 키 매핑을 함께 지원한다. 네 창 토글은 설정과 `build_tables`의 공통 항목(`entries`)에 추가해 기존 키처럼 기본·휠·트리 대응표 모두에 들어간다(§5.15).

**Files:** `crates/core/src/{settings.rs,input/machine.rs,input/bindings.rs}`, `crates/core/Cargo.toml`, 필요 시 `Cargo.lock`; `crates/platform/src/keys.rs`; `crates/core/tests/{settings,input_bindings}.rs`, `crates/platform/tests/{keys,hook_dispatch}.rs`. 이 작업은 앱 창을 고치지 않는다.

**Interfaces:** 새 `Settings.ui: Ui { font_family: String, font_size: u8 }`(빌더 결정: 1씩 바뀌는 물리 px 정수); `DEFAULT_SETTINGS_TOML`의 기본 `Spoqa Han Sans Neo`, `14`, `8..=48`; 새 `save_ui(path: &Path, ui: &Ui) -> Result<(), UiSaveError>`와 `Hotkey::label(&self) -> String`. 새 `Hotkeys` 필드 `toggle_guide`, `toggle_guide_select`, `toggle_settings`, `toggle_debug`는 각각 `Option<Hotkey>`이며 `ActionKey::{ToggleGuide, ToggleGuideSelect, ToggleSettings, ToggleDebug}`에 대응한다. 창 작업은 기존 `ActionPhase::Press`에서만 토글한다.

- [ ] **RED:** `[ui]` 없음/경계 8·48/7·49 오류, 저장 후 두 값만 바뀌고 순서·인라인/독립 주석과 나머지 데이터가 보존됨, 새 파일에 전체 기본 설정과 값이 기록됨, 파일 파싱/읽기 실패 시 기존 바이트가 불변. ``omni = "`"``와 다른 핫키에서 동일 키를 읽고 키캡은 `` ` ``·`Ctrl+F2`·`CapsLock`, VK 매핑은 `0xC0`. `cargo test -p exile-core --test settings`, `cargo test -p exile-platform --test keys`.
- [ ] **RED:** 네 `[hotkeys]` 키가 없거나 `""`이면 바인딩 없음, 다른 키와 섞어 지정해도 빈 항목만 끔. 네 키를 모두 다른 값으로 지정하면 기본 대응표에서 각 키·수정키 조합에 맞는 소비 동작이 나온다. 기존 키와 새 키, 새 키 둘이 같은 키·수정키 조합을 쓰면 `BindingError::Conflict`가 두 설정 이름을 알리고 대응표 생성을 거절한다. `window_toggles_consume_only_in_game_foreground`: 네 동작 각각 전경 첫 누름을 막고 `Press` 한 번, 자동 반복은 추가 누름 동작 없음, 비전경에서 시작한 누름은 그대로 전달하고 동작 없음. `cargo test -p exile-core --test settings --test input_bindings`, `cargo test -p exile-platform --test hook_dispatch`.
- [ ] **구현:** workspace `toml_edit`로 기존 문서의 두 필드만 수정하고 `state::store`의 `save_atomic_bytes` 경로를 재사용한다. NotFound만 기본 문서 생성으로 처리하며 다른 읽기/파싱 오류에는 쓰지 않는다. 외부 편집은 재시작 때 적용; 저장 결과가 실패해도 런타임 적용을 되돌리지 않는다(Task 10). `KeyName`에 `` ` `` = `VK_OEM_3`만 추가하고 현재 기본 omni(`CapsLock`)를 유지한다. 키캡 이름에서 수정키는 `Ctrl+`, `Shift+`, `Alt+`, `Win+` 순이다(빌더 결정).
- [ ] **구현:** `Hotkeys`에서 기존 `universal`의 빈 문자열 해석을 재사용하며 `DEFAULT_SETTINGS_TOML`에도 네 키를 `""`로 둔다. 소유자가 기본값을 정하기 전까지 새 키를 할당하지 않는다. `build_tables`의 공통 `entries`에 네 동작을 `BindingKind::PressRelease` 소비 바인딩으로 넣어, 기존 키처럼 휠·트리 대응표에도 복제되게 한다. 기존 수정키 일치·충돌 검사(`BindingError::Conflict`)를 쓰며, 토글에 `Esc`를 주면 휠 대응표의 `wheel_exit` 삽입에서 충돌로 거절된다(지금 키들과 같음, RED에 포함). 네 키를 모두 설정해도 충돌 기록 용량(`placed` 배열)이 충분해야 한다. 소비한 키의 반복·뗌 처리는 기존 훅 규칙을 유지하고 앱은 `Press`에서만 반응한다.
- [ ] **끝내기:** 자동 — RED 명령 GREEN. 소유자 — 백틱의 실제 배치·키캡과 재실행 후 저장값, 창 단축키 빈 값에서 게임 입력이 그대로 전달됨, 충돌 설정 오류 표시와 전경에서만 새 누름 소비 [미검증].

### Task 5: 맥락별 보정 저장·조회와 구형 호환

**Review:** per-task — migration, persisted files, concurrency.

**목표·의존:** §5.10. A / 없음. 다른 맥락에 저장한 원본을 잃지 않고 그 맥락으로 돌아가면 다시 쓴다.

**Files:** `crates/core/src/state/calibration.rs`, `crates/app/src/{calibration_store,omni,app}.rs`(보정 캐시·조회 경로만); `crates/core/tests/state_store.rs`, `crates/app/tests/calibration_store.rs`. 판정 근거 `crates/core/src/detect.rs::CalibrationEntry::is_valid`.

**Interfaces:** `Calibration.entries: BTreeMap<String, Vec<StoredCalibration>>`, 보정 형식 2(다른 상태 파일 버전 불변). 새 맥락 조회 `TemplateCache::get_for(&self, id: &str, context: &CaptureContext)`는 해당 맥락의 읽을 수 있는 템플릿만 돌려준다.

- [ ] **RED:** `round_trip_context_reuses_its_own_png`(해상도·HDR·DPI·캡처 방식 각각 다른 맥락, 같은 맥락 재저장 후 타 맥락 이미지/항목 보존), `v1_png_survives_first_v2_save`(형식 1은 읽기만 하면 원본 불변, 다른 맥락 추가 저장 뒤 예전 PNG로 다시 일치), 최신 형식/경로 탈출·공유 PNG 비삭제 회귀. `cargo test -p exile-core --test state_store`, `cargo test -p exile-app --test calibration_store`.
- [ ] **구현:** 기존 형식의 단일 엔트리를 한 칸 목록으로 역직렬화하고 이전 PNG 이름을 유지한다. 해상도·HDR·배율·방식 전체가 같은 항목만 교체하고, 저장 PNG 이름은 `{id}-{w}x{h}-{배율×100}-{hdr|sdr}-{방식}`을 식별할 수 있게 한다. 정확한 맥락 비교와 이름 충돌·원자 교체 양쪽을 지키기 위해 필요하면 맥락의 정확한 배율이나 저장 세대를 접미부로 구분한다(빌더 결정). PNG 완성→JSON 교체→참조가 사라진 이전 PNG 정리 순서와 경로 검사·`TemplateStore` 직렬화/오래된 `TemplateRevision` 배제를 지킨다.
- [ ] **끝내기:** 자동 — RED 명령 GREEN, 감지가 현재 맥락 이외의 템플릿을 쓰지 않는다. 소유자 — 같은 게임에서 해상도/HDR/배율 변경·복귀 뒤 재사용(Task 13과 함께) [미검증]; 오래된 맥락 삭제 UI는 만들지 않는다.

### Task 6: PNG 생성·방향·글꼴 포장

**Review:** per-task — asset decoding, persisted pack.

**목표·의존:** §5.5–§5.7. B / 1–3. Tasks 1–2 산출물로 형식 2 팩의 에셋을 완성한다.

**Files:** 새 `crates/datapack-build/src/assets.rs`, `crates/datapack-build/tests/assets.rs`; 기존 `crates/datapack-build/{src/{main,lib,pack}.rs,tests/pack.rs,Cargo.toml}`, 필요 시 `Cargo.lock`.

**Interfaces:** 새 `datapack-build --patch <P> assets`, `assets::run(build_dir: &Path, cfg: &BuildConfig) -> anyhow::Result<()>`; staging 및 팩 상대 경로 `icons/{quest,waypoint,portal,town,area_move,kill,trial,buy,crafting}.png`, `icons/dir_0.png`–`dir_7.png`, `fonts/spoqahansansneo-regular-poe.ttf`. `dir_N`은 위에서 시계방향 N×45°.

- [ ] **RED:** 합성 DDS 첫 밉의 픽셀/채널 대조, 잘못된 형식·staging 누락 오류, 분명한 방향을 가진 합성 그림의 회전과 투명 경계 및 crop, 팩의 17개 PNG·TTF와 `meta.files`가 대응. `cargo test -p datapack-build --test assets --test pack`.
- [ ] **구현:** 시트당 한 번만 해제해 자르고 투명 여백을 다듬고, 방향 원본 각도를 보정해 8개를 미리 돌린다. 필요한 DDS 형식은 원본 헤더로 확정([미확인]: 패치별 실제 코덱); BC1/BC3/BC7 또는 비압축 BGRA가 필요하면 빌드 도구에만 해제 라이브러리를 두고 PNG는 기존 `image` 사용. 지원하지 않는 형식/잘못된 사각형은 오류다. 글꼴 family 이름을 TTF 이름 표에서 확인하고 설계 표기와 다르면 기본값과 선택 기준을 맞춰 기록한다(설계를 벗어나는 이름 변경은 확인 후 적용). 에셋을 staging에서 복사·해시하고 `NOTICE-GGG.txt`에 같은 패치 게임 아이콘·글꼴 추출을 기록한다. `vendor/LICENSE-vendor-data`는 그대로 둔다.
- [ ] **끝내기:** 자동 — RED 명령 GREEN. 팩 빌드 — 소유자와 같은 패치로 `tables → assets → pack → check`, PNG 17개·젬 색·TTF family·고지 대조 [미검증]. 소유자 — 게임 글꼴과 처치 아이콘 실제 표시 [미검증].

### Task 7: 가이드 문장·구매 대상·보상 진행 모델

**Review:** per-task — acquired state updates on navigation.

**목표·의존:** §5.2–§5.5, §5.9. B / 1. 단계나 페이지를 추가하지 않고 단어 단위의 표시 데이터, 구매 이월, 앞서 지나간 페이지의 보상을 계산한다.

**Files:** `crates/core/src/acquire.rs`, `crates/core/src/guide/{placeholder,mod,view}.rs`, 새 `crates/core/src/guide/line_icon.rs`; `crates/app/src/session.rs`(보상 자동 기록); `crates/core/tests/{acquire,guide_view,particle,regex_gen}.rs`, `crates/app/tests/session.rs`.

**Interfaces:** 새 `Span { text: String, kind: SpanKind }`와 `SpanKind::{Plain,Muted,Area,Quest,Npc,Monster,Buy,Key,Gem(GemColor)}`; `render_spans(pieces: &[Piece], refs: &BTreeMap<String, String>, pack: &DataPack) -> Vec<Span>`; `line_icons(step: &Step, pieces: &[Piece]) -> Vec<LineIcon>`와 `LineIcon`의 팩 파일 이름. `BuildPlan::vendor_targets(act)`는 기존 `Vec<GemId>` 형태를 유지하고 공통 대상 계산을 제공한다. 새 `purchase_marker(view: &[VisibleStep<'_>], build: &BuildPlan, areas: &BTreeMap<AreaId, AreaEntry>, act: u8) -> Option<usize>`는 그 막의 구매 줄을 붙일 바로 앞 단계의 뷰 인덱스를 반환한다(빌더 결정: 렌더링 API와 분리). 원래 막은 Task 11이 젬의 `selected`에서 확인한다.

- [ ] **RED:** `typed_names_keep_color_and_particle_is_plain`(없는 자리표시는 원표기 일반색), `explicit_icons_override_first_placeholder`(다중 아이콘·`logout`→마을·몬스터/퀘스트/`➞ {지역}`·빈 칸), `vendor_carry_only_if_sold_in_current_act`(미획득·비Skip, 앞 막 구매만; 현재 막에 팔지 않거나 보상/미상/미래 젬은 제외). `purchase_marker_uses_first_anchor_or_town_fallback`(현재 막/이월 모두에 첫 anchor·첫 마을·첫 페이지 우선순위, 구매 대상 없으면 줄 없음). `forward_move_marks_only_departed_rewards`로 F4 짧게·길게·자동 점프, 도착 페이지 제외·F3 유지·이동 없음 검증. `cargo test -p exile-core --test acquire --test guide_view --test particle --test regex_gen`, `cargo test -p exile-app --test session`.
- [ ] **구현:** `TypedRef`에서 이름만 종류별 span, 조사와 평문은 일반 span; 젬 기본은 `White`. §5.5의 명시 아이콘 우선→첫 참조 몬스터/퀘스트 또는 선두 지역 이동→빈 칸 순서를 지키고 방향은 팩 이름에 매핑한다. 기존 `render`의 실제 소비 경로는 Task 8에서 한 번에 이행한다.
- [ ] **구현:** 대상은 해당 막에 고른 Vendor와, 앞 막 Vendor 중 여기에도 판매 후보가 있는 젬이다. 미구매 목록을 별도로 저장하지 않는다. 구매 대상이 해당 막 젬인지 이월인지와 무관하게, 해당 막의 보이는 상인 anchor(기존 offer/quest 규칙) 중 첫 단계 뒤를 지목한다. anchor가 없으면 그 막의 첫 마을 페이지 끝, 마을도 없으면 첫 페이지 끝이다. 기존 `acquire-anchor` 진단을 유지한다.
- [ ] **구현:** `Session::apply_action`·`apply_log`에서 변경 전 뷰의 출발~도착 직전 페이지 보상을 모아 한 번에 `acquired`·계획·진행 위치·저장 상태를 갱신한다. 되돌아간 자동 이동·F3·목적지 미발견은 기록을 지우거나 더하지 않는다. 보상 단계가 갱신 뒤 숨더라도 기존 진행 복원 동작을 지킨다.
- [ ] **끝내기:** 자동 — RED 명령 GREEN. 소유자 — 미구매 젬 다음 막 안내, 보상 자동 체크와 설정에서 정정(Task 11–12) [미검증].

### Task 8: 공통 테마·게임 글꼴·클릭 통과 가이드

**목표·의존:** §5.1–§5.7, §5.15. C / 4, 6, 7. 모든 창이 재사용할 표현을 만들고 가이드를 내용 높이의 Passive 창으로 전환해 단축키로 여닫는다.

**Files:** `crates/app/src/{app,overlay,session}.rs`, `crates/app/src/ui/{mod,theme,icons,guide_panel}.rs`, 새 `crates/app/src/ui/{fonts,icon_set}.rs`; `crates/core/src/guide/{mod,placeholder}.rs`와 기존 평문 `render` 소비 시험; `crates/app/tests/{icons,session}.rs`, 새 `crates/app/tests/guide_panel.rs`.

**Interfaces:** 새 `Theme` 전역(`font_family`, `font_size`), `Theme::px(base, scale)`, `IconSet::load(pack_dir: &Path)` 및 `image(icon, size)`; 공통 `panel`, `title_row`, `button`(Normal/Primary/Disabled), `selectable`, `checkbox`, `close_button`, `keycap`, `rich_line`. `DisplayedLine`의 본문·하위 줄을 span 목록, 아이콘을 `LineIcon`으로 이행한다(`DisplayedStep`의 진행 정보는 유지). 새 `guide_rect(client: PhysicalRect, saved: Option<PhysicalRect>, content_height: u32) -> PhysicalRect`; 가이드 창 전용 `GuidePanelEvent::ContentHeight(u32)`.

- [ ] **RED:** `missing_asset_does_not_remove_other_icons`, 기본 글꼴 결정(동명 설치 우선으로 등록 불필요/팩 등록 성공/누락·실패 시 `Malgun Gothic`), 150% DPI와 글꼴 변경 후 내용 비례. 보상이 둘이어도 한 단계 줄에 잇고 구매 하나가 anchor 다음에 오되 단계/페이지 수는 그대로, 설정된 실제 키캡에 백틱 포함. 3840×2160에서 폭 640, 왼쪽 x=1600(원점 기준), 아랫변 43px 위; 저장 x·너비·아랫변 유지, 가용 높이보다 큰 내용만 상한, 짧은/긴 문장과 글꼴 변경 시 높이 재계산. `cargo test -p exile-app --test icons --test guide_panel --test session`.
- [ ] **RED:** `hidden_guide_keeps_log_progress`: `ToggleGuide` 누름으로 숨긴 뒤 실제 진행을 일으키는 로그 이벤트를 적용하고, 다음 누름으로 다시 보일 때 진행된 페이지가 표시된다. 뗌에는 다시 열리지 않고, 닫힘은 `app.json`에 쓰지 않아 새 앱 상태에서 가이드가 기본 표시된다. `cargo test -p exile-app --lib app::tests`.
- [ ] **구현:** 시작 때 `TextSystem::all_font_names`를 보고 설치된 동명 글꼴이 없을 때만 팩 TTF를 `TextSystem::add_fonts`로 등록한다. 기본 글꼴 등록/선택과 사용자가 고른 글꼴을 분리한다. `Theme`에는 §5.2의 `#E6E6E6` 일반, `#F2F2F2` NPC, `#FFD23F` 퀘스트, `#E7C06A` 지역, `#FF8A5C` 몬스터, `#D24DFF` 구매, `#999999` 보조, 젬 힘/민첩/지능/무속성 `#E5483A/#4FD04F/#6C9CFF/#E6E6E6`을 둔다.
- [ ] **구현:** 바탕 `#161616` 계열/0.92, 물리 3px 모서리, 1px `#8A8A8A` 테두리(임시). 설정에만 굵은 흰색 `설정` 제목. 클릭 버튼은 무채움 1px `#6A6A6A`; 강조 버튼은 `저장`·`적용`만(임시 `#B2A248`/`#E8E1B7`), 비활성은 흐린 글자·테두리. 설정의 선택 캐릭터·도적·젬 막에는 무채움 강조 테두리·글자, 체크는 채운 강조 사각형. 설정·보정·가이드 선택 창·획득함에만 오른쪽 위 여백 없는 `✕`(물리 18px@14, 무채움/회색, hover 바탕 `#B23A2E`·흰색 글자). 나머지 창에는 제목·`✕`를 붙이지 않는다.
- [ ] **구현:** `Session::displayed`를 span·줄 아이콘 모델로 바꾸고 중복 평문 `render`와 호출자를 이행한다. 보상은 각 단계의 끝에 ` → ` 뒤 젬 색 이름들을 `, `로 이어 붙이고 하위 줄을 더하지 않는다. 일반 `sub`의 평문은 보조색, 참조는 종류별 색을 유지한다. Task 7의 위치 뒤에만 `[구매 아이콘] 젬 구매 [키캡] 길게` 한 줄(구매색/실제 `Hotkey::label`/보조색)을 둔다. 출처·젬 개수·키 별명·장소 안내는 표시하지 않고 `Source::Unknown` 줄은 없다.
- [ ] **구현:** 고정 소스 `elements/img.rs`의 `PathBuf` 이미지 소스 및 `elements/text.rs`의 `StyledText::with_highlights`를 사용한다. 키 span은 별도 키캡으로 조합하고 긴 본문의 줄바꿈은 유지한다. PNG가 없으면 아이콘만 비우고 글자는 그대로; 아이콘 크기는 글자×1.8(14에서 약 26 물리px), 하위 줄은 아이콘 칸만큼 들여쓴다. 벡터 `ui/icons.rs::icon`과 벡터 시험은 제거하되 `tray_rgba`를 남긴다.
- [ ] **구현:** `PatchState::DifferentMinor`의 패치 경고와 본문(건너뛴 단계 흐림, 권장 레벨 `sub` 및 있으면 구조화 레벨의 맨 끝 보조 줄)만 표시한다. 캐릭터·직업·지역 제목·`다음:` 줄, `<` `?` `>`·도움말/범례·스크롤·`▼ 더 있음`·UI `KeyMachine`/타이머를 모두 제거한다. 창으로 제한되기 전 내용 높이를 레이아웃 뒤 재서 물리 px 변경분만 통지하고 `Windows::place` → `request_place`로 보낸다. `on_next_frame`은 표시 완료 보장이 아니며 App 대여 안에서 Win32 호출을 하지 않는다. 가로 가운데·물리 너비 640, 기본 아랫변은 클라이언트 아랫변보다 클라이언트 높이의 2% 위다. 저장 사각형이 있으면 x·너비·아랫변을 사용한다. 높이는 고정 아랫변에서 위로 변화하며 상한은 아랫변~클라이언트 윗변이고 초과분만 아래를 자른다.
- [ ] **구현:** `app.rs`의 게임 연결·전경·이벤트 세대 확인을 거친 훅 이벤트 중 `ActionKey::ToggleGuide`의 `Press`로 표시만 뒤집는다. 실행 중 표시 상태를 기존 게임 전경 조건과 함께 쓰되 로그 읽기와 `Session` 자동 진행은 그대로 둔다. 닫힘은 저장하지 않는다.
- [ ] **끝내기:** 자동 — RED 명령 GREEN. 소유자 — 가이드에서 클릭·일반 휠 통과와 전경 보존, 전역 휠 넘기기에서는 훅이 소비, 높이·고정 아랫변·경험치 막대, 8+구매 1줄·긴 글꼴·아이콘 및 테두리/강조색/처치 아이콘. 게임 전경에서 단축키로 닫고 지역 이동으로 자동 진행한 뒤 다시 열어 진행 위치 확인, 닫은 채 재실행하면 기본 표시 [미검증].

### Task 9: 커서 위 짧은 알림과 고정 선택 알림

**Review:** per-task — destructive copy reset and window lifetime.

**목표·의존:** §5.1, §5.13, §6. D / 5, 8. 일반 메시지와 사용자 사본 선택을 다른 창·수명으로 나눈다.

**Files:** `crates/app/src/{session,app,watch,slots,omni,calibration_store}.rs` 및 `UiNotice` 실제 생성부·시험 전체; `crates/app/src/ui/{mod,toast}.rs`; 새 `crates/app/tests/notices.rs`. 커서 조회 `crates/platform/src/mouse_pos.rs::cursor_physical` 재사용.

**Interfaces:** `UiNotice`에 새 `NoticeLevel::{Info,Error}`(생성자가 지정); `NoticeAction::{ResetCopy,KeepCopy}` 보존. 버튼 없는 알림의 생성 시 커서 물리 좌표와 진행 시간은 표시 소유자에 둔다.

- [ ] **RED:** `notice_ttl_starts_when_first_visible`(게임 비전경 대기로는 수명이 줄지 않음, 안내 2초/오류 4초), `same_key_replaces_without_extending_other_notice`(다른 알림은 새것이 위), 절대 커서 좌표·클라이언트 안쪽 제한, 두 선택지가 각각 대상 알림만 끝내고 사본 기본 복원/유지 결과가 다름. `cargo test -p exile-app --test notices` 및 관련 가이드 사본 단위 시험.
- [ ] **구현:** 짧은 알림은 `Passive`, 생성 순간의 커서 x에 왼쪽 끝·아랫변은 커서 8px 위, 클라이언트 안으로 밀고 커서를 추적하지 않는다. 검은 공통 바탕·1px 테두리·본문 한 줄(최대 폭 480 물리px부터 줄바꿈), 오류 글자 `#F2C2B8`, 버튼·제목·`✕` 없음. 같은 key 재발행은 교체 후 시간 재시작, 다른 key는 위로 쌓는다.
- [ ] **구현:** 선택 알림은 Interactive, 클라이언트 오른쪽·위에서 높이 22%의 고정 위치에서 위부터 개별 상자를 실제 내용 높이로 쌓고 선택 전에는 만료시키지 않는다. `기본으로 되돌리기`/`사본 유지` 모두 Normal 버튼, `✕` 없음. 기존 사본 보호·재판정 경로는 유지한다. 오른쪽 아래 고정 `ToastView` 창, 스크롤·일괄 `닫기`, 옛 `toast` 위치 읽기를 제거한다.
- [ ] **끝내기:** 자동 — RED 명령 GREEN. 소유자 — 실제 커서 위/클릭 통과/안내 2초·오류 4초와 선택 알림 위치·두 버튼·전경 보존 [미검증].

### Task 10: 일반 설정 창·한 줄 IME 입력·토글

**Review:** per-task — activation exception, asynchronous settings writes.

**목표·의존:** §5.1, §5.7, §5.15. E / 4, 9. 트레이와 단축키에서 같은 일반 설정 창을 열고, 글꼴·크기를 바꾸면 열려 있는 창과 저장에 바로 반영한다.

**Files:** 새 `crates/app/src/ui/{settings_window,text_input}.rs`, `crates/app/tests/{settings_window,text_input}.rs`; `crates/app/src/{app,tray,overlay}.rs`, `crates/app/src/ui/mod.rs`, `crates/platform/src/window.rs`(설정 전용 함수). 캐릭터 항목 및 기존 `OpenSlots` 제거는 Task 12.

**Interfaces:** 새 `SettingsWindow`, `SettingsEvent::{Changed(Ui), Close}`, `TextInput`(한 줄 편집/조합/확정); 새 `platform::window::show_settings_window(hwnd: Hwnd)`(반환 오류는 호출자 처리, 여기서만 일반 창 표시·활성화).

- [ ] **RED:** `utf16_composition_roundtrips_with_korean_and_surrogates`, `enter_during_composition_does_not_apply_a_partial_font`, 유효한 이름 Enter/적용·목록 선택, 잘못된 글꼴은 변경 없이 오류 표시, 크기 +/- 경계, 연속 변경 저장의 마지막 값과 저장 실패 후에도 적용값 유지. `cargo test -p exile-app --test settings_window --test text_input`와 Task 4 저장 시험.
- [ ] **RED:** `active_settings_closes_on_its_own_hotkey`: 게임 전경에서 `ToggleSettings` 누름으로 열고, 게임이 전경을 잃어 훅 동작이 없어도 활성 설정 창에서 같은 키와 수정키로 닫는다. 빈 설정·다른 키/수정키·비활성 창에서는 로컬 닫기 없음, 닫을 때 게임 활성화 요청 없음. 열려 있는 설정 창에서 게임으로 전경을 옮긴 뒤 훅 누름으로 다시 닫히는 것도 확인한다. `cargo test -p exile-app --test settings_window`, `cargo test -p exile-app --lib app::tests`.
- [ ] **구현:** `WindowKind::Normal`로 열어 게임 클라이언트 가운데, 게임 없으면 주 모니터 가운데에 둔다. Task 12의 초안 크기(물리 1200×860, 가용 영역으로 제한)를 쓴다. 비활성/툴창 스타일을 적용하지 않고 `open_overlay`나 게임 표시 조건에 넣지 않는다. 고정 Windows 백엔드는 `show: false`일 때 초기 사각형 적용을 미루므로, 물리 사각형을 배치 경로로 적용한 뒤 App 대여 밖에서 HWND를 설정 전용 Win32 함수에 넘겨 표시·활성화한다. 작업 표시줄 아이콘을 유지하고 닫혀도 트레이는 남으며 게임 활성화를 요청하지 않는다. `clippy.toml`의 두 금지는 그대로다.
- [ ] **구현:** `app.rs`의 게임 전경·이벤트 세대 확인을 거친 `ActionKey::ToggleSettings` 누름에서 열려 있으면 닫고, 없으면 트레이 `설정`과 같은 열기 경로를 쓴다. 활성 설정 창 자체는 `[hotkeys].toggle_settings`가 있고 키·수정키가 일치할 때 GPUI의 첫 키 누름을 받아 `✕`와 같은 `SettingsEvent::Close`를 보낸다. 설정 창 내부 포커스 위치와 무관하게 적용하며 게임 훅의 전경 예외는 만들지 않는다.
- [ ] **구현:** 고정 `src/input.rs::EntityInputHandler`/`examples/input.rs`의 `FocusHandle`, paint의 `Window::handle_input`과 `ElementInputHandler`를 참고해 한 줄 입력과 UTF-16↔UTF-8 선택·조합·삭제·확정/취소를 처리한다. 키 누름을 문자로 이어 붙이지 않는다. 설정 내부 포커스만 설정한다.
- [ ] **구현:** 설정 제목·`✕`와 `화면` 항목, 이름 입력/Enter/`적용`, 정렬·중복 제거한 글꼴 이름과 각 글꼴로 `가나다 Abc`를 그리는 휠 스크롤 목록. 줄 클릭은 이름을 입력 칸에 채우고 즉시 적용. 없는 이름이면 적용하지 않고 해당 항목 아래 오류색 `설치되지 않은 글꼴`. 글자 크기는 `−`·값·`+` 각 1씩, 8~48. `Theme` 전역 갱신과 `App::refresh_windows`로 다시 그려 가이드 높이도 재측정한다. `[ui]` 저장은 백그라운드에서 직렬 처리하고 저장 실패는 해당 항목 아래 오류색 한 줄(짧은 알림 아님), 적용한 값은 실행 중 유지한다. 외부에서 지정한 미설치 이름 렌더 결과를 README로 남긴다([미확인], 앱은 중단되지 않아야 함).
- [ ] **끝내기:** 자동 — RED 명령 GREEN. 소유자 — 게임 없는 실행/트레이 재열기·포커스·작업 표시줄, 게임 전경에서 단축키로 열고 활성 설정 창에서 같은 키로 닫되 게임 자동 활성화 없음, Windows 한글 IME 조합/확정/취소·후보 위치·글꼴 목록 휠, 즉시 반영과 재실행, 설치/팩/대체 글꼴 [미검증].

### Task 11: 바로 붙여넣기·획득함 팝업과 숫자 훅

**Review:** per-task — hook input ownership, asynchronous paste, persisted popup state.

**목표·의존:** §5.1, §5.9, §5.15, §6. F / 4, 7, 9, 10. 정규식 *생성*은 남기고 메뉴를 제거하며, 성공한 구매 붙여넣기에만 그 젬을 확인할 팝업을 띄운다.

**Files:** `crates/app/src/{app,omni,paste,session}.rs`, `crates/app/src/ui/mod.rs`, 새 `crates/app/src/ui/acquire_popup.rs`; 삭제 `crates/app/{src/ui,tests}/regex_menu.rs`; `crates/core/src/state/app_state.rs`, `crates/platform/src/hook/{mod,dispatch,thread}.rs`; 새 `crates/app/tests/acquire_popup.rs`, 기존 `crates/app/tests/{paste,session}.rs`, `crates/platform/tests/{hook_dispatch,hook_thread,hook_wheel}.rs`.

**Interfaces:** Task 7의 `BuildPlan::vendor_targets` 결과, `vendor_regex`·`PasteState::pick_generated` 사용. 앱의 새 팝업 상태는 실제 붙여넣은 요청의 대상(젬 ID와 원래 선택 막)·표시 막·슬롯 세대 스냅샷을 소유한다. 새 훅 계약 `HookHandle::set_acquire_digits(count: u8, generation: u64)`와 `HookEvent::AcquireDigit { row: u8, generation: u64 }`(row 1 기반).

- [ ] **RED:** 대상 없음 → 알림만, 성공 후 1막 전부 미획득/2막부터 전부 획득, 실패·낡은 성공은 미변경. `auto_check_keeps_its_wheel_snapshot`, `stale_completion_does_not_mark_acquired`; 클릭·숫자의 같은 행 토글; 팝업은 유효 윗줄 1–9만 가로챔(배경/닫힘/행 없음/수정키/NumPad는 기존 판정으로 넘김, 길게 반복은 토글 한 번, 이미 소비한 키 상태를 release 때 정리); 10번째 이후 마우스만, 스크롤 전후 번호 불변. 과대 높이는 클라이언트 높이−16 물리px; `wheel_passes_only_over_overflowing_popup`(넘치는 팝업 위만 통과, 바깥·넘치지 않을 때는 기존 문자열 넘기기). 닫기/다음 붙여넣기/지역 이동, 드래그 제한·놓은 뒤 저장·다음 표시 복원과 오래된 세대 입력 무시. `cargo test -p exile-app --test acquire_popup --test paste --test session`, `cargo test -p exile-platform --test hook_dispatch --test hook_thread --test hook_wheel`.
- [ ] **RED:** `acquire_digit_takes_precedence_over_window_toggle`: 같은 윗줄 숫자에 Task 4의 창 토글을 설정해도 게임 전경에서 보이는 팝업의 유효 행만 토글되고 창 토글 동작은 나오지 않는다. 기본 모드에서 팝업이 닫혔거나 그 행이 없으면 같은 키는 창 토글로 간다. `cargo test -p exile-platform --test hook_thread`.
- [ ] **구현:** 마을·은신처·도서관 omni 길게는 메뉴 대신 현재 표시 막 대상의 첫 문자열을 즉시 기존 `Ctrl+F`, Delete, `Ctrl+V`(Enter 없음)로 보낸다. 여러 문자열은 그 요청의 불변 스냅샷으로 기존 휠 세션을 유지하고, 대상 없으면 `이 막에서 살 젬이 없습니다` 안내만 표시. 전경·슬롯·요청 세대를 검증해 성공 직후 열고 2막 이상만 일괄 기록한다. 자기 초기/토글 갱신이 활성 팝업·구매 휠을 지우지 않게 하되 실제 슬롯 전환·낡은 요청을 허용하지 않는다.
- [ ] **구현:** Interactive 창에는 제목·안내 없이 `✕`와 보조색 번호(1–9) → 강조 체크 상자 → 젬 색 이름. 이월은 구분선 밑에 두고 ` · N막`을 보조색으로 붙인다. 줄과 훅의 토글 모두 같은 획득함·저장 동작을 쓴다. `✕`·다음 붙여넣기(휠을 포함)·지역 이동에 닫고, 전경 상실에는 숨기고 훅 상태를 해제한다. 훅에서 기존 게임 전경과 표시 상태를 함께 판정하고 가로챈 키를 넘기지 않는다(채팅도 동일). 훅 콜백은 비차단·무할당을 유지하고 stale 숫자 이벤트는 팝업 세대로 배제한다.
- [ ] **구현:** 훅에서 유효한 획득함 팝업 숫자 입력을 §5.15 창 토글 대응표보다 먼저 판정한다. 팝업이 가져간 키는 반복이나 뗌 때도 같은 토글 동작을 만들지 않는다. 팝업이 가져가지 않는 숫자는 기존 대응표로 넘긴다.
- [ ] **구현:** 팝업 높이는 내용에 맞추되 클라이언트 높이를 넘으면 위아래 8 물리px씩을 뺀 높이로 줄이고 젬 목록만 휠 스크롤한다. 번호와 키는 절대 목록 순서다. 목록이 넘칠 때만 `handle_mouse`가 최신 팝업 물리 사각형과 커서 좌표를 대조해 팝업 위 휠을 통과시킨다. 그 밖에서는 기존 구매 문자열 넘기기를 유지한다. 닫기·숨기기 때 사각형 예외도 해제한다. 비활성 창의 실제 휠 수신은 Windows 설정과 함께 확인한다([미확인]).
- [ ] **구현:** 줄·번호·`✕`가 아닌 빈 곳에서만 끌기 시작. 커서 물리 좌표의 시작점 차이로 클라이언트 안에 제한하고 이동은 `request_place`, 놓을 때만 `AppState.window_rects["acquire_popup"]` 저장. 초기 위치는 가로 가운데·위에서 15%, 저장 위치는 재사용하되 새 클라이언트 경계에 맞춘다. 고정 `gpui_windows/src/events.rs`에는 마우스 down/up의 `SetCapture`/`ReleaseCapture` 호출이 있지만 비활성 창의 창 밖 이벤트 전달은 [미확인]이다. 구현 시 실기 확인하며 필요하면 `platform` 경계에서 전경을 바꾸지 않는 드래그 입력 경로로 해결한다.
- [ ] **끝내기:** 자동 — RED 명령 GREEN, 옛 정규식 메뉴 창·이벤트·시험과 `regex_menu` 위치 사용 제거. 소유자 — 바로 붙여넣기/문자열 넘기기·넘치는 목록 스크롤·숫자/마우스·실수로 2막 자동 체크 후 정정·창 밖 드래그 복귀와 위치 재실행·지역 이동·전경 보존, 같은 숫자를 창 토글로 지정했을 때 팝업 행 우선 [미검증].

### Task 12: 설정의 캐릭터 항목·가이드 선택 창·트리 선택

**Review:** per-task — destructive deletion, persisted slot, import lifetime.

**목표·의존:** §5.1, §5.7, §5.11, §5.15, §6. G / 4, 7, 10, 11. 슬롯 화면을 교체하고 내부 상태 이름과 번호를 유지한다. 가이드 선택 창은 기존 진입 경로에 더해 단축키로 여닫는다.

**Files:** `crates/core/src/state/{slot,mod,app_state}.rs`, `crates/app/src/{slots,session,app,omni,tray}.rs`, `crates/app/src/ui/{mod,settings_window,search_menu}.rs`; 새 `crates/app/src/ui/{character_settings,guide_select}.rs`, `crates/app/tests/{character_settings,guide_select}.rs`; 제거 `crates/app/{src/ui,tests}/slot_screen.rs`; 기존 `crates/core/tests/{slot_choices,state_store}.rs`, `crates/app/tests/{slots,session,search_menu}.rs`.

**Interfaces:** `SlotState.tree_selection: Vec<bool>`; 새 `initial_tree_selection(pob: &Pob) -> Vec<bool>`, `validate_tree_selection(selection: &[bool], pob: &Pob) -> Result<(), String>`; `Session`에 트리 토글 편집 경로. 설정 창의 `캐릭터` 항목과 가이드 선택 창의 이벤트는 기존 `ImportTarget`과 슬롯 번호를 전달하고 저장·HTTP 요청 토큰은 기존 슬롯 경계에서 처리한다.

- [ ] **RED:** 비순차 ID의 9세트·9트리 문서 순서와 가져오기/교체 시 전부 true, 이전 파일의 tree 필드 없음에서 모두 true/기존 스킬 벡터 보존, 명시한 배열 길이 오류는 트리만 중단(스킬 안내 유지), 전부 false 유지. `stale_delete_never_removes_a_slot`(이탈 후 되돌아와 놓기·창 비활성·다른 캐릭터 선택·500ms 미만), 유효한 왼쪽 500ms 누름+안에서 뗌만 1회. 해안 첫/연속 진입 및 해안 omni 토글·타 지역 검색, 지역 이동에서 가이드 선택 창 유지, 빈 번호/선택/최초 빈 번호 가져오기와 오래된 PoB 결과 무효화. `cargo test -p exile-core --test slot_choices --test state_store`, `cargo test -p exile-app --test slots --test session --test search_menu --test character_settings --test guide_select`.
- [ ] **RED:** `toggle_guide_select_uses_the_same_window_as_existing_entries`: 해안 밖 게임 전경에서도 `ToggleGuideSelect` 누름으로 열고 다시 누르면 닫힌다(뗌에는 유지). 해안 진입·omni-key·전체 목록의 `가이드 선택`으로 먼저 열어도 같은 토글로 닫히며 설정 창의 `캐릭터` 항목은 열지 않는다. `cargo test -p exile-app --lib app::tests`.
- [ ] **구현:** 슬롯 형식 번호 유지. 읽기에서 *필드 없음*과 *명시된 잘못된 길이*를 구분하여 저장 PoB 재해석 시 전자만 트리 수만큼 채운다(이전 파일의 read만으로 쓰지 않음). 새 PoB 세트·트리는 문서 순서로 모두 체크하고 `activeSkillSet`·`activeSpec`를 초기 선택 또는 경고에 쓰지 않는다. 세트는 기존 젬 계획, 트리는 저장까지만 담당(Phase 5 Q/E 소비). 길이 오류는 트리 내용·원문을 지우지 않고 해당 계획만 중단한다.
- [ ] **구현:** 알림 영역 `슬롯`은 `설정`만 남긴다. 설정 왼쪽 항목 `캐릭터`/`화면`, 캐릭터 안 왼쪽 PoB 추가/교체·캐릭터·조건·스킬 세트/트리, 오른쪽 젬(이 열만 스크롤), 물리 1200×860 초안. 캐릭터 목록/조건 사이 전체 폭 1px 선, 두 선택 목록 나란히(이름 짝짓기 없음). `(현재)` 없이 선택 캐릭터·도적·젬 막 강조; 젬은 보상/구매 아이콘+젬 색 이름+보조색 획득처(색 마름모 없음), 획득함 토글로 정정을 지원하고 Wiki 고지는 뺀다. 캐릭터 항목의 가져오기 오류는 창 안 해당 항목 아래에 표시한다. 배치 확정은 게임 점검·Phase 6에서 한다.
- [ ] **구현:** `SlotSummary::can_delete`인 줄 끝 `삭제` 버튼에 왼쪽 500ms 누름 진행 채움을 그린다. 누른 버튼 안에서 뗄 때만 삭제하며, 시간 미달·포인터 이탈·설정 창 비활성화·슬롯 변경은 취소한다. 고정 GPUI의 `Window::is_window_active`와 실제 버튼 경계로 판단하고 hover false를 이탈 보증으로 쓰지 않는다. 오른쪽 누름 숨은 동작·삭제 안내 줄을 제거한다. 저장·삭제 직렬 순서와 PoB 슬롯/요청 세대 보호를 유지한다.
- [ ] **구현:** 가이드 선택 창은 Interactive이며 `✕`, 번호·직업·막(빈 번호 제외, 현재 줄은 강조 테두리), `PoB 가져오기`만 둔다. 고르면 바꾸고 닫음, 가져오기는 첫 빈 번호 사용. `MenuRequest::All` 하단 `화면 보정` 위의 `가이드 선택`, 마지막 실제 지역이 `1_1_1`인 Immediate omni(검색/감지보다 먼저, 열기/닫기), 새 해안 log 진입으로 연다. 직전 지역 진입도 `1_1_1`이면 다시 열지 않고 일반 지역 이동에도 자동으로 닫지 않는다. `✕`·해안 omni·캐릭터 고르기로 닫고 게임 비전경에는 숨긴다. `app.rs`에서 전경·세대 확인을 거친 `ActionKey::ToggleGuideSelect` 누름도 같은 창을 여닫는다. 해안 Phase 5 트리 입력 우선순위는 이번에 정하지 않는다.
- [ ] **끝내기:** 자동 — RED 명령과 새 캐릭터 시험 GREEN, 옛 슬롯 화면·위치 키 `slot`과 현 활성 id 초기화 규칙 제거. `app.json`의 낡은 `toast`·`slot`·`regex_menu` 키는 무시하며 새 창 중 `acquire_popup`만 저장한다. 소유자 — 실게임 해안/연속 진입·전경·PoB·캐릭터 선택, 해안 밖 단축키 토글과 전체 검색 목록 `가이드 선택`, 설정 두 열·취소되는 삭제·젬 체크 정정·세트와 트리 저장 [미검증].

### Task 13: 검색 목록과 대상 우선 보정

**목표·의존:** §5.1, §5.10, §5.12. H / 5, 12. 검색 목록과 같은 곳에서 보정 대상을 정하고, 대상을 고른 뒤에만 이미지를 잡는다.

**Files:** `crates/app/src/{app,omni}.rs`, `crates/app/src/ui/{search_menu,calibrate}.rs`, `crates/app/tests/{search_menu,calibrate}.rs`; 기존 `crates/core/src/search_strings.rs`의 `detect_lists`·`Entry::enabled`·`PASSIVE_TREE_ID` 사용.

**Interfaces:** `MenuRequest`에 새 보정 대상 목록 분기, `SearchMenuEvent`에 새 대상 ID 선택, `CalibrateView`에는 선택된 대상/캡처 세대를 넘긴다. 새 `outside_mask(bounds: PhysicalRect, selected: Option<PhysicalRect>) -> Vec<PhysicalRect>`는 최대 네 사각형.

- [ ] **RED:** 한 항목만 비거나 목록 전부가 빈 경우에 보이는 행·머리글 및 클릭 대상이 일치; 전체 목록 하단 `가이드 선택`/`화면 보정`의 경로 구분, 높이가 행/구분선 수에 맞고 480 제한. 보정 대상은 활성 검색 결과와 무관하게 감지 목록과 패시브 트리이며, 현재 맥락 일치/불일치·파일 없음의 `필요` 상태를 구분한다. 캡처 전에 대상 선택, 낡은 대상의 늦은 캡처가 화면을 열지 않음; 전체/역방향 선택/경계에서 마스크 네 면이 선택 영역을 가리지 않고 `CalibrateState::template`의 저장 픽셀에는 막이 없음. `cargo test -p exile-app --test search_menu --test calibrate --test calibration_store`.
- [ ] **구현:** SearchMenu는 제목·`✕` 없이 커서 이탈에 닫힌다(창 전체 물리 사각형 판정, 요소 `on_hover(false)`에 의존하지 않음). 폭 360 물리px, 내용 높이 최대 480 그 이후 스크롤. 비활성인 `strings = [""]` 등을 걸러도 원래 항목 ID/인덱스에 동작을 연결한다. 빈 목록 머리글 숨김, 전체 머리글은 작은 보조색 비클릭, 클릭 줄은 본문색/hover 강조색 글자·테두리. 감지된 빈 목록 안내는 유지한다. 전체 목록 아래 구분선 다음 `가이드 선택`과 `화면 보정`.
- [ ] **구현:** `화면 보정`은 같은 메뉴 위치에 감지 목록과 기존 `패시브 트리` 대상(`PASSIVE_TREE_ID`)을 보이고, 현재 `CaptureContext`에서 유효한 템플릿이 없는 항목에 오류색 `필요`를 붙인다. 기존 트레이 보정 진입도 대상을 생략하고 캡처하지 않게 같은 선택 경로를 이용한다(빌더 결정: 진입 경로 재사용). 대상을 골라야 캡처하며 현재 연결·전경·대상 세대를 확인한 뒤 고정 화면을 연다. 캡처 이미지 위 55% 검정(선택 전 전체; 선택 중/후 선택 밖 네 사각형), 영역은 강조색 테두리. 화면은 `CursorStyle::Crosshair`(고정 `platform.rs`), 오른쪽 위 조작 창은 화살표.
- [ ] **구현:** 조작 창에 대상 굵은 흰 글자, 보조색 `영역을 끌어 고르세요`, 선택된 영역이 있을 때만 활성 `저장`, 모서리 `✕`만. 목록과 아래쪽 `취소`는 지운다. 원본에서만 자르고 Task 5로 저장한다. 캡처와 UI 물리 대응·BGRA 규칙을 유지하고 창 갱신 중에는 `App::drop_image`에 현재 창을 넘겨 아틀라스를 비운다(GPUI 가이드 §4.10). 현재 흐름은 게임 점검과 Phase 6에서 다시 본다.
- [ ] **끝내기:** 자동 — RED 명령 GREEN. 소유자 — 커서 이탈/빈 목록·내용 높이·스크롤/보정 먼저 선택·필요/십자/55% 음영·원본 저장/맥락 변경·복귀와 Phase 2B 점검 [미검증].

### Task 14: 디버그 네 묶음·키 이름·시각·토글

**목표·의존:** §5.1, §5.14–§5.15. I / 4, 11, 13. 진단 값과 표시를 분리해 항목 하나를 더할 때 입력 하나와 줄 하나만 더하게 한다. 트레이와 단축키가 같은 패널 상태를 바꾼다.

**Files:** `crates/app/src/{app,omni}.rs`, `crates/app/src/ui/{mod,debug_panel}.rs`; 새 `crates/app/src/ui/debug_sections.rs`, `crates/app/tests/debug_sections.rs`; `crates/platform/src/{keys,log_reader}.rs`, `crates/core/src/log/parse.rs`; 기존 `crates/{core/tests/log_parse,platform/tests/{keys,log_reader}}.rs`.

**Interfaces:** 새 `debug_sections(&DebugInputs) -> Vec<DebugSection>`와 `DebugRow { label, value, tone }`(보통/정상/오류), 같은 입력에서 최근 입력 열/줄을 만드는 표시 모델; 새 `input_key_name(index: u16) -> String`(platform). `LogMessage`에 원문 없이 로그 시각을 전달한다.

- [ ] **RED:** 4묶음·상태값 정상/오류·없음, 최신 20행·동작/막음, 32bit tick 되감기·자정 밀리초 환산, 확장 비트와 스캔 코드에서 키 이름 구성 및 실패 시 hex, 이벤트가 아닌 합성 로그 줄도 유효 시각 전달(원문 미기록), 최신 완료된 감지 결과·맥락과 stale 결과 제외. `cargo test -p exile-app --test debug_sections`, `cargo test -p exile-core --test log_parse`, `cargo test -p exile-platform --test keys --test log_reader`.
- [ ] **RED:** `toggle_debug_shares_tray_state`: 트레이로 켜면 단축키 누름으로 꺼지고, 단축키로 켜면 트레이로 꺼진다. 패널 표시와 훅의 디버그 기록 켜짐 상태가 함께 바뀌고 뗌은 둘 다 바꾸지 않는다. `cargo test -p exile-app --lib app::tests`.
- [ ] **구현:** 상태(첫 줄 `키 입력 감시` ● 연결됨 초록/실패·오류 N, 다음 `놓친 입력` N개와 `overflow` 오류색; 게임 전경·로그 읽기·강제 다시 그리기·입력 모드/마우스 감시·omni 방식), 화면·감지(마지막 `CaptureContext`: 물리 크기·DPI%·SDR/HDR·방식; 감지 시각·목록/실패/보정 필요 목록/캡처 오류), 진행(지역·표시/최대 단계·목표 지역·경로 밖·마지막 로그 줄 시각), 최근 입력(시각/키/누름·뗌/막음/동작). `StatsSnapshot::wheel_active`·`mouse_hook_installed`와 현재 `OmniProfile`를 재사용한다. 재연결 횟수는 숨기되 동작은 그대로, 마지막 키 시각·팩/패치·캐릭터 이름은 넣지 않는다.
- [ ] **구현:** `hook::tick_ms`와 같은 기준의 `now_tick.wrapping_sub(record.time)`을 지금 시각에서 빼 로컬 `HH:MM:SS.mmm`. 키 이름은 `platform`의 `GetKeyNameTextW`(스캔 코드 16–23, 확장 비트 24)로 구하고 없으면 `0x3A`처럼 기록 색인을 사용한다. 조회/시각 변환을 훅 콜백에서 하지 않는다. 캡처 결과가 실제 반영될 때 감지 시각·결과를 기록하고, 로그 읽기에서는 마지막으로 읽은 줄의 게임 로그 시각만 파싱·전달한다(앱 수신 시각으로 바꾸거나 로그 원문·경로·캐릭터·채팅 노출 금지).
- [ ] **구현:** `DebugPanel`은 GPUI 없는 결과만 두 열(이름 보조색/값 고정폭)·구분선·최근 입력 표로 그린다. 참/값 없음은 `예`/`—`, 동작은 `Some(...)` 없이 읽을 수 있게 표시. 제목·`✕`·스크롤이 없는 Passive 창과 내용 맞춤 높이; 기존 재감시·로그 읽기 작업은 바꾸지 않는다. 등록/플러그인 계층을 만들지 않는다.
- [ ] **구현:** `app.rs`에서 전경·세대 확인을 거친 `ActionKey::ToggleDebug` 누름과 기존 트레이 `TrayCommand::ToggleDebug`를 같은 표시 상태 변경 경로에 연결한다. 둘 다 기존 훅의 디버그 기록 설정도 함께 바꾼다.
- [ ] **끝내기:** 자동 — RED 명령 GREEN. 소유자 — 네 묶음, 실제 키 이름·로컬 시각/게임 로그 시각, 감지 결과·맥락, 화면에 개인정보 노출 없음과 클릭 통과, 게임 전경에서 단축키와 트레이 메뉴를 번갈아 써도 같은 패널이 켜지고 꺼짐 [미검증].

### Task 15: 기존 설계·README·게임 점검표와 전체 검사

**목표·의존:** §5.15, §6–§7. J / 14. Phase 5 전에 구현 증거와 소유자 미검증 항목을 분리해 인계한다.

**Files:** `docs/designs/exile-gpui.md`, `docs/ingame-checklist.md`, `README.md`, `docs/gpui-guide.md`(변경된 창·입력 정책, 코드 지도·검증 범위). 개편 설계와 참조 원본은 바꾸지 않는다.

- [ ] **문서 검사부터:** §6의 변경 목록을 체크리스트 삼아 현재 문서의 남은 옛 창/정책/locators와 README·점검표 누락을 적는다. 문구 고정 단위 시험을 만들지 않고 바꾼 뒤 링크·절과 구현 계약을 대조한다.
- [ ] **기존 설계:** §0 결정 기록, §2.3–2.4 팩/고지, §3.1–3.2·3.5·3.8 가이드/PoB/진행, §4 상태·설정 예외/형식·위치 키·트리 선택과 네 `[hotkeys]` 키, §5 로그와 §6.1–6.4 입력/디버그(기본 대응표·충돌·숫자 우선 포함), §7.1 분기·§8 감지/보정, §9.1·9.3 PoB/Phase 5 트리, §10.1–10.2 창 목록/정책과 설정 창 자체 닫기, §12 정규식, Non-Goals·§13 Phase 구성 및 G11/CUJ 4·8, §6이 지정한 파일 항목(14·27·30·35·38·51–53·55·57–61·63·75)을 동기화한다. 공식 진행 순서에 Phase 4→**UI 개편**→Phase 5와 §7 관문을 넣는다.
- [ ] **사용 문서:** README `데이터 출처`에 Path of Exile Wiki 상인 판매·CC BY-NC-SA 3.0과 `vendor/LICENSE-vendor-data`, 게임 그림/글꼴·`NOTICE-GGG.txt`를 적는다. `[ui]`, 기본/설치 우선/대체, 직접 적은 미설치 글꼴 관찰값, 새 가이드·구매·보정·가이드 선택·디버그와 확인하지 못한 항목을 구분한다. `[hotkeys]`의 네 키(`toggle_guide`, `toggle_guide_select`, `toggle_settings`, `toggle_debug`), 빈 기본값(끔)과 변경 후 재시작, 충돌, 게임 전경 소비·획득함 숫자 우선, 활성 설정 창에서 같은 키로 닫기, 가이드 닫힘 미저장과 디버그 트레이 공유를 설명한다. GPUI 가이드에는 고정 SHA API 사실·실환경 검증 범위 및 설정 창 전용 예외, 입력과 삭제한 창/코드 지도를 맞춘다.
- [ ] **점검표:** `UI 개편` 절에 Tasks 1–14의 소유자 항목과 §7의 가이드, 구매/획득함, 검색/보정, 캐릭터, 설정/IME, 알림/디버그, 네 창 토글·활성 설정 창 직접 닫기를 묶고 모두 [미검증]에서 시작한다. 이어 Phase 2B 필수 6단계·Phase 3 필수 4단계를 새 UI로 확인하는 링크를 둔다. 에이전트 정적 대조·자동 검사·소유자 보고를 혼용하지 않는다.
- [ ] **끝내기:** 자동 — Z: 여유 공간 확인(`target/` 수십 GB) 후 `cargo build --workspace`, `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --all --check`; 실행 결과와 실패 명을 기록하고 기존 HDR 실패를 무시/통과 처리하지 않는다. 소유자 — 아래 게임 단계와 미확인 항목 기록 없이는 Phase 통과로 판정하지 않는다.

---

## 실행 후 소유자 단계

1. [미검증] 소유자 게임과 같은 패치 `<P>`로 `tools/extract`에서 `npm run tables -- --patch <P>`와 `npm run assets -- --patch <P>`; 저장소 루트에서 `cargo run -p datapack-build -- --patch <P> tables` → `assets` → (필요 시 기존 판매 자료 절차 `wiki`) → `pack`; `cargo run -p datapack-build -- check --pack <완성 팩 경로>`. `icons/` PNG 17개(9+8), `game/gems.json` 색, `fonts/` 게임 글꼴과 family, 두 출처 고지를 확인한다. CDN에 지난 패치 그림 번들이 없을 수 있다.
2. [미검증] [게임 안 점검표](../ingame-checklist.md)의 `UI 개편` 절과 Phase 2B 필수 6단계·Phase 3 필수 4단계. 패치/해상도/HDR/배율과 결과를 기록하고 9줄 가이드·경험치 막대와 기본 아랫변 2%, 처치 아이콘·테두리·강조색, 보정 대상 선택 흐름과 설정 캐릭터 초안 배치를 소유자가 실제 화면으로 판정한다. 네 창 단축키를 지정해 각각 토글하고, 활성 설정 창에서도 같은 키로 닫고 게임이 다시 활성화되지 않는지 본다.
3. [미확인] 비활성 팝업에서 창 밖 드래그의 실제 캡처/마우스 이벤트와 Windows 설정별 비활성 창 휠 수신, 원본 DDS 코덱·화살표 방향 및 TTF 내부 family, DirectWrite 동명 이중 등록 시 선택(제품은 한쪽만 사용), 외부 설정의 미설치 글꼴 렌더는 정적 API 확인과 별개다. Windows의 새 일반 창 활성화/IME·전경 보존도 자동 시험으로 판정하지 않는다.

## 설계 → 작업 대응표

| 설계 | 담당 작업과 결정 |
| --- | --- |
| §5.1 창 모양 | **8** 공통 바탕/테두리/제목/버튼/선택/체크/✕/색상; **9–14** 창별 적용, **12** 설정 젬 줄 아이콘·이름·획득처 |
| §5.2 단어·젬 색 | **1** 색 원천·기본값, **7** TypedRef·span, **8** 팔레트, **11–12** 젬 표시 |
| §5.3 가이드 패널 | **3** 8줄·16조건/오류·경고, **7** 구매 위치 모델, **8** 본문·하위 줄·보상 병합·구매 줄/키캡·패치 경고/버튼·도움말·스크롤 제거, **15** 판매 고지 이전 |
| §5.4 가이드 창 | **8** Passive, 640px·높이 재측정·저장 아랫변·2%·클라이언트 상한/전역 휠 유지 |
| §5.5 아이콘 | **2** CDN·설정/선택 표, **6** PNG·방향·고지, **7** 명시/추론 규칙, **8** 1.8배·누락·벡터 제거/트레이 유지 |
| §5.6 데이터 팩 | **1** 형식 1·2/젬 색, **2·6** 아이콘/방향 17개와 `fonts/` |
| §5.7 설정 | **4** `[ui]`/원자 저장, **2·6·8** 글꼴 추출·동명 우선·등록/대체·비례 테마, **10** 일반 창·Win32 전용 활성화·IME·목록·크기/즉시 적용·항목 오류, **12** 캐릭터 항목, **15** README/실환경 판정 |
| §5.8 백틱 | **4** 파싱·VK·키 이름, **7–8** 가이드 키캡 |
| §5.9 구매·획득·이월 | **7** 이월/anchor·마을/첫 페이지 대체·자동 보상, **11** 직접 붙여넣기·휠/정규식 메뉴 삭제·초기 체크·번호·닫힘·드래그/저장·높이/스크롤, **12** 획득함 정정 |
| §5.10 보정 | **5** 맥락별 형식 올림/호환·PNG·동일 맥락 조회, **13** 감지/패시브 트리 대상·필요·55%·커서·원본 저장/조작 |
| §5.11 캐릭터 | **12** 설정 창의 `캐릭터` 항목과 가이드 선택 창·초안·해안/전체 목록·삭제·직업/막·세트/트리·`tree_selection`·기존 파일 보존 |
| §5.12 검색 목록 | **12–13** `가이드 선택`·`화면 보정` 줄, **13** 내용 높이·빈 행/머리글과 hover·스크롤·커서 이탈 |
| §5.13 알림 | **9** 두 창·`UiNotice` 수준/수명·커서/고정 자리·사본 버튼, **10·12** 설정 오류의 창 안 표시 |
| §5.14 디버그 | **14** Passive·두 열·네 묶음·최근 20·순수 모델·키와 시각·맥락/감지/로그 기록 |
| §5.15 창 여닫기 단축키 | **4** 네 `[hotkeys]` 키·빈 값·기본 대응표·충돌·전경 소비, **8** 가이드 토글·자동 진행·닫힘 미저장, **10** 설정 토글·활성 창 자체 키 닫기, **11** 획득함 숫자 우선, **12** 가이드 선택 창 토글과 기존 진입, **14** 디버그 토글과 트레이 공유, **15** README·소유자 점검 |
| §6–§7 | **15** 기존 설계·README·점검표·전체 검사, **1–14** 기능별 시험, **6** 같은 패치 팩, 실행 후 소유자 단계로 실기 판정 |
