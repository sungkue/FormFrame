# FormFrame Optional VFX Craft Guide (Opt-In)

고퀄리티 VFX를 만들거나 다듬을 때만 참고하는 선택 가이드다. 프로젝트 규칙이나 사용자 요구가 있으면 그쪽이 우선이다.

바로 쓸 뼈대: `formframe tool template vfx_slash|vfx_water_wave|vfx_explosion|vfx_beam|vfx_aura --json`
유형별 레시피는 [recipes.md](recipes.md), 증상별 처방은 [diagnosis.md](diagnosis.md).

## 1. 핵심 원칙
- 이펙트는 보통 다섯 층으로 쌓으면 두께가 생긴다. 원인(Core) → 본체(Body) → 파편(Accent) → 공간 반응(Env) → 여운(Residue). 과밀해 보이면 층을 빼기보다 각 층의 `intensity`·`size`·`opacity`로 균형을 잡는 편이 자연스럽다.
- 밝기는 어둠 배경, 중간색 본체, 백색 핵의 3단으로 나누면 화이트아웃과 주인공 묻힘이 줄어든다. `tonemap_mode: "agx"`가 무난하다.
- 광원·발광은 상수보다 `0 → 피크 → 0` 곡선(`light_keys`, `material_keys`)이 예고와 여운을 만든다.
- 이펙트는 `attach` + `trigger`로 캐릭터에 붙이면 움직임을 따라간다.
- 연기·화염·안개는 `vfx_fluid_2d`가 2D 빌보드 파티클보다 입체적이다. 3D 파편은 `kind: "mesh"`.
- 스타일 클리셰에 얽매이지 않고 광학 원리(광량, 대비, 속도감)로 판단하면 된다.

## 2. 다섯 층과 기능
| 층 | 하는 일 | 주로 쓰는 기능 |
|---|---|---|
| Core | 예고·핵심 에너지 | `material_keys`, `light_keys`, `ring`/`bolt` |
| Body | 주 형상·궤적 | `vfx_trails`, `ribbon_trails`, `ghost_trail`, `vfx_fluid_2d`, `mesh_sequence`, `custom_shader` |
| Accent | 파편·물보라 | `vfx_particles`(`mesh`/`sparks`/`ink_puff`) + `attach`·`trigger` |
| Env | 충격·주변 반응 | `hitstops`, `impact_frames`, `shake`, `point_lights` |
| Residue | 잔열·젖음·여운 | `decal`(`soft_depth` 0.4+), `embers`/`smoke`, 바닥 `roughness` 변화 |

`custom_shader`는 GPU 전용(프래그먼트 셰이더 `vec4 shade_custom()`만)이고 CPU나 GPU 없는 `auto`에서는 오류다. 메시 변형은 `mesh_sequence`/`morph_keys`/본으로 한다. [GPU 가이드](../gpu.md).

## 3. 시작값 (H = 캐릭터 키)
| 등급 | 백색 핵 지속 | 도달 반경 | `bloom.intensity` |
|---|---|---|---|
| 일반기 | 1~3 f | 0.6H 이하 | ~0.35 이하 |
| 스킬 | 2~4 f | 1.0H 안팎 | 0.35~0.55 |
| 궁극기 | 3~5 f | 1.5H+ | 0.55~0.85 |

출발점이며 보고 조정한다.

## 4. 요령
- 형태와 질감을 나누면 편하다. 파도·기둥처럼 메시가 휘는 움직임은 `mesh_sequence`나 본으로, 표면의 Fresnel·코스틱스·거품은 `custom_shader`로.
- 날카로운 알갱이 실루엣이 중요하면 `blend: "alpha"` + `alpha_erosion` + `edge_color`를 쓴다.
- 바닥 데칼은 `soft_depth` 0.4+에 바닥 `roughness`를 낮추거나 `point_lights` 반사를 곁들이면 스티커 느낌이 줄어든다.
- 피사체 속도감은 `ribbon_trails`·`ghost_trail`로 만든다. 아래 `lens.motion_blur` 항목 참고.

## 5. 엔진 제약과 함정 (실행으로 확인된 것)

