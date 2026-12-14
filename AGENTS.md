# FormFrame · 첫 작업

이 표에서 목표에 맞는 행만 조합한다. 이미 읽었다면 README·전체 스키마·기능 목록을 다시 읽지 않는다. 오른쪽은 시작용 템플릿이다.

| 목표 | 작업 선택과 검수 | 템플릿 |
|---|---|---|
| 형상 | make-model 생성 → mesh-polish 마감 → retopo 경량화 → bake-maps 표면 전사 → assemble 조립. mesh-qa 결함, shape-diff 원본 대비 | master_modeling, retopo_bake |
| 뼈대 | inspect 크기·뼈·클립 → rig 바인딩 또는 기존 스킨 검사 | auto_rig_and_inspect |
| 영상 복원 | 다중 뷰 sync-check → triangulate, 단일 윤곽 calibrate-camera → silhouette-fit. reference 원본과 overlay 투영 비교 | multiview_mocap, silhouette_mocap |
| 동작 | mirror-fix 좌우, retarget 다른 골격, align 영상 정렬, game-timing 시간, root-motion 이동, clip-edit 포즈·물리, undo 복구. sample 관절과 contact-detect 접지 확인 | gait_shot |
| 화면 | start 구도, shot 재질·조명·카메라·연기·물리·VFX·UI, shell 털. sheet 포즈, motion-sheet 시간 변화, compare 클립 비교, trails 궤적 | cinematic_shot, physics_throw, space_flyby |
| 효과·자막 | shot 효과 전후 비교, shot.ui 글자·벡터·데이터 겹침 확인 | vfx_action_shot, vfx_slash, vfx_water_wave, vfx_explosion, vfx_beam, vfx_aura, vfx_slam, mograph, mograph_compare |
| 편집 | framing-qa 화면 이탈, beat-detect 박자, sound 음향 → edit 컷·믹싱 | beat_sync_cutscene, dialogue_scene, end_cutscene |
| 반복 | batch 단계 연결, score 평가, diff 변경 비교. 같은 데몬에서 job-list, job-status, job-wait, job-cancel | async_batch |

- 실행 파일은 formframe (없으면 `cargo build --release --offline` 후 target/release/formframe). 입력을 알면 바로 작성한다. 예시가 필요할 때만 `formframe tool template NAME --minimal --json` 하나를 골라 경로와 값을 바꾼다.
- 모르는 필드만 `formframe tool describe --op shot --fields camera.fov_deg,fps --json`. 이름도 모르면 `formframe tool search motion blur --limit 3 --json`. 빌드 차이·추가 기능만 `formframe tool index --json`으로 확인한다. 라이선스 필요 항목은 사용 가능하다고 가정하지 않는다.
- UTF-8 JSON, 상대 경로는 작업 파일 기준. 새 출력에 `formframe submit --dry-run --json job.json` 후 --dry-run을 빼고 실행한다. 원본 교체는 승인 범위에서만 한다.
- 모든 작업에서 `--dry-run --json`으로 `result.recommendations`를 확인한다. 검토용은 `--prefer speed`, 최종본은 `--prefer quality`로 출력 경로를 분리한다. `--override`가 우선한다. 배치는 각 단계의 추천을 확인하고, 두 설정이 비어 있으면 `reason`을 읽는다.
- 병렬 작업은 일반 submit으로 같은 데몬에 보내고 출력 경로는 분리한다. 반복 렌더는 원본 경로를 유지하고, 단계별 재사용은 batch, UI 구간 편집은 --frame-cache를 검토한다. [캐시 사용법](docs/CLI.md#캐시-사용법)을 참고한다.
- 목표와 실패 조건을 먼저 정한다. 작은 샘플로 검증 → 한 요소 수정 → 같은 조건에서 비교 → 최종 범위 재검사. 영상은 핵심 동작 전·중·후와 컷 경계를 직접 본다. error·adjusted·실측·기준·누락을 구분하고 산출물 경로와 남은 문제만 보고한다. 미측정이나 종료 코드 0만으로 합격 처리하지 않는다.

고급 옵션은 [CLI](docs/CLI.md) 해당 항목만. local/ai가 있으면 제작 판단은 PLAYBOOK.md의 해당 절, 입출력 문제는 GUIDE.md에서 찾는다.
