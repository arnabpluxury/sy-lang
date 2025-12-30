use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt;
use std::fs;
use std::path::MAIN_SEPARATOR;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub struct CompileError {
    pub message: String,
    pub line: Option<usize>,
}

#[derive(Debug, Clone)]
pub struct CompileTimings {
    pub config: Duration,
    pub pages: Duration,
    pub apis: Duration,
    pub wasm: Duration,
    pub total: Duration,
    pub page_files: Vec<PathBuf>,
    pub api_files: Vec<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct CompileOutput {
    pub wasm: Vec<u8>,
    pub timings: CompileTimings,
}

fn split_stdlib_module_spec(spec: &str) -> (String, Option<String>) {
    let s = spec.trim();
    if s.is_empty() {
        return ("".to_string(), None);
    }

    let Some(pos) = s.rfind('@') else {
        return (s.to_string(), None);
    };
    if pos == 0 {
        return (s.to_string(), None);
    }

    let name = s[..pos].trim().to_string();
    let ver = s[pos + 1..].trim().to_string();
    if ver.is_empty() || ver.eq_ignore_ascii_case("latest") {
        return (name, None);
    }
    (name, Some(ver))
}

#[derive(Debug, Deserialize)]
struct SyModuleJson {
    name: String,
    version: String,
    #[serde(default)]
    exports: Vec<String>,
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

fn resolve_stdlib_module(module: &str, line_no: usize) -> Result<SyModuleJson, CompileError> {
    let (module_name, pinned_version) = split_stdlib_module_spec(module);
    let module_name = module_name.trim();
    if module_name.is_empty() {
        return err("Module name is missing.", Some(line_no));
    }

    let parts: Vec<&str> = module_name
        .split(|c| c == '/' || c == MAIN_SEPARATOR)
        .filter(|s| !s.trim().is_empty())
        .collect();

    if parts.is_empty() {
        return err("Module name is missing.", Some(line_no));
    }

    let paths = sy_stdlib_search_paths();
    for base in &paths {
        let mut module_dir = base.clone();
        for seg in &parts {
            module_dir.push(seg);
        }

        let module_json_path = if let Some(ver) = pinned_version.as_deref() {
            module_dir.join(ver).join("module.json")
        } else {
            let latest_path = module_dir.join("latest");
            if !latest_path.is_file() {
                continue;
            }
            let latest = match fs::read_to_string(&latest_path) {
                Ok(s) => s.trim().to_string(),
                Err(_) => continue,
            };
            if latest.is_empty() {
                continue;
            }
            module_dir.join(&latest).join("module.json")
        };

        if !module_json_path.is_file() {
            continue;
        }
        let json = fs::read_to_string(&module_json_path).map_err(|e| CompileError {
            message: format!(
                "Failed to read module metadata {}: {}",
                module_json_path.display(),
                e
            ),
            line: Some(line_no),
        })?;
        let mj: SyModuleJson = serde_json::from_str(&json).map_err(|e| CompileError {
            message: format!(
                "Invalid module metadata JSON {}: {}",
                module_json_path.display(),
                e
            ),
            line: Some(line_no),
        })?;
        return Ok(mj);
    }

    err(
        format!(
            "Module not found: {} (searched: {})",
            module_name,
            paths
                .iter()
                .map(|p| p.display().to_string())
                .collect::<Vec<_>>()
                .join("; ")
        ),
        Some(line_no),
    )
}

fn validate_use_stmt(stmt: &str, line_no: usize) -> Result<(), CompileError> {
    let stmt = stmt.trim();
    if !stmt.starts_with("use ") {
        return err("Expected use statement.", Some(line_no));
    }
    let rest = stmt.strip_prefix("use").unwrap().trim();
    let (module, tail) = parse_quoted(rest, line_no)?;
    let tail = tail.trim();

    let mut requested: Vec<String> = Vec::new();
    if !tail.is_empty() {
        let Some(list) = tail.strip_prefix(':') else {
            return err("Expected ':' after module in use statement.", Some(line_no));
        };
        for raw in list.split(',') {
            let item = raw.trim();
            if item.is_empty() {
                continue;
            }
            requested.push(item.to_string());
        }
    }

    if module.starts_with("@sy/") {
        let (_, pinned_version) = split_stdlib_module_spec(&module);
        let mj = resolve_stdlib_module(&module, line_no)?;
        if let Some(v) = pinned_version.as_deref() {
            if mj.version != v {
                return err(
                    format!(
                        "Module '{}' resolved to version '{}' but '{}' was requested.",
                        mj.name, mj.version, v
                    ),
                    Some(line_no),
                );
            }
        }
        if !requested.is_empty() {
            for r in &requested {
                if !mj.exports.iter().any(|e| e == r) {
                    return err(
                        format!(
                            "Module '{}' does not export '{}' (available: {}).",
                            mj.name,
                            r,
                            mj.exports.join(", ")
                        ),
                        Some(line_no),
                    );
                }
            }
        }
        return Ok(());
    }

    err(
        "Only stdlib modules starting with '@sy/' are supported in v1.",
        Some(line_no),
    )
}

impl fmt::Display for CompileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(line) = self.line {
            write!(f, "Sy compile error (line {}): {}", line, self.message)
        } else {
            write!(f, "Sy compile error: {}", self.message)
        }
    }
}

impl std::error::Error for CompileError {}

#[derive(Debug, Clone)]
struct Line {
    indent: usize,
    text: String,
    line_no: usize,
}

fn err<T>(message: impl Into<String>, line: Option<usize>) -> Result<T, CompileError> {
    Err(CompileError {
        message: message.into(),
        line,
    })
}

fn strip_trailing_dot(s: &str) -> &str {
    let s = s.trim();
    if let Some(rest) = s.strip_suffix('.') {
        rest.trim()
    } else {
        s
    }
}

fn parse_quoted(s: &str, line_no: usize) -> Result<(String, &str), CompileError> {
    let s = s.trim_start();
    if !s.starts_with('"') {
        return err("Expected a quoted string (\"...\")", Some(line_no));
    }

    let mut out = String::new();
    let mut iter = s[1..].char_indices().peekable();
    while let Some((pos, ch)) = iter.next() {
        match ch {
            '"' => {
                let rest = &s[pos + 2..];
                return Ok((out, rest));
            }
            '\\' => {
                let Some((_, esc)) = iter.next() else {
                    return err("Unterminated escape sequence", Some(line_no));
                };
                match esc {
                    '"' => out.push('"'),
                    '\\' => out.push('\\'),
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    other => out.push(other),
                }
            }
            other => out.push(other),
        }
    }

    err("Unterminated string literal", Some(line_no))
}

fn tokenize_lines(src: &str) -> Result<Vec<Line>, CompileError> {
    let mut out = Vec::new();
    for (i, raw) in src.lines().enumerate() {
        let line_no = i + 1;
        if raw.contains('\t') {
            return err("Tabs are not allowed; use spaces.", Some(line_no));
        }

        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.starts_with('#') {
            continue;
        }

        let indent = raw.len() - raw.trim_start_matches(' ').len();
        out.push(Line {
            indent,
            text: trimmed.to_string(),
            line_no,
        });
    }
    Ok(out)
}

#[derive(Debug, Serialize)]
pub struct Manifest {
    pub app_name: String,
    pub port: u16,
    pub tailwind: bool,
    pub api_proxy: Option<String>,
    pub pages: Vec<RoutePage>,
    pub apis: Vec<RouteApi>,
}

#[derive(Debug, Serialize)]
pub struct RoutePage {
    pub route: String,
    pub html: String,
    pub runtime: Option<SyxRuntimePage>,
}

