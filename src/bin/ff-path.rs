use std::path::Path;
fn main() {
    let a: Vec<_> = std::env::args_os().collect();
    if a.len() == 4 && a[1] == "--sky" {
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
        if let Err(e) = formframe::system::init(threads, false, None, None)
            .and_then(|_| formframe::system::init_memory())
            .and_then(|_| formframe::pt_sky::bake(Path::new(&a[2]), Path::new(&a[3])))
        {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return;
    }
    if let Err(e) = formframe::system::init_memory() {
        eprintln!("path: {e}");
        std::process::exit(1);
    }
    if a.len() == 7 && a[1] == "--dof" {
        let parse_usize = |s: &std::ffi::OsStr| s.to_str().and_then(|v| v.parse::<usize>().ok());
        let (Some(first), Some(count), Some(step)) =
            (parse_usize(&a[4]), parse_usize(&a[5]), parse_usize(&a[6]))
        else {
            eprintln!("path: invalid --dof frame arguments");
            std::process::exit(2);
        };
        if let Err(e) = formframe::pt_export::patch_dof_cameras(
            Path::new(&a[2]),
            Path::new(&a[3]),
            first,
            count,
            step,
        ) {
            eprintln!("{e}");
            std::process::exit(1);
        }
        return;
    }
    if a.len() == 3 && a[1] == "--inspect" {
        match formframe::pt_export::inspect(Path::new(&a[2])) {
            Ok(j) => println!("{}", j.dump()),
            Err(e) => {
                use formframe::json::{J, obj, st};
                println!(
                    "{}",
                    obj([("supported", J::Bool(false)), ("error", st(&e.to_string()))]).dump()
                );
                std::process::exit(1);
            }
        }
    } else if a.len() == 3 && a[1] != "--sky" {
        if let Err(e) = formframe::pt_export::export(Path::new(&a[1]), Path::new(&a[2])) {
            eprintln!("{e}");
            std::process::exit(1);
        }
    } else if a.len() == 5 && a[1] != "--sky" && a[1] != "--inspect" && a[3] == "--time" {
        let Some(raw_time) = a[4].to_str() else {
            eprintln!("path: invalid --time argument");
            std::process::exit(2);
        };
        let Ok(time_s) = raw_time.parse::<f64>() else {
            eprintln!("path: --time expects seconds as a number");
            std::process::exit(2);
        };
        if let Err(e) = formframe::pt_export::export_at(Path::new(&a[1]), Path::new(&a[2]), time_s)
        {
            eprintln!("{e}");
            std::process::exit(1);
        }
    } else if a.len() == 5 && a[1] != "--sky" && a[1] != "--inspect" && a[3] == "--times-file" {
        match formframe::pt_export::export_sequence(
            Path::new(&a[1]),
            Path::new(&a[2]),
            Path::new(&a[4]),
        ) {
            Ok(stats) => println!("{}", stats.dump()),
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(1);
            }
        }
    } else {
        eprintln!(
            "ff-path job.json scene.fft [--time S | --times-file TIMES.json] | ff-path --inspect job.json | ff-path --sky job.json sky.bin | ff-path --dof job.json cams.bin FIRST COUNT STEP"
        );
        std::process::exit(2);
    }
}
