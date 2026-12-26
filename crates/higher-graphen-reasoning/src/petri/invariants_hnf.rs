//! Exact unimodular column-echelon (HNF-style) kernel computation over `Z`
//! using checked `i128` arithmetic.

use super::model::malformed;
use higher_graphen_core::Result;

/// Computes an exact `Z`-basis of `ker_Z(matrix) = { x in Z^cols : matrix * x = 0 }`.
///
/// Reduces `matrix` to column-echelon (HNF-style, not full canonical HNF) form via
/// unimodular column operations applied simultaneously to the identity matrix `U`.
/// Because `det(U) = +/-1`, the zero-image columns of `U` form a saturated basis
/// of the integer kernel over `Z`.
pub(crate) fn integer_kernel_basis(matrix: &[Vec<i128>], cols: usize) -> Result<Vec<Vec<i128>>> {
    if cols == 0 {
        return Ok(Vec::new());
    }
    let mut work = matrix.to_vec();
    let mut unimodular = identity_matrix(cols);
    let rank = reduce_columns_hnf(&mut work, &mut unimodular, cols)?;
    let mut basis = Vec::with_capacity(cols.saturating_sub(rank));
    for col in rank..cols {
        let mut vec = Vec::with_capacity(cols);
        for row in &unimodular {
            vec.push(row[col]);
        }
        orient_positive(&mut vec)?;
        basis.push(vec);
    }
    basis.sort();
    Ok(basis)
}

fn identity_matrix(size: usize) -> Vec<Vec<i128>> {
    let mut mat = vec![vec![0_i128; size]; size];
    for (idx, row) in mat.iter_mut().enumerate() {
        row[idx] = 1;
    }
    mat
}

fn reduce_columns_hnf(
    work: &mut [Vec<i128>],
    unimodular: &mut [Vec<i128>],
    cols: usize,
) -> Result<usize> {
    let mut pivot_col = 0_usize;
    for row_idx in 0..work.len() {
        if pivot_col >= cols {
            break;
        }
        if !eliminate_row_columns(work, unimodular, row_idx, pivot_col, cols)? {
            continue;
        }
        pivot_col += 1;
    }
    Ok(pivot_col)
}

fn eliminate_row_columns(
    work: &mut [Vec<i128>],
    unimodular: &mut [Vec<i128>],
    row_idx: usize,
    pivot_col: usize,
    cols: usize,
) -> Result<bool> {
    let Some(first_nz) = find_min_nonzero_col(&work[row_idx], pivot_col, cols) else {
        return Ok(false);
    };
    if first_nz != pivot_col {
        swap_columns(work, pivot_col, first_nz);
        swap_columns(unimodular, pivot_col, first_nz);
    }
    loop {
        if work[row_idx][pivot_col] < 0 {
            negate_column(work, pivot_col)?;
            negate_column(unimodular, pivot_col)?;
        }
        let any_reduced = reduce_trailing_columns(work, unimodular, row_idx, pivot_col, cols)?;
        if !any_reduced {
            break;
        }
        let Some(next_min) = find_min_nonzero_col(&work[row_idx], pivot_col, cols) else {
            break;
        };
        if next_min != pivot_col {
            swap_columns(work, pivot_col, next_min);
            swap_columns(unimodular, pivot_col, next_min);
        }
    }
    Ok(true)
}

fn reduce_trailing_columns(
    work: &mut [Vec<i128>],
    unimodular: &mut [Vec<i128>],
    row_idx: usize,
    pivot_col: usize,
    cols: usize,
) -> Result<bool> {
    let pivot = work[row_idx][pivot_col];
    let mut reduced = false;
    for col in (pivot_col + 1)..cols {
        let value = work[row_idx][col];
        if value == 0 {
            continue;
        }
        let quotient = value
            .checked_div_euclid(pivot)
            .ok_or_else(|| malformed("integer_kernel", "euclidean division overflowed i128"))?;
        if quotient == 0 {
            continue;
        }
        sub_scaled_column(work, col, pivot_col, quotient)?;
        sub_scaled_column(unimodular, col, pivot_col, quotient)?;
        reduced = true;
    }
    Ok(reduced)
}

fn find_min_nonzero_col(row: &[i128], start: usize, end: usize) -> Option<usize> {
    let mut best: Option<(usize, u128)> = None;
    for (col, &value) in row.iter().enumerate().take(end).skip(start) {
        if value == 0 {
            continue;
        }
        let mag = value.unsigned_abs();
        let replace = match best {
            None => true,
            Some((_, best_mag)) => mag < best_mag,
        };
        if replace {
            best = Some((col, mag));
        }
    }
    best.map(|(col, _)| col)
}

fn swap_columns(matrix: &mut [Vec<i128>], left: usize, right: usize) {
    for row in matrix.iter_mut() {
        row.swap(left, right);
    }
}

fn negate_column(matrix: &mut [Vec<i128>], col: usize) -> Result<()> {
    for row in matrix.iter_mut() {
        row[col] = row[col]
            .checked_neg()
            .ok_or_else(|| malformed("integer_kernel", "column negation overflowed i128"))?;
    }
    Ok(())
}

fn sub_scaled_column(
    matrix: &mut [Vec<i128>],
    target: usize,
    source: usize,
    factor: i128,
) -> Result<()> {
    for row in matrix.iter_mut() {
        let delta = factor
            .checked_mul(row[source])
            .ok_or_else(|| malformed("integer_kernel", "column scaling overflowed i128"))?;
        row[target] = row[target]
            .checked_sub(delta)
            .ok_or_else(|| malformed("integer_kernel", "column subtraction overflowed i128"))?;
    }
    Ok(())
}

fn orient_positive(vec: &mut [i128]) -> Result<()> {
    if matches!(vec.iter().copied().find(|&v| v != 0), Some(v) if v < 0) {
        for entry in vec.iter_mut() {
            *entry = entry
                .checked_neg()
                .ok_or_else(|| malformed("integer_kernel", "sign orientation overflowed i128"))?;
        }
    }
    Ok(())
}
