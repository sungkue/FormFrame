mod common;
use common::{TempDir, png::decode_stored_png_rgb, run_cli_checked};

#[test]
fn fixed_energy_drives_the_floor_and_air_in_stills_and_sequences() {
    let tmp = TempDir::new("emitter_light");
    let dir = tmp.path();
    let render = |out: &str, intensity: f64, scatter: f64, frames: &str| {
        let extra = if out == "crowded.png" {
            format!(
                r#""point_lights":[{}],"#,
                [r#"{"pos":[0,1,0],"intensity":0}"#; 32].join(",")
            )
        } else {
            String::new()
        };
        let job = format!(
            r#"{{
                "op":"shot","renderer":"cpu","width":128,"height":96,"fps":10,
                "camera":{{"pos":[0,1,4],"target":[0,1,0],"fov_deg":50}},
                "background":[0,0,0],"floor":true,"floor_y":0,{extra}{frames},"output":"{out}",
                "vfx_particles":[{{
                    "kind":"embers","pos":[0,1,0],"count":1,"speed":0,"gravity":0,"life_s":1,
                    "size":[0.1,0.1],"color":[[1,1,1],[1,1,1]],"intensity":1,"opacity":1,
                    "opacity_keys":[[0,1],[0.5,0.5]],
                    "light":{{"follow":"emission","range":3,"intensity":{intensity},
                        "color":[1,0,0],"reference_energy":0.01,"scatter":{scatter}}}
                }}]
            }}"#
        );
        let reply = run_cli_checked(dir, Some(1), &job);
        if intensity > 0. {
            let emitter = &reply.get("result").get("vfx_emitters").as_arr()[0];
            let peak = emitter.get("light_peak_intensity").as_f64();
            // White, r² = 0.01. At 0.5 seconds life alpha and the opacity key are both 0.5.
            let expected = if frames.contains("start_frame") {
                4.
            } else {
                1.
            };
            assert!((peak - expected).abs() < 1e-6, "{out} peak {peak}");
        }
    };
    let still = r#""frame":5"#;
    render("dark.png", 0., 0., still);
    render("direct.png", 4., 0., still);
    render("crowded.png", 4., 0., still);
    render("scatter.png", 4., 0.4, still);
    render(
        "sequence",
        4.,
        0.4,
        r#""format":"png_seq","start_frame":0,"end_frame":5"#,
    );
    let pixels = |file: &str| decode_stored_png_rgb(&dir.join(file)).2;
    let dark = pixels("dark.png");
    let direct = pixels("direct.png");
    assert!(
        direct == pixels("crowded.png"),
        "32 inactive lights must not suppress an emitter"
    );
    let scatter = pixels("scatter.png");
    let sequence = pixels("sequence/rgb_0005.png");
    assert!(
        scatter == sequence,
        "frame 5 must match a standalone render"
    );
    // The sprite is at the image centre. The top and bottom quarters exclude its pixels.
    let quarter = dark.len() / 4;
    let red = |px: &[[u8; 3]]| px.iter().map(|p| u32::from(p[0])).sum::<u32>();
    assert!(red(&direct[3 * quarter..]) > red(&dark[3 * quarter..]));
    assert_eq!(&direct[..quarter], &dark[..quarter]);
    assert!(red(&scatter[..quarter]) > red(&direct[..quarter]));
    assert!(scatter[..quarter].iter().all(|p| p[1] == 0 && p[2] == 0));
}
