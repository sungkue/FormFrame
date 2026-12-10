# FormFrame 엔진 계약

필드별 범위·기본값·뜻은 스키마(`formframe tool describe --op <op> [--fields a.b] --json`)가 유일한 출처다. 이 문서는 여러 필드·op에 걸친 계약만 적는다.

## 1. 좌표·단위·색

| 항목 | 계약 |
|---|---|
| 월드 축 | Y-up, 오른손 좌표계. 카메라 기저: +x 오른쪽, +y 위, +z 뒤(카메라는 −Z를 본다). `track_space: "unity"`는 내보낼 때 Z를 뒤집는다 |
| 길이 | 월드 위치는 미터(glTF 단위 1 = 1 m). `score`·`clip-edit`의 `config.meters_per_unit`(기본 1)가 모델 단위를 미터로 바꾼다 |
| `unit_scale_to_cm` | `score`만 읽는다. 기본 `100 × meters_per_unit`. 모델 단위 거리를 보고용 cm로 바꾼다(관통 깊이 등 `_cm` 출력) |
| 각도 | `*_deg` 필드는 도. `fov_deg`는 세로 화각(기본 38) |
| 색 `sRGB 0..255` | 화면 표시값, 빛·블렌딩에 쓸 때 선형으로 디코드: `background`, `fog.color`, `god_rays.color` |
| 색 `linear 0..1` | 반사율·틴트: `floor_color`, `cel_ramp.shadow_tint` |
| 색 `linear HDR` | 1.0 = 흰색, 위는 HDR. 상한 없음: `vfx_particles[].color`·`color_keys`·`edge_color`, `vfx_trails[].color`·`tip_color`, `ribbon_trails[].color`·`tip_color`, `ghost_trail[].tint`·`end_tint` (VFX 밝기는 `intensity`가 곱한다). ≤ 5: `rim_light.color`. 조명 `color`(× `intensity`) |
| 색 입력 형식 | 배열 외에 `"#rrggbb"`·`{"srgb":[r,g,b]}`(0..255)·`{"linear":[r,g,b]}`. sRGB 필드는 `linear`를 sRGB 인코드 ×255, linear 필드는 `#`·`srgb`를 /255 뒤 sRGB 디코드. 범위는 변환 뒤 필드 범위로 검사. `background`는 배열·문자열(`transparent`/`vacuum`)·그라디언트 객체만, `background.top`·`bottom`·`fog.color`는 세 형식을 받는다 |
| 캐릭터 프레임 | `rig_roles`(액터·`clip-edit`·`inspect`·`sample`) 역할 지정이 먼저, 없으면 이름·계층·메시 투표. pelvis = 두 다리 상단 본의 LCA, chest = 두 팔 girdle의 LCA. 정면 출처 `front_src` = `override`/`names`/`hierarchy`/`geometry`/`default`(+Z). shot 필드의 본 이름은 노드 이름이 먼저, 없으면 역할 이름(`head`, `hand.R`, `eye.L`..) |
| 텍스처 | glTF base color·emissive는 sRGB 디코드, metallic-roughness·normal·occlusion은 선형으로 읽는다. `custom_shader` 텍스처와 `u_base_tex`는 디코드하지 않는다 |
| 이름 참조 | `"#N"` = N번 노드(본) 또는 N번 클립. `"@rest"` = 바인드 포즈(클립 없음). 같은 이름의 본이 둘 이상이면 이름 참조는 오류 |

## 2. 회전·변환

| 항목 | 계약 |
|---|---|
| `rot_deg` | `[x, y, z]` 도, R = Rz·Ry·Rx (부모 고정축 기준 X, Y, Z 순서로 회전 = 내재 Z, Y′, X″) |
| 쿼터니언 | 요청과 glTF 모두 `[x, y, z, w]` |
| 액터 배치 | `offset`·`rot_deg`·`scale` → 월드 = T·R·S |
| `motion_6dof` / `flight_6dof` | 월드 = T(`offset`)·Solve(t)·S. 풀이 이동량에는 `scale`을 곱하지 않는다. 액터 `rot_deg`는 풀이의 초기 자세가 되고, 액터와 블록 양쪽에 주면 오류. 한 액터에 `motion_6dof`와 `flight_6dof`를 함께 주면 오류 |

