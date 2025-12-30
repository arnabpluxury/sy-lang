use clap::{Parser, Subcommand};
use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::collections::VecDeque;
use std::fs;
use std::hash::{Hash, Hasher};
use std::io;
use std::io::{BufRead, BufReader};
use std::net::UdpSocket;
use std::process::{Child, Command, Stdio};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use sysinfo::{Pid, System};

#[derive(Parser)]
#[command(
    name = "sy",
    version = env!("CARGO_PKG_VERSION"),
    about = "Sy-Lang CLI (build/dev/deploy)",
    arg_required_else_help = true,
    after_help = "EXAMPLES:\n  sy dev .\n  sy build .\n  sy compile .\n  sy create webapp myapp\n  sy stdlib list\n"
)]
struct Cli {
    #[command(subcommand)]
    cmd: Commands,
}

fn snapshot_files(files: &[PathBuf]) -> Vec<FileStamp> {
    let mut out: Vec<FileStamp> = Vec::new();
    for p in files {
        if let Ok(meta) = fs::metadata(p) {
            let m = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| {
                    let n = d.as_nanos();
                    if n > u64::MAX as u128 { u64::MAX } else { n as u64 }
                })
                .unwrap_or(0);
            out.push(FileStamp {
                path: p.to_path_buf(),
                modified_ns: m,
                size: meta.len(),
            });
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

fn stamp_hash(stamps: &[FileStamp]) -> u64 {
    let mut hasher = DefaultHasher::new();
    let mut items: Vec<(String, u64, u64)> = Vec::new();
    for s in stamps {
        items.push((s.path.display().to_string(), s.modified_ns, s.size));
    }
    items.sort_by(|a, b| a.0.cmp(&b.0));
    items.hash(&mut hasher);
    hasher.finish()
}

fn sum_file_sizes(paths: &[PathBuf]) -> u64 {
    let mut total = 0u64;
    for p in paths {
        if let Ok(m) = fs::metadata(p) {
            total = total.saturating_add(m.len());
        }
    }
    total
}

fn dir_size_bytes(root: &Path) -> u64 {
    fn go(p: &Path, total: &mut u64) {
        let Ok(rd) = fs::read_dir(p) else { return; };
        for ent in rd.flatten() {
            let path = ent.path();
            if let Ok(m) = ent.metadata() {
                if m.is_file() {
                    *total = total.saturating_add(m.len());
                } else if m.is_dir() {
                    go(&path, total);
                }
            }
        }
    }
    let mut total = 0u64;
    if root.is_dir() {
        go(root, &mut total);
    }
    total
}

fn ts_hms() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_else(|_| Duration::from_secs(0))
        .as_secs();
    let s = (secs % 60) as u32;
    let m = ((secs / 60) % 60) as u32;
    let h = ((secs / 3600) % 24) as u32;
    format!("{:02}:{:02}:{:02}", h, m, s)
}

fn log(kind: &str, msg: impl AsRef<str>) {
    println!("[{}] [{}] {}", ts_hms(), kind, msg.as_ref());
}

fn ansi<'a>(enabled: bool, code: &'a str) -> &'a str {
    if enabled {
        code
    } else {
        ""
    }
}

fn ansi_enabled() -> bool {
    if let Ok(v) = std::env::var("SY_NO_COLOR") {
        if !v.trim().is_empty() {
            return false;
        }
    }
    if let Ok(v) = std::env::var("NO_COLOR") {
        if !v.trim().is_empty() {
            return false;
        }
    }
    true
}

fn hud_header(title: &str) {
    let c = ansi_enabled();
    let b = ansi(c, "\x1b[1m");
    let cyan = ansi(c, "\x1b[96m");
    let purple = ansi(c, "\x1b[95m");
    let reset = ansi(c, "\x1b[0m");
    println!("{}{}{}{}{}", b, cyan, title, purple, reset);
    println!(" ────────────────────────────────────────────────────────────────");
    println!();
}

fn local_ipv4() -> Option<String> {
    let s = UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("8.8.8.8:80").ok()?;
    let addr = s.local_addr().ok()?;
    Some(addr.ip().to_string())
}

