mod common;
use common::fixtures::build_action_gltf;
use common::json::Val;
use common::png::decode_stored_png_rgb;
use common::run_cli_checked;

use std::{fs, path::PathBuf};

// Builds a skinned dash + stomp + slash glTF character ("hips", "ankle.L", "hand.R")
// Sequence over [0.0 .. 1.0]s:
// - `hips`: pauses at x=-0.8 until t=0.40s, dashes rapidly to x=0.9 by t=0.80s
// - `ankle.L`: starts raised at world y=0.35, stomps & plants at world y=0.02 during t=0.20..0.34s, then lifts
// - `hand.R`: holds until t=0.42s, whips fast across [-0.5..+0.9] during t=0.42..0.65s

#[test]
fn vfx_smoke_ink_ghost_and_impact_determinism() {
    let dir = common::temp_dir(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test_vfx_triggers_and_readability")
            .join("primitives_determinism"),
    );
    build_action_gltf(&dir, "hero", [0.75, 0.45, 0.35, 1.0], 1.0);

    // 1. Soft-particle depth fade (`soft_depth: 0.5` vs `0.0`) on smoke intersecting floor/feet
    let render_smoke = |out_name: &str, soft: f64, threads: usize| -> Vec<u8> {
        let out = format!("{out_name}.png");
        run_cli_checked(
            &dir,
            Some(threads),
            &format!(
                r#"{{
                  "op": "shot",
                  "model": "hero.gltf",
                  "clip": "Action",
                  "frame": 8,
                  "width": 160,
                  "height": 120,
                  "quality": "high",
                  "floor": true,
                  "floor_y": 0.0,
                  "background": {{"top": [140, 160, 185], "bottom": [95, 110, 130]}},
                  "camera_keys": [{{"frame": 0, "pos": [-0.6, 1.0, 3.0], "target": [0.0, 0.7, 0.0]}}],
                  "vfx_particles": [{{
                    "kind": "smoke",
                    "pos": [-0.8, 0.12, 0.25],
                    "t0": 0.0,
                    "t1": 0.1,
                    "count": 12,
                    "life_s": 0.8,
                    "size": [0.22, 0.55],
                    "alpha_erosion": 0.75,
                    "soft_depth": {soft},
                    "opacity": 0.85,
                    "seed": 11
                  }}],
                  "passes": ["rgb"],
                  "output": "{out}"
                }}"#
            ),
        );
        fs::read(dir.join(out)).unwrap()
    };
    let s_soft_t1 = render_smoke("smoke_soft_t1", 0.5, 1);
    let s_soft_t4 = render_smoke("smoke_soft_t4", 0.5, 4);
    let s_hard_t1 = render_smoke("smoke_hard_t1", 0.0, 1);
    assert_eq!(s_soft_t1, s_soft_t4, "smoke 1 vs 4 threads must match");
    assert_ne!(
        s_soft_t1, s_hard_t1,
        "soft_depth must soften floor/geometry intersection vs hard clip"
    );

    // 2. Ink puff + ghost_trail + impact_frames (`impact_flash` & `shockwave_warp`) parity across 1 vs 4 threads
    let render_combo = |dir_name: &str, threads: usize| -> (Vec<u8>, Vec<u8>) {
        fs::create_dir_all(dir.join(dir_name)).unwrap();
        run_cli_checked(
            &dir,
            Some(threads),
            &format!(
                r#"{{
                  "op": "shot",
                  "model": "hero.gltf",
                  "clip": "Action",
                  "fps": 30,
                  "start_frame": 16,
                  "end_frame": 20,
                  "width": 160,
                  "height": 120,
                  "quality": "high",
                  "floor": false,
                  "background": {{"top": [165, 175, 195], "bottom": [110, 120, 140]}},
                  "camera_keys": [{{"frame": 0, "pos": [0.0, 1.0, 3.2], "target": [0.1, 0.9, 0.0]}}],
                  "vfx_particles": [{{
                    "kind": "ink_puff",
                    "attach": {{"actor": 0, "bone": "hand.R"}},
                    "t0": 0.45,
                    "t1": 0.60,
                    "count": 10,
                    "life_s": 0.65,
                    "alpha_erosion": 0.85,
                    "ink_edge": 0.65,
                    "soft_depth": 0.3,
                    "seed": 5
                  }}],
                  "ghost_trail": [{{
                    "actor": 0,
                    "t0": 0.40,
                    "t1": 0.85,
                    "step_frames": 2,
                    "count": 3,
                    "tint": [0.2, 0.7, 1.0],
                    "opacity": 0.65,
                    "rim_boost": 0.8
                  }}],
                  "impact_frames": [
                    {{"kind": "impact_flash", "mode": "invert", "t0": 0.60, "duration_frames": 1, "strength": 0.9}},
                    {{"kind": "shockwave_warp", "t0": 0.633, "duration_frames": 2, "center": [0.55, 0.45], "strength": 0.05, "radius_start": 0.05, "radius_end": 0.45, "ca": 0.5}}
                  ],
                  "passes": ["rgb"],
                  "format": "png_seq",
                  "output": "{dir_name}"
                }}"#
            ),
        );
        (
            fs::read(dir.join(dir_name).join("rgb_0018.png")).unwrap(),
            fs::read(dir.join(dir_name).join("rgb_0019.png")).unwrap(),
        )
    };
    let (flash_t1, wave_t1) = render_combo("combo_t1", 1);
    let (flash_t4, wave_t4) = render_combo("combo_t4", 4);
    assert_eq!(flash_t1, flash_t4, "impact_flash + ghost_trail parity");
    assert_eq!(wave_t1, wave_t4, "shockwave_warp + ink_puff parity");
    assert_ne!(flash_t1, wave_t1);
}

