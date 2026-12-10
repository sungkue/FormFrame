//! Zero-config session ledger: keys scenes by path hash, escalates repeated manual tweaks to explore, locks sub-JND / oscillating loops.
//! Retry counts and locks only apply within a run of attempts sharing one structure hash (numbers masked); a structural change resets them.
use crate::R;
use crate::contract_types::{LedgerVerdict, ParamSpec, RenderAttempt, atomic_write, fnv1a64};
use crate::json::{J, arr, obj, parse, st};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const HISTORY_CAP: usize = 32;
const RESIDUAL_LOCK: f32 = 1.0 / 255.0;

/// FNV-1a 64 of the scene path or output stem, hex. Stable across Rust versions (persisted key).
pub fn scene_key(path_or_stem: &str) -> String {
    format!("{:016x}", fnv1a64(path_or_stem.as_bytes()))
}

/// FNV-1a 64 over the token stream of `src` with numeric literals collapsed to `#` and whitespace ignored.
/// A sign is part of the literal only right after `[ ( , : =` or at the start. Digits inside identifiers stay.
pub fn compute_structure_hash(src: &str) -> u64 {
    let s = src.as_bytes();
    let is_digit_at = |i: usize| s.get(i).is_some_and(u8::is_ascii_digit);
    let mut out: Vec<u8> = Vec::with_capacity(s.len());
    let mut prev: Option<u8> = None;
    let mut i = 0;
    while i < s.len() {
        let c = s[i];
        if c.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        let signed = (c == b'+' || c == b'-')
            && matches!(prev, None | Some(b'[' | b'(' | b',' | b':' | b'='));
        let num_at = if signed { i + 1 } else { i };
        let starts_num =
            is_digit_at(num_at) || (s.get(num_at) == Some(&b'.') && is_digit_at(num_at + 1));
        if starts_num {
            i = num_at;
            if s[i] == b'0' && matches!(s.get(i + 1), Some(b'x' | b'X')) {
                i += 2;
                while s.get(i).is_some_and(u8::is_ascii_hexdigit) {
                    i += 1;
                }
            } else {
                while s.get(i).is_some_and(|b| b.is_ascii_digit() || *b == b'.') {
                    i += 1;
                }
                if matches!(s.get(i), Some(b'e' | b'E')) {
                    let j = if matches!(s.get(i + 1), Some(b'+' | b'-')) {
                        i + 2
                    } else {
                        i + 1
                    };
                    if is_digit_at(j) {
                        i = j;
                        while is_digit_at(i) {
                            i += 1;
                        }
                    }
                }
            }
            while matches!(s.get(i), Some(b'f' | b'F' | b'u' | b'U' | b'l' | b'L')) {
                i += 1;
            }
            out.push(b'#');
            prev = Some(b'#');
        } else if c.is_ascii_alphabetic() || c == b'_' {
            while s
                .get(i)
                .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_')
            {
                out.push(s[i]);
                i += 1;
            }
            prev = Some(s[i - 1]);
        } else if c == b'"' {
            out.push(c);
            i += 1;
            while i < s.len() && s[i] != b'"' {
                if s[i] == b'\\' && i + 1 < s.len() {
                    out.push(s[i]);
                    i += 1;
                }
                out.push(s[i]);
                i += 1;
            }
            out.push(b'"');
            i += 1;
            prev = Some(b'"');
        } else {
            out.push(c);
            prev = Some(c);
            i += 1;
        }
        out.push(0xff); // token boundary: `ab` != `a b`
    }
    fnv1a64(&out)
}

