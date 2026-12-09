# NPR 수묵 선과 셀 명암: 선 두께, 여백, 터미네이터
> 수묵(`ink_wash_drama`)·셀(`stylized_cel`) 인물 컷 | op: `shot` | 선행 무렌더 게이트: `shot` `framing_qa:true`, `passes:[]`의 `result.framing_qa.status` + `Hpx` 계산식 | 경계: `docs/ai/lookdev.md`의 기존 레시피는 반복하지 않고 가리키기만 한다.

계측: `H` = 모델 키(키트 1.70 m). `Hpx` = 화면 인물 세로 px ≈ `H * focal_px / d`, `focal_px = 0.5 * height / tan(fov_deg/2)`, `d = |pos - target|`(`src/shot/camera.rs:620-629`, 예측 270/139/69 대 측정 278/141/71). `k` = 요청 `width_px / Hpx`. `fg` = `shot` 응답 `result.visual_readability.min_figure_ground_contrast`(경고 < 0.28). `fg_off` = 같은 작업에 `outline:false`를 준 `fg`. `width_px`는 출력 px다. 판정 렌더는 `"renderer":"cpu"`(같은 작업 GPU `fg` 0.383, CPU 0.352).
오프라인 지표(`rgb`·`mask` PNG의 Rec.709 luma 0..1): `w_line` = on/off |Δluma| > 0.06 화소 수 ÷ 마스크 둘레. `line_dark` = 그 화소의 평균 luma 하강. 내부 = 마스크 4 px 침식 영역. 여백비 = off 렌더 내부 p50 ÷ 배경 luma. 암부 비율 = off 렌더 내부에서 luma < 0.75 * p90(내부)인 비율(알베도·노출에 상대적). 명/암 간격 = 그 기준 위 화소 중앙값 − 아래 화소 중앙값. 내부 명도 폭 = on 렌더 내부에서 선 화소 1 px 팽창을 뺀 영역의 p90 − p10. 모든 수치의 재현 행은 작업 폴더 `EVIDENCE.md`.

## 1단 — 의도 스위치 (3D Creative Coordinates)
| 좌표 | 바뀌는 수치와 이유 |
|---|---|
| `[매체·연출 톤]` 수묵 | 여백비 0.84~0.91. 내부가 종이에 가까울수록 판독을 선 하나가 맡으므로 여백비를 올리면 `dry_brush`를 내린다(4단 A2). 대표는 갈필 0.25를 지키려고 0.84를 쓴다: 0.91로 올리면 `dry_brush` 0.1까지 내려야 한다(`fg` 0.403, 갈필 끊김 0.25 → 0.1). 갈필보다 여백이 우선인 컷이면 A2의 상태를 대표로 쓴다. |
| `[매체·연출 톤]` 셀 | 터미네이터가 몸통을 가로지르도록 `key_dir` 수평 방위를 카메라에서 90~110° 돌린다(암부 비율 정면 키 0.089 → 90° 0.29, 108° 0.45, 110° 0.48. 72°는 0.19로 미달). |
| `[카메라 거리·스케일]` `Hpx` ≥ 250 | 폭 `max(1.0, k * Hpx)` 그대로(`d = 2.12 * H`, fov 35°, 360p). |
| `[카메라 거리·스케일]` `Hpx` 100~250 | 2.0 px 고정이면 k가 두 배가 되어 선이 인물 폭을 먹는다. k 식 1.0 px에서 수묵 `fg` 0.445(`d = 4.1 * H`). |
| `[카메라 거리·스케일]` `Hpx` < 100 | 하한 1.0 px. 0.51 px면 선이 사라지고(`fg` 0.371), k ≥ 0.028(2.0 px)이면 검 날이 검은 막대가 된다(`fg` 0.393 대 1.0 px 0.543, `d = 8.24 * H`). |
| `[질량·에너지 등급]` | 선 수치는 등급과 무관하다고 가정한다. 근거: CPU 렌더에서 Slash 타격 프레임(F18)의 `lens.motion_blur` 0 / 미지정 / 1.0이 `fg` 0.3885, `w_line` 4.89 px로 같다(CPU는 이 키로 선이 흐려지지 않는다). GPU 렌더의 상호작용은 미검증: 같은 작업을 `"renderer":"gpu"`로 0과 기본값 두 번 렌더해 `fg`와 `w_line`을 비교한다. 발광 VFX와 겹치면 `docs/ai/lookdev.md` 4항. |
| `[런타임 환경 체크]` | 쓰는 키가 모두 공개 `shot` 스키마에 있어 Free Core, 애드인 승격점 0개. |

