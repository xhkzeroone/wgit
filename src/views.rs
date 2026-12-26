//! The inside of a repository tab: command bar, sidebar and the four views.

use std::path::PathBuf;

use egui::{Align, Color32, Layout, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};
use w11ui::ctxmenu;
use w11ui::icons::{self, Icon};

use crate::diff::{self, HunkAction};
use crate::gicons::{self, G};
use crate::git::{FileEntry, Kind};
use crate::ops::{GitAct, ResetMode, short};
use crate::repo::{DiffKey, RepoTab, View};

/// What the window must do after the user clicked something in a repository tab.
#[derive(Clone, Debug)]
pub enum UiAct {
    Git(GitAct),
    NewBranch {
        from: Option<String>,
    },
    RenameBranch(String),
    DeleteBranch(String),
    NewTag {
        at: String,
    },
    Stash,
    StashBranch(usize),
    Open(PathBuf),
    ShowInFolder(PathBuf),
    /// Edit the message of a commit.
    Reword(String),
    /// Prepare a `fixup!` (or `squash!`) commit of the local changes for a commit.
    Fixup {
        hash: String,
        squash: bool,
    },
    /// The interactive rebase dialog from a commit (included) up to HEAD.
    RebaseFrom(String),
    /// Select a commit in History and bring it into view.
    GoTo(String),
    /// Ask for a hash, branch or tag to go to.
    GoToPrompt,
    /// Compare `from` with `to` (`None` = the working tree).
    PickLogPath {
        folder: bool,
    },
    /// A commit as a patch: to the clipboard, or to a file.
    CommitPatch {
        hash: String,
        subject: String,
        copy: bool,
    },
    /// Changed files (path, untracked) as a patch.
    ChangesPatch {
        files: Vec<(String, bool)>,
        copy: bool,
    },
    OpenWeb(WebTarget),
    Compare {
        from: String,
        to: Option<String>,
        path: Option<String>,
    },
    /// History of one file (`None` = whole repository).
    FileHistory(Option<String>),
    /// Blame a file in the working tree (`rev` None) or at a commit.
    Blame {
        rev: Option<String>,
        path: String,
    },
    /// Open the merge editor on a conflicted file.
    Merge(String),
    /// Open a terminal in this folder.
    Terminal(PathBuf),
    Copy(String),
}

/// Id of the commit message box (for keyboard focus and the input method).
pub fn message_id() -> egui::Id {
    egui::Id::unique("wgit-commit-message")
}

/// Flag for the window: the focused text field is multi-line (the commit message).
pub fn multiline_id() -> egui::Id {
    egui::Id::unique("wgit-multiline")
}

pub fn repo_ui(ui: &mut Ui, tab: &mut RepoTab, out: &mut Vec<UiAct>) {
    command_bar(ui, tab, out);
    banners(ui, tab, out);
    egui::Panel::left(("side", &tab.id))
        .resizable(true)
        .default_size(220.0)
        .size_range(160.0..=400.0)
        .frame(
            egui::Frame::new()
                .fill(w11ui::style::title_fill(ui.visuals()))
                .inner_margin(egui::Margin::symmetric(6, 6)),
        )
        .show_separator_line(false)
        .show(ui, |ui| {
            fill(ui);
            sidebar(ui, tab, out)
        });
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(ui.visuals().panel_fill))
        .show(ui, |ui| {
            if let Some(b) = &mut tab.blame {
                match b.ui(ui, format_time) {
                    crate::blame::BlameOut::Commit(h) => {
                        tab.blame = None;
                        set_view(tab, View::History);
                        tab.select_commit(&h);
                    }
                    crate::blame::BlameOut::Close => tab.blame = None,
                    crate::blame::BlameOut::Nothing => {}
                }
                return;
            }
            if tab.blame_loading || tab.compare_loading {
                ui.add_space(30.0);
                ui.vertical_centered(|ui| ui.spinner());
                return;
            }
            if tab.compare.is_some() {
                compare_view(ui, tab, out);
                return;
            }
            match tab.view {
                View::Changes => changes_view(ui, tab, out),
                View::History => history_view(ui, tab, out),
                View::Stashes => stashes_view(ui, tab, out),
                View::Console => console_view(ui, tab),
            }
        });
}

// ---------------------------------------------------------------------------------------------
// Command bar

fn command_bar(ui: &mut Ui, tab: &mut RepoTab, out: &mut Vec<UiAct>) {
    egui::Panel::top(("cmdbar", &tab.id))
        .frame(
            egui::Frame::new()
                .fill(ui.visuals().panel_fill)
                .inner_margin(egui::Margin {
                    left: 8,
                    right: 8,
                    top: 5,
                    bottom: 5,
                }),
        )
        .show_separator_line(true)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                let idle = tab.busy.is_none();
                // current branch, with the branch menu
                let mut label = tab.branch_label();
                if let Some(s) = &tab.status {
                    if s.ahead > 0 {
                        label.push_str(&format!("  ↑{}", s.ahead));
                    }
                    if s.behind > 0 {
                        label.push_str(&format!("  ↓{}", s.behind));
                    }
                }
                let resp = gicons::text_button(ui, G::Branch, &label, true)
                    .on_hover_text(tr!("bar.branch_tip"));
                egui::Popup::menu(&resp).show(|ui| branch_menu(ui, tab, out));
                separator(ui);
                ui.add_enabled_ui(idle, |ui| {
                    if gicons::text_button(ui, G::Fetch, &tr!("bar.fetch"), false)
                        .on_hover_text(tr!("bar.fetch_tip"))
                        .clicked()
                    {
                        out.push(UiAct::Git(GitAct::Fetch));
                    }
                    let (r, arrow) = gicons::split_button(ui, G::Pull, &tr!("bar.pull"));
                    let r = r.on_hover_text(tr!("bar.pull_tip"));
                    if r.clicked() && !arrow {
                        out.push(UiAct::Git(GitAct::Pull { rebase: false }));
                    }
                    egui::Popup::menu(&r)
                        .open_memory(arrow.then_some(egui::SetOpenCommand::Toggle))
                        .show(|ui| {
                            ctxmenu::begin(ui);
                            if ctxmenu::item(ui, None, &tr!("bar.pull_merge"), "", true).clicked() {
                                out.push(UiAct::Git(GitAct::Pull { rebase: false }));
                                ui.close();
                            }
                            if ctxmenu::item(ui, None, &tr!("bar.pull_rebase"), "", true).clicked()
                            {
                                out.push(UiAct::Git(GitAct::Pull { rebase: true }));
                                ui.close();
                            }
                        });
                    let (r, arrow) = gicons::split_button(ui, G::Push, &tr!("bar.push"));
                    let r = r.on_hover_text(tr!("bar.push_tip"));
                    if r.clicked() && !arrow {
                        out.push(UiAct::Git(GitAct::Push { force: false }));
                    }
                    egui::Popup::menu(&r)
                        .open_memory(arrow.then_some(egui::SetOpenCommand::Toggle))
                        .show(|ui| {
                            ctxmenu::begin(ui);
                            if ctxmenu::item(ui, None, &tr!("bar.push"), "Ctrl+Shift+K", true)
                                .clicked()
                            {
                                out.push(UiAct::Git(GitAct::Push { force: false }));
                                ui.close();
                            }
                            if ctxmenu::item(ui, None, &tr!("bar.push_force"), "", true).clicked() {
                                out.push(UiAct::Git(GitAct::Push { force: true }));
                                ui.close();
                            }
                            if ctxmenu::item(ui, None, &tr!("bar.push_tags"), "", true).clicked() {
                                out.push(UiAct::Git(GitAct::PushTags));
                                ui.close();
                            }
                        });
                    separator(ui);
                    if gicons::text_button(ui, G::Stash, &tr!("bar.stash"), false)
                        .on_hover_text(tr!("bar.stash_tip"))
                        .clicked()
                    {
                        out.push(UiAct::Stash);
                    }
                });
                if icons::button(ui, Icon::Refresh, &tr!("bar.refresh"), false).clicked() {
                    tab.refresh();
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    // at the right edge, under the window's close button
                    if icons::button(ui, Icon::Terminal, &tr!("bar.terminal"), false).clicked() {
                        out.push(UiAct::Terminal(tab.root.clone()));
                    }
                    ui.add_space(6.0);
                    if let Some(b) = &tab.busy {
                        ui.label(RichText::new(b).color(ui.visuals().weak_text_color()));
                        ui.add(egui::Spinner::new().size(14.0));
                    } else if let Some((n, _)) = &tab.notice {
                        ui.label(
                            RichText::new(format!("✓ {n}")).color(ui.visuals().weak_text_color()),
                        );
                    }
                });
            });
        });
}

/// egui keeps a panel at the size its content used: claim the whole panel, so a panel keeps the
/// size the user dragged it to whatever it shows.
fn fill(ui: &mut Ui) {
    let r = ui.max_rect();
    ui.expand_to_include_rect(r);
}

/// A view's title row: the title on the left, `buttons` (added right to left) on the right,
/// with room around them.
fn header(ui: &mut Ui, title: &str, buttons: impl FnOnce(&mut Ui)) {
    header_row(ui, |ui| {
        ui.label(RichText::new(title).strong());
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add_space(12.0);
            buttons(ui);
        });
    });
}

/// A 30 px row with room above and on the left, for a view's title and buttons.
fn header_row(ui: &mut Ui, contents: impl FnOnce(&mut Ui)) {
    ui.add_space(6.0);
    let size = egui::vec2(ui.available_width(), 30.0);
    ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| {
        ui.add_space(10.0);
        contents(ui);
    });
    ui.add_space(2.0);
}

fn separator(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(9.0, 24.0), Sense::hover());
    ui.painter().vline(
        r.center().x,
        r.y_range().shrink(3.0),
        Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color),
    );
}

fn branch_menu(ui: &mut Ui, tab: &RepoTab, out: &mut Vec<UiAct>) {
    ctxmenu::begin(ui);
    if ctxmenu::item(ui, Some(Icon::Plus), &tr!("branch.new"), "", true).clicked() {
        out.push(UiAct::NewBranch { from: None });
        ui.close();
    }
    ctxmenu::separator(ui);
    egui::ScrollArea::vertical()
        .max_height(420.0)
        .show(ui, |ui| {
            for b in tab.refs.local() {
                let head = b.head;
                let icon = move |ui: &Ui, r: Rect, c: Color32| {
                    if head {
                        icons::paint(ui.painter(), r.shrink(1.0), Icon::Check, c)
                    } else {
                        gicons::paint(ui.painter(), r, G::Branch, c)
                    }
                };
                let r = ctxmenu::row(
                    ui,
                    Some(&icon),
                    &b.name,
                    &track_short(&b.track),
                    true,
                    false,
                    false,
                );
                if r.clicked() {
                    if !b.head {
                        out.push(UiAct::Git(GitAct::Checkout(b.name.clone())));
                    }
                    ui.close();
                }
            }
            let remote: Vec<_> = tab.refs.remote().collect();
            if !remote.is_empty() {
                ctxmenu::separator(ui);
                ctxmenu::submenu_with(
                    ui,
                    Some(Box::new(|ui: &Ui, r: Rect, c: Color32| {
                        gicons::paint(ui.painter(), r, G::Cloud, c)
                    })),
                    &tr!("branch.remote"),
                    |ui| {
                        egui::ScrollArea::vertical()
                            .max_height(420.0)
                            .show(ui, |ui| {
                                for b in &remote {
                                    if ctxmenu::item(ui, None, &b.name, "", true).clicked() {
                                        out.push(UiAct::Git(GitAct::CheckoutRemote(
                                            b.name.clone(),
                                        )));
                                        ui.close();
                                    }
                                }
                            });
                    },
                );
            }
        });
}

