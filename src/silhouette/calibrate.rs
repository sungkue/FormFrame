use super::mask::*;
use crate::{R, fail, json::*, math::*, model::*, video::Video};
use std::{collections::BTreeMap, path::Path};
pub fn calibrate(m: &Model, j: &J) -> R<J> {
    use crate::render_types::Camera;
    let fps = crate::tracks::rate(&j["fps"], 30.)?;
    let clip = crate::rig::idle(m)?;
    let c = m.clip(j["clip"].s().unwrap_or(&clip))?;
    let w = c.world(m, j["frame"].opt_u(0)? as f64 / fps);
    let verts: Vec<_> = m.meshes.iter().map(|mesh| mesh.skin(&w)).collect();
    let (lo, hi) = bounds(&verts)?;
    let center = (lo + hi) * 0.5;
    let (width, h) = Video::dimensions(Path::new(j["video"].s()?))?;
    let mut cams = crate::input_doc(j, "cameras")?;
    if cams == J::Null {
        let facing = facing(m, &m.world(&m.rest), j)?;
        let mut panels = vec![];
        let mut x = 0;
        for (i, name) in ["side", "q45", "front"].into_iter().enumerate() {
            let width = width / 3 + usize::from(i < width % 3);
            panels
                .push(crate::render::camera(name, width, h, facing, &verts, center).calibration(x));
            x += width;
        }
        cams = obj([
            ("panels", arr(panels)),
            ("H", num(h)),
            ("meters_per_unit", J::Num(j["meters_per_unit"].opt_f(1.)?)),
            ("height", J::Num(hi.1 - lo.1)),
            ("floor", J::Num(lo.1)),
        ]);
    }
    if j["meters_per_unit"] != J::Null {
        if j["meters_per_unit"].f()? <= 0. {
            return fail("meters_per_unit must be positive");
        }
        cams["meters_per_unit"] = j["meters_per_unit"].clone()
    }
    let mut spec = j.clone();
    let video_frame = j["video_frame"].opt_u(0)?;
    spec["source_frames"] = arr([num(video_frame)]);
    spec["cameras"] = cams.clone();
    let levels = pyramid(j)?;
    // one panel's raster and score buffers at the finest level (the workspace estimate below)
    let finest = *levels.last().unwrap();
    crate::dynamics::check_track_size(
        "calibrate-camera raster (side^2 px at the finest pyramid level)",
        (finest * finest) as f64,
        12,
        "lower the pyramid sides",
    )?;
    let mut params = BTreeMap::new();
    let mut reports = obj([]);
    let mut before = vec![];
    let mut after = vec![];
    let mut output = cams["panels"].items()?.to_vec();
    let yaw = j["max_yaw_deg"].opt_f(18.)?;
    let pitch = j["max_pitch_deg"].opt_f(12.)?;
    let scale_range = j["max_scale_pct"].opt_f(35.)? / 100.;
    for &size in &levels {
        spec["work_size"] = num(size);
        let reference = Reference::read(&spec, 1, fps, false)?;
        let previous = std::mem::take(&mut params);
        crate::parallel::ordered(
            reference.panels.len(),
            size * size * 12 + verts.iter().map(|v| v.len() * 32).sum::<usize>(),
            |index| {
                let panel = &reference.panels[index];
                let idx = cams["panels"]
                    .items()?
                    .iter()
                    .position(|v| v["name"].s().ok() == Some(&panel.name))
                    .ok_or("missing panel")?;
                let original = &cams["panels"].items()?[idx];
                let width = original["w"].u()?;
                let mat = crate::stages::projection(original, h as f64)?;
                let axis = |row: [f64; 4]| V(row[0], row[1], row[2]);
                let ppm = axis(mat[0]).len();
                let r = axis(mat[0]).unit();
                let u = -axis(mat[1]).unit();
                if ppm < 1e-9
                    || (ppm - axis(mat[1]).len()).abs() > ppm * 1e-5
                    || r.dot(u).abs() > 1e-6
                    || mat[2] != [0., 0., 0., 1.]
                {
                    return fail("calibration requires an orthographic camera");
                }
                let back = r.cross(u).unit();
                let origin = r * ((width as f64 * 0.5 - mat[0][3]) / ppm)
                    + u * ((mat[1][3] - h as f64 * 0.5) / ppm)
                    + back * center.dot(back);
                let camera = |v: [f64; 5]| {
                    let rot =
                        crate::kinematics::axis(V::Y, v[3]) * crate::kinematics::axis(r, v[4]);
                    let (r, u) = (rot.rot(r), rot.rot(u));
                    let ppm = ppm * v[2];
                    Camera {
                        name: "",
                        projection: None,
                        r,
                        u,
                        back: r.cross(u),
                        center: origin - r * (v[0] / ppm) + u * (v[1] / ppm),
                        ppm,
                        w: width,
                        h,
                    }
                };
                let bits = &panel.frames[0];
                let target = Target::new(bits, size);
                let Some((tc, te)) = moments(bits, size) else {
                    return fail("empty calibration reference foreground");
                };
                let render = |v| {
                    let cam = camera(v);
                    let offset = cam.project(V::default());
                    let sx = cam.ppm * panel.scale.0;
                    let sy = -cam.ppm * panel.scale.1;
                    let p = [
                        [
                            sx * cam.r.0,
                            sx * cam.r.1,
                            sx * cam.r.2,
                            offset.0 * panel.scale.0 + panel.viewport[0] as f64,
                        ],
                        [
                            sy * cam.u.0,
                            sy * cam.u.1,
                            sy * cam.u.2,
                            offset.1 * panel.scale.1 + panel.viewport[1] as f64,
                        ],
                        [0., 0., 0., 1.],
                    ];
                    raster(&m.meshes, &verts, &p, size, panel.viewport)
                };
                let initial = [0., 0., 1., 0., 0.];
                let mut state = previous.get(&panel.name).copied().unwrap_or(initial);
                let v = &mut state;
                let initial_mask = packed(&render(initial));
                let quality = |v| target.score(&render(v), size);
                let clamp = |x: f64| x.clamp((1. - scale_range).max(0.001), 1. + scale_range);
                let mut best = quality(*v);
                let mut candidate = *v;
                if let Some((_, extent)) = moments(&packed(&render(candidate)), size) {
                    candidate[2] =
                        clamp(candidate[2] * ((te[0] * te[1]) / (extent[0] * extent[1])).sqrt());
                }
                let rc = moments(&packed(&render(candidate)), size)
                    .map(|m| m.0)
                    .unwrap_or_else(|| {
                        let (x, y, _) = camera(candidate).project(center);
                        [
                            x * panel.scale.0 + panel.viewport[0] as f64,
                            y * panel.scale.1 + panel.viewport[1] as f64,
                        ]
                    });
                candidate[0] += (tc[0] - rc[0]) / panel.scale.0;
                candidate[1] += (tc[1] - rc[1]) / panel.scale.1;
                let q = quality(candidate);
                if q > best {
                    best = q;
                    *v = candidate
                }
                for fraction in [0.5, 0.25, 0.125, 0.0625, 0.03125, 0.015625] {
                    for _ in 0..3 {
                        let previous = best;
                        for (k, delta) in [8., 8., scale_range, yaw, pitch].into_iter().enumerate()
                        {
                            let base = *v;
                            for sign in [-1., 1.] {
                                crate::system::check_canceled()?;
                                let mut next = base;
                                next[k] += sign * delta * fraction;
                                next[2] = clamp(next[2]);
                                next[3] = next[3].clamp(-yaw, yaw);
                                next[4] = next[4].clamp(-pitch, pitch);
                                let q = quality(next);
                                if q > best + 1e-10 {
                                    *v = next;
                                    best = q
                                }
                            }
                        }
                        if previous == best {
                            break;
                        }
                    }
                }
                let final_data = if size == *levels.last().unwrap() {
                    let final_mask = packed(&render(*v));
                    let drift = |mask: &[u64]| {
                        let [x, y] = shift(mask, bits, size, panel.scale);
                        J::Num(x.hypot(y))
                    };
                    let a = iou(&initial_mask, bits) * 100.;
                    let b = iou(&final_mask, bits) * 100.;
                    let report = obj([
                        ("iou_before_pct", J::Num(a)),
                        ("iou_after_pct", J::Num(b)),
                        ("shift_before_px", drift(&initial_mask)),
                        ("shift_after_px", drift(&final_mask)),
                        ("scale_ratio", J::Num(v[2])),
                        ("yaw_delta_deg", J::Num(v[3])),
                        ("pitch_delta_deg", J::Num(v[4])),
                    ]);
                    let calibrated = camera(*v).calibration(original["x0"].opt_u(0)?);
                    Some((a, b, report, calibrated))
                } else {
                    None
                };
                Ok((idx, panel.name.clone(), state, final_data))
            },
            |_, (idx, name, state, data)| {
                if let Some((a, b, report, calibrated)) = data {
                    before.push(a);
                    after.push(b);
                    reports[&name] = report;
                    for (key, value) in calibrated.obj()? {
                        if key != "name" {
                            output[idx][key] = value.clone()
                        }
                    }
                }
                params.insert(name, state);
                Ok(())
            },
        )?;
    }
    cams["panels"] = arr(output);
    crate::batch::save(Path::new(j["output"].s()?), &cams)?;
    // a panel is aligned when `score` would pass it: the silhouette_shift_px and silhouette_iou_pct bounds
    let shift_target = crate::quality::warn_bound("silhouette_shift_px")?;
    let iou_target = crate::quality::warn_bound("silhouette_iou_pct")?;
    let mut warnings = vec![];
    if let J::Obj(panels) = &mut reports {
        for (name, r) in panels {
            let (shift, iou) = (r["shift_after_px"].f()?, r["iou_after_pct"].f()?);
            let reached = shift <= shift_target && iou >= iou_target;
            r["target_reached"] = J::Bool(reached);
            if !reached {
                warnings.push(st(&format!(
                    "calibrate-camera panel '{name}': after calibration the silhouette is {shift:.1} px off (score warns above {shift_target} px) with IoU {iou:.1} % (warns below {iou_target} %); the search stopped at max_yaw_deg, max_pitch_deg or max_scale_pct, or video_frame shows a pose the model's clip does not, so widen those limits or pick a matching video_frame"
                )));
            }
        }
    }
    Ok(obj([
        ("output", j["output"].clone()),
        ("video_frame", num(video_frame)),
        ("target_reached", J::Bool(warnings.is_empty())),
        ("shift_target_px", J::Num(shift_target)),
        ("iou_target_pct", J::Num(iou_target)),
        ("warnings", arr(warnings)),
        ("panels", reports),
        ("mean_iou_before_pct", J::Num(mean(&before))),
        ("mean_iou_after_pct", J::Num(mean(&after))),
    ]))
}
