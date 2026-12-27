//! The script engine against a recording modelling API: declarations, errors with the script's
//! own line numbers, determinism and the hostile-script suite.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use collet_core::{EntityId, FeatureId};
use collet_doc::{Feature, FeatureType, Selection};
use collet_rebuild::{
    BodyRef, BoolOp, Extent, FeatureError, FeatureKind, Freedom, ModelingApi, Plane, Selected,
    Sketch,
};
use collet_script::{LimitKind, Limits, Script, ScriptError};
use collet_sketch::{Entity, Region};
use serde_json::{Value, json};

/// Records every call. Lengths are read as `<number> mm`.
#[derive(Default)]
struct Recorder {
    log: Vec<String>,
}

impl ModelingApi for Recorder {
    fn length(&mut self, expr: &str) -> Result<f64, FeatureError> {
        self.log.push(format!("length {expr}"));
        expr.trim_end_matches(" mm")
            .parse()
            .map_err(|_| FeatureError::invalid(format!("`{expr}` is not a length")))
    }
    fn angle(&mut self, expr: &str) -> Result<f64, FeatureError> {
        self.length(expr)
    }
    fn number(&mut self, expr: &str) -> Result<f64, FeatureError> {
        self.length(expr)
    }
    fn sketch(&mut self, _: &FeatureId) -> Result<Arc<Sketch>, FeatureError> {
        Err(FeatureError::invalid("no sketches here"))
    }
    fn publish_sketch(&mut self, _: Plane, _: Vec<Entity>, _: Freedom) {}
    fn publish_space_sketch(&mut self, _: Vec<collet_sketch::space::Entity3>, _: Freedom) {}
    fn select(&mut self, _: &Selection) -> Result<Selected, FeatureError> {
        Ok(Selected::default())
    }
    fn plane_of(&mut self, _: (BodyRef, collet_rebuild::Entity)) -> Result<Plane, FeatureError> {
        Ok(Plane::XY)
    }
    fn shape_of(
        &mut self,
        _: (BodyRef, collet_rebuild::Entity),
    ) -> Result<collet_rebuild::ModelShape, FeatureError> {
        Ok(collet_rebuild::ModelShape::Other)
    }
    fn bodies(&self) -> Vec<BodyRef> {
        Vec::new()
    }
    fn extrude(
        &mut self,
        sketch: &Sketch,
        regions: &[Region],
        extent: Extent,
    ) -> Result<Vec<BodyRef>, FeatureError> {
        let ids: Vec<String> = sketch
            .entities
            .iter()
            .map(|e: &Entity| format!("{:?}", e))
            .collect();
        self.log.push(format!(
            "extrude {} regions {:?} extent {:?} {:?}",
            regions.len(),
            extent,
            sketch.plane,
            ids
        ));
        Ok(Vec::new())
    }
    fn revolve(
        &mut self,
        _: &Sketch,
        _: &[Region],
        _: [[f64; 2]; 2],
        _: Extent,
    ) -> Result<Vec<BodyRef>, FeatureError> {
        Ok(Vec::new())
    }
    fn boolean(
        &mut self,
        _: BoolOp,
        _: BodyRef,
        _: &[BodyRef],
    ) -> Result<Vec<BodyRef>, FeatureError> {
        Ok(Vec::new())
    }
    fn fillet(
        &mut self,
        _: &[(BodyRef, collet_rebuild::Entity)],
        _: f64,
    ) -> Result<(), FeatureError> {
        Ok(())
    }
    fn chamfer(
        &mut self,
        _: &[(BodyRef, collet_rebuild::Entity)],
        _: f64,
    ) -> Result<(), FeatureError> {
        Ok(())
    }
    fn import_step(&mut self, _: &str, _: &[String]) -> Result<Vec<BodyRef>, FeatureError> {
        Err(FeatureError::invalid("no import"))
    }
    fn add_body(&mut self, _: BodyRef) -> Result<(), FeatureError> {
        Ok(())
    }
    fn warn(&mut self, message: String) {
        self.log.push(format!("warn {message}"));
    }
}

