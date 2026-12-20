use super::build::orient_from_y;
use super::spec::is_known_joint_name;
use super::types::*;
use super::units::solve_rotation;
use crate::discovery::suggest_closest;
use crate::{J, R, V, arr, fail_hint, num, obj, st};
use std::collections::BTreeMap;

pub fn build_humanoid_skeleton(
    sk: &SkeletonSpec,
    units: &UnitContext,
    custom_head_r: Option<f64>,
) -> R<LayoutSkeleton> {
    let h = units.height_m.ok_or_else(|| {
        Box::new(crate::HintError {
            error: "humanoid skeleton requires units.H".into(),
            hint: "Set \"units\": {\"H\": \"1.78m\"}.".into(),
            did_you_mean: None,
        }) as Box<dyn std::error::Error + Send + Sync>
    })?;
    let hd = units.head_m.unwrap_or(h / units.heads.max(1.0));
    let gy = sk.ground_y;

    let (pelvis_f, spine_f, chest_f, neck_f, head_f, shoulder_hw_f, hip_hw_f, arm_len_f) =
        match units.proportion {
            ProportionPreset::Real7_5 => (0.52, 0.61, 0.74, 0.835, 0.885, 0.118, 0.056, 0.33),
            ProportionPreset::Hero8 => (0.535, 0.625, 0.755, 0.85, 0.895, 0.132, 0.058, 0.345),
            ProportionPreset::Stylized6 => (0.49, 0.585, 0.71, 0.80, 0.855, 0.112, 0.055, 0.31),
            ProportionPreset::Chibi3 => (0.36, 0.45, 0.56, 0.64, 0.68, 0.105, 0.055, 0.23),
        };

    let ov = |name: &str, def: V| sk.joint_overrides.get(name).copied().unwrap_or(def);

    let pelvis_p = ov("pelvis", V(0.0, gy + pelvis_f * h, 0.0));
    let spine_p = ov("spine", V(0.0, gy + spine_f * h, -0.006 * h));
    let chest_p = ov("chest", V(0.0, gy + chest_f * h, 0.0));
    let neck_p = ov("neck", V(0.0, gy + neck_f * h, -0.004 * h));
    let head_p = ov("head", V(0.0, gy + head_f * h, 0.0));
    let head_top = ov("head_tip", V(0.0, gy + h, 0.0));

    let chest_hw = sk
        .shoulder_width
        .or(sk.chest_width)
        .map_or(shoulder_hw_f * h, |w| w * 0.5);
    let pelvis_hw = sk
        .pelvis_width
        .map_or(hip_hw_f * h, |w| (w * 0.34).max(0.04 * h));

    let drop_deg = sk.arm_drop_deg.unwrap_or(match sk.pose {
        RestPoseKind::TPose => 4.0,
        RestPoseKind::APose => 34.0,
        RestPoseKind::Stand => 66.0,
    });
    let drop_rad = drop_deg.to_radians();
    let arm_dir_l = V(drop_rad.cos(), -drop_rad.sin(), 0.015).unit();
    let ua_len = arm_len_f * h * 0.45;
    let fa_len = arm_len_f * h * 0.40;
    let ha_len = arm_len_f * h * 0.18;

    let mut joints = BTreeMap::new();
    let mut order = Vec::new();
    let mut landmarks = BTreeMap::new();
    let mut anchors = BTreeMap::new();

    let mut push_bone = |name: &str, parent: Option<&str>, head: V, tail: V, r_hint: f64| {
        order.push(name.to_owned());
        landmarks.insert(name.to_owned(), head);
        joints.insert(
            name.to_owned(),
            BoneJoint {
                name: name.to_owned(),
                parent: parent.map(str::to_owned),
                head,
                tail,
                radius_hint: r_hint,
            },
        );
    };

    let head_r = custom_head_r.unwrap_or(0.45 * hd);
    let torso_r = sk.chest_width.map_or(0.45 * hd, |w| w * 0.45);
    let hip_r = sk.pelvis_width.map_or(0.42 * hd, |w| w * 0.45);
    push_bone("pelvis", None, pelvis_p, spine_p, hip_r);
    push_bone("spine", Some("pelvis"), spine_p, chest_p, torso_r * 0.90);
    push_bone("chest", Some("spine"), chest_p, neck_p, torso_r);
    push_bone("neck", Some("chest"), neck_p, head_p, 0.22 * hd);
    push_bone("head", Some("neck"), head_p, head_top, head_r);

    let mut extra_landmarks = Vec::new();
    for left in [true, false] {
        let s = if left { 1.0 } else { -1.0 };
        let suf = if left { "L" } else { "R" };
        let dir = V(arm_dir_l.0 * s, arm_dir_l.1, arm_dir_l.2);

        let sh = ov(
            &format!("upper_arm.{suf}"),
            V(chest_hw * s, neck_p.1 - 0.025 * h, 0.0),
        );
        let el = ov(
            &format!("forearm.{suf}"),
            sh + dir * ua_len + V(0.0, 0.0, -0.008 * h),
        );
        let fa_dir = if sk.pose == RestPoseKind::Stand {
            V(dir.0 * 0.55, dir.1 * 0.92, 0.26).unit()
        } else {
            V(dir.0 * 0.96, dir.1, 0.06).unit()
        };
        let ha = ov(&format!("hand.{suf}"), el + fa_dir * fa_len);
        let hand_axis = if (ha - el).len() > 1e-6 {
            (ha - el).unit()
        } else {
            fa_dir
        };
        let tip = ov(&format!("hand_tip.{suf}"), ha + hand_axis * ha_len);

        push_bone(
            &format!("upper_arm.{suf}"),
            Some("chest"),
            sh,
            el,
            0.24 * hd,
        );
        push_bone(
            &format!("forearm.{suf}"),
            Some(&format!("upper_arm.{suf}")),
            el,
            ha,
            0.20 * hd,
        );
        push_bone(
            &format!("hand.{suf}"),
            Some(&format!("forearm.{suf}")),
            ha,
            tip,
            0.16 * hd,
        );
        extra_landmarks.push((format!("hand_tip.{suf}"), tip));

        let th = ov(
            &format!("thigh.{suf}"),
            V(pelvis_hw * s, pelvis_p.1 - 0.03 * h, 0.0),
        );
        let kn = ov(
            &format!("shin.{suf}"),
            V(pelvis_hw * 1.04 * s, gy + 0.275 * h, 0.008 * h),
        );
        let ft = ov(
            &format!("foot.{suf}"),
            V(pelvis_hw * 1.06 * s, gy + 0.048 * h, -0.005 * h),
        );
        let toe = ov(
            &format!("toe.{suf}"),
            V(pelvis_hw * 1.06 * s, gy + 0.016 * h, 0.075 * h),
        );

        push_bone(&format!("thigh.{suf}"), Some("pelvis"), th, kn, 0.34 * hd);
        push_bone(
            &format!("shin.{suf}"),
            Some(&format!("thigh.{suf}")),
            kn,
            ft,
            0.25 * hd,
        );
        push_bone(
            &format!("foot.{suf}"),
            Some(&format!("shin.{suf}")),
            ft,
            toe,
            0.20 * hd,
        );
        extra_landmarks.push((format!("toe.{suf}"), toe));
    }
    drop(push_bone);
    for (k, v) in extra_landmarks {
        landmarks.insert(k, v);
    }

    for (jn, b) in &joints {
        let mid = b.head.lerp(b.tail, 0.5);
        let out = if jn.ends_with(".L") || jn.ends_with("_L") {
            V(1.0, 0.0, 0.0)
        } else if jn.ends_with(".R") || jn.ends_with("_R") {
            V(-1.0, 0.0, 0.0)
        } else {
            V(0.0, 0.0, 1.0)
        };
        let top_p = if b.tail.1 >= b.head.1 { b.tail } else { b.head };
        let bot_p = if b.tail.1 < b.head.1 { b.tail } else { b.head };
        let r = b.radius_hint;
        for (sub, pos, n) in [
            ("", b.head, out),
            (".origin", b.head, out),
            (".head", b.head, out),
            (".tail", b.tail, (b.tail - b.head).unit()),
            (".center", mid, out),
            (".top", top_p, V(0.0, 1.0, 0.0)),
            (".bottom", bot_p, V(0.0, -1.0, 0.0)),
            (".front", mid + V(0.0, 0.0, r), V(0.0, 0.0, 1.0)),
            (".back", mid + V(0.0, 0.0, -r), V(0.0, 0.0, -1.0)),
            (".left", mid + V(r, 0.0, 0.0), V(1.0, 0.0, 0.0)),
            (".right", mid + V(-r, 0.0, 0.0), V(-1.0, 0.0, 0.0)),
            (".out", mid + out * r, out),
            (".side", mid + out * r, out),
        ] {
            anchors.insert(format!("{jn}{sub}"), (pos, n));
        }
        if jn == "hand.L" || jn == "hand.R" {
            let grip = b.head.lerp(b.tail, 0.45);
            anchors.insert(format!("{jn}.grip"), (grip, V(0.0, 0.0, 1.0)));
        }
    }
    // Exact cranial ellipsoid surface facial landmarks matching `sdf.rs` (`rx=0.90*ra, ry=half_h, rz=1.02*ra`)
    let head_mid = head_p.lerp(head_top, 0.50);
    let rx = head_r * 0.90;
    let ry = ((head_top.1 - head_p.1) * 0.52).max(head_r * 1.05);
    let rz = head_r * 1.02;
    let face_pt = |lat_deg: f64, lon_deg: f64| -> (V, V) {
        let (slat, clat) = lat_deg.to_radians().sin_cos();
        let (slon, clon) = lon_deg.to_radians().sin_cos();
        let d = V(clat * slon, slat, clat * clon);
        let pos = head_mid + V(rx * d.0, ry * d.1, rz * d.2);
        let nrm = V(d.0 / rx.max(1e-6), d.1 / ry.max(1e-6), d.2 / rz.max(1e-6)).unit();
        (pos, nrm)
    };
    anchors.insert("head.forehead".into(), face_pt(30.0, 0.0));
    anchors.insert("head.crown".into(), (head_mid + V(0.0, ry, 0.0), V::Y));
    anchors.insert("head.nose".into(), face_pt(-5.0, 0.0));
    let (nose_p, nose_n) = face_pt(-7.0, 0.0);
    anchors.insert(
        "head.nose_tip".into(),
        (nose_p + V(0.0, 0.0, 0.018), nose_n),
    );
    anchors.insert("head.mouth".into(), face_pt(-25.0, 0.0));
    anchors.insert("head.chin".into(), face_pt(-46.0, 0.0));
    for (suf, sgn) in [("L", 1.0), ("R", -1.0)] {
        anchors.insert(format!("head.eye.{suf}"), face_pt(6.0, 21.0 * sgn));
        anchors.insert(format!("head.brow.{suf}"), face_pt(17.0, 21.0 * sgn));
        anchors.insert(format!("head.cheek.{suf}"), face_pt(-14.0, 38.0 * sgn));
        anchors.insert(format!("head.ear.{suf}"), face_pt(2.0, 88.0 * sgn));
    }

    // Terminal landmark anchors (`hand_tip.L/R`, `toe.L/R`, `head_tip`)
    anchors.insert("head_tip".into(), (head_top, V::Y));
    anchors.insert("head_tip.origin".into(), (head_top, V::Y));
    for suf in ["L", "R"] {
        let out = if suf == "L" {
            V(1.0, 0.0, 0.0)
        } else {
            V(-1.0, 0.0, 0.0)
        };
        if let Some(&ht) = landmarks.get(&format!("hand_tip.{suf}")) {
            anchors.insert(format!("hand_tip.{suf}"), (ht, out));
            anchors.insert(format!("hand_tip.{suf}.origin"), (ht, out));
        }
        if let Some(&to) = landmarks.get(&format!("toe.{suf}")) {
            anchors.insert(format!("toe.{suf}"), (to, V(0.0, 0.0, 1.0)));
            anchors.insert(format!("toe.{suf}.origin"), (to, V(0.0, 0.0, 1.0)));
        }
    }

    Ok(LayoutSkeleton {
        joints,
        order,
        landmarks,
        anchors,
        height_m: h,
        head_unit_m: hd,
    })
}

