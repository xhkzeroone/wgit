# WGit

A Windows 11 style Git client for Linux (KDE Plasma 6, Wayland first), written in Rust with
[egui](https://github.com/emilk/egui) on top of [w11ui](https://github.com/xhkzeroone/w11ui).
**Every repository is a tab** in the title bar, like the tabs of File Explorer, Notepad and
Terminal on Windows 11. Its Git features follow [OpenGit](https://github.com/mhung59/opengit).

| Changes, side-by-side diff with changed words marked | History graph and commit details |
|---|---|
| ![Changes with a side-by-side diff](docs/screenshots/changes.png) | ![History](docs/screenshots/history.png) |
| Resolving a conflict in the merge editor | Interactive rebase |
| ![Merge editor](docs/screenshots/merge.png) | ![Interactive rebase dialog](docs/screenshots/rebase.png) |
| Comparing two branches | Blame |
| ![Compare main with a branch](docs/screenshots/compare.png) | ![Blame](docs/screenshots/blame.png) |

## Features

- Repository tabs in the title bar; drag a tab out to its own window, or onto another WGit
  window to merge it there. The tabs of the last session open again at start.
- **Changes**: staged / unstaged / untracked / conflicted files, stage and unstage files or single
  hunks, discard files or hunks, commit (amend, sign-off, skip hooks), commit and push.
- **History**: commit graph of all branches (or one branch, remote branch or tag), filter by
  message, author or hash, commit details with the changed files and their diffs; checkout,
  new branch or tag here, cherry-pick, revert, reset (soft, mixed, hard). Ctrl+click selects a
  second commit; Ctrl+G goes to a hash, branch or tag; go to the parent or child commit.
- **Rewriting history**: edit a commit message, fixup or squash into a commit (the message is
  prepared, then commit), drop a commit, push all up to a commit, and **interactive rebase** from a
  commit: pick, reword, stop to edit, squash, fixup or drop each commit, reorder them by dragging
  or with Alt+↑/↓ (keys P R E S F D set the action). A rebase that stops shows Continue / Abort.
- **Diffs**: unified or side by side (remembered), the changed part of a line marked, F7 /
  Shift+F7 to the next / previous change, whitespace: keep, trim at line ends, ignore, ignore
  with empty lines.
- **Compare**: a branch or tag with the current branch (the commits each side has, then the files
  that differ), a branch, tag or commit with the working tree, a file at a commit with the local
  file, two commits selected in History.
- **Branches**: checkout (local and remote), new, rename, delete, merge, rebase, delete on the
  remote; ahead / behind counts.
- Fetch, pull (merge or rebase), push (sets the upstream the first time), force push with
  lease, push tags.
- Merge / rebase / cherry-pick in progress: conflicts, accept ours / theirs, mark resolved,
  continue, skip, abort. The **merge editor** shows yours, the result and theirs side by side:
  take either side, both or the base for each conflict, or all of a side at once, edit the
  result, then apply.
- **Files**: history of a file (following renames), blame at any commit, get the version of a
  file from a commit, the version before it, or from a stash.
- **Stashes**: stash (with untracked files), apply, pop, drop, branch from a stash; the files of
  a stash and their diffs.
- **Console**: every Git command WGit ran and its output.
- Clone, open and create repositories; recent repositories on the start page.
- Plasma Global Menu (a menu bar under the tabs when there is none), KDE accent colour and
  window buttons, English and Vietnamese.

Git runs as the `git` command, on worker threads. Passwords and passphrases are asked by
`ksshaskpass` when it is installed. Folder dialogs use `kdialog`.

## Install

```sh
git clone --recursive https://github.com/xhkzeroone/wgit
cd wgit
./install.sh
```

`install.sh` builds a release binary and installs it for the current user only:
`~/.local/bin/wgit`, a `.desktop` file and the icon.

Usage: `wgit [--new-window] [FOLDER…]`.

## License

Copyright (C) 2026 hong.kim

GPL-3.0-or-later, see [LICENSE](LICENSE).
