use crate::{
    R, fail,
    json::*,
    math::*,
    model::{Model, side},
    tracks::Tracks,
};
use std::collections::{BTreeMap, BTreeSet};

pub fn idle(m: &Model) -> R<String> {
    let choices = m.doc["animations"].list()?;
    let id = choices
        .iter()
        .enumerate()
        .filter_map(|(i, c)| {
            let n = c["name"].s().ok()?.to_lowercase();
            (n.contains("idle") || n.contains("rest")).then_some((
                n != "idle",
                !n.contains("standing"),
                n.len(),
                i,
            ))
        })
        .min();
    Ok(id.map_or_else(|| "@rest".into(), |(_, _, _, i)| format!("#{i}")))
}
fn normal(s: &str) -> String {
    s.to_ascii_lowercase()
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect()
}
pub fn strip_rig_prefix(name: &str) -> &str {
    let s = name.rsplit([':', '|']).next().unwrap_or(name);
    let low = s.to_ascii_lowercase();
    for prefix in [
        "j_bip_c_",
        "j_bip_l_",
        "j_bip_r_",
        "j_bip_",
        "cc_base_",
        "valvebiped_",
        "character1_",
        "def-",
        "org-",
        "mch-",
        "bip001_",
        "bip01_",
        "bip001 ",
        "bip01 ",
    ] {
        if low.starts_with(prefix) {
            return &s[prefix.len()..];
        }
    }
    if let Some(rest) = low.strip_prefix("mixamorig") {
        let digits = rest.bytes().take_while(|b| b.is_ascii_digit()).count();
        if rest.as_bytes().get(digits) == Some(&b'_') {
            return &s["mixamorig".len() + digits + 1..];
        }
    }
    s
}
fn canonical_role_word(name: &str) -> String {
    let stripped = strip_rig_prefix(name);
    let mut out = String::new();
    for tok in stripped
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| !t.is_empty())
    {
        let low = tok.to_ascii_lowercase();
        if matches!(low.as_str(), "l" | "r" | "lf" | "rt" | "left" | "right") {
            continue;
        }
        let cleaned = low.replace("left", "").replace("right", "");
        out.push_str(&cleaned);
    }
    out
}
fn mapped_word(name: &str) -> String {
    canonical_role_word(name)
}
pub fn is_detached_or_control_bone(name: &str) -> bool {
    let stripped = strip_rig_prefix(name);
    let mut tokens = Vec::new();
    for part in stripped.split(|c: char| !c.is_ascii_alphanumeric()) {
        if part.is_empty() {
            continue;
        }
        let bytes = part.as_bytes();
        let mut start = 0;
        for i in 1..bytes.len() {
            let prev = bytes[i - 1];
            let cur = bytes[i];
            if (prev.is_ascii_lowercase() && cur.is_ascii_uppercase())
                || (prev.is_ascii_alphabetic() && cur.is_ascii_digit())
            {
                tokens.push(part[start..i].to_ascii_lowercase());
                start = i;
            }
        }
        tokens.push(part[start..].to_ascii_lowercase());
    }
    if tokens.iter().any(|t| {
        matches!(
            t.as_str(),
            "ik" | "pole"
                | "target"
                | "ctrl"
                | "control"
                | "prop"
                | "weapon"
                | "sword"
                | "gun"
                | "camera"
                | "cam"
                | "socket"
                | "attach"
                | "helper"
                | "locator"
                | "effector"
                | "iktarget"
                | "polevector"
                | "rootmotion"
                | "twist"
                | "rollbone"
        )
    }) {
        return true;
    }
    let norm = normal(stripped);
    norm.contains("rootmotion") || norm.contains("twist") || norm.contains("rollbone")
}

#[derive(Clone, Debug, Default)]
pub struct HumanoidRigMap {
    pub standard: &'static str,
    pub pelvis: Option<usize>,
    pub spine: Option<usize>,
    pub spine1: Option<usize>,
    pub spine2: Option<usize>,
    pub chest: Option<usize>,
    pub neck: Option<usize>,
    pub head: Option<usize>,
    pub eyes: Vec<usize>,
    pub left_shoulder: Option<usize>,
    pub left_upper_arm: Option<usize>,
    pub left_forearm: Option<usize>,
    pub left_hand: Option<usize>,
    pub right_shoulder: Option<usize>,
    pub right_upper_arm: Option<usize>,
    pub right_forearm: Option<usize>,
    pub right_hand: Option<usize>,
    pub left_thigh: Option<usize>,
    pub left_shin: Option<usize>,
    pub left_foot: Option<usize>,
    pub left_toe: Option<usize>,
    pub right_thigh: Option<usize>,
    pub right_shin: Option<usize>,
    pub right_foot: Option<usize>,
    pub right_toe: Option<usize>,
    pub fingers: BTreeMap<String, usize>,
}