fn orient_aabb(min_y: V, max_y: V, axis: Dir) -> Aabb {
    let mut bb = Aabb::empty();
    for x in [min_y.0, max_y.0] {
        for y in [min_y.1, max_y.1] {
            for z in [min_y.2, max_y.2] {
                bb.include(orient_from_y(V(x, y, z), axis));
            }
        }
    }
    bb
}

type Anchors = BTreeMap<String, (V, V)>;

fn local_shape_bounds_and_anchors(
    part: &PartSpec,
    skel: Option<&LayoutSkeleton>,
    resolved_parts: &BTreeMap<String, LayoutPart>,
) -> R<(Aabb, Anchors)> {
    let mut extra = Anchors::new();
    let bb = match &part.shape {
        ShapeSpec::Socket => Aabb {
            min: V::default(),
            max: V::default(),
        },
        ShapeSpec::Box { size, .. } => Aabb {
            min: V(-size[0] * 0.5, -size[1] * 0.5, -size[2] * 0.5),
            max: V(size[0] * 0.5, size[1] * 0.5, size[2] * 0.5),
        },
        ShapeSpec::Sphere { r, scale, .. } => {
            let mut bb = Aabb {
                min: V(-r * scale[0], -r * scale[1], -r * scale[2]),
                max: V(r * scale[0], r * scale[1], r * scale[2]),
            };
            for f in &part.finish {
                if let FinishOp::Slice(s) = f
                    && s.use_bbox_center
                {
                    match s.normal_dir {
                        Some(Dir::Up) => bb.min.1 = 0.0,
                        Some(Dir::Down) => bb.max.1 = 0.0,
                        Some(Dir::Front) => bb.min.2 = 0.0,
                        Some(Dir::Back) => bb.max.2 = 0.0,
                        Some(Dir::Left) => bb.min.0 = 0.0,
                        Some(Dir::Right) => bb.max.0 = 0.0,
                        _ => {}
                    }
                }
            }
            bb
        }
        ShapeSpec::Cyl {
            r_bottom,
            r_top,
            h,
            axis,
            ..
        }
        | ShapeSpec::Cone {
            r_bottom,
            r_top,
            h,
            axis,
            ..
        } => {
            let r = r_bottom.max(*r_top);
            for (k, t) in [("rim@0", 0.0), ("rim@0.5", 0.5), ("rim@1", 1.0)] {
                let rt = r_bottom + (r_top - r_bottom) * t;
                let yt = -0.5 * h + h * t;
                extra.insert(
                    k.into(),
                    (
                        orient_from_y(V(rt, yt, 0.0), *axis),
                        orient_from_y(V(1.0, 0.0, 0.0), *axis),
                    ),
                );
            }
            orient_aabb(V(-r, -0.5 * h, -r), V(r, 0.5 * h, r), *axis)
        }
        ShapeSpec::Ring {
            r_outer, h, axis, ..
        } => orient_aabb(
            V(-r_outer, -0.5 * h, -r_outer),
            V(*r_outer, 0.5 * h, *r_outer),
            *axis,
        ),
        ShapeSpec::Torus { r, tube, axis, .. } => orient_aabb(
            V(-r - tube, -tube, -r - tube),
            V(r + tube, *tube, r + tube),
            *axis,
        ),
        ShapeSpec::Tube {
            path,
            r_start,
            r_end,
            ..
        } => {
            let r = r_start.max(*r_end);
            let mut bb = Aabb::empty();
            for &p in path {
                bb.include(p - V(r, r, r));
                bb.include(p + V(r, r, r));
            }
            if let (Some(&s), Some(&e)) = (path.first(), path.last()) {
                extra.insert("start".into(), (s, (s - e).unit()));
                extra.insert("end".into(), (e, (e - s).unit()));
            }
            bb
        }
        ShapeSpec::Revolve {
            profile,
            axis,
            scale,
            ..
        } => {
            let r_max = profile.iter().map(|p| p[0].abs()).fold(0.0, f64::max);
            let y_lo = profile.iter().map(|p| p[1]).fold(f64::INFINITY, f64::min);
            let y_hi = profile
                .iter()
                .map(|p| p[1])
                .fold(f64::NEG_INFINITY, f64::max);
            for (k, t) in [("rim@0", 0.0), ("rim@0.5", 0.5), ("rim@1", 1.0)] {
                let yt = y_lo + (y_hi - y_lo) * t;
                let rt = sample_revolve_radius(profile, yt);
                let pt = orient_from_y(V(rt, yt, 0.0), *axis);
                extra.insert(
                    k.into(),
                    (
                        V(pt.0 * scale[0], pt.1 * scale[1], pt.2 * scale[2]),
                        orient_from_y(V(1.0, 0.0, 0.0), *axis),
                    ),
                );
            }
            let raw_bb = orient_aabb(V(-r_max, y_lo, -r_max), V(r_max, y_hi, r_max), *axis);
            Aabb {
                min: V(
                    raw_bb.min.0 * scale[0],
                    raw_bb.min.1 * scale[1],
                    raw_bb.min.2 * scale[2],
                ),
                max: V(
                    raw_bb.max.0 * scale[0],
                    raw_bb.max.1 * scale[1],
                    raw_bb.max.2 * scale[2],
                ),
            }
        }
        ShapeSpec::Loft {
            along, sections, ..
        } => {
            let mut bb = Aabb::empty();
            for (at, prof) in sections {
                for p in prof {
                    bb.include(orient_from_y(V(p[0], *at, p[1]), *along));
                }
            }
            bb
        }
        ShapeSpec::Sweep { profile, path, .. } => {
            let r = profile.iter().map(|p| p[0].hypot(p[1])).fold(0.0, f64::max);
            let mut bb = Aabb::empty();
            for &p in path {
                bb.include(p - V(r, r, r));
                bb.include(p + V(r, r, r));
            }
            if let (Some(&s), Some(&e)) = (path.first(), path.last()) {
                extra.insert("start".into(), (s, (s - e).unit()));
                extra.insert("end".into(), (e, (e - s).unit()));
            }
            bb
        }
        ShapeSpec::Relief(mesh) => mesh.aabb().ok_or("empty extruded layer")?,
        ShapeSpec::Extrude2d {
            polygon,
            from,
            to,
            axis,
        } => {
            let mut bb = Aabb::empty();
            for p in polygon {
                for z in [*from, *to] {
                    // `mesh.rs` extrudes `Extrude2d` along local Y before `orient_from_y(..., axis)`
                    bb.include(orient_from_y(V(p[0], z, -p[1]), *axis));
                }
            }
            bb
        }
        ShapeSpec::Skin { radii, blend, .. } => {
            let Some(sk) = skel else {
                return fail_hint(
                    format!("parts.{}: skin requires skeleton", part.name),
                    "Set \"units\": {\"H\": \"1.78m\"} and optional \"skeleton\".",
                );
            };
            let mut bb = Aabb::empty();
            for j in sk.joints.values() {
                let r = radii.get(&j.name).copied().unwrap_or(j.radius_hint) + blend * 0.5;
                let pad = V(r, r, r);
                bb.include(j.head - pad);
                bb.include(j.head + pad);
                bb.include(j.tail - pad);
                bb.include(j.tail + pad);
            }
            bb
        }
        ShapeSpec::Shell {
            of,
            from,
            to,
            offset,
            thickness,
            flare,
            ..
        } => {
            let base_bb = resolved_parts
                .get(of)
                .map(|p| p.approx_bbox)
                .unwrap_or(Aabb {
                    min: V(-0.2, 0.0, -0.2),
                    max: V(0.2, 1.7, 0.2),
                });
            let y0 = resolve_bound_during_layout(from, skel, resolved_parts, &part.name)?;
            let y1 = resolve_bound_during_layout(to, skel, resolved_parts, &part.name)?;
            let (lo, hi) = (y0.min(y1), y0.max(y1));
            let expand =
                offset + thickness + flare.map_or(0.0, |f| (f.scale - 1.0).max(0.0) * 0.18);
            extra.insert(
                "start".into(),
                (
                    V(base_bb.center().0, y0, base_bb.center().2),
                    if y0 <= y1 { V(0.0, -1.0, 0.0) } else { V::Y },
                ),
            );
            extra.insert(
                "end".into(),
                (
                    V(base_bb.center().0, y1, base_bb.center().2),
                    if y1 >= y0 { V::Y } else { V(0.0, -1.0, 0.0) },
                ),
            );
            Aabb {
                min: V(base_bb.min.0 - expand, lo, base_bb.min.2 - expand),
                max: V(base_bb.max.0 + expand, hi, base_bb.max.2 + expand),
            }
        }
        ShapeSpec::Compound { items } => {
            let mut bb = Aabb::empty();
            for sub in items {
                let dummy = PartSpec {
                    name: part.name.clone(),
                    shape: sub.shape.clone(),
                    placement: PlacementSpec::Origin {
                        pos: V::default(),
                        own: None,
                    },
                    align: None,
                    rot_deg: sub.rot_deg,
                    scale: sub.scale,
                    pivot: None,
                    mat: None,
                    deform: None,
                    parent_bone: None,
                    crease_deg: 60.0,
                    finish: Vec::new(),
                    mirror_x_applied: false,
                    canonical_sig: String::new(),
                };
                let (sbb, _) = local_shape_bounds_and_anchors(&dummy, skel, resolved_parts)?;
                let rot = solve_rotation(None, sub.rot_deg, V(0.0, 0.0, 1.0));
                for x in [sbb.min.0, sbb.max.0] {
                    for y in [sbb.min.1, sbb.max.1] {
                        for z in [sbb.min.2, sbb.max.2] {
                            let sp = V(x * sub.scale[0], y * sub.scale[1], z * sub.scale[2]);
                            bb.include(sub.pos + rot.rot(sp));
                        }
                    }
                }
            }
            if !bb.min.0.is_finite() {
                Aabb {
                    min: V::default(),
                    max: V::default(),
                }
            } else {
                bb
            }
        }
        ShapeSpec::Pattern { mode, .. } => {
            let target_name = match mode {
                PatternMode::Rows { on, .. } | PatternMode::Grid { on, .. } => Some(on.as_str()),
                PatternMode::Along { on, .. } => on.as_deref(),
            };
            if let Some(tn) = target_name
                && let Some(tp) = resolved_parts.get(tn)
            {
                tp.approx_bbox
            } else if let PatternMode::Along { curve, .. } = mode {
                Aabb::from_points(curve.iter().copied()).unwrap_or(Aabb {
                    min: V::default(),
                    max: V::default(),
                })
            } else {
                Aabb {
                    min: V::default(),
                    max: V::default(),
                }
            }
        }
    };

    let mut anchors = bbox_anchors(bb);
    anchors.extend(extra);
    Ok((bb, anchors))
}

