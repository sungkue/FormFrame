# 조명 깊이와 무드: 주인공 분리 20%, 암부 매몰 80%
> 인물 컷의 키·필·림 배분과 배경 암부 | op: `shot` | 선행 무렌더 게이트: 320×180 `renderer:"cpu"` `shot`의 `result.visual_readability` + `mask` AOV 집중비 | 경계: `docs/ai/lookdev.md`(look_preset), `docs/ai/gpu.md`(렌더러)의 기존 레시피는 반복하지 않고 가리키기만 한다.

H = 1.70 m(`hero_sword.glb`). fg = `result.visual_readability.figure_ground_contrast` = actor 0 경계마다 안 3×3·밖 5×5 선형 luma 비 r로 `0.72·clamp((r−1)/5)+0.28·clamp(RGB 거리/√3/0.45)`를 낸 평균(`src/readability.rs:194-201`). 경고 < 0.28은 무채색 경계에서 luma 비 약 2.0(배경 밝기에 따라 1.9~2.1)이다. 아래 C·p90/p10·배경 luma는 응답 필드가 아니라 `rgb` PNG와 `_mask.png`(≠ 0 = 주인공, 몸 전체)로 외부 계산한다: luma = sRGB 디코드 후 0.2126R+0.7152G+0.0722B, 집중비 C = (주인공 luma 합 ÷ 전체 합) ÷ (주인공 픽셀 ÷ 전체 픽셀), p90/p10 = (주인공 luma 90분위 + 0.005) ÷ (10분위 + 0.005). key = 방향광 `key_intensity` + 표적에서의 스포트 조도 `intensity·(1−(d²/range²)²)²/d²`(`src/render_types/lighting.rs:117-133`), fill = `fill_intensity`.

## 1단 — 의도 스위치 (3D Creative Coordinates)
| 좌표 | 바뀌는 수치와 이유 |
|---|---|
| `[매체·연출 톤]` 다크 판타지(축 B) | 배경이 더 어두우므로 대비를 주인공 쪽에서 만든다. key ÷ fill = 8:1을 p90/p10 ≈ 8로 맞추고, NPR `rim_light` 1.6을 쓰면 fill을 절반으로 줄인다(4단). 배경 luma < 0.02 픽셀 ≥ 85%, C ≥ 8. (키트 실측 640×360: key 2.04, fill 0.12, rim 1.6에서 p90/p10 7.98, fg 0.721) |
| `[매체·연출 톤]` 자연광 실사(축 A) | 하늘이 더 밝으므로 역광 실루엣으로 가른다. fill 0, `ambient` ≤ 0.08. (키트 실측: ambient 0.05/0.08/0.12 → fg 0.425/0.350/0.284) |
| `[카메라 거리·스케일]` | 이 CPU 어두운 배경 근접 컷에서는 주인공이 작을수록 fg가 내려갔다(320×180 0.522 → 1280×720 0.664). GPU 원경 컷에서는 반대로 320×180 0.348 → 1280×720 0.326이었다(`world-terrain-atmosphere.md`). 그래서 게이트는 fg ≥ 0.31(0.28 + 0.03 여유)로 통과시키고 최종 해상도도 한 번 잰다. 주인공이 화면 높이 20% 미만이면 `world-terrain-atmosphere.md`. |
| `[질량·에너지 등급]` 키 광량 | d = 1.94 * H [3.3 m]에서 스포트 intensity 20이면 조도 1.74다. 4배로 올리면 bloom이 얼굴을 덮는다(fg 0.690→0.605). |
| `[런타임 환경 체크]` Free Core | 키가 모두 코어 `shot`에 있어 승격점 0개. GPU는 bloom이 켜지면 노출을 bloom 단계로 넘기고 본 화면에는 곱하지 않는다(`src/gpu/pipeline.rs:3496-3514`, `:3624-3625`, `src/gpu/shaders.rs:2859`). 그래서 노출 보정과 가독성 게이트는 `renderer:"cpu"`로 한다(키트: GPU bloom 켬 `exposure` 1.0/0.6 주인공 luma 0.524/0.523, CPU 0.555/0.402). |

