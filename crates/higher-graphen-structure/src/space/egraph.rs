//! Deterministic E-Graph (Union-Find + congruence closure) and quotient space builder.

use higher_graphen_core::Id;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Stable equivalence-class handle inside an [`EGraph`].
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
pub struct EClassId(pub usize);

/// Function/operator node whose children are [`EClassId`] handles.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
pub struct ENode {
    /// Operator or structural tag.
    pub op: String,
    /// Ordered child equivalence-class identifiers.
    pub children: Vec<EClassId>,
}

/// Deterministic Union-Find + congruence-closure E-Graph.
#[derive(Clone, Debug, Default)]
pub struct EGraph {
    parent: Vec<usize>,
    memo: BTreeMap<ENode, EClassId>,
    nodes_by_class: Vec<Vec<ENode>>,
    dirty: bool,
}

impl EGraph {
    /// Creates an empty E-Graph.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the canonical representative of `id` with path compression.
    pub fn find(&mut self, id: EClassId) -> EClassId {
        let mut root = id.0;
        while self.parent[root] != root {
            root = self.parent[root];
        }
        let mut curr = id.0;
        while self.parent[curr] != root {
            let next = self.parent[curr];
            self.parent[curr] = root;
            curr = next;
        }
        EClassId(root)
    }

    /// Inserts an [`ENode`], reusing its existing e-class when structurally identical.
    pub fn add_enode(&mut self, op: impl Into<String>, children: Vec<EClassId>) -> EClassId {
        let canon_children: Vec<EClassId> = children.into_iter().map(|c| self.find(c)).collect();
        let node = ENode {
            op: op.into(),
            children: canon_children,
        };
        if let Some(&existing) = self.memo.get(&node) {
            return self.find(existing);
        }
        let id = EClassId(self.parent.len());
        self.parent.push(id.0);
        self.memo.insert(node.clone(), id);
        self.nodes_by_class.push(vec![node]);
        id
    }

    /// Merges the equivalence classes containing `a` and `b` deterministically.
    pub fn union(&mut self, a: EClassId, b: EClassId) -> EClassId {
        let ra = self.find(a);
        let rb = self.find(b);
        if ra == rb {
            return ra;
        }
        let (keep, drop) = if ra.0 < rb.0 { (ra, rb) } else { (rb, ra) };
        self.parent[drop.0] = keep.0;
        let moved = std::mem::take(&mut self.nodes_by_class[drop.0]);
        self.nodes_by_class[keep.0].extend(moved);
        self.dirty = true;
        keep
    }

    /// Iterates congruence closure until no two identical canonical [`ENode`]s
    /// live in distinct equivalence classes.
    pub fn rebuild(&mut self) {
        while self.dirty {
            self.dirty = false;
            let mut new_memo: BTreeMap<ENode, EClassId> = BTreeMap::new();
            let mut pending: Vec<(EClassId, EClassId)> = Vec::new();
            let count = self.parent.len();
            for idx in 0..count {
                let root = self.find(EClassId(idx));
                if root.0 != idx {
                    continue;
                }
                let mut canon_nodes = BTreeSet::new();
                for node in self.nodes_by_class[idx].clone() {
                    let c_children = node.children.into_iter().map(|c| self.find(c)).collect();
                    let canon = ENode {
                        op: node.op,
                        children: c_children,
                    };
                    if let Some(&prev) = new_memo.get(&canon) {
                        pending.push((prev, root));
                    } else {
                        new_memo.insert(canon.clone(), root);
                    }
                    canon_nodes.insert(canon);
                }
                self.nodes_by_class[idx] = canon_nodes.into_iter().collect();
            }
            self.memo = new_memo;
            for (a, b) in pending {
                self.union(a, b);
            }
        }
    }

    /// Returns all equivalence classes sorted deterministically.
    pub fn equivalence_classes(&mut self) -> Vec<Vec<EClassId>> {
        self.rebuild();
        let mut groups: BTreeMap<usize, Vec<EClassId>> = BTreeMap::new();
        for idx in 0..self.parent.len() {
            let root = self.find(EClassId(idx));
            groups.entry(root.0).or_default().push(EClassId(idx));
        }
        groups.into_values().collect()
    }
}

/// One equivalence class in a quotient space report.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuotientClass {
    /// Canonical representative cell identifier.
    pub canonical_id: Id,
    /// All member cell identifiers collapsed into this class.
    pub member_ids: Vec<Id>,
    /// Structural operator signature shared by members.
    pub signature: String,
}