pub(super) fn bbox_anchors(bb: Aabb) -> Anchors {
    let c = bb.center();
    let grip_y = bb.min.1 + (bb.max.1 - bb.min.1) * 0.14;
    let mut a = BTreeMap::new();
    for (name, pos, n) in [
        ("origin", V::default(), V(0.0, 0.0, 1.0)),
        ("center", c, V(0.0, 0.0, 1.0)),
        ("top", V(c.0, bb.max.1, c.2), V(0.0, 1.0, 0.0)),
        ("bottom", V(c.0, bb.min.1, c.2), V(0.0, -1.0, 0.0)),
        ("front", V(c.0, c.1, bb.max.2), V(0.0, 0.0, 1.0)),
        ("back", V(c.0, c.1, bb.min.2), V(0.0, 0.0, -1.0)),
        ("left", V(bb.max.0, c.1, c.2), V(1.0, 0.0, 0.0)),
        ("right", V(bb.min.0, c.1, c.2), V(-1.0, 0.0, 0.0)),
        ("start", V(c.0, bb.min.1, c.2), V(0.0, -1.0, 0.0)),
        ("end", V(c.0, bb.max.1, c.2), V(0.0, 1.0, 0.0)),
        ("grip", V(c.0, grip_y, c.2), V(0.0, 0.0, 1.0)),
        ("grip.center", V(c.0, grip_y, c.2), V(0.0, 0.0, 1.0)),
    ] {
        a.insert(name.into(), (pos, n));
    }
    a
}

