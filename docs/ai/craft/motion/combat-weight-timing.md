# 전투 동작의 무게감과 타이밍
> 맨손 내려치기의 무게(축 A)와 반응성(축 B), 패링·회피·다운·이어붙이기 예외 | op: `clip-edit`, `score`, `sample`, `motion-sheet`, `shot` | 선행 무렌더 게이트: `score` gate(`config.feet`에 foot·toe 4본) + `sample` 계측 | 경계: `docs/ai/motion.md`의 `append_clips`·`additive_layers` 레시피는 가리키기만 한다. 무기 부착과 그립 관통 면제는 `rigging/apparel-and-sockets.md` 소관이다.

H = `inspect` 높이(키트 1.70 m), 30 fps. `sample` `result[f][bone]`으로: 손 속도 v = |Δhand.R| × fps, 비 = 스윙 최고 v ÷ 예비 최고 v, 팔 폄 = |upper_arm.R − hand.R| ÷ 팔 길이, 팔 각 = 어깨→손이 수평 아래로 내려간 각, 무릎 전방 거리 = 무릎(shin)에서 엉덩이–발목 직선에 내린 수선의 수평 발 방향(toe − foot) 성분(양수 = 앞), 손 낙차 = 예비 끝 손 y − 그 뒤 최저 손 y. T = 타격 프레임(v ≥ 0.95 × 스윙 최고이면서 팔 각 ≥ 15°인 첫 프레임, 직접 기록).
JITTER = |Δv| × fps(m/s², WARN 35 / FAIL 100, 엔진 고정)에는 타격 면제가 없다 → 본마다 Δv ≤ 35/fps(30 fps 1.17 m/s). 엔진 임계는 절대 cm, 키트 실측 길이는 1.7 m 실측이다.
키프레임을 조금씩 손으로 여러 번 고치지 않는다. `trails`·`score` 결과의 `suggested_patches`를 한 번에 모아 적용하고(`motion-sheet`에는 이 필드가 없다, 그림 판독용), 수정 패스는 최대 2회 후 멈춘다.

## 1단 — 의도 스위치 (3D Creative Coordinates)
| 좌표값 | 원인 → 이 카드에서 바뀌는 키 |
|---|---|
| `[매체·연출 톤]` 사실 컷신(축 A) | 입력 지연이 없어 예비를 시간으로 보여줄 수 있다 → 예비 원본 + 정지 구간 유지, 비 ≥ 3 (2단 정지·가속 행) |
| `[매체·연출 톤]` 반응형 게임(축 B) | 시작~T가 체감 반응 시간이다 → `retime`으로 예비 앞을 자르고 정지·타격은 1:1 (4단) |
| `[매체·연출 톤]` NPR | 강체 손 본 스키닝은 스미어 모양을 못 만든다 → 모양은 `shot` 트레일(잔상 `count` 4, `step_frames` 1, 리본 `lifetime_frames` 6), GLB는 손목 회전 드래그만 |
| `[카메라 거리·스케일]` 근접 | 손목 회전이 보이는데 `impact_frames` 여백 ±2f가 그 POPPING을 가린다 → T±2f 회전은 `impact_margin_frames` 0 gate로 한 번 더 본다 (키트 실측: 1f 35° 꺾기가 여백 2에서 PASS, 0에서 POPPING 70.8° WARN) |
| `[질량·에너지 등급]` 중량 | 체중이 팔보다 먼저 출발해야 무게로 읽힌다 → 골반 앞 이동을 정지 구간 키에, T 뒤 하강 키 (2단 정지·착지 반동 행) |
| `[런타임 환경 체크]` Free Core | 기준: 모든 키가 코어 스키마에 있고 예약어(`src/ext.rs:332`) 0개 → 충족. `time_scale_keys`는 `shot` 전용(`clip-edit`·`score`는 unknown field). `hitstops`는 `shot`에서 렌더 정지, `score`에서 면제 구간이고 `clip-edit`에는 없다 → 게임의 정지는 엔진 재생으로 구현한다 |

