# 타격 접촉면의 유체·구조 연출: 먼지, 파편, 충격
> 무기가 구조물을 치는 근경 컷(접촉면 먼지, 튀는 파편, 충격 왜곡, 화면 흔들림) | op: `make-model`, `sample`, `shot` | 선행 무렌더 게이트: `sample`(콜라이더 뼈의 높이와 수평 최고속, 접촉 프레임) | 경계: `docs/ai/vfx/GUIDE.md`, `docs/ai/vfx/recipes.md`의 VFX 레이어 레시피와 motion_blur 중재는 반복하지 않고 가리키기만 한다.

H = 1.70 m(`hero_sword.glb`), 30 fps. 수평 속도 = `sample` 위치 x·z의 프레임 차 × 30(m/s, F−1→F). 피사체 화면 높이 = H ÷ (2 · 카메라-target 거리 · tan(`fov_deg`/2)). 컷 길이 = (`end_frame` − `start_frame`) ÷ fps. 대비 = `shot` `result.visual_readability.min_figure_ground_contrast`(경고 < 0.28). 바닥 MAD = 두 png_seq 아래쪽 44%의 평균 |Δ휘도|(F12~24). 시간 = `metrics.wall_s`, 회마다 ±15% 흔들려 4회 범위로 적는다.

## 1단 — 의도 스위치 (3D Creative Coordinates)
| 좌표 | 이 카드에서 바뀌는 수치 |
|---|---|
| `[매체·연출 톤]` 실사 시뮬 | 화면 왜곡은 실사에 없으므로 `impact_frames`를 비운다(대비 0.4031). |
| `[매체·연출 톤]` 게임 FX | `shockwave_warp` 3f. 화면 공간 효과라 허용 `strength`는 구도마다 다르다: 0.008에서 시작해 대비 ≥ 0.28이 될 때까지 0.003씩 내린다(키트 0.005). |
| `[카메라 거리·스케일]` 근경(피사체 화면 높이 0.60) | 유체, 파편, 충격 왜곡, 흔들림을 모두 쓴다(대표 체인). |
| `[카메라 거리·스케일]` 원경(화면 높이 ≤ 0.25) | 유체 효과가 근경의 0.04배로 사라지고 왜곡은 작은 피사체를 덮는다. 유체와 왜곡을 빼고 `impact_flash`로 알린다(수치는 4단 [축 B]). |
| `[질량·에너지 등급]` 표준 타격 | 파편 16개, 속도 = 무기 뼈 수평 최고속 × 0.31(키트 8.5 → 2.6 m/s). |
| `[질량·에너지 등급]` 무거운 타격 | 파편 28개, 최고속 × 0.4(3.4 m/s). 대비와 시간은 표준과 같다(4단). |
| `[런타임 환경 체크]` | 기준: 유체가 몸을 밀거나 멈춰야 하는가, 구조물이 부피를 잃어야 하는가, 충격파가 12f(0.4 s)를 넘거나 먼지와 파편을 밀어야 하는가, 특정 Hz 공진이 필요한가. 하나라도 그렇다면 Tier S다. 결론: 이 컷은 Tier A다. |

## 2단 — 강약 배분표 (Precision Focus 20% vs Economy & Cheat 80%)
| 구분 | 영역 | 수치 기준과 수단 |
|---|---|---|
| 20% | 접촉 프레임 | 날 실루엣이 표적과 처음 겹치는 프레임이고 `sample` 수평 최고속 ±1f 안이다(키트 F16 8.5 m/s. 키트 태그 F18은 1.31 m/s로 날이 물러난 뒤). 파편, 접촉 vent, 충격의 `t0`와 `shake.frame`을 이 프레임에 맞춘다. |
| 20% | 맞은 면이 보이는 구도 | 맞은 면 법선 · 단위(카메라 − 맞은 점) ≥ 0.5(60° 이내)가 되게 카메라를 공격자 쪽에 둔다. 아니면 자국과 발사점이 실루엣 뒤에 숨는다(키트 0.64에서 `decal` 유무 차이 166~277 화소, F16~24). |
| 20% | 접촉면 유체 | 구조물 콜라이더 반지름 = 구조물 반지름 + 0.02 m(키트 0.16 m = 0.094 * H). 접촉점 vent는 0.1 s 동안 `push` 1, `vel` 1.7 m/s로 바깥을 향한다. |
| 20% | 근경 파편 | 발사점은 맞은 면. `kind:"mesh"`, `floor_mode:"bounce"`, `scale_range` = 구조물 반지름 × 0.21~0.43(0.018~0.035 * H), 원뿔 축은 공격자 방향에서 80° 벌린 접선 쪽, `spread_deg` 50, `opacity` 1, `life_s` ≥ 4 × 컷 길이. 맞은 자리에 `decal` 0.09 m(0.053 * H, `normal` = 공격자 방향). |
| 80% | 배경 먼지층 | 정적 vent 2줄, `erode` 0.1, `thin` 0.5. 대비 ≥ 0.28이면 수정 0회, 재시도 턴을 쓰지 않는다. |
| 80% | 흔들림 | `shake` 0.012 m(0.007 * H), 6f. 피사체를 ≤ 0.3 px만 옮기므로(3단) 근경 주변부 진동일 뿐 타격 신호가 아니다. 센서를 두지 않고 튜닝에 턴을 쓰지 않는다. |

