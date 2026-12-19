use crate::json::{J, arr, num, nums, obj, st};

pub(crate) fn is_gate(j: &J) -> bool {
    j["output_mode"]
        .s()
        .ok()
        .is_some_and(|s| s.eq_ignore_ascii_case("gate"))
}

pub(crate) fn max_issues(j: &J) -> usize {
    j["max_issues"].opt_u(8).unwrap_or(8)
}

pub(crate) fn round1(v: f64) -> f64 {
    if !v.is_finite() {
        return 0.0;
    }
    let r = (v * 10.0).round() / 10.0;
    if r == 0.0 { 0.0 } else { r }
}

/// Unit of a measurement, read from the suffix its name carries (`foot_slide_cm` -> cm).
fn unit_of(metric: &str) -> Option<&'static str> {
    // the kinetics detections (score_report::kinetic_peaks) carry no unit suffix
    match metric {
        "fall" | "popping" => return Some("deg"),
        "floating" | "com_drift" => return Some("cm"),
        _ => {}
    }
    [
        ("_m_s2", "m/s2"),
        ("_pct", "%"),
        ("_deg", "deg"),
        ("_cm", "cm"),
        ("_mm", "mm"),
        ("_px", "px"),
        ("_ms", "ms"),
        ("_s", "s"),
        ("_m", "m"),
        ("_f", "frames"),
        ("_frames", "frames"),
    ]
    .into_iter()
    .find(|(suffix, _)| metric.ends_with(suffix))
    .map(|(_, unit)| unit)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Verdict {
    Pass,
    Warn,
    Fail,
}

impl Verdict {
    /// `pass`/`ok`, `warn`/`warning`, `fail`/`error` in any case. Any other status (unmeasured,
    /// unrated, inconclusive, done) is no verdict.
    fn of_status(status: &str) -> Option<Self> {
        match status.to_ascii_lowercase().as_str() {
            "pass" | "ok" => Some(Self::Pass),
            "warn" | "warning" => Some(Self::Warn),
            "fail" | "error" => Some(Self::Fail),
            _ => None,
        }
    }
}

/// The judgment a result carries: its `status`, else its `passed`; `None` when it has neither.
pub(crate) fn verdict_of(result: &J) -> Option<Verdict> {
    result["status"]
        .s()
        .ok()
        .and_then(Verdict::of_status)
        .or(match result["passed"] {
            J::Bool(true) => Some(Verdict::Pass),
            J::Bool(false) => Some(Verdict::Fail),
            _ => None,
        })
}

pub(crate) fn round1_pos(p: [f64; 3]) -> [f64; 3] {
    [round1(p[0]), round1(p[1]), round1(p[2])]
}

pub(crate) fn merge_frames(frames: &[usize]) -> String {
    if frames.is_empty() {
        return String::new();
    }
    let mut sorted = frames.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    let mut parts = Vec::new();
    let mut start = sorted[0];
    let mut prev = sorted[0];
    for &f in &sorted[1..] {
        if f == prev + 1 {
            prev = f;
        } else {
            parts.push(if start == prev {
                start.to_string()
            } else {
                format!("{start}-{prev}")
            });
            start = f;
            prev = f;
        }
    }
    parts.push(if start == prev {
        start.to_string()
    } else {
        format!("{start}-{prev}")
    });
    parts.join(",")
}

/// Short stable issue code for gate consumers; unknown metrics fall back to upper-case.
pub(crate) fn issue_code(metric: &str) -> String {
    match metric {
        "bone_length_change_pct" => "BONE_STRETCH",
        "fall" => "FALL",
        "foot_slide_cm" => "FOOT_SLIDE",
        "jitter_m_s2" => "JITTER",
        "floor_penetration_cm" => "FLOOR_PEN",
        "apparel_penetration_cm" => "APPAREL_PEN",
        "mesh_penetration_cm" => "MESH_PEN",
        "joint_limit_excess_deg" => "JOINT_LIMIT",
        "grip_drift_cm" => "GRIP_DRIFT",
        "grip_penetration_cm" => "GRIP_PEN",
        "grip_angle_deg" => "GRIP_ANGLE",
        "com_drift" => "COM_DRIFT",
        "floating" => "FLOATING",
        "popping" => "POPPING",
        other => return other.to_ascii_uppercase(),
    }
    .to_string()
}

