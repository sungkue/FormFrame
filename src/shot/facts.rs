use crate::{R, fail, json::*};
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct Changes {
    prior: Vec<u8>,
    rows: Vec<J>,
    run: usize,
    longest: (usize, usize),
}
impl Changes {
    pub(super) fn push(&mut self, frame: usize, rgb: &[u8]) {
        let mut row = arr([num(frame), J::Null, J::Null, J::Null]);
        if self.prior.is_empty() {
            self.run = frame;
            self.longest = (frame, frame);
        } else {
            let (mut count, mut sum, mut peak) = (0usize, 0u64, 0u8);
            for (a, b) in rgb
                .as_chunks::<3>()
                .0
                .iter()
                .zip(self.prior.as_chunks::<3>().0)
            {
                if a == b {
                    continue;
                }
                count += 1;
                for k in 0..3 {
                    let d = a[k].abs_diff(b[k]);
                    sum += d as u64;
                    peak = peak.max(d);
                }
            }
            if count != 0 {
                self.run = frame;
            }
            if frame - self.run > self.longest.1 - self.longest.0 {
                self.longest = (self.run, frame);
            }
            row = arr([
                num(frame),
                num(count),
                J::Num(sum as f64 / rgb.len() as f64),
                num(peak as usize),
            ]);
        }
        self.prior.clear();
        self.prior.extend_from_slice(rgb);
        self.rows.push(row);
    }
    pub(super) fn finish(self, data: &mut J, fps: f64) {
        let (first, last) = self.longest;
        data["pixel_changes"] = obj([
            (
                "cols",
                arr(["frame", "changed_px", "mean_abs_rgb8", "max_abs_rgb8"].map(st)),
            ),
            ("rows", arr(self.rows)),
        ]);
        data["pixels"] = obj([
            (
                "source",
                st("final RGB8 before encoding, previous rendered frame"),
            ),
            ("longest_equal", arr([num(first), num(last)])),
            ("equal_s", J::Num((last - first + 1) as f64 / fps)),
        ]);
    }
}

#[derive(Default)]
struct Extrema {
    hits: usize,
    lo: (f64, usize),
    hi: (f64, usize),
}
impl Extrema {
    fn add(&mut self, v: f64, f: usize) {
        if self.hits == 0 || v < self.lo.0 {
            self.lo = (v, f);
        }
        if self.hits == 0 || v > self.hi.0 {
            self.hi = (v, f);
        }
        self.hits += 1;
    }
    fn row(self) -> J {
        arr([
            J::Num(self.lo.0),
            num(self.lo.1),
            J::Num(self.hi.0),
            num(self.hi.1),
            num(self.hits),
        ])
    }
}

fn columns(t: &J) -> R<Vec<&str>> {
    t["cols"].items()?.iter().map(J::s).collect()
}
fn key(cols: &[&str], name: &str) -> Option<usize> {
    cols.iter().position(|&c| c == name)
}

// report_at may include times between frames or outside the output window.
fn sample_frame(t: f64, fps: f64, window: Option<[f64; 2]>) -> Option<usize> {
    let frame = (t * fps).round();
    (frame >= 0. && t == frame / fps && window.is_none_or(|[lo, hi]| lo <= frame && frame <= hi))
        .then_some(frame as usize)
}

