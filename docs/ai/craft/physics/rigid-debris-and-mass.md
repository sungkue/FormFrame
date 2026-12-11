# 강체 파편의 질량감과 원경 치팅
> 충격 지점의 메시 파편·칩·먼지 분배와 2차 연쇄 | op: `make-model`, `inspect`, `shot`(`vfx_particles` `kind:"mesh"`, `sub_emitters`) | 선행 무렌더 게이트: 없음(파티클은 `score`가 보지 않는다) → `shot` `renderer:"cpu"` 판정 프레임의 `visual_readability` + 렌더 판독 | 경계: `docs/ai/lookdev.md` 4번 `sub_emitters` 설명(자식 이미터 제한 포함)은 반복하지 않고 가리키기만 한다.

H = 장면 기준 인물 `inspect` 높이(키트 1.70 m), 30 fps, 파티클 적분 1/120 s(`src/vfx.rs:442`). s = 메시 파편 배율(`scale_range`). r = 파편이 바닥에 놓였을 때 피벗 높이 / s(파편 `inspect` 반축 최소 ~ 최대). 가림 = `shot` 응답 `visual_readability.vfx_occlusion_ratio`. t = 발사(`t0`) 뒤 경과 초.

## 1단 — 의도 스위치 (3D Creative Coordinates)
| 좌표 | 바뀌는 수치 |
|---|---|
| `[매체·연출 톤]` 사실 | 칩 `align_velocity` false, `spin_deg` 240. 회전이 속도와 무관한 덩어리로 읽힌다. |
| `[매체·연출 톤]` 양식화 | 칩 `align_velocity` true + `spin_deg` 720. 메시 +Y가 속도를 따라가(`src/vfx.rs:664-665`) 줄무늬로 읽히고 반동마다 속도 방향만큼 돈다. 바닥에서 떨며 멈추는 구간은 v_y 부호가 틱마다 바뀌어(`:481`) 180° 뒤집히므로 칩은 `life_s` 0.9로 끝내고 `expire` 먼지로 메운다. |
| `[카메라 거리·스케일]` 근접(≤ 1.2 H) | 큰 파편 `kind:"mesh"` + `unlit:false` + `opacity` 1.0. 메시 파편은 그림자가 없으므로 `collision` `decal`을 깐다. 각진 상자는 주사위로 읽히므로 종횡비 ≤ 1.3인 다면체 덩어리를 쓴다. |
| `[카메라 거리·스케일]` 원경(≥ 2 H) | 메시 판독이 안 되므로 먼지 빌보드 80개, `opacity` 0.5로 양감을 낸다. |
| `[질량·에너지 등급]` 무거운 덩어리 | 큰 파편과 칩을 에미터 2개로 나눈다. 크기와 속도는 독립 난수라(`src/vfx.rs:748-754`, `:1590-1606`) 한 에미터에 합치면 큰 파편도 최고 속도로 난다. 키트: 큰 파편 s 0.04~0.065 * H에 1.8 m/s, 칩 s 0.009~0.018 * H에 4.0 m/s. |
| `[런타임 환경 체크]` Free Core | 모든 키가 Core에 있다. 파티클을 튕기는 것은 `floor_y`뿐이고 `collide_aabb`는 `collision` 자식 발생 상자라 통과한다(`src/vfx.rs:466-476`). 파편끼리·인물과는 충돌하지 않는다. |

[Tier S — Add-in 승격 레짐] 파편 간 접촉이 1건 이상 보여야 하는 컷. 연계 지점 `src/ext.rs:93` `PhysicsStepHook`(`shot` 프레임마다 `step`).
[Tier A — Free Core 무에러 최상위 대안] 외부 강체 시뮬레이션을 `mesh_sequence`로 가져오거나, 정지 위치를 렌더에서 읽어 `assemble`로 둔다.

