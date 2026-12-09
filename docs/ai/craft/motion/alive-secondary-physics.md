# 살아 있는 정지 동작 — 호흡·시선·하체 정숙
> 대기·시선 전환 클립의 미세 동작 | op: `clip-edit`, `score`, `sample`, `diff`, `shot` | 선행 무렌더 게이트: `score` gate(발끝 포함 `config.feet`) + `sample` 루프 이음새·머리 진폭 | 경계: `docs/ai/motion.md` 레시피 4의 기본값·적용 순서는 반복하지 않고 가리키기만 한다.

H = `inspect` 높이(키트 `hero.glb` 1.70 m), 30 fps. 이음새 비 = `sample` `neck`의 첫·끝 프레임 거리 ÷ 프레임 간 이동 중앙값(≤ 1 합격). 화면 진폭(px) = `sample` `head` 위치의 x·y·z 범위를 실제 컷 카메라의 우·상 벡터에 투영한 값의 최대 × 이미지 높이(px) ÷ 프레임 높이(m). 정면 컷은 x, 측면 컷은 z가 지배한다. 프레임 높이는 ortho면 `ortho_scale`(`src/shot/camera.rs:403`), 원근이면 2 × 거리 × tan(`fov_deg`/2). 시선 각은 GLB 회전 채널의 머리 월드 yaw이고, `diff`의 `bones[].peak_deg`는 뼈별 로컬 각이라 월드 yaw ≈ chest + neck + head다.

## 1단 — 의도 스위치 (3D Creative Coordinates)
| 좌표 | 이 카드에서 바뀌는 수치 |
|---|---|
| `[매체·연출 톤]` 게임 루프 | `breathing`·`idle_sway`에 `loop_safe` true. 엔진이 주기 수를 max(1, round(rate × 길이))로 정수화하고 길이는 (`frames` − 1) ÷ fps다(`src/micro_motion.rs:40-47`, `:67`). (키트 실측: 없으면 이음새 흉곽 0.85°·목 3.2 mm로 이음새 비 13, 있으면 0) |
| `[카메라 거리·스케일]` 전신(프레임 높이 1.18 * H) | 머리 좌우 진폭은 3.4 × `pelvis_shift_m`이라 정면 컷에서 기본 sway가 먼저 보인다. 정면·3/4 컷이면 `pelvis_shift_m` ≤ 0.0041 × 프레임 높이(2.0 m면 0.008 m = 0.0048 * H)가 되도록 sway 3값에 0.45를 곱한다. (키트 실측: 기본값 측면 4 px = 1.1%, 정면 머리 x 61.5 mm = 11 px = 3.1%. × 0.45면 27.7 mm = 5 px = 1.4%) |
| `[카메라 거리·스케일]` 근접(프레임 높이 0.29 * H) | 측면은 호흡이, 정면은 sway가 지배한다. 호흡 3각도 × 0.25, sway 3값 × 0.11(`pelvis_shift_m` 0.002 m = 0.0012 * H). (키트 실측, ortho 0.5 m·360 px: 그대로 측면 17 px, 호흡만 × 0.25면 측면 10 px, 둘 다 × 0.25면 측면 4 px·정면 12 px, 호흡 × 0.25 + sway × 0.11이면 측면 4 px·정면 5 px) |
| `[질량·에너지 등급]` 정적 대기 | 호흡 `rate_hz` 기본 0.28 Hz를 지키려면 1주기 `frames` 108(107 간격 = 3.57 s). sway 기본 `rate_hz` 0.22는 108f에서 0.28 Hz로 올라가고, 0.22를 지키려면 `frames` 137. 양 다리 `ik_targets`를 반드시 붙인다. |
| `[질량·에너지 등급]` 운동 직후 | 호흡 `rate_hz` 0.5, 1주기 `frames` 61(2.0 s), `chest_deg` 4.4(기본 2.2의 2배). (키트 실측: 흉곽 회전 폭 1.75° → 2.95°) |
| `[런타임 환경 체크]` Free Core | 기준: 모든 키가 Core `clip-edit`에 있고 GLB 회전 키로 구워지는가. 그렇다, 애드인 승격점 0개. `shot.actors[].look_at`은 지연 없이 흉곽 0.15·목 0.35·머리 0.5로 나누는 다른 구현이다(`src/micro_motion.rs:426-428`). |