## 2단 — 강약 배분표 (Precision Focus 20% vs Economy & Cheat 80%)
| 구분 | 대상 | 수치 기준과 수단 |
|---|---|---|
| 20% | 얼굴·어깨 윤곽 | fg ≥ 0.31(목표 ≥ 0.5). 배경이 더 어두우면 `rim_light` strength 1.0~2.0, power 2.6, backlit 0.65. |
| 20% | 몸 명암(몸 전체 마스크 기준) | 림 없이 p90/p10 4.5~7.7 = fill을 key의 1/4~1/8로 한다(key 2.04에서 `fill_intensity` 0.5~0.25). 2:1(fill 1.0)은 2.8, 50:1(fill 0.04)은 27.6. |
| 20% | 빛 웅덩이 | C ≥ 8. 방향광 `key_intensity` 0.3 + 스포트(`outer_deg` 20, `inner_deg` 10, `cast_shadows`). 웅덩이 반경 ≈ 스포트-바닥 축 거리 × tan(`outer_deg`)(대표 체인 5.2 m × tan 20° = 1.9 m [1.1 * H], 기하 계산). |
| 80% | 배경·바닥 | `background` [6,7,9], `floor_color` 0.05. 게이트에서 마스크 밖 luma < 0.02 픽셀 ≥ 85%면 수정 0회. 이 영역에는 재시도 턴을 쓰지 않는다. |
| 80% | `ssgi`·`ssr` | 붉은 바닥 CPU 장면에서 `ssgi` 0.45/0.75/2.0이 주인공 R 평균을 +1.6/+2.5/+5.8(/255) 올렸다. `ssr`은 거칠기 ≥ 0.55를 건너뛰어(`src/shot/screen_fx.rs:187-190`) +0.3/255. 켜고 끄기 외에 재시도 턴을 쓰지 않는다. |

## 3단 — 자유도 분리 바닥선 (Locked vs Free DoF & Solver Reality)
| 축 | Locked | Free | 솔버 실제 동작 |
|---|---|---|---|
| 키 방향 | `light_keys[].key_dir`(월드 좌표) | 높이·좌우 | 프리셋 리그만 카메라 기준이다(`src/render_types.rs:165-178`). |
| 키·필·림 비 | 셋 다 명시 | 색 | PBR 기본 리그는 key 1.6, fill 0, rim 0이고 `lighting:"dramatic"`은 ambient만 0.45배(`src/render_types.rs:148-158`). |
| 그림자 | key만 | fill·rim 위치 | visibility는 key(i == 0)에만 곱한다(`src/render_types.rs:233-245`). 그래서 방향광 `rim_intensity`는 바닥도 밝힌다. |
| 윤곽광 | 주인공에만 | strength 1.0~2.0 | NPR 림 = fresnel^power·((1−backlit)+backlit·(0.5−0.5·N·L))·strength·(0.35+0.65·visibility)(`src/material.rs:997-1002`). backlit 항이 key의 그림자 쪽(N·L < 0)에서 가장 커서 림은 그림자 쪽 fill로도 작용한다. |
| 태양 연동 | `light_keys`를 쓰면 key에 태양값 직접 입력 | 고도·방위 | 태양 방향·색은 `light_keys`가 비었을 때만 key에 들어가고 그때 광량은 2.4다(`src/shot.rs:4346-4362`). `key_dir` = (sin az·cos el, sin el, cos az·cos el), `key_color` = `sun_transmittance(el)`(`src/film/atmosphere.rs:45-77`). 이 카드의 1.6은 역광 실루엣용 선택값(자동보다 33% 낮음)이다. |

| 물리 이탈 | 임계 | 반드시 동반할 증거 |
|---|---|---|
| 광원 없는 NPR 림 | strength > 1.0 | 화면 안이나 배경에 역광의 원인(달, 창, 발광체)을 둔다. 림 1.6은 p90/p10을 7.73→4.83으로 줄이므로 fill을 0.25→0.12로 낮춘다. |
| 진공 fill(행성 반사광) | `fill_intensity` ≈ key/10 | `fill_dir` y < 0(행성 쪽), `fill_color`는 행성 색(키트 [0.45,0.6,1.0]). key 2.4, fill 0.24에서 p90/p10은 림 없이 23.0, 아래 진공 patch(림 1.2)로 13.2(≤ 25). |

- 사각지대 1: fg는 경계 평균이라 진공 fill 0에서 몸 절반이 사라져도 0.477로 통과했다(p90/p10 121.5). 보조 게이트 p90/p10 ≤ 25.
- 사각지대 2: fg는 빛의 분포를 안 잰다. 밝은 스튜디오(배경 [150,150,155]: fg 0.172 warn, C 1.5)와 로우키(C 10.7)는 C로 가른다.
- 엔진 한계: 자동 패치는 없고 `hints`만 있다. "rim_light (strength 1.0..2.0)" hint는 주인공·배경이 모두 luma 0.22 미만일 때만 나온다(`src/readability.rs:350-355`). 역광 PBR 키는 이 키트에서 가장자리 윤곽을 만들지 않아 축 A 주인공은 고른 회색 덩어리다(p90/p10 1.65).

