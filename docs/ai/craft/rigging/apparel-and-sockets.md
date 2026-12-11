# 의상·갑옷·소품 부착: 휘는 것과 안 휘는 것
> 유연 의상 `weight_transfer` 대 경질 갑옷·무기 `rigid` 소켓 분기와 관통 면제 | op: `make-model`, `assemble`, `clip-edit`, `score`, `sample`, `shot` | 선행 무렌더 게이트: `score` gate `MESH_PEN` + 보조 `mesh_pairs` 게이트 + `sample` 팔 하강각 | 경계: `docs/ai/modeling.md`의 `assemble` 기본 예시, `skeleton-skin-deform.md`의 몸 리그 수정, `craft/physics/cloth-hair-oscillation.md`의 자락 흔들림은 가리키기만 한다.

H = `inspect` `height`(키트 1.70 m). 겨드랑이 높이 = T포즈 팔 단면 아랫면 y(키트 1.327 m), 허벅지 기준 = `sample @rest` `thigh` 머리 y(키트 0.777 m). 관통 = `score` gate `failures[]`의 `pair`·`max_val`(엔진 고정 cm, `min_depth_cm` 기본 0.3, 통과시키려고 올리지 않는다)·`focus_pos`. 팔 하강각 = `sample`의 `upper_arm.L`→`forearm.L` 머리 벡터 Δ의 3D 각 `asin(−Δy/|Δ|)`(수평 아래가 +). 측면 거상의 판 충돌 예측값이고 판정은 gate `mesh_pairs` 몸–판이다(앞으로 든 팔은 하강각이 작아도 판에서 멀어진다). 판 한계각 = 그 몸·판으로 돌린 측면 Z 스윕(5단)의 첫 관통 프레임 하강각 + 2°.

## 1단 — 의도 스위치 (3D Creative Coordinates)
| 좌표 | 이 카드에서 바뀌는 수치 |
|---|---|
| `[매체·연출 톤]` 시네마틱 | 몸통 띠 + 상완 띠(어깨·팔꿈치를 넘지 않는 0.18 m = 0.11 * H)까지 `weight_transfer`. 소매·자락 길이 한계(2단)는 그대로다. `cloth-hair-oscillation.md`의 `cloth_sway`·`bake_physics`는 흔들림만 더하고 몸 충돌 항이 없으며(`src/physics.rs`, skirt/sleeve 보조 본이 없으면 오류 `:692`) 관통을 없애지 않는다. 흔드는 부분은 bake 뒤 같은 gate로 다시 잰다. |
| `[매체·연출 톤]` 게임 런타임 | 몸통 띠(높이 0.13 * H)와 강체 판만 쓴다. 소매·자락 0개. |
| `[카메라 거리·스케일]` | ≤ 0.6 * H면 판–어깨 틈·칼날 방향을 근접 컷이 판정, ≥ 2 * H면 gate만. |
| `[질량·에너지 등급]` 보행 → 공격 | 보행(Idle·Walk)은 그립 관통 1.2~1.5 cm ≤ 그립 반경 1.6 cm라 그립 면제가 가능하다. 공격(Slash)은 그립 6.3 cm, pommel 3.7 cm, 검날 28.3 cm라 면제하지 않고 모션 카드로 넘긴다. |
| `[런타임 환경 체크]` Free Core | 모든 키가 공개 스키마에 있다 → 애드인 승격점 0개. |

