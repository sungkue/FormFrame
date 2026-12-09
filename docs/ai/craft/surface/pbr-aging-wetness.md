# PBR 노화·젖음·금속 반짝임
> 절차적 재질의 젖음, 모서리 마모, 금속 하이라이트, 감싸는 산란 | op: `shot`, `bake-maps`, `mesh-polish` | 선행 무렌더 게이트: 없음(재질 센서는 렌더 픽셀뿐) → CPU `shot` 1장 + 픽셀 비 | 경계: `docs/ai/lookdev.md` 3항의 `material_overrides` 목록, `craft/modeling/retopo-and-uv-bake.md`의 베이크 체인은 가리키기만 한다.

H = 물체 높이(`inspect` `height`, 키트 `prop_raw.glb` 0.59 m). 명도 비 = 같은 카메라·조명의 건조 기준(`shader:"concrete"`, 같은 색) 대비 픽셀별 선형 휘도 비(alpha > 0.5). 수평면 = `normal` 패스의 월드 위쪽 성분 n_y > 0.95(경사 18° 이하) 픽셀, n_y = n · (0, √(1 − s²), s), s = 시선의 하향 성분(키트 0.492). 핵 비율 = 수평면에서 명도 비 < 0.8 × 수평면 p90인 픽셀 비율(웅덩이와 막의 경계가 있는가). 외곽 띠 = alpha 바깥 2 px 고리에서 sRGB 휘도 > 0.7인 비율. 렌더 명도 비는 정반사와 AgX 톤맵이 섞인 값이다(`shot.passes`에 알베도 패스가 없다).

## 1단 — 의도 스위치 (3D Creative Coordinates)
| 좌표 | 이 카드에서 바뀌는 수치 |
|---|---|
| `[매체·연출 톤]` 실사 | 수평 메시만 `wet_concrete` `wetness` 1.0 + `color` × 0.70. 알베도 계수(핵 0.54, 막 0.74)는 다공성 30~46% 하향에 맞지만 렌더 수평면 비가 0.834라 색 배율로 0.55~0.70에 넣는다 |
| `[매체·연출 톤]` 스타일 | 젖을 메시 전체를 `color` × 0.50 + `roughness` 0.06로 균일하게. 메시 경계가 곧 젖음 경계다(4단 축 B) |
| `[카메라 거리·스케일]` 근접 | 웅덩이 경계가 보여야 한다: 핵 비율 0.10~0.60. 웅덩이 주기 ≈ 2 / `bump_scale` m이므로 `bump_scale` = 4 / H(m) |
| `[카메라 거리·스케일]` 원경(거리 4배) | 명도 비가 거리와 무관하다(0.745 대 0.744). 경계가 안 보이므로 `bump_scale`에 턴을 쓰지 않는다 |
| `[질량·에너지 등급]` 막 대 웅덩이 | 문턱 `0.61 − 0.35 × wetness`. `wetness` 0.3이면 막만(경사면 젖음 5.6%), 1.0이면 핵이 생긴다 |
| `[런타임 환경 체크]` Free Core | 키가 모두 Core `shot.material_overrides[]`·`bake-maps`·`mesh-polish`에 있다. 절차적 무늬는 렌더에만 있고 GLB로 나가지 않는다 |

## 2단 — 강약 배분표 (Precision Focus 20% vs Economy & Cheat 80%)
| 구분 | 지점 | 수치 기준과 수단 |
|---|---|---|
| 20% | 수평면 젖음 | 수평면 명도 비 p50 0.55~0.70, 핵 비율 0.10~0.60, 경사면(n_y 0.3~0.95) 젖음 비율(비 < 0.85) ≤ 0.10. 물체 전체 p50은 마른 면에 희석되어 쓰지 않는다. 젖은 메시의 옆면도 젖는다(받침 옆면, 수직면 젖음 0.18) |
| 20% | 웅덩이 반사 | 같은 역광에서 건조 기준 대비 수평면 명도 비 p90 ≥ 1.3. p50은 건조와 같아도 된다 |
| 20% | 모서리 마모 | 하이폴에 `mesh-polish` `bevel_radius` 0.0136 * H(키트 0.008 m)를 넣고 `bake-maps.edge_wear`. 마모 전후 명도 비 > 1.1인 픽셀 ≤ 0.25 |
| 20% | 금속 외곽 | `glint_cap` 3.2로 p99.5를 낮춘다. 외곽 띠는 `roughness` 0.6에서만 0.02 아래로 내려간다 |
| 80% | 넓은 면 거칠기 | `roughness` 스칼라 1개. `metrics.visual_readability.highlight_clipping_pct` ≤ 5%면 수정 0회, 이 영역에는 재시도 턴을 쓰지 않는다 |
| 80% | 칩·곰팡이·얼룩 | `wear` 0.30~0.55(`seed` 키 없음). 무늬 주기 ≤ 0.5 * H면 수정 0회, 재시도 턴을 쓰지 않는다 |

