use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::process::Stdio;
use std::sync::{Mutex, OnceLock};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::sync::mpsc;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ProviderConfig {
    pub id: String,
    pub name: String,
    pub group: String,
    #[serde(rename = "type")]
    pub provider_type: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub custom: bool,
    #[serde(default)]
    pub command: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub model_flag: String,
    #[serde(default)]
    pub base_url: String,
    #[serde(default)]
    pub api_key: String,
    #[serde(default)]
    pub requires_key: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AgentsConfig {
    pub active_provider_id: String,
    #[serde(default)]
    pub providers: Vec<ProviderConfig>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SanitizedProvider {
    pub id: String,
    pub name: String,
    pub group: String,
    #[serde(rename = "type")]
    pub provider_type: String,
    pub enabled: bool,
    pub custom: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_flag: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub available: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requires_key: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub has_api_key: Option<bool>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SanitizedAgents {
    pub active_provider_id: String,
    pub providers: Vec<SanitizedProvider>,
}

#[derive(Debug, Clone)]
pub enum AgentStreamEvent {
    Chunk { text: String, stderr: bool },
    Done { code: i32 },
    Error { message: String },
}

pub fn default_providers(default_agy_cmd: &str) -> Vec<ProviderConfig> {
    let agy_cmd = if default_agy_cmd.trim().is_empty() {
        "agy --continue --print"
    } else {
        default_agy_cmd
    };
    vec![
        ProviderConfig {
            id: "agy".into(),
            name: "Antigravity (agy)".into(),
            group: "agent".into(),
            provider_type: "cli".into(),
            enabled: true,
            command: agy_cmd.into(),
            model_flag: "--model".into(),
            ..Default::default()
        },
        ProviderConfig {
            id: "claude".into(),
            name: "Claude Code".into(),
            group: "agent".into(),
            provider_type: "cli".into(),
            enabled: true,
            command: "claude -p".into(),
            model_flag: "--model".into(),
            ..Default::default()
        },
        ProviderConfig {
            id: "codex".into(),
            name: "Codex CLI".into(),
            group: "agent".into(),
            provider_type: "cli".into(),
            enabled: true,
            command: "codex exec".into(),
            model_flag: "-m".into(),
            ..Default::default()
        },
        ProviderConfig {
            id: "gemini-cli".into(),
            name: "Gemini CLI".into(),
            group: "agent".into(),
            provider_type: "cli".into(),
            enabled: true,
            command: "gemini -p".into(),
            model_flag: "-m".into(),
            ..Default::default()
        },
        ProviderConfig {
            id: "opencode".into(),
            name: "OpenCode CLI".into(),
            group: "agent".into(),
            provider_type: "cli".into(),
            enabled: true,
            command: "opencode run".into(),
            model_flag: "-m".into(),
            ..Default::default()
        },
        ProviderConfig {
            id: "gemini-api".into(),
            name: "Google Gemini API".into(),
            group: "provider".into(),
            provider_type: "openai".into(),
            enabled: true,
            base_url: "https://generativelanguage.googleapis.com/v1beta/openai".into(),
            model: "gemini-2.5-flash".into(),
            requires_key: true,
            ..Default::default()
        },
        ProviderConfig {
            id: "openai".into(),
            name: "OpenAI (ChatGPT)".into(),
            group: "provider".into(),
            provider_type: "openai".into(),
            enabled: true,
            base_url: "https://api.openai.com/v1".into(),
            model: "gpt-4o-mini".into(),
            requires_key: true,
            ..Default::default()
        },
        ProviderConfig {
            id: "openrouter".into(),
            name: "OpenRouter".into(),
            group: "provider".into(),
            provider_type: "openai".into(),
            enabled: true,
            base_url: "https://openrouter.ai/api/v1".into(),
            model: "anthropic/claude-sonnet-4".into(),
            requires_key: true,
            ..Default::default()
        },
        ProviderConfig {
            id: "ollama".into(),
            name: "Ollama (Local)".into(),
            group: "provider".into(),
            provider_type: "openai".into(),
            enabled: true,
            base_url: "http://localhost:11434/v1".into(),
            model: "llama3.2".into(),
            requires_key: false,
            ..Default::default()
        },
    ]
}

pub fn merge_agent_config(saved: Option<AgentsConfig>, default_agy_cmd: &str) -> AgentsConfig {
    let defaults = default_providers(default_agy_cmd);
    let default_ids: HashSet<String> = defaults.iter().map(|d| d.id.clone()).collect();
    let saved_providers = saved.as_ref().map(|s| s.providers.clone()).unwrap_or_default();
    let by_id: HashMap<String, ProviderConfig> =
        saved_providers.iter().cloned().map(|p| (p.id.clone(), p)).collect();

    let mut merged: Vec<ProviderConfig> = defaults
        .into_iter()
        .map(|mut def| {
            if let Some(ex) = by_id.get(&def.id) {
                if !ex.name.trim().is_empty() {
                    def.name = ex.name.trim().to_string();
                }
                def.enabled = ex.enabled;
                if def.provider_type == "cli" {
                    if !ex.command.is_empty() {
                        def.command = ex.command.clone();
                    }
                    if !ex.model.is_empty() {
                        def.model = ex.model.clone();
                    }
                    if !ex.model_flag.is_empty() {
                        def.model_flag = ex.model_flag.clone();
                    }
                } else {
                    if !ex.base_url.is_empty() {
                        def.base_url = ex.base_url.clone();
                    }
                    if !ex.model.is_empty() {
                        def.model = ex.model.clone();
                    }
                    if !ex.api_key.is_empty() {
                        def.api_key = ex.api_key.clone();
                    }
                }
            }
            def
        })
        .collect();

    for mut p in saved_providers {
        if !p.id.is_empty() && !default_ids.contains(&p.id) {
            p.custom = true;
            if p.provider_type == "cli" && p.model_flag.is_empty() {
                p.model_flag = "-m".into();
            }
            merged.push(p);
        }
    }

    let active_id = saved
        .as_ref()
        .map(|s| s.active_provider_id.clone())
        .filter(|id| merged.iter().any(|p| &p.id == id))
        .unwrap_or_else(|| "agy".into());

    AgentsConfig {
        active_provider_id: active_id,
        providers: merged,
    }
}

pub fn split_command_args(command_str: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_single = false;
    let mut in_double = false;

    for ch in command_str.trim().chars() {
        match ch {
            '\'' if !in_double => in_single = !in_single,
            '"' if !in_single => in_double = !in_double,
            c if c.is_whitespace() && !in_single && !in_double => {
                if !current.is_empty() {
                    tokens.push(std::mem::take(&mut current));
                }
            }
            c => current.push(c),
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

pub fn detect_command_available(command_str: &str) -> bool {
    static CACHE: OnceLock<Mutex<HashMap<String, bool>>> = OnceLock::new();
    let tokens = split_command_args(command_str);
    let Some(cmd) = tokens.first() else {
        return false;
    };

    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock()
        && let Some(&ok) = guard.get(cmd)
    {
        return ok;
    }

    let checker = if cfg!(windows) { "where" } else { "which" };
    let ok = std::process::Command::new(checker)
        .arg(cmd)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());

    if let Ok(mut guard) = cache.lock() {
        guard.insert(cmd.clone(), ok);
    }
    ok
}

pub fn sanitize_agents_for_client(cfg: &AgentsConfig) -> SanitizedAgents {
    let providers = cfg
        .providers
        .iter()
        .map(|p| {
            if p.provider_type == "cli" {
                SanitizedProvider {
                    id: p.id.clone(),
                    name: p.name.clone(),
                    group: p.group.clone(),
                    provider_type: p.provider_type.clone(),
                    enabled: p.enabled,
                    custom: p.custom,
                    command: Some(p.command.clone()),
                    model: Some(p.model.clone()),
                    model_flag: Some(if p.model_flag.is_empty() {
                        "--model".into()
                    } else {
                        p.model_flag.clone()
                    }),
                    available: Some(detect_command_available(&p.command)),
                    base_url: None,
                    requires_key: None,
                    has_api_key: None,
                }
            } else {
                SanitizedProvider {
                    id: p.id.clone(),
                    name: p.name.clone(),
                    group: p.group.clone(),
                    provider_type: p.provider_type.clone(),
                    enabled: p.enabled,
                    custom: p.custom,
                    command: None,
                    model: Some(p.model.clone()),
                    model_flag: None,
                    available: None,
                    base_url: Some(p.base_url.clone()),
                    requires_key: Some(p.requires_key),
                    has_api_key: Some(!p.api_key.trim().is_empty()),
                }
            }
        })
        .collect();

    SanitizedAgents {
        active_provider_id: cfg.active_provider_id.clone(),
        providers,
    }
}

pub async fn stream_agent_response(
    provider: ProviderConfig,
    prompt: String,
    system_prompt: Option<String>,
    cwd: &Path,
    tx: mpsc::Sender<AgentStreamEvent>,
) {
    if provider.provider_type == "cli" {
        let tokens = split_command_args(&provider.command);
        if tokens.is_empty() {
            let _ = tx
                .send(AgentStreamEvent::Error {
                    message: format!("Chưa cấu hình lệnh CLI cho {}.", provider.name),
                })
                .await;
            return;
        }

        let cmd = &tokens[0];
        let mut args: Vec<String> = tokens[1..].to_vec();
        if !provider.model.trim().is_empty() {
            let flag = if provider.model_flag.is_empty() {
                "--model".to_string()
            } else {
                provider.model_flag.clone()
            };
            args.push(flag);
            args.push(provider.model.trim().to_string());
        }
        args.push(prompt);

        let mut command = Command::new(cmd);
        command
            .args(&args)
            .current_dir(cwd)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        let mut child = match command.spawn() {
            Ok(c) => c,
            Err(e) => {
                let _ = tx
                    .send(AgentStreamEvent::Error {
                        message: e.to_string(),
                    })
                    .await;
                return;
            }
        };

        let stdout = child.stdout.take();
        let stderr = child.stderr.take();

        let tx_out = tx.clone();
        let out_task = tokio::spawn(async move {
            if let Some(out) = stdout {
                let mut reader = BufReader::new(out).lines();
                while let Ok(Some(line)) = reader.next_line().await {
                    if tx_out
                        .send(AgentStreamEvent::Chunk {
                            text: format!("{line}\n"),
                            stderr: false,
                        })
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
            }
        });

        let tx_err = tx.clone();
        let err_task = tokio::spawn(async move {
            if let Some(err) = stderr {
                let mut reader = BufReader::new(err).lines();
                while let Ok(Some(line)) = reader.next_line().await {
                    if tx_err
                        .send(AgentStreamEvent::Chunk {
                            text: format!("{line}\n"),
                            stderr: true,
                        })
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
            }
        });

        let status = child.wait().await;
        let _ = out_task.await;
        let _ = err_task.await;
        let code = status.map(|s| s.code().unwrap_or(0)).unwrap_or(1);
        let _ = tx.send(AgentStreamEvent::Done { code }).await;
        return;
    }

    if provider.provider_type == "openai" {
        let base_url = provider.base_url.trim().trim_end_matches('/').to_string();
        if base_url.is_empty() {
            let _ = tx
                .send(AgentStreamEvent::Error {
                    message: format!("Chưa cấu hình Base URL cho {}.", provider.name),
                })
                .await;
            return;
        }
        if provider.model.trim().is_empty() {
            let _ = tx
                .send(AgentStreamEvent::Error {
                    message: format!("Chưa cấu hình Model cho {}.", provider.name),
                })
                .await;
            return;
        }
        if provider.requires_key && provider.api_key.trim().is_empty() {
            let _ = tx
                .send(AgentStreamEvent::Error {
                    message: format!("Chưa nhập API Key cho {}. Bấm ⚙️ để cấu hình.", provider.name),
                })
                .await;
            return;
        }

        let mut messages = Vec::new();
        if let Some(sys) = system_prompt {
            messages.push(json!({ "role": "system", "content": sys }));
        }
        messages.push(json!({ "role": "user", "content": prompt }));

        let client = reqwest::Client::new();
        let mut req = client
            .post(format!("{base_url}/chat/completions"))
            .header("Content-Type", "application/json");
        if !provider.api_key.trim().is_empty() {
            req = req.header("Authorization", format!("Bearer {}", provider.api_key.trim()));
        }

        let res = match req
            .json(&json!({
                "model": provider.model,
                "messages": messages,
                "stream": true
            }))
            .send()
            .await
        {
            Ok(r) => r,
            Err(e) => {
                let _ = tx
                    .send(AgentStreamEvent::Error {
                        message: e.to_string(),
                    })
                    .await;
                return;
            }
        };

        if !res.status().is_success() {
            let status = res.status();
            let err_text = res.text().await.unwrap_or_default();
            let detail = serde_json::from_str::<serde_json::Value>(&err_text)
                .ok()
                .and_then(|v| {
                    v.pointer("/error/message")
                        .or_else(|| v.get("message"))
                        .and_then(|m| m.as_str())
                        .map(String::from)
                })
                .unwrap_or(err_text);
            let _ = tx
                .send(AgentStreamEvent::Error {
                    message: format!("HTTP {}: {}", status.as_u16(), detail),
                })
                .await;
            return;
        }

        let mut stream = res.bytes_stream();
        let mut buf = String::new();
        while let Some(chunk_res) = stream.next().await {
            let bytes = match chunk_res {
                Ok(b) => b,
                Err(e) => {
                    let _ = tx
                        .send(AgentStreamEvent::Error {
                            message: e.to_string(),
                        })
                        .await;
                    return;
                }
            };
            buf.push_str(&String::from_utf8_lossy(&bytes));
            while let Some(nl) = buf.find('\n') {
                let line = buf[..nl].trim().to_string();
                buf.drain(..=nl);
                if !line.starts_with("data:") {
                    continue;
                }
                let data_str = line[5..].trim();
                if data_str == "[DONE]" {
                    let _ = tx.send(AgentStreamEvent::Done { code: 0 }).await;
                    return;
                }
                if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(data_str)
                    && let Some(delta) = parsed.pointer("/choices/0/delta/content").and_then(|v| v.as_str())
                    && !delta.is_empty()
                    && tx
                        .send(AgentStreamEvent::Chunk {
                            text: delta.to_string(),
                            stderr: false,
                        })
                        .await
                        .is_err()
                {
                    return;
                }
            }
        }
        let _ = tx.send(AgentStreamEvent::Done { code: 0 }).await;
        return;
    }

    let _ = tx
        .send(AgentStreamEvent::Error {
            message: format!("Loại provider không được hỗ trợ: {}", provider.provider_type),
        })
        .await;
}

async fn fetch_models_via_acp(cmd_tokens: &[String], cwd: &Path) -> Result<Vec<String>, String> {
    let Some(first) = cmd_tokens.first() else {
        return Err("Lệnh CLI trống".into());
    };
    let lower_first = Path::new(first)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    let mut acp_args: Vec<String> = Vec::new();
    let cmd_exe = first.clone();
    if cmd_tokens.iter().any(|t| t == "acp") || lower_first.ends_with("-acp") {
        acp_args.extend(cmd_tokens[1..].iter().cloned());
    } else {
        acp_args.push("acp".into());
    }

    let mut child = Command::new(&cmd_exe)
        .args(&acp_args)
        .current_dir(cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|e| format!("Không khởi chạy được ACP: {e}"))?;

    let mut stdin = child.stdin.take().ok_or("No stdin")?;
    let stdout = child.stdout.take().ok_or("No stdout")?;
    let mut lines = BufReader::new(stdout).lines();

    let init_req = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": 1,
            "clientCapabilities": {},
            "clientInfo": { "name": "md-live-server", "version": "2.0.0" }
        }
    });
    let init_line = format!("{init_req}\n");
    stdin.write_all(init_line.as_bytes()).await.map_err(|e| e.to_string())?;
    let _ = stdin.flush().await;

    let session_req = json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "session/new",
        "params": {
            "cwd": cwd.to_string_lossy(),
            "mcpServers": []
        }
    });

    let mut sent_session = false;
    let res = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while let Ok(Some(line)) = lines.next_line().await {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) else {
                continue;
            };
            let id = val.get("id").and_then(|v| v.as_i64());
            if id == Some(1) && !sent_session {
                sent_session = true;
                let s_line = format!("{session_req}\n");
                stdin.write_all(s_line.as_bytes()).await.map_err(|e| e.to_string())?;
                let _ = stdin.flush().await;
            } else if id == Some(2) {
                let mut models = Vec::new();
                if let Some(arr) = val.pointer("/result/models/availableModels").and_then(|v| v.as_array()) {
                    for item in arr {
                        if let Some(m) = item
                            .get("modelId")
                            .or_else(|| item.get("id"))
                            .and_then(|v| v.as_str())
                        {
                            models.push(m.to_string());
                        }
                    }
                }
                if let Some(opts) = val.pointer("/result/configOptions").and_then(|v| v.as_array()) {
                    for opt in opts {
                        if opt.get("category").and_then(|v| v.as_str()) == Some("model")
                            && let Some(choices) = opt.get("options").and_then(|v| v.as_array())
                        {
                            for ch in choices {
                                if let Some(m) = ch
                                    .get("value")
                                    .or_else(|| ch.get("id"))
                                    .and_then(|v| v.as_str())
                                {
                                    models.push(m.to_string());
                                }
                            }
                        }
                    }
                }
                models.dedup();
                return Ok(models);
            }
        }
        Err("ACP stream đóng trước khi trả session/new".to_string())
    })
    .await;

    let _ = child.kill().await;
    match res {
        Ok(inner) => inner,
        Err(_) => Err("ACP timeout (10s)".into()),
    }
}

