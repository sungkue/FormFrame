//! Per-shot GL_TIME_ELAPSED queries. Never stall to read pending GPU results.
use super::*;
use crate::json::{J, num, obj};

/// Unread queries kept while a driver is slow to report; passes beyond it go untimed.
const MAX_PENDING: usize = 256;

struct Stat {
    pass: &'static str,
    n: u32,
    total_ns: u64,
    max_ns: u32,
}

#[derive(Default)]
pub(super) struct PassTimers {
    free: Vec<GLuint>,
    /// Ended queries awaiting a result, oldest first.
    pending: VecDeque<(GLuint, &'static str)>,
    /// The one running query: `GL_TIME_ELAPSED` queries cannot nest.
    active: Option<(GLuint, &'static str)>,
    /// First-seen order, which is frame order.
    stats: Vec<Stat>,
    untimed: u32,
}

impl PassTimers {
    /// Ends the running pass query, if any.
    pub(super) fn stop(&mut self, gl: &Gl) {
        if let Some(q) = self.active.take() {
            gl.end_query(GL_TIME_ELAPSED);
            self.pending.push_back(q);
        }
    }

    /// Switches timing to `pass`, ending the previous one first.
    pub(super) fn start(&mut self, gl: &Gl, pass: &'static str) {
        self.stop(gl);
        if self.pending.len() >= MAX_PENDING {
            self.untimed += 1;
            return;
        }
        let q = self.free.pop().unwrap_or_else(|| gl.gen_query());
        gl.begin_query(GL_TIME_ELAPSED, q);
        self.active = Some((q, pass));
    }

    /// Folds in every result the driver already has; never waits.
    pub(super) fn poll(&mut self, gl: &Gl) {
        while let Some(&(q, pass)) = self.pending.front() {
            let Some(ns) = gl.query_result_if_ready(q) else {
                break;
            };
            self.pending.pop_front();
            self.free.push(q);
            self.record(pass, ns);
        }
    }

    fn record(&mut self, pass: &'static str, ns: u32) {
        let i = self
            .stats
            .iter()
            .position(|s| s.pass == pass)
            .unwrap_or_else(|| {
                self.stats.push(Stat {
                    pass,
                    n: 0,
                    total_ns: 0,
                    max_ns: 0,
                });
                self.stats.len() - 1
            });
        let s = &mut self.stats[i];
        s.n += 1;
        s.total_ns += u64::from(ns);
        s.max_ns = s.max_ns.max(ns);
    }

    pub(super) fn summary(&self) -> J {
        let mut passes = obj([]);
        for s in &self.stats {
            passes[s.pass] = obj([
                ("samples", num(s.n as usize)),
                ("mean_ms", J::Num(s.total_ns as f64 / f64::from(s.n) / 1e6)),
                ("max_ms", J::Num(f64::from(s.max_ns) / 1e6)),
            ]);
        }
        obj([
            ("passes", passes),
            ("unread", num(self.pending.len())),
            ("skipped", num(self.untimed as usize)),
        ])
    }

    pub(super) fn destroy(mut self, gl: &Gl) {
        self.stop(gl);
        for q in self
            .free
            .into_iter()
            .chain(self.pending.into_iter().map(|p| p.0))
        {
            gl.delete_query(q);
        }
    }
}

#[test]
fn summary_measures_each_pass_independently() {
    let mut t = PassTimers::default();
    t.record("sky", 2_000_000);
    t.record("sky", 4_000_000);
    t.record("post", 1_000_000);
    let report = t.summary();
    assert_eq!(report["passes"]["sky"]["mean_ms"], J::Num(3.0));
    assert_eq!(report["passes"]["sky"]["max_ms"], J::Num(4.0));
    assert_eq!(report["passes"]["post"]["samples"], num(1));
}
