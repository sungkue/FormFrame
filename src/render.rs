use crate::{
    Output, R, fail,
    image::{Image, Png},
    json::*,
    material::Materials,
    math::*,
    model::*,
};
use crate::{render_types::*, take::Take};
use std::{
    io::Write,
    path::Path,
    process::{Command, Stdio},
};
pub(crate) fn camera(
    name: &'static str,
    w: usize,
    h: usize,
    f: V,
    points: &[Vec<V>],
    center: V,
) -> Camera {
    let left = V::Y.cross(f);
    let (yaw, pitch): (f64, f64) = match name {
        "side" => (90., 0.),
        "q45" => (45., 0.),
        "game" => (45., 30.),
        _ => (0., 0.),
    };
    let (y, p) = (yaw.to_radians(), pitch.to_radians());
    let back = (f * y.cos() + left * y.sin()) * p.cos() + V::Y * p.sin();
    let r = V::Y.cross(back).unit();
    let u = back.cross(r).unit();
    let mut extent = [1e-7f64; 2];
    for v in points.iter().flatten() {
        let d = *v - center;
        extent[0] = extent[0].max(d.dot(r).abs());
        extent[1] = extent[1].max(d.dot(u).abs())
    }
    let ppm = (w as f64 / extent[0]).min(h as f64 / extent[1]) * 0.38;
    Camera {
        projection: None,
        name,
        r,
        u,
        back,
        center,
        ppm,
        w,
        h,
    }
}
fn skin(m: &Model, w: &crate::model::World) -> Vec<Vec<V>> {
    m.meshes.iter().map(|p| p.skin(w)).collect()
}
fn include_pose(c: &mut Camera, points: &[Vec<V>]) {
    for d in points.iter().flatten().map(|v| *v - c.center) {
        let x = d.dot(c.r).abs();
        let y = d.dot(c.u).abs();
        c.ppm = c
            .ppm
            .min(0.38 * c.w as f64 / x.max(1e-10))
            .min(0.38 * c.h as f64 / y.max(1e-10))
    }
}
fn tile(m: &Model, p: &[Vec<V>], cam: &Camera, world: &World) -> Image {
    surface_tile(m, p, cam, None, world, Style::legacy())
}
fn surface_tile(
    m: &Model,
    p: &[Vec<V>],
    cam: &Camera,
    materials: Option<&Materials>,
    world: &World,
    style: Style,
) -> Image {
    let mut img = Image::new(cam.w, cam.h);
    let mut depth = vec![f32::NEG_INFINITY; cam.w * cam.h];
    let contact = if style.lighting != "legacy" {
        bounds(p)
            .ok()
            .map(|(lo, hi)| (lo.1, (hi.1 - lo.1).max(1e-6)))
    } else {
        None
    };
    let light = (cam.back * 0.45 + cam.u * 0.75 - cam.r * 0.5).unit();
    let mut raster = |id: usize,
                      proj: &[(f64, f64, f64)],
                      normals: &Option<Vec<V>>,
                      [ia, ib, ic]: [usize; 3],
                      blend: bool| {
        let verts = &p[id];
        let (a, b, c) = (proj[ia], proj[ib], proj[ic]);
        let area = (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
        if !area.is_finite() || area.abs() < 1e-9 || (!m.meshes[id].double_sided && area >= 0.) {
            return;
        }
        let normal = (verts[ib] - verts[ia]).cross(verts[ic] - verts[ia]).unit();
        let n = if normal.dot(cam.back) < 0. {
            -normal
        } else {
            normal
        };
        let shade = 0.48 + 0.52 * n.dot(light).max(0.);
        let color = [
            (223. * shade) as u8,
            (211. * shade) as u8,
            (185. * shade) as u8,
        ];
        let edges = if blend {
            [(b, c), (c, a), (a, b)]
                .map(|(l, r)| crate::material::includes_edge(r.0 - l.0, r.1 - l.1, area))
        } else {
            [true; 3]
        };
        let xmin = a.0.min(b.0).min(c.0).floor().max(0.) as usize;
        let xmax = a.0.max(b.0).max(c.0).ceil().min(cam.w as f64) as usize;
        let ymin = a.1.min(b.1).min(c.1).floor().max(0.) as usize;
        let ymax = a.1.max(b.1).max(c.1).ceil().min(cam.h as f64) as usize;
        for y in ymin..ymax {
            let dy = y as f64 + 0.5 - a.1;
            for x in xmin..xmax {
                let dx = x as f64 + 0.5 - a.0;
                let v = (dx * (c.1 - a.1) - dy * (c.0 - a.0)) / area;
                let q = ((b.0 - a.0) * dy - (b.1 - a.1) * dx) / area;
                if v < 0. || q < 0. || v + q > 1. {
                    continue;
                }
                if blend
                    && ((v + q == 1. && !edges[0])
                        || (v == 0. && !edges[1])
                        || (q == 0. && !edges[2]))
                {
                    continue;
                }
                let z = (a.2 + v * (b.2 - a.2) + q * (c.2 - a.2)) as f32;
                let i = y * cam.w + x;
                if z > depth[i] {
                    let enhanced = style.lighting != "legacy" || style.shading != "flat";
                    let normal = normals.as_ref().map_or(n, |ns| {
                        (ns[ia] * (1. - v - q) + ns[ib] * v + ns[ic] * q).unit()
                    });
                    let view = V(normal.dot(cam.r), normal.dot(cam.u), normal.dot(cam.back));
                    let shade = if enhanced {
                        let shade = style.light(if view.2 < 0. { -view } else { view });
                        contact.map_or(shade, |(floor, height)| {
                            let y = verts[ia].1 * (1. - v - q) + verts[ib].1 * v + verts[ic].1 * q;
                            shade * (1. - 0.22 * (1. - (y - floor) / (0.06 * height)).clamp(0., 1.))
                        })
                    } else {
                        shade
                    };
                    let color = if let Some(mat) = materials {
                        let mesh = &m.meshes[id];
                        let vcol = if mesh.colors.len() == mesh.verts.len() {
                            let w0 = (1. - v - q) as f32;
                            let w1 = v as f32;
                            let w2 = q as f32;
                            let c0 = mesh.colors[ia];
                            let c1 = mesh.colors[ib];
                            let c2 = mesh.colors[ic];
                            std::array::from_fn(|k| c0[k] * w0 + c1[k] * w1 + c2[k] * w2)
                        } else {
                            [1.0; 4]
                        };
                        let front_facing = area < 0.;
                        let Some((color, alpha)) = mat.pixel_rgba_eval(
                            id,
                            [ia, ib, ic],
                            v,
                            q,
                            shade.sqrt(),
                            &crate::material::FrameMatMod::default(),
                            vcol,
                            front_facing,
                        ) else {
                            continue;
                        };
                        let color = if enhanced {
                            mat.lit(id, color, view.2.abs())
                        } else {
                            color
                        };
                        if blend {
                            crate::material::over(&mut img.rgb[i * 3..i * 3 + 3], color, alpha);
                            continue;
                        }
                        color
                    } else if enhanced {
                        [223., 211., 185.].map(|c| (c * shade) as u8)
                    } else {
                        color
                    };
                    depth[i] = z;
                    img.rgb[i * 3..i * 3 + 3].copy_from_slice(&color)
                }
            }
        }
    };
    let mut translucent = Vec::new();
    let mut deferred = Vec::new();
    for (id, (mesh, verts)) in m.meshes.iter().zip(p).enumerate() {
        let winding = mesh.winding(world);
        let normals = (style.shading != "flat").then(|| mesh.skin_normals(world));
        let proj: Vec<_> = verts.iter().map(|v| cam.project(*v)).collect();
        if materials.is_some_and(|mat| mat.is_blend(id)) {
            for &tri in &mesh.triangles {
                let tri = M::orient_tri(winding, tri);
                let z = tri.iter().map(|&i| proj[i].2).sum::<f64>();
                translucent.push((z, deferred.len(), tri));
            }
            deferred.push((id, proj, normals));
        } else {
            for &tri in &mesh.triangles {
                raster(id, &proj, &normals, M::orient_tri(winding, tri), false);
            }
        }
    }
    translucent.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (_, index, tri) in translucent {
        let (id, proj, normals) = &deferred[index];
        raster(*id, proj, normals, tri, true);
    }
    img
}
fn review_passes(j: &J) -> R<Vec<String>> {
    if j["passes"] == J::Null {
        return Ok(vec!["rgb".to_owned()]);
    }
    let items = j["passes"].items()?;
    if items.is_empty() {
        return fail("passes cannot be empty");
    }
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let name = item.s()?;
        if !matches!(name, "rgb" | "zebra" | "curvature") {
            return fail("review passes must be rgb, zebra, or curvature");
        }
        if out.iter().any(|existing: &String| existing == name) {
            return fail("duplicate pass in passes");
        }
        out.push(name.to_owned());
    }
    Ok(out)
}