## 3단 — 자유도 분리 바닥선 (Locked vs Free DoF & Solver Reality)
근거 `src/material/procedural.rs`(P), `src/material.rs`(M), `src/bake.rs`(B).

| 축 | Locked | Free | 근거 |
|---|---|---|---|
| `wetness` | `wet_concrete`만 읽음(기본 0.55) | 다른 셰이더는 무시 | P:768 |
| 젖음 명도 | 웅덩이 핵 × 0.54, 핵 밖 젖은 막(테두리 포함) × 0.74, 핵 거칠기 0.045(배수로·바퀴 자국 제외) | 문턱 | P:960-980 |
| 웅덩이 위치 | 월드 좌표 fbm 잡음(`fbm5`)이 문턱을 넘는 곳. 오목함·법선을 보지 않아 경사·벽에도 핵이 생긴다 | 메시별 `wetness` | P:952-962 |
| 무늬 크기 | 월드 좌표 × `bump_scale`가 웅덩이·모래·균열 전부에 걸린다 | `bump_scale` | P:754-756, P:954 |
| 월드 절대 좌표 편향(엔진 고정) | `painted_metal` 칩은 y < 0.22 m·\|y − 1.0\| < 0.30 m에 몰린다. `wet_concrete`는 \|x\| < 0.85 m에 바퀴 자국, 0.86~1.24 m에 배수로 → 명도 비는 \|x\| < 0.85 m 물체에만 옮겨진다 | `wear` | P:1250-1252, P:963-971 |
| 규칙 순서 | 위에서 아래로 누적 | 순서 | P:342-350 |
| `glint_cap` | 직접 정반사 × `1/(1 + hs/cap)` × 0.30~1.0, 간접 × 0.45~1.0. 0이 되지 않는다. `hero_metal`만 기본 3.2. NPR 키(`sss_wrap`·`rim_light`·`cel_ramp`)가 있으면 꺼진다 | cap | M:816-818, M:965-975, P:454 |
| `edge_wear` | 볼록 = (곡률 − 0.52)/0.48, 마모 = 볼록 × `strength`. `strength`는 분포가 아니라 크기만 바꾼다. 색을 `highlight_tint` 쪽으로 마모 × 0.55 섞고 거칠기에 `roughness_delta` × 마모. UV 필요. 베벨 하이폴의 `mesh-polish` `passed` false(조각 면 6.5%)는 베이크 원본이라 판정에 쓰지 않는다 | 5개 필드 | B:555-571 |

물리 이탈 임계: n_y < 0.95 면의 웅덩이는 이탈이다(물은 흘러내린다) → 경사 메시는 `wetness` 0.3(막만). 웅덩이 핵에는 역광 하이라이트(수평면 p90 ≥ 1.3)가 반드시 함께 있어야 한다.
사각지대: 젖음·마모에는 알베도 센서가 없어 픽셀 비로 잰다. 웅덩이가 오목한 곳에 모이는 동작은 엔진에 없다(엔진 한계) → 웅덩이를 둘 곳은 메시를 나눠 `match`로 고른다. 평평한 면의 저폴리는 곡률 베이크가 면마다 일정해 `edge_wear`가 면 전체를 밝힌다 → 하이폴 베벨이 필요하다(4단). 가독성 클리핑 경고(5%)는 외곽 띠를 못 잡는다. 베이크 GLB에 `shader`를 덮으면 그 메시의 텍스처가 사라진다 → 한 메시에 마모와 젖음을 함께 쓸 수 없다. 픽셀은 `"renderer":"cpu"`로 고정한다.

