//! Default exact `i64` interval CSP propagator using deterministic AC-3.

use super::spec::{
    constraint_error, make_constraint_obstruction, BoundKind, IntervalConstraint, IntervalDomain,
    IntervalProblem, IntervalReport, IntervalSolver, OrderOp,
};
use higher_graphen_core::{Id, Result};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Exact integer interval CSP propagator backed by deterministic AC-3.
#[derive(Clone, Copy, Debug, Default)]
pub struct DefaultIntervalSolver;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum DirOp {
    Lt,
    Gt,
    Le,
    Ge,
    Eq,
    Ne,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum EffBound {
    Unbounded,
    Finite(i64),
    Overflow,
}

fn default_space_id(space_id: &Option<Id>) -> Result<Id> {
    match space_id {
        Some(id) => Ok(id.clone()),
        None => Id::new("space/default"),
    }
}

fn dual_op(op: OrderOp) -> DirOp {
    match op {
        OrderOp::Lt => DirOp::Gt,
        OrderOp::Le => DirOp::Ge,
        OrderOp::Eq => DirOp::Eq,
        OrderOp::Ne => DirOp::Ne,
    }
}

fn forward_op(op: OrderOp) -> DirOp {
    match op {
        OrderOp::Lt => DirOp::Lt,
        OrderOp::Le => DirOp::Le,
        OrderOp::Eq => DirOp::Eq,
        OrderOp::Ne => DirOp::Ne,
    }
}

fn eff_lo(dom: &IntervalDomain) -> EffBound {
    match dom.lo {
        None => EffBound::Unbounded,
        Some((v, BoundKind::Closed)) => EffBound::Finite(v),
        Some((v, BoundKind::Open)) => match v.checked_add(1) {
            Some(next) => EffBound::Finite(next),
            None => EffBound::Overflow,
        },
    }
}

fn eff_hi(dom: &IntervalDomain) -> EffBound {
    match dom.hi {
        None => EffBound::Unbounded,
        Some((v, BoundKind::Closed)) => EffBound::Finite(v),
        Some((v, BoundKind::Open)) => match v.checked_sub(1) {
            Some(prev) => EffBound::Finite(prev),
            None => EffBound::Overflow,
        },
    }
}

fn is_empty_domain(dom: &IntervalDomain) -> bool {
    match (eff_lo(dom), eff_hi(dom)) {
        (EffBound::Overflow, _) | (_, EffBound::Overflow) => true,
        (EffBound::Finite(lo), EffBound::Finite(hi)) if lo > hi => true,
        _ => dom.is_empty(),
    }
}

fn mark_overflow_lo(dom: &mut IntervalDomain) {
    dom.lo = Some((i64::MAX, BoundKind::Open));
    if dom.hi.is_none() {
        dom.hi = Some((i64::MAX, BoundKind::Closed));
    }
}

fn mark_overflow_hi(dom: &mut IntervalDomain) {
    dom.hi = Some((i64::MIN, BoundKind::Open));
    if dom.lo.is_none() {
        dom.lo = Some((i64::MIN, BoundKind::Closed));
    }
}

fn mark_self_empty(dom: &mut IntervalDomain) {
    dom.lo = Some((1, BoundKind::Closed));
    dom.hi = Some((0, BoundKind::Closed));
}

/// Trims leading/trailing excluded values from `dom.lo`/`dom.hi` and prunes out-of-range exclusions.
fn normalize_bounds(dom: &mut IntervalDomain) -> bool {
    let mut changed = trim_finite_lo(dom);
    changed |= trim_finite_hi(dom);
    changed |= trim_unbounded_endpoints(dom);
    prune_outside_exclusions(dom);
    changed
}

fn trim_finite_lo(dom: &mut IntervalDomain) -> bool {
    let mut changed = false;
    while let EffBound::Finite(cur) = eff_lo(dom) {
        if !dom.excluded.remove(&cur) {
            break;
        }
        changed = true;
        match cur.checked_add(1) {
            Some(next) => dom.lo = Some((next, BoundKind::Closed)),
            None => {
                mark_overflow_lo(dom);
                return true;
            }
        }
    }
    changed
}

fn trim_finite_hi(dom: &mut IntervalDomain) -> bool {
    let mut changed = false;
    while let EffBound::Finite(cur) = eff_hi(dom) {
        if !dom.excluded.remove(&cur) {
            break;
        }
        changed = true;
        match cur.checked_sub(1) {
            Some(prev) => dom.hi = Some((prev, BoundKind::Closed)),
            None => {
                mark_overflow_hi(dom);
                return true;
            }
        }
    }
    changed
}

fn trim_unbounded_endpoints(dom: &mut IntervalDomain) -> bool {
    let mut changed = false;
    if dom.lo.is_none() && dom.excluded.contains(&i64::MIN) {
        let mut cur = i64::MIN;
        while dom.excluded.remove(&cur) {
            changed = true;
            match cur.checked_add(1) {
                Some(next) => cur = next,
                None => {
                    mark_overflow_lo(dom);
                    return true;
                }
            }
        }
        dom.lo = Some((cur, BoundKind::Closed));
    }
    if dom.hi.is_none() && dom.excluded.contains(&i64::MAX) {
        let mut cur = i64::MAX;
        while dom.excluded.remove(&cur) {
            changed = true;
            match cur.checked_sub(1) {
                Some(prev) => cur = prev,
                None => {
                    mark_overflow_hi(dom);
                    return true;
                }
            }
        }
        dom.hi = Some((cur, BoundKind::Closed));
    }
    changed
}

fn prune_outside_exclusions(dom: &mut IntervalDomain) {
    let lo = match eff_lo(dom) {
        EffBound::Unbounded => i64::MIN,
        EffBound::Finite(v) => v,
        EffBound::Overflow => return,
    };
    let hi = match eff_hi(dom) {
        EffBound::Unbounded => i64::MAX,
        EffBound::Finite(v) => v,
        EffBound::Overflow => return,
    };
    dom.excluded.retain(|&v| v >= lo && v <= hi);
}

fn tighten_lo(dom: &mut IntervalDomain, new_lo: i64) -> (bool, bool) {
    let mut changed = match eff_lo(dom) {
        EffBound::Unbounded => true,
        EffBound::Finite(cur) => new_lo > cur,
        EffBound::Overflow => return (false, true),
    };
    if changed {
        dom.lo = Some((new_lo, BoundKind::Closed));
    }
    changed |= normalize_bounds(dom);
    (changed, is_empty_domain(dom))
}

fn tighten_hi(dom: &mut IntervalDomain, new_hi: i64) -> (bool, bool) {
    let mut changed = match eff_hi(dom) {
        EffBound::Unbounded => true,
        EffBound::Finite(cur) => new_hi < cur,
        EffBound::Overflow => return (false, true),
    };
    if changed {
        dom.hi = Some((new_hi, BoundKind::Closed));
    }
    changed |= normalize_bounds(dom);
    (changed, is_empty_domain(dom))
}

fn tighten_lt(target: &mut IntervalDomain, other: &IntervalDomain) -> (bool, bool) {
    match eff_hi(other) {
        EffBound::Unbounded => tighten_hi(target, i64::MAX - 1),
        EffBound::Overflow => (false, true),
        EffBound::Finite(oh) => match oh.checked_sub(1) {
            Some(bound) => tighten_hi(target, bound),
            None => {
                mark_overflow_hi(target);
                (true, true)
            }
        },
    }
}

fn tighten_gt(target: &mut IntervalDomain, other: &IntervalDomain) -> (bool, bool) {
    match eff_lo(other) {
        EffBound::Unbounded => tighten_lo(target, i64::MIN + 1),
        EffBound::Overflow => (false, true),
        EffBound::Finite(ol) => match ol.checked_add(1) {
            Some(bound) => tighten_lo(target, bound),
            None => {
                mark_overflow_lo(target);
                (true, true)
            }
        },
    }
}

fn tighten_le(target: &mut IntervalDomain, other: &IntervalDomain) -> (bool, bool) {
    match eff_hi(other) {
        EffBound::Unbounded => (false, is_empty_domain(target)),
        EffBound::Overflow => (false, true),
        EffBound::Finite(oh) => tighten_hi(target, oh),
    }
}

fn tighten_ge(target: &mut IntervalDomain, other: &IntervalDomain) -> (bool, bool) {
    match eff_lo(other) {
        EffBound::Unbounded => (false, is_empty_domain(target)),
        EffBound::Overflow => (false, true),
        EffBound::Finite(ol) => tighten_lo(target, ol),
    }
}

fn tighten_eq(target: &mut IntervalDomain, other: &IntervalDomain) -> (bool, bool) {
    let (c1, e1) = tighten_ge(target, other);
    if e1 {
        return (c1, true);
    }
    let (c2, e2) = tighten_le(target, other);
    if e2 {
        return (c1 || c2, true);
    }
    let mut c3 = false;
    for &ex in &other.excluded {
        if target.contains(ex) {
            c3 |= target.excluded.insert(ex);
        }
    }
    c3 |= normalize_bounds(target);
    (c1 || c2 || c3, is_empty_domain(target))
}

fn tighten_ne_lo(target: &mut IntervalDomain, val: i64) -> (bool, bool) {
    if eff_lo(target) != EffBound::Finite(val) {
        return (false, is_empty_domain(target));
    }
    match val.checked_add(1) {
        Some(next) => tighten_lo(target, next),
        None => {
            mark_overflow_lo(target);
            (true, true)
        }
    }
}

fn tighten_ne_hi(target: &mut IntervalDomain, val: i64) -> (bool, bool) {
    if eff_hi(target) != EffBound::Finite(val) {
        return (false, is_empty_domain(target));
    }
    match val.checked_sub(1) {
        Some(prev) => tighten_hi(target, prev),
        None => {
            mark_overflow_hi(target);
            (true, true)
        }
    }
}

fn singleton_value(dom: &IntervalDomain) -> Option<i64> {
    let lo = match eff_lo(dom) {
        EffBound::Unbounded => i64::MIN,
        EffBound::Finite(v) => v,
        EffBound::Overflow => return None,
    };
    let hi = match eff_hi(dom) {
        EffBound::Unbounded => i64::MAX,
        EffBound::Finite(v) => v,
        EffBound::Overflow => return None,
    };
    if lo == hi {
        Some(lo)
    } else {
        None
    }
}

fn tighten_ne(target: &mut IntervalDomain, other: &IntervalDomain) -> (bool, bool) {
    let Some(ol) = singleton_value(other) else {
        return (false, is_empty_domain(target));
    };
    if eff_lo(target) == EffBound::Finite(ol) {
        return tighten_ne_lo(target, ol);
    }
    if eff_hi(target) == EffBound::Finite(ol) {
        return tighten_ne_hi(target, ol);
    }
    if target.contains(ol) {
        let mut changed = target.excluded.insert(ol);
        changed |= normalize_bounds(target);
        return (changed, is_empty_domain(target));
    }
    (false, is_empty_domain(target))
}

fn apply_dir_op(target: &mut IntervalDomain, other: &IntervalDomain, op: DirOp) -> (bool, bool) {
    match op {
        DirOp::Lt => tighten_lt(target, other),
        DirOp::Gt => tighten_gt(target, other),
        DirOp::Le => tighten_le(target, other),
        DirOp::Ge => tighten_ge(target, other),
        DirOp::Eq => tighten_eq(target, other),
        DirOp::Ne => tighten_ne(target, other),
    }
}

fn validate_problem(problem: &IntervalProblem) -> Result<()> {
    let mut seen_ids = BTreeSet::new();
    for c in &problem.constraints {
        if !seen_ids.insert(c.id.clone()) {
            return Err(constraint_error(
                "constraints",
                format!("duplicate constraint id `{}`", c.id),
            ));
        }
        if !problem.domains.contains_key(&c.lhs) {
            return Err(constraint_error(
                "constraints",
                format!("undeclared lhs variable `{}`", c.lhs),
            ));
        }
        if !problem.domains.contains_key(&c.rhs) {
            return Err(constraint_error(
                "constraints",
                format!("undeclared rhs variable `{}`", c.rhs),
            ));
        }
    }
    Ok(())
}

fn collect_empty_vars(domains: &BTreeMap<Id, IntervalDomain>) -> BTreeSet<Id> {
    let mut wiped = BTreeSet::new();
    for (var_id, dom) in domains {
        if is_empty_domain(dom) {
            wiped.insert(var_id.clone());
        }
    }
    wiped
}

fn apply_self_constraints(
    constraints: &[IntervalConstraint],
    domains: &mut BTreeMap<Id, IntervalDomain>,
) -> BTreeSet<Id> {
    // Route strict self-loops (`x < x`) through `detect_order_cycle_vars` so they emit
    // negative-cycle obstructions instead of fabricated AC-3 wipeouts.
    let mut wiped = BTreeSet::new();
    for c in constraints {
        if c.lhs == c.rhs && c.op == OrderOp::Ne {
            if let Some(dom) = domains.get_mut(&c.lhs) {
                mark_self_empty(dom);
                wiped.insert(c.lhs.clone());
            }
        }
    }
    wiped
}

fn build_adjacency(constraints: &[IntervalConstraint]) -> BTreeMap<Id, Vec<(usize, bool)>> {
    let mut adj: BTreeMap<Id, Vec<(usize, bool)>> = BTreeMap::new();
    for (ci, c) in constraints.iter().enumerate() {
        if c.lhs == c.rhs {
            continue;
        }
        adj.entry(c.lhs.clone()).or_default().push((ci, false));
        adj.entry(c.rhs.clone()).or_default().push((ci, true));
    }
    adj
}

fn enqueue_arc(
    arc: (usize, bool),
    queue: &mut VecDeque<(usize, bool)>,
    in_q: &mut BTreeSet<(usize, bool)>,
) {
    if in_q.insert(arc) {
        queue.push_back(arc);
    }
}

fn enqueue_neighbors(
    adj: &BTreeMap<Id, Vec<(usize, bool)>>,
    var_id: &Id,
    skip_ci: usize,
    queue: &mut VecDeque<(usize, bool)>,
    in_q: &mut BTreeSet<(usize, bool)>,
) {
    let Some(arcs) = adj.get(var_id) else {
        return;
    };
    for &arc in arcs {
        if arc.0 != skip_ci {
            enqueue_arc(arc, queue, in_q);
        }
    }
}

fn revise_arc(
    c: &IntervalConstraint,
    revise_lhs: bool,
    domains: &mut BTreeMap<Id, IntervalDomain>,
) -> Result<(Id, bool, bool)> {
    let (target_id, other_id, op) = if revise_lhs {
        (&c.lhs, &c.rhs, forward_op(c.op))
    } else {
        (&c.rhs, &c.lhs, dual_op(c.op))
    };
    let other = domains
        .get(other_id)
        .ok_or_else(|| constraint_error("constraints", "missing other variable domain"))?
        .clone();
    let target = domains
        .get_mut(target_id)
        .ok_or_else(|| constraint_error("constraints", "missing target variable domain"))?;
    let (changed, empty) = apply_dir_op(target, &other, op);
    Ok((target_id.clone(), changed, empty))
}

fn run_ac3(
    constraints: &[IntervalConstraint],
    domains: &mut BTreeMap<Id, IntervalDomain>,
) -> Result<BTreeSet<Id>> {
    let adj = build_adjacency(constraints);
    let mut queue = VecDeque::new();
    let mut in_q = BTreeSet::new();
    for (ci, c) in constraints.iter().enumerate() {
        if c.lhs != c.rhs {
            enqueue_arc((ci, true), &mut queue, &mut in_q);
            enqueue_arc((ci, false), &mut queue, &mut in_q);
        }
    }

    let mut wiped = BTreeSet::new();
    while let Some((ci, revise_lhs)) = queue.pop_front() {
        in_q.remove(&(ci, revise_lhs));
        let (target_id, changed, empty) = revise_arc(&constraints[ci], revise_lhs, domains)?;
        if empty {
            wiped.insert(target_id);
            break;
        }
        if changed {
            enqueue_neighbors(&adj, &target_id, ci, &mut queue, &mut in_q);
        }
    }
    Ok(wiped)
}

fn build_wipeout_report(
    space_id: &Option<Id>,
    domains: BTreeMap<Id, IntervalDomain>,
    wiped_out_vars: BTreeSet<Id>,
) -> Result<IntervalReport> {
    let sid = default_space_id(space_id)?;
    let mut obstructions = Vec::with_capacity(wiped_out_vars.len());
    for (idx, var_id) in wiped_out_vars.iter().enumerate() {
        let obs = make_constraint_obstruction(
            Id::new(format!("obs/interval/wipeout/{idx}"))?,
            &sid,
            format!("Interval domain wipeout for `{var_id}`"),
            format!("AC-3 propagation reduced `{var_id}` to an empty integer domain"),
        )?;
        obstructions.push(obs);
    }
    Ok(IntervalReport {
        consistent: false,
        domains,
        wiped_out_vars,
        obstructions,
    })
}

fn order_fragment_edges(
    constraints: &[IntervalConstraint],
    idx: &BTreeMap<Id, usize>,
) -> Vec<(usize, usize, i128)> {
    let mut edges = Vec::new();
    for c in constraints {
        let (Some(&u), Some(&v)) = (idx.get(&c.lhs), idx.get(&c.rhs)) else {
            continue;
        };
        match c.op {
            OrderOp::Lt => edges.push((v, u, -1)),
            OrderOp::Le => edges.push((v, u, 0)),
            OrderOp::Eq => {
                edges.push((v, u, 0));
                edges.push((u, v, 0));
            }
            OrderOp::Ne => {}
        }
    }
    edges
}

fn trace_order_cycle(n: usize, start: usize, pred: &[Option<usize>], vars: &[Id]) -> BTreeSet<Id> {
    let mut cur = start;
    for _ in 0..n {
        let Some(prev) = pred.get(cur).and_then(|p| *p) else {
            return BTreeSet::new();
        };
        cur = prev;
    }
    let entry = cur;
    let mut cycle = BTreeSet::new();
    for _ in 0..=n {
        if let Some(var_id) = vars.get(cur) {
            cycle.insert(var_id.clone());
        }
        let Some(prev) = pred.get(cur).and_then(|p| *p) else {
            break;
        };
        cur = prev;
        if cur == entry {
            break;
        }
    }
    cycle
}

/// Detects negative-weight cycles in the `Lt`/`Le`/`Eq` fragment in `O(V·E)` before AC-3.
fn detect_order_cycle_vars(
    domains: &BTreeMap<Id, IntervalDomain>,
    constraints: &[IntervalConstraint],
) -> BTreeSet<Id> {
    let vars: Vec<Id> = domains.keys().cloned().collect();
    let n = vars.len();
    let idx: BTreeMap<Id, usize> = vars
        .iter()
        .enumerate()
        .map(|(i, v)| (v.clone(), i))
        .collect();
    let edges = order_fragment_edges(constraints, &idx);
    let mut dist = vec![0i128; n];
    let mut pred: Vec<Option<usize>> = vec![None; n];
    for pass in 0..n {
        let mut updated = None;
        for &(from, to, weight) in &edges {
            if let Some(cand) = dist[from].checked_add(weight) {
                if cand < dist[to] {
                    dist[to] = cand;
                    pred[to] = Some(from);
                    updated = Some(to);
                }
            }
        }
        let Some(node) = updated else {
            return BTreeSet::new();
        };
        if pass == n - 1 {
            return trace_order_cycle(n, node, &pred, &vars);
        }
    }
    BTreeSet::new()
}

fn build_order_cycle_report(
    space_id: &Option<Id>,
    domains: BTreeMap<Id, IntervalDomain>,
    cycle_vars: &BTreeSet<Id>,
) -> Result<IntervalReport> {
    let sid = default_space_id(space_id)?;
    let members: Vec<&str> = cycle_vars.iter().map(Id::as_str).collect();
    let obs = make_constraint_obstruction(
        Id::new("obs/interval/order-cycle")?,
        &sid,
        "Inconsistent strict-order cycle in interval constraints",
        format!("Cycle involves variables: {}", members.join(", ")),
    )?;
    Ok(IntervalReport {
        consistent: false,
        domains,
        wiped_out_vars: BTreeSet::new(),
        obstructions: vec![obs],
    })
}

impl IntervalSolver for DefaultIntervalSolver {
    fn propagate(&self, problem: &IntervalProblem) -> Result<IntervalReport> {
        validate_problem(problem)?;
        let mut domains = problem.domains.clone();
        for dom in domains.values_mut() {
            normalize_bounds(dom);
        }
        let mut wiped = collect_empty_vars(&domains);
        wiped.extend(apply_self_constraints(&problem.constraints, &mut domains));
        if !wiped.is_empty() {
            return build_wipeout_report(&problem.space_id, domains, wiped);
        }

        let cycle_vars = detect_order_cycle_vars(&domains, &problem.constraints);
        if !cycle_vars.is_empty() {
            return build_order_cycle_report(&problem.space_id, domains, &cycle_vars);
        }

        let ac3_wiped = run_ac3(&problem.constraints, &mut domains)?;
        if !ac3_wiped.is_empty() {
            return build_wipeout_report(&problem.space_id, domains, ac3_wiped);
        }

        Ok(IntervalReport {
            consistent: true,
            domains,
            wiped_out_vars: BTreeSet::new(),
            obstructions: Vec::new(),
        })
    }
}
