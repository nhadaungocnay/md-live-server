use pulldown_cmark::{Options, Parser, html};
use std::collections::BTreeMap;
use std::path::Path;

use crate::config::{TreeCacheEntry, shorten_path};

pub const ICON_PNG: &[u8] = include_bytes!("../icon.png");

pub fn render_markdown(md: &str) -> String {
    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_TABLES);
    opts.insert(Options::ENABLE_STRIKETHROUGH);
    opts.insert(Options::ENABLE_TASKLISTS);
    let parser = Parser::new_ext(md, opts);
    let mut out = String::with_capacity(md.len() + 256);
    html::push_html(&mut out, parser);
    out
}

pub fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

pub fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*b as char);
            }
            _ => {
                out.push_str(&format!("%{:02X}", b));
            }
        }
    }
    out
}

#[derive(Default)]
struct TreeNode {
    name: String,
    rel_path: String,
    dirs: BTreeMap<String, TreeNode>,
    files: Vec<(String, String)>, // (name, rel)
    total_files: usize,
}

fn build_file_tree(rel_files: &[String]) -> TreeNode {
    let mut root = TreeNode::default();
    for rel in rel_files {
        let parts: Vec<&str> = rel.split('/').filter(|p| !p.is_empty()).collect();
        if parts.is_empty() {
            continue;
        }
        root.total_files += 1;
        let mut cur = &mut root;
        for &seg in &parts[..parts.len() - 1] {
            let next_rel = if cur.rel_path.is_empty() {
                seg.to_string()
            } else {
                format!("{}/{}", cur.rel_path, seg)
            };
            cur = cur.dirs.entry(seg.to_string()).or_insert_with(|| TreeNode {
                name: seg.to_string(),
                rel_path: next_rel,
                ..Default::default()
            });
            cur.total_files += 1;
        }
        cur.files
            .push((parts[parts.len() - 1].to_string(), rel.clone()));
    }
    root
}

fn render_tree_node(
    node: &TreeNode,
    current_rel: &str,
    depth: usize,
    expand_top_default: bool,
    out: &mut String,
) {
    let mut dirs: Vec<&TreeNode> = node.dirs.values().collect();
    dirs.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));

    for dir_node in dirs {
        let is_ancestor = !current_rel.is_empty()
            && (current_rel == dir_node.rel_path
                || current_rel.starts_with(&format!("{}/", dir_node.rel_path)));
        let should_open = is_ancestor || (depth == 0 && expand_top_default);
        let open_attr = if should_open { " open" } else { "" };

        out.push_str(&format!(
            "<details class=\"tree-folder\" data-folder=\"{}\"{open_attr}>",
            escape_html(&dir_node.rel_path)
        ));
        out.push_str(&format!(
            "<summary class=\"tree-folder-summary\" title=\"{}\">",
            escape_html(&dir_node.rel_path)
        ));
        out.push_str("<span class=\"folder-chevron\">▶</span>");
        out.push_str("<span class=\"folder-icon\" aria-hidden=\"true\"></span>");
        out.push_str(&format!(
            "<span class=\"folder-name\">{}</span>",
            escape_html(&dir_node.name)
        ));
        out.push_str(&format!(
            "<span class=\"folder-count\">{}</span>",
            dir_node.total_files
        ));
        out.push_str("</summary><div class=\"tree-children\">");
        render_tree_node(dir_node, current_rel, depth + 1, expand_top_default, out);
        out.push_str("</div></details>");
    }

    let mut files = node.files.clone();
    files.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
    for (name, rel) in files {
        let active_cls = if rel == current_rel { " active" } else { "" };
        out.push_str(&format!(
            "<a href=\"/?path={}\" class=\"tree-file{active_cls}\" data-path=\"{}\" title=\"{}\">",
            url_encode(&rel),
            escape_html(&rel),
            escape_html(&rel)
        ));
        out.push_str("<span class=\"file-icon\" aria-hidden=\"true\">📄</span>");
        out.push_str(&format!(
            "<span class=\"file-name\">{}</span></a>",
            escape_html(&name)
        ));
    }
}

pub fn file_tree_html(rel_files: &[String], current_rel: &str) -> String {
    if rel_files.is_empty() {
        return "<div class=\"empty-tree\">Không tìm thấy file <code>.md</code> nào trong thư mục này.<br><br>Hãy chọn thư mục khác hoặc kéo thả file <code>.md</code> vào đây.</div>".into();
    }
    let tree = build_file_tree(rel_files);
    let expand_top = rel_files.len() <= 40;
    let mut out = String::with_capacity(rel_files.len() * 96);
    render_tree_node(&tree, current_rel, 0, expand_top, &mut out);
    out
}

fn recent_dirs_html(recent_dirs: &[String], current_dir_str: &str) -> String {
    let others: Vec<&String> = recent_dirs.iter().filter(|d| d.as_str() != current_dir_str).collect();
    if others.is_empty() {
        return "<div class=\"recent-empty\">Chưa có thư mục gần đây khác</div>".into();
    }
    others
        .into_iter()
        .map(|d| {
            let p = Path::new(d);
            let name = p
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(d.as_str());
            let short = shorten_path(p);
            format!(
                "<div class=\"recent-item\" data-dir=\"{}\">\
                    <button type=\"button\" class=\"recent-open\" onclick=\"openRecentDir(this.parentElement.dataset.dir)\" title=\"{}\">\
                        <span class=\"recent-name\">📁 {}</span>\
                        <span class=\"recent-path\">{}</span>\
                    </button>\
                    <button type=\"button\" class=\"recent-del\" onclick=\"removeRecentDir(event, this.parentElement.dataset.dir)\" title=\"Xóa khỏi lịch sử\">✕</button>\
                </div>",
                escape_html(d),
                escape_html(d),
                escape_html(name),
                escape_html(&short),
            )
        })
        .collect::<Vec<_>>()
        .join("")
}

pub fn sidebar_html(
    current_dir: &Path,
    is_dropped: bool,
    dropped_label: Option<&str>,
    recent_dirs: &[String],
    tree_data: &TreeCacheEntry,
    current_rel: &str,
) -> String {
    let current_dir_str = current_dir.to_string_lossy().to_string();
    let folder_title = if is_dropped {
        dropped_label.unwrap_or("Tài liệu kéo thả").to_string()
    } else {
        current_dir
            .file_name()
            .and_then(|s| s.to_str())
            .map(String::from)
            .unwrap_or_else(|| current_dir_str.clone())
    };
    let folder_sub = if is_dropped {
        "Phiên kéo thả tạm thời (.dropped)".to_string()
    } else {
        shorten_path(current_dir)
    };
    let other_recent_count = recent_dirs.iter().filter(|d| d.as_str() != current_dir_str).count();
    let sync_label = if tree_data.updated_at.is_empty() {
        String::new()
    } else {
        format!(
            "<div class=\"ws-sync-meta\" id=\"sync-meta\">⚡ Cache: {}</div>",
            escape_html(&tree_data.updated_at.chars().take(19).collect::<String>().replace('T', " "))
        )
    };

    format!(
        "<div class=\"sidebar-header\">\
            <span>📑 MD LIVE SERVER</span>\
            <span class=\"sidebar-badge\" id=\"file-count-badge\">{}</span>\
        </div>\
        <div class=\"workspace-card\">\
            <div class=\"ws-current\" title=\"{}\">\
                <div class=\"ws-label\">{}</div>\
                <div class=\"ws-name\">{}</div>\
                <div class=\"ws-path\">{}</div>\
                {sync_label}\
            </div>\
            <div class=\"ws-actions\">\
                <button type=\"button\" id=\"btn-pick-folder\" class=\"btn-ws btn-primary\" onclick=\"pickFolder()\">📂 Chọn thư mục</button>\
                <button type=\"button\" id=\"btn-pick-file\" class=\"btn-ws\" onclick=\"pickFile()\">📄 Chọn file</button>\
            </div>\
            <button type=\"button\" class=\"btn-ws btn-full\" onclick=\"togglePathInput()\" style=\"margin-top:6px;\">⌨️ Nhập đường dẫn thủ công</button>\
            <div id=\"path-input-box\" style=\"display:none;margin-top:8px;\">\
                <div style=\"display:flex;gap:6px;\">\
                    <input id=\"manual-path-input\" type=\"text\" placeholder=\"/duong/dan/thu-muc hoặc ~/docs\" onkeydown=\"if(event.key==='Enter')submitManualPath()\">\
                    <button type=\"button\" class=\"btn-ws btn-primary\" onclick=\"submitManualPath()\" style=\"flex:0 0 auto;padding:6px 10px;\">Mở</button>\
                </div>\
            </div>\
            <details class=\"recent-details\">\
                <summary>🕒 Mở gần đây ({other_recent_count})</summary>\
                <div class=\"recent-list\" id=\"sidebar-recent-list\">{}</div>\
            </details>\
        </div>\
        <div class=\"tree-toolbar\">\
            <input id=\"search\" placeholder=\"🔍 Tìm kiếm file .md...\">\
            <button type=\"button\" id=\"btn-sync\" class=\"btn-tree-tool btn-sync\" onclick=\"syncWorkspace()\" title=\"Đồng bộ lại cấu trúc cây thư mục\">🔄 Sync</button>\
            <button type=\"button\" class=\"btn-tree-tool\" onclick=\"expandAllFolders()\" title=\"Mở rộng tất cả thư mục\">⊞</button>\
            <button type=\"button\" class=\"btn-tree-tool\" onclick=\"collapseAllFolders()\" title=\"Thu gọn tất cả thư mục\">⊟</button>\
        </div>\
        <div class=\"tree\" id=\"file-tree\">{}</div>\
        <div class=\"sidebar-footer\">\
            <span id=\"live-status\" class=\"live-pill\" title=\"Theo dõi file đang mở\">🟢 Live</span>\
            <button type=\"button\" class=\"btn-shutdown\" onclick=\"shutdownServer()\" title=\"Dừng MD Live Server\">🔌 Tắt Server</button>\
        </div>",
        tree_data.files.len(),
        escape_html(&current_dir_str),
        if is_dropped { "📥 ĐANG XEM (KÉO THẢ)" } else { "📂 THƯ MỤC ĐANG MỞ" },
        escape_html(&folder_title),
        escape_html(&folder_sub),
        recent_dirs_html(recent_dirs, &current_dir_str),
        file_tree_html(&tree_data.files, current_rel),
    )
}

