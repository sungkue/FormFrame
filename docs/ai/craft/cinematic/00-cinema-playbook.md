# 시네마 마스터 플레이북: 룩 브리프 먼저, 포스트 체인은 첫날, 모션은 스텝 시퀀스로
> 영상·트레일러·외경·우주선 비행 컷 전체의 필수 진입 카드 | op: `shot`, `batch`, `edit`, `beat-detect`, `framing-qa`, `compare` | 선행 무렌더 게이트: `tool describe --op shot`로 키 확인, `batch --dry-run --json` | 경계: 세부 수치는 형제 카드 4장이 맡고 여기서는 순서·원칙·기본값·라우팅만 둔다. 모델링·리깅·모션 캡처 카드는 `../INDEX.md`.

## 1. 시네마 전용 원칙
- 영상, 트레일러, 외경(exterior), 우주선 비행 작업은 이 플레이북과 형제 카드 4장만 쓴다. 옛 시네마 카드 4장(카메라·컷·조명·월드)은 삭제됐다.
- 이런 영상 작업에서 `cinematic_agx`나 `studio_pbr` 단독 시작은 금지다. 둘 다 `lens`/`grade`/`grain`이 없는 뷰포트 룩이다(`src/film/look_presets.json:2`, `:18`). 시작점은 아래 넷 중 하나다.

| `look_preset` | 위치 | 용도 | 톤맵 |
|---|---|---|---|
| `cine_golden_hour` | `src/film/look_presets.json:245` | 기본 시네마 룩, 자체 `light_keys` 포함 | hable |
| `cine_anamorphic` | `:295` | 야간·사이버·누아르, 스트릭 0.14 | hable |
| `cine_storm` | `:334` | 슬레이트 청록 그림자, `aerial_fog` 동봉 | agx |
| `cine_epic_exterior` | `:386` | 골든아워 + `atmosphere`(태양 13°) + 구름 + `god_rays`, `light_keys` 없음 | hable |

- `cinematic_agx`는 시네마가 아닌 룩데브(모델 점검, 비교 시트)에서는 그대로 유효한 프리셋이다. 금지는 영상·트레일러·외경 작업에만 걸린다.
- 모든 `cine_*`는 `contact_shadows: true`, `floor: false`를 켠다. 외경에서는 `terrain`이 바닥을 대신한다.
- **프리셋 병합 함정**: `apply_look_preset`은 프리셋의 최상위 키를 작업 JSON의 같은 키가 비어 있을 때만 통째로 복사한다(`src/film/presets.rs:13-36`). 깊은 병합이 없다. `"look_preset":"cine_golden_hour","lens":{"motion_blur":{...}}`로 쓰면 프리셋 `lens` 전체가 사라져 `halation`/`streaks`/`ghosts`/`distortion`/`dof_anamorphic`/`edge_blur`/`grade`가 조용히 빠진다. `bloom`, `grain`, `vignette`, `atmosphere`, `god_rays`, `light_keys`도 같다. 중첩 그룹 하나라도 덮어쓰면 그 그룹을 통째로 다시 적는다.