fn banners(ui: &mut Ui, tab: &mut RepoTab, out: &mut Vec<UiAct>) {
    let op = tab.status.as_ref().and_then(|s| s.in_progress);
    if let Some(op) = op {
        let conflicts = tab.files().filter(|f| f.kind == Kind::Conflict).count();
        info_bar(
            ui,
            format!("op-{}", tab.id),
            Color32::from_rgb(0xE0, 0xA0, 0x20),
            |ui| {
                let text = if conflicts > 0 {
                    tr!("banner.conflicts", op = op.verb(), n = conflicts)
                } else {
                    tr!("banner.in_progress", op = op.verb())
                };
                ui.label(text);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button(tr!("banner.abort")).clicked() {
                        out.push(UiAct::Git(GitAct::Abort));
                    }
                    if op != crate::git::InProgress::Merge
                        && ui.button(tr!("banner.skip")).clicked()
                    {
                        out.push(UiAct::Git(GitAct::Skip));
                    }
                    if ui
                        .add_enabled(conflicts == 0, egui::Button::new(tr!("banner.continue")))
                        .clicked()
                    {
                        out.push(UiAct::Git(GitAct::Continue));
                    }
                });
            },
        );
    }
    let mut close = false;
    if let Some(e) = &tab.error {
        info_bar(
            ui,
            format!("err-{}", tab.id),
            Color32::from_rgb(0xD1, 0x34, 0x38),
            |ui| {
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                    if icons::button(ui, Icon::Close, &tr!("banner.dismiss"), false).clicked() {
                        close = true;
                    }
                    if ui.small_button(tr!("banner.console")).clicked() {
                        tab.view = View::Console;
                    }
                    ui.with_layout(Layout::left_to_right(Align::Min), |ui| {
                        let text: String = e.lines().take(6).collect::<Vec<_>>().join("\n");
                        ui.add(egui::Label::new(RichText::new(text).monospace()).wrap());
                    });
                });
            },
        );
    }
    if close {
        tab.error = None;
    }
}

fn info_bar(ui: &mut Ui, id: String, color: Color32, add: impl FnOnce(&mut Ui)) {
    egui::Panel::top(id)
        .frame(
            egui::Frame::new()
                .fill(color.gamma_multiply(0.16))
                .stroke(Stroke::new(1.0, color.gamma_multiply(0.5)))
                .inner_margin(egui::Margin::symmetric(10, 6)),
        )
        .show_separator_line(false)
        .show(ui, |ui| {
            ui.horizontal(|ui| add(ui));
        });
}

// ---------------------------------------------------------------------------------------------
// Sidebar

fn sidebar(ui: &mut Ui, tab: &mut RepoTab, out: &mut Vec<UiAct>) {
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            let n = tab.change_count();
            let views = [
                (View::Changes, G::Changes, tr!("view.changes"), n),
                (View::History, G::History, tr!("view.history"), 0),
                (
                    View::Stashes,
                    G::Stash,
                    tr!("view.stashes"),
                    tab.refs.stashes.len(),
                ),
            ];
            for (v, g, name, count) in views {
                let text = if count > 0 {
                    format!("{name}  ({count})")
                } else {
                    name
                };
                if icons::side_row_custom(ui, &text, tab.view == v, 0.0, false, |ui, r| {
                    gicons::paint(ui.painter(), r.shrink(1.0), g, gicons::accent(ui, g))
                })
                .clicked()
                {
                    set_view(tab, v);
                }
            }
            if icons::side_row(
                ui,
                Icon::Terminal,
                &tr!("view.console"),
                tab.view == View::Console,
                0.0,
            )
            .clicked()
            {
                set_view(tab, View::Console);
            }
            ui.add_space(10.0);
            section(ui, &tr!("side.branches"));
            let head = tab.refs.local().find(|b| b.head).map(|b| b.name.clone());
            let web_host = tab.web().map(|w| w.host.name());
            let locals: Vec<_> = tab.refs.local().cloned().collect();
            for b in &locals {
                let sel =
                    tab.view == View::History && tab.log_branch.as_deref() == Some(b.name.as_str());
                let label = if b.track.is_empty() {
                    b.name.clone()
                } else {
                    format!("{}  {}", b.name, track_short(&b.track))
                };
                let r = icons::side_row_custom(ui, &label, sel, 0.0, false, |ui, r| {
                    let c = if b.head {
                        gicons::accent(ui, G::Branch)
                    } else {
                        ui.visuals().weak_text_color()
                    };
                    gicons::paint(ui.painter(), r.shrink(2.0), G::Branch, c);
                });
                let r = if b.head {
                    r.on_hover_text(tr!("side.current", name = b.name))
                } else {
                    r.on_hover_text(
                        b.upstream
                            .as_deref()
                            .map(|u| tr!("side.tracks", name = u))
                            .unwrap_or_default(),
                    )
                };
                if b.head {
                    ui.painter().circle_filled(
                        pos2(r.rect.max.x - 10.0, r.rect.center().y),
                        3.5,
                        gicons::accent(ui, G::Branch),
                    );
                }
                if r.clicked() {
                    show_branch(tab, Some(b.name.clone()));
                }
                if r.double_clicked() && !b.head {
                    out.push(UiAct::Git(GitAct::Checkout(b.name.clone())));
                }
                let web = tab.web_branch(&b.name).and(web_host);
                r.context_menu(|ui| local_branch_menu(ui, b, head.as_deref(), web, out));
            }
            let remotes: Vec<_> = tab.refs.remote().cloned().collect();
            if !remotes.is_empty() {
                ui.add_space(8.0);
                egui::CollapsingHeader::new(RichText::new(tr!("side.remote")).small().strong())
                    .id_salt(("remotes", &tab.id))
                    .default_open(false)
                    .show(ui, |ui| {
                        for b in &remotes {
                            let sel = tab.view == View::History
                                && tab.log_branch.as_deref() == Some(b.name.as_str());
                            let r =
                                icons::side_row_custom(ui, &b.name, sel, 0.0, false, |ui, r| {
                                    gicons::paint(
                                        ui.painter(),
                                        r.shrink(2.0),
                                        G::Cloud,
                                        ui.visuals().weak_text_color(),
                                    )
                                });
                            if r.clicked() {
                                show_branch(tab, Some(b.name.clone()));
                            }
                            if r.double_clicked() {
                                out.push(UiAct::Git(GitAct::CheckoutRemote(b.name.clone())));
                            }
                            r.context_menu(|ui| {
                                ctxmenu::begin(ui);
                                if ctxmenu::item(ui, None, &tr!("menu.checkout"), "", true)
                                    .clicked()
                                {
                                    out.push(UiAct::Git(GitAct::CheckoutRemote(b.name.clone())));
                                    ui.close();
                                }
                                ctxmenu::separator(ui);
                                compare_items(ui, &b.name, false, out);
                                if web_host.is_some() {
                                    web_item(ui, web_host, WebTarget::Branch(b.name.clone()), out);
                                    ctxmenu::separator(ui);
                                }
                                if ctxmenu::item(
                                    ui,
                                    Some(Icon::Plus),
                                    &tr!("menu.new_branch_from", name = b.name),
                                    "",
                                    true,
                                )
                                .clicked()
                                {
                                    out.push(UiAct::NewBranch {
                                        from: Some(b.name.clone()),
                                    });
                                    ui.close();
                                }
                                ctxmenu::separator(ui);
                                if let Some(h) = &head {
                                    if ctxmenu::row(
                                        ui,
                                        Some(&|ui: &Ui, r: Rect, c: Color32| {
                                            gicons::paint(ui.painter(), r, G::Merge, c)
                                        }),
                                        &tr!("menu.merge_into", name = b.name, into = h),
                                        "",
                                        true,
                                        false,
                                        false,
                                    )
                                    .clicked()
                                    {
                                        out.push(UiAct::Git(GitAct::Merge(b.name.clone())));
                                        ui.close();
                                    }
                                    if ctxmenu::item(
                                        ui,
                                        None,
                                        &tr!("menu.rebase_onto", name = h, onto = b.name),
                                        "",
                                        true,
                                    )
                                    .clicked()
                                    {
                                        out.push(UiAct::Git(GitAct::Rebase(b.name.clone())));
                                        ui.close();
                                    }
                                    ctxmenu::separator(ui);
                                }
                                if ctxmenu::item(
                                    ui,
                                    Some(Icon::Delete),
                                    &tr!("menu.delete_remote"),
                                    "",
                                    true,
                                )
                                .clicked()
                                {
                                    out.push(UiAct::Git(GitAct::DeleteRemoteBranch(
                                        b.name.clone(),
                                    )));
                                    ui.close();
                                }
                            });
                        }
                    });
            }
            let tags = tab.refs.tags.clone();
            if !tags.is_empty() {
                egui::CollapsingHeader::new(RichText::new(tr!("side.tags")).small().strong())
                    .id_salt(("tags", &tab.id))
                    .default_open(false)
                    .show(ui, |ui| {
                        for t in tags.iter().rev() {
                            let sel = tab.view == View::History
                                && tab.log_branch.as_deref() == Some(t.as_str());
                            let r = icons::side_row_custom(ui, t, sel, 0.0, false, |ui, r| {
                                gicons::paint(
                                    ui.painter(),
                                    r.shrink(2.0),
                                    G::Tag,
                                    gicons::accent(ui, G::Tag),
                                )
                            });
                            if r.clicked() {
                                show_branch(tab, Some(t.clone()));
                            }
                            r.context_menu(|ui| {
                                ctxmenu::begin(ui);
                                if ctxmenu::item(ui, None, &tr!("menu.checkout"), "", true)
                                    .clicked()
                                {
                                    out.push(UiAct::Git(GitAct::CheckoutCommit(t.clone())));
                                    ui.close();
                                }
                                ctxmenu::separator(ui);
                                compare_items(ui, t, false, out);
                                if ctxmenu::item(
                                    ui,
                                    Some(Icon::Plus),
                                    &tr!("menu.new_branch_from", name = t),
                                    "",
                                    true,
                                )
                                .clicked()
                                {
                                    out.push(UiAct::NewBranch {
                                        from: Some(t.clone()),
                                    });
                                    ui.close();
                                }
                                if ctxmenu::item(
                                    ui,
                                    Some(Icon::Copy),
                                    &tr!("menu.copy_name"),
                                    "",
                                    true,
                                )
                                .clicked()
                                {
                                    out.push(UiAct::Copy(t.clone()));
                                    ui.close();
                                }
                                ctxmenu::separator(ui);
                                if ctxmenu::item(
                                    ui,
                                    Some(Icon::Delete),
                                    &tr!("menu.delete_tag"),
                                    "",
                                    true,
                                )
                                .clicked()
                                {
                                    out.push(UiAct::Git(GitAct::DeleteTag(t.clone())));
                                    ui.close();
                                }
                            });
                        }
                    });
            }
        });
}

/// A page of the repository on its host.
#[derive(Clone, Debug)]
pub enum WebTarget {
    Repo,
    Commit(String),
    Branch(String),
    File { rev: String, path: String },
}

/// "Open on GitHub" (or the repository's host), when there is one.
fn web_item(ui: &mut Ui, host: Option<&str>, target: WebTarget, out: &mut Vec<UiAct>) {
    let Some(h) = host else { return };
    if ctxmenu::item(ui, None, &tr!("menu.open_web", host = h), "", true).clicked() {
        out.push(UiAct::OpenWeb(target));
        ui.close();
    }
}