## 2단 — 강약 배분표 (Precision Focus 20% vs Economy & Cheat 80%)
| 구분 | 지점 | 수치 기준과 수단 |
|---|---|---|
| 20% | 시선 전환 첫 0.3 s | `target_keys`를 0.2 s(30 fps 6f) 선형 램프로 준다. 계단 키는 1차 지연 솔버가 첫 프레임에 최고속으로 출발해 튄다(키트: 15.8°/f, 램프 9.3°/f). 90% 도달 ≈ 0.5 × 램프 길이 + 2.0 × `lag_s`라 6f 램프에서 0.3 s 안에 닿으려면 `lag_s` ≤ 0.10. 흉곽은 머리 진행률보다 늦게 출발한다(램프 시작 + 0.13 s). 55° 초과분은 흉곽 `deltas`(4단). |
| 20% | 루프 이음새 | `sample` 이음새 비 ≤ 1을 `loop_safe`로만 맞춘다. |
| 20% | 호흡·sway 화면 진폭 | 실제 컷 방향의 머리 화면 진폭을 이미지 높이의 1.4% 이하로 맞춘다. 정면과 측면을 함께 본다(1단 배율). |
| 20% | 디딤 발끝 | 발끝 포함 gate에 `FOOT_SLIDE`가 없어야 한다. 양 다리 `ik_targets` `[thigh,shin,foot]`. |
| 80% | 어깨·위상·골반 궤적 모양 | `shoulder_deg`, `phase_rad`, `fore_aft_m`, `spine_counter_deg`는 기본값(진폭 상한이 걸리면 1단 배율)이다. gate PASS면 수정 0회, 재시도 턴을 쓰지 않는다. |
| 80% | 팔·손 | 같은 목표의 키포즈 2개(F0, 끝)로 고정하고 미세 동작을 넣지 않는다. 재시도 턴을 쓰지 않는다. |

## 3단 — 자유도 분리 바닥선 (Locked vs Free DoF & Solver Reality)
| 부위 | Locked | Free | 키와 근거 |
|---|---|---|---|
| 발목·발끝 | 위치 xyz 전 구간 | 없음 | `ik_targets` `target_pos` = 휴식 자세 발목, `ease_in_f`·`ease_out_f` 0 |
| 골반 | 높이 | 좌우 `pelvis_shift_m`, 앞뒤 `fore_aft_m` | `idle_sway`는 골반을 평행 이동해 발까지 끈다(`src/micro_motion.rs:152-158`) |
| 흉곽 | 없음 | pitch(호흡), yaw(시선 보조) | 호흡 곡선 0.5 sin φ − 0.12 sin 2φ(`:70`)의 최대 0.547 때문에 흉곽 월드 폭은 0.55 × (`chest_deg` + `spine_deg`)다 |
| 목·머리 | 없음 | yaw ≤ `max_yaw_deg`, pitch ≤ `max_pitch_deg` | `look_at`은 목 → 머리 두 뼈만 돌리고 목 몫은 `neck_share` 0.4다(`:372-393`) |

