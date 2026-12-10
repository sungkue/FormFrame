# 카메라 연출과 트레일러 컷: 로봇 추적을 끊고 박자에 올린다 (20/80)
> 예고편·시네마틱 컷 | op: `shot`, `framing-qa`, `beat-detect`, `edit` | 선행 무렌더 게이트: `framing-qa` `status`와 `line_of_action_violations`, `beat-detect` `result.downbeats_s` | 경계: 룩·조명·대기는 [00-cinema-playbook.md](00-cinema-playbook.md), 모션 QA 루프는 [motion-qa-ai-loop-and-bugs.md](motion-qa-ai-loop-and-bugs.md), op 계약은 [../../cinematic.md](../../cinematic.md), 천체 컷의 배경 정렬 예는 [../addins/cosmos-astrophysics.md](../addins/cosmos-astrophysics.md)에 둔다. 여기서는 되풀이하지 않는다.

20%는 카메라가 피사체를 어디에 두는가(정렬·드리프트 진폭·컷 위치)에, 80%는 한 번 정하면 손대지 않는 값(렌즈 프리셋, 모션블러, 페이드 길이)에 쓴다. 아래 수치 중 "src 인용"이 붙은 것만 코드로 확인한 값이고, "권장"은 연출 판단이라 렌더로 따로 확인해야 한다.

## 1. 로봇 추적 금지와 샷 어휘

로봇 추적(Three.js 원본의 `slew()` 추종. FormFrame에는 이런 키가 없다)이란 카메라가 피사체 중심을 매 프레임 화면 한가운데에 붙들고 저역 통과로 따라가는 것이다. 배경이 피사체와 함께 흘러가 속도감이 사라지고, 시점이 사람 손이 아니라 센서처럼 보인다. FormFrame에서 같은 실수는 `follow_actor`를 기본값 그대로 쓰는 것이다. 감쇠 기본 0.15 s(`src/shot/views.rs:57`), 스프링 기본 `spring_hz` 3.5·`spring_zeta` 0.95(`src/shot/views.rs:91-92`)라서 피사체가 계속 프레임 중앙에 남는다. 처방은 세 가지다.

1. 추적은 샷 하나(추격 샷)에만 쓰고, 나머지는 `camera_keys`나 `orbit_arc`로 카메라 경로를 직접 정한다.
2. 컷은 동작 한가운데서 끊는다. 한 샷이 정지로 끝나고 다음 샷이 정지로 시작하게 만들지 않는다. 한 샷 안에서는 등속에 가깝게 두고(`curve:"linear"`), 시작·끝만 `ease_in_out`로 한다.
3. 추적 샷에서도 피사체를 중앙에 두지 않는다. `screen_offset` [ox, oy]로 -1..1 범위에서 비껴 놓는다(`src/shot/camera.rs:458-476`).

| 샷 (트레일러 순서) | FormFrame 키 | 수치 권장 |
|---|---|---|
| wide (설정) | `camera.shot_size:"wide"` 또는 `camera_keys[].shot_size` (`src/shot/camera.rs:171-231`) | 느린 `orbit_arc` yaw 15~25°, 드리프트 약 |
| chase (추격) | `follow_actor {actor, chase_frame:"heading", chase_offset, spring_hz, damping_s}` | `spring_hz` 3.5보다 낮추면 늘어짐, `screen_offset` y -0.15 |
| crane (상승/하강) | `camera_keys` 2개: `pos`의 y만 변화, `target` 고정, `curve:"ease_in_out"` | 4 s 구간 |
| fast orbit | `camera.orbit_arc {yaw_start_deg, yaw_end_deg, pitch_deg, distance, curve:"linear"}` (`src/shot/camera.rs:404-427`) | 90~180° / 4 s |
| spiral (클라이맥스) | `orbit_arc`에 `pitch_start_deg`→`pitch_end_deg`와 yaw 회전을 함께 준다 | 6 s, 정점이 마지막 비트에 오게 |
| dolly_zoom (피날레) | `camera.dolly_zoom {fov_start_deg, fov_end_deg, start_frame, end_frame, curve}` (`src/shot/camera.rs:429-450`) | fov 40→70, 4 s |
| finale | 위 + `lens.motion_blur` 유지, 드리프트 극소 | 3절 |

