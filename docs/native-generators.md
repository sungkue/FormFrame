# FormFrame 내장 모델 생성기

아래 작업을 UTF-8 JSON 파일로 저장한 뒤 FormFrame의 make-model 작업으로 실행한다. 모델만 생성할 때는 외부 스크립트나 별도 텍스처가 필요 없다.

```json
{"op":"make-model","output":"yard.glb","generators":[
  {"kind":"house","style":"stucco","seed":35,"at":[0,0,-5]},
  {"kind":"tree","style":"pine","seed":14,"at":[-3,0,0],"scale":0.9},
  {"kind":"car","style":"hatch","seed":74,"at":[1,0,1],"yaw_deg":-30}
]}
```

- 종류별 스타일은 tree의 broadleaf, pine, shrub과 car의 sedan, hatch, wagon 및 house의 timber, stucco, modern을 지원한다.
- 좌표는 미터 단위다. 위쪽은 +Y, 정면은 +Z다. at은 지면 중심이며 yaw_deg로 Y축 회전, scale로 균일 확대 또는 축소한다.
- seed는 0부터 4294967295까지의 정수다. 생략하면 배열의 순번을 사용한다. style을 생략하면 종류별 목록에서 seed를 3으로 나눈 나머지로 선택한다. 배치 순서를 바꿔도 모양을 유지하려면 seed를 명시한다.
- 작업당 최대 128개, 삼각형 300만 개까지 지원한다. 더 큰 장면은 모델을 나누고 shot의 actors로 배치한다. 지면 경사나 인접 물체와의 충돌은 배치 단계에서 확인한다.
- generators는 parts, kits, script, script_file과 별도로 사용한다. 부품명과 재질명 뒤에 배열 순번을 붙인다.
- 영상의 frame_pacing은 인코더 큐에 RGB 프레임을 넣은 시점으로 계산한다. late_since_first는 첫 프레임을 기준으로 정한 재생 시각을 넘긴 개수다. over_budget_fraction은 연속 두 프레임의 간격이 프레임 예산을 넘긴 비율이다. 실시간 디스플레이 출력은 별도 측정이 필요하다.
