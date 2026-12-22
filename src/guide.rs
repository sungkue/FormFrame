//! `formframe guide`: usage split by task, so an agent reads one topic instead of the whole manual.
use crate::{R, fail_heal};

const GUIDE: &str = include_str!("../docs/GUIDE.md");
const FOG: &str = include_str!("../docs/FLUID_25D.md");
const GENERATORS: &str = include_str!("../docs/GENERATORS.md");
const SURFACES: &str = include_str!("../docs/SURFACE_MATERIALS.md");
const RAIN: &str = include_str!("../docs/SURFACE_RAIN.md");

struct Topic {
    key: &'static str,
    /// When to read it, in the words a request would use.
    when: &'static str,
    doc: &'static str,
    /// Heading of the section to print, or empty for the whole document.
    heading: &'static str,
    /// Markdown link target that other topics use for this one.
    link: &'static str,
}

const fn topic(
    key: &'static str,
    when: &'static str,
    doc: &'static str,
    heading: &'static str,
    link: &'static str,
) -> Topic {
    Topic {
        key,
        when,
        doc,
        heading,
        link,
    }
}

#[rustfmt::skip]
const TOPICS: &[Topic] = &[
    topic("start", "first job and which command fits a goal", GUIDE, "## Start here", "#start-here"),
    topic("scene", "ground, sky, sun, mist, camera distance, caption on a shot", GUIDE, "## Compose a scene", "#compose-a-scene"),
    topic("measure", "compare framing before rendering, read what a picture contains", GUIDE, "## Measure before you render", "#measure-before-you-render"),
    topic("run", "job files, paths, dry runs, reports, parallel jobs, caching", GUIDE, "## Run a job", "#run-a-job"),
    topic("results", "errors, warnings, QA verdicts, fallbacks, fonts", GUIDE, "## Read results", "#read-results"),
    topic("fields", "find operations, field names, types, templates, presets", GUIDE, "## Find inputs", "#find-inputs"),
    topic("photoreal", "photoreal or path traced render, day or night", GUIDE, "### Fast path", "#fast-path"),
    topic("photoreal-setup", "photoreal runtime missing, broken or outdated", GUIDE, "### Missing or incompatible runtime", "#missing-or-incompatible-runtime"),
    topic("generators", "build trees, grass, rocks, cars, houses, streets", GENERATORS, "", "GENERATORS.md"),
    topic("trees", "natural tree and grass variety, forests, meadows", GUIDE, "## Trees and ground cover", "#trees-and-ground-cover"),
    topic("environment", "Korean buildings, terrain, scattered instances, weathering", GUIDE, "## Optional Core environment tools", "#optional-core-environment-tools"),
    topic("layout", "rule based layout of terrain, forests, clouds, streets", GUIDE, "## Native layout rules in free Core", "#native-layout-rules-in-free-core"),
    topic("surfaces", "wood, bark, rock and other photo textures in scripts", SURFACES, "", "SURFACE_MATERIALS.md"),
    topic("rain", "wet surfaces, runoff, shelter", RAIN, "", "SURFACE_RAIN.md"),
    topic("fog", "mist, dry ice, smoke stirred by an actor", GUIDE, "## Moving fog and smoke", "#moving-fog-and-smoke"),
    topic("fog-solver", "fog solver internals, memory, GPU fallback", FOG, "", "FLUID_25D.md"),
    topic("physics", "falling, colliding, stacked bodies and impact particles", GUIDE, "## Check physical motion", "#check-physical-motion"),
    topic("blanket", "blanket, towel or tablecloth over a body or furniture", GUIDE, "## Blankets and loose sheets", "#blankets-and-loose-sheets"),
    topic("cuts", "camera moves and cuts over one performance", GUIDE, "## Continuous acting & multi-camera cuts", "#continuous-acting--multi-camera-cuts"),
    topic("contacts", "hands, wrists, lip sync, body against set collisions", GUIDE, "## Contact scope, hand preservation & external set penetration QA", "#contact-scope-hand-preservation--external-set-penetration-qa"),
    topic("motion-qa", "foot support, tight spaces, cloth, pose jumps, render gates", GUIDE, "## Narrow-space IK/support, baked cloth continuity & QA provenance", "#narrow-space-iksupport-baked-cloth-continuity--qa-provenance"),
    topic("sound", "sound effects, joining videos, captions", GUIDE, "## Sound and editing", "#sound-and-editing"),
];

/// The section under `heading`, up to the next heading of the same or a higher level.
fn section<'a>(doc: &'a str, heading: &str) -> Option<&'a str> {
    if heading.is_empty() {
        return Some(doc);
    }
    let level = heading.bytes().take_while(|b| *b == b'#').count();
    let (mut at, mut start, mut fenced) = (0, None, false);
    for line in doc.split_inclusive('\n') {
        let text = line.trim_end();
        fenced ^= text.starts_with("```");
        let hashes = text.bytes().take_while(|b| *b == b'#').count();
        match start {
            None if text == heading => start = Some(at),
            Some(from) if !fenced && (1..=level).contains(&hashes) => return Some(&doc[from..at]),
            _ => {}
        }
        at += line.len();
    }
    start.map(|from| &doc[from..])
}

