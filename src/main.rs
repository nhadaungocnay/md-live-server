mod config;
mod providers;
mod ui;

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Query, State},
    http::{StatusCode, header},
    response::{
        Html, IntoResponse,
        sse::{Event, KeepAlive, Sse},
    },
    routing::{get, post},
};
use chrono::Utc;
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    convert::Infallible,
    fs,
    net::SocketAddr,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Arc, Mutex, RwLock},
    time::Duration,
};
use tokio::net::TcpListener;
use tokio::sync::{Notify, broadcast, mpsc};
use tokio_stream::wrappers::BroadcastStream;
use tokio_stream::StreamExt as _;

use config::{
    AppConfig, MAX_RECENT_DIRS, TreeCacheEntry, TreeDiskCache, expand_home, is_existing_dir,
    is_markdown_file, load_config, load_env, load_tree_cache, safe_path, save_config,
    save_tree_cache, walk_markdown_files,
};
use providers::{
    AgentStreamEvent, ProviderConfig, fetch_provider_models, merge_agent_config,
    sanitize_agents_for_client, stream_agent_response,
};
use ui::{
    ICON_PNG, escape_html, render_markdown, shell_html, sidebar_html, welcome_main_html,
};

struct AppState {
    app_root: PathBuf,
    dropped_dir: PathBuf,
    mermaid_js_path: PathBuf,
    host: String,
    active_port: RwLock<u16>,
    agent_enabled: bool,
    default_agy_cmd: String,
    notes_dir_override: Option<PathBuf>,
    config: RwLock<AppConfig>,
    current_dir: RwLock<PathBuf>,
    dropped_label: RwLock<Option<String>>,
    disk_cache: RwLock<TreeDiskCache>,
    mem_cache: RwLock<HashMap<PathBuf, TreeCacheEntry>>,
    events_tx: broadcast::Sender<String>,
    watcher: Mutex<Option<(PathBuf, RecommendedWatcher)>>,
    shutdown: Arc<Notify>,
}

impl AppState {
    fn get_notes_dir(&self) -> PathBuf {
        if let Some(ref ov) = self.notes_dir_override {
            return ov.clone();
        }
        self.current_dir.read().unwrap().join(".notes")
    }

    fn get_tree_data(&self, dir: &Path, force_sync: bool) -> TreeCacheEntry {
        if !force_sync {
            if let Some(entry) = self.mem_cache.read().unwrap().get(dir) {
                return entry.clone();
            }
            if dir != self.dropped_dir {
                let key = dir.to_string_lossy().to_string();
                if let Some(entry) = self.disk_cache.read().unwrap().get(&key).cloned() {
                    self.mem_cache
                        .write()
                        .unwrap()
                        .insert(dir.to_path_buf(), entry.clone());
                    return entry;
                }
            }
        }

        let files = walk_markdown_files(dir);
        let entry = TreeCacheEntry {
            updated_at: Utc::now().to_rfc3339(),
            files,
        };
        self.mem_cache
            .write()
            .unwrap()
            .insert(dir.to_path_buf(), entry.clone());
        if dir != self.dropped_dir {
            let key = dir.to_string_lossy().to_string();
            let mut dc = self.disk_cache.write().unwrap();
            dc.insert(key, entry.clone());
            save_tree_cache(&self.app_root, &dc);
        }
        entry
    }

    fn watch_active_file(&self, abs_file: Option<&Path>) {
        let target = abs_file.map(|p| p.to_path_buf());
        let mut guard = self.watcher.lock().unwrap();
        if let Some((ref cur_path, _)) = *guard
            && target.as_ref() == Some(cur_path)
        {
            return;
        }
        *guard = None;

        let Some(path) = target else {
            return;
        };
        if !path.is_file() {
            return;
        }
        let tx = self.events_tx.clone();
        let fname = path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string();
        if let Ok(mut w) = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            if res.is_ok() {
                let _ = tx.send(json!({ "file": fname }).to_string());
            }
        }) && w.watch(&path, RecursiveMode::NonRecursive).is_ok()
        {
            *guard = Some((path, w));
        }
    }

    fn set_workspace_dir(&self, new_dir: &Path, save_recent: bool, label: Option<String>) -> Result<(), String> {
        if !is_existing_dir(new_dir) {
            return Err(format!("Thư mục không tồn tại: {}", new_dir.display()));
        }
        let resolved = fs::canonicalize(new_dir).unwrap_or_else(|_| new_dir.to_path_buf());
        *self.current_dir.write().unwrap() = resolved.clone();
        *self.dropped_label.write().unwrap() = if resolved == self.dropped_dir {
            Some(label.unwrap_or_else(|| "Tài liệu kéo thả".into()))
        } else {
            None
        };

        if save_recent && resolved != self.dropped_dir {
            let resolved_str = resolved.to_string_lossy().to_string();
            let mut cfg = self.config.write().unwrap();
            cfg.current_dir = Some(resolved_str.clone());
            let mut recents = vec![resolved_str.clone()];
            for d in &cfg.recent_dirs {
                if d != &resolved_str && Path::new(d).is_dir() && recents.len() < MAX_RECENT_DIRS {
                    recents.push(d.clone());
                }
            }
            cfg.recent_dirs = recents;
            save_config(&self.app_root, &cfg);
        }

        self.watch_active_file(None);
        Ok(())
    }
}