impl HumanoidRigMap {
    pub fn resolve_humanoid(m: &Model) -> Self {
        let mut ids: BTreeSet<usize> = m
            .meshes
            .iter()
            .flat_map(|mesh| mesh.binds.iter().map(|p| p.0))
            .collect();
        if ids.is_empty()
            && let Ok(skins) = m.doc["skins"].list()
        {
            for s in skins {
                if let Ok(joints) = s["joints"].items() {
                    for j in joints {
                        if let Ok(idx) = j.u()
                            && idx < m.names.len()
                        {
                            ids.insert(idx);
                        }
                    }
                }
            }
        }
        if ids.is_empty() {
            ids = m.order.iter().copied().collect();
        }

        let is_descendant = |node: usize, ancestor: usize| -> bool {
            std::iter::successors(m.parent.get(node).copied().flatten(), |&p| {
                m.parent.get(p).copied().flatten()
            })
            .any(|p| p == ancestor)
        };

        let pick =
            |aliases: &[&str], want_side: Option<bool>, ancestor: Option<usize>| -> Option<usize> {
                let mut best: Option<(f64, usize)> = None;
                for &i in &ids {
                    let name = &m.names[i];
                    if is_detached_or_control_bone(name) {
                        continue;
                    }
                    if side(name) != want_side {
                        continue;
                    }
                    if let Some(anc) = ancestor
                        && !is_descendant(i, anc)
                    {
                        continue;
                    }
                    let word = canonical_role_word(name);
                    if word.is_empty() {
                        continue;
                    }
                    for (rank, &alias) in aliases.iter().enumerate() {
                        let score = if word == alias {
                            Some(rank as f64)
                        } else if alias.len() >= 4 && word.contains(alias) {
                            Some(10.0 + rank as f64 + (word.len() - alias.len()) as f64 * 0.05)
                        } else {
                            None
                        };
                        if let Some(sc) = score
                            && best.is_none_or(|(b_sc, b_i)| sc < b_sc || (sc == b_sc && i < b_i))
                        {
                            best = Some((sc, i));
                        }
                    }
                }
                best.map(|(_, i)| i)
            };
        let pick_fb =
            |aliases: &[&str], want_side: Option<bool>, ancestor: Option<usize>| -> Option<usize> {
                pick(aliases, want_side, ancestor).or_else(|| pick(aliases, want_side, None))
            };

        let pelvis = pick(&["hips", "pelvis", "pelv"], None, None);
        let spine = pick_fb(&["spine", "spine01", "lowerback"], None, pelvis);
        let spine1 = pick_fb(&["spine1", "spine02"], None, pelvis).filter(|&i| Some(i) != spine);
        let spine2 = pick_fb(&["spine2", "spine03", "spine04", "spine05"], None, pelvis)
            .filter(|&i| Some(i) != spine && Some(i) != spine1);
        let chest = pick_fb(
            &[
                "upperchest",
                "chest",
                "spine2",
                "spine03",
                "spine1",
                "spine02",
                "spine",
                "spine01",
            ],
            None,
            pelvis,
        );
        let neck = pick_fb(&["neck", "neck01"], None, chest.or(pelvis));
        let head = pick_fb(&["head", "skull"], None, neck.or(chest).or(pelvis));

        let mut eyes = Vec::new();
        for &i in &ids {
            let word = canonical_role_word(&m.names[i]);
            if (word == "eye" || word == "eyeball")
                && (head.is_none() || is_descendant(i, head.unwrap()))
            {
                eyes.push(i);
            }
        }

        let left_shoulder = pick_fb(&["shoulder", "clavicle"], Some(true), chest.or(pelvis));
        let left_upper_arm = pick_fb(
            &["arm", "upperarm", "upperarm01", "shoulder"],
            Some(true),
            left_shoulder.or(chest).or(pelvis),
        )
        .filter(|&i| {
            Some(i) != left_shoulder || !canonical_role_word(&m.names[i]).contains("clavicle")
        });
        let left_forearm = pick_fb(
            &["forearm", "lowerarm", "elbow"],
            Some(true),
            left_upper_arm.or(chest).or(pelvis),
        );
        let left_hand = pick_fb(
            &["hand", "wrist"],
            Some(true),
            left_forearm.or(left_upper_arm).or(chest),
        );

        let right_shoulder = pick_fb(&["shoulder", "clavicle"], Some(false), chest.or(pelvis));
        let right_upper_arm = pick_fb(
            &["arm", "upperarm", "upperarm01", "shoulder"],
            Some(false),
            right_shoulder.or(chest).or(pelvis),
        )
        .filter(|&i| {
            Some(i) != right_shoulder || !canonical_role_word(&m.names[i]).contains("clavicle")
        });
        let right_forearm = pick_fb(
            &["forearm", "lowerarm", "elbow"],
            Some(false),
            right_upper_arm.or(chest).or(pelvis),
        );
        let right_hand = pick_fb(
            &["hand", "wrist"],
            Some(false),
            right_forearm.or(right_upper_arm).or(chest),
        );

        let left_thigh = pick_fb(&["upleg", "thigh", "upperleg", "hip"], Some(true), pelvis);
        let left_shin = pick_fb(
            &["leg", "calf", "shin", "lowerleg", "knee"],
            Some(true),
            left_thigh.or(pelvis),
        )
        .filter(|&i| Some(i) != left_thigh);
        let left_foot = pick_fb(
            &["foot", "ankle"],
            Some(true),
            left_shin.or(left_thigh).or(pelvis),
        );
        let left_toe = pick_fb(
            &["toebase", "toes", "toe", "ball"],
            Some(true),
            left_foot.or(left_shin),
        );

        let right_thigh = pick_fb(&["upleg", "thigh", "upperleg", "hip"], Some(false), pelvis);
        let right_shin = pick_fb(
            &["leg", "calf", "shin", "lowerleg", "knee"],
            Some(false),
            right_thigh.or(pelvis),
        )
        .filter(|&i| Some(i) != right_thigh);
        let right_foot = pick_fb(
            &["foot", "ankle"],
            Some(false),
            right_shin.or(right_thigh).or(pelvis),
        );
        let right_toe = pick_fb(
            &["toebase", "toes", "toe", "ball"],
            Some(false),
            right_foot.or(right_shin),
        );

        let mut fingers = BTreeMap::new();
        for &i in &ids {
            let name = &m.names[i];
            let Some(is_left) = side(name) else {
                continue;
            };
            let word = canonical_role_word(name);
            if ["thumb", "index", "middle", "ring", "pinky", "little"]
                .iter()
                .any(|f| word.contains(f))
            {
                let prefix = if is_left { "left_" } else { "right_" };
                let clean = word.strip_prefix("hand").unwrap_or(&word);
                fingers.insert(format!("{prefix}{clean}"), i);
            }
        }

        let any_mixamo = ids.iter().any(|&i| {
            let low = m.names[i].to_ascii_lowercase();
            low.starts_with("mixamorig") || low.contains("upleg") || low.contains("toebase")
        });
        let any_unreal = ids.iter().any(|&i| {
            let low = m.names[i].to_ascii_lowercase();
            low.contains("thigh_l")
                || low.contains("calf_l")
                || low.contains("upperarm_l")
                || low.contains("spine_01")
                || low.contains("clavicle_l")
        });
        let any_unity = ids.iter().any(|&i| {
            let low = m.names[i].to_ascii_lowercase();
            low.contains("upperleg")
                || low.contains("lowerleg")
                || low.contains("upper_leg")
                || low.contains("j_bip_")
        });
        let standard = if any_mixamo {
            "mixamo"
        } else if any_unreal {
            "unreal"
        } else if any_unity {
            "unity_vrm"
        } else if pelvis.is_some() || chest.is_some() || head.is_some() {
            "generic"
        } else {
            "none"
        };

        Self {
            standard,
            pelvis,
            spine,
            spine1,
            spine2,
            chest,
            neck,
            head,
            eyes,
            left_shoulder,
            left_upper_arm,
            left_forearm,
            left_hand,
            right_shoulder,
            right_upper_arm,
            right_forearm,
            right_hand,
            left_thigh,
            left_shin,
            left_foot,
            left_toe,
            right_thigh,
            right_shin,
            right_foot,
            right_toe,
            fingers,
        }
    }

