# Third-Party Notices

FormFrame itself is written in pure Rust with zero external Cargo crate dependencies and is dual-licensed under the [GNU Affero General Public License v3.0 or later (`AGPL-3.0-or-later`)](LICENSE) and a [Commercial License](LICENSE-COMMERCIAL.md). Generated outputs (3D meshes/GLB, baked textures, rendered images/videos, motion & camera tracks) are not covered by AGPL-3.0 (see [`LICENSE-COMMERCIAL.md`](LICENSE-COMMERCIAL.md)), and external contributions are governed by [`CLA.md`](CLA.md).

## External Runtime Tools (User-Installed on `PATH`)

- **FFmpeg / FFprobe** (`ffmpeg`, `ffprobe`): Used as external CLI subprocesses for video/audio encoding, decoding, and multi-shot cutscene editing (`edit`). Not bundled in this repository.
- **Instant Meshes** (optional, `retopo` `mode: "instant_meshes"`): Optional external executable if explicitly installed by the user at `tools/instant_meshes/Instant Meshes.exe`. Not bundled in this repository.

## make-model

The stage 1 implementation in `src/modeler/` is original Rust with no external crates and no GPL or MPL source code. If Manifold (Apache-2.0) is ported for future boolean operations, its copyright, license and applicable NOTICE attribution must accompany that code.
