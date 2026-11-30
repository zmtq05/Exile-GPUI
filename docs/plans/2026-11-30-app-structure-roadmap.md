# 앱 구조 재설계 로드맵

## Context

이 계획은 Exile-GPUI의 구조 결함 중 아직 남은 것을 단계별로 정리한다. 요청 범위는 재설계 1~4순위 전체다: 앱 상태 전이 일원화, 조정자(`Coordinator`) 분해, 클립보드 트랜잭션 일원화, 훅 스레드 책임 분리, 창 소유권 타입화(H-7 포함). 단계마다 검사를 통과하면 커밋하며, 이를 위해 AGENTS.md의 커밋 규칙부터 고친다. 실행은 반드시 `delegate` 스킬 흐름(오케스트레이터는 계획·통합·검증·커밋, 구현은 `worker`, 리뷰는 `reviewer`)으로 한다.

2026-11-27 적대적 리뷰 항목 가운데 M-4, H-11, H-1, H-3(아이템 메뉴), M-6(고정 패널), H-5(VK_PACKET), M-11 ②③, M-5 ①은 현재 코드에서 이미 고쳐져 있으므로 다루지 않는다. H-6 일괄 초기화는 `docs/plans/2026-11-28-adversarial-review-fixes.md` §4의 소유자 결정대로 계속 하지 않는다. H-7은 소유자가 이번에 포함하기로 다시 정했다.

## 실행 규칙 (모든 단계 공통, 생략 금지)

### 오케스트레이터
1. 시작 전에 `skill://delegate`를 읽고 그 흐름을 따른다. 오케스트레이터는 제품 코드를 직접 고치지 않는다. 예외는 0단계의 문서 몇 줄과, 검사 실패를 고칠 때 워커가 두 번 연속 실패한 한두 줄짜리 수정뿐이다.
2. 서브에이전트를 부를 때 `model` 인자를 넘기지 않는다. `.omp/agents/`의 `explorer`, `worker`, `reviewer`에 설정된 모델을 그대로 쓴다.
3. 단계 진행 순서: (필요하면) `explorer` → `worker` 1명 → 오케스트레이터가 단계 검사 실행 → `reviewer` 1회(`git diff` 대상) → 지적이 있으면 같은 `worker`에게 수정 지시 후 검사 재실행 → 진행 기록 추가 → 커밋. 한 단계 안에서는 같은 파일을 두 워커가 동시에 고치지 않으므로 워커는 1명이다. 단계는 A→B→C→D→E1→E2 순서로만 진행한다. D는 코드상 독립이지만 커밋을 분리하려고 순서를 지킨다.
4. 커밋은 오케스트레이터만 eval의 `commit` 네임스페이스로 한다: `d = await commit.draft()` 후 `await d.commit("<제목>", ["- <본문>", ...])`. `git add`/`git commit`/`git push`는 쓰지 않는다. 푸시하지 않는다. 처음 쓰기 전에 `help://eval/commit`을 읽는다.
5. 검사가 실패한 채로 커밋하지 않는다. 다만 그 단계가 건드리지 않은 시험의 기존 실패(예: `datapack-build` 루프백 시험, 리뷰 M-13)는 실패한 시험 이름을 진행 기록에 적고 진행한다.
6. 단계마다 `docs/plans/2026-11-30-app-structure-roadmap.md`의 "진행 기록"에 다음을 덧붙이고 그 단계 커밋에 넣는다: 자동 검사(실행한 명령과 결과), 에이전트 대조(리뷰어 결과), 소유자 게임 보고(없으면 생략), [미검증] 항목.

### 모든 `worker`·`reviewer`·`explorer` 지시문(`context`)에 그대로 옮길 규칙
- 저장소: `Z:/projects/Exile-GPUI`, Rust workspace(`crates/core`·`platform`·`app`·`datapack-build`).
- GPUI는 Zed 고정 커밋 `05c93905c57a70f4177a59281dd096ddcaf4a3fd`의 소스로만 판단한다. crates.io의 같은 버전이나 최신 문서로 대체하지 않는다.
- `docs/designs/`의 아직 구현되지 않은 Phase 경로·시그니처는 계획일 뿐이다. 현재 코드와 `Cargo.toml`·`Cargo.lock`을 기준으로 한다.
- 고치지 않는 원본: `concepts_brief*.md`, `research/`, `Exile-UI/`, `KakaoClient*.txt`, `docs/reviews/`, 루트의 추적되지 않는 측정 CSV·도구.
- 실제 로그 원문·캐릭터명·계정·채팅 내용을 코드·픽스처·문서에 옮기지 않는다.
- `git commit`·`git push`를 실행하지 않는다. 스테이징 상태를 바꾸지 않는다.
- 실행하지 않은 빌드·시험·UI·IME·게임 점검을 통과로 보고하지 않는다. [미검증]으로 적는다.
- 단순성: 지시받은 변경만 한다. 단일 구현 trait·래퍼·대형 모의 객체를 새로 만들지 않는다. `core::settings`의 수동 TOML 패처를 확장하지 않는다.
- 변경이 `docs/gpui-guide.md` §2에 적힌 파일·심볼 경로를 바꾸면 같은 변경에서 그 표의 문구만 고친다(가이드 §8).
- `docs/gpui-guide.md` §1 "반드시 지킬 규칙" 원문(아래 10개)을 그대로 붙인다:
  1. GPUI는 Zed 고정 커밋 `05c93905c57a70f4177a59281dd096ddcaf4a3fd`의 소스로 판단한다. crates.io의 같은 버전이나 최신 문서로 대체하지 않는다.
  2. 게임 중 오버레이는 게임 전경을 가져오지 않는다. `App::activate`·`Window::activate_window`는 `clippy.toml`이 막는다. 활성화 예외는 일반 설정 창 하나이며 `platform::window::show_settings_window`에서만 한다.
  3. 오버레이는 숨김·비포커스 `PopUp`으로 열고 처음 보이기 전에 `platform`이 `adopt`한다. 고정 패널은 모두 `adopt`된 뒤 조정자가 HWND를 사용한다. 여러 창의 표시·숨김은 단일 전경 조정 작업에서 `await` 없이 차례로 적용하고, 숨은 고정 패널은 다시 보일 때 배치한다.
  4. `SetWindowPos`·`ShowWindow`처럼 동기 창 메시지를 보낼 수 있는 Win32 호출은 App을 대여하지 않은 메인 스레드 구간에서만 한다. render·update·observer·`defer`·next-frame 콜백·`cx.update` 클로저 안에서는 부르지 않는다.
  5. 게임이 전경일 때의 키 입력은 OS 훅 경로로 받는다. GPUI 키맵·`track_focus`·`on_key_down`으로 옮기지 않는다. 전경 알림을 못 받으면 훅이 입력·길게 누르기 기한 전에 전경 PID를 확인한다.
  6. 무거운 동기 작업은 백그라운드나 작업자 스레드에서 하고, 늦게 온 결과는 요청 토큰으로 검사한 뒤 반영한다.
  7. 캡처 이미지를 바꾸거나 비울 때 `drop_image`를 부르고, 창 갱신 중이면 `Some(window)`를 넘긴다.
  8. Win32 스타일·입력·좌표는 `platform`, GPUI 창과 뷰는 `app`, UI와 무관한 데이터·판정은 `core`에 둔다.
  9. 실행하지 않은 빌드·시험·화면·IME·게임 점검은 [미검증]으로 적는다. 정적 소스 확인, 자동 시험, PoE 없는 단독 실측은 게임 증거가 아니다.
  10. 설정 창에서 조합 중 입력칸을 바꿀 때는 활성 창 루트의 `on_focus`와 Windows의 IME 갱신을 거친 뒤 대상 칸에 포커스를 준다. 조합 중 IME 좌표 갱신은 현재 배치가 준비된 `paint`에서 요청한다. 선택 드래그는 조합 시작이나 포커스 상실 때 끝낸다.
- 워커 지시문에는 그 단계의 이 계획 절 전체(아래 "A단계" 등)를 복사해 넣고, "줄 번호는 참고용이며 심볼 이름으로 다시 찾아 편집하라"를 덧붙인다. 워커가 단계 범위 밖 문제를 만나면 고치지 말고 멈춰 보고하게 한다.

