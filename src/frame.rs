//! The frame of a repository tab, laid out as OpenGit (IntelliJ's Git tooling) lays it out:
//! a stripe of tool window buttons on the left, the Commit window (Commit, Stash) on the
//! left, the editor area (diffs) in the middle, the Git window (Log, Console, Worktrees) at
//! the bottom and a status bar. Every divider can be dragged.

use super::*;

/// A tree / list row (ListRow): 28.
const ROW: f32 = w11ui::tokens::ROW_H;

// ---------------------------------------------------------------------------------------------
// Colours and small widgets

/// IntelliJ's file status colours (FILESTATUS_*), as in OpenGit's theme.
fn vcs_color(ui: &Ui, f: &FileEntry) -> Color32 {
    let dark = ui.visuals().dark_mode;
    let pick = |d: u32, l: u32| {
        let c = if dark { d } else { l };
        Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
    };
    let letter = if f.work != ' ' && f.work != '.' {
        f.work
    } else {
        f.index
    };
    match f.kind {
        Kind::Untracked => pick(0xe88f89, 0xb23247),
        Kind::Conflict => pick(0xde6a66, 0xde1b2e),
        _ => match letter {
            'A' => pick(0x73bd79, 0x067d17),
            'D' => pick(0x6f737a, 0x6c707e),
            _ => pick(0x70aeff, 0x0033b3),
        },
    }
}

fn change_color(ui: &Ui, status: char) -> Color32 {
    let dark = ui.visuals().dark_mode;
    let pick = |d: u32, l: u32| {
        let c = if dark { d } else { l };
        Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
    };
    match status {
        'A' | '?' => pick(0x73bd79, 0x067d17),
        'D' => pick(0x6f737a, 0x6c707e),
        _ => pick(0x70aeff, 0x0033b3),
    }
}

fn sel_fill(ui: &Ui) -> Color32 {
    w11ui::tokens::colors(ui.visuals()).accent_tint
}

fn hover_fill(ui: &Ui) -> Color32 {
    w11ui::tokens::colors(ui.visuals()).subtle_hover
}

/// Toolbar icons of IntelliJ's tool windows.
#[derive(Clone, Copy, PartialEq)]
enum T {
    Refresh,
    Undo,
    Pull,
    Fetch,
    Eye,
    Locate,
    ExpandAll,
    CollapseAll,
    Plus,
    Delete,
    Star(bool),
    Left,
    Right,
    Search,
    Diff,
    Check,
    Gear,
    Open,
}

/// Main stroke colour of a tool window icon: the control's text colour; the one accent area is
/// added by [`paint_t_color`] (**Icon**, two tones).
fn t_color(ui: &Ui, _t: T) -> Color32 {
    w11ui::tokens::colors(ui.visuals()).text_primary
}

fn paint_t(p: &egui::Painter, r: Rect, t: T, c: Color32) {
    let s = Stroke::new(w11ui::tokens::icon_stroke(r.width()), c);
    let at = |x: f32, y: f32| pos2(r.min.x + x * r.width(), r.min.y + y * r.height());
    let chevron = |p: &egui::Painter, cx: f32, cy: f32, dx: f32, dy: f32| {
        // a chevron pointing (dx, dy)
        let (w, h) = (0.22, 0.22);
        let pts = if dy == 0.0 {
            vec![
                at(cx - dx * w, cy - h),
                at(cx + dx * w * 0.6, cy),
                at(cx - dx * w, cy + h),
            ]
        } else {
            vec![
                at(cx - w, cy - dy * h * 0.6),
                at(cx, cy + dy * h * 0.6),
                at(cx + w, cy - dy * h * 0.6),
            ]
        };
        p.add(egui::Shape::line(pts, s));
    };
    let chevron = |p: &egui::Painter, cx: f32, cy: f32, dx: f32, dy: f32| {
        chevron(p, cx, cy, dx, dy);
    };
    match t {
        T::Refresh => icons::paint(p, r, Icon::Refresh, c),
        T::Eye => icons::paint(p, r, Icon::Eye, c),
        T::Plus => icons::paint(p, r, Icon::Plus, c),
        T::Delete => icons::paint(p, r, Icon::Delete, c),
        T::Search => icons::paint(p, r, Icon::Search, c),
        T::Check => icons::paint(p, r, Icon::Check, c),
        T::Open => icons::paint(p, r, Icon::Open, c),
        T::Pull => gicons::paint(p, r, G::Pull, c),
        T::Fetch => gicons::paint(p, r, G::Fetch, c),
        T::Undo => {
            let pts: Vec<_> = (0..=12)
                .map(|i| {
                    let a = std::f32::consts::PI * (1.0 - i as f32 / 12.0 * 1.25);
                    at(0.5 + 0.3 * a.cos(), 0.55 - 0.3 * a.sin())
                })
                .collect();
            p.add(egui::Shape::line(pts, s));
            p.line_segment([at(0.2, 0.55), at(0.08, 0.38)], s);
            p.line_segment([at(0.2, 0.55), at(0.36, 0.44)], s);
        }
        T::Locate => {
            p.circle_stroke(r.center(), r.width() * 0.28, s);
            p.circle_filled(r.center(), 1.6, c);
            for (a, b) in [
                ((0.5, 0.05), (0.5, 0.2)),
                ((0.5, 0.8), (0.5, 0.95)),
                ((0.05, 0.5), (0.2, 0.5)),
                ((0.8, 0.5), (0.95, 0.5)),
            ] {
                p.line_segment([at(a.0, a.1), at(b.0, b.1)], s);
            }
        }
        T::ExpandAll | T::CollapseAll => {
            // two chevrons apart: pointing out (expand) or in (collapse), as IntelliJ's
            let out = t == T::ExpandAll;
            for (y0, up) in [(0.12, out), (0.62, !out)] {
                let (a, b) = if up { (y0 + 0.26, y0) } else { (y0, y0 + 0.26) };
                p.add(egui::Shape::line(
                    vec![at(0.2, a), at(0.5, b), at(0.8, a)],
                    s,
                ));
            }
        }
        T::Left => chevron(p, 0.5, 0.5, -1.0, 0.0),
        T::Right => chevron(p, 0.5, 0.5, 1.0, 0.0),
        T::Diff => {
            // a frame split in two, an arrow on each side (OpenGit's "diff")
            let f = Rect::from_min_max(at(0.08, 0.15), at(0.92, 0.85));
            p.rect_stroke(f, 2.0, s, egui::StrokeKind::Inside);
            p.line_segment([at(0.5, 0.15), at(0.5, 0.85)], s);
            p.line_segment([at(0.2, 0.5), at(0.38, 0.5)], s);
            p.line_segment([at(0.62, 0.5), at(0.8, 0.5)], s);
            p.line_segment([at(0.71, 0.41), at(0.71, 0.59)], s);
        }
        T::Gear => {
            p.circle_stroke(r.center(), r.width() * 0.17, s);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::FRAC_PI_4;
                let (x, y) = (a.cos(), a.sin());
                p.line_segment(
                    [
                        pos2(
                            r.center().x + x * r.width() * 0.27,
                            r.center().y + y * r.width() * 0.27,
                        ),
                        pos2(
                            r.center().x + x * r.width() * 0.42,
                            r.center().y + y * r.width() * 0.42,
                        ),
                    ],
                    Stroke::new(w11ui::tokens::icon_stroke(r.width()) * 1.5, c),
                );
            }
        }
        T::Star(on) => {
            let pts: Vec<_> = (0..10)
                .map(|i| {
                    let a = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 5.0;
                    let rr = if i % 2 == 0 { 0.45 } else { 0.2 };
                    at(0.5 + rr * a.cos(), 0.53 + rr * a.sin())
                })
                .collect();
            if on {
                // a favourite is a state that is on: the accent (Icon: colour)
                let gold = c;
                p.add(egui::Shape::closed_line(pts.clone(), s));
                // filled with thin lines from the centre (the star is not convex)
                for w in pts.windows(2).chain(std::iter::once(&[pts[9], pts[0]][..])) {
                    p.add(egui::Shape::convex_polygon(
                        vec![at(0.5, 0.53), w[0], w[1]],
                        gold,
                        Stroke::NONE,
                    ));
                }
            } else {
                p.add(egui::Shape::closed_line(pts, s));
            }
        }
    }
}

/// A tool window icon in two tones (design language, **Icon**, two tones): the main stroke in
/// `fg`, one accent area in the fixed icon blue — what moves, looks or is acted on.
fn paint_t_color(p: &egui::Painter, r: Rect, t: T, fg: Color32, dark: bool) {
    let w = w11ui::tokens::icon_stroke(r.width());
    let s = Stroke::new(w, fg);
    let blue = w11ui::icons::tone_blue(dark);
    let sb = Stroke::new(w, blue);
    let tint = blue.gamma_multiply(if dark { 0.22 } else { 0.16 });
    let at = |x: f32, y: f32| pos2(r.min.x + x * r.width(), r.min.y + y * r.height());
    match t {
        T::Refresh => icons::paint_color(p, r, Icon::Refresh, fg, dark),
        T::Eye => icons::paint_color(p, r, Icon::Eye, fg, dark),
        T::Plus => icons::paint_color(p, r, Icon::Plus, fg, dark),
        T::Delete => icons::paint_color(p, r, Icon::Delete, fg, dark),
        T::Search => icons::paint_color(p, r, Icon::Search, fg, dark),
        T::Check => icons::paint_color(p, r, Icon::Check, fg, dark),
        T::Open => icons::paint_color(p, r, Icon::Open, fg, dark),
        T::Pull => gicons::paint_color(p, r, G::Pull, fg, dark),
        T::Fetch => gicons::paint_color(p, r, G::Fetch, fg, dark),
        T::Undo => {
            let pts: Vec<_> = (0..=12)
                .map(|i| {
                    let a = std::f32::consts::PI * (1.0 - i as f32 / 12.0 * 1.25);
                    at(0.5 + 0.3 * a.cos(), 0.55 - 0.3 * a.sin())
                })
                .collect();
            p.add(egui::Shape::line(pts, s));
            p.line_segment([at(0.2, 0.55), at(0.08, 0.38)], sb);
            p.line_segment([at(0.2, 0.55), at(0.36, 0.44)], sb);
        }
        T::Locate => {
            p.circle_filled(r.center(), r.width() * 0.28, tint);
            p.circle_stroke(r.center(), r.width() * 0.28, sb);
            p.circle_filled(r.center(), r.width() * 0.08, blue);
            for (a, b) in [
                ((0.5, 0.05), (0.5, 0.2)),
                ((0.5, 0.8), (0.5, 0.95)),
                ((0.05, 0.5), (0.2, 0.5)),
                ((0.8, 0.5), (0.95, 0.5)),
            ] {
                p.line_segment([at(a.0, a.1), at(b.0, b.1)], s);
            }
        }
        T::ExpandAll | T::CollapseAll => {
            // the middle line stays; the chevrons that open or close are the accent
            p.line_segment([at(0.2, 0.5), at(0.8, 0.5)], s);
            let out = t == T::ExpandAll;
            for (y0, up) in [(0.06, out), (0.68, !out)] {
                let (a, b) = if up { (y0 + 0.26, y0) } else { (y0, y0 + 0.26) };
                p.add(egui::Shape::line(
                    vec![at(0.25, a), at(0.5, b), at(0.75, a)],
                    sb,
                ));
            }
        }
        T::Left | T::Right => {
            let d = if t == T::Left { -1.0 } else { 1.0 };
            p.add(egui::Shape::line(
                vec![
                    at(0.5 - d * 0.22, 0.28),
                    at(0.5 + d * 0.13, 0.5),
                    at(0.5 - d * 0.22, 0.72),
                ],
                sb,
            ));
        }
        T::Diff => {
            let f = Rect::from_min_max(at(0.08, 0.15), at(0.92, 0.85));
            p.rect_stroke(f, 2.0, s, egui::StrokeKind::Inside);
            p.line_segment([at(0.5, 0.15), at(0.5, 0.85)], s);
            p.line_segment([at(0.2, 0.5), at(0.38, 0.5)], sb);
            p.line_segment([at(0.62, 0.5), at(0.8, 0.5)], sb);
            p.line_segment([at(0.71, 0.41), at(0.71, 0.59)], sb);
        }
        T::Gear => {
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::FRAC_PI_4;
                let (x, y) = (a.cos(), a.sin());
                let c = r.center();
                p.line_segment(
                    [
                        pos2(c.x + x * r.width() * 0.27, c.y + y * r.width() * 0.27),
                        pos2(c.x + x * r.width() * 0.42, c.y + y * r.width() * 0.42),
                    ],
                    Stroke::new(w * 1.5, fg),
                );
            }
            p.circle_filled(r.center(), r.width() * 0.2, tint);
            p.circle_stroke(r.center(), r.width() * 0.2, sb);
        }
        T::Star(_) => paint_t(p, r, t, fg),
    }
}

