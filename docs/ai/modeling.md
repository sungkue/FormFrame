# FormFrame Domain Guide: `modeling` (7 ops)

> **CLI 드릴다운**: `formframe tool domain modeling --json` | `formframe tool describe --op <op> [--fields a,b.c] [--full] --json` | `formframe tool template master_modeling --json`
> **선택적 Craft 카드(Opt-In)**: 상업급 품질이 필요할 때만 해당 카드 1~2개를 연다 — [베벨 위계](craft/modeling/hard-surface-bevel.md) · [유기체 비례](craft/modeling/organic-proportion.md) · [리토포·UV 베이크](craft/modeling/retopo-and-uv-bake.md) · 색인 [craft/INDEX.md](craft/INDEX.md)

## 소속 명령 (7개)
- **`forma`**: 프로시저럴 3D 모델링·불리언·스윕·`loft`·`revolve`·`subsurf`·`remesh`·`unwrap` (`#include` / `#include_once` 전처리, `compact: true` 권장).
- **`mesh-polish`**: 순수 Rust 하이폴리 모서리 마감 & 파팅 음각 엔진 (`mode`: `auto` / `edge_bevel` / `sdf_fillet`, `part_rules` 와일드카드·`preserve_sharp`, `grooves`: `plane_ring` / `collar_groove` / `line_groove`, 가중 노멀 재계산).
- **`retopo`**: 게임/모션용 리토폴로지 (`skin_aware` Crease/관절 보호 QEM + Delaunay Edge-Flip + Taubin 정화 + 공용 등척성 셸프 UV 패커 / `voxel` / `instant_meshes`).
- **`bake-maps`**: 하이폴 → 로우폴 멀티스레드 UV 텍스처 베이크(`base_color`, `normal`, `ao`, `curvature`, `cavity`, `edge_wear` 마모/캐비티 합성 및 `metallic_roughness`) 후 GLB 임베드 + PNG 내보내기.
- **`assemble`**: 무기·소품 본 소켓 부착(`rigid`), 의상 스킨 이식(`weight_transfer`, 필요 시 `source_mesh`), 기존 파츠 숨김(`hide_meshes`).
- **`mesh-qa`**: 무렌더 정량 조형·마감 게이트(`stage: 1..4`, `style`: `hard_surface` / `organic` / `stylized`, `compact: true` 지원) + `suggested_patches` 리포트(No Silent Override).
- **`shape-diff`**: 레퍼런스 이미지 역투영 비례·실루엣 대조 (`auto_align`, `silhouette_iou`, `slice_errors`, 4색 차분 오버레이 PNG).

## 도메인 핵심 불변 규칙
1. **좌표계**: Forma는 **Z-up**이고 GLB 익스포트 시 Y-up(`(x_gltf, y_gltf, z_gltf) = (x_forma, z_forma, -y_forma)`)으로 변환된다.
2. **Forma 문법 사전 확인**: 스크립트 작성 전 `formframe forma spec`으로 실존 문법을 확인한다. (`box`, `cyl`, `loft`, `revolve`, `add`, `cut`, `def f(x)=...` 단일 식 문법).
3. **토큰 절감**: `forma`와 `mesh-qa`는 `"compact": true`(`--compact`)를 기본 사용하여 정상 시 1줄 요약만 받고, 실패 시에만 결함 구간을 확인한다.
4. **무음 수정 금지**: `mesh-qa`·`shape-diff`는 메시를 수정하지 않고 정량 수치와 `suggested_patches`만 반환한다.
5. **QEM 단순화 모드 (`mesh-polish`)**: `simplify_target_ratio`(0.05~1) 또는 `simplify_max_tris`(우선)를 주면 베벨·용접 없이 Garland–Heckbert QEM 엣지 붕괴로 원본 속성(UV·노멀·`JOINTS_0`/`WEIGHTS_0`)을 유지한 채 감축하고, `optimize_vertex_cache`(기본 true)로 Forsyth 인덱스 재정렬 + 첫 사용 순 버텍스 재배열을 한다. 붕괴는 엔드포인트 배치라 UV·스킨 값이 섞이지 않고 웨이트는 합 1.0으로 재정규화된다. `lock_borders`(외곽·구멍 테두리 고정)와 `preserve_uv_seams`(UV 솔기 고정)는 기본 true이며, 분리 노멀(하드 엣지)도 고정되므로 플랫 셰이딩 메시는 거의 줄지 않는다. `max_geometric_error`는 원본 정점 이동 상한(메시 로컬 단위)으로, 생략 시 제한이 없고 설정 시 목표 감축량에 도달하지 못할 수 있다. 모프 타깃은 제거되고 `warnings`에 기록된다. 베벨 필드(`bevel_radius`, `grooves`, `part_rules`, `segments`, `sdf_resolution`, `taubin_iters`, `mode`≠`auto`)와 함께 주면 오류다.
   ```json
   {"op":"mesh-polish","model":"hero_skinned.glb","output":"hero_lod1.glb","simplify_target_ratio":0.25,"compact":true}
   ```

