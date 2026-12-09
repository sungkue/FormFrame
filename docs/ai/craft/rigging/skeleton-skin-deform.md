# 골격 축·스킨 변형: 어깨·고관절 20% 집중
> 자동 리그의 피벗·결합·가중치 분리·트위스트를 확장 ROM과 근접 렌더로 검증 | op: `rig`, `inspect`, `clip-edit`, `sample`, `score`, `shot` | 선행 무렌더 게이트: ROM `score` gate + `sample` 계측식 | 경계: `docs/ai/rigging.md`의 기존 레시피는 가리키기만 한다.

H = `inspect` `height`(키트 1.70 m). 각도는 T포즈 휴식 기준 `bone_rot_deg`. 피벗 차 = `sample @rest`의 `upper_arm` 머리에서 `forearm`–`hand` 머리 직선까지 수직 거리 / H. pull·collapse·스파이크 = `rig` 응답 `rig_qa.total_opposite_pull_verts`·`problem_joints[].volume_collapse_pct`·`weight_spike_verts`(목록은 pull > 0, collapse > 18, 스파이크 > 8인 관절만, `src/autorig/qa.rs:332-339`). 정면 f = 그 프레임 `sample`의 (`toe`−`foot`) 수평 성분 단위벡터(발끝 본이 없으면 `rig.front`). 무릎 굽힘 = (`shin`−`thigh`)와 (`foot`−`shin`) 사잇각, 무릎 앞쪽 거리 = `shin` 머리에서 `thigh`–`foot` 직선으로 내린 수직 벡터 · f(1.7 m 실측), 판정 프레임 = 굽힘 > 휴식 굽힘 + 5°. 고관절 굴곡 = (`shin`−`thigh`)가 아래 방향에서 f 쪽으로 기운 각. 틈 = 근접 `shot`에서 배경이 비치는 갈라짐 수.
굽힘 축 = `inspect` compact의 `limb_axes.<본>.flexion`·`twist`. 부모→관절과 관절→자식 벡터의 외적이라(`src/model.rs:205-213`) 부모가 옆에 있는 본(골반 옆 `thigh`)은 외전 축을 보고한다. 그 축으로 −90° 1키 `clip-edit` + `sample`을 돌려 자식 본이 f 쪽으로 가는지 확인하고 쓴다(키트 실측: `thigh` ±Z 보고, Z 90°는 외전, 실제 굴곡 X−. forearm·shin `+X`는 맞음).

## 1단 — 의도 스위치 (3D Creative Coordinates)
| 좌표 | 이 카드에서 바뀌는 수치 |
|---|---|
| `[매체·연출 톤]` 시네마틱 | 영향 본 4, 쌍 분리, 트위스트 6개(thigh 제외, 4단 공식 3). 어깨 거상은 +45° 이하에서 연기한다(+60°부터 날개, 3단). |
| `[매체·연출 톤]` 게임 런타임 | 영향 본 4 기본, 2는 LOD·군중만(4단 공식 4). Unity는 `clip-edit.keep_static_bones: true`. |
| `[카메라 거리·스케일]` | ≤ 0.6 * H면 근접 컷이 판정(5단 2패스 표), ≥ 2 * H면 gate `MESH_PEN`만. |
| `[질량·에너지 등급]` 일상 → 곡예 | 일상: 어깨 Z −75°(팔 내림), 팔꿈치 ≤ 90°, 발 IK 목표 0.32 * H. 곡예: 어깨 Z +80°(머리 위 거상) + 손목 롤 90°, 수평 굴곡 110°, 고관절 외전, 스쿼트 `root_offset` −0.18 * H(0.3 m). |
| `[런타임 환경 체크]` Free Core | 모든 키가 공개 스키마에 있다 → 애드인 승격점 0개. |