fn resolve_app_root() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        // If running from target/release/md-live-server, walk up to project root if md-server.mjs / icon.png exists
        for anc in exe.ancestors().skip(1) {
            if anc.join("node_modules/mermaid/dist/mermaid.min.js").is_file()
                || anc.join("Cargo.toml").is_file()
            {
                return anc.to_path_buf();
            }
        }
    }
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

fn main() -> std::process::ExitCode {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .max_blocking_threads(8)
        .build()
        .expect("tokio runtime");

    match rt.block_on(async_main()) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("md-live-server: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}

async fn async_main() -> Result<(), String> {
    let app_root = resolve_app_root();
    load_env(&app_root);

    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!(
            "md-live-server (Rust)\n\nUsage:\n  md-live-server [docs_dir] [options]\n\nOptions:\n  -p, --port <number>  Port (default: 3456)\n  -H, --host <host>    Host (default: localhost)\n  -d, --dir <path>     Documents directory\n  -o, --open           Open app/browser on start\n  --no-agent           Disable AI Agent\n"
        );
        return Ok(());
    }

    let get_arg = |flags: &[&str]| -> Option<String> {
        for flag in flags {
            if let Some(idx) = args.iter().position(|a| a == flag)
                && let Some(val) = args.get(idx + 1)
                && !val.starts_with('-')
            {
                return Some(val.clone());
            }
        }
        None
    };

    let port: u16 = get_arg(&["--port", "-p"])
        .or_else(|| std::env::var("PORT").ok())
        .and_then(|s| s.parse().ok())
        .unwrap_or(3456);
    let host = get_arg(&["--host", "-H"])
        .or_else(|| std::env::var("HOST").ok())
        .unwrap_or_else(|| "localhost".into());
    let auto_open = args.iter().any(|a| a == "--open" || a == "-o")
        || std::env::var("AUTO_OPEN").is_ok_and(|v| v == "true");
    let agent_enabled = !args.iter().any(|a| a == "--no-agent")
        && std::env::var("AGENT_ENABLED").map_or(true, |v| v != "false");
    let default_agy_cmd = get_arg(&["--agent-cmd"])
        .or_else(|| std::env::var("AGENT_COMMAND").ok())
        .unwrap_or_else(|| "agy --continue --print".into());
    let notes_dir_override = std::env::var("NOTES_DIR").ok().map(|v| {
        let p = expand_home(&v);
        if p.is_absolute() { p } else { app_root.join(p) }
    });

    let dropped_dir = app_root.join(".dropped");
    let mut cfg = load_config(&app_root, &dropped_dir, &default_agy_cmd);

    let initial_dir = get_arg(&["--dir", "-d"])
        .map(|s| {
            let p = expand_home(&s);
            if p.is_absolute() { p } else { std::env::current_dir().unwrap_or_else(|_| app_root.clone()).join(p) }
        })
        .filter(|p| p.is_dir())
        .or_else(|| cfg.current_dir.as_ref().map(PathBuf::from).filter(|p| p.is_dir()))
        .or_else(|| {
            std::env::var("DOCS_DIR").ok().map(|s| {
                let p = expand_home(&s);
                if p.is_absolute() { p } else { app_root.join(p) }
            }).filter(|p| p.is_dir())
        })
        .or_else(|| {
            ["sample", "samples", "docs", "_workspace"]
                .iter()
                .map(|n| app_root.join(n))
                .find(|p| p.is_dir())
        })
        .unwrap_or_else(|| app_root.clone());

    if cfg.current_dir.is_none() && initial_dir != dropped_dir {
        let s = initial_dir.to_string_lossy().to_string();
        cfg.current_dir = Some(s.clone());
        if !cfg.recent_dirs.contains(&s) {
            cfg.recent_dirs.insert(0, s);
            cfg.recent_dirs.truncate(MAX_RECENT_DIRS);
        }
        save_config(&app_root, &cfg);
    }

    let (events_tx, _) = broadcast::channel(64);
    let shutdown = Arc::new(Notify::new());
    let disk_cache = load_tree_cache(&app_root);
    let mermaid_js_path = app_root.join("node_modules/mermaid/dist/mermaid.min.js");

    let state = Arc::new(AppState {
        app_root: app_root.clone(),
        dropped_dir,
        mermaid_js_path,
        host: host.clone(),
        active_port: RwLock::new(port),
        agent_enabled,
        default_agy_cmd,
        notes_dir_override,
        config: RwLock::new(cfg),
        current_dir: RwLock::new(initial_dir),
        dropped_label: RwLock::new(None),
        disk_cache: RwLock::new(disk_cache),
        mem_cache: RwLock::new(HashMap::new()),
        events_tx,
        watcher: Mutex::new(None),
        shutdown: shutdown.clone(),
    });

    // Bind port (auto-increment up to 10 times if busy)
    let mut listener = None;
    let mut bound_port = port;
    for offset in 0..=10u16 {
        let try_port = port.saturating_add(offset);
        let addr_str = if host == "localhost" {
            format!("127.0.0.1:{try_port}")
        } else {
            format!("{host}:{try_port}")
        };
        if let Ok(l) = TcpListener::bind(&addr_str).await {
            bound_port = try_port;
            listener = Some(l);
            break;
        }
    }
    let listener = listener.ok_or_else(|| format!("Không thể mở cổng {port}"))?;
    *state.active_port.write().unwrap() = bound_port;

    let tree_data = state.get_tree_data(&state.current_dir.read().unwrap().clone(), false);
    let display_url = format!("http://localhost:{bound_port}");
    println!("\n🚀 MD Live Server (Rust) running at: {display_url}");
    println!(
        "📁 Serving documents from:           {} ({} files cached)",
        state.current_dir.read().unwrap().display(),
        tree_data.files.len()
    );

    if auto_open {
        open_app_or_browser(&display_url, &app_root);
    }

    let app = Router::new()
        .route("/", get(page_viewer))
        .route("/index.html", get(page_viewer))
        .route("/icon.png", get(serve_icon))
        .route("/manifest.webmanifest", get(serve_manifest))
        .route("/mermaid.min.js", get(serve_mermaid_js))
        .route("/api/workspace", get(api_get_workspace).post(api_post_workspace))
        .route("/api/workspace/recent", axum::routing::delete(api_delete_recent))
        .route("/api/pick-folder", post(api_pick_folder))
        .route("/api/pick-file", post(api_pick_file))
        .route("/api/drop", post(api_drop).layer(DefaultBodyLimit::max(50 * 1024 * 1024)))
        .route("/api/sync", post(api_sync))
        .route("/api/files", get(api_files))
        .route("/api/file", get(api_file))
        .route(
            "/api/agents",
            get(api_get_agents).post(api_post_agents).delete(api_delete_agents),
        )
        .route("/api/agents/test", post(api_test_agent))
        .route("/api/agents/models", post(api_list_agent_models))
        .route("/api/note", post(api_note))
        .route("/api/events", get(api_events))
        .route("/api/shutdown", post(api_shutdown))
        .with_state(state.clone());

    let shutdown_wait = shutdown.clone();
    axum::serve(listener, app)
        .with_graceful_shutdown(async move {
            shutdown_wait.notified().await;
        })
        .await
        .map_err(|e| e.to_string())?;

    Ok(())
}

fn open_app_or_browser(url: &str, app_root: &Path) {
    #[cfg(target_os = "macos")]
    {
        for candidate in [
            PathBuf::from("/Applications/MD Live Server.app"),
            app_root.join("MD Live Server.app"),
        ] {
            if candidate.exists() {
                let _ = std::process::Command::new("open")
                    .arg("-a")
                    .arg(candidate)
                    .spawn();
                return;
            }
        }
        let _ = std::process::Command::new("open").arg(url).spawn();
    }
    #[cfg(target_os = "windows")]
    {
        let _ = app_root;
        let _ = std::process::Command::new("cmd").args(["/c", "start", "", url]).spawn();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = app_root;
        let _ = std::process::Command::new("xdg-open").arg(url).spawn();
    }
}

#[derive(Deserialize)]
struct PathQuery {
    path: Option<String>,
}

async fn page_viewer(
    State(state): State<Arc<AppState>>,
    Query(q): Query<PathQuery>,
) -> impl IntoResponse {
    let cur_dir = state.current_dir.read().unwrap().clone();
    let tree_data = state.get_tree_data(&cur_dir, false);
    let rel = q.path.unwrap_or_default();

    let mut title = "MD Live Server".to_string();
    let main_html = if rel.is_empty() {
        state.watch_active_file(None);
        let recents = state.config.read().unwrap().recent_dirs.clone();
        welcome_main_html(&cur_dir, &recents, &tree_data.files)
    } else if let Some(abs) = safe_path(&cur_dir, &rel)
        && abs.is_file()
    {
        state.watch_active_file(Some(&abs));
        let md = fs::read_to_string(&abs).unwrap_or_default();
        let body = render_markdown(&md);
        let fname = Path::new(&rel)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(&rel);
        title = format!("{fname} — MD Live Server");
        format!(
            "<div style=\"margin-bottom:24px;padding-bottom:12px;border-bottom:1px solid #d0d7de;\">\
                <h1 style=\"margin:0 0 6px 0;font-size:24px;\">{}</h1>\
                <div style=\"font-size:12px;color:#656d76;font-family:monospace;\">{}</div>\
            </div>\
            <article id=\"doc-article\">{body}</article>",
            escape_html(fname),
            escape_html(&rel)
        )
    } else {
        state.watch_active_file(None);
        "<div style=\"padding:20px 0;\"><p style=\"color:#cf222e;font-weight:600;\">⚠️ File không tồn tại hoặc ngoài phạm vi thư mục tài liệu hiện tại.</p><p><a href=\"/\">← Quay lại trang chính</a></p></div>".into()
    };

    let is_dropped = cur_dir == state.dropped_dir;
    let dropped_label = state.dropped_label.read().unwrap().clone();
    let recents = state.config.read().unwrap().recent_dirs.clone();
    let sidebar = sidebar_html(
        &cur_dir,
        is_dropped,
        dropped_label.as_deref(),
        &recents,
        &tree_data,
        &rel,
    );
    Html(shell_html(
        &title,
        &sidebar,
        &main_html,
        &rel,
        &cur_dir,
        state.agent_enabled,
    ))
}

async fn serve_icon() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "image/png"), (header::CACHE_CONTROL, "public, max-age=86400")],
        ICON_PNG,
    )
}