## 2. 에이전트 10계명 (FormFrame 판)
1. **보고 나서 말한다.** 변경마다 저해상도(640×272)나 스텝 시퀀스를 렌더해 눈으로 확인한다. 숫자 게이트(`framing-qa`, `score`)는 먼저 돌리되 최종 판정은 이미지다.
2. **버전은 불변이다.** 위험한 수정 전에 파일을 덮어쓰지 않는다. 기존 출력은 오류로 보호되므로(AGENTS.md 철칙 5) `batch`의 새 `version: "vN"`이나 새 `output` 이름(`out/shot_v2.png`)으로 낸다. 승인받은 버전이 다음 라운드의 기준이다.
3. **Before/After를 같은 조건으로 낸다.** 같은 `frame`, 같은 `camera_keys`, 같은 `renderer`로 두 `output`만 다르게 렌더해 나란히 본다. `op: "compare"`는 `model`과 `clips`(모션 클립)를 비교하는 op라 룩 A/B 스틸용이 아니다. 스틸 두 장을 한 장으로 쌓는 키는 확인하지 못했다.
4. **질문은 길이·화면비·음악 셋만 한다.** 나머지는 시작하고, 5~8줄 룩 브리프와 첫 프레임을 같이 보낸다.
5. **룩은 폴리곤이 아니라 포스트와 빛에 산다.** 풀 포스트 체인(`look_preset`)을 첫날부터 켠다. 영웅 메시를 깎는 시간은 그 뒤다.
6. **모든 움직임은 시간 `T`(프레임)의 순수 함수다.** 프레임 → 상태로만 결정한다. 키는 `camera_keys`/`light_keys`/`time_scale_keys`, 랜덤은 `seed`를 쓴다. 최상위 `seed`는 없고 `atmosphere.clouds.seed`, `instances[].scatter.seed`, `handheld_drift.seed`, `terrain.seed`처럼 그룹 안에 있다. 같은 JSON은 같은 프레임을 낸다.
7. **모션에서만 보이는 버그는 `format: "png_seq"`로 본다.** 모션 블러 잔상, 잎 깜빡임, 컷 번짐은 정지 프레임에 없다(`src/shot.rs:3180`). 인접 3프레임 이상을 `start_frame`/`end_frame`으로 뽑아 비교한다.
8. **보고는 사용자 언어로, 화면 글자와 코드는 영어로** 한다.
9. **출력 전에 JSON 키를 `tool describe`와 대조한다.** 스키마는 `additionalProperties:false`라 오타 키는 오류가 되거나 조용히 무시된다. 값 스윕 전에 `batch --dry-run --json`을 먼저 돌린다.
10. **최종 영상은 사용자에게 보여 확인받는다.** 공유·배포 전에 확인한다.

## 3. 제작 순서 7단계
| 단계 | 할 일 | op / 키 | 형제 카드 |
|---|---|---|---|
| 1 Look Brief | 5~8줄 브리프(아래 4절) | `look_preset`, `width`, `height`, `atmosphere.sun_elevation_deg` | 이 카드 |
| 2 Full Post-Chain | 프리셋 선택 후 `lens`/`grade`/`bloom`/`grain` 병합 함정 점검 | `look_preset`, `lens`, `tonemap_mode`, `material_overrides[].preset: "hero_metal"` | `post-chain-and-hero-metal.md` |
| 3 Hero Camera blocking | 샷 사이즈, 화면 이동, 돌리 줌, 핸드헬드 | `camera_keys`(`shot_size`, `fov_deg`, `screen_offset`, `curve`), `handheld_drift`, `dof` | `camera-and-trailer-direction.md` |
| 4 레퍼런스 대조 | 해, 헤이즈, 팔레트, 구도를 레퍼런스와 맞춘다 | `atmosphere`, `god_rays`, `terrain`, `background` | `sky-atmosphere-and-world.md` |
| 5 (선택) AI 레퍼런스 루프 | 키프레임 4~5장을 이미지 모델에 보내 차이를 JSON 노브로 환원 | `atmosphere`, `lens.grade`, `material_overrides`, `camera_keys` | `motion-qa-ai-loop-and-bugs.md` |
| 6 샷과 사운드 | 샷 렌더, 비트 검출, 컷 조립 | `beat-detect`, `framing-qa`, `edit`(`clips`, `audio_tracks`, `transition`) | `camera-and-trailer-direction.md` |
| 7 모션 QA와 `explore` | 스텝 시퀀스, 깜빡임·컷 번짐 확인, 값 스윕 | `format: "png_seq"`, `lens.motion_blur`, `explore` | `motion-qa-ai-loop-and-bugs.md` |

값을 하나씩 추측하며 콜드 렌더를 두 번 이상 반복하지 않는다. 조정할 축을 알면 첫 턴부터 `explore`로 스윕한다(AGENTS.md).

