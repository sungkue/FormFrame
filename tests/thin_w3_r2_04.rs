#![allow(clippy::manual_is_multiple_of)]
//! R2-04 look data: old look presets keep today's values and each `_v2` names the look it corrects, tagged
//! colours read the same as the bare form, set-dressing material presets render, `erosion_noise` bakes
//! a dissolve image from UV0, and `material_overrides[].actor` scopes a rule to one shot actor.
mod common;

use common::{TempDir, json::Val, json::parse_json, png::decode_stored_png_rgb, run_cli};
use std::{fs, path::Path};

/// `defaults` and `shot_defaults` of every look preset as shipped before `_v2` (frozen copy).
const OLD_LOOKS: &str = r##"{"studio_pbr":{"defaults":{"quality":"high","lighting":"studio","shading":"smooth","tonemap":true,"tonemap_mode":"aces","shadows":true,"contact_shadows":true,"ssao":true,"ao_strength":1.0,"exposure":1.0,"bloom":false,"floor":true}},"cinematic_agx":{"defaults":{"quality":"high","lighting":"dramatic","shading":"smooth","tonemap":true,"tonemap_mode":"agx","shadows":true,"contact_shadows":true,"ssao":true,"ao_strength":1.2,"ssr":0.55,"ssgi":0.45,"exposure":1.05,"bloom":{"threshold":1.1,"intensity":0.16,"radius":6},"vignette":{"strength":0.22,"radius":0.62,"softness":0.45},"floor":false}},"night_interior":{"defaults":{"quality":"high","lighting":"dramatic","shading":"smooth","tonemap":true,"tonemap_mode":"agx","shadows":true,"contact_shadows":true,"ssao":true,"ao_strength":1.4,"ssr":0.65,"ssgi":0.5,"exposure":1.0,"bloom":{"threshold":1.0,"intensity":0.22,"radius":8},"vignette":{"strength":0.35,"radius":0.58,"softness":0.45},"grain":{"strength":0.015,"size":1.0},"floor":false},"shot_defaults":{"light_keys":[{"frame":0,"ambient":[0.06,0.07,0.09],"key_intensity":0.35}]}},"daylight_exterior":{"defaults":{"quality":"high","lighting":"studio","shading":"smooth","tonemap":true,"tonemap_mode":"agx","shadows":true,"contact_shadows":true,"ssao":true,"ao_strength":0.9,"ssgi":0.35,"exposure":1.05,"bloom":{"threshold":1.4,"intensity":0.1,"radius":5},"floor":false},"shot_defaults":{"light_keys":[{"frame":0,"key_color":[1.0,0.97,0.92],"key_intensity":1.8}]}},"clay_turntable":{"defaults":{"quality":"balanced","appearance":"clay","lighting":"studio","shading":"smooth","tonemap":true,"tonemap_mode":"aces","shadows":true,"ssao":true,"ao_strength":1.1,"bloom":false,"floor":true}},"preview_fast":{"defaults":{"quality":"fast","ssaa":1,"shadows":false,"ssao":false,"ssr":false,"ssgi":false,"bloom":false,"tonemap":true,"tonemap_mode":"aces"}},"ink_wash_drama":{"defaults":{"quality":"high","lighting":"dramatic","shading":"smooth","tonemap":true,"tonemap_mode":"agx","shadows":true,"contact_shadows":true,"ssao":true,"ao_strength":1.2,"exposure":1.05,"ink_wash":{"bands":4,"bleed":0.4,"paper_warmth":0.16},"sss_wrap":{"strength":0.32},"outline":{"mode":"ink","width_px":2.4,"light_taper":0.55,"dry_brush":0.45,"ink_noise":0.38,"color":[14.0,14.0,18.0]},"aerial_fog":{"near_start":4.0,"mid_dist":16.0,"far_end":52.0,"near_color":[238.0,224.0,198.0],"mid_color":[166.0,174.0,182.0],"far_color":[132.0,142.0,152.0],"density":1.4,"desaturate_mid":0.35,"desaturate_far":0.8},"bloom":false,"floor":false}},"stylized_cel":{"defaults":{"quality":"high","lighting":"studio","shading":"smooth","tonemap":true,"tonemap_mode":"aces","shadows":true,"contact_shadows":true,"ssao":false,"exposure":1.05,"cel_ramp":{"bands":3,"softness":0.06,"shadow_tint":[0.44,0.48,0.68]},"rim_light":{"strength":0.55,"power":3.5,"color":[1.0,0.96,0.88]},"sss_wrap":{"strength":0.25},"outline":{"mode":"cel","width_px":1.5,"light_taper":0.3,"color":[12.0,14.0,22.0]},"bloom":{"threshold":1.2,"intensity":0.14,"radius":5},"floor":true}},"dark_fantasy_rim":{"defaults":{"quality":"high","lighting":"dramatic","shading":"smooth","tonemap":true,"tonemap_mode":"agx","shadows":true,"contact_shadows":true,"ssao":true,"ao_strength":1.35,"exposure":1.0,"rim_light":{"strength":1.6,"power":2.6,"color":[0.65,0.85,1.35],"backlit":0.65},"sss_wrap":{"strength":0.22},"aerial_fog":{"near_start":3.5,"mid_dist":15.0,"far_end":48.0,"near_color":[42.0,46.0,58.0],"mid_color":[64.0,76.0,98.0],"far_color":[92.0,112.0,142.0],"density":1.8,"desaturate_mid":0.45,"desaturate_far":0.8},"god_rays":{"intensity":0.55,"decay":0.94,"density":0.9,"samples":32,"threshold":0.2,"color":[190.0,215.0,255.0]},"vignette":{"strength":0.32,"radius":0.6,"softness":0.45},"floor":false}},"modeling_catchlight":{"defaults":{"quality":"high","lighting":"dramatic","shading":"smooth","tonemap":true,"tonemap_mode":"agx","shadows":true,"contact_shadows":true,"ssao":true,"ao_strength":1.15,"exposure":1.15,"floor":false,"background":[12.0,14.0,18.0],"rim_light":{"strength":1.85,"power":4.5,"color":[0.95,0.98,1.05],"backlit":0.78},"bloom":{"threshold":0.95,"intensity":0.18,"radius":4}},"shot_defaults":{"light_keys":[{"frame":0,"ambient":[0.04,0.045,0.055],"key_dir":[-0.94,0.22,-0.26],"key_color":[0.96,0.98,1.0],"key_intensity":2.4,"fill_dir":[0.94,0.18,-0.28],"fill_color":[1.0,0.96,0.91],"fill_intensity":2.1,"rim_dir":[0.0,0.92,-0.4],"rim_color":[0.94,0.97,1.0],"rim_intensity":2.4}],"material_overrides":[{"match":"*","metallic":0.62,"roughness":0.19,"color":[0.22,0.24,0.28],"_preset_default":true}]}},"cine_golden_hour":{"defaults":{"quality":"high","ssaa":1,"lighting":"dramatic","shading":"smooth","tonemap":true,"tonemap_mode":"hable","shadows":true,"contact_shadows":true,"ssao":true,"ao_strength":1.15,"ssr":0.35,"ssgi":0.4,"exposure":1.0,"chromatic_aberration":1.5,"bloom":{"threshold":1.15,"intensity":0.14,"radius":6},"vignette":{"strength":0.18,"radius":0.62,"softness":0.45},"grain":{"strength":0.045,"size":1.35},"lens":{"motion_blur":{"shutter":1.0,"samples":16,"max_px":48.0},"halation":0.085,"distortion":0.035,"anamorphic_streaks":0.085,"anamorphic_ghosts":0.014,"dof_anamorphic":0.6,"edge_blur":3.5,"grade":{"split_tone":true,"warm_highlights":[1.045,1.0,0.91],"cool_shadows":[0.9,0.985,1.1],"shadow_strength":0.65,"black_lift":0.01,"contrast":0.5,"saturation":1.1}},"floor":false},"shot_defaults":{"light_keys":[{"frame":0,"ambient":[0.11,0.13,0.17],"key_dir":[-0.65,0.24,-0.72],"key_color":[1.0,0.84,0.64],"key_intensity":2.2}]}},"cine_anamorphic":{"defaults":{"quality":"high","ssaa":1,"lighting":"dramatic","shading":"smooth","tonemap":true,"tonemap_mode":"hable","shadows":true,"contact_shadows":true,"ssao":true,"ao_strength":1.2,"ssr":0.5,"ssgi":0.4,"exposure":1.0,"chromatic_aberration":1.8,"bloom":{"threshold":1.05,"intensity":0.16,"radius":6},"vignette":{"strength":0.2,"radius":0.6,"softness":0.45},"grain":{"strength":0.04,"size":1.25},"lens":{"motion_blur":{"shutter":1.0,"samples":16,"max_px":56.0},"halation":0.095,"distortion":0.045,"anamorphic_streaks":0.14,"anamorphic_ghosts":0.024,"dof_anamorphic":0.58,"edge_blur":4.5,"grade":{"split_tone":true,"warm_highlights":[1.03,1.0,0.94],"cool_shadows":[0.89,0.97,1.1],"shadow_strength":0.6,"black_lift":0.009,"contrast":0.45,"saturation":1.08}},"floor":false}},"cine_storm":{"defaults":{"quality":"high","ssaa":1,"lighting":"dramatic","shading":"smooth","tonemap":true,"tonemap_mode":"agx","shadows":true,"contact_shadows":true,"ssao":true,"ao_strength":1.35,"ssr":0.6,"ssgi":0.45,"exposure":0.95,"chromatic_aberration":1.2,"bloom":{"threshold":1.15,"intensity":0.15,"radius":7},"vignette":{"strength":0.26,"radius":0.58,"softness":0.48},"grain":{"strength":0.055,"size":1.4},"lens":{"motion_blur":{"shutter":1.25,"samples":16,"max_px":64.0},"halation":0.06,"distortion":0.03,"anamorphic_streaks":0.07,"anamorphic_ghosts":0.012,"dof_anamorphic":0.65,"edge_blur":3.5,"grade":{"split_tone":true,"warm_highlights":[1.01,1.0,0.96],"cool_shadows":[0.84,0.94,1.12],"shadow_strength":0.72,"black_lift":0.012,"contrast":0.52,"saturation":0.96}},"floor":false},"shot_defaults":{"aerial_fog":{"near_start":5.0,"mid_dist":22.0,"far_end":75.0,"near_color":[138.0,152.0,174.0],"mid_color":[102.0,118.0,144.0],"far_color":[76.0,92.0,118.0],"density":1.5,"desaturate_mid":0.4,"desaturate_far":0.75}}},"cine_epic_exterior":{"defaults":{"quality":"high","ssaa":1,"lighting":"dramatic","shading":"smooth","tonemap":true,"tonemap_mode":"hable","shadows":true,"contact_shadows":true,"ssao":true,"ao_strength":1.15,"ssr":0.35,"ssgi":0.4,"exposure":1.0,"chromatic_aberration":1.4,"atmosphere":{"sun_elevation_deg":13.0,"sun_azimuth_deg":-145.0,"haze_density":0.00036,"height_fog_density":0.0006,"height_fog_falloff":0.03,"height_fog_base_y":0.0,"volumetric_scatter":0.55,"clouds":{"coverage":0.52,"erosion":0.4,"alto":0.35,"cirrus":0.25,"storm":0.15,"shadow_strength":0.45,"seed":1.7,"speed":0.0}},"god_rays":{"intensity":0.5,"decay":0.955,"density":0.85,"samples":36,"threshold":0.8,"color":[255.0,224.0,178.0]},"bloom":{"threshold":1.15,"intensity":0.14,"radius":6},"vignette":{"strength":0.18,"radius":0.62,"softness":0.45},"grain":{"strength":0.045,"size":1.35},"lens":{"motion_blur":{"shutter":1.0,"samples":16,"max_px":48.0},"halation":0.085,"distortion":0.035,"anamorphic_streaks":0.085,"anamorphic_ghosts":0.014,"dof_anamorphic":0.6,"edge_blur":3.5,"grade":{"split_tone":true,"warm_highlights":[1.045,1.0,0.91],"cool_shadows":[0.9,0.985,1.1],"shadow_strength":0.65,"black_lift":0.01,"contrast":0.5,"saturation":1.1}},"floor":false}}}"##;
const V2: [&str; 9] = [
    "cinematic_agx",
    "night_interior",
    "daylight_exterior",
    "ink_wash_drama",
    "dark_fantasy_rim",
    "cine_golden_hour",
    "cine_anamorphic",
    "cine_storm",
    "cine_epic_exterior",
];

