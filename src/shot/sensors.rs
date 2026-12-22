//! `frames_report`: per-row screen measurements of a shot, and its contact sheet `<stem>.sheet.png`.
//! Rows are chosen before rendering; geometry comes from projected sample points, pixel numbers from the row frames.
use super::{
    Actor, Scene, View, actor_samples_at, is_camera_cut, node_starts,
    output_plan::{Frames, OutputPlan},
    scene::bounds_sphere,
    simulate::Vfx,
    views::Views,
    world::World,
};
use crate::{R, fail, image::Image, json::*, math::*, output::Sealed};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

/// Pixel slot byte (readback alpha bits 0-4): 0 nothing opaque, 1..=29 listed actor, 30 opaque non-actor,
/// 31 actor without a slot.
const SLOTS: usize = 29;
const SLOT_ENV: u8 = 30;
const SLOT_OTHER: u8 = 31;
/// Actor node ids are `((offset + node) % 65534) + 1`: an actor reaching past it has no exact id range.
const ID_WRAP: usize = 65534;
const ROWS: usize = 7;
/// The screen convention of every box and screen fraction in `frames_report.actors`.
const SCREEN: &str = "0..1, origin top-left";
/// `frames_report.world`: the world convention its tables use.
const WORLD: &str = "m, +Y up; yaw_deg = heading about +Y, 0 = +Z, 90 = +X; pitch_deg > 0 looks up";
const AUTO_ACTORS: usize = 4;
/// Sample points per actor and frame, split over its meshes (at least 4 per mesh).
const SAMPLES: usize = 256;
const SHEET_WIDTH: usize = 1280;
const SHEET_COLS: usize = 3;
/// Video and png_seq shots of at least this many frames get a sheet unless `sheet` says otherwise.
const SHEET_FRAMES: usize = 8;
/// `54r + 183g + 19b` at display luma 0.03 (`frame_probe::metrics` dark level).
const BLACK: u32 = 1958;
const WHITE: u8 = 250;
/// Every frame's luma mean and noise read every 8th pixel of every 8th row.
const STRIDE: usize = 8;

