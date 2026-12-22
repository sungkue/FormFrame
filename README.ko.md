<h1 align="center">FormFrame</h1>

<p align="center"><b>AI 에이전트에게 장면을 말하세요. FormFrame이 만들고, 움직이고, 실사로 렌더링하고, 검수합니다.</b></p>
<p align="center">실행 파일 하나 · 명령 42개 · 외부 의존성 0 · GPU 실사 렌더링 · 일반 샷용 결정론적 CPU 렌더러</p>

<p align="center">
  <img src="https://img.shields.io/badge/Rust-2024-orange?logo=rust" alt="Rust 2024">
  <img src="https://img.shields.io/badge/external%20crates-0-brightgreen" alt="0 external crates">
  <img src="https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux-blue" alt="Platforms">
  <img src="https://img.shields.io/badge/GPU-OptiX%20RTX%20%7C%20Metal-76b900" alt="GPU">
  <a href="LICENSE-COMMERCIAL.md"><img src="https://img.shields.io/badge/license-AGPL--3.0%20%2B%20commercial-lightgrey" alt="License"></a>
</p>

<p align="center">
  <img src="docs/showcase-starship-catch.gif" alt="FormFrame으로 렌더링한 부스터 회수 장면" width="100%">
</p>

<p align="center"><a href="README.md">English</a> · <a href="examples/">예제</a> · <a href="docs/REFERENCE.ko.md">기술 참조</a> · <a href="docs/GUIDE.md">CLI 가이드</a></p>

```text
사용자:     "부스터가 돌아오고 타워 팔이 붙잡는 장면, 8초, 영화처럼."
에이전트:   shot.json 작성  →  formframe shot shot.json
FormFrame:  장면 구성, 비행 계산, MP4 렌더링
            그리고 에이전트가 바로 고칠 수 있게 구도·가시성·동작 검사 결과를 보고
```

## 핵심 기능

- **GPU 실사 패스 트레이싱.** Windows의 NVIDIA RTX에서 CUDA 셰이딩과 OptiX 광선 추적을 쓰고, Apple Silicon에서는 Metal 광선 추적을 실험 지원합니다. HDR 환경광, 절차적 하늘과 구름, 디노이징, 움직이는 카메라용 시간 필터, MP4 출력을 지원합니다.
- **JSON 하나로 만드는 세계.** 침식된 절차적 지형, 모델 하나를 메모리에서 공유하는 수백 그루의 나무 배치, 대기 효과와 자동 카메라 구도를 지원합니다.
- **실행 파일 하나에 전체 파이프라인.** 모델링, 자동 리깅, 영상 모캡, 물리, VFX, 모션그래픽, 음향, 편집까지 명령 42개를 제공합니다.
- **에이전트 중심 설계.** 모든 옵션이 JSON 스키마에 있고 CLI로 설명·검색할 수 있습니다. 미리 실행(dry run)은 추천값을 주고, 모든 결과에 측정값과 작업 영수증이 붙습니다.
- **외부 crate 0개.** 순수 Rust와 표준 라이브러리만 씁니다. GPU가 없으면 매번 똑같은 결과를 내는 CPU 렌더러로 전환합니다.
- **변경마다 테스트.** CI가 Windows에서 약 1,950개 테스트 전체를, macOS와 Linux에서 라이브러리 테스트와 일부 통합 테스트를 실행합니다.

| | |
|---|---|
| ![재진입](docs/showcase-starship-reentry.gif) | ![단 분리](docs/showcase-starship-staging.gif) |
| 대기권 재진입 | 단 분리와 비행 경로 |
| ![VFX 검격 장면](docs/showcase-pbr.jpg) | ![수묵화 NPR 렌더](docs/showcase-npr-ink.jpg) |
| PBR, VFX, 동작 잔상 | 수묵화 NPR 룩 |

![원본 동작과 렌더링한 캐릭터 비교](docs/showcase-mocap-compare.gif)

*영상 모캡: 원본 동작(왼쪽)을 리깅된 캐릭터(오른쪽)에 옮긴 결과*

## 할 수 있는 일

| 분야 | 주요 명령 |
|---|---|
| 모델링 | `make-model` (스크립트 → GLB), `mesh-polish`, `retopo`, `bake-maps`, `assemble`, `mesh-qa` |
| 리깅 | `rig` (사람·사족·사용자 정의 자동 리깅), `inspect` |
| 동작 | `clip-edit`, `retarget`, `root-motion`, `game-timing`, `silhouette-fit`·`triangulate` (영상 모캡) |
| 렌더링 | `shot` (카메라·조명·재질·물리·VFX·UI), `sheet`, `trails`, `compare` |
| 편집 | `edit` (컷·믹싱), `sound`, `beat-detect`, `framing-qa` |
| 파이프라인 | `batch` (캐시가 있는 단계 연결), `score`, `diff`, `job-status` |

전체 목록은 `formframe tool index --json`으로 확인하세요.

## 설치

AI에게 **“이 저장소에서 폼프레임 설치해줘”**라고 요청하세요. Rust 2024를 지원하는 환경에서 저장소 루트 기준으로 실행합니다.

```sh
cargo install --path . --offline --locked
formframe tool index --json
```

