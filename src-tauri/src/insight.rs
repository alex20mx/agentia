//! "Progreso" and "Actividad" for a task, read from the agent's own session log — no hooks needed.
//! Claude Code writes every session to ~/.claude/projects/<cwd with non-alphanumerics as '-'>/<id>.jsonl;
//! we read the tail of the newest one: its latest TodoWrite list = progress, tool calls = activity.
use serde::Serialize;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

#[derive(Serialize, Clone, Default)]
pub struct Todo {
    pub content: String,
    pub status: String, // pending | in_progress | completed
}

#[derive(Serialize, Clone, Default)]
pub struct Activity {
    pub kind: String, // read | edit | run | search | web | agent | other
    pub text: String,
    pub ts: String,
}

#[derive(Serialize, Clone, Default)]
pub struct Insight {
    pub todos: Vec<Todo>,
    pub activity: Vec<Activity>,
    pub session: String,
}

fn claude_dir(cwd: &Path) -> PathBuf {
    let enc: String = cwd.to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    dirs::home_dir().unwrap_or_default().join(".claude/projects").join(enc)
}

fn newest_jsonl(dir: &Path) -> Option<PathBuf> {
    std::fs::read_dir(dir)
        .ok()?
        .filter_map(|e| e.ok())
        .filter(|e| e.path().extension().map(|x| x == "jsonl").unwrap_or(false))
        .max_by_key(|e| e.metadata().and_then(|m| m.modified()).ok())
        .map(|e| e.path())
}

fn short(s: &str, n: usize) -> String {
    let s = s.replace('\n', " ");
    if s.chars().count() > n { format!("{}…", s.chars().take(n).collect::<String>()) } else { s }
}

/// What a shell command actually does: drop a leading `cd "<task folder>" &&` (agents prefix almost every
/// command with it) and show home as ~, so the activity log shows `npm run build`, not the folder path.
fn tidy_cmd(cmd: &str) -> String {
    let mut c = cmd.trim();
    while let Some(rest) = c.strip_prefix("cd ") {
        match rest.find("&&").map(|i| (i, 2)).or_else(|| rest.find(';').map(|i| (i, 1))) {
            Some((i, n)) => c = rest[i + n..].trim_start(),
            None => break, // just a cd: keep it
        }
    }
    // a script piped in (python3 - <<'EOF' …): its first line says what it is
    let first = c.lines().next().unwrap_or(c);
    let c = if first.len() < c.len() { format!("{first} …") } else { c.to_string() };
    let home = dirs::home_dir().map(|h| h.to_string_lossy().to_string()).unwrap_or_default();
    if home.len() > 1 { c.replace(&home, "~") } else { c }
}

fn file_name(p: &str) -> String {
    Path::new(p).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| p.to_string())
}

/// The last lines of a session log that mention one of `kinds`, oldest first. Reads backwards in growing
/// windows (512 KB → 32 MB) until it has `want` of them: newer Claude Code versions write huge lines
/// (pasted images, request dumps) that can fill a fixed tail with nothing useful. Lines over 1 MB are skipped,
/// and the bytes are decoded lossily so a window starting mid-character doesn't drop everything.
fn recent_lines(file: &Path, kinds: &[&str], want: usize) -> Vec<String> {
    let Ok(mut f) = std::fs::File::open(file) else { return vec![] };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let mut window: u64 = 512 * 1024;
    loop {
        let start = len.saturating_sub(window);
        let _ = f.seek(SeekFrom::Start(start));
        let mut bytes = Vec::new();
        let _ = f.read_to_end(&mut bytes);
        let text = String::from_utf8_lossy(&bytes);
        let mut lines: Vec<&str> = text.lines().collect();
        if start > 0 && !lines.is_empty() {
            lines.remove(0); // cut in half
        }
        let hits: Vec<String> = lines
            .into_iter()
            .filter(|l| l.len() < 1_048_576 && kinds.iter().any(|k| l.contains(&format!("\"type\":{k}"))))
            .map(String::from)
            .collect();
        if hits.len() >= want || start == 0 || window >= 32 * 1024 * 1024 {
            let skip = hits.len().saturating_sub(want.max(200));
            return hits.into_iter().skip(skip).collect();
        }
        window *= 4;
    }
}

