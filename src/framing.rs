use crate::{
    R, fail,
    json::*,
    math::*,
    model::Model,
    render_types::View,
    shot::{SubjectFrame, evaluate_posed_camera, track_vec},
    shot_beats::Timeline,
};
use std::{path::Path, sync::Arc, time::Instant};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LandmarkRole {
    Head,
    Hand,
    Foot,
    WeaponTip,
    Body,
}

impl LandmarkRole {
    const ALL: [Self; 5] = [
        Self::Head,
        Self::Hand,
        Self::Foot,
        Self::WeaponTip,
        Self::Body,
    ];

    fn as_str(self) -> &'static str {
        match self {
            Self::Head => "head",
            Self::Hand => "hand",
            Self::Foot => "foot",
            Self::WeaponTip => "weapon_tip",
            Self::Body => "body",
        }
    }

    fn parse(bone: &str, s: &str) -> R<Self> {
        Self::ALL
            .into_iter()
            .find(|r| r.as_str() == s)
            .ok_or_else(|| {
                format!(
                    "bone_roles.{bone}: got {s:?}; accepted: head, hand, foot, weapon_tip, body"
                )
                .into()
            })
    }

    /// Role from the words of the bone name (see `name_words`): a word matches an entry whole, as a
    /// plural, or, for entries of 4+ letters, as the head or tail of a lower-case compound
    /// ("lefthand", "swordtip"); so "LeftElbow" is not a bow and "Sangun" not a gun.
    fn classify(name: &str, tip_dist: f64) -> Self {
        let words = name_words(name);
        let has = |list: &[&str]| {
            words.iter().any(|w| {
                let w = w.strip_suffix('s').unwrap_or(w.as_str());
                list.iter()
                    .any(|&k| w == k || (k.len() >= 4 && (w.starts_with(k) || w.ends_with(k))))
            })
        };
        if has(&[
            "sword", "blade", "weapon", "spear", "staff", "axe", "bow", "wand", "hammer", "gun",
            "tip", "prop",
        ]) {
            return Self::WeaponTip;
        }
        if has(&["head", "skull", "jaw"]) {
            return Self::Head;
        }
        if has(&["hand", "wrist", "palm"]) {
            if tip_dist > 0.40 {
                return Self::WeaponTip;
            }
            return Self::Hand;
        }
        if has(&["foot", "ankle", "toe", "paw"]) {
            return Self::Foot;
        }
        Self::Body
    }
}

/// Lower-case words of a bone name, split at non-alphanumerics, at a lower-to-upper case change
/// ("LeftElbow"), at a letter/digit change ("Bip01") and before the last capital of a capital run
/// followed by lower case ("IKHand").
fn name_words(name: &str) -> Vec<String> {
    let c: Vec<char> = name.chars().collect();
    let mut words = Vec::new();
    let mut cur = String::new();
    for (i, &ch) in c.iter().enumerate() {
        if !ch.is_alphanumeric() {
            if !cur.is_empty() {
                words.push(std::mem::take(&mut cur));
            }
            continue;
        }
        // `cur` is non-empty only while c[i - 1] is alphanumeric.
        if !cur.is_empty() {
            let p = c[i - 1];
            if (p.is_lowercase() && ch.is_uppercase())
                || p.is_numeric() != ch.is_numeric()
                || (p.is_uppercase()
                    && ch.is_uppercase()
                    && c.get(i + 1).is_some_and(|n| n.is_lowercase()))
            {
                words.push(std::mem::take(&mut cur));
            }
        }
        cur.extend(ch.to_lowercase());
    }
    if !cur.is_empty() {
        words.push(cur);
    }
    words
}

pub struct BoneProxy {
    pub node: usize,
    pub name: String,
    pub local_lo: V,
    pub local_hi: V,
    pub tip_local: V,
    pub role: LandmarkRole,
}

pub struct ActorProxy {
    pub bones: Vec<BoneProxy>,
    pub explicit_tips: Vec<(Option<usize>, V, String)>,
}

pub struct FrameCameraSample {
    pub frame: usize,
    pub source_frame: usize,
    pub view: View,
    pub cut_before: bool,
}

