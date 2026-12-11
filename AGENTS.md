# FormFrame

헤드리스 3D 모델링·리깅·모션·렌더 CLI. 요청과 응답은 JSON이고 op는 42개, 순수 Rust(외부 crate 0개).
빌드: `cargo build --release --offline` → `target/release/formframe` (Windows `formframe.exe`).

## 조회

| 명령 | 내용 | 크기(테스트 상한) |
|---|---|---|
| `formframe tool index --json` | 도메인·op 인덱스 | ≤ 2,048 B |
| `formframe tool domain <domain> --json` | 도메인 카드 | < 10,000 B |
| `formframe tool describe --op <op> [--fields a,b.c] [--with-result] --json` | op 필드 요약: 필드마다 `타입 \| 요지` 한 줄, `(N fields)`는 `--fields`로 펼침, `--with-result`는 결과 필드도 | `shot` 요약 < 12,500 B |
| `formframe tool search <단어>... [--op] [--limit N] --json` | 모든 op의 필드·op 설명에서 단어를 모두 담은 줄, 없으면 절반 이상 담은 줄(`partial`). 이름 일치 우선, 같은 줄은 op 묶음 | `motion blur` < 3,000 B |
| `formframe tool describe --op <op> --full --json` | op 전체 스키마 | `mesh-polish` < 20,000 B |
| `formframe tool template <op\|workflow> [--minimal] [--script] --json` | 실행 가능한 JSON 골격(`--script`는 같은 요청을 스크립트로). `tool template list --json`이 이름 목록 | vfx 템플릿 < 3,000 B |
| `formframe tool preset [<family>] [<name>] --json` | 프리셋 목록·내용 | — |
| `formframe tool shader-prelude` | `custom_shader` 프렐류드 | — |
| `formframe tool describe --domain <domain> --json` | 도메인 op 전체 스키마 묶음 | — |
| `formframe <op> --schema` | 한 op의 전체 스키마 | — |
| `formframe schema` (= `tool describe --json`) | 전체 스키마, 공백 제거 | 약 780 KB |
| `job.schema.json` | 요청 검증 스키마 전체(알 수 없는 필드는 거부) | 약 1.2 MB |

모든 op는 도메인 카드에 목적 한 줄이, 모든 입력 필드는 describe에 요지 한 줄이 있다(`tests/schema_semantics.rs`가 강제). 기능을 찾는 순서: `tool index` → `tool domain` → `tool describe --op` → `--fields`. 필드 이름을 모르면 `tool search <단어>`.

workflow 템플릿: `master_modeling`, `retopo_bake`, `auto_rig_and_inspect`, `multiview_mocap`, `silhouette_mocap`, `cinematic_shot`, `vfx_action_shot`, `vfx_slash`, `vfx_water_wave`, `vfx_explosion`, `vfx_beam`, `vfx_aura`, `beat_sync_cutscene`, `async_batch`, `space_flyby`, `gait_shot`, `vfx_slam`, `dialogue_scene`, `physics_throw`, `end_cutscene`.

## 도메인

| domain | op | 문서 |
|---|---|---|
| `modeling` | `make-model`, `mesh-polish`, `retopo`, `bake-maps`, `assemble`, `mesh-qa`, `shape-diff` | [modeling.md](docs/ai/modeling.md) |
| `rigging` | `rig`, `inspect` | [rigging.md](docs/ai/rigging.md) |
| `motion` | `sync-check`, `triangulate`, `contact-detect`, `mirror-fix`, `game-timing`, `retarget`, `align`, `root-motion`, `clip-edit`, `calibrate-camera`, `silhouette-fit`, `sample`, `undo` | [motion.md](docs/ai/motion.md) |
| `lookdev` | `shot`, `start`, `sheet`, `motion-sheet`, `compare`, `trails`, `shell` | [lookdev.md](docs/ai/lookdev.md), [gpu.md](docs/ai/gpu.md), [vfx/diagnosis.md](docs/ai/vfx/diagnosis.md) |
| `cinematic` | `edit`, `framing-qa`, `beat-detect`, `reference`, `overlay`, `sound` | [cinematic.md](docs/ai/cinematic.md), [ui.md](docs/ai/ui.md) |
| `pipeline` | `batch`, `score`, `diff`, `job-status`, `job-wait`, `job-cancel`, `job-list` | [pipeline.md](docs/ai/pipeline.md) |

