# FormFrame Domain Guide: `lookdev` (7 ops)

> **CLI 드릴다운**: `formframe tool domain lookdev --json` | `formframe tool describe --op <op> --fields look_preset,camera,terrain --json` | `formframe tool template cinematic_shot --json`
> **선택적 VFX 연출 가이드(비강제)**: 고퀄리티 이펙트 설계·수치 기준·물/파도 7단 셰이더·증상 처방이 필요할 때만 [vfx/GUIDE.md](vfx/GUIDE.md) ([recipes.md](vfx/recipes.md) · [diagnosis.md](vfx/diagnosis.md)) 및 `tool template vfx_slash|vfx_water_wave|vfx_explosion|vfx_beam|vfx_aura` 참고.
> **선택적 Craft 카드(Opt-In)**: 상업급 품질이 필요할 때만 해당 카드 1~2개를 연다 — [노화·젖음](craft/surface/pbr-aging-wetness.md) · [털·이끼](craft/surface/fur-rug-moss.md) · [수묵·셀](craft/surface/npr-ink-and-cel.md) · [파편](craft/physics/rigid-debris-and-mass.md) · [연기·물](craft/physics/fluid-smoke-and-water.md) · 영상·트레일러·익스테리어는 [00-cinema-playbook](craft/cinematic/00-cinema-playbook.md) 먼저 → [포스트·금속](craft/cinematic/post-chain-and-hero-metal.md) · [하늘·대기·월드](craft/cinematic/sky-atmosphere-and-world.md) · 색인 [craft/INDEX.md](craft/INDEX.md)
> 애드인 분기(Tier S / Tier A): [우주 천체](craft/addins/cosmos-astrophysics.md) · [타격 접촉면](craft/addins/terra-2way-fsi.md)

## 소속 명령 (7개)
- **`shot`**: 단일 스틸 PNG / MP4 / `png_seq` 핵심 렌더러 (CPU 결정론 & `--renderer gpu|auto` OpenGL 가속, 6종 AOV, 시네마틱 `look_preset`/`lens`/`atmosphere`/`terrain`/`instances`, NPR 수묵·셀, 120Hz 물리, 범용 VFX).
- **`start`**: AI 영상 생성기(I2V)용 정사영 3면(`side`/`q45`/`front`) 이미지 + `cameras.json` 생성 (`passes: ["rgb","zebra","curvature"]` 지원).
- **`sheet`**: 6fps + 구간별 키포즈 접촉 시트 PNG.
- **`motion-sheet`**: 경량 CPU 2×2 다각도 모션 궤적 시트 PNG (`[FRONT|RIGHT / TOP|ISO]`, 어니언 스키닝·CoM·경고 마커).
- **`compare`**: 다중 클립/원본 영상 나란히 비교 MP4 + 3D 재투영 오버레이 + 실루엣 차분 히트맵(`diff_silhouette`).
- **`trails`**: 장노출 모션 궤적 + 부위별 정확도·미분기하(`arc_metrics`)·물리 역학(`dynamics`)·`suggested_patches`·오차 히트맵.
- **`shell`**: 단일 호출 Shell Texturing 마스킹 + 2×2 진단 그리드(`shell_diagnostic_grid.png`, OpenGL `0..layers` 인스턴싱/CPU 폴백) + Advisory Metrics + GLB 내보내기(`engine-ready` / `baked-submesh`).

---

## 핵심 옵션 압축 가이드

1. **`look_preset`으로 토큰 80%+ 절감**:
   - PBR/기본: `studio_pbr`, `cinematic_agx`, `night_interior`, `daylight_exterior`, `clay_turntable`, `preview_fast`
   - 시네마틱(Phase 1~3): `cine_golden_hour`, `cine_anamorphic`, `cine_storm`, `cine_epic_exterior`
   - 모델링 진단 / NPR: `modeling_catchlight` (`zebra` + `curvature` 최적화), `ink_wash_drama`, `stylized_cel`, `dark_fantasy_rim`
   - 어떤 프리셋이든 명시한 필드(`quality`, `tonemap_mode`, `lens`, `atmosphere`, `terrain`, `bloom` 등)로 부분 덮어쓰기 가능.