/// "Copy as patch" and "Create patch…".
fn patch_items(ui: &mut Ui, make: impl Fn(bool) -> UiAct, out: &mut Vec<UiAct>) {
    if ctxmenu::item(ui, Some(Icon::Copy), &tr!("menu.copy_patch"), "", true).clicked() {
        out.push(make(true));
        ui.close();
    }
    if ctxmenu::item(ui, None, &tr!("menu.create_patch_here"), "", true).clicked() {
        out.push(make(false));
        ui.close();
    }
}

/// "Compare with current" and "Show diff with working tree" for a branch or tag.
fn compare_items(ui: &mut Ui, name: &str, is_head: bool, out: &mut Vec<UiAct>) {
    if ctxmenu::item(ui, None, &tr!("menu.compare_current"), "", !is_head).clicked() {
        out.push(UiAct::Compare {
            from: "HEAD".into(),
            to: Some(name.to_owned()),
            path: None,
        });
        ui.close();
    }
    if ctxmenu::item(ui, None, &tr!("menu.diff_worktree"), "", true).clicked() {
        out.push(UiAct::Compare {
            from: name.to_owned(),
            to: None,
            path: None,
        });
        ui.close();
    }
    ctxmenu::separator(ui);
}

fn local_branch_menu(
    ui: &mut Ui,
    b: &crate::git::Branch,
    head: Option<&str>,
    web: Option<&str>,
    out: &mut Vec<UiAct>,
) {
    ctxmenu::begin(ui);
    if ctxmenu::item(ui, None, &tr!("menu.checkout"), "", !b.head).clicked() {
        out.push(UiAct::Git(GitAct::Checkout(b.name.clone())));
        ui.close();
    }
    ctxmenu::separator(ui);
    compare_items(ui, &b.name, b.head, out);
    if web.is_some() {
        web_item(ui, web, WebTarget::Branch(b.name.clone()), out);
        ctxmenu::separator(ui);
    }
    if ctxmenu::item(
        ui,
        Some(Icon::Plus),
        &tr!("menu.new_branch_from", name = b.name),
        "",
        true,
    )
    .clicked()
    {
        out.push(UiAct::NewBranch {
            from: Some(b.name.clone()),
        });
        ui.close();
    }
    if let Some(h) = head.filter(|h| *h != b.name) {
        ctxmenu::separator(ui);
        if ctxmenu::row(
            ui,
            Some(&|ui: &Ui, r: Rect, c: Color32| gicons::paint(ui.painter(), r, G::Merge, c)),
            &tr!("menu.merge_into", name = b.name, into = h),
            "",
            true,
            false,
            false,
        )
        .clicked()
        {
            out.push(UiAct::Git(GitAct::Merge(b.name.clone())));
            ui.close();
        }
        if ctxmenu::item(
            ui,
            None,
            &tr!("menu.rebase_onto", name = h, onto = b.name),
            "",
            true,
        )
        .clicked()
        {
            out.push(UiAct::Git(GitAct::Rebase(b.name.clone())));
            ui.close();
        }
    }
    ctxmenu::separator(ui);
    if b.head && ctxmenu::item(ui, None, &tr!("bar.push"), "", true).clicked() {
        out.push(UiAct::Git(GitAct::Push { force: false }));
        ui.close();
    }
    if ctxmenu::item(ui, Some(Icon::Rename), &tr!("menu.rename"), "", true).clicked() {
        out.push(UiAct::RenameBranch(b.name.clone()));
        ui.close();
    }
    if ctxmenu::item(ui, Some(Icon::Copy), &tr!("menu.copy_name"), "", true).clicked() {
        out.push(UiAct::Copy(b.name.clone()));
        ui.close();
    }
    if ctxmenu::item(ui, Some(Icon::Delete), &tr!("menu.delete"), "", !b.head).clicked() {
        out.push(UiAct::DeleteBranch(b.name.clone()));
        ui.close();
    }
}

