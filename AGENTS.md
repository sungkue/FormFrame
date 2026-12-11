# FormFrame — AI Agent Modular Router

> **이 파일은 이미 에이전트 컨텍스트에 자동 로드되어 있습니다**(Claude는 `CLAUDE.md`의 `@AGENTS.md`, codex는 기본 로드). **다시 열거나 cat하지 말고** 바로 `docs/ai/craft/INDEX.md`로 가서 작업에 맞는 카드를 **최대 2개만** 여세요.

> **FormFrame** (`cargo build --release --offline` → `.\target\release\formframe.exe` / `./target/release/formframe`, `41` ops, pure Rust zero external crates, 기본 `auto`(GPU 우선·CPU 폴백, `shot` 결과 `renderer_fallback`))

> **CRITICAL FOR AI AGENTS**: **전체 `job.schema.json`(390 KB)을 통째로 읽지 마세요.** 아래 **3단계 계층 조회(L1 → L2 → L3)**로 필요한 도메인 카드와 단일 `op` 스키마만 로드하면 컨텍스트 토큰을 **85~95% 절감**하고 오작동을 줄일 수 있습니다.

---

## 1. 3-Tier Discovery Protocol (반드시 이 순서로 조회)

```powershell
Set-Location <FORMFRAME_DIR>

# L1 (대분류 인덱스, ~1.8 KB): 6개 도메인·41개 op·권장 워크플로우 한눈에 확인
.\target\release\formframe.exe tool index --json

# L2 (중분류 도메인 카드, ~2~4 KB): 선택한 도메인의 DAG 순서·불변 규칙·핵심 필드 확인
.\target\release\formframe.exe tool domain <modeling|rigging|motion|lookdev|cinematic|pipeline> --json

# L3 (소분류 요약, ~1~5 KB): op 필드를 한 단계 요약. 하위는 --fields a.b로 펼치고, 예전 전체 스키마는 --full
.\target\release\formframe.exe tool describe --op <op> [--fields f1,a.b] [--full] [--with-result] --json

# 실행 가능한 최소 JSON 골격 (Fill-in-the-blanks)
.\target\release\formframe.exe tool template <op|workflow> [--minimal] --json
```
- **하위 호환 전체 스키마**(외부 툴링 전용, `--op` 없이 ~190 KB): `.\target\release\formframe.exe tool describe --json`
- **도메인 전용 심화 문서**: `docs/ai/<domain>.md` (필요한 도메인 파일 **1개만** 열람)

---
- **시간 연속성·상호작용 5대 기능**: `shot`에 `state_out`/`initial_state`(+ `actors[].inherit_state`), `beats[].model`/`chain_root`, `material_keys`, `proximity_triggers`(+ `events_out`), `actors[].ik_targets`/`look_at`(`on_trigger`)/`sample_fps` 및 `clip-edit` `ik_targets` 지원 (`tool template temporal_continuity` 참조).
- **확장**: `ExtensionRegistry`의 `CustomOpHandler`, `SceneSynthesisHook`, `PhysicsStepHook`(서브스텝), `RenderPassHook`, `GateScoreHook` 및 `CliHook`을 정적 링크한다.
- **Stage 1–3**: glTF JPEG/PBR 텍스처, Mixamo/Unity/Unreal 리그 자동 인식; `score.allow_fall`/`allow_bone_stretch`, 변형 스킨 메시 BVH 관통·`grip_checks`·`render_anomaly_crops` 및 `output_mode: "gate"`(최대 1,800바이트 ≈ 500 tokens 이하); `inspect.deep: true`는 fast-path 대신 전체 검사; `shot.camera_mode: "first_person"`, `camera.cull_self_head`, `show_fp_camera`; `clip-edit.reach_ik`의 `hand_to_prop`/`prop_to_hand`, `grip_pose`, `palm_clearance_cm` 및 `verify_with_gate`.
- **코어 엔진 4종 (op 수 변화 없음)**: ① `mesh-polish` QEM 단순화 모드 `simplify_target_ratio`/`simplify_max_tris`·`max_geometric_error`·`lock_borders`·`preserve_uv_seams`·`optimize_vertex_cache`(스킨 웨이트·UV 솔기 보존, Forsyth 캐시 재정렬) → [modeling.md](docs/ai/modeling.md) ② `clip-edit.append_clips`·`shot` `beats[].transition_mode: "inertialize"`(5차 관성 전환) + `additive_layers`(실행 순서 `additive_layers` → `ik_targets` → `reach_ik` 그립) → [motion.md](docs/ai/motion.md) ③ `shot` `ribbon_trails`(Catmull-Rom 서브프레임 리본) + `vfx_particles[].sub_emitters`(`collision`/`expire`) → [lookdev.md](docs/ai/lookdev.md) ④ 라이브러리 `formframe::noise`(OpenSimplex2·Perlin·Value·Cellular F1/F2/F2−F1, FBM·Ridged·Billow·DomainWarp, `curl3`, 병렬 `eval3_batch`, CPU와 같은 해시의 GLSL 330 스니펫 `noise::GLSL`; JSON op 없음).

