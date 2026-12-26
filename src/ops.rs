//! Git operations as data, so the UI can ask for confirmation before running them.

use crate::diff::HunkAction;
use crate::git::{FileEntry, Kind};
use crate::repo::{After, RepoTab, Runner};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResetMode {
    Soft,
    Mixed,
    Hard,
}

#[derive(Clone, Debug)]
pub enum GitAct {
    Fetch,
    Pull {
        rebase: bool,
    },
    Push {
        force: bool,
    },
    PushTags,
    Commit {
        push: bool,
    },
    Stage(Vec<String>),
    StageAll,
    Unstage(Vec<String>),
    UnstageAll,
    /// Throw away work-tree changes (tracked files) or delete (untracked files).
    Discard(Vec<FileEntry>),
    Hunk {
        patch: String,
        action: HunkAction,
    },
    Ours(Vec<String>),
    Theirs(Vec<String>),
    Resolved(String),
    Ignore(String),
    Continue,
    Abort,
    Skip,
    Checkout(String),
    /// Remote branch `origin/x`: a local branch `x` tracking it.
    CheckoutRemote(String),
    CheckoutCommit(String),
    CreateBranch {
        name: String,
        from: Option<String>,
        checkout: bool,
    },
    RenameBranch {
        from: String,
        to: String,
    },
    DeleteBranch {
        name: String,
        force: bool,
    },
    DeleteRemoteBranch(String),
    Merge(String),
    Rebase(String),
    CherryPick(String),
    Revert(String),
    Reset {
        to: String,
        mode: ResetMode,
    },
    Tag {
        name: String,
        at: String,
        message: String,
    },
    DeleteTag(String),
    StashPush {
        message: String,
        untracked: bool,
    },
    StashApply {
        index: usize,
        pop: bool,
    },
    StashDrop(usize),
    /// Interactive rebase with this plan (oldest first) onto `base` (`None` = from the root).
    Rewrite {
        base: Option<String>,
        entries: Vec<crate::rewrite::Entry>,
    },
    /// One change to one commit: reword (with `message`) or drop.
    RewriteOne {
        hash: String,
        action: crate::rewrite::Action,
        message: Option<String>,
    },
    /// Push the current branch's commits up to `hash` (included) to its upstream.
    PushUpTo(String),
    /// Apply a patch: to the working tree, to it and the index, or as commits (`git am`).
    ApplyPatch {
        text: String,
        how: crate::patch::How,
    },
    WorktreeAdd {
        path: String,
        /// A new branch to create, or an existing branch to check out (`None` = detached HEAD).
        new_branch: Option<String>,
        branch: Option<String>,
    },
    WorktreeRemove {
        path: String,
        force: bool,
    },
    WorktreePrune,
    RemoteAdd {
        name: String,
        url: String,
    },
    RemoteRemove(String),
    /// Change the URL and / or the name of a remote.
    RemoteEdit {
        name: String,
        new_name: String,
        url: Option<String>,
    },
    /// Write the merge editor's result to `path` and mark it resolved.
    WriteResolved {
        path: String,
        text: String,
    },
    /// Put `path` as it is in `rev` into the working tree (not staged). `overwrite`: the file
    /// has uncommitted changes that this replaces.
    GetFile {
        rev: String,
        path: String,
        overwrite: bool,
    },
    StashBranch {
        index: usize,
        name: String,
    },
}

