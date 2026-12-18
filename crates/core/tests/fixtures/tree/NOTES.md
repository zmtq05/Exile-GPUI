# 3.29.1 트리 시험 픽스처

- 출처: <https://raw.githubusercontent.com/grindinggear/skilltree-export/3.29.1/data.json> (GGG `skilltree-export`, 태그 `3.29.1`, 커밋 `8bd138b`).
- `../pob/fixed_build.xml`의 9개 `Spec`에서 `nodes`와 `masteryEffects` 쌍의 노드 번호를 모두 모아 원본에 있는 노드를 남겼다. 원본에 없는 동적 클러스터 노드 번호 23개는 추가하지 않았다.
- 원본의 `expansionJewel` 노드 42개, 남긴 노드가 속한 그룹, `nodes.root`, `constants.skillsPerOrbit`와 `constants.orbitRadii`를 남겼다. `out`·`in`·`groups`의 `nodes` 배열을 남긴 노드 번호로 거르고, 나머지 필드의 값은 원본 그대로다.
- 남긴 숫자 키 노드는 258개(`root` 별도), 그룹은 112개다. 클러스터 규칙 시험에 `expansionJewel.parent`가 있는 36931번과 없는 바깥 소켓 2491번을 사용한다.
- 태그에 라이선스 파일이 없다.

## 기대 집합: 에이전트 대조

- 일회성 Python 스크립트로 `fixed_build.xml`과 `data-3.29.1.json`을 별도로 읽었다. PoB 파서와 같이 `Tree/Spec`을 문서 순서로 읽고, 쉼표로 나눈 `nodes`를 집합으로, `{노드,효과}` 쌍을 쉼표로 연결한 `masteryEffects`를 번호 맵으로 만들었다. Rust 트리 집합 함수는 사용하지 않았다.
- JSON의 `root`는 건너뛰고 숫자 키를 노드 번호로 사용했다. `65536` 이상이거나 `expansionJewel.parent`가 있는 노드를 제외했다. 본 화면은 전직 노드를 제외하고, 두 스펙의 합집합에서 `65536` 미만이면서 자료에 없는 번호를 셌다. 교집합에서 특화 효과가 바뀐 번호는 유지 대신 추가로 분류했다.
- 숙련 순번은 원본 `masteryEffects` 배열의 순서대로 1부터 센다. 유지·추가는 현재 스펙, 제거는 이전 스펙에서 고른 효과를 썼다.
- 전직 단계는 혈통(`isBloodline`)이 아닌 전직 노드를 세고, 시작 노드가 아니면서 `isMultipleChoiceOption` 또는 `isFreeAllocate`인 노드를 빼고 2로 나눈 몫이다. 9개 스펙의 단계는 `0, 1, 1, 2, 2, 4, 4, 4, 4`였다. 단계마다 첫 스펙의 전직 노드를 바로 앞 단계와 비교했다. 앞 단계가 없으면 빈 집합을 썼다.
- `expected_sets.json`은 번호를 오름차순으로 기록한다. 본 화면의 Spec 7 → 8(문서 위치 6 → 7)은 유지 74, 추가 24, 제거 31, 누락 0이다. 전직 화면의 유지/추가/제거 수는 1번 `0/3/0`(Spec 2), 2번 `3/2/0`(Spec 4), 4번 `0/9/0`(Spec 6)이다. 3번에 해당하는 스펙은 없다.
- 트리 내용의 실게임 확인은 [미검증]이다. [소유자 점검표](../../../../../docs/owner-checks-todo.md)를 참조한다.
