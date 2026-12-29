//! How History is shown, kept between runs in `~/.config/wgit/history.json`.

use std::sync::Mutex;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LogView {
    /// By commit date instead of topology.
    pub date_order: bool,
    pub author: bool,
    pub date: bool,
    pub hash: bool,
}

impl Default for LogView {
    fn default() -> Self {
        LogView {
            date_order: false,
            author: true,
            date: true,
            hash: true,
        }
    }
}

static VIEW: Mutex<Option<LogView>> = Mutex::new(None);

fn file() -> std::path::PathBuf {
    w11ui::xdg::config_home().join("wgit").join("history.json")
}

/// The log view of the tab being drawn (each repository tab keeps its own: see `use_log_view`).
pub fn log_view() -> LogView {
    let mut g = VIEW.lock().unwrap_or_else(|e| e.into_inner());
    *g.get_or_insert_with(saved_log_view)
}

/// The view last chosen in any tab, as saved: what a new tab starts with.
pub fn saved_log_view() -> LogView {
    let v: serde_json::Value = std::fs::read_to_string(file())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    let d = LogView::default();
    let b = |k: &str, def: bool| v[k].as_bool().unwrap_or(def);
    LogView {
        date_order: b("date_order", d.date_order),
        author: b("author", d.author),
        date: b("date", d.date),
        hash: b("hash", d.hash),
    }
}

/// The log view of the tab drawn now (set before its frame, not saved).
pub fn use_log_view(o: LogView) {
    *VIEW.lock().unwrap_or_else(|e| e.into_inner()) = Some(o);
}

/// A change in the tab drawn now: shown there, saved for the tabs opened next.
pub fn set_log_view(o: LogView) {
    *VIEW.lock().unwrap_or_else(|e| e.into_inner()) = Some(o);
    let v = serde_json::json!({
        "date_order": o.date_order, "author": o.author, "date": o.date, "hash": o.hash,
    });
    let p = file();
    if let Some(d) = p.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let _ = std::fs::write(p, v.to_string());
}