### 단계 검사 명령 (작업 디렉터리 `Z:/projects/Exile-GPUI`)
- 공통: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`.
- A·B·C·E2: `cargo test -p exile-app`.
- D·E1: `cargo test -p exile-platform`.
- 마지막 단계 뒤 1회: `cargo build --workspace`, `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --all --check`. 그 전에 Z: 여유 공간을 확인한다(계획 작성 시 376 GB).
- 패키지 이름이 다르면(`cargo metadata --no-deps --format-version 1`로 확인) 실제 이름으로 바꿔 실행한다.

## Approach

### 0단계: 커밋 규칙과 계획서 (오케스트레이터 직접)
1. `AGENTS.md` "## 보존"의 첫 항목 `- 요청 없이 커밋·푸시하지 않는다. 제품 코드·의존성·사용자 변경·스테이징 상태를 보존한다.`를 다음으로 바꾼다:
   `- 요청 없이 커밋·푸시하지 않는다. 예외: 계획서가 단계별 커밋을 명시한 작업은 오케스트레이터가 단계마다 검사를 통과한 뒤 커밋한다. 푸시는 요청 없이 하지 않고, 서브에이전트는 커밋하지 않는다. 제품 코드·의존성·사용자 변경·스테이징 상태를 보존한다.`
   "## 서브에이전트 위임" 항목의 "커밋·푸시 금지" 문구는 그대로 둔다(서브에이전트에는 계속 적용된다).
2. 이 계획 파일 전체를 `docs/plans/2026-11-30-app-structure-roadmap.md`로 복사하고, 끝에 `## 진행 기록` 절(빈 본문)을 붙인다.
3. 검사: 문서만 바뀌므로 코드 검사는 하지 않는다. 커밋: `docs: 계획서 단계별 커밋 규칙과 앱 구조 재설계 계획`.

### A단계: 세션 변경을 조정자의 입력 순서로 일원화

현재 `hook_pump`·`log_pump`·`watch_pump`(`crates/app/src/app/pumps.rs`)는 `SessionModel.session`을 직접 바꾸면서 같은 사건을 `menu_tx`로 조정자에게도 보낸다. 그래서 두 경로의 순서가 어긋날 수 있다. 예를 들어 `hook_pump`는 Omni 누름에 그 순간의 `view_generation`을 찍는데, 앞서 큐에 들어간 사건이 조정자에서 나중에 적용되면 누름이 낡은 것으로 버려질 수 있다. 이 단계 뒤에는 `Session`을 바꾸는 곳이 조정자(메인 스레드의 `drain_menu_inputs`)와 그 하위 호출뿐이다. 펌프는 디버그 상태(`DebugState`)와 알림 전달만 맡는다.

1. **`MenuInput`에 변형 추가** (`crates/app/src/app/mod.rs`, `enum MenuInput`): 아래 세 변형을 추가한다. `CoastEntered`와 `GuideReloadFailed`는 남기며, 이제 조정자만 만든다.
   ```rust
   /// 로그에서 읽은 사건. 조정자가 받은 순서대로 `Session`에 적용한다.
   Log(LogEvent),
   /// 로그 시작부에서 읽은 패치 버전.
   StartPatch(Option<String>),
   /// 가이드 파일을 다시 읽은 결과. 조정자가 `watch::apply_guide_reload`로 적용한다.
   GuideReload(Result<(Guide, Vec<Diagnostic>), Vec<Diagnostic>>),
   ```
   `Guide`·`Diagnostic`은 `crates/app/src/watch.rs`의 `WatchResult::Guide`가 쓰는 것과 같은 타입·경로로 가져온다.
2. **`OmniInput.view_generation` 제거** (`app/mod.rs`, `struct OmniInput`). 이제 입력은 도착 순서대로 처리되므로 받는 순간의 세대가 곧 현재 세대이고, 펌프가 미리 찍은 세대는 위의 순서 문제만 만든다. 따라서 다음을 함께 고친다.
   - `pumps.rs` `hook_pump`의 `view_generation: model.session.view_generation(),` 줄을 지운다.
   - `coordinator/menu.rs`의 `MenuInput::Omni(input) if input.view_generation == generation =>` 가드를 `MenuInput::Omni(input) =>`로 바꾼다.
   - `app/item_menu.rs` `take_dismissed_item_menu`에서 `view_generation: u64` 인자와 `input.view_generation == view_generation &&` 조건을 지운다. 호출부 `coordinator/menu.rs`(`take_dismissed_item_menu(&mut self.item_menu_window, &event, generation, OpenItemMenu::visible_id)`)에서 `generation` 인자를 뺀다. `take_dismissed_item_menu`를 부르는 시험이 있으면 같은 방식으로 고친다(`rg -n "take_dismissed_item_menu" crates/app`).
   - `app/tests.rs`에서 `OmniInput { ... view_generation: ... }`을 만드는 곳(계획 작성 시 1425, 1710, 1971행 부근)의 `view_generation` 필드를 지운다.
   - 의도한 동작 변화: 조정자가 큐 앞쪽에서 가이드 재로드·슬롯 가져오기를 먼저 처리해 뷰가 바뀐 경우, 그 뒤에 큐에 있던 Omni 누름은 버리지 않고 새 뷰에서 처리한다.
3. **로그 적용 함수 신설** (`pumps.rs`, `restore_hook_profile` 아래). 같은 역할의 함수는 아직 없다.
   ```rust
   /// 로그 사건 하나를 세션에 적용한다. 지역 생성이면 훅의 입력 방식을 다시 맞춘다.
   /// 이 사건으로 `on_coast()`가 거짓에서 참이 되었으면 `true`를 돌려준다.
   pub(super) fn apply_log_event(
       session: &mut Session,
       event: &LogEvent,
       now: u32,
       hook: Option<&dyn OmniProfileSink>,
   ) -> bool
   ```
   본문은 기존 `log_pump`의 `LogMessage::Event` 분기를 옮긴다: `area_logged` 판정, `was_coast`, `session.apply_log(event, now)`, `area_logged`이면 `restore_hook_profile(session, hook)`, 기존과 같은 `log::info!("log applied: max={max} display={display} area={}", ...)`, 끝으로 `area_logged && !was_coast && session.on_coast()`를 돌려준다.
4. **펌프 축소** (`pumps.rs`):
   - `hook_pump`: 두 번째 `match next`의 `HookEvent::Action { action, .. } => { model.session.apply_action(...); log::info!(...) }` 분기를 지우고 `HookEvent::Action { .. }`을 아무 일도 하지 않는 분기(`AcquireDigit`·`DismissItemMenu`·`Mouse`·`ModeEnded`와 같은 줄)에 합친다. 전경·기록 디버그 처리, `cx.notify()`, `force_redraw` 처리는 그대로 둔다.
   - `log_pump`: 시그니처를 `pub(super) fn log_pump(cx: &mut App, model: Entity<SessionModel>, rx: async_channel::Receiver<LogMessage>, notice_tx: async_channel::Sender<PublishedNotice>, menu_tx: async_channel::Sender<MenuInput>) -> Task<()>`로 바꾼다(`hook: Weak<dyn OmniProfileSink>` 삭제). `LogMessage::Event(event)` → `let _ = menu_tx.try_send(MenuInput::Log(event));`, `LogMessage::StartPatch(patch)` → `let _ = menu_tx.try_send(MenuInput::StartPatch(patch));`. `LastLine`·`Oversized`·`Error` 처리는 그대로 둔다. 세션을 바꾸지 않으므로 `changed` 변수와 `cx.notify()`를 지운다. `force_redraw` 배치·양보 구조는 그대로 둔다.
   - `watch_pump`: 시그니처를 `pub(super) fn watch_pump(cx: &mut App, rx: async_channel::Receiver<WatchResult>, menu_tx: async_channel::Sender<MenuInput>, templates: Arc<TemplateStore>) -> Task<()>`로 바꾼다(`model`, `notice_tx`, `copy_tx` 삭제). `WatchResult::Guide(result)` 분기는 `if menu_tx.try_send(MenuInput::GuideReload(result)).is_err() { break; } continue;`로 바꾼다. 모든 분기가 `continue`나 `break`로 끝나므로 루프 끝의 `notice_tx.try_send(PublishedNotice::capture(notice))` 블록과 `let notice = match ...` 바인딩을 지우고 `match result { ... }` 문으로 바꾼다.
   - 호출부 `coordinator/mod.rs`: `watch_pump(...)`(계획 작성 시 353-361행)와 `log_pump(...)`(901-912행)의 인자를 새 시그니처에 맞춘다. 그 결과 쓰이지 않게 된 `Weak` 훅 핸들 생성 코드와 import를 지운다.
