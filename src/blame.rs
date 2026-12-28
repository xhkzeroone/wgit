//! Blame (annotate): who last changed each line of a file, and in which commit.

use std::collections::HashMap;
use std::path::Path;

use egui::{Align, Color32, Layout, RichText, Sense, Ui};

use crate::git;

pub struct Line {
    pub hash: String,
    pub text: String,
}

pub struct Info {
    pub author: String,
    pub time: i64,
    pub summary: String,
}

pub struct Blame {
    pub path: String,
    /// The revision blamed; `None` = the working tree.
    pub rev: Option<String>,
    pub lines: Vec<Line>,
    pub commits: HashMap<String, Info>,
    /// Oldest and newest commit time, for the age colour.
    span: (i64, i64),
}

/// What the user asked for this frame.
pub enum BlameOut {
    Nothing,
    /// Show this commit in History.
    Commit(String),
    Close,
}

const NOT_COMMITTED: &str = "0000000000000000000000000000000000000000";

/// Runs `git blame --porcelain` off the UI thread.
pub fn load(root: &Path, rev: Option<&str>, path: &str) -> Result<Blame, String> {
    let mut args = vec!["blame", "--porcelain"];
    if let Some(r) = rev {
        args.push(r);
    }
    args.extend(["--", path]);
    let out = git::git(root, &args)?;
    let (lines, commits) = parse(&out);
    let times = commits
        .iter()
        .filter(|(h, _)| h.as_str() != NOT_COMMITTED)
        .map(|(_, i)| i.time);
    let span = times.fold((i64::MAX, i64::MIN), |(a, b), t| (a.min(t), b.max(t)));
    Ok(Blame {
        path: path.to_owned(),
        rev: rev.map(str::to_owned),
        lines,
        commits,
        span,
    })
}

pub fn parse(out: &str) -> (Vec<Line>, HashMap<String, Info>) {
    let mut lines = vec![];
    let mut commits: HashMap<String, Info> = HashMap::new();
    let mut cur = String::new();
    for l in out.lines() {
        if let Some(text) = l.strip_prefix('\t') {
            lines.push(Line {
                hash: cur.clone(),
                text: text.to_owned(),
            });
            continue;
        }
        let first = l.split(' ').next().unwrap_or("");
        if first.len() == 40 && first.bytes().all(|b| b.is_ascii_hexdigit()) {
            cur = first.to_owned();
            commits.entry(cur.clone()).or_insert_with(|| Info {
                author: String::new(),
                time: 0,
                summary: String::new(),
            });
            continue;
        }
        let Some(info) = commits.get_mut(&cur) else {
            continue;
        };
        if let Some(v) = l.strip_prefix("author ") {
            info.author = v.to_owned();
        } else if let Some(v) = l.strip_prefix("author-time ") {
            info.time = v.parse().unwrap_or(0);
        } else if let Some(v) = l.strip_prefix("summary ") {
            info.summary = v.to_owned();
        }
    }
    (lines, commits)
}