## 3단 — 자유도 분리 바닥선 (Locked vs Free DoF & Solver Reality)
| 대상 | Locked | Free | 근거 |
|---|---|---|---|
| 유체 콜라이더 | 위치 = 뼈나 액터의 x·z | 반지름, `max_speed` | 높이 y를 보지 않는다(`src/fluid2d.rs:263-272`, `:1064-1088`). |
| 몸의 운동 | 클립 그대로 | 없음 | 코어는 `PhysicsStepHook::step`의 반환값을 버린다(`src/shot.rs:4818-4828`). |
| 파편 | 바닥 평면에서만 튄다 | 수, 속도, 원뿔 | 구조물과 몸을 통과한다. `collide_aabb`는 `sub_emitters` 발동에만 쓴다(`src/vfx.rs:1399-1416`). |
| 흔들림 | 진동수, target | 진폭, 길이 | X 11.0 Hz, Y 12.3 Hz(3.7 rad/f가 겹침), eye만 움직인다(`src/shot/camera.rs:592-601`). 피사체 가장자리 이동: 근경 0.012 m에서 ≤ 0.23 px, 원경 0.044 m에서 ≤ 0.19 px(640×360, 키트 실측). |

- 콜라이더 반응은 물리 반지름에 단조 증가하고 꺾이는 점이 없다(기둥 0.05, 0.09, 0.12, 0.16, 0.20 m → 바닥 MAD 0.204, 0.285, 0.355, 0.541, 0.659). 셀 수로는 보정되지 않는다(4단). 반지름은 구조물 크기로 정한다.
- 발 콜라이더는 고정된 발에서도 정지 장애물로 반응한다(0.12 m: Idle 1.244, Slash 1.337, 93%). 미끄러지는 발은 후류를 조금 더할 뿐이다. 키트 Slash는 `score` gate FOOT_SLIDE 15 cm(F13, F27~42)로 FAIL인 시연용 클립이라 대표에서 발 콜라이더를 뺐다. 발 콜라이더를 쓰려면 foot_slide gate를 먼저 통과시킨다.
- `frame` 하나만 주면 시작과 끝이 같아(`src/shot.rs:3641-3643`) 유체에 역사가 없다(png_seq F24와 MAD 3.564). vent `t0` 이전 `start_frame`부터 png_seq로 뽑는다.
- 파편 불투명도 = `opacity` × (1 − 수명비)(`src/vfx.rs:672`). `decal`은 `normal`을 그대로 면 축으로 쓴다(`src/vfx.rs:2115`).
- `shockwave_warp`는 화면 공간이고 1..12f로 클램프되며 기본값은 `strength` 0.035, `radius_end` 0.65다(`src/vfx.rs:1697`, `:1750-1754`).
- 사각지대: 코어 `score`와 gate는 VFX를 보지 않는다. 유체는 렌더 MAD로, 흔들림은 피사체 가장자리 변위로만 확인된다.

