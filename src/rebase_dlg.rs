//! The interactive rebase dialog: one row per commit, newest at the top as in History.
//! Each row gets an action; rows move with drag and drop or Alt+Up/Down.

use egui::{Align, Key, Layout, RichText, Sense, Ui};

use crate::rewrite::{Action, Entry, check};

pub struct RebaseDlg {
    pub tab: String,
    pub base: Option<String>,
    /// Newest first (the todo list is the reverse).
    pub rows: Vec<Entry>,
    pub sel: usize,
}

pub enum RebaseOut {
    Nothing,
    Cancel,
    /// Start with these entries, oldest first.
    Start(Option<String>, Vec<Entry>),
}

impl RebaseDlg {
    pub fn new(tab: String, base: Option<String>, oldest_first: Vec<Entry>) -> Self {
        // fixup! / squash! commits already under the commit they name, as IntelliJ shows them
        let mut oldest_first = crate::rewrite::autosquash(oldest_first);
        oldest_first.reverse();
        RebaseDlg {
            tab,
            base,
            rows: oldest_first,
            sel: 0,
        }
    }

    fn todo(&self) -> Vec<Entry> {
        self.rows.iter().rev().cloned().collect()
    }

    pub fn ui(&mut self, ui: &mut Ui) -> RebaseOut {
        let mut out = RebaseOut::Nothing;
        ui.label(
            RichText::new(tr!("rebase.help"))
                .small()
                .color(ui.visuals().weak_text_color()),
        );
        ui.add_space(4.0);
        // keys: actions and moving the selected row
        let n = self.rows.len();
        let editing = ui.ctx().memory(|m| m.focused().is_some());
        let mut focus_message = false;
        let mut start = false;
        ui.input_mut(|i| {
            use egui::Modifiers as M;
            start = i.consume_key(M::COMMAND, Key::Enter);
            if editing {
                return;
            }
            for a in Action::ALL {
                if i.consume_key(M::NONE, a.key()) {
                    self.rows[self.sel].action = a;
                    focus_message = a == Action::Reword;
                }
            }
            if i.consume_key(M::ALT, Key::ArrowUp) && self.sel > 0 {
                self.rows.swap(self.sel, self.sel - 1);
                self.sel -= 1;
            } else if i.consume_key(M::ALT, Key::ArrowDown) && self.sel + 1 < n {
                self.rows.swap(self.sel, self.sel + 1);
                self.sel += 1;
            } else if i.consume_key(M::NONE, Key::ArrowUp) && self.sel > 0 {
                self.sel -= 1;
            } else if i.consume_key(M::NONE, Key::ArrowDown) && self.sel + 1 < n {
                self.sel += 1;
            }
        });
        let list_h = (ui.available_height() - 170.0).max(120.0);
        let mut moved: Option<(usize, usize)> = None;
        egui::Frame::new()
            .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
            .corner_radius(4.0)
            .show(ui, |ui| {
                ui.set_min_height(list_h);
                egui::ScrollArea::vertical()
                    .max_height(list_h)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        for i in 0..n {
                            let id = ui.make_persistent_id(("rebase_row", i));
                            let selected = i == self.sel;
                            let row = ui.dnd_drag_source(id, i, |ui| {
                                ui.horizontal(|ui| {
                                    ui.set_min_width(ui.available_width());
                                    ui.set_min_height(26.0);
                                    ui.add_space(6.0);
                                    ui.label(
                                        RichText::new("⠿").color(ui.visuals().weak_text_color()),
                                    );
                                    let e = &mut self.rows[i];
                                    egui::ComboBox::from_id_salt(("rebase_act", &self.tab, i))
                                        .selected_text(e.action.label())
                                        .width(110.0)
                                        .show_ui(ui, |ui| {
                                            for a in Action::ALL {
                                                w11ui::check::option_value(
                                                    ui,
                                                    &mut e.action,
                                                    a,
                                                    a.label(),
                                                );
                                            }
                                        });
                                    ui.label(
                                        RichText::new(&e.hash[..8])
                                            .monospace()
                                            .color(w11ui::style::accent(ui.visuals())),
                                    );
                                    let mut t = RichText::new(&e.subject);
                                    if e.action == Action::Drop {
                                        t = t.strikethrough().color(ui.visuals().weak_text_color());
                                    }
                                    ui.add(egui::Label::new(t).truncate());
                                });
                            });
                            let r = row.response.interact(Sense::click());
                            if selected {
                                ui.painter().rect_filled(
                                    r.rect,
                                    0.0,
                                    w11ui::style::accent(ui.visuals()).gamma_multiply(0.18),
                                );
                            }
                            if r.clicked() {
                                self.sel = i;
                            }
                            if let Some(from) = r.dnd_release_payload::<usize>() {
                                moved = Some((*from, i));
                            } else if r.dnd_hover_payload::<usize>().is_some() {
                                let y = r.rect.top();
                                ui.painter().hline(
                                    r.rect.x_range(),
                                    y,
                                    egui::Stroke::new(2.0, w11ui::style::accent(ui.visuals())),
                                );
                            }
                        }
                    });
            });
        if let Some((from, to)) = moved
            && from != to
        {
            let e = self.rows.remove(from);
            self.rows.insert(to, e);
            self.sel = to;
        }
        // message of the selected row, for a reword
        ui.add_space(6.0);
        let e = &mut self.rows[self.sel];
        if e.action == Action::Reword {
            ui.label(tr!("rebase.new_message"));
            let r = egui::TextEdit::multiline(&mut e.message)
                .desired_rows(3)
                .desired_width(f32::INFINITY)
                .show(ui);
            if focus_message {
                r.response.request_focus();
            }
            w11ui::textinput::field(ui, &r, &e.message);
        } else {
            let hint = match e.action {
                Action::Squash => tr!("rebase.squash_hint"),
                Action::Fixup => tr!("rebase.fixup_hint"),
                Action::Edit => tr!("rebase.edit_hint"),
                Action::Drop => tr!("rebase.drop_hint"),
                _ => tr!("rebase.pick_hint"),
            };
            ui.label(
                RichText::new(hint)
                    .small()
                    .color(ui.visuals().weak_text_color()),
            );
        }
        let todo = self.todo();
        let problem = check(&todo);
        ui.with_layout(Layout::bottom_up(Align::Max), |ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .add(w11ui::button::standard(tr!("dialog.cancel")).dialog())
                    .clicked()
                {
                    out = RebaseOut::Cancel;
                }
                let b = w11ui::button::accent(tr!("rebase.start")).dialog();
                if ui
                    .add_enabled(problem.is_none(), b)
                    .on_hover_text("Ctrl+Enter")
                    .clicked()
                    || start && problem.is_none()
                {
                    out = RebaseOut::Start(self.base.clone(), todo.clone());
                }
                if let Some(p) = &problem {
                    ui.label(
                        RichText::new(p)
                            .small()
                            .color(w11ui::tokens::colors(ui.visuals()).danger),
                    );
                }
            });
        });
        out
    }
}
