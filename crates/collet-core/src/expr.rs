//! The expression language used by every dimension-like field.
//!
//! ```text
//! expr    := term (('+' | '-') term)*
//! term    := unary (('*' | '/') unary)*
//! unary   := '-' unary | power
//! power   := atom ('^' unary)?
//! atom    := number unit? | name | function '(' expr (',' expr)* ')' | '(' expr ')'
//! name    := identifier ('@' identifier)? | '"' text '"'
//! ```
//!
//! Examples: `10 mm`, `width / 2 + 3 mm`, `30 deg`, `sqrt(a^2 + b^2)`, `pcd / 2 * sin(45 deg)`.
//!
//! A name with an `@` is another feature's dimension: `D1@Sketch1` is dimension `D1` of the
//! sketch called `Sketch1`. A name that is not an identifier, such as a sketch called
//! `Base plate`, is written in quotes: `"D1@Base plate"`.
//!
//! A unit binds to the number in front of it, so `1 / 2 mm` is `1 / (2 mm)`. Unit symbols are
//! also names (`width / mm` is a plain number), and unit, function and constant names are
//! reserved: a parameter cannot be called `mm`, `sin` or `pi` ([`is_reserved`]).
//!
//! Evaluation is deterministic across platforms: arithmetic is IEEE 754 and every
//! transcendental function goes through `libm`, never the platform C library.

use crate::units::{Dim, Quantity, Unit};
use std::fmt;

/// Maximum nesting depth accepted by the parser, so hostile input cannot overflow the stack.
const MAX_DEPTH: usize = 128;

/// A parsed expression.
#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    /// A non-negative number, optionally with a unit.
    Num {
        /// The literal value, in `unit` if present.
        value: f64,
        /// The unit written after the number.
        unit: Option<Unit>,
    },
    /// A parameter, unit or constant name.
    Ident(String),
    /// Negation.
    Neg(Box<Expr>),
    /// A binary operation.
    Bin {
        /// The operator.
        op: BinOp,
        /// Left operand.
        lhs: Box<Expr>,
        /// Right operand.
        rhs: Box<Expr>,
    },
    /// A function call.
    Call {
        /// The function.
        func: Func,
        /// Its arguments.
        args: Vec<Expr>,
    },
}

/// Binary operators.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    /// `+`
    Add,
    /// `-`
    Sub,
    /// `*`
    Mul,
    /// `/`
    Div,
    /// `^`
    Pow,
}

impl BinOp {
    fn symbol(self) -> &'static str {
        match self {
            BinOp::Add => "+",
            BinOp::Sub => "-",
            BinOp::Mul => "*",
            BinOp::Div => "/",
            BinOp::Pow => "^",
        }
    }
}

/// Built-in functions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum Func {
    Sin,
    Cos,
    Tan,
    Asin,
    Acos,
    Atan,
    Atan2,
    Sqrt,
    Abs,
    Min,
    Max,
    Floor,
    Ceil,
    Round,
    Exp,
    Ln,
    Log10,
}

impl Func {
    /// Every function.
    pub const ALL: [Func; 17] = [
        Func::Sin,
        Func::Cos,
        Func::Tan,
        Func::Asin,
        Func::Acos,
        Func::Atan,
        Func::Atan2,
        Func::Sqrt,
        Func::Abs,
        Func::Min,
        Func::Max,
        Func::Floor,
        Func::Ceil,
        Func::Round,
        Func::Exp,
        Func::Ln,
        Func::Log10,
    ];

