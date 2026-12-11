# FormFrame — AI Agent Modular Router

> 이 파일은 이미 컨텍스트에 자동 로드되어 있다(Claude는 `CLAUDE.md`의 `@AGENTS.md`, codex는 기본 로드). 다시 열 필요는 없다.

> 플레이북은 대략적인 가이드다. 순서·값·검토 방식은 결과를 보고 스스로 판단한다.

> **FormFrame** (`cargo build --release --offline` → `.\target\release\formframe.exe` / `./target/release/formframe`, `41` ops, pure Rust zero external crates, 기본 `auto`(GPU 우선·CPU 폴백, `shot` 결과 `renderer_fallback`))

> 토큰 팁: 전체 `job.schema.json`(390 KB)은 크다. 아래 3단계 조회(L1 → L2 → L3)로 필요한 op 스키마만 보면 컨텍스트를 크게 아낄 수 있다.

---

## 1. 3단계 조회 (필요한 만큼만)

```powershell
Set-Location <FORMFRAME_DIR>

# L1 (대분류 인덱스, ~1.8 KB): 6개 도메인·41개 op·권장 워크플로우 한눈에 확인
.\target\release\formframe.exe tool index --json

# L2 (중분류 도메인 카드, ~2~4 KB): 도메인의 op·엔진 사실·대표 흐름
.\target\release\formframe.exe tool domain <modeling|rigging|motion|lookdev|cinematic|pipeline> --json

# L3 (소분류 요약, ~1~5 KB): op 필드를 한 단계 요약. 하위는 --fields a.b로 펼치고, 예전 전체 스키마는 --full
.\target\release\formframe.exe tool describe --op <op> [--fields f1,a.b] [--full] [--with-result] --json

# 실행 가능한 최소 JSON 골격 (Fill-in-the-blanks)
.\target\release\formframe.exe tool template <op|workflow> [--minimal] --json
```
- **하위 호환 전체 스키마**(외부 툴링 전용, `--op` 없이 ~190 KB): `.\target\release\formframe.exe tool describe --json`
- **도메인 문서**: `docs/ai/<domain>.md` (필요한 것만)

---
- **시간 연속성·상호작용 5대 기능**: `shot`에 `state_out`/`initial_state`(+ `actors[].inherit_state`), `beats[].model`/`chain_root`, `material_keys`, `proximity_triggers`(+ `events_out`), `actors[].ik_targets`/`look_at`(`on_trigger`)/`sample_fps` 및 `clip-edit` `ik_targets` 지원 (`tool template temporal_continuity` 참조).
- **확장**: `ExtensionRegistry`의 `CustomOpHandler`, `SceneSynthesisHook`, `PhysicsStepHook`(서브스텝), `RenderPassHook`, `GateScoreHook` 및 `CliHook`을 정적 링크한다.
- **Stage 1–3**: glTF JPEG/PBR 텍스처, Mixamo/Unity/Unreal 리그 자동 인식; `shot.camera_mode: "first_person"`, `camera.cull_self_head`, `show_fp_camera`; `clip-edit.reach_ik`의 `hand_to_prop`/`prop_to_hand`, `grip_pose`, `palm_clearance_cm`.
- **코어 엔진 4종 (op 수 변화 없음)**: ① `mesh-polish` QEM 단순화 모드 `simplify_target_ratio`/`simplify_max_tris`·`max_geometric_error`·`lock_borders`·`preserve_uv_seams`·`optimize_vertex_cache`(스킨 웨이트·UV 솔기 보존, Forsyth 캐시 재정렬) → [modeling.md](docs/ai/modeling.md) ② `clip-edit.append_clips`·`shot` `beats[].transition_mode: "inertialize"`(5차 관성 전환) + `additive_layers`(실행 순서 `additive_layers` → `ik_targets` → `reach_ik` 그립) → [motion.md](docs/ai/motion.md) ③ `shot` `ribbon_trails`(Catmull-Rom 서브프레임 리본) + `vfx_particles[].sub_emitters`(`collision`/`expire`) → [lookdev.md](docs/ai/lookdev.md) ④ 라이브러리 `formframe::noise`(OpenSimplex2·Perlin·Value·Cellular F1/F2/F2−F1, FBM·Ridged·Billow·DomainWarp, `curl3`, 병렬 `eval3_batch`, CPU와 같은 해시의 GLSL 330 스니펫 `noise::GLSL`; JSON op 없음).

## 2. 대분류(6개 도메인) → 중분류 가이드 & 소분류 명령 라우팅

