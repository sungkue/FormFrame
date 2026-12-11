# 포스트 체인과 영웅 금속: 렌즈 5개 수치(20)와 프리셋 재진술(80)
> 룩 포스트 체인, 안티 세피아 그레이드, 아나모픽 렌즈, 글레어 없는 금속, 진공 행성광 | op: `shot` | 선행 무렌더 게이트: `tool describe --op shot --fields lens,material_overrides,light_keys --json` | 경계: Three.js 쪽 API 이름(후처리 컴포저, 셰이더 청크 주입)은 FormFrame 키가 아니다. 모든 수치는 `src/` 읽기로 확인했고, 실렌더 수치는 마지막 줄 Phase 2에서 채운다. 동선·컷 리듬은 `00-cinema-playbook.md`, 모션 QA는 `motion-qa-ai-loop-and-bugs.md`, 렌더 계약은 `../../lookdev.md`와 `../../gpu.md`가 맡는다.

아래 수치는 `renderer:"gpu"` 경로(`src/gpu/pipeline/post.rs`, `src/gpu/shaders.rs`)를 읽은 값이고, `renderer:"cpu"`도 같은 `lens` 키를 `src/film.rs:1164`(아나모픽 DOF), `:1222`(스트릭), `:1237`(할레이션)에서 처리한다.

## 1. Day-1 풀 포스트 체인 (실제 GPU 패스 순서)

`post_pass`가 순서를 고정한다(`src/gpu/pipeline/post.rs:83-99`). 패스는 켜진 것만 돈다.

| 순서 | 패스 | 켜는 키 | 비고 |
|---|---|---|---|
| 1~5 | ssgi, ssr, local_scatter, atmosphere, god_rays | `ssgi`, `ssr`, `atmosphere`, `god_rays` | `film.pbr`일 때만(`post.rs:83-89`). 프리셋 ssr 0.35, ssgi 0.40 |
| 6~7 | ao_fog, outline | `ssao`, `contact_shadows`, `aerial_fog`, `outline` | `post.rs:92-93` |
| 8 | DOF + 가장자리 흐림 | `lens.dof_anamorphic < 0.999` 또는 `lens.edge_blur > 0` | 골든앵글 32샘플, x 반경에 `dof_anamorphic` 곱(`shaders.rs:2565-2568`). 최대 CoC 24px(edge_blur 있을 때) 아니면 16px(`post.rs:523`) |
| 9 | 모션 블러 | `lens.motion_blur` | 이전 뷰가 있어야 돈다(`post.rs:579-582`). 정지 컷은 변화 0 |
| 10 | 스트릭 + 고스트 | `lens.anamorphic_streaks`, `anamorphic_ghosts` | 톤맵 이전 HDR에 더한다(`post.rs:96`, `shaders.rs:2733`) |
| 11 | 블룸 추출·블러 | `bloom`, 또는 `lens.halation > 0`(블룸 0이어도 돈다, `post.rs:674`) | 레벨 수 = min(1 + ilog2(radius), 4), radius 6이면 3레벨(`post.rs:682`). 노출은 여기서 적용(`post.rs:698`) |
| 12 | 톤맵 + 그레이드 | 아래 순서 | 한 셰이더 안에서 순차 |
| 13 | final_fx | `lens.distortion`, `chromatic_aberration`, `sharpen` | LDR에서 왜곡 → CA → 샤픈(`post.rs:884-898`, `shaders.rs:2966-2998`) |

12단계 내부 순서(`shaders.rs:2864-2921`): 노출 → 블룸·할레이션 가산(씬 화소는 톤맵 전, `:2867-2876`) → 톤맵(`hable`은 `rgb*1.9`를 hable/hable(11.2)로, `:2842-2848`) → `color_balance` → `lens.grade`(split_tone → black_lift → contrast → saturation, `:2883-2902`) → 비네트(`:2903-2909`) → 그레인(`:2910-2919`) → sRGB. 그레인이 CA·왜곡보다 앞이다.

할레이션 = 블룸 밉의 `max(halo − 0.35, 0) × (1.0, 0.33, 0.12) × halation`(`shaders.rs:2873-2875`)이라 붉게 번진다. 스트릭 = 가로 17탭 가우시안, 밉 LOD 2, 밝기 `max(1 − 1.6/peak, 0)`로 임계, 색 (0.86, 0.94, 1.12)로 푸르다(`shaders.rs:2701-2724`). 고스트 2개는 화면 중심 반대편(−0.65n, −1.25n)에서 샘플한다(`:2726-2731`). 두 패스 모두 시간 평활이 없다. 프레임마다 독립이라 번쩍이는 광원은 그대로 깜박인다(7절 처방 = 광원을 줄인다).