#[derive(Clone, Copy, PartialEq)]
enum Tier {
    Base,
    Full,
}
#[derive(Clone, Copy, PartialEq)]
enum Source {
    Geo,
    Pix,
}
/// A report column: in the default set or only with `full`, measured from geometry or from pixels.
struct Col(&'static str, Tier, Source);
const FRAME: [Col; 8] = [
    Col("mean", Tier::Base, Source::Pix),
    Col("p5", Tier::Full, Source::Pix),
    Col("p95", Tier::Full, Source::Pix),
    Col("black", Tier::Base, Source::Pix),
    Col("white", Tier::Base, Source::Pix),
    Col("hf", Tier::Base, Source::Pix),
    Col("s_mean", Tier::Full, Source::Pix),
    Col("s_sharp", Tier::Full, Source::Pix),
];
const ACTOR: [Col; 13] = [
    Col("x0", Tier::Base, Source::Geo),
    Col("y0", Tier::Base, Source::Geo),
    Col("x1", Tier::Base, Source::Geo),
    Col("y1", Tier::Base, Source::Geo),
    Col("cov", Tier::Base, Source::Pix),
    Col("on", Tier::Full, Source::Geo),
    Col("vis", Tier::Base, Source::Pix),
    Col("dist", Tier::Full, Source::Geo),
    Col("face", Tier::Base, Source::Geo),
    Col("mv", Tier::Full, Source::Geo),
    Col("head_in", Tier::Base, Source::Geo),
    Col("h_frac", Tier::Base, Source::Geo),
    Col("fg_cover", Tier::Base, Source::Geo),
];
/// One summary row per emitter over the row frames `f` (see `EMITTER_NOTE`).
const EMITTER: [Col; 11] = [
    Col("path", Tier::Base, Source::Geo),
    Col("vis_f0", Tier::Base, Source::Pix),
    Col("vis_f1", Tier::Base, Source::Pix),
    Col("peak_f", Tier::Base, Source::Geo),
    Col("peak_frag_px", Tier::Base, Source::Pix),
    Col("peak_frag_share", Tier::Base, Source::Pix),
    Col("peak_h_px", Tier::Base, Source::Geo),
    Col("peak_h_subj", Tier::Base, Source::Geo),
    Col("peak_alive", Tier::Full, Source::Geo),
    Col("peak_box", Tier::Full, Source::Geo),
    Col("peak_lum", Tier::Full, Source::Pix),
];
const EMITTER_NOTE: &str = "per emitter over rows f; frag_px = sprite px drawn, overlaps counted (null: mesh particles); vis_f0/f1 = \
     first/last f drawn; peak = f with most frag_px (dry run: most alive); h_subj = h_px / subject box height";
/// One row per row frame `f`, every effect layer together (`FX_NOTE`).
const FX: [&str; 5] = ["cover", "cover_subj", "clip", "rgb", "overdraw"];
const FX_NOTE: &str = "shares 0..1: cover of the frame, cover_subj of the subject box, clip of covered px at white; rgb = mean \
     colour in the cover; overdraw = sprite px / covered px (null with fluid or ghost trails)";

/// Which columns a reply carries: a render (the default set, or all with `full`) or a dry run (every geometric one).
#[derive(Clone, Copy)]
enum Mode {
    Render { full: bool },
    Dry,
}
impl Mode {
    fn keeps(self, c: &Col) -> bool {
        match self {
            Mode::Render { full } => full || c.1 == Tier::Base,
            Mode::Dry => c.2 == Source::Geo,
        }
    }
    /// `cam` and `span.mv`: geometric, left out of a default render reply.
    fn full_geometry(self) -> bool {
        matches!(self, Mode::Render { full: true } | Mode::Dry)
    }
}

/// One listed actor on one frame, from its sample points.
#[derive(Clone, Copy)]
struct Proj {
    /// uv box of the points in front of the eye, unclipped (0,0 = top-left).
    bbox: [f64; 4],
    /// Share of all points inside the frame.
    on: f64,
    centroid: V,
    /// uv of the projected centroid; None behind the eye.
    centre: Option<[f64; 2]>,
}
impl Proj {
    /// `on` x the on-screen part of the box, as a share of the frame.
    fn foot(self) -> f64 {
        let [x0, y0, x1, y1] = self.bbox;
        self.on * (x1.min(1.) - x0.max(0.)).max(0.) * (y1.min(1.) - y0.max(0.)).max(0.)
    }
}
struct ActorRow {
    proj: Proj,
    dist: f64,
    face: f64,
    mv: Option<f64>,
    /// Output-res pixels of the on-screen sample points.
    px: Vec<[usize; 2]>,
    /// head_in, h_frac, fg_cover (`coverage::framing_numbers`, the other listed actors as occluders).
    framing: [Option<f64>; 3],
}
struct EmitterRow {
    id: usize,
    alive: usize,
    dpx: f64,
    bbox: Option<[f64; 4]>,
    /// Output-res pixels of the on-screen centres.
    px: Vec<[usize; 2]>,
}
struct Row {
    f: usize,
    src: u8,
    /// eye, target, vertical fov (deg).
    cam: [f64; 7],
    /// view yaw and pitch (deg, `WORLD`).
    look: [f64; 2],
    /// per listed actor, in or out of view: pelvis (else origin) position and root facing yaw (deg), as rendered.
    place: Vec<[f64; 4]>,
    actors: Vec<Option<ActorRow>>,
    points: Vec<Option<[f64; 3]>>,
    emitters: Vec<EmitterRow>,
}
struct Span {
    off: Vec<[usize; 2]>,
    rest: Vec<[usize; 2]>,
    mv: Option<(f64, usize)>,
}
enum Sheet {
    Off,
    Exists,
    On {
        path: PathBuf,
        cols: usize,
        cell: [usize; 2],
    },
}
type FxMetrics = (f64, Option<f64>, Option<f64>, Option<[f64; 3]>, Option<f64>);

/// Pixel numbers of one row frame.
struct Pixels {
    /// mean, p5, p95, black, white, hf.
    frame: [f64; 6],
    /// s_mean, s_sharp.
    subject: [Option<f64>; 2],
    /// cov, vis per listed actor.
    actors: Vec<[Option<f64>; 2]>,
    /// (listed actor, slot seen instead, share of its on-screen points).
    occ: Vec<(usize, u8, f64)>,
    /// frags, lum per emitter row.
    emitters: Vec<[Option<f64>; 2]>,
    /// cover, cover_subj, clip, rgb, overdraw; None without a frame cover (CPU compositor).
    fx: Option<FxMetrics>,
    cell: Option<Image>,
}
#[derive(Default)]
struct State {
    /// Per frame from `start`: stride-8 luma mean (0..1) and mean |Laplacian| (luma x 255).
    coarse: Vec<Option<[f64; 2]>>,
    rows: Vec<Option<Pixels>>,
}
enum At {
    World(V),
    Bone {
        actor: usize,
        bone: Option<usize>,
        offset: V,
    },
}

pub(super) struct Sensors {
    /// Output width, height in px.
    size: [usize; 2],
    ss: usize,
    start: usize,
    full: bool,
    /// The first listed actor is the report subject.
    subject: bool,
    /// Labels of the listed actors, subject first.
    labels: Vec<String>,
    slots: Vec<Option<u8>>,
    slots_omitted: usize,
    actors_omitted: usize,
    /// (node offset, slot) of every actor with nodes.
    offsets: Vec<(usize, u8)>,
    table: Vec<[f32; 2]>,
    id_max: f32,
    sources: usize,
    /// Emitter id -> (request path, mesh kind).
    paths: Vec<(String, bool)>,
    /// Some effect layer draws: Some(only sprites, so fragments over cover is the overdraw).
    effects: Option<bool>,
    point_ids: Vec<String>,
    rows: Vec<Row>,
    spans: Vec<Span>,
    blend: Option<J>,
    sheet: Sheet,
    state: Mutex<State>,
}

/// Only listed actors share keys with the actors, world.actors and span metadata.
pub(crate) fn check_report_keys(j: &J, labels: &[String]) -> R<()> {
    let report = &j["frames_report"];
    if *report == J::Bool(false) || j["passes"].items().is_ok_and(|p| !p.contains(&st("rgb"))) {
        return Ok(());
    }
    let reserved = |label: &str| matches!(label, "cols" | "screen" | "luma" | "hf");
    if labels.iter().any(|label| reserved(label)) {
        let (_, listed, _) = listed_actors(j, labels, j["camera"]["subject_actor"].opt_u(0)?)?;
        for a in listed {
            if reserved(&labels[a]) {
                return fail(&format!(
                    "actor {a} label '{}' is reserved by frames_report; choose another label",
                    labels[a]
                ));
            }
        }
    }
    for (i, point) in report["points"].list()?.iter().enumerate() {
        if point["id"].s().ok() == Some("cols") {
            return fail(&format!(
                "frames_report.points[{i}].id: 'cols' is reserved; choose another id"
            ));
        }
    }
    Ok(())
}

fn listed_actors(
    j: &J,
    labels: &[String],
    camera_subject: usize,
) -> R<(Option<usize>, Vec<usize>, usize)> {
    let o = &j["frames_report"];
    let subject = if o["subject"] != J::Null {
        Some(actor_ref(&o["subject"], labels, "frames_report.subject")?)
    } else if j["hero_actor"] != J::Null {
        Some(crate::readability::hero_actor(j, labels)?)
    } else {
        (camera_subject < labels.len()).then_some(camera_subject)
    };
    let mut listed: Vec<usize> = subject.into_iter().collect();
    let others = || (0..labels.len()).filter(move |&a| Some(a) != subject);
    let mut actors_omitted = 0;
    let pick = &o["actors"];
    if let J::Arr(items) = pick {
        for (i, v) in items.iter().enumerate() {
            let a = actor_ref(v, labels, &format!("frames_report.actors[{i}]"))?;
            if !listed.contains(&a) {
                listed.push(a);
            }
        }
    } else if *pick == st("all") {
        listed.extend(others());
    } else if *pick == J::Null || *pick == st("auto") {
        listed.extend(others());
        actors_omitted = listed.len().saturating_sub(AUTO_ACTORS);
        listed.truncate(AUTO_ACTORS);
    } else {
        return fail(&format!(
            "frames_report.actors: expected \"auto\", \"all\" or an array of actor labels or indices, got {}",
            pick.got()
        ));
    }
    Ok((subject, listed, actors_omitted))
}

impl Sensors {
    /// None when `frames_report` is false or the shot renders no rgb pass. Job thread.
    pub(super) fn plan(
        j: &J,
        scene: &Scene,
        world: &World,
        vfx: &Vfx,
        cameras: &Views,
        plan: &OutputPlan,
    ) -> R<Option<Self>> {
        let o = match &j["frames_report"] {
            J::Bool(false) => return Ok(None),
            J::Null | J::Bool(true) => &J::Null,
            v @ J::Obj(_) => v,
            v => {
                return fail(&format!(
                    "frames_report: expected boolean or object, got {}",
                    v.got()
                ));
            }
        };
        if !scene.names.iter().any(|n| n == "rgb") {
            return Ok(None);
        }
        let (labels, fps, views) = (&scene.labels, scene.fps, &cameras.views);
        let World {
            ref clock,
            start,
            end,
            ..
        } = *world;
        let count = end - start + 1;
        let size = [scene.w, scene.h];

        let (subject, listed, actors_omitted) = listed_actors(j, labels, cameras.subject)?;

        let mut front = vec![V(0., 0., 1.); labels.len()];
        if o["front"] != J::Null {
            for (key, v) in o["front"].obj()? {
                let field = format!("frames_report.front.{key}");
                let a = crate::shot_world::actor_index(labels, key)
                    .map_err(|e| format!("{field}: {e}"))?;
                let [x, y, z] = v.numbers::<3>().map_err(|e| format!("{field}: {e}"))?;
                let flat = V(x, 0., z);
                if flat.len() < 1e-9 {
                    return fail(&format!(
                        "{field}: [{x}, {y}, {z}] has no horizontal part; give a non-zero x or z"
                    ));
                }
                front[a] = flat.unit();
            }
        }

        let mut points: Vec<(String, At)> = Vec::new();
        for (i, p) in o["points"].list()?.iter().enumerate() {
            let field = format!("frames_report.points[{i}]");
            let id = p["id"].s().map_err(|e| format!("{field}.id: {e}"))?;
            if points.iter().any(|(k, _)| k == id) {
                return fail(&format!("{field}.id: '{id}' is already used"));
            }
            let pos = match &p["pos"] {
                J::Null => None,
                v => Some(V::from(
                    v.numbers::<3>().map_err(|e| format!("{field}.pos: {e}"))?,
                )),
            };
            let at = match &p["actor"] {
                J::Null if p["bone"] != J::Null => {
                    return fail(&format!("{field}.bone: give actor with bone"));
                }
                J::Null => At::World(pos.ok_or(format!("{field}: give pos or actor"))?),
                v => {
                    let actor = actor_ref(v, labels, &format!("{field}.actor"))?;
                    let bone = scene
                        .resolve_bone(actor, p["bone"].s().ok())
                        .map_err(|e| format!("{field}.bone: {e}"))?;
                    At::Bone {
                        actor,
                        bone,
                        offset: pos.unwrap_or_default(),
                    }
                }
            };
            points.push((id.to_owned(), at));
        }

        let mut requested = Vec::new();
        for (i, f) in o["frames"].list()?.iter().enumerate() {
            let f = f
                .u()
                .map_err(|e| format!("frames_report.frames[{i}]: {e}"))?;
            if !(start..=end).contains(&f) {
                return fail(&format!(
                    "frames_report.frames[{i}]: {f} is outside the shot frames {start}..={end}"
                ));
            }
            requested.push(f);
        }

        let sheet_req = &o["sheet"];
        let wanted = match sheet_req {
            J::Null => {
                count >= SHEET_FRAMES
                    && matches!(
                        plan.frames,
                        Some(Frames::Video(_) | Frames::Sequence { .. })
                    )
            }
            J::Bool(b) => *b,
            J::Obj(_) => true,
            v => {
                return fail(&format!(
                    "frames_report.sheet: expected boolean or object, got {}",
                    v.got()
                ));
            }
        };
        let sheet = match &plan.frames {
            Some(frames) if wanted => {
                let (width, cols) = (
                    sheet_req["width"].opt_u(SHEET_WIDTH)?,
                    sheet_req["cols"].opt_u(SHEET_COLS)?,
                );
                // the schema keeps cols >= 1
                if width < cols {
                    return fail(&format!(
                        "frames_report.sheet.width: {width} px over cols {cols} leaves no pixel per cell; give width >= cols"
                    ));
                }
                let cw = scene.w.min(width / cols);
                let ch = ((cw * scene.h) as f64 / scene.w as f64).round().max(1.) as usize;
                let path = sheet_path(plan.out, matches!(frames, Frames::Sequence { .. }));
                if path.exists() {
                    Sheet::Exists
                } else {
                    Sheet::On {
                        path,
                        cols,
                        cell: [cw, ch],
                    }
                }
            }
            _ => Sheet::Off,
        };

        let starts = node_starts(&scene.actors);
        let mut table = Vec::new();
        let slots: Vec<Option<u8>> = listed
            .iter()
            .map(|&a| {
                let (lo, hi) = (starts[a], starts[a + 1]);
                (hi > lo && hi <= ID_WRAP && table.len() < SLOTS).then(|| {
                    table.push([(lo + 1) as f32, hi as f32]);
                    table.len() as u8
                })
            })
            .collect();
        let slots_omitted = listed
            .iter()
            .zip(&slots)
            .filter(|&(&a, s)| s.is_none() && starts[a + 1] > starts[a])
            .count();
        let offsets = (0..scene.actors.len())
            .filter(|&a| starts[a + 1] > starts[a])
            .map(|a| {
                let slot = listed.iter().position(|&l| l == a).and_then(|k| slots[k]);
                (starts[a], slot.unwrap_or(SLOT_OTHER))
            })
            .collect();

        let framing = |f| {
            listed
                .iter()
                .map(|&a| {
                    let actor = &scene.actors[a];
                    super::actor_framing_at(actor, f, start, fps, clock, per_mesh(actor))
                })
                .collect::<Vec<_>>()
        };
        // A still always has one report row. Drawn.body uses the same visible meshes,
        // stride and placement as samples(), so that row can also supply the projection.
        let mut still = None;
        let workspace = listed.len().max(1) * SAMPLES * 64;
        let pre: Vec<Vec<(Option<Proj>, bool)>> = if count == 1 {
            let mut row = Vec::with_capacity(listed.len());
            crate::parallel::ordered(
                1,
                workspace,
                |_| Ok(framing(start)),
                |_, drawn| {
                    let t = clock.at(start as f64 / fps);
                    for (&a, pose) in listed.iter().zip(&drawn) {
                        let proj = project(&views[0], &pose.geometry.body);
                        row.push((proj, scene.actors[a].timeline.bind_pose_at(t)));
                    }
                    still = Some(drawn);
                    Ok(())
                },
            )?;
            vec![row]
        } else {
            crate::parallel::collect(count, workspace, |i| {
                let f = start + i;
                let t = clock.at(f as f64 / fps);
                Ok(listed
                    .iter()
                    .map(|&a| {
                        let actor = &scene.actors[a];
                        let proj = project(&views[i], &samples(actor, world, fps, f));
                        (proj, actor.timeline.bind_pose_at(t))
                    })
                    .collect())
            })?
        };
        let (_, radius) = bounds_sphere(scene.lo, scene.hi);
        let cuts: Vec<bool> = (0..count)
            .map(|i| i > 0 && is_camera_cut(&views[i - 1], &views[i], radius))
            .collect();
        let mv = |i: usize, k: usize| -> Option<f64> {
            if i == 0 || cuts[i] {
                return None;
            }
            let (a, b) = (pre[i - 1][k].0?.centre?, pre[i][k].0?.centre?);
            Some(((b[0] - a[0]) * size[0] as f64).hypot((b[1] - a[1]) * size[1] as f64))
        };
        let spans: Vec<Span> = (0..listed.len())
            .map(|k| Span {
                off: ranges(start, pre.iter().map(|r| r[k].0.is_none_or(|p| p.on == 0.))),
                rest: ranges(start, pre.iter().map(|r| r[k].1)),
                mv: (1..count)
                    .filter_map(|i| mv(i, k).filter(|&v| v > 0.).map(|v| (v, start + i)))
                    .fold(None, |best: Option<(f64, usize)>, cur| {
                        if best.is_some_and(|b| b.0 >= cur.0) {
                            best
                        } else {
                            Some(cur)
                        }
                    }),
            })
            .collect();

        let row_count = o["rows"].opt_u(ROWS)?;
        let mut picked: Vec<(usize, u8)> = even_rows(start, end, row_count)
            .into_iter()
            .map(|f| (f, b'e'))
            .collect();
        if o["rows"] != J::Null && picked.len() < row_count {
            crate::system::adjusted(
                "frames_report.rows",
                num(row_count),
                num(picked.len()),
                "frame_count",
            );
        }
        let mut events: Vec<(usize, u8)> = (0..count)
            .filter(|&i| cuts[i])
            .map(|i| (start + i, b'c'))
            .collect();
        events.extend(vfx.effects.impacts.iter().map(|im| (im.start_frame, b'i')));
        if let Some(triggers) = vfx.effects.trigger_summary() {
            for t in triggers.items()? {
                if let Some(f) = t["fired_frames"].items()?.first() {
                    events.push((f.u()?, b't'));
                }
            }
        }
        events.extend(
            world
                .world_fx
                .events
                .iter()
                .filter(|e| e.enter)
                .map(|e| (e.frame, b'p')),
        );
        events.retain(|e| (start..=end).contains(&e.0));
        events.sort_unstable();
        snap(&mut picked, &events);
        let mut add = |f: usize, src: u8| {
            if !picked.iter().any(|r| r.0 == f) {
                picked.push((f, src));
            }
        };
        for f in requested {
            add(f, b'k');
        }
        if opt_flag(&o["extremes"], true)? && row_count > 1 && subject.is_some() {
            let foot = |i: usize| pre[i][0].0.map_or(0., Proj::foot);
            if let Some(i) = (0..count).min_by(|&a, &b| foot(a).total_cmp(&foot(b))) {
                add(start + i, b's');
            }
            if let Some((_, f)) = spans[0].mv {
                add(f, b'm');
            }
        }
        picked.sort_unstable();

        let sources = if opt_flag(&o["emitters"], true)? {
            vfx.effects.emitter_count()
        } else {
            0
        };
        let paths = match (sources, vfx.effects.emitter_summary(start, end, fps, clock)) {
            (1.., Some(rows)) => rows
                .items()?
                .iter()
                .map(|r| Ok((r["path"].s()?.to_owned(), r["kind"] == st("mesh"))))
                .collect::<R<Vec<_>>>()?,
            _ => Vec::new(),
        };
        let sprites_only = vfx.fluid.layers.is_empty() && vfx.effects.ghost_trails.is_empty();
        let effects = (vfx.effects.emitter_count() > 0 || !sprites_only).then_some(sprites_only);
        let rows = picked
            .into_iter()
            .map(|(f, src)| {
                let (i, view) = (f - start, &views[f - start]);
                let drawn = still.take().unwrap_or_else(|| framing(f));
                let actors = listed
                    .iter()
                    .zip(&pre[i])
                    .enumerate()
                    .map(|(k, (&a, &(proj, _)))| {
                        // no sample inside the frame (beside, behind or far off): no row, as `span.off`
                        let proj = proj.filter(|p| p.on > 0.)?;
                        let place = drawn[k].place;
                        // the eye in the actor root frame
                        let c = place.inv_dir(view.eye - place.1);
                        let right = V::Y.cross(front[a]);
                        let others: Vec<&crate::coverage::Drawn> = (0..listed.len())
                            .filter(|&b| b != k)
                            .map(|b| &drawn[b].geometry)
                            .collect();
                        Some(ActorRow {
                            proj,
                            dist: (view.eye - proj.centroid).len(),
                            face: c.dot(right).atan2(c.dot(front[a])).to_degrees(),
                            mv: mv(i, k),
                            px: on_screen(view, &drawn[k].geometry.body, size),
                            framing: crate::coverage::framing_numbers(
                                view,
                                &drawn[k].geometry,
                                &others,
                            ),
                        })
                    })
                    .collect();
                let points = points
                    .iter()
                    .map(|(_, at)| {
                        let v = view.space(point_at(scene, world, at, f));
                        (v.2 > view.near).then(|| {
                            let s = view.project(v);
                            [s.0 / view.w as f64, s.1 / view.h as f64, v.2]
                        })
                    })
                    .collect();
                let emitters = if sources == 0 {
                    Vec::new()
                } else {
                    emitter_rows(view, vfx.effects.sources_at(i), size)
                };
                let place = listed
                    .iter()
                    .zip(&drawn)
                    .map(|(&a, pose)| {
                        let p = pose.anchor;
                        let h = pose.place.dir(front[a]);
                        [p.0, p.1, p.2, h.0.atan2(h.2).to_degrees()]
                    })
                    .collect();
                let (eye, aim) = (view.eye, view.target);
                // the view direction: forward = up x right
                let fw = view.up.cross(view.right);
                Row {
                    f,
                    src,
                    cam: [eye.0, eye.1, eye.2, aim.0, aim.1, aim.2, view.fov],
                    look: [
                        fw.0.atan2(fw.2).to_degrees(),
                        fw.1.clamp(-1., 1.).asin().to_degrees(),
                    ],
                    place,
                    actors,
                    points,
                    emitters,
                }
            })
            .collect::<Vec<_>>();

        let state = State {
            coarse: vec![None; count],
            rows: rows.iter().map(|_| None).collect(),
        };
        Ok(Some(Self {
            size,
            ss: scene.film.ss,
            start,
            full: opt_flag(&o["full"], false)?,
            subject: subject.is_some(),
            labels: listed.iter().map(|&a| labels[a].clone()).collect(),
            slots,
            slots_omitted,
            actors_omitted,
            offsets,
            table,
            id_max: starts[scene.actors.len()].min(ID_WRAP) as f32,
            sources,
            paths,
            effects,
            point_ids: points.into_iter().map(|(id, _)| id).collect(),
            rows,
            spans,
            blend: blend_table(scene),
            sheet,
            state: Mutex::new(state),
        }))
    }

    pub(super) fn is_row(&self, frame: usize) -> bool {
        self.rows.binary_search_by_key(&frame, |r| r.f).is_ok()
    }

    pub(super) fn slot_of_offset(&self, node_offset: usize) -> u8 {
        self.offsets
            .iter()
            .find(|o| o.0 == node_offset)
            .map_or(SLOT_ENV, |o| o.1)
    }

    pub(super) fn slot_ids(&self) -> (Vec<[f32; 2]>, f32) {
        (self.table.clone(), self.id_max)
    }

    pub(super) fn source_count(&self) -> usize {
        self.sources
    }

    /// Any thread. `slots` (output res) and `frags` (per emitter id, render res) are empty off-row; `slots` also on
    /// the GPU, whose pixel columns are then unmeasured. `cover` (output res, nonzero = an effect covers the pixel)
    /// is empty without a frame cover.
    pub(super) fn record(
        &self,
        frame: usize,
        rgb: &Image,
        slots: &[u8],
        frags: &[u32],
        cover: &[u8],
    ) -> R<()> {
        let [w, h] = self.size;
        if [rgb.w, rgb.h] != self.size || !(slots.is_empty() || slots.len() == w * h) {
            return fail(&format!(
                "frames_report: frame {frame} arrived as {}x{} with {} slots; expected the {w}x{h} output",
                rgb.w,
                rgb.h,
                slots.len()
            ));
        }
        let coarse = coarse(rgb);
        let row = self
            .rows
            .binary_search_by_key(&frame, |r| r.f)
            .ok()
            .map(|k| (k, self.measure(&self.rows[k], rgb, slots, frags, cover)));
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.coarse[frame - self.start] = Some(coarse);
        if let Some((k, pixels)) = row {
            state.rows[k] = Some(pixels);
        }
        Ok(())
    }

    /// The report and the staged sheet. Job thread, after the last `record`.
    pub(super) fn finish(mut self) -> R<(J, Option<(String, Sealed)>)> {
        let state = std::mem::take(self.state.get_mut().unwrap_or_else(PoisonError::into_inner));
        let report = self.report(Some(&state));
        let Sheet::On {
            ref path,
            cols,
            cell: [cw, ch],
        } = self.sheet
        else {
            return Ok((report, None));
        };
        let (w, h) = (cols * cw, self.rows.len().div_ceil(cols) * ch);
        let mut sheet = Image {
            w,
            h,
            rgb: vec![0; w * h * 3],
        };
        let height = (ch / 12).max(12);
        for (k, (row, pixels)) in self.rows.iter().zip(&state.rows).enumerate() {
            let (x, y) = (k % cols * cw, k / cols * ch);
            if let Some(cell) = pixels.as_ref().and_then(|p| p.cell.as_ref()) {
                sheet.paste(x, y, cell);
            }
            let label = format!("f{}{}", row.f, char::from(row.src));
            let bw = ((label.len() as f64 * 0.6 * height as f64) as usize + 4).min(cw);
            for line in y..y + (height + 2).min(ch) {
                sheet.rgb[(line * w + x) * 3..(line * w + x + bw) * 3].fill(0);
            }
            crate::text::sized(&mut sheet, x + 2, y + 1, &label, height);
        }
        let staged = sheet.staged(path, None)?.seal()?;
        Ok((report, Some((path.to_string_lossy().into_owned(), staged))))
    }

    /// Dry-run preview: the geometric columns, plus `ovl` rows `[f, near, far, frac]` (share of the far actor's
    /// on-screen points inside the near actor's box).
    pub(super) fn dry(&self) -> J {
        let mut out = self.report(None);
        let mut ovl = Vec::new();
        for row in &self.rows {
            for (a, ga) in row.actors.iter().enumerate() {
                for (b, gb) in row.actors.iter().enumerate().skip(a + 1) {
                    let (Some(ga), Some(gb)) = (ga, gb) else {
                        continue;
                    };
                    let ((near, gn), (far, gf)) = if ga.dist <= gb.dist {
                        ((a, ga), (b, gb))
                    } else {
                        ((b, gb), (a, ga))
                    };
                    let [x0, y0, x1, y1] = gn.proj.bbox;
                    let inside = gf
                        .px
                        .iter()
                        .filter(|p| {
                            let u = (p[0] as f64 + 0.5) / self.size[0] as f64;
                            let v = (p[1] as f64 + 0.5) / self.size[1] as f64;
                            (x0..=x1).contains(&u) && (y0..=y1).contains(&v)
                        })
                        .count();
                    if inside > 0 {
                        ovl.push(arr([
                            num(row.f),
                            st(&self.labels[near]),
                            st(&self.labels[far]),
                            J::Num(sig(inside as f64 / gf.px.len() as f64, 2)),
                        ]));
                    }
                }
            }
        }
        if !ovl.is_empty() {
            out["ovl"] = arr(ovl);
        }
        out
    }

    fn measure(&self, row: &Row, rgb: &Image, slots: &[u8], frags: &[u32], cover: &[u8]) -> Pixels {
        let (w, h) = (rgb.w, rgb.h);
        let (pixels, _) = rgb.rgb.as_chunks::<3>();
        let luma: Vec<u8> = pixels.iter().map(|p| luma8(p)).collect();
        let total = luma.len().max(1) as f64;
        let mut hist = [0usize; 256];
        let (mut black, mut white) = (0usize, 0usize);
        for (p, &l) in pixels.iter().zip(&luma) {
            hist[l as usize] += 1;
            black += usize::from(weighted(p) <= BLACK);
            white += usize::from(p.iter().all(|&c| c >= WHITE));
        }
        let mean = luma.iter().map(|&l| l as u64).sum::<u64>() as f64 / total / 255.;
        let pct = |q: f64| {
            let need = ((q * total).ceil() as usize).max(1);
            let mut seen = 0;
            hist.iter()
                .position(|&c| {
                    seen += c;
                    seen >= need
                })
                .unwrap_or(255) as f64
                / 255.
        };
        let subject = if self.subject && !slots.is_empty() {
            self.slots[0]
        } else {
            None
        };
        let (mut lap, mut s_lap, mut s_in) = (0u64, 0u64, 0usize);
        for y in 1..h.saturating_sub(1) {
            for x in 1..w.saturating_sub(1) {
                let i = y * w + x;
                let c = (4 * luma[i] as i32
                    - luma[i - 1] as i32
                    - luma[i + 1] as i32
                    - luma[i - w] as i32
                    - luma[i + w] as i32)
                    .unsigned_abs() as u64;
                lap += c;
                if subject.is_some_and(|s| slots[i] == s) {
                    s_lap += c;
                    s_in += 1;
                }
            }
        }
        let interior = (w.saturating_sub(2) * h.saturating_sub(2)).max(1) as f64;
        let mut counts = [0usize; 256];
        let mut s_sum = 0u64;
        for (&s, &l) in slots.iter().zip(&luma) {
            counts[s as usize] += 1;
            if Some(s) == subject {
                s_sum += l as u64;
            }
        }
        let s_n = subject.map_or(0, |s| counts[s as usize]);
        // the slot byte under a pixel, or whether `slot` is in its 3x3 neighbourhood
        let at = |p: [usize; 2]| slots[p[1] * w + p[0]];
        let near = |p: [usize; 2], slot: u8| {
            (p[1].saturating_sub(1)..=(p[1] + 1).min(h - 1)).any(|y| {
                (p[0].saturating_sub(1)..=(p[0] + 1).min(w - 1)).any(|x| slots[y * w + x] == slot)
            })
        };
        let mut occ = Vec::new();
        let actors = row
            .actors
            .iter()
            .zip(&self.slots)
            .enumerate()
            .map(|(k, (geo, &slot))| {
                let Some(slot) = slot.filter(|_| !slots.is_empty()) else {
                    return [None; 2];
                };
                let vis = geo.as_ref().filter(|g| !g.px.is_empty()).map(|g| {
                    let mut by = [0usize; 256];
                    let mut seen = 0usize;
                    for &p in &g.px {
                        if near(p, slot) {
                            seen += 1;
                        } else {
                            by[at(p) as usize] += 1;
                        }
                    }
                    let len = g.px.len() as f64;
                    // slot 0 (nothing opaque drawn there) names no occluder
                    occ.extend(
                        by.iter()
                            .enumerate()
                            .skip(1)
                            .filter(|(_, c)| **c > 0)
                            .map(|(v, &c)| (k, v as u8, c as f64 / len)),
                    );
                    seen as f64 / len
                });
                [Some(counts[slot as usize] as f64 / total), vis]
            })
            .collect();
        let emitters = row
            .emitters
            .iter()
            .map(|e| {
                let frags = if self.paths.get(e.id).is_some_and(|p| p.1) {
                    None
                } else {
                    frags
                        .get(e.id)
                        .map(|&c| c as f64 / (self.ss * self.ss) as f64)
                };
                let lum = (!e.px.is_empty()).then(|| {
                    e.px.iter()
                        .map(|&p| luma[p[1] * w + p[0]] as f64)
                        .sum::<f64>()
                        / e.px.len() as f64
                        / 255.
                });
                [frags, lum]
            })
            .collect();
        Pixels {
            frame: [
                mean,
                pct(0.05),
                pct(0.95),
                black as f64 / total,
                white as f64 / total,
                lap as f64 / interior,
            ],
            subject: [
                (s_n > 0).then(|| s_sum as f64 / s_n as f64 / 255.),
                (s_in > 0).then(|| s_lap as f64 / s_in as f64),
            ],
            actors,
            occ,
            emitters,
            fx: self.fx(row, rgb, frags, cover),
            cell: match self.sheet {
                Sheet::On { cell: [cw, ch], .. } => Some(downscale(rgb, cw, ch)),
                _ => None,
            },
        }
    }

    /// The occluder name of a slot byte.
    fn by(&self, slot: u8) -> &str {
        match slot {
            0 => "empty",
            SLOT_ENV => "env",
            s => self
                .slots
                .iter()
                .position(|&x| x == Some(s))
                .map_or("other", |k| &self.labels[k]),
        }
    }

    /// The report; `pixels` (row pixels, per-frame coarse luma) only after a render.
    fn report(&self, pixels: Option<&State>) -> J {
        let mode = match pixels {
            Some(_) => Mode::Render { full: self.full },
            None => Mode::Dry,
        };
        let px = |k: usize| pixels.and_then(|p| p.rows[k].as_ref());
        let mut out = obj([
            ("f", arr(self.rows.iter().map(|r| num(r.f)))),
            (
                "src",
                st(&self
                    .rows
                    .iter()
                    .map(|r| char::from(r.src))
                    .collect::<String>()),
            ),
        ]);
        if self.subject {
            out["subject"] = st(&self.labels[0]);
        }
        if pixels.is_some() {
            let (cols, keep) = kept(&FRAME, mode);
            let rows = (0..self.rows.len()).map(|k| {
                px(k).map_or(J::Null, |p| {
                    let [mean, p5, p95, black, white, hf] = p.frame;
                    let [s_mean, s_sharp] = p.subject;
                    pick(
                        vec![
                            J::Num(dp(mean, 2)),
                            J::Num(dp(p5, 2)),
                            J::Num(dp(p95, 2)),
                            J::Num(sig(black, 2)),
                            J::Num(sig(white, 2)),
                            J::Num(sig(hf, 2)),
                            n(s_mean.map(|x| dp(x, 2))),
                            n(s_sharp.map(|x| sig(x, 2))),
                        ],
                        &keep,
                    )
                })
            });
            out["frame"] = obj([("cols", cols), ("rows", arr(rows))]);
        }
        if mode.full_geometry() {
            out["cam"] = self.cam();
        }
        if !self.labels.is_empty() {
            // pixel columns no row measured (no slot bits) are left out, not reported as 0 or null
            let measured = (0..self.rows.len())
                .any(|r| px(r).is_some_and(|p| p.actors.iter().any(|a| a[0].is_some())));
            // so are framing columns null on every row (one actor: fg_cover; no head role: head_in)
            let framed = |i: usize| {
                self.rows
                    .iter()
                    .any(|r| r.actors.iter().flatten().any(|g| g.framing[i].is_some()))
            };
            let keep: Vec<bool> = ACTOR
                .iter()
                .map(|c| {
                    let any = match c.0 {
                        "head_in" => framed(0),
                        "h_frac" => framed(1),
                        "fg_cover" => framed(2),
                        _ => measured || c.2 != Source::Pix,
                    };
                    mode.keeps(c) && any
                })
                .collect();
            let cols = arr(ACTOR
                .iter()
                .zip(&keep)
                .filter(|(_, k)| **k)
                .map(|(c, _)| st(c.0)));
            let mut actors = obj([("cols", cols), ("screen", st(SCREEN))]);
            for (k, label) in self.labels.iter().enumerate() {
                let rows = self.rows.iter().enumerate().map(|(r, row)| {
                    let Some(g) = &row.actors[k] else {
                        return J::Null;
                    };
                    let [cov, vis] = px(r).map_or([None; 2], |p| p.actors[k]);
                    // the part in the frame: a point just in front of the eye projects without bound
                    let [x0, y0, x1, y1] = g.proj.bbox.map(|x| dp(x.clamp(0., 1.), 2));
                    let [hd, h, fg] = g.framing.map(|x| n(x.map(|x| sig(x, 2))));
                    pick(
                        vec![
                            J::Num(x0),
                            J::Num(y0),
                            J::Num(x1),
                            J::Num(y1),
                            n(cov.map(|x| sig(x, 2))),
                            J::Num(sig(g.proj.on, 2)),
                            n(vis.map(|x| sig(x, 2))),
                            J::Num(sig(g.dist, 3)),
                            J::Num(g.face.round() + 0.),
                            n(g.mv.map(|x| dp(x, 1))),
                            hd,
                            h,
                            fg,
                        ],
                        &keep,
                    )
                });
                actors[label.as_str()] = arr(rows);
            }
            out["actors"] = actors;
        }
        // world space on every row, in view or not
        let m = |p: &[f64]| nums(p.iter().map(|&x| dp(x, 2)));
        let deg = |x: f64| J::Num(x.round() + 0.);
        let cam = self
            .rows
            .iter()
            .map(|r| arr([m(&r.cam[..3]), deg(r.look[0]), deg(r.look[1])]));
        let mut world = obj([
            ("axes", st(WORLD)),
            (
                "cam",
                obj([
                    ("cols", arr(["eye_m", "yaw_deg", "pitch_deg"].map(st))),
                    ("rows", arr(cam)),
                ]),
            ),
        ]);
        if !self.labels.is_empty() {
            let mut actors = obj([("cols", arr(["pos_m", "yaw_deg"].map(st)))]);
            for (k, label) in self.labels.iter().enumerate() {
                let rows = self
                    .rows
                    .iter()
                    .map(|r| arr([m(&r.place[k][..3]), deg(r.place[k][3])]));
                actors[label.as_str()] = arr(rows);
            }
            world["actors"] = actors;
        }
        out["world"] = world;
        if let Some(State { rows, .. }) = pixels {
            let mut occ = Vec::new();
            for (row, p) in self.rows.iter().zip(rows) {
                for &(k, by, frac) in p.iter().flat_map(|p| &p.occ) {
                    occ.push(arr([
                        num(row.f),
                        st(&self.labels[k]),
                        st(self.by(by)),
                        J::Num(sig(frac, 2)),
                    ]));
                }
            }
            if !occ.is_empty() {
                out["occ"] = arr(occ);
            }
        }
        self.effect_tables(&mut out, mode, px);
        if !self.point_ids.is_empty() {
            let mut points = obj([("cols", arr(["u", "v", "depth"].map(st)))]);
            for (k, id) in self.point_ids.iter().enumerate() {
                points[id.as_str()] = arr(self.rows.iter().map(|r| {
                    r.points[k].map_or(J::Null, |[u, v, d]| nums([dp(u, 3), dp(v, 3), sig(d, 3)]))
                }));
            }
            out["points"] = points;
        }
        if let Some(b) = &self.blend {
            out["blend"] = b.clone();
        }
        let mut span = obj([]);
        if let Some(State { coarse, .. }) = pixels {
            let mut ext: [Option<(f64, usize)>; 3] = [None; 3];
            for (i, c) in coarse.iter().enumerate() {
                let Some([m, hf]) = *c else { continue };
                let f = self.start + i;
                for (slot, v, lower) in [(0, m, true), (1, m, false), (2, hf, false)] {
                    let e = &mut ext[slot];
                    if e.is_none_or(|b| if lower { v < b.0 } else { v > b.0 }) {
                        *e = Some((v, f));
                    }
                }
            }
            if let [Some(lo), Some(hi), Some(hf)] = ext {
                span["luma"] = nums([dp(lo.0, 2), lo.1 as f64, dp(hi.0, 2), hi.1 as f64]);
                span["hf"] = nums([sig(hf.0, 2), hf.1 as f64]);
            }
        }
        let frames = |r: &[[usize; 2]]| arr(r.iter().map(|&[a, b]| arr([num(a), num(b)])));
        for (label, s) in self.labels.iter().zip(&self.spans) {
            let mut e = obj([]);
            if !s.off.is_empty() {
                e["off"] = frames(&s.off);
            }
            if !s.rest.is_empty() {
                e["rest"] = frames(&s.rest);
            }
            if mode.full_geometry()
                && let Some((v, f)) = s.mv
            {
                e["mv"] = nums([dp(v, 1), f as f64]);
            }
            if e != obj([]) {
                span[label.as_str()] = e;
            }
        }
        if span != obj([]) {
            out["span"] = span;
        }
        if self.actors_omitted > 0 {
            out["actors_omitted"] = num(self.actors_omitted);
        }
        if self.slots_omitted > 0 {
            out["slots_omitted"] = num(self.slots_omitted);
        }
        if matches!(self.sheet, Sheet::Exists) {
            out["sheet_skip"] = st("exists");
        }
        out
    }

    /// Camera rows where eye or target moved more than 1e-4 of the eye-target distance, or vfov more than
    /// 0.01 deg, since the last listed row.
    fn cam(&self) -> J {
        let (mut f, mut rows, mut last): (Vec<J>, Vec<J>, Option<[f64; 7]>) =
            (Vec::new(), Vec::new(), None);
        for r in &self.rows {
            let c = r.cam;
            let (eye, target) = (V(c[0], c[1], c[2]), V(c[3], c[4], c[5]));
            let moved = last.is_none_or(|p| {
                let tol = 1e-4 * (target - eye).len();
                (eye - V(p[0], p[1], p[2])).len() > tol
                    || (target - V(p[3], p[4], p[5])).len() > tol
                    || (c[6] - p[6]).abs() > 0.01
            });
            if moved {
                f.push(num(r.f));
                rows.push(nums(c[..6].iter().map(|&x| sig(x, 3)).chain([dp(c[6], 1)])));
                last = Some(c);
            }
        }
        obj([
            (
                "cols",
                arr(["x", "y", "z", "tx", "ty", "tz", "vfov"].map(st)),
            ),
            ("f", arr(f)),
            ("rows", arr(rows)),
        ])
    }
}

/// `<output without extension>.sheet.png`; a png_seq folder (`is_dir`): `<folder>.sheet.png` beside it.
pub(crate) fn sheet_path(output: &Path, is_dir: bool) -> PathBuf {
    if is_dir {
        let name = output.file_name().unwrap_or_default().to_string_lossy();
        output.with_file_name(format!("{name}.sheet.png"))
    } else {
        output.with_extension("sheet.png")
    }
}

/// Per frame (`views[i]` is frame `world.start + i`) and per entry of `actors`: the uv box `[x0, y0, x1, y1]` of the
/// actor's projected sample points (unclipped, 0,0 = top-left); `[inf, inf, -inf, -inf]` when no point is in front
/// of the eye.
pub(super) fn screen_boxes(
    scene: &Scene,
    world: &World,
    views: &[View],
    actors: &[usize],
) -> R<Vec<Vec<[f32; 4]>>> {
    crate::parallel::collect(views.len(), actors.len().max(1) * SAMPLES * 64, |i| {
        Ok(actors
            .iter()
            .map(|&a| {
                let pts = samples(&scene.actors[a], world, scene.fps, world.start + i);
                project(&views[i], &pts).map_or(
                    [
                        f32::INFINITY,
                        f32::INFINITY,
                        f32::NEG_INFINITY,
                        f32::NEG_INFINITY,
                    ],
                    |p| p.bbox.map(|x| x as f32),
                )
            })
            .collect())
    })
}

fn samples(a: &Actor, world: &World, fps: f64, f: usize) -> Vec<V> {
    actor_samples_at(a, f, world.start, fps, &world.clock, per_mesh(a))
}

/// Samples per mesh: about `SAMPLES` per actor.
fn per_mesh(a: &Actor) -> usize {
    (SAMPLES / a.model.meshes.len().max(1)).max(4)
}

fn in_frame(u: f64, v: f64) -> bool {
    (0.0..1.0).contains(&u) && (0.0..1.0).contains(&v)
}

/// Output-res pixel under uv, None outside the frame.
fn pixel(u: f64, v: f64, size: [usize; 2]) -> Option<[usize; 2]> {
    in_frame(u, v).then(|| {
        [
            ((u * size[0] as f64) as usize).min(size[0] - 1),
            ((v * size[1] as f64) as usize).min(size[1] - 1),
        ]
    })
}

/// World points `pts` seen through `view` (render res); None when none is in front of the eye.
fn project(view: &View, pts: &[V]) -> Option<Proj> {
    let (sw, sh) = (view.w as f64, view.h as f64);
    let (mut lo, mut hi) = ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]);
    let (mut front, mut inside, mut sum) = (0usize, 0usize, V::default());
    for &p in pts {
        sum = sum + p;
        let v = view.space(p);
        if v.2 <= view.near {
            continue;
        }
        front += 1;
        let s = view.project(v);
        let uv = [s.0 / sw, s.1 / sh];
        for k in 0..2 {
            lo[k] = lo[k].min(uv[k]);
            hi[k] = hi[k].max(uv[k]);
        }
        inside += usize::from(in_frame(uv[0], uv[1]));
    }
    if front == 0 {
        return None;
    }
    let centroid = sum * (1. / pts.len() as f64);
    let c = view.space(centroid);
    Some(Proj {
        bbox: [lo[0], lo[1], hi[0], hi[1]],
        on: inside as f64 / pts.len() as f64,
        centroid,
        centre: (c.2 > view.near).then(|| {
            let s = view.project(c);
            [s.0 / sw, s.1 / sh]
        }),
    })
}

