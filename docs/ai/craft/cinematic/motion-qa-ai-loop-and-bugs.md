# 모션 QA·AI 레퍼런스 루프·버그 도감: 숫자 말고 프레임을 본다

> 룩 라운드 검수와 모션 전용 결함 | op: `shot`(`format: "png_seq"`), `batch`, `compare`, `motion-sheet`, `explore` | 선행 무렌더 게이트: `visual_readability`, `framing-qa`, `--dry-run` | 경계: 이미지 생성 모델은 FormFrame 밖이다(해당 key 없음). 조립 지침은 [00-cinema-playbook.md](00-cinema-playbook.md), 포스트 체인은 [post-chain-and-hero-metal.md](post-chain-and-hero-metal.md), 카메라는 [camera-and-trailer-direction.md](camera-and-trailer-direction.md), 하늘·지형은 [sky-atmosphere-and-world.md](sky-atmosphere-and-world.md).

핵심 20/80: 정지 프레임 한 장에서는 안 보이고 **연속 프레임 사이에서만** 보이는 결함(모션블러 유령·번쩍임·샤임머·컷 번짐)이 완성도를 가른다. `visual_readability`의 숫자는 힌트일 뿐 합격 증명이 아니다. 숫자가 통과해도 인접 프레임과 크롭을 직접 열어 본다. 수치를 하나씩 찍어 보며 콜드 렌더를 반복하는 대신 `explore`로 한 번에 스윕한다.

## 1. 보기 전에 주장하지 않는다 + 버전 불변

| 규칙 | FormFrame 수단 | 근거 |
|---|---|---|
| 숫자만 믿지 않는다. `result.visual_readability`(`status`, `highlight_clipping_pct`, `figure_ground_contrast`, `warnings`)는 1차 필터이고, 합격은 프레임·크롭을 열어 확인한다 | `shot` 결과 필드. 처방 표는 [../../vfx/diagnosis.md](../../vfx/diagnosis.md) | diagnosis.md 하단 연계 확인 |
| 라운드마다 새 버전. 승인된 이전 산출물은 덮지 않는다 | `batch` `actions[].name` + `actions[].version`(둘 다 required). 산출 폴더는 `root_dir/<name>/<version>/` | `src/batch.rs:448-449` |
| 같은 버전에 입력(JSON)이 바뀌면 거부된다 | 오류 `input changed; select a new version` → `version: "v2"`로 올린다 | `src/batch.rs:804-811` |
| 버전·스텝 이름은 영문자·숫자·`_`·`-`만 | 위반 시 실패 | `src/batch.rs:27` |
| 중복 `action/version`은 거부 | 같은 name+version 두 번 금지 | `src/batch.rs:268-271` |
| 정지 프레임·`png_seq` 스텝은 ffmpeg 없이 batch에서 돈다(오디오·배경 이미지·트레일 텍스처 없을 때) | 룩 라운드는 `png_seq`/`frame`으로 돌린다 | `src/batch.rs:171-176` |
| 같은 카메라·같은 프레임으로 전후를 쌓는다 | 아래 `compare` 설명 | 아래 |

### `compare`가 실제로 하는 일(정직한 설명)

`tool describe --op compare` 기준 필수 key는 `op`, `model`, `clips`, `output`이다. `clips[]`는 한 열 한 클립이다. 항목은 문자열/`{clip}`(GLB 클립 열) 또는 `{video, label, ...}`(기존 MP4 열) 중 하나이고 둘을 섞은 항목은 거부된다(`src/render.rs:1013`). 1~16열, `size`는 짝수(`src/render.rs:1000-1001`). 출력 폭은 `size × 열 수`, 높이는 `2 × size`다(`src/render.rs:1003-1004`, 높이는 같은 함수의 `dimensions(width, 2 * s)` 호출 근거). 결과 필드는 `frames`, `fps`, `width`, `height`(+`rendered_frames`, `replay_bytes`, `encoder`)뿐이다.