### 4개 `cine_*` 프리셋 값 (`src/film/look_presets.json`)

| 키 | `cine_golden_hour` :245-294 | `cine_anamorphic` :295-333 | `cine_storm` :334-385 | `cine_epic_exterior` :386-451 |
|---|---|---|---|---|
| `tonemap_mode` | hable | hable | **agx** | hable |
| `exposure` | 1.0 | 1.0 | 0.95 | 1.0 |
| `chromatic_aberration` | 1.5 | 1.8 | 1.2 | 1.4 |
| `bloom` thr/int/radius | 1.15 / 0.14 / 6 | 1.05 / 0.16 / 6 | 1.15 / 0.15 / 7 | 1.15 / 0.14 / 6 |
| `vignette` str/radius/soft | 0.18 / 0.62 / 0.45 | 0.20 / 0.60 / 0.45 | 0.26 / 0.58 / 0.48 | 0.18 / 0.62 / 0.45 |
| `grain` strength/size | 0.045 / 1.35 | 0.04 / 1.25 | 0.055 / 1.4 | 0.045 / 1.35 |
| `lens.halation` | 0.085 | 0.095 | 0.06 | 0.085 |
| `lens.distortion` | 0.065 | 0.085 | 0.05 | 0.065 |
| `lens.anamorphic_streaks` | 0.085 | 0.14 | 0.07 | 0.085 |
| `lens.anamorphic_ghosts` | 0.014 | 0.024 | 0.012 | 0.014 |
| `lens.dof_anamorphic` | 0.60 | 0.58 | 0.65 | 0.60 |
| `lens.edge_blur` | 8.5 | 10.5 | 7.0 | 8.5 |
| `motion_blur` shutter/max_px | 1.0 / 48 | 1.0 / 56 | 1.25 / 64 | 1.0 / 48 |
| `grade.warm_highlights` | [1.045, 1.0, 0.91] | [1.03, 1.0, 0.94] | [1.01, 1.0, 0.96] | golden과 같음 |
| `grade.cool_shadows` | [0.90, 0.985, 1.10] | [0.89, 0.97, 1.10] | [0.84, 0.94, 1.12] | golden과 같음 |
| `grade` shadow_str / black_lift | 0.65 / 0.01 | 0.60 / 0.009 | 0.72 / 0.012 | 0.65 / 0.01 |
| `grade` contrast / saturation | 0.50 / 1.10 | 0.45 / 1.08 | 0.52 / 0.96 | 0.50 / 1.10 |
| 추가 그룹 | `light_keys[0]` (key 2.2, ambient [0.11,0.13,0.17]) | 없음 | `aerial_fog`(near 5, far 75) | `atmosphere`(태양 고도 13), `god_rays`(0.50) |

공통: 전부 `contact_shadows:true`, `floor:false`, `quality:"high"`(= `ssaa` 2, `film.rs:187`). `cine_epic_exterior`는 `light_keys`가 없어 태양이 키를 끈다. golden_hour는 자체 `light_keys`가 있어 태양이 키를 끌지 못한다.

## 2. 안티 세피아 그레이드

전역 따뜻한 곱(예: gain [1.06, 1, 0.875])은 하늘, 모래, 그림자를 전부 한 색으로 민다. 따뜻함은 빛(하이라이트)에만 두고 그림자는 차갑게 둔다. FormFrame의 `lens.grade`가 정확히 그 구조다(`shaders.rs:2883-2902`).

| 키 | 범위(`film.rs:632-663`) | 셰이더가 하는 일 | 값 |
|---|---|---|---|
| `split_tone` | bool, 기본 true | 휘도 l로 두 마스크를 만든다 | true |
| `warm_highlights` | RGB ≥ 0 | `c *= mix(1, warm, smoothstep(0.12, 0.70, l))`. 중간톤 이하는 거의 안 건드린다 | [1.045, 1.0, 0.91] |
| `cool_shadows` | RGB ≥ 0 | `mix(c, c*cool, (1 − smoothstep(0, 0.38, l)) * shadow_strength)` | [0.90, 0.985, 1.10] |
| `shadow_strength` | 0..1 | 위 혼합 세기 | 0.65 |
| `black_lift` | 0..0.1 | `c*(1−b) + b*(0.9, 1.0, 1.2)`: 검정이 살짝 푸르게 뜬다(`:2891-2893`) | 0.01 |
| `contrast` | 0..1 | `mix(c, c²(3−2c), contrast)` S자(`:2894-2897`) | 0.50 |
| `saturation` | 0..2 | 휘도 기준 혼합(`:2898-2901`) | 1.10 |

