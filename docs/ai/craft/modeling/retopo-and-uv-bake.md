# 리토포 강약 배분과 UV·베이크 보상
> 스킨드 캐릭터·소품 로우폴리화 | op: `retopo`, `mesh-polish`, `bake-maps`, `mesh-qa` | 선행 무렌더 게이트: `retopo` 응답 `faces_after`·`mesh_health` + 판정 클립 `score` full 모드 `mesh_penetrations[]` | 경계: `docs/ai/modeling.md`의 QEM 설명·레시피 2는 반복하지 않고 가리키기만 한다.

H = `inspect` `height`(키트 1.70 m). 감축비 = `faces_after` / 원본 하이 삼각형 수(키트 8,555). V/T = `inspect`(`compact: true`) `mesh_nodes[].verts / tris`. 화소 크기 s = `2 * d * tan(fov_deg / 2) / height_px`(d 카메라 거리, 기본 `fov_deg` 38, `src/shot/camera.rs:338`). 기준 하이 = 원본 표면을 용접하고 `assemble` `weight_transfer`한 스킨 하이(remesh·retopo 전, 아래 `rt_skin.glb`). 판정 클립 = 기준 하이로 모든 클립에 `score` full 모드를 돌려 `mesh_penetrations[].max_depth_cm`이 가장 큰 클립(키트 Slash, Walk·Idle은 `[]`). 변형 판정 = 판정 클립 full 모드 `mesh_penetrations[].pair` 중 기준 하이에 없던 쌍 0건 + 이동 클립 `score` gate PASS.

## 1단 — 의도 스위치 (3D Creative Coordinates)
| 좌표 | 이 카드에서 바뀌는 수치 |
|---|---|
| `[매체·연출 톤]` 사실 셰이딩 | `crease_angle_deg`를 생략하고 노멀맵을 굽는다. 생략해도 45° 이상 crease는 보호·핀 고정된다(`src/retopo.rs:1547`, `:674`, `:801`). |
| `[매체·연출 톤]` 각진 로우폴리 | `crease_angle_deg` 30. 값을 주면 보호·핀 범위가 30°로 넓어지고, 노멀이 분할되며(`:1051`), crease 변 비용이 `max(joint_protect, 8)`이 된다(`:623`, `:727`). |
| `[카메라 거리·스케일]` 화면 오차 | QEM `max_geometric_error` ≤ 8 * s. 카메라가 가까우면 s가 줄어 허용 이동량이 준다(키트 d 4 m, 640 px, s 0.0043 m: 8 s = 0.034 m(0.02 * H)는 감축비 0.559·`shape-diff` PASS, 16 s는 slice 폭 오차 15.0%로 FAIL). |
| `[질량·에너지 등급]` 팔을 몸통 앞으로 넘기는 클립 | 이 클립이 판정 클립이 된다. 이동 클립만 재면 바닥이 낮게 나온다(키트: 원본 표면 1,711 tris는 Walk PASS인데 Slash에 기준 하이에 없던 `Head<->RightUpperArm` 17.3 cm). |
| `[질량·에너지 등급]` 스킨 없는 정적 소품 | `mesh-polish` QEM이 이긴다. `align_joint_loops`는 무효이고, `joint_protect`는 솔기·경계·비다양체 정점에만 곱해진다(`:719-725`, 키트 하이 0.20에서 1 → 8: drift 1.49 → 4.36%). |
| `[런타임 환경 체크]` Free Core | 기준: 쓰는 op가 전부 코어인가. 그렇다, 승격점 0. `mode:"instant_meshes"`는 외부 실행 파일이 필요해 제외. |