async fn serve_manifest() -> impl IntoResponse {
    let manifest = r##"{"id":"/","name":"MD Live Server","short_name":"MD Live","start_url":"/","display":"standalone","background_color":"#ffffff","theme_color":"#ffffff","icons":[{"src":"/icon.png","sizes":"512x512","type":"image/png"}]}"##;
    ([(header::CONTENT_TYPE, "application/manifest+json; charset=utf-8")], manifest)
}

async fn serve_mermaid_js(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    match tokio::fs::read(&state.mermaid_js_path).await {
        Ok(bytes) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "application/javascript; charset=utf-8")],
            bytes,
        )
            .into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn api_get_workspace(State(state): State<Arc<AppState>>) -> Json<Value> {
    let cur_dir = state.current_dir.read().unwrap().clone();
    let tree_data = state.get_tree_data(&cur_dir, false);
    let recents = state.config.read().unwrap().recent_dirs.clone();
    let port = *state.active_port.read().unwrap();
    Json(json!({
        "app": "md-live-server",
        "currentDir": cur_dir.to_string_lossy(),
        "isDroppedWorkspace": cur_dir == state.dropped_dir,
        "droppedLabel": *state.dropped_label.read().unwrap(),
        "recentDirs": recents,
        "filesCount": tree_data.files.len(),
        "updatedAt": tree_data.updated_at,
        "port": port,
        "host": state.host,
        "agentEnabled": state.agent_enabled,
    }))
}

