//! One WGit window: a tab per repository in the title bar, menus, dialogs.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use egui::{Key, Modifiers, RichText, Ui, vec2};
use w11ui::dnd::{Dnd, DndEvent};
use w11ui::icons::Icon;
use w11ui::tabdrag::{Outcome, TabDrag};
use w11ui::tabs::{TabEvent, TabIcon};
use w11ui::textinput::TextInput;
use w11ui::{GlobalMenu, MenuItem};

use crate::git;
use crate::ops::{self, GitAct};
use crate::repo::{RepoTab, View};
use crate::session::{self, WindowTabs};
use crate::views::{self, UiAct};

const TAB_MIME: &str = "application/x-wgit-tab";

enum Kind {
    Welcome,
    Repo(Box<RepoTab>),
}

struct Tab {
    id: String,
    kind: Kind,
}

impl Tab {
    fn path(&self) -> Option<&Path> {
        match &self.kind {
            Kind::Repo(r) => Some(r.path()),
            Kind::Welcome => None,
        }
    }
}

#[derive(Clone, Debug)]
enum Act {
    NewTab,
    NewWindow,
    Open,
    Clone,
    Init,
    OpenPath(PathBuf),
    CloseTab(usize),
    CloseActive,
    NextTab(i32),
    Quit,
    About,
    Refresh,
    View(View),
    FocusCommit,
    Terminal,
    ToggleTerminal,
    /// Show the next file with conflicts in Changes.
    NextConflict,
    CreatePatch,
    ApplyPatchFile,
    ApplyPatchClip,
    Worktrees,
    Remotes,
    /// The repository's page on its host.
    OpenWeb,
    Ui(UiAct),
}

/// Work done off the UI thread for the app itself (not for a repository tab).
enum Job {
    /// A patch was made: copy it, or ask where to save it (as `name`).
    Patch {
        tab: String,
        copy: bool,
        name: String,
    },
    /// The clipboard was read, to apply it as a patch.
    Clip { tab: String },
}

#[derive(Clone, Debug)]
enum Pick {
    Open,
    Init,
    CloneDir,
    /// A file or folder to filter History by.
    LogPath {
        tab: String,
    },
    /// Where to save a patch.
    PatchSave {
        tab: String,
        patch: String,
    },
    PatchApply {
        tab: String,
    },
    /// The folder of a new worktree.
    WorktreeDir,
}

/// What the file dialog asks for.
enum PickMode {
    Dir,
    File,
    Save(String),
}

#[derive(Clone, Debug)]
enum PromptKind {
    NewBranch { from: Option<String> },
    RenameBranch(String),
    DeleteBranch(String),
    NewTag { at: String },
    Stash,
    StashBranch(usize),
    Reword(String),
    GoTo,
    CheckoutRev,
}

struct Prompt {
    tab: String,
    kind: PromptKind,
    title: String,
    text: String,
    value: Option<String>,
    value2: Option<(String, String)>,
    check: Option<(String, bool)>,
    yes: String,
    focus: bool,
}

struct CloneDlg {
    url: String,
    parent: String,
    running: Option<Receiver<Result<PathBuf, String>>>,
    error: Option<String>,
}

enum Dialog {
    Prompt(Prompt),
    Confirm {
        tab: String,
        title: String,
        text: String,
        yes: String,
        act: GitAct,
    },
    Clone(CloneDlg),
    Message {
        title: String,
        text: String,
    },
    Rebase(crate::rebase_dlg::RebaseDlg),
    Worktrees(crate::manage::WorktreeDlg),
    Remotes(crate::manage::RemoteDlg),
    CreatePatch(crate::manage::CreatePatchDlg),
    ApplyPatch(crate::manage::ApplyPatchDlg),
    /// IntelliJ's Conflicts dialog for a repository tab: `sel` is the chosen file.
    Conflicts {
        tab: String,
        sel: usize,
    },
}

pub struct App {
    /// receives the folders of a later `wgit FOLDER…`
    instance: Option<w11ui::instance::Instance>,
    tabs: Vec<Tab>,
    active: usize,
    next_id: u64,
    dnd: Option<Dnd>,
    tabdrag: TabDrag,
    ti: Option<TextInput>,
    menu: Option<GlobalMenu<Act>>,
    pending: Vec<Act>,
    dialog: Option<Dialog>,
    about: bool,
    picker: Option<(w11ui::filechooser::Pending, Pick)>,
    /// For opening file dialogs outside `ui()`.
    egui_ctx: egui::Context,
    /// Main window, for opening file dialogs as its child.
    window: Option<w11ui::filechooser::WindowRef>,
    job: Option<(Receiver<Result<String, String>>, Job)>,
    saved: Option<WindowTabs>,
    recent: Vec<String>,
    first_frame: bool,
    was_focused: bool,
    last_title: String,
    /// Conflicted files per repository tab when last seen, to open the Conflicts dialog
    /// when conflicts appear.
    conflicts_seen: std::collections::HashMap<String, usize>,
    /// The terminals of tab `.0`, offered to another window while the tab is dragged.
    offer: Option<(String, crate::term::handoff::Offer)>,
    /// Closing while terminals are on their way to another window: hidden since then.
    waiting_handoff: Option<Instant>,
    /// Closed (the window or a tab) while git was working: the dialog about it.
    close_blocked: Option<CloseWhat>,
    /// Stop and close was chosen there: close it once git has stopped.
    close_after_stop: Option<CloseWhat>,
    /// Closing it was chosen although programs run in its terminals: not asked again.
    close_confirmed: Option<CloseWhat>,
    /// Stop asked for a local git command: asked again first.
    confirm_stop: Option<String>,
    /// Jobs of other windows whose progress window was closed here.
    others_hidden: std::collections::HashSet<String>,
    /// Closing with git of torn off tabs still running here: hidden until it ends.
    waiting_moved: bool,
}

/// What a close was for, when git kept it from closing.
#[derive(Clone, PartialEq)]
enum CloseWhat {
    Window,
    /// The tab with this id.
    Tab(String),
}

/// Drag payload of a repository tab: its folder, then (when its terminals go along) the socket
/// they are offered on, on a line of its own. A wgit that knows only the folder reads line one.
fn tab_payload(path: &str, sock: Option<&Path>) -> String {
    match sock {
        Some(s) => format!("{path}\n{}", s.display()),
        None => path.to_owned(),
    }
}

fn split_payload(p: &str) -> (&str, Option<&Path>) {
    match p.rsplit_once('\n') {
        Some((path, sock)) if sock.ends_with(".sock") => (path, Some(Path::new(sock))),
        _ => (p, None),
    }
}

