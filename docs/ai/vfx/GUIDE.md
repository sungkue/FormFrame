# FormFrame Optional VFX Craft Guide (Opt-In · Non-Enforcing)

> **비강제 가이드 (Opt-In · Project-First)**: 이 문서는 FormFrame의 필수 규칙이 아니며, **고퀄리티 VFX 제작·튜닝 시에만** 선택 참고한다. 프로젝트 규칙이나 사용자 요구가 있으면 항상 그쪽이 우선한다. 일반 모델링·리깅·컷신 작업에는 읽지 않아도 된다.
>
> **바로 쓰기**: `formframe tool template vfx_slash --json` · `vfx_water_wave` · `vfx_explosion` · `vfx_beam` · `vfx_aura`
>
> **템플릿 주의 (2026-12-09 코드 확인)**: `vfx_explosion` 템플릿의 `sparks`는 `gravity: 11`(+Y 가속이라 위로 날아감, `src/vfx.rs:461`)과 `floor_mode: "bounce"`(`kind:"mesh"` 전용이라 무시됨, `:1611-1612`)다. 떨어지는 스파크는 `gravity` 음수로 바꾼다. 자세한 정오표는 5절 머리.

---

## 1. 최우선 원칙: 퀄리티가 무조건 1순위

> **최종 렌더 퀄리티가 무조건 1순위다.** 퀄리티를 깎아먹는 레이어 생략(타협)도, 창의성과 연출을 죽이는 불필요한 스타일 족쇄도 모두 배제한다.

1. **인과 5층 완전 적층 (`Core → Body → Accent → Env → Residue`)**: **원인(Core) · 본체(Body) · 파편/디테일(Accent) · 공간 반응(Env) · 여운(Residue)** 5층을 모두 쌓아야 얇지 않고 설득력 있는 퀄리티가 나온다. 과밀할 때도 층을 생략하지 말고 **각 층의 광량(`intensity`)·크기(`size`)·투명도(`opacity`)로 밀도 균형**을 잡는다.
2. **퀄리티가 유지되는 절제 한도 (Quality Guardrails)**: 명도 3단 분리(`배경 어둠 → 본체 중간색 → 백색 핵`), `tonemap_mode: "agx"`, 등급별 한도(`white flash`·`Reach`·`screen_cover`·`occlusion`)를 지켜 화이트아웃과 주인공 묻힘을 막는다. *(클라이맥스 연출 시에도 1~2프레임 내 주인공 실루엣 틈을 복구한다.)*
   - *(2026-12-09)* `tonemap_mode`는 배경 위 VFX 픽셀에 적용되지 않으므로(`src/film.rs:1272-1274`) 배경 위 화이트아웃은 `intensity`·`count`로 막는다(수치 한도는 5-3 끝). 5-1의 피크 차폐 창은 4 f(`F+0..F+3`)다.
3. **표현의 자유는 광학 원리로**: 장르 클리셰(고정 색상·모션블러 일괄 금지) 대신 샷의 시각 완성도를 극대화하는 수단(`vfx_fluid_2d`, `kind: "mesh"`, GPU `custom_shader`, 광량·대비·속도 스미어 트레이드오프)을 자유롭게 선택한다.
4. **육안 + 수치 품질 검수 루프 — 통과 전 완료 금지**: `5층 초안 렌더 → reference 시트 육안 + visual_readability(shot result / batch metrics) 확인 → 5대 품질 기준(5층 입체감 · 예고→피크→여운 박자 · 명도 3단 대비 · 바닥 접지감 · 실루엣 가독성)을 눈으로 통과할 때까지 보완`한다.

---

## 2. 인과 5층 → FormFrame `shot` 매핑 (5층 표준)

| 층 | 역할 (비율 감각) | FormFrame `shot` 실제 기능 | 핵심 팁 (시간·바인딩) |
|---|---|---|---|
| **1. Core / Source** | 예고·핵심 에너지 (`15–25%`) | `material_keys`(발광 예고 곡선), `light_keys`(`0→peak→0`), `ring`/`bolt` | **반드시 `light_keys`/`material_keys`로 예고→피크→소멸 곡선 부여** (상수 점등 지양) |
| **2. Body / Motion** | 주 형상·궤적 (`45–60%`) | `vfx_trails`, `ribbon_trails`, `ghost_trail`, **`vfx_fluid_2d`**, `mesh_sequence`, `custom_shader`(GPU FS) | 연기·화염·안개는 **`vfx_fluid_2d`**가 2D 빌보드보다 압도적 |
| **3. Accent / Spark** | 파편·물보라·질량감 (`15–25%`) | `vfx_particles`: **`kind: "mesh"`**(3D 파편) / `sparks` / `ink_puff`(`alpha_erosion`) | `attach` + `trigger: {"kind":"on_hitstop"\|"on_contact"\|"bone_speed_above"}`로 동적 결합 |
| **4. Environment Reaction** | 충격·바닥/주변 반응 (`5–15%`) | `hitstops`, `impact_frames`, `shake`, `point_lights`, `material_keys` 표면 반응 | 타격 프레임에 `hitstops` + `impact_frames` + 주변광 반사 동기화 |
| **5. Residue / Aftermath** | 잔열·젖음·여운 (`5–10%`) | `decal`(`soft_depth: 0.4`+), `embers`/`smoke`, `material_keys` 바닥 `roughness` 변화 | 바닥 `wet_concrete` 또는 `roughness` 하향으로 스티커 느낌 제거 |

