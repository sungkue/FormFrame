use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=job.schema.json");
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
    for line in source.lines() {
        if line.starts_with("    \"op_")
            || line.starts_with("    \"result_")
            || line.starts_with("  \"x-cli\":")
        {
            wire.push_str("\r\n");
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
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("job.schema.json"),
        wire,
    )
    .unwrap();
}