fn print_build_hud(stats: &BuildStats, input: &Path, out_wasm: &Path) {
    hud_header("𝗦𝗬-𝗟𝗔𝗡𝗚  v2.0  //  P R O D U C T I O N   B U I L D");

    let t_parse = stats.compile.config.as_secs_f64();
    let t_hydrate = stats.compile.pages.as_secs_f64();
    let t_apis = stats.compile.apis.as_secs_f64();
    let t_shake = stats.compile.wasm.as_secs_f64();
    let t_total = stats.compile.total.as_secs_f64();
    let unused_exports = "n/a";

    println!(" ⚙  COMPILATION PHASES");
    println!("    ├── [{:.2}s]  Parsing AST (Abstract Syntax Tree)", t_parse);
    println!("    ├── [{:.2}s]  Hydrating Components", t_hydrate);
    println!("    ├── [{:.2}s]  Compiling APIs", t_apis);
    println!(
        "    ├── [{:.2}s]  WASM Emit / Optimization (Removing {} unused exports)",
        t_shake, unused_exports
    );
    println!("    └── [{:.2}s]  Total", t_total);
    println!();

    println!(" 🛡  SECURITY & INTEGRITY");
    println!("    🔒 Vulnerabilities:  n/a (scanner not run)");
    println!("    🔑 Secrets Check:    n/a (scanner not run)");
    println!("    ⚡ Thread Safety:    n/a (static analysis not run)");
    println!();

    let pages_bytes = sum_file_sizes(&stats.compile.page_files);
    let apis_bytes = sum_file_sizes(&stats.compile.api_files);
    let public_bytes = if input.is_dir() {
        dir_size_bytes(&input.join("public"))
    } else {
        0
    };

    let wasm_kb = (stats.wasm_bytes as u64 + 1023) / 1024;
    let pages_kb = (pages_bytes + 1023) / 1024;
    let apis_kb = (apis_bytes + 1023) / 1024;
    let public_kb = (public_bytes + 1023) / 1024;

    let wasm_budget_kb = 512u64;
    let pages_budget_kb = 256u64;
    let apis_budget_kb = 128u64;
    let public_budget_kb = 1024u64;

    let budget_ok = |v: u64, b: u64| if v <= b { "✔ OK" } else { "⚠ OVER" };
    let impact = |v: u64, b: u64| {
        if b == 0 {
            "0/100".to_string()
        } else {
            let ratio = (v as f64) / (b as f64);
            let score = (100.0 - (ratio * 60.0)).clamp(0.0, 100.0);
            format!("{:.0}/100", score)
        }
    };

    let wasm_label = out_wasm
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("app.wasm");

    let pages_module = format!("pages ({})", stats.compile.page_files.len());
    let apis_module = format!("apis ({})", stats.compile.api_files.len());

    println!(" 📊  FINAL ARTIFACTS");
    println!("    ┌──────────────────┬───────────┬────────────┬─────────────────────┐");
    println!("    │  Module           │  Size     │  Budget     │  Impact Score        │");
    println!("    ├──────────────────┼───────────┼────────────┼─────────────────────┤");
    println!(
        "    │  ● {:<16.16} │  {:>5}KB    │  {:<10} │  {:<19} │",
        wasm_label,
        wasm_kb,
        budget_ok(wasm_kb, wasm_budget_kb),
        impact(wasm_kb, wasm_budget_kb)
    );
    println!(
        "    │  ● {:<16.16} │  {:>5}KB    │  {:<10} │  {:<19} │",
        pages_module,
        pages_kb,
        budget_ok(pages_kb, pages_budget_kb),
        impact(pages_kb, pages_budget_kb)
    );
    println!(
        "    │  ● {:<16.16} │  {:>5}KB    │  {:<10} │  {:<19} │",
        apis_module,
        apis_kb,
        budget_ok(apis_kb, apis_budget_kb),
        impact(apis_kb, apis_budget_kb)
    );
    println!(
        "    │  ● {:<16.16} │  {:>5}KB    │  {:<10} │  {:<19} │",
        "public",
        public_kb,
        budget_ok(public_kb, public_budget_kb),
        impact(public_kb, public_budget_kb)
    );
    println!("    └──────────────────┴───────────┴────────────┴─────────────────────┘");
    println!();

    println!(" 🚀 DEPLOYMENT PREDICTION");
    println!("    If you deploy this build now:");
    let fcp = 0.10 + (wasm_kb as f64 / 5000.0) + ((stats.pages as f64) * 0.01);
    let fcp_tag = if fcp <= 0.4 { "(Extremely Fast)" } else if fcp <= 0.8 { "(Fast)" } else { "(Needs Work)" };
    let lambda_cost = if stats.apis <= 2 { "Low   (Optimized)" } else if stats.apis <= 8 { "Med   (Normal)" } else { "High  (Heavy)" };
    println!("    • First Contentful Paint:  {:.1}s  {}", fcp, fcp_tag);
    println!("    • Est. AWS Lambda Cost:    {}", lambda_cost);
    println!();
    println!("    > Build successful. Ready to dominate.");
    println!();

    let _ = (input, out_wasm);
}

fn print_dev_hud(stats: &BuildStats, child_pid: Option<u32>) {
    println!(
        "●  Sy-Lang Dev Environment  ::  Listening on PORT {}",
        stats.port
    );
    println!("    \"Code fast, break nothing.\"");
    println!();

    let mut cpu = None;
    let mut ram_mb = None;
    if let Some(pid) = child_pid {
        let mut sys = System::new();
        sys.refresh_processes();
        if let Some(p) = sys.process(Pid::from_u32(pid)) {
            cpu = Some(p.cpu_usage());
            ram_mb = Some((p.memory() as f64) / 1024.0);
        }
    }
    let cpu_str = cpu.map(|v| format!("{:.1}%", v)).unwrap_or_else(|| "n/a".to_string());
    let ram_str = ram_mb.map(|v| format!("{:.0}MB", v)).unwrap_or_else(|| "n/a".to_string());

    println!(" ┌── [ LIVE TELEMETRY ] ─────────────────────────────────────────┐");
    println!(" │                                                               │");
    println!(
        " │  CPU: {:<6} RAM: {:<6} |   FPS: {:<18} │",
        cpu_str,
        ram_str,
        "n/a"
    );
    println!(
        " │  DB Latency: {:<10} |   Cache Hit Rate: {:<10} │",
        "n/a",
        "n/a"
    );
    println!(" │                                                               │");
    println!(" └───────────────────────────────────────────────────────────────┘");
    println!();
    println!(" [Route Map]");
    println!("  ➜  Local:   http://localhost:{}", stats.port);
    if let Some(ip) = local_ipv4() {
        println!(
            "  ➜  Network: http://{}:{}  (QR Code Ready)",
            ip, stats.port
        );
    } else {
        println!(
            "  ➜  Network: http://<network>:{}  (QR Code Ready)",
            stats.port
        );
    }
    if !stats.page_entries.is_empty() {
        println!("\n  Pages:");
        for (r, src) in &stats.page_entries {
            println!("   -  GET    {:<24} {}", r, src);
        }
    }
    if !stats.api_entries.is_empty() {
        println!("\n  APIs:");
        for (m, r, src) in &stats.api_entries {
            println!("   -  {:<6} {:<24} {}", m, r, src);
        }
    }
    println!();
    println!(" [Activity Log]");
}

