# FormFrame Domain Guide: `cinematic` (5 ops)

> **CLI 드릴다운**: `formframe tool domain cinematic --json` | `formframe tool describe --op <op> [--fields a,b.c] [--full] --json` | `formframe tool template beat_sync_cutscene --json`
> **선택적 Craft 카드(Opt-In)**: 영상·트레일러 제작은 [00-cinema-playbook](craft/cinematic/00-cinema-playbook.md)부터 시작하고, 이어서 필요한 카드 1~2개를 연다 — [포스트·금속](craft/cinematic/post-chain-and-hero-metal.md) · [카메라·트레일러 연출](craft/cinematic/camera-and-trailer-direction.md) · [하늘·대기·월드](craft/cinematic/sky-atmosphere-and-world.md) · [모션 QA·버그](craft/cinematic/motion-qa-ai-loop-and-bugs.md) · 색인 [craft/INDEX.md](craft/INDEX.md)

## 소속 명령 (5개)
- **`framing-qa`**: 무렌더 초고속(<5ms) 시네마틱 구도·공간 진단 (`camera`/`camera_keys`/`cuts`, `weapon_tips`, `line_of_action`, `near_clearance`, `framing_margin`, `track_space`) → `out_of_frame_spans`, `mesh_penetration_spans`, `line_of_action_violations`, `suggested_patches` 반환(No Silent Override).
- **`edit`**: 멀티샷 컷신 편집기 — 여러 MP4 클립을 `xfade` 전환 효과(`fadeblack` 등)로 연결 + 다중 `audio_tracks` BGM/SFX 믹싱.
- **`beat-detect`**: 오디오(WAV/MP3/OGG/FLAC/MP4)에서 BPM·박자·강박(Downbeat)·온셋·에너지 피크 자동 검출.
- **`reference`**: 원본 영상의 대표 프레임 추출 및 PTS 기록.
- **`overlay`**: 영상 위 2D 관절 검출 상태 오버레이 시트 PNG.

## 핵심 규칙
1. **렌더 전 `framing-qa` 선행**: 고해상도 영상 렌더 전에 `framing-qa`(또는 `shot`에서 `passes: [], framing_qa: true`)를 돌려 무기 끝 이탈·근평면 관통·180도 시선축 역전을 먼저 수정한다.
2. **시네마틱 카메라 리그(`shot` 연계)**: 원시 좌표 외에도 `shot_size`(`extreme_closeup`..`over_shoulder`), `screen_offset: [x,y]`, `orbit_arc`, `dolly_zoom`, `handheld_drift`를 지원하며 `camera_out`으로 Unity/glTF 트랙을 베이크할 수 있다.
3. **`edit` 전환 길이 제약**: `clips[].transition`은 들어오는 클립에 지정하며 `duration_s`는 인접한 양쪽 클립 길이보다 짧아야 한다. 각 클립은 `video`, 선택적 `trim`·`fade_in_s`·`fade_out_s`·`transition`을 사용한다. `audio_tracks` 생략 시 원본 오디오 유지, `[]` 지정 시 무음 출력.

---

## 레시피 8 — BGM 비트 검출 → Unity 카메라/조명 트랙 사전 계산 (무렌더)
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
> 후속 스텝에서 `@tracks.camera_track`과 `@tracks.light_track`으로 바로 참조 가능하며, `edit` 멀티샷 합성은 `formframe tool template beat_sync_cutscene --json`으로 골격을 바로 받을 수 있다.