impl App {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        paths: Vec<PathBuf>,
        restore: bool,
        take: Option<PathBuf>,
    ) -> Self {
        let ctx = &cc.egui_ctx;
        w11ui::style::install(ctx, &w11ui::style::Options::default());
        let instance = match w11ui::instance::Instance::listen(crate::APP_ID, ctx) {
            Ok(i) => Some(i),
            Err(e) => {
                eprintln!("instance: {e}");
                None
            }
        };
        let mut app = App {
            instance,
            tabs: vec![],
            active: 0,
            next_id: 1,
            dnd: None,
            tabdrag: TabDrag::new(TAB_MIME),
            ti: None,
            menu: GlobalMenu::start(ctx).ok(),
            pending: vec![],
            dialog: None,
            about: false,
            picker: None,
            egui_ctx: ctx.clone(),
            window: None,
            job: None,
            saved: None,
            recent: session::recent(),
            first_frame: true,
            was_focused: true,
            last_title: String::new(),
            conflicts_seen: Default::default(),
            offer: None,
            waiting_handoff: None,
            close_blocked: None,
            close_after_stop: None,
            close_confirmed: None,
            confirm_stop: None,
            others_hidden: Default::default(),
            waiting_moved: false,
        };
        let mut active = 0;
        let mut list = paths;
        if list.is_empty() && restore {
            let prev = session::take_previous();
            active = prev.active;
            list = prev.tabs.into_iter().map(PathBuf::from).collect();
        }
        for p in list {
            app.open_path(ctx, &p, false);
        }
        if app.tabs.is_empty() {
            app.new_welcome(usize::MAX);
        }
        app.active = active.min(app.tabs.len() - 1);
        if let Some(sock) = take {
            let i = app.active;
            app.take_terminals(ctx, i, &sock);
        }
        app
    }

    /// A progress window for each git job that runs longer than 300 ms: what, in which
    /// repository, the command, git's progress, how long, and Stop (git's Ctrl+C).
    /// The jobs this window shows: its own, and those of other windows in a repository open
    /// here (a tab torn off from there).
    fn job_views(&self) -> Vec<crate::jobs::View> {
        crate::jobs::views()
            .into_iter()
            .filter(|v| v.own().is_some() || self.tabs.iter().any(|t| t.path() == Some(v.root.as_path())))
            .collect()
    }

    fn job_windows(&mut self, ctx: &egui::Context) {
        let views = self.job_views();
        // jobs of other windows this one shows (a torn off tab): the tab is busy meanwhile
        self.sync_other_jobs(&views);
        if views.is_empty() {
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(200));
        for j in views {
            if j.hidden(&self.others_hidden) || j.secs == 0 && j.own().is_some_and(|o| o.started.elapsed() < Duration::from_millis(300)) {
                continue;
            }
            let (pct, line, cmd) = (j.percent, j.line.clone(), j.cmd.clone());
            let stopping = j.stopping;
            let mut stop = false;
            let open = w11ui::chrome::dialog_window(
                ctx,
                &format!("job{}", j.key),
                &j.label,
                [460.0, 210.0],
                |ui| {
                    w11ui::chrome::dialog_body(
                        ui,
                        |ui| {
                            ui.label(RichText::new(&j.label).strong());
                            ui.label(tr!("note.in_repo", repo = j.repo));
                            ui.add_space(8.0);
                            let bar = egui::ProgressBar::new(pct.unwrap_or(0.0))
                                .desired_height(3.0)
                                .corner_radius(2.0);
                            ui.add(if pct.is_none() { bar.animate(true) } else { bar });
                            ui.add_space(6.0);
                            let weak = w11ui::tokens::colors(ui.visuals()).text_secondary;
                            if !line.is_empty() {
                                ui.add(egui::Label::new(&line).truncate());
                            }
                            ui.add(egui::Label::new(RichText::new(&cmd).color(weak).monospace()).truncate());
                            let secs = j.secs;
                            ui.label(
                                RichText::new(tr!("job.elapsed", t = format!("{}:{:02}", secs / 60, secs % 60)))
                                    .color(weak),
                            );
                        },
                        |ui| {
                            if stopping {
                                ui.label(tr!("job.stopping"));
                            } else if ui
                                .add(w11ui::button::standard(tr!("job.stop")).dialog())
                                .clicked()
                            {
                                stop = true;
                            }
                        },
                    );
                },
            );
            if stop {
                // asked first, always: one may change one's mind
                self.confirm_stop = Some(j.key.clone());
            }
            // closing it only hides it: git goes on
            if !open {
                match j.own() {
                    Some(o) => o.hidden.store(true, std::sync::atomic::Ordering::Relaxed),
                    None => {
                        self.others_hidden.insert(j.key.clone());
                    }
                }
            }
        }
    }

    /// A repository tab whose git runs in another window (the tab was torn off from there, or
    /// the repository is open there too): busy meanwhile, no second git; refreshed when it ends.
    fn sync_other_jobs(&mut self, views: &[crate::jobs::View]) {
        for t in &mut self.tabs {
            let Kind::Repo(r) = &mut t.kind else { continue };
            let other = views.iter().find(|v| v.own().is_none() && v.root == r.root);
            match other {
                Some(v) if r.busy.is_none() || r.busy_elsewhere => {
                    r.busy = Some(v.label.clone());
                    r.busy_elsewhere = true;
                }
                None if r.busy_elsewhere => {
                    r.busy = None;
                    r.busy_elsewhere = false;
                    r.refresh();
                }
                _ => {}
            }
        }
    }

    /// Stop is asked first, always: what stopping does (nothing changes for fetch / push /
    /// clone; a local command can be left half done, as with Ctrl+C in a terminal).
    fn confirm_stop_dialog(&mut self, ctx: &egui::Context) {
        let Some(key) = self.confirm_stop.clone() else { return };
        let Some(j) = self.job_views().into_iter().find(|v| v.key == key) else {
            self.confirm_stop = None;
            return;
        };
        let (mut yes, mut no) = (false, false);
        let open = w11ui::chrome::dialog_window(
            ctx,
            "confirm_stop",
            &tr!("job.stop_title"),
            [w11ui::tokens::DIALOG_W, 170.0],
            |ui| {
                w11ui::chrome::dialog_body(
                    ui,
                    |ui| {
                        let text = if j.network {
                            tr!("job.stop_network", what = j.label, cmd = j.cmd)
                        } else {
                            tr!("job.stop_local", what = j.label, cmd = j.cmd)
                        };
                        ui.add(egui::Label::new(text).wrap());
                    },
                    |ui| {
                        if ui.add(w11ui::button::standard(tr!("job.keep")).dialog()).clicked() {
                            no = true;
                        }
                        if ui.add(w11ui::button::danger(tr!("job.stop")).dialog()).clicked() {
                            yes = true;
                        }
                    },
                );
            },
        );
        if yes {
            j.stop();
        }
        if yes || no || !open {
            self.confirm_stop = None;
        }
    }

    /// The git jobs that keep `what` from closing: those of its tabs (also when git runs in
    /// the window the tab came from).
    fn blocking_jobs(&self, what: &CloseWhat) -> Vec<crate::jobs::View> {
        let all = self.job_views();
        match what {
            CloseWhat::Window => all,
            CloseWhat::Tab(id) => {
                let root = self.tabs.iter().find(|t| &t.id == id).and_then(|t| t.path());
                all.into_iter().filter(|j| Some(j.root.as_path()) == root).collect()
            }
        }
    }

    /// Programs running in terminals (htop, `git push`…) that `what` would end: (repository,
    /// program).
    fn blocking_terms(&self, what: &CloseWhat) -> Vec<(String, String)> {
        let mut out = vec![];
        for t in &self.tabs {
            if let CloseWhat::Tab(id) = what
                && &t.id != id
            {
                continue;
            }
            let Kind::Repo(r) = &t.kind else { continue };
            let name = r.root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            for p in r.term.running() {
                out.push((name.clone(), p));
            }
        }
        out
    }

    /// The dialog of a close (of the window or of a tab) while git was working or a program
    /// runs in a terminal: what runs and what stopping each would do; the choice is the
    /// user's: let it run, or stop it (git's Ctrl+C; the terminals are ended) and close.
    fn close_blocked_dialog(&mut self, ctx: &egui::Context) {
        let Some(what) = self.close_blocked.clone() else { return };
        let running = self.blocking_jobs(&what);
        let terms = if self.close_confirmed.as_ref() == Some(&what) { vec![] } else { self.blocking_terms(&what) };
        if running.is_empty() && terms.is_empty() {
            self.close_blocked = None;
            return;
        }
        let stopping = self.close_after_stop.is_some();
        let git = !running.is_empty();
        let (mut keep, mut stop) = (false, false);
        let net = running.iter().any(|j| j.network);
        let local = running.iter().any(|j| !j.network);
        let h = 150.0
            + 24.0 * running.len().min(6) as f32
            + 44.0 * (net as u8 + local as u8) as f32
            + if terms.is_empty() { 0.0 } else { 50.0 + 20.0 * terms.len().min(6) as f32 };
        let open = w11ui::chrome::dialog_window(
            ctx,
            "close_blocked",
            &if git { tr!("job.busy_title") } else { tr!("term.close_running_title") },
            [w11ui::tokens::DIALOG_W + 40.0, h],
            |ui| {
                w11ui::chrome::dialog_body(
                    ui,
                    |ui| {
                        let weak = w11ui::tokens::colors(ui.visuals()).text_secondary;
                        if stopping {
                            ui.horizontal(|ui| {
                                ui.add(egui::Spinner::new().size(w11ui::tokens::ICON_SM));
                                ui.label(tr!("job.closing_after_stop"));
                            });
                        } else if git {
                            ui.add(egui::Label::new(tr!("job.busy_text")).wrap());
                        }
                        ui.add_space(4.0);
                        for j in running.iter().take(6) {
                            let pct = j
                                .percent
                                .map(|p| format!(" {}%", (p * 100.0).floor() as u32))
                                .unwrap_or_default();
                            ui.horizontal(|ui| {
                                ui.add(egui::Spinner::new().size(w11ui::tokens::ICON_SM));
                                ui.add(egui::Label::new(format!("{} ({}){pct}", j.label, j.repo)).truncate());
                            });
                        }
                        // what stopping does, once for each kind of command running
                        if git {
                            ui.add_space(4.0);
                        }
                        if net {
                            ui.add(egui::Label::new(RichText::new(tr!("job.if_stopped_network")).color(weak)).wrap());
                        }
                        if local {
                            ui.add(egui::Label::new(RichText::new(tr!("job.if_stopped_local")).color(weak)).wrap());
                        }
                        if !terms.is_empty() {
                            if git {
                                ui.add_space(6.0);
                            }
                            ui.add(egui::Label::new(tr!("term.window_running")).wrap());
                            for (repo, prog) in &terms {
                                ui.add(
                                    egui::Label::new(RichText::new(format!("{prog}  ({repo})")).monospace())
                                        .truncate(),
                                );
                            }
                        }
                    },
                    |ui| {
                        if stopping {
                            return;
                        }
                        // right to left: the safe choice at the edge (where Cancel is)
                        let label = if git { tr!("job.keep") } else { tr!("term.keep_open") };
                        if ui.add(w11ui::button::standard(label).dialog()).clicked() {
                            keep = true;
                        }
                        let label = if git { tr!("job.stop_close") } else { tr!("term.close_anyway") };
                        if ui.add(w11ui::button::danger(label).dialog()).clicked() {
                            stop = true;
                        }
                    },
                );
            },
        );
        if stop {
            for j in &running {
                j.stop();
            }
            // the terminals are not asked about again
            self.close_confirmed = Some(what.clone());
            self.close_after_stop = Some(what);
        } else if (keep || !open) && !stopping {
            self.close_blocked = None;
        }
        ctx.request_repaint_after(Duration::from_millis(200));
    }

    /// Stop and close was chosen: close once git has stopped.
    fn close_after_stop(&mut self, ctx: &egui::Context) -> bool {
        let Some(what) = self.close_after_stop.clone() else { return false };
        if !self.blocking_jobs(&what).is_empty() {
            ctx.request_repaint_after(Duration::from_millis(100));
            return false;
        }
        self.close_after_stop = None;
        self.close_blocked = None;
        self.close_confirmed = None;
        match what {
            CloseWhat::Window => true,
            CloseWhat::Tab(id) => {
                if let Some(i) = self.tabs.iter().position(|t| t.id == id) {
                    self.remove_tab(ctx, i);
                }
                false
            }
        }
    }

    /// The terminals offered at `sock` go to the repository tab `i`.
    fn take_terminals(&mut self, ctx: &egui::Context, i: usize, sock: &Path) {
        let Some(Tab {
            kind: Kind::Repo(r),
            ..
        }) = self.tabs.get_mut(i)
        else {
            return;
        };
        match r.term.take(ctx, sock) {
            Ok(shown) => {
                if shown && !r.show_term {
                    r.show_term = true;
                    r.term.opened();
                }
            }
            Err(e) => eprintln!("terminals of the moved tab: {e}"),
        }
    }

    /// Offer the terminals of tab `id` (if it has running ones): the socket, or `None`.
    fn offer_terminals(&mut self, id: &str) -> Option<PathBuf> {
        if let Some((oid, o)) = self.offer.take() {
            if oid == id {
                let p = o.path.clone();
                self.offer = Some((oid, o));
                return Some(p);
            }
            o.cancel();
        }
        let Some(Kind::Repo(r)) = self.tabs.iter().find(|t| t.id == id).map(|t| &t.kind) else {
            return None;
        };
        match r.term.offer(r.show_term)? {
            Ok(o) => {
                let p = o.path.clone();
                self.offer = Some((id.to_owned(), o));
                Some(p)
            }
            Err(e) => {
                eprintln!("terminals of the moved tab: {e}");
                None
            }
        }
    }

    fn new_id(&mut self) -> String {
        self.next_id += 1;
        format!("t{}", self.next_id)
    }

    fn new_welcome(&mut self, at: usize) {
        let id = self.new_id();
        let at = at.min(self.tabs.len());
        self.tabs.insert(
            at,
            Tab {
                id,
                kind: Kind::Welcome,
            },
        );
        self.active = at;
    }

    fn active_repo(&mut self) -> Option<&mut RepoTab> {
        match self.tabs.get_mut(self.active).map(|t| &mut t.kind) {
            Some(Kind::Repo(r)) => Some(r),
            _ => None,
        }
    }

    fn repo_by_id(&mut self, id: &str) -> Option<&mut RepoTab> {
        self.tabs
            .iter_mut()
            .find(|t| t.id == id)
            .and_then(|t| match &mut t.kind {
                Kind::Repo(r) => Some(r.as_mut()),
                Kind::Welcome => None,
            })
    }

    /// Open the repository containing `path`: switch to it if it is open already; replace the
    /// current tab if it is the start page (`here`), otherwise add a tab.
    fn open_path(&mut self, ctx: &egui::Context, path: &Path, here: bool) -> bool {
        let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        let Some(root) = git::toplevel(&path) else {
            if here || !self.tabs.is_empty() {
                self.dialog = Some(Dialog::Message {
                    title: tr!("error.title"),
                    text: tr!("error.not_repo", path = path.display()),
                });
            }
            session::remove_recent(&path.to_string_lossy());
            self.recent = session::recent();
            return false;
        };
        if let Some(i) = self
            .tabs
            .iter()
            .position(|t| t.path() == Some(root.as_path()))
        {
            self.active = i;
            return true;
        }
        let id = self.new_id();
        match RepoTab::open(ctx, id.clone(), root.clone()) {
            Ok(r) => {
                let tab = Tab {
                    id,
                    kind: Kind::Repo(Box::new(r)),
                };
                let replace = here
                    && matches!(
                        self.tabs.get(self.active).map(|t| &t.kind),
                        Some(Kind::Welcome)
                    );
                if replace {
                    self.tabs[self.active] = tab;
                } else {
                    let at = (self.active + 1).min(self.tabs.len());
                    self.tabs.insert(at, tab);
                    self.active = at;
                }
                session::add_recent(&root.to_string_lossy());
                self.recent = session::recent();
                true
            }
            Err(e) => {
                self.dialog = Some(Dialog::Message {
                    title: tr!("error.title"),
                    text: e,
                });
                false
            }
        }
    }

    fn close_tab(&mut self, ctx: &egui::Context, i: usize) {
        if i >= self.tabs.len() {
            return;
        }
        // git running in it, or a program in one of its terminals: the dialog says what runs
        // and lets one choose
        let what = CloseWhat::Tab(self.tabs[i].id.clone());
        if !self.blocking_jobs(&what).is_empty() || !self.blocking_terms(&what).is_empty()
        {
            self.close_blocked = Some(what);
            return;
        }
        self.remove_tab(ctx, i);
    }

    /// Take the tab away, no questions (asked before, or it moved to another window).
    fn remove_tab(&mut self, ctx: &egui::Context, i: usize) {
        if i >= self.tabs.len() {
            return;
        }
        self.tabs.remove(i);
        if self.tabs.is_empty() {
            self.save_session();
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if self.active > i || self.active >= self.tabs.len() {
            self.active = self.active.saturating_sub(1);
        }
    }

    fn save_session(&mut self) {
        let w = WindowTabs {
            tabs: self
                .tabs
                .iter()
                .filter_map(|t| t.path())
                .map(|p| p.to_string_lossy().into_owned())
                .collect(),
            active: self.active,
        };
        if self.saved.as_ref() != Some(&w) {
            session::save_window(&w);
            self.saved = Some(w);
        }
    }

    fn pick_folder(&mut self, title: &str, pick: Pick) {
        self.pick(title, PickMode::Dir, None, pick);
    }

    /// Ask for a folder or file through `w11ui::filechooser` (the desktop's dialog over
    /// xdg-desktop-portal, w11ui's own without a portal); `poll_picker` takes the answer.
    fn pick(&mut self, title: &str, mode: PickMode, start: Option<PathBuf>, pick: Pick) {
        use w11ui::filechooser::FileChooser;
        let start = start.unwrap_or_else(|| {
            self.active_repo()
                .map(|r| r.path().to_path_buf())
                .unwrap_or_else(home)
        });
        let fc = match mode {
            PickMode::Dir => FileChooser::folder().directory(&start),
            PickMode::File if start.is_file() => FileChooser::open().path(&start),
            PickMode::File => FileChooser::open().directory(&start),
            PickMode::Save(name) => FileChooser::save().path(&start.join(name)),
        };
        let fc = fc.title(title).remember("wgit");
        self.picker = Some((fc.spawn(&self.egui_ctx, self.window), pick));
    }

    fn start_job(&mut self, job: Job, f: impl FnOnce() -> Result<String, String> + Send + 'static) {
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let _ = tx.send(f());
        });
        self.job = Some((rx, job));
    }

    fn poll_job(&mut self, ctx: &egui::Context) {
        let Some((rx, _)) = &self.job else { return };
        let r = match rx.try_recv() {
            Ok(r) => r,
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(100));
                return;
            }
            Err(_) => Err(tr!("error.title")),
        };
        let Some((_, job)) = self.job.take() else {
            return;
        };
        match (job, r) {
            (
                Job::Patch {
                    tab, copy: true, ..
                },
                Ok(patch),
            ) => {
                ctx.copy_text(patch);
                if let Some(r) = self.repo_by_id(&tab) {
                    r.notice = Some((tr!("patch.copied"), std::time::Instant::now()));
                }
            }
            (
                Job::Patch {
                    tab,
                    copy: false,
                    name,
                },
                Ok(patch),
            ) => {
                let start = self.repo_by_id(&tab).map(|r| r.root.clone());
                self.pick(
                    &tr!("patch.save_title"),
                    PickMode::Save(name),
                    start,
                    Pick::PatchSave { tab, patch },
                );
            }
            (Job::Clip { tab }, Ok(text)) => {
                let source = if text.is_empty() {
                    tr!("patch.clipboard_empty")
                } else {
                    tr!("patch.from_clipboard")
                };
                self.apply_patch_dialog(tab, text, source);
            }
            (_, Err(e)) => {
                self.dialog = Some(Dialog::Message {
                    title: tr!("patch.create_title"),
                    text: e,
                })
            }
        }
    }

    fn changes_patch(&mut self, tab: String, files: Vec<(String, bool)>, copy: bool) {
        let Some(r) = self.repo_by_id(&tab) else {
            return;
        };
        let root = r.root.clone();
        let name = match files.as_slice() {
            [(p, _)] => format!("{}.patch", p.rsplit('/').next().unwrap_or(p)),
            _ => "changes.patch".into(),
        };
        self.start_job(Job::Patch { tab, copy, name }, move || {
            crate::patch::from_changes(&root, &files)
        });
    }

    fn apply_patch_dialog(&mut self, tab: String, text: String, source: String) {
        let Some(r) = self.repo_by_id(&tab) else {
            return;
        };
        let root = r.root.clone();
        self.dialog = Some(Dialog::ApplyPatch(crate::manage::ApplyPatchDlg::new(
            tab, root, text, source,
        )));
    }

    fn open_web(&mut self, target: views::WebTarget) {
        let Some(r) = self.active_repo() else { return };
        let Some(w) = r.web() else { return };
        let url = match target {
            views::WebTarget::Repo => w.base.clone(),
            views::WebTarget::Commit(h) => w.commit(&h),
            views::WebTarget::Branch(b) => match r.web_branch(&b) {
                Some(b) => w.branch(&b),
                None => return,
            },
            views::WebTarget::File { rev, path } => w.file(&rev, &path),
        };
        open_external(Path::new(&url));
    }

    fn poll_picker(&mut self, ctx: &egui::Context) {
        let Some((dlg, _)) = &mut self.picker else {
            return;
        };
        let Some(out) = dlg.poll(ctx) else { return };
        let Some((_, pick)) = self.picker.take() else {
            return;
        };
        let w11ui::filechooser::Outcome::Accepted(sel) = out else {
            return;
        };
        let Some(p) = sel.paths.into_iter().next() else {
            return;
        };
        match pick {
            Pick::Open => {
                if git::toplevel(&p).is_none() {
                    self.dialog = Some(Dialog::Message {
                        title: tr!("error.title"),
                        text: tr!("error.not_repo_init", path = p.display()),
                    });
                } else {
                    self.open_path(ctx, &p, true);
                }
            }
            Pick::Init => match git::git(&p, &["init"]) {
                Ok(_) => {
                    self.open_path(ctx, &p, true);
                }
                Err(e) => {
                    self.dialog = Some(Dialog::Message {
                        title: tr!("error.title"),
                        text: e,
                    })
                }
            },
            Pick::CloneDir => {
                if let Some(Dialog::Clone(c)) = &mut self.dialog {
                    c.parent = p.to_string_lossy().into_owned();
                }
            }
            Pick::LogPath { tab } => {
                if let Some(r) = self.repo_by_id(&tab) {
                    match p.strip_prefix(&r.root) {
                        Ok(rel) => {
                            let rel = rel.to_string_lossy().into_owned();
                            r.log_path = Some(rel).filter(|s| !s.is_empty());
                            r.load_log();
                        }
                        Err(_) => {
                            let text = tr!("error.outside_repo", path = p.display());
                            self.dialog = Some(Dialog::Message {
                                title: tr!("error.title"),
                                text,
                            });
                        }
                    }
                }
            }
            Pick::PatchSave { tab, patch } => {
                let text = match std::fs::write(&p, patch) {
                    Ok(()) => tr!("patch.saved", path = p.display()),
                    Err(e) => e.to_string(),
                };
                let _ = tab;
                self.dialog = Some(Dialog::Message {
                    title: tr!("patch.create_title"),
                    text,
                });
            }
            Pick::PatchApply { tab } => match std::fs::read_to_string(&p) {
                Ok(text) => self.apply_patch_dialog(tab, text, p.display().to_string()),
                Err(e) => {
                    self.dialog = Some(Dialog::Message {
                        title: tr!("error.title"),
                        text: e.to_string(),
                    })
                }
            },
            Pick::WorktreeDir => {
                if let Some(Dialog::Worktrees(w)) = &mut self.dialog {
                    w.new_path = p.to_string_lossy().into_owned();
                }
            }
        }
    }

    // ---- actions ----------------------------------------------------------------------------

    fn run(&mut self, ctx: &egui::Context, a: Act) {
        match a {
            Act::NewTab => self.new_welcome(self.tabs.len()),
            Act::NewWindow => {
                spawn_window(&["--new-window"]);
            }
            Act::Open => self.pick_folder(&tr!("dialog.open_title"), Pick::Open),
            Act::Init => self.pick_folder(&tr!("dialog.init_title"), Pick::Init),
            Act::Clone => {
                let parent = [home().join("code"), home().join("Projects"), home()]
                    .into_iter()
                    .find(|p| p.is_dir())
                    .unwrap_or_else(home);
                self.dialog = Some(Dialog::Clone(CloneDlg {
                    url: String::new(),
                    parent: parent.to_string_lossy().into_owned(),
                    running: None,
                    error: None,
                }));
            }
            Act::OpenPath(p) => {
                self.open_path(ctx, &p, true);
            }
            Act::CloseTab(i) => self.close_tab(ctx, i),
            Act::CloseActive => self.close_tab(ctx, self.active),
            Act::NextTab(d) => {
                let n = self.tabs.len() as i32;
                self.active = (self.active as i32 + d).rem_euclid(n) as usize;
            }
            Act::Quit => {
                self.save_session();
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Act::About => self.about = true,
            Act::Refresh => {
                if let Some(r) = self.active_repo() {
                    r.refresh();
                }
            }
            Act::View(v) => {
                if let Some(r) = self.active_repo() {
                    views::toggle_view(r, v);
                }
            }
            Act::FocusCommit => {
                if let Some(r) = self.active_repo() {
                    views::set_view(r, View::Changes);
                    ctx.memory_mut(|m| m.request_focus(views::message_id()));
                }
            }
            Act::NextConflict => {
                if let Some(r) = self.active_repo() {
                    let list: Vec<String> = r
                        .files()
                        .filter(|f| f.kind == crate::git::Kind::Conflict)
                        .map(|f| f.path.clone())
                        .collect();
                    let at = r
                        .sel_file
                        .as_ref()
                        .and_then(|(p, _)| list.iter().position(|x| x == p));
                    let next = at.map_or(0, |i| (i + 1) % list.len().max(1));
                    if let Some(p) = list.get(next).cloned() {
                        views::set_view(r, View::Changes);
                        r.select_file(&p, false);
                        r.open_merge(&p);
                    }
                }
            }
            Act::CreatePatch => {
                let Some(t) = self.tabs.get(self.active).map(|t| t.id.clone()) else {
                    return;
                };
                let Some(r) = self.active_repo() else { return };
                let files: Vec<(String, bool, bool)> = r
                    .files()
                    .filter(|f| f.kind != crate::git::Kind::Conflict)
                    .map(|f| (f.path.clone(), f.kind == crate::git::Kind::Untracked, true))
                    .fold(vec![], |mut v: Vec<(String, bool, bool)>, f| {
                        if !v.iter().any(|x| x.0 == f.0) {
                            v.push(f);
                        }
                        v
                    });
                self.dialog = Some(Dialog::CreatePatch(crate::manage::CreatePatchDlg {
                    tab: t,
                    files,
                }));
            }
            Act::ApplyPatchFile => {
                let Some(t) = self.tabs.get(self.active).map(|t| t.id.clone()) else {
                    return;
                };
                let start = self.active_repo().map(|r| r.root.clone());
                self.pick(
                    &tr!("patch.open_title"),
                    PickMode::File,
                    start,
                    Pick::PatchApply { tab: t },
                );
            }
            Act::ApplyPatchClip => {
                let Some(t) = self.tabs.get(self.active).map(|t| t.id.clone()) else {
                    return;
                };
                self.start_job(Job::Clip { tab: t }, || {
                    Ok(crate::patch::clipboard().unwrap_or_default())
                });
            }
            Act::Worktrees => {
                let Some(t) = self.tabs.get(self.active).map(|t| t.id.clone()) else {
                    return;
                };
                let Some(r) = self.active_repo() else { return };
                let root = r.root.clone();
                self.dialog = Some(Dialog::Worktrees(crate::manage::WorktreeDlg::new(t, root)));
            }
            Act::Remotes => {
                let Some(t) = self.tabs.get(self.active).map(|t| t.id.clone()) else {
                    return;
                };
                let Some(r) = self.active_repo() else { return };
                let root = r.root.clone();
                self.dialog = Some(Dialog::Remotes(crate::manage::RemoteDlg::new(t, root)));
            }
            Act::OpenWeb => self.open_web(views::WebTarget::Repo),
            Act::ToggleTerminal => {
                if let Some(r) = self.active_repo() {
                    views::toggle_terminal(r);
                }
            }
            Act::Terminal => {
                if let Some(r) = self.active_repo() {
                    open_terminal(&r.root.clone());
                }
            }
            Act::Ui(u) => self.ui_act(ctx, u),
        }
    }

    fn ui_act(&mut self, ctx: &egui::Context, u: UiAct) {
        let Some(tab) = self.tabs.get(self.active).map(|t| t.id.clone()) else {
            return;
        };
        let prompt = |kind: PromptKind,
                      title: String,
                      text: String,
                      value: Option<String>,
                      check: Option<(String, bool)>,
                      yes: String| {
            Some(Dialog::Prompt(Prompt {
                tab: tab.clone(),
                kind,
                title,
                text,
                value,
                value2: None,
                check,
                yes,
                focus: true,
            }))
        };
        match u {
            UiAct::Git(act) => {
                if let Some((title, text, yes)) = act.confirm() {
                    self.dialog = Some(Dialog::Confirm {
                        tab,
                        title,
                        text,
                        yes,
                        act,
                    });
                } else if let Some(r) = self.active_repo() {
                    ops::run(r, act);
                }
            }
            UiAct::NewBranch { from } => {
                let text = match &from {
                    Some(f) => tr!("dialog.new_branch_from", name = ops::short(f)),
                    None => tr!("dialog.new_branch_head"),
                };
                self.dialog = prompt(
                    PromptKind::NewBranch { from },
                    tr!("dialog.new_branch"),
                    text,
                    Some(String::new()),
                    Some((tr!("dialog.checkout"), true)),
                    tr!("dialog.create"),
                );
            }
            UiAct::RenameBranch(b) => {
                self.dialog = prompt(
                    PromptKind::RenameBranch(b.clone()),
                    tr!("dialog.rename_branch"),
                    tr!("dialog.rename_text", name = b),
                    Some(b),
                    None,
                    tr!("dialog.rename"),
                );
            }
            UiAct::DeleteBranch(b) => {
                self.dialog = prompt(
                    PromptKind::DeleteBranch(b.clone()),
                    tr!("dialog.delete_branch"),
                    tr!("dialog.delete_branch_text", name = b),
                    None,
                    Some((tr!("dialog.force_delete"), false)),
                    tr!("confirm.delete"),
                );
            }
            UiAct::NewTag { at } => {
                let text = tr!("dialog.new_tag_text", hash = ops::short(&at));
                let mut p = Prompt {
                    tab,
                    kind: PromptKind::NewTag { at },
                    title: tr!("dialog.new_tag"),
                    text,
                    value: Some(String::new()),
                    value2: Some((tr!("dialog.tag_message"), String::new())),
                    check: None,
                    yes: tr!("dialog.create"),
                    focus: true,
                };
                p.focus = true;
                self.dialog = Some(Dialog::Prompt(p));
            }
            UiAct::Stash => {
                self.dialog = prompt(
                    PromptKind::Stash,
                    tr!("dialog.stash"),
                    tr!("dialog.stash_text"),
                    Some(String::new()),
                    Some((tr!("dialog.include_untracked"), true)),
                    tr!("dialog.stash_button"),
                );
            }
            UiAct::StashBranch(i) => {
                self.dialog = prompt(
                    PromptKind::StashBranch(i),
                    tr!("dialog.new_branch"),
                    tr!("dialog.stash_branch_text", n = i),
                    Some(String::new()),
                    None,
                    tr!("dialog.create"),
                );
            }
            UiAct::Reword(hash) => {
                let Some(r) = self.active_repo() else { return };
                let msg =
                    git::git(&r.root, &["log", "-1", "--format=%B", &hash]).unwrap_or_default();
                self.dialog = Some(Dialog::Prompt(Prompt {
                    tab,
                    kind: PromptKind::Reword(hash.clone()),
                    title: tr!("dialog.reword"),
                    text: tr!("dialog.reword_text", hash = ops::short(&hash)),
                    value: None,
                    value2: Some((tr!("dialog.message"), msg.trim_end().to_owned())),
                    check: None,
                    yes: tr!("dialog.reword_button"),
                    focus: true,
                }));
            }
            UiAct::Fixup { hash, squash } => {
                let Some(r) = self.active_repo() else { return };
                let subject =
                    git::git(&r.root, &["log", "-1", "--format=%s", &hash]).unwrap_or_default();
                let kind = if squash { "squash" } else { "fixup" };
                r.message = format!("{kind}! {}", subject.trim());
                views::set_view(r, View::Changes);
                ctx.memory_mut(|m| m.request_focus(views::message_id()));
            }
            UiAct::RebaseFrom(hash) => {
                let Some(r) = self.active_repo() else { return };
                match crate::rewrite::plan(&r.root, &hash) {
                    Ok((base, entries)) => {
                        self.dialog = Some(Dialog::Rebase(crate::rebase_dlg::RebaseDlg::new(
                            tab, base, entries,
                        )))
                    }
                    Err(e) => {
                        self.dialog = Some(Dialog::Message {
                            title: tr!("rebase.title"),
                            text: e,
                        })
                    }
                }
            }
            UiAct::GoTo(h) => self.go_to(h),
            UiAct::CheckoutRevPrompt => {
                self.dialog = prompt(
                    PromptKind::CheckoutRev,
                    tr!("branch.checkout_rev_title"),
                    tr!("branch.checkout_rev_text"),
                    Some(String::new()),
                    None,
                    tr!("menu.checkout"),
                );
            }
            UiAct::GoToPrompt => {
                self.dialog = prompt(
                    PromptKind::GoTo,
                    tr!("dialog.go_to"),
                    tr!("dialog.go_to_text"),
                    Some(String::new()),
                    None,
                    tr!("dialog.go"),
                );
            }
            UiAct::Compare { from, to, path } => {
                if let Some(r) = self.active_repo() {
                    // "HEAD" reads better as the branch it is on
                    let head = r.refs.local().find(|b| b.head).map(|b| b.name.clone());
                    let from = match (from.as_str(), head) {
                        ("HEAD", Some(h)) => h,
                        _ => from,
                    };
                    r.open_compare(from, to, path);
                }
            }
            UiAct::PickLogPath { folder } => {
                let start = self.active_repo().map(|r| r.root.clone());
                let (title, mode) = if folder {
                    (tr!("log.pick_folder"), PickMode::Dir)
                } else {
                    (tr!("log.pick_file"), PickMode::File)
                };
                self.pick(&title, mode, start, Pick::LogPath { tab });
            }
            UiAct::Open(p) => open_external(&p),
            UiAct::ShowInFolder(p) => show_in_folder(&p),
            UiAct::FileHistory(p) => {
                if let Some(r) = self.active_repo() {
                    r.file_history(p);
                    views::set_view(r, View::History);
                }
            }
            UiAct::Blame { rev, path } => {
                if let Some(r) = self.active_repo() {
                    r.open_blame(rev, &path);
                }
            }
            UiAct::Merge(p) => {
                if let Some(r) = self.active_repo() {
                    views::set_view(r, View::Changes);
                    r.open_merge(&p);
                }
            }
            UiAct::Terminal(p) => open_terminal(&p),
            UiAct::Copy(s) => ctx.copy_text(s),
            UiAct::ShowDiff(p) => {
                if let Some(r) = self.active_repo() {
                    r.select_file(&p, false);
                    r.pin_diff();
                }
            }
            UiAct::OpenRepo(p) => {
                self.open_path(ctx, &p, false);
            }
            UiAct::Worktrees => self.pending.push(Act::Worktrees),
            UiAct::FocusCommit => self.pending.push(Act::FocusCommit),
            UiAct::Conflicts => self.open_conflicts(),
            UiAct::CommitPatch {
                hash,
                subject,
                copy,
            } => {
                let Some(r) = self.active_repo() else { return };
                let root = r.root.clone();
                let name = crate::patch::commit_file_name(&subject);
                self.start_job(Job::Patch { tab, copy, name }, move || {
                    crate::patch::from_commit(&root, &hash)
                });
            }
            UiAct::ChangesPatch { files, copy } => self.changes_patch(tab, files, copy),
            UiAct::OpenWeb(t) => self.open_web(t),
        }
    }

    /// Select a commit in History of the active repository and bring it into view.
    fn go_to(&mut self, hash: String) {
        if let Some(r) = self.active_repo() {
            r.compare = None;
            r.blame = None;
            views::set_view(r, View::History);
            r.sel_commit2 = None;
            r.select_commit(&hash);
            r.scroll_to_commit = Some(hash);
        }
    }

    fn finish_prompt(&mut self, p: Prompt) {
        let v = p.value.clone().unwrap_or_default().trim().to_owned();
        let check = p.check.as_ref().is_some_and(|c| c.1);
        let act = match p.kind {
            PromptKind::NewBranch { from } => GitAct::CreateBranch {
                name: v,
                from,
                checkout: check,
            },
            PromptKind::RenameBranch(from) => GitAct::RenameBranch { from, to: v },
            PromptKind::DeleteBranch(name) => GitAct::DeleteBranch { name, force: check },
            PromptKind::NewTag { at } => GitAct::Tag {
                name: v,
                at,
                message: p.value2.map(|x| x.1).unwrap_or_default(),
            },
            PromptKind::Stash => GitAct::StashPush {
                message: v,
                untracked: check,
            },
            PromptKind::StashBranch(index) => GitAct::StashBranch { index, name: v },
            PromptKind::Reword(hash) => {
                let message = p.value2.map(|x| x.1).unwrap_or_default();
                if message.trim().is_empty() {
                    return;
                }
                GitAct::RewriteOne {
                    hash,
                    action: crate::rewrite::Action::Reword,
                    message: Some(message),
                }
            }
            PromptKind::CheckoutRev => GitAct::Checkout(v.trim().to_owned()),
            PromptKind::GoTo => {
                let tab = p.tab.clone();
                let Some(r) = self.repo_by_id(&tab) else {
                    return;
                };
                let spec = format!("{v}^{{commit}}");
                match git::git(&r.root, &["rev-parse", "--verify", "-q", &spec]) {
                    Ok(h) => self.go_to(h.trim().to_owned()),
                    Err(_) => {
                        self.dialog = Some(Dialog::Message {
                            title: tr!("dialog.go_to"),
                            text: tr!("dialog.go_to_none", what = v),
                        })
                    }
                }
                return;
            }
        };
        if let Some(r) = self.repo_by_id(&p.tab) {
            ops::run(r, act);
        }
    }

    // ---- tabs between windows ---------------------------------------------------------------

    fn tab_outcome(&mut self, ctx: &egui::Context, o: Outcome) {
        match o {
            Outcome::Received { at, payload } => {
                let before = self.tabs.len();
                let (path, sock) = split_payload(&payload);
                if path.is_empty() {
                    self.new_welcome(at);
                } else {
                    let keep = self.active;
                    self.active = at.min(self.tabs.len()).saturating_sub(1);
                    if self.open_path(ctx, Path::new(path), false) {
                        // its terminals come along (also into a tab of it open here already)
                        if let Some(s) = sock {
                            let i = self.active;
                            self.take_terminals(ctx, i, s);
                        }
                    } else {
                        self.active = keep;
                    }
                    // `open_path` inserts after the active tab: put it where it was dropped
                    if self.tabs.len() > before {
                        let i = self.active;
                        let to = at.min(self.tabs.len() - 1);
                        let t = self.tabs.remove(i);
                        self.tabs.insert(to, t);
                        self.active = to;
                    }
                }
            }
            Outcome::Reorder { id, to } => {
                // dropped back here: its terminals stay
                if let Some((oid, o)) = self.offer.take() {
                    if oid == id {
                        o.cancel();
                    } else {
                        self.offer = Some((oid, o));
                    }
                }
                if let Some(from) = self.tabs.iter().position(|t| t.id == id) {
                    let to = w11ui::tabdrag::reorder_target(from, to, self.tabs.len());
                    let t = self.tabs.remove(from);
                    self.tabs.insert(to.min(self.tabs.len()), t);
                    self.active = to.min(self.tabs.len() - 1);
                }
            }
            Outcome::Gone { id } => {
                // the other window takes the terminals (the offer hands them over)
                if self.offer.as_ref().is_some_and(|(oid, _)| *oid == id) {
                    self.offer = None;
                }
                if let Some(i) = self.tabs.iter().position(|t| t.id == id) {
                    // its git (if any) goes on here; the other window shows it
                    if let Some(p) = self.tabs[i].path() {
                        crate::jobs::moved(p);
                    }
                    self.remove_tab(ctx, i);
                }
            }
            Outcome::Detach { id, .. } => {
                let Some(i) = self.tabs.iter().position(|t| t.id == id) else {
                    return;
                };
                if self.tabs.len() < 2 {
                    if let Some((_, o)) = self.offer.take() {
                        o.cancel();
                    }
                    return;
                }
                let path = self.tabs[i]
                    .path()
                    .map(|p| p.to_string_lossy().into_owned());
                let sock = self.offer_terminals(&id);
                let sock_s = sock.as_ref().map(|s| s.to_string_lossy().into_owned());
                let mut args = vec!["--new-window"];
                if let Some(s) = &sock_s {
                    args.extend([crate::TAKE_ARG, s.as_str()]);
                }
                if let Some(p) = &path {
                    args.push(p);
                }
                if spawn_window(&args) {
                    // the new window takes the terminals; until then they run here. Its git
                    // (if any) goes on here; the new window shows it
                    if let Some(p) = self.tabs[i].path() {
                        crate::jobs::moved(p);
                    }
                    self.offer = None;
                    self.remove_tab(ctx, i);
                } else if let Some((_, o)) = self.offer.take() {
                    o.cancel();
                }
            }
        }
    }

    fn handle_dnd(&mut self, ctx: &egui::Context) {
        let events = match &mut self.dnd {
            Some(d) => {
                self.tabdrag.accept(ctx, d);
                d.poll()
            }
            None => vec![],
        };
        let mut dropped: Vec<PathBuf> = vec![];
        for ev in events {
            match self.tabdrag.event(ctx, ev) {
                Ok(Some(o)) => self.tab_outcome(ctx, o),
                Ok(None) => {}
                Err(DndEvent::Drop { paths, .. }) => dropped.extend(paths),
                Err(_) => {}
            }
        }
        // the payload is made when the drag starts: the terminals are offered then
        let (tabs, offer) = (&self.tabs, &mut self.offer);
        let out = self.tabdrag.tick(ctx, self.dnd.as_mut(), |id| {
            let t = tabs.iter().find(|t| t.id == id)?;
            let path = t
                .path()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default();
            if let Some((_, o)) = offer.take() {
                o.cancel();
            }
            let sock = match &t.kind {
                Kind::Repo(r) => match r.term.offer(r.show_term) {
                    Some(Ok(o)) => {
                        let p = o.path.clone();
                        *offer = Some((id.to_owned(), o));
                        Some(p)
                    }
                    Some(Err(e)) => {
                        eprintln!("terminals of the moved tab: {e}");
                        None
                    }
                    None => None,
                },
                Kind::Welcome => None,
            };
            Some(tab_payload(&path, sock.as_deref()))
        });
        if let Some(o) = out {
            self.tab_outcome(ctx, o);
        }
        // folders dropped on the window: open them as repositories
        dropped.extend(ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .filter(|p| !p.as_os_str().is_empty())
                .collect::<Vec<_>>()
        }));
        for p in dropped {
            if p.is_dir() {
                self.open_path(ctx, &p, false);
            }
        }
    }

    // ---- title bar, menus -------------------------------------------------------------------

    /// The title bar: the main menu (≡), a w11ui tab for each open repository, the
    /// current branch; the rest drags the window.
    fn title_bar(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let info: Vec<(String, String, bool)> = self
            .tabs
            .iter()
            .map(|t| match &t.kind {
                Kind::Welcome => (tr!("tab.start"), tr!("tab.start"), false),
                Kind::Repo(r) => {
                    let branch = r.branch_label();
                    let tip = format!(
                        "{}\n{}",
                        r.root.display(),
                        if branch.is_empty() {
                            String::new()
                        } else {
                            tr!("tab.on_branch", name = branch)
                        }
                    );
                    (r.name.clone(), tip, r.change_count() > 0)
                }
            })
            .collect();
        let active = self.active;
        let drop_x = self.tabdrag.drop_x();
        let kinds: Vec<bool> = self
            .tabs
            .iter()
            .map(|t| matches!(t.kind, Kind::Welcome))
            .collect();
        let tabs_ref = &info;
        let strip = w11ui::chrome::title_bar(ui, "titlebar", |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            // the repositories, as w11ui tabs
            let tabs: Vec<w11ui::tabs::Tab<'_>> = tabs_ref
                .iter()
                .zip(&kinds)
                .map(|((title, tip, modified), welcome)| w11ui::tabs::Tab {
                    title,
                    tooltip: Some(tip),
                    icon: if *welcome {
                        TabIcon::Line(Icon::Home, None)
                    } else {
                        TabIcon::Folder
                    },
                    modified: *modified,
                })
                .collect();
            w11ui::tabs::tab_strip_ex(ui, &tabs, active, 80.0, drop_x)
        });
        self.tabdrag.after_strip(&ctx, &strip, self.dnd.is_some());
        for ev in strip.events {
            match ev {
                TabEvent::Select(i) => {
                    if i != self.active {
                        self.active = i.min(self.tabs.len().saturating_sub(1));
                        if let Some(r) = self.active_repo() {
                            r.refresh();
                        }
                    }
                }
                TabEvent::Close(i) => self.pending.push(Act::CloseTab(i)),
                TabEvent::New => self.pending.push(Act::NewTab),
                TabEvent::Move(from, to) => {
                    if from < self.tabs.len() && to < self.tabs.len() {
                        let t = self.tabs.remove(from);
                        self.tabs.insert(to, t);
                        self.active = to;
                    }
                }
                TabEvent::DragOut(i) => {
                    // (git running in it goes on here; the other window shows it and waits)
                    if let Some(id) = self.tabs.get(i).map(|t| t.id.clone())
                        && let Some(o) = self.tabdrag.begin(&ctx, self.dnd.as_ref(), id)
                    {
                        self.tab_outcome(&ctx, o);
                    }
                }
            }
        }
    }

    /// File, Git, View, Help: when Plasma's Global Menu does not show them.
    fn menu_bar(&mut self, ui: &mut Ui, items: &[MenuItem<Act>]) {
        let mut out = vec![];
        egui::Panel::top("menubar")
            .frame(
                egui::Frame::new()
                    .fill(ui.visuals().panel_fill)
                    .inner_margin(w11ui::tokens::margin_bar()),
            )
            .show_separator_line(false)
            .show(ui, |ui| {
                egui::MenuBar::new().ui(ui, |ui| {
                    for m in items {
                        ui.menu_button(m.label.replace('_', ""), |ui| {
                            w11ui::ctxmenu::begin(ui);
                            menu_entries(ui, &m.children, &mut out);
                        });
                    }
                });
            });
        self.pending.extend(out);
    }

    fn global_menu(&self) -> Vec<MenuItem<Act>> {
        let it = |label: String, a: Act, keys: &[&str], icon: &str| {
            let mut m = MenuItem::action(label, a);
            if !keys.is_empty() {
                m = m.shortcut(keys);
            }
            if !icon.is_empty() {
                m = m.icon(icon);
            }
            m
        };
        let repo = matches!(
            self.tabs.get(self.active).map(|t| &t.kind),
            Some(Kind::Repo(_))
        );
        let view = match self.tabs.get(self.active).map(|t| &t.kind) {
            Some(Kind::Repo(r)) => Some((r.show_commit, r.show_git, r.commit_tab, r.git_tab)),
            _ => None,
        };
        let r = match self.tabs.get(self.active).map(|t| &t.kind) {
            Some(Kind::Repo(r)) => Some(r),
            _ => None,
        };
        let progress = r
            .and_then(|r| r.status.as_ref())
            .and_then(|s| s.in_progress);
        let conflicts: Vec<String> = r
            .map(|r| {
                r.files()
                    .filter(|f| f.kind == crate::git::Kind::Conflict)
                    .map(|f| f.path.clone())
                    .collect()
            })
            .unwrap_or_default();
        let dirty = r.is_some_and(|r| r.files().next().is_some());
        let web_host = r.and_then(|r| r.web()).map(|w| w.host.name());
        let idle = progress.is_none();
        let gitact = |a: GitAct| Act::Ui(UiAct::Git(a));
        let mut merge_items = vec![];
        let mut rebase_items = vec![];
        if let Some(r) = r {
            for b in r.refs.branches.iter().filter(|b| !b.head) {
                let label = b.name.replace('_', "__");
                merge_items.push(MenuItem::action(
                    label.clone(),
                    gitact(GitAct::Merge(b.name.clone())),
                ));
                rebase_items.push(MenuItem::action(
                    label,
                    gitact(GitAct::Rebase(b.name.clone())),
                ));
            }
        }
        if merge_items.is_empty() {
            merge_items
                .push(MenuItem::action(tr!("menu.no_branches"), Act::Refresh).enabled(false));
            rebase_items
                .push(MenuItem::action(tr!("menu.no_branches"), Act::Refresh).enabled(false));
        }
        let verb = progress.map(|p| p.verb().to_string()).unwrap_or_default();
        let conflict_items = vec![
            it(
                tr!("menu.resolve_conflicts"),
                Act::Ui(UiAct::Conflicts),
                &[],
                "",
            )
            .enabled(!conflicts.is_empty()),
            it(tr!("menu.next_conflict"), Act::NextConflict, &[], "go-next")
                .enabled(!conflicts.is_empty()),
            MenuItem::separator(),
            it(
                tr!("menu.all_ours"),
                gitact(GitAct::Ours(conflicts.clone())),
                &[],
                "",
            )
            .enabled(!conflicts.is_empty()),
            it(
                tr!("menu.all_theirs"),
                gitact(GitAct::Theirs(conflicts.clone())),
                &[],
                "",
            )
            .enabled(!conflicts.is_empty()),
            MenuItem::separator(),
            it(
                tr!("menu.continue_op", op = verb),
                gitact(GitAct::Continue),
                &[],
                "go-next",
            )
            .enabled(progress.is_some() && conflicts.is_empty()),
            it(tr!("banner.skip"), gitact(GitAct::Skip), &[], "").enabled(matches!(
                progress,
                Some(
                    git::InProgress::Rebase | git::InProgress::CherryPick | git::InProgress::Revert
                )
            )),
            it(
                tr!("menu.abort_op", op = verb),
                gitact(GitAct::Abort),
                &[],
                "process-stop",
            )
            .enabled(progress.is_some()),
        ];
        let recent: Vec<MenuItem<Act>> = self
            .recent
            .iter()
            .map(|p| MenuItem::action(p.replace('_', "__"), Act::OpenPath(PathBuf::from(p))))
            .collect();
        let git = |a: GitAct| Act::Ui(UiAct::Git(a));
        let mut file = vec![
            it(
                tr!("menu.new_tab"),
                Act::NewTab,
                &["Control", "t"],
                "tab-new",
            ),
            it(
                tr!("menu.new_window"),
                Act::NewWindow,
                &["Control", "n"],
                "window-new",
            ),
            MenuItem::separator(),
            it(
                tr!("menu.open_repo"),
                Act::Open,
                &["Control", "o"],
                "document-open-folder",
            ),
            it(tr!("menu.clone_repo"), Act::Clone, &[], "vcs-pull"),
            it(tr!("menu.init_repo"), Act::Init, &[], "folder-new"),
        ];
        if !recent.is_empty() {
            file.push(MenuItem::submenu(tr!("menu.recent"), recent));
        }
        file.extend([
            MenuItem::separator(),
            it(
                tr!("menu.close_tab"),
                Act::CloseActive,
                &["Control", "w"],
                "tab-close",
            ),
            it(
                tr!("menu.quit"),
                Act::Quit,
                &["Control", "q"],
                "application-exit",
            ),
        ]);
        let mut gitmenu = vec![
            it(
                tr!("menu.commit"),
                Act::FocusCommit,
                &["Control", "k"],
                "vcs-commit",
            )
            .enabled(repo),
            MenuItem::separator(),
            it(tr!("bar.fetch"), git(GitAct::Fetch), &[], "vcs-pull").enabled(repo),
            it(
                tr!("bar.pull_merge"),
                git(GitAct::Pull { rebase: false }),
                &[],
                "vcs-pull",
            )
            .enabled(repo),
            it(
                tr!("bar.pull_rebase"),
                git(GitAct::Pull { rebase: true }),
                &[],
                "",
            )
            .enabled(repo),
            it(
                tr!("bar.push"),
                git(GitAct::Push { force: false }),
                &["Control", "Shift", "k"],
                "vcs-push",
            )
            .enabled(repo),
            it(
                tr!("bar.push_force"),
                git(GitAct::Push { force: true }),
                &[],
                "",
            )
            .enabled(repo),
            MenuItem::separator(),
            it(
                tr!("branch.new"),
                Act::Ui(UiAct::NewBranch { from: None }),
                &[],
                "vcs-branch",
            )
            .enabled(repo),
            it(tr!("bar.stash"), Act::Ui(UiAct::Stash), &[], "").enabled(repo),
            MenuItem::submenu(tr!("menu.merge_branch"), merge_items).enabled(repo && idle),
            MenuItem::submenu(tr!("menu.rebase_branch"), rebase_items).enabled(repo && idle),
            MenuItem::separator(),
            it(tr!("changes.stage_all"), git(GitAct::StageAll), &[], "").enabled(repo && dirty),
            it(tr!("changes.unstage_all"), git(GitAct::UnstageAll), &[], "").enabled(repo && dirty),
            it(
                tr!("menu.undo_commit"),
                git(GitAct::Reset {
                    to: "HEAD~1".into(),
                    mode: crate::ops::ResetMode::Soft,
                }),
                &[],
                "edit-undo",
            )
            .enabled(repo && idle),
            it(tr!("bar.push_tags"), git(GitAct::PushTags), &[], "").enabled(repo),
            MenuItem::separator(),
            it(tr!("menu.create_patch"), Act::CreatePatch, &[], "").enabled(repo && dirty),
            it(tr!("menu.apply_patch"), Act::ApplyPatchFile, &[], "").enabled(repo),
            it(tr!("menu.apply_patch_clip"), Act::ApplyPatchClip, &[], "").enabled(repo),
            MenuItem::separator(),
            it(tr!("menu.worktrees"), Act::Worktrees, &[], "").enabled(repo),
            it(tr!("menu.remotes"), Act::Remotes, &[], "").enabled(repo),
            MenuItem::separator(),
            MenuItem::submenu(tr!("menu.conflicts"), conflict_items)
                .enabled(repo && (progress.is_some() || !conflicts.is_empty())),
            MenuItem::separator(),
            it(tr!("menu.refresh"), Act::Refresh, &["F5"], "view-refresh").enabled(repo),
            it(
                tr!("menu.terminal"),
                Act::Terminal,
                &["Control", "Alt", "t"],
                "utilities-terminal",
            )
            .enabled(repo),
        ];
        // only where the remote's web pages are known
        if let Some(h) = web_host {
            let at = gitmenu
                .iter()
                .position(|m| m.label == tr!("menu.remotes"))
                .map_or(gitmenu.len(), |i| i + 1);
            gitmenu.insert(
                at,
                it(
                    tr!("menu.open_web", host = h),
                    Act::OpenWeb,
                    &[],
                    "internet-web-browser",
                ),
            );
        }
        // View › Tool Windows, as in IntelliJ: Commit (Alt+0), Git (Alt+9), Terminal (Alt+F12)
        let term_shown = matches!(
            self.tabs.get(self.active).map(|t| &t.kind),
            Some(Kind::Repo(r)) if r.show_term
        );
        let shown = |x: View| {
            view.is_some_and(|(c, g, ct, gt)| {
                if x.in_commit_window() {
                    c && ct == x
                } else {
                    g && gt == x
                }
            })
        };
        let v = |label: String, x: View, keys: &[&str]| {
            it(label, Act::View(x), keys, "")
                .enabled(repo)
                .checked(shown(x))
        };
        let viewmenu = vec![
            v(tr!("tw.commit"), View::Changes, &["Alt", "0"]),
            v(tr!("tw.stash"), View::Stashes, &[]),
            MenuItem::separator(),
            v(
                format!("Git: {}", tr!("tw.log")),
                View::History,
                &["Alt", "9"],
            ),
            v(format!("Git: {}", tr!("tw.console")), View::Console, &[]),
            v(
                format!("Git: {}", tr!("tw.worktrees")),
                View::Worktrees,
                &[],
            ),
            MenuItem::separator(),
            it(tr!("tw.terminal"), Act::ToggleTerminal, &["Alt", "F12"], "")
                .enabled(repo)
                .checked(term_shown),
        ];
        vec![
            MenuItem::submenu(tr!("menu.file"), file),
            MenuItem::submenu(tr!("menu.git"), gitmenu),
            MenuItem::submenu(tr!("menu.view"), viewmenu),
            MenuItem::submenu(
                tr!("menu.help"),
                vec![it(tr!("menu.about"), Act::About, &[], "help-about")],
            ),
        ]
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        let repo = matches!(
            self.tabs.get(self.active).map(|t| &t.kind),
            Some(Kind::Repo(_))
        );
        let mut acts = vec![];
        ctx.input_mut(|i| {
            let c = Modifiers::COMMAND;
            let cs = Modifiers::COMMAND | Modifiers::SHIFT;
            let mut k = |m: Modifiers, key: Key, a: Act| {
                if i.consume_key(m, key) {
                    acts.push(a);
                }
            };
            k(c, Key::T, Act::NewTab);
            k(c, Key::N, Act::NewWindow);
            k(c, Key::O, Act::Open);
            k(c, Key::W, Act::CloseActive);
            k(c, Key::Q, Act::Quit);
            k(cs, Key::Tab, Act::NextTab(-1));
            k(c, Key::Tab, Act::NextTab(1));
            k(c, Key::PageDown, Act::NextTab(1));
            k(c, Key::PageUp, Act::NextTab(-1));
            if repo {
                k(Modifiers::NONE, Key::F5, Act::Refresh);
                k(c, Key::K, Act::FocusCommit);
                k(Modifiers::COMMAND | Modifiers::ALT, Key::T, Act::Terminal);
                k(c, Key::G, Act::Ui(UiAct::GoToPrompt));
                k(
                    cs,
                    Key::K,
                    Act::Ui(UiAct::Git(GitAct::Push { force: false })),
                );
                k(Modifiers::ALT, Key::Num0, Act::View(View::Changes));
                k(Modifiers::ALT, Key::Num9, Act::View(View::History));
                k(Modifiers::ALT, Key::F12, Act::ToggleTerminal);
            }
        });
        self.pending.extend(acts);
    }

    // ---- start page ---------------------------------------------------------------------------

    fn welcome(&mut self, ui: &mut Ui) {
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(ui.visuals().panel_fill))
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.vertical_centered(|ui| {
                            ui.add_space(ui.available_height().min(600.0) * 0.08 + 20.0);
                            ui.add(
                                egui::Image::new(egui::include_image!("../assets/wgit.svg"))
                                    .fit_to_exact_size(vec2(72.0, 72.0)),
                            );
                            ui.add_space(8.0);
                            ui.label(
                                RichText::new(tr!("app.name"))
                                    .size(w11ui::tokens::TEXT_DISPLAY)
                                    .strong(),
                            );
                            ui.label(
                                RichText::new(tr!("welcome.subtitle"))
                                    .color(ui.visuals().weak_text_color()),
                            );
                            ui.add_space(22.0);
                            let w = 360.0f32.min(ui.available_width() - 20.0);
                            ui.allocate_ui(vec2(w, 0.0), |ui| {
                                ui.with_layout(
                                    egui::Layout::top_down_justified(egui::Align::Min),
                                    |ui| {
                                        for (icon, text, a) in [
                                            (Icon::Open, tr!("welcome.open"), Act::Open),
                                            (Icon::Downloads, tr!("welcome.clone"), Act::Clone),
                                            (Icon::NewFolder, tr!("welcome.init"), Act::Init),
                                        ] {
                                            if w11ui::icons::text_button(ui, icon, &text, false)
                                                .clicked()
                                            {
                                                self.pending.push(a);
                                            }
                                        }
                                        if !self.recent.is_empty() {
                                            ui.add_space(18.0);
                                            ui.label(
                                                RichText::new(tr!("welcome.recent"))
                                                    .small()
                                                    .strong()
                                                    .color(ui.visuals().weak_text_color()),
                                            );
                                            ui.add_space(4.0);
                                            for p in self.recent.clone() {
                                                let path = PathBuf::from(&p);
                                                let name = path
                                                    .file_name()
                                                    .map(|n| n.to_string_lossy().into_owned())
                                                    .unwrap_or(p.clone());
                                                let r = w11ui::icons::side_row_custom(
                                                    ui,
                                                    &format!("{name}    {}", tilde(&p)),
                                                    false,
                                                    0.0,
                                                    false,
                                                    w11ui::icons::folder,
                                                );
                                                if r.clicked() {
                                                    self.pending.push(Act::OpenPath(path.clone()));
                                                }
                                                r.context_menu(|ui| {
                                                    w11ui::ctxmenu::begin(ui);
                                                    if w11ui::ctxmenu::item(
                                                        ui,
                                                        Some(Icon::Open),
                                                        &tr!("welcome.open_here"),
                                                        "",
                                                        true,
                                                    )
                                                    .clicked()
                                                    {
                                                        self.pending
                                                            .push(Act::OpenPath(path.clone()));
                                                        ui.close();
                                                    }
                                                    if w11ui::ctxmenu::item(
                                                        ui,
                                                        Some(Icon::Close),
                                                        &tr!("welcome.forget"),
                                                        "",
                                                        true,
                                                    )
                                                    .clicked()
                                                    {
                                                        session::remove_recent(&p);
                                                        ui.close();
                                                    }
                                                });
                                            }
                                        }
                                    },
                                );
                            });
                        });
                    });
            });
    }

    // ---- dialogs -------------------------------------------------------------------------------

    /// The Conflicts dialog for the active repository.
    fn open_conflicts(&mut self) {
        if let Some(r) = self.active_repo() {
            let tab = r.id.clone();
            self.dialog = Some(Dialog::Conflicts { tab, sel: 0 });
        }
    }

    /// As IntelliJ: when conflicts appear in the active repository (a merge, rebase, pull…
    /// stopped), the Conflicts dialog opens by itself.
    fn watch_conflicts(&mut self) {
        let Some(r) = self.active_repo() else { return };
        if r.status.is_none() {
            return;
        }
        let id = r.id.clone();
        let n = r.files().filter(|f| f.kind == git::Kind::Conflict).count();
        let before = self.conflicts_seen.insert(id, n);
        if before == Some(0) && n > 0 && self.dialog.is_none() {
            self.open_conflicts();
        }
    }

    /// IntelliJ's Conflicts dialog: the conflicted files; Accept Yours, Accept Theirs, or
    /// Merge… in the three-pane merge editor; once none is left, Commit… or Continue.
    fn conflicts_dialog(&mut self, ctx: &egui::Context, tab: String, mut sel: usize) {
        let Some(r) = self.repo_by_id(&tab) else {
            return;
        };
        let files: Vec<String> = r
            .files()
            .filter(|f| f.kind == git::Kind::Conflict)
            .map(|f| f.path.clone())
            .collect();
        let op = r.status.as_ref().and_then(|s| s.in_progress);
        let busy = r.busy.is_some();
        sel = sel.min(files.len().saturating_sub(1));
        enum Do {
            Nothing,
            Close,
            Git(GitAct),
            Merge(String),
            Commit,
        }
        let mut res = Do::Nothing;
        let open = w11ui::chrome::dialog_window(
            ctx,
            "conflicts",
            &tr!("conflicts.title"),
            [600.0, 380.0],
            |ui| {
                let weak = ui.visuals().weak_text_color();
                ui.label(match files.len() {
                    0 => tr!("conflicts.none"),
                    1 => tr!("conflicts.one"),
                    n => tr!("conflicts.n", n = n),
                });
                ui.add_space(6.0);
                let list_h = (ui.available_height() - 74.0).max(120.0);
                egui::Frame::new()
                    .stroke(egui::Stroke::new(
                        1.0,
                        w11ui::tokens::colors(ui.visuals()).stroke_divider,
                    ))
                    .corner_radius(w11ui::tokens::radius_md())
                    .inner_margin(w11ui::tokens::SPACE_8 as i8)
                    .show(ui, |ui| {
                        ui.set_min_height(list_h);
                        egui::ScrollArea::vertical()
                            .max_height(list_h)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 0.0;
                                let red = w11ui::tokens::colors(ui.visuals()).danger;
                                for (i, p) in files.iter().enumerate() {
                                    let (dir, name) = p.rsplit_once('/').unwrap_or(("", p));
                                    let (rect, resp) = ui.allocate_exact_size(
                                        vec2(ui.available_width(), w11ui::tokens::ROW_H),
                                        egui::Sense::click(),
                                    );
                                    if let Some(f) = views::content_row_fill(ui, &resp, i == sel) {
                                        ui.painter().rect_filled(
                                            w11ui::tokens::row_fill_rect(rect),
                                            w11ui::tokens::RADIUS_MD,
                                            f,
                                        );
                                    }
                                    let ir = egui::Rect::from_center_size(
                                        egui::pos2(rect.min.x + 14.0, rect.center().y),
                                        vec2(16.0, 16.0),
                                    );
                                    let ext = name
                                        .rsplit_once('.')
                                        .map(|(_, e)| e.to_lowercase())
                                        .unwrap_or_default();
                                    w11ui::icons::file(ui, ir, w11ui::icons::FileKind::Other, &ext);
                                    let font = egui::TextStyle::Body.resolve(ui.style());
                                    let g = ui.painter().layout_no_wrap(
                                        name.to_owned(),
                                        font.clone(),
                                        red,
                                    );
                                    let x = ir.max.x + 8.0;
                                    let w = g.size().x;
                                    ui.painter().galley(
                                        egui::pos2(x, rect.center().y - g.size().y / 2.0),
                                        g,
                                        red,
                                    );
                                    ui.painter().text(
                                        egui::pos2(x + w + 8.0, rect.center().y),
                                        egui::Align2::LEFT_CENTER,
                                        dir,
                                        font,
                                        weak,
                                    );
                                    if resp.double_clicked() {
                                        res = Do::Merge(p.clone());
                                    } else if resp.clicked() {
                                        sel = i;
                                    }
                                }
                            });
                    });
                ui.add_space(6.0);
                // what stopped, on its own line: the buttons take the row under it
                if let Some(op) = op {
                    ui.label(RichText::new(tr!("banner.in_progress", op = op.verb())).color(weak));
                }
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add(w11ui::button::standard(tr!("conflicts.close")))
                            .clicked()
                        {
                            res = Do::Close;
                        }
                        let cur = files.get(sel).cloned();
                        let some = cur.is_some() && !busy;
                        let merge =
                            w11ui::button::primary_if(!files.is_empty(), tr!("conflicts.merge"));
                        if ui.add_enabled(some, merge).clicked() {
                            res = Do::Merge(cur.clone().unwrap_or_default());
                        }
                        if ui
                            .add_enabled(
                                some,
                                w11ui::button::standard(tr!("conflicts.accept_theirs")),
                            )
                            .clicked()
                        {
                            res = Do::Git(GitAct::Theirs(cur.iter().cloned().collect()));
                        }
                        if ui
                            .add_enabled(
                                some,
                                w11ui::button::standard(tr!("conflicts.accept_yours")),
                            )
                            .clicked()
                        {
                            res = Do::Git(GitAct::Ours(cur.iter().cloned().collect()));
                        }
                        // all resolved: finish what stopped, as IntelliJ offers
                        if files.is_empty()
                            && let Some(op) = op
                        {
                            let (label, merge) = if op == git::InProgress::Merge {
                                (tr!("conflicts.commit"), true)
                            } else {
                                (tr!("conflicts.continue", op = op.verb()), false)
                            };
                            let b = w11ui::button::accent(label);
                            if ui.add_enabled(!busy, b).clicked() {
                                res = if merge {
                                    Do::Commit
                                } else {
                                    Do::Git(GitAct::Continue)
                                };
                            }
                        }
                    });
                });
            },
        );
        match res {
            Do::Close => return,
            Do::Merge(p) => {
                if let Some(r) = self.repo_by_id(&tab) {
                    views::set_view(r, View::Changes);
                    r.open_merge(&p);
                }
                return;
            }
            Do::Commit => {
                self.pending.push(Act::FocusCommit);
                return;
            }
            Do::Git(a) => {
                let cont = matches!(a, GitAct::Continue);
                if let Some(r) = self.repo_by_id(&tab) {
                    ops::run(r, a);
                }
                if cont {
                    return;
                }
            }
            Do::Nothing => {}
        }
        if open {
            self.dialog = Some(Dialog::Conflicts { tab, sel });
        }
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        if self.about {
            let open = w11ui::chrome::dialog_window(
                ctx,
                "about",
                &tr!("about.title"),
                [440.0, 330.0],
                |ui| {
                    ui.vertical_centered(|ui| {
                        ui.add_space(10.0);
                        ui.add(
                            egui::Image::new(egui::include_image!("../assets/wgit.svg"))
                                .fit_to_exact_size(vec2(72.0, 72.0)),
                        );
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(tr!("app.name"))
                                .size(w11ui::tokens::TEXT_TITLE)
                                .strong(),
                        );
                        ui.label(tr!("about.version", v = env!("CARGO_PKG_VERSION")));
                        ui.add_space(6.0);
                        ui.label(tr!("about.desc"));
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(tr!("about.based"))
                                .small()
                                .color(ui.visuals().weak_text_color()),
                        );
                        ui.add_space(6.0);
                        ui.hyperlink_to("github.com/xhkzeroone/wgit", env!("CARGO_PKG_REPOSITORY"));
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(tr!("about.license"))
                                .small()
                                .color(ui.visuals().weak_text_color()),
                        );
                    });
                },
            );
            if !open {
                self.about = false;
            }
        }
        let Some(d) = self.dialog.take() else { return };
        match d {
            Dialog::Conflicts { tab, sel } => self.conflicts_dialog(ctx, tab, sel),
            Dialog::Worktrees(mut d) => {
                use crate::manage::WorktreeOut as O;
                let mut res = O::Nothing;
                let (busy, branches) = match self.repo_by_id(&d.tab) {
                    Some(r) => (
                        r.busy.is_some(),
                        r.refs.local().map(|b| b.name.clone()).collect::<Vec<_>>(),
                    ),
                    None => (false, vec![]),
                };
                if d.waiting && !busy {
                    d.waiting = false;
                    d.reload();
                }
                let open = w11ui::chrome::dialog_window(
                    ctx,
                    "worktrees",
                    &tr!("worktree.title"),
                    [640.0, 440.0],
                    |ui| {
                        res = d.ui(ui, &branches);
                    },
                );
                match res {
                    O::Close => return,
                    O::Open(p) => {
                        self.open_path(ctx, &p, false);
                    }
                    O::Browse => {
                        let start = std::path::Path::new(&d.new_path)
                            .parent()
                            .map(|p| p.to_path_buf());
                        self.dialog = Some(Dialog::Worktrees(d));
                        self.pick(
                            &tr!("worktree.folder"),
                            PickMode::Dir,
                            start,
                            Pick::WorktreeDir,
                        );
                        return;
                    }
                    O::Git(a) => {
                        if let Some(r) = self.repo_by_id(&d.tab) {
                            ops::run(r, a);
                        }
                    }
                    O::Nothing => {}
                }
                if open {
                    self.dialog = Some(Dialog::Worktrees(d));
                }
            }
            Dialog::Remotes(mut d) => {
                use crate::manage::RemoteOut as O;
                let mut res = O::Nothing;
                let busy = self.repo_by_id(&d.tab).is_some_and(|r| r.busy.is_some());
                if d.waiting && !busy {
                    d.waiting = false;
                    d.reload();
                }
                let open = w11ui::chrome::dialog_window(
                    ctx,
                    "remotes",
                    &tr!("remote.title"),
                    [620.0, 400.0],
                    |ui| {
                        res = d.ui(ui);
                    },
                );
                match res {
                    O::Close => return,
                    O::Git(a) => {
                        if let Some(r) = self.repo_by_id(&d.tab) {
                            ops::run(r, a);
                        }
                    }
                    O::Nothing => {}
                }
                if open {
                    self.dialog = Some(Dialog::Remotes(d));
                }
            }
            Dialog::CreatePatch(mut d) => {
                use crate::manage::CreateOut as O;
                let mut res = O::Nothing;
                let open = w11ui::chrome::dialog_window(
                    ctx,
                    "patch_create",
                    &tr!("patch.create_title"),
                    [520.0, 420.0],
                    |ui| {
                        res = d.ui(ui);
                    },
                );
                match res {
                    O::Close => {}
                    O::Make { files, copy } => self.changes_patch(d.tab.clone(), files, copy),
                    O::Nothing if open => self.dialog = Some(Dialog::CreatePatch(d)),
                    O::Nothing => {}
                }
            }
            Dialog::ApplyPatch(mut d) => {
                use crate::manage::ApplyOut as O;
                let mut res = O::Nothing;
                let open = w11ui::chrome::dialog_window(
                    ctx,
                    "patch_apply",
                    &tr!("patch.apply_title"),
                    [700.0, 520.0],
                    |ui| {
                        res = d.ui(ui);
                    },
                );
                match res {
                    O::Close => {}
                    O::Git(a) => {
                        if let Some(r) = self.repo_by_id(&d.tab) {
                            ops::run(r, a);
                        }
                    }
                    O::Nothing if open => self.dialog = Some(Dialog::ApplyPatch(d)),
                    O::Nothing => {}
                }
            }
            Dialog::Rebase(mut d) => {
                let mut res = crate::rebase_dlg::RebaseOut::Nothing;
                let open = w11ui::chrome::dialog_window(
                    ctx,
                    "rebase",
                    &tr!("rebase.title"),
                    [760.0, 520.0],
                    |ui| {
                        res = d.ui(ui);
                    },
                );
                match res {
                    crate::rebase_dlg::RebaseOut::Start(base, entries) => {
                        if let Some(r) = self.repo_by_id(&d.tab) {
                            ops::run(r, GitAct::Rewrite { base, entries });
                        }
                    }
                    crate::rebase_dlg::RebaseOut::Cancel => {}
                    crate::rebase_dlg::RebaseOut::Nothing if open => {
                        self.dialog = Some(Dialog::Rebase(d))
                    }
                    crate::rebase_dlg::RebaseOut::Nothing => {}
                }
            }
            Dialog::Message { title, text } => {
                let mut ok = false;
                let open =
                    w11ui::chrome::dialog_window(ctx, "message", &title, [460.0, 180.0], |ui| {
                        ui.add_space(6.0);
                        ui.add(egui::Label::new(&text).wrap());
                        ui.with_layout(egui::Layout::bottom_up(egui::Align::Max), |ui| {
                            if ui
                                .add(w11ui::button::standard(tr!("dialog.ok")).dialog())
                                .clicked()
                                || ui.input(|i| i.key_pressed(Key::Enter))
                            {
                                ok = true;
                            }
                        });
                    });
                if open && !ok {
                    self.dialog = Some(Dialog::Message { title, text });
                }
            }
            Dialog::Confirm {
                tab,
                title,
                text,
                yes,
                act,
            } => {
                let mut answer = None;
                let open =
                    w11ui::chrome::dialog_window(ctx, "confirm", &title, [460.0, 180.0], |ui| {
                        ui.add_space(6.0);
                        ui.add(egui::Label::new(&text).wrap());
                        ui.with_layout(egui::Layout::bottom_up(egui::Align::Max), |ui| {
                            ui.horizontal(|ui| {
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui
                                            .add(
                                                w11ui::button::standard(tr!("dialog.cancel"))
                                                    .dialog(),
                                            )
                                            .clicked()
                                        {
                                            answer = Some(false);
                                        }
                                        let b = w11ui::button::danger(&yes).dialog();
                                        if ui.add(b).clicked() {
                                            answer = Some(true);
                                        }
                                    },
                                );
                            });
                        });
                    });
                match answer {
                    Some(true) => {
                        if let Some(r) = self.repo_by_id(&tab) {
                            ops::run(r, act);
                        }
                    }
                    Some(false) => {}
                    None if open => {
                        self.dialog = Some(Dialog::Confirm {
                            tab,
                            title,
                            text,
                            yes,
                            act,
                        })
                    }
                    None => {}
                }
            }
            Dialog::Prompt(mut p) => {
                let mut answer = None;
                let h = 170.0
                    + if p.value2.is_some() { 60.0 } else { 0.0 }
                    + if p.check.is_some() { 26.0 } else { 0.0 };
                let title = p.title.clone();
                let open = w11ui::chrome::dialog_window(ctx, "prompt", &title, [460.0, h], |ui| {
                    ui.add_space(4.0);
                    ui.add(egui::Label::new(&p.text).wrap());
                    ui.add_space(6.0);
                    let mut enter = false;
                    if let Some(v) = &mut p.value {
                        let out = egui::TextEdit::singleline(v)
                            .desired_width(f32::INFINITY)
                            .show(ui);
                        let r = out.response;
                        if std::mem::take(&mut p.focus) {
                            r.request_focus();
                            // a value given beforehand is selected: typing replaces it
                            let mut st = out.state;
                            st.cursor.set_char_range(Some(egui::text::CCursorRange::two(
                                egui::text::CCursor::new(0),
                                egui::text::CCursor::new(v.chars().count()),
                            )));
                            st.store(ui.ctx(), r.id);
                        }
                        enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    }
                    if let Some((label, v)) = &mut p.value2 {
                        ui.add_space(4.0);
                        ui.label(label.as_str());
                        let r = ui.add(
                            egui::TextEdit::multiline(v)
                                .desired_rows(2)
                                .desired_width(f32::INFINITY),
                        );
                        // a message alone (rewording): it takes the focus, Ctrl+Enter saves
                        if p.value.is_none() {
                            if std::mem::take(&mut p.focus) {
                                r.request_focus();
                            }
                            enter |= ui
                                .input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::Enter));
                        }
                    }
                    if let Some((label, c)) = &mut p.check {
                        w11ui::check::checkbox(ui, c, label.as_str());
                    }
                    let valid = p.value.as_ref().is_none_or(|v| {
                        !v.trim().is_empty() || matches!(p.kind, PromptKind::Stash)
                    });
                    ui.with_layout(egui::Layout::bottom_up(egui::Align::Max), |ui| {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(w11ui::button::standard(tr!("dialog.cancel")).dialog())
                                .clicked()
                            {
                                answer = Some(false);
                            }
                            let b = w11ui::button::accent(&p.yes).dialog();
                            if ui.add_enabled(valid, b).clicked() || (valid && enter) {
                                answer = Some(true);
                            }
                        });
                    });
                });
                match answer {
                    Some(true) => self.finish_prompt(p),
                    Some(false) => {}
                    None if open => self.dialog = Some(Dialog::Prompt(p)),
                    None => {}
                }
            }
            Dialog::Clone(mut c) => {
                let mut answer = None;
                let mut browse = false;
                if let Some(rx) = &c.running {
                    match rx.try_recv() {
                        Ok(Ok(path)) => {
                            self.open_path(ctx, &path, true);
                            return;
                        }
                        Ok(Err(e)) => {
                            c.error = Some(e);
                            c.running = None;
                        }
                        Err(_) => ctx.request_repaint_after(Duration::from_millis(200)),
                    }
                }
                let target = clone_target(&c.url, &c.parent);
                let open = w11ui::chrome::dialog_window(
                    ctx,
                    "clone",
                    &tr!("dialog.clone"),
                    [520.0, 260.0],
                    |ui| {
                        let busy = c.running.is_some();
                        ui.add_enabled_ui(!busy, |ui| {
                            ui.label(tr!("dialog.clone_url"));
                            let r = ui.add(
                                egui::TextEdit::singleline(&mut c.url)
                                    .hint_text("https://github.com/user/repo.git")
                                    .desired_width(f32::INFINITY),
                            );
                            if c.url.is_empty() && !r.has_focus() && c.error.is_none() {
                                r.request_focus();
                            }
                            ui.add_space(4.0);
                            ui.label(tr!("dialog.clone_dir"));
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::TextEdit::singleline(&mut c.parent)
                                        .desired_width(ui.available_width() - 90.0),
                                );
                                if ui
                                    .add(w11ui::button::standard(tr!("dialog.browse")).dialog())
                                    .clicked()
                                {
                                    browse = true;
                                }
                            });
                            if let Some(t) = &target {
                                ui.label(
                                    RichText::new(tr!("dialog.clone_into", path = t.display()))
                                        .small()
                                        .color(ui.visuals().weak_text_color()),
                                );
                            }
                        });
                        if let Some(e) = &c.error {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(e)
                                        .color(w11ui::tokens::colors(ui.visuals()).danger)
                                        .small(),
                                )
                                .wrap(),
                            );
                        }
                        ui.with_layout(egui::Layout::bottom_up(egui::Align::Max), |ui| {
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui
                                        .add(w11ui::button::standard(tr!("dialog.cancel")).dialog())
                                        .clicked()
                                    {
                                        answer = Some(false);
                                    }
                                    let b =
                                        w11ui::button::accent(tr!("dialog.clone_button")).dialog();
                                    if ui.add_enabled(!busy && target.is_some(), b).clicked() {
                                        answer = Some(true);
                                    }
                                    if busy {
                                        ui.add(egui::Spinner::new().size(w11ui::tokens::ICON_SM));
                                        ui.label(tr!("dialog.cloning"));
                                    }
                                },
                            );
                        });
                    },
                );
                if browse {
                    self.dialog = Some(Dialog::Clone(c));
                    self.pick_folder(&tr!("dialog.clone_dir"), Pick::CloneDir);
                    return;
                }
                match answer {
                    Some(true) => {
                        if let Some(t) = target {
                            let (tx, rx) = channel();
                            let (url, parent, ctx2) = (
                                c.url.trim().to_owned(),
                                PathBuf::from(&c.parent),
                                ctx.clone(),
                            );
                            let label = tr!("job.clone", name = t.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
                            std::thread::spawn(move || {
                                let _ = std::fs::create_dir_all(&parent);
                                let dest = t.to_string_lossy().into_owned();
                                let job = crate::jobs::begin(&label, &t);
                                let o = git::run(&parent, &["clone", "--", &url, &dest], None);
                                let r = if o.ok { Ok(String::new()) } else { Err(git::error_text(&o)) };
                                crate::jobs::notify_end(&label, &job.repo, &r, job.stopping());
                                crate::jobs::end(&job);
                                let _ = tx.send(if o.ok {
                                    Ok(t)
                                } else {
                                    Err(git::error_text(&o))
                                });
                                ctx2.request_repaint();
                            });
                            c.running = Some(rx);
                            c.error = None;
                        }
                        self.dialog = Some(Dialog::Clone(c));
                    }
                    Some(false) => {}
                    None if open || c.running.is_some() => self.dialog = Some(Dialog::Clone(c)),
                    None => {}
                }
            }
        }
    }
}

