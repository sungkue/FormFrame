# FormFrame VFX Recipes (8 Core + 4 Universal Patterns · Opt-In)

> **사용법**: 모든 레시피는 [GUIDE.md](GUIDE.md)의 **인과 5층(`Core → Body → Accent → Env → Residue`)**과 등급 한도(`screen_cover` / `white flash` / `occlusion`)를 기준으로 조립한다. CLI 뼈대: `formframe tool template vfx_<slash|water_wave|explosion|beam|aura> --json`.

---

## 1. 타격 / 강타 (Hit Impact)
- **5층 구성**:
  1. `Core`: `ring`(`t0: 0.0`, `intensity: 3.2`) + `light_keys` 순간 섬광(`0→3.5→0`)
  2. `Body`: `impact_frames`(`impact_flash`, `2f`) + 중심 파열 호/코어
  3. `Accent`: `sparks`(`trigger: {"kind":"on_hitstop"}`, `count: 24–40`, `gravity: 6–12`, `alpha_erosion: 0.35`)
  4. `Env`: `hitstops`(`4–6f`) + `shake` + 지면 `dust`
  5. `Residue`: 바닥 `decal`(`soft_depth: 0.4`, `life_s: 1.5`) + 잔광 `embers`

## 2. 검기 / 베기 (`vfx_slash`)
- **5층 구성**:
  1. `Core`: `material_keys`로 칼날 `emissive` 예고(`frame 0→4→14`) + `light_keys`(`0→3.0→0`)
  2. `Body`: `vfx_trails`(`from_bone`/`to_bone`, `trail_s: 0.16–0.22`, `noise`, `edge_color`) + `ghost_trail`
  3. `Accent`: `sparks`(`attach` + `trigger: {"kind":"on_hitstop"}`, `alpha_erosion: 0.35`)
  4. `Env`: `hitstops` + `impact_frames` + `shake`
  5. `Residue`: 바닥 `decal`(`soft_depth: 0.4`, `life_s: 1.4`)
- **스키마 주의**: `vfx_trails`에는 `alpha_erosion`이 없으므로 끝단 갈라짐은 `noise`·`texture`·`edge_color`로 만든다.

## 3. 물결 / 수류 파동 (`vfx_water_wave` — Hybrid Split)
- **5층 구성**:
  1. `Core`: `material_keys` 무기 표면 오라(`0→peak→0`) + `light_keys` 시안 반사광
  2. `Body`: `mesh_sequence`(파도 메시 말림) 또는 `vfx_trails`(`noise` + `edge_color`) + GPU FS `custom_shader`(`shade_custom()` Fresnel/2중 코스틱스/국소 색수차/거품 컷아웃)
  3. `Accent`: `ink_puff`/`sparks` 물보라(`alpha_erosion: 0.55`, `edge_color`, `soft_depth: 0.4`) + `lens.motion_blur: 0.0`
  4. `Env`: `hitstops` + `material_keys`로 바닥 `wet_concrete` 거칠기 감소(`0.75→0.16`)
  5. `Residue`: 물웅덩이 `decal`(`soft_depth: 0.5`, `life_s: 1.8`)
```glsl
// custom_shader 스타터 예시 (--renderer gpu 전용, #version 생략)
vec4 shade_custom() {
  vec3 N = normalize(v_world_norm);
  vec3 V = normalize(u_view_eye - v_world_pos);
  float fresnel = pow(1.0 - max(dot(N, V), 0.0), 3.0);
  float wave = sin(v_uv0.x * 18.0 - u_time * 8.0) * 0.5 + 0.5;
  float foam = smoothstep(0.65, 0.72, wave + fresnel * 0.45);
  vec3 col = mix(u_color_deep, u_color_crest, fresnel) + vec3(foam);
  return vec4(col, clamp(fresnel + foam, 0.0, 1.0));
}
```

## 4. 폭발 (`vfx_explosion` — `vfx_fluid_2d` + 파편)
- **5층 구성**:
  1. `Core`: `light_keys` 섬광(`0→4.2→0`) + 충격 `ring`
  2. `Body`: **`vfx_fluid_2d`**(소용돌이 폭발 연기: `vorticity`, `erode`, `vents`)
  3. `Accent`: `sparks`(`floor_mode: "bounce"`, `gravity: 11.0`) 또는 `kind: "mesh"` 파편
  4. `Env`: `impact_frames`(`shockwave_warp`) + `shake`
  5. `Residue`: 바닥 그을음 `decal`(`soft_depth: 0.5`, `life_s: 2.0`)