## 2단 — 강약 배분표 (Precision Focus 20% vs Economy & Cheat 80%)
| 구분 | 영역 | 수치 기준과 수단 |
|---|---|---|
| 20% | 팔-몸통·다리 사이 실루엣 | 변형 판정(머리말)을 처음 깨는 삼각형 수가 바닥이다. 깨지면 삼각형 수를 +15% 올린다(키트 정화 소스: 1,300 PASS, 1,100은 Walk `Torso<->RightForeArm` 15.6 cm와 Slash 새 쌍 `Torso<->LeftForeArm` 18.8 cm로 FAIL). 쌍 깊이 Δ는 판정에 쓰지 않는다(3단 사각지대). |
| 20% | 손·주먹 | cpu 시트에서 손이 기준 하이처럼 엄지와 주먹으로 읽혀야 한다. 영역별 예산 키가 없어 정화 소스 retopo는 1,710·2,200·3,000 tris 모두 손이 파편이다(키트 Walk F10, d 2.9 m, 640 px). d ≤ 2.9 m 컷이면 축 B(6,827 tris)를 쓰거나 손을 엔진 밖에서 리토포하고, 더 멀면 80%로 둔다. |
| 20% | 어깨·팔꿈치·무릎 고리 | 다중 영향 정점 변 비용 × `joint_protect`, 변 비용 × `(1 + align_joint_loops * orth² * b)`, b = 1(다중 영향)·0.5(단일 영향)(`src/retopo.rs:719-760`). |
| 20% | 로우 출력 위생 | `retopo` 응답 `mesh_health.non_manifold_edges` 0, `angle_histogram.lt_5 / triangle_count` ≤ 1%(키트 정화 경로 14/1,710 = 0.8%, 원본 표면 경로 222/1,711 = 13.0%). |
| 80% | 평탄면 배치·음영 | QEM 배치와 원본 하이 노멀맵에 맡긴다(cpu 판독). 변형 판정 PASS면 재시도 턴 0회. |
| 80% | 마모 | `edge_wear`는 `strength`만 4단 공식으로 정하고 나머지는 기본값으로 둔다. 재시도 턴 0회. |
| 80% | 발바닥·안쪽 면 | 영역별 예산 키가 없다. 비가시부 삭제는 엔진 밖에서 하고 엔진 안은 전역 감축에 맡긴다. 재시도 턴 0회. |

## 3단 — 자유도 분리 바닥선 (Locked vs Free DoF & Solver Reality)
| 대상 | Locked | Free | 솔버 실제 동작 |
|---|---|---|---|
| UV 솔기·하드 노멀 정점 | `mesh-polish` `preserve_uv_seams`·`lock_borders`(기본 true, `src/mesh_simplify.rs:419-420`)가 이동을 금지한다. | 나머지 끝점 붕괴 | 분할 노멀 정점은 두 키가 false여도 고정이다(V/T 1.77: 0.25 요청에 0.949). 먼저 forma `smooth`로 용접한다(V/T 0.69). |
| 이동량 | `max_geometric_error` | 생략 시 무제한 | 누적 반경 상한(`:151-153`). 무제한이면 키트에서 `max_error_used` 1.24 m(0.73 * H). |
| 관절 정점 | 없음(비용 가중) | 전부 | 줄일 변이 없으면 멈춘다(`src/retopo.rs:1014-1016`): `faces_after` > 목표가 신호. |
| 볼륨 | Taubin λ 0.50 + 닫힌 메시 부피 복원(`:455-523`) | - | `purify_stats.volume_drift_pct` > 3%면 `smooth_iters` 0(키트 원본 표면 A 옵션 0.20 실측: 5.67 → 1.56%). |
| 슬리버 | `purify_slivers`(기본 켜짐)·`edge_flip_iters`(기본 4, 최대 20, `:1551-1552`) | - | 두 키는 `lt_5`를 움직이지 못했다(원본 표면 1,711 tris `edge_flip_iters` 4 → 20: 222 → 222, 정화 소스 `purify_slivers` 끔 14). 슬리버는 소스 `remesh`로 없앤다. |

