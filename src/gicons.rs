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
    History,
    Changes,
    Tag,
    Cloud,
    Merge,
}

pub fn paint(p: &Painter, r: Rect, g: G, c: Color32) {
    let s = Stroke::new(1.4, c);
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
        G::History => {
            p.circle_stroke(r.center(), r.width() * 0.4, s);
            p.add(egui::Shape::line(
                vec![at(0.5, 0.25), at(0.5, 0.5), at(0.68, 0.62)],
                s,
            ));
        }
        G::Changes => {
            let b = Rect::from_min_max(at(0.18, 0.1), at(0.82, 0.9));
            p.rect_stroke(b, 2.0, s, egui::StrokeKind::Middle);
            p.line_segment([at(0.36, 0.38), at(0.64, 0.38)], s);
            p.line_segment([at(0.5, 0.24), at(0.5, 0.52)], s);
            p.line_segment([at(0.36, 0.7), at(0.64, 0.7)], s);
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

/// Icon + text command-bar button (like `w11ui::icons::text_button`, with a git icon).
pub fn text_button(ui: &mut egui::Ui, g: G, text: &str, dropdown: bool) -> egui::Response {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let col = if ui.is_enabled() {
        ui.visuals().text_color()
    } else {
        ui.visuals().weak_text_color().gamma_multiply(0.6)
    };
    let galley = ui.painter().layout_no_wrap(text.to_string(), font, col);
    let w = 8.0 + 16.0 + 6.0 + galley.size().x + if dropdown { 16.0 } else { 0.0 } + 8.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 30.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let v = ui.style().interact(&resp);
        if resp.hovered() || resp.is_pointer_button_down_on() {
            ui.painter().rect_filled(rect, 5.0, v.weak_bg_fill);
        }
        let ir = Rect::from_center_size(pos2(rect.min.x + 16.0, rect.center().y), vec2(16.0, 16.0));
        let ic = if ui.is_enabled() { accent(ui, g) } else { col };
        paint(ui.painter(), ir, g, ic);
        ui.painter().galley(
            pos2(ir.max.x + 6.0, rect.center().y - galley.size().y / 2.0),
            galley,
            col,
        );
        if dropdown {
            let cr =
                Rect::from_center_size(pos2(rect.max.x - 14.0, rect.center().y), vec2(9.0, 9.0));
            w11ui::icons::paint(ui.painter(), cr, w11ui::icons::Icon::ChevronDown, col);
        }
    }
    resp
}

/// Split button: clicking the text runs the action (`.0`), the arrow opens the menu (`.1`).
pub fn split_button(ui: &mut egui::Ui, g: G, text: &str) -> (egui::Response, bool) {
    let r = text_button(ui, g, text, true);
    let x = r.rect.max.x - 24.0;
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

/// Colour of an icon in the command bar and sidebar.
pub fn accent(ui: &egui::Ui, g: G) -> Color32 {
    let dark = ui.visuals().dark_mode;
    match g {
        G::Branch | G::Merge => {
            if dark {
                Color32::from_rgb(0xF0, 0x8A, 0x5D)
            } else {
                Color32::from_rgb(0xC8, 0x4B, 0x1E)
            }
        }
        G::Pull | G::Fetch => {
            if dark {
                Color32::from_rgb(0x6C, 0xCB, 0x5F)
            } else {
                Color32::from_rgb(0x10, 0x7C, 0x10)
            }
        }
        G::Push | G::Cloud => w11ui::style::accent(ui.visuals()),
        G::Stash => {
            if dark {
                Color32::from_rgb(0xE8, 0xC0, 0x4A)
            } else {
                Color32::from_rgb(0x9D, 0x6E, 0x00)
            }
        }
        G::Tag => {
            if dark {
                Color32::from_rgb(0xC5, 0x9B, 0xF0)
            } else {
                Color32::from_rgb(0x7A, 0x3E, 0xB8)
            }
        }
        _ => ui.visuals().text_color(),
    }
}
