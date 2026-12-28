//! Git-specific line icons (branch, commit, pull, push…), drawn in the style of w11ui's icons.
//! General icons (refresh, copy, delete…) come from `w11ui::icons`.

use egui::{Color32, Painter, Rect, Stroke, pos2, vec2};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum G {
    Branch,
    Pull,
    Push,
    Fetch,
    Stash,
    Changes,
    Tag,
    Cloud,
    Merge,
}

pub fn paint(p: &Painter, r: Rect, g: G, c: Color32) {
    let s = Stroke::new(w11ui::tokens::icon_stroke(r.width()), c);
    let at = |x: f32, y: f32| pos2(r.min.x + x * r.width(), r.min.y + y * r.height());
    let rad = r.width() * 0.13;
    match g {
        G::Branch | G::Merge => {
            p.line_segment([at(0.3, 0.28), at(0.3, 0.72)], s);
            p.circle_stroke(at(0.3, 0.18), rad, s);
            p.circle_stroke(at(0.3, 0.82), rad, s);
            p.circle_stroke(at(0.72, 0.3), rad, s);
            let curve = if g == G::Branch {
                vec![at(0.72, 0.42), at(0.72, 0.55), at(0.3, 0.55), at(0.3, 0.68)]
            } else {
                vec![at(0.72, 0.42), at(0.72, 0.6), at(0.42, 0.75)]
            };
            p.add(egui::Shape::line(curve, s));
        }
        G::Pull | G::Push | G::Fetch => {
            p.line_segment([at(0.5, 0.12), at(0.5, 0.7)], s);
            if g == G::Push {
                p.add(egui::Shape::line(
                    vec![at(0.28, 0.34), at(0.5, 0.12), at(0.72, 0.34)],
                    s,
                ));
            } else {
                p.add(egui::Shape::line(
                    vec![at(0.28, 0.48), at(0.5, 0.7), at(0.72, 0.48)],
                    s,
                ));
            }
            if g == G::Fetch {
                p.add(egui::Shape::dashed_line(
                    &[at(0.15, 0.88), at(0.85, 0.88)],
                    s,
                    2.0,
                    2.0,
                ));
            } else {
                p.line_segment([at(0.18, 0.88), at(0.82, 0.88)], s);
            }
        }
        G::Stash => {
            let b = Rect::from_min_max(at(0.12, 0.38), at(0.88, 0.88));
            p.rect_stroke(b, 2.0, s, egui::StrokeKind::Middle);
            p.line_segment([at(0.12, 0.22), at(0.88, 0.22)], s);
            p.line_segment([at(0.38, 0.56), at(0.62, 0.56)], s);
        }
        G::Changes => {
            let b = Rect::from_min_max(at(0.08, 0.1), at(0.92, 0.9));
            p.rect_stroke(b, 2.0, s, egui::StrokeKind::Middle);
            p.line_segment([at(0.3, 0.38), at(0.7, 0.38)], s);
            p.line_segment([at(0.5, 0.2), at(0.5, 0.56)], s);
            p.line_segment([at(0.3, 0.72), at(0.7, 0.72)], s);
        }
        G::Tag => {
            let pts = vec![
                at(0.1, 0.15),
                at(0.5, 0.15),
                at(0.9, 0.55),
                at(0.55, 0.9),
                at(0.1, 0.5),
                at(0.1, 0.15),
            ];
            p.add(egui::Shape::line(pts, s));
            p.circle_filled(at(0.3, 0.35), r.width() * 0.07, c);
        }
        G::Cloud => {
            p.circle_stroke(at(0.38, 0.55), r.width() * 0.2, s);
            p.circle_stroke(at(0.62, 0.48), r.width() * 0.24, s);
            p.line_segment([at(0.2, 0.75), at(0.85, 0.75)], s);
        }
    }
}