`camera_keys[]` 항목의 실제 키는 `frame`(필수), `pos`, `target`, `yaw_deg`, `pitch_deg`, `distance`, `fov_deg`, `orbit`, `screen_offset`, `shot_size`, `shoulder_side`, `projection`, `ortho_scale`, `curve`이다(`tool describe --op framing-qa`의 `camera_keys_list`로 확인). `curve`는 `linear`, `hold`, `ease_in`, `ease_out`, `ease_in_out`, `step` 또는 4수 베지어다.

한계 둘. (1) `orbit_arc`의 `distance`는 값이 하나라서 반경이 줄어드는 나선은 이 키만으로 못 만든다. 반경 변화가 필요하면 `camera_keys`에 `pos`를 직접 두거나 `dolly_zoom`을 겹친다. (2) 컷 자체는 `shot`의 `cuts[]`(`camera`, `camera_keys`, `start_frame`, `end_frame`, `handheld_drift`)로 한 렌더에 넣거나, 샷별로 따로 렌더한 뒤 `edit`로 잇는다. 후자가 5절의 박자 정렬에 맞다.

## 2. 피사체-랜드마크 정렬

피사체를 화면 중앙에 붙들지 말고, 배경 랜드마크(행성·고리·봉우리)가 항상 피사체 뒤에 오도록 카메라를 놓는다. 피사체가 어떻게 움직여도 배경이 같은 면으로 받쳐 주므로 윤곽 대비가 유지되고, 추적 없이도 구도가 안정된다.

```
eye    = subject + unit(subject - landmark) * d + up * h
target = subject            (또는 subject와 landmark의 가중 중점)
```

`d`는 카메라 거리, `h`는 고도 오프셋이다. 피사체와 랜드마크가 `up` 축 위에 겹치면 `unit()`이 0이 되므로 수평 성분이 0.05 이하면 이전 프레임 방향을 쓴다.

FormFrame 키로 옮기는 방법.

| 상황 | 표현 |
|---|---|
| 피사체가 샷 동안 거의 제자리 | `orbit_arc.yaw_start_deg = yaw_end_deg = atan2(sx - lx, sz - lz)` (도). 이 yaw 규약은 오프셋 `(sin yaw·cos p, sin p, cos yaw·cos p)`다(`src/shot/camera.rs:155-161`). `pitch_deg`=atan(h/d), `distance`=d |
| 피사체가 이동 | 위 공식을 프레임마다 계산해 `camera_keys[]`의 `frame`, `pos`, `target`에 넣는다. 키 간격 4~6프레임, `curve:"linear"` |

한계. 랜드마크를 자동으로 잠그는 키는 없다. `follow_actor`는 피사체만 따라가고 랜드마크 방위를 보지 않으며, 위 계산은 이 문서를 따르는 쪽(스크립트나 에이전트)이 미리 해서 키로 써 넣어야 한다. 이동 궤적이 `clip`이나 물리라서 미리 모르면 피사체 위치를 별도로 얻어야 하며, 그 경로(예: `camera_out`)는 이 카드에서 확인하지 않았다.

## 3. 카메라맨의 손: 핸드헬드 진폭과 초점

`handheld_drift`는 `camera.handheld_drift`나 최상위에 둔다. 키는 `amplitude`(m, 기본 0.015, 상한 2), `rot_deg`(기본 0.45, 상한 20), `frequency_hz`(기본 0.42, 상한 10), `seed`(기본 13)이고, 저주파 Perlin이다. 눈 위치는 전체 변위, 타깃은 0.35배만 움직인다(`src/shot/camera.rs:483-510`). 불리언 `true`도 받으며 기본값이 적용된다. 충격 흔들림 `shake {frame, duration_f, amplitude}`는 별개다(`src/shot/camera.rs:512-520`).