5. **조정자에서 순서대로 적용** (`coordinator/menu.rs`, `impl Coordinator`):
   - 새 비공개 메서드:
     ```rust
     /// 디버그 강제 다시 그리기: 세션을 바꾼 입력마다 전경 실행기를 양보해 그 사이 렌더링이 돌게 한다.
     async fn yield_for_forced_redraw(&self, cx: &mut AsyncApp) {
         if self.model.read_with(cx, |model, _| model.force_redraw) {
             cx.background_executor().timer(Duration::from_millis(16)).await;
         }
     }
     ```
   - `drain_menu_inputs` 루프에서 `let Some(event) = self.app_state.next_menu_input(...) else { break; };` 바로 다음, `if matches!(event, MenuInput::RestartStarted)` 앞에 넣는다:
     ```rust
     if let MenuInput::Hook { event: HookEvent::Action { action, .. }, .. } = &event {
         let action = *action;
         self.model.update(cx, |model, cx| {
             model.session.apply_action(action, tick_ms());
             let (max, display) = model.session.max_and_display();
             log::info!("action {:?} {:?}: max={max} display={display}", action.key, action.phase);
             cx.notify();
         });
         self.yield_for_forced_redraw(cx).await;
     }
     ```
     의도한 동작 변화: 이전에는 펌프가 모든 훅 동작을 즉시 적용했지만, 이제 `next_menu_input`이 거르는 입력(낡은 전경 세대, 게임이 전경이 아닐 때의 동작)은 가이드 이동도 하지 않는다. 다른 훅 동작과 같은 규칙이다.
   - 주 `match event`의 `MenuInput::GuideHeight` 분기 앞에 세 분기를 추가한다:
     ```rust
     MenuInput::Log(event) => {
         let hook = self.attached.as_ref().and_then(|a| a.hook.as_deref()).map(|hook| hook as &dyn OmniProfileSink);
         let entered_coast = self.model.update(cx, |model, cx| {
             let entered = apply_log_event(&mut model.session, &event, tick_ms(), hook);
             cx.notify();
             entered
         });
         if entered_coast {
             // 방금 꺼낸 입력이 대기 칸을 비웠다. 다음 입력으로 선택 창 열기를 처리한다.
             debug_assert!(self.ready_menu.is_none());
             self.ready_menu = Some(MenuInput::CoastEntered);
         }
         self.yield_for_forced_redraw(cx).await;
         continue;
     }
     MenuInput::StartPatch(patch) => {
         self.model.update(cx, |model, cx| {
             model.session.apply_start_patch(patch.as_deref());
             cx.notify();
         });
         log::info!("start patch={}", patch.as_deref().unwrap_or("unknown"));
         continue;
     }
     MenuInput::GuideReload(result) => {
         let (notice, applied) = self.model.update(cx, |model, cx| {
             let before = model.session.view_generation();
             let notice = watch::apply_guide_reload(&mut model.session, result);
             cx.notify();
             (notice, model.session.view_generation() != before)
         });
         if !applied {
             debug_assert!(self.ready_menu.is_none());
             self.ready_menu = Some(MenuInput::GuideReloadFailed);
         }
         if let Some(tx) = &self.copy_tx {
             let _ = tx.try_send(CopyNoticeInput::Recheck);
         }
         let _ = self.notice_tx.try_send(PublishedNotice::capture(notice));
         self.yield_for_forced_redraw(cx).await;
         continue;
     }
     ```
     `ready_menu`는 `wait_next`(`coordinator/panels.rs`)에서만 채워지고 `take_menu_input`이 가장 먼저 비우므로, 루프 본문에서는 항상 비어 있다. `CoastEntered`·`GuideReloadFailed`는 기존 분기(`guide_select_allowed`/`guide_select_input`, 그리고 `reload @ (MenuInput::SearchReloaded(_) | MenuInput::GuideReloadFailed)`)가 그대로 처리한다.
   - 필요한 import(`apply_log_event`, `OmniProfileSink`, `crate::watch`, `PublishedNotice`, `Duration`, `HookEvent`)를 추가한다.
6. **시험 갱신** (`crates/app/src/app/tests.rs`):
   - `coast_log_opens_once_per_entry_and_departing_keeps_the_selector_open`: `log_pump`와 채널을 지운다. 각 반복에서 `let entered = model.update(&mut app, |m, _| apply_log_event(&mut m.session, &LogEvent::AreaGenerated { area: area.into(), level: 1 }, 0, None));`를 부르고, `entered`이면 `model.update(&mut app, |m, _| guide_select_input(&MenuInput::CoastEntered, &mut slots, &mut m.session, &mut menu, &mut paste));`를 부른다. 기대값 표와 단언은 그대로 둔다.
   - `hidden_guide_keeps_log_progress`: `log_pump` 호출에서 `Weak::<HookHandle>::new()` 인자를 지운다. `observe`의 `while state.next_menu_input(...).is_some() {}`를 꺼낸 입력을 적용하는 루프로 바꾼다. `MenuInput::Log(event)`이면 `apply_log_event(&mut m.session, &event, tick_ms(), None)`, `MenuInput::Hook { event: HookEvent::Action { action, .. }, .. }`이면 `m.session.apply_action(action, tick_ms())`를 `model.update`로 실행하고, 나머지는 버린다. `observe`가 `&mut cx`를 잡아야 하면 `let mut observe = ...`로 바꾼다. 단언은 그대로 둔다.
   - `check_reconnect_after_slot_edit`: 두 `log_pump` 호출과 그 채널·`drop(pump)`를 지우고, `area_event`가 `LogEvent`를 돌려주게 바꾼다. `log_tx.try_send(area_event(..))` + `run_until_parked()` 자리에서 `model.update(&mut cx, |m, _| { apply_log_event(&mut m.session, &area_event(..), tick_ms(), Some(&*first)); })`를 부른다(두 번째는 `Some(&*second)`). `RecordingHook`이 `OmniProfileSink`를 구현하므로 `&*first`를 `&dyn OmniProfileSink`로 넘긴다. 단언은 그대로 둔다.
   - `active_settings_closes_on_its_own_hotkey`와 `omni_hook_times_survive_batch_and_queued_release_precedes_deadline`은 2번의 `view_generation` 삭제 말고는 바꾸지 않는다.
7. **가이드 문구** (`docs/gpui-guide.md` §2): "가이드·검색 목록 다시 읽기, 사본 알림" 행의 `` `watch_pump`: 가이드는 `Session`에 적용하고 `` 부분을 `` `watch_pump`: 가이드 결과는 `MenuInput::GuideReload`로 보내 조정자가 `Session`에 적용하고 ``로 바꾼다. 다른 행은 바꾸지 않는다.
8. 커밋: `refactor(app): 세션 변경을 조정자의 입력 순서로 일원화`.

### B단계: 조정자의 보정 상태와 임시 오버레이 묶기

`struct Coordinator`(`coordinator/mod.rs`)의 필드 55개 가운데 함께 비우고 닫는 두 묶음을 하위 구조체로 옮긴다. 같은 정리 코드가 `close_transient_overlays`와 `detach_game`에 반복되어 있다. 동작은 바꾸지 않는다. 단, 창을 닫는 순서는 아래처럼 바뀌며 이는 허용한다.