/// The toolbar row of a tool window: 36 high, 8 from the column's edges (`INSET_SIDEBAR`),
/// buttons 2 apart.
fn toolbar<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    use w11ui::tokens as tk;
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), tk::TOOLBAR_H),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.set_min_height(tk::TOOLBAR_H);
            ui.add_space(tk::INSET_SIDEBAR as f32);
            ui.spacing_mut().item_spacing.x = tk::SPACE_2;
            add(ui)
        },
    )
    .inner
}

/// An icon button of a tool window toolbar: 32 × 30, a 16 icon in its colour (IconButton).
fn tool(ui: &mut Ui, t: T, tip: &str, enabled: bool) -> egui::Response {
    tool_sized(
        ui,
        t,
        tip,
        enabled,
        w11ui::tokens::ICON_BUTTON_W,
        w11ui::tokens::ICON_MD,
    )
}

/// [`tool`] of another size: `size` the button, `icon` the glyph.
fn tool_sized(ui: &mut Ui, t: T, tip: &str, enabled: bool, size: f32, icon: f32) -> egui::Response {
    let h = size.min(w11ui::tokens::CONTROL_H);
    let (rect, resp) = ui.allocate_exact_size(vec2(size, h), Sense::click());
    let resp = if enabled {
        resp
    } else {
        ui.interact(rect, resp.id, Sense::hover())
    };
    if enabled && let Some(f) = w11ui::icons::subtle_fill(ui, &resp, false) {
        ui.painter().rect_filled(rect, w11ui::tokens::RADIUS_MD, f);
    }
    if resp.has_focus() {
        w11ui::tokens::paint_focus(ui, rect, w11ui::tokens::RADIUS_MD);
    }
    let ir = Rect::from_center_size(rect.center(), vec2(icon, icon));
    if enabled {
        paint_t_color(ui.painter(), ir, t, t_color(ui, t), ui.visuals().dark_mode);
    } else {
        let c = w11ui::tokens::colors(ui.visuals()).text_disabled;
        paint_t(ui.painter(), ir, t, c);
    }
    resp.on_hover_text(tip)
}

/// A 1 × 16 line between two groups of buttons, 6 from each (with the 2 of item spacing).
fn tool_sep(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(9.0, 16.0), Sense::hover());
    ui.painter().vline(
        r.center().x,
        r.y_range(),
        Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color),
    );
}

/// A content tab in a tool window's header ("Commit", "Log"…).
fn header_tab(ui: &mut Ui, text: &str, on: bool) -> egui::Response {
    let font = egui::TextStyle::Body.resolve(ui.style());
    let g = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font, ui.visuals().text_color());
    let (rect, resp) = ui.allocate_exact_size(vec2(g.size().x + 20.0, 28.0), Sense::click());
    // selected tab: subtle_selected, as every segment / toggled button
    if let Some(f) = w11ui::icons::subtle_fill(ui, &resp, on) {
        ui.painter().rect_filled(rect, 6.0, f);
    }
    ui.painter().galley(
        pos2(rect.min.x + 10.0, rect.center().y - g.size().y / 2.0),
        g,
        ui.visuals().text_color(),
    );
    resp
}

/// The header of a tool window: its tabs on the left, buttons on the right.
/// Bottom tool window (Git, Terminal) at its least: header 40, then the branch pane's seven
/// tool buttons one above the other (30 each, 2 apart, 4 above and below), all whole.
const GIT_WINDOW_MIN_H: f32 = 40.0 + 4.0 + 7.0 * 30.0 + 6.0 * 2.0 + 4.0 + 8.0;

fn tw_header(
    ui: &mut Ui,
    id: (&str, &str),
    left: impl FnOnce(&mut Ui),
    right: impl FnOnce(&mut Ui),
) {
    egui::Panel::top(id)
        .exact_size(40.0)
        .frame(egui::Frame::new().inner_margin(egui::Margin {
            left: w11ui::tokens::INSET_SIDEBAR,
            right: w11ui::tokens::INSET_SIDEBAR,
            top: 0,
            bottom: 0,
        }))
        .show_separator_line(false)
        .show(ui, |ui| {
            ui.horizontal_centered(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                left(ui);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    right(ui)
                });
            });
        });
}

/// What to draw before a tree row's text.
enum RowIcon<'a> {
    None,
    Folder,
    File(&'a str),
    G(G, Color32),
    Paint(T, Color32),
    Node,
}

struct RowOut {
    resp: egui::Response,
    check: bool,
    expander: bool,
}

/// A row of a tree, as IntelliJ's: arrow, check box, icon, text and a weak detail after it.
#[allow(clippy::too_many_arguments)]
fn tree_row(
    ui: &mut Ui,
    depth: usize,
    open: Option<bool>,
    check: Option<Option<bool>>,
    icon: RowIcon<'_>,
    text: &str,
    color: Option<Color32>,
    strong: bool,
    detail: &str,
    selected: bool,
) -> RowOut {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
    let mut out = RowOut {
        check: false,
        expander: false,
        resp,
    };
    if !ui.is_rect_visible(rect) {
        return out;
    }
    // ListRow in content: hover subtle, selected accent tint, radius 6; tree: indent 16,
    // chevron 10 then 6 to the icon (a leaf keeps the chevron's place)
    use w11ui::tokens as tk;
    if selected {
        ui.painter()
            .rect_filled(tk::row_fill_rect(rect), tk::RADIUS_MD, sel_fill(ui));
    } else if out.resp.hovered() {
        ui.painter()
            .rect_filled(tk::row_fill_rect(rect), tk::RADIUS_MD, hover_fill(ui));
    }
    let cy = rect.center().y;
    let mut x = rect.min.x + tk::SPACE_8 + depth as f32 * tk::INDENT_TREE;
    let weak = ui.visuals().weak_text_color();
    if let Some(o) = open {
        let ar = Rect::from_center_size(pos2(x + 5.0, cy), vec2(tk::ICON_XS, tk::ICON_XS));
        let hit = ui.interact(ar.expand(3.0), out.resp.id.with("arrow"), Sense::click());
        icons::paint(
            ui.painter(),
            ar,
            if o {
                Icon::ChevronDown
            } else {
                Icon::ChevronRight
            },
            weak,
        );
        out.expander = hit.clicked();
    }
    x += tk::ICON_XS + tk::SPACE_6;
    if let Some(state) = check {
        let cr = Rect::from_center_size(pos2(x + 8.0, cy), vec2(16.0, 16.0));
        let hit = ui.interact(cr.expand(3.0), out.resp.id.with("check"), Sense::click());
        w11ui::check::paint_box(ui, &hit, cr.min, state);
        out.check = hit.clicked();
        x += 16.0 + tk::SPACE_8;
    }
    let ir = Rect::from_min_size(pos2(x, cy - 8.0), vec2(tk::ICON_MD, tk::ICON_MD));
    let has_icon = !matches!(icon, RowIcon::None);
    match icon {
        RowIcon::None => {}
        RowIcon::Folder => icons::file(ui, ir, icons::FileKind::Folder, ""),
        RowIcon::File(name) => {
            let ext = name
                .rsplit_once('.')
                .map(|(_, e)| e.to_lowercase())
                .unwrap_or_default();
            icons::file(ui, ir, icons::FileKind::Other, &ext)
        }
        RowIcon::G(g, c) => gicons::paint(ui.painter(), ir.shrink(1.0), g, c),
        RowIcon::Paint(t, c) => paint_t(ui.painter(), ir, t, c),
        RowIcon::Node => {
            ui.painter()
                .circle_stroke(ir.center(), 4.0, Stroke::new(1.4, weak));
            ui.painter().line_segment(
                [pos2(ir.min.x, cy), pos2(ir.center().x - 4.0, cy)],
                Stroke::new(1.4, weak),
            );
            ui.painter().line_segment(
                [pos2(ir.center().x + 4.0, cy), pos2(ir.max.x, cy)],
                Stroke::new(1.4, weak),
            );
        }
    }
    if has_icon {
        x += tk::ICON_MD + tk::SPACE_8;
    }
    let mut font = egui::TextStyle::Body.resolve(ui.style());
    if strong {
        font = egui::FontId::new(font.size, egui::FontFamily::Name("bold".into()));
        if !ui.fonts_mut(|f| f.families().contains(&font.family)) {
            font.family = egui::FontFamily::Proportional;
        }
    }
    let fg = color.unwrap_or(if strong {
        ui.visuals().strong_text_color()
    } else {
        ui.visuals().text_color()
    });
    let clip = Rect::from_min_max(
        pos2(x, rect.min.y),
        pos2(rect.max.x - tk::SPACE_8, rect.max.y),
    );
    let p = ui.painter().with_clip_rect(clip);
    let g = p.layout_no_wrap(text.to_owned(), font, fg);
    let w = g.size().x;
    p.galley(pos2(x, cy - g.size().y / 2.0), g, fg);
    if !detail.is_empty() {
        p.text(
            pos2(x + w + tk::SPACE_8, cy),
            egui::Align2::LEFT_CENTER,
            detail,
            egui::FontId::proportional(tk::TEXT_SMALL),
            tk::colors(ui.visuals()).text_secondary,
        );
    }
    out
}

/// Open state of a tree node, kept by egui.
fn node_open(ui: &Ui, id: egui::Id, default: bool) -> bool {
    ui.data(|d| d.get_temp(id)).unwrap_or(default)
}

fn set_open(ui: &Ui, id: egui::Id, v: bool) {
    ui.data_mut(|d| d.insert_temp(id, v));
}

/// A search field with a magnifier, as IntelliJ's.
fn search_field(ui: &mut Ui, text: &mut String, hint: &str, width: f32) -> egui::Response {
    search_field_ex(ui, text, hint, width, 6)
}

fn search_field_ex(
    ui: &mut Ui,
    text: &mut String,
    hint: &str,
    width: f32,
    right: i8,
) -> egui::Response {
    let r = egui::TextEdit::singleline(text)
        .hint_text(hint)
        .desired_width(width)
        .margin(egui::Margin {
            left: 26,
            right,
            top: 4,
            bottom: 4,
        })
        .show(ui);
    w11ui::textinput::field(ui, &r, text);
    let resp = r.response.response.clone();
    let ir = Rect::from_center_size(
        pos2(resp.rect.min.x + 14.0, resp.rect.center().y),
        vec2(14.0, 14.0),
    );
    icons::paint(
        ui.painter(),
        ir,
        Icon::Search,
        ui.visuals().weak_text_color(),
    );
    resp
}

// ---------------------------------------------------------------------------------------------
// The frame