- 톤맵은 `tonemap_mode:"hable"`(`film.rs:196-200`). 그레이드는 톤맵 뒤 0..1 영역에서 돈다. 하이라이트 곱 1.045는 클리핑에 닿지 않는 값이다.
- 세피아가 보이면 먼저 `color_balance`(lift/gamma/gain, 전역)에 따뜻한 gain이 들어갔는지 본다(`post.rs:847-851`). 따뜻함을 거기서 빼고 `warm_highlights`로 옮긴다.
- `lens.grade`는 `lens` 안에 있다. `grade`만 쓰려고 `lens`를 통째로 새로 쓰면 4절 함정에 걸린다.
- `grade`를 주고 `warm_highlights`/`cool_shadows`를 생략하면 파서 기본값 [1.045, 1.0, 0.91] / [0.90, 0.985, 1.10]이 들어간다(`film.rs:642`, `:651`).
- 컷별 분위기를 바꿀 때는 `warm_highlights`만 옮기고 `cool_shadows`는 고정한다(제안, Phase 2 미측정).

## 3. 아나모픽 렌즈와 노출

| 키 | 범위 | 하는 일 | 권장 시작값 |
|---|---|---|---|
| `lens.dof_anamorphic` | 0.25..1(`film.rs:626`) | 보케 x 반경 배율. 0.60이면 가로로 눌린 세로 타원. 1.0 = 원형(DOF 아나모픽 경로 꺼짐) | 0.60 |
| `lens.edge_blur` | 0..24 | 화면 가장자리 CoC `edge_blur × smoothstep(0.28, 1.22, x² + 0.26y²)` px(`shaders.rs:2549-2551`) | 8.5 |
| `lens.halation` | 0..2 | 붉은 번짐 | 0.085 |
| `lens.anamorphic_streaks` | 0..2 | 가로 푸른 줄 | 0.085 |
| `lens.anamorphic_ghosts` | 0..1 | 반대편 고스트 2개 | 0.014 |
| `lens.distortion` | −0.5..0.5 | 배럴. `1 + k(x² + 0.26y²)`(`shaders.rs:2972-2973`) | 0.065 |
| `chromatic_aberration` | 0..5(`film.rs:363-371`) | R/B를 반대로 `(dx,dy) × r² × ca × 1.4` 텍셀 이동(`shaders.rs:2984-2986`). 모서리(r² = 2)에서 ca 1.5면 채널당 약 5.9px | 1.5 |
| `grain` | strength 0..1, size ≥ 1(`film.rs:399-406`) | 아래 설명 | 0.045 / 1.35 |
| `vignette` | strength 0..1 | 부드러운 가장자리 감쇠 | 0.18 |
| `bloom` | threshold, intensity, radius 1..64 | 문턱 위 HDR만 번진다(`post.rs:694`). 글레어는 여기서 줄이지 않는다(5절) | 1.15 / 0.14 / 6 |

- 보케 모양은 `dof.aperture`가 0보다 커야 의미가 있다. `dof` 없이 `lens.dof_anamorphic`만 쓰면 CoC에서 렌즈 심도 항이 0이고(`post.rs:519-522`, `shaders.rs:2554-2556`) 가장자리 흐림 커널만 타원이 된다. 심도 효과를 원하면 `dof`(`aperture`, `focus_distance` 등)를 같이 준다.
- 선명한 전경이 배경 흐림에 번지지 않는다: 더 가까운 샘플은 거부한다(`shaders.rs:2572`).
- 그레인은 24fps 프레임 단위가 아니다. 해시 입력은 (화소 x/size, y/size, `u_frame`)이라 프레임 번호가 바뀔 때마다 패턴이 바뀌고(`shaders.rs:2913-2915`, `post.rs:879`), 진폭은 `n × sqrt(c)`라 어두운 곳에서 약하다(`shaders.rs:2918`). 크기는 출력 화소 기준이라 1080 비율로 보정되지 않는다.
- 왜곡 `k`와 CA, `edge_blur`는 화소 단위다. 640×272 게이트에서는 1080p 최종보다 상대적으로 크게 보인다. 게이트에서 확인한 뒤 최종 해상도에서 한 번 더 본다.
- 스트릭과 고스트는 밝은 화소에서만 생긴다. 임계 `1.6/peak`라 피크 1.6 아래는 0이다. 많이 생기면 스트릭 값이 아니라 밝은 점(5절)을 줄인다.

