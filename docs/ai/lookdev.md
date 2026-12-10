# FormFrame Domain Guide: `lookdev` (7 ops)

> 렌더·룩 작업 가이드. 세부는 `formframe tool domain lookdev --json`, `formframe tool describe --op <op> --fields look_preset,camera,terrain --json`, 골격은 `formframe tool template cinematic_shot --json`.
> 필요할 때만 여는 카드: VFX [vfx/GUIDE.md](vfx/GUIDE.md) ([recipes](vfx/recipes.md) · [diagnosis](vfx/diagnosis.md)) · [노화·젖음](craft/surface/pbr-aging-wetness.md) · [털·이끼](craft/surface/fur-rug-moss.md) · [수묵·셀](craft/surface/npr-ink-and-cel.md) · [파편](craft/physics/rigid-debris-and-mass.md) · [연기·물](craft/physics/fluid-smoke-and-water.md) · 영상·트레일러는 [00-cinema-playbook](craft/cinematic/00-cinema-playbook.md) · [포스트·금속](craft/cinematic/post-chain-and-hero-metal.md) · [하늘·대기·월드](craft/cinematic/sky-atmosphere-and-world.md) · [우주 천체](craft/addins/cosmos-astrophysics.md) · [타격 접촉면](craft/addins/terra-2way-fsi.md) · 색인 [craft/INDEX.md](craft/INDEX.md)

## 소속 명령
- **`shot`**: 스틸 PNG / MP4 / `png_seq` 렌더러. AOV, `look_preset`/`lens`/`atmosphere`/`terrain`/`instances`, NPR, 120Hz 물리, VFX.
- **`start`**: AI 영상 생성(I2V)용 정사영 3면 이미지 + `cameras.json`.
- **`sheet`**: 6fps 키포즈 접촉 시트 PNG.
- **`motion-sheet`**: 다각도 모션 궤적 시트 PNG.
- **`compare`**: 클립/영상 나란히 비교 MP4.
- **`trails`**: 장노출 모션 궤적 이미지.
- **`shell`**: Shell Texturing(털·러그·이끼) 마스킹과 GLB 내보내기.

## 핵심 원칙
- `look_preset`부터 고르고 필요한 필드만 덮어쓰면 JSON이 짧아진다.
  - 기본: `studio_pbr`, `cinematic_agx`, `night_interior`, `daylight_exterior`, `clay_turntable`, `preview_fast`
  - 시네마틱: `cine_golden_hour`, `cine_anamorphic`, `cine_storm`, `cine_epic_exterior`
  - 모델링 점검·NPR: `modeling_catchlight`, `ink_wash_drama`, `stylized_cel`, `dark_fantasy_rim`
- 렌더러는 `renderer: "auto"`(기본)가 무난하다. GPU를 못 쓰면 CPU로 폴백하고 `renderer_fallback`에 이유가 남는다. `"cpu"`는 결정론, `"gpu"`는 GPU가 없으면 오류. 자세한 건 [gpu.md](gpu.md).
- 시네마틱 룩은 톤맵(`tonemap_mode`: `aces`/`agx`/`hable`), `lens`, `atmosphere`, `terrain`, `instances`, `material_overrides`를 조합한다.
- 1인칭은 `camera_mode: "first_person"`(`camera.cull_self_head` 기본 true, `show_fp_camera`로 절두체 기즈모).

## 시작값 (출발점, 보면서 조정)
| 항목 | 키 |
|---|---|
| 모션 블러 | `lens.motion_blur`: `shutter`, `samples`, `max_px`, 선택 `actor_velocity: true`, `actor_scale: 0..4` |
| 방사 블러 | `lens.radial_blur`: `strength 0..1`, `center [u,v]`, `inner_radius 0..1.5`, `samples 4..32` |
| 그 외 렌즈 | `halation`, `distortion`, `anamorphic_streaks`, `anamorphic_ghosts`, `dof_anamorphic`, `edge_blur`, `grade` |
| 대기 | `atmosphere`: `sun_elevation_deg`, `clouds`, `volumetric_scatter` |
| 지형 | `terrain.preset`: `alpine`/`canyon`/`valley`/`dunes`, `bake_shadows` |
| 인스턴싱 | `instances`: `scatter`, `transforms`, `wind_sway`, `crown_shadow` |
| 재질 | `material_overrides`: `match`(`*`/`?`), `preset`(`hero_metal`, `foliage`, `concrete_wet`, `brushed_steel` 등), `glint_cap`, `emissive`, GPU 전용 `custom_shader` |