| 샷 | 강도 배율 | `amplitude` (m) | `rot_deg` | 근거 |
|---|---|---|---|---|
| launch / chase | 1.0 | 0.015 | 0.45 | src 기본값. 권장: 속도감을 만들어야 하는 샷 |
| wide 설정 | 0.5 | 0.008 | 0.23 | 권장 |
| crane / orbit | 0.5~1.0 | 0.008~0.015 | 0.23~0.45 | 권장 |
| finale / 진공 우주 | 0.10~0.15 | 0.0015~0.0023 | 0.045~0.068 | 권장. 손 떨림이 거의 없어야 거대한 정지감이 산다 |

단위는 월드 미터라 인체 크기(약 1.7 m) 씬 기준이다. 피사체가 훨씬 크거나 작으면 `amplitude`를 장면 반지름에 비례시킨다. `frequency_hz`를 올리면 떨림이 되고 0.42 근처가 호흡 같은 흔들림이다. 렌즈 호흡(초점 이동 때 시야각이 변함)은 FormFrame에 전용 키가 없다. 필요하면 `camera_keys[].fov_deg`를 초점 이동 구간에 1~2% 어긋나게 둔다.

랙 포커스. `dof`는 `aperture`, `focus_actor`, `focus_bone`, `focus_distance`만 가지며 샷 전체에 하나의 값이다(`src/shot/views.rs:100-103`). `camera_keys` 항목에도 `dof`가 없어서 시간에 따른 키프레임은 불가능하다. 따라서 랙 포커스는 `dof`가 다른 두 샷을 렌더해 `edit`로 이어 붙이는 방식(초점이 이동한 것처럼 보이는 컷)이나, 초점 대상이 다른 `focus_actor`/`focus_bone`으로 바꿔 컷을 거는 방식으로만 근사한다.

dolly_zoom은 `h_ref = d0·tan(fov0/2)`를 고정해 피사체 화면 높이를 지키고 배경만 팽창시킨다(`src/shot/camera.rs:429-450`). 시작 거리 `d0`는 `pos`와 `target` 사이 거리이므로 `pos`를 먼저 정한 뒤 fov 범위를 정한다. 스키마상 fov는 1~178, 소스는 1~179 미만이다. 피날레에서는 `curve:"ease_in_out"`, 드리프트는 위 표의 극소값을 쓴다.

## 4. 깊이 인식 모션블러와 컷 경계

모션블러는 카메라 이동분만 블러링하고 정지 카메라나 스틸은 변화가 없다. 키는 `lens.motion_blur {shutter, samples, max_px}`(`shutter` ≤ 8, `samples` 4~32, `max_px` 1~128). 프리셋 기본은 `cine_anamorphic`이 `max_px` 56, `cine_storm`이 `shutter` 1.25·`max_px` 64다(`src/film/look_presets.json:295-333`, `:334-385`).

주의. `look_preset`은 최상위 키가 비어 있을 때만 복사하고 깊은 병합을 하지 않는다(`src/film/presets.rs:29-35`). `lens`에 `motion_blur`만 넣으면 프리셋의 halation·distortion·grade가 모두 사라진다. `lens`를 건드리면 필요한 그룹 전체를 다시 적는다.

컷에서 이력 리셋. 모션블러가 이전 프레임을 참조하므로 컷을 가로질러 번지면 안 된다. `is_camera_cut`은 정사영 전환이거나, 뷰 후방 벡터 내적 < 0.85(약 31.8° 회전)이거나, 눈 이동이 max(2.5×씬 반지름, 8 m)를 넘으면 컷으로 본다(`src/shot.rs:3767-3775`). 한 `shot` 안에 `cuts[]`로 컷을 넣을 때 이 조건을 만족하지 못하는 얕은 컷은 블러가 번진다. 컷은 각도를 32° 넘게 바꾸든지 8 m 이상 점프시킨다.