## 5. 투사체 (Projectile)
- **5층 구성**: `Core`(탄두 `attach`+`light_keys`) → `Body`(`vfx_trails`, 탄두 광량 `2:1` 이상 우세) → `Accent`(비행 `sparks`/`embers`) → `Env`(착탄 `trigger: {"kind":"on_contact"}` + `shake`) → `Residue`(착탄 `decal` + 연기).

## 6. 빔 / 번개 (`vfx_beam`)
- **5층 구성**:
  1. `Core`: 수렴 `ring`(`size: [0.9, 0.12]`) + `light_keys` 집속→발사→소멸
  2. `Body`: `bolt`(`branches`, `jitter`, `flicker_hz`, `taper_over_life`)
  3. `Accent`: 착탄 `sparks` + 외곽 스파크
  4. `Env`: `hitstops` + 연속 `shake`
  5. `Residue`: 바닥 그을음 `decal` + 잔연 `smoke`

## 7. 오라 / 장판 (`vfx_aura`)
- **5층 구성**:
  1. `Core`: `light_keys` 호흡 광원(`0.9→1.6→0.9`)
  2. `Body`: 지면 공전 `ring`(`soft_depth: 0.4`, `opacity: 0.65`)
  3. `Accent`: 상승 `embers`(`gravity: -1.1`, 저강도)
  4. `Env`: `material_keys` 주인공 림 발광 연동(`emissive` 저강도 맥동)
  5. `Residue`: 바닥 장판 잔광 `decal`(`soft_depth: 0.5`, `opacity: 0.35`, `blend: "alpha"`)

## 8. 포털 / 궁극기 (Portal & Ultimate)
- **5층 구성**: `Core`(`material_keys` 예고 + 다층 `ring`/`light_keys`) → `Body`(`vfx_fluid_2d`/`mesh_sequence` + `ghost_trail`) → `Accent`(대량 `sparks` + `kind: "mesh"`/`ink_puff`) → `Env`(`hitstops` + `impact_frames` + `shake`) → `Residue`(넓은 `decal` + 바닥 거칠기 변화 + 체공 `embers`).

---

## 범용 확장 패턴 4종 (5층 기반 FormFrame 조합)

| 유형 | 5층 FormFrame 조합 (`Core → Body → Accent → Env → Residue`) | 한도·포인트 |
|---|---|---|
| **배리어 / 방어막** | `light_keys` 코어 → `make-model` 반구 + GPU Fresnel `custom_shader` → 피격 `sparks`(`on_hitstop`) → `shake`/`hitstops` → 지면 `ring` 여운 | 경계만 밝혀 내부 캐릭터 차폐 억제 |
| **치유 / 버프** | `light_keys` 코어 → 지면 `ring`(`soft_depth: 0.5`) → 상승 `embers`(`gravity: -1.4`) → `material_keys` 림 발광 → 바닥 은은한 `decal` | 타격감(`hitstops`/`shake`) 대신 `smoothstep` 사용 |
| **빙결 / 바위 파쇄** | `light_keys` 타격점 → `make-model` 얼음/바위 메시 → **`kind: "mesh"` 3D 파편**(`floor_mode: "bounce"`, `align_velocity`) → `hitstops` + `dust` → 바닥 `decal` | 3D 지오메트리 파편과 바닥 반사 결합 |
| **환경 화염 · 안개 · 비** | `point_lights` 화점 → **`vfx_fluid_2d`**(`standing_clear`, `colliders`) → `rain`/`embers` → `atmosphere` 볼류메트릭 → `wet_concrete` 바닥 | `colliders`로 인물이 지날 때 안개가 갈라짐 |

---

## 보강 레시피 4종 (2026-12-09 실측 · 판단 규칙은 [GUIDE.md](GUIDE.md) 5절)

아래 JSON은 키트(`hero_sword.glb`, H = 1.70 m, 30 fps)로 실제 실행한 것이다. 다른 자산에 옮길 때는 길이값에 `H/1.70`을 곱하고, `F+0`(타격 프레임)을 자기 클립 기준으로 바꾼다. 위 1~8절과 범용 4종은 그대로 두고 이 4종을 더한다.

