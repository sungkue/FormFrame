# 보행·질주·급제동의 무게중심과 접지 (2족·4족)
> 2족 급제동 미끄럼, 2족 질주 체공, 4족 걸음새(4족 질주·급제동은 5단 끝 미실측과 사유), 군중 위상 분산 | op: `clip-edit`, `score`, `sample`, `rig`, `root-motion`, `shot`, `motion-sheet` | 선행 무렌더 게이트: `score` gate(`config.feet[].contacts` 마스크 + 발끝 본) + `sample` 위치 계측 | 경계: `docs/ai/motion.md`의 기존 레시피와 `craft/motion/combat-weight-timing.md`(`foot_slide` 정의, 타격 타이밍, 제자리 발 고정)는 반복하지 않고 가리키기만 한다.

계측: H = `inspect` 높이(hero 1.70 m, beast 0.94 m), 30 fps, T = 발이 멈추는 프레임. v = `sample` `pelvis` z 프레임 차 × 30(m/s). 이산 등감속에서 a = 30·v0/(T − 0.5)(= 프레임당 감소량 × 30), 미끄럼 변위 S = v0²/(2a) + v0/60. 재가속비 = T..T+16의 최대 v ÷ T 부근 최저 v. 기울기 오차 = `score` full `dynamics.com_support.dash_lean.mean_alignment_error_deg`(기대 atan(a/9.81) − 골반→가슴 실제, 질량중심 수평 가속도 > 2.5 m/s²인 모든 프레임의 평균, `src/dynamics/kinetics.rs:1134-1155`). 무릎 방향 = (중간 관절 − 엉덩이·발 중점)·전방(`sample`). 디딤 비율 = (골반 z − 뒷발목 z) ÷ (앞발목 z − 뒷발목 z).

## 1단 — 의도 스위치 (3D Creative Coordinates)
| 좌표 | 값 | 이 카드에서 바뀌는 수치와 이유 |
|---|---|---|
| `[매체·연출 톤]` | 사실 영화(축 A) | 몸 전체를 `root_rot_deg` x = −atan(a/g) 근처로 눕혀 기울기 오차 ≤ 10°가 되는 a만 쓴다. a를 올리면 필요한 기울기가 몸통이 따라갈 수 있는 각을 넘어 오차가 커진다. 정지 뒤에는 골반이 디딤 비율 ≥ 40%까지 단조 감속하며 전진한다(재가속비 ≤ 1.5). 수치는 4단 공식 1·3. |
| `[매체·연출 톤]` | 반응형 게임(축 B) | T 6f(a = 30·v0/5.5). 몸이 따라가지 못하는 기울기 오차를 받아들이고 감속은 정지 홀드와 잔상으로 읽힌다(4단 공식 4). |
| `[카메라 거리·스케일]` | 발이 화면에 보이는 근접 | 발끝 본을 `config.feet`에 넣고, 발끝 마스크는 발끝 높이가 최종 접지 높이 + 0.002 m(0.0012 * H) 이하가 된 첫 프레임부터 켠다. 발끝을 빼면 gate는 발끝 쓸림을 보지 못한다(4단 공식 2). |
| `[카메라 거리·스케일]` | 원경 군중 | 발끝 본과 발끝 마스크는 생략하고 위상 분산만 맞춘다: 모든 배우 쌍의 원형 위상차가 shot 전체에서 주기의 25% 이상(5단 1패스 식). 발 접지를 판독할 렌더는 바닥과 그림자가 있는 프리셋으로 한다. |
| `[질량·에너지 등급]` | 소형 4족 0.553 * H(0.94 m) | 길이형 임계(`foot_slide_cm`, `floor_penetration_cm`)와, 마스크를 주지 않을 때의 `config.contact_height_m`(기본 0.035 m → 0.019 m)을 0.553배. `jitter_m_s2`는 주기를 √0.553 = 0.74배로 줄이는 Froude 상사에서만 불변이라 35/100 유지. |
| `[런타임 환경 체크]` | Free Core | 기준: 모든 키가 공개 op 스키마에 있는가 → 있다. 군중 경로 회피만 애드인 레짐(4단 끝). |

## 2단 — 강약 배분표 (Precision Focus 20% vs Economy & Cheat 80%)
| 구분 | 눈이 꽂히는 지점 | 수치 기준과 수단 |
|---|---|---|
| 20% | 미끄럼 감속 | 골반 속도가 프레임마다 같은 양씩 줄어 T에 0이 되게: T/2 키에 0.75 × S, 곡선 `[0.333,0.444,0.667,0.778]` → `[0.333,0.667,0.667,1]`. 센서는 `sample` 속도. |
| 20% | 정지 뒤 무게 이동 | T 키에서 골반을 뒷발목 위(디딤 비율 0%)에 두고, 정지 뒤 전진은 키포즈가 아니라 `deltas` `pelvis` `trans` z 0.10 m = 0.059 * H, `from_frame` T − 4, `ease_in_f` 20(T+16에 끝)으로 건다. 판정: T+16 디딤 비율 ≥ 40%, 재가속비 ≤ 1.5. |
| 20% | 시선과 팔 관성 | 머리는 공간에서 수평을 본다: `look_at` `target`을 진행 방향 눈높이(1.6 m = 0.94 * H, 6 m 앞)에. 팔 IK 목표를 T에 골반 앞 0.08 m = 0.047 * H 더 내민다(0.12 m = 0.071 * H면 T+8에 팔뚝 `POPPING` 11.9). |
| 20% | 접지 마스크 | `contacts` 길이 = `frames`, 발 T부터 true, 발끝은 1단 근접 규칙. 미끄럼 중에는 `ik_targets`로 잠그지 않는다. |
| 20% | 무릎 방향 | 사람 무릎은 엉덩이·발목 중점보다 앞, 4족 앞다리 중간 관절은 머리 쪽, 뒷다리는 꼬리 쪽. `sample` 부호와 측면 `shot`의 정강이 꺾임을 함께 본다. |
| 80% | 팔 세부 모양, 눌림, 먼지 모양, 4족 들림 | 팔꿈치 각도, 골반 눌림 −0.03 m = −0.018 * H 1회, 먼지 `count`·`size`·`color`, 4족 들림 0.06 m = 0.064 * H는 아래 JSON 값 그대로 쓴다. gate PASS면 수정 0회이고 이 영역에는 재시도 턴을 쓰지 않는다. |

