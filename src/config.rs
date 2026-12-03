use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Component, Path, PathBuf};
use walkdir::WalkDir;

use crate::providers::{AgentsConfig, merge_agent_config};

pub const MAX_RECENT_DIRS: usize = 12;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AppConfig {
    pub current_dir: Option<String>,
    #[serde(default)]
    pub recent_dirs: Vec<String>,
    #[serde(default)]
    pub agents: Option<AgentsConfig>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct TreeCacheEntry {
    pub updated_at: String,
    pub files: Vec<String>,
}

pub type TreeDiskCache = HashMap<String, TreeCacheEntry>;

pub fn expand_home(raw: &str) -> PathBuf {
    if raw == "~" {
        if let Some(h) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
            return PathBuf::from(h);
        }
    } else if let Some(rest) = raw.strip_prefix("~/").or_else(|| raw.strip_prefix("~\\"))
        && let Some(h) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))
    {
        return PathBuf::from(h).join(rest);
    }
    PathBuf::from(raw)
}

pub fn shorten_path(p: &Path) -> String {
    let s = p.to_string_lossy().to_string();
    if let Some(h) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
        let hs = PathBuf::from(h).to_string_lossy().to_string();
        if s == hs {
            return "~".to_string();
        }
        if let Some(rest) = s.strip_prefix(&format!("{hs}{}", std::path::MAIN_SEPARATOR)) {
            return format!("~{}{}", std::path::MAIN_SEPARATOR, rest);
        }
    }
    s
}

pub fn is_existing_dir(p: &Path) -> bool {
    p.is_dir()
}

pub fn is_markdown_file(name: &str) -> bool {
    let base = Path::new(name)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    if base.is_empty() || base.starts_with('.') || base.starts_with("._") {
        return false;
    }
    let lower = base.to_ascii_lowercase();
    lower.ends_with(".md") || lower.ends_with(".markdown")
}

pub fn safe_path(base: &Path, rel: &str) -> Option<PathBuf> {
    if rel.is_empty() || rel.contains('\0') {
        return None;
    }
    let mut joined = base.to_path_buf();
    for comp in Path::new(rel).components() {
        match comp {
            Component::Normal(seg) => joined.push(seg),
            Component::CurDir => {}
            _ => return None,
        }
    }
    if joined.starts_with(base) {
        Some(joined)
    } else {
        None
    }
}

pub fn walk_markdown_files(dir: &Path) -> Vec<String> {
    if !dir.is_dir() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let it = WalkDir::new(dir).into_iter().filter_entry(|e| {
        let name = e.file_name().to_string_lossy();
        if e.depth() == 0 {
            return true;
        }
        if name.starts_with('.') {
            return false;
        }
        if e.file_type().is_dir() && (name == "node_modules" || name == ".notes") {
            return false;
        }
        true
    });

    for entry in it.flatten() {
        if entry.file_type().is_file()
            && let Some(name) = entry.file_name().to_str()
            && is_markdown_file(name)
            && let Ok(rel) = entry.path().strip_prefix(dir)
        {
            out.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
    out
}

pub fn load_env(app_root: &Path) {
    let candidates = [
        std::env::current_dir().ok().map(|d| d.join(".env")),
        Some(app_root.join(".env")),
    ];
    let Some(env_path) = candidates.into_iter().flatten().find(|p| p.is_file()) else {
        return;
    };
    let Ok(content) = fs::read_to_string(env_path) else {
        return;
    };
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some((k, v)) = trimmed.split_once('=') {
            let key = k.trim();
            let val = v.trim().trim_matches(|c| c == '"' || c == '\'');
            if std::env::var_os(key).is_none() {
                unsafe {
                    std::env::set_var(key, val);
                }
            }
        }
    }
}

pub fn load_config(app_root: &Path, dropped_dir: &Path, default_agy_cmd: &str) -> AppConfig {
    let config_file = app_root.join(".md-server-config.json");
    let mut cfg = if let Ok(raw) = fs::read_to_string(&config_file) {
        serde_json::from_str::<AppConfig>(&raw).unwrap_or_default()
    } else {
        AppConfig::default()
    };

    let dropped_str = dropped_dir.to_string_lossy().to_string();
    cfg.recent_dirs.retain(|d| d != &dropped_str && Path::new(d).is_dir());
    cfg.recent_dirs.truncate(MAX_RECENT_DIRS);

    if let Some(ref cur) = cfg.current_dir
        && (cur == &dropped_str || !Path::new(cur).is_dir())
    {
        cfg.current_dir = None;
    }

    cfg.agents = Some(merge_agent_config(cfg.agents.take(), default_agy_cmd));
    cfg
}

pub fn save_config(app_root: &Path, cfg: &AppConfig) {
    let config_file = app_root.join(".md-server-config.json");
    if let Ok(json) = serde_json::to_string_pretty(cfg) {
        let _ = fs::write(&config_file, json);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&config_file, fs::Permissions::from_mode(0o600));
        }
    }
}

pub fn load_tree_cache(app_root: &Path) -> TreeDiskCache {
    let cache_file = app_root.join(".md-tree-cache.json");
    if let Ok(raw) = fs::read_to_string(&cache_file) {
        serde_json::from_str::<TreeDiskCache>(&raw).unwrap_or_default()
    } else {
        HashMap::new()
    }
}

pub fn save_tree_cache(app_root: &Path, cache: &TreeDiskCache) {
    let cache_file = app_root.join(".md-tree-cache.json");
    if let Ok(json) = serde_json::to_string(cache) {
        let _ = fs::write(cache_file, json);
    }
}
