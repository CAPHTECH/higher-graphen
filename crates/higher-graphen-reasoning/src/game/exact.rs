//! Exact pure-Rust arbitrary-precision integer, dyadic, and rational helpers.

use super::model::bad_field;
use higher_graphen_core::Result;
use std::cmp::Ordering;

const BASE: u64 = 1u64 << 32;

/// Arbitrary-precision unsigned integer in little-endian base-$2^{32}$ limbs.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct BigUint(pub(crate) Vec<u32>);

impl BigUint {
    pub(crate) fn zero() -> Self {
        Self(Vec::new())
    }

    pub(crate) fn one() -> Self {
        Self(vec![1])
    }

    pub(crate) fn from_u64(v: u64) -> Self {
        let mut out = Self(vec![v as u32, (v >> 32) as u32]);
        out.trim();
        out
    }

    pub(crate) fn is_zero(&self) -> bool {
        self.0.is_empty()
    }

    fn trim(&mut self) {
        while self.0.last() == Some(&0) {
            self.0.pop();
        }
    }

    pub(crate) fn bit_len(&self) -> usize {
        match self.0.last() {
            None => 0,
            Some(&top) => (self.0.len() - 1) * 32 + (32 - top.leading_zeros() as usize),
        }
    }

    pub(crate) fn cmp_mag(&self, rhs: &Self) -> Ordering {
        self.0.len().cmp(&rhs.0.len()).then_with(|| {
            self.0
                .iter()
                .rev()
                .zip(rhs.0.iter().rev())
                .find_map(|(a, b)| match a.cmp(b) {
                    Ordering::Equal => None,
                    ord => Some(ord),
                })
                .unwrap_or(Ordering::Equal)
        })
    }

    pub(crate) fn add_mag(&self, rhs: &Self) -> Self {
        let n = self.0.len().max(rhs.0.len());
        let mut out = Vec::with_capacity(n + 1);
        let mut carry = 0u64;
        for i in 0..n {
            let a = u64::from(*self.0.get(i).unwrap_or(&0));
            let b = u64::from(*rhs.0.get(i).unwrap_or(&0));
            let sum = a + b + carry;
            out.push(sum as u32);
            carry = sum >> 32;
        }
        if carry != 0 {
            out.push(carry as u32);
        }
        Self(out)
    }

    /// Computes `self - rhs` assuming `self >= rhs`.
    pub(crate) fn sub_mag(&self, rhs: &Self) -> Self {
        let mut out = Vec::with_capacity(self.0.len());
        let mut borrow = 0i64;
        for (i, &limb) in self.0.iter().enumerate() {
            let a = i64::from(limb);
            let b = i64::from(*rhs.0.get(i).unwrap_or(&0));
            let mut diff = a - b - borrow;
            if diff < 0 {
                diff += BASE as i64;
                borrow = 1;
            } else {
                borrow = 0;
            }
            out.push(diff as u32);
        }
        let mut res = Self(out);
        res.trim();
        res
    }

    pub(crate) fn mul_mag(&self, rhs: &Self) -> Self {
        if self.is_zero() || rhs.is_zero() {
            return Self::zero();
        }
        let mut out = vec![0u32; self.0.len() + rhs.0.len()];
        for (i, &a) in self.0.iter().enumerate() {
            mul_add_row(&mut out[i..], u64::from(a), &rhs.0);
        }
        let mut res = Self(out);
        res.trim();
        res
    }

    pub(crate) fn mul_u64(&self, k: u64) -> Self {
        if self.is_zero() || k == 0 {
            return Self::zero();
        }
        self.mul_mag(&Self::from_u64(k))
    }

    pub(crate) fn shl(&self, bits: usize) -> Self {
        if self.is_zero() || bits == 0 {
            return self.clone();
        }
        let (word_shift, bit_shift) = (bits / 32, bits % 32);
        let mut out = vec![0u32; word_shift];
        let mut carry = 0u64;
        for &limb in &self.0 {
            let shifted = (u64::from(limb) << bit_shift) | carry;
            out.push(shifted as u32);
            carry = shifted >> 32;
        }
        if carry != 0 {
            out.push(carry as u32);
        }
        Self(out)
    }