`framing-qa`의 컷 판정은 별개 규칙이다. `camera_keys`의 `curve:"step"` 키가 그 프레임에 있거나 이전 키가 `step`이면, 또는 시선 방향 변화가 0.61 rad(약 35°)를 넘으면 컷이다(`src/shot/views.rs:539-552`). 컷 경계는 `cut_before`로 표시되어 QA 표본에 전달된다. 이 표시가 결과 필드에 어떻게 반영되는지는 실측하지 않았다.

`framing-qa` 결과의 필드는 `status`(ok/warn/fail), `coverage_pct`, `headroom_ratio`(각각 min/mean/max), `out_of_frame_spans`, `mesh_penetration_spans`, `line_of_action_violations`, `suggested_patches`, `frames_checked`, `elapsed_ms`다. 180° 규칙은 `line_of_action_violations`가 빈 배열이어야 하고, 입력 `line_of_action`은 [[x,z],[x,z]] 두 점이다. 여백은 입력 `framing_margin`(0~0.45)이다.

## 5. 트레일러 박자와 엔드 카드

오디오 시계를 먼저 잡는다. `beat-detect`의 `bpm`, `downbeats_s`, `energy_peaks_s`를 읽고 샷 경계를 그 위에 얹는다. 60 BPM에서 한 마디(beats_per_bar 4)는 4 s다.

| 구간 | 마디 | 샷 | 비고 |
|---|---|---|---|
| 도입 | 2 (8 s) | wide | 드리프트 약 |
| 전개 | 1 (4 s) 씩 | chase, crane, fast orbit | 컷은 마디 경계 또는 강박 직전 |
| 클라이맥스 | 1.5 (6 s) | spiral | 정점이 `energy_peaks_s` 최댓값에 오게 |
| 피날레 | 1 (4 s) | dolly_zoom | 드리프트 극소 |
| 엔드 카드 | 아래 | | |

볼륨 정리. `audio_tracks[]`의 키는 `audio`(필수), `trim`, `start_s`, `loop`, `volume`, `fade_in_s`, `fade_out_s`다(`src/edit.rs:143-166`). 덕킹이나 사이드체인 키는 없다. 한계 그대로 받아들이고, 음악이 큰 구간에 겹치는 효과음·앰비언스 트랙의 `volume`을 0.4배로 고정하고 `fade_in_s`/`fade_out_s`로 윤곽을 만든다. 구간별로 볼륨이 바뀌어야 하면 트랙을 나눠 `start_s`로 이어 붙인다.

전환. `transition.type`은 `fade`, `dissolve`, `fadeblack`, `wipeleft`, `wiperight`다(`src/edit.rs:105-110`). 박자 컷은 기본 하드 컷(전환 없음)이다. `dissolve`는 디더 무늬가 보이는 경우가 있어 `fade`를 먼저 쓰고, 어두운 구간 전환은 `fadeblack`을 쓴다. `dissolve`가 더 낫다는 근거는 이 카드에서 측정하지 않았다.

엔드 카드 공식. 마지막 타격에서 화면을 약 2.8 s 동안 검정으로 페이드하고, 약 1.8 s 동안 제목이 검정에서 떠오르며, 이어서 부제·크레딧 시퀀스를 보여 주고, 7 s 이상 유지하며 앰비언스는 계속 흐른다. 하드 컷으로 카드에 들어가면 너무 빠르다. FormFrame에는 엔드 카드 op가 없다. 카드는 제목 텍스트를 가진 별도의 `shot`(또는 `overlay`) 클립으로 만들고, 마지막 본편 클립에서 `transition:{type:"fadeblack",duration_s:2.8}`로 이어 붙인다. 앰비언스 트랙은 `audio_tracks`에서 `start_s`를 본편 길이에 맞춰 두고 `fade_out_s`는 카드 끝에 둔다.

