# 모캡 캡처·리타겟·클린업
> 영상·2D·3D 트랙을 리그 클립으로 옮기고 타격·접지를 지키며 노이즈를 지운다 | op: `shot`, `calibrate-camera`, `silhouette-fit`, `triangulate`, `retarget`, `diff`, `score`, `root-motion`, `sample`, `undo` | 선행 무렌더 게이트: `diff`(원본 대비 `markers[].rms_cm`·`peak_cm`·`bones[].mean_deg`) + `score` gate(발끝 포함, `max_issues` 32) | 경계: `docs/ai/motion.md` 레시피 3·9·10의 배치 구조는 반복하지 않고 가리키기만 한다.

H = `inspect` 높이(키트 `hero.glb` 1.70 m), fps = 클립 fps(키트 30). 충실도 = `diff`(advisory)의 `markers[hand.R].rms_cm`·`peak_cm`(원본 대비 cm). 바닥 = 같은 트랙을 `rotation_sigma` 0으로 리타겟한 결과의 값이고 필드별로 쓴다(rms 바닥 = σ0 `rms_cm`, peak 바닥 = σ0 `peak_cm`). 타격 창 = 원본 `sample` 손 속도가 최고속의 20% 이상인 연속 프레임. 합성 입력은 키트 클립을 `shot` 3면 영상과 `sample` 트랙으로 만든 것이라 정답 대비 오차를 잰다.

## 1단 — 의도 스위치 (3D Creative Coordinates)
| 좌표 | 이 카드에서 바뀌는 수치 |
|---|---|
| `[매체·연출 톤]` 3면 영상(스켈레톤 없음) | `calibrate-camera` → `silhouette-fit` `from_video`. 영상은 가로 3등분 side·q45·front 정사영이어야 한다(`src/silhouette/calibrate.rs:15-31`). Visual Hull이 기본으로 켜지고 `hull_res` 기본 48을 쓴다. (키트 실측: 보정 IoU 77.3 → 93.3, 맞춤 IoU 74.4. `hull_res` 96은 시간 1.5배에 73.1, 끄면 73.5) |
| `[매체·연출 톤]` 2D 키포인트 2~8면 | `triangulate`(LOO `error_px` 4, `src/multiview.rs:390`) → `retarget`. 블록은 `motion.md` 레시피 3. (키트 실측: 2 px 잡음에서 재투영 rms 1.7~2.1 px) |
| `[매체·연출 톤]` 3D 트랙 | `retarget`. 키 이름이 `hip.L`·`shoulder.L` 계열이면 humanoid라 루트 이동을 옮기고, 뼈 이름이면 `matching_joint_names`라 루트를 0.846 m(0.50 * H) 휴식 높이에 고정한다(`src/rig.rs:705-736`). (키트 실측: Slash 런지 골반 z +0.15 m = 0.088 * H가 뼈 이름 트랙에서 통째로 빠지고, 이 손실이 손 바닥 오차를 rms 5.3 → 9.5 cm, peak 10.7 → 15.9 cm로 올린다) |
| `[카메라 거리·스케일]` 패널 속 1 * H ≤ 80 px | 실루엣 정보가 줄어 상위 단계가 이득이다. `pyramid` [96,192]. (키트 실측, 패널 100 px·1 * H = 77 px: 기본 72.0 → 74.1, 시간 1.75배) |
| `[카메라 거리·스케일]` 패널 속 1 * H ≥ 155 px | `pyramid` 기본 [96]. (키트 실측, 1 * H = 155 px: 74.4 → 74.7, 309 px: 73.9 → 74.5) `motion.md` 레시피 9·10의 [96,256,512]는 이 카드에서 실행하지 않았다. |
| `[질량·에너지 등급]` 타격(손 10 m/s) | 타격 창 전체를 원본으로 보호한다: `hit_frame` = 창의 중앙, `hit_protect` = 창 반폭(올림), `rotation_sigma` = 0.083 s × fps(30 fps 2.5). 사용자 지정 σ·보호 폭은 프레임 단위라 fps가 바뀌면 다시 계산한다(`src/motion.rs:222-231`). (키트 실측: Slash 손속 F12→13 3.59, F15→16 10.36, F17→18 1.78 m/s라 창 F12~F18, `hit_frame` 15·`hit_protect` 3) |
| `[질량·에너지 등급]` 보행·대기 | `hit_frame` 없음, `rotation_sigma` 기본 = fps/30 × √(트랙 키 수 ÷ 출력 프레임 수)를 1~2.5로 자른 값(`src/motion.rs:222-226`, `mapping`이 없을 때. 있으면 0). 업샘플(키 < 출력 프레임)이면 1.0이고, 원본이 출력보다 촘촘할 때만 커진다(120 → 30 fps면 2.0). 루트 이동이 필요하면 humanoid 키. (키트 Walk 실측: 뼈 이름 트랙은 `FOOT_SLIDE` 33.7 cm, humanoid 키는 골반 z 0.720 m 이동) |
| `[런타임 환경 체크]` Free Core | 기준: 모든 op가 Core인가(애드인 예약어 0개). 그렇다, 승격점 0개. Unity는 `keep_static_bones` true(채널 14 → 21). |