## 3. 시간

시계: **output** = 출력 프레임 `f / fps`. **world** = `time_scale_keys`만 적용(히트스톱에 멈추지 않음, 램프가 없으면 output과 같음). **actor** = 램프와 `hitstops` 모두 적용(히트스톱 동안 멈춤). 프레임 단위는 shot `fps`(기본 30).

| 필드 | 단위 | 시계 | 첫 키 전 / 마지막 키 뒤 |
|---|---|---|---|
| `time_scale_keys[].t` | output 초 | 시계를 정의 | 첫 키의 `scale` 유지 / 마지막 `scale` 유지. 구간 곡선은 앞 키의 `curve` |
| `hitstops[].t`, `duration_s` | output 초 | actor 시계를 정의 | — |
| `camera_keys[].frame`, `shake.frame`·`duration_f` | 프레임 | world | 첫 키 상태 유지 / 마지막 키 유지. 구간 곡선은 앞 키의 `curve`, 빠진 필드는 앞 키 값을 이어 쓴다. `shake`는 `[frame, frame + duration_f)` 밖에서 0 |
| `shake[]`(배열) `t` | 초 | world | 킥 하나가 `t`에서 시작. 곡선이 읽지 않는 필드는 `adjusted` `ignored_by_curve` |
| `light_keys[].frame` | 프레임 | world | 프레임 0의 키 없는 기본값에서 첫 키까지 선형 / 마지막 키 유지. 구간 곡선은 앞 키의 `curve` |
| `material_keys[].frame` | 프레임 | actor | 첫 키에 있는 필드는 그 값 유지, 나중 키에서 처음 나온 필드는 기본값에서 블렌드 / 마지막 키 유지 |
| `vfx_particles[].t0`·`t1`, `vfx_trails`·`ribbon_trails`·`ghost_trail`의 `t0`·`t1` | 초 | world | 구간 밖에서는 방출·표시 없음(`t1` 기본 = `t0`, 입자는 그 뒤 `life_s` 동안 산다). 트레일·잔상의 포즈는 actor 시계로 샘플 |
| `impact_frames[].t0` | 초, `duration_frames`는 프레임 | world | 창 밖에서 효과 없음 |
| `trigger.on_hitstop` | 진입 프레임 `round(t·fps) + offset_frames` | output | — |
| `trigger.on_contact`, `bone_speed_above` | 위치·속도를 actor 시계로 샘플 | actor | — |
| `actors[].beats[].t0`·`t1`, `crossfade_s` | 초 | actor | 첫 비트 전: 액터 `clip`(기본 `@rest`) / 마지막 비트 뒤: 그 비트 끝 포즈 유지 |
| `beats[].clip_t0`·`clip_t1` | 클립 로컬 초 | — | [motion.md](motion.md) |
| `beats[].transition_frames` | shot fps 프레임 | actor | — |
| `proximity_triggers` `attack_s`·`hold_s`·`decay_s` | 초 | 엔벨로프 output, 위치 actor | 마지막 프레임 값 유지 |
| `vfx_fluid_2d` 벤트 `t0`·`t1` | 초 | actor | 구간 밖에서 꺼짐 |
| `start_frame`·`end_frame`·`frame` | 출력 프레임 | output | `end_frame` 기본 = `ceil(램프·히트스톱으로 늘어난 클립 길이 × fps)` |
| `events_out` `time_s`, `video_s` | 초 | output. `time_s`는 shot 0프레임 기준, `video_s` = `(frame − start_frame) / fps`(영상 첫 프레임 기준, 그 전이면 음수) | — |
| `custom_shader` `u_time` | 초 | world | — |
| `retime` | `[원본 프레임, 출력 프레임]` 쌍 | `clip-edit`·`retarget`·`game-timing` 필드(shot에는 없음) | — |
| `score` `hitstops[].t`·`duration_s` | 클립 초 | 클립(램프 없음) | 면제 프레임 `floor((t − 1.5/fps)·fps)` .. `ceil((t + d + 1.5/fps)·fps)` |

