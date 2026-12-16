# 에이전트 작업 안내

- **Git·보존:** `Exile-UI/`, `KakaoClient*.txt`, 루트 미추적 CSV·도구는 수정하지 않는다. 실제 게임 로그 원문·캐릭터명·계정·채팅은 코드·문서·픽스처·커밋에 옮기지 않는다.
- **단순성:** 요청을 만족하는 가장 단순한 형태로 구현한다. 테스트용 단일 구현 trait·래퍼나 대형 OS 모의 객체를 만들지 않는다. 완료된 계획서·설계서를 워킹 트리에 남기지 않는다.
- **환경:** `target/` 밖(예: `%LOCALAPPDATA%\Exile-GPUI`)에서 실행 중인 `exile-gpui.exe`는 절대 종료하지 않는다. 빌드·시험 전 `target/` 안에서 실행 중인 `exile-gpui.exe`만 종료한다(별도 `CARGO_TARGET_DIR`로 우회 금지). 전체 빌드 전 Z: 여유 공간을 확인한다.
- **검증 보고:** 자동 검사·코드 대조·소유자 게임 보고를 구분하고, 실행하지 않은 항목은 `[미검증]`으로 적는다.
- **Win32·FFI:** OS 콜백에서 `App`·창을 동기 갱신하지 않고 foreground executor로 미룬다. foreground 스레드에서 블로킹 OS 호출을 하지 않는다. non-null로 문서화된 OS 값도 null을 검사하고, OS에 넘긴 포인터 메모리는 OS가 쓰는 동안 살린다. 새·수정 `unsafe` 블록에 `SAFETY` 주석을 단다.
- **GPUI·타입:** 저장하는 콜백·task는 `WeakEntity`를 캡처한다. GPUI 버그 우회 코드 옆에 업스트림 이슈 링크를 남긴다. 직접 쓴 `PartialEq`·`Hash`·캐시 키는 구조체를 분해하고, 자체 enum은 `_` 없이 매치한다.
- **공용 UI:** 공용 문구는 `crates/app/src/copy.rs`, 색·크기·기호는 `crates/app/src/ui/theme.rs`, 부품 목차는 `crates/app/src/ui/widgets/mod.rs`에서 먼저 찾는다. 같은 뜻의 문구나 모양을 화면마다 새로 만들지 않는다.
- **테스트:** 회귀 테스트를 먼저 써서 실패를 확인하고, 새 테스트는 대상 코드를 깨뜨려 실패하는지 본다. wall-clock 단언·sleep 대기 대신 채널·스케줄러 시계를 쓴다.
