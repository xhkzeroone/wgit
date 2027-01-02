//! The git commands that change a repository, while they run: what, where, how far (git's
//! `--progress`), so the window can show a progress window, send a notification when one ends,
//! and not close (nor close the tab, nor let it move away) in the middle of one. Stop is git's
//! own Ctrl+C. Kept here, not in the tab: a
//! job goes on when its tab is closed, and the window still waits for it.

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
    });
    jobs().push(j.clone());
    CURRENT.with(|c| *c.borrow_mut() = Some(j.clone()));
    j
}

/// The job on this thread is over.
pub fn end(j: &Arc<Job>) {
    jobs().retain(|x| x.id != j.id);
    CURRENT.with(|c| *c.borrow_mut() = None);
}

pub fn running() -> Vec<Arc<Job>> {
    jobs().clone()
}

pub fn any() -> bool {
    !jobs().is_empty()
}

/// A job runs in the repository at `root`.
pub fn busy_in(root: &std::path::Path) -> Option<Arc<Job>> {
    jobs().iter().find(|j| j.root == root).cloned()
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