## 6. 실행 체인 (placeholder 입력)

`hero.glb`, `music.wav`, `shot_a.mp4`, `shot_b.mp4`는 자리표시 파일이다. `format:"png_seq"`의 `output`은 폴더 이름이며 이미 있으면 실패한다(`src/shot/output_plan.rs:63`).

(a) dolly_zoom + 핸드헬드 샷. 피날레 값 `amplitude` 0.002, `rot_deg` 0.06을 쓴다.

```json
{"op":"shot","model":"hero.glb","look_preset":"cine_anamorphic","format":"png_seq","output":"out/w3_dz","start_frame":0,"end_frame":11,"fps":24,"width":640,"height":272,"renderer":"auto","camera":{"pos":[0,1.2,6],"target":[0,1.0,0],"fov_deg":40,"dolly_zoom":{"start_frame":0,"end_frame":11,"fov_start_deg":40,"fov_end_deg":70,"curve":"ease_in_out"},"handheld_drift":{"amplitude":0.002,"rot_deg":0.06,"frequency_hz":0.42,"seed":13}}}
```

(b) 같은 카메라를 `framing-qa`로 먼저 확인한다(무렌더).

```json
{"op":"framing-qa","model":"hero.glb","start_frame":0,"end_frame":11,"fps":24,"width":640,"height":272,"framing_margin":0.08,"line_of_action":[[-2,0],[2,0]],"output_mode":"advisory","output_json":"out/w3_dz_qa.json","camera":{"pos":[0,1.2,6],"target":[0,1.0,0],"fov_deg":40,"dolly_zoom":{"start_frame":0,"end_frame":11,"fov_start_deg":40,"fov_end_deg":70,"curve":"ease_in_out"},"handheld_drift":{"amplitude":0.002,"rot_deg":0.06,"frequency_hz":0.42,"seed":13}}}
```

(c) 박자 검출에서 컷 전환으로.

```json
{"op":"beat-detect","audio":"music.wav","fps":30,"beats_per_bar":4,"output_json":"out/w3_beats.json"}
```

```json
{"op":"edit","clips":[{"video":"shot_a.mp4","trim":[0,4]},{"video":"shot_b.mp4","trim":[0,4],"transition":{"type":"fade","duration_s":0.5}}],"audio_tracks":[{"audio":"music.wav","volume":1.0},{"audio":"music.wav","start_s":0,"volume":0.4,"fade_in_s":0.5,"fade_out_s":1.0}],"width":640,"height":272,"fps":30,"codec":"h264","output":"out/w3_trailer.mp4"}
```

(c)의 두 번째 `audio_tracks` 항목은 `volume` 0.4 사용 예를 보이려는 것이며, 실제 효과음·앰비언스는 다른 파일로 바꾼다.

> 검증: 2026-12-10, `26cdde5`, `submit --standalone`. (a) `handheld_drift`+`dolly_zoom` `png_seq` 12장: gpu(폴백 없음), `rgb_0000..0011.png`, fg 0.374(최소 0.348) ok, 인접 프레임 평균 luma 단차 최대 0.06/255. (b) `framing-qa`: status ok, `line_of_action_violations` [], `out_of_frame_spans` [], `coverage_pct` 평균 9.59, `headroom_ratio` 평균 0.207. (c) 60 BPM 클릭 16 s `beat-detect`: bpm 60. `edit` 5 s 클립 2개 + `fade` 0.5 s + `audio_tracks` 2개: 7.5 s, h264_mf. 클립이 `trim` 끝(4 s)보다 짧으면 `invalid trim for source duration` 오류. 진폭 등급, 엔드 카드 초 수는 미측정 권장치.
