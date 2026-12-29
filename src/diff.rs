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

    /// How many differences, as IntelliJ counts them: changed blocks (hunks in a
    /// combined diff).
    pub fn change_count(&self) -> usize {
        match self.blocks().len() {
            0 => self.hunk_count(),
            n => n,
        }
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

/// A change inside a hunk: a run of removed lines and the added lines after it, as IntelliJ
/// shows them (each with its check box and its rollback arrow).
#[derive(Clone, Debug)]
pub struct Block {
    pub hunk: usize,
    pub dels: Vec<usize>,
    pub adds: Vec<usize>,
}

impl Diff {
    /// The changes of a plain (not combined) diff.
    pub fn blocks(&self) -> Vec<Block> {
        let mut out: Vec<Block> = vec![];
        let mut cur: Option<Block> = None;
        for (i, l) in self.lines.iter().enumerate() {
            let h = l.hunk.unwrap_or(0);
            match l.kind {
                LineKind::Del if l.sign == 1 => {
                    if cur
                        .as_ref()
                        .is_some_and(|b| !b.adds.is_empty() || b.hunk != h)
                    {
                        out.extend(cur.take());
                    }
                    cur.get_or_insert(Block {
                        hunk: h,
                        dels: vec![],
                        adds: vec![],
                    })
                    .dels
                    .push(i);
                }
                LineKind::Add if l.sign == 1 => {
                    if cur.as_ref().is_some_and(|b| b.hunk != h) {
                        out.extend(cur.take());
                    }
                    cur.get_or_insert(Block {
                        hunk: h,
                        dels: vec![],
                        adds: vec![],
                    })
                    .adds
                    .push(i);
                }
                LineKind::NoNewline => {}
                _ => out.extend(cur.take()),
            }
        }
        out.extend(cur);
        out
    }

    /// What each change is, whatever lines it moved to: a hash of its removed and added
    /// lines (and of how many alike changes came before it).
    pub fn block_keys(&self, blocks: &[Block]) -> Vec<u64> {
        use std::hash::{Hash, Hasher};
        let mut seen: std::collections::HashMap<u64, u64> = Default::default();
        blocks
            .iter()
            .map(|b| {
                let mut h = std::collections::hash_map::DefaultHasher::new();
                for &i in b.dels.iter().chain(&b.adds) {
                    self.lines[i].text.hash(&mut h);
                }
                let h = h.finish();
                let n = seen.entry(h).or_insert(0);
                *n += 1;
                h ^ (*n - 1).wrapping_mul(0x9E37_79B9_7F4A_7C15)
            })
            .collect()
    }

    /// A patch with only the changes `keep` picks (by index in [`Diff::blocks`]), or None
    /// when it picks none. `forward`: for `git apply` on the old side (the other changes are
    /// left out); otherwise for `git apply -R` on the new side (the other changes stay).
    pub fn blocks_patch(
        &self,
        raw: &str,
        keep: &dyn Fn(usize) -> bool,
        forward: bool,
    ) -> Option<String> {
        let blocks = self.blocks();
        let mut of = vec![None; self.lines.len()];
        for (k, b) in blocks.iter().enumerate() {
            for &i in b.dels.iter().chain(&b.adds) {
                of[i] = Some(k);
            }
        }
        let raw_lines: Vec<&str> = raw.lines().collect();
        let mut s = String::new();
        let mut file_done: Option<usize> = None;
        let mut delta: i64 = 0;
        for (range, file) in &self.hunks {
            if !range.clone().any(|i| of[i].is_some_and(keep)) {
                continue;
            }
            if file_done != Some(*file) {
                file_done = Some(*file);
                delta = 0;
                for l in raw_lines.get(self.headers.get(*file)?.clone())? {
                    s.push_str(l);
                    s.push('\n');
                }
            }
            let (o0, n0) = hunk_starts(raw_lines.get(range.start)?);
            let (mut oc, mut nc) = (0i64, 0i64);
            let mut body = String::new();
            // whether the line before went into the patch (for "\ No newline" marks)
            let mut last_out = true;
            for i in range.start + 1..range.end {
                let line = *raw_lines.get(i)?;
                let kept = of[i].is_some_and(keep);
                let kind = self.lines[i].kind;
                match kind {
                    LineKind::Del | LineKind::Add if kept => {
                        body.push_str(line);
                        body.push('\n');
                        if kind == LineKind::Del {
                            oc += 1;
                        } else {
                            nc += 1;
                        }
                        last_out = true;
                    }
                    // a change left out: the side the patch goes onto still has its lines
                    LineKind::Del if forward => {
                        body.push(' ');
                        body.push_str(line.get(1..).unwrap_or(""));
                        body.push('\n');
                        oc += 1;
                        nc += 1;
                        last_out = true;
                    }
                    LineKind::Add if !forward => {
                        body.push(' ');
                        body.push_str(line.get(1..).unwrap_or(""));
                        body.push('\n');
                        oc += 1;
                        nc += 1;
                        last_out = true;
                    }
                    LineKind::Del | LineKind::Add => last_out = false,
                    LineKind::NoNewline => {
                        if last_out {
                            body.push_str(line);
                            body.push('\n');
                        }
                    }
                    _ => {
                        body.push_str(line);
                        body.push('\n');
                        oc += 1;
                        nc += 1;
                        last_out = true;
                    }
                }
            }
            // the side the patch is applied to keeps its line numbers
            let (os, ns) = if forward {
                (o0 as i64, o0 as i64 + delta)
            } else {
                (n0 as i64 - delta, n0 as i64)
            };
            delta += nc - oc;
            s.push_str(&format!("@@ -{},{oc} +{},{nc} @@\n", os.max(0), ns.max(0)));
            s.push_str(&body);
        }
        (!s.is_empty()).then_some(s)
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

/// What the hunk buttons in the viewer do (IntelliJ has no staging area: only roll back).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HunkAction {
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

/// The diff options of the tab being drawn (each repository tab keeps its own: see `use_opts`).
pub fn opts() -> Opts {
    let mut g = OPTS.lock().unwrap_or_else(|e| e.into_inner());
    *g.get_or_insert_with(saved_opts)
}

/// The options last chosen in any tab, as saved: what a new tab starts with.
pub fn saved_opts() -> Opts {
    let v: serde_json::Value = std::fs::read_to_string(opts_file())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    let ws = Ws::ALL
        .into_iter()
        .find(|w| v["whitespace"].as_str() == Some(w.key()))
        .unwrap_or(Ws::Keep);
    Opts {
        side: v["side_by_side"].as_bool().unwrap_or(true),
        ws,
    }
}

/// The diff options of the tab drawn now (set before its frame, not saved).
pub fn use_opts(o: Opts) {
    *OPTS.lock().unwrap_or_else(|e| e.into_inner()) = Some(o);
}

/// A change in the tab drawn now: shown there, saved for the tabs opened next.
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

/// An icon button of the diff toolbar (IconButton 32 × 30, icon 16, Subtle): the chosen view
/// is on (`subtle_selected`); the icon is the text colour.
fn tbtn(
    ui: &mut Ui,
    tip: &str,
    pressed: bool,
    paint: impl Fn(&egui::Painter, egui::Rect, Color32),
) -> egui::Response {
    use w11ui::tokens as tk;
    let (rect, r) = ui.allocate_exact_size(
        egui::vec2(tk::ICON_BUTTON_W, tk::CONTROL_H),
        egui::Sense::click(),
    );
    if let Some(f) = w11ui::icons::subtle_fill(ui, &r, pressed) {
        ui.painter().rect_filled(rect, tk::RADIUS_MD, f);
    }
    if r.has_focus() {
        tk::paint_focus(ui, rect, tk::RADIUS_MD);
    }
    let c = tk::colors(ui.visuals()).text_primary;
    paint(
        ui.painter(),
        egui::Rect::from_center_size(rect.center(), egui::vec2(tk::ICON_MD, tk::ICON_MD)),
        c,
    );
    r.on_hover_text(tip)
}

fn tsep(ui: &mut Ui) {
    // 1 × 16 between groups, 6 from each side with the 2 of item spacing
    let (r, _) = ui.allocate_exact_size(egui::vec2(9.0, 16.0), egui::Sense::hover());
    ui.painter().vline(
        r.center().x,
        r.y_range(),
        egui::Stroke::new(1.0, w11ui::tokens::colors(ui.visuals()).stroke_divider),
    );
}

/// Previous / next difference: a short arrow with a wide head; the head in the icon tone.
fn arrow(p: &egui::Painter, r: egui::Rect, c: Color32, tone: Color32, up: bool) {
    let s = egui::Stroke::new(w11ui::tokens::icon_stroke(r.width()), c);
    let x = r.center().x;
    let (t, b) = (r.min.y + 3.5, r.max.y - 3.5);
    let (tip, tail, d) = if up { (t, b, 5.0) } else { (b, t, -5.0) };
    p.line_segment([egui::pos2(x, tip), egui::pos2(x, tail)], s);
    p.add(egui::Shape::line(
        vec![
            egui::pos2(x - 5.0, tip + d),
            egui::pos2(x, tip),
            egui::pos2(x + 5.0, tip + d),
        ],
        egui::Stroke::new(s.width, tone),
    ));
}

/// Side by side or unified: a page frame with lines of text (the icon tone), in two columns or one.
fn view_icon(p: &egui::Painter, r: egui::Rect, c: Color32, tone: Color32, split: bool) {
    let s = egui::Stroke::new(w11ui::tokens::icon_stroke(r.width()), c);
    let f =
        egui::Rect::from_center_size(r.center(), egui::vec2(r.width() * 0.875, r.height() * 0.75));
    p.rect_stroke(f, 2.5, s, egui::StrokeKind::Inside);
    // lines of text in a document icon: × 0.8 of the stroke (Icon, stroke)
    let text = egui::Stroke::new(w11ui::tokens::icon_stroke(r.width()) * 0.8, tone);
    let ys = [f.min.y + 4.5, f.center().y, f.max.y - 4.5];
    if split {
        let x = f.center().x;
        p.line_segment(
            [egui::pos2(x, f.min.y + 1.0), egui::pos2(x, f.max.y - 1.0)],
            s,
        );
        for (k, y) in ys.iter().enumerate() {
            let short = if k == 1 { 1.5 } else { 0.0 };
            p.line_segment(
                [
                    egui::pos2(f.min.x + 3.0, *y),
                    egui::pos2(x - 2.5 - short, *y),
                ],
                text,
            );
            p.line_segment(
                [
                    egui::pos2(x + 2.5, *y),
                    egui::pos2(f.max.x - 3.0 - short, *y),
                ],
                text,
            );
        }
    } else {
        for (k, y) in ys.iter().enumerate() {
            let short = if k == 1 { 4.0 } else { 0.0 };
            p.line_segment(
                [
                    egui::pos2(f.min.x + 3.0, *y),
                    egui::pos2(f.max.x - 3.0 - short, *y),
                ],
                text,
            );
        }
    }
}

/// The diff's toolbar, in OpenGit's order: previous / next difference | side-by-side /
/// unified | whitespace | refresh, and how many differences at the right. True when the
/// diff has to be read again.
pub fn toolbar(ui: &mut Ui, id: &str, count: Option<usize>) -> bool {
    let mut o = opts();
    let before = o;
    let mut nav = 0i32;
    let mut reload = false;
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), w11ui::tokens::TOOLBAR_H),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_min_height(w11ui::tokens::TOOLBAR_H);
            ui.add_space(w11ui::tokens::INSET_PANE as f32);
            ui.spacing_mut().item_spacing.x = w11ui::tokens::SPACE_2;
            let b = w11ui::tokens::colors(ui.visuals()).text_primary;
            let dark = ui.visuals().dark_mode;
            let tone = w11ui::icons::tone_blue(dark);
            if tbtn(
                ui,
                &format!("{} (Shift+F7)", tr!("diff.prev")),
                false,
                |p, r, _| arrow(p, r, b, tone, true),
            )
            .clicked()
            {
                nav = -1;
            }
            if tbtn(
                ui,
                &format!("{} (F7)", tr!("diff.next")),
                false,
                |p, r, _| arrow(p, r, b, tone, false),
            )
            .clicked()
            {
                nav = 1;
            }
            tsep(ui);
            if tbtn(ui, &tr!("diff.side"), o.side, |p, r, c| {
                view_icon(p, r, c, tone, true)
            })
            .clicked()
            {
                o.side = true;
            }
            if tbtn(ui, &tr!("diff.unified"), !o.side, |p, r, c| {
                view_icon(p, r, c, tone, false)
            })
            .clicked()
            {
                o.side = false;
            }
            tsep(ui);
            let r = crate::views::filter_button(ui, &o.ws.label(), false).0;
            egui::Popup::menu(&r)
                .id(egui::Id::NULL.with(("diff_ws", id.to_owned())))
                .show(|ui| {
                    for w in Ws::ALL {
                        if w11ui::check::option(ui, o.ws == w, w.label()).clicked() {
                            o.ws = w;
                            ui.close();
                        }
                    }
                });
            tsep(ui);
            if tbtn(ui, &tr!("bar.refresh"), false, |p, r, _| {
                w11ui::icons::paint_color(p, r, w11ui::icons::Icon::Refresh, b, dark)
            })
            .clicked()
            {
                reload = true;
            }
            if let Some(n) = count {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.add_space(12.0);
                    let text = if n == 1 {
                        tr!("diff.one_difference")
                    } else {
                        tr!("diff.n_differences", n = n)
                    };
                    ui.label(
                        egui::RichText::new(text)
                            .small()
                            .color(ui.visuals().weak_text_color()),
                    );
                });
            }
        },
    );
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
    reload || o.ws != before.ws
}