- 이탈 임계와 동반 증거: 골반 이동이 0보다 크면 `sample` `foot.*`·`toe.*` 이동 0 mm와 발끝 포함 gate의 `FOOT_SLIDE` 없음이 함께 나와야 한다(키트: 골반 18 mm, 발 0 mm). 흉곽 yaw 보조를 넣으면 `diff` 흉곽·목·머리 `peak_deg` 합이 목표 yaw ± 2° 안이어야 하고, 넘치면 오버슛이다.
- 솔버: 목은 0.65 × `lag_s`, 머리는 `lag_s` 시정수로 따라가고(`:320-329`) 머리 월드 yaw = 0.4 × 목 상태 + 0.6 × 머리 상태라 90% 도달이 단일 극의 2.3 × `lag_s`보다 빠르다. 눈 뼈 역할이 없어 "눈 먼저"는 엔진이 못 하므로 외부 리그나 모프로 한다. yaw는 흉곽 기준으로 재므로(`:310-351`) 흉곽을 `deltas`로 돌리면 머리는 남은 각만 맡는다.
- 적용 순서는 `deltas` → `breathing`/`idle_sway`/`look_at` → `ik_targets`다. 발 잠금이 sway 뒤라 골반만 흔들린다.
- 센서 사각지대: gate는 끝→처음 이음새를 보지 않는다(`sample`로 잰다). `foot_slide`는 기본으로 `foot.L/R`만 잰다(`src/quality.rs:760-763`, `src/rig.rs:450-455`). 접지 프레임은 F0 대비 상승 ≤ `config.contact_height_m`(기본 0.035 m)이고 수직 속도 ≤ `config.contact_vertical_speed_m_s`(기본 0.25 m/s)인 프레임이다(`quality.rs:918-922`). 그래서 toe를 `config.feet`에 넣는다(센서 설정, 지표 무관). 시선 도달 시간과 프레임 증분을 재는 JSON 지표는 없다. `diff` `peak_deg.frame`은 꼬리 수렴 프레임(키트 F47~F53)을 잡는다.

## 4단 — 유파 대립 축 & 연동 보상 공식 (Rival Axes & Coupled Formulas)
[축 A: 모캡 원형 보존 클린업 TD]는 서 있는 사람의 흔들림·호흡 기본 진폭을 살리고 결함만 국소로 막는다. [축 B: 키포즈 강화·게임 엔진 최적화 애니메이터]는 루프 정수화, 하체 정숙, 화면 진폭 상한을 먼저 정한다.

| 결정 지점 | 축 A | 축 B |
|---|---|---|
| `idle_sway` | 기본값 + 발 `ik_targets` | 1단 배율로 줄이고 발 잠금 |
| 호흡 주기 | `rate_hz` 0.28을 지키려고 `frames` 108 | 길이를 먼저 정하고 `loop_safe` 정수화(61f면 0.5 Hz) |
| 시선 범위 | 흉곽 `deltas`로 55° 너머까지 | `max_yaw_deg` 안에서 목·머리만 |

- [축 A] If `idle_sway.pelvis_shift_m` = X > 0 → 발이 X만큼 끌린다(18 mm, gate WARN) → Must 양 다리 `ik_targets`(`target_pos` = 휴식 발목) + `ease_in_f`·`ease_out_f` 0. (키트 실측: 발·발끝 0 mm, 골반 18 mm 유지, PASS)
- [축 A] If 목표 yaw − `max_yaw_deg` = Δ > 0 → 머리가 Δ만큼 덜 본다 → Must 흉곽 `deltas` `rot_deg` [0, Δ, 0](`from_frame` = 램프 시작 + 0.13 s(30 fps 4f), `ease_in_f` 0.2 s = 6f) + `target_keys` 6f 램프 + `lag_s` 0.10. Δ를 넘게 주면 증분이 늘어 튐 쪽으로 간다. (키트 실측: 목표 60°, Δ 5 → 머리 최종 60.0°, 최대 60.0°, 90% 도달 9f, 증분 최대 9.3°/f, 흉곽 F25 출발·F30 완료, PASS. Δ + 10이면 최대 60.9°·증분 10.0°/f, 흉곽 없이는 55.0°)
- [축 B] If 프레임 높이 1.18 * H → 0.29 * H → 측면 머리 4 → 17 px, 정면 11 → 48 px → Must 호흡 3각도 × 0.25 + `pelvis_shift_m` ≤ 0.0041 × 프레임 높이(sway 3값 × 0.11). (키트 실측: 측면 4 px, 정면 5 px, PASS. sway를 × 0.25에서 멈추면 정면 12 px)