    /// Auto-resolve, then apply the `humanoid_rig` role map from the job (else its merged QA
    /// `cfg`): inline object or JSON file path, e.g. `{"pelvis":"Root_Hips","head":"Skull"}`.
    /// User roles always win.
    pub fn resolve_for_job(m: &Model, j: &crate::json::J, cfg: &crate::json::J) -> crate::R<Self> {
        use crate::json::J;
        let mut rig = Self::resolve_humanoid(m);
        let src = if j["humanoid_rig"] != J::Null {
            &j["humanoid_rig"]
        } else {
            &cfg["humanoid_rig"]
        };
        let map = match src {
            J::Null => return Ok(rig),
            J::Str(p) => crate::read_json(std::path::Path::new(p))?,
            v => v.clone(),
        };
        for (role, bone) in map.obj()? {
            let id = m.id(bone.s()?)?;
            let slot = match role.as_str() {
                "pelvis" | "hips" => &mut rig.pelvis,
                "spine" => &mut rig.spine,
                "spine1" => &mut rig.spine1,
                "spine2" => &mut rig.spine2,
                "chest" => &mut rig.chest,
                "neck" => &mut rig.neck,
                "head" => &mut rig.head,
                "left_shoulder" => &mut rig.left_shoulder,
                "left_upper_arm" => &mut rig.left_upper_arm,
                "left_forearm" => &mut rig.left_forearm,
                "left_hand" => &mut rig.left_hand,
                "right_shoulder" => &mut rig.right_shoulder,
                "right_upper_arm" => &mut rig.right_upper_arm,
                "right_forearm" => &mut rig.right_forearm,
                "right_hand" => &mut rig.right_hand,
                "left_thigh" => &mut rig.left_thigh,
                "left_shin" => &mut rig.left_shin,
                "left_foot" => &mut rig.left_foot,
                "left_toe" => &mut rig.left_toe,
                "right_thigh" => &mut rig.right_thigh,
                "right_shin" => &mut rig.right_shin,
                "right_foot" => &mut rig.right_foot,
                "right_toe" => &mut rig.right_toe,
                other => {
                    return crate::fail(&format!(
                        "humanoid_rig: unknown role '{other}' (use pelvis, spine, spine1, spine2, chest, neck, head, left_/right_ shoulder|upper_arm|forearm|hand|thigh|shin|foot|toe)"
                    ));
                }
            };
            *slot = Some(id);
        }
        rig.standard = "user";
        Ok(rig)
    }

