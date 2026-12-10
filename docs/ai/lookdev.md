# lookdev

op·필드: `formframe tool domain lookdev --json`, `formframe tool describe --op shot --fields <a,b> --json`, 프리셋 목록과 내용: `formframe tool preset [<family>] [<name>] --json`. 좌표·색 공간·시간축·렌더 순서·VFX 솔버: [CONTRACT.md](CONTRACT.md). 렌더러 선택: [gpu.md](gpu.md).

| 항목 | 엔진 동작 |
|---|---|
| `look_preset` 병합 | 프리셋의 `defaults`(`shot`이면 `shot_defaults`도)를 요청에 채운다. 요청 값이 없으면 프리셋 값, 둘 다 객체면 키별로 재귀, 그 밖(배열·스칼라·`false`)은 요청 값이 남는다. 효과 블록에 `false`를 주면 그 블록은 꺼진다. `default_lights: false`면 프리셋의 `light_keys`는 채우지 않는다 |
| `lens.motion_blur` (CPU 경로) | 이전 프레임 카메라와 현재 카메라의 재투영 차이로 번진다. 카메라가 움직이지 않으면 번지지 않고, 정사영 카메라는 액터 벡터가 없으면 건너뛴다. `actor_velocity: true`(그때 `actor_scale` 기본 1) 또는 `actor_scale` > 0이면 액터 움직임 벡터를 더한다 |
| `look_preset` `_v2` | `<이름>_v2`는 고친 값, 같은 이름의 옛 프리셋은 값이 그대로다 |
| `shot.auto` | 없거나 `false`면 꺼짐. `true` = `camera`·`stage`·`exposure` 모두, 객체는 구성요소별. 구성요소는 작업이 비워 둔 곳만 채운다: camera = `camera_keys`·`follow_actor`·`follow_bone`·`coverage`·`camera_mode: "first_person"`이 없고 `camera`에 `move`·`handheld_drift` 말고 키가 없을 때, stage = stage가 채우는 필드를 쓰지 않았고 `alpha` 패스가 없을 때, exposure = 작업과 `light_keys` 어디에도 `exposure`가 없을 때. 판정은 `look_preset` 병합 전 요청 기준. 객체로 켰는데 열려 있지 않으면 `adjusted` `auto.<c>`(`<c>_not_open`). 채운 값은 `result.auto` |