| 대분류 (`domain`) | 담당 역할 | 소속 소분류 `op` (총 41개) | 도메인 문서 (필요 시만 열기) |
|---|---|---|---|
| **`modeling`** (7) | Forma 절차적 모델링 · 베벨/음각 마감 · 리토포 · 마모 베이크 | `forma`, `mesh-polish`, `retopo`, `bake-maps`, `assemble`, `mesh-qa`, `shape-diff` | [docs/ai/modeling.md](docs/ai/modeling.md) |
| **`rigging`** (2) | 정적 메시 자동 골격 · 복셀 측지선 스키닝 · 본 축 조회 | `rig`, `inspect` | [docs/ai/rigging.md](docs/ai/rigging.md) |
| **`motion`** (13) | 멀티뷰 삼각측량 · 접지 검출 · 리타겟 · 키포즈/물리 베이크 · 실루엣 모캡 · Undo | `sync-check`, `triangulate`, `contact-detect`, `mirror-fix`, `game-timing`, `retarget`, `align`, `root-motion`, `clip-edit`, `calibrate-camera`, `silhouette-fit`, `sample`, `undo` | [docs/ai/motion.md](docs/ai/motion.md) |
| **`lookdev`** (7) | CPU/GPU PBR·`cine_*` 렌더 · 대기/구름/지형/인스턴싱 · VFX · 6종 AOV · 비교 | `shot`, `start`, `sheet`, `motion-sheet`, `compare`, `trails`, `shell` | [docs/ai/lookdev.md](docs/ai/lookdev.md) |
| **`cinematic`** (5) | 멀티샷 컷신 `xfade`/오디오 · 비트 검출 · 구도 계산 · 오버레이 | `edit`, `framing-qa`, `beat-detect`, `reference`, `overlay` | [docs/ai/cinematic.md](docs/ai/cinematic.md) |
| **`pipeline`** (7) | `@step_id` DAG 배치 · 모션 수치 비교 · 비동기 데몬 잡 제어 | `batch`, `score`, `diff`, `job-status`, `job-wait`, `job-cancel`, `job-list` | [docs/ai/pipeline.md](docs/ai/pipeline.md) |

---

## 3. 작업 의도 → 즉시 라우팅 표

| 목표 | 열 도메인 문서 / 명령 | 추천 `tool template` |
|---|---|---|
| 모델 구조·본 이름·축 파악 | `tool describe --op inspect` (`compact: true`) | `inspect` |
| Forma 무기/소품·캐릭터 → 베벨·음각·마모 베이크 | [docs/ai/modeling.md](docs/ai/modeling.md) | — |
| 하이폴 메시 → 리토포 + 5종 PBR 맵 베이크 | [docs/ai/modeling.md](docs/ai/modeling.md) | `retopo_bake` |
| 정적 메시 자동 리깅 · 측지선 스키닝 | [docs/ai/rigging.md](docs/ai/rigging.md) | `auto_rig_and_inspect` |
| 멀티뷰 2D 관절 → 3D 리타겟 | [docs/ai/motion.md](docs/ai/motion.md) | `multiview_mocap` |
| 스켈레톤 없이 영상 실루엣만으로 3D 모캡 (`from_video`) | [docs/ai/motion.md](docs/ai/motion.md) | `silhouette_mocap` |
| 기존 클립 수정·무비디오 키포즈·호흡/물리 베이크 | [docs/ai/motion.md](docs/ai/motion.md) | `clip-edit` |
| GPU 렌더러·`--renderer`·폴백 | [docs/ai/gpu.md](docs/ai/gpu.md) | — |
| `cine_*` 시네마틱 대기·구름·지형·GPU 렌더 | [docs/ai/lookdev.md](docs/ai/lookdev.md) | `cinematic_shot` |
| 검기·스파크·잔상·히트스톱 액션 VFX 샷 | [docs/ai/lookdev.md](docs/ai/lookdev.md) | `vfx_action_shot` |
| 비트 검출 → 멀티샷 `edit` 컷신 | [docs/ai/cinematic.md](docs/ai/cinematic.md) | `beat_sync_cutscene` |
| 비동기 영상 배치 & 무폴링 대기 | [docs/ai/pipeline.md](docs/ai/pipeline.md) | — |
| *(선택·외부)* 2D 패턴 분리 의상 제작(AC9) · 다층 고속 무관통 천 시뮬(NeDO) | [docs/ai/external-cloth.md](docs/ai/external-cloth.md) *(미설치 시 내장 `cloth_sway` 폴백)* | — |

> VFX 요령: [docs/ai/vfx/GUIDE.md](docs/ai/vfx/GUIDE.md), `tool template vfx_<slash|water_wave|explosion|beam|aura>`.

### 시네마틱 영상 요령
- 영상 룩은 `cinematic_agx` 단독보다 `cine_*` 프리셋 + 포스트 체인에서 시작하는 편이 잘 나온다.
- 카메라는 피사체를 화면 중앙에 붙드는 추적보다 랜드마크 정렬로 짜면 자연스럽다. 볼류메트릭은 경계에서 딱 잘리지 않게 한다.

---

## 4. 토큰 절약 & 실행 규약

1. **`compact: true` 우선**: `inspect`, `forma`는 `"compact": true`(`--compact`)로 부르면 출력이 짧다.
2. **여러 단계는 `op: "batch"`로 묶으면 편하다**: `@step_id`, `@step_id.cameras`, `@step_id.result.<field>` 참조로 중간 파일을 컨텍스트에 올리지 않는다. `--dry-run --json`으로 실행 계획만 볼 수 있다.
3. **프리셋으로 JSON 압축**: `shot`은 `look_preset` (`studio_pbr`, `cinematic_agx`, `cine_golden_hour`, `modeling_catchlight`, `ink_wash_drama`, `preview_fast` 등) + `material_overrides[].preset`을 먼저 지정하고 필요한 필드만 덮어쓴다.
4. **출력 덮어쓰기 보호**: 기존 출력 파일은 덮어쓰지 않고 오류를 낸다. 다시 만들 때는 새 출력 이름을 쓴다(`batch`는 새 `version`).