## 2단 — 강약 배분표 (Precision Focus 20% vs Economy & Cheat 80%)
| 구분 | 지점 | 수치 기준과 수단 |
|---|---|---|
| 20% | 실루엣 선 | `fg` ≥ 0.28이고 `fg - fg_off` ≥ 0.15. 0.15는 키트 보정 휴리스틱이다(대표 0.163). 다른 자산에서는 2패스 육안으로 다시 확인한다. 폭은 `max(1.0, k * Hpx)`. 수묵은 `outline` 7키(`mode`, `width_px`, `light_taper`, `dry_brush`, `ink_noise`, `opacity`, `color`) 전체 객체, 셀은 `mode:"cel"` + 4키(`width_px`, `light_taper`, `color`, 필요하면 `opacity`). |
| 20% | 셀 명암 경계 | 위치는 `light_keys:[{"frame":F,"key_dir":[x,y,z]}]`(1단 방위). 단 사이 명도 차는 `cel_ramp.bands`로 정한다: 명/암 간격 < 0.18이면 3 → 2(108° 키 0.167 → 0.200, `fg` 0.648 → 0.643). `bands`는 양지 쪽 단 경계를 정한다(`src/material.rs:1038-1044`). |
| 20% | 폭 2 px 미만 부속(검 날, 손가락) | 원경에서 `width_px`를 1.0 px로 내린다(1단 `Hpx` < 100 행). |
| 20% | 깊이비 ≥ 2인 두 인물 | `distance_falloff` 기본 0.5를 유지하고 `target`은 앞 인물에 둔다. |
| 80% | 내부 농담(`ink_wash.bleed`, `ssao`, `sss_wrap`, 재질 `shader`) | 엔진 한계: `bleed` 0 대 0.8의 마스크 안 \|Δluma\| 평균 0.012라 농담 대비가 생기지 않는다. 필요하면 텍스처·`material_overrides`로 만든다(미실측). `fg` ≥ 0.28이면 재시도 턴을 쓰지 않는다. |
| 80% | 셀 면 얼룩(면 법선이 보이는 저폴리 메시) | `softness` 0.06 대 0.4는 \|Δluma\| 평균 0.001로 무효다. 띠가 면 테두리를 따라 계단지므로 메시 밀도·법선을 렌더 밖에서 고치고 재시도 턴을 쓰지 않는다. |
| 80% | `curvature_strength` | 0 대 1.2 측정 동일. 튜닝 0회. |

