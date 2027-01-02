//! Git through the `git` command line: running commands and parsing their output.
//! Everything here blocks: call it from a worker thread, never from the UI thread.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

/// Field and record separators used in `--format` strings.
const FS: char = '\x1f';
const RS: char = '\x1e';

/// One finished git command, for the console.
#[derive(Clone, Debug)]
pub struct Ran {
    pub cmd: String,
    pub ok: bool,
    pub output: String,
    pub at: std::time::SystemTime,
}

pub struct Output {
    pub ok: bool,
    pub stdout: String,
    pub stderr: String,
}

fn askpass() -> Option<&'static str> {
    static P: OnceLock<Option<&'static str>> = OnceLock::new();
    *P.get_or_init(|| {
        [
            "/usr/bin/ksshaskpass",
            "/usr/lib/ssh/ksshaskpass",
            "/usr/bin/ssh-askpass",
        ]
        .into_iter()
        .find(|p| Path::new(p).exists())
    })
}

fn command(dir: &Path, args: &[&str]) -> Command {
    let mut c = Command::new("git");
    // no pager, no colors, no editor, no prompt on a terminal we don't have
    c.arg("-c")
        .arg("color.ui=false")
        .arg("-c")
        .arg("core.quotepath=false")
        .args(args)
        .current_dir(dir);
    c.env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_PAGER", "cat")
        .env("GIT_EDITOR", "true")
        .env("LC_ALL", "C.UTF-8")
        .env("GIT_OPTIONAL_LOCKS", "0");
    if let Some(p) = askpass() {
        // passwords and passphrases in a KDE dialog
        if std::env::var_os("SSH_ASKPASS").is_none() {
            c.env("SSH_ASKPASS", p);
        }
        c.env("SSH_ASKPASS_REQUIRE", "prefer");
        if std::env::var_os("GIT_ASKPASS").is_none() {
            c.env("GIT_ASKPASS", p);
        }
    }
    c.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    c
}

