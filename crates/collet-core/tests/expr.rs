//! Tests for the expression language and parameter tables.

use collet_core::expr::{BinOp, EmptyScope, Func, is_reserved, is_valid_name};
use collet_core::{Dim, EvalError, Expr, ParamError, Quantity, Unit, evaluate_table};
use proptest::prelude::*;

fn scope(name: &str) -> Option<Quantity> {
    match name {
        "width" => Some(Quantity::mm(40.0)),
        "height" => Some(Quantity::mm(20.0)),
        "n" => Some(Quantity::number(4.0)),
        "tilt" => Some(Quantity::deg(30.0)),
        _ => None,
    }
}

fn eval(src: &str) -> Result<Quantity, EvalError> {
    Expr::parse(src)
        .unwrap_or_else(|e| panic!("`{src}` should parse: {e}"))
        .eval(&scope)
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() <= 1e-12 * b.abs().max(1.0)
}

#[test]
fn lengths_and_parameters() {
    assert_eq!(eval("10 mm"), Ok(Quantity::mm(10.0)));
    assert_eq!(eval("width / 2 + 3 mm"), Ok(Quantity::mm(23.0)));
    assert_eq!(eval("1 in + 1 cm"), Ok(Quantity::mm(35.4)));
    assert_eq!(
        eval("width * height"),
        Ok(Quantity {
            value: 800.0,
            dim: Dim::AREA
        })
    );
    assert_eq!(eval("width / height"), Ok(Quantity::number(2.0)));
    assert_eq!(eval("width / mm"), Ok(Quantity::number(40.0)));
    assert_eq!(eval("-width"), Ok(Quantity::mm(-40.0)));
    assert_eq!(eval("n"), Ok(Quantity::number(4.0)));
}

#[test]
fn precedence_and_associativity() {
    assert_eq!(eval("2 + 3 * 4"), Ok(Quantity::number(14.0)));
    assert_eq!(eval("(2 + 3) * 4"), Ok(Quantity::number(20.0)));
    assert_eq!(eval("10 - 4 - 3"), Ok(Quantity::number(3.0)));
    assert_eq!(eval("24 / 4 / 3"), Ok(Quantity::number(2.0)));
    assert_eq!(eval("2 ^ 3 ^ 2"), Ok(Quantity::number(512.0)));
    assert_eq!(eval("-2 ^ 2"), Ok(Quantity::number(-4.0)));
    assert_eq!(eval("2 ^ -1"), Ok(Quantity::number(0.5)));
    assert_eq!(eval("2 * -3"), Ok(Quantity::number(-6.0)));
    // A unit binds to its number.
    assert_eq!(
        eval("1 / 2 mm"),
        Ok(Quantity {
            value: 0.5,
            dim: Dim {
                length: -1,
                ..Dim::NONE
            }
        })
    );
}

#[test]
fn numbers() {
    assert_eq!(eval("1.5e2"), Ok(Quantity::number(150.0)));
    assert_eq!(eval(".5"), Ok(Quantity::number(0.5)));
    assert_eq!(eval("2E-1"), Ok(Quantity::number(0.2)));
    assert!(Expr::parse("1e999").is_err());
    // `e` without digits is not an exponent, so this is "2" followed by a non-unit name.
    assert!(Expr::parse("2 e").is_err());
}

