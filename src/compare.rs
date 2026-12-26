//! Comparing two revisions, or one with the working tree: the commits each side has that the
//! other has not, and the files that differ, with the diff of the one picked.

use std::path::Path;

use egui::{RichText, Ui};

use crate::git::{self, Change};

pub struct Compare {
    pub from: String,
    /// `None` = the working tree.
    pub to: Option<String>,
    /// Commits only in `to` and only in `from` (empty for the working tree).
    pub only_to: Vec<(String, String)>,
    pub only_from: Vec<(String, String)>,
    pub files: Vec<Change>,
    pub sel: Option<usize>,
    /// Only this file (comparing a file at a commit with the local one).
    pub path: Option<String>,
}

/// Off the UI thread.
pub fn load(
    root: &Path,
    from: &str,
    to: Option<&str>,
    path: Option<&str>,
) -> Result<Compare, String> {
    // two commits read best from the older to the newer
    if let Some(t) = to
        && git::run(root, &["merge-base", "--is-ancestor", t, from], None).ok
    {
        return load(root, t, Some(from), path);
    }
    let mut args = vec!["diff", "--name-status", "-z", "-M", from];
    if let Some(t) = to {
        args.push(t);
    }
    args.push("--");
    args.extend(path);
    let files = git::parse_name_status(&git::git(root, &args)?);
    let commits = |range: String| -> Vec<(String, String)> {
        git::git(root, &["log", "--format=%H\u{1f}%s", "-n500", &range])
            .unwrap_or_default()
            .lines()
            .filter_map(|l| {
                l.split_once('\u{1f}')
                    .map(|(h, s)| (h.to_owned(), s.to_owned()))
            })
            .collect()
    };
    let (only_to, only_from) = match to {
        Some(t) => (
            commits(format!("{from}..{t}")),
            commits(format!("{t}..{from}")),
        ),
        None => (vec![], vec![]),
    };
    Ok(Compare {
        from: from.to_owned(),
        to: to.map(str::to_owned),
        only_to,
        only_from,
        files,
        sel: None,
        path: path.map(str::to_owned),
    })
}

/// A short name for a revision: branch names stay, hashes are cut.
pub fn name(rev: &str) -> String {
    if rev.len() == 40 && rev.bytes().all(|b| b.is_ascii_hexdigit()) {
        rev[..8].to_owned()
    } else {
        rev.to_owned()
    }
}

pub enum CompareOut {
    Nothing,
    /// Show the diff of this file.
    File(usize),
    /// Show this commit in History.
    Commit(String),
}

impl Compare {
    pub fn title(&self) -> String {
        match &self.to {
            None if self.path.is_some() => tr!(
                "compare.title_file",
                path = self.path.as_deref().unwrap_or_default(),
                from = name(&self.from)
            ),
            Some(t) => tr!("compare.title", from = name(&self.from), to = name(t)),
            None => tr!("compare.title_worktree", from = name(&self.from)),
        }
    }

    /// The list on the left: commits of each side, then the files.
    pub fn list(
        &mut self,
        ui: &mut Ui,
        file_row: impl Fn(&mut Ui, &Change, bool) -> egui::Response,
    ) -> CompareOut {
        let mut out = CompareOut::Nothing;
        let weak = ui.visuals().weak_text_color();
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                if let Some(t) = &self.to {
                    for (title, list) in [
                        (
                            tr!("compare.only_in", name = name(t), n = self.only_to.len()),
                            &self.only_to,
                        ),
                        (
                            tr!(
                                "compare.only_in",
                                name = name(&self.from),
                                n = self.only_from.len()
                            ),
                            &self.only_from,
                        ),
                    ] {
                        ui.label(RichText::new(title).small().strong().color(weak));
                        if list.is_empty() {
                            ui.label(RichText::new(tr!("compare.none")).small().color(weak));
                        }
                        for (h, s) in list.iter().take(200) {
                            let r = ui
                                .horizontal(|ui| {
                                    ui.label(
                                        RichText::new(&h[..8])
                                            .monospace()
                                            .color(w11ui::style::accent(ui.visuals())),
                                    );
                                    ui.add(
                                        egui::Label::new(s).truncate().sense(egui::Sense::click()),
                                    )
                                })
                                .inner;
                            if r.on_hover_text(tr!("compare.open_commit")).clicked() {
                                out = CompareOut::Commit(h.clone());
                            }
                        }
                        ui.add_space(8.0);
                    }
                }
                ui.label(
                    RichText::new(tr!("compare.files", n = self.files.len()))
                        .small()
                        .strong()
                        .color(weak),
                );
                if self.files.is_empty() {
                    ui.label(RichText::new(tr!("compare.same")).small().color(weak));
                }
                for (i, c) in self.files.iter().enumerate() {
                    if file_row(ui, c, self.sel == Some(i)).clicked() {
                        out = CompareOut::File(i);
                    }
                }
            });
        out
    }
}
