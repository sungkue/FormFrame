//! custom_shader opt-in engine lighting and rt2, custom material double_sided / depth_test,
//! grazing normal maps, and local light capacity fallback.
mod common;
use common::{
    TempDir, esc_path, extract_str,
    glb::{build_glb, push_f32, push_pad4, push_u16},
    png::{decode_stored_png_rgb, write_png_rgba},
    run_json,
};
use std::{fs, path::Path};

/// Quad in front of the default test camera, facing +z.
const FRONT: [[f32; 3]; 4] = [
    [-0.45, 0.05, 0.0],
    [0.45, 0.05, 0.0],
    [0.45, 0.95, 0.0],
    [-0.45, 0.95, 0.0],
];

/// A doubleSided quad of `corners` with material `mat`, UVs 0..`uv_max`, and an embedded
/// normalTexture PNG when given.
fn quad_glb(
    path: &Path,
    corners: [[f32; 3]; 4],
    normal: [f32; 3],
    mat: &str,
    normal_png: Option<&[u8]>,
    uv_max: f32,
) {
    let mut bin = Vec::new();
    let (pos_off, pos_len) = push_f32(&mut bin, &corners.concat());
    let (nrm_off, nrm_len) = push_f32(&mut bin, &[normal; 4].concat());
    let (uv_off, uv_len) = push_f32(
        &mut bin,
        &[0.0, 0.0, uv_max, 0.0, uv_max, uv_max, 0.0, uv_max],
    );
    let (idx_off, idx_len) = push_u16(&mut bin, &[0, 1, 2, 0, 2, 3]);
    let mut views = format!(
        r#"{{"buffer":0,"byteOffset":{pos_off},"byteLength":{pos_len}}},{{"buffer":0,"byteOffset":{nrm_off},"byteLength":{nrm_len}}},{{"buffer":0,"byteOffset":{uv_off},"byteLength":{uv_len}}},{{"buffer":0,"byteOffset":{idx_off},"byteLength":{idx_len}}}"#
    );
    let (mut images, mut normal_tex) = (String::new(), String::new());
    if let Some(png) = normal_png {
        let off = push_pad4(&mut bin);
        bin.extend_from_slice(png);
        views.push_str(&format!(
            r#",{{"buffer":0,"byteOffset":{off},"byteLength":{}}}"#,
            png.len()
        ));
        images = r#","images":[{"bufferView":4,"mimeType":"image/png"}],"textures":[{"source":0}]"#
            .into();
        normal_tex = r#","normalTexture":{"index":0}"#.into();
    }
    let bound = |pick: fn(f32, f32) -> f32, start: f32| -> [f32; 3] {
        std::array::from_fn(|k| corners.iter().map(|c| c[k]).fold(start, pick))
    };
    let (lo, hi) = (
        bound(f32::min, f32::INFINITY),
        bound(f32::max, f32::NEG_INFINITY),
    );
    let doc = format!(
        r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0]}}],"nodes":[{{"mesh":0,"name":"Quad"}}],"meshes":[{{"primitives":[{{"attributes":{{"POSITION":0,"NORMAL":1,"TEXCOORD_0":2}},"indices":3,"material":0}}]}}],"materials":[{{"name":"{mat}","doubleSided":true,"pbrMetallicRoughness":{{"baseColorFactor":[0.7,0.65,0.6,1.0],"metallicFactor":0.0,"roughnessFactor":0.6}}{normal_tex}}}],"buffers":[{{"byteLength":{}}}],"bufferViews":[{views}],"accessors":[{{"bufferView":0,"componentType":5126,"count":4,"type":"VEC3","min":{lo:?},"max":{hi:?}}},{{"bufferView":1,"componentType":5126,"count":4,"type":"VEC3"}},{{"bufferView":2,"componentType":5126,"count":4,"type":"VEC2"}},{{"bufferView":3,"componentType":5123,"count":6,"type":"SCALAR"}}]{images}}}"#,
        bin.len()
    );
    fs::write(path, build_glb(&doc, &bin)).unwrap();
}

