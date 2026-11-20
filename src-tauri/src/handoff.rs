//! Passing a task from one agent to another (e.g. when Claude runs out of plan usage).
//! The brief lives in `<task>/.agentia/HANDOFF.md`, kept out of git through `info/exclude`, and grows with
//! every handoff: each one appends what was asked, the plan, the last words of the previous agent and
//! the files changed so far, and the incoming agent is asked to append its own notes before it stops.
//! What each agent said is read from its own session log: Claude (~/.claude/projects), Copilot
//! (~/.copilot/session-state) and Codex (~/.codex/sessions); otherwise from the end of its terminal.
use crate::insight::{self, Todo};
use anyhow::Result;
use std::path::{Path, PathBuf};

pub const FILE: &str = ".agentia/HANDOFF.md";

/// Each task gets its own file; tasks that share a plain folder (id "<folder>#tarea/<slug>") get HANDOFF-<slug>.md.
pub fn file_for(task_id: &str) -> String {
    match task_id.split_once("#tarea/") {
        Some((_, slug)) => format!(".agentia/HANDOFF-{slug}.md"),
        None => FILE.to_string(),
    }
}

#[derive(Default)]
pub struct Brief {
    pub first_ask: String,
    pub recent_asks: Vec<String>,
    pub last_words: String,
    pub todos: Vec<Todo>,
}

pub fn agent_name(a: &str) -> &'static str {
    match a {
        "codex" => "Codex",
        "copilot" => "Copilot CLI",
        "opencode" => "OpenCode",
        _ => "Claude Code",
    }
}

fn clip(s: &str, n: usize) -> String {
    let s = s.trim();
    if s.chars().count() > n { format!("{}…", s.chars().take(n).collect::<String>()) } else { s.to_string() }
}

/// Text a user typed (not tool results, injected context or slash-command plumbing).
fn is_human(t: &str) -> bool {
    let t = t.trim();
    !t.is_empty() && !t.starts_with('<') && !t.starts_with("Caveat:")
}

/// Fill a brief from a list of (role, text) messages in order.
fn from_messages(msgs: Vec<(bool, String)>) -> Brief {
    let mut b = Brief::default();
    if let Some((_, t)) = msgs.iter().find(|(user, t)| *user && is_human(t)) {
        b.first_ask = clip(t, 2000);
    }
    if let Some((_, t)) = msgs.iter().rev().find(|(user, t)| !*user && !t.trim().is_empty()) {
        b.last_words = clip(t, 2500);
    }
    let first = b.first_ask.clone();
    b.recent_asks = msgs
        .iter()
        .rev()
        .filter(|(user, t)| *user && is_human(t) && clip(t, 2000) != first)
        .take(5)
        .map(|(_, t)| clip(t, 700))
        .collect();
    b.recent_asks.reverse();
    b
}

fn copilot(cwd: &Path) -> Option<Brief> {
    let root = dirs::home_dir()?.join(".copilot/session-state");
    let want = cwd.to_string_lossy().to_string();
    let dir = std::fs::read_dir(root)
        .ok()?
        .filter_map(|e| e.ok())
        .filter(|e| {
            std::fs::read_to_string(e.path().join("workspace.yaml"))
                .map(|y| y.lines().any(|l| l.strip_prefix("cwd:").map(|v| v.trim().trim_matches('"') == want).unwrap_or(false)))
                .unwrap_or(false)
        })
        .max_by_key(|e| e.path().join("events.jsonl").metadata().and_then(|m| m.modified()).ok())?
        .path();
    let text = std::fs::read_to_string(dir.join("events.jsonl")).ok()?;
    let msgs = text
        .lines()
        .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
        .filter_map(|v| {
            let user = match v["type"].as_str()? {
                "user.message" => true,
                "assistant.message" => false,
                _ => return None,
            };
            Some((user, v["data"]["content"].as_str()?.to_string()))
        })
        .collect();
    Some(from_messages(msgs))
}

fn codex(cwd: &Path) -> Option<Brief> {
    // ~/.codex/sessions/YYYY/MM/DD/rollout-*.jsonl, first line = session_meta with the cwd
    let root = dirs::home_dir()?.join(".codex/sessions");
    let mut files: Vec<(std::time::SystemTime, PathBuf)> = Vec::new();
    let mut stack = vec![root];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().filter_map(|e| e.ok()) {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p.extension().map(|x| x == "jsonl").unwrap_or(false) {
                if let Ok(t) = e.metadata().and_then(|m| m.modified()) {
                    files.push((t, p));
                }
            }
        }
    }
    files.sort_by(|a, b| b.0.cmp(&a.0));
    let want = cwd.to_string_lossy().to_string();
    for (_, f) in files.into_iter().take(60) {
        let Ok(text) = std::fs::read_to_string(&f) else { continue };
        let first: serde_json::Value = text.lines().next().and_then(|l| serde_json::from_str(l).ok()).unwrap_or_default();
        if first["payload"]["cwd"].as_str() != Some(want.as_str()) {
            continue;
        }
        let msgs = text
            .lines()
            .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
            .filter(|v| v["type"] == "response_item" && v["payload"]["type"] == "message")
            .filter_map(|v| {
                let user = v["payload"]["role"].as_str()? == "user";
                let t: Vec<&str> = v["payload"]["content"].as_array()?.iter().filter_map(|c| c["text"].as_str()).collect();
                Some((user, t.join("\n")))
            })
            .collect();
        return Some(from_messages(msgs));
    }
    None
}