fn track_short(t: &str) -> String {
    // "[ahead 1, behind 2]" -> "↑1 ↓2"
    let t = t.trim_matches(|c| c == '[' || c == ']');
    t.split(", ")
        .map(|p| {
            if let Some(n) = p.strip_prefix("ahead ") {
                format!("↑{n}")
            } else if let Some(n) = p.strip_prefix("behind ") {
                format!("↓{n}")
            } else {
                p.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn section(ui: &mut Ui, title: &str) {
    ui.add_space(2.0);
    ui.label(
        RichText::new(title)
            .small()
            .strong()
            .color(ui.visuals().weak_text_color()),
    );
    ui.add_space(2.0);
}

pub fn set_view(tab: &mut RepoTab, v: View) {
    if tab.view == v {
        return;
    }
    tab.view = v;
    tab.diff = None;
    tab.diff_key = None;
    match v {
        View::History => {
            if !tab.log_loaded {
                tab.load_log();
            } else if let Some(i) = tab.sel_change {
                reshow_change(tab, i);
            }
        }
        View::Changes => {
            if let Some((p, s)) = tab.sel_file.clone() {
                tab.select_file(&p, s);
            }
        }
        View::Stashes => {
            if let Some(i) = tab.sel_stash {
                tab.select_stash(i);
            }
        }
        View::Console => {}
    }
}

fn show_branch(tab: &mut RepoTab, b: Option<String>) {
    let changed = tab.log_branch != b;
    tab.log_branch = b;
    if tab.view != View::History {
        set_view(tab, View::History);
        if changed {
            tab.load_log();
        }
    } else if changed {
        tab.load_log();
    }
}

/// Context-menu items that bring `path` as it is in `rev` (and, when given, in `before`) back
/// into the working tree.
fn get_file_items(
    ui: &mut Ui,
    tab: &RepoTab,
    path: &str,
    rev: Option<String>,
    before: Option<(String, String)>,
    out: &mut Vec<UiAct>,
) {
    let overwrite = tab.files().any(|f| f.path == path);
    if let Some(rev) = rev
        && ctxmenu::item(
            ui,
            Some(Icon::Downloads),
            &tr!("menu.get_file"),
            "",
            tab.busy.is_none(),
        )
        .clicked()
    {
        out.push(UiAct::Git(GitAct::GetFile {
            rev,
            path: path.to_owned(),
            overwrite,
        }));
        ui.close();
    }
    if let Some((rev, p)) = before
        && ctxmenu::item(
            ui,
            None,
            &tr!("menu.get_file_before"),
            "",
            tab.busy.is_none(),
        )
        .clicked()
    {
        let overwrite = tab.files().any(|f| f.path == p);
        out.push(UiAct::Git(GitAct::GetFile {
            rev,
            path: p,
            overwrite,
        }));
        ui.close();
    }
}

fn reshow_change(tab: &mut RepoTab, i: usize) {
    let Some(d) = &tab.detail else { return };
    if let Some(c) = d.files.get(i) {
        let k = DiffKey::Commit {
            hash: d.hash.clone(),
            path: c.path.clone(),
            orig: c.orig.clone(),
        };
        tab.sel_change = Some(i);
        tab.show_diff(k);
    }
}

// ---------------------------------------------------------------------------------------------
// Changes

fn status_color(ui: &Ui, c: char) -> Color32 {
    let dark = ui.visuals().dark_mode;
    match c {
        'A' | '?' => {
            if dark {
                Color32::from_rgb(0x73, 0xC9, 0x91)
            } else {
                Color32::from_rgb(0x1A, 0x7F, 0x37)
            }
        }
        'D' => {
            if dark {
                Color32::from_rgb(0xF1, 0x70, 0x70)
            } else {
                Color32::from_rgb(0xCF, 0x22, 0x2E)
            }
        }
        'R' | 'C' => {
            if dark {
                Color32::from_rgb(0x6C, 0xB6, 0xFF)
            } else {
                Color32::from_rgb(0x09, 0x69, 0xDA)
            }
        }
        'U' | '!' => {
            if dark {
                Color32::from_rgb(0xF0, 0xA0, 0x40)
            } else {
                Color32::from_rgb(0xBC, 0x4C, 0x00)
            }
        }
        _ => {
            if dark {
                Color32::from_rgb(0xE2, 0xC0, 0x8D)
            } else {
                Color32::from_rgb(0x9A, 0x67, 0x00)
            }
        }
    }
}

/// One file row; returns (row response, clicked the +/- button).
fn file_row(
    ui: &mut Ui,
    path: &str,
    orig: Option<&str>,
    letter: char,
    selected: bool,
    button: Option<(Icon, String)>,
) -> (egui::Response, bool) {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::click());
    let mut hit = false;
    if ui.is_rect_visible(rect) {
        let v = ui.style().interact_selectable(&resp, selected);
        if selected || resp.hovered() {
            ui.painter().rect_filled(rect, 4.0, v.weak_bg_fill);
        }
        let ext = path
            .rsplit_once('.')
            .map(|(_, e)| e.to_lowercase())
            .unwrap_or_default();
        let ir = Rect::from_center_size(pos2(rect.min.x + 14.0, rect.center().y), vec2(16.0, 16.0));
        icons::file(ui, ir, icons::FileKind::Other, &ext);
        let (dir, name) = match path.rsplit_once('/') {
            Some((d, n)) => (d, n),
            None => ("", path),
        };
        let right = rect.max.x - 22.0 - if button.is_some() { 24.0 } else { 0.0 };
        let clip = Rect::from_min_max(pos2(ir.max.x + 6.0, rect.min.y), pos2(right, rect.max.y));
        let body = egui::TextStyle::Body.resolve(ui.style());
        let small = egui::TextStyle::Small.resolve(ui.style());
        let p = ui.painter().with_clip_rect(clip);
        let strike = letter == 'D';
        let g = p.layout_no_wrap(name.to_owned(), body, ui.visuals().text_color());
        let x = clip.min.x;
        let w = g.size().x;
        p.galley(
            pos2(x, rect.center().y - g.size().y / 2.0),
            g,
            ui.visuals().text_color(),
        );
        if strike {
            p.hline(
                x..=x + w,
                rect.center().y,
                Stroke::new(1.0, ui.visuals().text_color()),
            );
        }
        let dir_text = match orig {
            Some(o) => format!("← {o}"),
            None => dir.to_owned(),
        };
        if !dir_text.is_empty() {
            p.text(
                pos2(x + w + 8.0, rect.center().y),
                egui::Align2::LEFT_CENTER,
                dir_text,
                small,
                ui.visuals().weak_text_color(),
            );
        }
        ui.painter().text(
            pos2(rect.max.x - 12.0, rect.center().y),
            egui::Align2::CENTER_CENTER,
            letter.to_string(),
            egui::TextStyle::Monospace.resolve(ui.style()),
            status_color(ui, letter),
        );
        if let Some((icon, tip)) = button {
            if resp.hovered() || selected {
                let br = Rect::from_center_size(
                    pos2(rect.max.x - 36.0, rect.center().y),
                    vec2(20.0, 20.0),
                );
                let b = ui
                    .interact(
                        br,
                        ui.scope_id().with(("filebtn", path, selected)),
                        Sense::click(),
                    )
                    .on_hover_text(tip);
                if b.hovered() {
                    ui.painter()
                        .rect_filled(br, 4.0, ui.visuals().widgets.hovered.bg_fill);
                }
                icons::paint(
                    ui.painter(),
                    br.shrink(5.0),
                    icon,
                    ui.visuals().text_color(),
                );
                hit = b.clicked();
            }
        }
    }
    (resp.on_hover_text(path), hit)
}

fn group_header(ui: &mut Ui, title: &str, n: usize, buttons: &[(Icon, String)]) -> Option<usize> {
    let mut clicked = None;
    ui.horizontal(|ui| {
        ui.add_space(4.0);
        ui.label(
            RichText::new(format!("{title}  {n}"))
                .small()
                .strong()
                .color(ui.visuals().weak_text_color()),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            for (i, (icon, tip)) in buttons.iter().enumerate().rev() {
                if icons::button(ui, *icon, tip, false).clicked() {
                    clicked = Some(i);
                }
            }
        });
    });
    clicked
}

fn file_menu(ui: &mut Ui, tab: &RepoTab, f: &FileEntry, staged: bool, out: &mut Vec<UiAct>) {
    ctxmenu::begin(ui);
    let full = tab.root.join(&f.path);
    if f.kind == Kind::Conflict {
        if ctxmenu::item(ui, None, &tr!("menu.accept_ours"), "", true).clicked() {
            out.push(UiAct::Git(GitAct::Ours(vec![f.path.clone()])));
            ui.close();
        }
        if ctxmenu::item(ui, None, &tr!("menu.accept_theirs"), "", true).clicked() {
            out.push(UiAct::Git(GitAct::Theirs(vec![f.path.clone()])));
            ui.close();
        }
        if ctxmenu::item(ui, None, &tr!("merge.open"), "", true).clicked() {
            out.push(UiAct::Merge(f.path.clone()));
            ui.close();
        }
        if ctxmenu::item(ui, Some(Icon::Check), &tr!("menu.mark_resolved"), "", true).clicked() {
            out.push(UiAct::Git(GitAct::Resolved(f.path.clone())));
            ui.close();
        }
        ctxmenu::separator(ui);
    } else if staged {
        if ctxmenu::item(ui, None, &tr!("menu.unstage"), "", true).clicked() {
            out.push(UiAct::Git(GitAct::Unstage(vec![f.path.clone()])));
            ui.close();
        }
    } else {
        if ctxmenu::item(ui, Some(Icon::Plus), &tr!("menu.stage"), "", true).clicked() {
            out.push(UiAct::Git(GitAct::Stage(vec![f.path.clone()])));
            ui.close();
        }
        let label = if f.kind == Kind::Untracked {
            tr!("menu.delete_file")
        } else {
            tr!("menu.discard")
        };
        if ctxmenu::item(ui, Some(Icon::Delete), &label, "", true).clicked() {
            out.push(UiAct::Git(GitAct::Discard(vec![f.clone()])));
            ui.close();
        }
    }
    ctxmenu::separator(ui);
    let tracked = f.kind != Kind::Untracked;
    if ctxmenu::item(ui, None, &tr!("menu.file_history"), "", tracked).clicked() {
        out.push(UiAct::FileHistory(Some(f.path.clone())));
        ui.close();
    }
    if ctxmenu::item(ui, None, &tr!("menu.blame"), "", tracked && full.exists()).clicked() {
        out.push(UiAct::Blame {
            rev: None,
            path: f.path.clone(),
        });
        ui.close();
    }
    if f.kind != Kind::Conflict {
        ctxmenu::separator(ui);
        let file = (f.path.clone(), f.kind == Kind::Untracked);
        patch_items(
            ui,
            |copy| UiAct::ChangesPatch {
                files: vec![file.clone()],
                copy,
            },
            out,
        );
    }
    ctxmenu::separator(ui);
    if ctxmenu::item(ui, Some(Icon::Open), &tr!("menu.open"), "", full.exists()).clicked() {
        out.push(UiAct::Open(full.clone()));
        ui.close();
    }
    if ctxmenu::item(ui, None, &tr!("menu.show_in_folder"), "", true).clicked() {
        out.push(UiAct::ShowInFolder(full.clone()));
        ui.close();
    }
    if ctxmenu::item(ui, Some(Icon::Copy), &tr!("menu.copy_path"), "", true).clicked() {
        out.push(UiAct::Copy(f.path.clone()));
        ui.close();
    }
    if f.kind == Kind::Untracked && ctxmenu::item(ui, None, &tr!("menu.ignore"), "", true).clicked()
    {
        out.push(UiAct::Git(GitAct::Ignore(f.path.clone())));
        ui.close();
    }
}

fn changes_view(ui: &mut Ui, tab: &mut RepoTab, out: &mut Vec<UiAct>) {
    egui::Panel::left(("changes_list", &tab.id))
        .resizable(true)
        .default_size(360.0)
        .size_range(240.0..=ui.available_width().max(300.0) * 0.7)
        .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(6, 6)))
        .show(ui, |ui| {
            fill(ui);
            egui::Panel::bottom(("commit_box", &tab.id))
                .frame(egui::Frame::new().inner_margin(egui::Margin {
                    left: 2,
                    right: 2,
                    top: 8,
                    bottom: 2,
                }))
                .show_separator_line(true)
                .show(ui, |ui| commit_box(ui, tab, out));
            egui::CentralPanel::default()
                .frame(egui::Frame::new())
                .show(ui, |ui| file_lists(ui, tab, out));
        });
    egui::CentralPanel::default()
        .frame(egui::Frame::new())
        .show(ui, |ui| {
            if let Some(m) = &mut tab.merge {
                match m.ui(ui) {
                    crate::merge::MergeOut::Apply(text) => {
                        let path = m.path.clone();
                        out.push(UiAct::Git(GitAct::WriteResolved { path, text }));
                    }
                    crate::merge::MergeOut::Close => tab.merge = None,
                    crate::merge::MergeOut::Nothing => {}
                }
                return;
            }
            if tab.merge_loading.is_some() {
                ui.add_space(30.0);
                ui.vertical_centered(|ui| ui.spinner());
                return;
            }
            let Some((path, staged)) = tab.sel_file.clone() else {
                empty_note(
                    ui,
                    &if tab.status.is_none() {
                        tr!("changes.loading")
                    } else if tab.change_count() == 0 {
                        tr!("changes.clean")
                    } else {
                        tr!("changes.pick")
                    },
                );
                return;
            };
            let entry = tab.files().find(|f| f.path == path).cloned();
            // header: path and file buttons
            header_row(ui, |ui| {
                ui.label(RichText::new(&path).strong());
                ui.label(
                    RichText::new(if staged {
                        tr!("changes.staged_tag")
                    } else {
                        tr!("changes.unstaged_tag")
                    })
                    .small()
                    .color(ui.visuals().weak_text_color()),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_space(12.0);
                    if let Some(f) = &entry {
                        if icons::button(ui, Icon::Open, &tr!("menu.open"), false).clicked() {
                            out.push(UiAct::Open(tab.root.join(&f.path)));
                        }
                        if staged {
                            if ui.button(tr!("menu.unstage")).clicked() {
                                out.push(UiAct::Git(GitAct::Unstage(vec![f.path.clone()])));
                            }
                        } else if f.kind == Kind::Conflict {
                            let b = egui::Button::new(tr!("merge.open"))
                                .fill(w11ui::style::accent(ui.visuals()));
                            if ui.add(b).clicked() {
                                out.push(UiAct::Merge(f.path.clone()));
                            }
                        } else if ui.button(tr!("menu.stage")).clicked() {
                            out.push(UiAct::Git(GitAct::Stage(vec![f.path.clone()])));
                        }
                    }
                });
            });
            ui.separator();
            let actions: Vec<(HunkAction, String)> = match &entry {
                Some(f) if f.kind == Kind::Changed && staged => {
                    vec![(HunkAction::Unstage, tr!("hunk.unstage"))]
                }
                Some(f) if f.kind == Kind::Changed => vec![
                    (HunkAction::Discard, tr!("hunk.discard")),
                    (HunkAction::Stage, tr!("hunk.stage")),
                ],
                _ => vec![],
            };
            if let Some(a) = diff_pane(ui, tab, &actions) {
                out.push(UiAct::Git(a));
            }
        });
}

fn file_lists(ui: &mut Ui, tab: &mut RepoTab, out: &mut Vec<UiAct>) {
    let files: Vec<FileEntry> = tab.files().cloned().collect();
    let conflicts: Vec<&FileEntry> = files.iter().filter(|f| f.kind == Kind::Conflict).collect();
    let staged: Vec<&FileEntry> = files.iter().filter(|f| f.staged()).collect();
    let unstaged: Vec<&FileEntry> = files
        .iter()
        .filter(|f| f.unstaged() || f.kind == Kind::Untracked)
        .collect();
    let sel = tab.sel_file.clone();
    let is_sel = |p: &str, s: bool| sel.as_ref().is_some_and(|(sp, ss)| sp == p && *ss == s);
    let mut select: Option<(String, bool)> = None;
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            if !conflicts.is_empty() {
                group_header(ui, &tr!("changes.conflicts"), conflicts.len(), &[]);
                for f in &conflicts {
                    let (r, _) = file_row(ui, &f.path, None, 'U', is_sel(&f.path, false), None);
                    if r.double_clicked() {
                        out.push(UiAct::Merge(f.path.clone()));
                    } else if r.clicked() {
                        select = Some((f.path.clone(), false));
                    }
                    r.context_menu(|ui| file_menu(ui, tab, f, false, out));
                }
                ui.add_space(8.0);
            }
            if !staged.is_empty() {
                if group_header(
                    ui,
                    &tr!("changes.staged"),
                    staged.len(),
                    &[(Icon::Minimize, tr!("changes.unstage_all"))],
                )
                .is_some()
                {
                    out.push(UiAct::Git(GitAct::UnstageAll));
                }
                for f in &staged {
                    let (r, hit) = file_row(
                        ui,
                        &f.path,
                        f.orig.as_deref(),
                        f.index,
                        is_sel(&f.path, true),
                        Some((Icon::Minimize, tr!("menu.unstage"))),
                    );
                    if hit || r.double_clicked() {
                        out.push(UiAct::Git(GitAct::Unstage(vec![f.path.clone()])));
                    } else if r.clicked() {
                        select = Some((f.path.clone(), true));
                    }
                    r.context_menu(|ui| file_menu(ui, tab, f, true, out));
                }
                ui.add_space(8.0);
            }
            if !unstaged.is_empty() {
                let b = group_header(
                    ui,
                    &tr!("changes.changes"),
                    unstaged.len(),
                    &[
                        (Icon::Delete, tr!("changes.discard_all")),
                        (Icon::Plus, tr!("changes.stage_all")),
                    ],
                );
                match b {
                    Some(0) => out.push(UiAct::Git(GitAct::Discard(
                        unstaged.iter().map(|f| (*f).clone()).collect(),
                    ))),
                    Some(_) => out.push(UiAct::Git(GitAct::StageAll)),
                    None => {}
                }
                for f in &unstaged {
                    let letter = if f.kind == Kind::Untracked {
                        '?'
                    } else {
                        f.work
                    };
                    let (r, hit) = file_row(
                        ui,
                        &f.path,
                        None,
                        letter,
                        is_sel(&f.path, false),
                        Some((Icon::Plus, tr!("menu.stage"))),
                    );
                    if hit || r.double_clicked() {
                        out.push(UiAct::Git(GitAct::Stage(vec![f.path.clone()])));
                    } else if r.clicked() {
                        select = Some((f.path.clone(), false));
                    }
                    r.context_menu(|ui| file_menu(ui, tab, f, false, out));
                }
            }
            if files.is_empty() && tab.status.is_some() {
                ui.add_space(20.0);
                ui.vertical_centered(|ui| {
                    ui.label(
                        RichText::new(tr!("changes.clean")).color(ui.visuals().weak_text_color()),
                    )
                });
            }
        });
    if let Some((p, s)) = select {
        tab.select_file(&p, s);
    }
}