## 3단 — 자유도 분리 바닥선 (Locked vs Free DoF & Solver Reality)
| 축 | Locked / Free | 솔버 실제 동작 |
|---|---|---|
| 선 폭 | Locked: 샷마다 `Hpx`로 다시 계산 | 실효 폭 = `width_px × (focus/depth)^distance_falloff`(0.45..1.55) `× (1 + light_taper * -n·l)`(0.4..1.8) `× ink_noise` 흔들림이다. 안쪽 선은 `(x + dx*step).round()` 표본 하나라 축 방향 폭이 round(실효 폭) px이고, 소수부는 바깥 번짐 농도만 바꾼다. taper와 falloff는 인물 쪽(zc > 0) 화소에만 곱해지고 배경 쪽 번짐은 원래 `width_px`를 쓴다(`src/film.rs:1886-1906`, `:1964`). `focus`는 원근·정사영에서 카메라-타깃 거리(`src/shot/camera.rs:629`), 1인칭에서 1.0(`:908`). |
| 선 모드 | Locked: `outline` 전체 객체 | 프리셋은 빈 최상위 키만 채운다(`src/film/presets.rs:11-15`). 수묵에서 `{"width_px":2.0}`만 주면 `mode` `cel`, `dry_brush`·`ink_noise` 0이 된다(`fg` 0.587). `aerial_fog`·`ink_wash`도 같다. |
| 바깥 번짐 | Locked: 폭 ≥ 1.2 px부터 | 배경 쪽 농도 `0.45 * (width_px - 0.8)`, 최대 0.85(`src/film.rs:1965`). 셀 측면 키 1.5 → 4.0 px에서 `fg` 0.648 → 0.407. `ink_noise` 0인 셀에서 1.2~1.49 px는 안쪽 선 1 px에 번짐만 켜지는 구간이라 피한다. |
| 필압 | Free: `light_taper` | 몸통 좌/우 선 폭이 ±27%만 움직인다(정면 키 0 → 0.55: 7.36/4.53 → 6.60/4.67 px). 원인은 실루엣 n·l이 아니라 위 선 폭 행이다: 배경 쪽 번짐에는 taper가 안 걸리고 안쪽 폭은 정수로 반올림된다. 명암 경계 선은 없다. |
| 수묵 깊이 페이드 | Free(자동) | `ink`만 선 불투명도에 `clamp(1.2 * focus/depth, 0.45, 1)`을 곱한다. 깊이비 2.1이면 0.57(`src/film.rs:1987`). |
| 키 방향 | Free: `light_keys[].key_dir` | 월드 Y-up, 표면→광원 단위벡터(`src/render_types.rs:181`). 생략 시 카메라 기준 `(-0.5,0.75,0.45)`(`:167`). |
| 내부 명암 | Free: `bands`, `shadow_tint`, `paper_warmth` | 셀 `q = (floor(key_lit*nb) + smoothstep)/nb`(`src/material.rs:1038-1044`), 수묵 `0.55 * 계단 + 0.45 * 연속`(`:1069`). `bleed`는 저주파 `fbm(p*3.5)`(`:1061`). |

이탈 임계와 동반 증거: (1) 실효 폭 ≥ 1.2 px → 바깥 번짐, 증거는 `fg` 하락과 바깥 1~2 px 회색 띠. (2) `Hpx` < 100에서 k ≥ 0.028 → 부속이 선 색으로 참, 증거는 1.0 px 렌더 대비 `fg` −0.15.
k의 성격: 0.0074(수묵)·0.0056(셀)은 프리셋 기본 폭 2.0·1.5 px를 대표 `Hpx` 278로 나눈 유파 체감 굵기이고 `fg` 최적값이 아니다. 같은 컷에서 `fg`는 1.0~1.6 px가 높다(수묵 1.3 px 0.474 대 2.0 px 0.352, 셀 1.3 px 0.680 대 1.5 px 0.648). 판독이 급하면 k를 낮춘다.
센서 사각지대: `fg`는 actor 0의 안쪽 1 px 고리 대 바깥 5×5 창의 비주인공 화소 평균만 본다(`src/shot.rs:918`, `src/readability.rs:95-200`). 바깥 번짐 화소가 그 창에 섞이므로 폭을 올릴 때의 `fg` 하락 일부는 창 기하 효과다. 내부 띠 대비와 두 번째 인물 선은 재지 않는다(`distance_falloff` 0/1.0에서 `fg` 불변). 뒤 인물을 `actors[0]`으로 바꾼 렌더의 `fg`는 선 굵기와 반대로 움직이므로(falloff 0 → 1.0: 0.335 → 0.297) 판정에 쓰지 않는다. `curvature_strength`는 이웃 법선 평균 변화 0.12를 넘어야 작동한다(`src/film.rs:1925`).

## 4단 — 유파 대립 축 & 연동 보상 공식 (Rival Axes & Coupled Formulas)
[축 A: 동양 수묵화 감독 (ink_wash_drama · 여백과 갈필 농담)] 판독은 선, 내부는 종이. [축 B: 셀 애니메이션 촬영감독 (stylized_cel · 칼같은 2~3단 명암 분리)] 판독은 선과 터미네이터.

| 선택 지점 | 축 A | 축 B |
|---|---|---|
| 판독 담당 | 선(`fg - fg_off` 0.163. 여백비 0.91 + `dry_brush` 0.1에서 0.289) | 선(측면 키 0.648 − 0.171 = 0.477) + 2톤 띠 |
| 폭 비율 k | 0.0074 | 0.0056 |
| 선 끊김 `dry_brush` / `ink_noise` | 0.25 / 0.38 | 0 / 0 |
| 키 방위(카메라 대비) | 프리셋 키 | 90~110° |
| 띠 수 `cel_ramp.bands` | 해당 없음 | 간격 < 0.18이면 2 |
| `floor` | 꺼짐 | 프리셋 기본 켜짐(`src/film/presets.rs:271`). 정면 프리셋 키에서 켜면 `fg` 0.572 → 0.497 |

