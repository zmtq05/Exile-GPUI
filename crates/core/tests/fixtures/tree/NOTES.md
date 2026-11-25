# 3.29.1 트리 시험 픽스처

- 출처: <https://raw.githubusercontent.com/grindinggear/skilltree-export/3.29.1/data.json> (GGG `skilltree-export`, 태그 `3.29.1`, 커밋 `8bd138b`).
- `../pob/fixed_build.xml`의 9개 `Spec`에서 `nodes`와 `masteryEffects` 쌍의 노드 번호를 모두 모아 원본에 있는 노드를 남겼다. 원본에 없는 동적 클러스터 노드 번호 23개는 추가하지 않았다.
- 원본의 `expansionJewel` 노드 42개, 남긴 노드가 속한 그룹, `nodes.root`, `constants.skillsPerOrbit`와 `constants.orbitRadii`를 남겼다. `out`·`in`·`groups`의 `nodes` 배열을 남긴 노드 번호로 거르고, 나머지 필드의 값은 원본 그대로다.
- 남긴 숫자 키 노드는 258개(`root` 별도), 그룹은 112개다. 클러스터 규칙 시험에 `expansionJewel.parent`가 있는 36931번과 없는 바깥 소켓 2491번을 사용한다.
- 태그에 라이선스 파일이 없다. 재배포 허용 여부는 Q12 [미검증]이다.
