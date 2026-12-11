# FormFrame Optional External Guide: `external-cloth` (AC9 / NeDO)

> **선택적 외부 도구 안내**: 이 문서는 FormFrame 코어 `41`개 `op` 밖의 **선택적 외부 의상·천 시뮬레이터** 활용 기준을 정의한다. FormFrame 바이너리·스키마에는 외부 런타임 의존성이 없으며, AI가 작업 성격과 로컬 환경을 판단해 필요할 때만 꺼내 쓴다.

## 기본 원칙
- 일반 의상 흔들림·스커트/소매 보조 물리는 **항상 FormFrame 내장 기능(`shot`의 `cloth_sway`/`spring_chains`, `clip-edit`의 `bake_physics`)을 우선** 사용한다(Pure Rust, 0-dependency, 결정적, 크로스플랫폼).
- 아래 외부 도구는 내장 본/스프링 기반 물리로 해결하기 어려운 특수 요구(2D 패턴 재단 분리, 다층 고속 액션 무관통 천 시뮬 등)가 있을 때만 AI가 자율 판단으로 선택한다.

---

## 선택 기준

| 요구 사항 | 권장 수단 | 비고 |
|---|---|---|
| 일반 캐릭터 의상 흔들림 / 게임용 본 키프레임 베이크 | **FormFrame 내장** (`cloth_sway`, `spring_chains`, `bake_physics`) | 기본값, 0% 외부 의존 |
| 2D 패턴 기반 분리 의상·한복/도포 제작, 몸-옷 단일 메시 관통 해결, 자연스러운 천 프롭 메시 생성 | **AC9 Cloth Sim** | 표준 `.glb` 출력 후 FormFrame으로 인계 |
| 2~3겹 다층 의상의 고속 액션 무관통 시뮬레이션 (PV / 시네마틱 / Unity VAT 캐시) | **NeDO** | 프레임 정점 시퀀스 출력, 독립 렌더/VAT 변환 |

---

## 1. AC9 Cloth Sim (2D 패턴 ↔ 3D 의상 제작 · 드레이핑)

- **출처·문서**: `https://github.com/openfashion-labs/ac9_cloth_sim` · [공식 문서](https://openfashion-labs.github.io/ac9_cloth_sim/ja/)
- **라이선스**: **GPL-3.0-or-later** (무료·상업 사용 가능, 애드온 코드 수정·재배포 시 GPL 공개 의무 / 동봉 아바타 `CC0 1.0` / Newton 패치 `Apache-2.0`)
- **환경 요구**: Windows 64-bit / Blender 5.2 / NVIDIA GeForce RTX 20·30·40·50 시리즈 (현재 α 버전)
- **사전 체크 & 폴백**:
  1. 호출 전 로컬에 **Blender 5.2**와 **`ac9_cloth_sim` 애드온**이 실제 설치되어 있는지 먼저 확인한다.
  2. 미설치 상태라면 임의로 설치하려 들지 말고 **FormFrame 내장 방식(`make-model`/`retopo`/`assemble`/`cloth_sway`)으로 폴백**하거나 사용자에게 설치 필요성을 안내한다.
- **FormFrame 핸드오프**:
  - AC9에서 몸통과 분리된 의상 `.glb`를 출력한 뒤, FormFrame 표준 파이프라인 **`retopo` → `assemble`(`weight_transfer`) → `rig` → `bake-maps` → `shot`**으로 바로 연계한다.

---

## 2. NeDO — Neural Deformable Optimizer (고속 다층 무관통 천 시뮬)

- **출처·문서**: `https://github.com/zhojyu/nedo` · [프로젝트 페이지](https://zhoujingyu.com/nedo/)
- **라이선스**: **Apache-2.0** (코드 및 사전학습 체크포인트 상업 사용 가능; 별도 다운로드하는 예제 에셋 및 외부 학술 데이터셋은 원출처 라이선스 별도 확인 권장)
- **환경 요구**: Linux(또는 Windows WSL2) + NVIDIA GPU (CUDA 12). 현재 공개 저장소는 추론(`infer.py`, `render.py`)과 사전학습 체크포인트(`checkpoints/2026-12-05.pt`) 중심의 간소화 구현이며 학습 코드는 미포함.
- **사전 체크 & 폴백**:
  1. 호출 전 로컬에 **Linux/WSL2 환경**과 **`nedo` 저장소·체크포인트 파일**이 존재하는지 먼저 확인한다.
  2. 미설치 상태라면 임의로 WSL·Conda·PyTorch 등을 설치하지 말고 **FormFrame 내장 방식(`cloth_sway`/`bake_physics`)으로 폴백**하거나 사용자에게 설치 필요성을 안내한다.
- **FormFrame 핸드오프 & 현재 경계**:
  - NeDO 출력은 프레임별 정점 변형 시퀀스이므로 독립 렌더(`render.py`) 또는 외부 Unity VAT(Vertex Animation Texture) 변환에 활용한다.
  - 현재 FormFrame `shot`은 본 키프레임 + `morph_keys` 기반이며 범용 정점 캐시 스트림 입력은 미지원이므로, FormFrame 직접 렌더가 필요하면 정점 캐시 입력 지원 여부를 먼저 확인한다.

---

## 절대 금지 규칙
1. **사용자 승인 없이 Blender, Conda, PyTorch, CUDA, WSL 등 대용량 외부 런타임을 자동 설치하지 않는다.**
2. **FormFrame 코어의 0-dependency 원칙을 깨지 않는다.** 외부 도구 관련 의존성이나 전용 블로트를 Rust 코어 바이너리/기본 스키마에 강제 편입하지 않는다.
