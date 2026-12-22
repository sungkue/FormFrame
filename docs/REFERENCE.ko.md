# FormFrame 기술 참조

[설치 및 AI 연동](../README.ko.md)

**Windows x64 · macOS(Apple Silicon/Intel) · Linux를 지원하는 순수 Rust(외부 크레이트 0개) 헤드리스 3D CLI · 라이브러리다.**

선언형 JSON 잡(과 glTF/GLB 에셋·영상·절차적 `make-model` 스크립트)을 입력받아 **리깅·폴리싱·텍스처 베이킹된 3D 모델, 스틸/MP4 렌더, 멀티샷 컷신, SHA-256 영수증이 포함된 정량 QA 리포트**를 단일 네이티브 바이너리로 생성한다.

- **모델링 · 정량 QA (`make-model`, `mesh-polish`, `retopo`, `bake-maps`, `mesh-qa`, `shape-diff`)**: 내장 절차적 모델링, 모서리 베벨·음각 홈, QEM 단순화, 곡률/캐비티/마모 PBR 베이킹, 폐쇄 루프 조형 진단.
- **자동 리깅 · 모션 파이프라인 (`rig`, `retarget`, `clip-edit`, `silhouette-fit`, `score`, `undo`)**: 복셀 측지선 스키닝, 멀티뷰·실루엣 모캡, 120Hz 2차 물리, 무비디오 키포즈 합성, 트랜잭션 롤백.
- **자동 GPU / CPU 렌더 · VFX (`shot`, `start`, `shell`, `trails`)**: `shot`과 `shell`은 기본 `--renderer auto`로 무의존성 OpenGL 4.3/3.3+(`WGL`/`EGL`)를 우선 사용하고 불가 시 비트 결정론 CPU(`--renderer cpu`)로 자동 폴백한다. HDR PBR, AgX/ACES/Hable 톤매핑, 볼류메트릭 구름·지형·인스턴싱, 수묵 NPR 셰이더, 6종 AOV 패스(`rgb`, `alpha`, `depth`, `normal`, `mask`, `pose2d`)와 2종 진단 패스(`zebra`, `curvature`)를 지원한다.
- **컷신 편집 · DAG 배치 (`edit`, `framing-qa`, `beat-detect`, `batch`)**: 멀티샷 `xfade`·다중 오디오 믹싱, 무렌더 구도 QA, 비트 검출, 상주 데몬(Named Pipe / Unix 도메인 소켓) 기반 병렬 배치를 제공한다.
- Rust 2024 에디션을 지원하는 도구 체인으로 오프라인 빌드할 수 있다. MP4 컷신 예제를 포함한 영상·오디오 처리에는 `PATH`의 `ffmpeg`와 `ffprobe` 5.1 이상이 필요하다. 실행 파일을 직접 지정하려면 `FORMFRAME_FFMPEG`에 `ffmpeg` 경로를 설정하고 `ffprobe`를 같은 폴더에 둔다.

> **문서 맵**: [English (README.md)](../README.md) · [AI 라우터 (AGENTS.md)](../AGENTS.md) · [아키텍처 · 크로스플랫폼 지원표 (docs/ARCHITECTURE.md)](ARCHITECTURE.md) · [기여 가이드 (CONTRIBUTING.md)](../CONTRIBUTING.md) · [라이선스 (LICENSE)](../LICENSE) · [상업용 라이선스 (LICENSE-COMMERCIAL.md)](../LICENSE-COMMERCIAL.md) · [기여자 동의서 (CLA.md)](../CLA.md) · [서드파티 고지 (THIRD_PARTY_NOTICES.md)](../THIRD_PARTY_NOTICES.md)

| **PBR + AgX HDR + VFX 격돌** | **수묵 NPR (`ink_wash_drama` + `ghost_trail`)** | **실루엣 ↔ 3D 리깅 모션 비교** |
| :---: | :---: | :---: |
| ![FormFrame PBR AgX clash with blade ribbons, ghost trail, sparks, lightning, and shockwave](showcase-pbr.jpg) | ![FormFrame Sumi-e NPR ink wash drama with dry-brush outlines, ink slash ribbon, ghost trail, and ink puffs](showcase-npr-ink.jpg) | ![FormFrame synchronized silhouette mask and 3D rigged PBR motion comparison](showcase-mocap-compare.gif) |
| *방향광 그림자 · 블룸 · 본 부착 트레일 · OpenGL GPU / CPU 동등성* | *`ink_wash_drama` · `outline.dry_brush` · `ink_puff` · `ghost_trail`* | *실루엣 추출과 120Hz 망토 물리 · 검 트레일 실시간 동기화* |

## 바로 실행 (Quickstart)