## 4. §1 룩 브리프 체크리스트
코딩 전에 아래를 적는다.
- **화면비·해상도**: 21:9 시네마스코프 `1920×818`. 프리뷰는 `640×272`로 줄여 구도·태양 방향·헤이즈만 본다. 볼류메트릭(구름·스팀·배기염) 씬은 속도 때문에 해상도를 낮추지 않고 풀 해상도에서 `"volumetric_scale": 0.5`(또는 `"auto"`)를 쓴다(AGENTS.md 속도 규칙, 스키마 범위 0.25..1.0, `src/gpu/pipeline.rs:162-163`).
- **렌즈 심리**(세로 FOV): 망원 12~18°는 압축·고립·무게, 일반 24~30°는 중립 서사, 광각 35~40°는 스케일·환경. 망원은 중거리 지형 면(facet)을 키우니 먼 산맥은 헤이즈를 통과시켜 멀리 두거나 더 넓게 간다. 키는 `camera_keys[].fov_deg`.
- **태양**: 골든아워는 고도 12~15°, 영웅 뒤에서 비추는 역광(림 라이트, 뒤로 퍼지는 광선, 역광 먼지). 데이라이트는 고도 약 34°, 카메라 뒤 옆. 키는 `atmosphere.sun_elevation_deg`(범위 -5..90)와 `sun_azimuth_deg`. 고도로 빛 색을 직접 유도하므로 손으로 틴트하지 않는다(`src/film/atmosphere.rs:153`). `cine_epic_exterior` 기본은 13°다.
- **태양과 키 라이트 결합**: `light_keys`가 비고 `atmosphere`가 있을 때만 태양이 키(방향, 색, 강도 2.4)를 구동한다(`src/shot/views.rs:567-587`). `cine_golden_hour`는 자체 `light_keys`가 있어 태양이 키를 구동하지 않는다. `cine_epic_exterior`는 `light_keys`가 없다.
- **대기**: 태양 반대쪽 헤이즈는 청회색, 태양 쪽만 따뜻하게. 구름 종류(`coverage`/`alto`/`cirrus`/`storm`), 맑음인지 폭풍인지.
- **그레이드**: 전체 세피아 금지. 하이라이트만 웜, 그림자는 쿨(`lens.grade`의 `warm_highlights`/`cool_shadows`).
- **스케일 단서**: 사람, 난간, 케이블, 창문. 영웅 대 인물 비율이 규모를 판다.
- **영웅 대 배경 위계**: 영웅은 지오메트리와 재질 디테일(`hero_metal`), 배경은 실루엣과 대기.

## 5. 실전 Defaults 치트시트
Three.js 스킬의 Defaults 표를 FormFrame의 실제 키로 옮긴 것이다. 값은 `src/film/look_presets.json`의 `cine_golden_hour`(:245)·`cine_epic_exterior`(:386) 기준이다.

| 항목 | FormFrame 키와 값 |
|---|---|
| 화면 | 21:9 `width: 1920, height: 818`. 프리뷰 `640×272`. 볼류메트릭 씬은 `volumetric_scale: 0.5` |
| 골든아워 태양 | `atmosphere.sun_elevation_deg: 13`, `sun_azimuth_deg: -145`, 영웅 뒤 |
| DOF | `lens.dof_anamorphic: 0.60`, `lens.edge_blur: 8.5`(`cine_anamorphic`은 0.58, 10.5). 초점은 `dof: {focus_actor, focus_bone, focus_distance, aperture}` |
| 모션 블러 | `lens.motion_blur: {shutter: 1.0, samples: 16, max_px: 48}`. 카메라 이동에만 작용, 정지 샷은 변화 0 |
| 스트릭/고스트 | `lens.anamorphic_streaks: 0.085`, `lens.anamorphic_ghosts: 0.014` |
| 렌즈 | `lens.distortion: 0.065`, `chromatic_aberration: 1.5`, `lens.halation: 0.085`, `grain: {0.045, 1.35}`, `vignette: 0.18`, `bloom: {1.15, 0.14, 6}` |
| 그레이드 | `tonemap_mode: "hable"`, `lens.grade: {split_tone: true, warm_highlights: [1.045,1.0,0.91], cool_shadows: [0.90,0.985,1.10], shadow_strength: 0.65, black_lift: 0.01, contrast: 0.50, saturation: 1.10}` |
| 헤이즈 | `atmosphere.haze_density: 0.00036`, `height_fog_density: 0.0006`, `height_fog_falloff: 0.03`, `volumetric_scatter: 0.55` |
| 구름 | `atmosphere.clouds: {coverage: 0.52, erosion: 0.40, alto: 0.35, cirrus: 0.25, storm: 0.15, shadow_strength: 0.45, seed: 1.7, speed: 0.0}` (`speed 0`이면 샷당 한 번 굽는다) |
| 광선 | `god_rays: {intensity: 0.50, decay: 0.955, density: 0.85, samples: 36, threshold: 0.8, color: [255,224,178]}` |
| 금속 선체 | `material_overrides: [{"match": "...", "preset": "hero_metal"}]`: `metallic 0.55`, `roughness 0.32`, `glint_cap 3.2` 소프트 니(`knee = 1/(1+hs/glint_cap)`) |
| 핸드헬드 | `handheld_drift: {amplitude: 0.015, rot_deg: 0.45, frequency_hz: 0.42, seed: 13}`(기본값, `src/shot/camera.rs:483`). 충격 흔들림은 별도 `shake` |
| 컷 | 모션 블러 이력은 시선이 약 31.8° 넘게 꺾이거나 `curve: "step"` 컷에서 리셋(`src/shot.rs:3767-3775`, `src/shot/frames.rs:409`) |
| 픽셀 클램프 | 대응하는 JSON 키를 확인하지 못했다. 반짝임 폭주는 `hero_metal`의 `glint_cap`으로 막는다 |
| 머티리얼 패치 | Three.js의 머티리얼 패치나 후처리 패스 추가에 해당하는 키는 없다. 위 프리셋 키와 `material_overrides`로 대체한다 |