/// Output-res pixels of the points of `pts` inside the frame.
fn on_screen(view: &View, pts: &[V], size: [usize; 2]) -> Vec<[usize; 2]> {
    pts.iter()
        .filter_map(|&p| {
            let v = view.space(p);
            if v.2 <= view.near {
                return None;
            }
            let s = view.project(v);
            pixel(s.0 / view.w as f64, s.1 / view.h as f64, size)
        })
        .collect()
}

/// Per emitter id with particles: count, on-screen centres, largest diameter in output px, uv box of centres +-
/// projected radius. `sources` = (emitter id, centre, radius m).
fn emitter_rows(view: &View, sources: Vec<(u32, V, f64)>, size: [usize; 2]) -> Vec<EmitterRow> {
    let (sw, sh) = (view.w as f64, view.h as f64);
    let mut by_id: BTreeMap<usize, EmitterRow> = BTreeMap::new();
    for (id, c, r) in sources {
        let id = id as usize;
        let e = by_id.entry(id).or_insert_with(|| EmitterRow {
            id,
            alive: 0,
            dpx: 0.,
            bbox: None,
            px: Vec::new(),
        });
        e.alive += 1;
        let v = view.space(c);
        if v.2 <= view.near {
            continue;
        }
        let s = view.project(v);
        let rpx = r * view.focal / if view.ortho { 1. } else { v.2 };
        e.dpx = e.dpx.max(2. * rpx * size[0] as f64 / sw);
        let b = [
            (s.0 - rpx) / sw,
            (s.1 - rpx) / sh,
            (s.0 + rpx) / sw,
            (s.1 + rpx) / sh,
        ];
        e.bbox = Some(e.bbox.map_or(b, |o| {
            [
                o[0].min(b[0]),
                o[1].min(b[1]),
                o[2].max(b[2]),
                o[3].max(b[3]),
            ]
        }));
        e.px.extend(pixel(s.0 / sw, s.1 / sh, size));
    }
    by_id.into_values().collect()
}

