# FormFrame Domain Guide: `motion` (13 ops)

> **CLI 드릴다운**: `formframe tool domain motion --json` | `formframe tool describe --op <op> [--fields a,b.c] [--full] --json` | `formframe tool template multiview_mocap --json`
> **선택적 Craft 카드(Opt-In)**: 상업급 품질이 필요할 때만 해당 카드 1~2개를 연다 — [전투 무게·타이밍](craft/motion/combat-weight-timing.md) · [보행·급제동](craft/motion/locomotion-biped-quad.md) · [대기·호흡](craft/motion/alive-secondary-physics.md) · [모캡 정리](craft/motion/mocap-retarget-cleanup.md) · 색인 [craft/INDEX.md](craft/INDEX.md)
> 2차 물리·접촉: [머리카락·천 흔들림](craft/physics/cloth-hair-oscillation.md) · [손-소품 접촉](craft/physics/contact-and-collision.md)

## 소속 명령 (13개)
- **멀티뷰 2D → 3D**: `sync-check`(멀티뷰 2D 이벤트 동기화), `triangulate`(Leave-One-Out 아웃라이어 뷰 배제 + 4족 동적 몸통 축/좌우 교정), `contact-detect`(접지 구간 검출 `detect`/`plant_all`), `mirror-fix`(좌우 관절 스왑 보정).
- **리타겟·타이밍·루트**: `game-timing`(`tell_s`/`hit_s`/`recovery_s` → `retime` 키), `retarget`(3D 관절 → GLB 리타겟, 자가 치유·로컬 IK), `align`(영상 PTS 기준 리타임), `root-motion`(`extract`/`in_place`/`keep`).
- **편집·실루엣 캡처·트랜잭션**: `clip-edit`(무비디오 `keyposes` 합성, 호흡/시선, 120Hz 2차 물리 GLB 베이크 `bake_physics`, 레이어/델타/루프/압축), `calibrate-camera`(대기자세 `f0` 패널별 카메라 보정), `silhouette-fit`(스켈레톤 없이 `from_video` 직접 캡처 + 3면 Visual Hull + `views2d` 소프트 앵커 + 512px 피라미드 + 그림자 억제), `sample`(지정 프레임 본 월드 좌표 추출), `undo`(Zero-Mesh-Copy 델타 스냅샷 롤백).

