# 컷 리듬과 음악: 동작 정점 컷, 박 동기, 전환 길이
> 액션 컷 편집의 컷 위치·겹침·전환·음악 정렬 | op: `beat-detect`, `framing-qa`, `shot`, `edit` | 선행 무렌더 게이트: `beat-detect`(박 격자) + `framing-qa` `cuts`(`line_of_action_violations` = `[]`) | 경계: `docs/ai/cinematic.md` 레시피 8(비트→카메라 트랙)과 `edit` 기본 사용법은 가리키기만 한다.

계측: H = `inspect` 높이(키트 1.70 m), 30 fps. 손 속도 = `sample` 프레임 간 거리 × fps, P = 최고속 원본 프레임(동작의 성질), h = 타격 원본 프레임, 정적 구간 = 손 속도 ≤ 0.2 × 최고속. c = 나가는 클립의 마지막 원본 프레임(편집자가 고름), k = 들어오는 클립의 첫 원본 프레임 = round(`trim` 시작·fps + 0.5), 겹침 n = c − k + 1(두 각도로 반복되는 원본 프레임 [k, c]). 컷 2개·전환 없음이면 출력 타격 프레임 = h + n, t_hit = (h + n)/fps. b = 음악 자체 `beat-detect`의 `beats_s[k]`(다운비트는 `downbeats_s[k]`). 음악 오프셋 o = t_hit − b: o ≥ 0이면 `audio_tracks[].start_s` = o, o < 0이면 `audio_tracks[].trim` 시작 = −o. 박 길이 = 60/BPM s(키트 120 BPM = 15 f).

## 1단 — 의도 스위치 (3D Creative Coordinates)
| 좌표 | 바뀌는 수치와 이유 |
|---|---|
| `[매체·연출 톤]` 호흡 매치컷(축 A) | c ∈ [P − 2, P], n = 1(같은 포즈를 다른 각도로 한 번 더 보여 눈이 동작을 이어 받는다), 타격 = 다운비트. 키트 P 16, c 16: 타격 F19 = 다운비트 2.0 s(`trim` 1.3667). |
| `[매체·연출 톤]` 비트 하드컷(축 B) | n = 0, 타격 = 아무 박. 들어오는 첫 프레임을 h로 해도 된다(키트 k = h: 섬광 F18 1장 = 박). |
| `[카메라 거리·스케일]` 같은 카메라(거리비 1) | n = 0. n 1은 같은 그림이 1 f 반복돼 멈칫한다(컷 프레임 차 0.0, 앞 프레임 3.19). |
| `[카메라 거리·스케일]` 각도·거리 점프 | n = 1 허용. 그림이 바뀌어 반복 포즈가 이음매가 된다(거리비 5.2: 컷 프레임 차 20.0). |
| `[질량·에너지 등급]` 중량 / 경량 타격 | 중량: 다운비트(4/4에서 박 4개 간격). 경량: 아무 박, 타격 뒤 0.5박(키트 8 f)에서 잘라도 타격은 온셋 위에 남는다. 유지 길이의 지각 기준은 미측정. |
| `[런타임 환경 체크]` | Free Core(승격점 0). `edit`·`beat-detect`는 PATH의 ffmpeg·ffprobe를 부른다(`src/edit.rs:5`, `:192`, `src/audio.rs:257`). |

## 2단 — 강약 배분표 (Precision Focus 20% vs Economy & Cheat 80%)
| 구분 | 지점 | 기준과 수단 |
|---|---|---|
| 20% | 타격과 박 | 출력 타격 프레임이 편집본 `beat-detect` `beats_frames`에 있다(±0 f). 온셋 피크가 3개 미만이면 `beats_frames`가 비므로(`src/audio.rs:150`) `onsets_frames`로 본다. 다운비트는 편집본에서 불안정하므로 원본 음악 `downbeats_s` + o로 확인. 수단: 계측 줄의 o. |
| 20% | 타격 프레임은 한 번만 | h ∉ [k, c](겹침으로 반복되는 원본 프레임에 타격이 없다). 어기면 섬광이 두 각도로 두 번 나온다. |
| 20% | 겹침 n | 축 A n = 1. n ≥ 2는 칼이 되돌아가 다시 휘두르는 반복 타격으로 읽혀 강조 의도일 때만 쓴다. |
| 20% | 트림 경계 | 첫 프레임 k: 시작 max(0, (k − 0.5)/fps), 마지막 프레임 m: 끝 (m + 0.5)/fps. |
| 80% | 정적 구간 | 박과 무관하게 자르고 줄인다. 편집본 타격이 박 위면 이 구간은 수정 0회, 재시도 턴을 쓰지 않는다. |
| 80% | 음량·페이드 | `volume` 1, `fade_in_s`·`fade_out_s`만. 재시도 턴을 쓰지 않는다. |

