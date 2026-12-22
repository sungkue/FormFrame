# FormFrame CLI

## 선택 조회

명령 앞에 `formframe`을 붙인다. 설치본에 따라 보조 명령이 다르다. 지원 여부가 불분명하면 `tool --help`를 확인한다.

- 입력 이름만 `tool index --op shot --fields camera --json`, 결과 이름 포함 `tool index --op shot --with-result --json`. 구버전에서는 `tool describe --op shot --fields camera.fov_deg --json`으로 타입·단위를 함께 확인한다.
- 분야별 요약은 `tool domain motion --json`, 옵션은 `tool controls --op shot --fields direct.physics,lens --json`, 예시는 `tool template list --json`, 프리셋은 `tool preset [family] [name] --json`. 전체 스키마는 `formframe schema`, 단일 작업은 `formframe <op> --schema`.
- 반복 요청은 `stream --help`, 샷 측정은 `tool facts FILE [table [first:last [id]]] --json`, 비트 검사는 `tool beat-review JOB.json --json`, 효과 비교는 `tool vfx-review BASE EFFECT --json`. 셰이더 선언은 `tool shader-prelude [screen]`.
- GPU 재질 텍스처는 밉맵과 삼선형 필터를 쓰고 지원 기기에서는 이방성 필터를 최대 8배로 적용한다. 데이터 표에서 원본 픽셀이 필요하면 사용자 셰이더에 `texelFetch`와 레벨 0을 지정한다.
- GPU 불투명 `custom_shader`에서 요철을 계산하면 `shade_custom()` 안에 `ff_out_normal = n;`을 넣어 `ff_lit`에 넘긴 월드 공간 법선 `n`을 반사와 간접광에도 전달한다. 생략하거나 영벡터를 쓰면 메시 법선을 유지한다. `"passes":["rgb","normal"]`로 확인한다.

- GPU PBR에서 젖은 수평 도로·거울은 `"planar_reflection":{"y":0.001,"scale":0.8}`을 쓴다. y는 표면의 월드 높이(m), scale은 출력 가로·세로 대비 반사 해상도다. 한 수평면의 불투명 표준 PBR 메시가 반사를 받는다. 기본 거칠기 한계는 0.65이고 반사 카메라는 불투명 물체와 배경만 그린다. 투명 효과와 수직 벽은 반사면으로 쓰지 않는다. 젖은 도로를 걸을 때는 같은 객체에 `"antialias":true`를 넣어 표면의 반짝임을 줄이고 `"stretch":1`로 반사광을 세로로 퍼뜨린다. 기본값은 각각 false와 0이다. stretch는 0~4이고 값이 커질수록 길어지며 반사 샘플링 비용이 추가된다.
- GPU PBR에서 `"hdri":{"path":"dusk.hdr","rotation_deg":112.3,"intensity":0.155,"background_intensity":1}`은 Radiance RGBE 파노라마로 환경광과 반사, 배경을 만든다. `-Y +X` 방향, 최대 8192×4096, 일반 또는 스캔라인 RLE 파일을 사용한다. atmosphere와 함께 쓸 수 없다. 기존 배경을 유지하려면 hdri 안에 `"background":false`를 지정한다. 배경 앞에 별도 하늘 메시가 있으면 HDRI 배경이 가려진다.
- `"fog":{"mode":"exp2","color":[129,130,153],"density":0.017}`은 가까운 물체를 선명하게 유지하면서 멀어질수록 안개를 짙게 만든다. density는 1/m 단위다. 안개가 시작되는 거리와 최대 계산 거리를 제한하려면 start와 end를 미터로 지정한다. mode를 생략하면 기존 ramp 방식이므로 start와 end가 둘 다 필요하다.
- GPU에서 `"point_lights":[{"pos":[0,3,-4],"color":[1,0.59,0.24],"intensity":6,"glow":{"radius":1.35,"intensity":0.51}}]`은 가로등 위치에 빛 번짐을 더한다. radius는 미터 단위다. glow.intensity는 주변을 비추는 광량과 독립적이며 불투명한 물체 뒤에서는 광채가 가려진다. 광원마다 별도로 지정하고, 화면의 밝은 부분 전체를 번지게 하려면 bloom을 사용한다.
- 한 장면의 배우·소품 타임라인을 유지한 채 카메라만 전환하려면 `camera_keys`에 `"curve": "step"`(하드 컷)과 `"ease_in_out"`(이동)을 함께 쓴다(`formframe tool template camera_cuts --json`). `coverage.cuts`는 두 배우 시선축 전용이며, `framing-qa`의 `cuts`는 구도 검사 경계만 표시한다. 별도 `shot`을 이을 때 `state_out`/`initial_state`/`actors[].inherit_state`는 루트 위치·방향, 클립 시각, 트리거, 미지정 조명·재질만 넘기며 전신 관절 포즈나 6-DOF/천 물리 상태는 복원하지 않는다.
- `character_contacts`가 켜진 클립에서 손목이 움직인 원인은 `result.acting.contacts.wrist_adjustments`에서 확인하고, 원래 손 자세를 유지하려면 `"preserve_hands": true` 또는 `["R"]`을 지정한다. `character_contacts=false` 또는 `contact_role="ignore"`로 검사에서 빠진 배우·노드는 `result.contact_scope`에 사유와 함께 표시된다. 별도 세트 GLB의 특정 노드와 배우 관통을 GLB 병합 없이 점검하려면 `score`의 `mesh_penetration.external`에 `model`과 `nodes`를 지정한다.

