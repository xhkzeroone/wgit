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
mod views;
mod web;

fn usage() {
    println!(
        "wgit {}\n\nUsage: wgit [--new-window] [FOLDER…]\n\n  FOLDER          open the Git repository that contains FOLDER (one tab each)\n  --new-window    start with an empty window instead of reopening the last session",
        env!("CARGO_PKG_VERSION")
    );
}

fn main() -> eframe::Result {
    let mut paths = vec![];
    let mut restore = true;
    for a in std::env::args_os().skip(1) {
        match a.to_str().unwrap_or("") {
            "--new-window" => restore = false,
            "-h" | "--help" => {
                usage();
                return Ok(());
            }
            "--version" => {
                println!("wgit {}", env!("CARGO_PKG_VERSION"));
                return Ok(());
            }
            _ => paths.push(std::path::PathBuf::from(a)),
        }
    }
    let lang = w11ui::i18n::detect(&["en", "vi"]);
    w11ui::i18n::set(&lang);
    let mut opts = w11ui::chrome::native_options("WGit", "wgit", [1200.0, 760.0]);
    opts.viewport = opts.viewport.with_min_inner_size([640.0, 400.0]);
    eframe::run_native(
        "wgit",
        opts,
        Box::new(move |cc| Ok(Box::new(app::App::new(cc, paths, restore)))),
    )
}