### CPU vs GPU 렌더러 기능 경계

기본 `auto`는 GPU 우선이며 사용 불가 시 CPU로 폴백한다. 단, `custom_shader`는 GPU가 없으면 `auto`에서도 오류다. [GPU 가이드](../gpu.md) 참조.

| 기능 | CPU (`--renderer cpu`) | GPU (`--renderer gpu` / `auto`) | 비고 |
|---|---|---|---|
| `vfx_particles` (`mesh`/`ink_puff`/`sparks`/`bolt`/`ring`/`decal`, `sub_emitters`), `vfx_trails`, `ribbon_trails`, `vfx_fluid_2d` | **지원** | **지원** | 결정적(Deterministic) 시뮬레이션 |
| `light_keys`, `material_keys`, `hitstops`, `impact_frames`, `ghost_trail`, `vfx_trigger` | **지원** | **지원** | 시간축 곡선 & 이벤트 자동 동기화 |
| `material_overrides[].custom_shader` (사용자 GLSL) | **미지원 (즉시 에러)** | **전용 지원** | **프래그먼트 셰이더(`vec4 shade_custom()`) 전용**, 버텍스(WPO) 변위는 `mesh_sequence` / `morph_keys` 사용 |

---

## 3. 등급별 퀄리티 한도표 (H = 캐릭터 키 / 기준 반경 `1.0`)

| 등급 (Grade) | 백색 핵 지속 | 주 도달 반경 (`Reach`) | 화면 점유 (`screen_cover`) | 주인공 차폐 (`occlusion`) | 추천 `bloom` · `tonemap` |
|---|---|---|---|---|---|
| **일반기 (Basic)** | `1–3` frames | `0.6H` 이하 | `<= 20%` | `<= 3` frames | `intensity <= 0.35`, `agx` |
| **스킬 (Skill)** | `2–4` frames | `1.0H` 안팎 | `<= 40%` | `<= 6` frames | `intensity 0.35–0.55`, `agx` |
| **궁극기 (Ultimate)** | `3–5` frames | `1.5H+` | `<= 60%` | `<= 10` frames *(틈 확보)* | `intensity 0.55–0.85`, `agx` |

> *(2026-12-09)* 위 `occlusion` 프레임 한도는 문서 지침이다. 엔진 센서는 프레임 수가 아니라 비율(`shot` 응답 `visual_readability.max_vfx_occlusion_ratio`, 경고 > 0.35)을 잰다. 5절 5-1의 피크 4 f·피크 몫 ≥ 90% 게이트는 일반기 규모 타격 1건에서만 실측했다. `agx` 권장은 주인공·지오메트리 픽셀에만 적용된다. 배경 위 VFX는 톤맵을 거치지 않는다(5-3 끝).

---

## 4. 고품질 실전 기법 4가지

1. **형태 vs 질감 분업 (`mesh_sequence` × `custom_shader`)**:
   - 파도·기둥처럼 **메시 자체가 휘고 말리는 움직임**은 `mesh_sequence` 또는 `make-model`+리깅/본으로 만들고, **표면의 Fresnel 반사·2중 코스틱스·국소 색수차·거품 컷아웃**만 GPU `custom_shader`(`shade_custom()`)로 처리한다.
2. **예고·박자 애니메이션 (`material_keys` · `light_keys`)**:
   - 정적인 `emissive`/`point_lights` 대신 `frame`별 키프레임(`0 → 피크 → 0`)을 넣어야 발동 직전의 긴장감과 소멸 여운이 산다.
3. **고주파 디테일 보존 (Cutout vs Motion Blur 트레이드오프)**:
   - 물보라·거품·만화 파편처럼 **날카로운 알갱이 실루엣**이 생명이면 `blend: "alpha"` + `alpha_erosion` + `edge_color`를 쓰고 `lens.motion_blur`를 낮추거나 끈다. 반대로 **초고속 섬광/잔상**이 목표면 모션블러를 살려 속도감을 강조한다.
   - *(2026-12-09 코드·실측 확인)* `lens.motion_blur`는 이전 프레임 카메라를 재투영하는 카메라 블러다(`src/film.rs:1568-1613`). 영상에서 카메라가 움직일 때만 화면이 번지고, 스틸과 고정 카메라에서는 팔이 10 m/s로 움직여도 픽셀 변화가 0이다(키트 실측: 셔터 0.001 대 0.5). 피사체의 속도감은 `ribbon_trails`·`ghost_trail`로 만든다.
   - *(2026-12-09 코드 확인)* `alpha_erosion`은 `kind: "smoke"`·`"ink_puff"`에서만 읽힌다(`src/vfx.rs:1189-1194`). `sparks`·`mesh` 파편에는 효과가 없으므로 이 컷아웃 알갱이는 `ink_puff`로 만든다.
