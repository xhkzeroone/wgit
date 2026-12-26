//! Patches: made from changes or commits, applied from a file or the clipboard.

use std::path::Path;

use crate::git;

/// How a patch is applied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    /// `git apply`: the working tree only.
    WorkTree,
    /// `git apply --index`: the working tree and the index.
    Index,
    /// `git am`: a patch made by `format-patch`, as commits.
    Commits,
}

/// The diff of changed files against HEAD (staged and not), untracked files as new files.
pub fn from_changes(root: &Path, files: &[(String, bool)]) -> Result<String, String> {
    let mut out = String::new();
    let tracked: Vec<&str> = files
        .iter()
        .filter(|f| !f.1)
        .map(|f| f.0.as_str())
        .collect();
    if !tracked.is_empty() {
        let has_head = git::run(root, &["rev-parse", "--verify", "-q", "HEAD"], None).ok;
        let mut args = vec!["diff", "--binary", "-M"];
        // no commit yet: what is staged is the whole change
        args.push(if has_head { "HEAD" } else { "--cached" });
        args.push("--");
        args.extend(&tracked);
        let diff = git::git(root, &args)?;
        if !diff.is_empty() {
            // `git` trims the output: put back the newline the patch ends with
            out.push_str(&diff);
            out.push('\n');
        }
    }
    for (path, _) in files.iter().filter(|f| f.1) {
        // `--no-index` exits with 1 when the files differ, which they always do here
        let o = git::run(
            root,
            &["diff", "--binary", "--no-index", "--", "/dev/null", path],
            None,
        );
        if o.stdout.is_empty() && !o.ok {
            return Err(o.stderr);
        }
        out.push_str(&o.stdout);
    }
    if out.trim().is_empty() {
        return Err(tr!("patch.empty"));
    }
    Ok(out)
}

/// A commit as a mail patch (`format-patch`), to keep its message and author.
pub fn from_commit(root: &Path, hash: &str) -> Result<String, String> {
    git::git(root, &["format-patch", "-1", "--stdout", "--binary", hash])
}

/// A file name for a commit's patch: `0001-Subject-words.patch`.
pub fn commit_file_name(subject: &str) -> String {
    let mut s: String = subject
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect();
    while s.contains("--") {
        s = s.replace("--", "-");
    }
    let s = s.trim_matches('-');
    let s: String = s.chars().take(52).collect();
    format!("0001-{}.patch", if s.is_empty() { "patch" } else { &s })
}

/// Made by `format-patch` (a mail with a subject), so it can be applied as commits.
pub fn is_mail(text: &str) -> bool {
    text.starts_with("From ") && text.contains("\nSubject:")
}

/// What applying would change (`--stat`), or why it cannot be applied.
pub fn check(root: &Path, text: &str, how: How) -> Result<String, String> {
    let stat = git::run(root, &["apply", "--stat", "-"], Some(text.as_bytes()));
    if !stat.ok {
        return Err(stat.stderr.trim().to_owned());
    }
    // `git am` applies with --3way, which a plain check cannot follow: check against the index
    let args: &[&str] = match how {
        How::WorkTree => &["apply", "--check", "-"],
        How::Index | How::Commits => &["apply", "--check", "--index", "-"],
    };
    let c = git::run(root, args, Some(text.as_bytes()));
    if !c.ok {
        return Err(c.stderr.trim().to_owned());
    }
    Ok(stat.stdout.trim_end().to_owned())
}

/// The text of the clipboard, through Klipper (Plasma) or wl-paste / xclip when there.
pub fn clipboard() -> Option<String> {
    let tries: [&[&str]; 3] = [
        &[
            "qdbus6",
            "org.kde.klipper",
            "/klipper",
            "org.kde.klipper.klipper.getClipboardContents",
        ],
        &["wl-paste", "--no-newline"],
        &["xclip", "-selection", "clipboard", "-o"],
    ];
    for t in tries {
        let Ok(o) = std::process::Command::new(t[0])
            .args(&t[1..])
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output()
        else {
            continue;
        };
        if o.status.success() {
            let s = String::from_utf8_lossy(&o.stdout).into_owned();
            if !s.is_empty() {
                return Some(s);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_kinds() {
        assert_eq!(
            commit_file_name("Fix: the cart, again!"),
            "0001-Fix-the-cart-again.patch"
        );
        assert!(is_mail(
            "From abc Mon Sep 17 00:00:00 2001\nFrom: A <a@b>\nSubject: [PATCH] x\n"
        ));
        assert!(!is_mail("diff --git a/x b/x\n"));
    }

    /// A patch of local changes, tracked and new files, applies again (ends with its newline).
    #[test]
    fn changes_patch_applies() {
        use std::process::Command;
        let d = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/test-repos/patch");
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let git = |a: &[&str]| {
            let o = Command::new("git")
                .args(a)
                .current_dir(&d)
                .output()
                .unwrap();
            assert!(
                o.status.success(),
                "{a:?}: {}",
                String::from_utf8_lossy(&o.stderr)
            );
        };
        git(&["init", "-q", "-b", "main"]);
        std::fs::write(d.join("a.txt"), "one\ntwo\n").unwrap();
        git(&["add", "."]);
        git(&[
            "-c",
            "user.name=T",
            "-c",
            "user.email=t@example.com",
            "commit",
            "-qm",
            "a",
        ]);
        std::fs::write(d.join("a.txt"), "one\ntwo changed\n").unwrap();
        std::fs::write(d.join("new.txt"), "new\n").unwrap();
        for files in [
            vec![("a.txt".to_owned(), false)],
            vec![("a.txt".to_owned(), false), ("new.txt".to_owned(), true)],
        ] {
            let p = from_changes(&d, &files).unwrap();
            let o = git::run(&d, &["apply", "--check", "-R", "-"], Some(p.as_bytes()));
            assert!(o.ok, "{files:?}: {}", o.stderr);
        }
    }
}