impl Blame {
    pub fn ui(&mut self, ui: &mut Ui, format_time: impl Fn(i64) -> String) -> BlameOut {
        let mut out = BlameOut::Nothing;
        ui.add_space(6.0);
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), 30.0),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.add_space(10.0);
                ui.label(RichText::new(tr!("blame.title", path = self.path)).strong());
                let at = match &self.rev {
                    Some(r) => tr!("blame.at", rev = r.chars().take(8).collect::<String>()),
                    None => tr!("blame.working"),
                };
                ui.label(
                    RichText::new(at)
                        .small()
                        .color(ui.visuals().weak_text_color()),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_space(12.0);
                    if ui
                        .add(w11ui::button::standard(tr!("blame.close")))
                        .clicked()
                    {
                        out = BlameOut::Close;
                    }
                });
            },
        );
        ui.add_space(2.0);
        ui.separator();

        let mono = egui::TextStyle::Monospace.resolve(ui.style());
        let row_h = ui.fonts_mut(|f| f.row_height(&mono)) + 2.0;
        let digit_w = ui.fonts_mut(|f| f.glyph_width(&mono, '0'));
        let num_w = digit_w * (self.lines.len().max(1).ilog10() as f32 + 1.0) + 16.0;
        let ann_w = 300.0;
        let weak = ui.visuals().weak_text_color();
        let text_c = ui.visuals().text_color();
        let accent = w11ui::style::accent(ui.visuals());
        let small = egui::TextStyle::Small.resolve(ui.style());
        let hover_bg = w11ui::tokens::colors(ui.visuals()).subtle_hover;
        let (lo, hi) = self.span;
        egui::ScrollArea::both()
            .auto_shrink([false, false])
            .show_rows(ui, row_h, self.lines.len(), |ui, range| {
                for i in range {
                    let line = &self.lines[i];
                    let start = i == 0 || self.lines[i - 1].hash != line.hash;
                    let width = ui.available_width().max(ann_w + num_w + 400.0);
                    let (rect, _) =
                        ui.allocate_exact_size(egui::vec2(width, row_h), Sense::hover());
                    let p = ui.painter();
                    let ann = egui::Rect::from_min_size(rect.min, egui::vec2(ann_w, row_h));
                    let resp = ui.interact(ann, ui.scope_id().with(("blame", i)), Sense::click());
                    let committed = line.hash != NOT_COMMITTED;
                    let info = self.commits.get(&line.hash);
                    if resp.hovered() && committed {
                        p.rect_filled(ann, 0.0, hover_bg);
                    }
                    // age band: newest = accent, oldest = faint
                    let age = if committed && hi > lo {
                        info.map_or(0.0, |c| (c.time - lo) as f32 / (hi - lo) as f32)
                    } else if committed {
                        1.0
                    } else {
                        0.0
                    };
                    let band = if committed {
                        accent.gamma_multiply(0.15 + 0.85 * age)
                    } else {
                        Color32::TRANSPARENT
                    };
                    p.rect_filled(
                        egui::Rect::from_min_size(rect.min, egui::vec2(3.0, row_h)),
                        0.0,
                        band,
                    );
                    let mid = rect.center().y;
                    if start {
                        let (who, when, hash) = match (committed, info) {
                            (true, Some(c)) => (
                                c.author.clone(),
                                format_time(c.time),
                                line.hash[..8].to_owned(),
                            ),
                            _ => (tr!("blame.not_committed"), String::new(), String::new()),
                        };
                        p.text(
                            egui::pos2(rect.min.x + 10.0, mid),
                            egui::Align2::LEFT_CENTER,
                            &hash,
                            mono.clone(),
                            accent,
                        );
                        let who: String = who.chars().take(18).collect();
                        p.text(
                            egui::pos2(rect.min.x + 84.0, mid),
                            egui::Align2::LEFT_CENTER,
                            who,
                            small.clone(),
                            text_c,
                        );
                        p.text(
                            egui::pos2(ann.max.x - 8.0, mid),
                            egui::Align2::RIGHT_CENTER,
                            when,
                            small.clone(),
                            weak,
                        );
                    }
                    if committed && let Some(c) = info {
                        let tip = format!(
                            "{}\n{} · {}\n{}",
                            &line.hash[..10],
                            c.author,
                            format_time(c.time),
                            c.summary
                        );
                        if resp.clicked() {
                            out = BlameOut::Commit(line.hash.clone());
                        }
                        resp.on_hover_text(tip);
                    }
                    p.line_segment(
                        [
                            egui::pos2(ann.max.x, rect.min.y),
                            egui::pos2(ann.max.x, rect.max.y),
                        ],
                        egui::Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color),
                    );
                    p.text(
                        egui::pos2(ann.max.x + num_w - 6.0, mid),
                        egui::Align2::RIGHT_CENTER,
                        (i + 1).to_string(),
                        mono.clone(),
                        weak,
                    );
                    let code = line.text.replace('\t', "    ");
                    p.text(
                        egui::pos2(ann.max.x + num_w + 8.0, mid),
                        egui::Align2::LEFT_CENTER,
                        code,
                        mono.clone(),
                        text_c,
                    );
                }
            });
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_porcelain() {
        let h = "a".repeat(40);
        let out = format!(
            "{h} 1 1 2\nauthor Ann\nauthor-time 100\nsummary First\nfilename x\n\tone\n{h} 2 2\n\ttwo\n"
        );
        let (lines, commits) = parse(&out);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[1].text, "two");
        assert_eq!(commits[&h].author, "Ann");
        assert_eq!(commits[&h].summary, "First");
    }
}
