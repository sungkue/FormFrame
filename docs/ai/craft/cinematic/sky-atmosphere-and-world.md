# 하늘·대기·월드: 낮은 해, 구름 틈, 넓은 지형은 숫자 3개로 결정된다
> 외부 와이드·골든아워 컷 | op: `shot` (GPU 권장) | 선행 무렌더 게이트: `tool describe --op shot --fields atmosphere,terrain,instances` 로 키 확인 후 `--dry-run` | 경계: 렌즈·그레이드·후처리 체인은 [post-chain-and-hero-metal.md](post-chain-and-hero-metal.md), 전체 연출 순서는 [00-cinema-playbook.md](00-cinema-playbook.md), 필드 전반은 [../../lookdev.md](../../lookdev.md)가 맡는다. 연기·물은 [../physics/fluid-smoke-and-water.md](../physics/fluid-smoke-and-water.md).

20%(태양 고도, 구름 틈, `aerial_fog` 스케일, 지형 해상도)에 수치를 쓰고, 80%(구름 모양, 식생 배치, 지형 색)는 프리셋과 `seed`에 맡긴다. Three.js의 스카이·구름·지형 레퍼런스는 FormFrame 키로 옮겨 쓰며, 솔버에 없는 것은 해당 절에 한계와 우회를 적는다.

## 1. 태양 고도와 투과색, 그리고 키 라이트 결합
`atmosphere.sun_elevation_deg`는 -5..90, 기본 15(`src/film/atmosphere.rs:87-95`). 태양색은 `sun_transmittance(elev)`(Rayleigh+Mie+오존 슬랜트 경로, 45° 기준 정규화, `src/film/atmosphere.rs:45-66`)로 정해지고 방향은 `(sin az·cos el, sin el, cos az·cos el)`(`:68-77`)이다. 아래 RGB는 같은 식을 옮겨 계산한 값이다(파일 실행 아님).

| 고도 | 투과 RGB | 용도 |
|---|---|---|
| 5° | 0.39 / 0.15 / 0.04 | 지평선 직전. 청색이 하한 0.04까지 눌려 거의 단색 주황 |
| 13° | 0.73 / 0.53 / 0.27 | `cine_epic_exterior` 기본. 골든 백라이트, 림, 고도 낮은 그림자 |
| 15° | 0.78 / 0.60 / 0.35 | 스키마 기본값 |
| 34° | 0.96 / 0.92 / 0.85 | 거의 중성 주광. 그림자가 짧아 지형 입체감이 줄어든다 |
| 60° | 0.92 / 0.94 / 1.00 | 청백. 골든아워 룩과 거리가 멀다 |

12~15°는 긴 그림자와 따뜻한 림, 고도 낮은 해 주변의 밝은 하늘(god rays 재료)을 한꺼번에 준다. 34° 근처는 "낮 장면"이고 지평 헤이즈의 따뜻한 로브가 약해진다.

**결합 규칙**(`src/shot/views.rs:567-587`): `light_keys`가 비어 있고 `atmosphere`가 있으면 키 방향 = `atmo.sun_dir`, 색 = `atmo.sun_color`, 강도 = 2.4로 해가 키를 직접 구동한다. `light_keys`가 하나라도 있으면 이 분기는 건너뛰어(`:585-586`) 해가 키를 구동하지 않으므로 `key_dir`, `key_color`를 직접 맞춰야 한다. 방향은 위 식으로 계산한다(예: 고도 13°, 방위 -145° → `[-0.559, 0.225, -0.798]`). `cine_golden_hour`는 자체 `light_keys`를 싣고(`src/film/look_presets.json:280-292`, key_dir `[-0.65,0.24,-0.72]`, 강도 2.2) `cine_epic_exterior`는 싣지 않는다.

