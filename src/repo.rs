//! One repository tab: its state, and the git jobs that run on worker threads.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use crate::diff::Diff;
use crate::git::{self, Commit, CommitDetail, FileEntry, Ran, Refs, Status};
use crate::graph::{self, Row};

/// A tab of a tool window, as in OpenGit: the Commit window (left) has Commit and Stash, the
/// Git window (bottom) has Log, Console and Worktrees.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Changes,
    Stashes,
    History,
    Console,
    Worktrees,
}

impl View {
    /// In the Commit window (else in the Git window).
    pub fn in_commit_window(self) -> bool {
        matches!(self, View::Changes | View::Stashes)
    }
}

/// A tab of the editor area: a diff. Unpinned = IntelliJ's preview tab, which the next
/// file shown replaces.
#[derive(Clone, Debug)]
pub struct EditorTab {
    pub key: DiffKey,
    pub pinned: bool,
}

/// What the diff pane shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiffKey {
    Work {
        path: String,
        staged: bool,
    },
    Commit {
        hash: String,
        path: String,
        orig: Option<String>,
    },
    Stash(usize),
    /// `path` between two revisions (`to` None = the working tree).
    Range {
        from: String,
        to: Option<String>,
        path: String,
        orig: Option<String>,
    },
}

/// What to do once an operation succeeded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum After {
    Nothing,
    /// A commit was made: clear the message box.
    Committed,
}

enum Msg {
    Status(Result<Status, String>),
    Refs(Result<Refs, String>),
    Log(u64, Result<Vec<Commit>, String>),
    Authors(Vec<String>),
    Detail(String, Result<CommitDetail, String>),
    Diff(DiffKey, Result<String, String>),
    Op {
        label: String,
        result: Result<String, String>,
        ran: Vec<Ran>,
        after: After,
    },
    Identity(String),
    LastMessage(String),
    Blame(Result<crate::blame::Blame, String>),
    Compare(Result<crate::compare::Compare, String>),
    Merge(String, Result<crate::merge::Merge, String>),
}

/// Runs the git commands of one operation and keeps them for the console.
/// The date filter of History.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DateRange {
    Any,
    Day,
    Week,
    Month,
    Year,
    Custom,
}

impl DateRange {
    pub const ALL: [DateRange; 6] = [
        DateRange::Any,
        DateRange::Day,
        DateRange::Week,
        DateRange::Month,
        DateRange::Year,
        DateRange::Custom,
    ];

    pub fn label(self) -> String {
        match self {
            DateRange::Any => tr!("log.date_any"),
            DateRange::Day => tr!("log.date_day"),
            DateRange::Week => tr!("log.date_week"),
            DateRange::Month => tr!("log.date_month"),
            DateRange::Year => tr!("log.date_year"),
            DateRange::Custom => tr!("log.date_custom"),
        }
    }

    fn since(self) -> Option<&'static str> {
        match self {
            DateRange::Day => Some("24 hours ago"),
            DateRange::Week => Some("7 days ago"),
            DateRange::Month => Some("30 days ago"),
            DateRange::Year => Some("1 year ago"),
            _ => None,
        }
    }
}

pub struct Runner {
    pub root: PathBuf,
    pub ran: Vec<Ran>,
}

impl Runner {
    pub fn git(&mut self, args: &[&str]) -> Result<String, String> {
        self.git_in(args, None)
    }
    pub fn git_env(&mut self, args: &[&str], env: &[(&str, &str)]) -> Result<String, String> {
        let (r, ran) = git::op_env(&self.root, args, None, env);
        self.ran.push(ran);
        r
    }
    pub fn git_env_in(
        &mut self,
        args: &[&str],
        input: Option<&[u8]>,
        env: &[(&str, &str)],
    ) -> Result<String, String> {
        let (r, ran) = git::op_env(&self.root, args, input, env);
        self.ran.push(ran);
        r
    }
    pub fn git_in(&mut self, args: &[&str], input: Option<&[u8]>) -> Result<String, String> {
        let (r, ran) = git::op(&self.root, args, input);
        self.ran.push(ran);
        r
    }
}

