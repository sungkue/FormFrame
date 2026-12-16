# FormFrame

[English](README.md) · [예제](examples/) · [기술 참조](docs/REFERENCE.ko.md) · [2.5D 안개](docs/FLUID_25D.md)

3D 모델링, 리깅, 애니메이션, 물리 시뮬레이션부터 렌더링, VFX, 모션그래픽, 음향과 영상 편집까지 지원하는 Rust CLI입니다. Windows x64, macOS, Linux에서 실행됩니다.

![원본 동작과 렌더링한 캐릭터 비교](docs/showcase-mocap-compare.gif)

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

[구조](docs/ARCHITECTURE.md) · [기여](CONTRIBUTING.md) · [AGPL-3.0 이상](LICENSE) · [상업용 라이선스](LICENSE-COMMERCIAL.md) · [서드파티 고지](THIRD_PARTY_NOTICES.md)
