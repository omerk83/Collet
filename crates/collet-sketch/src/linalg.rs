//! The little dense linear algebra the solvers need (the sketch solver here and the mate
//! solver in `collet-mate`). Both work on one connected component at a time, so the matrices
//! are small.

/// A dense matrix, row by row.
#[derive(Debug, Clone)]
pub struct Matrix {
    /// How many rows.
    pub rows: usize,
    /// How many columns.
    pub cols: usize,
    /// The entries, row by row.
    pub data: Vec<f64>,
}

impl Matrix {
    /// A matrix of zeros.
    pub fn zeros(rows: usize, cols: usize) -> Matrix {
        Matrix {
            rows,
            cols,
            data: vec![0.0; rows * cols],
        }
    }

    /// The entry at `(r, c)`.
    pub fn at(&self, r: usize, c: usize) -> f64 {
        self.data[r * self.cols + c]
    }

    /// The entry at `(r, c)`, to change it.
    pub fn at_mut(&mut self, r: usize, c: usize) -> &mut f64 {
        &mut self.data[r * self.cols + c]
    }

    /// Row `r`.
    pub fn row(&self, r: usize) -> &[f64] {
        &self.data[r * self.cols..(r + 1) * self.cols]
    }
}

/// Solves `a x = b` for a symmetric positive definite `a` (only its lower triangle is read)
/// by Cholesky factorisation. `None` if `a` is not positive definite.
///
/// Only the envelope is worked on: in each row, the entries from its first non-zero one to
/// the diagonal (the factor has no others). Sketch matrices are sparse and mostly banded, so
/// this is far faster than the full triangle, and it gives the same numbers: what it skips
/// are exact zeros.
pub fn solve_spd(a: &Matrix, b: &[f64]) -> Option<Vec<f64>> {
    let n = a.rows;
    let first: Vec<usize> = (0..n)
        .map(|i| (0..i).find(|j| a.at(i, *j) != 0.0).unwrap_or(i))
        .collect();
    let mut l = Matrix::zeros(n, n);
    for i in 0..n {
        for j in first[i]..=i {
            let mut sum = a.at(i, j);
            for k in first[i].max(first[j])..j {
                sum -= l.at(i, k) * l.at(j, k);
            }
            if i == j {
                if sum <= 0.0 || !sum.is_finite() {
                    return None;
                }
                *l.at_mut(i, i) = sum.sqrt();
            } else {
                *l.at_mut(i, j) = sum / l.at(j, j);
            }
        }
    }
    let mut y = vec![0.0; n];
    for i in 0..n {
        let mut sum = b[i];
        for (k, earlier) in y.iter().enumerate().take(i).skip(first[i]) {
            sum -= l.at(i, k) * earlier;
        }
        y[i] = sum / l.at(i, i);
    }
    let mut x = vec![0.0; n];
    for i in (0..n).rev() {
        let mut sum = y[i];
        for (k, later) in x.iter().enumerate().skip(i + 1) {
            if first[k] <= i {
                sum -= l.at(k, i) * later;
            }
        }
        x[i] = sum / l.at(i, i);
    }
    Some(x)
}

/// The rank of `a` and a basis of its null space (the directions in which the unknowns can
/// move without changing any residual, to first order), by Householder QR with column
/// pivoting. Columns whose remaining norm falls below `tolerance` times the largest column
/// norm count as dependent.
pub fn rank_and_null_space(a: &Matrix, tolerance: f64) -> (usize, Vec<Vec<f64>>) {
    let (m, n) = (a.rows, a.cols);
    let mut q = a.clone();
    let mut perm: Vec<usize> = (0..n).collect();
    let norm_from = |q: &Matrix, col: usize, from: usize| -> f64 {
        (from..m).map(|r| q.at(r, col).powi(2)).sum::<f64>().sqrt()
    };
    let scale = (0..n).map(|c| norm_from(&q, c, 0)).fold(0.0, f64::max);
    let mut rank = 0;
    for k in 0..m.min(n) {
        // The remaining column with the largest norm; the first one wins a tie, so the
        // result does not depend on anything but the matrix.
        let (mut best, mut best_norm) = (k, norm_from(&q, k, k));
        for c in k + 1..n {
            let norm = norm_from(&q, c, k);
            if norm > best_norm {
                (best, best_norm) = (c, norm);
            }
        }
        if best_norm <= tolerance * scale || best_norm == 0.0 {
            break;
        }
        if best != k {
            for r in 0..m {
                q.data.swap(r * n + k, r * n + best);
            }
            perm.swap(k, best);
        }
        // Householder reflection that zeroes column k below the diagonal.
        let alpha = -best_norm.copysign(q.at(k, k));
        let mut v: Vec<f64> = (k..m).map(|r| q.at(r, k)).collect();
        v[0] -= alpha;
        let vv: f64 = v.iter().map(|x| x * x).sum();
        if vv > 0.0 {
            for c in k..n {
                let dot: f64 = (k..m).map(|r| v[r - k] * q.at(r, c)).sum();
                let f = 2.0 * dot / vv;
                for r in k..m {
                    *q.at_mut(r, c) -= f * v[r - k];
                }
            }
        }
        rank = k + 1;
    }
    // With R = [R11 R12], each free column j gives the null vector [-R11^-1 R12_j; e_j].
    let mut basis = Vec::with_capacity(n - rank);
    for free in rank..n {
        let mut y = vec![0.0; rank];
        for i in (0..rank).rev() {
            let mut sum = q.at(i, free);
            for (k, later) in y.iter().enumerate().skip(i + 1) {
                sum -= q.at(i, k) * later;
            }
            y[i] = sum / q.at(i, i);
        }
        let mut vector = vec![0.0; n];
        for i in 0..rank {
            vector[perm[i]] = -y[i];
        }
        vector[perm[free]] = 1.0;
        let norm = vector.iter().map(|x| x * x).sum::<f64>().sqrt();
        vector.iter_mut().for_each(|x| *x /= norm);
        basis.push(vector);
    }
    (rank, basis)
}