## 4. 엔진 함정: 프리셋은 얕은 병합이다

`apply_look_preset`은 프리셋의 최상위 키마다 잡의 같은 키가 null일 때만 값을 복사한다(`src/film/presets.rs:28-35`). 깊은 병합이 없다. 그래서 아래처럼 쓰면 `lens` 전체가 갈아끼워진다.

```json
{"op":"shot","look_preset":"cine_golden_hour","lens":{"edge_blur":4.0}}
```

이 잡의 `lens`는 `edge_blur`만 가진다. 프리셋의 `halation`, `anamorphic_streaks`, `anamorphic_ghosts`, `distortion`, `dof_anamorphic`, `motion_blur`, `grade`가 조용히 사라진다. 오류도 경고도 없다(`lens` 파서는 없는 키를 0이나 기본값으로 읽는다, `film.rs:611-616`). 같은 규칙이 얕은 병합 대상 전부에 적용된다.

| 한 키만 고칠 때 통째로 다시 써야 하는 그룹 | 출처 |
|---|---|
| `lens` (motion_blur, halation, distortion, streaks, ghosts, dof_anamorphic, edge_blur, grade) | look_presets.json:263-280 |
| `bloom` {threshold, intensity, radius} | :260 |
| `vignette` {strength, radius, softness} | :261 |
| `grain` {strength, size} | :262 |
| `light_keys` (배열 전체, ambient/key/fill/rim) | `shot_defaults` :283-293 |
| `atmosphere`, `god_rays` (`cine_epic_exterior`) | :401-427 |
| `aerial_fog` (`cine_storm`) | :373-383 |

스칼라(`exposure`, `chromatic_aberration`, `tonemap_mode`)는 그냥 덮어써도 안전하다. 그룹은 복사해서 한 값만 바꾼다. 아래는 `cine_golden_hour`의 `lens` 전문이다. 처음에는 이것을 붙여 넣고 시작한다.

```json
"lens":{"motion_blur":{"shutter":1.0,"samples":16,"max_px":48.0},"halation":0.085,"distortion":0.065,"anamorphic_streaks":0.085,"anamorphic_ghosts":0.014,"dof_anamorphic":0.60,"edge_blur":8.5,"grade":{"split_tone":true,"warm_highlights":[1.045,1.0,0.91],"cool_shadows":[0.90,0.985,1.10],"shadow_strength":0.65,"black_lift":0.01,"contrast":0.50,"saturation":1.10}}
```

끄고 싶은 효과는 그룹을 지우지 말고 값을 0으로 쓴다(`halation:0`, `anamorphic_streaks:0`, `grain.strength:0`). `null`은 "미지정"이라 프리셋 값이 다시 채워진다(`presets.rs:31`).

## 5. 글레어 없는 영웅 금속

높은 `metallic`만 올리면 세 가지가 같이 터진다. 곡면 가장자리에서 태양 반사가 하얀 선으로 터지고, 선이 블룸과 스트릭 입력이 되고, 서브픽셀 밝은 점들이 고스트 점 흩뿌림과 모션 중 깜박임을 만든다. 처방은 **광원·재질 단계에서 막는 것**이다. 전역 `bloom`이나 스트릭을 낮추면 모든 다른 하이라이트가 같이 죽는다.

`material_overrides[]` 항목의 매치 키 이름은 `match`다(스키마 필수 필드). 소문자 비교이고, `*`/`?`가 없으면 부분 문자열, 있으면 글롭이다(`src/material/procedural.rs:212`, `:227-230`). 매치 대상 이름은 `inspect`의 `mesh_nodes[].name`으로 확인한다.

```json
"material_overrides":[{"match":"*","preset":"hero_metal"}]
```

