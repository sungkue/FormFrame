use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=job.schema.json");
    // CPU-only CLI commands can start without the Windows graphics and font stack.
    if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc")
        && env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows")
    {
        println!("cargo:rustc-link-arg-bin=formframe=delayimp.lib");
        println!("cargo:rustc-link-arg-bin=formframe=/DELAYLOAD:USER32.dll");
        println!("cargo:rustc-link-arg-bin=formframe=/DELAYLOAD:GDI32.dll");
    }
    let source = fs::read_to_string("job.schema.json").unwrap();
    // The global command index needs only the version, not a parsed schema.
    let version: usize = source
        .lines()
        .find_map(|line| line.strip_prefix("  \"version\":"))
        .expect("top-level schema version")
        .trim()
        .trim_end_matches(',')
        .parse()
        .expect("integer schema version");
    println!("cargo:rustc-env=FORMFRAME_SCHEMA_VERSION={version}");
    // Preserve the schema command's historical byte layout, including CRLF.
    let mut wire = String::new();
    let mut in_defs = false;
    let mut index = Vec::new();
    let mut current = None;
    for line in source.lines() {
        // Use the same indentation as the operation boundaries below. Offsets point
        // into the compact wire bytes, never into the original file.
        let header = line
            .strip_prefix("    \"")
            .and_then(|s| s.split_once("\":"));
        if in_defs && (header.is_some() || line.starts_with("  }")) {
            if let Some((name, start)) = current.take() {
                index.push((name, start, wire.trim_end_matches(',').len()));
            }
            in_defs = header.is_some();
        }
        if line.starts_with("  \"$defs\":") {
            in_defs = true;
        }
        if line.starts_with("    \"op_")
            || line.starts_with("    \"result_")
            || line.starts_with("  \"x-cli\":")
        {
            wire.push_str("\r\n");
        }
        if in_defs && let Some((name, _)) = header {
            current = Some((name, wire.len() + name.len() + 3)); // "name":
        }
        let mut quoted = false;
        let mut escaped = false;
        for c in line.chars() {
            if quoted || !c.is_ascii_whitespace() {
                wire.push(c);
            }
            if c == '"' && !escaped {
                quoted = !quoted;
            }
            escaped = quoted && c == '\\' && !escaped;
        }
    }
    wire.push_str("\r\n");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::write(out.join("job.schema.json"), wire).unwrap();
    index.sort_unstable();
    fs::write(out.join("schema_index.rs"), format!("&{index:?}")).unwrap();
}
