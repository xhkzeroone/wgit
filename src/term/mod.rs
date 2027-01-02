//! The Terminal tool window (IntelliJ's, Alt+F12): shells in tabs, started in the
//! repository's folder. The terminal itself (PTY, VT state, drawing, keys, selection) is
//! wterminal's code.

pub mod boxdraw;
pub mod colors;
pub mod fonts;
pub mod handoff;
pub mod pty;
pub mod session;
pub mod view;

use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use alacritty_terminal::grid::Scroll;
use alacritty_terminal::index::{Column, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use egui::{Event, Key, Modifiers, Rect, Sense, Ui, pos2, vec2};

use session::{Options, Session, Size};
use view::{MenuAction, Metrics, PaneView};

/// Font size of the terminal text.
const FONT: f32 = 13.0;

struct Tab {
    s: Arc<Session>,
    view: PaneView,
}

/// The terminals of one repository tab.
#[derive(Default)]
pub struct Panel {
    tabs: Vec<Tab>,
    active: usize,
    /// Give the keyboard to the terminal on the next frame (opened, tab switched or closed).
    focus_next: bool,
    /// The terminal has the keyboard: set by a click in it, cleared by a click elsewhere or
    /// when a text box takes the focus (our own flag, as egui's focus is lost whenever the
    /// terminal is not drawn for a frame).
    keyboard: bool,
    /// The input method just changed the text: its surrounding text is held back a moment.
    ime_hold: Option<(Instant, Option<String>)>,
    /// Keyboard events taken from the frame's input while the terminal has the keyboard.
    pending: Vec<Event>,
    /// The next paste event is ours (the menu's Paste, Ctrl+Shift+V, Shift+Insert), not Ctrl+V.
    paste_requested: bool,
    /// Ctrl+Shift+V or Shift+Insert was pressed: ask the window for the clipboard this frame.
    paste_key: bool,
    /// Where the terminal was drawn (for the input method).
    area: Option<Rect>,
    /// Closing this terminal (its session id) was asked while a program runs in it.
    confirm_close: Option<(u64, String)>,
}

/// What the window asks of the app.
#[derive(Default)]
pub struct PanelOut {
    /// The last terminal closed: hide the window.
    pub hide: bool,
    pub copy: Option<String>,
    pub open_link: Option<String>,
}

/// The terminal fonts (the system monospace font, Nerd symbols) added to the app's fonts,
/// again if the app's fonts were replaced (the system font changed). Returns which faces exist.
fn ensure_fonts(ctx: &egui::Context) -> fonts::Faces {
    let key = egui::Id::NULL.with("wgit_terminal_faces");
    let pass = ctx.cumulative_pass_nr();
    let known = ctx.data(|d| d.get_temp::<(fonts::Faces, u64)>(key));
    // set_fonts takes effect on the next pass: do not build twice meanwhile
    if fonts::ready(ctx) || known.is_some_and(|(_, at)| pass <= at + 2) {
        return known.map(|k| k.0).unwrap_or_default();
    }
    let base = ctx.fonts(|f| f.definitions().clone());
    let (defs, faces) = fonts::build(&base, "");
    ctx.set_fonts(defs);
    ctx.data_mut(|d| d.insert_temp(key, (faces, pass)));
    faces
}

fn options() -> Options {
    Options {
        scrollback: 10_000,
        cursor: alacritty_terminal::vte::ansi::CursorShape::Block,
        blink: false,
    }
}

fn scheme(ui: &Ui) -> &'static colors::Scheme {
    if ui.visuals().dark_mode {
        &colors::DARK
    } else {
        &colors::LIGHT
    }
}

/// The user's shell, as a login shell (like wterminal's default profile).
fn shell(cwd: &Path) -> pty::Command {
    let program = std::env::var("SHELL")
        .ok()
        .filter(|s| !s.is_empty() && Path::new(s).exists())
        .unwrap_or_else(|| "/bin/bash".into());
    pty::Command {
        program,
        args: vec![],
        login: true,
        cwd: Some(cwd.to_path_buf()),
    }
}

impl Panel {
    /// The terminal gets what is typed (no text box has the keyboard).
    pub fn has_keyboard(&self, ctx: &egui::Context) -> bool {
        self.keyboard && !self.tabs.is_empty() && ctx.memory(|m| m.focused().is_none())
    }

    /// Opening the window: a first terminal if there is none, and the keyboard goes to it.
    pub fn opened(&mut self) {
        self.focus_next = true;
    }