4. **바닥 접지감 (`soft_depth` · `wet_concrete` · RGBA 패킹)**:
   - 바닥 데칼은 `soft_depth: 0.4` 이상을 주고, `material_keys`로 바닥 `roughness`를 낮추거나(`wet_concrete` 프리셋) RGBA 4채널 텍스처(`R/G=Normal`, `B=Specular`, `A=Alpha`)와 `point_lights` 반사를 결합해 "붙인 스티커" 느낌을 없앤다.

> 유형별 8+4 레시피는 [recipes.md](recipes.md), 문제 증상별 즉시 처방은 [diagnosis.md](diagnosis.md) 참고.
> 2026-12-09 보강 4종(recipes.md 9~12절)을 더해 레시피는 8+4+4개다.

---

## 5. 보강 판단 규칙 (2026-12-09 실측) — 발화 박자 · 트레일 분기 · 다단 이미터 · 색온도 · 시간 제어

이 절은 1~4절 위에 얹는 수치 규칙이다. 실행 JSON은 [recipes.md](recipes.md) 9~12절, 증상 처방은 [diagnosis.md](diagnosis.md) 표의 아래쪽 행에 있다. `ribbon_trails`·`sub_emitters`의 필드 정의는 [lookdev.md](../lookdev.md) 4항을 따르고 여기서 반복하지 않는다.

1~4절과 기존 레시피를 이 절의 코드 확인 결과와 함께 읽을 때 주의할 점(정오표, 기존 줄은 그대로 둔다):
- `tool template vfx_explosion`과 recipes.md 4절의 `sparks`는 `gravity: 11`·`floor_mode: "bounce"`다. `gravity`는 +Y 가속(`src/vfx.rs:461`)이라 양수 스파크는 위로 날아가고, `floor_mode`는 `kind:"mesh"`에서만 동작한다(5-3). 떨어지는 스파크는 `gravity` 음수로 바꾸고 바닥 반응은 5-3의 방법으로 만든다. recipes.md 1절 `sparks` `gravity: 6–12`도 같다. recipes.md 7절과 범용 '치유/버프'의 상승 `embers` `gravity: -1.1`·`-1.4`는 실제로 떨어지므로 양수를 준다.
- `alpha_erosion`은 `vfx_particles`의 `kind:"smoke"`·`"ink_puff"`에서만 읽힌다(`src/vfx.rs:1189-1194`). 4절 3항과 recipes.md 1·2·3절이 `sparks`에 준 `alpha_erosion`은 무시된다. 끝이 갈라지는 알갱이는 `ink_puff`로 만든다.
- `tonemap_mode`는 배경 위 VFX 픽셀에 적용되지 않는다(5-3 끝). 1절 2항의 "`agx`로 화이트아웃 방지"는 주인공·지오메트리 픽셀에만 해당한다.
- 3절 등급표의 프레임 한도와 5-1의 차폐 게이트는 서로 다른 계측이다. 5-1 게이트는 키트의 일반기 규모 타격(주인공 부착 이미터, `Reach` 0.7 * H 이하)에서만 실측했고, 스킬·궁극기 등급의 피크 프레임 수와 차폐 한도는 실측하지 않았다.

계측 정의: `H` = 주인공 키(키트 `hero_sword.glb` 1.70 m), 30 fps, `F+0` = 타격 프레임(`shot` 응답 `result.vfx_triggers[].fired_frames`). 차폐 = `shot` 응답 `result.visual_readability.max_vfx_occlusion_ratio`(프레임별 최대)와 `vfx_occlusion_ratio`(프레임 평균), 엔진 경고 임계 0.35(`src/readability.rs:366`). `worst_frames`는 경고가 하나라도 있을 때만 응답에 들어가고(`src/readability.rs:422-426`), 차폐 항목은 최대 차폐 > 0.35일 때만 생긴다(`:366-375`). 그래서 통과한 렌더에서는 이 필드로 프레임을 읽을 수 없다. 피크 몫 = (`start_frame`=F+0, `end_frame`=F+3로 다시 렌더한 `vfx_occlusion_ratio` × 4) ÷ (전체 구간 `vfx_occlusion_ratio` × 전체 프레임 수). `impact_frames`를 쓰면 `impact_flash` 프레임이 요약 평균에서 빠지므로(`src/readability.rs:252-257`) 4와 전체 프레임 수를 각 구간의 `impact_flash`가 아닌 프레임 수로 바꾼다. 이 절의 수치는 따로 적지 않으면 `renderer:"cpu"` 실측이다.

### 5-1. 발화 피크는 F+0~F+3에, 잔여 연기는 단순 감쇠로

규칙: `F+0..F+3`(4 f = 0.13 s @30fps) 창에 백색 핵·링·스파크를 몰고, 주인공 실루엣 차폐의 90% 이상이 이 창에서 끝나게 한다. 나머지 Residue 구간(잔여 연기·잔광)은 엔진 기본 감쇠(알파 = `opacity × (1 − 나이/수명)`, 크기 = `size[0]→size[1]` 선형, `src/vfx.rs:2028-2037`)에 맡기고 키를 더 넣지 않는다.

