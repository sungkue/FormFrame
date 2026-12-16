//! Relative actor placement (`actors[].stage`, w3g 2.5) and the `locomotion` object staged walks hand
//! to w3p (PLAN I5). Distances are pelvis to pelvis on XZ (bounds centre for a model without a pelvis);
//! yaw is degrees about +Y, + turns +Z toward +X; a staged actor stands at the offset y of its `from`.

use crate::{
    R, acting::Walk, body::Body, fail, gate::round1, json::*, math::*, model::Model,
    motion_diff::round2,
};
use std::sync::Arc;

/// Pelvis-to-pelvis distance (m) per proxemic zone: midpoints of Hall's ranges (`tool preset proxemics`).
pub(crate) const PROXEMICS: [(&str, f64); 4] = [
    ("intimate", 0.3),
    ("personal", 0.8),
    ("social", 2.4),
    ("public", 5.6),
];
/// `stage.dist` when absent: social.
const DIST_DEFAULT_M: f64 = 2.4;
/// `stage.gap_m` when absent: clearance between a `behind` set piece and the actor's pelvis.
const GAP_DEFAULT_M: f64 = 0.6;

/// A proxemic zone name or metres >= 0.
pub(crate) fn distance(v: &J, field: &str) -> R<f64> {
    match v {
        J::Str(s) => {
            if let Some(&(_, m)) = PROXEMICS.iter().find(|(n, _)| *n == s.as_str()) {
                return Ok(m);
            }
        }
        J::Num(m) if m.is_finite() && *m >= 0. => return Ok(*m),
        _ => {}
    }
    fail(&format!(
        "{field}: expected intimate, personal, social, public or metres >= 0, got {}",
        v.got()
    ))
}

enum Face {
    Actor(usize),
    /// Yaw measured like `bearing_deg`: from the `from` actor's facing.
    Deg(f64),
}

struct Stage {
    from: usize,
    dist: f64,
    bearing_deg: f64,
    face: Face,
    behind: Option<usize>,
    gap_m: f64,
}

impl Stage {
    fn parse(j: &J, labels: &[String], me: usize, path: &str) -> R<Stage> {
        let find = |key: &str, v: &J| -> R<usize> {
            let field = format!("{path}stage.{key}");
            let J::Str(name) = v else {
                return fail(&format!(
                    "{field}: expected an actor label, got {}",
                    v.got()
                ));
            };
            match labels.iter().position(|l| l == name) {
                Some(i) if i == me => fail(&format!("{field}: '{name}' is this actor")),
                Some(i) => Ok(i),
                None => fail(&format!(
                    "{field}: no actor '{name}'; actors: {}",
                    labels.join(",")
                )),
            }
        };
        let from = find("from", &j["from"])?;
        let face = match &j["face"] {
            J::Null => Face::Actor(from),
            J::Num(d) => Face::Deg(*d),
            v => Face::Actor(find("face", v)?),
        };
        let behind = match &j["behind"] {
            J::Null => None,
            v => Some(find("behind", v)?),
        };
        let num = |key: &str, d: f64| {
            j[key]
                .opt_f(d)
                .map_err(|e| format!("{path}stage.{key}: {e}"))
        };
        Ok(Stage {
            from,
            dist: match &j["dist"] {
                J::Null => DIST_DEFAULT_M,
                v => distance(v, &format!("{path}stage.dist"))?,
            },
            bearing_deg: num("bearing_deg", 0.)?,
            face,
            behind,
            gap_m: num("gap_m", GAP_DEFAULT_M)?,
        })
    }

    fn refs(&self) -> impl Iterator<Item = usize> {
        let face = match self.face {
            Face::Actor(k) => Some(k),
            Face::Deg(_) => None,
        };
        [Some(self.from), face, self.behind].into_iter().flatten()
    }
}

/// Rest geometry in model space.
struct Geo {
    pelvis: V,
    /// Horizontal unit front of the character frame (w3k), +Z for a set piece.
    front: V,
    lo: V,
    hi: V,
}

impl Geo {
    fn of(m: &Model, spec: &J, path: &str) -> R<Geo> {
        let body = Body::resolve(m, &spec["rig_roles"], &format!("{path}rig_roles"))?;
        let rest = m.world(&m.rest);
        let pts: Vec<Vec<V>> = m.meshes.iter().map(|mesh| mesh.skin(&rest)).collect();
        // a model without geometry (an empty node) stages by its origin
        let (lo, hi) = crate::model::bounds(&pts).unwrap_or_default();
        Ok(Geo {
            pelvis: body.pelvis.map_or(lo.lerp(hi, 0.5), |p| rest[p].1),
            front: flat(body.frame.front).unit(),
            lo,
            hi,
        })
    }

