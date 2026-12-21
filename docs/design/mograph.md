# 모션그래픽(`ui.layers`) 설계

상태: 초안(2026-12-12). 코드 없음. 필드 이름은 스키마를 확정할 때 기존 `shot` 필드에 맞춰 다시 본다.

## 0. 목적과 범위

대사(TTS)를 이해시키는 설명 영상의 2D 모션그래픽을 `shot` 한 요청으로 만든다. 목표는 두 가지다.

1. 대행사 수준 설명 영상에 쓰이는 2D 연출: 이징·스프링, 스태거, 선 그리기, 마스크 리빌, 도형·경로, 글자 애니메이터, 매트, 도식
2. LLM이 렌더 이미지를 보지 않고도 한두 번 만에 고칠 곳을 정확히 아는 측정 데이터

범위 밖은 다음과 같다.
- Lottie 불러오기
- 범용 표현식 언어
- 3D 텍스트 압출
- 구식 연출(베벨·크롬 글자, 별·페이지 넘김 전환, 과한 플레어)

## 1. 설계 원칙

| 원칙 | 이 기능에서 |
|---|---|
| 툴은 판단하지 않는다 | 점수와 통과 판정이 없다. 패치와 `pass` 열은 요청이 목표나 기준을 줄 때만 낸다(5.9) |
| 사실을 정확하고 다양하게 | 시각 동기, 배치, 움직임, 읽기, 스타일 관점의 측정 표. 가중합 같은 합성 지표는 금지 |
| 측정 정의는 열 이름에 드러낸다 | 기준 상수가 필요한 측정은 열 이름에 그 기준을 쓴다(`t99`). 같은 성질에는 기존 상수를 쓴다(투명도 0.99 = 기존 `ui` 측정 기준) |
| 양은 적당히 | 기본 응답은 요청에 쓴 레이어 행만. 세부 표는 같은 요청의 `ui.report`로 골라 받는다 |
| 왕복 최소 | `ui.report`가 있는 드라이런은 렌더 없이 평가해 표를 낸다(5.1) |
| 경로는 요청에 있는 것만 | 행 id와 패치 경로는 요청 경로다. 펼친 내부 요소는 패치 대상이 아니다 |
| 에러에는 사용법 키워드만 | 필드 경로, 키 이름, `tool describe --op shot --fields ui.layers.<키>` |
| 다르게 실행한 것은 `adjusted` | `{field, got, used, why}` 한 행씩, (field, why)당 한 번 |

## 2. 이미 있는 것과 새로 만들 것

### 2.1 재사용

| 자산 | 위치 | 쓰임 |
|---|---|---|
| OS 글자 경로(GDI·CoreText), `char`별 잉크 상자 | `src/text.rs` `text_run` | 글 레이어 배치. 단위 상자 계산의 바탕 |
| 줄바꿈, 맞춤 축소, 카드 레이아웃, 클러스터 규칙 | `src/ui/layout.rs`, `src/ui/mod.rs` | 글 레이어 그대로 |
| `result.ui` 표와 `nested`(경로 접두사) 규칙 | `src/ui/mod.rs` `report` | 레이어 행을 같은 표에 더한다 |
| 키 배열 규칙(시각 증가, 생략 필드 유지, `curve`는 그 키 다음 구간) | `src/keys.rs` `Track` | 모든 레이어 속성 키 |
| 이징: linear, hold, ease_in/out/in_out, 베지어, 오버슈트 허용 `ease_open` | `src/timeline.rs` | 이징 확장의 바탕 |
| 이름 시각(`x-time`), 요청 `marks`(이름 → 값 객체) | `src/bind.rs` | TTS 단어 시각, 레이어 시각 참조 |
| 드라이런 평가(`frames_report`가 있으면 `preview.ui`) | `src/shot.rs` | `ui.report` 드라이런의 진입 방식 |
| 대본 `say` → 자막 시각 | `ui.subtitles.from: "script"` | 대사 줄 시각 |
| ffmpeg 오디오 디코딩 | `src/audio.rs` | TTS 쉼 측정의 입력(측정 자체는 새로 만든다) |
| 다중 샷 이어 붙이기, 효과음 | `edit`, `sound` | 그대로 |

### 2.2 새로 만들 것
- 속성 평가기와 이징 확장(스프링, 범위 속성 클램프)
- 벡터 래스터라이저
- 매트·블렌드 합성, 병렬 합성
- **글자 단위 비트맵 노출**: 지금 `TextRun`은 커버리지 하나로 합쳐져 있다. 글자별 비트맵은 비공개 `lay` 안에만 있다. 클러스터 단위 비트맵(글리프 아틀라스)을 꺼내는 경로를 만들고, ui 메모리 예산(8 B/px)을 다시 센다.
- 쉼 구간 측정(오디오 에너지)
- 의미 원시 요소
- 측정 보고
- `ui`만 있는 shot의 빠른 경로: 지금은 3D 렌더 경로를 매 프레임 지난다. 1단계에서 재고 필요하면 건너뛴다.

## 3. 입력 모델

### 3.1 위치: `shot.ui.layers`