| 층 | 규칙 (옮겨 쓰는 형태) | 키 | 키트 실측 (단일 변수 A/B, 기준 A = 최대 차폐 0.4014 warn) |
|---|---|---|---|
| 잔여 연기 | 주인공의 카메라 반대쪽으로 ≥ 0.24 * H [1.7m 기준 0.4 m] 떨어뜨리고, `opacity` ≤ 0.4, `count` 12. `opacity` ≤ 0.4·`count` 12는 차폐가 아니라 대비 기준이다(아래 사각지대 참고). `attach.offset`은 본 로컬 좌표다(`src/shot.rs:3904-3910`). 키트처럼 기본 정면 카메라에 `chest` −Z가 몸 뒤인 리그에서만 `[0,0,-0.24*H]`가 뒤쪽이다. 그 외 리그·카메라는 이 게이트로 확인한다 | `kind:"smoke"`, `attach.offset`, `opacity` | 연기만 `[0,0,0.35]` → `[0,0,-0.4]`로 옮기면 0.4014 → 0.1234(ok). 최대 차폐 조건을 통과시키는 변수다. 연기만 옮기면 피크 몫은 21.1%(평균 0.0332, 피크 창 0.0542)라 게이트의 피크 몫 조건은 불합격이다. 대비: B에서 연기를 `opacity` 0.72·`count` 30·`size` [0.3,0.9]·`speed` 1.2로 바꾸면 차폐 값 3개는 같고 `min_figure_ground_contrast`만 0.678 → 0.629 |
| 피크 링 | 수명 ≤ 4 프레임(`life_s` ≤ 4/fps), `size` 끝값 ≤ 0.7 * H [1.7m 기준 1.2 m] | `kind:"ring"`, `life_s`, `size` | 링 수명만 0.5 → 0.13 s: 0.4014 → 0.4068(warn). 앞쪽 연기가 있으면 최대 차폐는 바뀌지 않는다. 연기를 뒤로 옮긴 뒤에는 피크 몫 조건을 통과시키는 변수다: 링 0.5 s → 0.13 s에서 피크 몫 21.1% → 99.7%(평균 0.0091, 피크 창 0.0703, 최대 0.1216) |
| 피크 스파크 | 수명 0.3 s(9 f), `gravity` 음수(아래로) | `kind:"sparks"`, `gravity:-9.8` | 차폐 단독 효과는 재지 않았다 |
| 연기 지연 | 연기 `trigger.offset_frames` +3은 앞쪽 연기에 단독으로 쓰지 않는다 | `trigger.offset_frames` | 앞쪽 연기에 지연만 주면 0.4014 → 0.4365(warn). 위치를 옮긴 뒤에만 쓴다 |
| 게이트 | `renderer:"cpu"` 렌더에서 `status` `ok`(최대 차폐 < 0.35, 엔진 경고 임계)이고 피크 몫 ≥ 0.9 | `shot` `renderer`, `start_frame`, `end_frame` | B 전체 구성: 전체 평균 0.0193(31 f), 피크 창 F18-21 평균 0.1469 → 피크 몫 0.1469×4 ÷ (0.0193×31) = 98.2% |

(게이트의 두 조건은 서로 다른 변수가 움직인다: 최대 차폐 < 0.35는 연기 위치, 피크 몫 ≥ 0.9는 링 수명. 키트 실측: 같은 `Slash` 타격에서 A(앞쪽 연기 1.2 s·링 0.5 s)는 피크 몫 22.7%·평균 차폐 0.1833·`min_figure_ground_contrast` 0.5094, 아래 대표 실행 B는 최대 0.1961·피크 몫 98.2%·평균 0.0193·0.678. 피크 4 f는 이 키트에서 B 이벤트(F+0부터 연기 끝 F+3+36 = 39 f)의 10%, 렌더 구간 31 f의 13%다.)

센서 사각지대(게이트 전에 확인):
- GPU 렌더러는 차폐를 재지 못한다. GPU 판독은 VFX 덮임을 1비트로 읽어 값 8을 쓰고(`src/gpu/pipeline.rs:3835`), 판정은 덮임 ≥ 64인 픽셀만 센다(`src/readability.rs:106`). 같은 장면이 GPU 0, CPU 0.4014였다. 차폐 게이트는 `renderer:"cpu"`로 돌린다.
- `renderer` 미지정(`auto`)은 GPU가 다른 샷을 처리 중이면 CPU로 폴백한다(`result.renderer_fallback`: `"GPU busy with another shot"`). 비교 실행은 렌더러를 명시해 맞춘다.
- `impact_flash` 프레임은 요약에서 빠진다(`src/readability.rs:252-257`).
- 트리거는 렌더 구간 `[start_frame, end_frame]` 안에서만 평가된다(`src/vfx.rs:880-886`, `:1111-1124`). `F+0` 뒤에서 시작하는 구간은 버스트를 만들지 않는다(F22-44 구간 차폐 0). 단일 `frame` 스틸에서는 속도 트리거(`bone_speed_above`)가 발화하지 않고(프레임 2개 이상 필요, `src/vfx.rs:926`), `on_hitstop`은 스틸이 정확히 `f_entry`(`offset_frames` 포함)일 때만 발화한다(키트: `frame` 18 스틸에서 링·스파크 `[18]`, `offset_frames` 3인 연기 `[]`, 최대 차폐 0.1101). 잔여 구간 차폐는 전체 구간 렌더에서 피크 창 몫을 뺀 값으로 본다.
- 주인공 뒤쪽 연기는 밀도와 무관하게 차폐 0으로 읽힌다(B에서 연기 `opacity` 0.4 → 0.72, `count` 12 → 30이어도 최대 0.1961·평균 0.0193·피크 창 0.1469가 같았다). 뒤쪽 연기의 밀도는 `min_figure_ground_contrast`(엔진 경고 < 0.28)로만 확인한다.