    /// Offer the running terminals to another window (the repository tab is moving there);
    /// `None` when there is none. They keep running here until the other window takes them.
    pub fn offer(&self, shown: bool) -> Option<std::io::Result<handoff::Offer>> {
        let live: Vec<Arc<Session>> = self
            .tabs
            .iter()
            .filter(|t| t.s.exit_code().is_none())
            .map(|t| t.s.clone())
            .collect();
        if live.is_empty() {
            return None;
        }
        let active = self.tabs[..self.active.min(self.tabs.len())]
            .iter()
            .filter(|t| t.s.exit_code().is_none())
            .count()
            .min(live.len() - 1);
        Some(handoff::offer(active, shown, live))
    }

    /// Take the terminals offered at `path` by another window: they are added after the ones
    /// here, the one chosen there is chosen. Returns whether the tool window was open there.
    pub fn take(&mut self, ctx: &egui::Context, path: &Path) -> std::io::Result<bool> {
        let (st, fds) = handoff::take(path)?;
        let sc = if ctx.global_style().visuals.dark_mode {
            &colors::DARK
        } else {
            &colors::LIGHT
        };
        let first = self.tabs.len();
        for (p, fd) in st.panes.into_iter().zip(fds) {
            let size = Size {
                cols: p.cols.max(2),
                rows: p.rows.max(1),
            };
            let s = Session::adopt(ctx, fd, p.pid, size, &options(), sc, p.replay.into_bytes(), p.title)?;
            s.pty.nudge();
            self.tabs.push(Tab {
                s,
                view: PaneView::default(),
            });
        }
        if self.tabs.len() > first {
            self.active = (first + st.active).min(self.tabs.len() - 1);
            self.focus_next = true;
        }
        Ok(st.shown)
    }

    fn new_tab(&mut self, ui: &Ui, cwd: &Path) {
        let cmd = shell(cwd);
        let size = Size { cols: 80, rows: 24 };
        match Session::spawn(ui.ctx(), &cmd, size, &options(), scheme(ui)) {
            Ok(s) => {
                self.tabs.push(Tab {
                    s,
                    view: PaneView::default(),
                });
                self.active = self.tabs.len() - 1;
                self.focus_next = true;
            }
            Err(e) => eprintln!("{}: {e}", cmd.program),
        }
    }

    /// The programs running in its terminals in the shell's place (htop, `git push`…):
    /// closing them ends them, so the window asks first.
    pub fn running(&self) -> Vec<String> {
        self.tabs.iter().filter_map(|t| t.s.running()).collect()
    }

    /// Close a terminal; one with a program running in it asks first.
    fn ask_close(&mut self, i: usize) {
        match self.tabs.get(i).and_then(|t| t.s.running()) {
            Some(p) => self.confirm_close = Some((self.tabs[i].s.id, p)),
            None => self.close_tab(i),
        }
    }

    /// The question of `ask_close`: a program runs there; closing ends it.
    fn confirm_close_dialog(&mut self, ctx: &egui::Context, out: &mut PanelOut) {
        let Some((id, _)) = self.confirm_close.clone() else { return };
        let Some(i) = self.tabs.iter().position(|t| t.s.id == id) else {
            self.confirm_close = None;
            return;
        };
        // it ended meanwhile: nothing to ask any more
        let Some(prog) = self.tabs[i].s.running() else {
            self.confirm_close = None;
            self.close_tab(i);
            if self.tabs.is_empty() {
                out.hide = true;
            }
            return;
        };
        let (mut yes, mut no) = (false, false);
        let open = w11ui::chrome::dialog_window(
            ctx,
            "term_confirm_close",
            &tr!("term.close_running_title"),
            [w11ui::tokens::DIALOG_W, 160.0],
            |ui| {
                w11ui::chrome::dialog_body(
                    ui,
                    |ui| {
                        ui.add(egui::Label::new(tr!("term.close_running", prog = prog)).wrap());
                    },
                    |ui| {
                        if ui.add(w11ui::button::danger(tr!("term.close_anyway")).dialog()).clicked() {
                            yes = true;
                        }
                        if ui.add(w11ui::button::standard(tr!("term.keep_open")).dialog()).clicked() {
                            no = true;
                        }
                    },
                );
            },
        );
        if yes {
            self.close_tab(i);
            if self.tabs.is_empty() {
                out.hide = true;
            }
        }
        if yes || no || !open {
            self.confirm_close = None;
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(300));
    }

    fn close_tab(&mut self, i: usize) {
        if i < self.tabs.len() {
            self.tabs.remove(i);
            if i < self.active {
                self.active -= 1;
            }
            self.active = self.active.min(self.tabs.len().saturating_sub(1));
            // the click on × took the keyboard away: the terminal shown now gets it
            self.focus_next = true;
        }
    }