`look_preset`은 최상위 키가 null일 때만 복사된다(`src/film/presets.rs:28-35`). `atmosphere` 한 필드만 바꿔도 프리셋의 `atmosphere` 객체 전체가 대체되므로 `clouds`, `volumetric_scatter` 등을 다시 써야 한다. 반대로 `light_keys`를 추가하면 해→키 결합이 꺼진다는 점이 위와 겹친다.
```json
{"look_preset":"cine_epic_exterior",
 "atmosphere":{"sun_elevation_deg":13,"sun_azimuth_deg":-145,"haze_density":0.00036,"height_fog_density":0.0006,"height_fog_falloff":0.03,"volumetric_scatter":0.55,
   "clouds":{"coverage":0.52,"erosion":0.40,"alto":0.35,"cirrus":0.25,"storm":0.15,"shadow_strength":0.45,"seed":1.7,"speed":0}},
 "light_keys":[{"ambient":[0.11,0.13,0.17],"key_dir":[-0.559,0.225,-0.798],"key_color":[0.73,0.53,0.27],"key_intensity":2.4}]}
```
이 조각은 스키마 키만 확인했고 렌더하지 않았다. 갓레이 원점도 키 라이트 방향에서 오므로(3절) `key_dir`가 하늘의 해와 어긋나면 광선이 엉뚱한 곳에서 뻗는다.

## 2. 공기 원근 헤이즈와 `aerial_fog` 스케일
**대기 헤이즈(`atmosphere`)**: 지오메트리 픽셀마다 `fog_t = 1 - exp(-optical)`, `optical = clamp((haze_density + height_fog_density·exp(-h·falloff))·d, 0, 8)`로 섞는다(`src/gpu/shaders.rs:3264-3267`, 적용 `:3288`). 헤이즈 색은 시선과 해의 수평 방위 일치도 `sa`(0..1)로 `mix((0.60,0.67,0.75), (1.04,0.935,0.78)·sun_color, sa²·0.92)`이다(`:3217-3222`, 하늘 쪽 동일식 `:3062-3067`). 즉 해 반대편은 청회색, 해 쪽은 따뜻한 산란이다. 높이 포그는 **히트 지점 y**에서만 평가되고 광선을 따라 적분되지 않는다(`:3264-3265`).

기본값(`haze 0.00036`, `height_fog 0.0006`, falloff 0.03)에서 지면 높이(y≈0) 지오메트리의 혼합 비율은 아래와 같다(식 계산값).

| 거리 | 100 m | 300 m | 1 km | 3 km | 6 km |
|---|---|---|---|---|---|
| y=0 | 0.09 | 0.25 | 0.62 | 0.94 | 1.00 |
| y=100 m | 0.04 | 0.11 | 0.32 | 0.69 | 0.90 |

고지대 능선은 낮은 땅보다 덜 뿌옇다. 먼 산을 더 가라앉히려면 `haze_density`를 올린다(0..0.05, `atmosphere.rs:98-99`). 먼 산이 "종이 오려낸 듯" 창백해지면 헤이즈가 과한 것이고, 헤이즈를 줄이면 해 근처 밝은 하늘(갓레이 연료)도 같이 줄어든다.

**`aerial_fog`(별도 패스)**: 기본값 4/18/65 m(`near_start`/`mid_dist`/`far_end`), `density 1.4`, `desaturate_mid 0.25`, `desaturate_far 0.65`(`src/film.rs:474-519`). 셰이더는 `u = clamp((d-near)/(far-near),0,1)`이고 `far_end` 너머는 `u=1`이라 색이 `far_color`로 완전히 대체된다(`src/gpu/shaders.rs:2342-2362`). 색은 고정 RGB이고 해 방향에 반응하지 않는다. 인체 스케일 값이므로 km 지형 전체가 단색 판이 된다.

| 상황 | 처방 |
|---|---|
| 외부 와이드, 지형 사용 | `aerial_fog` 생략, 또는 `far_end >= terrain.radius` (`mid_dist`는 `far_end`보다 작아야 하고 `near_start < mid_dist`, `film.rs:496-498`) |
| `cine_storm` | 프리셋이 `shot_defaults.aerial_fog` 5/22/75 m를 싣는다(`look_presets.json:371-384`). 큰 지형과 조합하면 75 m 밖이 전부 판이 된다. 최상위에 `"aerial_fog":false`를 주면 null이 아니라서 복사되지 않는다(`presets.rs:31`, `film.rs:475`) |
| 실내/인체 스케일 컷 | 기본값 그대로 유효 |

둘은 서로 다른 패스(`shaders.rs:2342` vs `:3264`)라 겹치면 이중으로 뿌옇다. 외부는 `atmosphere` 쪽 한 곳에서 거리감을 만든다.

## 3. 볼류메트릭 구름과 갓레이
구름은 샷마다 정적으로 굽는다. `speed 0`(기본)이면 구름 시간 유니폼이 `time·speed = 0`이다(`src/gpu/pipeline/geometry.rs:56`, `post.rs:291`). `speed > 0`은 애니메이션 하늘 경로를 켠다(`geometry.rs:31`), 정지 컷에는 쓰지 않는다. 층 높이는 1200~2600 m(`shaders.rs:3079-3080`), 권운은 9.5 km(`:3123`), 지면 그림자는 구름 밑면 1400 m에 투영한다(`:3227`).

