//! Dialogs that manage the repository: worktrees, remotes, and making or applying patches.
//! Each one's `ui` returns what the app should do; the app runs the git actions.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};

use egui::{Align, Color32, Layout, RichText, Ui};

use crate::git::{self, Worktree};
use crate::ops::GitAct;
use crate::patch::How;

fn red(ui: &Ui) -> Color32 {
    w11ui::tokens::colors(ui.visuals()).danger
}

fn accent_button(ui: &mut Ui, text: String, enabled: bool) -> bool {
    ui.add_enabled(enabled, w11ui::button::accent(text).dialog())
        .clicked()
}

fn danger_button(ui: &mut Ui, text: String) -> bool {
    ui.add(w11ui::button::danger(text).dialog()).clicked()
}

fn field(ui: &mut Ui, v: &mut String, hint: &str, width: f32) {
    let r = egui::TextEdit::singleline(v)
        .hint_text(hint)
        .desired_width(width)
        .show(ui);
    w11ui::textinput::field(ui, &r, v);
}

fn weak(ui: &Ui, s: impl Into<String>) -> RichText {
    RichText::new(s.into())
        .small()
        .color(ui.visuals().weak_text_color())
}

/// The buttons at the bottom right.
fn bottom(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    ui.with_layout(Layout::bottom_up(Align::Max), |ui| {
        ui.with_layout(Layout::right_to_left(Align::Max), add);
    });
}

// ---------------------------------------------------------------------------------------------
// Worktrees

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum NewMode {
    NewBranch,
    Existing,
    Detached,
}

pub struct WorktreeDlg {
    pub tab: String,
    root: PathBuf,
    list: Vec<Worktree>,
    error: Option<String>,
    rx: Option<Receiver<Result<Vec<Worktree>, String>>>,
    /// Waiting for a git action: read the list again when it is done.
    pub waiting: bool,
    adding: bool,
    pub new_path: String,
    mode: NewMode,
    new_branch: String,
    existing: String,
    /// Asked to remove this worktree: (path, force).
    removing: Option<(String, bool)>,
}

pub enum WorktreeOut {
    Nothing,
    Close,
    Open(PathBuf),
    Browse,
    Git(GitAct),
}

impl WorktreeDlg {
    pub fn new(tab: String, root: PathBuf) -> Self {
        let mut d = WorktreeDlg {
            tab,
            root,
            list: vec![],
            error: None,
            rx: None,
            waiting: false,
            adding: false,
            new_path: String::new(),
            mode: NewMode::NewBranch,
            new_branch: String::new(),
            existing: String::new(),
            removing: None,
        };
        d.reload();
        d
    }

    pub fn reload(&mut self) {
        let (tx, rx) = channel();
        let root = self.root.clone();
        std::thread::spawn(move || {
            let _ = tx.send(git::worktrees(&root));
        });
        self.rx = Some(rx);
    }

    /// A folder next to the repository's, named after the branch.
    fn suggest(&self, branch: &str) -> String {
        let name = self
            .root
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let leaf = branch.rsplit('/').next().unwrap_or(branch);
        let parent = self.root.parent().unwrap_or(Path::new("/"));
        parent
            .join(format!("{name}-{leaf}"))
            .to_string_lossy()
            .into_owned()
    }