## 2단 — 강약 배분표 (Precision Focus 20% vs Economy & Cheat 80%)
| 구분 | 지점 | 수치 기준과 수단 (키트 실측) |
|---|---|---|
| 20% | 예비 끝 정지 | T−19~T−12에 v ≤ 0.035 m/s가 3f 이상. 같은 손 목표의 `hold` 키 + 3f 뒤 같은 키, `smooth_spans` 제외. 정지 중 골반을 앞으로 0.08 * H 구동해 골반 최고속이 정지 안에 온다 (8f, 골반 이동 0.082 * H, 최고속 T−14) |
| 20% | 예비 끝 자세 | 손 y ≥ 0.90 * H, 손이 어깨 본 바깥 ≤ 0.06 * H, 손 z ≤ 어깨 z(어깨 위·뒤), 팔 폄 ≥ 0.85 (0.94 * H, 0.058 * H, −0.044 * H, 0.90) |
| 20% | 스윙 가속 | 정지 끝부터 스윙 최고속까지 v가 매 프레임 증가, T는 최고속 95% 평탄 구간 안 (0.40 → 3.77 m/s, 최고 T−2, v(T) 0.96배, 비 3.27) |
| 20% | T 자세 | 팔 각 ≥ 15°(손 y ≤ 어깨 y − 0.08 * H), 팔 폄 ≥ 0.85, 몸통(골반→목) 앞 ≥ 15°, 엉덩이 접힘(골반→척추) ≥ 5° (21°, 0.106 * H 아래, 0.88, 18.5°, 9.7°) |
| 20% | 착지 반동 | T 뒤 골반 하강 0.02~0.03 * H, 최저 T+4~T+8, 10f 안에 회복. 예비 끝 → 팔로스루 최저 손 낙차 ≥ 0.45 * H(T까지 ≥ 0.40 * H) (0.021 * H, T+6, 6f, 0.50 * H, 0.405 * H) |
| 20% | 발·무릎 | 발끝 수평 이동 ≤ 0.006 * H(FOOT_SLIDE WARN 1 cm 미만), 무릎 전방 거리 > 0 전 프레임 (0.10 cm, 최소 L 0.048 * H, R 0.085 * H. 스탠스 발목 앞뒤 0.29 * H, 좌우 0.15 * H) |
| 80% | 예비 경로·복귀 | 키 2~3개 + `sigma` 2.0~2.5. 비 ≥ 3이면 경로를 다듬지 않는다 |
| 80% | 반대 팔 | 정지 끝~T+9에 ≥ 0.11 * H 당기고 정지 ≤ 3f인지만 본다 (0.118 * H, 2f) |
| 80% | 트레일·히트스톱 | `shot` 렌더 전용이라 gate 지표 변화 0 |

80% 행에는 재시도 턴을 쓰지 않는다. 조건: 발끝 포함 gate PASS이고 20% 계측이 모두 기준 안이면 수정 0회.

## 3단 — 자유도 분리 바닥선 (Locked vs Free DoF & Solver Reality)
| 축 | Locked / Free | 수단과 근거 (키트 실측) |
|---|---|---|
| 발 볼 위치 | Locked 전 구간 | `ik_targets` `[shin,foot,toe]`(pole [0,0,−1]). 앞발은 `[thigh,shin,foot]`(pole [0,0,1])과 2회 교대 (뒷발 발목만 잠그면 toe.R 5.8 cm FAIL, 앞발 발끝 사슬을 빼면 toe.L 4.2 cm FAIL) |
| 무릎 굽힘면 | Locked = 발끝 쪽 | 다리에 거는 모든 `ik_targets`에 `pole`. 없으면 `Pole::CurrentBend`(`src/reach.rs:927-928`)로 앞 패스의 굽힘면을 잇는다 (pole 삭제: gate PASS인데 무릎 −0.126 * H, 역관절). keypose `ik`는 pole을 빼면 다리 사슬에 정면(`roles.forward`, `src/pose_synth.rs:372-380`)을 쓴다 (`leg.R` 무릎 최소 0.085 * H) |
| 뒷발 yaw·뒤꿈치 | Free, 골반 회전 구간 | 들린 구간 keypose `leg.R` 목표를 발끝 중심 바깥·위로, pole은 휴식 굽힘 방향(전 구간)과 최대 yaw 방향(창, ease ≥ 5f) 2개. 고정 pole 하나는 yaw를 지운다(`src/kinematics.rs:41-43`) (yaw 30.4°, 들림 0.028 * H. 고정 pole만이면 −0.8°) |
| 뒤꿈치 내림 | 8f | 12f는 FOOT_SLIDE foot.R 3.9 cm WARN(복귀 압축으로 JITTER 79.7 동반) |
| 팔 스윙 호 | Free 회전 | 타격·팔로스루 키 팔은 `bone_rot_deg`. 양 끝 키가 같은 IK 사슬이면 목표를 직선 보간해 다시 푼다(`src/pose_synth.rs:560-572`) |

