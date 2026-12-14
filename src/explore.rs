//! Parameter sweep: every combination of the axis values is one cell, rendered and measured by the caller's
//! evaluator and laid out as a contact sheet. The sweep ranks nothing; the caller picks a cell.
use crate::R;
use crate::contract_types::{ParamSpec, PatchFragment, atomic_write};
use crate::image::Image;
use crate::json::{J, arr, obj, st};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// What became of one cell.
pub enum Outcome {
    /// Rendered: the shot's `result.probe` and the reply's `adjusted` (Null when the engine changed nothing).
    Rendered { probe: J, adjusted: J },
    /// Its values, applied to the job, fail `override_merge::check_patch`: not rendered, no patch exported.
    Rejected(String),
    /// The render returned this error.
    Failed(String),
}

pub struct ExploreResult {
    /// (axis name, its values), in the order cells vary: axis 0 fastest.
    pub axes: Vec<(String, Vec<J>)>,
    /// Cell n (1-based) is entry n-1: its value on each axis, and its outcome.
    pub cells: Vec<(Vec<J>, Outcome)>,
    /// Contact sheet of `cell_size` tiles, the cells' own pixels; a row holds axis 0's values.
    pub sheet: Image,
}

impl ExploreResult {
    /// The sweep for the caller: axes, grid, and per cell its values and probe numbers (or why it has none).
    /// Cell n is `dir/cell-<n>.png` with patch `dir/cell-<n>.patch.json`.
    pub fn to_json(&self, sheet_path: &str, dir: &str) -> J {
        let cells = self.cells.iter().map(|(values, outcome)| {
            let mut c = obj([("values", arr(values.iter().cloned()))]);
            match outcome {
                Outcome::Rendered { probe, adjusted } => {
                    c["probe"] = probe.clone();
                    if *adjusted != J::Null {
                        c["adjusted"] = adjusted.clone();
                    }
                }
                Outcome::Rejected(why) => c["rejected"] = st(why),
                Outcome::Failed(why) => c["error"] = st(why),
            }
            c
        });
        obj([
            ("sheet", st(sheet_path)),
            ("dir", st(dir)),
            ("axes", arr(self.axes.iter().map(|(n, _)| st(n)))),
            (
                "grid",
                arr(self.axes.iter().map(|(_, v)| arr(v.iter().cloned()))),
            ),
            ("cells", arr(cells)),
        ])
    }

    /// `cell` is 1-based; holds only the swept axis params.
    pub fn cell_patch(&self, cell: usize, scope: &str) -> Option<PatchFragment> {
        let (values, _) = self.cells.get(cell.checked_sub(1)?)?;
        // canonical order, same as a fragment read back from JSON
        let params: BTreeMap<String, J> = self
            .axes
            .iter()
            .map(|(n, _)| n.clone())
            .zip(values.iter().cloned())
            .collect();
        Some(PatchFragment {
            scope: scope.to_string(),
            params: params.into_iter().collect(),
        })
    }

