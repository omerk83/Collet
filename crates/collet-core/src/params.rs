//! Evaluation of a parameter table: named expressions that may refer to each other in any
//! order, with cycle detection.

use crate::expr::{EvalError, Expr, Scope};
use crate::units::Quantity;
use std::collections::BTreeMap;

/// Why a parameter has no value.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ParamError {
    /// The parameter's own expression failed.
    #[error(transparent)]
    Eval(#[from] EvalError),
    /// The parameter is part of a reference cycle. `path` starts and ends with the same name.
    #[error("parameters refer to each other in a circle: {}", path.join(" -> "))]
    Cycle {
        /// The cycle, for example `a -> b -> a`.
        path: Vec<String>,
    },
    /// The parameter is fine but one it uses has no value.
    #[error("depends on `{name}`, which has an error")]
    DependsOn {
        /// The failing parameter it refers to.
        name: String,
    },
    /// Another parameter earlier in the table has the same name.
    #[error("the name `{name}` is used more than once")]
    Duplicate {
        /// The repeated name.
        name: String,
    },
}

enum State {
    Unvisited,
    InProgress,
    Done(Result<Quantity, ParamError>),
}

struct Table<'a> {
    defs: &'a [(&'a str, &'a Expr)],
    index: BTreeMap<&'a str, usize>,
    state: Vec<State>,
    outer: &'a dyn Scope,
    /// Applied to each evaluated value, with its position in `defs`.
    settle: &'a dyn Fn(usize, Quantity) -> Result<Quantity, EvalError>,
}

/// The table seen as a scope: its own names first, then the outer scope's rules.
struct TableScope<'t, 'a>(&'t Table<'a>);

impl Scope for TableScope<'_, '_> {
    fn get(&self, name: &str) -> Option<Quantity> {
        self.0.lookup(name)
    }

    fn plain_scale(&self, dim: crate::units::Dim) -> Option<f64> {
        self.0.outer.plain_scale(dim)
    }
}

impl Table<'_> {
    fn visit(&mut self, i: usize, stack: &mut Vec<usize>) -> Result<Quantity, ParamError> {
        match &self.state[i] {
            State::Done(result) => return result.clone(),
            State::InProgress => {
                let start = stack.iter().position(|&s| s == i).unwrap_or(0);
                let mut path: Vec<String> = stack[start..]
                    .iter()
                    .map(|&s| self.defs[s].0.to_owned())
                    .collect();
                path.push(self.defs[i].0.to_owned());
                return Err(ParamError::Cycle { path });
            }
            State::Unvisited => {}
        }
        self.state[i] = State::InProgress;
        stack.push(i);
        let (name, expr) = self.defs[i];
        let mut failure = None;
        for dep in expr.idents() {
            let Some(&j) = self.index.get(dep) else {
                continue;
            };
            if let Err(e) = self.visit(j, stack) {
                failure = Some(match e {
                    ParamError::Cycle { path } if path.iter().any(|p| p == name) => {
                        ParamError::Cycle { path }
                    }
                    _ => ParamError::DependsOn {
                        name: dep.to_owned(),
                    },
                });
                break;
            }
        }
        stack.pop();
        let result = match failure {
            Some(e) => Err(e),
            None => expr
                .eval(&TableScope(self))
                .and_then(|q| (self.settle)(i, q))
                .map_err(ParamError::from),
        };
        self.state[i] = State::Done(result.clone());
        result
    }

    fn lookup(&self, name: &str) -> Option<Quantity> {
        match self.index.get(name) {
            Some(&j) => match &self.state[j] {
                State::Done(Ok(q)) => Some(*q),
                _ => None,
            },
            None => self.outer.get(name),
        }
    }
}

/// Evaluates `defs`, a list of `(name, expression)`. Parameters may refer to each other in any
/// order and to names in `outer` (for example project-wide parameters seen from a part); a name
/// in the table shadows the same name in `outer`.
///
/// Returns one result per entry, in the same order. A failure is local: parameters that do not
/// depend on a failing one still get their value.
pub fn evaluate_table(
    defs: &[(&str, &Expr)],
    outer: &dyn Scope,
) -> Vec<Result<Quantity, ParamError>> {
    evaluate_table_with(defs, outer, &|_, q| Ok(q))
}

/// Like [`evaluate_table`], but each value goes through `settle` (given its position in
/// `defs`) before others see it: a plain number that is a length, say, or an error if the
/// value is of the wrong kind.
pub fn evaluate_table_with(
    defs: &[(&str, &Expr)],
    outer: &dyn Scope,
    settle: &dyn Fn(usize, Quantity) -> Result<Quantity, EvalError>,
) -> Vec<Result<Quantity, ParamError>> {
    let mut index = BTreeMap::new();
    let mut duplicates = vec![false; defs.len()];
    for (i, (name, _)) in defs.iter().enumerate() {
        if index.contains_key(name) {
            duplicates[i] = true;
        } else {
            index.insert(*name, i);
        }
    }
    let mut table = Table {
        defs,
        index,
        state: defs.iter().map(|_| State::Unvisited).collect(),
        outer,
        settle,
    };
    (0..defs.len())
        .map(|i| {
            if duplicates[i] {
                Err(ParamError::Duplicate {
                    name: defs[i].0.to_owned(),
                })
            } else {
                table.visit(i, &mut Vec::new())
            }
        })
        .collect()
}
