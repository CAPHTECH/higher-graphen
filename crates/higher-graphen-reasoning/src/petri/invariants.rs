//! Exact integer and rational P-invariant (`y^T C = 0`) and T-invariant (`C x = 0`)
//! verification and nullspace basis computation using checked `i128` arithmetic.

use super::model::{malformed, Marking, PetriNet};
use higher_graphen_core::{Id, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Exact reduced rational number backed by `i128` with strictly positive denominator.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Rational {
    /// Signed numerator reduced by `gcd(|num|, den)`.
    pub num: i128,
    /// Strictly positive denominator (`>= 1`).
    pub den: i128,
}

impl Rational {
    /// Zero rational value (`0/1`).
    pub const ZERO: Self = Self { num: 0, den: 1 };

    /// Unit rational value (`1/1`).
    pub const ONE: Self = Self { num: 1, den: 1 };

    /// Constructs a reduced rational number, rejecting zero denominators and overflow.
    pub fn new(num: i128, den: i128) -> Result<Self> {
        if den == 0 {
            return Err(malformed("rational.den", "denominator must not be zero"));
        }
        if num == 0 {
            return Ok(Self::ZERO);
        }
        let abs_num = num.unsigned_abs();
        let abs_den = den.unsigned_abs();
        let divisor = gcd_u128(abs_num, abs_den);
        let reduced_num = i128::try_from(abs_num / divisor)
            .map_err(|_| malformed("rational.num", "reduced numerator overflowed i128"))?;
        let reduced_den = i128::try_from(abs_den / divisor)
            .map_err(|_| malformed("rational.den", "reduced denominator overflowed i128"))?;
        let signed_num = if (num < 0) ^ (den < 0) {
            reduced_num
                .checked_neg()
                .ok_or_else(|| malformed("rational.num", "negation overflowed i128"))?
        } else {
            reduced_num
        };
        Ok(Self {
            num: signed_num,
            den: reduced_den,
        })
    }

    /// Creates a rational number from an integer.
    #[must_use]
    pub const fn from_int(value: i128) -> Self {
        Self { num: value, den: 1 }
    }

    /// Returns true when this rational number equals zero.
    #[must_use]
    pub const fn is_zero(self) -> bool {
        self.num == 0
    }

    /// Checked rational subtraction.
    pub fn checked_sub(self, other: Self) -> Result<Self> {
        let lhs = self
            .num
            .checked_mul(other.den)
            .ok_or_else(|| malformed("rational", "multiplication overflowed i128"))?;
        let rhs = other
            .num
            .checked_mul(self.den)
            .ok_or_else(|| malformed("rational", "multiplication overflowed i128"))?;
        let num = lhs
            .checked_sub(rhs)
            .ok_or_else(|| malformed("rational", "subtraction overflowed i128"))?;
        let den = self
            .den
            .checked_mul(other.den)
            .ok_or_else(|| malformed("rational", "denominator overflowed i128"))?;
        Self::new(num, den)
    }

    /// Checked rational multiplication.
    pub fn checked_mul(self, other: Self) -> Result<Self> {
        let num = self
            .num
            .checked_mul(other.num)
            .ok_or_else(|| malformed("rational", "multiplication overflowed i128"))?;
        let den = self
            .den
            .checked_mul(other.den)
            .ok_or_else(|| malformed("rational", "denominator overflowed i128"))?;
        Self::new(num, den)
    }

    /// Checked rational division.
    pub fn checked_div(self, other: Self) -> Result<Self> {
        if other.is_zero() {
            return Err(malformed("rational", "division by zero"));
        }
        let num = self
            .num
            .checked_mul(other.den)
            .ok_or_else(|| malformed("rational", "multiplication overflowed i128"))?;
        let den = self
            .den
            .checked_mul(other.num)
            .ok_or_else(|| malformed("rational", "denominator overflowed i128"))?;
        Self::new(num, den)
    }

    /// Validates that this rational is reduced and has a positive denominator.
    pub fn validate(self) -> Result<Self> {
        Self::new(self.num, self.den)
    }
}

/// Weighted place invariant candidate (`y^T C = 0`).
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PInvariant {
    /// Primitive integer weight vector `y` keyed deterministically by place id.
    pub weights: BTreeMap<Id, i128>,
    /// True when all weights are non-negative and at least one is strictly positive.
    pub semi_positive: bool,
}

/// Weighted transition invariant candidate (`C x = 0`).
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TInvariant {
    /// Primitive integer weight vector `x` keyed deterministically by transition id.
    pub weights: BTreeMap<Id, i128>,
    /// True when all weights are non-negative and at least one is strictly positive.
    pub semi_positive: bool,
}

/// Verification report for a P-invariant or T-invariant vector.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct InvariantVerificationReport {
    /// True when every residual equals zero and the vector is non-trivial.
    pub holds: bool,
    /// True when all weights are non-negative and at least one is strictly positive.
    pub semi_positive: bool,
    /// Primitive GCD-normalized integer weights.
    pub normalized_weights: BTreeMap<Id, i128>,
    /// Exact residuals (`y^T C` keyed by transition id, or `C x` keyed by place id).
    pub residuals: BTreeMap<Id, i128>,
    /// Sorted identifiers where the residual is non-zero.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub violating_ids: Vec<Id>,
    /// Initial weighted token sum `y^T M_0` for P-invariants (`None` for T-invariants).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initial_weight: Option<i128>,
}