## 2. 대분류(6개 도메인) → 중분류 가이드 & 소분류 명령 라우팅

| 대분류 (`domain`) | 담당 역할 | 소속 소분류 `op` (총 41개) | 도메인 문서 (필요 시만 열기) |
|---|---|---|---|
| **`modeling`** (7) | make-model 절차적 모델링 · 베벨/음각 마감 · 리토포 · 마모 베이크 · 조형 QA | `make-model`, `mesh-polish`, `retopo`, `bake-maps`, `assemble`, `mesh-qa`, `shape-diff` | [docs/ai/modeling.md](docs/ai/modeling.md) |
| **`rigging`** (2) | 정적 메시 자동 골격 · 복셀 측지선 스키닝 · 본 축/헬스 인스펙션 | `rig`, `inspect` | [docs/ai/rigging.md](docs/ai/rigging.md) |
| **`motion`** (13) | 멀티뷰 삼각측량 · 접지 검출 · 리타겟 · 키포즈/물리 베이크 · 실루엣 모캡 · Undo | `sync-check`, `triangulate`, `contact-detect`, `mirror-fix`, `game-timing`, `retarget`, `align`, `root-motion`, `clip-edit`, `calibrate-camera`, `silhouette-fit`, `sample`, `undo` | [docs/ai/motion.md](docs/ai/motion.md) |
| **`lookdev`** (7) | CPU/GPU PBR·`cine_*` 렌더 · 대기/구름/지형/인스턴싱 · VFX · 6종 AOV · 비교 | `shot`, `start`, `sheet`, `motion-sheet`, `compare`, `trails`, `shell` | [docs/ai/lookdev.md](docs/ai/lookdev.md) |
| **`cinematic`** (5) | 5ms 미만 구도/180° LoA QA · 멀티샷 컷신 `xfade`/오디오 · 비트 검출 · 오버레이 | `edit`, `framing-qa`, `beat-detect`, `reference`, `overlay` | [docs/ai/cinematic.md](docs/ai/cinematic.md) |
| **`pipeline`** (7) | `@step_id` DAG 배치 · 모션 물리 스코어링 · 비동기 데몬 잡 제어 | `batch`, `score`, `diff`, `job-status`, `job-wait`, `job-cancel`, `job-list` | [docs/ai/pipeline.md](docs/ai/pipeline.md) |

---

## 3. 작업 의도 → 즉시 라우팅 표

