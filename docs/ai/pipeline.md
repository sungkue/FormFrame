# FormFrame Domain Guide: `pipeline` (7 ops)

> **CLI 드릴다운**: `formframe tool domain pipeline --json` | `formframe tool describe --op <op> [--fields a,b.c] [--full] --json` | `formframe tool template async_qa_gated_batch --json`
> **선택적 Craft 카드(Opt-In)**: `score`·`diff` 게이트의 합격 기준과 센서 사각지대는 카드마다 다르다. 필요한 카드 1~2개만 [craft/INDEX.md](craft/INDEX.md)에서 고른다.

## 소속 명령 (7개)
- **`batch`**: DAG 병렬 다단계 파이프라인 (`@step_id` 참조, `only_if_pass: "@qa"`, `async: true`, `max_parallel: 1..=256`, SHA-256 캐시).
- **`score`**: 물리·기하·실루엣 통합 QA (`arc_metrics`, `dynamics`, 8부위 실루엣, `suggested_patches`, `hitstops`/`impact_frames` 면제).
  - `output_mode: "gate"` → ≤1800 B `{status, frames_checked, failures[{code, metric, target|pair, frames:"12-18,24", peak_frame, max_val, focus_pos, fix?}], omitted_count}` (`max_issues` 기본 8). `fix`는 비파괴 힌트: 관통 `{move, escape_vector_cm}`, 그립 `{snap_vector_cm}` 또는 `{palm_clearance_cm_delta}`.
  - 연출 예외: `allow_fall: true`(의도된 쓰러짐은 FAIL 아님), `allow_bone_stretch: ["LeftForeArm"|"*"]`(세그먼트 양끝 중 하나가 목록에 있으면 뼈 길이 검사 제외), `allow_penetration: true`(메시 관통은 목록에만 남고 FAIL·패치 없음). `config` 안에 넣어도 된다(`clip-edit` `verify_with_gate`·자동 score는 `config`로 전달, `batch`는 action 레벨 키도 전달).
  - 메시 관통(`mesh_penetration`): 열린 한 겹 셸(복면·망토)은 표면 뒤 깊이, 표면 교차 0건인 완전 매몰은 3축 레이 패리티 다수결로 닫힌 소품 내부를 판정해 가장 가까운 외벽까지 탈출 거리를 `depth_cm`로 보고. 쌍 예외 `exclude_pairs: [["Sword","Armor"] | {"pair":[a,b],"frames":[s,e]}]`, 단일 메시 부위 예외 `allow_self_penetration: [["LeftHand","Head"]]`. 결과·`suggested_patches`의 `escape_vector_cm`/`snap_vector_cm`/`palm_clearance_cm_delta`는 제안일 뿐 씬을 바꾸지 않는다.
  - `humanoid_rig`: `{"pelvis":"Root_Hips","head":"Skull",...}`(인라인 또는 JSON 경로) → Mixamo/Unity·VRM/Unreal 자동 매핑보다 우선.
  - `grip_checks`는 손·소품 접촉을 검사하고, `render_anomaly_crops: true`는 이상 구간 크롭을 생성한다. `clip-edit.verify_with_gate`는 출력에 `score` gate를 실행한다.
- **`diff`**: 기준 클립 대비 최대 15개 클립의 본 회전·마커 궤적·타이밍 차이 비교.
- **`job-status` / `job-wait` / `job-cancel` / `job-list`**: 데몬 비동기 잡 상태 조회, 무폴링 대기(`any: true`, `job_ids`, `timeout_ms`), 즉시 취소, 목록 필터링.

---

## 배치 참조 · 비동기 · 리소스 제어

### `@step_id` 참조 문법
- `@id`: 해당 스텝의 주 산출물 파일 경로(`.glb`/`.png`/`.mp4`/`.json`)
- `@id.cameras`: `calibrate-camera`가 출력한 보정 `cameras.json`
- `@id.camera_track` / `@id.light_track`: `shot`이 내보낸 트랙 JSON
- `@id.result.<field>`: 직전 스텝의 JSON 응답 필드 직접 주입(예: `@bake.result.source_frames`)
- **조건부 게이트**: `"only_if_pass": "@qa"` 지정 시 `result.status == "pass"` 또는 `result.passed == true`일 때만 실행.
- **비동기 실행**: `"async": true` 스텝을 참조하는 후속 스텝도 `"async": true` 지정.