pub struct RepoTab {
    pub id: String,
    /// History's view options and the diff options, for this tab only (a new tab starts as
    /// they were last set in any tab). Made current while the tab is drawn.
    pub log_view: crate::prefs::LogView,
    pub diff_opts: crate::diff::Opts,
    pub root: PathBuf,
    pub git_dir: PathBuf,
    pub name: String,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    ctx: egui::Context,

    /// The Commit window's tab, and whether the window is shown.
    pub commit_tab: View,
    pub show_commit: bool,
    /// The Git window's tab, and whether the window is shown.
    pub git_tab: View,
    pub show_git: bool,
    /// The Terminal window (it shares the bottom with the Git window, as in IntelliJ).
    pub show_term: bool,
    pub term: crate::term::Panel,
    /// The editor area's tabs (diffs); the one shown is `diff_key`.
    pub editors: Vec<EditorTab>,
    pub status: Option<Status>,
    pub status_err: Option<String>,
    status_running: bool,
    status_again: bool,
    pub last_refresh: Instant,
    pub refs: Refs,

    pub log: Vec<Commit>,
    pub graph: Vec<Row>,
    pub log_limit: usize,
    log_gen: u64,
    pub log_loading: bool,
    pub log_loaded: bool,
    /// Only this branch in the history (`None` = all).
    pub log_branch: Option<String>,
    pub log_filter: String,
    /// History of one file or folder only.
    pub log_path: Option<String>,
    /// Only commits of these authors.
    pub log_authors: Vec<String>,
    pub log_dates: DateRange,
    /// The custom range, as typed (`2026-01-31`).
    pub log_since: String,
    pub log_until: String,
    pub log_regex: bool,
    pub log_case: bool,
    /// When the search text last changed: the history is read again a moment later.
    pub log_typed: Option<std::time::Instant>,
    /// Everyone who wrote a commit, for the author filter (most commits first).
    pub authors: Vec<String>,
    authors_loaded: bool,
    /// Second commit picked with Ctrl+click, for Compare versions.
    pub sel_commit2: Option<String>,
    /// Comparing two revisions, shown over the current view; the file to pick once loaded.
    pub compare: Option<crate::compare::Compare>,
    pub compare_loading: bool,
    compare_path: Option<String>,
    /// Commit to bring into view in the history list.
    pub scroll_to_commit: Option<String>,
    /// Blame shown over the current view, or being loaded.
    pub blame: Option<crate::blame::Blame>,
    pub blame_loading: bool,
    pub sel_commit: Option<String>,
    pub detail: Option<CommitDetail>,
    pub sel_change: Option<usize>,
    /// History: the diff of the selected file is open in a window of its own.
    /// The Worktrees tab's list (None = to read).
    pub worktree_list: Option<Result<Vec<git::Worktree>, String>>,
    /// Changes without the staging area: the check box of each file, when the user changed it
    /// (by default changed files are checked, new files not, as in IntelliJ).
    pub commit_checks: std::collections::HashMap<String, bool>,
    /// The blocks (by [`crate::diff::Diff::block_keys`]) of a checked file left out of
    /// the commit: IntelliJ's partial commit.
    pub excluded_blocks: std::collections::HashMap<String, std::collections::HashSet<u64>>,

    pub sel_file: Option<(String, bool)>,
    pub sel_stash: Option<usize>,
    /// The merge editor open on a conflicted file, or loading (`merge_loading`).
    pub merge: Option<crate::merge::Merge>,
    pub merge_loading: Option<String>,
    /// Files of the selected stash and the revision holding each; `sel_stash_file` = one shown.
    pub stash_files: Vec<(git::Change, String)>,
    pub sel_stash_file: Option<usize>,
    pub diff_key: Option<DiffKey>,
    /// Raw patch text and its parsed form.
    pub diff: Option<(String, Diff)>,
    pub diff_err: Option<String>,

    pub message: String,
    pub amend: bool,
    pub signoff: bool,
    pub run_hooks: bool,
    pub identity: String,

