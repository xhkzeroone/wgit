//! Open tabs of each window (to reopen them next time) and recently opened repositories.
//! Stored in `~/.config/wgit/session.json`.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Default, Clone, PartialEq)]
pub struct WindowTabs {
    pub tabs: Vec<String>,
    pub active: usize,
}

#[derive(Serialize, Deserialize, Default)]
struct State {
    /// Process id of the window -> its repositories.
    #[serde(default)]
    windows: BTreeMap<String, WindowTabs>,
    #[serde(default)]
    recent: Vec<String>,
}

fn file() -> PathBuf {
    w11ui::xdg::config_home().join("wgit").join("session.json")
}

fn load() -> State {
    std::fs::read(file())
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn save(s: &State) {
    let f = file();
    if let Some(d) = f.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let tmp = f.with_extension("json.tmp");
    if let Ok(b) = serde_json::to_vec_pretty(s) {
        if std::fs::write(&tmp, b).is_ok() {
            let _ = std::fs::rename(&tmp, &f);
        }
    }
}

fn alive(pid: &str) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/comm")).is_ok_and(|c| c.trim() == "wgit")
}

/// Remember the tabs of this window (no tabs = forget the window).
pub fn save_window(w: &WindowTabs) {
    let mut s = load();
    let me = std::process::id().to_string();
    if w.tabs.is_empty() {
        s.windows.remove(&me);
    } else {
        s.windows.insert(me, w.clone());
    }
    save(&s);
}

/// Tabs of the windows of the previous session (windows that are gone), and forget them.
pub fn take_previous() -> WindowTabs {
    let mut s = load();
    let mut out = WindowTabs::default();
    let dead: Vec<String> = s.windows.keys().filter(|p| !alive(p)).cloned().collect();
    for pid in dead {
        if let Some(w) = s.windows.remove(&pid) {
            if out.tabs.is_empty() {
                out.active = w.active;
            }
            for t in w.tabs {
                if !out.tabs.contains(&t) {
                    out.tabs.push(t);
                }
            }
        }
    }
    save(&s);
    out
}

pub fn recent() -> Vec<String> {
    load().recent
}

pub fn add_recent(path: &str) {
    let mut s = load();
    s.recent.retain(|p| p != path);
    s.recent.insert(0, path.to_owned());
    s.recent.truncate(12);
    save(&s);
}

pub fn remove_recent(path: &str) {
    let mut s = load();
    s.recent.retain(|p| p != path);
    save(&s);
}