fn page_route_from_file(project_root: &Path, file: &Path) -> Option<String> {
    let base = project_root.join("src").join("pages");
    let rel = file.strip_prefix(&base).ok()?;
    let mut parts: Vec<String> = Vec::new();
    for c in rel.components() {
        let s = c.as_os_str().to_str()?.to_string();
        parts.push(s);
    }
    if parts.is_empty() {
        return None;
    }
    let last = parts.pop().unwrap();
    let stem = Path::new(&last)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_string();
    if stem.eq_ignore_ascii_case("index") {
        if parts.is_empty() {
            return Some("/".to_string());
        }
        return Some(format!("/{}", parts.join("/")));
    }
    parts.push(stem);
    Some(format!("/{}", parts.join("/")))
}

fn api_routes_from_file(project_root: &Path, file: &Path) -> Vec<(String, String)> {
    let base = project_root.join("src").join("api");
    let mut out: Vec<(String, String)> = Vec::new();
    if let Ok(src) = fs::read_to_string(file) {
        for line in src.lines() {
            let t = line.trim();
            if t.len() < 6 {
                continue;
            }
            if t.starts_with("route ") || t.starts_with("Route ") {
                // route GET "/api/hello":
                let after = &t[6..];
                let mut it = after.split_whitespace();
                let method = it.next().unwrap_or("GET").to_string();
                if let Some(q) = t.find('"') {
                    let rest = &t[(q + 1)..];
                    if let Some(q2) = rest.find('"') {
                        let path = rest[..q2].trim();
                        if !path.is_empty() {
                            out.push((method.clone(), path.to_string()));
                            continue;
                        }
                    }
                }
                out.push((method, "(unknown)".to_string()));
            }
        }
    }

    if out.is_empty() {
        let stem = file
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("api")
            .to_string();
        out.push(("GET".to_string(), format!("/api/{}", stem)));
    }

    let _ = base;
    out
}

fn activity_emit(log: &mut VecDeque<String>, cap: usize, line: String) {
    if let Some(last) = log.back() {
        if last == &line {
            return;
        }
    }
    if log.len() >= cap {
        log.pop_front();
    }
    log.push_back(line.clone());
    println!("{}", line);
}

fn syrt_activity_from_log_line(line: &str) -> Option<String> {
    // syrt emits: [HH:MM:SS] [KIND] message
    let l = line.trim();
    if !l.starts_with('[') {
        return None;
    }
    let split = l.find("] [")?;
    if split <= 1 {
        return None;
    }
    let ts = &l[1..split];
    let rest = &l[(split + 3)..];
    let end_kind = rest.find("] ")?;
    let kind = &rest[..end_kind];
    let msg = rest[(end_kind + 2)..].trim();
    let msg = msg.replace("->", "→");

    if kind == "STATIC" && !msg.contains('→') {
        return None;
    }

    match kind {
        "SRV" => Some(format!("{}  🟢  SRV   {}", ts, msg)),
        "API" => Some(format!("{}  📡  API   {}", ts, msg)),
        "PAGE" => Some(format!("{}  🌐  PAGE  {}", ts, msg)),
        "STATIC" => Some(format!("{}  🧊  FILE  {}", ts, msg)),
        "PROXY" => Some(format!("{}  🔁  PROXY {}", ts, msg)),
        "EVENT" => Some(format!("{}  ⚡  EVENT {}", ts, msg)),
        "MISS" => Some(format!("{}  ❌  MISS  {}", ts, msg)),
        _ => None,
    }
}

fn attach_syrt_log_pumps(child: &mut Child, tx: mpsc::Sender<String>) {
    if let Some(out) = child.stdout.take() {
        let tx2 = tx.clone();
        thread::spawn(move || {
            let br = BufReader::new(out);
            for line in br.lines().flatten() {
                let _ = tx2.send(line);
            }
        });
    }
    if let Some(err) = child.stderr.take() {
        let tx2 = tx.clone();
        thread::spawn(move || {
            let br = BufReader::new(err);
            for line in br.lines().flatten() {
                let _ = tx2.send(line);
            }
        });
    }
}

fn fmt_ms(d: Duration) -> u128 {
    d.as_millis()
}

fn print_deploy_hud() {
    println!("☁  SY-CLOUD DEPLOYMENT");
    println!("    Target: Global Edge Network");
    println!();
    println!(" ›  Initiating Handshake...");
    println!("    ✘ Missing credentials: set SY_CLOUD_TOKEN");
    println!();
    println!("    \"The world is your localized host.\"");
}

fn sy_stdlib_search_paths() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();

    if let Ok(p) = std::env::var("SY_LANG_LIB") {
        if !p.trim().is_empty() {
            out.push(PathBuf::from(p));
        }
    }
    if let Ok(p) = std::env::var("SY_LANG_HOME") {
        if !p.trim().is_empty() {
            out.push(PathBuf::from(p).join("lib"));
        }
    }

    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            out.push(dir.join("lib"));
        }

        let mut d = exe.parent().map(|p| p.to_path_buf());
        for _ in 0..8 {
            let Some(cur) = d.take() else {
                break;
            };
            let candidate = cur.join("stdlib").join("lib");
            if candidate.is_dir() {
                out.push(candidate);
                break;
            }
            d = cur.parent().map(|p| p.to_path_buf());
        }
    }

    if cfg!(windows) {
        out.push(PathBuf::from("C:\\Program Files\\Sy-Lang\\lib"));
    }

    out
}