- 즉 `compare`는 **모션 클립·MP4를 열로 나란히 놓는 비교 영상**이다. 같은 프레임의 PNG 두 장을 위아래로 쌓아 주는 연산이 아니고, 픽셀 차 지표도 내놓지 않는다(`diff`/`shape-diff`와 다르다).
- 룩 전후 비교가 필요하면 두 버전을 `format: "mp4"`로 렌더해 `clips: [{"video":"...v1.mp4","label":"v1"},{"video":"...v2.mp4","label":"v2"}]`로 나란히 본다. 정지 비교는 같은 `camera_keys`/`frame`으로 두 버전 PNG를 뽑아 직접 연다.
- 미검증: `video` 열이 높이 `2 × size` 안에서 어떻게 배치되는지(상하 패딩 등)는 실행해 보지 않았다. 5절 (b)는 Phase 2 실측 항목이다.

## 2. 단계별 모션 QA: `png_seq` + 인접 프레임 + `explore`

모션블러는 카메라가 움직일 때만 작동하고 정지·고정 카메라에서는 변화가 0이다. 그래서 정지 `frame` 한 장으로는 잡히지 않는다. 컷 프레임에서는 블러 이력이 리셋된다(`is_camera_cut`, `src/shot.rs:3767-3775`: ortho 전환, 시선 뒷벡터 dot < 0.85(≈31.8°), 또는 시점 이동 > max(2.5 × scene_radius, 8 m)).

| 항목 | 값 | 근거 |
|---|---|---|
| 시퀀스 출력 | `format: "png_seq"` + `output`이 **디렉터리**. 이미 있는 디렉터리면 새 디렉터리 판정이 달라지므로 새 이름을 쓴다 | `src/shot/output_plan.rs:25`, `:51`(`new_dir`) |
| 파일명 | `<pass>_<f:04>.png`. 기본 패스는 `rgb`이므로 `rgb_0005.png`, `rgb_0006.png`, `rgb_0007.png`. 번호는 `start_frame` 기준 절대 프레임 | `src/shot/frames.rs:629`, `src/shot.rs:3202-3207` |
| 배치 안에서의 위치 | `shot` 스텝 id가 `X`면 `<root>/<name>/<version>/sheets/X/` | `src/shot.rs:3178-3182` |
| MP4가 메모리 한도를 넘을 때 | 오류가 `use png_seq or reduce dimensions`를 안내 | `src/shot/output_plan.rs:42` |

### 모션에서만 보이는 결함: 어느 프레임 쌍을 보는가

| 결함 | 어떻게 보이나 | 보는 곳 | 처방 |
|---|---|---|---|
| 모션블러 유령/후광 | 이동하는 물체 가장자리가 배경으로 번져 이중 윤곽 | 이동이 가장 빠른 구간의 인접 3장 `rgb_0005~0007` | `lens.motion_blur` `shutter`/`max_px` 하향(전체 `lens` 재기술, 4절) |
| 스침각 금속 번쩍임 | 실루엣 가장자리 반짝이는 띠가 프레임마다 점멸 | 같은 위치 크롭을 연속 3~5장 | `material_overrides` `preset: "hero_metal"` 또는 `glint_cap` |
| 식생 샤임머 | 잎·풀 가장자리가 프레임마다 다른 모양 | 지면 크롭, 인접 2장 차이 | 인스턴스 `wind_sway` 하향, `scatter` 밀도 정리 |
| 컷 번짐 | 컷 직후 첫 프레임에 이전 샷 번짐 | 컷 직전·직후 | 컷은 `is_camera_cut` 조건(≈32° 이상 회전 또는 큰 이동)을 만족하게 두거나 `edit` 컷으로 분리([camera-and-trailer-direction.md](camera-and-trailer-direction.md)) |
| 지평선·그림자 점프 | 프레임 사이 조명 갑작스런 변화 | 프레임별 평균 밝기 | 컷 외 구간에서 `light_keys` 급변 금지 |