클립·비트·IK·`material_keys`·물리는 actor 시계, VFX·카메라·조명·`impact_frames`는 world 시계로 평가한다.

이름 시각(`x-time` 필드에 문자열): `<이름>[#n]` | `after` | `after:<이름>` | `<수>s|f`, 뒤에 `+`/`-<수>s|f` 오프셋을 더한다. 이름 = `[A-Za-z0-9_-]` 마디를 `:`로 이은 것. 단위 없는 수는 오류. 요청 경계에서 그 필드의 단위·시계로 바꾼다(정수 필드는 반올림, 값이 바뀌면 `adjusted` `rounded_to_frame`). 정의 순서: `start`·`end` → 요청·batch `marks` → 클립 이벤트 `<label>:<event>`, 비트 `<label>:beat<k>`(`:end`), `<label>:touchdown`·`liftoff` → proximity·trigger `<id>`(`:exit`) → staging·`script` 마크. 앞 단계 필드가 `script` 마크를 부르면 오류, 같은 이름 두 번·순환도 오류. `script[].at`·`on`의 이름은 경계에서 출력 초(0프레임 기준) 숫자로 바뀐다. batch 드라이런은 아직 없는 이름을 frame `null`로 둔다. `batch`·`edit`·`sound`는 경계에서 풀지 않고 `marks` 표를 읽는다. 응답 `result.marks`(드라이런 `plan.marks`) = `{fps, window, cols:["name","frame","video_s"], rows}`: frame = 출력 프레임, video_s = `window[0]`부터 초. 기본 행은 창 안의 클립 이벤트. 위치 바인드(`x-pos`) `space`: `world`/`actor`/`bone`(`camera`는 오류). proximity `pos`는 `at`(고정)만.

## 4. 렌더

| 항목 | GPU | CPU |
|---|---|---|
| 후처리 순서 | ssgi → ssr → local scatter → atmosphere → god_rays (이 다섯은 PBR일 때만) → AO·fog → outline → DOF → motion blur → radial blur → streaks → bloom(+halation) → tonemap 패스(exposure, bloom 합성, tonemap, lift/gamma/gain, cine grade, vignette, grain, sRGB 인코드) → final fx(distortion, chromatic aberration, sharpen, shock, flash) | ssgi → ssr → volumetric scatter → god_rays → AO·contact shadow·fog·aerial fog → atmosphere → outline → DOF → motion blur → radial blur → exposure → streaks → bloom(+halation) → 픽셀별 tonemap·lift/gamma/gain·cine grade·vignette·grain·표시 인코드 → distortion → chromatic aberration → sharpen → impact flash·shock |
| 노출 | 깊이가 있는 픽셀(지오메트리)에만, bloom 임계·tonemap 전에. `exposure` 키가 있으면 PBR 경로가 켜진다 | 같음 |
| 배경 픽셀 | — | 깊이 없는 픽셀은 배경이 `atmosphere`나 확장 패스면 tonemap, `background`·기본 배경이면 tonemap·노출 없이 원래 RGB. VFX 스프라이트는 불투명 깊이로 깊이 테스트만 하고 깊이를 쓰지 않으므로, 배경 위 VFX도 tonemap을 거치지 않는다 |
| 점·스폿 광 감쇠 | `t = d²/range²`, `att = (1 − t²)² / max(d², 1e-4)`, `d ≥ range`이면 0. 스폿 콘은 cos(outer)..cos(inner) 사이 smoothstep(`outer_deg` 기본 35, `inner_deg` 기본 min(outer, 20)) | 같음 |
| DOF | 입력 같음(`focus_distance` 미터, `aperture` 기본 2). 블러 반경(px) = `8·|d − focus|·aperture / max(d, 0.1)`, 최대 16(`edge_blur` 24), 분리형 33탭 | 반경 = `|d − focus| / d · aperture`(×8 없음), 최대 12, 9탭. 아나모픽·`edge_blur` 렌즈 경로는 양쪽 모두 ×8 |
| `custom_shader` | 지원 | 오류 |
| 동적 shell 액터 | 지원 | `renderer_fallback`에 이유 |
| `instances` | 전부 | 그룹당 최대 `cpu_max_instances`(기본 256)개: `step = max(1, n / cap)` 간격으로 앞에서 `cap`개. 줄인 그룹은 `adjusted`에 `instances.<i>`(`why`: `cpu_instance_cap`) |
| `zebra`·`curvature` 패스 | CPU로 보낸다 | 지원 |
| 고정 한도 | 로컬 광 32개(넘는 광은 셰이더에 전달 안 됨), 그림자 레이어 32개(스폿 1, 점광 6; 넘치는 광은 그림자 없음). 루프 상한: SSGI 12탭, SSR 48+4스텝, local scatter 12, god_rays 64, DOF ±16(아나모픽 32), motion blur 4..32 샘플·액터 32, radial blur 4..32, streaks ±8. 이미터 조명은 32 − 정적 로컬 광 칸까지: 넘치는 프레임이면 최대 세기가 약한 이미터부터 빼고 `adjusted` `vfx_particles.<i>.light`(`light_cap`) | — |