fn commit_box(ui: &mut Ui, tab: &mut RepoTab, out: &mut Vec<UiAct>) {
    let staged = tab.files().filter(|f| f.staged()).count();
    let any = tab.change_count() > 0;
    let hint = if tab.amend {
        tr!("commit.hint_amend")
    } else {
        tr!("commit.hint")
    };
    let te = egui::TextEdit::multiline(&mut tab.message)
        .id(message_id())
        .hint_text(hint)
        .desired_rows(4)
        .desired_width(f32::INFINITY)
        .lock_focus(true);
    let resp = te.show(ui);
    w11ui::textinput::field(ui, &resp, &tab.message);
    if resp.response.has_focus() {
        ui.ctx().data_mut(|d| d.insert_temp(multiline_id(), true));
    }
    let ctrl_enter = resp.response.has_focus()
        && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter));
    ui.horizontal_wrapped(|ui| {
        let mut amend = tab.amend;
        if ui.checkbox(&mut amend, tr!("commit.amend")).changed() {
            tab.set_amend(amend);
        }
        ui.checkbox(&mut tab.signoff, tr!("commit.signoff"));
        ui.checkbox(&mut tab.run_hooks, tr!("commit.hooks"))
            .on_hover_text(tr!("commit.hooks_tip"));
    });
    let can = tab.busy.is_none()
        && !tab.message.trim().is_empty()
        && (any || tab.amend)
        && tab.status.as_ref().is_some_and(|s| {
            s.in_progress.is_none() || s.files.iter().all(|f| f.kind != Kind::Conflict)
        });
    ui.horizontal(|ui| {
        let label = if tab.amend {
            tr!("commit.amend_button")
        } else if staged == 0 {
            tr!("commit.commit_all")
        } else {
            tr!("commit.commit_n", n = staged)
        };
        let primary = if can {
            egui::Button::new(RichText::new(label).color(Color32::WHITE))
                .fill(w11ui::style::accent(ui.visuals()))
        } else {
            egui::Button::new(label)
        }
        .min_size(vec2(0.0, 28.0));
        if ui
            .add_enabled(can, primary)
            .on_hover_text("Ctrl+Enter")
            .clicked()
            || (can && ctrl_enter)
        {
            out.push(UiAct::Git(GitAct::Commit { push: false }));
        }
        if ui
            .add_enabled(
                can,
                egui::Button::new(tr!("commit.and_push")).min_size(vec2(0.0, 28.0)),
            )
            .clicked()
        {
            out.push(UiAct::Git(GitAct::Commit { push: true }));
        }
    });
    if !tab.identity.trim().is_empty() && tab.identity.trim() != "<>" {
        ui.label(
            RichText::new(tr!("commit.as", who = tab.identity))
                .small()
                .color(ui.visuals().weak_text_color()),
        );
    }
}

/// The diff of `tab.diff`, with hunk buttons. Returns the git action of a clicked hunk button.
fn diff_pane(ui: &mut Ui, tab: &mut RepoTab, actions: &[(HunkAction, String)]) -> Option<GitAct> {
    if tab.diff_key.is_some() {
        let id = format!("{:?}", tab.diff_key);
        ui.add_space(2.0);
        if crate::diff::toolbar(ui, &id)
            && let Some(k) = tab.diff_key.clone()
        {
            tab.show_diff(k);
        }
        ui.separator();
    }
    if let Some(e) = &tab.diff_err {
        empty_note(ui, e);
        return None;
    }
    let Some((raw, d)) = &tab.diff else {
        if tab.diff_key.is_some() {
            ui.add_space(20.0);
            ui.vertical_centered(|ui| ui.spinner());
        }
        return None;
    };
    if d.is_empty() {
        empty_note(ui, &tr!("diff.empty"));
        return None;
    }
    if d.binary && d.hunk_count() == 0 {
        empty_note(ui, &tr!("diff.binary"));
        return None;
    }
    let id = format!("{:?}", tab.diff_key);
    // hunks of a diff that ignores whitespace do not apply to the file
    let ws_keep = crate::diff::opts().ws == crate::diff::Ws::Keep;
    let acts: Vec<(HunkAction, &str)> = if ws_keep {
        actions.iter().map(|(a, s)| (*a, s.as_str())).collect()
    } else {
        vec![]
    };
    let (h, a) = diff::view(ui, id, d, &acts)?;
    let patch = d.hunk_patch(raw, h)?;
    Some(GitAct::Hunk { patch, action: a })
}

fn empty_note(ui: &mut Ui, text: &str) {
    ui.add_space(30.0);
    ui.vertical_centered(|ui| ui.label(RichText::new(text).color(ui.visuals().weak_text_color())));
}

// ---------------------------------------------------------------------------------------------
// History

const LANE_W: f32 = 14.0;
const ROW_H: f32 = 26.0;

fn lane_color(i: usize, dark: bool) -> Color32 {
    const D: [Color32; 8] = [
        Color32::from_rgb(0x4C, 0xC2, 0xFF),
        Color32::from_rgb(0xF0, 0x8A, 0x5D),
        Color32::from_rgb(0x6C, 0xCB, 0x5F),
        Color32::from_rgb(0xC5, 0x9B, 0xF0),
        Color32::from_rgb(0xE8, 0xC0, 0x4A),
        Color32::from_rgb(0xFF, 0x7A, 0xA8),
        Color32::from_rgb(0x4E, 0xD0, 0xC0),
        Color32::from_rgb(0xB0, 0xB8, 0xC4),
    ];
    const L: [Color32; 8] = [
        Color32::from_rgb(0x00, 0x5F, 0xB8),
        Color32::from_rgb(0xC8, 0x4B, 0x1E),
        Color32::from_rgb(0x10, 0x7C, 0x10),
        Color32::from_rgb(0x7A, 0x3E, 0xB8),
        Color32::from_rgb(0x9D, 0x6E, 0x00),
        Color32::from_rgb(0xBF, 0x1B, 0x5B),
        Color32::from_rgb(0x00, 0x7A, 0x6E),
        Color32::from_rgb(0x5C, 0x66, 0x70),
    ];
    if dark { D[i % 8] } else { L[i % 8] }
}

fn history_view(ui: &mut Ui, tab: &mut RepoTab, out: &mut Vec<UiAct>) {
    // read now, so the list has its size when it opens
    tab.load_authors();
    // filter bar
    egui::Panel::top(("log_filter", &tab.id))
        .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(8, 6)))
        .show_separator_line(true)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let r = egui::TextEdit::singleline(&mut tab.log_filter)
                    .hint_text(tr!("log.filter"))
                    .desired_width(170.0)
                    .show(ui);
                w11ui::textinput::field(ui, &r, &tab.log_filter);
                let mut reload = false;
                if r.response.changed() {
                    tab.log_typed = Some(std::time::Instant::now());
                }
                if r.response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                    tab.log_typed = None;
                    reload = true;
                }
                if toggle(ui, &mut tab.log_regex, ".*", &tr!("log.regex")) {
                    reload = !tab.log_filter.trim().is_empty();
                }
                if toggle(ui, &mut tab.log_case, "Aa", &tr!("log.match_case")) {
                    reload = !tab.log_filter.trim().is_empty();
                }
                let current = tab
                    .log_branch
                    .clone()
                    .unwrap_or_else(|| tr!("log.all_branches"));
                let mut pick: Option<Option<String>> = None;
                egui::ComboBox::from_id_salt(("log_branch", &tab.id))
                    .selected_text(current)
                    .width(130.0)
                    .height(400.0)
                    .show_ui(ui, |ui| {
                        if ui
                            .selectable_label(tab.log_branch.is_none(), tr!("log.all_branches"))
                            .clicked()
                        {
                            pick = Some(None);
                        }
                        if let Some(h) = tab.refs.local().find(|b| b.head) {
                            if ui
                                .selectable_label(false, tr!("log.current", name = h.name))
                                .clicked()
                            {
                                pick = Some(Some(h.name.clone()));
                            }
                        }
                        ui.separator();
                        for b in &tab.refs.branches {
                            if ui
                                .selectable_label(
                                    tab.log_branch.as_deref() == Some(b.name.as_str()),
                                    &b.name,
                                )
                                .clicked()
                            {
                                pick = Some(Some(b.name.clone()));
                            }
                        }
                    });
                if let Some(p) = pick {
                    show_branch(tab, p);
                }
                reload |= author_filter(ui, tab);
                reload |= date_filter(ui, tab);
                reload |= path_filter(ui, tab, out);
                reload |= view_options(ui, tab);
                if reload {
                    tab.load_log();
                }
                if tab.log_loading {
                    ui.spinner();
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_space(12.0);
                    let more = if tab.log.len() >= tab.log_limit {
                        "+"
                    } else {
                        ""
                    };
                    ui.label(
                        RichText::new(tr!("log.count", n = format!("{}{more}", tab.log.len())))
                            .small()
                            .color(ui.visuals().weak_text_color()),
                    );
                });
            });
        });
    // details + diff at the bottom
    let h = ui.available_height();
    egui::Panel::bottom(("log_detail", &tab.id))
        .resizable(true)
        .default_size((h * 0.55).max(300.0))
        .size_range(120.0..=(h - 100.0).max(200.0))
        .frame(egui::Frame::new())
        .show(ui, |ui| {
            fill(ui);
            commit_details(ui, tab, out)
        });
    egui::CentralPanel::default()
        .frame(egui::Frame::new())
        .show(ui, |ui| commit_list(ui, tab, out));
}

/// A small on/off button, like the options of a search box.
fn toggle(ui: &mut Ui, on: &mut bool, text: &str, tip: &str) -> bool {
    let r = ui
        .add(
            egui::Button::new(RichText::new(text).monospace())
                .selected(*on)
                .min_size(vec2(28.0, 0.0)),
        )
        .on_hover_text(tip);
    if r.clicked() {
        *on = !*on;
    }
    r.clicked()
}

/// A drop-down whose list stays open while its checkboxes and fields are used.
fn filter_box(
    ui: &mut Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    text: String,
    active: bool,
    width: f32,
    add: impl FnOnce(&mut Ui),
) {
    let mut t = RichText::new(text);
    if active {
        t = t.color(w11ui::style::accent(ui.visuals()));
    }
    egui::ComboBox::from_id_salt(id)
        .selected_text(t)
        .width(width)
        .height(420.0)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show_ui(ui, add);
}

fn author_filter(ui: &mut Ui, tab: &mut RepoTab) -> bool {
    let mut changed = false;
    let text = match tab.log_authors.as_slice() {
        [] => tr!("log.user_any"),
        [one] => one.clone(),
        many => tr!("log.users", n = many.len()),
    };
    let active = !tab.log_authors.is_empty();
    let id = tab.id.clone();
    filter_box(ui, ("log_user", &id), text, active, 105.0, |ui| {
        ui.set_min_width(220.0);
        if ui
            .selectable_label(tab.log_authors.is_empty(), tr!("log.user_any"))
            .clicked()
        {
            tab.log_authors.clear();
            changed = true;
        }
        ui.separator();
        if tab.authors.is_empty() {
            ui.label(
                RichText::new(tr!("changes.loading"))
                    .small()
                    .color(ui.visuals().weak_text_color()),
            );
        }
        for a in tab.authors.clone() {
            let mut on = tab.log_authors.contains(&a);
            if ui.checkbox(&mut on, &a).changed() {
                if on {
                    tab.log_authors.push(a);
                } else {
                    tab.log_authors.retain(|x| *x != a);
                }
                changed = true;
            }
        }
    });
    changed
}

