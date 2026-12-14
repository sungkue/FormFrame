//! Reuse only batch-owned, single-file products. The receipt identifies a candidate,
//! never a path to read. Publication still goes through the regular cache-hit guard.
use super::*;

fn implicit_asset(value: &J) -> bool {
    match value {
        J::Obj(m) => m.iter().any(|(key, v)| {
            matches!(
                key.as_str(),
                "font" | "theme" | "text" | "subtitles" | "svg" | "speech"
            ) || implicit_asset(v)
        }),
        J::Arr(a) => a.iter().any(implicit_asset),
        _ => false,
    }
}

// Only rebase paths declared as file inputs and owned by a completed step.
// Literal labels, camera parameters, seeds, timings etc. must still match exactly.
fn previous_inputs(step: &mut J, folder: &Path, old: &Path, done: &Done) -> BTreeMap<String, J> {
    let mut replacements = BTreeMap::new();
    let mut rebase = |field: &mut J| {
        if let Ok(current) = field.s()
            && done.values().any(|result| result["product"] == *field)
            && let Ok(relative) = Path::new(current).strip_prefix(folder)
        {
            let prior = old.join(relative);
            replacements.insert(prior.to_string_lossy().into_owned(), field.clone());
            *field = pathval(&prior);
        }
    };
    for key in crate::ops::INPUT_FIELDS {
        if let Some(v) = step.get_mut(key) {
            rebase(v);
        }
    }
    for key in crate::ops::PATH_ITEM_ARRAYS {
        if let Some(J::Arr(items)) = step.get_mut(key) {
            for item in items {
                for field in crate::ops::ITEM_INPUT_FIELDS {
                    if let Some(v) = item.get_mut(field) {
                        rebase(v);
                    }
                }
            }
        }
    }
    replacements
}

fn retarget(value: &mut J, replacements: &BTreeMap<String, J>) {
    match value {
        J::Obj(m) => m.values_mut().for_each(|v| retarget(v, replacements)),
        J::Arr(a) => a.iter_mut().for_each(|v| retarget(v, replacements)),
        J::Str(s) => {
            if let Some(v) = replacements.get(s) {
                *value = v.clone();
            }
        }
        _ => {}
    }
}