## 2단 — 강약 배분표 (Precision Focus 20% vs Economy & Cheat 80%)
| 구분 | 부위 | 수치 기준과 수단 |
|---|---|---|
| 20% | 의상 윗단·아랫단 | 윗단 ≤ 겨드랑이 − 0.11 * H, 아랫단 ≥ y(thigh) + 0.084 * H. (키트 실측: 1.14 m·0.92 m에서 Idle·Walk PASS, 윗단 겨드랑이 − 0.063 * H는 0.7 cm FAIL.) |
| 20% | 판 부모 본 | 클립 세트 전부가 gate 몸–판 PASS일 때만 어깨판을 `chest`에 `rigid`로 붙인다. 측면 거상은 하강각 ≥ 판 한계각으로 미리 거른다. 넘는 클립은 4단 공식 3. (키트 실측 `hero.glb`+`aps_sh`: 스윕 첫 관통 35.2° → 한계 37°, 관통 최대 1.9 cm. Idle 81°·Walk 82°·Slash 54.5°. 앞으로 90° 든 프레임은 하강각 −7.5°인데 관통 0.) |
| 20% | 판 높이 | 셸 판(두께 0.004 m = 0.0024 * H)의 림 중심 y ≥ 어깨 윗면 − 0.011 * H. (키트 실측: `chest` `offset` y 0.12 m = 0.071 * H에서 Idle·Walk·Slash 판 관통 0, 0.10 m에서 0.3 cm.) |
| 20% | 그립 원점 | 손잡이 중심 = 프롭 원점 `(0,0,0)`, 날 = 프롭 +Y. (키트 실측: `hand.R` +Y `offset` 0.07 m = 0.041 * H에서 Idle·Walk pommel 0.) |
| 20% | 면제 검증 | 몸 이름을 쓴 면제 뒤에는 `exclude_pairs` 없이 `mesh_pairs`만 준 보조 게이트로 의상–소품 쌍을 다시 잰다. |
| 80% | 그립 표면 관통 | 클립마다 면제 없는 `max_val` ≤ 그립 반경(키트 1.6 cm)일 때만 `["Sword/grip","forma_mesh"]` 면제. 그러면 재시도 턴 0회. 초과(Slash 6.3 cm)면 면제하지 않거나 `{pair, frames}`로 구간만. |
| 80% | 의상 두께·여유 | 두께 0.005 m(0.003 * H), 여유 = 팔·몸 반경 + 0.015 m(0.009 * H). 두께·여유를 늘려도 Walk 1.7 → 2.2 cm로 줄지 않았다. gate PASS면 수정 0회. |

## 3단 — 자유도 분리 바닥선 (Locked vs Free DoF & Solver Reality)
| 대상 | Locked | Free | 근거 |
|---|---|---|---|
| `rigid` 프롭 | 부모 본 로컬에 고정, `offset` 0이면 원점 = 본 머리 | `offset`, `rot_deg`(Z·Y·X 곱, X 먼저), `scale`(배열) | `src/assemble.rs:4-23` |
| `weight_transfer` 의상 | 정점마다 가장 가까운 몸 정점 1개의 가중치 복사(상위 4개, 섞지 않음) | 배치 = 부모 월드 × `offset`. 월드 휴식 좌표 의상은 `parent_bone`·`offset` 없이 | `assemble.rs:241-248`, `:489` |
| 기증 메시 | 스킨이 여럿이면 오류 | `source_mesh` | `assemble.rs:170-194` |