pub(crate) fn summarize(ui: &J) -> R<J> {
    let s = &ui["sampling"];
    let frames = s["frames"].list()?;
    let window = s["window"].numbers::<2>().ok();
    let mut info = obj([
        ("window", s["window"].clone()),
        ("n", num(frames.len())),
        ("first", frames.first().cloned().unwrap_or_default()),
        ("last", frames.last().cloned().unwrap_or_default()),
        ("all_frames", s["all_frames"].clone()),
        ("pixel_source", s["pixel_source"].clone()),
    ]);
    if s["frames"] == J::Null
        && (s["layout_all"] == J::Bool(true) || ui["layout_runs"] != J::Null)
        && let Some([first, last]) = window
    {
        info["n"] = J::Num(last - first + 1.);
        info["first"] = J::Num(first);
        info["last"] = J::Num(last);
        info["all_frames"] = J::Bool(true);
        info["step"] = num(1);
    } else if s["frames"] == J::Null && ui["pixel_changes"] != J::Null {
        let rows = ui["pixel_changes"]["rows"].items()?;
        if let (Some(a), Some(b)) = (rows.first(), rows.last()) {
            info["n"] = num(rows.len());
            info["first"] = a
                .items()?
                .first()
                .ok_or("pixel_changes missing frame")?
                .clone();
            info["last"] = b
                .items()?
                .first()
                .ok_or("pixel_changes missing frame")?
                .clone();
            info["all_frames"] = J::Bool(true);
            info["pixel_source"] = ui["pixels"]["source"].clone();
        }
    }
    if frames.len() >= 2 {
        let stride = frames[1].f()? - frames[0].f()?;
        if frames.windows(2).all(|w| {
            w[1].f()
                .ok()
                .zip(w[0].f().ok())
                .is_some_and(|(a, b)| a - b == stride)
        }) {
            info["step"] = J::Num(stride);
        }
    }
    let mut out = obj([
        ("sampling", info),
        ("extrema", st("min frame max frame valid_n")),
    ]);
    if s["fps"] != J::Null {
        out["sampling"]["fps"] = s["fps"].clone();
    }
    if s["outside_window"] != J::Null {
        out["sampling"]["outside_window"] = s["outside_window"].clone();
    }
    if ui["layout"] != J::Null {
        let fps = s["fps"].f()?;
        out["sampling"]["layout_all"] = s["layout_all"].clone();
        out["layout"] = obj([]);
        for (name, table) in ui["layout"].obj()? {
            let rows = table["rows"].items()?;
            let time = key(&columns(table)?, "t").ok_or("layout missing time column")?;
            let measure = matches!(name.as_str(), "safe" | "overlaps" | "gaps");
            let mut n = 0;
            let mut bounds = Extrema::default();
            let mut runs: Vec<(usize, usize)> = vec![];
            for r in rows {
                let cells = r.items()?;
                let Some(f) = sample_frame(cells.get(time).ok_or("missing t")?.f()?, fps, window)
                else {
                    continue;
                };
                n += 1;
                if !measure {
                    continue;
                }
                let v = match name.as_str() {
                    "safe" => cells
                        .get(2)
                        .ok_or("missing over_px")?
                        .numbers::<4>()?
                        .into_iter()
                        .fold(0., f64::max),
                    "gaps" => cells.get(3).ok_or("missing gap_h")?.f()?,
                    _ => cells
                        .get(3)
                        .ok_or("missing area_a")?
                        .f()?
                        .max(cells.get(4).ok_or("missing area_b")?.f()?),
                };
                bounds.add(v, f);
                if let Some(last) = runs.last_mut()
                    && f <= last.1.saturating_add(1)
                {
                    last.1 = f;
                } else {
                    runs.push((f, f));
                }
            }
            let mut stats = obj([("n", num(n))]);
            if table["total_rows"] != J::Null {
                stats["total_rows"] = table["total_rows"].clone();
                stats["returned_rows"] = num(rows.len());
            }
            if n != rows.len() {
                stats["off_frame_n"] = num(rows.len() - n);
            }
            if bounds.hits != 0 {
                stats[match name.as_str() {
                    "safe" => "max_over_px",
                    "gaps" => "gap_h",
                    _ => "larger_area_fraction",
                }] = bounds.row();
                stats["run_count"] = num(runs.len());
                stats["runs_first8"] =
                    arr(runs.into_iter().take(8).map(|(a, b)| arr([num(a), num(b)])));
            }
            out["layout"][name] = stats;
        }
    }
    for name in [
        "kinematics",
        "exposure",
        "palette",
        "effects",
        "pixel_changes",
        "shader_objects",
    ] {
        let t = &ui[name];
        if *t == J::Null {
            continue;
        }
        let cols = columns(t)?;
        let frame = key(&cols, "frame").ok_or("missing frame column")?;
        let id = key(&cols, "id");
        let mut groups: BTreeMap<&str, BTreeMap<String, Extrema>> = BTreeMap::new();
        for r in t["rows"].items()? {
            let row = r.items()?;
            if row.len() != cols.len() {
                return fail("facts: row width mismatch");
            }
            let f = row[frame].u()?;
            let group = groups
                .entry(match id {
                    Some(k) => row[k].s()?,
                    None => "scene",
                })
                .or_default();
            for (&c, v) in cols.iter().zip(row) {
                if matches!(c, "frame" | "t_s" | "prev_frame" | "id") {
                    continue;
                }
                if let J::Num(n) = v {
                    group.entry(c.to_owned()).or_default().add(*n, f);
                } else if let J::Arr(v) = v
                    && v.len() == 2
                    && c != "blockers"
                    && v.iter().all(|x| matches!(x, J::Num(_)))
                {
                    let (x, y) = (v[0].f()?, v[1].f()?);
                    if c == "origin_px" {
                        group.entry("x_px".into()).or_default().add(x, f);
                        group.entry("y_px".into()).or_default().add(y, f);
                    } else {
                        group
                            .entry(format!("{c}_norm"))
                            .or_default()
                            .add(x.hypot(y), f);
                    }
                }
            }
        }
        out[name] = obj([
            ("n", num(t["rows"].items()?.len())),
            (
                "by_id",
                J::Obj(
                    groups
                        .into_iter()
                        .map(|(id, group)| {
                            (
                                id.to_owned(),
                                J::Obj(group.into_iter().map(|(c, e)| (c, e.row())).collect()),
                            )
                        })
                        .collect(),
                ),
            ),
        ]);
    }
    for (name, v) in ui.obj()? {
        if out[name] == J::Null && !matches!(name.as_str(), "cols" | "rows" | "expanded") {
            out[name] = v.clone();
        }
    }
    if !ui["rows"].list()?.is_empty() {
        out["cols"] = ui["cols"].clone();
        out["rows"] = ui["rows"].clone();
    }
    if ui["expanded"] != J::Null {
        out["expanded_n"] = num(ui["expanded"]["rows"].items()?.len());
    }
    Ok(out)
}