## 4단 — 유파 대립 축 & 연동 보상 공식 (Rival Axes & Coupled Formulas)
[축 A: 실사 그루밍·물리 룩뎁 아티스트] vs [축 B: 스타일라이즈드 아트 디렉터 (굵은 clump 덩어리감·고대비 재질 압축)]

| 판단 지점 | 축 A | 축 B |
|---|---|---|
| 젖음 경계 | 웅덩이 무늬의 불규칙 경계(핵 비율 0.217, p90/p10 1.47) | 메시 경계 1개, 면 안은 균일(0.136, 1.25) |
| 경사 지붕 | 막만(`wetness` 0.3, 경사면 p50 0.965) | 받침과 같은 젖음(경사면 p50 0.652) |
| 역광 하이라이트 | 핵에만(수평면 p50 1.000, p90 1.551) | 면 전체를 어둡게 하고 반사를 세운다(p50 0.884, p90 1.811) |
| 마모 | 베벨 + `edge_wear` 베이크 | 넓은 면 `wear` 0.55 |

- [축 A] If `wetness` 1.0만 쓴다 → 수평면 비 0.834로 렌더에서 젖어 보이지 않는다 → Must 젖을 메시 `color` × 0.70 + `wetness` 1.0. 손실: 핵이 0.378배까지 어두워진다. `preset:"concrete_wet"`은 색이 이미 0.43배라 겹친다(평균 휘도 0.514배) → `shader:"wet_concrete"`로 시작한다.
- [축 A] If 경사 메시까지 `wetness` 1.0 → 원뿔 지붕에 웅덩이(경사면 젖음 0.684) → Must 경사 메시 `wetness` 0.3 + 수평 메시 1.0 + `"*"` 건조 규칙을 먼저. 순서를 뒤집으면 젖음 0%.
- [축 A] If H < 1 m → 웅덩이 주기 2 m가 물체보다 커서 경계가 없다 → Must `bump_scale` = 4 / H. 손실: 모래·균열도 함께 잘아진다(웅덩이만 바꿀 키 없음).
- [축 B] If 젖음을 메시 단위 균일 명도로 압축 → 웅덩이 경계와 핵 하이라이트가 사라진다 → Must 젖을 메시 `color` × 0.50 + `roughness` 0.06(반사로 젖음을 읽힌다). 나무·천도 이 방식이다(`wetness` 무시).
- [예외: 금속] If 비다공성 표면을 적신다 → 알베도를 내리면 칠한 것처럼 보인다 → Must `color` 유지 + `roughness`만 −0.16.
- [공통] If 금속에 NPR 키 → `glint_cap`이 꺼진다 → Must 금속 메시는 별도 `match`로 NPR 키 없이 + `glint_cap` 3.2 명시.
- [공통] If 각진 저폴리에 `edge_wear` → 볼록 텍셀이 면 전체라 면이 밝아진다 → Must 하이폴 `mesh-polish` `bevel_radius` 0.0136~0.034 * H + `segments` 3. `strength`를 내리는 것은 분포를 바꾸지 않아 처방이 아니다.

| 상황 | 규칙 | 키 | 키트 실측 |
|---|---|---|---|
| `bump_scale` 1 대 6.8(전체 `wetness` 1.0) | 작은 물체는 4 / H | `bump_scale` | p50 0.81·비 < 0.70 2.5% 대 0.745·35.9% |
| 색 배율 | 수평면 0.70 이하가 되는 첫 값 | `color` | × 0.80·0.75·0.70 = 0.730·0.702·0.674 |
| 마모 베벨 | 볼록이 모서리 띠로 모인다 | `bevel_radius` | 없음 0.444, 0.008 m 0.191, 0.02 m 0.228 |
| 금속 하이라이트 | cap은 p99.5만 줄인다 | `glint_cap` 3.2 | p99.5 0.886 → 0.791, `sss_wrap` 동반 0.887 |
| 금속 외곽 흰 띠 | 지우려면 광택을 포기한다 | `roughness` 0.6 | cap 0·3.2 = 0.095·0.091, `roughness` 0.6 = 0.002 |
| 젖은 금속 | 색 유지 | `roughness` 0.28 → 0.12 | p50 0.998, p5 0.699 |
| 피부·잎 암부 | 어두운 30% 픽셀을 올린다 | `sss_wrap` 0.32 | 평균 0.4454 → 0.5354 |