/// One topic as printed. The files are not beside the binary, so links to other topics become commands
/// and links to the rest of the repository become web addresses.
fn body(topic: &Topic) -> String {
    let mut text = section(topic.doc, topic.heading)
        .unwrap_or_default()
        .trim_end()
        .replace("\r\n", "\n");
    for t in TOPICS {
        let to = format!(": formframe guide {}]", t.key);
        text = text.replace(&format!("]({})", t.link), &to);
        if t.link.starts_with('#') {
            text = text.replace(&format!("](GUIDE.md{})", t.link), &to);
        }
    }
    text = text
        .replace(
            "](../",
            concat!("](", env!("CARGO_PKG_REPOSITORY"), "/blob/main/"),
        )
        .replace(
            "](ARCHITECTURE.md",
            concat!(
                "](",
                env!("CARGO_PKG_REPOSITORY"),
                "/blob/main/docs/ARCHITECTURE.md"
            ),
        );
    text.push('\n');
    text
}

fn contents() -> String {
    let mut out = body(&TOPICS[0]);
    out.push_str("\n## Topics: run `formframe guide TOPIC`\n\n");
    for t in &TOPICS[1..] {
        out.push_str(&format!("- {}: {}\n", t.key, t.when));
    }
    out.push_str("- all: every section, long\n");
    out
}

pub(crate) fn render(args: &[String]) -> R<String> {
    let query = match args {
        [] => return Ok(contents()),
        [one] => one.to_lowercase(),
        _ => args.join(" ").to_lowercase(),
    };
    if query == "all" {
        return Ok(GUIDE.to_owned());
    }
    if let Some(t) = TOPICS.iter().find(|t| t.key == query) {
        return Ok(body(t));
    }
    let words: Vec<&str> = query
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() > 2)
        .collect();
    let mut close: Vec<&str> = TOPICS
        .iter()
        .filter(|t| {
            words
                .iter()
                .any(|w| t.when.contains(w) || t.key.contains(w))
        })
        .map(|t| t.key)
        .collect();
    if close.is_empty() {
        close = crate::discovery::suggest(&query, TOPICS.iter().map(|t| t.key));
    }
    let keys: Vec<&str> = TOPICS.iter().map(|t| t.key).collect();
    let hint = if close.is_empty() {
        format!(
            "run `formframe guide` for the topic list, or `formframe tool search {}` for job fields",
            if words.is_empty() {
                "WORDS".to_owned()
            } else {
                words.join(" ")
            }
        )
    } else {
        let next: Vec<String> = close
            .iter()
            .take(3)
            .map(|k| format!("`formframe guide {k}`"))
            .collect();
        format!("run {}", next.join(" or "))
    };
    fail_heal(
        format!(
            "guide: unknown topic '{query}'; topics: {}, all",
            keys.join(", ")
        ),
        close.first().map(|k| (*k).to_owned()),
        hint,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| (*w).to_owned()).collect()
    }

    #[test]
    fn every_section_has_one_topic_and_stays_small() {
        for t in TOPICS {
            assert!(
                section(t.doc, t.heading).is_some(),
                "{}: no '{}'",
                t.key,
                t.heading
            );
            let text = render(&args(&[t.key])).unwrap();
            assert!(
                text.len() < 8_000,
                "{} is {} bytes: split it",
                t.key,
                text.len()
            );
            assert!(
                text.split("](").skip(1).all(|l| l.starts_with("https://")),
                "{}: dead link",
                t.key
            );
        }
        for heading in GUIDE.lines().filter(|l| l.starts_with("## ")) {
            let covered = TOPICS.iter().any(|t| {
                t.heading == heading
                    || t.heading.starts_with("###")
                        && section(GUIDE, heading).is_some_and(|s| s.contains(t.heading))
            });
            assert!(covered, "no guide topic prints '{heading}'");
        }
        assert_eq!(render(&args(&["all"])).unwrap(), GUIDE);
        for style in crate::modeler::korean::STYLES {
            assert!(
                GENERATORS.contains(&format!("`{style}`")),
                "generators topic lacks {style}"
            );
        }
    }

    #[test]
    fn first_screen_is_short_and_lists_every_topic() {
        let text = contents();
        assert!(text.len() <= 4_800, "first screen is {} bytes", text.len());
        for t in &TOPICS[1..] {
            assert!(text.contains(&format!("\n- {}: ", t.key)), "{}", t.key);
        }
    }

    #[test]
    fn a_wrong_topic_names_the_next_command() {
        for (query, next) in [
            ("smoke", "`formframe guide fog`"),
            ("forest", "`formframe guide trees`"),
            ("wet", "`formframe guide rain`"),
            ("photorel", "`formframe guide photoreal`"),
        ] {
            let e = render(&args(&[query])).unwrap_err();
            let hint = &e.downcast_ref::<crate::HintError>().unwrap().hint;
            assert!(hint.contains(next), "{query}: {hint}");
        }
    }
}