## 핵심 규칙 & 엔진 연동
1. **Unity `Write Defaults = Off` 안전 내보내기**: `retarget`·`clip-edit`·`align`·`root-motion`·`silhouette-fit`에 `"keep_static_bones": true`를 지정하면 정지 스킨 본도 2-키 정적 채널로 기록된다.
2. **엔진 이벤트 자동 임베드**: `retarget`과 `clip-edit` 출력 GLB의 애니메이션 `extras.formframe_events`에 `hit_frame`, `hit_s`, `tell_end_frame`, `foot_contacts`가 자동 내장된다.
3. **4족 자동 매핑**: `front_left_paw` 키포인트 존재 시 자동 4족 모드(3점 척추 `back_middle`, 골반/머리 `lateral` 롤, 중앙값 스케일, `pole_space: "local"`)로 진입한다.
4. **타격 프레임 보호 & `motion_diff`**: `hit_frame ± hit_protect`로 타격 포즈 훼손을 막고, 모션 변경 명령은 핵심 본의 `fwd`/`right`/`up` 변위·경고 요약(`motion_diff`)과 `checkpoint_id`를 반환해 `undo`/`motion-sheet`와 폐쇄 루프를 구성한다.
5. **바인드 포즈 참조**: `"clip": "@rest"`는 클립 없는 바인드 포즈를 뜻한다.
6. **클립 잇기 관성 전환 (`clip-edit.append_clips`, `shot.actors[].beats[].transition_mode`)**: `append_clips: [{clip, transition_mode: "inertialize"|"snap", transition_frames}]`는 같은 모델의 클립을 베이스 뒤에 붙인다(루트 재배치 없음). `inertialize`(기본)는 이음새에서 A 끝 두 프레임과 B 앞 두 프레임으로 본별 위치·회전 오프셋과 오프셋 속도를 한 번 잡고, 5차 다항식(x0·v0 유지, `transition_frames` 뒤 x=v=a=0)으로 B 위에서 소멸시킨다. `inertialize`는 B[0]을 생략하고 이어 붙이며 `snap`은 B의 모든 프레임을 붙인다. `shot`의 비트는 `transition_mode: "inertialize"` + `transition_frames`(shot fps 기준)로 같은 감쇠를 쓰며 `crossfade_s`와 함께 쓸 수 없다.
7. **애디티브 레이어 (`clip-edit.additive_layers`, `shot.actors[].additive_layers`)**: `[{clip, ref: "first_frame"|"@rest", weight(0~2), bones?, include_children?, loop?, from_frame?, to_frame?}]`. 로컬 델타 `ref⁻¹·clip`을 베이스 위에 가중으로 덧입힌다(숨쉬기·움찔·시선 미세 회전). **실행 순서: `additive_layers` → `ik_targets` → `reach_ik`(`hand_to_prop`/`prop_to_hand` 그립)**. 그립 정확도는 gate로 확인한다. `shot`에서는 로컬 포즈 단계에서 적용되어 `actors[].ik_targets`보다 먼저 평가된다.
   ```json
   {"op":"clip-edit","model":"hero.glb","source_clip":"Idle","clip":"Idle_Combo","output":"out.glb",
    "append_clips":[{"clip":"Swing","transition_mode":"inertialize","transition_frames":8}],
    "additive_layers":[{"clip":"Breathe","ref":"first_frame","weight":0.8,"bones":["Spine1"],"include_children":true}]}
   ```

---

## 실전 레시피