#[test]
fn angles_and_functions() {
    assert!(close(eval("sin(30 deg)").expect("ok").value, 0.5));
    assert!(close(eval("sin(tilt)").expect("ok").value, 0.5));
    assert!(close(eval("cos(pi)").expect("ok").value, -1.0));
    let a = eval("atan2(width, width)").expect("ok");
    assert_eq!(a.dim, Dim::ANGLE);
    assert!(close(a.in_unit(Unit::Deg).expect("angle"), 45.0));
    assert_eq!(eval("sqrt(width * width)"), Ok(Quantity::mm(40.0)));
    assert_eq!(eval("sqrt(3 mm ^ 2 + 4 mm ^ 2)"), Ok(Quantity::mm(5.0)));
    assert_eq!(eval("min(width, height, 5 mm)"), Ok(Quantity::mm(5.0)));
    assert_eq!(eval("max(width, height)"), Ok(Quantity::mm(40.0)));
    assert_eq!(eval("abs(-width)"), Ok(Quantity::mm(40.0)));
    assert_eq!(
        eval("floor(2.7) + ceil(2.1) + round(2.5)"),
        Ok(Quantity::number(8.0))
    );
    assert_eq!(
        eval("width ^ 2"),
        Ok(Quantity {
            value: 1600.0,
            dim: Dim::AREA
        })
    );
    assert!(close(eval("ln(exp(2))").expect("ok").value, 2.0));
    assert!(close(eval("log10(1000)").expect("ok").value, 3.0));
}

#[test]
fn dimension_errors_are_typed() {
    assert_eq!(
        eval("10 mm + 30 deg"),
        Err(EvalError::DimMismatch {
            op: "+",
            left: Dim::LENGTH,
            right: Dim::ANGLE
        })
    );
    assert!(matches!(
        eval("width + 3"),
        Err(EvalError::DimMismatch { .. })
    ));
    assert!(matches!(
        eval("sin(width)"),
        Err(EvalError::BadArgument { func: "sin", .. })
    ));
    assert!(matches!(
        eval("asin(tilt)"),
        Err(EvalError::BadArgument { .. })
    ));
    assert!(matches!(
        eval("sqrt(width ^ 3)"),
        Err(EvalError::BadArgument { .. })
    ));
    assert!(matches!(
        eval("min(width, tilt)"),
        Err(EvalError::DimMismatch { .. })
    ));
    assert_eq!(eval("width ^ 0.5"), Err(EvalError::BadExponent));
    assert_eq!(eval("2 ^ width"), Err(EvalError::BadExponent));
    assert_eq!(
        eval("floor(width)").map(|q| q.dim),
        Err(EvalError::BadArgument {
            func: "floor",
            expected: "a plain number",
            found: Dim::LENGTH,
        })
    );
}

#[test]
fn value_errors() {
    assert_eq!(eval("1 / 0"), Err(EvalError::DivisionByZero));
    assert_eq!(
        eval("width / (height - 20 mm)"),
        Err(EvalError::DivisionByZero)
    );
    assert!(matches!(
        eval("sqrt(-1)"),
        Err(EvalError::Domain { func: "sqrt", .. })
    ));
    assert!(matches!(eval("asin(2)"), Err(EvalError::Domain { .. })));
    assert!(matches!(eval("ln(0)"), Err(EvalError::Domain { .. })));
    assert_eq!(eval("1e300 * 1e300"), Err(EvalError::NonFinite));
    assert_eq!(
        eval("depth"),
        Err(EvalError::UnknownName("depth".to_owned()))
    );
}

#[test]
fn fields_accept_plain_numbers_in_default_units() {
    let e = |s: &str| Expr::parse(s).expect("parses");
    assert_eq!(e("10").eval_as(&scope, Dim::LENGTH), Ok(Quantity::mm(10.0)));
    assert_eq!(e("90").eval_as(&scope, Dim::ANGLE), Ok(Quantity::deg(90.0)));
    assert_eq!(
        e("width").eval_as(&scope, Dim::LENGTH),
        Ok(Quantity::mm(40.0))
    );
    assert_eq!(e("n").eval_as(&scope, Dim::NONE), Ok(Quantity::number(4.0)));
    assert_eq!(
        e("tilt").eval_as(&scope, Dim::LENGTH),
        Err(EvalError::Expected {
            expected: Dim::LENGTH,
            found: Dim::ANGLE
        })
    );
    assert!(e("width").eval_as(&scope, Dim::NONE).is_err());
}