#[derive(Deserialize)]
struct WorkspacePost {
    path: Option<String>,
}

async fn api_post_workspace(
    State(state): State<Arc<AppState>>,
    Json(body): Json<WorkspacePost>,
) -> (StatusCode, Json<Value>) {
    let raw = body.path.unwrap_or_default().trim().to_string();
    if raw.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "Vui lòng nhập đường dẫn." })),
        );
    }
    let expanded = expand_home(&raw);
    let resolved = if expanded.is_absolute() {
        expanded
    } else {
        state.current_dir.read().unwrap().join(expanded)
    };
    if !resolved.exists() {
        return (
            StatusCode::NOT_FOUND,
            Json(json!({ "ok": false, "error": format!("Đường dẫn không tồn tại: {}", resolved.display()) })),
        );
    }
    if resolved.is_dir() {
        if let Err(e) = state.set_workspace_dir(&resolved, true, None) {
            return (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": e })));
        }
        let recents = state.config.read().unwrap().recent_dirs.clone();
        return (
            StatusCode::OK,
            Json(json!({ "ok": true, "currentDir": resolved.to_string_lossy(), "recentDirs": recents })),
        );
    }
    if resolved.is_file() {
        let name = resolved.file_name().and_then(|s| s.to_str()).unwrap_or("");
        if !is_markdown_file(name) {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "ok": false, "error": "File được chọn không phải file Markdown (.md/.markdown)." })),
            );
        }
        let parent = resolved.parent().unwrap_or(&resolved).to_path_buf();
        if let Err(e) = state.set_workspace_dir(&parent, true, None) {
            return (StatusCode::BAD_REQUEST, Json(json!({ "ok": false, "error": e })));
        }
        let recents = state.config.read().unwrap().recent_dirs.clone();
        return (
            StatusCode::OK,
            Json(json!({
                "ok": true,
                "currentDir": parent.to_string_lossy(),
                "recentDirs": recents,
                "openPath": name
            })),
        );
    }
    (
        StatusCode::BAD_REQUEST,
        Json(json!({ "ok": false, "error": "Đường dẫn không hợp lệ." })),
    )
}

async fn api_delete_recent(
    State(state): State<Arc<AppState>>,
    Json(body): Json<WorkspacePost>,
) -> Json<Value> {
    let target = body.path.unwrap_or_default();
    let recents = {
        let mut cfg = state.config.write().unwrap();
        cfg.recent_dirs.retain(|d| d != &target);
        save_config(&state.app_root, &cfg);
        cfg.recent_dirs.clone()
    };
    {
        let mut dc = state.disk_cache.write().unwrap();
        if dc.remove(&target).is_some() {
            save_tree_cache(&state.app_root, &dc);
        }
    }
    state.mem_cache.write().unwrap().remove(Path::new(&target));
    Json(json!({ "ok": true, "recentDirs": recents }))
}

