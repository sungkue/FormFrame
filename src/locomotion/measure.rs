//! `result.locomotion` (p§2.2): measurements of the locomotion output poses at the output fps, before
//! any later clip-edit stage. Tables are `{cols, rows}`; event tables carry rows only where something
//! happens. SI units in the reply (`mpu` = 9.81 / g converts model units); positions stay model units.
use super::{BodyKind, Clips, Foot, Girdle, Kind, LocoBody, LocoLimb, Planned, Request, Step};
use crate::{
    dynamics::kinetics::convex_hull_xz,
    json::*,
    kinematics::axis,
    math::{Q, Tr, V},
    model::{Model, World},
};
use std::f64::consts::TAU;

const LIMB_COLS: [&str; 7] = [
    "key", "end", "contact", "girdle", "hip_h_m", "len_m", "foot",
];
const STEP_COLS: [&str; 5] = ["limb", "td", "lo", "x", "z"];
const BALANCE_COLS: [&str; 6] = [
    "i",
    "zmp_out_cm",
    "zmp_out_s",
    "cp_out_cm",
    "flight_s",
    "margin_min_cm",
];
const PEAK_COLS: [&str; 8] = [
    "i",
    "a_h",
    "a_v",
    "jerk_plan",
    "yaw_dps",
    "yaw_acc_dps2",
    "Lz",
    "dLz",
];
const LIMIT_COLS: [&str; 6] = ["what", "field", "t0", "t1", "want", "used"];
const MOVE_POSE_COLS: [&str; 9] = [
    "leg_m",
    "stride_leg",
    "hip_drop",
    "hip_drop_at_s",
    "knee_max_deg",
    "knee_max_at_s",
    "root_shift_m",
    "tilt_max_deg",
    "end_split_m",
];
const SLIDE_COLS: [&str; 3] = ["limb", "td", "slide_cm"];
const REACH_COLS: [&str; 4] = ["limb", "t0", "t1", "deficit_cm"];
const COLLAPSE_COLS: [&str; 5] = ["i", "do", "at_s", "hip_drop", "tilt_max_deg"];