- `lens.motion_blur`는 카메라 블러다. 영상에서 카메라가 움직일 때만 번지고, 스틸이나 고정 카메라에서는 피사체가 빨라도 변화가 없다.
- `alpha_erosion`은 `vfx_particles`의 `kind: "smoke"`·`"ink_puff"`에서만 읽힌다. `sparks`·`mesh`·트레일에 넣으면 효과가 없거나(트레일은 스키마 오류) 무시된다. 갈라진 알갱이는 `ink_puff`로 만든다.
- `gravity`는 +Y 가속이다. 떨어지는 스파크는 음수(`-9.8`), 떠오르는 연기·불씨는 양수. `vfx_explosion` 템플릿과 일부 예전 레시피의 `sparks` `gravity: 11`은 위로 날아가고, 상승 `embers`의 음수 `gravity`는 떨어진다.
- `floor_mode`(`bounce`/`splat`)는 `kind: "mesh"`에서만 동작한다. 그 외 kind에서는 바닥을 뚫고 내려간다.
- `tonemap_mode`는 주인공·지오메트리 픽셀에만 적용되고, `atmosphere` 없는 배경 위 VFX는 톤맵을 거치지 않는다. 배경 위 화이트아웃은 `color × intensity`와 `add` 겹침 수(`count`)로 줄인다.
- 트리거는 렌더 구간 `[start_frame, end_frame]` 안에서만 평가된다. 단일 `frame` 스틸에서는 `bone_speed_above`가 발화하지 않고(프레임 2개 이상 필요), `on_hitstop`은 스틸이 발화 프레임과 정확히 같을 때만 발화한다.

### 5-1. 발화 박자
백색 핵·링·스파크는 타격 직후 몇 프레임(`F+0..F+3`, 30fps 기준 약 0.13초)에 몰면 선명하다. 남는 연기·잔광은 엔진 기본 감쇠(알파는 나이에 따라 선형, 크기는 `size[0]→size[1]` 선형)에 맡기고 키를 더 넣지 않아도 된다. 주인공 앞을 덮는 연기는 몸 뒤쪽으로 옮기거나(`attach.offset`은 본 로컬 좌표라 리그·카메라마다 뒤쪽 방향이 다르다) `opacity`를 낮춘다. 연기에 `offset_frames`만 주면 오히려 더 가릴 수 있다.

### 5-2. `ribbon_trails` 와 `vfx_trails`
- `ribbon_trails`: 실제 포즈를 `sample_fps`로 샘플하고 샘플 사이를 Catmull-Rom으로 `subdivisions`개 보간한다. HDR 백색 날 끝, 나이에 따라 폭·알파가 줄어드는 검기에 어울린다.
- `vfx_trails`: 최소 120 Hz로 샘플하고 직선 쿼드로 잇는다. `edge_color`·`noise`·`texture`로 끝단 번짐·결을 줄 수 있고 `color`는 0..1이다.
- 각져 보이면 보간이 아니라 샘플률이 원인인 경우가 많다. `sample_fps`를 fps의 몇 배(손이 한 프레임에 크게 움직일수록 큰 배수)로 올리고 `subdivisions`는 2 정도면 충분하다.
- 와인드업 정점에서 방향이 뒤집히며 생기는 갈고리는 `trigger: bone_speed_above`(손 최대 속도의 0.6배쯤)나 `t0`로 시작을 반전 뒤로 미루면 사라진다.
- `ribbon_trails`의 `alpha_curve`는 나이에 따른 감쇠만 정하고, 갈라진 끝은 `texture`(알파 컷)로 만든다.

### 5-3. `sub_emitters` 다단 폭발과 냉각 색
엔진 제약:
- 자식은 1단까지다. 자식에는 `sub_emitters`·`pos`·`attach`·`trigger`·`t0`·`t1`·`collide_aabb`와 `texture`·`model`·`erosion_map`·`back_texture`·`custom_shader`·`kind:"mesh"`를 쓸 수 없다. 부모당 최대 4개.
- `on: "collision"`은 부모가 바닥 `floor_y`나 `collide_aabb`에 처음 닿을 때 1회 발생하고, 부모의 위치·속도는 그대로다(튐을 더할 뿐 부모를 멈추지 않는다).
- `on: "expire"`는 부모 수명 끝이 `end_frame` 이하일 때만 나온다.
- 자식 `count`를 비우면 자식 이미터의 `count`(미지정 24, `ring`·`bolt`·`decal`은 1)가 들어간다. 의도가 있으면 명시한다.
- 파티클 `color`는 두 값의 선형 보간뿐이라 한 입자로 3단 이상 색 변화는 안 된다. 그래서 흑체 냉각 같은 다단 색은 부모 하나 + 병렬 `expire` 자식으로 나눈다.

색 시작점(sRGB 0..1, 양식화된 값, 보고 조정):
| 단 | `color` [시작, 끝] | 이미터 |
|---|---|---|
| 피크 섬광·불티 (3500K→1800K) | `[1,0.77,0.54]` → `[1,0.49,0]` | `ring` `add`(`life_s` ~0.1), `sparks` 부모 |
| 냉각 불씨 (1000K→800K) | `[1,0.22,0]` → `[0.45,0.05,0]` | `expire` 자식 `embers`, `intensity`는 부모의 절반쯤 |
| 흑연기 | `[0.10,0.09,0.08]` → `[0.03,0.03,0.03]` | `expire` 자식 `smoke` `alpha`, `opacity` ~0.55 |
| 바닥 튐 | `[1,0.49,0]` → `[0.45,0.05,0]` | 아래로 쏜 `sparks` 부모의 `collision` 자식 |