## 2단 — 강약 배분표 (Precision Focus 20% vs Economy & Cheat 80%)
| 구분 | 지점 | 수치와 수단 |
|---|---|---|
| 20% | 근접 큰 파편의 접지 | 바닥 판정은 피벗 한 점이고 정지 자세는 무작위라 r은 반축 최소 ~ 최대 사이에 흩어진다. `floor_y` = 바닥 + r 중앙값 × s 중앙값. 오차 ±(r_max − r_min)/2 × s를 줄이려면 회전을 굽지 않은 종횡비 ≤ 1.3 메시를 쓴다. 키트 다면체: r 0.40~0.50, `floor_y` 0.04 m = 0.024 * H, 오차 ±0.45 cm(정육면체에 가까운 상자 r 0.275~0.675는 ±1.8 cm). |
| 20% | 첫 착지 순간 | `collision` 자식 `dust` 8개(`size` ≤ 0.1 m = 0.059 * H) + `decal` 1개(0.13 m = 0.076 * H, `opacity` 0.55). 데칼은 첫 접촉점에 남으므로 반동 미끄럼 ≤ 데칼 반지름(3단). |
| 20% | 근접 판독 프레임의 겹침 | 판독 프레임에서 큰 파편끼리 화면 겹침 0. 겹치면 큰 파편 `count`를 줄이고 `seed`를 바꾸거나, 에미터를 2개로 나눠 `pos`를 띄운다. (키트 F32: `count` 6·4·3 `seed` 7은 겹침, `count` 3 `seed` 5는 겹침 0) |
| 20% | 큰 파편의 불투명도 | 불투명도 = `opacity`(기본 0.9) × (1 − t/`life_s`). `opacity` 1.0 + `life_s` 10(상한)으로 두고 t ≤ 1.6 s(불투명도 ≥ 0.84)에서 쓴다. 더 긴 t는 측정하지 않았다. |
| 80% | 칩·원경 먼지 | 칩 `life_s` 0.9 + `expire` 먼지 3개, 원경 먼지 빌보드 80개. 큰 파편 판독이 맞으면 이 영역에는 재시도 턴을 쓰지 않는다. |
| 80% | 반동 횟수·정지 | 정지 판정이 없고 반동마다 수평 속도 0.72배, 회전 0.7배다(3회 뒤 37%). 반동 수치 조정에는 재시도 턴을 쓰지 않는다. |

## 3단 — 자유도 분리 바닥선 (Locked vs Free DoF & Solver Reality)
| 대상 | Locked | Free | 근거 |
|---|---|---|---|
| 큰 파편 자세 | 속도 정렬 끔(`align_velocity` false, 스키마 기본 true) | 3축 회전, 초기 회전 무작위 | `src/vfx.rs:664-668`, `:1284` |
| 크기·속도 | 에미터별 `scale_range`·`speed` | 에미터 안 무작위(속도 0.65~1.35배) | `src/vfx.rs:748-754`, `:1590-1606` |
| 바닥 반응 | `floor_y`, `bounce` | 반동 후 궤적·정지 자세 | v_y → −`bounce`·v_y, 수평 0.72배, 회전 0.7배, 자세 보정 없음 `src/vfx.rs:479-487` |

- 메시 반동은 자식 유무와 무관하게 항상 `floor_y`로 판정한다(`src/vfx.rs:479`, `:1607-1609`). `collision` 자식 이벤트는 부모당 첫 접촉 1회다(`:1399-1421`, `:466-476`).
- 반동 미끄럼은 첫 착지 뒤 수평 이동이다. 메시 기본 `drag` 0.6(`src/vfx.rs:1465-1471`, 감쇠 `:456`)과 속도 난수 상한 1.35배(`:754`)로 평가한다. 엔진 적분을 그대로 재현한 값(b 0.3, 1.8 m/s): `spread_deg` 20은 공칭 0.044 m, 1.35배 0.071 m. 35는 0.066·0.107 m. 데칼 반지름 0.065 m(0.038 * H)를 1.35배 꼬리까지 지키려면 `spread_deg` ≤ 18(0.064 m)이다. `drag` 0이면 20의 공칭값이 0.059 m로 늘어난다.
- 불투명도 < 1 메시는 반투명 경로다(`src/shot.rs:587`, t > 0이면 항상). 화면에서 겹친 파편은 서로 비치고 데칼이 앞 파편 위에 칠해진다(키트 F32 `count` 6, 원인은 코드로 미확인). 엔진 한계이므로 판독 프레임의 겹침을 0으로 만든다.
- 센서 사각지대: `vfx_occlusion_ratio`는 메시 파편을 세지 않는다(대표 F20: 메시 3·20개, 크기 2배 모두 0.0308, 먼지를 빼면 0). GPU는 먼지도 0이다. 판정은 `renderer:"cpu"`, 근접 파편은 렌더로 본다. 엔진 경고 임계 0.35는 원경 하체 가림을 잡지 못한다(4단 축 B).
- 질량감은 크기·속도 분배, `bounce`, `gravity`(메시 기본 −9.8, `src/vfx.rs:1454-1458`)로만 낸다.

## 4단 — 유파 대립 축 & 연동 보상 공식 (Rival Axes & Coupled Formulas)
[축 A: 무관통 정밀 접촉 TD]는 근접 큰 파편의 접지·피벗·그림자를 맞춘다. [축 B: 시네마틱 파지·연출 제어형 아티스트]는 원경 먼지 빌보드와 칩 줄무늬로 양감을 치팅한다.

