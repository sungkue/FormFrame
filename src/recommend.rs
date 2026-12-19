//! Shared dry-run and execution preferences.
mod media;
mod model;
mod physics;
pub(crate) mod pro;

use crate::{J, R, fail, obj, st};

pub(crate) fn choices(j: &J) -> J {
    let op = j["op"].s().unwrap_or("");
    if op == "batch" {
        return obj([
            ("quality", obj([("prefer", st("quality"))])),
            ("speed", obj([("prefer", st("speed"))])),
            (
                "scope",
                st("See actions[].steps[].recommendations for individual patches"),
            ),
        ]);
    }
    let pair = match crate::ops::lookup(op) {
        Some(crate::ops::Op::Ext(h)) => h.recommendations(j),
        _ if op == "shot" => {
            let (mut quality, mut speed) = crate::shot::recommendations(j)
                .map(|p| (p["quality"].clone(), p["speed"].clone()))
                .unwrap_or_else(|_| (obj([]), obj([])));
            physics::tune(j, &mut quality, &mut speed);
            Some((quality, speed))
        }
        _ => model::choices(op, j).or_else(|| media::choices(op, j)),
    };
    let (quality, speed) = pair.unwrap_or_else(|| (obj([]), obj([])));
    let mut result = obj([("quality", quality), ("speed", speed)]);
    if result["quality"] == obj([]) && result["speed"] == obj([]) {
        result["reason"] = st(
            "No tunable defaults for this job. Both preferences preserve the requested settings.",
        );
    }
    result
}

pub(crate) fn apply(j: &mut J, name: &str) -> R<()> {
    if !matches!(name, "quality" | "speed") {
        return fail("--prefer requires quality or speed");
    }
    if j["op"].s()? == "batch" {
        if let Some(J::Arr(actions)) = j.get_mut("actions") {
            for action in actions {
                if let Some(J::Arr(steps)) = action.get_mut("steps") {
                    for step in steps {
                        if step["op"].s()? != "batch" {
                            apply(step, name)?;
                        }
                    }
                }
            }
        }
        return Ok(());
    }
    for (key, value) in choices(j)[name].obj()? {
        j[key.as_str()] = value.clone();
    }
    Ok(())
}
