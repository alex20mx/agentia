//! Agentia — run many coding agents (Claude Code, Codex, Copilot, OpenCode) in parallel,
//! one git worktree per task. No API keys: it only launches the official CLIs, which use
//! the logins you already have.
mod env;
mod git;
mod handoff;
mod insight;
mod pty;
mod store;
mod usage;

use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Manager, State};

struct App {
    state: Mutex<store::State>,
    ptys: pty::Ptys,
    sleep_after: Arc<Mutex<u64>>,
}

type Res<T> = Result<T, String>;
fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

#[derive(Serialize)]
struct TaskView {
    path: String,
    branch: String,
    is_main: bool,
    title: String,
    agent: String,
    model: String,
    column: String,
    status: String, // working | waiting | done | asleep | exited | idle
    term_title: String,
    created_at: u64,
    last_activity: u64,
    session: Option<insight::SessionLine>,
    cwd: String, // where the agent/terminal/files live (worktree, or the project folder for folder tasks)
    handoff: String, // its .agentia/HANDOFF*.md when it passed between agents, else 
}

#[derive(Serialize)]
struct ProjectView {
    id: String,
    name: String,
    path: String,
    collapsed: bool,
    error: String,
    icon: String,
    kind: String, // "git" | "folder" (not a repository: tasks run in the folder itself, no branches)
    setup: String, // command that prepares a new task (dependencies…), run in its own terminal tab
    tasks: Vec<TaskView>,
}

#[derive(Serialize)]
struct Snapshot {
    projects: Vec<ProjectView>,
    settings: store::Settings,
}

const FOLDER_TASK: &str = "#tarea/";

fn is_git(path: &Path) -> bool {
    git::git(path, &["rev-parse", "--git-dir"]).is_ok()
}

fn status_of(statuses: &std::collections::HashMap<String, (pty::Status, String)>, id: &str) -> (String, String) {
    statuses
        .get(id)
        .map(|(s, t)| (serde_json::to_value(s).unwrap().as_str().unwrap_or("idle").to_string(), t.clone()))
        .unwrap_or_else(|| ("idle".into(), String::new()))
}

fn snapshot(app: &App) -> Snapshot {
    let st = app.state.lock().unwrap().clone();
    let statuses = app.ptys.statuses();
    let projects = st
        .projects
        .iter()
        .map(|p| {
            let folder = Path::new(&p.path);
            let git_repo = is_git(folder);
            let (wts, mut error) = match git::list_worktrees(folder) {
                Ok(w) => (w, String::new()),
                Err(e) => (vec![], e.to_string()),
            };
            let mut tasks: Vec<TaskView> = wts
                .into_iter()
                .map(|w| {
                    let meta = st.tasks.get(&w.path).cloned().unwrap_or_default();
                    let session = insight::session_line(Path::new(&w.path));
                    let handoff = if Path::new(&w.path).join(handoff::FILE).exists() { handoff::FILE.to_string() } else { String::new() };
                    let (status, term_title) = status_of(&statuses, &w.path);
                    TaskView {
                        title: if meta.title.is_empty() { w.branch.rsplit('/').next().unwrap_or(&w.branch).to_string() } else { meta.title },
                        cwd: w.path.clone(),
                        path: w.path,
                        branch: w.branch,
                        is_main: w.is_main,
                        agent: meta.agent,
                        model: meta.model,
                        column: if meta.column.is_empty() { "trabajando".into() } else { meta.column },
                        status,
                        term_title,
                        created_at: meta.created_at,
                        last_activity: meta.last_activity,
                        handoff,
                        session,
                    }
                })
                .collect();
            if !git_repo && folder.is_dir() {
                // Plain folder: the folder itself + its tasks (agents working directly in it)
                error.clear();
                let (status, term_title) = status_of(&statuses, &p.path);
                let main_meta = st.tasks.get(&p.path).cloned().unwrap_or_default();
                tasks.push(TaskView {
                    title: p.name.clone(), path: p.path.clone(), cwd: p.path.clone(), branch: String::new(), is_main: true,
                    agent: main_meta.agent, model: main_meta.model, column: String::new(), status, term_title,
                    created_at: 0, last_activity: main_meta.last_activity, session: insight::session_line(folder),
                    handoff: if folder.join(handoff::FILE).exists() { handoff::FILE.into() } else { String::new() },
                });
                let prefix = format!("{}{}", p.path, FOLDER_TASK);
                for (key, meta) in st.tasks.iter().filter(|(k, _)| k.starts_with(&prefix)) {
                    let (status, term_title) = status_of(&statuses, key);
                    let cwd = if meta.cwd.is_empty() { p.path.clone() } else { meta.cwd.clone() };
                    let handoff = Some(handoff::file_for(key)).filter(|f| Path::new(&cwd).join(f).exists()).unwrap_or_default();
                    tasks.push(TaskView {
                        title: meta.title.clone(), path: key.clone(), session: insight::session_line(Path::new(&cwd)), cwd,
                        branch: String::new(), is_main: false, agent: meta.agent.clone(), model: meta.model.clone(),
                        column: if meta.column.is_empty() { "trabajando".into() } else { meta.column.clone() },
                        status, term_title, created_at: meta.created_at, last_activity: meta.last_activity,
                        handoff,
                    });
                }
            } else if !folder.exists() {
                error = "La carpeta ya no existe".into();
            }
            let kind = if git_repo { "git" } else { "folder" }.to_string();
            let icon = insight::project_icon(Path::new(&p.path));
            let setup = p.setup.clone().unwrap_or_else(|| if git_repo { git::guess_setup(folder) } else { String::new() });
            ProjectView { id: p.id.clone(), name: p.name.clone(), path: p.path.clone(), collapsed: p.collapsed, error, icon, kind, setup, tasks }
        })
        .collect();
    Snapshot { projects, settings: st.settings }
}