1. **새 파일 `crates/app/src/app/coordinator/calibration.rs`**:
   ```rust
   /// 멈춘 화면 보정의 상태. 진행 중이면 가이드 선택 입력을 막는다.
   pub(super) struct Calibration {
       pub(super) view: Entity<CalibrateView>,
       pub(super) hwnd: Hwnd,
       pub(super) pending: Option<CalibrationCapture>,
       pub(super) context: Option<Result<CaptureContext, String>>,
       pub(super) id: u64,
       pub(super) save: Option<Task<()>>,
   }
   impl Calibration {
       pub(super) fn is_active(&self) -> bool { self.pending.is_some() || self.context.is_some() }
       /// 진행 중인 보정을 버리고 보기의 캡처 이미지를 비운다.
       pub(super) fn cancel(&mut self, cx: &mut AsyncApp) {
           self.pending = None;
           self.context = None;
           self.view.update(cx, |view, cx| view.clear(cx));
       }
   }
   ```
   필드 타입은 현재 `Coordinator` 선언에 있는 그대로다. `view.update`의 반환값 처리도 기존 `self.calibrate.update(cx, |view, cx| view.clear(cx));` 문장과 같게 한다.
2. **새 파일 `crates/app/src/app/coordinator/overlays.rs`**:
   ```rust
   /// 게임 위에 잠깐 뜨는 창들.
   pub(super) struct TransientOverlays {
       pub(super) acquire: Option<AcquireWindow>,
       pub(super) gem_links: Option<GemLinksWindow>,
       pub(super) item_menu: Option<OpenItemMenu>,
       pub(super) tree: TreeOverlay,
   }
   impl TransientOverlays {
       /// 트리(휠 모드 포함)·젬 링크·아이템 메뉴를 닫는다. 획득함은 남긴다.
       pub(super) fn close_transient(&mut self, cx: &mut AsyncApp, hook: Option<&HookHandle>) {
           self.tree.close(cx, hook);
           reset_wheel(hook);
           if let Some(popup) = self.gem_links.take() { popup.close(cx); }
           if let Some(popup) = self.item_menu.take() { popup.close(cx, hook); }
       }
   }
   ```
   `reset_wheel`과 각 `close`의 인자 타입은 현재 `close_transient_overlays`의 호출과 같다.
3. `coordinator/mod.rs`에 `mod calibration;`, `mod overlays;`를 선언한다. `Coordinator`의 필드 `calibrate`, `calibrate_hwnd`, `pending_calibration`, `calibration_context`, `calibration_id`, `calibration_save`를 `calibration: Calibration` 하나로 바꾼다. `acquire_window`, `gem_links_window`, `item_menu_window`, `tree`는 `overlays: TransientOverlays` 하나로 바꾼다. 구조체 리터럴(`Coordinator { ... }`)은 기존 초기값을 새 필드로 옮긴다.
4. 기계적 치환은 `coordinator/{mod,menu,panels}.rs` 전체에 적용한다: `self.calibrate` → `self.calibration.view`, `self.calibrate_hwnd` → `self.calibration.hwnd`, `self.pending_calibration` → `self.calibration.pending`, `self.calibration_context` → `self.calibration.context`, `self.calibration_id` → `self.calibration.id`, `self.calibration_save` → `self.calibration.save`, `self.acquire_window` → `self.overlays.acquire`, `self.gem_links_window` → `self.overlays.gem_links`, `self.item_menu_window` → `self.overlays.item_menu`, `self.tree` → `self.overlays.tree`. 남은 것이 없는지 `rg -n "self\.(calibrate|calibrate_hwnd|pending_calibration|calibration_context|calibration_id|calibration_save|acquire_window|gem_links_window|item_menu_window|tree)\b" crates/app/src/app/coordinator`가 0건인지로 확인한다.
5. 반복 코드를 메서드 호출로 바꾼다:
   - `close_transient_overlays` 본문: `let hook = self.attached.as_ref().and_then(|a| a.hook.as_deref()); self.overlays.close_transient(cx, hook); self.calibration.cancel(cx);`
   - `detach_game`의 `self.pending_calibration = None; self.calibration_context = None; self.calibrate.update(...)`과 그 뒤의 획득함·젬 링크·아이템 메뉴·트리 닫기, `reset_wheel`: `self.calibration.cancel(cx); if let Some(popup) = self.overlays.acquire.take() { popup.close(cx); } self.overlays.close_transient(cx, current.hook.as_deref());`로 바꾼다. 앞쪽의 `self.menu_state.disconnect(..., self.calibration.pending.is_some())` 호출은 `cancel` 전에 그대로 둔다.
   - `drain_menu_inputs`의 `self.pending_calibration.is_some() || self.calibration_context.is_some()` → `self.calibration.is_active()`.
6. 커밋: `refactor(app): 조정자의 보정 상태와 임시 오버레이 묶기`.

### C단계: 아이템 링크 클립보드 쓰기를 붙여넣기 작업자로 일원화

지금은 `handle_item_picked`(`coordinator/menu.rs`)만 `PasteWorker`를 거치지 않는다. 백그라운드 작업에서 `clipboard::Saved::capture_with_sequence`와 `set_private_text_if_sequence`를 직접 불러 레벨 문자열을 쓴다. 그래서 클립보드에 쓰는 스레드가 둘이다. 이 단계 뒤에는 앱의 모든 클립보드 쓰기가 `PasteWorker` 스레드 하나에서 직렬로 일어난다. `slots.rs`의 `clipboard::read_text` 읽기는 그대로 둔다.

1. **`crates/app/src/paste.rs`**:
   - `enum Request`에 `Write { text: String }`을 추가한다.
   - `pub enum PasteOutcome`에 `WriteFailed { error: String }`을 추가한다. `pub(crate) fn id(&self) -> u64`를 `pub(crate) fn id(&self) -> Option<u64>`로 바꾼다. 기존 변형은 `Some(*id)`, `WriteFailed`는 `None`을 돌려준다.
   - 공개 메서드를 추가한다:
     ```rust
     /// 게임 키 입력 없이 클립보드에 비공개 문자열을 쓴다. 다른 요청과 같은 순서로 처리한다.
     /// 브라우저가 전경을 가져가도 써야 하므로 전경·세대·대상 검사를 하지 않는다.
     /// 실패만 `PasteOutcome::WriteFailed`로 알린다.
     pub fn write(&self, text: String) { self.enqueue(Request::Write { text }); }
     ```
   - 작업자 루프: `while let Ok(Message::Request(queued)) = requests.recv()` 바로 안, 취소 플래그 계산 앞에서 `Request::Write`를 먼저 처리한다. `perform_write(&mut backend, text)`가 `Err(error)`이면 `log::info!("클립보드 쓰기 outcome=WriteFailed")` 후 `let _ = done.send_blocking(PasteOutcome::WriteFailed { error });`, `Ok`이면 `log::info!("클립보드 쓰기 outcome=Written")`을 남기고 `continue`한다. `state.active`를 건드리지 않으므로 전경 상실 취소 대상이 아니다.
   - 새 함수(`perform_copy` 아래). 같은 역할의 함수는 없다.
     ```rust
     fn perform_write(backend: &mut impl PasteBackend, text: &str) -> Result<(), String> {
         let (saved, saved_seq) = backend.save_with_sequence()?;
         backend.set_text(&saved, text, saved_seq).map(|_| ()).map_err(|error| error.error)
     }
     ```
     `Ok(None)`(그사이 다른 앱이 클립보드를 바꿔 쓰지 않음)은 지금의 `handle_item_picked`처럼 성공으로 본다. 오류 문자열은 지금과 같은 `ClipboardError`의 `to_string()`이다(`Win32Backend::set_text`가 `SetTextError.error`에 넣는다).
   - 취소 변환(`outcome = PasteOutcome::Cancelled { id: outcome.id() };`)을 `if let Some(id) = outcome.id() { outcome = PasteOutcome::Cancelled { id }; }`로 바꾼다. 결과 종류 `match`에 `PasteOutcome::WriteFailed { .. } => "WriteFailed"`를 추가한다.
2. **`crates/app/src/omni.rs`** (`PasteState`):
   - `complete`: `|| self.pending_id() != Some(outcome.id())` → `|| outcome.id().is_none() || self.pending_id() != outcome.id()`.
   - `outcome`: `let id = outcome.id();` → `let Some(id) = outcome.id() else { return None; };`. 끝의 `match outcome`에서 `PasteOutcome::Cancelled { .. } | PasteOutcome::Copied { .. } => None` 분기에 `| PasteOutcome::WriteFailed { .. }`를 추가한다.
   - 그 밖에 `PasteOutcome`을 빠짐없이 나열하는 `match`가 있어 컴파일이 실패하면 같은 방식으로 `WriteFailed`를 `None`/무시 분기에 추가한다.