렌더러 선택: [gpu.md](gpu.md).

## 5. `custom_shader` (`material_overrides[].custom_shader`, GPU)

`formframe tool shader-prelude`가 프렐류드 전체(입력 varying, 내장 uniform, 패스·블렌드 규칙), 사용자 uniform 줄, 사용자 파일, `main()`을 실제 컴파일 순서대로 출력한다.

| 항목 | 계약 |
|---|---|
| 진입점 | `vec4 shade_custom()`. rgb = 최종 선형 색(엔진 조명 없음, float 타깃이라 잘리지 않음), a = 커버리지. `main()`이 a에 `u_mat_opacity`를 곱하고 0..1로 자른다. 파일은 `main()`을 정의하거나 `out_rt*`를 쓰지 않는다 |
| 패스 | `blend`가 `alpha`·`add`, glTF `alphaMode` BLEND, erosion map, `material_keys` opacity < 1이면 블렌드 패스, 아니면 불투명 패스 |
| 불투명 패스 | 가까운 프래그먼트가 남는다. `depth_write` 기본 true. 알파는 무시(컷아웃은 `discard`) |
| 블렌드 패스 | 불투명 뒤, 메시 단위 먼 것부터. straight alpha: `alpha`는 `rgb·a + dst·(1 − a)`, `add`는 `dst += rgb·a`. `out_rt0`만 쓴다(노멀·마스크·외곽선·발광 데이터 없음). `a ≤ 1e-4`는 버린다. `depth_write` 기본 false |
| 사용자 uniform | `custom_shader.uniforms`: 숫자 → `float`, 숫자 2..4개 → `vec2`..`vec4`. 파일이 같은 타입으로 선언하지 않은 키는 엔진이 `uniform` 줄을 넣는다. `material_keys`가 보간할 수 있다 |
| 텍스처 | RGBA8 저장값 그대로(sRGB 디코드 없음), REPEAT |
| 이후 단계 | 후처리 패스(fog, AO, SSR, SSGI 등)는 두 패스가 끝난 뒤 `main()`이 쓴 타깃 위에서 돈다 |
| 조명·그림자 함수 | `formframe tool shader-prelude` 참고 |

## 6. 응답

