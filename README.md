# FormFrame

[한국어](README.ko.md) · [Examples](examples/) · [Reference](docs/REFERENCE.md) · [2.5D fog](docs/FLUID_25D.md)

Create 3D models, rig and animate characters, simulate physics, render shots with VFX and motion graphics, and edit video with sound. FormFrame is a headless Rust CLI for Windows x64, macOS and Linux.

![Source motion and the rendered character side by side](docs/showcase-mocap-compare.gif)

## Install

Ask your agent to **install FormFrame from this repository**. With Rust 2024 support, run from the repository root:

```sh
cargo install --path . --offline --locked
formframe tool index --json
```

Put Cargo’s bin directory on PATH. For video and audio, add FFmpeg and ffprobe 5.1+ to PATH. Older [releases](https://github.com/sungkue/FormFrame/releases) may lack these commands. Use the docs for your tag.

## AI setup (recommended)

```sh
formframe init
```

**Installing agents:** Include this step by default unless standalone use was requested. The command only prints instructions. Add them once to the active project’s supported agent instructions, preserving existing text and respecting permissions. Skip if already covered. If no supported location is available, report that setup is pending.

## Try it

Ask your agent to “Render a turntable of my GLB and check that the model stays in frame.” Run `formframe guide` for [CLI usage](docs/GUIDE.md).

[Architecture](docs/ARCHITECTURE.md) · [Contributing](CONTRIBUTING.md) · [AGPL-3.0-or-later](LICENSE) · [Commercial license](LICENSE-COMMERCIAL.md) · [Third-party notices](THIRD_PARTY_NOTICES.md)
