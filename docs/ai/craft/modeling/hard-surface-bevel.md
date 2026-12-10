# 하드서피스 베벨 위계와 휴식면
> 무기·소품의 파트별 차등 베벨, 파팅 음각, 칼날 예외 | op: `mesh-polish`, `mesh-qa`, `shot`, `forma` | 선행 무렌더 게이트: `mesh-qa` stage 4 `passed` + `edge_finish.worst_razor_spans[]`(상위 5개만, 3단 사각지대) | 경계: `docs/ai/modeling.md`의 5단계 루프·레시피는 반복하지 않고 가리키기만 한다.

`mesh-qa` 실패 시 표준 1회 수정: `formframe mesh-polish --standalone --json polish.json`(`{"op":"mesh-polish","model":"in.glb","output":"in_pol.glb","mode":"auto"}`) → 같은 `stage`·`style`로 `mesh-qa` 재실행. 남은 `failed_checks`는 4단 축 A 첫째 공식(원기둥·원뿔 파트 `sdf_fillet`)으로 간다. (실측 `raw_forma.glb` stage 4: SLIVER 48개·RAZOR·NOISY·UV_OVERLAP → `mode:"auto"` 1회 뒤 RAZOR·NOISY·UV는 풀렸지만 SLIVER는 300개 3.0%로 늘었다.)

계측: H = 물체 높이(키트 `sword.glb` 1.03 m), T = 파트 최소 두께, S = 파트 최대 변, vox = S / `sdf_resolution`(`src/mesh_polish.rs:1466-1467`). bevel_px = `bevel_radius` × (세로 px / 2) / tan(`fov_deg`/2) / 카메라 거리, 거꾸로 1 px를 내는 반경 = 거리 × tan(`fov_deg`/2) / (세로 px / 2). 지표는 `mesh-qa` 응답의 `edge_finish.razor_edge_ratio`(razor 변 길이 / 전체 변 길이, `src/mesh_qa.rs:535`), `edge_finish.razor_edge_count`, `detail_hierarchy.rest_pct`, `gate.failed_checks`.

## 1단 — 의도 스위치 (3D Creative Coordinates)
| 좌표 | 이 카드에서 바뀌는 수치 |
|---|---|
| `[매체·연출 톤]` 시네마틱 실물(축 A) | 4단 축 A 열. |
| `[매체·연출 톤]` 스타일라이즈드(축 B) | 4단 축 B 열. 판정은 축 B도 `hard_surface`로 한다. |
| `[카메라 거리·스케일]` 근접(최근접 컷 bevel_px ≥ 1) | 베벨이 화면 픽셀을 바꾸기 시작하므로 반경을 고른다: 반경 = max(1 px 역산값, `sdf_fillet` 파트는 2.9 vox), 상한 0.25 * T. (키트 실측: 칼날 0.002 m 대 0.0005 m 렌더 차이 픽셀 1 px 630개, 2 px 1198개, 3 px 1872개.) |
| `[카메라 거리·스케일]` 원경(bevel_px < 1) | 반경은 3단 Locked 하한만 지키고 렌더 확인용 재시도는 하지 않는다(0.38 px에서 s1과 s3 렌더가 눈으로 같다). |
| `[질량·에너지 등급]` 파트 크기 | 반경 순서 대 > 중 > 칼날: 가드 0.0058 * H [1.7m 기준 0.0099 m] > 폼멜 0.0039 * H [0.0066 m] > 그립 0.0027 * H [0.0046 m] > 칼날 0.0019 * H [0.0033 m]. |
| `[런타임 환경 체크]` Free Core | 기준: 모든 키가 공개 `mesh-polish`·`mesh-qa`·`shot`·`forma` 스키마에 있는가. 있음, 애드인 승격점 0개. |