| 결정 지점 | 축 A | 축 B |
|---|---|---|
| 접지 표현 | `floor_y` = r 중앙값 × s + `collision` 데칼, `spread_deg` ≤ 20 | 데칼 없이 착지 먼지로 발밑을 가림, `spread_deg` 35 |
| 칩 | `align_velocity` false + `spin_deg` 240 | `align_velocity` true + `spin_deg` 720 줄무늬(대표 체인의 칩) |
| 판독 프레임 | 근접 저각 t ≤ 1.6 s, 큰 파편 겹침 0 | 2 H 이상 원경 F(t0 + 0.6 s)의 CPU 가림 |
| 먼지 | 빌보드 80개 | 빌보드 600개 + 크기 절반 + `opacity` 0.35 |

- [축 A] If `floor_y`를 r 중앙값 × s로 올려 묻힘을 없앰 → 피벗만 바닥에 닿고 그림자가 없어 떠 보임 → Must `collision` `decal` 0.076 * H + `spread_deg` 35 → 20(공칭 미끄럼 0.066 → 0.044 m ≤ 데칼 반지름). (키트 렌더 F32: `floor_y` 0·데칼 없음은 박히고 떠 보임, 다면체 `floor_y` 0.04 + 데칼은 접지)
- [축 A] If 정지 파편을 t 1.6 s 넘게 보여줌 → 불투명도가 0.84 밑으로 내려가는데 이 구간은 측정하지 않았고, 컷을 나눠도 나이는 이어지며 `state_out`에 파티클 위치가 없다 → Must 파편 컷은 t ≤ 1.6 s + 이후 정지 컷은 렌더에서 읽은 위치에 정적 메시(`assemble`). (단독 파편 F24·F33·F42·F51 = t 0.7·1.0·1.3·1.6 s 렌더가 같아 보임, `life_s` 2 F54는 거의 보이지 않음)
- [축 B] If 원경(2.4 H) 먼지 `count` 80 → 600 → 가림 0.0503 → 0.17, 먼지가 발과 정강이 아래를 덮는다 → Must 먼지 `size` 0.5배(0.0928) + `opacity` 0.5 → 0.35(0.0698). (`opacity` 0.25만 바꾸면 0.1377)

| 상황 | 규칙 | 키 | 키트 실측 |
|---|---|---|---|
| 착지 먼지가 두 번째 반동에 없음 | 첫 접촉 1회 사양이다. 반동이 보이는 컷은 3단 미끄럼 값으로 `spread_deg`를 낮춘다 | `sub_emitters[].on` | 20에서 데칼이 파편 밑에 남음(F32) |
| 칩 자리에 먼지가 없음 | `expire` 자식 누락. 칩은 t0 + `life_s`(F30)에 사라지고 `expire` 먼지가 0.5 s 남는다 | `on:"expire"` | F31·F38에 칩 없음, 칩 자리에 먼지만. F45에는 둘 다 없음 |
| 고속 궤적과 파편이 한 컷 | 파편 알갱이가 보이는 컷에는 `lens.motion_blur`를 넣지 않는다. 이 블러는 영상에서 카메라 이동만 번지게 하고(`src/film.rs:1568-1613`) 스틸과 고정 카메라에서는 아무것도 바꾸지 않는다. 속도감은 `ribbon_trails`로 낸다 | `lens.motion_blur` | 이 카드 대표 스틸에서 0·0.1·8의 픽셀 차 0. 카메라가 36 f에 4.4 m 도는 영상은 셔터 0.5에서 알갱이가 가로 줄로 번졌다 |

## 5단 — 감독 피드백 → 센서 처방 → 진단 시트 (Critique → Sensor Fix → Sheet)
1패스

| 감독 불만 | 센서(호출·필드·임계) | 처방 |
|---|---|---|
| "파편이 떠 있어" | 착지 + 10f 렌더에서 파편 밑 그림자 유무(엔진 센서 없음) | `collision` `decal` 0.076 * H + `spread_deg` ≤ 20 |
| "파편이 바닥에 박혀"·"주사위 같아" | 측면 저각 렌더에서 밑면이 바닥선 아래이거나, `inspect` 반축 최대/최소 > 1.3 | 파편 r 범위를 좁힌다(종횡비 ≤ 1.3, 회전을 굽지 않은 다면체). `floor_y`는 r 중앙값 × s 유지 |
| "먼지가 인물을 덮어"(원경) | CPU `shot` `visual_readability.vfx_occlusion_ratio` > 0.12(이 카드 임계: 0.0928은 하체가 보이고 0.17은 덮임. 엔진 경고 0.35로는 못 잡음) | 먼지 `size` 0.5배 + `opacity` 0.35 |
| "파편이 유령처럼 비쳐" | 근접 판독 렌더에서 큰 파편끼리 겹침 > 0, 또는 t > 1.6 s | 큰 파편 `count` 감소·`seed` 변경·에미터 분리, 판독 t ≤ 1.6 s |