- `default_lights`: 기본 `true`. `false`면 CPU·GPU 양쪽에서 암묵적 기본 키/필/림 조명과 기본 앰비언트 필이 모두 꺼지고, 직접 지정한 `point_lights`/`spot_lights`/`light_keys`/`atmosphere`만 씬을 비춘다(완전 암전·호러 연출에 쓴다).

## VFX
- `vfx_trails[]`(`bone` 또는 `from_bone`+`to_bone`), `vfx_particles[]`(`sparks`, `dust`, `embers`, `rain`, `smoke`, `ink_puff`, `ring`, `bolt`, `decal`, `mesh`), `ghost_trail[]`, `impact_frames[]`(`impact_flash`/`shockwave_warp`), `vfx_fluid_2d`, `custom_shader`.
- `trigger.kind`: `on_contact`, `on_hitstop`, `bone_speed_above`를 주면 스피드 램프(`time_scale_keys`)와 리타이밍에 자동으로 맞춰진다.
- `ribbon_trails[]`(검기·잔상): `bone`(+`to_bone`), `base_offset`/`tip_offset` 두 로컬 점의 월드 궤적을 `sample_fps`(기본 shot fps)로 샘플해 Catmull-Rom(`subdivisions` 1~16, 기본 4)으로 잇는다. `lifetime_frames`(기본 8)보다 오래된 구간은 사라지고, `width_curve`/`alpha_curve`(`{"kind":"linear"|"ease_out"|"pow","power"}`)가 나이에 따라 폭과 알파를 줄인다. HDR 색은 `color`/`tip_color` × `intensity`. 기존 `vfx_trails`와 같은 리본 경로라 CPU/GPU 기하가 같다.
- `vfx_particles[].sub_emitters[]`: `{on: "collision"|"expire", emitter, count?, inherit_velocity?, probability?}`. 부모가 바닥(`floor_y`)이나 `collide_aabb: {min,max}`에 처음 닿을 때, 또는 수명이 끝날 때 2차 파티클을 결정론적으로 1단계만 낸다.
  - 엔진 제약: 자식 이미터는 `pos`/`attach`/`trigger`/`texture`/`mesh`/중첩 `sub_emitters`를 쓸 수 없다.
- 번개·레이저·마법진: `bolt`에 푸른 코어 + 어두운 `edge_color` + `noise: 0.75`면 어둠 번개, `jitter=0, branches=0, flicker_hz=0`이면 직선 레이저, `decal` + `noise: 0` + PNG `texture` + `spin_deg_s`면 회전 마법진.

## `shell` 요령
- 실행: `formframe shell <glb> --preset fur|rug|moss [--fast|--hero] [--exclude-materials eye] [--export out.glb --export-mode engine-ready|baked-submesh] --standalone --json`
- 주로 만지는 값: `layers`, `length`, `density`, `clump`(0..1), `taper`, `curl`, `flow`/`gravity`, `ao`, `up_min`, `curvature_weight`(`crevice|edge|both`), `exclude_*`.
- 엔진 제약: 내보내기 `engine-ready`(기본)는 리깅/애니메이션을 보존하고 `_SHELL_MASK` `VEC4` + `extras`/`.shell.json`을 붙인다. `baked-submesh`는 활성 삼각형만 분리해 쌓고 절차적 `MASK` 머티리얼을 쓰며 `--max-baked-triangles` 상한이 있다.
- `engine-ready` `.glb`를 `shot --renderer gpu`에 넣으면 120Hz 스프링 관성과 바람으로 털이 흔들린다(`shell_dynamics`: `wind`, `wind_gust`, `stiffness_hz`, `damping`, `inertia_scale`, `material_tint`).

## 예시: 다중 AOV + 카메라워크 (`shot`)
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
비트 타임라인·120Hz 물리·정사영 팔로우는 `actors[].beats` + `spring_chains` + `cloth_sway` + `camera: {"projection":"ortho"}` + `follow_actor` + `chapters` 조합이다.