/// Result of checking conservation `y^T M == y^T M_0` at a concrete marking.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ConservationCheck {
    /// True when `y^T M == y^T M_0`.
    pub conserved: bool,
    /// Initial weighted token count `y^T M_0`.
    pub initial_weight: i128,
    /// Weighted token count `y^T M` at the checked marking.
    pub marking_weight: i128,
}

/// Result of verifying that a firing trace reproduces the initial marking (`C x = 0`).
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TInvariantReproductionReport {
    /// True when `final_marking == initial_marking` and `C x = 0`.
    pub reproduces_initial: bool,
    /// Parikh firing count vector `x` derived from the trace.
    pub parikh_vector: BTreeMap<Id, i128>,
    /// Underlying exact T-invariant verification report.
    pub verification: InvariantVerificationReport,
}

/// Normalizes an integer weight map by dividing by the GCD and fixing sign orientation.
pub fn normalize_int_vector(values: &BTreeMap<Id, i128>) -> Result<BTreeMap<Id, i128>> {
    let mut divisor = 0_u128;
    for &value in values.values() {
        divisor = gcd_u128(divisor, value.unsigned_abs());
    }
    if divisor == 0 {
        return Ok(values.clone());
    }
    let divisor_i128 =
        i128::try_from(divisor).map_err(|_| malformed("weights", "gcd divisor overflowed i128"))?;
    let flip = should_flip_sign(values);
    let mut out = BTreeMap::new();
    for (id, &value) in values {
        let reduced = value / divisor_i128;
        let oriented = if flip {
            reduced
                .checked_neg()
                .ok_or_else(|| malformed("weights", "sign flip overflowed i128"))?
        } else {
            reduced
        };
        out.insert(id.clone(), oriented);
    }
    Ok(out)
}

/// Verifies an integer P-invariant candidate `y^T C = 0` with checked `i128` arithmetic.
pub fn verify_p_invariant(
    net: &PetriNet,
    weights: &BTreeMap<Id, i128>,
) -> Result<InvariantVerificationReport> {
    net.validate()?;
    let places = net.place_ids();
    let transitions = net.transition_ids();
    let full_weights = canonicalize_int_weights("p_invariant", weights, &places)?;
    let normalized = normalize_int_vector(&full_weights)?;
    let non_zero = full_weights.values().any(|&v| v != 0);
    let semi_positive = is_semi_positive(&normalized);
    let residuals = compute_p_residuals(net, &full_weights, &places, &transitions)?;
    let violating_ids = collect_violations(&residuals);
    let initial_weight = dot_marking(net, &full_weights, &net.initial_marking()?)?;
    Ok(InvariantVerificationReport {
        holds: non_zero && violating_ids.is_empty(),
        semi_positive,
        normalized_weights: normalized,
        residuals,
        violating_ids,
        initial_weight: Some(initial_weight),
    })
}

/// Verifies an exact rational P-invariant candidate by clearing denominators without floats.
pub fn verify_p_invariant_rational(
    net: &PetriNet,
    weights: &BTreeMap<Id, Rational>,
) -> Result<InvariantVerificationReport> {
    let places = net.place_ids();
    let int_weights = rationals_to_ints("p_invariant", weights, &places)?;
    verify_p_invariant(net, &int_weights)
}