### 필수 CLI 플래그 & 입출력 규약
- **실행**: `'<JSON>' | .\target\release\formframe.exe submit --auto-start --json -` 또는 `.\target\release\formframe.exe batch --auto-start --dry-run|--json job.json`
- **주요 플래그**: `--threads N|auto`, `--renders N|auto`, `--cpu-pct N`(기본 80; Windows `--standalone`이 공용 상한 풀에 들어가지 못하면 작업은 그대로 돌고 `metrics.warnings`에 사유가 남는다), `--renderer auto|gpu|cpu`(기본 auto), `--mem-mb N`, `--pipe NAME`, `--standalone`
- **상주 파이프/소켓**: 이름을 주지 않으면 실행 파일 빌드마다 따로다(Windows `\\.\pipe\formframe-v1.<16hex>` / macOS·Linux `<tmp>/ff.<16hex>.sock`). 같은 실행 파일로 띄운 데몬에만 연결된다. 여러 빌드가 한 데몬을 쓰려면 `--pipe NAME`(`\\.\pipe\formframe-v1-NAME` / `<tmp>/ff-NAME.sock`)
- **응답 포맷**: 성공 `{ "result": ..., "metrics": ... }` / 실패 `{ "error": "...", "hint": "..." }` (종료 코드 `1`).
- **기타 레포 문서**: [README.md](README.md) · [README.ko.md](README.ko.md) · [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) · [CONTRIBUTING.md](CONTRIBUTING.md) · [LICENSE (`AGPL-3.0-or-later`)](LICENSE) · [LICENSE-COMMERCIAL.md](LICENSE-COMMERCIAL.md) · [CLA.md](CLA.md) · [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)

### 속도 요령 (인메모리 물리 · 상주 GPU · 반해상도 볼류메트릭)
- 6-DOF 비행·궤도·탄도 궤적은 외부 적분 스크립트나 대용량 키프레임 JSON보다 내장 인메모리 솔버 `actors[].flight_6dof`(Pro `cosmos.flight`와 같은 엔진, 결과 `flight_solve_ms`)가 빠르다.
- 다중 청크·장편 애니메이션은 청크마다 프로세스를 다시 띄우기보다 상주 `formframe serve` 세션(또는 `batch`)과 기본 `codec: "h264"`(자동 HW 인코더, `h264_nvenc` 우선)가 빠르다. 상주 세션은 셰이더·GLB·텍스처를 VRAM에 유지한다(`gpu_cache` 지표).
- 고해상도 볼류메트릭(구름·스팀·배기염) 씬은 출력 해상도를 낮추는 대신 `"volumetric_scale": 0.5`(또는 `"auto"`)로 볼류메트릭만 반해상도로 돌리면 빠르다.

### `shot` 반복 렌더 참고
- 기본은 평범한 렌더다. 반복 렌더 때 자동 스윕·장부를 원하면 `--autotune`(또는 `FORMFRAME_AUTOTUNE=1`)을 켠다.
- 조정할 축을 알면 `.\target\release\formframe.exe explore --auto-start <축[,축]> --json scene.json`으로 한 번에 스윕할 수 있다(축 이름은 씬 JSON의 점 경로).
- 숫자 미세 조정으로 룩이 안 나오면 셰이더 수식, 조명, 구도 자체를 바꿔 보는 것도 방법이다.

### Fork-Join 병렬 룩데브
- 독립 요소가 여러 개인 복합 씬(배경·행성 + 본체 + 배기염·VFX)은 요소별 워커를 병렬로 돌리고(Fork) 원본 씬은 읽기 전용으로 두면 빠르다. 각 워커는 자기 `--scope <part>`를 붙이고 `--override`로 값을 바꾼다. 예: `.\target\release\formframe.exe shot --auto-start --scope plume --override point_lights.0.intensity=9 --out-patch tmp/patches/plume.json --json scene.json`. 장부, 시트, 셀은 `--scope`별 샤드로 분리된다.
- 스윕 셀을 채택할 때는 같은 `--scope`로 렌더 없이 그 셀의 조각만 내보낸다. 예: `.\target\release\formframe.exe shot --auto-start --scope plume --pick-cell 5 --out-patch tmp/patches/plume.json --json scene.json`.
- 병렬 워커가 끝나면 메인에서 `.\target\release\formframe.exe shot --auto-start --scope join --override tmp/patches/plume.json,tmp/patches/ship.json --json scene.json`으로 통합 렌더(Join)를 한 번만 실행한다. `--scope`를 붙인 `shot`은 출력이 자동으로 `<stem>.<scope>.<ext>`(Join은 `<stem>.join.<ext>`)라 워커끼리 겹치지 않고, 같은 출력을 다시 확정할 때는 `--final`을 붙인다.