## 2단 — 강약 배분표 (Precision Focus 20% vs Economy & Cheat 80%)
| 구분 | 지점 | 수치 기준과 수단 |
|---|---|---|
| 20% | 타격 창 | `diff` 손 `peak_cm` ≤ peak 바닥 + 3 cm(0.018 * H). 수단은 1단 타격 행 |
| 20% | 소품을 쥔 손의 방향 | `diff` `bones[hand.R].mean_deg`를 읽는다. 위치 트랙과 `mapping` 링크로는 바뀌지 않는다(3단 끝 뼈). 30° 경보는 측정값 0°(정상 Idle)와 108.7°(Slash 전 설정) 사이에서 고른 값이다 |
| 20% | 와인드업 몸통 비틀림 | `diff` `bones[chest].peak_deg`. `mapping` 파일 링크에 `lateral` 어깨 쌍을 주거나 humanoid 키를 쓰면 줄지만 완전 복원은 안 된다(4단) |
| 20% | 몸통 앞을 지나는 팔(자기 가림) | IoU는 이 오류를 보지 못한다. `views2d` `keypoint_weight` 0.15 + `pyramid` [96,192]는 손 위치만 고친다. 팔-몸통 관통은 그대로다(5단) |
| 20% | 접지 구간 | 발끝 포함 gate에 `FOOT_SLIDE` 없음. 접지 잠금은 위치만이다 |
| 20% | 시작 자세 | 트랙 calib 구간이 모델 Idle과 다른 자세이거나 움직이는 중이면 `calibration` `model_idle` |
| 80% | 통과 구간 노이즈 | `rotation_sigma` 기본. gate PASS면 재시도 턴을 쓰지 않는다 |
| 80% | 빈손 위팔 비틀림(roll) | 소품이 없는 팔에만 적용한다. `diff` 위팔 66°에도 위팔 방향 오차는 평균 5.3°(최대 29.0°)라 roll이다. 손 `rms_cm`이 rms 바닥 + 3 cm 안이면 재시도 턴을 쓰지 않는다 |
| 80% | 카메라 보정 잔차 | 보정 IoU ≥ 93이면 `max_yaw_deg`·`max_scale_pct`를 손대지 않는다 |

## 3단 — 자유도 분리 바닥선 (Locked vs Free DoF & Solver Reality)
| 부위 | Locked | Free | 키와 근거 |
|---|---|---|---|
| 루트 | humanoid 이름이면 이동 보존 | 뼈 이름이면 휴식 높이에 고정 | `src/rig.rs:705-736` |
| 타격 창 회전 | `hit_frame` ± `hit_protect` 원본 | 바깥은 가우스 σ | `src/timeline.rs:155-166`: 보호 구간은 원본, 바깥은 거리 가중 |
| 접지 발 | 발목 위치 | 발 회전·yaw | `retarget` 접지 목표(`src/motion.rs:1062-1101`), `silhouette-fit` `auto_foot_lock`도 위치만 |
| 끝 뼈(손·머리) | 없음 | 회전 전부 | 매칭된 부모-자식 쌍만 링크가 된다(`src/rig.rs:705-736`). 키트 `head` `mean_deg` 0 |
| 실루엣 루트·팔 | 없음 | `max_angle_deg` 150(direct) | `src/silhouette/fit.rs:374-378` |