fn review_assets(
    j: &J,
    w: usize,
    h: usize,
    m: &Model,
    passes: &[String],
    output_pixels: usize,
) -> R<(Option<crate::film::Film>, Option<Materials>)> {
    let has_diag = passes.iter().any(|p| p != "rgb");
    let film = if has_diag
        || matches!(j["quality"].s(), Ok("high" | "balanced"))
        || j["lighting"].s().is_ok_and(|s| s != "legacy")
        || [
            "look_preset",
            "tonemap",
            "tonemap_mode",
            "color_balance",
            "vignette",
            "grain",
            "lens",
            "atmosphere",
            "contact_shadows",
            "shadows",
            "ssao",
            "ao_strength",
            "ssr",
            "ssgi",
            "outline",
            "aerial_fog",
            "god_rays",
            "cel_ramp",
            "ink_wash",
            "rim_light",
            "sss_wrap",
            "chromatic_aberration",
            "sharpen",
            "ssaa",
            "floor",
            "background",
            "dof",
            "fog",
            "bloom",
            "exposure",
            "pbr",
            "shadow_size",
        ]
        .iter()
        .any(|&k| j[k] != J::Null)
    {
        let film = crate::film::Film::new(j, w, h)?;
        if film.transparent {
            return fail("transparent background requires shot PNG output");
        }
        Some(film)
    } else {
        None
    };
    let used = m.footprint()
        + output_pixels * 3
        + w * h * 24
        + film.as_ref().map_or(0, |f| f.working_bytes(w, h, passes));
    let remaining = crate::system::mem_budget_bytes()
        .checked_sub(used)
        .ok_or("review panel exceeds working memory budget")?;
    let materials = if j["appearance"].s().unwrap_or("material") == "material" {
        Some(Materials::load_for(
            m,
            j,
            Some(0),
            remaining,
            false,
            &mut Default::default(),
        )?)
    } else {
        None
    };
    Ok((film, materials))
}
#[allow(clippy::too_many_arguments)]
fn review_tile(
    m: &Model,
    points: &[Vec<V>],
    cam: &Camera,
    materials: Option<&Materials>,
    world: &crate::model::World,
    style: Style,
    film: Option<&crate::film::Film>,
    frame: usize,
    pass: &str,
) -> Image {
    if let Some(film) = film {
        crate::shot::panel_pass(m, points, cam, materials, world, style, film, frame, pass)
    } else {
        surface_tile(m, points, cam, materials, world, style)
    }
}
pub fn render(m: &Model, j: &J) -> R<J> {
    let j = crate::film::apply_look_preset(j)?;
    let j = j.as_ref();
    let op = j["op"].s()?;
    let s = crate::validate::render_size(j)?;
    let out = Path::new(j["output"].s()?);
    let default_clip = if op == "start" && j["clip"] == J::Null {
        crate::rig::idle(m)?
    } else {
        "@rest".into()
    };
    let clip = m.clip(j["clip"].s().unwrap_or(&default_clip))?;
    let fps = crate::tracks::rate(&j["fps"], 30.)?;
    let w = clip.world(m, j["frame"].opt_u(0)? as f64 / fps);
    let facing = facing(m, &m.world(&m.rest), j)?;
    let points = skin(m, &w);
    let (lo, hi) = bounds(&points)?;
    let center = lo.lerp(hi, 0.5);
    let pose = ReviewPose {
        w,
        points,
        lo,
        hi,
        facing,
        center,
    };
    if op == "start" {
        return render_start(m, j, pose, s, out);
    }
    if op == "compare" {
        return compare(m, j, s, facing, &pose.points, center, fps, out);
    }
    let mut cam = camera(
        match j["view"].s().unwrap_or("game") {
            "side" => "side",
            "front" => "front",
            "game" => "game",
            other => {
                return fail(&format!(
                    "unknown view '{other}'{}",
                    crate::discovery::name_help(other, ["side", "front", "game"])
                ));
            }
        },
        s,
        s,
        facing,
        &pose.points,
        center,
    );
    // up to the old 10-minute limit as before; past it only trails holds memory per frame (every
    // frame's bone transforms), while a sheet streams its rows
    if op == "trails" && clip.duration > 600. {
        crate::dynamics::check_track_size(
            "trails frames x bones",
            ((clip.duration * fps).round() + 1.) * m.names.len() as f64,
            std::mem::size_of::<M>(),
            "shorten the clip or lower fps",
        )?;
    }
    let review_fps = if op == "sheet" { 6. } else { fps };
    let initial = cam;
    crate::parallel::ordered(
        (clip.duration * review_fps).ceil() as usize + 1,
        workspace(m, 0, s),
        |k| {
            let mut c = initial;
            include_pose(&mut c, &skin(m, &clip.world(m, k as f64 / review_fps)));
            Ok(c.ppm)
        },
        |_, ppm| {
            cam.ppm = cam.ppm.min(ppm);
            Ok(())
        },
    )?;
    if op == "sheet" {
        return render_sheet(m, j, &clip, cam, s, fps, out);
    }
    if op == "trails" {
        return render_trails(m, j, pose, &clip, cam, s, fps, out);
    }
    fail("unknown render op")
}
struct ReviewPose {
    w: World,
    points: Vec<Vec<V>>,
    lo: V,
    hi: V,
    facing: V,
    center: V,
}