| 항목 | 계약 |
|---|---|
| 성공 | `{"result": ..., "metrics": ..., "adjusted"?: [...]}` |
| op 실패 | `{"error": "...", "metrics": ...}` |
| CLI 수준 실패(인자, 작업 파일, 연결) | `{"error": "..."}` (`--json`이면 stdout, 아니면 stderr), 종료 코드 1 |
| `adjusted` | 엔진이 요청과 다르게 실행한 필드(잘라냄, 대체, 무시, 폴백, 버린 데이터)마다 한 행 `{"field": "<점 경로, 배열은 숫자>", "got": <요청 값 또는 null>, "used": <실제 값>, "why": "<snake_case 코드>"}`. (field, why)당 한 번. 비어 있으면 키가 없다. `batch`는 스텝 기록에 그 스텝의 행을 남기고, 캐시 히트도 그 산출물을 만든 실행의 행을 보고한다 |
| 종료 코드 | 0 = 응답에 `error` 없음(판정이 fail이어도 0). 1 = `error`. `forma`가 0이 아닌 코드로 끝나면 응답에 `error`(`Forma exited with code N`)와 `result`가 함께 있고 프로세스는 그 코드로 끝난다 |
| 판정 키 | `passed`·`status`는 요청이 판정을 요구했거나(임계값·stage·style·profile) op가 임계표 비교 자체일 때만 나온다. `unmeasured`·`unrated`·`not_applicable`은 판정을 낮추지 않고 따로 나열한다. 내장 임계값은 요청 `thresholds`(측정값 이름 키)로 덮는다 |
| `thresholds` 병합 | `score`: 요청 표(파일 경로 또는 객체)의 키마다 내장 표의 그 측정값 항목을 통째로 바꾸고, 나머지 측정값은 내장값. 값이 `null`이면 그 측정값은 `unrated`. `mesh-qa`: 키별로 덮고 나머지는 기본값. batch action의 `thresholds`는 스텝에 `thresholds`가 없을 때만 쓴다(스텝 값이 통째로 이긴다) |
| `only_if_pass`·`only_if` | [pipeline.md](pipeline.md) |
| 출력 보호 | 기존 파일을 덮지 않는다: `output already exists: <path>; choose a new output path`(`shot`은 `--final` 또는 `--override output=<new_path>`를 안내). 쓰기는 같은 폴더의 임시 `.part` 파일에 쓴 뒤 하드 링크로 공개한다 |
| `--final` (`shot`) | 기존 출력·패스 파일·부속 파일을 `<path>.<pid>.bak`로 옮기고 렌더한다. 새 파일이 나오지 않으면 되돌린다 |
| batch version | 출력은 `<root_dir>/<name>/<version>`. 같은 입력의 재실행은 `cached`, 입력이 바뀌면 오류(새 version 필요) |
| 메모리 예산 | `--mem-mb` / `FORMFRAME_MEM_MB` (256..=65536). 기본: 스레드 ≤ 2면 280 MB, 아니면 스레드 × 128 MiB를 512 MiB..8 GiB로 자른 값. 명시값도 최소 280 MB. 모델 로드는 시작 전에 `읽은 바이트 + JSON 바이트 × 8`을 예산과 비교하고, 넘으면 두 값을 MB로 적은 오류를 낸다(디코드한 메시 배열은 세지 않음) |
| 출력 숫자 | 응답의 비정수는 6 유효숫자(단 0.001보다 거칠게는 하지 않음)로 반올림한 최단 표기(`0.5`, `1.7e-6`), 정수(id·프레임·개수·바이트)는 그대로, `-0`은 `0`. `adjusted` 안의 숫자와 도구가 쓰는 파일(`trajectory_out`, `events_out`, `output_json`, 패치 등)은 같은 f64로 되읽히는 최단 표기. `metrics.cache`는 모델·GPU 상주 캐시의 크기·개수·축출 수, 예산(`*_budget_bytes`)과 작업 기록(`job_history_*`)은 `job-list`의 `result.cache`. `metrics.warnings`는 비어 있으면 키가 없다 |
| 상대 경로 | 작업 파일의 폴더 기준(stdin·`shell`은 cwd). 파일 작업의 입력이 작업 폴더에 없고 cwd에 있으면 cwd에서 읽고 `adjusted` `resolved_from_cwd`, 둘 다 있으면 작업 폴더 파일(`ambiguous_relative_path`). 출력·`humanoid_rig`·`mesh_sequence.pattern`·요청이나 다른 batch 스텝이 쓰는 경로는 옮기지 않는다. `@step`·`builtin:`은 경로가 아니다 |
| `frames_report` | rgb 패스가 있는 shot에 기본(`false`면 없음, batch 스텝은 `rows: 3`). 행: 균등 7프레임(`src` e), 컷 c·임팩트 i·트리거 t·world_fx 진입 p가 가장 가까운 안쪽 행을 대신, 요청 프레임 k, 주체의 화면 크기 최소 s·움직임 최대 m. 상자 = 프레임 0..1, 왼쪽 위 원점. 기본 열 frame `[mean, black, white, hf]`, `actors.<label>` `[x0,y0,x1,y1,cov,vis,face,head_in,h_frac,fg_cover]`(`actors.screen` = 화면 규약), `emitters` `[f,id,alive,on,frags,dpx]`; `full: true`는 p5·p95·s_mean·s_sharp, on·dist·mv, `cam`, 이미터 상자·lum을 더한다. 재지 않은 화소 열은 `null`, 어느 행도 재지 못한 화소 열(cov·vis, GPU 렌더)과 모든 행이 `null`인 측정 열(배우 하나면 fg_cover, 머리 역할이 없으면 head_in)은 빠진다. 배우 행은 그린 자세(물리·메시 시퀀스)의 표본점이 하나라도 프레임 안에 있을 때만 있고, 없으면(옆·뒤·멀리) `null`. `world`는 같은 행마다 월드 값(화면 밖 배우도 늘 있음, 규약은 `world.axes` 한 줄): `cam` `[eye_m, yaw_deg, pitch_deg]`(보는 방향), `actors.<label>` `[pos_m, yaw_deg]`(골반, 없으면 원점 / 루트 정면, 그린 자세). x0..y1은 눈 앞 표본점 상자 중 프레임 안 부분(0·1 = 그 가장자리 너머로 이어짐). 측정 열(0..1, 2유효숫자, 해당 없으면 `null`, 같은 자세에서 잼): `head_in` 머리(머리 본과 그 아래 노드에 붙은 정점: 머리카락·모자·뿔) 화면 상자 중 프레임 안 비율 × 눈 앞 머리 표본 비율(머리가 화면 밖이면 0), `h_frac` 프레임 안 부분 상자 높이 ÷ 프레임 높이(프레임보다 크면 1), `fg_cover` 이 배우보다 눈에 가까운 다른 나열 배우들의 투영 삼각형이 덮는 프레임 비율(64×36 격자, 눈 평면을 가로지르는 삼각형 제외). `result.coverage` 행은 컷마다 같은 세 값을 컷이 보여 주는 배우의 가장 나쁜 프레임(컷당 고르게 고른 최대 약 24프레임 중 head_in 최소, 다음 fg_cover 최대, 다음 h_frac 최소)에서 재고 그 출력 프레임 `f`(시트 라벨 번호)와 그때 눈 위치 `eye_m`(m)을 함께 준다. 그 배우가 프레임 밖이면 head_in 0, h_frac·fg_cover `null`. 영상·png_seq ≥ 8프레임은 시트 `<stem>.sheet.png`(png_seq는 폴더 옆 `<dir>.sheet.png`, 기본 1280 px·3열), 이미 있으면 `sheet_skip: "exists"` |
| `metrics.stages_ms` | `{단계: ms}`, 1 ms 이상인 단계만(`model_load` 캐시 미스, `bind`, `ffmpeg_probe` 첫 해석). 없으면 키 없음 |
| 작업량 추정 | 제출 시 무거운 기능별 `cost`(크기, 작업량, 단위, 절반으로 줄일 필드)를 계산해 `result.cost`, 드라이런(`status: "planned"`)의 `cost`에 싣는다 |