    /// The window: the tabs row (title, terminals, +) and the active terminal.
    pub fn ui(&mut self, ui: &mut Ui, cwd: &Path) -> PanelOut {
        let mut out = PanelOut::default();
        let ctx = ui.ctx().clone();
        let faces = ensure_fonts(&ctx);
        self.confirm_close_dialog(&ctx, &mut out);
        if pty::has_orphans() {
            pty::reap_orphans();
        }
        // a shell that ended closes its tab, as in IntelliJ
        let before = self.tabs.len();
        self.tabs.retain(|t| t.s.exit_code().is_none());
        if self.tabs.len() != before {
            self.active = self.active.min(self.tabs.len().saturating_sub(1));
            self.focus_next = true;
            if self.tabs.is_empty() {
                out.hide = true;
                return out;
            }
        }
        if self.tabs.is_empty() {
            self.new_tab(ui, cwd);
        }
        self.header(ui, cwd);
        let Some(t) = self.tabs.get_mut(self.active) else {
            return out;
        };
        t.s.set_scheme(scheme(ui));
        let sc = scheme(ui);
        let rect = ui.available_rect_before_wrap();
        ui.painter().rect_filled(rect, 0.0, sc.bg);
        let m = Metrics::new(&ctx, FONT, faces);
        let focused = self.keyboard && ctx.memory(|m| m.focused().is_none());
        let win_focused = ctx.input(|i| i.viewport().focused.unwrap_or(true));
        let p = view::show(
            ui,
            rect,
            &t.s,
            &mut t.view,
            focused && win_focused,
            &m,
            sc,
            false,
            1.0,
        );
        self.area = Some(rect);
        // the terminal takes the keyboard when clicked (or opened); its keys are taken from
        // the frame's input before the app sees them (see `take_input`)
        let pressed_outside = ctx.input(|i| {
            i.pointer.any_pressed() && i.pointer.press_origin().is_some_and(|p| !rect.contains(p))
        });
        if p.clicked || p.menu.is_some() || std::mem::take(&mut self.focus_next) {
            self.keyboard = true;
            // a text box that had the keyboard gives it up
            if let Some(id) = ctx.memory(|m| m.focused()) {
                ctx.memory_mut(|m| m.surrender_focus(id));
            }
        } else if pressed_outside || ctx.memory(|m| m.focused().is_some()) {
            self.keyboard = false;
        }
        let events = std::mem::take(&mut self.pending);
        if let Some(c) = self.feed(&ctx, events) {
            out.copy = Some(c);
        }
        if let Some(c) = p.copy {
            out.copy = Some(c);
        }
        if let Some(u) = p.open_link {
            out.open_link = Some(u);
        }
        if p.menu == Some(MenuAction::Paste) || std::mem::take(&mut self.paste_key) {
            self.paste_requested = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
        }
        match p.menu {
            Some(MenuAction::Copy) => out.copy = self.selection(),
            Some(MenuAction::Paste) => {}
            Some(MenuAction::SelectAll) => self.select_all(),
            Some(MenuAction::Clear) => {
                if let Some(t) = self.tabs.get(self.active) {
                    {
                        let mut term = t.s.term.lock();
                        term.grid_mut().clear_history();
                        term.scroll_display(Scroll::Bottom);
                        term.selection = None;
                    }
                    // the screen too: the shell draws a fresh prompt
                    t.s.write(vec![0x0c]);
                }
            }
            Some(MenuAction::CloseTab) => {
                self.ask_close(self.active);
                if self.tabs.is_empty() {
                    out.hide = true;
                }
            }
            Some(MenuAction::OpenLink(u)) => out.open_link = Some(u),
            Some(MenuAction::CopyLink(u)) => out.copy = Some(u),
            None => {}
        }
        out
    }