#[derive(Debug, Serialize)]
pub struct RouteApi {
    pub method: String,
    pub route: String,
    pub content_type: String,
    pub body: String,
}

#[derive(Debug, Clone)]
struct Config {
    app_name: String,
    port: u16,
    tailwind: bool,
    api_proxy: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SyxRuntimePage {
    pub title: Option<String>,
    pub state: Vec<(String, i64)>,
    pub fns: Vec<SyxFn>,
    pub view: Vec<UiNode>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SyxFn {
    pub name: String,
    pub body: Vec<SyxStmt>,
}

#[derive(Debug, Clone, Serialize)]
pub enum SyxStmt {
    SetConst { var: String, value: i64 },
    AddConst { var: String, value: i64 },
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn wrap_html_document(app_name: &str, title: Option<&str>, body: &str, tailwind: bool) -> String {
    let title_s = title.unwrap_or("");
    let has_title = !title_s.trim().is_empty();
    let doc_title = if has_title { title_s } else { app_name };

    let tw = if tailwind {
        "<script src=\"https://cdn.tailwindcss.com\"></script>"
    } else {
        ""
    };

    let body_open = if tailwind {
        "<body class=\"min-h-screen bg-slate-950 text-slate-100\"><div class=\"mx-auto w-full max-w-6xl px-6 py-10\">"
    } else {
        "<body>"
    };

    let body_close = if tailwind { "</div></body>" } else { "</body>" };

    let style = if tailwind {
        "body{font-family:system-ui,Segoe UI,Roboto,Arial,sans-serif;line-height:1.5}h1{margin-bottom:12px}p{margin-top:10px}"
    } else {
        "body{font-family:system-ui,Segoe UI,Roboto,Arial,sans-serif;margin:40px;line-height:1.5}h1{margin-bottom:12px}p{margin-top:10px}"
    };

    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><title>{}</title>{}<style>{}</style></head>{}{}{}</html>",
        html_escape(doc_title),
        tw,
        style,
        body_open,
        body,
        body_close
    )
}

fn page_to_html(
    app_name: &str,
    title: Option<&str>,
    texts: &[String],
    html_blocks: &[String],
    tailwind: bool,
) -> String {
    let title_s = title.unwrap_or("");
    let has_title = !title_s.trim().is_empty();

    let mut body = String::new();

    for h in html_blocks {
        body.push_str(h);
    }

    let show_h1 = if title.is_some() { has_title } else { true };
    if show_h1 {
        let h1_class = if tailwind {
            " class=\"mt-10 text-4xl font-bold tracking-tight\""
        } else {
            ""
        };
        let h1_text = if has_title { title_s } else { app_name };
        body.push_str(&format!("<h1{}>{}</h1>", h1_class, html_escape(h1_text)));
    }

    let p_class = if tailwind {
        " class=\"mt-4 text-slate-300\""
    } else {
        ""
    };
    for t in texts {
        body.push_str(&format!("<p{}>{}</p>", p_class, html_escape(t)));
    }

    wrap_html_document(app_name, title, &body, tailwind)
}

fn parse_config_v0(lines: &[Line]) -> Result<Config, CompileError> {
    let mut app_name = "Sy App".to_string();
    let mut port: u16 = 3000;
    let mut tailwind = false;
    let api_proxy: Option<String> = None;

    for line in lines {
        if line.indent != 0 {
            return err("Top-level statements must not be indented.", Some(line.line_no));
        }
        let t = line.text.as_str();
        if t.starts_with("AppName") {
            let rest = strip_trailing_dot(t.strip_prefix("AppName").unwrap());
            let (name, tail) = parse_quoted(rest, line.line_no)?;
            if !strip_trailing_dot(tail).is_empty() {
                return err("Unexpected tokens after AppName string.", Some(line.line_no));
            }
            app_name = name;
            continue;
        }
        if t.starts_with("Port") {
            let rest = strip_trailing_dot(t.strip_prefix("Port").unwrap()).trim();
            let num_str = rest
                .split_whitespace()
                .next()
                .ok_or_else(|| CompileError {
                    message: "Expected a port number after Port".into(),
                    line: Some(line.line_no),
                })?;
            port = num_str.parse().map_err(|_| CompileError {
                message: "Invalid port number".into(),
                line: Some(line.line_no),
            })?;
            continue;
        }
        if t.starts_with("Tailwind") {
            let rest = strip_trailing_dot(t.strip_prefix("Tailwind").unwrap()).trim();
            if rest.eq_ignore_ascii_case("on") {
                tailwind = true;
                continue;
            }
            if rest.eq_ignore_ascii_case("off") {
                tailwind = false;
                continue;
            }
            return err("Tailwind must be On or Off.", Some(line.line_no));
        }

        return err("Unknown config statement.", Some(line.line_no));
    }

    Ok(Config {
        app_name,
        port,
        tailwind,
        api_proxy,
    })
}

fn parse_config_v1(lines: &[Line]) -> Result<Config, CompileError> {
    let mut app_name = "Sy App".to_string();
    let mut port: u16 = 3000;
    let mut tailwind = false;
    let mut api_proxy: Option<String> = None;

    let mut i = 0usize;
    while i < lines.len() {
        let line = &lines[i];
        if line.indent != 0 {
            return err("Top-level statements must not be indented.", Some(line.line_no));
        }
        let t = line.text.trim();
        if t.starts_with("app") {
            let rest = t.strip_prefix("app").unwrap_or("").trim_start();
            let rest = rest.strip_prefix(':').unwrap_or(rest).trim_start();
            let _ = rest;

            i += 1;
            let base_indent = match lines.get(i) {
                Some(n) if n.indent > 0 => n.indent,
                _ => return err("app block must be indented.", Some(line.line_no)),
            };

            while i < lines.len() {
                let ln = &lines[i];
                if ln.indent < base_indent {
                    break;
                }
                if ln.indent != base_indent {
                    return err("Nested indentation is not supported in config yet.", Some(ln.line_no));
                }

                let mut stmt = ln.text.trim().to_string();
                if stmt == "{" || stmt == "}" || stmt == "};" {
                    i += 1;
                    continue;
                }
                if stmt.ends_with('{') || stmt.ends_with("};") {
                    i += 1;
                    continue;
                }

                if !stmt.ends_with(';') {
                    return err("Config lines must end with ';'", Some(ln.line_no));
                }
                stmt.pop();
                let stmt = stmt.trim();

                let Some((key, value)) = stmt.split_once(':') else {
                    return err("Expected config field like key: value;", Some(ln.line_no));
                };
                let key = key.trim();
                let value = value.trim();

                match key {
                    "name" => {
                        let (v, tail) = parse_quoted(value, ln.line_no)?;
                        if !tail.trim().is_empty() {
                            return err("Unexpected tokens after name string.", Some(ln.line_no));
                        }
                        app_name = v;
                    }
                    "port" => {
                        let num_str = value
                            .split_whitespace()
                            .next()
                            .ok_or_else(|| CompileError {
                                message: "Expected a port number".into(),
                                line: Some(ln.line_no),
                            })?;
                        port = num_str.parse().map_err(|_| CompileError {
                            message: "Invalid port number".into(),
                            line: Some(ln.line_no),
                        })?;
                    }
                    "tailwind" => {
                        if value.eq_ignore_ascii_case("on") || value.eq_ignore_ascii_case("true") {
                            tailwind = true;
                        } else if value.eq_ignore_ascii_case("off") || value.eq_ignore_ascii_case("false") {
                            tailwind = false;
                        } else {
                            return err("tailwind must be on/off", Some(ln.line_no));
                        }
                    }
                    "api_proxy" => {
                        let (v, tail) = parse_quoted(value, ln.line_no)?;
                        if !tail.trim().is_empty() {
                            return err("Unexpected tokens after api_proxy string.", Some(ln.line_no));
                        }
                        api_proxy = Some(v);
                    }
                    _ => {
                        return err("Unknown config field.", Some(ln.line_no));
                    }
                }

                i += 1;
            }

            return Ok(Config {
                app_name,
                port,
                tailwind,
                api_proxy,
            });
        }

        i += 1;
    }

    err("Missing app: block in config.", None)
}

fn parse_config(src: &str) -> Result<Config, CompileError> {
    let lines = tokenize_lines(src)?;
    let looks_like_v1 = lines
        .iter()
        .any(|l| l.indent == 0 && l.text.trim_start().starts_with("app"));
    if looks_like_v1 {
        parse_config_v1(&lines)
    } else {
        parse_config_v0(&lines)
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct UiNode {
    name: String,
    attrs: Vec<(String, String)>,
    children: Vec<UiNode>,
    line_no: usize,
}

fn parse_ident_prefix(s: &str) -> (&str, &str) {
    let s = s.trim_start();
    let mut end = 0usize;
    for (i, ch) in s.char_indices() {
        if ch.is_alphanumeric() || ch == '_' || ch == '-' {
            end = i + ch.len_utf8();
        } else {
            break;
        }
    }
    (&s[..end], &s[end..])
}

fn parse_attr_value(s: &str, line_no: usize) -> Result<(String, &str), CompileError> {
    let s = s.trim_start();
    if s.starts_with('"') {
        let (v, tail) = parse_quoted(s, line_no)?;
        return Ok((v, tail));
    }
    let mut end = 0usize;
    for (i, ch) in s.char_indices() {
        if ch.is_whitespace() {
            break;
        }
        end = i + ch.len_utf8();
    }
    Ok((s[..end].to_string(), &s[end..]))
}

fn parse_ui_node_line(s: &str, line_no: usize) -> Result<(String, Vec<(String, String)>, bool), CompileError> {
    let s = s.trim();
    let has_children = s.ends_with(':');
    let s = if has_children { s.strip_suffix(':').unwrap().trim_end() } else { s };

    let (name, mut rest) = parse_ident_prefix(s);
    if name.is_empty() {
        return err("Expected a UI element name.", Some(line_no));
    }

    let mut attrs: Vec<(String, String)> = Vec::new();
    loop {
        rest = rest.trim_start();
        if rest.is_empty() {
            break;
        }
        let (key, tail) = parse_ident_prefix(rest);
        if key.is_empty() {
            return err("Expected attribute name.", Some(line_no));
        }
        let mut tail = tail.trim_start();
        if !tail.starts_with('=') {
            return err("Expected '=' after attribute name.", Some(line_no));
        }
        tail = &tail[1..];
        let (val, tail2) = parse_attr_value(tail, line_no)?;
        attrs.push((key.to_string(), val));
        rest = tail2;
    }

    Ok((name.to_string(), attrs, has_children))
}

fn parse_ui_nodes(lines: &[Line], mut i: usize, parent_indent: usize) -> Result<(Vec<UiNode>, usize), CompileError> {
    let mut nodes: Vec<UiNode> = Vec::new();
    while i < lines.len() {
        let ln = &lines[i];
        if ln.indent < parent_indent {
            break;
        }
        if ln.indent != parent_indent {
            return err("Unexpected indentation in view.", Some(ln.line_no));
        }

        let (name, attrs, has_children) = parse_ui_node_line(&ln.text, ln.line_no)?;
        i += 1;

        let mut children: Vec<UiNode> = Vec::new();
        if has_children {
            if let Some(next) = lines.get(i) {
                if next.indent > parent_indent {
                    let child_indent = next.indent;
                    let (c, ni) = parse_ui_nodes(lines, i, child_indent)?;
                    children = c;
                    i = ni;
                }
            }
        }

        nodes.push(UiNode {
            name,
            attrs,
            children,
            line_no: ln.line_no,
        });
    }

    Ok((nodes, i))
}

fn ui_attr<'a>(attrs: &'a [(String, String)], key: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(key))
        .map(|(_, v)| v.as_str())
}

fn render_ui_nodes(nodes: &[UiNode], tailwind: bool, state: Option<&HashMap<String, i64>>) -> String {
    let mut out = String::new();
    for n in nodes {
        out.push_str(&render_ui_node(n, tailwind, state));
    }
    out
}

fn render_ui_node(n: &UiNode, tailwind: bool, state: Option<&HashMap<String, i64>>) -> String {
    let cls = ui_attr(&n.attrs, "class").unwrap_or("");
    let name_lower = n.name.to_ascii_lowercase();

    if n.name.eq_ignore_ascii_case("Text") {
        let prefix = ui_attr(&n.attrs, "prefix").unwrap_or("");
        let value = ui_attr(&n.attrs, "value")
            .or_else(|| ui_attr(&n.attrs, "text"))
            .unwrap_or("");
        let resolved = if let Some(st) = state {
            if let Some(v) = st.get(value) {
                format!("{}{}", prefix, v)
            } else {
                format!("{}{}", prefix, value)
            }
        } else {
            format!("{}{}", prefix, value)
        };
        if cls.is_empty() {
            return format!("<p>{}</p>", html_escape(&resolved));
        }
        return format!(
            "<p class=\"{}\">{}</p>",
            html_escape(cls),
            html_escape(&resolved)
        );
    }

    if n.name.eq_ignore_ascii_case("Button") {
        let text = ui_attr(&n.attrs, "text")
            .or_else(|| ui_attr(&n.attrs, "value"))
            .unwrap_or("Button");
        let on_click = ui_attr(&n.attrs, "onClick").or_else(|| ui_attr(&n.attrs, "onclick"));
        let default_class = if tailwind {
            "inline-flex items-center justify-center rounded-md bg-indigo-600 px-4 py-2 text-sm font-semibold text-white hover:bg-indigo-500"
        } else {
            ""
        };
        let class_attr = if cls.is_empty() { default_class } else { cls };
        if let Some(href) = ui_attr(&n.attrs, "href") {
            return format!(
                "<a href=\"{}\" class=\"{}\">{}</a>",
                html_escape(href),
                html_escape(class_attr),
                html_escape(text)
            );
        }
        if let Some(handler) = on_click {
            return format!(
                "<button type=\"button\" class=\"{}\" data-sy-click=\"{}\">{}</button>",
                html_escape(class_attr),
                html_escape(handler),
                html_escape(text)
            );
        }
        return format!(
            "<button type=\"button\" class=\"{}\" disabled>{}</button>",
            html_escape(class_attr),
            html_escape(text)
        )
    }

    if n.name.eq_ignore_ascii_case("Link") {
        let text = ui_attr(&n.attrs, "text")
            .or_else(|| ui_attr(&n.attrs, "value"))
            .unwrap_or("Link");
        let href = ui_attr(&n.attrs, "href").unwrap_or("/");
        let default_class = if tailwind {
            "text-slate-200 underline decoration-slate-600 underline-offset-4 hover:text-white"
        } else {
            ""
        };
        let class_attr = if cls.is_empty() { default_class } else { cls };
        if class_attr.is_empty() {
            return format!("<a href=\"{}\">{}</a>", html_escape(href), html_escape(text));
        }
        return format!(
            "<a href=\"{}\" class=\"{}\">{}</a>",
            html_escape(href),
            html_escape(class_attr),
            html_escape(text)
        );
    }

    if n.name.eq_ignore_ascii_case("Badge") {
        let text = ui_attr(&n.attrs, "text")
            .or_else(|| ui_attr(&n.attrs, "value"))
            .unwrap_or("Badge");
        let default_class = if tailwind {
            "inline-flex items-center rounded-full border border-slate-800 bg-slate-900/60 px-2 py-1 text-xs font-medium text-slate-200"
        } else {
            ""
        };
        let class_attr = if cls.is_empty() { default_class } else { cls };
        if class_attr.is_empty() {
            return format!("<span>{}</span>", html_escape(text));
        }
        return format!(
            "<span class=\"{}\">{}</span>",
            html_escape(class_attr),
            html_escape(text)
        );
    }

    if n.name.eq_ignore_ascii_case("Code") {
        let value = ui_attr(&n.attrs, "value")
            .or_else(|| ui_attr(&n.attrs, "text"))
            .unwrap_or("");
        let resolved = if let Some(st) = state {
            if let Some(v) = st.get(value) {
                v.to_string()
            } else {
                value.to_string()
            }
        } else {
            value.to_string()
        };
        let default_class = if tailwind {
            "rounded-md border border-slate-800 bg-black/40 px-2 py-1 font-mono text-sm text-slate-100"
        } else {
            ""
        };
        let class_attr = if cls.is_empty() { default_class } else { cls };
        if class_attr.is_empty() {
            return format!("<code>{}</code>", html_escape(&resolved));
        }
        return format!(
            "<code class=\"{}\">{}</code>",
            html_escape(class_attr),
            html_escape(&resolved)
        );
    }

    if n.name.eq_ignore_ascii_case("Card") {
        let title = ui_attr(&n.attrs, "title");
        let outer_class = if tailwind {
            "mt-6 rounded-xl border border-slate-800 bg-slate-900/40 p-6"
        } else {
            ""
        };
        let mut body = String::new();
        if let Some(t) = title {
            if tailwind {
                body.push_str(&format!(
                    "<div class=\"text-lg font-semibold\">{}</div>",
                    html_escape(t)
                ));
            } else {
                body.push_str(&format!("<div><strong>{}</strong></div>", html_escape(t)));
            }
        }
        body.push_str(&render_ui_nodes(&n.children, tailwind, state));
        let class_attr = if cls.is_empty() { outer_class } else { cls };
        if class_attr.is_empty() {
            return format!("<div>{}</div>", body);
        }
        return format!("<div class=\"{}\">{}</div>", html_escape(class_attr), body);
    }

    if n.name.eq_ignore_ascii_case("Layout") {
        let default_class = if tailwind { "" } else { "" };
        let class_attr = if cls.is_empty() { default_class } else { cls };
        let inner = render_ui_nodes(&n.children, tailwind, state);
        if class_attr.is_empty() {
            return format!("<div>{}</div>", inner);
        }
        return format!("<div class=\"{}\">{}</div>", html_escape(class_attr), inner);
    }

    if !name_lower.is_empty() && name_lower == n.name {
        let inner = render_ui_nodes(&n.children, tailwind, state);
        if cls.is_empty() {
            return format!("<{}>{}</{}>", name_lower, inner, name_lower);
        }
        return format!(
            "<{} class=\"{}\">{}</{}>",
            name_lower,
            html_escape(cls),
            inner,
            name_lower
        );
    }

    let inner = render_ui_nodes(&n.children, tailwind, state);
    if cls.is_empty() {
        format!("<div data-sy=\"{}\">{}</div>", html_escape(&n.name), inner)
    } else {
        format!(
            "<div data-sy=\"{}\" class=\"{}\">{}</div>",
            html_escape(&n.name),
            html_escape(cls),
            inner
        )
    }
}

fn parse_syx_page_file(src: &str) -> Result<SyxRuntimePage, CompileError> {
    let lines = tokenize_lines(src)?;

    let mut i = 0usize;
    while i < lines.len() {
        let line = &lines[i];
        if line.indent != 0 {
            return err("Top-level statements must not be indented.", Some(line.line_no));
        }
        let t = line.text.trim();
        if t.starts_with("use ") {
            validate_use_stmt(t, line.line_no)?;
            i += 1;
            continue;
        }
        if t.starts_with("page ") {
            if !t.ends_with(':') {
                return err("page declaration must end with ':'", Some(line.line_no));
            }
            i += 1;
            let base_indent = match lines.get(i) {
                Some(n) if n.indent > 0 => n.indent,
                _ => return err("page block must be indented.", Some(line.line_no)),
            };

            let mut title: Option<String> = None;
            let mut view_nodes: Vec<UiNode> = Vec::new();
            let mut state: Vec<(String, i64)> = Vec::new();
            let mut fns: Vec<SyxFn> = Vec::new();

            while i < lines.len() {
                let ln = &lines[i];
                if ln.indent < base_indent {
                    break;
                }
                if ln.indent != base_indent {
                    return err("Nested indentation is not supported at this level.", Some(ln.line_no));
                }
                let stmt = ln.text.trim();
                if stmt.starts_with("state ") {
                    let rest = stmt.strip_prefix("state").unwrap().trim();
                    let Some((lhs, rhs)) = rest.split_once('=') else {
                        return err("state must be like: state name = 0", Some(ln.line_no));
                    };
                    let name = lhs.trim();
                    if name.is_empty() {
                        return err("state name is missing", Some(ln.line_no));
                    }
                    let val_str = rhs.trim();
                    let value: i64 = val_str.parse().map_err(|_| CompileError {
                        message: "state value must be an integer (v1)".into(),
                        line: Some(ln.line_no),
                    })?;
                    state.push((name.to_string(), value));
                    i += 1;
                    continue;
                }
                if stmt.starts_with("fn ") {
                    if !stmt.ends_with(':') {
                        return err("fn must end with ':'", Some(ln.line_no));
                    }
                    let fn_name = stmt
                        .strip_prefix("fn")
                        .unwrap()
                        .trim()
                        .strip_suffix(':')
                        .unwrap()
                        .trim();
                    if fn_name.is_empty() {
                        return err("fn name is missing", Some(ln.line_no));
                    }
                    i += 1;
                    let fn_indent = match lines.get(i) {
                        Some(n) if n.indent > base_indent => n.indent,
                        _ => return err("fn block must be indented.", Some(ln.line_no)),
                    };
                    let mut body: Vec<SyxStmt> = Vec::new();
                    while i < lines.len() {
                        let b = &lines[i];
                        if b.indent < fn_indent {
                            break;
                        }
                        if b.indent != fn_indent {
                            return err("Unexpected indentation in fn body.", Some(b.line_no));
                        }

                        let stmt = b.text.trim();
                        let Some((lhs, rhs)) = stmt.split_once('=') else {
                            return err("Expected assignment in fn body.", Some(b.line_no));
                        };
                        let var = lhs.trim();
                        let rhs = rhs.trim();
                        if var.is_empty() {
                            return err("Assignment missing variable name.", Some(b.line_no));
                        }

                        if let Ok(v) = rhs.parse::<i64>() {
                            body.push(SyxStmt::SetConst {
                                var: var.to_string(),
                                value: v,
                            });
                            i += 1;
                            continue;
                        }

                        if let Some((a, tail)) = rhs.split_once('+') {
                            let a = a.trim();
                            let tail = tail.trim();
                            if a != var {
                                return err("Only 'x = x + N' is supported in v1.", Some(b.line_no));
                            }
                            let n: i64 = tail.parse().map_err(|_| CompileError {
                                message: "Expected integer after '+'".into(),
                                line: Some(b.line_no),
                            })?;
                            body.push(SyxStmt::AddConst {
                                var: var.to_string(),
                                value: n,
                            });
                            i += 1;
                            continue;
                        }
                        if let Some((a, tail)) = rhs.split_once('-') {
                            let a = a.trim();
                            let tail = tail.trim();
                            if a != var {
                                return err("Only 'x = x - N' is supported in v1.", Some(b.line_no));
                            }
                            let n: i64 = tail.parse().map_err(|_| CompileError {
                                message: "Expected integer after '-'".into(),
                                line: Some(b.line_no),
                            })?;
                            body.push(SyxStmt::AddConst {
                                var: var.to_string(),
                                value: -n,
                            });
                            i += 1;
                            continue;
                        }

                        return err("Unsupported expression in fn body (v1).", Some(b.line_no));
                    }
                    fns.push(SyxFn {
                        name: fn_name.to_string(),
                        body,
                    });
                    continue;
                }
                if stmt == "view:" {
                    i += 1;
                    if let Some(next) = lines.get(i) {
                        if next.indent <= base_indent {
                            return err("view block must be indented.", Some(ln.line_no));
                        }
                        let (nodes, ni) = parse_ui_nodes(&lines, i, next.indent)?;
                        view_nodes = nodes;
                        i = ni;
                        continue;
                    }
                    return err("view block must not be empty.", Some(ln.line_no));
                }

                return err("Unknown page statement.", Some(ln.line_no));
            }

            if let Some(first) = view_nodes.first() {
                if first.name.eq_ignore_ascii_case("Layout") {
                    if let Some(t) = ui_attr(&first.attrs, "title") {
                        title = Some(t.to_string());
                    }
                }
            }

            return Ok(SyxRuntimePage {
                title,
                state,
                fns,
                view: view_nodes,
            });
        }

        return err("Expected a page declaration.", Some(line.line_no));
    }

    err("Expected a page declaration.", None)
}

fn syx_runtime_script() -> &'static str {
    r#"<script>(function(){function b(){document.querySelectorAll('[data-sy-click]').forEach(function(x){x.addEventListener('click',async function(){var f=x.getAttribute('data-sy-click')||'';var r=window.location.pathname||'/';try{var u='/__sy/event?route='+encodeURIComponent(r)+'&fn='+encodeURIComponent(f);var res=await fetch(u,{method:'POST'});var h=await res.text();document.open();document.write(h);document.close();}catch(e){console.error(e);}});});}if(document.readyState==='loading'){document.addEventListener('DOMContentLoaded',b);}else{b();}})();</script>"#
}

fn parse_syt_api_file(src: &str) -> Result<(String, String, String, String), CompileError> {
    let lines = tokenize_lines(src)?;

    let mut i = 0usize;
    while i < lines.len() {
        let line = &lines[i];
        if line.indent != 0 {
            return err("Top-level statements must not be indented.", Some(line.line_no));
        }
        let t = line.text.trim();
        if t.starts_with("use ") {
            validate_use_stmt(t, line.line_no)?;
            i += 1;
            continue;
        }

        if t.starts_with("route ") {
            if !t.ends_with(':') {
                return err("route must end with ':'", Some(line.line_no));
            }
            let t = t.strip_suffix(':').unwrap().trim();
            let rest = t.strip_prefix("route").unwrap().trim();
            let mut parts = rest.splitn(2, ' ');
            let method = parts.next().unwrap_or("").trim();
            let after_method = parts.next().unwrap_or("").trim();
            if method.is_empty() {
                return err("Expected HTTP method after route.", Some(line.line_no));
            }
            let (path, tail) = parse_quoted(after_method, line.line_no)?;
            if !tail.trim().is_empty() {
                return err("Unexpected tokens after route path.", Some(line.line_no));
            }

            i += 1;
            let base_indent = match lines.get(i) {
                Some(n) if n.indent > 0 => n.indent,
                _ => return err("route block must be indented.", Some(line.line_no)),
            };

            let mut content_type = "text/plain; charset=utf-8".to_string();
            let mut body = "".to_string();

            while i < lines.len() {
                let ln = &lines[i];
                if ln.indent < base_indent {
                    break;
                }
                if ln.indent != base_indent {
                    return err("Nested indentation is not supported at this level.", Some(ln.line_no));
                }

                let stmt = ln.text.trim();
                if stmt.starts_with("reply ") {
                    let rest = stmt.strip_prefix("reply").unwrap().trim();
                    if !rest.ends_with(':') {
                        return err("reply must end with ':' (example: reply json:)", Some(ln.line_no));
                    }
                    let kind = rest.strip_suffix(':').unwrap().trim();
                    if kind.is_empty() {
                        return err("Expected reply kind (json/text/html)", Some(ln.line_no));
                    }

                    if kind.eq_ignore_ascii_case("json") {
                        i += 1;
                        let map_indent = match lines.get(i) {
                            Some(n) if n.indent > base_indent => n.indent,
                            _ => return err("reply json block must be indented.", Some(ln.line_no)),
                        };

                        let mut obj = serde_json::Map::new();
                        while i < lines.len() {
                            let kv = &lines[i];
                            if kv.indent < map_indent {
                                break;
                            }
                            if kv.indent != map_indent {
                                return err("Unexpected indentation in reply json.", Some(kv.line_no));
                            }
                            let Some((k, v)) = kv.text.split_once(':') else {
                                return err("Expected key: value", Some(kv.line_no));
                            };
                            let k = k.trim();
                            let mut v = v.trim();
                            if v.ends_with(';') {
                                v = v.strip_suffix(';').unwrap().trim_end();
                            }
                            let val = if v.starts_with('"') {
                                let (s, tail) = parse_quoted(v, kv.line_no)?;
                                if !tail.trim().is_empty() {
                                    return err("Unexpected tokens after string.", Some(kv.line_no));
                                }
                                serde_json::Value::String(s)
                            } else if v.eq_ignore_ascii_case("true") {
                                serde_json::Value::Bool(true)
                            } else if v.eq_ignore_ascii_case("false") {
                                serde_json::Value::Bool(false)
                            } else if let Ok(n) = v.parse::<i64>() {
                                serde_json::Value::Number(n.into())
                            } else {
                                return err("Only string/bool/int values are supported in reply json for now.", Some(kv.line_no));
                            };
                            obj.insert(k.to_string(), val);
                            i += 1;
                        }

                        body = serde_json::Value::Object(obj).to_string();
                        content_type = "application/json; charset=utf-8".to_string();
                        continue;
                    }

                    if kind.eq_ignore_ascii_case("text") || kind.eq_ignore_ascii_case("html") {
                        let ct = if kind.eq_ignore_ascii_case("html") {
                            "text/html; charset=utf-8"
                        } else {
                            "text/plain; charset=utf-8"
                        };
                        i += 1;
                        let val_indent = match lines.get(i) {
                            Some(n) if n.indent > base_indent => n.indent,
                            _ => return err("reply block must be indented.", Some(ln.line_no)),
                        };

                        let mut value: Option<String> = None;
                        while i < lines.len() {
                            let kv = &lines[i];
                            if kv.indent < val_indent {
                                break;
                            }
                            if kv.indent != val_indent {
                                return err("Unexpected indentation in reply.", Some(kv.line_no));
                            }
                            let Some((k, v)) = kv.text.split_once(':') else {
                                return err("Expected value: \"...\"", Some(kv.line_no));
                            };
                            if k.trim().eq_ignore_ascii_case("value") {
                                let mut v = v.trim();
                                if v.ends_with(';') {
                                    v = v.strip_suffix(';').unwrap().trim_end();
                                }
                                let (s, tail) = parse_quoted(v, kv.line_no)?;
                                if !tail.trim().is_empty() {
                                    return err("Unexpected tokens after string.", Some(kv.line_no));
                                }
                                value = Some(s);
                                i += 1;
                                continue;
                            }
                            return err("Unknown reply field.", Some(kv.line_no));
                        }

                        body = value.unwrap_or_else(|| "".to_string());
                        content_type = ct.to_string();
                        continue;
                    }

                    return err("Unknown reply kind.", Some(ln.line_no));
                }

                return err("Unknown route statement.", Some(ln.line_no));
            }

            return Ok((method.to_string(), path, content_type, body));
        }

        return err("Expected a route declaration.", Some(line.line_no));
    }

    err("Expected a route declaration.", None)
}

fn parse_page_file(src: &str) -> Result<(Option<String>, Vec<String>, Vec<String>), CompileError> {
    let lines = tokenize_lines(src)?;
    let mut title: Option<String> = None;
    let mut texts: Vec<String> = Vec::new();
    let mut html_blocks: Vec<String> = Vec::new();
    for line in &lines {
        if line.indent != 0 {
            return err("Top-level statements must not be indented.", Some(line.line_no));
        }
        let t = line.text.as_str();
        if t.starts_with("Title") {
            let rest = strip_trailing_dot(t.strip_prefix("Title").unwrap());
            let (v, tail) = parse_quoted(rest, line.line_no)?;
            if !strip_trailing_dot(tail).is_empty() {
                return err("Unexpected tokens after Title string.", Some(line.line_no));
            }
            title = Some(v);
            continue;
        }
        if t.starts_with("Text") {
            let rest = strip_trailing_dot(t.strip_prefix("Text").unwrap());
            let (v, tail) = parse_quoted(rest, line.line_no)?;
            if !strip_trailing_dot(tail).is_empty() {
                return err("Unexpected tokens after Text string.", Some(line.line_no));
            }
            texts.push(v);
            continue;
        }

        if t.starts_with("Html") {
            let rest = strip_trailing_dot(t.strip_prefix("Html").unwrap());
            let (v, tail) = parse_quoted(rest, line.line_no)?;
            if !strip_trailing_dot(tail).is_empty() {
                return err("Unexpected tokens after Html string.", Some(line.line_no));
            }
            html_blocks.push(v);
            continue;
        }

        return err("Unknown page statement.", Some(line.line_no));
    }
    Ok((title, texts, html_blocks))
}

fn parse_api_file(src: &str) -> Result<String, CompileError> {
    let lines = tokenize_lines(src)?;
    let mut body: Option<String> = None;
    for line in &lines {
        if line.indent != 0 {
            return err("Top-level statements must not be indented.", Some(line.line_no));
        }
        let t = line.text.as_str();
        if t.starts_with("Return") {
            let rest = strip_trailing_dot(t.strip_prefix("Return").unwrap());
            let (v, tail) = parse_quoted(rest, line.line_no)?;
            if !strip_trailing_dot(tail).is_empty() {
                return err("Unexpected tokens after Return string.", Some(line.line_no));
            }
            body = Some(v);
            continue;
        }
        return err("Unknown api statement.", Some(line.line_no));
    }
    Ok(body.unwrap_or_else(|| "".to_string()))
}

fn collect_files_with_exts(root: &Path, exts: &[&str]) -> Result<Vec<PathBuf>, CompileError> {
    fn rec(dir: &Path, exts: &[&str], out: &mut Vec<PathBuf>) -> Result<(), CompileError> {
        let rd = fs::read_dir(dir).map_err(|e| CompileError {
            message: format!("Failed to read directory {}: {}", dir.display(), e),
            line: None,
        })?;
        for ent in rd {
            let ent = ent.map_err(|e| CompileError {
                message: format!("Failed to read directory entry in {}: {}", dir.display(), e),
                line: None,
            })?;
            let p = ent.path();
            let ft = ent.file_type().map_err(|e| CompileError {
                message: format!("Failed to read file type {}: {}", p.display(), e),
                line: None,
            })?;
            if ft.is_dir() {
                rec(&p, exts, out)?;
            } else if ft.is_file() {
                if let Some(ext) = p.extension().and_then(|s| s.to_str()) {
                    if exts.iter().any(|x| ext.eq_ignore_ascii_case(x)) {
                        out.push(p);
                    }
                }
            }
        }
        Ok(())
    }

    let mut out = Vec::new();
    if root.exists() {
        rec(root, exts, &mut out)?;
    }
    out.sort();
    Ok(out)
}
fn route_from_file(base: &Path, file: &Path, prefix: &str) -> Result<String, CompileError> {
    let rel = file.strip_prefix(base).map_err(|_| CompileError {
        message: format!("Path {} is not under {}", file.display(), base.display()),
        line: None,
    })?;

    let mut parts: Vec<String> = Vec::new();
    for c in rel.components() {
        let s = c.as_os_str().to_string_lossy().to_string();
        parts.push(s);
    }

    if parts.is_empty() {
        return Ok(prefix.to_string());
    }

    let last = parts.pop().unwrap();
    let stem = Path::new(&last)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("index")
        .to_string();

    if stem != "index" {
        parts.push(stem);
    }

    let mut route = String::new();
    route.push_str(prefix);
    if !route.ends_with('/') {
        route.push('/');
    }
    if parts.is_empty() {
        if route.len() > 1 {
            route.pop();
        }
        return Ok(route);
    }

    route.push_str(&parts.join("/"));
    if prefix == "/" {
        if !route.starts_with('/') {
            route.insert(0, '/');
        }
    }

    Ok(route)
}

fn parse_manifest(src: &str) -> Result<Manifest, CompileError> {
    let lines = tokenize_lines(src)?;

    let mut app_name = "Sy App".to_string();
    let mut port: u16 = 3000;
    let mut tailwind = false;
    let mut pages: Vec<RoutePage> = Vec::new();
    let mut apis: Vec<RouteApi> = Vec::new();

    let mut i = 0usize;
    while i < lines.len() {
        let line = &lines[i];
        if line.indent != 0 {
            return err("Top-level statements must not be indented.", Some(line.line_no));
        }

        let t = line.text.as_str();

        if t.starts_with("AppName") {
            let rest = strip_trailing_dot(t.strip_prefix("AppName").unwrap());
            let (name, tail) = parse_quoted(rest, line.line_no)?;
            if !strip_trailing_dot(tail).is_empty() {
                return err("Unexpected tokens after AppName string.", Some(line.line_no));
            }
            app_name = name;
            i += 1;
            continue;
        }

        if t.starts_with("Port") {
            let rest = strip_trailing_dot(t.strip_prefix("Port").unwrap()).trim();
            let num_str = rest
                .split_whitespace()
                .next()
                .ok_or_else(|| CompileError {
                    message: "Expected a port number after Port".into(),
                    line: Some(line.line_no),
                })?;
            let p: u16 = num_str.parse().map_err(|_| CompileError {
                message: "Invalid port number".into(),
                line: Some(line.line_no),
            })?;
            port = p;
            i += 1;
            continue;
        }

        if t.starts_with("Tailwind") {
            let rest = strip_trailing_dot(t.strip_prefix("Tailwind").unwrap()).trim();
            if rest.eq_ignore_ascii_case("on") {
                tailwind = true;
                i += 1;
                continue;
            }
            if rest.eq_ignore_ascii_case("off") {
                tailwind = false;
                i += 1;
                continue;
            }
            return err("Tailwind must be On or Off.", Some(line.line_no));
        }

        if t.starts_with("Page") {
            let rest = t.strip_prefix("Page").unwrap();
            let (route, tail) = parse_quoted(rest, line.line_no)?;
            let tail = tail.trim();
            if !tail.starts_with(':') {
                return err("Page must end with ':' and have an indented block.", Some(line.line_no));
            }

            i += 1;
            let base_indent = match lines.get(i) {
                Some(n) if n.indent > 0 => n.indent,
                _ => return err("Page block must be indented.", Some(line.line_no)),
            };

            let mut title: Option<String> = None;
            let mut texts: Vec<String> = Vec::new();
            let mut html_blocks: Vec<String> = Vec::new();
            while i < lines.len() {
                let ln = &lines[i];
                if ln.indent < base_indent {
                    break;
                }
                if ln.indent != base_indent {
                    return err("Nested indentation is not supported yet.", Some(ln.line_no));
                }

                let stmt = ln.text.as_str();
                if stmt.starts_with("Title") {
                    let rest = strip_trailing_dot(stmt.strip_prefix("Title").unwrap());
                    let (v, tail) = parse_quoted(rest, ln.line_no)?;
                    if !strip_trailing_dot(tail).is_empty() {
                        return err("Unexpected tokens after Title string.", Some(ln.line_no));
                    }
                    title = Some(v);
                } else if stmt.starts_with("Text") {
                    let rest = strip_trailing_dot(stmt.strip_prefix("Text").unwrap());
                    let (v, tail) = parse_quoted(rest, ln.line_no)?;
                    if !strip_trailing_dot(tail).is_empty() {
                        return err("Unexpected tokens after Text string.", Some(ln.line_no));
                    }
                    texts.push(v);
                } else if stmt.starts_with("Html") {
                    let rest = strip_trailing_dot(stmt.strip_prefix("Html").unwrap());
                    let (v, tail) = parse_quoted(rest, ln.line_no)?;
                    if !strip_trailing_dot(tail).is_empty() {
                        return err("Unexpected tokens after Html string.", Some(ln.line_no));
                    }
                    html_blocks.push(v);
                } else {
                    return err(
                        "Unknown Page statement. Allowed: Title \"...\"., Text \"...\"., Html \"...\".",
                        Some(ln.line_no),
                    );
                }

                i += 1;
            }

            let html = page_to_html(&app_name, title.as_deref(), &texts, &html_blocks, tailwind);
            pages.push(RoutePage {
                route,
                html,
                runtime: None,
            });
            continue;
        }

        if t.starts_with("Api") {
            let rest = t.strip_prefix("Api").unwrap();
            let (route, tail) = parse_quoted(rest, line.line_no)?;
            let tail = tail.trim();
            if !tail.starts_with(':') {
                return err("Api must end with ':' and have an indented block.", Some(line.line_no));
            }

            i += 1;
            let base_indent = match lines.get(i) {
                Some(n) if n.indent > 0 => n.indent,
                _ => return err("Api block must be indented.", Some(line.line_no)),
            };

            let mut body: Option<String> = None;
            while i < lines.len() {
                let ln = &lines[i];
                if ln.indent < base_indent {
                    break;
                }
                if ln.indent != base_indent {
                    return err("Nested indentation is not supported yet.", Some(ln.line_no));
                }

                let stmt = ln.text.as_str();
                if stmt.starts_with("Return") {
                    let rest = strip_trailing_dot(stmt.strip_prefix("Return").unwrap());
                    let (v, tail) = parse_quoted(rest, ln.line_no)?;
                    if !strip_trailing_dot(tail).is_empty() {
                        return err("Unexpected tokens after Return string.", Some(ln.line_no));
                    }
                    body = Some(v);
                } else {
                    return err("Unknown Api statement. Allowed: Return \"...\".", Some(ln.line_no));
                }

                i += 1;
            }

            let body = body.unwrap_or_else(|| "".to_string());
            let trimmed = body.trim_start();
            let content_type = if trimmed.starts_with('{') || trimmed.starts_with('[') {
                "application/json; charset=utf-8"
            } else {
                "text/plain; charset=utf-8"
            };
            apis.push(RouteApi {
                method: "GET".to_string(),
                route,
                content_type: content_type.to_string(),
                body,
            });
            continue;
        }

        return err("Unknown top-level statement.", Some(line.line_no));
    }

    if pages.is_empty() {
        pages.push(RoutePage {
            route: "/".to_string(),
            html: page_to_html(&app_name, Some(&app_name), &["Welcome to Sy".to_string()], &[], tailwind),
            runtime: None,
        });
    }

    Ok(Manifest {
        app_name,
        port,
        tailwind,
        api_proxy: None,
        pages,
        apis,
    })
}

fn leb_u32(mut v: u32) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let mut byte = (v & 0x7f) as u8;
        v >>= 7;
        if v != 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if v == 0 {
            break;
        }
    }
    out
}