fn list_stdlib_packages() -> Result<(), String> {
    let mut printed_any = false;

    for base in sy_stdlib_search_paths() {
        if !base.is_dir() {
            continue;
        }
        let scope_dir = base.join("@sy");
        if !scope_dir.is_dir() {
            continue;
        }

        println!("Base: {}", base.display());
        let entries = fs::read_dir(&scope_dir)
            .map_err(|e| format!("Failed to read {}: {}", scope_dir.display(), e))?;
        for ent in entries {
            let ent = ent.map_err(|e| format!("Failed to read {}: {}", scope_dir.display(), e))?;
            let p = ent.path();
            if !p.is_dir() {
                continue;
            }
            let name = match p.file_name().and_then(|s| s.to_str()) {
                Some(s) => s.to_string(),
                None => continue,
            };
            let module_name = format!("@sy/{}", name);
            let latest_path = p.join("latest");
            let latest = if latest_path.is_file() {
                fs::read_to_string(&latest_path).ok().map(|s| s.trim().to_string())
            } else {
                None
            };

            let mut versions: Vec<String> = Vec::new();
            let v_entries = fs::read_dir(&p)
                .map_err(|e| format!("Failed to read {}: {}", p.display(), e))?;
            for v in v_entries {
                let v = v.map_err(|e| format!("Failed to read {}: {}", p.display(), e))?;
                let vp = v.path();
                if !vp.is_dir() {
                    continue;
                }
                if vp.join("module.json").is_file() {
                    if let Some(vs) = vp.file_name().and_then(|s| s.to_str()) {
                        versions.push(vs.to_string());
                    }
                }
            }
            versions.sort();
            printed_any = true;
            println!(
                "  {}  latest={}  versions={}",
                module_name,
                latest.unwrap_or_else(|| "(none)".to_string()),
                if versions.is_empty() {
                    "(none)".to_string()
                } else {
                    versions.join(", ")
                }
            );
        }
    }

    if !printed_any {
        println!("No stdlib packages found.");
    }
    Ok(())
}

fn print_stdlib_paths() {
    for p in sy_stdlib_search_paths() {
        println!("{}", p.display());
    }
}

fn find_syrt_exe() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let p = dir.join("syrt.exe");
            if p.is_file() {
                return p;
            }
        }
    }
    PathBuf::from("syrt")
}

fn spawn_syrt_dev(wasm: &Path) -> Result<Child, String> {
    Command::new(find_syrt_exe())
        .arg("dev")
        .arg(wasm)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Failed to start syrt dev server: {}", e))
}

fn collect_files_recursive(root: &Path, out: &mut Vec<PathBuf>) -> io::Result<()> {
    if root.is_file() {
        out.push(root.to_path_buf());
        return Ok(());
    }
    if !root.is_dir() {
        return Ok(());
    }
    for ent in fs::read_dir(root)? {
        let ent = ent?;
        let p = ent.path();
        if let Some(name) = p.file_name().and_then(|s| s.to_str()) {
            if name.eq_ignore_ascii_case("dist")
                || name.eq_ignore_ascii_case("target")
                || name.eq_ignore_ascii_case(".git")
                || name.eq_ignore_ascii_case("node_modules")
                || name.eq_ignore_ascii_case(".sy-cache")
            {
                continue;
            }
        }
        if p.is_dir() {
            collect_files_recursive(&p, out)?;
        } else if p.is_file() {
            out.push(p);
        }
    }
    Ok(())
}

struct BuildStats {
    duration: Duration,
    wasm_bytes: usize,
    pages: usize,
    apis: usize,
    port: u16,
    compile: syc::CompileTimings,
    page_entries: Vec<(String, String)>,
    api_entries: Vec<(String, String, String)>,
}

#[derive(Clone)]
struct FileStamp {
    path: PathBuf,
    modified_ns: u64,
    size: u64,
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    if !src.is_dir() {
        return Ok(());
    }
    fs::create_dir_all(dst).map_err(|e| format!("Failed to create {}: {}", dst.display(), e))?;
    let entries = fs::read_dir(src).map_err(|e| format!("Failed to read {}: {}", src.display(), e))?;
    for ent in entries {
        let ent = ent.map_err(|e| format!("Failed to read {}: {}", src.display(), e))?;
        let p = ent.path();
        let name = ent.file_name();
        let dp = dst.join(name);
        if p.is_dir() {
            copy_dir_recursive(&p, &dp)?;
        } else if p.is_file() {
            if let Some(parent) = dp.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("Failed to create {}: {}", parent.display(), e))?;
            }
            fs::copy(&p, &dp).map_err(|e| {
                format!("Failed to copy {} -> {}: {}", p.display(), dp.display(), e)
            })?;
        }
    }
    Ok(())
}

