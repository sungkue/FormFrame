# Third-Party Notices

FormFrame itself is written in pure Rust with zero external Cargo crate dependencies and is dual-licensed under the [GNU Affero General Public License v3.0 or later (`AGPL-3.0-or-later`)](LICENSE) and a [Commercial License](LICENSE-COMMERCIAL.md). Generated outputs (3D meshes/GLB, baked textures, rendered images/videos, motion & camera tracks) are not covered by AGPL-3.0 (see [`LICENSE-COMMERCIAL.md`](LICENSE-COMMERCIAL.md)), and external contributions are governed by [`CLA.md`](CLA.md).

## Bundled External Executables

### Forma CLI (`tools/forma/forma.exe`)
- **Project**: Forma v0.4.4 (`forma-cli`)
- **Upstream Source**: https://github.com/wrong-nebula/forma/tree/2634f25098eb0bb8e44aa1da95f8e48b66496e2b
- **License**: GNU General Public License v3.0 or later (`GPL-3.0-or-later`) — full text in [`tools/forma/LICENSE`](tools/forma/LICENSE)
- **Integration Boundary**: FormFrame invokes `tools/forma/forma.exe` exclusively as a separate standalone CLI subprocess via standard I/O (`std::process::Command`). FormFrame does not link statically or dynamically against Forma source code or libraries.
- **Commercial Distributions**: Commercial License distributions of FormFrame exclude `tools/forma/forma.exe` so commercial licensees receive a clean package with zero GPL-3.0 code bundled. Commercial licensees who wish to use `op: "forma"` or `retopo` `mode: "voxel"` may optionally install Forma separately via `FORMFRAME_FORMA_BIN` or `PATH` under Forma's own `GPL-3.0-or-later` license.

## External Runtime Tools (User-Installed on `PATH`)

- **FFmpeg / FFprobe** (`ffmpeg`, `ffprobe`): Used as external CLI subprocesses for video/audio encoding, decoding, and multi-shot cutscene editing (`edit`). Not bundled in this repository.
- **Instant Meshes** (optional, `retopo` `mode: "instant_meshes"`): Optional external executable if explicitly installed by the user at `tools/instant_meshes/Instant Meshes.exe`. Not bundled in this repository.
