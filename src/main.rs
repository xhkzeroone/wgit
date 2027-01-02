rust_i18n::i18n!("locales", fallback = "en");

/// Translate by key, returns `String` (`rust_i18n::t!` returns `Cow`).
macro_rules! tr {
    ($($t:tt)*) => { rust_i18n::t!($($t)*).into_owned() };
}

mod app;
mod blame;
mod compare;
mod diff;
mod gicons;
mod git;
mod graph;
mod jobs;
mod manage;
mod merge;
mod ops;
mod patch;
mod prefs;
mod rebase_dlg;
mod repo;
mod rewrite;
mod session;
mod term;
mod tile;
mod views;
mod web;

/// App id: Wayland app id, and the folder of the single-instance sockets.
pub const APP_ID: &str = "wgit";

fn usage() {
    println!(
        "wgit {}\n\nUsage: wgit [--new-window] [FOLDER…]\n\n  FOLDER          open the Git repository that contains FOLDER (one tab each); with a\n                  window open, the tabs open in the window used last\n  --new-window    open a window of its own, empty unless FOLDERs are given\n                  (without it and without FOLDERs: reopen the last session)\n  --tile          write the live tile of the wdock Start screen, exit",
        env!("CARGO_PKG_VERSION")
    );
}

/// `--take <socket>`: the terminals of the torn-off tab, offered by the window it left.
pub const TAKE_ARG: &str = "--take";

fn main() -> eframe::Result {
    let mut paths = vec![];
    let mut restore = true;
    let mut take = None;
    let mut args = std::env::args_os().skip(1);
    while let Some(a) = args.next() {
        match a.to_str().unwrap_or("") {
            "--new-window" => restore = false,
            // a repository tab torn off another window: its terminals are waiting there
            TAKE_ARG => {
                take = args.next().map(std::path::PathBuf::from);
                restore = false;
            }
            "-h" | "--help" => {
                usage();
                return Ok(());
            }
            "--tile" => {
                // the live tile of the wdock Start screen (X-W11-Tile): write it, exit
                let lang = w11ui::i18n::detect(&["en", "vi"]);
                w11ui::i18n::set(&lang);
                std::process::exit(tile::run());
            }
            "--version" => {
                println!("wgit {}", env!("CARGO_PKG_VERSION"));
                return Ok(());
            }
            _ => {
                let p = std::path::PathBuf::from(a);
                paths.push(std::path::absolute(&p).unwrap_or(p));
            }
        }
    }
    // a window is open: the repositories open as tabs there (the window used last)
    if restore && !paths.is_empty() {
        let list: Vec<String> = paths
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        if w11ui::instance::forward(APP_ID, &list) {
            return Ok(());
        }
    }
    let lang = w11ui::i18n::detect(&["en", "vi"]);
    w11ui::i18n::set(&lang);
    let mut opts = w11ui::chrome::native_options("WGit", APP_ID, [1200.0, 760.0]);
    opts.viewport = opts.viewport.with_min_inner_size([640.0, 400.0]);
    eframe::run_native(
        APP_ID,
        opts,
        Box::new(move |cc| Ok(Box::new(app::App::new(cc, paths, restore, take)))),
    )
}
