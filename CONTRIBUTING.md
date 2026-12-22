# Contributing to FormFrame

Thank you for your interest in contributing to FormFrame!

## Core Engineering Principles

1. **Zero external `crates.io` crates**: Keep `Cargo.toml` free of external `crates.io` dependencies (`std`, minimal OS FFI for Win32 / macOS CoreText·CoreGraphics / POSIX libc, and the in-tree module `mjcore` only). Small binary size, instant offline builds, and zero supply-chain drift are core features.
2. **Auto GPU-first with deterministic CPU fallback**: Default `--renderer auto` probes zero-crate dynamic OpenGL 3.3+ (`WGL` on Windows, `EGL` on Linux) first and falls back cleanly to CPU without error; explicit `--renderer cpu` uses 0 bytes VRAM and provides bit-deterministic rendering. New features must preserve CPU fallback parity except explicitly GPU-only features (such as `custom_shader`).
3. **JSON-first & Schema-verified**: Every operation and option is defined once in `src/spec/`, the single place for a field's range, default and meaning. `job.schema.json` (exposed via `formframe tool describe --json`) is generated from it. Use `formframe tool describe --op shot --fields camera.pos,fps --json` to verify units and types.
4. **Atomic outputs**: Never silently overwrite existing output files; fail cleanly or require a new path / batch `version`.
5. **Clean-room original code (no copied third-party source)**: Because FormFrame supports dual-licensing (and potential future game-engine runtime licensing), all code must be original clean-room Rust written from mathematical principles and algorithms—never copied or directly ported from external GPL/AGPL/LGPL or proprietary codebases.

## Development & Verification

Prerequisites (Windows x64, macOS, or Linux):
- Rust toolchain (Edition 2024)
- Python 3 (for test fixtures in `tests/`)
- `ffmpeg` and `ffprobe` (5.1+) on `PATH`

Run the full check suite before opening a PR:

```powershell
cargo fmt --all -- --check
cargo clippy --all-targets --offline -- -D warnings
cargo test --offline --release
cargo build --release --offline
```

If you add or modify CLI operations or options:
1. Edit the definition in `src/spec/`. Do not edit `job.schema.json` or the generated op tables by hand. Regenerate them with

   ```powershell
   cargo test --offline --release --test p1_doc_drift_gate -- --ignored
   ```

   This updates `job.schema.json`, `AGENTS.md`, `docs/REFERENCE.md` and `docs/ARCHITECTURE.md`. Update `docs/REFERENCE.ko.md` by hand.
2. Add or update tests in `tests/` (note cross-platform CI compatibility in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md))
3. Cover changes to shared contracts with tests. When adding an op, follow [Where to make a change](docs/ARCHITECTURE.md#4-where-to-make-a-change) and check its row in the goal table of `AGENTS.md`. The sync adds the op name to an existing row but does not create a missing row

## Contributor License Agreement (CLA)

FormFrame is dual-licensed under the **GNU Affero General Public License v3.0 or later (`AGPL-3.0-or-later`)** ([`LICENSE`](LICENSE)) and a **Commercial License** ([`LICENSE-COMMERCIAL.md`](LICENSE-COMMERCIAL.md)).

To preserve the maintainer's ability to distribute FormFrame under both licenses, **all external contributors must agree to [`CLA.md`](CLA.md)** before a Pull Request can be merged:

1. Read [`CLA.md`](CLA.md) (you retain copyright to your contribution while granting the maintainer perpetual, non-exclusive rights to distribute and sublicense it under both `AGPL-3.0-or-later` and commercial license terms).
2. Confirm your agreement by checking the CLA checkbox in [`.github/pull_request_template.md`](.github/pull_request_template.md) when submitting your Pull Request.
3. For corporate/entity CLA inquiries or questions, contact `skue1004@gmail.com`.
