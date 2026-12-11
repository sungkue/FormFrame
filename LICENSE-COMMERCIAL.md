# FormFrame Commercial License

FormFrame is dual-licensed by the copyright holder, **sungkue** ([https://github.com/sungkue/FormFrame](https://github.com/sungkue/FormFrame)), under:

1. **GNU Affero General Public License v3.0 or later (`AGPL-3.0-or-later`)** — see [`LICENSE`](LICENSE); **or**
2. **FormFrame Commercial License** — a separate commercial agreement granting rights to use, modify, deploy, and/or redistribute FormFrame without AGPL-3.0 copyleft or network source-disclosure obligations.

---

## When a Commercial License Is Required

You need a **FormFrame Commercial License** if you wish to use FormFrame outside the terms of `AGPL-3.0-or-later`, including but not limited to:

- **SaaS, Cloud & Network Services (AGPL-3.0 Section 13)**: Running FormFrame (or any modified/extended version) as a backend, daemon, or API powering a web service, cloud platform, AI video/3D generation service, or multi-tenant SaaS accessed over a network, without publishing the complete corresponding source code under AGPL-3.0.
- **Proprietary Embedding & Redistribution**: Bundling, linking, or redistributing FormFrame inside closed-source applications, game engines/editors, proprietary studio tools, commercial appliances, or OEM SDKs without releasing your product's source code under AGPL-3.0.
- **Commercial / Enterprise Extensions**: Licensing commercial add-on modules (such as FormFrame Pro simulation/extension features) or requiring dedicated commercial support and warranty terms.

If your use complies fully with all obligations of [`LICENSE`](LICENSE) (`AGPL-3.0-or-later`) — including prominent source-code availability for all remote network users under Section 13 — you may use FormFrame at no cost under AGPL-3.0-or-later.

> **Generated Outputs Are Always Free of AGPL**: Assets and media produced by running FormFrame (3D meshes/GLB, baked PBR maps, rendered images/videos, motion & camera tracks) are **not** covered by AGPL-3.0-or-later and require no commercial license to use in closed-source commercial games (Steam, mobile, console) or commercial videos.
>
> **Local CLI / Local IPC Invocation**: Invoking an unmodified `formframe` binary locally as a separate CLI subprocess or over local JSON IPC (without linking the crate, redistributing the binary, or exposing it over a network/SaaS) does **not** extend AGPL-3.0 to the calling script or tool. Linking/embedding the library, redistributing the binary inside a closed-source product, or operating FormFrame behind a network/SaaS service remains subject to AGPL-3.0 (including Section 13) or a Commercial License.

---

## Clean-Room IP & Forma Subprocess Separation

- **Zero External Crate Dependencies**: FormFrame core is written in pure Rust with **zero external Cargo crate dependencies** (`Cargo.toml`), authored by **sungkue**, with all external contributions governed by [`CLA.md`](CLA.md).
- **Subprocess Boundary with Forma (`forma` / `tools/forma/forma.exe`)**:
  - `tools/forma/forma.exe` (Forma v0.4.4, licensed under `GPL-3.0-or-later`; see [`tools/forma/LICENSE`](tools/forma/LICENSE) and [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md)) is **not** committed or bundled in the open-source git repository, and FormFrame invokes it strictly as an isolated external CLI subprocess via standard I/O (`std::process::Command`). FormFrame does not statically or dynamically link Forma source code or libraries.
  - **Neither the git repository nor Commercial License distributions bundle `tools/forma/forma.exe`**, so commercial licensees receive a clean binary/source package with zero GPL-3.0 code bundled.
  - Users or commercial licensees who wish to invoke `op: "forma"` or `retopo` `mode: "voxel"` may optionally install Forma v0.4.4 separately (`cargo install --git https://github.com/wrong-nebula/forma --rev 2634f25098eb0bb8e44aa1da95f8e48b66496e2b --locked forma-cli`), place it at `tools/forma/forma.exe`, or configure `FORMFRAME_FORMA_BIN` / `PATH` under Forma's own `GPL-3.0-or-later` terms, or exclude Forma-dependent ops altogether.

---

## Prior Versions

FormFrame's license changed twice in its first public week. The license that applies to a given commit is the one in that commit's own `LICENSE` file:

| Published | License | Commits |
|---|---|---|
| 2026-12-07 – 2026-12-08 | MIT | `0253cd0` (initial v0.1.0 release) up to the commit before `c065f39`, including the `v0.2.0` tag (`3f0443c`) |
| 2026-12-08 – 2026-12-09 | GPL-3.0-or-later | `c065f39` up to the commit before `7a2d7ec` |
| 2026-12-09 onward | AGPL-3.0-or-later, or the FormFrame Commercial License | `7a2d7ec` and later |

This note does not narrow those earlier grants: copies of the commits and releases published under MIT or GPL-3.0-or-later may continue to be used under the license each was published with. Changes made from `7a2d7ec` onward are offered only under `AGPL-3.0-or-later` or a FormFrame Commercial License.

---

## Requesting a Commercial License

To inquire about commercial licensing or OEM/SaaS pricing, please email:

- **Email**: `skue1004@gmail.com`
- **Suggested Subject**: `[FormFrame Commercial License] <Company / Project Name>`

Please include:
1. **Deployment model**: SaaS / Cloud API, internal studio pipeline, or OEM / closed-source product redistribution.
2. **Scale**: Estimated number of seats, concurrent render/daemon instances, or monthly active users.
3. **Target platforms**: Windows, macOS, Linux, or source-code access.

---

## 한국어 요약 (Korean Summary)

- **듀얼 라이선스 구조**: FormFrame은 **GNU AGPL v3.0 이상 (`AGPL-3.0-or-later`)** 오픈소스 라이선스 또는 **상업용 라이선스** 중 하나를 선택해 이용할 수 있습니다.
- **생성 결과물 자유 사용 (인디 게임·상업 영상)**: FormFrame으로 생성한 결과물(3D 모델/GLB, 텍스처, 렌더링 이미지·영상, 모션·카메라 트랙)에는 AGPL이 적용되지 않으므로, 상업용 라이선스 없이도 비공개 상업용 게임(스팀·모바일·콘솔) 및 영상 제작에 자유롭게 사용할 수 있습니다.
- **로컬 CLI / 로컬 IPC 단독 호출**: 수정하지 않은 `formframe` 실행 파일을 로컬 환경에서 별도 CLI 서브프로세스나 로컬 JSON IPC로 단순 호출만 하는 경우(크레이트 링크·임베딩, 바이너리 동봉 재배포, 네트워크/SaaS 백엔드 제공 제외) 호출 측 스크립트·도구에는 AGPL-3.0이 전파되지 않습니다. 반면 라이브러리 링크·임베딩, 폐쇄형 제품 동봉 재배포, 네트워크/SaaS 백엔드 운영은 AGPL-3.0(제13조 포함) 또는 상업용 라이선스 대상입니다.
- **상업용 라이선스가 필요한 경우**:
  - 수정·운영 중인 FormFrame 데몬/바이너리를 서버 뒤에서 구동해 유료 SaaS, AI 영상/3D 생성 웹서비스, 클라우드 API를 제공하면서 소스코드를 AGPL-3.0 제13조에 따라 공개하지 않으려는 경우
  - 사내 비공개 파이프라인, 상용 게임/툴, OEM 제품 등에 소스 공개 의무 없이 임베딩·재배포하려는 경우
  - FormFrame Pro 등 상업용 확장 기능 또는 별도 기술 지원·계약이 필요한 경우
- **깔끔한 권리 구조 (GPL 분리)**: FormFrame 본체는 외부 Cargo 크레이트 의존성이 **0개**인 순수 Rust 코드베이스이며, 선택적 외부 도구인 Forma v0.4.4 (`GPL-3.0-or-later`, `cargo install --git https://github.com/wrong-nebula/forma --rev 2634f25098eb0bb8e44aa1da95f8e48b66496e2b --locked forma-cli`로 별도 설치 후 `PATH`, `FORMFRAME_FORMA_BIN`, 또는 `tools/forma/forma.exe`에 배치)는 별도 서브프로세스로만 호출됩니다. **오픈소스 git 저장소와 상업용 라이선스 배포판 모두에 `tools/forma/forma.exe`가 동봉되지 않으므로** GPL-3.0 코드 혼입 없이 단독 상업 라이선스 계약이 가능합니다.
- **이전 버전**: 2026-12-07 첫 공개(v0.1.0)부터 `v0.2.0` 태그(`3f0443c`)를 포함해 `c065f39` 직전 커밋까지는 MIT, `c065f39`부터 `7a2d7ec` 직전까지는 GPL-3.0-or-later로 공개되었습니다. 이 안내는 그때 부여된 권리를 줄이지 않으며, 그 커밋과 릴리스의 사본은 각각 공개 당시의 라이선스 조건으로 계속 이용할 수 있습니다. `7a2d7ec` 이후의 변경분은 AGPL-3.0-or-later 또는 상업용 라이선스로만 제공됩니다. 자세한 표는 위 [Prior Versions](#prior-versions)를 참고하세요.
- **문의처**: `skue1004@gmail.com` (메일 제목 예: `[FormFrame Commercial License] 회사명/서비스명`) — 배포 형태(SaaS/클라우드, 사내 파이프라인, 제품 임베딩) 및 사용 규모를 함께 보내주세요.