#[tauri::command]
fn get_snapshot(app: State<App>) -> Snapshot {
    snapshot(&app)
}

#[tauri::command]
fn import_orca(app: State<App>) -> Res<usize> {
    let mut st = app.state.lock().unwrap();
    let n = store::import_from_orca(&mut st).map_err(err)?;
    store::save(&st).map_err(err)?;
    Ok(n)
}

#[tauri::command]
fn add_project(app: State<App>, path: String) -> Res<()> {
    let p = PathBuf::from(&path);
    if !p.is_dir() {
        return Err("Esa carpeta no existe".into());
    }
    let mut st = app.state.lock().unwrap();
    if !st.projects.iter().any(|x| x.path == path) {
        let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or(path.clone());
        st.projects.push(store::Project { id: path.clone(), name, path, collapsed: false, setup: None });
        store::save(&st).map_err(err)?;
    }
    Ok(())
}

#[tauri::command]
fn set_collapsed(app: State<App>, id: String, collapsed: bool) -> Res<()> {
    let mut st = app.state.lock().unwrap();
    if let Some(p) = st.projects.iter_mut().find(|p| p.id == id) {
        p.collapsed = collapsed;
    }
    store::save(&st).map_err(err)
}

#[derive(serde::Deserialize)]
struct NewTask {
    project_id: String,
    title: String,
    agent: String,
    model: String,
    prompt: String,
    base: String,
    copy_env: bool,
    start: bool,
}

#[derive(Serialize)]
struct Created {
    path: String,
    branch: String,
    copied: Vec<String>,
    folder: bool, // created in a plain folder (no branch of its own)
}

#[tauri::command]
fn preview_task(app: State<App>, project_id: String, title: String) -> Res<Created> {
    let st = app.state.lock().unwrap();
    let p = st.projects.iter().find(|p| p.id == project_id).ok_or("Proyecto no encontrado")?;
    let slug = git::slug(&title);
    if !is_git(Path::new(&p.path)) {
        return Ok(Created { path: p.path.clone(), branch: String::new(), copied: vec![], folder: true });
    }
    let branch = format!("{}/{}", st.settings.branch_prefix, slug);
    let path = Path::new(&st.settings.workspace_dir).join(&p.name).join(&slug);
    Ok(Created { path: path.to_string_lossy().into(), branch, copied: vec![], folder: false })
}

