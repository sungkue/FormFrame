# 우주 천체물리 장면: 블랙홀 그림자, 강착원반, 광자 고리
> 블랙홀 근경 컷 | op: `make-model`, `inspect`, `shot` | 선행 무렌더 게이트: `inspect` `result.height`(=H)와 `mesh_nodes[].name`(`match` 대상) | 경계: `docs/ai/vfx/recipes.md` 3절의 `custom_shader` 스타터와 `docs/ai/gpu.md`의 GPU 전용 계약은 반복하지 않고 가리키기만 한다.

H = `inspect` 높이(키트 `bh.glb` 1.36 m). R = 그림자 반지름 0.5 m = 0.37 * H. 휘도 = 0.2126R+0.7152G+0.0722B, lit = 휘도 > 8인 화소 비율. 대비·클리핑 = `shot` `result.visual_readability`의 `min_figure_ground_contrast`(경고 < 0.28), `max_highlight_clipping_pct`(경고 > 5). 클리핑 비 = 클리핑 ÷ lit%. L/R = 높이 42~64% 띠에서 왼쪽 34%(접근 쪽)와 오른쪽 34%의 휘도 > 8 화소 평균의 비. 그림자 판독 영역 = 중심 정수 화소 (W/2, H/2), R_px = R × 초점 화소 ÷ 카메라 거리(초점 화소 = (H/2) ÷ tan(`fov_deg`/2), 키트 69.68 px)일 때 중심 거리 ≤ 0.8 R_px이고 행이 중심보다 0.07 R_px 이상 위인 화소다. 광륜 = 1.0~1.4 R_px 환형에서 행이 중심보다 0.6 R_px 이상 위인 화소의 평균 휘도. 정밀도 MAD = 원점 렌더 대비 |Δ휘도| 평균(원점 렌더의 휘도 > 8 화소만).

## 1단 — 의도 스위치 (3D Creative Coordinates)
| 좌표 | 이 카드에서 바뀌는 수치 |
|---|---|
| `[매체·연출 톤]` 물리 정합 | 비대칭이 판독 대상이라 `u_beta` 0.4~0.6(L/R 1.70~2.21, `u_gain` 1.0). bloom은 그림자 경계를 채우므로 0이다. |
| `[매체·연출 톤]` 시네마틱 | 대칭 광륜. `u_beta` 0~0.2(L/R 0.99~1.30), `bloom.intensity` ≤ 0.14(4단 [축 B]). |
| `[카메라 거리·스케일]` 근경 | 거리 9 R = 3.3 * H, 고도 8°, `fov_deg` 32. 고리 σ가 1.5 px 이상이 되는 구도다. |
| `[카메라 거리·스케일]` 궤도 카메라 | 렌즈가 구 껍질과 시선 충돌 매개변수 b라서 yaw 제한이 없다(3단). 광륜 평균만 `p.x` 도플러 항 때문에 yaw 30°에서 10% 낮다. |
| `[카메라 거리·스케일]` 행성계 좌표 | GPU 피사체 좌표가 7.4e4 * H부터 고리 가장자리가 화소 계단으로 부서진다(4단 [축 A]). 원점에 저작한다. |
| `[질량·에너지 등급]` 고에너지 | β 0.6은 클리핑 2.50%, 클리핑 비 0.127. 원반 `u_gain` 0.7, 렌즈 0.4로 내린다(4단 [축 A]). 저에너지(β ≤ 0.2)는 `u_gain` 1.0으로 0.97~1.31%다. |
| `[런타임 환경 체크]` | 기준: 구멍 뒤의 3D 지오메트리나 움직이는 액터(원반 뒷면 포함)의 상이 휘어야 하는가, 3체 이상의 상호 섭동 궤도가 필요한가, 피사체 좌표가 7.4e3 * H를 넘어야 하는가. 하나라도 그렇다면 Tier S다. 결론: 이 컷은 Tier A이고 GPU가 필수다(`renderer:"cpu"`에 셰이더를 넣으면 오류). |

