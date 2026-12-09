# FormFrame Optional VFX Craft Guide (Opt-In · Non-Enforcing)

> **비강제 가이드 (Opt-In · Project-First)**: 이 문서는 FormFrame의 필수 규칙이 아니며, **고퀄리티 VFX 제작·튜닝 시에만** 선택 참고한다. 프로젝트 규칙이나 사용자 요구가 있으면 항상 그쪽이 우선한다. 일반 모델링·리깅·컷신 작업에는 읽지 않아도 된다.
>
> **바로 쓰기**: `formframe tool template vfx_slash --json` · `vfx_water_wave` · `vfx_explosion` · `vfx_beam` · `vfx_aura`

---

## 1. 최우선 원칙: 퀄리티가 무조건 1순위

> **최종 렌더 퀄리티가 무조건 1순위다.** 퀄리티를 깎아먹는 레이어 생략(타협)도, 창의성과 연출을 죽이는 불필요한 스타일 족쇄도 모두 배제한다.

1. **인과 5층 완전 적층 (`Core → Body → Accent → Env → Residue`)**: **원인(Core) · 본체(Body) · 파편/디테일(Accent) · 공간 반응(Env) · 여운(Residue)** 5층을 모두 쌓아야 얇지 않고 설득력 있는 퀄리티가 나온다. 과밀할 때도 층을 생략하지 말고 **각 층의 광량(`intensity`)·크기(`size`)·투명도(`opacity`)로 밀도 균형**을 잡는다.
2. **퀄리티가 유지되는 절제 한도 (Quality Guardrails)**: 명도 3단 분리(`배경 어둠 → 본체 중간색 → 백색 핵`), `tonemap_mode: "agx"`, 등급별 한도(`white flash`·`Reach`·`screen_cover`·`occlusion`)를 지켜 화이트아웃과 주인공 묻힘을 막는다. *(클라이맥스 연출 시에도 1~2프레임 내 주인공 실루엣 틈을 복구한다.)*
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

---

## 4. 고품질 실전 기법 4가지

1. **형태 vs 질감 분업 (`mesh_sequence` × `custom_shader`)**:
   - 파도·기둥처럼 **메시 자체가 휘고 말리는 움직임**은 `mesh_sequence` 또는 `forma`+리깅/본으로 만들고, **표면의 Fresnel 반사·2중 코스틱스·국소 색수차·거품 컷아웃**만 GPU `custom_shader`(`shade_custom()`)로 처리한다.
2. **예고·박자 애니메이션 (`material_keys` · `light_keys`)**:
   - 정적인 `emissive`/`point_lights` 대신 `frame`별 키프레임(`0 → 피크 → 0`)을 넣어야 발동 직전의 긴장감과 소멸 여운이 산다.
3. **고주파 디테일 보존 (Cutout vs Motion Blur 트레이드오프)**:
   - 물보라·거품·만화 파편처럼 **날카로운 알갱이 실루엣**이 생명이면 `blend: "alpha"` + `alpha_erosion` + `edge_color`를 쓰고 `lens.motion_blur`를 낮추거나 끈다. 반대로 **초고속 섬광/잔상**이 목표면 모션블러를 살려 속도감을 강조한다.
4. **바닥 접지감 (`soft_depth` · `wet_concrete` · RGBA 패킹)**:
   - 바닥 데칼은 `soft_depth: 0.4` 이상을 주고, `material_keys`로 바닥 `roughness`를 낮추거나(`wet_concrete` 프리셋) RGBA 4채널 텍스처(`R/G=Normal`, `B=Specular`, `A=Alpha`)와 `point_lights` 반사를 결합해 "붙인 스티커" 느낌을 없앤다.

> 유형별 8+4 레시피는 [recipes.md](recipes.md), 문제 증상별 즉시 처방은 [diagnosis.md](diagnosis.md) 참고.
