# FormFrame VFX Diagnosis & Instant Patches (Opt-In)

> **사용 원칙**: `shot`/`batch` 출력의 **`visual_readability`** 경고나 육안 검수에서 **의도치 않은 퀄리티 저하**가 보일 때만 아래 표에서 해당 원인을 고친다. (의도적 연출이라면 수치를 억지로 깎지 않는다.)

| 증상 (Symptom) | 주요 원인 (Root Cause) | FormFrame 즉시 처방 (Patch) |
|---|---|---|
| **화면이 의도치 않게 하얗게 날아감 (`hdr_highlight_clipping`)** | 과도한 `bloom.intensity` + 다중 `add` 겹침 | `tonemap_mode: "agx"`, `bloom.threshold >= 1.0` & `bloom.intensity` 하향, `vfx_particles`/`vfx_trails` `intensity` 감산 |
| **주인공 포즈가 묻힘 (`high_vfx_silhouette_occlusion`)** | 코어 앞쪽을 큰 입자·연기가 덮어 실루엣 차폐 | 앞면 입자 `count`/`size` 축소 또는 `attach`/`offset` 외곽 이동, `ghost_trail`로 주인공 윤곽 보강 |
| **칼날 빛/폭발 광원이 0프레임부터 계속 켜져 있음** | `point_lights`/`material_overrides`를 상수로 둠 | **`light_keys`**와 **`material_keys`**로 `frame 0(0.0) → peak → 소멸(0.0)` 시간 곡선 지정 |
| **캐릭터가 움직이면 이펙트가 허공에서 터짐** | 고정 좌표(`pos`) + 고정 시간(`t0`) 하드코딩 | **`attach: {"actor":0,"bone":"..."}`** + **`trigger: {"kind":"on_contact"\|"on_hitstop"\|"bone_speed_above"}`**로 교체 |
| **연기·불꽃이 평면 빌보드 덩어리처럼 보임** | `smoke` 2D 입자만 단조롭게 겹침 | **`vfx_fluid_2d`**(`vorticity`, `erode`, `colliders`) 또는 **`kind: "mesh"`** 3D 파편(`floor_mode: "bounce"`) 사용 |
| **데칼·장판이 바닥에 스티커처럼 떠 보임** | `soft_depth` 미적용 + 바닥 질감/반사 반응 없음 | `decal`에 `soft_depth: 0.4`+, `material_keys`/`material_overrides`로 바닥 `shader: "wet_concrete"` 또는 `roughness` 하향 + `point_lights` 반사 |
| **물보라·파편 실루엣이 뭉개지고 뿌옇게 번짐** | 고주파 입자에 강한 모션블러 + 단순 알파 페이드 | `lens.motion_blur` 완화/해제, 입자에 `blend: "alpha"` + `alpha_erosion` + `edge_color` 적용 |
| **이펙트가 종이처럼 얇거나 타격감이 평평함** | 예고·환경 반응 부재 (모든 요소가 동시에 1박자로 끝남) | 발동 전 `material_keys` 예고 오라, `peak`에 `hitstops` + `impact_frames` + `light_keys` 순간 섬광 추가 |
| **`custom_shader` 실행이 실패하거나 형태가 안 휘어짐** | CPU 렌더러에서 호출했거나 FS에서 WPO를 시도함 | `--renderer gpu`(또는 GPU `auto`) 확인; `custom_shader`는 **FS(`vec4 shade_custom()`) 전용**이므로 메시 변형은 `mesh_sequence` / 본으로 분리 |
| **`max_vfx_occlusion_ratio`가 연기로 가린 장면에서도 0** (2026-12-09 보강) | GPU 판독은 VFX 덮임을 1비트(값 8)로 읽고 판정은 덮임 ≥ 64만 센다(`src/gpu/pipeline.rs:3835`, `src/readability.rs:106`). `auto`도 GPU면 같다 | 차폐 게이트만 `"renderer": "cpu"`로 다시 렌더한다. 키트: 같은 장면 GPU 0 → CPU 0.4014(warn) |
| **트리거 버스트·트레일이 렌더에 없음** | 트리거는 `[start_frame, end_frame]` 안에서만 평가된다. `F+0` 뒤에서 시작하는 구간이면 발화가 0이다. 단일 `frame` 스틸에서는 `bone_speed_above`가 발화하지 않고(프레임 2개 이상 필요, `src/vfx.rs:926`), `on_hitstop`은 스틸이 정확히 `f_entry`(`offset_frames` 포함)일 때만 발화한다 | 구간을 `F+0` 이전부터 잡고 필요한 프레임을 뽑는다. `result.vfx_triggers[].fired_frames`가 비어 있지 않은지 확인 |
| **검기 리본이 각지거나 실제 휘두른 면을 덜 덮음** | 샘플률 부족(Catmull-Rom은 샘플 사이만 채움). `subdivisions`만 올림 | `sample_fps` = fps × ceil(손 본 최대 프레임 변위 ÷ 0.05 * H), `subdivisions: 2`. 키트: 손 0.203 * H/프레임 → 150 Hz, 면적 오차 30 Hz `subdivisions` 4 59.9% → 150 Hz 2.2% (CPU, 회색조 차 > 16, [GUIDE.md](GUIDE.md) 5-2) |
| **검기 리본 시작에 갈고리 모양 꺾임** | 와인드업 정점의 방향 반전(키트 179.7°)까지 리본이 이어짐 | `trigger: {"kind":"bone_speed_above","threshold": 손 최대 속도 × 0.6}` 또는 `t0`를 반전 뒤로 |
| **스파크가 떨어지지 않고 위로 날아감** | `gravity`는 +Y 가속이다(`src/vfx.rs:461`). 양수를 주면 상승 | 떨어지는 불티 `gravity: -9.8`, 오르는 연기·불씨만 양수 |
| **스파크가 바닥을 뚫고 지나감 (`floor_mode: "bounce"`가 효과 없음)** | `floor_mode`는 `kind: "mesh"` 전용이다(`src/vfx.rs:1263-1279`, `:1611-1612`). `collision` 자식은 첫 접촉에서 자식만 낳고 부모의 위치·속도는 그대로 둔다(`:466-477`) | 부모 `life_s`를 바닥 도달 시간 t = (−v + √(v² + 2gh)) / g 이하로 두거나 `kind: "mesh"` + `floor_mode: "bounce"`를 쓴다. `sub_emitters`의 `on: "collision"` 자식은 바닥 튐을 더할 뿐 부모가 뚫고 지나가는 것은 막지 못한다. `life_s`를 바닥 도달 시간으로 줄이면 `collision` 자식 튐도 약 1/4로 준다(키트 자식 몫 주황 픽셀 2512 → 668 px)([GUIDE.md](GUIDE.md) 5-3, [recipes.md](recipes.md) 9절) |
| **Speed-Ramp를 넣자 `on_hitstop` 버스트가 타격 전에 터짐** | `hitstops[].t`는 출력 시간이다. 램프가 늘린 시간만큼 옮기지 않음 | `t = t_a + (τ_hit − τ_a) / s`로 재계산. 키트: 0.6 → 0.975, 발화 F18 → F29 |
| **타격 정지 중에도 파티클이 계속 흐름 / 반대로 멈춤** | `time_scale_keys`가 있으면 VFX도 시뮬 시계(정지 포함), 없으면 출력 시간으로 흐른다(`src/vfx.rs:1893-1899`) | 멈추게 하려면 `time_scale_keys: [{"t":0,"scale":1}]`을 넣고, 흐르게 하려면 램프를 뺀다 |
| **흑체 냉각색이 한 입자에서 3단 이상 이어지지 않음** | 파티클 `color`는 2값 선형 보간뿐이고 자식은 1단까지다 | 부모 3500K→1800K + 병렬 `expire` 자식(1000K→800K 불씨, 흑연기)으로 나눈다([GUIDE.md](GUIDE.md) 5-3) |
| **`sparks` 알갱이에 `alpha_erosion`을 줘도 끝이 갈라지지 않음** | `alpha_erosion`은 `kind: "smoke"`·`"ink_puff"`에서만 읽힌다(`src/vfx.rs:1189-1194`). 위 "물보라·파편 실루엣이 뭉개지고 뿌옇게 번짐" 행의 처방도 `sparks`에는 효과 0 | 컷아웃 알갱이는 `kind: "ink_puff"`(`alpha_erosion` 기본 0.85)로 만든다 |

