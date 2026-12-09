# 머리카락·꼬리·천의 급정지 잔여 진동
> 급정지 뒤 2차 체인의 흔들림 길이와 평시 안정화 | op: `clip-edit`(`bake_physics`), `sample`, `shot` | 선행 무렌더 게이트: `sample` θ와 N10 | 경계: `docs/ai/external-cloth.md`, `docs/ai/lookdev.md`의 기존 레시피는 반복하지 않고 가리키기만 한다.

H = `inspect` 높이(키트 `beast.glb` 0.94 m, 꼬리 2본 0.30 m = 0.32 * H), 30 fps. θ(f) = 같은 프레임의 구운 클립과 기준 클립의 `tail_1`−`tail_0` 벡터 사이 각(deg, `sample`). S = 몸 속도가 0이 되는 프레임. θpeak = S 이후 최고 θ. N10 = S부터 θ가 0.1 × θpeak를 마지막으로 넘는 프레임까지의 수, N1° = 같은 방식으로 θ > 1°. 바람이 있으면 기준 클립을 같은 바람·예열로 굽고 급정지만 뺀 클립으로 바꾼다(아니면 정상 편향이 θ에 남아 N10이 클립 끝까지 간다). 예열 흔들림 = 몸이 움직이기 전 구간 F0~F(M) θ의 최댓값 − 최솟값(M = 몸 이동 시작 프레임). θpeak가 `MaxBendDeg`에 잘리면 N10 문턱이 같이 내려가 N10이 길어 보이므로, `MaxBendDeg`를 바꾸는 비교에는 N1°를 쓴다. Δv = `clip-edit` 응답 `result.motion_diff.bones[].peak_vel_mps`(키트 1.2 m/s).

## 1단 — 의도 스위치 (3D Creative Coordinates)
| 좌표 | 바뀌는 수치 |
|---|---|
| `[매체·연출 톤]` 사실 영화 | 주인공 체인 N10 12~18 f(0.4~0.6 s): 눈은 S 뒤 첫 2~3회 왕복에서 무게를 읽는다. 2.6 Hz·Zeta 0.22 → 14 f. |
| `[매체·연출 톤]` 반응형 게임 | N10 6~10 f: 다음 입력이 0.3 s 안에 와서 남은 흔들림이 겹친다. 2.6·0.5 → 8 f. |
| `[카메라 거리·스케일]` 근접(체인이 화면 높이 15% 이상) | 1° 떨림이 보이므로 N1° ≤ N10 + 5 f. 2.6·0.22 → N1° 19 f. |
| `[질량·에너지 등급]` 재질(Hz = 길이·무게로 고르는 연출값) | 망토·가죽 1.2 Hz·Zeta 0.5 → 17 f, 긴 머리 1.8·0.35 → 17 f, 꼬리·땋은 머리 2.6·0.22 → 14 f, 리본·술 3.5·0.17 → 14 f, 짧은 장신구 5.0·0.22 → 7 f. 모두 2본 0.32 * H 체인에서 잰 값이다. 길이가 다른 체인은 3단의 절대 m 상한 때문에 θpeak가 달라지므로 `sample`로 다시 잰다. |
| `[질량·에너지 등급]` 충격 | θpeak는 `Inertia` 0.5~1.5에서 선형이고 0~0.5에서는 아래로 볼록하다. Δv 1.2 m/s: `Inertia` 0 → 8.9°, 0.25 → 9.77°, 0.5 → 11.95°, 1.0 → 16.21°, 1.5 → 20.29°(0.5~1.5 기울기 약 8.3° per `Inertia` 1). Δv 2.4 m/s: 0 → 17.4°, 0.5 → 22.95°, 1.0 → 30.18°(`MaxBendDeg` 90). 목표 θpeak는 4단의 2점 보간으로 맞춘다. N10은 14 f로 같다. |
| `[런타임 환경 체크]` Free Core | 한 겹 체인이면 코어로 끝낸다. 코어 스프링·천에는 충돌체가 없다(`src/physics.rs`에 collider 없음). 겹친 천의 상호 관통 금지는 4단 Tier S. |