#[test]
fn motion_retiming_auto_syncs_event_triggers() {
    let dir = common::temp_dir(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test_vfx_triggers_and_readability")
            .join("trigger_retiming"),
    );
    build_action_gltf(&dir, "hero", [0.80, 0.45, 0.35, 1.0], 1.0);
    // Retimed 0.5x-speed version of the exact same clip (stomp 0.20s -> 0.40s, slash 0.42s -> 0.84s)
    build_action_gltf(&dir, "hero_slow", [0.80, 0.45, 0.35, 1.0], 2.0);

    let run_triggered_shot = |model: &str,
                              out_dir: &str,
                              end_frame: usize,
                              threads: usize|
     -> Val {
        fs::create_dir_all(dir.join(out_dir)).unwrap();
        run_cli_checked(
            &dir,
            Some(threads),
            &format!(
                r#"{{
                  "op": "shot",
                  "model": "{model}",
                  "clip": "Action",
                  "fps": 30,
                  "start_frame": 0,
                  "end_frame": {end_frame},
                  "width": 128,
                  "height": 96,
                  "quality": "balanced",
                  "hitstops": [{{"t": 0.50, "duration_s": 0.12}}],
                  "camera_keys": [{{"frame": 0, "pos": [0.0, 1.0, 3.2], "target": [0.0, 0.8, 0.0]}}],
                  "vfx_particles": [
                    {{
                      "kind": "ink_puff",
                      "count": 8,
                      "trigger": {{"kind": "on_contact", "bone": "ankle.L", "height": 0.05, "speed": 1.2}}
                    }},
                    {{
                      "kind": "sparks",
                      "attach": {{"actor": 0, "bone": "hand.R"}},
                      "count": 10,
                      "trigger": {{"kind": "on_hitstop"}}
                    }}
                  ],
                  "vfx_trails": [{{
                    "bone": "hand.R",
                    "tip_offset": [0, 0.2, 0.4],
                    "trigger": {{"kind": "bone_speed_above", "bone": "hand.R", "threshold": 2.0}}
                  }}],
                  "ghost_trail": [{{
                    "actor": 0,
                    "step_frames": 2,
                    "count": 3,
                    "trigger": {{"kind": "bone_speed_above", "bone": "hand.R", "threshold": 2.0}}
                  }}],
                  "impact_frames": [{{
                    "kind": "shockwave_warp",
                    "attach": {{"actor": 0, "bone": "hand.R"}},
                    "trigger": {{"kind": "on_hitstop"}}
                  }}],
                  "passes": ["rgb"],
                  "format": "png_seq",
                  "output": "{out_dir}"
                }}"#
            ),
        )
    };

    let res_fast = run_triggered_shot("hero.gltf", "fast_t1", 30, 1);
    let res_fast_t4 = run_triggered_shot("hero.gltf", "fast_t4", 30, 4);
    assert_eq!(
        fs::read(dir.join("fast_t1").join("rgb_0016.png")).unwrap(),
        fs::read(dir.join("fast_t4").join("rgb_0016.png")).unwrap()
    );
    assert_eq!(
        res_fast.get("result").get("vfx_triggers"),
        res_fast_t4.get("result").get("vfx_triggers")
    );

    // Exact same VFX trigger block applied to the 0.5x retimed model
    let res_slow = run_triggered_shot("hero_slow.gltf", "slow_t1", 60, 1);

    let first_fired = |reply: &Val, src: &str, kind: &str| -> usize {
        for tr in reply.get("result").get("vfx_triggers").as_arr() {
            if tr.get("source").as_str() == src && tr.get("kind").as_str() == kind {
                let fs = tr.get("fired_frames").as_arr();
                assert!(!fs.is_empty(), "{src} / {kind} did not fire: {tr:?}");
                return fs[0].as_f64() as usize;
            }
        }
        panic!("missing trigger record {src} / {kind}");
    };

    let contact_fast = first_fired(&res_fast, "vfx_particle", "on_contact");
    let contact_slow = first_fired(&res_slow, "vfx_particle", "on_contact");
    assert!(
        contact_slow >= contact_fast + 4,
        "retimed contact should fire ~2x later automatically: fast={contact_fast}, slow={contact_slow}"
    );

    let speed_fast = first_fired(&res_fast, "vfx_trail", "bone_speed_above");
    let speed_slow = first_fired(&res_slow, "vfx_trail", "bone_speed_above");
    assert!(
        speed_slow >= speed_fast + 8,
        "retimed bone_speed_above should shift automatically: fast={speed_fast}, slow={speed_slow}"
    );

    let hs_frame = first_fired(&res_fast, "vfx_particle", "on_hitstop");
    assert_eq!(hs_frame, 15, "0.50s hitstop @ 30fps fires at frame 15");
    let sw_frame = first_fired(&res_fast, "impact_frames", "on_hitstop");
    assert_eq!(sw_frame, 15);
}