## 2단 — 강약 배분표 (Precision Focus 20% vs Economy & Cheat 80%)
| 구분 | 부위 | 수치 기준과 수단 |
|---|---|---|
| 20% | 시접 갈라짐 | `inspect` `verts / tris` > 1.0(쪼개진 정점, 키트 1.77)이면 `binding:"euclidean"`, 근접 틈 0개. geodesic은 같은 위치 정점에 다른 가중치를 준다(L1 차 > 0.05 묶음 429개 / euclidean 0개). |
| 20% | 어깨 피벗 | 피벗 차 ≤ 0.01 * H. `landmark_space:"world"`, `landmarks.upper_arm.L = [몸통 반폭, 팔 축 높이, 0]`(`.R`은 `mirror_landmarks`). 키트 `[0.10, 0.806, 0] * H`로 0.087 → 0.006 * H. |
| 20% | 겨드랑이·목·사타구니 분리 | `isolate_branches` 쌍 `[["neck","upper_arm.L"],["neck","upper_arm.R"],["thigh.L","thigh.R"]]`. pull 407 → 0. |
| 20% | 무릎 방향 | 판정 프레임(굽힘 > 휴식 + 5°) 전부에서 무릎 앞쪽 거리 > 0. `ik[].pole` = 정면 f 방향 필수. 휴식 자세는 곧은 다리라 앞쪽 거리가 음수일 수 있어 판정에서 뺀다 (키트 실측: 휴식 굽힘 5.6°·−0.017 m, 판정 151 다리·프레임 최소 0.043 m = 0.025 * H, 굽힘 14°). |
| 80% | 어깨 `landmarks`의 부작용 | 머리 collapse +1.7 %p, upper_arm 스파이크 0 → 19/측. 낮출 항이 없다(4단 공식 2). ROM gate PASS면 재시도 턴 0회. |
| 80% | 머리·발·목·척추 collapse(`rig_qa` 90° 고정 시험) | 머리 34.8 %, foot.L 35.9 %(> 35.0이라 `rig_qa` fail), 목 21.1 %, 척추 22~29 %. 머리 yaw ≤ 60°·발 롤 ≤ 30°이고 목·발목 근접 컷에 틈·꺾임 0이면 재시도 턴 0회. 넘는 클립은 그 각도로 ROM을 다시 잰다. |
| 80% | 고관절 굴곡 면 교차·겨드랑이 판 늘어짐 | LBS 엔진 한계(3단 thigh 행). 고관절 굴곡 > 50° 프레임은 ≤ 0.6 * H 정면·사선 컷에서 빼고 측면(카메라 축 ∥ 굴곡 축)이나 ≥ 2 * H로 찍는다. 재시도 턴 0회. |
| 80% | `voxel_res`, `falloff_power`, `min_weight` | 기본 48, 4 유지. `min_weight`는 관절까지 깎는 전역 키라 축 B에서만 쓴다(0.05: 정점당 영향 3.96 → 2.23, ROM PASS). 본별 `sharpen` 2는 스파이크 125라 금지. |

## 3단 — 자유도 분리 바닥선 (Locked vs Free DoF & Solver Reality)
축 열은 키트 자동 리그(`rig auto humanoid`)의 로컬 축이다. 다른 리그는 머리말의 `limb_axes` 확인 절차로 축과 부호를 다시 정한다.

| 관절(키트 자동 리그 로컬 축) | Free | Locked·이탈 | 키트 증거 |
|---|---|---|---|
| 어깨 `upper_arm` | Z −75°(내림) ~ +45°(거상), L·R 부호 반대. X 수평 굴곡 0~110° | Z > +45°: 몸통 어깨 모서리가 날개처럼 들린다(엔진 한계) | 근접 컷: +30° 작은 모서리, +60°·+80° 날개 |
| 팔꿈치 `forearm` | X+ 굴곡 ≤ 120° | X− 과신전, Z. 140°는 전완이 상완 속에 묻힌다(인접 쌍이라 `score` 사각) | X−90 → 손 −Z |
| 전완 롤 | `forearm_twist`·`hand` Y | `forearm` Y 0° | 둘 다 `forearm`의 자식(`src/autorig/skeleton.rs:797-805`) |
| 고관절 `thigh` | X− 굴곡 ≤ 45°, Z 외전(`limb_axes`는 이 Z를 flexion으로 보고) | 굴곡 > 50°: 허벅지 앞면이 배 면을 지나간다(LBS 엔진 한계, Torso–Thigh 인접 쌍이라 `score` 사각) → 그 프레임은 2단 80% 카메라 규칙 | 근접 컷 −45° 깨끗, −55° 겹침, −60° 교차면. ROM F20·F60(109°)·F204(62°) 교차 |
| 무릎 `shin` | X+ 굴곡 | X− 과신전, Z. 이탈: 판정 프레임에서 앞쪽 거리 ≤ 0 → 그 프레임 측면 근접 컷 동반 | 2단 무릎 행 |
| 발 `foot` | Y 롤 ≤ 30° | 45°에서 발목 바깥면이 꺾인다 | 근접 컷 15°·30° 매끈 |
| 정면 | `rig.front` | 대칭 메시 자동 `[0,0,1]` | 머리 −Z 자산은 `[0,0,-1]` |