2. **CPU vs GPU 렌더 (`renderer`: `"cpu"` | `"gpu"` | `"auto"`)**:
   - `"auto"`(기본): OpenGL 3.3+ GPU 우선, 사용 불가·다른 샷이 GPU 사용 중이면 CPU 폴백과 `renderer_fallback` 이유 반환(동시 실행 시 선택이 타이밍에 따라 달라짐). 예외는 [GPU 가이드](gpu.md) 참조.
   - `"cpu"`: VRAM 0B, 1스레드=멀티스레드 비트 결정론. `"gpu"`: GPU 사용 불가 시 오류.
3. **시네마틱 환경 & 재질**:
   - `tonemap_mode`: `"aces"` / `"agx"` / `"hable"`, `lens`: `motion_blur`, `halation`, `distortion`, `anamorphic_streaks`, `anamorphic_ghosts`, `dof_anamorphic`, `edge_blur`, `grade`.
   - `atmosphere`: `sun_elevation_deg`, 3D 볼류메트릭 구름(`clouds`), `volumetric_scatter`.
   - `terrain`: Log-polar 절차적 지형(`preset`: `alpine`/`canyon`/`valley`/`dunes`, `bake_shadows`).
   - `instances`: GPU 인스턴싱 스캐터(`scatter`), 명시 `transforms`, `wind_sway`, `crown_shadow`.
   - `material_overrides`: `match`(`*`/`?`), 절차적 `preset`(`hero_metal`, `foliage`, `concrete_wet`, `brushed_steel` 등), `glint_cap`, `emissive`, GPU 전용 `custom_shader`. glTF PNG/JPEG 텍스처와 샘플러도 적용한다.
   - 1인칭: `camera_mode: "first_person"`, `camera.cull_self_head`(기본 true), `show_fp_camera` 절두체 기즈모.
4. **범용 게임 VFX & 자동 트리거 (`trigger`)**:
   - `vfx_trails[]` (`bone` 또는 `from_bone`+`to_bone`), `vfx_particles[]` (`sparks`, `dust`, `embers`, `rain`, `smoke`, `ink_puff`, `ring`, `bolt`, `decal`, `mesh`), `ghost_trail[]`, `impact_frames[]` (`impact_flash` / `shockwave_warp`), `vfx_fluid_2d`, `custom_shader`.
   - `trigger.kind`: `"on_contact"`, `"on_hitstop"`, `"bone_speed_above"` 지정 시 Speed-Ramp(`time_scale_keys`) 및 리타이밍에 자동 동기화.
   - `ribbon_trails[]`(검기·잔상): `bone`(+`to_bone`), `base_offset`/`tip_offset` 두 로컬 점의 월드 궤적을 `sample_fps`(기본 shot fps)로 샘플하고 샘플 사이를 Catmull-Rom `subdivisions`(1~16, 기본 4)개로 보간한 연속 쿼드 스트립. `lifetime_frames`(기본 8)보다 오래된 구간은 사라지고, `width_curve`/`alpha_curve`(`{"kind":"linear"|"ease_out"|"pow","power"}`)가 나이에 따라 폭(중점 기준)과 알파를 줄인다. UV 길이 방향은 최신 0 → 오래된 1. HDR 색은 `color`/`tip_color` × `intensity`. 기존 `vfx_trails`와 같은 리본 스프라이트 경로라 CPU/GPU가 같은 기하를 그린다.
   - `vfx_particles[].sub_emitters[]`: `{on: "collision"|"expire", emitter: {vfx_particles 항목 형식}, count?, inherit_velocity?, probability?}`. 1차 파티클이 바닥(`floor_y`) 또는 `collide_aabb: {min,max}`에 처음 닿는 순간(법선 방향 기본) 또는 수명 끝 위치에서 2차 파티클을 결정론적으로(부모 seed 파생) 1단계만 낸다. 자식 이미터는 `pos`/`attach`/`trigger`/`texture`/`mesh`/중첩 `sub_emitters`를 쓸 수 없다. sub_emitters가 없는 파티클의 결과는 바뀌지 않는다.