fn feature(script: &Script, definition: Value) -> Feature {
    let Value::Object(definition) = definition else {
        panic!("object")
    };
    let mut f = Feature::new(
        FeatureType(script.type_name().to_owned()),
        "test",
        definition,
    );
    f.id = FeatureId::parse("f_test1").unwrap();
    f
}

fn load(source: &str) -> Result<Script, ScriptError> {
    Script::load("test", "script.ts", source, Limits::default())
}

fn build(source: &str, definition: Value) -> (Result<(), FeatureError>, Vec<String>) {
    build_with(source, definition, Limits::default())
}

fn build_with(
    source: &str,
    definition: Value,
    limits: Limits,
) -> (Result<(), FeatureError>, Vec<String>) {
    let script = Script::load("test", "script.ts", source, limits).unwrap();
    let f = feature(&script, definition);
    let mut api = Recorder::default();
    let result = script.build(&f, &mut api);
    (result, api.log)
}

/// A script whose `build` runs `body` with `ctx` and `p`.
fn with_body(body: &str) -> String {
    format!(
        r#"import {{ defineFeature, length }} from "collet";
export default defineFeature({{
  id: "probe",
  params: {{ size: length({{ default: "5 mm" }}) }},
  build(ctx, p) {{
    {body}
  }},
}});"#
    )
}

const COUNTERBORE: &str = r#"
import { defineFeature, length, enumOf, select } from "collet";

interface Hole { d: number; depth: number }

export default defineFeature({
  id: "counterbore",
  name: "Counterbore",
  group: "Holes",
  description: "A counterbored hole",
  params: {
    face: select.face({ label: "Face", optional: true }),
    diameter: length({ default: "6 mm", min: "1 mm", label: "Hole diameter" }),
    bore: length({ default: "10 mm", label: "Counterbore diameter" }),
    boreDepth: length({ default: "4 mm" }),
    side: enumOf(["through", "blind"], { default: "through" }),
  },
  build(ctx, p) {
    const hole: Hole = { d: p.diameter.mm, depth: 2 * p.boreDepth.mm };
    const sk = ctx.sketch(ctx.planeXY());
    sk.circle([0, 0], hole.d / 2, { id: "hole" });
    ctx.extrude(sk, { depth: hole.depth, op: "none" });
    ctx.warn(`bore ${p.bore.mm} sin ${Math.sin(1)}`);
  },
});
"#;

#[test]
fn reads_the_declaration_through_the_types() {
    let script = load(COUNTERBORE).unwrap();
    let d = script.definition();
    assert_eq!(
        (d.id.as_str(), d.name.as_str(), d.group.as_str()),
        ("counterbore", "Counterbore", "Holes")
    );
    assert_eq!(script.type_name(), "script/test/counterbore@1");
    let keys: Vec<_> = script.params().iter().map(|p| p.key.clone()).collect();
    assert_eq!(keys, ["face", "diameter", "bore", "boreDepth", "side"]);
    assert_eq!(script.params()[1].label, "Hole diameter");
}

#[test]
fn a_build_runs_twice_with_identical_calls() {
    let run = || {
        let (result, log) = build(
            &with_body(
                r#"const sk = ctx.sketch(ctx.planeXY());
               sk.polygon({ sides: 6, acrossFlats: p.size.mm * 2 });
               sk.circle([1, 2], 0.5);
               ctx.extrude(sk, { depth: p.size, op: "none" });
               ctx.warn(String(Math.sin(p.size) + Math.exp(1) + Math.pow(2, 0.5) + Math.cos(0.3)));"#,
            ),
            json!({}),
        );
        result.unwrap();
        log.join("\n")
    };
    let (a, b) = (run(), run());
    assert_eq!(a, b);
    assert!(a.contains("extrude 1 regions"), "{a}");
}

#[test]
fn errors_name_the_scripts_own_line() {
    // The type annotations and the interface are removed, so lines move in the JavaScript.
    let source = r#"import { defineFeature } from "collet";
interface A { x: number }
type B = { y: string };
export default defineFeature({
  id: "bad",
  params: {},
  build(ctx: any) {
    const a: A = { x: 1 };
    throw new Error("boom " + a.x);
  },
});
"#;
    let (result, _) = build(source, json!({}));
    let message = result.unwrap_err().message;
    assert!(message.starts_with("script.ts:9:"), "{message}");
    assert!(message.contains("boom 1"), "{message}");
}