## 5단 — 감독 피드백 → 센서 처방 → 진단 시트 (Critique → Sensor Fix → Sheet)
1패스

| 감독 불만 | 센서(호출·필드·임계) | 수치 처방 |
|---|---|---|
| "젖어 보이지 않아" | `shot` `rgb`·`normal` 패스로 계산한 수평면 명도 비 p50 > 0.70 | `color` × 0.70 |
| "웅덩이가 아니라 칠한 것 같아" | 핵 비율 < 0.10 | `wet_concrete` `wetness` 1.0, `bump_scale` = 4 / H |
| "물이 반짝이지 않아" | 역광 렌더 대 역광 건조 기준의 수평면 p90 < 1.3 | 핵이 있는지 먼저 본다. 축 B면 `roughness` 0.06 |
| "지붕·벽까지 젖었어" | 경사면 젖음 비율 > 0.10, 또는 젖지 않을 메시의 명도 비 p50 < 0.95 | 경사 메시 `wetness` 0.3, `"*"` 먼저 |
| "금속이 칠한 것 같아" | 금속 명도 비 p50 < 0.95 | 색 복원, `roughness`만 −0.16 |
| "금속 가장자리가 하얗게 떠" | 외곽 띠 > 0.02 | 광택을 지키면 수용, 아니면 `roughness` 0.6 |
| "닳은 게 모서리가 아니라 면 전체야" | `strength` 0 베이크 렌더 대비 명도 비 > 1.1 픽셀 > 0.25 | 하이폴 `bevel_radius` 0.0136 * H |

