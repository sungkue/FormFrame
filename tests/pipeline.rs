fn run(suite: &str) {
    let py = if cfg!(windows) { "python" } else { "python3" };
    let status = std::process::Command::new(py)
        // legacy fixtures assert the 0-VRAM CPU path and CPU-only metrics; default is now auto
        .env("FORMFRAME_RENDERER", "cpu")
        .args([
            "tests/verify.py",
            env!("CARGO_BIN_EXE_formframe"),
            "--suite",
            suite,
        ])
        .status()
        .expect("Python 3 is needed for the integration fixture");
    assert!(status.success());
}

#[test]
fn wave8_cues_camera_beats() {
    run("wave8_cues_camera_beats");
}

#[test]
fn core_pipeline() {
    run("core");
}

#[test]
fn material_winding_and_production_assets() {
    run("visibility");
}

#[test]
fn wave1_make_model_assemble_shot() {
    run("wave1");
}

#[test]
fn wave2_clip_edit_constraints() {
    run("wave2");
}

#[test]
fn wave3_pbr_shadows_post() {
    run("wave3");
}

#[test]
fn wave4_retopo_bake_morph() {
    run("wave4");
}

#[test]
fn wave5_quadruped_fidelity() {
    run("wave5");
}

#[test]
fn wave6_trails_accuracy() {
    run("wave6");
}

#[test]
fn wave7_async_parallel() {
    run("wave7_async_parallel");
}

#[test]
fn wave9_silhouette_fit() {
    run("wave9_silhouette_fit");
}

#[test]
fn local_lights_and_hdr_film() {
    run("phase1_lighting");
}

#[test]
fn wave10_calibrate_and_quad_silhouette() {
    run("wave10_calibrate_and_quad_silhouette");
}

#[test]
fn wave11_part_silhouette_and_ik() {
    run("wave11_part_silhouette_and_ik");
}

#[test]
fn wave12_skeleton_free_silhouette() {
    run("wave12_skeleton_free_silhouette");
}

#[test]
fn wave13_shot_pipeline() {
    run("wave13");
}

#[test]
fn wave14_parallel_concurrency() {
    run("wave14_parallel_concurrency");
}

#[test]
fn wave15_perf_and_scale() {
    run("wave15_perf_and_scale");
}

#[test]
fn wave16_vfx_and_cutscene_edit() {
    run("wave16_vfx_and_cutscene_edit");
}