- 이탈 임계와 동반 증거: 리타겟 손 최고속(`sample`)이 원본의 ±15%를 벗어나면 `diff` `peak_cm` 프레임을 확인한다. ±15%는 측정값 −8%(합격)와 −42%·+100%(실패) 사이에서 고른 값이다. 영상 맞춤에서 골반이 원본보다 높게 서면 `FLOOR_PEN`·`FOOT_SLIDE`가 함께 나온다(키트: 무릎 굽힘·골반 하강 소실).
- `calibration` `auto`는 모델의 Idle·rest 이름 클립 F0(없으면 `@rest`)을 기준으로 calib 프레임 평균의 링크 오프셋을 굽는다(`src/rig.rs:10-25`, `:656`, `:700`, `src/motion.rs:943`, `:647-650`). calib 프레임은 nose·ankle 키가 없으면 0~7f, 있으면 선 자세 높이 상위 프레임이다(`src/timeline.rs:89-110`). `model_idle`은 항등 보정에 첫 프레임만 쓴다.
- `silhouette-fit`의 `smooth_sigma`(direct 0.8)는 타격 보호 없이 전 프레임에 걸린다(`fit.rs:529-534`). 타격 보호는 `retarget`에만 있다.
- `from_video`는 패널이 2개 이상이면 Visual Hull로 초기 체적을 깎는다(`use_hull` 기본 true, `hull_res` 48, `fit.rs:303-305`). 그림자 억제는 배경 휘도의 0.38~0.96배이고 색도 차가 `shadow_chroma` 0.065 미만인 픽셀을 지운다(`mask.rs:91-103`). `silhouette-fit` `from_video`는 기본 true(`fit.rs:122-124`), `calibrate-camera`는 true를 명시할 때만 켠다(`mask.rs:71`).
- 센서 사각지대: `score`는 원본과 비교하지 않으므로 충실도는 `diff`로 읽는다. gate 응답은 1800바이트 상한(`src/gate.rs:3`)이라 `max_issues` 32여도 일부만 보이고 나머지는 `omitted_count`로 숨는다. 전체는 full 모드(`output_mode` 생략)의 `metrics`·`mesh_penetrations`로 읽는다(키트 Slash: gate 7건 + 생략 27, full 13.8 KB에 관통 6쌍). `impact_frames`는 ± `impact_margin_frames`(기본 2) 프레임의 dynamics 검사(`POPPING`·저크·넘어짐·부유·기울기·궤적)를 면제하고 `JITTER`는 면제하지 않는다(`src/dynamics/kinetics.rs:97-139`).

## 4단 — 유파 대립 축 & 연동 보상 공식 (Rival Axes & Coupled Formulas)
[축 A: 모캡 원형 보존 클린업 TD]는 원본 궤적을 정답으로 보고 정렬·보정만 한다. [축 B: 키포즈 강화·게임 엔진 최적화 애니메이터]는 σ로 노이즈를 지우고 타격·접지만 국소로 되살리며 엔진용 루트와 제약을 만든다.

| 결정 지점 | 축 A | 축 B |
|---|---|---|
| `rotation_sigma` | 0~기본 | 1단 타격 행 |
| 루트 | `root-motion` `keep` | `in_place` + `extract`의 `world_displacement`를 엔진에 넘김 |
| 양손 무기 | 원본에 없는 제약을 넣지 않음 | 양손 테이크에 `ik_targets` `target_bone` |

- [축 B] If 트랙 잡음 1 cm(0.0059 * H)에서 `rotation_sigma` 0 → 2.5 → 타격 밖 손 가속 RMS 63.4 → 7.5 m/s²(원본 11.3)로 줄지만 보호 없이는 타격 손이 뭉개진다(`peak_cm` 39.5) → Must 1단 타격 행의 창 보호 + peak 바닥 대비 판정. (키트 실측, 뼈 이름 잡음 트랙, peak 바닥 18.4 → 기준 21.4: `hit_frame` 15·`hit_protect` 2는 14.3 통과, 1은 22.9 불합격)
- [축 B] If 트랙이 루트를 보존(humanoid 키)하는데 보호가 창의 앞쪽만 덮음 → 손이 멈추는 프레임이 평활에 섞여 스윙이 정지 자세로 번진다 → Must 창 끝(속도 < 최고속 20%)까지 덮는 `hit_protect`. (키트 실측, humanoid 키, peak 바닥 10.7: 15·2는 46.7 @F18, 16·2는 15.4 @F13 불합격. 15·3은 11.6, 16·3은 12.5, 15·4는 10.7 통과)
- [축 A] If 트랙 키가 뼈 이름 → 루트 이동이 사라져 Walk가 제자리걸음(`FOOT_SLIDE` 33.7 cm), Slash가 제자리 베기 → Must humanoid 관절 이름(`hip.L/R`, `knee`, `ankle`, `shoulder`, `elbow`, `wrist`, `nose`) + `calibration` `model_idle`. (키트 실측: 골반 z 0.720 m 이동 복원. 발끝 키포인트가 없어 발 pitch가 풀리고 `shin` JITTER 477, 발끝 `FOOT_SLIDE` 4.1로 gate FAIL이 남는 엔진 한계)
- [축 A] If 트랙 calib 구간이 기준 자세와 다른데 `calibration` `auto` → 그 차이가 링크 오프셋으로 구워진다(손 평균 오차 0.204 m = 0.12 * H) → Must `model_idle` + 트랙 첫 프레임을 모델 Idle에 가까운 자세로. (키트 실측: 0.081 m. 잡음 트랙 `diff` rms 20.0 → 10.6 cm)
- [축 A] If 팔이 세 면 모두에서 몸통 앞 → 손 오차 0.588 m(`pyramid` [96,192], 키포인트 없음) → Must `views2d` `keypoint_weight` 0.15 + `pyramid` [96,192]. (키트 실측: 0.057 m, 손 최고속 9.27 m/s(원본 10.36). `pyramid` 기본이면 0.563 m에 20.69 m/s, 0.6이면 0.083 m에 6.06 m/s)