/// The report object and the GLB `extras.formframe_events` (retarget's shape: `foot_contacts` keyed
/// `#<contact node>`, inclusive frame spans of the planted mask).
#[allow(clippy::too_many_arguments)]
pub(crate) fn report(
    m: &Model,
    body: &LocoBody,
    req: &Request,
    clips: &Clips,
    p: &Planned,
    poses: &[Vec<Tr>],
    contact: &[Vec<bool>],
    fps: f64,
) -> (J, J) {
    let n = poses.len();
    let mpu = 9.81 / req.g;
    let cm = 100. * mpu;
    let worlds: Vec<World> = poses.iter().map(|pose| m.world(pose)).collect();
    let feet: Vec<Vec<V>> = worlds
        .iter()
        .map(|w| body.limbs.iter().map(|l| w[l.contact_node].1).collect())
        .collect();
    // A contact supports the body while its limb is in stance and its node is on the ground band.
    let band = body.ground_y + tuning(req, "contact_band") * body.hip_h;
    let planted: Vec<Vec<bool>> = (0..n)
        .map(|f| {
            (0..body.limbs.len())
                .map(|l| contact[f][l] && feet[f][l].1 <= band)
                .collect()
        })
        .collect();

    let (mut slide, mut reach) = (vec![], vec![]);
    let mut foot_contacts = obj([]);
    for (l, limb) in body.limbs.iter().enumerate() {
        let mut spans = vec![];
        for (a, b) in runs((0..n).map(|f| contact[f][l])) {
            let on: Vec<usize> = (a..=b).filter(|&f| planted[f][l]).collect();
            if let Some(&f0) = on.first() {
                let s = peak(on.iter().map(|&f| flat(feet[f][l] - feet[f0][l]))) * cm;
                if (s * 10.).round() > 0. {
                    slide.push(arr([st(&limb.key), r(a as f64 / fps, 3), r(s, 1)]));
                }
            }
            let held: Vec<usize> = (a..=b)
                .filter(|&f| at_limit(&worlds[f], limb.bones))
                .collect();
            if let (Some(&f0), Some(&f1)) = (held.first(), held.last()) {
                let lift = peak(held.iter().map(|&f| feet[f][l].1 - body.ground_y));
                reach.push(arr([
                    st(&limb.key),
                    r(f0 as f64 / fps, 3),
                    r(f1 as f64 / fps, 3),
                    r(lift * cm, 1),
                ]));
            }
            spans.push(arr([num(a), num(b)]));
        }
        foot_contacts[format!("#{}", limb.contact_node).as_str()] = arr(spans);
    }

    let (moves, drops) = pose_cols(m, body, p, &worlds, &feet, contact, fps, mpu);
    let collapse = collapse_rows(&moves, &drops);
    let mut out = obj([("moves", moves)]);
    put(&mut out, "collapse", &COLLAPSE_COLS, collapse);
    put(&mut out, "limits", &LIMIT_COLS, p.limits.clone());
    put(&mut out, "slide", &SLIDE_COLS, slide);
    put(&mut out, "reach", &REACH_COLS, reach);
    if !req.compact {
        let com: Vec<V> = worlds
            .iter()
            .map(|w| body.mass.com(w, &[body.root]))
            .collect();
        let resid = peak((0..n).filter_map(|f| Some(flat(com[f] - p.samples.get(f)?.com))));
        out["body"] = body_table(m, body, resid * cm, mpu);
        out["derived"] = p.derived.clone();
        let steps = p.steps.iter().map(|s| {
            let key = st(&body.limbs[s.limb].key);
            arr([key, r(s.td, 3), r(s.lo, 3), r(s.at.0, 3), r(s.at.2, 3)])
        });
        put(&mut out, "steps", &STEP_COLS, steps.collect());
        let (balance, peaks) = per_move(body, req, p, &worlds, &com, &feet, &planted, fps);
        put(&mut out, "balance", &BALANCE_COLS, balance);
        put(&mut out, "peaks", &PEAK_COLS, peaks);
    }

    let mut events = obj([
        ("fps", J::Num(fps)),
        ("duration_s", J::Num(n.saturating_sub(1) as f64 / fps)),
        ("foot_contacts", foot_contacts),
    ]);
    if let Some(t) = hit_time(body, req, clips, p) {
        let f = ((t * fps).round().max(0.) as usize).min(n.saturating_sub(1));
        events["hit_frame"] = num(f);
        events["hit_s"] = J::Num(f as f64 / fps);
    }
    (out, events)
}

