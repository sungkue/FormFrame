# ui

`shot`의 `ui`: 글(`texts`), 자막(`subtitles`), 카드(`cards`). 필드·기본값: `formframe tool describe --op shot --fields ui --json`. 시간축: [CONTRACT.md](CONTRACT.md).

| 항목 | 엔진 동작 |
|---|---|
| 단위 | `size`·카드 길이(`w` `h` `pad` `gap` `space` `border` `radius`) = 출력 높이에 대한 비율(H). `outline`·`shadow`·`box` 길이 = 글자 px 크기의 배수(em). `at` = 안전 영역 안 비율, `anchor` = 요소 상자 안 비율. 색 = sRGB 0..255. 시각 = 출력 초(`t0`, `t1`), 마크 식은 요청 경계에서 숫자로 바뀐다 |
| 안전 영역 | 각 변에서 `safe`(기본 0.05) 비율만큼 안쪽. 배치·줄 너비·축소의 기준 |
| 글꼴 경로 | OS 글꼴 경로 하나(`text::text_run`): Windows GDI, macOS CoreText, 그 밖 자리표시 상자(`result.ui.backend` = `gdi`/`coretext`/`boxes`). `font`는 글꼴 이름만 받는다. 파일 경로는 `ui.style.font: font files need the built-in rasteriser (not in this build); give a family name` |
| 그리는 순서 | 최종 8비트 프레임 위에, chapters 다음에, `texts` → `subtitles` → `cards`(각각 요청 순서). 요소 하나 안: 상자(`box`/`bg`, `border`) → 그림자 → 외곽선 → 글자. 합성은 sRGB 바이트 위 premultiplied over. 투명 출력이면 알파 이미지에 흰색으로 덮개를 쓴다 |
| 레이어 | 요소마다 요청을 읽을 때 한 번 래스터해 둔다(상자 범위 8 B/px, `reveal`이 있으면 12 B/px). 작업 메모리 예산을 넘으면 `<요소>: layer WxH px x N B = .. MB exceeds the remaining ui memory budget .. MB`로 실패 |
| 클러스터 | 기준 문자 + 결합 부호, 한글 중성·종성 자모(1160-11FF, D7B0-D7FF), 이체 선택자, ZWJ 다음 문자. 줄은 클러스터 안에서 끊기지 않는다 |
| 줄바꿈 | `break: word`: 공백 뒤, 한자·가나 두 글자 사이. 한글·라틴 낱말은 그 낱말 하나가 줄보다 넓을 때만 클러스터 사이에서 자른다. `break: any`: 모든 클러스터 사이. 둘 다 `no_break_before` 글자 앞, `no_break_after` 글자 뒤에서는 끊지 않는다. `\n`은 문단. 줄 끝 공백은 너비에 안 넣는다 |
| 줄 맞춤 | `wrap: balanced`: 첫맞춤(greedy)과 같은 줄 수를 지키는 가장 좁은 너비(이분 탐색 12회). `greedy`: 첫맞춤. `none`: 문단당 한 줄. `max_lines`를 넘는 줄은 버리고 `over` 5번째 값에 센다 |
| 맞춤 축소 | `fit: shrink`(기본): 상자가 안전 영역(글은 `max_width`)에 들어가고 버린 줄이 없을 때까지 크기에 min(너비 비, 높이 비, √(남은 줄 / (남은 줄 + 버린 줄)), 0.97)을 곱한다, 최대 8회. 카드는 트리 전체를 min(너비 비, 높이 비, 0.97) 한 비율로. 준 `size`가 줄면 `adjusted` `shrunk_to_fit`(그 `size`를 준 경로, 예 `ui.style.size`·`ui.texts.0.size`, 준 값, 쓴 값). `fit: none`은 크기 유지, 넘침은 `over`로 잰다 |
| 정렬 | 글: `align`, 없으면 `at` x가 왼쪽 1/3이면 왼쪽, 오른쪽 1/3이면 오른쪽, 그 밖 가운데. 자막: 가운데. 카드 글 노드: 노드 `align`(start/center/end, stretch는 가운데) |
| 카드 배치 | 노드는 `text` `row` `col` `space` 중 정확히 하나(아니면 `<노드>: a node takes exactly one of text, row, col, space; got ..`). 크기 = 내용 + 2×`pad`, `w`/`h`가 있으면 그 값. `row` 자식 너비 합이 넘치면 `w` 없는 자식을 남는 너비의 `grow`(최소 1) 비율 몫으로 다시 감싼다. 남는 주축 공간은 `grow` 비율로 나누고, 없으면 `justify`로 배치. 교차축은 `align`(stretch = 꽉 채움). 노드 `opacity`는 아래로 곱해진다 |
| 페이드 | 요소 알파 = smoothstep(min((t−t0)/`fade_in_s`, (t1−t)/`fade_out_s`)), `t0`..`t1` 밖은 0. `t1`이 없으면 출력 끝까지, 페이드아웃 없음 |
| 타자기 | `reveal`: k번째 클러스터(1부터)는 t0 + k/`cps`에 나타난다(공백·문단 경계도 센다). `duration_s`면 cps = 클러스터 수 / `duration_s`. 기본 cps는 글에 한글·한자가 있으면 12, 아니면 17. `by: word`/`line`은 단위의 마지막 클러스터가 칠 때 단위가 한꺼번에. 줄 배치는 처음부터 고정 |
| 자막 원본 | `lines`, `file`(SRT·WebVTT), `from: "script"`(대본 `say` 한 줄당 한 자막, 화자 = 배우 라벨, `t0`·`t1` = 그 대사의 시작·끝 출력 초 = `result.acting.lines`의 `start`·`end`, 경로 `ui.subtitles.from.<i>`. say가 없으면 오류)을 합쳐 `t0` 순. `t1`이 없으면 t0 + max(1 s, 클러스터 / `read_cps`)(클러스터 = 화자 라벨을 포함한 표시 글의 공백 아닌 클러스터, 속도는 글에 한글·한자가 있는지로 고른다), 다음 줄 `t0` 2프레임 전까지 |
| 화자 라벨 | `label: "prefix"`이거나, `label`이 없고 `speakers`의 어느 항목에 `label`이 있을 때만 `라벨: 글`로 그린다. 라벨 글 = `speakers.<화자>.label`, 없으면 화자 이름. 라벨 색 = `speakers.<화자>.color` |
| 배우 없는 shot | `ui`가 있고 배우가 없으면 원점의 1 m 상자를 잡는다(끝 카드). `ui`도 배우도 없으면 오류 |
| 자막 위치 | `place: auto`(기본): 줄의 프레임 중 절반 넘게 배우 화면 상자가 아래 상자의 `avoid_overlap` 넘게 가리면 위로. 상자가 하나도 없고 `place: auto`를 직접 줬으면 `adjusted` `no_subject_boxes` |
| 자막 파일 | `srt_out`: `n`, `HH:MM:SS,mmm --> HH:MM:SS,mmm`, `라벨: 글`, 빈 줄(LF). `vtt_out`: `WEBVTT` 머리, `HH:MM:SS.mmm`, `<v 라벨>글`. 샷 출력과 함께 게시된다. `burn: false`면 그리지 않고 파일만 |
| 모양 처리 | 아랍·히브리·시리아·타나·인도계(0900-0DFF)·티베트·미얀마·크메르·한글 옛 자모(1100-11FF 등) 문자가 있으면 모양 처리 없이 왼쪽에서 오른쪽으로 그리고 `adjusted` `needs_shaping`(`<요소>.text`, 문자 체계 이름, `unshaped_ltr`) |
| 빠진 글자 | 글꼴에 없는 글자는 글꼴 기본 글리프로 그리고 `adjusted` `glyph_missing`(`<요소>.text`, 그 글자들, `notdef`), `result.ui` `missing` |
| 굵기 | 준 `weight`와 OS가 고른 글꼴 굵기가 다르면 `adjusted` `weight_unavailable`(그 `weight`를 준 경로, 준 값, 쓴 값). `gdi`: 없는 글꼴 이름은 `font family "X" is not installed` 오류. `coretext`·`boxes`는 준 `weight`를 그대로 보고한다 |
| `result.ui` | `{backend, cols, rows}`. 행 = chapters(`chapters.<i>`), 글, 자막 줄, 그리는 카드 노드(배경·테두리·글이 있는 노드). 열 뜻은 스키마 `result_ui` |
| 대비 | WCAG 대비(1..21). 글자 덮개가 0.5×불투명도 이상인 화소마다, 채움색(premultiplied를 되돌린 값)과 그 바로 밑 화소(아래 ui 레이어 포함) 비. 로그 64칸 히스토그램, 10번째 백분위가 든 칸의 평균. 요소가 완전히 보이는(알파 ≥ 0.99, 타자기 클러스터 완료) RGB 프레임만. `bg_contrast`는 ui를 그리기 전 그림과의 비 |
| 그 밖 | `hits` = 둘 다 보이는 시간에 상자가 겹치는 다른 요소(같은 카드의 조상·자손 제외). `subject` = 요소 프레임들에서 배우 화면 상자가 요소 상자를 덮은 최대 비율(8×8 표본). `pass`는 `thresholds`를 줄 때만 |