impl Sensors {
    /// cover, cover_subj, clip, rgb, overdraw of one row frame from its cover (see `FX_NOTE`).
    fn fx(&self, row: &Row, rgb: &Image, frags: &[u32], cover: &[u8]) -> Option<FxMetrics> {
        let sprites_only = self.effects?;
        let [w, h] = self.size;
        if cover.len() != w * h {
            return None;
        }
        // the subject box in output px, clipped to the frame
        let subj = row
            .actors
            .first()
            .and_then(Option::as_ref)
            .filter(|_| self.subject)
            .map(|g| {
                let [x0, y0, x1, y1] = g.proj.bbox;
                let px = |v: f64, n: usize| (v.clamp(0., 1.) * n as f64).round() as usize;
                [px(x0, w), px(y0, h), px(x1, w), px(y1, h)]
            });
        let (mut n, mut n_subj, mut white) = (0usize, 0usize, 0usize);
        let mut sum = [0u64; 3];
        for (i, (&c, p)) in cover.iter().zip(rgb.rgb.as_chunks::<3>().0).enumerate() {
            if c == 0 {
                continue;
            }
            n += 1;
            white += usize::from(p.iter().all(|&c| c >= WHITE));
            for k in 0..3 {
                sum[k] += p[k] as u64;
            }
            let (x, y) = (i % w, i / w);
            n_subj += usize::from(
                subj.is_some_and(|b| (b[0]..b[2]).contains(&x) && (b[1]..b[3]).contains(&y)),
            );
        }
        let subj_area =
            subj.map(|b| (b[2].saturating_sub(b[0]) * b[3].saturating_sub(b[1])) as f64);
        let covered = (n > 0).then_some(n as f64);
        let fragments = frags.iter().map(|&c| c as f64).sum::<f64>() / (self.ss * self.ss) as f64;
        Some((
            n as f64 / (w * h) as f64,
            subj_area.filter(|&a| a > 0.).map(|a| n_subj as f64 / a),
            covered.map(|c| white as f64 / c),
            covered.map(|c| sum.map(|s| s as f64 / c / 255.)),
            covered.filter(|_| sprites_only).map(|c| fragments / c),
        ))
    }