5. **진단 센서 (`visual_readability`)**: `shot` 완료 후 `figure_ground_contrast`, `vfx_occlusion_ratio`, `highlight_clipping_pct`를 측정해 저대비/가림 시 `warnings`/`hints` 리포트(No Silent Override).

---

## 대표 레시피

### 레시피 5 — AI 영상기(WAN/VACE/Flow/Kling)용 다중 AOV + 카메라워크 (`shot`)
```json
{
  "op": "shot",
  "actors": [
    { "model": "hero.glb", "clip": "Slash", "offset": [0, 0, 0] },
    { "model": "env_stage.glb", "offset": [0, 0, 0] }
  ],
  "output": "cut01.mp4",
  "width": 1280,
  "height": 720,
  "fps": 30,
  "quality": "balanced",
  "look_preset": "cine_golden_hour",
  "camera_keys": [
    { "frame": 0, "pos": [2.2, 1.4, 3.0], "target": [0, 1.0, 0], "fov_deg": 38, "curve": "ease_in_out" },
    { "frame": 29, "pos": [1.0, 1.2, 2.0], "target": [0, 1.0, 0], "fov_deg": 32 }
  ],
  "shake": { "frame": 12, "duration_f": 5, "amplitude": 0.04 },
  "passes": ["rgb", "alpha", "depth", "normal", "mask", "pose2d"],
  "audio": "slash_sfx.wav",
  "codec": "h264"
}
```

### 레시피 11 — 비트 타임라인 + 120Hz 물리 + 정사영 팔로우 (`shot`)
- `actors[].beats` + `spring_chains` + `cloth_sway` + `camera: {"projection":"ortho", ...}` + `follow_actor` + `chapters`.

### 레시피 13 — 범용 VFX (`bolt`·`decal`·커스텀 PNG 텍스처)
- 푸른 코어 + 어두운 `edge_color` + `noise: 0.75`로 어둠 번개 리본, `bolt`에 `jitter=0, branches=0, flicker_hz=0`이면 직선 레이저, `decal` + `noise: 0` + PNG `texture` + `spin_deg_s`로 회전 마법진을 만든다.

### 레시피 14 — 단일 명령 `shell` (프리셋·파라미터·그리드 해석)
- **실행**: `formframe shell <glb> --preset fur|rug|moss [--fast|--hero] [--exclude-materials eye] [--export out.glb --export-mode engine-ready|baked-submesh] --standalone --json`
- **물리 파라미터**: `layers`(층수)·`length`(길이)·`density`(밀도)·`clump`(뭉침 `0..1`)·`taper`(끝 뾰족함)·`curl`(비틀림)·`flow`/`gravity`(결/처짐)·`ao`(뿌리 암전) + `up_min`/`curvature_weight`(`crevice|edge|both`)/`exclude_*`.
- **2×2 그리드 해석**: **① 3/4** 실루엣 팽창(`length`) → **② Top** 밀도·뭉침(`density`/`clump`) → **③ Grazing** 층간 단면 갈라짐(`layer_step_px_est >= 1.5` 시 `layers`↑/`length`↓) → **④ Mask & Flow** 제외 부위(`eye`) 보호 및 결 확인.
- **내보내기**: `engine-ready`(기본, 리깅/애니메이션 보존 + `_SHELL_MASK` `VEC4` + `extras`/`.shell.json`), `baked-submesh`(활성 삼각형만 분리·스택 + 절차적 `MASK` 머티리얼 + `--max-baked-triangles` 안전 상한).
- **동적 흔들림(`shot --renderer gpu`)**: `engine-ready` `.glb`를 `shot`에 넣으면 120Hz 스프링 관성(이동·회전 휩) + 바람 파동으로 털이 자동 움직임 (`shell_dynamics`: `wind`, `wind_gust`, `stiffness_hz`, `damping`, `inertia_scale`, `material_tint`).