### 5-2. `ribbon_trails`(Catmull-Rom 서브프레임) 대 `vfx_trails` 분기

솔버: `ribbon_trails`는 `sample_fps`(기본 shot fps)로 실제 포즈를 샘플하고 샘플 사이를 균일 Catmull-Rom으로 `subdivisions`개 보간한다(`src/vfx.rs:2240-2281`). `vfx_trails`는 `max(fps × samples, 120)` Hz로 샘플하고 샘플 사이를 직선 쿼드로 잇는다(`src/vfx.rs:1080-1084`, `:2312`). Catmull-Rom은 샘플 사이만 채우므로 샘플에 없는 궤적까지 되살리지는 못한다.

면적 오차 = 마지막 프레임에서 240 Hz·`subdivisions` 8 기준 렌더와 픽셀 차(회색조 절대차 > 16)가 난 픽셀 수 ÷ 기준 트레일 픽셀 수(VFX 없는 렌더와의 차), CPU 렌더.

| 상황 | 고를 것 | 수치 규칙 | 키트 실측 |
|---|---|---|---|
| HDR 백색 날 끝, 폭·알파를 나이로 줄이는 검기 | `ribbon_trails` | `sample_fps` ≥ fps × ceil(손 본 최대 프레임 변위 ÷ 0.05 * H), `subdivisions` 2 | 손 최대 변위 0.203 * H/프레임(0.345 m, F15→16) → ceil(4.06) = 5배 = 150 Hz. 트리거 판 오차 150 Hz 2.2%, 120 Hz 3.0%, 90 Hz 4.8%, 30 Hz·`subdivisions` 4 59.9%. 트리거 없는 판(이전 측정, 회색조 = RGB 평균, 절대차 > 16, 기준 4231 px): 30 Hz `subdivisions` 1 63.5%, 4 61.4%, 120 Hz 2 2.8% |
| 끝단 색 번짐·노이즈·텍스처 결이 필요한 검기 | `vfx_trails` | `edge_color`·`noise`·`texture`, `color`는 0..1(HDR 아님) | 최저 120 Hz가 내장 |
| 와인드업 정점에서 방향이 뒤집히는 스윙 | 둘 다, 시작을 반전 뒤로 | `trigger:{"kind":"bone_speed_above","threshold": 0.6 × 손 최대 속도}` 또는 `t0` | 손 변위 벡터 반전 179.7°(F13→14), 임계 6 m/s(최대 10.36의 0.58) → F15 발화, 갈고리 제거 |

- 규칙의 입력은 손 본 변위다. 리본은 `tip_offset` 점(키트 `[0,0.95,0]` = 0.56 * H)에 그려지고 칼끝은 손목 회전만큼 손보다 더 움직이지만, `sample`은 본 위치만 돌려주므로(`offset` 키 없음) 칼끝을 직접 잴 수 없다. 위 나눗셈 0.05 * H는 키트(칼끝 0.56 * H)에서 오차 ≤ 3%로 확인한 값이다. `tip_offset`이 0.56 * H보다 길면 같은 면적 오차 측정(240 Hz 기준 렌더와 비교)으로 확인한다.
- `alpha_erosion`은 `ribbon_trails`·`vfx_trails` 어느 쪽에도 없고, 넣으면 스키마 오류다. 트레일 끝단 갈라짐은 `vfx_trails`의 `noise`·`texture`·`edge_color`나 `ribbon_trails`의 `texture`(알파 컷 텍스처)로만 만든다. `ribbon_trails`의 `alpha_curve`는 나이에만 의존하는 감쇠((1−u)^p, `src/vfx.rs:307-312`)이고 한 단면의 밑동과 끝에 같은 알파를 준다(`:2285-2292`). 그래서 꼬리가 사라지는 속도만 정하고 갈라짐은 만들지 못한다.
- 30 Hz에서 `subdivisions`를 1→4로 올려도 오차는 2.1%p만 줄었다. 오차의 원인이 보간이 아니라 샘플률이므로 재시도 턴은 `sample_fps`에 쓴다.

### 5-3. `sub_emitters` 다단 폭발과 흑체 냉각 색