impl GitAct {
    /// Asks before running: (title, text, button). `None` = run at once.
    pub fn confirm(&self) -> Option<(String, String, String)> {
        Some(match self {
            GitAct::Discard(files) => {
                let what = if files.len() == 1 {
                    files[0].path.clone()
                } else {
                    tr!("confirm.n_files", n = files.len())
                };
                (
                    tr!("confirm.discard_title"),
                    tr!("confirm.discard_text", what = what),
                    tr!("confirm.discard"),
                )
            }
            GitAct::Hunk {
                action: HunkAction::Discard,
                ..
            } => (
                tr!("confirm.discard_title"),
                tr!("confirm.discard_hunk_text"),
                tr!("confirm.discard"),
            ),
            GitAct::Reset {
                to,
                mode: ResetMode::Hard,
            } => (
                tr!("confirm.reset_title"),
                tr!("confirm.reset_hard_text", to = short(to)),
                tr!("confirm.reset"),
            ),
            GitAct::Push { force: true } => (
                tr!("confirm.force_title"),
                tr!("confirm.force_text"),
                tr!("confirm.force"),
            ),
            GitAct::DeleteRemoteBranch(b) => (
                tr!("confirm.delete_remote_title"),
                tr!("confirm.delete_remote_text", name = b),
                tr!("confirm.delete"),
            ),
            GitAct::DeleteTag(t) => (
                tr!("confirm.delete_tag_title"),
                tr!("confirm.delete_tag_text", name = t),
                tr!("confirm.delete"),
            ),
            GitAct::GetFile {
                path,
                overwrite: true,
                ..
            } => (
                tr!("confirm.get_file_title"),
                tr!("confirm.get_file_text", path = path),
                tr!("confirm.replace"),
            ),
            GitAct::RewriteOne {
                hash,
                action: crate::rewrite::Action::Drop,
                ..
            } => (
                tr!("confirm.drop_commit_title"),
                tr!("confirm.drop_commit_text", hash = short(hash)),
                tr!("confirm.drop_commit"),
            ),
            GitAct::StashDrop(i) => (
                tr!("confirm.drop_title"),
                tr!("confirm.drop_text", n = i),
                tr!("confirm.delete"),
            ),
            GitAct::Revert(h) => (
                tr!("confirm.revert_title"),
                tr!("confirm.revert_text", hash = short(h)),
                tr!("confirm.revert"),
            ),
            _ => return None,
        })
    }

    /// Label for the busy indicator and the "done" notice.
    pub fn label(&self) -> String {
        match self {
            GitAct::Rewrite { .. } => tr!("op.rewrite"),
            GitAct::RewriteOne { hash, action, .. } => match action {
                crate::rewrite::Action::Drop => tr!("op.drop_commit", hash = short(hash)),
                _ => tr!("op.reword", hash = short(hash)),
            },
            GitAct::PushUpTo(h) => tr!("op.push_up_to", hash = short(h)),
            GitAct::ApplyPatch { .. } => tr!("op.apply_patch"),
            GitAct::WorktreeAdd { path, .. } => tr!("op.worktree_add", path = path),
            GitAct::WorktreeRemove { path, .. } => tr!("op.worktree_remove", path = path),
            GitAct::WorktreePrune => tr!("op.worktree_prune"),
            GitAct::RemoteAdd { name, .. } => tr!("op.remote_add", name = name),
            GitAct::RemoteRemove(name) => tr!("op.remote_remove", name = name),
            GitAct::RemoteEdit { name, .. } => tr!("op.remote_edit", name = name),
            GitAct::WriteResolved { path, .. } => tr!("op.resolve_file", path = path),
            GitAct::GetFile { path, .. } => tr!("op.get_file", path = path),
            GitAct::Fetch => tr!("op.fetch"),
            GitAct::Pull { .. } => tr!("op.pull"),
            GitAct::Push { .. } | GitAct::PushTags => tr!("op.push"),
            GitAct::Commit { push: false } => tr!("op.commit"),
            GitAct::Commit { push: true } => tr!("op.commit_push"),
            GitAct::Stage(_) | GitAct::StageAll | GitAct::Resolved(_) => tr!("op.stage"),
            GitAct::Unstage(_) | GitAct::UnstageAll => tr!("op.unstage"),
            GitAct::Discard(_) => tr!("op.discard"),
            GitAct::Hunk {
                action: HunkAction::Stage,
                ..
            } => tr!("op.stage"),
            GitAct::Hunk {
                action: HunkAction::Unstage,
                ..
            } => tr!("op.unstage"),
            GitAct::Hunk {
                action: HunkAction::Discard,
                ..
            } => tr!("op.discard"),
            GitAct::Ours(_) | GitAct::Theirs(_) => tr!("op.resolve"),
            GitAct::Ignore(_) => tr!("op.ignore"),
            GitAct::Continue => tr!("op.continue"),
            GitAct::Abort => tr!("op.abort"),
            GitAct::Skip => tr!("op.skip"),
            GitAct::Checkout(b) | GitAct::CheckoutRemote(b) => tr!("op.checkout", name = b),
            GitAct::CheckoutCommit(h) => tr!("op.checkout", name = short(h)),
            GitAct::CreateBranch { name, .. } => tr!("op.new_branch", name = name),
            GitAct::RenameBranch { to, .. } => tr!("op.rename_branch", name = to),
            GitAct::DeleteBranch { name, .. } | GitAct::DeleteRemoteBranch(name) => {
                tr!("op.delete_branch", name = name)
            }
            GitAct::Merge(b) => tr!("op.merge", name = b),
            GitAct::Rebase(b) => tr!("op.rebase", name = b),
            GitAct::CherryPick(h) => tr!("op.cherry_pick", hash = short(h)),
            GitAct::Revert(h) => tr!("op.revert", hash = short(h)),
            GitAct::Reset { to, .. } => tr!("op.reset", hash = short(to)),
            GitAct::Tag { name, .. } => tr!("op.tag", name = name),
            GitAct::DeleteTag(name) => tr!("op.delete_tag", name = name),
            GitAct::StashPush { .. } => tr!("op.stash"),
            GitAct::StashApply { pop: false, .. } => tr!("op.stash_apply"),
            GitAct::StashApply { pop: true, .. } => tr!("op.stash_pop"),
            GitAct::StashDrop(_) => tr!("op.stash_drop"),
            GitAct::StashBranch { name, .. } => tr!("op.new_branch", name = name),
        }
    }
}