**[Tier S — Add-in 승격 레짐]** 커뮤니티 빌드는 `terra_fsi`, `terra-fsi`, `fsi_2way`, `fsi-2way` op와 최상위 필드에 `PRO_LICENSE_REQUIRED`로 답한다(`src/ext.rs:24-25`, `:332-337`). 애드인 내부 키와 수치해석은 적지 않는다.
| 레짐 | 코어 한계 | 승격 임계 | 훅 |
|---|---|---|---|
| 양방향 운동량 결합 | 콜라이더 반작용 0 | 유체 하중으로 몸이나 구조물이 1 cm(foot_slide warn, 엔진 고정 절대 cm) 넘게, 유체 상태에 따라 움직여야 할 때 | `PhysicsStepHook::prepare_actor_anchors`의 `WorldTransformFn`(`src/ext.rs:107-115`) |
| 구조 파쇄 | 맞은 메시는 그대로 | 부피 손실, 파편끼리나 파편과 몸의 충돌이 필요할 때 | `PhysicsStepHook`, `SceneSynthesisHook`(`src/ext.rs:54-65`) |
| 압축성 충격파 | 화면 왜곡, 12f 상한 | 전선이 0.4 s를 넘거나 먼지와 파편을 밀어야 할 때 | `RenderPassHook`, `PhysicsStepHook` |
| 대기 방전 | Tier A `kind:"bolt"`(`branches` 0..8, `target`) | 경로가 도체나 장을 따라야 할 때 | `RenderPassHook` |
| 지진 공진 | 흔들림은 고정 11.0 Hz(X)와 12.3 Hz(Y, 겹침), 단일 객체 | 고유 Hz나 여진 여러 번이 필요할 때. 저주파는 Tier A `handheld_drift.frequency_hz` 0..10 | `PhysicsStepHook` |
| 판정 합류 | gate에 VFX 센서 없음 | - | `GateScoreHook`: gate에서 `fsi_instability`면 fail, 그 밖은 warn(`src/quality.rs:1966-1985`) |
```json tier-s
{"op":"terra_fsi"}
```

## 4단 — 유파 대립 축 & 연동 보상 공식 (Rival Axes & Coupled Formulas)
| 결정 지점 | [축 A: 연속체 FSI 시뮬레이션 TD (양방향 결합·애드인 승격)] | [축 B: 실시간 파괴 FX 아티스트 (단방향 콜라이더·파편·화면 충격 치팅)] |
|---|---|---|
| 몸의 반응 | 유체가 몸을 밀어야 하면 승격 | 반응을 키 애니메이션에 미리 넣음 |
| 충격 | vent `push`와 `vel`로 먼지를 민다 | `shockwave_warp`와 파편 에너지 |
| 파쇄 | 부피 손실이 보이면 승격 | 조각과 `decal`만 |
| 원경 | 유체 유지 | 유체와 왜곡을 빼고 `impact_flash` |

- [축 A] If 기둥 콜라이더 반지름 0.16 → 0.09 m(구조물 0.14 m 미만) → 후류 바닥 MAD 0.541 → 0.285(47% 손실, 먼지가 기둥을 통과) → Must 반지름 = 구조물 반지름 + 0.02 m(0.012 * H) + `vel_n` 64 유지(96으로 올려도 0.08 m에서 0.274 → 0.234로 못 메우고 속도 격자 셀만 2.25배).
- [축 A] If 콜라이더 뼈 높이 0.21 * H → 0.70 * H(손이 가스층 위) → 바닥 먼지가 그래도 휘저어짐(대표 대비 MAD 1.071) → Must 그 콜라이더 삭제 + 접촉점 vent(0.1 s, `push` 1)로 대체.
- [축 B] If `strength` 0.005 → 0.008 → 대비 0.3195 → 0.2602(F18 경고) → Must `strength` ≤ 0.005 + `radius_end` 0.3 + 잃은 에너지를 파편 16 → 28개, 2.6 → 3.4 m/s로 옮김(대비 0.3195 그대로, 시간 0.63~0.69 s 대 대표 0.62~0.76 s).
- [축 B] If 원경(화면 높이 0.21)으로 뺌 → 유체 효과 바닥 MAD 5.550 → 0.210인데 시간 0.61~0.74 s 대 0.22~0.27 s(약 2.8배), 왜곡은 대비 0.2085(F16 경고) → Must `vfx_fluid_2d` [] + `impact_frames` = `impact_flash` `flash` 2f(F16~17 화면 평균 휘도 60.7 → 24.1, F18 복귀, 대비 0.3729 그대로).

