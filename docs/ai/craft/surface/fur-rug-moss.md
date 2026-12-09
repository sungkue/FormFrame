# 털·러그·이끼 셸 텍스처링
> 셸의 가닥 폭·층 간격, 얼굴 마스크, 동적·정적 내보내기 | op: `shell`, `shot` | 선행 무렌더 게이트: `shell` 응답 `advisory_metrics` + 가닥 폭·층 간격 계산식 | 경계: `docs/ai/lookdev.md` 레시피 14, `docs/ai/gpu.md`의 렌더러 규칙은 가리키기만 한다.

H = `inspect` 높이(키트 `hero.glb` 1.70 m). `L` = `length`(m). `diag` = 메시 대각선(= fur 기본 길이 ÷ 0.045, 키트 2.39 m = 1.40 * H). `px_per_m = 이미지 높이 px / (2 × 카메라 거리 m × tan(fov_deg / 2))`.
`shot` 셸 셰이더 기준(`src/gpu/shaders.rs:3741-3800`): 가닥 칸 = `diag / density`, 가닥 폭 `w_px = 0.92 × (1 + 0.32 × clump) × diag / density × px_per_m`(:3744, :3765). 털끝 층 간격 `gap_px = k × L / (layers − 1) × px_per_m`, k = \|N + flow + 2·bend\| ≤ 1 + \|flow\| + 2\|bend\|(정점 변위 `N·hL + flow·hL + bend·h²L`, bend = 중력 + 바람 + 관성, 길이 상한 1.65, :3630-3638). fur 프리셋 무풍 k ≤ 2.37, 바람 포함 k ≤ 4.57.

## 1단 — 의도 스위치 (3D Creative Coordinates)
| 좌표 | 이 카드에서 바뀌는 수치 |
|---|---|
| `[매체·연출 톤]` 실사 | 축 A. `L` 0.035 * H(0.06 m), 렌더 카메라에서 `w_px ≤ 10`(잠정값: 8.7 px에서 국수가 해소됐고 그 위는 재지 않았다) |
| `[매체·연출 톤]` 스타일 | 축 B. `clump` 0.8은 가닥 폭을 1.256배로 키우고 틈을 벌리므로 `density` ≥ 120 |
| `[카메라 거리·스케일]` 근접(px_per_m ≥ 1000) | 가닥 폭과 털끝 계단이 보인다. `density = 0.92 × (1 + 0.32 × clump) × diag × px_per_m / 10`(상한 512), `layers − 1 ≥ k × L × px_per_m / 1.5`(상한 128). `hero: true`는 층 48·그리드 512 px만 바꾸고 `density`는 그대로다(`src/shell.rs:205-224`) |
| `[카메라 거리·스케일]` 전신(대표 샷 116 px/m) | `density` 180이면 `w_px` 1.5, 40층 `gap_px` 0.18 × k ≤ 0.83. 올리지 않는다 |
| `[질량·에너지 등급]` 정지 소품 | `baked-submesh` + `max_baked_triangles` 200000 + 몸통 색 = 뿌리색. 클립 없이 렌더 |
| `[질량·에너지 등급]` 이동 배우 | `engine-ready` + `shot.shell_dynamics`. 관성은 배치만 본다 |
| `[런타임 환경 체크]` Free Core | 키가 모두 Core 스키마에 있다. 동적 셸은 GPU 전용, 게임 엔진의 `_SHELL_MASK` 셰이더는 엔진 몫 |

## 2단 — 강약 배분표 (Precision Focus 20% vs Economy & Cheat 80%)
| 구분 | 지점 | 수치 기준과 수단 |
|---|---|---|
| 20% | 근접 가닥 폭 | `w_px ≤ 10`을 넘으면 국수 가닥이 된다. 1단 식으로 `density`를 정한다 |
| 20% | 털끝 계단 | 렌더 카메라 `gap_px ≤ 1.5`. `shot.shell_dynamics.layers`로 렌더 층만 올린다. 근접 털끝 점선은 `gravity`·`flow` 0에서도 남아 층 간격 탓이 아니다(원인 미확정, 엔진 한계) → 카메라를 물린다 |
| 20% | 얼굴 | `exclude_boxes`를 머리 본 기준으로 잡는다(4단). 경계는 0/1로 끊긴다(완화 키 없음) |
| 20% | 실루엣 두께 | `silhouette_expansion_ratio` 실사 0.30~0.41, 스타일 0.20~0.25. 엔진 노트는 0.25 초과에서 뜨지만(`src/shell.rs:2049`) 실사 털은 의도적으로 넘긴다. fur 기본 0.587은 풍선 |
| 80% | 정면·암부 뿌리 | 뿌리 밝기 = 1 − `ao`. 그리드 패널 2에 검은 구멍이 없으면 수정 0회, 이 영역에는 재시도 턴을 쓰지 않는다 |
| 80% | `curl`, `flow`, `seed`, 러그·이끼 `up_min`·`curvature_mode` | 프리셋 그대로 둔다. `active_mask_area_ratio ≥ 0.05`면 수정 0회, 재시도 턴을 쓰지 않는다 |

