# 렌즈·프레이밍: 화각 심리, 초점면, 프레임 돌파
> 인물 컷의 화각·거리·구도·심도 | op: `framing-qa`, `shot` | 선행 무렌더 게이트: `framing-qa` gate(`framing_margin` 0.06, `max_issues` 32) PASS | 경계: `docs/ai/cinematic.md` 레시피 8, `docs/ai/lookdev.md` `look_preset` 목록은 가리키기만 한다.

계측: H = `inspect` 높이(키트 1.70 m), 30 fps. `fov_deg` = 수직 화각. fh = 피사체 평면의 화면 세로. d = 타깃까지 3D 거리 = fh/(2·tan(fov/2))(`src/shot/camera.rs:313`), 수평 거리 = d·cos(pitch)(수평 카메라면 같다). 카메라 높이 = `camera.pos[1]`/H. f = 초점 본까지, d_bg = 배경까지 거리. r = GPU DOF 반경 px. 외곽 여백 = 클립 전체에서 무기 끝~발과 화면 위·아래 끝 사이 최소 거리(화면 높이 비).

## 1단 — 의도 스위치 (3D Creative Coordinates)
| 좌표 | 바뀌는 수치와 이유 |
|---|---|
| `[매체·연출 톤]` 고전(축 A) | 망원이라 화면 크기 박동이 작다. 거리는 fh로 정한다(4단 표). |
| `[매체·연출 톤]` 액션(축 B) | 광각 근접이라 가까운 칼이 커져 화면을 뚫는다(키트 정점 F16 1 f). |
| `[카메라 거리·스케일]` 전신 | 외곽 여백 위·아래 ≥ 0.06, 서로 차 ≤ 0.03. 예비 동작의 칼이 머리 위를 쓰므로 정점 한 프레임의 머리 위 여백은 0.21까지 남는다. |
| `[카메라 거리·스케일]` 미디엄 이하 | 센서가 크롭 의도를 몰라 `foot`·`body` 이슈가 늘 남는다. `head`·`hand`·`weapon_tip`만 판정한다. |
| `[카메라 거리·스케일]` 광각 클로즈업 | 칼 궤적까지 거리 ≥ 도달거리 + `near_clearance`(엔진 고정 0.12 m, `src/framing.rs:244`). 키트 d 0.29 * H는 여유 0.016 m로 fail. |
| `[질량·에너지 등급]` 정지 / 타격 정점 | 정지: 돌파 0. 정점: 손 속도 최고 프레임에 `weapon_tip`만 1 f 돌파 + `ribbon_trails`(3단 ②). 2 f 이상은 미측정. |
| `[런타임 환경 체크]` | Free Core(승격점 0). `"renderer":"gpu"` 고정(DOF 8배 차, 3단). `auto`는 다른 shot이 GPU를 쥐면 CPU로 간다(응답 `renderer_fallback`, `src/shot.rs:3759-3769`). |

## 2단 — 강약 배분표 (Precision Focus 20% vs Economy & Cheat 80%)
| 구분 | 지점 | 기준과 수단 |
|---|---|---|
| 20% | 눈 초점면 | `dof.focus_bone:"head"`(매 프레임 추적, `src/shot.rs:4333-4342`). 얼굴 고주파 보존비 ≥ 0.9(키트 1.00/0.91). |
| 20% | 시선 쪽 여백 | 왼쪽을 보면 `screen_offset` `[0.33,0]`(`src/shot/camera.rs:540-559`). |
| 20% | 배경 흐림 양 | `aperture` = r/(8·(1 − f/d_bg)). 식에 화각 항이 없어 같은 `aperture`면 망원이 덜 흐린다(실제 렌즈와 반대). r는 절대 px(상한 16, `src/gpu/shaders.rs:2504`, `src/gpu/pipeline.rs:3408`)라 r/세로 해상도로 옮긴다: 1080p는 720p의 1.5배 `aperture`. 키트 값은 4단 표. |
| 20% | 전신 외곽 여백 | gate `framing_margin` 0.06. 기본 0이면 발이 화면 끝에 닿아도 PASS(`src/framing.rs:243`). |
| 80% | 배경·bloom·grain, 미디엄 이하 발 이슈 | 프리셋 기본값, 발 이슈 무시. gate PASS면 수정 0회, 재시도 턴을 쓰지 않는다. |

