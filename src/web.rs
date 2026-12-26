//! Pages of a repository on its host (GitHub, GitLab, Gitea / Forgejo / Codeberg, Bitbucket),
//! worked out from the URL of a remote.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Host {
    GitHub,
    GitLab,
    Gitea,
    Bitbucket,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Web {
    pub host: Host,
    /// `https://github.com/owner/repo`
    pub base: String,
}

impl Host {
    pub fn name(self) -> &'static str {
        match self {
            Host::GitHub => "GitHub",
            Host::GitLab => "GitLab",
            Host::Gitea => "Gitea",
            Host::Bitbucket => "Bitbucket",
        }
    }
}

/// The web page of a remote URL, when its host is known.
pub fn from_remote(url: &str) -> Option<Web> {
    let url = url.trim();
    // host and path of the three kinds of URL: https://, ssh:// and scp-like (git@host:path)
    let (host, path) = if let Some(rest) = url.split_once("://").map(|(_, r)| r) {
        let (auth_host, path) = rest.split_once('/')?;
        let host = auth_host.rsplit('@').next()?;
        (host.split(':').next()?, path)
    } else {
        let (left, path) = url.split_once(':')?;
        if left.contains('/') {
            return None; // a local path
        }
        (left.rsplit('@').next()?, path)
    };
    let host = host.to_lowercase();
    let path = path
        .trim_matches('/')
        .trim_end_matches(".git")
        .trim_matches('/');
    if path.is_empty() || !path.contains('/') {
        return None;
    }
    let kind = if host == "github.com" || host.starts_with("github.") {
        Host::GitHub
    } else if host.contains("gitlab") {
        Host::GitLab
    } else if host == "codeberg.org" || host.contains("gitea") || host.contains("forgejo") {
        Host::Gitea
    } else if host == "bitbucket.org" {
        Host::Bitbucket
    } else {
        return None;
    };
    // a GitHub host reached by ssh on another name (ssh.github.com) is still github.com
    let host = if host == "ssh.github.com" {
        "github.com".into()
    } else {
        host
    };
    Some(Web {
        host: kind,
        base: format!("https://{host}/{path}"),
    })
}

fn enc(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~/".contains(&b) {
            o.push(b as char);
        } else {
            o.push_str(&format!("%{b:02X}"));
        }
    }
    o
}

impl Web {
    pub fn commit(&self, hash: &str) -> String {
        match self.host {
            Host::GitHub | Host::Gitea => format!("{}/commit/{hash}", self.base),
            Host::GitLab => format!("{}/-/commit/{hash}", self.base),
            Host::Bitbucket => format!("{}/commits/{hash}", self.base),
        }
    }

    pub fn branch(&self, name: &str) -> String {
        let n = enc(name);
        match self.host {
            Host::GitHub => format!("{}/tree/{n}", self.base),
            Host::GitLab => format!("{}/-/tree/{n}", self.base),
            Host::Gitea => format!("{}/src/branch/{n}", self.base),
            Host::Bitbucket => format!("{}/branch/{n}", self.base),
        }
    }

    /// `rev` = a commit hash (Gitea needs to know it is one).
    pub fn file(&self, rev: &str, path: &str) -> String {
        let p = enc(path);
        match self.host {
            Host::GitHub => format!("{}/blob/{rev}/{p}", self.base),
            Host::GitLab => format!("{}/-/blob/{rev}/{p}", self.base),
            Host::Gitea => format!("{}/src/commit/{rev}/{p}", self.base),
            Host::Bitbucket => format!("{}/src/{rev}/{p}", self.base),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remotes() {
        let w = from_remote("git@github.com:owner/repo.git").unwrap();
        assert_eq!(w.base, "https://github.com/owner/repo");
        assert_eq!(w.commit("abc"), "https://github.com/owner/repo/commit/abc");
        let w = from_remote("https://user:token@gitlab.com/group/sub/repo.git").unwrap();
        assert_eq!(w.host, Host::GitLab);
        assert_eq!(w.base, "https://gitlab.com/group/sub/repo");
        assert_eq!(
            w.branch("feature/x y"),
            "https://gitlab.com/group/sub/repo/-/tree/feature/x%20y"
        );
        let w = from_remote("ssh://git@codeberg.org:22/me/proj").unwrap();
        assert_eq!(
            w.file("abc", "src/a.rs"),
            "https://codeberg.org/me/proj/src/commit/abc/src/a.rs"
        );
        assert_eq!(
            from_remote("https://bitbucket.org/team/r.git")
                .unwrap()
                .commit("h"),
            "https://bitbucket.org/team/r/commits/h"
        );
        assert_eq!(from_remote("/srv/git/repo.git"), None);
        assert_eq!(from_remote("https://example.com/a/b.git"), None);
    }
}