3. **`crates/app/src/app/coordinator/menu.rs`**:
   - `drain_menu_inputs`의 `MenuInput::Paste(PasteOutcome::Copied { id, text }) =>` 분기 앞에 분기를 추가한다: `MenuInput::Paste(PasteOutcome::WriteFailed { error }) => { self.windows.notices.push(UiNotice::new("item-level", error, NoticeLevel::Error)); continue; }`. `UiNotice::new`의 두 번째 인자 타입이 `String`을 받지 못하면 기존 `error.to_string()` 호출과 같은 형태로 맞춘다.
   - `handle_item_picked`를 `fn handle_item_picked(&mut self, cx: &mut AsyncApp, index: usize)`(동기)로 바꾼다. `Ok(Some(level))` 분기 전체를 `self.worker.write(level);` 한 줄로 바꾼다. 호출부의 `.await`를 지우고, 쓰이지 않게 된 `clipboard` import를 지운다.
4. **`crates/platform/src/clipboard.rs`**: `OUR_WRITE`·`OUR_SEQUENCE`의 `store(.., Ordering::Relaxed)`를 `Ordering::Release`로, `load(Ordering::Relaxed)`를 `Ordering::Acquire`로 바꾼다. 다른 원자적 연산이 있으면 `AcqRel`을 쓴다(`rg -n "OUR_WRITE|OUR_SEQUENCE" crates/platform/src/clipboard.rs`).
5. **시험 추가** (`crates/app/tests/paste.rs`, 기존 `Fake` 백엔드 사용):
   - `write_publishes_without_keys_even_when_backgrounded`: `worker.set_target(None)`, `worker.set_foreground(false)` 뒤 `worker.write("레벨 12".into())`를 부른다. 작업자를 멈추거나 결과 채널이 빈 것을 확인한 뒤, `Fake` 기록에 `"레벨 12"`를 쓴 `set_text`가 1회 있고 `send`·`send_copy` 호출은 0회이며 결과 채널에 아무 결과도 없음을 단언한다.
   - `write_failure_reports_write_failed`: `Fake`의 `set_text`가 `Err(SetTextError { published: false, error: "쓰기 실패".into() })`를 돌려주게 설정하고, 결과가 `PasteOutcome::WriteFailed { error: "쓰기 실패".into() }` 하나인지 단언한다.
   - `Fake`에 실패 주입 수단이 없으면 기존 필드 패턴(다른 단계 실패 주입과 같은 방식)으로 필드 하나만 추가한다.
6. **가이드 문구** (`docs/gpui-guide.md` §2 "게임 Ctrl+C 복사·검색 붙여넣기·조건부 복원" 행): `` `PasteWorker::copy`와 `submit`은 같은 대기열에서 처리한다. ``를 `` `PasteWorker::copy`·`submit`·`write`(아이템 링크 레벨 문자열, 전경 검사 없음)는 같은 대기열에서 처리한다. ``로 바꾼다.
7. 커밋: `refactor(app): 아이템 링크 클립보드 쓰기를 붙여넣기 작업자로 일원화`.

### D단계: 훅 스레드를 책임별 모듈로 나누기 (동작 불변)

`crates/platform/src/hook/thread.rs`(2539줄: 제품 코드 약 1270줄, 1271행부터 시험)를 항목 이동만으로 나눈다. 함수 본문은 바꾸지 않는다. 이벤트 큐 포화 때의 신뢰 전달(예: `ModeEnded` 재전송)은 이 단계에 넣지 않는다. 앱이 이미 `hook.mode()`와 휠 epoch로 상태를 다시 맞추기 때문이다.

1. 새 비공개 모듈을 만들고 `hook/mod.rs`에 `mod controls; mod foreground; mod keyboard; mod mode; mod mouse; mod state; #[cfg(test)] mod tests;`를 추가한다. 항목 배치는 다음과 같다(줄 번호는 계획 작성 시 기준이며 이름으로 찾는다).
   - `thread.rs`에 남기는 것: 파일 머리의 상수(`CHANNEL_CAPACITY` 등), `GameTarget`, `StatsSnapshot`, `record_key_install`, `snapshot`, `tick_ms`, `HookThread`, `HookHandle`, `StopSignal`, `impl HookThread`, `impl HookHandle`, `impl Drop for HookHandle`, `initialize`, `run`, `install_hook`, `on_timer`.
   - `controls.rs`: `Controls`와 그 `impl`, `ItemMenuWatch`와 그 `impl`.
   - `state.rs`: `struct State`와 그 `impl`, `thread_local!` 블록, `with_state`.
   - `keyboard.rs`: `physical_modifier_sides`, `scan_virtual_key`, `async_key_down`, `handle_key`, `emit_deadlines`, `rearm_deadline`.
   - `mode.rs`: `mode_from_token`, `load_mode`, `wheel_epoch`, `next_token`, `store_mode`, `sync_mode`, `refresh_wheel`, `sync_mode_at`, `end_mode`.
   - `mouse.rs`: `publish_mouse_state`, `unhook_mouse`, `item_menu_needs_mouse`, `remove_mouse_hook`, `install_mouse_hook`, `finish_mouse_install`, `handle_mouse`.
   - `foreground.rs`: `watchdog`, `reinstall`, `set_foreground`, `refresh_foreground`, `set_foreground_with`, WinEvent 콜백 `foreground_proc`(이름으로 찾는다).
   - `tests.rs`: `thread.rs`의 `#[cfg(test)] mod tests { ... }` 본문 전체. 머리의 `use super::*;`를 `use super::{controls::*, foreground::*, keyboard::*, mode::*, mouse::*, state::*, thread::*};` 및 기존 시험이 쓰던 다른 import로 바꾼다.
   - 시험 전용 보조 항목(`#[cfg(test)]` 붙은 함수·impl)은 그것이 속한 타입이나 함수와 같은 파일로 옮긴다.
2. 다른 모듈에서 쓰게 된 비공개 항목은 `pub(super)`로 올리고 필드도 필요한 만큼만 `pub(super)`로 올린다. 이미 `pub`인 항목은 그대로 둔다. 각 파일은 필요한 것을 `use super::{...}`로 가져온다.
3. `hook/mod.rs`의 재내보내기는 그대로 유지하되 옮긴 `wheel_epoch`의 경로만 바꾼다: `pub use thread::{GameTarget, HookHandle, HookThread, StatsSnapshot, tick_ms}; pub use mode::wheel_epoch;`. 외부 API(`exile_platform::hook::*`)는 바뀌지 않는다. `crates/app`은 고치지 않는다.
4. 가이드 문구(`docs/gpui-guide.md` §2): "붙여넣기 휠 세션" 행의 `platform/hook/thread.rs`가 관측한 모드 토큰 부분을 `platform/hook/mode.rs`로 바꾼다. `HookHandle` 메서드(`mode_ticket`, `enter_tree`, `initial_foreground`, `request_stop`, `join`)를 가리키는 행은 `thread.rs`에 남으므로 그대로 둔다. 그 밖에 §2가 옮긴 함수 이름을 `thread.rs`와 함께 적은 곳이 있는지 `rg -n "hook/thread.rs" docs/gpui-guide.md`로 확인해 경로만 고친다.
5. 완료 조건: `cargo test -p exile-platform`의 통과 시험 수가 단계 전과 같다(단계 전에 한 번 세어 진행 기록에 적는다). `thread.rs`는 1000줄 이하가 된다.
6. 커밋: `refactor(platform): 훅 스레드를 책임별 모듈로 나누기`.

### E1단계: 오버레이 창 프로시저를 `SetWindowSubclass`로 감싸기 (H-7)

현재 `crates/platform/src/window.rs`는 `GWLP_WNDPROC`를 직접 바꿔 오버레이를 서브클래싱하고, 원래 프로시저를 전역 `WRAPPED: LazyLock<Mutex<HashMap<isize, isize>>>`에 HWND 값으로 적어 둔다. `wrap`은 같은 HWND 값이 맵에 남아 있으면 설치를 건너뛰고, `overlay_proc`은 `WM_NCDESTROY`에서 원래 프로시저를 부르기 전에 맵 항목을 지운다. 이를 comctl32 서브클래스 API로 바꾼다. `windows` 크레이트 기능 `Win32_UI_Shell`은 `crates/platform/Cargo.toml`에 이미 있다.

