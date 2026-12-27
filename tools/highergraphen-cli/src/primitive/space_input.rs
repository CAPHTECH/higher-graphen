//! Shared JSON-to-`InMemorySpaceStore` builder for graph/space/complex CLI primitives.

use super::domain_error;
use crate::cli_error::CliError;
use higher_graphen_core::Id;
use higher_graphen_structure::space::{
    Cell, Complex, ComplexType, InMemorySpaceStore, Incidence, IncidenceOrientation, Space,
};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

/// One directed or undirected edge inside a JSON [`SpaceSpec`].
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct EdgeSpec {
    #[serde(default)]
    pub(crate) id: Option<Id>,
    pub(crate) from: Id,
    pub(crate) to: Id,
    #[serde(default)]
    pub(crate) relation: Option<String>,
    #[serde(default = "default_true")]
    pub(crate) directed: bool,
    #[serde(default)]
    pub(crate) weight: Option<f64>,
}

/// Optional 2-cell face referencing boundary 1-cell (edge) identifiers.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FaceSpec {
    pub(crate) id: Id,
    #[serde(default)]
    pub(crate) boundary_edges: Vec<Id>,
}

/// Compact JSON specification of a finite space, graph, or 2-complex.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SpaceSpec {
    #[serde(default)]
    pub(crate) space_id: Option<Id>,
    #[serde(default)]
    pub(crate) nodes: Vec<Id>,
    #[serde(default)]
    pub(crate) edges: Vec<EdgeSpec>,
    #[serde(default)]
    pub(crate) faces: Vec<FaceSpec>,
}

/// Built space bundle ready for structure/topology/reasoning APIs.
pub(crate) struct BuiltSpace {
    pub(crate) space_id: Id,
    pub(crate) complex_id: Id,
    pub(crate) store: InMemorySpaceStore,
    pub(crate) edge_weights: BTreeMap<Id, f64>,
}

fn default_true() -> bool {
    true
}

pub(crate) fn build_in_memory_space(
    primitive: &str,
    spec: &SpaceSpec,
) -> Result<BuiltSpace, CliError> {
    let space_id = match &spec.space_id {
        Some(id) => id.clone(),
        None => Id::new("space:default").map_err(|e| domain_error(primitive, e.to_string()))?,
    };
    let complex_id =
        Id::new("complex:default").map_err(|e| domain_error(primitive, e.to_string()))?;
    let mut store = InMemorySpaceStore::new();
    store
        .insert_space(Space::new(space_id.clone(), space_id.as_str()))
        .map_err(|e| domain_error(primitive, e.to_string()))?;

    let mut complex = Complex::new(
        complex_id.clone(),
        space_id.clone(),
        "default",
        ComplexType::CellComplex,
    );
    let node_ids = collect_node_ids(spec);
    insert_nodes(primitive, &mut store, &mut complex, &space_id, &node_ids)?;
    let edge_weights = insert_edges(primitive, &mut store, &mut complex, &space_id, &spec.edges)?;
    insert_faces(primitive, &mut store, &mut complex, &space_id, &spec.faces)?;
    store
        .insert_complex(complex)
        .map_err(|e| domain_error(primitive, e.to_string()))?;
    Ok(BuiltSpace {
        space_id,
        complex_id,
        store,
        edge_weights,
    })
}

fn collect_node_ids(spec: &SpaceSpec) -> BTreeSet<Id> {
    let mut ids: BTreeSet<Id> = spec.nodes.iter().cloned().collect();
    for edge in &spec.edges {
        ids.insert(edge.from.clone());
        ids.insert(edge.to.clone());
    }
    ids
}

fn insert_nodes(
    primitive: &str,
    store: &mut InMemorySpaceStore,
    complex: &mut Complex,
    space_id: &Id,
    node_ids: &BTreeSet<Id>,
) -> Result<(), CliError> {
    for node_id in node_ids {
        let cell = Cell::new(node_id.clone(), space_id.clone(), 0, "node");
        store
            .insert_cell(cell)
            .map_err(|e| domain_error(primitive, e.to_string()))?;
        complex.cell_ids.push(node_id.clone());
    }
    Ok(())
}

fn insert_edges(
    primitive: &str,
    store: &mut InMemorySpaceStore,
    complex: &mut Complex,
    space_id: &Id,
    edges: &[EdgeSpec],
) -> Result<BTreeMap<Id, f64>, CliError> {
    let mut edge_weights = BTreeMap::new();
    for (idx, edge) in edges.iter().enumerate() {
        let edge_id = match &edge.id {
            Some(id) => id.clone(),
            None => Id::new(format!("edge:{idx}"))
                .map_err(|e| domain_error(primitive, e.to_string()))?,
        };
        let rel = edge.relation.as_deref().unwrap_or("rel");
        let orientation = if edge.directed {
            IncidenceOrientation::Directed
        } else {
            IncidenceOrientation::Undirected
        };
        let mut inc = Incidence::new(
            edge_id.clone(),
            space_id.clone(),
            edge.from.clone(),
            edge.to.clone(),
            rel,
            orientation,
        );
        if let Some(weight) = edge.weight {
            inc = inc.with_weight(weight);
            edge_weights.insert(edge_id.clone(), weight);
        }
        store
            .insert_incidence(inc)
            .map_err(|e| domain_error(primitive, e.to_string()))?;
        let edge_cell = Cell::new(edge_id.clone(), space_id.clone(), 1, rel)
            .with_boundary_cell(edge.from.clone())
            .with_boundary_cell(edge.to.clone());
        store
            .insert_cell(edge_cell)
            .map_err(|e| domain_error(primitive, e.to_string()))?;
        complex.cell_ids.push(edge_id.clone());
        complex.incidence_ids.push(edge_id);
        complex.max_dimension = complex.max_dimension.max(1);
    }
    Ok(edge_weights)
}

fn insert_faces(
    primitive: &str,
    store: &mut InMemorySpaceStore,
    complex: &mut Complex,
    space_id: &Id,
    faces: &[FaceSpec],
) -> Result<(), CliError> {
    for face in faces {
        let mut cell = Cell::new(face.id.clone(), space_id.clone(), 2, "face");
        for edge_id in &face.boundary_edges {
            cell = cell.with_boundary_cell(edge_id.clone());
        }
        store
            .insert_cell(cell)
            .map_err(|e| domain_error(primitive, e.to_string()))?;
        complex.cell_ids.push(face.id.clone());
        complex.max_dimension = complex.max_dimension.max(2);
    }
    Ok(())
}
