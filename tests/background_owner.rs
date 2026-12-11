//! Who draws the background: a render extension that paints it owns it, and nothing the core adds
//! on its own (a look_preset sky, fog, haze, the floor) covers it.
mod common;

use common::{
    TempDir,
    glb::{PbrMat, SceneGlbBuilder},
    png::decode_stored_png_rgb,
};
use formframe::{
    J, R,
    ext::{
        CpuRenderContext, ExtensionRegistry, FrameSample, GpuRenderPassState, PreparedRenderShot,
        RenderPassHook, RenderStage, RenderViewUniforms, with_test_registry,
    },
    gpu::gl::{GL_COLOR_ATTACHMENT0, GL_COLOR_ATTACHMENT1, GL_COLOR_BUFFER_BIT, GLuint, Gl},
    json::parse,
    model::Model,
};
use std::{any::Any, path::Path, sync::Arc};

/// Paints HDR blue radiance on every pixel and marks it with the "no surface" depth the Pro
/// cosmos CPU pass uses, like a starfield background.
struct SpacePass;
struct SpaceGpu;
impl GpuRenderPassState for SpaceGpu {
    fn stage(&self) -> RenderStage {
        RenderStage::PreOpaque
    }
    fn draw(&self, gl: &Gl, _: &RenderViewUniforms, _: Option<&dyn Any>, _: GLuint) {
        gl.draw_buffers(&[GL_COLOR_ATTACHMENT0]);
        gl.clear_color(0.4, 1.0, 24.0, 1.0);
        gl.clear(GL_COLOR_BUFFER_BIT);
        gl.draw_buffers(&[GL_COLOR_ATTACHMENT1]);
        gl.clear_color(0.0, 0.0, 0.0, 0.01);
        gl.clear(GL_COLOR_BUFFER_BIT);
    }
    fn destroy(&self, _: &Gl) {}
}
impl PreparedRenderShot for SpacePass {
    fn stage(&self) -> RenderStage {
        RenderStage::PreOpaque
    }
    fn create_gpu_state(&self, _: &Gl, _: &str) -> Result<Box<dyn GpuRenderPassState>, String> {
        Ok(Box::new(SpaceGpu))
    }
    fn prepare_frame(&self, _: &FrameSample<'_>) -> Box<dyn Any + Send + Sync> {
        Box::new(())
    }
    fn render_cpu(&self, _: &FrameSample<'_>, ctx: &mut CpuRenderContext<'_>) -> R<()> {
        ctx.rgb_linear.fill([0.4, 1.0, 24.0]);
        for z in ctx.depth.iter_mut().filter(|z| **z == 0.) {
            *z = f32::MIN_POSITIVE;
        }
        Ok(())
    }
}
struct SpaceHook;
impl RenderPassHook for SpaceHook {
    fn name(&self) -> &str {
        "mock_space"
    }
    fn shot_field(&self) -> &str {
        "space"
    }
    fn prepare_shot(&self, job: &J) -> R<Option<Box<dyn PreparedRenderShot>>> {
        Ok((job["space"] != J::Null).then(|| Box::new(SpacePass) as Box<dyn PreparedRenderShot>))
    }
}

fn write_box(dir: &Path) -> String {
    let mut b = SceneGlbBuilder::new();
    b.add_box(
        [0.0, 0.2, 0.0],
        [0.4, 0.4, 0.4],
        &PbrMat::new("grey", [0.6, 0.6, 0.6], 0.0, 0.8),
    );
    let p = dir.join("box.glb");
    std::fs::write(&p, b.build()).unwrap();
    p.to_string_lossy().replace('\\', "/")
}

/// Renders `extra` (JSON object members) on the CPU with the space hook registered; returns the
/// result, the metrics warnings and the corner pixel (background: the box sits in the middle).
fn shot(tag: &str, extra: &str) -> (J, Vec<String>, [u8; 3]) {
    let (result, warnings, px) = run(tag, extra);
    (result.unwrap(), warnings, px.unwrap())
}