| 상황 | 규칙 | 키 | 키트 실측 |
|---|---|---|---|
| `hit_frame`만 주고 `hit_protect` 0 | 그 한 프레임만 원본이라 앞뒤가 튄다 | `hit_protect` | `peak_cm` 72.7 |
| 한손 테이크에 양손 고정 | 양손 IK는 양손으로 찍은 원본 테이크에만 건다 | `ik_targets` `target_offset`은 `target_bone` 로컬 좌표다(`src/constraints.rs:43-63`). 키트 검은 폼멜 쪽 0.09 m(0.053 * H), `motion.md` 레시피 3의 [0,0.22,0]은 반대쪽 0.22 m(0.13 * H) 예시 | 손 간격 0.090~0.141 m, gate FAIL `Sword/guard` 7.7, `Torso`↔`LeftForeArm` 5.2. 통과 조합 없음(엔진 한계) |
| 몸통 비틀림 | `mapping` 파일 링크(chest→neck, spine→chest)에 `lateral` [`upper_arm.L`, `upper_arm.R`] | `retarget` `mapping` | `chest` mean/peak 9.6/21.9° → 7.0/15.6°, humanoid 키 7.6/16.6°. 손 `rms_cm` 10.1 그대로 |
| 소품 손 방향 | 엔진 밖에서 손 회전을 키로 다시 잡는다(Core 한계) | `Sword` 노드 키는 `hand.R` 원점과 같은 위치(길이 0 링크)라 방향을 줄 수 없다. 칼끝 점 키는 시험하지 않았다 | `hand.R` `mean_deg` 108.7(칼날 수평 → 수직) |
| 영상 단독 맞춤 | `mesh_penetration` false gate에서 `FOOT_SLIDE`·`FLOOR_PEN`·`JITTER` 중 하나라도 FAIL이면 키포인트 앵커 없이 쓰지 않는다 | `views2d` | `FOOT_SLIDE` 11.4 cm(0.067 * H), `FLOOR_PEN` 6.5, `JITTER` 119.8, `COM_DRIFT` 20.3 |
| 원본에서 물려받은 결함 | `retarget`은 원본의 관통·타격 지터를 고치지 못한다. 키포즈로 고친다 | `impact_frames` | `MESH_PEN` 4.4(원본 5.0), `JITTER` 398(원본 416). `POPPING` 145는 `impact_frames`로 면제 |
| 회색 배경 + 회색 의상 | `from_video` 기본 그림자 억제가 몸을 지운다 | `silhouette-fit` `shadow_suppress` false | 맞춤 IoU 3.1 → 65.1(보정 83.9) |
| 2 px 잡음 2D | 기본 `contact-detect`가 접지를 못 찾는다 | `height`, `speed` | 0.1 m에서도 미검출 |

## 5단 — 감독 피드백 → 센서 처방 → 진단 시트 (Critique → Sensor Fix → Sheet)
1패스

