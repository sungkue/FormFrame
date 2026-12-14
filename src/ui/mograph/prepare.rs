use super::*;

fn substitute(j: &mut J, vars: &BTreeMap<String, J>, field: &str, log: &mut Vec<J>) -> R<()> {
    match j {
        J::Str(s) if s.starts_with("$$") => {
            s.remove(0);
        }
        J::Str(s) if s.starts_with('$') => {
            let k = &s[1..];
            let v = vars.get(k).ok_or_else(|| {
                format!("{field}: unknown or ambiguous token {s}, use $family.name")
            })?;
            if log.len() < 1024 {
                log.push(arr([st(field), st(s), v.clone()]))
            }
            *j = v.clone();
        }
        J::Obj(m) => {
            for (k, v) in m {
                if k != "tokens" && k != "layers" && k != "defs" {
                    substitute(v, vars, &format!("{field}.{k}"), log)?;
                    if matches!(
                        k.as_str(),
                        "size" | "radius" | "fill" | "color" | "weight" | "font" | "curve"
                    ) && log.len() < 1024
                        && !log.last().is_some_and(|r| {
                            r.items().unwrap()[0].s().ok() == Some(&format!("{field}.{k}"))
                        })
                    {
                        log.push(arr([st(&format!("{field}.{k}")), J::Null, v.clone()]))
                    }
                }
            }
        }
        J::Arr(a) => {
            for (i, v) in a.iter_mut().enumerate() {
                substitute(v, vars, &format!("{field}.{i}"), log)?
            }
        }
        _ => {}
    }
    Ok(())
}

fn valid(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 96
        && name
            .bytes()
            .all(|x| x.is_ascii_alphanumeric() || matches!(x, b'-' | b'_'))
}
fn mark(m: &mut J, k: &str, t: J) -> R<()> {
    if m[k] != J::Null {
        return fail(&format!("duplicate mark {k}"));
    }
    m[k] = t;
    Ok(())
}

struct Expand<'a> {
    defs: &'a J,
    marks: J,
    style: Vec<J>,
    count: usize,
    bytes: usize,
}
impl Expand<'_> {
    fn list(
        &mut self,
        list: &mut J,
        path: &str,
        vars: &BTreeMap<String, J>,
        parent: &J,
        stack: &mut Vec<String>,
        depth: usize,
    ) -> R<()> {
        if depth > MAX_DEPTH {
            return fail(&format!("{path}: layer nesting exceeds {MAX_DEPTH}"));
        }
        let J::Arr(layers) = list else {
            return fail(&format!("{path}: expected layer array"));
        };
        for (i, j) in layers.iter_mut().enumerate() {
            self.count += 1;
            if self.count > MAX_NODES {
                return fail("ui.layers: more than 8192 layers after component expansion");
            }
            let field = format!("{path}.{i}");
            j.obj()?;
            substitute(j, vars, &field, &mut self.style)?;
            let start = if j["t0"] == J::Null {
                parent.clone()
            } else {
                j["t0"].clone()
            };
            if let Ok(name) = j["name"].s() {
                if !valid(name) {
                    return fail(&format!(
                        "{field}.name: use 1..96 ASCII letters, digits, _ or -"
                    ));
                }
                if stack.is_empty() {
                    mark(&mut self.marks, &format!("layer:{name}"), start.clone())?;
                    if j["t1"] != J::Null {
                        mark(
                            &mut self.marks,
                            &format!("layer:{name}:end"),
                            j["t1"].clone(),
                        )?
                    }
                }
            }
            if let Ok(expr) = j["t0"].s()
                && let Some(name) = crate::bind::time_name(expr)
            {
                let mark = st(name);
                j["_base"] = mark.clone();
                j["_mark"] = mark;
            }
            if j["mockup"]["layers"] != J::Null {
                self.list(
                    &mut j["mockup"]["layers"],
                    &format!("{field}.mockup.layers"),
                    vars,
                    &start,
                    stack,
                    depth + 1,
                )?;
            }
            if j["group"] != J::Null {
                check(&j["group"], "layers combine layout style")?;
                self.list(
                    &mut j["group"]["layers"],
                    &format!("{field}.group.layers"),
                    vars,
                    &start,
                    stack,
                    depth + 1,
                )?;
            } else if let Ok(name) = j["use"].s().map(str::to_owned) {
                let def = &self.defs[&name];
                if *def == J::Null {
                    return fail(&format!("{field}.use: unknown component '{name}'"));
                }
                if stack.contains(&name) {
                    return fail(&format!("{field}.use: component cycle {stack:?} -> {name}"));
                }
                check(def, "params layers")?;
                let mut inner = vars.clone();
                if let Ok(args) = j["with"].obj() {
                    for k in args.keys() {
                        if def["params"][k] == J::Null {
                            return fail(&format!("{field}.with.{k}: unknown parameter"));
                        }
                    }
                }
                if def["params"] != J::Null {
                    for (k, ty) in def["params"].obj()? {
                        let v = &j["with"][k];
                        if !valid(k) || inner.contains_key(k) {
                            return fail(&format!("{field}: invalid or conflicting parameter {k}"));
                        }
                        if !match ty.s()? {
                            "string" => v.s().is_ok(),
                            "color" => {
                                crate::color::parse(v, crate::color::Space::Srgb8, k).is_ok()
                            }
                            "number" => v.f().is_ok(),
                            "bool" => matches!(v, J::Bool(_)),
                            "array" => v.items().is_ok(),
                            "object" => v.obj().is_ok(),
                            _ => false,
                        } {
                            return fail(&format!("{field}.with.{k}: expected {}", ty.dump()));
                        }
                        inner.insert(k.clone(), v.clone());
                    }
                }
                self.bytes = self.bytes.saturating_add(def.footprint());
                if self.bytes > crate::system::mem_budget_bytes() {
                    return fail("ui.defs: expanded components exceed the working memory budget");
                }
                j["_layers"] = def["layers"].clone();
                stack.push(name);
                self.list(
                    &mut j["_layers"],
                    &format!("{field}.use"),
                    &inner,
                    &start,
                    stack,
                    depth + 1,
                )?;
                stack.pop();
            }
        }
        Ok(())
    }
}