pub(super) fn reply(j: &J, ui: J) -> J {
    if j["compact"] != J::Bool(true) {
        return ui;
    }
    let mut result = match summarize(&ui) {
        Ok(r) => r,
        Err(_) => return ui,
    };
    if j["facts_out"] != J::Null && j["dry_run"] != J::Bool(true) {
        result["facts_out"] = j["facts_out"].clone();
    }
    result
}

// The writer emits cols before rows. With reordered input the final selection
// below still works, but row filtering must wait until we have the columns.
fn project(p: &mut Parser<'_>, d: usize, path: &[&str], range: Option<(usize, usize)>) -> R<J> {
    p.fields(d, |p, field, prior| {
        if let Some((part, tail)) = path.split_first() {
            if field == *part {
                return project(p, d + 1, tail, range);
            }
            if d == 0 && field == "sampling" {
                return p.fields(d + 1, |p, key, _| {
                    if matches!(key, "fps" | "window") {
                        return p.value(d + 2);
                    }
                    p.skip(d + 2)?;
                    Ok(J::Null)
                });
            }
            p.skip(d + 1)?;
            return Ok(J::Null);
        }
        if field == "rows"
            && let Some((lo, hi)) = range
            && let Some(cols) = prior.get("cols")
            && let Ok(cols) = cols.items()
            && let Some(f) = cols.iter().position(|c| c.s().ok() == Some("frame"))
        {
            let id = cols.iter().position(|c| c.s().ok() == Some("id"));
            let mut rows = Vec::new();
            let mut row = Vec::new();
            p.elements(d + 1, |p, _| {
                let mut keep = true;
                let width = p.elements(d + 2, |p, i| {
                    if !keep && Some(i) != id {
                        return p.skip(d + 3);
                    }
                    let v = p.value(d + 3)?;
                    if i == f {
                        keep = (lo..=hi).contains(&v.u()?);
                    }
                    if Some(i) == id {
                        v.s()?;
                    }
                    row.push(v);
                    Ok(())
                })?;
                if width != cols.len() {
                    return fail("facts: row width mismatch");
                }
                if keep {
                    rows.push(J::Arr(std::mem::take(&mut row)));
                } else {
                    row.clear();
                }
                Ok(())
            })?;
            return Ok(J::Arr(rows));
        }
        p.value(d + 1)
    })
}

