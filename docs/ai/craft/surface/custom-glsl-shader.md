# 커스텀 GLSL 셰이더: 재질 1개를 내 수식으로
> 프리셋·`shader`로 안 되는 룩(림 글로, 홀로그램, 스캔라인)을 메시 1개에 | op: `shot` `material_overrides[].custom_shader` | 선행 무렌더 게이트: `shot --dry-run`(파일·`shade_custom`·금지 토큰·uniform 이름) → GPU 320×180 1장(컴파일) | 경계: 확장 패스(`RenderPassHook`) GLSL은 아래 "자동 스윕" 둘째 줄만 다룬다.

언어 = GLSL 330 core 조각 셰이더 본문. 엔진이 `#version`·입력·`main()`을 앞뒤에 붙인다(`src/gpu/shaders.rs:3458-3541`). 파일은 `vec4 shade_custom()` 하나를 정의하고 `#version`·bindless·`imageStore`·`atomicCounter`를 쓰지 않는다(256 KiB, UTF-8, `src/material/procedural.rs:584-617`). GPU 전용이라 CPU 폴백이 없다(`src/shot/renderer.rs:27-39`).

## 최소 잡
`rim.glsl`:
```glsl
vec4 shade_custom() {
    float rim = 1.0 - abs(normalize(v_view_norm).z);
    vec3 c = u_mat_color.w > 0.5 ? u_mat_color.rgb : vec3(0.2, 0.6, 1.0);
    return vec4(c * (0.3 + glow_gain * pow(rim, rim_exp) * (0.8 + 0.2 * sin(u_time * 4.0))), 1.0);
}
```
`job.json`(파일에 `uniform`을 다시 선언하지 않는다. 엔진이 `uniforms` 키로 선언해 중복 선언은 C1038 컴파일 실패):
```json
{"op":"shot","model":"prop.glb","frame":0,"width":320,"height":180,"output":"rim.png","look_preset":"studio_pbr","material_overrides":[{"match":"*","custom_shader":{"glsl":"rim.glsl","blend":"opaque","uniforms":{"glow_gain":2.0,"rim_exp":3.0}}}]}
```
- `blend` 기본값은 `alpha`다(불투명 메시는 `"opaque"` 명시). `depth_write` 기본 = opaque일 때만 true. 반환 alpha × `u_mat_opacity`.
- `uniforms` 값: 숫자 → `float`, 2~4개 배열 → `vec2`~`vec4`. `textures`(최대 4) → `u_tex0`~`u_tex3` + `u_has_custom_tex[i]`.

## 내장 입력 (선언 없이 쓴다)
| 종류 | 이름 |
|---|---|
| varying | `v_world_pos` `v_world_norm` `v_view_norm` `v_uv0` `v_uv1` `v_color` `v_cam_z` |
| 시간 | `u_time`(s) `u_frame` |
| 카메라 | `u_view_eye` `u_view_right` `u_view_up` `u_view_back` `u_view_focal` `u_view_size` `u_view_range` `u_view_near` `u_view_ortho` |
| 재질 | `u_mat_color`(w = override `color` 있음 1) `u_mat_emit` `u_mat_opacity` `u_uv_offset` `u_uv_scale` `u_base_tex` + `u_has_base_tex` |
| 장면 | `u_scene_rt1`(xyz 뷰 법선, w 1/깊이) `u_pbr` `u_is_blend` |

## 셰이더 검사
`shader-check` CLI 명령은 없다. 1차는 `formframe shot --standalone --dry-run --json job.json`: `shade_custom` 누락·금지 토큰·빈 경로·잘못된 uniform 이름을 렌더 없이 잡는다. GLSL 문법·미정의 변수는 dry-run을 통과하고 GPU 컴파일에서만 나온다: `custom_shader '<경로>' (user code starts at expanded line N): ... 0(L)` → 내 파일 줄 = L − N + 1. 그래서 게이트는 320×180 `--no-autotune` 1장이다.

## 자동 스윕 (`explore`)
- 재질 셰이더: GLSL을 읽지 않는다. 스윕 축은 JSON 숫자 잎 `material_overrides.<i>.custom_shader.uniforms.<이름>`이다. 범위는 이름 휴리스틱(`gain|intensity|emission|density` 0.1~8 로그, `exp|power|sharpness|falloff` 1~12, 그 밖 현재 값 0.25~4배, `src/shader_contract.rs:111-131`). 파일에만 선언한 `uniform float`는 값 0이고 스윕되지 않는다.
- 확장 패스 GLSL(`RenderPassHook::glsl_source`): 주석 없는 `uniform float <이름>`을 자동 반사해 축 `<필드>.<이름>`으로 스윕한다. 시스템 uniform(`time` `dt` `resolution` `aspect` `frame` `mouse` `near` `far` `exposure` 등, `u_`/`uX` 접두 포함)은 뺀다. `// @param <이름> min= max= jnd= default= log`가 휴리스틱을 덮는다. 스윕 전 `shader-check`(괄호 균형·`void main`·중복 uniform)가 자동으로 돌아 실패하면 `shader-check <필드>: ...` 오류(`src/autotune.rs:198-226`).

```powershell
.\target\release\formframe.exe explore material_overrides.0.custom_shader.uniforms.glow_gain,material_overrides.0.custom_shader.uniforms.rim_exp --standalone --json job.json
.\target\release\formframe.exe explore material_overrides.0.custom_shader.uniforms.glow_gain,material_overrides.0.custom_shader.uniforms.rim_exp --standalone --pick-cell 5 --out-patch rim_patch.json --json job.json
.\target\release\formframe.exe shot --standalone --override rim_patch.json,output=rim_final.png --json job.json
```
1행: 3×3 시트 + `hint_cell`(실측 축 격자 glow_gain 1.333/2/3, rim_exp 1.167/3/4.833). 2행: 렌더 없이 셀 값만 패치로. 3행: 확정(기존 출력은 덮어쓰지 않으므로 `output=`로 새 이름). 시트에서 원하는 룩이 없으면 숫자 대신 수식을 바꾼다(구조가 바뀌면 장부 리셋).

## 의도한 색 효과
네온·색수차처럼 일부러 튀는 색은 probe 경고를 면제한다: `--allow chromatic_skew`(쉼표로 여럿, 대소문자 무관) 또는 잡 JSON `"intent_allow":["chromatic_skew"]`. 코드 4종: `chromatic_skew`(마젠타·클리핑 픽셀 비율), `isotropic_halo_bleed`, `hero_occlusion`, `skirt_spill_exceeded`(`src/probe.rs:5-9`).

> 검증: 2026-12-10 `target\release\formframe.exe`. 위 잡 dry-run `planned`, GPU 렌더 `probe ok`. `shade_custom` 없는 파일은 dry-run 오류, 미정의 변수·uniform 재선언은 렌더에서 오류(expanded line 54 = 파일 1줄). `explore` 2축 9셀, `--pick-cell 5 --out-patch` → `{"params":{...},"scope":...}`, `--override` dry-run `planned`.
