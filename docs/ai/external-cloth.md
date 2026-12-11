# 외부 천 시뮬레이터

FormFrame 코어는 외부 천 시뮬레이터를 실행하지 않는다. 외부 도구의 결과는 glTF/GLB 파일로 다른 op의 `model` 입력이 된다. 내장 천·2차 물리: `shot`의 `cloth_sway`·`spring_chains`, `clip-edit`의 `bake_physics`(`formframe tool describe --op <op> --fields <field> --json`).