| 목표 | 열 도메인 문서 / 명령 | 추천 `tool template` |
|---|---|---|
| 모델 구조·본 축·UV 건전성 파악 | `tool describe --op inspect` (`compact: true`) | `inspect` |
| make-model 무기/소품 → 5단계 베벨·음각·마모 베이크·QA | [docs/ai/modeling.md](docs/ai/modeling.md) | `master_modeling` |
| 하이폴 메시 → 리토포 + 5종 PBR 맵 베이크 | [docs/ai/modeling.md](docs/ai/modeling.md) | `retopo_bake` |
| 정적 메시 자동 리깅 · 측지선 스키닝 · 리깅 QA | [docs/ai/rigging.md](docs/ai/rigging.md) | `auto_rig_and_inspect` |
| 멀티뷰 2D 관절 → 3D 리타겟 + QA | [docs/ai/motion.md](docs/ai/motion.md) | `multiview_mocap` |
| 스켈레톤 없이 영상 실루엣만으로 3D 모캡 (`from_video`) | [docs/ai/motion.md](docs/ai/motion.md) | `silhouette_mocap` |
| 기존 클립 수정·무비디오 키포즈·호흡/물리 베이크 | [docs/ai/motion.md](docs/ai/motion.md) | `clip-edit` |
| GPU 렌더러·`--renderer`·폴백 | [docs/ai/gpu.md](docs/ai/gpu.md) | — |
| `cine_*` 시네마틱 대기·구름·지형·GPU 렌더 | [docs/ai/lookdev.md](docs/ai/lookdev.md) | `cinematic_shot` |
| 검기·스파크·잔상·히트스톱 액션 VFX 샷 | [docs/ai/lookdev.md](docs/ai/lookdev.md) | `vfx_action_shot` |
| 비트 검출 → 구도 `framing-qa` → 멀티샷 `edit` 컷신 | [docs/ai/cinematic.md](docs/ai/cinematic.md) | `beat_sync_cutscene` |
| QA 조건부 비동기 영상 배치 & 무폴링 대기 | [docs/ai/pipeline.md](docs/ai/pipeline.md) | `async_qa_gated_batch` |
| *(선택·외부)* 2D 패턴 분리 의상 제작(AC9) · 다층 고속 무관통 천 시뮬(NeDO) | [docs/ai/external-cloth.md](docs/ai/external-cloth.md) *(미설치 시 내장 `cloth_sway` 폴백)* | — |

> 선택적 VFX 연출 품질 가이드(비강제): 고품질 이펙트 제작·튜닝 시에만 [docs/ai/vfx/GUIDE.md](docs/ai/vfx/GUIDE.md) 및 `tool template vfx_<slash|water_wave|explosion|beam|aura>` 참고.
> 선택적 Craft 플레이북(비강제): 상업급 디테일·물리·재질·모션·조명 연출 시 전체 가이드를 읽지 말고 [docs/ai/craft/INDEX.md](docs/ai/craft/INDEX.md)에서 해당 카드 1~2개만 핀셋 열람한다.
> 그런 뒤 카드의 20/80 강약 배분과 무렌더 JSON QA 게이트를 적용해 첫 턴에 완성한다.

### 시네마틱 영상 제작 단일 규율
- 영상·트레일러·익스테리어·우주 비행 제작은 [docs/ai/craft/cinematic/00-cinema-playbook.md](docs/ai/craft/cinematic/00-cinema-playbook.md)를 가장 먼저 따른다(옛 시네마틱 카드 4종을 대체).
- 영상·트레일러·익스테리어 작업에서 `cinematic_agx` 단독은 금지다. `cine_*` 프리셋 + 전체 포스트 체인에서 시작한다(다른 룩데브에서는 `cinematic_agx`가 계속 유효).
- 카메라는 랜드마크 정렬 언어로 짠다(피사체 고정 로봇 추적 금지). 모션 QA는 `png_seq` 스텝 프레임으로 한다. 볼류메트릭은 경계에서 하드 클리핑하지 않는다.

---

## 4. 5대 토큰·정합성 절대 철칙 & 필수 실행 규약