## 3단 — 자유도 분리 바닥선 (Locked vs Free DoF & Solver Reality)
| 부위·구간 | Locked | Free | 키 |
|---|---|---|---|
| 미끄럼 발 `foot.L`, F0..T−1 | 높이 y | z(S만큼 등감속) | 키포즈 `leg.L` y 고정, `contacts` false |
| 두 발 `foot.*`, T..끝 | 위치 x, y, z | pitch 회전(뒤꿈치 축, T..T+16) | `ik_targets` `[thigh,shin,foot]` `from_frame` T(위치만 잠근다) |
| 발끝 `toe.*`, T..T+16(마스크 false는 T..T+13) | 없음 | 뒤꿈치 축으로 내려옴(높이 0.074 → 0.026 m, 수평 1.1 cm) | `contacts` false |
| 뒷발 `foot.R`, F0..T−1 | 없음 | 공중 스윙(높이 0.15 → 0.075 m = 0.088 → 0.044 * H) | 키포즈 `leg.R`, 먼지 없음 |
| 몸 pitch, 골반 z | 없음 | pitch −25° → −10° → 0°(8f × 2), 골반 전진(`deltas`) | `root_rot_deg` x, `deltas` `pelvis` |
| 질주 체공 프레임 | 없음 | 모든 발 | 모든 `contacts` false |
| 4족 발, 디딤 구간 | 위치 x, y, z | 없음 | `ik_targets` 창 = 마스크 true 구간 |

- 동반 증거: 먼지는 0프레임에 접지했고(높이 ≤ 접지 높이 + 0.01 m) 마스크가 false인 동안 높이 변화가 0.01 m 이하인 발, 즉 접지한 채 미끄러지는 발에만 붙인다(키트 `foot.L` 0.075 m 고정). 높이가 0.15 → 0.075 m로 변하는 공중 스윙 발 `foot.R`은 빠진다.
- 적용 순서: `clip-edit`는 keyposes → `deltas` → `ik_targets` 순이다(`src/clip_edit.rs:399-421`, `motion.md`). 그래서 `deltas`는 키포즈 곡선과 따로 움직이고, T 뒤에는 `ik_targets`가 발을 다시 잠근다. 단 T 전에 시작한 골반 `deltas`는 아직 잠기지 않은 미끄럼 발도 함께 민다(4단 공식 3의 손실 항).
- `COM_DRIFT` 사각지대: 질량중심 < 0.85 m/s이고 수평 가속도 < 2.2 m/s²인 프레임만 보고(`kinetics.rs:1076`), 다각형에서 0.14·h(h = 추적 관절 수직 범위, 키트 ≈ 0.20 m) 안쪽 이탈은 통과다(`:914`, `:1091-1103`) → 정지 뒤 무게 이동은 디딤 비율로, 미끄럼·질주는 `dash_lean`으로 잰다. `contacts`를 준 발만 다각형에 들어가므로(`:529-540`) 모든 발에 준다.
- `thresholds` 객체는 프로필 전체를 바꿔(`src/quality.rs:578-585`) 빠진 지표가 gate에서 사라진다 → 쓰는 지표를 모두 적는다. 4족은 `score` 위 축이 `[0,0,-1]`로 잡히므로(`src/rig.rs:469-494`) `humanoid_rig` `left_foot`/`right_foot` = 앞발.
- `rig` 4족은 무릎 높이에 정점이 없으면 전방축 좌표를 무릎 z에 넣는다(`src/autorig/skeleton.rs:563-566`) → `landmarks`로 준다. 무릎 센서는 본 좌표만 잰다: 키트 트롯은 본 기준 앞다리 +10.7~16.3 cm인데 렌더의 다리 상자는 직선이다(원인은 메시 분절, `rig.weight_edit`이나 무릎 링이 있는 메시로 푼다).
- 영상 입력의 `silhouette-fit` `auto_foot_lock`(`src/silhouette/stabilize.rs:40-55`)은 미끄럼 끝 0.45 × H ÷ v0 비율을 잠근다 → `auto_foot_lock:false`로 뽑고 대표 체인의 `ik_targets`와 마스크 gate를 잇는다.

## 4단 — 유파 대립 축 & 연동 보상 공식 (Rival Axes & Coupled Formulas)
[축 A: 물리 사실주의 시니어 애니메이터 (중량 관성·CoM 이동)] vs [축 B: 초고속 반응형 액션 디자이너 (선딜 압축·프레임 생략·히트스톱·트레일 치팅)]

| 선택 지점 | 축 A | 축 B |
|---|---|---|
| 미끄럼 | T 16f 이상, 기울기 오차 ≤ 10°인 a | T 6f, a = 30·v0/5.5 |
| 몸 기울기 | `root_rot_deg` x = −atan(a/g), `torso_tilt_deg` x −10 | `torso_tilt_deg` x −45, pitch 0, 오차 무시 |
| 정지 뒤 | 골반 `deltas` 전진(디딤 비율 ≥ 40%), 발끝은 뒤꿈치 축으로 T+16까지 내려옴 | `retime` 정지 홀드 4f 뒤 복귀 |
| 미끄럼의 읽힘 | 등감속 궤적 + 미끄럼 발 먼지 T/30 s | `ghost_trail` 잔상 + `hitstops` + 먼지 0.2 s(체감용, 지표 무관) |