## 3단 — 자유도 분리 바닥선 (Locked vs Free DoF & Solver Reality)
| 축 | Locked | Free | 근거 |
|---|---|---|---|
| 마스크 | 박스·재질·그룹 안 정점 mask 0, 경계 보간 없음 | 밖은 `up_min`·곡률 연속값 | `src/shell.rs:518-528`, 휴식 자세 GLB 좌표 |
| 기본 길이 | 프리셋 내부 상수 length_ratio(fur 0.045, JSON 키 아님) × `diag` | `length` | `src/shell.rs:117,230` |
| 층 수 | GLB `layers` | 샷 `shell_dynamics.layers` | `src/shell.rs:2667` |
| 관성 | 입력 = 배우 배치 × 첫 메시 노드. 뼈와 클립 루트 이동은 안 본다 | 바람 `wind`, `wind_gust` | `src/shot.rs:4036-4041`, 120 Hz `src/shell.rs:2683` |
| 굽기 가닥 | 가닥은 칸이 아니라 UV 타일 `clamp(density / 16, 1, 24)`회 반복이다. `density` 384 이상은 효과가 없고 `w_px` 식이 옮겨지지 않는다. 층 스키닝 없음 | 없음 | `src/shell.rs:1732,1819-1820,1739` |
| 뿌리층 | `shot` 렌더(굽기·동적 모두)에는 불투명 뿌리층이 없어 가닥 사이로 몸통이 보인다. `shell` 그리드 미리보기만 층 0을 뿌리색으로 칠한다 | 몸통 `color` | `src/gpu/shaders.rs:3741-3767`, `src/gpu/shell.rs:195-199` |

물리 이탈 임계: `beats` 이동 속도가 클립 루트 속도와 다르면 차이만큼 발이 미끄러진다. `beats` 이동에는 털끝이 가속 반대쪽으로 처지는 장면이 반드시 함께 있어야 한다.
사각지대: `layer_step_px_est`는 거리를 `max(0.45 × active_radius, 4.5 × L) / tan 16°`로 고정하므로(`src/shell.rs:735-738`) 렌더 `gap_px`는 직접 계산한다. 조명은 감싸는 확산 `(N·L + 0.55)/1.55 × 0.72`와 시선 테두리 `(1 − N·V)^2.5 × h × 0.28`뿐이다(`src/gpu/shaders.rs:3783-3787`). 빛 방향에 의존하는 투과 항은 없고 테두리는 광원과 무관하다 → 역광 헤일로를 만들 수 없으니 배경 명도를 털과 반대쪽 끝으로 민다(`background`는 0..255 RGB). `enabled:false`는 셸 렌더를 끈다(`src/shot.rs:3580`). `material_tint`(기본 0.45)는 털색을 재질색과 섞는다(:3775). 로더 한도 750000 정점(`src/model.rs:1329`).

## 4단 — 유파 대립 축 & 연동 보상 공식 (Rival Axes & Coupled Formulas)
[축 A: 실사 그루밍·물리 룩뎁 아티스트] vs [축 B: 스타일라이즈드 아트 디렉터 (굵은 clump 덩어리감·고대비 재질 압축)]

| 판단 지점 | 축 A | 축 B |
|---|---|---|
| 털끝 실루엣 | `taper` 0.9로 끝을 가늘게 | `taper` 0.45로 끝을 뭉툭하게 |
| 뭉침의 의도 | `clump` 0.25로 가닥을 고르게 | `clump` 0.8로 덩어리를 만든다 |
| 층 예산 | 40층(`overdraw_factor_est` 21.95) | 24층(13.35) |
| 뿌리·끝 명도 차 | 프리셋 [0.24,0.16,0.10]→[0.76,0.60,0.40] | [0.50,0.36,0.22]→[0.82,0.64,0.42], 휘도 비 0.57 |