    pub fn ui(&mut self, ui: &mut Ui, branches: &[String]) -> WorktreeOut {
        let mut out = WorktreeOut::Nothing;
        if let Some(rx) = &self.rx {
            match rx.try_recv() {
                Ok(r) => {
                    match r {
                        Ok(l) => {
                            self.list = l;
                            self.error = None;
                        }
                        Err(e) => self.error = Some(e),
                    }
                    self.rx = None;
                }
                Err(_) => ui
                    .ctx()
                    .request_repaint_after(std::time::Duration::from_millis(100)),
            }
        }
        let list_h = if self.adding {
            150.0
        } else if self.removing.is_some() {
            (ui.available_height() - 175.0).max(100.0)
        } else {
            (ui.available_height() - 60.0).max(120.0)
        };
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
                        if self.rx.is_some() && self.list.is_empty() {
                            ui.add(egui::Spinner::new().size(w11ui::tokens::ICON_SM));
                        }
                        for w in self.list.clone() {
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    ui.label(RichText::new(&w.path).strong());
                                    let mut what = match &w.branch {
                                        Some(b) => b.clone(),
                                        None if w.bare => "bare".into(),
                                        None => tr!(
                                            "worktree.detached",
                                            hash = w.head.get(..8).unwrap_or("")
                                        ),
                                    };
                                    if w.main {
                                        what = format!("{what} · {}", tr!("worktree.main"));
                                    }
                                    if w.locked {
                                        what = format!("{what} · {}", tr!("worktree.locked"));
                                    }
                                    if w.prunable {
                                        what = format!("{what} · {}", tr!("worktree.prunable"));
                                    }
                                    ui.label(weak(ui, what));
                                });
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if !w.main
                                        && !w.prunable
                                        && ui
                                            .add(w11ui::button::standard(tr!("worktree.remove")))
                                            .clicked()
                                    {
                                        self.removing = Some((w.path.clone(), false));
                                    }
                                    let here = Path::new(&w.path) == self.root;
                                    if !w.bare
                                        && !w.prunable
                                        && ui
                                            .add_enabled(
                                                !here,
                                                w11ui::button::standard(tr!("worktree.open")),
                                            )
                                            .clicked()
                                    {
                                        out = WorktreeOut::Open(PathBuf::from(&w.path));
                                    }
                                });
                            });
                            ui.separator();
                        }
                    });
            });
        if let Some(e) = &self.error {
            ui.label(RichText::new(e).small().color(red(ui)));
        }
        if let Some((path, force)) = &mut self.removing {
            ui.add_space(4.0);
            ui.label(tr!("worktree.remove_text", path = path));
            w11ui::check::checkbox(ui, force, tr!("worktree.force"));
            let mut done = None;
            ui.horizontal(|ui| {
                if danger_button(ui, tr!("worktree.remove")) {
                    done = Some(true);
                }
                if ui
                    .add(w11ui::button::standard(tr!("dialog.cancel")).dialog())
                    .clicked()
                {
                    done = Some(false);
                }
            });
            match done {
                Some(true) => {
                    let (path, force) = self.removing.take().unwrap_or_default();
                    self.waiting = true;
                    out = WorktreeOut::Git(GitAct::WorktreeRemove { path, force });
                }
                Some(false) => self.removing = None,
                None => {}
            }
        }
        if self.adding {
            ui.add_space(6.0);
            ui.label(RichText::new(tr!("worktree.new")).strong());
            ui.horizontal(|ui| {
                ui.radio_value(
                    &mut self.mode,
                    NewMode::NewBranch,
                    tr!("worktree.new_branch"),
                );
                ui.radio_value(&mut self.mode, NewMode::Existing, tr!("worktree.existing"));
                ui.radio_value(
                    &mut self.mode,
                    NewMode::Detached,
                    tr!("worktree.detached_head"),
                );
            });
            let used: Vec<String> = self.list.iter().filter_map(|w| w.branch.clone()).collect();
            match self.mode {
                NewMode::NewBranch => {
                    let before = self.suggest(&self.new_branch);
                    ui.horizontal(|ui| {
                        ui.label(tr!("worktree.branch_name"));
                        field(ui, &mut self.new_branch, "feature/x", 240.0);
                    });
                    if self.new_path.is_empty() || self.new_path == before {
                        self.new_path = self.suggest(&self.new_branch);
                    }
                }
                NewMode::Existing => {
                    ui.horizontal(|ui| {
                        ui.label(tr!("worktree.branch"));
                        let before = self.suggest(&self.existing);
                        egui::ComboBox::from_id_salt("wt_branch")
                            .selected_text(self.existing.clone())
                            .width(240.0)
                            .height(300.0)
                            .show_ui(ui, |ui| {
                                for b in branches.iter().filter(|b| !used.contains(b)) {
                                    w11ui::check::option_value(
                                        ui,
                                        &mut self.existing,
                                        b.clone(),
                                        b,
                                    );
                                }
                            });
                        if self.new_path.is_empty() || self.new_path == before {
                            self.new_path = self.suggest(&self.existing);
                        }
                    });
                }
                NewMode::Detached => {}
            }
            ui.horizontal(|ui| {
                ui.label(tr!("worktree.folder"));
                field(ui, &mut self.new_path, "", 330.0);
                if ui
                    .add(w11ui::button::standard(tr!("worktree.browse")))
                    .clicked()
                {
                    out = WorktreeOut::Browse;
                }
            });
        }
        bottom(ui, |ui| {
            if ui
                .add(w11ui::button::standard(tr!("dialog.close")).dialog())
                .clicked()
            {
                out = WorktreeOut::Close;
            }
            if self.adding {
                let ok = !self.new_path.trim().is_empty()
                    && match self.mode {
                        NewMode::NewBranch => !self.new_branch.trim().is_empty(),
                        NewMode::Existing => !self.existing.is_empty(),
                        NewMode::Detached => true,
                    };
                if accent_button(ui, tr!("worktree.create"), ok) {
                    let (new_branch, branch) = match self.mode {
                        NewMode::NewBranch => (Some(self.new_branch.trim().to_owned()), None),
                        NewMode::Existing => (None, Some(self.existing.clone())),
                        NewMode::Detached => (None, None),
                    };
                    self.waiting = true;
                    self.adding = false;
                    out = WorktreeOut::Git(GitAct::WorktreeAdd {
                        path: self.new_path.trim().to_owned(),
                        new_branch,
                        branch,
                    });
                }
                if ui
                    .add(w11ui::button::standard(tr!("dialog.cancel")).dialog())
                    .clicked()
                {
                    self.adding = false;
                }
            } else {
                if accent_button(ui, tr!("worktree.add"), true) {
                    self.adding = true;
                    self.new_path.clear();
                }
                let any_prunable = self.list.iter().any(|w| w.prunable);
                if ui
                    .add_enabled(any_prunable, w11ui::button::standard(tr!("worktree.prune")))
                    .on_hover_text(tr!("worktree.prune_tip"))
                    .clicked()
                {
                    self.waiting = true;
                    out = WorktreeOut::Git(GitAct::WorktreePrune);
                }
            }
        });
        out
    }
}