/// Wait for a git of a job, reading its stderr as it comes: every progress line goes to the
/// job; what is kept of stderr is what a terminal would show at the end.
fn wait_reporting(mut child: std::process::Child, args: &[&str], j: &crate::jobs::Job) -> Output {
    use std::io::Read;
    j.command(args, child.id() as i32);
    let out = child.stdout.take().map(|mut o| {
        std::thread::spawn(move || {
            let mut b = vec![];
            let _ = o.read_to_end(&mut b);
            b
        })
    });
    let mut raw = vec![];
    if let Some(mut e) = child.stderr.take() {
        let mut buf = [0u8; 4096];
        let mut pending = vec![];
        loop {
            match e.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    raw.extend_from_slice(&buf[..n]);
                    pending.extend_from_slice(&buf[..n]);
                    // the updates end with \r (a phase counting up) or \n
                    while let Some(at) = pending.iter().position(|&b| b == b'\r' || b == b'\n') {
                        j.progress(&String::from_utf8_lossy(&pending[..at]));
                        pending.drain(..=at);
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
    }
    let status = child.wait();
    j.command(args, 0);
    let stdout = out.and_then(|h| h.join().ok()).unwrap_or_default();
    Output {
        ok: status.is_ok_and(|s| s.success()),
        stdout: String::from_utf8_lossy(&stdout).into_owned(),
        stderr: crate::jobs::fold_progress(&raw, |_| {}),
    }
}

/// Run git in `dir`, optionally feeding `input` on stdin.
pub fn run(dir: &Path, args: &[&str], input: Option<&[u8]>) -> Output {
    run_env(dir, args, input, &[])
}

/// [`run`] with extra environment variables.
pub fn run_env(dir: &Path, args: &[&str], input: Option<&[u8]>, env: &[(&str, &str)]) -> Output {
    // a job that changes the repository: git's progress is read as it comes (its window
    // shows it)
    let job = crate::jobs::current();
    let mut with_progress: Vec<&str> = args.to_vec();
    if job.is_some() && matches!(args.first(), Some(&("fetch" | "push" | "pull" | "clone"))) {
        with_progress.insert(1, "--progress");
    }
    let args: &[&str] = if job.is_some() { &with_progress } else { args };
    let mut c = command(dir, args);
    if let Some(j) = &job {
        if j.stopping() {
            // stopped: the rest of the job is not run
            return Output {
                ok: false,
                stdout: String::new(),
                stderr: tr!("note.stopped_by_you"),
            };
        }
        // its own process group, so Stop reaches what it runs too (ssh…), as Ctrl+C does
        use std::os::unix::process::CommandExt;
        c.process_group(0);
    }
    for (k, v) in env {
        c.env(k, v);
    }
    if input.is_some() {
        c.stdin(Stdio::piped());
    }
    let child = match c.spawn() {
        Ok(ch) => ch,
        Err(e) => {
            return Output {
                ok: false,
                stdout: String::new(),
                stderr: format!("git: {e}"),
            };
        }
    };
    let mut child = child;
    if let (Some(data), Some(mut sin)) = (input, child.stdin.take()) {
        let data = data.to_vec();
        // write from another thread so a full stdout pipe can't deadlock us
        std::thread::spawn(move || {
            let _ = sin.write_all(&data);
        });
    }
    if let Some(j) = job {
        return wait_reporting(child, args, &j);
    }
    match child.wait_with_output() {
        Ok(o) => Output {
            ok: o.status.success(),
            stdout: String::from_utf8_lossy(&o.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&o.stderr).into_owned(),
        },
        Err(e) => Output {
            ok: false,
            stdout: String::new(),
            stderr: format!("git: {e}"),
        },
    }
}

/// stdout on success, the error text otherwise.
pub fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let o = run(dir, args, None);
    if o.ok {
        Ok(o.stdout)
    } else {
        Err(error_text(&o))
    }
}

pub fn error_text(o: &Output) -> String {
    let e = o.stderr.trim();
    if e.is_empty() {
        o.stdout.trim().to_owned()
    } else {
        e.to_owned()
    }
}

/// Run a command that changes the repository, and describe it for the console.
pub fn op(dir: &Path, args: &[&str], input: Option<&[u8]>) -> (Result<String, String>, Ran) {
    op_env(dir, args, input, &[])
}

pub fn op_env(
    dir: &Path,
    args: &[&str],
    input: Option<&[u8]>,
    env: &[(&str, &str)],
) -> (Result<String, String>, Ran) {
    let o = run_env(dir, args, input, env);
    let mut text = o.stdout.trim_end().to_owned();
    let err = o.stderr.trim_end();
    if !err.is_empty() {
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(err);
    }
    let ran = Ran {
        cmd: format!(
            "git {}",
            args.iter().map(|a| quote(a)).collect::<Vec<_>>().join(" ")
        ),
        ok: o.ok,
        output: text.clone(),
        at: std::time::SystemTime::now(),
    };
    (if o.ok { Ok(text) } else { Err(error_text(&o)) }, ran)
}

fn quote(a: &str) -> String {
    if !a.is_empty()
        && a.chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./=:@^{}~".contains(c))
    {
        a.to_owned()
    } else {
        format!("'{}'", a.replace('\'', "'\\''"))
    }
}

// ---------------------------------------------------------------------------------------------
// Repository

/// Top level of the work tree that contains `path`, if it is in one.
pub fn toplevel(path: &Path) -> Option<PathBuf> {
    let dir = if path.is_dir() { path } else { path.parent()? };
    git(dir, &["rev-parse", "--show-toplevel"])
        .ok()
        .map(|s| PathBuf::from(s.trim()))
        .filter(|p| !p.as_os_str().is_empty())
}

pub fn git_dir(root: &Path) -> Option<PathBuf> {
    git(root, &["rev-parse", "--absolute-git-dir"])
        .ok()
        .map(|s| PathBuf::from(s.trim()))
}

/// Merge / rebase / cherry-pick / revert in progress.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InProgress {
    Merge,
    Rebase,
    CherryPick,
    Revert,
}

impl InProgress {
    pub fn verb(self) -> &'static str {
        match self {
            InProgress::Merge => "merge",
            InProgress::Rebase => "rebase",
            InProgress::CherryPick => "cherry-pick",
            InProgress::Revert => "revert",
        }
    }
}

pub fn in_progress(git_dir: &Path) -> Option<InProgress> {
    if git_dir.join("rebase-merge").is_dir() || git_dir.join("rebase-apply").is_dir() {
        Some(InProgress::Rebase)
    } else if git_dir.join("MERGE_HEAD").is_file() {
        Some(InProgress::Merge)
    } else if git_dir.join("CHERRY_PICK_HEAD").is_file() {
        Some(InProgress::CherryPick)
    } else if git_dir.join("REVERT_HEAD").is_file() {
        Some(InProgress::Revert)
    } else {
        None
    }
}

// ---------------------------------------------------------------------------------------------
// Status

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Changed,
    Untracked,
    Conflict,
}

#[derive(Clone, Debug)]
pub struct FileEntry {
    pub path: String,
    /// Old path of a rename / copy.
    pub orig: Option<String>,
    /// Status letters, `.` = unchanged (porcelain v2).
    pub index: char,
    pub work: char,
    pub kind: Kind,
}