fn sample_revolve_radius(profile: &[[f64; 2]], y: f64) -> f64 {
    for w in profile.windows(2) {
        let (y0, y1) = (w[0][1], w[1][1]);
        let (lo, hi) = (y0.min(y1), y0.max(y1));
        if y >= lo - 1e-9 && y <= hi + 1e-9 {
            let span = (y1 - y0).abs();
            if span <= 1e-12 {
                return w[0][0].max(w[1][0]);
            }
            let t = ((y - y0) / (y1 - y0)).clamp(0.0, 1.0);
            return w[0][0] + (w[1][0] - w[0][0]) * t;
        }
    }
    profile.last().map_or(0.0, |p| p[0])
}

fn dynamic_part_anchor(part_spec: &PartSpec, lp: &LayoutPart, anchor: &str) -> Option<(V, V)> {
    if let Some(&found) = lp.world_anchors.get(anchor) {
        return Some(found);
    }
    if let Some(t_str) = anchor.strip_prefix("rim@")
        && let Ok(t) = t_str.parse::<f64>()
    {
        let t = t.clamp(0.0, 1.0);
        match &part_spec.shape {
            ShapeSpec::Revolve {
                profile,
                axis,
                scale,
                ..
            } => {
                let y_lo = profile.iter().map(|p| p[1]).fold(f64::INFINITY, f64::min);
                let y_hi = profile
                    .iter()
                    .map(|p| p[1])
                    .fold(f64::NEG_INFINITY, f64::max);
                let yt = y_lo + (y_hi - y_lo) * t;
                let rt = sample_revolve_radius(profile, yt);
                let p_loc = orient_from_y(V(rt, yt, 0.0), *axis);
                let p_sc = V(p_loc.0 * scale[0], p_loc.1 * scale[1], p_loc.2 * scale[2]);
                let n_loc = orient_from_y(V(1.0, 0.0, 0.0), *axis);
                return Some((
                    lp.frame.transform_local(p_sc, part_spec.mirror_x_applied),
                    lp.frame.transform_dir(n_loc, part_spec.mirror_x_applied),
                ));
            }
            ShapeSpec::Loft {
                along, sections, ..
            } => {
                let y_lo = sections.first().map_or(0.0, |s| s.0);
                let y_hi = sections.last().map_or(0.0, |s| s.0);
                let yt = y_lo + (y_hi - y_lo) * t;
                let r_est = sections
                    .iter()
                    .flat_map(|(_, pr)| pr.iter().map(|p| p[0].abs()))
                    .fold(0.0, f64::max);
                let p_loc = orient_from_y(V(r_est, yt, 0.0), *along);
                let n_loc = orient_from_y(V(1.0, 0.0, 0.0), *along);
                return Some((
                    lp.frame.transform_local(p_loc, part_spec.mirror_x_applied),
                    lp.frame.transform_dir(n_loc, part_spec.mirror_x_applied),
                ));
            }
            _ => {
                let bot = lp.world_anchors.get("bottom")?.0;
                let top = lp.world_anchors.get("top")?.0;
                let right = lp.world_anchors.get("left")?.0;
                let r = (right.0 - bot.0).abs();
                return Some((bot.lerp(top, t) + V(r, 0.0, 0.0), V(1.0, 0.0, 0.0)));
            }
        }
    }
    if let Some(t_str) = anchor.strip_prefix('@')
        && let Ok(t) = t_str.parse::<f64>()
    {
        let bot = lp.world_anchors.get("bottom")?.0;
        let top = lp.world_anchors.get("top")?.0;
        return Some((bot.lerp(top, t.clamp(0.0, 1.0)), V(0.0, 0.0, 1.0)));
    }
    None
}

pub fn lookup_world_anchor(
    aref: &AnchorRef,
    spec: &Spec,
    skel: Option<&LayoutSkeleton>,
    parts: &BTreeMap<String, LayoutPart>,
    ctx: &str,
) -> R<(V, V)> {
    if let Some(lp) = parts.get(&aref.target) {
        let pspec = &spec.parts[&aref.target];
        if let Some(res) = dynamic_part_anchor(pspec, lp, &aref.anchor) {
            return Ok(res);
        }
        let mut valid: Vec<String> = lp.world_anchors.keys().cloned().collect();
        if matches!(
            pspec.shape,
            ShapeSpec::Revolve { .. } | ShapeSpec::Loft { .. }
        ) {
            valid.push("rim@<0..1>".into());
        }
        valid.sort();
        let sugg = suggest_closest(&aref.anchor, valid.iter().map(String::as_str))
            .map(|s| format!("Did you mean '{s}'? "))
            .unwrap_or_default();
        return fail_hint(
            format!(
                "{ctx}: part '{}' has no anchor '{}'",
                aref.target, aref.anchor
            ),
            format!(
                "{sugg}Available anchors on '{}': [{}].",
                aref.target,
                valid.join(", ")
            ),
        );
    }

    if let Some(sk) = skel {
        let key = if aref.anchor == "origin" {
            aref.target.clone()
        } else if aref.anchor.starts_with('@') {
            format!("{}{}", aref.target, aref.anchor)
        } else {
            format!("{}.{}", aref.target, aref.anchor)
        };
        if let Some(&found) = sk.anchors.get(&key) {
            return Ok(found);
        }
        if let Some(t_str) = aref.anchor.strip_prefix('@')
            && let Ok(t) = t_str.parse::<f64>()
            && let Some(b) = sk.joints.get(&aref.target)
        {
            let pos = b.head.lerp(b.tail, t.clamp(0.0, 1.0));
            let out = sk
                .anchors
                .get(&format!("{}.out", aref.target))
                .map_or(V(0.0, 0.0, 1.0), |x| x.1);
            return Ok((pos, out));
        }
        if sk.joints.contains_key(&aref.target) || sk.landmarks.contains_key(&aref.target) {
            let prefix = format!("{}.", aref.target);
            let mut valid: Vec<&str> = sk
                .anchors
                .keys()
                .filter_map(|k| k.strip_prefix(&prefix))
                .collect();
            valid.push("@<0..1>");
            valid.sort_unstable();
            return fail_hint(
                format!(
                    "{ctx}: skeleton joint '{}' has no anchor '{}'",
                    aref.target, aref.anchor
                ),
                format!(
                    "Available anchors on '{}': [{}].",
                    aref.target,
                    valid.join(", ")
                ),
            );
        }
    }

    let mut targets: Vec<&str> = spec.parts.keys().map(String::as_str).collect();
    if let Some(sk) = skel {
        targets.extend(sk.joints.keys().map(String::as_str));
    }
    let sugg = suggest_closest(&aref.target, targets.iter().copied())
        .map(|s| format!("Did you mean '{s}'? "))
        .unwrap_or_default();
    let preview: Vec<&str> = targets.into_iter().take(16).collect();
    fail_hint(
        format!(
            "{ctx}: unknown target part or skeleton joint '{}'",
            aref.target
        ),
        format!("{sugg}Known targets: [{}].", preview.join(", ")),
    )
}

