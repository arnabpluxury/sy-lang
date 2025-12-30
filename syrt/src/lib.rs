use serde::Deserialize;
use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Deserialize)]
pub struct Manifest {
    pub app_name: String,
    pub port: u16,
    #[serde(default)]
    pub tailwind: bool,
    #[serde(default)]
    pub api_proxy: Option<String>,
    pub pages: Vec<RoutePage>,
    pub apis: Vec<RouteApi>,
}

#[derive(Debug, Deserialize)]
pub struct RoutePage {
    pub route: String,
    pub html: String,
    #[serde(default)]
    pub runtime: Option<SyxRuntimePage>,
}

#[derive(Debug, Deserialize)]
pub struct SyxRuntimePage {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub state: Vec<(String, i64)>,
    #[serde(default)]
    pub fns: Vec<SyxFn>,
    #[serde(default)]
    pub view: Vec<UiNode>,
}

#[derive(Debug, Deserialize)]
pub struct SyxFn {
    pub name: String,
    #[serde(default)]
    pub body: Vec<SyxStmt>,
}

#[derive(Debug, Deserialize)]
pub enum SyxStmt {
    SetConst { var: String, value: i64 },
    AddConst { var: String, value: i64 },
}

#[derive(Debug, Deserialize)]
pub struct UiNode {
    name: String,
    #[serde(default)]
    attrs: Vec<(String, String)>,
    #[serde(default)]
    children: Vec<UiNode>,
    #[serde(default)]
    pub line_no: usize,
}

#[derive(Debug, Deserialize)]
pub struct RouteApi {
    pub method: String,
    pub route: String,
    pub content_type: String,
    pub body: String,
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
        "<!doctype html><html><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><meta name=\"color-scheme\" content=\"dark\"><link rel=\"icon\" href=\"/favicon.svg\"><title>{}</title>{}<style>{}</style></head>{}{}{}</html>",
        html_escape(doc_title),
        tw,
        style,
        body_open,
        body,
        body_close
    )
}

fn ts_hms() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_else(|_| std::time::Duration::from_secs(0))
        .as_secs();
    let s = (secs % 60) as u32;
    let m = ((secs / 60) % 60) as u32;
    let h = ((secs / 3600) % 24) as u32;
    format!("{:02}:{:02}:{:02}", h, m, s)
}

fn log(kind: &str, msg: impl AsRef<str>) {
    eprintln!("[{}] [{}] {}", ts_hms(), kind, msg.as_ref());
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
        );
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
        let class_attr = cls;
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
        format!(
            "<div data-sy=\"{}\" data-sy-line=\"{}\">{}</div>",
            html_escape(&n.name),
            n.line_no,
            inner
        )
    } else {
        format!(
            "<div data-sy=\"{}\" data-sy-line=\"{}\" class=\"{}\">{}</div>",
            html_escape(&n.name),
            n.line_no,
            html_escape(cls),
            inner
        )
    }
}

fn syx_runtime_script() -> &'static str {
    r#"<script>(function(){function b(){document.querySelectorAll('[data-sy-click]').forEach(function(x){x.addEventListener('click',async function(){var f=x.getAttribute('data-sy-click')||'';var r=window.location.pathname||'/';try{var u='/__sy/event?route='+encodeURIComponent(r)+'&fn='+encodeURIComponent(f);var res=await fetch(u,{method:'POST'});var h=await res.text();document.open();document.write(h);document.close();}catch(e){console.error(e);}});});}if(document.readyState==='loading'){document.addEventListener('DOMContentLoaded',b);}else{b();}})();</script>"#
}

fn render_syx_page(manifest: &Manifest, rt: &SyxRuntimePage, state: &HashMap<String, i64>) -> String {
    let mut body = render_ui_nodes(&rt.view, manifest.tailwind, Some(state));
    body.push_str(syx_runtime_script());
    wrap_html_document(
        &manifest.app_name,
        rt.title.as_deref(),
        &body,
        manifest.tailwind,
    )
}