fn cli_json(args: &[&str]) -> Val {
    let out = run_cli(args, None, None);
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(out.status.success(), "{args:?}: {text}");
    parse_json(&text)
}

/// (succeeded, stdout) of one submitted job.
fn submit(job: &str) -> (bool, String) {
    let out = run_cli(&["submit", "--standalone", "--json", "-"], Some(job), None);
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
    )
}

fn p(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// A 1 x 1 m card in the XY plane (x -0.5..0.5, y 0..1), material "Card", UV0 = (x + 0.5, y) when `uv`.
fn write_card(path: &Path, uv: bool) {
    let pos: [[f32; 3]; 4] = [[-0.5, 0., 0.], [0.5, 0., 0.], [0.5, 1., 0.], [-0.5, 1., 0.]];
    let mut bin: Vec<u8> = pos.iter().flatten().flat_map(|f| f.to_le_bytes()).collect();
    bin.extend(
        [[0f32, 0., 1.]; 4]
            .iter()
            .flatten()
            .flat_map(|f| f.to_le_bytes()),
    );
    let uv_off = bin.len();
    if uv {
        bin.extend(
            [0f32, 0., 1., 0., 1., 1., 0., 1.]
                .iter()
                .flat_map(|f| f.to_le_bytes()),
        );
    }
    let idx_off = bin.len();
    bin.extend([0u16, 1, 2, 0, 2, 3].iter().flat_map(|i| i.to_le_bytes()));
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    let (uv_attr, uv_view, uv_acc, idx) = if uv {
        (
            r#","TEXCOORD_0":2"#.to_owned(),
            format!(r#",{{"buffer":0,"byteOffset":{uv_off},"byteLength":32}}"#),
            r#",{"bufferView":2,"componentType":5126,"count":4,"type":"VEC2"}"#,
            3,
        )
    } else {
        (String::new(), String::new(), "", 2)
    };
    let doc = format!(
        r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0]}}],"nodes":[{{"mesh":0,"name":"Card"}}],"meshes":[{{"primitives":[{{"attributes":{{"POSITION":0,"NORMAL":1{uv_attr}}},"indices":{idx},"material":0}}]}}],"materials":[{{"name":"Card","doubleSided":true,"pbrMetallicRoughness":{{"baseColorFactor":[0.05,0.05,0.05,1],"metallicFactor":0,"roughnessFactor":0.9}}}}],"buffers":[{{"byteLength":{}}}],"bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":48}},{{"buffer":0,"byteOffset":48,"byteLength":48}}{uv_view},{{"buffer":0,"byteOffset":{idx_off},"byteLength":12}}],"accessors":[{{"bufferView":0,"componentType":5126,"count":4,"type":"VEC3","min":[-0.5,0,0],"max":[0.5,1,0]}},{{"bufferView":1,"componentType":5126,"count":4,"type":"VEC3"}}{uv_acc},{{"bufferView":{idx},"componentType":5123,"count":6,"type":"SCALAR"}}]}}"#,
        bin.len()
    );
    fs::write(path, common::glb::build_glb(&doc, &bin)).unwrap();
}