## 2단 — 강약 배분표 (Precision Focus 20% vs Economy & Cheat 80%)
| 구분 | 영역 | 수치 기준과 수단 |
|---|---|---|
| 20% | 광자 고리 | b = `u_r_in`(1.03 R)에 폭 w = 0.03 × `u_r_in`, 배율 1.2인 가우스를 그린다. σ = w/√2가 1.5 px 이상이어야 화소 계단이 아닌 테로 읽힌다(키트 139 px/m에서 1.52 px: 위쪽 열 320에서 4 px가 휘도 ≥ 244, 최대 254). |
| 20% | 도플러 경계 | D = 1/(γ(1 − β cosθ)), 밝기 ∝ D³, β ∝ (r/r_in)^-0.5. 원반 `u_gain` 1.0에서 β 0, 0.2, 0.4, 0.6의 L/R은 0.99, 1.30, 1.70, 2.21이다. 접근 쪽이 클리핑에 눌려 있어 `u_gain`을 내리면 L/R이 오르므로(β 0.6, 0.6에서 2.43) β 판정은 `u_gain` 1.0 렌더로 한다. |
| 20% | 그림자 가장자리 | 그림자 판독 영역 최대 휘도 ≤ 8(물리 정합은 0). |
| 80% | 우주 배경 | `background:"vacuum"`(검정, `src/film.rs:225-228`. lit 20.0%, 모서리 0). 별을 넣을 때만 4단 경계 표의 정적 판 렌즈를 쓰고, 이 영역에 재시도 턴을 쓰지 않는다. |
| 80% | 원반 잡음 결 | `ff_fbm` 4옥타브, `u_spin` 0.6 rad/s × (r/r_in)^-1.5. 대비 ≥ 0.28, 클리핑 ≤ 5%면 수정 0회다. |
| 80% | 그림자 재질 | `unlit` 검정. `glint_cap` 0이나 `roughness` 1은 화소 변화 0이었다. 튜닝하지 않는다. |

## 3단 — 자유도 분리 바닥선 (Locked vs Free DoF & Solver Reality)
| 대상 | Locked | Free | 근거 |
|---|---|---|---|
| 원반 | XZ 평면, 중심 = `u_center` | 기울기(카메라 고도) | 셰이더에 객체 좌표가 없다(`src/gpu/shaders.rs:3456-3463`). `v_world_pos`를 그대로 쓰면 1e3 m 오프셋에서 lit 0%였다. |
| 렌즈 | 구 껍질 메시(반지름 ≥ `u_r_out`), r = 시선 충돌 매개변수 b = \|p × 시선\| | yaw 전 범위 | yaw 0, 30, 60°에서 고리 최대 254, 252, 252, 대비 0.5748, 0.5597, 0.5616 |
| 좌표 원점 | GPU 피사체 \|x\| ≤ 7.4e3 * H | 카메라 | CPU(f64)는 1e7 m에서도 MAD 0 |

- 노이즈는 주입되지 않으므로(`src/gpu/shaders.rs:3453-3505`) `src/noise/noise.glsl`의 1~10, 15~21, 29, 41행을 앞에 붙인다.
- `blend` `add`는 `out_rt0`에 `res.rgb`만 쓴다(`src/gpu/shaders.rs:3519-3521`). 빈 배경 위의 add 원반은 노출 밖이라 `exposure` 2에서 L/R과 클리핑이 그대로이고, 그림자 구 앞 구간만 노출을 받아 대비가 0.5748 → 0.353이 된다. 클리핑은 `u_gain`으로 조절한다.
- 셰이더는 장면 색을 읽지 못해(rt1은 법선과 역깊이뿐, `src/gpu/shaders.rs:3528`) 실제 지오메트리를 굴절시킬 수 없다. 정적 별 판은 `custom_shader.textures`(`u_tex0..3`, 최대 4장, `src/material/procedural.rs:640-680`)를 굴절 방향으로 샘플해 Tier A로 휜다(4단 경계 표).
- 중심력이 없다. 파티클 중력은 +Y 스칼라다(`src/vfx.rs:461`). 궤도는 키로만 만든다.
- 사각지대: `visual_readability`는 정밀도 붕괴를 보지 못하고(7.4e4 * H에서 `ok`), 영웅 마스크가 첫 액터의 메시 전부라(`src/shot.rs:919`) 대비는 바깥 윤곽 대 진공이며 그림자 가장자리를 재지 않는다(`src/readability.rs:99-200`). 그림자는 판독 영역 최대 휘도로, 정밀도는 정밀도 MAD로 따로 잰다.

