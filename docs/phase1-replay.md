# Phase 1A 오프라인 재생 결과

- 날짜: 2026-11-09
- 패치: `3.29.3.4`
- `guide/act-1.toml`부터 `act-10.toml`까지 변환 결과를 그대로 복사했다. 541단계이며, 변환 경고 52개(확정하지 못한 몬스터 이름 7개는 텍스트 유지)가 있었다. 가이드 내용은 수정하지 않았다.

## 실행 명령

```text
npm.cmd ci --prefix tools/extract
npm.cmd run --prefix tools/extract routes
cargo run -p datapack-build -- --patch 3.29.3.4 tables
cargo run -p datapack-build -- --patch 3.29.3.4 convert-route
cargo run -p datapack-build -- --patch 3.29.3.4 pack
cargo run -p datapack-build -- check --pack dist/exile-gpui-data-3.29.3.4
cargo run -p datapack-build -- replay --pack dist/exile-gpui-data-3.29.3.4
```

기존 `build/raw/3.29.3.4/`를 사용했고 CDN은 다시 받지 않았다. 모든 명령의 종료 코드는 0이다. 팩은 `dist/exile-gpui-data-3.29.3.4/`에 생성했다. `check` 진단은 0개다.

최종 검토 수정 후 `pack`, `check`, `replay`를 다시 실행했다. 모두 종료 코드 0이며, 조건 16가지와 변형 3가지의 재생 실패는 0개다.

진행 규칙을 수정했다. 현재 완료 지역 재진입은 뒤로 찾고, 표시가 완료 위치보다 앞서면 표시에서 다음 지역 구간을 찾는다. 마을은 완료 위치 바로 다음 단계일 때만 완료 위치도 옮기며, 나머지는 표시만 옮긴다. `TownRoundTrip`은 현재 지역 자체가 마을이면 왕복을 삽입하지 않는다.

## 재생 합계

조건 16가지와 변형 3가지, 총 48회 전체 경로를 재생했다. CLI 원출력은 다음과 같다.

```text
실패 수: 0
```

| 변형 | 전체 경로 재생 수 | 실패 수 |
| --- | ---: | ---: |
| `Plain` | 16 | 0 |
| `TownRoundTrip` | 16 | 0 |
| `Reentry` | 16 | 0 |
| 합계 | 48 | 0 |

막별 합계는 48회 전체 경로에서 발생한 실패 수다. 각 막을 독립 실행한 횟수가 아니다.

| 막 | 실패 수 |
| --- | ---: |
| 1 | 0 |
| 2 | 0 |
| 3 | 0 |
| 4 | 0 |
| 5 | 0 |
| 6 | 0 |
| 7 | 0 |
| 8 | 0 |
| 9 | 0 |
| 10 | 0 |
| 합계 | 0 |

실패 목록: 없음(0개). 따라서 조건 조합·변형·단계·지역별 실패 항목도 없다.

실패 0개이므로 성공 기준 1의 오프라인 판정을 통과했다. 실제 게임 실행 검증을 뜻하지 않는다.