#[tauri::command]
fn default_base(app: State<App>, project_id: String) -> Res<String> {
    let st = app.state.lock().unwrap();
    let p = st.projects.iter().find(|p| p.id == project_id).ok_or("Proyecto no encontrado")?;
    if !is_git(Path::new(&p.path)) {
        return Ok(String::new());
    }
    Ok(git::default_base(Path::new(&p.path)))
}

#[tauri::command]
fn create_task(handle: AppHandle, app: State<App>, task: NewTask) -> Res<Created> {
    // Plain folder (not a repo): the task runs right in the folder, no worktree/branch
    let folder_path = {
        let st = app.state.lock().unwrap();
        let p = st.projects.iter().find(|p| p.id == task.project_id).ok_or("Proyecto no encontrado")?;
        if is_git(Path::new(&p.path)) { None } else { Some(p.path.clone()) }
    };
    if let Some(folder) = folder_path {
        let key = format!("{folder}{FOLDER_TASK}{}", git::slug(&task.title));
        {
            let mut st = app.state.lock().unwrap();
            if st.tasks.contains_key(&key) {
                return Err("Ya hay una tarea con ese nombre en esta carpeta".into());
            }
            st.tasks.insert(key.clone(), store::TaskMeta {
                title: task.title.clone(), agent: task.agent.clone(), model: task.model.clone(),
                column: if task.start { "trabajando".into() } else { "por-hacer".into() },
                created_at: store::now(), last_activity: store::now(), cwd: folder.clone(), prompt: task.prompt.clone(),
            });
            store::save(&st).map_err(err)?;
        }
        if task.start {
            app.ptys.spawn(&handle, &key, &folder, &task.agent, &task.prompt, &task.model, false).map_err(err)?;
        }
        return Ok(Created { path: key, branch: String::new(), copied: vec![], folder: true });
    }
    let (repo, path, branch, copied) = {
        let st = app.state.lock().unwrap();
        let p = st.projects.iter().find(|p| p.id == task.project_id).ok_or("Proyecto no encontrado")?;
        let slug = git::slug(&task.title);
        let branch = format!("{}/{}", st.settings.branch_prefix, slug);
        let path = Path::new(&st.settings.workspace_dir).join(&p.name).join(&slug);
        if path.exists() {
            return Err(format!("Ya existe una tarea en {}", path.display()));
        }
        let repo = PathBuf::from(&p.path);
        let base = if task.base.is_empty() { git::default_base(&repo) } else { task.base.clone() };
        git::create_worktree(&repo, &path, &branch, &base).map_err(err)?;
        let copied = if task.copy_env { git::copy_includes(&repo, &path) } else { vec![] };
        (repo, path, branch, copied)
    };
    let _ = repo;
    let key = path.to_string_lossy().to_string();
    {
        let mut st = app.state.lock().unwrap();
        st.tasks.insert(
            key.clone(),
            store::TaskMeta {
                title: task.title.clone(),
                agent: task.agent.clone(),
                model: task.model.clone(),
                column: if task.start { "trabajando".into() } else { "por-hacer".into() },
                created_at: store::now(),
                last_activity: store::now(),
                cwd: String::new(),
                prompt: task.prompt.clone(),
            },
        );
        store::save(&st).map_err(err)?;
    }
    if task.start {
        app.ptys.spawn(&handle, &key, &key, &task.agent, &task.prompt, &task.model, false).map_err(err)?;
    }
    Ok(Created { path: key, branch, copied, folder: false })
}

