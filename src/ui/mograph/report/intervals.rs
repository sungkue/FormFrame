use super::*;

const ROW_LIMIT: usize = 300_000;
const SCAN_LIMIT: usize = 65_536;

struct Span {
    first: usize,
    last: usize,
    peak_frame: usize,
    peak: f64,
}

#[derive(Default)]
struct Runs {
    n: usize,
    groups: BTreeMap<(usize, usize), Vec<Span>>,
}

impl Runs {
    fn add(&mut self, key: (usize, usize), frame: usize, value: f64, budget: &mut usize) -> R<()> {
        self.n += 1;
        let spans = self.groups.entry(key).or_default();
        if let Some(s) = spans.last_mut()
            && s.last + 1 == frame
        {
            s.last = frame;
            if value > s.peak {
                s.peak = value;
                s.peak_frame = frame;
            }
        } else {
            *budget = budget
                .checked_sub(1)
                .ok_or("ui.report layout_runs exceeds 300000 intervals; split the frame window")?;
            spans.push(Span {
                first: frame,
                last: frame,
                peak_frame: frame,
                peak: value,
            });
        }
        Ok(())
    }

    fn table(&self, g: &Graph, cols: &str) -> J {
        let mut table = Table::default();
        let mut longest = 0;
        let measured = cols.contains("peak_frame");
        for (&(a, b), spans) in &self.groups {
            for s in spans {
                let mut row = vec![st(&g.nodes[a].id)];
                if a != b {
                    row.push(st(&g.nodes[b].id));
                }
                row.extend([num(s.first), num(s.last)]);
                if measured {
                    row.extend([num(s.peak_frame), J::Num(s.peak)]);
                }
                table.sample(arr(row));
                longest = longest.max(s.last - s.first + 1);
            }
        }
        let mut data = table.finish("layout_runs", cols);
        data["n"] = num(self.n);
        data["longest_frames"] = num(longest);
        data["groups"] = num(self.groups.len());
        data
    }
}

#[derive(Default)]
pub(in crate::ui::mograph) struct LayoutRuns {
    boxes: Runs,
    clip: Runs,
    safe: Runs,
    overlaps: Runs,
}

impl LayoutRuns {
    pub(super) fn report(&self, g: &Graph) -> J {
        let edge = "id first last peak_frame max_over_px";
        obj([
            ("window", arr([num(g.start), num(g.end)])),
            ("fps", J::Num(g.fps)),
            (
                "geometry",
                st("transformed bounds before occlusion, inclusive output frames"),
            ),
            ("boxes", self.boxes.table(g, "id first last")),
            ("clip", self.clip.table(g, edge)),
            ("safe", self.safe.table(g, edge)),
            (
                "overlaps",
                self.overlaps
                    .table(g, "a b first last peak_frame max_intersection_px2"),
            ),
        ])
    }
}

impl Graph {
    pub(in crate::ui::mograph) fn check_layout(&mut self) -> R<()> {
        let runs = self.reports.contains("layout_runs");
        let all = self.sampling.all && self.reports.contains("layout");
        if !runs && !all {
            return Ok(());
        }
        let layers = self.layout_nodes();
        let n = layers.len();
        let frames = self.end - self.start + 1;
        let anchors = layers
            .iter()
            .map(|&i| self.nodes[i].anchors.len())
            .sum::<usize>();
        let upper = (n * n.saturating_sub(1) / 2 + 3 * n + anchors + 1)
            .saturating_mul(frames.saturating_add(self.at.len()));
        let count_rows = all && upper > ROW_LIMIT;
        if !runs && !count_rows {
            return Ok(());
        }
        if frames.saturating_mul(n.max(1)) > SCAN_LIMIT {
            return fail(&format!(
                "ui layout: {frames} frames x {n} layers exceeds 65536 layer-frames; split the frame window"
            ));
        }

        // Only allocate interval rows for the requested report. For large detailed
        // reports count actual rows before allocating their JSON or starting a render.
        let mut times = if count_rows { self.at.clone() } else { vec![] };
        times.extend((self.start..=self.end).map(|f| f as f64 / self.fps));
        sort(&mut times);
        if times.len().saturating_mul(n.max(1)) > SCAN_LIMIT && times.len() > frames {
            return fail(
                "ui.measure.all layout exceeds 65536 layer-times including report_at; split the window",
            );
        }
        let mut remaining = ROW_LIMIT;
        let mut rows = 0;
        let mut result = LayoutRuns::default();
        let mut active = Vec::with_capacity(n);
        let screen = [0., 0., self.w as f64, self.h as f64];
        let mut neighbors = vec![false; self.nodes.len()];
        for t in times {
            let frame = (t * self.fps).round() as usize;
            let record =
                runs && (self.start..=self.end).contains(&frame) && t == frame as f64 / self.fps;
            let states = self.measured_states(t);
            active.clear();
            active.extend(layers.iter().copied().filter(|&i| valid(states[i].b)));
            rows += usize::from(!self.camera.0.is_empty());
            for (j, &i) in active.iter().enumerate() {
                let b = states[i].b;
                let safe = overflow(b, self.safe);
                rows += 1 + self.nodes[i].anchors.len() + usize::from(safe.is_some());
                if record {
                    result.boxes.add((i, i), frame, 0., &mut remaining)?;
                    for (table, excess) in [
                        (&mut result.safe, safe),
                        (&mut result.clip, overflow(b, screen)),
                    ] {
                        if let Some(d) = excess {
                            table.add(
                                (i, i),
                                frame,
                                d.into_iter().fold(0., f64::max),
                                &mut remaining,
                            )?;
                        }
                    }
                }
                for &other in &active[j + 1..] {
                    if !peers(&self.nodes[i].id, &self.nodes[other].id) {
                        continue;
                    }
                    neighbors[i] = true;
                    neighbors[other] = true;
                    let x = intersect(b, states[other].b);
                    if valid(x) {
                        rows += 1;
                        if record {
                            result
                                .overlaps
                                .add((i, other), frame, area(x), &mut remaining)?;
                        }
                    }
                }
                rows += usize::from(neighbors[i]);
                neighbors[i] = false;
            }
            if count_rows && rows > ROW_LIMIT {
                return fail(
                    "ui.measure.all layout exceeds 300000 rows; use ui.report [\"layout_runs\"] for intervals or split the window",
                );
            }
        }
        self.layout_runs = result;
        Ok(())
    }
}
