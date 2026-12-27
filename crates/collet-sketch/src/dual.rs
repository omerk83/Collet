//! Numbers that carry their derivatives.
//!
//! Every constraint equation is written once, on [`Dual`] values. Evaluating it gives the
//! residual and, exactly (not by finite differences), its partial derivatives with respect
//! to the handful of unknowns the equation touches.

use std::ops::{Add, Div, Mul, Neg, Sub};

/// The most unknowns one equation touches (two lines and two points: 4 points, 8 numbers;
/// two arcs: 12).
pub const SLOTS: usize = 12;

/// A value and its partial derivatives with respect to up to `N` unknowns ([`SLOTS`] in a
/// sketch).
#[derive(Debug, Clone, Copy)]
pub struct Dual<const N: usize = SLOTS> {
    /// The value.
    pub v: f64,
    /// The derivative by each slot.
    pub d: [f64; N],
}

impl<const N: usize> Dual<N> {
    /// A number that depends on no unknown.
    pub fn constant(v: f64) -> Self {
        Dual { v, d: [0.0; N] }
    }

    /// The unknown in `slot`, currently `v`.
    pub fn unknown(v: f64, slot: usize) -> Self {
        let mut d = [0.0; N];
        d[slot] = 1.0;
        Dual { v, d }
    }

    fn chain(self, v: f64, dv: f64) -> Self {
        Dual {
            v,
            d: self.d.map(|x| x * dv),
        }
    }

    /// The square root. At zero the derivative is taken as zero: a distance of zero has no
    /// direction, and the solver must not see an infinite slope there.
    pub fn sqrt(self) -> Self {
        let root = self.v.max(0.0).sqrt();
        let slope = if root > 1e-150 { 0.5 / root } else { 0.0 };
        self.chain(root, slope)
    }

    /// The angle of the vector `(x, y)`.
    pub fn atan2(y: Self, x: Self) -> Self {
        let r2 = x.v * x.v + y.v * y.v;
        let mut d = [0.0; N];
        if r2 > 1e-300 {
            for (i, slot) in d.iter_mut().enumerate() {
                *slot = (x.v * y.d[i] - y.v * x.d[i]) / r2;
            }
        }
        Dual {
            v: y.v.atan2(x.v),
            d,
        }
    }
}

impl<const N: usize> Add for Dual<N> {
    type Output = Self;
    fn add(self, o: Self) -> Self {
        let mut d = self.d;
        for (a, b) in d.iter_mut().zip(o.d) {
            *a += b;
        }
        Dual { v: self.v + o.v, d }
    }
}

impl<const N: usize> Sub for Dual<N> {
    type Output = Self;
    fn sub(self, o: Self) -> Self {
        let mut d = self.d;
        for (a, b) in d.iter_mut().zip(o.d) {
            *a -= b;
        }
        Dual { v: self.v - o.v, d }
    }
}

impl<const N: usize> Mul for Dual<N> {
    type Output = Self;
    fn mul(self, o: Self) -> Self {
        let mut d = [0.0; N];
        for (i, slot) in d.iter_mut().enumerate() {
            *slot = self.d[i] * o.v + self.v * o.d[i];
        }
        Dual { v: self.v * o.v, d }
    }
}

impl<const N: usize> Div for Dual<N> {
    type Output = Self;
    fn div(self, o: Self) -> Self {
        // A zero divisor only arises from a degenerate line (both ends in one place); the
        // equation is then meaningless and contributes nothing.
        if o.v.abs() < 1e-150 {
            return Dual::constant(0.0);
        }
        let mut d = [0.0; N];
        for (i, slot) in d.iter_mut().enumerate() {
            *slot = (self.d[i] * o.v - self.v * o.d[i]) / (o.v * o.v);
        }
        Dual { v: self.v / o.v, d }
    }
}

impl<const N: usize> Neg for Dual<N> {
    type Output = Self;
    fn neg(self) -> Self {
        self.chain(-self.v, -1.0)
    }
}

impl<const N: usize> Mul<f64> for Dual<N> {
    type Output = Self;
    fn mul(self, k: f64) -> Self {
        self.chain(self.v * k, k)
    }
}

impl<const N: usize> Sub<f64> for Dual<N> {
    type Output = Self;
    fn sub(self, k: f64) -> Self {
        Dual {
            v: self.v - k,
            d: self.d,
        }
    }
}