/// A front view of the card filling most of the frame, unlit card overrides `rule` (JSON object body).
fn card_job(dir: &Path, model: &Path, out: &str, rule: &str) -> String {
    format!(
        r#"{{"op":"shot","model":"{}","renderer":"cpu","frame":0,"width":48,"height":48,"floor":false,
        "background":[240,235,225],
        "camera":{{"pos":[0,0.5,3],"target":[0,0.5,0],"projection":"ortho","ortho_scale":1.2}},
        "material_overrides":[{{"match":"Card","unlit":true{rule}}}],"output":"{}"}}"#,
        p(model),
        p(&dir.join(out))
    )
}

/// Fraction of pixels in columns `xs`, rows 8..40 (inside a card: it spans rows 4..44) darker than
/// the background (the card's ink).
fn dark(path: &Path, xs: std::ops::Range<usize>) -> f64 {
    let (w, _, px) = decode_stored_png_rgb(path);
    let n = (8..40)
        .flat_map(|y| xs.clone().map(move |x| y * w + x))
        .filter(|&i| px[i][0] < 120)
        .count();
    n as f64 / (32 * xs.len()) as f64
}

#[test]
fn old_look_presets_keep_todays_values() {
    let frozen = parse_json(OLD_LOOKS);
    assert_eq!(frozen.as_obj().len(), 14);
    for (name, old) in frozen.as_obj() {
        let now = cli_json(&["tool", "preset", "look", name, "--json"]);
        for group in ["defaults", "shot_defaults"] {
            assert_eq!(now.get(group), old.get(group), "{name}.{group}");
        }
    }
}