/// The plan's `moves` table with the columns measured on the output poses:
/// `leg_m` (hip height h the gait scales by), `stride_leg`, `hip_drop` and `hip_drop_at_s` (largest
/// drop of a hip joint below its rest height, / h, and its time), `knee_max_deg` and `knee_max_at_s`
/// (largest planted knee flexion beyond rest), `root_shift_m` (largest horizontal distance of the root
/// from where the planned body path puts it: the COM match), `tilt_max_deg` (largest tilt of the root's
/// up axis from its rest up: bank and pitch lean), `end_split_m` (at the move's last frame,
/// the support-foot pair whose horizontal distance most differs from rest: that difference, signed).
/// Also returns each row's unrounded `hip_drop` (NaN where the move owns no output frame), so a
/// threshold test is not moved by the table's rounding.
#[allow(clippy::too_many_arguments)]
fn pose_cols(
    m: &Model,
    body: &LocoBody,
    p: &Planned,
    worlds: &[World],
    feet: &[Vec<V>],
    contact: &[Vec<bool>],
    fps: f64,
    mpu: f64,
) -> (J, Vec<f64>) {
    let rest = m.world(&m.rest);
    let h = body.hip_h;
    let flex = |w: &World, l: &LocoLimb| {
        let [a, b, c] = l.bones.map(|i| w[i].1);
        (b - a).unit().dot((c - b).unit()).clamp(-1., 1.).acos()
    };
    let rest_flex: Vec<f64> = body.limbs.iter().map(|l| flex(&rest, l)).collect();
    let rest_feet: Vec<V> = body.limbs.iter().map(|l| rest[l.contact_node].1).collect();
    let root_off = rest[body.root].1 - body.center;
    let yaw0 = body.forward.0.atan2(body.forward.2);
    let root_q = rest[body.root].decomp().q;
    let mut t = p.moves.clone();
    let mut rows = t["rows"].items().map(<[J]>::to_vec).unwrap_or_default();
    let mut drops = vec![f64::NAN; rows.len()];
    for (k, row) in rows.iter_mut().enumerate() {
        let fr: Vec<usize> = (0..worlds.len())
            .filter(|&f| p.samples.get(f).is_some_and(|s| s.mv == k))
            .collect();
        let stride = cell(&p.moves, k, "stride_m");
        let mut add = vec![r2(h * mpu), stride.map_or(J::Null, |s| r2(s / (h * mpu)))];
        let Some(&last) = fr.last() else {
            add.extend((0..7).map(|_| J::Null));
            if let J::Arr(v) = row {
                v.extend(add);
            }
            continue;
        };
        // (value, frame) maxima
        let (mut drop, mut knee, mut shift, mut tilt) =
            ((f64::MIN, 0), None::<(f64, usize)>, 0f64, 0f64);
        for &f in &fr {
            let (w, s) = (&worlds[f], &p.samples[f]);
            for (li, l) in body.limbs.iter().enumerate() {
                let d = (l.hip_h - (w[l.bones[0]].1.1 - body.ground_y)) / h;
                if d > drop.0 {
                    drop = (d, f);
                }
                let x = flex(w, l) - rest_flex[li];
                if contact[f][li] && knee.is_none_or(|(y, _)| x > y) {
                    knee = Some((x, f));
                }
            }
            let planned = s.center + axis(V::Y, (s.yaw - yaw0).to_degrees()).rot(root_off);
            shift = shift.max(flat(w[body.root].1 - planned));
            let up = (w[body.root].decomp().q * root_q.inv()).rot(V::Y);
            tilt = tilt.max(up.1.clamp(-1., 1.).acos());
        }
        let mut split = 0f64;
        for i in 0..rest_feet.len() {
            for j in i + 1..rest_feet.len() {
                let d = flat(feet[last][i] - feet[last][j]) - flat(rest_feet[i] - rest_feet[j]);
                if d.abs() > split.abs() {
                    split = d;
                }
            }
        }
        let at = |f: usize| r(f as f64 / fps, 2);
        drops[k] = drop.0;
        add.extend([
            r2(drop.0),
            at(drop.1),
            knee.map_or(J::Null, |x| r2(x.0.to_degrees())),
            knee.map_or(J::Null, |x| at(x.1)),
            r2(shift * mpu),
            r2(tilt.to_degrees()),
            r2(split * mpu),
        ]);
        if let J::Arr(v) = row {
            v.extend(add);
        }
    }
    let mut cols = t["cols"].items().map(<[J]>::to_vec).unwrap_or_default();
    cols.extend(MOVE_POSE_COLS.map(st));
    t["cols"] = J::Arr(cols);
    t["rows"] = J::Arr(rows);
    (t, drops)
}

/// A hip lower than this many hip heights below rest is no longer a stance: the planted IK has
/// pulled the girdle toward the ground (a too-long biped lunge, for example).
const COLLAPSE_HIP_DROP: f64 = 0.5;

/// `collapse` rows from a report's `moves` table: generated moves (an `act` plays an authored clip
/// that may crouch on purpose) whose unrounded hip drop (`drops`, one per row) passes
/// `COLLAPSE_HIP_DROP`.
fn collapse_rows(moves: &J, drops: &[f64]) -> Vec<J> {
    let Ok(cols) = moves["cols"].items() else {
        return vec![];
    };
    let at = |name: &str| cols.iter().position(|c| c.s().ok() == Some(name));
    let (Some(i), Some(what), Some(drop), Some(when), Some(tilt)) = (
        at("i"),
        at("do"),
        at("hip_drop"),
        at("hip_drop_at_s"),
        at("tilt_max_deg"),
    ) else {
        return vec![];
    };
    let mut out = vec![];
    for (k, row) in moves["rows"].items().unwrap_or_default().iter().enumerate() {
        let Ok(row) = row.items() else { continue };
        let cell = |k: usize| row.get(k).cloned().unwrap_or(J::Null);
        let is_act = row.get(what).and_then(|v| v.s().ok()) == Some("act");
        let raw = drops.get(k).copied().unwrap_or(f64::NAN);
        if !is_act && raw > COLLAPSE_HIP_DROP {
            out.push(arr([
                cell(i),
                cell(what),
                cell(when),
                cell(drop),
                cell(tilt),
            ]));
        }
    }
    out
}

