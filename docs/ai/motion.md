# FormFrame Domain Guide: `motion` (13 ops)

> 드릴다운: `formframe tool domain motion --json` | `formframe tool describe --op <op> [--fields a,b.c] [--full] --json` | `formframe tool template multiview_mocap --json`
> 필요할 때만 보는 Craft 카드: [전투 무게·타이밍](craft/motion/combat-weight-timing.md) · [보행·급제동](craft/motion/locomotion-biped-quad.md) · [대기·호흡](craft/motion/alive-secondary-physics.md) · [모캡 정리](craft/motion/mocap-retarget-cleanup.md) · 색인 [craft/INDEX.md](craft/INDEX.md)
> 2차 물리·접촉: [머리카락·천 흔들림](craft/physics/cloth-hair-oscillation.md) · [손-소품 접촉](craft/physics/contact-and-collision.md)

## 소속 명령 (13개)
- **멀티뷰 2D → 3D**: `sync-check`(2D 이벤트 동기화), `triangulate`(아웃라이어 뷰 배제, 4족 몸통 축/좌우 교정), `contact-detect`(접지 구간 `detect`/`plant_all`), `mirror-fix`(좌우 관절 스왑 보정).
- **리타겟·타이밍·루트**: `game-timing`(`tell_s`/`hit_s`/`recovery_s` → `retime` 키), `retarget`(3D 관절 → GLB, 자가 치유·로컬 IK), `align`(영상 PTS 기준 리타임), `root-motion`(`extract`/`in_place`/`keep`).
- **편집·실루엣 캡처·되돌리기**: `clip-edit`(무비디오 `keyposes`, 호흡/시선, 120Hz 2차 물리 `bake_physics`, 레이어/델타/루프/압축), `calibrate-camera`(대기자세 `f0` 패널별 카메라 보정), `silhouette-fit`(스켈레톤 없이 `from_video` 캡처, 3면 Visual Hull, `views2d` 소프트 앵커, 피라미드, 그림자 억제), `sample`(지정 프레임 본 월드 좌표), `undo`(델타 스냅샷 롤백).

## 핵심 기능과 엔진 연동
1. **Unity `Write Defaults = Off`**: `retarget`·`clip-edit`·`align`·`root-motion`·`silhouette-fit`에 `"keep_static_bones": true`를 주면 정지 스킨 본도 2-키 정적 채널로 기록된다.
2. **엔진 이벤트 임베드**: `retarget`과 `clip-edit` 출력 GLB의 애니메이션 `extras.formframe_events`에 `hit_frame`, `hit_s`, `tell_end_frame`, `foot_contacts`가 자동으로 들어간다.
3. **4족 자동 매핑**: `front_left_paw` 키포인트가 있으면 4족 모드(3점 척추 `back_middle`, 골반/머리 `lateral` 롤, 중앙값 스케일, `pole_space: "local"`)로 들어간다.
4. **타격 프레임 보호와 `motion_diff`**: `hit_frame ± hit_protect` 구간은 원본을 지킨다. 모션을 바꾸는 명령은 핵심 본의 `fwd`/`right`/`up` 변위·경고 요약(`motion_diff`)과 `checkpoint_id`를 돌려주고, `undo`로 되돌릴 수 있다.
5. **바인드 포즈 참조**: `"clip": "@rest"`는 클립 없는 바인드 포즈다.
6. **클립 잇기 관성 전환 (`clip-edit.append_clips`, `shot.actors[].beats[].transition_mode`)**: `append_clips: [{clip, transition_mode: "inertialize"|"snap", transition_frames}]`는 같은 모델의 클립을 베이스 뒤에 붙인다(루트 재배치 없음). `inertialize`(기본)는 이음새에서 A 끝 두 프레임과 B 앞 두 프레임으로 본별 위치·회전 오프셋과 속도를 잡고, 5차 다항식(`transition_frames` 뒤 x=v=a=0)으로 B 위에서 소멸시킨다. B[0]은 생략하고 이어 붙인다. `snap`은 B의 모든 프레임을 붙인다. `shot`의 비트는 `transition_mode: "inertialize"` + `transition_frames`(shot fps 기준)로 같은 감쇠를 쓰며 `crossfade_s`와 함께 쓸 수 없다.
7. **애디티브 레이어 (`clip-edit.additive_layers`, `shot.actors[].additive_layers`)**: `[{clip, ref: "first_frame"|"@rest", weight(0~2), bones?, include_children?, loop?, from_frame?, to_frame?}]`. 로컬 델타 `ref⁻¹·clip`을 베이스 위에 가중으로 얹는다(숨쉬기·움찔·시선 미세 회전). 실행 순서는 `additive_layers` → `ik_targets` → `reach_ik`(`hand_to_prop`/`prop_to_hand` 그립). `shot`에서는 로컬 포즈 단계에서 적용돼 `actors[].ik_targets`보다 먼저 평가된다.
   ```json
   {"op":"clip-edit","model":"hero.glb","source_clip":"Idle","clip":"Idle_Combo","output":"out.glb",
    "append_clips":[{"clip":"Swing","transition_mode":"inertialize","transition_frames":8}],
    "additive_layers":[{"clip":"Breathe","ref":"first_frame","weight":0.8,"bones":["Spine1"],"include_children":true}]}
   ```
