# FormFrame

[English](README.md) · [예제](examples/) · [기술 참조](docs/REFERENCE.ko.md) · [2.5D 안개](docs/FLUID_25D.md)

3D 모델링, 리깅, 애니메이션, 물리 시뮬레이션부터 렌더링, VFX, 모션그래픽, 음향과 영상 편집까지 지원하는 Rust CLI입니다. Windows x64, macOS, Linux에서 실행됩니다.

![원본 동작과 렌더링한 캐릭터 비교](docs/showcase-mocap-compare.gif)

## 무료 Core와 유료 Pro

**실사화 ON, 지형 생성, 모델 반복 배치와 캐릭터 동선 설정은 무료입니다.** 정적 GLB에 카메라 움직임을 적용할 수 있습니다. [Path 런타임과 지원 장치](docs/GUIDE.md)를 먼저 확인하세요. 아래는 현재 소스 기준이며 이전 릴리스와 다를 수 있습니다.

| 작업 | 무료 Core | 추가 권한이 필요한 Pro |
|---|---|---|
| 천체 | 비행 경로, 조명, 셰이더 | **Cosmos** · 천체 간 중력 계산, 블랙홀 렌즈 효과, 행성 고리 |
| 물리 | 입자, 2D 유체, [2.5D 바닥 안개·연기](docs/FLUID_25D.md), 흔들림 | **Terra FSI** · 물체와 수면의 상호작용, 부력, 파동 |
| 숏폼 | 카메라, 동작, 조명과 편집 기능 | **Shortform** · AI용 제작 가이드 4편. 가이드가 포함된 빌드 필요 |

Pro는 별도 실행 파일과 모듈별 권한이 필요합니다. [공급 및 가격 문의](mailto:skue1004@gmail.com?subject=FormFrame%20Pro) · [엔진 상업 라이선스](LICENSE-COMMERCIAL.md)

## 설치

AI에게 **“이 저장소에서 폼프레임 설치해줘”**라고 요청하세요. Rust 2024를 지원하는 환경에서 저장소 루트 기준으로 실행합니다.

```sh
cargo install --path . --offline --locked
formframe tool index --json
```

Cargo의 실행 파일 폴더를 PATH에 추가하세요. 영상·음향 처리에는 FFmpeg와 ffprobe 5.1 이상이 필요합니다. 이전 [배포본](https://github.com/sungkue/FormFrame/releases)은 명령이 다를 수 있으니 해당 태그의 문서를 확인하세요.

## AI 연동 권장

```sh
formframe init
```

**설치하는 AI는** 독립 실행 요청이 없으면 이 단계까지 진행합니다. 명령은 지침만 출력합니다. 권한 범위에서 현재 프로젝트의 AI 지침 파일에 기존 내용을 보존하며 한 번만 추가하세요. 같은 안내가 있으면 생략하고, 지원되는 위치가 없으면 연동이 보류됐다고 알려주세요.

## 사용

AI에게 “내 GLB 모델을 한 바퀴 돌려 보여주고 화면 밖으로 잘리는지 확인해줘”라고 요청해 보세요. [CLI 사용법](docs/GUIDE.md)은 `formframe guide`로도 볼 수 있습니다.

`formframe tool index --json`에서 연산자와 패싯, 프리셋 종류를 확인하세요. `FORMFRAME_PRESETS_DIR`에 [JSON 팩](docs/ARCHITECTURE.md#extension-boundaries) 폴더를 지정하면 다시 빌드하지 않고 룩과 재질을 추가할 수 있습니다.

[구조](docs/ARCHITECTURE.md) · [기여](CONTRIBUTING.md) · [AGPL-3.0 이상](LICENSE) · [상업용 라이선스](LICENSE-COMMERCIAL.md) · [서드파티 고지](THIRD_PARTY_NOTICES.md)
