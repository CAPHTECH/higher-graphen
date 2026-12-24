//! Non-constant typed cellular sheaf over function effects, architectural layers,
//! and lock acquisition ordering.

use super::{analyze_sheaf_cohomology, CellularSheaf, EdgeRestriction};
use crate::obstruction::{Obstruction, ObstructionExplanation, ObstructionType};
use higher_graphen_core::{Confidence, Id, Provenance, Result, Severity, SourceKind, SourceRef};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Effect bit: filesystem / general I/O.
pub const EFFECT_IO: u32 = 1 << 0;
/// Effect bit: database read/write access.
pub const EFFECT_DB: u32 = 1 << 1;
/// Effect bit: `unsafe` block or FFI call.
pub const EFFECT_UNSAFE: u32 = 1 << 2;
/// Effect bit: explicit `panic!` / `unwrap` / `expect` risk.
pub const EFFECT_PANIC: u32 = 1 << 3;

/// Per-node stalk carrying layer rank, effect bitmask, and held/acquired lock ranks.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TypedNodeStalk {
    /// Function or module cell identifier.
    pub id: Id,
    /// Architectural layer rank (lower = higher-level entrypoint, higher = lower-level primitive).
    pub layer_rank: u32,
    /// Bitmask of effects (`EFFECT_IO`, `EFFECT_DB`, `EFFECT_UNSAFE`, `EFFECT_PANIC`).
    pub effect_bits: u32,
    /// Ordered lock rank identifiers acquired inside this node.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lock_ranks: Vec<u32>,
}

/// Directed call edge carrying effect allowance and layer-monotonicity policy.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TypedCallEdge {
    /// Edge identifier.
    pub edge_id: Id,
    /// Caller node identifier.
    pub from: Id,
    /// Callee node identifier.
    pub to: Id,
    /// Effect bitmask allowed to cross this boundary.
    pub allowed_effect_mask: u32,
    /// When `true`, requires `from.layer_rank <= to.layer_rank`.
    pub requires_monotone_layer: bool,
}

/// Input bundle for non-constant typed effect/layer/lock cellular sheaf analysis.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectLayerSheafInput {
    /// Owning space identifier.
    pub space_id: Id,
    /// Typed node stalks.
    pub nodes: Vec<TypedNodeStalk>,
    /// Typed call edges with restriction contracts.
    pub edges: Vec<TypedCallEdge>,
}

/// Category of typed sheaf violation.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TypedSheafViolationKind {
    /// Callee exhibits an effect disallowed across this edge contract.
    EffectLeak,
    /// Lower-level layer calls back into a higher-level layer.
    LayerInversion,
    /// Two call paths acquire locks in conflicting opposite orders.
    LockOrderInversion,
}

/// Concrete typed sheaf violation witness.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TypedSheafViolation {
    /// Violation kind.
    pub kind: TypedSheafViolationKind,
    /// Witness edge identifier.
    pub edge_id: Id,
    /// Caller identifier.
    pub from_id: Id,
    /// Callee identifier.
    pub to_id: Id,
    /// Human-readable explanation.
    pub detail: String,
}

/// Output report for non-constant typed effect/layer/lock cellular sheaf cohomology.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TypedSheafReport {
    /// Global consistent section dimension `H^0`.
    pub h0_dimension: usize,
    /// Global inconsistency dimension `H^1`.
    pub h1_dimension: usize,
    /// Concrete contract violations detected on edges.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub violations: Vec<TypedSheafViolation>,
    /// Pairs of lock ranks forming mutual ordering inversions (`[a, b]` with both `a->b` and `b->a`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lock_order_cycles: Vec<Vec<Id>>,
    /// Structured HigherGraphen obstructions emitted for violations and `H^1 > 0`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub obstructions: Vec<Obstruction>,
}