솔버 사실: 자식은 1단까지(자식의 `sub_emitters`·`pos`·`attach`·`trigger`·`t0`·`t1`·`collide_aabb` 금지, 그리고 `texture`·`model`·`erosion_map`·`back_texture`·`custom_shader`·`kind:"mesh"` 금지, `src/validate.rs:443-458`), 부모당 최대 4개, `on`은 `collision`(부모 수명 중 바닥 `floor_y`나 `collide_aabb`에 처음 닿을 때 1회, `src/vfx.rs:418-440`, `:466-477`)과 `expire`(부모 수명 끝이 `end_frame` 이하일 때만, `:1930`). 자식 `count` 기본값은 자식 이미터의 `count`(미지정이면 24, `ring`·`bolt`·`decal`은 1, `src/vfx.rs:1308`, `:1438`, `:1483`). 색은 `color` 두 값의 나이 선형 보간뿐이고(`:2029`) 채널 범위는 0..1, HDR 밝기는 `intensity`가 낸다. 그래서 3500K→1800K→800K→흑연기 4단은 직렬 체인이 아니라 **부모 1단 + 병렬 `expire` 자식**으로 만든다. `K`는 엔진 키가 아니라 색을 고르는 주석이다.

| 단 | 색온도 | `color` [시작, 끝] (sRGB 0..1) | 이미터 | 수명·밝기 규칙 |
|---|---|---|---|---|
| 피크 섬광 | 3500K→1800K | `[1,0.77,0.54]` → `[1,0.49,0]` | `ring` `add`, `life_s` 0.1 + `point_lights` `light_keys` 0→3.0→0(F+0 피크, F+6 소멸) | `F+0..F+3` 안에서 소멸. 광량 3.0은 `vfx_explosion` 템플릿 4.2의 0.71배(VFX 발광과 겹칠 때 0.6~0.75배) |
| 비산 불티 | 3500K→1800K | `[1,0.77,0.54]` → `[1,0.49,0]` | `sparks` 부모, `life_s` 0.35, `gravity` -9.8 | `intensity` 3.2 |
| 냉각 불씨 | 1000K→800K | `[1,0.22,0]` → `[0.45,0.05,0]` | `expire` 자식 `embers`, `life_s` 0.5, `inherit_velocity` 0.4 | `intensity` = 부모 × 0.45~0.5 (키트 1.5). 물리 휘도비가 아니라 양식화 값이다. 키트에서 F+5..F+15 버스트 영역 밝기 합이 매 프레임 줄었다(부모→자식 전환에서 밝기 튐 없음) |
| 흑연기 | 그을음 | `[0.10,0.09,0.08]` → `[0.03,0.03,0.03]` | `expire` 자식 `smoke` `alpha`, `probability` 0.5, `opacity` 0.55, `life_s` 1.0 | 배경 sRGB 휘도(0..255)가 클수록 보인다. 키트 실측(연기 있음과 없음의 휘도차 > 8 픽셀, 피크): 배경 47 → 1783 px, 1000 px 이상 유지 4 f(F+11..F+14) / 90 → 3026 px, 14 f(F+11..F+24) / 150 → 4173 px, 20 f(F+11..F+30). 연기를 수명 1.0 s(30 f)의 절반 이상 보이게 하려면 배경 휘도 ≥ 150 앞에서 쓴다(`background: [150,150,155]` 또는 같은 휘도 이상의 배경 이미지·그라디언트) |
| 바닥 튐 | 1800K→800K | `[1,0.49,0]` → `[0.45,0.05,0]` | 아래로 쏜 별도 `sparks` 부모의 `collision` 자식 | `count` 4, `life_s` 0.25 |

색 값 출처: 3500K·1800K·1000K는 흑체 색표(Mitchell Charity, CIE 1964 10° · sRGB)를 반올림한 값이다. 800K는 표 범위(1000K 이상) 밖이라, R을 1000K의 0.45배로 낮추고 G/R 비를 1000K(0.22)의 절반(0.11)으로 낮춘 양식화 근사 `[0.45,0.05,0]`이다.

(키트 실측: `collision` 자식이 있으면 F+7의 바닥 주황 픽셀 650, 없으면 311(광원 없는 이전 구성). 단색 버스트(기존 템플릿식 `gravity:+11`) 대비 최대 클리핑 2.4913% → 0.8238%, `min_figure_ground_contrast` 0.4605 → 0.7016은 GPU 렌더 값이다. 같은 구성의 CPU 값은 0.8976%·0.7029이고, 광원을 더한 recipes.md 9절은 CPU 0.9041%·0.7811.)