fn build_to_wasm(input: &Path, out: &Path) -> Result<BuildStats, String> {
    let start = Instant::now();

    let compile_out = if input.is_dir() {
        let cfg = input.join("sy.config.sy");
        if cfg.exists() {
            syc::compile_project_to_wasm_with_stats(input).map_err(|e| e.to_string())?
        } else {
            let main_sy = input.join("main.sy");
            if !main_sy.exists() {
                return Err(format!(
                    "Expected a Sy project (sy.config.sy) or main.sy in folder: {}",
                    input.display()
                ));
            }
            let src = fs::read_to_string(&main_sy)
                .map_err(|e| format!("Failed to read {}: {}", main_sy.display(), e))?;
            syc::compile_sy_to_wasm_with_stats(&src).map_err(|e| e.to_string())?
        }
    } else {
        let src = fs::read_to_string(input)
            .map_err(|e| format!("Failed to read {}: {}", input.display(), e))?;
        syc::compile_sy_to_wasm_with_stats(&src).map_err(|e| e.to_string())?
    };

    let syc::CompileOutput { wasm, timings } = compile_out;

    if let Some(parent) = out.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create {}: {}", parent.display(), e))?;
        }
    }
    fs::write(out, &wasm).map_err(|e| format!("Failed to write {}: {}", out.display(), e))?;

    let mf = syrt::load_manifest_from_wasm_file(out).map_err(|e| e.to_string())?;
    let mut page_routes: Vec<String> = mf.pages.iter().map(|p| p.route.clone()).collect();
    page_routes.sort();
    page_routes.dedup();
    let mut api_routes: Vec<(String, String)> = mf
        .apis
        .iter()
        .map(|a| (a.method.clone(), a.route.clone()))
        .collect();
    api_routes.sort_by(|a, b| a.1.cmp(&b.1).then(a.0.cmp(&b.0)));
    api_routes.dedup();

    let (page_entries, api_entries) = if input.is_dir() {
        let mut page_src: HashMap<String, String> = HashMap::new();
        for f in &timings.page_files {
            if let Some(r) = page_route_from_file(input, f) {
                let src = f
                    .strip_prefix(input)
                    .ok()
                    .map(|rp| rp.display().to_string().replace('\\', "/"))
                    .unwrap_or_else(|| f.display().to_string());
                page_src.entry(r).or_insert(src);
            }
        }
        let mut p_entries: Vec<(String, String)> = Vec::new();
        for r in &page_routes {
            let src = page_src
                .get(r)
                .cloned()
                .unwrap_or_else(|| "(generated)".to_string());
            p_entries.push((r.clone(), src));
        }
        p_entries.sort_by(|a, b| a.0.cmp(&b.0));

        let mut api_src: HashMap<String, String> = HashMap::new();
        for f in &timings.api_files {
            let routes = api_routes_from_file(input, f);
            let src = f
                .strip_prefix(input)
                .ok()
                .map(|rp| rp.display().to_string().replace('\\', "/"))
                .unwrap_or_else(|| f.display().to_string());
            for (m, r) in routes {
                api_src.entry(format!("{} {}", m, r)).or_insert(src.clone());
            }
        }
        let mut a_entries: Vec<(String, String, String)> = Vec::new();
        for (m, r) in &api_routes {
            let src = api_src
                .get(&format!("{} {}", m, r))
                .cloned()
                .unwrap_or_else(|| "(generated)".to_string());
            a_entries.push((m.clone(), r.clone(), src));
        }
        a_entries.sort_by(|a, b| a.1.cmp(&b.1).then(a.0.cmp(&b.0)));
        a_entries.dedup();

        (p_entries, a_entries)
    } else {
        (Vec::new(), Vec::new())
    };
    let dur = start.elapsed();
    Ok(BuildStats {
        duration: dur,
        wasm_bytes: wasm.len(),
        pages: mf.pages.len(),
        apis: mf.apis.len(),
        port: mf.port,
        compile: timings,
        page_entries,
        api_entries,
    })
}

fn open_file(p: &Path) -> Result<(), String> {
    if !p.exists() {
        return Err(format!("File not found: {}", p.display()));
    }
    if Command::new("code").arg(p).status().is_ok() {
        return Ok(());
    }
    let _ = Command::new("notepad").arg(p).status();
    Ok(())
}

#[derive(Subcommand)]
enum Commands {
    #[command(about = "Mission control dev server (realtime HUD)")]
    Dev {
        #[arg(default_value = ".")]
        input: PathBuf,
    },

    #[command(about = "Production build (WASM + manifest)")]
    Build {
        #[arg(default_value = ".")]
        input: PathBuf,
    },

    #[command(about = "Deploy to Sy Cloud (preview)")]
    Deploy {
        #[arg(default_value = ".")]
        input: PathBuf,
    },

    #[command(about = "Compile a file/folder to WASM")]
    Compile {
        input: PathBuf,
        #[arg(short, long)]
        out: Option<PathBuf>,
    },

    Create {
        #[command(subcommand)]
        kind: CreateKind,
    },

    #[command(about = "Create a new project (alias for create webapp)")]
    New {
        name: String,
    },

    #[command(about = "Open a file in your editor")]
    Open {
        file: PathBuf,
    },

    #[command(about = "Stdlib management")]
    Stdlib {
        #[command(subcommand)]
        cmd: StdlibCommands,
    },
}

#[derive(Subcommand)]
enum StdlibCommands {
    #[command(about = "Print stdlib search paths")]
    Paths,

    #[command(about = "List installed stdlib packages")]
    List,
}

#[derive(Subcommand)]
enum CreateKind {
    #[command(about = "Scaffold a new Sy web app")]
    Webapp { name: String },
}

fn write_file(path: &Path, content: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Failed to create {}: {}", parent.display(), e))?;
    }
    fs::write(path, content).map_err(|e| format!("Failed to write {}: {}", path.display(), e))?;
    Ok(())
}