- 사각지대: `MESH_PEN` 쌍 깊이는 삼각형의 최대 가중 본 라벨에 좌우돼(`src/mesh_bvh.rs:1101-1118`) 형상이 같아도 바뀐다(`weight_transfer`만으로 `LeftUpperArm<->RightUpperArm` 2.5 → 24.4 cm, 같은 1,710 tris가 용접 16.5·`unwrap_uv` 후 12.1 cm, 8,000 tris만 Δ 0, 1,300~3,000 tris는 +5.8 cm 이상). 그래서 쌍 집합만 비교한다. gate `failures[]`는 1,800 B에서 잘리므로(`src/gate.rs:3`, `omitted_count`) 쌍은 full 모드로 읽는다. `JITTER`·`POPPING`은 본 운동만 재서 감축 판정에 쓰지 않는다. `shape-diff`는 휴식 자세만 본다.
- `mesh-qa` stage 4의 `SHADING_PINCH`·`NOISY_OVERDETAIL`·`CURVATURE_SPIKE`는 로우에서 늘 실패한다. `NON_MANIFOLD`·`NOT_WATERTIGHT`·`TEXEL_DENSITY_CV`가 있으면 불합격이다.
- 엔진 한계: `unwrap_uv`는 삼각형당 차트(`src/retopo.rs:1163-1165`, V/T 3.0, 커버리지 31.7%)라 베이크 검수용이고 출하 UV는 엔진 밖에서 만든다. `shot` gpu는 베이크 노멀맵을 검은 파편으로 그린다(원인 미확인). `renderer:"cpu"`로 고정한다.

## 4단 — 유파 대립 축 & 연동 보상 공식 (Rival Axes & Coupled Formulas)
[축 A: 캐릭터 변형 TD (관절 3루프·등척성 지오메트리 보존)] 대 [축 B: 실시간 최적화 TA (공격적 QEM·Forsyth 캐시·마모 베이크 눈속임)]

| 결정 지점 | 축 A가 고르는 것 | 축 B가 고르는 것 |
|---|---|---|
| 감축 op | `retopo` `skin_aware`(최적 위치, 관절 가중) | `mesh-polish` QEM(끝점 붕괴, `optimize_vertex_cache` 기본 true) |
| 바닥 | 변형 판정(머리말) | `max_geometric_error` ≤ 8 * s |
| UV | 베이크 검수용 아틀라스(출하 UV는 엔진 밖) | 원본 UV 보존 |
| 스킨 없는 정적 소품 | 효과 없음 | 용접 후 QEM(키트 `prop_raw` 0.3 요청: 용접 전 1.0, `smooth(angle=180)` 후 0.403·ACMR 1.13 → 1.08) |

- [축 A] If 원본 표면 하이(NM 48, 슬리버 13.0%)를 0.20(1,711 tris)으로 감축 → Slash 새 쌍 `Head<->RightUpperArm` 17.3 cm(Walk PASS), `mesh-qa` `NON_MANIFOLD`·`NOT_WATERTIGHT` → Must 소스를 forma `remesh(voxel_size=0.0176 * H)`(0.03 m)로 정화 + 원본 하이에서 노멀 베이크로 세부 복원(키트: 5,472 tris(2,736 사각면) → 1,710, NM 0, Slash 새 쌍 0). 손실: remesh가 겨드랑이를 메운다(`Torso<->RightForeArm` 10.1 → 15.0 cm, cpu Slash F25 쐐기 접힘). voxel 0.0147 * H는 1,710 tris `lt_5` 3.1%, 1,500 tris Walk FAIL 29.5 cm.
- [축 B] If `simplify_target_ratio` 0.25를 상한 없이 → `achieved_ratio` 0.356, 다리가 붙어 Walk `MESH_PEN` 34.3 cm → Must `max_geometric_error` = `0.01 * H`(0.017 m) + 감축비 0.80 수용(Walk PASS, Slash 쌍 집합·깊이 기준 하이와 동일, ACMR 1.385 → 0.759). 더 줄일 몫은 축 A로 넘긴다.
- [축 B] If 하이 평면 변 이면각 θ(원통 N분할이면 360/N°) > 1.8° → 곡률 맵이 몸 전체를 볼록으로 칠한다(`src/mesh_qa.rs:336`, `src/bake.rs:438`: curv = 0.5 + 0.5 · θ/45, convex > 0 ⇔ θ > 1.8°. 키트 대표 체인 곡률 p50 0.686, 마모 픽셀 98.6%) → 손실: 진짜 모서리만 닳는 신호가 묻힌다 → Must 하이를 forma `remesh(voxel_size=0.0082 * H)`(0.014 m)로 다시 만들어 θ를 낮춘다(같은 로우에 p50 0.545, 마모 66.8%) + 틴트 `0.55 * strength * convex(p50)` ≤ 0.06이 되게 `strength`를 정한다(convex = (curv − 0.52) / 0.48, `src/bake.rs:555-559`. 키트 0.65 → 0.3: 0.124 → 0.057).

