#[path = "../src/media/diagnostic.rs"]
mod media;
#[path = "../src/cli/reel.rs"]
mod reel;

use formframe::{HintError, J, R, fail, fail_hint, num, obj, st, system};
use std::{env, path::Path, process::ExitCode};

fn main() -> ExitCode {
    let args: Vec<_> = env::args().skip(1).filter(|s| s != "--json").collect();
    if args.iter().any(|s| s == "--help" || s == "-h") {
        println!("formframe-reel VIDEO [--cuts 24,72] [--frames first,last] --json");
        return ExitCode::SUCCESS;
    }
    let ffmpeg = env::var_os("FORMFRAME_FFMPEG")
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "ffmpeg".into());
    match reel::report(&args, Path::new(&ffmpeg)) {
        Ok(result) => {
            println!("{}", result.dump());
            ExitCode::SUCCESS
        }
        Err(e) => {
            let mut reply = obj([("error", st(&e.to_string()))]);
            if let Some(error) = e.downcast_ref::<HintError>() {
                reply["hint"] = st(&error.hint);
            }
            println!("{}", reply.dump());
            ExitCode::FAILURE
        }
    }
}
