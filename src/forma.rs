use crate::{R, fail, json::*, server, system};
use std::{
    collections::BTreeSet,
    fs,
    io::{IsTerminal, Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

pub fn binary() -> R<PathBuf> {
    if let Ok(explicit) = std::env::var("FORMFRAME_FORMA_BIN")
        && !explicit.is_empty()
    {
        let p = PathBuf::from(&explicit);
        if p.is_file() {
            return Ok(p);
        }
        return fail(&format!(
            "FORMFRAME_FORMA_BIN is not a file: {}",
            p.display()
        ));
    }
    let exe = std::env::current_exe()?;
    let name = if cfg!(windows) { "forma.exe" } else { "forma" };
    // nearest <ancestor>/tools/forma/<name>: the release bundle keeps it beside the exe,
    // a cargo build three levels up (<repo>/target/release/formframe)
    let tried: Vec<PathBuf> = exe
        .ancestors()
        .skip(1)
        .take(4)
        .map(|dir| dir.join("tools").join("forma").join(name))
        .collect();
    if let Some(p) = tried.iter().find(|p| p.is_file()) {
        return Ok(p.clone());
    }
    if let Some(paths) = std::env::var_os("PATH")
        && let Some(found) = std::env::split_paths(&paths)
            .map(|d| d.join(name))
            .find(|cand| cand.is_file())
    {
        return Ok(found);
    }
    let tried = tried
        .iter()
        .map(|p| p.display().to_string())
        .collect::<Vec<_>>()
        .join(", ");
    fail(&format!(
        "Forma is missing; set FORMFRAME_FORMA_BIN, install {name} on PATH, or place it at one of: {tried}"
    ))
}

pub fn batch_output(job: &mut J, folder: &Path, id: &str) -> R<PathBuf> {
    let cwd = PathBuf::from(job["cwd"].s()?);
    let ext = job["out_format"].s().unwrap_or("glb").to_owned();
    let J::Arr(args) = &mut job["args"] else {
        return fail("Forma requires args");
    };
    if !matches!(
        args.first().and_then(|a| a.s().ok()),
        Some("eval" | "render" | "draw")
    ) {
        return fail("batch Forma requires eval, render or draw");
    }
    if args
        .iter()
        .filter(|a| matches!(a.s(), Ok("--out" | "-o")))
        .count()
        > 1
    {
        return fail("multiple Forma outputs");
    }
    if let Some(i) = args
        .iter()
        .position(|a| matches!(a.s(), Ok("--out" | "-o")))
    {
        return Ok(cwd.join(args.get(i + 1).ok_or("missing Forma output")?.s()?));
    }
    let subcommand = args[0].s()?;
    if !matches!(
        (subcommand, ext.as_str()),
        ("eval", "glb" | "obj") | ("render", "png") | ("draw", "svg")
    ) {
        return fail("use eval for GLB/OBJ, render for PNG, draw for SVG");
    }
    let path = folder.join("assets").join(format!("{id}.{ext}"));
    args.splice(1..1, [st("--out"), st(&path.to_string_lossy())]);
    Ok(path)
}

pub fn publish(job: &J, product: &Path, dispatch: &mut impl FnMut(&J) -> R<J>) -> R<J> {
    let ext = product
        .extension()
        .and_then(|e| e.to_str())
        .ok_or("Forma output needs an extension")?;
    let out = crate::Output::staged(product, ext)?;
    let mut staged = job.clone();
    let J::Arr(args) = &mut staged["args"] else {
        return fail("missing Forma args");
    };
    let i = args
        .iter()
        .position(|v| matches!(v.s(), Ok("--out" | "-o")))
        .ok_or("missing Forma output")?;
    args[i + 1] = st(&out.tmp.to_string_lossy());
    let result = dispatch(&staged)?;
    if result["exit_code"].u()? != 0 {
        return fail(&format!("Forma failed: {}", result.dump()));
    }
    if out.tmp.metadata()?.len() == 0 {
        return fail("Forma produced no output");
    }
    out.finish()?;
    Ok(result)
}
/// Forma text (scripts, includes, expanded source, pipe output) is held whole in memory, so the
/// working-memory budget (`--mem-mb`) bounds it.
fn text_limit() -> u64 {
    system::mem_budget_bytes() as u64
}

fn has_bom_or_include(text: &str) -> bool {
    text.starts_with('\u{FEFF}')
        || text.lines().any(|line| {
            let trimmed = line.trim_start();
            trimmed
                .strip_prefix("#include_once")
                .or_else(|| trimmed.strip_prefix("#include"))
                .is_some_and(|rest| rest.chars().next().is_some_and(char::is_whitespace))
        })
}

fn parse_include_directive(line: &str) -> R<Option<(bool, &str)>> {
    let trimmed = line.trim();
    let (once, rest) = if let Some(r) = trimmed.strip_prefix("#include_once") {
        (true, r)
    } else if let Some(r) = trimmed.strip_prefix("#include") {
        (false, r)
    } else {
        return Ok(None);
    };
    if !rest.chars().next().is_some_and(char::is_whitespace) {
        return Ok(None);
    }
    let rest = rest.trim_start();
    let Some(after_open) = rest.strip_prefix('"') else {
        return fail("Forma include expects quoted path: #include \"path.forma\"");
    };
    let Some((rel, trailing)) = after_open.split_once('"') else {
        return fail("unterminated Forma include path");
    };
    let trailing = trailing.trim();
    if !trailing.is_empty() && !trailing.starts_with('#') {
        return fail("unexpected trailing tokens after Forma include path");
    }
    if rel.is_empty() {
        return fail("empty Forma include path");
    }
    Ok(Some((once, rel)))
}

/// `stack` holds the files being expanded, so a file that includes itself through any chain is
/// refused exactly; nesting depth is otherwise bounded by the number of distinct files.
fn expand_lines(
    text: &str,
    cur_dir: &Path,
    stack: &mut Vec<PathBuf>,
    seen_once: &mut BTreeSet<PathBuf>,
    out: &mut String,
) -> R<()> {
    let text = text.strip_prefix('\u{FEFF}').unwrap_or(text);
    for line in text.lines() {
        if let Some((once, rel)) = parse_include_directive(line)? {
            let candidate = if Path::new(rel).is_absolute() {
                PathBuf::from(rel)
            } else {
                cur_dir.join(rel)
            };
            let canon = fs::canonicalize(&candidate)
                .map_err(|e| format!("Forma include '{rel}' failed: {e}"))?;
            if stack.contains(&canon) {
                return fail(&format!("cyclic Forma include: {}", canon.display()));
            }
            if once && !seen_once.insert(canon.clone()) {
                continue;
            }
            let bytes = crate::buffers::read_file(&canon, text_limit())?;
            let included = String::from_utf8(bytes)
                .map_err(|e| format!("Forma include '{rel}' is not UTF-8: {e}"))?;
            let next_dir = canon.parent().unwrap_or(cur_dir).to_owned();
            stack.push(canon);
            expand_lines(&included, &next_dir, stack, seen_once, out)?;
            stack.pop();
        } else {
            out.push_str(line);
            out.push('\n');
            // repeated plain #include of one file can multiply the text
            if out.len() as u64 > text_limit() {
                return fail(&format!(
                    "expanded Forma script exceeds the {} B working-memory budget; raise --mem-mb",
                    text_limit()
                ));
            }
        }
    }
    Ok(())
}

pub fn expand_source(source: &str, base_dir: &Path) -> R<Option<String>> {
    if !has_bom_or_include(source) {
        return Ok(None);
    }
    let mut out = String::with_capacity(source.len());
    let mut stack = Vec::new();
    let mut seen_once = BTreeSet::new();
    expand_lines(source, base_dir, &mut stack, &mut seen_once, &mut out)?;
    Ok(Some(out))
}

pub fn expand_file(path: &Path) -> R<Option<String>> {
    let raw = path.to_string_lossy();
    if raw.starts_with(r"\\.\pipe\") || raw.starts_with(r"\\?\pipe\") || !path.is_file() {
        return Ok(None);
    }
    let bytes = crate::buffers::read_file(path, text_limit())?;
    let source = String::from_utf8(bytes)?;
    if !has_bom_or_include(&source) {
        return Ok(None);
    }
    let canon = fs::canonicalize(path)?;
    let base_dir = canon.parent().unwrap_or_else(|| Path::new(".")).to_owned();
    let mut out = String::with_capacity(source.len());
    let mut stack = vec![canon];
    let mut seen_once = BTreeSet::new();
    expand_lines(&source, &base_dir, &mut stack, &mut seen_once, &mut out)?;
    Ok(Some(out))
}

fn parse_vec3_bracket(s: &str) -> Option<[f64; 3]> {
    let inner = s.strip_prefix('[')?.strip_suffix(']')?;
    let mut parts = inner.split(',');
    let x = parts.next()?.trim().parse::<f64>().ok()?;
    let y = parts.next()?.trim().parse::<f64>().ok()?;
    let z = parts.next()?.trim().parse::<f64>().ok()?;
    if parts.next().is_some() || !x.is_finite() || !y.is_finite() || !z.is_finite() {
        return None;
    }
    Some([x, y, z])
}

fn summarize_stdout(output: &str) -> Option<String> {
    let output = output.strip_prefix('\u{FEFF}').unwrap_or(output);
    let mut lines = output.lines();
    let first = lines.next()?.trim();
    if !first.starts_with("OK ") {
        return None;
    }
    let has_alert = |line: &str| {
        let u = line.trim().to_ascii_uppercase();
        u.starts_with("ERR:")
            || u.starts_with("ERR ")
            || u.starts_with("WARN:")
            || u.starts_with("WARN ")
            || u.starts_with("WARNING:")
    };
    let mut part_count = 0usize;
    let mut total_v = 0usize;
    let mut total_f = 0usize;
    let mut has_bbox = false;
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for line in lines {
        if has_alert(line) {
            return None;
        }
        if !line.starts_with("- ") {
            continue;
        }
        let mut v_val = None;
        let mut f_val = None;
        let mut wt_ok = false;
        let mut nm_ok = false;
        let mut b_ok = false;
        for tok in line.split_whitespace() {
            if let Some(s) = tok.strip_prefix("V=") {
                v_val = s.parse::<usize>().ok();
            } else if let Some(s) = tok.strip_prefix("F=") {
                f_val = s.parse::<usize>().ok();
            } else if let Some(s) = tok.strip_prefix("WT=") {
                if s != "ok" {
                    return None;
                }
                wt_ok = true;
            } else if let Some(s) = tok.strip_prefix("NM=") {
                if s.parse::<usize>().ok() != Some(0) {
                    return None;
                }
                nm_ok = true;
            } else if let Some(s) = tok.strip_prefix("B=") {
                if s.parse::<usize>().ok() != Some(0) {
                    return None;
                }
                b_ok = true;
            } else if let Some(s) = tok.strip_prefix("bbox=")
                && let Some((a, b)) = s.split_once("..")
                && let (Some(a), Some(b)) = (parse_vec3_bracket(a), parse_vec3_bracket(b))
            {
                has_bbox = true;
                for i in 0..3 {
                    lo[i] = lo[i].min(a[i]);
                    hi[i] = hi[i].max(b[i]);
                }
            }
        }
        if !wt_ok || !nm_ok || !b_ok {
            return None;
        }
        total_v += v_val?;
        total_f += f_val?;
        part_count += 1;
    }
    if part_count > 0 {
        if has_bbox {
            return Some(format!(
                "{first} V={total_v} F={total_f} WT=all_ok bbox=[{:.2},{:.2},{:.2}]..[{:.2},{:.2},{:.2}]\n",
                lo[0], lo[1], lo[2], hi[0], hi[1], hi[2]
            ));
        }
        return Some(format!("{first} V={total_v} F={total_f} WT=all_ok\n"));
    }
    let has_v = first.split_whitespace().any(|t| t.starts_with("V="));
    let has_wt = first.split_whitespace().any(|t| t == "WT=ok");
    let has_nm = first.split_whitespace().any(|t| t == "NM=0");
    let has_b = first.split_whitespace().any(|t| t == "B=0");
    if has_v && has_wt && has_nm && has_b {
        return Some(format!("{first}\n"));
    }
    None
}

pub(crate) fn takes_value(flag: &str) -> bool {
    matches!(
        flag,
        "--out"
            | "-o"
            | "--render"
            | "--draw"
            | "--size"
            | "--view"
            | "--unit"
            | "--dialect"
            | "-d"
    )
}

fn find_script_arg_index(args: &[String]) -> Option<usize> {
    if !matches!(
        args.first().map(String::as_str),
        Some("eval" | "render" | "draw")
    ) {
        return None;
    }
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            f if takes_value(f) => i += 2,
            "-" => return Some(i),
            s if !s.starts_with('-') => return Some(i),
            _ => i += 1,
        }
    }
    None
}