fn leb_i32(mut v: i32) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        let byte = (v as u8) & 0x7f;
        let sign_bit_set = (byte & 0x40) != 0;
        v >>= 7;

        let done = (v == 0 && !sign_bit_set) || (v == -1 && sign_bit_set);
        out.push(if done { byte } else { byte | 0x80 });
        if done {
            break;
        }
    }
    out
}

fn wasm_section(id: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.push(id);
    out.extend_from_slice(&leb_u32(payload.len() as u32));
    out.extend_from_slice(payload);
    out
}

fn wasm_vec(items: Vec<Vec<u8>>) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&leb_u32(items.len() as u32));
    for it in items {
        out.extend_from_slice(&it);
    }
    out
}

fn make_wasm_with_manifest(manifest_json: &[u8]) -> Vec<u8> {
    let mut module = Vec::new();
    module.extend_from_slice(&[0x00, 0x61, 0x73, 0x6d]);
    module.extend_from_slice(&[0x01, 0x00, 0x00, 0x00]);

    let mut type_payload = Vec::new();
    type_payload.extend_from_slice(&leb_u32(2));
    type_payload.push(0x60);
    type_payload.push(0x00);
    type_payload.push(0x00);
    type_payload.push(0x60);
    type_payload.push(0x00);
    type_payload.push(0x01);
    type_payload.push(0x7f);
    module.extend_from_slice(&wasm_section(1, &type_payload));

    let mut func_payload = Vec::new();
    func_payload.extend_from_slice(&leb_u32(3));
    func_payload.extend_from_slice(&leb_u32(0));
    func_payload.extend_from_slice(&leb_u32(1));
    func_payload.extend_from_slice(&leb_u32(1));
    module.extend_from_slice(&wasm_section(3, &func_payload));

    let mut mem_payload = Vec::new();
    mem_payload.extend_from_slice(&leb_u32(1));
    mem_payload.push(0x00);
    mem_payload.extend_from_slice(&leb_u32(1));
    module.extend_from_slice(&wasm_section(5, &mem_payload));

    let export_entries = vec![
        {
            let mut e = Vec::new();
            let name = b"memory";
            e.extend_from_slice(&leb_u32(name.len() as u32));
            e.extend_from_slice(name);
            e.push(0x02);
            e.extend_from_slice(&leb_u32(0));
            e
        },
        {
            let mut e = Vec::new();
            let name = b"_start";
            e.extend_from_slice(&leb_u32(name.len() as u32));
            e.extend_from_slice(name);
            e.push(0x00);
            e.extend_from_slice(&leb_u32(0));
            e
        },
        {
            let mut e = Vec::new();
            let name = b"sy_manifest_ptr";
            e.extend_from_slice(&leb_u32(name.len() as u32));
            e.extend_from_slice(name);
            e.push(0x00);
            e.extend_from_slice(&leb_u32(1));
            e
        },
        {
            let mut e = Vec::new();
            let name = b"sy_manifest_len";
            e.extend_from_slice(&leb_u32(name.len() as u32));
            e.extend_from_slice(name);
            e.push(0x00);
            e.extend_from_slice(&leb_u32(2));
            e
        },
    ];
    let export_payload = wasm_vec(export_entries);
    module.extend_from_slice(&wasm_section(7, &export_payload));

    let mut custom_payload = Vec::new();
    let sec_name = b"sy.manifest";
    custom_payload.extend_from_slice(&leb_u32(sec_name.len() as u32));
    custom_payload.extend_from_slice(sec_name);
    custom_payload.extend_from_slice(manifest_json);
    module.extend_from_slice(&wasm_section(0, &custom_payload));

    let manifest_offset: i32 = 1024;
    let body_start = {
        let mut b = Vec::new();
        b.push(0x00);
        b.push(0x0b);
        b
    };

    let body_ptr = {
        let mut b = Vec::new();
        b.push(0x00);
        b.push(0x41);
        b.extend_from_slice(&leb_i32(manifest_offset));
        b.push(0x0b);
        b
    };

    let body_len = {
        let mut b = Vec::new();
        b.push(0x00);
        b.push(0x41);
        b.extend_from_slice(&leb_i32(manifest_json.len() as i32));
        b.push(0x0b);
        b
    };

    let mut code_payload = Vec::new();
    code_payload.extend_from_slice(&leb_u32(3));
    code_payload.extend_from_slice(&leb_u32(body_start.len() as u32));
    code_payload.extend_from_slice(&body_start);
    code_payload.extend_from_slice(&leb_u32(body_ptr.len() as u32));
    code_payload.extend_from_slice(&body_ptr);
    code_payload.extend_from_slice(&leb_u32(body_len.len() as u32));
    code_payload.extend_from_slice(&body_len);
    module.extend_from_slice(&wasm_section(10, &code_payload));

    let mut data_payload = Vec::new();
    data_payload.extend_from_slice(&leb_u32(1));
    data_payload.extend_from_slice(&leb_u32(0));
    data_payload.push(0x41);
    data_payload.extend_from_slice(&leb_i32(manifest_offset));
    data_payload.push(0x0b);
    data_payload.extend_from_slice(&leb_u32(manifest_json.len() as u32));
    data_payload.extend_from_slice(manifest_json);
    module.extend_from_slice(&wasm_section(11, &data_payload));

    module
}

