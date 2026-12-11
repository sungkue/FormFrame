# motion

op·필드: `formframe tool domain motion --json`, `formframe tool describe --op <op> --json`. 시간축·이름 참조: [CONTRACT.md](CONTRACT.md).

## `clip-edit` 적용 순서

`source_clip`·`keyposes`·`locomotion` 중 하나(`locomotion`은 다른 원본과 함께면 오류) → `retime` → `append_clips` → `layer` → `deltas` → `hand_poses` → `breathing`·`idle_sway`·`look_at` → `smooth_spans` → `solve_6dof` → `mirror` → `additive_layers` → `ik_targets` → `loop_blend_frames` → `reach_ik` → `bake_physics`. `morph_keys`는 본 포즈가 아니라 모프 가중치 채널이다.

## 알고리즘

| 항목 | 엔진 동작 |
|---|---|
| `append_clips` `transition_mode: "inertialize"`(기본) | 앞 클립 끝 두 프레임과 붙일 클립 앞 두 프레임으로 본별 위치·회전 오프셋과 속도를 잡고, 5차 Hermite(`x0`·`v0` 유지, `transition_frames` 뒤 x = v = a = 0, 기본 8프레임)로 붙인 클립 위에서 줄인다. 붙인 클립의 첫 프레임은 버린다. `snap`은 모든 프레임을 붙인다. 루트 위치는 다시 맞추지 않는다 |
| `additive_layers` | 본별 `t = base.t + (clip.t − ref.t)·w`, `q = base.q · slerp(I, ref.q⁻¹·clip.q, w)`. `ref`: `first_frame`(기본) 또는 `@rest` |
| `shot` `beats[]` 클립 시각 | 비트 안 경과 `u = clamp(t − t0, 0, t1 − t0)`, 클립 시각 = `clip_t0 + u·speed`. `loop`가 아니면 `min(clip_t1, 클립 길이)`에서 멈춘다. `loop`면 `clip_t1`이 있을 때 `[clip_t0, clip_t1)`, 없을 때 클립 전체 길이로 감는다 |
| `reach_ik` 타이밍 | 절대 프레임(`reach_start`·`contact_start`·`contact_end`·`release_end`)과 길이(`blend_in_frames`·`hold_frames`·`blend_out_frames`) 중 한 형식만 받는다. 섞으면 오류 |
| `reach_ik` `bake_to_clip: true` | 출력 GLB 옆에 `<출력 이름>.reach_keys.json`을 쓴다. 파일이 이미 있으면 오류 |
| 엔진 이벤트 | `retarget`은 `hit_frame`·tell·발 접지가 있으면 애니메이션 `extras.formframe_events`에 `tell_end_frame`, `hit_frame`, `hit_s`, `foot_contacts`를 쓴다. `clip-edit`은 원본 클립의 이 값을 가져와 프레임을 출력 fps로 다시 매기고, `mirror`에서 좌우 `foot_contacts`를 바꾼다. 원본에 이벤트가 없으면 `config.hit_frame`(→ `hit_frame`, `hit_s`)·`config.tell_frames`(→ `tell_end_frame`)를 쓰고, 프레임 수 이상인 값은 버리고 `adjusted` `config.<key>`(`outside_clip`). shot은 이 이벤트를 이름 시각 `<label>:<event>`로 쓴다 |
| `look_at.mode` (shot·`clip-edit`) | `additive`(기본): 클립 머리 포즈에 더한다, 키 사이 표적은 선형. `aim`: 절대 최단 호 풀이 |
| `sample` | 기본 `fps` = 클립 원본 fps(알 수 없거나 actor면 30), 본 = pelvis·chest·head·hand.L/R·foot.L/R·꼬리 끝(있는 것), 프레임 = 0..=round(길이·fps). `channels`·`summary`가 없으면 `[{본:[x,y,z]}]`(model 공간). 아니면 `{space, fps, bones, resolved, cols, rows, summary?}`: `clip`은 model 공간, `actor`는 shot과 같은 Timeline을 거친 world 공간. 반올림 pos·fwd·up 1e-3, ypr 0.1°, vel 0.01. `vel` = t ± 0.5/fps 중앙 차분(끝은 한쪽). `ypr`은 도, 레스트 캐릭터 프레임 기준 q = R_up(yaw)·R_right(pitch)·R_front(roll). 접지 = 높이 ≤ `height_m`(0.035)·속도 ≤ `speed_mps`(0.6), `ground_y`가 없으면 본별 바닥 중 최저(`summary.ground_y`). 평가하지 않는 actor 필드는 `adjusted` `actor.<k>`(`not_evaluated_in_sample`), `summary` 없는 `contact`는 `summary_off` |
| `locomotion` | parse → Body 역할 → 클립 측정 → plan → 체인 → 포즈 합성 → 측정. 모델 공간 Y-up, yaw = +Y 축 라디안(0 = +Z), 몸 벡터 `[right, forward]`. shot 액터: `locomotion.fps`(기본 60), g 9.81, 기본 원본 `@locomotion`, 보고 `locomotion_report`. `clip-edit`: 그 fps(기본 30), g = 9.81 / `meters_per_unit`, 보고 `result.locomotion`. `report`: `full`(기본) / `compact` = `moves`·`limits`·`slide`·`reach`. 한계(가속·횡가속·코너·yaw·lunge)에 막힌 값은 `limits` 행 `[what, field, t0, t1, want, used]`. 플래너 상수는 모두 `tuning` 키(기본값은 스키마), 쓴 값은 `derived.tuning` |
| `locomotion` `moves` 열 | `t0`·`t1` = 이동 전체(제자리 회전 포함) |
| ↳ `turn_s` | 이 이동 중 제자리 회전 시간 s(경로 이동 앞 회전 포함) |
| ↳ `v_mean` | `dist_m / (t1 − t0 − turn_s)` m/s, 이동 시간이 0이면 null |
| ↳ `leg_m` | 보행이 쓰는 다리 길이 h = 지지 다리 엉덩이 관절의 레스트 평균 높이 m (Fr, 보폭 기준) |
| ↳ `stride_leg` | `stride_m / leg_m` |
| ↳ `hip_drop`·`hip_drop_at_s` | 이동 중 엉덩이 관절이 레스트 높이보다 가장 많이 내려간 양 / `leg_m`, 그 시각 s |
| ↳ `knee_max_deg`·`knee_max_at_s` | 접지한 다리의 무릎 굽힘(허벅지-정강이 각) 중 레스트보다 가장 큰 증가 °, 그 시각 s |
| ↳ `root_shift_m` | 루트가 계획된 몸 경로 위치에서 수평으로 가장 멀리 옮겨진 거리 m (COM 맞춤, `tuning.com_iters` 0이면 끔) |
| ↳ `tilt_max_deg` | 루트 위 축이 레스트 위 축에서 가장 크게 기운 각 ° (`style.bank`·`style.pitch_lean`) |
| ↳ `end_split_m` | 이동 마지막 프레임에서 지지 발 쌍의 수평 거리 − 레스트 거리 중 절댓값이 가장 큰 값 m(부호 있음) |
| `triangulate` 4족 | 키포인트에 `front_left_paw`가 있으면 4족 경로로 푼다 |
| 되돌리기 | 모션을 바꾸는 op가 `output`을 쓰면 결과에 `checkpoint_id`가 붙고(데몬 안 델타 스냅숏), `undo`가 그 스냅숏으로 되돌린다 |
