//! Unified diffs: parsing, building single-hunk patches (stage / unstage / discard a hunk),
//! and a fast viewer (only the visible rows are laid out).

use egui::{Color32, Rect, Sense, Ui, pos2, vec2};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineKind {
    /// `diff --git …`: shown as the file name
    File,
    /// `index`, `---`, `+++` (hidden), mode lines, rename lines…
    Meta,
    /// `@@ -a,b +c,d @@`
    Hunk,
    Context,
    Add,
    Del,
    /// `\ No newline at end of file`
    NoNewline,
}

#[derive(Clone, Debug)]
pub struct Line {
    pub kind: LineKind,
    pub text: String,
    pub old: Option<u32>,
    pub new: Option<u32>,
    /// Index of the hunk this line belongs to.
    pub hunk: Option<usize>,
    /// Width of the +/- prefix: 1, or 2 in a combined diff (`diff --cc`, conflicts).
    pub sign: usize,
}

#[derive(Clone, Debug, Default)]
pub struct Diff {
    pub lines: Vec<Line>,
    /// Line ranges of each file header (`diff --git` … up to the first `@@`).
    headers: Vec<std::ops::Range<usize>>,
    /// For each hunk: its line range and the index of its file header.
    hunks: Vec<(std::ops::Range<usize>, usize)>,
    pub binary: bool,
    /// Lines to show (the `index`, `---` and `+++` lines are hidden).
    pub shown: Vec<usize>,
    /// Longest line, in characters (for the horizontal scroll width).
    pub widest: usize,
}

impl Diff {
    pub fn parse(text: &str) -> Diff {
        let mut d = Diff::default();
        let (mut old, mut new) = (0u32, 0u32);
        let mut in_hunk = false;
        let mut sign = 1;
        for raw in text.lines() {
            if raw.starts_with("diff ") {
                sign = if raw.starts_with("diff --cc ") || raw.starts_with("diff --combined ") {
                    2
                } else {
                    1
                };
            }
            let i = d.lines.len();
            let (kind, o, n) = if raw.starts_with("diff ") {
                if in_hunk {
                    close_hunk(&mut d, i);
                }
                in_hunk = false;
                d.headers.push(i..i + 1);
                (LineKind::File, None, None)
            } else if raw.starts_with("@@") {
                if in_hunk {
                    close_hunk(&mut d, i);
                } else if let Some(h) = d.headers.last_mut() {
                    h.end = i;
                }
                in_hunk = true;
                let (a, b) = hunk_starts(raw);
                old = a;
                new = b;
                d.hunks.push((i..i + 1, d.headers.len().saturating_sub(1)));
                (LineKind::Hunk, None, None)
            } else if in_hunk && sign == 2 && !raw.starts_with('\\') {
                let p: String = raw.chars().take(2).collect();
                if p.contains('+') {
                    new += 1;
                    (LineKind::Add, None, Some(new - 1))
                } else if p.contains('-') {
                    (LineKind::Del, None, None)
                } else {
                    new += 1;
                    (LineKind::Context, None, Some(new - 1))
                }
            } else if in_hunk && raw.starts_with('+') {
                new += 1;
                (LineKind::Add, None, Some(new - 1))
            } else if in_hunk && raw.starts_with('-') {
                old += 1;
                (LineKind::Del, Some(old - 1), None)
            } else if in_hunk && raw.starts_with(' ') {
                old += 1;
                new += 1;
                (LineKind::Context, Some(old - 1), Some(new - 1))
            } else if in_hunk && raw.starts_with('\\') {
                (LineKind::NoNewline, None, None)
            } else if in_hunk && raw.is_empty() {
                // some tools strip the space of empty context lines
                old += 1;
                new += 1;
                (LineKind::Context, Some(old - 1), Some(new - 1))
            } else {
                if raw.starts_with("Binary files ") || raw.starts_with("GIT binary patch") {
                    d.binary = true;
                }
                (LineKind::Meta, None, None)
            };
            let hunk = if in_hunk {
                Some(d.hunks.len() - 1)
            } else {
                None
            };
            let text = match kind {
                LineKind::File => match raw
                    .strip_prefix("diff --cc ")
                    .or_else(|| raw.strip_prefix("diff --combined "))
                {
                    Some(p) => p.to_owned(),
                    None => raw
                        .rsplit_once(" b/")
                        .map(|(_, p)| p.to_owned())
                        .unwrap_or_else(|| raw.to_owned()),
                },
                _ => raw.replace('\t', "    "),
            };
            let hidden = kind == LineKind::Meta
                && (raw.starts_with("index ")
                    || raw.starts_with("--- ")
                    || raw.starts_with("+++ "));
            if !hidden {
                d.shown.push(i);
                d.widest = d.widest.max(text.chars().count());
            }
            d.lines.push(Line {
                kind,
                text,
                old: o,
                new: n,
                hunk,
                sign,
            });
            if !in_hunk && let Some(h) = d.headers.last_mut() {
                h.end = i + 1;
            }
        }
        if in_hunk {
            let n = d.lines.len();
            close_hunk(&mut d, n);
        }
        d
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    pub fn hunk_count(&self) -> usize {
        self.hunks.len()
    }

    /// A patch with only hunk `h` (plus its file header), for `git apply`.
    pub fn hunk_patch(&self, raw: &str, h: usize) -> Option<String> {
        let (range, file) = self.hunks.get(h)?.clone();
        let header = self.headers.get(file)?.clone();
        let raw_lines: Vec<&str> = raw.lines().collect();
        let mut s = String::new();
        for l in &raw_lines[header] {
            s.push_str(l);
            s.push('\n');
        }
        for l in raw_lines.get(range)? {
            s.push_str(l);
            s.push('\n');
        }
        Some(s)
    }
}

fn close_hunk(d: &mut Diff, end: usize) {
    if let Some((r, _)) = d.hunks.last_mut() {
        r.end = end;
    }
}

/// `@@ -12,7 +12,8 @@` → (12, 12)
fn hunk_starts(h: &str) -> (u32, u32) {
    let mut old = 0;
    let mut new = 0;
    for part in h.split(' ') {
        if let Some(p) = part.strip_prefix('-') {
            old = p
                .split(',')
                .next()
                .and_then(|n| n.parse().ok())
                .unwrap_or(0);
        } else if let Some(p) = part.strip_prefix('+') {
            new = p
                .split(',')
                .next()
                .and_then(|n| n.parse().ok())
                .unwrap_or(0);
        }
    }
    (old, new)
}

/// What the hunk buttons in the viewer do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HunkAction {
    Stage,
    Unstage,
    Discard,
}