/// True when `renderer: auto` picks the GPU; otherwise prints why the test skips.
fn gpu(dir: &Path) -> bool {
    let quad = dir.join("probe.glb");
    quad_glb(&quad, FRONT, [0.0, 0.0, 1.0], "Probe", None, 1.0);
    let out = run_json(&format!(
        r#"{{"op":"shot","model":"{}","renderer":"auto","frame":0,"width":32,"height":32,"output":"{}"}}"#,
        esc_path(&quad),
        esc_path(&dir.join("probe.png"))
    ));
    let gpu = extract_str(&out, "renderer") == Some("gpu");
    if !gpu {
        common::gpu_skip("Skipping (no hardware OpenGL GPU active)");
    }
    gpu
}

/// GPU shot of `model` from the front, one custom_shader override on material `InkQuad`.
fn custom_shot(model: &str, glsl: &Path, cs_extra: &str, job_extra: &str, out: &Path) -> String {
    format!(
        r#"{{"op":"shot","model":"{model}","renderer":"gpu","frame":0,"width":64,"height":64,"floor":false,"background":[10,10,10],"camera":{{"pos":[0.0,0.5,2.0],"target":[0.0,0.5,0.0],"fov_deg":45}},"material_overrides":[{{"match":"InkQuad","custom_shader":{{"glsl":"{}","blend":"opaque"{cs_extra}}}}}]{job_extra},"output":"{}"}}"#,
        esc_path(glsl),
        esc_path(out)
    )
}

fn pixels(png: &Path) -> (usize, usize, Vec<[u8; 3]>) {
    decode_stored_png_rgb(png)
}

fn centre(png: &Path) -> [u8; 3] {
    let (w, h, px) = pixels(png);
    px[(h / 2) * w + w / 2]
}

#[test]
fn custom_shader_calls_engine_lighting_and_shadow_lookups() {
    let tmp = TempDir::new("s1_lit");
    if !gpu(tmp.path()) {
        return;
    }
    let quad = tmp.path().join("quad.glb");
    quad_glb(&quad, FRONT, [0.0, 0.0, 1.0], "InkQuad", None, 1.0);
    let glsl = tmp.path().join("lit.glsl");
    fs::write(
        &glsl,
        "vec4 shade_custom() {
    vec3 n = normalize(v_world_norm);
    vec3 c = ff_lit(vec3(0.8, 0.7, 0.6), 0.5, 0.0, n) * mix(0.5, 1.0, dir_shadow_vis(v_world_pos, n));
    for (int li = 0; li < u_num_local; li++) c *= mix(0.5, 1.0, local_shadow_vis(li, v_world_pos, n));
    ff_out_rough = 0.3;
    return vec4(c, 1.0);
}
",
    )
    .unwrap();
    // a shadow-casting point light at the 1024 maximum also grows the GPU shadow array past 512
    let lights = r#","lighting":"studio","shadows":true,"point_lights":[{"pos":[0.0,0.6,1.2],"range":5.0,"intensity":2.0,"cast_shadows":true,"shadow_size":1024}]"#;
    let out = tmp.path().join("lit.png");
    run_json(&custom_shot(&esc_path(&quad), &glsl, "", lights, &out));
    let p = centre(&out);
    assert!(
        p.iter().map(|&c| u32::from(c)).sum::<u32>() > 60,
        "ff_lit frame is black at the centre: {p:?}"
    );
}

#[test]
fn custom_shader_normal_reaches_the_opaque_normal_pass() {
    let tmp = TempDir::new("s1_custom_normal");
    if !gpu(tmp.path()) {
        return;
    }
    let quad = tmp.path().join("quad.glb");
    quad_glb(&quad, FRONT, [0.0, 0.0, 1.0], "InkQuad", None, 1.0);
    let render = |name: &str, normal: &str| {
        let glsl = tmp.path().join(format!("{name}.glsl"));
        fs::write(
            &glsl,
            format!("vec4 shade_custom() {{ {normal} return vec4(1.0); }}"),
        )
        .unwrap();
        let out = tmp.path().join(format!("{name}.png"));
        run_json(&custom_shot(
            &esc_path(&quad),
            &glsl,
            "",
            r#","passes":["rgb","normal"]"#,
            &out,
        ));
        centre(&tmp.path().join(format!("{name}_normal.png")))
    };
    let plain = render("plain", "");
    assert_eq!(render("zero", "ff_out_normal = vec3(0.0);"), plain);
    // The back-facing vector is normalized and flipped to (0.6, 0, 0.8).
    let tilted = render("tilted", "ff_out_normal = vec3(-3.0, 0.0, -4.0);");
    assert!(plain[0] < 131 && plain[2] > 250, "{plain:?}");
    assert!(
        tilted[0].abs_diff(204) < 3 && tilted[2].abs_diff(230) < 3,
        "{tilted:?}"
    );
}

