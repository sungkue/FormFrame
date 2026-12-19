#[allow(dead_code)]
#[path = "../src/json.rs"]
pub mod json;
#[path = "../src/cli/reel.rs"]
mod reel;

use formframe::system;
use json::{J, num, obj, st};
use std::{env, path::Path, process::ExitCode};

type R<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

fn fail<T>(s: &str) -> R<T> {
    Err(s.into())
}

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
            println!("{}", obj([("error", st(&e.to_string()))]).dump());
            ExitCode::FAILURE
        }
    }
}
