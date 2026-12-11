# FormFrame Domain Guide: `pipeline` (7 ops)

> CLI 드릴다운: `formframe tool domain pipeline --json` | `formframe tool describe --op <op> [--fields a,b.c] [--full] --json`

여러 단계를 한 번에 잇고(`batch`), 오래 걸리는 일을 데몬에서 비동기로 돌리는(`job-*`) 도메인이다. `score`·`diff`는 카탈로그에만 있고 세부는 `tool describe --op <op>`로 본다.

## 핵심 원칙
- 2단계 이상이면 `batch`로 묶으면 편하다. 중간 파일을 직접 들고 다니지 않고 `@step_id`로 이어 준다.
- 서로 의존하지 않는 스텝은 `max_parallel`(1..=256)로 병렬이 된다. 결과는 SHA-256 캐시로 재사용된다.
- 오래 걸리는 렌더는 `"async": true`로 던지고 `job-wait`로 기다리면 폴링이 필요 없다.
- `batch`의 조건 실행 기능으로 `only_if_pass`가 있다. 필요할 때만 쓴다.
- 자원 설정은 대개 기본값이 무난하다. 메모리가 모자랄 때만 `--mem-mb`나 `--renders`를 건드린다.

## `@step_id` 참조
- `@id`: 그 스텝의 주 산출물 경로(`.glb`/`.png`/`.mp4`/`.json`)
- `@id.cameras`: `calibrate-camera`가 낸 `cameras.json`
- `@id.camera_track` / `@id.light_track`: `shot`이 내보낸 트랙 JSON
- `@id.result.<field>`: 앞 스텝 JSON 응답의 필드(예: `@bake.result.source_frames`)
- `async: true` 스텝을 참조하는 후속 스텝도 `async: true`로 둔다(엔진 제약).

## 비동기 잡
`job-status`(상태), `job-wait`(`job_ids`, `any: true`, `timeout_ms`), `job-cancel`(즉시 취소), `job-list`(목록 필터). 잡 여러 개를 냈다면 `{"op":"job-wait","job_ids":["...","..."],"any":true}`로 먼저 끝나는 것부터 받으면 편하다.

## 병렬·리소스 플래그
| CLI 플래그 | 환경변수 | 기본값 |
|---|---|---|
| `--threads N\|auto` | `FORMFRAME_THREADS` | 생략 시 `floor(cores×3/4)`(`2..=32`), `--cpu-pct`만 주면 `floor(cores×pct/100)`, `auto`=전체 코어(최대 256) |
| `--renders N\|auto` | `FORMFRAME_RENDERS` | 선택된 `--threads` 수(`1..=256`) |
| `--cpu-pct N` | `FORMFRAME_CPU_PCT` | 80%(`10..=100`, Windows Job Object 상한. 풀려면 `100`) |
| `--renderer cpu\|gpu\|auto` | `FORMFRAME_RENDERER` | `auto`(GPU 우선, CPU 폴백). [GPU 가이드](gpu.md) |
| — | `FORMFRAME_GPU_WAIT_S` | `auto`에서 무거운 샷이 GPU를 기다리는 상한(초, 기본 60) |
| — | `FORMFRAME_FFMPEG` | `ffmpeg` 경로 직접 지정(없으면 `PATH`에서 `h264_nvenc` → `libx264` 순으로 탐색) |
| `--mem-mb N` | `FORMFRAME_MEM_MB` | `256..=65536`(생략 시 280 MB 또는 `threads×128 MiB`) |
| `--pipe NAME` | `FORMFRAME_PIPE` | 데몬 파이프 이름 지정. 없으면 같은 실행 파일 빌드의 데몬에만 연결 |
| `--standalone` | — | 파이프 없이 현재 프로세스에서 실행 |

## 예시: 비동기 비디오 큐
```json
{
  "op": "batch",
  "root_dir": "./out",
  "actions": [{
    "name": "skill_async",
    "version": "v1",
    "steps": [
      { "id": "bake", "op": "retarget", "model": "hero.glb", "tracks": "tracks.json", "clip": "Slash", "keep_static_bones": true },
      { "id": "video", "op": "compare", "model": "@bake", "clips": ["Slash"], "codec": "h264", "async": true }
    ]
  }]
}
```

## 자주 만나는 오류
| 증상 / 오류 | 원인 | 해결 |
|---|---|---|
| `shot output already exists: <경로>` | 덮어쓰기 방지 | 확정 재렌더는 `--final`, 아니면 `--override output=<새 경로>`나 새 `batch` `version`. `--scope NAME`이 있으면 출력은 `<stem>.NAME.<ext>`로 자동 분리 |
| `shot exceeds working memory estimate` | 메모리 예산 초과 | `--mem-mb` 확장(최대 65536) 또는 `--renders` 축소 |
| `ssaa: 2` 거부 | 2×2 버퍼가 8,388,608픽셀 초과 | 해상도를 낮추거나 `ssaa: 1` |
| `edit` 전환 오류 | `duration_s`가 인접 클립 길이 이상 | 더 짧은 쪽 클립보다 짧게 |
| `ambiguous bone ...` | 같은 이름 노드가 2개 이상 | `inspect` 결과의 `"#index"`로 지정 |
| `metrics.warnings`의 `CPU cap pool unavailable (...)` | Windows `--standalone`이 이미 다른 Job 안에서 실행됨 | 그대로 둬도 된다(자기 프로세스에만 상한이 걸린다). 상한을 끄려면 `--cpu-pct 100` |
| 재빌드 후 구버전 응답 | 상주 데몬이 옛 바이너리로 남음 | 기존 데몬을 종료하고 `--auto-start`로 재시작 |