센서 사각지대 (소스):
- foot_slide는 접지 프레임(0프레임 높이 + 0.035 m 이하, 수직 속도 ≤ 0.25 m/s. `config` 기본값, `src/quality.rs:918-923`)의 수평 이동만 잰다. 들린 뒤꿈치의 이동은 재지 않는다. 무릎 방향 센서는 없다(`config.limits`는 부호 없는 각, `:953`).
- `impact_frames`·`config.hit_frame`(최상위 키 아님) ± `impact_margin_frames`(기본 2, 0~10)와 `score` `hitstops`(±1.5f)는 그 프레임의 FALL·부유·COM_DRIFT·기울기·저크·POPPING·궤적·팔로스루 측정을 끈다(`src/dynamics/kinetics.rs:102-139`). `allow_fall`은 FALL·COM_DRIFT를, `allow_bone_stretch`는 목록 본이 끝인 마디의 길이 검사를 클립 전체에서 끈다(`src/quality.rs:1686`, `:1750`, `:635-645`). JITTER·FOOT_SLIDE에는 면제 키가 없다. MESH_PEN은 `mesh_penetration:false`·`allow_self_penetration`, FLOOR_PEN은 `config.floor_y`로 바뀌므로 불합격을 통과시키는 용도로 쓰지 않는다.

자산 한계 (키트 실측): 예비 손 0.94 * H는 이 마네킹에서 Head↔UpperArm 관통 직전 값이다. 메시가 다르면 손 y를 0.02 * H씩 올리며 MESH_PEN을 본다. T 키에서 손을 어깨 아래로 내리면(위팔 125°) Torso↔RightForeArm 2.2 cm FAIL 또는 JITTER 40.8 WARN이므로, 키 대신 T 지정을 내림 구간으로 옮겨 맞춘다. 예비 팔 pole을 앞·위로 돌리면 RightUpperArm↔RightHand 1.9 cm FAIL.

## 4단 — 유파 대립 축 & 연동 보상 공식 (Rival Axes & Coupled Formulas)
| 지점 | [축 A: 물리 사실주의] | [축 B: 초고속 반응형] |
|---|---|---|
| 예비 | 원본 예비 + 정지 | `retime`으로 앞만 자른다(비 3.47) |
| 타격 속도 | GLB 원본 | 렌더 `time_scale_keys`, 또는 GLB 압축 c 1.29(`expect=warn` 선택지) |
| 프레임 생략·정지 | 없음 | `shot` `hitstops` 0.1 s + 트레일 |
| 오버랩 | 손목 회전 드래그(GLB) | 리본·잔상(렌더) |

