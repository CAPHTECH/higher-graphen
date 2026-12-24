//! Formal Concept Analysis (FCA) and Galois connections via Ganter's NextClosure.

use super::SpaceReader;
use crate::space::traversal::TraversalDirection;
use higher_graphen_core::{Id, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Binary incidence context `(G, M, I)` relating objects `G` to attributes `M`.
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FormalContext {
    /// Sorted unique object identifiers.
    pub objects: Vec<Id>,
    /// Sorted unique attribute identifiers.
    pub attributes: Vec<Id>,
    /// Mapping from object identifier to its set of possessed attributes.
    pub incidences: BTreeMap<Id, BTreeSet<Id>>,
}

impl FormalContext {
    /// Constructs a normalized formal context from an object→attribute incidence map.
    #[must_use]
    pub fn new(incidences: BTreeMap<Id, BTreeSet<Id>>) -> Self {
        let mut objects = BTreeSet::new();
        let mut attributes = BTreeSet::new();
        for (obj, attrs) in &incidences {
            objects.insert(obj.clone());
            attributes.extend(attrs.iter().cloned());
        }
        Self {
            objects: objects.into_iter().collect(),
            attributes: attributes.into_iter().collect(),
            incidences,
        }
    }

    /// Extracts a bounded formal context from outgoing relations of `object_ids` in `reader`.
    pub fn from_space_relations_in<R: SpaceReader>(
        reader: &R,
        space_id: &Id,
        object_ids: &[Id],
        relation_types: &[String],
    ) -> Result<Self> {
        let mut map = BTreeMap::new();
        for obj in object_ids {
            let edges = reader.incident_edges(
                space_id,
                obj,
                TraversalDirection::Outgoing,
                relation_types,
            )?;
            let attrs: BTreeSet<Id> = edges
                .into_iter()
                .filter(|e| &e.from_cell_id == obj && e.to_cell_id != *obj)
                .map(|e| e.to_cell_id)
                .collect();
            map.insert(obj.clone(), attrs);
        }
        Ok(Self::new(map))
    }

    /// Galois operator `B'`: returns all objects sharing every attribute in `attrs`.
    #[must_use]
    pub fn extent(&self, attrs: &BTreeSet<Id>) -> BTreeSet<Id> {
        let mut out = BTreeSet::new();
        for obj in &self.objects {
            let obj_attrs = self.incidences.get(obj);
            let ok = attrs
                .iter()
                .all(|a| obj_attrs.is_some_and(|s| s.contains(a)));
            if ok {
                out.insert(obj.clone());
            }
        }
        out
    }

    /// Galois operator `A'`: returns all attributes shared by every object in `objs`.
    #[must_use]
    pub fn intent(&self, objs: &BTreeSet<Id>) -> BTreeSet<Id> {
        if objs.is_empty() {
            return self.attributes.iter().cloned().collect();
        }
        let mut iter = objs.iter();
        let first = iter.next().expect("non-empty");
        let mut shared = self.incidences.get(first).cloned().unwrap_or_default();
        for obj in iter {
            match self.incidences.get(obj) {
                Some(attrs) => shared.retain(|a| attrs.contains(a)),
                None => {
                    shared.clear();
                    break;
                }
            }
        }
        shared
    }

    /// Closure operator `B'' = intent(extent(B))`.
    #[must_use]
    pub fn close_intent(&self, attrs: &BTreeSet<Id>) -> BTreeSet<Id> {
        self.intent(&self.extent(attrs))
    }
}

/// Closed pair `(extent, intent)` in the concept lattice.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FormalConcept {
    /// Deterministic concept identifier (`concept:0`, ...).
    pub id: Id,
    /// Objects belonging to this concept.
    pub extent: Vec<Id>,
    /// Attributes shared by this concept's objects.
    pub intent: Vec<Id>,
}

/// Group of objects (or attributes) with identical non-empty incidence signatures.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConceptEquivalenceGroup {
    /// Equivalent member identifiers (size >= 2).
    pub members: Vec<Id>,
    /// Shared non-empty attribute (or object) signature.
    pub shared_signature: Vec<Id>,
}

/// Output report for Formal Concept Analysis.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConceptLatticeReport {
    /// Enumerated concepts in lectic order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub concepts: Vec<FormalConcept>,
    /// Covering edges `(subconcept_id, superconcept_id)` of the Hasse diagram.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hasse_edges: Vec<(Id, Id)>,
    /// Objects with identical non-empty attribute sets (duplicate responsibility / redundant tests).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub object_equivalence_groups: Vec<ConceptEquivalenceGroup>,
    /// Attributes shared by the exact same non-empty set of objects.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attribute_equivalence_groups: Vec<ConceptEquivalenceGroup>,
    /// True if lattice enumeration stopped at `max_concepts`.
    pub truncated: bool,
    /// Structured bounds diagnostics.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub obstructions: Vec<String>,
}

