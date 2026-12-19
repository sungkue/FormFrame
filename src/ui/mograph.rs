//! Retained motion graphics. Frame painting and reports share the same transform tree.
#[path = "mograph_analysis.rs"]
mod analysis;
#[path = "mograph_components.rs"]
mod components;
#[path = "mograph_fx.rs"]
mod fx;
#[path = "mograph_motion.rs"]
mod motion;
#[path = "mograph_prepare.rs"]
mod prepare;
#[path = "mograph_report.rs"]
mod report;
#[path = "mograph_responsive.rs"]
mod responsive;
#[path = "mograph_speech.rs"]
mod speech;
#[path = "mograph_surface.rs"]
mod surface;
#[path = "mograph_typography.rs"]
mod typography;
#[path = "mograph_vector.rs"]
mod vector;

pub(crate) fn alpha_mask(layer: &J, n: usize, t: f64) -> R<Vec<u8>> {
    let job = obj([
        ("op", st("shot")),
        ("frame", num(0)),
        ("output", st("layer.png")),
        ("ui", obj([("layers", arr([layer.clone()]))])),
    ]);
    crate::validate(&job)?;
    let job = prepare(&job)?.ok_or("expected a UI layer")?;
    let mut graph = super::Ui::parse(&job["ui"], n, n, 30., &[], true)?.ok_or("empty layer")?;
    let frame = (t * 30.).round() as usize;
    graph.place(frame..=frame, &[vec![]]);
    let mut img = Image {
        w: n,
        h: n,
        rgb: vec![0; n * n],
    };
    graph.paint(&mut img, frame, Target::Alpha);
    Ok(img.rgb)
}

use super::{Hist, Image, Target, rgb};
use crate::{R, fail, json::*};
use motion::{Curve, Props};
pub(crate) use prepare::{edges, prepare};
pub(crate) use speech::jaw_envelope;
use std::collections::{BTreeMap, BTreeSet};
use surface::{Affine, Surface};
use typography::Typography;
use vector::Vector;

type Rect = [f64; 4];
const EMPTY: Rect = [
    f64::INFINITY,
    f64::INFINITY,
    f64::NEG_INFINITY,
    f64::NEG_INFINITY,
];
fn union(a: Rect, b: Rect) -> Rect {
    [
        a[0].min(b[0]),
        a[1].min(b[1]),
        a[2].max(b[2]),
        a[3].max(b[3]),
    ]
}
fn intersect(a: Rect, b: Rect) -> Rect {
    [
        a[0].max(b[0]),
        a[1].max(b[1]),
        a[2].min(b[2]),
        a[3].min(b[3]),
    ]
}
fn pad(mut b: Rect, d: f64) -> Rect {
    b[0] -= d;
    b[1] -= d;
    b[2] += d;
    b[3] += d;
    b
}
fn valid(b: Rect) -> bool {
    b[0] < b[2] && b[1] < b[3] && b.iter().all(|x| x.is_finite())
}
fn check(j: &J, keys: &str) -> R<()> {
    for k in j.obj()?.keys() {
        if !keys.split_ascii_whitespace().any(|s| s == k) {
            return fail(&format!("unknown field '{k}', accepted: {keys}"));
        }
    }
    Ok(())
}
fn boolean(v: &J) -> R<bool> {
    if *v == J::Null { Ok(false) } else { v.flag() }
}
fn bounded(v: &J, d: f64, min: f64, max: f64) -> R<f64> {
    let x = v.opt_f(d)?;
    if !(min..=max).contains(&x) {
        return fail(&format!("expected {min}..{max}, got {x}"));
    }
    Ok(x)
}
fn anchor(j: &J) -> R<Option<[f64; 2]>> {
    if j["anchor"] == J::Null {
        return Ok(None);
    }
    let a = j["anchor"].numbers::<2>()?;
    if a.iter().any(|x| x.abs() > 100.) {
        return fail("invalid anchor");
    }
    Ok(Some(a))
}
fn choice(j: &J, names: &str) -> R<String> {
    if *j == J::Null {
        return Ok(names.split_ascii_whitespace().next().unwrap().into());
    }
    let s = j.s()?;
    if names.split_ascii_whitespace().any(|k| k == s) {
        Ok(s.into())
    } else {
        fail(&format!("'{s}': expected {names}"))
    }
}
enum Content {
    Vector(Box<Vector>),
    Text(Box<Typography>),
    Image {
        w: usize,
        h: usize,
        pixels: Vec<u8>,
        rect: Rect,
    },
    Group(Vec<usize>),
}
struct Mask {
    v: Vector,
    p: Props,
    anchor: Option<[f64; 2]>,
    invert: bool,
}
struct Shadow {
    color: [u8; 3],
    offset: [f64; 2],
    radius: f64,
    opacity: f32,
}
struct Layer {
    id: String,
    kind: String,
    name: String,
    expanded: bool,
    t0: f64,
    t1: f64,
    mark: J,
    mark_t: J,
    content: Content,
    p: Props,
    anchor: Option<[f64; 2]>,
    anchors: BTreeMap<String, [f64; 2]>,
    anchor_keys: BTreeMap<String, Props>,
    attach: Option<(usize, String)>,
    follow: Option<(usize, bool)>,
    repeat: Vec<(Affine, f32)>,
    mask: Option<Mask>,
    matte: Option<(usize, String)>,
    source: bool,
    blend: String,
    combine: String,
    texture: String,
    pitch: f64,
    strength: f32,
    seed: u32,
    shadow: Option<Shadow>,
    glow: Option<Shadow>,
    shutter: (usize, f64),
    echo: (usize, f64, f32),
    fx: Option<fx::Fx>,
    band: String,
    transition: String,
    dir: [f64; 2],
    exit: bool,
    dur: f64,
    depth: f64,
    react: String,
    gain: f64,
    own_end: f64,
    full: f64,
}
pub(super) struct Graph {
    w: usize,
    h: usize,
    fps: f64,
    safe: Rect,
    camera: Props,
    track: Option<usize>,
    lag: f64,
    sampling: analysis::Sampling,
    map_only: Vec<bool>,
    layout_runs: report::LayoutRuns,
    roots: Vec<usize>,
    nodes: Vec<Layer>,
    reports: BTreeSet<String>,
    at: Vec<f64>,
    words: J,
    source: J,
    energy: J,
    style: J,
    start: usize,
    end: usize,
    workspace: usize,
}
#[derive(Clone, Copy)]
struct State {
    m: Affine,
    alpha: f64,
    total: f64,
    b: Rect,
    work: Rect,
    temporal: bool,
    moving: bool,
    clip: Rect,
    full: f64,
    trim: [f64; 3],
    morph: f64,
    defocus: usize,
}
impl Default for State {
    fn default() -> Self {
        Self {
            m: Affine::identity(),
            alpha: 0.,
            total: 0.,
            b: EMPTY,
            work: EMPTY,
            temporal: false,
            moving: false,
            clip: EMPTY,
            full: 0.,
            trim: [0., 1., 0.],
            morph: 0.,
            defocus: 0,
        }
    }
}
#[derive(Default)]
pub(super) struct Pixels {
    hist: [Hist; 2],
    area: f64,
    count: usize,
    frames: usize,
    b: Option<Rect>,
}
#[derive(Default)]
pub(super) struct Measures(BTreeMap<usize, Pixels>, analysis::Frames);
impl Measures {
    pub(super) fn merge(&mut self, frame: Self) {
        self.1.merge(frame.1);
        for (i, p) in frame.0 {
            let dst = self.0.entry(i).or_default();
            dst.hist[0].merge(&p.hist[0]);
            dst.hist[1].merge(&p.hist[1]);
            dst.area += p.area;
            dst.count += p.count;
            dst.frames += p.frames;
            if let Some(b) = p.b {
                dst.b = Some(union(dst.b.unwrap_or(EMPTY), b))
            }
        }
    }
}

