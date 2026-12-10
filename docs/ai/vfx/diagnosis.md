# VFX 계측 사실

솔버 동작(중력, 바닥, `sub_emitters`, 색·알파 감쇠, 트레일 샘플링): [CONTRACT.md](../CONTRACT.md) 8절, 시간축: 3절.

| 계측 | 엔진 동작 |
|---|---|
| `visual_readability` VFX 차폐 (CPU) | 주인공 마스크 픽셀마다 VFX 덮임을 0..255로 누적한다: `add`는 휘도 × 알파, 그 밖은 `1 − 남는 배경 비율`. 덮임 ≥ 64인 주인공 픽셀을 차폐로 센다 |
| `visual_readability` VFX 차폐 (GPU) | GPU 판독은 덮임을 1비트로 읽어 값 8(또는 0)을 쓴다. 판정 기준이 ≥ 64라 GPU 렌더의 VFX 차폐는 항상 0이다 |
| `impact_flash` 프레임 | flash가 아닌 프레임이 하나라도 있으면 요약 평균에서 빠진다 |
| 트리거 평가 구간 | `[start_frame, end_frame]` 안에서만 평가한다. `on_hitstop`은 진입 프레임 `round(t·fps) + offset_frames`가 구간 안일 때만 발화한다. `bone_speed_above`는 구간의 두 번째 프레임부터 속도를 재므로 단일 `frame` 스틸에서는 발화하지 않는다 |
| 발화 기록 | `result.vfx_triggers[].fired_frames`: 트리거가 발화한 출력 프레임 |
| `result.time_warp.integrated_duration_s` | 마지막 출력 프레임의 actor 시각 `Clock::at(end_frame / fps)`(램프 적용, 히트스톱 동안 멈춘 시간 제외) |