fn next_closure(ctx: &FormalContext, current: &BTreeSet<Id>) -> Option<BTreeSet<Id>> {
    for idx in (0..ctx.attributes.len()).rev() {
        let attr = &ctx.attributes[idx];
        if current.contains(attr) {
            continue;
        }
        let mut candidate: BTreeSet<Id> = ctx.attributes[..idx]
            .iter()
            .filter(|a| current.contains(*a))
            .cloned()
            .collect();
        candidate.insert(attr.clone());
        let closed = ctx.close_intent(&candidate);
        let prefix_ok = ctx.attributes[..idx]
            .iter()
            .all(|a| closed.contains(a) == current.contains(a));
        if prefix_ok {
            return Some(closed);
        }
    }
    None
}

fn build_hasse_edges(concepts: &[FormalConcept]) -> Vec<(Id, Id)> {
    let extents: Vec<BTreeSet<&Id>> = concepts.iter().map(|c| c.extent.iter().collect()).collect();
    let mut edges = Vec::new();
    for i in 0..concepts.len() {
        for j in 0..concepts.len() {
            if i == j || !extents[i].is_subset(&extents[j]) || extents[i].len() == extents[j].len()
            {
                continue;
            }
            let covered = (0..concepts.len()).all(|k| {
                k == i
                    || k == j
                    || !(extents[i].is_subset(&extents[k]) && extents[k].is_subset(&extents[j]))
            });
            if covered {
                edges.push((concepts[i].id.clone(), concepts[j].id.clone()));
            }
        }
    }
    edges
}

fn equivalence_groups(forward: &BTreeMap<Id, BTreeSet<Id>>) -> Vec<ConceptEquivalenceGroup> {
    let mut by_sig: BTreeMap<Vec<Id>, Vec<Id>> = BTreeMap::new();
    for (item, sig) in forward {
        if sig.is_empty() {
            continue;
        }
        by_sig
            .entry(sig.iter().cloned().collect())
            .or_default()
            .push(item.clone());
    }
    let mut groups: Vec<ConceptEquivalenceGroup> = by_sig
        .into_iter()
        .filter(|(_, members)| members.len() >= 2)
        .map(|(shared_signature, mut members)| {
            members.sort();
            ConceptEquivalenceGroup {
                members,
                shared_signature,
            }
        })
        .collect();
    groups.sort_by(|a, b| {
        b.shared_signature
            .len()
            .cmp(&a.shared_signature.len())
            .then_with(|| a.members.cmp(&b.members))
    });
    groups
}

/// Computes the formal concept lattice (bounded by `max_concepts`), Hasse covering edges,
/// and exact object/attribute equivalence groups.
pub fn compute_concept_lattice(
    ctx: &FormalContext,
    max_concepts: usize,
) -> Result<ConceptLatticeReport> {
    let mut concepts = Vec::new();
    let mut obstructions = Vec::new();
    let mut truncated = false;
    let cap = max_concepts.max(1);
    let mut current = ctx.close_intent(&BTreeSet::new());
    loop {
        let extent: Vec<Id> = ctx.extent(&current).into_iter().collect();
        let intent: Vec<Id> = current.iter().cloned().collect();
        let cid = Id::new(format!("concept:{}", concepts.len()))?;
        concepts.push(FormalConcept {
            id: cid,
            extent,
            intent,
        });
        if concepts.len() >= cap {
            if next_closure(ctx, &current).is_some() {
                truncated = true;
                obstructions.push("concept_lattice_truncated".to_owned());
            }
            break;
        }
        match next_closure(ctx, &current) {
            Some(next) => current = next,
            None => break,
        }
    }
    let mut attr_map: BTreeMap<Id, BTreeSet<Id>> = BTreeMap::new();
    for (obj, attrs) in &ctx.incidences {
        for attr in attrs {
            attr_map
                .entry(attr.clone())
                .or_default()
                .insert(obj.clone());
        }
    }
    let hasse_edges = build_hasse_edges(&concepts);
    Ok(ConceptLatticeReport {
        concepts,
        hasse_edges,
        object_equivalence_groups: equivalence_groups(&ctx.incidences),
        attribute_equivalence_groups: equivalence_groups(&attr_map),
        truncated,
        obstructions,
    })
}