pub(crate) fn query(args: &[String]) -> R<J> {
    let mut args = args.to_vec();
    let diff = crate::cli::option(&mut args, "--diff")?;
    if args.is_empty() || args.len() > 4 {
        return fail("tool facts FILE [table [first:last [id]]] [--diff OLD]");
    }
    let Some(name) = args.get(1) else {
        if diff.is_some() {
            return fail("--diff requires a table");
        }
        return summarize(&parse(&std::fs::read(&args[0])?)?);
    };
    let (lo, hi) = if let Some(range) = args.get(2) {
        let (a, b) = range
            .split_once(':')
            .ok_or("expected first:last inclusive")?;
        (a.parse::<usize>()?, b.parse::<usize>()?)
    } else {
        (0, usize::MAX)
    };
    if lo > hi {
        return fail("reversed frame range");
    }
    let path: Vec<_> = name.split('.').collect();
    let read = |file: &str| {
        let data = std::fs::read(file)?;
        parse_with(&data, |p| {
            project(p, 0, &path, args.get(2).map(|_| (lo, hi)))
        })
    };
    let data = read(&args[0])?;
    let get = |mut t: J| -> R<J> {
        for part in name.split('.') {
            let J::Obj(mut fields) = t else {
                return fail(&format!("no UI table '{name}'"));
            };
            t = fields.remove(part).unwrap_or_default();
        }
        if t["rows"] == J::Null {
            return fail(&format!("no UI table '{name}'"));
        }
        Ok(t)
    };
    let fps = data["sampling"]["fps"].f().ok();
    let window = data["sampling"]["window"].numbers::<2>().ok();
    let mut t = get(data)?;
    let cols = columns(&t)?;
    let by_frame = key(&cols, "frame");
    let interval = key(&cols, "first").zip(key(&cols, "last"));
    if interval.is_some() && args.len() == 2 && diff.is_none() {
        return Ok(t);
    }
    let Some(f) = by_frame
        .or_else(|| key(&cols, "t"))
        .or_else(|| key(&cols, "t_s"))
        .or_else(|| interval.map(|(a, _)| a))
    else {
        if args.len() > 2 || diff.is_some() {
            return fail("range and diff require a frame column");
        }
        return Ok(t);
    };
    let k = key(&cols, "id");
    let pair = key(&cols, "a").zip(key(&cols, "b"));
    if args.len() > 3 && k.is_none() && (by_frame.is_some() || pair.is_none()) {
        return fail("table has no id");
    }
    let width = cols.len();
    let take_rows = |table: &mut J| -> R<Vec<J>> {
        let J::Arr(rows) = std::mem::take(&mut table["rows"]) else {
            return fail("facts: expected rows array");
        };
        Ok(rows)
    };
    if by_frame.is_none() {
        if diff.is_some() {
            return fail("--diff requires a frame column");
        }
        let mut rows = vec![];
        for row in take_rows(&mut t)? {
            let v = row.items()?;
            if v.len() != width {
                return fail("facts: row width mismatch");
            }
            if let Some(id) = args.get(3) {
                let matched = if let Some(i) = k {
                    v[i].s()? == id
                } else if let Some((a, b)) = pair {
                    v[a].s()? == id || v[b].s()? == id
                } else {
                    false
                };
                if !matched {
                    continue;
                }
            }
            if let Some((first, last)) = interval {
                if v[first].u()? > hi || v[last].u()? < lo {
                    continue;
                }
            } else if args.len() > 2 && name == "expanded" {
                if v[f] == J::Null {
                    continue;
                }
                let [first, last] = v[f].numbers::<2>()?;
                let fps = fps.ok_or("missing sampling.fps")?;
                if first > hi as f64 / fps || last < lo as f64 / fps {
                    continue;
                }
            } else if args.len() > 2 {
                let Some(frame) =
                    sample_frame(v[f].f()?, fps.ok_or("missing sampling.fps")?, window)
                else {
                    continue;
                };
                if !(lo..=hi).contains(&frame) {
                    continue;
                }
            }
            rows.push(row);
        }
        let mut out = obj([("cols", t["cols"].clone()), ("rows", arr(rows))]);
        if t["total_rows"] != J::Null {
            out["total_rows"] = t["total_rows"].clone();
        }
        return Ok(out);
    }
    let columns = t["cols"].clone();
    let select = |mut table: J| -> R<BTreeMap<(usize, String), J>> {
        if columns != table["cols"] {
            return fail("facts: column mismatch");
        }
        let mut rows = BTreeMap::new();
        for r in take_rows(&mut table)? {
            let a = r.items()?;
            if a.len() != width {
                return fail("facts: row width mismatch");
            }
            let frame = a[f].u()?;
            let id = match k {
                Some(i) => a[i].s()?,
                None => "",
            };
            if (lo..=hi).contains(&frame)
                && args.get(3).is_none_or(|x| x == id)
                && rows.insert((frame, id.to_owned()), r).is_some()
            {
                return fail("facts: duplicate frame/id");
            }
        }
        Ok(rows)
    };
    let mut rows = select(t)?;
    let mut out = obj([]);
    if let Some(file) = diff {
        let mut old = select(get(read(&file)?)?)?;
        rows.retain(|k, v| old.remove(k).as_ref() != Some(v));
        out["removed"] = arr(old.into_keys().map(|(f, id)| arr([num(f), st(&id)])));
    }
    out["cols"] = columns;
    out["rows"] = arr(rows.into_values());
    Ok(out)
}