/// OpenGit's labels under the toolbar: each side's name (side by side), or "left → right";
/// `badge` marks the right side ("working copy").
pub fn labels(ui: &mut Ui, left: &str, right: &str, badge: Option<&str>) {
    let side = opts().side;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
    let p = ui.painter();
    let font = egui::FontId::monospace(w11ui::tokens::TEXT_SMALL);
    let weak = w11ui::tokens::colors(ui.visuals()).text_secondary;
    let line = ui.visuals().widgets.noninteractive.bg_stroke.color;
    p.hline(
        rect.x_range(),
        rect.max.y - 0.5,
        egui::Stroke::new(1.0, line),
    );
    let put = |x: f32, text: &str, badge: Option<&str>| {
        let g = p.layout_no_wrap(text.to_owned(), font.clone(), weak);
        let w = g.size().x;
        p.galley(pos2(x, rect.center().y - g.size().y / 2.0), g, weak);
        if let Some(b) = badge {
            let accent = w11ui::style::accent(ui.visuals());
            let bg = p.layout_no_wrap(
                b.to_owned(),
                egui::FontId::proportional(w11ui::tokens::TEXT_CAPTION),
                accent,
            );
            let br = Rect::from_min_size(
                pos2(x + w + 8.0, rect.center().y - 7.5),
                vec2(bg.size().x + 10.0, 15.0),
            );
            p.rect_filled(
                br,
                4.0,
                Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 40),
            );
            p.galley(
                pos2(br.min.x + 5.0, br.center().y - bg.size().y / 2.0),
                bg,
                accent,
            );
        }
    };
    if side {
        let half = rect.width() / 2.0;
        put(rect.min.x + 12.0, left, None);
        put(rect.min.x + half + 12.0, right, badge);
        p.vline(
            rect.min.x + half,
            rect.y_range(),
            egui::Stroke::new(1.0, line),
        );
    } else {
        put(rect.min.x + 12.0, &format!("{left} → {right}"), None);
    }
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

