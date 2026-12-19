//! Connect effects to the motion actually rendered, including held and ramped clocks.
use super::{J, R, V, World, num, nums, obj, st};
use std::{borrow::Cow, collections::BTreeMap};

#[derive(Default)]
struct Events(BTreeMap<(String, String), (usize, V)>);
impl Events {
    fn record(&mut self, code: &str, target: &str, frame: usize, focus: V) {
        let e = self
            .0
            .entry((code.into(), target.into()))
            .or_insert((frame, focus));
        if frame < e.0 {
            *e = (frame, focus);
        }
    }
    fn find(&self, names: &[&str]) -> Result<Option<(&str, &str, usize, V)>, ()> {
        for name in names {
            let (code, target) = name
                .split_once(':')
                .map_or((*name, None), |(a, b)| (a, Some(b)));
            let mut hits = self
                .0
                .iter()
                .filter(|((k, t), _)| k == code && target.is_none_or(|x| x == t));
            if let Some(((k, t), &(f, p))) = hits.next() {
                if hits.next().is_some() {
                    return Err(());
                }
                return Ok(Some((k, t, f, p)));
            }
        }
        Ok(None)
    }
}

pub(super) fn apply(job: &mut Cow<'_, J>, world: &World, fps: f64) -> R<Vec<J>> {
    let auto = job["physics_link"] == J::Bool(true);
    let mut rows = vec![];
    let mut events = Events::default();
    let mut loaded = false;
    for key in ["vfx_particles", "impact_frames", "shake"] {
        let shake = key == "shake";
        let particle = key == "vfx_particles";
        let single = shake && matches!(job[key], J::Obj(_));
        let n = if single { 1 } else { job[key].list()?.len() };
        for i in 0..n {
            let e = if single {
                &job[key]
            } else {
                &job[key].list()?[i]
            };
            let explicit = e["physics_event"].s().ok();
            if explicit.is_some_and(|code| code != "off") && e["mark"] != J::Null {
                return crate::fail(&format!(
                    "{key}[{i}]: mark fixes the timeline before physics_event is known. Remove mark to follow the physical event, or set physics_event to off."
                ));
            }
            if explicit == Some("off")
                || e["trigger"] != J::Null
                || e["attach"] != J::Null
                || e["mark"] != J::Null
                || matches!(e["spawn"]["shape"].s(), Ok("bones" | "mesh"))
            {
                continue;
            }
            let names: &[&str] = match e["kind"].s().unwrap_or("") {
                "ring" => &["WATER_SPLASH_IMPACT", "SHOCKWAVE_ARRIVAL"],
                "smoke" | "dust" | "sparks" | "impact_flash" | "shockwave_warp" | "" => &[
                    "VORONOI_SHATTER",
                    "RIGID_IMPACT",
                    "RAGDOLL_IMPACT",
                    "JOINT_BREAK",
                    "WATER_SPLASH_IMPACT",
                    "SHOCKWAVE_ARRIVAL",
                ],
                _ => &[],
            };
            if explicit.is_none()
                && (job["physics_link"] == J::Bool(false)
                    || names.is_empty()
                    || (!auto && (!particle || e["t0"] != J::Null || e["t1"] != J::Null))
                    || (shake && e["frame"] == J::Null))
            {
                continue;
            }
            if !loaded {
                for pass in world.physics.passes.values() {
                    pass.physics_events(&mut |k, t, f, p| events.record(k, t, f, p));
                }
                loaded = true;
            }
            let path = format!("{key}[{i}]");
            let hit =
                match events.find(explicit.as_ref().map(std::slice::from_ref).unwrap_or(names)) {
                    Err(()) => {
                        crate::system::input_warning(format!(
                            "{path}: ambiguous physics event, specify physics_event CODE:target"
                        ));
                        continue;
                    }
                    Ok(None) if explicit.is_none() && !auto => continue,
                    Ok(None) if explicit.is_none() && world.physics.passes.is_empty() => continue,
                    Ok(v) => v,
                };
            if hit.is_none() && world.physics.passes.is_empty() {
                crate::system::input_warning(format!(
                    "{path}.physics_event: no registered physics pass can emit this event. For direct.physics impacts use vfx_particles[].trigger.kind=on_impact."
                ));
            }
            let (code, target, frame, p) = hit.unwrap_or(("not_fired", "", 0, V::default()));
            let output = if hit.is_some() {
                crate::bind::output_of(&world.clock, frame as f64 / fps, true)?
            } else {
                (world.end as f64 + 2.) / fps
            };
            let t = if particle || shake {
                world.clock.world_at(output)
            } else {
                output
            };
            let start = e["t0"].opt_f(0.)?;
            let duration = (e["t1"].opt_f(start)? - start).max(0.);
            let group = &mut job.to_mut()[key];
            let e = if let J::Arr(a) = group {
                &mut a[i]
            } else {
                group
            };
            if shake {
                e["frame"] = num((t * fps).round() as usize);
            } else {
                e["t0"] = J::Num(t);
                if particle && e["t1"] != J::Null {
                    e["t1"] = J::Num(t + duration);
                }
                if e["pos"] == J::Null && (particle || e["kind"] == st("shockwave_warp")) {
                    e["pos"] = nums([p.0, p.1, p.2]);
                }
            }
            rows.push(obj([
                ("effect", st(&path)),
                ("event", st(code)),
                ("target", st(target)),
                (
                    "actor_frame",
                    if hit.is_some() { num(frame) } else { J::Null },
                ),
            ]));
        }
    }
    Ok(rows)
}