## 2단 — 강약 배분표 (Precision Focus 20% vs Economy & Cheat 80%)
| 구분 | 대상 | 수치 기준과 수단 |
|---|---|---|
| 20% | 3면 모서리(칼날 끝·어깨, 상자 끝) | 스팬 `edge_count` ≥ 15이고 평균 ≥ 60°면 모서리 별이다(4단 축 A 둘째 공식). |
| 20% | `sdf_fillet` 노출 모서리 | 반경 ≥ 2.9 vox(4단 축 A 셋째 공식). |
| 20% | 파팅 홈 | `sdf_fillet` 파트에만, 간격 ≥ 홈 폭 4배. 홈마다 zebra가 홈 폭 약 2배 범위에서 고리로 일그러지며 폭·깊이·`profile` 8변형이 같았다(엔진 한계). (키트 실측: 그립 폭 3.6 vox 홈 2·3·4줄 모두 stage 4 PASS, 고리 겹침 없음.) |
| 80% | 넓은 평면, 원경 파트 | `rest_pct` ≥ 45면 손대지 않고, 원경 파트는 `segments` 1과 Locked 하한 반경으로 둔다. 게이트 PASS면 이 영역 재시도 턴은 0회다. |

## 3단 — 자유도 분리 바닥선 (Locked vs Free DoF & Solver Reality)
| 대상 | Locked | Free |
|---|---|---|
| 외곽 실루엣 | 반경 ≤ 0.25 * T, stage 4 watertight | 단면 프로필 |
| 칼날(`edge_bevel`) | 반경 ≤ 0.25 * T, `segments` 1 | 반경 0.04~0.17 * T |
| `sdf_fillet` 파트 | 노출 모서리 반경 ≥ 2.9 vox, `sdf_resolution`·(1 + 2·r/S) + 4 ≤ 148 | 반경 0.09~0.27 * T |
| 홈 | `edge_bevel` 파트 금지, 간격 ≥ 홈 폭 4배 | 위치·`profile`·폭·개수 |
| 의도된 각 개방 | 그 파트 `part_rules[].angle_deg`를 면 이면각보다 크게(5..170) | 어느 파트를 열지 |

- 파트 규칙이 전역값을 덮고(`src/mesh_polish.rs:2117-2122`) `sdf_fillet_mesh`(`:1446`)에는 `segments` 인자가 없다. 모든 파트에 규칙이 있으면 전역 `bevel_radius`·`segments`는 효과 0이다(키트 실측: 빼도 파트 형상이 비트 단위로 같다).
- `part_rules[].angle_deg`는 베벨할 변의 최소 이면각이다. 가드에 95를 주면 90° 모서리 12개가 생짜로 남아도 razor 0.8%로 통과하고 스팬에 guard 12변 90°가 뜬다.
- `mesh-polish` 자체 `razor_edge_ratio_after`는 `mesh-qa`와 달라(2.8% 대 4.0%, `src/mesh_polish.rs:2299-2307`) 판정은 `mesh-qa`로 한다.
- `sdf_fillet` 격자는 축당 148칸에서 잘려(`src/mesh_polish.rs:1471-1473`) Locked 식을 넘으면 먼 쪽 표면이 열린다. stage 3은 watertight를 안 본다(`src/mesh_qa.rs:1148`).
- `style:"stylized"`는 razor 한도 0.05 → 0.12, 핀치 한도 0 → 2를 함께 푼다(`src/mesh_qa.rs:981-986`).
- 사각지대 1: `worst_razor_spans`는 변 길이 합 상위 5개만 나온다(`src/mesh_qa.rs:593-602`). `razor_edge_count` − Σ`edge_count` > 0이면 목록 밖 스팬이 있다(대표 체인 72 − 15 = 57). 근접 파트는 2패스 `_curvature`로 본다.
- 사각지대 2: razor 비율은 메시 전체 변 길이 대비라 작은 파트 하나가 통째로 생짜여도 걸리지 않는다(위 가드 0.8%).
- 사각지대 3: `detail_hierarchy`는 면적 가중이다. 삼각형의 최대 이면각 < 8°면 rest, < 28°이거나 √면적 ≥ 0.04 × 대각이면 secondary, 그 밖은 micro다(`src/mesh_qa.rs:914-919`). 칼날이 길이 1구간(12삼각형)이면 넓은 면 삼각형이 끝 90° 변에 닿고 커서 secondary로 세진다.
- 사각지대 4: `shading_pinch_count`는 razor 변에 닿은 면을 건너뛴다(`src/mesh_qa.rs:638-645`). 모서리 별, `sdf_fillet` 크리스, 홈 주변 zebra 일그러짐은 게이트에 안 잡힌다(칼날 s3 별, 가드 1.9 vox 크리스도 stage 4 PASS).

