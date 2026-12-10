# cinematic

op·필드: `formframe tool domain cinematic --json`, `formframe tool describe --op <op> --json`. 시간축: [CONTRACT.md](CONTRACT.md).

| 항목 | 엔진 동작 |
|---|---|
| `edit` `clips[].transition` | 들어오는 클립에 단다. `duration_s`는 인접한 두 클립 길이보다 짧아야 한다 |
| `edit` `audio_tracks` | 생략하면 원본 클립 오디오를 쓰고, `[]`이면 무음 |
| `edit` `event_audio` 시각 | 이벤트 시각 = `video_s`, 없으면 `time_s`, 없으면 `frame / fps`. `clips[].events`로 준 이벤트는 그 클립의 `trim` 구간 밖이면 버리고 `adjusted`에 `outside_clip_trim`을 남긴다. 컷 타임라인 시각 = 클립 시작 + (시각 − `trim` 시작). 여기에 `delay_s`를 더해 48 kHz 샘플 단위 `adelay`로 섞는다 |
| `shot` `events_out` | `{fps, start_frame, events:[{frame, time_s, video_s, trigger_id, kind, actor, pos, trigger_pos, distance}]}`. `time_s`는 shot 0프레임 기준 출력 시각, `video_s` = `(frame − start_frame) / fps`(영상 첫 프레임 기준, 그 전이면 음수) |
| `shot` `vfx_effects` | `look_preset` 병합 뒤·장면 로드 전에 펼쳐 `vfx_particles`·`shake`(객체였으면 배열 0번이 된다)·`material_overrides`·`material_keys`에 더하고 `vfx_effects`는 지운다. `vfx_sort`가 없으면 `depth`. 크기 H = `size_m`, 없으면 `at.actor` 레스트 키 × scale y, 없으면 1.7 m. 속도 기본 √(9.81·H), T = √(H/9.81), 지속 기본 12·T. `at.t`는 world 초. 시드 = `seed` + i·0x85EBCA6B. 보고 `result.vfx_effects` `{cols:[path, kind, size_m, size_from, speed_mps, particles, kicks], rows}`(드라이런에도) |
| `sound`·`edit` 계량 | ITU-R BS.1770-4 K 가중: `lufs_i`, `lufs_max_m`, `peak_db`, `rms_db`, `clip_n`, `centroid_hz`. `edit` `audio_meter`도 같은 계량. `edit`는 출력에 오디오가 있으면 `result.audio_sources` `{cols:[from, start_s, dur_s, volume], rows}` |
| `shot` `ui` | [ui.md](ui.md) |