fn run(tag: &str, extra: &str) -> (R<J>, Vec<String>, Option<[u8; 3]>) {
    run_renderer(tag, extra, "cpu")
}

fn run_renderer(tag: &str, extra: &str, renderer: &str) -> (R<J>, Vec<String>, Option<[u8; 3]>) {
    let tmp = TempDir::new(tag);
    let model = write_box(tmp.path());
    let out = tmp.path().join("shot.png");
    let job = parse(
        format!(
            r#"{{"op":"shot","model":"{model}","frame":0,"width":32,"height":24,"renderer":"{renderer}",
            "output":"{}","camera":{{"pos":[0,0.6,3],"target":[0,0.2,0],"fov_deg":40}},{extra}}}"#,
            out.to_string_lossy().replace('\\', "/")
        )
        .as_bytes(),
    )
    .unwrap();
    let mut reg = ExtensionRegistry::new();
    reg.register_render(SpaceHook);
    let (result, metrics) = with_test_registry(reg, || {
        formframe::system::begin(false);
        let r = formframe::shot::execute(&job, |p| Ok(Arc::new(Model::load(p)?)));
        (r, formframe::system::end())
    });
    let warnings = metrics["warnings"]
        .items()
        .unwrap()
        .iter()
        .map(|w| w.s().unwrap().to_owned())
        .collect();
    let corner = result.is_ok().then(|| decode_stored_png_rgb(&out).2[0]);
    (result, warnings, corner)
}