// ---------------------------------------------------------------------------------------------
// Remotes

pub struct RemoteDlg {
    pub tab: String,
    root: PathBuf,
    list: Vec<(String, String)>,
    rx: Option<Receiver<Vec<(String, String)>>>,
    pub waiting: bool,
    /// The remote being edited (`None` = adding one).
    sel: Option<usize>,
    name: String,
    url: String,
    removing: bool,
}

pub enum RemoteOut {
    Nothing,
    Close,
    Git(GitAct),
}

impl RemoteDlg {
    pub fn new(tab: String, root: PathBuf) -> Self {
        let mut d = RemoteDlg {
            tab,
            root,
            list: vec![],
            rx: None,
            waiting: false,
            sel: None,
            name: String::new(),
            url: String::new(),
            removing: false,
        };
        d.reload();
        d
    }

    pub fn reload(&mut self) {
        let (tx, rx) = channel();
        let root = self.root.clone();
        std::thread::spawn(move || {
            let _ = tx.send(git::remotes(&root));
        });
        self.rx = Some(rx);
    }

    fn select(&mut self, i: Option<usize>) {
        self.sel = i;
        self.removing = false;
        let (n, u) = i
            .and_then(|i| self.list.get(i).cloned())
            .unwrap_or_default();
        self.name = n;
        self.url = u;
    }