fn resolve_bound_during_layout(
    bound: &RegionBound,
    skel: Option<&LayoutSkeleton>,
    parts: &BTreeMap<String, LayoutPart>,
    ctx: &str,
) -> R<f64> {
    match bound {
        RegionBound::WorldY(y) => Ok(*y),
        RegionBound::AnchorOffset { anchor, dy } => {
            if let Some(lp) = parts.get(&anchor.target) {
                if let Some(&(p, _)) = lp.world_anchors.get(&anchor.anchor) {
                    return Ok(p.1 + dy);
                }
                if let Some(t_str) = anchor.anchor.strip_prefix('@')
                    && let Ok(t) = t_str.parse::<f64>()
                {
                    let bot = lp.world_anchors["bottom"].0;
                    let top = lp.world_anchors["top"].0;
                    return Ok(bot.lerp(top, t.clamp(0.0, 1.0)).1 + dy);
                }
            }
            if let Some(sk) = skel {
                let key = if anchor.anchor == "origin" {
                    anchor.target.clone()
                } else {
                    format!("{}.{}", anchor.target, anchor.anchor)
                };
                if let Some(&(p, _)) = sk.anchors.get(&key) {
                    return Ok(p.1 + dy);
                }
                if let Some(t_str) = anchor.anchor.strip_prefix('@')
                    && let Ok(t) = t_str.parse::<f64>()
                    && let Some(b) = sk.joints.get(&anchor.target)
                {
                    return Ok(b.head.lerp(b.tail, t.clamp(0.0, 1.0)).1 + dy);
                }
            }
            fail_hint(
                format!("{ctx}: cannot resolve region bound '{}'", anchor.raw),
                "Reference a valid skeleton joint (e.g. 'neck', 'shin.L@0.4', 'pelvis@-0.8hd') or upstream part anchor (e.g. 'coat.end').",
            )
        }
    }
}

fn part_dependencies(p: &PartSpec, spec: &Spec, has_skel: bool) -> R<Vec<String>> {
    let mut deps = Vec::new();
    let mut push_ref = |target: &str, ctx: &str| -> R<()> {
        if spec.parts.contains_key(target) {
            if !deps.iter().any(|d| d == target) {
                deps.push(target.to_owned());
            }
            Ok(())
        } else if has_skel && is_known_joint_name(target) {
            Ok(())
        } else {
            let mut cands: Vec<&str> = spec.parts.keys().map(String::as_str).collect();
            if has_skel {
                cands.extend([
                    "pelvis",
                    "spine",
                    "chest",
                    "neck",
                    "head",
                    "upper_arm.L",
                    "forearm.L",
                    "hand.L",
                    "hand.R",
                    "thigh.L",
                    "shin.L",
                    "foot.L",
                ]);
            }
            let sugg = suggest_closest(target, cands.iter().copied())
                .map(|s| format!("Did you mean '{s}'? "))
                .unwrap_or_default();
            fail_hint(
                format!("parts.{}.{ctx}: unknown target '{target}'", p.name),
                format!(
                    "{sugg}Available parts: [{}].",
                    spec.parts.keys().cloned().collect::<Vec<_>>().join(", ")
                ),
            )
        }
    };

    match &p.placement {
        PlacementSpec::Origin { .. } => {}
        PlacementSpec::Attach { to, .. } => push_ref(&to.target, "attach.to")?,
        PlacementSpec::Between { a, b, .. } => {
            push_ref(&a.target, "between.a")?;
            push_ref(&b.target, "between.b")?;
        }
        PlacementSpec::On { surface, near, .. } => {
            if !spec.parts.contains_key(surface) {
                return fail_hint(
                    format!(
                        "parts.{}.on.surface: unknown surface part '{surface}'",
                        p.name
                    ),
                    format!(
                        "Available surface parts: [{}].",
                        spec.parts.keys().cloned().collect::<Vec<_>>().join(", ")
                    ),
                );
            }
            push_ref(surface, "on.surface")?;
            if let Some(n) = near {
                push_ref(&n.target, "on.near")?;
            }
        }
    }

    let check_bound = |b: &RegionBound, push: &mut dyn FnMut(&str, &str) -> R<()>| -> R<()> {
        if let RegionBound::AnchorOffset { anchor, .. } = b {
            push(&anchor.target, "region")?;
        }
        Ok(())
    };

    match &p.shape {
        ShapeSpec::Shell {
            of,
            from,
            to,
            openings,
            ..
        } => {
            if !spec.parts.contains_key(of) {
                return fail_hint(
                    format!("parts.{}.shell.of: unknown base part '{of}'", p.name),
                    format!(
                        "Set 'of' to a skin or shell part in: [{}].",
                        spec.parts.keys().cloned().collect::<Vec<_>>().join(", ")
                    ),
                );
            }
            push_ref(of, "shell.of")?;
            check_bound(from, &mut push_ref)?;
            check_bound(to, &mut push_ref)?;
            for op in openings {
                match op {
                    ShellOpening::Slit { from, to, .. } => {
                        if let Some(f) = from {
                            check_bound(f, &mut push_ref)?;
                        }
                        if let Some(t) = to {
                            check_bound(t, &mut push_ref)?;
                        }
                    }
                    ShellOpening::Box {
                        anchor: Some(a), ..
                    }
                    | ShellOpening::Cyl {
                        anchor: Some(a), ..
                    } => push_ref(&a.target, "shell.openings")?,
                    _ => {}
                }
            }
        }
        ShapeSpec::Pattern { mode, .. } => match mode {
            PatternMode::Rows { on, from, to, .. } => {
                push_ref(on, "pattern.rows.on")?;
                check_bound(from, &mut push_ref)?;
                check_bound(to, &mut push_ref)?;
            }
            PatternMode::Grid { on, near, .. } => {
                push_ref(on, "pattern.grid.on")?;
                if let Some(n) = near {
                    push_ref(&n.target, "pattern.grid.near")?;
                }
            }
            PatternMode::Along { on: Some(on), .. } => {
                push_ref(on, "pattern.along.on")?;
            }
            PatternMode::Along { on: None, .. } => {}
        },
        _ => {}
    }

    Ok(deps)
}

fn visit_topo(
    name: &str,
    deps_map: &BTreeMap<String, Vec<String>>,
    states: &mut BTreeMap<String, u8>,
    stack: &mut Vec<String>,
    order: &mut Vec<String>,
) -> R<()> {
    match states.get(name) {
        Some(2) => return Ok(()),
        Some(1) => {
            let idx = stack.iter().position(|n| n == name).unwrap_or(0);
            let mut cycle = stack[idx..].to_vec();
            cycle.push(name.to_owned());
            let path = cycle.join(" -> ");
            return fail_hint(
                format!("cyclic part dependency: {path}"),
                format!(
                    "Break the cycle ({path}) by anchoring one of those parts to a root part, skeleton joint, or explicit origin."
                ),
            );
        }
        _ => {}
    }
    states.insert(name.to_owned(), 1);
    stack.push(name.to_owned());
    if let Some(deps) = deps_map.get(name) {
        for d in deps {
            visit_topo(d, deps_map, states, stack, order)?;
        }
    }
    stack.pop();
    states.insert(name.to_owned(), 2);
    order.push(name.to_owned());
    Ok(())
}