- [축 A] If 골반 이동과 타격이 같은 키 → 손이 골반보다 먼저 정점(`reversed`) → Must 골반 이동을 정지 구간 키로 옮김 + 손 정지 ≥ 3f (키트 실측: 같은 키 `reversed` 손 F44.9·골반 F45.6 → 분리 후 `sequential` 골반 F32.0).
- [축 A] If 스윙 양 끝 키에 같은 팔 IK → 직선 경로로 팔이 접히고 경유 키는 속도를 꺾음 → Must 팔을 `bone_rot_deg`로 + 팔로스루는 같은 회전축 0.5배 연장 (키트 실측: 경유 키 2.74 → 1.33 m/s, JITTER 84.9 WARN. 0.65배는 MESH_PEN Torso↔RightForeArm 4.3 cm FAIL).
- [축 B] If GLB 안에서 구간을 c배 압축 → JITTER ≈ J·c² → Must c ≤ √(35/J) + 그 이상의 속도감은 렌더·게임 재생 속도(체감용, 지표 무관) (키트 실측: J 29.8 → 한계 1.08. 1.29는 48.3 WARN, 2.25는 135.4 FAIL).
- [축 B] If 예비를 시간 압축 → 비가 1/c로 떨어지는데 gate는 PASS → Must 압축 대신 앞을 자름 + 정지 구간은 `retime` 키로 1:1 고정 + `sample` 비 ≥ 3 (키트 실측: 예비 c 2는 비 1.66 PASS. 정지 키 구간 9f(실측 정지 8f) → 4f는 정지 안의 반대 팔 이동까지 압축돼 JITTER hand.L 102.9 FAIL).
- [축 B] If 예비 중간에서 자름 → 첫 프레임 손이 움직이는 중이라 대기 클립에서 들어가면 속도가 튐 → Must 자르는 프레임을 v ≤ 0.035 m/s 프레임으로 하거나 첫 구간 Δv ≤ 1.17 m/s/f + 대기 클립 이어붙이기 gate로 확인 (키트 실측: 손 v 1.09 m/s에서 자른 클립을 대기 뒤 `inertialize` 8f로 붙이면 FAIL MESH_PEN 1.5 cm, JITTER hand.R 50.1).
- [축 B] If `hitstops` 추가 → 트레일이 출력 시간 기준이라 정지 중 잔상이 사라짐 → Must `time_scale_keys` 1개(scale 1 가능)로 리본을 정지 중에 남긴다. 잔상은 키와 무관하게 정지 진입 뒤 `count`·`step_frames` f 안에 0%가 되고, 정지가 끝난 뒤 `count` f 동안 정지 포즈 잔상으로 나온다. 체감용, 지표 무관 (키트 실측: 잔상만 렌더 시 키 유무와 같게 F45→F48 2.72 → 0.55%).

| 상황 | 규칙 | 키 | 키트 실측 |
|---|---|---|---|
| 패링(손 먼저) | `reversed`가 정답: 손 최고 ≤ T−3, v(T) ≤ 0.15 × 손 최고, 골반 최고 ≥ T+3. 접근 ≥ 7f. 흡수 중 팔 폄이 1.0에 닿으면 손 목표도 골반과 같이 옮긴다. `retarget` 제안은 무시(`tracks` 필수 op) | 손 `ik` 키, 흡수 `root_offset` −0.035 * H | PASS. 손 고정: 폄 0.88·0.97 PASS, 1.0은 JITTER forearm.R 48.7 WARN(손을 옮기면 0.92로 PASS). 접근 6f는 43.6 WARN |
| 회피(뒤로 스텝) | 디딤 잠금을 [..들기−1]과 [착지..] 두 창으로 나누고 사이는 keypose 발 경로. 스윙 높이 ≥ 0.035 * H, 들 때 골반 후퇴 ≤ 0.042 * H | `ik_targets` `to_frame`/`from_frame`, ease 0 | PASS(후퇴 0.042 * H). 0.103 * H는 JITTER 42.4 WARN, 전체 잠금 FLOOR_PEN 5.2 cm FAIL, 스윙 0.024 * H는 FOOT_SLIDE 6.3 cm FAIL |
| 다운(한 무릎) | 시작부터 네 발 사슬 잠금, pole은 기반과 같게. 낙하 ease는 머리 Δv ≤ 1.17 m/s로. 골반 −80° 같은 깊은 넘어짐은 FALL 구간에 `impact_frames`를 5f 간격으로 추가(여백 유지) | 골반 `deltas` + `ik_targets` `from_frame` | 골반 30°는 T 외 면제 없이 PASS, 잠금 없으면 FLOOR_PEN 37.2 cm FAIL. −80° 변형: 5f 간격 PASS, 간격 25f는 FALL FAIL, 여백 10은 T±10도 끈다 |
| 이어붙이기 | 이음새 양쪽 발목 차 ≤ 0.006 * H. snap 가속도 ≈ 자세 차 × fps²라 snap은 차 ≤ 0.023 * H만. 전환 프레임 늘리기는 해법이 아니다 | 끝 정지 `retime` 대기 클립 + `inertialize` 8 | PASS. Idle 직결 FOOT_SLIDE 6.7 cm, 전환 20f 27.6 cm FAIL |
| 가산 레이어 | 몸통 가산은 팔(FK 자식)도 흔든다 → 창을 [정지 시작, T+6] 밖에, 창 끝은 클립 끝이나 위상 0(ease 없음) | `additive_layers` `from_frame`/`to_frame` | PASS, 정지 8f. 전 구간이면 gate PASS인데 정지 0f |
| 스미어 | 뼈 늘림을 T±2f에 주면 JITTER가 넘는다 → GLB는 손 본 회전 드래그 35°(T±6f) | `deltas` `rot_deg` | 드래그 gate PASS(육안 효과 미확인). 늘림 +20.7%는 JITTER 69.3 WARN |
| 렌더 시간 | `hitstops[].t`·`time_scale_keys[].t`는 출력 시간, t = 원본 프레임 / fps / scale(`src/vfx.rs:143-165`) | `shot` | 정지 t 1.5, 0.2 s → 출력 F45~51이 원본 F45 |