    /// Returns `(self >> bits, any_discarded_bit_nonzero)`.
    pub(crate) fn shr_sticky(&self, bits: usize) -> (Self, bool) {
        if self.is_zero() || bits == 0 {
            return (self.clone(), false);
        }
        let (word_shift, bit_shift) = (bits / 32, bits % 32);
        if word_shift >= self.0.len() {
            return (Self::zero(), true);
        }
        let mut sticky = self.0[..word_shift].iter().any(|&w| w != 0);
        if bit_shift == 0 {
            return (Self(self.0[word_shift..].to_vec()), sticky);
        }
        let mask = (1u32 << bit_shift) - 1;
        sticky |= (self.0[word_shift] & mask) != 0;
        let mut out = Vec::with_capacity(self.0.len() - word_shift);
        for i in word_shift..self.0.len() {
            let lo = self.0[i] >> bit_shift;
            let hi = self.0.get(i + 1).map_or(0, |&w| w << (32 - bit_shift));
            out.push(lo | hi);
        }
        let mut res = Self(out);
        res.trim();
        (res, sticky)
    }

    pub(crate) fn to_u64_low(&self) -> u64 {
        let lo = u64::from(*self.0.first().unwrap_or(&0));
        let hi = u64::from(*self.0.get(1).unwrap_or(&0));
        lo | (hi << 32)
    }

    /// Binary long division returning `(quotient, remainder)`. Assumes `!rhs.is_zero()`.
    pub(crate) fn div_rem(&self, rhs: &Self) -> (Self, Self) {
        if self.cmp_mag(rhs) == Ordering::Less {
            return (Self::zero(), self.clone());
        }
        let shift_init = self.bit_len() - rhs.bit_len();
        let mut rem = self.clone();
        let mut quot = vec![0u32; shift_init / 32 + 1];
        for s in (0..=shift_init).rev() {
            let shifted = rhs.shl(s);
            if rem.cmp_mag(&shifted) != Ordering::Less {
                rem = rem.sub_mag(&shifted);
                quot[s / 32] |= 1u32 << (s % 32);
            }
        }
        let mut q = Self(quot);
        q.trim();
        (q, rem)
    }
}

fn mul_add_row(dst: &mut [u32], a: u64, rhs: &[u32]) {
    let mut carry = 0u64;
    for (j, &b) in rhs.iter().enumerate() {
        let cur = u64::from(dst[j]) + a * u64::from(b) + carry;
        dst[j] = cur as u32;
        carry = cur >> 32;
    }
    let mut idx = rhs.len();
    while carry != 0 {
        let cur = u64::from(dst[idx]) + carry;
        dst[idx] = cur as u32;
        carry = cur >> 32;
        idx += 1;
    }
}

/// Arbitrary-precision signed integer.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct BigInt {
    pub(crate) neg: bool,
    pub(crate) mag: BigUint,
}

impl BigInt {
    pub(crate) fn zero() -> Self {
        Self {
            neg: false,
            mag: BigUint::zero(),
        }
    }

    pub(crate) fn is_zero(&self) -> bool {
        self.mag.is_zero()
    }

    pub(crate) fn add(&self, rhs: &Self) -> Self {
        if self.neg == rhs.neg {
            let mag = self.mag.add_mag(&rhs.mag);
            return Self {
                neg: self.neg && !mag.is_zero(),
                mag,
            };
        }
        match self.mag.cmp_mag(&rhs.mag) {
            Ordering::Equal => Self::zero(),
            Ordering::Greater => Self {
                neg: self.neg,
                mag: self.mag.sub_mag(&rhs.mag),
            },
            Ordering::Less => Self {
                neg: rhs.neg,
                mag: rhs.mag.sub_mag(&self.mag),
            },
        }
    }

    pub(crate) fn sub(&self, rhs: &Self) -> Self {
        let neg_rhs = Self {
            neg: !rhs.neg && !rhs.is_zero(),
            mag: rhs.mag.clone(),
        };
        self.add(&neg_rhs)
    }

