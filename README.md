# WGit

A Windows 11 style Git client for Linux (KDE Plasma 6, Wayland first), written in Rust with
[egui](https://github.com/emilk/egui) on top of [w11ui](https://github.com/xhkzeroone/w11ui).
**Every repository is a tab** in the title bar, like the tabs of File Explorer, Notepad and
Terminal on Windows 11. Inside a tab the layout and Git features follow
[OpenGit](https://github.com/mhung59/opengit), that is IntelliJ's Git tooling: a stripe of tool
window buttons, the Commit window on the left, diffs in the editor area, the Git window (Log,
Console, Worktrees) or the Terminal at the bottom and a status bar; every divider can be dragged.

| Commit window and a side-by-side diff with check boxes per block | Log: branches, graph, commit details and its diff |
|---|---|
| ![Changes with a side-by-side diff](docs/screenshots/changes.png) | ![History](docs/screenshots/history.png) |
| Resolving a conflict in the merge editor | Files with conflicts |
| ![Merge editor](docs/screenshots/merge.png) | ![Conflicts dialog](docs/screenshots/conflicts.png) |
| Interactive rebase, `fixup!` commits placed after their target | Terminal (Alt+F12) in the Git window's place |
| ![Interactive rebase dialog](docs/screenshots/rebase.png) | ![Terminal](docs/screenshots/terminal.png) |
| Comparing a branch with the current one | Blame |
| ![Compare main with a branch](docs/screenshots/compare.png) | ![Blame](docs/screenshots/blame.png) |
| History filtered by users | Commit menu: patches, rewriting, reset |
| ![History filters](docs/screenshots/filters.png) | ![Commit menu](docs/screenshots/commit-menu.png) |

## Features

- **You always see what git is doing to your repository**: a push, pull, fetch, commit,
  merge, rebase, clone… that runs longer than 300 ms gets a progress window (what, in which
  repository, the command, git's own progress with its percent, how long), the status bar shows
  it, and every one that ends says so in a desktop notification (done, failed with git's words,
  stopped, or stopped on conflicts). Closing its tab or its window asks first, with what runs
  and what stopping each would do: *Let it run*, or *Stop and close* (git's own Ctrl+C, then it
  closes once git has stopped); the choice is yours. *Stop* in the progress window asks the
  same way. A window with nothing running closes at once. A tab torn off while git runs takes
  its progress along (git goes on in the window it started in, which waits for it hidden).
- **Closing asks when a program runs in a Terminal** (htop, `git push`, a server…): the
  terminal, its tab or the window, with the command line of what would be ended.
- Repository tabs in the title bar; drag a tab out to its own window, or onto another WGit
  window to merge it there. **The shells in its Terminal go along still running** (a build, an
  SSH session, a program waiting for an answer): their terminals are handed to the other window
  with their screen and history, as in WTerminal. The tabs of the last session open again at
  start.
- **Commit window** (Alt+0): Merge Conflicts, Changes and Unversioned Files with check boxes,
  grouped by directory or not; the checked files are committed, as in IntelliJ (no staging
  area to manage). In a file's diff each changed block has a check box (**commit single
  blocks**) and a ">>" to roll that block back. Amend, sign-off, skip hooks, commit and push.
  The Stash tab next to it.
- **Log** (Alt+9): branches | filters and commits | the selected commit's files (grouped by
  directory, a click shows the diff, Revert Selected Changes) and message. Commit graph of all branches (or one branch, remote branch or tag), filtered by
  Git itself, not only among the commits loaded: users (several at once), date (last 24 hours,
  7 days, 30 days, year, or a range), file or folder, message or hash (regular expression and
  match case); topological or commit date order; author, date and hash columns shown or hidden
  (remembered). Commit details with the changed files and their diffs; checkout,
  new branch or tag here, cherry-pick, revert, reset (soft, mixed, hard). Ctrl+click selects a
  second commit; Ctrl+G goes to a hash, branch or tag; go to the parent or child commit.
- **Rewriting history**: edit a commit message, fixup or squash into a commit (the message is
  prepared, then commit), drop a commit, push all up to a commit, and **interactive rebase** from a
  commit: pick, reword, stop to edit, squash, fixup or drop each commit, reorder them by dragging
  or with Alt+↑/↓ (keys P R E S F D set the action); `fixup!` and `squash!` commits are placed
  after their target. A rebase that stops shows Continue / Abort.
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
- Merge / rebase / cherry-pick in progress: a banner, and the **Conflicts** dialog with the files
  that have conflicts (accept yours, accept theirs, or merge); mark resolved, continue, skip
  (an empty cherry-pick or revert is skipped), abort. The **merge editor** shows yours, the result and theirs side by side:
  take either side, both or the base for each conflict, or all of a side at once, edit the
  result, then apply.
- **Files**: history of a file (following renames), blame at any commit, get the version of a
  file from a commit, the version before it, or from a stash.
- **Patches**: create a patch from chosen changed files or from a commit (`git format-patch`),
  save it or copy it to the clipboard; apply a patch from a file or the clipboard to the working
  tree, the index, or as commits (`git am`), checked first, with Git's message when it does not
  apply.
- **Worktrees**: list, add (new branch, existing branch or detached; the folder chosen in
  the file dialog), open in a new tab, remove, prune. **Remotes**: list, add, remove, rename, change URL.
- **Open on the web**: the repository, a commit, a branch or a file on GitHub, GitLab,
  Gitea / Codeberg or Bitbucket, the address worked out from the remote; hidden when it cannot be.
- **Stashes**: stash (with untracked files), apply, pop, drop, branch from a stash; the files of
  a stash and their diffs.
- **Console**: every Git command WGit ran and its output.
- **Terminal** (Alt+F12): your shell in tabs, started in the repository, in the Git window's
  place (the terminal of [WTerminal](https://github.com/xhkzeroone/wterminal): colours, mouse,
  links, selection, the input method, and a password flag for it while `sudo` or `ssh` asks).
- Clone, open and create repositories; recent repositories on the start page.
- Plasma Global Menu (a menu bar under the tabs when there is none), KDE accent colour and
  window buttons, English and Vietnamese.

Git runs as the `git` command, on worker threads. Passwords and passphrases are asked by
`ksshaskpass` when it is installed. File and folder dialogs go through xdg-desktop-portal, so they are the desktop's own
(w11ui's dialog when there is no portal).

## Install

```sh
git clone --recursive https://github.com/xhkzeroone/wgit
cd wgit
./install.sh
```

`install.sh` builds a release binary and installs it for the current user only:
`~/.local/bin/wgit`, a `.desktop` file and the icon.

Usage: `wgit [--new-window] [FOLDER…]`. Each FOLDER opens the repository that contains it as a
tab. With a WGit window open, `wgit FOLDER…` (from a terminal: `wgit .`) opens the tabs in the
window used last; a repository already open there only gets its tab shown.
That window is brought to the front; when it cannot be (on Wayland, started without an
activation token, e.g. from a terminal), a new window opens instead. Without FOLDERs it
opens a new window (reopening the last session), and `--new-window` always opens one.

**Live tile** on the [wdock](https://github.com/xhkzeroone/wdock) Start screen: the repository
opened last (branch, changes, commits to push or pull), then the recent repositories with
something waiting first; the badge counts them. Read from `git status` against the last fetch
(no network). `wgit --tile` writes it; the dock runs it every 15 minutes (`X-W11-Tile`), the
window writes it whenever it reads a repository's status.

## License

Copyright (C) 2026 hong.kim

GPL-3.0-or-later, see [LICENSE](LICENSE).
