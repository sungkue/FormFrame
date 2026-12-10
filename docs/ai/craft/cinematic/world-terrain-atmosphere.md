# 월드 원경: 전경 실루엣 20%, 지형·대기 치팅 80%
> 지형·대기·구름·스캐터가 있는 외경 컷 | op: `shot` | 선행 무렌더 게이트: 320×180 `renderer:"gpu"` `shot`의 `result.visual_readability` + `depth` AOV 원경 질감비 | 경계: `docs/ai/lookdev.md`(필드 소개), 인물 조명·노출·태양 복사는 `lighting-depth-mood.md`. 기존 레시피는 가리키기만 한다.

H = 1.70 m, R = `terrain.radius`(alpine 2,600 m). fg·luma 정의는 `lighting-depth-mood.md`(경고 < 0.28). 거리 d ≈ (1 − v/255)·1.45·R(`depth` AOV 값 v, `src/shot.rs:961-966`, `:3626`, 한 칸 14.8 m). Q = 먼 띠(d ≥ 0.115·R [300 m]) luma 표준편차 ÷ 가까운 띠(d ≤ 0.029·R [75 m]) 표준편차, 두 띠에서 GPU `_mask.png` ≠ 0 픽셀을 뺀다. Q ≈ 1이면 공기 원근이 없고 0이면 원경이 단색 판이다. 가시거리 V ≈ 3.912 / `atmosphere.haze_density`(`fog_t = 1−exp(−haze·d)`, `src/film/atmosphere.rs:417-418`, 기본 0.00036 = V 10.9 km). 하늘 겹침 덩어리 수 = `instances` 없는 렌더의 depth가 0이고 스캐터 렌더의 depth가 > 0인 픽셀의 4-연결 성분 수(8-연결은 더 적다).

## 1단 — 의도 스위치 (3D Creative Coordinates)
| 좌표 | 바뀌는 수치와 이유 |
|---|---|
| `[매체·연출 톤]` 자연 대기(축 A) | haze 0.003~0.004(V = 0.50~0.38·R)면 원경이 흐려지고(Q 0.38~0.36) fg가 0.31을 넘는다(0.317~0.325). 0.002는 fg 0.305로 미달이다. 태양 역광, ambient 0.04. |
| `[매체·연출 톤]` 극적 실루엣(축 B) | 어두운 사면을 배경으로 쓰고 주인공만 스포트 key와 림으로 밝힌다. 사면이 밝아지지 않게 haze 0.001, ambient 0.02(4단). |
| `[카메라 거리·스케일]` 카메라 높이 | 축 A는 상반신이 지평선 위 하늘에 걸려야 한다. 카메라 0.15 * H [0.25 m]에서 fg가 가장 높고 올릴수록 내려간다(640×360: 0.25/0.35/0.45/0.55 m → 0.320/0.296/0.287/0.283). |
| `[질량·에너지 등급]` 지형 규모 | `aerial_fog`는 미터 단위로 `far_end`에서 원래 색을 100% 지운다(`src/film.rs:1099-1106`, `src/gpu/shaders.rs:2337-2358`). 기본 4/18/65 m는 인물 규모라 지형에서 Q 0.361 → 0.056이다. `far_end` ≥ R. |
| `[런타임 환경 체크]` Free Core | 코어 키만 쓴다. 볼류메트릭 구름(1.2~2.6 km 28스텝, `src/gpu/shaders.rs:3136-3160`)은 GPU에만 있고 CPU는 1,400 m 2D 판이다(`src/film/atmosphere.rs:306-327`). `auto`는 GPU가 바쁘면 CPU로 바뀌므로 `renderer:"gpu"`로 고정한다. |