**[Tier S — Add-in 승격 레짐]** 커뮤니티 빌드는 `cosmos` op와 최상위 필드에 `PRO_LICENSE_REQUIRED`로 답한다(`src/ext.rs:24-25`, `:332-337`). 애드인 내부 키와 수치해석은 적지 않는다.
| 레짐 | 코어 한계 | 승격 임계 | 훅 |
|---|---|---|---|
| 부동 원점 행성계 | GPU 좌표 정밀도 | 피사체 좌표가 7.4e3 * H를 넘거나 실거리를 재배치 없이 한 컷에 담을 때 | `PhysicsStepHook::prepare_actor_anchors`의 액터별 `WorldTransformFn`(`src/ext.rs:107-115`, `src/shot.rs:3283-3300`) |
| 다체 심플렉틱 궤도 | 중심력 적분기 없음 | 3체 이상의 상호 섭동 | 같은 훅. 코어는 `step` 반환값을 버린다(`src/shot.rs:4828`) |
| 상대론적 중력 렌즈 | 장면 색 접근 불가 | 구멍 뒤의 3D 지오메트리나 움직이는 액터(원반 뒷면 포함)의 상이 휘어야 할 때 | `RenderPassHook`, `PreOpaque`/`PostVfx`, `requires_gpu`(`src/ext.rs:127-130`, `:185-200`) |
| 판정 합류 | 코어 `score`는 장면을 보지 않음 | - | `GateScoreHook`: gate에서 `cosmos_error`면 fail, 그 밖은 warn(`src/quality.rs:1966-1985`) |
```json tier-s
{"op":"cosmos"}
```

## 4단 — 유파 대립 축 & 연동 보상 공식 (Rival Axes & Coupled Formulas)
| 결정 지점 | [축 A: 천체물리 시뮬레이션 TD (물리 정합·애드인 승격)] | [축 B: 시네마틱 우주 FX 아트 디렉터 (셰이더 집중·배경 비움 치팅)] |
|---|---|---|
| `u_beta` | 0.4~0.6 | 0~0.2 |
| `bloom.intensity` | 0 | ≤ 0.14 |
| 구멍 뒤 배경 | 실제 지오메트리가 휘어야 하면 승격 | 진공이나 정적 별 판 굴절 샘플 |
| 좌표 | 7.4e3 * H를 넘으면 승격 | 원점 저작과 거리 축소 |

- [축 A] If `u_beta` 0.4 → 0.6 → 클리핑 1.95 → 2.50%(클리핑 비 0.097 → 0.127, 뜨거운 쪽 결 손실) → Must 원반 `u_gain` 1.0 → 0.7 + 렌즈 `u_gain` 0.7 → 0.4(클리핑 1.90%, 비 0.098). 원반만 0.6으로 내리면 클리핑 1.98%지만 후퇴 쪽 평균 휘도가 73.0 → 58.1이고, 두 항으로 나누면 62.2에 머문다. β 판정은 `u_gain` 1.0 렌더(L/R 2.21)로 한다.
- [축 A] If GPU 피사체 좌표 0 → 7.4e4 * H → 고리 계단(정밀도 MAD 2.860, `visual_readability`는 `ok`) → Must 좌표 ≤ 7.4e3 * H(0.372) + `u_center`를 액터 `offset`과 같게. 실거리가 필수면 승격한다.
- [축 B] If `bloom.intensity` 0 → 0.35 → 그림자 판독 영역 최대 휘도 0 → 14.5(그림자 가장자리가 차오름)인데 광륜은 121.5 → 123.5로 2% 오를 뿐 → Must `bloom.intensity` ≤ 0.14(최대 휘도 2.8) + 렌즈 `u_gain` 0.7 → 0.8로 광륜을 127.1로 올림(최대 휘도 2.9).

| 상황 | 규칙 | 키 | 키트 실측 |
|---|---|---|---|
| CPU 골든 비교 | emissive 미리보기로만 비교한다 | `renderer` | `cpu`에 셰이더를 넣으면 오류 |
| 구도 미리보기 | 렌즈 껍질을 `unlit` 검정으로 둔다(원반 안쪽 0.68 m가 가려지므로 구도와 바깥 윤곽만 본다) | `material_overrides` | 대비 0.6871, CPU·GPU 같음 |
| 별 배경이 곧게 보임 | 정적 판에 굴절 샘플: 시선 d, 충돌 벡터 bv, d' = normalize(d − `u_k`/b · bv/b), b < R이면 검정 | `custom_shader.textures` | `u_k` 0 → 0.25에서 별이 아인슈타인 호로 휨(전체 MAD 7.60) |