pub fn repo_ui(
    ui: &mut Ui,
    tab: &mut RepoTab,
    out: &mut Vec<UiAct>,
    tools: &mut dyn FnMut(&mut Ui),
) {
    command_bar(ui, tab, out, tools);
    banners(ui, tab, out);
    status_bar(ui, tab);
    stripe(ui, tab);
    let h = ui.available_height();
    // the Commit window keeps room for its tree, message and buttons above the bottom window
    let top = if tab.show_commit { 300.0 } else { 140.0 };
    let fill_c = ui.visuals().panel_fill;
    if tab.show_term {
        // in the Git window's place, with its height
        egui::Panel::bottom(("git_window", &tab.id))
            .resizable(true)
            .default_size((h * 0.45).max(GIT_WINDOW_MIN_H))
            .size_range(GIT_WINDOW_MIN_H..=(h - top).max(GIT_WINDOW_MIN_H))
            .frame(egui::Frame::new().fill(fill_c))
            .show_separator_line(true)
            .show(ui, |ui| {
                let ui = &mut w11ui::chrome::contained(ui); // chỉ người dùng đổi cỡ panel
                fill(ui);
                let root = tab.root.clone();
                let o = tab.term.ui(ui, &root);
                if o.hide {
                    tab.show_term = false;
                }
                if let Some(c) = o.copy {
                    ui.ctx().copy_text(c);
                }
                if let Some(u) = o.open_link {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(u));
                }
            });
    } else if tab.show_git {
        egui::Panel::bottom(("git_window", &tab.id))
            .resizable(true)
            .default_size((h * 0.45).max(GIT_WINDOW_MIN_H))
            .size_range(GIT_WINDOW_MIN_H..=(h - top).max(GIT_WINDOW_MIN_H))
            .frame(egui::Frame::new().fill(fill_c))
            .show_separator_line(true)
            .show(ui, |ui| {
                let ui = &mut w11ui::chrome::contained(ui); // chỉ người dùng đổi cỡ panel
                fill(ui);
                git_window(ui, tab, out)
            });
    }
    if tab.show_commit {
        let min_w = commit_window_min_w(ui);
        egui::Panel::left(("commit_window", &tab.id))
            .resizable(true)
            .default_size(300.0f32.max(min_w))
            .size_range(min_w..=(ui.available_width() * 0.7).max(min_w + 60.0))
            .frame(egui::Frame::new().fill(fill_c))
            .show_separator_line(true)
            .show(ui, |ui| {
                let ui = &mut w11ui::chrome::contained(ui); // chỉ người dùng đổi cỡ panel
                fill(ui);
                commit_window(ui, tab, out)
            });
    }
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(fill_c))
        .show(ui, |ui| editor_area(ui, tab, out));
}

/// The narrowest the Commit window may be: its button row (the longer label of each button,
/// with and without Amend) and the gear never overlap — 8 + button + 8 + button + 8 + 32 + 8.
/// 8 + Amend row 30 + 8 + message (three lines, 64) + 8 + buttons 30 + 8.
const COMMIT_MSG_MIN_H: f32 = 156.0;

fn commit_window_min_w(ui: &Ui) -> f32 {
    use w11ui::tokens as tk;
    let font = egui::TextStyle::Button.resolve(ui.style());
    let w = |key: &str| {
        ui.painter()
            .layout_no_wrap(tr!(key), font.clone(), Color32::WHITE)
            .size()
            .x
            + 2.0 * tk::PAD_BUTTON_X
    };
    let commit = w("commit.commit").max(w("commit.amend_commit"));
    let push = w("commit.commit_push").max(w("commit.amend_push"));
    let side = tk::INSET_SIDEBAR as f32;
    (side + commit + tk::SPACE_8 + push + tk::SPACE_8 + tk::ICON_BUTTON_W + side).ceil()
}

/// The tool window buttons: Commit at the top; Git and Terminal at the bottom.
fn stripe(ui: &mut Ui, tab: &mut RepoTab) {
    egui::Panel::left(("stripe", &tab.id))
        .exact_size(44.0)
        .resizable(false)
        .frame(egui::Frame::new().fill(w11ui::style::title_fill(ui.visuals())))
        .show_separator_line(true)
        .show(ui, |ui| {
            let r = ui.max_rect();
            let button = |ui: &mut Ui, y: f32, on: bool, tip: &str, key: &str| {
                let rect = Rect::from_center_size(pos2(r.center().x, y), vec2(32.0, 32.0));
                let resp = ui
                    .interact(rect, ui.scope_id().with(key), Sense::click())
                    .on_hover_text(tip);
                // OpenGit's stripe button (32 × 32, radius 8); a toggle: on = subtle_selected
                if let Some(f) = w11ui::icons::subtle_fill(ui, &resp, on) {
                    ui.painter().rect_filled(rect, w11ui::tokens::RADIUS_LG, f);
                }
                if resp.has_focus() {
                    w11ui::tokens::paint_focus(ui, rect, w11ui::tokens::RADIUS_LG);
                }
                (rect, resp)
            };
            let fg = ui.visuals().text_color();
            let (rc, c) = button(
                ui,
                r.min.y + 20.0,
                tab.show_commit,
                &format!("{} (Alt+0)", tr!("tw.commit")),
                "commit",
            );
            gicons::paint_color(
                ui.painter(),
                Rect::from_center_size(
                    rc.center(),
                    vec2(w11ui::tokens::ICON_NAV, w11ui::tokens::ICON_NAV),
                ),
                G::Changes,
                gicons::accent(ui, G::Fetch),
                ui.visuals().dark_mode,
            );
            let n = tab.change_count();
            if n > 0 {
                // a small pill in the button's top-right corner, inside it
                let text = if n > 99 { "99+".into() } else { n.to_string() };
                // number badge (Badge): 16 high, round, ground `accent_tint`, strong text
                let bc = w11ui::tokens::colors(ui.visuals());
                let g = ui.painter().layout_no_wrap(
                    text,
                    egui::FontId::proportional(w11ui::tokens::TEXT_CAPTION),
                    bc.text_strong,
                );
                let h = w11ui::tokens::SELECTION_PILL_H;
                let w = (g.size().x + 8.0).max(h);
                let pill =
                    Rect::from_min_size(pos2(rc.max.x - w + 2.0, rc.min.y - 2.0), vec2(w, h));
                ui.painter().rect_filled(pill, h / 2.0, bc.accent_tint);
                ui.painter().galley(
                    pos2(
                        pill.center().x - g.size().x / 2.0,
                        pill.center().y - g.size().y / 2.0,
                    ),
                    g,
                    bc.text_strong,
                );
            }
            if c.clicked() {
                tab.show_commit = !tab.show_commit;
            }
            let (rg, g) = button(ui, r.max.y - 56.0, tab.show_git, "Git (Alt+9)", "git");
            gicons::paint_color(
                ui.painter(),
                Rect::from_center_size(
                    rg.center(),
                    vec2(w11ui::tokens::ICON_NAV, w11ui::tokens::ICON_NAV),
                ),
                G::Branch,
                gicons::accent(ui, G::Branch),
                ui.visuals().dark_mode,
            );
            if g.clicked() {
                tab.show_git = !tab.show_git;
                tab.show_term = false;
                if tab.show_git && tab.git_tab == View::History && !tab.log_loaded {
                    tab.load_log();
                }
            }
            let (rt, t) = button(
                ui,
                r.max.y - 22.0,
                tab.show_term,
                &format!("{} (Alt+F12)", tr!("tw.terminal")),
                "term",
            );
            icons::paint_color(
                ui.painter(),
                Rect::from_center_size(
                    rt.center(),
                    vec2(w11ui::tokens::ICON_NAV, w11ui::tokens::ICON_NAV),
                ),
                Icon::Terminal,
                fg,
                ui.visuals().dark_mode,
            );
            if t.clicked() {
                crate::views::toggle_terminal(tab);
            }
        });
}

/// The repository, and the folders and file of what the editor shows; what is running.
fn status_bar(ui: &mut Ui, tab: &mut RepoTab) {
    w11ui::chrome::status_bar(ui, ("status_bar", &tab.id), |ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let weak = ui.visuals().weak_text_color();
        let crumb = |ui: &mut Ui, folder: bool, text: &str| {
            let (r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
            if folder {
                icons::file(ui, r, icons::FileKind::Folder, "");
            } else {
                let ext = text
                    .rsplit_once('.')
                    .map(|(_, e)| e.to_lowercase())
                    .unwrap_or_default();
                icons::file(ui, r, icons::FileKind::Other, &ext);
            }
            ui.label(RichText::new(text).color(weak));
        };
        crumb(ui, true, &tab.name);
        let path = match &tab.diff_key {
            Some(DiffKey::Work { path, .. })
            | Some(DiffKey::Commit { path, .. })
            | Some(DiffKey::Range { path, .. }) => Some(path.clone()),
            _ => None,
        };
        if let Some(p) = path {
            let parts: Vec<&str> = p.split('/').collect();
            for (i, part) in parts.iter().enumerate() {
                ui.label(RichText::new("›").color(weak));
                crumb(ui, i + 1 < parts.len(), part);
            }
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if let Some(b) = &tab.busy {
                let pct = crate::jobs::busy_in(&tab.root)
                    .and_then(|j| j.percent())
                    .map(|p| format!(" {}%", (p * 100.0).floor() as u32))
                    .unwrap_or_default();
                ui.label(RichText::new(format!("{b}{pct}")).color(weak));
                ui.add(egui::Spinner::new().size(w11ui::tokens::ICON_SM));
            } else if let Some((n, _)) = &tab.notice {
                ui.label(RichText::new(format!("✓ {n}")).color(weak));
            }
        });
    });
}

// ---------------------------------------------------------------------------------------------
// Commit window

fn commit_window(ui: &mut Ui, tab: &mut RepoTab, out: &mut Vec<UiAct>) {
    let id = tab.id.clone();
    let stashes = tab.refs.stashes.len();
    tw_header(
        ui,
        ("commit_head", &id),
        |ui| {
            if header_tab(ui, &tr!("tw.commit"), tab.commit_tab != View::Stashes).clicked() {
                tab.commit_tab = View::Changes;
            }
            let label = if stashes > 0 {
                format!("{}  {stashes}", tr!("tw.stash"))
            } else {
                tr!("tw.stash")
            };
            if header_tab(ui, &label, tab.commit_tab == View::Stashes).clicked() {
                tab.commit_tab = View::Stashes;
            }
        },
        |_| {},
    );
    if tab.commit_tab == View::Stashes {
        stash_tab(ui, tab, out);
        return;
    }
    let h = ui.available_height();
    egui::Panel::bottom(("commit_message", &tab.id))
        .resizable(true)
        .default_size((h * 0.38).max(180.0))
        // the least: the Amend row, three lines of message and the button row, all whole
        .size_range(COMMIT_MSG_MIN_H..=(h - 90.0).max(COMMIT_MSG_MIN_H + 10.0))
        .frame(egui::Frame::new().inner_margin(egui::Margin::same(w11ui::tokens::INSET_SIDEBAR)))
        .show_separator_line(true)
        .show(ui, |ui| {
            let ui = &mut w11ui::chrome::contained(ui); // chỉ người dùng đổi cỡ panel
            fill(ui);
            commit_panel(ui, tab, out)
        });
    egui::CentralPanel::default()
        .frame(egui::Frame::new())
        .show(ui, |ui| commit_tree(ui, tab, out));
}

fn group_by_dir_id() -> egui::Id {
    egui::Id::NULL.with("wgit_commit_group_by_dir")
}

