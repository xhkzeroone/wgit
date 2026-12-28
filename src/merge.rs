//! Three-column merge of one conflicted file: Yours | Result | Theirs.
//!
//! The result starts from `git merge-file --diff3` of the three index stages: changes that do
//! not conflict are already merged, each conflict is a block to settle with the buttons (take
//! yours, theirs, both or the base) or by editing the result. Rows of the three columns line up
//! block by block.

use std::collections::HashSet;
use std::path::Path;

use egui::{Align, Color32, Layout, RichText, Ui};

use crate::git;

/// One stretch of the file.
#[derive(Clone, Debug, PartialEq)]
pub enum Seg {
    /// The same in the result whatever is chosen.
    Same(String),
    Conflict {
        yours: String,
        base: Option<String>,
        theirs: String,
        /// What the result holds here once chosen or edited; `None` = not settled yet.
        result: Option<String>,
    },
}

pub struct Merge {
    pub path: String,
    pub yours_title: String,
    pub theirs_title: String,
    pub segs: Vec<Seg>,
    /// Long unchanged stretches the user opened.
    open: HashSet<usize>,
    /// Conflict to bring into view on the next frame.
    scroll_to: Option<usize>,
}

/// What the user asked for this frame.
pub enum MergeOut {
    Nothing,
    /// Write this text to the file and mark it resolved.
    Apply(String),
    Close,
}

#[derive(Clone, Copy)]
pub enum Pick {
    Yours,
    Theirs,
    Both,
    Base,
}

const START: &str = "<<<<<<<";
const BASE: &str = "|||||||";
const SEP: &str = "=======";
const END: &str = ">>>>>>>";

fn is_marker(line: &str, m: &str) -> bool {
    line.strip_prefix(m)
        .is_some_and(|r| r.is_empty() || r.starts_with([' ', '\r', '\n']))
}

/// Splits diff3 output into unchanged stretches and conflict blocks.
pub fn parse(text: &str) -> Vec<Seg> {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut segs = vec![];
    let mut same = String::new();
    let mut i = 0;
    while i < lines.len() {
        if !is_marker(lines[i], START) {
            same.push_str(lines[i]);
            i += 1;
            continue;
        }
        // find the block's other markers
        let (mut base_at, mut sep_at, mut end_at) = (None, None, None);
        for (j, l) in lines.iter().enumerate().skip(i + 1) {
            if is_marker(l, START) {
                break;
            }
            if sep_at.is_none() && base_at.is_none() && is_marker(l, BASE) {
                base_at = Some(j);
            } else if sep_at.is_none() && is_marker(l, SEP) {
                sep_at = Some(j);
            } else if sep_at.is_some() && is_marker(l, END) {
                end_at = Some(j);
                break;
            }
        }
        let (Some(sep), Some(end)) = (sep_at, end_at) else {
            same.push_str(lines[i]);
            i += 1;
            continue;
        };
        let join = |a: usize, b: usize| lines[a..b].concat();
        if !same.is_empty() {
            segs.push(Seg::Same(std::mem::take(&mut same)));
        }
        segs.push(Seg::Conflict {
            yours: join(i + 1, base_at.unwrap_or(sep)),
            base: base_at.map(|b| join(b + 1, sep)),
            theirs: join(sep + 1, end),
            result: None,
        });
        i = end + 1;
    }
    if !same.is_empty() {
        segs.push(Seg::Same(same));
    }
    segs
}

fn pick_text(yours: &str, base: Option<&str>, theirs: &str, p: Pick) -> String {
    match p {
        Pick::Yours => yours.to_owned(),
        Pick::Theirs => theirs.to_owned(),
        Pick::Base => base.unwrap_or("").to_owned(),
        Pick::Both if !yours.is_empty() && !yours.ends_with('\n') => format!("{yours}\n{theirs}"),
        Pick::Both => format!("{yours}{theirs}"),
    }
}

