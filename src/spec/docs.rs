//! Documentation and schema drift gate against the `src/spec/` SSOT.

use crate::spec::{DOMAINS, OPS, OpSpec, RefGroup, emit_job_schema, emit_job_schema_pretty};
use crate::{J, R, fail};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

const ARCH_TABLE_BEGIN: &str = "<!-- BEGIN OPSPEC DOMAIN TABLE -->";
const ARCH_TABLE_END: &str = "<!-- END OPSPEC DOMAIN TABLE -->";
const CAP_MAP_BEGIN: &str = "<!-- BEGIN OPSPEC CAPABILITY MAP -->";
const CAP_MAP_END: &str = "<!-- END OPSPEC CAPABILITY MAP -->";

/// Verify `job.schema.json`, `AGENTS.md`, `docs/REFERENCE.md`, and `docs/ARCHITECTURE.md`
/// against `crate::spec::{DOMAINS, OPS}`.
pub fn check_docs_sync(repo_root: &Path) -> R<()> {
    let mut errors = Vec::new();
    if let Err(e) = check_job_schema(repo_root) {
        errors.push(e.to_string());
    }
    if let Err(e) = check_agents_md(repo_root) {
        errors.push(e.to_string());
    }
    if let Err(e) = check_reference_md(repo_root) {
        errors.push(e.to_string());
    }
    if let Err(e) = check_architecture_md(repo_root) {
        errors.push(e.to_string());
    }
    if errors.is_empty() {
        Ok(())
    } else {
        fail(&errors.join("\n"))
    }
}

/// Deterministically sync `docs/REFERENCE.md`, `docs/ARCHITECTURE.md`, `AGENTS.md`,
/// and `job.schema.json` from `crate::spec::{DOMAINS, OPS}`.
/// Preserves each file's existing line ending style and leaves already-synced files untouched.
pub fn sync_docs_and_schema(repo_root: &Path) -> R<()> {
    sync_reference_md(repo_root)?;
    sync_architecture_md(repo_root)?;
    sync_agents_md(repo_root)?;
    sync_job_schema(repo_root)?;
    Ok(())
}

fn detect_eol(raw: &str) -> &'static str {
    if raw.contains("\r\n") { "\r\n" } else { "\n" }
}

fn normalize_lf(raw: &str) -> String {
    raw.replace("\r\n", "\n")
}

fn apply_eol(lf: &str, eol: &str) -> String {
    if eol == "\r\n" {
        lf.replace('\n', "\r\n")
    } else {
        lf.to_owned()
    }
}

fn read_text(path: &Path) -> R<String> {
    fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()).into())
}