pub fn welcome_main_html(current_dir: &Path, recent_dirs: &[String], rel_files: &[String]) -> String {
    let current_str = current_dir.to_string_lossy().to_string();
    let recent_cards: String = recent_dirs
        .iter()
        .take(6)
        .map(|d| {
            let p = Path::new(d);
            let name = p.file_name().and_then(|s| s.to_str()).unwrap_or(d.as_str());
            let is_cur = d == &current_str;
            format!(
                "<button type=\"button\" class=\"welcome-recent-card {}\" data-dir=\"{}\" onclick=\"openRecentDir(this.dataset.dir)\">\
                    <div class=\"wrc-title\">📁 {} {}</div>\
                    <div class=\"wrc-path\">{}</div>\
                </button>",
                if is_cur { "current" } else { "" },
                escape_html(d),
                escape_html(name),
                if is_cur { "<span class=\"wrc-tag\">Đang mở</span>" } else { "" },
                escape_html(&shorten_path(p)),
            )
        })
        .collect();

    let recent_section = if recent_cards.is_empty() {
        String::new()
    } else {
        format!("<div class=\"welcome-section\"><h3>🕒 Thư mục mở gần đây</h3><div class=\"welcome-recent-grid\">{recent_cards}</div></div>")
    };

    let files_section = if rel_files.is_empty() {
        format!(
            "<p style=\"color:#656d76;font-size:13px;\">Thư mục <code>{}</code> hiện chưa có file <code>.md</code> nào.</p>",
            escape_html(&shorten_path(current_dir))
        )
    } else {
        let chips: String = rel_files
            .iter()
            .take(12)
            .map(|rel| {
                format!(
                    "<a class=\"welcome-file-chip\" href=\"/?path={}\">📝 {}</a>",
                    url_encode(rel),
                    escape_html(rel)
                )
            })
            .collect();
        let more = if rel_files.len() > 12 {
            format!("<span class=\"welcome-more\">...và {} file khác ở thanh bên trái</span>", rel_files.len() - 12)
        } else {
            String::new()
        };
        format!("<div class=\"welcome-file-list\">{chips}{more}</div>")
    };

    format!(
        "<div class=\"welcome-wrap\">\
            <div class=\"welcome-hero\"><h2>📖 MD Live Server</h2><p>Xem tài liệu Markdown trực tiếp trên máy local (Rust Engine).</p></div>\
            <div id=\"welcome-dropzone\" class=\"dropzone-box\">\
                <div class=\"dz-icon\">📥</div>\
                <div class=\"dz-title\">Kéo &amp; thả file <code>.md</code> hoặc cả thư mục vào đây</div>\
                <div class=\"dz-sub\">Hỗ trợ thả 1 file lẻ, nhiều file cùng lúc hoặc nguyên thư mục có thư mục con.</div>\
                <div class=\"dz-buttons\">\
                    <button type=\"button\" class=\"btn-hero primary\" onclick=\"pickFolder()\">📂 Chọn thư mục từ máy</button>\
                    <button type=\"button\" class=\"btn-hero\" onclick=\"pickFile()\">📄 Chọn 1 file .md</button>\
                </div>\
            </div>\
            {recent_section}\
            <div class=\"welcome-section\"><h3>📄 Tài liệu trong thư mục hiện tại ({})</h3>{files_section}</div>\
            <p style=\"font-size:12px;color:#8c959f;margin-top:28px;\">💡 Tip: Khi đang đọc bài, bôi đen bất kỳ đoạn văn bản nào để tạo ghi chú và gửi cho AI Agent.</p>\
        </div>",
        rel_files.len()
    )
}