| 상황 | 규칙 | 키 | 키트 실측 |
|---|---|---|---|
| 발 잠금 없이 sway | 개선 전 상태 | `ik_targets` 빈 배열 | `FOOT_SLIDE` 1.8 WARN |
| 시선이 느린 인물 | 90% 도달 ≈ 0.5 × 램프 길이 + 2.0 × `lag_s` | `lag_s` | 6f 램프: 0.08 → 8f, 0.10 → 9f, 0.12 → 10f, 0.15 → 12f. 계단 키: 0.12 → 8f, 0.15 → 9f, 0.3 → 18f |
| 루프 길이를 못 늘림 | `loop_safe`가 `rate_hz`를 정수 주기로 바꾼다 | `frames` | 61f에서 0.28 → 0.5 Hz, 108f면 0.28 유지 |

## 5단 — 감독 피드백 → 센서 처방 → 진단 시트 (Critique → Sensor Fix → Sheet)
1패스

| 감독 불만 | 센서와 임계 | 처방 |
|---|---|---|
| "루프마다 툭 튄다" | `sample` `neck` 이음새 비 > 1 | `loop_safe` true, `frames` = 주기 수 ÷ `rate_hz` × fps + 1 |
| "발이 미끄러진다" | 발끝 포함 gate `FOOT_SLIDE` ≥ 1 cm(엔진 고정 절대값) | 양 다리 `ik_targets`, 페이드 0 |
| "숨·흔들림이 과하다" | `sample` `head` 범위의 화면 투영 > 이미지 높이의 1.4% | 1단 배율(호흡 × 0.25, `pelvis_shift_m` ≤ 0.0041 × 프레임 높이) |
| "고개만 돌린다" | `diff`(기준 대 시선 클립) `bones[chest].peak_deg + bones[neck].peak_deg + bones[head].peak_deg` < 목표 yaw − 2° | 흉곽 `deltas` Δ, 램프 시작 + 4f부터 |
| "시선이 튄다·굼뜨다" | JSON 지표가 없다(3단). 키 계획(`target_keys` 간격 < 6f, 0.5 × 램프 + 2.0 × `lag_s` > 0.3 s)을 보고 2패스 렌더로 확인한다 | 6f 램프 + `lag_s` 0.10 |