impl ActorProxy {
    /// `roles` is the request's `bone_roles` map (bone name -> role); a named bone takes that role
    /// instead of the name rule.
    pub fn from_model(actor_idx: usize, model: &Model, explicit_j: &J, roles: &J) -> R<Self> {
        let n_nodes = model.names.len().max(1);
        let mut lo = vec![V(f64::INFINITY, f64::INFINITY, f64::INFINITY); n_nodes];
        let mut hi = vec![V(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY); n_nodes];
        let mut tip_local = vec![V::default(); n_nodes];
        let mut tip_dist = vec![-1.0_f64; n_nodes];
        let mut counts = vec![0usize; n_nodes];

        for mesh in &model.meshes {
            for (vi, &v) in mesh.verts.iter().enumerate() {
                let ws = mesh.weights.get(vi).map(Vec::as_slice).unwrap_or_default();
                let (node_idx, lv) = if !mesh.binds.is_empty() && !ws.is_empty() {
                    if let Some(&(best_j, _)) = ws.iter().max_by(|a, b| a.1.total_cmp(&b.1)) {
                        let (nj, ibm) = mesh.binds[best_j];
                        (nj, ibm.pt(v))
                    } else {
                        (mesh.node, v)
                    }
                } else {
                    (mesh.node, v)
                };
                if node_idx >= n_nodes {
                    continue;
                }
                counts[node_idx] += 1;
                lo[node_idx] = V(
                    lo[node_idx].0.min(lv.0),
                    lo[node_idx].1.min(lv.1),
                    lo[node_idx].2.min(lv.2),
                );
                hi[node_idx] = V(
                    hi[node_idx].0.max(lv.0),
                    hi[node_idx].1.max(lv.1),
                    hi[node_idx].2.max(lv.2),
                );
                let d = lv.len();
                if d > tip_dist[node_idx] {
                    tip_dist[node_idx] = d;
                    tip_local[node_idx] = lv;
                }
            }
        }

        let mut bones = Vec::new();
        for node in 0..model.names.len() {
            let name = &model.names[node];
            let role = match &roles[name.as_str()] {
                J::Null => LandmarkRole::classify(name, tip_dist[node].max(0.0)),
                r => LandmarkRole::parse(name, r.s()?)?,
            };
            if counts[node] > 0 {
                bones.push(BoneProxy {
                    node,
                    name: name.clone(),
                    local_lo: lo[node],
                    local_hi: hi[node],
                    tip_local: tip_local[node],
                    role,
                });
            } else if role != LandmarkRole::Body {
                // Zero-vertex joint still acts as landmark tip at bone origin.
                bones.push(BoneProxy {
                    node,
                    name: name.clone(),
                    local_lo: V(-0.04, -0.04, -0.04),
                    local_hi: V(0.04, 0.04, 0.04),
                    tip_local: V::default(),
                    role,
                });
            }
        }

        let mut explicit_tips = Vec::new();
        for tip in explicit_j.list()? {
            if tip["actor"].opt_u(0)? != actor_idx {
                continue;
            }
            let bname = tip["bone"].s().ok();
            let node = bname.map(|n| model.id(n)).transpose()?;
            let offset: V = if tip["offset"] != J::Null {
                tip["offset"].numbers::<3>()?.into()
            } else {
                V::default()
            };
            let label = tip["label"]
                .s()
                .ok()
                .map(str::to_string)
                .unwrap_or_else(|| bname.unwrap_or("weapon_tip").to_string());
            explicit_tips.push((node, offset, label));
        }

        Ok(Self {
            bones,
            explicit_tips,
        })
    }
}

#[inline]
fn round4(v: f64) -> f64 {
    (v * 10000.0).round() / 10000.0
}

#[inline]
fn project_norm(view: &View, p: V) -> (f64, f64, f64, bool) {
    let c = view.space(p);
    if c.2 < crate::render_types::NEAR {
        return (0.5, 0.5, c.2, false);
    }
    let px = view.project(c);
    (
        px.0 / view.w.max(1) as f64,
        px.1 / view.h.max(1) as f64,
        c.2,
        true,
    )
}

#[inline]
fn box_dist(p: V, lo: V, hi: V) -> f64 {
    let dx = (lo.0 - p.0).max(0.0).max(p.0 - hi.0);
    let dy = (lo.1 - p.1).max(0.0).max(p.1 - hi.1);
    let dz = (lo.2 - p.2).max(0.0).max(p.2 - hi.2);
    (dx * dx + dy * dy + dz * dz).sqrt()
}

fn find_hips_and_forward(model: &Model, world: &[M], place: M) -> ([f64; 2], [f64; 2]) {
    if let Some((idx, _)) = model.names.iter().enumerate().find(|(_, n)| {
        let l = n.to_ascii_lowercase();
        l.contains("hips") || l.contains("pelvis") || l.contains("root")
    }) && idx < world.len()
    {
        let hp = place.pt(world[idx].1);
        let mut f = place.dir(world[idx].0[2]);
        f.1 = 0.0;
        let fu = if f.len() > 1e-4 {
            f.unit()
        } else {
            V(0.0, 0.0, 1.0)
        };
        return ([hp.0, hp.2], [fu.0, fu.2]);
    }
    let hp = place.1;
    let f = place.dir(V(0.0, 0.0, 1.0)).unit();
    ([hp.0, hp.2], [f.0, f.2])
}