/// Structured output of E-Graph quotient compression over structural signatures.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuotientSpaceReport {
    /// Resulting quotient equivalence classes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub quotient_classes: Vec<QuotientClass>,
    /// Mapping from every input cell ID to its canonical class representative.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub canonical_map: BTreeMap<Id, Id>,
    /// Structural clone groups (classes with `member_ids.len() >= 2`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub clone_groups: Vec<Vec<Id>>,
    /// Number of input cells before quotienting.
    pub original_cell_count: usize,
    /// Number of classes after quotienting.
    pub quotient_cell_count: usize,
    /// Number of cells collapsed (`original - quotient`).
    pub collapsed_cell_count: usize,
    /// Explicit loss declarations for collapsed distinctions.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub information_loss: Vec<String>,
}

fn build_quotient_report(
    signatures: &BTreeMap<Id, (String, Vec<Id>)>,
    grouped: BTreeMap<EClassId, Vec<Id>>,
) -> QuotientSpaceReport {
    let mut quotient_classes = Vec::new();
    let mut canonical_map = BTreeMap::new();
    let mut clone_groups = Vec::new();
    for mut members in grouped.into_values() {
        members.sort();
        let canonical = members[0].clone();
        for m in &members {
            canonical_map.insert(m.clone(), canonical.clone());
        }
        let sig = signatures
            .get(&canonical)
            .map(|(op, ch)| format!("{op}({})", ch.len()))
            .unwrap_or_default();
        if members.len() >= 2 {
            clone_groups.push(members.clone());
        }
        quotient_classes.push(QuotientClass {
            canonical_id: canonical,
            member_ids: members,
            signature: sig,
        });
    }
    quotient_classes.sort_by(|a, b| a.canonical_id.cmp(&b.canonical_id));
    clone_groups.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
    let original_cell_count = signatures.len();
    let quotient_cell_count = quotient_classes.len();
    let collapsed_cell_count = original_cell_count.saturating_sub(quotient_cell_count);
    let information_loss = if collapsed_cell_count > 0 {
        vec![format!(
            "collapsed {collapsed_cell_count} structurally equivalent cell(s) into {quotient_cell_count} quotient class(es)"
        )]
    } else {
        Vec::new()
    };
    QuotientSpaceReport {
        quotient_classes,
        canonical_map,
        clone_groups,
        original_cell_count,
        quotient_cell_count,
        collapsed_cell_count,
        information_loss,
    }
}

/// Computes a deterministic quotient space from structural `(op, child_ids)` signatures
/// and optional explicit equivalence pairs using [`EGraph`] congruence closure.
#[must_use]
pub fn compute_quotient_from_signatures(
    signatures: &BTreeMap<Id, (String, Vec<Id>)>,
    explicit_equivalences: &[(Id, Id)],
) -> QuotientSpaceReport {
    let mut eg = EGraph::new();
    let mut class_of: BTreeMap<Id, EClassId> = BTreeMap::new();
    let mut all_ids: BTreeSet<Id> = signatures.keys().cloned().collect();
    for (_, children) in signatures.values() {
        all_ids.extend(children.iter().cloned());
    }
    for id in &all_ids {
        let leaf = eg.add_enode(format!("leaf:{id}"), Vec::new());
        class_of.insert(id.clone(), leaf);
    }
    for (cell_id, (op, children)) in signatures {
        let child_classes: Vec<EClassId> = children
            .iter()
            .filter_map(|c| class_of.get(c).copied())
            .collect();
        let struct_cls = eg.add_enode(op.clone(), child_classes);
        if class_of.contains_key(cell_id) {
            class_of.insert(cell_id.clone(), struct_cls);
        }
    }
    for (a, b) in explicit_equivalences {
        if let (Some(&ca), Some(&cb)) = (class_of.get(a), class_of.get(b)) {
            eg.union(ca, cb);
        }
    }
    eg.rebuild();
    let mut grouped: BTreeMap<EClassId, Vec<Id>> = BTreeMap::new();
    for id in signatures.keys() {
        if let Some(&cid) = class_of.get(id) {
            grouped.entry(eg.find(cid)).or_default().push(id.clone());
        }
    }
    build_quotient_report(signatures, grouped)
}