pub fn brief(agent: &str, cwd: &Path) -> Brief {
    match agent {
        "copilot" => copilot(cwd).unwrap_or_default(),
        "codex" => codex(cwd).unwrap_or_default(),
        "opencode" => Brief::default(),
        _ => {
            let b = insight::brief(cwd);
            Brief { first_ask: b.first_ask, recent_asks: b.recent_asks, last_words: b.last_words, todos: b.todos }
        }
    }
}

/// "2026-11-20 06:41 UTC" without a date crate.
fn stamp() -> String {
    let s = crate::store::now() as i64;
    let (days, rem) = (s.div_euclid(86_400), s.rem_euclid(86_400));
    // civil-from-days (Howard Hinnant)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02} UTC", rem / 3600, rem % 3600 / 60)
}

fn quote(t: &str) -> String {
    t.lines().map(|l| format!("> {l}")).collect::<Vec<_>>().join("\n")
}

/// Keep `.agentia/` out of commits and PRs: local ignore rule (shared by all worktrees of the repo).
fn exclude_from_git(cwd: &Path) {
    let Ok(p) = crate::git::git(cwd, &["rev-parse", "--git-path", "info/exclude"]) else { return };
    let p = PathBuf::from(p.trim());
    let p = if p.is_absolute() { p } else { cwd.join(p) };
    let cur = std::fs::read_to_string(&p).unwrap_or_default();
    if !cur.lines().any(|l| l.trim() == ".agentia/") {
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let sep = if cur.is_empty() || cur.ends_with('\n') { "" } else { "\n" };
        let _ = std::fs::write(&p, format!("{cur}{sep}# Agentia (notas de relevo entre agentes)\n.agentia/\n"));
    }
}

pub struct Handoff<'a> {
    pub title: &'a str,
    pub ask: &'a str, // what was asked when the task was created ("" = take it from the session log)
    pub from: &'a str,
    pub to: &'a str,
    pub out_of_usage: bool,
    pub branch: &'a str,
    pub changes: Option<crate::git::Changes>,
    pub terminal_tail: String,
}