    /// The name used in expressions.
    pub fn name(self) -> &'static str {
        match self {
            Func::Sin => "sin",
            Func::Cos => "cos",
            Func::Tan => "tan",
            Func::Asin => "asin",
            Func::Acos => "acos",
            Func::Atan => "atan",
            Func::Atan2 => "atan2",
            Func::Sqrt => "sqrt",
            Func::Abs => "abs",
            Func::Min => "min",
            Func::Max => "max",
            Func::Floor => "floor",
            Func::Ceil => "ceil",
            Func::Round => "round",
            Func::Exp => "exp",
            Func::Ln => "ln",
            Func::Log10 => "log10",
        }
    }

    /// Looks a function up by name.
    pub fn from_name(name: &str) -> Option<Func> {
        Func::ALL.into_iter().find(|f| f.name() == name)
    }

    /// Minimum and maximum number of arguments.
    pub fn arity(self) -> (usize, usize) {
        match self {
            Func::Atan2 => (2, 2),
            Func::Min | Func::Max => (1, usize::MAX),
            _ => (1, 1),
        }
    }
}

/// True if `name` is a unit symbol, a function name or a constant, and therefore cannot be
/// used as a parameter name.
pub fn is_reserved(name: &str) -> bool {
    name == "pi" || Unit::from_symbol(name).is_some() || Func::from_name(name).is_some()
}

/// True if `name` is syntactically a name: a letter or underscore, then letters, digits or
/// underscores (ASCII).
pub fn is_valid_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    matches!(bytes.next(), Some(b) if b.is_ascii_alphabetic() || b == b'_')
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// A syntax error, with the byte offset where it was found.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message} (at column {})", pos + 1)]
pub struct ParseError {
    /// Byte offset into the source text.
    pub pos: usize,
    /// What is wrong, in words a user can act on.
    pub message: String,
}

/// An evaluation error.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum EvalError {
    /// A name that is neither a parameter, a unit nor a constant.
    #[error("unknown name `{0}`")]
    UnknownName(String),
    /// Operands whose dimensions do not fit the operator.
    #[error("cannot apply `{op}` to {left} and {right}")]
    DimMismatch {
        /// The operator or function.
        op: &'static str,
        /// Dimension of the left operand.
        left: Dim,
        /// Dimension of the right operand.
        right: Dim,
    },
    /// A function argument with the wrong dimension.
    #[error("`{func}` needs {expected}, but got {found}")]
    BadArgument {
        /// The function.
        func: &'static str,
        /// What it accepts.
        expected: &'static str,
        /// What it got.
        found: Dim,
    },
    /// Division by zero.
    #[error("division by zero")]
    DivisionByZero,
    /// A value outside a function's domain, such as `sqrt(-1)`.
    #[error("`{func}` is not defined for {value}")]
    Domain {
        /// The function.
        func: &'static str,
        /// The offending value in base units.
        value: f64,
    },
    /// An exponent that is not allowed: a dimensioned exponent, or a non-integer exponent on a
    /// dimensioned base.
    #[error("exponent must be a plain number, and a whole number when the base has units")]
    BadExponent,
    /// The result overflowed or is not a number.
    #[error("the result is not a finite number")]
    NonFinite,
    /// The expression has a different dimension from the one the field needs.
    #[error("expected {expected}, but the expression is {found}")]
    Expected {
        /// What the field needs.
        expected: Dim,
        /// What the expression evaluates to.
        found: Dim,
    },
}

/// Where names are looked up during evaluation.
pub trait Scope {
    /// The value of parameter `name`, if it exists.
    fn get(&self, name: &str) -> Option<Quantity>;

    /// Why `name` has no value, if the scope knows (a dimension in a circle, a sketch that
    /// comes later in the tree). `None` means the name is simply unknown.
    fn why_missing(&self, _name: &str) -> Option<String> {
        None
    }

    /// How many base units a plain number means next to a quantity of dimension `dim` in a
    /// sum (`D1 - 20`). `None` (the default) keeps sums strict: `width + 3` is an error.
    /// Dimension equations answer with the document's unit, as SolidWorks does.
    fn plain_scale(&self, _dim: Dim) -> Option<f64> {
        None
    }
}