/// Open a task's terminal: running → nothing to do; asleep or not started → start/resume its agent.
#[tauri::command]
fn open_task(handle: AppHandle, app: State<App>, path: String, fresh: bool, start: bool) -> Res<String> {
    if app.ptys.is_running(&path) {
        return Ok(app.ptys.scrollback(&path));
    }
    if !start {
        return Ok(String::new()); // e.g. a project's main checkout: don't launch an agent by itself
    }
    let meta = app.state.lock().unwrap().tasks.get(&path).cloned().unwrap_or_default();
    let agent = app.ptys.asleep_agent(&path).unwrap_or(if meta.agent.is_empty() { "claude".into() } else { meta.agent.clone() });
    let cwd = if !meta.cwd.is_empty() { meta.cwd.clone() } else { path.split(FOLDER_TASK).next().unwrap_or(&path).to_string() };
    app.ptys.spawn(&handle, &path, &cwd, &agent, "", &meta.model, !fresh).map_err(err)?;
    {
        let mut st = app.state.lock().unwrap();
        let e = st.tasks.entry(path.clone()).or_default();
        e.agent = agent;
        e.last_activity = store::now();
        let _ = store::save(&st);
    }
    Ok(String::new())
}

/// The agent of a task ran out of usage (or you just want another one): stop it and let `to` carry on in the
/// same folder/branch. The brief goes to `.agentia/HANDOFF.md` (out of git, grows with every handoff).
#[tauri::command]
fn handoff_task(handle: AppHandle, app: State<App>, path: String, to: String) -> Res<()> {
    let meta = app.state.lock().unwrap().tasks.get(&path).cloned().unwrap_or_default();
    let from = if meta.agent.is_empty() { "claude".to_string() } else { meta.agent.clone() };
    if from == to {
        return Err("Ese ya es el agente de la tarea".into());
    }
    let cwd = if !meta.cwd.is_empty() { meta.cwd.clone() } else { path.split(FOLDER_TASK).next().unwrap_or(&path).to_string() };
    let dir = Path::new(&cwd);
    let out_of_usage = app.ptys.statuses().get(&path).map(|(s, _)| *s == pty::Status::Limited).unwrap_or(false);
    let brief = handoff::brief(&from, dir);
    let git_repo = is_git(dir);
    let h = handoff::Handoff {
        title: &meta.title,
        ask: &meta.prompt,
        from: &from,
        to: &to,
        out_of_usage,
        branch: &if git_repo { git::git(dir, &["rev-parse", "--abbrev-ref", "HEAD"]).map(|b| b.trim().to_string()).unwrap_or_default() } else { String::new() },
        changes: if git_repo { git::changes(dir).ok() } else { None },
        terminal_tail: if brief.last_words.is_empty() { app.ptys.tail_text(&path, 2500) } else { String::new() },
    };
    let file = handoff::file_for(&path);
    let prompt = handoff::write(dir, &file, &h, &brief).map_err(|e| format!("No pude escribir {file}: {e}"))?;
    app.ptys.replace(&path);
    app.ptys.spawn(&handle, &path, &cwd, &to, &prompt, &meta.model, false).map_err(err)?;
    let mut st = app.state.lock().unwrap();
    let e = st.tasks.entry(path.clone()).or_default();
    e.agent = to;
    e.last_activity = store::now();
    store::save(&st).map_err(err)
}

#[tauri::command]
fn write_file(path: String, file: String, text: String) -> Res<()> {
    git::write_file(Path::new(&path), &file, &text).map_err(err)
}

#[tauri::command]
async fn list_issues(app: State<'_, App>, project_id: String) -> Res<Vec<git::Issue>> {
    let repo = app.state.lock().unwrap().projects.iter().find(|p| p.id == project_id).map(|p| p.path.clone()).ok_or("Proyecto no encontrado")?;
    tauri::async_runtime::spawn_blocking(move || git::issues(Path::new(&repo))).await.map_err(err)?.map_err(err)
}

#[tauri::command]
fn set_project_setup(app: State<App>, id: String, setup: String) -> Res<()> {
    let mut st = app.state.lock().unwrap();
    let p = st.projects.iter_mut().find(|p| p.id == id).ok_or("Proyecto no encontrado")?;
    p.setup = Some(setup.trim().to_string());
    store::save(&st).map_err(err)
}