pub fn compile_sy_to_wasm(src: &str) -> Result<Vec<u8>, CompileError> {
    Ok(compile_sy_to_wasm_with_stats(src)?.wasm)
}

pub fn compile_sy_to_wasm_with_stats(src: &str) -> Result<CompileOutput, CompileError> {
    let t0 = Instant::now();
    let t_parse0 = Instant::now();
    let manifest = parse_manifest(src)?;
    let parse_dur = t_parse0.elapsed();

    let t_wasm0 = Instant::now();
    let json = serde_json::to_vec(&manifest).map_err(|e| CompileError {
        message: format!("Failed to serialize manifest: {}", e),
        line: None,
    })?;
    let wasm = make_wasm_with_manifest(&json);
    let wasm_dur = t_wasm0.elapsed();

    let total = t0.elapsed();
    Ok(CompileOutput {
        wasm,
        timings: CompileTimings {
            config: parse_dur,
            pages: Duration::from_secs(0),
            apis: Duration::from_secs(0),
            wasm: wasm_dur,
            total,
            page_files: Vec::new(),
            api_files: Vec::new(),
        },
    })
}

pub fn compile_project_to_wasm(project_root: &Path) -> Result<Vec<u8>, CompileError> {
    Ok(compile_project_to_wasm_with_stats(project_root)?.wasm)
}

