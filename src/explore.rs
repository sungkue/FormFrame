//! Resident 3x3 sweep with soft flags; never calls the probe directly, scoring comes from the evaluator.
use crate::R;
use crate::contract_types::{ParamSpec, PatchFragment, ProbeReport, atomic_write};
use crate::image::Image;
use crate::json::{J, arr, num, st};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub struct CellEval {
    pub report: ProbeReport,
    /// Higher is better.
    pub score: f32,
    pub thumb: Option<Image>,
}

pub struct ExploreResult {
    /// 1-based row-major cell (x = axis0 fastest, y = axis1); best unflagged, else least severe.
    pub hint_cell: Option<usize>,
    /// 1-based cell -> violation codes; only flagged cells.
    pub flags: Vec<(usize, Vec<&'static str>)>,
    /// Axis names used (max 2).
    pub axes: Vec<String>,
    /// The 3 values per axis.
    pub axis_values: Vec<[f32; 3]>,
    pub cells: Vec<Vec<(String, f32)>>,
    /// Contact sheet of 256 px wide tiles at the shot's aspect ratio; every cell kept.
    pub sheet: Image,
}

/// Round to 4 significant digits.
fn round4(v: f32) -> f64 {
    let v = v as f64;
    if v == 0.0 || !v.is_finite() {
        return v;
    }
    let p = 10f64.powi(3 - v.abs().log10().floor() as i32);
    (v * p).round() / p
}

impl ExploreResult {
    /// Ultra-compact summary; the caller/LLM picks the cell.
    pub fn to_json(&self, sheet_path: &str) -> J {
        let mut m = BTreeMap::new();
        m.insert("sheet".to_string(), st(sheet_path));
        let mut ax = BTreeMap::new();
        for (k, name) in ["x", "y"].iter().zip(&self.axes) {
            ax.insert(k.to_string(), st(name));
        }
        m.insert("axes".to_string(), J::Obj(ax));
        let grid = self
            .axis_values
            .iter()
            .map(|v| arr(v.iter().map(|&x| J::Num(round4(x)))));
        m.insert("grid".to_string(), arr(grid));
        if !self.flags.is_empty() {
            let f = self
                .flags
                .iter()
                .map(|(c, codes)| (c.to_string(), arr(codes.iter().map(|&k| st(k)))))
                .collect();
            m.insert("flags".to_string(), J::Obj(f));
        }
        m.insert("hint_cell".to_string(), self.hint_cell.map_or(J::Null, num));
        J::Obj(m)
    }

    /// `cell` is 1-based like `hint_cell`; holds only the swept axis params.
    pub fn cell_patch(&self, cell: usize, scope: &str) -> Option<PatchFragment> {
        let c = self.cells.get(cell.checked_sub(1)?)?;
        let mut params: Vec<(String, J)> = self
            .axes
            .iter()
            .filter_map(|a| {
                c.iter()
                    .find(|(n, _)| n == a)
                    .map(|(n, v)| (n.clone(), J::Num(*v as f64)))
            })
            .collect();
        params.sort_by(|a, b| a.0.cmp(&b.0)); // canonical order, same as a fragment read back from JSON
        Some(PatchFragment {
            scope: scope.to_string(),
            params,
        })
    }