/// Verifies an integer T-invariant candidate `C x = 0` with checked `i128` arithmetic.
pub fn verify_t_invariant(
    net: &PetriNet,
    weights: &BTreeMap<Id, i128>,
) -> Result<InvariantVerificationReport> {
    net.validate()?;
    let places = net.place_ids();
    let transitions = net.transition_ids();
    let full_weights = canonicalize_int_weights("t_invariant", weights, &transitions)?;
    let normalized = normalize_int_vector(&full_weights)?;
    let non_zero = full_weights.values().any(|&v| v != 0);
    let semi_positive = is_semi_positive(&normalized);
    let residuals = compute_t_residuals(net, &full_weights, &places, &transitions)?;
    let violating_ids = collect_violations(&residuals);
    Ok(InvariantVerificationReport {
        holds: non_zero && violating_ids.is_empty(),
        semi_positive,
        normalized_weights: normalized,
        residuals,
        violating_ids,
        initial_weight: None,
    })
}

/// Verifies an exact rational T-invariant candidate by clearing denominators without floats.
pub fn verify_t_invariant_rational(
    net: &PetriNet,
    weights: &BTreeMap<Id, Rational>,
) -> Result<InvariantVerificationReport> {
    let transitions = net.transition_ids();
    let int_weights = rationals_to_ints("t_invariant", weights, &transitions)?;
    verify_t_invariant(net, &int_weights)
}

/// Checks whether the weighted token sum `y^T M` matches `y^T M_0`.
pub fn check_marking_conservation(
    net: &PetriNet,
    weights: &BTreeMap<Id, i128>,
    marking: &Marking,
) -> Result<ConservationCheck> {
    net.validate()?;
    let places = net.place_ids();
    let full_weights = canonicalize_int_weights("p_invariant", weights, &places)?;
    let initial_weight = dot_marking(net, &full_weights, &net.initial_marking()?)?;
    let marking_weight = dot_marking(net, &full_weights, marking)?;
    Ok(ConservationCheck {
        conserved: initial_weight == marking_weight,
        initial_weight,
        marking_weight,
    })
}

/// Replays a trace from `M_0` and verifies that it reproduces `M_0` and satisfies `C x = 0`.
pub fn verify_t_invariant_reproduction(
    net: &PetriNet,
    trace: &[Id],
) -> Result<TInvariantReproductionReport> {
    let replay = net.replay_from_initial(trace)?;
    let parikh: BTreeMap<Id, i128> = net
        .parikh_vector(trace)?
        .into_iter()
        .map(|(id, count)| (id, i128::from(count)))
        .collect();
    let verification = verify_t_invariant(net, &parikh)?;
    let reproduces_initial = replay.final_marking == replay.initial_marking && verification.holds;
    Ok(TInvariantReproductionReport {
        reproduces_initial,
        parikh_vector: parikh,
        verification,
    })
}

/// Computes an exact primitive integer basis for `ker(C^T)` (P-invariants).
pub fn compute_p_invariant_basis(net: &PetriNet) -> Result<Vec<PInvariant>> {
    let matrix = net.incidence_matrix()?;
    let places = net.place_ids();
    let transposed = transpose_i128(&matrix, places.len(), net.transition_ids().len());
    let basis_vectors = rational_nullspace(&transposed, places.len())?;
    let mut invariants = Vec::with_capacity(basis_vectors.len());
    for vec in basis_vectors {
        let weights = slice_to_int_map(&places, &vec)?;
        let normalized = normalize_int_vector(&weights)?;
        let semi_positive = is_semi_positive(&normalized);
        invariants.push(PInvariant {
            weights: normalized,
            semi_positive,
        });
    }
    Ok(invariants)
}

/// Computes an exact primitive integer basis for `ker(C)` (T-invariants).
pub fn compute_t_invariant_basis(net: &PetriNet) -> Result<Vec<TInvariant>> {
    let matrix = net.incidence_matrix()?;
    let transitions = net.transition_ids();
    let basis_vectors = rational_nullspace(&matrix, transitions.len())?;
    let mut invariants = Vec::with_capacity(basis_vectors.len());
    for vec in basis_vectors {
        let weights = slice_to_int_map(&transitions, &vec)?;
        let normalized = normalize_int_vector(&weights)?;
        let semi_positive = is_semi_positive(&normalized);
        invariants.push(TInvariant {
            weights: normalized,
            semi_positive,
        });
    }
    Ok(invariants)
}

