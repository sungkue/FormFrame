# Height-resolved fog in shot jobs

Start with `formframe tool template ground_mist --json`. Save the result as `mist.json` beside your model and replace `scene.glb` with its path. The example assumes a floor near Y = 0. Adjust the camera, `center` in XZ and vent endpoints for the model. Run `formframe shot mist.json`. For distance haze use `fog`. For a character wake add a collider to the layer as shown below.

Use `vfx_fluid_2d` for a low bank of fog, wind around a moving character, or smoke that stays near a floor. The same layer follows the actor clock and uses the existing vents, collision discs and optional external wind. For a rising plume with overhangs or independent flows above one another, use a 3D solver.

The parser selects four bands when every linear RGB component is at least 0.1 and neither wash_steps nor fibre_freq is present. Explicit volumetric takes precedence. Use true for dark smoke and false to keep a pale brush effect. Default dark ink keeps the sheet renderer. Rust callers constructing Fluid2dConfig directly should set volumetric explicitly.

Example field for a shot with moving actor 0

```json
{
  "vfx_fluid_2d": [{
    "volumetric": true,
    "color": [0.72, 0.85, 1.0],
    "vel_n": 48, "gas_n": 96, "size_m": 7,
    "settle_y": 0.12, "thin": 0.4, "erode": 0.035,
    "colliders": [{"actor": 0, "radius": 0.39}],
    "vents": [{"from": [-1,0.17,0], "to": [-1,0.17,0],
      "t0": 0, "t1": 2.1, "radius": 0.36, "dose": 6.1, "vel": [0.65,0.37]}]
  }]
}
```

Heights are metres relative to floor_y for settle_y and explicit vent height. Static endpoints are world coordinates. For a tall moving source specify height so its full range fits the fixed vertical basis. Follow a moving subject with follow_actor when it leaves the domain. The pressure field has finite extent and no influence outside the simulated window.

## GPU integration

Eligible auto or GPU shots use the existing render worker and OpenGL 4.3 storage buffers, with no external plug-in. The solver advances the horizontal velocity and the signed vertical momentum, three stream functions and four mass bands. The horizontal pressure projection uses a 16 by 16 coarse estimate and shared-memory tiles for up to three Jacobi iterations per dispatch. The two transport sweeps use a limited face flux with strain-dependent mixing. One readback per output frame transfers the band masses. Each row retains the range from its first nonempty column to its last. The renderer reconstructs the full field without quantizing nonempty values. It integrates the original four continuous density profiles along the view ray at all viewing angles, with opaque depth clipping, self-shadowing and diffuse return.

Use a velocity grid with 16 to 256 cells per side. A CPU-only request, a live external air callback, a noncacheable streaming simulation, insufficient GPU resources or an unsupported context selects the Rust CPU path. It uses MacCormack advection and supports checkpointed partial recomputation. A CPU render shades a height sheet. Full GPU and CPU bakes occupy separate cache entries and can differ in trajectory. A GPU result can be reused for an identical request. Changed inputs trigger a new GPU bake.

Check metrics.cache_events.fluid_compute for a completed compute bake. fluid_compute_fallback means compute could not run and CPU integration was used. fluid_hit indicates a cached result. result.renderer alone describes rendering and does not identify the solver. To diagnose a failed dispatch set FORMFRAME_COMPUTE_LOG on the server before startup.

For rapidly varying velocities or sources increase substeps to resolve the motion. The directional transport stencil has a hard bound of 32 gas cells per substep. The four-band approximation has no independent 3D pressure grid. Overturning flows, vertical collision surfaces and free liquid surfaces need other solvers.

Budget 16 bytes per retained gas cell in each stored GPU row span and 8 bytes of row metadata per row. An active frame also needs dense output and transient transfer buffers. The GPU simulation buffers use 88 bytes per velocity cell and 32 per gas cell plus input parameters. The host preserves the CPU working-memory allowance to support fallback. CPU snapshots use 24 bytes per gas cell for height-aware fog.

## Verification

Run `cargo test --lib fluid2d` and `cargo test --lib shot::mist`. Use `cargo test --release --lib measure_height_flow -- --ignored --nocapture` for the paired step benchmark. Compare the same 6 cm displacement at 1.5 and 2.5 m against the same grid with additional pressure iterations. These comparisons measure numerical sensitivity. For runtime shots check result.renderer, result.cost.fluid_2d.sim_s, steps, and metrics.cache_events before interpreting timings. Keep cold misses separate from cache hits.

On an OpenGL 4.3 host, run `cargo test --lib compute_bake_holds -- --ignored --nocapture` to verify a real GPU bake on an odd grid, a frozen frame, a moving window and partial replay.