    pub fn ui(&mut self, ui: &mut Ui) -> RemoteOut {
        let mut out = RemoteOut::Nothing;
        if let Some(rx) = &self.rx {
            match rx.try_recv() {
                Ok(l) => {
                    let keep = self.sel.and_then(|i| self.list.get(i)).map(|r| r.0.clone());
                    self.list = l;
                    self.rx = None;
                    // after a rename the old name is gone, after an add the new one is there: follow the name typed
                    let want = keep
                        .filter(|k| self.list.iter().any(|r| &r.0 == k))
                        .unwrap_or_else(|| self.name.trim().to_owned());
                    let i = self.list.iter().position(|r| r.0 == want);
                    self.select(i.or(if self.list.is_empty() { None } else { Some(0) }));
                }
                Err(_) => ui
                    .ctx()
                    .request_repaint_after(std::time::Duration::from_millis(100)),
            }
        }
        egui::Frame::new()
            .stroke(egui::Stroke::new(
                1.0,
                w11ui::tokens::colors(ui.visuals()).stroke_divider,
            ))
            .corner_radius(w11ui::tokens::radius_md())
            .inner_margin(w11ui::tokens::SPACE_8 as i8)
            .show(ui, |ui| {
                ui.set_min_height(130.0);
                egui::ScrollArea::vertical()
                    .max_height(130.0)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if self.list.is_empty() && self.rx.is_none() {
                            ui.label(weak(ui, tr!("remote.none")));
                        }
                        let mut pick = None;
                        for (i, (n, u)) in self.list.iter().enumerate() {
                            let text = RichText::new(format!("{n}    {u}"));
                            if w11ui::check::option(ui, self.sel == Some(i), text).clicked() {
                                pick = Some(i);
                            }
                        }
                        if let Some(i) = pick {
                            self.select(Some(i));
                        }
                    });
            });
        ui.add_space(6.0);
        ui.label(
            RichText::new(if self.sel.is_some() {
                tr!("remote.edit")
            } else {
                tr!("remote.add_title")
            })
            .strong(),
        );
        egui::Grid::new("remote_grid")
            .num_columns(2)
            .spacing([8.0, 6.0])
            .show(ui, |ui| {
                ui.label(tr!("remote.name"));
                field(ui, &mut self.name, "origin", 200.0);
                ui.end_row();
                ui.label(tr!("remote.url"));
                field(
                    ui,
                    &mut self.url,
                    "https://github.com/owner/repo.git",
                    420.0,
                );
                ui.end_row();
            });
        if self.removing
            && let Some(i) = self.sel
            && let Some((n, _)) = self.list.get(i).cloned()
        {
            ui.add_space(4.0);
            ui.label(tr!("remote.remove_text", name = n));
            ui.horizontal(|ui| {
                if danger_button(ui, tr!("remote.remove")) {
                    self.waiting = true;
                    self.removing = false;
                    out = RemoteOut::Git(GitAct::RemoteRemove(n.clone()));
                }
                if ui
                    .add(w11ui::button::standard(tr!("dialog.cancel")).dialog())
                    .clicked()
                {
                    self.removing = false;
                }
            });
        }
        let name = self.name.trim().to_owned();
        let url = self.url.trim().to_owned();
        let valid = !name.is_empty() && !url.is_empty() && !name.contains(char::is_whitespace);
        bottom(ui, |ui| {
            if ui
                .add(w11ui::button::standard(tr!("dialog.close")).dialog())
                .clicked()
            {
                out = RemoteOut::Close;
            }
            match self.sel.and_then(|i| self.list.get(i).cloned()) {
                Some((old_name, old_url)) => {
                    let changed = name != old_name || url != old_url;
                    if accent_button(ui, tr!("remote.save"), valid && changed) {
                        self.waiting = true;
                        out = RemoteOut::Git(GitAct::RemoteEdit {
                            name: old_name,
                            new_name: name.clone(),
                            url: (url != old_url).then(|| url.clone()),
                        });
                    }
                    if ui
                        .add(w11ui::button::standard(tr!("remote.remove")))
                        .clicked()
                    {
                        self.removing = true;
                    }
                    if ui.add(w11ui::button::standard(tr!("remote.new"))).clicked() {
                        self.select(None);
                    }
                }
                None => {
                    let taken = self.list.iter().any(|r| r.0 == name);
                    if accent_button(ui, tr!("remote.add"), valid && !taken) {
                        self.waiting = true;
                        out = RemoteOut::Git(GitAct::RemoteAdd {
                            name: name.clone(),
                            url: url.clone(),
                        });
                    }
                    if taken {
                        ui.label(RichText::new(tr!("remote.taken")).small().color(red(ui)));
                    }
                }
            }
        });
        out
    }
}