## 4단 — 유파 대립 축 & 연동 보상 공식 (Rival Axes & Coupled Formulas)
[축 A: 시네마틱 히어로 모델러 (실물 다단 베벨·캐치라이트 연속성)] vs [축 B: 스타일라이즈드/절삭 무기 조형가 (칼날 능선 preserve_sharp·과장된 대소 볼륨 대비)]

| 결정 지점 | 축 A | 축 B |
|---|---|---|
| 큰 덩어리 반경 | 0.2 * T [가드 T 0.03 m: 0.006 m = 0.0058 * H] | 0.27 * T [0.008 m = 0.0078 * H] |
| 칼날 능선 수단 | `edge_bevel` 0.17 * T [0.002 m = 0.0019 * H] s1 모따기 | 0.04 * T [0.0005 m = 0.0005 * H] s1, 또는 길이 4구간 원본에 `preserve_sharp` |
| 의도된 각 | 모든 파트를 베벨한다 | 절삭면을 `angle_deg`로 생짜로 연다(razor ≤ 0.05 안에서) |

- [축 A] If 넓은 면 파트의 `edge_bevel` 반경 ↑ → 띠 삼각형이 secondary로 세져 rest 하락(랜턴 s2: 0.0034 * H 56% → 0.02 * H 19%, `NOISY_OVERDETAIL`) → Must 원기둥·원뿔 파트 `sdf_fillet` + Locked 격자식(0.0068 * H에서 몸통·뚜껑만 `sdf_fillet`: rest 82%, SLIVER 0.0%).
- [축 A] If 칼날 `segments` 3(캐치라이트 다단) → 끝·어깨 8개 모서리에 21변 80.6° 별(s2 15변 80.5°), 끝 넓은 면 zebra 끊김 → Must 칼날 `segments` 1 + 반경 0.17 * T 유지로 모따기 띠 폭 확보(스팬 3변 68°, 끝 zebra 연속).
- [축 A] If `sdf_fillet` 반경 < 2.9 vox(가드 0.004 m = 1.9 vox) → 끝면 세로 필렛에 크리스(`_curvature` 세로 노랑 선과 자홍, guard ≥ 35° 변 13개·최대 56°, zebra 끊김), stage 4는 PASS 그대로 → Must 반경을 2.9 vox 이상(0.006 m: 크리스 사라짐, 2.6 vox는 모서리 자홍 잔존) + 반경을 못 올리면 `sdf_resolution`을 올리되 Locked 격자식 안에서.
- [축 B] If 칼날을 `preserve_sharp`로 → 길이 1구간 원본이면 rest 28% `NOISY_OVERDETAIL` FAIL → Must 칼날 원본을 `forma` `loft`로 길이 4구간 이상 다시 만든다(rest 65% PASS) + 생짜 능선의 razor 비율 ≤ 0.05 확인(1.8%, 스팬 blade 64변 78°).
- [축 B] If 작은 파트의 `sdf_fillet` 반경·해상도 ↑ → 격자 초과로 열림(폼멜 S 0.045 m, r 0.004 m, res 128: 154.8 > 148) → Must `sdf_resolution` ≤ 144 / (1 + 2·r/S) + stage 4 게이트(res 112: 135.9, PASS).

| 상황 | 규칙 | 키 | 키트 실측 |
|---|---|---|---|
| 축 B 칼날 0.17 → 0.04 * T | 지표상 단일 수정. 원경 띠 소실(0.38 × 0.0005 / 0.003 = 0.06 px)은 가드 0.27 * T 대소 대비로 메운다: 체감용, 지표 무관 | 칼날·가드 `bevel_radius` | rest 67 → 83%, micro 27 → 10%. 가드 0.004 → 0.008 m는 지표 변화 0 |
| 홈을 `edge_bevel` 파트에 | 금지 | `grooves[].part` | 칼날 plane_ring 4줄 `NON_MANIFOLD` 28 |
| 칼날 반경 > 0.25 * T | 금지 | 칼날 `bevel_radius` | 0.004 m(0.33 * T) `NON_MANIFOLD` 8, `NOT_WATERTIGHT` |