/// IntelliJ's commit tree: Merge Conflicts, Changes and Unversioned Files, each file with a
/// check box; checked files are committed.
fn commit_tree(ui: &mut Ui, tab: &mut RepoTab, out: &mut Vec<UiAct>) {
    let files: Vec<FileEntry> = tab.files().cloned().collect();
    let sel = tab.sel_file.as_ref().map(|(p, _)| p.clone());
    let by_dir: bool = ui.data_mut(|d| *d.get_persisted_mut_or(group_by_dir_id(), false));
    let tid = tab.id.clone();
    let open_id = |key: &str| egui::Id::NULL.with(("commit_node", tid.clone(), key.to_owned()));
    let mut select: Option<(String, bool)> = None;
    let mut set: Vec<(String, bool)> = vec![];
    let mut all_open: Option<bool> = None;
    // toolbar
    toolbar(ui, |ui| {
        if tool(ui, T::Refresh, &tr!("bar.refresh"), true).clicked() {
            tab.refresh();
        }
        let checked: Vec<FileEntry> = files
            .iter()
            .filter(|f| f.kind != Kind::Conflict && tab.checked(f))
            .cloned()
            .collect();
        if tool(
            ui,
            T::Undo,
            &tr!("changes.rollback_checked"),
            !checked.is_empty(),
        )
        .clicked()
        {
            out.push(UiAct::Git(GitAct::Discard(checked)));
        }
        if tool(ui, T::Pull, &tr!("bar.update_project"), tab.busy.is_none()).clicked() {
            out.push(UiAct::Git(GitAct::Pull { rebase: false }));
        }
        let eye = tool(ui, T::Eye, &tr!("tw.view_options"), true);
        egui::Popup::menu(&eye).show(|ui| {
            ctxmenu::begin(ui);
            ui.label(
                RichText::new(tr!("tw.group_by"))
                    .small()
                    .color(ui.visuals().weak_text_color()),
            );
            let mark = if by_dir { Some(Icon::Check) } else { None };
            if ctxmenu::item(ui, mark, &tr!("tw.directory"), "", true).clicked() {
                ui.data_mut(|d| d.insert_persisted(group_by_dir_id(), !by_dir));
                ui.close();
            }
        });
        tool_sep(ui);
        if tool(ui, T::Locate, &tr!("tw.select_opened"), true).clicked()
            && let Some(DiffKey::Work { path, .. }) = &tab.diff_key
        {
            tab.sel_file = Some((path.clone(), false));
        }
        if tool(ui, T::ExpandAll, &tr!("tw.expand_all"), true).clicked() {
            all_open = Some(true);
        }
        if tool(ui, T::CollapseAll, &tr!("tw.collapse_all"), true).clicked() {
            all_open = Some(false);
        }
    });
    let mut keys_seen: Vec<egui::Id> = vec![];
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            if files.is_empty() {
                ui.add_space(16.0);
                ui.vertical_centered(|ui| {
                    ui.label(
                        RichText::new(if tab.status.is_none() {
                            tr!("changes.loading")
                        } else {
                            tr!("changes.no_changes")
                        })
                        .color(ui.visuals().weak_text_color()),
                    )
                });
                return;
            }
            for (key, title, kind, default_open) in [
                (
                    "conflicts",
                    tr!("changes.conflicts_node"),
                    Kind::Conflict,
                    true,
                ),
                ("changes", tr!("changes.changes_node"), Kind::Changed, true),
                (
                    "unversioned",
                    tr!("changes.unversioned"),
                    Kind::Untracked,
                    false,
                ),
            ] {
                let group: Vec<&FileEntry> = files.iter().filter(|f| f.kind == kind).collect();
                if group.is_empty() {
                    continue;
                }
                let states: Vec<Option<bool>> = group.iter().map(|f| tab.check_state(f)).collect();
                let gid = open_id(key);
                keys_seen.push(gid);
                let open = node_open(ui, gid, default_open);
                let n = if group.len() == 1 {
                    tr!("log.one_file")
                } else {
                    tr!("log.n_files", n = group.len())
                };
                let r = tree_row(
                    ui,
                    0,
                    Some(open),
                    Some(tri_opt(&states)),
                    RowIcon::None,
                    &title,
                    None,
                    true,
                    &n,
                    false,
                );
                if r.check {
                    let to = tri_opt(&states) != Some(true);
                    set.extend(group.iter().map(|f| (f.path.clone(), to)));
                }
                if r.expander || r.resp.double_clicked() {
                    set_open(ui, gid, !open);
                }
                if !open {
                    continue;
                }
                let paths: Vec<&str> = group.iter().map(|f| f.path.as_str()).collect();
                let blocks: Vec<(String, Vec<usize>)> = if by_dir {
                    dir_groups(&paths)
                } else {
                    vec![(String::new(), (0..group.len()).collect())]
                };
                for (dir, idx) in blocks {
                    let mut depth = 1;
                    if !dir.is_empty() {
                        let did = open_id(&format!("{key}/{dir}"));
                        keys_seen.push(did);
                        let open = node_open(ui, did, true);
                        let st: Vec<Option<bool>> = idx.iter().map(|&i| states[i]).collect();
                        let n = if idx.len() == 1 {
                            tr!("log.one_file")
                        } else {
                            tr!("log.n_files", n = idx.len())
                        };
                        let r = tree_row(
                            ui,
                            1,
                            Some(open),
                            Some(tri_opt(&st)),
                            RowIcon::Folder,
                            &dir,
                            None,
                            false,
                            &n,
                            false,
                        );
                        if r.check {
                            let to = tri_opt(&st) != Some(true);
                            set.extend(idx.iter().map(|&i| (group[i].path.clone(), to)));
                        }
                        if r.expander || r.resp.double_clicked() {
                            set_open(ui, did, !open);
                        }
                        if !open {
                            continue;
                        }
                        depth = 2;
                    }
                    for i in idx {
                        let f = group[i];
                        let (fdir, name) = match f.path.rsplit_once('/') {
                            Some((d, n)) => (d, n),
                            None => ("", f.path.as_str()),
                        };
                        let detail = match (&f.orig, by_dir) {
                            (Some(o), _) => tr!("changes.from", path = o),
                            (None, false) => fdir.to_owned(),
                            (None, true) => String::new(),
                        };
                        let r = tree_row(
                            ui,
                            depth,
                            None,
                            Some(states[i]),
                            RowIcon::File(name),
                            name,
                            Some(vcs_color(ui, f)),
                            false,
                            &detail,
                            sel.as_deref() == Some(&f.path),
                        );
                        let resp = r.resp.on_hover_text(&f.path);
                        if r.check {
                            set.push((f.path.clone(), states[i] != Some(true)));
                        } else if resp.double_clicked() {
                            if f.kind == Kind::Conflict {
                                out.push(UiAct::Merge(f.path.clone()));
                            } else {
                                select = Some((f.path.clone(), true));
                            }
                        } else if resp.clicked() {
                            select = Some((f.path.clone(), false));
                        }
                        resp.context_menu(|ui| {
                            if select.is_none() && sel.as_deref() != Some(&f.path) {
                                select = Some((f.path.clone(), false));
                            }
                            change_menu(ui, tab, f, out)
                        });
                    }
                }
            }
        });
    if let Some(v) = all_open {
        for k in keys_seen {
            set_open(ui, k, v);
        }
    }
    for (p, v) in set {
        tab.set_checked(&p, v);
    }
    // keys of the tree: space toggles the selected file, Enter / F4 / Ctrl+D open it
    let typing = ui.memory(|m| m.focused().is_some());
    if !typing && let Some(p) = sel.clone() {
        let (space, enter, f4, ctrl_d) = ui.input_mut(|i| {
            (
                i.consume_key(egui::Modifiers::NONE, egui::Key::Space),
                i.consume_key(egui::Modifiers::NONE, egui::Key::Enter),
                i.consume_key(egui::Modifiers::NONE, egui::Key::F4),
                i.consume_key(egui::Modifiers::COMMAND, egui::Key::D),
            )
        });
        if let Some(f) = files.iter().find(|f| f.path == p) {
            if space {
                let v = tab.check_state(f) == Some(true);
                tab.set_checked(&p, !v);
            }
            if enter || ctrl_d {
                select = Some((p.clone(), true));
            }
            if f4 {
                out.push(UiAct::Open(tab.root.join(&p)));
            }
        }
    }
    if let Some((p, pin)) = select {
        tab.select_file(&p, false);
        if pin {
            tab.pin_diff();
        }
    }
}

/// A parent's check box from its children's: all, none or some.
fn tri_opt(v: &[Option<bool>]) -> Option<bool> {
    if v.iter().all(|b| *b == Some(true)) {
        Some(true)
    } else if v.iter().all(|b| *b == Some(false)) {
        Some(false)
    } else {
        None
    }
}

/// The menu of a file in the commit tree, in OpenGit's order.
fn change_menu(ui: &mut Ui, tab: &RepoTab, f: &FileEntry, out: &mut Vec<UiAct>) {
    ctxmenu::begin(ui);
    let full = tab.root.join(&f.path);
    let untracked = f.kind == Kind::Untracked;
    if ctxmenu::item(ui, Some(Icon::Eye), &tr!("menu.show_diff"), "Ctrl+D", true).clicked() {
        out.push(UiAct::ShowDiff(f.path.clone()));
        ui.close();
    }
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
    if f.kind == Kind::Conflict
        && ctxmenu::item(ui, None, &tr!("menu.resolve_conflicts"), "", true).clicked()
    {
        out.push(UiAct::Merge(f.path.clone()));
        ui.close();
    }
    if f.kind == Kind::Conflict {
        if ctxmenu::item(ui, None, &tr!("menu.accept_ours"), "", true).clicked() {
            out.push(UiAct::Git(GitAct::Ours(vec![f.path.clone()])));
            ui.close();
        }
        if ctxmenu::item(ui, None, &tr!("menu.accept_theirs"), "", true).clicked() {
            out.push(UiAct::Git(GitAct::Theirs(vec![f.path.clone()])));
            ui.close();
        }
        if ctxmenu::item(ui, None, &tr!("menu.mark_resolved"), "", true).clicked() {
            out.push(UiAct::Git(GitAct::Resolved(f.path.clone())));
            ui.close();
        }
        ctxmenu::separator(ui);
    }
    let label = if untracked {
        tr!("menu.delete_file")
    } else {
        tr!("menu.rollback")
    };
    if ctxmenu::item(ui, None, &label, "", true).clicked() {
        out.push(UiAct::Git(GitAct::Discard(vec![f.clone()])));
        ui.close();
    }
    if untracked {
        if ctxmenu::item(ui, Some(Icon::Plus), &tr!("menu.add_to_git"), "", true).clicked() {
            out.push(UiAct::Git(GitAct::Stage(vec![f.path.clone()])));
            ui.close();
        }
        if ctxmenu::item(ui, None, &tr!("menu.add_to_gitignore"), "", true).clicked() {
            out.push(UiAct::Git(GitAct::Ignore(f.path.clone())));
            ui.close();
        }
    }
    if ctxmenu::item(
        ui,
        Some(Icon::Plus),
        &tr!("menu.stage"),
        "",
        f.unstaged() && f.kind != Kind::Conflict,
    )
    .clicked()
    {
        out.push(UiAct::Git(GitAct::Stage(vec![f.path.clone()])));
        ui.close();
    }
    if ctxmenu::item(ui, None, &tr!("menu.unstage"), "", f.staged()).clicked() {
        out.push(UiAct::Git(GitAct::Unstage(vec![f.path.clone()])));
        ui.close();
    }
    ctxmenu::separator(ui);
    if ctxmenu::item(ui, None, &tr!("menu.create_patch_local"), "", true).clicked() {
        out.push(UiAct::ChangesPatch {
            files: vec![(f.path.clone(), untracked)],
            copy: false,
        });
        ui.close();
    }
    ctxmenu::separator(ui);
    if ctxmenu::item(ui, None, &tr!("menu.show_history"), "", !untracked).clicked() {
        out.push(UiAct::FileHistory(Some(f.path.clone())));
        ui.close();
    }
    if ctxmenu::item(
        ui,
        None,
        &tr!("menu.annotate"),
        "",
        !untracked && full.exists(),
    )
    .clicked()
    {
        out.push(UiAct::Blame {
            rev: None,
            path: f.path.clone(),
        });
        ui.close();
    }
    ctxmenu::separator(ui);
    if ctxmenu::item(ui, None, &tr!("menu.show_in_folder"), "", true).clicked() {
        out.push(UiAct::ShowInFolder(full.clone()));
        ui.close();
    }
    if ctxmenu::item(ui, Some(Icon::Copy), &tr!("menu.copy_path"), "", true).clicked() {
        out.push(UiAct::Copy(f.path.clone()));
        ui.close();
    }
}

