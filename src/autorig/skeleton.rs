use crate::{
    R, fail,
    json::*,
    math::*,
    model::{Model, World, side},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

#[derive(Clone, Debug)]
pub struct BoneDef {
    pub name: String,
    pub parent: Option<usize>,
    pub head: V,
    pub tail: V,
    pub is_twist: bool,
    pub twist_source: Option<usize>,
}

#[derive(Clone, Debug)]
pub struct BuiltSkeleton {
    pub bones: Vec<BoneDef>,
    pub world: Vec<M>,
    pub local: Vec<Tr>,
    pub symmetry_x: f64,
    pub front: V,
    /// "caller" (the request's `front`) or "default" (+Z); the mesh is never read for it.
    pub front_source: &'static str,
    pub skeleton_kind: String,
    /// Joint names placed by the mesh estimate (no caller landmark), in build order.
    pub estimated: Vec<String>,
    /// Joint names placed by a landmark mirrored from the caller's opposite side.
    pub mirrored: Vec<String>,
    unused: Vec<String>,
}

/// Caller landmarks by joint name; records which joints read one and which fell back to the
/// mesh estimate.
struct Marks {
    at: BTreeMap<String, V>,
    used: BTreeSet<String>,
    estimated: Vec<String>,
}

impl Marks {
    fn get(&mut self, name: &str, estimate: impl FnOnce() -> V) -> V {
        if let Some(&p) = self.at.get(name) {
            self.used.insert(name.to_string());
            p
        } else {
            self.estimated.push(name.to_string());
            estimate()
        }
    }
}

fn horizontal_dir(v: V) -> V {
    V(v.0, 0.0, v.2).unit()
}

fn detect_symmetry_origin(verts: &mut [V], lo: V, hi: V, lat: V) -> V {
    let mid = (lo + hi) * 0.5;
    let span = hi - lo;
    let span_lat = (span.0 * lat.0.abs() + span.2 * lat.2.abs()).max(1e-4);
    if verts.len() < 4 {
        return mid;
    }
    // Reuse the vertex buffer as a balanced k-d tree so all vertices contribute
    // without a quadratic mirror search or a bias towards early mesh indices.
    fn partition(points: &mut [V], axis: usize) {
        if points.len() <= 1 {
            return;
        }
        let (left, _, right) = points
            .select_nth_unstable_by(points.len() / 2, |a, b| a.a()[axis].total_cmp(&b.a()[axis]));
        partition(left, (axis + 1) % 3);
        partition(right, (axis + 1) % 3);
    }
    fn nearest(points: &[V], p: V, axis: usize, mut best: f64) -> f64 {
        if points.is_empty() {
            return best;
        }
        let (left, rest) = points.split_at(points.len() / 2);
        let d = p - rest[0];
        best = best.min(d.dot(d));
        let offset = d.a()[axis];
        let (near, far) = if offset < 0. {
            (left, &rest[1..])
        } else {
            (&rest[1..], left)
        };
        let next = (axis + 1) % 3;
        if best > 0. {
            best = nearest(near, p, next, best);
        }
        if offset * offset < best {
            best = nearest(far, p, next, best);
        }
        best
    }
    partition(verts, 0);
    let mut best_off = 0.0_f64;
    let mut best_score = f64::INFINITY;
    for k in -5i32..=5 {
        let off = (k as f64) * 0.015 * span_lat;
        let origin = mid + lat * off;
        let mut err = 0.0;
        for &p in verts.iter() {
            let mirrored = p - lat * (2.0 * (p - origin).dot(lat));
            err += nearest(verts, mirrored, 0, f64::INFINITY).sqrt();
        }
        if err + 1e-9 < best_score
            || ((err - best_score).abs() <= 1e-9 && off.abs() < best_off.abs())
        {
            best_score = err;
            best_off = off;
        }
    }
    mid + lat * best_off
}

pub(crate) fn opposite_name(name: &str) -> Option<String> {
    if let Some(stem) = name.strip_suffix(".L") {
        return Some(format!("{stem}.R"));
    }
    if let Some(stem) = name.strip_suffix(".R") {
        return Some(format!("{stem}.L"));
    }
    if let Some(stem) = name.strip_suffix("_L") {
        return Some(format!("{stem}_R"));
    }
    if let Some(stem) = name.strip_suffix("_R") {
        return Some(format!("{stem}_L"));
    }
    None
}

/// Landmark points by name, plus the names added by mirroring a caller landmark.
fn parse_landmarks(
    j: &J,
    lo: V,
    hi: V,
    sym_origin: V,
    lat: V,
) -> R<(BTreeMap<String, V>, BTreeSet<String>)> {
    let mut out = BTreeMap::new();
    let mut mirrored = BTreeSet::new();
    if j["landmarks"] == J::Null {
        return Ok((out, mirrored));
    }
    let normalized = match j["landmark_space"].s().unwrap_or("normalized") {
        "normalized" => true,
        "world" => false,
        other => return fail(&format!("unknown landmark_space '{other}'")),
    };
    let span = hi - lo;
    for (name, val) in j["landmarks"].obj()? {
        let a = val.numbers::<3>()?;
        let p = if normalized {
            V(
                lo.0 + span.0 * a[0],
                lo.1 + span.1 * a[1],
                lo.2 + span.2 * a[2],
            )
        } else {
            V::from(a)
        };
        out.insert(name.clone(), p);
    }
    if j["mirror_landmarks"] != J::Bool(false) {
        let keys: Vec<String> = out.keys().cloned().collect();
        for k in keys {
            if let Some(opp) = opposite_name(&k)
                && !out.contains_key(&opp)
            {
                let p = out[&k];
                out.insert(opp.clone(), p - lat * (2.0 * (p - sym_origin).dot(lat)));
                mirrored.insert(opp);
            }
        }
    }
    Ok((out, mirrored))
}

fn band_centroid(verts: &[V], y_lo: f64, y_hi: f64, filter: impl Fn(V) -> bool) -> Option<V> {
    let mut sum = V::default();
    let mut count = 0usize;
    for &v in verts {
        if v.1 >= y_lo && v.1 <= y_hi && filter(v) {
            sum = sum + v;
            count += 1;
        }
    }
    (count > 0).then(|| sum * (1.0 / count as f64))
}

/// Crotch height: the top of the slices where the legs stand apart (no vertex near the symmetry plane).
/// A garment hem can close the gap below the real crotch: there the cross-section jumps outward in depth
/// (a skirt or robe flares around the legs) while a crotch only widens a little into the hips. Legs that
/// disappear into such a garment have their crotch hidden, so the anthropometric default stands (0.46 h)
/// instead of the hem height.
fn detect_crotch_y(
    verts: &[V],
    lo: V,
    height: f64,
    sym_origin: V,
    (lat, front): (V, V),
    torso_hw: f64,
) -> f64 {
    let slices = 24usize;
    let y_start = lo.1 + 0.15 * height;
    let y_end = lo.1 + 0.56 * height;
    let dy = (y_end - y_start) / slices as f64;
    let gap_tol = (0.015 * height).max(torso_hw * 0.04).min(0.03 * height);
    let hidden = lo.1 + 0.46 * height;
    let mut best_y = hidden;
    let mut saw_split = false;
    // depth (front extent) of the last split slice
    let mut leg_depth = 0f64;
    for s in 0..slices {
        let a = y_start + s as f64 * dy;
        let b = a + dy;
        let mut l_min = f64::INFINITY;
        let mut r_max = f64::NEG_INFINITY;
        let mut any_l = false;
        let mut any_r = false;
        let mut has_center = false;
        let (mut f_lo, mut f_hi) = (f64::INFINITY, f64::NEG_INFINITY);
        for &v in verts {
            if v.1 >= a && v.1 <= b {
                let dl = (v - sym_origin).dot(lat);
                if dl > 0.002 {
                    l_min = l_min.min(dl);
                    any_l = true;
                } else if dl < -0.002 {
                    r_max = r_max.max(dl);
                    any_r = true;
                }
                if dl.abs() <= gap_tol * 0.5 {
                    has_center = true;
                }
                let df = (v - sym_origin).dot(front);
                f_lo = f_lo.min(df);
                f_hi = f_hi.max(df);
            }
        }
        let depth = (f_hi - f_lo).max(0.);
        if any_l && any_r && !has_center && (l_min - r_max) >= gap_tol {
            saw_split = true;
            best_y = b;
            leg_depth = depth;
        } else if saw_split && has_center {
            best_y = if depth > HEM_DEPTH_JUMP * leg_depth {
                hidden
            } else {
                a
            };
            break;
        }
    }
    best_y.clamp(lo.1 + 0.36 * height, lo.1 + 0.55 * height)
}

/// A slice this many times deeper than the legs below it is a garment around the legs, not the hips.
const HEM_DEPTH_JUMP: f64 = 1.8;

fn generate_humanoid(
    verts: &[V],
    lo: V,
    hi: V,
    sym_origin: V,
    front: V,
    landmarks: &mut Marks,
) -> Vec<BoneDef> {
    let h = (hi.1 - lo.1).max(1e-4);
    let lat = V::Y.cross(front).unit();

    // Estimate torso half-width from mid-torso band
    let mut torso_abs_x = Vec::new();
    for &v in verts {
        if v.1 >= lo.1 + 0.56 * h && v.1 <= lo.1 + 0.72 * h {
            torso_abs_x.push((v - sym_origin).dot(lat).abs());
        }
    }
    torso_abs_x.sort_by(f64::total_cmp);
    let torso_hw = if !torso_abs_x.is_empty() {
        let mid_xs = &torso_abs_x[..((torso_abs_x.len() * 65) / 100).max(1)];
        let inner_max = mid_xs.last().copied().unwrap_or(0.12 * h);
        inner_max.clamp(0.06 * h, 0.22 * h)
    } else {
        0.12 * h
    };

    let crotch_y = detect_crotch_y(verts, lo, h, sym_origin, (lat, front), torso_hw);

    let on_sym_plane = |c: V, y: f64| -> V {
        let p = c - lat * (c - sym_origin).dot(lat);
        V(p.0, y, p.2)
    };

    let center_at = |yf: f64, band: f64| -> V {
        let y = lo.1 + yf * h;
        band_centroid(verts, y - band * h, y + band * h, |v| {
            (v - sym_origin).dot(lat).abs() <= torso_hw * 1.15
        })
        .map_or_else(|| on_sym_plane(sym_origin, y), |c| on_sym_plane(c, y))
    };

    let pelvis_p = landmarks.get("pelvis", || {
        let py = (crotch_y + 0.04 * h).min(lo.1 + 0.55 * h);
        band_centroid(verts, py - 0.04 * h, py + 0.04 * h, |v| {
            (v - sym_origin).dot(lat).abs() <= torso_hw * 1.15
        })
        .map_or_else(|| on_sym_plane(sym_origin, py), |c| on_sym_plane(c, py))
    });
    let spine_p = landmarks.get("spine", || center_at(0.61, 0.04));
    let chest_p = landmarks.get("chest", || center_at(0.76, 0.04));
    let neck_p = landmarks.get("neck", || center_at(0.84, 0.03));
    let head_p = landmarks.get("head", || center_at(0.90, 0.03));
    let head_tail = V(head_p.0, hi.1 - 0.01 * h, head_p.2);

    let mut bones = vec![
        BoneDef {
            name: "pelvis".into(),
            parent: None,
            head: pelvis_p,
            tail: spine_p,
            is_twist: false,
            twist_source: None,
        },
        BoneDef {
            name: "spine".into(),
            parent: Some(0),
            head: spine_p,
            tail: chest_p,
            is_twist: false,
            twist_source: None,
        },
        BoneDef {
            name: "chest".into(),
            parent: Some(1),
            head: chest_p,
            tail: neck_p,
            is_twist: false,
            twist_source: None,
        },
        BoneDef {
            name: "neck".into(),
            parent: Some(2),
            head: neck_p,
            tail: head_p,
            is_twist: false,
            twist_source: None,
        },
        BoneDef {
            name: "head".into(),
            parent: Some(3),
            head: head_p,
            tail: head_tail,
            is_twist: false,
            twist_source: None,
        },
    ];

    for left in [true, false] {
        let s = if left { 1.0 } else { -1.0 };
        let suf = if left { "L" } else { "R" };
        let side_dir = lat * s;

        // Arms: inspect vertices outside torso half-width
        let mut arm_verts: Vec<V> = verts
            .iter()
            .copied()
            .filter(|&v| {
                v.1 >= lo.1 + 0.42 * h
                    && v.1 <= lo.1 + 0.88 * h
                    && (v - sym_origin).dot(side_dir) > torso_hw * 1.12
            })
            .collect();
        let arm_max_r = arm_verts
            .iter()
            .copied()
            .map(|v| (v - sym_origin).dot(side_dir))
            .fold(0.0f64, f64::max);
        let default_sh = chest_p + side_dir * (torso_hw * 0.92) + V(0.0, 0.04 * h, 0.0);
        let (sh_def, el_def, ha_def, tip_def) = if arm_verts.len() >= 6
            && arm_max_r > torso_hw * 1.45
        {
            let r0 = torso_hw * 1.12;
            let r_span = (arm_max_r - r0).max(0.05 * h);
            let arm_band = |u0: f64, u1: f64| -> Option<V> {
                let mut sum = V::default();
                let mut cnt = 0usize;
                for &v in &arm_verts {
                    let u = ((v - sym_origin).dot(side_dir) - r0) / r_span;
                    if u >= u0 && u <= u1 {
                        sum = sum + v;
                        cnt += 1;
                    }
                }
                (cnt > 0).then(|| sum * (1.0 / cnt as f64))
            };
            let sh = arm_band(0.0, 0.22).unwrap_or(default_sh);
            let el = arm_band(0.40, 0.62)
                .unwrap_or_else(|| sh + side_dir * (0.14 * h) - V(0.0, 0.04 * h, 0.0));
            let ha = arm_band(0.78, 0.96)
                .unwrap_or_else(|| el + side_dir * (0.14 * h) - V(0.0, 0.04 * h, 0.0));
            let tip = arm_band(0.92, 1.05).unwrap_or_else(|| ha + (ha - el).unit() * (0.06 * h));
            (sh, el, ha, tip)
        } else {
            arm_verts.clear();
            let sh = default_sh;
            let el = sh + side_dir * (0.14 * h) - V(0.0, 0.06 * h, 0.0);
            let ha = el + side_dir * (0.13 * h) - V(0.0, 0.06 * h, 0.0);
            let tip = ha + (ha - el).unit() * (0.06 * h);
            (sh, el, ha, tip)
        };

        let ua = landmarks.get(&format!("upper_arm.{suf}"), || sh_def);
        let fa = landmarks.get(&format!("forearm.{suf}"), || el_def);
        let ha = landmarks.get(&format!("hand.{suf}"), || ha_def);
        let ha_tail = landmarks.get(&format!("hand_tip.{suf}"), || tip_def);

        let ua_idx = bones.len();
        bones.push(BoneDef {
            name: format!("upper_arm.{suf}"),
            parent: Some(2),
            head: ua,
            tail: fa,
            is_twist: false,
            twist_source: None,
        });
        let fa_idx = bones.len();
        bones.push(BoneDef {
            name: format!("forearm.{suf}"),
            parent: Some(ua_idx),
            head: fa,
            tail: ha,
            is_twist: false,
            twist_source: None,
        });
        bones.push(BoneDef {
            name: format!("hand.{suf}"),
            parent: Some(fa_idx),
            head: ha,
            tail: ha_tail,
            is_twist: false,
            twist_source: None,
        });

        // Legs
        let leg_at = |y_target: f64, fallback_x: f64| -> V {
            band_centroid(verts, y_target - 0.04 * h, y_target + 0.04 * h, |v| {
                let dl = (v - sym_origin).dot(lat);
                dl * s > 0.002 && dl.abs() <= torso_hw * 1.4
            })
            .unwrap_or_else(|| V(pelvis_p.0, y_target, pelvis_p.2) + side_dir * fallback_x)
        };
        let th = landmarks.get(&format!("thigh.{suf}"), || {
            leg_at(crotch_y - 0.01 * h, 0.07 * h)
        });
        let sh = landmarks.get(&format!("shin.{suf}"), || leg_at(lo.1 + 0.25 * h, 0.07 * h));
        let ft = landmarks.get(&format!("foot.{suf}"), || {
            leg_at(lo.1 + 0.045 * h, 0.07 * h)
        });
        let toe = landmarks.get(&format!("toe.{suf}"), || {
            V(ft.0, lo.1 + 0.015 * h, ft.2) + front * (0.06 * h)
        });
        let toe_tail = toe + front * (0.04 * h);

        let th_idx = bones.len();
        bones.push(BoneDef {
            name: format!("thigh.{suf}"),
            parent: Some(0),
            head: th,
            tail: sh,
            is_twist: false,
            twist_source: None,
        });
        let sh_idx = bones.len();
        bones.push(BoneDef {
            name: format!("shin.{suf}"),
            parent: Some(th_idx),
            head: sh,
            tail: ft,
            is_twist: false,
            twist_source: None,
        });
        let ft_idx = bones.len();
        bones.push(BoneDef {
            name: format!("foot.{suf}"),
            parent: Some(sh_idx),
            head: ft,
            tail: toe,
            is_twist: false,
            twist_source: None,
        });
        bones.push(BoneDef {
            name: format!("toe.{suf}"),
            parent: Some(ft_idx),
            head: toe,
            tail: toe_tail,
            is_twist: false,
            twist_source: None,
        });
    }

    bones
}

fn generate_quadruped(
    verts: &[V],
    lo: V,
    hi: V,
    sym_origin: V,
    front: V,
    landmarks: &mut Marks,
) -> Vec<BoneDef> {
    let h = (hi.1 - lo.1).max(1e-4);
    let lat = V::Y.cross(front).unit();
    let f_min = verts
        .iter()
        .map(|v| v.dot(front))
        .fold(f64::INFINITY, f64::min);
    let f_max = verts
        .iter()
        .map(|v| v.dot(front))
        .fold(f64::NEG_INFINITY, f64::max);
    let f_len = (f_max - f_min).max(1e-4);
    let at_u = |u: f64, y_lo_f: f64, y_hi_f: f64| -> V {
        let tgt = f_min + u * f_len;
        let mut sum = V::default();
        let mut cnt = 0usize;
        for &v in verts {
            if (v.dot(front) - tgt).abs() <= 0.08 * f_len
                && v.1 >= lo.1 + y_lo_f * h
                && v.1 <= lo.1 + y_hi_f * h
            {
                sum = sum + v;
                cnt += 1;
            }
        }
        if cnt > 0 {
            let c = sum * (1.0 / cnt as f64);
            c - lat * (c - sym_origin).dot(lat)
        } else {
            let base = sym_origin + front * (tgt - sym_origin.dot(front));
            V(base.0, lo.1 + 0.65 * h, base.2)
        }
    };

    let pelvis_p = landmarks.get("pelvis", || at_u(0.24, 0.45, 0.90));
    let spine_p = landmarks.get("spine", || at_u(0.46, 0.45, 0.90));
    let chest_p = landmarks.get("chest", || at_u(0.68, 0.45, 0.92));
    let neck_p = landmarks.get("neck", || at_u(0.80, 0.55, 0.98));
    let head_p = landmarks.get("head", || at_u(0.90, 0.55, 1.0));
    let head_tail = head_p + front * (0.08 * f_len);

    let mut bones = vec![
        BoneDef {
            name: "pelvis".into(),
            parent: None,
            head: pelvis_p,
            tail: spine_p,
            is_twist: false,
            twist_source: None,
        },
        BoneDef {
            name: "spine".into(),
            parent: Some(0),
            head: spine_p,
            tail: chest_p,
            is_twist: false,
            twist_source: None,
        },
        BoneDef {
            name: "chest".into(),
            parent: Some(1),
            head: chest_p,
            tail: neck_p,
            is_twist: false,
            twist_source: None,
        },
        BoneDef {
            name: "neck".into(),
            parent: Some(2),
            head: neck_p,
            tail: head_p,
            is_twist: false,
            twist_source: None,
        },
        BoneDef {
            name: "head".into(),
            parent: Some(3),
            head: head_p,
            tail: head_tail,
            is_twist: false,
            twist_source: None,
        },
    ];

    for left in [true, false] {
        let s = if left { 1.0 } else { -1.0 };
        let suf = if left { "L" } else { "R" };
        let side_dir = lat * s;
        let side_leg = |u: f64, yf: f64| -> V {
            let tgt = f_min + u * f_len;
            let mut sum = V::default();
            let mut cnt = 0usize;
            for &v in verts {
                if (v.dot(front) - tgt).abs() <= 0.12 * f_len
                    && (v - sym_origin).dot(side_dir) > 0.002
                    && (v.1 - (lo.1 + yf * h)).abs() <= 0.12 * h
                {
                    sum = sum + v;
                    cnt += 1;
                }
            }
            if cnt > 0 {
                sum * (1.0 / cnt as f64)
            } else {
                let base =
                    sym_origin + front * (tgt - sym_origin.dot(front)) + side_dir * (0.15 * h);
                V(base.0, lo.1 + yf * h, base.2)
            }
        };

        for (is_front, prefix, parent_idx, u) in
            [(true, "front", 2usize, 0.68), (false, "hind", 0usize, 0.24)]
        {
            let up_name = format!("{prefix}_upper_leg.{suf}");
            let mid_name = format!("{prefix}_shin.{suf}");
            let paw_name = format!("{prefix}_paw.{suf}");
            let up = landmarks.get(&up_name, || side_leg(u, 0.55) + side_dir * (0.02 * h));
            let mid = landmarks.get(&mid_name, || {
                side_leg(u + if is_front { -0.02 } else { -0.03 }, 0.28)
            });
            let paw = landmarks.get(&paw_name, || side_leg(u, 0.05));
            let tail = paw + front * (0.04 * h);
            let i0 = bones.len();
            bones.push(BoneDef {
                name: up_name,
                parent: Some(parent_idx),
                head: up,
                tail: mid,
                is_twist: false,
                twist_source: None,
            });
            let i1 = bones.len();
            bones.push(BoneDef {
                name: mid_name,
                parent: Some(i0),
                head: mid,
                tail: paw,
                is_twist: false,
                twist_source: None,
            });
            bones.push(BoneDef {
                name: paw_name,
                parent: Some(i1),
                head: paw,
                tail,
                is_twist: false,
                twist_source: None,
            });
        }
    }

    if pelvis_p.dot(front) - f_min > 0.12 * f_len {
        let t0 = landmarks.get("tail_0", || at_u(0.12, 0.40, 0.85));
        let t1 = landmarks.get("tail_1", || at_u(0.03, 0.25, 0.80));
        let t_idx = bones.len();
        bones.push(BoneDef {
            name: "tail_0".into(),
            parent: Some(0),
            head: t0,
            tail: t1,
            is_twist: false,
            twist_source: None,
        });
        bones.push(BoneDef {
            name: "tail_1".into(),
            parent: Some(t_idx),
            head: t1,
            tail: t1 - front * (0.05 * f_len),
            is_twist: false,
            twist_source: None,
        });
    }

    bones
}

fn generate_custom(j: &J, span_max: f64) -> R<Vec<BoneDef>> {
    let items = j["bones"].items()?;
    if items.is_empty() {
        return fail("custom skeleton requires a non-empty 'bones' array");
    }
    let mut name_to_idx = BTreeMap::new();
    let mut raw = Vec::with_capacity(items.len());
    for (idx, item) in items.iter().enumerate() {
        let name = item["name"].s()?.to_string();
        if name_to_idx.insert(name.clone(), idx).is_some() {
            return fail(&format!("duplicate custom bone '{name}'"));
        }
        let head = V::from(item["head"].numbers::<3>()?);
        let tail = if item["tail"] != J::Null {
            Some(V::from(item["tail"].numbers::<3>()?))
        } else {
            None
        };
        let parent_name = item["parent"].s().ok().map(String::from);
        raw.push((name, parent_name, head, tail));
    }

    let mut children = vec![Vec::new(); raw.len()];
    let mut parents = vec![None; raw.len()];
    for (idx, (_, pname, _, _)) in raw.iter().enumerate() {
        if let Some(pn) = pname {
            let pid = *name_to_idx.get(pn).ok_or_else(|| {
                format!(
                    "unknown parent bone '{pn}'{}",
                    crate::discovery::name_help(pn, name_to_idx.keys().map(String::as_str))
                )
            })?;
            if pid == idx {
                return fail("bone cannot be its own parent");
            }
            parents[idx] = Some(pid);
            children[pid].push(idx);
        }
    }

    // Topological order check
    let mut visited = vec![0u8; raw.len()];
    let mut topo = Vec::with_capacity(raw.len());
    for start in 0..raw.len() {
        if visited[start] != 0 {
            continue;
        }
        let mut chain = Vec::new();
        let mut cur = Some(start);
        while let Some(u) = cur {
            if visited[u] == 1 {
                return fail("cyclic custom skeleton hierarchy");
            }
            if visited[u] == 2 {
                break;
            }
            visited[u] = 1;
            chain.push(u);
            cur = parents[u];
        }
        for u in chain.into_iter().rev() {
            visited[u] = 2;
            topo.push(u);
        }
    }

    let mut old_to_new = vec![0; raw.len()];
    for (new_idx, &old_idx) in topo.iter().enumerate() {
        old_to_new[old_idx] = new_idx;
    }

    let mut bones = Vec::with_capacity(raw.len());
    for &old_idx in &topo {
        let (ref name, _, head, tail_opt) = raw[old_idx];
        let parent = parents[old_idx].map(|p| old_to_new[p]);
        let tail = tail_opt.unwrap_or_else(|| {
            if let Some(&c) = children[old_idx].first() {
                raw[c].2
            } else if let Some(p) = parents[old_idx] {
                let d = (head - raw[p].2).unit();
                head + d * (0.12 * span_max)
            } else {
                head + V::Y * (0.15 * span_max)
            }
        });
        bones.push(BoneDef {
            name: name.clone(),
            parent,
            head,
            tail,
            is_twist: false,
            twist_source: None,
        });
    }
    Ok(bones)
}

fn add_twist_bones(bones: &mut Vec<BoneDef>, spec: &J, skeleton_kind: &str) -> R<()> {
    let targets: BTreeSet<String> = if *spec == J::Bool(true) {
        match skeleton_kind {
            "humanoid" => [
                "upper_arm.L",
                "upper_arm.R",
                "forearm.L",
                "forearm.R",
                "thigh.L",
                "thigh.R",
                "shin.L",
                "shin.R",
            ]
            .into_iter()
            .map(String::from)
            .collect(),
            "quadruped" => [
                "front_upper_leg.L",
                "front_upper_leg.R",
                "hind_upper_leg.L",
                "hind_upper_leg.R",
            ]
            .into_iter()
            .map(String::from)
            .collect(),
            _ => BTreeSet::new(),
        }
    } else if let Ok(items) = spec.items() {
        let mut s = BTreeSet::new();
        for x in items {
            s.insert(x.s()?.to_string());
        }
        s
    } else {
        return Ok(());
    };

    if targets.is_empty() {
        return Ok(());
    }

    let base_len = bones.len();
    for idx in 0..base_len {
        if !targets.contains(&bones[idx].name) {
            continue;
        }
        let b = bones[idx].clone();
        let tw_name = if let Some(stem) = b.name.strip_suffix(".L") {
            format!("{stem}_twist.L")
        } else if let Some(stem) = b.name.strip_suffix(".R") {
            format!("{stem}_twist.R")
        } else {
            format!("{}_twist", b.name)
        };
        let head = b.head.lerp(b.tail, 0.5);
        bones.push(BoneDef {
            name: tw_name,
            parent: Some(idx),
            head,
            tail: b.tail,
            is_twist: true,
            twist_source: Some(idx),
        });
    }
    Ok(())
}

pub fn generate(
    _m: &Model,
    rest_world: &World,
    mesh_indices: &[usize],
    j: &J,
    mesh_verts_world: &[Vec<V>],
) -> R<Arc<BuiltSkeleton>> {
    if mesh_indices.is_empty() {
        return fail("rig requires at least one mesh primitive");
    }
    let _ = rest_world;
    // Only the sequence of world-space points and the skeleton controls affect
    // inference. Skin edits, materials and output paths can share the result.
    type Key = (Vec<[u64; 3]>, [String; 7]);
    static CACHE: crate::bake_cache::BakeCache<Key, BuiltSkeleton> =
        crate::bake_cache::BakeCache::new();
    let limit = crate::system::cache_budget().shared;
    let key = if limit == 0 {
        Key::default()
    } else {
        (
            mesh_verts_world
                .iter()
                .flatten()
                .map(|v| v.a().map(f64::to_bits))
                .collect(),
            [
                "skeleton",
                "bones",
                "front",
                "landmarks",
                "landmark_space",
                "mirror_landmarks",
                "twist_bones",
            ]
            .map(|k| j[k].dump()),
        )
    };
    let (built, hit) = CACHE.get_or_bake(
        key,
        limit,
        || build(j, mesh_verts_world),
        |(verts, spec), b| {
            let strings = |v: &Vec<String>| {
                v.capacity() * size_of::<String>() + v.iter().map(String::capacity).sum::<usize>()
            };
            verts.capacity() * size_of::<[u64; 3]>()
                + spec.iter().map(String::capacity).sum::<usize>()
                + b.bones.capacity() * size_of::<BoneDef>()
                + b.bones
                    .iter()
                    .map(|bone| bone.name.capacity())
                    .sum::<usize>()
                + b.world.capacity() * size_of::<M>()
                + b.local.capacity() * size_of::<Tr>()
                + b.skeleton_kind.capacity()
                + strings(&b.estimated)
                + strings(&b.mirrored)
                + strings(&b.unused)
        },
    )?;
    crate::system::cache_event(if hit {
        "rig_skeleton_hit"
    } else {
        "rig_skeleton_miss"
    });
    for k in &built.unused {
        crate::system::adjusted(
            &format!("landmarks.{k}"),
            j["landmarks"][k.as_str()].clone(),
            J::Null,
            "landmark_not_used",
        );
    }
    Ok(built)
}

fn build(j: &J, mesh_verts_world: &[Vec<V>]) -> R<BuiltSkeleton> {
    let mut verts = Vec::new();
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for mv in mesh_verts_world {
        for &v in mv {
            verts.push(v);
            for k in 0..3 {
                lo[k] = lo[k].min(v.a()[k]);
                hi[k] = hi[k].max(v.a()[k]);
            }
        }
    }
    if verts.is_empty() {
        return fail("rig target meshes contain no vertices");
    }
    let lo = V::from(lo);
    let hi = V::from(hi);
    let span = hi - lo;
    let span_max = span.0.max(span.1).max(span.2).max(1e-4);

    let (front, front_source) = if j["front"] != J::Null {
        let f = V::from(j["front"].numbers::<3>()?);
        if f.1.abs() > 1e-6 || horizontal_dir(f).len() < 1e-6 {
            return fail("front must be a horizontal non-zero vector");
        }
        (horizontal_dir(f), "caller")
    } else {
        (V(0.0, 0.0, 1.0), "default")
    };
    let lateral = V::Y.cross(front).unit();

    let sym_origin = detect_symmetry_origin(&mut verts, lo, hi, lateral);
    let sym_x = sym_origin.0;
    let (at, mirrored) = parse_landmarks(j, lo, hi, sym_origin, lateral)?;
    let mut marks = Marks {
        at,
        used: BTreeSet::new(),
        estimated: Vec::new(),
    };
    let skeleton_kind = j["skeleton"].s().unwrap_or("humanoid").to_string();

    let mut bones = match skeleton_kind.as_str() {
        "humanoid" => generate_humanoid(&verts, lo, hi, sym_origin, front, &mut marks),
        "quadruped" => generate_quadruped(&verts, lo, hi, sym_origin, front, &mut marks),
        "custom" => generate_custom(j, span_max)?,
        other => return fail(&format!("unknown skeleton kind '{other}'")),
    };
    let mut unused = Vec::new();
    if let Ok(given) = j["landmarks"].obj() {
        for k in given.keys() {
            if !marks.used.contains(k) {
                unused.push(k.clone());
            }
        }
    }
    let mirrored: Vec<String> = mirrored
        .into_iter()
        .filter(|k| marks.used.contains(k))
        .collect();

    // Custom skeleton optional twist flag per bone
    if skeleton_kind == "custom"
        && let Ok(items) = j["bones"].items()
    {
        let mut custom_twists = Vec::new();
        for item in items {
            if item["twist"] == J::Bool(true) {
                custom_twists.push(st(item["name"].s()?));
            }
        }
        if !custom_twists.is_empty() {
            add_twist_bones(&mut bones, &arr(custom_twists), "custom")?;
        }
    }
    if j["twist_bones"] != J::Null && j["twist_bones"] != J::Bool(false) {
        add_twist_bones(&mut bones, &j["twist_bones"], &skeleton_kind)?;
    }

    // Build anatomically consistent local frames for every bone
    let mut world = Vec::with_capacity(bones.len());
    let mut local = Vec::with_capacity(bones.len());
    for (i, b) in bones.iter().enumerate() {
        let d = b.tail - b.head;
        let y_axis = if d.len() > 1e-6 { d.unit() } else { V::Y };
        let (x_axis, z_axis) = if y_axis.dot(lateral).abs() < 0.85 {
            let x = (lateral - y_axis * lateral.dot(y_axis)).unit();
            let z = x.cross(y_axis).unit();
            (x, z)
        } else {
            let z = (front - y_axis * front.dot(y_axis)).unit();
            let x = y_axis.cross(z).unit();
            (x, z)
        };
        let w = M([x_axis, y_axis, z_axis], b.head);
        let tr = if let Some(p) = b.parent {
            let wp: M = world[p];
            let qp = wp.decomp().q;
            let wi = w.decomp().q;
            Tr {
                t: wp.inv_dir(b.head - wp.1),
                q: (qp.inv() * wi).unit(),
                s: V(1.0, 1.0, 1.0),
            }
        } else {
            Tr {
                t: b.head,
                q: w.decomp().q.unit(),
                s: V(1.0, 1.0, 1.0),
            }
        };
        world.push(w);
        local.push(tr);
        let _ = i;
    }

    Ok(BuiltSkeleton {
        bones,
        world,
        local,
        symmetry_x: sym_x,
        front,
        front_source,
        skeleton_kind,
        estimated: marks.estimated,
        mirrored,
        unused,
    })
}

/// Where a bone's branch label came from.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum BranchFrom {
    Caller,
    Name,
    Fallback,
}