| 감독 불만 | 센서와 임계 | 처방 |
|---|---|---|
| "타격이 물러졌다" | `diff` `markers[hand.R].peak_cm` > peak 바닥 + 3 cm이고 `peak_cm.frame`이 타격 창 ± 3f 안 | 1단 타격 행(창 전체 보호) |
| "팔이 엉뚱한 데 있다" | `diff` 손 `rms_cm` > rms 바닥 + 3 cm | `calibration` `model_idle` |
| "칼날 방향이 틀렸다" | `diff` `bones[hand.R].mean_deg` ≥ 30°(2단 손 방향 행) | 엔진 밖 손 회전 키(Core 한계) |
| "제자리에서 걷는다·벤다" | `retarget` `result.rig.kind` = `matching_joint_names` | humanoid 관절 이름 트랙 |
| "몸이 일부 사라졌다" | 같은 영상 `calibrate-camera` IoU − `silhouette-fit` `mean_iou_after_pct` ≥ 40%p(정상 19~21%p, 실패 81%p) | `silhouette-fit` `shadow_suppress` false |
| "팔이 몸통에 묻힌다" | gate `MESH_PEN` 팔-몸통. 원본 gate에도 있으면 물려받은 결함 | Core 처방 없음: 영상 맞춤은 키포인트를 넣어도 4.1~4.5 cm가 남는다(엔진 한계). 물려받았으면 키포즈 수정 |