#[test]
fn v2_looks_carry_the_fixes_and_say_what_they_supersede() {
    let listing = cli_json(&["tool", "preset", "look", "--json"]);
    for old in V2 {
        let name = format!("{old}_v2");
        let v2 = cli_json(&["tool", "preset", "look", &name, "--json"]);
        let d = v2.get("defaults");
        assert_eq!(*d.get("floor"), Val::Bool(true), "{name}");
        for k in ["motion_blur", "edge_blur", "dof_anamorphic", "distortion"] {
            assert_eq!(*d.get("lens").get(k), Val::Null, "{name}.lens.{k}");
        }
        let listed = listing
            .get("names")
            .as_arr()
            .iter()
            .find(|n| n.get("name").as_str() == name)
            .unwrap_or_else(|| panic!("{name} not listed"));
        let says = format!("Supersedes {old}.");
        assert!(
            listed.get("description").as_str().starts_with(&says),
            "{name}"
        );
    }
    let golden = cli_json(&["tool", "preset", "look", "cine_golden_hour_v2", "--json"]);
    let key = &golden.get("shot_defaults").get("light_keys").as_arr()[0];
    assert!(
        key.get("key_dir").as_arr()[2].as_f64() > 0.,
        "key from the camera side"
    );
    assert!(key.get("rim_intensity").as_f64() > 0.);
    let epic = cli_json(&["tool", "preset", "look", "cine_epic_exterior_v2", "--json"]);
    let atmosphere = epic.get("defaults").get("atmosphere");
    assert_ne!(*atmosphere, Val::Null);
    assert_eq!(*atmosphere.get("sun_azimuth_deg"), Val::Null);

    let dir = TempDir::new("r2_04_v2_shot");
    let card = dir.path().join("card.glb");
    write_card(&card, true);
    let job = format!(
        r#"{{"op":"shot","model":"{}","look_preset":"cine_golden_hour_v2","renderer":"cpu","frame":0,"width":48,"height":32,"output":"{}"}}"#,
        p(&card),
        p(&dir.path().join("v2.png"))
    );
    let (ok, text) = submit(&job);
    assert!(ok && dir.path().join("v2.png").exists(), "{text}");
}