1. `window.rs`에서 `WRAPPED`, `wrapped()`, `overlay_proc`, 기존 `wrap` 본문을 지우고 다음으로 바꾼다:
   ```rust
   /// 오버레이 서브클래스의 식별자. 같은 프로시저·식별자로 다시 설치하면 Windows가 기존 것을 갱신하므로 이중으로 이어 붙지 않는다.
   const OVERLAY_SUBCLASS_ID: usize = 1;

   /// `WM_MOUSEACTIVATE`에 `MA_NOACTIVATE`로 답하고, 나머지는 다음 프로시저로 넘긴다.
   /// 패닉할 코드가 없어 `catch_unwind`를 두지 않는다.
   unsafe extern "system" fn overlay_subclass_proc(
       hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM, _id: usize, _data: usize,
   ) -> LRESULT {
       if message == WM_MOUSEACTIVATE {
           return LRESULT(MA_NOACTIVATE as isize);
       }
       if message == WM_NCDESTROY {
           // Microsoft 서브클래싱 지침: 파괴 전에 떼고 기본 처리로 넘긴다.
           let _ = unsafe { RemoveWindowSubclass(hwnd, Some(overlay_subclass_proc), OVERLAY_SUBCLASS_ID) };
       }
       unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
   }

   fn wrap(hwnd: HWND) -> windows::core::Result<()> {
       // SAFETY: 이 스레드가 만든 창이다(`adopt`는 GPUI 메인 스레드에서만 불린다).
       if unsafe { SetWindowSubclass(hwnd, Some(overlay_subclass_proc), OVERLAY_SUBCLASS_ID, 0) }.as_bool() {
           Ok(())
       } else {
           Err(windows::core::Error::from_thread())
       }
   }
   ```
   import는 `windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass}`를 추가한다. 쓰이지 않게 된 `CallWindowProcW`, `GWLP_WNDPROC`, `WNDPROC`, `HashMap`, `LazyLock`, `Mutex`는 지운다(clippy가 알려 준다). `set_long`과 `GetWindowLongPtrW`는 `adopt`·`set_mode`가 계속 쓰므로 남긴다. 반환 타입이 `BOOL`이 아니라 `Result<()>`이면 `?`로 바꿔 쓴다.
2. `adopt`의 문서 주석에 있는 `wrap` 설명은 그대로 둔다(함수 이름과 역할이 같다).
3. **시험 추가** (`window.rs`의 `mod tests`): `subclass_blocks_activation_and_reinstalls_cleanly`. 새 스레드에서 다음을 두 번 반복한다: `CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!(""), WS_POPUP, 0, 0, 10, 10, None, None, None, None)`로 숨은 창 생성 → `adopt(Hwnd(h.0 as isize), WindowMode::Interactive)`가 `Ok` → 다시 `adopt`해도 `Ok` → `SendMessageW(h, WM_MOUSEACTIVATE, None, None)`(인자 형식은 windows 0.62 시그니처에 맞춘다)의 결과가 `LRESULT(MA_NOACTIVATE as isize)` → `DestroyWindow(h)`. 두 번째 반복은 파괴 후 다시 만든 창에서도 설치가 되는지 확인한다(HWND 값 재사용 여부와 무관하게 통과해야 한다). 필요한 import는 시험 모듈 안에서만 추가한다.
4. 가이드: `docs/gpui-guide.md`는 `wrap`을 §2에 적지 않으므로 고치지 않는다.
5. 커밋: `fix(platform): 오버레이 창 프로시저를 SetWindowSubclass로 감싸기`.

### E2단계: 오버레이 창 핸들과 HWND를 `OverlayWindow`로 묶기

지금은 `(WindowHandle<V>, Hwnd)` 짝을 6개 구조체가 따로 들고 있고, 닫을 때마다 `close_overlay(cx, &handle, Some(hwnd))`를 불러 `platform::window::forget`(미룬 배치 삭제)까지 해야 한다. 이 짝을 타입 하나로 묶고, 닫는 길을 소비 메서드 하나로 좁힌다.

1. **`crates/app/src/overlay.rs`**:
   ```rust
   /// GPUI 창과 그 네이티브 핸들. 닫을 때는 `close`만 쓴다. 그래야 `platform`의 미룬 배치도 함께 지운다.
   /// 값을 버려도 창은 닫히지 않는다(고정 패널은 앱이 끝날 때까지 산다).
   pub struct OverlayWindow<V: 'static> {
       handle: WindowHandle<V>,
       hwnd: Hwnd,
   }
   impl<V: 'static + Render> OverlayWindow<V> {
       pub fn handle(&self) -> WindowHandle<V> { self.handle }
       pub fn hwnd(&self) -> Hwnd { self.hwnd }
       pub fn close<C: gpui::AppContext>(self, cx: &mut C) { close_window(cx, &self.handle, Some(self.hwnd)); }
   }
   ```
   - `pub(crate) fn close_overlay`를 비공개 `fn close_window`로 이름을 바꾼다(본문 동일). 호출은 `OverlayWindow::close`와 `open_hidden`의 HWND 획득 실패 경로(`close_overlay(cx, &handle, None)`)만 남는다.
   - `open_hidden`, `open_hidden_overlay`, `open_overlay`, `open_settings_window`의 반환 타입을 `Result<(WindowHandle<V>, Hwnd)>`에서 `Result<OverlayWindow<V>>`로 바꾼다. 내부의 `close_overlay(cx, &handle, Some(hwnd))`는 `window.close(cx)`로 바꾼다.
2. **짝을 들고 있던 구조체 6개**: 두 필드 `handle`, `hwnd`를 `window: OverlayWindow<...>` 하나로 바꾼다. `self.handle` → `self.window.handle()`, `self.hwnd` → `self.window.hwnd()`. 각 `close` 메서드의 `close_overlay(cx, &self.handle, Some(self.hwnd))`는 `self.window.close(cx)`로 바꾼다. 그 앞뒤의 다른 정리(예: `OpenItemMenu::close`의 훅 아이템 메뉴 해제)는 순서 그대로 둔다.
   - `OpenItemMenu` — `crates/app/src/app/item_menu.rs`(생성 `open_hidden_overlay` 호출과 실패 경로 `close_overlay` 포함)
   - `OpenSettings` — `crates/app/src/app/settings_door.rs`(생성 `open_settings_window`, 닫기 `close_overlay(self.cx, &window.handle, Some(window.hwnd))`. 필드 이름 `window`와 겹치는 지역 변수는 `open`으로 바꾼다)
   - `AcquireWindow` — `crates/app/src/ui/acquire_popup.rs`
   - `GemLinksWindow` — `crates/app/src/ui/gem_links.rs`
   - `NoticeWindow` — `crates/app/src/ui/toast.rs`
   - `TreeWindow` — `crates/app/src/ui/tree_view.rs`
3. **고정 패널** (`crates/app/src/app/coordinator/mod.rs`의 `start`): `let (guide_handle, guide_hwnd) = open_hidden_overlay(...)` 다섯 곳을 `let guide = open_hidden_overlay(...)?` 형태(기존 오류 처리 그대로)로 바꾼다. `adopt` 실패 시 창을 지우던 경로는 각 `OverlayWindow::close(cx)`로 바꾼다. 성공 경로에서 HWND 배열·`menu_hwnd`·`Calibration.hwnd`에는 `.hwnd()`를, 핸들이 필요한 곳에는 `.handle()`을 쓴다. `adopt`가 끝난 고정 패널의 `OverlayWindow` 값은 지금처럼 버려도 된다.
4. **예제** `crates/app/examples/overlay_check.rs`: `open_overlay` 결과를 `OverlayWindow`로 받고 `.handle()`/`.hwnd()`로 바꾼다.
5. 완료 조건: `rg -n "close_overlay" crates/app` 0건, `rg -n "WindowHandle<" crates/app/src`가 `overlay.rs` 밖에서 `OverlayWindow`가 아닌 필드로 나오지 않는다(창 핸들을 필드로 들지 않는 지역 사용은 허용).
6. 가이드 문구(`docs/gpui-guide.md`): `rg -n "close_overlay" docs/gpui-guide.md`로 나오는 곳을 모두 `OverlayWindow::close`로 바꾼다. §2 "고정 패널의 생성·표시·숨김·재배치" 행의 `overlay.rs` 목록에 `OverlayWindow`를 추가한다.
7. 커밋: `refactor(app): 오버레이 창 핸들과 HWND를 OverlayWindow로 묶기`.