대표 체인(받침 웅덩이, 지붕 막):
```json
{"op":"shot","model":"prop_raw.glb","frame":0,"output":"wet_split.png","width":480,"height":480,"renderer":"cpu","look_preset":"cinematic_agx","passes":["rgb","alpha","normal"],"camera":{"pos":[0.75,0.85,0.75],"target":[0,0.25,0],"fov_deg":40},"material_overrides":[{"match":"*","shader":"concrete","color":[0.42,0.42,0.41],"roughness":0.84,"wear":0.35,"bump_scale":6.8},{"match":"base","shader":"wet_concrete","color":[0.294,0.294,0.287],"wetness":1.0},{"match":"cap","shader":"wet_concrete","wetness":0.3}]}
```
건조 기준(분모):
```json patch=shot
{"output":"dry_ref.png","material_overrides":[{"match":"*","shader":"concrete","color":[0.42,0.42,0.41],"roughness":0.84,"wear":0.35,"bump_scale":6.8}]}
```
역광(키 방향 = 카메라 방향의 수평 성분 반전), 젖음과 건조 기준:
```json patch=shot
{"output":"wet_backlit.png","light_keys":[{"frame":0,"key_dir":[-0.6,0.5,-0.6],"key_intensity":8}]}
```
```json patch=shot
{"output":"dry_backlit.png","light_keys":[{"frame":0,"key_dir":[-0.6,0.5,-0.6],"key_intensity":8}],"material_overrides":[{"match":"*","shader":"concrete","color":[0.42,0.42,0.41],"roughness":0.84,"wear":0.35,"bump_scale":6.8}]}
```
축 B 균일 압축(정면, 역광):
```json patch=shot
{"output":"wet_b.png","material_overrides":[{"match":"*","shader":"concrete","color":[0.42,0.42,0.41],"roughness":0.84,"wear":0.35,"bump_scale":6.8},{"match":"base","shader":"concrete","color":[0.21,0.21,0.205],"roughness":0.06},{"match":"cap","shader":"concrete","color":[0.21,0.21,0.205],"roughness":0.06}]}
```
```json patch=shot
{"output":"wet_b_backlit.png","light_keys":[{"frame":0,"key_dir":[-0.6,0.5,-0.6],"key_intensity":8}],"material_overrides":[{"match":"*","shader":"concrete","color":[0.42,0.42,0.41],"roughness":0.84,"wear":0.35,"bump_scale":6.8},{"match":"base","shader":"concrete","color":[0.21,0.21,0.205],"roughness":0.06},{"match":"cap","shader":"concrete","color":[0.21,0.21,0.205],"roughness":0.06}]}
```
젖은 금속:
```json patch=shot
{"output":"steel_wet.png","material_overrides":[{"match":"*","preset":"brushed_steel","roughness":0.12}]}
```
금속 하이라이트(`glint_cap` 0이면 p99.5 0.886):
```json patch=shot
{"output":"glint.png","light_keys":[{"frame":0,"key_dir":[-0.6,-0.5,-0.6],"key_intensity":8}],"material_overrides":[{"match":"*","preset":"hero_metal","roughness":0.12,"metallic":1.0,"glint_cap":3.2}]}
```
모서리 마모(하이폴 베벨 → UV 전개 → 베이크 → 렌더, 기준은 `strength` 0):
```json
{"op":"mesh-polish","model":"prop_raw.glb","bevel_radius":0.008,"mode":"edge_bevel","segments":3,"output":"ew_high.glb"}
```
```json
{"op":"retopo","model":"prop_raw.glb","unwrap_uv":true,"output":"ew_low.glb"}
```
```json
{"op":"bake-maps","high":"ew_high.glb","low":"ew_low.glb","output":"ew_baked.glb","maps":["base_color","curvature","cavity"],"size":1024,"edge_wear":{"strength":0.65,"roughness_delta":-0.18,"highlight_tint":[0.92,0.94,0.98]},"export_pngs":true}
```
```json
{"op":"shot","model":"ew_baked.glb","frame":0,"output":"ew.png","width":480,"height":480,"renderer":"cpu","look_preset":"cinematic_agx","passes":["rgb","alpha"],"camera":{"pos":[0.75,0.85,0.75],"target":[0,0.25,0],"fov_deg":40}}
```
```json patch=bake-maps
{"output":"ew_s0.glb","edge_wear":{"strength":0,"roughness_delta":-0.18,"highlight_tint":[0.92,0.94,0.98]}}
```
```json patch=shot
{"model":"ew_s0.glb","output":"ew_s0.png"}
```
감싸는 산란(피부):
```json
{"op":"shot","model":"hero.glb","frame":0,"output":"skin_sss.png","width":480,"height":480,"renderer":"cpu","look_preset":"cinematic_agx","passes":["rgb","alpha"],"camera":{"pos":[0.9,1.55,1.9],"target":[0,1.35,0],"fov_deg":32},"material_overrides":[{"match":"*","color":[0.80,0.58,0.48],"roughness":0.5,"metallic":0,"sss_wrap":0.32}]}
```

2패스: 건조 기준, 젖은 렌더, 역광 두 장, `normal` 패스를 한 번 연다. 받침 윗면에 어두운 핵과 덜 어두운 막이 섞이고 지붕·몸통 색이 같으면 통과다. 윗면이 고르게 어두우면 `bump_scale` 부족(축 A), 지붕이 얼룩지면 경사 메시 `wetness`, 벽이 어두우면 `match` 순서다. 역광에서 핵 자리에만 반사가 있어야 한다. 금속은 원통 외곽 1 px 띠가 `roughness`를 올렸을 때만 사라지는지, 마모는 `ew_baked_curvature.png`의 밝은 텍셀이 삼각형 면 전체가 아니라 가장자리 띠에 있는지(베벨 없이 구우면 면 전체가 흰색), 피부는 어두운 30% 평균이 0.05 이상 올랐는지 본다.

> 검증: 2026-12-09 `shot`(CPU, `cinematic_agx`)·`mesh-polish`·`retopo`·`bake-maps`. 대표 수평면 p50 0.674·젖음 0.990·핵 비율 0.217, 경사면 0.056, 수직면 0.181. `wetness`만 0.834. 역광 수평면 p50/p90 축 A 1.000/1.551, 축 B 0.884/1.811. 축 B 수평 0.684·경사 0.652. 마모 > 1.1 픽셀 베벨 0.191(베벨 없음 0.444). 금속 p50 0.998, p99.5 0.886 → 0.791, 외곽 띠 0.002. `sss_wrap` 0.4454 → 0.5354.