/// Folder a clone of `url` goes into.
fn clone_target(url: &str, parent: &str) -> Option<PathBuf> {
    let url = url.trim().trim_end_matches('/');
    if url.is_empty() || parent.trim().is_empty() {
        return None;
    }
    let name = url.rsplit(['/', ':']).next()?.trim_end_matches(".git");
    if name.is_empty() {
        return None;
    }
    let parent = PathBuf::from(shellexpand(parent.trim()));
    Some(parent.join(name))
}

fn shellexpand(p: &str) -> String {
    match p.strip_prefix('~') {
        Some(rest) => format!("{}{rest}", home().display()),
        None => p.to_owned(),
    }
}

fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

fn tilde(p: &str) -> String {
    let h = home().to_string_lossy().into_owned();
    match p.strip_prefix(&h) {
        Some(rest) => format!("~{rest}"),
        None => p.to_owned(),
    }
}

fn open_external(p: &Path) {
    let _ = w11ui::xdg::open_detached(p);
}

/// Select the file in the file manager (FileManager1 over D-Bus), or open its folder.
fn show_in_folder(p: &Path) {
    let uri = w11ui::xdg::file_uri(p);
    let ok = std::process::Command::new("dbus-send")
        .args([
            "--session",
            "--dest=org.freedesktop.FileManager1",
            "--type=method_call",
            "/org/freedesktop/FileManager1",
            "org.freedesktop.FileManager1.ShowItems",
        ])
        .arg(format!("array:string:{uri}"))
        .arg("string:")
        .status()
        .is_ok_and(|s| s.success());
    if !ok {
        open_external(p.parent().unwrap_or(p));
    }
}

