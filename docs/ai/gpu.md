# GPU 렌더러 선택

CPU와 GPU 경로의 처리 순서·차이·고정 한도: [CONTRACT.md](CONTRACT.md) 4절.

## 렌더러 결정 (`shot`)

`shot.renderer`가 있으면 그것, 없으면 CLI `--renderer` / `FORMFRAME_RENDERER`(기본 `auto`).

| 조건 | `auto` | `gpu` | `cpu` |
|---|---|---|---|
| 그릴 패스가 없음(`passes: []`) | CPU | CPU | CPU |
| `zebra`·`curvature` 패스 | CPU, `renderer_fallback` = `diagnostic passes (zebra/curvature) routed to deterministic CPU path` | CPU, 같은 이유 | CPU |
| `custom_shader` 또는 shell 액터 | GPU lease를 시간 제한 없이 기다린다 | GPU lease를 기다린다 | `custom_shader`면 오류 `custom_shader requires GPU renderer ...`, shell 액터면 `renderer_fallback` = `dynamic shell rendering requires GPU renderer (--renderer gpu\|auto)` |
| 시퀀스·영상, 1280×720 이상, `atmosphere`, `terrain`, `instances`, `vfx_particles` | GPU lease를 `FORMFRAME_GPU_WAIT_S`초(기본 60)까지 기다리고, 못 잡으면 CPU(`GPU busy for N s`) | 기다린다 | CPU |
| 그 밖의 스틸 | lease를 바로 못 잡으면 CPU(`GPU busy with another shot`) | 기다린다 | CPU |
| GPU probe 실패 | CPU, `renderer_fallback` = probe 오류 문자열 | 오류 `GPU renderer unavailable: ...` | CPU |
| 렌더 크기 > GPU 최대 텍스처 크기 | CPU, `render size WxH exceeds GPU max texture size N` | 같은 문장으로 오류 | CPU |

결정이 CPU이면 모드와 무관하게 `custom_shader`는 오류이고, shell 액터는 `renderer_fallback`에 위 shell 문장이 덧붙는다.

## 플랫폼

OpenGL 3.3 Core 헤드리스 컨텍스트를 동적 로드한다: Windows WGL(`opengl32.dll`), Linux EGL. 그 밖의 OS는 GPU 스텁이라 `auto`는 CPU가 된다.

## 결과 키

`result.renderer`(실제 `gpu`/`cpu`), GPU일 때 `result.gpu_device` = `"<renderer> (<GL version>)"`, 폴백 이유가 있을 때 `result.renderer_fallback`, `metrics.gpu_dedicated_sample_peak_bytes`(전용 GPU 메모리 샘플 최고치, 카운터가 없으면 `null`).