## 3단 — 자유도 분리 바닥선 (Locked vs Free DoF & Solver Reality)
| 대상 | Locked | Free | 근거 |
|---|---|---|---|
| 출력 타격 시각 | 박 위 | 없음 | `edit` 결과에 타격 시각이 없다. 식으로 계산하고 편집본에서 확인한다. |
| 컷 위치 | c, n, h ∉ [k, c] | 정적 구간의 컷 | 정적 구간 컷은 타격 전 사건을 옮기지 않는다. |
| 음악 위치 | 박 격자 | o | `start_s` ≥ 0(스키마). 음수 o는 `trim`으로. |
| 전환 | 액션 위 0 | 정적 구간을 생략하는 자리의 `fade` | 아래 솔버. 연속 시간 안의 `fade`는 생략 신호와 맞지 않는다. |

- ② 이탈 임계와 동반 증거: n ≥ 2(반복 타격)면 타격 원본 프레임에 1 f `impact_frames` 섬광을 반드시 넣어 어느 휘두름이 맞았는지 보인다(키트 섬광 프레임 평균 휘도 75 → 22). h가 [k, c] 안이면 섬광이 F18(망원 56)·F19(광각 22) 두 장으로 갈라진다.
- `edit` 솔버: 클립마다 `trim` → `fps` 재표본. 전환이 있으면 `xfade` offset = 누적 길이 − d이고 누적 길이에 (클립 − d)를 더해(`src/edit.rs:118-139`) 전환 뒤 모든 사건이 d만큼 당겨진다. 첫 클립 전환, d ≤ 0, d ≥ 인접 클립 길이는 오류(`:101-103`). `audio_tracks`가 있으면 클립 오디오를 버리고(`:74-77`) 트랙을 `trim` 구간에서 잘라 `start_s`만큼 지연한다(`:143-170`).
- `beat-detect` 솔버: 22050 Hz, hop 256 = 0.35 f(`src/audio.rs:8-11`). 박 위치는 0초가 아니라 온셋 위상에서 시작하므로(`:175-190`) 음악의 첫 박 b는 반드시 그 음악의 `beats_s`에서 읽는다. 다운비트 = 강세 합이 가장 큰 박 묶음(`:197-208`).
- 사각지대: `edit`에는 QA가 없다. `beat-detect`는 소리만 본다 → 타격 확인은 섬광 프레임을 편집본 휘도에서 찾는다. `framing-qa` `cuts`는 원본 프레임 기준 시선축만 보고 n·타이밍은 보지 않는다.

## 4단 — 유파 대립 축 & 연동 보상 공식 (Rival Axes & Coupled Formulas)
[축 A: 고전 시네마 표준 (망원 압축·180° 상상선·호흡 매치컷)] vs [축 B: 역동적 액션 카메라맨 (광각 근접 왜곡·의도적 프레임 돌파·비트 하드컷)]

| 결정 | 축 A | 축 B |
|---|---|---|
| 겹침 | n = 1 | n = 0, 강조 시 2~3 |
| 타격 위치 | 다운비트 | 아무 박 |
| 전환 | 정적 구간을 생략하는 자리에 `fade` 0.2 s | 하드컷만 |
| 타격 뒤 | 다음 동작까지 정적 구간을 생략해 박 위에 둔다 | 0.5박 뒤 컷 |

