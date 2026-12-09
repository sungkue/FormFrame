# 손-소품 접촉의 무관통 정밀 제어
> 정지 소품 손 짚기·감싸 쥐기·컷 승계 | op: `assemble`, `clip-edit`(`reach_ik`), `score`, `shot`, `motion-sheet`, `sample` | 선행 무렌더 게이트: `score` gate(`mesh_penetration.exclude_pairs` 구간 + `grip_checks` 앵커) + `sample` 접선 이동 | 경계: `docs/ai/motion.md` 레시피 4b의 `reach_ik` 키 설명(`auto_apply_safe` 포함)은 반복하지 않고 가리키기만 한다.

H = `inspect` 높이(키트 1.70 m), 30 fps. `cs`/`ce` = `reach_report[].frames` 접촉 시작·끝. 속도 = `sample`(`frames` 0..끝 연속) 손 본 프레임 간 거리 × 30. n = 접촉면 바깥 법선. 접선 이동 = `sample` 손 위치 차 Δ에서 |Δ − (Δ·n)n|. d = 마지막 경유점 → 접촉점 거리. 미끄럼 = `score` `grip_checks` 앵커 검사의 `max_drift_cm`(엔진 고정 절대 cm).

## 1단 — 의도 스위치 (3D Creative Coordinates)
| 좌표 | 바뀌는 수치 |
|---|---|
| `[매체·연출 톤]` 컷신 | 근접 카메라가 내려앉는 마지막 1f를 본다: 그 속도 ≤ 0.11 H/s(프레임 높이 0.38 H에서 1f 이동 ≤ 10 px). smoothstep 마지막 1f ≈ 3·d·fps/N²이므로 접촉 N ≥ √(3·d·fps/(0.11·H)). |
| `[매체·연출 톤]` 반응형 게임 | 최고 속도 ≤ 1.12 H/s(엔진 고정 POPPING 임계에서 나온 상한, H ≠ 1.7 m이면 H/1.7배). 블렌드마다 N ≥ 1.5·거리·fps/(1.12·H). |
| `[카메라 거리·스케일]` 손 클로즈업(프레임 높이 0.38 H) | 간극(px) = 1080·gap/(0.38·H)이므로 `palm_clearance_cm` ≤ 0.3(0.0018 * H, 5 px). `motion.md`의 권장 1.2~1.8은 미검증이다. |
| `[카메라 거리·스케일]` 전신(프레임 높이 1.24 H) | 같은 식으로 `palm_clearance_cm` ≤ 1.0(0.0059 * H). |
| `[질량·에너지 등급]` 체중 지지 | `ik_weight` 1. 1보다 작으면 손이 면을 따라 미끄러진다(0.85에서 4.4 cm). |
| `[질량·에너지 등급]` 가벼운 스침 | `ik_weight` < 1은 손이 면에서 떨어져도 되는 스침에만 쓰고, 생략되는 자동 grip 검사 대신 앵커 검사(`max_distance_cm` = 허용 미끄럼)를 넣는다. |
| `[런타임 환경 체크]` Free Core | 모든 키가 Core에 있다. 쇄골·손가락 본이 없는 리그는 `clavicle_assist`·`grip_pose` 무효. |

## 2단 — 강약 배분표 (Precision Focus 20% vs Economy & Cheat 80%)
| 구분 | 지점 | 수치와 수단 |
|---|---|---|
| 20% | 닿기 `cs`−3..`cs`, 떼기 `ce`..`ce`+3 | 평면 접촉 접선 이동 ≤ 0.5 cm(유지 미끄럼 한도), 마지막 1f ≤ 0.11 H/s. 수단: 마지막 경유점 = 접촉점 + n × 0.047 * H(0.08 m). `cs`−3 접선 ≈ 0.17 × 마지막 경유점의 접선 방향 거리라 그 거리 ≤ 0.017 * H(3 cm). 원통 감싸 쥐기는 손 본이 축에 닿아 n이 없으므로 앵커 검사로 본다. |
| 20% | 경유 → 경유 → 접촉 이음 | 앞 항목 `contact_start` − 뒷 항목 `reach_start` = 4f, 떼기는 대칭. 측면 경유 다리는 봉우리 사이 최저 / 첫 봉우리 ≥ 0.65. |
| 20% | `hand_offset`·회전 | 손뼈 축(로컬 Y) 성분: 손 메시 중심(휴식 자세 손 본 원점 + 0.012 m)에서 출발해 verify 관통 `max_val`이 줄어드는 쪽으로(키트 0.03 m = 0.018 * H). 손바닥 법선 성분: 손 반두께 0.014 * H(0.024 m), 평면 접촉만. `target_rotation` = 손 두께 축(키트 로컬 Z)을 −n으로 보내는 월드 쿼터니언, 감싸 쥐기는 손뼈 축·두께 축을 자루 축에 수직으로. 소품이 움직이면 `rel_rotation` = q_prop⁻¹ ⊗ q_world(`src/reach.rs:642`). |
| 20% | 원통 자루 감싸 쥐기 | 앵커는 자루 축 위, 여백 0. 관통 허용치 = 손 반두께 + 자루 반지름(키트 4.0 cm). |
| 80% | 허공 접근 경로 | 경유점 + smoothstep만 쓰고 곡선을 프레임 단위로 다듬지 않는다. gate PASS + 접선 ≤ 0.5 cm면 이 영역에는 재시도 턴을 쓰지 않는다. |
| 80% | 팔꿈치 실루엣 | 몸통에서 떼는 부호만 정한다(오른팔 `elbow_swivel_deg` −15°, 왼팔 +15°). gate PASS면 각도 조정에 재시도 턴을 쓰지 않는다. |

