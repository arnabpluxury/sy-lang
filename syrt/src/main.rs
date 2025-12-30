use std::env;
use std::path::PathBuf;

fn usage() -> ! {
    eprintln!("syrt 0.1.0\n\nUSAGE:\n  syrt dev <app.wasm>\n");
    std::process::exit(2);
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() < 2 {
        usage();
    }

    match args[1].as_str() {
        "dev" => {
            if args.len() < 3 {
                usage();
            }
            let wasm = PathBuf::from(&args[2]);
            if !wasm.exists() {
                eprintln!("File not found: {}", wasm.display());
                std::process::exit(1);
            }
            if let Err(e) = syrt::dev_server(&wasm) {
                eprintln!("{}", e);
                std::process::exit(1);
            }
        }
        "--help" | "-h" | "help" => usage(),
        _ => usage(),
    }
}