#[test]
fn custom_shader_without_new_names_renders_as_before() {
    let tmp = TempDir::new("s1_plain");
    if !gpu(tmp.path()) {
        return;
    }
    let quad = tmp.path().join("quad.glb");
    quad_glb(&quad, FRONT, [0.0, 0.0, 1.0], "InkQuad", None, 1.0);
    let plain = "vec4 shade_custom() { return vec4(0.6, 0.3, 0.1, 1.0); }\n";
    let sources = [
        plain.to_string(),
        format!("// ff_lit and ff_out_rough only in a comment\n{plain}"),
        // the rt2 group at its defaults writes what main() writes without it
        "vec4 shade_custom() { ff_out_rough = 0.85; ff_out_f0 = 0.04; return vec4(0.6, 0.3, 0.1, 1.0); }\n"
            .to_string(),
    ];
    let mut renders = Vec::new();
    for (i, src) in sources.iter().enumerate() {
        let glsl = tmp.path().join(format!("plain{i}.glsl"));
        fs::write(&glsl, src).unwrap();
        let out = tmp.path().join(format!("plain{i}.png"));
        run_json(&custom_shot(
            &esc_path(&quad),
            &glsl,
            "",
            r#","lighting":"studio""#,
            &out,
        ));
        renders.push(pixels(&out).2);
    }
    let c = centre(&tmp.path().join("plain0.png"));
    assert!(c[0] > c[1] && c[1] > c[2], "constant colour lost: {c:?}");
    assert!(renders[1] == renders[0], "a comment changed the render");
    assert!(renders[2] == renders[0], "rt2 defaults changed the render");
}