fn check_edge_contracts(
    nodes_by_id: &BTreeMap<&Id, &TypedNodeStalk>,
    edges: &[TypedCallEdge],
) -> (Vec<TypedSheafViolation>, BTreeSet<(u32, u32)>) {
    let mut violations = Vec::new();
    let mut lock_pairs = BTreeSet::new();
    for edge in edges {
        let (Some(&src), Some(&dst)) = (nodes_by_id.get(&edge.from), nodes_by_id.get(&edge.to))
        else {
            continue;
        };
        let leaked = dst.effect_bits & !edge.allowed_effect_mask & !src.effect_bits;
        if leaked != 0 {
            violations.push(TypedSheafViolation {
                kind: TypedSheafViolationKind::EffectLeak,
                edge_id: edge.edge_id.clone(),
                from_id: edge.from.clone(),
                to_id: edge.to.clone(),
                detail: format!("effect leak mask 0x{leaked:x} across edge"),
            });
        }
        if edge.requires_monotone_layer && src.layer_rank > dst.layer_rank {
            violations.push(TypedSheafViolation {
                kind: TypedSheafViolationKind::LayerInversion,
                edge_id: edge.edge_id.clone(),
                from_id: edge.from.clone(),
                to_id: edge.to.clone(),
                detail: format!(
                    "layer {} calls upward into layer {}",
                    src.layer_rank, dst.layer_rank
                ),
            });
        }
        for &la in &src.lock_ranks {
            for &lb in &dst.lock_ranks {
                if la != lb {
                    lock_pairs.insert((la, lb));
                }
            }
        }
    }
    (violations, lock_pairs)
}

fn build_effect_sheaf(input: &EffectLayerSheafInput) -> CellularSheaf {
    let mut vdims = BTreeMap::new();
    let mut edims = BTreeMap::new();
    let mut restrictions = Vec::new();
    for node in &input.nodes {
        vdims.insert(node.id.clone(), 4);
    }
    for edge in &input.edges {
        if !(vdims.contains_key(&edge.from) && vdims.contains_key(&edge.to)) {
            continue;
        }
        edims.insert(edge.edge_id.clone(), 4);
        let mut from_mat = vec![vec![0u8; 4]; 4];
        let mut to_mat = vec![vec![0u8; 4]; 4];
        for bit in 0..4usize {
            let allowed = (edge.allowed_effect_mask & (1 << bit)) != 0;
            from_mat[bit][bit] = u8::from(allowed);
            to_mat[bit][bit] = 1;
        }
        restrictions.push(EdgeRestriction {
            edge_id: edge.edge_id.clone(),
            from_vertex: edge.from.clone(),
            to_vertex: edge.to.clone(),
            from_matrix: from_mat,
            to_matrix: to_mat,
        });
    }
    CellularSheaf {
        space_id: input.space_id.clone(),
        vertex_stalk_dims: vdims,
        edge_stalk_dims: edims,
        restrictions,
    }
}

/// Evaluates a non-constant 4-effect `F_2` cellular sheaf together with layer monotonicity
/// and cross-call lock acquisition order inversions.
pub fn analyze_typed_effect_sheaf(input: &EffectLayerSheafInput) -> Result<TypedSheafReport> {
    let nodes_by_id: BTreeMap<&Id, &TypedNodeStalk> =
        input.nodes.iter().map(|n| (&n.id, n)).collect();
    let (mut violations, lock_pairs) = check_edge_contracts(&nodes_by_id, &input.edges);
    let mut lock_order_cycles = Vec::new();
    for &(la, lb) in &lock_pairs {
        if la < lb && lock_pairs.contains(&(lb, la)) {
            let ca = Id::new(format!("lock:{la}"))?;
            let cb = Id::new(format!("lock:{lb}"))?;
            lock_order_cycles.push(vec![ca.clone(), cb.clone()]);
            violations.push(TypedSheafViolation {
                kind: TypedSheafViolationKind::LockOrderInversion,
                edge_id: Id::new(format!("lock_inv:{la}_{lb}"))?,
                from_id: ca,
                to_id: cb,
                detail: format!("conflicting lock acquisition order {la}->{lb} and {lb}->{la}"),
            });
        }
    }
    let sheaf = build_effect_sheaf(input);
    let coh = analyze_sheaf_cohomology(&sheaf)?;
    let mut obstructions = coh.obstructions;
    if !violations.is_empty() {
        let prov = Provenance::new(
            SourceRef::new(SourceKind::custom("typed_sheaf")?)
                .with_uri("higher-graphen://typed-sheaf")?,
            Confidence::new(1.0)?,
        );
        let obs = Obstruction::new(
            Id::new(format!("obs:typed_sheaf:{}", input.space_id))?,
            input.space_id.clone(),
            ObstructionType::custom("typed_sheaf_contract_violation")?,
            ObstructionExplanation::new(format!(
                "typed effect/layer/lock sheaf detected {} violation(s)",
                violations.len()
            ))?,
            Severity::High,
            prov,
        );
        obstructions.push(obs);
    }
    Ok(TypedSheafReport {
        h0_dimension: coh.h0_dimension,
        h1_dimension: coh.h1_dimension,
        violations,
        lock_order_cycles,
        obstructions,
    })
}