/// One `metrics.warnings` line per `collapse` row of a report; `prefix` names the actor path.
pub(crate) fn collapse_warnings(report: &J, prefix: &str) -> Vec<String> {
    let rows = report["collapse"]["rows"].items().unwrap_or_default();
    rows.iter()
        .filter_map(|r| r.items().ok())
        .map(|r| {
            let f = |k: usize| r.get(k).and_then(|v| v.f().ok()).unwrap_or(0.);
            format!(
                "{prefix}locomotion.moves.{} ({}): the hips drop {} hip heights below rest at {} s \
                 (tilt {} deg), so the body collapses toward the ground; shorten the move, give \
                 the actor a cycle clip, or check moves[].do",
                f(0),
                r.get(1).and_then(|v| v.s().ok()).unwrap_or("move"),
                f(3),
                f(2),
                f(4),
            )
        })
        .collect()
}

/// `x` to 2 significant digits, at most 3 decimals.
fn r2(x: f64) -> J {
    if x == 0. {
        return J::Num(0.);
    }
    r(x, (1 - x.abs().log10().floor() as i32).min(3))
}

/// `balance` and `peaks` rows, one per move that owns output frames.
#[allow(clippy::too_many_arguments)]
fn per_move(
    body: &LocoBody,
    req: &Request,
    p: &Planned,
    worlds: &[World],
    com: &[V],
    feet: &[Vec<V>],
    planted: &[Vec<bool>],
    fps: f64,
) -> (Vec<J>, Vec<J>) {
    let (g, mpu) = (req.g, 9.81 / req.g);
    let cm = 100. * mpu;
    let pad = tuning(req, "foot_pad") * body.hip_h;
    let (vel, acc) = (d1(com, fps), d2(com, fps));
    // (ZMP margin, capture-point margin) per frame: inside the padded support polygon positive, model
    // units; None when no contact is planted (flight).
    let support: Vec<Option<(f64, f64)>> = (0..com.len())
        .map(|f| {
            let pts: Vec<(f64, f64)> = (0..feet[f].len())
                .filter(|&l| planted[f][l])
                .map(|l| (feet[f][l].0, feet[f][l].2))
                .collect();
            if pts.is_empty() {
                return None;
            }
            let hull = convex_hull_xz(pts);
            let (c, a, v) = (com[f], acc[f], vel[f]);
            let z = (c.1 - body.ground_y).max(0.);
            // the vertical force vanishes as c''_y -> -g: the ZMP runs off to infinity, kept finite here
            let k = z / (a.1 + g).max(1e-3 * g);
            let w = (z / g).sqrt();
            let zmp = (c.0 - k * a.0, c.2 - k * a.2);
            let cp = (c.0 + v.0 * w, c.2 + v.2 * w);
            Some((inside(zmp, &hull) + pad, inside(cp, &hull) + pad))
        })
        .collect();
    let yaw = headings(body, worlds);
    let (yaw_v, yaw_a) = (d1(&yaw, fps), d2(&yaw, fps));
    let spin = spin_y(body, worlds, fps, mpu);
    let spin_d = d1(&spin, fps);

    let (mut balance, mut peaks) = (vec![], vec![]);
    for k in 0..req.moves.len() {
        let fr: Vec<usize> = (0..com.len())
            .filter(|&f| p.samples.get(f).is_some_and(|s| s.mv == k))
            .collect();
        if fr.is_empty() {
            continue;
        }
        let on: Vec<(f64, f64)> = fr.iter().filter_map(|&f| support[f]).collect();
        let zmp_out: Vec<f64> = on.iter().map(|s| (-s.0).max(0.)).collect();
        balance.push(arr([
            num(k),
            r(peak(zmp_out.iter().copied()) * cm, 1),
            r(zmp_out.iter().filter(|&&x| x > 0.).count() as f64 / fps, 2),
            r(peak(on.iter().map(|s| -s.1)) * cm, 1),
            r((fr.len() - on.len()) as f64 / fps, 2),
            on.iter()
                .map(|s| s.0)
                .reduce(f64::min)
                .map_or(J::Null, |x| r(x * cm, 1)),
        ]));
        let at = |x: &[f64]| peak(fr.iter().map(|&f| x[f].abs()));
        peaks.push(arr([
            num(k),
            r(peak(fr.iter().map(|&f| flat(acc[f]))) * mpu, 2),
            r(peak(fr.iter().map(|&f| acc[f].1.abs())) * mpu, 2),
            r(
                peak(fr.iter().map(|&f| p.jerk.get(f).map_or(0., |j| j.abs()))),
                2,
            ),
            r(at(&yaw_v).to_degrees(), 1),
            r(at(&yaw_a).to_degrees(), 1),
            r(at(&spin), 2),
            r(at(&spin_d), 2),
        ]));
    }
    (balance, peaks)
}

