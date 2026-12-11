//! W4 vfx: the effect numbers of a shot reply are self-describing and measured: one summary row per
//! emitter, a per-frame cover row for all effects together (GPU), no request echoes, no unmeasured probe 0.
mod common;

use common::{TempDir, json::Val, json::parse_json, run_cli};
use std::path::Path;

fn p(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

const HERO: &str = "D:/utill/fieldtest/assets/hero.glb";

/// The field-test model is not in the repository: on a machine without it these tests do not run.
fn hero_missing() -> bool {
    let missing = !Path::new(HERO).exists();
    if missing {
        eprintln!("skipped: {HERO} is not on this machine");
    }
    missing
}

fn result(job: &str) -> Val {
    let out = run_cli(&["submit", "--standalone", "--json", "-"], Some(job), None);
    let reply = parse_json(&String::from_utf8_lossy(&out.stdout));
    assert!(out.status.success(), "{job}\n{reply:?}");
    reply.get("result").clone()
}

/// A 20-frame shot of the hero with an additive ring in front of it from 0.3 s and sparks from 0.
fn shot(dir: &Path, renderer: &str, extra: &str) -> Val {
    let out = dir.join(format!("{renderer}.mp4"));
    result(&format!(
        r#"{{"op":"shot","model":"{HERO}","clip":"idle","auto":true,"width":320,"height":180,"fps":30,"start_frame":0,"end_frame":20,"renderer":"{renderer}","output":"{}"{extra},
"vfx_particles":[
{{"kind":"ring","blend":"add","intensity":3,"pos":[0,0.9,0.6],"size":[0.2,1.2],"life_s":2,"t0":0.3}},
{{"kind":"sparks","pos":[0,1,0.4],"count":20,"life_s":2,"t0":0,"gravity":0,"speed":0.5}}]}}"#,
        p(&out)
    ))
}

fn col<'a>(table: &'a Val, row: &'a Val, name: &str) -> &'a Val {
    let k = table
        .get("cols")
        .as_arr()
        .iter()
        .position(|c| c.as_str() == name)
        .unwrap_or_else(|| panic!("no column {name}: {table:?}"));
    &row.as_arr()[k]
}

#[test]
fn emitters_get_one_summary_row_each_named_by_request_path() {
    if hero_missing() {
        return;
    }
    let dir = TempDir::new("w4_vfx_rows");
    let res = shot(dir.path(), "cpu", "");
    let fr = res.get("frames_report");
    let em = fr.get("emitters");
    let rows = em.get("rows").as_arr();
    assert_eq!(rows.len(), 2, "one row per emitter, not per frame: {em:?}");
    assert!(
        em.get("note").as_str().contains("overlaps counted"),
        "{em:?}"
    );
    let frames: Vec<f64> = fr.get("f").as_arr().iter().map(Val::as_f64).collect();
    let ring = &rows[0];
    assert_eq!(col(em, ring, "path").as_str(), "vfx_particles[0]");
    // the ring is born at 0.3 s = frame 9: no row before that can see it
    let f0 = col(em, ring, "vis_f0").as_f64();
    assert!(f0 >= 9. && frames.contains(&f0), "{ring:?}");
    assert!(col(em, ring, "vis_f1").as_f64() >= f0);
    assert!(col(em, ring, "peak_frag_px").as_f64() > 0.);
    let share = col(em, ring, "peak_frag_share").as_f64();
    assert!(share > 0. && share < 1., "{ring:?}");
    // a 1.2 m ring in front of a ~1.7 m hero is a sizeable part of its height on screen
    let h = col(em, ring, "peak_h_subj").as_f64();
    assert!((0.2..3.).contains(&h), "{ring:?}");
    assert!(col(em, ring, "peak_h_px").as_f64() > 0.);
    assert_eq!(col(em, &rows[1], "path").as_str(), "vfx_particles[1]");

    // vfx_emitters: measured simulation facts, no request echo, box sides instead of a diagonal
    for r in res.get("vfx_emitters").as_arr() {
        assert_eq!(r.get("gravity"), &Val::Null, "{r:?}");
        assert_eq!(r.get("box_m").as_arr().len(), 3, "{r:?}");
        assert!(r.get("alive_frames").as_f64() > 0.);
    }
    // the CPU compositor has no frame cover: no cover numbers, not zeros
    assert_eq!(fr.get("fx"), &Val::Null, "{fr:?}");
}

#[test]
fn a_dry_run_keeps_only_geometric_emitter_columns() {
    if hero_missing() {
        return;
    }
    let dir = TempDir::new("w4_vfx_dry");
    let res = shot(
        dir.path(),
        "cpu",
        r#","dry_run":true,"frames_report":{"rows":4}"#,
    );
    let em = res.get("preview").get("frames_report").get("emitters");
    let cols: Vec<&str> = em.get("cols").as_arr().iter().map(Val::as_str).collect();
    assert!(
        cols.contains(&"peak_h_px") && !cols.contains(&"vis_f0"),
        "{cols:?}"
    );
}

#[test]
fn the_gpu_cover_row_measures_every_effect_together() {
    if hero_missing() {
        return;
    }
    let dir = TempDir::new("w4_vfx_cover");
    let res = shot(dir.path(), "auto", "");
    let fr = res.get("frames_report");
    if res.get("renderer").as_str() != "gpu" {
        assert_eq!(fr.get("fx"), &Val::Null);
        return;
    }
    let fx = fr.get("fx");
    assert!(fx.get("note").as_str().contains("cover_subj"), "{fx:?}");
    let frames: Vec<f64> = fr.get("f").as_arr().iter().map(Val::as_f64).collect();
    let rows = fx.get("rows").as_arr();
    assert_eq!(rows.len(), frames.len());
    for (f, r) in frames.iter().zip(rows) {
        let cover = col(fx, r, "cover").as_f64();
        assert!((0. ..=1.).contains(&cover), "{r:?}");
        if *f >= 9. {
            // the bright ring (and the sparks) cover part of the frame and part of the subject box
            assert!(cover > 0.001, "frame {f}: {r:?}");
            assert!(col(fx, r, "cover_subj").as_f64() > 0., "frame {f}: {r:?}");
            let rgb = col(fx, r, "rgb").as_arr();
            assert!(
                rgb.iter().all(|c| (0. ..=1.).contains(&c.as_f64())),
                "{r:?}"
            );
            assert!((0. ..=1.).contains(&col(fx, r, "clip").as_f64()));
            assert!(col(fx, r, "overdraw").as_f64() > 0., "sprites only: {r:?}");
        }
        if cover == 0. {
            // nothing covered: no colour, clip or overdraw to report
            assert_eq!(col(fx, r, "rgb"), &Val::Null, "{r:?}");
            assert_eq!(col(fx, r, "overdraw"), &Val::Null, "{r:?}");
        }
    }
}