새 op 없이 `shot.ui`에 `layers` 배열을 더한다. 이유는 두 가지다.
- 글·자막·카드와 같은 시간축, 단위(H = 출력 높이 비율), 안전 영역, `result.ui` 표를 쓴다.
- `batch`, `edit`, 데몬, 캐시가 그대로 붙는다.

그리는 자리는 기존 ui와 같다. 후처리와 chapters가 끝난 8비트 프레임 위이고, 순서는 `layers` → `texts` → `subtitles` → `cards`다. 3D 아래에 2D를 까는 합성(`z: back`)은 합성 지점, 후처리 범위, 하늘 처리 정의가 필요해 이 설계에서 뺀다(9절).

### 3.2 레이어는 판별 유니언

레이어 하나는 종류 키를 정확히 하나만 갖는다. 카드 노드 규칙과 같다. 어기면 다음 오류를 낸다.
```
ui.layers.<i>: a layer takes exactly one of text, shape, path, group, use, svg, gate, truth_table, timing, flow, chart; got ..
```

| 종류 | 내용 |
|---|---|
| `text` | 기존 글 필드 전부 + 글자 애니메이터(3.6) |
| `shape` | `rect{w,h,radius}`, `ellipse{w,h}`, `polygon{n,r}`, `star{n,r,inner}`, `line{from,to}` |
| `path` | SVG `d` 부분집합(M L H V C S Q T A Z), 채움 규칙 `nonzero`/`evenodd` |
| `group` | 자식 `layers`. 변형·투명도·매트가 자식에 곱해진다 |
| `use` | `ui.defs` 컴포넌트와 매개변수(3.10) |
| `svg` | 파일. 경로·도형·그라디언트·변형만 읽는다 |
| `gate`, `truth_table`, `timing`, `flow`, `chart` | 의미 원시 요소(3.11) |

공통 필드: `name`(선택, `[A-Za-z0-9_-]`, 시각·앵커 참조용), `t0`, `t1`, 변형(3.4), `opacity`, `matte`, `mask`, `blend`, `motion_blur`.

### 3.3 속성은 값 하나 또는 키 배열

```json
"scale": 1
"scale": {"keys": [{"t": "edge", "v": 0, "curve": "back_out"}, {"t": "edge+0.25s", "v": 1}]}
```

**키 규칙**
- 키 규칙은 `src/keys.rs`를 그대로 따른다. 필드 이름도 같은 `curve`다.
- `curve`는 **그 키부터 다음 키까지** 구간에 적용된다. 위 예에서 0 → 1 구간이 `back_out`이다.
- `t`는 `x-time`이다. 숫자 초, `<mark>[#n][+-<n>s|f]`, `layer:<name>`, `layer:<name>:end`를 받는다.

**곡선**
- ui 속성 키는 `ease_open`을 쓴다. 그래서 오버슈트를 허용한다.
- 범위가 정해진 속성(`opacity`, `trim`, 색 채널)은 평가 때 범위로 자른다. 잘린 사실은 `motion.tracks`의 `clamped_s`(잘린 시간 합) 열에 낸다. 요청과 다르게 실행한 것이 아니므로 `adjusted`에 넣지 않는다.
- 곡선 이름은 기존 5개에 `expo_out`, `expo_in_out`, `back_out`, `anticipate`를 더한다.
- 베지어 `[x1,y1,x2,y2]`는 지금 `x1 <= x2`를 강제한다(`timeline.rs` `curve`). 끝점이 0과 1이고 x 핸들이 0..1 안이면 x(t)는 감소하지 않으므로, 기존 이분 탐색 역산이 그대로 맞는다. 그래서 이 제약을 없애고 0..1 범위만 검사한다. 받는 입력만 넓어지고 기존에 받던 입력의 출력은 그대로다. 표준 in-out 곡선(예: `[0.87,0,0.13,1]`)을 받으려면 필요하다.

**스프링**: `{"spring": {"freq_hz": f, "damping_ratio": z}}`도 구간 곡선 하나다.
- 구간 길이는 키 시각이 정한다.
- 구간 안에서 감쇠 진동의 닫힌 해 y(τ)를 쓰고, 구간 끝에서 다음 키 값으로 넘어간다.
- 구간 끝에서 다 가라앉지 않았으면 값이 튀는데, 그 크기를 `motion.tracks`의 `end_jump`(변화량 대비 비율)로 낸다. 툴이 몰래 맞추지 않으므로, LLM이 구간을 늘리거나 감쇠를 올려 판단한다.

**역할 이름**: 기본 곡선은 `ui.style.tokens.curve`의 역할 이름(`enter`, `exit`, `emph`, `move`)으로 준다.

### 3.4 변형

- `at`(안전 영역 안 비율), `anchor`, `offset`(H), `scale`(수 또는 `[x,y]`), `rotate`(도), `skew`, `opacity`
- `path_follow: {path: "<name>", u: <속성>, orient: true}`
- `at`은 의미 원시 요소의 앵커 문자열도 받는다(`"clk.edge2"`, `"g1.pin.a"`). 앵커 문자열을 쓴 `at`은 패치 대상이 아니다.