정오표(위 기존 줄은 그대로 두고 여기서 바로잡는다, 2026-12-09 코드 확인):
- 1절 `sparks` `gravity: 6–12`와 4절 `sparks` `gravity: 11.0`은 위로 날아간다. `gravity`는 +Y 가속이므로(`src/vfx.rs:461`) 떨어지는 스파크는 음수(`-9.8`)로 준다. 4절 `sparks`의 `floor_mode: "bounce"`는 `kind:"mesh"` 전용이라 스파크에서는 아무 일도 하지 않는다(`src/vfx.rs:1611-1612`).
- 7절 상승 `embers` `gravity: -1.1`과 범용 '치유/버프'의 `gravity: -1.4`는 실제로 떨어진다. 상승시키려면 양수로 준다.
- 1·2·3절의 `sparks`에 준 `alpha_erosion`은 무시된다. 이 키는 `kind:"smoke"`·`"ink_puff"`에서만 읽힌다(`src/vfx.rs:1189-1194`).

## 9. 다단 폭발 + 흑체 냉각 (`sub_emitters` · Tier A 무료 코어)
- **5층 구성**:
  1. `Core`: 3500K `ring`(`add`, `life_s` 0.1 = 3 f) + `point_lights` `light_keys` 0 → 3.0 → 0(F+0 피크, F+6 소멸). 광량 3.0은 `vfx_explosion` 템플릿 4.2의 0.71배다(VFX 발광과 겹칠 때 0.6~0.75배).
  2. `Body`: 3500K→1800K `sparks` 부모(`life_s` 0.35, `gravity: -9.8`, `count` 42)
  3. `Accent`: 부모의 `expire` 자식 `embers` 1000K→800K(`inherit_velocity: 0.4`, `intensity` = 부모 × 0.47, 양식화 값)
  4. `Env`: 아래로 쏜 `sparks` 부모(`dir: [0,-1,0]`)의 `collision` 자식 = 바닥 튐(`floor_mode`는 `mesh` 전용이라 쓰지 않는다) + `shake`(`frame` 3, `duration_f` 5, `amplitude` 0.05. `frame`·`amplitude`는 `vfx_explosion` 템플릿 값이고 `duration_f`는 템플릿 7보다 짧게 줬다)
  5. `Residue`: 부모의 두 번째 `expire` 자식 흑연기(`smoke`, `blend: "alpha"`, `probability: 0.5`, `gravity: +0.4`로 상승). 배경 sRGB 휘도 47(키트 기본)에서는 4 f만 1000 px 이상 보이므로, 수명의 절반 이상 보이게 하려면 배경 휘도 ≥ 150 앞에서 쓴다(`background: [150,150,155]` 또는 같은 휘도 이상의 배경 이미지·그라디언트, [GUIDE.md](GUIDE.md) 5-3).