/// Body heading per frame (rad about +Y, 0 = +Z, unwrapped): the rig forward carried by the root.
fn headings(body: &LocoBody, worlds: &[World]) -> Vec<f64> {
    let local = worlds[0][body.root].inv_dir(body.forward);
    let mut yaw: Vec<f64> = Vec::with_capacity(worlds.len());
    for w in worlds {
        let d = w[body.root].dir(local);
        let mut y = d.0.atan2(d.2);
        if let Some(&prev) = yaw.last() {
            y += ((prev - y) / TAU).round() * TAU;
        }
        yaw.push(y);
    }
    yaw
}

/// Vertical angular momentum about the COM per frame (kg m^2/s): sum of m_b [(r_b - c) x (v_b - v_c)]_y
/// + m_b k_b^2 w_b,y over the mass segments.
fn spin_y(body: &LocoBody, worlds: &[World], fps: f64, mpu: f64) -> Vec<f64> {
    let n = worlds.len();
    let segs: Vec<_> = body.mass.bones.iter().collect();
    let pos: Vec<Vec<V>> = segs
        .iter()
        .map(|&(&b, bm)| worlds.iter().map(|w| w[b].pt(bm.local_com) * mpu).collect())
        .collect();
    let vel: Vec<Vec<V>> = pos.iter().map(|x| d1(x, fps)).collect();
    let rot: Vec<Vec<Q>> = segs
        .iter()
        .map(|&(&b, _)| worlds.iter().map(|w| w[b].decomp().q).collect())
        .collect();
    let c: Vec<V> = worlds
        .iter()
        .map(|w| body.mass.com(w, &[body.root]) * mpu)
        .collect();
    let vc = d1(&c, fps);
    (0..n)
        .map(|f| {
            let (a, b) = (f.saturating_sub(1), (f + 1).min(n - 1));
            segs.iter()
                .enumerate()
                .map(|(i, &(_, bm))| {
                    let (u, v) = (pos[i][f] - c[f], vel[i][f] - vc[f]);
                    let w_y = omega(rot[i][a], rot[i][b], (b - a) as f64 / fps).1;
                    bm.mass_kg * (u.2 * v.0 - u.0 * v.2 + bm.gyration_sq * mpu * mpu * w_y)
                })
                .sum::<f64>()
        })
        .collect()
}