    /// Writes `dir/cell-{n}.patch.json` for every exported cell, paths in cell order; a rejected cell gets
    /// `dir/cell-{n}.rejected.txt` with its reason instead, so `--pick-cell n` can say why.
    pub fn write_cell_patches(&self, dir: &Path, scope: &str) -> R<Vec<PathBuf>> {
        let mut out = Vec::new();
        for (i, (_, outcome)) in self.cells.iter().enumerate() {
            let n = i + 1;
            if let Outcome::Rejected(why) = outcome {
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

/// One sheet per shard: parallel workers never overwrite each other's sheets; a shard's next sweep replaces it.
pub fn sheet_path(root: &Path, shard_id_hex: &str) -> PathBuf {
    root.join("explore")
        .join(format!("sheet_{shard_id_hex}.png"))
}

/// Short edge of an explore cell, px. Cells keep the output's aspect, so every aspect shows the subject at the same
/// height (a 256 px long edge left a 2.39:1 frame 107 px tall). 216 is the largest short edge at which a row of three
/// 2.39:1 cells (3 x 516 = 1548 px) and their 3x3 sheet (1548 x 648, 1.0 MP) still reach a vision model unresized
/// (long edge <= 1568 px, <= 1.15 MP), so the sheet is read at the pixels the probe measured.
const CELL_SHORT: f64 = 216.0;
/// Long-edge budget of a sheet row: wider outputs, or more than three cells a row, shrink the short edge instead.
const SHEET_EDGE: f64 = 1568.0;

/// Render size of one explore cell for a `w` x `h` output with `cols` cells a sheet row, also its sheet tile:
/// never larger than the output.
pub fn cell_size(w: f64, h: f64, cols: usize) -> (usize, usize) {
    let (w, h) = (w.max(1.0), h.max(1.0));
    let s = (CELL_SHORT / w.min(h))
        .min(SHEET_EDGE / cols.max(3) as f64 / w.max(h))
        .min(1.0);
    let px = |v: f64| ((v * s).round() as usize).max(16);
    (px(w), px(h))
}

/// Neighbouring cells differ by this many just-noticeable steps: clearly apart on a cell, still local to the
/// current value (the log rule has always stepped 4 JND; linear axes stepped a sixth of their range, which on
/// a wide range jumped several stops at once).
const SWEEP_JND: f32 = 4.0;

/// The values of an axis the caller gave none for: three evenly spaced values, the current value among them.
/// - Log (multiplicative: exposure, gain, intensity) axes step by a factor, evenly in stops: one stop (x2), or
///   SWEEP_JND JNDs when that is coarser, never past two stops (x4). One stop is the bracketing unit of exposure,
///   and the eye reads light ratios, not differences, so equal factors look equally far apart.
/// - Linear axes step SWEEP_JND JNDs (a heuristic JND is relative to the current value).
///
/// The current value is the centre cell; next to a bound it becomes the end cell on that side. Only when neither
/// fits does the window rest on the nearer bound, and a range narrower than the window is spread evenly over it.
pub fn axis_values(spec: &ParamSpec, cur: f32) -> [f32; 3] {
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

type CellEvaluator<'a> = dyn FnMut(usize, &[(String, J)]) -> (Outcome, Option<Image>) + 'a;

/// Evaluates every combination of `axes` (cell n gets `eval(n, params)`, axis 0 varying fastest) and lays the cells
/// out as `tile` (= `cell_size`) sheet tiles, one row per combination of the other axes. `eval` returns the cell's
/// outcome and its frame (None leaves the tile black).
pub fn explore(
    axes: &[(String, Vec<J>)],
    tile: (usize, usize),
    eval: &mut CellEvaluator<'_>,
) -> ExploreResult {
    let count: usize = axes.iter().map(|(_, v)| v.len()).product();
    let cols = axes.first().map_or(1, |(_, v)| v.len()).max(1);
    let (tw, th) = tile;
    let mut sheet = Image::new(cols * tw, count.div_ceil(cols) * th);
    let mut cells = Vec::with_capacity(count);
    for i in 0..count {
        let mut stride = 1;
        let params: Vec<(String, J)> = axes
            .iter()
            .map(|(name, vals)| {
                let v = vals[i / stride % vals.len()].clone();
                stride *= vals.len();
                (name.clone(), v)
            })
            .collect();
        let (outcome, thumb) = eval(i + 1, &params);
        let mut t = Image::new(tw, th);
        // The evaluator renders at `tile`, so this is a copy; another size is resampled to fit.
        if let Some(src) = thumb.as_ref().filter(|s| s.w > 0 && s.h > 0) {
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
        sheet.paste((i % cols) * tw, (i / cols) * th, &t);
        cells.push((params.into_iter().map(|(_, v)| v).collect(), outcome));
    }
    ExploreResult {
        axes: axes.to_vec(),
        cells,
        sheet,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contract_types::CostTier;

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

    fn nums(v: &[f64]) -> Vec<J> {
        v.iter().map(|&x| J::Num(x)).collect()
    }

    fn axes2() -> Vec<(String, Vec<J>)> {
        vec![
            ("gain".to_string(), nums(&[0.0, 3.0, 6.0])),
            ("falloff".to_string(), nums(&[3.0, 6.0, 12.0])),
        ]
    }

    const TILE: (usize, usize) = (40, 20);

    fn rendered(n: usize, _: &[(String, J)]) -> (Outcome, Option<Image>) {
        let adjusted = if n == 1 {
            crate::json::arr([obj([("field", st("width"))])])
        } else {
            J::Null
        };
        let probe = obj([("clipped", J::Num(0.0))]);
        (Outcome::Rendered { probe, adjusted }, None)
    }

    #[test]
    fn every_combination_is_a_cell_axis_0_fastest() {
        let axes = vec![
            ("a".to_string(), nums(&[1.0, 2.0])),
            ("b".to_string(), vec![st("x"), st("y"), st("z")]),
            ("c".to_string(), nums(&[7.0, 8.0])),
        ];
        let mut seen = Vec::new();
        let r = explore(&axes, TILE, &mut |n, p| {
            seen.push(n);
            rendered(n, p)
        });
        assert_eq!(r.cells.len(), 12);
        assert_eq!(seen, (1..=12).collect::<Vec<_>>());
        assert_eq!(r.cells[0].0, vec![J::Num(1.0), st("x"), J::Num(7.0)]);
        assert_eq!(r.cells[1].0, vec![J::Num(2.0), st("x"), J::Num(7.0)]);
        assert_eq!(r.cells[2].0, vec![J::Num(1.0), st("y"), J::Num(7.0)]);
        assert_eq!(r.cells[6].0, vec![J::Num(1.0), st("x"), J::Num(8.0)]);
        // a row holds axis 0's values
        assert_eq!((r.sheet.w, r.sheet.h), (2 * TILE.0, 6 * TILE.1));
        let j = r.to_json("s.png", "d");
        assert_eq!(j["axes"].items().unwrap().len(), 3);
        let cells = j["cells"].items().unwrap();
        assert_eq!(cells[0]["probe"]["clipped"], J::Num(0.0));
        // a cell carries its own reply's engine changes, and only then
        assert_eq!(
            cells[0]["adjusted"].items().unwrap()[0]["field"],
            st("width")
        );
        assert_eq!(cells[1]["adjusted"], J::Null);
        assert_eq!(j["hint_cell"], J::Null);
    }

    #[test]
    fn cell_patch_holds_only_axis_params() {
        let r = explore(&axes2(), TILE, &mut rendered);
        let f = r.cell_patch(5, "sc").unwrap();
        assert_eq!(f.scope, "sc");
        assert_eq!(
            f.params,
            vec![
                ("falloff".to_string(), J::Num(6.0)),
                ("gain".to_string(), J::Num(3.0))
            ]
        );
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
        let r = explore(&axes2(), TILE, &mut rendered);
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
    fn a_rejected_cell_exports_its_reason_and_a_failed_one_its_error() {
        let r = explore(&axes2()[..1], TILE, &mut |n, p| match n {
            2 => (
                Outcome::Rejected("gain: light_keys[0].gain overrides it".into()),
                None,
            ),
            3 => (Outcome::Failed("render failed".into()), None),
            _ => rendered(n, p),
        });
        let j = r.to_json("s.png", "d");
        let cells = j["cells"].items().unwrap();
        assert_eq!(
            cells[1]["rejected"].s().unwrap(),
            "gain: light_keys[0].gain overrides it"
        );
        assert_eq!(cells[2]["error"].s().unwrap(), "render failed");
        let dir = temp("rejected");
        let paths = r.write_cell_patches(&dir, "sc").unwrap();
        assert_eq!(paths.len(), 2);
        assert!(!dir.join("cell-2.patch.json").exists());
        assert_eq!(
            std::fs::read_to_string(dir.join(rejected_name(2))).unwrap(),
            "gain: light_keys[0].gain overrides it"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn tiles_are_the_cells_own_pixels() {
        let colours = [[2u8, 2, 3], [170, 120, 100], [255, 255, 255]];
        let r = explore(&axes2()[..1], (48, 27), &mut |n, _| {
            let mut t = Image::new(48, 27);
            for y in 0..27 {
                for x in 0..48 {
                    t.put(x, y, colours[n - 1]);
                }
            }
            let (probe, adjusted) = (J::Null, J::Null);
            (Outcome::Rendered { probe, adjusted }, Some(t))
        });
        assert_eq!((r.sheet.w, r.sheet.h), (3 * 48, 27));
        let i = 3 * (14 * r.sheet.w + 48 + 24);
        assert_eq!(&r.sheet.rgb[i..i + 3], &[170, 120, 100]);
    }

    #[test]
    fn sheet_paths_are_unique_per_shard() {
        let root = Path::new("tmp");
        assert_ne!(sheet_path(root, "00000001"), sheet_path(root, "00000002"));
    }

    #[test]
    fn cell_size_keeps_the_output_aspect_at_a_216_px_short_edge() {
        assert_eq!(cell_size(1920.0, 804.0, 3), (516, 216)); // 2.39:1 scope
        assert_eq!(cell_size(1920.0, 1080.0, 3), (384, 216));
        assert_eq!(cell_size(1080.0, 1920.0, 3), (216, 384));
        assert_eq!(cell_size(64.0, 64.0, 3), (64, 64)); // never above the output
        // wider than ~2.42:1: the row of three stays within the 1568 px a vision model reads unresized
        let (w, h) = cell_size(4000.0, 1000.0, 3);
        assert!(3 * w <= 1569 && h < 216, "{w}x{h}");
        // fewer than three a row keep the three-cell size; more share the same row budget
        assert_eq!(cell_size(1920.0, 1080.0, 1), (384, 216));
        let (w, _) = cell_size(1920.0, 1080.0, 6);
        assert!(6 * w <= 1569, "{w}");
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
        assert!(
            (v[0] - 0.29).abs() < 1e-6 && v[1] == 0.58 && (v[2] - 1.16).abs() < 1e-6,
            "{v:?}"
        );
        let axes = [
            exposure,
            spec("bloom.intensity", 0.1, 8.0, 0.4, 0.04, true),
            spec("point_lights.0.intensity", 0.1, 8.0, 7.9, 0.79, true), // at the top: shifted down
            spec("glow_gain", 0.01, 10.0, 1.0, 0.5, true), // coarse JND: 3 JND > 1 stop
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
                assert!(
                    (1.9999..=4.0001).contains(&step),
                    "{}: {step}x is not 1-2 stops",
                    a.name
                );
            }
            let window_fits_around = (if log {
                a.default / rule >= a.min && a.default * rule <= a.max
            } else {
                a.default - rule >= a.min && a.default + rule <= a.max
            }) && !whole_range;
            if window_fits_around {
                assert_eq!(
                    v[1], a.default,
                    "{}: the current value is the centre",
                    a.name
                );
            } else {
                assert!(v.contains(&a.default) || whole_range, "{}: {v:?}", a.name);
            }
        }
    }
}