솔버 한계: `camera_keys`에는 `dof`/초점 키가 없고(`dof`는 최상위 단일 객체) `rack_focus`나 `focus_breath`도 없다. 초점 이동은 샷을 둘로 나눠 컷하거나 `fov_deg` 키로 대체한다.

### 룩 브리프 → 첫 프레임 (실행 가능)
```json
{
  "op": "shot",
  "model": "hero.glb",
  "look_preset": "cine_epic_exterior",
  "renderer": "auto",
  "quality": "fast",
  "width": 640,
  "height": 272,
  "frame": 0,
  "volumetric_scale": 0.5,
  "camera_keys": [
    { "frame": 0, "fov_deg": 16, "yaw_deg": -28, "pitch_deg": 6 }
  ],
  "output": "out/w1_brief.png"
}
```
`hero.glb`는 `make-model`로 먼저 만든다. 태양이 영웅 뒤에 오는지, 헤이즈 색이 맞는지만 본다.

### 라우팅
| 지금 할 일 | 카드 |
|---|---|
| `lens`/`grade`/`bloom` 병합, `hero_metal`, 반짝임 | [post-chain-and-hero-metal.md](post-chain-and-hero-metal.md) |
| 샷 사이즈, 돌리 줌, 핸드헬드, 컷, 비트, 음악 `edit` | [camera-and-trailer-direction.md](camera-and-trailer-direction.md) |
| 하늘, 구름, 지형, 인스턴싱, `aerial_fog` | [sky-atmosphere-and-world.md](sky-atmosphere-and-world.md) |
| 스텝 시퀀스, `explore`, AI 레퍼런스 루프, 버그 목록 | [motion-qa-ai-loop-and-bugs.md](motion-qa-ai-loop-and-bugs.md) |
| 전체 craft 카드 색인 | [../INDEX.md](../INDEX.md) |
| 룩데브 op 문서 (`shot` 필드) | [../../lookdev.md](../../lookdev.md) |
| 시네마틱 op 문서 (`edit`, `framing-qa`, `beat-detect`) | [../../cinematic.md](../../cinematic.md) |

> 검증: 2026-12-10, `26cdde5` `bin/formframe.exe`, `submit --standalone --renderer gpu`, `FORMFRAME_NO_AUTOTUNE=1`, 절차적 테스트 `hero.glb`. 위 룩 브리프 첫 프레임 640×272: `renderer` gpu(폴백 없음), 응답 `encoder` png, fg 0.299, 하이라이트 클리핑 0%, `visual_readability.status` ok, 1.06 s. 신규 5장의 실행 블록 11개 모두 실행 또는 `--dry-run` 통과(키 조각 예시 2개 제외. 수정: 스틸 블록 3개의 `frame` 누락). 구 카드 4장 이름 참조 0건, 상대 링크 깨짐 0건, `tool index`/`tool domain cinematic` 정상.