대표 체인: 파편 메시 → 크기 확인 → 판정 프레임(CPU) → 근접 판독 프레임.
```json
{"op":"make-model","script":"c = sphere(0.5, segs=6, rings=4) | scale(1, 0.9, 0.92) | mat(\"stone\", color=(0.42,0.4,0.37), roughness=0.9)\n","output":"chunk.glb","compact":true}
```
```json
{"op":"inspect","model":"chunk.glb","compact":true}
```
```json
{"op":"shot","actors":[{"model":"hero.glb","clip":"Idle"}],"frame":20,"width":1280,"height":720,"look_preset":"studio_pbr","renderer":"cpu",
 "camera":{"pos":[1.3,0.75,3.6],"target":[0.2,0.6,0.6],"fov_deg":40},"output":"debris_f20.png",
 "vfx_particles":[
  {"kind":"mesh","model":"chunk.glb","pos":[0.45,0.05,1.7],"t0":0.1,"count":3,"speed":1.8,"dir":[0,1,0],"spread_deg":20,"scale_range":[0.07,0.11],"floor_mode":"bounce","bounce":0.3,"floor_y":0.04,"align_velocity":false,"spin_deg":240,"life_s":10,"opacity":1.0,"unlit":false,"seed":5,
   "sub_emitters":[
    {"on":"collision","count":1,"emitter":{"kind":"decal","normal":[0,1,0],"size":[0.13,0.13],"color":[[0.05,0.05,0.05],[0.05,0.05,0.05]],"opacity":0.55,"life_s":10,"blend":"alpha"}},
    {"on":"collision","count":8,"inherit_velocity":0.25,"emitter":{"kind":"dust","speed":0.5,"spread_deg":70,"life_s":0.7,"size":[0.03,0.1]}}]},
  {"kind":"mesh","model":"chunk.glb","pos":[0.45,0.05,1.7],"t0":0.1,"count":16,"speed":4.0,"dir":[0,1,0],"spread_deg":60,"scale_range":[0.015,0.03],"floor_mode":"bounce","bounce":0.45,"floor_y":0.01,"align_velocity":true,"spin_deg":720,"life_s":0.9,"opacity":1.0,"unlit":false,"seed":11,
   "sub_emitters":[{"on":"expire","count":3,"emitter":{"kind":"dust","speed":0.2,"life_s":0.5,"size":[0.02,0.06]}}]},
  {"kind":"dust","pos":[0.45,0.05,1.7],"t0":0.1,"count":80,"speed":0.8,"spread_deg":85,"life_s":1.4,"size":[0.03,0.1],"opacity":0.5,"seed":13}]}
```
변형(개선 전 시연): 큰 파편 에미터만, `floor_y` 0, 데칼 없음.
```json patch=shot
{"frame":32,"camera":{"pos":[1.4,0.35,2.4],"target":[0.45,0.03,1.7],"fov_deg":35},"output":"debris_bad.png",
 "vfx_particles":[
  {"kind":"mesh","model":"chunk.glb","pos":[0.45,0.05,1.7],"t0":0.1,"count":3,"speed":1.8,"dir":[0,1,0],"spread_deg":20,"scale_range":[0.07,0.11],"floor_mode":"bounce","bounce":0.3,"floor_y":0,"align_velocity":false,"spin_deg":240,"life_s":10,"opacity":1.0,"unlit":false,"seed":5,
   "sub_emitters":[{"on":"collision","count":8,"inherit_velocity":0.25,"emitter":{"kind":"dust","speed":0.5,"spread_deg":70,"life_s":0.7,"size":[0.03,0.1]}}]}]}
```
2패스
```json patch=shot
{"camera":{"pos":[1.4,0.35,2.4],"target":[0.45,0.03,1.7],"fov_deg":35},"frame":32,"output":"debris_low.png"}
```
판독: `inspect` `bounds_max`/`bounds_min` 반축 비 ≤ 1.3인가. `debris_low.png`(0.72 H 저각, F32 = t 0.97 s)에서 파편 3개가 서로 겹치지 않고, 밑면이 바닥선에 닿고, 바로 밑에 데칼이 있는가(`debris_bad.png`: 박힘·그림자 없음). `debris_f20.png`에서 칩이 점·짧은 줄이고 먼지가 무릎 아래인가.

> 검증: 2026-12-09, `shot` CPU 1280x720 `visual_readability`. 대표 F20 가림 0.0308, 대비 0.6786, `ok`. `inspect` 다면체 반축 0.50·0.45·0.40(1.25). 원경 2.4 H 먼지 80개 0.0503, 600개 0.17, 600개 크기 절반 0.0928, 여기에 `opacity` 0.35 0.0698. 렌더 F32: `count` 3 `seed` 5 겹침 0·데칼 밑 접지, `floor_y` 0·데칼 없음 박힘. 미끄럼은 적분 재현 계산.