    pub fn foot_nodes(&self) -> Vec<usize> {
        [self.left_foot, self.right_foot]
            .into_iter()
            .flatten()
            .collect()
    }

    pub fn contact_nodes(&self) -> Vec<usize> {
        [
            self.left_foot,
            self.right_foot,
            self.left_toe,
            self.right_toe,
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    pub fn detect_up_axis(m: &Model, rest: &crate::model::World, rig: &Self) -> V {
        let top = rig
            .head
            .or(rig.neck)
            .or(rig.chest)
            .or(rig.spine2)
            .or(rig.spine);
        let bot = rig.left_foot.or(rig.right_foot).or(rig.pelvis);
        if let (Some(t), Some(b)) = (top, bot)
            && t != b
            && t < rest.len()
            && b < rest.len()
        {
            let d = rest[t].1 - rest[b].1;
            if d.2.abs() > 1.5 * d.1.abs() && d.2.abs() > d.0.abs() && d.2.abs() > 1e-4 {
                return V(0., 0., d.2.signum());
            }
            if d.0.abs() > 1.5 * d.1.abs() && d.0.abs() > d.2.abs() && d.0.abs() > 1e-4 {
                return V(d.0.signum(), 0., 0.);
            }
        }
        let _ = m;
        V::Y
    }

    pub fn to_json(&self, m: &Model) -> J {
        let mut bones = obj([]);
        let mut put = |k: &str, v: Option<usize>| {
            if let Some(i) = v {
                bones[k] = obj([("id", st(&format!("#{i}"))), ("name", st(&m.names[i]))]);
            }
        };
        put("pelvis", self.pelvis);
        put("spine", self.spine);
        put("spine1", self.spine1);
        put("spine2", self.spine2);
        put("chest", self.chest);
        put("neck", self.neck);
        put("head", self.head);
        put("shoulder.L", self.left_shoulder);
        put("upper_arm.L", self.left_upper_arm);
        put("forearm.L", self.left_forearm);
        put("hand.L", self.left_hand);
        put("shoulder.R", self.right_shoulder);
        put("upper_arm.R", self.right_upper_arm);
        put("forearm.R", self.right_forearm);
        put("hand.R", self.right_hand);
        put("thigh.L", self.left_thigh);
        put("shin.L", self.left_shin);
        put("foot.L", self.left_foot);
        put("toe.L", self.left_toe);
        put("thigh.R", self.right_thigh);
        put("shin.R", self.right_shin);
        put("foot.R", self.right_foot);
        put("toe.R", self.right_toe);
        obj([
            ("standard", st(self.standard)),
            ("bones", bones),
            ("finger_count", num(self.fingers.len())),
        ])
    }
}
struct Solver<'a> {
    model: &'a Model,
    world: crate::model::World,
    ids: BTreeSet<usize>,
    center: V,
    height: f64,
    lateral: V,
    forward: V,
    mapped: BTreeMap<String, usize>,
    named: usize,
    geometric: usize,
}
impl Solver<'_> {
    fn node(
        &mut self,
        role: &str,
        aliases: &[&str],
        hand: Option<bool>,
        parent: Option<usize>,
        pos: V,
    ) -> R<usize> {
        let mut candidates = vec![];
        for &i in &self.ids {
            if self.mapped.values().any(|&v| v == i) {
                continue;
            }
            let name = &self.model.names[i];
            if hand.zip(side(name)).is_some_and(|(a, b)| a != b) {
                continue;
            }
            let ancestry = std::iter::successors(self.model.parent[i], |p| self.model.parent[*p]);
            let depth = if let Some(p) = parent {
                let Some(d) = ancestry.into_iter().position(|k| k == p) else {
                    continue;
                };
                d + 1
            } else {
                0
            };
            let norm = normal(name);
            if [
                "twist", "helper", "rollbone", "weapon", "cloth", "finger", "pinky", "thumb",
                "index", "dress", "skirt",
            ]
            .iter()
            .any(|s| norm.contains(s))
            {
                continue;
            }
            let d = (self.world[i].1 - self.center) * (1. / self.height);
            let xyz = V(d.dot(self.lateral), d.1, d.dot(self.forward));
            let dist = (xyz - pos).len();
            let clean = norm.replace("left", "").replace("right", "");
            let strength = aliases
                .iter()
                .enumerate()
                .filter_map(|(rank, a)| {
                    let word = mapped_word(name);
                    let exact = clean == *a
                        || word == *a
                        || clean == format!("{a}l")
                        || clean == format!("{a}r");
                    let related = a.len() >= 4 && clean.contains(a);
                    (exact || related).then_some((if exact { 0. } else { 1. }) + rank as f64 * 0.04)
                })
                .min_by(f64::total_cmp);
            if hand.is_none() && side(name).is_some() {
                continue;
            }
            if strength.is_none()
                && (dist > 0.48
                    || hand.is_some_and(|left| if left { xyz.0 < -0.02 } else { xyz.0 > 0.02 }))
            {
                continue;
            }
            let cost = if let Some(named) = strength {
                named + dist.min(1.) * 0.15 + depth.saturating_sub(1) as f64 * 0.014
            } else {
                2. + dist + depth.saturating_sub(1) as f64 * 0.035
            };
            candidates.push((cost, i, strength.is_some()))
        }
        candidates.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let Some(&(cost, i, named)) = candidates.first() else {
            return fail(&format!(
                "auto mapping cannot resolve {role} below {parent:?}; inspect the rig and supply mapping"
            ));
        };
        if !named
            && (cost > 2.49
                || candidates
                    .get(1)
                    .is_some_and(|c| (c.0 - cost).abs() < 0.00001))
        {
            return fail(&format!(
                "ambiguous geometry for {role}; specify the rig's mapping"
            ));
        }
        if named {
            self.named += 1
        } else {
            self.geometric += 1
        }
        self.mapped.insert(role.into(), i);
        Ok(i)
    }
}
fn id(i: usize) -> J {
    st(&format!("#{i}"))
}
fn link(a: usize, b: usize, p: &str, q: &str) -> J {
    obj([
        ("bone", id(a)),
        ("tip", id(b)),
        ("from", st(p)),
        ("to", st(q)),
    ])
}
fn pointset(t: &Tracks, p: &str) -> bool {
    p.split('+').all(|k| t.contains_key(k))
}
pub fn infer(m: &Model, t: &Tracks, space: &J) -> R<(J, J)> {
    let base = idle(m)?;
    let world = m.world(&m.clip(&base)?.pose(m, 0.));
    let ids: BTreeSet<_> = m
        .meshes
        .iter()
        .flat_map(|m| m.binds.iter().map(|p| p.0))
        .collect();
    if ids.is_empty() {
        return fail("auto mapping requires a deforming skeleton");
    }
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for &i in &ids {
        for (k, v) in world[i].1.a().into_iter().enumerate() {
            lo[k] = lo[k].min(v);
            hi[k] = hi[k].max(v)
        }
    }
    let height = hi[1] - lo[1];
    if height < 1e-8 {
        return fail("skeleton has no vertical extent; provide a mapping with its axes");
    }
    let mut center = V((hi[0] + lo[0]) / 2., lo[1], (hi[2] + lo[2]) / 2.);
    let mut lateral = V::default();
    for tag in ["thigh", "upleg", "upperarm", "shoulder", "foot", "hand"] {
        let mid = |left| {
            let ls: Vec<_> = ids
                .iter()
                .copied()
                .filter(|&i| side(&m.names[i]) == Some(left) && normal(&m.names[i]).contains(tag))
                .collect();
            (!ls.is_empty()).then(|| {
                ls.iter().fold(V::default(), |v, &i| v + world[i].1) * (1. / ls.len() as f64)
            })
        };
        if let (Some(l), Some(r)) = (mid(true), mid(false)) {
            let d = l - r;
            lateral = V(d.0, 0., d.2).unit();
            break;
        }
    }
    if lateral.len() < 0.9 {
        lateral = V(1., 0., 0.)
    }
    let forward = lateral.cross(V::Y).unit();
    let mut cfg = obj([("base_clip", st(&base))]);
    if space.s().ok() != Some("gltf_y_up") {
        cfg["axes"] = arr([nums([1., 0., 0.]), nums([0., 0., 1.]), nums([0., -1., 0.])])
    }
    let animal = t.contains_key("front_left_paw");
    let human = pointset(t, "hip.L+hip.R+shoulder.L+shoulder.R");
    let mut bones = vec![];
    let mut feet = vec![];
    let mut scales = None;
    let mut scale_pairs = vec![];
    if !animal && !human {
        let matches: BTreeMap<_, _> = t
            .keys()
            .filter_map(|k| {
                m.id(k)
                    .ok()
                    .filter(|id| ids.contains(id))
                    .map(|id| (id, k.as_str()))
            })
            .collect();
        for (&b, &q) in &matches {
            if let Some((a, p)) = std::iter::successors(m.parent[b], |i| m.parent[*i])
                .find_map(|a| matches.get(&a).map(|p| (a, *p)))
            {
                bones.push(link(a, b, p, q))
            }
        }
        if bones.is_empty() {
            return fail(
                "unrecognized track anatomy; provide named model joints or an explicit mapping",
            );
        }
        let count = bones.len();
        cfg["bones"] = arr(bones);
        return Ok((
            cfg,
            obj([("kind", st("matching_joint_names")), ("links", num(count))]),
        ));
    }
    if let Some(&i) = ids.iter().find(|&&i| {
        ["hips", "pelvis", "pelv"]
            .iter()
            .any(|n| normal(&m.names[i]).contains(n))
            && side(&m.names[i]).is_none()
    }) {
        center.0 = world[i].1.0;
        center.2 = world[i].1.2;
    }
    let mut s = Solver {
        model: m,
        world,
        ids,
        center,
        height,
        lateral,
        forward,
        mapped: BTreeMap::new(),
        named: 0,
        geometric: 0,
    };
    let branch = |tags: &[&str]| -> Option<usize> {
        let pair = [true, false].map(|left| {
            s.ids
                .iter()
                .copied()
                .filter(|&i| side(&m.names[i]) == Some(left))
                .filter_map(|i| {
                    let n = normal(&m.names[i]);
                    let rank = tags.iter().position(|tag| n.contains(tag))?;
                    Some((rank, n.len(), i))
                })
                .min()
                .map(|x| x.2)
        });
        let [Some(l), Some(r)] = pair else {
            return None;
        };
        let lineage: BTreeSet<_> = std::iter::successors(Some(l), |i| m.parent[*i]).collect();
        std::iter::successors(Some(r), |i| m.parent[*i])
            .find(|i| lineage.contains(i) && s.ids.contains(i))
    };
    let trunk = branch(&["thigh", "upleg", "upperleg"]);
    let shoulder_branch = branch(&["upperarm", "leftarm", "rightarm", "clavicle", "shoulder"]);
    let pelvis = if let Some(i) = trunk {
        s.mapped.insert("pelvis".into(), i);
        s.named += 1;
        i
    } else {
        s.node(
            "pelvis",
            &["hips", "pelvis", "pelv", "hip"],
            None,
            None,
            V(0., if animal { 0.65 } else { 0.53 }, 0.),
        )?
    };
    let root_point = if animal {
        "back_left_thai+back_right_thai"
    } else {
        "hip.L+hip.R"
    };
    let carrier = std::iter::successors(Some(pelvis), |&i| m.parent[i])
        .find(|i| !s.ids.contains(i))
        .unwrap_or_else(|| {
            std::iter::successors(Some(pelvis), |&i| m.parent[i])
                .last()
                .unwrap()
        });
    let mut root = obj([("bone", id(carrier)), ("joint", st(root_point))]);
    let chest = if let Some(i) = shoulder_branch.filter(|&i| i != pelvis) {
        s.mapped.insert("chest".into(), i);
        s.named += 1;
        i
    } else {
        s.node(
            "chest",
            &[
                "upperchest",
                "chest",
                "spine2",
                "spine03",
                "spine1",
                "spine02",
                "spine",
                "spine01",
            ],
            None,
            Some(pelvis),
            V(0., 0.75, if animal { 0.45 } else { 0. }),
        )?
    };
    if human {
        let mut b = link(pelvis, chest, root_point, "shoulder.L+shoulder.R");
        b["lateral"] = arr([st("hip.L"), st("hip.R")]);
        bones.push(b)
    } else if pointset(t, "back_end+neck_base") {
        let mid = std::iter::successors(m.parent[chest], |i| m.parent[*i])
            .take_while(|&i| i != pelvis)
            .find(|i| s.ids.contains(i) && t.contains_key("back_middle"));
        let lateral = if pointset(t, "back_left_thai+back_right_thai") {
            ["back_left_thai", "back_right_thai"]
        } else {
            ["front_left_thai", "front_right_thai"]
        };
        let mut spine = |a, b, from, to| {
            let mut l = link(a, b, from, to);
            if lateral.iter().all(|k| t.contains_key(*k)) {
                l["lateral"] = arr(lateral.map(st));
            }
            bones.push(l);
        };
        if let Some(i) = mid {
            s.mapped.insert("spine_mid".into(), i);
            spine(pelvis, i, "back_end", "back_middle");
            spine(i, chest, "back_middle", "neck_base");
        } else {
            spine(pelvis, chest, "back_end", "neck_base")
        }
    }
    let (from, to) = if animal {
        ("back_end", "neck_base")
    } else {
        (root_point, "shoulder.L+shoulder.R")
    };
    if pointset(t, from) && pointset(t, to) {
        scale_pairs.push(obj([
            ("bones", arr([id(pelvis), id(chest)])),
            ("joints", arr([st(from), st(to)])),
        ]));
    }
    let head = s.node(
        "head",
        &["head", "skull"],
        None,
        Some(chest),
        V(0., 0.95, if animal { 0.9 } else { 0. }),
    );
    if let Ok(head) = head {
        let (a, b) = if animal {
            ("neck_base", "nose")
        } else {
            ("shoulder.L+shoulder.R", "ear.L+ear.R")
        };
        if pointset(t, a) && pointset(t, b) {
            let mut l = link(chest, head, a, b);
            if animal {
                for pair in [["left_earbase", "right_earbase"], ["left_eye", "right_eye"]] {
                    if pair.iter().all(|k| t.contains_key(*k)) {
                        l["lateral"] = arr(pair.map(st));
                        break;
                    }
                }
            }
            bones.push(l)
        }
    }
    for left in [true, false] {
        let sign = if left { 1. } else { -1. };
        let suffix = if left { "L" } else { "R" };
        let word = if left { "left" } else { "right" };
        for arm in [false, true] {
            let aliases: [&[&str]; 3] = if arm {
                [
                    &[
                        "upperarm",
                        "arm",
                        "foreleg",
                        "frontupperleg",
                        "shoulder",
                        "clavicle",
                    ],
                    &["forearm", "lowerarm", "frontshin", "elbow"],
                    &["hand", "wrist", "frontpaw", "paw"],
                ]
            } else {
                [
                    &["thigh", "upleg", "upperleg", "hindupperleg"],
                    &["calf", "shin", "lowerleg", "leg", "knee"],
                    &["foot", "ankle", "hindpaw", "paw"],
                ]
            };
            let parts = if animal {
                let k = if arm { "front" } else { "back" };
                ["thai", "knee", "paw"].map(|part| format!("{k}_{word}_{part}"))
            } else {
                (if arm {
                    ["shoulder", "elbow", "wrist"]
                } else {
                    ["hip", "knee", "ankle"]
                })
                .map(|p| format!("{p}.{suffix}"))
            };
            if !parts.iter().all(|p| t.contains_key(p)) {
                continue;
            }
            let mut parent = if arm { chest } else { pelvis };
            let mut chain = [0; 3];
            let spots = if animal {
                [
                    V(0.16, 0.67, if arm { 0.48 } else { 0. }),
                    V(0.2, 0.31, if arm { 0.47 } else { -0.04 }),
                    V(0.18, 0.04, if arm { 0.5 } else { 0.03 }),
                ]
            } else if arm {
                [V(0.12, 0.78, 0.), V(0.27, 0.69, 0.), V(0.39, 0.62, 0.)]
            } else {
                [V(0.08, 0.52, 0.), V(0.09, 0.26, 0.), V(0.09, 0.04, 0.)]
            };
            for k in 0..3 {
                let p = spots[k];
                let idx = s.node(
                    &parts[k],
                    aliases[k],
                    Some(left),
                    Some(parent),
                    V(sign * p.0, p.1, p.2),
                )?;
                chain[k] = idx;
                parent = idx
            }
            for k in 0..2 {
                scale_pairs.push(obj([
                    ("bones", arr([id(chain[k]), id(chain[k + 1])])),
                    ("joints", arr([st(&parts[k]), st(&parts[k + 1])])),
                ]));
                bones.push(link(chain[k], chain[k + 1], &parts[k], &parts[k + 1]))
            }
            if animal || !arm {
                let [a, b, c] = chain;
                let d = (s.world[c].1 - s.world[a].1).unit();
                let v = s.world[b].1 - s.world[a].1;
                let bend = v - d * v.dot(d);
                feet.push(obj([
                    ("bones", arr(chain.map(id))),
                    ("joint", st(&parts[2])),
                    ("pole_space", st("local")),
                    ("contact", st(if animal { &parts[2] } else { suffix })),
                    (
                        "pole",
                        nums(
                            if bend.len() > 1e-6 {
                                bend.unit()
                            } else {
                                forward
                            }
                            .a(),
                        ),
                    ),
                ]));
                if scales.is_none() {
                    scales = Some((a, c, parts[0].clone(), parts[2].clone()))
                }
            }
        }
    }
    if let Some((a, b, p, q)) = scales {
        root["scale_bones"] = arr([id(a), id(b)]);
        root["scale_joints"] = arr([st(&p), st(&q)])
    }
    if scale_pairs.len() > 1 {
        root["scale_pairs"] = arr(scale_pairs)
    }
    if animal && pointset(t, "tail_base+tail_end") {
        let tail: BTreeSet<_> = s
            .ids
            .iter()
            .copied()
            .filter(|&i| normal(&m.names[i]).contains("tail"))
            .collect();
        let mut chain = vec![];
        for &i in &m.order {
            if tail.contains(&i) {
                chain.push(id(i));
                if let Some(a) = m.parent[i].filter(|a| tail.contains(a)) {
                    let mut l = link(a, i, "tail_base", "tail_end");
                    l["weight"] = J::Num(0.45);
                    bones.push(l)
                }
            }
        }
        if !chain.is_empty() {
            cfg["chains"] = arr([obj([("bones", arr(chain)), ("strength", J::Num(0.18))])])
        }
    }
    cfg["root"] = root;
    cfg["bones"] = arr(bones);
    cfg["feet"] = arr(feet);
    let report = obj([
        ("kind", st(if animal { "quadruped" } else { "humanoid" })),
        ("mapping", cfg.clone()),
        ("named_roles", num(s.named)),
        ("geometry_roles", num(s.geometric)),
        (
            "nodes",
            J::Obj(s.mapped.into_iter().map(|(k, i)| (k, id(i))).collect()),
        ),
        ("base_clip", st(&base)),
    ]);
    Ok((cfg, report))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn side_and_named_role() {
        assert_eq!(side("hand.L"), Some(true));
        assert_eq!(side("RT-ankle"), Some(false));
        assert_eq!(side("pelvis"), None);
        let m = Model {
            deps: vec![],
            doc: J::Null,
            bin: vec![],
            names: ["RightHand", "LeftHandTwist", "LeftHand"]
                .map(String::from)
                .to_vec(),
            parent: vec![None; 3],
            order: vec![0, 1, 2],
            rest: vec![Tr::default(); 3],
            meshes: vec![],
        };
        let mut solver = Solver {
            model: &m,
            world: m.world(&m.rest),
            ids: (0..3).collect(),
            center: V::default(),
            height: 1.,
            lateral: V(1., 0., 0.),
            forward: V(0., 0., 1.),
            mapped: BTreeMap::new(),
            named: 0,
            geometric: 0,
        };
        assert_eq!(
            solver
                .node("wrist.L", &["hand"], Some(true), None, V::default())
                .unwrap(),
            2
        );
    }

    #[test]
    fn auto_rig_resolves_mixamo_unreal_and_unity_humanoids() {
        let mixamo_names = [
            "Armature",
            "mixamorig:Hips",
            "mixamorig1:Spine",
            "mixamorig:Spine2",
            "mixamorig:Head",
            "mixamorig:LeftUpLeg",
            "mixamorig:LeftLeg",
            "mixamorig:LeftFoot",
            "mixamorig:RightUpLeg",
            "mixamorig:RightLeg",
            "mixamorig:RightFoot",
            "mixamorig:LeftShoulder",
            "mixamorig:LeftArm",
            "mixamorig:LeftForeArm",
            "mixamorig:LeftHand",
            "mixamorig:RightArm",
            "mixamorig:RightForeArm",
            "mixamorig:RightHand",
            "IK_Foot_L",
            "Prop_Sword",
        ];
        let mixamo_parent = [
            None,
            Some(0),
            Some(1),
            Some(2),
            Some(3),
            Some(1),
            Some(5),
            Some(6),
            Some(1),
            Some(8),
            Some(9),
            Some(3),
            Some(11),
            Some(12),
            Some(13),
            Some(3),
            Some(15),
            Some(16),
            Some(0),
            Some(0),
        ];
        let m_mix = Model {
            deps: vec![],
            doc: J::Null,
            bin: vec![],
            names: mixamo_names.map(String::from).to_vec(),
            parent: mixamo_parent.to_vec(),
            order: (0..mixamo_names.len()).collect(),
            rest: vec![Tr::default(); mixamo_names.len()],
            meshes: vec![],
        };
        let rig_mix = HumanoidRigMap::resolve_humanoid(&m_mix);
        assert_eq!(rig_mix.standard, "mixamo");
        assert_eq!(rig_mix.pelvis, Some(1));
        assert_eq!(rig_mix.chest, Some(3));
        assert_eq!(rig_mix.head, Some(4));
        assert_eq!(rig_mix.left_thigh, Some(5));
        assert_eq!(rig_mix.left_shin, Some(6));
        assert_eq!(rig_mix.left_foot, Some(7));
        assert_eq!(rig_mix.right_foot, Some(10));
        assert_eq!(rig_mix.left_hand, Some(14));
        assert_eq!(rig_mix.right_hand, Some(17));
        assert!(is_detached_or_control_bone("IK_Foot_L"));
        assert!(is_detached_or_control_bone("Prop_Sword"));
        assert!(!is_detached_or_control_bone("mixamorig:LeftFoot"));

        let ue_names = [
            "root",
            "pelvis",
            "spine_01",
            "spine_03",
            "neck_01",
            "head",
            "thigh_l",
            "calf_l",
            "foot_l",
            "thigh_r",
            "calf_r",
            "foot_r",
            "upperarm_l",
            "lowerarm_l",
            "hand_l",
            "upperarm_r",
            "lowerarm_r",
            "hand_r",
        ];
        let ue_parent = [
            None,
            Some(0),
            Some(1),
            Some(2),
            Some(3),
            Some(4),
            Some(1),
            Some(6),
            Some(7),
            Some(1),
            Some(9),
            Some(10),
            Some(3),
            Some(12),
            Some(13),
            Some(3),
            Some(15),
            Some(16),
        ];
        let m_ue = Model {
            deps: vec![],
            doc: J::Null,
            bin: vec![],
            names: ue_names.map(String::from).to_vec(),
            parent: ue_parent.to_vec(),
            order: (0..ue_names.len()).collect(),
            rest: vec![Tr::default(); ue_names.len()],
            meshes: vec![],
        };
        let rig_ue = HumanoidRigMap::resolve_humanoid(&m_ue);
        assert!(rig_ue.standard.starts_with("unreal"));
        assert_eq!(rig_ue.pelvis, Some(1));
        assert_eq!(rig_ue.head, Some(5));
        assert_eq!(rig_ue.left_thigh, Some(6));
        assert_eq!(rig_ue.left_shin, Some(7));
        assert_eq!(rig_ue.left_foot, Some(8));
        assert_eq!(rig_ue.right_hand, Some(17));

        let unity_names = [
            "Hips",
            "Spine",
            "Chest",
            "Head",
            "LeftUpperLeg",
            "LeftLowerLeg",
            "LeftFoot",
            "RightUpperLeg",
            "RightLowerLeg",
            "RightFoot",
            "LeftUpperArm",
            "LeftLowerArm",
            "LeftHand",
        ];
        let unity_parent = [
            None,
            Some(0),
            Some(1),
            Some(2),
            Some(0),
            Some(4),
            Some(5),
            Some(0),
            Some(7),
            Some(8),
            Some(2),
            Some(10),
            Some(11),
        ];
        let m_uni = Model {
            deps: vec![],
            doc: J::Null,
            bin: vec![],
            names: unity_names.map(String::from).to_vec(),
            parent: unity_parent.to_vec(),
            order: (0..unity_names.len()).collect(),
            rest: vec![Tr::default(); unity_names.len()],
            meshes: vec![],
        };
        let rig_uni = HumanoidRigMap::resolve_humanoid(&m_uni);
        assert_eq!(rig_uni.pelvis, Some(0));
        assert_eq!(rig_uni.chest, Some(2));
        assert_eq!(rig_uni.head, Some(3));
        assert_eq!(rig_uni.left_foot, Some(6));
        assert_eq!(rig_uni.left_hand, Some(12));
    }
}
