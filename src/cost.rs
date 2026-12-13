//! Cost of heavy features in one shape, for run results (`result.cost`) and dry-run plans
//! (`cost` beside `status: "planned"`):
//! `cost.<feature> = {<counts>.., "work": n, "unit": "<what one unit of work is>",
//! "halve": {"<job field>": <work ratio when that field is halved>}, "sim_s": <measured>}`.
//! A dry run counts only what the job fields fix, without loading models; when the frame count
//! needs a clip length, `frames` is null and the work counts one frame. Extensions build entries
//! with [`entry`] and add them with [`attach`], so one warning rule covers every feature.
use crate::json::*;

/// Measured seconds at which an entry warns; the server's long synchronous request warning
/// (`FORMFRAME_SYNC_WARN_S`) defaults to the same.
pub const HEAVY_S: f64 = 10.0;

/// One feature's entry. `counts` are the sizes the work is made of (null when unknown).
pub fn entry(
    counts: &[(&str, J)],
    work: f64,
    unit: &str,
    halve: &[(&str, f64)],
    sim_s: Option<f64>,
) -> J {
    let mut e = J::Obj(
        counts
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect(),
    );
    e["work"] = J::Num(work);
    e["unit"] = st(unit);
    e["halve"] = J::Obj(
        halve
            .iter()
            .map(|&(k, r)| (k.to_string(), J::Num((r * 1000.).round() / 1000.)))
            .collect(),
    );
    if let Some(s) = sim_s {
        e["sim_s"] = J::Num(s);
    }
    e
}

/// Adds `entries` to `out.cost` and one warning per heavy entry to `out.warnings`.
pub fn attach(out: &mut J, entries: Vec<(&str, J)>) {
    for (feature, e) in entries {
        if let Some(w) = warning(feature, &e) {
            // a non-array `warnings` belongs to the op; the entry still lands in `cost`
            let _ = out["warnings"].push(st(&w));
        }
        if out["cost"] == J::Null {
            out["cost"] = obj([]);
        }
        out["cost"][feature] = e;
    }
}

/// Dry-run entries for `j`. Never fails: a field it cannot read drops that entry.
pub(crate) fn estimate(j: &J) -> Vec<(&'static str, J)> {
    match j["op"].s() {
        Ok("shot") => crate::shot::estimate_cost(j),
        Ok("bake-maps") => crate::bake::estimate_cost(j)
            .map(|e| ("bake_maps", e))
            .into_iter()
            .collect(),
        Ok("mesh-polish") => crate::mesh_polish::estimate_cost(j)
            .map(|e| ("mesh_polish", e))
            .into_iter()
            .collect(),
        _ => Vec::new(),
    }
}

fn warning(feature: &str, e: &J) -> Option<String> {
    let (work, unit) = (e["work"].f().ok()?, e["unit"].s().ok()?);
    let what = match e["sim_s"].f() {
        Ok(s) if s >= HEAVY_S => format!("{feature} took {s:.1} s for {work:.2e} {unit}"),
        Ok(_) => return None,
        Err(_) if heavy_work(feature).is_some_and(|h| work >= h) => {
            format!("{feature} needs {work:.2e} {unit}, over 10x its schema defaults")
        }
        Err(_) => return None,
    };
    let mut halve: Vec<(&str, f64)> = e["halve"]
        .obj()
        .map(|m| {
            m.iter()
                .filter_map(|(k, v)| Some((k.as_str(), v.f().ok()?)))
                .collect()
        })
        .unwrap_or_default();
    if halve.is_empty() {
        return Some(what);
    }
    halve.sort_by(|a, b| a.1.total_cmp(&b.1));
    let tips: Vec<String> = halve.iter().map(|(k, r)| format!("{k} x{r}")).collect();
    Some(format!(
        "{what}; halving one field scales the work: {}",
        tips.join(", ")
    ))
}