fn read_text(reader: impl Read) -> R<String> {
    let limit = text_limit();
    let mut b = vec![];
    reader.take(limit + 1).read_to_end(&mut b)?;
    if b.len() as u64 > limit {
        return fail(&format!(
            "Forma pipe text exceeds the {limit} B working-memory budget; raise --mem-mb"
        ));
    }
    Ok(String::from_utf8(b)?)
}

pub fn async_execute(j: &J) -> R<J> {
    let mut staged = j.clone();
    let cwd = Path::new(j["cwd"].s()?);
    let J::Arr(args) = &mut staged["args"] else {
        return fail("missing Forma args");
    };
    let mut outputs = vec![];
    let mut i = 0;
    while i < args.len() {
        if matches!(args[i].s()?, "--out" | "-o" | "--render" | "--draw") {
            i += 1;
            let arg = args.get_mut(i).ok_or("missing Forma output")?;
            let path = cwd.join(arg.s()?);
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .ok_or("Forma output needs an extension")?;
            let output = crate::Output::staged(&path, &format!("part.{ext}"))?;
            *arg = st(&output.tmp.to_string_lossy());
            outputs.push(output);
        }
        i += 1;
    }
    let result = execute(&staged)?;
    if result["exit_code"].u()? == 0 {
        for o in outputs {
            if o.tmp.metadata()?.len() == 0 {
                return fail("Forma produced no output");
            }
            o.finish()?;
        }
    }
    Ok(result)
}
/// Limits of the bundled Forma binary (no source here) whose native error does not say the cause,
/// keyed by a fragment of that error; the note is appended to stderr of the failed run.
const KNOWN_LIMITS: &[(&str, &str)] = &[(
    "self-intersecting surface",
    "formframe: Forma revolve closes an open (r, z) profile through the axis (r = 0); a section off the axis is a closed loop only when its last point repeats its first\n",
)];

