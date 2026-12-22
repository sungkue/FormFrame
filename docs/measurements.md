# FormFrame 측정 사전

[엔진 구조](ARCHITECTURE.md) · [조회 예제](#조회-예제) · [공간·카메라](#공간카메라) · [물리](#물리) · [모델링·메시·리깅](#모델링메시리깅) · [동작·행동·표정](#동작행동표정) · [재질·조명·환경](#재질조명환경) · [VFX·UI](#vfxui) · [음향·편집](#음향편집) · [운영·비용](#운영비용)

## 기능 조회부터 실행 근거까지

1. **조회**　사용할 실행본에서 `formframe tool search fsi_2way --json`으로 정식 경로를 찾는다. 일반판에는 이 확장의 등록 경로가 없다. 전체 응답의 `more`에서 다음 조회를 확인한다. 경로만 빠르게 볼 때는 `formframe tool search fsi_2way --compact --json`을 쓴다.
2. **등록**　`formframe tool controls --op shot --json`의 `addins.terra_fsi.registered`는 작업이나 필드 하나만 등록돼도 참이다. 각 경로를 따로 확인한다. 단순 조회에서 실행 권한은 미확인이다.
3. **실행 조건**　Pro의 독립 계산은 `formframe tool describe --op terra-fsi --with-result --json`, `shot.terra_fsi` 입력은 `formframe tool describe --op shot --fields terra_fsi --json`으로 확인한다. `--op`을 바꿔 `score.terra_fsi`의 물리 품질 검사와 `framing-qa.terra_fsi`의 입력 등록도 확인한다. 후자의 등록만으로 물리 계산을 단정할 수 없다. 모델·프레임 범위·솔버·장치 조건을 대조한다. 한 샷에서 `direct.physics`와 `terra_fsi`를 함께 쓸 수 없다.
4. **측정과 비용**　Pro 샷의 [물리 사건](#물리)은 `result.terra_fsi.physical_events`에서 확인한다. 사전 실행의 샷 미리보기에는 이 렌더 요약이 없다. 렌더 패스가 있을 때 `result.cost.render.work`는 렌더 작업량 추정치다. 실제 실행은 `result.renderer`와 [처리·대기 시간](#운영비용)을 대조한다. `metrics.wall_s`에는 물리 계산 외의 처리와 대기도 포함된다.

**젖은 컵이 기울어 물이 쏟아진다면**　[손과 컵의 거리·접촉·마찰](#물리)을 먼저 확인한다. `direct.physics`를 켠 샷에서 최상위 `applied:true`를 생략하면 접촉 횟수와 적용 마찰계수는 **미측정**이다. 일반판 `shot.vfx_fluid_2d`는 단방향 효과라 물이 컵에 가하는 반력 계산은 **미지원**이다. Pro의 `water.swe`는 2차원 천수 모델이므로 컵 안의 3차원 자유표면이나 손에 전달된 힘을 입증하지 못한다. 날씨를 설정한 Pro 렌더의 `result.terra_fsi.surface_roughness_scale`은 표면 거칠기 배율이다. 반사는 실제 화면에서 확인하고, 물막으로 마찰이 달라졌는지는 별도 근거가 있을 때만 판정한다.

## 판정 순서

1. 요청의 작업·모델·배우 ID, 시간축, 렌더러와 패스를 확인한다. 응답의 `error`, `adjusted`, `metrics.warnings`와 실제 `result.renderer`를 먼저 읽는다. 장치 폴백이나 생략이 있으면 실제 조건을 따른다.
2. 같은 대상·구간의 표본만 연결한다. `frames_report.f[i]`는 행 i가 가리키는 출력 프레임이다. 각 표의 `cols`에서 열을 찾는다. 사건의 `time_s`와 `video_s`, 배우 시간과 출력 시간은 다를 수 있다. 샷 범위·fps·속도 변화와 정지 구간을 확인한다.
3. **실측**은 해당 단계에서 엔진이 직접 읽거나 계산한 값이다. 물리 솔버의 실측은 그 모델 안에서만 유효하다. **추정**은 대리 지표를 쓴 값이다. 가능한 값이지만 이번 표본에서 얻지 못했으면 **미측정**, 해당 생산자가 제공할 수 없으면 **미지원**, 대상이나 현상이 성립하지 않으면 **해당 없음**으로 이유를 붙인다. 수치 0은 열과 표본이 있고 실제로 0을 기록했을 때만 쓴다.
4. 요약은 대상·구간, 작동한 현상과 연결 방향, 관측값·단위, 생략·근사·미수렴 여부만 남긴다. 상세 근거에는 작업·결과 경로, 열·행, 모델·기본값 출처와 표본 범위를 둔다. 잔차나 수지 오차가 없으면 수렴 여부를 단정하지 않는다. 값이 끊긴 연결만 보류한다.

## 조회 예제

아래 각 줄을 빈 작업 폴더에서 한 번의 `formframe stream --threads 2 --json` 표준 입력으로 보낸다. 첫 줄이 모델을 만들고 둘째 줄이 한 장을 그린다. 마지막 두 줄은 같은 장면의 저장된 응답에서 상세 근거와 전체 응답을 차례로 읽는다. [실행 검사](../tests/stream.rs)에서 같은 입력을 사용한다.

```jsonl
{"jobs":[{"op":"make-model","parts":{"body":{"mat":"steel","box":{"size":[1,1,1]}}},"output":"box.glb"},{"op":"make-model","parts":{"body":{"mat":"steel","box":{"size":[3,3,0.2]}}},"output":"wall.glb"}],"pick":["bbox.size_m"]}
{"jobs":[{"op":"shot","renderer":"cpu","width":160,"height":90,"fps":24,"frame":0,"floor":false,"passes":["rgb"],"camera":{"pos":[0,0,5],"target":[0,0,0],"fov_deg":60},"actors":[{"model":"box.glb","label":"box"},{"model":"box.glb","label":"far","offset":[1000,0,0]},{"model":"wall.glb","label":"wall","offset":[0,0,2.5]}],"frames_report":{"subject":"box","actors":["far","wall"]},"output":"shot.png"}],"pick":["frames_report.f","frames_report.actors.cols","frames_report.actors.box.0","frames_report.actors.far.0","frames_report.occ"]}
{"get":0,"pick":["frames_report.world.actors.far.0","frames_report.span.far","preview.frames_report"]}
{"get":0}
```

- 실행 응답의 `retained:true`를 확인한다. 같은 프로세스에서 다음 작업 묶음을 보내기 전에 0부터 시작하는 `get` 행 번호로 조회한다. 보존 한도는 클라이언트 작업 메모리 예산이며, 저장한 입력과 펼친 `defaults`도 같은 예산을 쓴다. 보존 실패·오류가 나면 이전 결과를 이번 값으로 쓰지 않는다.
- `pick` 경로는 `result` 아래에서 시작한다. 배열은 숫자 인덱스로 지정한다. 응답은 점을 포함한 경로를 그대로 키로 쓴다. 일반 경로를 우선하고, 없으면 점이 들어간 가장 긴 ID를 찾는다. 표의 `[]`와 `<label>`은 설명용이다. 실제 요청에는 숫자와 이름을 넣는다. 축약 응답에서 `metrics.warnings`는 행 최상위 `warnings`가 된다. `renderer`는 명시해 선택하거나 `pick` 없는 `get`으로 전체 `metrics`와 함께 확인한다.
- 프레임 0의 `box`는 `cov=0`, `vis=0`, `occ=[[0,"box","wall",1]]`이다. 화면 안의 모든 검사 표본에 벽이 기록됐다. `far`의 화면 행은 `null`이지만 월드 위치는 [1000,0,0] m이고 `span.far.off`가 [0,0] 구간을 가리킨다. 실제 렌더에서 사전 실행 경로인 `preview.frames_report`는 `missing`에 들어간다. 세 결과를 구분한다.
- 이미 생성한 UI 측정 파일에는 `formframe tool facts ui.json --json`으로 표를 확인한 뒤 `formframe tool facts ui.json exposure 0:0 ui.layers.0.group.layers.0 --json`처럼 존재하는 표·양끝 포함 프레임 범위·ID만 지정한다. 일반 작업 응답과 물리 사건 파일은 이 형식을 쓰지 않는다.

아래의 작업별 경로는 `result` 기준이다. 최상위 응답·저장 파일·CLI 도구는 따로 표시했다. 소스 경로 중 `crates/`는 유료 FormFrame-Pro 저장소 기준이며 공개 저장소에는 없다. Pro 경로는 해당 확장과 기능이 활성화된 빌드에만 적용된다.

### 공간·카메라

| 질문 | 생산자와 결과 경로 | 대상·단계·단위·표본 | 판정과 누락 사유 |
|---|---|---|---|
| 화면 안에 있는가? | `shot`의 `frames_report.actors.<label>[i]`, `frames_report.world.actors.<label>[i]`, `frames_report.span.<label>.off` · `src/shot/sensors.rs` | 프레임별 표본 상자 `x0,y0,x1,y1`은 왼쪽 위 원점, 화면 0~1. 월드 위치(m)는 골반 또는 배치 원점 | **추정** 투영 상자. 화면 안 표본이 없으면 행이 `null`이다. 좌표·카메라·표본 범위로 이탈 여부를 확인한다. 목록에서 빠진 대상은 **미측정** |
| 무엇이 가렸는가? | `shot`의 `frames_report.actors.cols` 중 `cov`, `vis`와 `frames_report.occ[]` · `src/shot/sensors.rs`, `src/shot/frames.rs` | CPU RGB의 전체 픽셀 중 불투명 배우 슬롯의 비율, 화면 안 표본의 3×3 이웃에서 자기 슬롯을 찾은 비율. 가림 행은 [프레임, 대상, 가린 상대, 화면 안 표본 대비 비율] | **실측** 해당 슬롯과 표본에 한정한다. 자기 슬롯이 없고 다른 불투명 슬롯이 확인된 위치만 상대를 기록한다. GPU·사전 실행의 배우별 픽셀 값은 **미측정** |
| 머리와 전신은 얼마나 보이는가? | `shot`의 `frames_report.actors.cols` 중 `head_in`, `h_frac`, `fg_cover`, 컷별 `coverage.rows[]` · `src/coverage.rs` | 머리 장식 포함 머리 상자의 화면 내 비율과 앞쪽 표본 비율의 곱, 화면 안 전신 상자 높이 비율, 더 가까운 다른 배우가 덮은 전체 화면 비율(64×36 격자). 삽입 컷을 제외하고 컷별 표본 중 `head_in` 최소, 동률이면 `fg_cover` 최대, 이어 `h_frac` 최소인 프레임 `f`를 확인한다. | **추정** 기하 기준. `face`는 카메라 방향각(도)이다. 머리 역할이 없으면 머리 지표는 **해당 없음**. 얼굴 픽셀 점유율과 배우 시야는 이 표에서 **미지원** |
| 누구와의 거리인가? | `shot`의 `frames_report.actors.cols` 중 `dist`, `acting.stage.rows[]`의 `dist_m`, `coverage.rows[]`의 `dist_m` · `src/shot/sensors.rs`, `src/staging.rs` | 순서대로 카메라와 배우 표본 평균점의 거리(full 또는 사전 실행), 최초 배치 두 골반의 XZ 거리, 컷 시작 초점 거리(m) | **실측** 각 기준점에 한정한다. 같은 행의 월드 좌표로 계산한 두 배우의 거리는 반올림된 기준점 간 **추정**이다. 표면 사이 최단거리는 **미측정** |
| 카메라 이동과 구도가 어떻게 바뀌었나? | `framing-qa`의 `frames_checked`, `coverage_pct`와 `tool camera-motion`의 최상위 `shots[].distance_m`, `frames[].speed_m_s` · `src/framing.rs`, `src/cli/camera_motion.rs` | 검사 프레임의 투영 상자 점유율(%)과 컷별 카메라 이동 거리(m) 또는 지정 프레임의 속도(m/s) | **추정** 구도 상자. **실측** 입력 카메라 트랙. 컷 전환과 속도 결측을 구분한다. 화면 중심 이동 `mv`만으로 관절의 움직임은 **미측정** |

RGB가 없거나 `frames_report:false`이면 보고서가 없다. RGB 사전 실행에 `frames_report:{}`를 명시하면 `preview.frames_report`의 기하와 상자 겹침(`ovl`)을 볼 수 있다. GPU도 기하 열을 제공하지만 배우 픽셀 식별 열은 빠질 수 있다. 표본에 머리 역할이나 앞쪽 배우가 없으면 관련 열도 빠질 수 있다.

재질 키로 숨긴 메시도 기하 상자에 남을 수 있다. `cov=vis=0`인데 가림 상대가 없다면 해당 배우 시간의 `material_keys`, 대상 재질 이름, 전역·배우별 적용 순서를 확인한다. 첫 키 이전에도 첫 상태를 쓴다. 같은 장면의 표시 여부만 바꿔 픽셀을 대조하기 전에는 원인을 확정하지 않는다. 관련 검사는 [센서](../tests/thin_w3a_sensors.rs)와 [재질 키](../tests/temporal_continuity.rs)에 있다.

### 물리

| 질문 | 생산자와 결과 경로 | 대상·단계·단위·표본 | 판정과 누락 사유 |
|---|---|---|---|
| 손이 컵에 얼마나 가까웠나? | `shot` → `proximity_report[].min_distance_m`, `proximity_report[].min_distance_frame`, `proximity_report[].enter_count` · `src/shot_world.rs` | 트리거별 추적점과 기준점의 월드 거리(m), 최근접 프레임과 진입 횟수. 프레임 0부터 종료까지라 출력 시작 전도 포함 | **실측** 두 점의 거리. 접촉 여부는 **추정**에 그침. 트리거 미설정은 **해당 없음** |
| 새 접촉은 몇 번이고 마찰계수는 얼마였나? | `shot` → `applied.physics.contacts`, `applied.physics.impacts`, `applied.physics.columns`, `applied.physics.bodies` · `src/shot/direct_dynamics.rs` | `direct.physics`가 `applied.physics.frames` 구간에서 감지한 새 접촉과 기록한 충돌 횟수. 배우별 행은 열 이름에 맞춰 질량(kg)과 마찰계수(무차원) 확인 | **실측** 솔버의 접촉 시작 횟수와 적용값. `applied` 미요청은 **미측정**, `applied.physics=false`는 **해당 없음**. 지지 하중·접선 충격량 이력은 **미지원** |
| 어느 상대와 충돌했고 충격량은 얼마인가? | `shot` → `events[].kind`, `events[].actor`, `events[].other`, `events[].time_s`, `events[].video_s`, `events[].impulse_ns` · `src/shot/world.rs`, `tests/physical_material.rs` | `kind=impact`만 선택. 출력 구간의 충돌별 충격량(N·s), 프레임 0 기준과 영상 시작 기준 시각(s) | **실측** 기록된 충돌만 해당. `min_speed` 미달도 빠지므로 누락만으로 무접촉 판정 불가. `enter`·`exit`는 근접 사건. 순간 최대 힘(N)은 **미지원** |
| 본 스프링 계산이 제한되거나 초기화됐나? | `shot` → `physics_guards[].actor`, `physics_guards[].speed_capped_steps`, `physics_guards[].reset_steps` · `src/physics.rs`, `src/shot/report.rs` | 배우별 본 스프링 계산 중 속도 제한·초기화가 발생한 스텝 수 | **실측** 양수인 항목만 반환. 해당 솔버가 비활성인 배우는 **해당 없음**. 행 누락만으로 전 구간 안정성을 판정할 수 없음 |
| 이불이나 천이 몸을 뚫었나? | `shot` → `drape[].inside_max`(0이어야 함), `min_gap_mm`, `stretch_pct`(실 100가닥 중 99가닥이 이 값보다 덜 늘어남), `rest_speed_mps`(시작 전 멈췄는지) |
| NeDO가 천을 계산했나? | `shot` → `cost.physics.cloth_backend`, `cost.physics.cloth`, `cost.physics.sim_s` · `clip-edit` → `physics_baked.cloth_backend`, `physics_baked.cloth_bones`, `physics_baked.guards.cloth_clamped_bone_frames` · `src/physics.rs` | 활성 백엔드는 `"nedo"`. 샷은 천 리그 수와 본 스프링을 포함한 물리 계산 시간(s), 베이크는 대상 본 수와 회전을 45도로 제한한 본·프레임 수 | **실측** 시간은 샷 전체 물리 계산의 합. 천 단독 시간과 접촉 정확도는 **미측정**. 보조 본이 없으면 천 움직임을 본으로 내보낼 수 없음 |
| 메시가 어디서 얼마나 겹쳤나? | `score` → `mesh_penetrations[].pair`, `mesh_penetrations[].max_depth_cm`, `mesh_penetrations[].peak_frame`, `mesh_penetrations[].frame_ranges` · `src/quality/score_report.rs`, `tests/penetration_and_grip_qa.rs` | 검사한 메시 쌍과 클립 프레임. 기준 자세의 겹침을 뺀 최대 깊이(cm), 정점 프레임과 검출 구간 | **실측** 검사 표본의 기하학적 겹침. 검사 미실행·제외 프레임은 **미측정**. 연속 접촉 시간이나 충돌력을 뜻하지 않음 |
| Pro 연성 계산에서 연체가 얼마나 늘어났나? | Pro `shot` → `terra_fsi.max_strain`, `terra_fsi.substeps_evaluated`, `terra_fsi.stable` · `crates/pro-terra-fsi/src/lib.rs`, `crates/pro-terra-fsi/src/xpbd.rs` | 베이크된 프레임과 연체 모서리 전체에서 원래 길이 대비 양의 신장률 최댓값(무차원). 계산한 서브스텝 수는 별도 | **실측** `stable`은 유한값 검사. 연체가 없으면 최댓값이 0이어도 **해당 없음**. 장력(N)·수렴 판정은 이 값으로 **미지원** |
| Pro 강체 충돌에서 어느 단계가 속도를 바꿨나? | Pro `shot` → `terra_fsi.physical_events[]`, `terra_fsi.rigid_impact_samples[]`, `terra_fsi.more_rigid_impact_samples` · `crates/pro-terra-fsi/src/lib.rs`, `crates/pro-terra-fsi/src/gate.rs` | 배우 시간의 물리 사건 최대 64건. 강체 표본 최대 4건에서 `target`, `phase`, `actor_time_s`(서브스텝 종료 s), `dv_mps`(월드 속도 차의 크기 m/s) 확인 | **실측** 선택된 표본. 충돌이 없으면 표본 배열 생략. 사전 실행은 렌더 요약 **미측정**. 시간 변형 후 출력 시각은 `marks.rows`와 대조 |

#### 컵이 왜 미끄러졌는가

이미 수행한 `shot`이 `applied:true`와 필요한 출력을 담고 있다면 같은 세션에서 다음 순서로 조회한다. `applied.physics.impacts`에서 충돌 수를 확인한다. `events.0`은 첫 사건이 컵 충돌인 예다. 다른 사건이 먼저라면 `events_out` 파일이나 `events` 배열에서 `kind=impact`이고 `actor` 또는 `other`가 `cup`인 행을 찾아 `events.0`의 0을 해당 인덱스로 바꾼다.

```jsonl
{"get":0,"pick":["applied.physics.method","applied.physics.limits","applied.physics.frames","applied.physics.contacts","applied.physics.impacts","applied.physics.columns","applied.physics.bodies","events.0","physics_guards"]}
{"get":0,"pick":["frames_report.f","frames_report.world.actors.cup","trajectory_out","events_out","proximity_report"]}
```

- `applied.physics.bodies`의 `actor`는 요청 순서의 번호다. 최상위 모델이 있으면 그 모델이 0번이다. `events[]`의 배우는 라벨이므로 번호와 연결한 뒤 충돌 행의 `actor`, `other`, `frame`, `time_s`, `video_s`, `surfaces`를 먼저 맞춘다. `speed_mps`는 충돌 법선 방향의 접근 속력이다. 동적 물체끼리 충돌할 때 `pos`는 보정 후 두 구의 중점 또는 두 상자의 접촉 영역 중심이다. 실제 메시의 접촉면이나 법선 벡터는 여기서 알 수 없다.
- 수직으로 쌓인 물체가 함께 멈추면 새 충돌의 `impulse_ns`에 그 계산 단계에서 전달된 법선 충격량이 포함된다. 같은 높이의 여러 받침에는 균등하게 배분한다. 계속 받치는 무게를 매번 새 충돌로 기록하지 않는다. 내부 접촉과 바닥 충돌을 더하면 같은 충격량이 중복될 수 있다.
- `impact`는 출력 구간에 속한 충돌만 담는다. `enter`·`exit`는 0프레임부터의 이력이므로 시작 전 사건의 `video_s`는 음수다. 프레임 f의 이미지는 구간 `[f/fps, (f+1)/fps)`의 시작 모습이다. 60fps에서 0.499초의 충돌은 29번에 기록되며 이미지는 29번과 30번을 함께 확인한다.
- 축에 정렬된 상자는 회전하지 않는다. 좁은 턱에 일부만 걸쳐도 지지되며 무게중심이 밖으로 나가도 기울지 않는다. 계산 단계 끝에 겹친 상자는 직전 위치에서 마지막으로 통과한 면을 기준으로 충돌을 푼다. 한 단계 안에 턱을 완전히 통과하면 충돌을 놓칠 수 있으므로 `substeps`를 높여 다시 비교한다.
- 보고서가 성긴 구간은 기존 `trajectory_out` 파일의 `frames[].actors.cup.pos`와 대조한다. 궤적은 배치 원점, `frames_report.world`는 골반 우선이므로 기준점이 같을 때만 두 위치를 직접 비교한다. 첫 접촉과 손을 놓은 시각이 같은지는 별도로 확인한다. 추적점 거리만 있으면 손의 구속 해제, 지지 하중, 접선 방향 힘은 미확인이다.
- `direct.physics`에서 두 동적 물체의 마찰계수는 두 계수의 기하평균이다. 고정 충돌체에 닿을 때는 움직이는 물체의 계수를 쓴다. `colliders[].surface` 이름은 사건의 표면쌍과 효과 선택에 쓰인다. `physical_material` 기본값과 `direct.physics.friction` 재지정은 `applied.physics.bodies`의 실제 계수로 확인한다.
- 원인 대조가 필요할 때만 같은 초기 속도·궤도 조건에서 마찰계수 하나를 바꾸고 접촉 후 변위를 비교한다. 광원 → 차폐·흡수 → 온도·물막 → 마찰 변화, 유체 → 반력 → 강체 운동은 각 단계가 계산되고 다음 단계에서 실제 소비됐다는 근거가 있을 때만 연결한다. `applied`에 조명과 물리가 함께 있어도 열·젖음·반력 이력이나 수지 오차가 없으면 그 지점부터 원인은 미확인이다.

### 모델링·메시·리깅

| 질문 | 생산자와 결과 경로 | 대상·단계·단위·표본 | 판정과 누락 사유 |
|---|---|---|---|
| 설계한 치수가 저장본에서도 유지됐는가? | `make-model`의 `preview.bbox.size_m`, `bbox.size_m`과 저장한 GLB를 `deep:true, compact:true`로 읽은 `inspect`의 `bounds_min`, `bounds_max` · `src/modeler/layout.rs`, `src/modeler/publish.rs`, `src/inspect.rs` | 전체 모델의 정지 자세, XYZ축별 길이(m). 저장본은 같은 축에서 최댓값과 최솟값의 차이를 비교한다. | **추정** 부품 배치 사전 실행의 경계. **실측** 생성한 메시의 경계. 저장본을 읽지 않으면 보존 여부는 **미측정**이다. 빠른 검사는 위치 접근자의 경계값을 변환한 추정이다. |
| 메시의 어느 부분을 검사했는가? | `mesh-qa`의 `topology.boundary_edges`, `topology.part_issues[]`, `uv_qa.uv_overlap_ratio`, `not_applicable[]` · `src/mesh_qa.rs` | 정적 메시의 경계 모서리 수, 부품별 문제 수, UV 겹침 비율. 상세 부품 행은 일반 응답에서 읽는다. | **실측** 경계 모서리 수. UV가 없으면 겹침 검사는 **해당 없음**이다. 축약 응답에서 부품 행이 빠져도 결함 0건으로 읽지 않는다. |
| 참조 이미지와 외곽선이 얼마나 다른가? | `shape-diff`의 `silhouette_iou`, `contour_chamfer_px`, `views[].silhouette_iou` · `src/shape_diff.rs` | 비교 시점별 실루엣 교집합과 합집합의 비율, 윤곽 거리(px). 최상위 값은 비교 시점의 평균이다. | **실측** 지정한 투영 영상에서의 차이. 보이지 않는 면은 **미측정**이다. 시점별 행은 여러 시점을 비교한 일반 응답에서만 제공한다. |
| 관절을 비틀면 어느 정도 찌그러지는가? | `rig`의 `rig_qa.tested_joints`, `rig_qa.max_volume_collapse_pct` · `src/autorig/qa.rs` | 시험한 관절 수와 정지 자세 대비 국소 면적·평균 반경 제곱의 감소율 중 가장 큰 값(%). | **추정** 비틀림에 따른 국소 수축이다. 실제 체적 손실과 전체 동작 중 손실은 **미측정**이다. `rig_qa`를 요청하지 않았거나 시험 관절이 없으면 수축 여부를 판정하지 않는다. |

관련 검사는 `tests/make_model.rs`, `tests/modeling_qa_and_diagnostics.rs`, `tests/autorig_pipeline.rs`에 있다.

### 동작·행동·표정

| 질문 | 생산자와 결과 경로 | 대상·단계·단위·표본 | 판정과 누락 사유 |
|---|---|---|---|
| 카메라와 무관하게 관절이 움직였는가? | 저장을 수반한 모션 편집의 `motion_diff.bones[].arc_m`, `motion_diff.bones[].peak_vel_mps` · `src/server.rs`, `src/motion_diff.rs` | 저장한 클립에서 보고된 뼈별 표본 간 이동 거리의 합(m), 최고 속도(m/s). 클립의 모든 프레임을 표본으로 쓴다. | **실측** 클립의 관절 위치 표본에서 계산한다. 표본 사이의 최고 속도와 화면 내 카메라 이동량은 **미측정**이다. |
| 대사 사이에 배우도 멈췄는가? | `shot`의 `acting.lines.rows[]`에서 `who`, `start`, `end` 열. `sample`의 `rows[]`에서 `f`, `b`, `speed` 열과 `space`, `fps` · `src/acting/mod.rs`, `src/sample.rs` | 발화 계획은 출력 시간(초), 뼈의 속도는 요청 프레임과 뼈별 m/s다. 클립은 모델 좌표, 배우는 월드 좌표다. | **추정** 대본상 발화 구간. **실측** 선택한 동작 표본의 속도. 시간 기준이 다르거나 샷의 IK·물리가 반영되지 않으면 최종 자세의 정지 여부는 **미측정**이다. |
| 행동의 목표에 손과 시선이 닿았는가? | `shot`의 `acting.items.rows[]`에서 `gaze_err_deg`, `hand_err_m` 열 · `src/acting/mod.rs` | 대상이 있는 행동별 시선 각도 오차(도)와 손목에서 행동별 목표까지의 거리(m). 시선은 주동작 종료 시점, 손은 정착 시간을 반영한 시점이다. | **실측** 연기 시간축에서 후속 물리·트리거 시선 처리를 하기 전의 자세 기준이다. 대상이 없는 항목은 **해당 없음**이다. 손목 오차만으로 물리 접촉을 판정할 수 없다. |
| 연기 중 두 배우의 몸통이 겹치는가? | `shot`에서 `script` 또는 `stage`를 쓰고 `trajectory_out`을 지정하거나 `framing_qa`를 켜면 `result.acting.torso_overlaps`에 배우 쌍별 최대 겹침 프레임과 `capsule_depth_m`가 기록된다. | 골반에서 가슴까지를 축으로 두 넓적다리 관절 간격을 지름으로 사용한다. | **추정** 필요한 뼈가 없으면 제외한다. 겹침이 감지되지 않으면 필드를 생략한다. 접촉 보정 후 남은 겹침을 표시한다. 같은 동선을 `character_contacts=false`로 비교할 수 있다. |
| 캐릭터 연기에서 접촉 보정은 언제 적용되는가? | `shot`의 `script` 또는 배우의 `stage`, `locomotion`, `seat` 사용 시 자동 적용한다. 일반 클립은 `character_contacts=true`로 켠다. | 서로 손을 맞잡으려면 두 배우의 `reach`가 같은 시간에 상대 손을 가리키게 한다. 앉을 배우에는 `"seat":{"on":"Chair","from_s":0.5,"until_s":3,"blend_s":0.8}`를 지정한다. 등받이가 있으면 `seat.point`에 좌판의 월드 좌표를 넣는다. | 배경은 `contact_role="ignore"`, 고정 장애물은 `"obstacle"`로 지정한다. 피부 메시에서 부위별 두께를 추정하고, 정보가 부족하면 골격 비율을 쓴다. 손을 맞댈 때는 양쪽 손이 서로를 가리키게 한다. 손을 가슴에 댈 때는 상대의 `chest`를 지정한다. |
| 충돌이 전부 해결됐는지 어떻게 확인하는가? | `result.acting.contacts.body_projections`는 신체 부위 검사로 배우의 위치를 추가 보정한 횟수다. `max_shift_m`은 전체 위치 보정의 최댓값이다. | 팔 보정과 몸통 분리는 별도이므로 횟수 0은 무관통의 증거가 아니다. `torso_overlaps`는 골격 기반 추정이다. | 최종 메시와 여러 시점 영상을 함께 확인한다. 손가락 사이, 옷감 변형, 고속 회전 중간의 접촉은 보장하지 않는다. |
| 소품에 손이 실제로 닿았는가? | `take`·`give`의 부착 전 거리가 허용 반경을 넘으면 `adjusted`의 `target_not_reached`에 `miss_m`를 기록한다. | `hold`는 이미 쥔 상태로 시작하므로 검사하지 않는다. | 손에 부착하는 동작은 유지한다. 손가락과 소품 표면의 접촉은 별도 검수가 필요하다. |
| 대사 중 입 모양을 구동할 수 있는가? | `shot`의 `acting.lines.rows[]`에서 `jaw` 열과 `acting.roles.rows[]`에서 `missing` 열 · `src/acting/speech.rs`, `src/acting/mod.rs` | 화자·대사별 구동 경로는 `bone`, `morph`, `none`이다. | **실측** 모델에서 찾은 구동 경로. `none`은 이 모델의 자동 입 구동 **미지원**이다. 최종 프레임별 모프 변화량은 이 표에서 **미측정**이다. |

관련 검사는 `tests/motion_self_correction_loop.rs`, `tests/thin_w3k_sample.rs`, `tests/thin_w3g_acting.rs`에 있다.

발화 공백은 같은 화자의 발화 구간을 합친 뒤 다음 시작까지의 초 단위 간격으로 구한다. 저활동 시간은 기준 관절·속도 기준·표본 간격이 명시된 경우에만 해당 표본 구간의 추정치로 보고한다. 최종 모프 곡선과 샷 후처리 자세가 없으면 무표정이나 정지로 단정하지 않는다.

### 재질·조명·환경

| 질문 | 생산자와 결과 경로 | 대상·단계·단위·표본 | 판정과 누락 사유 |
|---|---|---|---|
| 원본이 어떤 맵을 참조하고 해상도는 얼마인가? | `inspect`의 `deep:false, compact:false` → `materials[].has_base_color_texture`, `textures[].index`, `textures[].width`, `textures[].height` · `src/inspect.rs` | 모델의 재질별 기본색 맵 참조와 glTF 이미지별 헤더 치수(px). 재질과 이미지 인덱스는 서로 다른 목록 | **실측** 원본 선언과 읽은 헤더. 헤더를 읽지 못하면 치수 **미측정**. 참조만으로 파일 존재나 화면 사용을 확정할 수 없음 |
| 로더가 실제로 이미지를 줄였나? | `shot` → 응답 최상위 `adjusted[].field`, `adjusted[].why`, `adjusted[].used` · `src/material.rs`, `src/system.rs`, `tests/thin_s3.rs` | `field=texture_max`, `why=texture_downsized` 행의 `used`는 축소 후 긴 변(px). 작업당 같은 필드·사유는 한 번만 기록 | **실측** 기록된 축소 결과. 행이 없으면 축소 근거 없음. 이미지별 유효 가로·세로 전체와 픽셀 기여도는 이 경로에서 **미지원** |
| 미리보기에서 몇 개의 이미지를 불러왔나? | `start` → `textures` · `src/render.rs`, `src/material.rs` | 한 번의 세 방향 합성에 사용한 재질 로더의 이미지 목록 길이(개) | **실측** 로더 보유 수. 재질을 사용하지 않는 표시 방식에서는 0이어도 로딩 **해당 없음**. 출력에 보인 이미지 수는 **미측정** |
| 어떤 노출과 환경 설정이 적용됐나? | `shot` → `applied.stage`, `applied.frames`, `applied.exposure`, `applied.background`, `applied.fog`, `applied.atmosphere` · `src/shot/report.rs` | 출력 뷰 전체에서 노출 배율의 단일값 또는 최솟값·최댓값, 배경 출처, 안개 시작·끝 거리(m), 대기 활성 여부 | **실측** 적용 설정. `applied` 미요청은 **미측정**. 사전 실행은 `preview.applied`이며 `metered=false`면 자동 노출 계측 전. 표면 흡수열은 **미지원** |
| 광학 규칙이 장면에 반영됐나? | `shot`의 `applied.optics.rules`, `applied.optics.matched`, `applied.optics.method`, `applied.optics.limits` · `src/material/optics.rs`, `src/shot/scene.rs`, `src/shot/report.rs` | 활성 규칙 수와 장면에서 로드한 광학 재질 유무. 요청별로 확인 | **실측** 활성 규칙과 대상 존재. 사전 실행에서는 일치 여부가 **미측정**이다. 이 값만으로 굴절·반사 픽셀의 비율이나 밝기는 알 수 없다. |
| 밝은 부분이 실제로 하얗게 날아갔나? | `shot` → `probe.clipped`, `probe.unmeasured[]` · `src/shot/frames.rs`, `src/shot/frame_probe.rs`, `src/probe.rs` | 첫 출력 프레임의 최종 8비트 RGB에서 세 채널 모두 250 이상인 픽셀의 전체 화면 비율(0~1). 톤 매핑 후 색을 선형화해 계산 | **실측** 첫 RGB 한 장. 사전 실행·RGB 없음은 **미측정**. `unmeasured`는 요청한 임계값 중 측정값이 없는 항목만 표시. 톤 매핑 전 HDR은 **미지원** |

`has_base_color_texture`만으로 노멀·금속도·거칠기·발광·환경광 차폐 맵의 사용을 판정하지 않는다. 원본의 재질별 맵 연결, 로더의 유효 해상도, 렌더에서 사용한 경로, 화면의 디테일 변화는 각각 분리한다. 이 응답으로 확인할 수 없는 개별 맵이나 표면 기여도는 미확인으로 둔다.

### VFX·UI

| 질문 | 생산자와 결과 경로 | 대상·단계·단위·표본 | 판정과 누락 사유 |
|---|---|---|---|
| 입자가 살아 있던 프레임은 몇 개인가? | `shot`의 `vfx_emitters[].alive_peak`, `vfx_emitters[].alive_peak_frame`, `vfx_emitters[].alive_frames` · `src/vfx.rs`, `src/shot/report.rs` | 방출기별 샷 전체의 최대 생존 수(개), 최대 시점(프레임), 입자가 살아 있던 프레임 수. | **실측** 시뮬레이션 집계다. 생존 수가 계속 0이면 최고 시점은 `null`이다. `kind`가 `trail`·`ribbon`이면 입자 생존 수는 **해당 없음**이며 `frames_with_segments`를 본다. 연속 생존 구간은 **미측정**이다. |
| 사전 실행에서 살아 있던 입자가 화면에도 그려졌는가? | `shot`의 `preview.frames_report.emitters.rows[]`에서 `peak_alive`, 렌더 후 `frames_report.emitters.rows[]`에서 `vis_f0`, `vis_f1`, `peak_frag_px` 열 · `src/shot/sensors.rs` | 각 보고서의 `f`에 든 표본만 비교한다. 방출기별 생존 수(개), 처음·마지막으로 그린 프레임, 중복을 포함한 최대 스프라이트 픽셀 수다. | **실측** 사전 실행의 시뮬레이션과 렌더 후의 그리기 기록이다. 사전 실행에서는 픽셀이 **미측정**이며 메시 입자의 스프라이트 픽셀은 **해당 없음**이다. |
| 효과 전체가 화면을 얼마나 덮었는가? | `shot`의 `frames_report.fx.rows[]`에서 `cover`, `cover_subj` 열 · `src/shot/sensors.rs` | GPU의 보고서 표본별 전체 화면과 주 피사체 경계 상자에서 효과가 덮은 비율(0~1). | **실측** 모든 효과를 합친 비율이다. CPU의 이 표는 **미지원**이다. 방출기별 픽셀 수를 합해 대체할 수 없다. |
| 텍스트 상자가 화면 밖으로 잘렸는가? | `shot`의 `ui.rows[]`에서 `id`, `t`, `box`, `over`, `clip` 열 · `src/ui/mod.rs` | UI 항목별 배치 시간 구간(초), 경계 상자와 화면 좌·상·우·하 초과량(px). `over`는 배치 영역 초과와 누락된 줄 수를 담는다. | **실측** 배치 결과다. `clip`이 `null`이면 화면 경계를 넘지 않았다. 가림을 고려한 노출 시간은 이 행에서 **미측정**이다. |
| 레이어가 실제로 보인 시각은 언제인가? | `shot`의 `ui.exposure.rows[]`에서 `id`, `frame`, `t_s`, `visible_alpha_px`, `visible_fraction` 열. 축약 응답의 측정 파일 경로는 `ui.facts_out` · `src/ui/mograph_analysis.rs`, `src/shot/facts.rs` | 모션 그래픽 레이어별 렌더 표본의 시각(초), 가림 후 알파 가중 픽셀 수와 비율. 상세 행은 일반 응답이나 저장한 측정 파일에서 읽는다. | **실측** 해당 표본의 노출이다. 사전 실행·노출 보고서 미요청·표본 사이의 시간은 **미측정**이다. 저장 경로는 파일 출력 요청 시에만 제공된다. |

관련 검사는 `tests/w4_vfx.rs`, `tests/thin_w3t_ui.rs`, `tests/mograph.rs`에 있다.

### 음향·편집

| 질문 | 생산자와 결과 경로 | 대상·단계·단위·표본 | 판정과 누락 사유 |
|---|---|---|---|
| 효과음은 언제 시작하도록 배치했는가? | `sound`의 `events[]`와 `event_cols`, `events_omitted` · `src/sound/mod.rs` | 트리거별 레이어와 출처, 합성 시간축의 `t_s`(초), 해당 개별 소리의 `peak_db`(dB). | **실측** 합성기가 사용한 시작 시각과 신호 피크다. 행 수 제한으로 생략한 트리거는 누락 수만 확인한다. 최종 영상에서 들리는 시각은 **미측정**이다. |
| 합성한 믹스의 음량은 얼마인가? | `sound`의 `total.lufs_i`, `total.peak_db` · `src/sound/meter.rs` | 전체 합성 신호의 통합 음량(LUFS)과 샘플 피크(dB). | **실측** 믹스 단계의 신호다. 무음 등으로 값이 `null`이면 해당 수치는 **미측정**이다. 0dB로 바꾸지 않는다. |
| 편집 후 이벤트가 어느 컷에 놓였는가? | `edit`의 `clip_starts_s[]`, `event_sounds[].trigger_id`, `event_sounds[].time_s` · `src/edit.rs` | 편집 시간축의 클립 시작과 배치된 이벤트별 시작(초). 영상 종료 이후 이벤트는 제외한다. | **실측** 편집기가 결정한 배치다. 이벤트 음향을 사용하지 않으면 **해당 없음**이다. 인코딩 후 시차는 별도로 확인한다. |
| 완성 파일에서 오디오가 영상보다 늦는가? | `tool screening --json`의 최상위 `audio.start_offset_ms`, `audio.end_offset_ms`, `video.duration_s` · `src/cli/screening.rs` | 파일의 첫 영상·오디오 스트림 시작과 끝의 시각 차(ms). 양수는 오디오가 늦다는 뜻이다. 영상 길이는 초다. | **실측** 스트림 경계의 시차다. 오디오가 없으면 **해당 없음**이다. 개별 발화와 입 모양의 시차는 **미측정**이다. |
| 컷에서 화면이 실제로 바뀌었는가? | `tool reel --json`의 최상위 `cuts[].frame`, `cuts[].mad`, `largest_uncut[].mad` · `src/cli/reel.rs` | 전체 요약에서 지정 컷 및 컷 밖의 큰 변화에 대해 64×36으로 축소한 연속 흑백 프레임 간 픽셀 밝기 절대차의 평균(0~255)을 읽는다. | **실측** 영상 밝기 변화다. 오디오 동기는 이 도구에서 **미지원**이다. 프레임 지정 조회는 `frames[].mad`를 쓰며 첫 프레임은 비교 대상이 없다. |

관련 검사는 `tests/w4_sound.rs`, `src/edit.rs`의 단위 검사, `tests/tool_screening.rs`, `tests/tool_reel.rs`에 있다. 두 CLI 도구는 JSON 최상위에 값을 반환한다.

### 운영·비용

| 질문 | 생산자와 결과 경로 | 대상·단계·단위·표본 | 판정과 누락 사유 |
|---|---|---|---|
| 작업이 끝났나, 아직 접수 상태인가? | `job-status` → `job_id`, `status`, `elapsed_s` · `job-wait` → `jobs[].status`, `all_done`, `timed_out` · `src/jobs.rs` | 작업 ID별 기록 생성부터 조회 또는 종료까지(s). 대기는 요청한 ID 집합 기준 | **실측** 상태와 경과 시간. `queued`·`running`은 진행 중. `all_done`만으로 성공 판정 불가. 완료 전 최종 결과는 **미측정** |
| 배치 단계가 실제 실행됐나? | `batch` → `actions[].steps[].id`, `actions[].steps[].status`, `actions[].steps[].receipt` · `src/batch.rs` | 액션·버전별 단계 한 건의 처리 분기와 영수증 경로 | **실측** `executed`는 새 실행, `cached`는 기존 결과 재사용. `planned`는 계획, `skipped`는 생략이므로 해당 단계의 새 실행 시간은 **해당 없음** |
| 엔진이 어디서 기다렸나? | 응답 최상위 `metrics.wall_s`, `metrics.queue_wait_s`, `metrics.gpu_wait_s` · 비동기 `job-wait` → `jobs[].metrics` · `src/system.rs`, `src/jobs.rs`, `src/server.rs` | 요청 한 건의 처리·대기 시간(s). 슬롯과 GPU 대기는 처리 시간 안에 있고 비동기 워커 배정 전 대기는 `queue_wait_s`에만 포함 | **실측** 세 값을 더하지 않음. 프로세스 기동·응답 전달을 포함한 클라이언트 총시간과 여러 요청의 p95는 개별 응답에서 **미측정** |
| NeDO가 이전 천 계산을 재사용했나? | 응답 최상위 `metrics.cache_events.nedo_hit`, `metrics.cache_events.nedo_step` · `src/nedo.rs`, `src/system.rs` | 요청 중 캐시가 대신한 스텝 수와 새로 계산한 스텝 수 | **실측** 0인 키는 생략될 수 있다. `metrics.gpu_dedicated_sample_peak_bytes`는 별도 CUDA 작업자의 메모리 사용량을 보장하지 않는다. 0이어도 CUDA 사용 여부는 이 값만으로 판정할 수 없다. |
| 어느 단계가 오래 걸렸나? | 응답 최상위 `metrics.stages_ms.model_load`, `metrics.stages_ms.bind`, `metrics.png_encode_write_worker_s`, `metrics.png_publish_s` · `src/system.rs`, `src/server.rs`, `src/shot/report.rs` | 계측 스레드에서 단계별 누적 후 반올림(ms). PNG 시퀀스는 쓰기 워커와 공개 시간(s)을 별도 기록 | **실측** 누적 1ms 미만은 생략. 계측하지 않은 단계는 **미측정**, 시퀀스 외 PNG 워커 시간은 **해당 없음**. 중첩 구간 합산 금지 |
| CPU를 얼마나 썼나? | `metrics.cpu_avg_core_pct`, `cpu_peak_sample_core_pct`, `cpu_scope` · `src/system.rs` | 100%가 논리 코어 1개 분량. 전체 용량 대비 비율은 표시값을 논리 코어 수로 나눈다. Windows는 데몬과 요청에 등록한 자식 프로세스를 포함한다. | **실측** 같은 데몬의 동시 요청은 측정 구간이 겹친다. 합산하지 말고 성능 비교 시 한 건씩 실행한다. |
| 메모리 최고치는 어느 범위의 값인가? | `metrics.working_set_sample_peak_bytes`, `process_lifetime_peak_bytes`, `encoder_peak_bytes` · `src/pal/resource.rs` | Windows에서 요청 구간의 데몬 작업 집합 표본 최대, 데몬 수명 최대, 등록된 자식들의 개별 최고치 중 최댓값(B) | **실측** 시점과 범위가 달라 세 값을 더하면 안 된다. 동시 요청별 독점 사용량은 **미지원**. |
| 전용 GPU 메모리는 얼마나 썼나? | `metrics.gpu_dedicated_sample_peak_bytes` · `src/pal/resource.rs` | Windows 전용 메모리 표본 최대(B). GPU를 쓰지 않은 요청에서는 데몬에 이전 캐시가 남아도 0일 수 있다. 시작 전 `FORMFRAME_GPU_SAMPLE=1`로 유휴 시에도 카운터를 읽을 수 있다. | **실측** 표본 범위 한정. 카운터 미수집·읽기 불가는 `null`로 **미측정**. macOS·Linux에는 카운터가 없어 GPU를 써도 0이므로 역시 **미측정**이다. GPU 연산 사용률과 전력은 별도 측정한다. |
| 해상도를 줄이면 얼마나 절약되나? | `shot` → `cost.render.work`, `cost.render.unit`, `cost.render.halve`, `cost.render.frames`, `cost.atmosphere.sim_s` · `src/cost.rs`, `src/shot/report.rs` | 렌더 작업량은 SSAA를 반영한 픽셀 수×프레임 수. `halve`는 입력 하나를 절반으로 줄인 뒤의 작업량 비율. 사전 실행에서 프레임 수가 `null`이면 한 장 기준 | **추정** 작업량 비율. CPU로 렌더한 대기 효과의 `sim_s`는 병렬 프레임 누적 시간(s) **실측**. GPU 패스 시간은 **미측정**. 실제 절감률은 같은 조건의 대조 실행 필요 |