## 2단 — 강약 배분표 (Precision Focus 20% vs Economy & Cheat 80%)
| 구분 | 영역 | 기준과 수단 |
|---|---|---|
| 20% | 주인공 체인 1개의 S 뒤 15 f | N10 12~18 f, 클램프 전 θpeak < `MaxBendDeg`. Zeta ≈ 0.6 / Hz로 놓고 `sample`로 잰다. 재시도 턴은 여기에만 쓴다. |
| 20% | 바람이 있는 F0 | F0 θ(바람 없는 기준 대비) < `MaxBendDeg`이고 예열 흔들림 ≤ 0.5°(두 점 비교는 위상이 겹치면 거짓 통과한다: 2.6·0.22 예열 0.3 s는 F0 대 F9 0.19°인데 흔들림 2.2°). `warmup_s` ≥ ln(θss / 0.5°) / (2π · Hz · Zeta), θss = 정상 편향 각(1.2·0.5와 2.6·0.22 모두 약 9.4° → 0.8 s). |
| 80% | 보조 체인(장식 끈, 소매 술) | Zeta 0.5 고정. N10 ≤ 8 f면 수정 0회, 이 영역에는 재시도 턴을 쓰지 않는다. |
| 80% | 평시 이동의 미세 흔들림 | 감쇠와 `Inertia`는 체인당 상수라 평시만 따로 줄일 수 없다. `Inertia`를 낮추면 정지 θpeak도 같이 준다(1.0 → 0.5: 16.21 → 11.95°, −26%). 평시와 정지를 따로 굽고 `append_clips`로 잇는 구간 분리는 이 카드에서 검증하지 않았으므로, 평시 진폭은 정지 응답에 맞춘 값을 그대로 받아들인다. Δv < 0.3 m/s 구간은 재지 않고 재시도 턴을 쓰지 않는다. |

## 3단 — 자유도 분리 바닥선 (Locked vs Free DoF & Solver Reality)
| 자유도 | Locked | Free | 근거 |
|---|---|---|---|
| 체인 뿌리 위치 | 첫 본의 부모(앵커)에 고정 | 회전만 | `src/physics.rs:320-324` |
| 꺾임 각 | 본마다 `MaxBendDeg`(기본 25°) | 그 아래 전 방향 | 자세에서만 자른다(`src/physics.rs:448-450`, 굽기 `:478-480`). 스프링은 계속 운동한다 |
| 변위 | 본 i마다 `LeafLen` × (1.8 + 0.4 · i), `LeafLen` 기본 0.15 m(키트 0.16 * H, 1.7 m 기준 0.088 * H, 엔진 기본은 절대 m) | 그 아래 | `src/physics.rs:403-407`, `:325` |
| 감쇠 | `Zeta`는 체인당 상수, `bake_physics`에 시간 구간 키가 없다 | 체인마다 다른 값 | `tool describe --op clip-edit --fields bake_physics` |