pub fn read(cwd: &Path) -> Insight {
    let mut out = Insight::default();
    let Some(file) = newest_jsonl(&claude_dir(cwd)) else { return out };
    out.session = file.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    for line in recent_lines(&file, &["\"assistant\""], 40) {
        let line = line.as_str();
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else { continue };
        if v["type"] != "assistant" {
            continue;
        }
        let ts = v["timestamp"].as_str().unwrap_or_default().to_string();
        let Some(items) = v["message"]["content"].as_array() else { continue };
        for it in items {
            if it["type"] != "tool_use" {
                continue;
            }
            let name = it["name"].as_str().unwrap_or_default();
            let inp = &it["input"];
            if name == "TodoWrite" {
                if let Some(todos) = inp["todos"].as_array() {
                    out.todos = todos
                        .iter()
                        .map(|t| Todo {
                            content: t["content"].as_str().or(t["activeForm"].as_str()).unwrap_or_default().to_string(),
                            status: t["status"].as_str().unwrap_or("pending").to_string(),
                        })
                        .collect();
                }
                continue;
            }
            let (kind, text) = match name {
                "Read" => ("read", format!("Leyó {}", file_name(inp["file_path"].as_str().unwrap_or("un archivo")))),
                "Edit" | "MultiEdit" => ("edit", format!("Editó {}", file_name(inp["file_path"].as_str().unwrap_or("un archivo")))),
                "Write" => ("edit", format!("Creó {}", file_name(inp["file_path"].as_str().unwrap_or("un archivo")))),
                "Bash" => ("run", format!("Ejecutó {}", short(&tidy_cmd(inp["command"].as_str().unwrap_or("un comando")), 140))),
                "Grep" | "Glob" => ("search", format!("Buscó {}", short(inp["pattern"].as_str().unwrap_or(""), 40))),
                "WebFetch" | "WebSearch" => ("web", "Buscó en internet".to_string()),
                "Task" | "Agent" => ("agent", format!("Lanzó un subagente: {}", short(inp["description"].as_str().unwrap_or(""), 40))),
                n => ("other", format!("Usó {n}")),
            };
            out.activity.push(Activity { kind: kind.into(), text, ts: ts.clone() });
        }
    }
    let n = out.activity.len();
    if n > 14 {
        out.activity.drain(..n - 14);
    }
    out.activity.reverse(); // newest first
    out
}

/// One-line summary of a task's latest agent session for the sidebar: the agent's last words + when.
#[derive(Serialize, Clone, Default)]
pub struct SessionLine {
    pub text: String,
    pub at: u64, // epoch seconds of the last write
}

pub fn session_line(cwd: &Path) -> Option<SessionLine> {
    let file = newest_jsonl(&claude_dir(cwd))?;
    let at = file.metadata().ok()?.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
    let mut text = String::new();
    for line in recent_lines(&file, &["\"assistant\"", "\"summary\""], 6) {
        let line = line.as_str();
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else { continue };
        if v["type"] == "summary" {
            if let Some(s) = v["summary"].as_str() {
                text = s.to_string();
            }
        }
        if v["type"] != "assistant" {
            continue;
        }
        for it in v["message"]["content"].as_array().into_iter().flatten() {
            if it["type"] == "text" {
                if let Some(t) = it["text"].as_str() {
                    let t = t.trim();
                    if !t.is_empty() {
                        text = t.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim_start_matches(['#', '*', ' ']).to_string();
                    }
                }
            }
        }
    }
    Some(SessionLine { text: short(&text, 70), at })
}

/// A project's own icon: favicon / logo found in the repo (as a data URL), or "shopify" for themes/apps.
pub fn project_icon(repo: &Path) -> String {
    // read once per run: the sidebar refreshes every 15 s and icons almost never change
    static CACHE: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<PathBuf, String>>> = std::sync::OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    if let Some(i) = cache.lock().unwrap().get(repo) {
        return i.clone();
    }
    let icon = find_icon(repo);
    cache.lock().unwrap().insert(repo.to_path_buf(), icon.clone());
    icon
}