| 사각지대·전제 | 실제 동작 | 대처 |
|---|---|---|
| 면제 문자열 | `exclude_pairs`는 이름 부분 문자열 양방향 비교이고 `mesh_pairs` 필터 뒤에 다시 적용된다(`src/mesh_bvh.rs:1193-1200`, `:1270-1282`). 몸이 `forma_mesh`면 `["Sword/grip","forma_mesh"]`가 `Coat/forma_mesh`–grip까지 지운다 | 보조 게이트는 `mesh_pairs`만 쓴다 |
| 프롭끼리 | 스킨 없는 프롭 쌍은 `mesh_pairs`에 적어야 검사하고, 휴식 기준선이 없어 주먹 속 손잡이가 0프레임부터 잡힌다(`:1285-1289`) | 그립 반경 규칙(2단) |
| `mesh_pairs`의 범위 | 메시 사이 쌍만 거른다. 몸 한 메시 안의 자기관통은 그대로 남는다 | Slash처럼 몸이 먼저 FAIL이면 의상–소품 쌍을 `failures[].pair`에서 따로 찾는다 |
| gate 응답 상한 | 1800바이트(`src/gate.rs:3`)라 `failures`가 약 7개에서 잘리고 나머지는 `omitted_count`로 숨는다(`:206-225`, `max_issues` 32로도 같음) | `omitted_count` > 0이면 `output_mode:"advisory"`의 `mesh_penetrations` 전체를 본다 |
| 셸 판 깊이 | 깊이 = 상대 표면 최근접 거리(`:1648-1666`)라 셸 안쪽 몸 정점은 판 반두께(0.2 cm < 0.3 cm)로 묶여 안 잡힌다 | 셸 판은 면제 대신 높이로 푼다 |
| `weight_edit` smooth | 쪼개진 정점(코트 verts/tris 1.92)이 따로 움직인다(긴 자락 4.4 → 24.9 cm) | 의상에 smooth 금지 |
| 소켓 축 | 본 로컬 +Y = 자식 방향. `hand.R`에서 날 +Y를 `rot_deg:[90,0,0]`으로 돌리면 T포즈 정면(+Z). `chest` 로컬은 월드와 같은 축 | (키트 실측: `offset` [0.2,0.12,0] → 판 원점이 `chest` 대비 월드 (0.2, 0.12, 0)) |
| 몸 전제 | 키트 `hero.glb`는 어깨 피벗이 0.087 * H 낮고 geodesic 시접 틈이 있다 | 몸 리그 수정은 `skeleton-skin-deform.md`에서 먼저 한다 |

## 4단 — 유파 대립 축 & 연동 보상 공식 (Rival Axes & Coupled Formulas)
[축 A: 시네마틱 변형 캐릭터 TD (다중 트위스트·측지선 정밀 분리)] vs [축 B: 게임 런타임 리거 (강체 소켓 치팅·경량 웨이트·관통 예외 페어링)]

| 선택 지점 | 축 A | 축 B | 키트 실측 |
|---|---|---|---|
| 팔을 드는 클립의 어깨 갑옷 | 교정 피벗 몸 + `upper_arm` 반관 가드(공식 3) | `chest` 단일 판 + 게임 클립의 측면 거상을 판 한계각까지로 제한. 넘는 클립만 가드 판본 모델 | 가드 관통 0·밀착 / `chest` 판 거상 FAIL(2단 판 부모) |
| 소매 | 상완 띠 `weight_transfer` | 0개 | Idle·Walk PASS / 해당 없음. 어깨–팔꿈치 소매는 Idle 0.9·Walk 1.1·거상 2.3 cm FAIL |
| 긴 자락 | 띠 + `cloth_sway` 천 카드(보조 본 필요, 관통은 안 풂, 1단) | 띠까지 | 다리별 패널 Walk 13.8 cm / 0 cm |