#[test]
fn a_syntax_error_names_line_and_column() {
    let e = load("export default defineFeature({\n  id: \"x\",\n  build( {\n});\n").unwrap_err();
    let ScriptError::Syntax { line, .. } = e else {
        panic!("{e:?}")
    };
    assert!((3..=4).contains(&line), "{line}");
}

#[test]
fn a_script_without_a_feature_is_refused() {
    let e = load("export const x = 1;").unwrap_err();
    assert!(e.to_string().contains("defineFeature"), "{e}");
}

#[test]
fn parameters_are_checked_and_limited() {
    let script = load(COUNTERBORE).unwrap();
    let ok = script.check(
        json!({"face": [], "diameter": "5 mm"})
            .as_object()
            .unwrap()
            .clone(),
    );
    assert!(ok.is_ok(), "{ok:?}");
    assert!(
        script
            .check(json!({"nope": 1}).as_object().unwrap().clone())
            .is_err()
    );
    assert!(
        script
            .check(json!({"side": "sideways"}).as_object().unwrap().clone())
            .is_err()
    );
    let f = feature(&script, json!({"face": [], "diameter": "0.5 mm"}));
    let e = script.build(&f, &mut Recorder::default()).unwrap_err();
    assert!(e.message.contains("minimum"), "{}", e.message);
}

// ---- hostile scripts ---------------------------------------------------------------------

fn tight() -> Limits {
    Limits {
        max_steps: 200,
        ..Limits::default()
    }
}

fn stops(body: &str, limit: Limits, expected: LimitKind) {
    let source = with_body(body);
    let started = Instant::now();
    // A limit that trips while the script is being read stops `load`; one in `build` stops that.
    let error = match Script::load("test", "script.ts", &source, limit.clone()) {
        Err(e) => e,
        Ok(script) => {
            let f = feature(&script, json!({}));
            let e = script.build(&f, &mut Recorder::default()).unwrap_err();
            ScriptError::Definition(format!("{:?}|{}", e.kind, e.message))
        }
    };
    assert!(
        started.elapsed() < Duration::from_secs(60),
        "took {:?}",
        started.elapsed()
    );
    match error {
        ScriptError::Limit { limit, .. } => assert_eq!(limit, expected),
        other => {
            let text = other.to_string();
            let word = match expected {
                LimitKind::Steps => "step limit",
                LimitKind::Memory => "memory",
                LimitKind::Stack => "stack limit",
            };
            assert!(text.contains(word), "expected {expected:?}, got {text}");
        }
    }
}

#[test]
fn an_endless_loop_is_stopped_by_the_step_limit() {
    stops("while (true) {}", tight(), LimitKind::Steps);
    stops(
        "for (;;) { try { } catch (e) { } }",
        tight(),
        LimitKind::Steps,
    );
}

/// Work that never comes back to the script's own loop (round 7 review).
#[test]
fn a_backtracking_regular_expression_is_stopped() {
    stops(
        r#"/^(a+)+$/.test("a".repeat(64) + "b");"#,
        tight(),
        LimitKind::Steps,
    );
}

/// Promise jobs queued by a build never run (nothing can hang there), and a build that is
/// `async` is refused instead of losing the work behind its first `await`.
#[test]
fn promises_cannot_hang_and_an_async_build_is_refused() {
    let (result, _) = build(
        &with_body("const again = () => Promise.resolve().then(again); again();"),
        json!({}),
    );
    result.unwrap();
    let source = with_body("").replace("build(ctx, p) {", "async build(ctx, p) {");
    assert!(source.contains("async build"), "{source}");
    let (result, _) = build(&source, json!({}));
    let error = result.unwrap_err();
    assert!(error.message.contains("promise"), "{}", error.message);
}

#[test]
fn a_loop_inside_sort_is_stopped() {
    stops(
        "const a = []; for (let i = 0; i < 1e5; i++) a.push(i); for (;;) a.sort(() => 0);",
        tight(),
        LimitKind::Steps,
    );
}