fn body_table(m: &Model, body: &LocoBody, resid_cm: f64, mpu: f64) -> J {
    let name = |i: usize| st(&m.names[i]);
    let limbs = body.limbs.iter().map(|l| {
        arr([
            st(&l.key),
            name(l.bones[2]),
            name(l.contact_node),
            st(match l.girdle {
                Girdle::Hind => "hind",
                Girdle::Front => "front",
            }),
            r(l.hip_h * mpu, 3),
            r(l.len * mpu, 3),
            st(match l.foot {
                Foot::Plantigrade => "plantigrade",
                Foot::Digitigrade => "digitigrade",
            }),
        ])
    });
    obj([
        (
            "plan",
            st(match body.kind {
                BodyKind::Biped => "biped",
                BodyKind::Quadruped => "quadruped",
                BodyKind::Custom => "custom",
            }),
        ),
        ("fwd", arr([r(body.forward.0, 3), r(body.forward.2, 3)])),
        ("fwd_src", st(body.fwd_src)),
        ("mass_kg", r(body.mass.total_mass_kg, 1)),
        ("com_h_m", r((body.com_rest.1 - body.ground_y) * mpu, 3)),
        ("com_resid_cm", r(resid_cm, 1)),
        ("root", name(body.root)),
        ("head", body.head.map_or(J::Null, name)),
        ("spine_n", num(body.spine.len())),
        ("neck_n", num(body.neck.len())),
        ("tails", arr(body.tails.iter().map(|t| num(t.len())))),
        ("limbs", table(&LIMB_COLS, limbs.collect())),
    ])
}

/// Output seconds of the first action hit: an `act` at its clip / request `hit_s`; a lunge or pounce
/// at its first touchdown after the move starts (front limbs; any limb on a biped).
fn hit_time(body: &LocoBody, req: &Request, clips: &Clips, p: &Planned) -> Option<f64> {
    req.moves.iter().enumerate().find_map(|(k, mv)| {
        let t0 = cell(&p.moves, k, "t0")?;
        match mv.kind {
            Kind::Act => clips.acts.get(&k)?.hit_s.map(|h| t0 + h),
            Kind::Lunge | Kind::Pounce => {
                let t1 = cell(&p.moves, k, "t1")?;
                let lands = |s: &&Step| {
                    s.td > t0
                        && s.td <= t1
                        && (body.kind == BodyKind::Biped
                            || body.limbs[s.limb].girdle == Girdle::Front)
                };
                p.steps
                    .iter()
                    .filter(lands)
                    .map(|s| s.td)
                    .min_by(f64::total_cmp)
            }
            _ => None,
        }
    })
}

/// The two-bone chain stands at full extension or at its fold limit |upper - lower| (where
/// `kinematics::ik` clamps a goal it cannot reach); 1e-6 relative is float noise.
fn at_limit(w: &World, [a, b, c]: [usize; 3]) -> bool {
    let (x, y, z) = (w[a].1, w[b].1, w[c].1);
    let (l, h, d) = ((y - x).len(), (z - y).len(), (z - x).len());
    let eps = (l + h) * 1e-6;
    d >= l + h - eps || d <= (l - h).abs() + eps
}

fn tuning(req: &Request, key: &str) -> f64 {
    match req.tuning.get(key) {
        Some(J::Num(x)) => *x,
        _ => unreachable!("parse fills every tuning default, {key} included"),
    }
}

/// Cell `name` of row `k` of a `{cols, rows}` table.
fn cell(t: &J, k: usize, name: &str) -> Option<f64> {
    let i = t["cols"]
        .items()
        .ok()?
        .iter()
        .position(|c| c.s().ok() == Some(name))?;
    t["rows"]
        .items()
        .ok()?
        .get(k)?
        .items()
        .ok()?
        .get(i)?
        .f()
        .ok()
}

/// Sets `out[key]` to a `{cols, rows}` table when it has rows.
fn put(out: &mut J, key: &str, cols: &[&str], rows: Vec<J>) {
    if !rows.is_empty() {
        out[key] = table(cols, rows);
    }
}

fn table(cols: &[&str], rows: Vec<J>) -> J {
    obj([
        ("cols", arr(cols.iter().map(|c| st(c)))),
        ("rows", J::Arr(rows)),
    ])
}

/// `x` rounded to `d` decimals (no negative zero).
fn r(x: f64, d: i32) -> J {
    let k = 10f64.powi(d);
    J::Num((x * k).round() / k + 0.)
}

/// The largest value, 0 when there is none above 0.
fn peak(x: impl Iterator<Item = f64>) -> f64 {
    x.fold(0., f64::max)
}

/// Horizontal length (x, z) of `v`.
fn flat(v: V) -> f64 {
    v.0.hypot(v.2)
}