- [축 A] If 액션 위에 `fade` d 0.2 s → 전환 뒤 사건이 6 f 당겨져 타격 F19 → F13으로 박(4/19/34)에서 벗어나고, 전환 창(손 6.1 * H /s)에 칼이 2개 겹치며 섬광이 반투명해진다(휘도 53, 하드컷 22) → Must 전환을 손 속도 ≤ 0.2 × 최고속 구간으로 옮김 + 전환 뒤 타격 시각을 누적 길이 − d로 다시 계산해 o를 맞춤(3클립 키트: 타격 F19·F49 = 박).
- [축 A] If c = h(n 1이라 h ∈ [k, c]) → 섬광이 F18·F19 양쪽에 나와 타격이 두 번 친다 → Must c ≤ h − 1 + n 1 유지(c = h − 4, h − 2 모두 타격 F19, 섬광 1장).
- [축 A] If n 1 → 3 → 칼 반복과 타격 +2 f(F19 → F21)로 박 이탈 → Must 정점에서 n ≤ 1, n을 남기면 o += (n − 1)/fps(n 0~3, `start_s` 0.1/0.1333/0.1667/0.2 s: 타격 = 박 F18/19/20/21).
- [축 B] If n 0 하드컷 → 컷을 잇는 반복 포즈가 없어 동작 연속성이 끊긴다 → Must 정면선 같은 쪽(`line_of_action_violations` = `[]`) + 1 f 섬광으로 타격 시점을 표시(키트 c 16: 섬광 F18 1장; k = h: 섬광 F18 1장).
- [축 B] If 타격 뒤 정적 구간을 0.5박(8 f)으로 자름 → 편집본 0.88 s에 온셋 피크가 2개뿐이라 `beats_frames`가 빈다 → Must `onsets_frames`로 타격 확인(키트 `[3,18]`, 타격 F18) + 원본 음악 박 + o로 다음 컷을 박에 둔다.

| 상황 | 규칙 | 키 | 키트 실측 |
|---|---|---|---|
| 전환 ≥ 짧은 쪽 클립 | 오류. d < min(인접 클립) | `clips[].transition.duration_s` | 0.6 s 대 0.55 s: "transition duration must be shorter than both adjacent clips" |
| `dissolve` | 무작위 픽셀 디더가 생긴다. `fade` 사용 | `transition.type` | 위 25% 행 평균 \|라플라시안\| F12/F14: `dissolve` 5.76/4.31, `fade` 0.69/0.29 |
| `trim` 반올림 | 소수 4자리(17/30 → 0.5667)는 그 프레임을 포함해 n이 1 는다. 반프레임 경계로 | `clips[].trim` | 하드컷 시트에서 A가 F17까지 포함 |
| 클립 오디오와 BGM | 효과음도 `audio_tracks`에 따로 | `audio_tracks` | 있으면 클립 오디오 제외 |
| 짧은 편집본 | 온셋 피크 < 3이면 `onsets_frames` | `beat-detect` | 1.27 s: `beats_frames` `[]`, `onsets_frames` `[13,28]` |

## 5단 — 감독 피드백 → 센서 처방 → 진단 시트 (Critique → Sensor Fix → Sheet)
1패스

| 불만 | 센서(호출·필드·임계) | 처방 |
|---|---|---|
| "타격이 박에 안 붙어" | 편집본 `beat-detect` `beats_frames`(비면 `onsets_frames`)에 타격 프레임 없음 | o 다시 계산 |
| "타격이 두 번 쳐" | 편집본 휘도에서 섬광이 연속 2 f, 또는 무렌더로 h ∈ [k, c] | c ≤ h − 1, 또는 n 0에 k = h |
| "컷에서 칼이 되감겨" | n = c − k + 1 ≥ 2, 즉 들어오는 `trim` 시작 < (c − 1)/fps(n 1: 0.5167 ≥ 0.5, n 2: 0.4833 < 0.5) | n ≤ 1, 강조면 섬광 + o 보정 |
| "같은 각도 컷이 멈칫" | 편집본 회색 320×180 평균 \|F(t) − F(t−1)\|가 컷 프레임에서 바로 앞 프레임 값보다 작음(엔진 밖 ffmpeg; 키트 0.0 대 3.19) | n 0 |
| "전환에서 칼이 두 개" | 전환 창 원본 프레임의 `sample` 손 속도 > 0.2 × 최고속 | 하드컷, 또는 정적 구간으로 |
| "전환이 지글거려" | `transition.type` = `dissolve` | `fade` |