fn gcd_u128(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        let rem = a % b;
        a = b;
        b = rem;
    }
    a
}

fn lcm_u128(a: u128, b: u128) -> Result<u128> {
    if a == 0 || b == 0 {
        return Ok(0);
    }
    let divisor = gcd_u128(a, b);
    (a / divisor)
        .checked_mul(b)
        .ok_or_else(|| malformed("rational", "lcm overflowed u128"))
}

fn should_flip_sign(values: &BTreeMap<Id, i128>) -> bool {
    let first_non_zero = values.values().copied().find(|&v| v != 0);
    matches!(first_non_zero, Some(v) if v < 0)
}

fn is_semi_positive(values: &BTreeMap<Id, i128>) -> bool {
    let mut has_positive = false;
    for &value in values.values() {
        if value < 0 {
            return false;
        }
        if value > 0 {
            has_positive = true;
        }
    }
    has_positive
}

fn canonicalize_int_weights(
    field: &str,
    weights: &BTreeMap<Id, i128>,
    expected_ids: &[Id],
) -> Result<BTreeMap<Id, i128>> {
    let allowed: BTreeSet<&Id> = expected_ids.iter().collect();
    for key in weights.keys() {
        if !allowed.contains(key) {
            return Err(malformed(field, format!("unknown identifier {key}")));
        }
    }
    let canonical = expected_ids
        .iter()
        .map(|id| (id.clone(), weights.get(id).copied().unwrap_or(0)))
        .collect();
    Ok(canonical)
}

fn rationals_to_ints(
    field: &str,
    weights: &BTreeMap<Id, Rational>,
    expected_ids: &[Id],
) -> Result<BTreeMap<Id, i128>> {
    let allowed: BTreeSet<&Id> = expected_ids.iter().collect();
    let mut common_den = 1_u128;
    for (key, &value) in weights {
        if !allowed.contains(key) {
            return Err(malformed(field, format!("unknown identifier {key}")));
        }
        let validated = value.validate()?;
        common_den = lcm_u128(common_den, validated.den.unsigned_abs())?;
    }
    let common_den_i128 = i128::try_from(common_den)
        .map_err(|_| malformed(field, "common denominator overflowed i128"))?;
    let mut scaled = BTreeMap::new();
    for id in expected_ids {
        let entry = weights
            .get(id)
            .copied()
            .unwrap_or(Rational::ZERO)
            .validate()?;
        let factor = common_den_i128 / entry.den;
        let integer = entry
            .num
            .checked_mul(factor)
            .ok_or_else(|| malformed(field, "scaled rational overflowed i128"))?;
        scaled.insert(id.clone(), integer);
    }
    normalize_int_vector(&scaled)
}

fn compute_p_residuals(
    net: &PetriNet,
    weights: &BTreeMap<Id, i128>,
    places: &[Id],
    transitions: &[Id],
) -> Result<BTreeMap<Id, i128>> {
    let mut residuals = BTreeMap::new();
    for transition_id in transitions {
        let mut sum = 0_i128;
        for place_id in places {
            let y = weights.get(place_id).copied().unwrap_or(0);
            let c = net.incidence_entry(place_id, transition_id);
            sum = checked_mac(sum, y, c, "p_invariant")?;
        }
        residuals.insert(transition_id.clone(), sum);
    }
    Ok(residuals)
}

fn compute_t_residuals(
    net: &PetriNet,
    weights: &BTreeMap<Id, i128>,
    places: &[Id],
    transitions: &[Id],
) -> Result<BTreeMap<Id, i128>> {
    let mut residuals = BTreeMap::new();
    for place_id in places {
        let mut sum = 0_i128;
        for transition_id in transitions {
            let x = weights.get(transition_id).copied().unwrap_or(0);
            let c = net.incidence_entry(place_id, transition_id);
            sum = checked_mac(sum, c, x, "t_invariant")?;
        }
        residuals.insert(place_id.clone(), sum);
    }
    Ok(residuals)
}

