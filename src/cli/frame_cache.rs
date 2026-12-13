use crate::{Output, R, fail, json::*};
use std::{fs, io, path::Path};

// Keyframes can refer to a different layer's start or end, even after it disappears.
fn has_time_expression(value: &J) -> bool {
    match value {
        J::Arr(a) => a.iter().any(has_time_expression),
        J::Obj(m) => m.iter().any(|(k, v)| {
            (matches!(k.as_str(), "t" | "t0" | "t1") && matches!(v, J::Str(_)))
                || has_time_expression(v)
        }),
        _ => false,
    }
}

// Changes outside a layer's active window are independent only for detached
// layers. Keep every layer in the key if it may affect another one.
fn independent(layer: &J) -> bool {
    [
        "use",
        "group",
        "mockup",
        "mask",
        "matte",
        "motion_blur",
        "fx",
        "path_follow",
        "repeat",
        "transition",
        "echo",
        "audio_react",
        "connector",
        "flow",
    ]
    .iter()
    .all(|k| layer[k] == J::Null)
        && layer["at"].s().is_err()
        && ["t0", "t1"]
            .iter()
            .all(|k| matches!(layer[k], J::Null | J::Num(_)))
}
pub(super) fn run(j: &J, folder: &Path, send: &mut impl FnMut(&J) -> R<J>) -> R<J> {
    if j["op"].s()? != "shot"
        || j["format"].s().ok() != Some("png_seq")
        || j["end_frame"] == J::Null
        || j["frame"] != J::Null
        || j["frames_report"] != J::Bool(false)
        || j["ui"]["layers"] == J::Null
        || j["async"] == J::Bool(true)
        || j["passes"].items().is_ok_and(|p| p != [st("rgb")])
        || crate::shot::sidecars(j).next().is_some()
        || crate::shot::track_output(j).is_some()
    {
        return fail(
            "--frame-cache requires a synchronous UI shot, png_seq, end_frame, RGB only, frames_report:false and no side outputs",
        );
    }
    for field in j.obj()?.keys() {
        if !matches!(
            field.as_str(),
            "op" | "output"
                | "width"
                | "height"
                | "size"
                | "format"
                | "fps"
                | "start_frame"
                | "end_frame"
                | "frames_report"
                | "renderer"
                | "background"
                | "ui"
                | "floor"
                | "passes"
                | "compact"
                | "dry_run"
                | "async"
                | "ssaa"
                | "quality"
        ) {
            return fail(&format!("--frame-cache: {field} requires a whole shot"));
        }
    }
    if j["ui"]
        .obj()?
        .keys()
        .any(|k| !matches!(k.as_str(), "layers" | "style" | "safe"))
    {
        return fail(
            "--frame-cache: use ui.layers, style and safe only. Measurements need a whole shot",
        );
    }
    crate::validate(j)?;
    let out = Path::new(j["output"].s()?);
    if j["dry_run"] == J::Bool(true) {
        return send(j);
    }
    if out.exists() {
        return fail("frame cache needs a new PNG output directory");
    }
    let start = j["start_frame"].opt_u(0)?;
    let end = j["end_frame"].u()?;
    crate::validate::frame_span("shot", start, end)?;
    let fps = crate::tracks::rate(&j["fps"], 30.)?;
    let layers = j["ui"]["layers"].items()?;
    // A standalone layer can contain literal @text. Batch reserves it for step references.
    if !crate::batch::dependencies(j).is_empty() {
        let mut reply = send(j)?;
        if reply["error"] == J::Null {
            reply["result"]["cached_frames"] = num(0);
            reply["result"]["rendered_ranges"] = arr([arr([num(start), num(end)])]);
        }
        return Ok(reply);
    }
    let mut split = layers.iter().all(independent)
        && layers
            .iter()
            .any(|l| l["t0"] != J::Null || l["t1"] != J::Null);
    let mut edges = vec![start, end + 1];
    if split {
        // Validate names, intervals and contents before hiding any inactive layers.
        let full = crate::ui::mograph::prepare(j)?.ok_or("expected ui.layers")?;
        split = !has_time_expression(&full["ui"]["layers"]);
        if split {
            let (w, h) = crate::shot::dimensions(j)?;
            crate::ui::Ui::parse(&full["ui"], w, h, fps, &[], false)?;
        }
    }
    if split {
        for l in layers {
            for k in ["t0", "t1"] {
                if let Ok(t) = l[k].f() {
                    let mut at = (t * fps).ceil() as usize;
                    if at > 0 && (at - 1) as f64 / fps >= t {
                        at -= 1;
                    }
                    if (at as f64) / fps < t {
                        at = at.saturating_add(1);
                    }
                    if at > start && at <= end {
                        edges.push(at);
                    }
                }
            }
        }
    }
    edges.sort_unstable();
    edges.dedup();
    if edges.len().saturating_mul(j.footprint()) > 128 << 20 {
        return fail("frame cache batch exceeds 128 MiB; split the shot");
    }
    if edges.len() > 513 {
        return fail("frame cache supports 512 time intervals per job");
    }
    let mut ranges = vec![];
    let mut actions = vec![];
    for w in edges.windows(2) {
        let (a, b) = (w[0], w[1] - 1);
        let mut step = j.clone();
        if let J::Obj(m) = &mut step {
            m.remove("output");
            m.remove("dry_run");
            m.remove("compact");
        }
        step["start_frame"] = num(a);
        step["end_frame"] = num(b);
        if split {
            let t = a as f64 / fps;
            if let J::Arr(v) = &mut step["ui"]["layers"] {
                for layer in v {
                    if t >= layer["t0"].opt_f(0.)? && t < layer["t1"].opt_f(f64::INFINITY)? {
                        continue;
                    }
                    *layer = obj([
                        (
                            "shape",
                            obj([("rect", obj([("w", J::Num(0.1)), ("h", J::Num(0.1))]))]),
                        ),
                        ("opacity", num(0)),
                    ]);
                }
            }
        }
        let key = crate::batch::digest(&step)?;
        step["id"] = st("frames");
        actions.push(obj([
            ("name", st("ui")),
            ("version", st(&key)),
            ("steps", arr([step])),
        ]));
        ranges.push((a, b));
    }
    let batch = obj([
        ("op", st("batch")),
        (
            "root_dir",
            st(&std::path::absolute(folder)?.to_string_lossy()),
        ),
        ("max_parallel", num(1)),
        ("actions", arr(actions)),
    ]);
    let mut reply = send(&batch)?;
    if reply["error"] != J::Null {
        return Ok(reply);
    }
    let done = reply["result"]["actions"].items()?;
    if done.len() != ranges.len() {
        return fail("incomplete cache reply");
    }
    let mut products = Vec::with_capacity(ranges.len());
    let mut fresh = vec![];
    let mut reused = 0;
    for (&(a, b), action) in ranges.iter().zip(done) {
        let step = action["steps"]
            .items()?
            .first()
            .ok_or("missing frame cache step")?;
        match step["status"].s()? {
            "cached" => reused += b - a + 1,
            "executed" => fresh.push(arr([num(a), num(b)])),
            _ => return fail("frame cache action did not complete"),
        }
        products.push((b, Path::new(step["product"].s()?)));
    }
    fs::create_dir_all(out)?;
    // Stage independent copies before publishing anything. Editing the result must
    // never change the receipt-verified PNGs in the cache.
    let staged = crate::parallel::collect(end - start + 1, 128 << 10, |index| {
        let f = start + index;
        let name = format!("rgb_{f:04}.png");
        let product = products[products.partition_point(|&(last, _)| last < f)].1;
        let mut src = io::BufReader::with_capacity(128 << 10, fs::File::open(product.join(&name))?);
        let mut dest = Output::new(&out.join(name))?;
        io::copy(&mut src, &mut dest.file)?;
        dest.seal_buffered()
    })?;
    for file in staged {
        file.publish()?;
    }
    reply["result"] = obj([
        ("frames", num(end - start + 1)),
        ("passes", arr([st("rgb")])),
        ("output", j["output"].clone()),
        ("cached_frames", num(reused)),
        ("rendered_ranges", arr(fresh)),
    ]);
    Ok(reply)
}