- `bone_rot_deg` = 본 로컬 Z·Y·X 곱을 휴식 회전 뒤에 곱함(`src/pose_synth.rs:496-502`). geodesic은 삼각형 인덱스 법선으로 복셀 탐침을 밀어(`src/autorig/voxel_geodesic.rs:599-635`) 쪼개진 정점이 다른 가중치를 받는다.
- 사각지대: `rig_qa`는 롤 90° 고정 시험이라 클립 키를 읽지 않는다(`qa.rs:254`). `score`는 롤·부피 붕괴 센서가 없고 Torso–UpperArm·Torso–Thigh·UpperArm–ForeArm을 인접으로 건너뛴다(`src/mesh_bvh.rs:1069-1090`). `thigh_twist.*`는 `Other`로 분류돼 무릎 굴곡에서 거짓 양성(`:1049`).
- 엔진 한계: humanoid 본 19개, 클래비클 없음. 거상 > 45°의 날개는 euclidean에서도 남는다. 엔진 밖에서 어깨 본을 추가하거나 거상을 45° 이하로 연기한다.

## 4단 — 유파 대립 축 & 연동 보상 공식 (Rival Axes & Coupled Formulas)
[축 A: 시네마틱 변형 캐릭터 TD (다중 트위스트·측지선 정밀 분리)] vs [축 B: 게임 런타임 리거 (강체 소켓 치팅·경량 웨이트·관통 예외 페어링)]

| 선택 지점 | 축 A | 축 B | 키트 실측 |
|---|---|---|---|
| 영향 본 | 4 | 2(LOD·군중) | 평균 3.96 / 2.0 |
| 분리 | 쌍 목록 | `true` | pull 0 / 0 |
| 트위스트 | 6개 | 0개 | 본 25 / 19 |
| 손목 롤 R | twist 0.5·R + hand R | hand R | `rig_qa` forearm은 둘 다 ≤ 18 %(목록 밖). 4영향·트위스트 없음 geodesic 리그는 19.0 %. 분배는 F60 손목 근접 컷으로만 본다 |

1. [축 A] If 쪼개진 정점 메시에 geodesic → 근접 틈(팔·고관절·코), gate는 PASS → Must `binding:"euclidean"` + 쌍 `isolate_branches`(euclidean 단독 pull 4619 → 0) (키트 실측: 틈 0, ROM PASS).
2. [축 A] If 머리·목 `per_bone` `sharpen` 0.5로 머리 collapse를 낮춘다(34.8 → 24.3 %, 목 21.1 → 14.6 %) → 머리 가중치가 줄어 수평 굴곡 110°에서 Head↔LeftUpperArm 5.8 cm FAIL(F98-107), 스파이크 66 → 78 → Must 머리·목 기본 가중치 유지 + 머리 collapse는 80%로 수용하고 F132 목 근접 컷으로 판정 (키트 실측: 기본 유지 ROM PASS. upper_arm `sharpen` 0.5도 스파이크 19 → 22/측).
3. [축 A] If `twist_bones: true`(thigh 포함 8개) → `thigh_twist`↔Shin 거짓 `MESH_PEN` 1.1 cm(F17-23·F57-63), `rig_qa`는 6개와 같다 → Must thigh 트위스트 제외(목록 6개). 유지하려면 `allow_self_penetration: [{"pair":["thigh_twist","Shin"],"frames":[굴곡 시작, 끝]}]` (키트 실측: 8개 리그 F8-32·F48-72 면제로 PASS, collapse·스파이크 차 0).
4. [축 B] If 영향 본 4 → 2 → spine collapse 23.4 → 29.2 % → Must `falloff_curve.per_bone.spine` `sharpen` 0.5(spine 26.8 %, 머리 35.2 → 29.9 %, `rig_qa` fail → warn) + ROM 재실행 (키트 실측: PASS. strength 1은 경계표).
5. [공통] If 손목 롤 R을 `forearm`에도 준다 → 붕괴가 팔꿈치로 옮겨간다 → Must `forearm` 0°, `forearm_twist` 0.5·R, `hand` R(`src/motion.rs:27-60` 기본 비 0.5). hand가 twist의 자식이면 `hand`는 0.5·R (키트 실측: F60 손목 틈 0).