### 병렬 · 리소스 CLI 플래그
| CLI 플래그 | 환경변수 | 기본값 및 동작 |
|---|---|---|
| `--threads N\|auto` | `FORMFRAME_THREADS` | 생략 시 `floor(cores×3/4)` (`2..=32`), `--cpu-pct`만 지정 시 `floor(cores×pct/100)` (`1..=128`), `auto`=전체 코어(최대 `256`) |
| `--renders N\|auto` | `FORMFRAME_RENDERS` | 기본=선택된 `--threads` 수 (`1..=256`) |
| `--cpu-pct N` | `FORMFRAME_CPU_PCT` | 기본 `80`% (`10..=100`, Windows Job Object 상한; 해제 시 `--cpu-pct 100`) |
| `--renderer cpu\|gpu\|auto` | `FORMFRAME_RENDERER` | 기본 `"auto"`(GPU 우선, CPU 폴백); [GPU 가이드](gpu.md) 참조 |
| — | `FORMFRAME_GPU_WAIT_S` | `auto` 모드에서 시퀀스·영상·`720p+`·대기/지형/인스턴싱/파티클 스틸의 GPU 대기 상한(초, 기본 `60`) |
| — | `FORMFRAME_FFMPEG` | `ffmpeg` 바이너리 경로 직접 지정(미지정 시 `PATH`에서 `h264_nvenc` → `libx264` 우선 탐색) |
| `--mem-mb N` | `FORMFRAME_MEM_MB` | `256..=65536` (생략 시 280 MB 또는 `threads×128 MiB`) |
| `--pipe NAME` | `FORMFRAME_PIPE` | 데몬 파이프 격리 (`\\.\pipe\formframe-v1-<NAME>` / `<tmp>/ff-<NAME>.sock`). 이름이 없으면 같은 실행 파일 빌드의 데몬에만 연결 |
| `--standalone` | — | 파이프 없이 현재 프로세스에서 직접 실행(완료까지 대기 후 종료) |

---

## 레시피 7 — QA 통과 조건부 비동기 비디오 큐
```json
{
  "op": "batch",
  "root_dir": "./out",
  "actions": [{
    "name": "skill_async",
    "version": "v1",
    "steps": [
      { "id": "bake", "op": "retarget", "model": "hero.glb", "tracks": "tracks.json", "clip": "Slash", "keep_static_bones": true },
      { "id": "qa", "op": "score", "model": "@bake", "clip": "Slash" },
      { "id": "video", "op": "compare", "model": "@bake", "clips": ["Slash"], "codec": "h264", "only_if_pass": "@qa", "async": true }
    ]
  }]
}
```
> 다수 비동기 잡을 냈다면 `{"op":"job-wait","job_ids":["...","..."],"any":true}`로 먼저 끝나는 잡부터 무폴링 수신한다. `score`는 `status: "fail"`여도 종료 코드 `0`을 반환하므로 반드시 `result.status`를 확인한다.

---

## 자주 만나는 오류와 즉시 해결
| 증상 / 오류 | 원인 | 해결 |
|---|---|---|
| `shot output already exists: <경로>` | 원자적 덮어쓰기 방지 | 확정 재렌더는 `--final`(실패하면 기존 파일 복구), 아니면 `--override output=<새 경로>` 또는 새 `batch` `version`. `--scope NAME`이 있으면 출력은 자동으로 `<stem>.NAME.<ext>` |
| `shot exceeds working memory estimate` | 메모리 예산 초과 | `--mem-mb` 확장(최대 `65536`) 또는 `--renders` 축소 |
| `ssaa: 2` 요청 거부 | 2×2 작업 버퍼가 `8,388,608`픽셀 초과 | 해상도 축소 또는 `ssaa: 1` 사용 |
| `edit` 전환(`transition`) 오류 | 전환 `duration_s`가 인접 클립 길이 이상 | 더 짧은 쪽 클립 길이 미만으로 `duration_s` 조정 |
| `ambiguous bone ...` | 동일 이름 노드가 2개 이상 | `inspect` 결과의 `"#index"`로 지정 |
| `metrics.warnings`의 `CPU cap pool unavailable (...)` | Windows `--standalone`이 이미 다른 Job 안에서 실행되어 공용 상한 풀에 들어가지 못함 | 조치 불필요(작업은 자기 프로세스만 상한을 걸고 실행됨). 상한 자체를 끄려면 `--cpu-pct 100` |
| 재빌드 후 구버전 응답 | 상주 데몬이 구 바이너리로 유지됨 | 기존 `formframe` 데몬 종료 후 `--auto-start`로 재시작 |