### 3.5 도형의 채움·선·그리기

- `fill`: 색, `{linear: {from, to, stops}}`, `{radial: {center, r, stops}}`. 색은 sRGB 0..255 또는 토큰(`"$accent"`)이다.
- `stroke`: `color`, `w`(H), `cap`, `join`, `dash`(H 배열), `dash_offset`
- `trim: {start, end, offset}`(0..1, 호 길이 기준이라 곡선에서도 등속), `round_corners`, `offset_path`, `repeat: {count, offset, rotate, scale, opacity}`
- `morph`: `d`를 키로 준다. 점 수가 다르면 호 길이로 다시 샘플링하고 `adjusted` `morph_resampled`를 남긴다(got = [a, b], used = 샘플 수). 요청한 경로 모양과 다르게 실행했기 때문이다.
- 불리언 합치기는 `group.combine`에서 parse 때 한 번만 한다. 키가 있으면 오류다.

### 3.6 글자 애니메이터

`text` 레이어의 `animate` 배열이다. 단위는 기존 `reveal`과 같은 이름 `char`(클러스터) | `word` | `line`이다. 단위 상자와 비트맵은 2.2의 클러스터 비트맵에서 나온다.

```json
"animate": [{"by": "word", "from": {"offset": [0, 0.03], "opacity": 0}, "dur_s": 0.35,
             "curve": "$enter", "stagger_s": 0.06, "order": "forward", "mask": "line"}]
```

- 단위 k(0부터)의 시작은 `t0 + k × stagger_s`(`order`대로 센 k), 끝은 시작 + `dur_s`다. `curve`가 스프링이어도 `dur_s`가 구간 길이다.
- `from`/`to`: `offset`, `scale`, `rotate`, `opacity`, `color`, `blur`(H), `weight`(굵기. 연속 축을 못 쓰면 9.3).
- `order`: `forward` | `backward` | `center` | `random`(`seed` 필수)
- `mask: "line"`: 각 줄 상자로 잘라 아래에서 솟게 한다.
- `counter: {from, to, format}`: 숫자 카운트업. 줄 너비는 최종 숫자로 고정한다.
- `highlight: {range, color, dur_s}`, `underline: {range, dur_s}`: `range`는 클러스터 인덱스 쌍이나 부분 문자열(첫 일치)이다.
- `scramble: {dur_s, charset, seed}`: 줄 배치는 정답 기준으로 고정한다.
- `counter`와 `scramble`은 프레임마다 글자가 바뀐다. 그래서 `charset`(카운터는 숫자와 `format`의 글자)의 글리프 아틀라스를 parse 때 한 번 만들고, 프레임마다 아틀라스에서 조립한다.

**기존 `reveal`과의 관계**: 정확한 대응은 다음과 같다.
- `by: char`: 클러스터 k(1부터)가 `t0 + k/cps`에 페이드 `fade_s`로 나타난다. `animate`로는 `stagger_s = 1/cps`, 첫 지연 `1/cps`, `dur_s = fade_s`다.
- `by: word`/`line`: 단위가 그 단위의 **마지막 클러스터 시각**에 한꺼번에 나타나서 간격이 균등하지 않다. `animate`에 `stagger: "cluster_index"`(단위 시작 = 마지막 클러스터 인덱스 × `stagger_s`)를 두어야 같은 출력이 된다.

`reveal`을 지우고 `animate`로 옮길지는 9.4다.

### 3.7 매트·마스크·블렌드

- `matte: {layer: "<name>", mode: "alpha" | "alpha_inv" | "luma" | "luma_inv"}`: 같은 그룹 안 앞 레이어를 매트로 쓴다. 매트 레이어는 따로 그리지 않는다.
- `mask`: 경로나 도형, `feather`(H), `expand`(H), `invert`. 애니메이션할 수 있다.
- `group.clip: true`
- `blend`: `normal`, `multiply`, `screen`, `add`, `overlay`, `soft_light`, `darken`, `lighten`. 수식은 sRGB 값에 적용한다(4.3).

### 3.8 전환

- 샷 안의 전환은 레이어 조합으로 만든다(매트에 키를 준 도형, 화면을 덮는 도형의 `scale`·`morph`).
- 자주 쓰는 것은 `builtin:wipe_shape`, `builtin:match_cut`, `builtin:whip` 컴포넌트로 준다.
- 샷 사이 전환은 기존 `edit` `xfade`를 그대로 쓴다.

### 3.9 스타일 토큰

```json
"style": {"tokens": {
  "color": {"ink": [18, 22, 30], "paper": [246, 244, 239], "accent": [255, 176, 0]},
  "size": {"h1": 0.072, "h2": 0.05, "body": 0.036},
  "curve": {"enter": {"spring": {"freq_hz": 2.2, "damping_ratio": 0.7}}, "exit": "expo_in_out", "emph": "back_out"},
  "stroke": {"thin": 0.003, "bold": 0.006}, "radius": {"card": 0.018}
}}
```