8. **비트 시작 오프셋과 루트 경계 클램프 (`shot` `beats[].clip_t0` / `actors[].bounds_clamp`)**:
   - `beats[].clip_t0`(초, 기본 `0.0`, 선택적 끝 클램프 `clip_t1`): 클립 재생 시작 시각을 `local_t = clip_t0 + elapsed * speed`로 오프셋한다. `loop`, `chain_root`, `crossfade`, `inertialize` 전환과 같이 쓸 수 있다.
   - `actors[].bounds_clamp`(또는 최상위 `bounds_clamp`): `{"min_x", "max_x", "min_z", "max_z", "margin", "soft_zone", "walls": [{"point":[x,y,z], "normal":[nx,ny,nz], "margin", "soft_zone"}]}`. IK와 `look_at` 평가 전에 액터 루트 XZ(및 벽 평면 부호 거리)에 `soft_zone` 구간 C¹ 소프트 반발과 `margin` 하드 클램프를 걸어 벽·문 관통을 막는다.

---

## 레시피

### 멀티뷰 2D → 3D 추출 + 리타겟
```json
{
  "op": "batch",
  "root_dir": "./out",
  "actions": [{
    "name": "quad_pounce",
    "version": "v1",
    "steps": [
      { "id": "tri", "op": "triangulate", "cameras": "cams.json", "views": { "side": "side.json", "q45": "q45.json", "front": "front.json" } },
      { "id": "contacts", "op": "contact-detect", "tracks": "@tri" },
      {
        "id": "bake",
        "op": "retarget",
        "model": "beast.glb",
        "tracks": "@contacts",
        "clip": "Pounce",
        "fps": 30,
        "timing": { "tell_s": 0.15, "hit_s": 0.40, "recovery_s": 0.35 },
        "clamp_limits": true,
        "resolve_apparel": true,
        "twist_bones": true
      }
    ]
  }]
}
```
양손 무기를 쥐는 동작이면 `retarget.ik_targets`에 `[{"bones":["upper_arm.L","forearm.L","hand.L"],"target_bone":"hand.R","target_offset":[0,0.22,0]}]`를 더한다.

### `clip-edit` 키포즈 합성 · 호흡/시선 · 물리 베이크
```json
{
  "op": "clip-edit",
  "model": "hero.glb",
  "clip": "Slash",
  "output": "slash_baked.glb",
  "frames": 31,
  "keyposes": [
    { "frame": 0, "curve": "anticipation", "torso_tilt_deg": [-6, 15, 0], "ik": [{ "chain": "arm.R", "offset": [-0.15, 0.05, -0.25], "tip_offset": [0, 0.85, 0] }] },
    { "frame": 14, "curve": "overshoot", "root_offset": [0, 0, 0.25], "torso_tilt_deg": [14, -22, 0], "ik": [{ "chain": "arm.R", "target": [0.05, 1.15, 1.1], "tip_offset": [0, 0.85, 0] }] },
    { "frame": 30, "curve": "settle", "torso_tilt_deg": [4, -5, 0] }
  ],
  "breathing": { "chest_deg": 2.0, "loop_safe": true },
  "idle_sway": { "pelvis_shift_m": 0.014, "loop_safe": true },
  "look_at": { "target": [0.0, 1.5, 2.5], "lag_s": 0.14, "neck_share": 0.4 },
  "bake_physics": { "spring_chains": [{ "Bones": ["cape_01", "cape_02"], "Hz": 2.4, "Zeta": 0.25 }], "wind": [0, 0, -1.2], "warmup_s": 0.2 },
  "compress_tol_deg": 0.2
}
```
편집이 적용되는 순서: `source_clip`/`keyposes` → `layer` → `deltas` → `hand_poses` → `breathing`/`idle_sway`/`look_at` → `smooth_spans` → `mirror` → `additive_layers` → `ik_targets` → `loop_blend_frames` → `reach_ik` → `bake_physics` → `morph_keys` → `compress_tol_deg`.

