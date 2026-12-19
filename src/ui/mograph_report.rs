use super::*;
#[path = "mograph_report_intervals.rs"]
mod intervals;
pub(super) use intervals::LayoutRuns;

#[derive(Default)]
pub(super) struct Table<'a> {
    left: Option<&'a std::cell::Cell<usize>>,
    rows: Vec<J>,
    count: usize,
    full: bool,
}
impl Table<'_> {
    pub(super) fn sample(&mut self, row: J) {
        self.count += 1;
        self.rows.push(row);
    }
    pub(super) fn push(&mut self, row: J) {
        self.count += 1;
        if !self.full
            && let Some(left) = self.left
        {
            let Some(bytes) = left.get().checked_sub(row.footprint()) else {
                left.set(0);
                return;
            };
            left.set(bytes);
        }
        self.rows.push(row)
    }
    pub(super) fn finish(self, path: &str, cols: &str) -> J {
        let truncated = self.rows.len() < self.count;
        if truncated {
            crate::system::adjusted(
                &format!("ui.report.{path}"),
                num(self.count),
                num(self.rows.len()),
                "report_truncated",
            )
        }
        let mut data = obj([
            ("cols", arr(cols.split_ascii_whitespace().map(st))),
            ("rows", arr(self.rows)),
        ]);
        if truncated {
            data["total_rows"] = num(self.count);
        }
        data
    }
}
struct Summary<'a> {
    b: Rect,
    first: f64,
    last: f64,
    hits: BTreeSet<&'a str>,
    still: f64,
    min_height: f64,
    full: f64,
}
fn text(s: &str) -> J {
    if s.is_empty() { J::Null } else { st(s) }
}
fn bounds(b: Rect) -> J {
    if valid(b) { nums(b) } else { J::Null }
}
fn beyond(b: Rect, safe: Rect) -> J {
    overflow(b, safe).map_or(J::Null, nums)
}
fn overflow(b: Rect, safe: Rect) -> Option<Rect> {
    if !valid(b) {
        return None;
    }
    let d = [
        safe[0] - b[0],
        safe[1] - b[1],
        b[2] - safe[2],
        b[3] - safe[3],
    ];
    if d.iter().any(|x| *x > 0.) {
        Some(d.map(|v| v.max(0.)))
    } else {
        None
    }
}
fn finite(x: f64) -> J {
    if x.is_finite() { J::Num(x) } else { J::Null }
}
fn area(b: Rect) -> f64 {
    (b[2] - b[0]).max(0.) * (b[3] - b[1]).max(0.)
}
fn sort(times: &mut Vec<f64>) {
    times.sort_by(f64::total_cmp);
    times.dedup();
}
fn nested(a: &str, b: &str) -> bool {
    a.strip_prefix(b).is_some_and(|v| v.starts_with('.'))
}
fn peers(a: &str, b: &str) -> bool {
    !nested(a, b) && !nested(b, a)
}
impl Graph {
    fn layout_nodes(&self) -> Vec<usize> {
        self.nodes
            .iter()
            .enumerate()
            .filter(|(i, l)| !l.expanded && !self.map_only[*i])
            .map(|(i, _)| i)
            .collect()
    }
    pub(in crate::ui) fn report(&self, out: &mut J, measures: &Measures, dry: bool) {
        let wants = |s: &str| self.reports.contains(s);
        let start = self.start as f64 / self.fps;
        let last = self.end as f64 / self.fps;
        let end = (self.end + 1) as f64 / self.fps;
        let requested = self.layout_nodes();
        let mut timeline = vec![start, last];
        let mut default_at = vec![start, last];
        let mut busy_times = vec![start, end];
        // Full layout and sampled rows have separate preflight checks.
        let left = std::cell::Cell::new(crate::system::mem_budget_bytes());
        let table = || Table {
            left: Some(&left),
            ..Default::default()
        };
        let mut tracks = table();
        let mut stagger = table();
        let mut moving = vec![];
        let mut sample_track = |id: &str, k: &str, tr: &motion::Track| {
            if !tr.animated() {
                return;
            }
            default_at.extend(tr.times());
            if wants("motion") {
                if left.get() > 0 {
                    for row in tr.rows(id, k) {
                        tracks.push(row)
                    }
                } else {
                    tracks.count += tr.varying()
                }
            }
        };
        for (k, tr) in &self.camera.0 {
            sample_track("ui.camera", k, tr)
        }
        for l in &self.nodes {
            if l.expanded && !wants("expanded") {
                continue;
            }
            for (k, tr) in &l.p.0 {
                sample_track(&l.id, k, tr)
            }
            if let Some(mask) = &l.mask {
                for (k, tr) in &mask.p.0 {
                    sample_track(&l.id, &format!("mask.{k}"), tr)
                }
            }
        }
        for (i, l) in self.nodes.iter().enumerate() {
            if l.expanded && !wants("expanded") {
                continue;
            }
            default_at.extend([l.t0, l.full, l.t1]);
            if let Ok(t) = l.mark_t.f() {
                default_at.push(t)
            }
            if wants("motion") {
                if let Content::Text(x) = &l.content {
                    for a in x.facts()["stagger"].list().unwrap_or_default() {
                        stagger.push(arr(std::iter::once(st(&l.id)).chain(
                            [
                                "by",
                                "units",
                                "stagger_s",
                                "span_s",
                                "delay_s",
                                "dur_s",
                                "order",
                            ]
                            .map(|k| a[k].clone()),
                        )));
                    }
                }
                let mut lo =
                    l.p.0
                        .values()
                        .filter(|p| p.animated())
                        .map(|p| p.start())
                        .fold(f64::INFINITY, f64::min);
                if l.dur > 0.
                    || l.continuous()
                    || matches!(&l.content,Content::Text(x) if x.duration()>0.)
                    || matches!(l.content, Content::Group(_)) && l.full > l.t0
                {
                    lo = l.t0
                }
                let hi = if l.continuous() { end } else { l.full };
                let (a, b) = (lo.max(start).max(l.t0), hi.min(end).min(l.t1));
                if a < b && !l.expanded {
                    moving.push((i, a, b));
                    busy_times.extend([a, b])
                }
            }
        }
        default_at.retain(|&t| t >= start && t <= last);
        sort(&mut default_at);
        // Spread large sets of inferred times across the whole shot, retaining both ends.
        let budget = (analysis::MAX_LAYER_FRAMES / self.nodes.len().max(1)).max(2);
        if !self.sampling.all && default_at.len() > budget {
            let n = default_at.len();
            default_at = (0..budget)
                .map(|i| default_at[i * (n - 1) / (budget - 1)])
                .collect();
            crate::system::adjusted("ui.inferred_times", num(n), num(budget), "sample_budget");
        }
        let mut at = if self.at.is_empty() {
            default_at.clone()
        } else {
            self.at.clone()
        };
        sort(&mut at);
        let all = self.sampling.all && wants("layout");
        if all {
            if self.at.is_empty() {
                at.clear();
            }
            at.extend((self.start..=self.end).map(|i| i as f64 / self.fps));
            sort(&mut at);
        }
        let step = if self.sampling.all {
            1
        } else {
            (self.end - self.start + 1)
                .div_ceil((analysis::MAX_LAYER_FRAMES / self.nodes.len().max(1)).max(1))
        };
        timeline.extend(
            (self.start..=self.end)
                .step_by(step)
                .map(|i| i as f64 / self.fps),
        );
        timeline.extend(at.iter().copied());
        timeline.extend(default_at);
        sort(&mut timeline);
        let mut summary: Vec<_> = self
            .nodes
            .iter()
            .map(|l| Summary {
                b: EMPTY,
                first: f64::INFINITY,
                last: f64::NEG_INFINITY,
                hits: BTreeSet::new(),
                still: 0.,
                min_height: f64::INFINITY,
                full: l.full,
            })
            .collect();
        let mut boxes = table();
        let mut overlaps = table();
        let mut gaps = table();
        let mut safe = table();
        let mut anchors = table();
        let mut camera = table();
        for t in [
            &mut boxes,
            &mut overlaps,
            &mut safe,
            &mut gaps,
            &mut anchors,
            &mut camera,
        ] {
            t.full = all;
        }
        let mut audio = table();
        let mut type_samples = table();
        let mut legacy = vec![];
        for row in out["rows"].items().unwrap() {
            let a = row.items().unwrap();
            if let (Ok(id), Ok(b), Ok(span)) = (a[0].s(), a[2].numbers::<4>(), a[1].numbers::<2>())
            {
                legacy.push((id.to_owned(), b, span));
            }
        }
        let mut old_hits: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut labels = Vec::new();
        let mut comparisons = analysis::MAX_LAYER_FRAMES;
        // Leave room in the IPC response for the other tables and the shot itself.
        let mut hit_bytes = crate::server::MAX_IPC_BYTES / 8;
        let mut hits_truncated = false;
        for (ti, &t) in timeline.iter().enumerate() {
            let s = self.measured_states(t);
            let selected = at.get(at.partition_point(|u| *u < t)) == Some(&t);
            let duration =
                (timeline.get(ti + 1).copied().unwrap_or(end).min(end) - t.max(start)).max(0.);
            if selected && wants("layout") && !self.camera.0.is_empty() {
                camera.push(arr([
                    J::Num(t),
                    nums(self.camera.xy("pan", t, [0., 0.])),
                    J::Num(self.camera.v("zoom", t, 1.)),
                    J::Num(self.camera.v("rotate", t, 0.)),
                ]));
            }
            if selected
                && wants("audio")
                && let Ok(samples) = self.energy["rms"].items()
            {
                let k = (t * 100.).floor() as usize;
                let at = |a: &[J]| a.get(k).cloned().unwrap_or(J::Null);
                audio.push(arr([
                    J::Num(t),
                    at(samples),
                    at(self.energy["bass"].list().unwrap_or_default()),
                    at(self.energy["mid"].list().unwrap_or_default()),
                    at(self.energy["treble"].list().unwrap_or_default()),
                ]));
            }
            for (i, l) in self.nodes.iter().enumerate() {
                if l.expanded && !wants("expanded") {
                    continue;
                }
                let state = s[i];
                let b = state.b;
                if !valid(b) {
                    continue;
                }
                // Compare text siblings inside one generated component. Marks, axes and
                // labels from unrelated components are not label collisions.
                if selected
                    && wants("expanded")
                    && !hits_truncated
                    && !self.map_only[i]
                    && let Content::Group(children) = &l.content
                {
                    labels.clear();
                    labels.extend(children.iter().copied().filter(|&k| {
                        self.nodes[k].expanded
                            && !self.map_only[k]
                            && matches!(self.nodes[k].content, Content::Text(_))
                            && valid(s[k].b)
                    }));
                    labels.sort_by(|&a, &b| s[a].b[0].total_cmp(&s[b].b[0]));
                    'pairs: for (n, &a) in labels.iter().enumerate() {
                        for &b in &labels[n + 1..] {
                            if s[b].b[0] >= s[a].b[2] {
                                break;
                            }
                            if comparisons == 0 {
                                hits_truncated = true;
                                break 'pairs;
                            }
                            comparisons -= 1;
                            let (x, y) = (&self.nodes[a].id, &self.nodes[b].id);
                            if !valid(intersect(s[a].b, s[b].b))
                                || summary[a].hits.contains(y.as_str())
                            {
                                continue;
                            }
                            // Generated IDs are ASCII paths. Charge quotes and a comma per ID.
                            let Some(left) = hit_bytes.checked_sub(x.len() + y.len() + 6) else {
                                hits_truncated = true;
                                break 'pairs;
                            };
                            hit_bytes = left;
                            summary[a].hits.insert(y);
                            summary[b].hits.insert(x);
                        }
                    }
                }
                let r = &mut summary[i];
                if t >= start && t <= last {
                    r.b = union(r.b, b);
                    r.first = r.first.min(t);
                    r.last = r.last.max(t);
                    r.full = r.full.max(state.full);
                    r.min_height = r.min_height.min(state.m.c.hypot(state.m.d) / self.h as f64);
                    if state.total >= 0.99 && t >= state.full.max(l.full) && !state.moving {
                        r.still += duration
                    }
                }
                if !selected || l.expanded || self.map_only[i] {
                    continue;
                }
                if wants("read")
                    && let Content::Text(tl) = &l.content
                {
                    let v = tl.spacing(t - l.t0);
                    type_samples.push(arr([st(&l.id), J::Num(t)]
                        .into_iter()
                        .chain(v.items().unwrap().iter().cloned())));
                }
                if wants("layout") {
                    boxes.push(arr([
                        st(&l.id),
                        J::Num(t),
                        J::Num(b[0]),
                        J::Num(b[1]),
                        J::Num(b[2]),
                        J::Num(b[3]),
                        J::Num(state.total),
                    ]));
                    let over = beyond(b, self.safe);
                    if over != J::Null {
                        safe.push(arr([J::Num(t), st(&l.id), over]))
                    }
                    for key in l.anchors.keys() {
                        let pt = l.anchor_at(key, t);
                        anchors.push(arr([
                            J::Num(t),
                            st(&l.id),
                            st(key),
                            nums(state.m.apply(pt)),
                        ]))
                    }
                }
                for (other, rect, span) in &legacy {
                    if t >= span[0] && t < span[1] && valid(intersect(b, *rect)) {
                        r.hits.insert(other);
                        old_hits
                            .entry(other.clone())
                            .or_default()
                            .insert(l.id.clone());
                    }
                }
                let mut near = (f64::INFINITY, 0usize);
                for &k in &requested {
                    let other = &self.nodes[k];
                    let ob = s[k].b;
                    if i == k || !valid(ob) || !peers(&other.id, &l.id) {
                        continue;
                    }
                    let x = intersect(ob, b);
                    let d = (x[0] - x[2]).max(0.).hypot((x[1] - x[3]).max(0.));
                    if d < near.0 {
                        near = (d, k)
                    }
                    if valid(x) {
                        r.hits.insert(&other.id);
                        if wants("layout") && i < k {
                            overlaps.push(arr([
                                J::Num(t),
                                st(&l.id),
                                st(&other.id),
                                J::Num(area(x) / area(b)),
                                J::Num(area(x) / area(ob)),
                                nums(x),
                            ]));
                        }
                    }
                }
                if wants("layout") && near.0.is_finite() {
                    gaps.push(arr([
                        J::Num(t),
                        st(&l.id),
                        st(&self.nodes[near.1].id),
                        J::Num(near.0 / self.h as f64),
                    ]))
                }
            }
        }
        let pass = out["cols"].items().unwrap().contains(&st("pass"));
        if let J::Arr(rows) = &mut out["rows"] {
            for row in rows {
                if let J::Arr(a) = row {
                    if let Some(hits) = old_hits.get(a[0].s().unwrap()) {
                        for id in hits {
                            a[11].push(st(id)).unwrap();
                        }
                    }
                    a.extend([J::Null, J::Null]);
                }
            }
        }
        for k in ["name", "kind"] {
            out["cols"].push(st(k)).unwrap();
        }
        let mut expanded = table();
        let mut sync = table();
        let mut read = table();
        let mut paths = table();
        let mut wordrefs = BTreeMap::new();
        let mut syllables = table();
        let mut syllable_sources = BTreeMap::new();
        for row in self.energy["syllables"].list().unwrap_or_default() {
            let a = row.items().unwrap();
            syllable_sources.insert(format!("s{}", a[0].u().unwrap()), a[5].clone());
            syllables.push(row.clone());
        }
        for row in self.words.list().unwrap_or_default() {
            for name in row.items().unwrap()[4].items().unwrap() {
                wordrefs.insert(name.s().unwrap(), 0usize);
            }
        }
        for (i, l) in self.nodes.iter().enumerate() {
            if l.expanded && !wants("expanded") {
                continue;
            }
            let r = &summary[i];
            let id = st(&l.id);
            let name = text(&l.name);
            let hist = measures.0.get(&i).filter(|_| !dry);
            let cx = hist.and_then(|m| m.hist[0].p10()).map_or(J::Null, J::Num);
            let bg = hist.and_then(|m| m.hist[1].p10()).map_or(J::Null, J::Num);
            let facts = if let Content::Text(x) = &l.content {
                x.facts()
            } else {
                J::Null
            };
            let cps = |duration: f64| {
                if duration > 0. {
                    facts["clusters"]
                        .f()
                        .map_or(J::Null, |v| J::Num(v / duration))
                } else {
                    J::Null
                }
            };
            let span = if valid(r.b) {
                nums([r.first, r.last])
            } else {
                J::Null
            };
            let hits = if r.hits.is_empty() {
                J::Null
            } else {
                arr(r.hits.iter().map(|s| st(s)))
            };
            let mut cells = vec![
                id.clone(),
                span,
                bounds(r.b),
                facts["px"].clone(),
                facts["lines"].clone(),
                beyond(r.b, self.safe),
                beyond(r.b, [0., 0., self.w as f64, self.h as f64]),
                cx.clone(),
                bg,
                cps((l.t1.min(end) - l.t0.max(start)).max(0.)),
                facts["missing"].clone(),
                hits,
                J::Null,
            ];
            if pass {
                cells.push(J::Null)
            }
            cells.extend([name.clone(), st(&l.kind)]);
            if l.expanded {
                expanded.push(arr(cells))
            } else {
                out["rows"].push(arr(cells)).unwrap();
            }
            if wants("sync") {
                let word = l
                    .mark
                    .s()
                    .ok()
                    .and_then(|s| wordrefs.get_mut(s.strip_suffix(":end").unwrap_or(s)));
                let src = if let Some(count) = word {
                    *count += 1;
                    self.source.clone()
                } else {
                    l.mark
                        .s()
                        .ok()
                        .and_then(|k| syllable_sources.get(k.strip_suffix(":end").unwrap_or(k)))
                        .cloned()
                        .unwrap_or_else(|| st("request"))
                };
                let delta = l.mark_t.f().map_or(J::Null, |v| J::Num((l.t0 - v) * 1000.));
                sync.push(arr([
                    id.clone(),
                    name,
                    l.mark.clone(),
                    J::Num(l.t0),
                    if l.continuous() {
                        J::Null
                    } else {
                        J::Num(r.full)
                    },
                    l.mark_t.clone(),
                    delta,
                    src,
                    finite(r.first),
                    finite(r.last),
                ]));
            }
            if wants("read") {
                let min = facts["px"]
                    .f()
                    .map_or(J::Null, |v| finite(v * r.min_height));
                read.push(arr([
                    id.clone(),
                    facts["clusters"].clone(),
                    J::Num(r.still),
                    cps(r.still),
                    min,
                    cx,
                    facts["weight"].clone(),
                    facts["line_widths_px"].clone(),
                    facts["dropped"].clone(),
                    hist.and_then(|p| p.b).map_or(J::Null, bounds),
                    hist.map_or(J::Null, |p| J::Num(p.area)),
                    hist.map_or(J::Null, |p| num(p.count)),
                    hist.map_or(J::Null, |p| num(p.frames)),
                    facts["weight_steps"].clone(),
                ]));
            }
            if wants("motion")
                && let Content::Vector(v) = &l.content
            {
                paths.push(arr([id, J::Num(v.length()), nums(v.bounds())]))
            }
        }
        out["sampling"] = obj([
            ("fps", J::Num(self.fps)),
            ("window", arr([num(self.start), num(self.end)])),
            ("layout_all", J::Bool(all)),
            ("from_s", J::Num(start)),
            ("through_s", J::Num(last)),
            ("stride_frames", num(step)),
            ("layout_s", nums(at.iter().copied())),
            ("geometry", st("transformed bounds before occlusion")),
        ]);
        if wants("layout_runs") {
            out["layout_runs"] = self.layout_runs.report(self);
        }
        self.sample_report(out, measures, dry);
        if wants("expanded") {
            out["expanded"] = expanded.finish("expanded", "");
            out["expanded"]["cols"] = out["cols"].clone();
            if hits_truncated {
                out["expanded"]["hits_truncated"] = J::Bool(true);
                crate::system::adjusted(
                    "ui.report.expanded.hits",
                    st("all"),
                    st("partial"),
                    "report_truncated",
                );
            }
        }
        if wants("sync") {
            out["sync"] = sync.finish(
                "sync",
                "id name mark t full_t mark_t d_ms src first_sample_s last_sample_s",
            );
            let mut words = table();
            for row in self.words.list().unwrap_or_default() {
                let a = row.items().unwrap();
                let names = a[4].items().unwrap();
                let n = names.iter().map(|k| wordrefs[k.s().unwrap()]).sum();
                if n > 0 || names.len() > 1 {
                    words.push(arr(a.iter().cloned().chain([num(n)])))
                }
            }
            out["sync"]["words"] = words.finish("sync.words", "n w t0 t1 names refs");
            if syllables.count > 0 {
                out["sync"]["syllables"] =
                    syllables.finish("sync.syllables", "n word_n cluster t0 t1 src")
            }
        }
        if wants("layout") {
            out["layout"] = obj([
                (
                    "boxes",
                    boxes.finish("layout.boxes", "id t x0 y0 x1 y1 opacity"),
                ),
                (
                    "overlaps",
                    overlaps.finish("layout.overlaps", "t a b area_a area_b intersection_px"),
                ),
                ("gaps", gaps.finish("layout.gaps", "t a b gap_h")),
                ("safe", safe.finish("layout.safe", "t id over_px")),
                (
                    "anchors",
                    anchors.finish("layout.anchors", "t id anchor xy_px"),
                ),
                (
                    "camera",
                    camera.finish("layout.camera", "t pan_h zoom rotate_deg"),
                ),
            ])
        }
        if wants("read") {
            out["read"]=read.finish("read","id clusters still_s cps_still min_px contrast_p10 weight line_widths_px dropped ink_box_px alpha_px_sum opaque99_px measured_frames weight_steps");
            if type_samples.count > 0 {
                out["read"]["samples"]=type_samples.finish("read.samples","id t_s tracking_em line_height_em requested_weight os_weight line_widths_px path_start")
            }
        }
        if wants("style") {
            let mut style = table();
            for r in self.style.list().unwrap_or_default() {
                style.push(r.clone())
            }
            out["style"] = style.finish("style", "field token value");
        }
        if wants("audio") {
            let mut energy = self.energy.clone();
            if let J::Obj(o) = &mut energy {
                for key in ["rms", "bass", "mid", "treble", "syllables"] {
                    o.remove(key);
                }
                energy["samples"] = audio.finish("audio.samples", "t rms_10ms bass mid treble")
            }
            out["audio"] = energy;
        }
        if wants("motion") {
            let mut busy = table();
            sort(&mut busy_times);
            for pair in busy_times.windows(2) {
                let ids: Vec<_> = moving
                    .iter()
                    .filter(|(_, a, b)| *a <= pair[0] && *b > pair[0])
                    .map(|&(i, _, _)| {
                        let l = &self.nodes[i];
                        st(if l.name.is_empty() { &l.id } else { &l.name })
                    })
                    .collect();
                busy.push(arr([
                    J::Num(pair[0]),
                    J::Num(pair[1]),
                    num(ids.len()),
                    arr(ids),
                ]))
            }
            out["motion"]=obj([
                ("tracks",tracks.finish("motion.tracks","id prop t0 t1 t99 range peak overshoot_pct end_jump clamped_s curves intervals keys")),
                ("busy",busy.finish("motion.busy","t0 t1 n ids")),
                ("stagger",stagger.finish("motion.stagger","id by units stagger_s span_s delay_s dur_s order")),
                ("paths",paths.finish("motion.paths","id length_h local_bounds_h"))
            ])
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn report_rows_share_memory_instead_of_cutting_at_256() -> R<()> {
        let left = std::cell::Cell::new(num(1).footprint() * 257);
        let mut table = Table {
            left: Some(&left),
            ..Default::default()
        };
        for i in 0..258 {
            table.push(num(i));
        }
        let result = table.finish("motion", "n");
        assert_eq!(result["rows"].items()?.len(), 257);
        assert_eq!(result["total_rows"].u()?, 258);
        Ok(())
    }
}