fn run_native_picker(is_folder: bool) -> Result<Option<String>, String> {
    #[cfg(target_os = "macos")]
    {
        let script = if is_folder {
            r#"POSIX path of (choose folder with prompt "Chọn thư mục chứa tài liệu Markdown (.md):")"#
        } else {
            r#"POSIX path of (choose file with prompt "Chọn file Markdown (.md) để xem:")"#
        };
        let out = std::process::Command::new("osascript")
            .args(["-e", script])
            .output()
            .map_err(|e| e.to_string())?;
        if !out.status.success() {
            return Ok(None);
        }
        let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if s.is_empty() {
            return Ok(None);
        }
        let trimmed = if s.len() > 1 && s.ends_with('/') {
            s[..s.len() - 1].to_string()
        } else {
            s
        };
        Ok(Some(trimmed))
    }
    #[cfg(target_os = "windows")]
    {
        let ps = if is_folder {
            r#"Add-Type -AssemblyName System.Windows.Forms; $f = New-Object System.Windows.Forms.FolderBrowserDialog; if ($f.ShowDialog() -eq "OK") { Write-Output $f.SelectedPath }"#
        } else {
            r#"Add-Type -AssemblyName System.Windows.Forms; $f = New-Object System.Windows.Forms.OpenFileDialog; $f.Filter = "Markdown files (*.md;*.markdown)|*.md;*.markdown|All files (*.*)|*.*"; if ($f.ShowDialog() -eq "OK") { Write-Output $f.FileName }"#
        };
        let out = std::process::Command::new("powershell")
            .args(["-NoProfile", "-STA", "-Command", ps])
            .output()
            .map_err(|e| e.to_string())?;
        let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
        Ok(if s.is_empty() { None } else { Some(s) })
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let args = if is_folder {
            vec!["--file-selection", "--directory"]
        } else {
            vec!["--file-selection"]
        };
        let out = std::process::Command::new("zenity")
            .args(args)
            .output()
            .map_err(|e| e.to_string())?;
        let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
        Ok(if s.is_empty() { None } else { Some(s) })
    }
}

async fn api_pick_folder(State(state): State<Arc<AppState>>) -> Json<Value> {
    match tokio::task::spawn_blocking(|| run_native_picker(true)).await {
        Ok(Ok(Some(chosen))) => {
            let p = PathBuf::from(&chosen);
            if let Err(e) = state.set_workspace_dir(&p, true, None) {
                return Json(json!({ "ok": false, "error": e }));
            }
            let recents = state.config.read().unwrap().recent_dirs.clone();
            Json(json!({ "ok": true, "currentDir": chosen, "recentDirs": recents }))
        }
        Ok(Ok(None)) => Json(json!({ "ok": false, "cancelled": true })),
        Ok(Err(e)) => Json(json!({ "ok": false, "error": e })),
        Err(e) => Json(json!({ "ok": false, "error": e.to_string() })),
    }
}

async fn api_pick_file(State(state): State<Arc<AppState>>) -> Json<Value> {
    match tokio::task::spawn_blocking(|| run_native_picker(false)).await {
        Ok(Ok(Some(chosen))) => {
            let p = PathBuf::from(&chosen);
            let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
            if !p.is_file() || !is_markdown_file(name) {
                return Json(json!({ "ok": false, "error": "Vui lòng chọn file có đuôi .md hoặc .markdown." }));
            }
            let parent = p.parent().unwrap_or(&p).to_path_buf();
            if let Err(e) = state.set_workspace_dir(&parent, true, None) {
                return Json(json!({ "ok": false, "error": e }));
            }
            let recents = state.config.read().unwrap().recent_dirs.clone();
            Json(json!({
                "ok": true,
                "currentDir": parent.to_string_lossy(),
                "recentDirs": recents,
                "openPath": name
            }))
        }
        Ok(Ok(None)) => Json(json!({ "ok": false, "cancelled": true })),
        Ok(Err(e)) => Json(json!({ "ok": false, "error": e })),
        Err(e) => Json(json!({ "ok": false, "error": e.to_string() })),
    }
}

#[derive(Deserialize)]
struct DropFile {
    path: String,
    content: Option<String>,
}

#[derive(Deserialize)]
struct DropPayload {
    files: Vec<DropFile>,
    label: Option<String>,
}

async fn api_drop(
    State(state): State<Arc<AppState>>,
    Json(body): Json<DropPayload>,
) -> (StatusCode, Json<Value>) {
    let mut valid = Vec::new();
    for item in body.files {
        let norm: String = item
            .path
            .replace('\\', "/")
            .split('/')
            .filter(|s| !s.is_empty() && *s != "." && *s != "..")
            .collect::<Vec<_>>()
            .join("/");
        if !norm.is_empty() && is_markdown_file(&norm) {
            valid.push((norm, item.content.unwrap_or_default()));
        }
    }
    if valid.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "Không tìm thấy file .md hợp lệ." })),
        );
    }
    let _ = fs::remove_dir_all(&state.dropped_dir);
    let _ = fs::create_dir_all(&state.dropped_dir);

    let mut saved_paths = Vec::new();
    for (rel, content) in valid {
        if let Some(dest) = safe_path(&state.dropped_dir, &rel) {
            if let Some(parent) = dest.parent() {
                let _ = fs::create_dir_all(parent);
            }
            if fs::write(&dest, content).is_ok() {
                saved_paths.push(rel);
            }
        }
    }

    state.mem_cache.write().unwrap().insert(
        state.dropped_dir.clone(),
        TreeCacheEntry {
            updated_at: Utc::now().to_rfc3339(),
            files: saved_paths.clone(),
        },
    );
    let _ = state.set_workspace_dir(&state.dropped_dir, false, body.label);

    (
        StatusCode::OK,
        Json(json!({
            "ok": true,
            "currentDir": state.dropped_dir.to_string_lossy(),
            "openPath": saved_paths.first().cloned().unwrap_or_default(),
            "count": saved_paths.len(),
            "files": saved_paths
        })),
    )
}

