//! First-run checks for the welcome screen: is git there, which agent CLIs are installed,
//! GitHub CLI (for PRs), and whether there's an Orca profile to import from.
use serde::Serialize;
use std::process::Command;

#[derive(Serialize, Clone)]
pub struct Tool {
    pub id: String,
    pub name: String,
    pub installed: bool,
    pub version: String,
    pub install_url: String,
}

#[derive(Serialize, Clone)]
pub struct EnvReport {
    pub os: String,
    pub git: Tool,
    pub gh: Tool,
    pub gh_logged_in: bool,
    pub agents: Vec<Tool>,
    pub orca_found: bool,
}

fn version_of(bin: &str) -> Option<String> {
    let path = crate::usage::which(bin)?;
    let mut cmd = if cfg!(windows) && path.extension().map(|e| e == "cmd" || e == "bat").unwrap_or(false) {
        let mut c = Command::new("cmd");
        c.arg("/C").arg(&path);
        c
    } else {
        Command::new(&path)
    };
    let out = cmd.arg("--version").output().ok()?;
    let text = String::from_utf8_lossy(if out.stdout.is_empty() { &out.stderr } else { &out.stdout }).to_string();
    // first token that looks like a version number, else just "instalado"
    let v = text
        .split_whitespace()
        .find(|t| t.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false))
        .unwrap_or("instalado")
        .trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '.')
        .trim_end_matches('.')
        .to_string();
    Some(v)
}

fn tool(id: &str, name: &str, bin: &str, url: &str) -> Tool {
    let v = version_of(bin);
    Tool { id: id.into(), name: name.into(), installed: v.is_some(), version: v.unwrap_or_default(), install_url: url.into() }
}

pub fn check() -> EnvReport {
    let gh = tool("gh", "GitHub CLI", "gh", "https://cli.github.com");
    let gh_logged_in = gh.installed
        && crate::usage::which("gh")
            .and_then(|p| Command::new(p).args(["auth", "status"]).output().ok())
            .map(|o| o.status.success())
            .unwrap_or(false);
    let orca_found = dirs::config_dir()
        .map(|d| d.join("orca/profiles/local-default/profile-state.db").exists())
        .unwrap_or(false);
    EnvReport {
        os: std::env::consts::OS.into(),
        git: tool("git", "git", "git", "https://git-scm.com/downloads"),
        gh,
        gh_logged_in,
        agents: vec![
            tool("claude", "Claude Code", "claude", "https://docs.anthropic.com/claude-code"),
            tool("codex", "Codex", "codex", "https://github.com/openai/codex"),
            tool("copilot", "Copilot CLI", "copilot", "https://github.com/github/copilot-cli"),
            tool("opencode", "OpenCode", "opencode", "https://opencode.ai"),
        ],
        orca_found,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn detects_tools() {
        let r = super::check();
        for t in std::iter::once(&r.git).chain(std::iter::once(&r.gh)).chain(r.agents.iter()) {
            println!("{:<12} {} {}", t.name, if t.installed { "✓" } else { "✗" }, t.version);
        }
        println!("gh logged in: {} · orca: {}", r.gh_logged_in, r.orca_found);
        assert!(r.git.installed);
    }
}