## 5단 — 감독 피드백 → 센서 처방 → 진단 시트 (Critique → Sensor Fix → Sheet)
1패스

| 감독 불만 | 센서: 호출·필드·임계 | 수치 처방 |
|---|---|---|
| "타격이 가벼워" | `score` full `result.dynamics.kinetic_chains[name=arm.R].pattern` ≠ `sequential` | 골반 이동 키를 T−19~T−12 정지 구간으로 옮긴다 |
| "치기 전 멈춤이 없어" | `sample` v ≤ 0.035 m/s 연속 < 3f | `hold` 키 + 3f 뒤 같은 키 |
| "휘두르다 멈칫해" | `sample` 정지 끝~스윙 최고속에서 v가 한 번이라도 감소 | 타격 구간 중간 키를 지운다 |
| "내려치기가 아니라 뻗기 같아" | `sample` 예비 끝 손 y < 0.90 * H, T 팔 각 < 15°, 또는 T 몸통 < 15° | 예비 끝 손을 어깨 위·뒤 0.94 * H에, T를 팔 각 ≥ 15° 프레임으로, `torso_tilt_deg` 피치 T 20°·T+6 30° |
| "무릎이 뒤로 꺾였어" | `sample` 무릎 전방 거리 최소 ≤ 0(gate는 PASS로 나온다) | 그 다리의 모든 `ik_targets`에 정면 `pole` |
| "발이 스케이트 타" | gate(toe 포함) FOOT_SLIDE ≥ 1 cm | `[shin,foot,toe]` 잠금, 뒤꿈치 내림 8f |
| "뒷발이 안 돌아" | `sample` 뒷발 yaw(toe − foot 방향) 최대 < 25° | 들린 구간 `leg.R` 목표를 발끝 바깥으로 + pole 창 |
| "타격 뒤 안 가라앉아" | `sample` 골반 y[T] − min y[T..] < 0.02 * H | T+6 키 `root_offset` y를 T 키보다 0.02 * H(0.034 m) 낮춘다 |