impl FileEntry {
    pub fn staged(&self) -> bool {
        self.kind == Kind::Changed && self.index != '.'
    }
    pub fn unstaged(&self) -> bool {
        self.kind == Kind::Changed && self.work != '.'
    }
}

#[derive(Clone, Debug, Default)]
pub struct Status {
    /// Branch name; `None` = detached HEAD.
    pub branch: Option<String>,
    pub oid: Option<String>,
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    pub files: Vec<FileEntry>,
    pub stashes: u32,
    pub in_progress: Option<InProgress>,
}

pub fn status(root: &Path, git_dir: &Path) -> Result<Status, String> {
    let out = git(
        root,
        &[
            "status",
            "--porcelain=v2",
            "-z",
            "--branch",
            "--show-stash",
            "--untracked-files=all",
        ],
    )?;
    let mut st = Status {
        in_progress: in_progress(git_dir),
        ..Default::default()
    };
    let mut it = out.split('\0');
    while let Some(rec) = it.next() {
        if rec.is_empty() {
            continue;
        }
        if let Some(h) = rec.strip_prefix("# ") {
            let (k, v) = h.split_once(' ').unwrap_or((h, ""));
            match k {
                "branch.oid" if v != "(initial)" => st.oid = Some(v.to_owned()),
                "branch.head" if v != "(detached)" => st.branch = Some(v.to_owned()),
                "branch.upstream" => st.upstream = Some(v.to_owned()),
                "branch.ab" => {
                    for p in v.split(' ') {
                        if let Some(n) = p.strip_prefix('+') {
                            st.ahead = n.parse().unwrap_or(0);
                        } else if let Some(n) = p.strip_prefix('-') {
                            st.behind = n.parse().unwrap_or(0);
                        }
                    }
                }
                "stash" => st.stashes = v.parse().unwrap_or(0),
                _ => {}
            }
            continue;
        }
        let xy = |s: &str| {
            let mut c = s.chars();
            (c.next().unwrap_or('.'), c.next().unwrap_or('.'))
        };
        match rec.as_bytes()[0] {
            b'1' => {
                // 1 XY sub mH mI mW hH hI path
                let f: Vec<&str> = rec.splitn(9, ' ').collect();
                if f.len() == 9 {
                    let (x, y) = xy(f[1]);
                    st.files.push(FileEntry {
                        path: f[8].to_owned(),
                        orig: None,
                        index: x,
                        work: y,
                        kind: Kind::Changed,
                    });
                }
            }
            b'2' => {
                // 2 XY sub mH mI mW hH hI Xscore path \0 origPath
                let f: Vec<&str> = rec.splitn(10, ' ').collect();
                let orig = it.next().map(str::to_owned);
                if f.len() == 10 {
                    let (x, y) = xy(f[1]);
                    st.files.push(FileEntry {
                        path: f[9].to_owned(),
                        orig,
                        index: x,
                        work: y,
                        kind: Kind::Changed,
                    });
                }
            }
            b'u' => {
                // u XY sub m1 m2 m3 mW h1 h2 h3 path
                let f: Vec<&str> = rec.splitn(11, ' ').collect();
                if f.len() == 11 {
                    let (x, y) = xy(f[1]);
                    st.files.push(FileEntry {
                        path: f[10].to_owned(),
                        orig: None,
                        index: x,
                        work: y,
                        kind: Kind::Conflict,
                    });
                }
            }
            b'?' => st.files.push(FileEntry {
                path: rec[2..].to_owned(),
                orig: None,
                index: '?',
                work: '?',
                kind: Kind::Untracked,
            }),
            _ => {}
        }
    }
    st.files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(st)
}

// ---------------------------------------------------------------------------------------------
// Refs

#[derive(Clone, Debug)]
pub struct Branch {
    /// Short name: `main`, `origin/main`.
    pub name: String,
    pub remote: bool,
    pub head: bool,
    pub upstream: Option<String>,
    /// `[ahead 1, behind 2]`, `[gone]`.
    pub track: String,
}

#[derive(Clone, Debug)]
pub struct Stash {
    pub index: usize,
    pub time: i64,
    pub message: String,
}

#[derive(Clone, Debug, Default)]
pub struct Refs {
    pub branches: Vec<Branch>,
    pub tags: Vec<String>,
    pub remotes: Vec<String>,
    /// Remote -> fetch URL.
    pub urls: Vec<(String, String)>,
    pub stashes: Vec<Stash>,
}