| 상황 | 규칙 | 키 | 키트 실측 |
|---|---|---|---|
| 유체 스틸이 비어 있음 | vent `t0` 이전부터 png_seq | `start_frame` | `frame` 단독 대비 MAD 3.564 |
| 착지한 돌이 유령 같음 | `life_s` ≥ 4 × 컷 길이, `opacity` 1 | `life_s` | 컷 1.0 s, `life_s` 4.0 |
| 타격 태그와 접촉이 어긋남 | 최고속 ±1f의 첫 겹침 프레임 | `t0` | 태그 F18 1.31 m/s, F16 8.5 m/s |

## 5단 — 감독 피드백 → 센서 처방 → 진단 시트 (Critique → Sensor Fix → Sheet)
1패스

| 감독 불만 | 센서(호출·필드·임계) | 수치 처방 |
|---|---|---|
| "먼지가 기둥을 통과해" | 무렌더: 콜라이더 반지름 < `make-model` 구조물 반지름 | 반지름 = 구조물 반지름 + 0.02 m |
| "손이 허공에서 바닥 먼지를 휘저어" | `sample` 뼈 y > `settle_y`(기본 0.35, `src/fluid2d.rs:896`) + 반지름 | 콜라이더를 접촉점 vent로 |
| "충격 순간 캐릭터가 뭉개져" | `shot` `min_figure_ground_contrast` < 0.28, `worst_frames`가 충격 3f 안 | `strength` 0.003씩 내림, `radius_end` 0.3 |
| "튀는 돌이 유령 같아" | `life_s` < 4 × 컷 길이 | `life_s` 4, `opacity` 1 |
| "타격 자국이 안 보여" | 무렌더: 맞은 면 법선 · 단위(카메라 − 맞은 점) < 0.5 | 카메라를 공격자 쪽으로 |
| "원경 렌더가 무거워" | 무렌더: 피사체 화면 높이 ≤ 0.25 | `vfx_fluid_2d` [], `impact_flash` 2f |