pub fn shell_html(
    title: &str,
    sidebar_content: &str,
    main_content: &str,
    current_rel: &str,
    current_dir: &Path,
    agent_enabled: bool,
) -> String {
    let rel_json = serde_json::to_string(current_rel).unwrap_or_else(|_| "\"\"".into());
    let dir_json = serde_json::to_string(&current_dir.to_string_lossy().to_string()).unwrap_or_else(|_| "\"\"".into());
    let chat_html = if agent_enabled {
        r##"
  <button id="chat-fab" onclick="toggleChat()" title="Mở chat với Agent">💬</button>
  <div id="chat-panel">
    <div id="chat-header">
      <select id="agent-select" onchange="onAgentChange()" title="Chọn AI Agent hoặc Provider"></select>
      <button id="btn-agent-settings" onclick="openAgentSettings()" title="Cài đặt Agents &amp; Providers">⚙️</button>
      <button onclick="closeChat()" title="Đóng">✕</button>
    </div>
    <div id="chat-messages">
      <div class="msg system">💡 Bôi đen đoạn văn bản bất kỳ để tạo ghi chú, hoặc chọn Agent/Provider ở trên để hỏi đáp trực tiếp.</div>
    </div>
    <div id="chat-options-bar">
      <label title="Đính kèm nội dung file Markdown đang mở làm ngữ cảnh">
        <input type="checkbox" id="include-file-ctx">
        <span>📄 Gửi kèm file đang mở</span>
      </label>
      <button type="button" id="chat-stop-btn" onclick="stopAgentStream()" style="display:none;">⏹ Dừng</button>
    </div>
    <div id="chat-input">
      <textarea id="chat-input-text" placeholder="Nhập câu hỏi hoặc yêu cầu cho AI..." onkeydown="if(event.key==='Enter'&&!event.shiftKey){event.preventDefault();sendChatInput();}"></textarea>
      <button onclick="sendChatInput()">Gửi</button>
    </div>
  </div>
  <div id="agent-settings-modal" onclick="if(event.target===this)closeAgentSettings()">
    <div class="agent-modal-card">
      <div class="agent-modal-header">
        <span>⚙️ Cài đặt AI Agents &amp; Providers</span>
        <button type="button" onclick="closeAgentSettings()">✕</button>
      </div>
      <div class="agent-modal-body">
        <div class="agent-list-col" id="agent-settings-list"></div>
        <div class="agent-form-col" id="agent-settings-form">
          <div style="color:#656d76;font-size:13px;">Chọn một Agent hoặc Provider bên trái để cấu hình.</div>
        </div>
      </div>
    </div>
  </div>
"##
    } else {
        ""
    };

    format!(
        r##"<!doctype html>
<html lang="vi">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width,initial-scale=1">
  <title>{title}</title>
  <link rel="icon" href="/icon.png">
  <link rel="manifest" href="/manifest.webmanifest">
  <link rel="apple-touch-icon" href="/icon.png">
  <script src="/mermaid.min.js"></script>
  <style>
    * {{ box-sizing: border-box; }}
    body {{ margin: 0; font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, Helvetica, Arial, sans-serif; color: #24292f; display: flex; height: 100vh; overflow: hidden; background: #ffffff; }}
    #sidebar {{ width: 330px; flex-shrink: 0; border-right: 1px solid #d0d7de; background: #f6f8fa; padding: 12px; display: flex; flex-direction: column; height: 100vh; }}
    .sidebar-header {{ font-size: 13px; font-weight: 700; color: #24292f; margin-bottom: 10px; display: flex; align-items: center; justify-content: space-between; letter-spacing: 0.3px; }}
    .sidebar-badge {{ font-size: 11px; background: #0969da; color: #fff; padding: 2px 7px; border-radius: 10px; font-weight: 600; }}
    .workspace-card {{ background: #ffffff; border: 1px solid #d0d7de; border-radius: 8px; padding: 10px; margin-bottom: 10px; }}
    .ws-current {{ margin-bottom: 8px; }}
    .ws-label {{ font-size: 10px; font-weight: 700; color: #656d76; letter-spacing: 0.5px; margin-bottom: 2px; }}
    .ws-name {{ font-size: 13px; font-weight: 600; color: #1f2328; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }}
    .ws-path {{ font-size: 11px; color: #656d76; font-family: ui-monospace, SFMono-Regular, SF Mono, Menlo, Consolas, monospace; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }}
    .ws-sync-meta {{ font-size: 10px; color: #1a7f37; margin-top: 3px; }}
    .ws-actions {{ display: flex; gap: 6px; }}
    .btn-ws {{ flex: 1; background: #f6f8fa; color: #24292f; border: 1px solid #d0d7de; border-radius: 6px; padding: 6px 8px; font-size: 12px; font-weight: 500; cursor: pointer; white-space: nowrap; }}
    .btn-ws:hover:not(:disabled) {{ background: #eaeef2; border-color: #afb8c1; }}
    .btn-ws:disabled {{ opacity: 0.6; cursor: wait; }}
    .btn-ws.btn-primary {{ background: #0969da; color: #ffffff; border-color: #0969da; }}
    .btn-ws.btn-primary:hover:not(:disabled) {{ background: #0550ae; border-color: #0550ae; }}
    .btn-ws.btn-full {{ width: 100%; display: block; }}
    #manual-path-input {{ flex: 1; min-width: 0; padding: 5px 8px; border: 1px solid #d0d7de; border-radius: 6px; font-size: 12px; outline: none; }}
    .recent-details {{ margin-top: 8px; border-top: 1px solid #eaeef2; padding-top: 6px; }}
    .recent-details summary {{ font-size: 12px; font-weight: 600; color: #57606a; cursor: pointer; user-select: none; list-style: none; }}
    .recent-details summary::-webkit-details-marker {{ display: none; }}
    .recent-list {{ margin-top: 6px; max-height: 140px; overflow-y: auto; display: flex; flex-direction: column; gap: 3px; }}
    .recent-empty {{ font-size: 11px; color: #8c959f; padding: 4px 2px; }}
    .recent-item {{ display: flex; align-items: center; gap: 4px; border-radius: 5px; }}
    .recent-item:hover {{ background: #f6f8fa; }}
    .recent-open {{ flex: 1; min-width: 0; text-align: left; background: transparent; border: none; padding: 4px 6px; cursor: pointer; display: flex; flex-direction: column; }}
    .recent-name {{ font-size: 12px; font-weight: 500; color: #24292f; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }}
    .recent-path {{ font-size: 10px; color: #656d76; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }}
    .recent-del {{ background: transparent; border: none; color: #8c959f; cursor: pointer; padding: 4px 6px; font-size: 11px; border-radius: 4px; }}
    .recent-del:hover {{ color: #cf222e; background: #ffebe9; }}
    .tree-toolbar {{ display: flex; align-items: center; gap: 4px; margin-bottom: 8px; }}
    #search {{ flex: 1; min-width: 0; padding: 6px 10px; border: 1px solid #d0d7de; border-radius: 6px; font-size: 13px; outline: none; background: #ffffff; }}
    .btn-tree-tool {{ flex: 0 0 auto; width: 28px; height: 30px; border: 1px solid #d0d7de; border-radius: 6px; background: #ffffff; color: #57606a; font-size: 14px; line-height: 1; cursor: pointer; display: flex; align-items: center; justify-content: center; }}
    .btn-tree-tool:hover:not(:disabled) {{ background: #eaeef2; color: #24292f; }}
    .btn-tree-tool:disabled {{ opacity: 0.6; cursor: wait; }}
    .btn-tree-tool.btn-sync {{ width: auto; padding: 0 8px; font-size: 11px; font-weight: 600; gap: 3px; }}
    .tree {{ flex: 1; overflow-y: auto; overflow-x: hidden; min-height: 60px; padding-right: 2px; }}
    .tree-folder {{ margin: 1px 0; }}
    .tree-folder-summary {{ display: flex; align-items: center; gap: 5px; padding: 4px 6px; border-radius: 6px; cursor: pointer; user-select: none; list-style: none; font-size: 13px; font-weight: 500; color: #1f2328; }}
    .tree-folder-summary::-webkit-details-marker {{ display: none; }}
    .tree-folder-summary:hover {{ background: #eaeef2; }}
    .folder-chevron {{ font-size: 9px; color: #656d76; width: 12px; text-align: center; flex-shrink: 0; transition: transform 0.12s ease; }}
    .tree-folder[open] > .tree-folder-summary .folder-chevron {{ transform: rotate(90deg); }}
    .folder-icon {{ flex-shrink: 0; font-size: 13px; line-height: 1; }}
    .folder-icon::before {{ content: "📁"; }}
    .tree-folder[open] > .tree-folder-summary .folder-icon::before {{ content: "📂"; }}
    .folder-name {{ flex: 1; min-width: 0; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }}
    .folder-count {{ flex-shrink: 0; font-size: 10px; color: #656d76; background: #eaeef2; padding: 1px 6px; border-radius: 999px; font-weight: 600; }}
    .tree-children {{ margin-left: 11px; padding-left: 8px; border-left: 1px solid #d8dee4; }}
    .tree-file {{ display: flex; align-items: center; gap: 6px; padding: 4px 8px; margin: 1px 0; border-radius: 6px; font-size: 13px; color: #24292f; text-decoration: none; }}
    .tree-file:hover {{ background: #eaeef2; text-decoration: none; }}
    .tree-file.active {{ background: #ddf4ff; color: #0969da; font-weight: 600; }}
    .file-icon {{ flex-shrink: 0; font-size: 12px; opacity: 0.78; }}
    .file-name {{ flex: 1; min-width: 0; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }}
    .empty-tree {{ font-size: 12px; color: #656d76; padding: 14px 8px; line-height: 1.5; text-align: center; }}
    .sidebar-footer {{ margin-top: 10px; padding-top: 8px; border-top: 1px solid #d0d7de; display: flex; align-items: center; justify-content: space-between; gap: 8px; }}
    .live-pill {{ font-size: 11px; color: #1a7f37; background: #dafbe1; padding: 3px 8px; border-radius: 999px; font-weight: 600; }}
    .live-pill.offline {{ color: #9a6700; background: #fff8c5; }}
    .btn-shutdown {{ background: #ffffff; color: #cf222e; border: 1px solid #d0d7de; border-radius: 6px; padding: 4px 9px; font-size: 11px; font-weight: 600; cursor: pointer; }}
    .btn-shutdown:hover {{ background: #ffebe9; border-color: #cf222e; }}
    #main-scroll {{ flex: 1; overflow-y: auto; height: 100vh; }}
    #main {{ padding: 32px 48px 64px; max-width: 960px; margin: 0 auto; line-height: 1.65; }}
    a {{ color: #0969da; text-decoration: none; }}
    a:hover {{ text-decoration: underline; }}
    img {{ max-width: 100%; height: auto; }}
    article h1, article h2 {{ border-bottom: 1px solid #eaeef2; padding-bottom: 0.3em; }}
    pre {{ background: #f6f8fa; padding: 16px; overflow: auto; border-radius: 6px; border: 1px solid #e1e4e8; }}
    code {{ font-size: 13px; background: rgba(175,184,193,0.2); padding: .2em .4em; border-radius: 6px; font-family: ui-monospace, SFMono-Regular, SF Mono, Menlo, Consolas, monospace; }}
    pre code {{ background: none; padding: 0; }}
    .mermaid-wrap {{ position: relative; background: #ffffff; border: 1px solid #d0d7de; border-radius: 10px; padding: 20px 16px 16px; margin: 16px 0; overflow-x: auto; text-align: center; }}
    .mermaid-wrap svg {{ max-width: 100%; height: auto; }}
    .mermaid-toggle-btn {{ position: absolute; top: 8px; right: 8px; background: #f6f8fa; color: #57606a; border: 1px solid #d0d7de; border-radius: 6px; padding: 3px 8px; font-size: 11px; font-weight: 500; cursor: pointer; }}
    .mermaid-code-raw {{ text-align: left; margin-top: 10px; }}
    .mermaid-error {{ font-size: 12px; color: #cf222e; background: #ffebe9; border: 1px solid #ff818266; border-radius: 6px; padding: 6px 10px; margin-bottom: 6px; }}
    table {{ border-collapse: collapse; width: 100%; margin: 16px 0; }}
    th, td {{ border: 1px solid #d0d7de; padding: 8px 12px; }}
    th {{ background: #f6f8fa; }}
    blockquote {{ border-left: 4px solid #0969da; margin: 12px 0; padding: 4px 1em; color: #57606a; background: #f8fafc; border-radius: 0 4px 4px 0; }}
    .welcome-wrap {{ padding: 12px 0; }}
    .welcome-hero h2 {{ margin: 0 0 6px; font-size: 26px; }}
    .welcome-hero p {{ margin: 0 0 22px; color: #57606a; font-size: 15px; }}
    .dropzone-box {{ border: 2px dashed #80b3ff; background: #f4f9ff; border-radius: 14px; padding: 36px 24px; text-align: center; }}
    .dropzone-box.drag-active {{ background: #ddf4ff; border-color: #0969da; }}
    .dz-icon {{ font-size: 40px; margin-bottom: 8px; }}
    .dz-title {{ font-size: 17px; font-weight: 600; color: #1f2328; margin-bottom: 6px; }}
    .dz-sub {{ font-size: 13px; color: #57606a; margin-bottom: 18px; }}
    .dz-buttons {{ display: flex; gap: 10px; justify-content: center; flex-wrap: wrap; }}
    .btn-hero {{ padding: 9px 16px; border-radius: 8px; border: 1px solid #d0d7de; background: #ffffff; color: #24292f; font-size: 13px; font-weight: 600; cursor: pointer; }}
    .btn-hero.primary {{ background: #0969da; color: #ffffff; border-color: #0969da; }}
    .welcome-section {{ margin-top: 28px; }}
    .welcome-section h3 {{ font-size: 15px; margin: 0 0 12px; color: #1f2328; }}
    .welcome-recent-grid {{ display: grid; grid-template-columns: repeat(auto-fill, minmax(240px, 1fr)); gap: 10px; }}
    .welcome-recent-card {{ text-align: left; background: #ffffff; border: 1px solid #d0d7de; border-radius: 8px; padding: 10px 12px; cursor: pointer; }}
    .welcome-recent-card.current {{ border-color: #0969da; background: #f4f9ff; }}
    .wrc-title {{ font-size: 13px; font-weight: 600; color: #1f2328; margin-bottom: 4px; display: flex; align-items: center; gap: 6px; }}
    .wrc-tag {{ font-size: 10px; background: #0969da; color: #fff; padding: 1px 6px; border-radius: 999px; }}
    .wrc-path {{ font-size: 11px; color: #656d76; font-family: monospace; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }}
    .welcome-file-list {{ display: flex; flex-wrap: wrap; gap: 8px; align-items: center; }}
    .welcome-file-chip {{ display: inline-block; padding: 5px 10px; background: #f6f8fa; border: 1px solid #d0d7de; border-radius: 6px; font-size: 12px; color: #24292f; }}
    .welcome-more {{ font-size: 12px; color: #656d76; }}
    #drop-overlay {{ position: fixed; inset: 0; background: rgba(9, 105, 218, 0.14); backdrop-filter: blur(3px); z-index: 9999; display: none; align-items: center; justify-content: center; padding: 24px; }}
    #drop-overlay.open {{ display: flex; }}
    .drop-overlay-card {{ background: #ffffff; border: 3px dashed #0969da; border-radius: 16px; padding: 40px 56px; text-align: center; box-shadow: 0 20px 50px rgba(0,0,0,0.18); max-width: 520px; }}
    #toast {{ position: fixed; top: 16px; right: 20px; background: #1f2328; color: #ffffff; padding: 10px 16px; border-radius: 8px; font-size: 13px; font-weight: 500; box-shadow: 0 8px 24px rgba(0,0,0,0.2); z-index: 10000; display: none; }}
    #toast.error {{ background: #cf222e; }}
    #note-popup {{ position: fixed; display: none; background: #fff; border: 1px solid #d0d7de; border-radius: 8px; box-shadow: 0 8px 24px rgba(0,0,0,.15); padding: 12px; width: 320px; z-index: 99; }}
    #note-popup textarea {{ width: 100%; height: 75px; border: 1px solid #d0d7de; border-radius: 6px; padding: 8px; font-size: 13px; outline: none; resize: vertical; }}
    #note-popup button {{ background: #0969da; color: #fff; border: none; padding: 6px 12px; border-radius: 6px; cursor: pointer; font-size: 13px; font-weight: 500; }}
    #chat-panel {{ position: fixed; right: 20px; bottom: 20px; width: 400px; height: 520px; background: #fff; border: 1px solid #d0d7de; border-radius: 12px; box-shadow: 0 12px 32px rgba(0,0,0,.2); display: none; flex-direction: column; z-index: 100; overflow: hidden; }}
    #chat-panel.open {{ display: flex; }}
    #chat-header {{ padding: 10px 12px; background: #0f172a; color: #fff; font-size: 13px; font-weight: 600; display: flex; justify-content: space-between; align-items: center; gap: 8px; }}
    #chat-header button {{ background: transparent; border: none; color: #fff; cursor: pointer; font-size: 15px; padding: 2px 4px; }}
    #agent-select {{ flex: 1; min-width: 0; background: #1e293b; color: #f8fafc; border: 1px solid #334155; border-radius: 6px; padding: 4px 8px; font-size: 12px; font-weight: 500; outline: none; cursor: pointer; }}
    #chat-messages {{ flex: 1; overflow-y: auto; padding: 14px; display: flex; flex-direction: column; gap: 10px; background: #f8fafc; }}
    .msg {{ max-width: 88%; padding: 8px 12px; border-radius: 10px; font-size: 13px; line-height: 1.5; white-space: pre-wrap; word-break: break-word; }}
    .msg.user {{ align-self: flex-end; background: #0969da; color: #fff; border-bottom-right-radius: 2px; }}
    .msg.agent {{ align-self: flex-start; background: #fff; border: 1px solid #d0d7de; border-bottom-left-radius: 2px; }}
    .msg.system {{ align-self: center; background: #fef3c7; color: #92400e; font-size: 12px; border: 1px solid #fde68a; }}
    #chat-options-bar {{ padding: 6px 12px; background: #f1f5f9; border-top: 1px solid #e2e8f0; display: flex; align-items: center; justify-content: space-between; gap: 8px; font-size: 11px; color: #475569; }}
    #chat-options-bar label {{ display: flex; align-items: center; gap: 5px; cursor: pointer; user-select: none; }}
    #chat-stop-btn {{ background: #dc2626; color: #fff; border: none; border-radius: 5px; padding: 3px 8px; font-size: 11px; font-weight: 600; cursor: pointer; }}
    #chat-input {{ border-top: 1px solid #d0d7de; padding: 10px; display: flex; gap: 8px; background: #fff; }}
    #chat-input textarea {{ flex: 1; border: 1px solid #d0d7de; border-radius: 8px; padding: 8px; font-size: 13px; resize: none; height: 40px; outline: none; }}
    #chat-input button {{ background: #0969da; color: #fff; border: none; padding: 0 16px; border-radius: 8px; cursor: pointer; font-weight: 500; }}
    #chat-fab {{ position: fixed; right: 20px; bottom: 20px; width: 50px; height: 50px; border-radius: 50%; background: #0969da; color: #fff; border: none; box-shadow: 0 8px 24px rgba(0,0,0,.25); cursor: pointer; font-size: 22px; z-index: 99; display: flex; align-items: center; justify-content: center; }}
    #chat-fab.hidden {{ display: none; }}
    #agent-settings-modal {{ position: fixed; inset: 0; background: rgba(15, 23, 42, 0.45); backdrop-filter: blur(2px); z-index: 200; display: none; align-items: center; justify-content: center; padding: 16px; }}
    #agent-settings-modal.open {{ display: flex; }}
    .agent-modal-card {{ background: #fff; border: 1px solid #d0d7de; border-radius: 12px; width: 680px; max-width: 96vw; max-height: 84vh; display: flex; flex-direction: column; box-shadow: 0 20px 50px rgba(0,0,0,0.22); overflow: hidden; }}
    .agent-modal-header {{ padding: 12px 16px; border-bottom: 1px solid #d0d7de; display: flex; justify-content: space-between; align-items: center; font-weight: 600; font-size: 14px; }}
    .agent-modal-header button {{ background: none; border: none; font-size: 16px; cursor: pointer; color: #57606a; }}
    .agent-modal-body {{ display: flex; flex: 1; min-height: 320px; overflow: hidden; }}
    .agent-list-col {{ width: 220px; border-right: 1px solid #d0d7de; background: #f6f8fa; overflow-y: auto; padding: 8px; }}
    .agent-list-group {{ font-size: 10px; font-weight: 700; color: #656d76; text-transform: uppercase; letter-spacing: 0.4px; padding: 6px 8px 4px; }}
    .agent-list-item {{ width: 100%; text-align: left; background: transparent; border: none; border-radius: 6px; padding: 6px 8px; font-size: 12px; cursor: pointer; display: flex; align-items: center; justify-content: space-between; color: #24292f; }}
    .agent-list-item:hover {{ background: #eaeef2; }}
    .agent-list-item.active {{ background: #ddf4ff; color: #0969da; font-weight: 600; }}
    .agent-form-col {{ flex: 1; padding: 16px; overflow-y: auto; display: flex; flex-direction: column; gap: 12px; }}
    .agent-field label {{ display: block; font-size: 12px; font-weight: 600; color: #24292f; margin-bottom: 4px; }}
    .agent-field input[type="text"], .agent-field input[type="password"] {{ width: 100%; padding: 7px 10px; border: 1px solid #d0d7de; border-radius: 6px; font-size: 13px; outline: none; }}
    .agent-form-actions {{ display: flex; gap: 8px; justify-content: flex-end; margin-top: auto; padding-top: 8px; border-top: 1px solid #eaeef2; }}
  </style>
</head>
<body>
  <div id="sidebar">{sidebar_content}</div>
  <div id="main-scroll"><div id="main">{main_content}</div></div>
  <div id="drop-overlay"><div class="drop-overlay-card"><div style="font-size:48px;">📥</div><h2>Thả file .md hoặc thư mục vào đây</h2><p>Hệ thống sẽ tự động quét các file Markdown và mở xem ngay lập tức.</p></div></div>
  <div id="toast"></div>
  <script>
    let selectedText = '';
    let chatOpen = false;
    let currentRel = {rel_json};
    let toastTimer = null;
    function showToast(msg, isError = false, duration = 3500) {{
      const el = document.getElementById('toast');
      el.textContent = msg;
      el.className = isError ? 'error' : '';
      el.style.display = 'block';
      clearTimeout(toastTimer);
      if (duration > 0) toastTimer = setTimeout(() => {{ el.style.display = 'none'; }}, duration);
    }}
    function openChat() {{ document.getElementById('chat-panel')?.classList.add('open'); document.getElementById('chat-fab')?.classList.add('hidden'); chatOpen = true; }}
    function closeChat() {{ document.getElementById('chat-panel')?.classList.remove('open'); document.getElementById('chat-fab')?.classList.remove('hidden'); chatOpen = false; }}
    function toggleChat() {{ chatOpen ? closeChat() : openChat(); }}
    function addMsg(role, text) {{
      const m = document.createElement('div');
      m.className = 'msg ' + role;
      m.textContent = text;
      document.getElementById('chat-messages').appendChild(m);
      m.scrollIntoView({{ behavior: 'smooth' }});
      return m;
    }}
    async function pickFolder() {{
      const btn = document.getElementById('btn-pick-folder');
      if (btn) btn.disabled = true;
      showToast('Đang mở hộp thoại chọn thư mục...', false, 0);
      try {{
        const res = await fetch('/api/pick-folder', {{ method: 'POST' }});
        const j = await res.json();
        document.getElementById('toast').style.display = 'none';
        if (j.cancelled) return;
        if (!j.ok) {{ showToast(j.error || 'Không thể chọn thư mục', true); return; }}
        window.location.href = '/';
      }} catch (e) {{ showToast('Lỗi chọn thư mục: ' + e.message, true); }}
      finally {{ if (btn) btn.disabled = false; }}
    }}
    async function pickFile() {{
      const btn = document.getElementById('btn-pick-file');
      if (btn) btn.disabled = true;
      showToast('Đang mở hộp thoại chọn file...', false, 0);
      try {{
        const res = await fetch('/api/pick-file', {{ method: 'POST' }});
        const j = await res.json();
        document.getElementById('toast').style.display = 'none';
        if (j.cancelled) return;
        if (!j.ok) {{ showToast(j.error || 'Không thể chọn file', true); return; }}
        window.location.href = j.openPath ? ('/?path=' + encodeURIComponent(j.openPath)) : '/';
      }} catch (e) {{ showToast('Lỗi chọn file: ' + e.message, true); }}
      finally {{ if (btn) btn.disabled = false; }}
    }}
    function togglePathInput() {{
      const box = document.getElementById('path-input-box');
      const isHidden = box.style.display === 'none';
      box.style.display = isHidden ? 'block' : 'none';
      if (isHidden) document.getElementById('manual-path-input').focus();
    }}
    async function submitManualPath() {{
      const p = document.getElementById('manual-path-input').value.trim();
      if (p) await switchWorkspacePath(p);
    }}
    async function openRecentDir(dirPath) {{ await switchWorkspacePath(dirPath); }}
    async function switchWorkspacePath(targetPath) {{
      try {{
        const res = await fetch('/api/workspace', {{ method: 'POST', headers: {{ 'Content-Type': 'application/json' }}, body: JSON.stringify({{ path: targetPath }}) }});
        const j = await res.json();
        if (!j.ok) {{ showToast(j.error || 'Đường dẫn không hợp lệ', true); return; }}
        window.location.href = j.openPath ? ('/?path=' + encodeURIComponent(j.openPath)) : '/';
      }} catch (e) {{ showToast('Lỗi chuyển thư mục: ' + e.message, true); }}
    }}
    async function removeRecentDir(event, dirPath) {{
      event.stopPropagation();
      try {{
        const res = await fetch('/api/workspace/recent', {{ method: 'DELETE', headers: {{ 'Content-Type': 'application/json' }}, body: JSON.stringify({{ path: dirPath }}) }});
        if ((await res.json()).ok) window.location.reload();
      }} catch {{}}
    }}
    async function shutdownServer() {{
      if (!confirm('Tắt MD Live Server đang chạy ngầm?')) return;
      try {{ await fetch('/api/shutdown', {{ method: 'POST' }}); }} catch {{}}
      if (window.webkit && window.webkit.messageHandlers && window.webkit.messageHandlers.appControl) {{
        window.webkit.messageHandlers.appControl.postMessage('quit');
      }}
      document.body.innerHTML = '<div style="margin:auto;text-align:center;font-family:sans-serif;padding:40px;"><h2>🔌 MD Live Server đã tắt</h2><p style="color:#656d76">Bạn có thể đóng tab trình duyệt này hoặc mở lại App bất cứ lúc nào.</p></div>';
    }}
    function readEntryFiles(entry, basePath = '') {{
      return new Promise((resolve) => {{
        if (!entry) return resolve([]);
        if (entry.isFile) {{
          entry.file(file => resolve([{{ file, relPath: basePath ? (basePath + '/' + file.name) : file.name }}]), () => resolve([]));
        }} else if (entry.isDirectory) {{
          if (entry.name === 'node_modules' || entry.name === '.git' || entry.name === '.notes') return resolve([]);
          const dirReader = entry.createReader();
          const allEntries = [];
          const readBatch = () => {{
            dirReader.readEntries(async (entries) => {{
              if (!entries.length) {{
                const nested = await Promise.all(allEntries.map(c => readEntryFiles(c, basePath ? (basePath + '/' + entry.name) : entry.name)));
                resolve(nested.flat());
              }} else {{ allEntries.push(...entries); readBatch(); }}
            }}, () => resolve([]));
          }};
          readBatch();
        }} else resolve([]);
      }});
    }}
    async function extractDroppedMarkdownFiles(dataTransfer) {{
      let collected = [];
      const items = dataTransfer.items ? Array.from(dataTransfer.items) : [];
      const entries = items.map(it => (typeof it.webkitGetAsEntry === 'function' ? it.webkitGetAsEntry() : null)).filter(Boolean);
      if (entries.length > 0) {{
        collected = (await Promise.all(entries.map(ent => readEntryFiles(ent, '')))).flat();
      }} else if (dataTransfer.files) {{
        collected = Array.from(dataTransfer.files).map(file => ({{ file, relPath: file.webkitRelativePath || file.name }}));
      }}
      const mdEntries = collected.filter(({{ file, relPath }}) => {{
        const name = file.name || '';
        return !name.startsWith('._') && !name.startsWith('.') && /\.(md|markdown)$/i.test(relPath);
      }});
      const payloadFiles = await Promise.all(mdEntries.map(async ({{ file, relPath }}) => ({{ path: relPath, content: await file.text() }})));
      const label = entries.length === 1 && entries[0].isDirectory ? ('Thư mục: ' + entries[0].name) : (payloadFiles.length === 1 ? payloadFiles[0].path : (payloadFiles.length + ' file Markdown'));
      return {{ files: payloadFiles, label }};
    }}
    let dragCounter = 0;
    window.addEventListener('dragenter', (e) => {{
      if (!e.dataTransfer || !Array.from(e.dataTransfer.types || []).includes('Files')) return;
      e.preventDefault(); dragCounter++;
      document.getElementById('drop-overlay').classList.add('open');
      document.getElementById('welcome-dropzone')?.classList.add('drag-active');
    }});
    window.addEventListener('dragover', (e) => {{
      if (!e.dataTransfer || !Array.from(e.dataTransfer.types || []).includes('Files')) return;
      e.preventDefault(); e.dataTransfer.dropEffect = 'copy';
    }});
    window.addEventListener('dragleave', (e) => {{
      if (!e.dataTransfer || !Array.from(e.dataTransfer.types || []).includes('Files')) return;
      dragCounter = Math.max(0, dragCounter - 1);
      if (dragCounter === 0) {{
        document.getElementById('drop-overlay').classList.remove('open');
        document.getElementById('welcome-dropzone')?.classList.remove('drag-active');
      }}
    }});
    window.addEventListener('drop', async (e) => {{
      if (!e.dataTransfer || (!e.dataTransfer.items?.length && !e.dataTransfer.files?.length)) return;
      e.preventDefault(); dragCounter = 0;
      document.getElementById('drop-overlay').classList.remove('open');
      document.getElementById('welcome-dropzone')?.classList.remove('drag-active');
      showToast('Đang đọc file Markdown vừa thả...', false, 0);
      try {{
        const {{ files, label }} = await extractDroppedMarkdownFiles(e.dataTransfer);
        if (!files.length) {{ showToast('Không tìm thấy file .md hoặc .markdown hợp lệ!', true); return; }}
        const res = await fetch('/api/drop', {{ method: 'POST', headers: {{ 'Content-Type': 'application/json' }}, body: JSON.stringify({{ files, label }}) }});
        const j = await res.json();
        if (!j.ok) {{ showToast(j.error || 'Không thể mở file kéo thả', true); return; }}
        window.location.href = '/?path=' + encodeURIComponent(j.openPath);
      }} catch (err) {{ showToast('Lỗi xử lý kéo thả: ' + err.message, true); }}
    }});
    async function syncWorkspace() {{
      const btn = document.getElementById('btn-sync');
      if (btn) {{ btn.disabled = true; btn.textContent = '⏳ Sync...'; }}
      showToast('Đang đồng bộ cấu trúc thư mục...', false, 0);
      try {{
        const res = await fetch('/api/sync', {{ method: 'POST' }});
        const j = await res.json();
        if (!j.ok) {{ showToast(j.error || 'Lỗi đồng bộ', true); return; }}
        showToast('✅ Đã đồng bộ ' + j.filesCount + ' file (.md)', false, 1500);
        setTimeout(() => window.location.reload(), 350);
      }} catch (e) {{ showToast('Lỗi đồng bộ: ' + e.message, true); }}
      finally {{ if (btn) {{ btn.disabled = false; btn.textContent = '🔄 Sync'; }} }}
    }}
    function connectLiveReload() {{
      const pill = document.getElementById('live-status');
      const es = new EventSource('/api/events');
      es.onopen = () => {{ if (pill) {{ pill.textContent = '🟢 Live'; pill.classList.remove('offline'); }} }};
      es.addEventListener('reload', async () => {{
        try {{
          if (currentRel) {{
            const res = await fetch('/api/file?path=' + encodeURIComponent(currentRel));
            if (res.ok) {{
              const data = await res.json();
              const article = document.getElementById('doc-article');
              if (article && data.html !== undefined) {{ article.innerHTML = data.html; renderMermaidDiagrams(article); }}
            }}
          }}
        }} catch {{}}
      }});
      es.onerror = () => {{ if (pill) {{ pill.textContent = '🟡 Reconnecting'; pill.classList.add('offline'); }} }};
    }}
    connectLiveReload();
    let mermaidInitialized = false;
    async function renderMermaidDiagrams(container = document) {{
      if (typeof mermaid === 'undefined') return;
      if (!mermaidInitialized) {{
        mermaid.initialize({{ startOnLoad: false, theme: 'default', securityLevel: 'loose' }});
        mermaidInitialized = true;
      }}
      const blocks = Array.from(container.querySelectorAll('pre > code.language-mermaid'));
      for (let i = 0; i < blocks.length; i++) {{
        const codeEl = blocks[i];
        const preEl = codeEl.parentElement;
        if (!preEl || preEl.dataset.mermaidDone === '1') continue;
        try {{
          const {{ svg }} = await mermaid.render('mermaid-svg-' + Date.now() + '-' + i, codeEl.textContent || '');
          const wrap = document.createElement('div'); wrap.className = 'mermaid-wrap';
          const svgBox = document.createElement('div'); svgBox.innerHTML = svg;
          const rawPre = preEl.cloneNode(true); rawPre.classList.add('mermaid-code-raw'); rawPre.style.display = 'none'; rawPre.dataset.mermaidDone = '1';
          const toggleBtn = document.createElement('button'); toggleBtn.type = 'button'; toggleBtn.className = 'mermaid-toggle-btn'; toggleBtn.textContent = 'Code';
          toggleBtn.onclick = () => {{ const s = rawPre.style.display !== 'none'; rawPre.style.display = s ? 'none' : 'block'; svgBox.style.display = s ? 'block' : 'none'; toggleBtn.textContent = s ? 'Code' : 'Sơ đồ'; }};
          wrap.appendChild(toggleBtn); wrap.appendChild(svgBox); wrap.appendChild(rawPre);
          preEl.replaceWith(wrap);
        }} catch (err) {{
          preEl.dataset.mermaidDone = '1';
          const errNote = document.createElement('div'); errNote.className = 'mermaid-error';
          errNote.textContent = '⚠️ Không thể vẽ sơ đồ Mermaid: ' + (err?.message || 'Lỗi cú pháp');
          preEl.parentNode.insertBefore(errNote, preEl);
        }}
      }}
    }}
    renderMermaidDiagrams(document.getElementById('doc-article') || document);
    document.addEventListener('mouseup', (e) => {{
      if (document.getElementById('agent-settings-modal')?.classList.contains('open')) return;
      if (!e.target.closest('#doc-article')) return;
      if (e.target.closest('#note-popup, #chat-panel, #sidebar, input, textarea, button')) return;
      const sel = window.getSelection().toString().trim();
      if (sel.length > 3) {{
        selectedText = sel;
        const r = window.getSelection().getRangeAt(0).getBoundingClientRect();
        const p = document.getElementById('note-popup');
        p.style.display = 'block';
        p.style.left = Math.max(12, Math.min(r.left, window.innerWidth - 340)) + 'px';
        p.style.top = Math.min(r.bottom + 8, window.innerHeight - 190) + 'px';
        document.getElementById('note-text').focus();
        document.getElementById('sel-preview').textContent = sel.slice(0, 200);
      }}
    }});
    function closePopup() {{ document.getElementById('note-popup').style.display = 'none'; document.getElementById('note-text').value = ''; }}
    let agentsState = {{ activeProviderId: 'agy', providers: [] }};
    let editingProviderId = null;
    let creatingGroup = null;
    let activeAbortController = null;
    async function loadAgents() {{
      if (!document.getElementById('agent-select')) return;
      try {{
        const res = await fetch('/api/agents');
        if (res.ok) {{ agentsState = await res.json(); renderAgentSelect(); }}
      }} catch {{}}
    }}
    function renderAgentSelect() {{
      const sel = document.getElementById('agent-select');
      if (!sel) return;
      sel.innerHTML = '';
      const enabled = (agentsState.providers || []).filter(p => p.enabled);
      const addGroup = (label, list) => {{
        if (!list.length) return;
        const grp = document.createElement('optgroup'); grp.label = label;
        for (const p of list) {{
          const opt = document.createElement('option'); opt.value = p.id;
          const status = p.type === 'cli' ? (p.available ? '🟢 ' : '⚪ ') : ((!p.requiresKey || p.hasApiKey) ? '⚡ ' : '🔑 ');
          opt.textContent = status + p.name + (p.model ? ' (' + p.model + ')' : '');
          if (p.id === agentsState.activeProviderId) opt.selected = true;
          grp.appendChild(opt);
        }}
        sel.appendChild(grp);
      }};
      addGroup('🤖 Agents (CLI)', enabled.filter(p => p.group === 'agent'));
      addGroup('⚡ Providers (API / Local)', enabled.filter(p => p.group === 'provider'));
    }}
    async function onAgentChange() {{
      const sel = document.getElementById('agent-select');
      if (!sel) return;
      agentsState.activeProviderId = sel.value;
      try {{ await fetch('/api/agents', {{ method: 'POST', headers: {{ 'Content-Type': 'application/json' }}, body: JSON.stringify({{ activeProviderId: sel.value }}) }}); }} catch {{}}
    }}
    async function openAgentSettings() {{
      const modal = document.getElementById('agent-settings-modal');
      if (!modal) return;
      closePopup();
      window.getSelection()?.removeAllRanges();
      if (!agentsState.providers.length) await loadAgents();
      creatingGroup = null;
      editingProviderId = agentsState.activeProviderId || agentsState.providers[0]?.id || null;
      renderAgentSettingsModal();
      modal.classList.add('open');
    }}
    function closeAgentSettings() {{ creatingGroup = null; document.getElementById('agent-settings-modal')?.classList.remove('open'); }}
    function startNewProvider(group) {{ creatingGroup = group; editingProviderId = null; renderAgentSettingsModal(); }}
    function renderAgentSettingsModal() {{
      const listEl = document.getElementById('agent-settings-list');
      const formEl = document.getElementById('agent-settings-form');
      if (!listEl || !formEl) return;
      const renderGroup = (title, groupKey, items) => {{
        let html = '<div class="agent-list-group" style="display:flex;align-items:center;justify-content:space-between;"><span>' + title + '</span><button type="button" data-group="' + groupKey + '" onclick="startNewProvider(this.dataset.group)" style="background:none;border:none;color:#0969da;font-size:11px;font-weight:600;cursor:pointer;padding:0 4px;">+ Thêm</button></div>';
        html += items.map(p => {{
          const isAct = !creatingGroup && p.id === editingProviderId ? ' active' : '';
          const dot = p.type === 'cli' ? (p.available ? '🟢' : '⚪') : ((!p.requiresKey || p.hasApiKey) ? '⚡' : '🔑');
          return '<button type="button" class="agent-list-item' + isAct + '" data-id="' + p.id + '" onclick="creatingGroup=null;editingProviderId=this.dataset.id;renderAgentSettingsModal()"><span>' + p.name + '</span><span>' + dot + '</span></button>';
        }}).join('');
        return html;
      }};
      listEl.innerHTML = renderGroup('🤖 Agents (CLI)', 'agent', agentsState.providers.filter(p => p.group === 'agent')) + renderGroup('⚡ Providers (API)', 'provider', agentsState.providers.filter(p => p.group === 'provider'));
      if (creatingGroup) {{
        const isApi = creatingGroup === 'provider';
        let newHtml = '<div style="font-size:15px;font-weight:700;">' + (isApi ? '➕ Thêm Provider API mới' : '➕ Thêm Agent CLI mới') + '</div><div class="agent-field"><label>Tên hiển thị</label><input type="text" id="new-name" placeholder="' + (isApi ? 'vd: DeepSeek, Groq...' : 'vd: Pi Agent, Aider...') + '"></div>';
        if (isApi) {{
          newHtml += '<div class="agent-field"><label>Base URL (OpenAI-compatible)</label><input type="text" id="new-baseurl" value="http://localhost:1234/v1"></div><div class="agent-field"><label>Model</label><input type="text" id="new-model"></div><div class="agent-field"><label>API Key</label><input type="password" id="new-apikey"></div>';
        }} else {{
          newHtml += '<div class="agent-field"><label>Lệnh CLI (Command)</label><input type="text" id="new-command" placeholder="vd: pi -p"></div><div class="agent-field"><label>Model (tùy chọn)</label><input type="text" id="new-cli-model"></div>';
        }}
        newHtml += '<div class="agent-form-actions"><button type="button" class="btn-ws" onclick="creatingGroup=null;editingProviderId=agentsState.activeProviderId;renderAgentSettingsModal()">Hủy</button><button type="button" class="btn-ws btn-primary" onclick="createNewProvider()">💾 Tạo &amp; Chọn</button></div>';
        formEl.innerHTML = newHtml;
        return;
      }}
      const p = agentsState.providers.find(x => x.id === editingProviderId);
      if (!p) return;
      let fieldsHtml = '<div style="display:flex;align-items:center;justify-content:space-between;"><strong style="font-size:15px;">' + p.name + '</strong><label style="font-size:12px;display:flex;align-items:center;gap:6px;cursor:pointer;"><input type="checkbox" id="cfg-enabled" ' + (p.enabled ? 'checked' : '') + '> Bật trong danh sách</label></div>';
      if (p.custom) fieldsHtml += '<div class="agent-field"><label>Tên hiển thị</label><input type="text" id="cfg-name" value="' + (p.name || '').replace(/"/g, '&quot;') + '"></div>';
      if (p.type === 'cli') {{
        fieldsHtml += '<div class="agent-field"><label>Lệnh CLI (Command)</label><input type="text" id="cfg-command" value="' + (p.command || '').replace(/"/g, '&quot;') + '"></div><div class="agent-field"><label>Model (tùy chọn — tự gắn cờ ' + (p.modelFlag || '--model') + ')</label><div style="display:flex;gap:6px;"><input type="text" id="cfg-cli-model" list="model-suggestions" value="' + (p.model || '').replace(/"/g, '&quot;') + '" placeholder="Chọn hoặc nhập tên model..."><button type="button" class="btn-ws" id="btn-load-models" onclick="loadProviderModels(false)" style="flex:0 0 auto;padding:6px 10px;">🔄 Tải</button></div></div><div style="font-size:12px;color:#57606a;">Trạng thái: ' + (p.available ? '🟢 Đã cài đặt' : '⚪ Chưa tìm thấy lệnh') + '</div>';
      }} else {{
        fieldsHtml += '<div class="agent-field"><label>Base URL</label><input type="text" id="cfg-baseurl" value="' + (p.baseUrl || '').replace(/"/g, '&quot;') + '"></div><div class="agent-field"><label>Model</label><div style="display:flex;gap:6px;"><input type="text" id="cfg-model" list="model-suggestions" value="' + (p.model || '').replace(/"/g, '&quot;') + '" placeholder="Chọn hoặc nhập tên model..."><button type="button" class="btn-ws" id="btn-load-models" onclick="loadProviderModels(false)" style="flex:0 0 auto;padding:6px 10px;">🔄 Tải</button></div></div><div class="agent-field"><label>API Key ' + (p.hasApiKey ? '(Đã lưu)' : '') + '</label><input type="password" id="cfg-apikey" placeholder="' + (p.hasApiKey ? '••••••••••••' : 'Nhập API Key...') + '"></div>';
      }}
      fieldsHtml += '<datalist id="model-suggestions"></datalist><div id="cfg-test-result" style="font-size:12px;min-height:18px;"></div><div class="agent-form-actions">' + (p.custom ? '<button type="button" class="btn-ws" data-id="' + p.id + '" onclick="deleteAgentItem(this.dataset.id)" style="color:#cf222e;margin-right:auto;">🗑 Xóa</button>' : '') + '<button type="button" class="btn-ws" onclick="testAgentConnection()">🧪 Test kết nối</button><button type="button" class="btn-ws btn-primary" onclick="saveAgentSettings()">💾 Lưu &amp; Chọn</button></div>';
      formEl.innerHTML = fieldsHtml;
      loadProviderModels(true);
    }}
    async function loadProviderModels(silent) {{
      const updated = collectEditedProvider();
      if (!updated) return;
      const btn = document.getElementById('btn-load-models');
      if (btn && !silent) {{ btn.disabled = true; btn.textContent = '⏳...'; }}
      try {{
        const res = await fetch('/api/agents/models', {{ method: 'POST', headers: {{ 'Content-Type': 'application/json' }}, body: JSON.stringify({{ provider: updated }}) }});
        const j = await res.json();
        const dl = document.getElementById('model-suggestions');
        if (j.ok && Array.isArray(j.models)) {{
          if (dl) dl.innerHTML = j.models.map(m => '<option value="' + m.replace(/"/g, '&quot;') + '"></option>').join('');
          if (!silent) showToast(j.models.length ? ('✅ Đã tải ' + j.models.length + ' model') : 'Không có model gợi ý, hãy nhập tay');
        }} else if (!silent) {{
          showToast(j.error || 'Không tải được danh sách model', true);
        }}
      }} catch (e) {{
        if (!silent) showToast('Lỗi tải model: ' + e.message, true);
      }} finally {{
        if (btn && !silent) {{ btn.disabled = false; btn.textContent = '🔄 Tải'; }}
      }}
    }}
    async function createNewProvider() {{
      const isApi = creatingGroup === 'provider';
      const name = document.getElementById('new-name')?.value.trim();
      if (!name) {{ showToast('Vui lòng nhập tên hiển thị', true); return; }}
      const payload = isApi
        ? {{ group: 'provider', type: 'openai', name, baseUrl: document.getElementById('new-baseurl')?.value.trim() || '', model: document.getElementById('new-model')?.value.trim() || '', apiKey: document.getElementById('new-apikey')?.value.trim() || '' }}
        : {{ group: 'agent', type: 'cli', name, command: document.getElementById('new-command')?.value.trim() || '', model: document.getElementById('new-cli-model')?.value.trim() || '' }};
      try {{
        const res = await fetch('/api/agents', {{ method: 'POST', headers: {{ 'Content-Type': 'application/json' }}, body: JSON.stringify({{ create: true, provider: payload }}) }});
        const j = await res.json();
        if (!j.ok) {{ showToast(j.error || 'Không thể tạo mới', true); return; }}
        creatingGroup = null; agentsState = j.agents; editingProviderId = j.createdId;
        renderAgentSelect(); renderAgentSettingsModal(); showToast('✅ Đã thêm ' + name);
      }} catch (e) {{ showToast('Lỗi tạo mới: ' + e.message, true); }}
    }}
    async function deleteAgentItem(id) {{
      if (!confirm('Xóa mục này khỏi danh sách?')) return;
      try {{
        const res = await fetch('/api/agents', {{ method: 'DELETE', headers: {{ 'Content-Type': 'application/json' }}, body: JSON.stringify({{ id }}) }});
        const j = await res.json();
        if (!j.ok) {{ showToast(j.error || 'Không thể xóa', true); return; }}
        agentsState = j.agents; editingProviderId = agentsState.activeProviderId;
        renderAgentSelect(); renderAgentSettingsModal(); showToast('🗑 Đã xóa');
      }} catch (e) {{ showToast('Lỗi xóa: ' + e.message, true); }}
    }}
    function collectEditedProvider() {{
      const p = agentsState.providers.find(x => x.id === editingProviderId);
      if (!p) return null;
      const updated = {{ id: p.id, enabled: document.getElementById('cfg-enabled')?.checked ?? true }};
      const nameEl = document.getElementById('cfg-name');
      if (nameEl && nameEl.value.trim()) updated.name = nameEl.value.trim();
      if (p.type === 'cli') {{
        updated.command = document.getElementById('cfg-command')?.value.trim() || '';
        updated.model = document.getElementById('cfg-cli-model')?.value.trim() || '';
      }} else {{
        updated.baseUrl = document.getElementById('cfg-baseurl')?.value.trim() || '';
        updated.model = document.getElementById('cfg-model')?.value.trim() || '';
        const k = document.getElementById('cfg-apikey')?.value.trim();
        if (k) updated.apiKey = k;
      }}
      return updated;
    }}
    async function saveAgentSettings() {{
      const updated = collectEditedProvider();
      if (!updated) return;
      try {{
        const res = await fetch('/api/agents', {{ method: 'POST', headers: {{ 'Content-Type': 'application/json' }}, body: JSON.stringify({{ activeProviderId: updated.enabled ? updated.id : agentsState.activeProviderId, provider: updated }}) }});
        const j = await res.json();
        if (!j.ok) {{ showToast(j.error || 'Lỗi lưu cấu hình', true); return; }}
        agentsState = j.agents; renderAgentSelect(); renderAgentSettingsModal(); showToast('✅ Đã lưu cấu hình ' + updated.id);
      }} catch (e) {{ showToast('Lỗi lưu: ' + e.message, true); }}
    }}
    async function testAgentConnection() {{
      const updated = collectEditedProvider();
      if (!updated) return;
      const out = document.getElementById('cfg-test-result');
      if (out) {{ out.style.color = '#57606a'; out.textContent = '⏳ Đang kiểm tra kết nối...'; }}
      try {{
        const res = await fetch('/api/agents/test', {{ method: 'POST', headers: {{ 'Content-Type': 'application/json' }}, body: JSON.stringify({{ provider: updated }}) }});
        const j = await res.json();
        if (out) {{ out.style.color = j.ok ? '#1a7f37' : '#cf222e'; out.textContent = j.ok ? ('✅ Thành công: ' + (j.reply || 'OK')) : ('❌ Lỗi: ' + j.error); }}
      }} catch (e) {{ if (out) {{ out.style.color = '#cf222e'; out.textContent = '❌ ' + e.message; }} }}
    }}
    function stopAgentStream() {{ if (activeAbortController) {{ activeAbortController.abort(); activeAbortController = null; }} }}
    async function streamNoteToAgent({{ selection, note, agentEl }}) {{
      const filePath = new URLSearchParams(location.search).get('path') || '';
      const providerId = document.getElementById('agent-select')?.value || agentsState.activeProviderId;
      const includeFileContext = Boolean(document.getElementById('include-file-ctx')?.checked);
      const stopBtn = document.getElementById('chat-stop-btn');
      stopAgentStream();
      activeAbortController = new AbortController();
      if (stopBtn) stopBtn.style.display = 'inline-block';
      try {{
        const res = await fetch('/api/note', {{
          method: 'POST', headers: {{ 'Content-Type': 'application/json' }},
          body: JSON.stringify({{ path: filePath, selection, note, providerId, includeFileContext }}),
          signal: activeAbortController.signal
        }});
        if (!res.body || !res.headers.get('content-type')?.includes('text/event-stream')) {{
          const j = await res.json().catch(() => ({{}}));
          agentEl.textContent = j.message || j.error || 'Đã gửi note thành công!';
          return;
        }}
        const reader = res.body.getReader(); const decoder = new TextDecoder();
        let buf = ''; let full = '';
        while (true) {{
          const {{ done, value }} = await reader.read();
          if (done) break;
          buf += decoder.decode(value, {{ stream: true }});
          let idx;
          while ((idx = buf.indexOf('\n\n')) !== -1) {{
            const chunk = buf.slice(0, idx); buf = buf.slice(idx + 2);
            if (chunk.startsWith('data: ')) {{
              try {{
                const j = JSON.parse(chunk.slice(6));
                if (j.chunk) {{ full += j.chunk; agentEl.textContent = full.slice(-12000); agentEl.scrollIntoView({{ behavior: 'smooth' }}); }}
                if (j.done && !full) agentEl.textContent = '✅ Đã hoàn tất & lưu ghi chú.';
                if (j.error) agentEl.textContent = '❌ Lỗi: ' + j.error;
              }} catch {{}}
            }}
          }}
        }}
      }} catch (e) {{
        if (e.name === 'AbortError') agentEl.textContent += '\n\n[⏹ Đã dừng]';
        else agentEl.textContent = '❌ Lỗi kết nối: ' + e.message;
      }} finally {{ activeAbortController = null; if (stopBtn) stopBtn.style.display = 'none'; }}
    }}
    async function sendToAgent() {{
      const note = document.getElementById('note-text').value.trim();
      if (!note && !selectedText) return;
      const userText = (selectedText ? ('> ' + selectedText + '\n\n') : '') + note;
      const selSnap = selectedText;
      closePopup(); openChat(); addMsg('user', userText);
      const agentEl = addMsg('agent', '⏳ Đang xử lý...');
      await streamNoteToAgent({{ selection: selSnap, note, agentEl }});
    }}
    async function sendChatInput() {{
      const el = document.getElementById('chat-input-text');
      const text = el.value.trim();
      if (!text) return;
      el.value = ''; addMsg('user', text);
      const agentEl = addMsg('agent', '⏳ ...');
      await streamNoteToAgent({{ selection: '', note: text, agentEl }});
    }}
    document.addEventListener('DOMContentLoaded', loadAgents);
    const TREE_STORAGE_KEY = 'mdLiveOpenFolders:' + {dir_json};
    function saveOpenFolders() {{
      const searchEl = document.getElementById('search');
      if (searchEl && searchEl.value.trim() !== '') return;
      const openList = Array.from(document.querySelectorAll('#file-tree .tree-folder[open]')).map(d => d.dataset.folder).filter(Boolean);
      try {{ sessionStorage.setItem(TREE_STORAGE_KEY, JSON.stringify(openList)); }} catch {{}}
    }}
    function restoreOpenFolders() {{
      try {{
        const raw = sessionStorage.getItem(TREE_STORAGE_KEY);
        if (raw) {{
          const saved = new Set(JSON.parse(raw));
          document.querySelectorAll('#file-tree .tree-folder').forEach(folder => {{
            const p = folder.dataset.folder;
            const isAnc = Boolean(currentRel) && (currentRel === p || currentRel.startsWith(p + '/'));
            folder.open = isAnc || saved.has(p);
          }});
        }}
      }} catch {{}}
      document.querySelector('#file-tree .tree-file.active')?.scrollIntoView({{ block: 'nearest' }});
    }}
    function expandAllFolders() {{ document.querySelectorAll('#file-tree .tree-folder').forEach(f => {{ if (f.style.display !== 'none') f.open = true; }}); saveOpenFolders(); }}
    function collapseAllFolders() {{ document.querySelectorAll('#file-tree .tree-folder').forEach(f => {{ f.open = false; }}); saveOpenFolders(); }}
    restoreOpenFolders();
    document.getElementById('file-tree')?.addEventListener('toggle', (e) => {{ if (e.target?.classList?.contains('tree-folder')) saveOpenFolders(); }}, true);
    document.addEventListener('input', (e) => {{
      if (e.target.id === 'search') {{
        const q = e.target.value.trim().toLowerCase();
        const folders = document.querySelectorAll('#file-tree .tree-folder');
        const files = document.querySelectorAll('#file-tree .tree-file');
        if (q) {{
          folders.forEach(f => {{ if (f.dataset.wasOpen === undefined) f.dataset.wasOpen = f.open ? '1' : '0'; }});
          files.forEach(a => {{ a.style.display = (a.dataset.path || a.textContent).toLowerCase().includes(q) ? '' : 'none'; }});
          folders.forEach(f => {{ const m = Array.from(f.querySelectorAll('.tree-file')).some(a => a.style.display !== 'none'); f.style.display = m ? '' : 'none'; f.open = m; }});
        }} else {{
          files.forEach(a => {{ a.style.display = ''; }});
          folders.forEach(f => {{ f.style.display = ''; if (f.dataset.wasOpen !== undefined) {{ f.open = f.dataset.wasOpen === '1'; delete f.dataset.wasOpen; }} }});
        }}
      }}
    }});
    document.addEventListener('keydown', (e) => {{ if (e.key === 'Escape') {{ closePopup(); closeAgentSettings(); }} }});
  </script>
  {chat_html}
  <div id="note-popup">
    <div style="font-size:12px;font-weight:600;color:#656d76;margin-bottom:6px">Gửi ghi chú đến AI Agent:</div>
    <div id="sel-preview" style="font-size:12px;background:#f6f8fa;padding:6px;border-radius:6px;margin-bottom:8px;max-height:60px;overflow:auto;color:#57606a"></div>
    <textarea id="note-text" placeholder="Nhập ghi chú hoặc chỉ thị cho Agent..."></textarea>
    <div style="margin-top:8px;display:flex;gap:8px;justify-content:flex-end">
      <button onclick="closePopup()" style="background:#f6f8fa;color:#24292f;border:1px solid #d0d7de">Đóng</button>
      <button onclick="sendToAgent()">Gửi Agent</button>
    </div>
  </div>
</body>
</html>"##,
        title = escape_html(title),
        sidebar_content = sidebar_content,
        main_content = main_content,
        rel_json = rel_json,
        dir_json = dir_json,
        chat_html = chat_html,
    )
}
