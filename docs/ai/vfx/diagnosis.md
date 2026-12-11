# FormFrame VFX 증상별 처방 (Opt-In)

렌더에서 의도하지 않은 품질 저하가 보일 때 훑어보는 표다. 의도한 연출이면 그대로 둔다. 자세한 배경은 [GUIDE.md](GUIDE.md).

| 증상 | 흔한 원인 | 처방 |
|---|---|---|
| 화면이 하얗게 날아감 | 큰 `bloom.intensity` + `add` 겹침 | `bloom.threshold` 1.0 이상, `bloom.intensity`와 파티클·트레일 `intensity`/`count` 감산. 배경 위 VFX는 톤맵이 안 걸린다 |
| 주인공 포즈가 묻힘 | 큰 입자·연기가 앞을 덮음 | 앞면 입자 `count`/`size` 축소, `offset`을 외곽·몸 뒤로, `ghost_trail`로 윤곽 보강 |
| 광원이 0프레임부터 계속 켜져 있음 | `point_lights`/`material_overrides`가 상수 | `light_keys`·`material_keys`로 `0 → 피크 → 0` |
| 캐릭터가 움직이면 이펙트가 허공에서 터짐 | 고정 `pos`와 `t0` | `attach: {"actor":0,"bone":"..."}` + `trigger`(`on_contact`/`on_hitstop`/`bone_speed_above`) |
| 연기·불꽃이 평면 덩어리 같음 | `smoke` 2D 입자만 겹침 | `vfx_fluid_2d`나 `kind:"mesh"` 3D 파편 |
| 데칼이 바닥에 스티커처럼 뜸 | `soft_depth` 없음, 바닥 반응 없음 | `soft_depth` 0.4+, 바닥 `roughness` 하향(`wet_concrete`), `point_lights` 반사 |
| 물보라·파편이 뿌옇게 번짐 | 강한 `lens.motion_blur`(카메라 움직임) | `lens.motion_blur` 완화, 갈라진 알갱이는 `ink_puff` + `alpha_erosion` + `edge_color` |
| 타격감이 평평함 | 예고·환경 반응 없음 | `material_keys` 예고, 피크에 `hitstops` + `impact_frames` + `light_keys` 섬광 |
| `custom_shader` 오류, 형태가 안 휘어짐 | CPU 렌더, 또는 프래그먼트 셰이더로 변형 시도 | GPU로 렌더. 메시 변형은 `mesh_sequence`/본으로 |
| 트리거 버스트·트레일이 안 나옴 | 트리거는 `[start_frame, end_frame]` 안에서만 평가. 단일 `frame` 스틸은 `bone_speed_above` 불가 | 구간을 `F+0` 이전부터 잡는다 |
| 검기 리본이 각짐 | 샘플률 부족(`subdivisions`만 올림) | `sample_fps`를 fps의 몇 배로 올리고 `subdivisions` 2 |
| 검기 시작에 갈고리 | 와인드업 반전 구간까지 이어짐 | `bone_speed_above`(최대 속도의 0.6배쯤)나 `t0`로 반전 뒤에서 시작 |
| 스파크가 위로 날아감 | `gravity`는 +Y 가속 | 떨어지는 불티는 `-9.8`, 오르는 연기·불씨만 양수 |
| 스파크가 바닥을 뚫음 | `floor_mode`는 `kind:"mesh"` 전용. `collision` 자식은 부모를 안 멈춤 | 부모 `life_s`를 바닥 도달 시간 이하로, 또는 `mesh` + `floor_mode:"bounce"` |
| Speed-Ramp 후 `on_hitstop`이 타격 전에 터짐 | `hitstops[].t`는 출력 시간 | `t = t_a + (τ_hit − τ_a) / s`로 재계산([GUIDE.md](GUIDE.md) 5-4) |
| 타격 정지 중 파티클이 계속 흐름/멈춤 | `time_scale_keys` 유무로 시계가 바뀜 | 멈추려면 `time_scale_keys: [{"t":0,"scale":1}]`, 흐르게 하려면 램프를 뺀다 |
| 색이 3단 이상 안 이어짐 | `color`는 2값 보간, 자식은 1단 | 부모 + 병렬 `expire` 자식으로 나눈다([GUIDE.md](GUIDE.md) 5-3) |
| `sparks`의 `alpha_erosion`이 안 먹음 | `smoke`·`ink_puff`만 읽는다 | 갈라진 알갱이는 `ink_puff` |

## 우주·플라이바이 장면
- 볼류메트릭·플룸은 8~12 m 경계구에서 뚝 끊기지 않게 경계 전에 1% 미만으로 서서히 줄인다. 연속 후류와 노이즈 이류(`vfx_particles`, `vfx_fluid_2d`, `ribbon_trails`)로 이어 붙이는 쪽이 자연스럽다.