- [축 A] If `dry_brush` 0.25 → 0.35 / 0.45(갈필 강화) → `line_dark` 0.287 → 0.248 / 0.214, `fg` 0.352 → 0.292 / 0.254 경고(차 0.103 / 0.065) → Must `width_px` 0.0058 * `Hpx`(1.6 px) + `opacity` 1.0(0.35에서 `fg` 0.386, 차 0.197).
- [축 A] If 여백비 0.84 → 0.91(`exposure` 1.05 → 1.6, 내부 p50 0.749 → 0.808) → `fg_off` 0.189 → 0.114, `fg` 0.352 → 0.242 경고 → Must `dry_brush` 0.25 → 0.1(`fg` 0.403, 차 0.289) + 폭 유지(3.0 px로 넓히면 0.119).
- [축 B] If 극화 선 `width_px` 1.5 → 4.0(측면 키) → 바깥 번짐 0.85, `fg` 0.648 → 0.407 → Must `background` luma 0.888 → 0.980(`[252,250,244]`, `fg` 0.497, 차 0.231). 센서 창 효과 포함, 시각 보상은 미검증이다(헤일로 자체는 남는다).
- [축 B] If 키 방위 0 → 108°(암부 비율 0.089 → 0.45) → 명/암 간격 0.240 → 0.167 → Must `cel_ramp.bands` 3 → 2(간격 0.200, `fg` 0.643).

| 상황 | 규칙 | 키 | 키트 실측 |
|---|---|---|---|
| 프리셋 선 일부 수정 | 프리셋의 `mode`와 그 유파의 키 전체를 준다 | `outline` | 수묵 부분 객체 `fg` 0.587(셀 선으로 바뀜) |
| 거리 3.9배(`Hpx` 278 → 71)에 폭 2.0 고정 | `width_px` = max(1.0, k * `Hpx`) = 1.0 | `outline.width_px` | `fg` 0.393 → 0.543 |
| 깊이비 2.1에 `distance_falloff` 0 | 기본 0.5로 되돌리고 앞 인물을 `target`에 | `outline.distance_falloff` | 폭 2.0 뒤 인물 `w_line` 4.12 → 3.24 px(1.0도 3.24, 반올림), 앞 4.74 |
| 셀 4.0 px 번짐을 `opacity`로 줄이기 | 하지 않는다 | `outline.opacity` | 정면 키 0.7·0.5에서 `fg` 0.182·0.158 |
| 원경 안개 거리 확대 | 하지 않는다 | `aerial_fog` | 내부 명도 폭 0.022 → 0.027 |

## 5단 — 감독 피드백 → 센서 처방 → 진단 시트 (Critique → Sensor Fix → Sheet)
폭 창: `k_eff` = `dry_brush` ≥ 0.35이면 0.0058, 그 밖에는 유파 k. 4단 [축 B] 첫 식처럼 폭을 키우고 배경 luma ≥ 0.97로 보상한 컷은 아래의 폭 검사에서 제외한다.

1패스

| 불만 | 센서와 임계 | 처방 |
|---|---|---|
| "인물이 종이에 묻혀" | `shot` `result.visual_readability.min_figure_ground_contrast` < 0.28, 또는 `outline:false` 렌더 1회를 더해 `fg - fg_off` < 0.15 | `dry_brush` ≤ 0.25, `opacity` 1.0, 폭 `k_eff * Hpx`. 여백비를 올린 컷이면 `dry_brush` 0.1. |
| "멀리서 선이 떡져" | 렌더 후 `w_line / Hpx` > 0.027이고 round(`width_px`) > round(max(1.0, `k_eff * Hpx`))(떡짐 0.028·0.061, 정상 수묵 ≤ 0.023, 셀 ≤ 0.0255) | `width_px` = max(1.0, `k_eff * Hpx`). |
| "셀인데 명암이 안 갈려" | 오프라인 암부 비율 < 0.2(정면 키 0.089), 또는 명/암 간격 < 0.18(108° 키 bands 3: 0.167) | 비율이 낮으면 `key_dir` 수평 방위를 카메라에서 90~110°로, 간격이 낮으면 `cel_ramp.bands` 2. |
| "뒤 사람 선이 굵어" | `mask` 패스의 인물별 영역에서 뒤 `w_line` ÷ 앞 `w_line` > 0.8(폭 2.0, 깊이비 2.1: falloff 0 0.87, 0.5 0.68) | 앞 인물을 `target`으로, `distance_falloff` 0.5~1.0. |