#[derive(Clone, Copy)]
struct Paint<'a> {
    t: f64,
    states: &'a [State],
    img: &'a Image,
    sampled: bool,
    ancestors: &'a [&'a Surface],
}

const MAX_NODES: usize = 8192;
const MAX_DEPTH: usize = 24;

struct Build<'a> {
    style: &'a J,
    left: usize,
    raster: bool,
}
const KINDS: &str =
    "shape path text group use svg image chart flow timing gate truth_table icon mockup";
impl Graph {
    pub(super) fn parse(
        ui: &J,
        w: usize,
        h: usize,
        fps: f64,
        safe: [f32; 4],
        raster: bool,
        budget: usize,
    ) -> R<Option<Self>> {
        if ui["layers"] == J::Null
            && ui["report"] == J::Null
            && ui["speech"] == J::Null
            && ui["camera"] == J::Null
        {
            return Ok(None);
        }
        let mut camera = Props::default();
        if ui["camera"] != J::Null {
            check(
                &ui["camera"],
                "pan zoom rotate focal dolly focus aperture track lag_s",
            )?;
            for k in [
                "pan", "zoom", "rotate", "focal", "dolly", "focus", "aperture",
            ] {
                camera.put(k, &ui["camera"][k])?
            }
        }
        let mut reports = BTreeSet::new();
        if ui["measure"]["all"] == J::Bool(true) && ui["report"] == J::Null {
            reports.extend(["kinematics", "exposure", "layout"].map(str::to_owned));
        }
        for r in ui["report"].list()? {
            reports.insert(choice(
                r,
                "sync layout layout_runs motion read style expanded sheet audio kinematics exposure palette effects",
            )?);
        }
        let mut g = Self {
            w,
            h,
            fps,
            safe: safe.map(f64::from),
            camera,
            lag: bounded(&ui["camera"]["lag_s"], 0., 0., 60.)?,
            track: None,
            sampling: Default::default(),
            map_only: vec![],
            layout_runs: Default::default(),
            roots: vec![],
            nodes: vec![],
            reports,
            at: ui["report_at"].list()?.iter().map(J::f).collect::<R<_>>()?,
            words: ui["_words"].clone(),
            source: ui["_source"].clone(),
            energy: ui["_energy"].clone(),
            style: ui["_style"].clone(),
            start: 0,
            end: 0,
            workspace: 0,
        };
        let mut cx = Build {
            style: &ui["style"],
            left: budget,
            raster,
        };
        let layers = responsive::prepare(&ui["layers"], w, h, safe)?;
        g.roots = g.build(
            layers.list()?,
            "ui.layers",
            [0., f64::INFINITY],
            false,
            1,
            &mut cx,
        )?;
        if ui["camera"]["track"] != J::Null {
            let name = ui["camera"]["track"].s()?;
            let i = g
                .roots
                .iter()
                .copied()
                .find(|&i| g.nodes[i].name == name)
                .ok_or("ui.camera.track requires a named root")?;
            let l = &g.nodes[i];
            if l.follow.is_some() || l.attach.is_some() || l.depth != 1. {
                return fail("camera.track requires an independent depth=1 root");
            }
            g.track = Some(i);
        }
        // Map-only groups paint their children into a source, never into the scene.
        g.map_only = vec![false; g.nodes.len()];
        for (i, layer) in g.nodes.iter().enumerate() {
            g.map_only[i] |= layer.source;
            if g.map_only[i]
                && let Content::Group(children) = &layer.content
            {
                for &child in children {
                    g.map_only[child] = true;
                }
            }
        }
        g.sampling = analysis::Sampling::parse(&ui["measure"], &g)?;
        g.workspace = w
            .saturating_mul(h)
            .saturating_mul(16 * (1 + g.planes(&g.roots)) + g.sampling.bytes_per_pixel(&g));
        if raster && g.workspace > cx.left {
            return fail(&format!(
                "ui.layers: compositor needs {} bytes per frame, {} available",
                g.workspace, cx.left
            ));
        }
        Ok(Some(g))
    }
    pub(super) fn place(&mut self, start: usize, end: usize) {
        self.start = start;
        self.end = end
    }
    pub(super) fn bytes(&self) -> usize {
        self.workspace
    }
    // Sources live until their sibling stack completes, even before the first consumer.
    fn planes(&self, ids: &[usize]) -> usize {
        let (mut peak, mut retained) = (0, 0);
        for &i in ids {
            let l = &self.nodes[i];
            let nested = match &l.content {
                Content::Group(kids) => self.planes(kids),
                _ => 0,
            };
            let filters =
                if l.mask.is_some() || l.fx.is_some() || l.glow.is_some() || l.shadow.is_some() {
                    2
                } else {
                    usize::from(
                        l.p.0.contains_key("blur")
                            || l.react == "blur"
                            || self.camera.0.contains_key("aperture")
                            || l.repeat.len() > 1,
                    )
                };
            let samples = if l.echo.0 > 0 {
                2
            } else {
                usize::from(l.shutter.0 > 1)
            };
            peak = peak.max(retained + 1 + samples + nested.max(filters));
            retained += usize::from(l.source);
        }
        peak
    }
    fn build(
        &mut self,
        items: &[J],
        path: &str,
        span: [f64; 2],
        expanded: bool,
        depth: usize,
        cx: &mut Build,
    ) -> R<Vec<usize>> {
        if depth > MAX_DEPTH || self.nodes.len() + items.len() > MAX_NODES {
            return fail("ui.layers: expanded layer limit");
        }
        vector::check_radii(items, path)?;
        let mut out = vec![];
        let mut names = BTreeMap::new();
        for (i, j) in items.iter().enumerate() {
            let id = format!("{path}.{i}");
            let (layer, children, subpath) = self
                .layer(j, &id, span, expanded, &names, cx)
                .map_err(|e| format!("{id}: {e} (tool describe --op shot --fields ui.layers)"))?;
            let n = self.nodes.len();
            if n >= MAX_NODES {
                return fail("ui.layers: more than 8192 expanded layers");
            }
            if !layer.name.is_empty() && names.insert(layer.name.clone(), n).is_some() {
                return fail(&format!("{id}.name: duplicate {}", layer.name));
            }
            if let Some((idx, _)) = layer.matte
                && !self.nodes[idx].source
            {
                self.nodes[idx].source = true;
            }
            if let Some(idx) = layer.fx.as_ref().and_then(|f| f.map)
                && !self.nodes[idx].source
            {
                self.nodes[idx].source = true;
            }
            let subspan = [layer.t0, layer.t1];
            let internal = expanded || layer.kind != "group";
            if depth > 1 && layer.p.0.contains_key("z") {
                return fail(&format!("{id}.z belongs on a root layer"));
            }
            self.nodes.push(layer);
            if !children.is_empty() {
                let kids = self.build(
                    &children,
                    &format!("{id}.{subpath}"),
                    subspan,
                    internal,
                    depth + 1,
                    cx,
                )?;
                responsive::arrange(self, &j["group"], &kids)
                    .map_err(|e| format!("{id}.group.layout: {e}"))?;
                let full = kids
                    .iter()
                    .map(|&k| self.nodes[k].full)
                    .fold(self.nodes[n].full, f64::max);
                self.nodes[n].full = full;
                self.nodes[n].content = Content::Group(kids);
            }
            out.push(n);
        }
        Ok(out)
    }
    fn layer(
        &self,
        j: &J,
        id: &str,
        span: [f64; 2],
        expanded: bool,
        names: &BTreeMap<String, usize>,
        cx: &mut Build,
    ) -> R<(Layer, Vec<J>, String)> {
        let kinds: Vec<_> = KINDS
            .split_ascii_whitespace()
            .filter(|k| j[k] != J::Null)
            .collect();
        if kinds.len() != 1 {
            return fail(&format!("expected exactly one of {KINDS}, got {kinds:?}"));
        }
        let kind = kinds[0];
        let fields = match kind {
            "text" => {
                "font weight size color tracking text_path max_width max_lines wrap break align line_height fit no_break_before no_break_after animate counter highlight underline scramble"
            }
            "shape" | "path" => "fill stroke trim morph round_corners offset_path color repeat",
            "timing" => "trim",
            "use" => "with _layers",
            _ => "",
        };
        check(
            j,
            &format!(
                "{kind} {fields} name t0 t1 at anchor offset scale rotate skew opacity depth path_follow mask matte blend motion_blur transition shadow glow texture grain blur audio_react echo fx z _mark _base"
            ),
        )?;
        let t0 = j["t0"].opt_f(span[0])?;
        let t1 = j["t1"].opt_f(span[1])?;
        if t0 < 0. || t1 < t0 {
            return fail("expected 0 <= t0 <= t1");
        }
        let name = j["name"].s().unwrap_or("").to_owned();
        let mut p = Props::transform(j)?;
        for k in ["blur", "grain", "z"] {
            p.put(k, &j[k])?
        }
        let mut children = vec![];
        let mut subpath = kind.to_owned();
        let mut anchors = BTreeMap::new();
        let mut anchor_keys = BTreeMap::new();
        let mut duration = 0.;
        let mut combine = String::new();
        let content = match kind {
            "shape" | "path" => {
                let mut spec = j.clone();
                if j["fill"]["keys"] != J::Null {
                    p.put("color", &j["fill"])?;
                    spec["fill"] = nums([255.; 3]);
                } else {
                    p.put("color", &j["color"])?
                }
                let v = Vector::parse(&spec)?;
                cx.left = cx.left.checked_sub(v.bytes()).ok_or("vector over budget")?;
                if let Some([a, b, n]) = v.resampled() {
                    crate::system::adjusted(
                        &format!("{id}.morph"),
                        arr([num(a), num(b)]),
                        num(n),
                        "morph_resampled",
                    )
                }
                p.put("stroke.dash_offset", &j["stroke"]["dash_offset"])?;
                p.put("morph.progress", &j["morph"]["progress"])?;
                let trim = &j["trim"];
                if trim.obj().is_ok() && trim["keys"] == J::Null {
                    check(trim, "start end offset")?;
                    p.put("trim.start", &trim["start"])?;
                    p.put("trim.end", &trim["end"])?;
                    p.put("trim.offset", &trim["offset"])?;
                } else {
                    p.put("trim.end", trim)?
                }
                Content::Vector(Box::new(v))
            }
            "text" => {
                if j["color"]["keys"] != J::Null {
                    p.put("color", &j["color"])?
                }
                for k in ["tracking", "line_height", "weight"] {
                    p.put(k, &j[k])?
                }
                p.put("text_path.start", &j["text_path"]["start"])?;
                let text = Typography::parse(
                    j,
                    cx.style,
                    self.h,
                    self.safe[2] - self.safe[0],
                    cx.raster,
                    id,
                    t0,
                    cx.left,
                )?;
                cx.left = cx
                    .left
                    .checked_sub(text.bytes())
                    .ok_or("ui text atlas over budget")?;
                duration = text.duration();
                Content::Text(Box::new(text))
            }
            "image" => {
                let im = &j["image"];
                check(im, "file w h")?;
                let file = std::path::Path::new(im["file"].s()?);
                let (w, h, pixels) = crate::material::decode_rgba(file, cx.left)?;
                cx.left = cx
                    .left
                    .checked_sub(pixels.len())
                    .ok_or("image over budget")?;
                let y = bounded(&im["h"], 0.25, 1e-6, 100.)? / 2.;
                let x = bounded(&im["w"], 2. * y * w as f64 / h as f64, 1e-6, 100.)? / 2.;
                Content::Image {
                    w,
                    h,
                    pixels,
                    rect: [-x, -y, x, y],
                }
            }
            _ => {
                children = match kind {
                    "group" => {
                        subpath = "group.layers".to_owned();
                        if j["group"]["combine"] != J::Null {
                            combine =
                                choice(&j["group"]["combine"], "union intersect subtract xor")?
                        }
                        j["group"]["layers"].items()?.to_vec()
                    }
                    "use" => j["_layers"].items()?.to_vec(),
                    "svg" => vector::svg(j["svg"].s()?)?,
                    _ => {
                        let e = components::expand(j, t0)?;
                        anchors = e.anchors;
                        for (k, v) in e.anchor_keys {
                            let mut track = Props::default();
                            track.put("offset", &v)?;
                            anchor_keys.insert(k, track);
                        }
                        e.layers
                    }
                };
                if children.is_empty() {
                    return fail("group has no layers");
                }
                Content::Group(vec![])
            }
        };
        let index = |n: &str| {
            names
                .get(n)
                .copied()
                .ok_or_else(|| format!("no earlier sibling '{n}'"))
        };
        let attach = if let Ok(s) = j["at"].s() {
            let (n, k) = s.split_once('.').ok_or("at expects name.anchor")?;
            let i = index(n)?;
            if !self.nodes[i].anchors.contains_key(k) && !self.nodes[i].anchor_keys.contains_key(k)
            {
                return fail(&format!("unknown anchor '{s}'"));
            }
            Some((i, k.to_string()))
        } else {
            None
        };
        let follow = if j["path_follow"] != J::Null {
            let f = &j["path_follow"];
            check(f, "path u orient")?;
            if j["at"] != J::Null {
                return fail("path_follow and at both set position");
            }
            let i = index(f["path"].s()?)?;
            if !matches!(self.nodes[i].content, Content::Vector(_)) {
                return fail("path_follow needs a vector");
            }
            p.put("path_follow.u", &f["u"])?;
            Some((i, boolean(&f["orient"])?))
        } else {
            None
        };
        let matte = if j["matte"] != J::Null {
            let f = &j["matte"];
            check(f, "layer mode")?;
            Some((
                index(f["layer"].s()?)?,
                choice(&f["mode"], "alpha alpha_inv luma luma_inv")?,
            ))
        } else {
            None
        };
        let mask = if j["mask"] != J::Null {
            let m = &j["mask"];
            check(
                m,
                "shape path feather expand invert anchor offset scale rotate skew opacity",
            )?;
            if (m["shape"] != J::Null) == (m["path"] != J::Null) {
                return fail("mask needs one shape or path");
            }
            p.put("mask.feather", &m["feather"])?;
            let mut v = m.clone();
            v["offset_path"] = m["expand"].clone();
            let shape = Vector::parse(&v)?;
            cx.left = cx
                .left
                .checked_sub(shape.bytes())
                .ok_or("mask over budget")?;
            Some(Mask {
                v: shape,
                p: Props::transform(m)?,
                anchor: anchor(m)?,
                invert: boolean(&m["invert"])?,
            })
        } else {
            None
        };
        let mut repeat = vec![(Affine::identity(), 1.)];
        let r = &j["repeat"];
        if *r != J::Null {
            check(r, "count offset scale rotate opacity")?;
            let count = r["count"].u()?;
            if count == 0 {
                return fail("repeat.count must be positive");
            }
            cx.left = cx
                .left
                .checked_sub((count - 1).saturating_mul(size_of::<(Affine, f32)>()))
                .ok_or("repeat transforms exceed the UI memory budget")?;
            repeat
                .try_reserve_exact(count - 1)
                .map_err(|_| "repeat allocation failed")?;
            let step = Props::transform(r)?;
            if step.0.values().any(|p| p.animated()) {
                return fail("repeat step is static");
            }
            let m = step.matrix(0., None, EMPTY, [0.; 2], 0.);
            for _ in 1..count {
                let &(prev, o) = repeat.last().unwrap();
                let next = prev.then(m);
                if [next.a, next.b, next.c, next.d, next.e, next.f]
                    .iter()
                    .any(|x| x.abs() > 1e6)
                {
                    return fail("repeat transform too large");
                }
                repeat.push((next, o * step.v("opacity", 0., 1.) as f32));
            }
        }
        let shadow = |k: &str| -> R<Option<Shadow>> {
            let s = &j[k];
            if *s == J::Null {
                return Ok(None);
            }
            check(s, "color offset blur opacity")?;
            let glow = k == "glow";
            Ok(Some(Shadow {
                color: rgb(&s["color"], if glow { [255; 3] } else { [0; 3] }, k)?,
                offset: if s["offset"] != J::Null {
                    s["offset"].numbers()?
                } else if glow {
                    [0.; 2]
                } else {
                    [0., 0.01]
                },
                radius: bounded(&s["blur"], 0.015, 0., 0.5)?,
                opacity: bounded(&s["opacity"], 0.5, 0., 1.)? as f32,
            }))
        };
        let tex = &j["texture"];
        if *tex != J::Null {
            check(tex, "kind pitch strength seed")?
        }
        let tr = &j["transition"];
        if *tr != J::Null {
            check(tr, "kind dir dur_s progress exit")?;
            p.put("transition.progress", &tr["progress"])?
        }
        let dur = if *tr != J::Null && tr["progress"] == J::Null {
            bounded(&tr["dur_s"], 0.4, 1e-6, 86400.)?
        } else {
            0.
        };
        let blur = if j["motion_blur"] != J::Null {
            &j["motion_blur"]
        } else if !expanded {
            &cx.style["motion_blur"]
        } else {
            &J::Null
        };
        if *blur != J::Null {
            check(blur, "samples shutter")?
        }
        let samples = blur["samples"].opt_u(1)?;
        if !(1..=32).contains(&samples) {
            return fail("motion_blur.samples must be 1..32");
        }
        let ra = &j["audio_react"];
        if *ra != J::Null {
            check(ra, "prop gain band")?;
            if self.energy["rms"].list()?.is_empty() {
                return fail("audio_react needs ui.speech.audio");
            }
        }
        let effect = fx::Fx::parse(&j["fx"], names, &mut p)?;
        let echo = &j["echo"];
        if *echo != J::Null {
            check(echo, "count delay_s decay")?
        }
        let count = echo["count"].opt_u(if *echo == J::Null { 0 } else { 3 })?;
        if count > 16 {
            return fail("echo.count must be 0..16");
        }
        let delay = bounded(&echo["delay_s"], 0.05, 0.0001, 10.)?;
        let full = (t0 + duration.max(dur))
            .max(p.end())
            .max(mask.as_ref().map_or(0., |m| m.p.end()))
            + count as f64 * delay;
        let anchor = anchor(j)?;
        if anchor.is_some() && matches!(content, Content::Group(_)) {
            return fail("group origin is [0,0], set offset on its children");
        }
        Ok((
            Layer {
                id: id.into(),
                kind: kind.into(),
                name,
                expanded,
                t0,
                t1,
                mark: j["_mark"].clone(),
                mark_t: j["_base"].clone(),
                content,
                p,
                anchor,
                anchors,
                anchor_keys,
                fx: effect,
                echo: (count, delay, bounded(&echo["decay"], 0.55, 0., 1.)? as f32),
                band: choice(&ra["band"], "rms bass mid treble")?,
                attach,
                follow,
                repeat,
                mask,
                matte,
                source: false,
                blend: choice(
                    &j["blend"],
                    "normal multiply screen add overlay soft_light hard_light darken lighten difference exclusion",
                )?,
                combine,
                texture: if *tex == J::Null {
                    String::new()
                } else {
                    choice(&tex["kind"], "dots grid lines")?
                },
                pitch: bounded(&tex["pitch"], 0.02, 0.00001, 100.)?,
                strength: bounded(&tex["strength"], 0.18, 0., 1.)? as f32,
                seed: tex["seed"].opt_u(0)? as u32,
                shadow: shadow("shadow")?,
                glow: shadow("glow")?,
                shutter: (samples, bounded(&blur["shutter"], 0.5, 0., 2.)?),
                transition: if *tr == J::Null {
                    String::new()
                } else {
                    choice(&tr["kind"], "wipe iris push whip zoom fade")?
                },
                dir: match choice(&tr["dir"], "right left up down")?.as_str() {
                    "left" => [-1., 0.],
                    "up" => [0., -1.],
                    "down" => [0., 1.],
                    _ => [1., 0.],
                },
                exit: boolean(&tr["exit"])?,
                dur,
                depth: bounded(&j["depth"], 1., -100., 100.)?,
                react: if *ra == J::Null {
                    String::new()
                } else {
                    choice(&ra["prop"], "scale opacity rotate y blur")?
                },
                gain: bounded(&ra["gain"], 1., -100., 100.)?,
                own_end: full,
                full,
            },
            children,
            subpath,
        ))
    }
}