프레임별 평균 밝기 스캔은 FormFrame에 내장 op가 없다. 저해상도 `png_seq`를 뽑은 뒤 이미지 도구로 프레임별 평균 RGB를 직접 계산해 단차를 찾는다(원본 Three.js 문서의 "0.2초 간격 평균 RGB 스캔"에 해당하는 대체 수단).

### `explore`로 knob 추측을 끝낸다

규칙은 [AGENTS.md](../../../../AGENTS.md)와 같다: 수치를 하나씩 바꿔 콜드 렌더를 2회 이상 반복하지 않는다. 조정할 축을 알면 첫 턴에 `formframe explore --auto-start point_lights.0.intensity,bloom.intensity --json scene.json`(= `shot --explore <축[,축]>`)로 3×3을 연다. 축은 최대 2개이고 축마다 3값이다(`src/explore.rs:130`, `:145`). 셀은 1-based 행 우선이고 `hint_cell`은 **강제가 아니라 계기판**이다(`src/explore.rs:17`). 셀 채택은 `--pick-cell N --out-patch`로 렌더 없이 조각만 내보낸다. 구조를 바꿔도 수렴이 안 되면 숫자를 쪼개지 말고 조명·구도·셰이더를 과감히 바꾼다. `SubJndLocked`(1/255 미만)가 나오면 이미 수렴한 것이니 미세 조정을 멈춘다. 확정은 `--final`, 결정론 반복은 `--no-autotune`.

`motion-sheet`는 다른 도구다. 모션 **궤적·잔상(onion-skin)·무게중심·경고**를 CPU 2×2 시트로 그리는 애니메이션 진단이며(`model`, `output` required; `clip`, `bones`, `onion_frames`, `start_frame`, `end_frame`), 카메라 모션블러·셰이딩 결함을 보는 도구가 아니다. 캐릭터·비행체 포즈 동선이 어색할 때만 쓴다.

## 3. AI 레퍼런스 아트디렉터 루프 (FormFrame 적응)

이미지 생성 모델이 "실사 영화 스틸이라면 어떻게 보이는가"를 알려 주는 아트디렉터 역할을 한다. **이미지 생성·I2I는 FormFrame 밖의 작업이다.** FormFrame에는 이를 부르는 key나 op가 없다. FormFrame이 맡는 것은 키프레임 렌더와, 차이 목록을 key로 옮겨 다시 렌더하는 일뿐이다.

1. 현재 룩의 **21:9 키프레임 4~5장**을 `frame`으로 렌더한다(광각, 추격, 영웅 로우앵글, 영웅 역광, 피날레). 예: `width: 1920, height: 818`(속도가 필요하면 640×272).
2. 외부 이미지 모델(FormFrame 밖)에 같은 구도를 유지하고 재질·대기·광학만 바꾸라고 I2I를 두 변형으로 돌린다. 프롬프트 요지: "실시간 3D 렌더를 실사 영화 스틸로, 구도·카메라·지평선·배치는 그대로, CG 느낌 대신 실제 재질·대기·광학, 21:9, 텍스트·인물 없음". 모델이 거부하는 프레임은 건너뛴다.
3. 렌더 | 변형 A | 변형 B를 쌓아 **차이 목록**을 쓴다.
4. 차이 하나하나를 아래 표처럼 key로 옮기고 새 `version`으로 다시 렌더한다.