[Tier S — Add-in 승격 레짐] 코어 상한: `terrain.radius` 30,000 m, `rings` 220, `sectors` 256, 그룹당 `scatter.count` 1..=50,000(`src/environment.rs:496-497`), 방향광 그림자 맵 1장(1,024)이 초점 거리의 2배까지(`src/film.rs:700-702`). `src/ext.rs:339-351`의 scene hook은 지형·인스턴스 파싱 전에 장면 JSON을 합성한다(`src/shot.rs:3305`). 그룹을 나눠 개수 상한을 피할 수는 있지만 결과도 같은 코어 상한을 지키고, 그림자 맵 한계는 훅으로 풀리지 않는다. [Tier A — Free Core 무에러 최상위 대안] 아래 대표 체인(예약어 0개).

## 2단 — 강약 배분표 (Precision Focus 20% vs Economy & Cheat 80%)
| 구분 | 대상 | 수치 기준과 수단 |
|---|---|---|
| 20% | 주인공 실루엣 | 320×180 게이트 fg ≥ 0.31(0.28 + 해상도 여유 0.03, 키트 320→1280에서 0.325→0.302). 축 A는 태양 역광을 `light_keys`에 복사하고 ambient ≤ 0.04로 둔다. |
| 20% | 능선 실루엣 | (먼 띠 평균+0.05) ÷ (하늘 평균+0.05) ≥ 0.9(`aerial_fog` 65 m는 0.696). `depth`의 스카이라인 열에서 능선 거리 구간을 읽어 구간마다 `instances` 그룹을 둔다. 근·중경 그룹은 `min_radius`~`radius` = 그 구간(키트 0.015~0.029·R [40~75 m]), 크기 0.9~1.8 * H [1.5~3 m]. 먼 그룹은 `min_radius` ≥ 0.115·R, `min_height` ≥ 0.5·`terrain.height`, 크기 15~26 * H [25~45 m]로 둔다. `min_height`는 덩어리 수가 아니라 크기를 바꾼다(640×360 평균 23 px 대 균일 19 px). 두 그룹이면 하늘 겹침 47개(근경 23개)다. |
| 20% | 중경 크기 단서 | 발 선 화면 차 < cam_h·f_px/D1이라 축 A(카메라 0.25 m, D1 5.4 m, 720p)에서 최대 46 px(6.4%)다. 카메라 0.35~0.55 m는 fg < 0.31이고, 0.55 m에서도 4족(D2 12.5 m)은 작은 짐승으로 읽혔으며 20 m로 옮기면 근경 언덕에 가려졌다(눈 확인). fg ≥ 0.31과 actor 크기 단서를 함께 만족하는 구성은 없었다. 크기 단서는 능선 그룹 소품에 맡긴다. |
| 80% | 지형 그림자 | `terrain.bake_shadows`(정점 14스텝, 최소 0.22, `src/environment.rs:222-256`)는 기본으로 켜 둔다. 켬/끔 차이가 fg 0.006, Q 0.010이라 이 영역에는 재시도 턴을 쓰지 않는다. |
| 80% | 구름 | `atmosphere.clouds` coverage 0.35, 나머지는 기본값. 게이트 PASS면 수정 0회. |
| 80% | 스캐터 밀도 | 개수 = 목표 밀도 × π(radius² − min_radius²). 면적 균일 분포다(`src/environment.rs:549-561`). 12~400 m에 60개를 두면 화면에 0개, 2,000개면 9개가 보였다. 밀도 외에는 재시도 턴을 쓰지 않는다. |