/// See your app while the agent works on it: a separate, plain browser window (no access to Agentia's
/// commands) on the dev server URL the task's terminal printed.
/// (async: creating a window from a sync command deadlocks on Windows)
#[tauri::command]
async fn open_preview(handle: AppHandle, url: String) -> Res<()> {
    let u: tauri::Url = url.parse().map_err(err)?;
    if u.scheme() != "http" && u.scheme() != "https" {
        return Err("Solo direcciones http(s)".into());
    }
    let label = format!("preview-{}", u.port_or_known_default().unwrap_or(0));
    if let Some(w) = handle.get_webview_window(&label) {
        let _ = w.navigate(u);
        let _ = w.set_focus();
        return Ok(());
    }
    tauri::WebviewWindowBuilder::new(&handle, label, tauri::WebviewUrl::External(u))
        .title(format!("Vista previa · {url}"))
        .inner_size(1200.0, 800.0)
        .build()
        .map_err(err)?;
    Ok(())
}

#[tauri::command]
fn pty_write(app: State<App>, id: String, data: String) -> Res<()> {
    app.ptys.write(&id, &data).map_err(err)
}

#[tauri::command]
fn pty_resize(app: State<App>, id: String, cols: u16, rows: u16) -> Res<()> {
    app.ptys.resize(&id, cols, rows).map_err(err)
}

#[tauri::command]
fn sleep_task(app: State<App>, path: String) {
    app.ptys.sleep(&path);
}

#[tauri::command]
fn stop_task(app: State<App>, path: String) {
    app.ptys.kill(&path);
}

#[tauri::command]
fn task_changes(path: String) -> Res<git::Changes> {
    git::changes(Path::new(&path)).map_err(err)
}

#[tauri::command]
fn set_column(app: State<App>, path: String, column: String) -> Res<()> {
    let mut st = app.state.lock().unwrap();
    st.tasks.entry(path).or_default().column = column;
    store::save(&st).map_err(err)
}

/// Remove a task: stop its agent, `git worktree remove`, optionally delete its branch.
#[tauri::command]
fn delete_task(app: State<App>, project_id: String, path: String, delete_branch: bool) -> Res<()> {
    app.ptys.kill(&path);
    if path.contains(FOLDER_TASK) {
        // folder task: nothing on disk belongs to it, just forget it
        let mut st = app.state.lock().unwrap();
        st.tasks.remove(&path);
        return store::save(&st).map_err(err);
    }
    let repo = {
        let st = app.state.lock().unwrap();
        PathBuf::from(&st.projects.iter().find(|p| p.id == project_id).ok_or("Proyecto no encontrado")?.path)
    };
    let branch = git::git(Path::new(&path), &["rev-parse", "--abbrev-ref", "HEAD"]).map(|s| s.trim().to_string()).unwrap_or_default();
    git::git(&repo, &["worktree", "remove", "--", &path]).map_err(err)?;
    if delete_branch && !branch.is_empty() && branch != "HEAD" {
        let _ = git::git(&repo, &["branch", "-D", "--", &branch]);
    }
    let mut st = app.state.lock().unwrap();
    st.tasks.remove(&path);
    store::save(&st).map_err(err)
}

/// Turn a plain folder into a git repository (only when the user asks), so its tasks get their own branches.
#[tauri::command]
fn init_git(app: State<App>, project_id: String) -> Res<()> {
    let path = {
        let st = app.state.lock().unwrap();
        PathBuf::from(&st.projects.iter().find(|p| p.id == project_id).ok_or("Proyecto no encontrado")?.path)
    };
    if is_git(&path) {
        return Ok(());
    }
    git::git(&path, &["init", "-b", "main"]).map_err(err)?;
    git::git(&path, &["add", "-A"]).map_err(err)?;
    git::git(&path, &["commit", "-m", "Inicial (Agentia)"])
        .map_err(|e| format!("Se creó el repositorio pero no el primer commit: {e}. Configura git con `git config --global user.name` y `user.email`."))?;
    Ok(())
}

#[tauri::command]
async fn env_check() -> env::EnvReport {
    tauri::async_runtime::spawn_blocking(env::check).await.expect("env check")
}

#[tauri::command]
fn save_settings(app: State<App>, settings: store::Settings) -> Res<()> {
    *app.sleep_after.lock().unwrap() = settings.sleep_after_min;
    let mut st = app.state.lock().unwrap();
    st.settings = settings;
    store::save(&st).map_err(err)
}