- **스키마 주의**: 자식은 1단까지라 색 4단을 직렬로 잇지 못한다. 부모 1개에 `expire` 자식을 병렬로 단다. 자식 `count`를 비우면 24가 들어가므로 `count: 1`을 명시한다. 렌더 구간이 부모 수명 끝보다 먼저 끝나면 `expire` 자식은 나오지 않는다.
```json
{"op":"shot","model":"hero_sword.glb","clip":"Idle","renderer":"cpu","start_frame":0,"end_frame":44,"width":640,"height":360,"tonemap_mode":"agx","camera":{"distance":4.2},"output":"r_blast_blackbody.mp4","vfx_particles":[{"kind":"ring","pos":[1.0,0.9,0.3],"t0":0.1,"blend":"add","color":[[1,0.77,0.54],[1,0.49,0.0]],"intensity":3.4,"size":[0.25,1.6],"life_s":0.1},{"kind":"sparks","pos":[1.0,0.9,0.3],"t0":0.1,"count":42,"speed":6,"gravity":-9.8,"drag":0.6,"intensity":3.2,"color":[[1,0.77,0.54],[1,0.49,0.0]],"life_s":0.35,"size":[0.03,0.012],"sub_emitters":[{"on":"expire","count":1,"inherit_velocity":0.4,"emitter":{"kind":"embers","color":[[1,0.22,0.0],[0.45,0.05,0.0]],"intensity":1.5,"life_s":0.5,"speed":0.3,"gravity":-2.0,"size":[0.012,0.006]}},{"on":"expire","count":1,"probability":0.5,"emitter":{"kind":"smoke","blend":"alpha","color":[[0.1,0.09,0.08],[0.03,0.03,0.03]],"opacity":0.55,"life_s":1.0,"speed":0.2,"dir":[0,1,0],"gravity":0.4,"size":[0.08,0.3]}}]},{"kind":"sparks","pos":[1.0,0.9,0.3],"t0":0.1,"count":16,"dir":[0,-1,0],"spread_deg":45,"speed":4,"gravity":-9.8,"intensity":3.2,"color":[[1,0.77,0.54],[1,0.49,0.0]],"life_s":0.5,"size":[0.03,0.012],"sub_emitters":[{"on":"collision","count":4,"emitter":{"kind":"sparks","color":[[1,0.49,0.0],[0.45,0.05,0.0]],"intensity":2.0,"life_s":0.25,"speed":2.0,"spread_deg":70,"gravity":-9.8,"size":[0.02,0.008]}}]}],"point_lights":[{"id":"blast","pos":[1.0,0.9,0.3],"color":[1,0.77,0.54],"intensity":0,"range":6.5}],"light_keys":[{"frame":2,"point_lights":[{"id":"blast","intensity":0}]},{"frame":3,"point_lights":[{"id":"blast","intensity":3.0}]},{"frame":9,"point_lights":[{"id":"blast","intensity":0}]}],"shake":{"frame":3,"duration_f":5,"amplitude":0.05}}
```
- 실측(CPU): `max_highlight_clipping_pct` 0.9041, `min_figure_ground_contrast` 0.7811(광원 없는 이전 구성 0.7029), `max_vfx_occlusion_ratio` 0.3186, `status` `ok`. 최대 차폐 0.3186은 엔진 경고 0.35 미만이지만 주인공 옆 0.59 * H [1.0 m] 위치의 독립 폭발 값이다. GUIDE 5-1 게이트(주인공 부착 타격)의 피크 몫은 이 레시피에서 재지 않았다. `collision` 자식은 바닥 튐을 더할 뿐이다(광원 없는 이전 구성에서 F+7 바닥 주황 픽셀 650 대 자식 없음 311). 아래로 쏜 부모 스파크는 자식 유무와 무관하게 F+6부터 바닥 아래로 지나가므로, 끊으려면 부모 `life_s`를 바닥 도달 시간(이 구성 0.18 s) 이하로 두거나 `kind:"mesh"` + `floor_mode:"bounce"`를 쓴다([GUIDE.md](GUIDE.md) 5-3). `life_s`를 0.18로 줄이면 VFX 최하단 행이 294~305에 머물고 `max_highlight_clipping_pct`는 0.839가 되지만, `collision` 자식 튐도 약 1/4로 준다(화면 행 ≥ 280 주황 픽셀 중 자식 몫 2512 → 668 px, F+5..F+11). 이 레시피는 튐을 남기려고 0.5를 유지한다. F+0의 링은 `color × intensity`의 모든 채널이 1을 넘어 VFX 픽셀 2748개 중 1563개가 흰색(255,255,255)으로 잘린다. 배경 위 VFX에는 `tonemap_mode`가 걸리지 않는다. 부모가 사라지고 `expire` 자식이 나오는 F+5..F+15에서 버스트 영역 밝기 합은 매 프레임 줄었다(밝기 튐 없음). 링 `intensity` 3.4는 3500K 색이 아니라 백색 핵으로 쓴 값이다. 3500K 색을 남기려면 링과 스파크 모두 `min(color 채널) × intensity` ≤ 1.0(이 시작색이면 ≤ 1.85)으로 둔다([GUIDE.md](GUIDE.md) 5-3 끝).

