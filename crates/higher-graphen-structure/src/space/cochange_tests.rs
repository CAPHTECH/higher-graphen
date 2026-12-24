use super::cochange::*;
use higher_graphen_core::{Id, ReviewStatus};
use std::collections::BTreeSet;

fn id(s: &str) -> Id {
    Id::new(s).expect("valid id")
}

#[test]
fn cochange_ranks_hidden_coupling_above_static_edges_and_stays_unreviewed() {
    let commits = vec![
        CommitHyperedge {
            commit_id: "c1".into(),
            member_ids: vec![id("schema.sql"), id("parser.rs"), id("a.rs")],
        },
        CommitHyperedge {
            commit_id: "c2".into(),
            member_ids: vec![id("schema.sql"), id("parser.rs")],
        },
        CommitHyperedge {
            commit_id: "c3".into(),
            member_ids: vec![id("schema.sql"), id("parser.rs"), id("a.rs")],
        },
    ];
    let static_edges = BTreeSet::from([(id("a.rs"), id("parser.rs"))]);
    let rep = analyze_cochange_hypergraph(&CochangeInput {
        commits,
        static_edges,
        min_cochange_count: 2,
        max_pairs: 10,
    });
    assert_eq!(rep.static_confirmed_pairs, 1);
    assert!(!rep.hidden_couplings[0].has_static_edge);
    assert_eq!(rep.hidden_couplings[0].left_id, id("parser.rs"));
    assert_eq!(rep.hidden_couplings[0].right_id, id("schema.sql"));
    assert_eq!(
        rep.hidden_couplings[0].review_status,
        ReviewStatus::Unreviewed
    );
}