/// Amend, the message, Commit / Commit and Push… and the commit options.
fn commit_panel(ui: &mut Ui, tab: &mut RepoTab, out: &mut Vec<UiAct>) {
    let merging = tab.status.as_ref().is_some_and(|s| s.in_progress.is_some());
    let checked: Vec<FileEntry> = tab
        .files()
        .filter(|f| f.kind != Kind::Conflict && tab.checked(f))
        .cloned()
        .collect();
    let by_check = !merging;
    let any = tab.change_count() > 0;
    ui.horizontal(|ui| {
        ui.set_height(w11ui::tokens::CONTROL_H);
        let mut amend = tab.amend;
        if w11ui::check::checkbox(ui, &mut amend, tr!("commit.amend")).changed() {
            tab.set_amend(amend);
        }
    });
    ui.add_space(w11ui::tokens::SPACE_8 - ui.spacing().item_spacing.y);
    // the button row under the field: 8 apart, a control high. It must add up exactly to what
    // is left, or the panel grows by the difference every frame.
    let gap = w11ui::tokens::SPACE_8;
    let buttons_h = gap + w11ui::tokens::CONTROL_H;
    let h = (ui.available_height() - buttons_h).floor().max(0.0);
    // The field's frame sits outside the scroll area, so a long message scrolls inside a frame
    // that stays whole (TextInput: border 1, stroke_field; focus: the selection stroke).
    let v = ui.visuals().clone();
    let rect = egui::Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), h));
    let focused = ui.memory(|m| m.has_focus(message_id()));
    let border = if focused {
        v.selection.stroke.color
    } else if ui.rect_contains_pointer(rect) {
        v.widgets.hovered.bg_stroke.color
    } else {
        v.widgets.inactive.bg_stroke.color
    };
    let inner_h = (h - 2.0).max(0.0);
    let resp = egui::Frame::new()
        .fill(v.text_edit_bg_color())
        .stroke(Stroke::new(1.0, border))
        .corner_radius(v.widgets.inactive.corner_radius)
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("commit_message_scroll")
                .max_height(inner_h)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    egui::TextEdit::multiline(&mut tab.message)
                        .id(message_id())
                        .hint_text(tr!("commit.message"))
                        .desired_width(f32::INFINITY)
                        .desired_rows(1)
                        .frame(egui::Frame::new().inner_margin(egui::Margin::symmetric(11, 7)))
                        .min_size(vec2(0.0, inner_h))
                        .lock_focus(true)
                        .show(ui)
                })
                .inner
        })
        .inner;
    w11ui::textinput::field(ui, &resp, &tab.message);
    if resp.response.has_focus() {
        ui.ctx().data_mut(|d| d.insert_temp(multiline_id(), true));
    }
    let ctrl_enter = resp.response.has_focus()
        && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter));
    let can = tab.busy.is_none()
        && !tab.message.trim().is_empty()
        && (if by_check { !checked.is_empty() } else { any } || tab.amend)
        && tab.status.as_ref().is_some_and(|s| {
            s.in_progress.is_none() || s.files.iter().all(|f| f.kind != Kind::Conflict)
        });
    ui.add_space(gap - ui.spacing().item_spacing.y);
    ui.horizontal(|ui| {
        ui.set_height(w11ui::tokens::CONTROL_H);
        let label = if tab.amend {
            tr!("commit.amend_commit")
        } else {
            tr!("commit.commit")
        };
        let primary = w11ui::button::primary_if(can, label);
        if ui
            .add_enabled(can, primary)
            .on_hover_text("Ctrl+Enter")
            .clicked()
            || (can && ctrl_enter)
        {
            out.push(UiAct::Git(commit_act(
                by_check,
                &checked,
                &tab.excluded_blocks,
                false,
            )));
        }
        let push = if tab.amend {
            tr!("commit.amend_push")
        } else {
            tr!("commit.commit_push")
        };
        if ui.add_enabled(can, w11ui::button::standard(push)).clicked() {
            out.push(UiAct::Git(commit_act(
                by_check,
                &checked,
                &tab.excluded_blocks,
                true,
            )));
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let g = tool(ui, T::Gear, &tr!("commit.options"), true);
            egui::Popup::menu(&g)
                .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
                .show(|ui| {
                    ui.set_min_width(240.0);
                    ui.label(RichText::new(tr!("commit.options")).strong());
                    ui.add_space(4.0);
                    w11ui::check::checkbox(ui, &mut tab.signoff, tr!("commit.signoff"));
                    w11ui::check::checkbox(ui, &mut tab.run_hooks, tr!("commit.hooks"))
                        .on_hover_text(tr!("commit.hooks_tip"));
                    if !tab.identity.trim().is_empty() && tab.identity.trim() != "<>" {
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(tr!("commit.as", who = tab.identity))
                                .small()
                                .color(ui.visuals().weak_text_color()),
                        );
                    }
                });
        });
    });
}

/// The Stash tab: the stashes, and the files of the selected one.
fn stash_tab(ui: &mut Ui, tab: &mut RepoTab, out: &mut Vec<UiAct>) {
    let stashes = tab.refs.stashes.clone();
    let sel = tab.sel_stash;
    let idle = tab.busy.is_none();
    toolbar(ui, |ui| {
        if tool(ui, T::Refresh, &tr!("bar.refresh"), true).clicked() {
            tab.refresh();
        }
        if tool(ui, T::Plus, &tr!("stash.new"), idle).clicked() {
            out.push(UiAct::Stash);
        }
        let on = sel.is_some() && idle;
        if tool(ui, T::Check, &tr!("stash.apply"), on).clicked()
            && let Some(i) = sel
        {
            out.push(UiAct::Git(GitAct::StashApply {
                index: i,
                pop: false,
            }));
        }
        if tool(ui, T::Undo, &tr!("stash.pop"), on).clicked()
            && let Some(i) = sel
        {
            out.push(UiAct::Git(GitAct::StashApply {
                index: i,
                pop: true,
            }));
        }
        if tool(ui, T::Delete, &tr!("stash.drop"), on).clicked()
            && let Some(i) = sel
        {
            out.push(UiAct::Git(GitAct::StashDrop(i)));
        }
    });
    let mut pick = None;
    let mut pick_file: Option<Option<usize>> = None;
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            if stashes.is_empty() {
                ui.add_space(16.0);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new(tr!("stash.none")).color(ui.visuals().weak_text_color()))
                });
            }
            for s in &stashes {
                let on = sel == Some(s.index);
                let r = tree_row(
                    ui,
                    0,
                    Some(on),
                    None,
                    RowIcon::G(G::Stash, gicons::accent(ui, G::Stash)),
                    &s.message,
                    None,
                    false,
                    &format_time(s.time),
                    on && tab.sel_stash_file.is_none(),
                );
                if r.resp.clicked() || r.expander {
                    pick = Some(s.index);
                }
                let i = s.index;
                r.resp.context_menu(|ui| {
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
                    if ctxmenu::item(ui, Some(Icon::Plus), &tr!("stash.branch"), "", true).clicked()
                    {
                        out.push(UiAct::StashBranch(i));
                        ui.close();
                    }
                    ctxmenu::separator(ui);
                    if ctxmenu::item(ui, Some(Icon::Delete), &tr!("stash.drop"), "", true).clicked()
                    {
                        out.push(UiAct::Git(GitAct::StashDrop(i)));
                        ui.close();
                    }
                });
                if !on {
                    continue;
                }
                for (k, (c, rev)) in tab.stash_files.iter().enumerate() {
                    let name = c.path.rsplit('/').next().unwrap_or(&c.path);
                    let dir = c.path.rsplit_once('/').map(|(d, _)| d).unwrap_or("");
                    let r = tree_row(
                        ui,
                        1,
                        None,
                        None,
                        RowIcon::File(name),
                        name,
                        Some(change_color(ui, c.status)),
                        false,
                        dir,
                        tab.sel_stash_file == Some(k),
                    );
                    if r.resp.clicked() {
                        pick_file = Some(Some(k));
                    }
                    r.resp.context_menu(|ui| {
                        ctxmenu::begin(ui);
                        let now = (c.status != 'D').then(|| rev.clone());
                        get_file_items(ui, tab, &c.path, now, None, out);
                        ctxmenu::separator(ui);
                        if ctxmenu::item(ui, Some(Icon::Copy), &tr!("menu.copy_path"), "", true)
                            .clicked()
                        {
                            out.push(UiAct::Copy(c.path.clone()));
                            ui.close();
                        }
                    });
                }
            }
        });
    if let Some(i) = pick {
        if sel == Some(i) {
            tab.select_stash_file(None);
        } else {
            tab.select_stash(i);
        }
    }
    if let Some(p) = pick_file {
        tab.select_stash_file(p);
    }
}

// ---------------------------------------------------------------------------------------------
// Git window

fn git_window(ui: &mut Ui, tab: &mut RepoTab, out: &mut Vec<UiAct>) {
    let id = tab.id.clone();
    tw_header(
        ui,
        ("git_head", &id),
        |ui| {
            ui.label(RichText::new("Git").strong());
            ui.add_space(4.0);
            for (v, label) in [
                (View::History, tr!("tw.log")),
                (View::Console, tr!("tw.console")),
                (View::Worktrees, tr!("tw.worktrees")),
            ] {
                if header_tab(ui, &label, tab.git_tab == v).clicked() {
                    tab.git_tab = v;
                    if v == View::History && !tab.log_loaded {
                        tab.load_log();
                    }
                    if v == View::Worktrees {
                        tab.worktree_list = None;
                    }
                }
            }
        },
        |_| {},
    );
    match tab.git_tab {
        View::Console => console_view(ui, tab),
        View::Worktrees => worktrees_tab(ui, tab, out),
        _ => log_tab(ui, tab, out),
    }
}

fn show_branches_id() -> egui::Id {
    egui::Id::NULL.with("wgit_log_show_branches")
}

/// IntelliJ's log: branches | filters and commits | the selected commit's files and message.
fn log_tab(ui: &mut Ui, tab: &mut RepoTab, out: &mut Vec<UiAct>) {
    if !tab.log_loaded && !tab.log_loading {
        tab.load_log();
    }
    tab.load_authors();
    let w = ui.available_width();
    let show_branches: bool = ui.data_mut(|d| *d.get_persisted_mut_or(show_branches_id(), true));
    if show_branches {
        egui::Panel::left(("log_branches", &tab.id))
            .resizable(true)
            .default_size((w * 0.18).max(200.0))
            .size_range(150.0..=(w * 0.5).max(200.0))
            .frame(egui::Frame::new())
            .show_separator_line(true)
            .show(ui, |ui| {
                let ui = &mut w11ui::chrome::contained(ui); // chỉ người dùng đổi cỡ panel
                fill(ui);
                branches_panel(ui, tab, out)
            });
    }
    egui::Panel::right(("log_details", &tab.id))
        .resizable(true)
        .default_size((w * 0.28).max(260.0))
        .size_range(200.0..=(w * 0.6).max(260.0))
        .frame(egui::Frame::new())
        .show_separator_line(true)
        .show(ui, |ui| {
            let ui = &mut w11ui::chrome::contained(ui); // chỉ người dùng đổi cỡ panel
            fill(ui);
            details_panel(ui, tab, out)
        });
    egui::CentralPanel::default()
        .frame(egui::Frame::new())
        .show(ui, |ui| {
            filter_bar(ui, tab, out, show_branches);
            commit_list(ui, tab, out)
        });
}