무렌더 사전 점검(렌더 전 요청만 본다): round(`width_px`)가 round(max(1.0, `k_eff * Hpx`))와 다른 정수 px면 고친다. `width_px` < 1.0이면 1.0 px로 올린다. `outline`에 `mode`가 없으면 프리셋의 `mode`를 명시한다.

무렌더 게이트(`ok`, 프레임 밖 0):
```json
{"op":"shot","model":"hero_sword.glb","clip":"Idle","frame":0,"width":640,"height":360,"passes":[],"framing_qa":true,"camera":{"pos":[1.616,1.259,3.197],"target":[0,0.9,0],"fov_deg":35}}
```
대표(축 A 전신, `Hpx` 278 → 2.0 px, `fg` 0.352):
```json
{"op":"shot","model":"hero_sword.glb","clip":"Idle","frame":0,"output":"npr_ink.png","width":640,"height":360,"renderer":"cpu","passes":["rgb","mask"],"look_preset":"ink_wash_drama","background":[236,226,204],"floor":false,"camera":{"pos":[1.616,1.259,3.197],"target":[0,0.9,0],"fov_deg":35},"outline":{"mode":"ink","width_px":2.0,"light_taper":0.55,"dry_brush":0.25,"ink_noise":0.38,"opacity":1.0,"color":[14,14,18]}}
```
개선 전(프리셋 선, `fg` 0.168 warn):
```json patch=shot
{"output":"npr_ink_before.png","outline":{"mode":"ink","width_px":2.4,"light_taper":0.55,"dry_brush":0.45,"ink_noise":0.38,"opacity":0.92,"color":[14,14,18]}}
```
축 B 전신, 측면 키 2톤(`fg` 0.648):
```json patch=shot
{"output":"npr_cel.png","look_preset":"stylized_cel","light_keys":[{"frame":0,"key_dir":[-1.0,0.6,0.15]}],"outline":{"mode":"cel","width_px":1.5,"light_taper":0.3,"color":[12,14,22]}}
```
축 A 원경 `d = 14 m = 8.24 * H`, 1.0 px(`fg` 0.543):
```json patch=shot
{"output":"npr_ink_far.png","camera":{"pos":[6.286,2.297,12.431],"target":[0,0.9,0],"fov_deg":35},"outline":{"mode":"ink","width_px":1.0,"light_taper":0.55,"dry_brush":0.25,"ink_noise":0.38,"opacity":1.0,"color":[14,14,18]}}
```
2패스: 선을 끈 같은 컷(`fg_off` 0.189)을 대표 렌더 옆에 둔다.
```json patch=shot
{"output":"npr_ink_off.png","outline":false}
```
판독: (1) `fg - fg_off` ≥ 0.15면 선이 판독을 맡는다. 미만이면 바깥 1~2 px 띠가 회색인지(폭 ≥ 1.2 번짐), 선이 끊겼는지(`dry_brush`) 본다. (2) `npr_ink_mask.png`로 `Hpx`를 재고 사전 점검의 정수 px 규칙을 다시 본다(1.0 px 하한 컷과 배경 보상 컷은 제외). (3) 폭 2 px 미만 부속이 선 색으로 찼으면 폭을 내린다. (4) 수묵이면 off 렌더로 여백비를 재어 0.84~0.91 안인지 본다(대표 0.843).

> 검증: 2026-12-09 `shot` CPU 640×360, `hero_sword.glb` Idle F0. 수묵 대표 `fg` 0.3521 ok(`fg_off` 0.1891), 개선 전 0.1681 warn, 셀 측면 키 0.6480, 원경 1.0 px 0.5427, `framing_qa` ok. 보상 실측: `dry_brush` 0.35·1.6 px 0.3862, `exposure` 1.6·`dry_brush` 0.1 0.4031, 셀 측면 키 4.0 px·밝은 배경 0.4965, 108° 키 `bands` 2 0.6432.