    /// `frames_report.fx` (per row frame) and `frames_report.emitters` (one summary row per emitter).
    fn effect_tables<'a>(&self, out: &mut J, mode: Mode, px: impl Fn(usize) -> Option<&'a Pixels>) {
        if self.effects.is_some() && matches!(mode, Mode::Render { .. }) {
            let rows: Vec<J> = (0..self.rows.len())
                .map(|r| {
                    px(r)
                        .and_then(|p| p.fx)
                        .map_or(J::Null, |(cover, subj, clip, rgb, over)| {
                            arr([
                                J::Num(sig(cover, 2)),
                                n(subj.map(|x| sig(x, 2))),
                                n(clip.map(|x| sig(x, 2))),
                                rgb.map_or(J::Null, |c| nums(c.map(|x| dp(x, 2)))),
                                n(over.map(|x| sig(x, 2))),
                            ])
                        })
                })
                .collect();
            out["fx"] = if rows.iter().all(|r| *r == J::Null) {
                J::Null
            } else {
                obj([
                    ("cols", arr(FX.map(st))),
                    ("note", st(FX_NOTE)),
                    ("rows", arr(rows)),
                ])
            };
        }
        let (cols, keep) = kept(&EMITTER, mode);
        let w = self.size;
        type EmitterSample<'a> = (usize, &'a EmitterRow, Option<f64>, Option<f64>);
        let mut by_id: BTreeMap<usize, Vec<EmitterSample<'_>>> = BTreeMap::new();
        for (r, row) in self.rows.iter().enumerate() {
            for (k, e) in row.emitters.iter().enumerate() {
                let [frags, lum] = px(r).map_or([None; 2], |p| p.emitters[k]);
                by_id.entry(e.id).or_default().push((r, e, frags, lum));
            }
        }
        let rows: Vec<J> = by_id
            .into_iter()
            .map(|(id, seen)| {
                let vis: Vec<usize> = seen
                    .iter()
                    .filter(|s| s.2.is_some_and(|c| c > 0.))
                    .map(|s| self.rows[s.0].f)
                    .collect();
                let measured = seen.iter().any(|s| s.2.is_some());
                let &(r, e, frags, lum) = seen
                    .iter()
                    .max_by(|a, b| {
                        let key = |s: &EmitterSample<'_>| {
                            if measured {
                                s.2.unwrap_or(0.)
                            } else {
                                s.1.alive as f64
                            }
                        };
                        key(a).total_cmp(&key(b)).then(b.0.cmp(&a.0))
                    })
                    .expect("an emitter row exists for every id seen");
                let h_px = e
                    .bbox
                    .map(|b| (b[3].min(1.) - b[1].max(0.)).max(0.) * w[1] as f64);
                let subj_h = self.rows[r]
                    .actors
                    .first()
                    .and_then(Option::as_ref)
                    .filter(|_| self.subject)
                    .map(|g| (g.proj.bbox[3].min(1.) - g.proj.bbox[1].max(0.)) * w[1] as f64)
                    .filter(|&h| h > 0.);
                let path = self.paths.get(id).map_or(J::Null, |p| st(&p.0));
                pick(
                    vec![
                        path,
                        vis.first().map_or(J::Null, |&f| num(f)),
                        vis.last().map_or(J::Null, |&f| num(f)),
                        num(self.rows[r].f),
                        n(frags.map(|x| sig(x, 3))),
                        n(frags.map(|x| sig(x / (w[0] * w[1]) as f64, 2))),
                        n(h_px.map(|x| sig(x, 2))),
                        n(h_px.zip(subj_h).map(|(a, b)| sig(a / b, 2))),
                        num(e.alive),
                        e.bbox.map_or(J::Null, |b| nums(b.map(|x| dp(x, 2)))),
                        n(lum.map(|x| dp(x, 2))),
                    ],
                    &keep,
                )
            })
            .collect();
        if !rows.is_empty() {
            out["emitters"] = obj([
                ("cols", cols),
                ("note", st(EMITTER_NOTE)),
                ("rows", arr(rows)),
            ]);
        }
    }
}