### 레시피 3 — 멀티뷰 2D → 3D 모션 추출 + 자가 치유 리타겟 + QA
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
      },
      {
        "id": "qa",
        "op": "score",
        "model": "@bake",
        "clip": "Pounce",
        "tracks": "@tri",
        "views2d": { "side": "side.json", "q45": "q45.json", "front": "front.json" },
        "cameras": "cams.json",
        "source_frames": "@bake.result.source_frames"
      }
    ]
  }]
}
```
> 양손 무기 고정 시 `retarget.ik_targets`에 `[{"bones":["upper_arm.L","forearm.L","hand.L"],"target_bone":"hand.R","target_offset":[0,0.22,0]}]` 추가.

### 레시피 4 — `clip-edit` 무비디오 키포즈 합성 · 호흡/시선 · 물리 베이크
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
- **편집 적용 순서**: `source_clip`/`keyposes` → `layer` → `deltas` → `hand_poses` → `breathing`/`idle_sway`/`look_at` → `smooth_spans` → `mirror` → `additive_layers` → `ik_targets` → `loop_blend_frames` → `reach_ik` → `bake_physics` → `morph_keys` → `compress_tol_deg`.

### 레시피 4b — `clip-edit.reach_ik` 손 도달 IK · 소품 고정 · 그립 포즈 (+ 즉시 Gate)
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
  "verify_with_gate": true, "bake_to_clip": true, "auto_apply_safe": true
}
```
- 해석적 Two-Bone IK(회전만 변경 → 뼈 길이 불변). `arm`은 휴머노이드 자동 매핑, 또는 `bones: [clavicle?, upper, fore, hand]`.
- 목표: `target_pos` | `prop`+`prop_anchor` | `prop_socket` 중 하나. `hand_offset`(손 로컬 그립점)이 목표에 정확히 닿도록 손목을 역산하고, `target_rotation`(월드) 또는 `rel_rotation`(소품 기준)을 손 회전에 반영한다.
- 팔꿈치: `pole_target` 미지정 시 몸통(골반→목, 좌우 상완) 기준 아래·바깥·약간 뒤로 자동. 팔 길이 `soft_reach`(0.98) 이상에서 지수 감쇠, `clavicle_assist`는 90% 이상에서 쇄골을 최대 `max_clavicle_deg`(≤15°) 보조 회전. 닿지 않으면 클램프 후 `reach_report[].unreachable_deficit_cm` 경고.
- `palm_clearance_cm`(권장 1.2~1.8): 소품 표면(가장 가까운 삼각형 또는 `surface_normal`) 바깥 법선 방향으로 목표를 띄워 BVH 관통을 막는다.
- `prop_to_hand`: `grab_frame..release_frame` 매 프레임 소품 노드 로컬 트랜스폼을 손 기준으로 다시 계산(`rel_rotation` 미지정 시 grab 시점 상대 회전 고정), grab 이전 `attach_blend_frames` 동안 블렌드, 이후 `after_release: hold|return`.
- `verify_with_gate: true` → 출력 GLB에 `score` gate(뼈 길이·메쉬 관통·자동 `grip_checks`)를 돌려 `result.gate`(≤1800 bytes) 반환. `compress_tol_deg`와 함께 쓰면 접촉 정확도 경고.
- **타이밍 두 형식(혼용 금지)**: 절대 프레임 `reach_start`/`contact_start`/`contact_end`/`release_end` 또는 길이 `reach_start`(기본 0) + `blend_in_frames` → `hold_frames` → `blend_out_frames`(프레임 간격 수). 예: 51프레임에서 `5 + 10 / 25 / 8` → 5·15·40·48. 블렌드는 Cubic Smoothstep + 본별 쿼터니언 slerp.
- **`ik_weight`**(0..1, 기본 1): 홀드 구간에서 원본 포즈와 IK 포즈를 본별 로컬 slerp로 섞는다(0.5 = 정확한 중간). 1 미만이면 의도적으로 목표에서 떨어지므로 자동 `grip_checks`를 생략하고 경고를 남긴다.
- **`elbow_swivel_deg`**: 어깨→손목 목표 축 기준으로 팔꿈치 평면을 회전(오른손 법칙). `pole_target`/자동 폴 위에 더해지며 그립점은 그대로다.
- **`finger_overrides`** `[{bone, rotation:[x,y,z,w]}]`: 손 하위 본의 절대 로컬 회전. 같은 본의 `grip_pose` 프리셋 값을 항상 대체한다(`grip_pose` 없이도 동작).
- **`bake_to_clip: true`**: 출력 GLB(표준 키프레임) 외에 `<output 이름>.reach_keys.json`에 reach가 쓴 모든 노드(체인·손가락·운반 소품)의 프레임별 로컬 TRS와 엔트리별 가중치를 남긴다(`result.baked_keys`). 1프레임 단위 후수정은 이 값을 보고 `deltas`로 한다.
- **`auto_apply_safe`**(기본 `false`, `verify_with_gate` 필요): 관통이 남으면 기본값은 `result.suggested_patches`(`palm_clearance_cm_delta`)만 돌려주고 씬을 고치지 않는다. `true`면 최대 3단계로 `palm_clearance_cm`(+0.2~1.5 cm)와 `elbow_swivel_deg`(±5°)를 조정해 매번 Gate로 재검증하고 `result.auto_corrections`에 기록한다(임시 파일 → 최종 출력 게시, 기존 파일 덮어쓰기 없음).

### 레시피 9 & 10 — 실루엣 피팅 (`calibrate-camera` → `silhouette-fit`)
- **기존 클립 보정**: `calibrate-camera` (`@cal.cameras`) → `silhouette-fit(source_clip, views2d, keypoint_weight: 0.15, root_first: true, pyramid: [96, 256, 512], part_weights, fit_ik, warm_start, robust_panels, fit_tail, keep_static_bones: true)`.
- **스켈레톤 없는 직접 모캡 (`from_video`)**: `source_clip` 생략 + `from_video: true`, `use_hull: true`, `auto_limits: true`, `bg_mode: "bilinear"`, `shadow_suppress: true`, `auto_foot_lock: true`, `smooth_sigma: 0.8`.