pub(super) fn stage(
    folder: &Path,
    source: &str,
    id: &str,
    step: &J,
    product: &Path,
    signature: &str,
    done: &Done,
) -> R<Option<(J, Output)>> {
    let op = step["op"].s()?;
    if !matches!(op, "shot" | "sound" | "edit" | "clip-edit")
        || implicit_asset(&step["ui"])
        || step["bake_to_clip"] == J::Bool(true)
        || (op == "shot" && step["format"].s().ok() == Some("png_seq"))
    {
        return Ok(None);
    }
    // A nested extension receipt may not identify its customer. Do not open
    // those products across versions; execute through the normal module guard.
    if let Some(reg) = crate::ext::current()
        && step.obj()?.keys().any(|k| reg.allows_extra_field(k))
    {
        return Ok(None);
    }
    let old = folder.with_file_name(source);
    let old_receipt = old.join("steps").join(format!("{id}.receipt.json"));
    let old_product = old.join(product.strip_prefix(folder)?);
    if !old_receipt.is_file() || !old_product.is_file() {
        return Ok(None);
    }
    let Ok(mut record) = crate::read_config(&old_receipt) else {
        crate::system::check_canceled()?;
        return Ok(None);
    };
    if record["product"] != pathval(&old_product)
        || !record["files"].obj().is_ok_and(|files| files.len() == 1)
        || record["result"].obj().is_err()
        || record["adjusted"].list().is_err()
    {
        return Ok(None);
    }
    let mut previous = step.clone();
    previous["output"] = pathval(&old_product);
    let replacements = previous_inputs(&mut previous, folder, &old, done);
    if record["sha256"].s().ok() != Some(digest_as(step, &previous)?.as_str()) {
        return Ok(None);
    }
    if op == "shot" {
        let paths = crate::shot::products(&old_product, &previous, &record["result"])?;
        if paths.len() != 1 || paths[0] != old_product {
            return Ok(None);
        }
        record["result"]["outputs"] = arr([pathval(product)]);
    } else if record["result"]["output"] == pathval(&old_product) {
        record["result"]["output"] = pathval(product);
    }
    retarget(&mut record["result"], &replacements);
    let Ok(expected) = record["files"][old_product.to_string_lossy().as_ref()].s() else {
        return Ok(None);
    };
    fs::create_dir_all(folder.join("steps"))?;
    fs::create_dir_all(product.parent().ok_or("missing product folder")?)?;
    let mut output = Output::new(product)?;
    let mut input = fs::File::open(&old_product)?;
    let mut buf = vec![0; 256 << 10];
    loop {
        use std::io::Read;
        crate::system::check_canceled()?;
        let n = input.read(&mut buf)?;
        if n == 0 {
            break;
        }
        output.file.write_all(&buf[..n])?;
    }
    if hash_file(&output.tmp)? != expected {
        return Ok(None);
    }
    record["files"] = obj([(product.to_string_lossy().as_ref(), st(expected))]);
    record["product"] = pathval(product);
    record["sha256"] = st(signature);
    record["reused_from"] = st(source);
    Ok(Some((record, output)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn revisions_reuse_verified_media_independently() -> R<()> {
        let dir = std::env::temp_dir().join(format!("ff-revisions-{}", std::process::id()));
        fs::create_dir(&dir)?;
        let rt = crate::server::Runtime::standalone(2, 1);
        let run = |version: &str, source: J, gain: f64| -> R<Vec<J>> {
            let mut spec = parse(br#"{"op":"batch","max_parallel":2}"#)?;
            spec["root_dir"] = pathval(&dir);
            let mut action = parse(br#"{"name":"scene","steps":[
              {"id":"plate","op":"shot","renderer":"cpu","frame":0,"camera":{"pos":[0,0,3],"target":[0,0,0]},"width":48,"height":32},
              {"id":"cue","op":"sound","duration_s":1,"layers":[{"id":"tone","preset":"impact"}]}
            ]}"#)?;
            action["version"] = st(version);
            action["reuse_from"] = source;
            if let J::Arr(steps) = &mut action["steps"] {
                steps[1]["layers"] = arr([obj([
                    ("id", st("tone")),
                    ("preset", st("impact")),
                    ("gain_db", J::Num(gain)),
                ])]);
            }
            spec["actions"] = arr([action]);
            let reply = execute(&spec, &rt)?;
            Ok(reply["actions"].items()?[0]["steps"].items()?.to_vec())
        };
        let first = run("v1", J::Null, -3.)?;
        let same = run("v2", st("v1"), -3.)?;
        for (old, new) in first.iter().zip(&same) {
            assert_eq!(old["status"].s()?, "executed");
            assert_eq!(new["status"].s()?, "cached");
            assert_eq!(new["reused_from"].s()?, "v1");
            assert_ne!(old["product"], new["product"]);
            assert_eq!(
                fs::read(old["product"].s()?)?,
                fs::read(new["product"].s()?)?
            );
            let r = crate::read_config(Path::new(new["receipt"].s()?))?;
            assert_eq!(r["product"], new["product"]);
            assert_eq!(r["reused_from"].s()?, "v1");
            if new["op"].s()? == "shot" {
                assert_eq!(r["result"]["outputs"].items()?, &[new["product"].clone()]);
            } else {
                assert_eq!(r["result"]["output"], new["product"]);
            }
        }
        let mixed = run("v3", st("v2"), -6.)?;
        assert_eq!(mixed[0]["status"].s()?, "cached");
        assert_eq!(mixed[1]["status"].s()?, "executed");
        fs::write(first[0]["product"].s()?, b"corrupt")?;
        let repaired = run("v4", st("v1"), -3.)?;
        assert_eq!(repaired[0]["status"].s()?, "executed");
        assert_eq!(repaired[1]["status"].s()?, "cached");
        assert_eq!(fs::read(first[0]["product"].s()?)?, b"corrupt");
        assert_eq!(run("v2", J::Null, -3.)?[0]["status"].s()?, "cached");
        assert!(run("v2", st("v3"), -6.).is_err());
        assert!(run("v5", st("../v1"), -3.).is_err());
        assert!(run("v5", st("V5"), -3.).is_err());
        fs::write(same[0]["receipt"].s()?, b"{")?;
        let recovered = run("v6", st("v2"), -3.)?;
        assert_eq!(recovered[0]["status"].s()?, "executed");
        assert_eq!(recovered[1]["status"].s()?, "cached");
        fs::remove_dir_all(dir)?;
        Ok(())
    }
}