fn render_start(m: &Model, j: &J, pose: ReviewPose, s: usize, out: &Path) -> R<J> {
    let ReviewPose {
        w,
        points,
        lo,
        hi,
        facing,
        center,
    } = pose;
    let tw = j["width"].opt_u(3 * s)?;
    if tw < 3 * 32 {
        return fail("invalid composite width");
    }
    let passes = review_passes(j)?;
    let th = s * passes.len();
    dimensions(tw, th)?;
    let (film, materials) = review_assets(j, tw.div_ceil(3), s, m, &passes, tw * th)?;
    let mut sheet = Image::new(tw, th);
    let mut panels = vec![];
    let mut cams = vec![];
    for (i, name) in ["side", "q45", "front"].into_iter().enumerate() {
        let width = tw / 3 + usize::from(i < tw % 3);
        cams.push(camera(name, width, s, facing, &points, center))
    }
    let requested = j["height_fraction"].opt_f(0.70)?;
    if !(0.1..=0.98).contains(&requested) {
        return fail("height_fraction must be in 0.1..0.98");
    }
    let height = (hi.1 - lo.1).max(1e-8);
    let mut ppm = s as f64 * requested / height;
    for c in &cams {
        let half = points
            .iter()
            .flatten()
            .map(|p| (*p - center).dot(c.r).abs())
            .fold(1e-8, f64::max);
        ppm = ppm.min(c.w as f64 * 0.49 / half)
    }
    let mut x = 0;
    for mut c in cams {
        c.ppm = ppm;
        for (row_idx, pass) in passes.iter().enumerate() {
            sheet.paste(
                x,
                row_idx * s,
                &review_tile(
                    m,
                    &points,
                    &c,
                    materials.as_ref(),
                    &w,
                    Style::from(j, false),
                    film.as_ref(),
                    j["frame"].opt_u(0)?,
                    pass,
                ),
            );
        }
        panels.push(c.calibration(x));
        x += c.w;
        crate::tick()?
    }
    let doc = obj([
        ("H", num(s)),
        ("meters_per_unit", J::Num(j["meters_per_unit"].opt_f(1.)?)),
        ("floor", J::Num(lo.1)),
        ("height", J::Num(hi.1 - lo.1)),
        ("ortho_scale", J::Num(s as f64 / ppm)),
        (
            "matrix_coordinates",
            st(
                "row-major; glTF Y-up world; local panel pixels; origin upper left; add x0 for composite",
            ),
        ),
        (
            "basis_coordinates",
            st("right/up/centre in Blender Z-up, for mv_pose.py"),
        ),
        ("panels", arr(panels)),
    ]);
    let cp = Path::new(j["cameras"].s()?);
    if cp == out {
        return fail("distinct camera and PNG outputs required");
    }
    let calibration = || {
        let mut f = Output::new(cp)?;
        f.file.write_all(doc.dump().as_bytes())?;
        f.seal()
    };
    let image = || sheet.staged(out, None)?.seal();
    // Stage both files independently. Only the caller publishes, in PNG then JSON order.
    let (cameras, png) = if let Some(_permit) = crate::parallel::take_extra_permits(1).pop() {
        std::thread::scope(|scope| -> R<_> {
            let Ok(worker) = std::thread::Builder::new().spawn_scoped(scope, calibration) else {
                return Ok((calibration()?, image()?));
            };
            let png = image();
            Ok((
                worker
                    .join()
                    .map_err(|_| "camera output worker panicked")??,
                png?,
            ))
        })?
    } else {
        (calibration()?, image()?)
    };
    png.publish()?;
    if let Err(e) = cameras.publish() {
        let _ = std::fs::remove_file(out);
        return Err(e);
    }
    Ok(obj([
        ("width", num(tw)),
        ("height", num(th)),
        ("views", num(3)),
        ("passes", arr(passes.iter().map(|p| st(p)))),
        ("height_fraction", J::Num(height * ppm / s as f64)),
        ("textures", num(materials.as_ref().map_or(0, |v| v.count()))),
    ]))
}

