# FormFrame Domain Guide: `modeling`

> **CLI 드릴다운**: `formframe tool domain modeling --json` | `formframe tool describe --op <op> [--fields a,b.c] [--full] --json` | `formframe tool template retopo_bake --json`

## 주요 op
- **`forma`**: 프로시저럴 3D 모델링. 불리언, 스윕, `loft`, `revolve`, `extrude2d`, `subsurf`, `remesh`, `unwrap`. `#include` / `#include_once` 전처리가 된다.
- **`mesh-polish`**: 모서리 베벨(`auto` / `edge_bevel` / `sdf_fillet`), `part_rules`, 파팅 음각 `grooves`(`plane_ring` / `collar_groove` / `line_groove`), QEM 단순화.
- **`retopo`**: 게임/모션용 리토폴로지(`skin_aware` / `voxel` / `instant_meshes`).
- **`bake-maps`**: 하이폴에서 로우폴 UV로 베이크(`base_color`, `normal`, `ao`, `curvature`, `cavity`, `edge_wear`, `metallic_roughness`). GLB 임베드와 PNG 내보내기.
- **`assemble`**: 본 소켓 부착(`rigid`), 의상 스킨 이식(`weight_transfer`, 필요하면 `source_mesh`), `hide_meshes`.

## 요령
- **좌표계**: Forma는 Z-up이고, GLB로 내보낼 때 Y-up으로 바뀐다. `(x_gltf, y_gltf, z_gltf) = (x_forma, z_forma, -y_forma)`.
- **문법**: 모를 때는 `formframe forma spec`을 본다(`box`, `cyl`, `loft`, `revolve`, `add`, `cut`, `def f(x)=...`). 곡선·스윕·`extrude2d`는 `forma spec curves`에 있다.
- **토큰**: `forma`를 `"compact": true`(`--compact`)로 부르면 정상 시 한 줄 요약만 온다.
- 보통 블로킹과 실루엣(`forma`), 덩어리와 곡면 보강, 모서리 마감(`mesh-polish`), 리토포·UV·베이크, 렌더(`shot`) 순으로 많이 간다.
- 칼날 같은 생모서리는 2~3 세그먼트 베벨을 주면 덜 CG처럼 보인다. 베벨 크기는 큰 덩어리(0.004~0.006m) > 중간 파츠(0.003m) > 칼날 능선(0.002m, 또는 `preserve_sharp`) 순이 무난하다.
- 파츠 접합부에 홈(`grooves`)을 파고 `curvature`/`cavity`, `edge_wear`를 얹으면 관통해 박은 느낌이 줄어든다.
- 디테일 없는 넓은 면을 충분히 남기면 디테일이 산다(대략 70:20:10).
- `retopo` `skin_aware`로 하이폴 베벨을 살리려면 `ratio` 0.85~0.90, `crease_angle_deg` 20, `smooth_iters` 0 근처에서 시작한다.

## 엔진 제약
- `mesh-polish` QEM 단순화: `simplify_target_ratio`(0.05~1) 또는 `simplify_max_tris`(우선)를 주면 UV·노멀·스킨 웨이트를 유지하며 줄인다. `lock_borders`·`preserve_uv_seams`가 기본 true라 플랫 셰이딩 메시는 거의 안 줄어든다. 베벨 필드(`bevel_radius`, `grooves`, `part_rules`, `segments`, `mode`≠`auto`)와 함께 주면 오류다.
- 출력 파일이 이미 있으면 덮어쓰지 않고 오류가 난다. 새 이름을 쓴다.
- forma `mat("이름")`은 매번 새 재질을 만든다. 색을 빼면 기본 회색이 되고 같은 이름 재질이 둘 생긴다. 색은 변수(`red=(0.6,0.05,0.05)` → `mat("coat", color=red)`)나 재질 함수(`def coat(m)=m | mat("coat",color=red)`)로 넘긴다.
- forma `mirror(x)`는 원본 + 대칭본을 합친다(대칭 한 몸 만들기). 반대편 파트만 따로 만들려면 `scale(-1,1,1)`.
- 파이프(`|`) 뒤에는 내장 op만 온다. `def` 함수는 `coat(box(...))`처럼 호출로 쓴다. 여러 개 붙이기는 메시 리스트 대신 `add(sphere(0.05), at=[(x,y,z) for ...])`. 메시 리스트를 이름에 담으면 경고 없이 사라진다.
- `extrude2d`는 `z0, z1`을 둘 다 적는다. 생략하면 0..1, 하나만 주면 그 값이 z0가 된다.
- `forma render` 미리보기는 감마 변환이 없어 색이 어둡고 진하다. 색은 `shot`으로 본다.
- `batch` 안 `shot`의 `output`은 무시되고 `<root_dir>/<action>/<version>/sheets/<id>.png`에 저장된다. 경로는 결과의 `steps[].product`에 있다.

## 레시피 1: 무기 생성 → 캐릭터 부착 → 렌더 (`batch`)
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
의상·갑옷처럼 캐릭터와 함께 휘어야 하면 `attach[].mode`를 `"weight_transfer"`로 바꾼다.

## 레시피 2: AI 3D 하이폴 → 리토폴로지 → 맵 베이크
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
비다양체·멀티쉘·UV 없는 지저분한 AI 메시면 `mode`를 `"voxel"`로 바꾼다. 워터타이트 리메시, 자동 LSCM UV, 스킨 웨이트 이식까지 해 준다.