/// The text of an [`EvalError`], with the reason the scope gives for a name it knows to be
/// missing in place of "unknown name".
pub fn eval_message(error: &EvalError, scope: &dyn Scope) -> String {
    match error {
        EvalError::UnknownName(name) => {
            scope.why_missing(name).unwrap_or_else(|| error.to_string())
        }
        other => other.to_string(),
    }
}

/// A scope with no parameters.
pub struct EmptyScope;

impl Scope for EmptyScope {
    fn get(&self, _name: &str) -> Option<Quantity> {
        None
    }
}

impl<F: Fn(&str) -> Option<Quantity>> Scope for F {
    fn get(&self, name: &str) -> Option<Quantity> {
        self(name)
    }
}

// ---------------------------------------------------------------------------------------------
// Parsing

struct Parser<'a> {
    src: &'a str,
    pos: usize,
    depth: usize,
}

impl<'a> Parser<'a> {
    fn err<T>(&self, pos: usize, message: impl Into<String>) -> Result<T, ParseError> {
        Err(ParseError {
            pos,
            message: message.into(),
        })
    }

    fn skip_ws(&mut self) {
        let rest = &self.src[self.pos..];
        self.pos += rest.len() - rest.trim_start().len();
    }

    fn peek(&mut self) -> Option<u8> {
        self.skip_ws();
        self.src.as_bytes().get(self.pos).copied()
    }