fn point_at(scene: &Scene, world: &World, at: &At, f: usize) -> V {
    match *at {
        At::World(p) => p,
        At::Bone {
            actor,
            bone,
            offset,
        } => {
            let a = &scene.actors[actor];
            let (pose, place) = super::actor_pose_at(a, f, world.start, scene.fps, &world.clock);
            place.pt(bone
                .or(a.timeline.root())
                .map_or(offset, |b| pose[b].pt(offset)))
        }
    }
}

/// Meshes in the blend pass and custom-shader meshes in either pass, grouped by (actor, pass, why), with the count
/// and the first 2 node names.
fn blend_table(scene: &Scene) -> Option<J> {
    let mut groups: Vec<(usize, &str, &str, usize, Vec<J>)> = Vec::new();
    for (ai, a) in scene.actors.iter().enumerate() {
        let Some(paint) = &a.paint else { continue };
        for (mid, mesh) in a.model.meshes.iter().enumerate().take(paint.mesh_count()) {
            let Some(why) = paint.pass_why(mid) else {
                continue;
            };
            let pass = if paint.is_blend(mid) {
                "blend"
            } else {
                "opaque"
            };
            let name = st(&a.model.names[mesh.node]);
            match groups
                .iter_mut()
                .find(|g| (g.0, g.1, g.2) == (ai, pass, why))
            {
                Some(g) => {
                    g.3 += 1;
                    if g.4.len() < 2 {
                        g.4.push(name);
                    }
                }
                None => groups.push((ai, pass, why, 1, vec![name])),
            }
        }
    }
    (!groups.is_empty()).then(|| {
        obj([
            (
                "cols",
                arr(["actor", "pass", "why", "meshes", "names"].map(st)),
            ),
            (
                "rows",
                arr(groups.into_iter().map(|(ai, pass, why, count, names)| {
                    arr([
                        st(&scene.labels[ai]),
                        st(pass),
                        st(why),
                        num(count),
                        arr(names),
                    ])
                })),
            ),
        ])
    })
}