pub fn compute_layout(spec: &Spec) -> R<LayoutPlan> {
    let custom_head_r = spec.parts.values().find_map(|p| match &p.shape {
        ShapeSpec::Skin { radii, .. } => radii.get("head").copied(),
        _ => None,
    });
    let skeleton = spec
        .skeleton
        .as_ref()
        .map(|sk| build_humanoid_skeleton(sk, &spec.units, custom_head_r))
        .transpose()?;

    let mut deps_map = BTreeMap::new();
    for (name, p) in &spec.parts {
        deps_map.insert(
            name.clone(),
            part_dependencies(p, spec, skeleton.is_some())?,
        );
    }

    let mut order = Vec::with_capacity(spec.parts.len());
    let mut states = BTreeMap::new();
    for name in spec.parts.keys() {
        visit_topo(name, &deps_map, &mut states, &mut Vec::new(), &mut order)?;
    }

    let mut parts: BTreeMap<String, LayoutPart> = BTreeMap::new();
    let mut waves: Vec<Vec<String>> = Vec::new();
    let mut relations: Vec<RelationEdge> = Vec::new();
    let mut total = Aabb::empty();

    for name in &order {
        let part = &spec.parts[name];
        let deps = deps_map[name].clone();
        let wave = deps.iter().map(|d| parts[d].wave + 1).max().unwrap_or(0);
        while waves.len() <= wave {
            waves.push(Vec::new());
        }
        waves[wave].push(name.clone());

        let (local_bb, local_anchors) =
            local_shape_bounds_and_anchors(part, skeleton.as_ref(), &parts)?;
        let default_own = part.pivot.as_deref().unwrap_or("origin");
        let is_world_generated = matches!(
            part.shape,
            ShapeSpec::Skin { .. } | ShapeSpec::Shell { .. } | ShapeSpec::Pattern { .. }
        );

        let frame = if is_world_generated {
            if let ShapeSpec::Shell { of, offset, .. } = &part.shape {
                relations.push(RelationEdge {
                    part: name.clone(),
                    kind: "shell",
                    target: of.clone(),
                    target_part: Some(of.clone()),
                    own_anchor: "inner".into(),
                    declared_gap_m: *offset,
                });
            } else if let ShapeSpec::Pattern { mode, .. } = &part.shape {
                let target_on = match mode {
                    PatternMode::Rows { on, .. } | PatternMode::Grid { on, .. } => Some(on.clone()),
                    PatternMode::Along { on, .. } => on.clone(),
                };
                if let Some(on) = target_on {
                    relations.push(RelationEdge {
                        part: name.clone(),
                        kind: "pattern",
                        target: on.clone(),
                        target_part: Some(on),
                        own_anchor: "base".into(),
                        declared_gap_m: 0.0,
                    });
                }
            }
            PartFrame::default()
        } else {
            let (target_pt, out_normal, own_name) = match &part.placement {
                PlacementSpec::Origin { pos, own } => {
                    let fallback_out = if name.ends_with(".L") || name.ends_with("_L") {
                        V(1.0, 0.0, 0.0)
                    } else if name.ends_with(".R") || name.ends_with("_R") {
                        V(-1.0, 0.0, 0.0)
                    } else {
                        V(0.0, 0.0, 1.0)
                    };
                    (*pos, fallback_out, own.as_deref().unwrap_or(default_own))
                }
                PlacementSpec::Attach {
                    to,
                    own,
                    gap,
                    offset,
                } => {
                    let (p_to, n_to) = lookup_world_anchor(
                        to,
                        spec,
                        skeleton.as_ref(),
                        &parts,
                        &format!("parts.{name}.attach.to"),
                    )?;
                    let own_s = own.as_deref().or(part.pivot.as_deref()).unwrap_or("center");
                    relations.push(RelationEdge {
                        part: name.clone(),
                        kind: "attach",
                        target: to.raw.clone(),
                        target_part: spec
                            .parts
                            .contains_key(&to.target)
                            .then(|| to.target.clone()),
                        own_anchor: own_s.to_owned(),
                        declared_gap_m: *gap,
                    });
                    (p_to + n_to * *gap + *offset, n_to, own_s)
                }
                PlacementSpec::Between {
                    a,
                    b,
                    t,
                    own,
                    offset,
                } => {
                    let (pa, _) = lookup_world_anchor(
                        a,
                        spec,
                        skeleton.as_ref(),
                        &parts,
                        &format!("parts.{name}.between.a"),
                    )?;
                    let (pb, _) = lookup_world_anchor(
                        b,
                        spec,
                        skeleton.as_ref(),
                        &parts,
                        &format!("parts.{name}.between.b"),
                    )?;
                    let own_s = own.as_deref().or(part.pivot.as_deref()).unwrap_or("center");
                    let seg = pb - pa;
                    let out_n = if seg.len() > 1e-12 { seg.unit() } else { V::Y };
                    relations.push(RelationEdge {
                        part: name.clone(),
                        kind: "between",
                        target: format!("{}..{}", a.raw, b.raw),
                        target_part: spec.parts.contains_key(&a.target).then(|| a.target.clone()),
                        own_anchor: own_s.to_owned(),
                        declared_gap_m: 0.0,
                    });
                    (pa.lerp(pb, *t) + *offset, out_n, own_s)
                }
                PlacementSpec::On {
                    surface,
                    near,
                    at,
                    dir,
                    own,
                    sink,
                    align_normal,
                } => {
                    let surf_lp = &parts[surface];
                    let sbb = surf_lp.approx_bbox;
                    let query = if let Some(p) = at {
                        *p
                    } else if let Some(nref) = near {
                        lookup_world_anchor(
                            nref,
                            spec,
                            skeleton.as_ref(),
                            &parts,
                            &format!("parts.{name}.on.near"),
                        )?
                        .0
                    } else {
                        V(sbb.center().0, sbb.center().1, sbb.max.2)
                    };
                    let sc = sbb.center();
                    let radial = query - sc;
                    let approx_n = if let Some(d) = dir {
                        d.resolve(if radial.len() > 1e-9 {
                            radial.unit()
                        } else {
                            V(0.0, 0.0, 1.0)
                        })
                    } else if radial.len() > 1e-9 {
                        radial.unit()
                    } else {
                        V(0.0, 0.0, 1.0)
                    };
                    let clamped = V(
                        query.0.clamp(sbb.min.0, sbb.max.0),
                        query.1.clamp(sbb.min.1, sbb.max.1),
                        query.2.clamp(sbb.min.2, sbb.max.2),
                    );
                    let own_s = own.as_deref().or(part.pivot.as_deref()).unwrap_or("bottom");
                    relations.push(RelationEdge {
                        part: name.clone(),
                        kind: "on",
                        target: surface.clone(),
                        target_part: Some(surface.clone()),
                        own_anchor: own_s.to_owned(),
                        declared_gap_m: -*sink,
                    });
                    let _ = align_normal;
                    (clamped - approx_n * *sink, approx_n, own_s)
                }
            };

            let Some(&(own_pos, _)) = local_anchors.get(own_name) else {
                let mut valid: Vec<&str> = local_anchors.keys().map(String::as_str).collect();
                valid.sort_unstable();
                let sugg = suggest_closest(own_name, valid.iter().copied())
                    .map(|s| format!("Did you mean '{s}'? "))
                    .unwrap_or_default();
                return fail_hint(
                    format!("parts.{name}: unknown own anchor {own_name:?}"),
                    format!(
                        "{sugg}Available own anchors on '{name}': [{}].",
                        valid.join(", ")
                    ),
                );
            };

            let auto_align = match &part.placement {
                PlacementSpec::On {
                    align_normal: true, ..
                } if part.align.is_none() => Some(AlignSpec {
                    primary_own: Dir::Up,
                    primary_to: Dir::Out,
                    secondary: None,
                    twist_deg: 0.0,
                }),
                _ => None,
            };
            let rot = solve_rotation(
                part.align.as_ref().or(auto_align.as_ref()),
                part.rot_deg,
                out_normal,
            );
            let mut f = PartFrame {
                origin: V::default(),
                rot,
                scale: part.scale,
                out_normal,
            };
            f.origin = target_pt - f.transform_local(own_pos, part.mirror_x_applied);
            f
        };

        let world_anchors: Anchors = local_anchors
            .iter()
            .map(|(k, (p, n))| {
                (
                    k.clone(),
                    (
                        frame.transform_local(*p, part.mirror_x_applied),
                        frame.transform_dir(*n, part.mirror_x_applied),
                    ),
                )
            })
            .collect();

        let mut bbox = Aabb::empty();
        for x in [local_bb.min.0, local_bb.max.0] {
            for y in [local_bb.min.1, local_bb.max.1] {
                for z in [local_bb.min.2, local_bb.max.2] {
                    bbox.include(frame.transform_local(V(x, y, z), part.mirror_x_applied));
                }
            }
        }
        if !matches!(part.shape, ShapeSpec::Socket) {
            total = if total.min.0.is_finite() {
                total.union(bbox)
            } else {
                bbox
            };
        }

        parts.insert(
            name.clone(),
            LayoutPart {
                name: name.clone(),
                frame,
                local_anchors,
                world_anchors,
                approx_bbox: bbox,
                deps,
                wave,
            },
        );
    }

    if !total.min.0.is_finite() {
        total = Aabb {
            min: V::default(),
            max: V::default(),
        };
    }

    // Top-level pivot shift: keep `frame.origin` and `skeleton` unshifted (matching `finish.rs` & `publish.rs`),
    // while shifting `world_anchors` and `approx_bbox` into final GLB coordinate space!
    let world_shift = if let Some(piv) = &spec.pivot {
        let (p_piv, _) = lookup_world_anchor(piv, spec, skeleton.as_ref(), &parts, "pivot")?;
        -p_piv
    } else {
        V::default()
    };

    if world_shift.len() > 0.0 {
        for lp in parts.values_mut() {
            lp.approx_bbox = lp.approx_bbox.translate(world_shift);
            for (pos, _) in lp.world_anchors.values_mut() {
                *pos = *pos + world_shift;
            }
        }
        total = total.translate(world_shift);
    }

    Ok(LayoutPlan {
        order,
        waves,
        parts,
        relations,
        skeleton,
        world_shift,
        approx_total_bbox: total,
    })
}