    pub(crate) fn mul_u64(&self, k: u64) -> Self {
        let mag = self.mag.mul_u64(k);
        Self {
            neg: self.neg && !mag.is_zero(),
            mag,
        }
    }

    pub(crate) fn shl(&self, bits: usize) -> Self {
        Self {
            neg: self.neg && !self.is_zero(),
            mag: self.mag.shl(bits),
        }
    }

    pub(crate) fn cmp_val(&self, rhs: &Self) -> Ordering {
        match (self.neg, rhs.neg) {
            (true, false) => Ordering::Less,
            (false, true) => Ordering::Greater,
            (false, false) => self.mag.cmp_mag(&rhs.mag),
            (true, true) => rhs.mag.cmp_mag(&self.mag),
        }
    }
}

pub(crate) fn gcd_u64(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a
}

/// Decodes a finite `f64` exactly into `(mantissa, exp2)` with `x == mantissa * 2^exp2`.
pub(crate) fn decode_f64_exact(x: f64) -> Option<(BigInt, i32)> {
    if !x.is_finite() {
        return None;
    }
    let bits = x.to_bits();
    let neg = (bits >> 63) != 0;
    let exp_bits = ((bits >> 52) & 0x7ff) as i32;
    let frac = bits & ((1u64 << 52) - 1);
    if exp_bits == 0 && frac == 0 {
        return Some((BigInt::zero(), 0));
    }
    let (sig, exp2) = if exp_bits == 0 {
        (frac, -1074)
    } else {
        ((1u64 << 52) | frac, exp_bits - 1023 - 52)
    };
    Some((
        BigInt {
            neg,
            mag: BigUint::from_u64(sig),
        },
        exp2,
    ))
}

/// Exact comparison of `(num / den) * 2^exp2 > f64::MAX` (strictly).
pub(crate) fn exceeds_f64_max(num: &BigUint, den: &BigUint, exp2: i32) -> bool {
    if num.is_zero() {
        return false;
    }
    let max_sig = BigUint::from_u64((1u64 << 53) - 1);
    let max_exp = 971;
    let lhs = if exp2 >= max_exp {
        num.shl((exp2 - max_exp) as usize)
    } else {
        num.clone()
    };
    let rhs_base = max_sig.mul_mag(den);
    let rhs = if max_exp > exp2 {
        rhs_base.shl((max_exp - exp2) as usize)
    } else {
        rhs_base
    };
    lhs.cmp_mag(&rhs) == Ordering::Greater
}

/// Converts exact `(num / den) * 2^exp2` to `f64` with round-to-nearest-even and overflow check.
pub(crate) fn rational_to_f64_checked(
    num: &BigInt,
    den: &BigUint,
    exp2: i32,
    field: &str,
) -> Result<f64> {
    if num.is_zero() {
        return Ok(0.0);
    }
    if exceeds_f64_max(&num.mag, den, exp2) {
        return Err(bad_field(field, "computed value overflows f64"));
    }
    Ok(round_rational_to_f64(num.neg, &num.mag, den, exp2))
}

fn round_rational_to_f64(neg: bool, num: &BigUint, den: &BigUint, exp2: i32) -> f64 {
    let est_exp = num.bit_len() as i32 - den.bit_len() as i32 + exp2;
    if est_exp < -1077 {
        return if neg { -0.0 } else { 0.0 };
    }
    let mut e = est_exp;
    let (mut q, mut rem) = scaled_div_rem(num, den, 53 - (e - exp2));
    while q.bit_len() > 54 {
        e += 1;
        let (q2, r2) = scaled_div_rem(num, den, 53 - (e - exp2));
        q = q2;
        rem = r2;
    }
    while !q.is_zero() && q.bit_len() < 54 && e > -1074 {
        e -= 1;
        let (q2, r2) = scaled_div_rem(num, den, 53 - (e - exp2));
        q = q2;
        rem = r2;
    }
    let shift = if e < -1022 { (-1022 - e) as usize } else { 0 };
    pack_rounded_f64(neg, q, !rem.is_zero(), e, shift)
}