#[derive(Clone, Debug)]
pub struct GateIssue {
    pub metric: String,
    pub target: String,
    pub target_is_pair: bool,
    pub severity: f64,
    pub max_val: f64,
    pub peak_frame: usize,
    pub frames: Vec<usize>,
    pub focus_pos: Option<[f64; 3]>,
    pub crop: Option<String>,
    /// Compact non-destructive correction hint (e.g. `{"escape_vector_cm":[0,4,0]}`); never applied.
    /// A fix that is a job patch (dotted paths -> values, e.g. an extension's `{"camera.look_at": ..}`) is attached
    /// only after `override_merge::check_patch` accepts it on the job (or extension field) its paths start from.
    pub fix: Option<J>,
    /// The bound `max_val` was judged against, in the metric's unit; emitted as `threshold`.
    pub threshold: Option<f64>,
}

impl GateIssue {
    pub fn target(
        metric: impl Into<String>,
        target: impl Into<String>,
        severity: f64,
        max_val: f64,
        peak_frame: usize,
        frames: Vec<usize>,
        focus_pos: Option<[f64; 3]>,
    ) -> Self {
        Self {
            metric: metric.into(),
            target: target.into(),
            target_is_pair: false,
            severity,
            max_val,
            peak_frame,
            frames,
            focus_pos,
            crop: None,
            fix: None,
            threshold: None,
        }
    }

    pub fn with_threshold(mut self, threshold: f64) -> Self {
        self.threshold = Some(threshold);
        self
    }

    pub fn pair(
        metric: impl Into<String>,
        pair: impl Into<String>,
        severity: f64,
        max_val: f64,
        peak_frame: usize,
        frames: Vec<usize>,
        focus_pos: Option<[f64; 3]>,
    ) -> Self {
        Self {
            metric: metric.into(),
            target: pair.into(),
            target_is_pair: true,
            severity,
            max_val,
            peak_frame,
            frames,
            focus_pos,
            crop: None,
            fix: None,
            threshold: None,
        }
    }

    fn to_json(&self) -> J {
        let mut out = obj([]);
        out["code"] = st(&issue_code(&self.metric));
        // `metric` stays for batch/clip-edit consumers and Stage 2/3 callers.
        out["metric"] = st(&self.metric);
        if !self.target.is_empty() {
            let key = if self.target_is_pair {
                "pair"
            } else {
                "target"
            };
            out[key] = st(&self.target);
        }
        let merged = merge_frames(&self.frames);
        if !merged.is_empty() {
            out["frames"] = st(&merged);
        }
        out["peak_frame"] = num(self.peak_frame);
        // clip-edit's gate patches read this rounded value back (clip_edit.rs patch_reach)
        out["max_val"] = J::Num(round1(self.max_val));
        if let Some(unit) = unit_of(&self.metric) {
            out["unit"] = st(unit);
        }
        if let Some(threshold) = self.threshold.filter(|t| t.is_finite()) {
            out["threshold"] = J::Num(threshold);
        }
        if let Some(pos) = self.focus_pos {
            let r = round1_pos(pos);
            out["focus_pos"] = nums([r[0], r[1], r[2]]);
        }
        if let Some(crop) = &self.crop {
            out["crop"] = st(crop);
        }
        if let Some(fix) = &self.fix {
            out["fix"] = fix.clone();
        }
        out
    }
}

pub(crate) fn build_gate_report(
    status: &str,
    frames_checked: [usize; 2],
    mut issues: Vec<GateIssue>,
    max_issues_limit: usize,
) -> J {
    let norm_status = match Verdict::of_status(status) {
        Some(Verdict::Fail) => "FAIL",
        Some(Verdict::Warn) => "WARN",
        // no verdict (unmeasured, unrated) never lowers the report
        Some(Verdict::Pass) | None => "PASS",
    };
    let checked = arr(vec![num(frames_checked[0]), num(frames_checked[1])]);

    if norm_status == "PASS" && issues.is_empty() {
        return obj([("status", st("PASS")), ("frames_checked", checked)]);
    }

    issues.sort_by(|a, b| {
        b.severity
            .total_cmp(&a.severity)
            .then_with(|| b.max_val.abs().total_cmp(&a.max_val.abs()))
            .then_with(|| a.metric.cmp(&b.metric))
            .then_with(|| a.target.cmp(&b.target))
    });

    let mut report = obj([("status", st(norm_status)), ("frames_checked", checked)]);
    let mut rows = Vec::new();
    let mut remaining = crate::server::MAX_IPC_BYTES;
    for issue in issues.iter().take(max_issues_limit) {
        let row = issue.to_json();
        let Some(left) = remaining.checked_sub(row.dump().len() + 1) else {
            break;
        };
        remaining = left;
        rows.push(row);
    }
    if rows.len() < issues.len() {
        report["omitted_count"] = num(issues.len() - rows.len());
    }
    if !rows.is_empty() {
        report["failures"] = arr(rows);
    }
    report
}