## 5단 — 감독 피드백 → 센서 처방 → 진단 시트 (Critique → Sensor Fix → Sheet)
1패스

| 감독 불만 | 센서와 임계 | 처방 |
|---|---|---|
| "모서리가 칼처럼 생짜다" | stage 4 `edge_finish.worst_razor_spans[]`에 칼날이 아닌 파트의 `mean_dihedral_deg` ≥ 60, 또는 `razor_edge_count` − Σ`edge_count` > 0이면 2패스 자홍 확인. `razor_edge_ratio`는 보조(3단 사각지대 2) | 그 파트 반경 ≤ 0.25 * T로 베벨, 의도된 각이면 `angle_deg`로 연다 |
| "모서리 끝이 찌그러졌다" | 스팬 `edge_count` ≥ 15이고 `mean_dihedral_deg` ≥ 60 | 상자 파트 `sdf_fillet`, 칼날 `segments` 1 |
| "필렛에 주름 선이 있다" | 무렌더 센서 없음(3단 사각지대 4): 반경 / (S / `sdf_resolution`) < 2.9 vox를 계산으로 잡는다 | 반경 ≥ 2.9 vox |
| "면이 지저분하다" | `detail_hierarchy.rest_pct` < 45 | 넓은 면 파트 반경 축소 또는 `sdf_fillet`, `preserve_sharp` 파트는 원본 길이 4구간 이상 |
| "구멍이 있다" | stage 4 `gate.failed_checks`에 `NOT_WATERTIGHT` | `sdf_fillet` 파트의 경계 변이면 Locked 격자식대로 `sdf_resolution` 하향, `NON_MANIFOLD`가 함께 있고 `edge_bevel` 파트면 반경 ≤ 0.25 * T |

대표 체인(축 A):
```json
{"op":"mesh-polish","model":"sword.glb","output":"hsb_a.glb","mode":"edge_bevel","sdf_resolution":96,"part_rules":[{"match":"guard","mode":"sdf_fillet","bevel_radius":0.006},{"match":"pommel","mode":"sdf_fillet","bevel_radius":0.004},{"match":"grip","mode":"sdf_fillet","bevel_radius":0.0028},{"match":"blade","bevel_radius":0.002,"segments":1}],"grooves":[{"kind":"plane_ring","part":"grip","point":[0,-0.04,0],"normal":[0,1,0],"width":0.006,"depth":0.0015,"profile":"u"},{"kind":"plane_ring","part":"grip","point":[0,0.04,0],"normal":[0,1,0],"width":0.006,"depth":0.0015,"profile":"u"}]}
```
```json
{"op":"mesh-qa","model":"hsb_a.glb","stage":4,"style":"hard_surface"}
```
그립 0.0028 m(1.7 vox)는 양 끝이 가드·폼멜에 묻혀 노출 모서리가 없다(0.005 m면 홈이 메워져 흐려진다).