## 5단 — 감독 피드백 → 센서 처방 → 진단 시트 (Critique → Sensor Fix → Sheet)
1패스

| 감독 불만 | 센서(호출·필드·임계) | 수치 처방 |
|---|---|---|
| "그림자가 구처럼 보여" | rgb 출력의 그림자 판독 영역 최대 휘도 > 8(물리 정합은 > 0) | `bloom.intensity` 0~0.14, 광륜은 렌즈 `u_gain` 0.8 |
| "도플러가 안 보여" | 물리 정합일 때: `u_gain` 1.0 렌더 L/R < 1.3 | `u_beta` 0.4(L/R 1.70) |
| "뜨거운 쪽이 날아가" | `shot` `max_highlight_clipping_pct` ÷ lit% > 0.12 | 원반 `u_gain` 0.7, 렌즈 0.4 |
| "고리가 계단처럼 끊겨" | 무렌더: 고리 σ = 0.03 × `u_r_in` ÷ √2 × px/m < 1.5 px, 또는 피사체 좌표 > 7.4e3 * H. 렌더 뒤: 정밀도 MAD > 1.0 | 카메라를 당기거나 w를 키움, 원점 저작 + `u_center` |

**[Tier A — Free Core 무에러 최상위 대안]** 대표 체인은 `make-model`, `inspect`, 미리보기 `shot`(CPU 가능), 셰이더 `shot` 순서다. 명령은 `formframe submit --auto-start --json -`이다.
```json
{"op":"make-model","script":"shadow = sphere(0.5) | mat(\"shadow\", color=(0,0,0))\ndisk = ring(2.0, 0.62, 0.004) | mat(\"disk\", color=(1,0.8,0.6))\nlens = sphere(0.68) | mat(\"lens\", color=(1,0.8,0.6))\n","output":"bh.glb","compact":true}
```
```json
{"op":"inspect","model":"bh.glb","compact":true}
```
```json
{"op":"shot","model":"bh.glb","frame":0,"output":"bh_preview.png","width":640,"height":360,"background":"vacuum","tonemap_mode":"agx","bloom":{"intensity":0},"camera":{"pos":[0,0.63,4.46],"target":[0,0,0],"fov_deg":32},"material_overrides":[{"match":"shadow","color":[0,0,0],"unlit":true},{"match":"disk","color":[0,0,0],"emissive":[1.6,1.0,0.6],"unlit":true},{"match":"lens","color":[0,0,0],"unlit":true}]}
```
`accretion.glsl` 본문(앞에 3단의 `noise.glsl` 행을 붙인다):
```glsl
vec4 shade_custom() {
    vec3 p = v_world_pos - u_center;
    vec3 dv = normalize(v_world_pos - u_view_eye);
    float r = (u_lens > 0.5) ? length(cross(p, dv)) : length(p.xz);
    float t = clamp((r - u_r_in) / (u_r_out - u_r_in), 0.0, 1.0);
    float a2 = atan(p.z, p.x) + u_spin * pow(max(r, 1e-3) / u_r_in, -1.5) * u_time;
    float n = ff_fbm(7u, vec3(cos(a2) * r * 3.0, sin(a2) * r * 3.0, r * 9.0), 4, 2.0, 0.5) * 0.5 + 0.5;
    vec3 tang = (u_lens > 0.5) ? vec3(0.0, 0.0, sign(-p.x)) : normalize(vec3(p.z, 0.0, -p.x));
    float beta = u_beta * pow(max(r, 1e-3) / u_r_in, -0.5);
    float D = 1.0 / (inversesqrt(1.0 - beta * beta) * (1.0 + beta * dot(tang, dv) * ((u_lens > 0.5) ? abs(p.x) / max(r, 1e-3) : 1.0)));
    float temp = pow(1.0 - t, 1.6);
    float I = (0.12 + 1.6 * temp) * (0.45 + 1.1 * n) * pow(D, 3.0);
    vec3 col = mix(vec3(1.0, 0.42, 0.12), vec3(1.0, 0.9, 0.78), clamp(temp * D, 0.0, 1.0)) * vec3(1.0 / D, 1.0, D);
    float ring = (u_lens > 0.5) ? exp(-pow((r - u_r_in) / (0.03 * u_r_in), 2.0)) * 1.2 : 0.0;
    float edge = smoothstep(0.0, 0.05, t) * smoothstep(1.0, 0.6, t);
    return vec4(col * (I * edge * u_gain + ring), 1.0);
}
```
셰이더 컷은 `norun`이다. 사용자 `.glsl` 파일이 키트 입력에 없어 검증기가 실행할 수 없다. 2026-12-09에 GPU에서 따로 실행해 확인했다.
```json norun
{"op":"shot","model":"bh.glb","frame":0,"output":"bh_disk.png","width":640,"height":360,"renderer":"gpu","background":"vacuum","tonemap_mode":"agx","bloom":{"intensity":0},"camera":{"pos":[0,0.63,4.46],"target":[0,0,0],"fov_deg":32},"material_overrides":[{"match":"shadow","color":[0,0,0],"unlit":true},{"match":"disk","custom_shader":{"glsl":"accretion.glsl","blend":"add","uniforms":{"u_center":[0,0,0],"u_beta":0.4,"u_lens":0,"u_r_in":0.62,"u_r_out":2.0,"u_spin":0.6,"u_gain":1.0}}},{"match":"lens","custom_shader":{"glsl":"accretion.glsl","blend":"add","uniforms":{"u_center":[0,0,0],"u_beta":0.4,"u_lens":1,"u_r_in":0.515,"u_r_out":0.68,"u_spin":0.6,"u_gain":0.7}}}]}
```
나쁜 예(그림자 판독 영역 최대 휘도 14.5, 대비는 0.5053 `ok`라 `visual_readability`가 못 잡는다). 셰이더 컷에 얹는 변형이라 `norun`이다:
```json patch=shot norun
{"bloom":{"intensity":0.35}}
```
궤도 시험(yaw 30°, 렌즈 그대로). 셰이더 컷에 얹는 변형이라 `norun`이다:
```json patch=shot norun
{"camera":{"pos":[2.2281,0.6263,3.8592],"target":[0,0,0],"fov_deg":32}}
```
2패스: `bh_disk.png`를 한 번 연다. (1) 그림자 판독 영역이 8 이하인가(아니면 bloom 번짐). (2) 고리가 끊김 없는 테인가(화소 계단이면 σ < 1.5 px나 좌표 정밀도). (3) `u_gain` 1.0일 때 L/R이 목표 β와 맞는가. (4) lit ≤ 21%, 모서리 휘도 0인가.