- 참조는 `"$<이름>"`이다. 두 그룹에 같은 이름이 있으면 `"$color.accent"`처럼 그룹을 붙인다.
- 없는 토큰은 오류다: `ui.style.tokens: no token 'accnet'; have ink, paper, accent`.
- 글이 `$`로 시작하면 `$$`로 쓴다.
- 토큰을 벗어난 직접 값은 오류가 아니고 `style` 표에 나온다.

### 3.10 컴포넌트

```json
"defs": {"keyword_card": {"params": {"word": "string", "hue": "color"},
  "layers": [{"name": "bg", "shape": {"rect": {"w": 0.3, "h": 0.09, "radius": "$card"}}, "fill": "$hue"},
             {"name": "w", "text": "$word", "size": "$h2"}]}}
{"name": "k1", "use": "keyword_card", "with": {"word": "래치", "hue": "$accent"}, "t0": "latch"}
```

- 매개변수 이름과 토큰 이름이 같으면 오류다.
- 매개변수 타입은 경계에서 검사하고, 내부에서는 다시 검사하지 않는다.
- 안쪽 행의 id는 `ui.layers.<i>.use.<j>`이고, 그 행은 `expanded` 보고에만 나온다(5.1).

### 3.11 의미 원시 요소

parse 때 도형과 글로 펼친다. 툴이 의미를 알기 때문에 앵커와 마크를 낸다.

| 종류 | 입력 | 앵커(`at`) / 마크(`t`) |
|---|---|---|
| `gate` | `kind`(and/or/not/nand/nor/xor/xnor/buf/latch_d/dff), `inputs` | `<name>.pin.<입력>`, `<name>.out` |
| `truth_table` | `inputs`, `out`(아래 함수 식) 또는 `rows` | `<name>.row<n>`, `<name>.cell<r>_<c>` |
| `timing` | `signals`, `x_span_s` | 앵커 `<name>.edge<n>`(n번째 클럭 상승 엣지 위치), 마크 `layer:<name>:edge<n>`(그 엣지가 그려지는 시각) |
| `flow` | `nodes: [{name, text}]`, `edges: [[a, b]]`, `dir`(lr/tb) | `<name>.node.<n>` |
| `chart` | `bar`/`line`/`donut`, `values`, `labels`, `grow_s` | `<name>.bar<n>`, `<name>.point<n>` |

**`timing.signals` 한 항목의 형태**: `{name, clock: {period_s, duty}}` | `{name, bits: "0110", step_s}` | `{name, of: [함수, 인자...]}`
- 함수는 고정 목록이다: `not`, `and`, `or`, `xor`, `nand`, `nor`, `latch`(d, en: en이 1인 동안 통과), `dff`(d, clk: 상승 엣지에서 잡음).
- 인자는 같은 `signals`의 `name`(대소문자 그대로)이나 다른 `of`다. 문자열 식 문법은 두지 않는다. 예: `{"name": "Q_ff", "of": ["dff", "D", "CLK"]}`
- `truth_table.out`도 같은 `of` 형식이다.
- `timing`에 준 `trim`은 시간축(x) 진행률이다. 모든 신호선이 같은 x까지 그려진다.

배치는 결정론적 규칙이다. `flow`는 층 배치와 교차 최소화 정렬 1회다.

### 3.12 이름과 TTS 시각

**이름 공간**
- 마크 이름 문법은 바꾸지 않는다(ASCII `[A-Za-z0-9_-]` 마디를 `:`로 이음).
- 레이어 시각과 레이어가 내는 마크는 모두 `layer:` 접두사 아래에 둔다: `layer:<name>`, `layer:<name>:end`, `layer:<name>:edge<n>`(3.11). 배우 라벨의 `<label>:<event>`와 겹치지 않는다.
- 정의 순서(`CONTRACT.md` 3절)에서 staging·`script` 마크 다음이다. 같은 이름은 오류다.
- 레이어끼리는 참조를 따라 푼다. 순환은 오류이고 고리를 이름으로 적는다: `ui.layers.2.t0: cycle layer:ring -> layer:clk:edge2 -> ui.layers.1.trim.keys.0.t -> layer:ring`.

**단어 시각은 `ui.speech`가 마크로 만든다.**

```json
"speech": {"audio": "narration.wav", "text": "...", "words_file": "words.json",
           "keywords": {"latch": "래치", "ff": "플립플롭", "edge": "엣지#1"}}
```

- 단어마다 순번 마크 `w<n>`, `w<n>:end`(1부터)를 만든다.
- `keywords`는 ASCII 별칭 → 단어(같은 단어가 여러 번이면 `#n`)다. 별칭 마크 `latch`, `latch:end`를 만든다. LLM은 대본을 읽고 별칭만 쓰면 된다.
- 단어 시각의 출처는 둘 중 하나다.
  - `words_file`: 외부 정렬기 결과. `[{w, t0, t1}]` 또는 단어 단위 SRT·VTT
  - 없으면 추정한다. `audio`의 에너지로 쉼 구간을 재고, `text`를 문장부호로 나눈 구절을 쉼 사이에 순서대로 놓는다. 구절 안은 클러스터 수에 비례해 나눈다. `adjusted` `speech_estimated`(field `ui.speech`, used `"pause_split"`)를 남긴다. 구절 수와 쉼 수가 다르면 `sync.words` 앞에 그 두 수를 행으로 낸다.
