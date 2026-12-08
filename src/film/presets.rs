use crate::{R, fail, json::*};
use std::borrow::Cow;

pub fn apply_look_preset(j: &J) -> R<Cow<'_, J>> {
    if j["look_preset"] == J::Null {
        return Ok(Cow::Borrowed(j));
    }
    let preset = j["look_preset"].s()?;
    let mut out = j.clone();
    out["look_preset"] = J::Null;
    let set_default = |o: &mut J, k: &str, v: J| {
        if o[k] == J::Null {
            o[k] = v;
        }
    };
    let is_shot = out["op"].s().ok() == Some("shot");
    match preset {
        "studio_pbr" => {
            set_default(&mut out, "quality", st("high"));
            set_default(&mut out, "lighting", st("studio"));
            set_default(&mut out, "shading", st("smooth"));
            set_default(&mut out, "tonemap", J::Bool(true));
            set_default(&mut out, "tonemap_mode", st("aces"));
            set_default(&mut out, "shadows", J::Bool(true));
            set_default(&mut out, "contact_shadows", J::Bool(true));
            set_default(&mut out, "ssao", J::Bool(true));
            set_default(&mut out, "ao_strength", J::Num(1.0));
            set_default(&mut out, "exposure", J::Num(1.0));
            set_default(&mut out, "bloom", J::Bool(false));
            set_default(&mut out, "floor", J::Bool(true));
        }
        "cinematic_agx" => {
            set_default(&mut out, "quality", st("high"));
            set_default(&mut out, "lighting", st("dramatic"));
            set_default(&mut out, "shading", st("smooth"));
            set_default(&mut out, "tonemap", J::Bool(true));
            set_default(&mut out, "tonemap_mode", st("agx"));
            set_default(&mut out, "shadows", J::Bool(true));
            set_default(&mut out, "contact_shadows", J::Bool(true));
            set_default(&mut out, "ssao", J::Bool(true));
            set_default(&mut out, "ao_strength", J::Num(1.2));
            set_default(&mut out, "ssr", J::Num(0.55));
            set_default(&mut out, "ssgi", J::Num(0.45));
            set_default(&mut out, "exposure", J::Num(1.05));
            set_default(
                &mut out,
                "bloom",
                obj([
                    ("threshold", J::Num(1.1)),
                    ("intensity", J::Num(0.16)),
                    ("radius", num(6)),
                ]),
            );
            set_default(
                &mut out,
                "vignette",
                obj([
                    ("strength", J::Num(0.22)),
                    ("radius", J::Num(0.62)),
                    ("softness", J::Num(0.45)),
                ]),
            );
            set_default(&mut out, "floor", J::Bool(false));
        }
        "night_interior" => {
            set_default(&mut out, "quality", st("high"));
            set_default(&mut out, "lighting", st("dramatic"));
            set_default(&mut out, "shading", st("smooth"));
            set_default(&mut out, "tonemap", J::Bool(true));
            set_default(&mut out, "tonemap_mode", st("agx"));
            set_default(&mut out, "shadows", J::Bool(true));
            set_default(&mut out, "contact_shadows", J::Bool(true));
            set_default(&mut out, "ssao", J::Bool(true));
            set_default(&mut out, "ao_strength", J::Num(1.4));
            set_default(&mut out, "ssr", J::Num(0.65));
            set_default(&mut out, "ssgi", J::Num(0.5));
            set_default(&mut out, "exposure", J::Num(1.0));
            set_default(
                &mut out,
                "bloom",
                obj([
                    ("threshold", J::Num(1.0)),
                    ("intensity", J::Num(0.22)),
                    ("radius", num(8)),
                ]),
            );
            set_default(
                &mut out,
                "vignette",
                obj([
                    ("strength", J::Num(0.35)),
                    ("radius", J::Num(0.58)),
                    ("softness", J::Num(0.45)),
                ]),
            );
            set_default(
                &mut out,
                "grain",
                obj([("strength", J::Num(0.015)), ("size", J::Num(1.0))]),
            );
            set_default(&mut out, "floor", J::Bool(false));
            if is_shot {
                set_default(
                    &mut out,
                    "light_keys",
                    arr([obj([
                        ("frame", num(0)),
                        ("ambient", nums([0.06, 0.07, 0.09])),
                        ("key_intensity", J::Num(0.35)),
                    ])]),
                );
            }
        }
        "daylight_exterior" => {
            set_default(&mut out, "quality", st("high"));
            set_default(&mut out, "lighting", st("studio"));
            set_default(&mut out, "shading", st("smooth"));
            set_default(&mut out, "tonemap", J::Bool(true));
            set_default(&mut out, "tonemap_mode", st("agx"));
            set_default(&mut out, "shadows", J::Bool(true));
            set_default(&mut out, "contact_shadows", J::Bool(true));
            set_default(&mut out, "ssao", J::Bool(true));
            set_default(&mut out, "ao_strength", J::Num(0.9));
            set_default(&mut out, "ssgi", J::Num(0.35));
            set_default(&mut out, "exposure", J::Num(1.05));
            set_default(
                &mut out,
                "bloom",
                obj([
                    ("threshold", J::Num(1.4)),
                    ("intensity", J::Num(0.10)),
                    ("radius", num(5)),
                ]),
            );
            set_default(&mut out, "floor", J::Bool(false));
            if is_shot {
                set_default(
                    &mut out,
                    "light_keys",
                    arr([obj([
                        ("frame", num(0)),
                        ("key_color", nums([1.0, 0.97, 0.92])),
                        ("key_intensity", J::Num(1.8)),
                    ])]),
                );
            }
        }
        "clay_turntable" => {
            set_default(&mut out, "quality", st("balanced"));
            set_default(&mut out, "appearance", st("clay"));
            set_default(&mut out, "lighting", st("studio"));
            set_default(&mut out, "shading", st("smooth"));
            set_default(&mut out, "tonemap", J::Bool(true));
            set_default(&mut out, "tonemap_mode", st("aces"));
            set_default(&mut out, "shadows", J::Bool(true));
            set_default(&mut out, "ssao", J::Bool(true));
            set_default(&mut out, "ao_strength", J::Num(1.1));
            set_default(&mut out, "bloom", J::Bool(false));
            set_default(&mut out, "floor", J::Bool(true));
        }
        "preview_fast" => {
            set_default(&mut out, "quality", st("fast"));
            set_default(&mut out, "ssaa", num(1));
            set_default(&mut out, "shadows", J::Bool(false));
            set_default(&mut out, "ssao", J::Bool(false));
            set_default(&mut out, "ssr", J::Bool(false));
            set_default(&mut out, "ssgi", J::Bool(false));
            set_default(&mut out, "bloom", J::Bool(false));
            set_default(&mut out, "tonemap", J::Bool(true));
            set_default(&mut out, "tonemap_mode", st("aces"));
        }
        "ink_wash_drama" => {
            set_default(&mut out, "quality", st("high"));
            set_default(&mut out, "lighting", st("dramatic"));
            set_default(&mut out, "shading", st("smooth"));
            set_default(&mut out, "tonemap", J::Bool(true));
            set_default(&mut out, "tonemap_mode", st("agx"));
            set_default(&mut out, "shadows", J::Bool(true));
            set_default(&mut out, "contact_shadows", J::Bool(true));
            set_default(&mut out, "ssao", J::Bool(true));
            set_default(&mut out, "ao_strength", J::Num(1.2));
            set_default(&mut out, "exposure", J::Num(1.05));
            set_default(
                &mut out,
                "ink_wash",
                obj([
                    ("bands", num(4)),
                    ("bleed", J::Num(0.4)),
                    ("paper_warmth", J::Num(0.16)),
                ]),
            );
            set_default(&mut out, "sss_wrap", obj([("strength", J::Num(0.32))]));
            set_default(
                &mut out,
                "outline",
                obj([
                    ("mode", st("ink")),
                    ("width_px", J::Num(2.4)),
                    ("light_taper", J::Num(0.55)),
                    ("dry_brush", J::Num(0.45)),
                    ("ink_noise", J::Num(0.38)),
                    ("color", nums([14.0, 14.0, 18.0])),
                ]),
            );
            set_default(
                &mut out,
                "aerial_fog",
                obj([
                    ("near_start", J::Num(4.0)),
                    ("mid_dist", J::Num(16.0)),
                    ("far_end", J::Num(52.0)),
                    ("near_color", nums([238.0, 224.0, 198.0])),
                    ("mid_color", nums([166.0, 174.0, 182.0])),
                    ("far_color", nums([132.0, 142.0, 152.0])),
                    ("density", J::Num(1.4)),
                    ("desaturate_mid", J::Num(0.35)),
                    ("desaturate_far", J::Num(0.8)),
                ]),
            );
            set_default(&mut out, "bloom", J::Bool(false));
            set_default(&mut out, "floor", J::Bool(false));
        }
        "stylized_cel" => {
            set_default(&mut out, "quality", st("high"));
            set_default(&mut out, "lighting", st("studio"));
            set_default(&mut out, "shading", st("smooth"));
            set_default(&mut out, "tonemap", J::Bool(true));
            set_default(&mut out, "tonemap_mode", st("aces"));
            set_default(&mut out, "shadows", J::Bool(true));
            set_default(&mut out, "contact_shadows", J::Bool(true));
            set_default(&mut out, "ssao", J::Bool(false));
            set_default(&mut out, "exposure", J::Num(1.05));
            set_default(
                &mut out,
                "cel_ramp",
                obj([
                    ("bands", num(3)),
                    ("softness", J::Num(0.06)),
                    ("shadow_tint", nums([0.44, 0.48, 0.68])),
                ]),
            );
            set_default(
                &mut out,
                "rim_light",
                obj([
                    ("strength", J::Num(0.55)),
                    ("power", J::Num(3.5)),
                    ("color", nums([1.0, 0.96, 0.88])),
                ]),
            );
            set_default(&mut out, "sss_wrap", obj([("strength", J::Num(0.25))]));
            set_default(
                &mut out,
                "outline",
                obj([
                    ("mode", st("cel")),
                    ("width_px", J::Num(1.5)),
                    ("light_taper", J::Num(0.3)),
                    ("color", nums([12.0, 14.0, 22.0])),
                ]),
            );
            set_default(
                &mut out,
                "bloom",
                obj([
                    ("threshold", J::Num(1.2)),
                    ("intensity", J::Num(0.14)),
                    ("radius", num(5)),
                ]),
            );
            set_default(&mut out, "floor", J::Bool(true));
        }
        "dark_fantasy_rim" => {
            set_default(&mut out, "quality", st("high"));
            set_default(&mut out, "lighting", st("dramatic"));
            set_default(&mut out, "shading", st("smooth"));
            set_default(&mut out, "tonemap", J::Bool(true));
            set_default(&mut out, "tonemap_mode", st("agx"));
            set_default(&mut out, "shadows", J::Bool(true));
            set_default(&mut out, "contact_shadows", J::Bool(true));
            set_default(&mut out, "ssao", J::Bool(true));
            set_default(&mut out, "ao_strength", J::Num(1.35));
            set_default(&mut out, "exposure", J::Num(1.0));
            set_default(
                &mut out,
                "rim_light",
                obj([
                    ("strength", J::Num(1.6)),
                    ("power", J::Num(2.6)),
                    ("color", nums([0.65, 0.85, 1.35])),
                    ("backlit", J::Num(0.65)),
                ]),
            );
            set_default(&mut out, "sss_wrap", obj([("strength", J::Num(0.22))]));
            set_default(
                &mut out,
                "aerial_fog",
                obj([
                    ("near_start", J::Num(3.5)),
                    ("mid_dist", J::Num(15.0)),
                    ("far_end", J::Num(48.0)),
                    ("near_color", nums([42.0, 46.0, 58.0])),
                    ("mid_color", nums([64.0, 76.0, 98.0])),
                    ("far_color", nums([92.0, 112.0, 142.0])),
                    ("density", J::Num(1.8)),
                    ("desaturate_mid", J::Num(0.45)),
                    ("desaturate_far", J::Num(0.8)),
                ]),
            );
            set_default(
                &mut out,
                "god_rays",
                obj([
                    ("intensity", J::Num(0.55)),
                    ("decay", J::Num(0.94)),
                    ("density", J::Num(0.9)),
                    ("samples", num(32)),
                    ("threshold", J::Num(0.2)),
                    ("color", nums([190.0, 215.0, 255.0])),
                ]),
            );
            set_default(
                &mut out,
                "vignette",
                obj([
                    ("strength", J::Num(0.32)),
                    ("radius", J::Num(0.6)),
                    ("softness", J::Num(0.45)),
                ]),
            );
            set_default(&mut out, "floor", J::Bool(false));
        }
        "modeling_catchlight" => {
            set_default(&mut out, "quality", st("high"));
            set_default(&mut out, "lighting", st("dramatic"));
            set_default(&mut out, "shading", st("smooth"));
            set_default(&mut out, "tonemap", J::Bool(true));
            set_default(&mut out, "tonemap_mode", st("agx"));
            set_default(&mut out, "shadows", J::Bool(true));
            set_default(&mut out, "contact_shadows", J::Bool(true));
            set_default(&mut out, "ssao", J::Bool(true));
            set_default(&mut out, "ao_strength", J::Num(1.15));
            set_default(&mut out, "exposure", J::Num(1.15));
            set_default(&mut out, "floor", J::Bool(false));
            set_default(&mut out, "background", nums([12.0, 14.0, 18.0]));
            set_default(
                &mut out,
                "rim_light",
                obj([
                    ("strength", J::Num(1.85)),
                    ("power", J::Num(4.5)),
                    ("color", nums([0.95, 0.98, 1.05])),
                    ("backlit", J::Num(0.78)),
                ]),
            );
            set_default(
                &mut out,
                "bloom",
                obj([
                    ("threshold", J::Num(0.95)),
                    ("intensity", J::Num(0.18)),
                    ("radius", num(4)),
                ]),
            );
            if is_shot {
                set_default(
                    &mut out,
                    "light_keys",
                    arr([obj([
                        ("frame", num(0)),
                        ("ambient", nums([0.04, 0.045, 0.055])),
                        ("key_dir", nums([-0.94, 0.22, -0.26])),
                        ("key_color", nums([0.96, 0.98, 1.0])),
                        ("key_intensity", J::Num(2.4)),
                        ("fill_dir", nums([0.94, 0.18, -0.28])),
                        ("fill_color", nums([1.0, 0.96, 0.91])),
                        ("fill_intensity", J::Num(2.1)),
                        ("rim_dir", nums([0.0, 0.92, -0.40])),
                        ("rim_color", nums([0.94, 0.97, 1.0])),
                        ("rim_intensity", J::Num(2.4)),
                    ])]),
                );
                set_default(
                    &mut out,
                    "material_overrides",
                    arr([obj([
                        ("match", st("*")),
                        ("metallic", J::Num(0.62)),
                        ("roughness", J::Num(0.19)),
                        ("color", nums([0.22, 0.24, 0.28])),
                        ("_preset_default", J::Bool(true)),
                    ])]),
                );
            }
        }
        "cine_golden_hour" => {
            set_default(&mut out, "quality", st("high"));
            set_default(&mut out, "lighting", st("dramatic"));
            set_default(&mut out, "shading", st("smooth"));
            set_default(&mut out, "tonemap", J::Bool(true));
            set_default(&mut out, "tonemap_mode", st("hable"));
            set_default(&mut out, "shadows", J::Bool(true));
            set_default(&mut out, "contact_shadows", J::Bool(true));
            set_default(&mut out, "ssao", J::Bool(true));
            set_default(&mut out, "ao_strength", J::Num(1.15));
            set_default(&mut out, "ssr", J::Num(0.35));
            set_default(&mut out, "ssgi", J::Num(0.40));
            set_default(&mut out, "exposure", J::Num(1.0));
            set_default(&mut out, "chromatic_aberration", J::Num(1.5));
            set_default(
                &mut out,
                "bloom",
                obj([
                    ("threshold", J::Num(1.15)),
                    ("intensity", J::Num(0.14)),
                    ("radius", num(6)),
                ]),
            );
            set_default(
                &mut out,
                "vignette",
                obj([
                    ("strength", J::Num(0.18)),
                    ("radius", J::Num(0.62)),
                    ("softness", J::Num(0.45)),
                ]),
            );
            set_default(
                &mut out,
                "grain",
                obj([("strength", J::Num(0.045)), ("size", J::Num(1.35))]),
            );
            set_default(
                &mut out,
                "lens",
                obj([
                    (
                        "motion_blur",
                        obj([
                            ("shutter", J::Num(1.0)),
                            ("samples", num(16)),
                            ("max_px", J::Num(48.0)),
                        ]),
                    ),
                    ("halation", J::Num(0.085)),
                    ("distortion", J::Num(0.065)),
                    ("anamorphic_streaks", J::Num(0.085)),
                    ("anamorphic_ghosts", J::Num(0.014)),
                    ("dof_anamorphic", J::Num(0.60)),
                    ("edge_blur", J::Num(8.5)),
                    (
                        "grade",
                        obj([
                            ("split_tone", J::Bool(true)),
                            ("warm_highlights", nums([1.045, 1.0, 0.91])),
                            ("cool_shadows", nums([0.90, 0.985, 1.10])),
                            ("shadow_strength", J::Num(0.65)),
                            ("black_lift", J::Num(0.01)),
                            ("contrast", J::Num(0.50)),
                            ("saturation", J::Num(1.10)),
                        ]),
                    ),
                ]),
            );
            set_default(&mut out, "floor", J::Bool(false));
            if is_shot {
                set_default(
                    &mut out,
                    "light_keys",
                    arr([obj([
                        ("frame", num(0)),
                        ("ambient", nums([0.11, 0.13, 0.17])),
                        ("key_dir", nums([-0.65, 0.24, -0.72])),
                        ("key_color", nums([1.0, 0.84, 0.64])),
                        ("key_intensity", J::Num(2.2)),
                    ])]),
                );
            }
        }
        "cine_anamorphic" => {
            set_default(&mut out, "quality", st("high"));
            set_default(&mut out, "lighting", st("dramatic"));
            set_default(&mut out, "shading", st("smooth"));
            set_default(&mut out, "tonemap", J::Bool(true));
            set_default(&mut out, "tonemap_mode", st("hable"));
            set_default(&mut out, "shadows", J::Bool(true));
            set_default(&mut out, "contact_shadows", J::Bool(true));
            set_default(&mut out, "ssao", J::Bool(true));
            set_default(&mut out, "ao_strength", J::Num(1.2));
            set_default(&mut out, "ssr", J::Num(0.50));
            set_default(&mut out, "ssgi", J::Num(0.40));
            set_default(&mut out, "exposure", J::Num(1.0));
            set_default(&mut out, "chromatic_aberration", J::Num(1.8));
            set_default(
                &mut out,
                "bloom",
                obj([
                    ("threshold", J::Num(1.05)),
                    ("intensity", J::Num(0.16)),
                    ("radius", num(6)),
                ]),
            );
            set_default(
                &mut out,
                "vignette",
                obj([
                    ("strength", J::Num(0.20)),
                    ("radius", J::Num(0.60)),
                    ("softness", J::Num(0.45)),
                ]),
            );
            set_default(
                &mut out,
                "grain",
                obj([("strength", J::Num(0.04)), ("size", J::Num(1.25))]),
            );
            set_default(
                &mut out,
                "lens",
                obj([
                    (
                        "motion_blur",
                        obj([
                            ("shutter", J::Num(1.0)),
                            ("samples", num(16)),
                            ("max_px", J::Num(56.0)),
                        ]),
                    ),
                    ("halation", J::Num(0.095)),
                    ("distortion", J::Num(0.085)),
                    ("anamorphic_streaks", J::Num(0.14)),
                    ("anamorphic_ghosts", J::Num(0.024)),
                    ("dof_anamorphic", J::Num(0.58)),
                    ("edge_blur", J::Num(10.5)),
                    (
                        "grade",
                        obj([
                            ("split_tone", J::Bool(true)),
                            ("warm_highlights", nums([1.03, 1.0, 0.94])),
                            ("cool_shadows", nums([0.89, 0.97, 1.10])),
                            ("shadow_strength", J::Num(0.60)),
                            ("black_lift", J::Num(0.009)),
                            ("contrast", J::Num(0.45)),
                            ("saturation", J::Num(1.08)),
                        ]),
                    ),
                ]),
            );
            set_default(&mut out, "floor", J::Bool(false));
        }
        "cine_storm" => {
            set_default(&mut out, "quality", st("high"));
            set_default(&mut out, "lighting", st("dramatic"));
            set_default(&mut out, "shading", st("smooth"));
            set_default(&mut out, "tonemap", J::Bool(true));
            set_default(&mut out, "tonemap_mode", st("agx"));
            set_default(&mut out, "shadows", J::Bool(true));
            set_default(&mut out, "contact_shadows", J::Bool(true));
            set_default(&mut out, "ssao", J::Bool(true));
            set_default(&mut out, "ao_strength", J::Num(1.35));
            set_default(&mut out, "ssr", J::Num(0.60));
            set_default(&mut out, "ssgi", J::Num(0.45));
            set_default(&mut out, "exposure", J::Num(0.95));
            set_default(&mut out, "chromatic_aberration", J::Num(1.2));
            set_default(
                &mut out,
                "bloom",
                obj([
                    ("threshold", J::Num(1.15)),
                    ("intensity", J::Num(0.15)),
                    ("radius", num(7)),
                ]),
            );
            set_default(
                &mut out,
                "vignette",
                obj([
                    ("strength", J::Num(0.26)),
                    ("radius", J::Num(0.58)),
                    ("softness", J::Num(0.48)),
                ]),
            );
            set_default(
                &mut out,
                "grain",
                obj([("strength", J::Num(0.055)), ("size", J::Num(1.4))]),
            );
            set_default(
                &mut out,
                "lens",
                obj([
                    (
                        "motion_blur",
                        obj([
                            ("shutter", J::Num(1.25)),
                            ("samples", num(16)),
                            ("max_px", J::Num(64.0)),
                        ]),
                    ),
                    ("halation", J::Num(0.06)),
                    ("distortion", J::Num(0.05)),
                    ("anamorphic_streaks", J::Num(0.07)),
                    ("anamorphic_ghosts", J::Num(0.012)),
                    ("dof_anamorphic", J::Num(0.65)),
                    ("edge_blur", J::Num(7.0)),
                    (
                        "grade",
                        obj([
                            ("split_tone", J::Bool(true)),
                            ("warm_highlights", nums([1.01, 1.0, 0.96])),
                            ("cool_shadows", nums([0.84, 0.94, 1.12])),
                            ("shadow_strength", J::Num(0.72)),
                            ("black_lift", J::Num(0.012)),
                            ("contrast", J::Num(0.52)),
                            ("saturation", J::Num(0.96)),
                        ]),
                    ),
                ]),
            );
            set_default(&mut out, "floor", J::Bool(false));
            if is_shot {
                set_default(
                    &mut out,
                    "aerial_fog",
                    obj([
                        ("near_start", J::Num(5.0)),
                        ("mid_dist", J::Num(22.0)),
                        ("far_end", J::Num(75.0)),
                        ("near_color", nums([138.0, 152.0, 174.0])),
                        ("mid_color", nums([102.0, 118.0, 144.0])),
                        ("far_color", nums([76.0, 92.0, 118.0])),
                        ("density", J::Num(1.5)),
                        ("desaturate_mid", J::Num(0.40)),
                        ("desaturate_far", J::Num(0.75)),
                    ]),
                );
            }
        }
        "cine_epic_exterior" => {
            set_default(&mut out, "quality", st("high"));
            set_default(&mut out, "lighting", st("dramatic"));
            set_default(&mut out, "shading", st("smooth"));
            set_default(&mut out, "tonemap", J::Bool(true));
            set_default(&mut out, "tonemap_mode", st("hable"));
            set_default(&mut out, "shadows", J::Bool(true));
            set_default(&mut out, "contact_shadows", J::Bool(true));
            set_default(&mut out, "ssao", J::Bool(true));
            set_default(&mut out, "ao_strength", J::Num(1.15));
            set_default(&mut out, "ssr", J::Num(0.35));
            set_default(&mut out, "ssgi", J::Num(0.40));
            set_default(&mut out, "exposure", J::Num(1.0));
            set_default(&mut out, "chromatic_aberration", J::Num(1.4));
            set_default(
                &mut out,
                "atmosphere",
                obj([
                    ("sun_elevation_deg", J::Num(13.0)),
                    ("sun_azimuth_deg", J::Num(-145.0)),
                    ("haze_density", J::Num(0.00036)),
                    ("height_fog_density", J::Num(0.0006)),
                    ("height_fog_falloff", J::Num(0.03)),
                    ("height_fog_base_y", J::Num(0.0)),
                    ("volumetric_scatter", J::Num(0.55)),
                    (
                        "clouds",
                        obj([
                            ("coverage", J::Num(0.52)),
                            ("erosion", J::Num(0.40)),
                            ("alto", J::Num(0.35)),
                            ("cirrus", J::Num(0.25)),
                            ("storm", J::Num(0.15)),
                            ("shadow_strength", J::Num(0.45)),
                            ("seed", J::Num(1.7)),
                            ("speed", J::Num(0.0)),
                        ]),
                    ),
                ]),
            );
            set_default(
                &mut out,
                "god_rays",
                obj([
                    ("intensity", J::Num(0.50)),
                    ("decay", J::Num(0.955)),
                    ("density", J::Num(0.85)),
                    ("samples", num(36)),
                    ("threshold", J::Num(0.8)),
                    ("color", nums([255.0, 224.0, 178.0])),
                ]),
            );
            set_default(
                &mut out,
                "bloom",
                obj([
                    ("threshold", J::Num(1.15)),
                    ("intensity", J::Num(0.14)),
                    ("radius", num(6)),
                ]),
            );
            set_default(
                &mut out,
                "vignette",
                obj([
                    ("strength", J::Num(0.18)),
                    ("radius", J::Num(0.62)),
                    ("softness", J::Num(0.45)),
                ]),
            );
            set_default(
                &mut out,
                "grain",
                obj([("strength", J::Num(0.045)), ("size", J::Num(1.35))]),
            );
            set_default(
                &mut out,
                "lens",
                obj([
                    (
                        "motion_blur",
                        obj([
                            ("shutter", J::Num(1.0)),
                            ("samples", num(16)),
                            ("max_px", J::Num(48.0)),
                        ]),
                    ),
                    ("halation", J::Num(0.085)),
                    ("distortion", J::Num(0.065)),
                    ("anamorphic_streaks", J::Num(0.085)),
                    ("anamorphic_ghosts", J::Num(0.014)),
                    ("dof_anamorphic", J::Num(0.60)),
                    ("edge_blur", J::Num(8.5)),
                    (
                        "grade",
                        obj([
                            ("split_tone", J::Bool(true)),
                            ("warm_highlights", nums([1.045, 1.0, 0.91])),
                            ("cool_shadows", nums([0.90, 0.985, 1.10])),
                            ("shadow_strength", J::Num(0.65)),
                            ("black_lift", J::Num(0.01)),
                            ("contrast", J::Num(0.50)),
                            ("saturation", J::Num(1.10)),
                        ]),
                    ),
                ]),
            );
            set_default(&mut out, "floor", J::Bool(false));
        }
        _ => return fail("unknown look_preset; check tool describe"),
    }
    Ok(Cow::Owned(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn look_preset_expands_defaults_and_respects_explicit_overrides() {
        let shot =
            parse(br#"{"op":"shot","look_preset":"night_interior","ssr":false,"exposure":1.25}"#)
                .unwrap();
        let expanded = apply_look_preset(&shot).unwrap();
        assert_eq!(expanded["tonemap_mode"].s().unwrap(), "agx");
        assert_eq!(expanded["ssgi"].f().unwrap(), 0.5);
        assert_eq!(expanded["ssr"], J::Bool(false));
        assert_eq!(expanded["exposure"].f().unwrap(), 1.25);
        assert_eq!(expanded["light_keys"].items().unwrap().len(), 1);
        assert_eq!(expanded["look_preset"], J::Null);

        let sheet = parse(br#"{"op":"sheet","look_preset":"night_interior"}"#).unwrap();
        let expanded_sheet = apply_look_preset(&sheet).unwrap();
        assert_eq!(expanded_sheet["tonemap_mode"].s().unwrap(), "agx");
        assert_eq!(expanded_sheet["light_keys"], J::Null);

        for name in [
            "ink_wash_drama",
            "stylized_cel",
            "dark_fantasy_rim",
            "modeling_catchlight",
            "cine_golden_hour",
            "cine_anamorphic",
            "cine_storm",
            "cine_epic_exterior",
        ] {
            let mut j = obj([("op", st("shot")), ("look_preset", st(name))]);
            if name == "ink_wash_drama" {
                j["outline"] = J::Bool(false);
            }
            let exp = apply_look_preset(&j).unwrap();
            assert_eq!(exp["look_preset"], J::Null);
            if name == "ink_wash_drama" {
                assert_eq!(exp["outline"], J::Bool(false));
            }
        }

        let bad = parse(br#"{"op":"shot","look_preset":"nonexistent"}"#).unwrap();
        assert!(apply_look_preset(&bad).is_err());
    }
}
