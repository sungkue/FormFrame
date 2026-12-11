# 유기체 비례: 변곡점 집중과 실루엣 역투영 교정
> 인체·4족 크리처의 비례를 레퍼런스 실루엣에 맞춘다 | op: `shape-diff`, `shot`, `make-model` | 선행 무렌더 게이트: `shape-diff` `output_mode:"gate"` `status` | 경계: `docs/ai/modeling.md`의 5단계 루프는 반복하지 않고 가리키기만 한다.

계측: H = 모델 높이(`hero_static.glb` 1.70 m, `beast_static.glb` 0.94 m). 레퍼런스는 `shot` `passes:["mask"]` 정사영 640 px(또는 같은 배경 분리가 되는 컨셉 아트). 판정은 `output_mode:"gate"`의 `status`와 `failures[]`(`code`, `max_val`, `focus_pos`)만 쓴다. 수치 처방에 쓰는 `silhouette_iou`, `slice_errors[].width_err_pct`(구간 폭 오차 %), `suggested_patches[].recommended_scale`·`recommended_offset_m`·`span`은 같은 요청을 `output_mode:"advisory"`로 한 번 더 돌려야 나온다. 구간 = 슬라이스 축 방향 실루엣 길이 / `slices`(인체 y: 0.042 * H). 코드 PASS = 평균 IoU ≥ 0.90, chamfer ≤ 4 px, |aspect| ≤ 5%, 최대 |slice| ≤ 8%(`src/shape_diff.rs:715-718`).

## 1단 — 의도 스위치 (3D Creative Coordinates)
| 좌표 | 이 카드에서 바뀌는 수치 |
|---|---|
| `[매체·연출 톤]` 사실 비례(축 A) | 사실 레퍼런스에 모든 구간 \|slice\| ≤ 8%. 랜드마크 폭 오차 ±10%는 IoU가 0.957 이상으로 남아 slice만 잡는다. |
| `[매체·연출 톤]` 과장 비례(축 B) | 과장을 레퍼런스 그림에 먼저 넣는다. 사실 레퍼런스에 머리 +20%를 대면 IoU 0.874로 FAIL이다(640 마스크). |
| `[카메라 거리·스케일]` 레퍼런스 해상도 | 마스크 레퍼런스 실루엣 높이 ≥ 540 px, 테두리 여백 ≥ 5%. 해상도가 낮으면 픽셀 양자화가 자기 대조 바닥 오차로 남는다. (키트 실측, 자기 대조 최대 slice: 326 px -16.3% FAIL, 380 px +3.6%, 435 px -6.3%, 489 px -6.6%로 경계 8%까지 여유 1.4%p, 544 px +2.5%.) |
| `[질량·에너지 등급]` 인체 | `axis:"y"`, 정면+측면. 정면 `axis:"x"`는 auto_align이 팔 폭으로 맞춰 허리 +15%·어깨 +12%·머리 +10%를 모두 PASS로 놓친다. |
| `[질량·에너지 등급]` 4족 | 측면 `axis:"z"`(몸 길이 축). `axis:"y"`는 앞다리 굵기 +10%를 +0.8% PASS로 놓친다(행마다 앞다리 앞 끝~뒷다리 뒤 끝을 재기 때문). |
| `[런타임 환경 체크]` Free Core | 기준: 모든 키가 공개 `shape-diff`·`shot`·`make-model` 스키마에 있는가. 있음, 애드인 승격점 0개. |

## 2단 — 강약 배분표 (Precision Focus 20% vs Economy & Cheat 80%)
| 구분 | 대상 | 수치 기준과 수단 |
|---|---|---|
| 20% | 인체 변곡점: 머리-목, 어깨, 허리, 골반, 무릎, 발목 | 프로파일 점을 유지하고 구간 \|slice\| ≤ 8%. 목·어깨 테이퍼 점을 빼면 -30.4%, 허리 오목점을 빼면 +14.5%로 FAIL. |
| 20% | 4족 변곡점: 목-가슴, 배 아랫선, 다리 굵기, 머리 높이 | 측면 `axis:"z"` 구간 \|slice\| ≤ 8%. |
| 80% | 변곡점 사이 완만 곡면 | 현(chord)에서 국소 폭의 2% 이내로 벗어나는 프로파일 점은 지운다(제거점 편차 1.1~1.7%에서 slice +2.5% 유지). 게이트 PASS면 이 영역 재시도 턴은 0회다. `segs`는 이 카드의 센서로 줄이지 않는다(3단 사각지대). |
| 80% | 내부 디테일 | `shape-diff`는 외곽만 본다. 마스크 레퍼런스에서 `internal_edge_match`는 0이므로 판정에 쓰지 않는다. |