fn write_if_changed(path: &Path, existing_raw: &str, new_lf: &str, eol: &str) -> R<()> {
    let out = apply_eol(new_lf, eol);
    if out != existing_raw {
        fs::write(path, out.as_bytes()).map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(())
}

fn first_line_diff(label: &str, expected: &str, actual: &str) -> String {
    let exp_lines: Vec<&str> = expected.split('\n').collect();
    let act_lines: Vec<&str> = actual.split('\n').collect();
    let max = exp_lines.len().max(act_lines.len());
    for i in 0..max {
        let e = exp_lines.get(i).copied();
        let a = act_lines.get(i).copied();
        if e != a {
            return format!(
                "{label} drift at line {}:\n  expected: {}\n  actual:   {}",
                i + 1,
                e.unwrap_or("<EOF>"),
                a.unwrap_or("<EOF>"),
            );
        }
    }
    format!("{label} drift")
}

fn ref_group_counts() -> [usize; 4] {
    let mut counts = [0usize; 4];
    for op in OPS {
        match op.ref_group {
            RefGroup::A => counts[0] += 1,
            RefGroup::B => counts[1] += 1,
            RefGroup::C => counts[2] += 1,
            RefGroup::D => counts[3] += 1,
        }
    }
    counts
}

fn ref_group_heading(group: RefGroup, count: usize) -> String {
    match group {
        RefGroup::A => format!(
            "### A. Procedural Modeling, High-Poly Polish, Auto-Rigging, Retopology & Assembly ({count})"
        ),
        RefGroup::B => {
            format!("### B. Multi-View Mocap, Retargeting, Editing & Audio Sync ({count})")
        }
        RefGroup::C => format!(
            "### C. CPU/GPU Rendering, Universal VFX, Cutscene Editing, Sound & Visual Review ({count})"
        ),
        RefGroup::D => {
            format!("### D. Inspection, Quantitative QA, DAG Batch & Async Jobs ({count})")
        }
    }
}

// ---------------------------------------------------------------------------
// 1. job.schema.json
// ---------------------------------------------------------------------------

fn first_json_diff(path: &str, expected: &J, actual: &J) -> Option<String> {
    if expected == actual {
        return None;
    }
    match (expected, actual) {
        (J::Obj(em), J::Obj(am)) => {
            for (k, ev) in em {
                match am.get(k) {
                    None => return Some(format!("{path}.{k}: missing key")),
                    Some(av) => {
                        if let Some(d) = first_json_diff(&format!("{path}.{k}"), ev, av) {
                            return Some(d);
                        }
                    }
                }
            }
            for k in am.keys() {
                if !em.contains_key(k) {
                    return Some(format!("{path}.{k}: unexpected extra key"));
                }
            }
            Some(format!("{path}: object differs"))
        }
        (J::Arr(ea), J::Arr(aa)) => {
            if ea.len() != aa.len() {
                return Some(format!(
                    "{path}: array length mismatch (expected {}, actual {})",
                    ea.len(),
                    aa.len()
                ));
            }
            for (i, (ev, av)) in ea.iter().zip(aa.iter()).enumerate() {
                if let Some(d) = first_json_diff(&format!("{path}[{i}]"), ev, av) {
                    return Some(d);
                }
            }
            Some(format!("{path}: array differs"))
        }
        _ => Some(format!(
            "{path}: value mismatch (expected {expected:?}, actual {actual:?})"
        )),
    }
}

fn check_job_schema(repo_root: &Path) -> R<()> {
    let schema_path = repo_root.join("job.schema.json");
    let raw = fs::read(&schema_path).map_err(|e| format!("job.schema.json: {e}"))?;
    let parsed = crate::parse(&raw).map_err(|e| format!("job.schema.json parse error: {e}"))?;
    let expected = emit_job_schema();
    if let Some(diff) = first_json_diff("$", &expected, &parsed) {
        return fail(&format!("job.schema.json drift vs OpSpec SSOT: {diff}"));
    }
    let pretty = emit_job_schema_pretty();
    let reparsed = crate::parse(pretty.as_bytes())
        .map_err(|e| format!("job.schema.json pretty emit parse error: {e}"))?;
    if let Some(diff) = first_json_diff("$", &expected, &reparsed) {
        return fail(&format!(
            "job.schema.json drift in emit_job_schema_pretty(): {diff}"
        ));
    }
    Ok(())
}

fn sync_job_schema(repo_root: &Path) -> R<()> {
    let schema_path = repo_root.join("job.schema.json");
    let expected = emit_job_schema();
    let up_to_date = match fs::read(&schema_path) {
        Ok(raw) => crate::parse(&raw).is_ok_and(|parsed| parsed == expected),
        Err(_) => false,
    };
    if !up_to_date {
        crate::spec::write_job_schema(&schema_path)?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// 2. AGENTS.md
// ---------------------------------------------------------------------------

struct AgentsRow {
    line_idx: usize,
    goal: String,
    ops_col: String,
    templates_col: String,
}

fn parse_agents_table(lf: &str) -> R<Vec<AgentsRow>> {
    let lines: Vec<&str> = lf.split('\n').collect();
    let Some(header_idx) = lines.iter().position(|l| l.starts_with("| 목표 |")) else {
        return fail("AGENTS.md: missing goal-to-op table header '| 목표 |'");
    };
    let mut rows = Vec::new();
    for (idx, line) in lines.iter().enumerate().skip(header_idx + 1) {
        if line.trim().is_empty() {
            break;
        }
        if line.starts_with("|---") || line.starts_with("| ---") {
            continue;
        }
        let inner = line.trim().trim_start_matches('|').trim_end_matches('|');
        let cols: Vec<&str> = inner.split('|').collect();
        if cols.len() < 3 {
            return fail(&format!(
                "AGENTS.md: malformed table row at line {}: {line}",
                idx + 1
            ));
        }
        rows.push(AgentsRow {
            line_idx: idx,
            goal: cols[0].trim().to_owned(),
            ops_col: cols[1].trim().to_owned(),
            templates_col: cols[2].trim().to_owned(),
        });
    }
    Ok(rows)
}

fn is_before_blocked(text: &str, abs: usize) -> bool {
    text[..abs]
        .chars()
        .next_back()
        .is_some_and(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
}

fn is_after_blocked(text: &str, end: usize) -> bool {
    let mut it = text[end..].chars();
    match it.next() {
        None => false,
        Some(c) if c.is_ascii_alphanumeric() || c == '-' || c == '_' => true,
        // Ignore dotted field paths (`shot.ui`, `shot.vfx_fluid_2d`), allow sentence periods (`silhouette-fit.`).
        Some('.') => it
            .next()
            .is_some_and(|next| next.is_ascii_alphanumeric() || next == '_'),
        Some(_) => false,
    }
}

fn contains_op_token(text: &str, op: &str) -> bool {
    let mut start = 0;
    while let Some(rel) = text[start..].find(op) {
        let abs = start + rel;
        let end = abs + op.len();
        if !is_before_blocked(text, abs) && !is_after_blocked(text, end) {
            return true;
        }
        start = abs + op.len();
    }
    false
}

/// Remove markdown link target `(url)` after `]` so file paths like `docs/FLUID_25D.md`
/// are not scanned as op tokens.
fn strip_markdown_link_targets(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        out.push(chars[i]);
        if chars[i] == ']' && i + 1 < chars.len() && chars[i + 1] == '(' {
            i += 2;
            while i < chars.len() && chars[i] != ')' {
                i += 1;
            }
            if i < chars.len() && chars[i] == ')' {
                out.push(' ');
                i += 1;
            }
            continue;
        }
        i += 1;
    }
    out
}

fn is_op_shaped_token(tok: &str) -> bool {
    !tok.is_empty()
        && tok
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && tok.bytes().any(|b| b.is_ascii_lowercase())
        && !tok.starts_with('-')
        && !tok.ends_with('-')
}

fn collect_candidate_op_tokens(col: &str) -> Vec<String> {
    let cleaned = strip_markdown_link_targets(col);
    let mut out = Vec::new();
    let bytes = cleaned.as_bytes();

    // 1. Backticked single identifier tokens (excluding dotted field paths / assignments).
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'`'
            && let Some(rel_end) = cleaned[i + 1..].find('`')
        {
            let span = cleaned[i + 1..i + 1 + rel_end].trim();
            if is_op_shaped_token(span) {
                out.push(span.to_owned());
            }
            i = i + 1 + rel_end + 1;
            continue;
        }
        i += 1;
    }

    // 2. Hyphenated ASCII tokens (e.g. `make-model`, `bogus-op`).
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' {
            let start = i;
            while i < bytes.len()
                && (bytes[i].is_ascii_lowercase() || bytes[i].is_ascii_digit() || bytes[i] == b'-')
            {
                i += 1;
            }
            let end = i;
            let touches_non_op = cleaned[..start]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_ascii_uppercase() || c == '_' || c == '.' || c == '=')
                || {
                    let mut it = cleaned[end..].chars();
                    match it.next() {
                        Some(c) if c.is_ascii_uppercase() || c == '_' || c == '=' => true,
                        Some('.') => it
                            .next()
                            .is_some_and(|next| next.is_ascii_alphanumeric() || next == '_'),
                        _ => false,
                    }
                };
            let tok = &cleaned[start..end];
            if !touches_non_op && tok.contains('-') && is_op_shaped_token(tok) {
                out.push(tok.to_owned());
            }
        } else {
            i += 1;
        }
    }

    out
}