/// A terminal in `dir`: WTerminal, else Konsole, else the desktop's default terminal.
fn open_terminal(dir: &Path) {
    use std::os::unix::process::CommandExt;
    let d = dir.as_os_str();
    let tries: [(&str, Vec<&std::ffi::OsStr>); 3] = [
        ("wterminal", vec!["-d".as_ref(), d]),
        ("konsole", vec!["--workdir".as_ref(), d]),
        ("x-terminal-emulator", vec![]),
    ];
    for (prog, args) in tries {
        if std::process::Command::new(prog)
            .args(args)
            .current_dir(dir)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .process_group(0)
            .spawn()
            .is_ok()
        {
            return;
        }
    }
}

fn spawn_window(args: &[&str]) -> bool {
    use std::os::unix::process::CommandExt;
    match std::env::current_exe() {
        Ok(exe) => std::process::Command::new(exe)
            .args(args)
            .process_group(0)
            .spawn()
            .is_ok(),
        Err(_) => false,
    }
}

impl eframe::App for App {
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        if let Some(d) = &mut self.dnd {
            d.fix_input(raw);
        }
        if let Some(t) = &mut self.ti {
            t.inject(raw);
        }
        // the terminal's keys (the main window's), unless a menu is open (Escape closes it)
        if raw.viewport_id == egui::ViewportId::ROOT
            && !egui::Popup::is_any_open(ctx)
            && let Some(Kind::Repo(r)) = self.tabs.get_mut(self.active).map(|t| &mut t.kind)
            && r.show_term
            && r.term.has_keyboard(ctx)
        {
            r.term.take_input(raw, ctx.input(|i| i.modifiers));
        }
    }

    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        // History's view options and the diff options belong to the repository tab: make the
        // drawn tab's current, and keep what this frame changed in that tab
        let drawn = match self.tabs.get(self.active).map(|t| &t.kind) {
            Some(Kind::Repo(r)) => {
                crate::prefs::use_log_view(r.log_view);
                crate::diff::use_opts(r.diff_opts);
                Some(r.id.clone())
            }
            _ => None,
        };
        self.frame_ui(ui, frame);
        if let Some(id) = drawn
            && let Some(r) = self.repo_by_id(&id)
        {
            r.log_view = crate::prefs::log_view();
            r.diff_opts = crate::diff::opts();
        }
    }
}