## 3단 — 자유도 분리 바닥선 (Locked vs Free DoF & Solver Reality)
| 대상 | Locked | Free | 근거 |
|---|---|---|---|
| 그립점 | 유지 구간 xyz | 접근·이탈 경로 | 2본 해석 IK, 뼈 길이 불변 `src/reach.rs:516-586` |
| 손 회전 | `target_rotation`이면 월드 3축, `rel_rotation`이면 소품 기준 3축(앵커 목표만) | 둘 다 없으면 원래 회전 유지 | `src/reach.rs:326-335`, `:641-642` |
| 팔꿈치 | 없음 | 자동 극점(아래·바깥·뒤) + swivel | `src/reach.rs:504-512`, `:568-574` |
| 쇄골 | 없음 | 손목 거리가 팔 길이의 0.9배를 넘을 때만 | 체인에 쇄골 본 필요 `src/reach.rs:14`, `:532-546` |

- 가중치는 smoothstep 창(`src/reach.rs:60-82`) + 본별 로컬 slerp(`:662`)라 몸 옆 손은 몸통을 지나 보간된다 → 경유점. 여백은 앵커 최근접 삼각형 법선으로 민다(`:239-259`, `:313-318`). 원통 축 앵커에서는 임의의 옆면이라 여백 0.
- 자동 grip 검사는 [`cs`, `ce`]만 본다: 여백 > 0이면 `surface_contact`(간극 ≤ 여백 + 1 cm), 0이면 앵커 0.05 cm, `target_pos`는 없음(`src/reach.rs:390-416`). `surface_contact`는 손 정점-소품 최소 거리만 재서(`src/grip_qa.rs:471-535`) 면에 붙어 옆으로 들어오는 손도 통과한다(측면 진입 `cs`−3 간극 0.4 cm, 접선 4.1 cm). 닿기·떼기는 `sample` 접선으로 판정한다.
- `verify_with_gate`는 JITTER·POPPING을 버리고(`src/clip_edit.rs:961-985`) `exclude_pairs`를 받지 않는다(`:946-959`). 판정은 별도 `score` gate.
- `inherit_state`는 루트 위치·yaw만 다음 클립 시각 0에 맞추고 자세와 `clip_time_s`는 넘기지 않는다(`src/shot_world.rs:680-694`, `src/shot_beats.rs:481-502`).
- 한계: 법선 착지는 법선 경유점 위에서 속도가 한 번 꺼진다(봉우리 비 0.19~0.22). 접선 ≤ 0.5 cm와 봉우리 비 ≥ 0.65를 함께 만족하는 설정은 5개 변형에서 없었으므로 평면 착지 손은 봉우리 비 센서에서 뺀다. 키트 손 메시는 휴식에서도 구겨져 쥔 모양 판독은 자산 한계다.

## 4단 — 유파 대립 축 & 연동 보상 공식 (Rival Axes & Coupled Formulas)
[축 A: 무관통 정밀 접촉 TD]는 경유점·법선 착지·앵커 센서로 gate PASS를 만든다. [축 B: 시네마틱 파지·연출 제어형 아티스트]는 빠른 측면 진입과 컷으로 템포를 산다.

| 결정 지점 | 축 A | 축 B |
|---|---|---|
| 접근 경로 | 측면 경유 → 법선 경유 → 접촉 N 10 | 측면 경유 → 접촉 N 7 |
| 접촉 직전 | 접선 ≤ 0.5 cm를 `sample`로 판정 | 컷 경계를 `cs`에 두어 `cs`−3..`cs`를 숨김 |
| 자루 관통 | `exclude_pairs` + 앵커 + 정면 카메라 | 손등 쪽 카메라로 관통면을 가림 |
| 손 회전 | `target_rotation` 3축 잠금 | 원래 회전 유지 |