/// Reads the three stages of `path` and merges them. Runs off the UI thread.
pub fn load(root: &Path, path: &str, rebase: bool) -> Result<Merge, String> {
    let stage = |n: u8| git::git(root, &["show", &format!(":{n}:{path}")]).ok();
    let (ours, theirs) = (stage(2), stage(3));
    let (Some(ours), Some(theirs)) = (ours, theirs) else {
        return Err(tr!("merge.deleted"));
    };
    let base = stage(1).unwrap_or_default();
    // During a rebase git's "ours" is the branch being rebased onto; the user's commit is
    // "theirs". Show the user's work on the left as "yours", as IntelliJ does.
    let (yours, other) = if rebase {
        (theirs, ours)
    } else {
        (ours, theirs)
    };
    let dir = std::env::temp_dir().join(format!("wgit-merge-{}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let write = |name: &str, text: &str| -> Result<String, String> {
        let p = dir.join(name);
        std::fs::write(&p, text).map_err(|e| e.to_string())?;
        Ok(p.to_string_lossy().into_owned())
    };
    let (y, b, t) = (
        write("yours", &yours)?,
        write("base", &base)?,
        write("theirs", &other)?,
    );
    let args = [
        "merge-file",
        "-p",
        "--diff3",
        "-L",
        "yours",
        "-L",
        "base",
        "-L",
        "theirs",
        &y,
        &b,
        &t,
    ];
    let out = git::run(root, &args, None);
    let _ = std::fs::remove_dir_all(&dir);
    // the exit status is the number of conflicts: a failure only says something on stderr
    if !out.ok && !out.stderr.trim().is_empty() {
        return Err(git::error_text(&out));
    }
    let merged = out.stdout;
    let (yt, tt) = if rebase {
        (tr!("merge.yours_rebase"), tr!("merge.theirs_rebase"))
    } else {
        (tr!("merge.yours"), tr!("merge.theirs"))
    };
    Ok(Merge {
        path: path.to_owned(),
        yours_title: yt,
        theirs_title: tt,
        segs: parse(&merged),
        open: HashSet::new(),
        scroll_to: None,
    })
}

impl Merge {
    pub fn left(&self) -> usize {
        self.segs
            .iter()
            .filter(|s| matches!(s, Seg::Conflict { result: None, .. }))
            .count()
    }

    pub fn conflicts(&self) -> usize {
        self.segs
            .iter()
            .filter(|s| matches!(s, Seg::Conflict { .. }))
            .count()
    }

    /// The whole result, once every conflict is settled.
    pub fn text(&self) -> Option<String> {
        let mut s = String::new();
        for seg in &self.segs {
            match seg {
                Seg::Same(t) => s.push_str(t),
                Seg::Conflict {
                    result: Some(r), ..
                } => s.push_str(r),
                Seg::Conflict { result: None, .. } => return None,
            }
        }
        Some(s)
    }

    pub fn settle_all(&mut self, p: Pick) {
        for seg in &mut self.segs {
            if let Seg::Conflict {
                yours,
                base,
                theirs,
                result: r @ None,
            } = seg
            {
                *r = Some(pick_text(yours, base.as_deref(), theirs, p));
            }
        }
    }

    /// Brings the next (or previous) unsettled conflict into view.
    fn go(&mut self, forward: bool) {
        let open: Vec<usize> = self
            .segs
            .iter()
            .enumerate()
            .filter(|(_, s)| matches!(s, Seg::Conflict { result: None, .. }))
            .map(|(i, _)| i)
            .collect();
        let at = self.scroll_to.unwrap_or(usize::MAX);
        let next = if forward {
            open.iter()
                .find(|&&i| at == usize::MAX || i > at)
                .or(open.first())
        } else {
            open.iter()
                .rev()
                .find(|&&i| at != usize::MAX && i < at)
                .or(open.last())
        };
        self.scroll_to = next.copied();
    }

    pub fn ui(&mut self, ui: &mut Ui) -> MergeOut {
        let mut out = MergeOut::Nothing;
        let left = self.left();
        // top: what is left, navigation and bulk choices
        ui.add_space(6.0);
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), 30.0),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.add_space(10.0);
                ui.label(RichText::new(&self.path).strong());
                let note = if left == 0 {
                    tr!("merge.all_settled")
                } else {
                    tr!("merge.left", n = left, total = self.conflicts())
                };
                ui.label(
                    RichText::new(note)
                        .small()
                        .color(ui.visuals().weak_text_color()),
                );
                ui.add_enabled_ui(left > 0, |ui| {
                    if ui
                        .small_button("▲")
                        .on_hover_text(tr!("merge.prev"))
                        .clicked()
                    {
                        self.go(false);
                    }
                    if ui
                        .small_button("▼")
                        .on_hover_text(tr!("merge.next"))
                        .clicked()
                    {
                        self.go(true);
                    }
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_space(12.0);
                    let apply = w11ui::button::primary_if(left == 0, tr!("merge.apply"));
                    if ui
                        .add_enabled(left == 0, apply)
                        .on_disabled_hover_text(tr!("merge.apply_disabled"))
                        .clicked()
                        && let Some(t) = self.text()
                    {
                        out = MergeOut::Apply(t);
                    }
                    if ui
                        .add(w11ui::button::standard(tr!("merge.cancel")).dialog())
                        .clicked()
                    {
                        out = MergeOut::Close;
                    }
                });
            },
        );
        ui.add_space(2.0);
        // column titles, with "take this side for all" under each side
        let titles = [
            self.yours_title.clone(),
            tr!("merge.result"),
            self.theirs_title.clone(),
        ];
        let mut all = None;
        ui.columns(3, |c| {
            for (k, t) in titles.iter().enumerate() {
                let ui = &mut c[k];
                ui.horizontal(|ui| {
                    ui.add_space(10.0);
                    ui.label(
                        RichText::new(t)
                            .small()
                            .strong()
                            .color(ui.visuals().weak_text_color()),
                    );
                });
                let (label, pick, layout) = match k {
                    0 => (
                        tr!("merge.take_all") + " »",
                        Pick::Yours,
                        Layout::right_to_left(Align::Center),
                    ),
                    2 => (
                        "« ".to_owned() + &tr!("merge.take_all"),
                        Pick::Theirs,
                        Layout::left_to_right(Align::Center),
                    ),
                    _ => continue,
                };
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), w11ui::tokens::CONTROL_H_COMPACT),
                    layout,
                    |ui| {
                        ui.add_space(4.0);
                        if ui
                            .add_enabled(left > 0, w11ui::button::standard(label).compact())
                            .clicked()
                        {
                            all = Some(pick);
                        }
                    },
                );
            }
        });
        if let Some(p) = all {
            self.settle_all(p);
        }
        ui.separator();
        self.rows(ui);
        out
    }

    fn rows(&mut self, ui: &mut Ui) {
        let dark = ui.visuals().dark_mode;
        let tint = |c: Color32| {
            if dark {
                c.gamma_multiply(0.22)
            } else {
                c.gamma_multiply(0.16)
            }
        };
        let blue = tint(Color32::from_rgb(0x4C, 0x9A, 0xFF));
        let green = tint(Color32::from_rgb(0x4C, 0xC2, 0x6A));
        let red = tint(Color32::from_rgb(0xE8, 0x50, 0x50));
        let done = tint(Color32::from_rgb(0xB0, 0xB0, 0xB0));
        let mono = egui::TextStyle::Monospace.resolve(ui.style());
        let row_h = ui.fonts_mut(|f| f.row_height(&mono));
        let weak = ui.visuals().weak_text_color();
        let text = ui.visuals().text_color();
        let scroll_to = self.scroll_to;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let n = self.segs.len();
                for i in 0..n {
                    let open = self.open.contains(&i);
                    match &mut self.segs[i] {
                        Seg::Same(text) => {
                            let lines = text.lines().count();
                            let shown: String = if lines > 8 && !open {
                                let v: Vec<&str> = text.lines().collect();
                                format!("{}\n\n{}", v[..3].join("\n"), v[lines - 3..].join("\n"))
                            } else {
                                text.trim_end_matches('\n').to_owned()
                            };
                            let rows = shown.lines().count().max(1);
                            ui.columns(3, |c| {
                                for col in c.iter_mut() {
                                    code_block(
                                        col,
                                        &shown,
                                        rows,
                                        row_h,
                                        Color32::TRANSPARENT,
                                        weak,
                                    );
                                }
                            });
                            if lines > 8 {
                                let label = if open {
                                    tr!("merge.fold")
                                } else {
                                    tr!("merge.unfold", n = lines - 6)
                                };
                                ui.vertical_centered(|ui| {
                                    if ui.small_button(label).clicked() {
                                        if open {
                                            self.open.remove(&i);
                                        } else {
                                            self.open.insert(i);
                                        }
                                    }
                                });
                            }
                        }
                        Seg::Conflict {
                            yours,
                            base,
                            theirs,
                            result,
                        } => {
                            let y = yours.trim_end_matches('\n');
                            let t = theirs.trim_end_matches('\n');
                            let r_lines = result.as_ref().map_or(1, |r| r.lines().count().max(1));
                            let rows = y.lines().count().max(t.lines().count()).max(r_lines).max(1);
                            let mut chose = None;
                            let resp = ui.columns(3, |c| {
                                // yours, with "take it" at the right
                                code_block(&mut c[0], y, rows, row_h, blue, text);
                                c[0].horizontal(|ui| {
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.add_space(4.0);
                                        if ui.small_button(tr!("merge.take") + " »").clicked() {
                                            chose = Some(Pick::Yours);
                                        }
                                    });
                                });
                                // result
                                let rc = &mut c[1];
                                match result {
                                    Some(r) => {
                                        egui::Frame::new().fill(done).show(rc, |ui| {
                                            ui.add(
                                                egui::TextEdit::multiline(r)
                                                    .font(egui::TextStyle::Monospace)
                                                    .code_editor()
                                                    .frame(egui::Frame::NONE)
                                                    .desired_rows(rows)
                                                    .desired_width(f32::INFINITY)
                                                    .margin(egui::Margin {
                                                        left: 10,
                                                        right: 4,
                                                        top: 0,
                                                        bottom: 0,
                                                    }),
                                            );
                                        });
                                        rc.horizontal(|ui| {
                                            ui.add_space(6.0);
                                            if ui.small_button(tr!("merge.reset")).clicked() {
                                                *result = None;
                                            }
                                        });
                                    }
                                    None => {
                                        code_block(rc, "", rows, row_h, red, weak);
                                        rc.horizontal_wrapped(|ui| {
                                            ui.add_space(6.0);
                                            if ui.small_button(tr!("merge.both")).clicked() {
                                                chose = Some(Pick::Both);
                                            }
                                            if base.is_some()
                                                && ui.small_button(tr!("merge.base")).clicked()
                                            {
                                                chose = Some(Pick::Base);
                                            }
                                        });
                                    }
                                }
                                // theirs, with "take it" at the left
                                code_block(&mut c[2], t, rows, row_h, green, text);
                                c[2].horizontal(|ui| {
                                    ui.add_space(4.0);
                                    if ui
                                        .small_button("« ".to_owned() + &tr!("merge.take"))
                                        .clicked()
                                    {
                                        chose = Some(Pick::Theirs);
                                    }
                                });
                                c[1].min_rect()
                            });
                            if let Some(p) = chose {
                                *result = Some(pick_text(yours, base.as_deref(), theirs, p));
                            }
                            if scroll_to == Some(i) {
                                ui.scroll_to_rect(resp, Some(Align::Center));
                            }
                            ui.add_space(4.0);
                        }
                    }
                }
            });
    }
}

