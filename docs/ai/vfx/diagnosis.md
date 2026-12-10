# VFX 계측 사실

솔버 동작(중력, 바닥, `sub_emitters`, 색·알파 감쇠, 트레일 샘플링): [CONTRACT.md](../CONTRACT.md) 8절, 시간축: 3절.

| 계측 | 엔진 동작 |
|---|---|
| `visual_readability` VFX 차폐 (CPU) | 주인공 마스크 픽셀마다 VFX 덮임을 0..255로 누적한다: `add`는 휘도 × 알파, 그 밖은 `1 − 남는 배경 비율`. 덮임 ≥ 6인 주인공 픽셀을 차폐로 센다 |
| `visual_readability` VFX 차폐 (GPU) | GPU 판독은 덮임을 1비트(`rt3.a·255 ≥ 5.67`)로 읽어 8(또는 0)을 쓴다. 8 ≥ 6이라 덮인 픽셀은 차폐로 센다 |
| `impact_flash` 프레임 | flash가 아닌 프레임이 하나라도 있으면 요약 평균에서 빠진다 |
| 트리거 평가 구간 | 프레임 `0..=end_frame`에서 평가한다(부분 렌더도 전체 렌더와 같은 이벤트). `on_hitstop` 진입 프레임 = `round(t·fps) + offset_frames`(0 미만이면 0), `end_frame` 이하일 때 발화한다. `bone_speed_above`는 프레임 1부터 앞 프레임과의 차로 속도를 잰다 |
| 발화 기록 | `result.vfx_triggers[].fired_frames`: 트리거가 발화한 출력 프레임 |
| `result.time_warp.integrated_duration_s` | 마지막 출력 프레임의 actor 시각 `Clock::at(end_frame / fps)`(램프 적용, 히트스톱 동안 멈춘 시간 제외) |
