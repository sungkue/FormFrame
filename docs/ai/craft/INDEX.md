# craft 색인
작업 하나에 카드는 최대 2개까지 연다(3개 이상 가로 탐색 금지).

해당 카드 1~2개만 연다: `docs/ai/craft/<폴더>/<카드>.md`. 게이트(op 이름)를 렌더 전에 통과시킨다. S = `score` gate(`config.feet`에 발끝 본 포함). R = 무렌더 게이트 없음, 320×180 CPU `shot`의 `result.visual_readability`.

| 폴더 | 키워드: 카드 → 게이트 |
|---|---|
| modeling | 모서리: hard-surface-bevel → mesh-qa · 비례: organic-proportion → shape-diff · 로우폴리·UV: retopo-and-uv-bake → retopo |
| rigging | 관절: skeleton-skin-deform, 의상·소켓: apparel-and-sockets → S |
| motion | 타격: combat-weight-timing, 보행: locomotion-biped-quad, 대기: alive-secondary-physics → S · 모캡: mocap-retarget-cleanup → diff |
| physics | 천·머리카락: cloth-hair-oscillation → sample · 손 접촉: contact-and-collision → S · 파편: rigid-debris-and-mass, 연기·물: fluid-smoke-and-water → R |
| surface | 젖음·마모: pbr-aging-wetness → R · 털: fur-rug-moss → shell · 수묵·셀: npr-ink-and-cel → shot framing_qa · 커스텀 GLSL: custom-glsl-shader → shot --dry-run |
| cinematic | 필독 진입: 00-cinema-playbook → 모든 영상 · 포스트·금속: post-chain-and-hero-metal → R · 카메라·컷·박자: camera-and-trailer-direction → framing-qa, beat-detect · 하늘·지형·식생: sky-atmosphere-and-world → R · 모션 QA·버그: motion-qa-ai-loop-and-bugs → png_seq |
| addins | 우주: cosmos-astrophysics → inspect · 접촉면: terra-2way-fsi → sample |
| 밖 | 이펙트: ../vfx/GUIDE.md → R · 재단 의상: ../external-cloth.md → 없음 · 6-DOF 비행: 카드 없음 → `"actors":[{"model":"ship.glb","flight_6dof":{"dt_s":0.001,"duration_s":100,"launch_dir":[0,1,0],"gravity":[0,-9.81,0],"dry_mass_kg":1000,"fuel_mass_kg":500,"thrust_n":30000,"isp_s":300,"burns":[{"start_s":0,"end_s":20}],"inertia":[1000,1000,1000],"rcs_torque_nm":50000,"kp":4,"kd":3,"target":{"position":[2000,500,0]}}}]`, 결과 `flight_solve_ms` · 볼류메트릭 반해상도: `tool describe --op shot --fields volumetric_scale --json` |

## 도메인 간 중재
1. 그립 원점: 소품은 손잡이 중심 = 원점 `(0,0,0)`, 날 = +Y. 소켓 `offset`의 기준이다(apparel-and-sockets).
2. 모션블러 대 액적: 물보라·파편 알갱이 컷은 액적 우선, `lens.motion_blur` 0. 이 블러는 영상의 카메라 이동만 번지게 한다(`src/film.rs:1568-1613`, 고정 카메라·스틸은 변화 0). 피사체 속도감은 `ribbon_trails`·`ghost_trail`.
3. 겹치는 광원: 조명 리그 위에 VFX `point_lights`를 얹으면 단독 값의 0.7배에서 시작, `max_highlight_clipping_pct` ≤ 5(`src/readability.rs:378`)로 판정.
4. 120 Hz 2차 물리: `clip-edit` `bake_physics.warmup_s` ≥ 0.2(바람은 cloth-hair-oscillation 공식). `shot`에는 이 키가 없어 `start_frame`을 늦춘다.