1. [축 A] If 아랫단 < y(thigh) + 0.084 * H → 허벅지 굴곡이 앞자락을 뚫고(+0.049 * H에서 0.5 cm), 다리 사이까지 내리면 자락이 좌우 허벅지 가중치로 갈라진다(4.4 cm) → Must 아랫단을 그 높이로 + 그 아래 흔들림은 `cloth_sway`(1단)로 (키트 실측: 0.92 m PASS. 다리별 `weight_transfer` 패널은 Walk 13.8 cm FAIL).
2. [축 A] If 윗단 > 겨드랑이 − 0.11 * H → 겨드랑이 몸 정점의 상완 가중치를 물려받아 자락이 팔과 들린다(0.7~0.9 cm) → Must 윗단 하향 + 소매는 어깨·팔꿈치를 넘지 않는 상완 띠(반경 = 팔 반경 + 0.009 * H) (키트 실측: 윗단 1.14 m PASS, 상완 띠 단독 Idle·Walk PASS, 어깨–팔꿈치 소매는 0.9~2.3 cm FAIL).
3. [축 A] If 판 한계각 위로 팔을 드는 클립에 `chest` 부모 판 → 팔이 판을 뚫는다(2단 판 부모) → Must 교정 피벗 몸의 `upper_arm`에 반관(half-tube) 가드(make-model: 사각 단면 `revolve` 관을 `cut(box)`로 절반)를 `rigid`로: 안쪽 반경 = 가드 구간 팔 최대 반경 + 0.003 m(0.0018 * H), 두께 0.005 m(0.003 * H), 림 평면이 팔 메시 축을 지나게 `offset` = [−(팔 축 − 본 선 높이), 가드 중심까지 거리, 0], `rot_deg` 0(관 축 = 본 +Y) + F0·F10·F30·F50 근접 컷(반두께 < 0.3 cm라 gate는 셸 사각지대, 3단) (키트 실측 `skeleton-skin-deform.md` 교정 몸: 길이 0.16 m(0.094 * H)·안쪽 0.056 m·`offset` [−0.007, 0.11, 0]에서 거상 클립 gate `MESH_PEN` 0, 계산 틈 0.2~0.5 cm ≤ 두께, 4컷 밀착·뚫림 없음. 돔 판(`rot_deg` [0,0,80])은 림 중심 틈 1.6 cm로 뜬다). 어깨 관절 위는 덮지 못한다: 클래비클이 없어 거상 전 구간에서 어깨를 따라갈 부모 본이 없다(엔진 한계, `skeleton-skin-deform.md` 3단).
4. [축 B] If 면제 쌍에 몸 메시 이름을 쓴다 → 같은 문자열을 가진 의상–소품 쌍까지 사라진다 → Must 보조 게이트 `mesh_pairs:[["Coat","Sword"],["Coat","Pauldron"]]`(면제 없이) (키트 실측: 손잡이가 코트 벽을 지나는 시험 조립에서 주 게이트는 Coat–grip을 지우고, 보조 게이트는 Coat–grip 0.8 cm FAIL).
5. [공통] If `pommel` 관통 > 0 → 손잡이 중심이 손 앞에 있다 → Must 관통 1 cm당 `hand` +Y `offset` 1.9~2.7 cm(0.011~0.016 * H) 후 재측정 (키트 실측: offset 0 / 0.04 / 0.07 m → Idle pommel 3.2 / 1.1 / 0 cm. Slash는 모션 문제로 3.7 cm).

| 상황 | 규칙 | 키 | 키트 실측 |
|---|---|---|---|
| 판 갑옷을 휘게 붙임 | 금지 | `mode:"weight_transfer"` | 0.9 cm, 판이 팔 따라 휨 |
| 자락을 넓혀 허벅지 회피 | 손 내측 간격까지만 | 아랫단 반경 | +0.02 m(0.012 * H)에서 손 1.0 cm |
| 판 관통을 면제로 해결 | 금지. 셸 판은 깊이 사각지대(3단)라 면제가 결함을 숨기고, `{pair, frames}` 구간 면제도 2 * H 컷에서 팔이 판을 깃처럼 뚫는 게 보인다 | `exclude_pairs` | 거상 클립 F0-7·F13-46·F54-60 면제 gate PASS, 같은 클립 2 * H 렌더 F30·F43 관통 보임 |

## 5단 — 감독 피드백 → 센서 처방 → 진단 시트 (Critique → Sensor Fix → Sheet)
1패스

