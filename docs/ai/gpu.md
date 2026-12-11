# FormFrame Domain Guide: GPU 렌더링

> CLI 드릴다운: `formframe tool describe --op shot --fields renderer,passes,material_overrides --json` | [lookdev](lookdev.md)

`shot`을 GPU로 그릴지 CPU로 그릴지, 그리고 폴백이 어떻게 일어나는지 다룬다.

## 핵심 원칙
- 기본은 `auto`(GPU 우선, 안 되면 CPU)다. 대부분은 그대로 두면 된다.
- 렌더러는 `--renderer`, `FORMFRAME_RENDERER`, `shot.renderer` 순으로 좁혀 지정한다(샷 값이 그 샷에 적용).
- 골든 이미지나 CI처럼 비트 단위로 같아야 할 때만 `"renderer":"cpu"`로 고정하면 좋다. GPU 지원이 같은 픽셀을 뜻하지는 않는다.
- 결과의 `renderer`(실제 사용), `renderer_fallback`(폴백 이유), `gpu_device`를 보면 무슨 일이 있었는지 알 수 있다.

## 렌더러별 동작 (엔진 제약)
- `auto`: OpenGL 3.3+ GPU를 먼저 탐색한다. probe 실패, 작업 크기가 GPU 최대 텍스처 초과, `zebra`/`curvature` 진단 패스, 다른 `shot`이 GPU 사용 중이면 CPU로 가고 `renderer_fallback`에 이유가 남는다.
- GPU 작업자는 프로세스당 하나라 동시 `shot`은 한 번에 하나만 GPU를 쓴다. 여러 프레임 샷(`png_seq`, 영상)과 `720p+`·`atmosphere`·`terrain`·`instances`·`vfx_particles` 같은 무거운 스틸은 최대 `FORMFRAME_GPU_WAIT_S`(기본 60초) 기다리다 CPU로 간다. 작은 스틸은 기다리지 않고 바로 CPU로 간다.
- `custom_shader`나 동적 shell 액터는 CPU로 그릴 수 없어서 시간 제한 없이 GPU를 기다린다.
- `gpu`: GPU가 빌 때까지 기다려 렌더한다. probe 실패나 최대 텍스처 초과는 오류다. `zebra`/`curvature`는 GPU 지정이어도 CPU로 간다.
- `cpu`: VRAM 0B. 1스레드와 멀티스레드 사이 비트 결정론을 목표로 한다.
- `material_overrides[].custom_shader`는 GPU 전용이다. GPU를 못 쓰면 폴백 없이 오류다.
- `shell` op는 `auto` GPU 실패 시 CPU로 가지만 `renderer_fallback`은 안 남긴다. 실제 `result.renderer`를 보면 된다.

## 플랫폼과 리소스
헤드리스 OpenGL 3.3 Core가 필요하다. Windows는 WGL, Linux는 EGL을 동적 로드한다. 다른 OS는 스텁이라 `auto`가 CPU로 간다.

| 옵션 | 의미 |
|---|---|
| `--renders N\|auto` | 동시 렌더 수(기본은 스레드 수) |
| `--threads N\|auto` | 작업 스레드 수(`auto`=전체 코어, 최대 256) |
| `--cpu-pct N` | CPU 예산 10~100(Windows 기본 80) |
| `--mem-mb N` | 작업 메모리 예산 256~65536 MiB |

## GPU와 CPU 지원 차이
| 기능 | GPU | CPU |
|---|---|---|
| PBR, glTF 텍스처, 톤매핑·렌즈 후처리, `cine_*`, 대기·구름·지형, `ribbon_trails`·`vfx_particles`·`sub_emitters`, 1인칭 카메라 | 지원 | 지원 |
| `instances` | 하드웨어 인스턴싱 | CPU 경로 |
| `shell` 텍스처링 | 진단 및 동적 shell 액터 | 진단 폴백만(동적 shell 액터는 GPU 필요) |
| `custom_shader` | GLSL 프래그먼트 셰이더 | 미지원(오류) |
| 진단 `zebra` / `curvature` | CPU로 라우팅 | 지원 |

## 예시
```json
{"op":"shot","model":"hero.glb","output":"cpu.png","renderer":"cpu"}
```
