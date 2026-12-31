# 개발 문서

[← README로 돌아가기](../README.md)

사용자가 읽는 문서는 저장소 README와 [데이터 출처와 라이선스 고지](user/notices.md)입니다. 나머지는 모두 개발용입니다. 작업 원칙은 [AGENTS.md](../AGENTS.md)에 있습니다.

## 개발 (`develop/`)

- [빌드와 로컬 실행](develop/build.md): 빌드, 검사, 커밋 전 개인정보 검사
- [앱이 쓰는 파일](develop/app-files.md): 설정과 기록 파일, `safety.json` 항목
- [상류와 다르게 둔 동작](develop/upstream-differences.md): Exile-UI와 일부러 다르게 만든 것
- [액트 가이드 용어집](develop/guide-glossary.md): 가이드 문장을 고칠 때 쓰는 한국어 이름

## 시험 (`testing/`)

- [게임 없이 시험하기](testing/simulation.md): 더미 창과 로그 재생
- [UI 검사](testing/ui.md): 위치 변화 검사와 스크린샷
- [수동 점검과 플랫폼 시험](testing/manual.md): 실게임 점검 창, 직접 실행하는 시험, 리눅스에서 Windows 테스트
- [실게임 점검 항목](testing/owner-checks-todo.md): 게임에서 직접 확인할 것
- [화면 감지 시간 재기](testing/capture-latency.md): CapsLock 반응 시간 측정
- [성능 측정](testing/performance.md): 벤치마크 실행과 입력 준비
- [형식 검증 트레이스](../tools/formal-traces/README.md): Rust 실행 기록과 TLA+ 모델 대조

## 릴리스 (`release/`)

- [앱 릴리스](release/app.md): 태그, 예행연습, 업데이트 manifest
- [데이터 팩 빌드와 공개](release/datapack.md): 게임별 빌드, 공개, 자동 갱신

## CI (`ci/`)

- [Dot 리뷰 게시 자동화](ci/dot-review-publisher.md): 설정과 요청 형식

## 남은 설계 (`designs/`)

- [PoE2 남은 작업](designs/2026-12-01-poe2.md)
- [아이템 정보 남은 설계](designs/2026-12-16-item-info.md)