| 차이(레퍼런스 vs 렌더) | 옮길 FormFrame key | 비고 |
|---|---|---|
| 전체가 한 톤 세피아 vs 레퍼런스는 따뜻한 빛·차가운 그림자 | `lens.grade` `split_tone`, `warm_highlights`, `cool_shadows`, `shadow_strength`; `atmosphere.haze_density`, `sun_elevation_deg` | 4절 "전역 세피아" 행 |
| 종이 같은 산 vs 대기원근법 | 지형 `terrain`(`preset`, `ridge_power`, `strata`, `snow_line`, `rock_color`), `aerial_fog` `far_end`≥ 지형 반경 | km 지형에 기본 4/18/65 m는 단색판이 된다 |
| 납작한 구름 vs 윗면 밝고 밑면 어두운 덩어리 | `atmosphere.clouds` `coverage`, `erosion`, `shadow_strength`, `storm`; `sun_elevation_deg` | 구름 가이드는 [sky-atmosphere-and-world.md](sky-atmosphere-and-world.md) |
| 깨끗한 금속 vs 풍화·녹 번짐 | `material_overrides` `preset: "hero_metal"`(`wear`, `glint_cap`) | [post-chain-and-hero-metal.md](post-chain-and-hero-metal.md) |
| 렌즈 광학(헤일레이션, 스트릭, 비네팅) | `lens`(전체 재기술), `bloom`, `vignette`, `grain` | 부분 override 함정은 4절 |
| 땅이 비었다 | `instances[].scatter` | 개수를 바꾸면 배치가 통째로 바뀐다(4절) |

디자인 선택(캐릭터·비행체 여러 안을 정지 이미지로 받아 고객이 고르고 지오메트리를 맞추는 일)도 같은 방식이지만 이 역시 FormFrame 밖이다. 이 카드는 그 결과를 `make-model`/`model`로 옮기는 단계부터 다룬다.

## 4. 통합 시네마틱 버그 도감 (증상 → 원인 → 처방)

원본 Three.js 카탈로그의 항목을 FormFrame key로 번역하고 FormFrame 고유 함정을 더했다. Three.js/WebGL 고유 항목(`patch()` 안개 청크, A2C 잎, Playwright 스크린샷 타임아웃 등)은 FormFrame에 해당 key가 없어 뺐다.