1. **`compact: true` 우선**: `inspect`, `make-model`, `mesh-qa`, `shape-diff`는 항상 `"compact": true`(`--compact`)로 시작한다.
2. **비전(PNG/MP4) 전에 JSON 진단 먼저**: `mesh-qa`/`score`/`trails`/`framing-qa`의 `suggested_patches`로 1차 수정을 끝낸 뒤 최종 검수에만 이미지를 연다.
3. **2단계 이상은 `op: "batch"`**: `@step_id`, `@step_id.cameras`, `@step_id.result.<field>` 참조로 중간 파일을 컨텍스트에 올리지 않는다. 무거운 배치는 `--dry-run --json` 선행.
4. **프리셋으로 JSON 압축**: `shot`은 `look_preset` (`studio_pbr`, `cinematic_agx`, `cine_golden_hour`, `modeling_catchlight`, `ink_wash_drama`, `preview_fast` 등) + `material_overrides[].preset`을 먼저 지정하고 필요한 필드만 덮어쓴다.
5. **무음 자동 수정 금지 & 원자적 보호**: QA 명령은 메시/카메라/모션을 임의 수정하지 않으며, 기존 출력 파일은 덮어쓰지 않고 오류로 보호한다(`batch`는 새 `version` 사용).

### 필수 CLI 플래그 & 입출력 규약
- **실행**: `'<JSON>' | .\target\release\formframe.exe submit --auto-start --json -` 또는 `.\target\release\formframe.exe batch --auto-start --dry-run|--json job.json`
- **주요 플래그**: `--threads N|auto`, `--renders N|auto`, `--cpu-pct N`(기본 80; Windows `--standalone`이 공용 상한 풀에 들어가지 못하면 작업은 그대로 돌고 `metrics.warnings`에 사유가 남는다), `--renderer auto|gpu|cpu`(기본 auto), `--mem-mb N`, `--pipe NAME`, `--standalone`
- **상주 파이프/소켓**: 이름을 주지 않으면 실행 파일 빌드마다 따로다(Windows `\\.\pipe\formframe-v1.<16hex>` / macOS·Linux `<tmp>/ff.<16hex>.sock`). 같은 실행 파일로 띄운 데몬에만 연결된다. 여러 빌드가 한 데몬을 쓰려면 `--pipe NAME`(`\\.\pipe\formframe-v1-NAME` / `<tmp>/ff-NAME.sock`)
- **응답 포맷**: 성공 `{ "result": ..., "metrics": ... }` / 실패 `{ "error": "...", "hint": "..." }` (종료 코드 `1`). 참고: `score`의 `status == "fail"`과 `mesh-qa`/`framing-qa`의 `passed == false`는 분석 성공이므로 종료 코드 `0`이다.
- **기타 레포 문서**: [README.md](README.md) · [README.ko.md](README.ko.md) · [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) · [CONTRIBUTING.md](CONTRIBUTING.md) · [LICENSE (`AGPL-3.0-or-later`)](LICENSE) · [LICENSE-COMMERCIAL.md](LICENSE-COMMERCIAL.md) · [CLA.md](CLA.md) · [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)

### 속도 규칙 (인메모리 물리 · 상주 GPU · 반해상도 볼류메트릭)
- 6-DOF 비행·궤도·탄도 궤적은 외부 Python 적분 스크립트나 대용량 키프레임 JSON 파일을 만들지 말고 내장 Rust 인메모리 솔버 `actors[].flight_6dof`(Pro `cosmos.flight`와 같은 엔진, 결과 `flight_solve_ms`)를 쓴다.
- 다중 청크·장편 애니메이션은 청크마다 프로세스를 다시 띄우거나 수동으로 CPU `libx264`를 지정하지 말고, 상주 `formframe serve` 세션(또는 `batch`)과 기본 `codec: "h264"`(자동 HW 인코더, `h264_nvenc` 우선)를 쓴다. 상주 세션은 셰이더·GLB·텍스처를 VRAM에 유지한다(`gpu_cache` 지표).
- 고해상도 볼류메트릭(구름·스팀·배기염) 씬은 속도 때문에 출력 해상도를 낮추지 말고 풀 해상도(`1920x818` 등)를 유지한 채 `"volumetric_scale": 0.5`(또는 `"auto"`)를 쓴다.

