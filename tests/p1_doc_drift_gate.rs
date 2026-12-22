use formframe::spec::docs::{check_docs_sync, sync_docs_and_schema};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const SYNCED_FILES: &[&str] = &[
    "AGENTS.md",
    "docs/REFERENCE.md",
    "docs/ARCHITECTURE.md",
    "job.schema.json",
    "src/templates/workflows.json",
];

struct TempRepo {
    root: PathBuf,
}

impl TempRepo {
    fn new(tag: &str) -> Self {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "formframe_doc_drift_{tag}_{}_{id}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).expect("create temp repo");
        let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
        for rel in SYNCED_FILES {
            let src = manifest.join(rel);
            let dst = root.join(rel);
            if let Some(parent) = dst.parent() {
                fs::create_dir_all(parent).expect("create parent dir");
            }
            fs::copy(&src, &dst).unwrap_or_else(|e| panic!("copy {rel}: {e}"));
        }
        Self { root }
    }
}

impl Drop for TempRepo {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn repo_docs_and_schema_match_opspec_ssot() {
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"));
    if let Err(e) = check_docs_sync(repo_root) {
        panic!("doc/schema drift gate failed:\n{e}");
    }
}

#[test]
#[ignore = "mutates repository docs and job.schema.json; run explicitly with --ignored"]
fn sync_repo_docs_and_schema() {
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"));
    sync_docs_and_schema(repo_root).expect("sync_docs_and_schema");
    check_docs_sync(repo_root).expect("check_docs_sync after sync");
}

#[test]
fn drift_gate_catches_mutations_and_sync_restores() {
    let tmp = TempRepo::new("mutations");
    let root = &tmp.root;

    // 0. Clean copy passes check_docs_sync.
    check_docs_sync(root).expect("clean temp copy must pass check_docs_sync");

    // 1. AGENTS.md: missing op detected, sync restores.
    let agents_path = root.join("AGENTS.md");
    let agents_orig = fs::read_to_string(&agents_path).unwrap();
    let agents_mut = agents_orig.replacen("make-model", "removed-op", 1);
    assert_ne!(agents_orig, agents_mut);
    fs::write(&agents_path, &agents_mut).unwrap();
    let err = check_docs_sync(root).unwrap_err().to_string();
    assert!(err.contains("AGENTS.md"), "expected AGENTS.md error: {err}");
    assert!(
        err.contains("make-model"),
        "expected missing op name 'make-model': {err}"
    );
    assert!(
        err.contains("removed-op"),
        "expected unknown token 'removed-op': {err}"
    );
    // Restore original text before next isolated check (sync appends missing ops; remove unknown token first).
    let agents_missing_only = agents_orig.replacen("make-model 생성 → ", "", 1);
    assert_ne!(agents_orig, agents_missing_only);
    fs::write(&agents_path, &agents_missing_only).unwrap();
    let err = check_docs_sync(root).unwrap_err().to_string();
    assert!(err.contains("AGENTS.md"), "expected AGENTS.md error: {err}");
    assert!(
        err.contains("make-model"),
        "expected missing op name 'make-model': {err}"
    );
    sync_docs_and_schema(root).expect("sync restores AGENTS.md");
    check_docs_sync(root).expect("AGENTS.md passes after sync");

    // 2. docs/REFERENCE.md: heading count and deleted row detected, sync restores.
    let ref_path = root.join("docs/REFERENCE.md");
    let ref_orig = fs::read_to_string(&ref_path).unwrap();
    let ref_mut_heading = ref_orig.replacen("## 42 Operations Map", "## 41 Operations Map", 1);
    assert_ne!(ref_orig, ref_mut_heading);
    fs::write(&ref_path, &ref_mut_heading).unwrap();
    let err = check_docs_sync(root).unwrap_err().to_string();
    assert!(
        err.contains("docs/REFERENCE.md"),
        "expected docs/REFERENCE.md heading error: {err}"
    );
    sync_docs_and_schema(root).expect("sync restores REFERENCE.md heading");
    check_docs_sync(root).expect("REFERENCE.md heading passes after sync");

    let eol = if ref_orig.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut ref_lines: Vec<&str> = ref_orig.split(eol).collect();
    let rig_pos = ref_lines
        .iter()
        .position(|l| l.starts_with("| `rig` |"))
        .expect("rig row present");
    ref_lines.remove(rig_pos);
    fs::write(&ref_path, ref_lines.join(eol)).unwrap();
    let err = check_docs_sync(root).unwrap_err().to_string();
    assert!(
        err.contains("docs/REFERENCE.md"),
        "expected docs/REFERENCE.md deleted-row error: {err}"
    );
    sync_docs_and_schema(root).expect("sync restores REFERENCE.md row");
    check_docs_sync(root).expect("REFERENCE.md row passes after sync");

    // 3. docs/ARCHITECTURE.md: count token and marker table corruption detected, sync restores.
    let arch_path = root.join("docs/ARCHITECTURE.md");
    let arch_orig = fs::read_to_string(&arch_path).unwrap();
    let arch_mut_count = arch_orig.replacen("42-op", "41-op", 1);
    assert_ne!(arch_orig, arch_mut_count);
    fs::write(&arch_path, &arch_mut_count).unwrap();
    let err = check_docs_sync(root).unwrap_err().to_string();
    assert!(
        err.contains("docs/ARCHITECTURE.md"),
        "expected docs/ARCHITECTURE.md count error: {err}"
    );
    sync_docs_and_schema(root).expect("sync restores ARCHITECTURE.md count");
    check_docs_sync(root).expect("ARCHITECTURE.md count passes after sync");

    let arch_mut_table = arch_orig.replacen("| `rigging` | 2 |", "| `rigging` | 9 |", 1);
    assert_ne!(arch_orig, arch_mut_table);
    fs::write(&arch_path, &arch_mut_table).unwrap();
    let err = check_docs_sync(root).unwrap_err().to_string();
    assert!(
        err.contains("docs/ARCHITECTURE.md"),
        "expected docs/ARCHITECTURE.md table error: {err}"
    );
    sync_docs_and_schema(root).expect("sync restores ARCHITECTURE.md table");
    check_docs_sync(root).expect("ARCHITECTURE.md table passes after sync");

    // 4. job.schema.json: drift detected, sync restores.
    let schema_path = root.join("job.schema.json");
    let schema_orig = fs::read_to_string(&schema_path).unwrap();
    let schema_mut = schema_orig.replacen("\"version\": 1", "\"version\": 99", 1);
    assert_ne!(schema_orig, schema_mut);
    fs::write(&schema_path, &schema_mut).unwrap();
    let err = check_docs_sync(root).unwrap_err().to_string();
    assert!(
        err.contains("job.schema.json"),
        "expected job.schema.json error: {err}"
    );
    sync_docs_and_schema(root).expect("sync restores job.schema.json");
    check_docs_sync(root).expect("job.schema.json passes after sync");

    // 5. Re-running sync_docs_and_schema is byte-for-byte idempotent.
    let snapshot_before: Vec<Vec<u8>> = SYNCED_FILES
        .iter()
        .map(|rel| fs::read(root.join(rel)).unwrap())
        .collect();
    sync_docs_and_schema(root).expect("second sync_docs_and_schema");
    for (rel, before) in SYNCED_FILES.iter().zip(snapshot_before.iter()) {
        let after = fs::read(root.join(rel)).unwrap();
        assert_eq!(
            *before, after,
            "sync_docs_and_schema not idempotent for {rel}"
        );
    }
    check_docs_sync(root).expect("final check_docs_sync");
}

/// The binary embeds MarkovJunior-derived code and CC-BY leaf outlines. THIRD_PARTY_NOTICES.md
/// links their full notices, so every release archive carries both files at the linked paths.
#[test]
fn release_archives_carry_the_linked_third_party_notices() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let read = |rel: &str| fs::read_to_string(root.join(rel)).unwrap();
    let notices = read("THIRD_PARTY_NOTICES.md");
    let workflow = read(".github/workflows/release.yml");
    let steps: Vec<_> = workflow
        .split("- name: ")
        .filter(|s| s.starts_with("Package release archive"))
        .collect();
    assert_eq!(steps.len(), 2, "Windows and Unix packaging steps");
    for file in [
        "src/mjcore/LICENSE-MarkovJunior",
        "src/modeler/surfaces/SOURCES.md",
    ] {
        assert!(root.join(file).is_file(), "{file}");
        assert!(notices.contains(&format!("]({file})")), "{file}");
        let (dir, _) = file.rsplit_once('/').unwrap();
        for step in &steps {
            assert!(
                step.lines()
                    .any(|l| l.contains(file) && l.contains(&format!("dist/bundle/{dir}"))),
                "{file} is not copied to dist/bundle/{dir}:\n{step}"
            );
        }
    }
}

/// Every page that sends a reader to photoreal rendering names the systems that can run it.
#[test]
fn photoreal_docs_name_the_supported_systems() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    for rel in [
        "AGENTS.md",
        "README.md",
        "README.ko.md",
        "docs/GUIDE.md",
        "docs/ARCHITECTURE.md",
        "pathtrace/README.md",
    ] {
        let text = fs::read_to_string(root.join(rel)).unwrap();
        assert!(
            text.lines().any(|l| {
                ["NVIDIA RTX", "Apple Silicon", "Linux", "Windows"]
                    .iter()
                    .all(|w| l.contains(w))
                    && ["photoreal", "실사"]
                        .iter()
                        .any(|w| l.to_lowercase().contains(w))
            }),
            "{rel} does not say where photoreal rendering runs"
        );
        assert!(
            !text.contains("photoreal with deterministic CPU fallback"),
            "{rel}: photoreal has no CPU fallback"
        );
    }
    // `formframe guide TOPIC` prints one section, so each of the two has to say it itself
    for topic in ["photoreal", "photoreal-setup"] {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_formframe"))
            .args(["guide", topic])
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(text.contains("Linux"), "guide {topic}: {text}");
    }
}