| 증상 | 원인 | 처방 (실제 key) |
|---|---|---|
| 화면이 밋밋하고 영화 같지 않다(맨 `cinematic_agx`) | `cinematic_agx`는 agx 톤맵과 기본 조명뿐이고 `lens`·`grade`·`grain`이 없다(`src/film/look_presets.json:18-35`) | `look_preset: "cine_golden_hour"` 등 `cine_*` 계열에서 시작한다. 모든 `cine_*`가 `contact_shadows: true`, `floor: false` |
| 이미지 전체가 한 톤 세피아 | 따뜻한 룩 + 따뜻한 헤이즈 + 따뜻한 먼지가 전역에 겹침 | `lens.grade`로 하이라이트만 따뜻하게(`warm_highlights`), 그림자는 차갑게(`cool_shadows`), `shadow_strength`·`saturation` 조절. 헤이즈는 태양 반대쪽 청회색 |
| `lens`에 `motion_blur`만 넣었더니 헐레이션·스트릭·그레이드가 사라짐 | 프리셋은 job 최상위 key가 null일 때만 key 단위로 복사하며 딥 머지가 없다(`src/film/presets.rs:29-35`, 호출 `src/film.rs:179`). `lens`를 직접 쓰면 프리셋 `lens` 전체가 대체됨. `bloom`·`grain`·`vignette`·`atmosphere`·`god_rays`·`light_keys`도 동일 | 중첩 그룹을 덮어쓸 때는 **그룹 전체를 다시 적는다**([post-chain-and-hero-metal.md](post-chain-and-hero-metal.md)) |
| 산이 창백한 종이판 같다 | 원경 헤이즈 과다 + 음영 대비 부족 | `terrain` `ridge_power`/`strata`/`snow_line`/`rock_color`, 헤이즈 하향 |
| 지형 전체가 한 색판이 된다(`aerial_fog`) | 기본 `near_start 4`/`mid_dist 18`/`far_end 65` m는 사람 크기 기준(`src/film.rs:474-519`) | 외부 풍경에서는 `aerial_fog`를 빼거나 `far_end`를 `terrain.radius` 이상으로 둔다 |
| 지형 계단식 띠(`contact_shadows`) | 접촉 그림자가 지형 메시 높이 해상도와 겹쳐 띠로 보임. 미검증: 원인 코드를 읽지 않았다 | `contact_shadows: false`로 대조해 확인한 뒤 판단. 지형이 큰 샷은 `terrain.bake_shadows` 쪽을 검토 |
| 가까운 하이라이트에 부드러운 점들이 흩뿌려진다 | 작은 글린트의 렌즈 고스트 | 원천에서 캡: `material_overrides`의 `glint_cap` 또는 `preset: "hero_metal"`(`glint_cap` 3.2, `src/material/procedural.rs:446-455`). 고스트 자체는 `lens.anamorphic_ghosts` 하향 |
| 스침각 금속 가장자리 반짝임·유령 잔점 | 서브픽셀 띠에서 스페큘러·하늘 반사가 폭발 | `preset: "hero_metal"`(소프트 니, `src/material.rs:965-967`). 그래도 남으면 `glint_cap` 낮춤 |
| 이동 물체 둘레 후광·이중 윤곽, 하늘로 번지는 색띠 | 모션블러가 전경을 배경으로 모음 | `lens.motion_blur`의 `shutter`·`max_px` 하향(그룹 전체 재기술). 컷 경계에서는 이력이 리셋된다(`src/shot.rs:3767-3775`) |
| 컷 직후 이전 샷이 번진다 | 컷이 `is_camera_cut` 조건에 안 걸려 이력이 이어짐(시선 변화 < 약 32°·이동 < max(2.5 × radius, 8 m)) | 컷은 큰 시선 변화로 두거나 샷을 둘로 나눠 `edit`로 잇는다 |
| 볼류메트릭·플룸·재진입 연기가 8~12 m 경계에서 잘린 듯 보인다 | 좁은 경계구에서 밀도를 하드 컷 | 경계 전에 1% 미만으로 점근 감쇠시킨다([addins/cosmos-astrophysics.md](../addins/cosmos-astrophysics.md)) |
| Max-Q 충격이 원뿔 3개로 겹쳐 보인다 / 핫 스테이징이 고정 방사 막대 60개 | 형태를 하드코딩 | 연속 후류(wake)와 노이즈 이류(advection)로 잇는다(위 카드와 동일 근거) |
| 구름이 칼로 자른 벽 / 오려 붙인 조각 | 구름 커버리지 가장자리가 반듯함, 침식 과다 | `atmosphere.clouds` `erosion` 0.40 근처, `coverage`로 덩어리 병합([sky-atmosphere-and-world.md](sky-atmosphere-and-world.md)) |
| God rays가 "개선" 후 사라짐 | 태양 쪽 하늘이 어두워지거나 새 층이 틈을 덮음 | 해당 샷에서 태양 쪽 밝은 하늘 복구, `god_rays.intensity`·`threshold`·`samples` 재점검 |
| 새 구름층이 하늘을 흰 담요로 만든다 | `coverage`·밀도 과다 | `coverage` 하향, `alto`·`cirrus`로 얇게 |
| 나무가 "잎 더" 하자 앙상해졌다 | 개수가 생성기 난수열을 바꿈 | `scatter.count`를 바꾸면 배치가 통째로 바뀐다. 개수 대신 `scatter`의 `min_height`/`max_slope_deg` 같은 문턱을 조정하고, 바꿨으면 같은 `seed`로 전후를 비교한다(`src/environment.rs:382-560`) |
| 가까운 식생이 각져 보인다 | 렌즈 가까이 저폴리 가지 | `dof`(`aperture`, `focus_distance`)나 `lens.dof_anamorphic`·`edge_blur`로 그 샷만 강하게 디포커스 |
| 카메라가 피사체를 로봇처럼 고정 추적한다 | 피사체에 락온된 카메라 | 랜드마크 정렬 구도로 바꾼다([camera-and-trailer-direction.md](camera-and-trailer-direction.md)) |
| 같은 샷이 루프마다 다르게 보인다 | 카메라가 월드 시계 이력에 의존 | 고정 좌표 대신 피사체·랜드마크에서 카메라를 유도(`camera_keys`의 `target`) |
| HEVC를 그대로 이어 붙이니 프레임이 뒤로 점프한다 | B-프레임 타임스탬프 손실 | 기본 `codec: "h264"`로 청크를 MP4로 인코딩하거나, `format: "png_seq"` 마스터를 두고 인코딩은 `edit`/ffmpeg로 한다 |
| 스틸 `output: "x.png"`인데 파일이 PNG가 아니고 MP4(`ftyp`)다 | `shot`에 `frame`이 없으면 영상 경로로 렌더하고 확장자를 보지 않는다(2026-12-10 실측: 응답 `encoder: "h264_mf"`) | 스틸은 항상 `"frame": 0`을 넣고 응답 `encoder`가 `"png"`인지 본다 |
| 의도치 않은 화이트아웃·실루엣 묻힘 | `bloom`·`add` 겹침 | [../../vfx/diagnosis.md](../../vfx/diagnosis.md) 표 |

