# 전투 동작의 무게감과 타이밍
> 근접 타격 | op: `clip-edit`, `score`, `shot`, `motion-sheet` | 선행 무렌더 게이트: `score` gate | 경계: `docs/ai/motion.md`

## 1단 — 의도 스위치 (3D Creative Coordinates)
`[매체·연출 톤]` 사실 / 반응형, `[카메라 거리·스케일]` 전신 1.7m(`H`), `[질량·에너지 등급]` 중량 / 경량, `[런타임 환경 체크]` Free Core.

| 좌표 | 예비 | 정지 | 타격 구간 | 손 최고속 | 골반 z | 시간 |
|---|---|---|---|---|---|---|
| 사실·중량 | 20f, 1.0m=0.59 * H | 4f | 16f | 2.74 m/s F39 | 0.17m=0.1 * H | 1.0배 |
| 반응형·경량 | 10f, 0.5m=0.29 * H | 1f | 14f | 2.01 m/s F25 | 0.14m=0.082 * H | 1.6/2.0/0.7배 |

## 2단 — 강약 배분표 (Precision Focus 20% vs Economy & Cheat 80%)
| 구분 | 구간 | 기준 |
|---|---|---|
| 20% | 예비 끝 | 팔꿈치 `pole` 고정 |
| 20% | 타격 F ±2f | 골반 최고속이 손보다 7~8f 앞 |
| 20% | 재착지 | `foot_slide_cm` ≤ 1 |
| 80% | 스윙 중간 | 키 1개 + `smooth_spans` σ2.5 |
| 80% | 속도감 | `shot` 시간·트레일 |
80% 행에 재시도 턴을 쓰지 않는다.

## 3단 — 자유도 분리 바닥선 (Locked vs Free DoF & Solver Reality)
| 축 | Locked | Free | 키 |
|---|---|---|---|
| 디딤발 발목 xyz | 접지 구간 | - | `ik_targets` + `from_frame`/`to_frame` |
| 발 yaw | - | 골반 yaw 추종(`src/kinematics.rs:52`) | `root_rot_deg` |
| 무릎 평면 | - | `pole` 없으면 유지(`src/kinematics.rs:40`) | 키포즈 `ik[].pole` |
| 회전 중 뒷발 | F25~43 해제 | 들기 0.105m=0.062 * H | `ik_targets` 2개 |

- `foot_slide`는 접지(≤0.035m=0.021 * H) 중 `foot.*` 수평 변위만 잰다(`src/quality.rs:918-933`), yaw·toe 제외. 두 발목 잠금 + yaw −15/−50° → 다리 MESH_PEN 0.5/6.2cm, 해제 → FOOT_SLIDE 17cm.
- 증거: 뒷발 들기 전 골반 z +0.03m=0.018 * H(아니면 COM_DRIFT 18.4), 다리 `pole` 회전(무릎-발끝 50°→≤3°).
- JITTER = Δ속도×fps(`src/quality.rs:863`), gate 35 m/s². `impact_frames`는 ±2f POPPING만 면제(`src/dynamics/kinetics.rs:97`).
- 예외: 스미어 `hand.R` +0.05m=0.029 * H(BONE_STRETCH 20.7%) → `allow_bone_stretch`(`src/quality.rs:884`), 다운 → `allow_fall`(`:631`). 임계 상향 금지.

## 4단 — 유파 대립 축 & 연동 보상 공식 (Rival Axes & Coupled Formulas)
[축 A: 사실주의] 컷신, 타격/예비 손 속도 1.25배. [축 B: 반응형] 플레이어 공격, 1.06배.
- [축 A] If 몸통·팔 키 동시 → `reversed` → Must 몸통 키를 타격 6f 전에 + 손 목표 경로 25% → `sequential`(골반 F30.5, 손 F38.6).
- [축 A] If yaw ≥15° + 두 발목 잠금 → Must 뒷발 구간 분리 재착지 0.25m=0.147 * H + 골반 z +0.03m + 다리 `pole`.
- [축 B] If 선딜 `retime` 24f→10f → JITTER 30.8→72.1 → Must 선딜 진폭 0.5m + `time_scale_keys` 2.0배 + `hitstops` 0.1s.
- [축 B] If 선딜 팔 접힘 관통 2.3~3.2cm → Must `pole [-1,-0.6,0]`.
- If 팔로스루 중심선 넘음 → Torso 관통 4.4~6.2cm → Must 손 x −0.15m.
- 패링: `reversed` 정답, gate PASS.
- `append_clips`: `snap` JITTER 279.8 → `inertialize`(`src/anim_layers.rs:43`) 0. `additive_layers` PASS.

