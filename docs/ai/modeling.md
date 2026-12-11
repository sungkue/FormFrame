# modeling

op·필드: `formframe tool domain modeling --json`, `formframe tool describe --op <op> --json`. 좌표·단위·회전: [CONTRACT.md](CONTRACT.md).

| 항목 | 엔진 동작 |
|---|---|
| `make-model` 문법 | `formframe make-model spec` 또는 [make-model.md](make-model.md)가 문법 전체를 보여준다. 좌표는 +Y up, +Z front, 미터로 glTF·`shot`과 같다(축 변환 없음) |
| `retopo` 모드 | `skin_aware`(내장)와 `instant_meshes`(외부 Instant Meshes, `tool_path`)뿐이다. `voxel` 모드는 없다. 워터타이트 메시가 필요하면 `make-model`로 소스를 다시 만든다 |
| `mesh-polish` 단순화 | `simplify_target_ratio` 또는 `simplify_max_tris`가 있으면 베벨 대신 QEM 엣지 붕괴를 한다. 붕괴한 정점은 남는 끝점으로 합쳐지고 그 끝점의 위치·UV·노멀·스킨 값을 그대로 쓴다(값을 섞지 않음). 모프 타깃은 지워지고 `adjusted`에 `{"field":"model","got":{"targets":N,"weight_channels":N},"used":null,"why":"dropped_by_remesh"}`가 남는다 |
| `mesh-polish` 단순화 + 베벨 필드 | `mode`가 `auto`가 아니거나 `bevel_radius`·`grooves`·`part_rules`·`segments`·`sdf_resolution`·`taubin_iters` 중 하나가 있으면 오류 |
| `optimize_vertex_cache` | Forsyth 방식 점수로 삼각형 순서를 다시 매기고, 32칸 LRU 캐시로 잰 ACMR이 원래보다 나빠지지 않을 때만 새 순서를 쓴다 |