대표 체인(축 A, n 1, 다운비트): 박 격자 → 컷 쌍 시선축 → 두 각도 렌더 → 편집 → 편집본 박 확인. `framing-qa`는 광각 컷의 발 크롭 때문에 warn이 의도이고 판정 필드는 `line_of_action_violations` = `[]`이다.
```json
{"op":"beat-detect","audio":"music.wav","fps":30}
```
```json expect=warn
{"op":"framing-qa","model":"hero_sword.glb","clip":"Slash","width":1280,"height":720,"cuts":[{"camera":{"pos":[2.134,1.1,5.862],"target":[0,1.0,0],"fov_deg":20},"start_frame":0,"end_frame":16},{"camera":{"pos":[0.207,0.6,1.174],"target":[0,1.2,0],"fov_deg":80},"start_frame":17,"end_frame":42}]}
```
```json
{"op":"shot","model":"hero_sword.glb","clip":"Slash","fps":30,"width":1280,"height":720,"renderer":"gpu","floor":true,"look_preset":"cinematic_agx","impact_frames":[{"kind":"impact_flash","mode":"flash","t0":0.6,"duration_frames":1,"strength":1}],"camera":{"pos":[2.134,1.1,5.862],"target":[0,1.0,0],"fov_deg":20},"output":"cra_a.mp4"}
```
```json patch=shot
{"camera":{"pos":[0.207,0.6,1.174],"target":[0,1.2,0],"fov_deg":80},"output":"cra_b.mp4"}
```
```json
{"op":"edit","output":"cra_cut1.mp4","fps":30,"clips":[{"video":"cra_a.mp4","trim":[0,0.55]},{"video":"cra_b.mp4","trim":[0.5167,1.4333]}],"audio_tracks":[{"audio":"music.wav","trim":[1.3667,8.0]}]}
```
```json patch=beat-detect
{"audio":"cra_cut1.mp4"}
```
축 B(n 0, 들어오는 첫 프레임 = h, 아무 박):
```json patch=edit
{"output":"cra_cut0.mp4","clips":[{"video":"cra_a.mp4","trim":[0,0.5833]},{"video":"cra_b.mp4","trim":[0.5833,1.4333]}],"audio_tracks":[{"audio":"music.wav","start_s":0.1}]}
```
정적 구간 변형. 축 A는 회수 끝(B F40까지)과 다음 휘두름의 예비 시작(A F5부터)을 잘라 생략하고 그 자리에만 `fade`(다음 타격 = 42 − 6 + (18 − 5) = F49 = 박), 축 B는 타격 뒤 0.5박에서 자른다:
```json patch=edit
{"output":"cra_staticA.mp4","clips":[{"video":"cra_a.mp4","trim":[0,0.55]},{"video":"cra_b.mp4","trim":[0.5167,1.35]},{"video":"cra_a.mp4","trim":[0.15,1.4333],"transition":{"type":"fade","duration_s":0.2}}]}
```
```json patch=edit
{"output":"cra_staticB.mp4","clips":[{"video":"cra_a.mp4","trim":[0,0.55]},{"video":"cra_b.mp4","trim":[0.55,0.8833]}],"audio_tracks":[{"audio":"music.wav","start_s":0.1}]}
```
전환 길이 위반:
```json expect-error
{"op":"edit","output":"cra_bad.mp4","fps":30,"clips":[{"video":"cra_a.mp4","trim":[0,0.55]},{"video":"cra_b.mp4","trim":[0.45,1.4333],"transition":{"type":"fade","duration_s":0.6}}]}
```

2패스: 박 확인을 통과한 편집본에서 컷 앞뒤만 한 번 본다(엔진 밖 ffmpeg).
```text
ffmpeg -i cra_cut1.mp4 -vf "select=between(n\,15\,19),tile=5x1" -frames:v 1 cra_cut1_sheet.png
```
판독: 3번째 장(출력 F17, 광각 원본 F16)이 2번째 장(F16, 망원 원본 F16)과 같은 포즈의 다른 각도인가(n 1). 칼이 2번째 장보다 뒤에 있으면 n이 계획보다 크다(`trim` 반올림). 5번째 장(F19)만 섬광이면 타격이 박 위다. 섬광이 두 장이면 h가 겹침 [k, c] 안이고, 다른 한 장이면 o가 아니라 c나 n이 틀렸다.

> 검증: 2026-12-09, `beat-detect`·`framing-qa`·`shot`(GPU)·`edit` 실행. `music.wav` `bpm` 119.999, `confidence` 0.927, 다운비트 0/60/120/180 f. 컷 쌍 위반 `[]`. 편집본 타격(섬광) = 박: n 1 F19(`beats_frames` `[4,19,34]`), n 0·k = h F18(`[3,18,33]`). 정적 생략 `fade` 3클립 섬광 F19·F49, `beats_frames` `[4,19,34,49,64]`. 0.5박 컷 F18 = 온셋. c = h 섬광 2장. 같은 카메라 n 1 컷 프레임 차 0.0. 전환 0.6 s 오류.