#[test]
fn a_plain_number_uses_the_units_a_caller_passes() {
    let e = |s: &str| Expr::parse(s).expect("parses");
    // No units: millimetres and degrees, as eval_as.
    assert_eq!(
        e("2").eval_in(&scope, Dim::LENGTH, None, None),
        Ok(Quantity::mm(2.0))
    );
    assert_eq!(
        e("2").eval_in(&scope, Dim::LENGTH, Some(Unit::In), None),
        Ok(Quantity::mm(50.8))
    );
    // A value that already has a unit is not scaled again.
    assert_eq!(
        e("2 in").eval_in(&scope, Dim::LENGTH, Some(Unit::Mm), None),
        Ok(Quantity::mm(50.8))
    );
    assert_eq!(
        e("width").eval_in(&scope, Dim::LENGTH, Some(Unit::In), None),
        Ok(Quantity::mm(40.0))
    );
    assert_eq!(
        e("30").eval_in(&scope, Dim::ANGLE, None, Some(Unit::Rad)),
        Ok(Quantity::rad(30.0))
    );
    assert_eq!(
        e("30").eval_in(&scope, Dim::ANGLE, None, None),
        Ok(Quantity::deg(30.0))
    );
}

#[test]
fn syntax_errors_have_positions_and_helpful_text() {
    let err = |s: &str| Expr::parse(s).expect_err("should not parse");
    assert_eq!(err("").pos, 0);
    assert_eq!(err("2 +").pos, 3);
    assert_eq!(err("(2 + 3").pos, 6);
    assert_eq!(err("2 $ 3").pos, 2);
    assert_eq!(err("2 3").pos, 2);
    assert!(err("2 width").message.contains("not a unit"));
    assert!(err("sin").message.contains("function"));
    assert!(err("foo(1)").message.contains("not a function"));
    assert!(err("atan2(1)").message.contains("argument"));
    assert!(err("sin(1, 2)").message.contains("argument"));
    assert!(err("2 mm mm").pos > 0);
    let deep = "(".repeat(500) + "1" + &")".repeat(500);
    assert!(err(&deep).message.contains("nested"));
    let negs = "-".repeat(500) + "1";
    assert!(err(&negs).message.contains("nested"));
}

#[test]
fn names() {
    for reserved in ["mm", "deg", "sin", "pi", "K", "min"] {
        assert!(is_reserved(reserved), "{reserved}");
    }
    for free in ["width", "Mm", "m1", "_x", "pcd"] {
        assert!(!is_reserved(free), "{free}");
        assert!(is_valid_name(free), "{free}");
    }
    for bad in ["", "1a", "a-b", "a b", "é"] {
        assert!(!is_valid_name(bad), "{bad}");
    }
}

#[test]
fn idents_and_rename() {
    let mut e = Expr::parse("width / 2 + min(width, pcd) * 1 mm / mm").expect("parses");
    assert_eq!(e.idents(), vec!["width", "pcd", "mm"]);
    e.rename("width", "w");
    assert_eq!(e.to_string(), "w / 2 + min(w, pcd) * 1 mm / mm");
}

#[test]
fn canonical_printing() {
    for (src, printed) in [
        ("width/2+3mm", "width / 2 + 3 mm"),
        ("(a+b)*c", "(a + b) * c"),
        ("a-(b-c)", "a - (b - c)"),
        ("a-b-c", "a - b - c"),
        ("a/(b*c)", "a / (b * c)"),
        ("-(a*b)", "-(a * b)"),
        ("-a*b", "-a * b"),
        ("(-a)^2", "(-a)^2"),
        ("-a^2", "-a^2"),
        ("a^b^c", "a^b^c"),
        ("(a^b)^c", "(a^b)^c"),
        ("a^-b", "a^-b"),
        ("2*-3", "2 * -3"),
        ("atan2( a ,b )", "atan2(a, b)"),
        ("0.10", "0.1"),
        ("1e3 mm", "1000 mm"),
    ] {
        assert_eq!(
            Expr::parse(src).expect("parses").to_string(),
            printed,
            "{src}"
        );
    }
}

// --- parameter tables -------------------------------------------------------------------------