    fn eat(&mut self, byte: u8) -> bool {
        if self.peek() == Some(byte) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn enter(&mut self) -> Result<(), ParseError> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return self.err(self.pos, "expression is nested too deeply");
        }
        Ok(())
    }

    fn expr(&mut self) -> Result<Expr, ParseError> {
        self.enter()?;
        let mut lhs = self.term()?;
        loop {
            let op = match self.peek() {
                Some(b'+') => BinOp::Add,
                Some(b'-') => BinOp::Sub,
                _ => break,
            };
            self.pos += 1;
            let rhs = self.term()?;
            lhs = Expr::Bin {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
        }
        self.depth -= 1;
        Ok(lhs)
    }

    fn term(&mut self) -> Result<Expr, ParseError> {
        let mut lhs = self.unary()?;
        loop {
            let op = match self.peek() {
                Some(b'*') => BinOp::Mul,
                Some(b'/') => BinOp::Div,
                _ => break,
            };
            self.pos += 1;
            let rhs = self.unary()?;
            lhs = Expr::Bin {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    fn unary(&mut self) -> Result<Expr, ParseError> {
        if self.eat(b'-') {
            self.enter()?;
            let inner = self.unary()?;
            self.depth -= 1;
            return Ok(Expr::Neg(Box::new(inner)));
        }
        let base = self.atom()?;
        if self.eat(b'^') {
            self.enter()?;
            let exp = self.unary()?;
            self.depth -= 1;
            return Ok(Expr::Bin {
                op: BinOp::Pow,
                lhs: Box::new(base),
                rhs: Box::new(exp),
            });
        }
        Ok(base)
    }

    fn name(&mut self) -> Option<&'a str> {
        self.skip_ws();
        let bytes = self.src.as_bytes();
        let start = self.pos;
        match bytes.get(start) {
            Some(b) if b.is_ascii_alphabetic() || *b == b'_' => {}
            _ => return None,
        }
        let mut end = start + 1;
        while bytes
            .get(end)
            .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_')
        {
            end += 1;
        }
        // `D1@Sketch1`: a dimension of another sketch.
        if bytes.get(end) == Some(&b'@')
            && matches!(bytes.get(end + 1), Some(b) if b.is_ascii_alphabetic() || *b == b'_')
        {
            end += 2;
            while bytes
                .get(end)
                .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_')
            {
                end += 1;
            }
        }
        self.pos = end;
        Some(&self.src[start..end])
    }

    /// A name in quotes, as `"D1@Base plate"`: everything up to the closing quote.
    fn quoted(&mut self) -> Result<Expr, ParseError> {
        let start = self.pos;
        let rest = &self.src[start + 1..];
        let Some(len) = rest.find('"') else {
            return self.err(start, "missing closing `\"`");
        };
        let name = &rest[..len];
        if name.trim().is_empty() {
            return self.err(start, "a quoted name cannot be empty");
        }
        self.pos = start + 1 + len + 1;
        Ok(Expr::Ident(name.to_owned()))
    }

    fn number(&mut self) -> Result<Expr, ParseError> {
        let bytes = self.src.as_bytes();
        let start = self.pos;
        let digits = |mut i: usize| {
            while bytes.get(i).is_some_and(u8::is_ascii_digit) {
                i += 1;
            }
            i
        };
        let mut end = digits(start);
        if bytes.get(end) == Some(&b'.') {
            end = digits(end + 1);
        }
        if matches!(bytes.get(end), Some(b'e' | b'E')) {
            // Only an exponent if digits follow; otherwise the `e` starts a name.
            let mut i = end + 1;
            if matches!(bytes.get(i), Some(b'+' | b'-')) {
                i += 1;
            }
            if bytes.get(i).is_some_and(u8::is_ascii_digit) {
                end = digits(i);
            }
        }
        let text = &self.src[start..end];
        let value: f64 = match text.parse() {
            Ok(v) => v,
            Err(_) => return self.err(start, format!("`{text}` is not a number")),
        };
        if !value.is_finite() {
            return self.err(start, format!("`{text}` is too large"));
        }
        self.pos = end;
        let unit_pos = {
            self.skip_ws();
            self.pos
        };
        let unit = match self.name() {
            None => None,
            Some(symbol) => match Unit::from_symbol(symbol) {
                Some(unit) => Some(unit),
                None => {
                    return self.err(
                        unit_pos,
                        format!("`{symbol}` is not a unit; write `*` to multiply by a parameter"),
                    );
                }
            },
        };
        Ok(Expr::Num { value, unit })
    }

    fn atom(&mut self) -> Result<Expr, ParseError> {
        let Some(next) = self.peek() else {
            return self.err(self.pos, "expression ends too early");
        };
        let start = self.pos;
        if next.is_ascii_digit() || next == b'.' {
            return self.number();
        }
        if next == b'"' {
            return self.quoted();
        }
        if next == b'(' {
            self.pos += 1;
            let inner = self.expr()?;
            if !self.eat(b')') {
                return self.err(self.pos, "missing `)`");
            }
            return Ok(inner);
        }
        let Some(name) = self.name() else {
            let found = self.src[start..].chars().next().unwrap_or(' ');
            return self.err(start, format!("unexpected `{found}`"));
        };
        let func = Func::from_name(name);
        if self.peek() != Some(b'(') {
            return match func {
                Some(_) => self.err(
                    self.pos,
                    format!("`{name}` is a function; write `{name}(...)`"),
                ),
                None => Ok(Expr::Ident(name.to_owned())),
            };
        }
        let Some(func) = func else {
            return self.err(start, format!("`{name}` is not a function"));
        };
        self.pos += 1;
        let mut args = vec![self.expr()?];
        while self.eat(b',') {
            args.push(self.expr()?);
        }
        if !self.eat(b')') {
            return self.err(self.pos, "missing `)`");
        }
        let (min, max) = func.arity();
        if args.len() < min || args.len() > max {
            let want = if max == usize::MAX {
                format!("at least {min}")
            } else {
                min.to_string()
            };
            return self.err(
                start,
                format!(
                    "`{name}` takes {want} argument(s), but {} were given",
                    args.len()
                ),
            );
        }
        Ok(Expr::Call { func, args })
    }
}

/// True for `name` or `name@name`, the forms that need no quotes.
fn plain_name(text: &str) -> bool {
    match text.split_once('@') {
        None => is_valid_name(text),
        Some((dimension, sketch)) => is_valid_name(dimension) && is_valid_name(sketch),
    }
}

/// A name as it is written in an expression: in quotes if it is not a plain identifier.
pub fn written_name(name: &str) -> String {
    if plain_name(name) {
        name.to_owned()
    } else {
        format!("\"{name}\"")
    }
}

/// The name of dimension `dimension` of sketch `sketch`, as scopes and expressions spell it.
pub fn dimension_key(dimension: &str, sketch: &str) -> String {
    format!("{dimension}@{sketch}")
}

/// Rewrites the names used in the expression text `src`. `change` gets each name as the
/// scope spells it (`D1`, `D1@Sketch1`, or the inside of a quoted name) and returns its
/// replacement, or `None` to leave it. The text is otherwise kept as it was typed. Returns
/// `None` if no name changed.
pub fn rewrite_names(src: &str, change: &dyn Fn(&str) -> Option<String>) -> Option<String> {
    let bytes = src.as_bytes();
    let mut out = String::with_capacity(src.len());
    let mut i = 0;
    let mut changed = false;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'"' {
            let Some(len) = src[i + 1..].find('"') else {
                break;
            };
            let name = &src[i + 1..i + 1 + len];
            let end = i + len + 2;
            match change(name) {
                Some(new) => {
                    out.push_str(&written_name(&new));
                    changed = true;
                }
                None => out.push_str(&src[i..end]),
            }
            i = end;
        } else if b.is_ascii_digit() || b == b'.' {
            // A number and the unit written against it: never a name.
            let mut end = i + 1;
            while bytes
                .get(end)
                .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'.')
            {
                end += 1;
            }
            out.push_str(&src[i..end]);
            i = end;
        } else if b.is_ascii_alphabetic() || b == b'_' {
            let word = |mut end: usize| {
                while bytes
                    .get(end)
                    .is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'_')
                {
                    end += 1;
                }
                end
            };
            let mut end = word(i + 1);
            if bytes.get(end) == Some(&b'@')
                && matches!(bytes.get(end + 1), Some(c) if c.is_ascii_alphabetic() || *c == b'_')
            {
                end = word(end + 2);
            }
            let name = &src[i..end];
            match change(name) {
                Some(new) => {
                    out.push_str(&written_name(&new));
                    changed = true;
                }
                None => out.push_str(name),
            }
            i = end;
        } else {
            let ch = src[i..].chars().next().unwrap_or(' ');
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    if i < bytes.len() {
        // An unclosed quote: leave the text alone.
        return None;
    }
    changed.then_some(out)
}

impl Expr {
    /// Parses an expression.
    pub fn parse(src: &str) -> Result<Expr, ParseError> {
        let mut p = Parser {
            src,
            pos: 0,
            depth: 0,
        };
        let expr = p.expr()?;
        if let Some(_extra) = p.peek() {
            let found = src[p.pos..].chars().next().unwrap_or(' ');
            return p.err(p.pos, format!("unexpected `{found}`"));
        }
        Ok(expr)
    }

    /// Every name used in the expression, in order of first appearance, without duplicates.
    /// Includes unit and constant names written as bare names.
    pub fn idents(&self) -> Vec<&str> {
        fn walk<'a>(e: &'a Expr, out: &mut Vec<&'a str>) {
            match e {
                Expr::Num { .. } => {}
                Expr::Ident(name) => {
                    if !out.contains(&name.as_str()) {
                        out.push(name);
                    }
                }
                Expr::Neg(inner) => walk(inner, out),
                Expr::Bin { lhs, rhs, .. } => {
                    walk(lhs, out);
                    walk(rhs, out);
                }
                Expr::Call { args, .. } => args.iter().for_each(|a| walk(a, out)),
            }
        }
        let mut out = Vec::new();
        walk(self, &mut out);
        out
    }

    /// Renames every use of `from` to `to`. Used when a parameter is renamed.
    pub fn rename(&mut self, from: &str, to: &str) {
        match self {
            Expr::Num { .. } => {}
            Expr::Ident(name) => {
                if name == from {
                    *name = to.to_owned();
                }
            }
            Expr::Neg(inner) => inner.rename(from, to),
            Expr::Bin { lhs, rhs, .. } => {
                lhs.rename(from, to);
                rhs.rename(from, to);
            }
            Expr::Call { args, .. } => args.iter_mut().for_each(|a| a.rename(from, to)),
        }
    }

    /// Evaluates the expression.
    pub fn eval(&self, scope: &dyn Scope) -> Result<Quantity, EvalError> {
        let q = match self {
            Expr::Num { value, unit } => match unit {
                Some(unit) => Quantity::of(*value, *unit),
                None => Quantity::number(*value),
            },
            Expr::Ident(name) => {
                if name == "pi" {
                    Quantity::number(std::f64::consts::PI)
                } else if let Some(unit) = Unit::from_symbol(name) {
                    Quantity::of(1.0, unit)
                } else {
                    scope
                        .get(name)
                        .ok_or_else(|| EvalError::UnknownName(name.clone()))?
                }
            }
            Expr::Neg(inner) => {
                let q = inner.eval(scope)?;
                Quantity {
                    value: -q.value,
                    dim: q.dim,
                }
            }
            Expr::Bin { op, lhs, rhs } => {
                let (mut a, mut b) = (lhs.eval(scope)?, rhs.eval(scope)?);
                // `D1 - 20`: in a sum a plain number takes the unit of the other side, as
                // in SolidWorks, where it means the document's unit.
                if matches!(op, BinOp::Add | BinOp::Sub) && a.dim != b.dim {
                    let plain = |q: &mut Quantity, other: Dim| {
                        if q.dim.is_none()
                            && (other == Dim::LENGTH || other == Dim::ANGLE)
                            && let Some(scale) = scope.plain_scale(other)
                        {
                            *q = Quantity {
                                value: q.value * scale,
                                dim: other,
                            };
                        }
                    };
                    let (da, db) = (a.dim, b.dim);
                    plain(&mut a, db);
                    plain(&mut b, da);
                }
                eval_bin(*op, a, b)?
            }
            Expr::Call { func, args } => {
                let args = args
                    .iter()
                    .map(|a| a.eval(scope))
                    .collect::<Result<Vec<_>, _>>()?;
                eval_call(*func, &args)?
            }
        };
        if q.value.is_finite() {
            Ok(q)
        } else {
            Err(EvalError::NonFinite)
        }
    }

    /// Evaluates the expression for a field that needs dimension `expected`.
    ///
    /// A plain number means millimetres in a length field and degrees in an angle field.
    /// [`Expr::eval_in`] is the same with the project's units.
    pub fn eval_as(&self, scope: &dyn Scope, expected: Dim) -> Result<Quantity, EvalError> {
        self.eval_in(scope, expected, None, None)
    }

    /// Evaluates the expression for a field that needs dimension `expected`.
    ///
    /// A plain number in a length field is `length` of those units, and in an angle field
    /// `angle` of those. `None` means millimetres and degrees, for a caller that has no
    /// project. A number that already has `expected` is unchanged, so `40 mm` is 40 mm in an
    /// inch project. Any other mismatch is an error.
    pub fn eval_in(
        &self,
        scope: &dyn Scope,
        expected: Dim,
        length: Option<Unit>,
        angle: Option<Unit>,
    ) -> Result<Quantity, EvalError> {
        plain_in(self.eval(scope)?, expected, length, angle)
    }
}