/// A local change's blocks in the viewer: IntelliJ's ">>" (roll the block back) between the
/// sides and a check box (commit the block or not) on each.
pub struct BlockCtl<'a> {
    /// The file is checked for the commit.
    pub included: bool,
    /// Keys ([`Diff::block_keys`]) of the blocks left out of the commit.
    pub excluded: &'a std::collections::HashSet<u64>,
}

/// What a click in the viewer asks for.
pub enum ViewOut {
    /// A hunk header's button: (hunk, action).
    Hunk(usize, HunkAction),
    /// ">>": roll back this block (index in [`Diff::blocks`]).
    Revert(usize),
    /// A block's check box: its key, and the keys of all the blocks.
    Toggle(u64, Vec<u64>),
}

/// IntelliJ's ">>" (two chevrons pointing right).
fn paint_apply(p: &egui::Painter, r: Rect, c: Color32) {
    let s = egui::Stroke::new(w11ui::tokens::icon_stroke(r.width()), c);
    for dx in [-3.0, 3.0] {
        let x = r.center().x + dx;
        p.add(egui::Shape::line(
            vec![
                pos2(x - 2.5, r.center().y - 5.0),
                pos2(x + 2.5, r.center().y),
                pos2(x - 2.5, r.center().y + 5.0),
            ],
            s,
        ));
    }
}

