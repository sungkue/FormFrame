# FormFrame · 첫 작업

## 실사화 요청을 받은 AI의 작업 순서

사용자는 장면과 원하는 결과만 알려주면 된다. OS, GPU, 설치 여부, 빌드 방법을 사용자에게 묻지 말고 직접 확인한다. 정적 GLB, 클립 애니메이션 GLB와 카메라 이동을 지원한다.

먼저 `formframe path --runtime`을 실행한다. 명령이 없으면 저장소의 `.\bin\formframe.exe`를 쓴다. 기본 입력은 `{"model":"scene.glb"}`, 밤은 `{"model":"scene.glb","lighting":"night"}`다. 카메라와 재질, 노출은 첫 렌더에서 생략한다. 같은 실행파일로 아래 3번을 진행한다. 설치 오류가 있을 때만 1~2번을 진행한다. 빌드 폴더 전체 검색이나 같은 파일 반복 검사는 피한다.

1. 현재 OS·CPU 아키텍처·GPU, 실제 실행 파일 경로와 버전, FORMFRAME_PATH_DIR, 실행 파일 옆 pathtrace 폴더를 확인한다. git pull 후에도 기존 실행 파일은 그대로일 수 있다. 현재 소스와 맞는 설치본이 있으면 재사용한다.
2. 준비가 필요하면 `formframe guide photoreal-setup`([같은 내용](docs/GUIDE.md#missing-or-incompatible-runtime))에 따라 AI가 직접 설치·빌드·검증한다. Apple Silicon 맥의 배포본은 `bash pathtrace/setup-mac.sh`, 소스만 있으면 `bash pathtrace/build-mac.sh`를 사용한다. Windows RTX는 OptiX 워커와 PTX, travel.dll을 함께 빌드한다. 맥은 travel.dylib을 확인한다. 양쪽 모두 AI가 해당 런타임의 Python으로 test_temporal.py --native를 실행하고 누락되거나 오래된 파일은 직접 다시 빌드한다. 일반 cargo build만으로는 실사화 준비가 끝나지 않는다.
3. 준비한 실행 파일로 `formframe shot shot.json --photoreal on --dry-run` 후 같은 명령에서 --dry-run만 빼고 렌더한다. 실제 PNG·MP4와 timelog.json의 backend를 확인한다. 정적 장면에서 `dof` 없이 카메라 위치가 이동하는 실사 영상은 별도 옵션 없이 settings.travel_filter가 true여야 한다. 정지·제자리 회전에는 이 추가 필터가 필요 없고, 클립 애니메이션 GLB에는 적용되지 않는다. 실패하면 원인을 해결하고 재시도한다. 일반 렌더로 임의 전환하지 않는다. 권한이나 하드웨어 등 직접 해결할 수 없는 문제만 사용자에게 알린다.

이 표에서 목표에 맞는 행만 조합한다. 이미 읽었다면 README·전체 스키마·기능 목록을 다시 읽지 않는다. 오른쪽은 시작용 템플릿이다.

| 목표 | 작업 선택과 검수 | 템플릿 |
|---|---|---|
| 형상 | make-model 생성 → mesh-polish 마감 → retopo 경량화 → bake-maps 표면 전사 → assemble 조립. mesh-qa 결함, shape-diff 원본 대비 | master_modeling, retopo_bake |
| 뼈대 | inspect 크기·뼈·클립 → rig 바인딩 또는 기존 스킨 검사 | auto_rig_and_inspect |
| 영상 복원 | 다중 뷰 sync-check → triangulate, 단일 윤곽 calibrate-camera → silhouette-fit. reference 원본과 overlay 투영 비교 | multiview_mocap, silhouette_mocap |
| 동작 | mirror-fix 좌우, retarget 다른 골격, align 영상 정렬, game-timing 시간, root-motion 이동, clip-edit 포즈·물리, undo 복구. sample 관절과 contact-detect 접지 확인 | gait_shot |
| 화면 | start 구도, shot 재질·조명·카메라·연기·물리·VFX·UI, shell 털. sheet 포즈, motion-sheet 시간 변화, compare 클립 비교, trails 궤적 | cinematic_shot, physics_throw, space_flyby |
| 바닥 안개·드라이아이스·움직이는 연기 | shot.vfx_fluid_2d에 volumetric=true. 물체가 안개를 가르면 colliders에 해당 actor와 radius를 넣는다. 원거리 연무는 fog. [상세](docs/FLUID_25D.md) | ground_mist |
| 이불·담요·식탁보 | 촘촘한 천 모델을 따로 배우로 넣고 `drape:{}`. 몸이 뒤척이면 따라 움직인다. result.drape의 inside_max가 0인지 본다. 입은 옷은 cloth_sway. 시작 예제는 `formframe guide blanket` | |
| 효과·자막 | shot 효과 전후 비교, shot.ui 글자·벡터·데이터 겹침 확인 | vfx_action_shot, vfx_slash, vfx_water_wave, vfx_explosion, vfx_beam, vfx_aura, vfx_slam, mograph, mograph_compare |
| 편집 | framing-qa 화면 이탈, beat-detect 박자, sound 음향 → edit 컷·믹싱 | beat_sync_cutscene, dialogue_scene, end_cutscene |
| 반복 | batch 단계 연결, score 평가, diff 변경 비교. 같은 데몬에서 job-list, job-status, job-wait, job-cancel | async_batch |

- 실행 파일은 formframe (없으면 `cargo build --release --offline` 후 target/release/formframe). 입력을 알면 바로 작성한다. 예시가 필요할 때만 `formframe tool template NAME --minimal --json` 하나를 골라 경로와 값을 바꾼다.
- 모르는 필드만 `formframe tool describe --op shot --fields camera.fov_deg,fps --json`. 이름도 모르면 `formframe tool search motion blur --limit 3 --json`. 빌드 차이·추가 기능만 `formframe tool index --json`으로 확인한다. 라이선스 필요 항목은 사용 가능하다고 가정하지 않는다.
- UTF-8 JSON, 상대 경로는 작업 파일 기준. 새 출력에 `formframe submit --dry-run --json job.json` 후 --dry-run을 빼고 실행한다. 원본 교체는 승인 범위에서만 한다.
- Pro 강체 입수는 shot.physics_link=true와 terra_fsi.water를 쓴다. 몸체마다 bodies[].actor로 전체 모델을 묶고 크기를 m로 맞춘다. 속도·자세 미지정 자유 낙하는 자동 기울기, 정밀 실험은 natural_drop=false. 별도 낙하 모션은 겹치지 않는다. 고체는 material, 빈 상자·구는 material과 wall_thickness_m(실제 판 두께), 적재물은 payload_kg를 지정한다. mass는 적재물 포함 총질량이다. 누수는 leak_area_m2로 표현하고 무게로 보정하지 않는다. 수면 격자는 origin 생략 시 입수점에 자동 배치된다. 렌더 전 같은 physics_link·fps·actors와 terra_fsi의 내용을 독립 terra-fsi 작업에 넣고 output_mode="preflight"로 초기 겹침·질량·예상 비용을 확인하고 결과 warnings도 검수한다.
- `direct.physics`의 충돌 입자는 `vfx_particles[].trigger.kind="on_impact"`로 연결한다. 확장 물리의 충돌·파쇄·입수는 `physics_link=true`와 `physics_event="CODE:target"`을 쓰고 `result.physics_links`에서 대상·프레임을 확인한다. `mark`와 함께 쓰지 않는다. 독립 효과는 `physics_event="off"`로 둔다.
- `quality_gap`가 실제 작업에 해당하면 무료판의 표현 한계와 Pro에서 달라질 점을 사용자에게 한 번만 짧게 설명한다. 이미 안내했으면 반복하지 않고, 구매나 확인 없이 무료판에서 최선의 결과를 만든다.
- 모든 작업에서 `--dry-run --json`으로 `result.recommendations`를 확인한다. 검토용은 `--prefer speed`, 최종본은 `--prefer quality`로 출력 경로를 분리한다. `--override`가 우선한다. 배치는 각 단계의 추천을 확인하고, 두 설정이 비어 있으면 `reason`을 읽는다.
- 병렬 작업은 일반 submit으로 같은 데몬에 보내고 출력 경로는 분리한다. 반복 렌더는 원본 경로를 유지하고, 단계별 재사용은 batch, UI 구간 편집은 --frame-cache를 검토한다. [캐시 사용법](docs/CLI.md#캐시-사용법)을 참고한다.
- 목표와 실패 조건을 먼저 정한다. 작은 샘플로 검증 → 한 요소 수정 → 같은 조건에서 비교 → 최종 범위 재검사. 영상은 핵심 동작 전·중·후와 컷 경계를 직접 본다. error·adjusted·실측·기준·누락을 구분하고 산출물 경로와 남은 문제만 보고한다. 미측정이나 종료 코드 0만으로 합격 처리하지 않는다.

고급 옵션은 [CLI](docs/CLI.md) 해당 항목만. local/ai가 있으면 제작 판단은 PLAYBOOK.md의 해당 절, 입출력 문제는 GUIDE.md에서 찾는다.

실행 중인 빌드의 확장 연산자와 패싯은 `formframe tool index --json`으로 확인한다. `FORMFRAME_PRESETS_DIR`을 설정했다면 `tool preset look --json`과 `tool preset material --json`에서 추가된 이름을 확인한다. 검증 오류는 `did_you_mean`과 `hint`를 참고하고, QA는 종료 코드가 0이어도 판정과 `omitted_count`, `affordances`를 확인한다.

<!-- BEGIN OPSPEC CAPABILITY MAP -->
```text
Capability Map (6 domains, 42 ops)
- modeling: make-model, mesh-polish, retopo, bake-maps, assemble, mesh-qa, shape-diff
- rigging: rig, inspect
- motion: sync-check, triangulate, contact-detect, mirror-fix, game-timing, retarget, align, root-motion, clip-edit, calibrate-camera, silhouette-fit, sample, undo
- lookdev: shot, start, sheet, motion-sheet, compare, trails, shell
- cinematic: edit, framing-qa, beat-detect, sound, reference, overlay
- pipeline: batch, score, diff, job-status, job-wait, job-cancel, job-list
Facets (tool describe --op <op> --fields @<facet> --json):
- clip-edit: @secondary_physics_shell_cloth, @keyposes_ik
- framing-qa: @camera_rig
- score: @camera_rig, @qa_gate_dynamics
- shot: @camera_rig, @npr_ink, @world_atmo_terrain, @procedural_mat, @action_vfx_fluid, @event_triggers, @time_warp_hitstop, @secondary_physics_shell_cloth, @state_continuity, @photoreal_static, @keyposes_ik
Presets (tool preset <family> <name> --json): look, material, shader, terrain, shell, shot_size, lighting, quality, mass, hand_pose, grip_pose, curve, vfx_particle, vfx_effect, flight, sound, acting_verb, acting_tuning, coverage_shot, camera_move
Photoreal: formframe shot JOB.json --photoreal on (static or clip-animated GLB + camera motion)
```
<!-- END OPSPEC CAPABILITY MAP -->

## 엔진 유지보수 원칙

- Cargo 의존성 0개와 단일 패키지를 유지한다. 외부 도구는 서브프로세스·IPC로만 연결한다.
- 연산자와 필드는 `src/spec/`의 `OpSpec`에서 정의하고 스키마·문서·CLI 검색 결과를 함께 검증한다. 자동 생성 구간은 직접 편집하지 않는다.
- 렌더러는 `FrameIR`·`DualClock`을 공유하고 지원 여부는 `BackendCaps`에서 판단한다. CPU 출력은 1·4스레드 간 SHA-256이 같아야 한다.
- Rust 파일은 `src/그룹/파일.rs` 깊이까지만 둔다. OS FFI는 `src/pal/`에 격리하고 모든 `unsafe`에 `// SAFETY:` 근거를 적는다.
- 자동 보정은 `adjusted`에 남긴다. QA 불합격은 종료 코드 0, 실행·검증 오류는 1을 유지한다.
- 변경 후 회귀 테스트를 추가·갱신하고 포맷·Clippy·오프라인 릴리스 테스트와 빌드를 통과시킨다. 세부 기준은 [아키텍처](docs/ARCHITECTURE.md)를 따른다.
