# FormFrame Optional External Guide: `external-cloth` (AC9 / NeDO)

선택 사항인 외부 의상·천 시뮬레이터 안내다. FormFrame 코어에는 외부 의존성이 없고, 필요할 때만 꺼내 쓴다.

## 핵심 원칙
- 일반 의상 흔들림, 스커트·소매 보조 물리는 내장 기능(`shot`의 `cloth_sway`/`spring_chains`, `clip-edit`의 `bake_physics`)으로 충분한 경우가 대부분이다. 결정적이고 크로스플랫폼이라 기본으로 삼으면 좋다.
- 외부 도구는 내장으로 풀기 어려운 요구(2D 패턴 재단 분리, 다층 고속 액션 무관통 시뮬)가 있을 때 고른다.
- 외부 도구가 로컬에 없으면 내장 방식으로 돌아가거나 사용자에게 설치가 필요하다고 알린다. Blender, Conda, PyTorch, CUDA, WSL 같은 큰 런타임은 사용자 승인 없이 설치하지 않는다.
- 외부 도구 의존성을 코어 바이너리나 기본 스키마에 넣지 않는다.

## 선택 표
| 요구 | 수단 |
|---|---|
| 일반 의상 흔들림, 게임용 본 키프레임 베이크 | 내장(`cloth_sway`, `spring_chains`, `bake_physics`) |
| 2D 패턴 기반 분리 의상(한복·도포), 몸-옷 관통 해결, 천 프롭 | AC9 Cloth Sim |
| 2~3겹 다층 의상의 고속 액션 무관통 시뮬(PV·시네마틱·Unity VAT) | NeDO |

## AC9 Cloth Sim
- 출처: `https://github.com/openfashion-labs/ac9_cloth_sim`, [문서](https://openfashion-labs.github.io/ac9_cloth_sim/ja/)
- 라이선스: GPL-3.0-or-later(애드온 수정·재배포 시 공개 의무)
- 환경: Windows 64-bit, Blender 5.2, NVIDIA RTX 20~50 시리즈(현재 α)
- 쓰기 전에 Blender 5.2와 `ac9_cloth_sim` 애드온이 설치돼 있는지 본다. 없으면 내장 방식(`forma`/`retopo`/`assemble`/`cloth_sway`)이 무난하다.
- 몸통과 분리된 의상 `.glb`를 받으면 `retopo` → `assemble`(`weight_transfer`) → `rig` → `bake-maps` → `shot` 순으로 이어 가는 경우가 많다.

## NeDO (Neural Deformable Optimizer)
- 출처: `https://github.com/zhojyu/nedo`, [프로젝트 페이지](https://zhoujingyu.com/nedo/)
- 라이선스: Apache-2.0(예제 에셋·학술 데이터셋은 원출처 라이선스 별도)
- 환경: Linux 또는 Windows WSL2 + NVIDIA GPU(CUDA 12). 공개 저장소는 추론(`infer.py`, `render.py`)과 체크포인트(`checkpoints/2026-12-05.pt`) 중심이고 학습 코드는 없다.
- 쓰기 전에 Linux/WSL2 환경과 저장소·체크포인트가 있는지 본다. 없으면 `cloth_sway`/`bake_physics`가 무난하다.
- 출력은 프레임별 정점 시퀀스라 자체 `render.py`나 외부 Unity VAT 변환에 쓴다.
- 엔진 제약: `shot`은 본 키프레임과 `morph_keys` 기반이고 범용 정점 캐시 입력은 지원하지 않는다.