/// Work that warns when nothing was measured (dry runs, GPU passes): 10x the same feature at
/// schema defaults over a 300-frame (10 s at 30 fps) shot. No time coefficient is assumed.
/// One job per feature, so a field one of them rejects cannot hide another's threshold.
fn heavy_work(feature: &str) -> Option<f64> {
    const DEFAULTS: [&str; 5] = [
        r#"{"op":"shot","end_frame":299}"#,
        r#"{"op":"shot","end_frame":299,"atmosphere":{},"god_rays":true}"#,
        r#"{"op":"shot","end_frame":299,"vfx_fluid_2d":[{}]}"#,
        r#"{"op":"bake-maps"}"#,
        r#"{"op":"mesh-polish","mode":"sdf_fillet"}"#,
    ];
    DEFAULTS
        .iter()
        .filter_map(|d| parse(d.as_bytes()).ok())
        .flat_map(|j| estimate(&j))
        .find(|(f, _)| *f == feature)
        .and_then(|(_, e)| e["work"].f().ok())
        .map(|w| 10. * w)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shot_cost_resolves_switches_and_exterior_stage() {
        let mut shot =
            parse(br#"{"op":"shot","width":160,"height":96,"frame":0,"ssaa":2}"#).unwrap();
        for (key, value) in [
            ("fog", true),
            ("exposure", true),
            ("sharpen", false),
            ("chromatic_aberration", true),
            ("lens", true),
        ] {
            shot[key] = J::Bool(value);
            let mut out = obj([]);
            attach(&mut out, estimate(&shot));
            assert_eq!(out["cost"]["render"]["work"], num(160 * 96 * 4), "{key}");
        }
        shot["auto"] = obj([("stage", st("exterior"))]);
        let mut out = obj([]);
        // An explicit fog setting closes the automatic stage.
        attach(&mut out, estimate(&shot));
        assert_eq!(out["cost"]["atmosphere"], J::Null);
        shot["fog"] = J::Null;
        attach(&mut out, estimate(&shot));
        assert_eq!(out["cost"]["atmosphere"]["work"], num(160 * 96));
    }

    #[test]
    fn measured_entry_over_the_limit_warns_with_halving_ratios() {
        let mut out = obj([]);
        let slow = entry(
            &[("cells", num(4096))],
            8e9,
            "cell_updates",
            &[("frames", 0.5), ("gas_n", 0.25)],
            Some(12.0),
        );
        let fast = entry(&[], 1e3, "cell_updates", &[("gas_n", 0.25)], Some(0.5));
        attach(&mut out, vec![("fluid_2d", slow), ("particles", fast)]);
        assert_eq!(out["cost"]["fluid_2d"]["cells"], num(4096));
        assert_eq!(out["cost"]["particles"]["sim_s"], J::Num(0.5));
        let warnings = out["warnings"].items().unwrap();
        assert_eq!(warnings.len(), 1, "only the slow entry warns: {warnings:?}");
        let w = warnings[0].s().unwrap();
        assert!(w.starts_with("fluid_2d took 12.0 s"), "{w}");
        assert!(
            w.ends_with("gas_n x0.25, frames x0.5"),
            "most effective first: {w}"
        );
    }

    #[test]
    fn unmeasured_entry_warns_only_past_ten_times_the_defaults() {
        let default_px = 512. * 512. * 300.;
        let entries = |work: f64| vec![("render", entry(&[], work, "pixel_frames", &[], None))];
        let mut out = obj([]);
        attach(&mut out, entries(9. * default_px));
        assert_eq!(out["warnings"], J::Null);
        attach(&mut out, entries(11. * default_px));
        let w = out["warnings"].items().unwrap()[0].s().unwrap().to_owned();
        assert!(w.contains("over 10x its schema defaults"), "{w}");
        // features without defaults (extensions) warn only on measured time
        attach(
            &mut out,
            vec![("ext", entry(&[], 1e30, "mystery_units", &[], None))],
        );
        assert_eq!(out["warnings"].items().unwrap().len(), 1);
    }

    #[test]
    fn appends_to_an_existing_warnings_array() {
        let mut out = obj([("warnings", arr([st("earlier")]))]);
        attach(
            &mut out,
            vec![("retopo", entry(&[], 1., "faces", &[], Some(HEAVY_S)))],
        );
        let w = out["warnings"].items().unwrap();
        assert_eq!(w.len(), 2);
        assert_eq!(w[0], st("earlier"));
    }
}