`hero_metal` 프리셋(`procedural.rs:446-455`)은 `weathered_metal` 셰이더에 color [0.46, 0.49, 0.53], roughness 0.32, metallic 0.55, bump_strength 0.18, bump_scale 1.5, wear 0.45, `glint_cap` 3.2를 채운다. 명시 필드가 프리셋 값을 덮는다(`glint_cap`은 0..32, `procedural.rs:498-505`).

### glint_cap이 하는 일 (CPU와 GPU가 같은 식)

| 항 | 식 | 출처 |
|---|---|---|
| 직접 반사 소프트 니 | `dir_spec *= 1 / (1 + hs / glint_cap)`, hs = dir_spec RGB 최댓값 | CPU `src/material.rs:965-967`, GPU `shaders.rs:570-572` |
| 직접 반사 N·V 감쇠 | `dir_spec *= mix(0.30, 1, smoothstep(0.04, 0.30, N·V))`: 실루엣 가장자리 흰 선 제거 | `material.rs:968-973`, `shaders.rs:573-574` |
| 간접 반사 N·V 감쇠 | `ind_spec *= mix(0.45, 1, smoothstep(0.04, 0.30, N·V))`: 실루엣 하늘 거울 제거 | `material.rs:971-974`, `shaders.rs:575` |
| GPU 업로드 | 재질별 `u_glint_cap`, 미사용 재질은 0 | `src/gpu/pipeline/geometry.rs:724-732` |

값 가이드(Three.js 참조 스킬의 튜닝 경험을 옮긴 값이고 FormFrame 실측은 Phase 2 대기): 1~2 = 무광 도장, 3~7 = 보이는 새틴 광택, 14 이상 = 글레어와 스트릭. 3.2에서 시작해 태양이 선체를 스칠 프레임에서 눈으로 맞춘다.

### 함정과 분리 규칙

- NPR 경로는 glint_cap을 건너뛴다. `material.rs:938`의 `if !self.npr.active()` 안에서만 `glint_cap` 블록(`:965`)이 돌고, GPU도 `!npr_active`일 때만 `:570`이 돈다(`shaders.rs:565`). 금속 재질에 `rim_light`, `cel_ramp`, `ink_wash`, `sss_wrap`을 같이 걸면 캡이 꺼진다. 영웅 금속에는 NPR 키를 붙이지 않는다. 림은 `light_keys`의 `rim_*`로 준다(6절).
- Three.js의 `envMapIntensity` 같은 환경 반사 배율 키는 FormFrame에 없다. 새틴 광택이 안 보이면 `roughness`를 낮추거나 `glint_cap`을 올려 눈으로 맞춘다. 프리셋은 `ssr` 0.35를 이미 켠다(`look_presets.json:256`).
- `quality:"high"`의 `ssaa` 2(`film.rs:187`)가 서브픽셀 가장자리 반짝임을 줄인다. 시퀀스에서는 `quality`를 `fast`로 내리지 않는다.
- 얇은 세로 띠나 깊고 좁은 리브는 해가 닿으면 흰 선이 된다. 모델링 단계(`make-model`)에서 피한다.

### 풍화 이음새와 녹: `WeatheredMetal` 셰이더 파라미터

`hero_metal`이 켜는 `weathered_metal`(`shaders.rs:1317-1346`, CPU `procedural.rs:1459-1498`)은 패널 이음새, 빗물 얼룩, 녹 줄, 먼지를 한 셰이더에서 만든다.

| 요소 | 식 | 수치 |
|---|---|---|
| 패널 이음새 | u 주기 1.4, v 주기 1.8, 폭 0.012 | 셰이더 상수(좌표계가 월드인지 객체인지는 미확인) |
| 얼룩 grime | `clamp(wear × (0.45 drip + 0.25 (1 − seam)), 0, 0.85)` | `wear` 0..1 |
| 녹 | `clamp(wear × (0.72 rust_run + 0.55 rust_bleed), 0, 0.90)`, 색 = base × (0.68, 0.39, 0.22) | `wear` |
| 먼지 | 위 향한 면(`n.y > 0.45`)만, `wear × 0.32` 상한 | `wear` |
| 녹 영역의 재질 | roughness += 0.52 × rust, metallic × (1 − 0.90 rust) | `shaders.rs:1335-1336` |

녹이 난 곳은 무광이고 비금속이라 반짝일 수 없다. 그래서 `wear`를 올리면 글레어 면적이 같이 준다. 전체 톤 어둡기는 `bump_strength`와 `color`로 따로 맞춘다. 키: `wear`, `roughness`, `metallic`, `color`, `bump_strength`, `bump_scale`, `glint_cap`(전부 `material_override` 스키마에 있다).