### 마무리
마지막 단계 뒤 "단계 검사 명령"의 전체 검사 4개를 실행한다. 실패하면 원인 단계의 워커에게 고치게 한 뒤 다시 검사하고 `fix: ...` 커밋을 추가한다. 결과는 진행 기록의 "최종 전체 검사"로 적는다. 실행하지 않은 게임 점검(아래 Verification의 수동 항목)은 [미검증]으로 남긴다.

## Critical files & anchors
- `crates/app/src/app/coordinator/menu.rs` — `drain_menu_inputs`: 입력 하나씩 처리하는 루프. A의 세션 적용, C의 `WriteFailed` 분기가 들어가고 B의 필드 치환이 가장 많은 곳이다.
- `crates/app/src/app/pumps.rs` — `hook_pump`·`log_pump`·`watch_pump`: A에서 세션 변경을 빼고 `apply_log_event`를 둔다.
- `crates/app/src/app/mod.rs` — `enum MenuInput`, `struct OmniInput`, `RuntimeAppState::next_menu_input`(낡은 훅 동작을 거른다), `take_menu_input`(`ready_menu`를 가장 먼저 꺼낸다).
- `crates/app/src/paste.rs` — 작업자 루프와 `Request`/`PasteOutcome`: C의 `write`.
- `crates/platform/src/window.rs` — `wrap`·`adopt`: E1.

## Verification
- **A 새 동작:** `cargo test -p exile-app`에서 갱신한 `coast_log_opens_once_per_entry_and_departing_keeps_the_selector_open`이 통과해야 한다. 같은 지역 생성 로그를 받아 `apply_log_event`가 해안 진입일 때만 `true`를 돌려주고 선택 창 열림 기대값 표(`true, false, false, true, true`)가 그대로 성립하는지 본다. `hidden_guide_keeps_log_progress`도 통과해야 한다: 로그와 훅 동작을 꺼낸 순서대로 적용했을 때 표시 단계가 `a1-001` → 숨김 → `a1-003`으로 바뀐다. `check_reconnect_after_slot_edit`를 쓰는 세 시험은 `RecordingHook`이 `[ShortLong]`, `[ShortLong, Immediate]`를 받는지 본다. 정적 확인: `rg -n "model\.session\.(apply_|set_)|apply_guide_reload\(&mut model" crates/app/src/app/pumps.rs`가 0건이다.
- **B:** 동작이 바뀌지 않았으므로 `cargo test -p exile-app`의 기존 시험 전부 통과 + 4단계의 `rg`가 0건이면 된다.
- **C 새 동작:** `write_publishes_without_keys_even_when_backgrounded`는 전경이 아니어도 `set_text` 1회, 키 전송 0회를 보인다. `write_failure_reports_write_failed`는 실패가 `WriteFailed { error: "쓰기 실패" }`로 돌아오는지 본다. 기존 `crates/app/tests/paste.rs` 시험도 모두 통과해야 한다. 정적 확인: `rg -n "clipboard::" crates/app/src --glob '!paste.rs' --glob '!slots.rs'`가 0건이고, `coordinator/menu.rs`의 `exile_platform` import에서 `clipboard`가 빠져 있다.
- **D:** `cargo test -p exile-platform` 통과 수가 단계 전과 같고, `wc -l crates/platform/src/hook/thread.rs` ≤ 1000이다. `crates/app`에 변경이 없다(`git diff --stat -- crates/app`가 비어 있음).
- **E1 새 동작:** `cargo test -p exile-platform window::tests::subclass_blocks_activation_and_reinstalls_cleanly` — 두 번 만든 창 모두 `WM_MOUSEACTIVATE`에 `MA_NOACTIVATE`를 돌려준다. `rg -n "GWLP_WNDPROC|WRAPPED" crates/platform/src/window.rs` 0건.
- **E2:** `cargo test -p exile-app` 통과, `cargo build -p exile-app --examples` 통과(예제 갱신 확인), 5번 완료 조건의 `rg` 결과.
- **최종:** 전체 검사 4개(`cargo build --workspace`, `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --all --check`).
- **수동 게임 점검 (소유자, 실행 전까지 [미검증]):** PoE 한국 클라이언트에서 ① 가이드 다음/이전 키, ② 지역 이동 시 진행 갱신과 해안 진입 시 가이드 선택 창 자동 열림, ③ 가이드 파일 수정 시 재로드 알림, ④ 아이템 링크 메뉴에서 레벨 항목 선택 후 브라우저가 열리고 클립보드에 레벨 문자열이 들어감, ⑤ 검색 목록·획득함·아이템 메뉴·젬 링크·트리 창을 클릭해도 게임이 전경을 잃지 않음(H-7), ⑥ 트리 모드 진입·종료와 붙여넣기 휠 세션, ⑦ 설정 창 열기·닫기. 진행 기록에 단계별 [미검증]으로 적는다.

## Assumptions & contingencies
- **`WindowHandle<V>`가 `Copy`인지:** 로컬 Zed b54cc1d 체크아웃에서는 `impl<V> Copy for WindowHandle<V>`를 확인했다. 고정 커밋 05c9390에서는 unverified — confirm first. `Copy`가 아니면 `OverlayWindow::handle`은 `&WindowHandle<V>`를 돌려주고, 호출부는 필요한 곳에서 `.clone()`을 쓴다.
- **`SetWindowSubclass` 시그니처:** windows 0.62의 `SetWindowSubclass`·`RemoveWindowSubclass`가 `BOOL` 대신 `Result<()>`를 돌려주면 `wrap`은 `?`를 쓰고 프로시저 안에서는 `let _ =`로 무시한다. `SUBCLASSPROC`가 `Option<fn>`이 아니면 시그니처에 맞춘다. 링크 오류가 나면 기능 목록에 `Win32_UI_Shell`이 있는지 다시 확인하고, 그래도 안 되면 E1을 멈추고 보고한다(원시 `GWLP_WNDPROC`로 되돌리지 않는다).
- **E1 시험 환경:** 테스트 프로세스에서 `CreateWindowExW`가 실패하면(대화형 데스크톱 없음 등) 시험에 `#[ignore = "실제 창 생성이 필요하다"]`를 붙이고, 진행 기록에 [미검증]으로 적는다.
- **A의 의도된 동작 변화 두 가지**(낡은 전경 세대의 가이드 이동 무시, 큐 앞 사건으로 뷰가 바뀐 뒤의 Omni 누름 처리)를 소유자가 거부하면 A 커밋을 되돌리지 말고 후속 커밋으로 `next_menu_input` 전에 가이드 이동을 적용하도록 바꾼다.
- **D의 줄 수 목표:** 이동만으로 `thread.rs`가 1000줄을 넘으면 `HookHandle` 메서드는 남긴 채 `initialize`·`run`·`install_hook`을 `lifecycle.rs`로 옮긴다.
- **기존 실패 시험:** `datapack-build`의 루프백 시험(리뷰 M-13)이 아직 실패하면 고치지 않고 진행 기록에 이름만 적는다.

## 진행 기록