impl Refs {
    pub fn local(&self) -> impl Iterator<Item = &Branch> {
        self.branches.iter().filter(|b| !b.remote)
    }
    pub fn remote(&self) -> impl Iterator<Item = &Branch> {
        self.branches.iter().filter(|b| b.remote)
    }
}

pub fn refs(root: &Path) -> Result<Refs, String> {
    let fmt = format!(
        "--format=%(refname){FS}%(objectname:short){FS}%(upstream:short){FS}%(upstream:track){FS}%(HEAD)"
    );
    let out = git(
        root,
        &[
            "for-each-ref",
            &fmt,
            "refs/heads",
            "refs/remotes",
            "refs/tags",
        ],
    )?;
    let mut r = Refs::default();
    for line in out.lines() {
        let f: Vec<&str> = line.split(FS).collect();
        if f.len() < 5 {
            continue;
        }
        if let Some(n) = f[0].strip_prefix("refs/heads/") {
            r.branches.push(Branch {
                name: n.to_owned(),
                remote: false,
                head: f[4] == "*",
                upstream: Some(f[2].to_owned()).filter(|s| !s.is_empty()),
                track: f[3].to_owned(),
            });
        } else if let Some(n) = f[0].strip_prefix("refs/remotes/") {
            if n.ends_with("/HEAD") {
                continue;
            }
            r.branches.push(Branch {
                name: n.to_owned(),
                remote: true,
                head: false,
                upstream: None,
                track: String::new(),
            });
        } else if let Some(n) = f[0].strip_prefix("refs/tags/") {
            r.tags.push(n.to_owned());
        }
    }
    r.remotes = git(root, &["remote"])
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .filter(|s| !s.is_empty())
        .collect();
    let fmt = format!("--format=%at{FS}%gs");
    if let Ok(out) = git(root, &["stash", "list", &fmt]) {
        for (i, line) in out.lines().enumerate() {
            let f: Vec<&str> = line.splitn(2, FS).collect();
            if f.len() == 2 {
                r.stashes.push(Stash {
                    index: i,
                    time: f[0].parse().unwrap_or(0),
                    message: f[1].to_owned(),
                });
            }
        }
    }
    r.urls = remotes(root);
    Ok(r)
}

// ---------------------------------------------------------------------------------------------
// Log

#[derive(Clone, Debug)]
pub struct Commit {
    pub hash: String,
    pub parents: Vec<String>,
    pub author: String,
    pub email: String,
    pub time: i64,
    /// Decorations: `HEAD -> main`, `origin/main`, `tag: v1`.
    pub refs: Vec<String>,
    pub subject: String,
}

/// `revs` empty = all branches.
/// `path`: only commits that touched this file, following renames.
/// What History asks git for, beyond the branch.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LogQuery {
    /// Author names; any of them.
    pub authors: Vec<String>,
    /// Git dates (`7 days ago`, `2026-01-31`).
    pub since: Option<String>,
    pub until: Option<String>,
    /// A file or folder.
    pub path: Option<String>,
    /// Text in the message, or a hash.
    pub text: String,
    pub regex: bool,
    pub case: bool,
    /// By commit date instead of topology.
    pub date_order: bool,
}

impl LogQuery {
    /// Filters that leave out commits, so the graph's lines would not join.
    pub fn narrows(&self) -> bool {
        !self.authors.is_empty()
            || self.since.is_some()
            || self.until.is_some()
            || !self.text.trim().is_empty()
    }
}

/// `s` as a regular expression matching itself.
fn regex_escape(s: &str) -> String {
    let mut o = String::new();
    for c in s.chars() {
        if "\\.^$*+?()[]{}|".contains(c) {
            o.push('\\');
        }
        o.push(c);
    }
    o
}

