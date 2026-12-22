//! One body resolver for every op: body plan, roles, limb chains, mirror pairs, helpers and the
//! character frame of a rig. `rig_roles` overrides apply first; names, then the hierarchy, then
//! geometry fill the rest. Arrays indexed by side hold the rig's `.L` at 0 and `.R` at 1.
use crate::{
    R, fail,
    json::*,
    kinematics::axis,
    math::*,
    model::{Model, World, side},
    rig::{is_detached_or_control_bone, strip_rig_prefix},
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Plan {
    Biped,
    Quadruped,
    #[default]
    Other,
}
impl Plan {
    pub fn as_str(self) -> &'static str {
        match self {
            Plan::Biped => "biped",
            Plan::Quadruped => "quadruped",
            Plan::Other => "other",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Src {
    Override,
    Names,
    Hierarchy,
    Geometry,
    Default,
}
impl Src {
    pub fn as_str(self) -> &'static str {
        match self {
            Src::Override => "override",
            Src::Names => "names",
            Src::Hierarchy => "hierarchy",
            Src::Geometry => "geometry",
            Src::Default => "default",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Limb {
    pub girdle: Option<usize>,
    pub upper: Option<usize>,
    pub lower: Option<usize>,
    pub end: usize,
    pub toe: Option<usize>,
    pub src: Src,
}
impl Limb {
    pub fn chain(&self) -> Option<[usize; 3]> {
        Some([self.upper?, self.lower?, self.end])
    }
    fn get(&self, p: Part) -> Option<usize> {
        match p {
            Part::Girdle => self.girdle,
            Part::Upper => self.upper,
            Part::Lower => self.lower,
            Part::End => Some(self.end),
            Part::Toe => self.toe,
        }
    }
    fn set(&mut self, p: Part, i: usize) {
        match p {
            Part::Girdle => self.girdle = Some(i),
            Part::Upper => self.upper = Some(i),
            Part::Lower => self.lower = Some(i),
            Part::End => self.end = i,
            Part::Toe => self.toe = Some(i),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Vote {
    pub kind: &'static str,
    pub dir: V,
    pub w: f64,
}

#[derive(Clone, Debug)]
pub struct Frame {
    pub up: V,
    pub front: V,
    pub right: V,
    pub src: Src,
    pub conf: f64,
    pub mirrored: bool,
    pub label_left: Option<V>,
    pub votes: Vec<Vote>,
}
impl Default for Frame {
    fn default() -> Self {
        Frame {
            up: V::Y,
            front: V(0., 0., 1.),
            right: V(-1., 0., 0.),
            src: Src::Default,
            conf: 0.,
            mirrored: false,
            label_left: None,
            votes: vec![],
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Body {
    pub plan: Plan,
    pub naming: &'static str,
    pub root: Option<usize>,
    pub pelvis: Option<usize>,
    pub spine: Vec<usize>,
    pub chest: Option<usize>,
    pub neck: Vec<usize>,
    pub head: Option<usize>,
    pub jaw: Option<usize>,
    pub eyes: [Option<usize>; 2],
    pub tail: Vec<usize>,
    pub arms: [Option<Limb>; 2],
    pub legs: [Option<Limb>; 2],
    pub fingers: BTreeMap<String, usize>,
    pub pairs: Vec<(usize, usize)>,
    pub helpers: BTreeSet<usize>,
    pub src: BTreeMap<&'static str, Src>,
    pub frame: Frame,
}

const PELVIS: &[&str] = &["pelvis", "hips", "hip", "pelv"];
const SPINE: &[&str] = &["spine", "waist", "abdomen", "lowerback"];
const CHEST: &[&str] = &["chest", "upperchest", "thorax", "ribcage"];
const NECK: &[&str] = &["neck"];
const HEAD: &[&str] = &["head", "skull"];
const JAW: &[&str] = &["jaw", "mouth", "chin"];
const EYE: &[&str] = &["eye", "eyeball"];
const TAIL: &[&str] = &["tail"];
const GIRDLE: &[&str] = &["clavicle", "collar", "shoulder"];
const UPPER: &[&str] = &[
    "upperarm",
    "arm",
    "upper",
    "frontupper",
    "upperleg",
    "thigh",
    "upleg",
    "hindupper",
];
const LOWER: &[&str] = &[
    "forearm", "lowerarm", "elbow", "fore", "shin", "calf", "lowerleg", "knee",
];
const HAND: &[&str] = &["hand", "wrist"];
const FOOT: &[&str] = &["foot", "ankle", "hoof"];
const PAW: &[&str] = &["paw"];
const TOE: &[&str] = &["toe", "toes", "toebase", "ball"];
const WORDS: [&[&str]; 15] = [
    PELVIS, SPINE, CHEST, NECK, HEAD, JAW, EYE, TAIL, GIRDLE, UPPER, LOWER, HAND, FOOT, PAW, TOE,
];
const SIDE_TOKENS: [&str; 6] = ["l", "r", "lf", "rt", "left", "right"];
const SIDE: [&str; 2] = ["L", "R"];
const CENTRAL: [&str; 7] = ["root", "pelvis", "chest", "head", "jaw", "eye.L", "eye.R"];
/// Chain keys by [arm, leg] and side.
const LIMB_KEYS: [[&str; 2]; 2] = [["arm.L", "arm.R"], ["leg.L", "leg.R"]];
const GROUND_BAND: f64 = 0.25;
const FLIP_CONF: f64 = 0.5;
/// A vote counts only when its horizontal length exceeds this fraction of the body height.
const VOTE_MIN: f64 = 0.02;
/// Vertices sampled per mesh for the feet_mesh vote and the body height.
const MESH_SAMPLES: usize = 4096;

#[derive(Clone, Copy, PartialEq)]
enum Part {
    Girdle,
    Upper,
    Lower,
    End,
    Toe,
}
const PARTS: [Part; 5] = [Part::Girdle, Part::Upper, Part::Lower, Part::End, Part::Toe];

/// The role key of a limb part; legs have no girdle key and arms no toe key.
fn part_key(arm: bool, p: Part, s: usize) -> Option<&'static str> {
    let keys = match (arm, p) {
        (true, Part::Girdle) => ["shoulder.L", "shoulder.R"],
        (true, Part::Upper) => ["upper_arm.L", "upper_arm.R"],
        (true, Part::Lower) => ["forearm.L", "forearm.R"],
        (true, Part::End) => ["hand.L", "hand.R"],
        (false, Part::Upper) => ["thigh.L", "thigh.R"],
        (false, Part::Lower) => ["shin.L", "shin.R"],
        (false, Part::End) => ["foot.L", "foot.R"],
        (false, Part::Toe) => ["toe.L", "toe.R"],
        _ => return None,
    };
    Some(keys[s])
}
fn part_of(key: &str) -> Option<(bool, Part, usize)> {
    [true, false]
        .into_iter()
        .flat_map(|a| {
            PARTS
                .into_iter()
                .flat_map(move |p| (0..2).map(move |s| (a, p, s)))
        })
        .find(|&(a, p, s)| part_key(a, p, s) == Some(key))
}
fn role_key(key: &str) -> Option<&'static str> {
    let (a, p, s) = match CENTRAL.iter().find(|k| **k == key) {
        Some(k) => return Some(k),
        None => part_of(key)?,
    };
    part_key(a, p, s)
}
/// `rig_roles` chain key -> stored key (`front_leg.X` -> `arm.X`, `hind_leg.X` -> `leg.X`).
fn chain_key(key: &str) -> Option<&'static str> {
    Some(match key {
        "neck" => "neck",
        "spine" => "spine",
        "tail" => "tail",
        "arm.L" | "front_leg.L" => "arm.L",
        "arm.R" | "front_leg.R" => "arm.R",
        "leg.L" | "hind_leg.L" => "leg.L",
        "leg.R" | "hind_leg.R" => "leg.R",
        _ => return None,
    })
}
/// How a stored chain key reads on this plan (a quadruped's arms are its front legs).
fn shown(plan: Plan, key: &'static str) -> &'static str {
    match (plan, key) {
        (Plan::Quadruped, "arm.L") => "front_leg.L",
        (Plan::Quadruped, "arm.R") => "front_leg.R",
        (Plan::Quadruped, "leg.L") => "hind_leg.L",
        (Plan::Quadruped, "leg.R") => "hind_leg.R",
        _ => key,
    }
}

fn flat(v: V) -> V {
    V(v.0, 0., v.2)
}
fn mean(pts: &[V]) -> Option<V> {
    (!pts.is_empty())
        .then(|| pts.iter().fold(V::default(), |a, &p| a + p) * (1. / pts.len() as f64))
}
/// Yaw about +Y in degrees, 0 = +Z, + toward +X, in [0, 360).
fn yaw_deg(v: V) -> f64 {
    v.0.atan2(v.2).to_degrees().rem_euclid(360.)
}

/// Name tokens: `strip_rig_prefix`, then splits on non-alphanumerics, lower-to-upper camelCase
/// and letter-to-digit boundaries; lowercase.
pub fn name_tokens(name: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    for part in strip_rig_prefix(name).split(|c: char| !c.is_ascii_alphanumeric()) {
        if part.is_empty() {
            continue;
        }
        let bytes = part.as_bytes();
        let mut start = 0;
        for i in 1..bytes.len() {
            let (prev, cur) = (bytes[i - 1], bytes[i]);
            if (prev.is_ascii_lowercase() && cur.is_ascii_uppercase())
                || (prev.is_ascii_alphabetic() && cur.is_ascii_digit())
            {
                tokens.push(part[start..i].to_ascii_lowercase());
                start = i;
            }
        }
        tokens.push(part[start..].to_ascii_lowercase());
    }
    tokens
}

/// Fixed axes `[front, right, up]` turned by `q = R_up(yaw) * R_right(pitch) * R_front(roll)`,
/// right-handed, degrees.
pub fn turn_q(axes: [V; 3], ypr: [f64; 3]) -> Q {
    let [front, right, up] = axes;
    (axis(up, ypr[0]) * axis(right, ypr[1]) * axis(front, ypr[2])).unit()
}

/// What a bone name says: role-matching tokens (side tokens and trailing digits dropped, a side
/// letter glued to a role word split off as in `LEye`) and its side label, `Some(true)` = L.
struct Name {
    toks: Vec<String>,
    side: Option<bool>,
}
impl Name {
    fn new(name: &str) -> Name {
        let is_word = |t: &str| WORDS.iter().any(|w| w.contains(&t));
        let mut label = side(name);
        let mut toks = vec![];
        for t in name_tokens(name) {
            let t = t.trim_end_matches(|c: char| c.is_ascii_digit());
            if t.is_empty() || SIDE_TOKENS.contains(&t) {
                continue;
            }
            let (head, rest) = t.split_at(1);
            let t = if matches!(head, "l" | "r") && !is_word(t) && is_word(rest) {
                label = label.or(Some(head == "l"));
                rest
            } else {
                t
            };
            toks.push(t.to_string());
        }
        Name { toks, side: label }
    }
    /// A word is one token or two adjacent tokens joined.
    fn has(&self, words: &[&str]) -> bool {
        self.toks.iter().enumerate().any(|(i, t)| {
            words.contains(&t.as_str())
                || self
                    .toks
                    .get(i + 1)
                    .is_some_and(|u| words.contains(&format!("{t}{u}").as_str()))
        })
    }
}

/// The rig as the resolver reads it: rest world, joints (mesh bind joints, else skin joints,
/// else all nodes), helpers, names and sampled rest vertices with their dominant node.
struct Ctx<'a> {
    m: &'a Model,
    rest: World,
    joints: BTreeSet<usize>,
    helpers: BTreeSet<usize>,
    names: Vec<Name>,
    kids: Vec<Vec<usize>>,
    verts: Vec<(V, usize)>,
    low: f64,
    height: f64,
}
impl<'a> Ctx<'a> {
    fn new(m: &'a Model) -> Ctx<'a> {
        let rest = m.world(&m.rest);
        let mut joints: BTreeSet<usize> = m
            .meshes
            .iter()
            .flat_map(|mesh| mesh.binds.iter().map(|b| b.0))
            .collect();
        if joints.is_empty() {
            for s in m.doc["skins"].list().unwrap_or_default() {
                let list = s["joints"].list().unwrap_or_default();
                joints.extend(
                    list.iter()
                        .filter_map(|j| j.u().ok())
                        .filter(|&i| i < m.names.len()),
                );
            }
        }
        if joints.is_empty() {
            joints = m.order.iter().copied().collect();
        }
        let helpers: BTreeSet<usize> = joints
            .iter()
            .copied()
            .filter(|&i| is_detached_or_control_bone(&m.names[i]))
            .collect();
        let mut kids = vec![vec![]; m.names.len()];
        for &i in &joints {
            if !helpers.contains(&i)
                && let Some(p) = m.parent[i]
            {
                kids[p].push(i);
            }
        }
        let mut verts = vec![];
        for mesh in &m.meshes {
            let idx: Vec<usize> = (0..mesh.verts.len())
                .step_by(mesh.verts.len().div_ceil(MESH_SAMPLES).max(1))
                .collect();
            let pts = mesh.skin_indices(&rest, idx.iter().copied());
            for (p, &i) in pts.into_iter().zip(&idx) {
                let node = mesh
                    .weights
                    .get(i)
                    .and_then(|ws| ws.iter().max_by(|a, b| a.1.total_cmp(&b.1)))
                    .and_then(|&(j, _)| mesh.binds.get(j))
                    .map_or(mesh.node, |b| b.0);
                verts.push((p, node));
            }
        }
        let ys: Vec<f64> = if verts.is_empty() {
            joints.iter().map(|&i| rest[i].1.1).collect()
        } else {
            verts.iter().map(|v| v.0.1).collect()
        };
        let (low, high) = ys
            .iter()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), &y| {
                (a.min(y), b.max(y))
            });
        Ctx {
            m,
            rest,
            joints,
            helpers,
            names: m.names.iter().map(|n| Name::new(n)).collect(),
            kids,
            verts,
            low,
            height: (high - low).max(0.),
        }
    }
    fn pos(&self, i: usize) -> V {
        self.rest[i].1
    }
    fn up(&self, i: usize) -> impl Iterator<Item = usize> + '_ {
        std::iter::successors(self.m.parent[i], |&p| self.m.parent[p])
    }
    fn under(&self, i: usize, anc: usize) -> bool {
        self.up(i).any(|p| p == anc)
    }
    /// The ancestor-most of `it` (fewest hops from the root, then the lowest index).
    fn top(&self, it: impl Iterator<Item = usize>) -> Option<usize> {
        it.min_by_key(|&i| (self.up(i).count(), i))
    }
    /// Non-helper joints whose name carries one of `words`; `central` keeps only unlabelled ones.
    fn named(&self, words: &[&str], central: bool) -> Vec<usize> {
        self.joints
            .iter()
            .copied()
            .filter(|&i| {
                !self.helpers.contains(&i)
                    && self.names[i].has(words)
                    && !(central && self.names[i].side.is_some())
            })
            .collect()
    }
    fn lca(&self, a: usize, b: usize) -> Option<usize> {
        let above: BTreeSet<usize> = std::iter::once(a).chain(self.up(a)).collect();
        std::iter::once(b)
            .chain(self.up(b))
            .find(|i| above.contains(i))
    }
    /// Non-helper joints strictly between `top` and its descendant `low`, root-most first.
    fn between(&self, top: usize, low: usize) -> Vec<usize> {
        if !self.under(low, top) {
            return vec![];
        }
        let mut path: Vec<usize> = self
            .up(low)
            .take_while(|&i| i != top)
            .filter(|i| self.joints.contains(i) && !self.helpers.contains(i))
            .collect();
        path.reverse();
        path
    }
    fn word_src(&self, i: usize, words: &[&str]) -> Src {
        if self.names[i].has(words) {
            Src::Names
        } else {
            Src::Hierarchy
        }
    }
    fn toe(&self, end: usize) -> Option<usize> {
        self.top(
            self.named(TOE, false)
                .into_iter()
                .filter(|&t| self.under(t, end)),
        )
    }
    /// The limb above `end`: lower and upper are the next non-helper joints up the hierarchy, or
    /// the one after when that one carries the part's word; the girdle only when named.
    fn walk(&self, end: usize) -> Limb {
        let up: Vec<usize> = self
            .up(end)
            .filter(|i| self.joints.contains(i) && !self.helpers.contains(i))
            .take(6)
            .collect();
        let named = |from: usize, words: &[&str]| {
            (from..(from + 2).min(up.len())).find(|&k| self.names[up[k]].has(words))
        };
        let lo = named(0, LOWER);
        let li = lo.unwrap_or(0);
        let hi = named(li + 1, UPPER);
        let ui = hi.unwrap_or(li + 1);
        Limb {
            girdle: up
                .get(ui + 1)
                .copied()
                .filter(|&g| self.names[g].has(GIRDLE)),
            upper: up.get(ui).copied(),
            lower: up.get(li).copied(),
            end,
            toe: self.toe(end),
            src: if lo.is_some() && hi.is_some() {
                Src::Names
            } else {
                Src::Hierarchy
            },
        }
    }
}

/// A parsed `rig_roles` object.
struct Over {
    path: String,
    bones: BTreeMap<&'static str, usize>,
    chains: BTreeMap<&'static str, Vec<usize>>,
    front: Option<V>,
    plan: Option<Plan>,
    flip_conf: f64,
    ground_band: f64,
}
impl Over {
    fn parse(m: &Model, j: &J, path: &str) -> R<Over> {
        let mut o = Over {
            path: path.into(),
            bones: BTreeMap::new(),
            chains: BTreeMap::new(),
            front: None,
            plan: None,
            flip_conf: FLIP_CONF,
            ground_band: GROUND_BAND,
        };
        if *j == J::Null {
            return Ok(o);
        }
        let node = |v: &J, at: &str| -> R<usize> {
            v.s()
                .and_then(|name| m.id(name))
                .map_err(|e| format!("{at}: {e}").into())
        };
        for (k, v) in j.obj().map_err(|e| format!("{path}: {e}"))? {
            let at = format!("{path}.{k}");
            let num = |v: &J| v.f().map_err(|e| format!("{at}: {e}"));
            match k.as_str() {
                "front" => {
                    let f: V = v.numbers::<3>().map_err(|e| format!("{at}: {e}"))?.into();
                    let h = flat(f);
                    if h.len() < 1e-8 {
                        return fail(&format!(
                            "{at}: needs a non-zero horizontal part [x,_,z], got {}",
                            v.dump()
                        ));
                    }
                    if f.1 != 0. {
                        crate::system::adjusted(
                            &at,
                            v.clone(),
                            nums(h.unit().a()),
                            "flattened_to_horizontal",
                        );
                    }
                    o.front = Some(h.unit());
                }
                "plan" => {
                    o.plan = Some(match v.s().map_err(|e| format!("{at}: {e}"))? {
                        "biped" => Plan::Biped,
                        "quadruped" => Plan::Quadruped,
                        "other" => Plan::Other,
                        other => {
                            return fail(&format!(
                                "{at}: choose one of biped, quadruped, other, got '{other}'"
                            ));
                        }
                    })
                }
                "flip_conf" => o.flip_conf = num(v)?,
                "ground_band" => o.ground_band = num(v)?,
                key => {
                    if let Some(r) = role_key(key) {
                        o.bones.insert(r, node(v, &at)?);
                        continue;
                    }
                    let Some(c) = chain_key(key) else {
                        return fail(&format!(
                            "{at}: unknown role; accepted: root, pelvis, chest, head, jaw, eye.L|R, shoulder|upper_arm|forearm|hand|thigh|shin|foot|toe .L|R, neck, spine, tail, arm|leg|front_leg|hind_leg .L|R, front, plan, flip_conf, ground_band"
                        ));
                    };
                    let items = v.items().map_err(|e| format!("{at}: {e}"))?;
                    if LIMB_KEYS.as_flattened().contains(&c) && !(3..=4).contains(&items.len()) {
                        return fail(&format!(
                            "{at}: needs [upper,lower,end] or [girdle,upper,lower,end], got {}",
                            items.len()
                        ));
                    }
                    let ids = items
                        .iter()
                        .enumerate()
                        .map(|(i, x)| node(x, &format!("{at}[{i}]")))
                        .collect::<R<Vec<_>>>()?;
                    if o.chains.insert(c, ids).is_some() {
                        return fail(&format!(
                            "{path}: give {c} once (front_leg/hind_leg name the same chains as arm/leg)"
                        ));
                    }
                }
            }
        }
        Ok(o)
    }
}

impl Body {
    /// Resolves the rig; `over` is a `rig_roles` value (`J::Null` = none), `path` prefixes errors.
    pub fn resolve(m: &Model, over: &J, path: &str) -> R<Body> {
        build(&Ctx::new(m), &Over::parse(m, over, path)?)
    }

    /// The job's `rig_roles`, else its `humanoid_rig`, else the QA config's `humanoid_rig`.
    pub fn for_job(m: &Model, j: &J, cfg: &J) -> R<Body> {
        if j["rig_roles"] != J::Null {
            if j["humanoid_rig"] != J::Null {
                return fail("rig_roles: give rig_roles or humanoid_rig, not both");
            }
            return Self::resolve(m, &j["rig_roles"], "rig_roles");
        }
        let map = crate::input_doc(
            if j["humanoid_rig"] != J::Null { j } else { cfg },
            "humanoid_rig",
        )?;
        if map == J::Null {
            return Self::resolve(m, &J::Null, "humanoid_rig");
        }
        let mut over = obj([]);
        for (role, bone) in map.obj()? {
            let key = match role.as_str() {
                "pelvis" | "hips" => "pelvis".to_string(),
                "chest" | "head" => role.clone(),
                // keys iterate sorted, so spine, spine1, spine2 land root-most first
                "spine" | "spine1" | "spine2" => {
                    over["spine"].push(bone.clone())?;
                    continue;
                }
                "neck" => {
                    over["neck"] = arr([bone.clone()]);
                    continue;
                }
                other => {
                    let (part, s) = other
                        .strip_prefix("left_")
                        .map(|p| (p, "L"))
                        .or_else(|| other.strip_prefix("right_").map(|p| (p, "R")))
                        .filter(|(p, _)| {
                            matches!(
                                *p,
                                "shoulder"
                                    | "upper_arm"
                                    | "forearm"
                                    | "hand"
                                    | "thigh"
                                    | "shin"
                                    | "foot"
                                    | "toe"
                            )
                        })
                        .ok_or_else(|| {
                            format!(
                                "humanoid_rig: unknown role '{other}' (use pelvis, spine, spine1, spine2, chest, neck, head, left_/right_ shoulder|upper_arm|forearm|hand|thigh|shin|foot|toe)"
                            )
                        })?;
                    format!("{part}.{s}")
                }
            };
            over[&key] = bone.clone();
        }
        Self::resolve(m, &over, "humanoid_rig")
    }

    /// An exact node name (or `#index`) first, then a role key.
    pub fn bone(&self, m: &Model, name: &str, path: &str) -> R<usize> {
        if let Ok(i) = m.id(name) {
            return Ok(i);
        }
        // an index out of range or a name two nodes share stays m.id's error, never a role
        if name.starts_with('#') || m.names.iter().any(|n| n == name) {
            return m.id(name).map_err(|e| format!("{path}: {e}").into());
        }
        if let Some(i) = self.role(name) {
            return Ok(i);
        }
        let near = crate::discovery::suggest(name, m.names.iter().map(String::as_str));
        fail(&format!(
            "{path}: no bone or role '{name}'; near: {}; roles: {}",
            if near.is_empty() {
                "none".to_string()
            } else {
                near.join(",")
            },
            self.roles_text(m)
        ))
    }

    pub fn role(&self, key: &str) -> Option<usize> {
        match key {
            "root" => self.root,
            "pelvis" => self.pelvis,
            "chest" => self.chest,
            "head" => self.head,
            "jaw" => self.jaw,
            "eye.L" => self.eyes[0],
            "eye.R" => self.eyes[1],
            "spine" => self.spine.first().copied(),
            "neck" => self.neck.first().copied(),
            "tail" => self.tail.first().copied(),
            _ => {
                let (arm, p, s) = part_of(key)?;
                self.limbs(arm)[s].as_ref()?.get(p)
            }
        }
    }

    /// `[upper, lower, end]` of `arm.X`/`front_leg.X`/`arm_x` (arms) or `leg.X`/`hind_leg.X`/`leg_x`.
    pub fn chain(&self, m: &Model, name: &str, path: &str) -> R<[usize; 3]> {
        let (arm, s) = match name {
            "arm.L" | "arm_l" | "front_leg.L" => (true, 0),
            "arm.R" | "arm_r" | "front_leg.R" => (true, 1),
            "leg.L" | "leg_l" | "hind_leg.L" => (false, 0),
            "leg.R" | "leg_r" | "hind_leg.R" => (false, 1),
            other => {
                return fail(&format!(
                    "{path} '{other}': unknown IK chain preset; accepted: arm.L, arm.R, leg.L, leg.R, front_leg.L, front_leg.R, hind_leg.L, hind_leg.R, arm_l, arm_r, leg_l, leg_r"
                ));
            }
        };
        let limb = self.limbs(arm)[s].as_ref();
        if let Some(c) = limb.and_then(Limb::chain) {
            return Ok(c);
        }
        let parts = [
            ("upper", limb.and_then(|l| l.upper)),
            ("lower", limb.and_then(|l| l.lower)),
            ("end", limb.map(|l| l.end)),
        ];
        let have: Vec<String> = parts
            .iter()
            .filter_map(|(k, v)| Some(format!("{k}={}", m.names[(*v)?])))
            .collect();
        let missing: Vec<&str> = parts
            .iter()
            .filter(|(_, v)| v.is_none())
            .map(|(k, _)| *k)
            .collect();
        let key = if chain_key(name).is_some() {
            name
        } else {
            LIMB_KEYS[usize::from(!arm)][s]
        };
        fail(&format!(
            "{path}: {name} unresolved (plan {}): needs upper,lower,end on side {}; have {}; missing {}; chains: {}; set rig_roles {{\"{key}\":[\"<upper>\",\"<lower>\",\"<end>\"]}}",
            self.plan.as_str(),
            SIDE[s],
            if have.is_empty() {
                "none".to_string()
            } else {
                have.join(",")
            },
            missing.join(","),
            self.chain_names()
        ))
    }

    /// An explicit root wins. Otherwise preserve pose_synth's original rule: the topmost non-joint
    /// ancestor of the pelvis (with mesh bind joints), else the pelvis, else the first node.
    pub fn legacy_root(&self, m: &Model) -> usize {
        if let Some(root) = self.root
            && self.src.get("root") == Some(&Src::Override)
        {
            return root;
        }
        let joints: BTreeSet<usize> = m
            .meshes
            .iter()
            .flat_map(|mesh| mesh.binds.iter().map(|b| b.0))
            .collect();
        let top = |p: usize| {
            if joints.is_empty() {
                return p;
            }
            std::iter::successors(Some(p), |&i| m.parent[i])
                .filter(|&i| !joints.contains(&i) || i == p)
                .fold(p, |_, i| i)
        };
        self.pelvis
            .map(top)
            .or_else(|| m.order.first().copied())
            .unwrap_or_default()
    }

    /// `(lateral, forward)` as pose_synth's `RigRoles`: lateral = the labels' left (else +X),
    /// forward = lateral x up.
    pub fn legacy_axes(&self) -> (V, V) {
        let lateral = self.frame.label_left.unwrap_or(V(1., 0., 0.));
        (lateral, lateral.cross(V::Y).unit())
    }

    /// `[front, right, up]` turned by `bone`'s world rotation since rest.
    pub fn carried(&self, m: &Model, w: &World, bone: usize) -> [V; 3] {
        let chain: Vec<usize> = std::iter::successors(Some(bone), |&i| m.parent[i]).collect();
        let rest = chain
            .iter()
            .rev()
            .fold(Tr::default().mat(), |a, &i| a.mul(m.rest[i].mat()));
        let q = w[bone].decomp().q * rest.decomp().q.inv();
        let f = &self.frame;
        [q.rot(f.front), q.rot(f.right), q.rot(f.up)]
    }

    /// The pelvis-carried frame, yaw only: its front flattened across `up`.
    pub fn heading(&self, m: &Model, w: &World) -> [V; 3] {
        let up = self.frame.up;
        let Some(p) = self.pelvis.or(self.root) else {
            return [self.frame.front, self.frame.right, up];
        };
        let [f, _, u] = self.carried(m, w, p);
        let across = |v: V| v - up * v.dot(up);
        let mut h = across(f);
        if h.len() < 1e-6 {
            // pitched a quarter turn: the carried up points along the old front
            h = across(u * -f.dot(up).signum());
        }
        let front = if h.len() < 1e-9 {
            self.frame.front
        } else {
            h.unit()
        };
        [front, front.cross(up), up]
    }

    /// Leg ends, then leg toes; on a quadruped the front legs (`arms`) count as legs.
    pub fn contact_bones(&self) -> Vec<usize> {
        let limbs = self.contact_limbs();
        limbs
            .iter()
            .map(|l| l.end)
            .chain(limbs.iter().filter_map(|l| l.toe))
            .collect()
    }

    pub fn is_torso(&self, node: usize) -> bool {
        self.pelvis == Some(node) || self.chest == Some(node) || self.spine.contains(&node)
    }

    /// A quadruped's hind foot to head vector mostly points forward. Measure to the hip instead.
    pub fn up_axis(&self, rest: &World) -> V {
        let top = if self.plan == Plan::Quadruped {
            self.pelvis
        } else {
            self.head
                .or(self.neck.first().copied())
                .or(self.chest)
                .or(self.spine.get(2).copied())
                .or(self.spine.first().copied())
        };
        let end = |l: &Option<Limb>| l.as_ref().map(|l| l.end);
        let bot = end(&self.legs[0]).or(end(&self.legs[1])).or(self.pelvis);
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
        V::Y
    }

    /// `result.body`: plan, frame with its votes, roles, chains, non-name sources, pairs, helpers.
    pub fn summary(&self, m: &Model) -> J {
        let f = &self.frame;
        // + 0.0 turns -0 into 0
        let round = |x: f64, k: f64| (x * k).round() / k + 0.;
        let vec3 = |v: V| nums(v.a().map(|x| round(x, 1e3)));
        let name = |i: usize| st(&m.names[i]);
        let mut out = obj([
            ("plan", st(self.plan.as_str())),
            ("naming", st(self.naming)),
            ("front", vec3(f.front)),
            ("right", vec3(f.right)),
            ("front_src", st(f.src.as_str())),
            ("conf", J::Num(round(f.conf, 1e2))),
            ("mirrored", J::Bool(f.mirrored)),
        ]);
        if !f.votes.is_empty() {
            out["votes"] = obj([
                ("cols", arr(["kind", "yaw_deg", "w"].map(st))),
                (
                    "rows",
                    arr(f.votes.iter().map(|v| {
                        arr([st(v.kind), J::Num(round(yaw_deg(v.dir), 10.)), J::Num(v.w)])
                    })),
                ),
            ]);
        }
        let roles: BTreeMap<String, J> = CENTRAL
            .iter()
            .chain(&["toe.L", "toe.R"])
            .filter_map(|k| Some((k.to_string(), name(self.role(k)?))))
            .collect();
        if !roles.is_empty() {
            out["roles"] = J::Obj(roles);
        }
        let mut chains = BTreeMap::new();
        for (k, list) in [
            ("spine", &self.spine),
            ("neck", &self.neck),
            ("tail", &self.tail),
        ] {
            if !list.is_empty() {
                chains.insert(k.to_string(), arr(list.iter().map(|&i| name(i))));
            }
        }
        for (k, limbs) in [&self.arms, &self.legs].into_iter().enumerate() {
            for (s, l) in limbs.iter().enumerate() {
                if let Some(l) = l {
                    let parts =
                        l.girdle.into_iter().map(name).chain(
                            [l.upper, l.lower, Some(l.end)].map(|p| p.map_or(J::Null, name)),
                        );
                    chains.insert(shown(self.plan, LIMB_KEYS[k][s]).to_string(), arr(parts));
                }
            }
        }
        if !chains.is_empty() {
            out["chains"] = J::Obj(chains);
        }
        let src: BTreeMap<String, J> = self
            .src
            .iter()
            .filter(|(_, s)| **s != Src::Names)
            .map(|(k, s)| (shown(self.plan, k).to_string(), st(s.as_str())))
            .collect();
        if !src.is_empty() {
            out["src"] = J::Obj(src);
        }
        if !self.pairs.is_empty() {
            out["pairs"] = num(self.pairs.len());
        }
        if !self.helpers.is_empty() {
            out["helpers"] = arr(self.helpers.iter().map(|&i| name(i)));
        }
        out
    }

    /// inspect's `auto_rig`: `{standard, bones{role:{id,name}}, finger_count}`.
    pub fn auto_rig_json(&self, m: &Model) -> J {
        let mut bones = obj([]);
        let central = [
            ("pelvis", self.pelvis),
            ("spine", self.spine.first().copied()),
            ("spine1", self.spine.get(1).copied()),
            ("spine2", self.spine.get(2).copied()),
            ("chest", self.chest),
            ("neck", self.neck.first().copied()),
            ("head", self.head),
        ];
        let limbs = [
            "shoulder",
            "upper_arm",
            "forearm",
            "hand",
            "thigh",
            "shin",
            "foot",
            "toe",
        ]
        .into_iter()
        .flat_map(|k| SIDE.map(|s| format!("{k}.{s}")))
        .map(|k| {
            let v = self.role(&k);
            (k, v)
        });
        for (k, v) in central
            .map(|(k, v)| (k.to_string(), v))
            .into_iter()
            .chain(limbs)
        {
            if let Some(i) = v {
                bones[&k] = obj([("id", st(&format!("#{i}"))), ("name", st(&m.names[i]))]);
            }
        }
        obj([
            ("standard", st(self.naming)),
            ("bones", bones),
            ("finger_count", num(self.fingers.len())),
        ])
    }

    fn limbs(&self, arm: bool) -> &[Option<Limb>; 2] {
        if arm { &self.arms } else { &self.legs }
    }
    pub(crate) fn contact_limbs(&self) -> Vec<&Limb> {
        let arms: &[Option<Limb>] = if self.plan == Plan::Quadruped {
            &self.arms
        } else {
            &[]
        };
        self.legs.iter().chain(arms).flatten().collect()
    }
    fn chain_names(&self) -> String {
        let found: Vec<&str> = [&self.arms, &self.legs]
            .into_iter()
            .enumerate()
            .flat_map(|(k, ls)| {
                (0..2)
                    .filter(move |&s| ls[s].as_ref().and_then(Limb::chain).is_some())
                    .map(move |s| (k, s))
            })
            .map(|(k, s)| shown(self.plan, LIMB_KEYS[k][s]))
            .collect();
        if found.is_empty() {
            "none".to_string()
        } else {
            found.join(",")
        }
    }
    /// Up to 12 resolved roles as `key=bone`, cut to keep an error line short.
    fn roles_text(&self, m: &Model) -> String {
        let keys = CENTRAL
            .into_iter()
            .chain([true, false].into_iter().flat_map(|a| {
                PARTS
                    .into_iter()
                    .flat_map(move |p| (0..2).filter_map(move |s| part_key(a, p, s)))
            }));
        let mut out: Vec<String> = vec![];
        for k in keys {
            let Some(i) = self.role(k) else { continue };
            if out.len() == 12 || out.iter().map(|s| s.len() + 1).sum::<usize>() > 200 {
                out.push("..".into());
                break;
            }
            out.push(format!("{k}={}", m.names[i]));
        }
        if out.is_empty() {
            "none".to_string()
        } else {
            out.join(",")
        }
    }
}

fn build(c: &Ctx, o: &Over) -> R<Body> {
    let mut src: BTreeMap<&'static str, Src> = BTreeMap::new();
    let central = |words: &[&str]| c.top(c.named(words, true).into_iter());

    // Limb ends by name: front/fore or hind/rear on the end or its two parents decide, else
    // hand/wrist = arm and foot/ankle/hoof = leg, else a paw under the chest is an arm.
    let front_hind = |i: usize| {
        std::iter::once(i).chain(c.up(i).take(2)).find_map(|k| {
            let t = &c.names[k].toks;
            if t.iter().any(|x| x == "front" || x == "fore") {
                Some(true)
            } else if t.iter().any(|x| x == "hind" || x == "rear") {
                Some(false)
            } else {
                None
            }
        })
    };
    let chest_hint = o.bones.get("chest").copied().or_else(|| central(CHEST));
    let mut ends: Vec<(usize, bool)> = vec![];
    for &i in &c.joints {
        let n = &c.names[i];
        if c.helpers.contains(&i) {
            continue;
        }
        let by_word = if n.has(HAND) {
            Some(true)
        } else if n.has(FOOT) {
            Some(false)
        } else if n.has(PAW) {
            None
        } else {
            continue;
        };
        let arm = front_hind(i)
            .or(by_word)
            .unwrap_or_else(|| chest_hint.is_some_and(|ch| c.under(i, ch)));
        ends.push((i, arm));
    }
    // Unlabelled ends take the side of (pos - pelvis) along the labelled ends' left (else +X).
    let labelled = |want: bool| {
        let pts: Vec<V> = ends
            .iter()
            .filter(|e| c.names[e.0].side == Some(want))
            .map(|e| c.pos(e.0))
            .collect();
        mean(&pts)
    };
    let lp = labelled(true)
        .zip(labelled(false))
        .map(|(l, r)| flat(l - r))
        .filter(|v| v.len() > 1e-6)
        .map_or(V(1., 0., 0.), V::unit);
    let named_pelvis = central(PELVIS);
    let center = named_pelvis.map_or_else(
        || mean(&c.joints.iter().map(|&i| c.pos(i)).collect::<Vec<_>>()).unwrap_or_default(),
        |p| c.pos(p),
    );
    let side_of = |i: usize, from: V| match c.names[i].side {
        Some(l) => usize::from(!l),
        None => usize::from((c.pos(i) - from).dot(lp) < 0.),
    };

    let mut limbs: [[Option<Limb>; 2]; 2] = Default::default();
    for (k, arm) in [true, false].into_iter().enumerate() {
        for s in 0..2 {
            let key = LIMB_KEYS[k][s];
            let end_over = part_key(arm, Part::End, s)
                .and_then(|e| o.bones.get(e))
                .copied();
            let mut limb = if let Some(ids) = o.chains.get(key) {
                let (girdle, rest) = if ids.len() == 4 {
                    (Some(ids[0]), &ids[1..])
                } else {
                    (None, &ids[..])
                };
                Some(Limb {
                    girdle,
                    upper: Some(rest[0]),
                    lower: Some(rest[1]),
                    end: rest[2],
                    toe: c.toe(rest[2]),
                    src: Src::Override,
                })
            } else if let Some(e) = end_over {
                Some(Limb {
                    src: Src::Override,
                    ..c.walk(e)
                })
            } else {
                let picked = ends
                    .iter()
                    .filter(|e| e.1 == arm && side_of(e.0, center) == s)
                    .map(|e| e.0);
                c.top(picked).map(|e| c.walk(e))
            };
            for p in PARTS {
                let Some(pk) = part_key(arm, p, s) else {
                    continue;
                };
                let Some(&i) = o.bones.get(pk) else {
                    continue;
                };
                let Some(l) = limb.as_mut() else {
                    return fail(&format!(
                        "{}.{pk}: {key} has no end bone; give its end role or the {key} chain",
                        o.path
                    ));
                };
                l.set(p, i);
            }
            if let Some(l) = &limb {
                src.insert(key, l.src);
            }
            limbs[k][s] = limb;
        }
    }
    let [arms, legs] = limbs;

    let upper = |l: &Option<Limb>| l.as_ref().and_then(|l| l.upper);
    let pelvis = match o.bones.get("pelvis") {
        Some(&p) => Some(p),
        None => match upper(&legs[0])
            .zip(upper(&legs[1]))
            .and_then(|(a, b)| c.lca(a, b))
        {
            Some(p) => {
                src.insert("pelvis", c.word_src(p, PELVIS));
                Some(p)
            }
            None => named_pelvis,
        },
    };
    let arm_top = |l: &Option<Limb>| l.as_ref().map(|l| l.girdle.or(l.upper).unwrap_or(l.end));
    let chest_lca = match o.bones.get("chest") {
        Some(&ch) => Some(ch),
        None => arm_top(&arms[0])
            .zip(arm_top(&arms[1]))
            .and_then(|(a, b)| c.lca(a, b)),
    };
    let heads = c.named(HEAD, true);
    let head = o.bones.get("head").copied().or_else(|| {
        chest_lca
            .into_iter()
            .chain(pelvis)
            .find_map(|a| c.top(heads.iter().copied().filter(|&h| c.under(h, a))))
            .or_else(|| c.top(heads.iter().copied()))
    });
    let chest = match chest_lca {
        Some(ch) => {
            if !o.bones.contains_key("chest") {
                src.insert("chest", c.word_src(ch, CHEST));
            }
            Some(ch)
        }
        None => {
            let trunk = pelvis
                .zip(head)
                .map(|(p, h)| c.between(p, h))
                .unwrap_or_default();
            trunk
                .iter()
                .copied()
                .find(|&i| c.names[i].has(CHEST))
                .or_else(|| central(CHEST))
                // no arms and no chest name: the trunk's top bone under the neck is the chest
                .or_else(|| trunk.iter().rev().copied().find(|&i| !c.names[i].has(NECK)))
        }
    };
    let list_src = |list: &[usize], words: &[&[&str]]| {
        if list
            .iter()
            .all(|&i| words.iter().any(|w| c.names[i].has(w)))
        {
            Src::Names
        } else {
            Src::Hierarchy
        }
    };
    let spine = o.chains.get("spine").cloned().unwrap_or_else(|| {
        let list = pelvis
            .zip(chest)
            .map(|(p, ch)| c.between(p, ch))
            .or_else(|| {
                let p = pelvis?;
                let last = c
                    .named(SPINE, true)
                    .into_iter()
                    .filter(|&i| c.under(i, p))
                    .max_by_key(|&i| c.up(i).count())?;
                let mut path = c.between(p, last);
                path.push(last);
                Some(path)
            })
            .unwrap_or_default();
        if !list.is_empty() {
            src.insert("spine", list_src(&list, &[SPINE, CHEST]));
        }
        list
    });
    let neck = o.chains.get("neck").cloned().unwrap_or_else(|| {
        let list = chest
            .zip(head)
            .map(|(ch, h)| c.between(ch, h))
            .unwrap_or_default();
        if !list.is_empty() {
            src.insert("neck", list_src(&list, &[NECK]));
        }
        list
    });
    let root = o.bones.get("root").copied().or_else(|| {
        pelvis.and_then(|p| {
            std::iter::once(p)
                .chain(c.up(p))
                .filter(|i| c.joints.contains(i))
                .last()
        })
    });
    let mut eyes = [o.bones.get("eye.L").copied(), o.bones.get("eye.R").copied()];
    let mut jaw = o.bones.get("jaw").copied();
    if let Some(h) = head {
        let found: Vec<usize> = c
            .named(EYE, false)
            .into_iter()
            .filter(|&e| {
                c.under(e, h)
                    && !c.names[e]
                        .toks
                        .iter()
                        .any(|t| matches!(t.as_str(), "lid" | "lash" | "brow"))
            })
            .collect();
        for (s, eye) in eyes.iter_mut().enumerate() {
            if eye.is_none() {
                *eye = c.top(found.iter().copied().filter(|&e| side_of(e, c.pos(h)) == s));
            }
        }
        if jaw.is_none() {
            jaw = c.top(c.named(JAW, true).into_iter().filter(|&i| c.under(i, h)));
        }
    }
    let tail = o.chains.get("tail").cloned().unwrap_or_else(|| {
        let mut list = vec![];
        let mut cur = central(TAIL);
        while let Some(i) = cur {
            list.push(i);
            cur = match c.kids[i][..] {
                [only] => Some(only),
                _ => None,
            };
        }
        list
    });
    let plan = o.plan.unwrap_or_else(|| {
        let low = |l: &&Limb| c.pos(l.end).1 - c.low < o.ground_band * c.height;
        let count = |ls: &[Option<Limb>; 2]| ls.iter().flatten().filter(low).count();
        match (count(&legs), count(&arms)) {
            (2, 2) => Plan::Quadruped,
            (2, 0) => Plan::Biped,
            _ => Plan::Other,
        }
    });
    for &k in o.bones.keys().chain(o.chains.keys()) {
        src.insert(k, Src::Override);
    }
    let user = !o.bones.is_empty() || !o.chains.is_empty();
    let mut b = Body {
        plan,
        naming: if user {
            "user"
        } else {
            naming(c, pelvis.or(chest).or(head).is_some())
        },
        root,
        pelvis,
        spine,
        chest,
        neck,
        head,
        jaw,
        eyes,
        tail,
        arms,
        legs,
        fingers: fingers(c),
        pairs: pairs(c),
        helpers: c.helpers.clone(),
        src,
        frame: Frame::default(),
    };
    b.frame = frame(c, &b, o);
    Ok(b)
}

/// label_left = horizontal unit of L.upper - R.upper (arms, else legs); N = label_left x up.
/// N stands unless the votes' weighted mean along it is at or below -flip_conf.
fn frame(c: &Ctx, b: &Body, o: &Over) -> Frame {
    let up = V::Y;
    let label_left = [&b.arms, &b.legs].into_iter().find_map(|ls| {
        let d = flat(c.pos(ls[0].as_ref()?.upper?) - c.pos(ls[1].as_ref()?.upper?));
        (d.len() > 1e-4).then(|| d.unit())
    });
    let votes = votes(c, b);
    let weight: f64 = votes.iter().map(|v| v.w).sum();
    let agree = |f: V| {
        if weight > 0. {
            votes.iter().map(|v| v.w * v.dir.dot(f)).sum::<f64>() / weight
        } else {
            0.
        }
    };
    let summed = votes.iter().fold(V::default(), |a, v| a + v.dir * v.w);
    let n = label_left.map(|l| l.cross(up).unit());
    let (front, src) = match (o.front, n) {
        (Some(f), _) => (f, Src::Override),
        (None, Some(n)) if agree(n) > -o.flip_conf => (n, Src::Names),
        (None, Some(n)) => (-n, Src::Geometry),
        (None, None) if summed.len() > 1e-9 => (summed.unit(), Src::Geometry),
        (None, None) => (V(0., 0., 1.), Src::Default),
    };
    Frame {
        up,
        front,
        right: front.cross(up),
        src,
        conf: agree(front),
        mirrored: n.is_some_and(|n| n.dot(front) < 0.),
        label_left,
        votes,
    }
}

/// Horizontal evidence of the front, independent of the side labels.
fn votes(c: &Ctx, b: &Body) -> Vec<Vote> {
    let contact = b.contact_limbs();
    let mut raw: Vec<(&'static str, f64, Option<V>)> = vec![];
    let toes: Vec<V> = contact
        .iter()
        .filter_map(|l| Some(flat(c.pos(l.toe?) - c.pos(l.end))))
        .collect();
    raw.push(("toes", 2., mean(&toes)));
    // feet_mesh: vertices whose largest weight lies in an end's subtree, helper and prop subtrees cut
    let mut owner: Vec<Option<usize>> = vec![None; c.m.names.len()];
    for &i in &c.m.order {
        let o = match contact.iter().position(|l| l.end == i) {
            Some(k) => Some(k),
            None if is_detached_or_control_bone(&c.m.names[i]) => None,
            None => c.m.parent[i].and_then(|p| owner[p]),
        };
        owner[i] = o;
    }
    let mut sums = vec![(V::default(), 0usize); contact.len()];
    for &(p, node) in &c.verts {
        if let Some(k) = owner[node] {
            sums[k] = (sums[k].0 + p, sums[k].1 + 1);
        }
    }
    let feet: Vec<V> = sums
        .iter()
        .zip(&contact)
        .filter(|(s, _)| s.1 > 0)
        .map(|(s, l)| flat(s.0 * (1. / s.1 as f64) - c.pos(l.end)))
        .collect();
    raw.push(("feet_mesh", 3., mean(&feet)));
    if let Some(h) = b.head {
        let pts: Vec<V> = b
            .eyes
            .iter()
            .flatten()
            .chain(&b.jaw)
            .map(|&i| c.pos(i))
            .collect();
        raw.push(("head_features", 2., mean(&pts).map(|p| flat(p - c.pos(h)))));
        if b.plan == Plan::Quadruped
            && let Some(p) = b.pelvis
        {
            raw.push(("head_vs_pelvis", 3., Some(flat(c.pos(h) - c.pos(p)))));
        }
    }
    if let (Some(&root), Some(&tip)) = (b.tail.first(), b.tail.last()) {
        raw.push(("tail", 1., Some(flat(c.pos(root) - c.pos(tip)))));
    }
    raw.into_iter()
        .filter_map(|(kind, w, v)| {
            v.filter(|v| v.len() > VOTE_MIN * c.height).map(|v| Vote {
                kind,
                dir: v.unit(),
                w,
            })
        })
        .collect()
}

/// Joints whose names differ only by the side token, `(L, R)`.
fn pairs(c: &Ctx) -> Vec<(usize, usize)> {
    let mut by: BTreeMap<String, [Vec<usize>; 2]> = BTreeMap::new();
    for &i in &c.joints {
        let Some(left) = side(&c.m.names[i]) else {
            continue;
        };
        let key: Vec<String> = name_tokens(&c.m.names[i])
            .into_iter()
            .filter(|t| !SIDE_TOKENS.contains(&t.as_str()))
            .collect();
        by.entry(key.join(" ")).or_default()[usize::from(!left)].push(i);
    }
    by.into_values()
        .filter_map(|[l, r]| match (&l[..], &r[..]) {
            ([a], [b]) => Some((*a, *b)),
            _ => None,
        })
        .collect()
}

/// Side-labelled joints naming a finger, keyed `left_<word>` / `right_<word>` (inspect's
/// `finger_count` counts them).
fn fingers(c: &Ctx) -> BTreeMap<String, usize> {
    let mut out = BTreeMap::new();
    for &i in &c.joints {
        let name = &c.m.names[i];
        let Some(left) = side(name) else {
            continue;
        };
        let mut word = String::new();
        for tok in strip_rig_prefix(name)
            .split(|ch: char| !ch.is_ascii_alphanumeric())
            .filter(|t| !t.is_empty())
        {
            let low = tok.to_ascii_lowercase();
            if !SIDE_TOKENS.contains(&low.as_str()) {
                word.push_str(&low.replace("left", "").replace("right", ""));
            }
        }
        if ["thumb", "index", "middle", "ring", "pinky", "little"]
            .iter()
            .any(|f| word.contains(f))
        {
            let prefix = if left { "left_" } else { "right_" };
            let clean = word.strip_prefix("hand").unwrap_or(&word);
            out.insert(format!("{prefix}{clean}"), i);
        }
    }
    out
}

/// The naming convention the joint names follow.
fn naming(c: &Ctx, found_roles: bool) -> &'static str {
    let any = |test: &dyn Fn(&str) -> bool| {
        c.joints
            .iter()
            .any(|&i| test(&c.m.names[i].to_ascii_lowercase()))
    };
    if any(&|n| n.starts_with("mixamorig") || n.contains("upleg") || n.contains("toebase")) {
        "mixamo"
    } else if any(&|n| {
        ["thigh_l", "calf_l", "upperarm_l", "spine_01", "clavicle_l"]
            .iter()
            .any(|k| n.contains(k))
    }) {
        "unreal"
    } else if any(&|n| {
        ["upperleg", "lowerleg", "upper_leg", "j_bip_"]
            .iter()
            .any(|k| n.contains(k))
    }) {
        "unity_vrm"
    } else if found_roles {
        "generic"
    } else {
        "none"
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::model::Mesh;

    /// Nodes `(name, parent, world position)`, parents first; nodes listed in `bones` are the
    /// mesh's joints (bound at rest); `verts` are `(position, node)` with weight 1.
    fn rig(
        nodes: &[(&str, Option<usize>, [f64; 3])],
        bones: &[usize],
        verts: &[([f64; 3], usize)],
    ) -> Model {
        let at = |i: usize| V::from(nodes[i].2);
        let rest = nodes
            .iter()
            .map(|(_, p, w)| Tr {
                t: V::from(*w) - p.map_or(V::default(), at),
                ..Default::default()
            })
            .collect();
        let eye = [V(1., 0., 0.), V::Y, V(0., 0., 1.)];
        let mesh = Mesh {
            targets: vec![],
            defaults: vec![],
            material: None,
            double_sided: false,
            uv: vec![],
            node: 0,
            verts: verts.iter().map(|v| V::from(v.0)).collect(),
            normals: vec![],
            colors: vec![],
            shell_mask: vec![],
            triangles: vec![],
            weights: verts
                .iter()
                .map(|v| vec![(bones.iter().position(|&b| b == v.1).unwrap(), 1.)])
                .collect(),
            binds: bones.iter().map(|&b| (b, M(eye, -at(b)))).collect(),
        };
        Model {
            deps: vec![],
            doc: J::Null,
            bin: vec![],
            names: nodes.iter().map(|n| n.0.to_string()).collect(),
            parent: nodes.iter().map(|n| n.1).collect(),
            order: (0..nodes.len()).collect(),
            rest,
            meshes: vec![mesh],
        }
    }
    fn all(n: usize) -> Vec<usize> {
        (0..n).collect()
    }

    #[test]
    fn incomplete_trunk_keeps_named_spine_segments() {
        let nodes = [
            ("mixamorig:Hips", None, [0., 0.95, 0.]),
            ("mixamorig:Spine", Some(0), [0., 1.20, 0.]),
            ("mixamorig:Spine1", Some(1), [0., 1.45, 0.]),
            ("cheek", Some(1), [0.1, 1.20, 0.]),
        ];
        let m = rig(&nodes, &all(nodes.len()), &[]);
        let b = Body::resolve(&m, &J::Null, "rig_roles").unwrap();
        assert_eq!(b.chest, None);
        assert_eq!(b.spine, [1, 2]);
    }

    fn close(a: V, b: V) -> bool {
        (a - b).len() < 1e-9
    }

    /// Hero-like biped: `.L` bones at -X, feet meshes reaching +Z, a weapon under hand.R.
    fn mirrored() -> Model {
        let nodes = [
            ("root", None, [0., 0., 0.]),
            ("pelvis", Some(0), [0., 0.9, 0.]),
            ("thigh.L", Some(1), [-0.1, 0.85, 0.]),
            ("shin.L", Some(2), [-0.1, 0.45, 0.]),
            ("foot.L", Some(3), [-0.1, 0.08, 0.]),
            ("thigh.R", Some(1), [0.1, 0.85, 0.]),
            ("shin.R", Some(5), [0.1, 0.45, 0.]),
            ("foot.R", Some(6), [0.1, 0.08, 0.]),
            ("spine", Some(1), [0., 1.1, 0.]),
            ("upper.L", Some(8), [-0.2, 1.4, 0.]),
            ("fore.L", Some(9), [-0.4, 1.2, 0.]),
            ("hand.L", Some(10), [-0.5, 1.0, 0.]),
            ("upper.R", Some(8), [0.2, 1.4, 0.]),
            ("fore.R", Some(12), [0.4, 1.2, 0.]),
            ("hand.R", Some(13), [0.5, 1.0, 0.]),
            ("head", Some(8), [0., 1.6, 0.]),
            ("weapon", Some(14), [0.5, 1.0, 0.1]),
        ];
        let verts = [
            ([-0.1, 0.0, 0.0], 4),
            ([-0.1, 0.0, 0.2], 4),
            ([0.1, 0.0, 0.0], 7),
            ([0.1, 0.0, 0.2], 7),
            ([0.0, 1.8, 0.0], 15),
        ];
        rig(&nodes, &all(nodes.len()), &verts)
    }

    /// Quadruped facing -Z (`.L` at -X): a static Hips above the pelvis that parents both
    /// thighs, a ribcage parenting both clavicles, a Head with eyes and jaw, and a tail.
    pub(crate) fn quad() -> Model {
        let nodes = [
            ("Root", None, [0., 0., 0.]),
            ("Hips", Some(0), [0., 0.8, 0.3]),
            ("pelvis", Some(1), [0., 0.8, 0.3]),
            ("thigh.L", Some(2), [-0.15, 0.75, 0.3]),
            ("shin.L", Some(3), [-0.15, 0.4, 0.35]),
            ("foot.L", Some(4), [-0.15, 0.05, 0.3]),
            ("toe.L", Some(5), [-0.15, 0.0, 0.2]),
            ("thigh.R", Some(2), [0.15, 0.75, 0.3]),
            ("shin.R", Some(7), [0.15, 0.4, 0.35]),
            ("foot.R", Some(8), [0.15, 0.05, 0.3]),
            ("toe.R", Some(9), [0.15, 0.0, 0.2]),
            ("spine", Some(2), [0., 0.85, 0.]),
            ("ribcage", Some(11), [0., 0.85, -0.3]),
            ("clavicle.L", Some(12), [-0.12, 0.8, -0.35]),
            ("upperarm.L", Some(13), [-0.15, 0.7, -0.35]),
            ("forearm.L", Some(14), [-0.15, 0.4, -0.35]),
            ("hand.L", Some(15), [-0.15, 0.05, -0.35]),
            ("clavicle.R", Some(12), [0.12, 0.8, -0.35]),
            ("upperarm.R", Some(17), [0.15, 0.7, -0.35]),
            ("forearm.R", Some(18), [0.15, 0.4, -0.35]),
            ("hand.R", Some(19), [0.15, 0.05, -0.35]),
            ("neck", Some(12), [0., 0.9, -0.45]),
            ("Head", Some(21), [0., 0.95, -0.6]),
            ("Head_LEye", Some(22), [-0.05, 1.0, -0.7]),
            ("Head_REye", Some(22), [0.05, 1.0, -0.7]),
            ("Head_jaw", Some(22), [0., 0.88, -0.68]),
            ("tail", Some(2), [0., 0.85, 0.45]),
            ("tail_1", Some(26), [0., 0.8, 0.7]),
        ];
        let verts = [([0., 0., 0.], 0), ([0., 1.0, 0.], 22)];
        rig(&nodes, &all(nodes.len()), &verts)
    }

    #[test]
    fn mirrored_labels_flip_the_front_by_the_feet_mesh() {
        let m = mirrored();
        let b = Body::resolve(&m, &J::Null, "rig_roles").unwrap();
        assert_eq!(b.plan, Plan::Biped);
        assert!(close(b.frame.front, V(0., 0., 1.)), "{:?}", b.frame.front);
        assert!(close(b.frame.right, V(-1., 0., 0.)));
        assert_eq!(b.frame.src, Src::Geometry);
        assert!(b.frame.mirrored && b.frame.conf > 0.9, "{:?}", b.frame);
        assert!(
            b.frame
                .votes
                .iter()
                .any(|v| v.kind == "feet_mesh" && close(v.dir, V(0., 0., 1.)))
        );
        assert_eq!(b.chain(&m, "arm.L", "c").unwrap(), [9, 10, 11]);
        assert_eq!(
            (b.pelvis, b.chest, b.head, b.root),
            (Some(1), Some(8), Some(15), Some(0))
        );
        assert!(b.spine.is_empty() && b.helpers.contains(&16));
        assert_eq!(b.contact_bones(), vec![4, 7]);
        let s = b.summary(&m);
        assert_eq!(s["front_src"], st("geometry"));
        assert_eq!(
            s["chains"]["arm.L"],
            arr(["upper.L", "fore.L", "hand.L"].map(st))
        );
        assert_eq!(s["helpers"], arr([st("weapon")]));
        assert!(s.dump().len() < 800, "{}", s.dump());
        // RigRoles' lateral/forward: the labels' left and left x up
        let (lat, fwd) = b.legacy_axes();
        assert!(close(lat, V(-1., 0., 0.)) && close(fwd, V(0., 0., -1.)));
    }

    #[test]
    fn long_quadruped_measures_up_from_hind_foot_to_pelvis() {
        let m = quad();
        let b = Body::resolve(&m, &J::Null, "rig_roles").unwrap();
        let mut rest = m.world(&m.rest);
        rest[b.head.unwrap()].1 = V(0., 0.45, -1.2);
        assert!(close(b.up_axis(&rest), V::Y));
        for joint in rest.iter_mut() {
            let V(x, y, z) = joint.1;
            joint.1 = V(x, -z, y);
        }
        assert!(close(b.up_axis(&rest), V(0., 0., 1.)));
    }

    #[test]
    fn quadruped_roles_follow_the_hierarchy_and_names_agree() {
        let m = quad();
        let b = Body::resolve(&m, &J::Null, "rig_roles").unwrap();
        assert_eq!(b.plan, Plan::Quadruped);
        assert!(close(b.frame.front, V(0., 0., -1.)), "{:?}", b.frame);
        assert_eq!(b.frame.src, Src::Names);
        assert!(!b.frame.mirrored && b.frame.conf > 0.99);
        let kinds: Vec<&str> = b.frame.votes.iter().map(|v| v.kind).collect();
        assert_eq!(kinds, ["toes", "head_features", "head_vs_pelvis", "tail"]);
        assert_eq!(
            (b.pelvis, b.chest, b.head, b.jaw),
            (Some(2), Some(12), Some(22), Some(25))
        );
        assert_eq!(b.eyes, [Some(23), Some(24)]);
        assert_eq!(
            (b.spine.clone(), b.neck.clone(), b.tail.clone()),
            (vec![11], vec![21], vec![26, 27])
        );
        let arm = b.arms[0].as_ref().unwrap();
        assert_eq!((arm.girdle, arm.chain()), (Some(13), Some([14, 15, 16])));
        assert_eq!(b.legs[1].as_ref().unwrap().toe, Some(10));
        assert_eq!(b.contact_bones(), vec![5, 9, 16, 20, 6, 10]);
        assert_eq!(b.role("eye.R"), Some(24));
        assert_eq!(b.role("toe.L"), Some(6));
        assert_eq!(b.chain(&m, "front_leg.R", "c").unwrap(), [18, 19, 20]);
        let s = b.summary(&m);
        assert_eq!(
            s["chains"]["hind_leg.L"],
            arr(["thigh.L", "shin.L", "foot.L"].map(st))
        );
        assert_eq!(s["roles"]["pelvis"], st("pelvis"));
        assert!(b.is_torso(12) && b.is_torso(11) && !b.is_torso(22));
        // the root is the topmost joint above the pelvis; every node here is a joint
        assert_eq!((b.root, b.legacy_root(&m)), (Some(0), 2));
    }

    #[test]
    fn keyposes_move_and_turn_the_explicit_root_joint() {
        let m = quad();
        // Hips (1) sits between the detected root (0) and the legacy motion bone (2).
        let job = crate::json::parse(
            br#"{"rig_roles":{"root":"Hips","pelvis":"pelvis"},"keyposes":[
                {"frame":0},{"frame":1,"root_offset":[0.1,0,0],"move_m":{"up":0.06},"root_rot_deg":[0,90,0]}
            ]}"#,
        )
        .unwrap();
        let (poses, _, _) = crate::pose_synth::synthesize(&m, None, &job, 24.).unwrap();
        let hips = poses[1][1];
        assert!(close(hips.t - m.rest[1].t, V(0.1, 0.06, 0.)));
        assert!(close(hips.q.rot(V(0., 0., 1.)), V(1., 0., 0.)));
    }

    #[test]
    fn legacy_root_is_the_topmost_non_joint_ancestor_of_the_pelvis() {
        let nodes = [
            ("Scene", None, [0., 0., 0.]),
            ("Armature", Some(0), [0., 0., 0.]),
            ("Hips", Some(1), [0., 1., 0.]),
            ("thigh.L", Some(2), [0.1, 0.9, 0.]),
            ("thigh.R", Some(2), [-0.1, 0.9, 0.]),
        ];
        let m = rig(&nodes, &[2, 3, 4], &[([0., 0., 0.], 2)]);
        let b = Body::resolve(&m, &J::Null, "rig_roles").unwrap();
        assert_eq!((b.pelvis, b.root, b.legacy_root(&m)), (Some(2), Some(2), 0));
    }

    #[test]
    fn turn_q_signs_follow_the_character_frame() {
        let axes = [V(0., 0., 1.), V(-1., 0., 0.), V::Y];
        let rot = |ypr: [f64; 3], v: V| turn_q(axes, ypr).rot(v);
        assert!(
            close(rot([90., 0., 0.], V(0., 0., 1.)), V(1., 0., 0.)),
            "yaw+ turns front to the left"
        );
        assert!(
            close(rot([0., 90., 0.], V(0., 0., 1.)), V::Y),
            "pitch+ is nose up"
        );
        assert!(
            close(rot([0., 0., 90.], V(-1., 0., 0.)), V(0., -1., 0.)),
            "roll+ lowers the right"
        );
    }

    #[test]
    fn bone_takes_node_names_first_then_roles() {
        let m = quad();
        let b = Body::resolve(&m, &J::Null, "rig_roles").unwrap();
        assert_eq!(b.bone(&m, "Hips", "p").unwrap(), 1);
        assert_eq!(b.bone(&m, "hand.R", "p").unwrap(), 20);
        assert_eq!(b.bone(&m, "upper_arm.L", "p").unwrap(), 14);
        let e = b
            .bone(&m, "upper_arm.X", "sample.bones[1]")
            .unwrap_err()
            .to_string();
        assert!(
            e.starts_with("sample.bones[1]: no bone or role 'upper_arm.X'; near: "),
            "{e}"
        );
        assert!(
            e.contains("; roles: root=Root,pelvis=pelvis,") && e.len() <= 400,
            "{e}"
        );
    }

    #[test]
    fn a_missing_chain_names_what_it_has_and_what_exists() {
        let nodes = [
            ("pelvis", None, [0., 1., 0.]),
            ("thigh.L", Some(0), [0.1, 0.9, 0.]),
            ("shin.L", Some(1), [0.1, 0.5, 0.]),
            ("foot.L", Some(2), [0.1, 0.1, 0.]),
            ("thigh.R", Some(0), [-0.1, 0.9, 0.]),
            ("shin.R", Some(4), [-0.1, 0.5, 0.]),
            ("foot.R", Some(5), [-0.1, 0.1, 0.]),
        ];
        let m = rig(
            &nodes,
            &all(nodes.len()),
            &[([0., 0., 0.], 3), ([0., 1.2, 0.], 0)],
        );
        let b = Body::resolve(&m, &J::Null, "rig_roles").unwrap();
        let e = b
            .chain(&m, "arm.L", "keyposes[0].ik[0].chain")
            .unwrap_err()
            .to_string();
        assert!(
            e.starts_with("keyposes[0].ik[0].chain: arm.L unresolved (plan biped)"),
            "{e}"
        );
        assert!(
            e.contains("have none; missing upper,lower,end; chains: leg.L,leg.R"),
            "{e}"
        );
        let e = b.chain(&m, "wing.L", "x.chain").unwrap_err().to_string();
        assert!(
            e.starts_with("x.chain 'wing.L': unknown IK chain preset"),
            "{e}"
        );
    }

    #[test]
    fn overrides_win_and_bad_ones_name_the_field() {
        let m = mirrored();
        let j = crate::json::parse(
            br#"{"front":[1,0,0],"head":"spine","arm.L":["spine","upper.L","fore.L","hand.L"]}"#,
        )
        .unwrap();
        let b = Body::resolve(&m, &j, "rig_roles").unwrap();
        assert!(close(b.frame.front, V(1., 0., 0.)) && b.frame.src == Src::Override);
        assert_eq!((b.head, b.naming), (Some(8), "user"));
        assert_eq!(b.arms[0].as_ref().unwrap().girdle, Some(8));
        assert_eq!(b.src["arm.L"], Src::Override);
        for (bad, want) in [
            (
                r#"{"arm.L":["upper.L","hand.L"]}"#,
                "rig_roles.arm.L: needs [upper,lower,end] or [girdle,upper,lower,end], got 2",
            ),
            (r#"{"head":"Skull"}"#, "rig_roles.head: missing bone Skull"),
            (
                r#"{"front":[0,1,0]}"#,
                "rig_roles.front: needs a non-zero horizontal part",
            ),
            (
                r#"{"arm.L":["upper.L","fore.L","hand.L"],"front_leg.L":["upper.L","fore.L","hand.L"]}"#,
                "rig_roles: give arm.L once",
            ),
        ] {
            let e = Body::resolve(
                &m,
                &crate::json::parse(bad.as_bytes()).unwrap(),
                "rig_roles",
            )
            .unwrap_err()
            .to_string();
            assert!(e.starts_with(want), "{bad}: {e}");
        }
    }

    #[test]
    fn humanoid_rig_goes_through_the_same_parser() {
        let m = mirrored();
        let j = crate::json::parse(br#"{"humanoid_rig":{"hips":"root","left_hand":"hand.R"}}"#)
            .unwrap();
        let b = Body::for_job(&m, &j, &J::Null).unwrap();
        assert_eq!(
            (b.pelvis, b.naming, b.role("hand.L")),
            (Some(0), "user", Some(14))
        );
        let both =
            crate::json::parse(br#"{"humanoid_rig":{"hips":"root"},"rig_roles":{}}"#).unwrap();
        let e = Body::for_job(&m, &both, &J::Null).unwrap_err().to_string();
        assert_eq!(e, "rig_roles: give rig_roles or humanoid_rig, not both");
        let bad = crate::json::parse(br#"{"humanoid_rig":{"tail_tip":"root"}}"#).unwrap();
        let e = Body::for_job(&m, &bad, &J::Null).unwrap_err().to_string();
        assert!(
            e.starts_with("humanoid_rig: unknown role 'tail_tip'"),
            "{e}"
        );
    }

    #[test]
    fn heading_follows_the_pelvis_yaw_and_ignores_its_pitch() {
        let m = quad();
        let b = Body::resolve(&m, &J::Null, "rig_roles").unwrap();
        let mut pose = m.rest.clone();
        pose[2].q = Q::from_euler_zyx_deg(V(0., 90., 0.));
        let [f, r, _] = b.heading(&m, &m.world(&pose));
        assert!(
            close(f, V(-1., 0., 0.)) && close(r, V(0., 0., -1.)),
            "{f:?} {r:?}"
        );
        pose[2].q = Q::from_euler_zyx_deg(V(30., 0., 0.));
        let [f, ..] = b.heading(&m, &m.world(&pose));
        assert!(close(f, V(0., 0., -1.)), "{f:?}");
        let [cf, cr, cu] = b.carried(&m, &m.world(&m.rest), 22);
        assert!(close(cf, b.frame.front) && close(cr, b.frame.right) && close(cu, V::Y));
    }

    #[test]
    fn name_tokens_split_like_the_rig_tokenizer() {
        assert_eq!(name_tokens("mixamorig:LeftUpLeg"), ["left", "up", "leg"]);
        assert_eq!(
            name_tokens("Sabrecat_Head__LEye__00"),
            ["sabrecat", "head", "leye", "00"]
        );
        assert_eq!(name_tokens("Spine01"), ["spine", "01"]);
        let n = Name::new("Sabrecat_Head__LEye__00");
        assert_eq!(
            (n.toks.clone(), n.side),
            (
                vec!["sabrecat".to_string(), "head".into(), "eye".into()],
                Some(true)
            )
        );
        assert!(Name::new("LeftUpperArm").has(UPPER) && Name::new("hind_upper_leg.L").has(UPPER));
        assert!(!Name::new("Head_EyeLid").has(HAND));
    }

    #[test]
    fn an_unrigged_model_keeps_the_default_frame() {
        let m = rig(
            &[("Body", None, [0., 0., 0.])],
            &[0],
            &[([0., 0., 0.], 0), ([0., 1., 0.], 0)],
        );
        let b = Body::resolve(&m, &J::Null, "rig_roles").unwrap();
        assert_eq!(
            (b.plan, b.naming, b.frame.src),
            (Plan::Other, "none", Src::Default)
        );
        let s = b.summary(&m).dump();
        assert!(s.len() < 140, "{s}");
        assert_eq!(b.legacy_root(&m), 0);
    }
}
