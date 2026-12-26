//! Rewriting history: interactive rebase with a todo list made in the app, so git never opens
//! an editor. Rewords and messages of squash groups are applied by `exec git commit --amend`
//! lines; conflicts and "stop to edit" stop the rebase like any other, and the banner continues.

use std::path::Path;

use crate::git;
use crate::repo::Runner;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Pick,
    Reword,
    /// Stop after applying it, to amend it.
    Edit,
    /// Meld into the commit before it, combining the messages.
    Squash,
    /// Meld into the commit before it, keeping that one's message.
    Fixup,
    Drop,
}

impl Action {
    pub const ALL: [Action; 6] = [
        Action::Pick,
        Action::Reword,
        Action::Edit,
        Action::Squash,
        Action::Fixup,
        Action::Drop,
    ];

    pub fn label(self) -> String {
        match self {
            Action::Pick => tr!("rebase.pick"),
            Action::Reword => tr!("rebase.reword"),
            Action::Edit => tr!("rebase.edit"),
            Action::Squash => tr!("rebase.squash"),
            Action::Fixup => tr!("rebase.fixup"),
            Action::Drop => tr!("rebase.drop"),
        }
    }

    /// The key that picks it in the rebase dialog.
    pub fn key(self) -> egui::Key {
        match self {
            Action::Pick => egui::Key::P,
            Action::Reword => egui::Key::R,
            Action::Edit => egui::Key::E,
            Action::Squash => egui::Key::S,
            Action::Fixup => egui::Key::F,
            Action::Drop => egui::Key::D,
        }
    }