pub struct Colors {
    add_bg: Color32,
    del_bg: Color32,
    hunk_bg: Color32,
    meta: Color32,
    add_fg: Color32,
    del_fg: Color32,
}

pub fn colors(dark: bool) -> Colors {
    if dark {
        Colors {
            add_bg: Color32::from_rgba_unmultiplied(46, 160, 67, 46),
            del_bg: Color32::from_rgba_unmultiplied(248, 81, 73, 46),
            hunk_bg: Color32::from_rgba_unmultiplied(56, 139, 253, 30),
            meta: Color32::from_gray(150),
            add_fg: Color32::from_rgb(0x56, 0xd3, 0x64),
            del_fg: Color32::from_rgb(0xf8, 0x71, 0x6c),
        }
    } else {
        Colors {
            add_bg: Color32::from_rgb(0xe6, 0xff, 0xec),
            del_bg: Color32::from_rgb(0xff, 0xeb, 0xe9),
            hunk_bg: Color32::from_rgb(0xdd, 0xf4, 0xff),
            meta: Color32::from_gray(110),
            add_fg: Color32::from_rgb(0x1a, 0x7f, 0x37),
            del_fg: Color32::from_rgb(0xcf, 0x22, 0x2e),
        }
    }
}

/// Draw the diff. `actions` = buttons shown on each hunk header. Returns a clicked hunk action.
pub fn view(
    ui: &mut Ui,
    id: String,
    d: &Diff,
    actions: &[(HunkAction, &str)],
) -> Option<(usize, HunkAction)> {
    let font = egui::TextStyle::Monospace.resolve(ui.style());
    let row_h = ui.ctx().fonts_mut(|f| f.row_height(&font)) + 3.0;
    let char_w = ui.ctx().fonts_mut(|f| f.glyph_width(&font, '0'));
    let max_no = d
        .lines
        .iter()
        .filter_map(|l| l.old.max(l.new))
        .max()
        .unwrap_or(0);
    let digits = max_no.max(1).to_string().len().max(3) as f32;
    let gutter = (digits * char_w + 10.0) * 2.0;
    let c = colors(ui.visuals().dark_mode);
    let text_col = ui.visuals().text_color();
    let weak = ui.visuals().weak_text_color();
    let content_w = gutter + 16.0 + d.widest as f32 * char_w + 40.0;
    let mut clicked = None;
    egui::ScrollArea::both()
        .id_salt(id)
        .auto_shrink([false, false])
        .show_rows(ui, row_h, d.shown.len(), |ui, range| {
            let w = content_w.max(ui.available_width());
            for i in range.map(|r| d.shown[r]) {
                let l = &d.lines[i];
                let (rect, _) = ui.allocate_exact_size(vec2(w, row_h), Sense::hover());
                let p = ui.painter();
                let (bg, fg) = match l.kind {
                    LineKind::Add => (Some(c.add_bg), text_col),
                    LineKind::Del => (Some(c.del_bg), text_col),
                    LineKind::Hunk => (Some(c.hunk_bg), weak),
                    LineKind::Meta => (None, c.meta),
                    LineKind::File => (
                        Some(ui.visuals().faint_bg_color),
                        ui.visuals().strong_text_color(),
                    ),
                    LineKind::NoNewline => (None, weak),
                    LineKind::Context => (None, text_col),
                };
                if let Some(bg) = bg {
                    p.rect_filled(rect, 0.0, bg);
                }
                let y = rect.center().y;
                let no = |n: Option<u32>| n.map(|n| n.to_string()).unwrap_or_default();
                let half = gutter / 2.0;
                p.text(
                    pos2(rect.min.x + half - 6.0, y),
                    egui::Align2::RIGHT_CENTER,
                    no(l.old),
                    font.clone(),
                    weak,
                );
                p.text(
                    pos2(rect.min.x + gutter - 6.0, y),
                    egui::Align2::RIGHT_CENTER,
                    no(l.new),
                    font.clone(),
                    weak,
                );
                let sign_col = match l.kind {
                    LineKind::Add => c.add_fg,
                    LineKind::Del => c.del_fg,
                    _ => fg,
                };
                let x = rect.min.x + gutter + 6.0;
                if matches!(l.kind, LineKind::Add | LineKind::Del | LineKind::Context)
                    && !l.text.is_empty()
                {
                    let cut = l
                        .text
                        .char_indices()
                        .nth(l.sign)
                        .map_or(l.text.len(), |(b, _)| b);
                    let (sign, rest) = l.text.split_at(cut);
                    p.text(
                        pos2(x, y),
                        egui::Align2::LEFT_CENTER,
                        sign,
                        font.clone(),
                        sign_col,
                    );
                    p.text(
                        pos2(x + char_w * (l.sign as f32 + 0.5), y),
                        egui::Align2::LEFT_CENTER,
                        rest,
                        font.clone(),
                        fg,
                    );
                } else {
                    p.text(
                        pos2(x, y),
                        egui::Align2::LEFT_CENTER,
                        &l.text,
                        font.clone(),
                        fg,
                    );
                }
                // hunk buttons, at the right edge of what is visible
                if l.kind == LineKind::Hunk && !actions.is_empty() {
                    let h = l.hunk.unwrap_or(0);
                    let vis = ui.clip_rect();
                    let mut bx = vis.max.x - 8.0;
                    for (a, label) in actions.iter().rev() {
                        let g = ui.painter().layout_no_wrap(
                            label.to_string(),
                            egui::TextStyle::Small.resolve(ui.style()),
                            text_col,
                        );
                        let br = Rect::from_min_max(
                            pos2(bx - g.size().x - 14.0, rect.min.y + 1.0),
                            pos2(bx, rect.max.y - 1.0),
                        );
                        let r = ui.interact(
                            br,
                            ui.scope_id().with(("hunk", i, *a as u8)),
                            Sense::click(),
                        );
                        let fill = if r.hovered() {
                            ui.visuals().widgets.hovered.weak_bg_fill
                        } else {
                            ui.visuals().widgets.inactive.weak_bg_fill
                        };
                        ui.painter().rect_filled(br, 4.0, fill);
                        ui.painter().galley(
                            pos2(br.min.x + 7.0, br.center().y - g.size().y / 2.0),
                            g,
                            text_col,
                        );
                        if r.clicked() {
                            clicked = Some((h, *a));
                        }
                        bx = br.min.x - 6.0;
                    }
                }
            }
        });
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;

    const D: &str = "diff --git a/f b/f\nindex 1..2 100644\n--- a/f\n+++ b/f\n@@ -1,2 +1,2 @@\n a\n-b\n+c\n@@ -10,1 +10,2 @@\n x\n+y\n";

    #[test]
    fn parse_and_hunks() {
        let d = Diff::parse(D);
        assert_eq!(d.hunk_count(), 2);
        assert_eq!(d.lines[6].old, Some(2));
        assert_eq!(d.lines[7].new, Some(2));
        let p = d.hunk_patch(D, 1).unwrap();
        assert_eq!(
            p,
            "diff --git a/f b/f\nindex 1..2 100644\n--- a/f\n+++ b/f\n@@ -10,1 +10,2 @@\n x\n+y\n"
        );
        let p0 = d.hunk_patch(D, 0).unwrap();
        assert!(p0.ends_with("@@ -1,2 +1,2 @@\n a\n-b\n+c\n"));
    }
}