#[tauri::command]
fn open_terminal(handle: AppHandle, app: State<App>, id: String, cwd: String, command: String) -> Res<String> {
    if app.ptys.is_running(&id) {
        return Ok(app.ptys.scrollback(&id));
    }
    app.ptys.spawn_shell(&handle, &id, &cwd, &command).map_err(err)?;
    Ok(String::new())
}

/// `npm run …` scripts of the task (package.json), for the "run" tab menu.
#[tauri::command]
fn task_scripts(path: String) -> Vec<String> {
    let Ok(t) = std::fs::read_to_string(Path::new(&path).join("package.json")) else { return vec![] };
    let v: serde_json::Value = serde_json::from_str(&t).unwrap_or_default();
    let pm = if Path::new(&path).join("pnpm-lock.yaml").exists() { "pnpm" }
        else if Path::new(&path).join("bun.lockb").exists() || Path::new(&path).join("bun.lock").exists() { "bun" }
        else if Path::new(&path).join("yarn.lock").exists() { "yarn" } else { "npm" };
    v["scripts"].as_object().map(|o| o.keys().map(|k| format!("{pm} run {k}")).collect()).unwrap_or_default()
}

#[tauri::command]
fn list_files(path: String) -> Res<Vec<String>> {
    git::list_files(Path::new(&path)).map_err(err)
}

#[tauri::command]
fn read_file(path: String, file: String) -> Res<git::FileContent> {
    git::read_file(Path::new(&path), &file).map_err(err)
}

#[tauri::command]
fn file_diff(path: String, file: String) -> Res<String> {
    git::file_diff(Path::new(&path), &file).map_err(err)
}

#[tauri::command]
fn commit_all(path: String, message: String) -> Res<String> {
    git::commit_all(Path::new(&path), &message).map_err(err)
}

#[tauri::command]
fn discard_file(path: String, file: String) -> Res<()> {
    git::discard_file(Path::new(&path), &file).map_err(err)
}

#[tauri::command]
fn uncommitted(path: String) -> usize {
    git::uncommitted(Path::new(&path))
}

#[tauri::command]
async fn push(path: String) -> Res<String> {
    tauri::async_runtime::spawn_blocking(move || git::push(Path::new(&path)).map_err(err)).await.map_err(err)?
}

#[tauri::command]
async fn pr_info(path: String) -> Option<git::PrInfo> {
    tauri::async_runtime::spawn_blocking(move || git::pr_info(Path::new(&path))).await.ok().flatten()
}

#[tauri::command]
async fn create_pr(path: String, title: String, body: String, draft: bool) -> Res<git::PrInfo> {
    tauri::async_runtime::spawn_blocking(move || git::create_pr(Path::new(&path), &title, &body, draft).map_err(err)).await.map_err(err)?
}

#[tauri::command]
fn task_insight(path: String) -> insight::Insight {
    insight::read(Path::new(&path))
}

#[tauri::command]
async fn plan_usage() -> Vec<usage::ProviderUsage> {
    tauri::async_runtime::spawn_blocking(usage::all).await.unwrap_or_default()
}

#[tauri::command]
fn open_in_editor(app: State<App>, path: String) -> Res<()> {
    let editor = app.state.lock().unwrap().settings.editor.clone();
    let bin = usage::which(&editor).unwrap_or_else(|| PathBuf::from(&editor));
    let mut cmd = if cfg!(windows) {
        // editors install as .cmd shims on Windows (code.cmd, cursor.cmd…): run them through cmd
        let mut c = std::process::Command::new("cmd");
        c.arg("/C").arg(&bin);
        c
    } else if cfg!(target_os = "macos") && usage::which(&editor).is_none() {
        // macOS: fall back to the app bundle ("Visual Studio Code", "Zed"…) via `open -a`
        let mut c = std::process::Command::new("open");
        c.args(["-a", &editor]);
        c
    } else {
        std::process::Command::new(bin)
    };
    cmd.arg(&path).spawn().map(|_| ()).map_err(|_| format!("No encontré el editor \"{editor}\". Cámbialo en Ajustes."))
}