async fn api_sync(State(state): State<Arc<AppState>>) -> Json<Value> {
    let cur_dir = state.current_dir.read().unwrap().clone();
    let data = state.get_tree_data(&cur_dir, true);
    Json(json!({
        "ok": true,
        "filesCount": data.files.len(),
        "updatedAt": data.updated_at
    }))
}

async fn api_files(State(state): State<Arc<AppState>>) -> Json<Vec<String>> {
    let cur_dir = state.current_dir.read().unwrap().clone();
    Json(state.get_tree_data(&cur_dir, false).files)
}

async fn api_file(
    State(state): State<Arc<AppState>>,
    Query(q): Query<PathQuery>,
) -> (StatusCode, Json<Value>) {
    let rel = q.path.unwrap_or_default();
    let cur_dir = state.current_dir.read().unwrap().clone();
    if let Some(abs) = safe_path(&cur_dir, &rel)
        && abs.is_file()
    {
        state.watch_active_file(Some(&abs));
        let md = fs::read_to_string(&abs).unwrap_or_default();
        let html = render_markdown(&md);
        return (StatusCode::OK, Json(json!({ "rel": rel, "html": html, "md": md })));
    }
    (StatusCode::NOT_FOUND, Json(json!({ "error": "File not found" })))
}

async fn api_get_agents(State(state): State<Arc<AppState>>) -> Json<Value> {
    let cfg = state.config.read().unwrap();
    let agents = cfg
        .agents
        .as_ref()
        .cloned()
        .unwrap_or_else(|| merge_agent_config(None, &state.default_agy_cmd));
    Json(json!(sanitize_agents_for_client(&agents)))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AgentsPostPayload {
    create: Option<bool>,
    active_provider_id: Option<String>,
    provider: Option<Value>,
}

async fn api_post_agents(
    State(state): State<Arc<AppState>>,
    Json(body): Json<AgentsPostPayload>,
) -> Json<Value> {
    let mut cfg = state.config.write().unwrap();
    let mut agents_cfg = cfg
        .agents
        .take()
        .unwrap_or_else(|| merge_agent_config(None, &state.default_agy_cmd));
    let mut created_id: Option<String> = None;

    if body.create == Some(true)
        && let Some(ref p) = body.provider
    {
        let group = p.get("group").and_then(|v| v.as_str()).unwrap_or("agent");
        let is_api = group == "provider" || p.get("type").and_then(|v| v.as_str()) == Some("openai");
        let name = p
            .get("name")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(if is_api { "Custom Provider" } else { "Custom CLI" })
            .to_string();
        let ts = Utc::now().timestamp_millis();
        let id = format!("{}-{ts}", if is_api { "custom-api" } else { "custom-cli" });
        let entry = if is_api {
            ProviderConfig {
                id: id.clone(),
                name,
                group: "provider".into(),
                provider_type: "openai".into(),
                enabled: true,
                custom: true,
                base_url: p.get("baseUrl").and_then(|v| v.as_str()).unwrap_or("").trim().into(),
                model: p.get("model").and_then(|v| v.as_str()).unwrap_or("").trim().into(),
                api_key: p.get("apiKey").and_then(|v| v.as_str()).unwrap_or("").trim().into(),
                requires_key: false,
                ..Default::default()
            }
        } else {
            ProviderConfig {
                id: id.clone(),
                name,
                group: "agent".into(),
                provider_type: "cli".into(),
                enabled: true,
                custom: true,
                command: p.get("command").and_then(|v| v.as_str()).unwrap_or("").trim().into(),
                model: p.get("model").and_then(|v| v.as_str()).unwrap_or("").trim().into(),
                model_flag: "-m".into(),
                ..Default::default()
            }
        };
        agents_cfg.providers.push(entry);
        agents_cfg.active_provider_id = id.clone();
        created_id = Some(id);
    } else {
        if let Some(ref active_id) = body.active_provider_id
            && agents_cfg.providers.iter().any(|p| &p.id == active_id)
        {
            agents_cfg.active_provider_id = active_id.clone();
        }
        if let Some(ref p) = body.provider
            && let Some(id) = p.get("id").and_then(|v| v.as_str())
            && let Some(cur) = agents_cfg.providers.iter_mut().find(|x| x.id == id)
        {
            if let Some(n) = p.get("name").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty()) {
                cur.name = n.to_string();
            }
            if let Some(en) = p.get("enabled").and_then(|v| v.as_bool()) {
                cur.enabled = en;
            }
            if cur.provider_type == "cli" {
                if let Some(c) = p.get("command").and_then(|v| v.as_str()) {
                    cur.command = c.to_string();
                }
                if let Some(m) = p.get("model").and_then(|v| v.as_str()) {
                    cur.model = m.to_string();
                }
            } else {
                if let Some(b) = p.get("baseUrl").and_then(|v| v.as_str()) {
                    cur.base_url = b.to_string();
                }
                if let Some(m) = p.get("model").and_then(|v| v.as_str()) {
                    cur.model = m.to_string();
                }
                if let Some(k) = p.get("apiKey").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty()) {
                    cur.api_key = k.to_string();
                }
            }
        }
    }

    let sanitized = sanitize_agents_for_client(&agents_cfg);
    cfg.agents = Some(agents_cfg);
    save_config(&state.app_root, &cfg);
    Json(json!({ "ok": true, "createdId": created_id, "agents": sanitized }))
}