연동 보상 공식(키트 실측):
1. [축 A] If 몸 기울기를 `torso_tilt_deg` −25만으로 → 골반→가슴 벡터는 −7.1°라 기울기 오차 22.6° → Must `root_rot_deg` x −25 + 복귀를 8f 구간 2개로(4f면 머리 `JITTER` 46.4 WARN). (대표 체인: v0 3.05 m/s, a 5.9, S 0.85 m = 0.50 * H, 오차 6.6°, full `jitter_m_s2` 20.6)
2. [축 A] If 발끝 마스크를 발과 같은 T부터 → 발끝 수평 1.1 cm `FOOT_SLIDE` WARN(T+8부터면 0.69, PASS 경계). 발끝을 `[shin,foot,toe]`로 잠그면 T에서 `POPPING` 25.7 + `JITTER` 45.8 → Must 발끝 마스크는 착지 프레임(T+14, `foot_slide_cm` 0.08)부터 + 발끝 사슬 잠금 없음 + 착지 뒤 유지 ≥ 8f가 생기게 클립을 T+24까지.
3. [축 A] If 정지 뒤 골반 전진을 키포즈에 넣는다 → 키포즈 곡선이 발과 골반에 같이 걸려 골반 속도가 T에 0.039로 꺼졌다가 0.298 m/s로 다시 오른다(재가속비 7.6) → Must 전진은 `deltas`로. 손실 항: `deltas`를 T − 8부터 걸면 재가속비 1.09지만 잠기기 전 미끄럼 발을 함께 밀어 T에 발이 1.8 cm 뒤로 튀고, T부터 걸면 발은 3 mm 안이지만 재가속비 8.3이다 → Must `from_frame` T − 4(재가속비 1.43, 발 튐 0.3 cm) + T 키 골반을 뒷발목 위에 두어 전진 0.059 * H로 디딤 비율 45%.
4. [축 B] If T 16 → 6f(a 5.3 → 15.0) → 감속이 화면에 머무는 시간 0.533 → 0.2 s, 기울기 오차 31.8°, 복귀 4f면 머리 `JITTER` 36.8 WARN → Must 복귀 8f(`jitter_m_s2` 19.8 PASS) + `retime` 정지 홀드 4f(클립에 남는다, gate PASS 유지) + `ghost_trail`·`hitstops`(shot 전용, 체감용, 지표 무관).
5. [질주] If 체공 정점을 linear 키 V자로(3f 상승 0.06 m, 2f 하강) → 정점 Δv × 30 = 가슴 `JITTER` 45 → Must 체공 높이는 탄도 정점 g·t_air²/8(5f 체공이면 0.034 m = 0.020 * H)로 줄이고, 착지 다리가 낮아진 골반에서 목표에 닿는지 확인한다. 키트에서 정점을 0.034 m로 낮추면 가슴은 26 m/s²로 내려가지만 착지 정강이 `POPPING` 23.2가 생겨 이 키트 질주는 WARN으로 남는다. 발·정강이 `JITTER` ≈ 90은 이륙 키에서 발이 한 프레임에 0 → 약 3 m/s가 되는 linear 키 꺾임이다.
6. [4족] If 속도를 Froude 수 Fr = v²/(g·L)로 올린다(Fr < 0.3 걷기, ≥ 0.5 트롯) → 디딤 이동 v·T_cycle/2가 다리 도달 범위를 넘으면 발이 미끄러지고, 주기를 줄이면 스윙 발 가속도 하한 24·v/T_cycle(smoothstep 스윙, 듀티 0.5)이 오른다 → Must 주기는 도달 범위로 정하고, 그 주기에서 하한 > 35면 `JITTER` WARN을 물리값으로 기록한다(임계는 올리지 않는다). 스윙 16f 규칙은 Fr < 0.3에만 쓴다. (beast L 0.5 m = 0.53 * H, Fr 0.5 = 1.57 m/s: 24f 주기·보폭 1.2 m = 1.28 * H는 `FOOT_SLIDE` 4.6 cm, 16f는 `jitter_m_s2` 75.0(하한 71), 12f는 122.8(하한 94). 대표 트롯 Fr 0.03 스윙 16f는 24.0 PASS, 4박 걷기 스윙 8f는 정강이 47.4~74.5)
7. [군중] If 위상 시프트 클립을 `append_clips` `snap`으로 이으면 같은 포즈가 두 번 들어가 이음새 최대 5.1 cm → Must 기본 `inertialize`로 잇고 `retime` `[[k,0],[k+N,N]]`(이음새 0 cm).

경계 사례:
| 상황 | 규칙 | 키 | 키트 실측 |
|---|---|---|---|
| 질주 체공 | 체공 프레임은 모든 발 마스크 false. 질량중심 > 0.85 m/s라 `COM_DRIFT`는 돌지 않고 `dash_lean`만 남는다 | `config.feet[].contacts` | 3.0 m/s 20f 주기: `JITTER` 92.3 WARN, `drift_span_count` 0, 기울기 오차 29.5°(5프레임) |
| 뒤꿈치 들림 이륙 | 발끝을 축으로 발목을 L_foot·sin θ 올려야 한다. 발 본 `deltas` `rot_deg`는 발목을 축으로 돌아 이 동작을 만들지 못한다 | 다리 IK 키포즈 | `Walk` + `foot.L` `rot_deg` x +20°: 발끝이 바닥 아래 0.005 m, `FLOOR_PEN` 3.4 cm FAIL. −20°: 발끝만 0.064 m로 들림 |
| 마스크 없는 4족, 들림 0.064 * H | 낮게 드는 스윙의 시작·끝이 접지로 잡힌다 → 모든 발에 마스크 | `config.feet[].contacts` | 마스크 없음 `FOOT_SLIDE` 10 cm, 마스크 PASS |
| 트롯 보폭 0.64 * H(0.6 m), 골반 0.56 m/s | 0.85 m/s 미만이라 정적 지지 검사가 대각 지지를 잡는다. 임계는 올리지 않는다 | - | `COM_DRIFT` 7.5 WARN, 보폭 0.43 * H는 PASS |
| 제자리(`in_place`) 클립 채점 | 발이 뒤로 끌려 의미 없다 → 루트 제거 전 원본을 채점 | `root-motion` | `WalkIP` `FOOT_SLIDE` 40.5, 원본 `Walk` PASS |
| 4족 걷기 다리 교차 | 단순 메시의 부위 분할 거짓 양성 | `mesh_penetration` | 걷기 `MESH_PEN` 13.3 cm, 대표 트롯은 기본 임계 PASS |