Cargo의 실행 파일 폴더를 PATH에 추가하세요. 영상·음향 처리에는 FFmpeg와 ffprobe 5.1 이상이 필요합니다. 이전 [배포본](https://github.com/sungkue/FormFrame/releases)은 명령이 다를 수 있으니 해당 태그의 문서를 확인하세요.

## 사용법

모든 명령은 JSON 작업 파일을 받습니다: `formframe <명령> JOB.json`. 파일 안의 경로는 작업 파일 위치 기준이고, 이미 있는 출력 파일은 `make-model eval --overwrite`처럼 명시적으로 지정하지 않는 한 덮어쓰지 않습니다.

**1. 짧은 스크립트로 모델 만들기**

```sh
echo 'cube = box(1, 1, 1, bevel=0.05) | mat("red", color=(0.8, 0.2, 0.2))' > cube.mm
formframe make-model eval cube.mm -o cube.glb --preview cube.png
```

**2. 렌더링하기**

```json
{ "op": "shot", "model": "cube.glb", "frame": 0, "output": "cube_shot.png",
  "camera": { "pos": [2.5, 1.8, 3], "target": [0, 0.5, 0] } }
```

```sh
formframe shot --dry-run --json shot.json   # 설정과 추천값 확인
formframe shot --json shot.json             # 렌더링
```

애니메이션이 있는 모델은 `frame`을 빼고 출력을 `.mp4`로 지정하면 영상이 됩니다. 매번 똑같은 결과가 필요하면 `--renderer cpu`를 붙이세요.

**3. batch로 단계 연결하기**

```sh
formframe batch --json examples/quickstart-make-model-shot.json
```

검을 만들고, 검사하고, 아래 이미지를 렌더링합니다. GPU가 있으면 GPU를 쓰고, CPU만으로는 약 20초 걸립니다.

![퀵스타트 검](docs/demo-vfx-sword.jpg)

**옵션 찾기**

| 필요한 것 | 명령 |
|---|---|
| 시작용 작업 파일 | `formframe tool template shot --minimal --json` |
| 필드 의미 | `formframe tool describe --op shot --fields camera.fov_deg,fps --json` |
| 키워드 검색 | `formframe tool search motion blur --json` |
| 첫 작업과 주제 목록 | `formframe guide`, 이어서 `formframe guide TOPIC` |

**실사 렌더링 (Windows의 NVIDIA RTX 또는 Apple Silicon 맥, Linux 미지원)**

```sh
formframe shot shot.json --photoreal on --dry-run
formframe shot shot.json --photoreal on
```

먼저 [Path 설정 가이드](docs/GUIDE.md)나 [pathtrace/README.md](pathtrace/README.md)로 런타임을 준비하세요.

**AI 에이전트와 쓸 때는** 원하는 결과만 말하면 됩니다. 예: “내 GLB 모델을 한 바퀴 돌려 보여주고 화면 밖으로 잘리는지 확인해줘.”

## AI 연동 권장

```sh
formframe init
```

**설치하는 AI는** 독립 실행 요청이 없으면 이 단계까지 진행합니다. 명령은 지침만 출력합니다. 권한 범위에서 현재 프로젝트의 AI 지침 파일에 기존 내용을 보존하며 한 번만 추가하세요. 같은 안내가 있으면 생략하고, 지원되는 위치가 없으면 연동이 보류됐다고 알려주세요.

`FORMFRAME_PRESETS_DIR`에 [JSON 팩](docs/ARCHITECTURE.md#extension-boundaries) 폴더를 지정하면 다시 빌드하지 않고 룩과 재질을 추가할 수 있습니다.

## 무료 Core와 유료 Pro

**실사화 ON, 지형 생성, 모델 반복 배치와 캐릭터 동선 설정은 무료입니다.** 정적 GLB와 클립 애니메이션 GLB에 카메라 움직임을 적용할 수 있습니다. [Path 런타임과 지원 장치](docs/GUIDE.md)를 먼저 확인하세요. 아래는 현재 소스 기준이며 이전 릴리스와 다를 수 있습니다.

| 작업 | 무료 Core | 추가 권한이 필요한 Pro |
|---|---|---|
| 천체 | 비행 경로, 조명, 셰이더 | **Cosmos** · 천체 간 중력 계산, 블랙홀 렌즈 효과, 행성 고리 |
| 물리 | 입자, 2D 유체, [2.5D 바닥 안개·연기](docs/FLUID_25D.md), 흔들림 | **Terra FSI** · 물체와 수면의 상호작용, 부력, 파동 |
| 숏폼 | 카메라, 동작, 조명과 편집 기능 | **Shortform** · AI용 제작 가이드 4편. 가이드가 포함된 빌드 필요 |

Pro는 별도 실행 파일과 모듈별 권한이 필요합니다. [공급 및 가격 문의](mailto:skue1004@gmail.com?subject=FormFrame%20Pro) · [엔진 상업 라이선스](LICENSE-COMMERCIAL.md)

[구조](docs/ARCHITECTURE.md) · [기여](CONTRIBUTING.md) · [AGPL-3.0 이상](LICENSE) · [상업용 라이선스](LICENSE-COMMERCIAL.md) · [서드파티 고지](THIRD_PARTY_NOTICES.md)