#[derive(Deserialize)]
struct DeleteAgentPayload {
    id: String,
}

async fn api_delete_agents(
    State(state): State<Arc<AppState>>,
    Json(body): Json<DeleteAgentPayload>,
) -> (StatusCode, Json<Value>) {
    let mut cfg = state.config.write().unwrap();
    let mut agents_cfg = cfg
        .agents
        .take()
        .unwrap_or_else(|| merge_agent_config(None, &state.default_agy_cmd));

    let is_custom = agents_cfg
        .providers
        .iter()
        .any(|p| p.id == body.id && p.custom);
    if !is_custom {
        cfg.agents = Some(agents_cfg);
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "ok": false, "error": "Chỉ có thể xóa các mục do bạn tự thêm." })),
        );
    }

    agents_cfg.providers.retain(|p| p.id != body.id);
    if agents_cfg.active_provider_id == body.id {
        agents_cfg.active_provider_id = "agy".into();
    }
    let sanitized = sanitize_agents_for_client(&agents_cfg);
    cfg.agents = Some(agents_cfg);
    save_config(&state.app_root, &cfg);
    (StatusCode::OK, Json(json!({ "ok": true, "agents": sanitized })))
}

#[derive(Deserialize)]
struct TestAgentPayload {
    provider: Value,
}

async fn api_test_agent(
    State(state): State<Arc<AppState>>,
    Json(body): Json<TestAgentPayload>,
) -> Json<Value> {
    let id = body.provider.get("id").and_then(|v| v.as_str()).unwrap_or("");
    let saved = {
        let cfg = state.config.read().unwrap();
        cfg.agents
            .as_ref()
            .and_then(|a| a.providers.iter().find(|p| p.id == id).cloned())
    };
    let Some(mut p) = saved else {
        return Json(json!({ "ok": false, "error": "Provider không tồn tại." }));
    };

    if p.provider_type == "cli" {
        if let Some(c) = body.provider.get("command").and_then(|v| v.as_str()) {
            p.command = c.to_string();
        }
        if let Some(m) = body.provider.get("model").and_then(|v| v.as_str()) {
            p.model = m.to_string();
        }
    } else {
        if let Some(b) = body.provider.get("baseUrl").and_then(|v| v.as_str()) {
            p.base_url = b.to_string();
        }
        if let Some(m) = body.provider.get("model").and_then(|v| v.as_str()) {
            p.model = m.to_string();
        }
        if let Some(k) = body.provider.get("apiKey").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty()) {
            p.api_key = k.to_string();
        }
    }

    let cur_dir = state.current_dir.read().unwrap().clone();
    let (tx, mut rx) = mpsc::channel(32);
    tokio::spawn(async move {
        stream_agent_response(p, "Reply with OK".into(), None, &cur_dir, tx).await;
    });

    let mut reply = String::new();
    let timeout = tokio::time::sleep(Duration::from_secs(15));
    tokio::pin!(timeout);

    loop {
        tokio::select! {
            _ = &mut timeout => {
                return Json(json!({ "ok": false, "error": "Timeout (15s)" }));
            }
            ev = rx.recv() => {
                match ev {
                    Some(AgentStreamEvent::Chunk { text, .. }) => reply.push_str(&text),
                    Some(AgentStreamEvent::Done { code }) => {
                        if code != 0 && reply.trim().is_empty() {
                            return Json(json!({ "ok": false, "error": format!("Exit code {code}") }));
                        }
                        let short: String = reply.trim().chars().take(120).collect();
                        return Json(json!({ "ok": true, "reply": if short.is_empty() { "OK".into() } else { short } }));
                    }
                    Some(AgentStreamEvent::Error { message }) => {
                        return Json(json!({ "ok": false, "error": message }));
                    }
                    None => break,
                }
            }
        }
    }
    Json(json!({ "ok": true, "reply": "OK" }))
}

