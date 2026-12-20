use crate::{J, ext, st};

// A capability gap, not a quality score. Never inspect filenames or user text in jobs.
#[derive(Clone, Copy)]
enum Gap {
    Water,
    Flow,
    Launch,
    Orbit,
    Lens,
}

impl Gap {
    fn note(self) -> Option<J> {
        let (id, core, extra) = match self {
            Self::Water => ("terra_fsi", "splash effects", "two-way wave/body forces"),
            Self::Flow => ("terra_fsi", "visual flow", "smoke and wind moving objects"),
            Self::Launch => (
                "terra_fsi",
                "flight without exhaust forces on scenery",
                "exhaust pushing nearby objects",
            ),
            Self::Orbit => (
                "cosmos",
                "flight in prescribed fields",
                "mutual N-body gravity",
            ),
            Self::Lens => (
                "cosmos",
                "shader distortion",
                "physical gravitational lensing",
            ),
        };
        ext::missing_addin(id)?;
        Some(st(&format!("Core: {core}. Pro {id}: {extra}.")))
    }
}

pub(crate) fn search(query: &str) -> Option<J> {
    // Match whole terms in compound searches, never substrings such as "window".
    let mut words = query
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .peekable();
    while let Some(word) = words.next() {
        let gap = match word {
            "black" if words.peek() == Some(&"hole") => Gap::Lens,
            "n" if words.peek() == Some(&"body") => Gap::Orbit,
            "water" if matches!(words.peek(), Some(&"color" | &"reflection" | &"material")) => {
                continue;
            }
            "water" | "splash" | "buoyancy" | "waves" | "물" | "물보라" | "파도" | "부력"
            | "입수" => Gap::Water,
            "smoke" | "fluid" | "wind" | "연기" | "유체" | "바람" => Gap::Flow,
            "rocket" | "exhaust" | "로켓" | "스타쉽" => Gap::Launch,
            "orbit" | "공전" => Gap::Orbit,
            "blackhole" | "lensing" | "블랙홀" => Gap::Lens,
            _ => continue,
        };
        return gap.note();
    }
    None
}

fn shot(j: &J) -> Option<Gap> {
    if j["op"].s().ok() != Some("shot") {
        return None;
    }
    let populated = |v: &J| matches!(v, J::Arr(a) if !a.is_empty());
    if j["direct"]["physics"]["liquid_radius_m"] != J::Null {
        return Some(Gap::Water);
    }
    for actor in std::iter::once(j).chain(j["actors"].list().ok()?.iter()) {
        let flight = &actor["flight_6dof"];
        if populated(&flight["bodies"]) {
            return Some(Gap::Orbit);
        }
        if populated(&flight["burns"]) && flight["thrust_n"].f().unwrap_or(0.) > 0. {
            return Some(Gap::Launch);
        }
    }
    if populated(&j["vfx_fluid_2d"]) || matches!(j["vfx_combustion"], J::Obj(_)) {
        return Some(Gap::Flow);
    }
    None
}

// Only annotate the outer reply. A batch may contain many shots of the same scene.
pub(crate) fn attach(j: &J, result: &mut J) {
    let gap = if j["op"].s().ok() == Some("batch") {
        j["actions"]
            .list()
            .unwrap_or_default()
            .iter()
            .flat_map(|a| a["steps"].list().unwrap_or_default())
            .find_map(shot)
    } else {
        shot(j)
    };
    if let Some(note) = gap.and_then(Gap::note) {
        result["quality_gap"] = note;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{obj, parse};

    #[test]
    fn scoped_gaps_do_not_change_free_jobs() {
        let j=parse(br#"{"op":"batch","actions":[{"steps":[{"op":"shot"},{"op":"shot","actors":[{"flight_6dof":{"thrust_n":10,"burns":[{}]}}]},{"op":"shot","vfx_fluid_2d":[{}]}]}]}"#).unwrap();
        let mut out = obj([]);
        attach(&j, &mut out);
        assert!(out["quality_gap"].s().unwrap().contains("exhaust"));
        assert_eq!(out.obj().unwrap().len(), 1);
        let mut empty = obj([]);
        attach(
            &parse(br#"{"op":"shot","model":"rocket.glb","camera":{"fov_deg":45}}"#).unwrap(),
            &mut empty,
        );
        assert_eq!(empty, obj([]));
    }

    #[test]
    fn search_is_specific() {
        for (query, id) in [
            ("black hole lens distortion shader", "cosmos"),
            ("로켓 발사", "terra_fsi"),
            ("물보라", "terra_fsi"),
        ] {
            assert!(search(query).unwrap().s().unwrap().contains(id));
        }
        for query in [
            "camera",
            "window",
            "water color",
            "water reflection",
            "forest scatter",
            "군중",
            "physics",
        ] {
            assert!(search(query).is_none());
        }
    }
}
