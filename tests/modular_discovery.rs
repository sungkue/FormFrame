use std::{
    collections::BTreeMap,
    io::Write,
    process::{Command, Stdio},
};

#[derive(Clone, Debug, PartialEq)]
enum Val {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Val>),
    Obj(BTreeMap<String, Val>),
}

impl Val {
    fn get(&self, k: &str) -> &Val {
        match self {
            Val::Obj(m) => m.get(k).unwrap_or(&Val::Null),
            _ => &Val::Null,
        }
    }
    fn as_str(&self) -> &str {
        match self {
            Val::Str(s) => s.as_str(),
            _ => panic!("expected str, got {self:?}"),
        }
    }
    fn as_f64(&self) -> f64 {
        match self {
            Val::Num(n) => *n,
            _ => panic!("expected number, got {self:?}"),
        }
    }
    fn as_arr(&self) -> &[Val] {
        match self {
            Val::Arr(a) => a,
            _ => panic!("expected array, got {self:?}"),
        }
    }
    fn as_obj(&self) -> &BTreeMap<String, Val> {
        match self {
            Val::Obj(m) => m,
            _ => panic!("expected object, got {self:?}"),
        }
    }
}

struct Parser<'a> {
    b: &'a [u8],
    i: usize,
}
impl<'a> Parser<'a> {
    fn ws(&mut self) {
        while self.i < self.b.len() && self.b[self.i].is_ascii_whitespace() {
            self.i += 1;
        }
    }
    fn str(&mut self) -> String {
        self.i += 1;
        let mut s = Vec::new();
        while self.i < self.b.len() {
            let c = self.b[self.i];
            self.i += 1;
            if c == b'"' {
                break;
            }
            if c == b'\\' {
                let esc = self.b[self.i];
                self.i += 1;
                match esc {
                    b'"' => s.push(b'"'),
                    b'\\' => s.push(b'\\'),
                    b'/' => s.push(b'/'),
                    b'n' => s.push(b'\n'),
                    b'r' => s.push(b'\r'),
                    b't' => s.push(b'\t'),
                    _ => s.push(esc),
                }
            } else {
                s.push(c);
            }
        }
        String::from_utf8(s).unwrap()
    }
    fn val(&mut self) -> Val {
        self.ws();
        match self.b[self.i] {
            b'{' => {
                self.i += 1;
                let mut m = BTreeMap::new();
                loop {
                    self.ws();
                    if self.b[self.i] == b'}' {
                        self.i += 1;
                        return Val::Obj(m);
                    }
                    let k = self.str();
                    self.ws();
                    assert_eq!(self.b[self.i], b':');
                    self.i += 1;
                    let v = self.val();
                    m.insert(k, v);
                    self.ws();
                    if self.b[self.i] == b',' {
                        self.i += 1;
                    }
                }
            }
            b'[' => {
                self.i += 1;
                let mut a = Vec::new();
                loop {
                    self.ws();
                    if self.b[self.i] == b']' {
                        self.i += 1;
                        return Val::Arr(a);
                    }
                    a.push(self.val());
                    self.ws();
                    if self.b[self.i] == b',' {
                        self.i += 1;
                    }
                }
            }
            b'"' => Val::Str(self.str()),
            b't' => {
                self.i += 4;
                Val::Bool(true)
            }
            b'f' => {
                self.i += 5;
                Val::Bool(false)
            }
            b'n' => {
                self.i += 4;
                Val::Null
            }
            _ => {
                let s = self.i;
                while self.i < self.b.len()
                    && (self.b[self.i].is_ascii_digit()
                        || matches!(self.b[self.i], b'-' | b'+' | b'.' | b'e' | b'E'))
                {
                    self.i += 1;
                }
                let txt = std::str::from_utf8(&self.b[s..self.i]).unwrap();
                Val::Num(txt.parse().unwrap())
            }
        }
    }
}

fn parse_json(text: &str) -> Val {
    let mut p = Parser {
        b: text.as_bytes(),
        i: 0,
    };
    p.val()
}

fn run_cli(args: &[&str], stdin_data: Option<&str>) -> (i32, String) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_formframe"));
    cmd.args(args)
        .env("FORMFRAME_CPU_PCT", "100")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if stdin_data.is_some() {
        cmd.stdin(Stdio::piped());
    } else {
        cmd.stdin(Stdio::null());
    }
    let mut child = cmd.spawn().expect("spawn formframe");
    if let Some(input) = stdin_data {
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
    }
    let out = child.wait_with_output().unwrap();
    let code = out.status.code().unwrap_or(-1);
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    (code, stdout)
}

fn collect_refs(v: &Val, out: &mut Vec<String>) {
    match v {
        Val::Arr(items) => {
            for x in items {
                collect_refs(x, out);
            }
        }
        Val::Obj(m) => {
            if let Some(Val::Str(r)) = m.get("$ref")
                && let Some(key) = r.strip_prefix("#/$defs/")
            {
                out.push(key.to_owned());
            }
            for x in m.values() {
                collect_refs(x, out);
            }
        }
        _ => {}
    }
}