- `collision` 자식은 바닥에 튐을 더할 뿐 부모를 멈추지 않는다. 충돌은 첫 접촉을 기록하고 자식을 낳기만 하고 부모의 위치·속도는 그대로 둔다(`src/vfx.rs:466-477`). 메시가 아닌 부모는 `floor_mode`가 `none`이라(`:1611-1612`) 바닥 아래로 계속 내려간다(키트 recipes.md 9절: F+6부터 스파크가 발 높이(360 px 화면의 행 287) 아래 화면 끝 행 359까지 닿음). 부모를 바닥에서 끊으려면 부모 `life_s`를 바닥 도달 시간 이하로 둔다: 높이 h, 아래 속도 v, 중력 g(양수)에서 t = (−v + √(v² + 2gh)) / g(키트 h 0.9 m = 0.53 * H, v 4, g 9.8 → 0.18 s, recipes.md 9절의 아래 스파크 `life_s` 0.5는 이보다 길다). 대가: `life_s`를 바닥 도달 시간으로 줄이면 `collision` 자식 튐도 약 1/4로 준다(키트 F+5..F+11, 화면 행 ≥ 280의 주황 픽셀 중 자식 몫이 `life_s` 0.5에서 2512 px, 0.18에서 668 px. 0.18은 VFX 최하단 행이 F+6 이후 294~305로 발 높이에 머문다). 또는 `kind:"mesh"` + `floor_mode:"bounce"`를 쓴다.
- `floor_mode`(`bounce`/`splat`)는 `kind:"mesh"`에서만 동작한다(`src/vfx.rs:1263-1279`, 그 외 kind는 `:1611-1612`에서 `none`).
- `gravity`는 +Y 방향 가속이다(`src/vfx.rs:461`). 떨어지는 불티는 음수, 떠오르는 연기·불씨는 양수다.
- `tonemap_mode`는 히어로·지오메트리 픽셀(z > 0)에만 적용되고, 배경 위 VFX는 `atmosphere`가 없으면 톤맵을 거치지 않는다(`src/film.rs:1272-1274`, `tonemap_sky` = `atmosphere` 있음 그리고 명시 배경 없음, `:813-814`). VFX 쿼드는 HDR 버퍼에 쓰지만 z는 쓰지 않는다(`src/shot.rs:316-324`). 그래서 키트에서 `agx`와 `aces`의 최대 클리핑이 같았다(0.8976%, `intensity` 3배에서도 4.4501%로 같음). 다만 `min_figure_ground_contrast`는 주인공 픽셀에 톤맵이 걸려 `agx` 0.7029, `aces` 0.7985로 달랐다. 배경 위 VFX 클리핑은 톤맵이 아니라 `color × intensity`의 채널값과 `add` 겹침 수(`count`)로 줄인다. 키트 F+0의 링(`color` 시작 `[1,0.77,0.54]` × `intensity` 3.4, 모든 채널 > 1)은 VFX 픽셀 2748개 중 1563개가 255,255,255로 잘려 3500K 색이 화면에 남지 않았다. 색을 남기려면 `min(color 채널) × intensity` ≤ 1.0으로 둔다(3500K 시작색 `[1,0.77,0.54]`이면 `intensity` ≤ 1.85). 링만 그린 렌더의 F+0 흰색(255,255,255) 픽셀: `intensity` 1.0·1.3·1.6·1.85 → 0, 2.2 → 70, 3.4 → 435(VFX 픽셀 약 1500개 중). 같은 F+0에 `intensity` 3.2 스파크가 겹치면 링을 1.0으로 내려도 1036 px가 흰색이므로 스파크에도 같은 한도를 건다. recipes.md 9·12절의 링 `intensity` 3.4는 3500K 색이 아니라 의도된 백색 핵으로 읽는다. `atmosphere`를 둔 장면은 실행으로 확인하지 않았다.

### 5-4. Speed-Ramp(`time_scale_keys`)와 `trigger.kind` 동기화

| 대상 | 엔진의 시간 기준 | 규칙 | 키트 실측 |
|---|---|---|---|
| `hitstops[].t` · `on_hitstop` | 출력 시간. 발화 프레임 = round(`t` × fps) (`src/vfx.rs:880`) | 램프가 있으면 `t`를 다시 계산한다. 일정 배율 `s` 구간이 출력 `t_a`(시뮬 `τ_a`)에서 시작하면 `t = t_a + (τ_hit − τ_a) / s` | `t` 0.6 유지 → F18 발화 = 시뮬 0.506 s(타격 F18보다 2.8 프레임 이름). `t` 0.975 → F29 발화 = 시뮬 0.6 s |
| `bone_speed_above` · `on_contact` | 시뮬 시간으로 속도를 잰다(`src/vfx.rs:782`, `:815-840`, `:917-930`) | 임계(m/s)를 배율로 나누지 않는다 | 램프 없음·있음 3회 모두 F15 발화 |
| 파티클·트레일의 시간축 | `time_scale_keys`가 하나라도 있으면 시뮬 시계(타격 정지 포함), 없으면 출력 시간(`src/vfx.rs:1104-1110`, `:1893-1899`) | 타격 정지 동안 VFX도 멈추게 하려면 `{"t":0,"scale":1}` 한 개라도 넣는다. 정지 중 VFX가 계속 흐르게 하려면 램프를 빼야 한다(둘을 한 샷에서 섞을 수 없다) | 정지 F18→21 프레임 간 차이(GPU 렌더, x ≥ 330, 회색조 절대차 > 24 픽셀): 램프 있음 0, 0, 0 / 없음 1886, 2377, 2643. 채널 최대차 > 24로 세면 없음 2154, 2791, 3186 |