/// The inclusion box of a block (OpenGit's place), drawn as the design's Checkbox.
fn block_check(ui: &mut Ui, at: egui::Pos2, on: bool, id: egui::Id, tip: &str) -> bool {
    let r = Rect::from_center_size(at, vec2(16.0, 16.0));
    let resp = ui
        .interact(r.expand(3.0), id, Sense::click())
        .on_hover_text(tip);
    w11ui::check::paint_box(ui, &resp, r.min, Some(on));
    resp.clicked()
}

/// For each hunk header line: how many unchanged lines come before it (folded away).
fn folded_counts(d: &Diff) -> Vec<u32> {
    let mut out = vec![0; d.lines.len()];
    let mut last_old = 0u32;
    for (i, l) in d.lines.iter().enumerate() {
        match l.kind {
            LineKind::File => last_old = 0,
            LineKind::Hunk => {
                let (o0, _) = hunk_starts(&l.text);
                out[i] = o0.saturating_sub(1).saturating_sub(last_old);
            }
            _ => {
                if let Some(o) = l.old {
                    last_old = o;
                }
            }
        }
    }
    out
}

/// Draw the diff. `actions` = buttons shown on each hunk header; `ctl`: the blocks of a
/// local change get ">>" and check boxes. Returns what was clicked.
pub fn view(
    ui: &mut Ui,
    id: String,
    d: &Diff,
    actions: &[(HunkAction, &str)],
    ctl: Option<&BlockCtl<'_>>,
) -> Option<ViewOut> {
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
    let folded = folded_counts(d);
    let mut rows = rows(d, o.side);
    // one file: its name is in the tab and the labels already
    if d.headers.len() == 1 {
        rows.retain(|r| !(r.wide && r.left.is_some_and(|i| d.lines[i].kind == LineKind::File)));
    }
    if o.side {
        // nothing folded before the first change: no strip
        rows.retain(|r| {
            !(r.wide
                && r.left
                    .is_some_and(|i| d.lines[i].kind == LineKind::Hunk && folded[i] == 0))
        });
    }
    let pairs = partners(d);
    // the blocks, and the row each starts on
    let blocks = if ctl.is_some() { d.blocks() } else { vec![] };
    let keys = d.block_keys(&blocks);
    let mut block_of = vec![None; d.lines.len()];
    for (k, b) in blocks.iter().enumerate() {
        for &i in b.dels.iter().chain(&b.adds) {
            block_of[i] = Some(k);
        }
    }
    let row_block = |r: &Row| {
        r.left
            .and_then(|i| block_of[i])
            .or_else(|| r.right.and_then(|i| block_of[i]))
    };
    let block_start: Vec<Option<usize>> = (0..rows.len())
        .map(|k| {
            let b = row_block(&rows[k])?;
            (k == 0 || row_block(&rows[k - 1]) != Some(b)).then_some(b)
        })
        .collect();
    // the gutter between the sides (">>") and before the right side's numbers (check box)
    let mid_w = if ctl.is_some() && o.side { 22.0 } else { 0.0 };
    let check_w = if ctl.is_some() { 18.0 } else { 0.0 };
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
        let half_text = (area_rect.width() - mid_w) / 2.0 - num_w - check_w - 16.0;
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
        check_w + num_w * 2.0 + 16.0 + d.widest as f32 * char_w + 40.0
    };
    let mut clicked = None;
    let weak_fill = ui.visuals().faint_bg_color;
    let line_c = ui.visuals().widgets.noninteractive.bg_stroke.color;
    area.show_rows(ui, row_h, rows.len(), |ui, range| {
        let w = content_w.max(ui.available_width());
        for k in range {
            let r = rows[k];
            let (full, _) = ui.allocate_exact_size(vec2(w, row_h), Sense::hover());
            // unified: the check boxes have a column of their own before the numbers
            let rect = if !o.side && check_w > 0.0 {
                Rect::from_min_max(pos2(full.min.x + check_w, full.min.y), full.max)
            } else {
                full
            };
            if r.wide {
                let i = r.left.unwrap_or(0);
                let l = &d.lines[i];
                if o.side && l.kind == LineKind::Hunk {
                    // side by side, as IntelliJ: the unchanged lines folded away
                    ui.painter().rect_filled(full, 0.0, weak_fill);
                    let n = folded[i];
                    if n > 0 {
                        let text = if n == 1 {
                            tr!("diff.one_unchanged")
                        } else {
                            tr!("diff.n_unchanged", n = n)
                        };
                        ui.painter().text(
                            pos2(full.min.x + num_w + 8.0, full.center().y),
                            egui::Align2::LEFT_CENTER,
                            format!("⋯ {text}"),
                            egui::TextStyle::Small.resolve(ui.style()),
                            weak,
                        );
                    }
                    if ctl.is_none()
                        && !actions.is_empty()
                        && let Some((h, a)) =
                            hunk_buttons(ui, rect, i, l.hunk.unwrap_or(0), actions, text_col)
                    {
                        clicked = Some(ViewOut::Hunk(h, a));
                    }
                    continue;
                }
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
                if l.kind == LineKind::Hunk
                    && !actions.is_empty()
                    && let Some((h, a)) =
                        hunk_buttons(ui, rect, i, l.hunk.unwrap_or(0), actions, text_col)
                {
                    clicked = Some(ViewOut::Hunk(h, a));
                }
                // unified: the check box of a block on its first line
                if let (Some(c), Some(b)) = (ctl, block_start[k]) {
                    let on = c.included && !c.excluded.contains(&keys[b]);
                    if block_check(
                        ui,
                        pos2(full.min.x + check_w / 2.0 + 2.0, full.center().y),
                        on,
                        ui.scope_id().with(("block_check", b)),
                        &tr!("diff.include"),
                    ) {
                        clicked = Some(ViewOut::Toggle(keys[b], keys.clone()));
                    }
                }
            } else {
                let half = (rect.width() - mid_w) / 2.0;
                let lr = Rect::from_min_size(rect.min, vec2(half, row_h));
                let mid =
                    Rect::from_min_size(pos2(rect.min.x + half, rect.min.y), vec2(mid_w, row_h));
                let rr_all = Rect::from_min_size(
                    pos2(rect.min.x + half + mid_w, rect.min.y),
                    vec2(half, row_h),
                );
                // the right side's check box column
                let rr = Rect::from_min_max(pos2(rr_all.min.x + check_w, rr_all.min.y), rr_all.max);
                if check_w > 0.0 {
                    let cr = Rect::from_min_max(rr_all.min, pos2(rr.min.x, rr_all.max.y));
                    if r.right.is_some_and(|i| d.lines[i].kind == LineKind::Add) {
                        ui.painter().rect_filled(cr, 0.0, c.add_bg);
                    }
                }
                if mid_w > 0.0 {
                    ui.painter().rect_filled(mid, 0.0, weak_fill);
                }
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
                if mid_w > 0.0 {
                    ui.painter()
                        .vline(mid.min.x, rect.y_range(), egui::Stroke::new(1.0, line_c));
                    ui.painter()
                        .vline(mid.max.x, rect.y_range(), egui::Stroke::new(1.0, line_c));
                } else {
                    ui.painter().vline(
                        rect.min.x + half,
                        rect.y_range(),
                        egui::Stroke::new(1.0, line_c),
                    );
                }
                if let (Some(c), Some(b)) = (ctl, block_start[k]) {
                    // ">>": the left side's lines replace the block
                    let ar = Rect::from_center_size(mid.center(), vec2(20.0, 16.0));
                    let resp = ui
                        .interact(ar, ui.scope_id().with(("block_apply", b)), Sense::click())
                        .on_hover_text(tr!("diff.revert_block"));
                    if resp.hovered() {
                        ui.painter().rect_filled(
                            ar,
                            4.0,
                            w11ui::tokens::colors(ui.visuals()).subtle_hover,
                        );
                    }
                    let col = if resp.hovered() {
                        ui.visuals().strong_text_color()
                    } else {
                        weak
                    };
                    paint_apply(ui.painter(), ar, col);
                    if resp.clicked() {
                        clicked = Some(ViewOut::Revert(b));
                    }
                    let on = c.included && !c.excluded.contains(&keys[b]);
                    if block_check(
                        ui,
                        pos2(rr_all.min.x + check_w / 2.0 + 1.0, rect.center().y),
                        on,
                        ui.scope_id().with(("block_check", b)),
                        &tr!("diff.include"),
                    ) {
                        clicked = Some(ViewOut::Toggle(keys[b], keys.clone()));
                    }
                }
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
            w11ui::tokens::colors(ui.visuals()).subtle_hover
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
    fn blocks_and_partial_patches() {
        let raw = "diff --git a/l b/l\nindex 1..2 100644\n--- a/l\n+++ b/l\n@@ -1,9 +1,9 @@\n r1\n r2\n-r3\n+r3 edited\n r4\n-r5\n r6\n+new\n r7\n r8\n r9\n@@ -18,3 +18,4 @@ r17\n r18\n r19\n r20\n+tail\n";
        let d = Diff::parse(raw);
        let b = d.blocks();
        assert_eq!(b.len(), 4);
        assert_eq!(d.change_count(), 4);
        let keys = d.block_keys(&b);
        assert_eq!(keys.len(), 4);
        // commit all but the deletion (block 1): it stays a context line on the old side
        let p = d.blocks_patch(raw, &|k| k != 1, true).unwrap();
        assert!(p.contains("@@ -1,9 +1,10 @@\n r1\n r2\n-r3\n+r3 edited\n r4\n r5\n r6\n+new\n"));
        assert!(p.contains("@@ -18,3 +19,4 @@"));
        // roll back the insertion only (block 2): the others stay on the new side
        let p = d.blocks_patch(raw, &|k| k == 2, false).unwrap();
        assert!(p.contains("@@ -1,8 +1,9 @@\n r1\n r2\n r3 edited\n r4\n r6\n+new\n"));
        assert!(!p.contains("tail"));
        // the folded lines before each hunk
        let f = folded_counts(&d);
        let hunks: Vec<u32> = d
            .lines
            .iter()
            .enumerate()
            .filter(|(_, l)| l.kind == LineKind::Hunk)
            .map(|(i, _)| f[i])
            .collect();
        assert_eq!(hunks, vec![0, 8]);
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
