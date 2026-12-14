//! Fold requested numeric shot reports in manifest order after dependent steps have read them.
use super::Done;
use crate::json::*;
use std::collections::BTreeMap;

pub(super) fn retain(steps: &mut [J], done: &mut Done) {
    for step in steps {
        if step["op"].s().ok() != Some("shot") || step["_mograph"] != J::Null {
            continue;
        }
        let Ok(id) = step["id"].s() else { continue };
        if let Some(entry) = done.get_mut(id)
            && entry["result"]["ui"] != J::Null
        {
            step["_mograph"] = std::mem::take(&mut entry["result"]["ui"]);
        }
    }
}

pub(super) fn compare(reply: &mut J) {
    let mut tables: BTreeMap<String, J> = BTreeMap::new();
    let J::Arr(actions) = &mut reply["actions"] else {
        return;
    };
    for action in actions {
        let (name, version) = (action["name"].clone(), action["version"].clone());
        let J::Arr(steps) = &mut action["steps"] else {
            continue;
        };
        for step in steps {
            let id = step["id"].clone();
            let J::Obj(m) = step else { continue };
            let Some(mut ui) = m.remove("_mograph") else {
                continue;
            };
            for key in [
                "tracks",
                "sync",
                "read",
                "kinematics",
                "exposure",
                "palette",
            ] {
                let src = if key == "tracks" {
                    &mut ui["motion"]
                } else {
                    &mut ui
                };
                if src[key]["rows"] == J::Null {
                    continue;
                }
                let src = &mut src[key];
                let Ok(cols) = src["cols"].items() else {
                    continue;
                };
                let dest = tables.entry(key.into()).or_insert_with(|| {
                    obj([
                        (
                            "cols",
                            arr([st("action"), st("version"), st("step")]
                                .into_iter()
                                .chain(cols.iter().cloned())),
                        ),
                        ("rows", arr([])),
                    ])
                });
                if let J::Arr(rows) = std::mem::take(&mut src["rows"])
                    && let J::Arr(output) = &mut dest["rows"]
                {
                    for row in rows {
                        if let J::Arr(fields) = row {
                            output.push(arr([name.clone(), version.clone(), id.clone()]
                                .into_iter()
                                .chain(fields)));
                        }
                    }
                }
            }
        }
    }
    reply["mograph_compare"] = J::Obj(tables);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::R;
    #[test]
    fn shared_columns_preserve_manifest_order_versions_and_absent_reports() -> R<()> {
        let mut result=parse(br#"{"actions":[
            {"name":"b","version":"v2","steps":[{"op":"shot","id":"title","product":"shot.png"},{"op":"shot","id":"later","status":"queued"}]},
            {"name":"a","version":"v1","steps":[{"op":"shot","id":"title","status":"planned"}]}
        ]}"#)?;
        let original = result.clone();
        let J::Arr(actions) = &mut result["actions"] else {
            unreachable!()
        };
        for (i, action) in actions.iter_mut().enumerate() {
            let mut done = Done::new();
            let mut entry=parse(br#"{"result":{"ui":{"motion":{"tracks":{"cols":["id","peak"],"rows":[["x",4]]}},"sync":{"cols":["id","mark"],"rows":[["x",null]]}}}}"#)?;
            if i == 0 {
                entry["result"]["ui"]["palette"] =
                    parse(br#"{"cols":["rgb"],"rows":[[[20,40,60]]]}"#)?;
            }
            done.insert("title".into(), entry);
            let J::Arr(steps) = &mut action["steps"] else {
                unreachable!()
            };
            retain(steps, &mut done);
        }
        compare(&mut result);
        assert_eq!(result["actions"], original["actions"]);
        assert_eq!(result["mograph_compare"]["tracks"],parse(br#"{"cols":["action","version","step","id","peak"],"rows":[["b","v2","title","x",4],["a","v1","title","x",4]]}"#)?);
        assert_eq!(result["mograph_compare"]["sync"]["rows"].items()?.len(), 2);
        assert_eq!(
            result["mograph_compare"]["palette"]["rows"].items()?.len(),
            1
        );
        assert_eq!(result["mograph_compare"]["read"], J::Null);
        Ok(())
    }
}
