# FormFrame Domain Guide: `rigging` (2 ops)

> **CLI 드릴다운**: `formframe tool domain rigging --json` | `formframe tool describe --op <op> [--fields a,b.c] [--full] --json` | `formframe tool template auto_rig_and_inspect --json`

## 소속 명령
- **`inspect`**: GLB의 노드·본 계층·클립·메시·재질·본 로컬 축 힌트(`twist`/`flexion`, `limb_axes`) 조회.
- **`rig`**: 정적 메시 자동 골격(`auto_skeleton`) + 복셀 측지선(`geodesic`) LBS 스키닝 + `twist_bones` + 선언형 `weight_edit`.

## 가이드
- 본·클립·메시 이름을 모르겠으면 `inspect`(`compact: true`)로 조회하면 된다. 이름이 비었거나 겹치면 `"#인덱스"` 표기를 쓴다. `deep: true`는 전체 정점을 디코드한다.
- `rig`의 `mode`는 `auto` | `bind` | `weight_edit` | `qa_only`.
- `auto`/`bind`는 대칭면·중심축 추출과 선택 `landmarks`로 `humanoid`·`quadruped`·`custom` 골격을 만든다. 본 롤은 `+Y` 트위스트, `+X` 주 굽힘축이고, 결과는 표준 glTF 2.0 LBS(최대 4영향 정규화)다.
- `binding: "geodesic"`(기본)은 내부 복셀 최단 경로를 써서 허벅지 안쪽·겨드랑이처럼 가까운 부위끼리 가중치가 섞이는 것을 줄인다.
- `weight_edit`의 `isolate_branches`·`falloff_curve`(`sharpen`/`smooth`)로 반대 사지 끌림과 웨이트 스파이크를 손본다.

## 예시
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
        "twist_bones": true
      }
    ]
  }]
}
```