### A단계: 세션 변경을 조정자의 입력 순서로 일원화
- 자동 검사: `cargo fmt --all --check` 통과, `cargo clippy --workspace --all-targets -- -D warnings` 통과, `cargo test -p exile-app` 512 통과·0 실패. `rg -n "model\.session\.(apply_|set_)|apply_guide_reload\(&mut model" crates/app/src/app/pumps.rs` 0건.
- 에이전트 대조(reviewer 1회): 지적 4건.
  - 반영: 종료 시 메뉴 큐에 남은 `Log`·`StartPatch`가 최종 저장 전에 버려지던 문제 → `graceful_quit`이 펌프 종료 뒤 남은 입력을 적용하고 저장한다.
  - 반영: 디버그 강제 다시 그리기 양보가 모든 훅 동작 뒤에 걸리던 문제 → 진행·표시 단계가 실제로 바뀐 동작에만 양보한다.
  - 잔여(수용): 뷰 세대가 바뀌면 모델 관찰자가 전경 세대를 올리므로(기존 설계), 큐에서 가이드 재로드·슬롯 가져오기 뒤에 있던 Omni 누름과 가이드 이동은 여전히 버려진다. 계획의 "의도한 동작 변화" 중 Omni 누름 처리는 실현되지 않으며, 단계 전보다 나빠진 것은 가이드 이동이 같은 배치의 재로드 뒤에 오는 드문 경우뿐이다.
  - 잔여(수용): 가이드 선택 창 구독과 설정 창의 슬롯 변경은 메뉴 큐를 거치지 않고 세션을 바로 바꾼다. 조정자가 다른 작업으로 큐를 늦게 비우는 동안 슬롯을 바꾸면, 그 전에 큐에 들어온 로그가 새 슬롯에 적용될 수 있다.
- [미검증] 게임 점검 ①(가이드 다음/이전 키), ②(지역 이동 진행 갱신과 해안 진입 시 선택 창), ③(가이드 파일 재로드 알림).

### B단계: 조정자의 보정 상태와 임시 오버레이 묶기
- 자동 검사: `cargo fmt --all --check` 통과, `cargo clippy --workspace --all-targets -- -D warnings` 통과, `cargo test -p exile-app` 512 통과·0 실패. 옛 필드 참조 `rg` 0건.
- 에이전트 대조(reviewer 1회): 권고 1건 반영 — 보정 화면의 사용자 취소 분기도 `Calibration::cancel`을 쓴다.
- [미검증] 게임 점검 ⑤(임시 창 클릭 시 전경 유지), 보정 화면 열기·취소, 게임 종료·재연결 시 임시 창 정리.

### C단계: 아이템 링크 클립보드 쓰기를 붙여넣기 작업자로 일원화
- 자동 검사: `cargo fmt --all --check` 통과, `cargo clippy --workspace --all-targets -- -D warnings` 통과, `cargo test -p exile-app` 514 통과·0 실패(새 시험 `write_publishes_without_keys_even_when_backgrounded`, `write_failure_reports_write_failed` 포함). `rg -n "clipboard::" crates/app/src --glob '!paste.rs' --glob '!slots.rs'` 0건.
- 에이전트 대조(reviewer 1회): 권고 1건. 설정 창 입력칸의 `Ctrl+C`·`Ctrl+X`(`ui/text_input.rs`)는 GPUI 클립보드로 직접 쓴다. 사용자가 설정 창에 포커스를 둔 상태의 일반 편집 복사이므로 이 단계의 예외로 두고 옮기지 않았다. 게임 키 입력과 얽힌 클립보드 쓰기(복사·붙여넣기·아이템 링크 레벨)는 모두 `PasteWorker` 한 스레드에서 처리한다.
- [미검증] 게임 점검 ④(아이템 링크 메뉴의 레벨 항목 선택 후 브라우저 열림과 클립보드 레벨 문자열).

### D단계: 훅 스레드를 책임별 모듈로 나누기
- 자동 검사: `cargo fmt --all --check` 통과, `cargo clippy --workspace --all-targets -- -D warnings` 통과, `cargo test -p exile-platform` 163 통과·0 실패·12 무시(단계 전 163 통과·12 무시와 같음). `thread.rs` 493줄. `git diff --stat -- crates/app` 비어 있음.
- 계획과 다른 점: 계획 목록에 없던 `keyboard_proc`·`mouse_proc`는 각각 `keyboard.rs`·`mouse.rs`에 두었다.
- 에이전트 대조(reviewer 1회): 권고 1건 반영 — `docs/gpui-guide.md`의 `refresh_foreground` 경로를 `hook/foreground.rs`로 고쳤다.
- [미검증] 게임 점검 ①·⑥(가이드 키, 트리 모드 진입·종료와 붙여넣기 휠 세션), 전경 전환 중 훅 동작.

### E1단계: 오버레이 창 프로시저를 `SetWindowSubclass`로 감싸기 (H-7)
- 자동 검사: `cargo fmt --all --check` 통과, `cargo clippy --workspace --all-targets -- -D warnings` 통과, `cargo test -p exile-platform` 164 통과·0 실패·12 무시(새 시험 `window::tests::subclass_blocks_activation_and_reinstalls_cleanly` 포함, 무시 처리 없이 실행됨). `rg -n "GWLP_WNDPROC|WRAPPED" crates/platform/src/window.rs` 0건.
- 에이전트 대조(reviewer 1회): 권고 1건 반영 — `SetWindowSubclass` 실패는 `GetLastError`가 보장되지 않으므로 `E_FAIL`과 명시 메시지로 돌려준다. 리뷰어 정적 확인: 모든 `adopt` 호출은 창을 만든 스레드에서 App 대여 밖에 실행되고, 고정 GPUI는 `GWLP_USERDATA`만 써 프로시저 교체와 충돌하지 않으며, 시스템 `comctl32.dll`이 세 함수를 이름으로 내보낸다.
- [미검증] 게임 점검 ⑤(검색 목록·획득함·아이템 메뉴·젬 링크·트리 창 클릭 시 게임 전경 유지), 실제 앱 실행 파일에서의 서브클래스 설치.

### E2단계: 오버레이 창 핸들과 HWND를 `OverlayWindow`로 묶기
- 자동 검사: `cargo fmt --all --check` 통과, `cargo clippy --workspace --all-targets -- -D warnings` 통과, `cargo test -p exile-app` 514 통과·0 실패, `cargo build -p exile-app --examples` 통과. `rg -n "close_overlay" crates/app docs/gpui-guide.md` 0건. `rg -n "WindowHandle<" crates/app/src`는 `overlay.rs` 안 3건과 설정 창 시험 함수의 반환형·인자 2건뿐이다.
- 에이전트 대조(reviewer 1회): 권고 1건, 잔여(수용). 진단 예제 전용 `open_overlay`는 예약한 `adopt` 작업에 핸들·HWND 사본을 남겨, `adopt` 실패 시 그 작업이 창을 닫고 호출자 쪽 `OverlayWindow`는 닫힌 창을 가리킨다. 단계 전 `(WindowHandle, Hwnd)` 반환과 같은 동작이다. 제품 경로는 해당하지 않는다: 임시 창은 `adopt`를 끝낸 뒤 값을 보관하고, `start`의 고정 패널은 `adopt` 작업이 `OverlayWindow`를 소유한 채 실패 시 닫으며 성공한 뒤에만 조정자를 만든다.
- [미검증] 게임 점검 ⑤·⑦(임시 창 열기·닫기, 설정 창 열기·닫기), `overlay_check` 예제 실행.

### 최종 전체 검사
- Z: 여유 공간 376 GB 확인 뒤 실행.
- `cargo build --workspace` 통과. `cargo clippy --workspace --all-targets -- -D warnings` 통과. `cargo fmt --all --check` 통과.
- `cargo test --workspace`: 첫 실행에서 이 작업이 건드리지 않은 `datapack-build`의 루프백 시험 3개가 실패하고 cargo가 다음 시험 바이너리로 넘어가지 않았다(`tree::tests::http_error_is_not_retried_and_leaves_no_index`, `tree::tests::downloads_selected_trees_and_compares_legacy_nodes_against_latest`, `wiki::tests::offline::local_fixture_keeps_listening_after_server_failure_until_client_completion`; 리뷰 M-13 계열). 바로 이어 `cargo test --workspace --no-fail-fast`로 다시 실행하자 19개 시험 바이너리 모두 1352 통과·0 실패·13 무시. 위 세 시험은 실행에 따라 결과가 달라진다.
- [미검증] 수동 게임 점검 ①~⑦ 전부(가이드 다음/이전 키, 지역 이동 진행 갱신과 해안 진입 시 선택 창, 가이드 파일 재로드 알림, 아이템 링크 레벨 항목과 클립보드, 임시 창 클릭 시 전경 유지(H-7), 트리 모드와 붙여넣기 휠 세션, 설정 창 열기·닫기).