/// Branch label of a bone: the request's `branches` map (bone name -> label), else name
/// keywords, else "torso". Two labels are incompatible when they differ and neither is "torso".
pub fn branch_of<'a>(name: &str, map: &'a J) -> (&'a str, BranchFrom) {
    if let Ok(b) = map[name].s() {
        return (b, BranchFrom::Caller);
    }
    let n = name.to_ascii_lowercase();
    let has = |terms: &[&str]| terms.iter().any(|t| n.contains(t));
    let named = |b: &'static str| (b, BranchFrom::Name);
    if has(&["tail"]) {
        return named("tail");
    }
    if has(&["head", "neck", "skull", "jaw"]) {
        return named("head");
    }
    if let Some(left) = side(name) {
        if has(&["front", "fore"]) {
            return named(if left { "arm.L" } else { "arm.R" });
        }
        if has(&["hind", "back", "rear"]) {
            return named(if left { "leg.L" } else { "leg.R" });
        }
        if has(&["arm", "elbow", "wrist", "hand", "shoulder", "finger"]) {
            return named(if left { "arm.L" } else { "arm.R" });
        }
        if has(&[
            "thigh", "shin", "calf", "leg", "foot", "ankle", "toe", "knee", "paw",
        ]) {
            return named(if left { "leg.L" } else { "leg.R" });
        }
    }
    if has(&[
        "pelvis", "hips", "spine", "chest", "torso", "abdomen", "waist", "root",
    ]) {
        return named("torso");
    }
    ("torso", BranchFrom::Fallback)
}