| 상황 | 규칙 | 키 | 키트 실측 |
|---|---|---|---|
| `smooth` 가중치 | 쪼개진 정점 메시에 금지(삼각형 인접, `src/autorig/weights.rs:103-141`) | `falloff_curve` | 시접 분리 |
| 동명 노드 | `"#index"` | `inspect` `id` | `ambiguous bone` → `#21` 성공 |
| 2영향 + 본별 sharpen | strength ≤ 0.5 | `per_bone` | 1.0에서 ROM 수평 굴곡 Head↔UpperArm 5.9 cm FAIL(엔진 고정 cm) |

## 5단 — 감독 피드백 → 센서 처방 → 진단 시트 (Critique → Sensor Fix → Sheet)
1패스

| 감독 불만 | 센서와 임계 | 수치 처방 |
|---|---|---|
| "팔·다리가 세로로 갈라져" | `inspect` `verts / tris` > 1.0 + geodesic | `binding:"euclidean"` + 쌍 분리 |
| "팔 올리면 어깨가 찢어져" | `sample @rest` 피벗 차 > 0.01 * H | 어깨 `landmarks` |
| "팔이 머리를 뚫어" | ROM gate `MESH_PEN` Head↔UpperArm > 0.3 cm(엔진 고정) | 어깨 `landmarks`, 머리 `sharpen` 제거 |
| "다리 벌리면 반대 다리가 끌려" | `rig_qa` thigh `opposite_limb_pull_verts` > 0 | 쌍 `["thigh.L","thigh.R"]` |
| "손목 돌리면 사탕 포장지" | `rig_qa` forearm `volume_collapse_pct` > 18 | forearm 트위스트. 키 분배는 근접 컷으로만 확인 |
| "무릎이 뒤로 꺾여" | `sample` 판정 프레임의 무릎 앞쪽 거리 ≤ 0 | `ik[].pole` = f(키트 `[0,0,1]`) |
| "다리 들랬더니 옆으로 벌어져" | −90° 1키 `sample`에서 자식 본 변위 · f < 0.5 * 본 길이 | `limb_axes` 힌트 대신 실측 축(키트 thigh X−) |

