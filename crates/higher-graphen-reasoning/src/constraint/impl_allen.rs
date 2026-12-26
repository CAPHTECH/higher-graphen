//! Default Allen's 13-relation Interval Algebra solver using deterministic PC-2.

use super::spec::{
    constraint_error, make_constraint_obstruction, AllenBase, AllenConflictWitness, AllenNetwork,
    AllenRelationSet, AllenReport, AllenSolver,
};
use higher_graphen_core::{Id, Result};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Default Allen Interval Algebra solver backed by exact 13×13 composition and PC-2.
#[derive(Clone, Copy, Debug, Default)]
pub struct DefaultAllenSolver;

/// Canonical converse map indexed by `AllenBase` discriminant (`0..13`).
const CONVERSE: [usize; 13] = [1, 0, 3, 2, 5, 4, 7, 6, 9, 8, 11, 10, 12];

/// Exact 13×13 Allen Interval Algebra composition table indexed by `AllenBase` (`0..13`).
/// Bit ordering: Before=0, After=1, Meets=2, MetBy=3, Overlaps=4, OverlappedBy=5,
/// Starts=6, StartedBy=7, During=8, Contains=9, Finishes=10, FinishedBy=11, Equals=12.
const COMPOSE: [[u16; 13]; 13] = [
    [
        0x0001, 0x1fff, 0x0001, 0x0155, 0x0001, 0x0155, 0x0001, 0x0001, 0x0155, 0x0001, 0x0155,
        0x0001, 0x0001,
    ],
    [
        0x1fff, 0x0002, 0x052a, 0x0002, 0x052a, 0x0002, 0x052a, 0x0002, 0x052a, 0x0002, 0x0002,
        0x0002, 0x0002,
    ],
    [
        0x0001, 0x02aa, 0x0001, 0x1c00, 0x0001, 0x0150, 0x0004, 0x0004, 0x0150, 0x0001, 0x0150,
        0x0001, 0x0004,
    ],
    [
        0x0a15, 0x0002, 0x10c0, 0x0002, 0x0520, 0x0002, 0x0520, 0x0002, 0x0520, 0x0002, 0x0008,
        0x0008, 0x0008,
    ],
    [
        0x0001, 0x02aa, 0x0001, 0x02a0, 0x0015, 0x1ff0, 0x0010, 0x0a10, 0x0150, 0x0a15, 0x0150,
        0x0015, 0x0010,
    ],
    [
        0x0a15, 0x0002, 0x0a10, 0x0002, 0x1ff0, 0x002a, 0x0520, 0x002a, 0x0520, 0x02aa, 0x0020,
        0x02a0, 0x0020,
    ],
    [
        0x0001, 0x0002, 0x0001, 0x0008, 0x0015, 0x0520, 0x0040, 0x10c0, 0x0100, 0x0a15, 0x0100,
        0x0015, 0x0040,
    ],
    [
        0x0a15, 0x0002, 0x0a10, 0x0008, 0x0a10, 0x0020, 0x10c0, 0x0080, 0x0520, 0x0200, 0x0020,
        0x0200, 0x0080,
    ],
    [
        0x0001, 0x0002, 0x0001, 0x0002, 0x0155, 0x052a, 0x0100, 0x052a, 0x0100, 0x1fff, 0x0100,
        0x0155, 0x0100,
    ],
    [
        0x0a15, 0x02aa, 0x0a10, 0x02a0, 0x0a10, 0x02a0, 0x0a10, 0x0200, 0x1ff0, 0x0200, 0x02a0,
        0x0200, 0x0200,
    ],
    [
        0x0001, 0x0002, 0x0004, 0x0002, 0x0150, 0x002a, 0x0100, 0x002a, 0x0100, 0x02aa, 0x0400,
        0x1c00, 0x0400,
    ],
    [
        0x0001, 0x02aa, 0x0004, 0x02a0, 0x0010, 0x02a0, 0x0010, 0x0200, 0x0150, 0x0200, 0x1c00,
        0x0800, 0x0800,
    ],
    [
        0x0001, 0x0002, 0x0004, 0x0008, 0x0010, 0x0020, 0x0040, 0x0080, 0x0100, 0x0200, 0x0400,
        0x0800, 0x1000,
    ],
];

