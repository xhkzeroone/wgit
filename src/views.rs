//! The inside of a repository tab: the command bar, the menus, the log, diffs and the
//! dialogs' views; the frame around them is in frame.rs.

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
    CheckoutRevPrompt,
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
    /// Show a changed file's diff in a tab of its own.
    ShowDiff(String),
    /// Open a folder as a repository tab.
    OpenRepo(PathBuf),
    /// The worktrees dialog (to add one).
    Worktrees,
    /// Focus the commit message.
    FocusCommit,
    /// IntelliJ's Conflicts dialog.
    Conflicts,
}

/// Id of the commit message box (for keyboard focus and the input method).
#[path = "frame.rs"]
mod frame;
pub use frame::repo_ui;

pub fn message_id() -> egui::Id {
    egui::Id::unique("wgit-commit-message")
}

/// Flag for the window: the focused text field is multi-line (the commit message).
pub fn multiline_id() -> egui::Id {
    egui::Id::unique("wgit-multiline")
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

/// The bar under the tabs: branch, Fetch, Pull, Push, Stash, refresh; terminal on the right.
pub fn command_bar(
    ui: &mut Ui,
    tab: &mut RepoTab,
    out: &mut Vec<UiAct>,
    tools: &mut dyn FnMut(&mut Ui),
) {
    egui::Panel::top(("cmdbar", &tab.id))
        .frame(
            egui::Frame::new()
                .fill(ui.visuals().panel_fill)
                .inner_margin(w11ui::tokens::margin_bar()),
        )
        .show_separator_line(true)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = w11ui::tokens::SPACE_2;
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
                if egui::Popup::menu(&resp)
                    .show(|ui| branch_menu(ui, tab, out))
                    .is_none()
                {
                    // closed: the next opening starts empty, with the search box focused
                    let qid = branch_query_id(tab);
                    ui.data_mut(|d| {
                        d.remove::<String>(qid);
                        d.remove::<bool>(qid.with("focused"));
                    });
                }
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
                if bar_icon(ui, Icon::Refresh, &tr!("bar.refresh")).clicked() {
                    tab.refresh();
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    // at the right edge, under the window's close button
                    if bar_icon(ui, Icon::Terminal, &tr!("bar.terminal")).clicked() {
                        out.push(UiAct::Terminal(tab.root.clone()));
                    }
                    // the app's own: search
                    tools(ui);
                });
            });
        });
}

/// The command bar's search button: Go to Hash/Branch/Tag.
pub fn bar_search(ui: &mut Ui) -> egui::Response {
    let dark = ui.visuals().dark_mode;
    bar_button(
        ui,
        &format!("{} (Ctrl+G)", tr!("title.search")),
        move |p, r, c| icons::paint_color(p, r, Icon::Search, c, dark),
    )
}

fn bar_button(
    ui: &mut Ui,
    tip: &str,
    paint: impl Fn(&egui::Painter, egui::Rect, Color32),
) -> egui::Response {
    use w11ui::tokens as tk;
    let (rect, resp) = ui.allocate_exact_size(
        egui::vec2(tk::ICON_BUTTON_W, tk::CONTROL_H),
        egui::Sense::click(),
    );
    if let Some(f) = icons::subtle_fill(ui, &resp, false) {
        ui.painter().rect_filled(rect, tk::RADIUS_MD, f);
    }
    if resp.has_focus() {
        tk::paint_focus(ui, rect, tk::RADIUS_MD);
    }
    paint(
        ui.painter(),
        egui::Rect::from_center_size(rect.center(), egui::vec2(tk::ICON_MD, tk::ICON_MD)),
        ui.visuals().text_color(),
    );
    resp.on_hover_text(tip)
}

/// An icon button of the command bar (IconButton 32 × 30, icon 16).
fn bar_icon(ui: &mut Ui, icon: Icon, tip: &str) -> egui::Response {
    // IconButton: 32 × 30, icon 16, Subtle
    use w11ui::tokens as tk;
    let (rect, resp) = ui.allocate_exact_size(
        egui::vec2(tk::ICON_BUTTON_W, tk::CONTROL_H),
        egui::Sense::click(),
    );
    if let Some(f) = icons::subtle_fill(ui, &resp, false) {
        ui.painter().rect_filled(rect, tk::RADIUS_MD, f);
    }
    if resp.has_focus() {
        tk::paint_focus(ui, rect, tk::RADIUS_MD);
    }
    let c = tk::colors(ui.visuals()).text_primary;
    icons::paint_color(
        ui.painter(),
        egui::Rect::from_center_size(rect.center(), egui::vec2(tk::ICON_MD, tk::ICON_MD)),
        icon,
        c,
        ui.visuals().dark_mode,
    );
    resp.on_hover_text(tip)
}

fn separator(ui: &mut Ui) {
    // 1 × 16 between groups, 6 from each side with the 2 of item spacing
    let (r, _) = ui.allocate_exact_size(vec2(9.0, 16.0), Sense::hover());
    ui.painter().vline(
        r.center().x,
        r.y_range(),
        Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color),
    );
}

fn branch_query_id(tab: &RepoTab) -> egui::Id {
    egui::Id::NULL.with(("branch_query", tab.id.clone()))
}