- 손으로 시각을 줄 때는 기존 요청 `marks` 객체를 쓴다: `"marks": {"latch": 1.2}`.

정확한 단어 시각에는 외부 정렬기가 필요하다. 지금 쓰는 TTS 생성은 음성만 돌려준다. 정렬기 위치는 9.1이다.

## 4. 렌더

### 4.1 흐름

1. **경계**: 스키마 검증 → 토큰·컴포넌트·의미 원시 요소 펼치기 → 이름 시각을 숫자로 → 속성 트랙 빌드. 에러와 `adjusted`는 여기서만 낸다.
2. **정적 캐시**: 글 레이어는 parse 때 래스터한다. 배율은 그 레이어와 조상의 `scale` 트랙 최댓값(오버슈트 포함)의 곱이다. 다시 래스터하는 경로는 없다.
3. **프레임마다**: 속성 평가 → 도형 래스터 → 매트·마스크 → 블렌드 → 합성. 합성은 행 띠 단위로 병렬화한다. 지금 ui 합성은 요소별 단일 스레드 루프다.
4. **측정**: 같은 평가 결과로 5절 표를 채운다. 드라이런은 평가와 기하만 쓴다. 픽셀이 필요한 열(대비, `ink`)은 `null`이다.

### 4.2 벡터 래스터라이저

- 스캔라인 정확 면적 커버리지로 그린다. 채움 규칙은 `nonzero`/`evenodd`다.
- 선은 외곽을 만들어 같은 채움기로 그린다.
- 곡선 평탄화 허용 오차는 0.01 px다. 원의 면적 결손은 약 4s/(3r)이므로 r ≥ 16 px에서 0.1% 안이다.
- 1스레드와 N스레드 출력이 비트 단위로 같아야 한다. 지금은 일부 테스트만 보는 성질인데, 이 기능에서는 계약으로 두고 테스트를 단다.
- GPU 경로는 4.4 목표를 측정으로 넘을 때 정한다.

### 4.3 합성 색공간

기존 ui와 같이 sRGB 8비트 위 premultiplied over다. 선형 공간은 9.2다.

### 4.4 2D 모션 블러와 성능 목표

`motion_blur: {samples, shutter}`는 레이어나 `ui.style`에 준다. 툴이 켜고 끄지 않는다.

아래는 측정해서 지킬 값이고, 아직 잰 값이 아니다.
- 드라이런 평가: 레이어 50개, 10초 30fps, 3D 장면 없음에서 50 ms 이하. 3D 모델 로드와 카메라 평가는 포함하지 않는다.
- 렌더: 1920×1080, 레이어 30개(도형 20, 글 10), 블러·매트·모션 블러 없음에서 2D 부분이 프레임당 8 ms 이하(8스레드). 블러, 매트, 모션 블러는 표본 수에 비례하는 추가 비용으로 따로 잰다.

## 5. 응답 데이터

### 5.1 단계와 크기

| 단계 | 언제 | 행 |
|---|---|---|
| `result.ui` 레이어 행 | 항상 | 요청에 쓴 레이어와 그 `group` 자식만 |
| `ui.report`로 고른 표 | `"report": ["sync", "layout", "motion", "read", "style", "expanded", "sheet"]` | 표마다 상한 256행 |
| `sheet` PNG | `report`에 `"sheet"` | 경로만 |

**드라이런**: `ui.report`가 있으면 `--dry-run`은 계획만 돌려주지 않고 평가 드라이런(지금의 `frames_report` 경로)을 돈다.

**자르기**
- 표마다 정렬 키를 문서와 스키마에 적는다. 기본은 `t`, 그다음 `id`다.
- 상한을 넘으면 앞에서부터 남기고 `adjusted` `report_truncated`를 남긴다. field는 `ui.report.<표>`로 표마다 구분하고, got = 행 수, used = 낸 행 수다.
- 크기는 펼친 행까지 센 바이트로 `tests/`에 상한 테스트를 건다.

표는 `{cols, rows}`이고 빈 표는 키가 없다. 숫자는 기존 출력 규칙(6 유효숫자)을 따른다.

### 5.2 레이어 행(항상)

기존 `result.ui` 열을 그대로 쓴다.

| 열 | 레이어 행에서의 뜻 |
|---|---|
| `id` | 요청 경로(`ui.layers.3`, 자식 `ui.layers.3.layers.1`). 기존 `nested` 규칙이 그대로 부모-자식을 뺀다 |
| `t` | 보이는 구간. 보임 = 커버리지 > 0(투명도 > 0, 배율 ≠ 0, 트림 길이 > 0 모두) |
| `box` | 보이는 구간 상자의 합집합 |
| `hits` | **표본 시각마다**(5.4) 그 시각의 상자가 겹친 다른 행 id. 기존처럼 고정 상자 × 구간으로 비교하면 움직이는 레이어가 지나간 모든 것과 겹친 것으로 나오기 때문이다. 한 열에 계산이 둘이 되지 않게 기존 글·자막·카드 행도 같은 표본 계산으로 바꾼다. 움직이지 않는 요소는 결과가 같고, 바뀌는 출력은 호환 정책대로 목록에 남긴다 |