## 3단 — 자유도 분리 바닥선 (Locked vs Free DoF & Solver Reality)
| 축 | Locked | Free | 근거 |
|---|---|---|---|
| fh | 화각을 바꿔도 유지 | fov | `shot_size` 위에 `fov_deg`만 덮으면 거리는 원래 화각 기준(`src/shot/camera.rs:349-353`): `coverage_pct.mean` 35.9 → 78.2. |
| 카메라 측 | 컷 앞뒤 같은 쪽 | 샷 안 연속 이동 | 축 = 골반 위치 + 골반 정면(`src/framing.rs:538-542`). |
| 초점 | 머리 본 | `aperture` | `focus_bone`이 `focus_distance`보다 우선(`src/film.rs:306-310`). |
| 카메라 높이 | A: pitch ≈ 0(키트 0.8°). B: ≤ 0.41 * H | A의 높이(키트 0.62 * H, 다른 값은 미측정) | 높이가 인물 뒤 배경(바닥·하늘)을 바꿔 대비가 바뀐다. |
| roll `camera.up`, `handheld_drift` | 축 A 끔 | 축 B | 둘 다 `framing-qa`가 반영한다(10° roll: `coverage_pct.max` 27.8 → 29.2; 기본 드리프트 gate PASS). |

- ② 이탈 임계와 동반 증거: `weapon_tip` 화면 밖은 손 속도 최고 프레임 1 f만(키트 손 10.36 m/s F16 = 칼날 이탈 F16). 반드시 `ribbon_trails`를 붙이되 칼끝 쪽 띠만(`base_offset` 0.7 m = 0.41 * H ~ `tip_offset` 1.0 m = 0.59 * H), `lifetime_frames` 2, `width_curve` `ease_out`, `alpha_curve` `pow` 3, `tip_color` 흰색, `sample_fps` 120. 손잡이부터 띠(base 0.25 m)를 두면 감쇠 없는 평판이 된다. `lens.motion_blur`는 카메라 이동만 재투영해(`src/film.rs:1203-1208`, `src/gpu/pipeline.rs:3416-3419`) 고정 카메라의 칼은 선명하게 멈춘다.
- ③ 센서: 뼈마다 가장 먼 정점을 투영한다(`src/framing.rs:438-452`). 칼은 이름(`sword`·`blade`·`tip`)이나 손 본의 먼 정점이 0.40 m(엔진 고정) 초과로 인식, 아니면 `weapon_tips`(`:31-60`). 사각지대: coverage·headroom은 actor 0만(`:298-372`). 180° 검사는 `step` 키, 프레임당 시선 변화 > 0.61 rad, `cuts[]` 경계에서 앞뒤 측만 비교(`:945-962`). gate 이슈는 기본 8개까지(`src/gate.rs:12-13`)이고 넘치면 심한 순으로 잘려 칼 이슈가 빠질 수 있다 → `max_issues` 32. DOF·렌즈·리본 센서는 없다.
- 렌더러: GPU DOF는 형상 없는 픽셀(하늘)만 건너뛰고(`src/gpu/shaders.rs:2499`), 자기보다 0.1 m 넘게 가까운 표본을 버려(`:2518-2520`) 전경 흐림이 윤곽 밖으로 번지지 않는다(안쪽만 흐리고 윤곽은 계단). CPU r는 GPU의 1/8(`src/film.rs:1174`). 프리셋 위의 `lens`는 프리셋 `lens` 전체를 교체한다(`src/film/presets.rs:11-15`).

## 4단 — 유파 대립 축 & 연동 보상 공식 (Rival Axes & Coupled Formulas)
[축 A: 고전 시네마 표준 (망원 압축·180° 상상선·호흡 매치컷)] vs [축 B: 역동적 액션 카메라맨 (광각 근접 왜곡·의도적 프레임 돌파·비트 하드컷)]

| 결정 | 축 A | 축 B |
|---|---|---|
| 화각·거리 | fov 12~30, 전신 fh ≥ 1.45 * H [2.46 m], d = fh/(2·tan(fov/2)) | fov 70~80, d 0.78 * H(3D), target 높이 0.71 * H |
| 카메라 높이·배경 | 수평 시선, 바닥 | ≤ 0.41 * H, 하늘 |
| 프레임 경계 | 외곽 여백 ≥ 0.06 | 정점 칼끝 1 f 돌파 + 리본 |
| 배경 r/세로(키트 계산값, 범위 미측정) | 0.0088(6.3 px/720) | 0.0082(5.9 px/720), 전경 r_fg/세로 ≤ 0.0025 |
| 반대쪽 각도 | 컷으로 넘지 않음 | 샷 안 이동으로 넘음 |