- [축 A] If `L` × j → `gap_px` × j로 털끝 계단 → Must `layers − 1`을 j배 + 128층 초과면 `L ≤ 190 / (k × px_per_m)`. 손실: overdraw가 층 수에 비례한다.
- [축 A] If px_per_m ↑ → `w_px` 증가, 국수 가닥 → Must 1단 `density` 식 + 512로 모자라면 카메라 거리 ≥ `0.92 × (1 + 0.32 × clump) × diag × 이미지 높이 / (5120 × 2 tan(fov/2))`. 손실: 실루엣 비가 0.008 오른다.
- [축 A] If 얼굴 박스가 머리 전체 → 두피 대머리 → Must 머리 본 `b`와 `r` = \|head − neck\|(`sample` `@rest`) 기준 x `b.x ± 0.9r`, y `b.y − 0.55r … +1.2r`, z `b.z − 0.1r … +1.35r`(+Z 정면, T포즈) + 판정은 같은 `b` 중심 `± 1.1r` 머리 전체 박스의 제외 비율 대비 0.85배 이하.
- [축 B] If `clump` ≥ 0.8 → 가닥이 칸 중심으로 모여 몸통이 비친다(`src/gpu/shaders.rs:3753-3758`) → Must `density` ↑ + `taper` 0.45. `ao`·뿌리색은 색 전용이고 지표와 무관하다.
- [공통] If 이동 배우 털이 출렁여야 함 → 관성은 배치만 본다 → Must 제자리 클립 + `beats` 속도 = 보폭 ÷ 주기, 루트 전진 클립(키트 `Walk` 0.675 m/s)은 `beats` 이동 0 + `wind`.
- [공통] If 정지 소품 굽기 → 기본 250000 삼각형이 정점 한도를 넘고 뿌리층이 없어 몸통이 비친다 → Must `max_baked_triangles` 200000 + 몸통 `color` = `base_color`^2.2 + 39 → 26층 클램프만큼 `gap_px` × 1.56 재계산. 손실: 단일 재질 메시는 얼굴도 뿌리색이 된다 → 재질을 나누거나 한계로 수용한다.

| 상황 | 규칙 | 키 | 키트 실측 |
|---|---|---|---|
| 층 간격(1878 px/m, `L` 0.06 m, k=1) | 128층이 상한 | `shell_dynamics.layers` | 8·40·128층 = 16.1·2.89·0.89 px |
| 근접 밀도(1878 px/m) | `w_px ≤ 10` | `density` | 180 = 24.9 px 국수, 512 = 8.7 px 해소, 실루엣 0.3953 → 0.4032 |
| 얼굴 박스 | 0.85배 이하 | `exclude_boxes` | `r` 0.115 m(박스는 0.11 m로 계산), 얼굴 0.1249 / 머리 전체 0.1787 = 0.70 두피 유지, 느슨한 박스 0.1674 = 0.94 머리 노출 |
| 축 B 밀도 | 실루엣 ≥ 0.20 | `density` | 40·80·120 = 0.1331·0.1946·0.2497, `ao` 0.85도 0.1331 |
| 이동 출렁임 | 관성 대 0, 바람 대 0 | `beats`, `wind` | `beats` 1.2 m·60°/1 s 관성 1 대 0: 2473~10171 px(320²), `wind` [2,0,0] 대 0: 9826~12426 px |
| 굽기 비침 | 몸통 [0,1,0] 진단 렌더 | `max_baked_triangles` | 26층 194454 삼각형, 초록 픽셀 0.311(동적 `engine-ready` 0.071 이하) |
| 단일 재질 메시 얼굴 | 박스로 고른다 | `exclude_boxes` | hero 재질 1개 |
| 러그·이끼 | 윗면만 | `up_min` 0.10 / 0.25 | moss 0.1792, 0.6이면 0.1593 |
| 샷 털색이 회갈색 | 혼합 끔 | `material_tint` 0 | 0.45 회갈 |

## 5단 — 감독 피드백 → 센서 처방 → 진단 시트 (Critique → Sensor Fix → Sheet)
1패스

| 감독 불만 | 센서(호출·필드·임계) | 수치 처방 |
|---|---|---|
| "가닥이 국수 같아" | 계산 `w_px` > 10 | 4단 축 A `density` 식 |
| "털끝이 계단져" | 계산 `gap_px` > 1.5 | `shell_dynamics.layers = ceil(k × L × px_per_m / 1.5) + 1` |
| "얼굴이 털에 묻혀" | `shell` `mask_summary.excluded_vertex_ratio` = 0, 또는 머리 전체 박스 값의 0.85배 초과면 대머리 | 4단 축 A 박스 |
| "털이 풍선 같아" | `shell` `advisory_metrics.silhouette_expansion_ratio` > 0.41 | `L` 0.035 * H |
| "몸통이 비쳐 듬성해" | 같은 필드 < 0.20 | `density` ↑ |
| "걸어도 안 흔들려" | 같은 카메라 `wind` 0 렌더 대비 프레임별 차분 픽셀(최대 채널 \|Δ\| > 8) ÷ 인물 픽셀 < 0.10(키트 바람 0.66 이상, 제자리 관성 0) | 4단 [공통] 이동 공식 |
| "털이 배경에 묻혀" | `shot` 응답 `metrics.visual_readability.min_figure_ground_contrast` < 0.28 | `background`(0..255)를 털 명도의 반대쪽 끝으로. 어두운 털이면 [158,168,184] |
| "굽힌 털 사이로 맨살이 보여" | 몸통 `color` [0,1,0] 진단 렌더의 초록 픽셀 ÷ 인물 픽셀 > 0.2 | 몸통 `color` = 뿌리색 |

