//! The git commands that change a repository, while they run: what, where, how far (git's
//! `--progress`), so the window can show a progress window, send a notification when one ends,
//! and not close (nor close the tab) in the middle of one without asking. Stop is git's own
//! Ctrl+C. Kept here, not in the tab: a job goes on when its tab moves to another window (or
//! is closed), and this process lives until it ends.
//!
//! Every job is also written to `$XDG_RUNTIME_DIR/wgit/jobs/` (every 250 ms), so that another
//! wgit window with the same repository (a tab torn off to it) shows it, does not start a
//! second git there meanwhile, and can ask for Stop (a `.stop` file next to it: the process
//! that runs git sends the Ctrl+C).

use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Instant;

pub struct Job {
    pub id: u64,
    pub label: String,
    /// The repository (its folder name) and its folder.
    pub repo: String,
    pub root: std::path::PathBuf,
    pub started: Instant,
    /// The git command running now ("git push origin main").
    pub cmd: Mutex<String>,
    /// git's last progress line ("Writing objects:  45% (12/26), 1.20 MiB | 800 KiB/s").
    pub line: Mutex<String>,
    /// Its percent, when the line has one.
    pub percent: Mutex<Option<f32>>,
    /// Process (group) of the running git, 0 between commands.
    pub pid: AtomicI32,
    /// The running command only talks to a remote (fetch, push, clone, ls-remote): stopping it
    /// changes nothing here. Stopping anything else asks first.
    pub network: AtomicBool,
    /// Stop was asked (Ctrl+C sent, as in a terminal).
    pub stopping: AtomicBool,
    /// Its progress window was closed (the job goes on).
    pub hidden: AtomicBool,
    /// Its tab went to another window: that window shows it now (this one no more).
    pub moved: AtomicBool,
    /// When it started, in seconds since 1970 (for the other windows).
    pub started_unix: u64,
}

static JOBS: Mutex<Vec<Arc<Job>>> = Mutex::new(Vec::new());
static NEXT: AtomicU64 = AtomicU64::new(1);

thread_local! {
    static CURRENT: std::cell::RefCell<Option<Arc<Job>>> = const { std::cell::RefCell::new(None) };
}

fn jobs() -> std::sync::MutexGuard<'static, Vec<Arc<Job>>> {
    JOBS.lock().unwrap_or_else(|e| e.into_inner())
}

/// A job starts on this thread: the git commands it runs report to it.
pub fn begin(label: &str, root: &std::path::Path) -> Arc<Job> {
    let j = Arc::new(Job {
        id: NEXT.fetch_add(1, Relaxed),
        label: label.to_owned(),
        repo: root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| root.display().to_string()),
        root: root.to_path_buf(),
        started: Instant::now(),
        cmd: Mutex::new(String::new()),
        line: Mutex::new(String::new()),
        percent: Mutex::new(None),
        pid: AtomicI32::new(0),
        network: AtomicBool::new(false),
        stopping: AtomicBool::new(false),
        hidden: AtomicBool::new(false),
        moved: AtomicBool::new(false),
        started_unix: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs()),
    });
    jobs().push(j.clone());
    start_publisher();
    CURRENT.with(|c| *c.borrow_mut() = Some(j.clone()));
    j
}

/// The job on this thread is over.
pub fn end(j: &Arc<Job>) {
    jobs().retain(|x| x.id != j.id);
    CURRENT.with(|c| *c.borrow_mut() = None);
    let f = shared_file(std::process::id() as i32, j.id);
    let _ = std::fs::remove_file(f.with_extension("stop"));
    let _ = std::fs::remove_file(f);
}

/// The jobs this window shows (its own, those whose tab did not move away).
pub fn running() -> Vec<Arc<Job>> {
    jobs().iter().filter(|j| !j.moved.load(Relaxed)).cloned().collect()
}

/// Jobs running in this process at all (also those whose tab moved away).
pub fn any() -> bool {
    !jobs().is_empty()
}

/// The tab of `root` moved to another window: its jobs are shown there now.
pub fn moved(root: &std::path::Path) {
    for j in jobs().iter().filter(|j| j.root == root) {
        j.moved.store(true, Relaxed);
    }
}

/// A job as a window shows it: one of its own, or one of another wgit window (written there).
#[derive(Clone)]
pub struct View {
    /// Unique among all windows.
    pub key: String,
    pub label: String,
    pub repo: String,
    pub root: std::path::PathBuf,
    pub cmd: String,
    pub line: String,
    pub percent: Option<f32>,
    pub secs: u64,
    pub network: bool,
    pub stopping: bool,
    own: Option<Arc<Job>>,
    other: Option<Shared>,
}