fn render_sheet(
    m: &Model,
    j: &J,
    clip: &Clip,
    mut cam: Camera,
    s: usize,
    fps: f64,
    out: &Path,
) -> R<J> {
    let last = (clip.duration * fps).round() as usize;
    let phases = j["phases"].list()?;
    let mut frames = (0..=(clip.duration * 6. + 1e-5).floor() as usize)
        .map(|i| (i as f64 * fps / 6.).round() as usize)
        .collect::<std::collections::BTreeSet<_>>();
    frames.insert(last);
    let mut previous = None;
    for phase in phases {
        let f = phase["from"].u()?;
        if f > last || previous.is_some_and(|p| p >= f) {
            return fail("phase starts must increase inside the clip");
        }
        previous = Some(f);
        frames.insert(f);
        include_pose(&mut cam, &skin(m, &clip.world(m, f as f64 / fps)));
    }
    let frames = frames.into_iter().collect::<Vec<_>>();
    let count = frames.len();
    let cols = j["columns"].opt_u(6)?.min(count);
    if cols == 0 {
        return fail("columns must be positive");
    }
    let passes = review_passes(j)?;
    let tile_h = s * passes.len();
    let width = cols.checked_mul(s).ok_or("sheet width overflow")?;
    dimensions(width, tile_h)?;
    let rows = count.div_ceil(cols);
    let (film, materials) = review_assets(j, s, s, m, &passes, width * tile_h)?;
    let height = rows.checked_mul(tile_h).ok_or("sheet height overflow")?;
    if height > i32::MAX as usize {
        return fail("sheet exceeds PNG height limit");
    }
    let mut png = Png::new(out, width, height)?;
    let mut band = Image::new(width, tile_h);
    crate::parallel::ordered(
        count,
        workspace(m, 1, s) + film.as_ref().map_or(0, |f| f.working_bytes(s, s, &passes)),
        |i| {
            let frame = frames[i];
            let t = frame as f64 / fps;
            let world = clip.world(m, t);
            let pts = skin(m, &world);
            let mut tile_img = Image::new(s, tile_h);
            for (p_idx, pass) in passes.iter().enumerate() {
                let sub = review_tile(
                    m,
                    &pts,
                    &cam,
                    materials.as_ref(),
                    &world,
                    Style::from(j, false),
                    film.as_ref(),
                    frame,
                    pass,
                );
                tile_img.paste(0, p_idx * s, &sub);
            }
            let mut phase = "";
            for p in phases {
                if p["from"].u()? <= frame {
                    phase = p["name"].s()?
                }
            }
            tile_img.label(4, 4, &format!("F{frame}  {t:.2} S"));
            tile_img.label(4, 14, phase);
            Ok(tile_img)
        },
        |i, panel| {
            let col = i % cols;
            band.paste(col * s, 0, &panel);
            if col + 1 == cols || i + 1 == count {
                png.rows(&band)?;
                if i + 1 < count {
                    band = Image::new(width, tile_h)
                }
            }
            Ok(())
        },
    )?;
    png.finish()?;
    Ok(obj([("poses", num(count)), ("sample_fps", num(6))]))
}