- 솔버: 본마다 2차 스프링을 1/120 s 암시적 적분한다(`src/physics.rs:8`, `:34-39`). 충격 = 몸 속도 변화 × `Inertia` × (1 + 0.28 · i), 목표 = (바람 × `WindDrag` − 속도 × `Drag`) × (1 + 0.25 · i)이다(`:396-402`, `WindDrag` 기본 0.05 `:341`). 실측 N10 ÷ 이론 11 / (Hz × Zeta)는 0.45~1.22이고 Hz나 Zeta에 단조가 아니다(5.0·0.1 0.45, 1.2·0.8 1.22). 이 식은 상한도 하한도 아니므로 반드시 `sample`로 잰다.
- `cloth_sway`도 같은 `drive`지만(`:246-252`) 꼬리 본 1개에 걸면 θpeak 1.29°(N1° 1 f)로 거의 움직이지 않고, `SkirtDrag` 1.0 + `SkirtMax` 1.0에서도 5.8°에 5 f 동안 붙는다. 꼬리·머리는 `spring_chains`로 굽는다.
- `warmup_s`는 `bake_physics`에만 있고 F0 자세를 정지로 놓고 미리 돈다(`:699-710`). `shot`에는 이 필드가 없고 물리는 t = 0부터 돈다(`src/shot.rs:3996-4003`): `start_frame`을 위 공식의 시간만큼 뒤로 둔다.
- 사각지대: `score` gate는 꼬리의 가속 스파이크는 잡지만(`Drag` 1.0: JITTER `tail_1` 117.9 m/s² F11~16, POPPING 34.4 F16~22) N10 길이는 보지 않는다(2.6·0.22에는 꼬리 항목 없음). 키트 `beast.glb`는 물리 없이도 gate FAIL(COM_DRIFT, MESH_PEN, 다리 본 X자)이라 게이트는 `sample` θ다.
- `bake_physics`는 클립 안의 움직임만 본다(단위 배치 `src/physics.rs:712`, 틱 루프 `src/physics.rs:726-735`). `ticks_120hz`는 프레임 수와 fps로만 정해져 센서가 아니다. `shot` `beats`의 `from`/`to` 이동은 구운 GLB에 없으므로 이동은 `root_offset`에 넣고 굽는다.

## 4단 — 유파 대립 축 & 연동 보상 공식 (Rival Axes & Coupled Formulas)
[축 A: 연속체 물리 시뮬레이션 TD (사실적 감쇠·와류·2-Way 애드인 승격)] vs [축 B: 실시간 스타일라이즈드 FX 아티스트 (단방향 콜라이더·실루엣 파형 분업)]

| 결정 지점 | 축 A | 축 B |
|---|---|---|
| 감쇠 | Hz·Zeta 0.57~0.63, N10 14~17 f | Hz ≥ 2.6이고 Hz·Zeta ≥ 1.3이면 N10 ≤ 8 f(1.8·0.8은 9 f) |
| 진폭 | `MaxBendDeg` 25, θpeak는 `Inertia`로 | `MaxBendDeg` 10~15로 실루엣 고정 + `Inertia`로 클램프 전 θpeak를 그 아래로 |
| 겹친 천 | 관통 금지면 외부 시뮬 승격 | 한 메시·한 체인으로 합치고 각도 제한 |

- [축 A] If Hz 1.2 → 2.6(짧은 체인, Zeta 0.5 유지) → N10 17 → 8 f로 무게 손실 → Must Zeta ≈ 0.6 / Hz(2.6 Hz면 0.22~0.23, 0.22에서 14 f) + N1° ≤ N10 + 5 f 확인(19 f).
- [축 A] If `Inertia` × Δv 2배 → θpeak가 `MaxBendDeg`에 포화(1.8 Hz·`Inertia` 2: 25.0°) → Must `Inertia` 두 값을 구워 기울기를 구하고 선형 보간한다(Δv 1.2 m/s: 0.5 → 1.0에서 +4.26°) + N10 재측정(`Inertia` 0.5에서 14 f).
- [축 A] If `wind` + `warmup_s` 0 → F0 휴식 자세에서 바람 자세로 튐(1.2 Hz·Zeta 0.5, `WindDrag` 0.05: 예열 흔들림 9.4°) → Must `warmup_s` 0.8 s(예열 흔들림 0.3°, 0.6 s는 1.2°, 0.3 s는 2.0°) + θss < `MaxBendDeg` 확인(`WindDrag` 0.2는 θss 31.6°라 클립 내내 25°에 붙고 흔들림이 0°로 잘못 읽힌다).
- [축 B] If `MaxBendDeg` 25 → 10(`Inertia` 1) → S − 1 ~ S에 θ가 10.0°에 붙는 평탄 꼭대기로 멈칫한다 → Must `Inertia` 1 → 0.2로 클램프 전 θpeak를 9.33°로 낮추고(평탄 0 f) + N1° 19 → 15 f를 확인한다.
- [축 B] If 전 체인 Zeta 0.5 → N10 8 f로 무게 소실 → Must 주인공 체인만 Zeta 0.6 / Hz + 정지 전 감속 키(체감용, θ 지표와 무관).