대표 체인(축 A):
```json
{"op":"rig","model":"hero_static.glb","output":"ssd_rig.glb","binding":"euclidean","landmark_space":"world","landmarks":{"upper_arm.L":[0.17,1.37,0]},"twist_bones":["upper_arm.L","upper_arm.R","forearm.L","forearm.R","shin.L","shin.R"],"weight_edit":{"isolate_branches":[["neck","upper_arm.L"],["neck","upper_arm.R"],["thigh.L","thigh.R"]]}}
```
```json
{"op":"inspect","model":"ssd_rig.glb","compact":true}
```
```json
{"op":"sample","model":"ssd_rig.glb","clip":"@rest","bones":["upper_arm.L","forearm.L","hand.L","thigh.L"],"frames":[0]}
```
ROM 30 fps 224f: F0-80 어깨 내림·거상·무릎 들기·손목 롤, F92-120 수평 굴곡, F132 머리 yaw, F152-176 고관절 외전, F192-216 스쿼트. 발 IK 목표를 바닥에서 0.15 * H(휴식 대비 +0.10 * H)로 먼저 들어 `FOOT_SLIDE`를 피하고, 스쿼트는 앞뒤 키에 양발 IK를 둔다. F60의 +80°는 한계 시험이다(3단).
```json
{"op":"clip-edit","model":"ssd_rig.glb","clip":"ROM","output":"ssd_rom.glb","fps":30,"keyposes":[{"frame":0,"curve":"ease_in_out"},{"frame":8,"curve":"ease_in_out","ik":[{"chain":"leg.R","target":[-0.1,0.25,0],"pole":[0,0,1]}]},{"frame":20,"curve":"ease_in_out","bone_rot_deg":{"upper_arm.L":[0,0,-75],"upper_arm.R":[0,0,75]},"ik":[{"chain":"leg.R","target":[-0.1,0.55,0.2],"pole":[0,0,1]}]},{"frame":32,"curve":"ease_in_out","ik":[{"chain":"leg.R","target":[-0.1,0.25,0],"pole":[0,0,1]}]},{"frame":40,"curve":"ease_in_out"},{"frame":48,"curve":"ease_in_out","ik":[{"chain":"leg.L","target":[0.1,0.25,0],"pole":[0,0,1]}]},{"frame":60,"curve":"ease_in_out","bone_rot_deg":{"upper_arm.L":[0,0,80],"upper_arm.R":[0,0,-80],"hand.L":[0,90,0],"hand.R":[0,-90,0],"forearm_twist.L":[0,45,0],"forearm_twist.R":[0,-45,0]},"ik":[{"chain":"leg.L","target":[0.1,0.55,0.2],"pole":[0,0,1]}]},{"frame":72,"curve":"ease_in_out","ik":[{"chain":"leg.L","target":[0.1,0.25,0],"pole":[0,0,1]}]},{"frame":80,"curve":"ease_in_out"},{"frame":92,"curve":"ease_in_out","bone_rot_deg":{"upper_arm.L":[90,0,0],"upper_arm.R":[90,0,0]}},{"frame":104,"curve":"ease_in_out","bone_rot_deg":{"upper_arm.L":[110,0,0],"upper_arm.R":[45,0,0]}},{"frame":120,"curve":"ease_in_out"},{"frame":132,"curve":"ease_in_out","bone_rot_deg":{"head":[0,60,0]}},{"frame":144,"curve":"ease_in_out"},{"frame":152,"curve":"ease_in_out","ik":[{"chain":"leg.L","target":[0.1,0.25,0],"pole":[0,0,1]}]},{"frame":164,"curve":"ease_in_out","ik":[{"chain":"leg.L","target":[0.4,0.3,0],"pole":[0,0,1]}]},{"frame":176,"curve":"ease_in_out","ik":[{"chain":"leg.L","target":[0.1,0.25,0],"pole":[0,0,1]}]},{"frame":184,"curve":"ease_in_out"},{"frame":192,"curve":"ease_in_out","ik":[{"chain":"leg.L","target":[0.1,0.075,0.034],"pole":[0,0,1]},{"chain":"leg.R","target":[-0.1,0.075,0.034],"pole":[0,0,1]}]},{"frame":204,"curve":"ease_in_out","root_offset":[0,-0.3,0],"ik":[{"chain":"leg.L","target":[0.1,0.075,0.034],"pole":[0,0,1]},{"chain":"leg.R","target":[-0.1,0.075,0.034],"pole":[0,0,1]}]},{"frame":216,"curve":"ease_in_out","ik":[{"chain":"leg.L","target":[0.1,0.075,0.034],"pole":[0,0,1]},{"chain":"leg.R","target":[-0.1,0.075,0.034],"pole":[0,0,1]}]},{"frame":224}]}
```
```json
{"op":"score","model":"ssd_rom.glb","clip":"ROM","output_mode":"gate"}
```
근접 컷(F60 상완, 이어서 고관절):
```json
{"op":"shot","model":"ssd_rom.glb","clip":"ROM","frame":60,"width":500,"height":500,"look_preset":"studio_pbr","output":"ssd_arm60.png","camera":{"pos":[0.75,1.75,0.55],"target":[0.32,1.75,0],"fov_deg":30}}
```
```json patch=shot
{"output":"ssd_hip60.png","camera":{"pos":[0.45,0.85,0.75],"target":[0.08,0.82,0.05],"fov_deg":30}}
```
사각지대 시연(geodesic으로 묶으면 gate PASS인데 `ssd_armG.png`에 세로 틈):
```json patch=rig
{"output":"ssd_rigG.glb","binding":"geodesic"}
```
```json patch=clip-edit
{"model":"ssd_rigG.glb","output":"ssd_romG.glb"}
```
```json patch=score
{"model":"ssd_romG.glb"}
```
```json patch=shot
{"model":"ssd_romG.glb","output":"ssd_armG.png"}
```
축 B(ROM은 트위스트 키를 뺀 같은 클립으로 PASS):
```json patch=rig
{"output":"ssd_rigB.glb","twist_bones":false,"weight_edit":{"isolate_branches":true,"max_influences":2,"falloff_curve":{"per_bone":{"spine":{"mode":"sharpen","strength":0.5}}}}}
```
관절별 값:
```json
{"op":"rig","model":"ssd_rig.glb","mode":"qa_only","qa_angles_deg":[90,120]}
```
굴곡 축 확인과 고관절 교차 시작각(F10 = X −45°, F20 = X −60°; `shin.L` z가 +0.24 m·+0.30 m로 f 쪽이면 굴곡 축이 맞다):
```json
{"op":"clip-edit","model":"ssd_rig.glb","clip":"HF","output":"ssd_hf.glb","fps":30,"keyposes":[{"frame":0,"curve":"linear"},{"frame":10,"curve":"linear","bone_rot_deg":{"thigh.L":[-45,0,0]}},{"frame":20,"curve":"linear","bone_rot_deg":{"thigh.L":[-60,0,0]}}]}
```
```json patch=sample
{"model":"ssd_hf.glb","clip":"HF","bones":["thigh.L","shin.L"],"frames":[0,10,20]}
```
```json patch=shot
{"model":"ssd_hf.glb","clip":"HF","frame":20,"output":"ssd_hf20.png","camera":{"pos":[0.45,0.85,0.75],"target":[0.08,0.82,0.05],"fov_deg":22}}
```
2패스: ROM F20·F60·F104·F132·F164·F204의 정면·측면·상완·고관절·목 근접 컷(거리 ≤ 0.6 * H에서 보이는 결함이다. 2 * H 이상 컷은 gate만).