---

## 우주·플라이바이 시네마 결합 규율
- 행성 스윙바이·발사 영상은 [00-cinema-playbook](../craft/cinematic/00-cinema-playbook.md)의 전체 포스트 체인을 거치고, 카메라는 [camera-and-trailer-direction](../craft/cinematic/camera-and-trailer-direction.md)의 Subject-to-Landmark Alignment를 따른다(로봇식 슬루·피사체 고정 추적 금지).
- 볼류메트릭·플룸·재진입·Max-Q 안티-컷오프: 8~12 m 경계구에서 하드 컷하지 않는다(경계 전에 1% 미만으로 점근 감쇠). Max-Q를 분리된 원뿔 3개로, 핫 스테이징을 고정 방사 막대 루프로 하드코딩하지 않는다. 연속 후류와 노이즈 이류(`vfx_particles`, `vfx_fluid_2d`, `ribbon_trails`)로 이어 붙인다.

---

## `shot` 실행 결과와 연계 확인

1. `shot` 실행 시 `result.visual_readability`(단독 실행) 또는 `metrics.visual_readability`(`batch` 스텝 로그)에 자동 계산되어 반환된다 (`status`, `vfx_occlusion_ratio`, `highlight_clipping_pct`, `figure_ground_contrast`, `warnings`, `hints`).
2. `warnings`를 보고 필요할 때만 해당 항목을 패치한 뒤 렌더 이미지와 함께 다시 확인한다. (독립 CLI 명령 `visual-readability`는 존재하지 않는다.)