| 상황 | 규칙 | 키 | 키트 실측 |
|---|---|---|---|
| 분할 노멀로 V/T가 용접 상태(0.5~0.7)보다 크다 | QEM이 멈춘다. forma `smooth(angle=180)`로 다시 익스포트한다. | `reduction_pct`, `achieved_ratio` | V/T 1.77: `retopo` 감축 15.9%, `mesh-polish` 0.949. V/T 0.69: 정상 |
| 하드서피스 소품 용접 | `smooth(angle=60)`으로 60° 넘는 모서리만 분할로 남기고 용접한다. 180°는 상자 모서리 음영까지 뭉갠다. | `smooth(angle)` | `prop_raw` 0.3 요청: 60° 0.410(ACMR 1.146 → 1.098), 180° 0.403 |
| `mode:"voxel"` | 출력이 `(x, z, -y)`로 회전하고 목표를 무시한다(`src/retopo.rs:1270-1350`). 정화는 forma `remesh`로 한다. | `voxel_size` | hero y 0..1.7 → z −1.69..0, 600 tris 고정 |
| 다른 표면 하이로 베이크 | 기본 `cage_distance`(대각선 × 0.05, `src/bake.rs:321`)로 굽고 cpu로 판독한다. | `high`, `low`, `renderer` | 정화 로우 + 원본 하이: cpu 매끈, gpu 파편 |

## 5단 — 감독 피드백 → 센서 처방 → 진단 시트 (Critique → Sensor Fix → Sheet)
1패스

| 감독 불만 | 센서: 호출·필드·임계 | 수치 처방 |
|---|---|---|
| "겨드랑이에 막" | 판정 클립 `score` full 모드 `mesh_penetrations[].pair`에 기준 하이에 없던 쌍 ≥ 1, 또는 이동 클립 `score` gate `status` FAIL | 삼각형 수 +15%(키트 1,100 → 1,300) |
| "안 줄어" | `retopo` `faces_after` > 목표 / `mesh-polish` `achieved_ratio` > 요청 | `inspect` V/T 확인 후 forma `smooth(angle=180)` |
| "실루엣이 녹았어" | `mesh-polish` `max_error_used` > 8 * s, 또는 `shape-diff` `passed` false(slice 폭 오차 > 8%) | `max_geometric_error` 8 * s |
| "하얗게 닳았어" | `bake-maps` `export_pngs` 곡률 PNG에서 base_color 합 > 0인 픽셀의 convex p50으로 `0.55 * strength * convex` > 0.06 | `strength` = 0.06 / (0.55 * convex p50) |
| "텍스처 번짐·구멍" | `mesh-qa` stage 4 `result.gate.failed_checks`에 `TEXEL_DENSITY_CV`·`NON_MANIFOLD`·`NOT_WATERTIGHT` | 소스 forma `remesh(voxel_size=0.0176 * H)` 정화 |