| 표식 | 원인 | 판정 |
|---|---|---|
| 본 방향 세로 틈 | geodesic + 쪼개진 정점 | 불합격 |
| 어깨 V자 틈·팔 휨 | 피벗 | 불합격 |
| 다리 사이 쐐기 | 쌍 분리 누락 | 불합격 |
| 뒤집힌 면, 배경이 비치는 틈 | 가중치 | 불합격(gate PASS여도) |
| 거상 ≤ 45° 프레임의 어깨 날개 | 피벗 또는 가중치 | 불합격 |
| 거상 > 45° 어깨 날개 | 클래비클 없음 | 엔진 한계, 80% 수용 |
| 허벅지 면이 배 면을 지나감(고관절 굴곡 > 50°: F20·F60·F204, `ssd_hf20.png`), 겨드랑이 판 모양 늘어짐(F104) | LBS, 인접 쌍이라 `score` 사각 | 엔진 한계, 80% 수용 |

> 검증: 2026-12-09 `rig`·`inspect`·`clip-edit`·`score`·`shot`·`sample`. 대표 ROM 224f gate PASS, 근접 틈 0(F60 상완·손목, F104 겨드랑이, F132 목, F164). 고관절 교차(F20·F60·F204, HF −60°)·F104 겨드랑이 판 늘어짐·F60 어깨 날개는 엔진 한계로 남음. 피벗 차·pull·무릎 앞쪽 거리는 2단, collapse는 2단 80% 행, `limb_axes` 오보는 머리말의 실측. geodesic 동일 설정 gate PASS·근접 틈 있음. 축 B `rig_qa` warn.