### 자율 연출 & 헛바퀴 방지 (`shot` 자동 관문)
- `probe` 경고와 `explore`의 `hint_cell`은 강제 명령이 아니라 광학 계기판(`No Silent Override`)이다. 시트의 1~9번 셀 중 연출 의도에 맞는 셀은 무엇이든 골라도 된다. 의도한 색감이나 화면 연출은 `--allow chromatic_skew,isotropic_halo_bleed` 또는 씬 JSON의 `"intent_allow": [...]`로 경고를 면제한다.
- 금지하는 것은 하나뿐이다. 수치를 하나씩 추측하며 콜드 렌더를 2회 이상 반복하지 않는다. 조정할 축을 알면 첫 턴부터 `.\target\release\formframe.exe explore --auto-start point_lights.0.intensity,bloom.intensity --json scene.json`(= `shot --explore <축[,축]> scene.json`)로 바로 스윕한다. 축 이름은 씬 JSON의 점 경로(배열은 숫자 인덱스)이고, 확장 패스 유니폼은 `<필드>.<uniform>`이다. 수동 재시도를 2회 하면 엔진이 자동으로 스윕으로 바꾼다. 단순히 수치를 고르는 워커에는 `xhigh`를 쓰지 않고 논문도 검색하지 않는다.
- 수치 스윕으로 원하는 룩이 나오지 않으면 숫자를 조금씩 바꾸지 말고 셰이더 수식, 조명, 구도 자체를 과감하게 고친다. 구조가 바뀌면(`structure_hash`) 수렴 장부는 자동으로 리셋된다.
- 엔진이 `SubJndLocked`(1.0/255 미만, 눈에 안 보이는 변화)를 반환하면 이미 시각적으로 수렴한 것이다. 미세한 숫자 조정은 즉시 멈춘다. 확정 렌더는 `--final`, 결정론적 반복 렌더 스크립트나 테스트는 `--no-autotune`(또는 `FORMFRAME_NO_AUTOTUNE=1`)으로 관문을 끈다. 장부와 시트는 `FORMFRAME_AUTOTUNE_DIR`(기본 `<임시 폴더>\formframe-autotune`, 상대 경로는 명령을 실행한 폴더 기준)에 쌓이고, 1시간 넘게 쓰지 않은 샤드는 자동으로 지워진다.

### Fork-Join 병렬 룩데브
- 독립 요소가 2개 이상인 복합 씬(배경·행성 + 본체 + 배기염·VFX)은 `scene.json` 하나를 직렬로 고치지 않는다. 요소별 워커를 병렬로 실행(Fork)하고 원본 씬은 읽기 전용으로 둔다. 각 워커는 항상 자기 `--scope <part>`를 붙이고 `--override`로만 값을 바꾼다. 예: `.\target\release\formframe.exe shot --auto-start --scope plume --override point_lights.0.intensity=9 --out-patch tmp/patches/plume.json --json scene.json`. 장부, 시트, 셀은 `--scope`별 샤드로 분리된다.
- 스윕 셀을 채택할 때는 같은 `--scope`로 렌더 없이 그 셀의 조각만 내보낸다. 예: `.\target\release\formframe.exe shot --auto-start --scope plume --pick-cell 5 --out-patch tmp/patches/plume.json --json scene.json`.
- 병렬 워커가 끝나면 메인에서 `.\target\release\formframe.exe shot --auto-start --scope join --override tmp/patches/plume.json,tmp/patches/ship.json --json scene.json`으로 통합 렌더(Join)를 한 번만 실행한다. `--scope`를 붙인 `shot`은 출력이 자동으로 `<stem>.<scope>.<ext>`(Join은 `<stem>.join.<ext>`)라 워커끼리 겹치지 않고, 같은 출력을 다시 확정할 때는 `--final`을 붙인다. 이때 합산 노출·색 편중(`probe`)과 `merge_conflicts`(같은 키를 두 워커가 수정한 충돌)만 최종 점검한다. `hero_occlusion`은 마스크 버퍼가 있을 때만 판정되며, PNG 기반 현재 경로에서는 돌지 않는다.
