use super::*;
use higher_graphen_core::Id;

fn id(s: &str) -> Id {
    Id::new(s).expect("valid id")
}

#[test]
fn typed_sheaf_detects_effect_leak_layer_inversion_and_lock_order_cycle() {
    let input = EffectLayerSheafInput {
        space_id: id("space:s"),
        nodes: vec![
            TypedNodeStalk {
                id: id("api"),
                layer_rank: 0,
                effect_bits: 0,
                lock_ranks: vec![1],
            },
            TypedNodeStalk {
                id: id("db"),
                layer_rank: 2,
                effect_bits: EFFECT_DB,
                lock_ranks: vec![2],
            },
            TypedNodeStalk {
                id: id("helper"),
                layer_rank: 1,
                effect_bits: 0,
                lock_ranks: vec![2],
            },
            TypedNodeStalk {
                id: id("rev"),
                layer_rank: 0,
                effect_bits: 0,
                lock_ranks: vec![1],
            },
        ],
        edges: vec![
            TypedCallEdge {
                edge_id: id("e1"),
                from: id("api"),
                to: id("db"),
                allowed_effect_mask: 0,
                requires_monotone_layer: true,
            },
            TypedCallEdge {
                edge_id: id("e2"),
                from: id("db"),
                to: id("helper"),
                allowed_effect_mask: EFFECT_DB,
                requires_monotone_layer: true,
            },
            TypedCallEdge {
                edge_id: id("e3"),
                from: id("helper"),
                to: id("rev"),
                allowed_effect_mask: 0,
                requires_monotone_layer: false,
            },
        ],
    };
    let rep = analyze_typed_effect_sheaf(&input).unwrap();
    assert!(rep
        .violations
        .iter()
        .any(|v| v.kind == TypedSheafViolationKind::EffectLeak));
    assert!(rep
        .violations
        .iter()
        .any(|v| v.kind == TypedSheafViolationKind::LayerInversion));
    assert!(rep
        .violations
        .iter()
        .any(|v| v.kind == TypedSheafViolationKind::LockOrderInversion));
    assert_eq!(rep.lock_order_cycles.len(), 1);
    assert!(!rep.obstructions.is_empty());
}