fn date_filter(ui: &mut Ui, tab: &mut RepoTab) -> bool {
    use crate::repo::DateRange;
    let mut changed = false;
    let text = if tab.log_dates == DateRange::Custom {
        match (tab.log_since.trim(), tab.log_until.trim()) {
            ("", "") => DateRange::Custom.label(),
            (a, "") => tr!("log.date_from", d = a),
            ("", b) => tr!("log.date_to", d = b),
            (a, b) => format!("{a} – {b}"),
        }
    } else {
        tab.log_dates.label()
    };
    let active = tab.log_dates != DateRange::Any;
    let id = tab.id.clone();
    filter_box(ui, ("log_date", &id), text, active, 105.0, |ui| {
        ui.set_min_width(220.0);
        for d in DateRange::ALL {
            if ui.selectable_label(tab.log_dates == d, d.label()).clicked() && tab.log_dates != d {
                tab.log_dates = d;
                changed = d != DateRange::Custom
                    || !(tab.log_since.trim().is_empty() && tab.log_until.trim().is_empty());
            }
        }
        // always there, so the list keeps its size; typing in them picks the custom range
        ui.separator();
        let weak = ui.visuals().weak_text_color();
        egui::Grid::new(("log_date_grid", &id))
            .num_columns(2)
            .show(ui, |ui| {
                for (label, v) in [
                    (tr!("log.since"), &mut tab.log_since),
                    (tr!("log.until"), &mut tab.log_until),
                ] {
                    ui.label(label);
                    let r = egui::TextEdit::singleline(v)
                        .hint_text("2026-01-31")
                        .desired_width(120.0)
                        .show(ui);
                    w11ui::textinput::field(ui, &r, v);
                    if r.response.changed() {
                        tab.log_dates = DateRange::Custom;
                    }
                    if r.response.lost_focus() && tab.log_dates == DateRange::Custom {
                        changed = true;
                    }
                    ui.end_row();
                }
            });
        ui.label(RichText::new(tr!("log.date_hint")).small().color(weak));
    });
    changed
}

fn path_filter(ui: &mut Ui, tab: &mut RepoTab, out: &mut Vec<UiAct>) -> bool {
    let mut changed = false;
    let text = match &tab.log_path {
        Some(p) => tr!("log.file_only", path = p),
        None => tr!("log.path_any"),
    };
    let active = tab.log_path.is_some();
    let id = tab.id.clone();
    let field_id = ui.make_persistent_id(("log_path_text", &id));
    filter_box(ui, ("log_path", &id), text, active, 115.0, |ui| {
        ui.set_min_width(300.0);
        let mut v: String = ui
            .data(|d| d.get_temp(field_id))
            .unwrap_or_else(|| tab.log_path.clone().unwrap_or_default());
        ui.label(tr!("log.path_text"));
        let r = egui::TextEdit::singleline(&mut v)
            .hint_text("src/")
            .desired_width(280.0)
            .show(ui);
        w11ui::textinput::field(ui, &r, &v);
        let enter = r.response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        ui.horizontal(|ui| {
            if ui.button(tr!("log.pick_file")).clicked() {
                out.push(UiAct::PickLogPath { folder: false });
                ui.close();
            }
            if ui.button(tr!("log.pick_folder")).clicked() {
                out.push(UiAct::PickLogPath { folder: true });
                ui.close();
            }
        });
        ui.separator();
        ui.horizontal(|ui| {
            if ui.button(tr!("log.apply")).clicked() || enter {
                let p = v.trim().trim_start_matches("./").to_owned();
                tab.log_path = Some(p).filter(|p| !p.is_empty());
                changed = true;
                ui.close();
            }
            if ui
                .add_enabled(
                    tab.log_path.is_some(),
                    egui::Button::new(tr!("log.all_files")),
                )
                .clicked()
            {
                tab.log_path = None;
                v.clear();
                changed = true;
                ui.close();
            }
        });
        ui.data_mut(|d| d.insert_temp(field_id, v));
    });
    if changed {
        ui.data_mut(|d| d.remove::<String>(field_id));
    }
    changed
}

/// Order and columns, remembered.
fn view_options(ui: &mut Ui, tab: &RepoTab) -> bool {
    let mut o = crate::prefs::log_view();
    let before = o;
    filter_box(
        ui,
        ("log_view", &tab.id),
        tr!("log.view"),
        false,
        70.0,
        |ui| {
            ui.set_min_width(200.0);
            ui.label(
                RichText::new(tr!("log.order"))
                    .small()
                    .color(ui.visuals().weak_text_color()),
            );
            ui.radio_value(&mut o.date_order, false, tr!("log.order_topo"));
            ui.radio_value(&mut o.date_order, true, tr!("log.order_date"));
            ui.separator();
            ui.label(
                RichText::new(tr!("log.columns"))
                    .small()
                    .color(ui.visuals().weak_text_color()),
            );
            ui.checkbox(&mut o.author, tr!("log.col_author"));
            ui.checkbox(&mut o.date, tr!("log.col_date"));
            ui.checkbox(&mut o.hash, tr!("log.col_hash"));
        },
    );
    if o != before {
        crate::prefs::set_log_view(o);
    }
    o.date_order != before.date_order
}

fn commit_list(ui: &mut Ui, tab: &mut RepoTab, out: &mut Vec<UiAct>) {
    if tab.log.is_empty() {
        empty_note(
            ui,
            &if tab.log_loading {
                tr!("changes.loading")
            } else {
                tr!("log.empty")
            },
        );
        return;
    }
    tab.poll_typed();
    let rows: Vec<usize> = (0..tab.log.len()).collect();
    let view = crate::prefs::log_view();
    // left-out commits would break the graph's lines
    let graph = !tab.log_query().narrows();
    let lanes = if graph {
        tab.graph.iter().map(|r| r.width).max().unwrap_or(1).min(16)
    } else {
        0
    };
    let graph_w = if graph {
        lanes as f32 * LANE_W + 8.0
    } else {
        4.0
    };
    let dark = ui.visuals().dark_mode;
    let body = egui::TextStyle::Body.resolve(ui.style());
    let small = egui::TextStyle::Small.resolve(ui.style());
    let mut select: Option<String> = None;
    let mut near_end = false;
    let head = tab.status.as_ref().and_then(|s| s.oid.clone());
    let cur_branch = tab.status.as_ref().and_then(|s| s.branch.clone());
    let mut area = egui::ScrollArea::vertical().auto_shrink([false, false]);
    if let Some(h) = tab.scroll_to_commit.take() {
        match rows.iter().position(|&i| tab.log[i].hash == h) {
            Some(ri) => {
                let y = (ri as f32 * ROW_H - ui.available_height() / 2.0).max(0.0);
                area = area.vertical_scroll_offset(y);
            }
            // not loaded yet: load more and try again
            None if tab.log.len() >= tab.log_limit && !tab.log_loading => {
                tab.log_limit += 1000;
                tab.load_log();
                tab.scroll_to_commit = Some(h);
            }
            None if tab.log_loading => tab.scroll_to_commit = Some(h),
            None => {}
        }
    }
    let mut select2: Option<String> = None;
    let sel2 = tab.sel_commit2.clone();
    let web_host = tab.web().map(|w| w.host.name());
    let log = &tab.log;
    area.show_rows(ui, ROW_H, rows.len(), |ui, range| {
        ui.spacing_mut().item_spacing.y = 0.0;
        if range.end + 20 >= rows.len() {
            near_end = true;
        }
        for ri in range {
            let i = rows[ri];
            let c = &log[i];
            let selected = tab.sel_commit.as_deref() == Some(c.hash.as_str())
                || sel2.as_deref() == Some(c.hash.as_str());
            let (rect, resp) =
                ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
            let v = ui.style().interact_selectable(&resp, selected);
            if selected || resp.hovered() {
                ui.painter().rect_filled(rect, 4.0, v.weak_bg_fill);
            }
            let p = ui.painter().with_clip_rect(rect);
            let x0 = rect.min.x + 6.0;
            let cx = |col: usize| x0 + col as f32 * LANE_W + LANE_W / 2.0;
            let (top, mid, bot) = (rect.min.y, rect.center().y, rect.max.y);
            if graph && let Some(g) = tab.graph.get(i) {
                for &(f, t) in &g.top {
                    if f < 16 && t < 16 {
                        p.line_segment(
                            [pos2(cx(f), top), pos2(cx(t), mid)],
                            Stroke::new(1.6, lane_color(f, dark)),
                        );
                    }
                }
                for &(f, t) in &g.bottom {
                    if f < 16 && t < 16 {
                        p.line_segment(
                            [pos2(cx(f), mid), pos2(cx(t), bot)],
                            Stroke::new(1.6, lane_color(t, dark)),
                        );
                    }
                }
                let col = g.col.min(15);
                let dot = pos2(cx(col), mid);
                if head.as_deref() == Some(c.hash.as_str()) {
                    p.circle_filled(dot, 5.0, ui.visuals().panel_fill);
                    p.circle_stroke(dot, 4.5, Stroke::new(2.0, lane_color(col, dark)));
                } else {
                    p.circle_filled(
                        dot,
                        if c.parents.len() > 1 { 3.0 } else { 4.0 },
                        lane_color(col, dark),
                    );
                }
            }
            // date, author at the right; subject + refs in the rest
            let date_w = if view.date { 128.0 } else { 0.0 };
            let author_w = if view.author {
                (rect.width() * 0.16).clamp(80.0, 170.0)
            } else {
                0.0
            };
            let hash_w = if view.hash { 70.0 } else { 0.0 };
            // room for the scroll bar that floats over the right edge
            let right = rect.max.x - 16.0;
            let weak = ui.visuals().weak_text_color();
            if view.hash {
                p.text(
                    pos2(right, mid),
                    egui::Align2::RIGHT_CENTER,
                    short(&c.hash),
                    egui::TextStyle::Monospace.resolve(ui.style()),
                    weak,
                );
            }
            if view.date {
                p.text(
                    pos2(right - hash_w - date_w, mid),
                    egui::Align2::LEFT_CENTER,
                    format_time(c.time),
                    small.clone(),
                    weak,
                );
            }
            let ax = right - hash_w - date_w - author_w;
            if view.author {
                p.with_clip_rect(Rect::from_min_max(
                    pos2(ax, top),
                    pos2(ax + author_w - 8.0, bot),
                ))
                .text(
                    pos2(ax, mid),
                    egui::Align2::LEFT_CENTER,
                    &c.author,
                    small.clone(),
                    weak,
                );
            }
            let mut x = x0 + graph_w;
            let subj_clip = Rect::from_min_max(pos2(x, top), pos2(ax - 10.0, bot));
            let sp = p.with_clip_rect(subj_clip);
            for r in &c.refs {
                let (text, kind) = ref_badge(r, cur_branch.as_deref(), &tab.refs.remotes);
                let g = sp.layout_no_wrap(text, small.clone(), ui.visuals().text_color());
                let br = Rect::from_min_size(pos2(x, mid - 9.0), vec2(g.size().x + 12.0, 18.0));
                let col = match kind {
                    Badge::Head => w11ui::style::accent(ui.visuals()),
                    Badge::Local => gicons::accent(ui, G::Branch),
                    Badge::Remote => lane_color(6, dark),
                    Badge::Tag => gicons::accent(ui, G::Tag),
                };
                sp.rect_filled(br, 9.0, col.gamma_multiply(0.18));
                sp.rect_stroke(
                    br,
                    9.0,
                    Stroke::new(1.0, col.gamma_multiply(0.7)),
                    egui::StrokeKind::Inside,
                );
                sp.galley(
                    pos2(br.min.x + 6.0, mid - g.size().y / 2.0),
                    g,
                    ui.visuals().text_color(),
                );
                x = br.max.x + 4.0;
            }
            let strong = if head.as_deref() == Some(c.hash.as_str()) {
                ui.visuals().strong_text_color()
            } else {
                ui.visuals().text_color()
            };
            sp.text(
                pos2(x + 2.0, mid),
                egui::Align2::LEFT_CENTER,
                &c.subject,
                body.clone(),
                strong,
            );
            let ctrl = ui.input(|i| i.modifiers.command);
            if resp.clicked() && ctrl && tab.sel_commit.as_deref() != Some(c.hash.as_str()) {
                select2 = Some(c.hash.clone());
            } else if resp.clicked() || (resp.secondary_clicked() && !selected) {
                select = Some(c.hash.clone());
            }
            let resp = resp.on_hover_text(format!("{}\n{} <{}>", c.subject, c.author, c.email));
            let m = MenuCommit {
                hash: c.hash.clone(),
                refs: c.refs.clone(),
                parent: c.parents.first().cloned(),
                child: log
                    .iter()
                    .rev()
                    .find(|x| x.parents.iter().any(|p| *p == c.hash))
                    .map(|x| x.hash.clone()),
                other: [tab.sel_commit.clone(), sel2.clone()]
                    .into_iter()
                    .flatten()
                    .find(|h| *h != c.hash)
                    .filter(|_| sel2.is_some()),
                subject: c.subject.clone(),
                web: web_host,
            };
            resp.context_menu(|ui| commit_menu(ui, &m, cur_branch.as_deref(), out));
        }
    });
    if let Some(h) = select {
        tab.sel_commit2 = None;
        tab.select_commit(&h);
    }
    if let Some(h) = select2 {
        tab.sel_commit2 = Some(h);
    }
    // scrolled to the end of what is loaded: load more
    if near_end && !tab.log_loading && tab.log.len() >= tab.log_limit {
        tab.log_limit += 1000;
        tab.load_log();
    }
}

