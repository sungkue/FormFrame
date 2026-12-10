# FormFrame Domain Guide: `cinematic` (5 ops)

> 컷신·트레일러를 만들 때 참고하는 가이드. 세부는 `formframe tool domain cinematic --json`, `formframe tool describe --op <op> --json`, 골격은 `formframe tool template beat_sync_cutscene --json`.
> 요령 카드(필요할 때만): [00-cinema-playbook](craft/cinematic/00-cinema-playbook.md) · [포스트·금속](craft/cinematic/post-chain-and-hero-metal.md) · [카메라·트레일러 연출](craft/cinematic/camera-and-trailer-direction.md) · [하늘·대기·월드](craft/cinematic/sky-atmosphere-and-world.md) · [모션 QA·버그](craft/cinematic/motion-qa-ai-loop-and-bugs.md) · 색인 [craft/INDEX.md](craft/INDEX.md)

## 소속 명령
- **`edit`**: 여러 MP4 클립을 `xfade` 전환(`fadeblack` 등)으로 잇고 `audio_tracks`로 BGM/SFX를 섞는다.
- **`beat-detect`**: 오디오(WAV/MP3/OGG/FLAC/MP4)에서 BPM·박자·강박·온셋·에너지 피크를 뽑는다.
- **`reference`**: 원본 영상의 대표 프레임과 PTS를 뽑는다.
- **`overlay`**: 영상 위에 2D 관절 검출 상태를 겹친 시트 PNG.
- **`framing-qa`**: 무렌더 구도 진단 op(`camera_keys`, `cuts` 등 입력).

## 핵심 원칙
- 카메라는 원시 좌표 외에도 `shot_size`(`extreme_closeup`..`over_shoulder`), `screen_offset: [x,y]`, `orbit_arc`, `dolly_zoom`, `handheld_drift`로 짜면 빠르다. `camera_out`으로 Unity/glTF 트랙을 내보낼 수 있다.
- 컷 박자는 `beat-detect` 결과(`downbeats_s`, 에너지 피크)에 얹으면 자연스럽다. 샷은 따로 렌더하고 `edit`로 잇는 순서가 보통이다.
- 트리거 효과음은 `event_audio`로 이벤트 시각에 맞춰 자동으로 얹을 수 있어 손으로 타임라인을 맞출 필요가 줄어든다.

## `edit` 엔진 제약
- `clips[].transition`은 들어오는 클립에 지정하고, `duration_s`는 인접한 두 클립 길이보다 짧아야 한다.
- 클립 키: `video`, 선택 `trim`·`fade_in_s`·`fade_out_s`·`events`·`transition`.
- `audio_tracks`를 생략하면 원본 오디오가 유지되고, `[]`이면 무음이다.
- `event_audio`: `shot`의 `events_out` JSON 파일(또는 인라인 이벤트 배열, 클립별 `clips[].events` 경로 — 컷 타임라인 시작 시각과 `trim`은 자동 보정)과 사운드 맵을 받아, 밀리초 타임스탬프에 맞춰 FFmpeg `adelay` + `amix`로 섞는다(결과 `event_sfx`).
  `{"events": "events.json", "only_kind": "enter"|"exit"|"all", "sounds": {"<trigger_id>": {"audio": "hit.wav", "volume": 1.0, "delay_s": 0.0} | "hit.wav"}}`

## 예시: BGM 비트 → Unity 카메라/조명 트랙 (무렌더)
```json
{
  "op": "batch",
  "root_dir": "./out",
  "actions": [{
    "name": "pv_sync",
    "version": "v1",
    "steps": [
      { "id": "beats", "op": "beat-detect", "audio": "bgm.mp3", "fps": 30 },
      {
        "id": "tracks",
        "op": "shot",
        "model": "hero.glb",
        "clip": "Slash",
        "fps": 30,
        "passes": [],
        "track_space": "unity",
        "camera_out": "cam_unity.json",
        "light_track_out": "light_unity.json",
        "camera_keys": [
          { "frame": 0, "pos": [2.2, 1.4, 3.0], "target": [0, 1.0, 0], "fov_deg": 38 },
          { "frame": 29, "pos": [1.0, 1.2, 2.0], "target": [0, 1.0, 0], "fov_deg": 30 }
        ],
        "light_keys": [
          { "frame": 0, "key_color": [0.9, 0.92, 1.0], "key_intensity": 0.9, "exposure": 0.95 },
          { "frame": 12, "key_color": [1.6, 0.85, 0.55], "key_intensity": 2.2, "exposure": 1.35 }
        ]
      }
    ]
  }]
}
```
후속 스텝에서 `@tracks.camera_track`, `@tracks.light_track`으로 참조할 수 있다.

## 관련
- 모션 쪽 `shot` 옵션(`beats[].clip_t0`, `bounds_clamp` 등)은 [motion.md](motion.md).
