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
    add_word: Color32,
    del_word: Color32,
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
            add_word: Color32::from_rgba_unmultiplied(46, 160, 67, 110),
            del_word: Color32::from_rgba_unmultiplied(248, 81, 73, 110),
        }
    } else {
        Colors {
            add_bg: Color32::from_rgb(0xe6, 0xff, 0xec),
            del_bg: Color32::from_rgb(0xff, 0xeb, 0xe9),
            hunk_bg: Color32::from_rgb(0xdd, 0xf4, 0xff),
            meta: Color32::from_gray(110),
            add_fg: Color32::from_rgb(0x1a, 0x7f, 0x37),
            del_fg: Color32::from_rgb(0xcf, 0x22, 0x2e),
            add_word: Color32::from_rgb(0xab, 0xf2, 0xbc),
            del_word: Color32::from_rgb(0xff, 0xc1, 0xc0),
        }
    }
}

/// How diffs are shown; kept between runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opts {
    pub side: bool,
    pub ws: Ws,
}

/// Whitespace handling, as git diff options.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ws {
    Keep,
    /// Changes at line ends only.
    Trim,
    Ignore,
    /// Whitespace and empty lines.
    IgnoreBlank,
}

impl Ws {
    pub const ALL: [Ws; 4] = [Ws::Keep, Ws::Trim, Ws::Ignore, Ws::IgnoreBlank];

    pub fn label(self) -> String {
        match self {
            Ws::Keep => tr!("diff.ws_keep"),
            Ws::Trim => tr!("diff.ws_trim"),
            Ws::Ignore => tr!("diff.ws_ignore"),
            Ws::IgnoreBlank => tr!("diff.ws_blank"),
        }
    }

    fn flags(self) -> &'static [&'static str] {
        match self {
            Ws::Keep => &[],
            Ws::Trim => &["--ignore-space-at-eol"],
            Ws::Ignore => &["-w"],
            Ws::IgnoreBlank => &["-w", "--ignore-blank-lines"],
        }
    }

    fn key(self) -> &'static str {
        match self {
            Ws::Keep => "keep",
            Ws::Trim => "trim",
            Ws::Ignore => "ignore",
            Ws::IgnoreBlank => "blank",
        }
    }
}

static OPTS: std::sync::Mutex<Option<Opts>> = std::sync::Mutex::new(None);

fn opts_file() -> std::path::PathBuf {
    w11ui::xdg::config_home().join("wgit").join("diff.json")
}

pub fn opts() -> Opts {
    let mut g = OPTS.lock().unwrap_or_else(|e| e.into_inner());
    *g.get_or_insert_with(|| {
        let v: serde_json::Value = std::fs::read_to_string(opts_file())
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        let ws = Ws::ALL
            .into_iter()
            .find(|w| v["whitespace"].as_str() == Some(w.key()))
            .unwrap_or(Ws::Keep);
        Opts {
            side: v["side_by_side"].as_bool().unwrap_or(false),
            ws,
        }
    })
}

pub fn set_opts(o: Opts) {
    *OPTS.lock().unwrap_or_else(|e| e.into_inner()) = Some(o);
    let v = serde_json::json!({ "side_by_side": o.side, "whitespace": o.ws.key() });
    let p = opts_file();
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let _ = std::fs::write(p, v.to_string());
}

/// Extra `git diff` arguments for the whitespace option.
pub fn ws_flags() -> &'static [&'static str] {
    opts().ws.flags()
}

/// The bar above a diff: previous/next change, unified or side by side, whitespace.
/// Returns true when the whitespace option changed (the diff must be read again).
pub fn toolbar(ui: &mut Ui, id: &str) -> bool {
    let mut o = opts();
    let before = o;
    let mut nav = 0i32;
    ui.horizontal(|ui| {
        ui.add_space(8.0);
        if ui
            .small_button("▲")
            .on_hover_text(tr!("diff.prev"))
            .clicked()
        {
            nav = -1;
        }
        if ui
            .small_button("▼")
            .on_hover_text(tr!("diff.next"))
            .clicked()
        {
            nav = 1;
        }
        ui.separator();
        ui.selectable_value(&mut o.side, false, tr!("diff.unified"));
        ui.selectable_value(&mut o.side, true, tr!("diff.side"));
        ui.separator();
        egui::ComboBox::from_id_salt(("diff_ws", id))
            .selected_text(o.ws.label())
            .width(190.0)
            .show_ui(ui, |ui| {
                for w in Ws::ALL {
                    ui.selectable_value(&mut o.ws, w, w.label());
                }
            });
    });
    ui.input_mut(|i| {
        if i.consume_key(egui::Modifiers::SHIFT, egui::Key::F7) {
            nav = -1;
        } else if i.consume_key(egui::Modifiers::NONE, egui::Key::F7) {
            nav = 1;
        }
    });
    if nav != 0 {
        ui.ctx()
            .data_mut(|d| d.insert_temp(egui::Id::NULL.with(("diff_nav", id.to_owned())), nav));
    }
    if o != before {
        set_opts(o);
    }
    o.ws != before.ws
}

