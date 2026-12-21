//! Rain on a 45° concrete ramp, GPU renderer. A canopy covers the ramp's +x half only.
mod common;
use formframe::{Model, R, V, img_decode::decode_png_rgba, parse, shot, st};
use std::{fs, path::Path, sync::Arc};

const W: usize = 640;
const H: usize = 360;
/// Image columns on the open and the covered half, both over 1.5 m from the canopy edge.
const OPEN: [usize; 2] = [W / 5, W * 7 / 20];
const COVERED: [usize; 2] = [W * 13 / 20, W * 4 / 5];

/// `N`x`N` cells facing `u` x `v`, so a per-vertex shelter term also resolves the canopy edge.
const N: usize = 32;
const VERTS: usize = N * N * 6;
fn grid(bin: &mut Vec<u8>, origin: V, u: V, v: V) {
    let corners = (0..N * N).flat_map(|c| {
        [(0, 0), (1, 0), (1, 1), (0, 0), (1, 1), (0, 1)].map(|(i, j)| (c % N + i, c / N + j))
    });
    let positions =
        corners.map(|(i, j)| origin + u * (i as f64 / N as f64) + v * (j as f64 / N as f64));
    for p in positions.chain(std::iter::repeat_n(u.cross(v).unit(), VERTS)) {
        for c in [p.0, p.1, p.2] {
            bin.extend((c as f32).to_le_bytes());
        }
    }
}

fn write_scene(dir: &Path) -> R<()> {
    let mut bin = vec![];
    grid(&mut bin, V(-5., 0., 1.5), V(10., 0., 0.), V(0., 3., -3.)); // ramp
    grid(&mut bin, V(0., 4.5, 4.), V(6., 0., 0.), V(0., 0., -8.)); // canopy top
    grid(&mut bin, V(0., 4.4, 4.), V(0., 0., -8.), V(6., 0., 0.)); // canopy underside
    fs::write(dir.join("scene.bin"), &bin)?;
    let accessors: Vec<_> = (0..6)
        .map(|i| {
            format!(
                r#"{{"bufferView":0,"byteOffset":{},"componentType":5126,"count":{VERTS},"type":"VEC3"}}"#,
                i * VERTS * 12
            )
        })
        .collect();
    let gltf = format!(
        r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0,1]}}],
        "nodes":[{{"name":"ramp","mesh":0}},{{"name":"canopy","mesh":1}}],
        "meshes":[
            {{"primitives":[{{"attributes":{{"POSITION":0,"NORMAL":1}},"material":0}}]}},
            {{"primitives":[{{"attributes":{{"POSITION":2,"NORMAL":3}},"material":1}},
                {{"attributes":{{"POSITION":4,"NORMAL":5}},"material":1}}]}}],
        "materials":[
            {{"name":"ramp","extras":{{"look":"formframe:concrete"}},
                "pbrMetallicRoughness":{{"baseColorFactor":[0.5,0.5,0.5,1],"metallicFactor":0,"roughnessFactor":0.9}}}},
            {{"name":"canopy","pbrMetallicRoughness":{{"baseColorFactor":[0.5,0.5,0.5,1],"metallicFactor":0,"roughnessFactor":0.9}}}}],
        "accessors":[{}],
        "bufferViews":[{{"buffer":0,"byteLength":{len}}}],
        "buffers":[{{"byteLength":{len},"uri":"scene.bin"}}]}}"#,
        accessors.join(","),
        len = bin.len()
    );
    Ok(fs::write(dir.join("scene.gltf"), gltf)?)
}

/// RGBA stills of `(surface_rain, frame)` at 24 fps; None without a GPU.
fn stills<const K: usize>(name: &str, shots: [(f64, usize); K]) -> R<Option<[Vec<u8>; K]>> {
    if let Err(e) = formframe::gpu::with_scratch_gl(|_, _| ()) {
        common::gpu_skip(format!("rain runoff stills: {e}"));
        return Ok(None);
    }
    let dir = std::env::temp_dir().join(format!("formframe-runoff-{name}-{}", std::process::id()));
    fs::create_dir(&dir)?;
    let outcome = (|| -> R<_> {
        write_scene(&dir)?;
        let mut images = [const { Vec::new() }; K];
        for (i, (rain, frame)) in shots.into_iter().enumerate() {
            // Shadows stay off: shelter from rain must not depend on the key light.
            let mut job = parse(
                format!(
                    r#"{{"op":"shot","renderer":"gpu","width":{W},"height":{H},"fps":24,"frame":{frame},
                    "lighting":"studio","shadows":false,"surface_rain":{rain},
                    "camera":{{"pos":[0,2.5,7],"target":[0,1.5,0],"fov_deg":50}}}}"#
                )
                .as_bytes(),
            )?;
            let png = dir.join(format!("{i}.png"));
            job["model"] = st(&dir.join("scene.gltf").to_string_lossy());
            job["output"] = st(&png.to_string_lossy());
            let result = shot::execute(&job, |p| Model::load(p).map(Arc::new))?;
            assert_eq!(result["renderer"].s()?, "gpu");
            let image = decode_png_rgba(&fs::read(&png)?)?;
            assert_eq!((image.w, image.h), (W, H));
            images[i] = image.rgba;
        }
        Ok(images)
    })();
    fs::remove_dir_all(&dir)?;
    outcome.map(Some)
}

/// Summed RGB difference over the ramp's middle rows, relative to the brightness of `a`.
fn change(a: &[u8], b: &[u8], [x0, x1]: [usize; 2]) -> f64 {
    let (mut diff, mut sum) = (0u64, 0u64);
    for y in H * 2 / 5..H * 3 / 5 {
        for i in (y * W + x0) * 4..(y * W + x1) * 4 {
            if i % 4 < 3 {
                diff += u64::from(a[i].abs_diff(b[i]));
                sum += u64::from(a[i]);
            }
        }
    }
    assert!(sum > 0, "the ramp rendered black");
    diff as f64 / sum as f64
}

#[test]
fn a_canopy_keeps_the_ramp_below_it_dry() -> R<()> {
    let Some([dry, wet]) = stills("shelter", [(0., 24), (0.8, 24)])? else {
        return Ok(());
    };
    let (open, covered) = (change(&dry, &wet, OPEN), change(&dry, &wet, COVERED));
    assert!(open > 0.02, "rain left the open ramp dry: {open}");
    assert!(
        covered * 3. < open,
        "rain passed the canopy: covered {covered}, open {open}"
    );
    Ok(())
}

#[test]
fn rain_moves_over_time_on_the_open_ramp_only() -> R<()> {
    // 13 frames apart, so a flow looping on whole seconds still shows.
    let Some([dry_a, dry_b, wet_a, wet_b]) =
        stills("time", [(0., 24), (0., 37), (0.8, 24), (0.8, 37)])?
    else {
        return Ok(());
    };
    let still = change(&dry_a, &dry_b, OPEN);
    let (open, covered) = (
        change(&wet_a, &wet_b, OPEN),
        change(&wet_a, &wet_b, COVERED),
    );
    assert!(open > 0.001, "rain on the open ramp is frozen: {open}");
    assert!(
        still * 3. < open,
        "the dry ramp changes too: dry {still}, wet {open}"
    );
    assert!(
        covered * 3. < open,
        "rain flows under the canopy: covered {covered}, open {open}"
    );
    Ok(())
}