pub fn log(
    root: &Path,
    revs: &[String],
    limit: usize,
    q: &LogQuery,
) -> Result<Vec<Commit>, String> {
    let fmt = format!("--format=%H{FS}%P{FS}%an{FS}%ae{FS}%at{FS}%D{FS}%s{RS}");
    let n = format!("-n{limit}");
    let order = if q.date_order {
        "--date-order"
    } else {
        "--topo-order"
    };
    let mut args: Vec<String> = ["log", order, "--decorate=full", &fmt, &n]
        .map(String::from)
        .to_vec();
    let path = q.path.as_deref().filter(|p| !p.is_empty());
    if let Some(p) = path {
        // parents rewritten to the commits shown, so the graph stays connected
        args.push("--parents".into());
        // a file: through its renames
        if root.join(p).is_file() {
            args.push("--follow".into());
        }
    }
    for a in &q.authors {
        args.push(format!("--author={}", regex_escape(a)));
    }
    if let Some(d) = &q.since {
        args.push(format!("--since={d}"));
    }
    if let Some(d) = &q.until {
        args.push(format!("--until={d}"));
    }
    let text = q.text.trim();
    if !text.is_empty() {
        args.push(format!("--grep={text}"));
        args.push(
            if q.regex {
                "--extended-regexp"
            } else {
                "--fixed-strings"
            }
            .into(),
        );
        if !q.case {
            args.push("--regexp-ignore-case".into());
        }
    }
    if revs.is_empty() {
        args.extend(["--branches", "--remotes", "--tags"].map(String::from));
        // HEAD too (detached), unless the current branch has no commit yet
        if run(root, &["rev-parse", "--verify", "-q", "HEAD"], None).ok {
            args.push("HEAD".into());
        }
    } else {
        args.extend(revs.iter().cloned());
    }
    args.push("--".into());
    if let Some(p) = path {
        args.push(p.to_owned());
    }
    let mut v = log_run(root, &args.iter().map(String::as_str).collect::<Vec<_>>())?;
    // a hash typed in the search box: that commit first
    if (4..=40).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_hexdigit()) {
        let spec = format!("{text}^{{commit}}");
        if let Some(h) = git(root, &["rev-parse", "--verify", "-q", &spec])
            .ok()
            .map(|h| h.trim().to_owned())
            && !v.iter().any(|c| c.hash == h)
            && let Ok(mut one) = log_run(root, &["log", "-1", "--decorate=full", &fmt, &h, "--"])
        {
            one.append(&mut v);
            v = one;
        }
    }
    Ok(v)
}

/// A worktree of the repository (`git worktree list`).
#[derive(Clone, Debug, Default)]
pub struct Worktree {
    pub path: String,
    pub head: String,
    /// `None` = detached HEAD.
    pub branch: Option<String>,
    pub main: bool,
    pub bare: bool,
    pub locked: bool,
    /// Its folder is gone: `prune` would remove it.
    pub prunable: bool,
}

pub fn worktrees(root: &Path) -> Result<Vec<Worktree>, String> {
    let out = git(root, &["worktree", "list", "--porcelain"])?;
    let mut v: Vec<Worktree> = vec![];
    for block in out.split("\n\n") {
        let mut w = Worktree {
            main: v.is_empty(),
            ..Default::default()
        };
        for l in block.lines() {
            let (k, val) = l.split_once(' ').unwrap_or((l, ""));
            match k {
                "worktree" => w.path = val.to_owned(),
                "HEAD" => w.head = val.to_owned(),
                "branch" => {
                    w.branch = Some(val.strip_prefix("refs/heads/").unwrap_or(val).to_owned())
                }
                "bare" => w.bare = true,
                "locked" => w.locked = true,
                "prunable" => w.prunable = true,
                _ => {}
            }
        }
        if !w.path.is_empty() {
            v.push(w);
        }
    }
    Ok(v)
}

/// Remotes and their fetch URLs.
pub fn remotes(root: &Path) -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = vec![];
    for l in git(root, &["remote", "-v"]).unwrap_or_default().lines() {
        let mut f = l.split_whitespace();
        if let (Some(n), Some(u), Some("(fetch)")) = (f.next(), f.next(), f.next())
            && !v.iter().any(|(m, _)| m == n)
        {
            v.push((n.to_owned(), u.to_owned()));
        }
    }
    v
}

/// Authors of the commits of all branches, most commits first.
pub fn authors(root: &Path) -> Vec<String> {
    git(root, &["shortlog", "-sn", "--all", "--no-merges"])
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.trim().split_once('\t').map(|(_, n)| n.trim().to_owned()))
        .filter(|n| !n.is_empty())
        .collect()
}

fn log_run(root: &Path, args: &[&str]) -> Result<Vec<Commit>, String> {
    let out = match git(root, args) {
        Ok(o) => o,
        // empty repository: no commits yet
        Err(e)
            if e.contains("does not have any commits")
                || e.contains("bad default revision")
                || e.contains("bad revision")
                || e.contains("unknown revision") =>
        {
            String::new()
        }
        Err(e) => return Err(e),
    };
    let mut v = vec![];
    for rec in out.split(RS) {
        let rec = rec.trim_start_matches('\n');
        let f: Vec<&str> = rec.splitn(7, FS).collect();
        if f.len() < 7 {
            continue;
        }
        v.push(Commit {
            hash: f[0].to_owned(),
            parents: f[1]
                .split(' ')
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect(),
            author: f[2].to_owned(),
            email: f[3].to_owned(),
            time: f[4].parse().unwrap_or(0),
            refs: f[5]
                .split(", ")
                .filter(|s| !s.is_empty())
                .map(short_ref)
                .collect(),
            subject: f[6].trim_end().to_owned(),
        });
    }
    Ok(v)
}