/// Apply the CLI budget after metrics, path adjustments and platform warnings are known.
/// Keep internal gate rows intact for batch and clip-edit. Rows are worst-first, so
/// remove only whole rows from the end and add them to the existing omission count.
pub(crate) fn score_reply_text(response: &mut J) -> String {
    const LIMIT: usize = 1_800 - 1; // println! adds LF
    let mut text = response.reply_text();
    // A path resolved from the caller's working directory can itself exceed
    // the entire budget. Keep field/why and mark every abbreviated value.
    if text.len() > LIMIT
        && let Some(J::Arr(notes)) = response.get_mut("adjusted")
    {
        for note in notes {
            for key in ["got", "used"] {
                if let Some(value) = note.get_mut(key)
                    && let Ok(path) = value.s()
                    && path.len() > 256
                {
                    *value = st(&format!("<{} bytes omitted in gate mode>", path.len()));
                }
            }
        }
        text = response.reply_text();
    }
    while text.len() > LIMIT {
        let Some(J::Arr(rows)) = response["result"].get_mut("failures") else {
            break;
        };
        if rows.is_empty() {
            break;
        }
        let original = rows.len();
        let mut excess = text.len() - LIMIT;
        while excess > 0
            && let Some(row) = rows.pop()
        {
            excess = excess.saturating_sub(row.reply_text().len() + 1);
        }
        let removed = original - rows.len();
        let previous = response["result"]["omitted_count"].opt_u(0).unwrap_or(0);
        response["result"]["omitted_count"] = num(previous + removed);
        text = response.reply_text();
    }
    // Unbounded diagnostics can exceed the budget even with zero issue rows.
    // Retain the verdict and disclose the exact counts instead of silently
    // discarding adjustments or claiming that the job was warning-free.
    if text.len() > LIMIT {
        let adjusted = response["adjusted"].list().map_or(0, <[_]>::len);
        let warnings = response["metrics"]["warnings"].list().map_or(0, <[_]>::len);
        let notice = format!(
            "Gate budget omitted details (adjustments={adjusted}, warnings={warnings}). Run score without output_mode for details."
        );
        return obj([
            ("result", std::mem::take(&mut response["result"])),
            (
                "metrics",
                obj([
                    ("server_pid", response["metrics"]["server_pid"].clone()),
                    ("warnings", arr([st(&notice)])),
                ]),
            ),
        ])
        .reply_text();
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn score_budget_counts_the_envelope_and_whole_utf8_rows() {
        let rows =
            arr((0..12).map(|i| obj([("peak_frame", num(i)), ("target", st(&"한".repeat(80)))])));
        let mut reply = obj([
            (
                "result",
                obj([
                    ("status", st("FAIL")),
                    ("failures", rows),
                    ("omitted_count", num(4)),
                ]),
            ),
            (
                "metrics",
                obj([("warnings", arr([st(&"warning".repeat(60))]))]),
            ),
        ]);
        let text = score_reply_text(&mut reply);
        assert!(text.len() < 1_800);
        let result = &reply["result"];
        let kept = result["failures"].items().unwrap();
        assert!(!kept.is_empty());
        assert_eq!(kept[0]["peak_frame"], num(0));
        assert_eq!(result["omitted_count"], num(16 - kept.len()));
        assert_eq!(reply["metrics"]["warnings"].items().unwrap().len(), 1);
    }

    #[test]
    fn oversized_path_does_not_hide_adjustments_or_break_gate_budget() {
        let mut reply = obj([
            ("result", obj([("status", st("PASS"))])),
            (
                "adjusted",
                arr([obj([
                    ("field", st("model")),
                    ("why", st("resolved_from_cwd")),
                    ("got", st(&"./".repeat(1000))),
                ])]),
            ),
        ]);
        let text = score_reply_text(&mut reply);
        assert!(
            text.len() < 1_800
                && text.contains("resolved_from_cwd")
                && text.contains("2000 bytes omitted")
        );
        reply["metrics"] = obj([("warnings", arr([st(&"x".repeat(2000))]))]);
        let text = score_reply_text(&mut reply);
        assert!(
            text.len() < 1_800
                && text.contains("PASS")
                && text.contains("adjustments=1, warnings=1")
        );
    }

    #[test]
    fn merge_frames_collapses_runs_and_dedups() {
        assert_eq!(merge_frames(&[12, 13, 14, 15, 20]), "12-15,20");
        assert_eq!(merge_frames(&[5, 3, 4, 4, 1, 9, 10]), "1,3-5,9-10");
        assert_eq!(merge_frames(&[]), "");
    }

    #[test]
    fn gate_report_keeps_whole_rows_up_to_requested_count() {
        let pass = build_gate_report("pass", [0, 59], Vec::new(), 8);
        assert_eq!(pass["status"], st("PASS"));
        assert_eq!(pass["frames_checked"], arr(vec![num(0), num(59)]));
        assert!(pass["failures"] == J::Null);
        assert!(pass.dump().len() < 100);

        let mut many = Vec::new();
        for i in 0..40 {
            many.push(GateIssue::pair(
                "bone_length_change_pct",
                format!("mixamorig:Bone{i}->mixamorig:Child{i}"),
                100.0 - i as f64,
                12.345 + i as f64 * 0.1,
                12 + (i % 5),
                vec![12, 13, 14, 15, 20],
                Some([0.149, 1.26, -0.34]),
            ));
        }
        let target = "joint".repeat(60);
        let crop = "long-path/".repeat(20) + "crop.png";
        many[0].target = target.clone();
        many[0].crop = Some(crop.clone());
        many[0].frames = (0..2000).step_by(2).collect();
        let expected_frames = merge_frames(&many[0].frames);
        let fail = build_gate_report("fail", [0, 2000], many, 12);
        assert_eq!(fail["failures"].items().unwrap().len(), 12);
        assert_eq!(fail["status"], st("FAIL"));
        assert_eq!(fail["omitted_count"], num(28));
        let first = &fail["failures"].items().unwrap()[0];
        assert_eq!(first["pair"], st(&target));
        assert_eq!(first["crop"], st(&crop));
        assert_eq!(first["code"], st("BONE_STRETCH"));
        assert_eq!(first["metric"], st("bone_length_change_pct"));
        assert_eq!(first["frames"], st(&expected_frames));
        assert_eq!(first["max_val"], J::Num(12.3));
        assert_eq!(first["unit"], st("%"));
        assert_eq!(first["focus_pos"], nums([0.1, 1.3, -0.3]));
    }

    #[test]
    fn verdict_reads_status_then_passed_and_nothing_else() {
        let v = |s: &str| verdict_of(&crate::json::parse(s.as_bytes()).unwrap());
        assert_eq!(v(r#"{"status":"OK"}"#), Some(Verdict::Pass));
        assert_eq!(
            v(r#"{"status":"PASS","passed":false}"#),
            Some(Verdict::Pass)
        );
        assert_eq!(v(r#"{"status":"warn"}"#), Some(Verdict::Warn));
        assert_eq!(v(r#"{"passed":false}"#), Some(Verdict::Fail));
        assert_eq!(v(r#"{"status":"DONE","passed":true}"#), Some(Verdict::Pass));
        assert_eq!(v(r#"{"status":"unmeasured"}"#), None);
        assert_eq!(v(r#"{"ok":true,"node_count":3}"#), None);
        let unrated = build_gate_report("unrated", [0, 0], Vec::new(), 8);
        assert_eq!(unrated["status"], st("PASS"));
    }

    #[test]
    fn gate_rows_carry_value_unit_and_threshold() {
        let issue = GateIssue::target("foot_slide_cm", "foot.L", 2.0, 2.34, 3, vec![3], None)
            .with_threshold(0.02);
        let report = build_gate_report("warn", [0, 9], vec![issue], 8);
        let row = &report["failures"].items().unwrap()[0];
        assert_eq!(report["status"], st("WARN"));
        assert_eq!(row["max_val"], J::Num(2.3));
        assert_eq!(row["unit"], st("cm"));
        assert_eq!(row["threshold"], J::Num(0.02));
        let unjudged = GateIssue::target("fall", "root", 1.0, 1.0, 0, vec![0], None);
        let report = build_gate_report("fail", [0, 9], vec![unjudged], 8);
        let row = &report["failures"].items().unwrap()[0];
        // the unit is a fact of the metric; the bound is absent because nothing was judged
        assert_eq!((&row["unit"], &row["threshold"]), (&st("deg"), &J::Null));
    }
}