fn checked_mac(acc: i128, a: i128, b: i128, field: &str) -> Result<i128> {
    let prod = a
        .checked_mul(b)
        .ok_or_else(|| malformed(field, "product overflowed i128"))?;
    acc.checked_add(prod)
        .ok_or_else(|| malformed(field, "sum overflowed i128"))
}

fn dot_marking(net: &PetriNet, weights: &BTreeMap<Id, i128>, marking: &Marking) -> Result<i128> {
    let mut sum = 0_i128;
    for place_id in net.place_ids() {
        let y = weights.get(&place_id).copied().unwrap_or(0);
        let tokens = i128::from(marking.tokens_at(&place_id));
        sum = checked_mac(sum, y, tokens, "conservation")?;
    }
    Ok(sum)
}

fn collect_violations(residuals: &BTreeMap<Id, i128>) -> Vec<Id> {
    residuals
        .iter()
        .filter_map(|(id, &value)| (value != 0).then_some(id.clone()))
        .collect()
}

fn transpose_i128(matrix: &[Vec<i128>], rows: usize, cols: usize) -> Vec<Vec<i128>> {
    let mut transposed = vec![vec![0_i128; rows]; cols];
    for (r, row) in matrix.iter().enumerate() {
        for (c, &value) in row.iter().enumerate() {
            transposed[c][r] = value;
        }
    }
    transposed
}

fn slice_to_int_map(ids: &[Id], values: &[Rational]) -> Result<BTreeMap<Id, i128>> {
    let map: BTreeMap<Id, Rational> = ids.iter().cloned().zip(values.iter().copied()).collect();
    rationals_to_ints("nullspace", &map, ids)
}

fn rational_nullspace(matrix: &[Vec<i128>], cols: usize) -> Result<Vec<Vec<Rational>>> {
    if cols == 0 {
        return Ok(Vec::new());
    }
    let mut rref: Vec<Vec<Rational>> = matrix
        .iter()
        .map(|row| row.iter().map(|&v| Rational::from_int(v)).collect())
        .collect();
    let pivot_cols = reduce_to_rref(&mut rref, cols)?;
    let pivot_set: BTreeSet<usize> = pivot_cols.iter().copied().collect();
    let mut basis = Vec::new();
    for free_col in 0..cols {
        if pivot_set.contains(&free_col) {
            continue;
        }
        let mut vec = vec![Rational::ZERO; cols];
        vec[free_col] = Rational::ONE;
        for (row_idx, &pivot_col) in pivot_cols.iter().enumerate() {
            let entry = rref[row_idx][free_col];
            vec[pivot_col] = Rational::ZERO.checked_sub(entry)?;
        }
        basis.push(vec);
    }
    Ok(basis)
}

fn reduce_to_rref(rows: &mut [Vec<Rational>], cols: usize) -> Result<Vec<usize>> {
    let mut pivot_row = 0_usize;
    let mut pivot_cols = Vec::new();
    for col in 0..cols {
        if pivot_row >= rows.len() {
            break;
        }
        let Some(found) = find_pivot_row(rows, pivot_row, col) else {
            continue;
        };
        rows.swap(pivot_row, found);
        normalize_pivot_row(&mut rows[pivot_row], col)?;
        eliminate_column(rows, pivot_row, col)?;
        pivot_cols.push(col);
        pivot_row += 1;
    }
    Ok(pivot_cols)
}

fn find_pivot_row(rows: &[Vec<Rational>], start_row: usize, col: usize) -> Option<usize> {
    (start_row..rows.len()).find(|&idx| !rows[idx][col].is_zero())
}

fn normalize_pivot_row(row: &mut [Rational], pivot_col: usize) -> Result<()> {
    let pivot = row[pivot_col];
    for entry in row.iter_mut() {
        *entry = entry.checked_div(pivot)?;
    }
    Ok(())
}

fn eliminate_column(rows: &mut [Vec<Rational>], pivot_row: usize, col: usize) -> Result<()> {
    let pivot_snapshot = rows[pivot_row].clone();
    for (idx, row) in rows.iter_mut().enumerate() {
        if idx == pivot_row {
            continue;
        }
        let factor = row[col];
        if factor.is_zero() {
            continue;
        }
        for (cell, &piv) in row.iter_mut().zip(pivot_snapshot.iter()) {
            let delta = factor.checked_mul(piv)?;
            *cell = cell.checked_sub(delta)?;
        }
    }
    Ok(())
}
