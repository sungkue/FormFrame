use super::parts::Anatomy;
use crate::{R, fail, json::*, math::*, model::*};
use std::collections::BTreeSet;

pub fn feet(
    m: &Model,
    poses: &mut [Vec<Tr>],
    anatomy: &Anatomy,
    fps: f64,
    height: f64,
    floor: f64,
    qa: &J,
) -> R<usize> {
    let rest = m.world(&m.rest);
    let rest_floor = crate::motion::lowest(m, &rest);
    let mut locks = vec![Vec::new(); poses.len()];
    let explicit = qa["feet"]
        .list()?
        .iter()
        .filter(|f| f["contacts"].items().is_ok_and(|v| !v.is_empty()))
        .map(|f| m.id(f["bone"].s()?))
        .collect::<R<BTreeSet<_>>>()?;
    for &c in &m.order {
        if explicit.contains(&c) {
            continue;
        }
        let name = m.names[c].to_lowercase();
        if !(6..12).contains(&anatomy.bones[c])
            || !["foot", "paw", "ankle"].iter().any(|w| name.contains(w))
        {
            continue;
        }
        let Some(b) = m.parent[c] else { continue };
        let Some(a) = m.parent[b] else { continue };
        if anatomy.bones[a] != anatomy.bones[c] {
            continue;
        }
        let points: Vec<_> = poses.iter().map(|p| m.world(p)[c].1).collect();
        let sole = floor + (rest[c].1.1 - rest_floor).max(0.);
        let slow = |a: V, b: V| (a.0 - b.0).hypot(a.2 - b.2) * fps <= 0.45 * height;
        let grounded = |i: usize| {
            points[i].1 <= sole + 0.04 * height && (i == 0 || slow(points[i - 1], points[i]))
        };
        let mut i = 0;
        while i < points.len() {
            if !grounded(i) {
                i += 1;
                continue;
            }
            let start = i;
            i += 1;
            while i < points.len() && grounded(i) {
                i += 1
            }
            if i - start < 2 {
                continue;
            }
            let coord = |axis: usize| {
                let mut v: Vec<_> = points[start..i].iter().map(|v| v.a()[axis]).collect();
                v.sort_unstable_by(f64::total_cmp);
                (v[v.len() / 2] + v[(v.len() - 1) / 2]) * 0.5
            };
            let anchor = V(coord(0), coord(1).max(sole), coord(2));
            for f in start..i {
                let edge = (f == start && start > 0) || (f + 1 == i && i < points.len());
                locks[f].push((
                    [a, b, c],
                    if edge {
                        points[f].lerp(anchor, 0.5)
                    } else {
                        anchor
                    },
                ));
            }
        }
    }
    let mut count = 0;
    for (pose, goals) in poses.iter_mut().zip(locks) {
        if goals.is_empty() {
            continue;
        }
        let lift = (floor - crate::motion::lowest(m, &m.world(pose))).max(0.);
        for &i in &m.order {
            if m.parent[i].is_none() {
                pose[i].t.1 += lift
            }
        }
        for (chain, goal) in goals {
            crate::kinematics::ik(m, pose, chain, goal, V(0., 0., 1.), false);
            count += 1
        }
    }
    Ok(count)
}

pub(super) struct Limit {
    pub bone: usize,
    lo: f64,
    hi: f64,
    hinge: Option<V>,
}
impl Limit {
    pub fn apply(&self, m: &Model, pose: &mut [Tr]) {
        let i = self.bone;
        if let Some(axis) = self.hinge {
            let delta = m.rest[i].q.inv() * pose[i].q;
            let delta = if delta.1 < 0. {
                Q(-delta.0, -delta.1)
            } else {
                delta
            };
            let bend = (2. * delta.0.dot(axis).atan2(delta.1))
                .to_degrees()
                .clamp(self.lo, self.hi);
            pose[i].q = (m.rest[i].q * crate::kinematics::axis(axis, bend)).unit()
        } else {
            crate::constraints::limit(m, pose, i, self.lo, self.hi)
        }
    }
}
/// Default `auto_limit_table`. A fitted bone (not the root) takes the first rule that names it in
/// `bones`, has one of its `keywords` inside its lower-case name, or lists its anatomy part in
/// `parts`; it is held to min_deg..max_deg (default min 0), about one bend axis when `hinge`.
const AUTO_LIMIT_TABLE: &str = r#"[
{"keywords":["elbow","forearm","knee","calf","shin","lowerarm","lowerleg"],"max_deg":145,"hinge":true},
{"keywords":["wrist","ankle","foot","paw","hand"],"max_deg":70},
{"keywords":["shoulder"],"parts":["arm_left","arm_right","leg_left","leg_right","front_left","front_right","back_left","back_right"],"max_deg":155},
{"parts":["lower_torso","upper_torso","head"],"max_deg":75}
]"#;

struct AutoRule {
    lo: f64,
    hi: f64,
    hinge: bool,
    keywords: Vec<String>,
    bones: BTreeSet<usize>,
    parts: Vec<u8>,
}

fn degrees(what: &str, l: &J) -> R<(f64, f64)> {
    let (lo, hi) = (l["min_deg"].opt_f(0.)?, l["max_deg"].f()?);
    if !(0. <= lo && lo <= hi && hi <= 180.) {
        return fail(&format!(
            "{what}: min_deg {lo}, max_deg {hi}: expected 0 <= min_deg <= max_deg <= 180"
        ));
    }
    Ok((lo, hi))
}

