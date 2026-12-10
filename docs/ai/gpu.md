# FormFrame Domain Guide: GPU 렌더링

> **CLI 드릴다운**: `formframe tool domain lookdev --json` | `formframe tool describe --op shot --fields renderer,passes,material_overrides --json` | [lookdev](lookdev.md)

## 렌더러 선택과 폴백

`shot.renderer`를 생략하면 기본값은 `auto`다. CLI `--renderer auto|gpu|cpu` 또는 환경변수 `FORMFRAME_RENDERER`로 기본값을 지정할 수 있고, `shot.renderer`는 해당 샷에 적용된다. `--auto-start`는 `--renderer`를 명시한 경우에만 데몬에 전달한다. 데몬의 기본값도 `auto`다.

- `auto`: OpenGL 3.3+ GPU를 먼저 탐색한다. probe 실패·미지원 플랫폼, 렌더 작업 크기가 GPU 최대 텍스처 크기 초과, `zebra`/`curvature` 진단 패스 요청, 다른 `shot`이 GPU를 쓰는 중(`"GPU busy with another shot"` 또는 `"GPU busy for {N} s"`)일 때 CPU로 라우팅하고 `result.renderer_fallback`에 이유를 기록한다. GPU 작업자는 프로세스당 하나라서 동시 `shot`(배치 `max_parallel`, 데몬 `--renders`)은 한 번에 하나만 GPU를 쓴다. 여러 프레임을 그리는 샷(`png_seq`, 영상)과 `720p+`·`atmosphere`·`terrain`·`instances`·`vfx_particles` 무거운 스틸은 `auto`에서도 최대 `FORMFRAME_GPU_WAIT_S`(기본 `60`초) 동안 GPU가 빌 때까지 기다린 뒤 초과 시 CPU로 폴백한다. 소형 일반 스틸만 기다리지 않고 즉시 CPU로 가므로, 동시 실행에서 스틸의 `auto` 렌더러 선택은 타이밍에 따라 달라진다. `custom_shader`나 동적 shell 액터처럼 CPU로 그릴 수 없는 샷은 시간 제한 없이 GPU가 빌 때까지 기다린다. GPU를 쓸 수 없는 동적 shell 액터는 shell 렌더에 GPU가 필요하다는 이유도 기록한다.
- `gpu`: GPU가 비어 있지 않으면 기다린 뒤 렌더한다. GPU probe 실패 또는 최대 텍스처 크기 초과 시 오류다. 단, `zebra`/`curvature`는 GPU 지정이어도 결정론적 CPU 경로로 라우팅한다.
- `cpu`: CPU 경로, VRAM 0B. 골든 이미지와 CI의 비트 단위 재현에는 명시적으로 `"renderer":"cpu"`를 사용한다. CPU 렌더는 1스레드와 멀티스레드 간 비트 결정론을 목표로 한다.
- `material_overrides[].custom_shader`는 GPU 전용이다. `auto`에서 GPU를 사용할 수 없거나 진단 패스로 CPU에 라우팅되면 폴백 렌더 대신 오류다.
- `shell` op는 별도로 `auto` GPU 실패 시 CPU 폴백하지만 `renderer_fallback`은 출력하지 않는다. 실제 `result.renderer`를 확인한다.

`shot` 결과의 `renderer`는 실제 사용한 `gpu` 또는 `cpu`, `gpu_device`는 GPU 사용 시 장치와 OpenGL 버전, `renderer_fallback`은 폴백 이유가 있을 때의 문자열이다. `metrics.gpu_dedicated_sample_peak_bytes`는 수집 가능한 전용 GPU 메모리 사용량의 샘플 최고치이며 카운터를 얻지 못하면 `null`이다. `metrics.warnings`에도 카운터 부재가 기록될 수 있다.

## 플랫폼과 리소스

헤드리스 OpenGL 3.3 Core 컨텍스트가 필요하다. Windows는 WGL(`src/gpu/wgl.rs`, `opengl32.dll`), Linux는 EGL(`src/gpu/egl.rs`, `libEGL`과 `libGL` 또는 `libOpenGL`)을 동적 로드한다. 다른 OS는 스텁(`src/gpu/stub.rs`)이므로 `auto`는 CPU로 폴백한다. 외부 crate 없이 플랫폼 OpenGL 라이브러리를 사용한다.

| 옵션 | 의미 |
|---|---|
| `--renders N\|auto` | 동시 렌더 수; 기본은 선택된 스레드 수 |
| `--threads N\|auto` | 작업 스레드 수; `auto`는 전체 코어, 최대 256 |
| `--cpu-pct N` | CPU 예산, 10~100; Windows 기본 80. `--standalone`이 공용 상한 풀에 들어가지 못하면 자기 프로세스에만 상한을 걸고 `metrics.warnings`에 남긴다 |
| `--mem-mb N` | 작업 메모리 예산, 256~65536 MiB; 내부 최소 예산 적용 |

## GPU 가속과 CPU 경로

지원은 동일한 픽셀 결과를 뜻하지 않는다. 비트 비교는 CPU로 고정한다. `metrics.visual_readability`(대비·VFX 가림·하이라이트 클리핑)도 실제로 그린 GPU/CPU 출력에서 계산하므로 렌더러에 따라 값이 다르다. QA 임계값이나 골든 비교에는 `"renderer":"cpu"`를 쓴다.

| 기능 | GPU | CPU |
|---|---|---|
| PBR, glTF JPEG/PNG 텍스처, `REPEAT`/`CLAMP_TO_EDGE`/`MIRRORED_REPEAT`, sRGB→Linear, `MASK`/`BLEND`/`doubleSided` | 지원 | 지원 |
| `cine_*`, Hable/AgX 톤 매핑과 렌즈 후처리 | 지원 | 지원 |
| 대기·볼류메트릭 구름, 절차적 지형 | 지원 | 지원 |
| `instances` | `glDrawElementsInstanced` 하드웨어 인스턴싱 | CPU 렌더 경로 |
| `shell` 텍스처링 | GPU 진단 및 동적 shell 액터 렌더 | `shell` op 진단 폴백; 동적 shell 액터 렌더는 GPU 필요 |
| `material_overrides[].custom_shader` | GLSL 프래그먼트 셰이더 | 미지원, 오류. 라이브러리 `noise::GLSL`은 GLSL 330 스니펫 |
| `ribbon_trails`, `vfx_particles`, `sub_emitters` | 지원 | 지원 |
| 1인칭 `camera_mode:"first_person"`, `camera.cull_self_head`, `show_fp_camera` 기즈모 | 지원 | 지원 |
| 진단 `zebra` / `curvature` | CPU로 라우팅 | 지원 |

## 빠른 예시

각 JSON은 서로 다른 출력 경로를 사용한다. `model`은 실제 GLB 경로로 바꾼다.

```json
{"op":"shot","model":"hero.glb","output":"auto.png"}
```

```json
{"op":"shot","model":"hero.glb","output":"cpu.png","renderer":"cpu"}
```

```json
{"op":"shot","model":"hero.glb","output":"gpu.png","renderer":"gpu"}
```

결과의 관련 필드 예시(장치명·폴백 이유는 환경에 따라 다름):

```json
{"result":{"renderer":"cpu","renderer_fallback":"OpenGL 3.3 Core WGL context creation failed"},"metrics":{"gpu_dedicated_sample_peak_bytes":null}}
```