#[test]
fn catching_cannot_beat_the_step_limit() {
    stops(
        "while (true) { try { while (true) {} } catch (e) {} }",
        tight(),
        LimitKind::Steps,
    );
}

#[test]
fn an_allocation_loop_is_stopped_by_the_memory_limit() {
    let limit = Limits {
        memory_bytes: 8 << 20,
        max_steps: 5_000_000,
        ..Limits::default()
    };
    stops(
        "const keep = []; while (true) keep.push(new Array(100000).fill(1));",
        limit,
        LimitKind::Memory,
    );
}

#[test]
fn runaway_recursion_is_stopped_by_the_stack_limit() {
    stops(
        "function f(n) { return f(n + 1) + 1; } f(0);",
        Limits::default(),
        LimitKind::Stack,
    );
}

#[test]
fn catching_the_stack_overflow_does_not_help() {
    stops(
        "function f(n) { return f(n + 1) + 1; } try { f(0); } catch (e) {} while (true) {}",
        tight(),
        LimitKind::Stack,
    );
}

/// A script may recurse as deeply as it could when the engine ran natively (about 350 calls).
#[test]
fn an_ordinary_recursion_fits() {
    let (result, _) = build(
        &with_body("const f = (n) => (n === 0 ? 0 : 1 + [n - 1].map(f)[0]); f(500);"),
        json!({}),
    );
    result.unwrap();
}

/// A built-in that loops on its own never counts a step. Fuel stops it.
#[test]
fn a_loop_inside_a_built_in_is_stopped() {
    stops(
        "Array.prototype.indexOf.call({ length: 2 ** 52 }, 1);",
        tight(),
        LimitKind::Steps,
    );
}

#[test]
fn limits_are_configurable() {
    // A modest loop passes under the default and fails under a tiny budget.
    let body = "let s = 0; for (let i = 0; i < 300000; i++) s += i;";
    let (ok, _) = build(&with_body(body), json!({}));
    ok.unwrap();
    let (cut, _) = build_with(
        &with_body(body),
        json!({}),
        Limits {
            max_steps: 2,
            ..Limits::default()
        },
    );
    assert!(cut.unwrap_err().message.contains("step limit"));
}

#[test]
fn a_flood_of_host_calls_is_stopped() {
    let limits = Limits {
        max_calls: 50,
        ..Limits::default()
    };
    let (result, _) = build_with(
        &with_body("for (let i = 0; i < 1000; i++) ctx.length(\"1 mm\");"),
        json!({}),
        limits,
    );
    let m = result.unwrap_err().message;
    assert!(m.contains("more than 50 calls"), "{m}");
}

/// Everything a script might look for. Nothing of it exists.
#[test]
fn the_global_scope_has_nothing_to_reach_out_with() {
    let (result, log) = build(
        &with_body(
            r#"const names = ["Date", "Performance", "performance", "require", "process", "fetch",
               "XMLHttpRequest", "WebSocket", "setTimeout", "setInterval", "setImmediate", "queueMicrotask",
               "console", "print", "std", "os", "WebAssembly", "Atomics", "SharedArrayBuffer", "Intl",
               "FinalizationRegistry", "WeakRef", "__host", "__math", "__run", "__describe", "module",
               "exports", "Deno", "Bun", "window", "document", "navigator", "scriptArgs", "eval"];
               ctx.warn(JSON.stringify(names.filter((n) => typeof globalThis[n] !== "undefined")));
               ctx.warn(typeof Math.random);"#,
        ),
        json!({}),
    );
    result.unwrap();
    assert_eq!(log.last().unwrap(), "warn undefined");
    assert_eq!(log[log.len() - 2], "warn []", "{log:?}");
}

fn throws(body: &str) {
    let source = with_body(&format!(
        "let threw = false; try {{ {body} }} catch (e) {{ threw = true; }} if (!threw) throw new Error(\"ESCAPED\");"
    ));
    let (result, _) = build(&source, json!({}));
    result.unwrap_or_else(|e| panic!("`{body}` did not throw: {}", e.message));
}