## 4단 — 유파 대립 축 & 연동 보상 공식 (Rival Axes & Coupled Formulas)
[축 A: 자연주의 촬영감독 DP (물리 대기·GI·부드러운 공기 원근)] 대 [축 B: 극적 로우키 무드 디렉터 (8:1 고대비·강제 림라이트·암부 과감 매몰)]

| 결정 | 축 A | 축 B |
|---|---|---|
| 분리 방향 | 주인공이 하늘보다 어둡다(C ≤ 0.3) | 주인공이 배경보다 밝다(C ≥ 8) |
| 키 | `atmosphere` 태양 역광을 `light_keys`에 복사 | 스포트 + 방향광 0.3 |
| 필 | 0, ambient 0.05~0.08, 디테일은 아래쪽 바운스 fill | 림 없이 key/8, 림 1.6이면 key/17(`fill_intensity` 0.12) |
| 림 | 쓰지 않는다 | NPR `rim_light` 1.6 |
| GI | `ssgi` 0.45(붉은 바닥 +1.6/255) | 끈다 |

| 공식 | 키트 실측 |
|---|---|
| [축 B] If NPR `rim_light` 1.6 추가 → 그림자 쪽 luma가 올라 명암이 8:1에서 4:1 수준으로 손실 → Must `fill_intensity` 0.25→0.12 + `background` [6,7,9] 유지 | p90/p10 7.73 → 4.83, fill 0.12면 7.98(fg 0.721) |
| [축 B] If fill을 key/8에서 key/50로 → 그림자 쪽 윤곽이 배경에 묻힘(fg 0.557→0.442) → Must `rim_light` 1.6 + `background` [6,7,9] 유지 | rim을 더하면 fg 0.690, p90/p10 27.6→17.5 |
| [축 B] If 몸과 배경이 모두 어두움(key 0.5, 배경 [20,20,24]) → fg 경고 → Must `rim_light` 1.6 + `background`를 [6,7,9]로 | 320×180 0.249 warn → rim 1.6 0.522 → rim+bg 0.556(bg만 바꾸면 0.278 warn, fill 0.06 고정) |
| [축 B] If 윤곽광을 방향광 `rim_intensity` 2.4로 → 마스크 밖 luma 0.062→0.105, C 3.2→2.2 → Must `rim_intensity` 0 + NPR `rim_light` 1.6 | NPR만: 마스크 밖 0.062, fg 0.384→0.538 |
| [축 A] If `atmosphere`에 fill용 `light_keys` 추가 → key가 흰 카메라 프리셋으로 돌아가 그림자가 뒤집힘 → Must `key_dir`·`key_color`에 태양값 + fill을 전면 0.05 이하로, 또는 아래쪽 바운스 fill 0.25로 + ambient ≤ 0.08 | fill 0 0.346 → 끊김 0.098 warn. 복사 뒤 전면 fill 0.6/0.1/0.05 → 0.270 warn/0.310/0.325, 바운스 0.25 → 0.325 |
| [축 A] If 그림자 디테일을 위해 ambient 0.05→0.12 → 실루엣이 하늘에 녹음 → Must ambient 0.05 + 아래쪽 바운스 fill(`fill_dir` [0.3,−0.9,0.3], `fill_color` [0.35,0.3,0.25], 0.25) | ambient 0.12: 주인공 luma 0.045→0.098, fg 0.425→0.284. 바운스: luma 0.058, fg 0.396 |

| 상황 | 규칙 | 키 | 키트 실측 |
|---|---|---|---|
| 진공 | 행성광 fill ≈ key/10, `fill_dir` y < 0 | `background:"vacuum"` | p90/p10 121.5 → 23.0(림 없이), 림 1.2 patch 13.2 |

## 5단 — 감독 피드백 → 센서 처방 → 진단 시트 (Critique → Sensor Fix → Sheet)
1패스

| 불만 | 센서(호출·필드·임계) | 처방 |
|---|---|---|
| "인물이 묻혀" | 320×180 CPU `shot` `result.visual_readability.min_figure_ground_contrast` < 0.31 | 배경이 더 어두우면 `rim_light` 1.6, 더 밝으면 림을 빼고 ambient ≤ 0.08 |
| "다 밝아서 싸 보여" | `mask` AOV C < 3 | 배경 [6,7,9], `floor_color` 0.05, 스포트 `outer_deg` 20 |
| "몸이 납작해"(축 B 또는 C ≥ 3인 컷만) | p90/p10 < 4 | 림 없으면 fill = key/4~key/8, 림 1.6이면 fill 0.12. 축 A 실루엣 컷(C ≤ 0.3)은 fg만 본다 |
| "반쪽이 사라졌어" | p90/p10 > 25 | 행성광 fill = key/10 |