| 감독 불만 | 센서와 임계 | 수치 처방 |
|---|---|---|
| "치마가 다리 사이에서 찢어져" | Walk gate `Coat(LeftThigh)<->Coat(RightThigh)` > 0.3 cm | 아랫단 ≥ y(thigh) + 0.084 * H |
| "코트가 팔 따라 올라가" | Idle gate 몸–Coat, `focus_pos` y ≥ 겨드랑이 − 0.11 * H | 윗단 ≤ 겨드랑이 − 0.11 * H |
| "팔 들면 어깨 갑옷이 팔에 박혀" | gate `mesh_pairs` 몸–Pauldron > 0.3 cm(판정). 측면 거상은 `sample` 하강각 < 판 한계각으로 미리 찾음 | 4단 공식 3(축 A) 또는 그 클립의 측면 거상을 한계각까지로(축 B) |
| "서 있는데 어깨 갑옷이 박혀" | 하강각 ≥ 판 한계각에서 gate 몸–Pauldron > 0.3 cm | 림 높이 +0.012 * H 단위로 올림 |
| "어깨 갑옷이 떠 있어" | 2패스 근접 컷의 림–어깨 틈 > 판 두께. 부모 오류는 `sample` Pauldron–부모 본 거리 변동 > 0.01 * H로 따로 잡는다(`chest` 부모면 변동 0이라 들뜸은 못 잰다) | 림 높이 −0.012 * H 단위로 내림 |
| "칼자루 끝이 손을 뚫어" | 몸–`Sword/pommel` > 0 | 관통 1 cm당 `offset` +Y 0.011~0.016 * H |
| "칼이 옷을 뚫는데 PASS래" | 보조 `mesh_pairs` 게이트, `omitted_count` > 0이면 advisory | 모션 카드로 회부 |

대표 체인(축 B): 의상·셸 판 모델링 → 부착 → 게이트 → 센서 → 근접 컷.
```json
{"op":"make-model","script":"c = revolve([(0.182,0.920),(0.178,0.960),(0.160,1.020),(0.155,1.080),(0.165,1.140),(0.160,1.140),(0.150,1.080),(0.155,1.020),(0.173,0.960),(0.177,0.920)], segs=32) | scale(1, 1, 0.62) | mat(\"cloth\", color=(0.25,0.32,0.45), roughness=0.85)\n","output":"aps_coat.glb","compact":true}
```
```json
{"op":"make-model","script":"_outer = sphere(0.09) | scale(1.2, 0.7, 0.9)\n_inner = sphere(0.086) | scale(1.2, 0.7, 0.9)\np = (_outer - _inner) | cut(box(0.4, 0.2, 0.4) | move(0, -0.1, 0)) | mat(\"steel\", color=(0.6,0.62,0.66), metallic=0.9, roughness=0.3)\n","output":"aps_sh.glb","compact":true}
```
```json
{"op":"assemble","model":"hero.glb","output":"aps.glb","attach":[{"model":"aps_coat.glb","mode":"weight_transfer","name":"Coat"},{"model":"aps_sh.glb","mode":"rigid","parent_bone":"chest","offset":[0.2,0.12,0],"rot_deg":[0,0,-25],"name":"Pauldron"},{"model":"sword.glb","mode":"rigid","parent_bone":"hand.R","offset":[0,0.07,0],"rot_deg":[90,0,0],"name":"Sword"}]}
```
```json
{"op":"score","model":"aps.glb","clip":"Walk","output_mode":"gate","mesh_penetration":{"exclude_pairs":[["Sword/grip","forma_mesh"]]}}
```
보조 게이트(면제로 가려진 의상–소품 쌍):
```json patch=score
{"mesh_penetration":{"mesh_pairs":[["Coat","Sword"],["Coat","Pauldron"]]}}
```
면제 0개면 그립 1.5 cm로 불합격(반경 1.6 cm 이하라 면제 조건 충족):
```json patch=score expect=fail
{"mesh_penetration":true}
```
Slash 보조 게이트: 몸 자기관통(Torso↔RightForeArm 5.0 cm)으로 이미 불합격이고, Coat–pommel 3.6 cm도 함께 잡힌다:
```json patch=score expect=fail
{"clip":"Slash","mesh_penetration":{"mesh_pairs":[["Coat","Sword"],["Coat","Pauldron"]]}}
```
팔 하강각 센서(Walk 전 프레임 ≥ 판 한계각이어야 `chest` 부모가 유효):
```json
{"op":"sample","model":"aps.glb","clip":"Walk","bones":["upper_arm.L","forearm.L","Pauldron","chest"],"frames":[0,8,16,24]}
```
판 한계각 스윕(측면 Z −80° → +45° 선형, gate `failures[].frames`의 첫 프레임이 첫 관통, 그 프레임과 직전 프레임의 하강각을 잰다):
```json
{"op":"clip-edit","model":"aps.glb","clip":"ANG","output":"aps_ang.glb","fps":30,"keyposes":[{"frame":0,"curve":"linear","bone_rot_deg":{"upper_arm.L":[0,0,-80]}},{"frame":10,"curve":"linear","bone_rot_deg":{"upper_arm.L":[0,0,-60]}},{"frame":30,"curve":"linear","bone_rot_deg":{"upper_arm.L":[0,0,-30]}},{"frame":50,"curve":"linear","bone_rot_deg":{"upper_arm.L":[0,0,0]}},{"frame":70,"curve":"linear","bone_rot_deg":{"upper_arm.L":[0,0,45]}}]}
```
```json patch=score expect=fail
{"model":"aps_ang.glb","clip":"ANG","mesh_penetration":{"mesh_pairs":[["forma_mesh","Pauldron"]]}}
```
```json patch=sample
{"model":"aps_ang.glb","clip":"ANG","frames":[8,9]}
```
```json
{"op":"shot","model":"aps.glb","clip":"Walk","frame":16,"width":400,"height":400,"look_preset":"studio_pbr","output":"aps_pd16.png","camera":{"pos":[0.75,1.55,1.06],"target":[0.2,1.35,0.36],"fov_deg":32}}
```
```json patch=shot
{"output":"aps_hand16.png","camera":{"pos":[-0.75,0.95,0.75],"target":[-0.28,0.79,0.26],"fov_deg":30}}
```
2패스: Walk F0·F16, 견갑·오른손 근접(거리 ≤ 0.6 * H, 2 * H 이상 컷은 gate만)과 정면.