대표 체인(축 A). 내려치기 클립:
```json
{
 "op":"clip-edit","model":"hero.glb","clip":"Strike","output":"cwt.glb","fps":30,"frames":76,
 "keyposes":[
  {"frame":0,"curve":"ease_in","root_offset":[0,-0.12,0],"ik":[{"chain":"arm.R","target":[-0.22,0.98,0.2],"pole":[-1,-0.3,0]},{"chain":"arm.L","target":[0.22,1,0.18],"pole":[1,-0.3,0]},{"chain":"leg.R","target":[-0.13,0.075,-0.24]}]},
  {"frame":15,"curve":"ease_out","root_offset":[0,-0.12,-0.03],"root_rot_deg":[0,8,0],"torso_tilt_deg":[-4,10,0],"ik":[{"chain":"arm.R","target":[-0.4,1.32,0.06],"pole":[-1,-0.3,0]},{"chain":"arm.L","target":[0.21,1.06,0.3],"pole":[1,-0.3,0]},{"chain":"leg.R","target":[-0.13,0.075,-0.24]}]},
  {"frame":26,"curve":"hold","root_offset":[0,-0.11,-0.05],"root_rot_deg":[-3,15,0],"torso_tilt_deg":[-10,18,0],"ik":[{"chain":"arm.R","target":[-0.29,1.6,0.02],"pole":[-1,-0.3,0]},{"chain":"arm.L","target":[0.18,1.21,0.24],"pole":[1,-0.3,0]},{"chain":"leg.R","target":[-0.13,0.075,-0.24]}]},
  {"frame":29,"curve":"ease_in_out","root_offset":[0,-0.11,-0.05],"root_rot_deg":[-3,15,0],"torso_tilt_deg":[-10,18,0],"ik":[{"chain":"arm.R","target":[-0.29,1.6,0.02],"pole":[-1,-0.3,0]},{"chain":"arm.L","target":[0.18,1.21,0.24],"pole":[1,-0.3,0]},{"chain":"leg.R","target":[-0.13,0.075,-0.24]}]},
  {"frame":35,"curve":"ease_in","root_offset":[0,-0.13,0.04],"root_rot_deg":[4,0,0],"torso_tilt_deg":[0,8,0],"ik":[{"chain":"arm.R","target":[-0.29,1.6,0.02],"pole":[-1,-0.3,0]},{"chain":"arm.L","target":[0.23,1.05,0.46],"pole":[1,-0.3,0]},{"chain":"leg.R","target":[-0.16,0.12,-0.19]}]},
  {"frame":47,"curve":"ease_out","root_offset":[0,-0.15,0.09],"root_rot_deg":[10,-15,0],"torso_tilt_deg":[20,-8,0],"bone_rot_deg":{"upper_arm.R":[85.7,0.1,-0.1],"forearm.R":[43.2,19,-56.6]},"ik":[{"chain":"arm.L","target":[0.23,0.75,0.4],"pole":[1,-0.3,0]},{"chain":"leg.R","target":[-0.16,0.12,-0.19]}]},
  {"frame":53,"curve":"ease_in_out","root_offset":[0,-0.185,0.09],"root_rot_deg":[14,-24,0],"torso_tilt_deg":[30,-10,0],"bone_rot_deg":{"upper_arm.R":[135,-14.8,6.1],"forearm.R":[43.2,19,-56.6]},"ik":[{"chain":"arm.L","target":[0.2,0.56,0.26],"pole":[1,-0.3,0]},{"chain":"leg.R","target":[-0.16,0.12,-0.19]}]},
  {"frame":61,"curve":"ease_in_out","root_offset":[0,-0.15,0.08],"root_rot_deg":[8,-12,0],"torso_tilt_deg":[16,-6,0],"ik":[{"chain":"arm.R","target":[-0.2,0.82,0.45],"pole":[-1,-0.3,0]},{"chain":"arm.L","target":[0.23,0.66,0.31],"pole":[1,-0.3,0]},{"chain":"leg.R","target":[-0.16,0.12,-0.19]}]},
  {"frame":69,"root_offset":[0,-0.12,0],"ik":[{"chain":"arm.R","target":[-0.22,0.98,0.2],"pole":[-1,-0.3,0]},{"chain":"arm.L","target":[0.22,1,0.18],"pole":[1,-0.3,0]},{"chain":"leg.R","target":[-0.13,0.075,-0.24]}]}
 ],
 "ik_targets":[
  {"bones":["shin.L","foot.L","toe.L"],"target_pos":[0.13,0.026,0.362],"pole":[0,0,-1]},
  {"bones":["thigh.L","shin.L","foot.L"],"target_pos":[0.13,0.075,0.26],"pole":[0,0,1]},
  {"bones":["shin.L","foot.L","toe.L"],"target_pos":[0.13,0.026,0.362],"pole":[0,0,-1]},
  {"bones":["thigh.L","shin.L","foot.L"],"target_pos":[0.13,0.075,0.26],"pole":[0,0,1]},
  {"bones":["shin.R","foot.R","toe.R"],"target_pos":[-0.13,0.026,-0.138],"pole":[0,0.5,-0.87]},
  {"bones":["shin.R","foot.R","toe.R"],"target_pos":[-0.13,0.026,-0.138],"pole":[-0.28,0.67,-0.69],"from_frame":30,"to_frame":68,"ease_in_f":8,"ease_out_f":8}
 ],
 "smooth_spans":[
  {"from_frame":0,"to_frame":26,"sigma":2.5},
  {"from_frame":57,"to_frame":75,"sigma":2.0},
  {"bone":"forearm.R","from_frame":44,"to_frame":52,"sigma":1.3},
  {"bone":"hand.R","from_frame":44,"to_frame":64,"sigma":2.0}
 ]
}
```
T = F47(스윙 최고 F45 = T−2). 골반 `root_offset` y −0.12 m = −0.071 * H(다리 IK 특이점 회피). gate PASS:
```json
{"op":"score","model":"cwt.glb","clip":"Strike","output_mode":"gate","impact_frames":[47],"config":{"feet":[{"bone":"foot.L"},{"bone":"toe.L"},{"bone":"foot.R"},{"bone":"toe.R"}]}}
```
full 모드(지표가 모두 pass여도 `status` warn): `arm.R` `sequential`, `peak_times_s`×30 = [32.0, 32.0, 31.9, 46.8, 44.9].
```json expect=warn
{"op":"score","model":"cwt.glb","clip":"Strike","impact_frames":[47],"config":{"feet":[{"bone":"foot.L"},{"bone":"toe.L"},{"bone":"foot.R"},{"bone":"toe.R"}]}}
```
1패스 `sample` 계측 원자료:
```json
{"op":"sample","model":"cwt.glb","clip":"Strike","bones":["pelvis","spine","neck","upper_arm.R","forearm.R","hand.R","hand.L","thigh.L","shin.L","foot.L","toe.L","thigh.R","shin.R","foot.R","toe.R"],"frames":[0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31,32,33,34,35,36,37,38,39,40,41,42,43,44,45,46,47,48,49,50,51,52,53,54,55,56,57,58,59,60,61,62,63,64,65,66,67,68,69,70,71,72,73,74,75]}
```
렌더 시퀀스(T에 정지 0.1 s, 잔상 T−5f~T, 리본. 정지 중에는 리본만 남고 잔상은 정지 뒤 다시 나온다):
```json
{"op":"shot","model":"cwt.glb","clip":"Strike","format":"png_seq","start_frame":38,"end_frame":56,"width":640,"height":360,"look_preset":"studio_pbr","output":"cwt_seq","camera":{"pos":[-3.6,0.95,0.15],"target":[0,0.85,0.15],"fov_deg":36},"ghost_trail":[{"t0":1.4,"t1":1.567,"count":4,"step_frames":1,"fade_power":1.4,"tint":[1.0,0.8,0.5]}],"ribbon_trails":[{"bone":"forearm.R","to_bone":"hand.R","t0":1.2,"t1":1.6,"lifetime_frames":6,"color":[1.0,0.55,0.15],"tip_color":[1.0,0.9,0.6],"blend":"add","opacity":0.9}],"hitstops":[{"t":1.567,"duration_s":0.1}],"time_scale_keys":[{"t":0,"scale":1}]}
```
축 B: 예비 앞 15f를 잘라 예비 중간(손 0.78 * H, v 1.09 m/s)에서 시작(T = F32), PASS. 대기 클립에서 들어가려면 위 [축 B] 자르기 공식을 따른다:
```json
{"op":"clip-edit","model":"cwt.glb","clip":"StrikeB","source_clip":"Strike","output":"cwt_b.glb","retime":[[15,0],[75,60]]}
```
```json patch=score
{"model":"cwt_b.glb","clip":"StrikeB","output_mode":"gate","impact_frames":[32]}
```
축 B 선택지: 타격+팔로스루 18f → 14f(c 1.29, T = F29). 남는 것은 타격 구간 T−k~T+k(k = 3) 안의 JITTER hand.R 48.3 WARN(F27-32)뿐, FAIL 0(여백 0이어도 같음). 이 조건에서만 허용한다.
```json patch=clip-edit
{"output":"cwt_b2.glb","retime":[[15,0],[35,20],[53,34],[75,56]]}
```
```json patch=score expect=warn
{"model":"cwt_b2.glb","clip":"StrikeB","output_mode":"gate","impact_frames":[29]}
```
넘어짐(T+5부터 18f, 한 무릎 다운), PASS:
```json
{"op":"clip-edit","model":"cwt.glb","clip":"StrikeK","source_clip":"Strike","output":"kd.glb","fps":30,"deltas":[{"bone":"pelvis","trans":[0,-0.28,0.1],"rot_deg":[30,0,0],"from_frame":52,"to_frame":75,"ease_in_f":18,"ease_out_f":0}],"ik_targets":[{"bones":["thigh.L","shin.L","foot.L"],"target_pos":[0.13,0.075,0.26],"pole":[0,0,1],"from_frame":52,"to_frame":75},{"bones":["shin.L","foot.L","toe.L"],"target_pos":[0.133,0.026,0.362],"pole":[0,0,-1],"from_frame":52,"to_frame":75},{"bones":["thigh.R","shin.R","foot.R"],"target_pos":[-0.16,0.121,-0.19],"pole":[0,0,1],"from_frame":52,"to_frame":75},{"bones":["shin.R","foot.R","toe.R"],"target_pos":[-0.13,0.026,-0.138],"pole":[-0.28,0.67,-0.69],"from_frame":52,"to_frame":75}]}
```
```json patch=score
{"model":"kd.glb","clip":"StrikeK","output_mode":"gate"}
```
이어붙이기(끝 정지 F69~75로 대기 클립), PASS:
```json
{"op":"clip-edit","model":"cwt.glb","clip":"Guard","source_clip":"Strike","output":"cj_guard.glb","fps":30,"retime":[[69,0],[75,60]],"additive_layers":[{"clip":"Idle","bones":["spine","chest","neck"],"weight":1,"ref":"first_frame"}]}
```
```json
{"op":"clip-edit","model":"cj_guard.glb","clip":"StrikeJ","source_clip":"Strike","output":"cj.glb","fps":30,"append_clips":[{"clip":"Guard","transition_mode":"inertialize","transition_frames":8}]}
```
```json patch=score
{"model":"cj.glb","clip":"StrikeJ","output_mode":"gate"}
```
가산 레이어(창 T+6~끝), PASS:
```json
{"op":"clip-edit","model":"cwt.glb","clip":"StrikeA","source_clip":"Strike","output":"ad.glb","fps":30,"additive_layers":[{"clip":"Idle","bones":["spine","chest","neck"],"weight":1,"ref":"first_frame","from_frame":53,"to_frame":75}]}
```
```json patch=score
{"model":"ad.glb","clip":"StrikeA","output_mode":"gate"}
```
2패스: gate PASS와 1패스 계측 통과 뒤 한 번 연다.
```json
{"op":"motion-sheet","model":"cwt.glb","clip":"Strike","output":"cwt_sheet.png","bones":["pelvis","chest","hand.R","hand.L","shin.L","toe.L","toe.R","foot.R"],"onion_frames":[0,15,35,43,47,53,65]}
```
판독 지점:
- `hand.R` 궤적이 머리 위에서 앞·아래로 떨어지는 호 하나이고 빨강(최고속, `src/motion_sheet.rs:239`)이 T 근처에만 있는가. 예비 쪽에도 빨강이면 비 < 3.
- RIGHT 패널: 앞무릎이 발끝 쪽으로 굽고 다리가 X자로 교차하지 않는가. TOP 패널: 뒷발 발끝은 한 점, 뒤꿈치는 바깥 호인가.
- `warnings`의 `foot_sliding`이 들림 구간(T−16~T+20) `foot.R`뿐이면 피벗이다(`sample` 발끝 ≤ 1 cm 확인). toe에도 뜨면 미끄러짐.
- 빨간 원: 저크(> 250 m/s³, 중앙값 5배, `src/motion_diff.rs:424`)면 gate PASS일 때 무시. 바닥 관통(`:502-503`)이나 회전 급변(쿼터니언 부호 뒤집힘 dot < −0.1이면서 > 60°, 또는 > 115°, `:805`)이면 그 프레임 gate `failures`와 무릎 전방 거리를 본다.

> 검증: 2026-12-09, 발끝 포함 gate. `Strike` PASS(T = F47, full jitter 29.75 m/s², foot_slide 0.54 cm), 정지 8f, 손 0.40 → 3.77 m/s 단조, 비 3.27, T 팔 각 21°, `arm.R` sequential, 무릎 전방 최소 0.048 * H. 축 B PASS(비 3.47), 선택지 WARN(JITTER 48.3 m/s²). `kd`·`cj`·`ad` PASS. 패링·회피는 카드 밖 실행 PASS(EVIDENCE).