/// One row of the view: in unified mode one line, side by side a line on each side.
#[derive(Clone, Copy)]
struct Row {
    left: Option<usize>,
    right: Option<usize>,
    /// A header or hunk line across both sides.
    wide: bool,
}

fn rows(d: &Diff, side: bool) -> Vec<Row> {
    if !side {
        return d
            .shown
            .iter()
            .map(|&i| Row {
                left: Some(i),
                right: None,
                wide: true,
            })
            .collect();
    }
    let mut out = vec![];
    let mut dels: Vec<usize> = vec![];
    let mut adds: Vec<usize> = vec![];
    let flush = |out: &mut Vec<Row>, dels: &mut Vec<usize>, adds: &mut Vec<usize>| {
        for k in 0..dels.len().max(adds.len()) {
            out.push(Row {
                left: dels.get(k).copied(),
                right: adds.get(k).copied(),
                wide: false,
            });
        }
        dels.clear();
        adds.clear();
    };
    for &i in &d.shown {
        match d.lines[i].kind {
            LineKind::Del => {
                if !adds.is_empty() {
                    flush(&mut out, &mut dels, &mut adds);
                }
                dels.push(i)
            }
            LineKind::Add => adds.push(i),
            LineKind::Context => {
                flush(&mut out, &mut dels, &mut adds);
                out.push(Row {
                    left: Some(i),
                    right: Some(i),
                    wide: false,
                });
            }
            LineKind::NoNewline => {}
            _ => {
                flush(&mut out, &mut dels, &mut adds);
                out.push(Row {
                    left: Some(i),
                    right: None,
                    wide: true,
                });
            }
        }
    }
    flush(&mut out, &mut dels, &mut adds);
    out
}

/// For each removed or added line, the line it replaces or is replaced by, pairing the n-th
/// line of a run of removals with the n-th of the additions after it.
fn partners(d: &Diff) -> Vec<Option<usize>> {
    let mut p = vec![None; d.lines.len()];
    let mut i = 0;
    while i < d.lines.len() {
        if d.lines[i].kind != LineKind::Del {
            i += 1;
            continue;
        }
        let ds = i;
        while i < d.lines.len() && d.lines[i].kind == LineKind::Del {
            i += 1;
        }
        let as_ = i;
        while i < d.lines.len() && d.lines[i].kind == LineKind::Add {
            i += 1;
        }
        for k in 0..(as_ - ds).min(i - as_) {
            p[ds + k] = Some(as_ + k);
            p[as_ + k] = Some(ds + k);
        }
    }
    p
}