enum Badge {
    Head,
    Local,
    Remote,
    Tag,
}

fn ref_badge(r: &str, cur: Option<&str>, remotes: &[String]) -> (String, Badge) {
    if let Some(b) = r.strip_prefix("HEAD -> ") {
        return (b.to_owned(), Badge::Head);
    }
    if r == "HEAD" {
        return ("HEAD".into(), Badge::Head);
    }
    if let Some(t) = r.strip_prefix("tag: ") {
        return (t.to_owned(), Badge::Tag);
    }
    if Some(r) == cur {
        return (r.to_owned(), Badge::Head);
    }
    if remotes.iter().any(|m| {
        r.strip_prefix(m.as_str())
            .is_some_and(|x| x.starts_with('/'))
    }) {
        return (r.to_owned(), Badge::Remote);
    }
    (r.to_owned(), Badge::Local)
}

/// What the history list's context menu needs to know about a commit.
pub struct MenuCommit {
    pub hash: String,
    pub refs: Vec<String>,
    pub parent: Option<String>,
    /// The newest loaded commit having it as a parent.
    pub child: Option<String>,
    /// The other commit picked with Ctrl+click.
    pub other: Option<String>,
    pub subject: String,
    /// The repository's host, for "Open on …".
    pub web: Option<&'static str>,
}

fn commit_menu(ui: &mut Ui, m: &MenuCommit, cur: Option<&str>, out: &mut Vec<UiAct>) {
    let (hash, refs) = (m.hash.as_str(), m.refs.as_slice());
    ctxmenu::begin(ui);
    if ctxmenu::item(ui, Some(Icon::Copy), &tr!("menu.copy_hash"), "", true).clicked() {
        out.push(UiAct::Copy(hash.to_owned()));
        ui.close();
    }
    let (h, subject) = (hash.to_owned(), m.subject.clone());
    patch_items(
        ui,
        |copy| UiAct::CommitPatch {
            hash: h.clone(),
            subject: subject.clone(),
            copy,
        },
        out,
    );
    web_item(ui, m.web, WebTarget::Commit(hash.to_owned()), out);
    ctxmenu::separator(ui);
    if ctxmenu::item(ui, None, &tr!("menu.checkout_revision"), "", true).clicked() {
        out.push(UiAct::Git(GitAct::CheckoutCommit(hash.to_owned())));
        ui.close();
    }
    if ctxmenu::item(ui, Some(Icon::Plus), &tr!("menu.new_branch_here"), "", true).clicked() {
        out.push(UiAct::NewBranch {
            from: Some(hash.to_owned()),
        });
        ui.close();
    }
    if ctxmenu::item(ui, None, &tr!("menu.new_tag_here"), "", true).clicked() {
        out.push(UiAct::NewTag {
            at: hash.to_owned(),
        });
        ui.close();
    }
    ctxmenu::separator(ui);
    let on_head = refs.iter().any(|r| r.starts_with("HEAD"));
    if ctxmenu::item(ui, None, &tr!("menu.cherry_pick"), "", !on_head).clicked() {
        out.push(UiAct::Git(GitAct::CherryPick(hash.to_owned())));
        ui.close();
    }
    if ctxmenu::item(ui, None, &tr!("menu.revert"), "", true).clicked() {
        out.push(UiAct::Git(GitAct::Revert(hash.to_owned())));
        ui.close();
    }
    ctxmenu::separator(ui);
    // rewriting history (commits of the current branch)
    let item = |ui: &mut Ui, label: String, act: UiAct, out: &mut Vec<UiAct>| {
        if ctxmenu::item(ui, None, &label, "", cur.is_some()).clicked() {
            out.push(act);
            ui.close();
        }
    };
    item(ui, tr!("menu.reword"), UiAct::Reword(hash.to_owned()), out);
    item(
        ui,
        tr!("menu.fixup"),
        UiAct::Fixup {
            hash: hash.to_owned(),
            squash: false,
        },
        out,
    );
    item(
        ui,
        tr!("menu.squash_into"),
        UiAct::Fixup {
            hash: hash.to_owned(),
            squash: true,
        },
        out,
    );
    item(
        ui,
        tr!("menu.drop_commit"),
        UiAct::Git(GitAct::RewriteOne {
            hash: hash.to_owned(),
            action: crate::rewrite::Action::Drop,
            message: None,
        }),
        out,
    );
    item(
        ui,
        tr!("menu.rebase_from"),
        UiAct::RebaseFrom(hash.to_owned()),
        out,
    );
    item(
        ui,
        tr!("menu.push_up_to"),
        UiAct::Git(GitAct::PushUpTo(hash.to_owned())),
        out,
    );
    ctxmenu::separator(ui);
    // comparing
    if ctxmenu::item(
        ui,
        None,
        &tr!("menu.compare_versions"),
        if m.other.is_some() { "" } else { "Ctrl+click" },
        m.other.is_some(),
    )
    .clicked()
        && let Some(o) = &m.other
    {
        out.push(UiAct::Compare {
            from: o.clone(),
            to: Some(hash.to_owned()),
            path: None,
        });
        ui.close();
    }
    if ctxmenu::item(ui, None, &tr!("menu.diff_worktree"), "", true).clicked() {
        out.push(UiAct::Compare {
            from: hash.to_owned(),
            to: None,
            path: None,
        });
        ui.close();
    }
    ctxmenu::separator(ui);
    if ctxmenu::item(ui, None, &tr!("menu.go_parent"), "", m.parent.is_some()).clicked()
        && let Some(p) = &m.parent
    {
        out.push(UiAct::GoTo(p.clone()));
        ui.close();
    }
    if ctxmenu::item(ui, None, &tr!("menu.go_child"), "", m.child.is_some()).clicked()
        && let Some(c) = &m.child
    {
        out.push(UiAct::GoTo(c.clone()));
        ui.close();
    }
    if ctxmenu::item(ui, None, &tr!("menu.go_to"), "Ctrl+G", true).clicked() {
        out.push(UiAct::GoToPrompt);
        ui.close();
    }
    if let Some(b) = cur {
        ctxmenu::separator(ui);
        ctxmenu::submenu(ui, None, &tr!("menu.reset_to", name = b), |ui| {
            ctxmenu::begin(ui);
            for (mode, label) in [
                (ResetMode::Soft, tr!("reset.soft")),
                (ResetMode::Mixed, tr!("reset.mixed")),
                (ResetMode::Hard, tr!("reset.hard")),
            ] {
                if ctxmenu::item(ui, None, &label, "", true).clicked() {
                    out.push(UiAct::Git(GitAct::Reset {
                        to: hash.to_owned(),
                        mode,
                    }));
                    ui.close();
                }
            }
        });
    }
}

fn commit_details(ui: &mut Ui, tab: &mut RepoTab, out: &mut Vec<UiAct>) {
    let web_host = tab.web().map(|w| w.host.name());
    let Some(d) = tab.detail.clone() else {
        empty_note(
            ui,
            &if tab.sel_commit.is_some() {
                tr!("changes.loading")
            } else {
                tr!("log.pick")
            },
        );
        return;
    };
    let mut pick: Option<usize> = None;
    egui::Panel::left(("detail_files", &tab.id))
        .resizable(true)
        .default_size(340.0)
        .size_range(200.0..=700.0)
        .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(8, 6)))
        .show(ui, |ui| {
            fill(ui);
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    let mut lines = d.message.lines();
                    ui.add(
                        egui::Label::new(RichText::new(lines.next().unwrap_or("")).strong()).wrap(),
                    );
                    let rest: String = lines.collect::<Vec<_>>().join("\n");
                    if !rest.trim().is_empty() {
                        ui.add(egui::Label::new(rest.trim()).wrap());
                    }
                    ui.add_space(4.0);
                    let weak = ui.visuals().weak_text_color();
                    ui.horizontal(|ui| {
                        if ui
                            .link(RichText::new(short(&d.hash)).monospace())
                            .on_hover_text(tr!("menu.copy_hash"))
                            .clicked()
                        {
                            out.push(UiAct::Copy(d.hash.clone()));
                        }
                        ui.label(
                            RichText::new(format!("{} <{}>", d.author, d.email))
                                .small()
                                .color(weak),
                        );
                    });
                    ui.label(
                        RichText::new(tr!("log.authored", when = format_time(d.time)))
                            .small()
                            .color(weak),
                    );
                    if d.ctime != d.time || !d.committer.starts_with(&d.author) {
                        ui.label(
                            RichText::new(tr!(
                                "log.committed",
                                who = d.committer,
                                when = format_time(d.ctime)
                            ))
                            .small()
                            .color(weak),
                        );
                    }
                    if d.parents.len() > 1 {
                        ui.label(
                            RichText::new(tr!(
                                "log.merge",
                                parents = d
                                    .parents
                                    .iter()
                                    .map(|p| short(p))
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            ))
                            .small()
                            .color(weak),
                        );
                    }
                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(tr!("log.files", n = d.files.len()))
                            .small()
                            .strong()
                            .color(weak),
                    );
                    for (i, c) in d.files.iter().enumerate() {
                        let (r, _) = file_row(
                            ui,
                            &c.path,
                            c.orig.as_deref(),
                            c.status,
                            tab.sel_change == Some(i),
                            None,
                        );
                        if r.clicked() {
                            pick = Some(i);
                        }
                        let full = tab.root.join(&c.path);
                        r.context_menu(|ui| {
                            ctxmenu::begin(ui);
                            let now = (c.status != 'D').then(|| d.hash.clone());
                            let before = (c.status != 'A' && !d.parents.is_empty()).then(|| {
                                (
                                    format!("{}^", d.hash),
                                    c.orig.clone().unwrap_or_else(|| c.path.clone()),
                                )
                            });
                            get_file_items(ui, tab, &c.path, now, before, out);
                            ctxmenu::separator(ui);
                            if ctxmenu::item(ui, None, &tr!("menu.file_history"), "", true)
                                .clicked()
                            {
                                out.push(UiAct::FileHistory(Some(c.path.clone())));
                                ui.close();
                            }
                            if c.status != 'D' {
                                web_item(
                                    ui,
                                    web_host,
                                    WebTarget::File {
                                        rev: d.hash.clone(),
                                        path: c.path.clone(),
                                    },
                                    out,
                                );
                            }
                            if ctxmenu::item(ui, None, &tr!("menu.compare_local"), "", true)
                                .clicked()
                            {
                                out.push(UiAct::Compare {
                                    from: d.hash.clone(),
                                    to: None,
                                    path: Some(c.path.clone()),
                                });
                                ui.close();
                            }
                            if ctxmenu::item(ui, None, &tr!("menu.blame_at"), "", c.status != 'D')
                                .clicked()
                            {
                                out.push(UiAct::Blame {
                                    rev: Some(d.hash.clone()),
                                    path: c.path.clone(),
                                });
                                ui.close();
                            }
                            ctxmenu::separator(ui);
                            if ctxmenu::item(
                                ui,
                                Some(Icon::Open),
                                &tr!("menu.open"),
                                "",
                                full.exists(),
                            )
                            .clicked()
                            {
                                out.push(UiAct::Open(full.clone()));
                                ui.close();
                            }
                            if ctxmenu::item(ui, Some(Icon::Copy), &tr!("menu.copy_path"), "", true)
                                .clicked()
                            {
                                out.push(UiAct::Copy(c.path.clone()));
                                ui.close();
                            }
                        });
                    }
                });
        });
    if let Some(i) = pick {
        reshow_change(tab, i);
    }
    egui::CentralPanel::default()
        .frame(egui::Frame::new())
        .show(ui, |ui| {
            diff_pane(ui, tab, &[]);
        });
}