fn default_space_id(space_id: &Option<Id>) -> Result<Id> {
    match space_id {
        Some(id) => Ok(id.clone()),
        None => Id::new("space/default"),
    }
}

fn validate_and_index(network: &AllenNetwork) -> Result<(Vec<Id>, BTreeMap<Id, usize>)> {
    let mut seen_iv = BTreeSet::new();
    for iv in &network.intervals {
        if !seen_iv.insert(iv.clone()) {
            return Err(constraint_error(
                "intervals",
                format!("duplicate interval id `{iv}`"),
            ));
        }
    }

    let ids: Vec<Id> = seen_iv.into_iter().collect();
    let mut index = BTreeMap::new();
    for (i, iv) in ids.iter().enumerate() {
        index.insert(iv.clone(), i);
    }

    let mut seen_edges = BTreeSet::new();
    for edge in &network.edges {
        if !seen_edges.insert(edge.id.clone()) {
            return Err(constraint_error(
                "edges",
                format!("duplicate edge id `{}`", edge.id),
            ));
        }
        if !index.contains_key(&edge.from) {
            return Err(constraint_error(
                "edges",
                format!("undeclared interval `{}`", edge.from),
            ));
        }
        if !index.contains_key(&edge.to) {
            return Err(constraint_error(
                "edges",
                format!("undeclared interval `{}`", edge.to),
            ));
        }
    }
    Ok((ids, index))
}

fn init_matrix(n: usize) -> Vec<Vec<AllenRelationSet>> {
    let mut mat = vec![vec![AllenRelationSet::FULL; n]; n];
    let eq = AllenRelationSet::singleton(AllenBase::Equals);
    for (i, row) in mat.iter_mut().enumerate() {
        row[i] = eq;
    }
    mat
}

fn apply_edges(
    solver: &DefaultAllenSolver,
    network: &AllenNetwork,
    index: &BTreeMap<Id, usize>,
    mat: &mut [Vec<AllenRelationSet>],
) -> Result<Option<(usize, usize, usize)>> {
    for edge in &network.edges {
        let i = *index
            .get(&edge.from)
            .ok_or_else(|| constraint_error("edges", "missing from index"))?;
        let j = *index
            .get(&edge.to)
            .ok_or_else(|| constraint_error("edges", "missing to index"))?;
        mat[i][j] = mat[i][j].intersect(edge.relations);
        mat[j][i] = mat[j][i].intersect(solver.converse(edge.relations));
        if mat[i][j].is_empty() || mat[j][i].is_empty() {
            return Ok(Some((i, j, j)));
        }
    }
    Ok(None)
}

fn push_pair(
    a: usize,
    b: usize,
    queue: &mut VecDeque<(usize, usize)>,
    in_q: &mut BTreeSet<(usize, usize)>,
) {
    let pair = if a < b { (a, b) } else { (b, a) };
    if in_q.insert(pair) {
        queue.push_back(pair);
    }
}

fn relax_triple(
    solver: &DefaultAllenSolver,
    mat: &mut [Vec<AllenRelationSet>],
    a: usize,
    b: usize,
    via: usize,
    queue: &mut VecDeque<(usize, usize)>,
    in_q: &mut BTreeSet<(usize, usize)>,
) -> Option<(usize, usize, usize)> {
    let composed = solver.compose(mat[a][via], mat[via][b]);
    let next = mat[a][b].intersect(composed);
    if next.is_empty() {
        return Some((a, b, via));
    }
    if next != mat[a][b] {
        mat[a][b] = next;
        mat[b][a] = solver.converse(next);
        push_pair(a, b, queue, in_q);
    }
    None
}