새 열 두 개를 더한다: `name`(요청의 `name`, 없으면 `null`), `kind`.

### 5.3 `sync`: 말과 화면

| 열 | 뜻 |
|---|---|
| `id`, `name` | 레이어 |
| `mark` | 레이어가 보이기 시작한 시각을 정한 마크. `t0`가 마크면 그것이고, 아니면 보임이 시작된 키의 `t` 마크. 숫자면 `null` |
| `t` | 보이기 시작한 시각 |
| `full_t` | 다 그려진 시각. 애니메이터·트림·투명도 트랙이 모두 마지막 키에 닿은 때 |
| `mark_t` | 마크 시각 |
| `d_ms` | `t − mark_t`. 요청 오프셋(`latch-0.3s`)도 그대로 차이로 나온다. 의도인지는 LLM이 판단한다 |
| `src` | `file` / `estimated` / `request` |

하위 표 `words`의 열은 `n`, `w`, `t0`, `t1`, `refs`다. `refs`는 그 단어 마크나 별칭을 참조한 레이어 수다. 행은 `keywords`에 있는 단어와 `refs > 0`인 단어만이다.

### 5.4 `layout`: 표본 시각마다의 배치

**표본 시각**은 레이어가 참조한 마크 시각, 각 행의 `t` 시작, 각 레이어 `full_t`의 합집합이다. `ui.report_at: [<시각>...]`을 주면 그 시각만 쓴다.

| 표 | 열 |
|---|---|
| `boxes` | `id`, `t`, `x0`, `y0`, `x1`, `y1`(px). 행마다 `full_t`의 상자 한 줄, 그 뒤 표본에서 상자가 달라질 때만 줄을 더한다. 정렬 키는 `id`, 그다음 `t`라서 상한에 걸려도 레이어마다 첫 줄이 남는다. 정렬 상태는 LLM이 좌표로 본다. 툴은 묶지 않는다 |
| `overlaps` | `t`, `a`, `b`, `area_a`, `area_b`(상자 겹침 비율), `ink`(커버리지 > 0.5 픽셀끼리 겹친 비율, 렌더 때만) |
| `gaps` | `t`, `a`, `b`, `gap`(H, 가장 가까운 이웃만) |
| `safe` | `t`, `id`, `over`(4변 px) |

### 5.5 `motion`: 움직임

`tracks` 표의 열:

| 열 | 뜻 |
|---|---|
| `id`, `prop` | 레이어와 속성 |
| `t0`, `t1` | 첫 키와 마지막 키 시각 |
| `t99` | 이후로 값이 마지막 키 값에서 `range`의 1% 안에 머무는 첫 시각 |
| `range` | 트랙 키 값의 최댓값 − 최솟값. 1→1.2→1 같은 되돌아오는 트랙도 0이 아니다. 0이면 그 트랙은 행을 내지 않는다 |
| `peak` | 최고 속도(H/s, 배/s, 도/s) |
| `overshoot_pct` | 키 값 범위 밖으로 나간 최대치 / `range` |
| `end_jump` | 구간 끝에서 다음 키 값으로 튄 최대 크기 / `range`(스프링) |
| `clamped_s` | 범위 속성이 잘린 시간 |
| `curve` | 쓴 곡선 |

나머지 표:

| 표 | 열 |
|---|---|
| `busy` | `t0`, `t1`, `n`, `ids`(레이어 `name`, 없으면 `id`). 움직이는 레이어 수 `n`이 바뀔 때마다 한 행. `n = 0` 구간도 행이다 |
| `stagger` | `id`, `by`, `units`, `stagger_s`, `span_s` |
| `curves` | `role`(토큰 역할, 토큰을 안 쓰면 `direct`), `curve`, `ids` |

### 5.6 `read`: 읽기

기존 `contrast`, `bg_contrast`, `cps`에 다음 열을 더한다.

| 열 | 뜻 |
|---|---|
| `still_s` | 레이어와 조상의 모든 트랙이 `t99`를 지난 뒤, 투명도 0.99 이상(기존 ui 측정 기준)으로 머문 시간 |
| `cps_still` | 클러스터 수 / `still_s` |
| `min_px` | 보이는 동안 가장 작았던 글자 px |

### 5.7 `style`: 토큰 이탈

열은 `field`(요청 경로), `v`, `near`(가장 가까운 토큰), `d`(색은 CIEDE2000 ΔE, 크기는 비율 차)다.

### 5.8 `expanded`, `sheet`

- `expanded`: 컴포넌트와 의미 원시 요소를 펼친 내부 행이다. 열은 5.2와 같고 id는 `ui.layers.<i>.use.<j>` 형식이다. 패치 대상이 아니다.
- `sheet`: 5.4 표본 시각마다 한 칸씩 렌더한 접촉 시트 PNG다. 칸 아래에 시각과 마크 이름을 적는다. `sheet: {ids: true}`면 상자와 `name`을 덧그린다(시트에만).