    fn verb(self) -> &'static str {
        match self {
            Action::Pick | Action::Reword => "pick",
            Action::Edit => "edit",
            Action::Squash => "squash",
            Action::Fixup => "fixup",
            Action::Drop => "drop",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub hash: String,
    pub subject: String,
    /// Full message, for a reword.
    pub message: String,
    pub action: Action,
}

/// As `git rebase --autosquash` and IntelliJ: each "fixup! S" / "squash! S" commit moves
/// right after the commit S it names (by subject, or by a hash prefix), set to Fixup or Squash.
/// `entries` and the result are oldest first.
pub fn autosquash(entries: Vec<Entry>) -> Vec<Entry> {
    let mut out: Vec<Entry> = Vec::with_capacity(entries.len());
    for mut e in entries {
        let (action, rest) = if let Some(r) = e.subject.strip_prefix("fixup! ") {
            (Action::Fixup, r)
        } else if let Some(r) = e.subject.strip_prefix("squash! ") {
            (Action::Squash, r)
        } else {
            out.push(e);
            continue;
        };
        let rest = rest.to_owned();
        let target = out
            .iter()
            .position(|t| t.subject == rest || (rest.len() >= 4 && t.hash.starts_with(&rest)));
        match target {
            Some(i) => {
                // after the target and the fixups already moved under it
                let mut at = i + 1;
                while at < out.len() && matches!(out[at].action, Action::Fixup | Action::Squash) {
                    at += 1;
                }
                e.action = action;
                out.insert(at, e);
            }
            None => out.push(e),
        }
    }
    out
}

/// The commits from `from` (included) up to HEAD, oldest first, and the base to rebase onto
/// (`None` = `from` is a root commit).
pub fn plan(root: &Path, from: &str) -> Result<(Option<String>, Vec<Entry>), String> {
    let from = git::git(
        root,
        &["rev-parse", "--verify", "-q", &format!("{from}^{{commit}}")],
    )?
    .trim()
    .to_owned();
    if !git::run(root, &["merge-base", "--is-ancestor", &from, "HEAD"], None).ok {
        return Err(tr!("rebase.not_on_branch"));
    }
    let parents = git::git(root, &["rev-list", "--parents", "-n1", &from])?;
    let base = parents.split_whitespace().nth(1).map(str::to_owned);
    let range = match &base {
        Some(b) => format!("{b}..HEAD"),
        None => "HEAD".to_owned(),
    };
    let fs = '\u{1f}';
    let out = git::git(
        root,
        &[
            "log",
            "--reverse",
            "--topo-order",
            &format!("--format=%H{fs}%P{fs}%s{fs}%B\u{1e}"),
            &range,
        ],
    )?;
    let mut v = vec![];
    for rec in out.split('\u{1e}') {
        let rec = rec.trim_start_matches('\n');
        let f: Vec<&str> = rec.splitn(4, fs).collect();
        if f.len() < 4 {
            continue;
        }
        if f[1].split_whitespace().count() > 1 {
            return Err(tr!("rebase.has_merges"));
        }
        v.push(Entry {
            hash: f[0].to_owned(),
            subject: f[2].to_owned(),
            message: f[3].trim_end().to_owned(),
            action: Action::Pick,
        });
    }
    if v.is_empty() {
        return Err(tr!("rebase.nothing"));
    }
    Ok((base, v))
}

/// A problem with the plan that git would refuse, for the dialog to show.
pub fn check(entries: &[Entry]) -> Option<String> {
    let first = entries.iter().find(|e| e.action != Action::Drop)?;
    if matches!(first.action, Action::Squash | Action::Fixup) {
        return Some(tr!("rebase.first_squash"));
    }
    if entries
        .iter()
        .any(|e| e.action == Action::Reword && e.message.trim().is_empty())
    {
        return Some(tr!("rebase.empty_message"));
    }
    None
}

/// Runs the rebase. `entries` oldest first.
pub fn run(
    r: &mut Runner,
    git_dir: &Path,
    base: Option<&str>,
    entries: &[Entry],
) -> Result<String, String> {
    if let Some(e) = check(entries) {
        return Err(e);
    }
    let work = git_dir.join("wgit-rebase");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    let quote = |p: &Path| format!("'{}'", p.to_string_lossy().replace('\'', "'\\''"));
    let mut todo = String::new();
    for (i, e) in entries.iter().enumerate() {
        todo.push_str(&format!("{} {}\n", e.action.verb(), e.hash));
        if e.action == Action::Reword {
            let file = work.join(format!("msg-{i}"));
            std::fs::write(&file, &e.message).map_err(|e| e.to_string())?;
            todo.push_str(&format!(
                "exec git commit --amend --allow-empty --no-verify --quiet --cleanup=strip -F {}\n",
                quote(&file)
            ));
        }
    }
    let todo_file = work.join("todo");
    std::fs::write(&todo_file, todo).map_err(|e| e.to_string())?;
    let editor = format!("cp {}", quote(&todo_file));
    let mut args = vec!["rebase", "--interactive", "--autostash", "--no-autosquash"];
    args.push(base.unwrap_or("--root"));
    let res = r.git_env(&args, &[("GIT_SEQUENCE_EDITOR", &editor)]);
    // a stopped rebase still needs the message files of its remaining `exec` lines
    if git::in_progress(git_dir).is_none() {
        let _ = std::fs::remove_dir_all(&work);
    }
    res
}

/// One change to one commit, as a plan of its own.
pub fn single(
    root: &Path,
    hash: &str,
    action: Action,
    message: Option<String>,
) -> Result<(Option<String>, Vec<Entry>), String> {
    let (base, mut v) = plan(root, hash)?;
    if let Some(e) = v.first_mut() {
        e.action = action;
        if let Some(m) = message {
            e.message = m;
        }
    }
    Ok((base, v))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn autosquash_moves_fixups() {
        let e = |h: &str, s: &str| Entry {
            hash: h.into(),
            subject: s.into(),
            message: s.into(),
            action: Action::Pick,
        };
        let out = autosquash(vec![
            e("aaaa1", "Add cart"),
            e("bbbb2", "Docs"),
            e("cccc3", "fixup! Add cart"),
            e("dddd4", "squash! aaaa1"),
            e("eeee5", "fixup! Gone"),
        ]);
        let got: Vec<(&str, Action)> = out.iter().map(|x| (x.hash.as_str(), x.action)).collect();
        assert_eq!(
            got,
            vec![
                ("aaaa1", Action::Pick),
                ("cccc3", Action::Fixup),
                ("dddd4", Action::Squash),
                ("bbbb2", Action::Pick),
                ("eeee5", Action::Pick),
            ]
        );
    }

    fn repo(name: &str) -> std::path::PathBuf {
        let d = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target/test-repos")
            .join(name);
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let git = |a: &[&str]| {
            assert!(
                Command::new("git")
                    .args(a)
                    .current_dir(&d)
                    .output()
                    .unwrap()
                    .status
                    .success()
            )
        };
        git(&["init", "-q", "-b", "main"]);
        git(&["config", "user.name", "Test"]);
        git(&["config", "user.email", "test@example.com"]);
        for i in 1..=5 {
            std::fs::write(d.join(format!("{i}.txt")), "x\n").unwrap();
            git(&["add", "."]);
            git(&["commit", "-qm", &format!("c{i}")]);
        }
        d
    }

    fn log(d: &Path) -> String {
        crate::git::git(d, &["log", "--format=%s", "--reverse"])
            .unwrap()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn reorder_drop_squash_and_stop() {
        let d = repo("rewrite");
        let c2 = crate::git::git(&d, &["rev-parse", "HEAD~3"])
            .unwrap()
            .trim()
            .to_owned();
        let (base, mut v) = plan(&d, &c2).unwrap();
        assert_eq!(
            v.iter().map(|e| e.subject.as_str()).collect::<Vec<_>>(),
            ["c2", "c3", "c4", "c5"]
        );
        // c2, c4, c5 squashed into c4, c3 dropped (moved to the end first)
        let c3 = v.remove(1);
        v.push(c3);
        v[2].action = Action::Squash;
        v[3].action = Action::Drop;
        let mut r = Runner {
            root: d.clone(),
            ran: vec![],
        };
        run(&mut r, &d.join(".git"), base.as_deref(), &v).unwrap();
        assert_eq!(log(&d), "c1 c2 c4");
        // a squash keeps both messages
        let msg = crate::git::git(&d, &["log", "-1", "--format=%B"]).unwrap();
        assert!(
            msg.contains("c4") && msg.contains("c5") && !msg.contains('#'),
            "{msg}"
        );
        assert!(!d.join("3.txt").exists() && d.join("5.txt").exists());
        assert_eq!(
            crate::git::git(&d, &["rev-list", "--count", "HEAD"])
                .unwrap()
                .trim(),
            "3"
        );
        // stop to edit: the rebase waits
        let (base, v) = single(&d, &c2_of(&d), Action::Edit, None).unwrap();
        run(&mut r, &d.join(".git"), base.as_deref(), &v).unwrap();
        assert!(crate::git::in_progress(&d.join(".git")).is_some());
        r.git(&["rebase", "--abort"]).unwrap();
    }

    fn c2_of(d: &Path) -> String {
        crate::git::git(d, &["rev-parse", "HEAD~1"])
            .unwrap()
            .trim()
            .to_owned()
    }
}