impl Graph {
    fn camera_at(&self, t: f64, depth: f64, plane: f64) -> (Affine, usize) {
        let h = self.h as f64;
        let [mut x, mut y] = self.camera.xy("pan", t, [0., 0.]);
        if let Some(i) = self.track {
            let p = &self.nodes[i].p;
            let u = t - self.lag;
            let l = &self.nodes[i];
            let [a, b] = p.xy("at", u, [0.5, 0.5]);
            if l.react == "y" {
                y += self.reaction(l, u);
            }
            if matches!(l.transition.as_str(), "whip" | "push") {
                let [dx, dy] = l.shift(l.progress(u), self.w as f64 / h);
                x += dx;
                y += dy;
            }
            let [dx, dy] = p.xy("offset", u, [0., 0.]);
            x += (a - 0.5) * (self.safe[2] - self.safe[0]) / h + dx;
            y += (b - 0.5) * (self.safe[3] - self.safe[1]) / h + dy;
        }
        let f = self.camera.v("focal", t, 1.).max(0.0001);
        let dolly = self.camera.v("dolly", t, 0.);
        let project = |q: f64| {
            if depth == 0. {
                1.
            } else if f + q - dolly <= 0.0001 {
                0.
            } else {
                f / (f + q - dolly)
            }
        };
        let scale = project(plane);
        let defocus = ((scale - project(self.camera.v("focus", t, 0.))).abs()
            * self.camera.v("aperture", t, 0.))
        .clamp(0., 0.5);
        let z = (1. + (self.camera.v("zoom", t, 1.) - 1.) * depth) * h * scale;
        let (s, c) = (-self.camera.v("rotate", t, 0.) * depth)
            .to_radians()
            .sin_cos();
        let mut m = Affine {
            a: z * c,
            b: z * s,
            c: -z * s,
            d: z * c,
            e: self.w as f64 / 2.,
            f: h / 2.,
        };
        [m.e, m.f] = m.apply([-x * depth, -y * depth]);
        (m, (defocus * h).round() as usize)
    }
    fn reaction(&self, l: &Layer, t: f64) -> f64 {
        if l.react.is_empty() {
            return 0.;
        }
        self.energy[&l.band]
            .items()
            .ok()
            .and_then(|a| a.get((t * 100.).floor() as usize))
            .and_then(|v| v.f().ok())
            .unwrap_or(0.)
            * l.gain
    }
    fn measured_states(&self, t: f64) -> Vec<State> {
        let mut states = self.states(t);
        // Groups precede their children. A child cannot extend beyond a clipped
        // ancestor's box. Keep the original work surfaces for rasterization.
        for (i, layer) in self.nodes.iter().enumerate() {
            if let Content::Group(children) = &layer.content {
                for &k in children {
                    states[k].b = intersect(states[k].b, states[i].b);
                }
            }
        }
        states
    }
    fn states(&self, t: f64) -> Vec<State> {
        let mut states = vec![State::default(); self.nodes.len()];
        for &i in &self.roots {
            let l = &self.nodes[i];
            let (m, defocus) = self.camera_at(t, l.depth, l.p.v("z", t, 0.));
            let base = State {
                m,
                moving: l.depth != 0.
                    && (self.camera.0.values().any(|p| p.looping())
                        || self.track.is_some_and(|k| self.nodes[k].continuous())),
                defocus,
                total: 1.,
                full: if l.depth == 0. {
                    0.
                } else {
                    self.camera
                        .end()
                        .max(self.track.map_or(0., |k| self.nodes[k].own_end + self.lag))
                },
                ..Default::default()
            };
            self.evaluate(i, t, base, &mut states)
        }
        states
    }
    fn evaluate(&self, i: usize, t: f64, parent: State, states: &mut [State]) {
        let l = &self.nodes[i];
        let p = &l.p;
        let elapsed = t - l.t0;
        let (w, h) = (self.w as f64, self.h as f64);
        let mut state = State {
            full: l.own_end.max(parent.full),
            defocus: parent.defocus,
            moving: parent.moving || l.continuous(),
            temporal: l.shutter.0 > 1 || l.echo.0 > 0,
            ..Default::default()
        };
        let mut a = p.v("opacity", t, 1.);
        let at = p.xy("at", t, [0.5, 0.5]);
        let mut origin = [
            (at[0] - 0.5) * (self.safe[2] - self.safe[0]) / h,
            (at[1] - 0.5) * (self.safe[3] - self.safe[1]) / h,
        ];
        let mut angle = 0.;
        if let Some(inv) = parent.m.inverse() {
            if let Some((k, key)) = &l.attach {
                let k = *k;
                let anchor = self.nodes[k].anchor_at(key, t);
                origin = states[k].m.then(inv).apply(anchor);
                state.full = state.full.max(states[k].full);
            }
            if let Some((k, orient)) = l.follow
                && let Content::Vector(v) = &self.nodes[k].content
            {
                let (pt, deg) = v.point_at(p.v("path_follow.u", t, 0.), states[k].morph);
                let rel = states[k].m.then(inv);
                origin = rel.apply(pt);
                if orient {
                    let (sin, cos) = deg.to_radians().sin_cos();
                    angle = (rel.b * cos + rel.d * sin)
                        .atan2(rel.a * cos + rel.c * sin)
                        .to_degrees()
                }
                state.full = state.full.max(states[k].full);
            }
        }
        let rest = match &l.content {
            Content::Vector(v) => v.bounds(),
            Content::Text(x) => x.rest(),
            Content::Image { rect, .. } => *rect,
            _ => EMPTY,
        };
        state.moving |= l.attach.as_ref().is_some_and(|(k, _)| states[*k].moving)
            || l.follow.is_some_and(|(k, _)| states[k].moving);
        let mut scale = 1.;
        let audio = self.reaction(l, t);
        match l.react.as_str() {
            "scale" => scale += audio,
            "opacity" => a = (a + audio).clamp(0., 1.),
            "rotate" => angle += audio,
            "y" => origin[1] += audio,
            _ => {}
        }
        let mut clip = [-1e15, -1e15, 1e15, 1e15];
        if !l.transition.is_empty() {
            let u = l.progress(t);
            match l.transition.as_str() {
                "fade" => a *= u,
                "zoom" => {
                    scale *= 0.75 + 0.25 * u;
                    a *= u
                }
                "push" | "whip" => {
                    let [dx, dy] = l.shift(u, w / h);
                    origin[0] += dx;
                    origin[1] += dy;
                }
                "wipe" => {
                    clip = if l.dir[0] > 0. {
                        [0., 0., w * u, h]
                    } else if l.dir[0] < 0. {
                        [w * (1. - u), 0., w, h]
                    } else if l.dir[1] > 0. {
                        [0., 0., w, h * u]
                    } else {
                        [0., h * (1. - u), w, h]
                    }
                }
                "iris" => {
                    let r = w.hypot(h) * u / 2.;
                    clip = [w / 2. - r, h / 2. - r, w / 2. + r, h / 2. + r]
                }
                _ => {}
            }
        }
        let mut m = p.matrix(t, l.anchor, rest, origin, angle);
        if scale != 1. {
            let [x, y] = p.xy("offset", t, [0.; 2]);
            let (u, v) = (origin[0] + x, origin[1] + y);
            m = m.then(Affine {
                a: scale,
                d: scale,
                e: u * (1. - scale),
                f: v * (1. - scale),
                ..Default::default()
            })
        }
        state.m = m.then(parent.m);
        state.alpha = if t < l.t0 || t >= l.t1 || state.m.inverse().is_none() {
            0.
        } else {
            a
        };
        state.total = state.alpha * parent.total;
        state.clip = clip;
        state.trim = [
            p.v("trim.start", t, 0.),
            p.v("trim.end", t, 1.),
            p.v("trim.offset", t, 0.),
        ];
        state.morph = p.v("morph.progress", t, 0.);
        let mut b = EMPTY;
        if state.total > 0. {
            match &l.content {
                Content::Group(kids) => {
                    let mut first = true;
                    let mut temporal = false;
                    let mut moving = false;
                    for &k in kids {
                        self.evaluate(
                            k,
                            t,
                            State {
                                defocus: 0,
                                ..state
                            },
                            states,
                        );
                        if !self.nodes[k].source {
                            temporal |= states[k].temporal;
                            moving |= states[k].moving;
                            b = if l.combine == "intersect" && !first {
                                intersect(b, states[k].b)
                            } else if l.combine == "subtract" && !first {
                                b
                            } else {
                                union(b, states[k].b)
                            };
                            first = false;
                        }
                    }
                    state.moving |= moving;
                    // The center-time box can exclude a child's past/future shutter samples.
                    if temporal {
                        state.work = [0., 0., w, h];
                        state.temporal = true
                    }
                }
                Content::Vector(v) => {
                    for &(step, op) in &l.repeat {
                        if op > 0.
                            && let Some(r) = v.screen_bounds(
                                step.then(state.m),
                                state.trim,
                                state.morph,
                                p.v("stroke.dash_offset", t, 0.),
                            )
                        {
                            b = union(b, r)
                        }
                    }
                }
                Content::Text(x) => {
                    let rect = x.bounds(elapsed);
                    if valid(rect) {
                        b = state.m.rect(rect)
                    }
                }
                Content::Image { rect, .. } => b = state.m.rect(*rect),
            }
            if valid(b) {
                if let Some(fx) = &l.fx {
                    b = fx.bounds(b, p, t, h)
                }
                b = pad(b, (self.blur(l, t) + state.defocus) as f64);
                for fx in [&l.shadow, &l.glow].into_iter().flatten() {
                    let [dx, dy] = fx.offset.map(|d| d * h);
                    b = union(
                        b,
                        pad([b[0] + dx, b[1] + dy, b[2] + dx, b[3] + dy], fx.radius * h),
                    );
                }
                state.work = union(state.work, b);
                if let Some(mask) = &l.mask
                    && !mask.invert
                {
                    let mat = mask.matrix(state.m, t);
                    let f = p.v("mask.feather", t, 0.).clamp(0., 0.5) * h;
                    b = intersect(b, pad(mat.rect(mask.v.bounds()), f));
                }
                if let Some((k, mode)) = &l.matte
                    && !mode.ends_with("_inv")
                {
                    b = intersect(b, states[*k].b)
                }
                b = intersect(b, clip);
            }
        }
        if valid(b) {
            state.b = b
        }
        states[i] = state;
    }
    fn blur(&self, l: &Layer, t: f64) -> usize {
        let a = if l.react == "blur" {
            self.reaction(l, t)
        } else {
            0.
        };
        ((l.p.v("blur", t, 0.) + a).clamp(0., 0.5) * self.h as f64).round() as usize
    }
    pub(super) fn paint(&self, img: &mut Image, t: f64, target: Target) -> Measures {
        let mut stats = Measures::default();
        if target == Target::Rgb {
            stats.1.begin(self, t)
        }
        let mut dst = Surface::new([0., 0., self.w as f64, self.h as f64], self.w, self.h);
        if target == Target::Rgb {
            dst.background(img)
        }
        let states = self.states(t);
        self.stack(
            &mut dst,
            &self.roots,
            "",
            Paint {
                t,
                states: &states,
                img,
                sampled: false,
                ancestors: &[],
            },
            (target == Target::Rgb).then_some(&mut stats),
        );
        dst.finish(img, target);
        stats.1.finish(self, &dst, img);
        stats
    }
    fn stack(
        &self,
        dst: &mut Surface,
        children: &[usize],
        combine: &str,
        frame: Paint<'_>,
        mut stats: Option<&mut Measures>,
    ) {
        let Paint {
            t,
            states,
            img,
            sampled,
            ancestors,
        } = frame;
        let mut mattes = BTreeMap::new();
        let mut first = true;
        for &i in children {
            let l = &self.nodes[i];
            let map =
                l.fx.as_ref()
                    .and_then(|fx| fx.map)
                    .and_then(|k| mattes.get(&k));
            let samples = if sampled { 1 } else { l.shutter.0 };
            let mut s = if samples == 1 {
                self.draw(i, frame, dst, map, stats.as_deref_mut())
            } else {
                let times: Vec<_> = (0..samples)
                    .map(|k| t + ((k as f64 + 0.5) / samples as f64 - 0.5) * l.shutter.1 / self.fps)
                    .collect();
                let frames: Vec<_> = times.iter().map(|&u| self.states(u)).collect();
                let b = frames.iter().fold(EMPTY, |r, f| union(r, f[i].work));
                let mut out = Surface::new(pad(b, 1.), self.w, self.h);
                for (f, &u) in frames.iter().zip(&times) {
                    let sub = self.draw(
                        i,
                        Paint {
                            t: u,
                            states: f,
                            sampled: true,
                            ..frame
                        },
                        dst,
                        map,
                        None,
                    );
                    out.composite(&sub, "average", 1. / samples as f32);
                }
                out
            };
            if l.echo.0 > 0 && !sampled && t >= l.t0 && t < l.t1 {
                let history: Vec<_> = (1..=l.echo.0)
                    .rev()
                    .filter_map(|k| {
                        let u = t - l.echo.1 * k as f64;
                        (u >= l.t0).then(|| (k, u, self.states(u)))
                    })
                    .collect();
                let bounds = history
                    .iter()
                    .fold(s.bounds().map(f64::from), |b, (_, _, past)| {
                        union(b, past[i].work)
                    });
                let mut trail = Surface::new(pad(bounds, 1.), self.w, self.h);
                for (k, u, prior) in history {
                    let sample = self.draw(
                        i,
                        Paint {
                            t: u,
                            states: &prior,
                            sampled: true,
                            ..frame
                        },
                        dst,
                        map,
                        None,
                    );
                    trail.composite(&sample, "normal", l.echo.2.powi(k as i32));
                }
                trail.composite(&s, "normal", 1.);
                s = trail;
            }
            if let Some((index, mode)) = &l.matte
                && let Some(src) = mattes.get(index)
            {
                s.mask(src, mode)
            }
            if l.source {
                mattes.insert(i, s);
                continue;
            }
            let mut underlay = Vec::new();
            if let Some(data) = stats.as_deref_mut()
                && (l.kind == "text"
                    || self.reports.contains("read")
                    || (data.1.active() && self.sampling.ids.contains(&i)))
                && (valid(states[i].b) || states[i].temporal)
            {
                let row = data.0.entry(i).or_default();
                let expose = data.1.active()
                    && self.reports.contains("exposure")
                    && self.sampling.ids.contains(&i);
                let (n, a, b) = s.measure(
                    dst,
                    ancestors,
                    img,
                    &mut row.hist,
                    expose.then_some(&mut underlay),
                );
                row.area += a;
                row.count += n;
                row.frames += 1;
                if valid(b) {
                    row.b = Some(union(row.b.unwrap_or(EMPTY), b))
                }
            }
            if let Some(data) = stats.as_deref_mut() {
                data.1.record(self, i, &s, combine, underlay);
            }
            dst.composite(
                &s,
                if first || combine.is_empty() {
                    &l.blend
                } else {
                    combine
                },
                1.,
            );
            first = false;
        }
    }
    fn draw(
        &self,
        i: usize,
        frame: Paint<'_>,
        dst: &Surface,
        map: Option<&Surface>,
        mut stats: Option<&mut Measures>,
    ) -> Surface {
        let t = frame.t;
        let st = frame.states[i];
        let l = &self.nodes[i];
        let h = self.h as f64;
        let feather = (l.p.v("mask.feather", t, 0.).clamp(0., 0.5) * h).round() as usize;
        let mut s = Surface::new(pad(st.work, 1. + feather as f64), self.w, self.h);
        if !valid(st.work) {
            return s;
        }
        let m = st.m;
        let color = l.p.color(t);
        match &l.content {
            Content::Group(children) => {
                let mut ancestors = frame.ancestors.to_vec();
                ancestors.push(dst);
                self.stack(
                    &mut s,
                    children,
                    &l.combine,
                    Paint {
                        ancestors: &ancestors,
                        ..frame
                    },
                    if l.source { None } else { stats.as_deref_mut() },
                );
                if let Some(data) = stats
                    && (l.mask.is_some()
                        || l.matte.is_some()
                        || st.alpha != 1.
                        || matches!(l.transition.as_str(), "wipe" | "iris"))
                {
                    data.1.before_mask(self, i, &s)
                }
            }
            Content::Vector(v) => {
                for &(step, a) in &l.repeat {
                    let mat = step.then(m);
                    if a == 1. {
                        v.paint(
                            &mut s,
                            mat,
                            st.trim,
                            l.p.v("stroke.dash_offset", t, 0.),
                            st.morph,
                            color,
                        )
                    } else if a > 0. {
                        let mut q = Surface::new(pad(st.work, 1.), self.w, self.h);
                        v.paint(
                            &mut q,
                            mat,
                            st.trim,
                            l.p.v("stroke.dash_offset", t, 0.),
                            st.morph,
                            color,
                        );
                        s.composite(&q, "normal", a);
                    }
                }
            }
            Content::Text(x) => x.paint(&mut s, m, t - l.t0, color),
            Content::Image { w, h, pixels, rect } => {
                let inv = m.inverse().unwrap();
                let [x0, y0, x1, y1] = s.bounds();
                for y in y0..y1 {
                    for x in x0..x1 {
                        let [u, v] = inv.apply([x as f64 + 0.5, y as f64 + 0.5]);
                        let (u, v) = (u / (2. * rect[2]) + 0.5, v / (2. * rect[3]) + 0.5);
                        if (0.0..1.).contains(&u) && (0.0..1.).contains(&v) {
                            let i = 4 * ((v * *h as f64) as usize * w + (u * *w as f64) as usize);
                            s.over(
                                x,
                                y,
                                [pixels[i], pixels[i + 1], pixels[i + 2]],
                                pixels[i + 3] as f64 / 255.,
                            )
                        }
                    }
                }
            }
        }
        s.texture(
            l.p.v("grain", t, 0.) as f32,
            l.seed,
            &l.texture,
            l.pitch * h,
            l.strength,
        );
        if let Some(fx) = &l.fx {
            fx.apply(&mut s, map, &l.p, t, self.w as f64, h)
        }
        s.blur(self.blur(l, t));
        s.blur(st.defocus);
        for fx in [&l.shadow, &l.glow].into_iter().flatten() {
            s.shadow(
                fx.color,
                fx.offset.map(|d| (d * h).round() as i32),
                (fx.radius * h).round() as usize,
                fx.opacity,
            );
        }
        if let Some(mask) = &l.mask {
            let mut q = Surface::new(pad(st.work, 1. + feather as f64), self.w, self.h);
            let mat = mask.matrix(m, t);
            if mat.inverse().is_some() {
                mask.v.paint(&mut q, mat, [0., 1., 0.], 0., 0., None)
            }
            q.blur(feather);
            q.alpha(mask.p.v("opacity", t, 1.) as f32);
            s.mask(&q, if mask.invert { "alpha_inv" } else { "alpha" });
        }
        if matches!(l.transition.as_str(), "iris" | "wipe") {
            let [x0, y0, x1, y1] = st.clip;
            s.each(|x, y, p| {
                let (x, y) = (x as f64 + 0.5, y as f64 + 0.5);
                let edge = if l.transition == "iris" {
                    (x1 - x0) / 2. - (x - self.w as f64 / 2.).hypot(y - h / 2.)
                } else {
                    (x - x0).min(x1 - x).min(y - y0).min(y1 - y)
                };
                *p = p.map(|v| v * (edge + 0.5).clamp(0., 1.) as f32)
            });
        }
        s.alpha(st.alpha as f32);
        s
    }
}
impl Layer {
    fn continuous(&self) -> bool {
        !self.react.is_empty()
            || self.p.0.values().any(|k| k.looping())
            || self
                .mask
                .as_ref()
                .is_some_and(|m| m.p.0.values().any(|k| k.looping()))
            || self.fx.as_ref().is_some_and(fx::Fx::time_varying)
    }
    fn progress(&self, t: f64) -> f64 {
        let u = self.p.v(
            "transition.progress",
            t,
            if self.dur > 0. {
                crate::timeline::smoothstep(((t - self.t0) / self.dur).clamp(0., 1.))
            } else {
                1.
            },
        );
        if self.exit { 1. - u } else { u }
    }
    fn shift(&self, u: f64, aspect: f64) -> [f64; 2] {
        let x = if self.transition == "whip" {
            (1. - u).powi(3)
        } else {
            1. - u
        };
        [-self.dir[0] * x * aspect, -self.dir[1] * x]
    }
    fn anchor_at(&self, k: &str, t: f64) -> [f64; 2] {
        match self.anchor_keys.get(k) {
            Some(p) => p.xy("offset", t, [0.; 2]),
            None => self.anchors[k],
        }
    }
}
impl Mask {
    fn matrix(&self, parent: Affine, t: f64) -> Affine {
        self.p
            .matrix(t, self.anchor, self.v.bounds(), [0., 0.], 0.)
            .then(parent)
    }
}