/// Reads `q` as `expected`. A plain number takes `length` or `angle`; `None` means
/// millimetres or degrees. A value that already has `expected` is unchanged.
pub fn plain_in(
    q: Quantity,
    expected: Dim,
    length: Option<Unit>,
    angle: Option<Unit>,
) -> Result<Quantity, EvalError> {
    if q.dim == expected {
        return Ok(q);
    }
    if !q.dim.is_none() {
        return Err(EvalError::Expected {
            expected,
            found: q.dim,
        });
    }
    let unit = match expected {
        Dim::LENGTH => length.unwrap_or(Unit::Mm),
        Dim::ANGLE => angle.unwrap_or(Unit::Deg),
        _ => {
            return Err(EvalError::Expected {
                expected,
                found: q.dim,
            });
        }
    };
    if unit.dim() != expected {
        return Err(EvalError::Expected {
            expected,
            found: unit.dim(),
        });
    }
    Ok(Quantity::of(q.value, unit))
}

fn eval_bin(op: BinOp, a: Quantity, b: Quantity) -> Result<Quantity, EvalError> {
    let mismatch = || EvalError::DimMismatch {
        op: op.symbol(),
        left: a.dim,
        right: b.dim,
    };
    Ok(match op {
        BinOp::Add | BinOp::Sub => {
            if a.dim != b.dim {
                return Err(mismatch());
            }
            let value = if op == BinOp::Add {
                a.value + b.value
            } else {
                a.value - b.value
            };
            Quantity { value, dim: a.dim }
        }
        BinOp::Mul => Quantity {
            value: a.value * b.value,
            dim: a.dim.mul(b.dim).ok_or_else(mismatch)?,
        },
        BinOp::Div => {
            if b.value == 0.0 {
                return Err(EvalError::DivisionByZero);
            }
            Quantity {
                value: a.value / b.value,
                dim: a.dim.div(b.dim).ok_or_else(mismatch)?,
            }
        }
        BinOp::Pow => {
            if !b.dim.is_none() {
                return Err(EvalError::BadExponent);
            }
            let dim = if a.dim.is_none() {
                Dim::NONE
            } else {
                let whole = b.value == libm::trunc(b.value) && b.value.abs() <= 16.0;
                if !whole {
                    return Err(EvalError::BadExponent);
                }
                a.dim.powi(b.value as i8).ok_or(EvalError::BadExponent)?
            };
            Quantity {
                value: libm::pow(a.value, b.value),
                dim,
            }
        }
    })
}