fn scaled_div_rem(num: &BigUint, den: &BigUint, scale_pow2: i32) -> (BigUint, BigUint) {
    if scale_pow2 >= 0 {
        num.shl(scale_pow2 as usize).div_rem(den)
    } else {
        let (n, sticky) = num.shr_sticky((-scale_pow2) as usize);
        let (q, mut r) = n.div_rem(den);
        if sticky && r.is_zero() {
            r = BigUint::one();
        }
        (q, r)
    }
}

fn pack_rounded_f64(
    neg: bool,
    raw_q: BigUint,
    has_rem: bool,
    msb_exp: i32,
    sub_shift: usize,
) -> f64 {
    let (guarded, sticky_lo) = raw_q.shr_sticky(sub_shift);
    let half_bit = (guarded.to_u64_low() & 1) != 0;
    let mut sig = guarded.shr_sticky(1).0.to_u64_low();
    let round_up = half_bit && (sticky_lo || has_rem || (sig & 1) != 0);
    if round_up {
        sig += 1;
    }
    if sig == 0 {
        return if neg { -0.0 } else { 0.0 };
    }
    let sign = if neg { 1u64 << 63 } else { 0 };
    if msb_exp < -1022 {
        return f64::from_bits(sign | sig);
    }
    let mut exp = msb_exp;
    if sig >= (1u64 << 53) {
        sig >>= 1;
        exp += 1;
    }
    if exp > 1023 {
        return if neg {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        };
    }
    let exp_bits = ((exp + 1023) as u64) << 52;
    let frac = sig & ((1u64 << 52) - 1);
    f64::from_bits(sign | exp_bits | frac)
}

