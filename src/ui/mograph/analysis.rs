use super::report::Table;
use super::*;

pub(super) const MAX_LAYER_FRAMES: usize = 65_536;
const MAX_PALETTES: usize = 8192;

#[derive(Default)]
pub(super) struct Sampling {
    pub(super) ids: Vec<usize>,
    start: Option<usize>,
    stride: Option<usize>,
    pub(super) all: bool,
    frames: BTreeSet<usize>,
}
impl Sampling {
    pub(super) fn parse(j: &J, g: &Graph) -> R<Self> {
        if *j != J::Null {
            check(j, "layers start_frame stride_frames frames all")?
        }
        let mut ids = vec![];
        for n in j["layers"].list()? {
            let name = n.s()?;
            let mut it = g
                .nodes
                .iter()
                .enumerate()
                .filter(|(_, l)| !name.is_empty() && (l.id == name || l.name == name));
            let (i, _) = it
                .next()
                .ok_or_else(|| format!("ui.measure.layers: unknown '{name}'"))?;
            if it.next().is_some() || ids.contains(&i) || g.map_only[i] {
                return fail(&format!(
                    "ui.measure.layers: ambiguous, repeated or map-only '{name}'"
                ));
            }
            ids.push(i);
        }
        if ids.is_empty()
            && ["kinematics", "effects", "exposure", "palette"]
                .iter()
                .any(|r| g.reports.contains(*r))
        {
            ids = g
                .nodes
                .iter()
                .enumerate()
                .filter(|(i, l)| {
                    !l.expanded && !g.map_only[*i] && (!l.name.is_empty() || l.kind == "text")
                })
                .map(|(i, _)| i)
                .collect();
            if ids.is_empty() {
                ids = g
                    .roots
                    .iter()
                    .copied()
                    .filter(|&i| !g.nodes[i].source)
                    .collect()
            }
        }
        let frames = j["frames"]
            .list()?
            .iter()
            .map(J::u)
            .collect::<R<BTreeSet<_>>>()?;
        let start = if j["start_frame"] == J::Null {
            None
        } else {
            Some(j["start_frame"].u()?)
        };
        let stride = if j["stride_frames"] == J::Null {
            None
        } else {
            Some(j["stride_frames"].u()?)
        };
        let all = j["all"] == J::Bool(true);
        if all && (!frames.is_empty() || stride.is_some() || start.is_some()) {
            return fail("ui.measure.all replaces frames, start_frame and stride_frames");
        }
        if stride == Some(0) || (!frames.is_empty() && (start.is_some() || stride.is_some())) {
            return fail("ui.measure: specify frames or start_frame and positive stride_frames");
        }
        Ok(Self {
            ids,
            all,
            start,
            stride,
            frames,
        })
    }
    pub(super) fn bytes_per_pixel(&self, g: &Graph) -> usize {
        if g.reports.contains("exposure") {
            7 * self.ids.len() + 4
        } else {
            0
        }
    }
    fn range(&self, g: &Graph) -> (usize, usize) {
        let origin = self.start.unwrap_or(g.start);
        let start = origin.max(g.start);
        let mut max_frames = MAX_LAYER_FRAMES / self.ids.len().max(1);
        if g.reports.contains("palette") {
            max_frames = max_frames.min(MAX_PALETTES);
        }
        let stride = if self.all {
            1
        } else {
            self.stride.unwrap_or_else(|| {
                (g.end + 1)
                    .saturating_sub(start)
                    .div_ceil(max_frames.max(1))
                    .max(1)
            })
        };
        let first = if self.stride.is_some() && origin < start {
            let skipped = (start - origin).div_ceil(stride);
            origin.saturating_add(skipped.saturating_mul(stride))
        } else {
            start
        };
        (first, stride)
    }
    fn includes(&self, g: &Graph, f: usize) -> bool {
        if !self.frames.is_empty() {
            return self.frames.contains(&f);
        }
        let (start, stride) = self.range(g);
        f >= start && f <= g.end && (f - start).is_multiple_of(stride)
    }
    fn selected(&self, g: &Graph) -> Vec<usize> {
        if !self.frames.is_empty() {
            return self.frames.range(g.start..=g.end).copied().collect();
        }
        let (start, stride) = self.range(g);
        (start..=g.end).step_by(stride).collect()
    }
}