## 7. 바닥

| op | 바닥 높이 |
|---|---|
| `score` 관통·접지 | `config.floor_y`(클립 qa 메타데이터와 병합), 없으면 0프레임에서 스킨 메시 정점·접지 관절의 가장 낮은 점(감지한 위 축 기준) |
| `score` 운동학 | `config.floor_y`, 없으면 0프레임과 레스트 포즈의 가장 낮은 발 관절. `calibrated_floor`로 보고 |
| `retarget` | `config.floor_y`, 없으면 보정 포즈 메시의 최저 y. 결과 `floor_y`·`floor_rule`(`config.floor_y` / `calibration_pose_mesh_min_y`)로 보고하고 클립 qa에 저장 |
| `motion_diff` | 요청 `floor_y`, 없으면 클립 qa 메타데이터의 `floor_y`, 없으면 0. `up_axis`(기본 1 = y) 방향으로 잰다. `floor_height_m`·`floor_source`(`request` / `clip_qa` / `assumed`)로 보고 |
| `shot` 바닥면 | `floor_y`가 있으면 그 값. 없으면 CPU는 프레임마다 환경이 아닌 지오메트리의 최저 y, GPU는 샷 전체 경계의 최저 y |
| `vfx_particles` | 이미터 `floor_y` → 최상위 `floor_y` → 0. `sub_emitters` 자식은 0 |
| `vfx_fluid_2d` | 레이어 `floor_y` → 최상위 `floor_y` → 0 |