/// Resolves a `RegionBound` in unshifted world Y (used by `build_shell` and `build_pattern`).
pub fn resolve_region_y(bound: &RegionBound, plan: &LayoutPlan, ctx: &str) -> R<f64> {
    match bound {
        RegionBound::WorldY(y) => Ok(*y),
        RegionBound::AnchorOffset { anchor, dy } => {
            if let Some(lp) = plan.parts.get(&anchor.target) {
                if let Some(&(p, _)) = lp.world_anchors.get(&anchor.anchor) {
                    return Ok((p.1 - plan.world_shift.1) + dy);
                }
                if let Some(t_str) = anchor.anchor.strip_prefix('@')
                    && let Ok(t) = t_str.parse::<f64>()
                {
                    let bot = lp.world_anchors["bottom"].0.1 - plan.world_shift.1;
                    let top = lp.world_anchors["top"].0.1 - plan.world_shift.1;
                    return Ok(bot + (top - bot) * t.clamp(0.0, 1.0) + dy);
                }
            }
            if let Some(sk) = &plan.skeleton {
                let key = if anchor.anchor == "origin" {
                    anchor.target.clone()
                } else {
                    format!("{}.{}", anchor.target, anchor.anchor)
                };
                if let Some(&(p, _)) = sk.anchors.get(&key) {
                    return Ok(p.1 + dy);
                }
                if let Some(t_str) = anchor.anchor.strip_prefix('@')
                    && let Ok(t) = t_str.parse::<f64>()
                    && let Some(b) = sk.joints.get(&anchor.target)
                {
                    return Ok(b.head.lerp(b.tail, t.clamp(0.0, 1.0)).1 + dy);
                }
            }
            fail_hint(
                format!("{ctx}: unknown region anchor '{}'", anchor.raw),
                "Use a valid skeleton joint or upstream part anchor.",
            )
        }
    }
}

fn rnum(x: f64, k: f64) -> J {
    let r = (x * k).round() / k + 0.0;
    if r.is_finite() { J::Num(r) } else { J::Null }
}

fn v3(v: V) -> J {
    arr(v.a().map(|x| rnum(x, 1e5)))
}

fn in_hd(size: V, hd: f64) -> J {
    arr(size.a().map(|s| rnum(s / hd, 1e3)))
}