    /// World pelvis and horizontal unit facing under `place`.
    fn placed(&self, place: M) -> (V, V) {
        (place.pt(self.pelvis), flat(place.dir(self.front)).unit())
    }
}

fn flat(v: V) -> V {
    V(v.0, 0., v.2)
}

/// Engine yaw (deg) of a horizontal direction: 0 = +Z, 90 = +X.
fn yaw_of(d: V) -> f64 {
    d.0.atan2(d.2).to_degrees()
}

fn heading(deg: f64) -> V {
    let (s, c) = deg.to_radians().sin_cos();
    V(s, 0., c)
}

fn wrap(deg: f64) -> f64 {
    (deg + 180.).rem_euclid(360.) - 180.
}

fn angle_deg(a: V, b: V) -> f64 {
    a.unit().dot(b.unit()).clamp(-1., 1.).acos().to_degrees()
}

/// Placement that puts the model-space `pelvis` (scaled by `scale`) on `target` in XZ with the model
/// `front` turned onto `face`, standing at offset y `floor_y`.
fn stand(target: V, face: V, front: V, pelvis: V, scale: V, floor_y: f64) -> (Tr, f64) {
    let yaw = wrap(yaw_of(face) - yaw_of(front));
    let q = Q::from_euler_zyx_deg(V(0., yaw, 0.));
    let r = q.rot(V(
        pelvis.0 * scale.0,
        pelvis.1 * scale.1,
        pelvis.2 * scale.2,
    ));
    let t = V(target.0 - r.0, floor_y, target.2 - r.2);
    (Tr { t, q, s: scale }, yaw)
}

/// Distance along the horizontal ray `o + s·u` at which it leaves the rest box of `g` (oriented by
/// `place`) through its X or Z faces.
fn exit(place: M, g: &Geo, o: V, u: V) -> f64 {
    let (ol, ul) = (place.inv_dir(o - place.1), place.inv_dir(u));
    let mut s = f64::INFINITY;
    for (o, u, lo, hi) in [(ol.0, ul.0, g.lo.0, g.hi.0), (ol.2, ul.2, g.lo.2, g.hi.2)] {
        if u.abs() > 1e-12 {
            s = s.min(((lo - o) / u).max((hi - o) / u));
        }
    }
    if s.is_finite() { s } else { 0. }
}