    fn header(&mut self, ui: &mut Ui, cwd: &Path) {
        let mut close = None;
        let mut new = false;
        ui.horizontal(|ui| {
            ui.set_height(34.0);
            ui.add_space(10.0);
            ui.label(egui::RichText::new(tr!("tw.terminal")).strong());
            ui.add_space(8.0);
            ui.spacing_mut().item_spacing.x = 2.0;
            for (i, t) in self.tabs.iter().enumerate() {
                let name =
                    t.s.title()
                        .filter(|x| !x.trim().is_empty())
                        .unwrap_or_else(|| tr!("term.local"));
                let on = i == self.active;
                let g = ui.painter().layout_no_wrap(
                    name,
                    egui::TextStyle::Body.resolve(ui.style()),
                    ui.visuals().text_color(),
                );
                let w = (g.size().x + 40.0).min(240.0);
                let (r, resp) = ui.allocate_exact_size(vec2(w, 26.0), Sense::click());
                let fill = if on {
                    ui.visuals().selection.bg_fill.gamma_multiply(0.5)
                } else if resp.hovered() {
                    ui.visuals().widgets.hovered.weak_bg_fill
                } else {
                    egui::Color32::TRANSPARENT
                };
                ui.painter().rect_filled(r, 4.0, fill);
                let clip = Rect::from_min_max(r.min, pos2(r.max.x - 24.0, r.max.y));
                ui.painter().with_clip_rect(clip).galley(
                    pos2(r.min.x + 10.0, r.center().y - g.size().y / 2.0),
                    g,
                    ui.visuals().text_color(),
                );
                let x =
                    Rect::from_center_size(pos2(r.max.x - 13.0, r.center().y), vec2(16.0, 16.0));
                let xr = ui.interact(x, ui.scope_id().with(("term_close", i)), Sense::click());
                if resp.hovered() || xr.hovered() || on {
                    if xr.hovered() {
                        ui.painter()
                            .rect_filled(x, 3.0, ui.visuals().widgets.hovered.bg_fill);
                    }
                    w11ui::icons::paint(
                        ui.painter(),
                        x.shrink(3.0),
                        w11ui::icons::Icon::Close,
                        ui.visuals().weak_text_color(),
                    );
                }
                if xr.clicked() {
                    close = Some(i);
                } else if resp.clicked() {
                    self.active = i;
                    self.focus_next = true;
                }
                if resp.middle_clicked() {
                    close = Some(i);
                }
            }
            let (r, resp) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::click());
            if resp.hovered() {
                ui.painter()
                    .rect_filled(r, 4.0, ui.visuals().widgets.hovered.weak_bg_fill);
            }
            w11ui::icons::paint(
                ui.painter(),
                r.shrink(5.0),
                w11ui::icons::Icon::Plus,
                ui.visuals().text_color(),
            );
            if resp.on_hover_text(tr!("term.new_tab")).clicked() {
                new = true;
            }
        });
        if let Some(i) = close {
            self.ask_close(i);
        }
        if new {
            self.new_tab(ui, cwd);
        }
        let r = ui.available_rect_before_wrap();
        ui.painter().hline(
            r.x_range(),
            r.min.y,
            egui::Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color),
        );
    }

    fn selection(&self) -> Option<String> {
        let t = self.tabs.get(self.active)?;
        t.s.term
            .lock()
            .selection_to_string()
            .filter(|s| !s.is_empty())
    }

    fn select_all(&self) {
        let Some(t) = self.tabs.get(self.active) else {
            return;
        };
        use alacritty_terminal::grid::Dimensions;
        let mut term = t.s.term.lock();
        let g = term.grid();
        let top = Point::new(
            alacritty_terminal::index::Line(-(g.history_size() as i32)),
            Column(0),
        );
        let bottom = Point::new(
            alacritty_terminal::index::Line(g.screen_lines() as i32 - 1),
            g.last_column(),
        );
        let mut sel = Selection::new(SelectionType::Simple, top, Side::Left);
        sel.update(bottom, Side::Right);
        term.selection = Some(sel);
    }

    /// While the terminal has the keyboard, its keys, text, pastes and input method events
    /// leave the frame's input (so Ctrl+W, Ctrl+K, Tab, the arrows… reach the shell, not the
    /// app); only the app's window switching keys stay. egui turns Ctrl+C / Ctrl+X / Ctrl+V
    /// into clipboard events: in a terminal they are ^C, ^X, ^V, and Ctrl+Shift+C /
    /// Ctrl+Shift+V copy and paste.
    pub fn take_input(&mut self, raw: &mut egui::RawInput, mods: Modifiers) {
        let ctrl = Modifiers {
            ctrl: true,
            command: true,
            shift: mods.shift,
            ..Default::default()
        };
        let app_key = |key: Key, m: Modifiers| {
            (m.alt && !m.ctrl && matches!(key, Key::F12 | Key::Num0 | Key::Num9))
                || (m.ctrl && matches!(key, Key::Tab | Key::PageUp | Key::PageDown))
        };
        let mut keep = vec![];
        for e in std::mem::take(&mut raw.events) {
            let e = match e {
                Event::Copy => key_event(Key::C, ctrl),
                Event::Cut => key_event(Key::X, ctrl),
                Event::Paste(_) if !std::mem::take(&mut self.paste_requested) => key_event(Key::V, ctrl),
                // egui (0.38) makes a paste event only for Ctrl+V: Ctrl+Shift+V and Shift+Insert,
                // the terminal's paste keys, arrive as keys and ask for the clipboard
                Event::Key { key, pressed, modifiers: m, .. }
                    if (key == Key::V && m.ctrl && m.shift && !m.alt)
                        || (key == Key::Insert && m.shift && !m.ctrl && !m.alt) =>
                {
                    if pressed {
                        self.paste_key = true;
                    }
                    continue;
                }
                e => e,
            };
            match &e {
                Event::Key { key, modifiers, .. } if app_key(*key, *modifiers) => keep.push(e),
                Event::Key { .. } | Event::Text(_) | Event::Paste(_) | Event::Ime(_) => {
                    self.pending.push(e)
                }
                _ => keep.push(e),
            }
        }
        raw.events = keep;
    }

    /// Writes what was typed to the active terminal. Returns the selection for Ctrl+Shift+C.
    fn feed(&mut self, ctx: &egui::Context, events: Vec<Event>) -> Option<String> {
        if events.is_empty() {
            return None;
        }
        let mods = ctx.input(|i| i.modifiers);
        let mut copy = None;
        let sel = self.selection();
        let t = self.tabs.get_mut(self.active)?;
        let s = t.s.clone();
        let mode = *s.term.lock().mode();
        let mut typed = false;
        let mut ime_edit = false;
        for ev in events {
            match ev {
                Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => {
                    // Ctrl+Shift+C copies, and Ctrl+C when something is selected
                    if modifiers.ctrl && modifiers.shift && key == Key::C {
                        copy = sel.clone();
                        continue;
                    }
                    if modifiers.ctrl && !modifiers.shift && key == Key::C && sel.is_some() {
                        copy = sel.clone();
                        s.term.lock().selection = None;
                        continue;
                    }
                    if let Some(b) = view::key_bytes(key, modifiers, mode) {
                        s.write(b);
                        typed = true;
                    }
                }
                Event::Text(text) => {
                    if mods.ctrl && !mods.alt {
                        continue;
                    }
                    let mut b = vec![];
                    if mods.alt && !mods.ctrl {
                        b.push(0x1b);
                    }
                    b.extend_from_slice(text.as_bytes());
                    s.write(b);
                    typed = true;
                }
                Event::Paste(text) => {
                    s.write(view::paste_bytes(&text, mode));
                    typed = true;
                }
                Event::Ime(ime) => match ime {
                    egui::ImeEvent::Commit(text) => {
                        t.view.preedit.clear();
                        s.write(text.into_bytes());
                        typed = true;
                        ime_edit = true;
                    }
                    egui::ImeEvent::Preedit { text, .. } => t.view.preedit = text,
                    egui::ImeEvent::DeleteSurrounding { before_chars, .. } => {
                        s.write(vec![0x7f; before_chars]);
                        ime_edit = true;
                    }
                    _ => {}
                },
                _ => {}
            }
        }
        if typed {
            let mut term = s.term.lock();
            term.scroll_display(Scroll::Bottom);
            term.selection = None;
            t.view.blink_epoch = Some(Instant::now());
        }
        if ime_edit {
            self.ime_hold = Some((Instant::now(), None));
        }
        copy
    }

    /// Where the input method's window goes, and the text around the cursor for it.
    pub fn ime(
        &mut self,
        ctx: &egui::Context,
    ) -> Option<(
        egui::output::IMEOutput,
        Option<w11ui::textinput::Surrounding>,
    )> {
        if !self.has_keyboard(ctx) {
            return None;
        }
        let t = self.tabs.get(self.active)?;
        let r = t.view.cursor_rect?;
        let mut around = view::surrounding(&t.s.term.lock());
        if let Some((since, held)) = &mut self.ime_hold {
            let now = around.as_ref().map(|a| a.text.clone());
            let held = held.get_or_insert_with(|| now.clone().unwrap_or_default());
            if since.elapsed() < std::time::Duration::from_millis(150)
                && now.as_deref().unwrap_or("") == held.as_str()
            {
                around = None;
                ctx.request_repaint_after(std::time::Duration::from_millis(10));
            } else {
                self.ime_hold = None;
            }
        }
        let purpose = if t.s.password_input() {
            egui::IMEPurpose::Password
        } else {
            egui::IMEPurpose::Terminal
        };
        let out = egui::output::IMEOutput {
            purpose,
            rect: self.area.unwrap_or(r),
            cursor_rect: r,
            should_interrupt_composition: false,
        };
        Some((out, around))
    }
}

fn key_event(key: Key, modifiers: Modifiers) -> Event {
    Event::Key {
        key,
        physical_key: Some(key),
        pressed: true,
        repeat: false,
        modifiers,
    }
}