## CLI

- 실행: `'<JSON>' | formframe submit [--auto-start] [--json] -`, `formframe <op> [플래그] JOB.json`. `--dry-run`은 실행 없이 계획(`status: "planned"`, `cost`)을 돌려준다.
- 모든 작업에서 `formframe submit --dry-run --json job.json`으로 `result.recommendations.speed`와 `result.recommendations.quality`를 비교한다. 모델·재질의 샘플 수, 렌더링 정밀도, 음향·인코딩 설정 등 작업에 맞는 값만 제안한다. 조정할 값이 없으면 두 변경안은 비어 있고 `reason`이 표시된다. 장비와 입력에 따라 효과가 달라진다.
- `submit`, 작업명 직접 호출, `stream`에서 `--prefer speed` 또는 `--prefer quality`를 지정한다. 배치는 `result.actions[].steps[].recommendations`에서 단계별 추천을 확인한다. `--scope preview`는 shot 전용이다.
- 24fps 영상은 shot에 `"render_profile":"cinematic","fps":24,"applied":true`를 지정한다. 재생 시간축은 fps가 정한다. 프로필은 high와 clarity를 기본으로 하며 `--prefer quality`에서도 SSAA 1배를 유지한다. 직접 지정한 SSAA 2배와 clarity false를 지원한다. GPU 1배는 방향성 경계 보정을 사용하며 프레임 이력을 합성하지 않는다. GPU의 광택·간접광 보정과 정적 구름 재사용, 반사 시야 밖 메시 제외가 적용된다. 연속 측광은 `"auto":{"camera":false,"stage":false,"exposure":"temporal"}`로 요청하고 수동 노출과 함께 쓰지 않는다.
- cinematic RGB 동영상의 `result.frame_pacing`은 인코더로 전달한 연속 프레임 사이의 간격이다. 첫 프레임 준비 시간과 인코더 종료 시간은 제외한다. `over_budget_fraction`은 fps에서 계산한 기준을 넘긴 비율이다. 실시간 화면 표시 속도를 보장하지 않는다. `"gpu_profile":true`를 지정하면 GPU 작업에서 `result.gpu_profile.passes`에 그룹별 samples, mean_ms, max_ms를 기록한다. unread와 skipped는 회수하지 못한 쿼리와 생략한 쿼리 수다.
- RGB 패스가 있는 PBR 모델·배우·인스턴스·메시 시퀀스에 셀/수묵 램프가 없으면 `--prefer quality`가 `clarity: true`를 제안한다. 최종 SSAA와 주변 밝기에 맞춰 선명도를 조절하며, 프리셋에서 물려받은 그레인·색수차·모션 블러·렌즈 왜곡·가장자리 흐림·광원 번짐·블랙 리프트를 억제한다. 직접 지정한 값은 유지한다. `--override clarity=false`로 끄거나 `sharpen: false`로 선명도 필터만 끈다. `applied: true`로 적용 결과를 확인한다.
- 미리보기는 `formframe submit --prefer speed --scope preview shot.json`으로 검수한 뒤 출력 경로를 바꿔 `formframe submit --prefer quality shot.json`으로 최종 렌더한다. `--prefer`를 생략하면 기존 설정을 사용한다. `--override`로 지정한 값은 추천보다 우선한다.
- 두 추천안은 SSAA와 활성화된 그림자·평면 반사의 해상도를 조절한다. 속도 우선은 모델 텍스처를 최대 1024px로 제안하고 더 작은 기존 설정을 유지한다. MP4에서 강제된 `libx264`를 `h264` 자동 선택으로 바꿔 하드웨어를 먼저 확인한다. 오디오가 없으면 `legacy` 인코딩을 제안한다. 품질 우선은 MP4에 `quality` 인코딩을 사용한다. 예를 들어 소프트웨어 인코더를 고정하려면 `--override codec=libx264`를 추가한다. 추천은 실제 장비에서 속도를 측정한 결과가 아니다.
- 요청은 JSON이나 잡 스크립트(Python 비슷한 문법, 관례 `.ff`) 어느 쪽으로도 쓴다. 첫 비공백 바이트가 `{`면 JSON이고, 스크립트는 같은 JSON 요청으로 평가된다. `formframe tool script JOB [--script]`가 둘 사이를 바꾼다. 스크립트 예시는 `formframe tool template shot --minimal --script`로 조회한다.
- `submit`, `--standalone`, `stream`은 같은 데몬에서 병렬 처리한다. 데몬이 없으면 첫 작업을 보낼 때 자동으로 시작한다. `--no-daemon`이나 `FORMFRAME_NO_DAEMON=1`을 지정하면 데몬 없이 현재 프로세스에서 실행하며, 이때 `job-status`·`job-wait`·`job-cancel`은 쓸 수 없다. `--auto-start`는 호환용이며 `--pipe`와 `FORMFRAME_PIPE`로 서버가 분리되지 않는다.
- `--standalone`은 비동기 제출 시 그 작업의 완료를 기다린다. `stream`은 저장한 입력과 이전 응답을 각 클라이언트에서 관리한다. 줄 안의 독립 작업은 병렬로 보내고 결과는 입력 순서로 반환한다. 한 줄은 최대 4 MiB다. 저장 입력과 직전 결과는 클라이언트 메모리 예산에 맞춰 보관한다. `retained_count`는 다시 조회할 수 있는 행 수이며 `retained`는 모든 행의 보관 여부다. 입력을 닫으면 해당 스트림에서 제출한 비동기 작업만 기다린다.
- `metrics.server_pid`로 공용 데몬을 확인한다. 클라이언트가 종료돼도 데몬과 캐시는 유지된다. 여러 AI가 같은 출력 파일을 지정하지 않도록 경로를 구분한다.
- 캐시 기본 상한은 물리 RAM의 25%다. FORMFRAME_CACHE_MB로 직접 설정할 수 있다. 시간 만료는 기본으로 꺼져 있으며 FORMFRAME_CACHE_TTL_S에 초 단위로 지정할 수 있다. 파일 변경 검사와 용량 제한은 계속 적용한다.
- 자원(`--standalone`, `--auto-start`, `--no-daemon`, `stream`, `serve`에서 지정 가능하며 데몬 한도는 시작 시 결정된다. `stream --threads`는 해당 클라이언트의 동시 전송 수도 제한한다): `--threads N|auto`(기본 `floor(cores×3/4)`를 1..256으로, `--cpu-pct`만 주면 `floor(cores×pct/100)`을 1..256으로, `auto` = 코어 수 1..256), `--renders N|auto`(기본 = 스레드 수), `--cpu-pct N`(10..100, Windows 기본 80. CPU 사용률 상한은 Windows에서만 적용되고, macOS·Linux에서는 기본 스레드 수만 정하며 작업마다 경고를 남긴다. 그곳에서는 `--threads`로 제한한다), `--mem-mb N`(최소 256 MiB), `--pin`/`--no-pin`.
- `--renderer auto|gpu|cpu`(기본 `auto`), `--compact`(`compact: true`), `--json`(CLI 오류를 stdout으로).
- `shot` 도구: `--explore a[=v1:v2..][,b..]`(= `formframe explore AXES JOB.json`, 축 값의 조합마다 셀 하나를 렌더한 시트. 값을 안 주면 축마다 현재 값 근처 3값), `--allow codes`(probe 코드 면제, 코드 이름은 `shot.probe_thresholds`), `--scope NAME`(출력 `<stem>.NAME.<ext>`), `--override f.json,k=v`, `--out-patch P`, `--pick-cell N`(마지막 스윕의 N번 셀 패치를 P로, 렌더 없음), `--final`(기존 출력 교체).
- `--override trajectory_out=run2.json`처럼 새로 지정한 상대 경로는 명령을 실행한 폴더를 기준으로 한다. `--dry-run`은 요청한 궤적 파일을 만들 수 있다. 본 실행은 내용이 완전히 일치하는 궤적만 재사용하고 `trajectory_reused: true`를 반환한다. 동기식 `shot`은 `passes: []`로 궤적·충돌 기록만 저장할 때도 `--final`로 기존 기록을 교체할 수 있다. `--dry-run`에서는 파일을 교체하지 않는다.
- `--final`이나 `--out-patch`로 작업 JSON, 입력 모델, `--override` 설정 파일을 덮어쓸 수 없다. 패치 파일도 다른 출력과 경로를 분리한다.
- 환경변수(값·기본은 `formframe --help`): `FORMFRAME_THREADS`, `_RENDERS`, `_CPU_PCT`, `_MEM_MB`, `_RENDERER`, `_PIPE`, `_NO_DAEMON`, `_PIN`, `_NO_PIN`, `_CACHE_TTL_S`(모델·GPU 유휴 캐시 해제 초, 기본 0), `_CACHE_MB`(데몬 캐시 예산 MiB), `_LIGHT_FRAMES`(이 프레임 수 이하 요청은 가벼운 요청, 기본 1), `_GPU_WAIT_S`(바쁜 GPU 대기 초, 기본 60), `_SYNC_WARN_S`, `_FSYNC`(`1`이면 버퍼로 쓰는 출력도 디스크에 동기화, `--help`에는 없음), `_FFMPEG`, `_AUTOTUNE_DIR`(explore 시트 위치).
- `--autotune`·`--no-autotune`은 받아들이고 아무것도 하지 않는다. 자동 스윕·잠금·장부는 없다.
- 응답: 성공 `{result, metrics, adjusted?}`, op 실패 `{error, metrics}`, CLI 수준 실패 `{error}`. 종료 코드 0 = `error` 없음. 품질 판정은 결과의 실측값, 기준, 누락 항목을 별도로 확인한다.