struct Alpha {
    rect: [i32; 4],
    data: Vec<f32>,
}
impl Alpha {
    fn new(s: &Surface) -> Self {
        let [a, b, c, d] = s.bounds();
        let mut data = Vec::with_capacity((c - a) as usize * (d - b) as usize);
        for y in b..d {
            for x in a..c {
                data.push(s.get(x, y)[3])
            }
        }
        Self {
            rect: s.bounds(),
            data,
        }
    }
    fn each(&mut self, mut f: impl FnMut(i32, i32, &mut f32)) {
        let [a, b, c, _] = self.rect;
        if c == a {
            return;
        }
        for (dy, row) in self.data.chunks_mut((c - a) as usize).enumerate() {
            for (dx, v) in row.iter_mut().enumerate() {
                if *v > 0. {
                    f(a + dx as i32, b + dy as i32, v)
                }
            }
        }
    }
    fn at(&self, x: i32, y: i32) -> f32 {
        let [a, b, c, d] = self.rect;
        if x < a || x >= c || y < b || y >= d {
            0.
        } else {
            self.data[((y - b) * (c - a) + x - a) as usize]
        }
    }
}
struct Ink {
    i: usize,
    src: f64,
    underlay: Vec<[u8; 3]>,
    visible: Alpha,
    blockers: Vec<J>,
    extra: usize,
    supported: bool,
}
struct Scene {
    rgb: [f64; 3],
    center: Option<[f64; 2]>,
    edges: [f64; 9],
    palette: J,
    hist: Vec<u32>,
}
#[derive(Default)]
pub(super) struct Frames {
    current: Option<usize>,
    ink: Vec<Ink>,
    masks: BTreeMap<usize, Alpha>,
    exposure: BTreeMap<usize, Vec<J>>,
    palette: BTreeMap<usize, Scene>,
}
impl Frames {
    pub(super) fn begin(&mut self, g: &Graph, t: f64) {
        let f = (t * g.fps).round() as usize;
        if (g.reports.contains("exposure") || g.reports.contains("palette"))
            && g.sampling.includes(g, f)
        {
            self.current = Some(f)
        }
    }
    pub(super) fn active(&self) -> bool {
        self.current.is_some()
    }
    pub(super) fn merge(&mut self, mut frame: Self) {
        self.exposure.append(&mut frame.exposure);
        self.palette.append(&mut frame.palette);
    }
    pub(super) fn before_mask(&mut self, g: &Graph, i: usize, s: &Surface) {
        if self.active()
            && self
                .ink
                .iter()
                .any(|a| desc(&g.nodes[a.i].id, &g.nodes[i].id))
        {
            self.masks.insert(i, Alpha::new(s));
        }
    }
    // Composite sibling coverage back to front. Descendant coverage already includes
    // internal occlusion. A parent mask attenuates that footprint only once.
    pub(super) fn record(
        &mut self,
        g: &Graph,
        i: usize,
        s: &Surface,
        combine: &str,
        underlay: Vec<[u8; 3]>,
    ) {
        if !self.active() || !g.reports.contains("exposure") {
            return;
        }
        let l = &g.nodes[i];
        let parent = l.id.rsplit_once('.').unwrap().0;
        let before = self.masks.remove(&i);
        for a in &mut self.ink {
            let id = &g.nodes[a.i].id;
            if desc(id, &l.id) {
                if l.fx.is_some()
                    || l.echo.0 > 0
                    || !l.combine.is_empty()
                    || l.p.0.contains_key("blur")
                    || l.glow.is_some()
                    || l.shadow.is_some()
                    || l.react == "blur"
                    || g.camera.0.contains_key("aperture") && g.roots.contains(&i)
                {
                    a.supported = false
                }
                if let Some(before) = &before {
                    a.visible.each(|x, y, v| {
                        let alpha = before.at(x, y);
                        *v *= if alpha > 0. {
                            (s.get(x, y)[3] / alpha).clamp(0., 1.)
                        } else {
                            0.
                        };
                    })
                }
                continue;
            }
            if !desc(id, parent) {
                continue;
            }
            let [a0, b, c, d] = s.bounds();
            let [e, f, h, k] = a.visible.rect;
            if a0 >= h || b >= k || c <= e || d <= f {
                continue;
            }
            let mut area = 0.;
            let mut pixels = 0;
            a.visible.each(|x, y, v| {
                let alpha = s.get(x, y)[3];
                if alpha > 0. {
                    area += (*v * alpha) as f64;
                    pixels += 1;
                    *v *= 1. - alpha;
                }
            });
            if area > 0. {
                // Blend modes can carry the backdrop through an opaque foreground.
                if l.blend != "normal" || !combine.is_empty() {
                    a.supported = false;
                }
                if a.blockers.len() < 32 {
                    a.blockers.push(arr([st(&l.id), num(pixels), J::Num(area)]))
                } else {
                    a.extra += 1
                }
            }
        }
        if g.sampling.ids.contains(&i) {
            let visible = Alpha::new(s);
            let src = visible.data.iter().map(|x| *x as f64).sum();
            self.ink.push(Ink {
                i,
                src,
                underlay,
                visible,
                blockers: vec![],
                extra: 0,
                supported: combine.is_empty(),
            });
        }
    }
    pub(super) fn finish(&mut self, g: &Graph, dst: &Surface, img: &Image) {
        let Some(f) = self.current.take() else { return };
        let t = f as f64 / g.fps;
        if g.reports.contains("exposure") {
            let mut rows = vec![];
            for i in &g.sampling.ids {
                let l = &g.nodes[*i];
                let ink = self.ink.iter().find(|a| a.i == *i);
                let mut visible = J::Null;
                let mut contrast = Hist::default();
                let mut ratio = J::Null;
                let mut bbox = J::Null;
                let mut blockers = J::Null;
                if let Some(a) = ink
                    && a.supported
                {
                    let mut b = EMPTY;
                    let mut total = 0.;
                    let [x0, y0, x1, _] = a.visible.rect;
                    let w = (x1 - x0) as usize;
                    for (index, &v) in a.visible.data.iter().enumerate() {
                        if v <= 0. {
                            continue;
                        }
                        total += v as f64;
                        let x = x0 as f64 + (index % w) as f64;
                        let y = y0 as f64 + (index / w) as f64;
                        if v >= 0.99
                            && let Some(under) = a.underlay.get(index)
                        {
                            let j = 3 * (y as usize * img.w + x as usize);
                            let rgb = &img.rgb[j..j + 3];
                            contrast.add(super::super::paint::ratio(
                                [rgb[0], rgb[1], rgb[2], 255],
                                under,
                            ));
                        }
                        b = union(b, [x, y, x + 1., y + 1.]);
                    }
                    if valid(b) {
                        bbox = nums(b)
                    }
                    visible = J::Num(total);
                    if a.src > 0. {
                        ratio = J::Num(total / a.src)
                    }
                    blockers = arr(a.blockers.iter().cloned());
                }
                rows.push(arr([
                    st(&l.id),
                    num(f),
                    J::Num(t),
                    ink.map_or(J::Null, |a| J::Num(a.src)),
                    visible,
                    ratio,
                    bbox,
                    contrast.p10().map_or(J::Null, J::Num),
                    blockers,
                    ink.filter(|a| a.supported)
                        .map_or(J::Null, |a| num(a.extra)),
                ]));
            }
            self.exposure.insert(f, rows);
        }
        self.ink.clear();
        self.masks.clear();
        if g.reports.contains("palette") {
            self.palette.insert(f, scene(g, dst));
        }
    }
}
fn desc(id: &str, prefix: &str) -> bool {
    id.strip_prefix(prefix).is_some_and(|t| t.starts_with('.'))
}
fn scene(g: &Graph, dst: &Surface) -> Scene {
    let mut hist = vec![0u32; 4096];
    let mut rgb = [0.; 3];
    let mut edges = [0.; 9];
    let mut counts = [0usize; 9];
    let mut prev = vec![0.; g.w];
    let (mut sx, mut sy, mut mass) = (0., 0., 0.);
    for y in 0..g.h {
        let mut last = 0.;
        for (x, top) in prev.iter_mut().enumerate() {
            let px = dst.get(x as i32, y as i32);
            let mut bin = 0;
            for c in 0..3 {
                let u = (px[c] * 255.).round().clamp(0., 255.);
                rgb[c] += u as f64;
                bin = bin * 16 + (u as usize >> 4);
            }
            hist[bin] += 1;
            let l = (0.2126 * px[0] + 0.7152 * px[1] + 0.0722 * px[2]) as f64;
            let grad = (if x > 0 { (l - last).abs() } else { 0. })
                + (if y > 0 { (l - *top).abs() } else { 0. });
            let cell = (3 * x / g.w) + 3 * (3 * y / g.h);
            edges[cell] += grad;
            counts[cell] += 1;
            mass += grad;
            sx += grad * (x as f64 + 0.5);
            sy += grad * (y as f64 + 0.5);
            last = l;
            *top = l;
        }
    }
    let n = (g.w * g.h) as f64;
    let mut bins: Vec<_> = (0..4096).filter(|&ix| hist[ix] > 0).collect();
    bins.sort_by_key(|&ix| std::cmp::Reverse(hist[ix]));
    let palette = arr(bins
        .iter()
        .take(5)
        .map(|&b| arr([st(&format!("#{:03X}", b)), J::Num(hist[b] as f64 / n)])));
    Scene {
        rgb: rgb.map(|v| v / n),
        center: (mass > 0.).then(|| [sx / mass, sy / mass]),
        edges: std::array::from_fn(|i| edges[i] / counts[i].max(1) as f64),
        palette,
        hist,
    }
}
impl Graph {
    pub(in crate::ui) fn check_samples(&mut self) -> R<()> {
        let (start, stride) = self.sampling.range(self);
        let count = if self.sampling.frames.is_empty() {
            (self.end + 1).saturating_sub(start).div_ceil(stride)
        } else {
            self.sampling.frames.range(self.start..=self.end).count()
        };
        let layers = self.sampling.ids.len().max(1);
        if count.saturating_mul(layers) > MAX_LAYER_FRAMES
            || (self.reports.contains("palette") && count > MAX_PALETTES)
        {
            return fail(&format!(
                "ui.measure: {count} samples x {layers} layers exceeds 65536 layer-frames or 8192 palettes; use stride_frames or split the range"
            ));
        }
        self.check_layout()
    }
    pub(super) fn sample_report(&self, out: &mut J, m: &Measures, dry: bool) {
        let wants = |s: &str| self.reports.contains(s);
        if !["exposure", "palette", "kinematics", "effects"]
            .iter()
            .any(|s| wants(s))
        {
            return;
        }
        let frames = self.sampling.selected(self);
        let ids = &self.sampling.ids;
        let requested = &self.sampling.frames;
        let stride = if requested.is_empty() {
            num(self.sampling.range(self).1)
        } else if frames.len() >= 2
            && frames
                .windows(2)
                .all(|w| w[1] - w[0] == frames[1] - frames[0])
        {
            num(frames[1] - frames[0])
        } else {
            J::Null
        };
        if stride != out["sampling"]["stride_frames"] {
            out["sampling"]["timeline_stride_frames"] = out["sampling"]["stride_frames"].clone();
            out["sampling"]["stride_frames"] = stride;
        }
        if requested.len() > frames.len() {
            let window = self.start..=self.end;
            out["sampling"]["outside_window"] = arr(requested
                .iter()
                .copied()
                .filter(|f| !window.contains(f))
                .map(num));
            crate::system::adjusted(
                "ui.measure.frames",
                num(requested.len()),
                num(frames.len()),
                "outside_output_window",
            );
        }
        out["sampling"]["frames"] = arr(frames.iter().copied().map(num));
        out["sampling"]["layer_ids"] = arr(ids.iter().map(|&i| st(&self.nodes[i].id)));
        out["sampling"]["window"] = arr([num(self.start), num(self.end)]);
        out["sampling"]["all_frames"] = J::Bool(frames.len() == self.end - self.start + 1);
        if wants("exposure") || wants("palette") {
            out["sampling"]["pixel_source"] = if dry {
                J::Null
            } else {
                st("mograph composite before legacy ui")
            };
        }
        if wants("exposure") && !dry {
            let mut data = Table::default();
            for row in m.1.exposure.values().flatten() {
                data.sample(row.clone())
            }
            out["exposure"]=data.finish("exposure","id frame t_s alpha_px visible_alpha_px visible_fraction visible_box_px contrast_p10 blockers blockers_omitted");
        }
        if wants("palette") && !dry {
            let mut data = Table::default();
            let mut prev: Option<(usize, &Scene)> = None;
            for (&f, s) in &m.1.palette {
                let delta = prev.map_or(J::Null, |(_, p)| {
                    J::Num(
                        p.hist
                            .iter()
                            .zip(&s.hist)
                            .map(|(&a, &b)| a.abs_diff(b) as f64)
                            .sum::<f64>()
                            / (2. * (self.w * self.h) as f64),
                    )
                });
                let shift = prev
                    .and_then(|(_, p)| p.center.zip(s.center))
                    .map_or(J::Null, |(a, b)| nums([b[0] - a[0], b[1] - a[1]]));
                data.sample(arr([
                    num(f),
                    J::Num(f as f64 / self.fps),
                    nums(s.rgb),
                    s.palette.clone(),
                    nums(s.edges),
                    s.center.map_or(J::Null, nums),
                    prev.map_or(J::Null, |(f, _)| num(f)),
                    delta,
                    shift,
                ]));
                prev = Some((f, s));
            }
            out["palette"]=data.finish("palette","frame t_s mean_rgb8 rgb444_shares edge_density_3x3 edge_center_px prev_frame histogram_tv center_shift_px");
        }
        if !wants("kinematics") && !wants("effects") {
            return;
        }
        let mut ks = Table::default();
        let mut fx = Table::default();
        let mut cache = BTreeMap::new();
        for f in frames {
            let t = f as f64 / self.fps;
            let first = if wants("kinematics") {
                f.saturating_sub(3).max(self.start)
            } else {
                f
            };
            cache.retain(|&k, _| k >= first);
            for n in first..=f {
                cache
                    .entry(n)
                    .or_insert_with(|| self.measured_states(n as f64 / self.fps));
            }
            for &i in ids {
                let l = &self.nodes[i];
                let state = cache[&f][i];
                if wants("effects") {
                    let details =
                        l.fx.as_ref()
                            .map_or(J::Null, |x| x.facts(&l.p, t, self.h as f64));
                    let z = if self.roots.contains(&i) {
                        J::Num(l.p.v("z", t, 0.))
                    } else {
                        J::Null
                    };
                    fx.sample(arr([
                        st(&l.id),
                        num(f),
                        J::Num(t),
                        z,
                        num(state.defocus),
                        num(self.blur(l, t)),
                        num(l.echo.0),
                        num(l.shutter.0),
                        details,
                    ]));
                }
                if wants("kinematics") {
                    let mut q = [[0.; 2]; 4];
                    let mut n = 0;
                    for frame in (first..=f).rev() {
                        let s = cache[&frame][i];
                        if !valid(s.b) {
                            break;
                        }
                        q[n] = s.m.apply([0., 0.]);
                        n += 1;
                    }
                    let mut values = vec![st(&l.id), num(f), J::Num(t)];
                    for order in 0..4 {
                        if order < n {
                            values.push(nums(q[0]));
                            for k in 0..n - order - 1 {
                                q[k] = [
                                    (q[k][0] - q[k + 1][0]) * self.fps,
                                    (q[k][1] - q[k + 1][1]) * self.fps,
                                ];
                            }
                        } else {
                            values.push(J::Null)
                        }
                    }
                    values.push(if valid(state.b) {
                        nums(state.b)
                    } else {
                        J::Null
                    });
                    values.push(J::Num(state.total));
                    ks.sample(arr(values));
                }
            }
        }
        if wants("kinematics") {
            out["kinematics"] = ks.finish(
                "kinematics",
                "id frame t_s origin_px velocity_px_s acceleration_px_s2 jerk_px_s3 box_px opacity",
            )
        }
        if wants("effects") {
            out["effects"] = fx.finish(
                "effects",
                "id frame t_s z_h defocus_px blur_px echoes shutter_samples fx",
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sample_all_eligible_layers_and_requested_frames() -> R<()> {
        let layers = arr((0..65).map(|i| {
            obj([
                ("name", st(&format!("square_{i}"))),
                ("fill", nums([255.; 3])),
                (
                    "shape",
                    obj([("rect", obj([("w", J::Num(0.1)), ("h", J::Num(0.1))]))]),
                ),
            ])
        }));
        let ui = obj([("layers", layers), ("report", arr([st("kinematics")]))]);
        let mut g = Graph::parse(
            &ui,
            128,
            128,
            30.,
            [0., 0., 128., 128.],
            false,
            crate::system::mem_budget_bytes(),
        )?
        .unwrap();
        g.place(0, 256);
        assert_eq!(g.sampling.ids.len(), 65);
        assert_eq!(g.sampling.selected(&g).len(), 257);
        let selection = obj([("frames", arr((0..257).map(num)))]);
        g.sampling = Sampling::parse(&selection, &g)?;
        g.check_samples()?;
        assert_eq!(g.sampling.selected(&g).last(), Some(&256));
        Ok(())
    }
}
