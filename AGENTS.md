# 에이전트 작업 안내

## GPUI 작업 전 필독

- [GPUI 실전 가이드](docs/gpui-guide.md)를 먼저 읽는다. 기준은 Zed `b54cc1d0acc8fe3f7581721ee1195516e7581f9d`이며, crates.io의 같은 버전 번호나 최신 문서로 대체하지 않는다.
- 이 폴더에는 Phase 0 Rust workspace(`Cargo.toml`, `crates/core`·`platform`·`app`)가 있다. 가이드의 업스트림/외부 사용례는 실제 코드지만, Phase 0 범위를 넘는 `crates/app`의 UI 등 프로젝트 경로는 [설계](docs/designs/exile-gpui.md)의 계획이다. 구현 시 manifest와 lockfile부터 대조한다.
- API에서 확인된 사실, 외부 사용례, 프로젝트 설계 요구를 구분한다. 리뷰 중인 구현이나 외부 프로그램의 동작을 검증 없이 모범 사례로 승격하지 않는다.
- v1 오버레이는 게임의 전경을 가져오지 않는 설계다. 일반 GPUI 예제의 창 활성화·포커스 설정을 그대로 복사하지 않는다. Win32 창 처리는 설계상 `platform`, GPUI는 `app`의 책임이다.
- 제품 코드·의존성·기존 사용자 변경·스테이징 상태를 보존한다. 요청 없는 커밋·푸시를 하지 않는다. 실행하지 않은 빌드·UI·IME 검증을 통과했다고 기록하지 않는다.
