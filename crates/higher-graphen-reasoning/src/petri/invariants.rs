//! Exact integer and rational P-invariant (`y^T C = 0`) and T-invariant (`C x = 0`)
//! verification and saturated `Z`-kernel basis computation using checked `i128` arithmetic.

use super::invariants_hnf::integer_kernel_basis;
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
///
/// `semi_positive`, `residuals`, and `initial_weight` consistently reflect the
/// submitted orientation (`original_weights`). `normalized_weights` holds the
/// GCD-reduced canonical vector oriented so its first non-zero entry is positive,
/// satisfying `original_weights = scale_factor * normalized_weights`.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct InvariantVerificationReport {
    /// True when every residual equals zero and the vector is non-trivial.
    pub holds: bool,
    /// True when all submitted weights are non-negative and at least one is positive.
    pub semi_positive: bool,
    /// Canonicalized submitted integer weights (after denominator clearing for rationals).
    pub original_weights: BTreeMap<Id, i128>,
    /// Primitive GCD-normalized integer weights with positive leading non-zero entry.
    pub normalized_weights: BTreeMap<Id, i128>,
    /// Signed scale factor relating `original_weights` to `normalized_weights`.
    pub scale_factor: i128,
    /// Exact residuals for `original_weights` (`y^T C` or `C x`).
    pub residuals: BTreeMap<Id, i128>,
    /// Sorted identifiers where the residual is non-zero.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub violating_ids: Vec<Id>,
    /// Initial weighted token sum `y^T M_0` for `original_weights` (`None` for T-invariants).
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

/// Normalizes an integer weight map by dividing by the GCD and orienting its first non-zero entry positive.
pub fn normalize_int_vector(values: &BTreeMap<Id, i128>) -> Result<BTreeMap<Id, i128>> {
    let (normalized, _) = normalize_with_scale(values)?;
    Ok(normalized)
}

/// Verifies an integer P-invariant candidate `y^T C = 0` with checked `i128` arithmetic.
pub fn verify_p_invariant(
    net: &PetriNet,
    weights: &BTreeMap<Id, i128>,
) -> Result<InvariantVerificationReport> {
    net.validate()?;
    let places = net.place_ids();
    let transitions = net.transition_ids();
    let original_weights = canonicalize_int_weights("p_invariant", weights, &places)?;
    let (normalized_weights, scale_factor) = normalize_with_scale(&original_weights)?;
    let non_zero = original_weights.values().any(|&v| v != 0);
    let semi_positive = is_semi_positive(&original_weights);
    let residuals = compute_p_residuals(net, &original_weights, &places, &transitions)?;
    let violating_ids = collect_violations(&residuals);
    let initial_weight = dot_marking(net, &original_weights, &net.initial_marking()?)?;
    Ok(InvariantVerificationReport {
        holds: non_zero && violating_ids.is_empty(),
        semi_positive,
        original_weights,
        normalized_weights,
        scale_factor,
        residuals,
        violating_ids,
        initial_weight: Some(initial_weight),
    })
}

/// Verifies an exact rational P-invariant candidate by clearing denominators without sign flips or floats.
pub fn verify_p_invariant_rational(
    net: &PetriNet,
    weights: &BTreeMap<Id, Rational>,
) -> Result<InvariantVerificationReport> {
    let places = net.place_ids();
    let int_weights = rationals_to_ints_oriented("p_invariant", weights, &places)?;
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
    let original_weights = canonicalize_int_weights("t_invariant", weights, &transitions)?;
    let (normalized_weights, scale_factor) = normalize_with_scale(&original_weights)?;
    let non_zero = original_weights.values().any(|&v| v != 0);
    let semi_positive = is_semi_positive(&original_weights);
    let residuals = compute_t_residuals(net, &original_weights, &places, &transitions)?;
    let violating_ids = collect_violations(&residuals);
    Ok(InvariantVerificationReport {
        holds: non_zero && violating_ids.is_empty(),
        semi_positive,
        original_weights,
        normalized_weights,
        scale_factor,
        residuals,
        violating_ids,
        initial_weight: None,
    })
}