- [축 A] If fov 75 → 20(같은 fh) → d ×4.35, 1 − f/d_bg 0.737 → 0.391, r 11.8 → 6.3 px로 배경 흐림 손실 → Must 거리 재계산 + `aperture` ×1.88(r 동일). 망원은 배경을 확대해 같은 r에서도 덜 흐려 보인다(배경 기울기 보존비: 망원 3.76 0.77, 광각 2 0.71).
- [축 A] If 컷 뒤 yaw +20 → −20 → 화면 방향 반전, `line_of_action_violations` 1건 fail → Must 컷 앞뒤 yaw 부호 유지(+60 PASS) + 반대쪽은 한 샷 안 `camera_keys` `linear` 이동으로(42 f에 40°: 위반 0).
- [축 A] If `cine_anamorphic`(fov 20, 0.62 * H)으로 바꿈 → 밝은 바닥 앞 다리의 대비 0.24(warn) → Must `rim_light.strength` ≥ 2.0(0.33; 1.5는 0.31로 여유 0.03) + 카메라 높이 유지.
- [축 B] If 배경 r를 키우려 `aperture` 2 → 가까운 다리 r_fg = 8·`aperture`·(f/d_fg − 1) = 3.6 px, 안쪽만 흐리고 윤곽은 계단 → Must `aperture` ≤ 2/(8·(f/d_fg − 1))(키트 1.1; 1에서 r_fg 1.8 px, 배경 5.9 px) + 배경 분리는 로앵글·하늘로.
- [축 B] If fov ≥ 70에 카메라 높이 0.76 * H → 바닥이 인물 뒤를 채워 대비 0.22(warn) → Must 높이 ≤ 0.41 * H(0.45) + 하늘 배경. 높이를 못 낮추면 `rim_light.strength` 3(0.31; 2.5는 0.29로 여유 0.01).
- [축 B] If d < 0.30 * H → 칼날 근평면 여유 0.016 m(< 0.12 m) fail → Must d ≥ 0.78 * H + target 0.71 * H로 칼 궤적을 중앙 밖으로.

| 상황 | 규칙 | 키 | 키트 실측 |
|---|---|---|---|
| 정점 칼끝 돌파 | 무기만, 1 f, 관통 0 | gate `failures[].target`, `ribbon_trails` | F16 1 f, 타격 F18 |
| 예비 동작 칼끝 이탈 | fh를 클립 전체 gate PASS 최소값으로, d는 fov로 계산 | `framing_margin`, `camera.pos` | fh 1.40 * H는 fov 12·20·30 모두 칼날 F4 이탈, 1.45 * H는 모두 PASS(d 6.90/4.11/2.71 * H) |
| 배경 조연 | 화면에 남아야 할 인물만 `framing-qa`에 | `actors` | 2.35 * H 뒤 짐승: +60° 컷 span 14개 warn |
| 아나모픽 2.39:1 | 화면비 키가 없어 `width`:`height`로. 스트릭·고스트는 HDR 광원이 있어야 보인다 | `height` 536, `look_preset` `cine_anamorphic`, `vfx_particles[].intensity` | 불꽃 `intensity` 12: 둘 다, 4: 고스트만 희미 |
| 아나모픽 위 `lens` 추가 | 프리셋 `lens` 값 전부(`src/film/presets.rs:480-540`: `anamorphic_streaks` 0.14, `anamorphic_ghosts` 0.024, `distortion` 0.085 등)를 다시 적는다 | `lens` | `{"motion_blur":0.5}`만 주자 스트릭·고스트·왜곡이 꺼짐 |

## 5단 — 감독 피드백 → 센서 처방 → 진단 시트 (Critique → Sensor Fix → Sheet)
1패스

| 불만 | 센서(호출·필드·임계) | 처방 |
|---|---|---|
| "칼끝이 잘려" | gate(`max_issues` 32) `failures[].target`이 무기 | 정지 컷: fh 증가. 정점: 3단 ② + 리본 |
| "발이 끝에 붙어" | gate(`framing_margin` 0.06) `failures[].target`이 `foot`·`toe` | 위·아래 여백 차 ≤ 0.03로 target y 이동 |
| "배경이 안 날아가" | `shot` 응답 `renderer` ≠ `gpu` | `"renderer":"gpu"`, 목표 r로 `aperture` 계산 |
| "인물이 묻혀" | `shot` 응답 `visual_readability.min_figure_ground_contrast` < 0.28 | 4단 공식(축 A rim ≥ 2.0, 축 B 높이 ≤ 0.41 * H) |
| "컷에서 방향이 뒤집혀" | advisory `line_of_action_violations` ≥ 1 | 같은 쪽 yaw, 또는 샷 안 이동 |
| "망원인데 꽉 차" | advisory `coverage_pct.mean`이 fov를 줄이기 전보다 큼(같은 fh면 망원이 작다: fov 75 → 20에서 27.3 → 21.1) | d = fh/(2·tan(fov/2))로 다시 계산 |