## 캐시 사용법

- 여러 AI가 같은 원본으로 작업할 때는 입력 경로를 유지하고 출력 경로를 따로 준다. 일반 제출, `--standalone`, `stream`의 `metrics.server_pid`가 같으면 한 데몬을 사용 중이다. 모델 수는 공유 예산과 실제 크기에 따라 달라진다. 같은 경로에 덮어쓴 원본과 외부 버퍼도 다시 검증한다.
- `metrics.cache_events`에서 이번 요청의 `model_load`, `model_hit`, `model_wait`를 확인한다. 1ms 미만의 로딩도 집계한다. `{"op":"job-list"}`의 `result.cache.model_events`에서 누적 횟수와 제거 사유를 확인한다. `model_evict_bytes`는 용량, `model_evict_changed`는 파일 변경을 뜻한다.
- 게임 캐릭터를 여러 방향으로 렌더할 때 동일 모델, 클립, 샘플 시각을 유지하면 카메라나 IK 적용 전의 포즈를 재사용할 수 있다. `result.cache.motion`의 `clip_hits`, `pose_hits`와 실제 보관량 추정치 `bytes`, 호환 필드 `reserved_bytes`를 확인한다.
- GPU 업로드 횟수는 `metrics.gpu_cache.resident_uploads`, 재사용 횟수는 `resident_hits`로 확인한다. 지원되는 GPU에서는 [NVX 메모리 정보](https://registry.khronos.org/OpenGL/extensions/NVX/NVX_gpu_memory_info.txt)를 읽어 샷 종료 시 캐시를 줄인다. 기본 GPU 예산과 전용 VRAM의 1/4 중 작은 값이 상한이며 여유가 1/8 아래면 추가로 비운다. `result.cache.gpu_last_limit_bytes`는 직전 샷 종료 시 적용한 한도다.
- 물리 입력이 같은 구간은 카메라나 색을 바꿔도 재사용한다. 배우 움직임과 힘은 실제로 적용된 시각까지 비교한다. `metrics.cache_events`에서 `particles_hit`, `fluid_hit`, `secondary_hit`, `direct_hit`, `nedo_hit`와 Pro의 `cosmos_hit`, `terra_hit`를 확인한다. `*_resume`은 남은 구간을 이어 계산했다는 뜻이다. Terra는 MPM 상태도 예산 안에서 보관한다. GPU 연소의 복원 횟수는 `metrics.gpu_cache.combustion_restores`에 기록한다.
- `batch`의 동일 버전을 반복하면 검증된 단계가 `cached`로 표시된다. 대사만 바꾸려면 영상과 소리를 별도 단계로 두고 액션에 `"version":"v2","reuse_from":"v1"`을 준다. 같은 액션의 같은 단계 ID와 입력, 실행 파일, 제품 해시를 확인해 일치하는 파일을 새 버전에 복사한다. `reused_from`으로 출처를 확인한다. 자동 지정된 단일 파일 `shot`, `sound`, `edit`, `clip-edit`를 지원하며 PNG 시퀀스, 보조 출력, Pro 확장 샷, 외부 글꼴 등에 의존하는 UI는 제외한다. FFmpeg 도구는 경로, 크기, 수정 시각으로 식별한다.
- UI 모션그래픽은 `formframe shot --frame-cache cache --json ui.json`으로 이전 구간을 재사용한다. 동기 RGB 전용 `png_seq`에 `ui.layers`, `end_frame`, `frames_report: false`가 필요하다. 매번 새 출력 폴더를 쓰고 캐시 폴더는 유지한다. `cached_frames`와 `rendered_ranges`를 확인한다.

- 골격 추정·복셀·스킨 가중치 재사용은 `rig_skeleton_hit`, `rig_grid_hit`, `rig_weights_hit`로 확인한다. 3D 샷의 `skin_hit`는 메시 변형 결과를 재사용한 횟수다. 카메라·재질·조명에 따른 화면은 다시 그린다.
- Pro의 지형 침식·식생 배치·재질 맵 적중은 `terrain_hit`, `scatter_hit`, `pbr_hit`로 확인한다. 지형에 자국을 추가할 때 기존 침식 계산은 재사용할 수 있다.
- 음향 합성은 믹싱 전 레이어별로, 박자 감지는 PCM 구간별로 재사용한다. `sound_layer_hit`, `beat_fft_hit`, `audio_meter_hit`를 확인한다. 동영상은 원본 검사 결과, 패널용 시각 정보와 선택 프레임을 재사용한다. `media_probe_hit`, `media_times_hit`, `media_frame_hit`를 확인한다. 편집한 MP4는 다시 인코딩한다.

기본 보관 예산은 물리 RAM의 25%다. 하나의 작업 분야도 예산 전체를 쓸 수 있다. 공간이 모자라면 계산 시간과 재사용 빈도, 크기와 최근 사용을 고려해 보관을 해제한다. 작업 중인 참조는 끝날 때까지 안전하다. `FORMFRAME_CACHE_MB=0`이면 메모리 자산 캐시를 끈다. 작업 메모리·비동기 기록·GPU 메모리·디스크 결과물은 별도로 관리한다. 데몬이 이미 실행 중이면 새 실행 파일과 설정은 재시작 후 반영된다.

`job-list`의 `result.cache`에서 전체 예산은 `shared_budget_bytes`, 현재 보관량 추정치는 `shared_bytes`다. 분야별 예산 필드는 호환성을 위해 공유 한도를 표시하므로 합산하지 않는다. `shared_entries`, `shared_hits`, `shared_evictions`로 항목 수와 누적 적중·퇴출 횟수를 본다. `shared_saved_us`는 적중한 항목의 최초 생성 시간을 누적한 추정치다. 중첩 계산과 일부 구간 재사용이 포함될 수 있어 실제 단축 시간은 동일 입력의 실행 시간을 비교해 확인한다.

## NeDO 천 시뮬레이션

`cloth_sway`와 Pro Terra의 `kind: "cloth"`를 사용할 때 데몬이 NVIDIA CUDA 작업자 한 개를 시작한다. 다른 기능만 쓰면 이 환경은 필요 없다. Windows에서 검증한 [NeDO](https://github.com/zhojyu/nedo/tree/8124a20d8c7964363c15894e8ec17691702f2ab3) 버전 설치 예시는 다음과 같다. 설치 경로는 신뢰할 수 있는 사용자 전용 폴더를 지정한다.

```powershell
$env:FORMFRAME_NEDO_HOME = 'E:\FormFrameTools'
New-Item -ItemType Directory -Force -Path $env:FORMFRAME_NEDO_HOME
Set-Location $env:FORMFRAME_NEDO_HOME
git clone https://github.com/zhojyu/nedo.git nedo
git -C nedo checkout 8124a20d8c7964363c15894e8ec17691702f2ab3
uv venv --python 3.12 nedo-env
uv pip install --python nedo-env/Scripts/python.exe torch==2.14.1 --index-url https://download.pytorch.org/whl/cu126
uv pip install --python nedo-env/Scripts/python.exe numpy==2.5.5 scipy==1.18.1 PyYAML==6.0.4 warp-lang==1.20.1 trimesh==5.2.5 triton-windows==3.9.0.post30
```

데몬 시작 전에 환경 변수를 지정하거나 사용자 홈의 `.formframe/nedo-home.txt`에 같은 경로를 UTF-8 한 줄로 쓴다. 경로나 체크포인트를 바꾼 뒤에는 데몬을 재시작한다. 설치가 빠졌거나 GPU 초기화가 실패하면 오류를 반환한다. 최초 실행에는 모델 로딩과 CUDA 컴파일 시간이 든다. PyTorch와 CUDA 작업 메모리는 RAM 캐시 예산과 별도다.

같은 배우의 의상 재질에 포함된 천 사이의 접촉과 다른 재질 메시와의 접촉을 계산한다. 서로 다른 배우의 의상끼리는 접촉을 풀지 않는다. Terra의 지면과 장애물은 각 단계에서 Terra 거리장으로 보정한다. 여러 AI가 보낸 요청은 물리 상태를 따로 유지하고, 동일한 천 입력은 결과를 공유한다. 새 천 계산은 GPU 작업자가 순서대로 처리한다. `nedo_step`은 새 계산 횟수, `nedo_hit`는 캐시가 대신한 횟수다. 캐시에 없는 복잡한 접촉을 다시 풀면 GPU 부동소수점 계산 순서에 따라 미세한 위치 차이가 날 수 있다.