좌표·단위·회전·시간축·렌더 순서·`custom_shader`·응답·바닥·VFX 솔버: [docs/ai/CONTRACT.md](docs/ai/CONTRACT.md).

## CLI

- 실행: `'<JSON>' | formframe submit [--auto-start] [--json] -`, `formframe <op> [플래그] JOB.json`. `--dry-run`은 실행 없이 계획(`status: "planned"`, `cost`)을 돌려준다.
- 요청은 JSON이나 잡 스크립트(Python 비슷한 문법, 관례 `.ff`) 어느 쪽으로도 쓴다. 첫 비공백 바이트가 `{`면 JSON이고, 스크립트는 같은 JSON 요청으로 평가된다. `formframe tool script JOB [--script]`가 둘 사이를 바꾼다. 계약은 [docs/ai/script.md](docs/ai/script.md).
- 연결: `--auto-start`(데몬이 없으면 띄움), `--standalone`(현재 프로세스에서 실행), `--pipe NAME`/`FORMFRAME_PIPE`(NAME은 `[A-Za-z0-9_-]` 1..48자). 이름이 없으면 실행 파일 빌드마다 따로다: Windows `\\.\pipe\formframe-v1.<빌드 태그>`, 그 밖 `<tmp>/ff.<빌드 태그>.sock`. 이름이 있으면 `\\.\pipe\formframe-v1-NAME` / `<tmp>/ff-NAME.sock`.
- 자원(`--standalone`, `--auto-start`, `serve`에서만 읽음): `--threads N|auto`(기본 `floor(cores×3/4)`를 2..32로, `--cpu-pct`만 주면 `floor(cores×pct/100)`을 1..128로, `auto` = 코어 수 1..256), `--renders N|auto`(기본 = 스레드 수), `--cpu-pct N`(10..100, Windows 기본 80), `--mem-mb N`(256..65536), `--pin`/`--no-pin`.
- `--renderer auto|gpu|cpu`(기본 `auto`), `--compact`(`compact: true`), `--json`(CLI 오류를 stdout으로).
- `shot` 도구: `--explore a[=v1:v2..][,b..]`(= `formframe explore AXES JOB.json`, 축 값의 조합마다 셀 하나를 렌더한 시트. 값을 안 주면 축마다 현재 값 근처 3값), `--allow codes`(probe 코드 면제, 코드 이름은 `shot.probe_thresholds`), `--scope NAME`(출력 `<stem>.NAME.<ext>`), `--override f.json,k=v`, `--out-patch P`, `--pick-cell N`(마지막 스윕의 N번 셀 패치를 P로, 렌더 없음), `--final`(기존 출력 교체).
- 환경변수(값·기본은 `formframe --help`): `FORMFRAME_THREADS`, `_RENDERS`, `_CPU_PCT`, `_MEM_MB`, `_RENDERER`, `_PIPE`, `_PIN`, `_NO_PIN`, `_CACHE_TTL_S`(유휴 캐시 해제 초, 기본 1800), `_CACHE_MB`(데몬 캐시 예산 MiB), `_LIGHT_FRAMES`(이 프레임 수 이하 요청은 가벼운 요청, 기본 1), `_GPU_WAIT_S`(바쁜 GPU 대기 초, 기본 60), `_SYNC_WARN_S`, `_FSYNC`, `_FFMPEG`, `_AUTOTUNE_DIR`(explore 시트 위치).
- `--autotune`·`--no-autotune`은 받아들이고 아무것도 하지 않는다. 자동 스윕·잠금·장부는 없다.
- 응답: 성공 `{result, metrics, adjusted?}`, op 실패 `{error, metrics}`, CLI 수준 실패 `{error}`. 종료 코드 0 = `error` 없음. 자세한 계약은 CONTRACT.md 6절.