### 5.9 패치

패치는 요청이 목표를 줄 때만 낸다.

| 요청 | 패치 | 조건 |
|---|---|---|
| `ui.avoid: [["<name>", "<name>"], ...]` | 한쪽의 `at`이나 `offset`을 최소 이동 벡터만큼 옮긴다 | 대상 레이어의 그 필드가 요청에 숫자로 있을 것(앵커 문자열·펼친 내부는 안 냄). 툴이 다시 평가해 그 쌍의 겹침이 풀리고, 새 겹침(`avoid` 쌍)이나 새 안전 영역 이탈이 생기지 않을 것. 대비와 `subject`는 렌더 요청일 때만 함께 확인한다. 드라이런에서 낸 패치 행에는 확인하지 못한 지표를 `unchecked: ["contrast", "subject"]`로 붙인다 |
| `ui.sync_target_ms: {"<name>": <ms>}` | `t0` 오프셋을 목표 차이에 맞춘다 | 같은 그룹 안 다른 레이어와 시작 순서가 바뀌지 않을 것 |

목표가 없으면 겹침과 시각 차이는 사실 행으로만 나온다. 의도한 겹침(카드 배경과 글, 형광펜, 매트)을 툴이 결함으로 보지 않는다.

### 5.10 예

요청 조각:

```json
{"op": "shot", "width": 1920, "height": 1080, "fps": 30,
 "marks": {"latch": 1.2, "ff": 3.85, "edge": 5.1},
 "ui": {"style": {"tokens": {"color": {"accent": [255, 176, 0]}, "size": {"h1": 0.072}}},
        "layers": [
          {"name": "title", "text": "래치 vs 플립플롭", "size": "$h1", "at": [0.5, 0.12], "t0": "latch-0.3s",
           "animate": [{"by": "word", "from": {"offset": [0, 0.03], "opacity": 0}, "dur_s": 0.35, "stagger_s": 0.06, "mask": "line"}]},
          {"name": "clk", "timing": {"signals": [{"name": "CLK", "clock": {"period_s": 1}}, {"name": "D", "bits": "01101", "step_s": 0.7},
                                                {"name": "Q_latch", "of": ["latch", "D", "CLK"]}, {"name": "Q_ff", "of": ["dff", "D", "CLK"]}]},
           "at": [0.5, 0.56], "t0": "latch",
           "trim": {"keys": [{"t": "latch", "v": 0, "curve": "expo_out"}, {"t": "latch+1.2s", "v": 1}]}},
          {"name": "ring", "shape": {"ellipse": {"w": 0.04, "h": 0.04}}, "stroke": {"color": "$accent", "w": 0.004},
           "at": "clk.edge2", "t0": "edge",
           "scale": {"keys": [{"t": "edge", "v": 0, "curve": "back_out"}, {"t": "edge+0.25s", "v": 1}]}}],
        "report": ["sync", "motion"]}}
```

응답 조각(값은 5절 정의로 계산한 것):
- title: 단어 3개라 마지막 단어 시작은 0.9 + 2 × 0.06 = 1.02, 끝은 1.37이다.
- ring: 0.25 s 동안 `back_out`이다.

```json
"sync": {"cols": ["id", "name", "mark", "t", "full_t", "mark_t", "d_ms", "src"],
         "rows": [["ui.layers.0", "title", "latch", 0.9, 1.37, 1.2, -300, "request"],
                  ["ui.layers.1", "clk", "latch", 1.2, 2.4, 1.2, 0, "request"],
                  ["ui.layers.2", "ring", "edge", 5.1, 5.35, 5.1, 0, "request"]]},
"motion": {"tracks": {"cols": ["id", "prop", "t0", "t1", "t99", "range", "peak", "overshoot_pct", "end_jump", "clamped_s", "curve"],
                      "rows": [["ui.layers.1", "trim", 1.2, 2.4, 2.39, 1, 3.1, 0, 0, 0, "expo_out"],
                               ["ui.layers.2", "scale", 5.1, 5.35, 5.33, 1, 9.8, 10.2, 0, 0, "back_out"]]},
           "busy": {"cols": ["t0", "t1", "n", "ids"],
                    "rows": [[0, 0.9, 0, []], [0.9, 1.2, 1, ["title"]], [1.2, 1.37, 2, ["title", "clk"]],
                             [1.37, 2.4, 1, ["clk"]], [2.4, 5.1, 0, []], [5.1, 5.35, 1, ["ring"]]]}}
```

`t99`, `peak`, `overshoot_pct`는 곡선 정의(`expo_out`, `back_out` 핸들)를 정할 때 다시 계산한다. 지금 값은 모양을 보이려는 자리값이다. 같은 문법 중 지금 있는 부분(`marks: {"latch": 1.2}`, `"latch-0.3s"`)은 현재 바이너리에서 0.9 s로 풀리는 것을 확인했다.

## 6. LLM 작업 흐름