/// Bones whose branch label came from the caller's map or from the fallback, as
/// `{"caller":[..],"fallback":[..]}` with empty lists left out; Null when every label came
/// from a name keyword.
pub fn branch_report<'n>(rows: impl IntoIterator<Item = (&'n str, BranchFrom)>) -> J {
    let (mut caller, mut fallback) = (Vec::new(), Vec::new());
    for (name, from) in rows {
        match from {
            BranchFrom::Caller => caller.push(st(name)),
            BranchFrom::Fallback => fallback.push(st(name)),
            BranchFrom::Name => {}
        }
    }
    let mut out = obj([]);
    if !caller.is_empty() {
        out["caller"] = arr(caller);
    }
    if !fallback.is_empty() {
        out["fallback"] = arr(fallback);
    }
    if out == obj([]) { J::Null } else { out }
}

pub fn branches_incompatible(a: &str, b: &str) -> bool {
    if a == b {
        return false;
    }
    if a == "torso" || b == "torso" {
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Mesh, Model};

    /// Legs (two posts, 0.1 deep) up to `split` h, then a body `body_depth` deep up to the head, all 1.8 m.
    fn legs_then_body(split: f64, body_depth: f64) -> Vec<V> {
        let h = 1.8;
        let mut verts = Vec::new();
        for y in 0..=180 {
            let yf = y as f64 / 180. * h;
            if yf < split * h {
                for s in [-1.0, 1.0] {
                    for x in [0.05, 0.13] {
                        verts.push(V(s * x, yf, -0.05));
                        verts.push(V(s * x, yf, 0.05));
                    }
                }
            } else {
                for x in [-0.18, -0.09, 0., 0.09, 0.18] {
                    verts.push(V(x, yf, -body_depth / 2.));
                    verts.push(V(x, yf, body_depth / 2.));
                }
            }
        }
        verts
    }

    #[test]
    fn a_skirt_hem_is_not_taken_for_the_crotch() {
        let crotch = |split: f64, depth: f64| {
            let verts = legs_then_body(split, depth);
            let y = detect_crotch_y(
                &verts,
                V(0., 0., 0.),
                1.8,
                V(0., 0., 0.),
                (V(1., 0., 0.), V(0., 0., 1.)),
                0.18,
            );
            y / 1.8
        };
        // trousers: the legs join the hips (1.3 x deeper) at 0.47 h, which is the crotch
        let pants = crotch(0.47, 0.13);
        assert!((pants - 0.47).abs() < 0.02, "trousers crotch at {pants} h");
        // a skirt flaring 4 x deeper than the legs from 0.2 h: the crotch is hidden, not at the hem
        // (the hem used to clamp to 0.36 h: thigh 0.10 h, shin 0.21 h, a pelvis that sinks with every step)
        let skirt = crotch(0.2, 0.4);
        assert!((skirt - 0.46).abs() < 1e-9, "skirt crotch at {skirt} h");
        // a short leg stance that really is split up to 0.40 h keeps its own crotch
        let short = crotch(0.40, 0.12);
        assert!(
            (short - 0.40).abs() < 0.02,
            "short-legged crotch at {short} h"
        );
    }

    #[test]
    fn symmetry_uses_both_ends_of_a_511_vertex_mesh() {
        let mut verts: Vec<_> = (-255..=255).map(|x| V(x as f64, 0., 0.)).collect();
        let hi = V(255., 0., 0.);
        let origin = detect_symmetry_origin(&mut verts, hi * -1., hi, V(1., 0., 0.));
        assert_eq!(origin.0, 0.);
    }

    #[test]
    fn humanoid_skeleton_has_consistent_bone_roll_and_twist_bones() {
        let mut verts = Vec::new();
        // Simple humanoid point cloud centered at x = 0.0
        for y in 0..=20 {
            let yf = y as f64 / 20.0 * 1.8;
            if yf < 0.85 {
                // Close legs centered at +-0.09
                for s in [-1.0, 1.0] {
                    verts.push(V(s * 0.07, yf, -0.05));
                    verts.push(V(s * 0.11, yf, 0.05));
                }
            } else {
                verts.push(V(-0.18, yf, -0.08));
                verts.push(V(0.18, yf, 0.08));
            }
        }
        // Extended T-pose arms
        for s in [-1.0, 1.0] {
            for r in [0.22, 0.45, 0.72] {
                verts.push(V(s * r, 1.42, -0.04));
                verts.push(V(s * r, 1.48, 0.04));
            }
        }
        let m = Model {
            deps: vec![],
            doc: J::Null,
            bin: vec![],
            names: vec!["Body".into()],
            parent: vec![None],
            order: vec![0],
            rest: vec![Tr::default()],
            meshes: vec![Mesh {
                targets: vec![],
                defaults: vec![],
                material: None,
                double_sided: false,
                uv: vec![],
                node: 0,
                verts: verts.clone(),
                normals: vec![],
                colors: vec![],
                shell_mask: vec![],
                triangles: vec![],
                weights: vec![],
                binds: vec![],
            }],
        };
        let rw = m.world(&m.rest);
        let j = parse(br#"{"skeleton":"humanoid","twist_bones":true}"#).unwrap();
        let meshes = [verts];
        let sk = generate(&m, &rw, &[0], &j, &meshes).unwrap();
        let mut revision = j.clone();
        revision["weight_edit"] = obj([("max_influences", num(2))]);
        let again = generate(&m, &rw, &[0], &revision, &meshes).unwrap();
        if crate::system::cache_budget().shared >= 1 << 20 {
            assert!(Arc::ptr_eq(&sk, &again));
        }
        revision["twist_bones"] = J::Bool(false);
        let plain = generate(&m, &rw, &[0], &revision, &meshes).unwrap();
        assert!(plain.bones.iter().all(|b| !b.is_twist));
        assert!(sk.symmetry_x.abs() < 0.04, "sym={}", sk.symmetry_x);
        assert!(sk.bones.iter().any(|b| b.name == "thigh.L"));
        assert!(sk.bones.iter().any(|b| b.name == "forearm_twist.L"));
        // Every bone's local +Y must align with head->tail
        for (i, b) in sk.bones.iter().enumerate() {
            let d = (b.tail - b.head).unit();
            assert!(sk.world[i].0[1].dot(d) > 0.999);
            // Right-handed det == +1
            let [x, y, z] = sk.world[i].0;
            assert!((x.dot(y.cross(z)) - 1.0).abs() < 1e-6);
        }
    }

    #[test]
    fn front_neg_z_swaps_left_right_for_humanoid_and_quadruped() {
        let mut h_verts = Vec::new();
        for y in 0..=20 {
            let yf = y as f64 / 20.0 * 1.8;
            if yf < 0.85 {
                for s in [-1.0, 1.0] {
                    h_verts.push(V(s * 0.07, yf, -0.05));
                    h_verts.push(V(s * 0.11, yf, 0.05));
                }
            } else {
                h_verts.push(V(-0.18, yf, -0.08));
                h_verts.push(V(0.18, yf, 0.08));
            }
        }
        for s in [-1.0, 1.0] {
            for r in [0.22, 0.45, 0.72] {
                h_verts.push(V(s * r, 1.42, -0.04));
                h_verts.push(V(s * r, 1.48, 0.04));
            }
        }

        let make_model = |verts: Vec<V>| Model {
            deps: vec![],
            doc: J::Null,
            bin: vec![],
            names: vec!["Body".into()],
            parent: vec![None],
            order: vec![0],
            rest: vec![Tr::default()],
            meshes: vec![Mesh {
                targets: vec![],
                defaults: vec![],
                material: None,
                double_sided: false,
                uv: vec![],
                node: 0,
                verts,
                normals: vec![],
                colors: vec![],
                shell_mask: vec![],
                triangles: vec![],
                weights: vec![],
                binds: vec![],
            }],
        };

        let bone = |sk: &BuiltSkeleton, name: &str| -> BoneDef {
            sk.bones
                .iter()
                .find(|b| b.name == name)
                .unwrap_or_else(|| panic!("missing bone {name}"))
                .clone()
        };

        let hm = make_model(h_verts.clone());
        let hrw = hm.world(&hm.rest);
        let j_pos = parse(br#"{"skeleton":"humanoid","front":[0,0,1]}"#).unwrap();
        let j_neg = parse(br#"{"skeleton":"humanoid","front":[0,0,-1]}"#).unwrap();
        let sk_pos = generate(&hm, &hrw, &[0], &j_pos, &[h_verts.clone()]).unwrap();
        let sk_neg = generate(&hm, &hrw, &[0], &j_neg, &[h_verts]).unwrap();

        for name in ["upper_arm", "thigh", "toe"] {
            let l_pos = bone(&sk_pos, &format!("{name}.L")).head.0;
            let r_pos = bone(&sk_pos, &format!("{name}.R")).head.0;
            assert!(
                r_pos < sk_pos.symmetry_x && sk_pos.symmetry_x < l_pos,
                "front=+Z expected {name}.R.x ({r_pos}) < sym ({}) < {name}.L.x ({l_pos})",
                sk_pos.symmetry_x
            );

            let l_neg = bone(&sk_neg, &format!("{name}.L")).head.0;
            let r_neg = bone(&sk_neg, &format!("{name}.R")).head.0;
            assert!(
                l_neg < sk_neg.symmetry_x && sk_neg.symmetry_x < r_neg,
                "front=-Z expected {name}.L.x ({l_neg}) < sym ({}) < {name}.R.x ({r_neg})",
                sk_neg.symmetry_x
            );
        }
        assert!(bone(&sk_pos, "toe.L").head.2 > bone(&sk_pos, "foot.L").head.2);
        assert!(bone(&sk_neg, "toe.L").head.2 < bone(&sk_neg, "foot.L").head.2);

        // Quadruped point cloud symmetric in X and Z
        let mut q_verts = Vec::new();
        for z in -6..=6 {
            let zf = z as f64 * 0.10;
            for y in 5..=10 {
                let yf = y as f64 * 0.10;
                q_verts.push(V(-0.18, yf, zf));
                q_verts.push(V(0.18, yf, zf));
            }
        }
        for s in [-1.0, 1.0] {
            for zf in [-0.34, -0.28, 0.20, 0.26] {
                for y in 0..=12 {
                    let yf = y as f64 * 0.05;
                    q_verts.push(V(s * 0.11, yf, zf));
                    q_verts.push(V(s * 0.16, yf, zf));
                }
            }
        }
        let qm = make_model(q_verts.clone());
        let qrw = qm.world(&qm.rest);
        let qj_pos = parse(br#"{"skeleton":"quadruped","front":[0,0,1]}"#).unwrap();
        let qj_neg = parse(br#"{"skeleton":"quadruped","front":[0,0,-1]}"#).unwrap();
        let q_pos = generate(&qm, &qrw, &[0], &qj_pos, &[q_verts.clone()]).unwrap();
        let q_neg = generate(&qm, &qrw, &[0], &qj_neg, &[q_verts]).unwrap();

        let fl_pos = bone(&q_pos, "front_upper_leg.L").head.0;
        let fr_pos = bone(&q_pos, "front_upper_leg.R").head.0;
        assert!(
            fr_pos < q_pos.symmetry_x && q_pos.symmetry_x < fl_pos,
            "quad front=+Z expected R ({fr_pos}) < sym ({}) < L ({fl_pos})",
            q_pos.symmetry_x
        );

        let fl_neg = bone(&q_neg, "front_upper_leg.L").head.0;
        let fr_neg = bone(&q_neg, "front_upper_leg.R").head.0;
        assert!(
            fl_neg < q_neg.symmetry_x && q_neg.symmetry_x < fr_neg,
            "quad front=-Z expected L ({fl_neg}) < sym ({}) < R ({fr_neg})",
            q_neg.symmetry_x
        );
    }
}