/// The joint limits a fit holds and, for the result, which bones got which limit from which source:
/// `config.limits`, else the source clip's qa `limits`, else (auto_limits) `auto_limit_table` or its
/// default.
#[allow(clippy::too_many_arguments)]
pub(super) fn limits(
    m: &Model,
    j: &J,
    cfg: &J,
    c: &Clip,
    chosen: &BTreeSet<usize>,
    anatomy: &Anatomy,
    root: usize,
    rest: &World,
    direct: bool,
) -> R<(Vec<Limit>, J)> {
    let mut limits = Vec::new();
    // (rule index, min, max, hinge, bones) per rule that limited a bone
    let mut groups: Vec<(usize, f64, f64, bool, Vec<J>)> = Vec::new();
    let (rules, mut source) = if cfg["limits"] != J::Null {
        (&cfg["limits"], "config.limits")
    } else {
        (&c.qa["limits"], "source_clip_qa")
    };
    for (k, l) in rules.list()?.iter().enumerate() {
        let (lo, hi) = degrees(&format!("{source}[{k}]"), l)?;
        let bone = m.id(l["bone"].s()?)?;
        limits.push(Limit {
            bone,
            lo,
            hi,
            hinge: None,
        });
        groups.push((k, lo, hi, false, vec![st(&m.names[bone])]));
    }
    let table_given = j["auto_limit_table"] != J::Null;
    let auto =
        j["auto_limits"] == J::Bool(true) || j["auto_limits"] == J::Null && (direct || table_given);
    if rules == &J::Null && !auto {
        source = "none";
    }
    if rules == &J::Null && auto {
        let default_table;
        let table = if table_given {
            source = "auto_limit_table";
            &j["auto_limit_table"]
        } else {
            source = "auto_default";
            default_table = parse(AUTO_LIMIT_TABLE.as_bytes())?;
            &default_table
        };
        let mut table_rules = vec![];
        for (k, r) in table.items()?.iter().enumerate() {
            let (lo, hi) = degrees(&format!("auto_limit_table[{k}]"), r)?;
            let mut rule = AutoRule {
                lo,
                hi,
                hinge: r["hinge"] == J::Bool(true),
                keywords: vec![],
                bones: BTreeSet::new(),
                parts: vec![],
            };
            for w in r["keywords"].list()? {
                rule.keywords.push(w.s()?.to_ascii_lowercase());
            }
            for b in r["bones"].list()? {
                rule.bones.insert(m.id(b.s()?)?);
            }
            for p in r["parts"].list()? {
                let p = p.s()?;
                let id = super::parts::NAMES
                    .iter()
                    .position(|n| !n.is_empty() && *n == p)
                    .ok_or_else(|| {
                        format!(
                            "auto_limit_table[{k}].parts: '{p}' is not a part; accepted: {}",
                            super::parts::NAMES[1..].join(", ")
                        )
                    })?;
                rule.parts.push(id as u8);
            }
            table_rules.push(rule);
        }
        for &i in chosen {
            if i == root {
                continue;
            }
            let name = m.names[i].to_ascii_lowercase();
            let Some((k, rule)) = table_rules.iter().enumerate().find(|(_, r)| {
                r.bones.contains(&i)
                    || r.keywords.iter().any(|w| name.contains(w.as_str()))
                    || r.parts.contains(&anatomy.bones[i])
            }) else {
                continue;
            };
            let (lo, hi) = (rule.lo, rule.hi);
            match groups.iter_mut().find(|g| g.0 == k) {
                Some(g) => g.4.push(st(&m.names[i])),
                None => groups.push((k, lo, hi, rule.hinge, vec![st(&m.names[i])])),
            }
            let hinge = if rule.hinge {
                m.parent[i]
                    .zip(m.order.iter().copied().find(|&k| m.parent[k] == Some(i)))
                    .and_then(|(a, c)| {
                        let upper = (rest[i].1 - rest[a].1).unit();
                        let lower = (rest[c].1 - rest[i].1).unit();
                        let mut axis = upper.cross(lower);
                        // On a straight bind chain the bend plane is ambiguous. Use the bilateral
                        // stance for knees and the torso forward direction for elbows.
                        if axis.len() < 0.05 {
                            let lateral = rest[a].1 - rest[root].1;
                            let outward = V(lateral.0, 0., lateral.2).unit();
                            let forward = if side(&name) == Some(false) {
                                -outward
                            } else {
                                outward
                            }
                            .cross(V::Y);
                            axis = lower.cross(if anatomy.bones[i] < 6 {
                                forward
                            } else {
                                -forward
                            });
                        }
                        (axis.len() > 1e-6).then(|| rest[i].inv_dir(axis).unit())
                    })
            } else {
                None
            };
            limits.push(Limit {
                bone: i,
                lo,
                hi,
                hinge,
            });
        }
    }
    if table_given && source != "auto_limit_table" {
        crate::system::adjusted(
            "auto_limit_table",
            st("given"),
            st(source),
            "limits_from_other_source",
        );
    }
    let mut report = obj([("source", st(source))]);
    if !groups.is_empty() {
        report["by_rule"] = arr(groups.into_iter().map(|(k, lo, hi, hinge, bones)| {
            let mut g = obj([
                ("rule", num(k)),
                ("max_deg", J::Num(hi)),
                ("bones", arr(bones)),
            ]);
            if lo != 0. {
                g["min_deg"] = J::Num(lo);
            }
            if hinge {
                g["hinge"] = J::Bool(true);
            }
            g
        }));
    }
    Ok((limits, report))
}