fn eval_call(func: Func, args: &[Quantity]) -> Result<Quantity, EvalError> {
    let name = func.name();
    let a = args[0];
    let plain = |q: Quantity| {
        if q.dim.is_none() {
            Ok(q.value)
        } else {
            Err(EvalError::BadArgument {
                func: name,
                expected: "a plain number",
                found: q.dim,
            })
        }
    };
    let angle = |q: Quantity| {
        if q.dim.is_none() || q.dim == Dim::ANGLE {
            Ok(q.value)
        } else {
            Err(EvalError::BadArgument {
                func: name,
                expected: "an angle",
                found: q.dim,
            })
        }
    };
    let domain = |ok: bool, value: f64| {
        if ok {
            Ok(())
        } else {
            Err(EvalError::Domain { func: name, value })
        }
    };
    Ok(match func {
        Func::Sin => Quantity::number(libm::sin(angle(a)?)),
        Func::Cos => Quantity::number(libm::cos(angle(a)?)),
        Func::Tan => Quantity::number(libm::tan(angle(a)?)),
        Func::Asin => {
            let x = plain(a)?;
            domain((-1.0..=1.0).contains(&x), x)?;
            Quantity::rad(libm::asin(x))
        }
        Func::Acos => {
            let x = plain(a)?;
            domain((-1.0..=1.0).contains(&x), x)?;
            Quantity::rad(libm::acos(x))
        }
        Func::Atan => Quantity::rad(libm::atan(plain(a)?)),
        Func::Atan2 => {
            let b = args[1];
            if a.dim != b.dim {
                return Err(EvalError::DimMismatch {
                    op: name,
                    left: a.dim,
                    right: b.dim,
                });
            }
            Quantity::rad(libm::atan2(a.value, b.value))
        }
        Func::Sqrt => {
            domain(a.value >= 0.0, a.value)?;
            let dim = a.dim.sqrt().ok_or(EvalError::BadArgument {
                func: name,
                expected: "a quantity with even powers of its units",
                found: a.dim,
            })?;
            Quantity {
                value: libm::sqrt(a.value),
                dim,
            }
        }
        Func::Abs => Quantity {
            value: a.value.abs(),
            dim: a.dim,
        },
        Func::Min | Func::Max => {
            let mut best = a;
            for q in &args[1..] {
                if q.dim != a.dim {
                    return Err(EvalError::DimMismatch {
                        op: name,
                        left: a.dim,
                        right: q.dim,
                    });
                }
                let better = if func == Func::Min {
                    q.value < best.value
                } else {
                    q.value > best.value
                };
                if better {
                    best = *q;
                }
            }
            best
        }
        Func::Floor => Quantity::number(libm::floor(plain(a)?)),
        Func::Ceil => Quantity::number(libm::ceil(plain(a)?)),
        Func::Round => Quantity::number(libm::round(plain(a)?)),
        Func::Exp => Quantity::number(libm::exp(plain(a)?)),
        Func::Ln => {
            let x = plain(a)?;
            domain(x > 0.0, x)?;
            Quantity::number(libm::log(x))
        }
        Func::Log10 => {
            let x = plain(a)?;
            domain(x > 0.0, x)?;
            Quantity::number(libm::log10(x))
        }
    })
}