#[test]
fn visual_readability_detects_low_contrast_occlusion_and_clipping_without_override() {
    let dir = common::temp_dir(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join("test_vfx_triggers_and_readability")
            .join("readability"),
    );
    // Dark charcoal character ([0.06, 0.06, 0.07]) on dark background ([14, 14, 18])
    build_action_gltf(&dir, "dark_hero", [0.06, 0.06, 0.07, 1.0], 1.0);

    // Camera angled so side/grazing faces show Fresnel rim_light separation cleanly
    let low_reply = run_cli_checked(
        &dir,
        Some(2),
        r#"{
          "op": "shot", "readability_report": true,
          "readability_thresholds": {"min_figure_ground_contrast": 0.28, "max_vfx_occlusion_ratio": 0.35, "max_highlight_clipping_pct": 5},
          "model": "dark_hero.gltf",
          "clip": "Action",
          "frame": 5,
          "width": 128,
          "height": 96,
          "quality": "high",
          "lighting": "dramatic",
          "exposure": 0.45,
          "floor": false,
          "background": {"top": [14, 14, 18], "bottom": [12, 12, 16]},
          "camera_keys": [{"frame": 0, "pos": [0.35, 1.25, 2.4], "target": [-0.8, 0.9, 0.0]}],
          "passes": ["rgb"],
          "output": "dark_low.png"
        }"#,
    );

    // a function of the request: reported in result only
    assert_eq!(
        low_reply.get("metrics").get("visual_readability"),
        &Val::Null
    );
    let vr_low = low_reply.get("result").get("visual_readability");
    assert_eq!(vr_low.get("status").as_str(), "warn");
    assert!(vr_low.get("figure_ground_contrast").as_f64() < 0.28);
    assert!(
        vr_low
            .get("warnings")
            .as_arr()
            .iter()
            .any(|w| w.as_str() == "low_figure_ground_contrast"),
        "expected low_figure_ground_contrast warning: {vr_low:?}"
    );
    // numbers only, no advice prose
    assert_eq!(vr_low.get("hints"), &Val::Null);

    // No Silent Override proof: rendered scene stays genuinely dark (mean RGB channel < 28)
    let (_, _, dark_px) = decode_stored_png_rgb(&dir.join("dark_low.png"));
    let mean_rgb: f64 = dark_px
        .iter()
        .map(|p| (p[0] as f64 + p[1] as f64 + p[2] as f64) / 3.0)
        .sum::<f64>()
        / dark_px.len().max(1) as f64;
    assert!(
        mean_rgb < 28.0,
        "sensor must never brighten/override dark render silently: mean_rgb={mean_rgb:.2}"
    );

    // Fixing dark-on-dark with rim_light separates hero silhouette cleanly
    let rim_reply = run_cli_checked(
        &dir,
        Some(2),
        r#"{
          "op": "shot", "readability_report": true,
          "model": "dark_hero.gltf",
          "clip": "Action",
          "frame": 5,
          "width": 128,
          "height": 96,
          "quality": "high",
          "lighting": "dramatic",
          "exposure": 0.85,
          "floor": false,
          "rim_light": {"strength": 4.5, "power": 1.6, "color": [1.8, 2.2, 3.0], "backlit": 0.0},
          "background": {"top": [14, 14, 18], "bottom": [12, 12, 16]},
          "camera_keys": [{"frame": 0, "pos": [0.35, 1.25, 2.4], "target": [-0.8, 0.9, 0.0]}],
          "passes": ["rgb"],
          "output": "dark_rim.png"
        }"#,
    );
    let fg_low = vr_low.get("figure_ground_contrast").as_f64();
    let vr_rim = rim_reply.get("result").get("visual_readability");
    // no readability_thresholds: numbers only, no verdict
    assert_eq!(vr_rim.get("status"), &Val::Null, "{vr_rim:?}");
    let fg_rim = vr_rim.get("figure_ground_contrast").as_f64();
    assert!(
        fg_rim > fg_low + 0.15,
        "rim_light + bright outline should boost contrast score: low={fg_low:.3}, rim={fg_rim:.3}"
    );

    // Heavy opaque VFX occlusion + high exposure clipping trigger corresponding warnings
    let occ_clip_reply = run_cli_checked(
        &dir,
        Some(2),
        r#"{
          "op": "shot", "readability_report": true,
          "readability_thresholds": {"min_figure_ground_contrast": 0.28, "max_vfx_occlusion_ratio": 0.35, "max_highlight_clipping_pct": 5},
          "renderer": "cpu",
          "model": "dark_hero.gltf",
          "clip": "Action",
          "frame": 5,
          "width": 128,
          "height": 96,
          "quality": "high",
          "exposure": 8.0,
          "floor": true,
          "background": {"top": [60, 70, 90], "bottom": [40, 50, 70]},
          "camera_keys": [{"frame": 0, "pos": [-0.8, 1.0, 2.6], "target": [-0.8, 0.9, 0.0]}],
          "vfx_particles": [{
            "kind": "smoke",
            "pos": [-0.8, 1.0, 0.6],
            "t0": 0.0,
            "t1": 0.05,
            "count": 20,
            "size": [1.6, 1.6],
            "color": [[1.0, 1.0, 1.0], [1.0, 1.0, 1.0]],
            "intensity": 6.0,
            "opacity": 1.0,
            "soft_depth": 0.0
          }],
          "passes": ["rgb"],
          "output": "occ_clip.png"
        }"#,
    );
    let vr_occ = occ_clip_reply.get("result").get("visual_readability");
    let warns: Vec<&str> = vr_occ
        .get("warnings")
        .as_arr()
        .iter()
        .map(|w| w.as_str())
        .collect();
    assert!(
        warns.contains(&"high_vfx_silhouette_occlusion"),
        "expected high_vfx_silhouette_occlusion warning: {vr_occ:?}"
    );
    assert!(
        warns.contains(&"hdr_highlight_clipping"),
        "expected hdr_highlight_clipping warning: {vr_occ:?}"
    );
}