/// Text or hash, Branch, User, Date, Paths; on the right go to, view options, refresh.
fn filter_bar(ui: &mut Ui, tab: &mut RepoTab, out: &mut Vec<UiAct>, show_branches: bool) {
    use w11ui::tokens as tk;
    let row = vec2(ui.available_width(), tk::TOOLBAR_H);
    ui.allocate_ui_with_layout(row, Layout::right_to_left(Align::Center), |ui| {
        // right side first (rule "Khoảng cách" §5): the filters get what is left and never
        // run under the buttons
        ui.add_space(tk::INSET_SIDEBAR as f32);
        ui.spacing_mut().item_spacing.x = tk::SPACE_2;
        let mut reload_right = false;
        if tool(ui, T::Search, &tr!("log.go_to"), true).clicked() {
            out.push(UiAct::GoToPrompt);
        }
        if view_options(ui, tab) {
            reload_right = true;
        }
        if tool(ui, T::Refresh, &tr!("bar.refresh"), true).clicked() {
            reload_right = true;
        }
        if tab.log_loading {
            ui.add(egui::Spinner::new().size(tk::ICON_SM));
        }
        if reload_right {
            tab.load_log();
        }
        ui.add_space(tk::SPACE_8);
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            ui.set_clip_rect(ui.max_rect().intersect(ui.clip_rect()));
            ui.add_space(tk::INSET_SIDEBAR as f32);
            ui.spacing_mut().item_spacing.x = tk::SPACE_8;
            if !show_branches && tool(ui, T::Right, &tr!("log.show_branches"), true).clicked() {
                ui.data_mut(|d| d.insert_persisted(show_branches_id(), true));
            }
            let mut reload = false;
            // the field takes what the filters leave (their width from the last frame)
            let filters_id = ui.scope_id().with("log_filters_w");
            let filters_w: f32 = ui.data(|d| d.get_temp(filters_id)).unwrap_or(360.0);
            let w = (ui.available_width() - filters_w - tk::SPACE_8).clamp(120.0, 320.0);
            let r = search_field_ex(ui, &mut tab.log_filter, &tr!("log.text_or_hash"), w, 50);
            if r.changed() {
                tab.log_typed = Some(std::time::Instant::now());
            }
            if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                tab.log_typed = None;
                reload = true;
            }
            // .* and Cc sit inside the field, at its right end
            let toggles = Rect::from_min_max(
                pos2(r.rect.max.x - 46.0, r.rect.center().y - 10.0),
                pos2(r.rect.max.x - 2.0, r.rect.center().y + 10.0),
            );
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(toggles)
                    .layout(Layout::left_to_right(Align::Center)),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    if toggle(ui, &mut tab.log_regex, ".*", &tr!("log.regex")) {
                        reload = !tab.log_filter.trim().is_empty();
                    }
                    if toggle(ui, &mut tab.log_case, "Cc", &tr!("log.match_case")) {
                        reload = !tab.log_filter.trim().is_empty();
                    }
                },
            );
            let x0 = ui.cursor().min.x;
            branch_filter(ui, tab);
            reload |= author_filter(ui, tab);
            reload |= date_filter(ui, tab);
            reload |= path_filter(ui, tab, out);
            let used = ui.cursor().min.x - x0;
            if (used - filters_w).abs() > 0.5 {
                ui.data_mut(|d| d.insert_temp(filters_id, used));
                ui.ctx().request_repaint();
            }
            if reload {
                tab.load_log();
            }
        });
    });
    ui.painter().hline(
        ui.min_rect().x_range(),
        ui.min_rect().max.y,
        Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color),
    );
}

/// "Branch": which branches the log shows (none = all).
fn branch_filter(ui: &mut Ui, tab: &mut RepoTab) {
    let mut pick: Option<Option<String>> = None;
    let text = match &tab.log_branch {
        Some(b) => format!("{}: {b}", tr!("log.f_branch")),
        None => tr!("log.f_branch"),
    };
    let (r, cleared) = filter_button(ui, &text, tab.log_branch.is_some());
    if cleared {
        pick = Some(None);
    }
    egui::Popup::menu(&r)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.set_min_width(220.0);
            egui::ScrollArea::vertical()
                .max_height(420.0)
                .show(ui, |ui| {
                    if w11ui::check::option(ui, tab.log_branch.as_deref() == Some("HEAD"), "HEAD")
                        .clicked()
                    {
                        pick = Some(Some("HEAD".into()));
                    }
                    ui.separator();
                    for b in &tab.refs.branches {
                        if b.name.ends_with("/HEAD") {
                            continue;
                        }
                        if w11ui::check::option(
                            ui,
                            tab.log_branch.as_deref() == Some(b.name.as_str()),
                            &b.name,
                        )
                        .clicked()
                        {
                            pick = Some(Some(b.name.clone()));
                        }
                    }
                });
        });
    if let Some(p) = pick {
        show_branch(tab, p);
    }
}

/// A node of the log's branch tree.
enum BNode {
    Head,
    Group {
        key: String,
        label: String,
        open: bool,
        children: Vec<BNode>,
    },
    Branch {
        label: String,
        b: crate::git::Branch,
    },
    Tag(String),
}

fn favorite(name: &str) -> bool {
    let short = name.rsplit('/').next().unwrap_or(name);
    matches!(short, "main" | "master")
}

/// Branches under a prefix tree: the current one, favourites, folders, the rest.
fn branch_level(items: Vec<(String, crate::git::Branch)>, key: &str, q: &str) -> Vec<BNode> {
    let mut folders: Vec<(String, Vec<(String, crate::git::Branch)>)> = vec![];
    let mut leaves = vec![];
    for (rest, b) in items {
        match rest.split_once('/') {
            Some((seg, tail)) if !tail.is_empty() => {
                match folders.iter_mut().find(|(s, _)| s == seg) {
                    Some((_, l)) => l.push((tail.to_owned(), b)),
                    None => folders.push((seg.to_owned(), vec![(tail.to_owned(), b)])),
                }
            }
            _ => leaves.push((rest, b)),
        }
    }
    folders.sort_by(|a, b| a.0.cmp(&b.0));
    leaves.sort_by(|a, b| a.0.cmp(&b.0));
    let rank = |b: &crate::git::Branch| {
        if b.head {
            0
        } else if favorite(&b.name) {
            1
        } else {
            2
        }
    };
    let mut out: Vec<BNode> = leaves
        .iter()
        .filter(|(_, b)| rank(b) < 2)
        .map(|(l, b)| BNode::Branch {
            label: l.clone(),
            b: b.clone(),
        })
        .collect();
    out.sort_by_key(|n| match n {
        BNode::Branch { b, .. } => rank(b),
        _ => 3,
    });
    for (seg, list) in folders {
        let k = format!("{key}/{seg}");
        let has_head = list.iter().any(|(_, b)| b.head);
        out.push(BNode::Group {
            open: has_head || !q.is_empty(),
            children: branch_level(list, &k, q),
            key: k,
            label: seg,
        });
    }
    out.extend(
        leaves
            .into_iter()
            .filter(|(_, b)| rank(b) == 2)
            .map(|(l, b)| BNode::Branch { label: l, b }),
    );
    out
}

fn branch_nodes(tab: &RepoTab, q: &str) -> Vec<BNode> {
    let ql = q.to_lowercase();
    let hit = |s: &str| ql.is_empty() || s.to_lowercase().contains(&ql);
    let mut out = vec![];
    if ql.is_empty() {
        out.push(BNode::Head);
    }
    let local: Vec<(String, crate::git::Branch)> = tab
        .refs
        .local()
        .filter(|b| hit(&b.name))
        .map(|b| (b.name.clone(), b.clone()))
        .collect();
    if !local.is_empty() {
        out.push(BNode::Group {
            key: "local".into(),
            label: tr!("branch.local"),
            open: true,
            children: branch_level(local, "local", q),
        });
    }
    let mut remotes: Vec<(String, Vec<(String, crate::git::Branch)>)> = vec![];
    for b in tab.refs.remote() {
        if b.name.ends_with("/HEAD") || !hit(&b.name) {
            continue;
        }
        let (r, rest) = b.name.split_once('/').unwrap_or((b.name.as_str(), ""));
        match remotes.iter_mut().find(|(x, _)| x == r) {
            Some((_, l)) => l.push((rest.to_owned(), b.clone())),
            None => remotes.push((r.to_owned(), vec![(rest.to_owned(), b.clone())])),
        }
    }
    if !remotes.is_empty() {
        out.push(BNode::Group {
            key: "remote".into(),
            label: tr!("branch.remote_node"),
            open: true,
            children: remotes
                .into_iter()
                .map(|(r, list)| {
                    let k = format!("remote/{r}");
                    BNode::Group {
                        open: true,
                        children: branch_level(list, &k, q),
                        key: k,
                        label: r,
                    }
                })
                .collect(),
        });
    }
    let tags: Vec<BNode> = tab
        .refs
        .tags
        .iter()
        .rev()
        .filter(|t| hit(t))
        .map(|t| BNode::Tag(t.clone()))
        .collect();
    if !tags.is_empty() {
        out.push(BNode::Group {
            key: "tags".into(),
            label: tr!("branch.tags"),
            open: !ql.is_empty(),
            children: tags,
        });
    }
    out
}

/// What a row of the branch tree was asked to do.
enum BAct {
    Select(String),
    Show(String),
}

fn branch_tree_rows(
    ui: &mut Ui,
    tab: &RepoTab,
    nodes: &[BNode],
    depth: usize,
    sel: &str,
    acts: &mut Vec<BAct>,
    out: &mut Vec<UiAct>,
) {
    let head = tab.refs.local().find(|b| b.head).map(|b| b.name.clone());
    let web_host = tab.web().map(|w| w.host.name());
    let accent = w11ui::style::accent(ui.visuals());
    let weak = ui.visuals().weak_text_color();
    for n in nodes {
        match n {
            BNode::Head => {
                let r = tree_row(
                    ui,
                    depth,
                    None,
                    None,
                    RowIcon::Node,
                    &tr!("branch.head_current"),
                    None,
                    false,
                    "",
                    sel == "head",
                );
                if r.resp.clicked() {
                    acts.push(BAct::Select("head".into()));
                }
                if r.resp.double_clicked() {
                    acts.push(BAct::Show("HEAD".into()));
                }
            }
            BNode::Group {
                key,
                label,
                open,
                children,
            } => {
                let id = egui::Id::NULL.with(("log_branch_node", tab.id.clone(), key.clone()));
                let o = node_open(ui, id, *open);
                let r = tree_row(
                    ui,
                    depth,
                    Some(o),
                    None,
                    RowIcon::Folder,
                    label,
                    None,
                    false,
                    "",
                    sel == key,
                );
                if r.resp.clicked() {
                    acts.push(BAct::Select(key.clone()));
                }
                if r.expander || r.resp.double_clicked() {
                    set_open(ui, id, !o);
                }
                if o {
                    branch_tree_rows(ui, tab, children, depth + 1, sel, acts, out);
                }
            }
            BNode::Branch { label, b } => {
                let key = format!("b:{}", b.name);
                let icon = if b.head {
                    RowIcon::G(G::Tag, w11ui::tokens::colors(ui.visuals()).text_primary)
                } else if favorite(&b.name) {
                    RowIcon::Paint(T::Star(true), accent)
                } else {
                    RowIcon::G(G::Branch, weak)
                };
                let mut detail = vec![];
                if b.head {
                    detail.push(tr!("branch.current_tag"));
                }
                if !b.track.is_empty() {
                    detail.push(track_short(&b.track));
                }
                let r = tree_row(
                    ui,
                    depth,
                    None,
                    None,
                    icon,
                    label,
                    None,
                    false,
                    &detail.join("  "),
                    sel == key,
                );
                if r.resp.clicked() {
                    acts.push(BAct::Select(key.clone()));
                }
                if r.resp.double_clicked() {
                    acts.push(BAct::Show(b.name.clone()));
                }
                let web = tab.web_branch(&b.name).and(web_host);
                r.resp.context_menu(|ui| {
                    if b.remote {
                        remote_branch_menu(ui, b, head.as_deref(), web, out)
                    } else {
                        local_branch_menu(ui, b, head.as_deref(), web, out)
                    }
                });
            }
            BNode::Tag(t) => {
                let key = format!("t:{t}");
                let r = tree_row(
                    ui,
                    depth,
                    None,
                    None,
                    RowIcon::G(G::Tag, gicons::accent(ui, G::Tag)),
                    t,
                    None,
                    false,
                    "",
                    sel == key,
                );
                if r.resp.clicked() {
                    acts.push(BAct::Select(key.clone()));
                }
                if r.resp.double_clicked() {
                    acts.push(BAct::Show(t.clone()));
                }
                r.resp.context_menu(|ui| tag_menu(ui, t, out));
            }
        }
    }
}