// ---------------------------------------------------------------------------------------------
// Patches

/// Make a patch of some of the changed files.
pub struct CreatePatchDlg {
    pub tab: String,
    /// (path, untracked, chosen)
    pub files: Vec<(String, bool, bool)>,
}

pub enum CreateOut {
    Nothing,
    Close,
    /// Make it from these files (path, untracked); `copy` = to the clipboard, else to a file.
    Make {
        files: Vec<(String, bool)>,
        copy: bool,
    },
}

impl CreatePatchDlg {
    pub fn ui(&mut self, ui: &mut Ui) -> CreateOut {
        let mut out = CreateOut::Nothing;
        ui.label(tr!("patch.choose_files"));
        ui.horizontal(|ui| {
            if ui.small_button(tr!("patch.all")).clicked() {
                self.files.iter_mut().for_each(|f| f.2 = true);
            }
            if ui.small_button(tr!("patch.none")).clicked() {
                self.files.iter_mut().for_each(|f| f.2 = false);
            }
        });
        let h = (ui.available_height() - 50.0).max(80.0);
        egui::Frame::new()
            .stroke(egui::Stroke::new(
                1.0,
                w11ui::tokens::colors(ui.visuals()).stroke_divider,
            ))
            .corner_radius(w11ui::tokens::radius_md())
            .inner_margin(w11ui::tokens::SPACE_8 as i8)
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .max_height(h)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for (p, untracked, on) in &mut self.files {
                            let text = if *untracked {
                                format!("{p}  ({})", tr!("patch.new_file"))
                            } else {
                                p.clone()
                            };
                            w11ui::check::checkbox(ui, on, text);
                        }
                    });
            });
        let chosen: Vec<(String, bool)> = self
            .files
            .iter()
            .filter(|f| f.2)
            .map(|f| (f.0.clone(), f.1))
            .collect();
        bottom(ui, |ui| {
            if ui
                .add(w11ui::button::standard(tr!("dialog.cancel")).dialog())
                .clicked()
            {
                out = CreateOut::Close;
            }
            if ui
                .add_enabled(
                    !chosen.is_empty(),
                    w11ui::button::standard(tr!("patch.copy")),
                )
                .clicked()
            {
                out = CreateOut::Make {
                    files: chosen.clone(),
                    copy: true,
                };
            }
            if accent_button(ui, tr!("patch.save"), !chosen.is_empty()) {
                out = CreateOut::Make {
                    files: chosen.clone(),
                    copy: false,
                };
            }
        });
        out
    }
}

/// Apply a patch read from a file or the clipboard, after checking it.
pub struct ApplyPatchDlg {
    pub tab: String,
    root: PathBuf,
    pub text: String,
    /// Where it came from, shown at the top.
    source: String,
    how: How,
    checked: Option<Result<String, String>>,
    rx: Option<Receiver<Result<String, String>>>,
    /// The text that was checked, to check again when it changes.
    checked_text: String,
    checked_how: How,
}

pub enum ApplyOut {
    Nothing,
    Close,
    Git(GitAct),
}

impl ApplyPatchDlg {
    pub fn new(tab: String, root: PathBuf, text: String, source: String) -> Self {
        let how = if crate::patch::is_mail(&text) {
            How::Commits
        } else {
            How::WorkTree
        };
        ApplyPatchDlg {
            tab,
            root,
            text,
            source,
            how,
            checked: None,
            rx: None,
            checked_text: String::new(),
            checked_how: how,
        }
    }