| 상황 | 규칙 | 키 | 키트 실측 |
|---|---|---|---|
| Zeta 0.1 | 주인공 체인에도 쓰지 않는다 | `Zeta` | 1.2 Hz: N10 ≥ 63 f(클립 끝에서 잘림) |
| Hz ≥ 5 | 수치 감쇠로 N10 ≤ 10 f가 한계 | `Hz` | 5.0·0.22 7 f, 5.0·0.1 10 f |
| `Drag` 상향 | 감쇠가 아니다. θpeak를 키우고 gate 꼬리 JITTER를 낸다 | `Drag` | 1.0: 25.0°(포화), N10 20 f |
| Tier S — 외부 승격 | 설계 기준(실측 없음): 두 겹 이상의 천이 `score` `mesh_penetration`에서 천 쌍 FAIL이고, `MaxBendDeg`를 낮추면 N1° < 6 f가 되어 무게가 사라질 때. 코어 승격 훅은 `src/ext.rs:93` `PhysicsStepHook`이다. AC9과 NeDO의 갈림은 `docs/ai/external-cloth.md:16-17`. 설치를 확인하고 없으면 자동 설치하지 않고 Tier A로 | `docs/ai/external-cloth.md` | 실행하지 않음 |
| Tier A — 코어 대안 | 겹친 천을 한 체인에 묶고 `MaxBendDeg` 10, `Inertia` 0.2 | `MaxBendDeg`, `Inertia` | 꼬리 1개 θpeak 9.33°, N1° 15 f, 평탄 0 f. 관통은 측정하지 않았다(키트에 겹친 천 없음) |

## 5단 — 감독 피드백 → 센서 처방 → 진단 시트 (Critique → Sensor Fix → Sheet)
1패스

| 감독 불만 | 센서(호출·필드·임계) | 처방 |
|---|---|---|
| "멈췄는데 계속 흔들려" | `sample` θ: N10 > 18 f | Zeta = 0.6 / Hz |
| "막대기처럼 뻣뻣해" | N10 < 6 f 또는 θpeak < 5° | Zeta = 0.6 / Hz, `Inertia` ≥ 1 |
| "확 꺾였다 멈칫해" | 의도하지 않은 θ = `MaxBendDeg`가 1 f 이상, 보조로 `score` gate `failures[]`의 `tail_*` JITTER·POPPING | `Inertia`를 2점 보간으로 낮춰 클램프 전 θpeak < `MaxBendDeg` |
| "첫 프레임에 튀어" | `sample` 예열 흔들림(F0~F(M) θ 최댓값 − 최솟값) > 0.5° 또는 F0 θ = `MaxBendDeg` | `warmup_s` ≥ ln(θss / 0.5°) / (2π · Hz · Zeta) |
| "몸 움직임과 안 맞아" | `sample` `pelvis` F0 대 마지막 프레임 변위와 의도 이동 거리의 차 > 0.01 * H | 이동을 `root_offset`에 넣고 다시 굽는다 |