---

## 5단계 마스터 모델링 폐쇄 루프 (Master-Class 5-Stage Gate)

AI 프로시저럴 모델링의 4대 함정(**① 베벨 없는 90° $C^0$ 생모서리, ② 생관통 결합부, ③ 100% 과밀 노이즈 디테일, ④ 텍셀 밀도 불균형·UV 겹침**)을 정량 수치와 진단 AOV로 차단한다(`examples/master-modeling-polish-batch.json` 참고).

| 단계 | 목표 | 핵심 `op` · 패스 | 자동 합격 게이트(`passed: true`) |
|---|---|---|---|
| **1단계** | 블로킹·실루엣 대조 | `forma --scene` → `mesh-qa(stage:1)` + `shape-diff` | `watertight: true`, `floating_islands == 0`, `silhouette_iou >= 0.85`, `aspect_ratio_err_pct <= 12%` |
| **2단계** | 2차 덩어리·곡면 흐름 | `forma` 보강 → `mesh-qa(stage:2)` + `shot(passes:["rgb","zebra"])` | `sliver_face_ratio <= 0.03`, `secondary + micro >= 5%` |
| **3단계** | 하이폴리 모서리·음각·캐치라이트 | `mesh-polish` → `mesh-qa(stage:3)` + `shot(look_preset:"modeling_catchlight", passes:["rgb","zebra","curvature"])` | `razor_edge_ratio <= 0.05`, `shading_pinch_count == 0`, `rest_pct >= 45%` |
| **4단계** | 게임용 리토포·UV·PBR 마모 베이크 | `retopo(only_if_pass:"@qa_stage3", unwrap_uv:true)` → `bake-maps(maps:[..., "curvature", "cavity"], edge_wear:{...})` → `mesh-qa(stage:4)` | `watertight: true`, `uv_overlap_ratio <= 0.02`, `texel_density_cv <= 0.35`, `razor_edge_ratio <= 0.05` |
| **5단계** | 최종 시네마틱 구도·룩데브 | `framing-qa` → `shot(look_preset:"cinematic_agx" / "ink_wash_drama")` | `framing_qa.passed == true`, `visual_readability` 양호 |