## 3단 — 자유도 분리 바닥선 (Locked vs Free DoF & Solver Reality)
| 대상 | Locked | Free |
|---|---|---|
| 슬라이스 축 | 몸의 긴 축(인체 y, 4족 z) | 없음 |
| `slices` | 기본 24(구간 = 축 방향 실루엣 길이 / 24) | 없음 |
| 변곡점 폭 | 구간 \|slice\| ≤ 8% | 변곡점 사이 프로파일 점 수 |
| 포즈 | 레퍼런스와 같은 휴식 자세 | 없음 |

- 모델은 휴식 자세로만 그려진다(`m.rest`, `src/shape_diff.rs:290-291`). 레퍼런스 포즈가 다르면 비례가 아니라 포즈 오차를 잰다.
- `auto_align`은 생략하면 켜지고(`:254`) 슬라이스 축 방향 외곽 크기로 등방 스케일을 맞춘다(`:329-348`). 머리처럼 높이를 바꾸는 끝 파트가 틀리면 모든 구간이 밀린다.
- 구간 폭은 행마다 가장 바깥 두 픽셀 사이 거리다(`:477-500`). 다리 사이 틈처럼 안쪽 빈 공간은 보지 않는다. 그래서 가랑이 높이(다리:몸통 비)는 정면에서 보이지 않고 측면이 잡는다(몸통 아래끝 +0.05 * H: 측면만 -25.9% FAIL, 정면 패치 0개). 측면 레퍼런스를 빼지 않는다.
- `segs`는 실루엣 센서의 사각이다. 4의 배수 `segs`는 정면·측면 외곽 폭이 같아(몸통 프로파일 점 3개 제거 + `segs` 24 → 12에서 slice 변화 0), 근접 셰이딩에서 세로 면 경계가 보여도 PASS다. `segs`를 줄일 때는 가장 가까운 카메라의 3/4 `rgb` 렌더를 눈으로 본다. 허용 면 폭(px)은 측정하지 못했다. `slices`·`axis`를 바꿔 통과시키는 것은 임계 상향과 같은 금지 사항이다(어깨 +12%: 24구간 FAIL, 12구간 PASS).
- `bg_mode` `auto`는 알파가 없으면 테두리 색 기준으로 전경을 가른다(`:120-146`). 배경과 밝기가 비슷한 그늘 면은 배경으로 빠진다(셰이딩 RGB 자기 대조: 인체 512 px slice 38.9%, 4족 1024 px 목 아래가 빠져 33.3% FAIL. 같은 구도 마스크는 인체 +2.5%, 4족 IoU 0.994 PASS). 레퍼런스는 마스크로 만든다.
- `mesh-qa` `organic`의 `CURVATURE_SPIKE`는 메시 주축 방향 반지름 2차 차분이라(`src/mesh_qa.rs:756-878`) T자 단일 메시는 팔 때문에 늘 FAIL이다. 비례 게이트로 쓰지 않는다.

## 4단 — 유파 대립 축 & 연동 보상 공식 (Rival Axes & Coupled Formulas)
[축 A: 시네마틱 히어로 모델러 (실물 다단 베벨·캐치라이트 연속성)] vs [축 B: 스타일라이즈드/절삭 무기 조형가 (칼날 능선 preserve_sharp·과장된 대소 볼륨 대비)]

| 결정 지점 | 축 A | 축 B |
|---|---|---|
| 레퍼런스 | 사실 비례 정면+측면 | 과장 컨셉 정면+측면 |
| 오차가 모인 구간 | 모든 구간을 `recommended_scale`로 레퍼런스에 되돌린다 | 과장 구간 오차는 사실 레퍼런스에서 남기고, 그 밖 구간만 교정한다 |
| 끝 파트(머리) 과장 | 하지 않는다 | +20%까지 키우고 그 중심을 키운 만큼 내려 H를 유지 |