대표 체인(축 A): gate → 렌더.
```json
{"op":"framing-qa","model":"hero_sword.glb","clip":"Slash","width":1280,"height":720,"output_mode":"gate","framing_margin":0.06,"max_issues":32,"camera":{"pos":[2.39,1.06,6.565],"target":[0,0.96,0],"fov_deg":20,"screen_offset":[0.33,0]}}
```
```json
{"op":"shot","model":"hero_sword.glb","clip":"Slash","frame":18,"width":1280,"height":720,"renderer":"gpu","floor":true,"look_preset":"cinematic_agx","actors":[{"model":"beast.glb","offset":[0,0,-4]}],"dof":{"focus_bone":"head","aperture":2},"camera":{"pos":[2.39,1.06,6.565],"target":[0,0.96,0],"fov_deg":20,"screen_offset":[0.33,0]},"output":"clf_a18.png"}
```
축 B: 발 크롭과 F16 칼끝 이슈로 warn이 의도다.
```json patch=framing-qa expect=warn
{"framing_margin":0,"camera":{"pos":[0.207,0.6,1.174],"target":[0,1.2,0],"fov_deg":80}}
```
```json patch=shot
{"frame":16,"dof":{"focus_bone":"head","aperture":1},"ribbon_trails":[{"bone":"hand.R","base_offset":[0,0.7,0],"tip_offset":[0,1.0,0],"lifetime_frames":2,"color":[0.45,0.6,1.0],"tip_color":[1.0,1.0,1.0],"intensity":0.9,"opacity":0.6,"blend":"add","alpha_curve":{"kind":"pow","power":3},"width_curve":{"kind":"ease_out"},"sample_fps":120}],"camera":{"pos":[0.207,0.6,1.174],"target":[0,1.2,0],"fov_deg":80},"output":"clf_b16.png"}
```
180° 위반(컷으로 반대쪽)과 교정(샷 안 이동):
```json patch=framing-qa expect=fail
{"output_mode":"advisory","cuts":[{"camera":{"pos":[2.39,1.06,6.565],"target":[0,0.96,0],"fov_deg":20},"start_frame":0,"end_frame":17},{"camera":{"pos":[-1.532,1.2,4.208],"target":[0,1.0,0],"fov_deg":30},"start_frame":18,"end_frame":42}]}
```
```json patch=framing-qa
{"output_mode":"advisory","framing_margin":0,"camera_keys":[{"frame":0,"pos":[2.39,1.06,6.565],"target":[0,0.96,0],"fov_deg":20,"curve":"linear"},{"frame":42,"pos":[-2.39,1.06,6.565],"target":[0,0.96,0],"fov_deg":20}]}
```
아나모픽 2.39:1(축 A rim 포함):
```json patch=shot
{"width":1280,"height":536,"look_preset":"cine_anamorphic","rim_light":{"strength":2.0},"vfx_particles":[{"kind":"sparks","attach":{"actor":0,"bone":"hand.R","offset":[0,0.6,0]},"count":80,"intensity":12,"life_s":0.3,"t0":0.5}],"output":"clf_ana.png"}
```
2패스: gate PASS 뒤 정점 프레임을 한 번 연다.
```json patch=shot
{"passes":["rgb","depth"],"output":"clf_sheet.png"}
```
판독: depth의 검은 영역 중 하늘만 GPU DOF가 흐리지 않는다(검은 바닥은 흐려진다). 외곽 여백의 위·아래 같음은 한 프레임이 아니라 gate(클립 전체 최소)로 판정했으므로, 시트에서는 어느 쪽도 0.06 미만이 아닌지만 본다. 얼굴이 흐리면 `focus_bone` 누락, 배경이 선명하면 `renderer` 확인, 전경 안쪽만 흐리고 윤곽이 계단이면 `aperture` 과다. `clf_b16.png` 리본: 칼날에 붙은 앞쪽 끝이 가장 밝고 멀어질수록 어두워지며(키트 열 평균 ΔRGB 319 → 92) 끝이 가늘어지는가. 띠 전체가 같은 밝기의 판이면 `base_offset`이 손잡이 쪽이다. `clf_ana.png`: 스트릭은 광원과 같은 행의 가로선, 고스트는 화면 중심 반대편에 떨어진 흐린 사본(불꽃 x 0.59 → 고스트 x 0.37).

> 검증: 2026-12-09, `framing-qa`·`shot`(GPU) 실행. 축 A gate PASS, 외곽 여백 위 0.067·아래 0.069, 대비 0.43. 축 B gate warn(이슈 7개, 칼날 F16 포함), 리본 대비 0.49. 아나모픽 rim 2.0 대비 0.33. 180° 컷 fail, 샷 안 이동 위반 0.