게이트:
```json
{"op":"shot","model":"hero_sword.glb","clip":"Idle","frame":0,"output":"ld_gate.png","width":320,"height":180,"quality":"high","renderer":"cpu","passes":["rgb","mask"],"camera":{"pos":[1.6,1.5,3.0],"target":[0,1.0,0],"fov_deg":35},"tonemap_mode":"agx","background":[6,7,9],"floor_color":[0.05,0.05,0.055],"light_keys":[{"frame":0,"key_dir":[-0.6,0.7,0.4],"key_intensity":0.3,"fill_dir":[0.9,0.2,0.4],"fill_intensity":0.12,"rim_intensity":0,"ambient":[0.01,0.01,0.012]}],"spot_lights":[{"id":"key","pos":[-1.8,3.0,2.0],"target":[0,1.1,0],"intensity":20,"range":8,"inner_deg":10,"outer_deg":20,"cast_shadows":true}],"rim_light":{"strength":1.6,"power":2.6,"backlit":0.65}}
```
최종(해상도와 AOV만):
```json patch=shot
{"output":"ld_final.png","width":1280,"height":720,"passes":["rgb","mask","depth"]}
```
개선 전(fg 경고):
```json patch=shot
{"output":"ld_before.png","background":[20,20,24],"light_keys":[{"frame":0,"key_dir":[-0.6,0.7,0.4],"key_intensity":0.5,"fill_dir":[0.9,0.2,0.4],"fill_intensity":0.06,"rim_intensity":0,"ambient":[0.01,0.01,0.012]}],"spot_lights":[],"rim_light":false}
```
진공:
```json patch=shot
{"output":"ld_vacuum.png","background":"vacuum","floor":false,"spot_lights":[],"light_keys":[{"frame":0,"key_dir":[-0.8,0.3,0.5],"key_intensity":2.4,"fill_dir":[0.3,-0.9,0.3],"fill_color":[0.45,0.6,1.0],"fill_intensity":0.24,"rim_intensity":0,"ambient":[0,0,0]}],"rim_light":{"strength":1.2,"power":3,"backlit":1.0}}
```
축 A:
```json
{"op":"shot","model":"hero_sword.glb","clip":"Idle","frame":0,"output":"ld_nat.png","width":640,"height":360,"quality":"high","renderer":"cpu","passes":["rgb","mask"],"camera":{"pos":[1.6,1.5,3.0],"target":[0,1.0,0],"fov_deg":35},"tonemap_mode":"agx","ssgi":0.45,"atmosphere":{"sun_elevation_deg":12,"sun_azimuth_deg":-150},"light_keys":[{"frame":0,"key_dir":[-0.489,0.208,-0.847],"key_color":[0.708,0.493,0.235],"key_intensity":1.6,"fill_intensity":0,"rim_intensity":0,"ambient":[0.08,0.088,0.104]}]}
```
태양 연동 끊김(실수 시연):
```json patch=shot
{"output":"ld_nat_desync.png","light_keys":[{"frame":0,"fill_intensity":0.6}]}
```

2패스: `ld_final.png`·`_mask.png`·`_depth.png`를 한 번 연다. (1) 얼굴·어깨에 밝은 윤곽선이 끊기지 않는가. 몸 둘레 전체가 고르게 밝으면 림 과다다(strength 3.0에서 몸통이 평평해졌다). (2) 웅덩이가 반경 1.9 m [1.1 * H] 안에서 끝나는가. 넓으면 `outer_deg`를 줄이고, 바닥 전체가 밝으면 방향광 key나 `rim_intensity`가 원인이다. (3) 마스크 밖 밝은 픽셀은 깊이로 가른다. 가까우면 키 웅덩이, 멀면 `background`나 안개다.

> 검증: 2026-12-09, `shot` CPU. 게이트 320×180 fg 0.665, C 10.4, 마스크 밖 luma < 0.02 91.7%, p90/p10 7.84. 최종 1280×720 fg 0.771, p90/p10 8.11. 개선 전 0.249 warn. 진공 fg 0.697, p90/p10 13.2. 축 A fg 0.346, C 0.2. 태양 연동 끊김 0.098 warn.