impl App {
    /// One frame of the window (`ui` makes the drawn tab's options current around it).
    fn frame_ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if self.first_frame {
            self.first_frame = false;
            if let Ok(d) = Dnd::new(frame, &ctx) {
                self.dnd = Some(d);
            }
            if let Ok(t) = TextInput::new(frame, &ctx) {
                self.ti = Some(t);
            }
        }
        if let Some(m) = &mut self.menu {
            m.attach(frame);
            self.pending.extend(m.poll());
        }
        w11ui::sysconf::poll(&ctx);

        // folders from a later `wgit FOLDER…`: tabs here, window raised
        let mut asked = vec![];
        if let Some(inst) = &mut self.instance {
            inst.set_focused(ctx.input(|i| i.focused));
            // open one of these again: it comes to this window
            inst.set_open(self.tabs.iter().filter_map(|t| t.path()));
            asked = inst.poll_raise(&ctx, frame);
        }
        if !asked.is_empty() {
            for p in asked.into_iter().flatten() {
                self.open_path(&ctx, Path::new(&p), true);
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(
                egui::UserAttentionType::Informational,
            ));
        }

        // terminals on their way to another window (the tab was torn off or dropped there):
        // the process must live until they got there, or the shells in them are gone
        let mut leave = ctx.input(|i| i.viewport().close_requested());
        // git still changing a repository: the window does not close (ending the process could
        // leave a push, merge, rebase or checkout half done); a dialog says what runs
        if leave
            && (!self.blocking_jobs(&CloseWhat::Window).is_empty()
                || self.close_confirmed != Some(CloseWhat::Window)
                    && !self.blocking_terms(&CloseWhat::Window).is_empty())
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.close_blocked = Some(CloseWhat::Window);
            leave = false;
        } else if leave && crate::jobs::any() {
            // only git of tabs that went to other windows: they show it; this one waits hidden
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            self.save_session();
            self.waiting_moved = true;
            leave = false;
        }
        if self.waiting_moved {
            if crate::jobs::any() {
                ctx.request_repaint_after(Duration::from_millis(100));
            } else {
                leave = true;
            }
        }
        if self.close_after_stop(&ctx) {
            leave = true;
        }
        if leave && crate::term::handoff::pending() && self.waiting_handoff.is_none() {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            self.waiting_handoff = Some(Instant::now());
            self.save_session();
            leave = false;
        }
        if let Some(t) = self.waiting_handoff {
            if !crate::term::handoff::pending() || t.elapsed() > Duration::from_secs(20) {
                leave = true;
            } else {
                ctx.request_repaint_after(Duration::from_millis(50));
            }
        }
        self.job_windows(&ctx);
        self.confirm_stop_dialog(&ctx);
        self.close_blocked_dialog(&ctx);
        if leave {
            self.save_session();
            // _exit skips Drop: take the socket away now
            self.instance = None;
            // w11ui's Wayland helper threads (input method, drag and drop) share winit's
            // wl_display: when winit disconnects it on the way out they touch freed memory and
            // the process dies with SIGSEGV. Everything is saved: leave before that happens.
            // the notification of a job that just ended must still reach the desktop
            w11ui::notify::wait(Duration::from_secs(3));
            // SAFETY: _exit only ends the process.
            unsafe { libc::_exit(0) };
        }

        // background results; refresh when the window comes back to the front, and now and then
        let focused = ctx.input(|i| i.viewport().focused.unwrap_or(true));
        for (i, t) in self.tabs.iter_mut().enumerate() {
            if let Kind::Repo(r) = &mut t.kind {
                r.poll();
                if i == self.active {
                    if focused && !self.was_focused {
                        r.refresh();
                    } else if focused
                        && r.busy.is_none()
                        && r.last_refresh.elapsed() > Duration::from_secs(5)
                    {
                        r.last_refresh = Instant::now();
                        r.refresh_status();
                    }
                }
            }
        }
        self.was_focused = focused;
        if focused {
            ctx.request_repaint_after(Duration::from_secs(5));
        }
        self.window = w11ui::filechooser::WindowRef::from_frame(frame);
        self.poll_picker(&ctx);
        self.poll_job(&ctx);
        self.handle_dnd(&ctx);
        if self.dialog.is_none() {
            self.shortcuts(&ctx);
        }
        for a in std::mem::take(&mut self.pending) {
            self.run(&ctx, a);
        }
        if self.tabs.is_empty() {
            return;
        }
        self.active = self.active.min(self.tabs.len() - 1);

        self.title_bar(ui);
        if !self.menu.as_ref().is_some_and(|m| m.is_shown()) {
            let items = self.global_menu();
            self.menu_bar(ui, &items);
        }
        ctx.data_mut(|d| d.remove::<bool>(views::multiline_id()));
        let mut out = vec![];
        let mut acts: Vec<Act> = vec![];
        // search (Go to Hash/Branch/Tag) at the right of the command bar
        let mut tools = |ui: &mut Ui| {
            if views::bar_search(ui).clicked() {
                acts.push(Act::Ui(UiAct::GoToPrompt));
            }
        };
        match &mut self.tabs[self.active].kind {
            Kind::Welcome => self.welcome(ui),
            Kind::Repo(r) => views::repo_ui(ui, r, &mut out, &mut tools),
        }
        drop(tools);
        self.pending.extend(acts);
        self.pending.extend(out.into_iter().map(Act::Ui));
        self.watch_conflicts();
        self.dialogs(&ctx);
        for a in std::mem::take(&mut self.pending) {
            self.run(&ctx, a);
        }

        // the input method: at the terminal's cursor when it has the keyboard
        let term_ime = match self.tabs.get_mut(self.active).map(|t| &mut t.kind) {
            Some(Kind::Repo(r)) if r.show_term => r.term.ime(&ctx),
            _ => None,
        };
        if let Some((o, _)) = &term_ime {
            let o = *o;
            ctx.output_mut(|out| out.ime = Some(o));
        }
        if let Some(t) = &mut self.ti {
            let field = w11ui::textinput::take_field(&ctx);
            if let Some((_, around)) = term_ime {
                t.update(&ctx, around, false);
            } else {
                let multi = ctx
                    .data(|d| d.get_temp::<bool>(views::multiline_id()))
                    .unwrap_or(false);
                t.update(&ctx, field, multi);
            }
        }
        if self.menu.is_some() {
            let items = self.global_menu();
            if let Some(m) = &mut self.menu {
                m.set(items);
            }
        }
        w11ui::chrome::window_frame(ui);
        self.save_session();
        let title = match &self.tabs[self.active].kind {
            Kind::Repo(r) => tr!("app.title", name = r.name),
            Kind::Welcome => tr!("app.name"),
        };
        if title != self.last_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.last_title = title;
        }
        if !self.pending.is_empty() {
            ctx.request_repaint();
        }
    }
}