pub fn short(h: &str) -> &str {
    if h.len() == 40 && h.chars().all(|c| c.is_ascii_hexdigit()) {
        &h[..8]
    } else {
        h
    }
}

fn args<'a>(v: &'a [String]) -> Vec<&'a str> {
    v.iter().map(String::as_str).collect()
}

/// Push the current branch; without an upstream, to the first remote (origin first) with `-u`.
fn push(
    r: &mut Runner,
    force: bool,
    remotes: &[String],
    has_upstream: bool,
) -> Result<String, String> {
    let mut a: Vec<String> = vec!["push".into()];
    if force {
        a.push("--force-with-lease".into());
    }
    if !has_upstream {
        let remote = remotes
            .iter()
            .find(|r| *r == "origin")
            .or(remotes.first())
            .ok_or_else(|| tr!("error.no_remote"))?;
        a.extend(["-u".into(), remote.clone(), "HEAD".into()]);
    }
    r.git(&args(&a))
}

pub fn run(tab: &mut RepoTab, act: GitAct) {
    enum Side {
        Ours,
        Theirs,
    }
    let act_side = if matches!(act, GitAct::Theirs(_)) {
        Side::Theirs
    } else {
        Side::Ours
    };
    let label = act.label();
    let remotes = tab.refs.remotes.clone();
    let has_upstream = tab.status.as_ref().is_some_and(|s| s.upstream.is_some());
    let nothing_staged = !tab.files().any(|f| f.staged());
    let in_progress = tab
        .status
        .as_ref()
        .and_then(|s| s.in_progress)
        .map(|p| p.verb())
        .unwrap_or("merge");
    match act {
        GitAct::Fetch => tab.git_op(
            label,
            vec!["fetch".into(), "--all".into(), "--prune".into()],
        ),
        GitAct::Pull { rebase } => {
            let mut a = vec!["pull".to_owned(), "--no-edit".into()];
            a.push(if rebase {
                "--rebase".into()
            } else {
                "--no-rebase".into()
            });
            tab.git_op(label, a)
        }
        GitAct::Push { force } => tab.op(label, After::Nothing, move |r| {
            push(r, force, &remotes, has_upstream)
        }),
        GitAct::PushTags => tab.git_op(label, vec!["push".into(), "--tags".into()]),
        GitAct::Commit { push: then_push } => {
            let msg = tab.message.trim_end().to_owned() + "\n";
            let (amend, signoff, hooks) = (tab.amend, tab.signoff, tab.run_hooks);
            tab.op(label, After::Committed, move |r| {
                if nothing_staged && !amend {
                    r.git(&["add", "-A"])?;
                }
                let mut a = vec!["commit", "-F", "-"];
                if amend {
                    a.push("--amend");
                }
                if signoff {
                    a.push("--signoff");
                }
                if !hooks {
                    a.push("--no-verify");
                }
                let out = r.git_in(&a, Some(msg.as_bytes()))?;
                if then_push {
                    push(r, false, &remotes, has_upstream)?;
                }
                Ok(out)
            })
        }
        GitAct::Stage(paths) => tab.op(label, After::Nothing, move |r| {
            let mut a = vec!["add", "-A", "--"];
            a.extend(paths.iter().map(String::as_str));
            r.git(&a)
        }),
        GitAct::StageAll => tab.git_op(label, vec!["add".into(), "-A".into()]),
        GitAct::Unstage(paths) => tab.op(label, After::Nothing, move |r| {
            let mut a = vec!["restore", "--staged", "--"];
            a.extend(paths.iter().map(String::as_str));
            // no commit yet: nothing to restore from
            r.git(&a).or_else(|_| {
                let mut b = vec!["rm", "--cached", "-r", "-q", "--"];
                b.extend(paths.iter().map(String::as_str));
                r.git(&b)
            })
        }),
        GitAct::UnstageAll => tab.op(label, After::Nothing, |r| {
            r.git(&["reset", "-q"])
                .or_else(|_| r.git(&["rm", "--cached", "-r", "-q", "."]))
        }),
        GitAct::Discard(files) => tab.op(label, After::Nothing, move |r| {
            let tracked: Vec<&str> = files
                .iter()
                .filter(|f| f.kind != Kind::Untracked)
                .map(|f| f.path.as_str())
                .collect();
            let untracked: Vec<&str> = files
                .iter()
                .filter(|f| f.kind == Kind::Untracked)
                .map(|f| f.path.as_str())
                .collect();
            if !tracked.is_empty() {
                let mut a = vec!["restore", "--worktree", "--"];
                a.extend(tracked.iter());
                r.git(&a)?;
            }
            if !untracked.is_empty() {
                let mut a = vec!["clean", "-f", "-q", "--"];
                a.extend(untracked.iter());
                r.git(&a)?;
            }
            Ok(String::new())
        }),
        GitAct::Hunk { patch, action } => tab.op(label, After::Nothing, move |r| {
            let a: &[&str] = match action {
                HunkAction::Stage => &["apply", "--cached", "--whitespace=nowarn", "-"],
                HunkAction::Unstage => &["apply", "--cached", "-R", "--whitespace=nowarn", "-"],
                HunkAction::Discard => &["apply", "-R", "--whitespace=nowarn", "-"],
            };
            r.git_in(a, Some(patch.as_bytes()))
        }),
        GitAct::Ours(p) | GitAct::Theirs(p) => {
            let side = if matches!(act_side, Side::Ours) {
                "--ours"
            } else {
                "--theirs"
            };
            tab.op(label, After::Nothing, move |r| {
                let mut a = vec!["checkout", side, "--"];
                a.extend(p.iter().map(String::as_str));
                r.git(&a)?;
                let mut a = vec!["add", "--"];
                a.extend(p.iter().map(String::as_str));
                r.git(&a)
            })
        }
        GitAct::Resolved(p) => tab.git_op(label, vec!["add".into(), "--".into(), p]),
        GitAct::Ignore(p) => {
            let file = tab.root.join(".gitignore");
            tab.op(label, After::Nothing, move |_| {
                let mut s = std::fs::read_to_string(&file).unwrap_or_default();
                if !s.is_empty() && !s.ends_with('\n') {
                    s.push('\n');
                }
                s.push('/');
                s.push_str(&p);
                s.push('\n');
                std::fs::write(&file, s)
                    .map(|_| String::new())
                    .map_err(|e| e.to_string())
            })
        }
        GitAct::Continue => {
            let verb = in_progress.to_owned();
            tab.op(label, After::Nothing, move |r| {
                if verb == "merge" {
                    r.git(&["commit", "--no-edit"])
                } else {
                    r.git(&["-c", "core.editor=true", &verb, "--continue"])
                }
            })
        }
        GitAct::Abort => tab.git_op(label, vec![in_progress.into(), "--abort".into()]),
        GitAct::Skip => tab.git_op(label, vec![in_progress.into(), "--skip".into()]),
        GitAct::Checkout(b) => tab.git_op(label, vec!["checkout".into(), b]),
        GitAct::CheckoutRemote(rb) => {
            let local = rb
                .split_once('/')
                .map(|(_, b)| b.to_owned())
                .unwrap_or_else(|| rb.clone());
            if tab.refs.local().any(|b| b.name == local) {
                tab.git_op(label, vec!["checkout".into(), local])
            } else {
                tab.git_op(
                    label,
                    vec!["checkout".into(), "-b".into(), local, "--track".into(), rb],
                )
            }
        }
        GitAct::CheckoutCommit(h) => {
            tab.git_op(label, vec!["checkout".into(), "--detach".into(), h])
        }
        GitAct::CreateBranch {
            name,
            from,
            checkout,
        } => {
            let mut a: Vec<String> = if checkout {
                vec!["checkout".into(), "-b".into(), name]
            } else {
                vec!["branch".into(), name]
            };
            a.extend(from);
            tab.git_op(label, a)
        }
        GitAct::RenameBranch { from, to } => {
            tab.git_op(label, vec!["branch".into(), "-m".into(), from, to])
        }
        GitAct::DeleteBranch { name, force } => tab.git_op(
            label,
            vec![
                "branch".into(),
                if force { "-D" } else { "-d" }.into(),
                name,
            ],
        ),
        GitAct::DeleteRemoteBranch(rb) => {
            let (remote, b) = rb
                .split_once('/')
                .map(|(r, b)| (r.to_owned(), b.to_owned()))
                .unwrap_or(("origin".into(), rb.clone()));
            tab.git_op(label, vec!["push".into(), remote, "--delete".into(), b])
        }
        GitAct::Merge(b) => tab.git_op(label, vec!["merge".into(), "--no-edit".into(), b]),
        GitAct::Rebase(b) => tab.git_op(label, vec!["rebase".into(), b]),
        GitAct::CherryPick(h) => tab.git_op(label, vec!["cherry-pick".into(), h]),
        GitAct::Revert(h) => tab.git_op(label, vec!["revert".into(), "--no-edit".into(), h]),
        GitAct::Reset { to, mode } => {
            let m = match mode {
                ResetMode::Soft => "--soft",
                ResetMode::Mixed => "--mixed",
                ResetMode::Hard => "--hard",
            };
            tab.git_op(label, vec!["reset".into(), m.into(), to])
        }
        GitAct::Tag { name, at, message } => {
            let mut a: Vec<String> = vec!["tag".into()];
            if !message.trim().is_empty() {
                a.extend(["-a".into(), "-m".into(), message]);
            }
            a.extend([name, at]);
            tab.git_op(label, a)
        }
        GitAct::DeleteTag(t) => tab.git_op(label, vec!["tag".into(), "-d".into(), t]),
        GitAct::StashPush { message, untracked } => {
            let mut a: Vec<String> = vec!["stash".into(), "push".into()];
            if untracked {
                a.push("--include-untracked".into());
            }
            if !message.trim().is_empty() {
                a.extend(["-m".into(), message]);
            }
            tab.git_op(label, a)
        }
        GitAct::StashApply { index, pop } => tab.git_op(
            label,
            vec![
                "stash".into(),
                if pop { "pop" } else { "apply" }.into(),
                "--index".into(),
                format!("stash@{{{index}}}"),
            ],
        ),
        GitAct::GetFile { rev, path, .. } => tab.git_op(
            label,
            vec![
                "restore".into(),
                format!("--source={rev}"),
                "--worktree".into(),
                "--".into(),
                path,
            ],
        ),
        GitAct::WriteResolved { path, text } => {
            tab.merge = None;
            tab.op(label, After::Nothing, move |r| {
                std::fs::write(r.root.join(&path), text).map_err(|e| e.to_string())?;
                r.git(&["add", "--", &path])
            })
        }
        GitAct::ApplyPatch { text, how } => tab.op(label, After::Nothing, move |r| {
            let args: &[&str] = match how {
                crate::patch::How::WorkTree => &["apply", "--whitespace=nowarn", "-"],
                crate::patch::How::Index => &["apply", "--index", "--whitespace=nowarn", "-"],
                crate::patch::How::Commits => &["am", "--3way", "--keep-cr"],
            };
            r.git_in(args, Some(text.as_bytes()))
        }),
        GitAct::WorktreeAdd {
            path,
            new_branch,
            branch,
        } => {
            let mut a = vec!["worktree".to_owned(), "add".into()];
            match (new_branch, branch) {
                (Some(n), from) => {
                    a.extend(["-b".into(), n, path]);
                    a.extend(from);
                }
                (None, Some(b)) => a.extend([path, b]),
                (None, None) => a.extend(["--detach".into(), path]),
            }
            tab.git_op(label, a)
        }
        GitAct::WorktreeRemove { path, force } => {
            let mut a = vec!["worktree".to_owned(), "remove".into()];
            if force {
                a.push("--force".into());
            }
            a.push(path);
            tab.git_op(label, a)
        }
        GitAct::WorktreePrune => {
            tab.git_op(label, vec!["worktree".into(), "prune".into(), "-v".into()])
        }
        GitAct::RemoteAdd { name, url } => {
            tab.git_op(label, vec!["remote".into(), "add".into(), name, url])
        }
        GitAct::RemoteRemove(name) => {
            tab.git_op(label, vec!["remote".into(), "remove".into(), name])
        }
        GitAct::RemoteEdit {
            name,
            new_name,
            url,
        } => tab.op(label, After::Nothing, move |r| {
            let mut out = String::new();
            if let Some(u) = url {
                out += &r.git(&["remote", "set-url", &name, &u])?;
            }
            if new_name != name {
                out += &r.git(&["remote", "rename", &name, &new_name])?;
            }
            Ok(out)
        }),
        GitAct::Rewrite { base, entries } => {
            let gd = tab.git_dir.clone();
            tab.op(label, After::Nothing, move |r| {
                crate::rewrite::run(r, &gd, base.as_deref(), &entries)
            })
        }
        GitAct::RewriteOne {
            hash,
            action,
            message,
        } => {
            let gd = tab.git_dir.clone();
            tab.op(label, After::Nothing, move |r| {
                let (base, entries) = crate::rewrite::single(&r.root, &hash, action, message)?;
                crate::rewrite::run(r, &gd, base.as_deref(), &entries)
            })
        }
        GitAct::PushUpTo(h) => {
            let Some(st) = &tab.status else { return };
            let (Some(branch), up) = (st.branch.clone(), st.upstream.clone()) else {
                tab.error = Some(tr!("error.detached_push"));
                return;
            };
            let remotes = tab.refs.remotes.clone();
            let (remote, dst) = match up.as_deref().and_then(|u| {
                remotes
                    .iter()
                    .find(|r| u.starts_with(&format!("{r}/")))
                    .map(|r| (r.clone(), u[r.len() + 1..].to_owned()))
            }) {
                Some(x) => x,
                None => ("origin".to_owned(), branch),
            };
            tab.git_op(
                label,
                vec!["push".into(), remote, format!("{h}:refs/heads/{dst}")],
            )
        }
        GitAct::StashDrop(i) => tab.git_op(
            label,
            vec!["stash".into(), "drop".into(), format!("stash@{{{i}}}")],
        ),
        GitAct::StashBranch { index, name } => tab.git_op(
            label,
            vec![
                "stash".into(),
                "branch".into(),
                name,
                format!("stash@{{{index}}}"),
            ],
        ),
    }
}