`[Tier S — Add-in 승격 레짐]` 배우 비트는 `from`→`to` 직선과 yaw 보간뿐이라(`src/shot_beats.rs:581-598`) 경로 교차 회피는 코어로 못 푼다. 확장점은 shot 필드를 `actors`로 펼치는 `SceneSynthesisHook`(`src/ext.rs:51-56`)이고, 공개 바이너리에서 `crowd_nav`는 `unknown field`다. `[Tier A — Free Core 무에러 최상위 대안]` 아래 군중 체인: `to − from` = 보폭 ÷ 주기 × `speed` × (`t1 − t0`).

## 5단 — 감독 피드백 → 센서 처방 → 진단 시트 (Critique → Sensor Fix → Sheet)
1패스

| 감독 불만 | 센서: 호출·필드와 임계 | 수치 처방 |
|---|---|---|
| "브레이크가 멈칫거려" | `sample` `pelvis` z 차 × 30: F0..T에서 한 번이라도 증가, 또는 T..T+16 재가속비 > 1.5 | T/2 키 0.75 × S + 등감속 베지어 2개, 정지 뒤 전진은 `deltas`(4단 공식 3) |
| "버티는 힘이 안 보여" | full `dynamics.com_support.dash_lean.mean_alignment_error_deg` > 10(축 A) | `root_rot_deg` x = −atan(a/g), 복귀 8f × 2 |
| "멈춘 뒤 뒤로 넘어질 것 같아" | `sample` T+16 디딤 비율 < 40% | T 키 골반을 뒷발목 위에, `deltas` 전진 0.059 * H |
| "멈춘 발이 스케이트 타" | 마스크 gate `FOOT_SLIDE` > 1 cm, `sample` 발 z의 T−1 → T 차 > 0.5 cm | 멈춘 뒤 `ik_targets` 잠금, 발끝 마스크는 착지 프레임부터, `deltas` 시작은 T − 4 이후 |
| "미끄러지는 게 안 보여" | 먼지 이미터 본이 3단 동반 증거 규칙의 발이 아니거나 `t0..t1`이 그 발의 마스크 false 구간과 다름 | 먼지는 미끄럼 발에만, `t1` = T/30 s |
| "4족 무릎이 뒤집혀" | `sample` 무릎 방향 부호: 앞다리 > 0, 뒷다리 < 0이 아님. 측면 `shot`에서 정강이 꺾임이 안 보임 | `rig` `landmarks`로 무릎 위치 지정, 꺾임이 안 보이면 메시·가중치 |
| "4족이 절뚝거려" | gate `JITTER` > 35, 이륙·착지 프레임의 정강이 | Fr < 0.3이면 스윙 16f + 대각 쌍, Fr ≥ 0.5면 4단 공식 6의 물리 하한과 비교 |
| "군중이 복제 같아" | d = ((시프트_i − 시프트_j) + (speed_i − speed_j) × 30 × t) mod 32, 위상차 = min(d, 32 − d)의 shot 구간 최소가 8f 미만 | 배우 수만큼 시프트 클립, `speed` 0.92~1.08(키트 0·11·22f + 1.0·0.96·0.92 → 2.4 s 동안 최소 8.12f) |