pub async fn fetch_provider_models(provider: &ProviderConfig, cwd: &Path) -> Result<Vec<String>, String> {
    if provider.provider_type == "cli" {
        let tokens = split_command_args(&provider.command);
        let Some(cmd) = tokens.first() else {
            return Ok(Vec::new());
        };
        let cmd_name = Path::new(cmd)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();

        // Tier 1: Unified ACP (Agent Client Protocol) discovery (like OpenMausBot)
        if let Ok(acp_models) = fetch_models_via_acp(&tokens, cwd).await
            && !acp_models.is_empty()
        {
            return Ok(acp_models);
        }

        // Tier 2: `<cmd> models` subcommand fallback
        if let Ok(Ok(out)) = tokio::time::timeout(
            std::time::Duration::from_secs(12),
            Command::new(cmd).arg("models").output(),
        )
        .await
            && out.status.success()
        {
            let mut models: Vec<String> = String::from_utf8_lossy(&out.stdout)
                .lines()
                .filter_map(|l| l.split('\t').next())
                .map(str::trim)
                .filter(|id| !id.is_empty() && !id.contains(' ') && !id.starts_with("INFO") && !id.starts_with("WARN"))
                .map(String::from)
                .collect();
            models.dedup();
            if !models.is_empty() {
                return Ok(models);
            }
        }

        // Tier 3: Known CLI preset suggestions
        if cmd_name.starts_with("claude") {
            return Ok(vec!["sonnet".into(), "opus".into(), "haiku".into()]);
        }
        if cmd_name.starts_with("codex") {
            return Ok(vec!["o3".into(), "o4-mini".into(), "gpt-5".into(), "gpt-4.1".into()]);
        }
        if cmd_name.starts_with("gemini") {
            return Ok(vec!["gemini-2.5-pro".into(), "gemini-2.5-flash".into()]);
        }
        return Ok(Vec::new());
    }

    if provider.provider_type == "openai" {
        let base_url = provider.base_url.trim().trim_end_matches('/');
        if base_url.is_empty() {
            return Err("Chưa cấu hình Base URL.".into());
        }
        if provider.requires_key && provider.api_key.trim().is_empty() {
            return Err("Cần nhập API Key để tải danh sách model.".into());
        }
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(10))
            .build()
            .map_err(|e| e.to_string())?;

        let mut req = client.get(format!("{base_url}/models"));
        if !provider.api_key.trim().is_empty() {
            req = req.header("Authorization", format!("Bearer {}", provider.api_key.trim()));
        }

        let res = req.send().await.map_err(|e| e.to_string())?;
        if !res.status().is_success() {
            let status = res.status().as_u16();
            let text = res.text().await.unwrap_or_default();
            return Err(format!("HTTP {status}: {text}"));
        }

        let json_val: serde_json::Value = res.json().await.map_err(|e| e.to_string())?;
        let mut models: Vec<String> = json_val
            .get("data")
            .and_then(|d| d.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|item| item.get("id").and_then(|v| v.as_str()).map(String::from))
                    .collect()
            })
            .unwrap_or_default();
        models.sort();
        models.dedup();
        return Ok(models);
    }

    Ok(Vec::new())
}