/// Returns exact `(numerator, exp2)` such that `sum_i v_i^2 == numerator * 2^exp2`.
pub(crate) fn exact_sum_squares(values: &[f64]) -> Result<(BigUint, i32)> {
    let mut terms = Vec::with_capacity(values.len());
    let mut min_exp = i32::MAX;
    for &v in values {
        let (m, e) = decode_f64_exact(v).ok_or_else(|| bad_field("game.energy", "non-finite"))?;
        if !m.is_zero() {
            let e2 = 2 * e;
            min_exp = min_exp.min(e2);
            terms.push((m.mag, e2));
        }
    }
    if terms.is_empty() {
        return Ok((BigUint::zero(), 0));
    }
    let mut acc = BigUint::zero();
    for (m, e2) in terms {
        let sq = m.mul_mag(&m).shl((e2 - min_exp) as usize);
        acc = acc.add_mag(&sq);
    }
    Ok((acc, min_exp))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bigint_limb_boundaries_shifts_and_div_rem() {
        let a = BigUint::from_u64(u64::MAX);
        let b = BigUint::from_u64(1);
        let c = a.add_mag(&b);
        assert_eq!(c.0, vec![0, 0, 1]);
        assert_eq!(c.sub_mag(&b), a);
        assert_eq!(a.mul_mag(&a).bit_len(), 128);
        for s in [0usize, 1, 31, 32, 33, 63, 64] {
            let sh = a.shl(s);
            let (back, sticky) = sh.shr_sticky(s);
            assert_eq!(back, a, "shift={s}");
            assert!(!sticky, "shift={s}");
        }
        let n = BigUint(vec![0xdead_beef, 0xcafe_babe, 0x1234_5678]);
        let d = BigUint::from_u64((1u64 << 33) + 7);
        let (q, r) = n.div_rem(&d);
        assert_eq!(q.mul_mag(&d).add_mag(&r), n);
        assert_eq!(r.cmp_mag(&d), Ordering::Less);
        let neg = BigInt {
            neg: true,
            mag: BigUint::from_u64(5),
        };
        let pos = BigInt {
            neg: false,
            mag: BigUint::from_u64(5),
        };
        assert!(neg.add(&pos).is_zero());
        assert_eq!(neg.cmp_val(&pos), Ordering::Less);
        assert_eq!(neg.sub(&pos).mag, BigUint::from_u64(10));
    }

    #[test]
    fn decode_and_round_halfway_subnormal_and_overflow_boundaries() {
        assert_eq!(decode_f64_exact(f64::INFINITY), None);
        assert_eq!(decode_f64_exact(f64::NAN), None);
        assert!(decode_f64_exact(0.0).expect("0").0.is_zero());
        assert!(decode_f64_exact(-0.0).expect("-0").0.is_zero());
        assert_eq!(decode_f64_exact(f64::from_bits(1)).expect("eta").1, -1074);
        assert_eq!(decode_f64_exact(f64::MIN_POSITIVE).expect("min").1, -1074);
        let (max_m, max_e) = decode_f64_exact(f64::MAX).expect("max");
        assert_eq!((max_m.mag.to_u64_low(), max_e), ((1u64 << 53) - 1, 971));

        let num_even = BigInt {
            neg: true,
            mag: BigUint::from_u64((1u64 << 53) + 1),
        };
        assert_eq!(
            rational_to_f64_checked(&num_even, &BigUint::one(), -54, "t").expect("ok"),
            -0.5
        );
        let num_odd = BigInt {
            neg: false,
            mag: BigUint::from_u64((1u64 << 53) + 3),
        };
        let up = rational_to_f64_checked(&num_odd, &BigUint::one(), -54, "t").expect("ok");
        assert_eq!(up, 0.5 + 2.0_f64.powi(-52));
        let one = BigInt {
            neg: false,
            mag: BigUint::one(),
        };
        let three = BigInt {
            neg: false,
            mag: BigUint::from_u64(3),
        };
        assert_eq!(
            rational_to_f64_checked(&one, &BigUint::one(), -1075, "t").expect("ok"),
            0.0
        );
        assert_eq!(
            rational_to_f64_checked(&three, &BigUint::one(), -1075, "t").expect("ok"),
            f64::from_bits(2)
        );
        let over = BigInt {
            neg: false,
            mag: BigUint::from_u64(1u64 << 53),
        };
        assert!(rational_to_f64_checked(&over, &BigUint::one(), 971, "game.energy").is_err());
    }

    #[test]
    fn r11_01_source_game_exact_nash_and_cycles() {
        use super::super::hodge::{analyze_game, analyze_game_with_config, GameAnalysisConfig};
        use super::super::model::NormalFormGame;
        use higher_graphen_core::Id;
        use std::collections::BTreeSet;
        let id = |s: &str| Id::new(s).expect("id");
        let lb = |n: usize| (0..n).map(|i| i.to_string()).collect::<Vec<_>>();
        let g_a = NormalFormGame::new(
            id("s:r11a"),
            vec![id("p0")],
            vec![lb(2)],
            vec![vec![-(2.0_f64.powi(-54))], vec![1.0]],
        )
        .expect("g_a");
        let cfg_a = GameAnalysisConfig {
            improvement_epsilon: 1.0,
            ..GameAnalysisConfig::default()
        };
        let r_a = analyze_game_with_config(&g_a, &cfg_a).expect("r_a");
        assert_eq!(r_a.potential_maxima, BTreeSet::from([1]));
        assert_eq!(r_a.local_potential_maxima, BTreeSet::from([1]));
        assert_eq!(r_a.pure_nash_equilibria, BTreeSet::from([1]));

        let (eps, delta) = (1e-12_f64, 2.0_f64.powi(-95));
        let g_b = NormalFormGame::new(
            id("s:r11b"),
            vec![id("p0"), id("p1")],
            vec![lb(2), lb(2)],
            vec![
                vec![eps, -delta],
                vec![-delta, eps],
                vec![-delta, eps],
                vec![eps, -delta],
            ],
        )
        .expect("g_b");
        let r_b = analyze_game(&g_b).expect("r_b");
        assert!(r_b.pure_nash_equilibria.is_empty());
        assert_eq!(r_b.best_response_cycles.len(), 1);
        let cyc = &r_b.best_response_cycles[0];
        assert_eq!(cyc.profile_indices, vec![0, 1, 3, 2]);
        assert_eq!(cyc.deviating_players, vec![1, 0, 1, 0]);
        assert_eq!(cyc.step_gains, vec![eps; 4]);
        assert_eq!(cyc.total_gain, 4.0 * eps);
        assert_eq!(r_b.obstructions.len(), 1);
        let ce = r_b.obstructions[0].counterexample.as_ref().expect("ce");
        assert_eq!(
            ce.assignments.get("total_gain").map(String::as_str),
            Some("4e-12")
        );
        assert!(ce.description.contains("4e-12"));

        // 3-strategy exact-epsilon best-response boundary (gain + eps >= best).
        // With `two_m52 = 2^-52` and `eps = 1.0 + two_m52`:
        // - `[0.0, 1.0, 2.0 + two_m52]`: from 0 -> 1 gives gain 1.0, `1.0 + eps == 2.0 + two_m52 == best`
        //   so strategy 1 IS an exact eps-Nash (`{1, 2}`), whereas
        // - `[0.0, 1.0, 2.0 + 2 * two_m52]`: `1.0 + eps < best`, so strategy 1 is strictly NOT eps-Nash (`{2}`).
        // Also tests a 3-strategy 1-player case where `u2 - u1 = 1.0 + two_m52` is exact in `BigInt`.
        let two_m52 = 2.0_f64.powi(-52);
        let cfg_tie = GameAnalysisConfig {
            improvement_epsilon: 1.0 + two_m52,
            ..GameAnalysisConfig::default()
        };
        let g_tie_in = NormalFormGame::new(
            id("s:r12b"),
            vec![id("p0")],
            vec![lb(3)],
            vec![vec![0.0], vec![1.0], vec![2.0 + two_m52]],
        )
        .expect("g_tie_in");
        let r_tie_in = analyze_game_with_config(&g_tie_in, &cfg_tie).expect("r_tie_in");
        assert_eq!(r_tie_in.pure_nash_equilibria, BTreeSet::from([1, 2]));

        let g_tie_out = NormalFormGame::new(
            id("s:r12c"),
            vec![id("p0")],
            vec![lb(3)],
            vec![vec![0.0], vec![1.0], vec![2.0 + 2.0 * two_m52]],
        )
        .expect("g_tie_out");
        let r_tie_out = analyze_game_with_config(&g_tie_out, &cfg_tie).expect("r_tie_out");
        assert_eq!(r_tie_out.pure_nash_equilibria, BTreeSet::from([2]));
    }

    #[test]
    fn r11_02_scaled_grad_norm_and_r11_03_signed_zero() {
        use super::super::exact_kronecker::solve_exact_projection;
        use super::super::hodge::{analyze_game, GameAnalysisConfig};
        use super::super::model::{build_strategy_graph, NormalFormGame};
        use higher_graphen_core::Id;
        let id = |s: &str| Id::new(s).expect("id");
        let lb = |n: usize| (0..n).map(|i| i.to_string()).collect::<Vec<_>>();
        let eta = f64::from_bits(1);
        let mk_cube = |scale: f64| {
            let payoffs = (0..8)
                .map(|i| vec![0.0, 0.0, if (i & 1) == 1 { scale } else { 0.0 }])
                .collect();
            NormalFormGame::new(
                id("s:r11c"),
                vec![id("p0"), id("p1"), id("p2")],
                vec![lb(2); 3],
                payoffs,
            )
            .expect("cube")
        };
        let (g_eta, g_one) = (mk_cube(eta), mk_cube(1.0));
        let gr_eta = build_strategy_graph(&g_eta).expect("gr_eta");
        let p_eta = solve_exact_projection(
            &gr_eta,
            Some(&g_eta),
            GameAnalysisConfig::default().improvement_epsilon,
        )
        .expect("p_eta");
        assert_eq!(p_eta.gradient_energy, 0.0);
        assert_eq!(p_eta.scaled_grad_energy, 4.0);
        assert_eq!(p_eta.scaled_grad_energy.sqrt(), 2.0);
        let (r_eta, r_one) = (
            analyze_game(&g_eta).expect("re"),
            analyze_game(&g_one).expect("ro"),
        );
        assert_eq!(
            r_eta.normalized_residual.to_bits(),
            r_one.normalized_residual.to_bits()
        );

        let neg_one = BigInt {
            neg: true,
            mag: BigUint::one(),
        };
        assert_eq!(
            rational_to_f64_checked(&neg_one, &BigUint::one(), -1075, "t")
                .expect("ok")
                .to_bits(),
            (-0.0_f64).to_bits()
        );
        assert_eq!(
            rational_to_f64_checked(&neg_one, &BigUint::one(), -1078, "t")
                .expect("ok")
                .to_bits(),
            (-0.0_f64).to_bits()
        );
        assert_eq!(
            rational_to_f64_checked(&BigInt::zero(), &BigUint::one(), -1075, "t")
                .expect("ok")
                .to_bits(),
            0.0_f64.to_bits()
        );
        let g_z = NormalFormGame::new(
            id("s:r11z"),
            vec![id("p0")],
            vec![lb(2)],
            vec![vec![0.0], vec![eta]],
        )
        .expect("g_z");
        assert_eq!(
            analyze_game(&g_z).expect("rz").potentials[&id("profile:0")].to_bits(),
            (-0.0_f64).to_bits()
        );
    }

    #[test]
    fn r10_01_halfway_tie_to_even_r10_03_residual_and_r10_04_singletons() {
        use super::super::hodge::analyze_game;
        use super::super::model::NormalFormGame;
        use higher_graphen_core::Id;
        use std::collections::BTreeSet;
        let id = |s: &str| Id::new(s).expect("id");
        let lb = |n: usize| (0..n).map(|i| i.to_string()).collect::<Vec<_>>();
        let g1 = NormalFormGame::new(
            id("s:1a"),
            vec![id("p0")],
            vec![lb(4)],
            vec![vec![0.0], vec![1.0], vec![1.0 + f64::EPSILON], vec![0.0]],
        )
        .expect("g1");
        assert_eq!(
            analyze_game(&g1).expect("r1").potentials[&id("profile:0")],
            -0.5
        );
        let g2 = NormalFormGame::new(
            id("s:1b"),
            vec![id("p0")],
            vec![lb(3)],
            vec![vec![0.0], vec![0.0], vec![2.0_f64.powi(-538)]],
        )
        .expect("g2");
        assert_eq!(analyze_game(&g2).expect("r2").total_flow_energy, 0.0);
        let eta = f64::from_bits(1);
        let g3 = NormalFormGame::new(
            id("s:3"),
            vec![id("p0"), id("p1")],
            vec![lb(2), lb(2)],
            vec![vec![0.0; 2], vec![0.0; 2], vec![eta, 0.0], vec![0.0; 2]],
        )
        .expect("g3");
        let r3 = analyze_game(&g3).expect("r3");
        assert_eq!(r3.hodge.gradient_ratio, 0.75);
        assert!((r3.hodge.curl_ratio - 0.25).abs() < 1e-8);
        assert!((r3.hodge.gradient_ratio + r3.hodge.curl_ratio - 1.0).abs() < 1e-8);
        let g17 = NormalFormGame::new(
            id("s:17"),
            (0..17).map(|i| id(&format!("p{i}"))).collect(),
            vec![lb(1); 17],
            vec![vec![0.0; 17]],
        )
        .expect("g17");
        assert_eq!(
            analyze_game(&g17).expect("r17").potential_maxima,
            BTreeSet::from([0])
        );
        let mut labels = vec![lb(1); 16];
        labels[7] = lb(2);
        let mut p1 = vec![0.0; 16];
        p1[7] = 1.0;
        let g16 = NormalFormGame::new(
            id("s:16"),
            (0..16).map(|i| id(&format!("p{i}"))).collect(),
            labels,
            vec![vec![0.0; 16], p1],
        )
        .expect("g16");
        assert_eq!(
            analyze_game(&g16).expect("r16").potential_maxima,
            BTreeSet::from([1])
        );
    }
}