- [축 A] If 경유점 없이 몸 옆 손을 보간 → 아래팔이 몸통·허벅지를, 손이 코등이를 관통 → Must 측면 경유점 = 접촉점 + 같은 쪽 어깨 방향 0.15 * H(0.26 m) + 평면 접촉이면 법선 경유점 = 접촉점 + n × 0.047 * H. (키트: MESH_PEN 7건 → 몸 쌍 0건, 법선 경유점만 두면 4.1 cm)
- [축 A] If 측면 경유점만 쓴다 → 손이 면에 붙은 채 옆으로 들어오고 간극 센서는 통과한다 → Must 법선 경유점 + 겹침 4f + 접촉 N은 1단 컷신 식. (키트: 접선 4.1 → 0.18 cm, 마지막 1f 0.162 → 0.07 m/s, 1단 식 예측 0.072)
- [축 A] If 자루 관통을 `auto_apply_safe`로 처리 → 3단계 모두 FAIL, 관통 2.5 → 4.8 cm, 앵커 이탈 자루 2.6·손바닥 4.5 cm → Must 자동 보정 끔 + `exclude_pairs` 구간 = `verify_with_gate` 실패 프레임 + 앵커 검사.
- [축 B] If 측면 진입 접촉 N 12 → 7(겹침 4f 고정) → 최고 속도 1.128 → 1.897 m/s(1.116 H/s, 게임 상한 경계), `cs`−3..`cs` 접선이 4.1 → 10.5 cm로 커지는데 gate는 PASS다 → Must 컷 경계를 `cs`에 둠 + `sample` 접선 수치를 남김. (N 6: 2.178 m/s, POPPING 12.6 WARN)

| 상황 | 규칙 | 키 | 키트 실측 |
|---|---|---|---|
| 제외 구간 폭 | `verify_with_gate` `failures[].frames` 범위를 그대로 덮는다 | `exclude_pairs[].frames` | 실패 20-40: [20,40] PASS, [21,40]은 f20에서 0.6 cm FAIL |
| 단일 스킨 메시 | 쌍이 몸 전체라 제외하면 다른 관통도 숨는다. 제외 전에 `max_val` ≤ 손 반두께 + 자루 반지름인지 확인한다 | `gate.failures[].max_val` | 정상 2.5 cm, N 5는 8.6 cm |
| 손이 닿지 않음 | 소품을 옮긴다. 쇄골 없는 리그에서는 보조가 무효다 | `unreachable_deficit_cm` | 10.2 cm |
| 같은 클립을 컷으로 나눔 | 다음 컷 `frame` = 앞 컷 `frame` + 1, `inherit_state` 끔 | `frame` | 접근 중 F21 → F22 컷의 `state_out` 손 위치 = `sample` 값(0.92 cm 이동) |
| 루트가 움직이는 다음 클립 | `inherit_state` true + 다음 클립을 앞 컷 마지막 프레임과 같은 발 위상에서 시작한다. 같은 이동 클립을 이어 승계하면 루트가 두 번 더해진다 | `initial_state`, `inherit_state` | `Walk` F16 승계 루트 0.36 → 0.72 m |

## 5단 — 감독 피드백 → 센서 처방 → 진단 시트 (Critique → Sensor Fix → Sheet)
1패스

| 감독 불만 | 센서(호출·필드·임계) | 처방 |
|---|---|---|
| "팔이 몸을 뚫고 다가가" | `verify_with_gate` `gate.failures[].pair`에 몸 쌍(`Torso`·`Thigh`<->`ForeArm`·`UpperArm`) 또는 소품 쌍(`Sword/guard` 등), `frames` < `cs` | 측면 경유점 0.15 * H + 겹침 4f |
| "손이 미끄러져 들어가" | `sample` `cs`−3..`cs`·`ce`..`ce`+3 접선 이동 > 0.5 cm | 법선 경유점 0.047 * H + 접촉 N을 1단 컷신 식으로 |
| "손이 떠 있어" | `score` gate 앵커 검사 `max_distance_cm` 0.5 → `GRIP_DRIFT` | `ik_weight` 1, 여백 ≤ 0.3 cm, 자동 보정 끔 |
| "잡는 순간·놓는 순간 튄다" | `sample` 최고 속도 > 1.12 H/s, 또는 `score` gate 손 본 POPPING·JITTER | 해당 구간 N = 1.5·거리·fps/(1.12·H) |
| "다가가다 멈칫해"(측면 경유 다리) | `sample` 최저 속도 / 첫 봉우리 < 0.65 | 경유 N 14 + 겹침 4f |