아래 예제는 저장소 루트에서 같은 소스로 빌드한 실행 파일을 사용한다. [배포 실행 파일](https://github.com/sungkue/FormFrame/releases)을 받았다면 해당 태그의 README와 예제를 사용한다. 예를 들어 [v0.2.0](https://github.com/sungkue/FormFrame/tree/v0.2.0)은 Forma를 사용하며 `tool index`와 내장 `make-model`을 지원하지 않는다.

### macOS / Linux (Apple Silicon, Intel, Ubuntu)

```bash
cargo build --release --offline
./target/release/formframe tool index --json
./target/release/formframe batch --standalone --json ./examples/quickstart-make-model-shot.json
```

### Windows 자체 데모

`examples/`의 3가지 데모 배치는 첫 단계에서 내장 `op: "make-model"`로 모델을 만든다. 별도 모델 파일은 필요 없으며 `cutscene-vfx-batch.json`은 FFmpeg로 영상을 만든다. 서버가 꺼져 있으면 첫 요청이 호스트에 맞춰 자동 시작한다.

~~~powershell
cargo build --release --offline
.\target\release\formframe.exe --help
.\target\release\formframe.exe batch --auto-start --dry-run --json .\examples\quickstart-make-model-shot.json
.\target\release\formframe.exe batch --auto-start --json --human .\examples\quickstart-make-model-shot.json
.\target\release\formframe.exe batch --auto-start --json .\examples\master-modeling-polish-batch.json
.\target\release\formframe.exe batch --auto-start --json --human .\examples\cutscene-vfx-batch.json
~~~

![make-model 프로시저럴 검 + AgX/HDR 블룸 + 포인트 라이트 + 번개·충격파 링 VFX (auto GPU / CPU 폴백 렌더)](demo-vfx-sword.jpg)
*`examples/quickstart-make-model-shot.json` 실행 결과 (`renderer: "cpu"` 기준 ~1.3초, GPU VRAM 0 bytes, 피크 RAM 60 MB; 기본 `auto`에서는 OpenGL GPU 우선 사용).*

## Open-Core 라이브러리와 주요 기능

별도 바이너리가 공개 `formframe` 라이브러리(`src/lib.rs`, `src/ext.rs`)를 의존하고 레지스트리에 훅을 등록하면 같은 CLI와 파이프 프로토콜을 사용한다. 빈 레지스트리는 공개 바이너리와 동일하게 동작한다.

```rust
fn main() {
    let registry = formframe::ext::ExtensionRegistry::new();
    // registry.register_op(...) 등으로 구현체를 등록한다.
    formframe::run_cli_with_extensions(Some(registry));
}
```

`CustomOpHandler`, `SceneSynthesisHook`, `PhysicsStepHook`, `RenderPassHook`, `GateScoreHook`, `CliHook`을 지원하며, glTF JPEG/PBR 텍스처, Mixamo/Unity/Unreal 리그 인식, 변형 스킨 BVH 관통·그립 QA, 1인칭 `shot` 카메라, `clip-edit.reach_ik`, QEM `mesh-polish`, 관성 전환·가산 레이어, 리본 트레일·파티클 서브 이미터, `formframe::noise`(GLSL 330)까지 라이브러리로 제공한다.

## 문서/명령 맵 (42개)

| 작업 | 명령 | 사용 예와 입력 형식 |
| --- | --- | --- |
| 모델링·지오메트리·마감·리깅 (6) | `make-model`, `mesh-polish`, `rig`, `retopo`, `bake-maps`, `assemble` | [make-model 모델링](#make-model-모델링) · [정적 메시 자동 리깅](#정적-메시-자동-리깅과-복셀-측지선-스키닝-rig) · [모서리 마감·리토폴로지·곡률/마모 베이킹](#메시-단순화-텍스처-베이킹과-얼굴-애니메이션) |
| 모션·캡처·오디오 (12) | `triangulate`, `sync-check`, `contact-detect`, `mirror-fix`, `root-motion`, `game-timing`, `beat-detect`, `retarget`, `align`, `clip-edit`, `calibrate-camera`, `silhouette-fit` | [관절·영상·보간 입력](#관절영상보간-입력) · [클립 마무리 편집](#클립-마무리-편집무비디오-합성물리-베이크-clip-edit) · [실루엣 포즈 보정/캡처](#영상-실루엣으로-포즈-보정하기) |
| 렌더·VFX·컷신·사운드 (11) | `start`, `shot`, `edit`, `compare`, `sheet`, `motion-sheet`, `trails`, `reference`, `overlay`, `shell`, `sound` | [조립과 촬영](#조립과-촬영) · [CPU / GPU 렌더 품질](#cpu--gpu-렌더-품질---renderer-cpugpuauto) · [비트·물리·직교 카메라](#비트-타임라인2차-물리직교-카메라) · [VFX와 컷신 edit](#액션-이펙트vfx와-멀티샷-컷신edit) · 절차적 사운드 `sound`(`formframe tool domain cinematic --json`) |
| 검사·배치·비동기 (13) | `inspect`, `mesh-qa`, `shape-diff`, `framing-qa`, `sample`, `score`, `diff`, `undo`, `batch`, `job-status`, `job-wait`, `job-cancel`, `job-list` | [모션 편집과 검수](#모션-편집과-검수) · [AI에서 호출](#ai에서-호출) · [비동기·병렬 배치](#비동기-작업과-병렬-배치) |

## make-model 모델링

내장 모델러 `make-model`은 `.mm` 스크립트로 다중 파트 PBR GLB를 만든다. 문법은 `formframe make-model spec`, 예제는 `formframe tool template make-model --json`으로 확인한다. 좌표계는 +Y up, +Z front, 미터이고 glTF·`shot`과 같아서 축 변환이 없다. AI 에이전트는 전체 스키마를 한 번에 읽는 대신 `formframe tool index --json` → `tool index --op shot --with-result --json` → `tool describe --op <op> [--fields a,b.c] [--full] --json` 및 `tool template <name> --json`으로 필요한 요약 스키마와 골격만 조회할 수 있다(하위 호환 전체 스키마: `tool describe --json`). 아래 예제는 새 출력 경로에서 실행한다.

~~~powershell
.\target\release\formframe.exe make-model help
.\target\release\formframe.exe make-model spec
.\target\release\formframe.exe make-model eval work\prop.mm -o out\prop.glb --preview out\prop.png
~~~

JSON 작업 예시는 아래와 같다. 요청 파일을 `formframe submit --auto-start --json JOB.json`에 넣는다. 상대 경로는 요청 파일의 폴더 기준이다. 배치에서는 `make-model` 단계의 출력(`assets/<id>.glb`)을 뒤 단계에서 `@id`로 참조한다.

~~~json
{"op":"make-model","script":"prop = box(1, 1, 1)","output":"prop.glb","compact":true}
~~~

### 조립과 촬영

`actions[].steps` 예시다. 배치는 버전 폴더에 출력과 SHA-256 영수증을 저장한다.

~~~json
[
  {"id":"prop","op":"make-model","script":"prop = box(0.1, 0.6, 0.2)"},
  {"id":"hero","op":"assemble","model":"hero.glb","hide_meshes":["OldProp"],"attach":[{"model":"@prop","parent_bone":"Hand.R","name":"new_prop"}]},
  {"id":"still","op":"shot","model":"@hero","clip":"Idle","frame":0,"camera":{"pos":[0,1.5,4],"target":[0,1,0]},"lighting":"studio","passes":["rgb","depth","normal","mask","alpha","pose2d"]}
]
~~~

`make-model` 단계의 기본 출력은 `assets/<id>.glb`다. `assemble`은 부모 로컬 공간의 `offset`, XYZ 순서의 `rot_deg`, 축별 `scale`을 적용한다. 의상에는 `mode: "weight_transfer"`와 선택적 `source_mesh`를 지정한다. 가장 가까운 원본 정점에서 가중치를 가져오므로 얇게 겹친 부위는 원본 메시를 지정하는 편이 좋다. 여러 스킨을 가진 캐릭터는 `source_mesh`로 의상의 기준 스킨을 선택한다. 모프 타깃이 있는 파트는 rigid 모드를 사용한다.

`formframe inspect --compact JOB.json` 또는 `{"op":"inspect","model":"hero.glb","compact":true}`로 크기, 본 ID, 메시와 클립 길이를 확인한다. `shot`에는 단일 모델과 추가 `actors`, 수직 화각 `fov_deg`, 프레임별 `camera_keys`(연속된 한 배우·소품 타임라인에서 `"curve": "step"` 하드 컷과 이동 전환을 함께 쓰는 예제는 `formframe tool template camera_cuts --json`; 두 배우 전용 자동 컷 `coverage.cuts`와 구분), 첫 배우의 `follow_bone`과 `shake`를 쓸 수 있다. 또한 `character_contacts`의 손목 보정 사유(`result.acting.contacts.wrist_adjustments`), 선택적 손 잠금 `preserve_hands`, 검사 대상·제외 범위 보고 `result.contact_scope`, 그리고 GLB 병합 없이 `score`의 `mesh_penetration.external`로 외부 세트 노드 관통을 검사하는 경로를 제공한다. 또한 `shot_size`(`extreme_closeup`·`closeup`·`medium`·`full`·`wide`·`low_angle_hero`·`over_shoulder`·`first_person`), 삼분할 `screen_offset`, 일정 거리 `orbit_arc`, 피사체 크기를 고정하는 `dolly_zoom`, 저주파 결정론적 Perlin 노이즈 `handheld_drift` 시네마틱 카메라 리그(원시 `[x,y,z]` 좌표 병용 및 `camera_out` `gltf`/`unity` 익스포트 지원)와 무렌더 초고속 구도 검증 `framing-qa`(`out_of_frame_spans`·`mesh_penetration_spans`·180° 시선축 역전 검출 및 `suggested_patches`)를 지원한다. `frame`은 PNG 한 장을, `start_frame`과 `end_frame`은 양 끝을 포함하는 영상을 출력한다. 첫 패스는 `output`, 나머지는 같은 이름에 패스 접미사를 붙인다. `format: "png_seq"`에서는 `output`이 디렉터리이며 각 파일명은 `<pass>_<frame:04>.png`다. 깊이는 가까울수록 밝고 법선은 카메라 공간 RGB다. MP4는 기본 H.264이며 우선순위 체인(`h264_nvenc` → `h264_videotoolbox` → `h264_qsv` → `h264_amf` → `libx264` → `h264_mf` → `mpeg4`, `FORMFRAME_FFMPEG` 지정 시 해당 바이너리 우선; `--renderer cpu` 0-VRAM 모드 또는 `160×64` 미만 초소형 프레임은 소프트웨어 체인 `libx264` → `h264_mf` → `mpeg4`)에서 동작하는 첫 인코더를 자동 선택한다. 응답의 `encoder`와 `renderer`/`gpu_device`로 실제 백엔드를 확인한다. 첫 패스에 `audio`와 `audio_offset_s`를 적용할 수 있다. 비교 영상은 기존 MPEG-4가 기본이며 `codec: "h264"`로 바꿀 수 있다.

### CPU / GPU 렌더 품질 (`--renderer cpu|gpu|auto`)

`shot`, `start`, `compare`, `sheet`에서 `quality`를 선택할 수 있다. 기본값과 `fast`는 기존 조명 경로와 원래 해상도를 사용한다. `balanced`는 선형 HDR PBR, ACES, 카메라 주변에 맞춘 512² 방향광 그림자와 Poisson PCF를 사용한다. `high`는 1024² 그림자, 접촉 그림자, 깊이·법선 기반 SSAO와 블룸을 적용한다. `contact_shadows`로 화면 공간 접촉 그림자를 켜거나 끈다. 2×2 슈퍼샘플링은 기본으로 꺼져 있으며 `ssaa: 2`로 켠다. 가로·세로를 각각 두 배로 키운 작업 화면이 작업 메모리 예산(`--mem-mb`)을 넘으면 요청을 거부한다.

`shot` 기본값 `auto`는 GPU를 먼저 탐지하고 사용할 수 없으면 CPU로 폴백한다. 화면·텍스처 크기나 로컬 광원·그림자 레이어 수가 GPU 한도를 넘을 때, `material_overrides[].optics`나 `zebra`/`curvature` 패스를 쓸 때도 CPU로 폴백한다. 다른 동시 샷이 GPU를 쓰는 중이면 시퀀스·영상 및 `720p+`·`atmosphere`·`terrain`·`instances`·`vfx_particles` 스틸은 `FORMFRAME_GPU_WAIT_S`(기본 60초)까지 GPU를 기다린 뒤 CPU로 폴백하고(`"GPU busy for {N} s"`), 소형 일반 스틸만 즉시 CPU로 폴백한다(`"GPU busy with another shot"`). GPU 전용 기능이나 동적 `shell`을 쓰는 장면은 제한 없이 대기한다. 실제 백엔드는 `renderer`, 폴백 이유는 `renderer_fallback`, GPU 장치는 `gpu_device`로 확인한다. `--renderer auto|gpu|cpu`, `FORMFRAME_RENDERER` 또는 `shot.renderer`로 선택하며 명시적 `cpu`는 VRAM 0B와 비트 결정론 경로를 제공한다. `gpu`는 사용 불가 시 오류이며 GPU 전용 기능인 `custom_shader`, `screen_shaders`, `planar_reflection`, `hdri`, `vfx_combustion`, `point_lights[].glow`는 `auto`에서도 GPU가 필요하다. `shell`도 폴백하면 `renderer`, `renderer_used`와 함께 `renderer_fallback`에 이유를 보고한다. `formframe tool describe --op shot --fields renderer --json`으로 설정을 확인한다. RTX 4070 `540×960` 120프레임 MP4 실측 기준 단독 실행 `8.941s → 1.619s`(5.52×), 상주 데몬 `high` 컷 `1.981s → 0.608s`(3.26×) / `SSR+SSGI` 컷 `2.469s → 0.619s`(3.99×), 시스템 RAM 4.8×~6.1× 절감, CPU 대비 RGB MAE `0.17/255`(마스크 차이 `0.0000`)를 기록했다.

`appearance: "material"`은 glTF의 base color, normal(scale), metallic-roughness(G/B), occlusion(R, strength), emissive 텍스처와 각 맵의 UV 세트·래핑을 사용한다. 색상 맵은 선형화한 뒤 보간하고 데이터 맵은 원래 값으로 보간한다. `texture_max`를 생략하면 원본 해상도를 유지하고, 지정하면 한 변이 그 값(최대 8192)을 넘는 텍스처만 줄인다. `shadows`, `ssao`, `floor`, `tonemap`은 개별 전환할 수 있다. 스튜디오·드라마틱 그림자는 바닥을 자동으로 켜며 `floor_y`를 생략하면 현재 자세의 최저점을 사용한다.

```json
{"op":"shot","model":"hero.glb","clip":"Idle","frame":12,"output":"hero.png","width":1920,"height":1080,"quality":"high","background":{"top":[37,48,68],"bottom":[108,111,118]},"floor":true,"exposure":1.1,"fog":{"color":[105,113,128],"start":5,"end":12},"bloom":{"threshold":0.85,"intensity":0.35,"radius":6},"dof":{"aperture":2}}
```

배경은 0–255 RGB, 상하 그라데이션(`horizon`, `horizon_y`, `clouds`, `stars`, `seed` 절차적 하늘 포함), 또는 `{"image":"backdrop.png"}`를 받는다. 이미지 배경은 중앙을 기준으로 화면을 채운다. `shot`의 PNG와 PNG 시퀀스는 `background: "transparent"`로 RGBA를 출력한다. 안개(`fog`)는 `start`/`end` 거리와 선택적 지수 `density`(0~8)를 지원하며 `focus_distance`와 함께 카메라 공간 모델 단위를 사용한다(초점 거리 생략 시 카메라 타깃에 맞춤). 블룸 반경·심도 흐림·색수차(`chromatic_aberration`, 0~5)·샤프닝(`sharpen`, 0~1)은 최종 출력 픽셀 기준이며 RGB 후처리는 다른 패스 값에 영향을 주지 않는다. `shot`/`start`/`compare`/`sheet` 모두 `look_preset`(`studio_pbr`, `cinematic_agx` 등, 전체 목록 `formframe tool preset look --json`)으로 기본 필름·조명 설정을 한 줄로 지정할 수 있다(개별 필드 명시 시 프리셋을 덮어씀).

블룸은 톤매핑 전에 선형 HDR 픽셀을 여러 해상도에서 퍼뜨린다. 예를 들어 `threshold: 2`는 선형 RGB의 최대 채널이 2를 넘는 부분만 선택한다. `tonemap_mode`는 `aces`·`agx`·**`hable`**을 지원하며, **`lens`**(`motion_blur`·`halation`·`distortion`·`anamorphic_streaks`/`ghosts`·`dof_anamorphic`·`grade`), **`atmosphere`**(Kasten-Young 태양 투과율 + GPU 3D 볼류메트릭 구름·구름 지면 그림자), **`terrain`**(로그폴라 산악/계곡 지형 + 지층·설선·장거리 셀프섀도우 베이크), **`instances`**(OpenGL 인스턴싱 스캐터·바람 `wind_sway`·왕관 자기그림자 `crown_shadow`), 1줄 시네마틱 프리셋 `look_preset`(`cine_golden_hour`·`cine_anamorphic`·`cine_storm`·`cine_epic_exterior`), `hero_metal`(`glint_cap`)·`foliage` 재질 프리셋을 통해 토큰과 속도를 희생하지 않고 실사 영화 수준의 외관 씬을 한 번에 렌더한다. 톤매핑 후 `exposure`와 `color_balance`의 채널별 `lift`, `gamma`, `gain`을 적용한다. 세 벡터의 중립값은 모두 `[1,1,1]`이다. `vignette`는 0~1 강도 또는 `{strength,radius,softness}` 객체다. `grain`은 `{strength,size}`로 설정하며 같은 프레임 번호와 좌표에서 같은 패턴을 만든다.

#### 실내 조명·그림자·표면·반사

`shot.point_lights`와 `spot_lights`의 위치와 `range`는 모델의 월드 단위다. `cast_shadows: true`와 `shadow_size`(64~1024)를 주면 스포트 원근 그림자 또는 포인트 6면 큐브맵 그림자를 계산하고, `scatter`(0.0~2.0)로 로컬 광원 볼류메트릭 대기 산란을 더할 수 있다. 선형 `tube` 광원(`length`, `axis`)도 지원한다.

`attach_actor`는 0부터 시작하며 최상위 `model`이 있으면 그 모델이 0번이다. `attach_bone`만 주면 0번 배우를 사용한다. 부착한 광원의 `pos + offset`과 `dir`은 배우 또는 본의 로컬 좌표다. `light_keys` 안의 광원 배열은 같은 종류의 기본 광원을 `id`로 찾고, ID가 없으면 배열 순서로 찾는다. `pos`, `color`, `intensity`, `range`와 방향 기반 스폿의 `dir`을 보간한다. `light_track_out`은 부착과 보간을 적용한 위치와 방향을 저장한다.

`material_overrides`는 재질·노드·메시 이름의 대소문자를 무시하고 부분 문자열 또는 `*`, `?` 패턴으로 찾는다. `wood_plank`, `plaster`, `fabric`, `glass`, `mirror`, `concrete`, `wet_concrete`, `wet_asphalt`(줄눈 없음), `weathered_wall`, `brushed_metal`, `painted_metal`, `building_facade` 등 셰이더와 재질 `preset`을 지원하며(전체 목록 `formframe tool preset shader`, `tool preset material`), 비실사(NPR) 쉐이딩(`cel_ramp`, `ink_wash`, `rim_light`, `sss_wrap`)·가변 AOV 외곽선/수묵 갈필(`outline`: `mode`, `dry_brush`, `ink_noise`)·색분리 공기원근(`aerial_fog`)·화면 공간 빛내림(`god_rays`) 및 분위기 프리셋 `look_preset`(NPR 3종 `ink_wash_drama`/`stylized_cel`/`dark_fantasy_rim` 포함)으로 JSON 입력을 압축할 수 있다(미사용 시 렌더 오버헤드 0%, 1스레드 vs 멀티스레드 픽셀 SHA-256 완전 일치). 또한 `vfx_particles`(`smoke`/`ink_puff` 알파 침식 및 소프트 뎁스 페이드)·`ghost_trail`(스키닝 잔상)·`impact_frames`(`impact_flash`/`shockwave_warp`)와 모션/물리 이벤트 `trigger`(`on_contact`/`on_hitstop`/`bone_speed_above`/`at_frames`), 그리고 무음 보정 없이 실루엣 대비·VFX 차폐·하이라이트 백화를 리포트하는 `result.visual_readability` 센서를 지원한다. `ssr`·`ssgi`·`ao_strength`도 함께 쓸 수 있으며 모든 불투명 지오메트리는 16행 수평 스트립 Visibility Buffer와 병렬 그림자 맵 빌더로 결정론적으로 렌더링한다.

창문 유리에는 `{"match":"pane*","shader":"interior_window","bump_scale":0.5,"wear":0.3,"secondary_color":[3,1.4,0.5]}`를 사용한다. 수직 창의 시선 방향으로 가상의 벽과 커튼을 계산한다. 방 간격은 `1/bump_scale` m이고 `wear`는 커튼을 닫는 정도다. 고정 `emissive`를 지정하면 실내 발광 패턴을 덮어쓴다. 잎에는 `foliage`를 적용한다. 모델러의 JSON box가 `"bevel":"micro"`를 사용하면 가장 짧은 변의 2% 이내에서 최대 5mm까지 모서리를 깎는다. 기존 메시에는 적용되지 않는다.

시네마틱 GPU 단일 RGB 영상은 SSGI를 켜면 화면 공간의 간접광을 다음 프레임으로 재투영한다. 깊이가 바뀌거나 컷이 바뀌면 이력을 버린다. 화면 밖 물체의 간접광까지 추적하지는 않는다. `frame_pacing`으로 실제 처리 시간을 확인한다.


```json
{"op":"shot","model":"robot_vacuum.glb","frame":0,"output":"led.png","quality":"high","tonemap_mode":"agx","bloom":{"threshold":1.4,"radius":8,"intensity":0.3},"point_lights":[{"id":"led","attach_actor":0,"offset":[0.1,0.08,0.06],"color":[0.03,1,0.05],"intensity":0.04,"range":0.7}],"material_overrides":[{"match":"vacuum_led","emissive":[0.2,8,0.3]},{"match":"chassis","roughness":0.22,"metallic":0.45}]}
```


## 물리 장면 검수

- `direct.physics`를 쓸 때 `applied:true`로 `result.applied.physics.max_step_m`을 확인한다. 한 번에 움직인 거리가 작은 물체의 지름에 가깝다면 `substeps`를 올려 접촉 시각과 궤적이 안정되는지 비교한다. `sweep_static`은 고정된 표면에만 적용된다.
- `max_step_m`은 접촉 보정 전 이동 거리다. 적재물의 겹침과 이탈은 `trajectory_out`에서도 확인한다. 상자는 회전하지 않아 모서리에 걸쳐 있어도 기울지 않는다. 같은 높이의 받침은 수직 하중을 균등하게 나눠 받는다.
- `direct.physics`는 출력 시각 기준이므로 `time_scale_keys`와 `hitstops`를 생략한다. 4배 슬로모션은 120fps로 렌더한 프레임을 30fps로 재생한다.
- 이 충돌로 입자를 터뜨릴 때는 `vfx_particles[].trigger.kind="on_impact"`를 쓴다. `pos`와 `attach`를 생략하면 충돌 위치를 따른다. `physics_event`는 등록된 확장 물리의 이벤트를 받는다.
- `motion_6dof`는 초당 120번의 계산 간격을 필요에 따라 더 나눠 적분한다. 고속 회전은 높은 출력 fps에서도 확인한다. 실시간 IK와 스프링은 `clip-edit`로 저장한 뒤 `sample`에서 측정한다. 생략된 계산은 `adjusted`의 `not_evaluated_in_sample`로 확인한다.

## 멀티뷰 모션 파이프라인 개요

멀티뷰 모션 파이프라인에 처음 보는 캐릭터를 넣을 때는 원본 2D 관절과 카메라 JSON, 대상 모델, 원본 영상 경로, 게임이 정한 예고·히트·회복 초만 지정한다. 원본별 폴더와 버전을 사용한다. 모델의 본 목록이나 적중 원본 프레임을 미리 작성할 필요가 없다. 영상 없는 작업은 영상·장노출 단계를 생략할 수 있다.

표의 `tri`·`contacts`·`bake`는 각각 `triangulate`·`contact-detect`·`retarget` 단계에 붙인 예시 id다. 배치 골격은 `formframe tool template multiview_mocap --json`으로 확인한다.

| 자동으로 결정하는 값 | 결과에서 확인할 곳 |
|---|---|
| 관절 후보, 패널별 좌우, 관측이 안정된 원본 범위 | tri의 panel_selection, flagged, reliable_range |
| 보정 자세, 휴머노이드·네발·동명 관절 매핑 | bake의 calib_frames, rig.nodes, named_roles, geometry_roles |
| 디딘 발과 IK, 게임 히트에 대응하는 움직임 | contacts의 contact_spans, bake의 source_event, source_frames |
| 프레임별 시간 대응과 모델별 품질 검수 | steps/bake.receipt.json, metrics.json, sheets/, video/ |

auto는 이름과 좌우 표기, 대칭 팔다리의 공통 조상, 관절 위치를 함께 쓴다. 관절 이름이 없는 기하 추정은 glTF Y-up과 정면 +Z를 가정한다. 여러 해석이 가능한 골격은 오류에 나온 역할을 확인해 mapping으로 지정한다. 샘플의 게임 타이밍은 연출 요구값이다. 접촉 순간과 손발 최고 속도가 다른 동작은 event_joint나 retime으로 의도를 전달할 수 있다. QA에 의상 충돌 대상이나 해부학적 한계가 지정되지 않은 항목은 unmeasured로 표시된다.

## 모션 편집과 검수

- triangulate는 MediaPipe 33개를 기본으로 쓰며, 다른 NPZ의 관절 순서는 joint_names로 지정한다. 영상·이미지·패딩 이미지 후보를 비교하고 선택한 패널, 원본 재투영 오차, 복구한 지점을 결과에 기록한다. 원본 기준 보정 구간은 calib_frames, 자동 보정에 쓸 프레임 수는 calib_count로 지정할 수 있다. 2D 관절은 카메라 JSON의 이미지 크기 기준 픽셀이어야 한다. H3는 1280×720 시작 그림을 768×768로 바꿔 내므로, 관절을 뽑기 전에 영상을 시작 그림 크기로 되돌린다. 믿을 구간이 전체 프레임의 절반보다 짧으면 결과 warnings에 이유를 적는다.
- 실제 단위를 알고 있으면 cameras.meters_per_unit 또는 triangulate.meters_per_unit을 준다. 기존 단위 없는 카메라는 피사체 크기에 비례해 접지와 패널 오차 기준을 정한다. 실제 신장이 있으면 subject_height_m으로 환산할 수 있다. contact-detect의 mode를 plant_all로 주면 모든 원본 프레임에서 디딤을 유지한다.
- retarget의 source_range와 cut은 양 끝을 포함하는 원본 프레임 번호다. retime의 키는 원본·출력 프레임 순서다. idle_in_s는 대기에서 진입하는 시간, idle_from_s는 대기로 복귀하기 시작하는 출력 시각이다. calibration을 model_idle로 두면 대상 모델의 Idle 뼈 방향을 사용한다. rotation_sigma는 출력 프레임 단위이며 hit_protect는 적중 전후에 그대로 둘 프레임 수다. `bone_weights`는 자동·파일 매핑 위에 본별 추종 강도(0~1)를 덮어쓴다. 예를 들어 `{"upper_arm.R":0.15,"forearm.R":0.15}`를 주면 투척 동작 동안 오른팔이 거의 움직이지 않는다. timing의 tell_s와 hit_s가 같으면 히트 앵커 하나만 쓴다. 원본 구간을 4배보다 느리게 늘리면 결과 warnings에 그 원본 범위를 적는다. 대개 믿을 구간이 동작 도중에 끝났다는 뜻이다.
- compare는 GLB와 동영상 열을 섞는다. 영상 열의 panel은 side·q45·front·full이다. crop은 원본의 [시작 X, 폭]이다. 영상 시간에는 retime, align 형식의 keys 또는 bake 결과의 source_frames 중 하나를 준다. 게임·측면 행을 함께 그리고 원속도 다음에 같은 포즈를 두 번씩 재생한다.
- trails는 markers, groups(legs·tail·head) 또는 bone_groups의 사용자 본 목록을 받는다. rotation_axes는 지정 프레임에서 본 축과 로컬 회전을 보여 준다. video와 views2d를 함께 주면 전체 영상의 평균과 원본 관절 경로를 클립 경로 옆에 그린다.
- `trails`는 참조가 없어도 `parts`와 입력 순서의 `marker_kinematics`를 반환한다. 부위의 속도는 매 구간에서 가장 많이 이동한 본 원점의 이동 거리 × fps이며, `travel_m`은 그 거리의 합이다. 마커는 로컬 오프셋을 포함한다. `active_window_s`는 처음부터 마지막 움직임까지의 초 범위이며 정지 상태에서는 null이다. 거리 단위는 작업, 클립 QA, 참조 메타데이터 순서로 `meters_per_unit`을 사용하며 기본값은 1이다.
- 3D 방향 오차는 `tracks`, 2D 픽셀 오차는 `views2d`와 `cameras`를 함께 주어 측정한다. `mapping`을 생략하면 자동 추론한다. `source_frames`, `retime`, `keys` 중 하나로 원본과 클립을 대응시킨다. 부위 정확도는 `100 / (1 + mean(사용 가능한 정규화 오차))`이다. 정규화 오차는 평균 픽셀 오차 / `error_threshold_px`(기본 6)와 평균 방향 오차 / `error_threshold_deg`(기본 15)다. 전체 점수는 측정된 부위 점수의 산술평균이다. `samples`는 유효한 오차가 있는 프레임 수이며 참조가 없으면 전체 프레임 수다.
- 최대 오차는 임계값 대비 비율로 고른다. `timeline: true`는 매 프레임의 최악 부위와 측정된 최대 오차를 추가한다. `source_peak_speed_frame`과 `source_peak_speed_time_s`는 클립 시간축으로 샘플링한 원본의 최대 이동 구간 끝을 원본 프레임과 초로 표시한다. 3D 참조가 없으면 패널의 픽셀 이동량을 사용한다. `timing_delta_ms`는 두 피크의 **클립 시간축** 차이로, 양수면 클립이 늦다. `color_mode: "error"`는 오차 0, 임계값, 임계값 2배를 각각 녹색, 노랑, 빨강으로 표시한다. 참조가 없으면 시간색을 쓴다. `time_ticks: true`는 주 마커에 시간·히트·최대 오차를 표시하며 간격은 `tick_interval_s`로 정한다. 정확도가 있으면 기본 HUD가 점수가 낮은 부위부터 보여 준다.
- AI 편집 예시로 `parts.back_left.worst_windows`에서 `from_frame: 3, to_frame: 5`를 읽었다면 같은 fps의 `clip-edit`에 `"deltas":[{"bone":"LeftCalf","from_frame":3,"to_frame":5,"rot_deg":[0,0,-8]}]`처럼 클립 프레임 범위를 복사한다. 회전축과 각도는 해당 자세를 보고 정한 뒤 같은 참조로 다시 측정한다.
- diff는 clips의 첫 클립을 기준으로 나머지 클립을 각각 비교한다. 결과가 IPC 한도(8 MiB)를 넘으면 클립을 나눠 요청한다. score는 입력 접지 마스크 길이가 다르면 자동 검출하고 warnings에 이유를 기록한다.
- **`score` · `trails` 물리 역학 & 무레퍼런스 창작 검수**: 엔진이 잘라내거나 대체하거나 무시한 필드는 모두 응답 최상위 `adjusted` 배열(`{field, got, used, why}`)에 남고, `score`는 수치 진단과 바로 실행 가능한 `suggested_patches`(`clip-edit` · `game-timing` · `retarget`)를 생성한다. 스키닝 메시 체적 및 부착 소품(`assemble`)에서 부위별 질량·관성을 자동 추정(비폐쇄 메시는 캡슐 폴백)하며 `mass_preset`(`unarmed`/`light_blade`/`heavy_weapon`/`quadruped_beast`)과 `density_overrides`를 지원한다. `hitstops`와 `impact_frames`(±`impact_margin_frames`, 기본 2프레임)는 감점에서 자동 면제되며, **레퍼런스 영상 없는 `keyposes`/절차적 액션 창작에서도** ① 타격 프레임이 아닌 구간의 각가속도 팝핑 구간(`kinematics.popping_spans` → `clip-edit.smooth_spans` · `game-timing` 패치), ② `contact-detect` 산출물 또는 `score.contacts` 대비 무게중심이 지지 다각형 밖으로 벗어나는 구간(`com_support.drift_spans` → 디딤 발을 고정한 채 상체 `balance_bone` 보정 `clip-edit.deltas` · `game-timing` 패치)을 프레임 범위와 함께 정밀하게 짚어 준다. 결과의 `arc_metrics`는 곡률/비틀림 킹크(`kink_frames`), PCA 평면성(`planarity_rms_m`), 가감속 간격비(`peak_to_median_spacing`, `uniformity_index`, `robotic_linear`)를, `dynamics`는 저크 스파이크·CoM 지지 다각형/대시 기울기·운동 사슬 피크 시차(ms)·모멘텀 대비 팔로스루 시간(`follow_through_ms`, `expected_follow_through_ms`, `follow_through_ratio`)을 보고한다. `inspect`는 본별 로컬 회전축 힌트(`twist`, `flexion`, `limb_axes`)를 출력하며, `silhouette-fit`은 `views2d` 제공 시 신뢰도 가중(`keypoint_confidence_min`) + 폐색 보강 소프트 앵커로 관절 이탈과 좌우 반전을 막는다. 기본 휴머노이드 QA 템플릿은 `profiles/humanoid-qa.json`, 임계값 기본값은 `profiles/thresholds.json`에 있다.

AI용 전체 JSON 스키마(약 890 KB)와 내장 레시피는 다음 명령으로 확인한다.

~~~powershell
.\target\release\formframe.exe tool describe --json
~~~

배치의 파일 경로는 매니페스트를 기준으로 해석한다. 같은 입력과 버전은 캐시를 재사용한다. 입력 또는 실행 파일이 바뀌면 새 version을 준다. 자체 데모 결과는 `results/quickstart/`, `results/master_modeling_demo/`, `results/cutscene_demo/`에 저장된다. 독립 명령의 출력은 새 파일 경로를 지정한다. 결과 폴더는 하드 링크를 지원하는 파일 시스템(Windows는 NTFS)에 둔다. 스레드와 동시 렌더 한도는 `formframe serve --threads 4 --renders 2` 또는 `--threads auto --renders auto`로 지정한다. 두 옵션은 `1..=256` 또는 `auto`를 받으며 각각 `FORMFRAME_THREADS`와 `FORMFRAME_RENDERS`보다 우선한다. 기본 스레드 수는 논리 CPU 수의 ¾(내림, 1~256), 기본 동시 렌더 수는 선택한 스레드 수다. `--mem-mb N`(`FORMFRAME_MEM_MB`, 최소 256)으로 대규모 병렬 작업의 메모리 예산을 확장할 수 있다. 기본적으로 운영체제가 코어를 선택한다. Windows에서는 `--pin` 또는 `FORMFRAME_PIN=1`로 물리 코어 우선 배치를 켠다(`>64`스레드 제외). `--no-pin`과 `FORMFRAME_NO_PIN=1`도 계속 지원한다.

`--cpu-pct`(10~100, Windows 기본 80)는 데몬과 자식 인코더에 함께 적용한다. 100은 CPU 제한을 해제한다. 이 제한은 Windows에서만 강제된다. macOS·Linux에서는 기본 작업 스레드 수만 정하므로 `--threads`를 쓴다. 스레드 수와 메모리 예산은 데몬 시작 시 결정한다. 캐시 기본 예산은 물리 RAM의 25%다. `FORMFRAME_CACHE_TTL_S`의 기본값은 0이며 양수로 설정하면 지정한 초가 지난 미사용 모델과 GPU 자산을 회수한다.

`png_seq`는 각 작업 스레드가 PNG를 임시 파일에 쓰고, 렌더가 끝나면 완성된 프레임을 하드 링크로 공개한다. 프레임별 디스크 동기화가 필요하면 `FORMFRAME_FSYNC=1`을 설정한다. 단일 이미지와 배치 영수증은 항상 동기화한다. 서버는 스레드 수에 따라 동시 파이프 연결 255~512개(`threads×4` 클램프), 비동기 작업 레코드 1,024~4,096개(`workers×32` 클램프)까지 확장한다. 모델·모션·물리·오디오 등은 분야별 고정 상한 없이 하나의 RAM 예산을 공유한다. [캐시 사용법](CLI.md#캐시-사용법)에서 예산과 재사용 조건을 확인할 수 있다.

`cargo test --offline --release --test pipeline wave15_perf_and_scale -- --nocapture`는 512×512에서 70프레임씩 세 시점을 동시에 렌더하고 각 PNG의 CRC와 영수증 SHA-256을 확인한다. 영수증의 `resources.png_encode_write_worker_s`는 인코딩과 임시 파일 쓰기에 걸린 작업자 시간의 합이다. `png_publish_s`와 `receipt_hash_s`는 각각 해당 액션의 하드 링크 공개와 출력 해시에 걸린 경과 시간이다.

동기 요청이 파이프를 점유한 시간이 `FORMFRAME_SYNC_WARN_S`초 이상이면 데몬 JSONL의 `warning`에 소요 시간이 기록된다(응답에는 `metrics.wall_s`). 기본값은 10초이며 0 이하로 끌 수 있다. 작업 제어 요청과 비동기 제출은 경고 대상에서 제외한다.

일반 요청과 `--standalone`, `stream`은 공용 데몬에 자동 연결한다. 기존 `--pipe`와 `FORMFRAME_PIPE`는 호환용이다. 서로 다른 이름으로 실행해도 같은 데몬을 사용한다. `--standalone`은 제출한 비동기 작업이 끝나면 반환한다. 스트림은 독립된 입력과 이전 결과를 유지하고 종료할 때 자신이 제출한 비동기 작업만 기다린다.

## AI에서 호출

전체 스키마가 필요한 경우에만 쓰는 `tool describe --json` 응답의 oneOf는 작업 입력, $defs의 result_<명령>은 개별 결과, x-cli는 전송과 캐시 규약이다. 한 번 실행하는 작업자는 submit --standalone --json - 에 UTF-8 JSON을 보내고 stdout의 result와 metrics를 읽는다. 클립 품질 판정이 fail이어도 분석은 성공한 것이라 종료 코드는 0이고 판정은 result.status에 있다. 작업 자체가 실패하면 종료 코드는 1이고 응답에 error가 있다. --human은 짧은 한국어 요약을 stderr로 보낸다.

~~~powershell
'{"op":"inspect","model":"./assets/character.glb"}' | .\target\release\formframe.exe submit --standalone --json -
~~~

상주하는 AI 작업자는 CLI 클라이언트 실행도 생략할 수 있다. `formframe serve`로 데몬을 띄우면 Windows에서는 공용 로컬 파이프 `\\.\pipe\formframe-v1.shared-<id>`, macOS·Linux에서는 Unix 도메인 소켓 `/tmp/ff-<UID>/shared-<id>.sock`에 요청당 한 번 연결한다(`--pipe`는 호환용 별칭이며 공용 데몬을 그대로 사용한다). 정확한 `<id>`(패키지·스키마·에디션·프리셋 팩 해시)는 `serve`가 stderr에 쓰는 `ready <주소>` 줄에서 읽는다. 요청은 8바이트 호환성 태그 뒤에 4바이트 little-endian uint32 길이 접두사와 UTF-8 JSON을 붙인다. 응답은 4바이트 little-endian uint32 길이 접두사 뒤에 UTF-8 JSON이 오며 길이만큼 끝까지 읽는다. 직접 연결할 때는 절대 경로를 사용한다. 배치는 @단계ID로 앞선 산출물 파일, @단계ID.result.필드로 JSON 값, @단계ID.cameras로 카메라 파일을 참조한다. 단계별 영수증에는 입력 해시·산출물 해시·결과가 들어간다. 실행 시간·메모리는 실행 시점에 따라 달라진다.

## 명시적 프로파일을 쓰는 경우

1. inspect로 노드 이름·인덱스·부모, 스킨, 메시, 클립을 확인한다. 이름이 비었거나 겹치면 #인덱스를 사용한다. @rest는 바인드 자세다. start로 방향을 확인하고 필요한 경우 front에 수평 전방 벡터를 준다.
2. `profiles/humanoid-rig.json`을 복사해 골격에 맞게 수정한다. `bones`의 `from`/`to`는 추적 관절, `bone`/`tip`은 모델 본이다. `axes`·`root`로 영상 좌표와 캐릭터 크기를 맞춘다. `foot` 체인마다 hip/knee/ankle에 해당하는 세 본, 접지 관절, 무릎이 굽을 `pole` 방향을 입력한다. 네 발은 네 체인을 등록한다. 꼬리·척추는 키포인트와 체인을 지정한다.
3. 단위·바닥 높이·발 접지·팔 관절 한계·히트 관측 마커·의상과 몸을 지정한 QA 설정(`profiles/humanoid-qa.json` 참고)을 만든다. 무기 끝은 본 로컬 `offset` 또는 `mesh_tip`으로 지정한다. `mesh_tip`은 강체 무기 메시에서 손 본으로부터 가장 먼 정점을 사용한다. 몸이 닫힌 메시이면 `apparel`의 `body_mesh`로 스킨 변형된 삼각면을 검사한다. 몸이 분리되지 않은 모델은 `body_from`/`body_to`/`radius`의 캡슐을 쓴다.
4. score의 metrics마다 단위, value, frame, status를 읽는다. thresholds.json에서 항목별 warn/fail/direction을 조정할 수 있다. 조건이 부족한 unmeasured, 기준이 없는 unrated를 확인한다. 전체 점수는 측정된 항목만 반영하므로 measured_metrics와 함께 읽는다. diff로 본별 회전 차이·마커 궤적·타이밍을 비교한다.

## 정적 메시 자동 리깅과 복셀 측지선 스키닝 (`rig`)

`rig`는 스켈레톤 없는 정적 GLB(`make-model` 또는 외부 3D 생성물)에 대칭면·중심축(Medial Axis) 추출과 선택적 `landmarks`로 휴머노이드(`humanoid`)·4족(`quadruped`)·사용자 지정(`custom`) 골격을 자동 생성하고 표준 glTF 2.0 LBS(`skins` + `inverseBindMatrices` + 선택 `twist_bones`)로 바인딩한다. 기본 `binding: "geodesic"`은 메시 내부 복셀 격자 최단 경로(26-이웃 다익스트라)를 사용해 허벅지 안쪽·겨드랑이의 좌우 웨이트 번짐(Cross-bleed)을 차단하며, AI가 선언적으로 제어하는 `weight_edit`(`isolate_branches`, `falloff_curve` `sharpen`/`smooth`, `max_influences: 4`)과 파일 변형 없이 ±90°~120° 극단 굽힘/비틀림을 스트레스 테스트해 부피 붕괴율·반대 사지 끌림·웨이트 스파이크를 진단하는 `rig_qa`·`suggested_patches`를 제공한다.

## 관절·영상·보간 입력

- sync-check는 각도별 손목 극점·접지 프레임과 편차, triangulate는 카메라와 2D 관절로 복원한 3D 좌표·관절별 재투영 오차·문제 프레임을 반환한다. 각 카메라 관절은 패널 왼쪽 위를 원점으로 한 픽셀이다. views에는 각도 이름별 JSON 객체나 파일 경로를 준다. 기존 MediaPipe의 numpy.savez 저장식 NPZ(img_c, vis_c, fps)를 직접 받을 수 있다. 동물 검출값은 키포인트 이름을 넣은 JSON으로 준다. 영상에서 사람·동물 관절을 처음 검출하는 모델은 기존 MediaPipe·동물 검출기를 사용한다.
- retarget 입력은 joints에 이름별 [x,y,z] 또는 null을 프레임 순서로 담은 JSON이나 C-order little-endian 실수 NPY(F×J×3)다. NPY의 J 순서는 mapping.joint_names다. 누락·튀는 관절, 좌우 교환, 빠른 구간 스무딩, 두 본 접지 IK를 처리한다. contact-detect로 손·발 높이와 속도에서 접지 구간을 얻고 그 산출물을 retarget에 넣을 수 있다. mirror-fix와 root-motion은 개별 단계로도 실행한다.
- reference는 영상에서 선택한 프레임과 표시 시각(PTS)을 뽑고 화면 변화로 후보를 제공한다. AI가 시트와 overlay에서 포즈·검출 상태를 확인하고, align의 keys에 clip_frame과 video_frame을 짝지어 준다. align은 실제 영상 시각에 가장 가까운 출력 프레임과 양자화 오차(ms)를 반환한다. 영상 속 동작의 의미 판독은 작업자가 맡는다.
- retarget.retime은 [[입력 프레임, 출력 프레임], …]이다. game-timing의 tell_s와 hit_s는 시작부터의 절대 초, recovery_s는 히트 이후 길이다. retarget.curves 또는 align.keys[].curve에는 linear, hold, ease_in, ease_out, ease_in_out 또는 [x1,y1,x2,y2] 베지어 핸들을 넣는다. retarget.interpolation은 저장할 키 사이의 linear/bezier를 정한다. 정수 히트 앵커를 정확히 맞추는 것과 관측한 손·무기 속도 정점이 그 프레임에 오는 것은 별도 지표다.
- start는 정사영 3컷과 K_ortho·world_to_camera·P_pixel을 저장한다. P_pixel은 glTF Y-up 동차 월드 좌표를 패널 픽셀로 보낸다. 합성 이미지에서는 x0를 더한다. compare는 동일 캐릭터에 N개 클립을 입혀 게임 시점(수평 45°, 고도 30°)·측면을 두 줄로, 1배속과 0.5배속을 순차로 인코딩한다. sheet는 프레임 번호와 구간명을 표시하고 기본 6fps 간격과 지정 구간의 첫 프레임, 마지막 자세를 함께 담는다. trails는 마커와 전체 스켈레톤의 움직임을 파랑에서 빨강으로 겹치고 히트를 강조한다.

## 실행 범위와 재검증

- 입력은 glTF 2.0 GLB/glTF, 출력은 스킨·기존 클립을 포함한 GLB다. FBX 단독 파일은 앞 단계에서 glTF로 변환한다. 압축 지오메트리는 먼저 압축을 해제한다. 모프 타깃의 위치·노멀 변화량과 가중치 애니메이션은 아래 얼굴 애니메이션 예제처럼 사용할 수 있다. CPU 모드(`--renderer cpu`)에서는 GPU 드라이버나 그래픽 라이브러리가 전혀 필요 없으며, `--renderer gpu`/`auto` 사용 시 OS 기본 OpenGL 라이브러리만 동적 로드한다.
- 서버는 렌더 중에도 조회·작업 제어·드라이런·비동기 제출을 처리한다. 영상 프레임은 선택한 인코더에 순서대로 보내고, 같은 배치의 모델을 재사용한다. Windows에서는 서버 종료 시 Job Object가 ffmpeg 자식을 종료한다. 대규모 병렬 작업 시 `--mem-mb`로 작업 메모리 예산을 확장할 수 있다. 모델 크기는 이 예산으로 제한하며, 외부 버퍼와 이미지를 합친 모델 버퍼의 상한은 128 MiB다. 개별 모델이나 동시 작업 조합의 최대 RAM은 서버 로그로 확인한다.
- 전체 테스트에는 빌드 도구와 `ffmpeg`/`ffprobe` 5.1 이상이 필요하다. `tests/pipeline.rs`는 Python 3으로 `tests/verify.py`를 실행한다.

~~~powershell
cargo fmt --all -- --check
cargo clippy --all-targets --offline -- -D warnings
cargo test --offline --release
cargo build --release --offline
~~~


## 클립 마무리 편집·무비디오 합성·물리 베이크 (`clip-edit`)

`clip-edit`는 `model`의 `source_clip`을 읽거나 원본 영상 없이 `keyposes`(`frames` 지정)로부터 직접 전신 클립을 합성해 `output` GLB의 `clip`에 저장한다. 같은 이름의 클립은 교체한다. 배치에서는 `output`을 생략하면 `clip/<id>.glb`에 저장한다.

```json
{"op":"clip-edit","model":"actor.glb","source_clip":"Run","clip":"RunAttack","output":"run-attack.glb","layer":{"model":"attack.glb","clip":"Attack","bones":["Spine"],"include_children":true},"deltas":[{"bone":"RightHand","from_frame":4,"to_frame":12,"rot_deg":[0,8,0],"ease_in_f":2,"ease_out_f":2}],"hand_poses":[{"side":"R","preset":"grip","strength":0.8}],"breathing":{"chest_deg":2.0,"loop_safe":true},"look_at":{"target":[0,1.5,2],"lag_s":0.14},"bake_physics":{"spring_chains":[{"Bones":["cape_01","cape_02"]}],"wind":[0,0,-1]},"compress_tol_deg":0.2}
```

- 편집 순서는 `source_clip`/`keyposes`(3~5개 키포즈 + `anticipation`/`overshoot`/`settle` 액션 커브 + `tip_offset` 무기 끝 IK) → `retime`(`game-timing` 구간 리타이밍) → 레이어(`layer`) → 로컬 회전·이동(`deltas`) → 손가락 프리셋(`hand_poses`) → 애디티브 마이크로 모션(`breathing`·`idle_sway`·목→머리 위상 지연 `look_at`) → 구간 스무딩(`smooth_spans`, `hit_protect_frames` 타격 보존) → YZ 평면 좌우 반전(`mirror`) → 루프(`loop_blend_frames`) → 120Hz 2차 물리 GLB 베이킹(`bake_physics`) → 키 압축(`compress_tol_deg`/`compress_tol_m`)이다. 모든 모션 변경 응답에는 `checkpoint_id`(메쉬 복제 없는 델타 스냅샷, `op: "undo"`로 즉시 롤백 및 `NaN`/비단위 쿼터니언/본 계층 손상 자동 차단)와 캐릭터 월드 기준 `motion_diff`(핵심 6본 변위·속도·저크, `ground_penetration`/`foot_sliding`/`balance_instability`/`self_collision_or_hyperextension` 경고 및 실행 가능한 `suggested_patches`)가 포함되며, 필요 시 `op: "motion-sheet"`로 `800×800` 2×2 다각도 트레일·어니언 스키닝 PNG를 온디맨드로 렌더링할 수 있다. `bake_physics`로 구운 결과는 Unity/Unreal 등 외부 엔진에서도 `shot`과 동일하게 재생된다. `shot`에서는 `hitstops`와 함께 연속 시간 스케일 커브 `time_scale_keys`(`1.0x → 0.15x → 1.25x`)를 지정해 캐릭터·120Hz 물리·VFX·카메라를 단일 적분 시간축에 동기화할 수 있다.
- `retarget`에서 `clamp_limits`는 `config.limits`를 적용하고, `resolve_apparel`은 설정된 몸체와 옷 사이의 관통을 줄인다. 의상 체인은 매핑의 `chains`로 지정할 수 있다. 한 프레임당 보정 횟수와 회전량에 상한이 있어 관통이 남을 수 있다. 독립적인 두 손 그립은 `ik_targets`에 팔의 연속된 본 세 개, 반대 손의 `target_bone`, 그 본 좌표계의 `target_offset`을 준다. 고정 월드 목표는 `target_pos`를 쓴다. 그립과 관절 한계가 충돌하면 내보낼 때 관절 한계를 적용하므로 그립 오차가 남을 수 있다.
- 히트 시각과 접지 구간은 해당 데이터가 있는 경우 결과의 `events`와 GLB 애니메이션의 `extras.formframe_events`에서 읽는다. 접지 구간의 본 키는 `#index`다. `score.suggested_patches`의 `op`, `patch`, `reason`을 읽어 해당 작업 입력에 병합하고 재실행한다. `formframe tool describe --json`의 `x-cli.recipes`에 루프와 그립 예제가 있다.

### 메시 단순화, 텍스처 베이킹과 얼굴 애니메이션

`mesh-polish`는 절차적 CSG의 생모서리·생관통을 하이엔드 아티스트 마감 수준으로 다듬는다. `mode: "edge_bevel"`은 평면 평탄도를 100% 보존하면서 날카로운 엣지(`angle_deg` 이상)를 `bevel_radius`·`segments`(1 이상, 기본 2)로 모따기하고 가중 노멀을 재계산하며, `mode: "sdf_fillet"`(`"auto"` 포함)은 협대역 복셀 SDF·형태학적 필렛·Surface Nets·체적 보존 Taubin 스무딩으로 복합 접합부를 용접한다. `part_rules`(`*`/`?` 와일드카드·`preserve_sharp`)로 외곽/중간/날카로운 능선의 차등 베벨 위계를 제어하고 `grooves`(`plane_ring`·`collar_groove`·`line_groove`)로 파팅 라인 음각 홈을 판다. 5단계 마스터 모델링 폐쇄 루프(`make-model` → `mesh-polish` → `retopo` → `bake-maps` → `mesh-qa`·`shot`) 명세는 `tool describe --json`의 `x-workflows.master_modeling`과 `examples/master-modeling-polish-batch.json`에서 확인할 수 있다.

`retopo`는 삼각형 수를 줄인 모델을 GLB로 저장한다. 기본 모드인 `skin_aware`는 프리미티브마다 이차 오차를 기준으로 에지를 병합하며, `align_joint_loops`로 관절 본 축에 직교하는 변형 링을 우선 유지하고 `crease_angle_deg`로 하드서피스 모서리·분리 노멀을 보존한다. QEM 이후에는 UV 심(Seam)·Crease·경계·비다양체·스킨 웨이트를 보호하는 Delaunay 조건 기반 위상 Edge-Flip(`purify_slivers`, `edge_flip_iters`)과 체적 보존 Taubin($\lambda/\mu$) 스무딩으로 바늘형 삼각형을 정화하며, 전후 결과를 `purify_stats`와 `mesh_health_before`/`mesh_health`로 출력한다(`inspect`에서도 `mesh_health` 및 `compact: true` 이상 경고 `mesh_health_warnings`를 제공). `target_faces`는 목표 삼각형 수, `ratio`는 남길 비율(기본 0.5)이다. `joint_protect`의 기본값은 4, `smooth_iters`는 1이다. `instant_meshes` 모드는 외부 Instant Meshes로 리메시하며 `tool_path`로 실행 파일을 지정할 수 있다(`unwrap_uv`는 `skin_aware`와 같은 UV 아틀라스). 외부 도구로 재구성한 메시에는 같은 프리미티브에서 가장 가까운 원본 정점의 속성을 옮긴다. `preserve_skin`의 기본값은 `true`다.

`bake-maps`는 바인드 자세에서 정렬한 고해상도 모델을 저해상도 모델의 겹치지 않는 `TEXCOORD_0` 아틀라스에 투영한다. 기본색(`base_color`)·접선 공간 노멀(`normal`)·주변광 차폐(`ao`)뿐 아니라 부호 곡률(`curvature`, 중립 128 · 볼록 >128 · 오목 <128)과 단거리 오목 캐비티(`cavity`) 맵을 PNG로 구워 GLB에 넣는다. `edge_wear`(`strength`, `roughness_delta`, `metallic_delta`, `highlight_tint`, `cavity_occlusion`)를 주면 볼록 베벨 하이라이트/거칠기·금속감 변조와 오목 홈 어둡기, 표준 glTF `metallicRoughnessTexture`를 1스레드/멀티스레드 SHA-256 완전 동일하게 합성한다. `maps`로 맵을 고르고 `size`로 해상도(기본 512), `cage_distance`로 최대 투영 거리, `pad_px`로 경계를 확장할 픽셀 수를 정한다. `export_pngs: true`이면 PNG도 따로 저장한다. 두 작업을 잇는 배치 예제는 `tool describe --json`의 `x-cli.recipes.retopo_bake`에 있다.

모프 타깃의 위치·노멀 변화량은 스키닝 전에 적용된다. 눈을 깜박이게 하려면 `clip-edit`에 `"morph_keys":[{"node":"Face","target":0,"keys":[[0,0],[4,1],[8,0]],"curve":"ease_in_out"}]`를 넣는다. 타깃 인덱스는 0부터 시작하고 키의 프레임 번호는 작업의 `fps`를 따른다. `retarget`에 `"twist_bones":true`를 주면 이름으로 롤·트위스트 보조 본을 찾는다. `[{"source":"Forearm","twist":"ForearmTwist","ratio":0.5}]`처럼 직접 지정할 때 `ratio`는 보조 본에 배분할 축 회전 비율이다.

### 네발동물의 자세 복원과 정확도 검수

`triangulate`는 몸을 낮춘 네발동물의 앞다리와 뒷다리를 모두 검사한다. 몸통이 회전하면 몸통 방향을 기준으로 각 다리 체인의 좌우를 판별한다. 세 시점 이상에서 관측한 관절의 재투영 오차가 크면 시점을 하나씩 제외하고 다시 계산한다. `outlier_views_dropped`는 실제로 제외한 관측 수이며, 결과의 재투영 오차는 남은 관측을 기준으로 한다.

자동 리타기팅은 `back_middle` 관절과 중간 척추 본이 모두 있으면 둘을 연결한다. 좌우 허벅지와 귀 또는 눈의 위치로 몸통과 머리의 축 회전을 제한한다. `root.scale_pairs`는 보정 프레임에서 구간별 길이 비율의 중앙값을 구하고, 다시 구간 사이의 중앙값을 취한다. 추정한 본 매핑은 `rig.mapping`, 실제 적용한 배율은 `root_scale`에서 확인한다. 자동 매핑한 발은 `pole_space: "local"`을 사용하므로 보정 자세의 무릎 방향이 부모 본과 함께 회전한다. 직접 지정한 매핑의 기본값은 월드 좌표다.

```json
{"op":"score","model":"turn.glb","clip":"Turn","tracks":"tracks.json","views2d":"views.json","cameras":"cameras.json"}
```

`fps`에는 구워 낸 클립의 프레임률을 넣는다. 단독 요청의 `source_frames`에는 출력 샘플별 원본 프레임 번호를 배열로 넣는다. 배치에서만 앞 단계 `bake`의 결과를 `"source_frames":"@bake.result.source_frames"`로 참조할 수 있다. 소수 프레임에서는 두 관측 사이를 보간한다. 직접 작성한 `mapping`으로 자동 매핑을 대체할 수 있다. 모델·카메라 보정값·참조 관측은 같은 월드 좌표계와 배율을 사용해야 한다. `metrics.bone_dir_error_deg`와 `metrics.reproj_error_px`는 최대 오차를, `detail`은 평균·최대·샘플 수를 제공한다. `detail.worst_frames`는 각도 10도 또는 영상 거리 4픽셀을 한 단위로 환산해 오차가 큰 서로 다른 클립 프레임을 최대 다섯 개 표시한다. 가려진 관측은 집계에서 제외한다.

```json
{"op":"compare","model":"turn.glb","clips":[{"clip":"Turn","overlay":{"video":"source.mp4","cameras":"cameras.json","panel":"front","alpha":0.55,"skeleton":true}},"Turn"],"output":"review.mp4"}
```

위쪽 패널은 원본 영상에 투영한 메시와 골격을 합성하고 아래쪽 패널은 측면 자세를 보여 준다. 기본 자르기 범위는 원본 합성 영상에서 보정한 패널 경계다. 영상 너비가 이미 패널 너비와 같으면 패널 내부 좌표를 사용한다. 다른 구역을 보려면 `crop: [x0,width]`를 지정한다. 편집한 클립은 `overlay` 안에 `source_frames` 또는 `retime`을 넣어 원본 영상과 맞춘다.

`trails`의 `timeline: true`는 출력 프레임과 원본 프레임을 대응시켜 시점별 최대 오차를 기록한다. 부위별 `parts`에서 `worst_windows`의 시작·끝과 최대 오차를 확인하고, `color_mode: "error"`와 `hud: true`로 영상에서 해당 부위를 찾는다.

## 비동기 작업과 병렬 배치

기존 요청은 기본적으로 실행이 끝날 때까지 기다린다. 실행 요청에 `"async": true`를 넣으면 데몬이 요청 형식과 입력 경로를 확인한 뒤 `result`에 `status: "queued"`, `job_id`, `op`, `planned_output`을 반환한다. 파일을 만들지 않는 작업의 예정 경로는 `null`이다.

```json
{"op":"shot","model":"hero.glb","clip":"Walk","output":"walk.mp4","async":true}
```

같은 데몬에 `{"op":"job-status","job_id":"…"}`를 보내면 상태와 경과 시간을, 영상 렌더 중에는 완료 프레임 수도 확인할 수 있다. `job-wait`는 `job_id` 하나 또는 `job_ids` 배열을 받아 입력 순서대로 `jobs`를 반환한다. `"any":true`는 요청한 작업 중 하나가 완료·실패·취소되는 즉시 깨우며, 기본값은 모든 작업을 기다린다. `completed_ids`는 종료된 작업 ID를 입력 순서로 담고, `all_done`은 모두 종료됐는지 나타낸다. 대기 조건을 충족하기 전에 `timeout_ms`가 지나면 `timed_out`이 참이 된다. `job-cancel`로 취소를 요청한 뒤 `job-wait`에서 `canceled`를 확인하면 해당 작업의 정리가 끝난 상태다. `job-list`는 선택한 `status`로 목록을 거른다. 데몬은 스레드 수에 따라 1,024~4,096개 작업 레코드(보관 예산 적용)를 기억하며 재시작하면 기록이 사라진다.

배치의 `max_parallel`(1~256, 기본값은 스레드 수와 256 중 작은 값)로 동시 액션 수를 정한다. 각 액션은 고유한 이름·버전 조합을 사용한다. 배치는 단계의 `@id` 참조로 실행 순서를 정한다. 독립 단계는 `--threads` 범위에서 동적·병렬 실행하고 렌더 단계는 `--renders` 제한도 따른다. 응답 순서는 매니페스트와 같다. 단계에 `"only_if_pass":"@qa"`를 넣으면 앞선 QA의 `result.status`가 `pass`나 `ok`이거나 `passed`가 `true`일 때 실행한다. `warn`과 `fail`은 이유와 함께 `skipped`로 기록한다. 판정이 없는 결과를 참조하면 그대로 실행하고 `adjusted`에 `dependency_has_no_verdict`를 남긴다. `"async":true`인 단계는 별도 작업 ID를 받으며 완료 시 캐시 영수증을 쓴다. 비동기 단계의 결과를 참조하는 후속 단계에도 `"async":true`가 필요하다.

### 조명 큐, 카메라 트랙과 음악 비트

`shot.light_keys`는 오름차순 프레임 키를 받는다. 각 키의 `key_dir`, `fill_dir`, `rim_dir`은 월드 좌표에서 광원 쪽을 가리킨다. 방향은 구면 보간하고, 색·강도·`ambient`·`exposure`는 구간 시작 키의 `curve`에 따라 보간한다. 각 키에서 생략한 값은 앞 키의 값을 유지하고, 첫 키에서는 선택한 조명 프리셋(`atmosphere`가 있으면 그 태양 포함)을 따른다. 색은 선형 RGB이며 1이 흰색이다. HDR 플래시에는 1보다 큰 값을 쓸 수 있다.

`camera_out`과 `light_track_out`은 렌더와 같은 프레임 번호·시간을 기록한다. `passes: []`와 함께 쓰면 영상 출력 경로 없이 트랙만 계산한다. 기본 좌표계는 glTF이고 `track_space: "unity"`는 Z축을 반전한다. Unity 카메라 회전은 로컬 +Z가 target을 향하고 +Y가 up을 향하는 XYZW 쿼터니언이다. 배치 후속 단계에서는 `@shot_id.camera_track`, `@shot_id.light_track`으로 경로를 참조한다.

```json
{"op":"shot","model":"hero.glb","end_frame":30,"passes":[],"track_space":"unity","camera_out":"camera.json","light_track_out":"lights.json","light_keys":[{"frame":0,"exposure":0.2},{"frame":15,"key_color":[1,0.2,0.05],"exposure":3},{"frame":30,"exposure":1}]}
```

`{"op":"beat-detect","audio":"music.mp4","fps":30,"beats_per_bar":4}`는 PATH의 ffmpeg로 오디오 전체를 읽는다. `max_duration_s`를 주면 그 길이까지만 분석하고 자른 사실을 `adjusted`에 남긴다. `bpm`, `beat_period_s`, `confidence`와 함께 비트·마디 첫 박·온셋·강한 에너지 피크를 초와 프레임으로 돌려준다. `sensitivity`가 높을수록 약한 온셋도 잡는다. 배치에서 `@beats.result.downbeats_frames`로 컷 후보를 읽을 수 있다. 마디 시작은 반복되는 강세로 추정하며, 주기성이 검출되지 않으면 비트 그리드가 비어 있다.

Unity Animator의 Write Defaults를 꺼 두었다면 `retarget`, `clip-edit`, `align`, `root-motion`, `silhouette-fit`의 `keep_static_bones: true`로 정지 관절의 회전과 루트 관절의 이동을 바인드 포즈로 기록할 수 있다. 기본값은 false다.

### 영상 실루엣으로 포즈 보정하기

`silhouette-fit`은 `start`가 만든 카메라와 같은 구도의 영상에서 전경을 추출하고, 여러 시점의 겹침 비율(IoU)과 양방향 거리를 이용해 관절 회전과 루트 위치를 보정한다. `bones`로 움직일 관절을 좁히고 `fit_root: false`로 루트를 고정할 수 있다. `keyframes` 사이의 보정량은 부드럽게 보간한다.

```json
{"op":"silhouette-fit","model":"actor.glb","source_clip":"Raise","video":"source.mp4","cameras":"cameras.json","clip":"RaiseFit","output":"raise_fit.glb","panels":["side","q45","front"],"keyframes":[0,4,8,12],"auto_align_frames":true}
```

배경색은 패널 테두리에서 추정한다. 배경이 복잡하면 `bg_color`와 `bg_threshold`를 지정하거나 원본과 같은 크기·프레임 시각의 흰색 전경/검은색 배경 영상 경로를 `mask_video`에 넣는다. 작업 해상도 `work_size`는 기본 96, 최소 32이며 상한은 작업 메모리 예산이 정한다(최대 32767). 시간 대응을 알고 있으면 `source_frames` 또는 `retime`을 지정한다. 자동 정렬 결과는 `matched_source_frames`에 원본 영상의 프레임 번호로 기록된다.

`score`에 `video`와 `cameras`를 주면 `metrics.silhouette_iou_pct.value`에 패널·프레임 평균을 백분율로 기록한다. 기본 기준은 75% 미만 경고, 60% 미만 실패다. `detail.silhouette`에서 최저 프레임과 패널별 평균을 확인한다. `compare`의 `clips[].overlay`에 `video`, `cameras`, `panel`, `diff_silhouette: true`를 지정하면 초록은 겹친 영역, 빨강은 영상에만 있는 영역, 파랑은 모델에만 있는 영역을 나타낸다.

`score`의 `detail.silhouette.parts`는 머리, 위·아래 몸통, 네 팔다리, 꼬리를 구분한다. 정점마다 스킨 가중치가 가장 큰 본을 찾고, 깊이 검사로 각 패널에 실제로 보이는 픽셀만 집계한다. 부위별 IoU는 해당 부위 주변의 여백을 포함한 영역에서 계산한다. `coverage_pct`는 보이는 부위가 영상 전경에 들어간 비율이고, `boundary_err_px`와 `shift_xy_px`는 각각 전경까지의 평균 거리와 중심 차이(모델 − 영상)다. 단위는 보정된 패널의 픽셀이다. 프레임별 부위 지표도 기본 제공하며 `silhouette_parts: false`로 끌 수 있다.

`silhouette-fit`은 몸통, 머리, 팔다리, 꼬리 순서로 전체 윤곽과 부위별 윤곽을 함께 맞춘다. 예를 들어 `"part_weights": {"front_left": 2.0}`은 왼쪽 앞다리에 더 큰 비중을 준다. 커스텀 리그는 `"part_bones": {"head": ["Joint_07"]}`처럼 지정한다. `fit_ik`는 손·발 목표점을 움직여 인접한 두 관절을 함께 풀고, `warm_start`는 첫 해상도에서 이웃 키프레임의 보정량을 앞뒤로 전파한다. 패널이 세 개 이상이면 `robust_panels`가 중앙값보다 크게 어긋난 패널의 비중을 최저 0.25까지 낮춘다. 세 옵션은 기본으로 켜져 있다. 피팅 전후는 `parts_before`와 `parts_after`, 패널별 평균 가중치는 `panel_reliability.mean_weights`에서 확인한다.

### 4족 영상의 카메라 보정과 실루엣 피팅

기준 포즈와 영상 첫 프레임을 먼저 맞춘다. `calibrate-camera`는 패널마다 정사영 배율, 화면 중심, 좌우·상하 각도를 보정한다. `cameras`를 생략하면 영상 폭을 측면·사선·정면으로 나눈다. 모델의 기준 포즈는 기본적으로 idle 클립의 첫 프레임이며, `clip`, `frame`, `video_frame`으로 바꿀 수 있다.

```json
{"op":"calibrate-camera","model":"beast.glb","video":"h3.mp4","cameras":"initial.json","output":"calibrated.json"}
```

`silhouette-fit`에 보정된 카메라 파일을 전달한다. 기본값인 `root_first: true`는 관절을 고정한 채 루트의 이동과 회전을 먼저 맞춘다. 이후 루트를 고정하고 몸통과 팔다리를 조정한다. `pyramid: [96,256,512]`로 해상도를 지정하거나 `work_size: 512`로 자동 선택한다. 160 이하에서는 단일 해상도를 사용한다.

`views2d`나 `tracks`를 주면 관절 대응점이 좌우 구분을 돕는다. `mapping`으로 본 대응을 지정하고 `keypoint_weight`로 영향력을 조절한다. `symmetry_report`에는 좌우 교차 프레임과 몸통 회전 변화가 기록된다. `symmetry_weight`를 높이면 피팅 중에도 교차를 억제한다. 이름에 tail이 들어간 본은 마지막 해상도에서 꼬리 뿌리부터 끝까지 맞춘 뒤 역순으로 다듬는다. `tail_bones`로 순서를 지정하거나 `fit_tail: false`로 전용 보정을 끌 수 있다.

`score.detail.silhouette.per_frame[].panels`에서 IoU와 중심 오차를 함께 확인한다. `shift_xy_px`는 모델 중심에서 영상 중심을 뺀 값이며 원본 패널 픽셀 단위다. `per_panel`은 패널별 요약, `metrics.silhouette_shift_px.value`는 모든 프레임·패널의 최대 오차다. 최대 오차가 10px를 넘으면 경고, 22px를 넘으면 실패다. 첫 프레임에서 한 패널이라도 6px를 넘으면 카메라 보정을 우선 제안한다.

### 멀티뷰 영상에서 바로 모션 추출하기

리깅된 캐릭터와 보정된 멀티뷰 영상이 있으면 `silhouette-fit`은 2D 관절 좌표 없이 모션을 추정한다. `source_clip`을 생략하면 `from_video`가 켜지고, 영상의 각 프레임에 대응하는 포즈를 출력한다.

```json
{"op":"silhouette-fit","model":"actor.glb","video":"motion.mp4","cameras":"cameras.json","clip":"Capture","output":"capture.glb","bg_mode":"bilinear"}
```

`init_clip`과 `init_frame`으로 시작 자세를 지정한다. 기본값은 제공한 원본 클립, 자동 탐색한 Idle, 바인드 포즈(`@rest`) 순이며 시작 프레임은 0이다. `video_range: [10, 59]`처럼 양 끝을 포함한 구간을 선택할 수 있다.

두 개 이상의 시점에서는 Visual Hull(`use_hull`, 기본 해상도 `hull_res: 48`)로 몸의 이동과 팔다리 IK 목표를 추정한다. 직접 추출 모드에서는 관절 이름에 따른 회전 제한(`auto_limits`), 그림자 제거(`shadow_suppress`, 색도 허용치 `shadow_chroma: 0.065`), 회전 스무딩(`smooth_sigma: 0.8`), 접지 구간의 발 고정(`auto_foot_lock`)이 기본으로 켜진다. 배경 밝기가 위치에 따라 달라지면 `bg_mode: "bilinear"`를 사용한다. `bg_mode`, `shadow_suppress`, `shadow_chroma` 옵션은 `calibrate-camera`, `score`, `compare` 오버레이에서도 동일하게 지원한다. 결과의 `hull_seeded_limbs`는 채택한 Hull IK 후보 수이고 `auto_locked_foot_frames`는 발별로 고정한 프레임 수의 합이다.

## 비트 타임라인·2차 물리·직교 카메라

캐릭터에 맞게 클립·본·재질 이름을 바꾼다. `cloth_sway`를 쓰려면 [NeDO 실행 환경](CLI.md#nedo-천-시뮬레이션)을 준비하고 `FORMFRAME_NEDO_HOME` 또는 `~/.formframe/nedo-home.txt`에 경로를 설정한다. 화면을 CPU로 렌더해도 천 계산에는 CUDA가 필요하다. 천이 필요 없는 샷은 `cloth_sway`를 생략한다.

- 의상에 전용 재질을 지정한다. NeDO가 그 재질의 삼각형을 변형하고 같은 모델의 나머지 삼각형을 접촉 대상으로 사용한다. 조각별 고정 위치는 본 가중치로 정하며, 가중치가 없는 조각은 위쪽 가장자리를 고정한다. 모델에 `hips`, `forearm.L`, `hand.L`, `forearm.R`, `hand.R`이 있으면 자동으로 사용하며 각각 재지정할 수 있다.
- 배우별 `wind` 단위는 m/s이고 `cloth_sway.gravity` 기본값은 9.81 m/s²다. `"WindMode": "relative_air"`는 바람에서 애니메이션 정점 속도를 뺀 값을 사용하므로 `SkirtDrag`를 생략한다. 예전 치마·소매·비틀림 스프링 계수와 `SleeveSag`, `YawRateMax`는 삭제한다. 지원 필드는 `formframe tool describe --op shot --fields actors.cloth_sway --json`으로 확인한다.
- `shot`은 정점을 직접 변형한다. `clip-edit`의 `bake_physics`는 이 움직임을 보조 본의 회전으로 근사한다. 보조 본을 자동으로 찾지 못하면 `bake_physics` 아래에 `skirt_bones`, `sleeve_l_bones`, `sleeve_r_bones` 중 필요한 목록을 지정한다. 결과에서 `physics_baked.cloth_backend`가 `"nedo"`인지, `cloth_bones`가 몇 개인지 확인한다.

```json
{
  "op": "shot", "output": "march.mp4", "width": 960, "height": 540, "fps": 30,
  "actors": [{
    "model": "hero.glb",
    "beats": [
      {"t0": 0, "t1": 2, "clip": "Run", "loop": true, "to": [2, 0, 0, 45]},
      {"t0": 2, "t1": 3, "clip": "Idle", "crossfade_s": 0.15}
    ],
    "spring_chains": [{"Bones": ["scabbard_pivot"], "Hz": 2.6, "MaxBendDeg": 25}],
    "cloth_sway": {"material": "Cloak"}, "wind": [0.6, 0, 0]
  }],
  "camera": {"projection": "ortho", "ortho_scale": 3, "target": [0, 1, 0], "yaw_deg": 45, "pitch_deg": 30, "distance": 5},
  "follow_actor": {"actor": 0, "axes": [true, false, true], "damping_s": 0.15},
  "chapters": [{"t0": 0.1, "t1": 1.8, "text": "제1장", "subtitle": "Chapter 1"}]
}
```

비트의 위치는 배우 기준 좌표이며 네 번째 값은 Y축 회전각(도)이다. 시간이 겹치면 두 포즈·배치·모프를 겹친 구간에서 섞는다. 직교 카메라의 `ortho_scale`은 화면에 보이는 세로 길이다. 자막 크기는 최종 출력 픽셀 기준이다. `codec: "h264"`의 인코더 선택 순서는 [조립과 촬영](#조립과-촬영)에 있다.

## 액션 이펙트(VFX)와 멀티샷 컷신(edit)

다음 배치는 검을 휘두르는 샷과 반응 샷을 촬영한 뒤 H.264 MP4 한 편으로 묶는다. `hero.glb`의 클립·본 이름과 두 WAV 경로를 실제 에셋에 맞춘다.

```json
{
  "op": "batch",
  "root_dir": "./out",
  "actions": [{
    "name": "slash_cutscene", "version": "v1",
    "steps": [
      {
        "id": "s1", "op": "shot", "model": "hero.glb", "clip": "Slash",
        "width": 960, "height": 540, "fps": 30, "end_frame": 29,
        "quality": "balanced", "tonemap_mode": "agx", "bloom": {"threshold": 1, "intensity": 0.5},
        "hitstops": [{"t": 0.4, "duration_s": 0.09}],
        "vfx_trails": [{"bone": "hand.R", "tip_offset": [0, 0.9, 0], "t0": 0.2, "t1": 0.55}],
        "vfx_particles": [
          {"kind": "sparks", "attach": {"bone": "hand.R"}, "t0": 0.4, "count": 30, "seed": 7},
          {"kind": "dust", "pos": [0, 0.05, 0], "t0": 0.4},
          {"kind": "ring", "pos": [0, 0.05, 0], "normal": [0, 1, 0], "t0": 0.4}
        ],
        "dof": {"focus_actor": 0, "focus_bone": "hand.R", "aperture": 2}
      },
      {
        "id": "s2", "op": "shot", "model": "hero.glb", "clip": "Idle",
        "width": 960, "height": 540, "fps": 30, "end_frame": 29,
        "camera_keys": [
          {"frame": 0, "pos": [2, 1, 3], "target": [0, 1, 0], "curve": "step"},
          {"frame": 12, "pos": [-1, 1.2, 2], "target": [0, 1, 0]}
        ]
      },
      {
        "id": "cut", "op": "edit",
        "clips": [{"video": "@s1"}, {"video": "@s2", "transition": {"type": "fadeblack", "duration_s": 0.2}}],
        "audio_tracks": [{"audio": "bgm.wav", "loop": true, "volume": 0.3}, {"audio": "hit.wav", "start_s": 0.4}]
      }
    ]
  }]
}
```

`hitstops` 동안 배우와 2차 물리는 멈추고 파티클과 카메라는 계속 움직인다. `trail_s`는 검 궤적이 남는 시간이며, 파티클의 `size`는 시작·끝 반지름(m)이다. `gravity`는 Y축 가속도(m/s²)다. 전환은 들어오는 클립에 지정하며 양쪽 클립보다 짧아야 한다. `audio_tracks`를 생략하면 원본 클립의 소리를 유지하고 빈 배열을 주면 무음으로 출력한다.

`shot`과 `edit`의 MP4 출력은 기본적으로 `"encoding_profile": "quality"`를 사용한다. 이전 영상과 AAC 인코딩 설정을 재현하려면 `"encoding_profile": "legacy"`를 지정한다. 바이트 단위로 비교하려면 인코더, FFmpeg 빌드와 입력이 같아야 한다. 이전 설정에서 `shot`은 FFmpeg의 `-shortest`를 사용하므로 같은 입력에서도 실행할 때마다 AAC 종료 시점이 달라질 수 있다.

### 트레일과 파티클의 윤곽·텍스처

`vfx_trails[]`와 `vfx_particles[]`에서 `noise`(0~1)는 가장자리와 투명도를 흐트러뜨린다. 트레일에서는 진행 방향으로 가는 결이 이어지고 오래된 부분부터 끊어진다. `edge_color`는 0~1 RGB로 지정하며, 코어의 `intensity`와 별개로 알파 합성한다. 푸른 가산 코어에 어두운 윤곽을 더하면 어둠 번개(다크 라이트닝), 주황 코어에 붉은 윤곽과 노이즈를 더하면 불꽃 꼬리가 된다.

`texture`에는 작업 JSON 기준 상대 경로나 절대 PNG 경로를 쓴다. RGB는 색과 휘도 마스크, RGBA는 색과 알파 마스크로 사용하며 이중선형으로 샘플링한다. 트레일은 남아 있는 궤적 전체에 이미지 한 장을 펼친다. 디코딩 해상도는 샷의 `texture_max`를 따르며 생략하면 원본 크기를 유지한다. PNG 내용이 바뀌면 배치에는 새 `version`을 지정한다.

```json
{
  "vfx_trails": [
    {"bone": "hand.R", "noise": 0.75, "edge_color": [0.02, 0.02, 0.03], "color": [0.3, 0.7, 1], "intensity": 4}
  ],
  "vfx_particles": [
    {"kind": "bolt", "attach": {"bone": "hand.R"}, "target": [0, 0.1, 1.5], "jitter": 0.22, "branches": 3, "flicker_hz": 24, "seed": 17},
    {"kind": "decal", "pos": [0, 0, 1.5], "texture": "fx/circle.png", "noise": 0, "size": [0.1, 0.8], "life_s": 1, "rotation_deg": 15, "spin_deg_s": 90, "blend": "add"}
  ]
}
```

`bolt`는 시작점(`pos` 또는 `attach`)과 월드 좌표 `target`을 잇는다. 끝점을 방향과 거리로 지정할 때는 `dir`(기본 아래쪽)과 `length`(기본 3 m)를 쓴다. `jitter`(m, 기본 0.22), `branches`(기본 3), `flicker_hz`(Hz, 기본 24)가 굴곡, 갈래 수, 모양 갱신 주기를 정한다. 셋을 모두 0으로 두면 직선 레이저가 된다. 가산 코어의 후광은 `quality: "balanced"` 이상에서 `bloom`으로 조절한다.

`decal`은 `normal`(기본 [0, 1, 0])에 수직인 평면에 그린다. `size`는 시작·끝 반지름(m), `rotation_deg`는 초기 각도, `spin_deg_s`는 초당 회전각이다. PNG 없이 `noise: 0`이면 원판, 노이즈를 높이면 얼룩과 주변 방울이 생긴다. `noise`의 기본값은 `decal` 0.5, `smoke` 0.65, `ink_puff` 0.8이며 나머지 효과에서는 0이다. 회전 마법진처럼 PNG 원형을 그대로 살릴 때는 0을 지정한다.

## 라이선스

- **FormFrame** 본체 및 소스 코드는 [GNU Affero General Public License v3.0 or later (`AGPL-3.0-or-later`)](../LICENSE)와 [상업용 라이선스](../LICENSE-COMMERCIAL.md)의 **듀얼 라이선스**로 제공됩니다.
- **생성 결과물 자유 사용 (인디 게임·상업 영상)**: FormFrame으로 생성한 결과물(3D 모델/GLB, 베이크 텍스처, 렌더링 이미지·영상, 모션·카메라 트랙)에는 AGPL이 적용되지 않으며, 비공개 상업용 게임(스팀·모바일·콘솔)과 상업 영상에 자유롭게 사용할 수 있습니다.
- **로컬 CLI / 로컬 IPC 호출 경계**: 수정하지 않은 `formframe` 바이너리를 로컬에서 별도 CLI 서브프로세스 또는 로컬 JSON IPC로 호출만 하는 경우(크레이트 링크, 바이너리 재배포, 네트워크/SaaS 노출 제외) 호출 스크립트·도구에는 AGPL-3.0이 확장되지 않으며, 링크·임베딩·재배포·네트워크/SaaS 백엔드 운영은 AGPL-3.0(제13조 포함) 또는 [상업용 라이선스](../LICENSE-COMMERCIAL.md) 대상입니다.
- **오픈소스 (`AGPL-3.0-or-later`)**: 누구나 무료로 사용·수정할 수 있으나, 네트워크/SaaS 서비스 형태로 제공하는 경우에도 제13조에 따라 수정 소스 코드 공개 의무가 적용됩니다.
- **상업용 라이선스**: 비공개 SaaS/클라우드 서비스 운영이나 사내·상용 제품 내 폐쇄형 임베딩/재배포 등 AGPL-3.0 공개 의무 면제가 필요한 경우 [LICENSE-COMMERCIAL.md](../LICENSE-COMMERCIAL.md)를 확인하거나 `skue1004@gmail.com`으로 문의하세요.
- **이전 버전**: `v0.2.0` 태그까지의 커밋은 MIT로, 그 직후 잠시 GPL-3.0-or-later로 공개되었으며 각각 공개 당시의 라이선스를 유지합니다. 자세한 내용은 [Prior Versions](../LICENSE-COMMERCIAL.md#prior-versions)를 참고하세요.
- 서드파티 외부 실행 바이너리 고지는 [THIRD_PARTY_NOTICES.md](../THIRD_PARTY_NOTICES.md)를 참고하세요. 외부 PR 기여 시에는 [CLA.md](../CLA.md) 동의가 필요합니다.


## 좁은 공간 지지·천 연속성·프레임 급변 QA 및 provenance

- **좁은 공간 도달·발 교대·머리 여유 검증 (`score.support_checks`, #55)**: `shot`·`clip-edit`의 `ik_report`와 `clip-edit`의 `reach_report`(`reach_ik` 사용 시)로 도달 불가와 관절 한계를 구분한다. 자세마다 무릎 방향이 다르면 `ik_targets` 항목을 나누어 `from_frame`/`to_frame`과 `pole`을 지정한다. `op: "score"`의 `support_checks`로 스키닝 후 정점과 `box`/`point`/`external` 표면 간 거리(mm)를 측정한다. `contact` 모드는 `first_contact_frame`·`liftoff_frame` 및 `support_handoffs`(`overlap_frames`, `double_airborne_frames`)를 나란히 보고하며, `clearance` 모드는 경계 상자 중첩 후보(`aabb_only_false_positive_frames`)와 실제 표면 여유(`min_surface_gap_mm`)를 분리해 판별한다. 닫힌 `external` 메시는 속이 찬 물체로 보고 파고든 깊이(`max_surface_penetration_mm`)를 잰다. 열린 메시는 안팎이 없어 판정할 수 없으면 `UNMEASURED`로 표시한다. `part`에는 `chest` 같은 신체 역할도 쓴다.
- **구운 천/끈 연속성·봉제선 간격 검사 (`score.cloth_checks`, #56)**: 안정화 직후 잔류 속도(`settle_end_frame`), 고정·해제 전후 정점 변위(`transition_frames`), 삼각형 변 최대 늘어남 비율(`max_edge_stretch_ratio`), 분할 끈·패널 경계 간격(`seam_meshes`, `max_gap_mm`)을 검사한다. 분할 렌더에서는 이전 구간 끝 정점 상태(위치·속도)를 넘겨 재파지/재시뮬레이션한다.
- **배우 공간 단프레임 급변·자기 관통 및 렌더 일치 (`score.jump_checks`, `provenance`, #57)**: `score`는 카메라 컷에 영향받지 않는 배우 로컬 공간 관절 단프레임 이동(cm)·회전(°) 피크(`detail.frame_jumps`)와 `provenance`(`model_sha256`, `clip`, `frame_range`)를 함께 반환한다. `batch`에서 `jump_checks` 게이트가 통과할 때만 `only_if_pass`로 `shot`을 실행하고 `shot` 결과의 `provenance` 해시와 대조한다.