## 10. 서브프레임 검기 (`ribbon_trails` · Catmull-Rom)
- **규칙**: `sample_fps` = fps × ceil(손 본 최대 프레임 변위 ÷ 0.05 * H), `subdivisions: 2`, 와인드업 반전 뒤에서 시작(`trigger` `bone_speed_above`, 임계 = 손 최대 속도 × 0.6). 키트: 손 최대 변위 0.203 * H/프레임(0.345 m) → 5배 = 150 Hz. 끝단 갈라짐은 `texture`(알파 컷 텍스처)로만 만든다. `alpha_curve`(`pow`)는 꼬리가 사라지는 속도만 정하고(나이 감쇠, 폭 전체 같은 알파), `alpha_erosion`은 쓰지 않는다(트레일에 없는 키).
- 손 변위·속도는 `sample` op로 잰다: `{"op":"sample","model":"<모델>","clip":"<클립>","bones":["hand.R"],"frames":[12,13,14,15,16,17]}`의 프레임 간 거리(× fps = m/s). `sample`은 본 위치만 돌려주므로 `tip_offset` 점(칼끝)은 잴 수 없다. 나눗셈 0.05 * H는 칼끝 0.56 * H인 키트에서 확인한 값이다.
```json
{"op":"shot","model":"hero_sword.glb","clip":"Slash","renderer":"cpu","start_frame":0,"end_frame":17,"width":640,"height":360,"tonemap_mode":"agx","output":"r_slash_ribbon150.mp4","ribbon_trails":[{"bone":"hand.R","tip_offset":[0,0.95,0],"lifetime_frames":6,"sample_fps":150,"subdivisions":2,"color":[0.4,0.8,1.0],"tip_color":[1.6,1.8,2.0],"intensity":2.5,"blend":"add","width_curve":{"kind":"ease_out"},"alpha_curve":{"kind":"pow","power":1.5},"trigger":{"kind":"bone_speed_above","bone":"hand.R","offset":[0,0,0],"threshold":6.0}}]}
```
- 실측(CPU, 면적 오차 = 마지막 프레임 F17에서 240 Hz·`subdivisions` 8 기준 렌더와 회색조 절대차 > 16인 픽셀 ÷ 기준 트레일 픽셀 2695): `result.vfx_triggers[0].fired_frames` `[15]`, 150 Hz 오차 2.2%(120 Hz 3.0%, 90 Hz 4.8%). `sample_fps`를 빼고(30 Hz) `subdivisions`를 4로 올려도 59.9%다(채널 최대차 > 16으로 세면 62.2%):
```json patch=shot
{"output":"r_slash_ribbon30.mp4","ribbon_trails":[{"bone":"hand.R","tip_offset":[0,0.95,0],"lifetime_frames":6,"subdivisions":4,"color":[0.4,0.8,1.0],"tip_color":[1.6,1.8,2.0],"intensity":2.5,"blend":"add","width_curve":{"kind":"ease_out"},"alpha_curve":{"kind":"pow","power":1.5},"trigger":{"kind":"bone_speed_above","bone":"hand.R","offset":[0,0,0],"threshold":6.0}}]}
```

## 11. Speed-Ramp 타격 (`time_scale_keys` + `on_hitstop` + `bone_speed_above`)
- **규칙**: 타격 직전 0.05 s 동안 배율을 1 → 0.25로 내리고(`ease_in_out`), `hitstops[].t`는 출력 시간으로 다시 계산한다: `t = t_a + (τ_hit − τ_a) / s`. 키트: `t_a` 0.5, `τ_a` = 0.45 + 0.05 × 0.625 = 0.48125, `τ_hit` = 18/30 = 0.6, `s` 0.25 → `t` 0.975. 속도 트리거 임계는 그대로 둔다(시뮬 시간 기준).
- 램프가 있으면 타격 정지 동안 파티클도 멈춘다. 정지 중 불티가 계속 흐르는 연출과 램프는 한 샷에서 함께 쓸 수 없다.
```json
{"op":"shot","model":"hero_sword.glb","clip":"Slash","renderer":"cpu","start_frame":0,"end_frame":60,"width":320,"height":180,"output":"r_ramp_hit.mp4","time_scale_keys":[{"t":0,"scale":1},{"t":0.45,"scale":1,"curve":"ease_in_out"},{"t":0.5,"scale":0.25},{"t":1.0,"scale":0.25,"curve":"ease_in_out"},{"t":1.05,"scale":1}],"hitstops":[{"t":0.975,"duration_s":0.1}],"vfx_particles":[{"kind":"sparks","attach":{"actor":0,"bone":"hand.R","offset":[0,0.95,0]},"trigger":{"kind":"on_hitstop"},"count":8},{"kind":"sparks","attach":{"actor":0,"bone":"hand.R","offset":[0,0.95,0]},"trigger":{"kind":"bone_speed_above","bone":"hand.R","offset":[0,0,0],"threshold":6.0},"count":8}]}
```
- 실측: `result.vfx_triggers[].fired_frames` `[29]`(on_hitstop), `[15]`(bone_speed_above), `result.time_warp.integrated_duration_s` 1.525(≥ 클립 1.4 s). 램프 없는 원래 `t` 0.6을 그대로 두면 `on_hitstop`이 F18(시뮬 0.506 s, 타격 2.8 프레임 전)에 터진다:
```json patch=shot
{"output":"r_ramp_hit_stale_t.mp4","hitstops":[{"t":0.6,"duration_s":0.1}]}
```