대표 체인: 장면 조립 → 측면·법선 경유점 + 접촉 → 판정 → 접선 측정 → 컷 A·B.
```json
{"op":"assemble","model":"hero.glb","output":"scene.glb","attach":[{"model":"sword.glb","name":"Sword","offset":[0,0.9,0.3],"rot_deg":[180,0,0]}]}
```
```json
{"op":"clip-edit","model":"scene.glb","source_clip":"Idle","clip":"Grip","output":"grip_hold.glb","fps":30,"verify_with_gate":true,
 "reach_ik":[
  {"id":"viaR","arm":"right_arm","target_pos":[-0.26,1.0,0.3],"reach_start":0,"blend_in_frames":14,"hold_frames":32,"blend_out_frames":13},
  {"id":"wrap","arm":"right_arm","prop":"Sword/grip","prop_anchor":[0,0.03,0],"hand_offset":[0,0.03,0],"target_rotation":[0.5,0.5,0.5,0.5],"reach_start":10,"blend_in_frames":12,"hold_frames":16,"blend_out_frames":12},
  {"id":"viaL","arm":"left_arm","target_pos":[0.26,1.05,0.3],"reach_start":0,"blend_in_frames":12,"hold_frames":36,"blend_out_frames":11},
  {"id":"viaL2","arm":"left_arm","target_pos":[0,1.127,0.27],"reach_start":8,"blend_in_frames":10,"hold_frames":24,"blend_out_frames":10},
  {"id":"palm","arm":"left_arm","prop":"Sword/pommel","prop_anchor":[0,-0.12,0],"hand_offset":[0,0.03,0.024],"target_rotation":[0.7071,0,0,0.7071],"palm_clearance_cm":0.3,"reach_start":14,"blend_in_frames":10,"hold_frames":14,"blend_out_frames":10}]}
```
```json
{"op":"score","model":"grip_hold.glb","clip":"Grip","output_mode":"gate",
 "mesh_penetration":{"exclude_pairs":[{"pair":["forma_mesh","Sword/grip"],"frames":[20,40]}]},
 "grip_checks":[
  {"id":"wrapA","hand_bone":"hand.R","prop":"Sword/grip","prop_anchor":[0,0.03,0],"hand_offset":[0,0.03,0],"active_frames":[22,38],"max_distance_cm":0.5},
  {"id":"palmA","hand_bone":"hand.L","prop":"Sword/pommel","prop_anchor":[0,-0.123,0],"hand_offset":[0,0.03,0.024],"active_frames":[24,38],"max_distance_cm":0.5}]}
```
```json
{"op":"sample","model":"grip_hold.glb","clip":"Grip","bones":["hand.L"],"frames":[21,24,38,41]}
```
```json
{"op":"shot","actors":[{"model":"grip_hold.glb","clip":"Grip","label":"hero"}],"frame":21,"width":1280,"height":720,"look_preset":"studio_pbr","camera":{"pos":[0.45,1.12,0.75],"target":[0,1.05,0.27],"fov_deg":30},"output":"cutA.png"}
```
```json
{"op":"shot","actors":[{"model":"grip_hold.glb","clip":"Grip","label":"hero"}],"frame":24,"width":1280,"height":720,"look_preset":"studio_pbr","camera":{"pos":[0.45,1.12,0.75],"target":[0,1.05,0.27],"fov_deg":30},"output":"cutB.png"}
```
변형(개선 전 시연): 자동 보정을 켜면 앵커에서 떨어져 FAIL.
```json patch=clip-edit
{"output":"grip_auto.glb","auto_apply_safe":true}
```
```json patch=score expect=fail
{"model":"grip_auto.glb"}
```
2패스
```json
{"op":"motion-sheet","model":"grip_hold.glb","clip":"Grip","output":"grip_sheet.png","bones":["hand.L","hand.R","forearm.L","forearm.R"],"onion_frames":[0,12,18,21,24,30,38,59]}
```
판독: TOP 칸 손 궤적이 몸통 바깥으로 돌아 들어오고(가로지르면 측면 경유점 누락) 왼손 마지막 구간이 마구리 위에서 수직으로 내려오는가(비스듬하면 법선 경유점 누락). 빨강(최고속)이 `cs`·`ce` 근처면 N 부족. `cutA.png`(F21) 손바닥이 마구리 바로 위, `cutB.png`(F24) 같은 xz에서 평평하게 얹혔는가.

> 검증: 2026-12-09, `score` gate 대표 PASS(제외 [20,40] + 앵커 2개), verify는 자루 쌍 2.5 cm(20-40)만 FAIL. `sample` L 접선 0.18·0.18 cm, 마지막 1f 0.07 m/s, 최고 L 1.37·R 1.128 m/s, R 봉우리 비 0.67. 측면 경유만 접선 4.1 cm·0.162 m/s. 경유점 없음 MESH_PEN 7건(몸 5 최대 3.6 + 코등이 6.2 + 자루 2.3 cm). 자동 보정 FAIL(4.5·2.6 cm). 측면 N 7 PASS 1.897 m/s·접선 10.5 cm, N 6 WARN POPPING 12.6·2.178 m/s. `rel_rotation` = `target_rotation` 결과. 축 성분 0.012 m 관통 3.8 cm.