async fn api_list_agent_models(
    State(state): State<Arc<AppState>>,
    Json(body): Json<TestAgentPayload>,
) -> Json<Value> {
    let id = body.provider.get("id").and_then(|v| v.as_str()).unwrap_or("");
    let saved = {
        let cfg = state.config.read().unwrap();
        cfg.agents
            .as_ref()
            .and_then(|a| a.providers.iter().find(|p| p.id == id).cloned())
    };
    let Some(mut p) = saved else {
        return Json(json!({ "ok": false, "error": "Provider không tồn tại." }));
    };

    if p.provider_type == "cli" {
        if let Some(c) = body.provider.get("command").and_then(|v| v.as_str()) {
            p.command = c.to_string();
        }
    } else {
        if let Some(b) = body.provider.get("baseUrl").and_then(|v| v.as_str()) {
            p.base_url = b.to_string();
        }
        if let Some(k) = body
            .provider
            .get("apiKey")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            p.api_key = k.to_string();
        }
    }

    let cur_dir = state.current_dir.read().unwrap().clone();
    match fetch_provider_models(&p, &cur_dir).await {
        Ok(models) => Json(json!({ "ok": true, "models": models })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NotePayload {
    path: Option<String>,
    selection: Option<String>,
    note: Option<String>,
    provider_id: Option<String>,
    include_file_context: Option<bool>,
}

async fn api_note(
    State(state): State<Arc<AppState>>,
    Json(body): Json<NotePayload>,
) -> impl IntoResponse {
    let rel = body.path.unwrap_or_default();
    let selection = body.selection.unwrap_or_default();
    let note = body.note.unwrap_or_default();
    let cur_dir = state.current_dir.read().unwrap().clone();

    let mut prompt = format!(
        "[WEB NOTE] File: {}\nSelection:\n> {}\nNote:\n{}",
        if rel.is_empty() { "(no file)" } else { &rel },
        if selection.is_empty() { "(empty)" } else { &selection },
        if note.is_empty() { "(empty)" } else { &note }
    );

    if body.include_file_context == Some(true)
        && !rel.is_empty()
        && let Some(abs) = safe_path(&cur_dir, &rel)
        && abs.is_file()
        && let Ok(raw_md) = fs::read_to_string(&abs)
    {
        let sliced: String = raw_md.chars().take(24_000).collect();
        prompt.push_str(&format!("\n\n--- FULL FILE CONTEXT ({rel}) ---\n{sliced}"));
    }

    let notes_dir = state.get_notes_dir();
    let _ = fs::create_dir_all(&notes_dir);
    let ts = Utc::now().format("%Y-%m-%dT%H-%M-%S%.3fZ").to_string();
    let note_file = notes_dir.join(format!("{ts}.md"));
    let _ = fs::write(&note_file, format!("# Note from Web Viewer\n\n{prompt}\n"));

    if !state.agent_enabled {
        return Json(json!({ "ok": true, "message": format!("Đã lưu note vào: {}", note_file.display()) })).into_response();
    }

    let provider = {
        let cfg = state.config.read().unwrap();
        let agents = cfg
            .agents
            .as_ref()
            .cloned()
            .unwrap_or_else(|| merge_agent_config(None, &state.default_agy_cmd));
        let target_id = body
            .provider_id
            .unwrap_or_else(|| agents.active_provider_id.clone());
        agents
            .providers
            .into_iter()
            .find(|p| p.id == target_id)
            .unwrap_or_default()
    };

    let (tx, mut rx) = mpsc::channel::<AgentStreamEvent>(64);
    let provider_name = provider.name.clone();
    tokio::spawn(async move {
        stream_agent_response(
            provider,
            prompt,
            Some("Bạn là trợ lý AI tích hợp trong MD Live Server. Hãy trả lời rõ ràng, ngắn gọn.".into()),
            &cur_dir,
            tx,
        )
        .await;
    });

    let stream = async_stream::stream! {
        let mut full_output = String::new();
        while let Some(ev) = rx.recv().await {
            match ev {
                AgentStreamEvent::Chunk { text, stderr } => {
                    if !stderr {
                        full_output.push_str(&text);
                    }
                    yield Ok::<Event, Infallible>(Event::default().data(json!({ "chunk": text, "stderr": stderr }).to_string()));
                }
                AgentStreamEvent::Done { code } => {
                    let _ = fs::OpenOptions::new().append(true).open(&note_file).and_then(|mut f| {
                        use std::io::Write;
                        writeln!(f, "\n---\n## Agent Response ({provider_name}, Exit Code: {code})\n\n{full_output}")
                    });
                    yield Ok::<Event, Infallible>(Event::default().data(json!({ "done": true, "code": code }).to_string()));
                    break;
                }
                AgentStreamEvent::Error { message } => {
                    yield Ok::<Event, Infallible>(Event::default().data(json!({ "error": message }).to_string()));
                    break;
                }
            }
        }
    };

    Sse::new(stream).into_response()
}

async fn api_events(
    State(state): State<Arc<AppState>>,
) -> Sse<impl futures_util::Stream<Item = Result<Event, Infallible>>> {
    let rx = state.events_tx.subscribe();
    let stream = BroadcastStream::new(rx).filter_map(|res| match res {
        Ok(data) => Some(Ok(Event::default().event("reload").data(data))),
        Err(_) => None,
    });
    Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(25)))
}

async fn api_shutdown(State(state): State<Arc<AppState>>) -> Json<Value> {
    let notify = state.shutdown.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(80)).await;
        notify.notify_one();
    });
    Json(json!({ "ok": true, "message": "Server đang tắt..." }))
}