## 3단 — 자유도 분리 바닥선 (Locked vs Free DoF & Solver Reality)
| 축 | Locked | Free | 솔버 실제 동작 |
|---|---|---|---|
| 태양 | `light_keys`를 쓰면 `key_dir`·`key_color`에 태양값 | 고도·방위 | 복사 규칙은 `lighting-depth-mood.md` 3단. 색은 Kasten(1966) 대기질량(요청서의 Kasten-Young 아님, `src/film/atmosphere.rs:45-66`). |
| 접촉 그림자 | 지형이 있으면 `contact_shadows:false` | 없음 | `quality:"high"`+그림자와 `cine_epic_exterior`에서 기본으로 켜진다(`src/film.rs:204`, `src/film/presets.rs:646`). 6스텝 화면 공간 판정(`src/film.rs:1080-1082`, `src/gpu/shaders.rs:2300-2325`)이 30 m 안 근경 지형에 계단 띠를 만든다. |
| 대기 안개 | `aerial_fog`는 끄거나 `far_end` ≥ R | 색 | `height_falloff`는 월드 높이가 아니라 화면 행을 쓴다(`src/film.rs:1129-1133`). |
| 높이 안개 | `height_fog_density` ≤ 0.01 | falloff | 0.03이면 fg 0.291→0.274. |

| 물리 이탈 | 임계 | 반드시 동반할 증거 |
|---|---|---|
| 짙은 박무 | haze > 0.004(V < 0.38·R) | 100~300 m 언덕이 잠겨 먼지 낀 평원처럼 읽힌다. 화면에 원인(먼지 바람, 새벽 안개)을 둔다. |
| `aerial_fog` 색 치팅 | `far_end` < R | 원경이 단색 판(Q 0.056). `far_end` ≥ R이면 색만 입고 Q 0.286이 남는다. |
| 외경 스포트 key(축 B) | `spot_lights`가 주인공만 비춘다 | 화면 안에 횃불, 달, 모닥불 같은 광원의 원인을 둔다. |

- 사각지대 1: fg는 actor 0 경계만 잰다. 원경이 단색 판이 되어도(Q 0.056) 통과한다. 그래서 Q를 보조 게이트로 둔다.
- 사각지대 2: CPU `mask` AOV는 지형도 칠하므로(주인공 면적 69%, GPU 1.06%) Q는 GPU AOV로 잰다. 마스크를 빼지 않으면 Q가 0.361 대신 0.326이다. GPU `mask`는 스캐터 인스턴스도 칠한다(근경 그룹으로 2.3% → 3.6%).
- 엔진 한계: `instances[].model`은 절대 경로로 바뀌지 않아(`src/ops.rs:267-275`) 상대 경로가 `os error 2`를 낸다. 절대 경로를 쓴다. `transforms`는 지형 높이에 붙지 않으므로(`src/environment.rs:466-480`) 능선 배치는 `scatter`로 한다.

## 4단 — 유파 대립 축 & 연동 보상 공식 (Rival Axes & Coupled Formulas)
[축 A: 자연주의 촬영감독 DP (물리 대기·GI·부드러운 공기 원근)] 대 [축 B: 극적 로우키 무드 디렉터 (8:1 고대비·강제 림라이트·암부 과감 매몰)]

| 결정 | 축 A | 축 B |
|---|---|---|
| 배경 | 밝은 하늘(카메라 0.15 * H [0.25 m]) | 어두운 사면(카메라 1.41 * H [2.4 m], target 0.47 * H [0.8 m]) |
| 원근 | haze 0.003~0.004 | haze 0.001(사면을 밝히지 않는다) |
| ambient | 0.04 | 0.02 |
| key | 태양 역광 복사 | 주인공 스포트 key(d = 1.94 * H [3.3 m], intensity 20) |
| 림 | 쓰지 않는다 | 주인공 `material_overrides` 림 1.6 |
| `aerial_fog` | 끈다 | `far_end` 3,000 m로 색만 입힌다 |