대표 체인(루프 대기 → gate → 이음새·진폭). 범위: 측면 컷 전용·운동 직후 주기 시연이다. 61f `loop_safe`라 기본 `rate_hz`가 0.5 Hz가 되고, 기본 sway는 정면 3.1%라 정면·3/4 컷이면 1단 전신 행의 × 0.45를 건다.
```json
{"op":"clip-edit","model":"hero.glb","clip":"Live","output":"alive.glb","fps":30,"frames":61,
 "keyposes":[{"frame":0,"ik":[{"chain":"arm.L","target":[0.24,0.88,0.03]},{"chain":"arm.R","target":[-0.24,0.88,0.03]}]},
             {"frame":60,"ik":[{"chain":"arm.L","target":[0.24,0.88,0.03]},{"chain":"arm.R","target":[-0.24,0.88,0.03]}]}],
 "breathing":{"loop_safe":true},"idle_sway":{"loop_safe":true},
 "ik_targets":[{"bones":["thigh.L","shin.L","foot.L"],"target_pos":[0.1,0.075,0.034]},
               {"bones":["thigh.R","shin.R","foot.R"],"target_pos":[-0.1,0.075,0.034]}]}
```
```json
{"op":"score","model":"alive.glb","clip":"Live","output_mode":"gate","config":{"feet":[{"bone":"foot.L"},{"bone":"toe.L"},{"bone":"foot.R"},{"bone":"toe.R"}]}}
```
```json
{"op":"sample","model":"alive.glb","clip":"Live","bones":["neck","head","toe.L","toe.R"],"frames":[0,1,10,15,45,50,59,60]}
```
발 잠금을 뺀 개선 전(WARN이 의도):
```json patch=clip-edit
{"output":"alive_free.glb","ik_targets":[]}
```
```json patch=score expect=warn
{"model":"alive_free.glb"}
```
근접(호흡 × 0.25, sway × 0.11):
```json patch=clip-edit
{"output":"alive_cu.glb","breathing":{"loop_safe":true,"chest_deg":0.55,"spine_deg":0.25,"shoulder_deg":0.45},"idle_sway":{"loop_safe":true,"pelvis_shift_m":0.002,"fore_aft_m":0.0007,"spine_counter_deg":0.22}}
```
```json patch=score
{"model":"alive_cu.glb"}
```
시선 전환 + 흉곽 보조(대표 출력 위에 얹음, 목표 60°, Δ 5°, 흉곽은 램프 시작 + 4f):
```json
{"op":"clip-edit","model":"alive.glb","source_clip":"Live","clip":"Look","output":"alive_look.glb",
 "look_at":{"lag_s":0.1,"target_keys":[[0,0,1.55,3.0],[20,0,1.55,3.0],[26,2.6,1.55,1.5],[60,2.6,1.55,1.5]]},
 "deltas":[{"bone":"chest","rot_deg":[0,5,0],"from_frame":24,"to_frame":60,"ease_in_f":6}]}
```
```json patch=score
{"model":"alive_look.glb","clip":"Look"}
```
```json
{"op":"diff","model":"alive.glb","clips":["Live",{"model":"alive_look.glb","clip":"Look"}],"markers":["head"]}
```
2패스: `sample` `head` x가 최대·최소인 프레임(키트 F15·F45)을 정면으로, z가 최대·최소인 프레임(근접 클립 F14·F46)을 측면으로 렌더해 머리 윤곽 이동 px를 센다.
```json
{"op":"shot","model":"alive_cu.glb","clip":"Live","output":"alive_cu_fr15.png","width":360,"height":360,"frame":15,"camera":{"projection":"ortho","ortho_scale":0.5,"pos":[0,1.45,3],"target":[0,1.45,0]},"floor":false,"background":[40,40,40],"appearance":"clay"}
```
```json patch=shot
{"output":"alive_cu_fr45.png","frame":45}
```
```json patch=shot
{"output":"alive_cu_sd14.png","frame":14,"camera":{"projection":"ortho","ortho_scale":0.5,"pos":[3,1.45,0],"target":[0,1.45,0]}}
```
```json patch=shot
{"output":"alive_cu_sd46.png","frame":46,"camera":{"projection":"ortho","ortho_scale":0.5,"pos":[3,1.45,0],"target":[0,1.45,0]}}
```
판독: 두 뷰 중 하나라도 머리 윤곽 이동이 이미지 높이의 1.4%(360 px면 5 px)를 넘으면 1단 배율을 다시 계산한다. 정면만 넘치면 sway, 측면만 넘치면 호흡 몫이다. 발 윤곽까지 움직이면 발 잠금 누락이다. 시선은 램프 시작 + 9f(0.3 s)를 한 장 더 렌더해 머리가 목표 쪽 90%에 와 있는지, 흉곽이 머리보다 늦게 도는지 본다.

> 검증: 2026-12-09, 발끝 포함 gate. alive PASS, alive_free WARN(`FOOT_SLIDE` 1.8), alive_cu PASS(정면 5 px, 측면 4 px), alive_look PASS(`lag_s` 0.10, 흉곽 F24: 머리 최종·최대 60.0°, 90% 9f, 증분 최대 9.3°/f).
