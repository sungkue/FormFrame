# rigging

op·필드: `formframe tool domain rigging --json`, `formframe tool describe --op <op> --json`. 이름 참조(`#N`, `@rest`)·좌표: [CONTRACT.md](CONTRACT.md).

| 항목 | 엔진 동작 |
|---|---|
| `inspect` 경로 | `deep: true`는 전체 정점 디코드, `deep: false`는 경량 경로. 생략하면 파일 > 512 KiB, 이미지 있음, 정점 > 4096, 삼각형 > 8192 중 하나면 경량 경로(JSON 청크만 읽음, 결과 `fast_path: true`). 데몬 캐시에 이미 있는 모델은 캐시에서 읽는다 |
| 같은 이름 | 같은 이름의 본이 둘 이상이면 이름 참조는 `ambiguous bone <name>` 오류. `#<노드 인덱스>`로 가리킨다 |
| `rig` 본 축 | 생성한 모든 본의 로컬 +Y가 head→tail 방향, 본 축은 오른손 좌표계(det = +1) |
| `rig` 스킨 | glTF `JOINTS_0`/`WEIGHTS_0`, 정점당 최대 4영향, 합 1로 정규화 |
| `binding: "geodesic"` | 메시를 복셀화하고 26-이웃 복셀 그래프에서 본별 다익스트라 최단 거리로 웨이트를 계산한다. 한 복셀보다 좁은 빈틈은 통과하지 못한다 |