fn menu_entries(ui: &mut Ui, items: &[MenuItem<Act>], out: &mut Vec<Act>) {
    use w11ui::ctxmenu;
    for m in items {
        if m.separator {
            ctxmenu::separator(ui);
        } else if !m.children.is_empty() {
            ctxmenu::submenu(
                ui,
                None,
                &m.label
                    .replace("__", "\u{1}")
                    .replace('_', "")
                    .replace('\u{1}', "_"),
                |ui| menu_entries(ui, &m.children, out),
            );
        } else if let Some(a) = &m.action {
            let check = matches!(
                m.toggle,
                Some(w11ui::dbusmenu::Toggle::Check(true) | w11ui::dbusmenu::Toggle::Radio(true))
            );
            let keys = m.shortcut.as_deref().map(keys_text).unwrap_or_default();
            let label = m
                .label
                .replace("__", "\u{1}")
                .replace('_', "")
                .replace('\u{1}', "_");
            if ctxmenu::item(ui, check.then_some(Icon::Check), &label, &keys, m.enabled).clicked() {
                out.push(a.clone());
                ui.close();
            }
        }
    }
}

/// dbusmenu shortcut (`["Control", "Shift", "k"]`) as shown in a menu: `Ctrl+Shift+K`.
fn keys_text(keys: &[String]) -> String {
    keys.iter()
        .map(|k| match k.as_str() {
            "Control" => "Ctrl".to_owned(),
            k if k.chars().count() == 1 => k.to_uppercase(),
            k => k.to_owned(),
        })
        .collect::<Vec<_>>()
        .join("+")
}