/// The branch popup, like IntelliJ's: a search box, new branch, checkout a tag or revision,
/// then the local and the remote branches grouped by folder; each branch opens its actions.
pub fn branch_menu(ui: &mut Ui, tab: &RepoTab, out: &mut Vec<UiAct>) {
    ctxmenu::begin(ui);
    ui.set_min_width(340.0);
    let qid = branch_query_id(tab);
    let mut q: String = ui.data(|d| d.get_temp(qid)).unwrap_or_default();
    let focus_id = qid.with("focused");
    let r = egui::TextEdit::singleline(&mut q)
        .hint_text(tr!("branch.search"))
        .desired_width(f32::INFINITY)
        .margin(egui::Margin::symmetric(8, 5))
        .show(ui);
    w11ui::textinput::field(ui, &r, &q);
    if !ui.data(|d| d.get_temp::<bool>(focus_id).unwrap_or(false)) {
        r.response.request_focus();
        ui.data_mut(|d| d.insert_temp(focus_id, true));
    }
    let needle = q.trim().to_lowercase();
    ui.data_mut(|d| d.insert_temp(qid, q.clone()));
    let enter = r.response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    ui.add_space(4.0);
    let head = tab.refs.local().find(|b| b.head).map(|b| b.name.clone());
    let web_host = tab.web().map(|w| w.host.name());
    let matches = |name: &str| needle.is_empty() || name.to_lowercase().contains(&needle);
    // the current branch first, like IntelliJ
    let mut locals: Vec<&crate::git::Branch> =
        tab.refs.local().filter(|b| matches(&b.name)).collect();
    locals.sort_by_key(|b| !b.head);
    let remotes: Vec<&crate::git::Branch> =
        tab.refs.remote().filter(|b| matches(&b.name)).collect();
    if enter {
        // Enter: the first branch found
        if let Some(b) = locals.iter().find(|b| !b.head) {
            out.push(UiAct::Git(GitAct::Checkout(b.name.clone())));
            ui.close();
        } else if let Some(b) = remotes.first() {
            out.push(UiAct::Git(GitAct::CheckoutRemote(b.name.clone())));
            ui.close();
        }
    }
    if needle.is_empty() {
        // OpenGit's branch popup: sync actions first, then branch actions
        let idle = tab.busy.is_none();
        if ctxmenu::item(ui, None, &tr!("branch.update_project"), "", idle).clicked() {
            out.push(UiAct::Git(GitAct::Pull { rebase: false }));
            ui.close();
        }
        if ctxmenu::item(ui, None, &tr!("branch.commit"), "Ctrl+K", true).clicked() {
            out.push(UiAct::FocusCommit);
            ui.close();
        }
        if ctxmenu::item(ui, None, &tr!("branch.push"), "Ctrl+Shift+K", idle).clicked() {
            out.push(UiAct::Git(GitAct::Push { force: false }));
            ui.close();
        }
        ctxmenu::separator(ui);
        if ctxmenu::item(ui, Some(Icon::Plus), &tr!("branch.new"), "", true).clicked() {
            out.push(UiAct::NewBranch { from: None });
            ui.close();
        }
        if ctxmenu::item(ui, None, &tr!("branch.checkout_rev"), "", true).clicked() {
            out.push(UiAct::CheckoutRevPrompt);
            ui.close();
        }
        ctxmenu::separator(ui);
    }
    let max_h = (ui.ctx().content_rect().height() - 260.0).max(240.0);
    egui::ScrollArea::vertical()
        .max_height(max_h)
        .show(ui, |ui| {
            if !locals.is_empty() {
                popup_section(ui, &tr!("branch.local"));
                let rows: Vec<(String, &crate::git::Branch)> =
                    locals.iter().map(|b| (b.name.clone(), *b)).collect();
                branch_tree(ui, tab, &rows, !needle.is_empty(), "local", &mut |ui, b| {
                    let web = tab.web_branch(&b.name).and(web_host);
                    local_branch_menu(ui, b, head.as_deref(), web, out);
                });
            }
            if !remotes.is_empty() {
                ctxmenu::separator(ui);
                popup_section(ui, &tr!("branch.remote"));
                let rows: Vec<(String, &crate::git::Branch)> =
                    remotes.iter().map(|b| (b.name.clone(), *b)).collect();
                branch_tree(
                    ui,
                    tab,
                    &rows,
                    !needle.is_empty(),
                    "remote",
                    &mut |ui, b| {
                        let web = tab.web_branch(&b.name).and(web_host);
                        remote_branch_menu(ui, b, head.as_deref(), web, out);
                    },
                );
            }
            if locals.is_empty() && remotes.is_empty() {
                ui.add_space(6.0);
                ui.label(
                    RichText::new(tr!("branch.none_found")).color(ui.visuals().weak_text_color()),
                );
                ui.add_space(6.0);
            }
        });
}

fn popup_section(ui: &mut Ui, title: &str) {
    ui.add_space(2.0);
    ui.horizontal(|ui| {
        ui.add_space(10.0);
        ui.label(
            RichText::new(title)
                .small()
                .strong()
                .color(ui.visuals().weak_text_color()),
        );
    });
    ui.add_space(2.0);
}

/// Branches as a tree: `feature/a` and `feature/b` under a `feature` folder that opens and
/// closes. While searching, the folders are all open.
/// Paints a row's icon in the given rect and colour.
type RowPaint = Box<dyn Fn(&Ui, Rect, Color32)>;

fn branch_tree(
    ui: &mut Ui,
    tab: &RepoTab,
    rows: &[(String, &crate::git::Branch)],
    all_open: bool,
    key: &str,
    actions: &mut dyn FnMut(&mut Ui, &crate::git::Branch),
) {
    // (folder path, depth) already drawn, and folders closed
    let mut shown: Vec<String> = vec![];
    let mut closed: Vec<String> = vec![];
    for (name, b) in rows {
        let parts: Vec<&str> = name.split('/').collect();
        let mut hidden = false;
        for d in 0..parts.len() - 1 {
            let folder = parts[..=d].join("/");
            if closed
                .iter()
                .any(|c| folder.starts_with(&format!("{c}/")) || *c == folder)
            {
                hidden = true;
                continue;
            }
            if hidden || shown.contains(&folder) {
                continue;
            }
            shown.push(folder.clone());
            let id = egui::Id::NULL.with(("branch_folder", tab.id.clone(), key, folder.clone()));
            let open = all_open || ui.data(|m| m.get_temp::<bool>(id).unwrap_or(true));
            let indent = 14.0 * d as f32;
            let arrow = if open {
                Icon::ChevronDown
            } else {
                Icon::ChevronRight
            };
            let r = ctxmenu::row(
                ui,
                Some(&move |ui: &Ui, r: Rect, c: Color32| {
                    let r = r.translate(vec2(indent, 0.0));
                    icons::paint(ui.painter(), r.shrink(3.0), arrow, c)
                }),
                &format!("{}{}", " ".repeat((indent / 4.0) as usize), parts[d]),
                "",
                true,
                false,
                false,
            );
            if r.clicked() && !all_open {
                ui.data_mut(|m| m.insert_temp(id, !open));
            }
            if !open {
                closed.push(folder);
                hidden = true;
            }
        }
        if hidden {
            continue;
        }
        let depth = parts.len() - 1;
        let indent = 14.0 * depth as f32;
        let head = b.head;
        let remote = b.remote;
        let icon: RowPaint = Box::new(move |ui: &Ui, r: Rect, c: Color32| {
            let r = r.translate(vec2(indent, 0.0));
            let dark = ui.visuals().dark_mode;
            if head {
                gicons::paint_color(ui.painter(), r, G::Branch, c, dark)
            } else if remote {
                gicons::paint_color(ui.painter(), r, G::Cloud, c, dark)
            } else {
                gicons::paint_color(ui.painter(), r, G::Branch, c, dark)
            }
        });
        let leaf = parts[depth];
        let mut text = format!("{}{leaf}", " ".repeat((indent / 4.0) as usize));
        if !b.track.is_empty() {
            text.push_str(&format!("   {}", track_short(&b.track)));
        }
        ctxmenu::submenu_with(ui, Some(icon), &text, |ui| actions(ui, b));
    }
}

