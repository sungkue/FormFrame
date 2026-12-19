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
    if a.len() != 3 || a[1] == "--sky" {
        eprintln!(
            "ff-path job.json scene.fft | ff-path --inspect job.json | ff-path --sky job.json sky.bin"
        );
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