#[test]
fn tagged_colours_read_like_the_bare_form() {
    let dir = TempDir::new("r2_04_colour");
    let card = dir.path().join("card.glb");
    write_card(&card, true);
    let scene = |out: &str, fog: &str, floor: &str, top: &str, bottom: &str, color: &str| {
        format!(
            r#"{{"op":"shot","model":"{}","renderer":"cpu","frame":0,"width":48,"height":48,
            "floor":true,"floor_color":{floor},"fog":{{"color":{fog},"start":0.5,"end":4}},
            "background":{{"top":{top},"bottom":{bottom}}},
            "camera":{{"pos":[0.8,0.9,2.2],"target":[0,0.4,0]}},
            "material_overrides":[{{"match":"Card","color":{color}}}],"output":"{}"}}"#,
            p(&card),
            p(&dir.path().join(out))
        )
    };
    let bare = scene(
        "bare.png",
        "[117,125,133]",
        "[0.5,0.5,0.5]",
        "[40,60,100]",
        "[200,180,160]",
        "[0.2,0.4,0.6]",
    );
    let tagged = scene(
        "tagged.png",
        r##""#757d85""##,
        r#"{"linear":[0.5,0.5,0.5]}"#,
        r##""#283C64""##,
        r#"{"srgb":[200,180,160]}"#,
        r#"{"linear":[0.2,0.4,0.6]}"#,
    );
    // linear 0.5 on an sRGB field: encode(0.5) x 255 = 187.5, rounded like the field's own values
    let encoded = scene(
        "encoded.png",
        r#"{"linear":[0.5,0.5,0.5]}"#,
        "[0.5,0.5,0.5]",
        "[40,60,100]",
        "[200,180,160]",
        "[0.2,0.4,0.6]",
    );
    let grey = scene(
        "grey.png",
        "[188,188,188]",
        "[0.5,0.5,0.5]",
        "[40,60,100]",
        "[200,180,160]",
        "[0.2,0.4,0.6]",
    );
    for job in [&bare, &tagged, &encoded, &grey] {
        let (ok, text) = submit(job);
        assert!(ok, "{text}");
        assert!(!text.contains("did you mean"), "{text}");
    }
    let read = |n: &str| fs::read(dir.path().join(n)).unwrap();
    assert_eq!(read("bare.png"), read("tagged.png"));
    assert_eq!(read("encoded.png"), read("grey.png"));

    let bad = scene(
        "bad.png",
        r##""#75zz85""##,
        "[0.5,0.5,0.5]",
        "[40,60,100]",
        "[200,180,160]",
        "[0.2,0.4,0.6]",
    );
    let (ok, text) = submit(&bad);
    assert!(
        !ok && text.contains("fog.color") && text.contains("#rrggbb"),
        "{text}"
    );
    let over = scene(
        "over.png",
        "[117,125,133]",
        r#"{"linear":[2,0.5,0.5]}"#,
        "[40,60,100]",
        "[200,180,160]",
        "[0.2,0.4,0.6]",
    );
    let (ok, text) = submit(&over);
    assert!(!ok && text.contains("floor_color"), "{text}");
}