/// Pure dry-run preview JSON: zero mesh allocation, zero pass/fail judgment (`status`/`pass` never emitted).
pub fn preview_json(spec: &Spec, plan: &LayoutPlan) -> J {
    let hd = spec.units.head_m;
    let mut parts_j = BTreeMap::new();
    for (name, lp) in &plan.parts {
        let pspec = &spec.parts[name];
        let mut entry = obj([(
            "bbox",
            obj([
                ("min", v3(lp.approx_bbox.min)),
                ("max", v3(lp.approx_bbox.max)),
            ]),
        )]);
        if let Some(m) = &pspec.mat {
            entry["mat"] = st(m);
        }
        if let Some(d) = pspec.deform {
            entry["deform"] = st(d.as_str());
        }
        if let Some(b) = &pspec.parent_bone {
            entry["parent_bone"] = st(b);
        }
        if let Some(hd) = hd {
            entry["size_hd"] = in_hd(lp.approx_bbox.size(), hd);
        }
        let anchors: BTreeMap<String, J> = lp
            .world_anchors
            .iter()
            .filter(|(ak, _)| {
                !spec.compact
                    || matches!(ak.as_str(), "center" | "top" | "bottom")
                    || plan.relations.iter().any(|r| {
                        (r.part == *name && r.own_anchor == **ak)
                            || (r.target_part.as_deref() == Some(name.as_str())
                                && r.target
                                    .strip_prefix(name.as_str())
                                    .and_then(|s| s.strip_prefix('.'))
                                    == Some(ak.as_str()))
                    })
            })
            .map(|(k, (p, _))| (k.clone(), v3(*p)))
            .collect();
        if !anchors.is_empty() {
            entry["anchors"] = J::Obj(anchors);
        }
        parts_j.insert(name.clone(), entry);
    }

    let mut units_j = obj([
        ("proportion", st(spec.units.proportion.as_str())),
        ("heads", rnum(spec.units.heads, 1e3)),
    ]);
    if let Some(h) = spec.units.height_m {
        units_j["H"] = rnum(h, 1e5);
    }
    if let Some(h) = hd {
        units_j["hd"] = rnum(h, 1e5);
    }

    let mut total_bb = obj([
        ("min", v3(plan.approx_total_bbox.min)),
        ("max", v3(plan.approx_total_bbox.max)),
        ("size_m", v3(plan.approx_total_bbox.size())),
    ]);
    if let Some(hd) = hd {
        total_bb["size_hd"] = in_hd(plan.approx_total_bbox.size(), hd);
    }

    let mut out = obj([
        (
            "coords",
            obj([
                ("up", st("+Y")),
                ("front", st("+Z")),
                ("left", st("+X")),
                ("unit", st("m")),
                ("color_input", st("srgb->linear")),
            ]),
        ),
        ("units", units_j),
        ("bbox", total_bb),
        ("totals", obj([("parts", num(plan.parts.len()))])),
        ("parts", J::Obj(parts_j)),
        (
            "relations",
            arr(plan.relations.iter().map(|r| {
                obj([
                    ("part", st(&r.part)),
                    ("kind", st(r.kind)),
                    ("target", st(&r.target)),
                    ("own", st(&r.own_anchor)),
                    ("gap_m", rnum(r.declared_gap_m, 1e5)),
                ])
            })),
        ),
    ]);

    if let Some(sk) = &plan.skeleton {
        let ground = spec.skeleton.as_ref().map_or(0.0, |s| s.ground_y);
        out["proportions"] = obj([
            ("heads", rnum(sk.height_m / sk.head_unit_m, 1e2)),
            ("hd_m", rnum(sk.head_unit_m, 1e5)),
            (
                "joints_hd",
                J::Obj(
                    sk.joints
                        .iter()
                        .map(|(n, j)| (n.clone(), rnum((j.head.1 - ground) / sk.head_unit_m, 1e2)))
                        .collect(),
                ),
            ),
        ]);
        out["rig"] = obj([
            ("landmark_space", st("world")),
            (
                "landmarks",
                J::Obj(
                    sk.landmarks
                        .iter()
                        .map(|(n, p)| (n.clone(), v3(*p + plan.world_shift)))
                        .collect(),
                ),
            ),
        ]);
        let key_landmarks = [
            "head.top",
            "head.forehead",
            "head.brow.L",
            "head.eye.L",
            "head.eye.R",
            "head.nose",
            "head.nose_tip",
            "head.mouth",
            "head.chin",
            "head.ear.L",
            "neck.center",
            "chest.front",
            "pelvis.front",
            "hand.L.grip",
            "hand.R.grip",
        ];
        let surf_lm: BTreeMap<String, J> = key_landmarks
            .into_iter()
            .filter_map(|k| {
                sk.anchors
                    .get(k)
                    .map(|(p, _)| (k.to_owned(), v3(*p + plan.world_shift)))
            })
            .collect();
        if !surf_lm.is_empty() {
            out["surface_landmarks"] = J::Obj(surf_lm);
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse;

    #[test]
    fn attachment_tracks_parent_and_cycle_hint() {
        for h in [2.0, 4.0] {
            let j = parse(
                format!(
                    r#"{{"output":"x.glb","parts":{{"a":{{"box":{{"size":[1,{h},1]}},"mat":"wood"}},"b":{{"box":{{"size":[1,1,1]}},"mat":"wood","attach":{{"to":"a.top","own":"bottom","gap":"3cm"}}}}}}}}"#
                )
                .as_bytes(),
            )
            .unwrap();
            let s = super::super::spec::parse_spec(&j).unwrap();
            let p = compute_layout(&s).unwrap();
            assert!((p.parts["b"].world_anchors["bottom"].0.1 - (h / 2.0 + 0.03)).abs() < 1e-10);
            let out = preview_json(&s, &p);
            assert_eq!(out["status"], J::Null);
            assert_eq!(out["pass"], J::Null);
            assert_eq!(out["passed"], J::Null);
        }
        let j = parse(
            br#"{"output":"x.glb","parts":{"a":{"socket":{},"attach":{"to":"b"}},"b":{"socket":{},"attach":{"to":"a"}}}}"#,
        )
        .unwrap();
        let s = super::super::spec::parse_spec(&j).unwrap();
        let e = compute_layout(&s).unwrap_err();
        assert!(
            e.downcast_ref::<crate::HintError>()
                .unwrap()
                .hint
                .contains("a -> b -> a")
        );
    }

    #[test]
    fn yi_sunsin_dry_run_layout_produces_landmarks_and_no_verdict_fields() {
        let j = parse(
            br##"{
             "op":"make-model","dry_run":true,"compact":true,
             "units":{"H":"1.78m","proportion":"real_7_5"},
             "materials":{
              "coat":{"look":"lacquer_cloth","srgb":"#7a1a14"},
              "trim":{"look":"cloth","srgb":"#0e1a3a"},
              "brass":{"look":"brass"},
              "armor":{"look":"iron_dark"},
              "skin":{"look":"skin","srgb":"#b98463"},
              "boot":{"look":"leather","srgb":"#0b0908"}},
             "skeleton":{"preset":"humanoid","pose":"a_pose",
              "adjust":{"chest":{"width":"1.9hd"},"pelvis":{"width":"1.6hd"}}},
             "parts":{
              "body":{"skin":{"radii":{"head":"0.5hd","neck":"0.36hd","chest":"0.95hd","pelvis":"0.9hd",
                 "upper_arm.L":"0.3hd","forearm.L":"0.26hd","thigh.L":"0.42hd","shin.L":"0.3hd"},"blend":"0.15hd"},
               "mat":"skin","mirror":true},
              "coat":{"shell":{"of":"body","from":"neck","to":"shin.L@0.4","offset":"1.5cm","thickness":"6mm",
                 "flare":{"at":"end","scale":1.3}},"mat":"coat","deform":"cloth"},
              "hem":{"shell":{"of":"coat","from":"coat.end@-4cm","to":"coat.end","offset":"3mm","thickness":"4mm"},"mat":"trim"},
              "studs":{"pattern":{"rows":{"on":"coat","from":"pelvis@-0.8hd","to":"chest","rows":7,"spacing":"4.5cm","sink":0.35}},
               "item":{"sphere":{"r":"9mm"}},"mat":"brass"},
              "pauldron.L":{"sphere":{"r":"0.95hd","scale":[1,1.05,0.8]},"slice":"lower_half",
               "attach":{"to":"upper_arm.L.head","own":"center","gap":"4mm"},"align":{"up":"out"},
               "mat":"armor","deform":"rigid","mirror":true},
              "helmet_bowl":{"revolve":{"profile":[[0,"0.0hd"],["0.55hd","0.0hd"],["0.5hd","0.35hd"],["0.25hd","0.6hd"],[0,"0.65hd"]]},
               "attach":{"to":"head.top","own":"bottom","gap":"-0.25hd"},"mat":"armor"},
              "helmet_brim":{"torus":{"r":"0.78hd","tube":"6mm"},"attach":{"to":"helmet_bowl.bottom","own":"center"},"mat":"brass"},
              "finial":{"revolve":{"profile":[[0,0],["1.2cm","1cm"],["0.6cm","8cm"],[0,"9cm"]]},"attach":{"to":"helmet_bowl.top","own":"bottom"},"mat":"brass"},
              "sword":{"loft":{"along":"up","sections":[[0,"ellipse 2.6cm 1.6cm"],["0.49H","ellipse 3cm 1.7cm"]]},
               "pivot":"grip.center","attach":{"to":"hand.R.grip"},"align":{"up":"up"},"mat":"armor","deform":"rigid",
               "finish":[{"groove":{"ring":{"at":"0.25H"},"width":"3mm","depth":"1mm","profile":"v"}}]}}}
            "##,
        )
        .unwrap();
        let spec = super::super::spec::parse_spec(&j).unwrap();
        let plan = compute_layout(&spec).unwrap();
        let prev = preview_json(&spec, &plan);
        assert_eq!(prev["status"], J::Null);
        assert_eq!(prev["pass"], J::Null);
        assert_eq!(prev["rig"]["landmark_space"], st("world"));
        assert!(prev["rig"]["landmarks"]["pelvis"].items().is_ok());
        assert!(prev["rig"]["landmarks"]["hand.R"].items().is_ok());
        // Mirror symmetry check: pauldron.L and pauldron.R have opposite X and identical Y/Z!
        let pl = plan.parts["pauldron.L"].approx_bbox;
        let pr = plan.parts["pauldron.R"].approx_bbox;
        assert!((pl.center().0 + pr.center().0).abs() < 1e-9);
        assert!((pl.center().1 - pr.center().1).abs() < 1e-9);
        assert!((pl.center().2 - pr.center().2).abs() < 1e-9);
    }
}