### 안티 프로그래머 아트 4원칙
1. **칼날 생모서리 제거**: `mesh-qa(stage:3)`에서 `razor_edge_ratio > 5%`면 `mesh-polish`로 2~3 세그먼트 베벨과 가중 노멀을 적용한다.
2. **차등 베벨 위계 (`part_rules`)**: 외곽 대덩어리(`0.004~0.006m`) > 중간 파츠(`0.003m`) > 칼날 능선(`0.002m` 또는 `preserve_sharp: true`)으로 빛 잡힘 계층을 설계한다.
3. **생관통 금지 (`grooves`)**: 파츠 접합부에 `plane_ring`·`collar_groove`·`line_groove` 파팅 음각 홈을 파고 `curvature`/`cavity` + `edge_wear`로 음영과 마모를 합성한다.
4. **70:20:10 여백과 2중 검증**: 무디테일 휴식면(`rest_pct >= 45%`)을 지키고 `modeling_catchlight`(`zebra` + `curvature`)로 찝힘 0건을 확인한 뒤 최종 렌더한다.
   - 팁: `retopo`에 `skin_aware`로 하이폴 베벨을 보존하려면 `ratio: 0.85~0.90`, `crease_angle_deg: 20.0`, `smooth_iters: 0`을 권장한다.

---

## 실전 레시피

### 레시피 1 — Forma 무기 생성 → 캐릭터 부착 → 고화질 컷 (`batch`)
```json
{
  "op": "batch",
  "root_dir": "./out",
  "actions": [{
    "name": "hero_sword_cut",
    "version": "v1",
    "steps": [
      {
        "id": "sword",
        "op": "forma",
        "args": ["eval", "--strict", "-"],
        "stdin": "blade = box(0.04, 0.015, 0.85) | align_z0(0.15) | bevel(sharp, 0.004)\nguard = box(0.16, 0.03, 0.025) | align_z0(0.13)\nhilt = cyl(0.016, 0.14) | align_z0(0)\nweapon = blade | add(guard) | add(hilt) | mat(\"steel\", color=(0.8,0.82,0.88), metallic=0.9, roughness=0.25)"
      },
      {
        "id": "armed",
        "op": "assemble",
        "model": "hero.glb",
        "hide_meshes": ["OldSword"],
        "attach": [
          { "model": "@sword", "parent_bone": "hand.R", "offset": [0, 0.04, 0], "rot_deg": [90, 0, 0], "mode": "rigid" }
        ]
      },
      {
        "id": "final_shot",
        "op": "shot",
        "model": "@armed",
        "clip": "Attack",
        "quality": "high",
        "look_preset": "cinematic_agx",
        "width": 1280,
        "height": 720,
        "passes": ["rgb", "depth", "normal", "mask"]
      }
    ]
  }]
}
```
> 의상·갑옷처럼 캐릭터와 함께 휘어야 하는 파츠는 `attach[].mode`를 `"weight_transfer"`로 바꾸고 필요 시 `"source_mesh": "BodyMesh"`를 지정한다.

### 레시피 2 — AI 3D 하이폴 메시 → 리토폴로지 → 맵 베이크
```json
{
  "op": "batch",
  "root_dir": "./out",
  "actions": [{
    "name": "monster_opt",
    "version": "v1",
    "steps": [
      {
        "id": "low",
        "op": "retopo",
        "model": "raw_highpoly.glb",
        "mode": "skin_aware",
        "target_faces": 12000,
        "joint_protect": 4.0,
        "smooth_iters": 1,
        "preserve_skin": true,
        "unwrap_uv": true
      },
      {
        "id": "baked",
        "op": "bake-maps",
        "high": "raw_highpoly.glb",
        "low": "@low",
        "maps": ["base_color", "normal", "ao", "curvature", "cavity"],
        "size": 1024,
        "pad_px": 4,
        "export_pngs": true
      }
    ]
  }]
}
```
> 비다양체/멀티쉘/UV 없는 지저분한 AI 메시라면 `retopo`의 `mode`를 `"voxel"`로 바꾸면 내장 Forma로 워터타이트 리메시 + 자동 LSCM UV 언랩 + 스킨 웨이트 이식까지 처리된다. `skin_aware`에서는 `align_joint_loops`, `crease_angle_deg`, `purify_slivers`, `edge_flip_iters`를 조합해 `purify_stats`와 `mesh_health` 개선 수치를 바로 확인할 수 있다.