## 8. VFX 솔버

| 항목 | 계약 |
|---|---|
| 적분 | 120 Hz 고정 스텝: `a = g + turbulence(p, t)`. `wind`가 없으면 `v = (v + a·dt)·exp(−drag·dt)`, 있으면 `v = wind + (v − wind + a·dt)·exp(−drag·dt)`. `p += v·dt`. `gravity`가 숫자면 `g = Y·gravity`(m/s², 음수가 아래), `[x, y, z]`면 `g`는 그 벡터 |
| 기본값 | `gravity`: `sparks` −5, `mesh` −9.8, `smoke` 0.25, `ink_puff` 0.05, 그 밖 0. `drag`: `smoke` 1.4, `ink_puff` 2.2, 그 밖 0.6. `dir`: `bolt`·`rain` −Y, 그 밖 +Y |
| 나이 감쇠 | `u = 나이 / life_s`. 크기 = `size[0] + (size[1] − size[0])·u`, 색 = `color[0]`→`color[1]` 선형, 알파 = `opacity·(1 − u)`. `size_keys`·`color_keys`·`alpha_keys`(`[[u, 값], ...]`)가 있으면 그 항목은 키 사이를 u로 선형 보간하고 첫 키 전·마지막 키 뒤는 끝 키 값을 유지한다(알파 = `opacity`·키 값) |
| `alpha_erosion` | `smoke`(기본 0.72)·`ink_puff`(기본 0.85)만 읽는다 |
| `floor_mode` | `none`·`bounce`·`splat`·`slide`·`kill`, 움직이는 kind 모두. 바닥 = 이미터 `floor_y` → shot `floor_y` → 0. `bounce`는 `v.y = −v.y·bounce`, 수평·회전 속도에 고정 비율(mesh 0.72·0.7). `splat`은 바닥에 붙여 멈춘다. `slide`는 바닥에 붙여 `v.y = 0`, 수평 속도 × exp(−`friction`·dt)(기본 4/s). `kill`은 입자를 없앤다. `sub_emitters` 자식은 바닥 없음 |
| `sub_emitters` `on: "collision"` | 부모가 `floor_y` 또는 `collide_aabb`에 처음 닿을 때 한 번. 부모의 위치·속도는 바꾸지 않는다 |
| `sub_emitters` `on: "expire"` | 부모 수명 끝이 마지막 시뮬 프레임 이하일 때만 |
| `sub_emitters` 자식 | 한 단계. 자식 이미터에 `pos`·`attach`·`trigger`·`t0`·`t1`·`collide_aabb`·`sub_emitters`·`texture`·`model`·`erosion_map`·`back_texture`·`custom_shader`·`kind: "mesh"`는 오류. `probability`는 이벤트·서브이미터마다 한 번 굴린다. 속도 = `dir`(`follow_normal`이면 접촉 노멀) 방향 무작위 × `speed` + 부모 속도 × `inherit_velocity`. 시드는 부모 시드와 (서브이미터, 이벤트 종류)로 정해져 같은 입력은 같은 자식을 낸다 |
| `vfx_trails` | `max(fps × samples, 120)` Hz(`samples` 기본 4)로 샘플, `trail_s`(기본 0.16) 동안 남는다. 색 linear HDR |
| `ribbon_trails` | `sample_fps`(기본 shot fps)로 샘플하고 샘플 사이를 `subdivisions`(기본 4)개 균일 Catmull-Rom으로 채운다. `lifetime_frames / fps`(기본 8프레임) 동안 남는다. 색 linear HDR |