    /// Writes `dir/cell-{n}.patch.json` for every cell; paths in cell order.
    pub fn write_cell_patches(&self, dir: &Path, scope: &str) -> R<Vec<PathBuf>> {
        (1..=self.cells.len())
            .filter_map(|n| self.cell_patch(n, scope).map(|f| (n, f)))
            .map(|(n, f)| {
                let p = dir.join(format!("cell-{n}.patch.json"));
                atomic_write(&p, f.to_json().dump().as_bytes())?;
                Ok(p)
            })
            .collect()
    }
}

/// Unique per shard and step so parallel workers never overwrite each other's sheets.
/// Sheet tile width in px; height follows the shot's aspect ratio.
const TILE_W: usize = 256;

pub fn sheet_path(root: &Path, shard_id_hex: &str, step: u32) -> PathBuf {
    root.join("explore")
        .join(format!("sheet_{shard_id_hex}_s{step}.png"))
}

/// Three distinct in-range values around `cur`. A window that pokes past a bound is shifted inward
/// (so no cell is clamped onto its neighbour); a range narrower than the window is spread evenly.
fn axis_values(spec: &ParamSpec, cur: f32) -> [f32; 3] {
    let (lo, hi) = (spec.min, spec.max);
    let log = spec.log_scale && lo > 0.0 && cur > 0.0;
    let k = if log {
        (1.0 + 4.0 * spec.jnd_step / cur).max(1.5)
    } else {
        1.0
    };
    let s = (2.0 * spec.jnd_step).max((hi - lo) / 6.0);
    let at = |c: f32, n: f32| if log { c * k.powf(n) } else { c + n * s };
    let mut centre = cur.clamp(lo, hi);
    if at(centre, 1.0) > hi {
        centre = at(hi, -1.0);
    }
    if at(centre, -1.0) < lo {
        centre = at(lo, 1.0);
    }
    let v = [at(centre, -1.0), centre, at(centre, 1.0)].map(|x| x.clamp(lo, hi));
    if v[0] < v[1] && v[1] < v[2] {
        return v;
    }
    let mid = if log {
        (lo * hi).sqrt()
    } else {
        0.5 * (lo + hi)
    };
    [lo, mid, hi]
}

fn border(img: &mut Image, thick: usize, c: [u8; 3]) {
    let (w, h) = (img.w as i32, img.h as i32);
    for t in 0..(thick as i32).min(w / 2).min(h / 2) {
        for x in 0..w {
            img.put(x, t, c);
            img.put(x, h - 1 - t, c);
        }
        for y in 0..h {
            img.put(t, y, c);
            img.put(w - 1 - t, y, c);
        }
    }
}

/// Spreads 1-2 `axes` over 3 values each (log or linear per spec) around `base`, evaluates each cell.
pub fn explore(
    base: &[(String, f32)],
    axes: &[ParamSpec],
    eval: &mut dyn FnMut(&[(String, f32)]) -> CellEval,
) -> ExploreResult {
    let axes = &axes[..axes.len().min(2)];
    let values: Vec<[f32; 3]> = axes
        .iter()
        .map(|a| {
            let cur = base
                .iter()
                .find(|(n, _)| *n == a.name)
                .map_or(a.default, |p| p.1);
            axis_values(a, cur)
        })
        .collect();

    // Cell i: axis d value = vals[i / 3^d % 3], so axis0 = x (columns), axis1 = y (rows).
    let count = 3usize.pow(axes.len() as u32);
    let cells: Vec<Vec<(String, f32)>> = (0..count)
        .map(|i| {
            let mut p = base.to_vec();
            for (d, (a, vals)) in axes.iter().zip(&values).enumerate() {
                let v = vals[i / 3usize.pow(d as u32) % 3];
                match p.iter_mut().find(|(n, _)| *n == a.name) {
                    Some(slot) => slot.1 = v,
                    None => p.push((a.name.clone(), v)),
                }
            }
            p
        })
        .collect();

    let evals: Vec<CellEval> = cells.iter().map(|c| eval(c)).collect();
    let flagged = |i: usize| !evals[i].report.is_ok();
    let flags: Vec<(usize, Vec<&'static str>)> = (0..count)
        .filter(|&i| flagged(i))
        .map(|i| {
            (
                i + 1,
                evals[i].report.violations.iter().map(|v| v.code).collect(),
            )
        })
        .collect();
    let dist = |i: usize| (i / 3).abs_diff(1) + (i % 3).abs_diff(1);
    let sev = |i: usize| {
        evals[i]
            .report
            .violations
            .iter()
            .map(|v| v.score)
            .sum::<f32>()
    };
    let mut hint: Option<usize> = None;
    if (0..count).any(|i| !flagged(i)) {
        for i in (0..count).filter(|&i| !flagged(i)) {
            if hint.is_none_or(|b| {
                evals[i].score > evals[b].score
                    || (evals[i].score == evals[b].score && dist(i) < dist(b))
            }) {
                hint = Some(i);
            }
        }
    } else {
        for i in 0..count {
            if hint.is_none_or(|b| {
                sev(i) < sev(b) || (sev(i) == sev(b) && evals[i].score > evals[b].score)
            }) {
                hint = Some(i);
            }
        }
    }

    // Tiles keep the shot's aspect ratio (first thumb), TILE_W wide, so the sheet never distorts the frame.
    let cols = count.min(3);
    let rows = count.div_ceil(3);
    let aspect = evals
        .iter()
        .filter_map(|e| e.thumb.as_ref())
        .find(|t| t.w > 0 && t.h > 0)
        .map_or(1.0, |t| t.h as f32 / t.w as f32);
    let (tw, th_px) = (TILE_W, ((TILE_W as f32 * aspect).round() as usize).max(1));
    let mut sheet = Image::new(cols * tw, rows * th_px);
    for (i, ev) in evals.iter().enumerate() {
        let mut t = Image::new(tw, th_px);
        if let Some(th) = ev.thumb.as_ref().filter(|th| th.w > 0 && th.h > 0) {
            for y in 0..th_px {
                for x in 0..tw {
                    let s = 3 * ((y * th.h / th_px) * th.w + x * th.w / tw);
                    t.put(
                        x as i32,
                        y as i32,
                        [th.rgb[s], th.rgb[s + 1], th.rgb[s + 2]],
                    );
                }
            }
        }
        if hint == Some(i) {
            border(&mut t, 3, [40, 200, 80]);
        } else if flagged(i) {
            border(&mut t, 2, [230, 140, 30]);
        }
        sheet.paste((i % 3) * tw, (i / 3) * th_px, &t);
    }

    ExploreResult {
        hint_cell: hint.map(|i| i + 1),
        flags,
        axes: axes.iter().map(|a| a.name.clone()).collect(),
        axis_values: values,
        cells,
        sheet,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contract_types::{CostTier, ProbeViolation};

    fn spec(name: &str, min: f32, max: f32, default: f32, jnd: f32, log: bool) -> ParamSpec {
        ParamSpec {
            name: name.into(),
            min,
            max,
            default,
            jnd_step: jnd,
            log_scale: log,
            cost: CostTier::UniformHot,
            auto_inferred: false,
        }
    }

    fn get(p: &[(String, f32)], n: &str) -> f32 {
        p.iter().find(|(k, _)| k == n).map_or(0.0, |x| x.1)
    }

    fn mock(p: &[(String, f32)]) -> CellEval {
        let (g, f) = (get(p, "gain"), get(p, "falloff"));
        let mut report = ProbeReport::default();
        if g > 4.0 {
            report.violations.push(ProbeViolation {
                code: "SKIRT_SPILL_EXCEEDED",
                score: 1.0,
                detail: String::new(),
            });
        }
        let score = -(g - 2.0).powi(2) - (f.ln() - 6f32.ln()).powi(2);
        CellEval {
            report,
            score,
            thumb: None,
        }
    }

    fn axes2() -> Vec<ParamSpec> {
        vec![
            spec("gain", 0.0, 18.0, 3.0, 0.1, false),
            spec("falloff", 1.0, 20.0, 6.0, 0.5, true),
        ]
    }

    fn flagged_cells(r: &ExploreResult) -> Vec<usize> {
        (0..9)
            .filter(|&i| get(&r.cells[i], "gain") > 4.0)
            .map(|i| i + 1)
            .collect()
    }

    #[test]
    fn keeps_all_cells_flags_and_hints_best_unflagged() {
        let r = explore(&[], &axes2(), &mut |p| mock(p));
        assert_eq!(r.cells.len(), 9);
        let expect = flagged_cells(&r);
        assert!(!expect.is_empty());
        assert_eq!(r.flags.iter().map(|f| f.0).collect::<Vec<_>>(), expect);
        assert!(r.flags.iter().all(|f| f.1 == vec!["SKIRT_SPILL_EXCEEDED"]));
        let best = (1..=9)
            .filter(|i| !expect.contains(i))
            .max_by(|&a, &b| {
                mock(&r.cells[a - 1])
                    .score
                    .total_cmp(&mock(&r.cells[b - 1]).score)
            })
            .unwrap();
        assert_eq!(r.hint_cell, Some(best));
        assert_eq!(r.axes, vec!["gain", "falloff"]);
        assert_eq!((r.sheet.w, r.sheet.h % TILE_W), (3 * TILE_W, 0)); // no thumbs: square tiles
        assert!(r.to_json("s.png").dump().len() < 260);
    }

    #[test]
    fn sheet_paths_are_unique_per_shard_and_step() {
        let root = Path::new("tmp");
        let mut paths: Vec<PathBuf> = std::thread::scope(|s| {
            let hs: Vec<_> = (0..4)
                .flat_map(|sh| (0..2).map(move |st| (sh, st)))
                .map(|(sh, st)| s.spawn(move || sheet_path(root, &format!("{sh:08x}"), st)))
                .collect();
            hs.into_iter().map(|h| h.join().unwrap()).collect()
        });
        paths.sort();
        paths.dedup();
        assert_eq!(paths.len(), 8);
    }

    #[test]
    fn cell_patch_holds_only_axis_params() {
        let base = vec![("gain".to_string(), 3.0), ("extra".to_string(), 7.0)];
        let r = explore(&base, &axes2(), &mut |p| mock(p));
        let f = r.cell_patch(5, "sc").unwrap();
        assert_eq!(f.scope, "sc");
        let names: Vec<&str> = f.params.iter().map(|p| p.0.as_str()).collect();
        assert_eq!(names, vec!["falloff", "gain"]);
        assert!(r.cell_patch(0, "sc").is_none() && r.cell_patch(10, "sc").is_none());
    }

    #[test]
    fn cell_patches_roundtrip() {
        let r = explore(&[], &axes2(), &mut |p| mock(p));
        let dir = std::env::temp_dir().join(format!("ff_explore_{}_{:p}", std::process::id(), &r));
        let paths = r.write_cell_patches(&dir, "sc").unwrap();
        assert_eq!(paths.len(), 9);
        for (i, p) in paths.iter().enumerate() {
            let text = std::fs::read_to_string(p).unwrap();
            let back =
                PatchFragment::from_json(&crate::json::parse(text.as_bytes()).unwrap()).unwrap();
            assert_eq!(Some(back), r.cell_patch(i + 1, "sc"));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn one_axis_gives_three_cells() {
        let r = explore(&[], &axes2()[..1], &mut |p| mock(p));
        assert_eq!(r.cells.len(), 3);
        assert_eq!(r.axis_values.len(), 1);
        assert_eq!((r.sheet.w, r.sheet.h % TILE_W), (3 * TILE_W, 0)); // no thumbs: square tiles
        assert!(!r.to_json("s.png").dump().contains("\"y\""));
    }

    #[test]
    fn all_flagged_hints_least_severe() {
        let r = explore(&[], &axes2(), &mut |p| {
            let mut c = mock(p);
            let sev = get(p, "gain");
            c.report.violations = vec![ProbeViolation {
                code: "SKIRT_SPILL_EXCEEDED",
                score: sev,
                detail: String::new(),
            }];
            c
        });
        assert_eq!(r.flags.len(), 9);
        assert_eq!(r.cells.len(), 9);
        let hint = r.hint_cell.unwrap();
        let min = r
            .cells
            .iter()
            .map(|c| get(c, "gain"))
            .fold(f32::MAX, f32::min);
        assert_eq!(get(&r.cells[hint - 1], "gain"), min);
    }

    #[test]
    fn sheet_tiles_keep_shot_aspect() {
        let r = explore(&[], &axes2(), &mut |p| {
            let mut c = mock(p);
            c.thumb = Some(Image::new(320, 180));
            c
        });
        assert_eq!((r.sheet.w, r.sheet.h), (3 * TILE_W, 3 * 144));
    }

    #[test]
    fn values_stay_distinct_inside_bounds() {
        // At the upper bound the window shifts inward instead of clamping two cells onto 64.
        let v = axis_values(&spec("bloom.radius", 1.0, 64.0, 64.0, 1.2, false), 64.0);
        assert!(v[0] < v[1] && v[1] < v[2] && v[2] <= 64.0, "{v:?}");
        let v = axis_values(&spec("glow_gain", 0.1, 8.0, 7.9, 0.79, true), 7.9);
        assert!(v[0] < v[1] && v[1] < v[2] && v[2] <= 8.0, "{v:?}");
        // A range narrower than the window spreads evenly.
        assert_eq!(
            axis_values(&spec("vignette", 0.0, 1.0, 0.5, 2.0, false), 0.5),
            [0.0, 0.5, 1.0]
        );
    }
}