효과가 "아무 일도 안 할 때"는 숫자를 만지기 전에 원인을 분리한다. FormFrame에서는 `passes`(`rgb` 외 패스)로 마스크를 직접 열어 보고, 파이프라인 연계는 [../../pipeline.md](../../pipeline.md)를 따른다.

## 5. 실행 가능한 JSON

작은 해상도(≤ 640×272)와 ≤ 12프레임. `hero.glb`는 `make-model`로 만든 플레이스홀더이고, 출력은 `out/` 아래 새 경로를 쓴다. 키는 `tool describe --op shot`/`batch`/`compare` 스키마에 있는 것만 썼다.

(a) 카메라가 움직이는 `png_seq`. `camera_keys`로 카메라를 움직여 모션블러를 활성화한다. 프리셋의 `lens`를 건드리지 않는다.

```json
{
  "op": "shot",
  "model": "hero.glb",
  "look_preset": "cine_golden_hour",
  "format": "png_seq",
  "output": "out/w5_seq",
  "start_frame": 0,
  "end_frame": 11,
  "fps": 12,
  "width": 640,
  "height": 272,
  "camera_keys": [
    { "frame": 0, "yaw_deg": -35, "pitch_deg": 8, "distance": 5.0, "fov_deg": 36, "curve": "ease_in_out" },
    { "frame": 11, "yaw_deg": 25, "pitch_deg": 12, "distance": 4.2, "fov_deg": 36 }
  ],
  "material_overrides": [
    { "match": "*", "preset": "hero_metal" }
  ]
}
```

산출 확인: `out/w5_seq/rgb_0000.png` ~ `rgb_0011.png`. `rgb_0005~0007`에서 가장자리 번짐·번쩍임을 본다. (`match`는 소문자화한 글로브 패턴이며 `*`·`?`를 지원한다: `src/material/procedural.rs:212`, 테스트 `:1769`. 실제 메시 이름이 있으면 그 이름을 쓴다.)

(b) 룩 라운드를 `batch`로 돌려 버전을 보존한다. v1을 승인한 뒤 v2는 `lens`를 **전체 재기술**한다.