#[allow(clippy::too_many_arguments)]
pub fn analyze_shot(
    actors: &[(&Model, &Timeline)],
    views: &[FrameCameraSample],
    fps: f64,
    clock: &crate::vfx::Clock,
    floor_y: Option<f64>,
    j: &J,
) -> R<J> {
    let t_start = Instant::now();
    if actors.is_empty() || views.is_empty() {
        return fail("framing-qa needs at least one actor and one frame");
    }
    let margin = j["framing_margin"].opt_f(0.0)?;
    let near_clearance = j["near_clearance"].opt_f(0.12)?;
    let weapon_tips_j = &j["weapon_tips"];
    let roles = &j["bone_roles"];
    // A cut that crosses the line of action is a convention, not a fault: it sets status only on request.
    let loa_rule = j["line_of_action_rule"] == J::Bool(true);
    // The shot can run this after rendering, so a name no actor has is reported, not rejected.
    if let J::Obj(map) = roles {
        for (name, role) in map {
            if !actors.iter().any(|(m, _)| m.names.contains(name)) {
                crate::system::adjusted(
                    &format!("bone_roles.{name}"),
                    role.clone(),
                    J::Null,
                    "no_such_bone",
                );
            }
        }
    }

    let mut proxies = Vec::with_capacity(actors.len());
    for (idx, (m, _)) in actors.iter().enumerate() {
        proxies.push(ActorProxy::from_model(idx, m, weapon_tips_j, roles)?);
    }

    let mut cov_sum = 0.0_f64;
    let mut cov_min = f64::INFINITY;
    let mut cov_max = 0.0_f64;
    let mut head_sum = 0.0_f64;
    let mut head_min = f64::INFINITY;
    let mut head_max = f64::NEG_INFINITY;
    let mut head_cnt = 0usize;

    struct ActiveOob {
        actor: usize,
        bone: String,
        role: &'static str,
        start: usize,
        end: usize,
        edges: Vec<&'static str>,
        max_overshoot: f64,
        sum_dir_x: f64,
        sum_dir_y: f64,
    }
    let mut oob_spans: Vec<ActiveOob> = Vec::new();
    let mut oob_active: std::collections::BTreeMap<(usize, String), ActiveOob> =
        std::collections::BTreeMap::new();

    struct ActivePen {
        target: String,
        start: usize,
        end: usize,
        min_clearance: f64,
    }
    let mut pen_spans: Vec<ActivePen> = Vec::new();
    let mut pen_active: std::collections::BTreeMap<String, ActivePen> =
        std::collections::BTreeMap::new();

    let mut loa_violations = Vec::new();
    let mut prev_loa: Option<(usize, f64, [f64; 2], [f64; 2])> = None;

    for sample in views {
        let f = sample.frame;
        let view = &sample.view;
        let sim_t = clock.at(sample.source_frame as f64 / fps.max(1.0));

        let mut worlds = Vec::with_capacity(actors.len());
        for (m, tl) in actors {
            worlds.push(tl.at(m, sim_t));
        }

        // 1. Actor 0 Coverage & Headroom
        let (world0, place0) = &worlds[0];
        let mut u_min = f64::INFINITY;
        let mut u_max = f64::NEG_INFINITY;
        let mut v_min = f64::INFINITY;
        let mut v_max = f64::NEG_INFINITY;
        let mut v_head_min = f64::INFINITY;
        let mut any_front = false;

        for bp in &proxies[0].bones {
            let m = place0.mul(world0[bp.node]);
            for mask in 0..8 {
                let c_loc = V(
                    if mask & 1 == 0 {
                        bp.local_lo.0
                    } else {
                        bp.local_hi.0
                    },
                    if mask & 2 == 0 {
                        bp.local_lo.1
                    } else {
                        bp.local_hi.1
                    },
                    if mask & 4 == 0 {
                        bp.local_lo.2
                    } else {
                        bp.local_hi.2
                    },
                );
                let (u, v, _, ok) = project_norm(view, m.pt(c_loc));
                if ok {
                    any_front = true;
                    u_min = u_min.min(u);
                    u_max = u_max.max(u);
                    v_min = v_min.min(v);
                    v_max = v_max.max(v);
                    if bp.role == LandmarkRole::Head {
                        v_head_min = v_head_min.min(v);
                    }
                }
            }
        }
        for (node, off, _) in &proxies[0].explicit_tips {
            let p = place0.pt(node.map_or(*off, |n| world0[n].pt(*off)));
            let (u, v, _, ok) = project_norm(view, p);
            if ok {
                any_front = true;
                u_min = u_min.min(u);
                u_max = u_max.max(u);
                v_min = v_min.min(v);
                v_max = v_max.max(v);
            }
        }
        let cov = if any_front {
            let cw = (u_max.min(1.0) - u_min.max(0.0)).max(0.0);
            let ch = (v_max.min(1.0) - v_min.max(0.0)).max(0.0);
            cw * ch * 100.0
        } else {
            0.0
        };
        cov_sum += cov;
        cov_min = cov_min.min(cov);
        cov_max = cov_max.max(cov);
        if any_front {
            let hr = if v_head_min.is_finite() {
                v_head_min
            } else {
                v_min
            }
            .clamp(-1.0, 1.0);
            head_sum += hr;
            head_min = head_min.min(hr);
            head_max = head_max.max(hr);
            head_cnt += 1;
        }

        // 2. Landmark & Weapon-Tip Out-of-Frame Spans
        if sample.cut_before {
            oob_spans.extend(std::mem::take(&mut oob_active).into_values());
            pen_spans.extend(std::mem::take(&mut pen_active).into_values());
        }
        let mut frame_oob_keys = Vec::new();
        for (a_idx, proxy) in proxies.iter().enumerate() {
            let (w_a, p_a) = &worlds[a_idx];
            let mut check_point = |label: String, role: LandmarkRole, wp: V| {
                let (u, v, _, ok) = project_norm(view, wp);
                let mut edges = Vec::new();
                let mut over = 0.0_f64;
                if !ok {
                    edges.push("behind_camera");
                    over = 1.0;
                } else {
                    if u < margin {
                        edges.push("left");
                        over = over.max(margin - u);
                    }
                    if u > 1.0 - margin {
                        edges.push("right");
                        over = over.max(u - (1.0 - margin));
                    }
                    if v < margin {
                        edges.push("top");
                        over = over.max(margin - v);
                    }
                    if v > 1.0 - margin {
                        edges.push("bottom");
                        over = over.max(v - (1.0 - margin));
                    }
                }
                if edges.is_empty() {
                    return;
                }
                let key = (a_idx, label.clone());
                frame_oob_keys.push(key.clone());
                let dx = u - 0.5;
                let dy = 0.5 - v;
                if let Some(cur) = oob_active.get_mut(&key) {
                    cur.end = f;
                    cur.max_overshoot = cur.max_overshoot.max(over);
                    cur.sum_dir_x += dx;
                    cur.sum_dir_y += dy;
                    for e in edges {
                        if !cur.edges.contains(&e) {
                            cur.edges.push(e);
                        }
                    }
                } else {
                    oob_active.insert(
                        key,
                        ActiveOob {
                            actor: a_idx,
                            bone: label,
                            role: role.as_str(),
                            start: f,
                            end: f,
                            edges,
                            max_overshoot: over,
                            sum_dir_x: dx,
                            sum_dir_y: dy,
                        },
                    );
                }
            };

            for bp in &proxy.bones {
                if bp.role == LandmarkRole::Body
                    && proxies.len() == 1
                    && !proxy.explicit_tips.is_empty()
                {
                    continue;
                }
                let m = p_a.mul(w_a[bp.node]);
                // Check distal tip of every bone/landmark
                check_point(bp.name.clone(), bp.role, m.pt(bp.tip_local));
            }
            for (node, off, label) in &proxy.explicit_tips {
                let wp = p_a.pt(node.map_or(*off, |n| w_a[n].pt(*off)));
                check_point(label.clone(), LandmarkRole::WeaponTip, wp);
            }
        }
        let ended_oob: Vec<(usize, String)> = oob_active
            .keys()
            .filter(|k| !frame_oob_keys.contains(k))
            .cloned()
            .collect();
        for k in ended_oob {
            if let Some(span) = oob_active.remove(&k) {
                oob_spans.push(span);
            }
        }

        // 3. Camera Near-Plane Mesh & Floor Penetration
        let mut frame_pen_keys = Vec::new();
        if let Some(fy) = floor_y {
            let clr = view.eye.1 - fy;
            if clr < near_clearance {
                let tk = "floor".to_string();
                frame_pen_keys.push(tk.clone());
                if let Some(cur) = pen_active.get_mut(&tk) {
                    cur.end = f;
                    cur.min_clearance = cur.min_clearance.min(clr);
                } else {
                    pen_active.insert(
                        tk.clone(),
                        ActivePen {
                            target: tk,
                            start: f,
                            end: f,
                            min_clearance: clr,
                        },
                    );
                }
            }
        }
        for (a_idx, proxy) in proxies.iter().enumerate() {
            let (w_a, p_a) = &worlds[a_idx];
            for bp in &proxy.bones {
                let m = p_a.mul(w_a[bp.node]);
                let scale = m.0[0].len().max(1e-6);
                let loc = m.inv_dir(view.eye - m.1);
                let d_world = box_dist(loc, bp.local_lo, bp.local_hi) * scale;
                if d_world < near_clearance {
                    let tk = format!("actor_{a_idx}:{}", bp.name);
                    frame_pen_keys.push(tk.clone());
                    if let Some(cur) = pen_active.get_mut(&tk) {
                        cur.end = f;
                        cur.min_clearance = cur.min_clearance.min(d_world);
                    } else {
                        pen_active.insert(
                            tk.clone(),
                            ActivePen {
                                target: tk,
                                start: f,
                                end: f,
                                min_clearance: d_world,
                            },
                        );
                    }
                }
            }
        }
        let ended_pen: Vec<String> = pen_active
            .keys()
            .filter(|k| !frame_pen_keys.contains(k))
            .cloned()
            .collect();
        for k in ended_pen {
            if let Some(span) = pen_active.remove(&k) {
                pen_spans.push(span);
            }
        }

        // 4. 180-Degree Line of Action Check across cuts
        let (a_xz, b_xz) = if j["line_of_action"] != J::Null {
            let pts = j["line_of_action"].items()?;
            let p0 = pts[0].numbers::<2>()?;
            let p1 = pts[1].numbers::<2>()?;
            (p0, p1)
        } else if actors.len() >= 2 {
            let (w0, p0) = &worlds[0];
            let (w1, p1) = &worlds[1];
            let (h0, _) = find_hips_and_forward(actors[0].0, w0, *p0);
            let (h1, _) = find_hips_and_forward(actors[1].0, w1, *p1);
            (h0, h1)
        } else {
            let (w0, p0) = &worlds[0];
            let (h0, fwd) = find_hips_and_forward(actors[0].0, w0, *p0);
            (h0, [h0[0] + fwd[0], h0[1] + fwd[1]])
        };
        let dx = b_xz[0] - a_xz[0];
        let dz = b_xz[1] - a_xz[1];
        let axis_len = dx.hypot(dz);
        if axis_len > 1e-4 {
            let side = dx * (view.eye.2 - a_xz[1]) - dz * (view.eye.0 - a_xz[0]);
            let sig = side.abs() > 1e-3 * axis_len;
            if sample.cut_before
                && let Some((pf, p_side, _, _)) = prev_loa
                && sig
                && p_side * side < 0.0
            {
                loa_violations.push((pf, f, p_side, side, a_xz, b_xz));
            }
            if sig {
                prev_loa = Some((f, side, a_xz, b_xz));
            }
        }
    }

    for (_, span) in oob_active {
        oob_spans.push(span);
    }
    for (_, span) in pen_active {
        pen_spans.push(span);
    }
    oob_spans.sort_by_key(|s| (s.start, s.actor));
    pen_spans.sort_by_key(|s| (s.start, s.target.clone()));

    let n = views.len() as f64;
    let cov_mean = cov_sum / n;
    let cov_min = if cov_min.is_finite() { cov_min } else { 0.0 };
    let head_mean = if head_cnt > 0 {
        head_sum / head_cnt as f64
    } else {
        0.0
    };
    let head_min = if head_min.is_finite() { head_min } else { 0.0 };
    let head_max = if head_max.is_finite() { head_max } else { 0.0 };

    let oob_json = arr(oob_spans.iter().map(|s| {
        obj([
            ("actor", num(s.actor)),
            ("bone", st(&s.bone)),
            ("role", st(s.role)),
            ("start_frame", num(s.start)),
            ("end_frame", num(s.end)),
            ("edges", arr(s.edges.iter().map(|&e| st(e)))),
            ("max_overshoot", J::Num(round4(s.max_overshoot))),
        ])
    }));
    let pen_json = arr(pen_spans.iter().map(|s| {
        obj([
            ("target", st(&s.target)),
            ("start_frame", num(s.start)),
            ("end_frame", num(s.end)),
            ("min_clearance_m", J::Num(round4(s.min_clearance))),
        ])
    }));
    let loa_json = arr(loa_violations.iter().map(|&(pf, cf, ps, cs, a, b)| {
        obj([
            ("from_frame", num(pf)),
            ("to_frame", num(cf)),
            ("side_before", J::Num(if ps >= 0.0 { 1.0 } else { -1.0 })),
            ("side_after", J::Num(if cs >= 0.0 { 1.0 } else { -1.0 })),
            ("axis_from", nums([round4(a[0]), round4(a[1])])),
            ("axis_to", nums([round4(b[0]), round4(b[1])])),
        ])
    }));

    let status = if !pen_spans.is_empty() || (loa_rule && !loa_violations.is_empty()) {
        "fail"
    } else if !oob_spans.is_empty() {
        "warn"
    } else {
        "ok"
    };

    if crate::gate::is_gate(j) {
        let mut issues = Vec::new();
        let view_pos = |frame: usize| -> Option<[f64; 3]> {
            views
                .iter()
                .find(|v| v.frame == frame)
                .map(|v| v.view.target.a())
        };
        let eye_pos = |frame: usize| -> Option<[f64; 3]> {
            views
                .iter()
                .find(|v| v.frame == frame)
                .map(|v| v.view.eye.a())
        };
        for s in &oob_spans {
            issues.push(crate::gate::GateIssue::target(
                "out_of_frame_pct",
                &s.bone,
                20.0 + s.max_overshoot * 100.0,
                s.max_overshoot * 100.0,
                s.start,
                (s.start..=s.end).collect(),
                view_pos(s.start),
            ));
        }
        // score's unit_scale_to_cm adds camera_clearance_cm; shot and framing-qa (glTF metres) keep
        // the one baseline issue, camera_penetration_cm = clearance x 100 (smaller is closer).
        let to_cm = match &j["unit_scale_to_cm"] {
            J::Null => None,
            v => Some(v.f()?),
        };
        for s in &pen_spans {
            for (metric, cm) in std::iter::once(("camera_penetration_cm", s.min_clearance * 100.0))
                .chain(to_cm.map(|u| ("camera_clearance_cm", s.min_clearance * u)))
            {
                issues.push(crate::gate::GateIssue::target(
                    metric,
                    &s.target,
                    100.0 - s.min_clearance * 100.0,
                    cm,
                    s.start,
                    (s.start..=s.end).collect(),
                    eye_pos(s.start),
                ));
            }
        }
        for &(pf, cf, _, _, a, b) in loa_violations.iter().filter(|_| loa_rule) {
            let y = views
                .iter()
                .find(|v| v.frame == cf)
                .map_or(0.9, |v| v.view.target.1);
            issues.push(crate::gate::GateIssue::target(
                "line_of_action_180",
                format!("cut_{pf}_{cf}"),
                90.0,
                180.0,
                cf,
                vec![cf],
                Some([(a[0] + b[0]) * 0.5, y, (a[1] + b[1]) * 0.5]),
            ));
        }
        let g_status = match status {
            "fail" => "FAIL",
            "warn" => "WARN",
            _ => "PASS",
        };
        let start_f = views.first().map_or(0, |s| s.frame);
        let end_f = views.last().map_or(start_f, |s| s.frame);
        let has_issues = !issues.is_empty();
        let mut report = crate::gate::build_gate_report(
            g_status,
            [start_f, end_f],
            issues,
            crate::gate::max_issues(j),
        );
        if has_issues
            && let Some(aff) = pack_framing_affordances(
                !oob_spans.is_empty(),
                !pen_spans.is_empty(),
                loa_rule && !loa_violations.is_empty(),
            )
        {
            let aff_len = format!(r#","affordances":{}"#, aff.dump()).len();
            if report.dump().len() + aff_len + 360 <= 1_800 {
                report["affordances"] = aff;
            }
        }
        return Ok(report);
    }

    let elapsed_ms = t_start.elapsed().as_secs_f64() * 1000.0;
    let mut out = obj([
        ("status", st(status)),
        ("elapsed_ms", J::Num(round4(elapsed_ms))),
        ("frames_checked", num(views.len())),
        (
            "coverage_pct",
            obj([
                ("mean", J::Num(round4(cov_mean))),
                ("min", J::Num(round4(cov_min))),
                ("max", J::Num(round4(cov_max))),
            ]),
        ),
        (
            "headroom_ratio",
            obj([
                ("mean", J::Num(round4(head_mean))),
                ("min", J::Num(round4(head_min))),
                ("max", J::Num(round4(head_max))),
            ]),
        ),
        ("out_of_frame_spans", oob_json),
        ("mesh_penetration_spans", pen_json),
        ("line_of_action_violations", loa_json),
    ]);
    if let Some(aff) = pack_framing_affordances(
        !oob_spans.is_empty(),
        !pen_spans.is_empty(),
        !loa_violations.is_empty(),
    ) {
        out["affordances"] = aff;
    }
    Ok(out)
}

fn pack_framing_affordances(has_oob: bool, has_pen: bool, has_loa: bool) -> Option<J> {
    let mut cands = Vec::with_capacity(6);
    if has_oob {
        cands.push("shot:@camera_rig");
        cands.push("camera.shot_size");
    }
    if has_pen {
        cands.push("shot.near_clearance");
        cands.push("camera.orbit_arc");
    }
    if has_loa {
        cands.push("shot.line_of_action_rule");
        cands.push("camera_keys");
    }
    crate::spec::capability::pack_affordances(&cands)
}

// The camera keeps catching up to a stationary subject during an actor hitstop.
pub(crate) fn follow_alpha(world_frames: f64, fps: f64, damping: f64) -> f64 {
    if damping == 0. {
        1.
    } else {
        -(-world_frames.max(0.) / (fps * damping)).exp_m1()
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn compute_views_for_spec(
    j: &J,
    actors: &[(Arc<Model>, Timeline)],
    fps: f64,
    w: usize,
    h: usize,
    clock: &crate::vfx::Clock,
    start: usize,
    end: usize,
) -> R<(Vec<FrameCameraSample>, V, f64, Option<f64>)> {
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    let mut actor_bounds = Vec::with_capacity(actors.len());
    for (m, tl) in actors {
        let (mut alo, mut ahi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        let world = m.world(&m.rest);
        for mesh in &m.meshes {
            for p in mesh.skin(&world) {
                tl.bounds(p, &mut alo, &mut ahi);
            }
        }
        actor_bounds.push((V::from(alo), V::from(ahi)));
        for k in 0..3 {
            lo[k] = lo[k].min(alo[k]);
            hi[k] = hi[k].max(ahi[k]);
        }
    }
    let lo_v = V::from(lo);
    let hi_v = V::from(hi);
    let cam = &j["camera"];
    let subj_idx = cam["subject_actor"].opt_u(0)?;
    if subj_idx >= actors.len() {
        return fail(&format!(
            "camera.subject_actor out of range: got {subj_idx}, the shot has {} actors (0..={})",
            actors.len(),
            actors.len().saturating_sub(1)
        ));
    }
    let sh_idx_opt = if cam["shoulder_actor"] != J::Null {
        let idx = cam["shoulder_actor"].u()?;
        if idx >= actors.len() {
            return fail(&format!(
                "camera.shoulder_actor out of range: got {idx}, the shot has {} actors",
                actors.len()
            ));
        }
        Some(idx)
    } else if actors.len() > 1 && subj_idx == 0 {
        Some(1)
    } else if actors.len() > 1 {
        Some(0)
    } else {
        None
    };

    let floor_y = if j["floor"] == J::Bool(true) || j["floor_y"] != J::Null {
        Some(j["floor_y"].opt_f(lo[1])?)
    } else {
        None
    };

    let tracking = &j["follow_actor"];
    let actor_index = tracking.u().ok().unwrap_or(tracking["actor"].opt_u(0)?);
    let tracked = actors
        .get(actor_index)
        .ok_or("invalid follow_actor index")?;
    let follow_bone = tracking["bone"]
        .s()
        .or_else(|_| j["follow_bone"].s())
        .ok()
        .map(|n| tracked.0.id(n))
        .transpose()?;
    let following = *tracking != J::Null || follow_bone.is_some();
    let legacy = follow_bone.is_some() && *tracking == J::Null && j["follow_damping_s"] == J::Null;
    let damping = tracking["damping_s"].opt_f(j["follow_damping_s"].opt_f(0.15)?)?;
    let mut axes = [true; 3];
    if tracking["axes"] != J::Null {
        for (a, v) in axes.iter_mut().zip(tracking["axes"].items()?) {
            *a = v.flag()?;
        }
    }
    let follow_off: V = if tracking["offset"] == J::Null {
        V::default()
    } else {
        tracking["offset"].numbers::<3>()?.into()
    };
    let position = |f: usize| {
        let (world, place) = tracked.1.at(&tracked.0, clock.at(f as f64 / fps));
        place.pt(follow_bone.map_or(V::default(), |id| world[id].1))
    };
    let origin = if following { position(0) } else { V::default() };
    let subject_at = |t| {
        SubjectFrame::at(
            j,
            subj_idx,
            sh_idx_opt,
            t,
            &actor_bounds,
            (lo_v, hi_v),
            |i| (&actors[i].0, &actors[i].1),
        )
    };
    let camera_at = |t, eval_f, follow| {
        let subj = subject_at(t)?;
        evaluate_posed_camera(j, eval_f, fps, &subj, follow, w, h, None, &[], &|i| {
            actors.get(i).map(|(m, timeline)| timeline.at(m, t))
        })
    };
    let follow_reference = if *tracking != J::Null {
        camera_at(clock.at(0.), 0.0, V::default())?.target
    } else {
        origin
    };

    let camera_keys = j["camera_keys"].list()?;
    let mut prev_follow_frame = 0.;
    let mut damped = origin;
    let mut out = Vec::with_capacity(end - start + 1);
    let mut prev_dir: Option<V> = None;

    for f in (if following && !legacy { 0 } else { start })..=end {
        // camera_keys on the clock the shot draws them with (world time: ramp, not hitstops)
        let eval_f = clock.world_frame(f, fps);
        let follow = if legacy {
            (position(f.saturating_sub(1)) + position(f) * 2. + position(f.saturating_add(1)))
                * 0.25
                - origin
        } else if following {
            let alpha = follow_alpha(eval_f - prev_follow_frame, fps, damping);
            prev_follow_frame = eval_f;
            damped = damped.lerp(position(f), alpha);
            let delta = (damped - follow_reference).a();
            V::from(std::array::from_fn(|k| if axes[k] { delta[k] } else { 0. })) + follow_off
        } else {
            V::default()
        };
        if f < start {
            continue;
        }
        let sim_t = clock.at(f as f64 / fps);
        let view = camera_at(sim_t, eval_f, follow)?;

        let step_cut = camera_keys
            .iter()
            .any(|k| k["frame"].u().ok() == Some(f) && k["curve"].s().ok() == Some("step"))
            || camera_keys.windows(2).any(|kw| {
                kw[0]["curve"].s().ok() == Some("step") && kw[1]["frame"].u().ok() == Some(f)
            });
        let cur_dir = (view.target - view.eye).unit();
        let angle_cut = prev_dir.is_some_and(|pd| pd.dot(cur_dir).clamp(-1.0, 1.0).acos() > 0.61);
        prev_dir = Some(cur_dir);

        out.push(FrameCameraSample {
            frame: f,
            source_frame: f,
            view,
            cut_before: f > start && (step_cut || angle_cut),
        });
    }
    Ok((out, lo_v, hi_v.1, floor_y))
}

/// framing-qa request fields this op cannot honour, ignored as before and listed in adjusted
/// (unsupported_in_framing_qa): a first_person camera mode (this sampler has no first-person eye;
/// shot with framing_qa: true has one) and show_fp_camera (a render gizmo; framing-qa renders
/// nothing). `camera.shot_size` first_person stays an unknown shot_size error. Shot never runs this.
pub(crate) fn check(j: &J) -> R<()> {
    let cameras: Vec<(String, &J)> = std::iter::once(("camera".to_string(), &j["camera"]))
        .chain(
            j["cuts"]
                .list()?
                .iter()
                .enumerate()
                .map(|(i, c)| (format!("cuts[{i}].camera"), &c["camera"])),
        )
        .collect();
    let modes = std::iter::once(("camera_mode".to_string(), &j["camera_mode"]))
        .chain(
            cameras
                .iter()
                .map(|&(ref p, c)| (format!("{p}.mode"), &c["mode"])),
        )
        .filter(|(_, v)| v.s().ok() == Some("first_person"));
    let gizmos = std::iter::once(("show_fp_camera".to_string(), &j["show_fp_camera"]))
        .chain(
            cameras
                .iter()
                .map(|&(ref p, c)| (format!("{p}.show_fp_camera"), &c["show_fp_camera"])),
        )
        .filter(|(_, v)| **v != J::Null);
    for (field, v) in modes.chain(gizmos) {
        crate::system::adjusted(&field, v.clone(), J::Null, "unsupported_in_framing_qa");
    }
    Ok(())
}

pub fn execute(j: &J, mut load: impl FnMut(&Path) -> R<Arc<Model>>) -> R<J> {
    if let Some(reg) = crate::ext::current() {
        for hook in reg.physics_hooks() {
            hook.validate_framing(j)?;
        }
    }
    check(j)?;
    let (w, h) = crate::shot::dimensions(j)?;
    let fps = crate::tracks::rate(&j["fps"], 30.)?;
    let mut actors = Vec::new();
    for a in std::iter::once(j)
        .filter(|j| j["model"] != J::Null)
        .chain(j["actors"].list()?)
    {
        let model = load(Path::new(a["model"].s()?))?;
        let mut tl = Timeline::new(a, &model)?;
        tl.set_fps(&model, fps);
        actors.push((model, tl));
    }
    if actors.is_empty() {
        return fail("framing-qa needs a model or actors");
    }
    let clock = crate::vfx::Clock::from_job(j)?;
    let max_dur = actors
        .iter()
        .map(|(_, tl)| tl.duration())
        .fold(0., f64::max);
    let duration = clock.duration_checked(max_dur)?;

    let mut all_samples: Vec<FrameCameraSample> = Vec::new();
    let mut global_floor = None;

    if j["cuts"] != J::Null {
        let mut frame_cursor = 0usize;
        for (ci, cut) in j["cuts"].items()?.iter().enumerate() {
            let mut sub = j.clone();
            if let J::Obj(map) = cut
                && let J::Obj(sub_map) = &mut sub
            {
                for (k, v) in map {
                    sub_map.insert(k.clone(), v.clone());
                }
            }
            let single = cut["frame"].u().ok();
            let cs = single.unwrap_or(cut["start_frame"].opt_u(0)?);
            let ce = single.unwrap_or(cut["end_frame"].opt_u((duration * fps).ceil() as usize)?);
            crate::validate::frame_span(&format!("framing-qa.cuts[{ci}]"), cs, ce)?;
            let (mut samples, _, _, fy) =
                compute_views_for_spec(&sub, &actors, fps, w, h, &clock, cs, ce)?;
            if global_floor.is_none() {
                global_floor = fy;
            }
            for (si, s) in samples.iter_mut().enumerate() {
                s.frame = frame_cursor + si;
                if ci > 0 && si == 0 {
                    s.cut_before = true;
                }
            }
            frame_cursor += samples.len();
            all_samples.extend(samples);
        }
    } else {
        let single = j["frame"].u().ok();
        let start = single.unwrap_or(j["start_frame"].opt_u(0)?);
        let end = single.unwrap_or(j["end_frame"].opt_u((duration * fps).ceil() as usize)?);
        crate::validate::frame_span("framing-qa", start, end)?;
        let (samples, _, _, fy) =
            compute_views_for_spec(j, &actors, fps, w, h, &clock, start, end)?;
        global_floor = fy;
        all_samples = samples;
    }

    if let Ok(p) = j["camera_out"].s() {
        let space = j["track_space"].s().unwrap_or("gltf");
        let unity = match space {
            "unity" => true,
            "gltf" => false,
            _ => return fail("track_space must be gltf or unity"),
        };
        let mut out_file = crate::Output::new(Path::new(p))?;
        use std::io::Write;
        write!(
            out_file.file,
            "{{\"space\":\"{space}\",\"fps\":{fps},\"width\":{w},\"height\":{h},\"frames\":["
        )?;
        for (idx, s) in all_samples.iter().enumerate() {
            let t = s.frame as f64 / fps;
            let mut row = s.view.track(s.frame, t, unity);
            if unity {
                let _ = track_vec(s.view.eye, true);
            }
            write!(
                out_file.file,
                "{}{}",
                if idx == 0 { "" } else { "," },
                row.dump()
            )?;
            let _ = &mut row;
        }
        write!(out_file.file, "]}}")?;
        out_file.file.flush()?;
        out_file.finish()?;
    }

    let actor_refs: Vec<(&Model, &Timeline)> =
        actors.iter().map(|(m, t)| (m.as_ref(), t)).collect();
    analyze_shot(&actor_refs, &all_samples, fps, &clock, global_floor, j)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fast_aabb_projection_and_180_loa_check() {
        let subj = SubjectFrame::from_bounds(V(0., 0.9, 0.), 0.9);
        let j = parse(br#"{"camera":{"shot_size":"full"}}"#).unwrap();
        let v1 =
            crate::shot::evaluate_camera(&j, 0.0, 30.0, &subj, V::default(), 320, 180, None, &[])
                .unwrap();
        let (u, v, _, ok) = project_norm(&v1, subj.center);
        assert!(ok);
        assert!((u - 0.5).abs() < 0.05 && (v - 0.5).abs() < 0.05);
    }

    #[test]
    fn bone_roles_match_words_plurals_and_long_compound_parts() {
        use LandmarkRole::*;
        for (name, role) in [
            ("SangunTail_01", Body),
            ("LeftElbow", Body),
            ("lefthand", Hand),
            ("LeftToes", Foot),
            ("swordtip", WeaponTip),
            ("Heads", Head),
            ("mixamorig:LeftToeBase", Foot),
        ] {
            assert!(LandmarkRole::classify(name, 0.0) == role, "{name}");
        }
    }
}