/// Inclusive index spans of the true runs.
fn runs(mask: impl Iterator<Item = bool>) -> Vec<(usize, usize)> {
    let (mut out, mut open, mut n) = (vec![], None, 0);
    for (f, on) in mask.enumerate() {
        match (on, open) {
            (true, None) => open = Some(f),
            (false, Some(a)) => {
                out.push((a, f - 1));
                open = None;
            }
            _ => {}
        }
        n = f + 1;
    }
    if let Some(a) = open {
        out.push((a, n - 1));
    }
    out
}

/// Signed distance of `p` from the boundary of the convex `hull` (counter-clockwise in (x, z), as
/// `convex_hull_xz` returns it): positive inside; a hull of 1-2 points has no inside.
fn inside(p: (f64, f64), hull: &[(f64, f64)]) -> f64 {
    let n = hull.len();
    let mut d = f64::INFINITY;
    let mut within = n >= 3;
    for i in 0..n {
        let (a, b) = (hull[i], hull[(i + 1) % n]);
        let (ex, ez, px, pz) = (b.0 - a.0, b.1 - a.1, p.0 - a.0, p.1 - a.1);
        let len2 = ex * ex + ez * ez;
        let t = if len2 > 0. {
            ((px * ex + pz * ez) / len2).clamp(0., 1.)
        } else {
            0.
        };
        d = d.min((px - t * ex).hypot(pz - t * ez));
        within &= ex * pz - ez * px >= 0.;
    }
    if within { d } else { -d }
}

/// First derivative per sample: central differences, one-sided at the ends.
fn d1<T: Copy + std::ops::Sub<Output = T> + std::ops::Mul<f64, Output = T>>(
    x: &[T],
    fps: f64,
) -> Vec<T> {
    let n = x.len();
    (0..n)
        .map(|f| {
            let (a, b) = (f.saturating_sub(1), (f + 1).min(n - 1));
            (x[b] - x[a]) * (fps / (b - a).max(1) as f64)
        })
        .collect()
}

/// Second derivative per sample: (x[f+1] - 2 x[f] + x[f-1]) fps^2; an end takes its neighbour's;
/// zero below 3 samples.
fn d2<T: Copy + std::ops::Sub<Output = T> + std::ops::Mul<f64, Output = T>>(
    x: &[T],
    fps: f64,
) -> Vec<T> {
    let n = x.len();
    (0..n)
        .map(|f| {
            if n < 3 {
                return x[f] * 0.;
            }
            let c = f.clamp(1, n - 2);
            ((x[c + 1] - x[c]) - (x[c] - x[c - 1])) * (fps * fps)
        })
        .collect()
}

/// World angular velocity (rad/s) taking rotation `a` to `b` over `dt` seconds (zero when dt is 0).
fn omega(a: Q, b: Q, dt: f64) -> V {
    if dt <= 0. {
        return V::default();
    }
    let rel = b * a.inv();
    // q and -q are the same rotation: take the short way round
    let s = if rel.1 < 0. { -1. } else { 1. };
    rel.0.unit() * (s * 2. * rel.0.len().atan2(rel.1.abs()) / dt)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collapse_tests_the_unrounded_hip_drop() {
        // both rows read 0.5 in the table; only the one measured above the threshold collapses
        let moves = obj([
            (
                "cols",
                arr(["i", "do", "hip_drop", "hip_drop_at_s", "tilt_max_deg"].map(st)),
            ),
            (
                "rows",
                arr([
                    arr([num(0), st("lunge"), J::Num(0.5), J::Num(1.), J::Num(10.)]),
                    arr([num(1), st("lunge"), J::Num(0.5), J::Num(2.), J::Num(10.)]),
                    arr([num(2), st("act"), J::Num(0.9), J::Num(3.), J::Num(10.)]),
                ]),
            ),
        ]);
        let rows = collapse_rows(&moves, &[0.504, 0.496, 0.9]);
        assert_eq!(rows.len(), 1, "{rows:?}");
        assert_eq!(rows[0].items().unwrap()[0].f().unwrap(), 0.);
    }
}