/// The log's branches: a column of tools, the filter and the tree.
fn branches_panel(ui: &mut Ui, tab: &mut RepoTab, out: &mut Vec<UiAct>) {
    let sel_id = egui::Id::NULL.with(("log_branch_sel", tab.id.clone()));
    let q_id = egui::Id::NULL.with(("log_branch_q", tab.id.clone()));
    let sel: String = ui
        .data(|d| d.get_temp(sel_id))
        .unwrap_or_else(|| "head".into());
    let mut q: String = ui.data(|d| d.get_temp(q_id)).unwrap_or_default();
    let target = sel.strip_prefix("b:").map(str::to_owned);
    let target_b = target
        .as_ref()
        .and_then(|n| tab.refs.branches.iter().find(|b| &b.name == n).cloned());
    let full = ui.available_rect_before_wrap();
    // tools, one above the other
    let tools = Rect::from_min_size(full.min, vec2(34.0, full.height()));
    ui.painter().vline(
        tools.max.x,
        full.y_range(),
        Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color),
    );
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(Rect::from_min_max(
                tools.min + vec2(2.0, 4.0),
                tools.max - vec2(2.0, 4.0),
            ))
            .layout(Layout::top_down(Align::Center)),
        |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            let big = |ui: &mut Ui, t: T, tip: &str, on: bool| {
                tool_sized(
                    ui,
                    t,
                    tip,
                    on,
                    w11ui::tokens::CONTROL_H,
                    w11ui::tokens::ICON_MD,
                )
            };
            if big(ui, T::Left, &tr!("log.hide_branches"), true).clicked() {
                ui.data_mut(|d| d.insert_persisted(show_branches_id(), false));
            }
            if big(ui, T::Plus, &tr!("branch.new"), true).clicked() {
                out.push(UiAct::NewBranch {
                    from: target.clone(),
                });
            }
            let is_head = target_b.as_ref().is_some_and(|b| b.head) || sel == "head";
            if big(ui, T::Pull, &tr!("branch.update_selected"), is_head).clicked() {
                out.push(UiAct::Git(GitAct::Pull { rebase: false }));
            }
            let deletable = target_b.as_ref().is_some_and(|b| !b.head && !b.remote);
            if big(ui, T::Delete, &tr!("branch.delete"), deletable).clicked()
                && let Some(n) = &target
            {
                out.push(UiAct::DeleteBranch(n.clone()));
            }
            if big(ui, T::Locate, &tr!("branch.navigate"), target.is_some()).clicked()
                && let Some(n) = &target
            {
                out.push(UiAct::GoTo(n.clone()));
            }
            if big(ui, T::Fetch, &tr!("bar.fetch"), tab.busy.is_none()).clicked() {
                out.push(UiAct::Git(GitAct::Fetch));
            }
            if big(ui, T::Refresh, &tr!("bar.refresh"), true).clicked() {
                tab.refresh();
            }
        },
    );
    let main = Rect::from_min_max(pos2(tools.max.x + 1.0, full.min.y), full.max);
    let mut acts = vec![];
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(main)
            .layout(Layout::top_down(Align::Min)),
        |ui| {
            // the same 36 row as the log's filter bar next to it, 8 from the column's edges
            use w11ui::tokens as tk;
            let row = vec2(ui.available_width(), tk::TOOLBAR_H);
            ui.allocate_ui_with_layout(row, Layout::left_to_right(Align::Center), |ui| {
                ui.add_space(tk::SPACE_8);
                let w = ui.available_width() - tk::SPACE_8;
                search_field(ui, &mut q, &tr!("branch.branch_or_tag"), w);
            });
            let nodes = branch_nodes(tab, &q);
            egui::ScrollArea::vertical()
                .id_salt("log_branch_tree")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    branch_tree_rows(ui, tab, &nodes, 0, &sel, &mut acts, out);
                    if nodes.is_empty() {
                        ui.add_space(10.0);
                        ui.label(
                            RichText::new(tr!("branch.none_found"))
                                .color(ui.visuals().weak_text_color()),
                        );
                    }
                });
        },
    );
    ui.data_mut(|d| d.insert_temp(q_id, q));
    for a in acts {
        match a {
            BAct::Select(k) => {
                ui.data_mut(|d| d.insert_temp(sel_id, k));
            }
            BAct::Show(r) => show_branch(tab, Some(r)),
        }
    }
}

/// The Worktrees tab: the repository's worktrees.
fn worktrees_tab(ui: &mut Ui, tab: &mut RepoTab, out: &mut Vec<UiAct>) {
    if tab.worktree_list.is_none() {
        tab.worktree_list = Some(crate::git::worktrees(&tab.root));
    }
    let sel_id = egui::Id::NULL.with(("worktree_sel", tab.id.clone()));
    let sel: Option<String> = ui.data(|d| d.get_temp(sel_id));
    let list = match tab.worktree_list.clone() {
        Some(Ok(l)) => l,
        Some(Err(e)) => {
            empty_note(ui, &e);
            return;
        }
        None => vec![],
    };
    let selected = sel
        .as_ref()
        .and_then(|p| list.iter().find(|w| &w.path == p).cloned());
    toolbar(ui, |ui| {
        if tool(ui, T::Refresh, &tr!("bar.refresh"), true).clicked() {
            tab.worktree_list = None;
        }
        if tool(ui, T::Plus, &tr!("worktree.new_tip"), tab.busy.is_none()).clicked() {
            out.push(UiAct::Worktrees);
        }
        let removable = selected.as_ref().is_some_and(|w| !w.main);
        if tool(ui, T::Delete, &tr!("worktree.remove"), removable).clicked()
            && let Some(w) = &selected
        {
            out.push(UiAct::Git(GitAct::WorktreeRemove {
                path: w.path.clone(),
                force: false,
            }));
        }
        let openable = selected
            .as_ref()
            .is_some_and(|w| !w.bare && !w.prunable && std::path::Path::new(&w.path) != tab.root);
        if tool(ui, T::Open, &tr!("worktree.open_window"), openable).clicked()
            && let Some(w) = &selected
        {
            out.push(UiAct::OpenRepo(PathBuf::from(&w.path)));
        }
    });
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for w in &list {
                let mut what = match &w.branch {
                    Some(b) => b.clone(),
                    None => tr!("worktree.detached", hash = w.head.get(..8).unwrap_or("")),
                };
                if w.main {
                    what = format!("{what} · {}", tr!("worktree.main"));
                }
                if std::path::Path::new(&w.path) == tab.root {
                    what = format!("{what} · {}", tr!("branch.current_tag"));
                }
                if w.prunable {
                    what = format!("{what} · {}", tr!("worktree.prunable"));
                }
                let r = tree_row(
                    ui,
                    0,
                    None,
                    None,
                    RowIcon::Folder,
                    &w.path,
                    None,
                    false,
                    &what,
                    sel.as_deref() == Some(w.path.as_str()),
                );
                if r.resp.clicked() {
                    ui.data_mut(|d| d.insert_temp(sel_id, w.path.clone()));
                }
                if r.resp.double_clicked()
                    && !w.bare
                    && !w.prunable
                    && std::path::Path::new(&w.path) != tab.root
                {
                    out.push(UiAct::OpenRepo(PathBuf::from(&w.path)));
                }
            }
        });
}

fn details_by_dir_id() -> egui::Id {
    egui::Id::NULL.with("wgit_log_details_by_dir")
}

fn diff_preview_id() -> egui::Id {
    egui::Id::NULL.with("wgit_log_diff_preview")
}

/// The selected commit, as OpenGit's LogDetails: its changed files (toolbar, tree) over its
/// message.
fn details_panel(ui: &mut Ui, tab: &mut RepoTab, out: &mut Vec<UiAct>) {
    let web_host = tab.web().map(|w| w.host.name());
    let Some(d) = tab.detail.clone() else {
        if tab.sel_commit.is_some() {
            ui.add_space(w11ui::tokens::SPACE_48 - 8.0);
            ui.vertical_centered(|ui| ui.add(egui::Spinner::new().size(w11ui::tokens::ICON_LG)));
        } else {
            let r = ui.available_rect_before_wrap();
            ui.painter().text(
                r.center(),
                egui::Align2::CENTER_CENTER,
                tr!("log.pick"),
                egui::TextStyle::Body.resolve(ui.style()),
                ui.visuals().weak_text_color(),
            );
        }
        return;
    };
    let by_dir: bool = ui.data_mut(|m| *m.get_persisted_mut_or(details_by_dir_id(), true));
    let preview: bool = ui.data_mut(|m| *m.get_persisted_mut_or(diff_preview_id(), true));
    let h = ui.available_height();
    egui::Panel::bottom(("log_message", &tab.id))
        .resizable(true)
        .default_size((h * 0.4).max(90.0))
        .size_range(60.0..=(h - 90.0).max(80.0))
        .frame(egui::Frame::new().inner_margin(w11ui::tokens::margin_pane()))
        .show_separator_line(true)
        .show(ui, |ui| {
            let ui = &mut w11ui::chrome::contained(ui); // chỉ người dùng đổi cỡ panel
            fill(ui);
            egui::ScrollArea::vertical()
                .id_salt("log_message_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| commit_info(ui, &d, out));
        });
    let paths: Vec<&str> = d.files.iter().map(|c| c.path.as_str()).collect();
    let groups: Vec<(String, Vec<usize>)> = if by_dir {
        dir_groups(&paths)
    } else {
        vec![(String::new(), (0..d.files.len()).collect())]
    };
    let dir_id =
        |dir: &str| egui::Id::NULL.with(("log_details_dir", tab.id.clone(), dir.to_owned()));
    let mut pick: Option<usize> = None;
    let mut open_diff = false;
    let mut all_open: Option<bool> = None;
    egui::CentralPanel::default()
        .frame(egui::Frame::new())
        .show(ui, |ui| {
            toolbar(ui, |ui| {
                let sel = tab.sel_change.is_some();
                if tool(
                    ui,
                    T::Diff,
                    &format!("{} (Ctrl+D)", tr!("menu.show_diff")),
                    sel,
                )
                .clicked()
                {
                    open_diff = true;
                }
                if tool(
                    ui,
                    T::Undo,
                    &tr!("menu.revert_changes"),
                    sel && tab.busy.is_none(),
                )
                .clicked()
                    && let Some(c) = tab.sel_change.and_then(|i| d.files.get(i))
                {
                    let mut paths = vec![c.path.clone()];
                    paths.extend(c.orig.clone());
                    out.push(UiAct::Git(GitAct::RevertChanges {
                        hash: d.hash.clone(),
                        paths,
                    }));
                }
                let eye = tool(ui, T::Eye, &tr!("tw.view_options"), true);
                egui::Popup::menu(&eye).show(|ui| {
                    ctxmenu::begin(ui);
                    ui.label(
                        RichText::new(tr!("tw.group_by"))
                            .small()
                            .color(ui.visuals().weak_text_color()),
                    );
                    if ctxmenu::item(
                        ui,
                        by_dir.then_some(Icon::Check),
                        &tr!("tw.directory"),
                        "",
                        true,
                    )
                    .clicked()
                    {
                        ui.data_mut(|m| m.insert_persisted(details_by_dir_id(), !by_dir));
                        ui.close();
                    }
                    ctxmenu::separator(ui);
                    if ctxmenu::item(
                        ui,
                        preview.then_some(Icon::Check),
                        &tr!("log.diff_preview"),
                        "",
                        true,
                    )
                    .clicked()
                    {
                        ui.data_mut(|m| m.insert_persisted(diff_preview_id(), !preview));
                        ui.close();
                    }
                });
                ui.add_space(4.0);
                let n = d.files.len();
                ui.label(
                    RichText::new(if n == 1 {
                        tr!("log.one_file")
                    } else {
                        tr!("log.n_files", n = n)
                    })
                    .color(ui.visuals().weak_text_color()),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_space(6.0);
                    ui.spacing_mut().item_spacing.x = 2.0;
                    let dirs = by_dir && groups.iter().any(|(g, _)| !g.is_empty());
                    if tool(ui, T::CollapseAll, &tr!("tw.collapse_all"), dirs).clicked() {
                        all_open = Some(false);
                    }
                    if tool(ui, T::ExpandAll, &tr!("tw.expand_all"), dirs).clicked() {
                        all_open = Some(true);
                    }
                });
            });
            egui::ScrollArea::vertical()
                .id_salt("log_details_files")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for (dir, idx) in &groups {
                        let mut depth = 0;
                        if !dir.is_empty() {
                            let id = dir_id(dir);
                            if let Some(v) = all_open {
                                set_open(ui, id, v);
                            }
                            let open = node_open(ui, id, true);
                            let n = if idx.len() == 1 {
                                tr!("log.one_file")
                            } else {
                                tr!("log.n_files", n = idx.len())
                            };
                            let r = tree_row(
                                ui,
                                0,
                                Some(open),
                                None,
                                RowIcon::Folder,
                                dir,
                                None,
                                false,
                                &n,
                                false,
                            );
                            if r.expander || r.resp.clicked() {
                                set_open(ui, id, !open);
                            }
                            if !open {
                                continue;
                            }
                            depth = 1;
                        }
                        for &i in idx {
                            let c = &d.files[i];
                            let (fdir, name) = match c.path.rsplit_once('/') {
                                Some((a, b)) => (a, b),
                                None => ("", c.path.as_str()),
                            };
                            let detail = match &c.orig {
                                Some(o) => tr!(
                                    "log.renamed_from",
                                    name = o.rsplit('/').next().unwrap_or(o)
                                ),
                                None if !by_dir => fdir.to_owned(),
                                None => String::new(),
                            };
                            let r = tree_row(
                                ui,
                                depth,
                                None,
                                None,
                                RowIcon::File(name),
                                name,
                                Some(change_color(ui, c.status)),
                                false,
                                &detail,
                                tab.sel_change == Some(i),
                            );
                            let resp = r.resp.on_hover_text(match &c.orig {
                                Some(o) => format!("{o} → {}", c.path),
                                None => c.path.clone(),
                            });
                            if resp.double_clicked() {
                                pick = Some(i);
                                open_diff = true;
                            } else if resp.clicked() {
                                pick = Some(i);
                            }
                            resp.context_menu(|ui| {
                                if tab.sel_change != Some(i) {
                                    pick = Some(i);
                                }
                                commit_file_menu(ui, tab, &d, i, web_host, &mut open_diff, out)
                            });
                        }
                    }
                });
            // Ctrl+D or Enter: the diff of the selected file
            let typing = ui.memory(|m| m.focused().is_some());
            if !typing
                && tab.sel_change.is_some()
                && ui.input_mut(|i| {
                    i.consume_key(egui::Modifiers::COMMAND, egui::Key::D)
                        || i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                })
            {
                open_diff = true;
            }
        });
    if let Some(i) = pick {
        if preview || open_diff {
            reshow_change(tab, i);
        } else {
            tab.sel_change = Some(i);
        }
    }
    if open_diff && let Some(i) = tab.sel_change {
        if pick.is_none() {
            reshow_change(tab, i);
        }
        tab.pin_diff();
    }
}