pub(crate) fn prepare(job: &J) -> R<Option<J>> {
    if job["op"].s().ok() != Some("shot")
        || ["layers", "report", "speech", "camera"]
            .iter()
            .all(|k| job["ui"][k] == J::Null)
    {
        return Ok(None);
    }
    let mut j = job.clone();
    let ui = &mut j["ui"];
    let mut vars = BTreeMap::new();
    let mut seen = std::collections::BTreeSet::new();
    let tokens = &ui["style"]["tokens"];
    if *tokens != J::Null {
        for (family, t) in tokens.obj()? {
            for (k, v) in t.obj()? {
                if !valid(k) || !valid(family) {
                    return fail("ui.style.tokens: invalid name");
                }
                vars.insert(format!("{family}.{k}"), v.clone());
                if seen.insert(k) {
                    vars.insert(k.clone(), v.clone());
                } else {
                    vars.remove(k);
                }
            }
        }
    }
    let defs = ui["defs"].clone();
    let mut cx = Expand {
        defs: &defs,
        marks: obj([]),
        style: vec![],
        count: 0,
        bytes: 0,
    };
    if ui["layers"] != J::Null {
        cx.list(
            &mut ui["layers"],
            "ui.layers",
            &vars,
            &J::Num(0.),
            &mut vec![],
            0,
        )?;
    }
    if ui["style"] != J::Null {
        substitute(&mut ui["style"], &vars, "ui.style", &mut cx.style)?;
    }
    if ui["camera"] != J::Null {
        substitute(&mut ui["camera"], &vars, "ui.camera", &mut cx.style)?
    }
    if ui["speech"] != J::Null {
        let (words, source, energy) = speech::read(&ui["speech"])?;
        let mut aliases = BTreeMap::new();
        if ui["speech"]["keywords"] != J::Null {
            for (k, v) in ui["speech"]["keywords"].obj()? {
                if !valid(k) {
                    return fail("ui.speech.keywords: invalid alias");
                }
                let s = v.s()?;
                let (word, n) = if let Some((w, n)) = s.rsplit_once('#') {
                    (w, n.parse::<usize>()?)
                } else {
                    (s, 1)
                };
                let ix = words
                    .iter()
                    .enumerate()
                    .filter(|(_, w)| w.0 == word)
                    .nth(n.checked_sub(1).ok_or("keyword occurrence starts at 1")?)
                    .ok_or_else(|| format!("ui.speech.keywords.{k}: missing {s}"))?
                    .0;
                aliases.entry(ix).or_insert_with(Vec::new).push(k.clone());
            }
        }
        let mut rows = vec![];
        for (i, (word, t0, t1)) in words.into_iter().enumerate() {
            let mut names = aliases.remove(&i).unwrap_or_default();
            names.push(format!("w{}", i + 1));
            for name in &names {
                mark(&mut cx.marks, name, J::Num(t0))?;
                mark(&mut cx.marks, &format!("{name}:end"), J::Num(t1))?;
            }
            rows.push(arr([
                num(i + 1),
                st(&word),
                J::Num(t0),
                J::Num(t1),
                arr(names.iter().map(|s| st(s))),
            ]));
        }
        ui["_words"] = arr(rows);
        ui["_source"] = st(source);
        for row in energy["syllables"].list()? {
            let a = row.items()?;
            let n = a[0].u()?;
            mark(&mut cx.marks, &format!("s{n}"), a[3].clone())?;
            mark(&mut cx.marks, &format!("s{n}:end"), a[4].clone())?;
        }
        ui["_energy"] = energy;
    }
    ui["_style"] = arr(cx.style);
    let sheet = ui["report"].list()?.contains(&st("sheet"));
    if sheet {
        if j["frames_report"] == J::Bool(false) || j["frames_report"]["sheet"] == J::Bool(false) {
            return fail("ui.report sheet conflicts with frames_report disabled");
        }
        if j["frames_report"].obj().is_err() {
            j["frames_report"] = obj([])
        }
        if j["frames_report"]["sheet"] == J::Null {
            j["frames_report"]["sheet"] = J::Bool(true)
        }
    }
    j["ui"]["_marks"] = cx.marks;
    Ok(Some(j))
}

pub(crate) fn edges(layers: &J, parent: f64) -> R<Vec<(String, f64)>> {
    let mut rows = vec![];
    for j in layers.list()? {
        if j["timing"] != J::Null
            && let Ok(name) = j["name"].s()
            && let Ok(t) = j["t0"].opt_f(parent)
        {
            let trim = if j["trim"]["end"] != J::Null {
                &j["trim"]["end"]
            } else {
                &j["trim"]
            };
            if trim["keys"].list()?.iter().any(|k| k["t"].s().is_ok()) {
                continue;
            }
            for (k, v) in components::marks(j, t)? {
                rows.push((format!("layer:{name}:{k}"), v))
            }
        }
        if let Ok(t) = j["t0"].opt_f(parent) {
            rows.extend(edges(&j["group"]["layers"], t)?);
            rows.extend(edges(&j["mockup"]["layers"], t)?);
        }
    }
    Ok(rows)
}
