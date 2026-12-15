use std::path::Path;
fn main() {
    let a: Vec<_> = std::env::args_os().collect();
    if a.len() != 3 {
        eprintln!("ff-path job.json scene.fft | ff-path --inspect job.json");
        std::process::exit(2);
    }
    if a[1] == "--inspect" {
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
    } else if let Err(e) = formframe::pt_export::export(Path::new(&a[1]), Path::new(&a[2])) {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