```json
{
  "op": "batch",
  "root_dir": "out/w5_batch",
  "actions": [
    {
      "name": "look",
      "version": "v1",
      "steps": [
        {
          "id": "seq", "op": "shot", "model": "hero.glb",
          "look_preset": "cine_golden_hour",
          "format": "png_seq", "start_frame": 0, "end_frame": 11, "fps": 12,
          "width": 640, "height": 272,
          "camera_keys": [
            { "frame": 0, "yaw_deg": -35, "pitch_deg": 8, "distance": 5.0, "fov_deg": 36 },
            { "frame": 11, "yaw_deg": 25, "pitch_deg": 12, "distance": 4.2, "fov_deg": 36 }
          ]
        }
      ]
    },
    {
      "name": "look",
      "version": "v2",
      "steps": [
        {
          "id": "seq", "op": "shot", "model": "hero.glb",
          "look_preset": "cine_golden_hour",
          "lens": {
            "motion_blur": { "shutter": 0.6, "samples": 16, "max_px": 32 },
            "halation": 0.085, "distortion": 0.065,
            "anamorphic_streaks": 0.085, "anamorphic_ghosts": 0.014,
            "dof_anamorphic": 0.6, "edge_blur": 8.5,
            "grade": {
              "split_tone": true,
              "warm_highlights": [1.045, 1.0, 0.91], "cool_shadows": [0.9, 0.985, 1.1],
              "shadow_strength": 0.65, "black_lift": 0.01, "contrast": 0.5, "saturation": 1.1
            }
          },
          "format": "png_seq", "start_frame": 0, "end_frame": 11, "fps": 12,
          "width": 640, "height": 272,
          "camera_keys": [
            { "frame": 0, "yaw_deg": -35, "pitch_deg": 8, "distance": 5.0, "fov_deg": 36 },
            { "frame": 11, "yaw_deg": 25, "pitch_deg": 12, "distance": 4.2, "fov_deg": 36 }
          ]
        }
      ]
    }
  ],
  "dry_run": true
}
```

`dry_run: true`로 먼저 검증하고, 렌더하려면 지운다. 산출은 `out/w5_batch/look/v1/sheets/seq/`와 `.../v2/sheets/seq/`에 각각 `rgb_0000.png`부터 생긴다(`src/shot.rs:3178-3182`). `lens.grade` 값은 `cine_golden_hour` 프리셋 값(`src/film/look_presets.json:245-294`)과 같고 `motion_blur`만 `shutter 0.6`, `max_px 32`로 바꿨다.

(c) 두 버전을 열로 나란히 보는 `compare`(MP4 열 방식, 각 버전을 `format: "mp4"`로 렌더해 둔 경우):

```json
{
  "op": "compare",
  "model": "hero.glb",
  "size": 320,
  "output": "out/w5_compare.mp4",
  "clips": [
    { "video": "out/w5_v1.mp4", "label": "v1" },
    { "video": "out/w5_v2.mp4", "label": "v2" }
  ]
}
```

위 (c)의 입력 MP4(`out/w5_v1.mp4`, `out/w5_v2.mp4`)는 (b)와 같은 샷을 `format: "mp4"`(`output` 확장자 `.mp4`)로 따로 렌더해야 존재한다. 2026-12-10 검증은 5 s 테스트 MP4 두 개로 (c)를 실제 실행했다(아래 검증 줄).

## 6. 체크리스트

1. 정지 프레임을 승인하기 전에 카메라가 움직이는 `png_seq` 12프레임 이하로 모션 결함부터 본다.
2. 결함이 보이면 인접 3장과 크롭을 직접 연다. `visual_readability` 숫자만으로 닫지 않는다.
3. 조정 축을 알면 `explore`로 3×3 스윕. 수치 하나씩 두 번 렌더하지 않는다.
4. `lens` 같은 중첩 그룹을 덮을 때는 프리셋 그룹을 전부 다시 적는다.
5. 라운드는 `batch`의 새 `version`으로. 승인본을 덮지 않는다.
6. AI 레퍼런스는 FormFrame 밖에서 만들고, 차이 목록만 key로 번역해 들여온다.

> 검증: 2026-12-10, `26cdde5`, `submit --standalone --renderer gpu`. (a) `png_seq` 12장: gpu(폴백 없음), 파일명 `rgb_0000..0011.png` 확인, fg 0.151(최소 0.091, frame 7) warn, 인접 프레임 평균 luma 단차 최대 0.38/255(5→6). (b) `batch --dry-run`: `look` v1·v2 두 버전이 `out/w5_batch/look/v1|v2/sheets/seq`로 따로 계획됨(실렌더 안 함). (c) `compare` 2클립(5 s 테스트 MP4): 449프레임, mpeg4. 새 버그 행 1건(스틸 `frame` 누락 → MP4)은 이 검증에서 찾았다.