fn table(defs: &[(&str, &str)]) -> Vec<Result<Quantity, ParamError>> {
    let parsed: Vec<(&str, Expr)> = defs
        .iter()
        .map(|(n, s)| (*n, Expr::parse(s).expect("parses")))
        .collect();
    let refs: Vec<(&str, &Expr)> = parsed.iter().map(|(n, e)| (*n, e)).collect();
    evaluate_table(&refs, &scope)
}

#[test]
fn table_resolves_in_any_order() {
    let r = table(&[
        ("pcd", "flange_d - 15 mm"),
        ("flange_d", "60 mm"),
        ("half", "pcd / 2"),
    ]);
    assert_eq!(
        r,
        vec![
            Ok(Quantity::mm(45.0)),
            Ok(Quantity::mm(60.0)),
            Ok(Quantity::mm(22.5))
        ]
    );
}

#[test]
fn table_sees_and_shadows_the_outer_scope() {
    let r = table(&[("a", "width / 2"), ("height", "5 mm"), ("b", "height * 2")]);
    assert_eq!(
        r,
        vec![
            Ok(Quantity::mm(20.0)),
            Ok(Quantity::mm(5.0)),
            Ok(Quantity::mm(10.0))
        ]
    );
}

#[test]
fn table_reports_cycles_with_the_path() {
    let r = table(&[
        ("a", "b + 1 mm"),
        ("b", "c"),
        ("c", "a"),
        ("d", "a"),
        ("ok", "2 mm"),
    ]);
    let path = vec![
        "a".to_owned(),
        "b".to_owned(),
        "c".to_owned(),
        "a".to_owned(),
    ];
    for (i, entry) in r.iter().take(3).enumerate() {
        assert_eq!(
            entry,
            &Err(ParamError::Cycle { path: path.clone() }),
            "entry {i}"
        );
    }
    assert_eq!(
        r[3],
        Err(ParamError::DependsOn {
            name: "a".to_owned()
        })
    );
    assert_eq!(r[4], Ok(Quantity::mm(2.0)));
    let msg = r[0].clone().expect_err("cycle").to_string();
    assert!(msg.contains("a -> b -> c -> a"), "{msg}");
}

#[test]
fn table_self_reference_is_a_cycle() {
    let r = table(&[("a", "a + 1")]);
    assert_eq!(
        r[0],
        Err(ParamError::Cycle {
            path: vec!["a".to_owned(), "a".to_owned()]
        })
    );
}

#[test]
fn table_failures_are_local() {
    let r = table(&[
        ("bad", "1 mm + 1 deg"),
        ("uses", "bad * 2"),
        ("fine", "3 mm"),
        ("fine", "4"),
    ]);
    assert!(matches!(
        r[0],
        Err(ParamError::Eval(EvalError::DimMismatch { .. }))
    ));
    assert_eq!(
        r[1],
        Err(ParamError::DependsOn {
            name: "bad".to_owned()
        })
    );
    assert_eq!(r[2], Ok(Quantity::mm(3.0)));
    assert_eq!(
        r[3],
        Err(ParamError::Duplicate {
            name: "fine".to_owned()
        })
    );
}

// --- properties ------------------------------------------------------------------------------

fn arb_expr() -> impl Strategy<Value = Expr> {
    let unit = prop::option::of(prop::sample::select(Unit::ALL.to_vec()));
    let number = (
        any::<f64>().prop_filter("finite, non-negative", |v| {
            v.is_finite() && v.is_sign_positive()
        }),
        unit,
    )
        .prop_map(|(value, unit)| Expr::Num { value, unit });
    let small = (
        0u32..1000,
        prop::option::of(prop::sample::select(Unit::ALL.to_vec())),
    )
        .prop_map(|(v, unit)| Expr::Num {
            value: f64::from(v) / 8.0,
            unit,
        });
    let ident = prop::sample::select(vec!["width", "height", "n", "tilt", "pi", "mm", "e", "_x1"])
        .prop_map(|s| Expr::Ident(s.to_owned()));
    let leaf = prop_oneof![number, small, ident];
    leaf.prop_recursive(6, 48, 3, |inner| {
        let op = prop::sample::select(vec![
            BinOp::Add,
            BinOp::Sub,
            BinOp::Mul,
            BinOp::Div,
            BinOp::Pow,
        ]);
        prop_oneof![
            inner.clone().prop_map(|e| Expr::Neg(Box::new(e))),
            (op, inner.clone(), inner.clone()).prop_map(|(op, l, r)| Expr::Bin {
                op,
                lhs: Box::new(l),
                rhs: Box::new(r)
            }),
            (
                prop::sample::select(Func::ALL.to_vec()),
                prop::collection::vec(inner, 1..4)
            )
                .prop_map(|(func, mut args)| {
                    let (min, max) = func.arity();
                    while args.len() < min {
                        args.push(args[0].clone());
                    }
                    args.truncate(max.min(3));
                    Expr::Call { func, args }
                }),
        ]
    })
}

