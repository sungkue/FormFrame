use std::path::Path;
fn main() {
    let a: Vec<_> = std::env::args_os().collect();
    if a.len() == 4 && a[1] == "--sky" {
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
        if let Err(e) = formframe::system::init(threads, false, None, None)
            .and_then(|_| formframe::pt_sky::bake(Path::new(&a[2]), Path::new(&a[3])))
        {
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
    } else {
        eprintln!(
            "ff-path job.json scene.fft [--time S] | ff-path --inspect job.json | ff-path --sky job.json sky.bin"
        );
        std::process::exit(2);
    }
}