| 키 | 기본 | `cine_epic_exterior` | 비고 |
|---|---|---|---|
| `coverage` | 0.50 | 0.52 | 0..1. 낮출수록 틈이 늘어 갓레이에 유리할 것으로 보나 미측정 |
| `erosion` | 0.40 | 0.40 | 높을수록 가장자리가 갈라진다 |
| `alto` / `cirrus` | 0.30 / 0.22 | 0.35 / 0.25 | 중층 / 고층 권운 |
| `storm` | 0.12 | 0.15 | 구름 어둡게, 하늘 천정색 어둡게, 해 디스크 약화(`:3103`, `:3107`, `:3110`) |
| `shadow_strength` | 0.45 | 0.45 | 지면 차광 `1 - cov·str`, 하한 0.15(`:3233`) |
| `seed` | 1.0 | 1.7 | 틈 위치가 바뀐다. 구름 모양을 못 고르면 시드를 스윕한다 |
| `speed` | 0 | 0 | 0..100 |

이 키들은 모두 0..1 범위 밖이면 오류다(`atmosphere.rs:122-131`).

**갓레이**(`god_rays`): 빛 원점은 `light_pos`가 없으면 키 라이트 방향의 화면 투영이다(`src/gpu/pipeline/post.rs:324-335`). 해와 키가 다르면 광선이 어긋난다. 차폐 계산(`shaders.rs:2176-2191`)은 하늘 픽셀이 `max(luma - 0.35·threshold, 0.18)·sky_boost`, 지오메트리 픽셀은 `luma > 1.5·threshold`일 때만 기여한다. 그래서 `threshold 0.8`(프리셋 값, `look_presets.json:425`)이면 하늘이 luma 약 0.46을 넘어야 바닥값 0.18 위로 올라오고, 지오메트리는 luma 1.2 이상일 때만 광선을 보탠다. 짙은 구름이나 `storm`으로 해 주변 틈을 닫으면 하늘 전체가 0.18 바닥에 붙어 광선 대비가 사라진다. 틈 주변을 밝게 유지하고, 해를 구름 가장자리나 탑 뒤에 걸치는 구도를 쓴다(대비 = 밝은 틈 대 차폐물). 범위: `intensity` 0..4, `decay` 0.75..0.995, `samples` 8..64, `threshold` 0..10(`film.rs:543-548`). 기본 `threshold`는 0.4, 프리셋은 0.8이다(`film.rs:528`, `:537`).

`volumetric_scale`은 0.25..1.0 또는 `"auto"`(`src/shot/frames.rs:113-126`), AGENTS.md 속도 규칙대로 풀 해상도를 유지하고 `0.5`를 쓴다. 단 스키마 설명은 대상을 로컬 라이트 산란과 확장 PostVfx 패스로 적고, `atmosphere.clouds`의 이득은 확인하지 못했다. `"auto"`는 1280×720 이상에서만 0.5다.

## 4. 로그-극좌표 지형
프리셋(`src/environment.rs:30-96`)과 키:

| `preset` | radius | rings×sectors | height | 특징 |
|---|---|---|---|---|
| `valley`(기본, `terrain:true`) | 2000 | 72×96 | 180 | snow_line 145 |
| `alpine` | 2600 | 80×96 | 280 | snow_line 155, ridge 1.9 |
| `canyon` | 2400 | 76×96 | 220 | strata 0.90, 눈 없음 |
| `dunes` | 1800 | 72×96 | 55 | 리플 높이장 |

오버라이드 키: `preset`, `radius`(10..30000), `rings`(12..220), `sectors`(24..256), `height`(0..4000), `flat_radius`(0..2000), `base_y`, `seed`, `ridge_power`(1..4), `strata`(0..1), `snow_line`(0..5000), `ground_color`, `rock_color`, `bake_shadows`(`environment.rs:105-175`). 지형 중심은 액터 경계구의 xz 중심이다(`src/shot/scene.rs:338-343`), `flat_radius` 안은 `base_y` 평지다(`environment.rs:186-188`). 영웅이 y=0에 서 있다고 가정한다(`base_y` 기본 0).

