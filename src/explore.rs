//! Resident 3x3 sweep judged by the probe verdict; the evaluator renders and measures, this module ranks.
use crate::R;
use crate::contract_types::{ParamSpec, PatchFragment, ProbeReport, atomic_write};
use crate::image::Image;
use crate::json::{J, arr, num, st};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Explore's own verdict codes in a cell's report, beside the probe's: the cell's render failed.
pub const RENDER_FAILED: &str = "RENDER_FAILED";
/// The cell's values, applied to the job, fail `override_merge::check_patch`: not rendered, no patch exported.
pub const PATCH_REJECTED: &str = "PATCH_REJECTED";

pub struct CellEval {
    pub report: ProbeReport,
    /// Visibility of the rendered frame, higher is better; ranks cells only after the probe verdict (see `hint`).
    pub objective: f32,
    pub thumb: Option<Image>,
}

pub struct ExploreResult {
    /// 1-based row-major cell (x = axis0 fastest, y = axis1) picked by `hint`; None when no cell has a verdict.
    pub hint_cell: Option<usize>,
    /// 1-based cell -> violation codes; only flagged cells.
    pub flags: Vec<(usize, Vec<&'static str>)>,
    /// 1-based cell -> why its patch was not exported (`PATCH_REJECTED`).
    pub rejected: Vec<(usize, String)>,
    /// Axis names used (max 2).
    pub axes: Vec<String>,
    /// The 3 values per axis.
    pub axis_values: Vec<[f32; 3]>,
    pub cells: Vec<Vec<(String, f32)>>,
    /// Contact sheet of `cell_size` tiles, the cells' own pixels; every cell kept.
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
        if !self.rejected.is_empty() {
            let r = self.rejected.iter().map(|(c, why)| (c.to_string(), st(why)));
            m.insert("rejected".to_string(), J::Obj(r.collect()));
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

    /// Writes `dir/cell-{n}.patch.json` for every exported cell, paths in cell order; a rejected cell gets
    /// `dir/cell-{n}.rejected.txt` with its reason instead, so `--pick-cell n` can say why.
    pub fn write_cell_patches(&self, dir: &Path, scope: &str) -> R<Vec<PathBuf>> {
        let mut out = Vec::new();
        for n in 1..=self.cells.len() {
            if let Some((_, why)) = self.rejected.iter().find(|(c, _)| *c == n) {
                atomic_write(&dir.join(rejected_name(n)), why.as_bytes())?;
            } else if let Some(f) = self.cell_patch(n, scope) {
                let p = dir.join(format!("cell-{n}.patch.json"));
                atomic_write(&p, f.to_json().dump().as_bytes())?;
                out.push(p);
            }
        }
        Ok(out)
    }
}

/// File holding why cell `n` exported no patch.
pub fn rejected_name(n: usize) -> String {
    format!("cell-{n}.rejected.txt")
}

/// Unique per shard and step so parallel workers never overwrite each other's sheets.
pub fn sheet_path(root: &Path, shard_id_hex: &str, step: u32) -> PathBuf {
    root.join("explore")
        .join(format!("sheet_{shard_id_hex}_s{step}.png"))
}

/// Short edge of an explore cell, px. Cells keep the output's aspect, so every aspect shows the subject at the same
/// height (a 256 px long edge left a 2.39:1 frame 107 px tall). 216 is the largest short edge at which a row of three
/// 2.39:1 cells (3 x 516 = 1548 px) and their 3x3 sheet (1548 x 648, 1.0 MP) still reach a vision model unresized
/// (long edge <= 1568 px, <= 1.15 MP), so the sheet is read at the pixels the probe judged.
const CELL_SHORT: f64 = 216.0;
/// Long-edge budget of a sheet row of three cells: outputs wider than ~2.42:1 shrink the short edge instead.
const SHEET_EDGE: f64 = 1568.0;

/// Render size of one explore cell for a `w` x `h` output, also its sheet tile: never larger than the output.
pub fn cell_size(w: f64, h: f64) -> (usize, usize) {
    let (w, h) = (w.max(1.0), h.max(1.0));
    let s = (CELL_SHORT / w.min(h))
        .min(SHEET_EDGE / 3.0 / w.max(h))
        .min(1.0);
    let px = |v: f64| ((v * s).round() as usize).max(16);
    (px(w), px(h))
}

/// Neighbouring cells differ by this many just-noticeable steps: clearly apart on a cell, still local to the
/// current value (the log rule has always stepped 4 JND; linear axes stepped a sixth of their range, which on
/// a wide range jumped several stops at once).
const SWEEP_JND: f32 = 4.0;

/// The one step rule of every sweep axis: three evenly spaced values, the current value among them.
/// - Log (multiplicative: exposure, gain, intensity) axes step by a factor, evenly in stops: one stop (x2), or
///   SWEEP_JND JNDs when that is coarser, never past two stops (x4). One stop is the bracketing unit of exposure,
///   and the eye reads light ratios, not differences, so equal factors look equally far apart.
/// - Linear axes step SWEEP_JND JNDs (a heuristic JND is relative to the current value).
///
/// The current value is the centre cell; next to a bound it becomes the end cell on that side. Only when neither
/// fits does the window rest on the nearer bound, and a range narrower than the window is spread evenly over it.
fn axis_values(spec: &ParamSpec, cur: f32) -> [f32; 3] {
    let (lo, hi) = (spec.min, spec.max);
    let cur = cur.clamp(lo, hi);
    let log = spec.log_scale && lo > 0.0 && cur > 0.0;
    let k = (1.0 + SWEEP_JND * spec.jnd_step / cur).clamp(2.0, 4.0);
    let s = SWEEP_JND * spec.jnd_step;
    let at = |c: f32, n: f32| if log { c * k.powf(n) } else { c + n * s };
    // `c` is cell j (0..=2) of the window
    let window = |c: f32, j: f32| [at(c, -j), at(c, 1.0 - j), at(c, 2.0 - j)];
    let tol = 1e-5 * (hi - lo);
    let fits = |w: &[f32; 3]| w[0] < w[1] && w[0] >= lo - tol && w[2] <= hi + tol;
    let near_hi = if log {
        hi / cur < cur / lo
    } else {
        hi - cur < cur - lo
    };
    let rest = if near_hi {
        window(hi, 2.0)
    } else {
        window(lo, 0.0)
    };
    let mid = if log {
        (lo * hi).sqrt()
    } else {
        0.5 * (lo + hi)
    };
    [window(cur, 1.0), window(cur, 2.0), window(cur, 0.0), rest]
        .into_iter()
        .find(fits)
        .map_or([lo, mid, hi], |w| w.map(|x| x.clamp(lo, hi)))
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

/// The one hint rule: the lowest `probe::severity` wins (0 for a clean verdict, so a clean cell always beats a flagged
/// one, whatever its objective), then the higher objective, then the cell nearer the current values. A cell with no
/// verdict to rank (render failed, patch rejected: infinite severity) is never hinted.
fn hint(evals: &[CellEval]) -> Option<usize> {
    let dist = |i: usize| (i / 3).abs_diff(1) + (i % 3).abs_diff(1);
    (0..evals.len())
        .map(|i| (i, crate::probe::severity(&evals[i].report)))
        .filter(|(_, s)| s.is_finite())
        .min_by(|(a, sa), (b, sb)| {
            sa.total_cmp(sb)
                .then(evals[*b].objective.total_cmp(&evals[*a].objective))
                .then(dist(*a).cmp(&dist(*b)))
        })
        .map(|(i, _)| i)
}

/// Spreads 1-2 `axes` over 3 values each (`axis_values`) around `base`, evaluates each cell, and lays the cells
/// out as `tile` (= `cell_size`) sheet tiles.
pub fn explore(
    base: &[(String, f32)],
    axes: &[ParamSpec],
    tile: (usize, usize),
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
    let flags: Vec<(usize, Vec<&'static str>)> = (0..count)
        .filter(|&i| !evals[i].report.is_ok())
        .map(|i| {
            (
                i + 1,
                evals[i].report.violations.iter().map(|v| v.code).collect(),
            )
        })
        .collect();
    let rejected = evals
        .iter()
        .enumerate()
        .flat_map(|(i, e)| {
            e.report
                .violations
                .iter()
                .filter(|v| v.code == PATCH_REJECTED)
                .map(move |v| (i + 1, v.detail.clone()))
        })
        .collect();
    let hint = hint(&evals);

    let (cols, rows) = (count.min(3), count.div_ceil(3));
    let (tw, th) = tile;
    let mut sheet = Image::new(cols * tw, rows * th);
    for (i, ev) in evals.iter().enumerate() {
        let mut t = Image::new(tw, th);
        // The evaluator renders at `tile`, so this is a copy; another size is resampled to fit.
        if let Some(src) = ev.thumb.as_ref().filter(|s| s.w > 0 && s.h > 0) {
            for y in 0..th {
                for x in 0..tw {
                    let s = 3 * ((y * src.h / th) * src.w + x * src.w / tw);
                    t.put(
                        x as i32,
                        y as i32,
                        [src.rgb[s], src.rgb[s + 1], src.rgb[s + 2]],
                    );
                }
            }
        }
        if hint == Some(i) {
            border(&mut t, 3, [40, 200, 80]);
        } else if !ev.report.is_ok() {
            border(&mut t, 2, [230, 140, 30]);
        }
        sheet.paste((i % 3) * tw, (i / 3) * th, &t);
    }

    ExploreResult {
        hint_cell: hint.map(|i| i + 1),
        flags,
        rejected,
        axes: axes.iter().map(|a| a.name.clone()).collect(),
        axis_values: values,
        cells,
        sheet,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contract_types::{CostTier, FrameAovView, ProbeViolation};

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
                score: 7.0,
                detail: String::new(),
            });
        }
        let objective = -(g - 2.0).powi(2) - (f.ln() - 6f32.ln()).powi(2);
        CellEval {
            report,
            objective,
            thumb: None,
        }
    }

    fn axes2() -> Vec<ParamSpec> {
        vec![
            spec("gain", 0.0, 18.0, 3.0, 0.75, false), // 4 JND = 3: 0 / 3 / 6
            spec("falloff", 1.0, 20.0, 6.0, 0.5, true),
        ]
    }

    const TILE: (usize, usize) = (40, 20);

    fn flagged_cells(r: &ExploreResult) -> Vec<usize> {
        (0..9)
            .filter(|&i| get(&r.cells[i], "gain") > 4.0)
            .map(|i| i + 1)
            .collect()
    }

    #[test]
    fn keeps_all_cells_flags_and_hints_best_unflagged() {
        let r = explore(&[], &axes2(), TILE, &mut |p| mock(p));
        assert_eq!(r.cells.len(), 9);
        let expect = flagged_cells(&r);
        assert!(!expect.is_empty());
        assert_eq!(r.flags.iter().map(|f| f.0).collect::<Vec<_>>(), expect);
        assert!(r.flags.iter().all(|f| f.1 == vec!["SKIRT_SPILL_EXCEEDED"]));
        let best = (1..=9)
            .filter(|i| !expect.contains(i))
            .max_by(|&a, &b| {
                mock(&r.cells[a - 1])
                    .objective
                    .total_cmp(&mock(&r.cells[b - 1]).objective)
            })
            .unwrap();
        assert_eq!(r.hint_cell, Some(best));
        assert_eq!(r.axes, vec!["gain", "falloff"]);
        assert_eq!((r.sheet.w, r.sheet.h), (3 * TILE.0, 3 * TILE.1));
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
        let r = explore(&base, &axes2(), TILE, &mut |p| mock(p));
        let f = r.cell_patch(5, "sc").unwrap();
        assert_eq!(f.scope, "sc");
        let names: Vec<&str> = f.params.iter().map(|p| p.0.as_str()).collect();
        assert_eq!(names, vec!["falloff", "gain"]);
        assert!(r.cell_patch(0, "sc").is_none() && r.cell_patch(10, "sc").is_none());
    }

    fn temp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("ff_explore_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn cell_patches_roundtrip() {
        let r = explore(&[], &axes2(), TILE, &mut |p| mock(p));
        let dir = temp("roundtrip");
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
    fn rejected_cell_is_flagged_never_hinted_and_exports_its_reason() {
        let mut n = 0;
        let r = explore(&[], &axes2()[..1], TILE, &mut |p| {
            n += 1;
            let mut c = mock(p);
            if n == 2 {
                // the centre: would be the hint on objective alone
                c.objective = f32::MAX;
                c.report.violations.push(ProbeViolation {
                    code: PATCH_REJECTED,
                    score: 1.0,
                    detail: "gain: light_keys[0].gain overrides it".into(),
                });
            }
            c
        });
        // cell 3 (gain 6) is flagged by the mock probe, cell 2 by its rejected patch
        assert_eq!(r.flags.iter().map(|f| f.0).collect::<Vec<_>>(), vec![2, 3]);
        assert_eq!(r.rejected, vec![(2, "gain: light_keys[0].gain overrides it".to_string())]);
        assert_eq!(r.hint_cell, Some(1));
        assert!(r.to_json("s.png").dump().contains("\"rejected\""));
        let dir = temp("rejected");
        let paths = r.write_cell_patches(&dir, "sc").unwrap();
        assert_eq!(paths.len(), 2);
        assert!(!dir.join("cell-2.patch.json").exists());
        assert_eq!(
            std::fs::read_to_string(dir.join(rejected_name(2))).unwrap(),
            "gain: light_keys[0].gain overrides it"
        );
        let _ = std::fs::remove_dir_all(&dir);

        // nothing rendered: no hint at all
        let none = explore(&[], &axes2()[..1], TILE, &mut |_| CellEval {
            report: ProbeReport {
                violations: vec![ProbeViolation {
                    code: RENDER_FAILED,
                    score: 1.0,
                    detail: String::new(),
                }],
                suggested_patches: vec![],
            },
            objective: f32::MIN,
            thumb: None,
        });
        assert_eq!(none.hint_cell, None);
    }

    #[test]
    fn one_axis_gives_three_cells() {
        let r = explore(&[], &axes2()[..1], TILE, &mut |p| mock(p));
        assert_eq!(r.cells.len(), 3);
        assert_eq!(r.axis_values.len(), 1);
        assert_eq!((r.sheet.w, r.sheet.h), (3 * TILE.0, TILE.1));
        assert!(!r.to_json("s.png").dump().contains("\"y\""));
    }

    #[test]
    fn all_flagged_hints_least_severe() {
        let r = explore(&[], &axes2(), TILE, &mut |p| {
            let mut c = mock(p);
            c.report.violations = vec![ProbeViolation {
                code: "SKIRT_SPILL_EXCEEDED",
                score: 6.0 + get(p, "gain"),
                detail: String::new(),
            }];
            c
        });
        assert_eq!(r.flags.len(), 9);
        let hint = r.hint_cell.unwrap();
        let min = r
            .cells
            .iter()
            .map(|c| get(c, "gain"))
            .fold(f32::MAX, f32::min);
        assert_eq!(get(&r.cells[hint - 1], "gain"), min);
    }

    /// sRGB thumbnail -> the shot probe's verdict on it (hero mask = the centre box), as `frame_probe` judges a cell.
    fn judged(hero: [u8; 3]) -> CellEval {
        let (w, h) = (48usize, 27usize);
        let inside = |i: usize| (16..32).contains(&(i % w)) && (8..20).contains(&(i / w));
        let mut thumb = Image::new(w, h);
        let lin = |c: u8| {
            let c = c as f32 / 255.0;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        let mut rgba = Vec::new();
        for i in 0..w * h {
            let c = if inside(i) { hero } else { [20, 22, 28] };
            thumb.rgb[3 * i..3 * i + 3].copy_from_slice(&c);
            rgba.extend(c.map(lin));
            rgba.push(1.0);
        }
        let mask: Vec<u16> = (0..w * h).map(|i| u16::from(inside(i))).collect();
        let view = FrameAovView {
            width: w as u32,
            height: h as u32,
            linear_hdr_rgba: &rgba,
            depth: &[],
            mask_id: &mask,
        };
        let report = crate::probe::evaluate_frame_probe(&view, &[], &[], &[]);
        // brightest wins on objective alone, as luma contrast did for a blown-out cell
        let objective = hero.iter().map(|&c| c as f32).sum::<f32>();
        CellEval {
            report,
            objective,
            thumb: Some(thumb),
        }
    }

    #[test]
    fn hint_never_lands_on_a_black_or_clipped_cell() {
        let heroes = [[2, 2, 3], [170, 120, 100], [255, 255, 255]];
        let mut n = 0;
        let r = explore(&[], &axes2()[..1], (48, 27), &mut |_| {
            n += 1;
            judged(heroes[n - 1])
        });
        assert_eq!(r.flags, vec![(1, vec!["UNDEREXPOSED"]), (3, vec!["HIGHLIGHT_CLIPPED"])]);
        assert_eq!(r.hint_cell, Some(2));
        // tiles are the cells' own pixels: the middle of cell 2's subject
        let i = 3 * (14 * r.sheet.w + 48 + 24);
        assert_eq!(&r.sheet.rgb[i..i + 3], &[170, 120, 100]);
    }

    #[test]
    fn cell_size_keeps_the_output_aspect_at_a_216_px_short_edge() {
        assert_eq!(cell_size(1920.0, 804.0), (516, 216)); // 2.39:1 scope
        assert_eq!(cell_size(1920.0, 1080.0), (384, 216));
        assert_eq!(cell_size(1080.0, 1920.0), (216, 384));
        assert_eq!(cell_size(64.0, 64.0), (64, 64)); // never above the output
        // wider than ~2.42:1: the row of three stays within the 1568 px a vision model reads unresized
        let (w, h) = cell_size(4000.0, 1000.0);
        assert!(3 * w <= 1569 && h < 216, "{w}x{h}");
    }

    fn even(v: [f32; 3], log: bool) -> bool {
        let (a, b) = if log {
            ((v[1] / v[0]).ln(), (v[2] / v[1]).ln())
        } else {
            (v[1] - v[0], v[2] - v[1])
        };
        (a - b).abs() <= 1e-4 * a.abs().max(b.abs()) && a > 0.0
    }

    #[test]
    fn every_axis_steps_by_the_one_rule() {
        // exposure (#AN): one stop each way, not 0.145 / 2.12 / 4.10 around 0.58
        let exposure = spec("exposure", 0.1, 8.0, 0.58, 0.058, true);
        let v = axis_values(&exposure, 0.58);
        assert!((v[0] - 0.29).abs() < 1e-6 && v[1] == 0.58 && (v[2] - 1.16).abs() < 1e-6, "{v:?}");
        let axes = [
            exposure,
            spec("bloom.intensity", 0.1, 8.0, 0.4, 0.04, true),
            spec("point_lights.0.intensity", 0.1, 8.0, 7.9, 0.79, true), // at the top: shifted down
            spec("glow_gain", 0.01, 10.0, 1.0, 0.5, true),               // coarse JND: 3 JND > 1 stop
            spec("falloff_exp", 1.0, 12.0, 2.0, 0.4, false),
            spec("bloom.radius", 1.0, 64.0, 64.0, 1.2, false), // at the top
            spec("vignette", 0.0, 1.0, 0.5, 0.0125, false),
            spec("fog.density_m", 0.0, 2.0, 0.0, 0.05, false), // at the bottom, zero
            spec("narrow", 0.0, 1.0, 0.5, 2.0, false),         // window wider than the range
        ];
        for a in &axes {
            let v = axis_values(a, a.default);
            let log = a.log_scale;
            assert!(even(v, log), "{}: {v:?} not evenly spaced", a.name);
            assert!(a.min <= v[0] && v[2] <= a.max, "{}: {v:?}", a.name);
            let step = if log { v[1] / v[0] } else { v[1] - v[0] };
            let rule = if log {
                (1.0 + SWEEP_JND * a.jnd_step / a.default).clamp(2.0, 4.0)
            } else {
                SWEEP_JND * a.jnd_step
            };
            let whole_range = v[0] == a.min && v[2] == a.max;
            assert!(
                (step - rule).abs() <= 1e-4 * rule || whole_range,
                "{}: step {step}, rule {rule}",
                a.name
            );
            if log {
                assert!((1.9999..=4.0001).contains(&step), "{}: {step}x is not 1-2 stops", a.name);
            }
            let window_fits_around = (if log {
                a.default / rule >= a.min && a.default * rule <= a.max
            } else {
                a.default - rule >= a.min && a.default + rule <= a.max
            }) && !whole_range;
            if window_fits_around {
                assert_eq!(v[1], a.default, "{}: the current value is the centre", a.name);
            } else {
                assert!(v.contains(&a.default) || whole_range, "{}: {v:?}", a.name);
            }
        }
    }
}