/// Monospace lines on a tinted band, `rows` lines tall whatever the text.
fn code_block(ui: &mut Ui, text: &str, rows: usize, row_h: f32, fill: Color32, color: Color32) {
    egui::Frame::new().fill(fill).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.set_min_height(rows as f32 * row_h);
        ui.horizontal(|ui| {
            ui.add_space(10.0);
            ui.add(egui::Label::new(RichText::new(text).monospace().color(color)).extend());
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_diff3_blocks() {
        let t = "a\n<<<<<<< yours\nB1\n||||||| base\nb\n=======\nB2\n>>>>>>> theirs\nc\n";
        let s = parse(t);
        assert_eq!(s.len(), 3);
        assert_eq!(s[0], Seg::Same("a\n".into()));
        assert_eq!(
            s[1],
            Seg::Conflict {
                yours: "B1\n".into(),
                base: Some("b\n".into()),
                theirs: "B2\n".into(),
                result: None
            }
        );
        assert_eq!(s[2], Seg::Same("c\n".into()));
        let mut m = Merge {
            path: "x".into(),
            yours_title: String::new(),
            theirs_title: String::new(),
            segs: s,
            open: HashSet::new(),
            scroll_to: None,
        };
        assert_eq!(m.text(), None);
        m.settle_all(Pick::Both);
        assert_eq!(m.text().as_deref(), Some("a\nB1\nB2\nc\n"));
    }
}