## 우주·플라이바이 시네마 결합 규율
- 행성 스윙바이·발사 영상은 [00-cinema-playbook](../cinematic/00-cinema-playbook.md)의 전체 포스트 체인(`cine_*` 룩 + 렌즈·그레이드)을 거친다. `cinematic_agx` 단독은 쓰지 않는다.
- 카메라는 [camera-and-trailer-direction](../cinematic/camera-and-trailer-direction.md)의 Subject-to-Landmark Alignment를 따른다. 로봇식 슬루나 피사체 고정 추적을 쓰지 않고 행성·지평선 같은 랜드마크에 구도를 맞춘다.
- 볼류메트릭·플룸·재진입·Max-Q: 8~12 m 같은 좁은 경계구에서 밀도를 하드 컷하지 않는다(경계 전에 1% 미만으로 점근 감쇠). Max-Q를 분리된 원뿔 3개로, 핫 스테이징을 고정 방사 막대 루프로 하드코딩하지 않는다. 연속 후류(wake)와 노이즈 이류(advection)로 잇는다.

> 검증: 2026-12-09 절차적 모델(`bh.glb`)·`inspect`·`shot`(GPU). 셰이더 컷 `ok` 대비 0.5748, 클리핑 1.9453%, L/R 1.696, lit 20.0%, 그림자 판독 영역 최대 휘도 0, 광륜 121.5. yaw 30° 대비 0.5597. 미리보기 대비 0.6871. `cosmos` op는 PRO_LICENSE_REQUIRED.