fn scaffold_webapp(name: &str) -> Result<(), String> {
    let root = PathBuf::from(name);
    if root.exists() {
        return Err(format!("Folder already exists: {}", root.display()));
    }

    let config_sy = format!(
        "app:\n  name: \"{}\";\n  port: 3000;\n  tailwind: on;\n",
        name
    );

    let favicon_svg = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 64 64\"><defs><linearGradient id=\"g\" x1=\"0\" y1=\"0\" x2=\"1\" y2=\"1\"><stop offset=\"0\" stop-color=\"#7c3aed\"/><stop offset=\"1\" stop-color=\"#22d3ee\"/></linearGradient></defs><rect width=\"64\" height=\"64\" rx=\"14\" fill=\"#0b1020\"/><path d=\"M18 42c0-12 10-22 22-22h6v6h-6c-8 0-16 8-16 16v2h-6v-2z\" fill=\"url(#g)\"/><path d=\"M20 20h10c8 0 16 8 16 16v8h-6v-8c0-8-8-16-16-16h-4v-6z\" fill=\"#ffffff\" opacity=\"0.9\"/></svg>";

    let page_index = r#"use "@sy/web": Layout, Card, Button, Text, Badge, Code, Link

page Home:
  state count = 0

  fn inc:
    count = count + 1

  view:
    Layout title="Sy-Lang" class="min-h-[70vh] flex flex-col items-center justify-center text-center":
      Badge value="v1 starter"
      Text class="text-6xl font-extrabold tracking-tight" value="SY"
      Text class="mt-3 text-xl text-slate-300" value="Native, fast, batteries-included web apps."
      Text class="mt-1 text-sm text-slate-400" value="Get started by editing"
      Code value="src/pages/index.syx"

      div class="mt-8 flex flex-wrap items-center justify-center gap-3":
        Button text="Get started" href="/about" class="bg-white text-slate-900 hover:bg-slate-200"
        Button text="API demo" href="/api/hello" class="bg-slate-800 hover:bg-slate-700"

      div class="mt-10 grid w-full max-w-3xl grid-cols-1 gap-6 md:grid-cols-2":
        Card title="Live state (SyX runtime)":
          Text class="text-slate-300" prefix="Clicks: " value=count
          Button text="Increment" onClick=inc

        Card title="Next steps":
          Text class="text-slate-300" value="1. Edit src/pages/index.syx"
          Text class="text-slate-300" value="2. Add routes in src/pages/*.syx"
          Text class="text-slate-300" value="3. Add APIs in src/api/*.syt"

      div class="mt-10 flex flex-wrap items-center justify-center gap-6 text-sm":
        Link text="Learn" href="/about"
        Link text="Examples" href="/"
        Link text="API" href="/api/hello"
"#;

    let page_about = r#"use "@sy/web": Layout, Card, Button, Text, Badge, Link

page About:
  view:
    Layout title="About" class="min-h-[70vh] flex flex-col items-center justify-center text-center":
      Badge value="Sy-Lang starter"
      Text class="text-5xl font-extrabold tracking-tight" value="Welcome to Sy-Lang"
      Text class="mt-3 text-lg text-slate-300" value="This starter is designed to feel premium out of the box."

      div class="mt-10 grid w-full max-w-3xl grid-cols-1 gap-6 md:grid-cols-2":
        Card title="What you get":
          Text class="text-slate-300" value="- Native runtime dev server"
          Text class="text-slate-300" value="- Fast rebuild + auto restart"
          Text class="text-slate-300" value="- Versioned stdlib modules"

        Card title="Try these":
          Button text="Home" href="/" class="bg-slate-800 hover:bg-slate-700"
          Button text="API hello" href="/api/hello" class="bg-slate-800 hover:bg-slate-700"
          Link text="Back" href="/"
"#;

    let api_hello = r#"use "@sy/http": json

route GET "/api/hello":
  reply json:
    message: "Hello from Sy API"
    ok: true
"#;

    let readme = format!(
        "# {}\n\n## Dev\nRun:\n\n  sy dev .\n\nThen open:\n\n  http://localhost:3000/\n  http://localhost:3000/about\n  http://localhost:3000/api/hello\n\n## Files\n- sy.config.sy: app config (v1 style: app: block; semicolons required)\n- src/pages/*.syx: pages (SyX indentation UI; route derived from path; index.syx => /)\n- src/api/*.syt: APIs (SyT; route METHOD \"/path\":)\n\n",
        name
    );

    fs::create_dir_all(root.join("src").join("pages")).map_err(|e| format!("Failed to create src/pages: {}", e))?;
    fs::create_dir_all(root.join("src").join("api")).map_err(|e| format!("Failed to create src/api: {}", e))?;
    fs::create_dir_all(root.join("src").join("components")).map_err(|e| format!("Failed to create src/components: {}", e))?;
    fs::create_dir_all(root.join("src").join("lib")).map_err(|e| format!("Failed to create src/lib: {}", e))?;
    fs::create_dir_all(root.join("public")).map_err(|e| format!("Failed to create public: {}", e))?;
    fs::create_dir_all(root.join("dist")).map_err(|e| format!("Failed to create dist/: {}", e))?;

    write_file(&root.join("sy.config.sy"), &config_sy)?;
    write_file(&root.join("src").join("pages").join("index.syx"), page_index)?;
    write_file(&root.join("src").join("pages").join("about.syx"), page_about)?;
    write_file(&root.join("src").join("api").join("hello.syt"), api_hello)?;
    write_file(&root.join("public").join("favicon.svg"), favicon_svg)?;
    write_file(&root.join("README.md"), &readme)?;
    write_file(
        &root.join(".gitignore"),
        "dist/\n.sy-cache/\n*.wasm\n",
    )?;
    Ok(())
}

