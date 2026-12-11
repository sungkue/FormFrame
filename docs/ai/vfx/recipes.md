# FormFrame VFX Recipes (Opt-In)

유형별로 어떤 층을 어떻게 쌓는지 보여 주는 가벼운 메모다. 층 개념은 [GUIDE.md](GUIDE.md). 뼈대는 `formframe tool template vfx_<slash|water_wave|explosion|beam|aura> --json`.

값은 시작점이고, 보고 조정한다. 각 줄은 Core → Body → Accent → Env → Residue 순서다.

## 유형별 조합
| 유형 | 조합 |
|---|---|
| 타격 | `ring` + `light_keys` 섬광 → `impact_frames` → `sparks`(`on_hitstop`, 24~40개, 음수 `gravity`) → `hitstops` 4~6f + `shake` + `dust` → `decal` + `embers` |
| 검기·베기 | `material_keys` 발광 예고 + `light_keys` → `vfx_trails`/`ribbon_trails` + `ghost_trail` → `sparks` → `hitstops` + `impact_frames` + `shake` → `decal` |
| 물결·수류 | `material_keys` 오라 + 시안 `light_keys` → `mesh_sequence` 또는 `vfx_trails` + GPU `custom_shader` → `ink_puff` 물보라 → `hitstops` + 바닥 `roughness` 하향 → 물웅덩이 `decal` |
| 폭발 | `light_keys` 섬광 + 충격 `ring` → `vfx_fluid_2d`(`vorticity`, `erode`, `vents`) → `sparks`(음수 `gravity`) 또는 `kind:"mesh"` 파편 → `impact_frames` + `shake` → 그을음 `decal` |
| 투사체 | 탄두 `attach` + `light_keys` → `vfx_trails`(탄두 광량이 트레일보다 우세) → `sparks`/`embers` → 착탄 `on_contact` + `shake` → `decal` + 연기 |
| 빔·번개 | 수렴 `ring` + `light_keys` → `bolt`(`branches`, `jitter`, `flicker_hz`, `taper_over_life`) → 착탄 `sparks` → `hitstops` + `shake` → 그을음 `decal` + `smoke` |
| 오라·장판 | `light_keys` 호흡 → 지면 `ring`(`soft_depth` 0.4) → 상승 `embers`(양수 `gravity`) → `material_keys` 림 발광 → 은은한 `decal` |
| 포털·궁극기 | `material_keys` 예고 + 다층 `ring` → `vfx_fluid_2d`/`mesh_sequence` + `ghost_trail` → 대량 `sparks` + `mesh`/`ink_puff` → `hitstops` + `impact_frames` + `shake` → 넓은 `decal` |
| 배리어 | `light_keys` → `forma` 반구 + Fresnel `custom_shader` → 피격 `sparks` → `shake` → 지면 `ring`. 경계만 밝히면 안쪽 캐릭터가 덜 가려진다 |
| 치유·버프 | `light_keys` → 지면 `ring` → 상승 `embers` → 림 발광 → `decal`. `hitstops`/`shake` 대신 부드러운 곡선 |
| 빙결·바위 파쇄 | `light_keys` → `forma` 메시 → `kind:"mesh"` 파편(`floor_mode:"bounce"`, `align_velocity`) → `hitstops` + `dust` → `decal` |
| 환경 화염·안개·비 | `point_lights` → `vfx_fluid_2d`(`standing_clear`, `colliders`) → `rain`/`embers` → `atmosphere` → `wet_concrete` 바닥 |

`sparks`의 `gravity`는 +Y 가속이므로 떨어지는 스파크는 음수, 상승 `embers`는 양수다. `alpha_erosion`은 `smoke`·`ink_puff`에서만 읽히고 `floor_mode`는 `kind:"mesh"` 전용이다([GUIDE.md](GUIDE.md) 5절).