## 12. 진공 섬광 (`background: "vacuum"`)
- **규칙**: `gravity: 0`, `drag: 0`을 명시한다(기본값이 대기 가정: `sparks` `gravity` -5, `drag` 0.6). `smoke`의 부력 상승은 쓰지 않고 `sparks`·`embers`로 직선 비산을 만든다. 피크 색은 9절과 같은 3500K→1800K이고, `Core`는 9절과 같은 `ring` + `light_keys` 0 → 3.0 → 0이다.
- 판독 프레임: 스파크 속도 6 m/s에서 카메라 거리 4.2 m(2.5 * H)·640×360이면 F+3(F6)까지 모든 스파크가 화면 안(x 349~584, y 30~271 px)이고, F+5(F8)부터 오른쪽·위쪽 끝을 넘는다. 스틸은 F+3 이전에서 뽑는다.
```json
{"op":"shot","model":"hero_sword.glb","clip":"Idle","renderer":"cpu","start_frame":0,"end_frame":12,"width":640,"height":360,"tonemap_mode":"agx","camera":{"distance":4.2},"background":"vacuum","output":"r_vacuum_burst.mp4","point_lights":[{"id":"vflash","pos":[1.0,0.9,0.3],"color":[1,0.77,0.54],"intensity":0,"range":6.5}],"light_keys":[{"frame":2,"point_lights":[{"id":"vflash","intensity":0}]},{"frame":3,"point_lights":[{"id":"vflash","intensity":3.0}]},{"frame":9,"point_lights":[{"id":"vflash","intensity":0}]}],"vfx_particles":[{"kind":"ring","pos":[1.0,0.9,0.3],"t0":0.1,"blend":"add","color":[[1,0.77,0.54],[1,0.49,0.0]],"intensity":3.4,"size":[0.25,1.6],"life_s":0.1},{"kind":"sparks","pos":[1.0,0.9,0.3],"t0":0.1,"count":42,"speed":6,"gravity":0,"drag":0,"intensity":3.2,"color":[[1,0.77,0.54],[1,0.49,0.0]],"life_s":0.35,"size":[0.03,0.012]}]}
```
- 실측(CPU): `min_figure_ground_contrast` 0.8212, `max_vfx_occlusion_ratio` 0.32, `status` `ok`. 기본 `gravity`·`drag`(아래 변형)와의 차이는 `visual_readability` 요약에는 나타나지 않고(두 렌더의 요약 값이 같다) 픽셀에서 보인다: F+5에서 스파크 픽셀 평균 높이 63.9 px 대 77.2 px(진공이 13.3 px 위, 360 px 화면), 두 렌더의 휘도차 > 8 픽셀 7987개, F+9의 화면 안 스파크 픽셀 876 대 1294(진공은 감속 없이 화면을 먼저 벗어난다).
```json patch=shot
{"output":"r_vacuum_default.mp4","vfx_particles":[{"kind":"ring","pos":[1.0,0.9,0.3],"t0":0.1,"blend":"add","color":[[1,0.77,0.54],[1,0.49,0.0]],"intensity":3.4,"size":[0.25,1.6],"life_s":0.1},{"kind":"sparks","pos":[1.0,0.9,0.3],"t0":0.1,"count":42,"speed":6,"intensity":3.2,"color":[[1,0.77,0.54],[1,0.49,0.0]],"life_s":0.35,"size":[0.03,0.012]}]}
```
