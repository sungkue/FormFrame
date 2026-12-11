# pipeline

op·필드: `formframe tool domain pipeline --json`, `formframe tool describe --op <op> --json`. 응답·종료 코드·출력 보호: [CONTRACT.md](CONTRACT.md).

## `batch` 참조

| 문자열 | 값 |
|---|---|
| `"@id"` | 스텝 `id`의 `product`(주 산출물 경로) |
| `"@id.a.b"` | 스텝 기록의 경로 `a.b`. 기록 키: `product`, `cameras`, `camera_track`, `light_track`, `result` (예: `@bake.result.source_frames`) |
| `"@rest"` | 치환하지 않는다(바인드 포즈 이름) |

값이 없는 참조는 실행 시 `step reference <s> has no value` 오류, `--dry-run`에서는 그대로 둔다. 객체·배열 안의 모든 문자열을 치환한다.

## 출력과 캐시

| 항목 | 엔진 동작 |
|---|---|
| 출력 폴더 | `<root_dir>/<action name>/<version>` |
| 같은 action·version 두 번 | 한 요청 안에서는 오류 |
| 기존 version 재실행 | 입력이 같고 파일이 그대로면 스텝 `"cached"`. 입력이 바뀌면 `input changed; select a new version` 오류. 기록에 없는 파일이 있으면 `unowned or incomplete output exists; select a new version` 오류 |
| `only_if_pass: "@step"` | 그 스텝 결과의 판정: `status`가 대소문자 무시 `pass`/`ok`이면 통과, `warn`/`warning`/`fail`/`error`면 불통과, `status`가 그 밖이거나 없으면 `passed` true/false. 통과면 실행, 불통과면 `{"status":"skipped","reason":"only_if_pass: <ref> status was <s>"}`. 판정이 없으면 실행하고 `adjusted`에 `steps.<i>.only_if_pass`(`why`: `dependency_has_no_verdict`)를 남긴다. 참조한 스텝이 건너뛰어졌으면 건너뛴다 |
| `only_if` | `["@id.<경로>", 비교, 숫자]` 하나 또는 그 배열(배열은 AND). 경로는 위 `"@id.a.b"`와 같은 스텝 기록 경로(예: `@qa.result.score_measured_100`). 비교: `<` `<=` `>` `>=` `==` `!=`. 모두 참일 때만 실행, 아니면 `skipped`와 `only_if`(조건별 `ref`, `op`, `value`, `got`, `holds`). 값이 없거나 숫자가 아니면 오류. 참조한 스텝이 건너뛰어졌으면 건너뛴다 |
| `--dry-run` | `only_if_pass`·`only_if`를 평가하지 않는다. 입력이 모두 있는 스텝은 그 op의 `--dry-run`(shot은 배치가 넣는 `frames_report`로 동작 시뮬레이션까지)과 실행 전 출력 폴더 검사를 그대로 하고 `cost`, `marks`, `adjusted`를 스텝 행에 싣는다. 앞 스텝 산출물을 기다리는 스텝은 확인하지 못한 입력을 `needs`에, 하지 못한 검사를 `unchecked`(`op_dry_run`, `receipt_inputs`)에 적는다. 스텝 오류는 모두 모아 `error`에 한 줄에 하나씩 `<name>/<version>/<id>: <그 스텝의 오류>`로 내고, `result`에는 모든 스텝 행(실패한 스텝은 `status: "error"`와 `error`)이 함께 온다 |
| action의 `thresholds` | 스텝에 없으면 action 값을 쓰고, 둘 다 객체면 측정값 이름별로 스텝 쪽이 이긴다 |

## `score` 판정

| 항목 | 엔진 동작 |
|---|---|
| 임계표 | 내장 표 `profiles/thresholds.json`, 측정값마다 `warn`, 선택 `fail`(없으면 warn까지만), `direction`(`max` 기본 / `min`). 요청 `thresholds`(파일 경로 또는 객체)는 키마다 내장 표의 그 측정값 항목을 통째로 바꾸고, 값이 `null`이면 그 측정값은 `unrated`. `fall`, `popping`, `floating`, `com_drift`, `mesh_penetration_cm`은 내장 항목이 없다: 요청이 이름을 대지 않으면 `unrated`, gate 모드에서는 warn 0(`fall`과 `mesh_penetration_cm`은 fail 0). 동역학 패치는 요청이 이름을 댄 측정값이나 탐지 한계에만 나온다 |
| 측정값 상태 | `pass`·`warn`·`fail`, `unmeasured`(값 없음), `unrated`(임계 없음), `not_applicable`(면제·해당 없음). `pass`·`warn`·`fail`만 `result.status`(가장 나쁜 값)에 들어간다. 나머지 셋은 판정을 낮추지 않고 `result.unmeasured`·`result.unrated`·`result.not_applicable` 배열에 이름이 나열된다(비면 키 없음) |
| 종료 코드 | `status`가 `fail`이어도 0 |