### 실행 JSON (a): GPU 영웅 금속 정지 컷

`hero.glb`는 `make-model`로 먼저 만든다. `camera.pos`/`target`은 `inspect`의 높이 H에 맞춰 조정한다(아래는 자리표시자).

```json
{"op":"shot","frame":0,"model":"hero.glb","renderer":"gpu","look_preset":"cine_golden_hour","width":640,"height":272,"camera":{"pos":[2.2,0.9,3.4],"target":[0,0.4,0],"fov_deg":34},"lens":{"motion_blur":{"shutter":1.0,"samples":16,"max_px":48.0},"halation":0.085,"distortion":0.065,"anamorphic_streaks":0.085,"anamorphic_ghosts":0.014,"dof_anamorphic":0.60,"edge_blur":8.5,"grade":{"split_tone":true,"warm_highlights":[1.045,1.0,0.91],"cool_shadows":[0.90,0.985,1.10],"shadow_strength":0.65,"black_lift":0.01,"contrast":0.50,"saturation":1.10}},"material_overrides":[{"match":"*","preset":"hero_metal","glint_cap":3.2}],"output":"out/w2_metal.png"}
```

`lens`를 전문으로 다시 쓴 이유는 4절이다(여기서는 값이 프리셋과 같다. 한 값을 바꿀 때 그대로 쓴다). `bloom`, `grain`, `vignette`는 건드리지 않으므로 프리셋이 채운다. 확인 순서: `hero_metal`로 한 장, `glint_cap`만 3.2 → 8로 올려 한 장을 비교해 흰 가장자리 선과 점 고스트가 늘어나는지 본다. 수치 스윕은 `explore`로 한 번에 하고 콜드 렌더를 반복하지 않는다(`AGENTS.md` 규칙).

## 6. 진공 행성광(planetshine) 리그

우주 컷의 금속은 반사할 하늘이 없어 검게 죽는다. `background:"vacuum"`이 검은 배경과 행성광 반사 환경을 같이 켠다(`src/film.rs:110`, `:225-228`, `:921-924`).

환경 맵 동작(`src/render_types/lighting.rs:425-437`):
- **행성 캡** = 방향 d가 `fill_dir`과 이루는 내적으로 만든 부드러운 캡. 약 60° 안은 풀 휘도, 약 93° 밖은 0. 휘도 = `fill_color × fill_intensity`(앰비언트와 무관). 행성은 월드 Y가 아니라 `fill_dir`로 놓으므로 카메라 각도와 상관없다.
- 캡 밖 하늘 = `ambient × 3`. 진공이면 ambient를 거의 0(0.0004 안팎)으로 둬서 검게 만든다.
- 키 반사 = `key_color × key_intensity × max(d·key_dir, 0)^96 × 2`: 태양 점 반사.
- 테스트가 같은 값을 확인한다: fill 색 (0.85, 0.45, 0.25) × 0.5가 fill 방향 샘플에서 (0.425, 0.225, 0.125)가 된다(`lighting.rs:660-673`).

| `light_keys` 키 | 값 | 이유 |
|---|---|---|
| `ambient` | [0.0004, 0.0004, 0.0004] | 하늘 환경이 검어야 한다 |
| `key_dir`, `key_color`, `key_intensity` | 태양 방향, 따뜻한 흰색, 6.0 | 단일 강한 광원 |
| `fill_dir` | 행성이 있는 쪽 방향 | 행성 캡 중심 |
| `fill_intensity` | key의 약 1/10 (0.6) | 행성광은 보조광이다. 키를 넘으면 평평해진다 |
| `fill_color` | 행성 색조(푸른 행성 [0.25, 0.45, 0.85]) | 그림자 쪽 윤곽에 행성색이 얹힌다 |
| `rim_dir`, `rim_color`, `rim_intensity` | 실루엣 뒤쪽, 차가운 색, 1.5 | PBR 림. glint_cap 경로를 유지한다 |