#[test]
fn time_and_randomness_do_not_exist() {
    throws("Date.now();");
    throws("new Date();");
    throws("Math.random();");
    throws("performance.now();");
    throws("crypto.getRandomValues(new Uint8Array(4));");
}

#[test]
fn nothing_can_be_required_fetched_or_imported() {
    throws("require(\"fs\");");
    throws("fetch(\"http://example.com\");");
    throws("process.exit(1);");
    throws("XMLHttpRequest;");
    throws("globalThis.fetch();");
}

#[test]
fn only_the_collet_module_can_be_imported() {
    let e = load("import fs from \"fs\";\nexport default fs.x;").unwrap_err();
    assert!(e.to_string().contains("collet"), "{e}");
    let e = load("import x from \"./other\";\nexport default x.y;").unwrap_err();
    assert!(e.to_string().contains("collet"), "{e}");
    // A dynamic import is refused the same way and cannot hang.
    let (r, _) = build(
        &with_body("import(\"fs\").then(() => {}, () => {});"),
        json!({}),
    );
    r.unwrap();
}

#[test]
fn dynamic_code_is_refused() {
    throws("eval(\"1 + 1\");");
    throws("new Function(\"return 1\")();");
    throws("Function(\"return this\")();");
    throws("(function () {}).constructor(\"return 1\")();");
    throws("(async function () {}).constructor(\"return 1\")();");
    throws("(function* () {}).constructor(\"return 1\")();");
    throws("Object.getPrototypeOf(async () => {}).constructor(\"x\")();");
    throws("globalThis.constructor.constructor(\"return process\")();");
}

#[test]
fn the_host_module_and_the_built_ins_cannot_be_changed() {
    let source = r#"import * as host from "collet";
import { defineFeature, length, select } from "collet";
function expectThrow(f: () => void, what: string) {
  let threw = false;
  try { f(); } catch (e) { threw = true; }
  if (!threw) throw new Error("NOT REFUSED: " + what);
}
expectThrow(() => { (host as any).defineFeature = () => 1; }, "module namespace");
expectThrow(() => { (select as any).face = () => 1; }, "select.face");
expectThrow(() => { (select as any).extra = 1; }, "select extra");
expectThrow(() => { (Object.prototype as any).polluted = 1; }, "Object.prototype");
expectThrow(() => { (Array.prototype as any).push = () => 0; }, "Array.prototype.push");
expectThrow(() => { (Function.prototype as any).call = 0; }, "Function.prototype.call");
expectThrow(() => { (String.prototype as any).trim = 0; }, "String.prototype");
expectThrow(() => { Math.sin = () => 0; }, "Math.sin");
expectThrow(() => { Object.defineProperty(Object.prototype, "x", { value: 1 }); }, "defineProperty");
expectThrow(() => { Object.setPrototypeOf(Object.prototype, {}); }, "setPrototypeOf");
expectThrow(() => { (JSON as any).parse = () => 0; }, "JSON.parse");
expectThrow(() => { (({}) as any).__proto__.polluted = 1; }, "__proto__");
expectThrow(() => { (length as any).extra = 1; }, "length()");
export default defineFeature({
  id: "frozen",
  params: {},
  build(ctx) { ctx.warn("fine " + ({} as any).polluted + " " + Math.sin(1)); },
});"#;
    let (result, log) = build(source, json!({}));
    result.unwrap();
    assert!(log[0].starts_with("warn fine undefined 0.84147"), "{log:?}");
}

#[test]
fn each_evaluation_starts_from_nothing() {
    // Whatever one run leaves on the global object is gone in the next.
    let source = with_body(
        "ctx.warn(String((globalThis as any).leak)); (globalThis as any).leak = (Number((globalThis as any).leak) || 0) + 1;",
    );
    let script = load(&source).unwrap();
    let f = feature(&script, json!({}));
    for _ in 0..3 {
        let mut api = Recorder::default();
        script.build(&f, &mut api).unwrap();
        assert_eq!(
            api.log.iter().find(|l| l.starts_with("warn")).unwrap(),
            "warn undefined"
        );
    }
}