대표 체인: 측면 급정지(골반 0.12 m = 0.13 * H, F10→F13). 기준 클립(물리 없음):
```json
{"op":"clip-edit","model":"beast.glb","clip":"Lunge","output":"tail_ref.glb","fps":30,"frames":76,
 "keyposes":[{"frame":0,"curve":"linear","root_offset":[0,0,0]},{"frame":10,"curve":"linear","root_offset":[0,0,0]},{"frame":13,"curve":"linear","root_offset":[-0.12,0,0]},{"frame":75,"root_offset":[-0.12,0,0]}],
 "ik_targets":[{"bones":["front_upper_leg.L","front_shin.L","front_paw.L"],"target_pos":[0.1113,0,-0.35]},{"bones":["front_upper_leg.R","front_shin.R","front_paw.R"],"target_pos":[-0.1111,0,-0.3506]},{"bones":["hind_upper_leg.L","hind_shin.L","hind_paw.L"],"target_pos":[0.1113,0,0.35]},{"bones":["hind_upper_leg.R","hind_shin.R","hind_paw.R"],"target_pos":[-0.1116,0,0.3511]}]}
```
꼬리 물리(축 A, N10 14 f):
```json patch=clip-edit
{"output":"tail_26.glb","bake_physics":{"spring_chains":[{"Bones":["tail_0","tail_1"],"Hz":2.6,"Zeta":0.22}],"warmup_s":0.2}}
```
게이트: 두 클립을 같은 프레임에서 재 θ, N10, `pelvis` 변위(0.12 m)를 계산한다.
```json
{"op":"sample","model":"tail_26.glb","clip":"Lunge","bones":["tail_0","tail_1","pelvis"],"frames":[0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31,32,33,34,35,36,37,38,39,40,41,42,43,44,45,75]}
```
```json patch=sample
{"model":"tail_ref.glb"}
```
축 B 보조 체인(8 f):
```json patch=clip-edit
{"bake_physics":{"spring_chains":[{"Bones":["tail_0","tail_1"],"Hz":2.6,"Zeta":0.5}],"warmup_s":0.2}}
```
진폭 10° + 클램프 회피(Tier A, θpeak 9.33°, N1° 15 f):
```json patch=clip-edit
{"bake_physics":{"spring_chains":[{"Bones":["tail_0","tail_1"],"Hz":2.6,"Zeta":0.22,"MaxBendDeg":10,"Inertia":0.2}],"warmup_s":0.2}}
```
바람 + 예열(θss 약 9.4° < 25°, 예열 흔들림 0.3°. 같은 바람·예열의 정지 없는 클립 대비 θpeak 14.56°, N10 17 f, N1° 18 f):
```json patch=clip-edit
{"bake_physics":{"spring_chains":[{"Bones":["tail_0","tail_1"],"Hz":1.2,"Zeta":0.5,"WindDrag":0.05}],"wind":[1,0,0],"warmup_s":0.8}}
```
2패스: 위에서 본 시퀀스 F10~28.
```json
{"op":"shot","actors":[{"model":"tail_26.glb","beats":[{"clip":"Lunge","t0":0,"t1":2.5}]}],"fps":30,"start_frame":10,"end_frame":28,"format":"png_seq","output":"tail_top","width":480,"height":480,"renderer":"gpu",
 "camera":{"pos":[-0.06,2.2,0.55],"target":[-0.06,0.6,0.55],"up":[0,0,-1],"fov_deg":30}}
```
판독(`tail_top/rgb_00NN.png`): F13(S)에 꼬리가 진행 반대쪽으로 최대(θpeak 16°), F15~16에 기준선을 지나 F18에 반대쪽 약 8°(θpeak의 50%), F24에 약 3°(θpeak의 20%), F30 이후 1.3° 이하. S 뒤 기준선을 3회 이상 넘으면 Zeta 부족, 반대쪽으로 넘지 않고 돌아오면 Zeta 과다다. S 전후 2 f 이상 같은 각에 붙어 있으면 `MaxBendDeg` 클램프다.

> 검증: 2026-12-09 `clip-edit` bake + `sample` + `shot`. 대표 2.6/0.22 θpeak 16.21°, N10 14, N1° 19, `pelvis` 변위 0.12 m. 예열 흔들림(F0~F10) 1.2·0.5: 9.4 / 2.0 / 1.2 / 0.3 / 0.2°, 2.6·0.22: 13.0 / 2.2 / 0.8 / 0.3 / 0.2°(예열 0 / 0.3 / 0.6 / 0.8 / 1.0 s).