대표 체인(축 A 급제동 → 마스크 gate → 먼지 렌더):
```json
{"op":"clip-edit","model":"hero.glb","clip":"BrakeA","output":"brk.glb","fps":30,"frames":41,
 "keyposes":[
  {"frame":0,"curve":[0.333,0.444,0.667,0.778],"root_offset":[0,-0.12,0],"torso_tilt_deg":[-10,0,0],"root_rot_deg":[-25.0,0,0],"ik":[{"chain":"arm.L","target":[0.26,0.84,0.12]},{"chain":"arm.R","target":[-0.26,0.84,0.12]},{"chain":"leg.L","target":[0.1,0.075,0.3],"pole":[0.1,0.5,1.3]},{"chain":"leg.R","target":[-0.1,0.15,0.0],"pole":[-0.1,0.5,1.0]}]},
  {"frame":8,"curve":[0.333,0.667,0.667,1],"root_offset":[0,-0.12,0.63],"torso_tilt_deg":[-10,0,0],"root_rot_deg":[-25.0,0,0],"ik":[{"chain":"arm.L","target":[0.26,0.84,0.69]},{"chain":"arm.R","target":[-0.26,0.84,0.69]},{"chain":"leg.L","target":[0.1,0.075,0.87],"pole":[0.1,0.5,1.87]},{"chain":"leg.R","target":[-0.1,0.1012,0.63],"pole":[-0.1,0.5,1.63]}]},
  {"frame":16,"curve":"ease_in","root_offset":[0,-0.12,0.84],"torso_tilt_deg":[-10,0,0],"root_rot_deg":[-25.0,0,0],"ik":[{"chain":"arm.L","target":[0.26,0.84,0.96]},{"chain":"arm.R","target":[-0.26,0.84,0.96]},{"chain":"leg.L","target":[0.1,0.075,1.06],"pole":[0.1,0.5,2.06]},{"chain":"leg.R","target":[-0.1,0.075,0.84],"pole":[-0.1,0.5,1.84]}]},
  {"frame":24,"curve":"ease_out","root_offset":[0,-0.15,0.84],"torso_tilt_deg":[-4.0,0,0],"root_rot_deg":[-10.0,0,0],"ik":[{"chain":"arm.L","target":[0.26,0.84,0.93]},{"chain":"arm.R","target":[-0.26,0.84,0.93]},{"chain":"leg.L","target":[0.1,0.075,1.06],"pole":[0.1,0.5,2.06]},{"chain":"leg.R","target":[-0.1,0.075,0.84],"pole":[-0.1,0.5,1.84]}]},
  {"frame":32,"curve":"linear","root_offset":[0,-0.072,0.84],"torso_tilt_deg":[0,0,0],"root_rot_deg":[0.0,0,0],"ik":[{"chain":"arm.L","target":[0.26,0.84,0.98]},{"chain":"arm.R","target":[-0.26,0.84,0.98]},{"chain":"leg.L","target":[0.1,0.075,1.06],"pole":[0.1,0.5,2.06]},{"chain":"leg.R","target":[-0.1,0.075,0.84],"pole":[-0.1,0.5,1.84]}]},
  {"frame":40,"curve":"linear","root_offset":[0,-0.072,0.84],"torso_tilt_deg":[0,0,0],"root_rot_deg":[0.0,0,0],"ik":[{"chain":"arm.L","target":[0.26,0.84,0.98]},{"chain":"arm.R","target":[-0.26,0.84,0.98]},{"chain":"leg.L","target":[0.1,0.075,1.06],"pole":[0.1,0.5,2.06]},{"chain":"leg.R","target":[-0.1,0.075,0.84],"pole":[-0.1,0.5,1.84]}]}],
 "deltas":[{"bone":"pelvis","trans":[0,0,0.1],"from_frame":12,"to_frame":40,"ease_in_f":20}],
 "look_at":{"target":[0,1.6,6.0]},
 "ik_targets":[
  {"bones":["thigh.L","shin.L","foot.L"],"target_pos":[0.1,0.075,1.06],"from_frame":16,"to_frame":40},
  {"bones":["thigh.R","shin.R","foot.R"],"target_pos":[-0.1,0.075,0.84],"from_frame":16,"to_frame":40}]
}
```
```json
{"op":"score","model":"brk.glb","clip":"BrakeA","output_mode":"gate","config":{"feet":[
  {"bone":"foot.L","contacts":[false,false,false,false,false,false,false,false,false,false,false,false,false,false,false,false,true,true,true,true,true,true,true,true,true,true,true,true,true,true,true,true,true,true,true,true,true,true,true,true,true]},
  {"bone":"toe.L","contacts":[false,false,false,false,false,false,false,false,false,false,false,false,false,false,false,false,false,false,false,false,false,false,false,false,false,false,false,false,false,false,true,true,true,true,true,true,true,true,true,true,true]},
  {"bone":"foot.R","contacts":[false,false,false,false,false,false,false,false,false,false,false,false,false,false,false,false,true,true,true,true,true,true,true,true,true,true,true,true,true,true,true,true,true,true,true,true,true,true,true,true,true]},
  {"bone":"toe.R","contacts":[false,false,false,false,false,false,false,false,false,false,false,false,false,false,false,false,false,false,false,false,false,false,false,false,false,false,false,false,false,false,true,true,true,true,true,true,true,true,true,true,true]}]}}
```
마스크를 빼면 미끄럼이 그대로 실패로 잡힌다:
```json patch=score expect=fail
{"config":{"feet":[{"bone":"foot.L"},{"bone":"toe.L"},{"bone":"foot.R"},{"bone":"toe.R"}]}}
```
```json
{"op":"shot","model":"brk.glb","clip":"BrakeA","frame":12,"width":640,"height":360,"look_preset":"studio_pbr","output":"brk_f12.png",
 "camera":{"pos":[3.2,1.0,0.7],"target":[0,0.7,0.7],"fov_deg":40},
 "vfx_particles":[
  {"kind":"dust","attach":{"actor":0,"bone":"foot.L","offset":[0,-0.06,0]},"t0":0,"t1":0.533,"count":120,"life_s":0.6,"speed":0.6,"spread_deg":50,"dir":[0,0.4,-1],"gravity":-1.5,"drag":2.0,"size":[0.05,0.16],"color":[[0.55,0.48,0.40],[0.45,0.40,0.35]],"opacity":0.8,"blend":"alpha"}]}
```
축 B(6f 미끄럼, 키포즈 교체, 정지 뒤 전진 없음):
```json patch=clip-edit
{"clip":"BrakeB","output":"brk_b.glb","frames":23,"deltas":[],
 "keyposes":[
  {"frame":0,"curve":[0.333,0.444,0.667,0.778],"root_offset":[0,-0.12,0],"torso_tilt_deg":[-45,0,0],"root_rot_deg":[-0.0,0,0],"ik":[{"chain":"arm.L","target":[0.26,0.84,0.12]},{"chain":"arm.R","target":[-0.26,0.84,0.12]},{"chain":"leg.L","target":[0.1,0.075,0.3],"pole":[0.1,0.5,1.3]},{"chain":"leg.R","target":[-0.1,0.15,0.0],"pole":[-0.1,0.5,1.0]}]},
  {"frame":3,"curve":[0.333,0.667,0.667,1],"root_offset":[0,-0.12,0.225],"torso_tilt_deg":[-45,0,0],"root_rot_deg":[-0.0,0,0],"ik":[{"chain":"arm.L","target":[0.26,0.84,0.345]},{"chain":"arm.R","target":[-0.26,0.84,0.345]},{"chain":"leg.L","target":[0.1,0.075,0.525],"pole":[0.1,0.5,1.525]},{"chain":"leg.R","target":[-0.1,0.1012,0.285],"pole":[-0.1,0.5,1.285]}]},
  {"frame":6,"curve":"ease_in_out","root_offset":[0,-0.12,0.3],"torso_tilt_deg":[-45,0,0],"root_rot_deg":[-0.0,0,0],"ik":[{"chain":"arm.L","target":[0.26,0.84,0.42]},{"chain":"arm.R","target":[-0.26,0.84,0.42]},{"chain":"leg.L","target":[0.1,0.075,0.6],"pole":[0.1,0.5,1.6]},{"chain":"leg.R","target":[-0.1,0.075,0.38],"pole":[-0.1,0.5,1.38]}]},
  {"frame":14,"curve":"ease_in_out","root_offset":[0,-0.15,0.3],"torso_tilt_deg":[-18.0,0,0],"root_rot_deg":[0.0,0,0],"ik":[{"chain":"arm.L","target":[0.26,0.84,0.42]},{"chain":"arm.R","target":[-0.26,0.84,0.42]},{"chain":"leg.L","target":[0.1,0.075,0.6],"pole":[0.1,0.5,1.6]},{"chain":"leg.R","target":[-0.1,0.075,0.38],"pole":[-0.1,0.5,1.38]}]},
  {"frame":22,"curve":"linear","root_offset":[0,-0.072,0.3],"torso_tilt_deg":[0,0,0],"root_rot_deg":[-0.0,0,0],"ik":[{"chain":"arm.L","target":[0.26,0.84,0.42]},{"chain":"arm.R","target":[-0.26,0.84,0.42]},{"chain":"leg.L","target":[0.1,0.075,0.6],"pole":[0.1,0.5,1.6]},{"chain":"leg.R","target":[-0.1,0.075,0.38],"pole":[-0.1,0.5,1.38]}]}],
 "ik_targets":[
  {"bones":["thigh.L","shin.L","foot.L"],"target_pos":[0.1,0.075,0.6],"from_frame":6,"to_frame":22},
  {"bones":["thigh.R","shin.R","foot.R"],"target_pos":[-0.1,0.075,0.38],"from_frame":6,"to_frame":22}]
}
```
```json patch=score
{"model":"brk_b.glb","clip":"BrakeB","config":{"feet":[
  {"bone":"foot.L","contacts":[false,false,false,false,false,false,true,true,true,true,true,true,true,true,true,true,true,true,true,true,true,true,true]},
  {"bone":"toe.L","contacts":[false,false,false,false,false,false,true,true,true,true,true,true,true,true,true,true,true,true,true,true,true,true,true]},
  {"bone":"foot.R","contacts":[false,false,false,false,false,false,true,true,true,true,true,true,true,true,true,true,true,true,true,true,true,true,true]},
  {"bone":"toe.R","contacts":[false,false,false,false,false,false,true,true,true,true,true,true,true,true,true,true,true,true,true,true,true,true,true]}]}}
```
질주 체공 마스크 시연(3.0 m/s, 20f 주기, 체공 F6..9·F16..19, 4단 공식 5의 개선 전 상태):
```json patch=clip-edit
{"clip":"Run","output":"run.glb","frames":21,"deltas":[],
 "keyposes":[
  {"frame":0,"curve":"linear","root_offset":[0,-0.1,0],"root_rot_deg":[8,0,0],"ik":[{"chain":"arm.L","target":[0.26,0.84,0.1]},{"chain":"arm.R","target":[-0.26,0.84,0.1]},{"chain":"leg.L","target":[0.1,0.075,0.25],"pole":[0.1,0.5,1.25]},{"chain":"leg.R","target":[-0.1,0.25,-0.18],"pole":[-0.1,0.5,0.82]}]},
  {"frame":5,"curve":"linear","root_offset":[0,-0.1,0.5],"root_rot_deg":[8,0,0],"ik":[{"chain":"arm.L","target":[0.26,0.84,0.6]},{"chain":"arm.R","target":[-0.26,0.84,0.6]},{"chain":"leg.L","target":[0.1,0.075,0.25],"pole":[0.1,0.5,1.25]},{"chain":"leg.R","target":[-0.1,0.25,0.54],"pole":[-0.1,0.5,1.54]}]},
  {"frame":8,"curve":"linear","root_offset":[0,-0.04,0.8],"root_rot_deg":[8,0,0],"ik":[{"chain":"arm.L","target":[0.26,0.84,0.9]},{"chain":"arm.R","target":[-0.26,0.84,0.9]},{"chain":"leg.L","target":[0.1,0.15,0.54],"pole":[0.1,0.5,1.54]},{"chain":"leg.R","target":[-0.1,0.12,1.05],"pole":[-0.1,0.5,2.05]}]},
  {"frame":10,"curve":"linear","root_offset":[0,-0.1,1.0],"root_rot_deg":[8,0,0],"ik":[{"chain":"arm.L","target":[0.26,0.84,1.1]},{"chain":"arm.R","target":[-0.26,0.84,1.1]},{"chain":"leg.L","target":[0.1,0.28,0.82],"pole":[0.1,0.5,1.82]},{"chain":"leg.R","target":[-0.1,0.075,1.25],"pole":[-0.1,0.5,2.25]}]},
  {"frame":15,"curve":"linear","root_offset":[0,-0.1,1.5],"root_rot_deg":[8,0,0],"ik":[{"chain":"arm.L","target":[0.26,0.84,1.6]},{"chain":"arm.R","target":[-0.26,0.84,1.6]},{"chain":"leg.L","target":[0.1,0.25,1.54],"pole":[0.1,0.5,2.54]},{"chain":"leg.R","target":[-0.1,0.075,1.25],"pole":[-0.1,0.5,2.25]}]},
  {"frame":18,"curve":"linear","root_offset":[0,-0.04,1.8],"root_rot_deg":[8,0,0],"ik":[{"chain":"arm.L","target":[0.26,0.84,1.9]},{"chain":"arm.R","target":[-0.26,0.84,1.9]},{"chain":"leg.L","target":[0.1,0.12,2.05],"pole":[0.1,0.5,3.05]},{"chain":"leg.R","target":[-0.1,0.15,1.54],"pole":[-0.1,0.5,2.54]}]},
  {"frame":20,"curve":"linear","root_offset":[0,-0.1,2.0],"root_rot_deg":[8,0,0],"ik":[{"chain":"arm.L","target":[0.26,0.84,2.1]},{"chain":"arm.R","target":[-0.26,0.84,2.1]},{"chain":"leg.L","target":[0.1,0.075,2.25],"pole":[0.1,0.5,3.25]},{"chain":"leg.R","target":[-0.1,0.25,1.82],"pole":[-0.1,0.5,2.82]}]}],
 "ik_targets":[
  {"bones":["thigh.L","shin.L","foot.L"],"target_pos":[0.1,0.075,0.25],"from_frame":0,"to_frame":5},
  {"bones":["thigh.R","shin.R","foot.R"],"target_pos":[-0.1,0.075,1.25],"from_frame":10,"to_frame":15},
  {"bones":["thigh.L","shin.L","foot.L"],"target_pos":[0.1,0.075,2.25],"from_frame":20,"to_frame":20}]}
```
```json patch=score expect=warn
{"model":"run.glb","clip":"Run","config":{"feet":[{"bone":"foot.L","contacts":[true,true,true,true,true,true,false,false,false,false,false,false,false,false,false,false,false,false,false,false,true]},{"bone":"foot.R","contacts":[false,false,false,false,false,false,false,false,false,false,true,true,true,true,true,true,false,false,false,false,false]}]}}
```
축 B 정지 홀드 4f(F6 포즈를 F6..F10에 유지, `retime`은 원본 프레임이 순증가해야 해서 6.05를 쓴다) → 잔상·히트스톱 렌더:
```json
{"op":"clip-edit","model":"brk_b.glb","source_clip":"BrakeB","clip":"BrakeBH","output":"brk_bh.glb","retime":[[0,0],[6,6],[6.05,10],[22,26]]}
```
```json patch=shot
{"model":"brk_bh.glb","clip":"BrakeBH","frame":8,"output":"brk_b_f8.png","ghost_trail":[{"actor":0,"t0":0,"t1":0.2,"count":4,"step_frames":2,"opacity":0.35}],"hitstops":[{"t":0.2,"duration_s":0.1}],
 "vfx_particles":[{"kind":"dust","attach":{"actor":0,"bone":"foot.L","offset":[0,-0.06,0]},"t0":0,"t1":0.2,"count":80,"life_s":0.5,"speed":0.8,"spread_deg":50,"dir":[0,0.4,-1],"gravity":-1.5,"drag":2.0,"size":[0.05,0.16],"color":[[0.55,0.48,0.40],[0.45,0.40,0.35]],"opacity":0.8,"blend":"alpha"}]}
```
4족 트롯(무릎 `landmarks` 재리깅 → Fr 0.03 걷기 영역 트롯 → 위 축 오류 시연 → 앞발 매핑 PASS):
```json
{"op":"rig","model":"beast_static.glb","skeleton":"quadruped","front":[0,0,-1],"output":"beast_rig.glb","rig_qa":false,"landmark_space":"world","landmarks":{"front_shin.L":[0.11,0.26,-0.37],"hind_shin.L":[0.11,0.26,0.37]}}
```
```json
{"op":"clip-edit","model":"beast_rig.glb","clip":"Trot","output":"q_trot.glb","fps":30,"frames":33,
 "keyposes":[
  {"frame":0,"curve":"linear","root_offset":[0,-0.06,-0.0],"ik":[{"chain":"front_leg.L","target":[0.111,0.0,-0.25]},{"chain":"front_leg.R","target":[-0.111,0.0,-0.45]},{"chain":"hind_leg.L","target":[0.111,0.0,0.25]},{"chain":"hind_leg.R","target":[-0.111,0.0,0.45]}]},
  {"frame":8,"curve":"linear","root_offset":[0,-0.06,-0.1],"ik":[{"chain":"front_leg.L","target":[0.111,0.06,-0.45]},{"chain":"front_leg.R","target":[-0.111,0.0,-0.45]},{"chain":"hind_leg.L","target":[0.111,0.0,0.25]},{"chain":"hind_leg.R","target":[-0.111,0.06,0.25]}]},
  {"frame":16,"curve":"linear","root_offset":[0,-0.06,-0.2],"ik":[{"chain":"front_leg.L","target":[0.111,0.0,-0.65]},{"chain":"front_leg.R","target":[-0.111,0.0,-0.45]},{"chain":"hind_leg.L","target":[0.111,0.0,0.25]},{"chain":"hind_leg.R","target":[-0.111,0.0,0.05]}]},
  {"frame":24,"curve":"linear","root_offset":[0,-0.06,-0.3],"ik":[{"chain":"front_leg.L","target":[0.111,0.0,-0.65]},{"chain":"front_leg.R","target":[-0.111,0.06,-0.65]},{"chain":"hind_leg.L","target":[0.111,0.06,0.05]},{"chain":"hind_leg.R","target":[-0.111,0.0,0.05]}]},
  {"frame":32,"curve":"linear","root_offset":[0,-0.06,-0.4],"ik":[{"chain":"front_leg.L","target":[0.111,0.0,-0.65]},{"chain":"front_leg.R","target":[-0.111,0.0,-0.85]},{"chain":"hind_leg.L","target":[0.111,0.0,-0.15]},{"chain":"hind_leg.R","target":[-0.111,0.0,0.05]}]}],
 "ik_targets":[
  {"bones":["front_upper_leg.L","front_shin.L","front_paw.L"],"target_pos":[0.111,0.0,-0.65],"from_frame":16,"to_frame":31},
  {"bones":["front_upper_leg.R","front_shin.R","front_paw.R"],"target_pos":[-0.111,0.0,-0.45],"from_frame":0,"to_frame":15},
  {"bones":["front_upper_leg.R","front_shin.R","front_paw.R"],"target_pos":[-0.111,0.0,-0.85],"from_frame":32,"to_frame":32},
  {"bones":["hind_upper_leg.L","hind_shin.L","hind_paw.L"],"target_pos":[0.111,0.0,0.25],"from_frame":0,"to_frame":15},
  {"bones":["hind_upper_leg.L","hind_shin.L","hind_paw.L"],"target_pos":[0.111,0.0,-0.15],"from_frame":32,"to_frame":32},
  {"bones":["hind_upper_leg.R","hind_shin.R","hind_paw.R"],"target_pos":[-0.111,0.0,0.05],"from_frame":16,"to_frame":31}]
}
```
```json expect=warn
{"op":"score","model":"q_trot.glb","clip":"Trot","output_mode":"gate",
 "thresholds":{"jitter_m_s2":{"warn":35,"fail":100,"direction":"max"},"foot_slide_cm":{"warn":0.55,"fail":2.2,"direction":"max"},"bone_length_change_pct":{"warn":0.1,"fail":1,"direction":"max"},"floor_penetration_cm":{"warn":0.55,"fail":1.66,"direction":"max"}},
 "config":{"feet":[
  {"bone":"front_paw.L","contacts":[false,false,false,false,false,false,false,false,false,false,false,false,false,false,false,false,true,true,true,true,true,true,true,true,true,true,true,true,true,true,true,true,false]},
  {"bone":"front_paw.R","contacts":[true,true,true,true,true,true,true,true,true,true,true,true,true,true,true,true,false,false,false,false,false,false,false,false,false,false,false,false,false,false,false,false,true]},
  {"bone":"hind_paw.L","contacts":[true,true,true,true,true,true,true,true,true,true,true,true,true,true,true,true,false,false,false,false,false,false,false,false,false,false,false,false,false,false,false,false,true]},
  {"bone":"hind_paw.R","contacts":[false,false,false,false,false,false,false,false,false,false,false,false,false,false,false,false,true,true,true,true,true,true,true,true,true,true,true,true,true,true,true,true,false]}]}}
```
```json patch=score
{"humanoid_rig":{"left_foot":"front_paw.L","right_foot":"front_paw.R"}}
```
군중 위상 분산(제자리 → 2주기 → 11f·22f 시프트 → 배우 3명, 바닥 있는 렌더):
```json
{"op":"root-motion","model":"hero.glb","source_clip":"Walk","clip":"WalkIP","bone":"pelvis","mode":"in_place","output":"walk_ip.glb"}
```
```json
{"op":"clip-edit","model":"walk_ip.glb","source_clip":"WalkIP","clip":"WalkIP2","output":"walk_ip2.glb","append_clips":[{"clip":"WalkIP"}]}
```
```json
{"op":"clip-edit","model":"walk_ip2.glb","source_clip":"WalkIP2","clip":"WalkP11","output":"walk_p11.glb","retime":[[11,0],[43,32]]}
```
```json patch=clip-edit
{"model":"walk_p11.glb","clip":"WalkP22","output":"walk_p22.glb","retime":[[22,0],[54,32]]}
```
```json
{"op":"shot","frame":36,"width":640,"height":360,"look_preset":"studio_pbr","floor_color":[0.03,0.03,0.035],"renderer":"gpu","output":"crowd_f36.png","camera":{"pos":[3.2,2.2,4.2],"target":[0,0.6,1.2],"fov_deg":45},
 "actors":[
  {"model":"walk_p22.glb","clip":"WalkIP","beats":[{"t0":0,"t1":2.4,"clip":"WalkIP","speed":1.0,"loop":true,"from":[0,0,0,0],"to":[0,0,1.62,0]}]},
  {"model":"walk_p22.glb","clip":"WalkP11","beats":[{"t0":0,"t1":2.4,"clip":"WalkP11","speed":0.96,"loop":true,"from":[0.75,0,-0.35,0],"to":[0.75,0,1.205,0]}]},
  {"model":"walk_p22.glb","clip":"WalkP22","beats":[{"t0":0,"t1":2.4,"clip":"WalkP22","speed":0.92,"loop":true,"from":[-0.75,0,0.3,0],"to":[-0.75,0,1.79,0]}]}]}
```