/// A git icon in two tones (design language, **Icon**, two tones): the main stroke in `fg`,
/// **one** accent area in the fixed icon blue (or amber for cardboard), the thing acted on or new.
/// Disabled icons are drawn with [`paint`] in one colour.
pub fn paint_color(p: &Painter, r: Rect, g: G, fg: Color32, dark: bool) {
    let w = w11ui::tokens::icon_stroke(r.width());
    let s = Stroke::new(w, fg);
    let blue = w11ui::icons::tone_blue(dark);
    let amber = Color32::from_rgb(0xE0, 0xA3, 0x3A);
    let sb = Stroke::new(w, blue);
    let tint = |c: Color32| c.gamma_multiply(if dark { 0.22 } else { 0.16 });
    let at = |x: f32, y: f32| pos2(r.min.x + x * r.width(), r.min.y + y * r.height());
    let rad = r.width() * 0.13;
    match g {
        // the new branch: the side node and its line
        G::Branch | G::Merge => {
            p.line_segment([at(0.3, 0.28), at(0.3, 0.72)], s);
            p.circle_stroke(at(0.3, 0.18), rad, s);
            p.circle_stroke(at(0.3, 0.82), rad, s);
            let curve = if g == G::Branch {
                vec![at(0.72, 0.42), at(0.72, 0.55), at(0.3, 0.55), at(0.3, 0.68)]
            } else {
                vec![at(0.72, 0.42), at(0.72, 0.6), at(0.42, 0.75)]
            };
            p.add(egui::Shape::line(curve, sb));
            p.circle_filled(at(0.72, 0.3), rad, tint(blue));
            p.circle_stroke(at(0.72, 0.3), rad, sb);
        }
        // what moves: the arrow; the ground stays
        G::Pull | G::Push | G::Fetch => {
            p.line_segment([at(0.5, 0.12), at(0.5, 0.7)], sb);
            let head = if g == G::Push {
                vec![at(0.28, 0.34), at(0.5, 0.12), at(0.72, 0.34)]
            } else {
                vec![at(0.28, 0.48), at(0.5, 0.7), at(0.72, 0.48)]
            };
            p.add(egui::Shape::line(head, sb));
            if g == G::Fetch {
                p.add(egui::Shape::dashed_line(
                    &[at(0.15, 0.88), at(0.85, 0.88)],
                    s,
                    2.0,
                    2.0,
                ));
            } else {
                p.line_segment([at(0.18, 0.88), at(0.82, 0.88)], s);
            }
        }
        // a cardboard box: amber
        G::Stash => {
            let b = Rect::from_min_max(at(0.12, 0.38), at(0.88, 0.88));
            p.rect_filled(b, 2.0, tint(amber));
            p.rect_stroke(b, 2.0, Stroke::new(w, amber), egui::StrokeKind::Middle);
            p.line_segment([at(0.12, 0.22), at(0.88, 0.22)], s);
            p.line_segment([at(0.38, 0.56), at(0.62, 0.56)], s);
        }
        // the page stays, the change (+ and −) is the accent
        G::Changes => {
            let b = Rect::from_min_max(at(0.08, 0.1), at(0.92, 0.9));
            p.rect_stroke(b, 2.0, s, egui::StrokeKind::Middle);
            p.line_segment([at(0.3, 0.38), at(0.7, 0.38)], sb);
            p.line_segment([at(0.5, 0.2), at(0.5, 0.56)], sb);
            p.line_segment([at(0.3, 0.72), at(0.7, 0.72)], sb);
        }
        G::Tag => {
            let pts = vec![
                at(0.1, 0.15),
                at(0.5, 0.15),
                at(0.9, 0.55),
                at(0.55, 0.9),
                at(0.1, 0.5),
            ];
            p.add(egui::Shape::convex_polygon(
                pts.clone(),
                tint(blue),
                Stroke::NONE,
            ));
            p.add(egui::Shape::closed_line(pts, sb));
            p.circle_filled(at(0.3, 0.35), r.width() * 0.07, fg);
        }
        G::Cloud => {
            p.circle_filled(at(0.38, 0.55), r.width() * 0.2, tint(blue));
            p.circle_filled(at(0.62, 0.48), r.width() * 0.24, tint(blue));
            p.circle_stroke(at(0.38, 0.55), r.width() * 0.2, sb);
            p.circle_stroke(at(0.62, 0.48), r.width() * 0.24, sb);
            p.line_segment([at(0.2, 0.75), at(0.85, 0.75)], s);
        }
    }
}

/// Icon + text command-bar button (like `w11ui::icons::text_button`, with a git icon).
pub fn text_button(ui: &mut egui::Ui, g: G, text: &str, dropdown: bool) -> egui::Response {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let col = if ui.is_enabled() {
        ui.visuals().text_color()
    } else {
        ui.visuals().weak_text_color().gamma_multiply(0.6)
    };
    let galley = ui.painter().layout_no_wrap(text.to_string(), font, col);
    // like w11ui::icons::text_button: 8 + icon 16 + 8 + text (+ 6 + chevron 10) + 8
    let w = 8.0 + 16.0 + 8.0 + galley.size().x + if dropdown { 6.0 + 10.0 } else { 0.0 } + 8.0;
    let (rect, resp) =
        ui.allocate_exact_size(vec2(w, w11ui::tokens::CONTROL_H), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        if let Some(f) = w11ui::icons::subtle_fill(ui, &resp, false) {
            ui.painter().rect_filled(rect, w11ui::tokens::RADIUS_MD, f);
        }
        if resp.has_focus() {
            w11ui::tokens::paint_focus(ui, rect, w11ui::tokens::RADIUS_MD);
        }
        let ir = Rect::from_center_size(pos2(rect.min.x + 16.0, rect.center().y), vec2(16.0, 16.0));
        if ui.is_enabled() {
            paint_color(ui.painter(), ir, g, accent(ui, g), ui.visuals().dark_mode);
        } else {
            paint(ui.painter(), ir, g, col);
        }
        ui.painter().galley(
            pos2(ir.max.x + 8.0, rect.center().y - galley.size().y / 2.0),
            galley,
            col,
        );
        if dropdown {
            let cr =
                Rect::from_center_size(pos2(rect.max.x - 13.0, rect.center().y), vec2(10.0, 10.0));
            w11ui::icons::paint(ui.painter(), cr, w11ui::icons::Icon::ChevronDown, col);
        }
    }
    resp
}

/// Split button: clicking the text runs the action (`.0`), the arrow opens the menu (`.1`).
pub fn split_button(ui: &mut egui::Ui, g: G, text: &str) -> (egui::Response, bool) {
    let r = text_button(ui, g, text, true);
    let x = r.rect.max.x - 22.0;
    if r.hovered() {
        ui.painter().vline(
            x,
            r.rect.y_range().shrink(6.0),
            Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color),
        );
    }
    let arrow = r.clicked() && r.interact_pointer_pos().is_some_and(|p| p.x >= x);
    (r, arrow)
}

/// Main stroke colour of a git icon: the text colour of its control; the one accent area is
/// added by [`paint_color`] (design language, **Icon**, two tones).
pub fn accent(ui: &egui::Ui, _g: G) -> Color32 {
    w11ui::tokens::colors(ui.visuals()).text_primary
}