#[test]
fn facts_projection_keeps_selected_rows_and_validates_the_rest() {
    let input = r#"{"other":[["x",true,null],{"nested":[-0.3,1e4]}],"sampling":{"fps":25},"group":{"t":{"cols":["id","frame","v"],"rows":[["a",2,[-11.02,0]],["\u0062",3,{"s":"[]"}],["z",5,null]]}}}"#;
    let select = |s: &str| {
        parse_with(s.as_bytes(), |p| {
            project(p, 0, &["group", "t"], Some((3, 3)))
        })
    };
    let selected = select(input).unwrap();
    assert_eq!(selected["other"], J::Null);
    assert_eq!(selected["sampling"]["fps"], num(25));
    assert_eq!(
        selected["group"]["t"]["rows"],
        parse(br#"[["b",3,{"s":"[]"}]]"#).unwrap()
    );
    for bad in [
        input.replace("-11.02", "1e999"),
        input.replace("-11.02", "1.2.3"),
        input.replace("-11.02", r#""\ud800""#),
        input.replace(
            "-11.02",
            &format!("{}1{}", "[".repeat(101), "]".repeat(101)),
        ),
        input.replace("true,null", r#"{"k":1,"k":2}"#),
        input.replace("true,null", "null,"),
        input.replace(r#""z",5,null"#, r#""z",5"#),
        input.replace(r#""z",5,null"#, "0,5,null"),
        input.replace(r#""z",5,null"#, r#""z",5.5,null"#),
    ] {
        assert!(select(&bad).is_err(), "{bad}");
    }
}
