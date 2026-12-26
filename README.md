# WGit

A Windows 11 style Git client for Linux (KDE Plasma 6, Wayland first), written in Rust with
[egui](https://github.com/emilk/egui) on top of [w11ui](https://github.com/xhkzeroone/w11ui).
**Every repository is a tab** in the title bar, like the tabs of File Explorer, Notepad and
Terminal on Windows 11. Its Git features follow [OpenGit](https://github.com/mhung59/opengit).

## Features

- Repository tabs in the title bar; drag a tab out to its own window, or onto another WGit
  window to merge it there. The tabs of the last session open again at start.
- **Changes**: staged / unstaged / untracked / conflicted files, stage and unstage files or single
  hunks, discard files or hunks, commit (amend, sign-off, skip hooks), commit and push.
- **History**: commit graph of all branches (or one branch, remote branch or tag), filter by
  message, author or hash, commit details with the changed files and their diffs; checkout,
  new branch or tag here, cherry-pick, revert, reset (soft, mixed, hard).
- **Branches**: checkout (local and remote), new, rename, delete, merge, rebase, delete on the
  remote; ahead / behind counts.
- Fetch, pull (merge or rebase), push (sets the upstream the first time), force push with
  lease, push tags.
- Merge / rebase / cherry-pick in progress: conflicts, accept ours / theirs, mark resolved,
  continue, skip, abort.
- **Stashes**: stash (with untracked files), apply, pop, drop, branch from a stash.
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