fn get_query(url: &str) -> &str {
    url.splitn(2, '?').nth(1).unwrap_or("")
}

fn url_decode(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.as_bytes().iter().copied().peekable();
    while let Some(b) = it.next() {
        if b == b'+' {
            out.push(' ');
            continue;
        }
        if b == b'%' {
            let hi = it.next();
            let lo = it.next();
            if let (Some(hi), Some(lo)) = (hi, lo) {
                let h = (hi as char).to_digit(16);
                let l = (lo as char).to_digit(16);
                if let (Some(h), Some(l)) = (h, l) {
                    out.push((h * 16 + l) as u8 as char);
                    continue;
                }
            }
            out.push('%');
            continue;
        }
        out.push(b as char);
    }
    out
}

fn parse_query(url: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let q = get_query(url);
    for pair in q.split('&') {
        if pair.trim().is_empty() {
            continue;
        }
        let Some((k, v)) = pair.split_once('=') else {
            continue;
        };
        out.insert(url_decode(k), url_decode(v));
    }
    out
}

fn get_cookie(headers: &[tiny_http::Header], name: &str) -> Option<String> {
    let cookie = headers
        .iter()
        .find(|h| h.field.equiv("Cookie"))
        .map(|h| h.value.as_str())?;

    for part in cookie.split(';') {
        let part = part.trim();
        if let Some((k, v)) = part.split_once('=') {
            if k.trim() == name {
                return Some(v.trim().to_string());
            }
        }
    }
    None
}

fn gen_session_id() -> String {
    let t = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    format!("{}", t)
}

fn mime_type(path: &Path) -> &'static str {
    match path.extension().and_then(|s| s.to_str()).unwrap_or("").to_ascii_lowercase().as_str() {
        "html" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" => "application/javascript; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "ico" => "image/x-icon",
        _ => "application/octet-stream",
    }
}

fn try_public_file(public_dir: &Path, req_path: &str) -> Option<PathBuf> {
    if !req_path.starts_with('/') {
        return None;
    }
    let rel = req_path.trim_start_matches('/');
    if rel.contains("..") {
        return None;
    }
    let full = public_dir.join(rel);
    if full.is_file() {
        Some(full)
    } else {
        None
    }
}

fn proxy_request(req: &mut tiny_http::Request, base: &str) -> Result<tiny_http::Response<std::io::Cursor<Vec<u8>>>, String> {
    let req_method = match req.method() {
        tiny_http::Method::Get => "GET",
        tiny_http::Method::Post => "POST",
        tiny_http::Method::Put => "PUT",
        tiny_http::Method::Delete => "DELETE",
        tiny_http::Method::Head => "HEAD",
        tiny_http::Method::Options => "OPTIONS",
        tiny_http::Method::Patch => "PATCH",
        _ => "GET",
    };

    let base = base.trim_end_matches('/');
    let target = format!("{}{}", base, req.url());

    let mut body_bytes: Vec<u8> = Vec::new();
    let _ = req.as_reader().read_to_end(&mut body_bytes);

    let mut r = ureq::request(req_method, &target);
    for h in req.headers() {
        if h.field.equiv("Content-Type") {
            r = r.set("Content-Type", h.value.as_str());
        }
        if h.field.equiv("Accept") {
            r = r.set("Accept", h.value.as_str());
        }
        if h.field.equiv("Authorization") {
            r = r.set("Authorization", h.value.as_str());
        }
    }

    let resp = if body_bytes.is_empty() {
        r.call()
    } else {
        r.send_bytes(&body_bytes)
    };

    let (status, ct, bytes) = match resp {
        Ok(resp) => {
            let status = resp.status();
            let ct = resp
                .header("Content-Type")
                .unwrap_or("application/octet-stream")
                .to_string();
            let mut out = Vec::new();
            resp.into_reader()
                .read_to_end(&mut out)
                .map_err(|e| format!("Failed to read proxy response: {}", e))?;
            (status, ct, out)
        }
        Err(ureq::Error::Status(code, resp)) => {
            let ct = resp
                .header("Content-Type")
                .unwrap_or("application/octet-stream")
                .to_string();
            let mut out = Vec::new();
            resp.into_reader()
                .read_to_end(&mut out)
                .map_err(|e| format!("Failed to read proxy error response: {}", e))?;
            (code, ct, out)
        }
        Err(e) => {
            return Err(format!("Proxy request failed: {}", e));
        }
    };

    let mut resp = tiny_http::Response::from_data(bytes).with_status_code(status as u16);
    resp.add_header(
        tiny_http::Header::from_bytes(&b"Content-Type"[..], ct.as_bytes())
            .map_err(|_| "Invalid Content-Type header".to_string())?,
    );
    Ok(resp)
}