pub fn compile_project_to_wasm_with_stats(project_root: &Path) -> Result<CompileOutput, CompileError> {
    let t0 = Instant::now();
    let config_path = project_root.join("sy.config.sy");

    let t_cfg0 = Instant::now();
    let cfg_src = fs::read_to_string(&config_path).map_err(|e| CompileError {
        message: format!("Failed to read {}: {}", config_path.display(), e),
        line: None,
    })?;
    let cfg = parse_config(&cfg_src)?;
    let cfg_dur = t_cfg0.elapsed();

    let pages_dir = project_root.join("src").join("pages");
    let api_dir = project_root.join("src").join("api");

    let mut pages: Vec<RoutePage> = Vec::new();
    let mut apis: Vec<RouteApi> = Vec::new();

    let t_pages0 = Instant::now();
    let page_files = collect_files_with_exts(&pages_dir, &["sy", "syx"])?;
    for p in &page_files {
        let route = route_from_file(&pages_dir, p, "/")?;
        let src = fs::read_to_string(p).map_err(|e| CompileError {
            message: format!("Failed to read {}: {}", p.display(), e),
            line: None,
        })?;
        if p
            .extension()
            .and_then(|s| s.to_str())
            .map(|s| s.eq_ignore_ascii_case("syx"))
            .unwrap_or(false)
        {
            let rt = parse_syx_page_file(&src)?;
            let mut st: HashMap<String, i64> = HashMap::new();
            for (k, v) in &rt.state {
                st.insert(k.clone(), *v);
            }
            let mut body = render_ui_nodes(&rt.view, cfg.tailwind, Some(&st));
            body.push_str(syx_runtime_script());
            let html = wrap_html_document(&cfg.app_name, rt.title.as_deref(), &body, cfg.tailwind);
            pages.push(RoutePage {
                route,
                html,
                runtime: Some(rt),
            });
        } else {
            let (title, texts, html_blocks) = parse_page_file(&src)?;
            let html = page_to_html(
                &cfg.app_name,
                title.as_deref(),
                &texts,
                &html_blocks,
                cfg.tailwind,
            );
            pages.push(RoutePage {
                route,
                html,
                runtime: None,
            });
        }
    }
    let pages_dur = t_pages0.elapsed();

    let t_apis0 = Instant::now();
    let api_files = collect_files_with_exts(&api_dir, &["sy", "syt"])?;
    for p in &api_files {
        let default_route = route_from_file(&api_dir, p, "/api")?;
        let src = fs::read_to_string(p).map_err(|e| CompileError {
            message: format!("Failed to read {}: {}", p.display(), e),
            line: None,
        })?;
        if p
            .extension()
            .and_then(|s| s.to_str())
            .map(|s| s.eq_ignore_ascii_case("syt"))
            .unwrap_or(false)
        {
            let (method, route, content_type, body) = parse_syt_api_file(&src)?;
            let mut route = route;
            if !route.starts_with('/') {
                route.insert(0, '/');
            }
            apis.push(RouteApi {
                method,
                route,
                content_type,
                body,
            });
        } else {
            let body = parse_api_file(&src)?;
            let trimmed = body.trim_start();
            let content_type = if trimmed.starts_with('{') || trimmed.starts_with('[') {
                "application/json; charset=utf-8"
            } else {
                "text/plain; charset=utf-8"
            };
            apis.push(RouteApi {
                method: "GET".to_string(),
                route: default_route,
                content_type: content_type.to_string(),
                body,
            });
        }
    }

    let apis_dur = t_apis0.elapsed();

    if pages.is_empty() {
        pages.push(RoutePage {
            route: "/".to_string(),
            html: page_to_html(
                &cfg.app_name,
                Some(&cfg.app_name),
                &["Welcome to Sy".to_string()],
                &[],
                cfg.tailwind,
            ),
            runtime: None,
        });
    }

    let t_wasm0 = Instant::now();
    let manifest = Manifest {
        app_name: cfg.app_name,
        port: cfg.port,
        tailwind: cfg.tailwind,
        api_proxy: cfg.api_proxy,
        pages,
        apis,
    };

    let json = serde_json::to_vec(&manifest).map_err(|e| CompileError {
        message: format!("Failed to serialize manifest: {}", e),
        line: None,
    })?;

    let wasm = make_wasm_with_manifest(&json);
    let wasm_dur = t_wasm0.elapsed();
    let total = t0.elapsed();
    Ok(CompileOutput {
        wasm,
        timings: CompileTimings {
            config: cfg_dur,
            pages: pages_dur,
            apis: apis_dur,
            wasm: wasm_dur,
            total,
            page_files,
            api_files,
        },
    })
}