fn find_icon(repo: &Path) -> String {
    const CANDIDATES: &[&str] = &[
        "public/favicon.svg", "public/logo.svg", "public/icon.svg", "app/icon.svg", "src/app/icon.svg", "static/favicon.svg",
        "public/favicon.png", "public/apple-touch-icon.png", "public/logo.png", "public/icon.png", "app/icon.png",
        "src/app/icon.png", "static/favicon.png", "assets/logo.png", "assets/icon.png", "logo.png", "icon.png",
        "public/favicon.ico", "app/favicon.ico", "src/app/favicon.ico", "favicon.ico",
    ];
    for c in CANDIDATES {
        let p = repo.join(c);
        let Ok(meta) = p.metadata() else { continue };
        if !meta.is_file() || meta.len() > 150_000 {
            continue;
        }
        let Ok(bytes) = std::fs::read(&p) else { continue };
        let mime = if c.ends_with(".svg") { "image/svg+xml" } else if c.ends_with(".ico") { "image/x-icon" } else { "image/png" };
        return format!("data:{mime};base64,{}", b64(&bytes));
    }
    let shopify = ["shopify.app.toml", "config/settings_schema.json", "layout/theme.liquid", ".shopify"]
        .iter()
        .any(|f| repo.join(f).exists());
    if shopify { "shopify".into() } else { String::new() }
}

fn b64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len() * 4 / 3 + 4);
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

/// What another agent needs to pick a Claude task up: what was asked, the plan, and Claude's last words.
#[derive(Default)]
pub struct Brief {
    pub first_ask: String,
    pub recent_asks: Vec<String>,
    pub last_words: String,
    pub todos: Vec<Todo>,
}

fn user_text(v: &serde_json::Value) -> Option<String> {
    if v["type"] != "user" || v["isMeta"] == true {
        return None;
    }
    let c = &v["message"]["content"];
    let t = if let Some(s) = c.as_str() {
        s.to_string()
    } else {
        c.as_array()?.iter().filter(|i| i["type"] == "text").filter_map(|i| i["text"].as_str()).collect::<Vec<_>>().join("\n")
    };
    let t = t.trim();
    // skip tool results, slash-command plumbing and system reminders
    if t.is_empty() || t.starts_with('<') || t.starts_with("Caveat:") {
        return None;
    }
    Some(t.to_string())
}

fn clip(s: &str, n: usize) -> String {
    if s.chars().count() > n { format!("{}…", s.chars().take(n).collect::<String>()) } else { s.to_string() }
}

pub fn brief(cwd: &Path) -> Brief {
    let mut out = Brief { todos: read(cwd).todos, ..Default::default() };
    let Some(file) = newest_jsonl(&claude_dir(cwd)) else { return out };
    let Ok(all) = std::fs::read_to_string(&file) else { return out };
    let lines: Vec<&str> = all.lines().collect();
    for line in &lines {
        if let Some(t) = serde_json::from_str(line).ok().as_ref().and_then(user_text) {
            out.first_ask = clip(&t, 1500);
            break;
        }
    }
    for line in lines.iter().rev().take(4000) {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else { continue };
        if out.last_words.is_empty() && v["type"] == "assistant" {
            let t: Vec<&str> = v["message"]["content"].as_array().into_iter().flatten()
                .filter(|i| i["type"] == "text").filter_map(|i| i["text"].as_str()).collect();
            let t = t.join("\n");
            if !t.trim().is_empty() {
                out.last_words = clip(t.trim(), 1500);
            }
        }
        if out.recent_asks.len() < 4 {
            if let Some(t) = user_text(&v) {
                if clip(&t, 1500) != out.first_ask {
                    out.recent_asks.push(clip(&t, 600));
                }
            }
        }
        if !out.last_words.is_empty() && out.recent_asks.len() >= 4 {
            break;
        }
    }
    out.recent_asks.reverse();
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn brief_of_a_real_session() {
        let home = dirs::home_dir().unwrap();
        let b = super::brief(&home.join("orca/workspaces/LADY-BUG/whatsapp"));
        let i = super::read(&home.join("orca/workspaces/GOGA&CO/mi-rama-alex"));
        println!("ACTIVITY {} TODOS {} first: {:?}", i.activity.len(), i.todos.len(), i.activity.first().map(|a| a.text.clone()));
        println!("SESSION {:?}", super::session_line(&home.join("orca/workspaces/GOGA&CO/mi-rama-alex")).map(|s| s.text));
        println!("FIRST: {}\nRECENT: {:?}\nLAST: {}\nTODOS: {}", super::clip(&b.first_ask, 200), b.recent_asks.iter().map(|a| super::clip(a, 80)).collect::<Vec<_>>(), super::clip(&b.last_words, 200), b.todos.len());
    }
}