fn read_leb_u32(bytes: &[u8], idx: &mut usize) -> Result<u32, String> {
    let mut result: u32 = 0;
    let mut shift = 0;
    loop {
        if *idx >= bytes.len() {
            return Err("Unexpected EOF while reading LEB128".into());
        }
        let b = bytes[*idx];
        *idx += 1;
        result |= ((b & 0x7f) as u32) << shift;
        if (b & 0x80) == 0 {
            return Ok(result);
        }
        shift += 7;
        if shift > 35 {
            return Err("LEB128 too large".into());
        }
    }
}

pub fn extract_manifest_from_wasm(wasm: &[u8]) -> Result<Vec<u8>, String> {
    if wasm.len() < 8 || &wasm[0..4] != b"\0asm" {
        return Err("Not a WASM module".into());
    }
    let mut idx = 8usize;
    while idx < wasm.len() {
        let id = wasm[idx];
        idx += 1;
        let size = read_leb_u32(wasm, &mut idx)? as usize;
        if idx + size > wasm.len() {
            return Err("Section extends past EOF".into());
        }
        let payload = &wasm[idx..idx + size];
        idx += size;
        if id == 0 {
            let mut p = 0usize;
            let name_len = read_leb_u32(payload, &mut p)? as usize;
            if p + name_len > payload.len() {
                return Err("Custom section name extends past payload".into());
            }
            let name = &payload[p..p + name_len];
            p += name_len;
            if name == b"sy.manifest" {
                return Ok(payload[p..].to_vec());
            }
        }
    }

    Err("sy.manifest not found in wasm".into())
}

pub fn load_manifest_from_wasm_file(path: &Path) -> Result<Manifest, String> {
    let wasm = fs::read(path).map_err(|e| format!("Failed to read {}: {}", path.display(), e))?;
    let bytes = extract_manifest_from_wasm(&wasm)?;
    serde_json::from_slice(&bytes).map_err(|e| format!("Invalid manifest JSON: {}", e))
}