#[test]
fn set_dressing_material_presets_render() {
    let dir = TempDir::new("r2_04_mat");
    let card = dir.path().join("card.glb");
    write_card(&card, true);
    let mut bytes = vec![];
    for (preset, shader) in [
        ("rough_stone", "weathered_wall"),
        ("packed_earth", "concrete"),
    ] {
        let shown = cli_json(&["tool", "preset", "material", preset, "--json"]);
        assert_eq!(shown.get("fields").get("shader").as_str(), shader);
        let out = format!("{preset}.png");
        let job = format!(
            r#"{{"op":"shot","model":"{}","renderer":"cpu","frame":0,"width":48,"height":48,
            "camera":{{"pos":[0,0.5,2],"target":[0,0.5,0]}},
            "material_overrides":[{{"match":"Card","preset":"{preset}"}}],"output":"{}"}}"#,
            p(&card),
            p(&dir.path().join(&out))
        );
        let (ok, text) = submit(&job);
        assert!(ok, "{text}");
        bytes.push(fs::read(dir.path().join(out)).unwrap());
    }
    assert_ne!(bytes[0], bytes[1]);
}

#[test]
fn erosion_noise_erodes_about_the_keyed_fraction() {
    let dir = TempDir::new("r2_04_erosion");
    let card = dir.path().join("card.glb");
    write_card(&card, true);
    let mut left = vec![];
    for (i, e) in [0., 0.25, 0.5, 0.75].into_iter().enumerate() {
        let out = format!("e{i}.png");
        let rule = format!(r#","erosion_noise":{{}},"erosion":{e},"erosion_softness":0.05"#);
        let (ok, text) = submit(&card_job(dir.path(), &card, &out, &rule));
        assert!(ok, "{text}");
        left.push(dark(&dir.path().join(out), 8..40));
    }
    assert!(left[0] > 0.95, "{left:?}");
    let half = left[2] / left[0];
    assert!(
        (0.25..0.75).contains(&half),
        "erosion 0.5 kept {half}: {left:?}"
    );
    assert!(
        left[0] > left[1] && left[1] > left[2] && left[2] > left[3],
        "{left:?}"
    );

    // the same request bakes the same image; another seed another one
    let again = r#","erosion_noise":{},"erosion":0.5,"erosion_softness":0.05"#;
    let seeded = r#","erosion_noise":{"seed":9},"erosion":0.5,"erosion_softness":0.05"#;
    submit(&card_job(dir.path(), &card, "again.png", again));
    submit(&card_job(dir.path(), &card, "seeded.png", seeded));
    let read = |n: &str| fs::read(dir.path().join(n)).unwrap();
    assert_eq!(read("e2.png"), read("again.png"));
    assert_ne!(read("e2.png"), read("seeded.png"));

    // a sweep with full weight erodes from the low end (dir +y): bottom rows go first
    let sweep = r#","erosion_noise":{"dir_weight":1},"erosion":0.5,"erosion_softness":0.05"#;
    submit(&card_job(dir.path(), &card, "sweep.png", sweep));
    let (w, _, px) = decode_stored_png_rgb(&dir.path().join("sweep.png"));
    let ink = |y: usize| px[y * w + 24][0] < 120;
    assert!(ink(10) && !ink(40), "top kept, bottom eroded");
}

#[test]
fn erosion_noise_names_what_it_needs() {
    let dir = TempDir::new("r2_04_erosion_err");
    let bare = dir.path().join("bare.glb");
    write_card(&bare, false);
    let rule = r#","erosion_noise":{},"erosion":0.5"#;
    let (ok, text) = submit(&card_job(dir.path(), &bare, "no_uv.png", rule));
    assert!(
        !ok && text.contains("erosion_noise") && text.contains("TEXCOORD_0"),
        "{text}"
    );

    let card = dir.path().join("card.glb");
    write_card(&card, true);
    // a real map, so the input-path check passes and the rule itself is judged
    let map = dir.path().join("map.png");
    common::png::write_png_rgba(&map, 1, 1, &[128, 128, 128, 255]);
    let both = format!(
        r#","erosion_noise":{{}},"erosion_map":"{}","erosion":0.5"#,
        p(&map)
    );
    let (ok, text) = submit(&card_job(dir.path(), &card, "both.png", &both));
    assert!(
        !ok && text.contains("erosion_map and erosion_noise"),
        "{text}"
    );
}

#[test]
fn an_actor_scoped_override_leaves_other_actors_alone() {
    let dir = TempDir::new("r2_04_actor");
    let card = dir.path().join("card.glb");
    write_card(&card, true);
    let job = |out: &str, scope: &str| {
        format!(
            r#"{{"op":"shot","model":"{0}","actors":[{{"model":"{0}","offset":[1.2,0,0]}}],"renderer":"cpu",
            "frame":0,"width":96,"height":48,"floor":false,"background":[240,235,225],
            "camera":{{"pos":[0.6,0.5,3],"target":[0.6,0.5,0],"projection":"ortho","ortho_scale":1.2}},
            "material_overrides":[{{"match":"Card"{scope},"unlit":true,"erosion_noise":{{}},"erosion":1}}],
            "output":"{1}"}}"#,
            p(&card),
            p(&dir.path().join(out))
        )
    };
    for (out, scope, left, right) in [
        ("all.png", "", false, false),
        ("one.png", r#","actor":1"#, true, false),
        ("zero.png", r#","actor":0"#, false, true),
    ] {
        let (ok, text) = submit(&job(out, scope));
        assert!(ok, "{text}");
        let path = dir.path().join(out);
        // actor 0 draws in columns 4..44, actor 1 (offset 1.2 m) in 52..92
        assert_eq!(dark(&path, 8..40) > 0.9, left, "{out} actor 0");
        assert_eq!(dark(&path, 56..88) > 0.9, right, "{out} actor 1");
    }
}