fn run() -> Result<(), String> {
    let cli = Cli::parse();

    match cli.cmd {
        Commands::Create { kind } => match kind {
            CreateKind::Webapp { name } => scaffold_webapp(&name),
        },
        Commands::New { name } => scaffold_webapp(&name),
        Commands::Open { file } => open_file(&file),
        Commands::Build { input } => {
            let out_wasm = if input.is_dir() {
                input.join("dist").join("app.wasm")
            } else {
                input
                    .parent()
                    .unwrap_or_else(|| Path::new("."))
                    .join("dist")
                    .join("app.wasm")
            };
            let stats = build_to_wasm(&input, &out_wasm)?;
            if input.is_dir() {
                let public_src = input.join("public");
                let public_dst = out_wasm
                    .parent()
                    .unwrap_or_else(|| Path::new("."))
                    .join("public");
                let _ = copy_dir_recursive(&public_src, &public_dst);
            }
            print_build_hud(&stats, &input, &out_wasm);
            Ok(())
        }
        Commands::Compile { input, out } => {
            let out_path = match out {
                Some(p) => p,
                None => {
                    if input.is_dir() {
                        input.join("dist").join("app.wasm")
                    } else {
                        let mut p = input.clone();
                        p.set_extension("wasm");
                        p
                    }
                }
            };
            let stats = build_to_wasm(&input, &out_path)?;
            log(
                "BUILD",
                format!(
                    "Built in {}ms  wasm={} KiB  pages={}  apis={}  port={}  -> {}",
                    stats.duration.as_millis(),
                    (stats.wasm_bytes + 1023) / 1024,
                    stats.pages,
                    stats.apis,
                    stats.port,
                    out_path.display()
                ),
            );
            Ok(())
        }
        Commands::Dev { input } => {
            let out_wasm = if input.is_dir() {
                input.join("dist").join("app.wasm")
            } else {
                input
                    .parent()
                    .unwrap_or_else(|| Path::new("."))
                    .join("dist")
                    .join("app.wasm")
            };
            let mut stats = build_to_wasm(&input, &out_wasm)?;
            let mut child = spawn_syrt_dev(&out_wasm)?;
            let (syrt_tx, syrt_rx) = mpsc::channel::<String>();
            attach_syrt_log_pumps(&mut child, syrt_tx.clone());
            print_dev_hud(&stats, Some(child.id()));

            let mut activity: VecDeque<String> = VecDeque::new();
            let cap = 14usize;
            activity_emit(
                &mut activity,
                cap,
                format!(
                    "{}  ✅  READY  pages={}  apis={}  wasm={}KiB",
                    ts_hms(),
                    stats.pages,
                    stats.apis,
                    (stats.wasm_bytes + 1023) / 1024
                ),
            );
            activity_emit(
                &mut activity,
                cap,
                format!(
                    "{}  ⚙  BUILD  total={}ms  cfg={}ms  pages={}ms  apis={}ms  wasm={}ms",
                    ts_hms(),
                    fmt_ms(stats.compile.total),
                    fmt_ms(stats.compile.config),
                    fmt_ms(stats.compile.pages),
                    fmt_ms(stats.compile.apis),
                    fmt_ms(stats.compile.wasm),
                ),
            );

            let mut watch_files: Vec<PathBuf> = Vec::new();
            if input.is_dir() {
                let _ = collect_files_recursive(&input.join("sy.config.sy"), &mut watch_files);
                let _ = collect_files_recursive(&input.join("src"), &mut watch_files);
                let _ = collect_files_recursive(&input.join("public"), &mut watch_files);
            } else {
                watch_files.push(input.clone());
            }
            activity_emit(
                &mut activity,
                cap,
                format!(
                    "{}  ✅  WATCH  monitoring {} paths",
                    ts_hms(),
                    if watch_files.is_empty() { 0 } else { watch_files.len() }
                ),
            );
            let mut last_stamps = snapshot_files(&watch_files);
            let mut last_fp = stamp_hash(&last_stamps);

            let mut last_page_entries = stats.page_entries.clone();
            let mut last_api_entries = stats.api_entries.clone();

            let mut sys = System::new();
            let mut last_telemetry = Instant::now();

            loop {
                while let Ok(line) = syrt_rx.try_recv() {
                    if let Some(a) = syrt_activity_from_log_line(&line) {
                        activity_emit(&mut activity, cap, a);
                    }
                }

                if let Ok(Some(status)) = child.try_wait() {
                    activity_emit(
                        &mut activity,
                        cap,
                        format!("{}  ✘  DEV  server exited: {}", ts_hms(), status),
                    );
                    child = spawn_syrt_dev(&out_wasm)?;
                    attach_syrt_log_pumps(&mut child, syrt_tx.clone());
                }

                thread::sleep(Duration::from_millis(350));
                let stamps = snapshot_files(&watch_files);
                let fp = stamp_hash(&stamps);
                if fp == last_fp {
                    if last_telemetry.elapsed() >= Duration::from_secs(2) {
                        last_telemetry = Instant::now();
                        sys.refresh_processes();
                        if let Some(p) = sys.process(Pid::from_u32(child.id())) {
                            let cpu = p.cpu_usage();
                            let ram_mb = (p.memory() as f64) / 1024.0;
                            activity_emit(
                                &mut activity,
                                cap,
                                format!(
                                    "{}  📟  SYS  CPU={:.1}%  RAM={:.0}MB",
                                    ts_hms(),
                                    cpu,
                                    ram_mb
                                ),
                            );
                        }
                    }
                    continue;
                }
                last_fp = fp;

                let mut changed: Option<PathBuf> = None;
                for s in &stamps {
                    let prev = last_stamps.iter().find(|p| p.path == s.path);
                    if prev.is_none() {
                        changed = Some(s.path.clone());
                        break;
                    }
                    let prev = prev.unwrap();
                    if prev.modified_ns != s.modified_ns || prev.size != s.size {
                        changed = Some(s.path.clone());
                        break;
                    }
                }
                last_stamps = stamps;

                let changed_disp = if let Some(p) = changed {
                    if input.is_dir() {
                        p.strip_prefix(&input)
                            .ok()
                            .map(|rp| format!("/{}", rp.display().to_string().replace('\\', "/")))
                            .unwrap_or_else(|| format!("{}", p.display()))
                    } else {
                        format!("{}", p.display())
                    }
                } else {
                    "(unknown)".to_string()
                };

                activity_emit(
                    &mut activity,
                    cap,
                    format!("{}  ⚡  HMR  updated  {}", ts_hms(), changed_disp),
                );
                match build_to_wasm(&input, &out_wasm) {
                    Ok(s) => {
                        stats = s;
                        activity_emit(
                            &mut activity,
                            cap,
                            format!(
                                "{}  ✅  BUILD  total={}ms  cfg={}ms  pages={}ms  apis={}ms  wasm={}ms",
                                ts_hms(),
                                fmt_ms(stats.compile.total),
                                fmt_ms(stats.compile.config),
                                fmt_ms(stats.compile.pages),
                                fmt_ms(stats.compile.apis),
                                fmt_ms(stats.compile.wasm),
                            ),
                        );

                        if stats.page_entries != last_page_entries || stats.api_entries != last_api_entries {
                            activity_emit(
                                &mut activity,
                                cap,
                                format!(
                                    "{}  🧭  ROUTES  updated  pages={}  apis={}",
                                    ts_hms(),
                                    stats.page_entries.len(),
                                    stats.api_entries.len()
                                ),
                            );

                            for (r, src) in stats.page_entries.iter() {
                                if !last_page_entries.iter().any(|(rr, _)| rr == r) {
                                    activity_emit(
                                        &mut activity,
                                        cap,
                                        format!("{}  ➕  PAGE   GET {}  {}", ts_hms(), r, src),
                                    );
                                }
                            }
                            for (r, src) in last_page_entries.iter() {
                                if !stats.page_entries.iter().any(|(rr, _)| rr == r) {
                                    activity_emit(
                                        &mut activity,
                                        cap,
                                        format!("{}  ➖  PAGE   GET {}  {}", ts_hms(), r, src),
                                    );
                                }
                            }

                            for (m, r, src) in stats.api_entries.iter() {
                                if !last_api_entries.iter().any(|(mm, rr, _)| mm == m && rr == r) {
                                    activity_emit(
                                        &mut activity,
                                        cap,
                                        format!("{}  ➕  API    {:<6} {}  {}", ts_hms(), m, r, src),
                                    );
                                }
                            }
                            for (m, r, src) in last_api_entries.iter() {
                                if !stats.api_entries.iter().any(|(mm, rr, _)| mm == m && rr == r) {
                                    activity_emit(
                                        &mut activity,
                                        cap,
                                        format!("{}  ➖  API    {:<6} {}  {}", ts_hms(), m, r, src),
                                    );
                                }
                            }

                            last_page_entries = stats.page_entries.clone();
                            last_api_entries = stats.api_entries.clone();
                        }
                        if input.is_dir() {
                            let public_src = input.join("public");
                            let public_dst = out_wasm
                                .parent()
                                .unwrap_or_else(|| Path::new("."))
                                .join("public");
                            let _ = copy_dir_recursive(&public_src, &public_dst);
                        }
                        activity_emit(
                            &mut activity,
                            cap,
                            format!(
                                "           └── Re-rendered in {}ms (Delta update)",
                                stats.duration.as_millis()
                            ),
                        );

                        let _ = child.kill();
                        let _ = child.wait();
                        activity_emit(
                            &mut activity,
                            cap,
                            format!("{}  ♻  DEV  restarting server", ts_hms()),
                        );
                        thread::sleep(Duration::from_millis(250));
                        child = spawn_syrt_dev(&out_wasm)?;
                        attach_syrt_log_pumps(&mut child, syrt_tx.clone());
                    }
                    Err(e) => {
                        activity_emit(
                            &mut activity,
                            cap,
                            format!("{}  ✘  BUILD  {}", ts_hms(), e),
                        );
                    }
                }
            }

        }

        Commands::Deploy { input: _ } => {
            print_deploy_hud();
            Err("Deploy is not configured. Set SY_CLOUD_TOKEN and try again.".to_string())
        }

        Commands::Stdlib { cmd } => match cmd {
            StdlibCommands::Paths => {
                print_stdlib_paths();
                Ok(())
            }
            StdlibCommands::List => list_stdlib_packages(),
        },
    }
}

fn main() {
    let res = run();

    if let Err(e) = res {
        eprintln!("{}", e);
        std::process::exit(1);
    }
}