대표 체인(실사 털 → 걷는 배우 바람 렌더):
```json
{"op":"shell","model":"hero.glb","preset":"fur","length":0.06,"layers":40,"density":180,"clump":0.25,"taper":0.9,"ao":0.55,"exclude_boxes":[{"min":[-0.10,1.47,0.04],"max":[0.10,1.66,0.2]}],"renderer":"auto","output":"fur_a_grid.png","export":"fur_a.glb","export_mode":"engine-ready"}
```
```json
{"op":"shot","model":"fur_a.glb","clip":"Walk","start_frame":0,"end_frame":24,"fps":30,"format":"png_seq","output":"fur_a_seq","width":320,"height":320,"renderer":"gpu","camera":{"pos":[2.6,1.5,3.6],"target":[0,0.9,0.6],"fov_deg":38},"background":[158,168,184],"wind":[2,0,0],"shell_dynamics":{"material_tint":0}}
```
축 B:
```json patch=shell
{"density":120,"clump":0.8,"taper":0.45,"ao":0.5,"layers":24,"base_color":[0.50,0.36,0.22],"tip_color":[0.82,0.64,0.42],"output":"fur_b_grid.png","export":"fur_b.glb"}
```
근접용 밀도(1878 px/m에서 `w_px` 8.7):
```json patch=shell
{"density":512,"output":"fur_d_grid.png","export":"fur_d.glb"}
```
```json
{"op":"shot","model":"fur_d.glb","frame":0,"output":"fur_d_graze.png","width":640,"height":640,"renderer":"gpu","camera":{"pos":[0.55,1.52,0.62],"target":[0.55,1.38,0.0],"fov_deg":30},"background":[158,168,184],"shell_dynamics":{"layers":128,"material_tint":0}}
```
정지 소품 굽기:
```json patch=shell
{"export":"fur_bk.glb","export_mode":"baked-submesh","max_baked_triangles":200000,"output":"fur_bk_grid.png"}
```
```json
{"op":"shot","model":"fur_bk.glb","frame":0,"output":"fur_bk.png","width":480,"height":480,"renderer":"gpu","camera":{"pos":[1.6,1.3,3.4],"target":[0,0.9,0.3],"fov_deg":35},"material_overrides":[{"match":"forma_mesh","color":[0.043,0.018,0.006],"roughness":0.9}]}
```
비침 진단(몸통 초록):
```json patch=shot
{"output":"fur_bk_green.png","material_overrides":[{"match":"forma_mesh","color":[0,1,0],"roughness":0.9}]}
```
이끼:
```json
{"op":"shell","model":"prop_raw.glb","preset":"moss","renderer":"auto","output":"moss_grid.png"}
```

2패스: `grid_image`를 한 번 연다. 패널 1 실루엣, 2 검은 구멍, 3 계단, 4 노랑 = 털. 패널 3에만 계단이고 렌더 `gap_px ≤ 1.5`면 그리드 카메라 탓이라 수정 0회. 근접 렌더는 가닥 폭 ≤ 10 px면 통과다. 가닥 칸 경계를 따라 회색 몸통 선이 격자로 보이면 뿌리층이 없는 탓이다(키트 근접 528 px, 인물의 0.24%) → 몸통 `color`를 뿌리색으로. 털끝 점선은 층 탓이 아니므로 `L`을 줄이거나 카메라를 물린다. 동적 렌더는 f0과 f12에서 털끝이 바람(+X)으로 기우는지 본다. `beats` 이동이면 가속 구간(ease_in_out t ≈ 0.2~0.3)에서 털끝이 뒤로, 감속 구간에서 앞으로 쏠려야 한다. `score`는 `beats` 배치를 못 보므로 발 미끄럼은 렌더로 본다.

> 검증: 2026-12-09 `shell`·`shot`(GPU)·`sample`. 축 A 실루엣 0.3953·제외 0.1249(머리 전체 0.1787), 축 B 0.2497, `density` 512 0.4032. 대표 `wind` 대 0 차분 5848~6966 px(인물 7261~8795 px), 대비 0.5874(배경 미지정 0.1803). 근접 대비 0.5253. 굽기 26층 194454 삼각형, 비침 0.311. `head`−`neck` 0.115 m.
