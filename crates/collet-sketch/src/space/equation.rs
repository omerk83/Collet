//! The equations of a 3D sketch. Every unknown belongs to a triple (a position, or an arc's
//! normal), so an equation is a kind and the triples it reads.

use crate::dual::Dual;

/// The most unknowns one equation touches: six triples.
const SLOTS: usize = 18;
type D = Dual<SLOTS>;
type V = [D; 3];

/// Where a triple starts among the unknowns; `None` is the origin.
pub(super) type P = Option<usize>;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Kind {
    /// `[a, b]`: equal in the coordinates that are true.
    Same([bool; 3]),
    /// `[a]`: `a` is at this position.
    At([f64; 3]),
    /// `[p, a, b]`: `p` on the line through `a` and `b`.
    OnLine,
    /// `[a, b, c, d]`: the lines `ab` and `cd` are parallel.
    Parallel,
    /// `[a, b, c, d]`: at a right angle.
    Perpendicular,
    /// `[p, a, b]`: `p` halfway.
    Midpoint,
    /// `[a, b, c, d]`: `ab` and `cd` equally long.
    EqualLength,
    /// `[a, b]`: this far apart.
    Distance(f64),
    /// `[a, b]`: `b` this far from `a` along one axis; `side` is which way.
    Offset { axis: usize, side: f64, value: f64 },
    /// `[p, a, b]`: `p` this far from the line.
    LineDistance(f64),
    /// `[a, b, c, d]`: this angle between `ab` and `cd`, 0 to a half turn.
    Angle(f64),
    /// `[n]`: unit length.
    Unit,
    /// `[n, c, p]`: `p - c` is square to `n`.
    Square,
    /// `[n, c, j, a, b]`: the arc with axis `n` about `c` touches line `ab` at `j`.
    TangentLine,
    /// `[n1, c1, j, n2, c2]`: two arcs touch at `j`.
    TangentArcs,
}

impl Kind {
    /// The dimension's value, for walking to it in steps.
    pub(super) fn target_mut(&mut self) -> Option<&mut f64> {
        match self {
            Kind::Distance(v) | Kind::LineDistance(v) | Kind::Angle(v) => Some(v),
            Kind::Offset { value, .. } => Some(value),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub(super) struct Equation {
    pub kind: Kind,
    pub points: Vec<P>,
}

/// One scalar residual and its partial derivatives by unknown.
pub(super) struct Residual {
    pub value: f64,
    pub partials: Vec<(usize, f64)>,
}

fn sub(a: V, b: V) -> V {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: V, b: V) -> D {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V, b: V) -> V {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn len(a: V) -> D {
    dot(a, a).sqrt()
}
fn unit(a: V) -> V {
    let l = len(a);
    if l.v < 1e-12 {
        return [D::constant(0.0); 3];
    }
    [a[0] / l, a[1] / l, a[2] / l]
}

impl Equation {
    /// The unknowns it touches.
    pub(super) fn vars(&self) -> Vec<usize> {
        let mut out = Vec::new();
        for base in self.points.iter().flatten() {
            if !out.contains(base) {
                out.extend([*base, base + 1, base + 2]);
            }
        }
        out
    }

    /// The residuals at `x`.
    pub(super) fn residuals(&self, x: &[f64]) -> Vec<Residual> {
        let vars = self.vars();
        let read = |p: P| -> V {
            std::array::from_fn(|axis| match p {
                None => D::constant(0.0),
                Some(base) => {
                    let slot = vars.iter().position(|v| *v == base + axis).unwrap_or(0);
                    D::unknown(x[base + axis], slot)
                }
            })
        };
        let p: Vec<V> = self.points.iter().map(|p| read(*p)).collect();
        let n = |v: f64| D::constant(v);
        let out: Vec<D> = match self.kind {
            Kind::Same(mask) => (0..3)
                .filter(|i| mask[*i])
                .map(|i| p[0][i] - p[1][i])
                .collect(),
            Kind::At(at) => (0..3).map(|i| p[0][i] - n(at[i])).collect(),
            Kind::OnLine => cross(sub(p[0], p[1]), unit(sub(p[2], p[1]))).to_vec(),
            Kind::Parallel => cross(unit(sub(p[1], p[0])), sub(p[3], p[2])).to_vec(),
            Kind::Perpendicular => vec![dot(unit(sub(p[1], p[0])), sub(p[3], p[2]))],
            Kind::Midpoint => (0..3)
                .map(|i| p[0][i] - (p[1][i] + p[2][i]) * n(0.5))
                .collect(),
            Kind::EqualLength => vec![len(sub(p[1], p[0])) - len(sub(p[3], p[2]))],
            Kind::Distance(d) => vec![len(sub(p[1], p[0])) - n(d)],
            Kind::Offset { axis, side, value } => vec![p[1][axis] - p[0][axis] - n(side * value)],
            Kind::LineDistance(d) => {
                vec![len(cross(sub(p[0], p[1]), unit(sub(p[2], p[1])))) - n(d)]
            }
            Kind::Angle(t) => {
                let (u, w) = (unit(sub(p[1], p[0])), unit(sub(p[3], p[2])));
                vec![D::atan2(len(cross(u, w)), dot(u, w)) - n(t)]
            }
            Kind::Unit => vec![len(p[0]) - n(1.0)],
            Kind::Square => vec![dot(unit(p[0]), sub(p[2], p[1]))],
            Kind::TangentLine => {
                let tangent = unit(cross(p[0], sub(p[2], p[1])));
                cross(tangent, sub(p[4], p[3])).to_vec()
            }
            Kind::TangentArcs => {
                let a = unit(cross(p[0], sub(p[2], p[1])));
                cross(a, cross(unit(p[3]), sub(p[2], p[4]))).to_vec()
            }
        };
        out.into_iter()
            .map(|r| Residual {
                value: r.v,
                partials: vars.iter().enumerate().map(|(s, v)| (*v, r.d[s])).collect(),
            })
            .collect()
    }
}
