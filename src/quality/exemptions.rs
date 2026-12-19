use crate::{R, json::*};

/// Explicit QA exemption flags shared across `score` and `batch`.
///
/// Merge precedence (highest to lowest):
/// 1. Op-level request field (`score` / motion op)
/// 2. `batch` action-level field / `action.config`
/// 3. `job.config`
/// 4. `clip.qa` embedded metadata
///
/// When `batch` synthesizes a `score` sidecar step for a motion op,
/// [`QaExemptions::propagate_batch_score`] forwards `source_step`'s explicit
/// override when present, otherwise falling back to the enclosing `action`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct QaExemptions {
    pub allow_fall: bool,
    pub allow_penetration: bool,
    pub allow_bone_stretch: Vec<String>,
}

pub(crate) const KEYS: [&str; 3] = ["allow_fall", "allow_penetration", "allow_bone_stretch"];

impl QaExemptions {
    /// Resolve exemptions from the op-level request `job` and the already-merged `cfg`
    /// (`job.config` over `clip.qa`).
    pub(crate) fn resolve(job: &J, cfg: &J) -> R<Self> {
        let allow_fall = qa_flag(job, cfg, "allow_fall")?;
        let allow_penetration = qa_flag(job, cfg, "allow_penetration")?;
        let allow_bone_stretch = qa_opt(job, cfg, "allow_bone_stretch")
            .list()?
            .iter()
            .map(|v| v.s().map(str::to_owned))
            .collect::<R<Vec<_>>>()?;
        Ok(Self {
            allow_fall,
            allow_penetration,
            allow_bone_stretch,
        })
    }

    /// A segment `parent->child` is exempt when either endpoint is listed (or `"*"`).
    pub(crate) fn stretch_allowed(&self, name: &str) -> bool {
        self.allow_bone_stretch
            .iter()
            .any(|a| a == "*" || a.eq_ignore_ascii_case(name))
    }

    /// Forward exemption keys onto a synthesized `batch` `score` step.
    /// `source_step` overrides `action` when present (op > batch action).
    pub(crate) fn propagate_batch_score(action: &J, source_step: &J, score_step: &mut J) {
        for k in KEYS {
            if source_step[k] != J::Null {
                score_step[k] = source_step[k].clone();
            } else if action[k] != J::Null {
                score_step[k] = action[k].clone();
            }
        }
    }
}

/// Directorial overrides: op-level value wins over `config` (which itself overlays `clip.qa`).
fn qa_opt(j: &J, cfg: &J, k: &str) -> J {
    if j[k] != J::Null {
        j[k].clone()
    } else {
        cfg[k].clone()
    }
}

fn qa_flag(j: &J, cfg: &J, k: &str) -> R<bool> {
    match qa_opt(j, cfg, k) {
        J::Null => Ok(false),
        v => v.flag(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn merge_cfg(clip_qa: &J, job_cfg: &J) -> J {
        let mut cfg = if *clip_qa == J::Null {
            obj([])
        } else {
            clip_qa.clone()
        };
        if let J::Obj(overrides) = job_cfg {
            for (k, v) in overrides {
                cfg[k.as_str()] = v.clone();
            }
        }
        cfg
    }

    #[test]
    fn precedence_op_over_batch_action_over_config_over_clip_qa() {
        let clip_qa = obj([
            ("allow_fall", J::Bool(true)),
            ("allow_penetration", J::Bool(true)),
            ("allow_bone_stretch", arr([st("ClipBone")])),
        ]);
        // Layer 1: clip.qa alone.
        let cfg = merge_cfg(&clip_qa, &J::Null);
        let ex = QaExemptions::resolve(&obj([]), &cfg).unwrap();
        assert!(ex.allow_fall);
        assert!(ex.allow_penetration);
        assert!(ex.stretch_allowed("clipbone"));
        assert!(!ex.stretch_allowed("Other"));

        // Layer 2: job.config overrides clip.qa.
        let job_cfg = obj([
            ("allow_fall", J::Bool(false)),
            ("allow_penetration", J::Bool(false)),
            ("allow_bone_stretch", arr([st("CfgBone")])),
        ]);
        let cfg = merge_cfg(&clip_qa, &job_cfg);
        let ex = QaExemptions::resolve(&obj([]), &cfg).unwrap();
        assert!(!ex.allow_fall);
        assert!(!ex.allow_penetration);
        assert!(!ex.stretch_allowed("ClipBone"));
        assert!(ex.stretch_allowed("CfgBone"));

        // Layer 3: batch action propagates onto score step, and source op overrides action.
        let action = obj([
            ("allow_fall", J::Bool(true)),
            ("allow_penetration", J::Bool(true)),
            ("allow_bone_stretch", arr([st("ActionBone")])),
        ]);
        let source_step = obj([("allow_penetration", J::Bool(false))]);
        let mut score_step = obj([("config", cfg)]);
        QaExemptions::propagate_batch_score(&action, &source_step, &mut score_step);
        assert_eq!(score_step["allow_fall"], J::Bool(true));
        assert_eq!(score_step["allow_penetration"], J::Bool(false));
        assert_eq!(score_step["allow_bone_stretch"], arr([st("ActionBone")]));

        // Layer 4: op-level field on score overrides job.config (and clip.qa).
        let ex = QaExemptions::resolve(&score_step, &score_step["config"]).unwrap();
        assert!(ex.allow_fall);
        assert!(!ex.allow_penetration);
        assert!(ex.stretch_allowed("actionbone"));
        assert!(!ex.stretch_allowed("CfgBone"));

        // Wildcard stretch exemption.
        let wild = QaExemptions::resolve(&obj([("allow_bone_stretch", arr([st("*")]))]), &obj([]))
            .unwrap();
        assert!(wild.stretch_allowed("AnyBone"));
    }
}