**메시 배치**: 링 반지름은 `r = r_start·ratio^(i/rings)`, `r_start = max(flat_radius,3)·0.35`, `ratio = radius/r_start`(`environment.rs:271-287`). 한 링 간격은 반경의 `ratio^(1/rings)-1`이고 섹터 호는 `2πr/sectors`다. valley 계산값은 링 간격 +9.2%/링, 섹터 호는 300 m에서 19.6 m, 1 km에서 65 m, 2 km에서 131 m이고 링 방향은 1 km에서 약 92 m다. 그래서 1~3 km 중경 언덕은 면 하나가 60~190 m다. 지형 노이즈 파장은 약 200~440 m(`environment.rs:195-205`의 0.0012 스케일 × 1.9, 4.2 워프)라 1 km에서는 파장당 정점이 2~6개 수준이다.

**테라스(층계) 방지**: 높이를 키우면 링 구조가 층계로 드러난다(원본 Three.js 레퍼런스 `terrain-vegetation.md`의 "peak height has a ceiling set by the mesh"와 같은 현상, FormFrame에서 직접 렌더로 확인하지는 못했다). 처방은 둘 중 하나다. `height`를 메시가 감당하는 선에서 낮추거나, `rings:220`, `sectors:256`으로 올려 1 km에서 링 간격 29 m(+2.9%/링), 섹터 호 25 m로 줄인다(valley 계산값, 정점 약 5.6만 개). 가로 줄무늬가 보이면 지오메트리가 아니라 `strata`(재질 wear로 전달, `src/material/procedural.rs:285`)일 수 있으니 `strata`를 낮춰 구분한다.

**`contact_shadows:false`**: 모든 `cine_*` 프리셋이 `contact_shadows: true`다(`look_presets.json:253, 303, 342, 394`). 접촉 그림자는 월드 0.22 m 이하의 짧은 스텝으로 빛 쪽 깊이 차를 찾는다(`src/film.rs:1402-1445`, `step = clamp(8·scale/focal, 0.025, 0.22)/6`). 지형 면의 깊이 계단에서도 걸릴 수 있어 근경 띠가 생긴다는 것이 소스 독해에서 나온 추정이다. 지형 샷은 `"contact_shadows":false`를 명시하고 샷 맵과 `bake_shadows`(정점 색, `environment.rs:222-256`)에 맡긴다.

**망원 렌즈**: 1~3 km 중경 언덕에서 면 하나(약 100 m, 1.5 km 거리)는 각크기 3.8°다. 화각 14°이면 프레임의 약 27%, 40°이면 약 10%(`fov_deg`를 가로 기준으로 보았을 때의 산술, 축은 확인하지 않음). 망원(12~18°)은 면이 그대로 보이므로 먼 산맥은 6~10 km로 밀고 헤이즈로 덮거나, 화각을 넓힌다.

## 5. 식생과 월드 생명 (`instances`)
그룹 키: `model`(필수), `material_overrides`, `wind_sway`(0..2, `environment.rs:450-452`), `crown_shadow`, `cast_shadows`, `transforms[]`, `scatter`(`environment.rs:454-463`, 스키마 `shot_instance_group`). `material_overrides`의 `match`는 소문자 부분 일치이고 `*`, `?` 와일드카드가 된다(`src/material/procedural.rs:227-231`). 프리셋 `foliage`는 Foliage 셰이더, roughness 0.58, sheen 0.15, SSS (0.35, 연녹)다(`procedural.rs:456-465`). 수관 자기 그림자는 `crown_shadow:true`, 바람은 `wind_sway`를 쓴다.

`scatter` 키: `count`(필수, 1..50000), `radius`(기본 40, 0.5..20000), `min_radius`, `center [x,z]`, `seed`, `scale_range`(기본 0.85~1.25), `yaw_random`, `tilt_deg`(0..45), `align_to_terrain`(지형이 있으면 기본 true), `min_slope_deg`/`max_slope_deg`, `min_height`/`max_height`, `tint_lo`/`tint_hi`(`environment.rs:493-547`). 면적 균일 분포(`sqrt`)이고 기본 중심은 영웅 경계구 중심이라(`scene.rs:345-349`) 영웅 위에 나무가 서지 않도록 `min_radius`를 `flat_radius`(기본 10) 이상으로 준다.