fn run_pc2(
    solver: &DefaultAllenSolver,
    n: usize,
    mat: &mut [Vec<AllenRelationSet>],
) -> Option<(usize, usize, usize)> {
    let mut queue = VecDeque::new();
    let mut in_q = BTreeSet::new();
    for i in 0..n {
        for j in (i + 1)..n {
            push_pair(i, j, &mut queue, &mut in_q);
        }
    }

    while let Some((i, j)) = queue.pop_front() {
        in_q.remove(&(i, j));
        for k in 0..n {
            if k == i || k == j {
                continue;
            }
            if let Some(w) = relax_triple(solver, mat, k, j, i, &mut queue, &mut in_q) {
                return Some(w);
            }
            if let Some(w) = relax_triple(solver, mat, i, k, j, &mut queue, &mut in_q) {
                return Some(w);
            }
        }
    }
    None
}

fn build_tightened(
    ids: &[Id],
    mat: &[Vec<AllenRelationSet>],
) -> BTreeMap<(Id, Id), AllenRelationSet> {
    let mut tightened = BTreeMap::new();
    for (i, id_i) in ids.iter().enumerate() {
        for (j, id_j) in ids.iter().enumerate().skip(i + 1) {
            tightened.insert((id_i.clone(), id_j.clone()), mat[i][j]);
        }
    }
    tightened
}

fn build_conflict_report(
    space_id: &Option<Id>,
    ids: &[Id],
    witness_idx: (usize, usize, usize),
) -> Result<AllenReport> {
    let sid = default_space_id(space_id)?;
    let witness = AllenConflictWitness {
        i: ids[witness_idx.0].clone(),
        j: ids[witness_idx.1].clone(),
        k: ids[witness_idx.2].clone(),
    };
    let obs = make_constraint_obstruction(
        Id::new("obs/allen/conflict")?,
        &sid,
        "Allen interval algebra network is not path-consistent",
        format!(
            "Relation between `{}` and `{}` collapsed to empty via `{}`",
            witness.i, witness.j, witness.k
        ),
    )?;
    Ok(AllenReport {
        path_consistent: false,
        tightened: BTreeMap::new(),
        conflict_witness: Some(witness),
        obstructions: vec![obs],
    })
}

impl AllenSolver for DefaultAllenSolver {
    fn converse(&self, relations: AllenRelationSet) -> AllenRelationSet {
        let mask = relations.0 & AllenRelationSet::FULL.0;
        let mut out = 0u16;
        for (i, &conv) in CONVERSE.iter().enumerate() {
            if (mask & (1u16 << i)) != 0 {
                out |= 1u16 << conv;
            }
        }
        AllenRelationSet(out)
    }

    fn compose(&self, left: AllenRelationSet, right: AllenRelationSet) -> AllenRelationSet {
        let lm = left.0 & AllenRelationSet::FULL.0;
        let rm = right.0 & AllenRelationSet::FULL.0;
        let mut out = 0u16;
        for (i, row) in COMPOSE.iter().enumerate() {
            if (lm & (1u16 << i)) == 0 {
                continue;
            }
            for (j, &cell) in row.iter().enumerate() {
                if (rm & (1u16 << j)) != 0 {
                    out |= cell;
                }
            }
        }
        AllenRelationSet(out & AllenRelationSet::FULL.0)
    }

    fn check_consistency(&self, network: &AllenNetwork) -> Result<AllenReport> {
        let (ids, index) = validate_and_index(network)?;
        let mut mat = init_matrix(ids.len());
        if let Some(w) = apply_edges(self, network, &index, &mut mat)? {
            return build_conflict_report(&network.space_id, &ids, w);
        }
        if let Some(w) = run_pc2(self, ids.len(), &mut mat) {
            return build_conflict_report(&network.space_id, &ids, w);
        }
        Ok(AllenReport {
            path_consistent: true,
            tightened: build_tightened(&ids, &mat),
            conflict_witness: None,
            obstructions: Vec::new(),
        })
    }
}