| 공식 | 키트 실측 |
|---|---|
| [축 A] If haze를 기본 0.00036으로 둠 → 원경이 선명하고 주인공 뒤 지형이 어두워 fg 하락 → Must haze 0.003~0.004 + 태양 역광 유지(카메라 0.15 * H 고정) | Q 1.06 → 0.38~0.36, fg 0.252 warn → 0.317~0.325 |
| [축 B] If 어두운 사면 앞에 역광 태양만 둠 → 주인공과 사면의 luma가 같아져 fg 붕괴 → Must 주인공 스포트 key + 주인공 림 1.6 | fg 0.098 warn → 스포트 0.270 warn → 스포트+림 0.324(320), 1280×720 0.338 |
| [축 B] If 최상위 `rim_light` → 지형이 fresnel로 밝아져 매몰이 풀림(가까운 띠 평균 0.068→0.245) → Must `material_overrides`의 `rim_light` | `match:"*"`는 지형에 닿지 않았다(0.068) |
| [축 B] If 원경 색조를 위해 `aerial_fog:true`(65 m) → 원경이 `far_color` 단색 판 → Must `far_end` ≥ R(3,000 m) | Q 0.056 → 0.286 |
| [축 A·B] If 근경 계단 띠를 없애려 `contact_shadows:false` → 발 접촉 감쇠 0.72(`src/film.rs:1080-1081`)가 사라짐 → Must 주인공을 초점 거리 2배 안에 두어 그림자 맵(1,024)으로 접지 | 띠 사라짐, 발밑 그림자 유지(눈 확인), fg 0.363 → 0.325 |

| 상황 | 규칙 | 키 | 키트 실측 |
|---|---|---|---|
| 정면 태양 | 카메라 전방과 태양 사이 각을 좁혀 역광으로 둔다. 지형·주인공 색 변경으로는 통과하지 못했다 | `sun_azimuth_deg` | 12.9° 통과(0.338), 143.5° 실패(0.079~0.105, 주인공 albedo 0.06이어도 0.264). 그 사이 각은 미측정 |

## 5단 — 감독 피드백 → 센서 처방 → 진단 시트 (Critique → Sensor Fix → Sheet)
1패스

| 불만 | 센서(호출·필드·임계) | 처방 |
|---|---|---|
| "인물이 풍경에 묻혀" | 320×180 GPU `shot` `result.visual_readability.min_figure_ground_contrast` < 0.31 | 축 A: 역광 태양 복사, ambient ≤ 0.04, 카메라 0.15 * H. 축 B: 스포트 key + 림 1.6 |
| "먼 산이 판때기 같아" | Q < 0.1 | `aerial_fog` 제거 또는 `far_end` ≥ R |
| "먼 산이 너무 선명해" | Q > 0.6 | haze 0.003~0.004 |
| "능선이 CG처럼 매끈해" | 근경(depth ≥ 240) 하늘 겹침 덩어리 0개 | 근·중경 능선 그룹 추가 |
| "산에 계단 무늬가 있어" | 2패스 눈 확인(센서 없음) | `contact_shadows:false` |

게이트(축 A):
```json
{"op":"shot","actors":[{"model":"hero_sword.glb","clip":"Idle"}],"frame":0,"output":"wt_gate.png","width":320,"height":180,"quality":"high","renderer":"gpu","passes":["rgb","mask","depth"],"camera":{"pos":[2.0,0.25,5.0],"target":[0,1.6,0],"fov_deg":40},"tonemap_mode":"hable","contact_shadows":false,"terrain":{"preset":"alpine"},"atmosphere":{"sun_elevation_deg":13,"sun_azimuth_deg":-145,"haze_density":0.004,"clouds":{"coverage":0.35}},"light_keys":[{"frame":0,"key_dir":[-0.559,0.225,-0.798],"key_color":[0.734,0.53,0.273],"key_intensity":1.6,"fill_intensity":0,"rim_intensity":0,"ambient":[0.04,0.044,0.052]}]}
```
최종:
```json patch=shot
{"output":"wt_final.png","width":1280,"height":720}
```
실수 시연 1, 인물 규모 `aerial_fog`(Q가 0으로 간다):
```json patch=shot
{"output":"wt_fog65.png","aerial_fog":true}
```
축 B의 색 치팅(`far_end` 3,000 m):
```json patch=shot
{"output":"wt_fog3k.png","aerial_fog":{"near_start":20,"mid_dist":400,"far_end":3000,"density":1.4}}
```
실수 시연 2, 접촉 그림자(근경 계단 띠):
```json patch=shot
{"output":"wt_contact.png","contact_shadows":true}
```
능선 스캐터(경로 한계로 `norun`. `model`을 절대 경로로 바꿔 실행. fg 0.295, 하늘 겹침 47개):
```json patch=shot norun
{"output":"wt_scatter.png","width":640,"height":360,"instances":[{"model":"prop_raw.glb","scatter":{"count":600,"radius":75,"min_radius":40,"scale_range":[1.5,3],"seed":7}},{"model":"prop_raw.glb","scatter":{"count":3000,"radius":2600,"min_radius":300,"min_height":140,"scale_range":[25,45],"seed":3}}]}
```