**`count` 변경과 시드**: `count`를 늘려도 앞쪽 N개 위치는 그대로다. 난수열은 하나이고 `items.len() < count`일 때까지 같은 순서로 뽑기 때문이다(`environment.rs:549-603`). 반대로 아래 값을 바꾸면 이후 열이 뒤섞인다: `seed`, `tilt_deg`를 0에서 양수로(회전 난수 2개 추가, `:585-594`), `yaw_random:false`(`:584`), 슬로프·높이 필터(필터 탈락은 다음 뽑기를 앞당긴다, `:569-582`). 시도 상한은 `count·6`이라(`:552`) 필터가 엄격하면 오류 없이 `count`보다 적게 깔린다(0개일 때만 실패, `:606`). 먼 인스턴스는 카메라 far를 늘린다(`scene.rs:358-364`).

**렌즈 코앞 식생**: 폴리곤이 그대로 보이므로 지오메트리를 늘리지 말고 먼저 심하게 흐린다. `dof` 키는 `aperture`, `focus_actor`, `focus_bone`, `focus_distance`다. 수치는 측정하지 않았고 `explore` 스윕으로 정한다. 키프레임 가능 여부는 확인하지 않았다. 변동이 필요하면 컷 두 개로 나눈다.

## 6. 실행 가능한 GPU JSON
`hero.glb`(메인이 `make-model`로 만든 것)를 영웅이자 인스턴스 대역(나무 대신)으로 쓴다. 지형은 내장 프리셋이라 추가 파일이 없다. 프리셋의 `atmosphere`, `god_rays`는 그대로 쓴다(최상위에 쓰면 통째로 대체됨).
```json
{"op":"shot","frame":0,"renderer":"gpu","look_preset":"cine_epic_exterior","model":"hero.glb",
 "width":640,"height":272,"volumetric_scale":0.5,"contact_shadows":false,
 "terrain":{"preset":"valley","radius":2400,"rings":160,"sectors":192,"height":160,"flat_radius":14,"seed":2},
 "camera":{"shot_size":"wide"},
 "instances":[{"model":"hero.glb","crown_shadow":true,"wind_sway":0.6,"cast_shadows":true,
   "material_overrides":[{"match":"*","preset":"foliage"}],
   "scatter":{"count":60,"radius":260,"min_radius":24,"seed":3,"scale_range":[0.4,0.9],"align_to_terrain":true,"max_slope_deg":28,"tint_lo":[0.9,1.0,0.8],"tint_hi":[1.1,1.1,0.9]}}],
 "output":"out/w4_world.png"}
```
키는 모두 `tool describe --op shot` 스키마(`shot_terrain`, `shot_instance_group`, `material_override`)에서 확인했다. 렌더는 하지 않았다. 카메라는 `shot_size:"wide"` 자동 프레임이라 해와의 상대 각도는 영웅 방향에 따라 달라진다. 백라이트가 필요하면 `camera.yaw_deg`를 조정한다.

복합 씬(지형·하늘 + 인물 + VFX)은 `scene.json`을 고치지 않고 요소별로 셀만 패치로 뽑아 한 번에 합친다(Fork-Join, 패치는 `--out-patch`가 만든 `{"params","scope"}` 파일만 받는다):
`formframe explore <축> --standalone --scope sky --json scene.json`(스윕, 시트) → 같은 명령에 `--pick-cell N --out-patch a.json`(렌더 없이 셀 패치. 같은 `--scope` 스윕이 먼저 없으면 "no explore cell" 오류). 요소마다 `--scope`·패치 이름만 바꿔 b.json → `formframe shot --standalone --scope join --override a.json,b.json,output=join.png --json scene.json`(기존 출력은 덮어쓰지 않으므로 새 `output=`). 결과의 `merge_conflicts`(두 패치가 같은 키를 고침)만 확인한다.

> 검증: 2026-12-10, `26cdde5`, `submit --standalone --renderer gpu`, 절차적 테스트 `hero.glb`. 위 월드 블록 640×272: gpu(폴백 없음), 지형·구름·박무가 그려짐, `encoder` png, fg 0.044 warn(박무 속 주인공. 엔진 hint `rim_light 1.0..2.0`), 클리핑 0%, 평균 RGB 96/92/82, `probe` ok, 1.31 s. 수정 1건: `"frame": 0` 누락으로 MP4가 `.png`로 저장되던 것을 고침. `contact_shadows` 계단 띠, 망원 패싯, `scatter.count` 순서 보존은 렌더로 확인하지 않음(본문 표기대로).