impl View {
    /// git's Ctrl+C (in another window: asked of the process that runs it).
    pub fn stop(&self) {
        if let Some(j) = &self.own {
            j.stop();
        } else if let Some(o) = &self.other {
            let _ = std::fs::write(shared_file(o.pid, o.id).with_extension("stop"), b"");
        }
    }

    /// Its progress window was closed here.
    pub fn hidden(&self, others_hidden: &std::collections::HashSet<String>) -> bool {
        match &self.own {
            Some(j) => j.hidden.load(Relaxed),
            None => others_hidden.contains(&self.key),
        }
    }

    pub fn own(&self) -> Option<&Arc<Job>> {
        self.own.as_ref()
    }
}

fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// The jobs this window shows: its own, then those of other windows.
pub fn views() -> Vec<View> {
    let pid = std::process::id() as i32;
    let mut v: Vec<View> = running()
        .into_iter()
        .map(|j| View {
            key: format!("{pid}-{}", j.id),
            label: j.label.clone(),
            repo: j.repo.clone(),
            root: j.root.clone(),
            cmd: j.cmd(),
            line: j.line(),
            percent: j.percent(),
            secs: j.started.elapsed().as_secs(),
            network: j.network.load(Relaxed),
            stopping: j.stopping(),
            own: Some(j),
            other: None,
        })
        .collect();
    v.extend(others().into_iter().map(|o| View {
        key: format!("{}-{}", o.pid, o.id),
        label: o.label.clone(),
        repo: o.repo.clone(),
        root: o.root.clone(),
        cmd: o.cmd.clone(),
        line: o.line.clone(),
        percent: o.percent,
        secs: now_unix().saturating_sub(o.started),
        network: o.network,
        stopping: o.stopping,
        own: None,
        other: Some(o),
    }));
    v
}

/// A job (this window's or another's) runs in the repository at `root`.
pub fn busy_in(root: &std::path::Path) -> Option<View> {
    views().into_iter().find(|v| v.root == root)
}

// ---- shared with the other windows ----------------------------------------------------------

#[derive(serde::Serialize, serde::Deserialize, Clone)]
struct Shared {
    pid: i32,
    id: u64,
    label: String,
    repo: String,
    root: std::path::PathBuf,
    cmd: String,
    line: String,
    percent: Option<f32>,
    network: bool,
    stopping: bool,
    started: u64,
}

fn shared_dir() -> std::path::PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("wgit")
        .join("jobs")
}

fn shared_file(pid: i32, id: u64) -> std::path::PathBuf {
    shared_dir().join(format!("{pid}-{id}.json"))
}

/// Write this process's jobs for the other windows every 250 ms (and take the Stops they ask).
fn start_publisher() {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        let _ = std::thread::Builder::new().name("wgit-jobs".into()).spawn(|| {
            let pid = std::process::id() as i32;
            let _ = std::fs::create_dir_all(shared_dir());
            loop {
                let list: Vec<Arc<Job>> = jobs().clone();
                for j in list {
                    let f = shared_file(pid, j.id);
                    if f.with_extension("stop").exists() && !j.stopping() {
                        j.stop();
                    }
                    let sh = Shared {
                        pid,
                        id: j.id,
                        label: j.label.clone(),
                        repo: j.repo.clone(),
                        root: j.root.clone(),
                        cmd: j.cmd(),
                        line: j.line(),
                        percent: j.percent(),
                        network: j.network.load(Relaxed),
                        stopping: j.stopping(),
                        started: j.started_unix,
                    };
                    if let Ok(b) = serde_json::to_vec(&sh) {
                        let tmp = f.with_extension("tmp");
                        // still running? (it may have ended meanwhile: no file left behind)
                        if std::fs::write(&tmp, b).is_ok() {
                            if jobs().iter().any(|x| x.id == j.id) {
                                let _ = std::fs::rename(&tmp, &f);
                            } else {
                                let _ = std::fs::remove_file(&tmp);
                            }
                        }
                    }
                }
                std::thread::sleep(std::time::Duration::from_millis(250));
            }
        });
    });
}

/// The jobs of the other wgit windows (files of processes that are gone are removed).
fn others() -> Vec<Shared> {
    let me = std::process::id() as i32;
    let Ok(rd) = std::fs::read_dir(shared_dir()) else { return vec![] };
    let mut out = vec![];
    for e in rd.flatten() {
        let p = e.path();
        if p.extension().and_then(|x| x.to_str()) != Some("json") {
            continue;
        }
        let Ok(b) = std::fs::read(&p) else { continue };
        let Ok(sh) = serde_json::from_slice::<Shared>(&b) else { continue };
        if sh.pid == me {
            continue;
        }
        // SAFETY: signal 0 only asks whether the process is there
        if unsafe { libc::kill(sh.pid, 0) } != 0 {
            let _ = std::fs::remove_file(&p);
            let _ = std::fs::remove_file(p.with_extension("stop"));
            continue;
        }
        out.push(sh);
    }
    out
}

