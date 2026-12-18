use std::path::Path;
fn main() {
    let a: Vec<_> = std::env::args_os().collect();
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
    } else if a.len() == 3 {
        if let Err(e) = formframe::pt_export::export(Path::new(&a[1]), Path::new(&a[2])) {
            eprintln!("{e}");
            std::process::exit(1);
        }
    } else if a.len() == 5 && a[3] == "--time" {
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
        eprintln!("ff-path job.json scene.fft [--time S] | ff-path --inspect job.json");
        std::process::exit(2);
    }
}