fn load_workflow_template_names(repo_root: &Path) -> R<BTreeSet<String>> {
    let path = repo_root.join("src/templates/workflows.json");
    let raw = fs::read(&path).map_err(|e| format!("src/templates/workflows.json: {e}"))?;
    let val = crate::parse(&raw).map_err(|e| format!("src/templates/workflows.json: {e}"))?;
    let J::Obj(map) = val else {
        return fail("src/templates/workflows.json: expected top-level JSON object");
    };
    Ok(map.into_keys().collect())
}

fn render_agents_cap_map() -> String {
    let body = crate::spec::capability::render_capability_map();
    let trimmed = body.trim_end_matches('\n');
    format!("{CAP_MAP_BEGIN}\n```text\n{trimmed}\n```\n{CAP_MAP_END}")
}

fn find_cap_map_range(lf: &str) -> R<Option<(usize, usize)>> {
    let Some(start) = lf.find(CAP_MAP_BEGIN) else {
        return Ok(None);
    };
    let Some(end_rel) = lf[start..].find(CAP_MAP_END) else {
        return fail(&format!("AGENTS.md: missing '{CAP_MAP_END}' marker"));
    };
    Ok(Some((start, start + end_rel + CAP_MAP_END.len())))
}

fn check_agents_md(repo_root: &Path) -> R<()> {
    let path = repo_root.join("AGENTS.md");
    let raw = read_text(&path)?;
    let lf = normalize_lf(&raw);
    let rows = parse_agents_table(&lf)?;
    let templates = load_workflow_template_names(repo_root)?;
    let known_ops: BTreeSet<&str> = OPS.iter().map(|op| op.name).collect();
    let owned_goals: BTreeSet<&str> = OPS.iter().map(|op| op.agents_goal).collect();

    let mut row_by_goal: BTreeMap<&str, &AgentsRow> = BTreeMap::new();
    for row in &rows {
        row_by_goal.insert(row.goal.as_str(), row);
    }

    let mut errs = Vec::new();

    // Every op in OPS must appear in its assigned agents_goal row.
    for op in OPS {
        match row_by_goal.get(op.agents_goal) {
            None => errs.push(format!(
                "AGENTS.md: missing goal row '{}' required by op '{}'",
                op.agents_goal, op.name
            )),
            Some(row) => {
                if !contains_op_token(&row.ops_col, op.name) {
                    errs.push(format!(
                        "AGENTS.md: op '{}' missing from goal row '{}'",
                        op.name, op.agents_goal
                    ));
                }
            }
        }
    }

    // Check unknown op tokens, cross-goal misplacements, and template references.
    for row in &rows {
        for tok in collect_candidate_op_tokens(&row.ops_col) {
            if !known_ops.contains(tok.as_str()) {
                errs.push(format!(
                    "AGENTS.md: unknown op token '{}' in goal row '{}'",
                    tok, row.goal
                ));
            }
        }
        if owned_goals.contains(row.goal.as_str()) {
            for op in OPS {
                if op.agents_goal != row.goal && contains_op_token(&row.ops_col, op.name) {
                    errs.push(format!(
                        "AGENTS.md: op '{}' belongs to goal row '{}', not '{}'",
                        op.name, op.agents_goal, row.goal
                    ));
                }
            }
        }
        for tmpl in row.templates_col.split(',') {
            let name = tmpl.trim();
            if !name.is_empty() && !templates.contains(name) {
                errs.push(format!(
                    "AGENTS.md: unknown workflow template '{}' in goal row '{}'",
                    name, row.goal
                ));
            }
        }
    }

    match find_cap_map_range(&lf) {
        Ok(Some((start, end))) => {
            let actual = &lf[start..end];
            let expected = render_agents_cap_map();
            if actual != expected {
                errs.push(first_line_diff(
                    "AGENTS.md capability map",
                    &expected,
                    actual,
                ));
            }
        }
        Ok(None) => errs.push(format!(
            "AGENTS.md: missing '{CAP_MAP_BEGIN}' ... '{CAP_MAP_END}' block"
        )),
        Err(e) => errs.push(e.to_string()),
    }

    if errs.is_empty() {
        Ok(())
    } else {
        fail(&errs.join("\n"))
    }
}

