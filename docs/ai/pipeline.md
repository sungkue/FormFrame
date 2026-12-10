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
| `only_if` | `["@step.result.<path>", 비교, 숫자]` 하나 또는 그 배열. 비교: `<` `<=` `>` `>=` `==` `!=`. 모두 참일 때만 실행, 아니면 `skipped`와 `only_if`(조건별 `ref`, `op`, `value`, `got`, `holds`). 값이 없거나 숫자가 아니면 오류. 참조한 스텝이 건너뛰어졌으면 건너뛴다 |
| action의 `thresholds` | 스텝에 없으면 action 값을 쓰고, 둘 다 객체면 측정값 이름별로 스텝 쪽이 이긴다 |