/// An actor by label or index, for the request field `field`.
pub(super) fn actor_ref(v: &J, labels: &[String], field: &str) -> R<usize> {
    if let J::Num(_) = v {
        let i = v.u().map_err(|e| format!("{field}: {e}"))?;
        if i < labels.len() {
            return Ok(i);
        }
        return fail(&format!(
            "{field}: {i} is not an actor index (the shot has {} actors)",
            labels.len()
        ));
    }
    let key = v.s().map_err(|e| format!("{field}: {e}"))?;
    Ok(crate::shot_world::actor_index(labels, key).map_err(|e| format!("{field}: {e}"))?)
}

fn opt_flag(v: &J, default: bool) -> R<bool> {
    if *v == J::Null { Ok(default) } else { v.flag() }
}

/// `rows` evenly spaced frames from `start` to `end` inclusive (rounded, duplicates dropped).
fn even_rows(start: usize, end: usize, rows: usize) -> Vec<usize> {
    let span = end - start;
    if rows <= 1 || span == 0 {
        return vec![start];
    }
    let mut out: Vec<usize> = (0..rows)
        .map(|k| start + (k as f64 * span as f64 / (rows - 1) as f64).round() as usize)
        .collect();
    out.dedup();
    out
}

/// Each event (frame, src) marks the row on its frame, else replaces the nearest evenly spaced (`e`) interior row
/// (the earlier one on ties); with none left it is dropped. `events` ascending.
fn snap(rows: &mut [(usize, u8)], events: &[(usize, u8)]) {
    let n = rows.len();
    for &(f, src) in events {
        if let Some(r) = rows.iter_mut().find(|r| r.0 == f) {
            if r.1 == b'e' {
                r.1 = src;
            }
            continue;
        }
        if let Some((_, r)) = rows
            .iter_mut()
            .enumerate()
            .filter(|(k, r)| *k > 0 && *k + 1 < n && r.1 == b'e')
            .min_by_key(|(_, r)| r.0.abs_diff(f))
        {
            *r = (f, src);
        }
    }
}

/// Inclusive frame ranges where `flags` (frame `start` first) holds.
fn ranges(start: usize, flags: impl Iterator<Item = bool>) -> Vec<[usize; 2]> {
    let mut out: Vec<[usize; 2]> = Vec::new();
    for (i, on) in flags.enumerate() {
        let f = start + i;
        match out.last_mut() {
            Some(r) if on && r[1] + 1 == f => r[1] = f,
            _ if on => out.push([f, f]),
            _ => {}
        }
    }
    out
}

fn weighted(p: &[u8]) -> u32 {
    54 * p[0] as u32 + 183 * p[1] as u32 + 19 * p[2] as u32
}