/// The job of this thread, if any (for git's command runner).
pub fn current() -> Option<Arc<Job>> {
    CURRENT.with(|c| c.borrow().clone())
}

impl Job {
    /// A git command starts (`pid`) or ended (0).
    pub fn command(&self, args: &[&str], pid: i32) {
        self.pid.store(pid, Relaxed);
        if pid == 0 {
            return;
        }
        let sub = args.iter().find(|a| !a.starts_with('-')).copied().unwrap_or("");
        self.network
            .store(matches!(sub, "fetch" | "push" | "clone" | "ls-remote"), Relaxed);
        *self.cmd.lock().unwrap_or_else(|e| e.into_inner()) = format!("git {}", args.join(" "));
        *self.line.lock().unwrap_or_else(|e| e.into_inner()) = String::new();
        *self.percent.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    /// A progress line from git's stderr.
    pub fn progress(&self, line: &str) {
        let line = line.trim();
        if line.is_empty() {
            return;
        }
        let pct = line.split_whitespace().find_map(|w| {
            w.strip_suffix('%')
                .and_then(|n| n.parse::<f32>().ok())
                .filter(|n| (0.0..=100.0).contains(n))
        });
        *self.line.lock().unwrap_or_else(|e| e.into_inner()) = line.to_owned();
        *self.percent.lock().unwrap_or_else(|e| e.into_inner()) = pct.map(|p| p / 100.0);
    }

    /// Stop it as Ctrl+C in a terminal does: SIGINT to the git running and what it runs
    /// (ssh…); git cleans up (lock files, half written packs) and ends. The job then ends too:
    /// the commands after it in the job are not run.
    pub fn stop(&self) {
        self.stopping.store(true, Relaxed);
        let pid = self.pid.load(Relaxed);
        if pid > 0 {
            // SAFETY: a signal to the process group of the git we started
            unsafe { libc::kill(-pid, libc::SIGINT) };
        }
    }

    pub fn stopping(&self) -> bool {
        self.stopping.load(Relaxed)
    }

    pub fn cmd(&self) -> String {
        self.cmd.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn line(&self) -> String {
        self.line.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn percent(&self) -> Option<f32> {
        *self.percent.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// git's progress output: lines end with `\r` while a phase counts up, `\n` when it is done.
/// Keeps the last state of each line (what a terminal would show) and calls `on_line` for
/// every update.
pub fn fold_progress(buf: &[u8], mut on_line: impl FnMut(&str)) -> String {
    let text = String::from_utf8_lossy(buf);
    let mut out = String::new();
    for line in text.split('\n') {
        let last = line.rsplit('\r').find(|s| !s.trim().is_empty()).unwrap_or("");
        for part in line.split('\r') {
            on_line(part);
        }
        out.push_str(last);
        out.push('\n');
    }
    out.truncate(out.trim_end_matches('\n').len());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_lines_fold_like_a_terminal() {
        let raw = b"Enumerating objects: 5, done.\nWriting objects:  50% (1/2)\rWriting objects: 100% (2/2), done.\nTo example\n";
        let mut seen = vec![];
        let out = fold_progress(raw, |l| seen.push(l.to_owned()));
        assert_eq!(out, "Enumerating objects: 5, done.\nWriting objects: 100% (2/2), done.\nTo example");
        assert!(seen.iter().any(|l| l.contains("50%")));
        let j = begin("t", std::path::Path::new("/tmp/x"));
        j.progress("Receiving objects:  45% (9/20), 1.00 MiB | 2.00 MiB/s");
        assert_eq!(j.percent(), Some(0.45));
        end(&j);
        assert!(busy_in(std::path::Path::new("/tmp/x")).is_none());
    }
}

/// Say how a job ended, in a desktop notification (also seen when the window is not in front).
pub fn notify_end(label: &str, repo: &str, result: &Result<String, String>, stopped: bool) {
    let (summary, body, failed) = match result {
        Ok(_) => (tr!("notice.done", what = label), tr!("note.in_repo", repo = repo), false),
        Err(_) if stopped => (tr!("note.stopped", what = label), tr!("note.in_repo", repo = repo), false),
        Err(e) if e.contains("CONFLICT") => {
            (tr!("note.conflicts", what = label), tr!("note.in_repo", repo = repo), true)
        }
        Err(e) => {
            let first: Vec<&str> = e.lines().filter(|l| !l.trim().is_empty()).take(3).collect();
            (
                tr!("note.failed", what = label),
                format!("{}\n{}", tr!("note.in_repo", repo = repo), first.join("\n")),
                true,
            )
        }
    };
    w11ui::notify::send(w11ui::notify::Note {
        app: "WGit".into(),
        app_id: crate::APP_ID.into(),
        summary,
        body,
        failed,
        action: None,
    });
}