- 센서: `shot` 응답 `result.time_warp.integrated_duration_s`(출력 구간이 덮는 시뮬 초, 타격 정지 제외) ≥ 클립 길이, `result.vfx_triggers[].fired_frames`가 `F+0`과 일치.
- [lookdev.md](../lookdev.md) 4항의 "Speed-Ramp에 자동 동기화"는 속도·접촉 트리거에만 맞다. `on_hitstop`은 `hitstops[].t`를 직접 옮겨야 한다.
- `shot`의 시간 제어는 `score`가 보지 못하고 내보낸 GLB에도 남지 않는다. 게임 엔진에서는 같은 배율을 런타임에 다시 건다.

### 5-5. 진공 장면과 애드인 경계

- `background:"vacuum"`은 검은 배경과 진공 반사 환경을 켠다(`src/film.rs:110`, `:225`). 파티클 기본값은 대기 가정(`sparks` `gravity` -5, `smoke` +0.25, `drag` 0.6·`smoke` 1.4, `src/vfx.rs:1454-1471`)이므로 진공에서는 `gravity:0`, `drag:0`을 명시하고, 부력으로 오르는 `smoke` 대신 `sparks`·`embers`를 쓴다(키트 A/B는 recipes.md 12절: F+5에서 스파크 픽셀 평균 높이가 기본값보다 13.3 px(360 px 중) 위, 두 렌더의 휘도차 > 8 픽셀 7987개).
- `[Tier S — Add-in 승격 레짐]` 코어 근사가 닿는 정량 한계: 자식 2단 이상, 부모당 자식 5개 이상, 이벤트당 자식 257개 이상(`count` ≤ 256), 이미터당 2001개 이상(`count` ≤ 2000), 파티클-유체 상호작용. 이 레짐은 `src/ext.rs`의 `RenderPassHook`(`:185-`, 단계 `RenderStage` `PreOpaque`/`PostVfx` `:126-130`)과 `PhysicsStepHook`(`:93-124`)이 연결 지점이다. 예약 필드 이름(`cosmos`, `terra_fsi`, `terra-fsi`, `fsi_2way`, `fsi-2way`, `is_reserved_pro_field` `src/ext.rs:332-337`)을 커뮤니티 바이너리에 넣으면 `PRO_LICENSE_REQUIRED: This simulation feature requires FormFrame Pro.`로 거부된다. `world`는 예약어가 아니고 알 수 없는 필드 오류다.
- `[Tier A — Free Core 무에러 최상위 대안]` 위 5-3의 병렬 `expire` 자식 + 별도 `collision` 부모 구성(recipes.md 9절)이 예약어 0개로 검증된 대안이다.

대표 실행(5-1의 B, 차폐 게이트용 CPU 렌더):
```json
{"op":"shot","model":"hero_sword.glb","clip":"Slash","renderer":"cpu","start_frame":14,"end_frame":44,"width":640,"height":360,"tonemap_mode":"agx","camera":{"distance":3.4},"hitstops":[{"t":0.6,"duration_s":0.1}],"output":"g_hit_peak.mp4","vfx_particles":[{"kind":"ring","attach":{"actor":0,"bone":"chest","offset":[0,0,0.35]},"trigger":{"kind":"on_hitstop"},"blend":"add","color":[[1,0.95,0.85],[1,0.5,0.15]],"intensity":3.2,"size":[0.06,1.2],"life_s":0.13},{"kind":"sparks","attach":{"actor":0,"bone":"chest","offset":[0,0,0.35]},"trigger":{"kind":"on_hitstop"},"count":32,"speed":5,"gravity":-9.8,"life_s":0.3,"color":[[1,0.95,0.8],[1,0.35,0.05]],"intensity":3},{"kind":"smoke","attach":{"actor":0,"bone":"chest","offset":[0,0,-0.4]},"trigger":{"kind":"on_hitstop","offset_frames":3},"count":12,"size":[0.2,0.6],"life_s":1.2,"speed":0.6,"dir":[0,1,0],"spread_deg":60,"opacity":0.4}]}
```
응답 `result.visual_readability`: `max_vfx_occlusion_ratio` 0.1961, `vfx_occlusion_ratio` 0.0193, `status` `ok`. 피크 몫용 두 번째 렌더는 달라지는 키만 적는다(응답 `vfx_occlusion_ratio` 0.1469 → 피크 몫 98.2%):
```json patch=shot
{"output":"g_hit_peak_window.mp4","start_frame":18,"end_frame":21}
```
개선 전 A(앞쪽 연기 1.2 s, 링 0.5 s)는 달라지는 키만 적는다. 응답은 `max_vfx_occlusion_ratio` 0.4014, `warnings` `["high_vfx_silhouette_occlusion"]`, `worst_frames[0].frame` 22:
```json patch=shot
{"output":"g_hit_smoke_front.mp4","start_frame":14,"end_frame":44,"vfx_particles":[{"kind":"ring","attach":{"actor":0,"bone":"chest","offset":[0,0,0.35]},"trigger":{"kind":"on_hitstop"},"blend":"add","color":[[1,0.95,0.85],[1,0.5,0.15]],"intensity":3.2,"size":[0.06,1.2],"life_s":0.5},{"kind":"smoke","attach":{"actor":0,"bone":"chest","offset":[0,0,0.35]},"trigger":{"kind":"on_hitstop"},"count":30,"size":[0.3,0.9],"life_s":1.2,"speed":1.2,"opacity":0.72}]}
```
