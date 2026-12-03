//! Lane connections between the commits in a history page.

use std::collections::HashMap;

use super::history::CommitSummary;

#[derive(Clone, Default, Debug, PartialEq)]
pub struct RowArt {
    pub through: Vec<u32>,
    pub incoming: Vec<u32>,
    pub outgoing: Vec<u32>,
}

fn insert(lanes: &mut Vec<u32>, lane: u32) {
    if !lanes.contains(&lane) {
        lanes.push(lane);
    }
}

pub fn route(commits: &[CommitSummary]) -> Vec<RowArt> {
    let rows: HashMap<_, _> = commits
        .iter()
        .enumerate()
        .map(|(i, c)| (&c.sha, i))
        .collect();
    let mut art = vec![RowArt::default(); commits.len()];
    for (i, child) in commits.iter().enumerate() {
        for (k, &p) in child
            .parents
            .iter()
            .filter_map(|sha| rows.get(sha))
            .enumerate()
        {
            let target = commits[p].lane;
            let travel = if k == 0 { child.lane } else { target };
            if p > i {
                for row in &mut art[i + 1..p] {
                    insert(&mut row.through, travel);
                }
            }
            insert(&mut art[p].incoming, travel);
            if k > 0 {
                insert(&mut art[i].outgoing, target);
            }
        }
    }
    art
}

#[cfg(test)]
mod tests {
    use super::{route, RowArt};
    use crate::domain::history::CommitSummary;

    fn commit(sha: &str, lane: u32, parents: &[&str]) -> CommitSummary {
        CommitSummary {
            sha: sha.into(),
            lane,
            parents: parents.iter().map(|p| (*p).into()).collect(),
            author: String::new(),
            author_email: String::new(),
            message_summary: String::new(),
            time: 0,
            refs: vec![],
        }
    }

    #[test]
    fn additional_parent_curves_out_and_continues_through_intermediate_rows() {
        let commits = [
            commit("merge", 0, &["main", "topic"]),
            commit("main", 0, &["base"]),
            commit("topic", 1, &["base"]),
            commit("base", 0, &[]),
        ];
        let art = route(&commits);
        assert_eq!(art[0].outgoing, [1]);
        assert_eq!(art[1].through, [1]);
        assert_eq!(art[2].incoming, [1]);
        assert_eq!(art[3].incoming, [0, 1]);
        assert_eq!(route(&commits[..1]), [RowArt::default()]);
    }
}
