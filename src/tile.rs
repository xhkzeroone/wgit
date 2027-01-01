//! The live tile on the dock's Start screen (`w11ui::tile`, rules:
//! `w11ui/docs/design/6-tiles.md`): the recent repositories and what waits in them (changes not
//! committed, commits not pushed or not pulled, against the last fetch: no network). The badge is
//! the number of repositories with something waiting. Written when a repository's status is read
//! (at most every 20 s), and by `wgit --tile`, which the dock runs every 15 minutes (`X-W11-Tile`).

use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use w11ui::tile::{Frame, Template, Tile};

pub const DESKTOP_ID: &str = "wgit";
/// Repositories looked at (the most recent first).
const REPOS: usize = 8;

/// What waits in one repository.
struct Repo {
    name: String,
    branch: String,
    changes: usize,
    ahead: usize,
    behind: usize,
}

impl Repo {
    fn waiting(&self) -> bool {
        self.changes > 0 || self.ahead > 0 || self.behind > 0
    }

    /// "3 changes · 2 to push", or "Up to date".
    fn summary(&self) -> String {
        let mut parts = vec![];
        if self.changes > 0 {
            parts.push(if self.changes == 1 { tr!("tile.change_one") } else { tr!("tile.changes", n = self.changes) });
        }
        if self.ahead > 0 {
            parts.push(tr!("tile.to_push", n = self.ahead));
        }
        if self.behind > 0 {
            parts.push(tr!("tile.to_pull", n = self.behind));
        }
        if parts.is_empty() {
            tr!("tile.clean")
        } else {
            parts.join(" · ")
        }
    }
}

/// `git status --porcelain=v2 --branch` of one repository (no network, no lock: the optional
/// locks flag keeps the index untouched, so a running git in another window is not disturbed).
fn look(root: &Path) -> Option<Repo> {
    let o = crate::git::run(
        root,
        &["--no-optional-locks", "status", "--porcelain=v2", "--branch"],
        None,
    );
    if !o.ok {
        return None;
    }
    let mut r = Repo {
        name: root
            .file_name()
            .map_or_else(|| root.display().to_string(), |n| n.to_string_lossy().into_owned()),
        branch: String::new(),
        changes: 0,
        ahead: 0,
        behind: 0,
    };
    for l in o.stdout.lines() {
        if let Some(h) = l.strip_prefix("# branch.head ") {
            r.branch = h.trim().to_string();
        } else if let Some(ab) = l.strip_prefix("# branch.ab ") {
            for w in ab.split_whitespace() {
                if let Some(n) = w.strip_prefix('+') {
                    r.ahead = n.parse().unwrap_or(0);
                } else if let Some(n) = w.strip_prefix('-') {
                    r.behind = n.parse().unwrap_or(0);
                }
            }
        } else if !l.starts_with('#') && !l.is_empty() {
            r.changes += 1;
        }
    }
    if r.branch == "(detached)" {
        r.branch = tr!("tile.detached");
    }
    Some(r)
}

fn build() -> Option<Tile> {
    let repos: Vec<Repo> = crate::session::recent()
        .iter()
        .map(Path::new)
        .filter(|p| p.is_dir())
        .take(REPOS)
        .filter_map(look)
        .collect();
    let first = repos.first()?;
    let waiting = repos.iter().filter(|r| r.waiting()).count();
    let mut frames = vec![];
    // the repository opened last: name, branch, what waits
    frames.push(Frame {
        template: Template::Text,
        title: first.name.clone(),
        lines: vec![first.branch.clone(), first.summary()],
        ..Default::default()
    });
    // the list: repositories with something waiting first, then the rest (as recent)
    let mut order: Vec<&Repo> = repos.iter().filter(|r| r.waiting()).collect();
    order.extend(repos.iter().filter(|r| !r.waiting()));
    let lines: Vec<String> = order
        .iter()
        .take(6)
        .map(|r| format!("{} · {}", r.name, r.summary()))
        .collect();
    frames.push(Frame {
        template: Template::List,
        title: if waiting > 0 {
            tr!("tile.waiting", n = waiting)
        } else {
            tr!("tile.all_clean")
        },
        lines,
        ..Default::default()
    });
    Some(Tile {
        frames,
        badge: (waiting > 0).then_some(waiting as u32),
        // the dock refreshes it every 15 minutes; older than two hours, it says too little
        expires: Some(w11ui::tile::now() + 2 * 3600),
        ..Default::default()
    })
}

/// Writes the tile (or clears it when no repository was opened yet).
pub fn publish() {
    let r = match build() {
        Some(t) => w11ui::tile::publish(DESKTOP_ID, &t),
        None => w11ui::tile::clear(DESKTOP_ID),
    };
    if let Err(e) = r {
        eprintln!("wgit: tile: {e}");
    }
}

static BUSY: AtomicBool = AtomicBool::new(false);
static LAST: Mutex<Option<Instant>> = Mutex::new(None);

/// [`publish`] on a worker thread; at most one at a time and once every 20 s (the window reads
/// a repository's status often).
pub fn publish_soon() {
    {
        let Ok(mut last) = LAST.lock() else { return };
        if last.is_some_and(|t| t.elapsed() < Duration::from_secs(20)) {
            return;
        }
        *last = Some(Instant::now());
    }
    if BUSY.swap(true, Ordering::AcqRel) {
        return;
    }
    std::thread::spawn(|| {
        publish();
        BUSY.store(false, Ordering::Release);
    });
}

/// `wgit --tile`: write the tile, exit.
pub fn run() -> i32 {
    publish();
    0
}
