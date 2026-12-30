# exile-leveling 사본

- 출처: https://github.com/HeartofPhos/exile-leveling
- 커밋: `b7b2dd0ed62ae25cf55c74085fa64a1f4d7cf4ba`
- 라이선스: MIT (`LICENSE`)
- 폴더 구조는 원본 `common/` 아래를 그대로 둔다. 아래 "고친 곳" 외에는 원본 그대로다.

## 고친 곳

1. `common/src/route-processing/index.ts`
   - 182-183행: 줄 번호 추적용 `let sourceLine = 0;` 추가.
   - 197-198행: `push`가 만드는 `FragmentStep`에 `sourceLine`(원문 줄 번호, 0부터)과 `areaAfter`(그 줄을 처리한 직후의 `state.currentAreaId`)를 기록. 하위 단계도 같은 `push`를 쓰므로 똑같이 기록된다.
   - 228행: 줄 루프에서 `sourceLine = lineIndex;`.
   - `parseRoute`는 문장의 일부만 남아도 첫 해석 오류를 막과 줄 번호와 함께 던진다. 첫 단계가 비활성인 조건에서는 시작 간선을 건너뛴다.
2. `common/src/types.d.ts` 77-79행: `RouteData.FragmentStep`에 `sourceLine: number`, `areaAfter: GameData.Area["id"]` 추가.
3. `common/src/route-processing/types.d.ts` 1행: 원본의 `import { GameData } from "../src/types"; import { Fragments } from "./fragment/types";`는 트리에 없는 경로(`../src/types`, `./fragment/types`)를 가리킨다. `import type { Fragments, GameData } from "../types.js";` 한 줄로 고쳤다. 이 파일은 다른 곳에서 쓰이지 않는다.
4. `common/src/route-processing/fragment/index.ts`에서 알 수 없는 조각 이름과 빈 인수를 오류로 기록한다. `dir`은 안전한 정수 범위의 십진 각도인지 확인한다. `quest`는 보상이 해당 퀘스트에 속하고 중복되지 않는지 검사한다. `ascend`는 지역을 이동하기 전에 미궁 난이도를 검사한다.