// ---------------------------------------------------------------------------------------------
// Editor area

fn editor_title(k: &DiffKey) -> String {
    let base = |p: &str| p.rsplit('/').next().unwrap_or(p).to_owned();
    match k {
        DiffKey::Work { path, .. } => base(path),
        DiffKey::Commit { hash, path, .. } => format!("{} ({})", base(path), short(hash)),
        DiffKey::Stash(i) => format!("stash@{{{i}}}"),
        DiffKey::Range { path, from, to, .. } => format!(
            "{} ({}..{})",
            base(path),
            short(from),
            to.as_deref()
                .map(|t| short(t).to_owned())
                .unwrap_or_else(|| tr!("diff.local"))
        ),
    }
}

/// The editor area's tabs; preview tabs are in italics, as in IntelliJ.
fn editor_tabs(ui: &mut Ui, tab: &mut RepoTab) {
    let mut select = None;
    let mut close = None;
    let mut pin = None;
    egui::Panel::top(("editor_tabs", &tab.id))
        .exact_size(38.0)
        .frame(
            egui::Frame::new()
                .inner_margin(egui::Margin::symmetric(w11ui::tokens::INSET_SIDEBAR, 0)),
        )
        .show_separator_line(true)
        .show(ui, |ui| {
            egui::ScrollArea::horizontal()
                .id_salt("editor_tabs_scroll")
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                .show(ui, |ui| {
                    ui.horizontal_centered(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        for (i, e) in tab.editors.iter().enumerate() {
                            let on = tab.diff_key.as_ref() == Some(&e.key);
                            let title = editor_title(&e.key);
                            let mut font = egui::TextStyle::Body.resolve(ui.style());
                            let mut text = RichText::new(title.clone());
                            if !e.pinned {
                                text = text.italics();
                                font = egui::FontId::new(font.size, font.family);
                            }
                            let g = egui::WidgetText::from(text).into_galley(
                                ui,
                                Some(egui::TextWrapMode::Extend),
                                f32::INFINITY,
                                font,
                            );
                            let w = 8.0 + 16.0 + 6.0 + g.size().x + 6.0 + 16.0 + 6.0;
                            let (rect, resp) =
                                ui.allocate_exact_size(vec2(w, 28.0), Sense::click());
                            if on {
                                ui.painter().rect(
                                    rect,
                                    6.0,
                                    hover_fill(ui),
                                    Stroke::new(
                                        1.0,
                                        ui.visuals().widgets.noninteractive.bg_stroke.color,
                                    ),
                                    egui::StrokeKind::Inside,
                                );
                            } else if resp.hovered() {
                                ui.painter().rect_filled(rect, 6.0, hover_fill(ui));
                            }
                            let ir = Rect::from_min_size(
                                pos2(rect.min.x + 8.0, rect.center().y - 8.0),
                                vec2(16.0, 16.0),
                            );
                            if matches!(e.key, DiffKey::Stash(_)) {
                                gicons::paint(
                                    ui.painter(),
                                    ir,
                                    G::Stash,
                                    gicons::accent(ui, G::Stash),
                                );
                            } else {
                                let ext = title
                                    .split(' ')
                                    .next()
                                    .and_then(|n| n.rsplit_once('.'))
                                    .map(|(_, x)| x.to_lowercase())
                                    .unwrap_or_default();
                                icons::file(ui, ir, icons::FileKind::Other, &ext);
                            }
                            let fg = if on {
                                ui.visuals().strong_text_color()
                            } else {
                                ui.visuals().text_color()
                            };
                            ui.painter().galley(
                                pos2(ir.max.x + 6.0, rect.center().y - g.size().y / 2.0),
                                g,
                                fg,
                            );
                            let xr = Rect::from_center_size(
                                pos2(rect.max.x - 14.0, rect.center().y),
                                vec2(16.0, 16.0),
                            );
                            let x = ui.interact(xr, resp.id.with("x"), Sense::click());
                            if on || resp.hovered() || x.hovered() {
                                if x.hovered() {
                                    ui.painter().rect_filled(xr, 3.0, hover_fill(ui));
                                }
                                icons::paint(
                                    ui.painter(),
                                    xr.shrink(4.0),
                                    Icon::Close,
                                    ui.visuals().weak_text_color(),
                                );
                            }
                            if x.clicked() || resp.middle_clicked() {
                                close = Some(i);
                            } else if resp.double_clicked() {
                                pin = Some(i);
                            } else if resp.clicked() && !on {
                                select = Some(e.key.clone());
                            }
                            resp.on_hover_text(match &e.key {
                                DiffKey::Work { path, .. }
                                | DiffKey::Commit { path, .. }
                                | DiffKey::Range { path, .. } => path.clone(),
                                DiffKey::Stash(_) => title.clone(),
                            });
                        }
                    });
                });
        });
    if let Some(i) = pin
        && let Some(e) = tab.editors.get_mut(i)
    {
        e.pinned = true;
    }
    if let Some(i) = close {
        tab.close_editor(i);
    } else if let Some(k) = select {
        tab.load_diff(k);
    }
}

/// IntelliJ's empty editor: what to do, with the shortcuts.
fn empty_editor(ui: &mut Ui) {
    let hints = [
        (tr!("hint.commit"), "Ctrl+K"),
        (tr!("hint.push"), "Ctrl+Shift+K"),
        (tr!("hint.go_to"), "Ctrl+G"),
        (tr!("hint.commit_window"), "Alt+0"),
        (tr!("hint.git_window"), "Alt+9"),
        (tr!("hint.refresh"), "F5"),
    ];
    let rect = ui.available_rect_before_wrap();
    let font = egui::TextStyle::Body.resolve(ui.style());
    let line = 30.0;
    let top = rect.center().y - hints.len() as f32 * line / 2.0;
    for (i, (label, keys)) in hints.iter().enumerate() {
        let y = top + i as f32 * line;
        ui.painter().text(
            pos2(rect.center().x - 8.0, y),
            egui::Align2::RIGHT_CENTER,
            label,
            font.clone(),
            ui.visuals().weak_text_color(),
        );
        // keys in the text colour: the accent is for what is on or the main action
        ui.painter().text(
            pos2(rect.center().x + 8.0, y),
            egui::Align2::LEFT_CENTER,
            *keys,
            font.clone(),
            w11ui::tokens::colors(ui.visuals()).text_primary,
        );
    }
}

fn editor_area(ui: &mut Ui, tab: &mut RepoTab, out: &mut Vec<UiAct>) {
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
    if tab.blame_loading || tab.compare_loading || tab.merge_loading.is_some() {
        ui.add_space(w11ui::tokens::SPACE_48 - 8.0);
        ui.vertical_centered(|ui| ui.add(egui::Spinner::new().size(w11ui::tokens::ICON_LG)));
        return;
    }
    if tab.compare.is_some() {
        compare_view(ui, tab, out);
        return;
    }
    if tab.editors.is_empty() || tab.diff_key.is_none() {
        empty_editor(ui);
        return;
    }
    editor_tabs(ui, tab);
    let entry = match &tab.diff_key {
        Some(DiffKey::Work { path, .. }) => tab.files().find(|f| &f.path == path).cloned(),
        _ => None,
    };
    if let Some(f) = &entry
        && f.kind == Kind::Conflict
    {
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            ui.label(
                RichText::new(tr!("merge.conflict_note")).color(ui.visuals().weak_text_color()),
            );
            let b = w11ui::button::accent(tr!("menu.resolve_conflicts"));
            if ui.add(b).clicked() {
                out.push(UiAct::Merge(f.path.clone()));
            }
        });
    }
    let actions: Vec<(HunkAction, String)> = match &entry {
        Some(f) if f.kind == Kind::Changed => vec![(HunkAction::Discard, tr!("hunk.rollback"))],
        _ => vec![],
    };
    // a file changed since the last commit, not renamed, outside a merge: its blocks can
    // be rolled back and committed one by one
    let merging = tab.status.as_ref().is_some_and(|s| s.in_progress.is_some());
    let blocks = entry
        .clone()
        .filter(|f| f.kind == Kind::Changed && f.orig.is_none() && !merging);
    if let Some(a) = diff_pane(ui, tab, &actions, blocks.as_ref()) {
        out.push(UiAct::Git(a));
    }
}