proptest! {
    /// Printing then parsing gives back the same tree.
    #[test]
    fn print_then_parse_is_identity(e in arb_expr()) {
        let text = e.to_string();
        prop_assert_eq!(Expr::parse(&text), Ok(e), "text: {}", text);
    }

    /// Evaluation never panics, never returns a non-finite value, and is repeatable.
    #[test]
    fn eval_is_total_and_deterministic(e in arb_expr()) {
        let first = e.eval(&scope);
        if let Ok(q) = &first {
            prop_assert!(q.value.is_finite());
        }
        prop_assert_eq!(first, e.eval(&scope));
    }

    /// The parser never panics on arbitrary text.
    #[test]
    fn parser_is_total(s in "\\PC{0,40}") {
        let _ = Expr::parse(&s);
    }

    /// The parser never panics on text made of the language's own characters.
    #[test]
    fn parser_is_total_on_plausible_input(s in "[0-9a-z_ .()+*/^,-]{0,40}") {
        if let Ok(e) = Expr::parse(&s) {
            let _ = e.eval(&EmptyScope);
        }
    }

    /// Sums keep the dimension, products add exponents.
    #[test]
    fn dimension_laws(a in 0.0f64..1e6, b in 0.0f64..1e6) {
        let s = |n: &str| match n { "a" => Some(Quantity::mm(a)), "b" => Some(Quantity::mm(b)), _ => None };
        let ev = |src: &str| Expr::parse(src).expect("parses").eval(&s).expect("evaluates");
        prop_assert_eq!(ev("a + b").dim, Dim::LENGTH);
        prop_assert_eq!(ev("a + b"), ev("b + a"));
        prop_assert_eq!(ev("a * b").dim, Dim::AREA);
        prop_assert_eq!(ev("a * b * a").dim, Dim::VOLUME);
        prop_assert_eq!(ev("sqrt(a * a)").dim, Dim::LENGTH);
    }
}

#[test]
fn a_dimension_of_another_sketch_is_one_name() {
    use collet_core::expr::{rewrite_names, written_name};
    let e = Expr::parse("D1@Sketch1 * 2 + \"D2@Base plate\"").expect("parses");
    assert_eq!(e.idents(), vec!["D1@Sketch1", "D2@Base plate"]);
    // Printing quotes only what needs it, and the text parses back to the same expression.
    assert_eq!(e.to_string(), "D1@Sketch1 * 2 + \"D2@Base plate\"");
    assert_eq!(Expr::parse(&e.to_string()), Ok(e));
    assert!(Expr::parse("D1@").is_err());
    assert!(Expr::parse("\"D1@x").is_err());
    assert_eq!(written_name("D1@Sketch 1"), "\"D1@Sketch 1\"");

    let change = |name: &str| (name == "D1@Sketch1").then(|| "D1@Base plate".to_owned());
    assert_eq!(
        rewrite_names("2*D1@Sketch1 +10mm- \"D1@Sketch1\"", &change),
        Some("2*\"D1@Base plate\" +10mm- \"D1@Base plate\"".to_owned())
    );
    assert_eq!(rewrite_names("D1 + 2e3", &change), None);
}
