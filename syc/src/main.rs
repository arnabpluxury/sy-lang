use std::env;
use std::fs;
use std::path::PathBuf;

fn usage() -> ! {
    eprintln!(
        "syc 0.1.0\n\nUSAGE:\n  syc compile <input.sy|project_dir> [-o <output.wasm>]\n\nSINGLE FILE:\n  AppName \"...\".\n  Port 3000.\n  Tailwind On|Off.\n  Page \"/\": (indented Title/Text lines)\n  Api \"/api/hello\": (indented Return \"...\".)\n\nPROJECT:\n  sy.config.sy\n  src/pages/*.sy\n  src/api/*.sy\n\nNOTES:\n  Produces a WASM module containing an embedded sy.manifest section (JSON)."
    );
    std::process::exit(2);
}

fn parse_output_arg(args: &[String]) -> Option<PathBuf> {
    let mut i = 0;
    while i < args.len() {
        if args[i] == "-o" || args[i] == "--out" {
            if i + 1 >= args.len() {
                return None;
            }
            return Some(PathBuf::from(&args[i + 1]));
        }
        i += 1;
    }
    None
}

fn main() {
    let argv: Vec<String> = env::args().collect();
    if argv.len() < 2 {
        usage();
    }

    match argv[1].as_str() {
        "compile" => {
            if argv.len() < 3 {
                usage();
            }
            let input = PathBuf::from(&argv[2]);
            if !input.exists() {
                eprintln!("Input not found: {}", input.display());
                std::process::exit(1);
            }

            let is_dir = input.is_dir();

            let out_path = match parse_output_arg(&argv[3..]) {
                Some(p) => p,
                None => {
                    if is_dir {
                        input.join("dist").join("app.wasm")
                    } else {
                        let mut p = input.clone();
                        p.set_extension("wasm");
                        p
                    }
                }
            };
            if !is_dir {
                if input.extension().and_then(|s| s.to_str()) != Some("sy") {
                    eprintln!("Expected a .sy file or a project directory, got: {}", input.display());
                    std::process::exit(1);
                }
            }

            if let Some(parent) = out_path.parent() {
                if !parent.as_os_str().is_empty() {
                    if let Err(e) = fs::create_dir_all(parent) {
                        eprintln!("Failed to create output dir {}: {}", parent.display(), e);
                        std::process::exit(1);
                    }
                }
            }

            let wasm = if is_dir {
                match syc::compile_project_to_wasm(&input) {
                    Ok(w) => w,
                    Err(e) => {
                        eprintln!("{}", e);
                        std::process::exit(1);
                    }
                }
            } else {
                let src = match fs::read_to_string(&input) {
                    Ok(s) => s,
                    Err(e) => {
                        eprintln!("Failed to read {}: {}", input.display(), e);
                        std::process::exit(1);
                    }
                };
                match syc::compile_sy_to_wasm(&src) {
                    Ok(w) => w,
                    Err(e) => {
                        eprintln!("{}", e);
                        std::process::exit(1);
                    }
                }
            };
            if let Err(e) = fs::write(&out_path, wasm) {
                eprintln!("Failed to write {}: {}", out_path.display(), e);
                std::process::exit(1);
            }

            println!("Wrote {}", out_path.display());
        }
        "--help" | "-h" | "help" => usage(),
        "--version" | "-V" | "version" => {
            println!("syc 0.1.0");
        }
        _ => usage(),
    }
}