#[tauri::command]
fn rename_task(app: State<App>, path: String, title: String) -> Res<()> {
    let mut st = app.state.lock().unwrap();
    st.tasks.entry(path).or_default().title = title;
    store::save(&st).map_err(err)
}

#[tauri::command]
fn remove_project(app: State<App>, id: String) -> Res<()> {
    let mut st = app.state.lock().unwrap();
    st.projects.retain(|p| p.id != id);
    store::save(&st).map_err(err)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Linux: WebKit's DMA-BUF renderer keeps ~50 MB of extra GPU buffers around (measured 345 → 295 MB);
    // the shared-memory path is plenty for a UI like this. Respect the variable if the user set it.
    #[cfg(target_os = "linux")]
    if std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none() {
        // SAFETY: first thing in main, before any other thread exists
        unsafe { std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1") };
    }
    let mut st = store::load();
    if !st.imported_from_orca && st.projects.is_empty() {
        let _ = store::import_from_orca(&mut st); // first launch: bring your Orca projects
        let _ = store::save(&st);
    }
    let sleep_after = Arc::new(Mutex::new(st.settings.sleep_after_min));
    let ptys = pty::Ptys::default();
    // Agents that were open last time come back as "asleep": one click resumes their conversation
    for id in std::mem::take(&mut st.running) {
        let agent = st.tasks.get(&id).map(|t| t.agent.clone()).filter(|a| !a.is_empty()).unwrap_or_else(|| "claude".into());
        ptys.mark_asleep(&id, &agent);
    }
    let app = App { state: Mutex::new(st), ptys: ptys.clone(), sleep_after: sleep_after.clone() };
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_dialog::init())
        .manage(app)
        .setup(move |a| {
            ptys.start_ticker(a.handle().clone(), sleep_after.clone());
            #[cfg(target_os = "linux")]
            if let Some(w) = a.get_webview_window("main") {
                // One local page, no browsing: no back/forward page cache, smallest memory caches, no WebGL/audio/media.
                let _ = w.with_webview(|wv| {
                    use webkit2gtk::{CacheModel, SettingsExt, WebContextExt, WebViewExt};
                    let v = wv.inner();
                    if let Some(ctx) = v.context() {
                        ctx.set_cache_model(CacheModel::DocumentViewer);
                    }
                    if let Some(s) = WebViewExt::settings(&v) {
                        s.set_enable_page_cache(false);
                        s.set_enable_webgl(false);
                        s.set_enable_webaudio(false);
                        s.set_enable_media(false);
                    }
                });
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_snapshot,
            import_orca,
            add_project,
            set_collapsed,
            preview_task,
            default_base,
            create_task,
            open_task,
            pty_write,
            pty_resize,
            sleep_task,
            stop_task,
            task_changes,
            set_column,
            delete_task,
            save_settings,
            open_terminal,
            task_scripts,
            file_diff,
            commit_all,
            discard_file,
            uncommitted,
            push,
            pr_info,
            create_pr,
            task_insight,
            plan_usage,
            open_in_editor,
            rename_task,
            remove_project,
            list_files,
            read_file,
            init_git,
            env_check,
            handoff_task,
            write_file,
            list_issues,
            set_project_setup,
            open_preview
        ])
        .build(tauri::generate_context!())
        .expect("no se pudo iniciar Agentia")
        .run(|handle, event| {
            if let tauri::RunEvent::ExitRequested { .. } = event {
                // Remember which agents were open, then stop them cleanly (their conversations are saved)
                let app = handle.state::<App>();
                let mut ids: Vec<String> = app.ptys.running_agents().into_iter().map(|(id, _)| id).collect();
                ids.extend(app.ptys.statuses().into_iter().filter(|(_, (s, _))| *s == pty::Status::Asleep).map(|(id, _)| id));
                ids.sort();
                ids.dedup();
                let mut st = app.state.lock().unwrap();
                st.running = ids;
                let _ = store::save(&st);
                drop(st);
                app.ptys.kill_all();
            }
        });
}