/// Verifies an exact rational T-invariant candidate by clearing denominators without sign flips or floats.
pub fn verify_t_invariant_rational(
    net: &PetriNet,
    weights: &BTreeMap<Id, Rational>,
) -> Result<InvariantVerificationReport> {
    let transitions = net.transition_ids();
    let int_weights = rationals_to_ints_oriented("t_invariant", weights, &transitions)?;
    verify_t_invariant(net, &int_weights)
}

/// Checks whether the weighted token sum `y^T M` matches `y^T M_0` for a validated marking.
pub fn check_marking_conservation(
    net: &PetriNet,
    weights: &BTreeMap<Id, i128>,
    marking: &Marking,
) -> Result<ConservationCheck> {
    net.validate()?;
    net.validate_marking("marking", marking)?;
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

/// Computes an exact saturated `Z`-basis for `ker_Z(C^T)` (integer P-invariants)
/// using unimodular column Hermite Normal Form.
pub fn compute_p_invariant_basis(net: &PetriNet) -> Result<Vec<PInvariant>> {
    let matrix = net.incidence_matrix()?;
    let places = net.place_ids();
    let transposed = transpose_i128(&matrix, places.len(), net.transition_ids().len());
    let basis_vectors = integer_kernel_basis(&transposed, places.len())?;
    let mut invariants = Vec::with_capacity(basis_vectors.len());
    for vec in basis_vectors {
        let weights = zip_ids(&places, &vec);
        let semi_positive = is_semi_positive(&weights);
        invariants.push(PInvariant {
            weights,
            semi_positive,
        });
    }
    Ok(invariants)
}

/// Computes an exact saturated `Z`-basis for `ker_Z(C)` (integer T-invariants)
/// using unimodular column Hermite Normal Form.
pub fn compute_t_invariant_basis(net: &PetriNet) -> Result<Vec<TInvariant>> {
    let matrix = net.incidence_matrix()?;
    let transitions = net.transition_ids();
    let basis_vectors = integer_kernel_basis(&matrix, transitions.len())?;
    let mut invariants = Vec::with_capacity(basis_vectors.len());
    for vec in basis_vectors {
        let weights = zip_ids(&transitions, &vec);
        let semi_positive = is_semi_positive(&weights);
        invariants.push(TInvariant {
            weights,
            semi_positive,
        });
    }
    Ok(invariants)
}

fn normalize_with_scale(values: &BTreeMap<Id, i128>) -> Result<(BTreeMap<Id, i128>, i128)> {
    let mut divisor = 0_u128;
    for &value in values.values() {
        divisor = gcd_u128(divisor, value.unsigned_abs());
    }
    if divisor == 0 {
        return Ok((values.clone(), 0));
    }
    let divisor_i128 =
        i128::try_from(divisor).map_err(|_| malformed("weights", "gcd divisor overflowed i128"))?;
    let flip = should_flip_sign(values);
    let scale = if flip {
        divisor_i128
            .checked_neg()
            .ok_or_else(|| malformed("weights", "scale negation overflowed i128"))?
    } else {
        divisor_i128
    };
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
    Ok((out, scale))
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
    matches!(values.values().copied().find(|&v| v != 0), Some(v) if v < 0)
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
    Ok(expected_ids
        .iter()
        .map(|id| (id.clone(), weights.get(id).copied().unwrap_or(0)))
        .collect())
}

fn rationals_to_ints_oriented(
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
    let mut gcd = 0_u128;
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
        gcd = gcd_u128(gcd, integer.unsigned_abs());
        scaled.insert(id.clone(), integer);
    }
    if gcd == 0 {
        return Ok(scaled);
    }
    let gcd_i128 =
        i128::try_from(gcd).map_err(|_| malformed(field, "gcd divisor overflowed i128"))?;
    Ok(scaled.into_iter().map(|(k, v)| (k, v / gcd_i128)).collect())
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

fn zip_ids(ids: &[Id], values: &[i128]) -> BTreeMap<Id, i128> {
    ids.iter().cloned().zip(values.iter().copied()).collect()
}