#[allow(clippy::too_many_arguments)]
fn render_trails(
    m: &Model,
    j: &J,
    pose: ReviewPose,
    clip: &Clip,
    mut cam: Camera,
    s: usize,
    fps: f64,
    out: &Path,
) -> R<J> {
    let ReviewPose {
        w, points, lo, hi, ..
    } = pose;
    let list = j["markers"].list()?;
    let has_reference =
        j["tracks"] != J::Null || (j["views2d"] != J::Null && j["cameras"] != J::Null);
    let skeleton = if j["skeleton"] == J::Null {
        list.is_empty() && has_reference
    } else {
        j["skeleton"].flag()?
    };
    let mut bones = std::collections::BTreeSet::new();
    if skeleton || !j["groups"].list()?.is_empty() {
        for p in &m.meshes {
            bones.extend(p.binds.iter().map(|(i, _)| *i));
        }
    }
    let requested = j["groups"].list()?;
    if !requested.is_empty() {
        let mut filtered = std::collections::BTreeSet::new();
        for group in requested {
            let name = group.s()?;
            let custom = &j["bone_groups"][name];
            let mut matched = std::collections::BTreeSet::new();
            if *custom != J::Null {
                for b in custom.items()? {
                    matched.insert(m.id(b.s()?)?);
                }
            } else {
                let terms: &[&str] = match name {
                    "legs" => &[
                        "leg", "thigh", "shin", "foot", "toe", "calf", "hand", "paw", "upperarm",
                        "forearm",
                    ],
                    "tail" => &["tail"],
                    "head" => &["head", "neck", "jaw"],
                    _ => {
                        let custom = j["bone_groups"].obj().map(|g| g.keys().map(String::as_str));
                        return fail(&format!(
                            "unknown bone group '{name}'; define it in bone_groups{}",
                            crate::discovery::name_help(
                                name,
                                ["legs", "tail", "head"]
                                    .into_iter()
                                    .chain(custom.into_iter().flatten())
                            )
                        ));
                    }
                };
                for &id in &bones {
                    let n = m.names[id].to_ascii_lowercase();
                    if terms.iter().any(|t| n.contains(t)) {
                        matched.insert(id);
                    }
                }
            }
            if matched.is_empty() {
                return fail("bone group has no matching bones");
            }
            filtered.extend(matched);
        }
        bones = filtered;
    }
    let edges: Vec<_> = bones
        .iter()
        .filter_map(|&id| {
            std::iter::successors(m.parent[id], |i| m.parent[*i])
                .find(|i| bones.contains(i))
                .map(|p| (id, p))
        })
        .collect();
    if list.is_empty() && edges.is_empty() {
        return fail("no trail markers");
    }
    let mut marks = vec![];
    for a in list {
        if a["mesh_tip"] != J::Null {
            let node = m.id(a["mesh_tip"].s()?)?;
            let bone = m.id(a["bone"].s()?)?;
            let tip = points
                .iter()
                .zip(&m.meshes)
                .filter(|(_, p)| p.node == node)
                .flat_map(|(vs, _)| vs.iter())
                .max_by(|p, q| (**p - w[bone].1).len().total_cmp(&(**q - w[bone].1).len()))
                .ok_or("empty weapon mesh")?;
            marks.push((bone, w[bone].inv_dir(*tip - w[bone].1)));
            continue;
        }
        let (bone, offset) = if let Ok(name) = a.s() {
            (name, V::default())
        } else {
            (a["bone"].s()?, a["offset"].numbers::<3>()?.into())
        };
        marks.push((m.id(bone)?, offset))
    }
    let count = (clip.duration * fps).round() as usize + 1;
    let mut analysis = crate::trails::Analysis::new(m, j, count, fps, &clip.qa, &marks)?;
    let error_color = j["color_mode"].s().ok() == Some("error");
    let ticks = j["time_ticks"] == J::Bool(true);
    let interval = j["tick_interval_s"].opt_f((clip.duration / 5.).max(1. / fps))?;
    if interval <= 0. {
        return fail("tick_interval_s must be positive");
    }
    if ticks || (error_color && has_reference) {
        let mut positions = Vec::with_capacity(bones.len() + marks.len());
        for f in 0..count {
            let ws = clip.world(m, f as f64 / fps);
            positions.clear();
            positions.extend(bones.iter().map(|&i| ws[i].1));
            positions.extend(marks.iter().map(|&(i, off)| ws[i].pt(off)));
            include_pose(&mut cam, std::slice::from_ref(&positions));
        }
        if has_reference && j["hud"] != J::Bool(false) {
            let bar = ((s / 60).clamp(1, 4) * 14) as f64;
            cam.ppm *= (s as f64 - bar) / s as f64;
            cam.center = cam.center - cam.u * (bar * 0.5 / cam.ppm);
        }
    }
    let mut img = tile(m, &points, &cam, &w);
    for c in &mut img.rgb {
        *c = (*c as f64 * 0.65) as u8
    }
    let mut prev = vec![None; marks.len()];
    let colors = [
        [254, 171, 52],
        [91, 214, 230],
        [255, 101, 133],
        [159, 225, 116],
    ];
    crate::parallel::ordered(
        count,
        m.names.len() * 128,
        |frame| Ok(clip.world(m, frame as f64 / fps)),
        |frame, ws| {
            analysis.frame(frame, &ws)?;
            let age = frame as f64 / count.saturating_sub(1).max(1) as f64;
            let tint = [
                (48. + 207. * age) as u8,
                (128. - 72. * age) as u8,
                (214. - 133. * age) as u8,
            ];
            for &(id, p) in &edges {
                let (x, y, _) = cam.project(ws[id].1);
                let (u, v, _) = cam.project(ws[p].1);
                img.line(
                    (x, y),
                    (u, v),
                    if error_color {
                        analysis.color(id).unwrap_or(tint)
                    } else {
                        tint
                    },
                )
            }
            for (i, &(id, off)) in marks.iter().enumerate() {
                let (x, y, _) = cam.project(ws[id].pt(off));
                let c = if count == 1 {
                    colors[i % colors.len()]
                } else {
                    [
                        (50. + 205. * age) as u8,
                        (124. - 57. * age) as u8,
                        (249. - 186. * age) as u8,
                    ]
                };
                let c = if error_color {
                    analysis.color(id).unwrap_or(c)
                } else {
                    c
                };
                if let Some(old) = prev[i] {
                    img.line(old, (x, y), c)
                }
                img.put(x as i32, y as i32, c);
                prev[i] = Some((x, y))
            }
            Ok(())
        },
    )?;
    if let Ok(hit) = j["hit_frame"].u() {
        if hit >= count {
            return fail("hit frame outside clip");
        }
        let ws = clip.world(m, hit as f64 / fps);
        for &i in &bones {
            let (x, y, _) = cam.project(ws[i].1);
            img.put(x as i32, y as i32, [255, 245, 85])
        }
        for &(i, off) in &marks {
            let (x, y, _) = cam.project(ws[i].pt(off));
            img.line((x - 4., y), (x + 4., y), [255, 245, 85]);
            img.line((x, y - 4.), (x, y + 4.), [255, 245, 85])
        }
        img.label(4, 4, &format!("HIT F{hit}"));
    }
    let rotations = if j["rotation_axes"] == J::Bool(true) {
        let frame = j["hit_frame"].opt_u(count - 1)?;
        let ws = clip.world(m, frame as f64 / fps);
        let len = (hi - lo).len() * 0.09;
        for &(id, _) in &marks {
            let (x, y, _) = cam.project(ws[id].1);
            for (axis, color) in [
                (V(1., 0., 0.), [252, 60, 65]),
                (V::Y, [90, 240, 110]),
                (V(0., 0., 1.), [84, 146, 255]),
            ] {
                let (u, v, _) = cam.project(ws[id].1 + ws[id].dir(axis).unit() * len);
                img.line((x, y), (u, v), color)
            }
        }
        marks
            .iter()
            .map(|(id, _)| {
                obj([
                    ("bone", st(&m.names[*id])),
                    (
                        "local_quaternion",
                        nums(clip.pose(m, frame as f64 / fps)[*id].q.a()),
                    ),
                ])
            })
            .collect()
    } else {
        vec![]
    };
    let mut result = obj([
        ("samples", num(count)),
        ("fps", J::Num(fps)),
        ("duration_s", J::Num(clip.duration)),
        ("rotations", arr(rotations)),
        ("markers", num(marks.len())),
        ("skeleton_edges", num(edges.len())),
    ]);
    let peak = analysis.worst.filter(|(v, _)| *v > 1e-6).map(|(_, f)| f);
    analysis.finish(m, j, &clip.qa, count, &mut result)?;
    let hud = j["hud"]
        .flag()
        .unwrap_or(result["overall_accuracy_pct"] != J::Null);
    let strip = if hud {
        crate::trails::hud(&mut img, &result)?
    } else {
        0
    };
    if ticks
        && let Some((id, off)) = marks
            .first()
            .copied()
            .or_else(|| edges.first().map(|&(id, _)| (id, V::default())))
    {
        let hit = j["hit_frame"].u().ok();
        let step = (interval * fps).round().max(1.) as usize;
        let mut occupied = vec![];
        let mut seen = std::collections::BTreeSet::new();
        for f in peak
            .into_iter()
            .chain(hit)
            .chain((0..count).step_by(step))
            .chain([count - 1])
        {
            if !seen.insert(f) {
                continue;
            }
            let t = f as f64 / fps;
            let (x, y, _) = cam.project(clip.world(m, t)[id].pt(off));
            if !(0.0..s as f64).contains(&x) || !(0.0..(s - strip) as f64).contains(&y) {
                continue;
            }
            let prefix = match (Some(f) == peak, Some(f) == hit) {
                (true, true) => "MAX HIT ",
                (true, false) => "MAX ",
                (false, true) => "HIT ",
                _ => "",
            };
            let label = format!("{prefix}{t:.2}s");
            let width = label.len() * 6 + 2;
            if width > s {
                continue;
            }
            let lx = (x as usize + 3).min(s - width);
            img.line((x - 1., y), (x + 1., y), [255, 255, 255]);
            img.put(x as i32, y as i32 - 1, [255, 255, 255]);
            img.put(x as i32, y as i32 + 1, [255, 255, 255]);
            for dy in [-8, 3, -16, 11] {
                let ly = (y as i32 + dy).clamp(0, (s - strip - 7) as i32) as usize;
                if occupied
                    .iter()
                    .any(|&(a, b, w)| lx < a + w && a < lx + width && ly < b + 7 && b < ly + 7)
                {
                    continue;
                }
                for row in ly..ly + 7 {
                    for col in lx..lx + width {
                        img.put(col as i32, row as i32, [36, 39, 43])
                    }
                }
                img.label(lx + 1, ly + 1, &label);
                occupied.push((lx, ly, width));
                break;
            }
        }
    }
    let (img, video_samples) = if j["video"] != J::Null {
        crate::video::exposure(j, img, fps)?
    } else {
        (img, 0)
    };
    img.save(out)?;
    if crate::gate::is_gate(j) {
        let mut issues = Vec::new();
        let mut overall = "PASS";
        if let Ok(parts) = result["parts"].obj() {
            for (pname, p) in parts {
                if let Ok(reproj) = p["max_reproj_px"].f()
                    && reproj > 12.0
                {
                    overall = "WARN";
                    let pf = p["max_reproj_frame"].u().unwrap_or(0);
                    issues.push(crate::gate::GateIssue::target(
                        "reproj_error_px",
                        pname,
                        reproj,
                        reproj,
                        pf,
                        vec![pf],
                        None,
                    ));
                }
                if let Ok(dir) = p["max_dir_error_deg"].f()
                    && dir > 12.0
                {
                    overall = "WARN";
                    let pf = p["max_dir_frame"].u().unwrap_or(0);
                    issues.push(crate::gate::GateIssue::target(
                        "bone_dir_error_deg",
                        pname,
                        dir,
                        dir,
                        pf,
                        vec![pf],
                        None,
                    ));
                }
            }
        }
        let cs = &result["dynamics"]["com_support"];
        if let Ok(falls) = cs["fall_frames"].items()
            && !falls.is_empty()
            && j["allow_fall"] != J::Bool(true)
        {
            overall = "FAIL";
            let frames: Vec<usize> = falls.iter().filter_map(|x| x["frame"].u().ok()).collect();
            let max_tilt = falls
                .iter()
                .filter_map(|x| x["spine_tilt_deg"].f().ok())
                .fold(0.0, f64::max);
            let pf = *frames.first().unwrap_or(&0);
            issues.push(crate::gate::GateIssue::target(
                "fall",
                "root",
                100.0 + max_tilt,
                max_tilt,
                pf,
                frames,
                None,
            ));
        }
        return Ok(crate::gate::build_gate_report(
            overall,
            [0, count.saturating_sub(1)],
            issues,
            crate::gate::max_issues(j),
        ));
    }
    result["video_samples"] = num(video_samples);
    Ok(result)
}
fn workspace(m: &Model, cols: usize, s: usize) -> usize {
    m.meshes.iter().map(|p| p.verts.len()).sum::<usize>() * 80 + s * s * (12 + 6 * cols)
}
#[allow(clippy::too_many_arguments)]
fn compare(
    m: &Model,
    j: &J,
    s: usize,
    f: V,
    points: &[Vec<V>],
    center: V,
    fps: f64,
    out: &Path,
) -> R<J> {
    let clips = j["clips"].items()?;
    if clips.is_empty() || clips.len() > 16 || !s.is_multiple_of(2) {
        return fail("compare needs 1..16 clips and even size");
    }
    let width = s * clips.len();
    // up to the old 8-megapixel frame as before; past it the frame's working memory decides
    if width * 2 * s > 8_388_608 {
        crate::dynamics::check_track_size(
            "compare frame pixels (size x clips x 2 size)",
            (width * 2 * s) as f64,
            12,
            "lower size or the clip count",
        )?;
    }
    let mut video_columns = vec![];
    let mut overlays = std::collections::BTreeMap::new();
    let mut rig_columns = vec![];
    let mut rigs = vec![];
    let mut labels = vec![];
    for (col, item) in clips.iter().enumerate() {
        if item["video"] != J::Null {
            if item["clip"] != J::Null || item["model"] != J::Null {
                return fail("choose video or a GLB clip per column");
            }
            let v = crate::video::Video::open(item, s, fps)?;
            video_columns.push((col, v));
            labels.push(item["label"].s().unwrap_or("H3").to_string());
        } else {
            if item["overlay"] != J::Null {
                let spec = &item["overlay"];
                let cams = crate::input_doc(spec, "cameras")?;
                let panel = crate::stages::panel(&cams, spec["panel"].s()?)?;
                let video = crate::video::Video::open_panel(
                    spec,
                    s,
                    fps,
                    Some([panel["x0"].opt_u(0)?, panel["w"].u()?]),
                )?;
                let alpha = spec["alpha"].opt_f(0.55)?;
                if !(0.0..=1.).contains(&alpha) {
                    return fail("overlay alpha outside 0..1");
                }
                let skeleton = spec["skeleton"].flag().unwrap_or(true);
                let matrix = crate::silhouette::calibration(panel, cams["H"].f()?, &video)?;
                let mut cam = camera("front", s, s, f, points, center);
                let axis = |r: [f64; 4]| V(r[0], r[1], r[2]).unit();
                cam.r = axis(matrix[0]);
                cam.u = -axis(matrix[1]);
                cam.back = cam.r.cross(cam.u).unit();
                cam.projection = Some(matrix);
                overlays.insert(
                    col,
                    (
                        cam,
                        alpha,
                        skeleton && spec["diff_silhouette"] != J::Bool(true),
                    ),
                );
                video_columns.push((col, video));
            }
            rig_columns.push(col);
            rigs.push(item.clone());
            labels.push(
                item["label"]
                    .s()
                    .or_else(|_| item.s())
                    .or_else(|_| item["clip"].s())?
                    .to_string(),
            )
        }
    }
    let passes = review_passes(j)?;
    let (film, materials) = review_assets(j, s, s, m, &passes, width * 2 * s)?;
    let takes = Take::many(m, &rigs, Path::new(j["model"].s()?))?;
    let mut cams = [
        camera("game", s, s, f, points, center),
        camera("side", s, s, f, points, center),
    ];
    let clip_duration = takes.iter().map(|c| c.clip.duration).fold(0., f64::max);
    let duration = video_columns
        .iter()
        .map(|(_, v)| (v.frames.len() - 1) as f64 / fps)
        .fold(clip_duration, f64::max);
    let count = (duration * fps).round() as usize + 1;
    for take in &takes {
        let initial = cams;
        crate::parallel::ordered(
            (take.clip.duration * fps).ceil() as usize + 1,
            workspace(m, 0, s),
            |i| {
                let verts = skin(m, &take.world(m, i as f64 / fps));
                let mut c = initial;
                for cam in &mut c {
                    include_pose(cam, &verts)
                }
                Ok([c[0].ppm, c[1].ppm])
            },
            |_, ppm| {
                for (c, v) in cams.iter_mut().zip(ppm) {
                    c.ppm = c.ppm.min(v)
                }
                Ok(())
            },
        )?;
    }
    // Rasterize the header once. A clean speed label is added after spooling, so the two passes share exact poses.
    let headers = [1., 0.5].map(|speed| {
        let height = (s / 12).clamp(12, 26).min(s / 3);
        ["GAME", "SIDE"].map(|row| {
            let mut header = Image::new(width, 2 * height + 4);
            for (col, label) in labels.iter().enumerate() {
                let mut tile = Image::new(s, header.h);
                tile.rgb
                    .as_chunks_mut::<3>()
                    .0
                    .iter_mut()
                    .for_each(|p| p.copy_from_slice(&[22, 26, 32]));
                crate::text::sized(&mut tile, 3, 0, label, height);
                let view = if row == "GAME" && overlays.contains_key(&col) {
                    clips[col]["overlay"]["panel"].s().unwrap_or("OVERLAY")
                } else if rig_columns.contains(&col) {
                    row
                } else {
                    clips[col]["panel"].s().unwrap_or("VIDEO")
                };
                crate::text::sized(&mut tile, 3, height, &format!("{speed}x  {view}"), height);
                header.paste(col * s, 0, &tile)
            }
            header
        })
    });
    let mut replay = crate::replay::Replay::new()?;
    let temp = Output::new(out)?;
    let encoder = crate::media::codec_for(
        j["codec"].s().unwrap_or("mpeg4"),
        width,
        2 * s,
        crate::system::default_renderer() != "cpu",
        crate::media::EncodingProfile::Quality,
    )?;
    let mut enc = Command::new(crate::media::ffmpeg())
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-nostdin",
            "-f",
            "rawvideo",
            "-pixel_format",
            "rgb24",
            "-video_size",
            &format!("{}x{}", width, 2 * s),
            "-framerate",
            &fps.to_string(),
            "-i",
            "pipe:0",
            "-an",
            "-filter_threads",
            "1",
            "-c:v",
        ])
        .args(encoder)
        .args([
            "-threads", "1", "-bf", "0", "-pix_fmt", "yuv420p", "-f", "mp4", "-y",
        ])
        .arg(&temp.tmp)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .map_err(crate::media::launch_error)?;
    crate::media::mark_encoder(encoder);
    if let Err(e) = crate::system::encoder(&enc) {
        let _ = enc.kill();
        let _ = enc.wait();
        return Err(e);
    }
    eprintln!(
        "{}",
        obj([
            ("event", st("encoder_started")),
            ("pid", num(enc.id() as usize))
        ])
        .dump()
    );
    let skin_ids: std::collections::BTreeSet<_> = m
        .meshes
        .iter()
        .flat_map(|p| p.binds.iter().map(|b| b.0))
        .collect();
    let encode = (|| -> R<usize> {
        let pipe = enc.stdin.as_mut().ok_or("missing encoder pipe")?;
        crate::parallel::ordered(
            count,
            workspace(m, clips.len(), s)
                + film.as_ref().map_or(0, |f| f.working_bytes(s, s, &passes)),
            |i| {
                let mut canvas = Image::new(width, 2 * s);
                let t = i as f64 / fps;
                for (&col, take) in rig_columns.iter().zip(&takes) {
                    let world = take.world(m, t.min(take.clip.duration));
                    let verts = skin(m, &world);
                    for (row, c) in cams.iter().enumerate() {
                        if row == 0
                            && let Some((cam, _, skeleton)) = overlays.get(&col)
                        {
                            if clips[col]["overlay"]["diff_silhouette"] == J::Bool(true) {
                                let mask = crate::silhouette::raster(
                                    &m.meshes,
                                    &verts,
                                    cam.projection.as_ref().unwrap(),
                                    s,
                                    [0, 0, s, s],
                                );
                                for (y, samples) in mask.chunks_exact(s).enumerate() {
                                    let start = 3 * (y * width + col * s);
                                    for (value, pixel) in samples
                                        .iter()
                                        .zip(canvas.rgb[start..].as_chunks_mut::<3>().0.iter_mut())
                                    {
                                        pixel.fill(*value);
                                    }
                                }
                                continue;
                            }
                            let mut img = tile(m, &verts, cam, &world);
                            if *skeleton {
                                for &i in &skin_ids {
                                    if let Some(parent) =
                                        m.parent[i].filter(|p| skin_ids.contains(p))
                                    {
                                        let a = cam.project(world[i].1);
                                        let b = cam.project(world[parent].1);
                                        if a.0.is_finite() && b.0.is_finite() {
                                            img.line((a.0, a.1), (b.0, b.1), [0, 255, 255])
                                        }
                                    }
                                }
                            }
                            canvas.paste(col * s, 0, &img);
                            continue;
                        }
                        canvas.paste(
                            col * s,
                            row * s,
                            &review_tile(
                                m,
                                &verts,
                                c,
                                materials.as_ref(),
                                &world,
                                Style::from(j, false),
                                film.as_ref(),
                                i,
                                &passes[0],
                            ),
                        )
                    }
                }
                Ok(canvas)
            },
            |i, mut frame| {
                for (col, video) in &mut video_columns {
                    let source = video.frames[i.min(video.frames.len() - 1)];
                    let (pad, scaled) = (video.pad, video.scaled);
                    let sample = video.at(source)?;
                    if let Some((_, alpha, _)) = overlays.get(col) {
                        let spec = &clips[*col]["overlay"];
                        if spec["diff_silhouette"] == J::Bool(true) {
                            let mask =
                                crate::silhouette::foreground(sample, pad, scaled, spec, false)?;
                            let mut tile = Image::new(s, s);
                            let (mut intersection, mut union) = (0, 0);
                            for (i, pixel) in tile.rgb.as_chunks_mut::<3>().0.iter_mut().enumerate()
                            {
                                let k = 3 * ((i / s) * width + *col * s + i % s);
                                let mesh = (pad.0..pad.0 + scaled.0).contains(&(i % s))
                                    && (pad.1..pad.1 + scaled.1).contains(&(i / s))
                                    && frame.rgb[k] != 0;
                                let src = mask[i] != 0;
                                intersection += usize::from(mesh && src);
                                union += usize::from(mesh || src);
                                let color = match (mesh, src) {
                                    (true, true) => [60, 215, 95],
                                    (false, true) => [245, 70, 70],
                                    (true, false) => [75, 145, 250],
                                    (false, false) => {
                                        std::array::from_fn(|k| sample.rgb[3 * i + k] / 3)
                                    }
                                };
                                pixel.copy_from_slice(&color);
                            }
                            let pct = if union == 0 {
                                100.
                            } else {
                                100. * intersection as f64 / union as f64
                            };
                            crate::text::sized(
                                &mut tile,
                                3,
                                s.saturating_sub(16),
                                &format!("IOU {pct:.0}%"),
                                14,
                            );
                            frame.paste(*col * s, 0, &tile);
                            continue;
                        }
                        for y in 0..s {
                            let start = (y * width + *col * s) * 3;
                            for (fg, bg) in frame.rgb[start..start + s * 3]
                                .as_chunks_mut::<3>()
                                .0
                                .iter_mut()
                                .zip(
                                    sample.rgb[y * s * 3..(y + 1) * s * 3]
                                        .as_chunks::<3>()
                                        .0
                                        .iter(),
                                )
                            {
                                if *fg == [42, 48, 57] {
                                    *fg = *bg;
                                } else if *fg != [0, 255, 255] {
                                    for k in 0..3 {
                                        fg[k] = (fg[k] as f64 * alpha + bg[k] as f64 * (1. - alpha))
                                            .round()
                                            as u8
                                    }
                                }
                            }
                        }
                        continue;
                    }
                    frame.paste(*col * s, 0, sample);
                    frame.paste(*col * s, s, sample)
                }
                replay.store(&frame.rgb)?;
                label_movie(&mut frame, &headers[0], s);
                pipe.write_all(&frame.rgb)?;
                Ok(())
            },
        )?;
        replay.rewind()?;
        let mut frame = Image::new(width, 2 * s);
        let mut total = count;
        let slow_count = (duration * fps * 2.).round() as usize + 1;
        for i in 0..count {
            crate::system::check_canceled()?;
            replay.next(&mut frame.rgb)?;
            label_movie(&mut frame, &headers[1], s);
            for _ in 0..2.min(slow_count.saturating_sub(i * 2)) {
                pipe.write_all(&frame.rgb)?;
                total += 1
            }
            crate::tick()?;
        }
        Ok(total)
    })();
    drop(enc.stdin.take());
    if encode.is_err() {
        let _ = enc.kill();
    }
    let status = enc.wait()?;
    eprintln!(
        "{}",
        obj([
            ("event", st("encoder_finished")),
            ("pid", num(enc.id() as usize))
        ])
        .dump()
    );
    let frames = encode?;
    if !status.success() {
        return crate::fail_hint(format!("ffmpeg exit {status}"), crate::media::FF_HINT);
    }
    temp.finish()?;
    Ok(obj([
        ("frames", num(frames)),
        ("rendered_frames", num(count)),
        ("encoder", st(encoder[0])),
        ("replay_bytes", num(replay.bytes as usize)),
        ("width", num(width)),
        ("height", num(2 * s)),
        ("fps", J::Num(fps)),
    ]))
}

fn label_movie(frame: &mut Image, headers: &[Image; 2], s: usize) {
    frame.paste(0, 0, &headers[0]);
    frame.paste(0, s, &headers[1]);
}
