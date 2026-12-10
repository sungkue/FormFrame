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
- [ ] If CLI ops or options changed: `job.schema.json` and tests are updated; `docs/ai/CONTRACT.md` if a cross-cutting contract changed; the domain table in `AGENTS.md` and `docs/ARCHITECTURE.md` if an op was added

## Contributor License Agreement (CLA) — Required

- [ ] I have read and agree to the [Contributor License Agreement (CLA.md)](../CLA.md), and I grant the FormFrame maintainer the right to distribute and sublicense my contribution under both AGPL-3.0-or-later and commercial licenses.