### `clip-edit.reach_ik` 손 도달 IK · 소품 고정 · 그립 포즈
```json
{
  "op": "clip-edit", "model": "hero.glb", "source_clip": "Idle", "clip": "PickCup", "output": "pick_cup.glb", "fps": 30,
  "reach_ik": [
    { "id": "reach", "arm": "right_arm", "prop": "Cup", "prop_anchor": [0, 0.04, 0], "hand_offset": [0, 0.08, 0.02],
      "reach_start": 10, "blend_in_frames": 10, "hold_frames": 20, "blend_out_frames": 8,
      "ik_weight": 1, "elbow_swivel_deg": 5, "finger_overrides": [{ "bone": "RightHandIndex1", "rotation": [0, 0, 0, 1] }],
      "clavicle_assist": true, "grip_pose": { "preset": "cylinder_grip", "curl_strength": 0.8 } },
    { "id": "carry", "arm": "right_arm", "mode": "prop_to_hand", "prop": "Cup", "prop_anchor": [0, 0.04, 0], "hand_offset": [0, 0.08, 0.02],
      "grab_frame": 20, "release_frame": 40, "attach_blend_frames": 2, "after_release": "hold" }
  ],
  "bake_to_clip": true
}
```
- 해석적 Two-Bone IK라 회전만 바뀌고 뼈 길이는 그대로다. `arm`은 휴머노이드 자동 매핑이고, 직접 지정하려면 `bones: [clavicle?, upper, fore, hand]`.
- 목표는 `target_pos` | `prop`+`prop_anchor` | `prop_socket` 중 하나. `hand_offset`(손 로컬 그립점)이 목표에 닿도록 손목을 역산하고, `target_rotation`(월드) 또는 `rel_rotation`(소품 기준)을 손 회전에 반영한다.
- 팔꿈치는 `pole_target`이 없으면 몸통 기준 아래·바깥·약간 뒤로 자동. 팔 길이 `soft_reach`(0.98) 이상에서 지수 감쇠하고, `clavicle_assist`는 90% 이상에서 쇄골을 최대 `max_clavicle_deg`(≤15°) 보조 회전한다. 닿지 않으면 클램프하고 `reach_report[].unreachable_deficit_cm`에 경고가 남는다.
- `palm_clearance_cm`(1.2~1.8 무난): 소품 표면 법선 방향으로 목표를 띄워 관통을 줄인다.
- `prop_to_hand`: `grab_frame..release_frame` 동안 소품을 손 기준으로 따라붙인다(`rel_rotation`이 없으면 grab 시점 상대 회전 유지). grab 이전 `attach_blend_frames` 동안 블렌드하고, 이후 `after_release: hold|return`.
- 타이밍은 두 형식 중 하나만 쓴다. 절대 프레임 `reach_start`/`contact_start`/`contact_end`/`release_end`, 또는 길이 `reach_start`(기본 0) + `blend_in_frames` → `hold_frames` → `blend_out_frames`. 예: 51프레임에서 `5 + 10 / 25 / 8`이면 5·15·40·48. 블렌드는 Cubic Smoothstep + 본별 쿼터니언 slerp.
- `ik_weight`(0..1, 기본 1): 홀드 구간에서 원본 포즈와 IK 포즈를 섞는다. 1 미만이면 일부러 목표에서 떨어진다.
- `elbow_swivel_deg`: 어깨→손목 축 기준으로 팔꿈치 평면을 돌린다. 그립점은 그대로다.
- `finger_overrides` `[{bone, rotation:[x,y,z,w]}]`: 손 하위 본의 절대 로컬 회전. 같은 본의 `grip_pose` 값보다 우선한다.
- `bake_to_clip: true`: 출력 GLB 외에 `<output 이름>.reach_keys.json`에 reach가 쓴 노드의 프레임별 로컬 TRS와 가중치가 남는다(`result.baked_keys`). 1프레임 단위 후수정은 이 값을 참고해 `deltas`로 한다.

### 실루엣 피팅 (`calibrate-camera` → `silhouette-fit`)
- **기존 클립 보정**: `calibrate-camera`(`@cal.cameras`) → `silhouette-fit(source_clip, views2d, keypoint_weight: 0.15, root_first: true, pyramid: [96, 256, 512], part_weights, fit_ik, warm_start, robust_panels, fit_tail, keep_static_bones: true)`.
- **스켈레톤 없는 직접 모캡 (`from_video`)**: `source_clip`을 빼고 `from_video: true`, `use_hull: true`, `auto_limits: true`, `bg_mode: "bilinear"`, `shadow_suppress: true`, `auto_foot_lock: true`, `smooth_sigma: 0.8`을 준다.