대표 체인 A(3면 영상 → 실루엣, 개선 전 gate):
```json
{"op":"shot","output":"mv.mp4","width":600,"height":200,"fps":30,"start_frame":0,"end_frame":32,"camera":{"projection":"ortho","ortho_scale":2.2,"pos":[0,0.85,10],"target":[0,0.85,0]},"floor":false,"shadows":false,"background":[60,90,140],"appearance":"clay",
 "actors":[{"model":"hero.glb","clip":"Walk","offset":[-2.2,0,0],"rot_deg":[0,-90,0]},{"model":"hero.glb","clip":"Walk","offset":[0,0,0],"rot_deg":[0,-45,0]},{"model":"hero.glb","clip":"Walk","offset":[2.2,0,0],"rot_deg":[0,0,0]}]}
```
```json
{"op":"calibrate-camera","model":"hero.glb","video":"mv.mp4","clip":"Walk","frame":0,"output":"cams.json"}
```
```json
{"op":"silhouette-fit","model":"hero.glb","video":"mv.mp4","cameras":"cams.json","clip":"Cap","output":"fit.glb","from_video":true}
```
```json expect=fail
{"op":"score","model":"fit.glb","clip":"Cap","output_mode":"gate","max_issues":32,"config":{"feet":[{"bone":"foot.L"},{"bone":"toe.L"},{"bone":"foot.R"},{"bone":"toe.R"}]}}
```
관통에 가려진 접지·지터 실패 보기:
```json patch=score expect=fail
{"mesh_penetration":false}
```
2D 앵커(외부 키포인트 파일이 필요해 실행하지 않음):
```json patch=silhouette-fit norun
{"output":"fit_kp.glb","views2d":{"side":"side_2d.json","q45":"q45_2d.json","front":"front_2d.json"},"keypoint_weight":0.15,"pyramid":[96,192]}
```
그림자 억제 오판(회색 배경 + 회색 클레이):
```json patch=shot
{"output":"mv_grey.mp4","background":[150,150,150]}
```
```json patch=calibrate-camera
{"video":"mv_grey.mp4","output":"cams_grey.json"}
```
```json patch=silhouette-fit
{"video":"mv_grey.mp4","cameras":"cams_grey.json","output":"fit_grey.glb","shadow_suppress":false}
```
대표 체인 B(3D 트랙 → 타격 창 보호 리타겟 → 충실도 → gate). `sample`은 뼈 이름 트랙만 만들므로 이 체인은 런지(골반 0.088 * H 전진)를 잃은 제자리 베기다. 루트까지 옮기려면 같은 위치를 humanoid 키로 바꾼 트랙을 넣는다(1단 3D 트랙 행).
```json
{"op":"sample","model":"hero.glb","clip":"Slash","output_json":"trk.json","frames":[0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31,32,33,34,35,36,37,38,39,40,41,42],
 "bones":["pelvis","spine","chest","neck","head","upper_arm.L","forearm.L","hand.L","thigh.L","shin.L","foot.L","toe.L","upper_arm.R","forearm.R","hand.R","thigh.R","shin.R","foot.R","toe.R"]}
```
```json
{"op":"retarget","model":"hero.glb","tracks":"trk.json","clip":"Rt","output":"rt.glb","source_space":"gltf_y_up","calibration":"model_idle","rotation_sigma":2.5,"hit_frame":15,"hit_protect":3,"keep_static_bones":true}
```
```json
{"op":"diff","model":"hero.glb","clips":["Slash",{"model":"rt.glb","clip":"Rt"}],"markers":["hand.R"]}
```
```json patch=score expect=fail
{"model":"rt.glb","clip":"Rt","mesh_penetration":false,"impact_frames":[15],"impact_margin_frames":4}
```
바닥(σ 0)과 `hit_protect` 0 시연:
```json patch=retarget
{"output":"rt_s0.glb","rotation_sigma":0}
```
```json patch=diff
{"clips":["Slash",{"model":"rt_s0.glb","clip":"Rt"}]}
```
```json patch=retarget
{"output":"rt_p0.glb","hit_protect":0}
```
```json patch=diff
{"clips":["Slash",{"model":"rt_p0.glb","clip":"Rt"}]}
```
롤백 루프(양손 고정 → gate FAIL → `undo` 1단계 → 양손 고정 없이 재실행 → 물려받은 결함만 남은 gate):
```json patch=retarget
{"model":"hero_sword.glb","output":"rt_2h.glb","ik_targets":[{"bones":["upper_arm.L","forearm.L","hand.L"],"target_bone":"hand.R","target_offset":[0,-0.09,0]}]}
```
```json patch=score expect=fail
{"model":"rt_2h.glb","clip":"Rt"}
```
```json
{"op":"undo","model":"rt_2h.glb","steps":1,"output":"rt_2h_undo.glb"}
```
```json patch=retarget
{"model":"rt_2h_undo.glb","output":"rt_1h.glb"}
```
```json patch=score expect=fail
{"model":"rt_1h.glb","clip":"Rt","mesh_penetration":false}
```
통과 체인(Idle 트랙 → Unity용 리타겟 → gate):
```json patch=sample
{"clip":"Idle","output_json":"idle_trk.json","frames":[0,6,12,18,24,30,36,42,48,54,60]}
```
```json
{"op":"retarget","model":"hero.glb","tracks":"idle_trk.json","clip":"Mocap","output":"idle_rt.glb","source_space":"gltf_y_up","source_fps":5,"fps":30,"calibration":"model_idle","keep_static_bones":true}
```
```json patch=score
{"model":"idle_rt.glb","clip":"Mocap"}
```
루트 모션: gate는 `keep` 클립에 건다. `in_place`는 `score`로 검증할 수 없는 결정적 변환이라 설계상 FAIL이다.
```json
{"op":"root-motion","model":"hero.glb","source_clip":"Walk","bone":"pelvis","mode":"keep","clip":"WalkKeep","output":"walk_keep.glb","keep_static_bones":true}
```
```json patch=score
{"model":"walk_keep.glb","clip":"WalkKeep"}
```
```json patch=root-motion
{"mode":"in_place","clip":"WalkInPlace","output":"walk_inplace.glb"}
```
```json patch=score expect=fail
{"model":"walk_inplace.glb","clip":"WalkInPlace"}
```
2패스: `diff` 응답과 프레임별 `sample` 손 오차를 판독한다. 오차가 10f 이상 평탄하면 먼저 `sample` `pelvis` 위치를 원본과 비교한다. 골반 차이가 같은 크기면 루트 손실(humanoid 키), 아니면 보정(`model_idle`)이다. 1~2f 스파이크가 타격 창 ± 3f면 보호 폭, 통과 구간이면 σ다. 다리 `mean_deg` ≤ 10°에 빈손 위팔만 60° 이상이면 roll이다. `undo` `reverted_ops`가 `["retarget"]`이고 재실행 gate에 원본 gate와 같은 코드(`JITTER`·`POPPING`)만 남으면 롤백이 닫힌다. 소품 손은 타격 프레임을 3/4 뷰로 렌더해 칼날 방향을 원본과 대조한다.

> 검증: 2026-12-09. A: 보정 IoU 93.3, 맞춤 74.4, gate FAIL. 회색 배경 맞춤 65.1. B: 손 `rms_cm` 9.7, `peak_cm` 15.7(바닥 rms 9.5·peak 15.9), 보호 0 72.7, gate FAIL(`JITTER` 398). 양손 gate FAIL, undo `reverted_ops` [retarget], 재실행 gate FAIL(`JITTER` 398·`POPPING` 145, 원본과 같은 코드). Idle gate PASS. root-motion keep PASS, in_place FAIL.