pub fn dev_server(wasm_path: &Path) -> Result<(), String> {
    let manifest = load_manifest_from_wasm_file(wasm_path)?;
    let project_root = wasm_path
        .parent()
        .and_then(|p| p.parent())
        .unwrap_or_else(|| Path::new("."));
    let public_dir = {
        let dist_public = wasm_path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join("public");
        if dist_public.is_dir() {
            dist_public
        } else {
            project_root.join("public")
        }
    };
    let addr = format!("0.0.0.0:{}", manifest.port);

    let server = tiny_http::Server::http(&addr)
        .map_err(|e| format!("Failed to start server on {}: {}", addr, e))?;

    log(
        "SRV",
        format!(
            "Sy dev server: http://localhost:{}  (app: {})",
            manifest.port, manifest.app_name
        ),
    );

    let mut sessions: HashMap<String, HashMap<String, HashMap<String, i64>>> = HashMap::new();

    loop {
        let req = match server.recv() {
            Ok(r) => r,
            Err(e) => return Err(format!("Server recv error: {}", e)),
        };

        let mut req = req;

        let url = req.url().to_string();
        let path = url.split('?').next().unwrap_or("/");

        log("HTTP", format!("{} {}", req.method(), path));

        let mut new_sid: Option<String> = None;
        let sid = match get_cookie(req.headers(), "sy_sid") {
            Some(v) => v,
            None => {
                let v = gen_session_id();
                new_sid = Some(v.clone());
                v
            }
        };

        if path == "/__sy/event" && req.method() == &tiny_http::Method::Post {
            let q = parse_query(&url);
            let route = q.get("route").map(|s| s.as_str()).unwrap_or("");
            let fn_name = q.get("fn").map(|s| s.as_str()).unwrap_or("");
            if route.is_empty() || fn_name.is_empty() {
                log("MISS", format!("POST {} -> 400 Bad Request", path));
                let resp = tiny_http::Response::from_string("Bad Request").with_status_code(400);
                let _ = req.respond(resp);
                continue;
            }

            log("EVENT", format!("route={} fn={} sid={}", route, fn_name, sid));

            let Some(p) = manifest.pages.iter().find(|x| x.route == route) else {
                log("MISS", format!("POST {} -> 404 Not Found", path));
                let resp = tiny_http::Response::from_string("Not Found").with_status_code(404);
                let _ = req.respond(resp);
                continue;
            };
            let Some(rt) = p.runtime.as_ref() else {
                log("MISS", format!("POST {} -> 404 Not Found", path));
                let resp = tiny_http::Response::from_string("Not Found").with_status_code(404);
                let _ = req.respond(resp);
                continue;
            };

            let session = sessions.entry(sid.clone()).or_default();
            let st = session.entry(route.to_string()).or_insert_with(|| {
                let mut m = HashMap::new();
                for (k, v) in &rt.state {
                    m.insert(k.clone(), *v);
                }
                m
            });

            if let Some(f) = rt.fns.iter().find(|f| f.name == fn_name) {
                for s in &f.body {
                    match s {
                        SyxStmt::SetConst { var, value } => {
                            st.insert(var.clone(), *value);
                        }
                        SyxStmt::AddConst { var, value } => {
                            let cur = st.get(var).copied().unwrap_or(0);
                            st.insert(var.clone(), cur + *value);
                        }
                    }
                }
            } else {
                log("MISS", format!("POST {} -> 404 Not Found", path));
                let resp = tiny_http::Response::from_string("Not Found").with_status_code(404);
                let _ = req.respond(resp);
                continue;
            }

            let html = render_syx_page(&manifest, rt, st);
            let mut resp = tiny_http::Response::from_string(html);
            resp.add_header(
                tiny_http::Header::from_bytes(
                    &b"Content-Type"[..],
                    &b"text/html; charset=utf-8"[..],
                )
                .unwrap(),
            );
            if let Some(sid) = new_sid {
                resp.add_header(
                    tiny_http::Header::from_bytes(
                        &b"Set-Cookie"[..],
                        format!("sy_sid={}; Path=/", sid).as_bytes(),
                    )
                    .unwrap(),
                );
            }
            log("EVENT", format!("POST {} -> 200 OK", path));
            let _ = req.respond(resp);
            continue;
        }

        if req.method() == &tiny_http::Method::Get {
            if let Some(p) = try_public_file(&public_dir, path) {
                match fs::read(&p) {
                    Ok(bytes) => {
                        let mut resp = tiny_http::Response::from_data(bytes);
                        resp.add_header(
                            tiny_http::Header::from_bytes(&b"Content-Type"[..], mime_type(&p).as_bytes())
                                .unwrap(),
                        );
                        if let Some(sid) = new_sid {
                            resp.add_header(
                                tiny_http::Header::from_bytes(
                                    &b"Set-Cookie"[..],
                                    format!("sy_sid={}; Path=/", sid).as_bytes(),
                                )
                                .unwrap(),
                            );
                        }
                        log("STATIC", format!("GET {} -> 200 OK", path));
                        let _ = req.respond(resp);
                        continue;
                    }
                    Err(_) => {
                        log("MISS", format!("GET {} -> 404 Not Found", path));
                        let resp = tiny_http::Response::from_string("Not Found").with_status_code(404);
                        let _ = req.respond(resp);
                        continue;
                    }
                }
            }
        }

        if req.method() == &tiny_http::Method::Get {
            if let Some(p) = manifest.pages.iter().find(|x| x.route == path) {
                log("PAGE", format!("GET {} -> 200 OK", path));
                let html = if let Some(rt) = p.runtime.as_ref() {
                    let session = sessions.entry(sid.clone()).or_default();
                    let st = session.entry(path.to_string()).or_insert_with(|| {
                        let mut m = HashMap::new();
                        for (k, v) in &rt.state {
                            m.insert(k.clone(), *v);
                        }
                        m
                    });
                    render_syx_page(&manifest, rt, st)
                } else {
                    p.html.clone()
                };
                let mut resp = tiny_http::Response::from_string(html);
                resp.add_header(
                    tiny_http::Header::from_bytes(
                        &b"Content-Type"[..],
                        &b"text/html; charset=utf-8"[..],
                    )
                    .unwrap(),
                );
                if let Some(sid) = new_sid {
                    resp.add_header(
                        tiny_http::Header::from_bytes(
                            &b"Set-Cookie"[..],
                            format!("sy_sid={}; Path=/", sid).as_bytes(),
                        )
                        .unwrap(),
                    );
                }
                let _ = req.respond(resp);
                continue;
            }
        }

        let req_method = match req.method() {
            tiny_http::Method::Get => "GET",
            tiny_http::Method::Post => "POST",
            tiny_http::Method::Put => "PUT",
            tiny_http::Method::Delete => "DELETE",
            tiny_http::Method::Head => "HEAD",
            tiny_http::Method::Options => "OPTIONS",
            tiny_http::Method::Patch => "PATCH",
            _ => "GET",
        };

        if let Some(a) = manifest
            .apis
            .iter()
            .find(|x| x.route == path && x.method.eq_ignore_ascii_case(req_method))
        {
            log("API", format!("{} {} -> 200 OK", req_method, path));
            let mut resp = tiny_http::Response::from_string(a.body.clone());
            resp.add_header(tiny_http::Header::from_bytes(&b"Content-Type"[..], a.content_type.as_bytes()).unwrap());
            if let Some(sid) = new_sid {
                resp.add_header(
                    tiny_http::Header::from_bytes(
                        &b"Set-Cookie"[..],
                        format!("sy_sid={}; Path=/", sid).as_bytes(),
                    )
                    .unwrap(),
                );
            }
            let _ = req.respond(resp);
            continue;
        }

        if path.starts_with("/api") {
            if let Some(base) = manifest.api_proxy.as_deref() {
                log("PROXY", format!("{} {} -> {}", req_method, path, base));
                match proxy_request(&mut req, base) {
                    Ok(mut resp) => {
                        if let Some(sid) = new_sid {
                            resp.add_header(
                                tiny_http::Header::from_bytes(
                                    &b"Set-Cookie"[..],
                                    format!("sy_sid={}; Path=/", sid).as_bytes(),
                                )
                                .unwrap(),
                            );
                        }
                        let _ = req.respond(resp);
                        continue;
                    }
                    Err(e) => {
                        let resp = tiny_http::Response::from_string(e).with_status_code(502);
                        let _ = req.respond(resp);
                        continue;
                    }
                }
            }
        }

        log("MISS", format!("{} {} -> 404 Not Found", req_method, path));
        let resp = tiny_http::Response::from_string("Not Found").with_status_code(404);
        let _ = req.respond(resp);
    }
}