fn banners(ui: &mut Ui, tab: &mut RepoTab, out: &mut Vec<UiAct>) {
    let op = tab.status.as_ref().and_then(|s| s.in_progress);
    if let Some(op) = op {
        let conflicts = tab.files().filter(|f| f.kind == Kind::Conflict).count();
        info_bar(
            ui,
            format!("op-{}", tab.id),
            w11ui::tokens::colors(ui.visuals()).warning,
            |ui| {
                let text = if conflicts > 0 {
                    tr!("banner.conflicts", op = op.verb(), n = conflicts)
                } else {
                    tr!("banner.in_progress", op = op.verb())
                };
                ui.label(text);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add(w11ui::button::standard(tr!("banner.abort")))
                        .clicked()
                    {
                        out.push(UiAct::Git(GitAct::Abort));
                    }
                    if conflicts > 0
                        && ui
                            .add(w11ui::button::standard(tr!("banner.resolve")))
                            .clicked()
                    {
                        out.push(UiAct::Conflicts);
                    }
                    if op != crate::git::InProgress::Merge
                        && ui
                            .add(w11ui::button::standard(tr!("banner.skip")))
                            .clicked()
                    {
                        out.push(UiAct::Git(GitAct::Skip));
                    }
                    if ui
                        .add_enabled(
                            conflicts == 0,
                            w11ui::button::standard(tr!("banner.continue")),
                        )
                        .clicked()
                    {
                        out.push(UiAct::Git(GitAct::Continue));
                    }
                });
            },
        );
    }
    let mut close = false;
    let mut console = false;
    if let Some(e) = &tab.error {
        info_bar(
            ui,
            format!("err-{}", tab.id),
            w11ui::tokens::colors(ui.visuals()).danger,
            |ui| {
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                    if icons::button(ui, Icon::Close, &tr!("banner.dismiss"), false).clicked() {
                        close = true;
                    }
                    if ui.small_button(tr!("banner.console")).clicked() {
                        console = true;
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
    if console {
        set_view(tab, View::Console);
    }
}

fn info_bar(ui: &mut Ui, id: String, color: Color32, add: impl FnOnce(&mut Ui)) {
    egui::Panel::top(id)
        .frame(w11ui::tokens::infobar_frame(ui.visuals(), color, false))
        .show_separator_line(false)
        .show(ui, |ui| {
            ui.horizontal(|ui| add(ui));
        });
}

// ---------------------------------------------------------------------------------------------
// Menus of branches, tags and files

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
    // the order of IntelliJ's branch actions
    ctxmenu::begin(ui);
    let other = head.filter(|h| *h != b.name);
    if ctxmenu::item(ui, None, &tr!("menu.checkout"), "", !b.head).clicked() {
        out.push(UiAct::Git(GitAct::Checkout(b.name.clone())));
        ui.close();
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
    compare_items(ui, &b.name, b.head, out);
    if let Some(h) = other {
        branch_merge_items(ui, &b.name, h, out);
    }
    if ctxmenu::item(ui, None, &tr!("bar.push"), "", b.head).clicked() {
        out.push(UiAct::Git(GitAct::Push { force: false }));
        ui.close();
    }
    ctxmenu::separator(ui);
    if ctxmenu::item(ui, Some(Icon::Rename), &tr!("menu.rename"), "", true).clicked() {
        out.push(UiAct::RenameBranch(b.name.clone()));
        ui.close();
    }
    if ctxmenu::item(ui, Some(Icon::Delete), &tr!("menu.delete"), "", !b.head).clicked() {
        out.push(UiAct::DeleteBranch(b.name.clone()));
        ui.close();
    }
    ctxmenu::separator(ui);
    if ctxmenu::item(ui, Some(Icon::Copy), &tr!("menu.copy_name"), "", true).clicked() {
        out.push(UiAct::Copy(b.name.clone()));
        ui.close();
    }
    web_item(ui, web, WebTarget::Branch(b.name.clone()), out);
}

/// "Rebase current onto it" and "Merge it into current", in IntelliJ's order.
fn branch_merge_items(ui: &mut Ui, name: &str, head: &str, out: &mut Vec<UiAct>) {
    if ctxmenu::item(
        ui,
        None,
        &tr!("menu.rebase_onto", name = head, onto = name),
        "",
        true,
    )
    .clicked()
    {
        out.push(UiAct::Git(GitAct::Rebase(name.to_owned())));
        ui.close();
    }
    if ctxmenu::row(
        ui,
        Some(&|ui: &Ui, r: Rect, c: Color32| {
            gicons::paint_color(ui.painter(), r, G::Merge, c, ui.visuals().dark_mode)
        }),
        &tr!("menu.merge_into", name = name, into = head),
        "",
        true,
        false,
        false,
    )
    .clicked()
    {
        out.push(UiAct::Git(GitAct::Merge(name.to_owned())));
        ui.close();
    }
    ctxmenu::separator(ui);
}

fn remote_branch_menu(
    ui: &mut Ui,
    b: &crate::git::Branch,
    head: Option<&str>,
    web: Option<&str>,
    out: &mut Vec<UiAct>,
) {
    // the order of IntelliJ's remote branch actions
    ctxmenu::begin(ui);
    if ctxmenu::item(ui, None, &tr!("menu.checkout"), "", true).clicked() {
        out.push(UiAct::Git(GitAct::CheckoutRemote(b.name.clone())));
        ui.close();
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
    compare_items(ui, &b.name, false, out);
    if let Some(h) = head {
        branch_merge_items(ui, &b.name, h, out);
    }
    if ctxmenu::item(ui, Some(Icon::Delete), &tr!("menu.delete_remote"), "", true).clicked() {
        out.push(UiAct::Git(GitAct::DeleteRemoteBranch(b.name.clone())));
        ui.close();
    }
    if web.is_some() {
        ctxmenu::separator(ui);
        web_item(ui, web, WebTarget::Branch(b.name.clone()), out);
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

/// Show a tool window's tab: Commit or Stash in the Commit window, Log, Console or
/// Worktrees in the Git window. The editor keeps what it shows.
pub fn set_view(tab: &mut RepoTab, v: View) {
    if v.in_commit_window() {
        tab.show_commit = true;
        tab.commit_tab = v;
    } else {
        tab.show_git = true;
        tab.show_term = false;
        tab.git_tab = v;
        if v == View::Worktrees {
            tab.worktree_list = None;
        }
    }
    if v == View::History && !tab.log_loaded {
        tab.load_log();
    }
}

/// Show the window and tab of `v`, or hide the window when it already shows it
/// (IntelliJ's Alt+0 / Alt+9).
pub fn toggle_view(tab: &mut RepoTab, v: View) {
    let shown = if v.in_commit_window() {
        tab.show_commit && tab.commit_tab == v
    } else {
        tab.show_git && tab.git_tab == v
    };
    if shown {
        if v.in_commit_window() {
            tab.show_commit = false;
        } else {
            tab.show_git = false;
        }
    } else {
        set_view(tab, v);
    }
}

/// Show or hide the Terminal window (IntelliJ's Alt+F12); it takes the Git window's place.
pub fn toggle_terminal(tab: &mut RepoTab) {
    tab.show_term = !tab.show_term;
    if tab.show_term {
        tab.show_git = false;
        tab.term.opened();
    }
}

fn show_branch(tab: &mut RepoTab, b: Option<String>) {
    let changed = tab.log_branch != b;
    tab.log_branch = b;
    set_view(tab, View::History);
    if changed {
        tab.load_log();
    }
}

/// The menu of a tag.
fn tag_menu(ui: &mut Ui, t: &str, out: &mut Vec<UiAct>) {
    ctxmenu::begin(ui);
    if ctxmenu::item(ui, None, &tr!("menu.checkout"), "", true).clicked() {
        out.push(UiAct::Git(GitAct::CheckoutCommit(t.to_owned())));
        ui.close();
    }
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
            from: Some(t.to_owned()),
        });
        ui.close();
    }
    ctxmenu::separator(ui);
    compare_items(ui, t, false, out);
    if ctxmenu::item(ui, Some(Icon::Copy), &tr!("menu.copy_name"), "", true).clicked() {
        out.push(UiAct::Copy(t.to_owned()));
        ui.close();
    }
    ctxmenu::separator(ui);
    if ctxmenu::item(ui, Some(Icon::Delete), &tr!("menu.delete_tag"), "", true).clicked() {
        out.push(UiAct::Git(GitAct::DeleteTag(t.to_owned())));
        ui.close();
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
    let (rect, resp) = ui.allocate_exact_size(
        vec2(ui.available_width(), w11ui::tokens::ROW_H),
        Sense::click(),
    );
    let mut hit = false;
    if ui.is_rect_visible(rect) {
        if let Some(f) = content_row_fill(ui, &resp, selected) {
            ui.painter().rect_filled(
                w11ui::tokens::row_fill_rect(rect),
                w11ui::tokens::RADIUS_MD,
                f,
            );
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
        if let Some((icon, tip)) = button
            && (resp.hovered() || selected)
        {
            let br =
                Rect::from_center_size(pos2(rect.max.x - 36.0, rect.center().y), vec2(20.0, 20.0));
            let b = ui
                .interact(
                    br,
                    ui.scope_id().with(("filebtn", path, selected)),
                    Sense::click(),
                )
                .on_hover_text(tip);
            if let Some(f) = icons::subtle_fill(ui, &b, false) {
                ui.painter().rect_filled(br, w11ui::tokens::RADIUS_SM, f);
            }
            icons::paint_color(
                ui.painter(),
                Rect::from_center_size(
                    br.center(),
                    vec2(w11ui::tokens::ICON_SM, w11ui::tokens::ICON_SM),
                ),
                icon,
                w11ui::tokens::colors(ui.visuals()).text_primary,
                ui.visuals().dark_mode,
            );
            hit = b.clicked();
        }
    }
    (resp.on_hover_text(path), hit)
}

/// Commit: the checked files (IntelliJ's way) or what is staged.
fn commit_act(
    by_check: bool,
    checked: &[FileEntry],
    excluded: &std::collections::HashMap<String, std::collections::HashSet<u64>>,
    push: bool,
) -> GitAct {
    if !by_check {
        return GitAct::Commit { push };
    }
    let mut paths = vec![];
    for f in checked {
        paths.push(f.path.clone());
        if let Some(o) = &f.orig {
            paths.push(o.clone());
        }
    }
    let add = checked
        .iter()
        .filter(|f| f.kind == Kind::Untracked)
        .map(|f| f.path.clone())
        .collect();
    // files with some of their blocks left out
    let partial = checked
        .iter()
        .filter_map(|f| {
            let ex = excluded.get(&f.path).filter(|e| !e.is_empty())?;
            Some((f.path.clone(), ex.iter().copied().collect()))
        })
        .collect();
    GitAct::CommitOnly {
        paths,
        add,
        partial,
        push,
    }
}

/// The diff of `tab.diff`, with hunk buttons. Returns the git action of a clicked hunk button.
/// The names of a diff's two sides, as OpenGit's `sideLabel`.
fn diff_labels(k: &DiffKey, local: bool) -> (String, String, Option<String>) {
    let yours = tr!("diff.your_version");
    match k {
        DiffKey::Work { .. } => (
            "HEAD".into(),
            yours,
            local.then(|| tr!("diff.working_copy")),
        ),
        DiffKey::Commit { hash, .. } => (format!("{}^", short(hash)), short(hash).to_owned(), None),
        DiffKey::Stash(i) => (format!("stash@{{{i}}}^"), format!("stash@{{{i}}}"), None),
        DiffKey::Range { from, to, .. } => (
            short(from).to_owned(),
            to.as_deref().map(|t| short(t).to_owned()).unwrap_or(yours),
            None,
        ),
    }
}

/// `blocks`: the local change whose blocks get ">>" and check boxes.
fn diff_pane(
    ui: &mut Ui,
    tab: &mut RepoTab,
    actions: &[(HunkAction, String)],
    blocks: Option<&FileEntry>,
) -> Option<GitAct> {
    if tab.diff_key.is_some() {
        let id = format!("{:?}", tab.diff_key);
        let count = tab.diff.as_ref().map(|(_, d)| d.change_count());
        if crate::diff::toolbar(ui, &id, count)
            && let Some(k) = tab.diff_key.clone()
        {
            tab.load_diff(k);
        }
        if let Some(k) = &tab.diff_key {
            let (l, r, badge) = diff_labels(k, blocks.is_some());
            crate::diff::labels(ui, &l, &r, badge.as_deref());
        }
        let y = ui.cursor().min.y;
        ui.painter().hline(
            ui.max_rect().x_range(),
            y,
            Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color),
        );
    }
    if let Some(e) = &tab.diff_err {
        empty_note(ui, e);
        return None;
    }
    let Some((raw, d)) = &tab.diff else {
        if tab.diff_key.is_some() {
            ui.add_space(w11ui::tokens::SPACE_48 - 8.0);
            ui.vertical_centered(|ui| ui.add(egui::Spinner::new().size(w11ui::tokens::ICON_LG)));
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
    let excluded = blocks
        .and_then(|f| tab.excluded_blocks.get(&f.path))
        .cloned()
        .unwrap_or_default();
    let ctl = blocks.filter(|_| ws_keep).map(|f| diff::BlockCtl {
        included: tab.checked(f),
        excluded: &excluded,
    });
    match diff::view(ui, id, d, &acts, ctl.as_ref())? {
        diff::ViewOut::Hunk(h, a) => {
            let patch = d.hunk_patch(raw, h)?;
            Some(GitAct::Hunk { patch, action: a })
        }
        diff::ViewOut::Revert(b) => {
            let patch = d.blocks_patch(raw, &|k| k == b, false)?;
            Some(GitAct::Hunk {
                patch,
                action: HunkAction::Discard,
            })
        }
        diff::ViewOut::Toggle(key, all) => {
            let path = blocks?.path.clone();
            tab.toggle_block(&path, key, &all);
            None
        }
    }
}

fn empty_note(ui: &mut Ui, text: &str) {
    ui.add_space(30.0);
    ui.vertical_centered(|ui| ui.label(RichText::new(text).color(ui.visuals().weak_text_color())));
}

// ---------------------------------------------------------------------------------------------
// History

const LANE_W: f32 = 14.0;
/// A log row (Table): 28.
const ROW_H: f32 = w11ui::tokens::ROW_H;

/// ListRow / Table in content: hover `subtle_hover`, selected `accent_tint`.
pub fn content_row_fill(ui: &Ui, resp: &egui::Response, selected: bool) -> Option<Color32> {
    let c = w11ui::tokens::colors(ui.visuals());
    if selected {
        Some(c.accent_tint)
    } else if resp.hovered() {
        Some(c.subtle_hover)
    } else {
        None
    }
}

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

/// A small toggle inside a search field (".*", "Cc"), 20×20 as OpenGit's.
fn toggle(ui: &mut Ui, on: &mut bool, text: &str, tip: &str) -> bool {
    let (rect, r) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::click());
    if *on {
        // on: subtle_selected, as every toggled button
        let fill = w11ui::tokens::colors(ui.visuals()).subtle_selected;
        ui.painter().rect_filled(rect, 4.0, fill);
    } else if r.hovered() {
        ui.painter()
            .rect_filled(rect, 4.0, w11ui::tokens::colors(ui.visuals()).subtle_hover);
    }
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        text,
        egui::FontId::monospace(w11ui::tokens::TEXT_CAPTION),
        if *on {
            ui.visuals().strong_text_color()
        } else {
            ui.visuals().text_color().gamma_multiply(0.85)
        },
    );
    let r = r.on_hover_text(tip);
    if r.clicked() {
        *on = !*on;
    }
    r.clicked()
}

/// OpenGit's log filter button: 24 high; "User ⌄" when unset, "User: value ×" on the
/// selected fill when set. Returns the button and whether × was clicked.
pub fn filter_button(ui: &mut Ui, text: &str, active: bool) -> (egui::Response, bool) {
    let font = egui::TextStyle::Body.resolve(ui.style());
    let g = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font, ui.visuals().text_color());
    // compact control (24): 8 + text + 6 + chevron 10 + 8; set filter: accent tint + ×
    use w11ui::tokens as tk;
    // the × of a set filter takes the chevron's place
    let tail = 6.0 + 10.0 + 8.0;
    let w = (8.0 + g.size().x).min(220.0) + tail;
    let (rect, r) = ui.allocate_exact_size(vec2(w, tk::CONTROL_H_COMPACT), Sense::click());
    let c = tk::colors(ui.visuals());
    // a set filter is "on": subtle_selected, as every toggled button
    if let Some(f) = w11ui::icons::subtle_fill(ui, &r, active) {
        ui.painter().rect_filled(rect, tk::RADIUS_SM, f);
    }
    if r.has_focus() {
        tk::paint_focus(ui, rect, tk::RADIUS_SM);
    }
    let text_rect = Rect::from_min_max(
        pos2(rect.min.x + 8.0, rect.min.y),
        pos2(rect.max.x - tail, rect.max.y),
    );
    let fg = if active {
        ui.visuals().strong_text_color()
    } else {
        ui.visuals().text_color()
    };
    ui.painter().with_clip_rect(text_rect).galley(
        pos2(text_rect.min.x, rect.center().y - g.size().y / 2.0),
        g,
        fg,
    );
    let icon_c = ui.visuals().text_color().gamma_multiply(0.85);
    let mut cleared = false;
    if active {
        let xr = Rect::from_center_size(pos2(rect.max.x - 13.0, rect.center().y), vec2(18.0, 18.0));
        let x = ui.interact(xr, r.id.with("clear"), Sense::click());
        if x.hovered() {
            ui.painter().rect_filled(xr, tk::RADIUS_SM, c.subtle_hover);
        }
        icons::paint(
            ui.painter(),
            Rect::from_center_size(xr.center(), vec2(10.0, 10.0)),
            Icon::Close,
            if x.hovered() {
                ui.visuals().strong_text_color()
            } else {
                icon_c
            },
        );
        cleared = x.clicked();
    } else {
        icons::paint(
            ui.painter(),
            Rect::from_center_size(pos2(rect.max.x - 13.0, rect.center().y), vec2(10.0, 10.0)),
            Icon::ChevronDown,
            icon_c,
        );
    }
    (r, cleared)
}

/// A filter's drop-down, which stays open while its checkboxes and fields are used.
/// True when its × was clicked.
fn filter_box(
    ui: &mut Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    text: String,
    active: bool,
    _width: f32,
    add: impl FnOnce(&mut Ui),
) -> bool {
    let (r, cleared) = filter_button(ui, &text, active);
    egui::Popup::menu(&r)
        .id(egui::Id::NULL.with(id))
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            egui::ScrollArea::vertical().max_height(420.0).show(ui, add);
        });
    cleared
}

fn author_filter(ui: &mut Ui, tab: &mut RepoTab) -> bool {
    let mut changed = false;
    let text = match tab.log_authors.as_slice() {
        [] => tr!("log.f_user"),
        [one] => format!("{}: {one}", tr!("log.f_user")),
        many => format!(
            "{}: {}",
            tr!("log.f_user"),
            tr!("log.users", n = many.len())
        ),
    };
    let active = !tab.log_authors.is_empty();
    let id = tab.id.clone();
    let cleared = filter_box(ui, ("log_user", &id), text, active, 105.0, |ui| {
        ui.set_min_width(220.0);
        if w11ui::check::option(ui, tab.log_authors.is_empty(), tr!("log.user_any")).clicked() {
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
            if w11ui::check::checkbox(ui, &mut on, &a).changed() {
                if on {
                    tab.log_authors.push(a);
                } else {
                    tab.log_authors.retain(|x| *x != a);
                }
                changed = true;
            }
        }
    });
    if cleared {
        tab.log_authors.clear();
        changed = true;
    }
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
    } else if tab.log_dates == DateRange::Any {
        tr!("log.f_date")
    } else {
        format!("{}: {}", tr!("log.f_date"), tab.log_dates.label())
    };
    let active = tab.log_dates != DateRange::Any;
    let id = tab.id.clone();
    let cleared = filter_box(ui, ("log_date", &id), text, active, 105.0, |ui| {
        ui.set_min_width(220.0);
        for d in DateRange::ALL {
            if w11ui::check::option(ui, tab.log_dates == d, d.label()).clicked()
                && tab.log_dates != d
            {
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
    if cleared {
        tab.log_dates = DateRange::Any;
        changed = true;
    }
    changed
}

fn path_filter(ui: &mut Ui, tab: &mut RepoTab, out: &mut Vec<UiAct>) -> bool {
    let mut changed = false;
    let text = match &tab.log_path {
        Some(p) => format!("{}: {p}", tr!("log.f_paths")),
        None => tr!("log.f_paths"),
    };
    let active = tab.log_path.is_some();
    let id = tab.id.clone();
    let field_id = ui.make_persistent_id(("log_path_text", &id));
    let cleared = filter_box(ui, ("log_path", &id), text, active, 115.0, |ui| {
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
            if ui
                .add(w11ui::button::standard(tr!("log.pick_file")))
                .clicked()
            {
                out.push(UiAct::PickLogPath { folder: false });
                ui.close();
            }
            if ui
                .add(w11ui::button::standard(tr!("log.pick_folder")))
                .clicked()
            {
                out.push(UiAct::PickLogPath { folder: true });
                ui.close();
            }
        });
        ui.separator();
        ui.horizontal(|ui| {
            if ui.add(w11ui::button::standard(tr!("log.apply"))).clicked() || enter {
                let p = v.trim().trim_start_matches("./").to_owned();
                tab.log_path = Some(p).filter(|p| !p.is_empty());
                changed = true;
                ui.close();
            }
            if ui
                .add_enabled(
                    tab.log_path.is_some(),
                    w11ui::button::standard(tr!("log.all_files")),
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
    if cleared {
        tab.log_path = None;
        changed = true;
    }
    if changed {
        ui.data_mut(|d| d.remove::<String>(field_id));
    }
    changed
}

/// Order and columns, remembered.
/// The log's View Options (eye): order and columns. True when the order changed.
fn view_options(ui: &mut Ui, tab: &RepoTab) -> bool {
    let _ = tab;
    let mut o = crate::prefs::log_view();
    let before = o;
    // IconButton: 32 × 30, icon 16, Subtle, two tones
    use w11ui::tokens as tk;
    let (rect, r) = ui.allocate_exact_size(vec2(tk::ICON_BUTTON_W, tk::CONTROL_H), Sense::click());
    if let Some(f) = icons::subtle_fill(ui, &r, false) {
        ui.painter().rect_filled(rect, tk::RADIUS_MD, f);
    }
    if r.has_focus() {
        tk::paint_focus(ui, rect, tk::RADIUS_MD);
    }
    icons::paint_color(
        ui.painter(),
        Rect::from_center_size(rect.center(), vec2(tk::ICON_MD, tk::ICON_MD)),
        Icon::Eye,
        tk::colors(ui.visuals()).text_primary,
        ui.visuals().dark_mode,
    );
    let r = r.on_hover_text(tr!("log.view"));
    egui::Popup::menu(&r)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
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
            w11ui::check::checkbox(ui, &mut o.author, tr!("log.col_author"));
            w11ui::check::checkbox(ui, &mut o.date, tr!("log.col_date"));
            w11ui::check::checkbox(ui, &mut o.hash, tr!("log.col_hash"));
        });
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
            } else if let q = tab.log_query()
                && (q.narrows() || q.path.is_some())
            {
                tr!("log.no_match")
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
            if let Some(f) = content_row_fill(ui, &resp, selected) {
                ui.painter().rect_filled(
                    w11ui::tokens::row_fill_rect(rect),
                    w11ui::tokens::RADIUS_MD,
                    f,
                );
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
                // Badge (text label): 24 high, 10 each side, round, ground = label colour
                // × 0.16 light / 0.24 dark, bold text in the label colour. The colours keep their
                // meaning in the whole family: purple = branch, blue = remote, green = tag.
                let [green, _, blue, purple, _] = w11ui::tokens::labels(dark);
                let col = match kind {
                    Badge::Head | Badge::Local => purple,
                    Badge::Remote => blue,
                    Badge::Tag => green,
                };
                let bold = egui::FontId::new(small.size, egui::FontFamily::Name("bold".into()));
                let bold = if ui.fonts_mut(|f| f.families().contains(&bold.family)) {
                    bold
                } else {
                    small.clone()
                };
                let g = sp.layout_no_wrap(text, bold, col);
                let h = w11ui::tokens::CONTROL_H_COMPACT;
                let br = Rect::from_min_size(pos2(x, mid - h / 2.0), vec2(g.size().x + 20.0, h));
                sp.rect_filled(
                    br,
                    h / 2.0,
                    col.gamma_multiply(if dark { 0.24 } else { 0.16 }),
                );
                sp.galley(pos2(br.min.x + 10.0, mid - g.size().y / 2.0), g, col);
                x = br.max.x + w11ui::tokens::SPACE_4;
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
                    .find(|x| x.parents.contains(&c.hash))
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

/// The menu of a commit in History, in the order of IntelliJ's Git log.
fn commit_menu(ui: &mut Ui, m: &MenuCommit, cur: Option<&str>, out: &mut Vec<UiAct>) {
    let (hash, refs) = (m.hash.as_str(), m.refs.as_slice());
    let on_head = refs.iter().any(|r| r.starts_with("HEAD"));
    let act = |ui: &mut Ui,
               out: &mut Vec<UiAct>,
               icon: Option<Icon>,
               label: String,
               keys: &str,
               on: bool,
               a: UiAct| {
        if ctxmenu::item(ui, icon, &label, keys, on).clicked() {
            out.push(a);
            ui.close();
        }
    };
    ctxmenu::begin(ui);
    // copy, patch, cherry-pick
    act(
        ui,
        out,
        Some(Icon::Copy),
        tr!("menu.copy_hash"),
        "",
        true,
        UiAct::Copy(hash.to_owned()),
    );
    let patch = |copy| UiAct::CommitPatch {
        hash: hash.to_owned(),
        subject: m.subject.clone(),
        copy,
    };
    act(
        ui,
        out,
        None,
        tr!("menu.create_patch_here"),
        "",
        true,
        patch(false),
    );
    act(ui, out, None, tr!("menu.copy_patch"), "", true, patch(true));
    act(
        ui,
        out,
        None,
        tr!("menu.cherry_pick"),
        "",
        !on_head,
        UiAct::Git(GitAct::CherryPick(hash.to_owned())),
    );
    ctxmenu::separator(ui);
    // checkout and compare
    act(
        ui,
        out,
        None,
        tr!("menu.checkout_revision_n", hash = short(hash)),
        "",
        true,
        UiAct::Git(GitAct::CheckoutCommit(hash.to_owned())),
    );
    act(
        ui,
        out,
        None,
        tr!("menu.compare_local"),
        "",
        true,
        UiAct::Compare {
            from: hash.to_owned(),
            to: None,
            path: None,
        },
    );
    let other = m.other.clone();
    act(
        ui,
        out,
        None,
        tr!("menu.compare_versions"),
        if other.is_some() { "" } else { "Ctrl+click" },
        other.is_some(),
        UiAct::Compare {
            from: other.unwrap_or_default(),
            to: Some(hash.to_owned()),
            path: None,
        },
    );
    ctxmenu::separator(ui);
    // reset, revert, undo
    if let Some(b) = cur {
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
    act(
        ui,
        out,
        None,
        tr!("menu.revert"),
        "",
        true,
        UiAct::Git(GitAct::Revert(hash.to_owned())),
    );
    if on_head && m.parent.is_some() {
        act(
            ui,
            out,
            None,
            tr!("menu.undo_commit"),
            "",
            cur.is_some(),
            UiAct::Git(GitAct::Reset {
                to: "HEAD~1".into(),
                mode: ResetMode::Soft,
            }),
        );
    }
    ctxmenu::separator(ui);
    // rewriting history (commits of the current branch)
    let mine = cur.is_some();
    act(
        ui,
        out,
        None,
        tr!("menu.reword"),
        "",
        mine,
        UiAct::Reword(hash.to_owned()),
    );
    act(
        ui,
        out,
        None,
        tr!("menu.fixup"),
        "",
        mine,
        UiAct::Fixup {
            hash: hash.to_owned(),
            squash: false,
        },
    );
    act(
        ui,
        out,
        None,
        tr!("menu.squash_into"),
        "",
        mine,
        UiAct::Fixup {
            hash: hash.to_owned(),
            squash: true,
        },
    );
    act(
        ui,
        out,
        None,
        tr!("menu.drop_commit"),
        "",
        mine,
        UiAct::Git(GitAct::RewriteOne {
            hash: hash.to_owned(),
            action: crate::rewrite::Action::Drop,
            message: None,
        }),
    );
    act(
        ui,
        out,
        None,
        tr!("menu.rebase_from"),
        "",
        mine,
        UiAct::RebaseFrom(hash.to_owned()),
    );
    act(
        ui,
        out,
        None,
        tr!("menu.push_up_to"),
        "",
        mine,
        UiAct::Git(GitAct::PushUpTo(hash.to_owned())),
    );
    ctxmenu::separator(ui);
    // new branch, tag
    act(
        ui,
        out,
        Some(Icon::Plus),
        tr!("menu.new_branch_here"),
        "",
        true,
        UiAct::NewBranch {
            from: Some(hash.to_owned()),
        },
    );
    act(
        ui,
        out,
        None,
        tr!("menu.new_tag_here"),
        "",
        true,
        UiAct::NewTag {
            at: hash.to_owned(),
        },
    );
    ctxmenu::separator(ui);
    // moving around
    act(
        ui,
        out,
        None,
        tr!("menu.go_child"),
        "",
        m.child.is_some(),
        UiAct::GoTo(m.child.clone().unwrap_or_default()),
    );
    act(
        ui,
        out,
        None,
        tr!("menu.go_parent"),
        "",
        m.parent.is_some(),
        UiAct::GoTo(m.parent.clone().unwrap_or_default()),
    );
    act(
        ui,
        out,
        None,
        tr!("menu.go_to"),
        "Ctrl+G",
        true,
        UiAct::GoToPrompt,
    );
    if m.web.is_some() {
        ctxmenu::separator(ui);
        web_item(ui, m.web, WebTarget::Commit(hash.to_owned()), out);
    }
}

/// Paths grouped by folder, the files at the top level first: (folder, indices).
fn dir_groups(paths: &[&str]) -> Vec<(String, Vec<usize>)> {
    let mut m: std::collections::BTreeMap<String, Vec<usize>> = Default::default();
    for (i, p) in paths.iter().enumerate() {
        let dir = p.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
        m.entry(dir.to_owned()).or_default().push(i);
    }
    for v in m.values_mut() {
        v.sort_by_key(|&i| paths[i].rsplit('/').next().unwrap_or("").to_lowercase());
    }
    m.into_iter().collect()
}

/// The commit's message, hash, author, dates and parents.
fn commit_info(ui: &mut Ui, d: &crate::git::CommitDetail, out: &mut Vec<UiAct>) {
    // OpenGit's message box: subject, body, then "hash author <email> on date"
    ui.spacing_mut().item_spacing.y = 0.0;
    let mut lines = d.message.trim_end().lines();
    ui.add(
        egui::Label::new(
            RichText::new(lines.next().unwrap_or(""))
                .strong()
                .color(ui.visuals().strong_text_color()),
        )
        .wrap(),
    );
    let rest: String = lines.collect::<Vec<_>>().join("\n");
    if !rest.trim().is_empty() {
        ui.add_space(6.0);
        ui.add(egui::Label::new(rest.trim_start_matches('\n')).wrap());
    }
    ui.add_space(10.0);
    let weak = ui.visuals().weak_text_color();
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        if ui
            .link(RichText::new(short(&d.hash)).monospace())
            .on_hover_text(tr!("log.copy_revision"))
            .clicked()
        {
            out.push(UiAct::Copy(d.hash.clone()));
        }
        ui.label(
            RichText::new(format!(
                " {} <{}> {}",
                d.author,
                d.email,
                tr!("log.on_date", when = format_time(d.time))
            ))
            .color(weak),
        );
    });
    if d.ctime != d.time || !d.committer.starts_with(&d.author) {
        ui.label(
            RichText::new(tr!(
                "log.committed",
                who = d.committer,
                when = format_time(d.ctime)
            ))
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
            .color(weak),
        );
    }
}

/// The menu of a file changed by a commit, in OpenGit's order (IntelliJ's changes browser):
/// Show Diff, Compare with Local, Compare Before with Local | Jump to Source | Revert
/// Selected Changes, Get from Revision | Show History; then Annotate, Copy Path, web.
fn commit_file_menu(
    ui: &mut Ui,
    tab: &RepoTab,
    d: &crate::git::CommitDetail,
    i: usize,
    web_host: Option<&str>,
    open_diff: &mut bool,
    out: &mut Vec<UiAct>,
) {
    let c = &d.files[i];
    let full = tab.root.join(&c.path);
    let idle = tab.busy.is_none();
    ctxmenu::begin(ui);
    if ctxmenu::item(ui, None, &tr!("menu.show_diff"), "Ctrl+D", true).clicked() {
        *open_diff = true;
        ui.close();
    }
    if ctxmenu::item(ui, None, &tr!("menu.compare_local"), "", c.status != 'D').clicked() {
        out.push(UiAct::Compare {
            from: d.hash.clone(),
            to: None,
            path: Some(c.path.clone()),
        });
        ui.close();
    }
    let has_before = c.status != 'A' && !d.parents.is_empty();
    if ctxmenu::item(ui, None, &tr!("menu.compare_before_local"), "", has_before).clicked() {
        out.push(UiAct::Compare {
            from: format!("{}^", d.hash),
            to: None,
            path: Some(c.orig.clone().unwrap_or_else(|| c.path.clone())),
        });
        ui.close();
    }
    ctxmenu::separator(ui);
    if ctxmenu::item(
        ui,
        Some(Icon::Open),
        &tr!("menu.jump_to_source"),
        "F4",
        full.exists(),
    )
    .clicked()
    {
        out.push(UiAct::Open(full.clone()));
        ui.close();
    }
    ctxmenu::separator(ui);
    if ctxmenu::item(ui, None, &tr!("menu.revert_changes"), "", idle).clicked() {
        let mut paths = vec![c.path.clone()];
        paths.extend(c.orig.clone());
        out.push(UiAct::Git(GitAct::RevertChanges {
            hash: d.hash.clone(),
            paths,
        }));
        ui.close();
    }
    let now = (c.status != 'D').then(|| d.hash.clone());
    get_file_items(ui, tab, &c.path, now, None, out);
    ctxmenu::separator(ui);
    if ctxmenu::item(ui, None, &tr!("menu.show_history"), "", true).clicked() {
        out.push(UiAct::FileHistory(Some(c.path.clone())));
        ui.close();
    }
    if ctxmenu::item(ui, None, &tr!("menu.blame_at"), "", c.status != 'D').clicked() {
        out.push(UiAct::Blame {
            rev: Some(d.hash.clone()),
            path: c.path.clone(),
        });
        ui.close();
    }
    ctxmenu::separator(ui);
    if ctxmenu::item(ui, Some(Icon::Copy), &tr!("menu.copy_path"), "", true).clicked() {
        out.push(UiAct::Copy(c.path.clone()));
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
}

// ---------------------------------------------------------------------------------------------
// Compare

fn compare_view(ui: &mut Ui, tab: &mut RepoTab, out: &mut Vec<UiAct>) {
    let Some(c) = &tab.compare else { return };
    let title = c.title();
    let mut close = false;
    header(ui, &title, |ui| {
        if ui
            .add(w11ui::button::standard(tr!("blame.close")))
            .clicked()
        {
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
        .frame(egui::Frame::new().inner_margin(w11ui::tokens::margin_sidebar()))
        .show(ui, |ui| {
            let ui = &mut w11ui::chrome::contained(ui); // chỉ người dùng đổi cỡ panel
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
                diff_pane(ui, tab, &[], None);
            }
        });
}

// ---------------------------------------------------------------------------------------------
// Console

fn console_view(ui: &mut Ui, tab: &mut RepoTab) {
    header(ui, &tr!("console.title"), |ui| {
        if ui
            .add(w11ui::button::standard(tr!("console.clear")))
            .clicked()
        {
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
                    w11ui::tokens::colors(ui.visuals()).success
                } else {
                    w11ui::tokens::colors(ui.visuals()).danger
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
