# mjcore

Native Rust interpreter for the procedural rules from [MarkovJunior](https://github.com/mxgmn/MarkovJunior/tree/42aaf24bcf54ae164fba49c0a59348297904a676), adapted from the MIT-licensed original by Maxim Gumin. Keep [LICENSE-MarkovJunior](../src/mjcore/LICENSE-MarkovJunior) with distributions. The FormFrame integration, including the image decoder adapted from FormFrame, follows the parent project license. No third-party Rust crates or CLR are required. Upstream models and art are not bundled. Check the attributions in the original repository for individual examples.

## Use

Build from this directory with `cargo build --release --offline --bins --examples`. Run `cargo test --offline` for local tests. The model runner uses the working directory as an asset root. For the original catalog, check out the commit above and change into that checkout. Point $bin at this crate's absolute target/release folder.

```powershell
"001`tGrowth`t16`t16`t1`t42`t100" | & "$bin/mjcore.exe"
& "$bin/examples/render.exe" ModernHouse 0 ./house.png
& "$bin/examples/render.exe" ModernHouse 0 ./house.vox
```

The batch CLI accepts tab-separated id, model stem, X, Y, Z, signed seed, step cap, optional raw output path or a dash, and optional animation bool. Use trusted inputs, a positive cap, and a new output path. Nonpositive limits request execution until termination subject to resource guards. Output is JSON Lines with raw grid hash, legend, dimensions, step count, termination indicators and timings. Check solver_failed and step_capped even on successful returns. Peak working set is process-wide on Windows. The example renderer selects the first catalog configuration for a name.

Library users can call `Program::load(xml, [x,y,z], &assets)`, then `run(seed, steps, false)` or `run_until` with a cooperative deadline. `run_frames` emits intermediate states and the final state via a callback. Rule execution supports one, all, prl, markov, sequence, map, path, convolution, convchain, overlapping and tiled WFC, observations, fields and search. The original desktop UI is outside this library.

## Limits

The XML parser accepts the model dialect and rejects DTDs. Model symbols use 32-bit masks. Grids are limited to 16,777,216 cells. WFC and search have additional work and memory limits. The search operator supports equal-size 2D rules and all-search requires explicit output colours. This restriction concerns the search operator only. ConvChain uses 2D windows of width 1 to 5. Repeated symbols use set union. Tie-breaking on incomplete WFC frames is deterministic here, unlike the unseeded upstream vote. Do not assume exact parity outside tested inputs. The interpreter is intended for trusted generation assets and does not provide a sandbox for untrusted XML.