fn short_ref(r: &str) -> String {
    let r = r.trim();
    if let Some(b) = r.strip_prefix("HEAD -> ") {
        return format!("HEAD -> {}", short_ref(b));
    }
    for p in ["refs/heads/", "refs/remotes/"] {
        if let Some(s) = r.strip_prefix(p) {
            return s.to_owned();
        }
    }
    if let Some(t) = r.strip_prefix("tag: refs/tags/") {
        return format!("tag: {t}");
    }
    r.to_owned()
}

#[derive(Clone, Debug)]
pub struct Change {
    /// `M`, `A`, `D`, `R`, `C`, `T`.
    pub status: char,
    pub path: String,
    pub orig: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct CommitDetail {
    pub hash: String,
    pub parents: Vec<String>,
    pub author: String,
    pub email: String,
    pub time: i64,
    pub committer: String,
    pub ctime: i64,
    pub message: String,
    pub files: Vec<Change>,
}

pub fn commit_detail(root: &Path, hash: &str) -> Result<CommitDetail, String> {
    let fmt = format!("--format=%H{FS}%P{FS}%an{FS}%ae{FS}%at{FS}%cn <%ce>{FS}%ct{FS}%B");
    let out = git(root, &["show", "-s", &fmt, hash])?;
    let f: Vec<&str> = out.splitn(8, FS).collect();
    if f.len() < 8 {
        return Err("unexpected git show output".into());
    }
    let mut args = vec![
        "diff-tree",
        "--no-commit-id",
        "-r",
        "-M",
        "-z",
        "--name-status",
    ];
    let revs = vs_first_parent(root, hash);
    args.extend(revs.iter().map(String::as_str));
    let files = git(root, &args)?;
    Ok(CommitDetail {
        hash: f[0].to_owned(),
        parents: f[1]
            .split(' ')
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect(),
        author: f[2].to_owned(),
        email: f[3].to_owned(),
        time: f[4].parse().unwrap_or(0),
        committer: f[5].to_owned(),
        ctime: f[6].parse().unwrap_or(0),
        message: f[7].trim_end().to_owned(),
        files: parse_name_status(&files),
    })
}

/// `git … --name-status -z` output.
pub fn parse_name_status(out: &str) -> Vec<Change> {
    let mut v = vec![];
    let mut it = out.split('\0').filter(|s| !s.is_empty());
    while let Some(code) = it.next() {
        let status = code.chars().next().unwrap_or('M');
        if status == 'R' || status == 'C' {
            let (Some(old), Some(new)) = (it.next(), it.next()) else {
                break;
            };
            v.push(Change {
                status,
                path: new.to_owned(),
                orig: Some(old.to_owned()),
            });
        } else if let Some(p) = it.next() {
            v.push(Change {
                status,
                path: p.to_owned(),
                orig: None,
            });
        }
    }
    v
}

/// What `diff-tree` compares to show a commit: its first parent and it, or for a root commit
/// `--root` and it. (`-m --first-parent` also diffs a merge against its other parents, so
/// their changes would show up as the merge's.)
pub fn vs_first_parent(root: &Path, hash: &str) -> Vec<String> {
    let parent = format!("{hash}^");
    if git(
        root,
        &[
            "rev-parse",
            "-q",
            "--verify",
            &format!("{parent}^{{commit}}"),
        ],
    )
    .is_ok()
    {
        vec![parent, hash.to_owned()]
    } else {
        vec!["--root".into(), hash.to_owned()]
    }
}

/// Patch of one file of a commit (against its first parent).
pub fn commit_file_diff(
    root: &Path,
    hash: &str,
    path: &str,
    orig: Option<&str>,
) -> Result<String, String> {
    let revs = vs_first_parent(root, hash);
    let mut args = vec!["diff-tree", "--no-commit-id", "-p", "-M"];
    args.extend(revs.iter().map(String::as_str));
    args.extend(["--", path]);
    // whitespace options go before the revision
    for (k, f) in crate::diff::ws_flags().iter().enumerate() {
        args.insert(1 + k, f);
    }
    if let Some(o) = orig {
        args.push(o);
    }
    git(root, &args)
}

/// Diff of a working-tree file: `staged` = index vs HEAD, otherwise work tree vs index.
pub fn file_diff(root: &Path, f: &FileEntry, staged: bool) -> Result<String, String> {
    match f.kind {
        Kind::Untracked => {
            // `--no-index` exits with 1 when there are differences
            let o = run(
                root,
                &["diff", "--no-index", "--", "/dev/null", &f.path],
                None,
            );
            if o.stdout.is_empty() && !o.ok {
                Err(error_text(&o))
            } else {
                Ok(o.stdout)
            }
        }
        Kind::Conflict => git(root, &["diff", "--", &f.path]),
        Kind::Changed => {
            let mut args = vec!["diff", "-M"];
            args.extend(crate::diff::ws_flags());
            // without the staging area (IntelliJ's way): the last commit against the file
            args.push(if staged { "--cached" } else { "HEAD" });
            args.push("--");
            args.push(&f.path);
            if let Some(o) = &f.orig {
                args.push(o);
            }
            git(root, &args).or_else(|e| {
                // no commit yet: against the index
                if !staged {
                    let a: Vec<&str> = args.iter().filter(|a| **a != "HEAD").copied().collect();
                    git(root, &a)
                } else {
                    Err(e)
                }
            })
        }
    }
}

/// Files in a stash, each with the revision holding its stashed content: tracked files are in
/// `stash@{n}` itself, untracked ones in its third parent.
pub fn stash_files(root: &Path, index: usize) -> Vec<(Change, String)> {
    let s = format!("stash@{{{index}}}");
    let mut v: Vec<(Change, String)> = vec![];
    // against its first parent only: a stash commit also has the index and the untracked
    // files as parents, and `-m` would list the files once for each
    let base = format!("{s}^");
    let tracked = ["diff-tree", "-r", "-M", "-z", "--name-status", &base, &s];
    if let Ok(o) = git(root, &tracked) {
        v.extend(parse_name_status(&o).into_iter().map(|c| (c, s.clone())));
    }
    let u = format!("{s}^3");
    let untracked = [
        "diff-tree",
        "-r",
        "-z",
        "--root",
        "--name-status",
        "--no-commit-id",
        &u,
    ];
    if let Ok(o) = git(root, &untracked) {
        v.extend(parse_name_status(&o).into_iter().map(|c| (c, u.clone())));
    }
    v
}

/// `path` between two revisions, or a revision and the working tree (`to` = None).
pub fn range_diff(
    root: &Path,
    from: &str,
    to: Option<&str>,
    path: &str,
    orig: Option<&str>,
) -> Result<String, String> {
    let mut args = vec!["diff", "-M"];
    args.extend(crate::diff::ws_flags());
    args.push(from);
    if let Some(t) = to {
        args.push(t);
    }
    args.extend(["--", path]);
    if let Some(o) = orig {
        args.push(o);
    }
    git(root, &args)
}

pub fn stash_diff(root: &Path, index: usize) -> Result<String, String> {
    let s = format!("stash@{{{index}}}");
    let o = git(
        root,
        &[
            &["stash", "show", "-p", "-M", "--include-untracked"][..],
            crate::diff::ws_flags(),
            &[s.as_str()][..],
        ]
        .concat(),
    );
    // older git: no --include-untracked
    o.or_else(|_| git(root, &["stash", "show", "-p", "-M", &s]))
}

/// Full message of the last commit (to amend it).
pub fn last_message(root: &Path) -> String {
    git(root, &["log", "-1", "--format=%B"])
        .map(|s| s.trim_end().to_owned())
        .unwrap_or_default()
}

/// Commit-message author line for the commit box (`Name <email>`).
pub fn identity(root: &Path) -> String {
    let n = git(root, &["config", "user.name"]).unwrap_or_default();
    let e = git(root, &["config", "user.email"]).unwrap_or_default();
    format!("{} <{}>", n.trim(), e.trim())
}

#[cfg(test)]
mod log_tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn query_filters() {
        let d = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/test-repos/log");
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("docs")).unwrap();
        let git = |a: &[&str]| {
            assert!(
                Command::new("git")
                    .args(a)
                    .current_dir(&d)
                    .output()
                    .unwrap()
                    .status
                    .success()
            )
        };
        git(&["init", "-q", "-b", "main"]);
        for (who, msg, file) in [
            ("Ann", "Add cart", "cart.rs"),
            ("Bob", "Fix CART total", "docs/a.md"),
            ("Ann", "Docs (v2)", "docs/b.md"),
        ] {
            std::fs::write(d.join(file), msg).unwrap();
            git(&["add", "."]);
            git(&[
                "-c",
                &format!("user.name={who}"),
                "-c",
                "user.email=x@example.com",
                "commit",
                "-qm",
                msg,
            ]);
        }
        let subjects = |q: &LogQuery| -> Vec<String> {
            log(&d, &[], 100, q)
                .unwrap()
                .into_iter()
                .map(|c| c.subject)
                .collect()
        };
        let q = |f: fn(&mut LogQuery)| {
            let mut q = LogQuery::default();
            f(&mut q);
            q
        };
        assert_eq!(
            subjects(&q(|q| q.authors = vec!["Bob".into()])),
            ["Fix CART total"]
        );
        assert_eq!(subjects(&q(|q| q.text = "cart".into())).len(), 2);
        assert_eq!(
            subjects(&q(|q| {
                q.text = "cart".into();
                q.case = true
            })),
            ["Add cart"]
        );
        // not a regex unless asked: the brackets are plain text
        assert_eq!(subjects(&q(|q| q.text = "(v2)".into())), ["Docs (v2)"]);
        assert_eq!(
            subjects(&q(|q| {
                q.text = "^(Add|Fix)".into();
                q.regex = true
            }))
            .len(),
            2
        );
        assert_eq!(subjects(&q(|q| q.path = Some("docs".into()))).len(), 2);
        assert_eq!(
            subjects(&q(|q| q.since = Some("1 hour ago".into()))).len(),
            3
        );
        assert_eq!(authors(&d), ["Ann", "Bob"]);
        // a hash in the search box finds its commit
        let h = git_out(&d, "rev-parse HEAD~2");
        assert_eq!(subjects(&q(|q| q.text = String::new())).len(), 3);
        let hq = LogQuery {
            text: h[..8].to_owned(),
            ..Default::default()
        };
        assert_eq!(subjects(&hq), ["Add cart"]);
    }

    fn git_out(d: &Path, a: &str) -> String {
        git(d, &a.split(' ').collect::<Vec<_>>())
            .unwrap()
            .trim()
            .to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stash_files_lists_each_once() {
        let d = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/test-repos/stash");
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let g = |a: &[&str]| {
            let mut all = vec!["-c", "user.name=T", "-c", "user.email=t@example.com"];
            all.extend_from_slice(a);
            git(&d, &all).unwrap();
        };
        g(&["init", "-q", "-b", "main"]);
        std::fs::write(d.join("a.txt"), "one\n").unwrap();
        std::fs::write(d.join("b.txt"), "b\n").unwrap();
        g(&["add", "."]);
        g(&["commit", "-qm", "a"]);
        std::fs::write(d.join("a.txt"), "two\n").unwrap();
        std::fs::write(d.join("new.txt"), "new\n").unwrap();
        g(&["stash", "push", "-q", "--include-untracked"]);
        let mut got: Vec<(char, String)> = stash_files(&d, 0)
            .into_iter()
            .map(|(c, _)| (c.status, c.path))
            .collect();
        got.sort();
        assert_eq!(got, vec![('A', "new.txt".into()), ('M', "a.txt".into())]);
    }

    #[test]
    fn merge_and_root_commits_against_first_parent() {
        let d = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/test-repos/merge");
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let g = |a: &[&str]| {
            let mut all = vec!["-c", "user.name=T", "-c", "user.email=t@example.com"];
            all.extend_from_slice(a);
            git(&d, &all).unwrap()
        };
        g(&["init", "-q", "-b", "main"]);
        std::fs::write(d.join("a.txt"), "a\n").unwrap();
        g(&["add", "."]);
        g(&["commit", "-qm", "root"]);
        let root = g(&["rev-parse", "HEAD"]).trim().to_owned();
        g(&["checkout", "-qb", "side"]);
        std::fs::write(d.join("side.txt"), "side\n").unwrap();
        g(&["add", "."]);
        g(&["commit", "-qm", "side"]);
        g(&["checkout", "-q", "main"]);
        std::fs::write(d.join("main.txt"), "main\n").unwrap();
        g(&["add", "."]);
        g(&["commit", "-qm", "main"]);
        g(&["merge", "-q", "--no-edit", "side"]);
        let paths = |h: &str| -> Vec<String> {
            commit_detail(&d, h)
                .unwrap()
                .files
                .into_iter()
                .map(|c| c.path)
                .collect()
        };
        // the merge brought side.txt to main; main.txt came before it
        assert_eq!(paths("HEAD"), vec!["side.txt".to_owned()]);
        assert_eq!(paths(&root), vec!["a.txt".to_owned()]);
        let p = commit_file_diff(&d, "HEAD", "side.txt", None).unwrap();
        assert!(p.starts_with("diff --git") && p.contains("+side"), "{p}");
    }
}