## 5단 — 감독 피드백 → 센서 처방 → 진단 시트 (Critique → Sensor Fix → Sheet)
1패스

| 불만 | 센서 | 패치 |
|---|---|---|
| "타격이 가벼워" | `kinetic_chains` ≠ `sequential` | 몸통 키 −6f |
| "팔이 몸통을 뚫어" | `MESH_PEN` > 0.3cm | 손 x + `pole` |
| "발이 스케이트 타" | `FOOT_SLIDE` > 1cm | `ik_targets` |
| "발이 시멘트에 박힌 듯 어색해" | 다리 `MESH_PEN`, `COM_DRIFT` | 구간 분리 + 골반 z |
| "동작이 뚝뚝 끊겨/튀어" | `JITTER` > 35 | `smooth_spans` σ2.5 |

```json result=score
{"status": "FAIL"}
```
```json
{
 "op":"clip-edit",
 "model":"hero.glb",
 "clip":"SlashA",
 "output":"cwt_a.glb",
 "fps":30,
 "frames":71,
 "keyposes":[
  {"frame":0,"curve":"hold","root_offset":[0,-0.06,0],"ik":[{"chain":"arm.L","target":[0.24,0.88,0.03],"pole":[1,-0.3,0]},{"chain":"arm.R","target":[-0.24,0.88,0.03],"pole":[-1,-0.3,0]}]},
  {"frame":4,"curve":"ease_in_out","root_offset":[0,-0.06,0],"ik":[{"chain":"arm.L","target":[0.24,0.88,0.03],"pole":[1,-0.3,0]},{"chain":"arm.R","target":[-0.24,0.88,0.03],"pole":[-1,-0.3,0]}]},
  {"frame":14,"curve":"ease_in_out","root_offset":[0,-0.06,-0.02],"torso_tilt_deg":[-4,10,0],"ik":[{"chain":"arm.L","target":[0.28,0.98,0.15],"pole":[1,-0.3,0]},{"chain":"arm.R","target":[-0.5,1.25,0.2],"pole":[-1,-0.3,0]}]},
  {"frame":24,"curve":"hold","root_offset":[0,-0.06,-0.05],"torso_tilt_deg":[-8,20,0],"ik":[{"chain":"arm.L","target":[0.3,1.05,0.25],"pole":[1,-0.3,0]},{"chain":"arm.R","target":[-0.38,1.75,-0.05],"pole":[-1,-0.3,0]}]},
  {"frame":28,"curve":"ease_in_out","root_offset":[0,-0.06,-0.05],"torso_tilt_deg":[-8,20,0],"ik":[{"chain":"arm.L","target":[0.3,1.05,0.25],"pole":[1,-0.3,0]},{"chain":"arm.R","target":[-0.38,1.75,-0.05],"pole":[-1,-0.3,0]}]},
  {"frame":33,"curve":"ease_in_out","root_offset":[0,-0.12,0.12],"torso_tilt_deg":[12,-6,0],"ik":[{"chain":"arm.L","target":[0.3,1.025,0.175],"pole":[1,-0.3,0]},{"chain":"arm.R","target":[-0.3225,1.55,0.1],"pole":[-1,-0.3,0]}]},
  {"frame":44,"curve":"ease_in_out","root_offset":[0,-0.12,0.12],"torso_tilt_deg":[15,-10,0],"ik":[{"chain":"arm.L","target":[0.3,0.95,-0.05],"pole":[1,-0.3,0]},{"chain":"arm.R","target":[-0.15,0.95,0.55],"pole":[-1,-0.3,0]}]},
  {"frame":54,"curve":"ease_in_out","root_offset":[0,-0.13,0.13],"torso_tilt_deg":[18,-12,0],"ik":[{"chain":"arm.L","target":[0.3,0.95,-0.05],"pole":[1,-0.3,0]},{"chain":"arm.R","target":[-0.15,0.85,0.45],"pole":[-1,-0.3,0]}]},
  {"frame":70,"root_offset":[0,-0.06,0],"ik":[{"chain":"arm.L","target":[0.24,0.88,0.03],"pole":[1,-0.3,0]},{"chain":"arm.R","target":[-0.24,0.88,0.03],"pole":[-1,-0.3,0]}]}],
 "ik_targets":[
  {"bones":["thigh.L","shin.L","foot.L"],"target_pos":[0.12,0.075,0.2]},
  {"bones":["thigh.R","shin.R","foot.R"],"target_pos":[-0.12,0.075,-0.16]}],
 "smooth_spans":[{"from_frame":0,"to_frame":70,"sigma":2.5}]
}
```
```json
{"op":"score","model":"cwt_a.glb","clip":"SlashA","output_mode":"gate"}
```
```json
{
 "op":"clip-edit",
 "model":"cwt_a.glb",
 "clip":"SlashB",
 "output":"cwt_ab.glb",
 "fps":30,
 "frames":51,
 "keyposes":[
  {"frame":0,"curve":"hold","root_offset":[0,-0.06,0],"ik":[{"chain":"arm.L","target":[0.24,0.88,0.03],"pole":[1,-0.3,0]},{"chain":"arm.R","target":[-0.24,0.88,0.03],"pole":[-1,-0.6,0]}]},
  {"frame":4,"curve":"ease_in_out","root_offset":[0,-0.06,0],"ik":[{"chain":"arm.L","target":[0.24,0.88,0.03],"pole":[1,-0.3,0]},{"chain":"arm.R","target":[-0.24,0.88,0.03],"pole":[-1,-0.6,0]}]},
  {"frame":9,"curve":"ease_in_out","root_offset":[0,-0.06,-0.02],"torso_tilt_deg":[-4,10,0],"ik":[{"chain":"arm.L","target":[0.28,0.98,0.15],"pole":[1,-0.3,0]},{"chain":"arm.R","target":[-0.36,1.09,0.1],"pole":[-1,-0.6,0]}]},
  {"frame":14,"curve":"hold","root_offset":[0,-0.07,-0.02],"torso_tilt_deg":[-4,12,0],"ik":[{"chain":"arm.L","target":[0.3,1.05,0.25],"pole":[1,-0.3,0]},{"chain":"arm.R","target":[-0.45,1.32,0.08],"pole":[-1,-0.6,0]}]},
  {"frame":15,"curve":"ease_in_out","root_offset":[0,-0.07,-0.02],"torso_tilt_deg":[-4,12,0],"ik":[{"chain":"arm.L","target":[0.3,1.05,0.25],"pole":[1,-0.3,0]},{"chain":"arm.R","target":[-0.45,1.32,0.08],"pole":[-1,-0.6,0]}]},
  {"frame":20,"curve":"ease_in_out","root_offset":[0,-0.12,0.12],"torso_tilt_deg":[12,-6,0],"ik":[{"chain":"arm.L","target":[0.3,1.025,0.175],"pole":[1,-0.3,0]},{"chain":"arm.R","target":[-0.375,1.2275,0.1975],"pole":[-1,-0.6,0]}]},
  {"frame":29,"curve":"ease_in_out","root_offset":[0,-0.12,0.12],"torso_tilt_deg":[15,-10,0],"ik":[{"chain":"arm.L","target":[0.3,0.95,-0.05],"pole":[1,-0.3,0]},{"chain":"arm.R","target":[-0.15,0.95,0.55],"pole":[-1,-0.6,0]}]},
  {"frame":35,"curve":"ease_in_out","root_offset":[0,-0.13,0.13],"torso_tilt_deg":[18,-12,0],"ik":[{"chain":"arm.L","target":[0.3,0.95,-0.05],"pole":[1,-0.3,0]},{"chain":"arm.R","target":[-0.15,0.85,0.45],"pole":[-1,-0.6,0]}]},
  {"frame":50,"root_offset":[0,-0.06,0],"ik":[{"chain":"arm.L","target":[0.24,0.88,0.03],"pole":[1,-0.3,0]},{"chain":"arm.R","target":[-0.24,0.88,0.03],"pole":[-1,-0.6,0]}]}],
 "ik_targets":[
  {"bones":["thigh.L","shin.L","foot.L"],"target_pos":[0.12,0.075,0.2]},
  {"bones":["thigh.R","shin.R","foot.R"],"target_pos":[-0.12,0.075,-0.16]}],
 "smooth_spans":[{"from_frame":0,"to_frame":50,"sigma":2.5}]
}
```
```json
{"op":"score","model":"cwt_ab.glb","clip":"SlashB","output_mode":"gate"}
```
```json result=score
{"status": "PASS"}
```
```json
{
 "op":"shot",
 "model":"cwt_ab.glb",
 "clip":"SlashB",
 "frame":15,
 "width":640,
 "height":360,
 "look_preset":"studio_pbr",
 "output":"cwt_b.png",
 "camera":{"pos":[-2.0,1.4,2.4],"target":[0,1.05,0.2],"fov_deg":40},
 "ribbon_trails":[
  {"bone":"hand.R","base_offset":[0,0,0],"tip_offset":[0,0.5,0],"lifetime_frames":6,"color":[1.0,0.8,0.5],"intensity":4,"blend":"add","opacity":1}],
 "time_scale_keys":[{"t":0,"scale":1.6,"curve":"hold"},{"t":0.3,"scale":2.0,"curve":"hold"},{"t":0.5,"scale":0.7,"curve":"hold"}],
 "hitstops":[{"t":0.47,"duration_s":0.1}]
}
```
```json
{
 "op":"clip-edit",
 "model":"cwt_ab.glb",
 "clip":"SlashP",
 "output":"cwt_abp.glb",
 "fps":30,
 "frames":71,
 "keyposes":[
  {"frame":0,"curve":"hold","root_offset":[0,-0.06,0],"ik":[{"chain":"arm.L","target":[0.24,0.88,0.03],"pole":[1,-0.3,0]},{"chain":"arm.R","target":[-0.24,0.88,0.03],"pole":[-1,-0.3,0]},{"chain":"leg.R","target":[-0.12,0.075,-0.16],"pole":[0,0,1]},{"chain":"leg.L","target":[0.12,0.075,0.2],"pole":[0,0,1]}]},
  {"frame":4,"curve":"ease_in_out","root_offset":[0,-0.06,0],"ik":[{"chain":"arm.L","target":[0.24,0.88,0.03],"pole":[1,-0.3,0]},{"chain":"arm.R","target":[-0.24,0.88,0.03],"pole":[-1,-0.3,0]},{"chain":"leg.R","target":[-0.12,0.075,-0.16],"pole":[0,0,1]},{"chain":"leg.L","target":[0.12,0.075,0.2],"pole":[0,0,1]}]},
  {"frame":14,"curve":"ease_in_out","root_offset":[0,-0.06,-0.02],"torso_tilt_deg":[-4,10,0],"ik":[{"chain":"arm.L","target":[0.28,0.98,0.15],"pole":[1,-0.3,0]},{"chain":"arm.R","target":[-0.5,1.25,0.2],"pole":[-1,-0.3,0]},{"chain":"leg.R","target":[-0.12,0.075,-0.16],"pole":[0,0,1]},{"chain":"leg.L","target":[0.12,0.075,0.2],"pole":[0,0,1]}]},
  {"frame":24,"curve":"hold","root_offset":[0,-0.06,0.03],"torso_tilt_deg":[-4,20,0],"ik":[{"chain":"arm.L","target":[0.3,1.05,0.25],"pole":[1,-0.3,0]},{"chain":"arm.R","target":[-0.38,1.75,-0.05],"pole":[-1,-0.3,0]},{"chain":"leg.R","target":[-0.12,0.075,-0.16],"pole":[0,0,1]},{"chain":"leg.L","target":[0.12,0.075,0.2],"pole":[0,0,1]}]},
  {"frame":28,"curve":"ease_in_out","root_offset":[0,-0.06,0.03],"torso_tilt_deg":[-4,20,0],"ik":[{"chain":"arm.L","target":[0.3,1.05,0.25],"pole":[1,-0.3,0]},{"chain":"arm.R","target":[-0.38,1.75,-0.05],"pole":[-1,-0.3,0]},{"chain":"leg.R","target":[-0.09,0.13,-0.16],"pole":[0,0,1]},{"chain":"leg.L","target":[0.12,0.075,0.2],"pole":[0,0,1]}]},
  {"frame":33,"curve":"ease_in_out","root_offset":[0,-0.12,0.12],"torso_tilt_deg":[12,-6,0],"ik":[{"chain":"arm.L","target":[0.3,1.025,0.175],"pole":[1,-0.3,0]},{"chain":"arm.R","target":[-0.3225,1.55,0.1],"pole":[-1,-0.3,0]},{"chain":"leg.R","target":[0.02,0.18,-0.155],"pole":[0,0,1]},{"chain":"leg.L","target":[0.12,0.075,0.2],"pole":[0,0,1]}],"root_rot_deg":[0,-25.0,0]},
  {"frame":44,"curve":"ease_in_out","root_offset":[0,-0.12,0.12],"torso_tilt_deg":[15,-10,0],"ik":[{"chain":"arm.L","target":[0.3,0.95,-0.05],"pole":[1,-0.3,0]},{"chain":"arm.R","target":[-0.15,0.95,0.55],"pole":[-1,-0.3,0]},{"chain":"leg.R","target":[0.13,0.075,-0.15],"pole":[-0.77,0,0.64]},{"chain":"leg.L","target":[0.12,0.075,0.2],"pole":[-0.77,0,0.64]}],"root_rot_deg":[0,-50,0]},
  {"frame":54,"curve":"ease_in_out","root_offset":[0,-0.13,0.13],"torso_tilt_deg":[18,-12,0],"ik":[{"chain":"arm.L","target":[0.3,0.95,-0.05],"pole":[1,-0.3,0]},{"chain":"arm.R","target":[-0.15,0.85,0.45],"pole":[-1,-0.3,0]},{"chain":"leg.R","target":[0.13,0.075,-0.15],"pole":[-0.77,0,0.64]},{"chain":"leg.L","target":[0.12,0.075,0.2],"pole":[-0.77,0,0.64]}],"root_rot_deg":[0,-50,0]},
  {"frame":70,"root_offset":[0,-0.06,0],"ik":[{"chain":"arm.L","target":[0.24,0.88,0.03],"pole":[1,-0.3,0]},{"chain":"arm.R","target":[-0.24,0.88,0.03],"pole":[-1,-0.3,0]},{"chain":"leg.R","target":[0.13,0.075,-0.15],"pole":[-0.77,0,0.64]},{"chain":"leg.L","target":[0.12,0.075,0.2],"pole":[-0.77,0,0.64]}],"root_rot_deg":[0,-50,0]}],
 "ik_targets":[
  {"bones":["thigh.L","shin.L","foot.L"],"target_pos":[0.12,0.075,0.2]},
  {"bones":["thigh.R","shin.R","foot.R"],"target_pos":[-0.12,0.075,-0.16],"to_frame":24},
  {"bones":["thigh.R","shin.R","foot.R"],"target_pos":[0.13,0.075,-0.15],"from_frame":44}],
 "smooth_spans":[{"from_frame":0,"to_frame":70,"sigma":2.5}]
}
```
```json
{"op":"score","model":"cwt_abp.glb","clip":"SlashP","output_mode":"gate"}
```
```json
{
 "op":"clip-edit",
 "model":"cwt_abp.glb",
 "clip":"SlashS",
 "source_clip":"SlashA",
 "output":"cwt_s.glb",
 "fps":30,
 "deltas":[{"bone":"hand.R","trans":[0,0.05,0],"from_frame":34,"to_frame":44,"ease_in_f":5,"ease_out_f":5}]
}
```
```json
{"op":"score","model":"cwt_s.glb","clip":"SlashS","output_mode":"gate","allow_bone_stretch":["hand.R"]}
```
```json patch=score
{"allow_fall": true}
```
2패스
```json
{
 "op":"motion-sheet",
 "model":"cwt_abp.glb",
 "clip":"SlashA",
 "output":"cwt_a_sheet.png",
 "bones":["pelvis","chest","hand.R","foot.L","foot.R"],
 "onion_frames":[0,24,33,39,44,54]
}
```
판독: RIGHT 손 궤적 빨강(최고속, `src/motion_sheet.rs:239`)이 내려치기 호에 있나. 빨간 원(저크 >250 m/s³, `src/motion_diff.rs:424`)은 gate PASS면 고치지 않는다.

> 검증: 2026-12-09 gate: Slash FAIL, SlashA·B·P·S PASS(jitter 30.8, foot_slide 0.66).