## GPU 셰이더 스타터 (물결 표면, `--renderer gpu` 전용)
```glsl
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

## 대표 레시피: 다단 폭발 + 흑체 냉각 (`sub_emitters`)
3500K 링과 불티가 터지고, 불티가 식으며 불씨와 흑연기가 나오고, 아래로 쏜 스파크가 바닥 튐을 낳는 구성이다. 색 4단은 부모 하나에 병렬 `expire` 자식으로 만들고, 자식 `count`는 `1`로 명시했다. 링의 `intensity` 3.4는 3500K 색이 아니라 의도한 백색 핵이다. 아래로 쏜 부모 스파크는 바닥을 지나쳐 내려가는데, 튐을 남기려고 `life_s` 0.5를 유지했다. 연기는 어두운 배경에서 잘 안 보인다([GUIDE.md](GUIDE.md) 5-3).

다른 에셋에 옮길 때는 길이값에 `H/1.70`(키트 `hero_sword.glb` 기준)을 곱하고 `F+0`을 자기 클립의 타격 프레임으로 바꾼다.
```json
{"op":"shot","model":"hero_sword.glb","clip":"Idle","renderer":"cpu","start_frame":0,"end_frame":44,"width":640,"height":360,"tonemap_mode":"agx","camera":{"distance":4.2},"output":"r_blast_blackbody.mp4","vfx_particles":[{"kind":"ring","pos":[1.0,0.9,0.3],"t0":0.1,"blend":"add","color":[[1,0.77,0.54],[1,0.49,0.0]],"intensity":3.4,"size":[0.25,1.6],"life_s":0.1},{"kind":"sparks","pos":[1.0,0.9,0.3],"t0":0.1,"count":42,"speed":6,"gravity":-9.8,"drag":0.6,"intensity":3.2,"color":[[1,0.77,0.54],[1,0.49,0.0]],"life_s":0.35,"size":[0.03,0.012],"sub_emitters":[{"on":"expire","count":1,"inherit_velocity":0.4,"emitter":{"kind":"embers","color":[[1,0.22,0.0],[0.45,0.05,0.0]],"intensity":1.5,"life_s":0.5,"speed":0.3,"gravity":-2.0,"size":[0.012,0.006]}},{"on":"expire","count":1,"probability":0.5,"emitter":{"kind":"smoke","blend":"alpha","color":[[0.1,0.09,0.08],[0.03,0.03,0.03]],"opacity":0.55,"life_s":1.0,"speed":0.2,"dir":[0,1,0],"gravity":0.4,"size":[0.08,0.3]}}]},{"kind":"sparks","pos":[1.0,0.9,0.3],"t0":0.1,"count":16,"dir":[0,-1,0],"spread_deg":45,"speed":4,"gravity":-9.8,"intensity":3.2,"color":[[1,0.77,0.54],[1,0.49,0.0]],"life_s":0.5,"size":[0.03,0.012],"sub_emitters":[{"on":"collision","count":4,"emitter":{"kind":"sparks","color":[[1,0.49,0.0],[0.45,0.05,0.0]],"intensity":2.0,"life_s":0.25,"speed":2.0,"spread_deg":70,"gravity":-9.8,"size":[0.02,0.008]}}]}],"point_lights":[{"id":"blast","pos":[1.0,0.9,0.3],"color":[1,0.77,0.54],"intensity":0,"range":6.5}],"light_keys":[{"frame":2,"point_lights":[{"id":"blast","intensity":0}]},{"frame":3,"point_lights":[{"id":"blast","intensity":3.0}]},{"frame":9,"point_lights":[{"id":"blast","intensity":0}]}],"shake":{"frame":3,"duration_f":5,"amplitude":0.05}}
```

## 서브프레임 검기, Speed-Ramp 타격, 진공 섬광
JSON 없이 요점만 적는다. 동작 근거는 [GUIDE.md](GUIDE.md) 5-2, 5-4, 5-5.
- 서브프레임 검기: `ribbon_trails`에 `sample_fps`를 fps의 몇 배(예: 30fps에 150Hz)로, `subdivisions` 2, `trigger: bone_speed_above`(임계 6 m/s쯤)로 와인드업 반전 뒤에서 시작한다. 갈라진 끝은 `texture`로.
- Speed-Ramp 타격: 타격 직전 배율을 1 → 0.25로 내리고(`ease_in_out`), 램프가 있으면 `hitstops[].t`를 `t_a + (τ_hit − τ_a) / s`로 다시 계산한다(예: 0.6 → 0.975).
- 진공 섬광: `background:"vacuum"`에 `gravity:0`, `drag:0`을 명시하고 `sparks`로 직선 비산을 만든다. 색·`ring`·`light_keys`는 위 폭발 레시피와 같다.