```json
{"op":"forma","args":["eval","--no-strict","-o","rt_high.glb","-"],"stdin":"part = load(\"hero_static.glb\") | smooth(angle=180)"}
```
```json
{"op":"assemble","model":"hero.glb","output":"rt_skin.glb","hide_meshes":["forma_mesh"],"attach":[{"model":"rt_high.glb","mode":"weight_transfer","name":"body"}]}
```
```json
{"op":"forma","args":["eval","--no-strict","-o","rt_clean.glb","-"],"stdin":"part = load(\"hero_static.glb\") | remesh(voxel_size=0.03) | smooth(angle=180)"}
```
```json patch=assemble
{"output":"rt_cskin.glb","attach":[{"model":"rt_clean.glb","mode":"weight_transfer","name":"body"}]}
```
```json
{"op":"retopo","model":"rt_cskin.glb","output":"rt_low.glb","mode":"skin_aware","target_faces":1711,"smooth_iters":0,"unwrap_uv":true}
```
```json
{"op":"score","model":"rt_low.glb","clip":"Walk","output_mode":"gate"}
```
판정 클립의 기준 하이 쌍 집합(6쌍, 전부 실제 접촉이라 FAIL):
```json expect=fail
{"op":"score","model":"rt_skin.glb","clip":"Slash"}
```
```json expect=fail patch=score
{"model":"rt_low.glb"}
```
```json expect=fail
{"op":"mesh-qa","model":"rt_low.glb","style":"organic","stage":4}
```
```json
{"op":"bake-maps","high":"rt_high.glb","low":"rt_low.glb","output":"rt_baked.glb","maps":["base_color","normal","ao","curvature","cavity"],"size":1024,"edge_wear":{"strength":0.3},"export_pngs":true}
```
이동 클립만 보면 속는 원본 표면(Walk PASS, Slash 새 쌍):
```json patch=retopo
{"model":"rt_skin.glb","unwrap_uv":false,"output":"rt_raw.glb"}
```
```json patch=score
{"model":"rt_raw.glb","clip":"Walk","output_mode":"gate"}
```
```json expect=fail patch=score
{"model":"rt_raw.glb"}
```
바닥 아래(1,100 tris):
```json patch=retopo
{"target_faces":1100,"unwrap_uv":false,"output":"rt_f11.glb"}
```
```json expect=fail patch=score
{"model":"rt_f11.glb","clip":"Walk","output_mode":"gate"}
```
축 B(무제한 FAIL → `0.01 * H` 상한 PASS):
```json
{"op":"mesh-polish","model":"rt_skin.glb","output":"rt_qem.glb","simplify_target_ratio":0.25}
```
```json expect=fail patch=score
{"model":"rt_qem.glb","clip":"Walk","output_mode":"gate"}
```
```json patch=mesh-polish
{"max_geometric_error":0.017,"output":"rt_qem17.glb"}
```
```json patch=score
{"model":"rt_qem17.glb","clip":"Walk","output_mode":"gate"}
```
```json expect=fail patch=score
{"model":"rt_qem17.glb"}
```
2패스
```json
{"op":"shot","model":"rt_baked.glb","clip":"Walk","frame":10,"output":"rt_sheet.png","width":640,"height":640,"look_preset":"modeling_catchlight","renderer":"cpu","camera":{"pos":[1.9,1.3,2.3],"target":[0,0.88,0.15]}}
```
```json patch=shot
{"clip":"Slash","frame":16,"output":"rt_sheet_front.png","camera":{"pos":[0,1.1,3.2],"target":[0,0.9,0]}}
```
판독: 정면 시트는 기준 하이의 `Torso<->*ForeArm` 쌍 `peak_frame`(키트 Slash F16)으로 찍는다. 팔-몸통 틈으로 배경이 기준 하이처럼 보이면 통과, 틈이 면으로 메워졌으면 1패스 "겨드랑이에 막" 처방(삼각형 수 +15%). 3/4 시트(Walk F10)에서 손이 파편이면 2단 손 행을 따른다. 몸통이 검은 파편이면 `renderer`가 cpu인지 먼저 보고, cpu에서도 어깨에 검은 점이면 `non_manifold_edges`를 확인한다. 몸통이 기준 하이보다 밝으면 1패스 틴트 식 `0.55 * strength * convex p50` > 0.06으로 `strength`를 다시 정한다. `shading:"flat"` 한 장으로 폴리곤과 텍스처 원인을 가른다.

> 검증: 2026-12-09, 키트 hero(H 1.70), cpu. 기준 하이 Slash 6쌍(T<->RF 10.1 cm @F16). 정화 체인 1,710 tris Walk PASS·Slash 새 쌍 0·mesh-qa 마감 센서 3개만 실패·lt_5 14. 원본 표면 1,711 Slash 새 쌍 17.3 cm. 1,100 tris Walk FAIL 15.6 cm. QEM 무제한 0.356 FAIL 34.3 cm, 0.017 m 0.798 PASS·Slash Δ 0. QEM 8 s shape-diff PASS, 16 s FAIL.