/// One ledger file per parallel-worker shard: `<root>/ledger/<shard>.json`.
pub fn ledger_path(root: &Path, shard_id_hex: &str) -> PathBuf {
    root.join("ledger").join(format!("{shard_id_hex}.json"))
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SessionLedger {
    scenes: BTreeMap<String, Vec<RenderAttempt>>,
    /// Per scene: (structure_hash, step count when an explore sweep ran).
    explored: BTreeMap<String, Vec<(u64, u32)>>,
}

fn get(s: &[(String, f32)], n: &str) -> Option<f32> {
    s.iter().find(|(k, _)| k == n).map(|(_, v)| *v)
}

/// Names whose value differs between two param sets (present in only one counts as changed), sorted.
fn changed(a: &[(String, f32)], b: &[(String, f32)]) -> Vec<String> {
    let mut out: Vec<String> = a
        .iter()
        .chain(b.iter())
        .map(|(n, _)| n.clone())
        .filter(|n| get(a, n) != get(b, n))
        .collect();
    out.sort();
    out.dedup();
    out
}

/// Just-noticeable step of `n`: the spec's, else 5% of the previous value (1e-6 floor).
fn jnd_of(specs: &[ParamSpec], n: &str, prev: f32) -> f32 {
    specs
        .iter()
        .find(|s| s.name == n)
        .map_or((0.05 * prev.abs()).max(1e-6), |s| s.jnd_step)
}

fn composite(a: &RenderAttempt) -> f32 {
    a.objective - a.side_effect
}

/// 1-based step of the best composite among `h` (first wins ties).
fn best_step(h: &[RenderAttempt]) -> u32 {
    let mut best = 0;
    for (i, a) in h.iter().enumerate() {
        if composite(a) > composite(&h[best]) {
            best = i;
        }
    }
    best as u32 + 1
}

fn attempt_to_json(a: &RenderAttempt) -> J {
    let params = arr(a
        .params
        .iter()
        .map(|(n, v)| arr(vec![st(n), J::Num(*v as f64)])));
    let residual = a.residual.map_or(J::Null, |r| J::Num(r as f64));
    obj([
        ("params", params),
        ("structure_hash", st(&format!("{:016x}", a.structure_hash))),
        ("residual", residual),
        ("objective", J::Num(a.objective as f64)),
        ("side_effect", J::Num(a.side_effect as f64)),
    ])
}

fn parse_hash(j: &J) -> R<u64> {
    match u64::from_str_radix(j.s()?, 16) {
        Ok(h) => Ok(h),
        Err(_) => crate::fail("ledger: malformed structure_hash"),
    }
}

fn attempt_from_json(key: &str, j: &J) -> R<RenderAttempt> {
    let mut params = Vec::new();
    for p in j["params"].items()? {
        let pair = p.items()?;
        if pair.len() != 2 {
            return crate::fail("ledger: malformed param pair");
        }
        params.push((pair[0].s()?.to_string(), pair[1].f()? as f32));
    }
    let residual = match &j["residual"] {
        J::Null => None,
        r => Some(r.f()? as f32),
    };
    let structure_hash = match &j["structure_hash"] {
        J::Null => 0,
        h => parse_hash(h)?,
    };
    Ok(RenderAttempt {
        scene_key: key.to_string(),
        structure_hash,
        params,
        residual,
        objective: j["objective"].f()? as f32,
        side_effect: j["side_effect"].f()? as f32,
    })
}

impl SessionLedger {
    /// Missing file -> empty ledger.
    pub fn load(path: &Path) -> R<Self> {
        let mut attempt = 0;
        let root = loop {
            let bytes = match std::fs::read(path) {
                Ok(b) => b,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
                Err(e) => return Err(e.into()),
            };
            match parse(&bytes) {
                Ok(r) => break r,
                // A concurrent writer may be mid-replace; never silently drop history.
                Err(e) if attempt >= 3 => return Err(e),
                Err(_) => {
                    attempt += 1;
                    std::thread::sleep(std::time::Duration::from_millis(2));
                }
            }
        };
        let mut scenes = BTreeMap::new();
        for (key, list) in root["scenes"].obj()? {
            let attempts = list
                .items()?
                .iter()
                .map(|a| attempt_from_json(key, a))
                .collect::<R<Vec<_>>>()?;
            scenes.insert(key.clone(), attempts);
        }
        let mut explored = BTreeMap::new();
        if !matches!(&root["explored"], J::Null) {
            for (key, list) in root["explored"].obj()? {
                let mut marks = Vec::new();
                for m in list.items()? {
                    let pair = m.items()?;
                    if pair.len() != 2 {
                        return crate::fail("ledger: malformed explore mark");
                    }
                    marks.push((parse_hash(&pair[0])?, pair[1].f()? as u32));
                }
                explored.insert(key.clone(), marks);
            }
        }
        Ok(Self { scenes, explored })
    }

    /// Atomic write (temp file + rename); concurrent writers never tear the file.
    pub fn save(&self, path: &Path) -> R<()> {
        let scenes = self
            .scenes
            .iter()
            .map(|(k, v)| (k.clone(), arr(v.iter().map(attempt_to_json))))
            .collect();
        let explored = self
            .explored
            .iter()
            .map(|(k, v)| {
                (
                    k.clone(),
                    arr(v
                        .iter()
                        .map(|(h, s)| arr(vec![st(&format!("{h:016x}")), J::Num(*s as f64)]))),
                )
            })
            .collect();
        let text = obj([("scenes", J::Obj(scenes)), ("explored", J::Obj(explored))]).dump();
        atomic_write(path, text.as_bytes())
    }

    /// Verdict for a render about to run with `params` on `scene_key`. `specs` may be empty (5% JND fallback).
    /// Only the trailing run of attempts with `structure_hash` counts; a different hash is a creative change and always proceeds.
    pub fn check(
        &self,
        scene_key: &str,
        structure_hash: u64,
        params: &[(String, f32)],
        specs: &[ParamSpec],
    ) -> LedgerVerdict {
        let Some(h) = self.scenes.get(scene_key).filter(|h| !h.is_empty()) else {
            return LedgerVerdict::Proceed;
        };
        let last = &h[h.len() - 1];
        if last.structure_hash != structure_hash {
            return LedgerVerdict::Proceed;
        }
        let delta = changed(&last.params, params);
        if delta.is_empty() {
            return LedgerVerdict::Proceed;
        }
        let run = &h[h
            .iter()
            .rposition(|a| a.structure_hash != structure_hash)
            .map_or(0, |i| i + 1)..];
        let marks: Vec<u32> = self
            .explored
            .get(scene_key)
            .into_iter()
            .flatten()
            .filter(|(mh, _)| *mh == structure_hash)
            .map(|(_, m)| *m)
            .collect();

        // Sub-JND: humanly invisible. Two consecutive near-identical frames, or every change under half a JND.
        let tiny = |a: &RenderAttempt| a.residual.is_some_and(|r| r < RESIDUAL_LOCK);
        let flat_frames = run.len() >= 2 && run[run.len() - 2..].iter().all(tiny);
        let below_half_jnd = delta
            .iter()
            .all(|n| match (get(&last.params, n), get(params, n)) {
                (Some(p), Some(v)) => (v - p).abs() < 0.5 * jnd_of(specs, n, p),
                _ => false,
            });
        if flat_frames || below_half_jnd {
            return LedgerVerdict::SubJndLocked {
                best_step: best_step(h),
                reason: "Requested change is below the visible threshold; the render would look the same.".into(),
            };
        }

        if run.len() >= 2 {
            let a = &run[run.len() - 2];
            let ia = (h.len() - 2) as u32; // history index of `a`

            // Oscillation A -> B -> A after an explore already covered this structure.
            if marks.iter().any(|&m| m <= ia) {
                let reverses = changed(&a.params, &last.params).iter().any(|n| {
                    matches!((get(&a.params, n), get(&last.params, n), get(params, n)),
                        (Some(x), Some(y), Some(z)) if (y - x) * (z - y) < 0.0)
                });
                let back_at_a = changed(&a.params, params).iter().all(|n| {
                    matches!((get(&a.params, n), get(params, n)), (Some(x), Some(z)) if (z - x).abs() < jnd_of(specs, n, x))
                });
                if reverses && back_at_a {
                    return LedgerVerdict::OscillationLocked {
                        best_step: best_step(h),
                        reason: "The change returns to an earlier setting after an explore sweep; stop tweaking.".into(),
                    };
                }
            }

            // Repeated small manual retries (two fresh ones since the last explore): hand the search to explore.
            let prev = changed(&a.params, &last.params);
            if !marks.iter().any(|&m| m >= ia)
                && (1..=3).contains(&prev.len())
                && (1..=3).contains(&delta.len())
            {
                let mut axes: Vec<String> =
                    prev.iter().filter(|n| delta.contains(n)).cloned().collect();
                axes.extend(
                    prev.iter()
                        .chain(delta.iter())
                        .filter(|n| !axes.contains(n))
                        .cloned()
                        .collect::<std::collections::BTreeSet<_>>(),
                );
                axes.truncate(2);
                return LedgerVerdict::AutoEscalateExplore {
                    reason: format!(
                        "Repeated manual tweaks of {}; let explore search these axes.",
                        axes.join(", ")
                    ),
                    axes,
                };
            }
        }
        LedgerVerdict::Proceed
    }

    /// Records that an explore sweep ran for this scene + structure at the current step count.
    pub fn mark_explored(&mut self, scene_key: &str, structure_hash: u64) {
        let step = self.steps(scene_key);
        let marks = self.explored.entry(scene_key.to_string()).or_default();
        if !marks.contains(&(structure_hash, step)) {
            marks.push((structure_hash, step));
        }
    }

    /// Recorded attempts for a scene (the step number of its latest render).
    pub fn steps(&self, scene_key: &str) -> u32 {
        self.scenes.get(scene_key).map_or(0, |h| h.len() as u32)
    }
    /// Params of the latest render of a scene.
    pub fn last_params(&self, scene_key: &str) -> Option<&[(String, f32)]> {
        self.scenes
            .get(scene_key)?
            .last()
            .map(|a| a.params.as_slice())
    }
    /// Appends a finished render; returns its 1-based step number within the scene.
    /// Structure hash of the latest render of a scene.
    pub fn last_structure_hash(&self, scene_key: &str) -> Option<u64> {
        self.scenes.get(scene_key)?.last().map(|a| a.structure_hash)
    }
    pub fn record(&mut self, attempt: RenderAttempt) -> u32 {
        let h = self.scenes.entry(attempt.scene_key.clone()).or_default();
        let key = attempt.scene_key.clone();
        h.push(attempt);
        if h.len() > HISTORY_CAP {
            h.remove(0);
            for (_, m) in self.explored.entry(key).or_default() {
                *m = m.saturating_sub(1); // marks index into the history, which just shifted
            }
        }
        h.len() as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contract_types::CostTier;

    const H: u64 = 7;

    fn p(v: f32) -> Vec<(String, f32)> {
        vec![("a".to_string(), v)]
    }

    fn att(
        key: &str,
        hash: u64,
        params: Vec<(String, f32)>,
        residual: Option<f32>,
        objective: f32,
        side_effect: f32,
    ) -> RenderAttempt {
        RenderAttempt {
            scene_key: key.into(),
            structure_hash: hash,
            params,
            residual,
            objective,
            side_effect,
        }
    }

    fn spec(name: &str, jnd: f32) -> ParamSpec {
        ParamSpec {
            name: name.into(),
            min: 0.0,
            max: 10.0,
            default: 1.0,
            jnd_step: jnd,
            log_scale: false,
            cost: CostTier::UniformHot,
            auto_inferred: false,
        }
    }

    #[test]
    fn scene_key_is_fnv1a() {
        assert_eq!(scene_key(""), "cbf29ce484222325");
        assert_eq!(scene_key("x"), scene_key("x"));
        assert_ne!(scene_key("x"), scene_key("y"));
    }

    #[test]
    fn auto_escalate_after_two_one_param_retries() {
        let mut l = SessionLedger::default();
        assert_eq!(l.check("s", H, &p(1.0), &[]), LedgerVerdict::Proceed);
        l.record(att("s", H, p(1.0), None, 0.5, 0.1));
        assert_eq!(l.check("s", H, &p(1.0), &[]), LedgerVerdict::Proceed);
        assert_eq!(l.check("s", H, &p(2.0), &[]), LedgerVerdict::Proceed);
        assert_eq!(l.record(att("s", H, p(2.0), Some(0.2), 0.6, 0.1)), 2);
        match l.check("s", H, &p(3.0), &[]) {
            LedgerVerdict::AutoEscalateExplore { axes, .. } => {
                assert_eq!(axes, vec!["a".to_string()])
            }
            v => panic!("unexpected {v:?}"),
        }
    }

    #[test]
    fn sub_jnd_by_delta_and_by_residual() {
        let mut l = SessionLedger::default();
        l.record(att("s", H, p(1.0), None, 0.5, 0.1));
        assert!(matches!(
            l.check("s", H, &p(1.04), &[spec("a", 0.1)]),
            LedgerVerdict::SubJndLocked { best_step: 1, .. }
        ));
        // Between 0.5*jnd and jnd is no longer locked.
        assert_eq!(
            l.check("s", H, &p(1.07), &[spec("a", 0.1)]),
            LedgerVerdict::Proceed
        );
        l.record(att("s", H, p(1.5), Some(0.001), 0.5, 0.1));
        l.record(att("s", H, p(2.0), Some(0.001), 0.5, 0.1));
        assert!(matches!(
            l.check("s", H, &p(5.0), &[]),
            LedgerVerdict::SubJndLocked { best_step: 1, .. }
        ));
    }

    #[test]
    fn oscillation_needs_prior_explore() {
        let build = |explore: bool| {
            let mut l = SessionLedger::default();
            l.record(att("s", H, p(0.5), None, 0.5, 0.1));
            if explore {
                l.mark_explored("s", H);
            }
            l.record(att("s", H, p(1.0), None, 0.5, 0.1));
            l.record(att("s", H, p(2.0), None, 0.5, 0.1));
            l
        };
        assert!(matches!(
            build(true).check("s", H, &p(1.0), &[]),
            LedgerVerdict::OscillationLocked { best_step: 1, .. }
        ));
        assert!(!matches!(
            build(false).check("s", H, &p(1.0), &[]),
            LedgerVerdict::OscillationLocked { .. }
        ));
    }

    #[test]
    fn structure_hash_change_unlocks() {
        let mut l = SessionLedger::default();
        l.record(att("s", H, p(1.0), None, 0.5, 0.1));
        l.record(att("s", H, p(2.0), Some(0.001), 0.5, 0.1));
        l.record(att("s", H, p(3.0), Some(0.001), 0.5, 0.1));
        assert!(matches!(
            l.check("s", H, &p(9.0), &[]),
            LedgerVerdict::SubJndLocked { .. }
        ));
        assert_eq!(l.check("s", H + 1, &p(9.0), &[]), LedgerVerdict::Proceed);
    }

    #[test]
    fn structure_hash_masks_numbers() {
        let h = compute_structure_hash;
        assert_eq!(h("float a = 1.5*b;"), h("float a = 2.25*b;"));
        assert_eq!(h("x = -1.0e-3f;"), h("x = 7u;"));
        assert_ne!(h("float a = 1.5*b;"), h("float a = 1.5+b;"));
        assert_ne!(h("vec3 c;"), h("vec2 c;"));
    }

    #[test]
    fn cap_and_roundtrip() {
        let mut l = SessionLedger::default();
        let big = 0xdead_beef_0000_0001_u64;
        for i in 0..40 {
            l.record(att(
                "s",
                big,
                p(i as f32),
                if i == 0 { None } else { Some(0.5) },
                0.5,
                0.25,
            ));
        }
        l.mark_explored("s", big);
        assert_eq!(l.scenes["s"].len(), HISTORY_CAP);
        let dir = std::env::temp_dir().join(format!("ff-ledger-test-{}", std::process::id()));
        let path = dir.join("sub").join("ledger.json");
        l.save(&path).unwrap();
        assert_eq!(SessionLedger::load(&path).unwrap(), l);
        assert_eq!(
            SessionLedger::load(&dir.join("missing.json")).unwrap(),
            SessionLedger::default()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn concurrent_shards_never_tear() {
        let dir = std::env::temp_dir().join(format!("ff-ledger-conc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let shards: Vec<String> = (0..5).map(|i| format!("{i:016x}")).collect();
        std::thread::scope(|sc| {
            for t in 0..8usize {
                let path = ledger_path(&dir, &shards[if t < 4 { t } else { 4 }]);
                sc.spawn(move || {
                    for i in 0..20 {
                        let mut l = SessionLedger::load(&path).unwrap();
                        l.record(att("s", H, p(i as f32), None, 0.5, 0.1));
                        l.save(&path).unwrap();
                        SessionLedger::load(&path).unwrap();
                    }
                });
            }
        });
        for sh in &shards[..4] {
            assert_eq!(
                SessionLedger::load(&ledger_path(&dir, sh))
                    .unwrap()
                    .steps("s"),
                20
            );
        }
        let n = SessionLedger::load(&ledger_path(&dir, &shards[4]))
            .unwrap()
            .steps("s");
        assert!((1..=32).contains(&n), "shared shard steps {n}");
        let stray = std::fs::read_dir(dir.join("ledger"))
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| e.path().extension().is_some_and(|x| x == "tmp"))
            .count();
        assert_eq!(stray, 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
