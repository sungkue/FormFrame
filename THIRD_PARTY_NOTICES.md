# Third-Party Notices

FormFrame itself is written in pure Rust with zero external Cargo crate dependencies and is dual-licensed under the [GNU Affero General Public License v3.0 or later (`AGPL-3.0-or-later`)](LICENSE) and a [Commercial License](LICENSE-COMMERCIAL.md). Generated outputs (3D meshes/GLB, baked textures, rendered images/videos, motion & camera tracks) are not covered by AGPL-3.0 (see [`LICENSE-COMMERCIAL.md`](LICENSE-COMMERCIAL.md)), and external contributions are governed by [`CLA.md`](CLA.md).

## Optional External Executables (Not Bundled in Git)

### Forma CLI (`forma` / `tools/forma/forma.exe`)
- **Project**: Forma v0.4.4 (`forma-cli`)
- **Upstream Source**: https://github.com/wrong-nebula/forma/tree/2634f25098eb0bb8e44aa1da95f8e48b66496e2b
- **License**: GNU General Public License v3.0 or later (`GPL-3.0-or-later`) — reference copy in [`tools/forma/LICENSE`](tools/forma/LICENSE)
- **Distribution & Installation**: `tools/forma/forma.exe` is **not** committed or bundled in this git repository (nor in commercial distributions). Users who want `op: "forma"` or `retopo` `mode: "voxel"` install Forma v0.4.4 separately via `cargo install --git https://github.com/wrong-nebula/forma --rev 2634f25098eb0bb8e44aa1da95f8e48b66496e2b --locked forma-cli`, place the binary at `tools/forma/forma.exe` (or `tools/forma/forma`), or configure `FORMFRAME_FORMA_BIN` / `PATH`.
- **Integration Boundary**: FormFrame invokes Forma exclusively as a separate standalone CLI subprocess via standard I/O (`std::process::Command`). FormFrame does not link statically or dynamically against Forma source code or libraries.
- **Commercial Distributions**: Commercial License distributions of FormFrame contain zero GPL-3.0 code or binaries. Commercial licensees who wish to use `op: "forma"` or `retopo` `mode: "voxel"` may optionally install Forma separately (placed at `tools/forma/forma.exe` or configured via `FORMFRAME_FORMA_BIN` / `PATH`) under Forma's own `GPL-3.0-or-later` license.

## External Runtime Tools (User-Installed on `PATH`)

- **FFmpeg / FFprobe** (`ffmpeg`, `ffprobe`): Used as external CLI subprocesses for video/audio encoding, decoding, and multi-shot cutscene editing (`edit`). Not bundled in this repository.
- **Instant Meshes** (optional, `retopo` `mode: "instant_meshes"`): Optional external executable if explicitly installed by the user at `tools/instant_meshes/Instant Meshes.exe`. Not bundled in this repository.