/// The changed middle of `a` against `b`, as a char range (common prefix and suffix cut).
fn changed_part(a: &str, b: &str) -> Option<(usize, usize)> {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let pre = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let suf = a[pre..]
        .iter()
        .rev()
        .zip(b[pre..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let end = a.len() - suf;
    // indentation alone does not make two lines alike
    let indent = a.iter().take_while(|c| c.is_whitespace()).count().min(pre);
    let common = pre - indent + suf;
    let longest = (a.len().max(b.len()) - indent).max(1);
    // little in common: the whole line changed, no point in marking a part
    if common < 3 || common * 10 < longest * 4 || end <= pre && b.len() - suf <= pre {
        return None;
    }
    Some((pre, end))
}

fn body(l: &Line) -> &str {
    if matches!(l.kind, LineKind::Add | LineKind::Del | LineKind::Context) {
        let cut = l
            .text
            .char_indices()
            .nth(l.sign)
            .map_or(l.text.len(), |(b, _)| b);
        &l.text[cut..]
    } else {
        &l.text
    }
}

/// Draw the diff. `actions` = buttons shown on each hunk header. Returns a clicked hunk action.
pub fn view(
    ui: &mut Ui,
    id: String,
    d: &Diff,
    actions: &[(HunkAction, &str)],
) -> Option<(usize, HunkAction)> {
    let o = opts();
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
    let num_w = digits * char_w + 10.0;
    let c = colors(ui.visuals().dark_mode);
    let text_col = ui.visuals().text_color();
    let weak = ui.visuals().weak_text_color();
    let rows = rows(d, o.side);
    let pairs = partners(d);
    // where the changes start, for previous/next
    let starts: Vec<usize> = (0..rows.len())
        .filter(|&r| {
            let ch = |r: &Row| {
                [r.left, r.right]
                    .into_iter()
                    .flatten()
                    .any(|i| matches!(d.lines[i].kind, LineKind::Add | LineKind::Del))
            };
            ch(&rows[r]) && (r == 0 || !ch(&rows[r - 1]))
        })
        .collect();
    let nav_id = egui::Id::NULL.with(("diff_nav", id.clone()));
    let at_id = egui::Id::NULL.with(("diff_at", id.clone()));
    let nav: Option<i32> = ui.ctx().data_mut(|m| m.remove_temp(nav_id));
    // side by side, both halves scroll sideways together (Shift+wheel), inside their half
    let hoff_id = egui::Id::NULL.with(("diff_hoff", id.clone()));
    let mut hoff: f32 = ui.ctx().data(|m| m.get_temp(hoff_id)).unwrap_or(0.0);
    if o.side {
        let area_rect = ui.available_rect_before_wrap();
        let half_text = area_rect.width() / 2.0 - num_w - 16.0;
        let max = (d.widest as f32 * char_w + 24.0 - half_text).max(0.0);
        if ui.rect_contains_pointer(area_rect) {
            hoff -= ui.input(|i| i.smooth_scroll_delta.x);
        }
        hoff = hoff.clamp(0.0, max);
        ui.ctx().data_mut(|m| m.insert_temp(hoff_id, hoff));
    }
    let row_step = row_h + ui.spacing().item_spacing.y;
    let mut area = if o.side {
        egui::ScrollArea::vertical()
    } else {
        egui::ScrollArea::both()
    }
    .id_salt(&id)
    .auto_shrink([false, false]);
    if let Some(n) = nav
        && !starts.is_empty()
    {
        let at: Option<usize> = ui.ctx().data(|m| m.get_temp(at_id));
        let next = match (at, n > 0) {
            (None, true) => 0,
            (None, false) => starts.len() - 1,
            (Some(a), true) => (a + 1).min(starts.len() - 1),
            (Some(a), false) => a.saturating_sub(1),
        };
        ui.ctx().data_mut(|m| m.insert_temp(at_id, next));
        area =
            area.vertical_scroll_offset((starts[next] as f32 * row_step - 3.0 * row_step).max(0.0));
    }
    let content_w = if o.side {
        0.0
    } else {
        num_w * 2.0 + 16.0 + d.widest as f32 * char_w + 40.0
    };
    let mut clicked = None;
    area.show_rows(ui, row_h, rows.len(), |ui, range| {
        let w = content_w.max(ui.available_width());
        for r in range.map(|k| rows[k]) {
            let (rect, _) = ui.allocate_exact_size(vec2(w, row_h), Sense::hover());
            if r.wide {
                let i = r.left.unwrap_or(0);
                let l = &d.lines[i];
                if !o.side || !matches!(l.kind, LineKind::Add | LineKind::Del | LineKind::Context) {
                    draw_line(
                        ui,
                        rect,
                        l,
                        pairs[i].map(|p| &d.lines[p]),
                        num_w,
                        true,
                        &c,
                        &font,
                        char_w,
                        text_col,
                        weak,
                    );
                }
                if l.kind == LineKind::Hunk && !actions.is_empty() {
                    if let Some(a) =
                        hunk_buttons(ui, rect, i, l.hunk.unwrap_or(0), actions, text_col)
                    {
                        clicked = Some(a);
                    }
                }
            } else {
                let half = rect.width() / 2.0;
                let lr = Rect::from_min_size(rect.min, vec2(half, row_h));
                let rr =
                    Rect::from_min_size(pos2(rect.min.x + half, rect.min.y), vec2(half, row_h));
                for (side_rect, line, left) in [(lr, r.left, true), (rr, r.right, false)] {
                    let p = ui.painter_at(side_rect);
                    match line {
                        Some(i) => {
                            let l = &d.lines[i];
                            draw_side(
                                hoff,
                                &p,
                                side_rect,
                                l,
                                pairs[i].map(|q| &d.lines[q]),
                                left,
                                num_w,
                                &c,
                                &font,
                                char_w,
                                text_col,
                                weak,
                            );
                        }
                        None => {
                            p.rect_filled(side_rect, 0.0, ui.visuals().faint_bg_color);
                        }
                    }
                }
                ui.painter().vline(
                    rect.min.x + half,
                    rect.y_range(),
                    egui::Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color),
                );
            }
        }
    });
    clicked
}

/// Text with the changed part on a stronger background.
#[allow(clippy::too_many_arguments)]
fn marked_text(
    p: &egui::Painter,
    x: f32,
    y: f32,
    text: &str,
    other: Option<&str>,
    mark: Color32,
    font: &egui::FontId,
    char_w: f32,
    fg: Color32,
    row_h: f32,
) {
    if let Some((a, b)) = other.and_then(|o| changed_part(text, o)) {
        let r = Rect::from_min_max(
            pos2(x + a as f32 * char_w, y - row_h / 2.0 + 1.0),
            pos2(x + b.max(a + 1) as f32 * char_w, y + row_h / 2.0 - 1.0),
        );
        if b > a {
            p.rect_filled(r, 2.0, mark);
        }
    }
    p.text(
        pos2(x, y),
        egui::Align2::LEFT_CENTER,
        text,
        font.clone(),
        fg,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_line(
    ui: &Ui,
    rect: Rect,
    l: &Line,
    other: Option<&Line>,
    num_w: f32,
    unified: bool,
    c: &Colors,
    font: &egui::FontId,
    char_w: f32,
    text_col: Color32,
    weak: Color32,
) {
    let _ = unified;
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
    p.text(
        pos2(rect.min.x + num_w - 6.0, y),
        egui::Align2::RIGHT_CENTER,
        no(l.old),
        font.clone(),
        weak,
    );
    p.text(
        pos2(rect.min.x + num_w * 2.0 - 6.0, y),
        egui::Align2::RIGHT_CENTER,
        no(l.new),
        font.clone(),
        weak,
    );
    let x = rect.min.x + num_w * 2.0 + 6.0;
    if matches!(l.kind, LineKind::Add | LineKind::Del | LineKind::Context) && !l.text.is_empty() {
        let sign: String = l.text.chars().take(l.sign).collect();
        let sign_col = match l.kind {
            LineKind::Add => c.add_fg,
            LineKind::Del => c.del_fg,
            _ => fg,
        };
        p.text(
            pos2(x, y),
            egui::Align2::LEFT_CENTER,
            sign,
            font.clone(),
            sign_col,
        );
        let mark = if l.kind == LineKind::Add {
            c.add_word
        } else {
            c.del_word
        };
        marked_text(
            p,
            x + char_w * (l.sign as f32 + 0.5),
            y,
            body(l),
            other.map(body),
            mark,
            font,
            char_w,
            fg,
            rect.height(),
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
}

#[allow(clippy::too_many_arguments)]
fn draw_side(
    hoff: f32,
    p: &egui::Painter,
    rect: Rect,
    l: &Line,
    other: Option<&Line>,
    left: bool,
    num_w: f32,
    c: &Colors,
    font: &egui::FontId,
    char_w: f32,
    text_col: Color32,
    weak: Color32,
) {
    let (bg, mark) = match l.kind {
        LineKind::Add => (Some(c.add_bg), c.add_word),
        LineKind::Del => (Some(c.del_bg), c.del_word),
        _ => (None, Color32::TRANSPARENT),
    };
    if let Some(bg) = bg {
        p.rect_filled(rect, 0.0, bg);
    }
    let y = rect.center().y;
    let n = if left { l.old } else { l.new };
    p.text(
        pos2(rect.min.x + num_w - 6.0, y),
        egui::Align2::RIGHT_CENTER,
        n.map(|n| n.to_string()).unwrap_or_default(),
        font.clone(),
        weak,
    );
    // the text scrolls sideways under the line number
    let mut clip = rect;
    clip.min.x += num_w + 2.0;
    marked_text(
        &p.with_clip_rect(clip.intersect(p.clip_rect())),
        rect.min.x + num_w + 8.0 - hoff,
        y,
        body(l),
        other.map(body),
        mark,
        font,
        char_w,
        text_col,
        rect.height(),
    );
}

/// Buttons at the right edge of a hunk header.
fn hunk_buttons(
    ui: &mut Ui,
    rect: Rect,
    i: usize,
    h: usize,
    actions: &[(HunkAction, &str)],
    text_col: Color32,
) -> Option<(usize, HunkAction)> {
    let mut clicked = None;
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
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;

    const D: &str = "diff --git a/f b/f\nindex 1..2 100644\n--- a/f\n+++ b/f\n@@ -1,2 +1,2 @@\n a\n-b\n+c\n@@ -10,1 +10,2 @@\n x\n+y\n";

    #[test]
    fn side_rows_and_words() {
        let d = Diff::parse(D);
        let r = rows(&d, true);
        // b -> c paired on one row
        assert!(r.iter().any(|x| x.left == Some(6) && x.right == Some(7)));
        assert_eq!(changed_part("let a = 1;", "let a = 2;"), Some((8, 9)));
        assert_eq!(changed_part("abc", "xyz"), None);
        assert_eq!(
            changed_part("    println!(\"Hi\");", "    let name = 1;"),
            None
        );
    }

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