#[test]
fn custom_material_double_sided_and_depth_test_fields() {
    let tmp = TempDir::new("s1_cull_depth");
    if !gpu(tmp.path()) {
        return;
    }
    let glsl = tmp.path().join("green.glsl");
    fs::write(
        &glsl,
        "vec4 shade_custom() { return vec4(0.1, 0.9, 0.1, 1.0); }\n",
    )
    .unwrap();
    let quad = tmp.path().join("quad.glb");
    quad_glb(&quad, FRONT, [0.0, 0.0, 1.0], "InkQuad", None, 1.0);
    // seen from behind: the glTF doubleSided quad draws, double_sided false culls it
    let behind = |cs_extra: &str, name: &str| {
        let out = tmp.path().join(name);
        run_json(
            &custom_shot(&esc_path(&quad), &glsl, cs_extra, "", &out).replace(
                r#""camera":{"pos":[0.0,0.5,2.0]"#,
                r#""camera":{"pos":[0.0,0.5,-2.0]"#,
            ),
        );
        centre(&out)
    };
    let drawn = behind("", "back_default.png");
    let culled = behind(r#","double_sided":false"#, "back_culled.png");
    assert!(drawn[1] > drawn[0] + 60, "back face missing: {drawn:?}");
    assert!(
        culled[1] < 60,
        "double_sided false still drew the back face: {culled:?}"
    );

    // a built-in quad in front, the custom quad 0.5 behind it and drawn after it
    let front = tmp.path().join("front.glb");
    quad_glb(&front, FRONT, [0.0, 0.0, 1.0], "FrontMat", None, 1.0);
    let back = tmp.path().join("back.glb");
    quad_glb(
        &back,
        FRONT.map(|[x, y, z]| [x, y, z - 0.5]),
        [0.0, 0.0, 1.0],
        "InkQuad",
        None,
        1.0,
    );
    let pair = |cs_extra: &str, name: &str| {
        let out = tmp.path().join(name);
        let job = custom_shot("", &glsl, cs_extra, "", &out).replace(
            r#""model":"","#,
            &format!(
                r#""actors":[{{"model":"{}"}},{{"model":"{}"}}],"#,
                esc_path(&front),
                esc_path(&back)
            ),
        );
        run_json(&job);
        centre(&out)
    };
    let tested = pair("", "depth_default.png");
    let untested = pair(r#","depth_test":false"#, "depth_off.png");
    assert!(
        tested[1] < tested[0] + 30,
        "the custom quad behind showed through: {tested:?}"
    );
    assert!(
        untested[1] > untested[0] + 60,
        "depth_test false did not draw over the front quad: {untested:?}"
    );
}

#[test]
fn grazing_normal_mapped_plane_has_no_black_pixels() {
    let tmp = TempDir::new("s1_grazing");
    // strong alternating tilts, so N.V goes negative across the plane at a grazing view
    let size = 32u32;
    let mut rgba = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let tx = if (x / 4) % 2 == 0 { 0.8f32 } else { -0.8 };
            let ty = if (y / 4) % 2 == 0 { 0.5f32 } else { -0.5 };
            let len = (tx * tx + ty * ty + 0.35 * 0.35).sqrt();
            for c in [tx / len, ty / len, 0.35 / len] {
                rgba.push(((c * 0.5 + 0.5) * 255.0).round() as u8);
            }
            rgba.push(255);
        }
    }
    let png = tmp.path().join("normal.png");
    write_png_rgba(&png, size, size, &rgba);
    let plane = tmp.path().join("plane.glb");
    quad_glb(
        &plane,
        [
            [-4.0, 0.0, 2.0],
            [4.0, 0.0, 2.0],
            [4.0, 0.0, -6.0],
            [-4.0, 0.0, -6.0],
        ],
        [0.0, 1.0, 0.0],
        "Ground",
        Some(fs::read(&png).unwrap().as_slice()),
        16.0,
    );
    let has_gpu = gpu(tmp.path());
    for renderer in ["cpu", "gpu"] {
        if renderer == "gpu" && !has_gpu {
            continue;
        }
        let out = tmp.path().join(format!("grazing_{renderer}.png"));
        run_json(&format!(
            r#"{{"op":"shot","model":"{}","renderer":"{renderer}","frame":0,"width":160,"height":120,"floor":false,"background":[90,140,220],"lighting":"studio","camera":{{"pos":[0.0,0.3,3.0],"target":[0.0,0.0,-1.0],"fov_deg":50}},"output":"{}"}}"#,
            esc_path(&plane),
            esc_path(&out)
        ));
        let (_, _, px) = pixels(&out);
        let sky = px[0];
        let covered = px.iter().filter(|&&p| p != sky).count();
        let black = px.iter().filter(|&&p| p == [0, 0, 0]).count();
        assert!(
            covered > 1500,
            "{renderer}: plane not in view ({covered} px)"
        );
        assert_eq!(
            black, 0,
            "{renderer}: {black} pure black pixels on the plane"
        );
    }
}

#[test]
fn auto_keeps_all_lights_and_shadow_layers_even_when_the_gpu_cannot() {
    let tmp = TempDir::new("s1_lights");
    let quad = tmp.path().join("quad.glb");
    quad_glb(&quad, FRONT, [0.0, 0.0, 1.0], "InkQuad", None, 1.0);
    for (count, shadows, reason) in [
        (40, false, "40 local lights"),
        (6, true, "36 local shadow layers"),
    ] {
        let lights = vec![
            format!(
                r#"{{"pos":[0,0.5,0.8],"range":2.0,"intensity":0.2,"cast_shadows":{shadows}}}"#
            );
            count
        ]
        .join(",");
        let job = |renderer: &str| {
            format!(
                r#"{{"op":"shot","model":"{}","renderer":"{renderer}","frame":0,"width":48,"height":48,"lighting":"studio","point_lights":[{lights}],"output":"{}"}}"#,
                esc_path(&quad),
                esc_path(&tmp.path().join(format!("{renderer}{count}.png")))
            )
        };
        let stdout = run_json(&job("auto"));
        assert_eq!(extract_str(&stdout, "renderer"), Some("cpu"));
        assert!(stdout.contains(reason), "{stdout}");
        let (ok, out, err) = common::run_json_res(&job("gpu"));
        assert!(!ok && format!("{out}{err}").contains(reason), "{out} {err}");
    }
}
