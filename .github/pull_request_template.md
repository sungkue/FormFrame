## Summary

<!-- Briefly describe what this PR changes and why. -->

## Related Issue

<!-- Fixes #... (if applicable) -->

## Verification Checklist

- [ ] `cargo fmt --all -- --check` passes
- [ ] `cargo test --offline --release` passes
- [ ] `cargo build --release --offline` succeeds
- [ ] `Cargo.toml` keeps **zero external Cargo crates**
- [ ] All submitted code is clean-room original work (no copied/ported GPL/AGPL or other third-party source code)
- [ ] `cargo clippy --all-targets --offline` passes
- [ ] CLI changes are made in `src/spec/`, with `job.schema.json` and the op tables regenerated (see [CONTRIBUTING.md](../CONTRIBUTING.md)) and tests for shared contracts.

## Contributor License Agreement (CLA) — Required

- [ ] I have read and agree to the [Contributor License Agreement (CLA.md)](../CLA.md), and I grant the FormFrame maintainer the right to distribute and sublicense my contribution under both AGPL-3.0-or-later and commercial licenses.