/// Display luma x 255 (`frame_probe::metrics` weights).
fn luma8(p: &[u8]) -> u8 {
    (weighted(p) >> 8) as u8
}

/// Stride-8 luma mean (0..1) and mean |4-neighbour Laplacian| of luma x 255 at the same samples.
fn coarse(img: &Image) -> [f64; 2] {
    let (w, h) = (img.w, img.h);
    let l = |x: usize, y: usize| luma8(&img.rgb[3 * (y * w + x)..]) as i64;
    let (mut sum, mut n, mut lap, mut m) = (0i64, 0usize, 0i64, 0usize);
    for y in (0..h).step_by(STRIDE) {
        for x in (0..w).step_by(STRIDE) {
            let c = l(x, y);
            sum += c;
            n += 1;
            if x > 0 && y > 0 && x + 1 < w && y + 1 < h {
                lap += (4 * c - l(x - 1, y) - l(x + 1, y) - l(x, y - 1) - l(x, y + 1)).abs();
                m += 1;
            }
        }
    }
    [
        sum as f64 / n.max(1) as f64 / 255.,
        lap as f64 / m.max(1) as f64,
    ]
}

/// Box average of the source pixels into a `cw` x `ch` cell (`cw <= img.w`, `ch <= img.h`).
fn downscale(img: &Image, cw: usize, ch: usize) -> Image {
    let (pixels, _) = img.rgb.as_chunks::<3>();
    let mut out = Image {
        w: cw,
        h: ch,
        rgb: vec![0; cw * ch * 3],
    };
    for cy in 0..ch {
        let (y0, y1) = (cy * img.h / ch, (cy + 1) * img.h / ch);
        for cx in 0..cw {
            let (x0, x1) = (cx * img.w / cw, (cx + 1) * img.w / cw);
            let mut sum = [0u32; 3];
            for y in y0..y1 {
                for p in &pixels[y * img.w + x0..y * img.w + x1] {
                    for c in 0..3 {
                        sum[c] += p[c] as u32;
                    }
                }
            }
            let n = ((y1 - y0) * (x1 - x0)).max(1) as u32;
            out.rgb[(cy * cw + cx) * 3..][..3]
                .copy_from_slice(&sum.map(|s| ((s + n / 2) / n) as u8));
        }
    }
    out
}

/// The kept columns' names and the keep mask for their rows.
fn kept(set: &[Col], mode: Mode) -> (J, Vec<bool>) {
    let keep: Vec<bool> = set.iter().map(|c| mode.keeps(c)).collect();
    let names = set
        .iter()
        .zip(&keep)
        .filter(|(_, k)| **k)
        .map(|(c, _)| st(c.0));
    (arr(names), keep)
}

fn pick(row: Vec<J>, keep: &[bool]) -> J {
    arr(row
        .into_iter()
        .zip(keep)
        .filter(|(_, k)| **k)
        .map(|(v, _)| v))
}

fn n(x: Option<f64>) -> J {
    x.map_or(J::Null, J::Num)
}

/// `x` to `d` decimals (no negative zero).
fn dp(x: f64, d: i32) -> f64 {
    let k = 10f64.powi(d);
    (x * k).round() / k + 0.
}

/// `x` to `s` significant digits.
pub(crate) fn sig(x: f64, s: i32) -> f64 {
    if x == 0. || !x.is_finite() {
        return x;
    }
    let d = s - 1 - x.abs().log10().floor() as i32;
    if d >= 0 {
        dp(x, d)
    } else {
        let k = 10f64.powi(-d);
        (x / k).round() * k
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn even_rows_span_the_shot_and_drop_duplicates() {
        // 47 frames over 6 gaps: k * 47 / 6 rounded
        assert_eq!(even_rows(0, 47, 7), [0, 8, 16, 24, 31, 39, 47]);
        assert_eq!(even_rows(10, 13, 7), [10, 11, 12, 13]);
        assert_eq!(even_rows(5, 5, 7), [5]);
        assert_eq!(even_rows(0, 47, 1), [0]);
    }

    #[test]
    fn events_replace_the_nearest_interior_row() {
        let mut rows: Vec<(usize, u8)> =
            even_rows(0, 47, 7).into_iter().map(|f| (f, b'e')).collect();
        // 10 takes 8, 12 takes 16 (8 is taken), 30 takes 31, 47 marks the last row
        snap(&mut rows, &[(10, b'c'), (12, b'i'), (30, b't'), (47, b'p')]);
        rows.sort_unstable();
        let f: Vec<usize> = rows.iter().map(|r| r.0).collect();
        let src: String = rows.iter().map(|r| char::from(r.1)).collect();
        assert_eq!(f, [0, 10, 12, 24, 30, 39, 47]);
        assert_eq!(src, "ecietep");
        // a still has no interior row: an event elsewhere is dropped
        let mut still = vec![(3, b'e')];
        snap(&mut still, &[(1, b'c')]);
        assert_eq!(still, [(3, b'e')]);
    }

    #[test]
    fn ranges_join_consecutive_frames() {
        let flags = [false, true, true, false, true];
        assert_eq!(ranges(10, flags.into_iter()), [[11, 12], [14, 14]]);
        assert!(ranges(0, [false; 3].into_iter()).is_empty());
    }

    #[test]
    fn a_unit_cube_five_metres_away_covers_its_projected_box() -> R<()> {
        // 60 deg vertical fov, 160x90: focal = 45 / tan 30 deg = 77.94 px; the near face (depth 4.5 m) corners sit
        // 0.5 / 4.5 * focal = 8.66 px from the centre.
        let view = crate::shot::camera::look_at(
            V(0., 0., 5.),
            V::default(),
            V::Y,
            60.,
            0.01,
            V::default(),
            1.,
            160,
            90,
        )?;
        let corners: Vec<V> = (0..8)
            .map(|i| {
                V(
                    if i & 1 == 0 { -0.5 } else { 0.5 },
                    if i & 2 == 0 { -0.5 } else { 0.5 },
                    if i & 4 == 0 { -0.5 } else { 0.5 },
                )
            })
            .collect();
        let p = project(&view, &corners).ok_or("in front")?;
        let off = 0.5 / 4.5 * 45. / 30f64.to_radians().tan();
        let want = [
            (80. - off) / 160.,
            (45. - off) / 90.,
            (80. + off) / 160.,
            (45. + off) / 90.,
        ];
        for (got, want) in p.bbox.iter().zip(want) {
            assert!((got - want).abs() < 1e-9, "{:?} vs {want:?}", p.bbox);
        }
        assert_eq!(p.on, 1.);
        assert_eq!(p.centre, Some([0.5, 0.5]));
        // the box's on-screen share: 2 * off px square over the frame
        assert!((p.foot() - (2. * off / 160.) * (2. * off / 90.)).abs() < 1e-9);
        let px = on_screen(&view, &corners, [160, 90]);
        assert_eq!(px.len(), 8);
        assert!(
            px.iter()
                .all(|q| (71..=88).contains(&q[0]) && (36..=53).contains(&q[1]))
        );
        // behind the eye: nothing projects
        assert!(project(&view, &[V(0., 0., 6.)]).is_none());
        // off to the side: in front of the eye but off the frame
        let side = project(&view, &[V(100., 0., 0.)]).ok_or("in front")?;
        assert_eq!(side.on, 0.);
        assert!(side.bbox[0] > 1.);
        Ok(())
    }

    #[test]
    fn sheet_sits_beside_the_output() {
        assert_eq!(
            sheet_path(Path::new("out/a.mp4"), false),
            Path::new("out/a.sheet.png")
        );
        assert_eq!(
            sheet_path(Path::new("out/frames"), true),
            Path::new("out/frames.sheet.png")
        );
        assert_eq!(
            sheet_path(Path::new("out/frames/"), true),
            Path::new("out/frames.sheet.png")
        );
    }

    #[test]
    fn rounding_keeps_digits() {
        assert_eq!(sig(6.214, 3), 6.21);
        assert_eq!(sig(1234., 3), 1230.);
        assert_eq!(sig(0.004249, 2), 0.0042);
        assert_eq!(dp(-0.001, 2).to_string(), "0");
        assert_eq!(dp(0.305, 1), 0.3);
    }

    #[test]
    fn cells_average_their_source_pixels() {
        // 4x2 image, left half black, right half white, into 2x1 cells
        let mut img = Image {
            w: 4,
            h: 2,
            rgb: vec![0; 24],
        };
        for y in 0..2 {
            for x in 2..4 {
                img.rgb[(y * 4 + x) * 3..][..3].copy_from_slice(&[255; 3]);
            }
        }
        let cell = downscale(&img, 2, 1);
        assert_eq!(cell.rgb, [0, 0, 0, 255, 255, 255]);
        let [mean, hf] = coarse(&img);
        // stride 8: only pixel (0,0) is sampled, black, with no full neighbourhood
        assert_eq!((mean, hf), (0., 0.));
    }
}
