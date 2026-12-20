# FormFrame에서 Three.js 방식의 젖은 도로 재현

이 예제는 별도 실행하는 수평면 반사 도구입니다. FormFrame 실행 파일이나 기본값을 바꾸지 않습니다.
저장소에는 코드만 두고, 배포용 ZIP에는 C 골목 입력 파일과 준비된 Node 번들을 포함합니다.

## 실행

ZIP을 새 폴더에 풀어 그 안에서 실행합니다. 폴더 안의 중간 파일과 같은 이름의 출력은 다시 생성합니다.
Windows에서 Node.js, Python, NumPy, Pillow와 GPU 지원 FormFrame이 필요합니다.

~~~powershell
$env:FORMFRAME_EXE='D:/utill/FormFrame/target/release/formframe.exe'
python render.py 0 60 119
python check.py
~~~

check.py의 비교표 생성에는 imageio-ffmpeg가 추가로 필요합니다. wet60.png와 off60.png는 mirror_gain만 다릅니다.
prepare.cjs는 오프라인 실행용이며 저장소의 소스에서 다시 만들 때는 별도 작업 폴더에 three@0.180.0과 esbuild를 설치하고 아래 명령을 실행합니다.

~~~powershell
npx esbuild prepare.mjs --platform=node --bundle --minify --outfile=prepare.cjs
~~~

## 다른 장면에 적용

- surface.glsl은 단독 사용 가능한 재질입니다. 도로의 custom_shader에서 blend를 opaque로 두고 textures에 색상, 거칠기(G), 반사 카메라 PNG 순으로 지정합니다. uniforms에 mirror_gain 1을 넣습니다. 미터 단위, Y가 위인 수평면에 맞췄습니다.
- prepare.mjs는 walk.json의 pos, target, roll_deg 카메라 키를 Y 0.001m 기준으로 반사합니다. 다른 높이는 plane과 render.py의 잘라내기 높이를 함께 바꿉니다. 카메라와 반사 이미지의 가로세로 비율은 일치해야 합니다.
- render.py는 C 전용 예제입니다. walk.json에 Town, Road, Sky 순서로 지정된 재질, Town.glsl, Sora.glb 및 그 텍스처와 road.jpg, rough.jpg, dusk.hdr를 사용합니다. 다른 장면에서는 재질 선택과 클리핑을 해당 장면에 맞게 수정합니다.
- 반사 패스에서는 도로를 숨기고 Town에서 평면 아래에 있던 기존 복제 도형을 픽셀 단위로 제거합니다. 본 패스에서는 화면 Y 좌표를 반전한 결과에 대응하는 PNG 행을 사용합니다. SSR과 C의 별도 화면 흔들림 셰이더는 껐습니다.
- 두 번의 GPU shot 사이에 1024×576 톤매핑된 PNG를 씁니다. 선형 HDR 렌더 타깃 공유, 범용 절두체 클리핑, 실시간 애니메이션 연결은 지원하지 않습니다. HDR 데이터는 0~255 범위를 로그 압축해 하늘 재질로만 복원합니다. 엔진의 전체 환경 조명을 교체하지 않습니다.
- 사용 범위는 예제와 지정한 세 프레임입니다. 영상 전체의 깜박임이나 다른 장면의 품질을 보증하지 않습니다.

## 출처

Three.js r180의 HDRLoader, Vector3, bumpmap_pars_fragment 및 Reflector 수평 반사 계산을 이용했습니다. THIRD PARTY 저작권과 MIT 조건은 THREE-LICENSE.txt를 유지하세요.
https://github.com/mrdoob/three.js/tree/r180
https://github.com/mrdoob/three.js/blob/r180/examples/jsm/objects/Reflector.js

하늘은 Poly Haven의 Kloofendal 48d Partly Cloudy (Pure Sky) CC0를 기존 프로젝트에서 노을로 가공한 파일입니다.
https://polyhaven.com/a/kloofendal_48d_partly_cloudy_puresky
골목 모델과 Town 재질은 기존 C 실험, 도로 색상과 거칠기 이미지는 기존 Three.js 실험에서 생성했습니다.