#[test]
fn a_script_cannot_hand_the_host_nonsense() {
    for body in [
        "ctx.extrude({ plane: 1, entities: 2 }, { depth: 1 });",
        "ctx.extrude(ctx.sketch(ctx.planeXY()), { depth: NaN });",
        "ctx.extrude(ctx.sketch(ctx.planeXY()), { depth: 1, op: \"explode\" });",
        "ctx.boolean(\"cut\", { kind: \"body\", h: 99 }, []);",
        "ctx.fillet([{ kind: \"edge\", h: 7 }], 1);",
        "ctx.sketch(ctx.planeXY()).circle([0, 0], -1);",
        "ctx.sketch(ctx.planeXY()).line([0, \"x\"], [1, 1]);",
        "ctx.plane([0, 0, 0], [0, 0, 0], [0, 0, 1]);",
        "ctx.length(5 as any);",
        "ctx.sketch(ctx.planeXY()).circle([0, 0], 1, { id: \"Bad Id\" });",
    ] {
        let (result, _) = build(&with_body(body), json!({}));
        assert!(result.is_err(), "`{body}` was accepted");
    }
}

#[test]
fn a_sketch_made_in_a_script_extrudes_its_regions() {
    let (result, log) = build(
        &with_body(
            "const s = ctx.sketch(ctx.planeXY()); s.rect(10, 6); s.circle([0, 0], 1); ctx.extrude(s, { depth: p.size, direction: \"symmetric\", op: \"new\" });",
        ),
        json!({"size": "8 mm"}),
    );
    result.unwrap();
    let line = log.iter().find(|l| l.starts_with("extrude")).unwrap();
    // One face with a hole (even depth), swept 4 mm each way.
    assert!(
        line.contains("extrude 1 regions") && line.contains("from: -4.0, to: 4.0"),
        "{line}"
    );
    let _ = EntityId::parse("e_s1").unwrap();
}

// ---- The shipped type definitions say what the host does ---------------------------------

const DEFINITIONS: &str = include_str!("../collet.d.ts");
const PRELUDE: &str = include_str!("../src/prelude.js");

/// The method names declared between `start` and the next closing brace at the same level.
fn declared(section: &str) -> Vec<String> {
    let text = DEFINITIONS;
    let from = text.find(section).unwrap_or_else(|| panic!("no {section}"));
    let body = &text[from + section.len()..];
    let end = body.find("\n  }").unwrap();
    let mut names: Vec<String> = body[..end]
        .lines()
        .filter(|l| l.starts_with("    ") && !l.trim_start().starts_with("/**"))
        .filter_map(|l| {
            let name: String = l
                .trim_start()
                .trim_start_matches("readonly ")
                .chars()
                .take_while(|c| c.is_alphanumeric())
                .collect();
            (!name.is_empty()).then_some(name)
        })
        .collect();
    names.sort();
    names.dedup();
    names
}

#[test]
fn collet_d_ts_names_what_the_context_and_sketch_have() {
    for name in declared("export interface Context {") {
        let in_prelude =
            PRELUDE.contains(&format!("    {name}:")) || PRELUDE.contains(&format!("    {name}("));
        assert!(
            in_prelude,
            "collet.d.ts declares ctx.{name}, the host has none"
        );
    }
    for name in declared("export interface Sketch {") {
        if name == "plane" {
            continue;
        }
        assert!(
            PRELUDE.contains(&format!("  {name}(")),
            "collet.d.ts declares sketch.{name}, the host has none"
        );
    }
    // And the other way round: nothing the context offers is missing from the definitions.
    let context = declared("export interface Context {");
    let start = PRELUDE.find("function makeContext()").unwrap();
    let body = &PRELUDE[start..PRELUDE[start..].find("\n  };").unwrap() + start];
    for line in body.lines().skip(2) {
        if let Some(name) = line.strip_prefix("    ").and_then(|l| {
            let n: String = l.chars().take_while(|c| c.is_alphanumeric()).collect();
            (!n.is_empty() && (l[n.len()..].starts_with(':') || l[n.len()..].starts_with('(')))
                .then_some(n)
        }) {
            assert!(
                context.contains(&name),
                "the host offers ctx.{name}, collet.d.ts does not declare it"
            );
        }
    }
}