fn sync_agents_md(repo_root: &Path) -> R<()> {
    let path = repo_root.join("AGENTS.md");
    let raw = read_text(&path)?;
    let eol = detect_eol(&raw);
    let lf = normalize_lf(&raw);
    let mut rows = parse_agents_table(&lf)?;
    let mut lines: Vec<String> = lf.split('\n').map(str::to_owned).collect();

    let mut changed = false;
    for op in OPS {
        if let Some(row) = rows.iter_mut().find(|r| r.goal == op.agents_goal)
            && !contains_op_token(&row.ops_col, op.name)
        {
            if row.ops_col.is_empty() {
                row.ops_col.push_str(op.name);
            } else {
                row.ops_col.push_str(", ");
                row.ops_col.push_str(op.name);
            }
            lines[row.line_idx] =
                format!("| {} | {} | {} |", row.goal, row.ops_col, row.templates_col);
            changed = true;
        }
    }

    let mut new_lf = lines.join("\n");
    let expected_cap = render_agents_cap_map();
    match find_cap_map_range(&new_lf)? {
        Some((start, end)) => {
            if new_lf[start..end] != expected_cap {
                let mut updated = String::with_capacity(new_lf.len());
                updated.push_str(&new_lf[..start]);
                updated.push_str(&expected_cap);
                updated.push_str(&new_lf[end..]);
                new_lf = updated;
                changed = true;
            }
        }
        None => {
            let trimmed_end = new_lf.trim_end_matches('\n').len();
            new_lf.truncate(trimmed_end);
            new_lf.push_str("\n\n");
            new_lf.push_str(&expected_cap);
            changed = true;
        }
    }

    if changed {
        write_if_changed(&path, &raw, &new_lf, eol)?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// 3. docs/REFERENCE.md
// ---------------------------------------------------------------------------

fn find_ref_ops_section(lf: &str) -> R<(usize, usize)> {
    let mut offset = 0;
    let mut start = None;
    for line in lf.split('\n') {
        if line.starts_with("## ") && line.ends_with(" Operations Map") {
            start = Some(offset);
            break;
        }
        offset += line.len() + 1;
    }
    let Some(start) = start else {
        return fail("docs/REFERENCE.md: missing '## <N> Operations Map' heading");
    };
    let rest = &lf[start..];
    let Some(sep_rel) = rest.find("\n---\n") else {
        return fail("docs/REFERENCE.md: missing '---' separator after Operations Map");
    };
    let mut end = start + sep_rel;
    while end > start && lf.as_bytes()[end - 1] == b'\n' {
        end -= 1;
    }
    Ok((start, end))
}

fn extract_existing_ref_order(section: &str) -> Vec<String> {
    let mut order = Vec::new();
    for line in section.split('\n') {
        if let Some(after) = line.strip_prefix("| `")
            && let Some(end) = after.find("` |")
        {
            let name = &after[..end];
            if name != "op" {
                order.push(name.to_owned());
            }
        }
    }
    order
}

fn render_ref_ops_section(preferred_order: &[String]) -> String {
    let mut out = format!("## {} Operations Map\n\n", OPS.len());
    let groups = [RefGroup::A, RefGroup::B, RefGroup::C, RefGroup::D];
    for (gi, group) in groups.iter().enumerate() {
        let mut group_ops: Vec<&OpSpec> = OPS.iter().filter(|op| op.ref_group == *group).collect();
        // Preserve existing curated pipeline order for ops already listed; append new ops in OPS order.
        let mut ordered: Vec<&OpSpec> = Vec::with_capacity(group_ops.len());
        let mut used = BTreeSet::new();
        for name in preferred_order {
            if let Some(pos) = group_ops.iter().position(|op| op.name == name.as_str())
                && used.insert(group_ops[pos].name)
            {
                ordered.push(group_ops[pos]);
            }
        }
        for op in group_ops.drain(..) {
            if used.insert(op.name) {
                ordered.push(op);
            }
        }
        out.push_str(&ref_group_heading(*group, ordered.len()));
        out.push('\n');
        out.push_str("| `op` | Description | Key Options |\n");
        out.push_str("|---|---|---|\n");
        for op in ordered {
            out.push_str(&format!(
                "| `{}` | {} | {} |\n",
                op.name, op.ref_description, op.ref_key_options
            ));
        }
        if gi + 1 < groups.len() {
            out.push('\n');
        }
    }
    out.pop(); // drop trailing '\n' to match section slice before "\n\n---\n"
    out
}

fn check_reference_md(repo_root: &Path) -> R<()> {
    let path = repo_root.join("docs/REFERENCE.md");
    let raw = read_text(&path)?;
    let lf = normalize_lf(&raw);
    let (start, end) = find_ref_ops_section(&lf)?;
    let actual = &lf[start..end];
    let order = extract_existing_ref_order(actual);
    let expected = render_ref_ops_section(&order);
    if actual != expected {
        return fail(&first_line_diff("docs/REFERENCE.md", &expected, actual));
    }
    Ok(())
}

fn sync_reference_md(repo_root: &Path) -> R<()> {
    let path = repo_root.join("docs/REFERENCE.md");
    let raw = read_text(&path)?;
    let eol = detect_eol(&raw);
    let lf = normalize_lf(&raw);
    let (start, end) = find_ref_ops_section(&lf)?;
    let order = extract_existing_ref_order(&lf[start..end]);
    let expected = render_ref_ops_section(&order);
    let mut new_lf = String::with_capacity(lf.len());
    new_lf.push_str(&lf[..start]);
    new_lf.push_str(&expected);
    new_lf.push_str(&lf[end..]);
    write_if_changed(&path, &raw, &new_lf, eol)
}

// ---------------------------------------------------------------------------
// 4. docs/ARCHITECTURE.md
// ---------------------------------------------------------------------------

fn render_arch_domain_table() -> String {
    let mut out = String::new();
    out.push_str(ARCH_TABLE_BEGIN);
    out.push('\n');
    out.push_str("| Domain | Ops | Operations |\n");
    out.push_str("|---|---|---|\n");
    for dom in DOMAINS {
        let ops: Vec<String> = OPS
            .iter()
            .filter(|op| op.domain_id.as_str() == dom.id)
            .map(|op| format!("`{}`", op.name))
            .collect();
        out.push_str(&format!(
            "| `{}` | {} | {} |\n",
            dom.id,
            ops.len(),
            ops.join(", ")
        ));
    }
    out.push_str(ARCH_TABLE_END);
    out
}

fn find_arch_table_range(lf: &str) -> R<(usize, usize)> {
    let Some(start) = lf.find(ARCH_TABLE_BEGIN) else {
        return fail(&format!(
            "docs/ARCHITECTURE.md: missing '{ARCH_TABLE_BEGIN}' marker"
        ));
    };
    let Some(end_rel) = lf[start..].find(ARCH_TABLE_END) else {
        return fail(&format!(
            "docs/ARCHITECTURE.md: missing '{ARCH_TABLE_END}' marker"
        ));
    };
    Ok((start, start + end_rel + ARCH_TABLE_END.len()))
}

fn replace_digits_before(line: &str, suffix: &str, replacement: usize) -> String {
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    while let Some(rel) = line[i..].find(suffix) {
        let suffix_pos = i + rel;
        let mut num_start = suffix_pos;
        while num_start > i && line.as_bytes()[num_start - 1].is_ascii_digit() {
            num_start -= 1;
        }
        if num_start < suffix_pos {
            out.push_str(&line[i..num_start]);
            out.push_str(&replacement.to_string());
            out.push_str(suffix);
        } else {
            out.push_str(&line[i..suffix_pos + suffix.len()]);
        }
        i = suffix_pos + suffix.len();
    }
    out.push_str(&line[i..]);
    out
}

fn replace_group_sum(line: &str, replacement: &str) -> String {
    let bytes = line.as_bytes();
    let mut out = String::with_capacity(line.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let start = i;
            let mut groups = 0usize;
            let mut valid = true;
            loop {
                let d_start = i;
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                }
                if i == d_start {
                    valid = false;
                    break;
                }
                groups += 1;
                if i < bytes.len() && bytes[i] == b'+' {
                    i += 1;
                } else {
                    break;
                }
            }
            if valid && groups == 4 {
                out.push_str(replacement);
            } else {
                out.push_str(&line[start..i]);
            }
        } else {
            let ch = line[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

fn check_architecture_md(repo_root: &Path) -> R<()> {
    let path = repo_root.join("docs/ARCHITECTURE.md");
    let raw = read_text(&path)?;
    let lf = normalize_lf(&raw);

    let n = OPS.len();
    let d = DOMAINS.len();
    let [a, b, c, gd] = ref_group_counts();
    let grouped = format!("{a}+{b}+{c}+{gd}");

    let mut errs = Vec::new();

    if let Some(en_line) = lf.split('\n').find(|l| l.contains("(REFERENCE.md)")) {
        for needle in [format!("{n}-op"), format!("{d}-domain"), grouped.clone()] {
            if !en_line.contains(&needle) {
                errs.push(format!(
                    "docs/ARCHITECTURE.md: REFERENCE.md row missing '{needle}': {en_line}"
                ));
            }
        }
    } else {
        errs.push("docs/ARCHITECTURE.md: missing REFERENCE.md row in Documentation Map".to_owned());
    }

    if let Some(ko_line) = lf.split('\n').find(|l| l.contains("(REFERENCE.ko.md)")) {
        for needle in [
            format!("{n}개 op"),
            format!("{d}개 도메인"),
            grouped.clone(),
        ] {
            if !ko_line.contains(&needle) {
                errs.push(format!(
                    "docs/ARCHITECTURE.md: REFERENCE.ko.md row missing '{needle}': {ko_line}"
                ));
            }
        }
    } else {
        errs.push(
            "docs/ARCHITECTURE.md: missing REFERENCE.ko.md row in Documentation Map".to_owned(),
        );
    }

    match find_arch_table_range(&lf) {
        Ok((start, end)) => {
            let actual = &lf[start..end];
            let expected = render_arch_domain_table();
            if actual != expected {
                errs.push(first_line_diff("docs/ARCHITECTURE.md", &expected, actual));
            }
        }
        Err(e) => errs.push(e.to_string()),
    }

    if errs.is_empty() {
        Ok(())
    } else {
        fail(&errs.join("\n"))
    }
}

fn sync_architecture_md(repo_root: &Path) -> R<()> {
    let path = repo_root.join("docs/ARCHITECTURE.md");
    let raw = read_text(&path)?;
    let eol = detect_eol(&raw);
    let lf = normalize_lf(&raw);

    let n = OPS.len();
    let d = DOMAINS.len();
    let [a, b, c, gd] = ref_group_counts();
    let grouped = format!("{a}+{b}+{c}+{gd}");

    let mut lines: Vec<String> = lf.split('\n').map(str::to_owned).collect();
    for line in &mut lines {
        if line.contains("(REFERENCE.md)") {
            let s = replace_digits_before(line, "-op", n);
            let s = replace_digits_before(&s, "-domain", d);
            *line = replace_group_sum(&s, &grouped);
        } else if line.contains("(REFERENCE.ko.md)") {
            let s = replace_digits_before(line, "개 op", n);
            let s = replace_digits_before(&s, "개 도메인", d);
            *line = replace_group_sum(&s, &grouped);
        }
    }
    let updated_counts = lines.join("\n");

    let (start, end) = find_arch_table_range(&updated_counts)?;
    let expected = render_arch_domain_table();
    let mut new_lf = String::with_capacity(updated_counts.len());
    new_lf.push_str(&updated_counts[..start]);
    new_lf.push_str(&expected);
    new_lf.push_str(&updated_counts[end..]);
    write_if_changed(&path, &raw, &new_lf, eol)
}