// ---------------------------------------------------------------------------------------------
// Printing

impl Expr {
    /// Binding strength: 1 sum, 2 product, 3 negation, 4 power, 5 atom.
    fn prec(&self) -> u8 {
        match self {
            Expr::Bin {
                op: BinOp::Add | BinOp::Sub,
                ..
            } => 1,
            Expr::Bin {
                op: BinOp::Mul | BinOp::Div,
                ..
            } => 2,
            Expr::Neg(_) => 3,
            Expr::Bin { op: BinOp::Pow, .. } => 4,
            Expr::Num { .. } | Expr::Ident(_) | Expr::Call { .. } => 5,
        }
    }

    fn write(&self, f: &mut fmt::Formatter<'_>, min_prec: u8) -> fmt::Result {
        let parens = self.prec() < min_prec;
        if parens {
            f.write_str("(")?;
        }
        match self {
            Expr::Num { value, unit } => {
                write!(f, "{value}")?;
                if let Some(unit) = unit {
                    write!(f, " {}", unit.symbol())?;
                }
            }
            Expr::Ident(name) => f.write_str(&written_name(name))?,
            Expr::Neg(inner) => {
                f.write_str("-")?;
                inner.write(f, 3)?;
            }
            Expr::Bin { op, lhs, rhs } => {
                let (left, right) = match op {
                    BinOp::Add | BinOp::Sub => (1, 2),
                    BinOp::Mul | BinOp::Div => (2, 3),
                    BinOp::Pow => (5, 3),
                };
                lhs.write(f, left)?;
                if *op == BinOp::Pow {
                    f.write_str("^")?;
                } else {
                    write!(f, " {} ", op.symbol())?;
                }
                rhs.write(f, right)?;
            }
            Expr::Call { func, args } => {
                write!(f, "{}(", func.name())?;
                for (i, arg) in args.iter().enumerate() {
                    if i > 0 {
                        f.write_str(", ")?;
                    }
                    arg.write(f, 0)?;
                }
                f.write_str(")")?;
            }
        }
        if parens {
            f.write_str(")")?;
        }
        Ok(())
    }
}

/// Prints the canonical text form. `Expr::parse(&e.to_string()) == Ok(e)` for every expression
/// whose numbers are finite and non-negative (which is all the parser can produce).
impl fmt::Display for Expr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.write(f, 0)
    }
}