1. 대본으로 `ui.speech.keywords`를 정하고 장면 요청을 쓴다. `--dry-run`과 `report: ["sync", "layout", "motion", "style"]`를 함께 준다.
2. 표를 읽고 고친 뒤 다시 드라이런한다. 렌더가 없어 빠르다.
3. `report: ["read", "sheet"]`로 한 번 렌더한다. 대비와 읽기 시간을 확인하고 시트 한 장을 본다.
4. 곡선이나 스태거 간격이 애매하면 후보 2~3개를 `batch`로 돌려 `motion` 표와 시트를 비교한다. 기존 `--explore`는 셀이 한 프레임이고, 축 값에 배열·객체·마크 식을 못 쓴다. 그래서 이 용도에는 맞지 않는다(9.6).
5. `--final`로 출력한다. 장면들은 `batch`와 `edit`로 잇는다.

툴은 "됐다"를 말하지 않는다.

## 7. 에러와 `adjusted`

| `why` | field | got / used |
|---|---|---|
| `morph_resampled` | 그 morph 키 | [a, b] / 샘플 수 |
| `svg_unsupported` | `ui.layers.<i>.svg` | 읽지 않은 요소 이름 / `null` |
| `speech_estimated` | `ui.speech` | `null` / `"pause_split"` |
| `report_truncated` | `ui.report.<표>` | 행 수 / 낸 행 수 |
| `shrunk_to_fit` | 기존과 같음 | 기존과 같음 |

에러 예:
```
ui.layers.4.matte.layer: no layer 'bgx' before this one in the group; have bg, title (tool describe --op shot --fields ui.layers.matte)
```

## 8. 구현 단계

각 단계는 기능과 그 측정 보고를 함께 넣는다.

| 단계 | 기능 | 보고 | 완료 기준 |
|---|---|---|---|
| 1 | 레이어 유니언, 속성 키·`ease_open`·곡선 확장·스프링, `group`, 토큰, `layer:` 시각, `ui.report` 드라이런 진입, ui-only 빠른 경로 측정 | 레이어 행, `motion` | 스프링 `t99`·`end_jump`가 닫힌 해와 일치. 1/N 스레드 동일 |
| 2 | 벡터 래스터라이저, `shape`/`path`, 채움·선·그라디언트·`trim`·`repeat`, 병렬 합성 | `layout`(표본 시각별 `hits` 포함) | r ≥ 16 px 원 면적 오차 < 0.1%. 트림 등속. 4.4 렌더 목표 |
| 3 | 클러스터 비트맵·아틀라스, 글자 애니메이터, 마스크 리빌, 카운터·강조·밑줄·스크램블 | `read` | 한글 클러스터가 깨지지 않음. 메모리 예산 재산정 |
| 4 | `ui.speech`, 순번·별칭 마크, 쉼 측정 추정 모드 | `sync`, `words` | `words_file` 마크와 `d_ms` 일치 |
| 5 | 매트·마스크·블렌드, 2D 모션 블러, 패치(`avoid`, `sync_target_ms`) | `sheet`, `suggested_patches` | 블렌드 골든 이미지. 패치를 한 번 따르면 풀림 |
| 6 | 의미 원시 요소, 컴포넌트, `builtin:` 전환 | `style`, `expanded` | `timing` latch·dff 파형이 함수 정의대로 |
| 7 | `svg`, `morph` | — | 아이콘 10종 왕복 |

공통으로 할 일:
- `job.schema.json` 필드마다 요지 한 줄(`tests/schema_semantics.rs`)
- Playbook 애드인의 UI 가이드 갱신(공개 저장소에는 없음), `tool template` 예제
- 펼친 행을 포함한 응답 크기 상한 테스트

## 9. 열린 질문

1. **단어 정렬기 위치**: 어디서 정렬기를 돌릴지. 정해질 때까지 파일 입력과 추정 모드로 간다.
2. **선형 공간 합성**: 옵션으로 둘지, 기존 ui까지 바꿀지.
3. **가변 폰트 굵기**: GDI·CoreText로 연속 굵기를 쓸 수 있는지. 안 되면 100 단위 계단으로 하고 `adjusted`로 알린다.
4. **`reveal` 통합**: 3.6의 대응식으로 `animate`가 같은 출력을 내게 한 뒤, `reveal`을 지울지. 지우면 호환 정책대로 지운 필드와 바뀐 출력을 목록으로 남긴다.
5. **3D 아래 2D 합성(`z: back`)**: 합성 지점 두 개, 후처리(grain, vignette, bloom) 적용 범위, 하늘·배경 처리, chapters 순서를 정해야 한다.
6. **시간축 비교 시트**: explore 셀에 시각 여러 개를 찍은 스트립과 `motion` 표를 넣을지, 축 값을 JSON 파일로 받을지.

## 10. 하지 않는 것

- 품질 점수, 주목도 같은 합성 지표, 통과·실패 게이트, 자동 재시도
- 요청 목표 없이 내는 패치, 툴이 고른 "추천 곡선·색"
- 툴이 정한 허용 오차로 레이어를 묶는 정렬 판정
- 범용 표현식 언어, Lottie, 3D 텍스트 압출, 구식 전환