축 B(달라지는 키만, 판정도 `hard_surface`):
```json patch=mesh-polish
{"output":"hsb_b.glb","part_rules":[{"match":"guard","mode":"sdf_fillet","bevel_radius":0.008},{"match":"pommel","mode":"sdf_fillet","bevel_radius":0.004},{"match":"grip","mode":"sdf_fillet","bevel_radius":0.0028},{"match":"blade","bevel_radius":0.0005,"segments":1}]}
```
```json patch=mesh-qa
{"model":"hsb_b.glb"}
```
축 B 능선 `preserve_sharp`: 키트 원본(길이 1구간)은 FAIL, 길이 4구간으로 다시 만든 원본은 PASS.
```json patch=mesh-polish
{"output":"hsb_ps.glb","part_rules":[{"match":"guard","mode":"sdf_fillet","bevel_radius":0.006},{"match":"pommel","mode":"sdf_fillet","bevel_radius":0.004},{"match":"grip","mode":"sdf_fillet","bevel_radius":0.0028},{"match":"blade","preserve_sharp":true}]}
```
```json patch=mesh-qa expect=fail
{"model":"hsb_ps.glb"}
```
```json
{"op":"forma","args":["eval","--no-strict","--scene","-","-o","sword_l4.glb"],"compact":true,"stdin":"blade = loft([(0.11+0.2*k, [(-0.025,-0.006),(0.025,-0.006),(0.025,0.006),(-0.025,0.006)]) for k in range(5)])\nguard = box(0.2,0.035,0.03) | move(0,0,0.095)\ngrip = cyl(0.016,0.16,segs=16)\npommel = box(0.045,0.035,0.04) | move(0,0,-0.1)"}
```
```json patch=mesh-polish
{"model":"sword_l4.glb","output":"hsb_ps4.glb","part_rules":[{"match":"guard","mode":"sdf_fillet","bevel_radius":0.006},{"match":"pommel","mode":"sdf_fillet","bevel_radius":0.004},{"match":"grip","mode":"sdf_fillet","bevel_radius":0.0028},{"match":"blade","preserve_sharp":true}]}
```
```json patch=mesh-qa
{"model":"hsb_ps4.glb"}
```
격자 초과 시연:
```json patch=mesh-polish
{"output":"hsb_open.glb","sdf_resolution":128}
```
```json patch=mesh-qa expect=fail
{"model":"hsb_open.glb"}
```
2패스(게이트 통과 뒤 한 번): 가드·그립 컷과 칼날 끝 근접 컷.
```json
{"op":"shot","model":"hsb_a.glb","output":"hsb_a.png","frame":0,"width":800,"height":600,"look_preset":"modeling_catchlight","passes":["rgb","zebra","curvature"],"camera":{"pos":[0.22,0.2,0.28],"target":[0,0.08,0],"fov_deg":35}}
```
```json patch=shot
{"output":"hsb_a_tip.png","camera":{"pos":[0.1,0.97,0.12],"target":[0,0.9,0],"fov_deg":30}}
```
판독: `_zebra` 줄무늬가 가드 모서리를 끊김 없이 감아 돌고 칼날 끝 모따기 띠에서 꺾임 없이 연속인가. `_curvature` 자홍(255,24,118)은 razor 변(이면각 ≥ 35°이고 베벨 띠가 아닌 변, `shot`이 35° 고정, `src/shot.rs:3106`)에서 화면상 1.8 px 안의 픽셀이다(`src/shot.rs:2621-2651`, 판정 `:1703-1706`). 정점 값 2 + 각/180(`src/mesh_qa.rs:298`)은 래스터에서 [-1, 1]로 잘려 자홍은 각도를 구분하지 않으므로 각도는 `worst_razor_spans`로 본다. 칼날 s1 끝처럼 의도한 모따기 교점의 자홍은 허용하고, `sdf_fillet` 파트 위에 세로 노랑 선과 함께 있으면 반경 < 2.9 vox 크리스라 반경을 올린다. 홈 양옆 홈 폭 약 2배 안의 zebra 고리는 홈 탓이다(엔진 한계). 그보다 먼 완만한 물결이 연마 전 원본에도 같은 주기로 있으면 원근 zebra의 기본 반응이라 고치지 않는다(그립 res 64와 96에서 같음).

> 검증: 2026-12-09 `mesh-polish`→`mesh-qa` stage 4→`shot`. 축 A hsb_a PASS(razor 0.05%, rest/secondary/micro 67/6/27, pinch 0, watertight, 스팬 blade 3변 68.2°, razor 72개 중 목록 15개). 축 B hsb_b PASS(razor 0.0%, 83/6/10). `preserve_sharp` 키트 원본 hsb_ps FAIL `NOISY_OVERDETAIL`(rest 28%), 길이 4구간 원본 hsb_ps4 PASS(rest 65%, razor 1.8%). 격자 초과 hsb_open FAIL `NOT_WATERTIGHT`(경계 변 428).