- [축 A] If 허리 프로파일 점 폭 +15% → 점이 위아래 두 구간에 걸쳐 이웃 구간까지 번진다(0.58~0.63 * H +11.3%, 위 구간 +9.6%). IoU 0.981이라 IoU로는 안 보인다(어깨 +12%, 다리 +10%도 IoU 0.957~0.980, slice +9.6~+12.1%) → Must 두 구간에 걸친 점 2개 모두 × `recommended_scale`(허리 0.90, 640 마스크) + 정면·측면 재대조(+3.2% PASS).
- [축 A] If 끝 파트(머리) 반지름 +10% → H +1.2%라 `auto_align`이 전체를 줄여 인접 구간 부호가 뒤집힌다(640 마스크: -63.8% / 바로 위 +21.0%, 배율 2.76은 쓸 수 없다) → Must 머리 중심을 반지름 증가분만큼 내려 H 고정(오차가 머리 구간 3개에 같은 부호로 모인다: +23.7 / +9.9 / +8.5%, aspect +4.3%) + 머리 반지름을 레퍼런스 값으로 되돌려 재대조.
- [축 B] If 끝 파트(머리) +20% 과장 → H +2.5%라 `auto_align`이 몸 전체를 줄여 어깨·목 구간까지 부호가 갈린다(사실 레퍼런스 IoU 0.874, 인접 +79.8 / -29.1%) → Must 머리 중심을 반지름 증가분 Δr만큼 내려 H 유지(IoU 0.963, 오차가 0.83 * H 위에 같은 부호로 모임) + 그 대가인 손실 2개를 컨셉 레퍼런스에 그대로 그려 넣고 교체 뒤 다시 잰다: 턱이 2Δr 내려가 목 길이가 2Δr 줄고(머리 반지름 0.065 * H 기준 2Δr = 0.026 * H [1.7m 0.044 m], 측면 목 구간 +23.5%), 측면 깊이가 늘어 aspect가 +4.3 → +8.5%로 코드 한도 5%를 넘는다(`src/shape_diff.rs:717`).
- [축 A·B] If 전신 단일 메시 접합부를 `mesh-polish` `sdf_fillet`으로 정리 → 1.70 m·`sdf_resolution` 128에서 slice -9.3~-11.0% FAIL, 비다양체도 남음 → Must 접합은 `make-model` 소스에서 고친다(전신 `sdf_fillet`은 비례 게이트를 깨므로 쓰지 않는다).

| 상황 | 규칙 | 키 | 키트 실측 |
|---|---|---|---|
| `recommended_scale` 적용 조건 | 같은 부호가 인접 2구간 이상(한 뷰라도). 두 뷰에 걸친 부위는 두 뷰 모두 | `suggested_patches[]` | 인체 다리 +10%: 측면 4구간 연속 0.909(정면 0개), 머리 +10%: 인접 -63.8 / +21.0% 교차 |
| 레퍼런스가 테두리에 닿음 | 여백 ≥ 5% | `shot` `ortho_scale` | 머리·꼬리 잘린 마스크 자기 대조 IoU 0.570 |
| 4족 다리 굵기 | `axis:"z"` | `axis` | z +10.4% FAIL, y +0.8% PASS(사각). 반지름 × 0.906 교정 뒤 z +0.0% PASS |

## 5단 — 감독 피드백 → 센서 처방 → 진단 시트 (Critique → Sensor Fix → Sheet)
1패스

| 감독 불만 | 센서와 임계 | 처방 |
|---|---|---|
| "허리·어깨 선이 컨셉과 다르다" | gate `failures[].code` `SLICE_WIDTH_ERR_PCT`(`max_val` > 8) | advisory `suggested_patches[]`에서 같은 부호가 인접 2구간 이상(두 뷰에 걸친 부위는 두 뷰 모두)이면 그 `span`의 프로파일 폭 × `recommended_scale`, 중심 이동 `recommended_offset_m` |
| "머리가 크다/작다" | advisory `suggested_patches[]`의 인접 구간이 부호가 반대이고 둘 다 \|`width_err_pct`\| > 8(머리 +10%: -63.8 / +21.0, +20%: +79.8 / -29.1) | 그 배율은 버리고 끝 파트 크기·중심부터 고쳐 H를 맞춘 뒤 다시 잰다 |
| "다리가 굵다"(4족) | 측면 `axis:"z"` gate `SLICE_WIDTH_ERR_PCT` > 8 | 다리 반지름 × advisory `recommended_scale`(+10%에서 0.906, 교정 뒤 +0.0% PASS) |
| "덩어리감이 다르다" | advisory `silhouette_iou` < 0.90 | 모든 \|slice\| ≤ 8이면 포즈·레퍼런스 해상도·여백 ≥ 5%부터 확인한다. slice도 FAIL이면 \|`width_err_pct`\|가 가장 큰 구간부터 × `recommended_scale` |