#[test]
fn l1_l2_l3_discovery_and_templates_dramatically_reduce_payload() {
    let (c_idx, out_idx) = run_cli(&["tool", "index", "--json"], None);
    assert_eq!(c_idx, 0, "tool index failed: {out_idx}");
    assert!(
        out_idx.len() < 6_000,
        "L1 index too large: {} bytes",
        out_idx.len()
    );
    let idx = parse_json(&out_idx);
    assert_eq!(idx.get("total_ops").as_f64(), 41.0);
    assert_eq!(idx.get("domains").as_arr().len(), 6);

    let (c_dom, out_dom) = run_cli(&["tool", "domain", "modeling", "--json"], None);
    assert_eq!(c_dom, 0, "tool domain modeling failed: {out_dom}");
    assert!(
        out_dom.len() < 10_000,
        "L2 modeling domain card too large: {} bytes",
        out_dom.len()
    );
    let dom = parse_json(&out_dom);
    assert_eq!(dom.get("doc").as_str(), "docs/ai/modeling.md");
    assert_eq!(dom.get("ops").as_arr().len(), 7);

    let (c_pol, out_pol) = run_cli(&["tool", "describe", "--op", "mesh-polish", "--json"], None);
    assert_eq!(c_pol, 0, "tool describe --op mesh-polish failed: {out_pol}");
    assert!(
        out_pol.len() < 20_000,
        "L3 mesh-polish schema too large: {} bytes",
        out_pol.len()
    );
    let pol = parse_json(&out_pol);
    assert_eq!(pol.get("op").as_str(), "mesh-polish");
    let mut refs = Vec::new();
    collect_refs(pol.get("schema"), &mut refs);
    let defs = pol.get("$defs").as_obj();
    for r in &refs {
        assert!(defs.contains_key(r), "dangling $ref {r}");
    }

    let (c_shot, out_shot) = run_cli(
        &[
            "tool",
            "describe",
            "--op",
            "shot",
            "--fields",
            "look_preset,camera,terrain",
            "--json",
        ],
        None,
    );
    assert_eq!(c_shot, 0, "filtered shot schema failed: {out_shot}");
    assert!(
        out_shot.len() < 20_000,
        "L3 filtered shot schema too large: {} bytes",
        out_shot.len()
    );
    let shot_s = parse_json(&out_shot);
    let shot_props = shot_s.get("schema").get("properties").as_obj();
    assert!(shot_props.contains_key("look_preset"));
    assert!(shot_props.contains_key("camera"));
    assert!(shot_props.contains_key("terrain"));
    assert!(!shot_props.contains_key("vfx_fluid_2d"));

    let (c_ds, out_ds) = run_cli(
        &["tool", "describe", "--domain", "modeling", "--json"],
        None,
    );
    assert_eq!(c_ds, 0, "tool describe --domain modeling failed: {out_ds}");
    let ds = parse_json(&out_ds);
    assert_eq!(ds.get("oneOf").as_arr().len(), 7);

    let (c_tl, out_tl) = run_cli(&["tool", "template", "list", "--json"], None);
    assert_eq!(c_tl, 0);
    assert!(!parse_json(&out_tl).get("workflows").as_arr().is_empty());

    for wf in ["master_modeling", "retopo_bake"] {
        let (cw, outw) = run_cli(&["tool", "template", wf, "--json"], None);
        assert_eq!(cw, 0, "template {wf} failed: {outw}");
        assert_eq!(parse_json(&outw).get("op").as_str(), "batch");
    }

    for wf in [
        "vfx_slash",
        "vfx_water_wave",
        "vfx_explosion",
        "vfx_beam",
        "vfx_aura",
    ] {
        let (cw, outw) = run_cli(&["tool", "template", wf, "--json"], None);
        assert_eq!(cw, 0, "vfx template {wf} failed: {outw}");
        assert!(
            outw.len() < 3_000,
            "vfx template {wf} too large: {} bytes",
            outw.len()
        );
        assert_eq!(parse_json(&outw).get("op").as_str(), "shot");
    }

    let (cm, outm) = run_cli(
        &["tool", "template", "mesh-polish", "--minimal", "--json"],
        None,
    );
    assert_eq!(cm, 0);
    assert_eq!(parse_json(&outm).get("op").as_str(), "mesh-polish");

    // Backward compatibility: legacy `tool describe --json` still outputs full 40-op schema.
    let (c_full, out_full) = run_cli(&["tool", "describe", "--json"], None);
    assert_eq!(c_full, 0);
    let full = parse_json(&out_full);
    assert_eq!(full.get("oneOf").as_arr().len(), 41);
    assert_eq!(
        full.get("x-workflows")
            .get("master_modeling")
            .get("stages")
            .as_arr()
            .len(),
        5
    );
}

#[test]
fn typo_and_validation_errors_suggest_closest_field_and_op_command() {
    let (code, out) = run_cli(
        &["mesh-polish", "--standalone", "--json", "-"],
        Some(r#"{"op":"mesh-polish","model":"a.glb","output":"b.glb","bevel_raduis":0.01}"#),
    );
    assert_ne!(code, 0, "expected error exit code for invalid field");
    assert!(
        out.contains("bevel_radius"),
        "missing typo suggestion: {out}"
    );
    assert!(
        out.contains("tool describe --op mesh-polish"),
        "missing op-scoped help hint: {out}"
    );
}