- 프리셋의 `light_keys`는 배열 전체가 통째로 대체된다(4절). 위 키를 모두 한 항목에 쓴다.
- 재질 NPR `rim_light`(`material.rs:729-759`: strength 0..5, power 0.5..12, backlit 0..1, color 각 0..5)도 가능하다. 대신 그 메시는 NPR 경로로 가서 `glint_cap`이 꺼진다(5절). 영웅 금속 말고 안테나나 패널 같은 비금속 소품에만 쓴다.
- `vacuum` 배경은 문자열이라 별을 같이 쓸 수 없다. `stars`는 객체형 배경(`top`, `bottom`, `stars`)의 키이고 그 경우 환경은 `vacuum`이 아니다(`film.rs:921`은 `vacuum` 플래그만 본다). 별이 필요하면 고정 별 이미지를 `background:{"image":...}`로 쓰되 행성광 반사는 포기하거나, 별은 후반 합성으로 넣는다.
- 진공에 대기가 없다. `atmosphere`, `aerial_fog`, `god_rays`는 쓰지 않는다. `cine_golden_hour`는 이 그룹들이 없어 안전하다. `cine_storm`, `cine_epic_exterior`는 쓰지 않는다.

### 실행 JSON (b): 진공 행성광 정지 컷

```json
{"op":"shot","frame":0,"model":"hero.glb","renderer":"gpu","look_preset":"cine_golden_hour","background":"vacuum","width":640,"height":272,"camera":{"pos":[2.4,0.6,3.2],"target":[0,0.3,0],"fov_deg":34},"light_keys":[{"frame":0,"ambient":[0.0004,0.0004,0.0004],"key_dir":[-0.65,0.24,-0.72],"key_color":[1.0,0.95,0.85],"key_intensity":6.0,"fill_dir":[0.3,-0.9,0.3],"fill_color":[0.25,0.45,0.85],"fill_intensity":0.6,"rim_dir":[0.4,0.3,0.85],"rim_color":[0.55,0.7,1.0],"rim_intensity":1.5}],"lens":{"motion_blur":{"shutter":1.0,"samples":16,"max_px":48.0},"halation":0.085,"distortion":0.065,"anamorphic_streaks":0.085,"anamorphic_ghosts":0.014,"dof_anamorphic":0.60,"edge_blur":8.5,"grade":{"split_tone":true,"warm_highlights":[1.045,1.0,0.91],"cool_shadows":[0.90,0.985,1.10],"shadow_strength":0.65,"black_lift":0.01,"contrast":0.50,"saturation":1.10}},"material_overrides":[{"match":"*","preset":"hero_metal"}],"output":"out/w2_vacuum.png"}
```

게이트: 검은 배경 비율이 80% 넘는 컷이므로 `visual_readability`의 대비와 하이라이트 클리핑을 먼저 본다. 금속에 행성색이 얹히지 않으면 `fill_dir`을 바꿔 한 장 더 본다. 캡은 반사 방향 기준이라 곡면마다 다르게 보인다.

## 7. 정리: 무엇을 어디서 고치나

| 증상 | 고치는 곳 | 건드리지 않는 곳 |
|---|---|---|
| 곡면 가장자리 흰 선, 점 고스트 | `material_overrides` `glint_cap`, `wear` | 전역 `bloom`, `anamorphic_streaks` |
| 화면 전체 세피아 | `color_balance`의 따뜻한 gain 제거, `warm_highlights` | 노출 |
| 프리셋 렌즈 효과가 사라짐 | `lens` 전문 재진술(4절) | — |
| 진공 금속이 검게 죽음 | `fill_*`와 `ambient`, `background:"vacuum"` | `exposure` 상승 |
| 스트릭 깜박임(시퀀스) | 밝은 점 원인(재질, 광원), 평활은 엔진에 없음 | `anamorphic_streaks` 0 |

> 검증: 2026-12-10, `26cdde5`, `submit --standalone --renderer gpu`, 절차적 테스트 `hero.glb`(박스·원통 5파트). (a) `hero_metal` 640×272: gpu(폴백 없음), fg 0.122 warn, 클리핑 0%, 평균 RGB 34/41/51(쿨 섀도우 쪽 면이 카메라를 향해 어둡다. 키 쪽으로 `camera.pos`를 옮긴다), `probe` ok. (b) 진공 행성광: fg 0.211 warn, 클리핑 0%, 평균 RGB 17/19/23. 수정 1건: 두 블록에 `"frame": 0`이 없어 `.png` 이름에 MP4가 저장됐다(`encoder` h264_mf). 추가 뒤 `encoder` png. 글레어 감소량, 웨더링 육안 차이는 미측정.