/// Places every actor that has `stage`, in reference order. Returns the patched spec of each staged
/// actor (`stage` removed, `offset` and `rot_deg` written; None = untouched) and the stage table
/// (J::Null when no actor has `stage`).
pub fn resolve(specs: &[&J], labels: &[String], models: &[Arc<Model>]) -> R<(Vec<Option<J>>, J)> {
    let n = specs.len();
    if specs.iter().all(|s| s["stage"] == J::Null) {
        return Ok((vec![None; n], J::Null));
    }
    // the shot root (`model` at job level) is first in `specs`; only the job carries `op` or `actors`
    let root = usize::from(specs[0]["op"] != J::Null || specs[0]["actors"] != J::Null);
    let prefix = |i: usize| {
        if i < root {
            String::new()
        } else {
            format!("actors[{}].", i - root)
        }
    };
    let mut stages = Vec::with_capacity(n);
    for (i, spec) in specs.iter().enumerate() {
        stages.push(if spec["stage"] == J::Null {
            None
        } else {
            if spec["offset"] != J::Null || spec["rot_deg"] != J::Null {
                return fail(&format!(
                    "{}stage: give the placement once: stage or offset/rot_deg",
                    prefix(i)
                ));
            }
            Some(Stage::parse(&spec["stage"], labels, i, &prefix(i))?)
        });
    }
    let mut need = vec![false; n];
    for (i, s) in stages.iter().enumerate() {
        if let Some(s) = s {
            need[i] = true;
            for k in s.refs() {
                need[k] = true;
            }
        }
    }
    let geo = (0..n)
        .map(|i| {
            need[i]
                .then(|| Geo::of(&models[i], specs[i], &prefix(i)))
                .transpose()
        })
        .collect::<R<Vec<_>>>()?;
    let g = |k: usize| {
        geo[k]
            .as_ref()
            .expect("geometry of every staged actor and reference")
    };
    let mut place = specs
        .iter()
        .zip(&stages)
        .map(|(spec, s)| match s {
            None => crate::assemble::transform(spec).map(|t| Some(t.mat())),
            Some(_) => Ok(None),
        })
        .collect::<R<Vec<Option<M>>>>()?;
    let mut patched = vec![None; n];
    let mut rows = Vec::new();
    let row = |who: usize,
               from: Option<usize>,
               partner: usize,
               (p, f): (V, V),
               yaw: f64,
               to: V,
               want: Option<V>| {
        let label = |k: usize| st(&labels[k]);
        arr([
            label(who),
            nums([round2(p.0), round2(p.2)]),
            J::Num(round1(yaw)),
            from.map_or(J::Null, label),
            label(partner),
            J::Num(round2(flat(to - p).len())),
            J::Num(round1(angle_deg(f, flat(to - p)))),
            want.map_or(J::Null, |h| J::Num(round1(angle_deg(f, h)))),
        ])
    };
    loop {
        let mut progress = false;
        for (i, s) in stages.iter().enumerate() {
            let Some(s) = s else { continue };
            if place[i].is_some() || s.refs().any(|k| place[k].is_none()) {
                continue;
            }
            let pf = place[s.from].expect("references placed");
            let path = prefix(i);
            let (p_from, f_from) = g(s.from).placed(pf);
            let psi_f = yaw_of(f_from);
            let (dir, dist) = match s.behind {
                None => (heading(psi_f + s.bearing_deg), s.dist),
                Some(w) => {
                    let pw = place[w].expect("references placed");
                    let ray = flat(pw.pt(g(w).lo.lerp(g(w).hi, 0.5)) - p_from);
                    let dir = if ray.len() > 1e-9 {
                        ray.unit()
                    } else {
                        heading(psi_f + s.bearing_deg)
                    };
                    let stage = &specs[i]["stage"];
                    // `adjusted` fields are dot paths with array indices as numbers (CONTRACT)
                    let path = path.replace('[', ".").replace(']', "");
                    if stage["bearing_deg"] != J::Null {
                        crate::system::adjusted(
                            &format!("{path}stage.bearing_deg"),
                            stage["bearing_deg"].clone(),
                            J::Num(round1(wrap(yaw_of(dir) - psi_f))),
                            "behind_sets_bearing",
                        );
                    }
                    let clear = exit(pw, g(w), p_from, dir) + s.gap_m;
                    if clear > s.dist {
                        if stage["dist"] != J::Null {
                            crate::system::adjusted(
                                &format!("{path}stage.dist"),
                                stage["dist"].clone(),
                                J::Num(round2(clear)),
                                "inside_set_piece",
                            );
                        }
                        (dir, clear)
                    } else {
                        (dir, s.dist)
                    }
                }
            };
            let target = p_from + dir * dist;
            let face = match s.face {
                Face::Actor(k) if k == s.from => -dir,
                Face::Actor(k) => {
                    let v = flat(g(k).placed(place[k].expect("references placed")).0 - target);
                    if v.len() > 1e-9 { v.unit() } else { -dir }
                }
                Face::Deg(d) => heading(psi_f + d),
            };
            let scale = crate::assemble::transform(specs[i])?.s;
            let gi = g(i);
            let (tr, yaw) = stand(target, face, gi.front, gi.pelvis, scale, pf.1.1);
            let (p_i, f_i) = gi.placed(tr.mat());
            let mut spec = specs[i].clone();
            if let J::Obj(o) = &mut spec {
                o.remove("stage");
            }
            spec["offset"] = nums(tr.t.a());
            spec["rot_deg"] = nums([0., yaw, 0.]);
            patched[i] = Some(spec);
            place[i] = Some(tr.mat());
            // the actor it was asked to face, else its `from`; measured both ways
            let partner = match s.face {
                Face::Actor(k) => k,
                Face::Deg(_) => s.from,
            };
            let p_partner = g(partner)
                .placed(place[partner].expect("references placed"))
                .0;
            let want = matches!(s.face, Face::Deg(_)).then_some(face);
            rows.push((
                i,
                row(i, Some(s.from), partner, (p_i, f_i), yaw, p_partner, want),
            ));
            if stages[s.from].is_none() {
                let (p, f) = g(s.from).placed(pf);
                let yaw_from = wrap(yaw_of(f) - yaw_of(g(s.from).front));
                rows.push((s.from, row(s.from, None, i, (p, f), yaw_from, p_i, None)));
            }
            progress = true;
        }
        if !progress {
            break;
        }
    }
    let left: Vec<usize> = (0..n)
        .filter(|&i| stages[i].is_some() && place[i].is_none())
        .collect();
    if let Some(&i) = left.first() {
        let names: Vec<&str> = left.iter().map(|&k| labels[k].as_str()).collect();
        return fail(&format!(
            "{}stage: reference cycle among {}",
            prefix(i),
            names.join(", ")
        ));
    }
    rows.sort_by_key(|r| r.0);
    // pos_xz_m = pelvis; rot_y_deg = the actor's rot_deg[1] (engine-chosen when staged); face_err_deg =
    // angle between its rest-pose body front under that placement and the direction to partner's
    // pelvis (0 = facing it, 180 = back to it); heading_err_deg = angle between that front and the
    // heading `stage.face` asked in degrees (null when it named an actor or the row is not staged);
    // staged_from null = placed by its own offset/rot_deg
    let table = obj([
        (
            "cols",
            arr([
                "who",
                "pos_xz_m",
                "rot_y_deg",
                "staged_from",
                "partner",
                "dist_m",
                "face_err_deg",
                "heading_err_deg",
            ]
            .map(st)),
        ),
        ("rows", arr(rows.into_iter().map(|r| r.1))),
    ]);
    Ok((patched, table))
}