대표 체인: 레퍼런스 마스크 → 센서 바닥 측정(자기 대조 PASS가 먼저다).
```json
{"op":"shot","model":"hero_static.glb","output":"of_hf.png","frame":0,"width":640,"height":640,"passes":["mask"],"camera":{"projection":"ortho","yaw_deg":0,"pitch_deg":0,"ortho_scale":2.0,"distance":4,"target":[0,0.86,0]}}
```
```json patch=shot
{"output":"of_hs.png","camera":{"projection":"ortho","yaw_deg":90,"pitch_deg":0,"ortho_scale":2.0,"distance":4,"target":[0,0.86,0]}}
```
```json
{"op":"shape-diff","model":"hero_static.glb","output_mode":"gate","reference":[{"view":"front","image":"of_hf.png"},{"view":"side","image":"of_hs.png"}]}
```
처방 수치는 같은 요청의 advisory 응답에서 읽는다:
```json patch=shape-diff
{"output_mode":"advisory"}
```
4족 변형: 앞다리 반지름 +10%와 측면 대조.
```json
{"op":"make-model","script":"_body = box(0.3, 0.3, 0.9) | align_ymin(0.5)\n_fl = cyl(0.055, 0.5, segs=12) | align_ymin(0.0) | move(0.11, 0, -0.35)\n_fr = cyl(0.055, 0.5, segs=12) | align_ymin(0.0) | move(-0.11, 0, -0.35)\n_hl = cyl(0.05, 0.5, segs=12) | align_ymin(0.0) | move(0.11, 0, 0.35)\n_hr = cyl(0.05, 0.5, segs=12) | align_ymin(0.0) | move(-0.11, 0, 0.35)\n_neck = cyl(0.07, 0.25, segs=12, axis=\"z\") | move(0, 0.78, -0.55)\n_head = box(0.18, 0.18, 0.26) | move(0, 0.85, -0.72)\n_tail = cyl(0.03, 0.3, segs=8, axis=\"z\") | move(0, 0.7, 0.6)\nq = _body | add(_fl) | add(_fr) | add(_hl) | add(_hr) | add(_neck) | add(_head) | add(_tail) | mat(\"fur\", color=(0.5,0.4,0.3), roughness=0.8)\n","output":"of_qleg.glb","compact":true}
```
```json patch=shot
{"model":"beast_static.glb","output":"of_bs.png","camera":{"projection":"ortho","yaw_deg":90,"pitch_deg":0,"ortho_scale":2.0,"distance":4,"target":[0,0.47,-0.05]}}
```
```json expect=fail
{"op":"shape-diff","model":"of_qleg.glb","axis":"z","output_mode":"gate","reference":[{"view":"side","image":"of_bs.png"}]}
```
사각 시연(같은 변형이 `axis:"y"`에서는 통과한다):
```json patch=shape-diff
{"axis":"y"}
```
2패스(4색 차분 오버레이). 예외로 FAIL 사례에서 연다: 통과한 대조의 오버레이는 둘레 1 px 띠뿐이라 판독할 것이 없다.
```json patch=shape-diff expect=fail
{"output_mode":"advisory","output_overlay":"of_qleg_ov.png"}
```
판독: 빨강 = 모델 초과, 파랑 = 모델 부족, 초록 = 일치 윤곽(`src/shape_diff.rs:607-623`). 띠가 한 부위 가장자리에 몰려 있으면 그 부위의 폭·위치 오차이고 `suggested_patches[].span`과 같은 높이여야 한다(다르면 정렬 오차라 끝 파트부터 본다). 둘레 전체에 1 px 띠만 있으면 바닥 오차라 고치지 않는다. 노랑(내부 모서리 불일치)은 내부 면 경계마다 생겨 마스크 레퍼런스에서는 의미가 없으므로 판독하지 않는다.

> 검증: 2026-12-09 `shot` 마스크 640 px → `shape-diff` gate. 인체 자기 대조 PASS(IoU 0.988, 최대 slice +2.5%). 4족 앞다리 +10% `axis:"z"` FAIL(IoU 0.966, slice +10.4%, `recommended_scale` 0.91), 같은 변형 `axis:"y"` PASS(+0.8%, 사각).