    pub busy: Option<String>,
    /// The next operation is a small one clicked often (stage, unstage…): no notification
    /// when it works.
    pub quiet: bool,
    /// `busy` is git running in another window in this repository (this tab came from there).
    pub busy_elsewhere: bool,
    pub error: Option<String>,
    pub notice: Option<(String, Instant)>,
    pub console: Vec<Ran>,
}

impl RepoTab {
    pub fn open(ctx: &egui::Context, id: String, root: PathBuf) -> Result<RepoTab, String> {
        let git_dir =
            git::git_dir(&root).ok_or_else(|| tr!("error.not_repo", path = root.display()))?;
        let name = root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| root.display().to_string());
        let (tx, rx) = channel();
        let mut t = RepoTab {
            id,
            log_view: crate::prefs::saved_log_view(),
            diff_opts: crate::diff::saved_opts(),
            root,
            git_dir,
            name,
            tx,
            rx,
            ctx: ctx.clone(),
            commit_tab: View::Changes,
            show_commit: true,
            git_tab: View::History,
            show_git: true,
            show_term: false,
            term: Default::default(),
            editors: vec![],
            status: None,
            status_err: None,
            status_running: false,
            status_again: false,
            last_refresh: Instant::now(),
            refs: Refs::default(),
            log: vec![],
            graph: vec![],
            log_limit: 1000,
            log_gen: 0,
            log_loading: false,
            log_loaded: false,
            log_branch: Some("HEAD".into()),
            log_filter: String::new(),
            sel_commit: None,
            detail: None,
            sel_change: None,
            worktree_list: None,
            commit_checks: Default::default(),
            excluded_blocks: Default::default(),
            sel_file: None,
            sel_stash: None,
            merge: None,
            log_path: None,
            log_authors: vec![],
            log_dates: DateRange::Any,
            log_since: String::new(),
            log_until: String::new(),
            log_regex: false,
            log_case: false,
            log_typed: None,
            authors: vec![],
            authors_loaded: false,
            sel_commit2: None,
            compare: None,
            compare_loading: false,
            compare_path: None,
            scroll_to_commit: None,
            blame: None,
            blame_loading: false,
            merge_loading: None,
            stash_files: vec![],
            sel_stash_file: None,
            diff_key: None,
            diff: None,
            diff_err: None,
            message: String::new(),
            amend: false,
            signoff: false,
            run_hooks: true,
            identity: String::new(),
            busy: None,
            quiet: false,
            busy_elsewhere: false,
            error: None,
            notice: None,
            console: vec![],
        };
        t.refresh();
        let root = t.root.clone();
        t.spawn(move || Msg::Identity(git::identity(&root)));
        Ok(t)
    }

    fn spawn(&self, f: impl FnOnce() -> Msg + Send + 'static) {
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(f());
            ctx.request_repaint();
        });
    }

    // ---- loading ----------------------------------------------------------------------------

    /// Status and refs (and the history, if it was loaded).
    pub fn refresh(&mut self) {
        self.last_refresh = Instant::now();
        self.worktree_list = None;
        self.refresh_status();
        let root = self.root.clone();
        self.spawn(move || Msg::Refs(git::refs(&root)));
        if self.log_loaded || self.log_shown() {
            self.load_log();
        }
    }

    pub fn refresh_status(&mut self) {
        if self.status_running {
            self.status_again = true;
            return;
        }
        self.status_running = true;
        let (root, gd) = (self.root.clone(), self.git_dir.clone());
        self.spawn(move || Msg::Status(git::status(&root, &gd)));
        crate::tile::publish_soon();
    }

    pub fn load_log(&mut self) {
        self.log_gen += 1;
        self.log_loading = true;
        self.log_loaded = true;
        let (root, generation, limit) = (self.root.clone(), self.log_gen, self.log_limit);
        let revs: Vec<String> = self.log_branch.iter().cloned().collect();
        let q = self.log_query();
        self.spawn(move || Msg::Log(generation, git::log(&root, &revs, limit, &q)));
    }

    pub fn log_query(&self) -> git::LogQuery {
        let custom = |s: &str| Some(s.trim().to_owned()).filter(|s| !s.is_empty());
        let (since, until) = match self.log_dates {
            DateRange::Any => (None, None),
            DateRange::Custom => (custom(&self.log_since), custom(&self.log_until)),
            r => (r.since().map(str::to_owned), None),
        };
        git::LogQuery {
            authors: self.log_authors.clone(),
            since,
            until,
            path: self.log_path.clone(),
            text: self.log_filter.clone(),
            regex: self.log_regex,
            case: self.log_case,
            date_order: crate::prefs::log_view().date_order,
        }
    }

    /// Read the authors once, for the author filter.
    pub fn load_authors(&mut self) {
        if std::mem::replace(&mut self.authors_loaded, true) {
            return;
        }
        let root = self.root.clone();
        self.spawn(move || Msg::Authors(git::authors(&root)));
    }

    /// The web pages of the repository: the remote of the current branch's upstream, else
    /// `origin`, else the first remote.
    pub fn web(&self) -> Option<crate::web::Web> {
        self.web_remote().map(|r| r.1)
    }

    /// The remote whose pages to open: the current branch's upstream remote, then origin,
    /// then any other, the first whose host is known.
    fn web_remote(&self) -> Option<(&str, crate::web::Web)> {
        let up = self
            .refs
            .local()
            .find(|b| b.head)
            .and_then(|b| b.upstream.clone());
        let by_up = up.and_then(|u| {
            self.refs
                .urls
                .iter()
                .filter(|(n, _)| u.starts_with(&format!("{n}/")))
                .max_by_key(|(n, _)| n.len())
        });
        let origin = self.refs.urls.iter().find(|(n, _)| n == "origin");
        by_up
            .into_iter()
            .chain(origin)
            .chain(self.refs.urls.iter())
            .find_map(|(n, u)| crate::web::from_remote(u).map(|w| (n.as_str(), w)))
    }

    /// The name of a branch on the web page's remote: a remote branch of that remote without
    /// the remote's name, a local branch by its upstream there.
    pub fn web_branch(&self, name: &str) -> Option<String> {
        let (remote, _) = self.web_remote()?;
        let b = self.refs.branches.iter().find(|b| b.name == name)?;
        let full = if b.remote {
            name.to_owned()
        } else {
            b.upstream.clone()?
        };
        full.strip_prefix(&format!("{remote}/")).map(str::to_owned)
    }

    /// Typing in the search box: read the history again once the typing stops.
    pub fn poll_typed(&mut self) {
        if let Some(t) = self.log_typed {
            let wait = std::time::Duration::from_millis(400);
            if t.elapsed() >= wait {
                self.log_typed = None;
                self.load_log();
            } else {
                self.ctx.request_repaint_after(wait - t.elapsed());
            }
        }
    }

    pub fn select_commit(&mut self, hash: &str) {
        if self.sel_commit.as_deref() == Some(hash) {
            return;
        }
        self.sel_commit = Some(hash.to_owned());
        self.detail = None;
        self.sel_change = None;
        let (root, h) = (self.root.clone(), hash.to_owned());
        self.spawn(move || {
            let d = git::commit_detail(&root, &h);
            Msg::Detail(h, d)
        });
    }

    /// The Git window shows the log.
    pub fn log_shown(&self) -> bool {
        self.show_git && self.git_tab == View::History
    }

    /// Show `key` in the editor area: in its tab when it has one, else in the preview tab
    /// (the unpinned one, replaced), else in a new tab.
    pub fn show_diff(&mut self, key: DiffKey) {
        if !self.editors.iter().any(|e| e.key == key) {
            match self.editors.iter_mut().find(|e| !e.pinned) {
                Some(e) => e.key = key.clone(),
                None => self.editors.push(EditorTab {
                    key: key.clone(),
                    pinned: false,
                }),
            }
        }
        self.load_diff(key);
    }

    /// Keep the diff shown in a tab of its own (double click, Show Diff).
    pub fn pin_diff(&mut self) {
        let k = self.diff_key.clone();
        if let Some(e) = self.editors.iter_mut().find(|e| Some(&e.key) == k.as_ref()) {
            e.pinned = true;
        }
    }

    /// Close an editor tab; the one next to it is shown.
    pub fn close_editor(&mut self, i: usize) {
        if i >= self.editors.len() {
            return;
        }
        let shown = self.diff_key.as_ref() == Some(&self.editors[i].key);
        self.editors.remove(i);
        if shown {
            match self
                .editors
                .get(i.min(self.editors.len().saturating_sub(1)))
                .cloned()
            {
                Some(e) => self.load_diff(e.key),
                None => {
                    self.diff_key = None;
                    self.diff = None;
                    self.diff_err = None;
                }
            }
        }
    }

    pub fn load_diff(&mut self, key: DiffKey) {
        self.diff_key = Some(key.clone());
        self.diff_err = None;
        let root = self.root.clone();
        let entry = match &key {
            DiffKey::Work { path, .. } => self
                .status
                .as_ref()
                .and_then(|s| s.files.iter().find(|f| &f.path == path).cloned()),
            _ => None,
        };
        self.spawn(move || {
            let r = match &key {
                DiffKey::Work { staged, .. } => match entry {
                    Some(f) => git::file_diff(&root, &f, *staged),
                    None => Ok(String::new()),
                },
                DiffKey::Commit { hash, path, orig } => {
                    git::commit_file_diff(&root, hash, path, orig.as_deref())
                }
                DiffKey::Stash(i) => git::stash_diff(&root, *i),
                DiffKey::Range {
                    from,
                    to,
                    path,
                    orig,
                } => git::range_diff(&root, from, to.as_deref(), path, orig.as_deref()),
            };
            Msg::Diff(key, r)
        });
    }

    pub fn select_file(&mut self, path: &str, staged: bool) {
        self.merge = None;
        self.merge_loading = None;
        self.sel_file = Some((path.to_owned(), staged));
        self.show_diff(DiffKey::Work {
            path: path.to_owned(),
            staged,
        });
    }

    /// History of one file (`None` = of the whole repository).
    pub fn file_history(&mut self, path: Option<String>) {
        self.blame = None;
        self.blame_loading = false;
        if self.log_path != path || !self.log_loaded {
            self.log_path = path;
            self.log_branch = None;
            self.load_log();
        }
    }

    /// Compare `from` with `to` (`None` = the working tree); `path` = the file to show first.
    pub fn open_compare(&mut self, from: String, to: Option<String>, path: Option<String>) {
        let root = self.root.clone();
        self.blame = None;
        self.compare = None;
        self.compare_loading = true;
        self.compare_path = path.clone();
        self.diff = None;
        self.diff_key = None;
        self.spawn(move || {
            Msg::Compare(crate::compare::load(
                &root,
                &from,
                to.as_deref(),
                path.as_deref(),
            ))
        });
    }

    /// Show the diff of the `i`th file of the comparison.
    pub fn compare_file(&mut self, i: usize) {
        let Some(c) = &mut self.compare else { return };
        let Some(f) = c.files.get(i) else { return };
        c.sel = Some(i);
        let k = DiffKey::Range {
            from: c.from.clone(),
            to: c.to.clone(),
            path: f.path.clone(),
            orig: f.orig.clone(),
        };
        self.show_diff(k);
    }

    /// Blame of `path` in the working tree (`rev` = None) or at a commit.
    pub fn open_blame(&mut self, rev: Option<String>, path: &str) {
        let (root, p) = (self.root.clone(), path.to_owned());
        self.blame = None;
        self.blame_loading = true;
        self.spawn(move || Msg::Blame(crate::blame::load(&root, rev.as_deref(), &p)));
    }

    /// Opens the merge editor on a conflicted file.
    pub fn open_merge(&mut self, path: &str) {
        let root = self.root.clone();
        let p = path.to_owned();
        let rebase =
            self.status.as_ref().and_then(|s| s.in_progress) == Some(git::InProgress::Rebase);
        self.merge = None;
        self.merge_loading = Some(p.clone());
        self.sel_file = Some((p.clone(), false));
        self.spawn(move || {
            let m = crate::merge::load(&root, &p, rebase);
            Msg::Merge(p, m)
        });
    }

    pub fn select_stash(&mut self, i: usize) {
        self.sel_stash = Some(i);
        self.sel_stash_file = None;
        self.stash_files = git::stash_files(&self.root, i);
        self.show_diff(DiffKey::Stash(i));
    }

    /// Show one file of the selected stash (`None` = the whole stash).
    pub fn select_stash_file(&mut self, f: Option<usize>) {
        let Some(i) = self.sel_stash else { return };
        self.sel_stash_file = f;
        match f.and_then(|f| self.stash_files.get(f)) {
            Some((c, rev)) => self.show_diff(DiffKey::Commit {
                hash: rev.clone(),
                path: c.path.clone(),
                orig: c.orig.clone(),
            }),
            None => self.show_diff(DiffKey::Stash(i)),
        }
    }

    pub fn set_amend(&mut self, on: bool) {
        self.amend = on;
        if on && self.message.trim().is_empty() {
            let root = self.root.clone();
            self.spawn(move || Msg::LastMessage(git::last_message(&root)));
        }
    }

    // ---- operations -------------------------------------------------------------------------

    /// Run an operation that changes the repository (one at a time).
    pub fn op(
        &mut self,
        label: String,
        after: After,
        f: impl FnOnce(&mut Runner) -> Result<String, String> + Send + 'static,
    ) {
        if self.busy.is_some() {
            return;
        }
        self.busy = Some(label.clone());
        self.error = None;
        let root = self.root.clone();
        let quiet = std::mem::take(&mut self.quiet);
        self.spawn(move || {
            // known to the window until it ends (progress window; the window, the tab cannot be
            // closed nor the tab moved meanwhile)
            let job = crate::jobs::begin(&label, &root);
            let mut r = Runner { root, ran: vec![] };
            let result = f(&mut r);
            // the notification first: the window may leave as soon as no job runs
            if !(quiet && result.is_ok()) {
                crate::jobs::notify_end(&label, &job.repo, &result, job.stopping());
            }
            crate::jobs::end(&job);
            Msg::Op {
                label,
                result,
                ran: r.ran,
                after,
            }
        });
    }

    /// Shorthand: one git command.
    pub fn git_op(&mut self, label: String, args: Vec<String>) {
        self.op(label, After::Nothing, move |r| {
            r.git(&args.iter().map(String::as_str).collect::<Vec<_>>())
        });
    }

    /// Apply results from the workers. Call every frame.
    pub fn poll(&mut self) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Status(r) => {
                    self.status_running = false;
                    match r {
                        Ok(s) => {
                            self.status = Some(s);
                            self.status_err = None;
                        }
                        Err(e) => self.status_err = Some(e),
                    }
                    self.after_status();
                    if std::mem::take(&mut self.status_again) {
                        self.refresh_status();
                    }
                }
                Msg::Refs(r) => {
                    if let Ok(r) = r {
                        // a stash came or went: stash@{i} may now name another one, so what
                        // was shown of the selected one is dropped
                        let key = |v: &[git::Stash]| -> Vec<(i64, String)> {
                            v.iter().map(|s| (s.time, s.message.clone())).collect()
                        };
                        if self.sel_stash.is_some() && key(&self.refs.stashes) != key(&r.stashes) {
                            self.sel_stash = None;
                            self.sel_stash_file = None;
                            self.stash_files.clear();
                            let stash_diff = match &self.diff_key {
                                Some(DiffKey::Stash(_)) => true,
                                Some(DiffKey::Commit { hash, .. }) => hash.starts_with("stash@"),
                                _ => false,
                            };
                            if stash_diff {
                                self.diff_key = None;
                                self.diff = None;
                            }
                        }
                        self.refs = r;
                    }
                }
                Msg::Log(g, r) => {
                    if g == self.log_gen {
                        self.log_loading = false;
                        match r {
                            Ok(v) => {
                                // a selected commit that a rewrite took away is gone
                                let gone = |h: &Option<String>, old: &[git::Commit]| {
                                    h.as_ref().is_some_and(|h| {
                                        old.iter().any(|c| &c.hash == h)
                                            && !v.iter().any(|c| &c.hash == h)
                                    })
                                };
                                if gone(&self.sel_commit2, &self.log) {
                                    self.sel_commit2 = None;
                                }
                                if gone(&self.sel_commit, &self.log) {
                                    self.sel_commit = None;
                                    self.detail = None;
                                    self.sel_change = None;
                                    if matches!(self.diff_key, Some(DiffKey::Commit { .. })) {
                                        self.diff = None;
                                        self.diff_key = None;
                                    }
                                }
                                self.graph = graph::layout(&v);
                                self.log = v;
                            }
                            Err(e) => self.error = Some(e),
                        }
                    }
                }
                Msg::Authors(a) => self.authors = a,
                Msg::Detail(h, r) => {
                    if self.sel_commit.as_deref() == Some(h.as_str()) {
                        match r {
                            Ok(d) => {
                                // only in a file's history: show that file (OpenGit selects
                                // no file of a commit by itself)
                                let Some(pick) = self.log_path.as_ref().and_then(|p| {
                                    d.files
                                        .iter()
                                        .position(|c| &c.path == p || c.orig.as_ref() == Some(p))
                                }) else {
                                    self.detail = Some(d);
                                    continue;
                                };
                                let first =
                                    d.files.get(pick).map(|c| (c.path.clone(), c.orig.clone()));
                                self.detail = Some(d);
                                if let Some((path, orig)) = first {
                                    self.sel_change = Some(pick);
                                    self.show_diff(DiffKey::Commit {
                                        hash: h,
                                        path,
                                        orig,
                                    });
                                }
                            }
                            Err(e) => self.error = Some(e),
                        }
                    }
                }
                Msg::Diff(k, r) => {
                    if self.diff_key.as_ref() == Some(&k) {
                        match r {
                            Ok(text) => {
                                let d = Diff::parse(&text);
                                self.diff = Some((text, d));
                                self.diff_err = None;
                            }
                            Err(e) => {
                                self.diff = None;
                                self.diff_err = Some(e);
                            }
                        }
                    }
                }
                Msg::Op {
                    label,
                    result,
                    ran,
                    after,
                } => {
                    self.busy = None;
                    self.console.extend(ran);
                    if self.console.len() > 500 {
                        let n = self.console.len() - 500;
                        self.console.drain(..n);
                    }
                    match result {
                        Ok(_) => {
                            self.notice = Some((tr!("notice.done", what = label), Instant::now()));
                            if after == After::Committed {
                                self.message.clear();
                                self.amend = false;
                                self.excluded_blocks.clear();
                            }
                        }
                        // stopped on conflicts: not an error, the Conflicts dialog takes over
                        // (git's words stay in the Console)
                        Err(e) if e.contains("CONFLICT") => {}
                        Err(e) => self.error = Some(e),
                    }
                    self.refresh();
                }
                Msg::Identity(s) => self.identity = s,
                Msg::Merge(p, m) => {
                    if self.merge_loading.as_deref() == Some(p.as_str()) {
                        self.merge_loading = None;
                        match m {
                            Ok(m) => self.merge = Some(m),
                            Err(e) => self.error = Some(e),
                        }
                    }
                }
                Msg::Compare(c) => {
                    if self.compare_loading {
                        self.compare_loading = false;
                        match c {
                            Ok(c) => {
                                let pick = self.compare_path.take().and_then(|p| {
                                    c.files
                                        .iter()
                                        .position(|f| f.path == p || f.orig.as_ref() == Some(&p))
                                });
                                let only = pick.is_none() && c.files.len() == 1;
                                self.compare = Some(c);
                                if let Some(i) = pick.or(only.then_some(0)) {
                                    self.compare_file(i);
                                }
                            }
                            Err(e) => self.error = Some(e),
                        }
                    }
                }
                Msg::Blame(b) => {
                    if self.blame_loading {
                        self.blame_loading = false;
                        match b {
                            Ok(b) => self.blame = Some(b),
                            Err(e) => self.error = Some(e),
                        }
                    }
                }
                Msg::LastMessage(m) => {
                    if self.amend && self.message.trim().is_empty() {
                        self.message = m;
                    }
                }
            }
        }
        if self
            .notice
            .as_ref()
            .is_some_and(|(_, t)| t.elapsed() > Duration::from_secs(4))
        {
            self.notice = None;
        }
    }

    /// The status changed: keep the selected file and its diff in step.
    fn after_status(&mut self) {
        let Some((path, staged)) = self.sel_file.clone() else {
            return;
        };
        let no_staging = true;
        let still = self.files().any(|f| {
            f.path == path
                && if no_staging {
                    true
                } else if staged {
                    f.staged()
                } else {
                    f.unstaged() || f.kind != git::Kind::Changed
                }
        });
        let other = self.files().find(|f| f.path == path).map(|f| f.staged());
        if still {
            // the editor follows the file when it shows it
            if let Some(old) = self.diff_key.clone()
                && matches!(&old, DiffKey::Work { path: p, .. } if *p == path)
            {
                let k = DiffKey::Work { path, staged };
                for e in self.editors.iter_mut().filter(|e| e.key == old) {
                    e.key = k.clone();
                }
                self.load_diff(k);
            }
        } else if let Some(s) = other {
            // staged / unstaged entirely: follow the file to the other list
            self.select_file(&path, s);
        } else {
            self.sel_file = None;
            if matches!(self.diff_key, Some(DiffKey::Work { .. })) {
                self.diff_key = None;
                self.diff = None;
            }
        }
    }

    /// Without the staging area: whether the file goes into the next commit.
    pub fn checked(&self, f: &FileEntry) -> bool {
        self.commit_checks
            .get(&f.path)
            .copied()
            .unwrap_or(f.kind == git::Kind::Changed)
    }

    /// A file's check box: checked, unchecked, or some of its blocks only (None).
    pub fn check_state(&self, f: &FileEntry) -> Option<bool> {
        if !self.checked(f) {
            Some(false)
        } else if self
            .excluded_blocks
            .get(&f.path)
            .is_some_and(|e| !e.is_empty())
        {
            None
        } else {
            Some(true)
        }
    }

    /// Check or uncheck a whole file.
    pub fn set_checked(&mut self, path: &str, v: bool) {
        self.commit_checks.insert(path.to_owned(), v);
        self.excluded_blocks.remove(path);
    }

    /// A block's check box, as OpenGit's `toggledHunk`: on an unchecked file it checks the
    /// file with that block only; leaving every block out unchecks the file.
    pub fn toggle_block(&mut self, path: &str, key: u64, all: &[u64]) {
        let Some(f) = self.files().find(|f| f.path == path).cloned() else {
            return;
        };
        if !self.checked(&f) {
            self.commit_checks.insert(path.to_owned(), true);
            let ex: std::collections::HashSet<u64> =
                all.iter().copied().filter(|k| *k != key).collect();
            self.excluded_blocks.insert(path.to_owned(), ex);
            return;
        }
        let ex = self.excluded_blocks.entry(path.to_owned()).or_default();
        if !ex.remove(&key) {
            ex.insert(key);
        }
        if all.iter().all(|k| ex.contains(k)) {
            self.set_checked(path, false);
        } else if ex.is_empty() {
            self.excluded_blocks.remove(path);
        }
    }

    pub fn files(&self) -> impl Iterator<Item = &FileEntry> {
        self.status.iter().flat_map(|s| s.files.iter())
    }

    pub fn branch_label(&self) -> String {
        match &self.status {
            Some(s) => match &s.branch {
                Some(b) => b.clone(),
                None => s
                    .oid
                    .as_deref()
                    .map(|o| format!("{} ({})", &o[..o.len().min(8)], tr!("branch.detached")))
                    .unwrap_or_default(),
            },
            None => String::new(),
        }
    }

    pub fn change_count(&self) -> usize {
        let mut seen = std::collections::HashSet::new();
        self.files()
            .filter(|f| seen.insert(f.path.as_str()))
            .count()
    }

    pub fn path(&self) -> &Path {
        &self.root
    }
}