바닥에서 부모를 끊고 싶으면 부모 `life_s`를 바닥 도달 시간(높이 h, 아래 속도 v, 중력 g 양수일 때 `(−v + √(v²+2gh)) / g`) 이하로 두거나 `kind:"mesh"` + `floor_mode:"bounce"`를 쓴다. 다만 `life_s`를 줄이면 `collision` 자식 튐도 크게 준다. 어두운 배경에서는 흑연기가 거의 안 보이므로 밝은 배경 앞에서 쓰면 좋다.

배경 위 링·스파크는 `color × intensity`의 채널이 1을 넘으면 흰색으로 잘려 색이 안 남는다. 색을 남기려면 `min(color 채널) × intensity`를 1 안팎으로 두고, 의도한 백색 핵은 그대로 둔다.

### 5-4. Speed-Ramp(`time_scale_keys`)와 트리거
- `hitstops[].t`와 `on_hitstop`은 출력 시간 기준이다. 램프가 있으면 일정 배율 `s` 구간이 출력 `t_a`(시뮬 `τ_a`)에서 시작할 때 `t = t_a + (τ_hit − τ_a) / s`로 다시 계산해야 타격에 맞는다.
- `bone_speed_above`·`on_contact`는 시뮬 시간으로 속도를 재므로 임계(m/s)를 배율로 나누지 않는다.
- `time_scale_keys`가 하나라도 있으면 파티클·트레일도 시뮬 시계로 흐르고(타격 정지 중 멈춘다), 없으면 출력 시간으로 계속 흐른다. 한 샷에서 둘을 섞을 수 없다. 멈추게 하려면 `{"t":0,"scale":1}` 하나만 넣어도 된다.
- `on_hitstop`은 `hitstops[].t`를 직접 옮겨야 한다(자동 동기화는 속도·접촉 트리거에만 해당).
- 시간 제어는 내보낸 GLB에 남지 않는다. 게임 엔진에서는 같은 배율을 런타임에 다시 건다.

### 5-5. 진공 장면과 한계
- `background:"vacuum"`은 검은 배경과 진공 반사 환경을 켠다. 파티클 기본값은 대기 가정(`sparks` `gravity` -5, `drag` 0.6, `smoke` 부력)이므로 진공에서는 `gravity:0`, `drag:0`을 명시하고 `smoke` 대신 `sparks`·`embers`를 쓴다.
- 자식 2단 이상, 부모당 자식 5개 이상, 이벤트당 자식 257개 이상, 이미터당 2001개 이상, 파티클-유체 상호작용은 코어 근사 밖이다. 예약 필드 이름(`cosmos`, `terra_fsi`, `terra-fsi`, `fsi_2way`, `fsi-2way`)을 커뮤니티 바이너리에 넣으면 `PRO_LICENSE_REQUIRED`로 거부된다. `world`는 예약어가 아니라 알 수 없는 필드 오류다.

## 예시: 타격 피크 (링 + 스파크 + 몸 뒤 연기)
```json
{"op":"shot","model":"hero_sword.glb","clip":"Slash","renderer":"cpu","start_frame":14,"end_frame":44,"width":640,"height":360,"tonemap_mode":"agx","camera":{"distance":3.4},"hitstops":[{"t":0.6,"duration_s":0.1}],"output":"g_hit_peak.mp4","vfx_particles":[{"kind":"ring","attach":{"actor":0,"bone":"chest","offset":[0,0,0.35]},"trigger":{"kind":"on_hitstop"},"blend":"add","color":[[1,0.95,0.85],[1,0.5,0.15]],"intensity":3.2,"size":[0.06,1.2],"life_s":0.13},{"kind":"sparks","attach":{"actor":0,"bone":"chest","offset":[0,0,0.35]},"trigger":{"kind":"on_hitstop"},"count":32,"speed":5,"gravity":-9.8,"life_s":0.3,"color":[[1,0.95,0.8],[1,0.35,0.05]],"intensity":3},{"kind":"smoke","attach":{"actor":0,"bone":"chest","offset":[0,0,-0.4]},"trigger":{"kind":"on_hitstop","offset_frames":3},"count":12,"size":[0.2,0.6],"life_s":1.2,"speed":0.6,"dir":[0,1,0],"spread_deg":60,"opacity":0.4}]}
```
