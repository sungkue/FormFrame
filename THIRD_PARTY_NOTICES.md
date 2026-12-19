# Third-Party Notices

FormFrame is written in pure Rust with **zero external `crates.io` dependencies** (the `mjcore` interpreter is compiled as a source module, enabling 100% `--offline` builds) and is dual-licensed under the [GNU Affero General Public License v3.0 or later (`AGPL-3.0-or-later`)](LICENSE) and a [Commercial License](LICENSE-COMMERCIAL.md). Generated outputs (3D meshes/GLB, baked textures, rendered images/videos, motion & camera tracks) are not covered by AGPL-3.0 (see [`LICENSE-COMMERCIAL.md`](LICENSE-COMMERCIAL.md)), and external contributions are governed by [`CLA.md`](CLA.md).

## Subprocess Isolation Boundary & External Runtime Tools (Not Bundled)

Optional external tools are invoked strictly as isolated, user-installed OS subprocesses. The repository includes worker source and setup scripts. External runtimes remain under their own licenses and run outside the `formframe` and `ff-path` binaries.

- **FFmpeg / FFprobe** (`ffmpeg`, `ffprobe`): Used as external CLI subprocesses for video/audio encoding, decoding, and multi-shot cutscene editing (`edit`), discovered on `PATH` or via `FORMFRAME_FFMPEG` and `FORMFRAME_FFPROBE`.
- **Instant Meshes** (optional, `retopo` `mode: "instant_meshes"`): Optional external executable if explicitly installed by the user via `tool_path`, `FORMFRAME_INSTANT_MESHES` or at `<root>/tools/instant_meshes/Instant Meshes.exe` (Windows) / `tools/instant_meshes/Instant Meshes` (macOS/Linux).
- **NeDO** (optional CUDA cloth worker, `shot` `cloth_sway` / `clip-edit` `bake_physics`): Optional external Python/CUDA worker located via `FORMFRAME_NEDO_HOME` or `~/.formframe/nedo-home.txt`.
- **Photoreal Path Runtime (`pathtrace/`)** (optional OptiX/Metal worker, `--photoreal on`): Optional external path-tracing runtime located via `FORMFRAME_PATH_DIR` or adjacent to the CLI executable (fed by the in-tree `ff-path` exporter binary).

The legacy `src/forma.rs`, `op: "forma"`, and bundled GPL-3.0 binary `tools/forma/forma.exe` have been completely removed and replaced by FormFrame's built-in pure-Rust procedural modeler (`op: "make-model"` in `src/modeler/`).

## In-Tree Procedural Rules & Surface Assets

- **`mjcore` (in-tree module, `src/mjcore/`, `AGPL-3.0-or-later`)**: Zero-dependency procedural spatial-rule engine (`layout: "rules"`) adapted from MIT-licensed **MarkovJunior** (Copyright (c) 2022 Maxim Gumin). Full MIT license text is retained in [`src/mjcore/LICENSE-MarkovJunior`](src/mjcore/LICENSE-MarkovJunior).
- **Embedded Surface Maps & Foliage Profiles (`src/modeler/surfaces/SOURCES.md`)**:
  - **Poly Haven (CC0)**: `dark_wood`, `concrete_wall_007`, `grey_roof_tiles`, `metal_plate_02`, `japanese_cedar_bark` (including resampled `cedar_height.raw`), `white_plaster_02`, and `rock_boulder_cracked`.
  - **Eli Willard / Iowa Forestry Media Library (CC-BY 4.0)**: Leaf blade silhouette profiles derived from *Quercus robur* (`Scan01_Back`) and *Celtis occidentalis* (`front_01`). Retain the attribution in [`src/modeler/surfaces/SOURCES.md`](src/modeler/surfaces/SOURCES.md) when redistributing the profiles or generated foliage.

## make-model

The procedural modeling implementation in `src/modeler/` (built-in generators: `tree`, `grass`, `car`, `house`, `korean_house`, `rock`, `street`) is original Rust with no external `crates.io` crates and no GPL or MPL source code. If Manifold (Apache-2.0) is ported for future boolean operations, its copyright, license and applicable NOTICE attribution must accompany that code.