/// The space spanned by the rows added so far, for asking whether a new row adds anything.
#[derive(Debug, Default)]
pub struct RowSpace {
    basis: Vec<Vec<f64>>,
}

impl RowSpace {
    /// Adds `row`. Returns false if it was already in the space (within `tolerance`,
    /// relative to its length): the equation it came from brings nothing new.
    pub fn add(&mut self, row: &[f64], tolerance: f64) -> bool {
        let norm = |v: &[f64]| v.iter().map(|x| x * x).sum::<f64>().sqrt();
        let before = norm(row);
        if before == 0.0 {
            return false;
        }
        let mut rest = row.to_vec();
        // Twice, for accuracy.
        for _ in 0..2 {
            for b in &self.basis {
                let dot: f64 = rest.iter().zip(b).map(|(x, y)| x * y).sum();
                rest.iter_mut().zip(b).for_each(|(x, y)| *x -= dot * y);
            }
        }
        let after = norm(&rest);
        if after <= tolerance * before {
            return false;
        }
        rest.iter_mut().for_each(|x| *x /= after);
        self.basis.push(rest);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matrix(rows: &[&[f64]]) -> Matrix {
        Matrix {
            rows: rows.len(),
            cols: rows[0].len(),
            data: rows.iter().flat_map(|r| r.iter().copied()).collect(),
        }
    }

    #[test]
    fn cholesky_solves_and_rejects() {
        let a = matrix(&[&[4.0, 2.0], &[2.0, 3.0]]);
        let x = solve_spd(&a, &[10.0, 8.0]).expect("positive definite");
        assert!((x[0] - 1.75).abs() < 1e-12 && (x[1] - 1.5).abs() < 1e-12);
        assert!(solve_spd(&matrix(&[&[1.0, 2.0], &[2.0, 1.0]]), &[1.0, 1.0]).is_none());
    }

    #[test]
    fn rank_and_null_space_of_a_deficient_matrix() {
        // Three unknowns, two independent equations and one that repeats them.
        let a = matrix(&[&[1.0, 0.0, 1.0], &[0.0, 1.0, 1.0], &[1.0, 1.0, 2.0]]);
        let (rank, null) = rank_and_null_space(&a, 1e-9);
        assert_eq!(rank, 2);
        assert_eq!(null.len(), 1);
        for r in 0..3 {
            let dot: f64 = a.row(r).iter().zip(&null[0]).map(|(x, y)| x * y).sum();
            assert!(dot.abs() < 1e-12);
        }
        let (rank, null) =
            rank_and_null_space(&matrix(&[&[1.0, 0.0], &[0.0, 2.0], &[3.0, 1.0]]), 1e-9);
        assert_eq!((rank, null.len()), (2, 0));
        let (rank, null) = rank_and_null_space(&Matrix::zeros(0, 3), 1e-9);
        assert_eq!((rank, null.len()), (0, 3));
    }

    #[test]
    fn row_space_tells_new_rows_from_repeated_ones() {
        let mut space = RowSpace::default();
        assert!(space.add(&[1.0, 0.0, 1.0], 1e-9));
        assert!(space.add(&[0.0, 1.0, 1.0], 1e-9));
        assert!(!space.add(&[2.0, 3.0, 5.0], 1e-9));
        assert!(space.add(&[0.0, 0.0, 1.0], 1e-9));
        assert!(!space.add(&[0.0, 0.0, 0.0], 1e-9));
    }
}