2패스
```json
{"op":"motion-sheet","model":"brk.glb","clip":"BrakeA","output":"brk_sheet_t.png","bones":["pelvis","chest","foot.L","toe.L","foot.R"],"start_frame":16,"end_frame":40}
```
판독: 지지 다각형(청록)과 질량중심 원은 hero 프레임(프레임 간 이동이 가장 큰 프레임) 1장에만 그려지므로(`src/motion_sheet.rs:415-433`, `:611`) `start_frame` T로 잘라 정지 뒤 구간을 본다. 원이 다각형에서 0.14·h 넘게 떨어지면 `COM_DRIFT` 원인, 그 안쪽인데 두 발 중앙 쪽이 아니면 디딤 비율 부족이다. 발끝이 T..T+16에 아래로 호를 그리는 것은 뒤꿈치 축 회전이라 정상이다.

미실측과 사유: 4족 질주(갤럽·바운드)와 4족 급제동은 키트 beast에서 판정할 수 없다. Fr 0.5 트롯부터 발 가속 물리 하한이 `jitter_m_s2` 임계 35의 2~2.7배이고(4단 공식 6), 더 빠른 걸음새는 하한이 더 높다. 대체 경로는 2족 급제동 규칙(등감속 a, 마스크, 정지 뒤 `deltas`)을 대각 쌍마다 적용하고 `sample` 속도 단조성과 마스크 gate의 `FOOT_SLIDE`·`COM_DRIFT`로 판정하는 것이다. 뒤꿈치 들림 이륙(경계 사례, 발목을 올리는 다리 IK 키가 필요), 정강이 꺾임이 보이는 4족 메시도 미실측이다.

> 검증: 2026-12-09, 20블록 실행 오류 0. `BrakeA` 마스크 gate PASS, 마스크 없음 FAIL, `BrakeB` PASS, `Run` WARN, 트롯 매핑 없음 WARN → 앞발 매핑 PASS. `sample` 대표 클립: 골반 3.05 → 0.16 m/s 프레임당 −0.16~−0.20, 재가속비 1.43, T+16 디딤 비율 45%, 발 z T−1 → T 0.3 cm. 렌더 `brk_f12.png`(F12, 미끄럼 발 먼지), `brk_b_f8.png`(홀드 중 잔상), `crowd_f36.png`(GPU, 바닥·그림자, 다리 위상 3가지, `visual_readability` ok 0.34), `brk_sheet_t.png`(hero T+9, 질량중심 원이 두 발 사이) 육안 확인.