| 표식 | 원인 |
|---|---|
| 판 림과 어깨 사이 틈 > 판 두께 | 림 높이 과다, 또는 `chest` 부모에서 팔을 내림 |
| 팔이 판을 깃처럼 뚫음 | `chest` 부모 + 측면 거상(하강각 < 판 한계각) |
| 가드 림과 팔 사이 틈 > 판 두께 | 가드 안쪽 반경이나 `offset` 높이 과다 |
| 판이 팔 옆으로 떨어짐 | 피벗 차 > 0.01 * H인 몸의 `upper_arm` 부모 |
| 자락의 쐐기 | 다리 사이 가중치 갈라짐 |
| 판이 소매처럼 늘어남 | `weight_transfer` 오용 |
| 칼날이 손등 쪽을 향함 | `rot_deg` 오류 |
| 손 조각남, 판 아래 상완의 세로 틈 | `hero.glb` 몸 geodesic 시접(`skeleton-skin-deform.md`). 이 카드 판정에서 빼고, 몸은 2패스 불합격 |

> 검증: 2026-12-09 절차적 의상·판·`assemble`·`clip-edit`·`score`·`sample`·`shot`. 대표 Walk gate PASS(그립 면제 1쌍), 보조 `mesh_pairs` Walk PASS, 면제 0개 FAIL(grip 1.5 cm), Slash 보조 FAIL(`omitted_count` 있음). 판 한계각·하강각은 2단 판 부모, 반관 가드는 4단 공식 3. 판 관통 Idle·Walk·Slash 0. `hero.glb` 몸의 손·상완 시접 틈은 판정 제외.