// ---------------------------------------------------------------------------------------------
// Compare

fn compare_view(ui: &mut Ui, tab: &mut RepoTab, out: &mut Vec<UiAct>) {
    let Some(c) = &tab.compare else { return };
    let title = c.title();
    let mut close = false;
    header(ui, &title, |ui| {
        if ui.button(tr!("blame.close")).clicked() {
            close = true;
        }
    });
    ui.separator();
    if close {
        tab.compare = None;
        return;
    }
    let mut res = crate::compare::CompareOut::Nothing;
    egui::Panel::left(("compare_list", &tab.id))
        .resizable(true)
        .default_size(360.0)
        .size_range(220.0..=700.0)
        .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(8, 6)))
        .show(ui, |ui| {
            fill(ui);
            if let Some(c) = &mut tab.compare {
                res = c.list(ui, |ui, f, sel| {
                    file_row(ui, &f.path, f.orig.as_deref(), f.status, sel, None).0
                });
            }
        });
    match res {
        crate::compare::CompareOut::File(i) => tab.compare_file(i),
        crate::compare::CompareOut::Commit(h) => out.push(UiAct::GoTo(h)),
        _ => {}
    }
    egui::CentralPanel::default()
        .frame(egui::Frame::new())
        .show(ui, |ui| {
            if tab.compare.as_ref().is_some_and(|c| c.sel.is_none()) {
                empty_note(ui, &tr!("compare.pick"));
            } else {
                diff_pane(ui, tab, &[]);
            }
        });
}

// ---------------------------------------------------------------------------------------------
// Stashes

fn stashes_view(ui: &mut Ui, tab: &mut RepoTab, out: &mut Vec<UiAct>) {
    let stashes = tab.refs.stashes.clone();
    let mut pick = None;
    egui::Panel::left(("stash_list", &tab.id))
        .resizable(true)
        .default_size(340.0)
        .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(6, 6)))
        .show(ui, |ui| {
            fill(ui);
            if ui
                .add_enabled(tab.busy.is_none(), egui::Button::new(tr!("stash.new")))
                .clicked()
            {
                out.push(UiAct::Stash);
            }
            ui.add_space(6.0);
            if stashes.is_empty() {
                empty_note(ui, &tr!("stash.none"));
            }
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for s in &stashes {
                        let selected = tab.sel_stash == Some(s.index);
                        let (rect, resp) = ui
                            .allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::click());
                        let v = ui.style().interact_selectable(&resp, selected);
                        if selected || resp.hovered() {
                            ui.painter().rect_filled(rect, 4.0, v.weak_bg_fill);
                        }
                        let p = ui.painter().with_clip_rect(rect.shrink(4.0));
                        gicons::paint(
                            &p,
                            Rect::from_center_size(
                                pos2(rect.min.x + 16.0, rect.center().y),
                                vec2(16.0, 16.0),
                            ),
                            G::Stash,
                            gicons::accent(ui, G::Stash),
                        );
                        p.text(
                            pos2(rect.min.x + 34.0, rect.min.y + 13.0),
                            egui::Align2::LEFT_CENTER,
                            &s.message,
                            egui::TextStyle::Body.resolve(ui.style()),
                            ui.visuals().text_color(),
                        );
                        p.text(
                            pos2(rect.min.x + 34.0, rect.min.y + 30.0),
                            egui::Align2::LEFT_CENTER,
                            format!("stash@{{{}}} · {}", s.index, format_time(s.time)),
                            egui::TextStyle::Small.resolve(ui.style()),
                            ui.visuals().weak_text_color(),
                        );
                        if resp.clicked() {
                            pick = Some(s.index);
                        }
                        let i = s.index;
                        resp.context_menu(|ui| {
                            ctxmenu::begin(ui);
                            if ctxmenu::item(ui, None, &tr!("stash.apply"), "", true).clicked() {
                                out.push(UiAct::Git(GitAct::StashApply {
                                    index: i,
                                    pop: false,
                                }));
                                ui.close();
                            }
                            if ctxmenu::item(ui, None, &tr!("stash.pop"), "", true).clicked() {
                                out.push(UiAct::Git(GitAct::StashApply {
                                    index: i,
                                    pop: true,
                                }));
                                ui.close();
                            }
                            if ctxmenu::item(ui, Some(Icon::Plus), &tr!("stash.branch"), "", true)
                                .clicked()
                            {
                                out.push(UiAct::StashBranch(i));
                                ui.close();
                            }
                            ctxmenu::separator(ui);
                            if ctxmenu::item(ui, Some(Icon::Delete), &tr!("stash.drop"), "", true)
                                .clicked()
                            {
                                out.push(UiAct::Git(GitAct::StashDrop(i)));
                                ui.close();
                            }
                        });
                    }
                });
        });
    if let Some(i) = pick {
        tab.select_stash(i);
    }
    egui::CentralPanel::default()
        .frame(egui::Frame::new())
        .show(ui, |ui| {
            let Some(i) = tab.sel_stash else {
                if !stashes.is_empty() {
                    empty_note(ui, &tr!("stash.pick"));
                }
                return;
            };
            header(ui, &format!("stash@{{{i}}}"), |ui| {
                ui.add_enabled_ui(tab.busy.is_none(), |ui| {
                    if ui.button(tr!("stash.drop")).clicked() {
                        out.push(UiAct::Git(GitAct::StashDrop(i)));
                    }
                    if ui.button(tr!("stash.pop")).clicked() {
                        out.push(UiAct::Git(GitAct::StashApply {
                            index: i,
                            pop: true,
                        }));
                    }
                    if ui.button(tr!("stash.apply")).clicked() {
                        out.push(UiAct::Git(GitAct::StashApply {
                            index: i,
                            pop: false,
                        }));
                    }
                });
            });
            ui.separator();
            let mut pick: Option<Option<usize>> = None;
            egui::Panel::left(("stash_files", &tab.id))
                .resizable(true)
                .default_size(260.0)
                .size_range(160.0..=600.0)
                .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(8, 6)))
                .show(ui, |ui| {
                    fill(ui);
                    egui::ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            let all = ui.selectable_label(
                                tab.sel_stash_file.is_none(),
                                tr!("stash.all_files", n = tab.stash_files.len()),
                            );
                            if all.clicked() {
                                pick = Some(None);
                            }
                            ui.add_space(4.0);
                            for (k, (c, rev)) in tab.stash_files.iter().enumerate() {
                                let (r, _) = file_row(
                                    ui,
                                    &c.path,
                                    c.orig.as_deref(),
                                    c.status,
                                    tab.sel_stash_file == Some(k),
                                    None,
                                );
                                if r.clicked() {
                                    pick = Some(Some(k));
                                }
                                r.context_menu(|ui| {
                                    ctxmenu::begin(ui);
                                    let now = (c.status != 'D').then(|| rev.clone());
                                    get_file_items(ui, tab, &c.path, now, None, out);
                                    ctxmenu::separator(ui);
                                    if ctxmenu::item(
                                        ui,
                                        Some(Icon::Copy),
                                        &tr!("menu.copy_path"),
                                        "",
                                        true,
                                    )
                                    .clicked()
                                    {
                                        out.push(UiAct::Copy(c.path.clone()));
                                        ui.close();
                                    }
                                });
                            }
                        });
                });
            if let Some(p) = pick {
                tab.select_stash_file(p);
            }
            egui::CentralPanel::default()
                .frame(egui::Frame::new())
                .show(ui, |ui| {
                    diff_pane(ui, tab, &[]);
                });
        });
}

// ---------------------------------------------------------------------------------------------
// Console

fn console_view(ui: &mut Ui, tab: &mut RepoTab) {
    header(ui, &tr!("console.title"), |ui| {
        if ui.button(tr!("console.clear")).clicked() {
            tab.console.clear();
        }
    });
    ui.separator();
    if tab.console.is_empty() {
        empty_note(ui, &tr!("console.empty"));
        return;
    }
    let mono = egui::TextStyle::Monospace.resolve(ui.style());
    egui::ScrollArea::both()
        .auto_shrink([false, false])
        .stick_to_bottom(true)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for r in &tab.console {
                let col = if r.ok {
                    w11ui::style::accent(ui.visuals())
                } else {
                    Color32::from_rgb(0xE0, 0x50, 0x50)
                };
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(format_time(
                            r.at.duration_since(std::time::UNIX_EPOCH)
                                .map(|d| d.as_secs() as i64)
                                .unwrap_or(0),
                        ))
                        .font(mono.clone())
                        .color(ui.visuals().weak_text_color()),
                    );
                    ui.label(RichText::new(&r.cmd).font(mono.clone()).color(col));
                });
                if !r.output.is_empty() {
                    ui.horizontal(|ui| {
                        ui.add_space(24.0);
                        ui.add(
                            egui::Label::new(RichText::new(&r.output).font(mono.clone())).extend(),
                        );
                    });
                }
                ui.add_space(4.0);
            }
        });
}

// ---------------------------------------------------------------------------------------------

/// Local date and time, `2026-12-26 14:03`.
pub fn format_time(t: i64) -> String {
    let tt = t as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    // SAFETY: localtime_r only writes into `tm`.
    if unsafe { libc::localtime_r(&tt, &mut tm) }.is_null() {
        return String::new();
    }
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}",
        tm.tm_year + 1900,
        tm.tm_mon + 1,
        tm.tm_mday,
        tm.tm_hour,
        tm.tm_min
    )
}