fn known_limit(stdout: &str, stderr: &str) -> Option<&'static str> {
    KNOWN_LIMITS
        .iter()
        .find(|(error, _)| stdout.contains(error) || stderr.contains(error))
        .map(|(_, note)| *note)
}

pub fn execute(j: &J) -> R<J> {
    let executable = binary()?;
    let mut args = j["args"]
        .items()?
        .iter()
        .map(|v| Ok(v.s()?.to_owned()))
        .collect::<R<Vec<_>>>()?;
    let cwd = Path::new(j["cwd"].s()?);
    if !cwd.is_absolute() || !cwd.is_dir() {
        return fail("Forma cwd must be an existing absolute directory");
    }
    if j["dry_run"] == J::Bool(true) {
        return Ok(obj([("status", st("planned")), ("op", st("forma"))]));
    }
    let mut input = j["stdin"].s().unwrap_or("").to_owned();
    if let Some(script_idx) = find_script_arg_index(&args) {
        let arg = args[script_idx].as_str();
        if arg != "-" {
            if let Some(expanded) = expand_file(&cwd.join(arg))? {
                args[script_idx] = "-".to_owned();
                input = expanded;
            }
        } else if !input.is_empty()
            && let Some(expanded) = expand_source(&input, cwd)?
        {
            input = expanded;
        }
    } else if !input.is_empty()
        && matches!(
            args.first().map(String::as_str),
            Some("eval" | "render" | "draw")
        )
        && let Some(expanded) = expand_source(&input, cwd)?
    {
        input = expanded;
    }
    let mut child = Command::new(executable)
        .args(&args)
        .current_dir(cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    if let Err(error) = system::encoder(&child) {
        let _ = child.kill();
        let _ = child.wait();
        return Err(error);
    }
    let mut stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let (output, errors, status) = std::thread::scope(|scope| -> R<_> {
        let writer = scope.spawn(move || stdin.write_all(input.as_bytes()));
        let error = scope.spawn(|| read_text(stderr));
        let output = read_text(stdout);
        let status = child.wait()?;
        let sent = writer.join().map_err(|_| "Forma stdin worker stopped")?;
        let errors = error.join().map_err(|_| "Forma stderr worker stopped")??;
        if let Err(e) = sent
            && e.kind() != std::io::ErrorKind::BrokenPipe
        {
            return Err(e.into());
        }
        Ok((output?, errors, status))
    })?;
    let code = status.code().unwrap_or(1);
    let mut errors = errors;
    if code != 0
        && let Some(note) = known_limit(&output, &errors)
    {
        errors.push_str(note);
    }
    let output = if code == 0 && j["compact"] == J::Bool(true) {
        summarize_stdout(&output).unwrap_or(output)
    } else {
        output
    };
    Ok(obj([
        ("exit_code", num(code as u32 as usize)),
        ("stdout", st(&output)),
        ("stderr", st(&errors)),
    ]))
}

pub fn cli(args: &[String]) -> R<()> {
    // FormFrame's own connection flags are not Forma arguments
    let mut args = args.to_vec();
    let pipe = crate::cli::option(&mut args, "--pipe")?;
    args.retain(|a| a != "--auto-start");
    let compact = args
        .iter()
        .any(|a| matches!(a.as_str(), "--compact" | "--summary"));
    let forwarded: Vec<String> = args
        .iter()
        .filter(|a| !matches!(a.as_str(), "--compact" | "--summary"))
        .cloned()
        .collect();
    // help anywhere (`forma eval --help`) answers before any stdin is read
    if forwarded.is_empty()
        || matches!(
            forwarded[0].as_str(),
            "help" | "version" | "-V" | "--version" | "spec"
        )
        || forwarded
            .iter()
            .any(|a| matches!(a.as_str(), "-h" | "--help"))
    {
        let status = Command::new(binary()?).args(&forwarded).status()?;
        std::process::exit(status.code().unwrap_or(1));
    }
    let mut j = obj([
        ("op", st("forma")),
        ("args", arr(forwarded.iter().map(|s| st(s)))),
        ("cwd", st(&std::env::current_dir()?.to_string_lossy())),
    ]);
    if compact {
        j["compact"] = J::Bool(true);
    }
    // Native eval/render/draw consume stdin only when the positional script is absent or "-".
    let mut values = forwarded[1..].iter();
    let mut script = None;
    while let Some(arg) = values.next() {
        match arg.as_str() {
            f if takes_value(f) => {
                values.next();
            }
            "-" => script = Some("-"),
            s if !s.starts_with('-') => script = Some(s),
            _ => {}
        }
    }
    if matches!(forwarded[0].as_str(), "eval" | "render" | "draw")
        && matches!(script, None | Some("-"))
        && !std::io::stdin().is_terminal()
    {
        j["stdin"] = st(&read_text(std::io::stdin().lock())?);
    }
    let pipe_setting = crate::cli::setting(pipe, "FORMFRAME_PIPE")?;
    let response = server::request(
        &j,
        true,
        crate::autostart::LaunchOptions {
            pipe: pipe_setting.as_deref(),
            ..Default::default()
        },
    )?;
    if response["result"] == J::Null
        && let Ok(error) = response["error"].s()
    {
        return fail(error);
    }
    let r = &response["result"];
    std::io::stdout()
        .lock()
        .write_all(r["stdout"].s()?.as_bytes())?;
    std::io::stderr()
        .lock()
        .write_all(r["stderr"].s()?.as_bytes())?;
    std::process::exit(r["exit_code"].u()? as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_summary_condenses_clean_scene_and_preserves_failures() {
        let scene_ok = "\
OK [5.00ms] parts=2
- wall: V=8 F=6 WT=ok NM=0 B=0 g=0 vol=1.000 bbox=[-1.00,0.00,0.00]..[1.00,0.20,2.50] size=[2.00,0.20,2.50]
  tags: back(1) bottom(1)
- floor: V=8 F=6 WT=ok NM=0 B=0 g=0 vol=2.000 bbox=[-2.00,-1.00,-0.10]..[2.00,4.00,0.00] size=[4.00,5.00,0.10]
  tags: top(1)
diff: +wall (vol=1.000); +floor (vol=2.000)
";
        let summary = summarize_stdout(scene_ok).unwrap();
        assert_eq!(
            summary,
            "OK [5.00ms] parts=2 V=16 F=12 WT=all_ok bbox=[-2.00,-1.00,-0.10]..[2.00,4.00,2.50]\n"
        );

        let non_wt = scene_ok.replace("WT=ok NM=0 B=0", "WT=fail NM=1 B=2");
        assert!(summarize_stdout(&non_wt).is_none());

        let has_warn = format!("{scene_ok}WARN: self-intersection\n");
        assert!(summarize_stdout(&has_warn).is_none());
    }

    #[test]
    fn include_preprocessor_expands_nested_once_and_rejects_cycles() -> R<()> {
        let dir = std::env::temp_dir().join(format!("formframe-forma-inc-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("lib"))?;
        let outcome = (|| -> R<()> {
            let shared = dir.join("lib/shared.forma");
            fs::write(&shared, "\u{FEFF}w = 1.0\n")?;
            let sub = dir.join("lib/sub.forma");
            fs::write(&sub, "#include_once \"shared.forma\"\nh = 2.0\n")?;
            let main_no_inc = dir.join("plain.forma");
            fs::write(&main_no_inc, "b = box(1,1,1)\n")?;
            assert!(expand_file(&main_no_inc)?.is_none());

            let main_inc = dir.join("main.forma");
            fs::write(
                &main_inc,
                "#include_once \"lib/shared.forma\"\n#include \"lib/sub.forma\"\nb = box(w, w, h)\n",
            )?;
            let expanded = expand_file(&main_inc)?.unwrap();
            assert_eq!(expanded, "w = 1.0\nh = 2.0\nb = box(w, w, h)\n");

            let cyc_a = dir.join("cyc_a.forma");
            let cyc_b = dir.join("cyc_b.forma");
            fs::write(&cyc_a, "#include \"cyc_b.forma\"\n")?;
            fs::write(&cyc_b, "#include \"cyc_a.forma\"\n")?;
            assert!(expand_file(&cyc_a).is_err());
            Ok(())
        })();
        let _ = fs::remove_dir_all(&dir);
        outcome
    }

    #[test]
    fn windows_negative_exit_code_stays_within_u32_range() {
        let code: i32 = -1073741819; // STATUS_ACCESS_VIOLATION (0xC0000005)
        let encoded = num(code as u32 as usize);
        assert_eq!(encoded.u().unwrap(), 0xC000_0005usize);
    }

    #[test]
    fn revolve_self_intersection_gets_the_profile_rule() {
        // forma 0.4.4: revolve of a 12-point off-axis loop without the closing point
        let native = r#"{"error":"invariant violation on 'a': self-intersecting surface (faces of one shell pass through each other) (auto-rolled back)","ok":false}"#;
        assert!(known_limit(native, "").is_some_and(|n| n.contains("repeats its first")));
        assert!(known_limit(r#"{"error":"line 1: unknown function 'revolv'"}"#, "").is_none());
    }
}