/// The `locomotion` object for one actor's staged walks (PLAN I5): a `hold` pads the time from the
/// predicted end of the previous walk (path length / speed) to the next `t0`; `to` and `face` are in
/// the actor's model space (`place` inverted); `face` is the yaw of the body front, 0 = +Z.
pub fn walk_spec(walks: &[Walk], place: M, idle_clip: Option<&str>) -> J {
    let mut order: Vec<&Walk> = walks.iter().collect();
    order.sort_by(|a, b| a.t0.total_cmp(&b.t0));
    // shortcut: the first walk starts at the actor origin, not its pelvis; arrival estimates are off by
    // that offset / speed (well under a frame for rigs whose pelvis sits over the origin).
    let mut from = V(place.1.0, place.1.1, place.1.2);
    let mut free_at = 0.;
    let mut moves = Vec::with_capacity(order.len() * 2);
    for w in order {
        if w.t0 > free_at + 1e-6 {
            moves.push(obj([("do", st("hold")), ("s", J::Num(w.t0 - free_at))]));
            free_at = w.t0;
        }
        let goal = V(w.goal[0], place.1.1, w.goal[1]);
        let to = place.inv_dir(goal - place.1);
        moves.push(obj([
            ("do", st("walk")),
            ("to", nums([to.0, to.2])),
            (
                "face",
                J::Num(yaw_of(place.inv_dir(heading(w.end_yaw_deg)))),
            ),
            ("speed_mps", J::Num(w.speed_mps)),
        ]));
        free_at += flat(goal - from).len() / w.speed_mps;
        from = goal;
    }
    // A trailing walk continues through the clip boundary. An approach must land both feet.
    if !walks.is_empty() {
        moves.push(obj([("do", st("stop"))]));
    }
    let mut j = obj([("report", st("compact")), ("moves", arr(moves))]);
    if let Some(clip) = idle_clip {
        j["idle"] = st(clip);
    }
    j
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f64, b: f64, tol: f64) -> bool {
        (a - b).abs() <= tol
    }

    #[test]
    fn proxemic_names_and_metres() {
        assert_eq!(distance(&st("social"), "d").unwrap(), 2.4);
        assert_eq!(distance(&st("public"), "d").unwrap(), 5.6);
        assert_eq!(distance(&J::Num(3.2), "d").unwrap(), 3.2);
        let e = distance(&st("near"), "actors[1].stage.dist").unwrap_err();
        assert!(
            e.to_string()
                .starts_with("actors[1].stage.dist: expected intimate")
        );
        assert!(distance(&J::Num(-1.), "d").is_err());
    }

    #[test]
    fn root_actor_errors_have_no_prefix() {
        let spec = |key: &str| {
            obj([
                (key, st("x")),
                ("stage", obj([("from", st("b"))])),
                ("offset", nums([0., 0., 0.])),
            ])
        };
        let labels = ["0".to_string()];
        let (root, actor) = (spec("op"), spec("label"));
        let e = resolve(&[&root], &labels, &[]).unwrap_err().to_string();
        assert!(e.starts_with("stage: give the placement once"), "{e}");
        let e = resolve(&[&actor], &labels, &[]).unwrap_err().to_string();
        assert!(
            e.starts_with("actors[0].stage: give the placement once"),
            "{e}"
        );
    }

    #[test]
    fn stand_puts_pelvis_on_target_facing_the_direction() {
        // pelvis off the origin, model front -Z (a mirrored rig), scale 2
        let (pelvis, front, scale) = (V(0.1, 0.9, 0.05), V(0., 0., -1.), V(2., 2., 2.));
        let target = V(3., 0., -1.);
        let face = V(-1., 0., 0.);
        let (tr, yaw) = stand(target, face, front, pelvis, scale, 0.25);
        let m = tr.mat();
        let p = m.pt(pelvis);
        assert!(near(p.0, 3., 1e-12) && near(p.2, -1., 1e-12));
        assert!(near(tr.t.1, 0.25, 1e-12));
        let f = m.dir(front).unit();
        assert!(near(f.0, -1., 1e-12) && near(f.2, 0., 1e-12));
        // -Z turned to -X is +90 about +Y (+Z toward +X turns -Z toward -X)
        assert!(near(yaw, 90., 1e-9));
    }

    #[test]
    fn behind_box_far_face() {
        // 1 m box centred 3 m along +Z from the origin: the ray leaves it at 3.5 m
        let g = Geo {
            pelvis: V::default(),
            front: V(0., 0., 1.),
            lo: V(-0.5, 0., -0.5),
            hi: V(0.5, 1., 0.5),
        };
        let place = Tr {
            t: V(0., 0., 3.),
            ..Tr::default()
        }
        .mat();
        assert!(near(
            exit(place, &g, V::default(), V(0., 0., 1.)),
            3.5,
            1e-12
        ));
        // the same box turned 45 deg: the ray leaves through a corner at 3 + sqrt(0.5)
        let turned = Tr {
            t: V(0., 0., 3.),
            q: Q::from_euler_zyx_deg(V(0., 45., 0.)),
            ..Tr::default()
        }
        .mat();
        let s = exit(turned, &g, V::default(), V(0., 0., 1.));
        assert!(near(s, 3. + 0.5f64.sqrt(), 1e-9));
    }

    #[test]
    fn walk_spec_pads_with_hold_and_uses_actor_space() {
        // actor at (1,0,2) turned 90 deg: actor +Z is world +X
        let place = Tr {
            t: V(1., 0., 2.),
            q: Q::from_euler_zyx_deg(V(0., 90., 0.)),
            ..Tr::default()
        }
        .mat();
        let walks = [
            Walk {
                actor: 0,
                t0: 4.,
                goal: [1., 6.],
                end_yaw_deg: 0.,
                speed_mps: 2.,
            },
            Walk {
                actor: 0,
                t0: 1.,
                goal: [3., 2.],
                end_yaw_deg: 90.,
                speed_mps: 1.,
            },
        ];
        let j = walk_spec(&walks, place, Some("idle"));
        let moves = j["moves"].items().unwrap();
        assert_eq!(j["idle"], st("idle"));
        assert_eq!(j["report"], st("compact"));
        // hold 1 s, walk 2 m at 1 m/s (free at 3 s), hold 1 s to t0 4, walk
        assert_eq!(moves.len(), 5);
        assert_eq!(moves[4]["do"], st("stop"));
        assert_eq!(moves[0]["do"], st("hold"));
        assert!(near(moves[0]["s"].f().unwrap(), 1., 1e-12));
        let to = moves[1]["to"].numbers::<2>().unwrap();
        // world (3,2) is 2 m along world +X = actor +Z
        assert!(near(to[0], 0., 1e-9) && near(to[1], 2., 1e-9));
        // world yaw 90 (+X) is actor yaw 0
        assert!(near(moves[1]["face"].f().unwrap(), 0., 1e-9));
        assert!(near(moves[2]["s"].f().unwrap(), 1., 1e-9));
        // world yaw 0 (+Z) is actor -X: yaw -90
        assert!(near(moves[3]["face"].f().unwrap(), -90., 1e-9));
        assert!(walk_spec(&walks, place, None)["idle"] == J::Null);
    }
}
