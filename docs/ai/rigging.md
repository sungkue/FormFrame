# FormFrame Domain Guide: `rigging` (2 ops)

> **CLI 드릴다운**: `formframe tool domain rigging --json` | `formframe tool describe --op <op> [--fields a,b.c] [--full] --json` | `formframe tool template auto_rig_and_inspect --json`
> **선택적 Craft 카드(Opt-In)**: 상업급 품질이 필요할 때만 해당 카드 1~2개를 연다 — [골격·스킨 변형](craft/rigging/skeleton-skin-deform.md) · [의상·소켓 부착](craft/rigging/apparel-and-sockets.md) · 색인 [craft/INDEX.md](craft/INDEX.md)

## 소속 명령 (2개)
- **`inspect`**: GLB의 노드·본 계층·클립·메시·재질·본 로컬 축 힌트(`twist`/`flexion`, `limb_axes`) 및 BVH 격자/UV 건전성(`mesh_health`) 조회.
- **`rig`**: 정적 메시 자동 골격 생성(`auto_skeleton`) + 복셀 측지선(`geodesic`) LBS 스키닝 + `twist_bones` + 선언형 `weight_edit` + 극단 각도 스트레스 `rig_qa`.

## 도메인 불변 규칙 & 모범 사례
1. **항상 `inspect(compact: true)`부터 호출**:
   - 본·클립·메시 이름이 비었거나 중복되면 `inspect`가 반환하는 `"#인덱스"` 표기를 사용한다.
   - 독립 `inspect`는 조건에 따라 경량 fast-path를 사용한다. `deep: true`는 전체 정점 디코드와 `mesh_health` 검사를 강제한다. `compact: true`는 요약과 `key_bones`/`limb_axes` 로컬 축을 노출한다.
2. **자동 리깅 & 측지선 스키닝 (`rig`)**:
   - `mode`: `"auto"` | `"bind"` | `"weight_edit"` | `"qa_only"`.
   - `mode: "auto"`/`"bind"`는 대칭면·중심축(Medial Axis) 추출과 선택적 `landmarks`만으로 휴머노이드(`"humanoid"`), 4족(`"quadruped"`), `"custom"` 골격을 생성하고 일관된 본 롤(`+Y` 트위스트, `+X` 주 굽힘축)과 선택 `twist_bones`를 표준 glTF 2.0 LBS(`JOINTS_0`/`WEIGHTS_0`/`inverseBindMatrices`, 최대 4영향 정규화)로 내보낸다.
   - `binding: "geodesic"`(기본)은 BVH 기반 내부 복셀 최단 경로(26-이웃 다익스트라)를 사용해 허벅지 안쪽·겨드랑이 간섭(Cross-bleed)을 차단한다.
   - 기존 Mixamo/Unity·VRM/Unreal 계열 본 매핑과 쓰러짐·뼈 신장 예외는 `score`의 `humanoid_rig`, `allow_fall`, `allow_bone_stretch`에서 다룬다.
   - `weight_edit`의 `isolate_branches`·`falloff_curve`(`"sharpen"`/`"smooth"`) 및 극단 각도(±90°~120° 등 `qa_angles_deg`) 인메모리 스트레스 테스트 `rig_qa: true`로 사탕 포장지 부피 붕괴·반대 사지 끌림·웨이트 스파이크를 검출하고 `suggested_patches`를 받는다.

## 빠른 사용 예시
```json
{
  "op": "batch",
  "root_dir": "./out",
  "actions": [{
    "name": "character_rig",
    "version": "v1",
    "steps": [
      { "id": "in_qa", "op": "inspect", "model": "character.glb", "compact": true },
      {
        "id": "rigged",
        "op": "rig",
        "model": "character.glb",
        "mode": "auto",
        "skeleton": "humanoid",
        "binding": "geodesic",
        "twist_bones": true,
        "rig_qa": true
      },
      { "id": "out_qa", "op": "inspect", "model": "@rigged", "compact": true }
    ]
  }]
}
```
