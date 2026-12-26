//! Commit graph lanes for the history list (commits in topological order, newest first).

use crate::git::Commit;

/// Lanes of one row. A lane holds the hash of the commit it is heading to.
#[derive(Clone, Debug, Default)]
pub struct Row {
    /// Column of this commit's dot.
    pub col: usize,
    /// Edges in the upper half of the row: (from lane at the top, to column at the middle).
    pub top: Vec<(usize, usize)>,
    /// Edges in the lower half: (from column at the middle, to lane at the bottom).
    pub bottom: Vec<(usize, usize)>,
    /// Number of lanes used by this row (for the width of the graph column).
    pub width: usize,
}

pub fn layout(commits: &[Commit]) -> Vec<Row> {
    let mut lanes: Vec<Option<&str>> = vec![];
    let mut rows = Vec::with_capacity(commits.len());
    for c in commits {
        let h = c.hash.as_str();
        let mut row = Row::default();
        // lanes coming into this commit
        let incoming: Vec<usize> = lanes
            .iter()
            .enumerate()
            .filter(|(_, l)| **l == Some(h))
            .map(|(i, _)| i)
            .collect();
        let col = match incoming.first() {
            Some(&i) => i,
            None => free(&mut lanes),
        };
        row.col = col;
        for (i, l) in lanes.iter().enumerate() {
            match l {
                Some(x) if *x == h => row.top.push((i, col)),
                Some(_) => row.top.push((i, i)),
                None => {}
            }
        }
        for &i in &incoming {
            lanes[i] = None;
        }
        // parents: the first one continues this lane, the others take existing or new lanes
        for (k, p) in c.parents.iter().enumerate() {
            let p = p.as_str();
            let existing = lanes.iter().position(|l| *l == Some(p));
            let target = if let (Some(j), 0) = (existing, k)
                && j > col
                && lanes[col].is_none()
            {
                // the first parent already has a lane further right: bring it here, so the
                // main line stays on the left
                lanes[j] = None;
                lanes[col] = Some(p);
                row.bottom.push((j, col));
                col
            } else if let Some(j) = existing {
                j
            } else if k == 0 {
                lanes[col] = Some(p);
                col
            } else {
                let j = free(&mut lanes);
                lanes[j] = Some(p);
                j
            };
            row.bottom.push((col, target));
        }
        // lanes passing by go straight down
        for &(i, j) in &row.top {
            if i == j && i != col && lanes[i].is_some() {
                row.bottom.push((i, i));
            }
        }
        while lanes.last() == Some(&None) {
            lanes.pop();
        }
        row.width = lanes
            .len()
            .max(col + 1)
            .max(row.top.iter().map(|e| e.0 + 1).max().unwrap_or(0));
        rows.push(row);
    }
    rows
}

fn free<'a>(lanes: &mut Vec<Option<&'a str>>) -> usize {
    match lanes.iter().position(Option::is_none) {
        Some(i) => i,
        None => {
            lanes.push(None);
            lanes.len() - 1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(h: &str, p: &[&str]) -> Commit {
        Commit {
            hash: h.into(),
            parents: p.iter().map(|s| s.to_string()).collect(),
            author: String::new(),
            email: String::new(),
            time: 0,
            refs: vec![],
            subject: String::new(),
        }
    }

    #[test]
    fn merge_and_branch() {
        // d merges c and b; c and b both come from a
        let v = vec![
            c("d", &["c", "b"]),
            c("c", &["a"]),
            c("b", &["a"]),
            c("a", &[]),
        ];
        let r = layout(&v);
        assert_eq!(r[0].col, 0);
        assert_eq!(r[0].bottom, vec![(0, 0), (0, 1)]);
        assert_eq!(r[1].col, 0);
        assert_eq!(r[2].col, 1);
        // b's lane merges into a's lane
        assert_eq!(r[2].bottom.iter().find(|e| e.0 == 1), Some(&(1, 0)));
        assert_eq!(r[3].col, 0);
        assert!(r[3].bottom.is_empty());
    }
}