**[Tier A — Free Core 무에러 최상위 대안]** 대표 체인은 `make-model` 구조물, `make-model` 파편, `sample`, `shot`(GPU 고정)이다. 명령은 `formframe submit --auto-start --json -`이다.
```json
{"op":"make-model","script":"p = cyl(0.14, 1.3, segs=12) | align_ymin(0) | mat(\"stone\", color=(0.42,0.39,0.35), roughness=0.9)\n","output":"pillar.glb","compact":true}
```
```json
{"op":"make-model","script":"r = box(1, 0.7, 0.8) | intersect(box(1.1, 0.75, 0.9) | rot(30, 20, 40)) | intersect(box(1.0, 0.8, 1.0) | rot(-25, 40, -15)) | mat(\"rubble\", color=(0.5,0.46,0.41), roughness=0.9)\n","output":"rubble.glb","compact":true}
```
```json
{"op":"sample","model":"hero_sword.glb","clip":"Slash","frames":[13,14,15,16,17,18],"bones":["hand.R","foot.L","foot.R"]}
```
```json
{"op":"shot","actors":[{"model":"hero_sword.glb","clip":"Slash"},{"model":"pillar.glb","offset":[-0.55,0,1.0]}],"output":"fsi_seq","format":"png_seq","start_frame":0,"end_frame":30,"width":640,"height":360,"renderer":"gpu","floor":true,"look_preset":"cinematic_agx","camera":{"pos":[3.35,1.3,0.11],"target":[-0.25,0.65,0.6],"fov_deg":42},"vfx_fluid_2d":[{"center":[-0.25,0.6],"size_m":4,"vel_n":64,"gas_n":128,"color":[0.62,0.58,0.52],"opacity":0.85,"erode":0.1,"thin":0.5,"vents":[{"from":[-1.6,0,0.1],"to":[1.2,0,0.1],"t0":0,"t1":0.6,"dose":1.2,"radius":0.5,"push":0.1},{"from":[-1.6,0,1.4],"to":[1.2,0,1.4],"t0":0,"t1":0.6,"dose":1.2,"radius":0.5,"push":0.1},{"from":[-0.55,0,1.0],"to":[-0.45,0,1.1],"t0":0.533,"t1":0.633,"dose":1.6,"radius":0.3,"push":1.0,"vel":[-1.0,1.4]}],"colliders":[{"actor":1,"radius":0.16}]}],"vfx_particles":[{"kind":"mesh","model":"rubble.glb","pos":[-0.48,1.15,0.88],"t0":0.533,"t1":0.566,"count":16,"speed":2.6,"dir":[-0.7,0.45,-0.55],"spread_deg":50,"scale_range":[0.03,0.06],"floor_mode":"bounce","bounce":0.35,"life_s":4.0,"opacity":1.0,"color":[[0.55,0.5,0.44],[0.45,0.41,0.36]],"sub_emitters":[{"on":"collision","count":6,"emitter":{"kind":"dust","life_s":0.7,"speed":0.6,"count":6}}]},{"kind":"decal","pos":[-0.48,1.15,0.88],"normal":[0.48,0,-0.88],"t0":0.533,"t1":0.566,"count":1,"size":[0.09,0.09],"speed":0,"life_s":4.0,"opacity":0.9,"color":[[0.18,0.16,0.14],[0.22,0.2,0.17]]}],"impact_frames":[{"kind":"shockwave_warp","t0":0.533,"duration_frames":3,"ca":0,"strength":0.005,"radius_end":0.3,"pos":[-0.48,1.15,0.88]}],"shake":{"frame":16,"duration_f":6,"amplitude":0.012}}
```
나쁜 예 1(손 콜라이더가 0.70 * H 높이에서도 바닥 먼지를 휘젓는다). 배열은 통째로 바뀌므로 vent도 다시 싣는다:
```json patch=shot
{"vfx_fluid_2d":[{"center":[-0.25,0.6],"size_m":4,"vel_n":64,"gas_n":128,"color":[0.62,0.58,0.52],"opacity":0.85,"erode":0.1,"thin":0.5,"vents":[{"from":[-1.6,0,0.1],"to":[1.2,0,0.1],"t0":0,"t1":0.6,"dose":1.2,"radius":0.5,"push":0.1},{"from":[-1.6,0,1.4],"to":[1.2,0,1.4],"t0":0,"t1":0.6,"dose":1.2,"radius":0.5,"push":0.1},{"from":[-0.55,0,1.0],"to":[-0.45,0,1.1],"t0":0.533,"t1":0.633,"dose":1.6,"radius":0.3,"push":1.0,"vel":[-1.0,1.4]}],"colliders":[{"actor":1,"radius":0.16},{"actor":0,"bone":"hand.R","radius":0.2,"max_speed":9.4}]}]}
```
나쁜 예 2(`shockwave_warp` 기본값, F17 대비 0.087 경고):
```json patch=shot
{"impact_frames":[{"kind":"shockwave_warp","t0":0.533,"duration_frames":3,"ca":0,"pos":[-0.48,1.15,0.88]}]}
```
원경 변형:
```json patch=shot
{"camera":{"pos":[9.0,3.2,11.0],"target":[-0.25,0.6,0.6],"fov_deg":32},"vfx_fluid_2d":[],"impact_frames":[{"kind":"impact_flash","mode":"flash","t0":0.533,"duration_frames":2}]}
```
2패스: 위에서 본 시퀀스의 F16, F24, F30을 한 번 본다. (1) 구조물 뒤에 후류가 있는가(없으면 콜라이더 반지름 < 구조물). (2) 접촉점 먼지가 바깥으로 밀리는가(아니면 vent `t0` 어긋남). (3) 파편이 맞은 면에서 나와 몸 밖에 흩어지는가(아니면 `dir`이 몸을 향함). 이 시점의 대비 경고(0.1036)는 무시한다.
```json patch=shot
{"camera":{"pos":[-0.25,5.0,0.62],"target":[-0.25,0,0.6],"up":[0,0,1],"fov_deg":40},"output":"fsi_top"}
```

> 검증: 2026-12-09 절차적 구조물·파편·`sample`·`shot`(GPU), `score` gate(Slash FOOT_SLIDE FAIL). 손 수평 최고속 8.50 m/s(F16). 대표 `ok` 대비 0.3195, `wall_s` 0.62~0.76 s(4회). 원경 `ok` 0.3729. `terra_fsi` op는 PRO_LICENSE_REQUIRED.