    fn check(&mut self) {
        let (tx, rx) = channel();
        let (root, text, how) = (self.root.clone(), self.text.clone(), self.how);
        std::thread::spawn(move || {
            let _ = tx.send(crate::patch::check(&root, &text, how));
        });
        self.rx = Some(rx);
        self.checked_text = self.text.clone();
        self.checked_how = self.how;
    }

    pub fn ui(&mut self, ui: &mut Ui) -> ApplyOut {
        let mut out = ApplyOut::Nothing;
        if let Some(rx) = &self.rx {
            match rx.try_recv() {
                Ok(r) => {
                    self.checked = Some(r);
                    self.rx = None;
                }
                Err(_) => ui
                    .ctx()
                    .request_repaint_after(std::time::Duration::from_millis(100)),
            }
        }
        let empty = self.text.trim().is_empty();
        if self.rx.is_none()
            && !empty
            && (self.text != self.checked_text || self.how != self.checked_how)
        {
            self.check();
        }
        ui.label(weak(ui, self.source.clone()));
        let mail = crate::patch::is_mail(&self.text);
        ui.horizontal(|ui| {
            ui.radio_value(&mut self.how, How::WorkTree, tr!("patch.how_tree"));
            ui.radio_value(&mut self.how, How::Index, tr!("patch.how_index"));
            ui.add_enabled_ui(mail, |ui| {
                ui.radio_value(&mut self.how, How::Commits, tr!("patch.how_commits"))
                    .on_disabled_hover_text(tr!("patch.not_mail"));
            });
        });
        if !mail && self.how == How::Commits {
            self.how = How::WorkTree;
        }
        let h = (ui.available_height() - 110.0).max(100.0);
        egui::ScrollArea::vertical().max_height(h).show(ui, |ui| {
            let r = egui::TextEdit::multiline(&mut self.text)
                .code_editor()
                .hint_text(tr!("patch.paste_here"))
                .desired_width(f32::INFINITY)
                .desired_rows(10)
                .show(ui);
            w11ui::textinput::field(ui, &r, &self.text);
        });
        ui.add_space(4.0);
        let ok = matches!(self.checked, Some(Ok(_))) && self.rx.is_none();
        match (&self.checked, self.rx.is_some(), empty) {
            (_, _, true) => {}
            (_, true, _) => {
                ui.add(egui::Spinner::new().size(w11ui::tokens::ICON_SM));
            }
            (Some(Ok(stat)), _, _) => {
                ui.label(
                    RichText::new(tr!("patch.applies"))
                        .small()
                        .color(w11ui::tokens::colors(ui.visuals()).success),
                );
                egui::ScrollArea::vertical()
                    .id_salt("patch_stat")
                    .max_height(60.0)
                    .show(ui, |ui| {
                        ui.label(RichText::new(stat).monospace().small());
                    });
            }
            (Some(Err(e)), _, _) => {
                ui.label(
                    RichText::new(tr!("patch.does_not_apply"))
                        .small()
                        .strong()
                        .color(red(ui)),
                );
                egui::ScrollArea::vertical()
                    .id_salt("patch_err")
                    .max_height(60.0)
                    .show(ui, |ui| {
                        ui.label(RichText::new(e).monospace().small().color(red(ui)));
                    });
            }
            (None, _, _) => {}
        }
        bottom(ui, |ui| {
            if ui
                .add(w11ui::button::standard(tr!("dialog.cancel")).dialog())
                .clicked()
            {
                out = ApplyOut::Close;
            }
            // `am --3way` may still manage what the plain check refused
            let allowed = ok || (self.how == How::Commits && self.checked.is_some() && !empty);
            if accent_button(ui, tr!("patch.apply"), allowed) {
                out = ApplyOut::Git(GitAct::ApplyPatch {
                    text: self.text.clone(),
                    how: self.how,
                });
            }
        });
        out
    }
}