축 B(어두운 사면 + 스포트 key + 림, 게이트와 같은 장면):
```json
{"op":"shot","actors":[{"model":"hero_sword.glb","clip":"Idle"}],"frame":0,"output":"wt_axisb.png","width":320,"height":180,"quality":"high","renderer":"gpu","passes":["rgb","mask","depth"],"tonemap_mode":"hable","contact_shadows":false,"terrain":{"preset":"alpine"},"camera":{"pos":[2.0,2.4,5.0],"target":[0,0.8,0],"fov_deg":40},"atmosphere":{"sun_elevation_deg":13,"sun_azimuth_deg":-145,"haze_density":0.001,"clouds":{"coverage":0.35}},"light_keys":[{"frame":0,"key_dir":[-0.559,0.225,-0.798],"key_color":[0.734,0.53,0.273],"key_intensity":1.6,"fill_intensity":0,"rim_intensity":0,"ambient":[0.02,0.022,0.026]}],"spot_lights":[{"id":"key","pos":[1.8,3.0,2.0],"target":[0,1.1,0],"intensity":20,"range":8,"inner_deg":10,"outer_deg":20,"cast_shadows":true}],"material_overrides":[{"match":"*","rim_light":{"strength":1.6,"power":2.6,"backlit":0.65}}]}
```

복합 씬(지형·하늘 + 인물 + VFX)은 `scene.json`을 고치지 않고 요소별로 셀만 패치로 뽑아 한 번에 합친다(Fork-Join, 패치는 `--out-patch`가 만든 `{"params","scope"}` 파일만 받는다):
`formframe explore <축> --standalone --scope sky --json scene.json`(스윕, 시트) → 같은 명령에 `--pick-cell N --out-patch a.json`(렌더 없이 셀 패치. 같은 `--scope` 스윕이 먼저 없으면 "no explore cell" 오류). 요소마다 `--scope`·패치 이름만 바꿔 b.json → `formframe shot --standalone --scope join --override a.json,b.json,output=join.png --json scene.json`(기존 출력은 덮어쓰지 않으므로 새 `output=`). 결과의 `merge_conflicts`(두 패치가 같은 키를 고침)만 확인한다.

2패스: `wt_final.png`와 `_depth.png`를 한 번 연다. (1) 머리·어깨가 지평선 위 하늘에 걸렸는가. (2) 먼 능선이 하늘과 구분되며 가까운 언덕보다 흐린가. 먼 띠가 한 색이면 `aerial_fog`가 원인이다. (3) 지형에 계단 띠가 있으면 `contact_shadows`만 끄고 다시 렌더한다. 사라지면 접촉 그림자, 남으면 그림자 맵(`src/shot/camera.rs:177`)이 원인이다.

> 검증: 2026-12-09, `shot` GPU. 게이트 320×180 fg 0.325, Q 0.361. 최종 1280×720 fg 0.302, Q 0.365. 축 B fg 0.324. `aerial_fog:true` Q 0.056. `far_end` 3,000 m Q 0.286. `contact_shadows:true` fg 0.363, Q 0.320. 능선 스캐터(norun, 별도 실행) 640×360 fg 0.295.