/// Append this handoff to the task's HANDOFF.md (creating it) and return the first message for the new agent.
pub fn write(cwd: &Path, file: &str, h: &Handoff, b: &Brief) -> Result<String> {
    let path = cwd.join(file);
    std::fs::create_dir_all(path.parent().unwrap())?;
    exclude_from_git(cwd);
    let (from, to) = (agent_name(h.from), agent_name(h.to));
    let ask = if h.ask.trim().is_empty() { b.first_ask.as_str() } else { h.ask.trim() };

    let mut doc = std::fs::read_to_string(&path).unwrap_or_default();
    if doc.trim().is_empty() {
        doc = format!(
            "# Relevo · {title}\n\n\
             > Este archivo lo mantiene Agentia cuando una tarea pasa de un agente a otro. Está fuera de git: no entra en commits ni PRs.\n\
             > **Si eres el agente que continúa:** léelo completo, revisa `git status` / `git diff` y sigue desde donde se quedó; no rehagas lo que ya está hecho.\n\
             > Antes de terminar tu turno, agrega al final una sección `### Notas de <tu nombre>` con lo que hiciste y lo que falta.\n\n\
             ## Lo que se pidió\n\n{ask}\n\n## Relevos\n",
            title = h.title,
            ask = if ask.is_empty() { "_(no quedó registrado; revisa el historial de relevos y el código)_" } else { ask },
        );
    }
    let n = doc.matches("\n### Relevo ").count() + 1;
    let mut s = format!("\n### Relevo {n} · {from} → {to} · {}\n\n", stamp());
    s += &format!(
        "**Motivo:** {}\n",
        if h.out_of_usage { format!("{from} se quedó sin uso de su plan.") } else { "cambio manual de agente.".to_string() }
    );
    if !h.branch.is_empty() {
        let base = h.changes.as_ref().map(|c| format!(" (sale de `{}`)", c.base)).unwrap_or_default();
        s += &format!("**Rama:** `{}`{base}\n", h.branch);
    }
    if !b.recent_asks.is_empty() {
        s += "\n#### Últimas indicaciones del usuario\n\n";
        for a in &b.recent_asks {
            s += &format!("- {}\n", a.replace('\n', " "));
        }
    }
    if !b.todos.is_empty() {
        let done = b.todos.iter().filter(|t| t.status == "completed").count();
        s += &format!("\n#### Plan ({done} de {} hechos)\n\n", b.todos.len());
        for t in &b.todos {
            s += &match t.status.as_str() {
                "completed" => format!("- [x] {}\n", t.content),
                "in_progress" => format!("- [ ] {} ← **en curso cuando se cortó**\n", t.content),
                _ => format!("- [ ] {}\n", t.content),
            };
        }
    }
    if !b.last_words.is_empty() {
        s += &format!("\n#### Lo último que dijo {from}\n\n{}\n", quote(&b.last_words));
    } else if !h.terminal_tail.trim().is_empty() {
        s += &format!("\n#### Final de la terminal de {from}\n\n```text\n{}\n```\n", h.terminal_tail.trim_end());
    }
    match &h.changes {
        Some(c) if !c.files.is_empty() => {
            s += &format!("\n#### Archivos cambiados hasta ahora ({}, +{} −{})\n\n", c.files.len(), c.added, c.removed);
            for f in c.files.iter().take(60) {
                let what = match f.status.as_str() { "A" | "?" => "nuevo", "D" => "borrado", "R" => "renombrado", _ => "modificado" };
                s += &format!("- `{}` — {what}, +{} −{}\n", f.path, f.added, f.removed);
            }
            if c.files.len() > 60 {
                s += &format!("- … y {} más (ver `git status`)\n", c.files.len() - 60);
            }
        }
        Some(_) => s += "\n#### Archivos cambiados\n\nTodavía ninguno.\n",
        None => {}
    }
    s += &format!(
        "\n#### Qué sigue ({to})\n\n1. Revisa `git status` y `git diff` para ver el estado real del código.\n\
         2. Compara con el plan y lo último que dijo {from}; confirma qué falta.\n\
         3. Continúa desde ahí. Al terminar tu turno, agrega `### Notas de {to}` al final de este archivo.\n"
    );
    doc += &s;
    std::fs::write(&path, &doc)?;

    let mut prompt = format!(
        "Continúas la tarea «{}», que venía haciendo {from}{}. Todo su trabajo ya está en esta carpeta: no empieces de cero.\n\n\
         Lee primero el archivo {file}: ahí están lo que se pidió, el plan, lo último que dijo {from} y los archivos que cambió. \
         Luego revisa git status / git diff, confirma qué falta y continúa.\n\n\
         Antes de terminar tu turno, agrega al final de {file} una sección «### Notas de {to}» con lo que hiciste y lo que falta. \
         Contesta en el idioma del usuario.",
        h.title,
        if h.out_of_usage { " hasta quedarse sin uso de su plan" } else { "" },
    );
    if let Some(last) = b.recent_asks.last().or(Some(&ask.to_string()).filter(|a| !a.is_empty())) {
        prompt += &format!("\n\nLo último que pidió el usuario: {}", clip(&last.replace('\n', " "), 400));
    }
    Ok(prompt)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_and_appends_handoff() {
        let dir = std::env::temp_dir().join(format!("agentia-handoff-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        crate::git::git(&dir, &["init", "-q"]).unwrap();
        let b = Brief {
            first_ask: "Haz el login".into(),
            recent_asks: vec!["usa tailwind".into()],
            last_words: "Ya quedó el formulario, falta validar.".into(),
            todos: vec![Todo { content: "Formulario".into(), status: "completed".into() }, Todo { content: "Validar".into(), status: "in_progress".into() }],
        };
        let h = Handoff { title: "Login", ask: "", from: "claude", to: "copilot", out_of_usage: true, branch: "alex/login", changes: None, terminal_tail: String::new() };
        let p1 = write(&dir, FILE, &h, &b).unwrap();
        let h2 = Handoff { from: "copilot", to: "claude", out_of_usage: false, ..h };
        write(&dir, FILE, &h2, &Brief::default()).unwrap();
        let doc = std::fs::read_to_string(dir.join(FILE)).unwrap();
        println!("{doc}\n----\n{p1}");
        assert!(doc.contains("### Relevo 1 · Claude Code → Copilot CLI"));
        assert!(doc.contains("### Relevo 2 · Copilot CLI → Claude Code"));
        assert!(doc.contains("- [ ] Validar ← **en curso"));
        assert_eq!(doc.matches("## Lo que se pidió").count(), 1);
        let st = crate::git::git(&dir, &["status", "--porcelain"]).unwrap();
        assert!(st.trim().is_empty(), "HANDOFF.md must not show up in git: {st}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod real {
    #[test]
    fn copilot_session() {
        let cwd = dirs::home_dir().unwrap().join("orca/workspaces/practica-dawn/barra-envio-copilot");
        let b = super::brief("copilot", &cwd);
        println!("FIRST: {}\nRECENT: {:?}\nLAST: {}", super::clip(&b.first_ask, 150), b.recent_asks.iter().map(|a| super::clip(a, 80)).collect::<Vec<_>>(), super::clip(&b.last_words, 300));
    }
}