#[test]
fn gpu_extension_depth_is_not_hazed() {
    for (name, tone) in [
        ("bare", ""),
        ("implicit", r#", "exposure":1"#),
        ("explicit", r#", "tonemap":true"#),
        ("explicit_off", r#", "tonemap":false, "exposure":1"#),
    ] {
        let base = format!(r#""space":{{}}{tone},"floor":false"#);
        let (plain_result, _, plain) = run_renderer(
            &format!("bg_gpu_plain_{name}"),
            &format!(r#"{base},"atmosphere":false"#),
            "auto",
        );
        let plain_result = plain_result.unwrap();
        if plain_result["renderer"].s().unwrap() != "gpu" {
            eprintln!("GPU unavailable; extension background GPU case requires hardware");
            return;
        }
        let (result, warnings, covered) = run_renderer(
            &format!("bg_gpu_haze_{name}"),
            &format!(r#"{base},"atmosphere":{{"haze_density":0.04}}"#),
            "gpu",
        );
        assert_eq!(result.unwrap()["renderer"].s().unwrap(), "gpu");
        let (plain, covered) = (plain.unwrap(), covered.unwrap());
        eprintln!("GPU HDR background {name}: {plain:?} -> {covered:?}");
        assert_eq!(plain, covered, "{name}");
        assert!(
            warnings
                .iter()
                .any(|w| w.contains("atmosphere sky is not drawn"))
        );
    }
}

#[test]
fn cpu_hdr_extension_background_is_not_changed_by_atmosphere() {
    let base = r#""space":{},"exposure":1,"floor":false"#;
    let (_, _, plain) = shot("bg_hdr_plain", &format!(r#"{base},"atmosphere":false"#));
    let (_, _, covered) = shot(
        "bg_hdr_atmosphere",
        &format!(r#"{base},"atmosphere":{{"haze_density":0.04}}"#),
    );
    eprintln!("CPU HDR background: {plain:?} -> {covered:?}");
    assert_eq!(plain, covered);
}

#[test]
fn extension_background_is_not_covered_by_preset_sky_fog_or_haze() {
    // the same look without any of them: what the space pass painted, tonemapped
    let base = r#""space":{},"look_preset":"cine_epic_exterior","god_rays":false,"lens":false,
        "vignette":false,"grain":false,"bloom":false,"chromatic_aberration":0"#;
    let (_, _, plain) = shot("bg_plain", &format!(r#"{base},"atmosphere":false"#));
    // cine_epic_exterior fills in an atmosphere (with clouds) the job never asked for; fog and
    // aerial_fog are on and would reach any pixel with depth
    let (result, warnings, covered) = shot(
        "bg_preset_sky",
        &format!(r#"{base},"fog":{{"color":[200,200,200],"start":1,"end":4}},"aerial_fog":true"#),
    );
    assert_eq!(result["background_source"].s().unwrap(), "extension:space");
    let [r, g, b] = plain;
    assert!(b > 20 && b > r && b > g, "the space pass's blue: {plain:?}");
    assert!(
        plain.iter().zip(covered).all(|(&a, c)| a.abs_diff(c) <= 3),
        "sky, fog and haze must leave the background alone: {plain:?} vs {covered:?}"
    );
    assert!(
        warnings.iter().all(|w| !w.contains("not drawn")),
        "the preset sky is not the job's own: {warnings:?}"
    );
}

#[test]
fn fields_the_job_wrote_that_the_extension_hides_are_warned() {
    let (result, warnings, _) = shot(
        "bg_explicit",
        r#""space":{},"atmosphere":{"sun_elevation_deg":20},"background":[20,40,60],"floor":true"#,
    );
    assert_eq!(result["background_source"].s().unwrap(), "extension:space");
    for field in ["atmosphere sky", "background (color)", "floor"] {
        assert!(
            warnings
                .iter()
                .any(|w| w.starts_with(field) && w.contains("space draws the background")),
            "{field}: {warnings:?}"
        );
    }
    assert!(
        warnings
            .iter()
            .any(|w| w.contains("extensions may use the same sun direction"))
    );
}

#[test]
fn transparent_and_an_extension_background_is_an_error() {
    let (result, _, _) = run(
        "bg_transparent",
        r#""space":{},"exposure":1,"background":"transparent""#,
    );
    let err = result.unwrap_err().to_string();
    assert!(
        err.contains("transparent") && err.contains("space"),
        "{err}"
    );
}

#[test]
fn vacuum_with_an_extension_background_is_not_a_conflict() {
    let (result, warnings, _) = shot(
        "bg_vacuum",
        r#""space":{},"background":"vacuum","exposure":1"#,
    );
    assert_eq!(result["background_source"].s().unwrap(), "extension:space");
    assert!(
        warnings.iter().all(|w| !w.contains("not drawn")),
        "{warnings:?}"
    );
}

#[test]
fn without_an_extension_the_job_names_the_background() {
    let (result, _, _) = shot("bg_none", r#""exposure":1"#);
    assert_eq!(result["background_source"].s().unwrap(), "default");
    // the job's own background beats the atmosphere the preset filled in, silently
    let (result, warnings, _) = shot(
        "bg_own_color",
        r#""look_preset":"cine_epic_exterior","background":{"top":[10,10,30],"bottom":[40,40,60]}"#,
    );
    assert_eq!(
        result["background_source"].s().unwrap(),
        "background:gradient"
    );
    assert!(
        warnings.iter().all(|w| !w.contains("not drawn")),
        "{warnings:?}"
    );
    // the job's own sky beats the backdrop colour the preset filled in
    let (result, _, _) = shot(
        "bg_own_sky",
        r#""look_preset":"modeling_catchlight","atmosphere":{"sun_elevation_deg":20}"#,
    );
    assert_eq!(result["background_source"].s().unwrap(), "atmosphere");
    // both written: the background wins and the atmosphere sky is warned
    let (result, warnings, _) = shot(
        "bg_both",
        r#""background":[20,40,60],"atmosphere":{"sun_elevation_deg":20}"#,
    );
    assert_eq!(result["background_source"].s().unwrap(), "background:color");
    assert!(
        warnings
            .iter()
            .any(|w| w.starts_with("atmosphere sky is not drawn: background (color)")),
        "{warnings:?}"
    );
}

#[test]
fn a_legacy_cpu_film_says_it_does_not_draw_an_extension_pass() {
    let (_, warnings, _) = shot("bg_legacy", r#""space":{}"#);
    assert!(
        warnings
            .iter()
            .any(|w| w.starts_with("space is not drawn") && w.contains("HDR film")),
        "{warnings:?}"
    );
}
