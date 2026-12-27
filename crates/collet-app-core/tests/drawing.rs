//! Dimensions on a drawing view stay attached when the model changes (Block 8, task 20-0,
//! ADR-0058). The part is drawn, dimensions are attached the way a click would attach them,
//! stored as text, and read back after each of a series of model edits against closed forms.

use collet_app_core::{Actor, KernelChoice, Modeler, ProjectedView, Session, ViewSubject};
use collet_drawing::{Anchor, Dimension, Found, Options, Shape, Style, Unreadable};
use collet_kernel_api::shuffle::Shuffled;
use collet_kernel_api::{FlatCurve, View};
use serde_json::{Value, json};

const TOP: View = View {
    toward: [0.0, 0.0, 1.0],
    right: [1.0, 0.0, 0.0],
    faceted: false,
};
const FRONT: View = View {
    toward: [0.0, -1.0, 0.0],
    right: [1.0, 0.0, 0.0],
    faceted: false,
};

struct Part {
    session: Session,
    part: String,
    folder: std::path::PathBuf,
}

impl Drop for Part {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

impl Part {
    /// An empty part, on OpenCASCADE numbering its faces and edges in the order `seed` gives
    /// (0: its own). `None` without OpenCASCADE.
    fn new(name: &str, seed: u64) -> Option<Part> {
        // "part-" keeps these apart from the folders tests make for themselves below: two
        // tests that share a folder delete each other's files.
        let folder =
            std::env::temp_dir().join(format!("collet-drawing-part-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let mut session = Session::create(&folder, "Drawn").expect("creates");
        let kernel = KernelChoice::Occt.open()?;
        session.use_modeler(Modeler::on(if seed == 0 {
            kernel
        } else {
            Box::new(Shuffled::new(kernel, seed))
        }));
        let part = session
            .run(Actor::Cli, "part.create", json!({"name": "Drawn"}))
            .expect("creates")["id"]
            .as_str()
            .expect("an id")
            .to_owned();
        Some(Part {
            session,
            part,
            folder,
        })
    }

    fn run(&mut self, command: &str, mut params: Value) -> Value {
        params["part"] = json!(self.part);
        self.session.run(Actor::Cli, command, params).expect("runs")
    }

    fn create(&mut self, kind: &str, definition: Value) -> String {
        self.run(
            "feature.create",
            json!({"type": format!("builtin/{kind}"), "definition": definition}),
        )["id"]
            .as_str()
            .expect("an id")
            .to_owned()
    }

    fn set(&mut self, name: &str, expr: &str) {
        self.run("parameter.set", json!({"name": name, "expr": expr}));
    }

    fn view(&mut self, view: View) -> ProjectedView {
        let report = self.session.rebuild();
        let subject = ViewSubject::Part {
            part: self.part.parse().expect("a part id"),
            configuration: None,
        };
        let drawn = self.session.project(&subject, view).expect("projects");
        assert_eq!(drawn.model.bodies.len(), 1, "one body: {report:?}");
        assert_eq!(drawn.projection.untraced, 0, "every line has a source");
        drawn
    }
}

/// The closed outline through `corners`, ids `{prefix}0`, `{prefix}1`, ... joined up.
fn outline(prefix: &str, corners: &[[&str; 2]]) -> (Vec<Value>, Vec<Value>) {
    let n = corners.len();
    let mut lines = Vec::new();
    let mut joins = Vec::new();
    for i in 0..n {
        let number = |s: &str| s.parse::<f64>().expect("a number");
        let (a, b) = (corners[i], corners[(i + 1) % n]);
        lines.push(json!({"id": format!("{prefix}{i}"), "line": {
            "from": [number(a[0]), number(a[1])], "to": [number(b[0]), number(b[1])]}}));
        joins.push(json!({"id": format!("c_j{i}"), "coincident":
            [format!("{prefix}{i}.end"), format!("{prefix}{}.start", (i + 1) % n)]}));
    }
    (lines, joins)
}

/// A circle on `plane` whose centre and diameter are parameters.
fn circle(plane: &Value, id: &str, x: &str, y: &str, d: &str) -> Value {
    json!({
        "plane": plane,
        "entities": [{"id": id, "circle": {"center": [20, 15], "radius": 4}}],
        "dimensions": [
            {"id": "c_x", "distance": {"of": ["origin", format!("{id}.center")],
                                       "direction": "horizontal"}, "value": x},
            {"id": "c_y", "distance": {"of": ["origin", format!("{id}.center")],
                                       "direction": "vertical"}, "value": y},
            {"id": "c_d", "diameter": {"of": [id]}, "value": d},
        ],
    })
}

/// The one drawn line that is straight and runs between these two sheet points.
fn pick_line(body: &ProjectedView, a: [f64; 2], b: [f64; 2]) -> Anchor {
    let near = |p: [f64; 2], q: [f64; 2]| (p[0] - q[0]).hypot(p[1] - q[1]) < 1e-6;
    let found: Vec<usize> = (0..body.projection.curves.len())
        .filter(|i| {
            let curve = &body.projection.curves[*i];
            curve.visible
                && matches!(curve.curve, FlatCurve::Line { from, to }
                    if near(from, a) && near(to, b) || near(from, b) && near(to, a))
        })
        .collect();
    assert_eq!(found.len(), 1, "one visible line from {a:?} to {b:?}");
    body.lines(0)
        .expect("a body")
        .anchor_of(found[0])
        .expect("it has a name")
}

fn pick_circle(body: &ProjectedView, center: [f64; 2], radius: f64) -> Anchor {
    let found = (0..body.projection.curves.len()).find(|i| {
        let curve = &body.projection.curves[*i];
        curve.visible
            && matches!(curve.curve, FlatCurve::Arc { center: c, radius: r, .. }
                if (c[0] - center[0]).hypot(c[1] - center[1]) < 1e-6 && (r - radius).abs() < 1e-6)
    });
    let found = found.unwrap_or_else(|| panic!("a circle at {center:?}"));
    body.lines(0)
        .expect("a body")
        .anchor_of(found)
        .expect("it has a name")
}

fn value(body: &ProjectedView, dimension: &Dimension) -> Result<f64, Found> {
    body.lines(0)
        .expect("a body")
        .measure(dimension, &|f| body.model.bodies[0].presence(f))
        .map_err(|e| match e {
            Unreadable::Anchor(missing) => missing.1,
            other => panic!("the dimension cannot be read: {other:?}"),
        })
}

/// Stored in a drawing and read back.
fn stored(anchor: Anchor) -> Anchor {
    anchor.to_string().parse().expect("round trips")
}

fn close(a: Result<f64, Found>, b: f64, what: &str) {
    match a {
        Ok(a) => assert!((a - b).abs() < 1e-6, "{what}: {a} instead of {b}"),
        Err(e) => panic!("{what}: {e:?} instead of {b}"),
    }
}

/// The sizes of the drawn part, mirrored in its parameters.
#[derive(Clone, Copy)]
struct Sizes {
    width: f64,
    height: f64,
    thick: f64,
    hole_x: f64,
    hole_y: f64,
    hole: f64,
    boss_x: f64,
    boss: f64,
    rise: f64,
}

/// A dimension with its name, the view it is on and the closed form of its value.
type Checked = (&'static str, View, Dimension, fn(&Sizes) -> f64);

struct Plate {
    part: Part,
    base: String,
    cut: String,
    dims: Vec<Checked>,
    sizes: Sizes,
}

/// A plate with a through hole and a round boss, and the dimensions a shop drawing would put
/// on its top and front views.
fn plate(name: &str, seed: u64) -> Option<Plate> {
    let mut part = Part::new(name, seed)?;
    let sizes = Sizes {
        width: 60.0,
        height: 40.0,
        thick: 8.0,
        hole_x: 15.0,
        hole_y: 20.0,
        hole: 10.0,
        boss_x: 42.0,
        boss: 12.0,
        rise: 6.0,
    };
    for (name, size) in [
        ("width", sizes.width),
        ("height", sizes.height),
        ("thick", sizes.thick),
        ("hx", sizes.hole_x),
        ("hy", sizes.hole_y),
        ("hole", sizes.hole),
        ("bx", sizes.boss_x),
        ("boss", sizes.boss),
        ("rise", sizes.rise),
    ] {
        part.set(name, &format!("{size} mm"));
    }
    let (lines, mut joins) = outline("e_a", &[["0", "0"], ["60", "0"], ["60", "40"], ["0", "40"]]);
    for (i, kind) in ["horizontal", "vertical", "horizontal", "vertical"]
        .iter()
        .enumerate()
    {
        joins.push(json!({"id": format!("c_o{i}"), *kind: [format!("e_a{i}")]}));
    }
    for (id, direction) in [("c_px", "vertical"), ("c_py", "horizontal")] {
        joins.push(json!({"id": id, direction: ["origin", "e_a0.start"]}));
    }
    let sketch = part.create(
        "sketch",
        json!({"plane": {"datum": "XY"}, "entities": lines, "constraints": joins,
               "dimensions": [
                   {"id": "c_w", "distance": {"of": ["e_a0"]}, "value": "width"},
                   {"id": "c_h", "distance": {"of": ["e_a1"]}, "value": "height"}]}),
    );
    let base = part.create(
        "extrude",
        json!({"profile": {"sketch": sketch}, "depth": "thick"}),
    );
    let top = json!({"face": format!("{base}/cap-end")});
    let s_boss = part.create("sketch", circle(&top, "e_b", "bx", "hy", "boss"));
    part.create(
        "extrude",
        json!({"profile": {"sketch": s_boss}, "depth": "rise", "operation": "join"}),
    );
    let s_hole = part.create("sketch", circle(&top, "e_h", "hx", "hy", "hole"));
    let cut = part.create(
        "extrude",
        json!({"profile": {"sketch": s_hole}, "depth": "thick + 2 mm",
               "direction": "reverse", "operation": "cut"}),
    );

    let (w, h, t) = (sizes.width, sizes.height, sizes.thick);
    let above = part.view(TOP);
    let left = pick_line(&above, [0.0, 0.0], [0.0, h]);
    let right = pick_line(&above, [w, 0.0], [w, h]);
    let near = pick_line(&above, [0.0, 0.0], [w, 0.0]);
    let far = pick_line(&above, [0.0, h], [w, h]);
    let hole = pick_circle(&above, [15.0, 20.0], 5.0);
    let boss_circle = pick_circle(&above, [42.0, 20.0], 6.0);
    let Anchor::Edge(hole_edge) = hole.clone() else {
        panic!("the hole is an edge");
    };
    let Anchor::Edge(boss_edge) = boss_circle.clone() else {
        panic!("the boss is an edge");
    };
    let centre = Anchor::Centre(hole_edge);
    let boss_centre = Anchor::Centre(boss_edge);

    let front = part.view(FRONT);
    // The boss from the front: its two silhouettes.
    let side = |x: f64| pick_line(&front, [x, t], [x, t + sizes.rise]);
    let (boss_left, boss_right) = (side(36.0), side(48.0));
    assert!(matches!(boss_left, Anchor::Outline { .. }), "{boss_left}");
    assert_ne!(boss_left, boss_right);
    let bottom = pick_line(&front, [0.0, 0.0], [w, 0.0]);
    let topface = pick_line(&front, [0.0, t], [w, t]);
    let Anchor::Outline { face, .. } = boss_left.clone() else {
        unreachable!()
    };
    let axis = Anchor::Axis(face);

    let s = stored;
    use Dimension::{Diameter, Distance, Length};
    let dims: Vec<Checked> = vec![
        ("width", TOP, Distance(s(left.clone()), s(right)), |z| {
            z.width
        }),
        ("height", TOP, Distance(s(near.clone()), s(far)), |z| {
            z.height
        }),
        ("front edge", TOP, Length(s(near.clone())), |z| z.width),
        ("hole", TOP, Diameter(s(hole)), |z| z.hole),
        (
            "hole x",
            TOP,
            Distance(s(left.clone()), s(centre.clone())),
            |z| z.hole_x,
        ),
        ("hole y", TOP, Distance(s(near), s(centre.clone())), |z| {
            z.hole_y
        }),
        (
            "boss x",
            TOP,
            Distance(s(left), s(boss_centre.clone())),
            |z| z.boss_x,
        ),
        (
            "hole to boss",
            TOP,
            Distance(s(centre), s(boss_centre)),
            |z| (z.boss_x - z.hole_x).abs(),
        ),
        ("boss diameter", TOP, Diameter(s(boss_circle)), |z| z.boss),
        (
            "boss from the front",
            FRONT,
            Distance(s(boss_left), s(boss_right.clone())),
            |z| z.boss,
        ),
        ("thickness", FRONT, Distance(s(bottom), s(topface)), |z| {
            z.thick
        }),
        ("boss side", FRONT, Length(s(boss_right)), |z| z.rise),
        ("axis height", FRONT, Length(s(axis.clone())), |z| z.rise),
    ];
    Some(Plate {
        part,
        base,
        cut,
        dims,
        sizes,
    })
}

impl Plate {
    fn check(&mut self, step: &str) {
        let above = self.part.view(TOP);
        let front = self.part.view(FRONT);
        for (name, view, dimension, expected) in &self.dims {
            let body = if *view == TOP { &above } else { &front };
            close(
                value(body, dimension),
                expected(&self.sizes),
                &format!("{step}: {name}"),
            );
        }
    }

    fn dimension(&self, name: &str) -> (View, Dimension) {
        let found = self.dims.iter().find(|d| d.0 == name).expect("there");
        (found.1, found.2.clone())
    }
}

fn corner(base: &str, a: usize, b: usize) -> Value {
    json!({"edge": {"between": [format!("{base}/side/e_a{a}"), format!("{base}/side/e_a{b}")]}})
}

fn ten_edits(name: &str, seed: u64) {
    let Some(mut plate) = plate(name, seed) else {
        eprintln!("skipped: OpenCASCADE is not built in");
        return;
    };
    plate.check("as drawn");

    macro_rules! edit {
        ($field:ident, $param:literal, $to:literal) => {
            plate.sizes.$field = $to;
            plate.part.set($param, &format!("{} mm", $to));
            plate.check(concat!($param, " = ", stringify!($to)));
        };
    }
    edit!(width, "width", 90.0);
    edit!(height, "height", 55.0);
    edit!(thick, "thick", 12.0);
    edit!(hole_x, "hx", 20.0);
    edit!(hole, "hole", 7.0);
    edit!(boss, "boss", 16.0);
    edit!(rise, "rise", 9.0);
    edit!(boss_x, "bx", 60.0);
    // The hole moves past the middle and swaps places with the boss on the sheet.
    edit!(hole_x, "hx", 75.0);
    edit!(boss_x, "bx", 30.0);

    // Features that renumber the body and shorten lines.
    let base = plate.base.clone();
    plate.part.create(
        "fillet",
        json!({"edges": [corner(&base, 0, 1), corner(&base, 1, 2), corner(&base, 2, 3),
                         corner(&base, 3, 0)], "radius": "3 mm"}),
    );
    // The straight front edge is now shorter by two radii; the sides stay where they were.
    let (view, dimension) = plate.dimension("front edge");
    let body = plate.part.view(view);
    close(
        value(&body, &dimension),
        plate.sizes.width - 6.0,
        "filleted front edge",
    );
    plate.dims.retain(|d| d.0 != "front edge");
    plate.check("corners filleted");
}

#[test]
fn dimensions_follow_ten_edits_and_new_features() {
    ten_edits("edits", 0);
}

#[test]
fn a_kernel_that_numbers_differently_gives_the_same_dimensions() {
    ten_edits("renumbered", 7);
}

#[test]
fn a_removed_edge_is_lost_and_a_suppressed_one_waits() {
    let Some(mut plate) = plate("lost", 0) else {
        return;
    };
    let (view, hole) = plate.dimension("hole");
    let cut = plate.cut.clone();
    plate
        .part
        .run("feature.suppress", json!({"id": cut, "suppressed": true}));
    let body = plate.part.view(view);
    assert_eq!(value(&body, &hole), Err(Found::Suspended));
    plate
        .part
        .run("feature.suppress", json!({"id": cut, "suppressed": false}));
    plate.check("hole back");

    plate.part.run("feature.delete", json!({"id": cut}));
    let body = plate.part.view(view);
    for name in ["hole", "hole x", "hole y", "hole to boss"] {
        let (_, dimension) = plate.dimension(name);
        assert_eq!(value(&body, &dimension), Err(Found::Lost), "{name}");
    }
    let (_, width) = plate.dimension("width");
    close(value(&body, &width), 60.0, "width without the hole");
}

#[test]
fn an_edge_cut_in_two_still_measures_across_but_not_along() {
    let Some(mut plate) = plate("split", 0) else {
        return;
    };
    // A notch through the middle of the front side.
    let base = plate.base.clone();
    let (lines, joins) = outline(
        "e_n",
        &[["25", "-2"], ["35", "-2"], ["35", "5"], ["25", "5"]],
    );
    let notch = plate.part.create(
        "sketch",
        json!({"plane": {"face": format!("{base}/cap-end")}, "entities": lines,
               "constraints": joins}),
    );
    plate.part.create(
        "extrude",
        json!({"profile": {"sketch": notch}, "depth": "20 mm", "direction": "reverse",
               "operation": "cut"}),
    );
    let (view, height) = plate.dimension("height");
    let body = plate.part.view(view);
    close(value(&body, &height), 40.0, "height past the notch");
    let (_, length) = plate.dimension("front edge");
    // Two pieces with a gap: there is no one length to give.
    assert_eq!(value(&body, &length), Err(Found::Ambiguous));
}

#[test]
fn a_tilted_view_draws_circles_that_are_still_the_model_size() {
    let Some(mut plate) = plate("tilted", 0) else {
        return;
    };
    let (_, hole) = plate.dimension("hole");
    let iso = View {
        toward: [
            0.577_350_269_189_625_8,
            -0.577_350_269_189_625_8,
            0.577_350_269_189_625_8,
        ],
        right: [
            std::f64::consts::FRAC_1_SQRT_2,
            std::f64::consts::FRAC_1_SQRT_2,
            0.0,
        ],
        faceted: false,
    };
    let body = plate.part.view(iso);
    close(value(&body, &hole), 10.0, "hole in the isometric view");
    let (_, thickness) = plate.dimension("thickness");
    // Seen at a slant the thickness is foreshortened, as the view shows it.
    let shown = value(&body, &thickness).expect("two parallel lines");
    assert!(shown < 8.0 && shown > 4.0, "{shown}");
    let found = body
        .lines(0)
        .expect("a body")
        .find(hole.anchors()[0], &|f| body.model.bodies[0].presence(f));
    assert!(matches!(
        found,
        Found::Shown {
            shape: Shape::Circle { .. },
            ..
        }
    ));
}

#[test]
fn the_faceted_view_reads_the_same_dimensions() {
    let Some(mut plate) = plate("faceted", 0) else {
        return;
    };
    plate.part.set("width", "90 mm");
    plate.sizes.width = 90.0;
    // Attached on the exact view, read on the faceted one.
    for (_, view, _, _) in &mut plate.dims {
        view.faceted = true;
    }
    let (above, front) = (
        View {
            faceted: true,
            ..TOP
        },
        View {
            faceted: true,
            ..FRONT
        },
    );
    let (top, side) = (plate.part.view(above), plate.part.view(front));
    for (name, view, dimension, expected) in &plate.dims {
        let body = if *view == above { &top } else { &side };
        // A silhouette's length is not offered from a mesh.
        if *name == "boss side" {
            let read = body
                .lines(0)
                .expect("a body")
                .measure(dimension, &|f| body.model.bodies[0].presence(f));
            assert_eq!(read, Err(Unreadable::Approximate));
            continue;
        }
        close(value(body, dimension), expected(&plate.sizes), name);
    }
}

#[test]
fn a_silhouette_cut_by_a_slot_has_no_single_length() {
    let Some(mut part) = Part::new("slot", 0) else {
        return;
    };
    let round = part.create(
        "sketch",
        json!({"plane": {"datum": "XY"},
               "entities": [{"id": "e_c", "circle": {"center": [0, 0], "radius": 10}}]}),
    );
    part.create(
        "extrude",
        json!({"profile": {"sketch": round}, "depth": "40 mm"}),
    );
    let front = part.view(FRONT);
    let side = pick_line(&front, [10.0, 0.0], [10.0, 40.0]);
    let length = Dimension::Length(stored(side));
    close(value(&front, &length), 40.0, "the whole side");

    let (lines, joins) = outline(
        "e_s",
        &[["5", "15"], ["15", "15"], ["15", "25"], ["5", "25"]],
    );
    let slot = part.create(
        "sketch",
        json!({"plane": {"datum": "XZ"}, "entities": lines, "constraints": joins}),
    );
    part.create(
        "extrude",
        json!({"profile": {"sketch": slot}, "depth": "40 mm", "direction": "symmetric",
               "operation": "cut"}),
    );
    let front = part.view(FRONT);
    assert_eq!(value(&front, &length), Err(Found::Ambiguous));
}

/// A part file holding one 20 x 10 x `height` block with its corner on the origin.
fn block_file(file: &std::path::Path, height: &str) {
    let mut session = Session::create(file, "Block").expect("creates");
    session.use_modeler(Modeler::on(
        KernelChoice::Occt.open().expect("opened before"),
    ));
    let run = |session: &mut Session, command: &str, params: Value| {
        session.run(Actor::Cli, command, params).expect("runs")
    };
    let part = run(&mut session, "part.create", json!({"name": "Block"}))["id"].clone();
    let (lines, joins) = outline("e_a", &[["0", "0"], ["20", "0"], ["20", "10"], ["0", "10"]]);
    let sketch = run(
        &mut session,
        "feature.create",
        json!({"part": part, "type": "builtin/sketch", "definition":
            {"plane": {"datum": "XY"}, "entities": lines, "constraints": joins}}),
    )["id"]
        .clone();
    run(
        &mut session,
        "feature.create",
        json!({"part": part, "type": "builtin/extrude",
               "definition": {"profile": {"sketch": sketch}, "depth": height,
                              "operation": "new"}}),
    );
    session.save().expect("saves");
    session.close().expect("closes");
}

#[test]
fn components_of_an_assembly_hide_one_another_and_keep_their_names_where_they_stand() {
    if KernelChoice::Occt.open().is_none() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("collet-drawing-asm-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("makes");
    block_file(&dir.join("big.colletprt"), "5 mm");
    block_file(&dir.join("small.colletprt"), "2 mm");

    let mut session = Session::create(&dir.join("pair.colletasm"), "Pair").expect("creates");
    session.use_modeler(Modeler::on(
        KernelChoice::Occt.open().expect("opened before"),
    ));
    let assembly = session
        .bus()
        .committed()
        .project
        .assemblies()
        .next()
        .expect("an assembly")
        .id
        .clone();
    let mut insert = |file: &str, pose: Value| {
        session
            .run(
                Actor::Cli,
                "component.insert",
                json!({"assembly": assembly, "path": file, "pose": pose}),
            )
            .expect("inserts");
    };
    insert(
        "big.colletprt",
        json!({"position": [0.0, 0.0, 0.0], "rotation": [1.0, 0.0, 0.0, 0.0]}),
    );
    // Behind the big one, turned a quarter about Z: x 5..15, y 20..40, z 1..3.
    let half = std::f64::consts::FRAC_1_SQRT_2;
    insert(
        "small.colletprt",
        json!({"position": [15.0, 20.0, 1.0], "rotation": [half, 0.0, 0.0, half]}),
    );

    let drawn = session
        .project(&ViewSubject::Assembly(assembly.clone()), FRONT)
        .expect("projects");
    assert_eq!(drawn.model.bodies.len(), 2);
    assert_eq!(drawn.projection.untraced, 0);
    let of = |part: usize| {
        drawn
            .projection
            .curves
            .iter()
            .filter(move |c| c.part == part)
    };
    assert!(of(0).any(|c| c.visible));
    assert!(of(1).count() > 0);
    assert!(of(1).all(|c| !c.visible), "the big block is in front");

    // The small block's lines are named, and measured where it stands.
    let lines = drawn.lines(1).expect("a body");
    let width = (0..drawn.projection.curves.len())
        .filter(|i| {
            matches!(drawn.projection.curves[*i].curve, FlatCurve::Line { from, to }
                if (from[1] - 3.0).abs() < 1e-6 && (to[1] - 3.0).abs() < 1e-6)
        })
        .find_map(|i| lines.anchor_of(i))
        .expect("its top edge has a name");
    let read = lines
        .measure(&Dimension::Length(width), &|f| {
            drawn.model.bodies[1].presence(f)
        })
        .expect("reads");
    assert!((read - 10.0).abs() < 1e-6, "{read}");

    // Resting on top of the big one, seen from above: its four edges are what shows there.
    session
        .run(
            Actor::Cli,
            "component.insert",
            json!({"assembly": assembly, "path": "small.colletprt",
                   "pose": {"position": [0.0, 0.0, 5.0], "rotation": [1.0, 0.0, 0.0, 0.0]}}),
        )
        .expect("inserts");
    let above = session
        .project(&ViewSubject::Assembly(assembly), TOP)
        .expect("projects");
    let resting: f64 = above
        .draw(Options::default())
        .strokes
        .iter()
        .filter_map(|s| match s.curve {
            FlatCurve::Line { from, to } => Some((to[0] - from[0]).hypot(to[1] - from[1])),
            _ => None,
        })
        .sum();
    // The turned block behind draws 60 mm; the two that coincide draw 60 mm between them.
    assert!((resting - 120.0).abs() < 1e-6, "{resting}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_drawn_view_has_centre_marks_centre_lines_and_nothing_twice() {
    let Some(mut drawn) = plate("drawn", 0) else {
        return;
    };
    let top = drawn.part.view(TOP).draw(Options::default());
    assert_eq!(top.marks.len(), 2, "{:?}", top.marks);
    for (mark, expected) in top.marks.iter().zip([[15.0, 20.0, 5.0], [42.0, 20.0, 6.0]]) {
        let found = [mark.center[0], mark.center[1], mark.radius];
        assert!(
            found
                .iter()
                .zip(expected)
                .all(|(a, b)| (a - b).abs() < 1e-6),
            "{found:?}"
        );
    }
    assert!(top.axes.is_empty(), "{:?}", top.axes);
    let (low, high) = top.bounds().expect("lines");
    let found = [low[0], low[1], high[0] - 60.0, high[1] - 40.0];
    assert!(found.iter().all(|x| x.abs() < 1e-6), "{low:?} {high:?}");

    let front = drawn.part.view(FRONT);
    let with_hidden = front.draw(Options {
        hidden: true,
        ..Options::default()
    });
    assert!(with_hidden.marks.is_empty());
    let mut axes: Vec<[f64; 4]> = with_hidden
        .axes
        .iter()
        .map(|a| [a.from[0], a.from[1], a.to[0], a.to[1]])
        .collect();
    axes.sort_by(|a, b| a[0].total_cmp(&b[0]));
    assert_eq!(axes.len(), 2, "{axes:?}");
    for (found, expected) in axes
        .iter()
        .zip([[15.0, 0.0, 15.0, 8.0], [42.0, 8.0, 42.0, 14.0]])
    {
        assert!(
            found
                .iter()
                .zip(expected)
                .all(|(a, b)| (a - b).abs() < 1e-6),
            "{found:?}"
        );
    }
    // The bottom edge of the front face covers the three lines behind it: 60 mm in all.
    let along = |style: Style, y: f64| -> f64 {
        with_hidden
            .strokes
            .iter()
            .filter(|s| s.style == style)
            .filter_map(|s| match s.curve {
                FlatCurve::Line { from, to }
                    if (from[1] - y).abs() < 1e-6 && (to[1] - y).abs() < 1e-6 =>
                {
                    Some((to[0] - from[0]).abs())
                }
                _ => None,
            })
            .sum()
    };
    assert!((along(Style::Visible, 0.0) - 60.0).abs() < 1e-6);
    assert!(along(Style::Hidden, 0.0) < 1e-6);
    // The sides of the hole are hidden, and only shown when asked.
    let at_x = |drawn: &collet_drawing::Drawn, x: f64| {
        drawn.strokes.iter().any(|s| {
            matches!(s.curve, FlatCurve::Line { from, to }
                if (from[0] - x).abs() < 1e-6 && (to[0] - x).abs() < 1e-6)
        })
    };
    assert!(at_x(&with_hidden, 10.0) && at_x(&with_hidden, 20.0));
    let without = front.draw(Options::default());
    assert!(!at_x(&without, 10.0));
    assert!(without.strokes.iter().all(|s| s.style == Style::Visible));
}

#[test]
fn threads_are_drawn_as_the_drafting_symbol_without_being_modelled() {
    let Some(mut part) = Part::new("threads", 0) else {
        return;
    };
    let (lines, joins) = outline("e_a", &[["0", "0"], ["40", "0"], ["40", "30"], ["0", "30"]]);
    let sketch = part.create(
        "sketch",
        json!({"plane": {"datum": "XY"}, "entities": lines, "constraints": joins}),
    );
    let base = part.create(
        "extrude",
        json!({"profile": {"sketch": sketch}, "depth": "20 mm"}),
    );
    let top = json!({"face": format!("{base}/cap-end")});
    let points = part.create(
        "sketch",
        json!({"plane": top, "entities": [{"id": "e_p1", "point": {"at": [10.0, 15.0]}}]}),
    );
    // Blind, 15 deep, the thread modelled 12 deep.
    part.create(
        "hole",
        json!({"points": {"sketch": points}, "kind": "tapped", "size": "M10",
               "end": "blind", "depth": "15 mm", "thread": "yes", "thread_depth": "12 mm"}),
    );
    let boss = part.create("sketch", circle(&top, "e_b", "30", "15", "8"));
    let boss = part.create(
        "extrude",
        json!({"profile": {"sketch": boss}, "depth": "16 mm", "operation": "join"}),
    );
    // M8 for 10 mm down from the top of the boss.
    part.create(
        "thread",
        json!({"face": [{"face": format!("{boss}/side/e_b")}], "length": "10 mm",
               "flip": "yes"}),
    );

    let above = part.view(TOP);
    assert_eq!(above.model.threads.len(), 2, "{:?}", above.model.threads);
    assert!(
        above.projection.curves.len() < 40,
        "no helix was built: {}",
        above.projection.curves.len()
    );
    let thread = |inside: bool| {
        let found = above.model.threads.iter().find(|t| t.inside == inside);
        found.expect("one of each").clone()
    };
    let shaft = thread(false);
    let minor = 4.0 - 0.541_265_877_365_273_6 * 1.25;
    assert!((shaft.symbol - minor).abs() < 1e-6, "{}", shaft.symbol);
    assert!((shaft.start[2] - 36.0).abs() < 1e-6, "{:?}", shaft.start);
    assert!((shaft.end[2] - 26.0).abs() < 1e-6, "{:?}", shaft.end);
    let hole = thread(true);
    assert!(hole.inside && hole.stops);
    assert!(
        (hole.radius - 4.25).abs() < 1e-6,
        "tap drill {}",
        hole.radius
    );
    assert!((hole.symbol - 5.0).abs() < 1e-6, "M10 {}", hole.symbol);
    assert!(
        (hole.start[2] - 20.0).abs() < 1e-6,
        "from the top {:?}",
        hole.start
    );
    assert!((hole.end[2] - 8.0).abs() < 1e-6, "12 deep {:?}", hole.end);
    let dashed_circles: Vec<f64> = above
        .draw(Options::default())
        .strokes
        .iter()
        .filter(|s| s.source.is_none() && s.style == Style::Hidden)
        .filter_map(|s| match s.curve {
            FlatCurve::Arc { radius, sweep, .. } if sweep > 6.0 => Some(radius),
            _ => None,
        })
        .collect();
    assert_eq!(dashed_circles.len(), 2, "{dashed_circles:?}");

    // From the front the hole is only shown with hidden lines on.
    let front = part.view(FRONT);
    let symbols = |hidden: bool| {
        front
            .draw(Options {
                hidden,
                ..Options::default()
            })
            .strokes
            .iter()
            .filter(|s| s.source.is_none())
            .count()
    };
    // The shaft's two root lines and the line where its thread stops.
    assert_eq!(symbols(false), 3);
    // With the hole's two lines and end as well.
    assert_eq!(symbols(true), 6);
}

#[test]
fn views_made_off_the_calling_thread_are_the_same_and_the_newest_job_wins() {
    if KernelChoice::Occt.open().is_none() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("collet-drawing-worker-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("makes");
    let file = dir.join("block.colletprt");
    block_file(&file, "5 mm");
    let mut session = Session::open(&file).expect("opens");
    session.use_kernel(KernelChoice::Occt).expect("occt");
    let part = session
        .bus()
        .committed()
        .project
        .parts()
        .next()
        .expect("a part")
        .id
        .clone();
    let subject = ViewSubject::Part {
        part,
        configuration: None,
    };
    session
        .submit_drawing(&subject, vec![TOP])
        .expect("reads")
        .expect("a worker");
    let job = session
        .submit_drawing(&subject, vec![TOP, FRONT])
        .expect("reads")
        .expect("a worker");
    for index in 0..2 {
        let done = session.wait_drawing().expect("finishes");
        assert_eq!((done.job, done.index), (job, index));
        let made = done.view.expect("projects");
        let here = session.project(&subject, made.view).expect("projects");
        assert_eq!(
            made.draw(Options::default()).bounds(),
            here.draw(Options::default()).bounds()
        );
        assert_eq!(made.projection.curves.len(), here.projection.curves.len());
    }
    assert!(session.poll_drawing().is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_mirrored_through_hole_has_its_thread_at_the_mirrored_mouth() {
    let Some(mut part) = Part::new("mirrored-through", 0) else {
        return;
    };
    // Two 5 thick plates, 10 apart, joined at one side; on XZ, so the sketch is (x, z).
    let (lines, joins) = outline(
        "e_a",
        &[
            ["0", "0"],
            ["40", "0"],
            ["40", "5"],
            ["5", "5"],
            ["5", "15"],
            ["40", "15"],
            ["40", "20"],
            ["0", "20"],
        ],
    );
    let sketch = part.create(
        "sketch",
        json!({"plane": {"datum": "XZ"}, "entities": lines, "constraints": joins}),
    );
    part.create(
        "extrude",
        json!({"profile": {"sketch": sketch}, "end": "mid_plane", "depth": "30 mm"}),
    );
    let top = part.create(
        "plane",
        json!({"kind": "offset", "plane": [{"datum": "XY"}], "distance": "20 mm"}),
    );
    let points = part.create(
        "sketch",
        json!({"plane": {"plane": top}, "entities":
            [{"id": "e_p1", "point": {"at": [30.0, 0.0]}}]}),
    );
    // Through the top plate and no further, with a thread shorter than the plate.
    let hole = part.create(
        "hole",
        json!({"points": {"sketch": points}, "kind": "tapped", "size": "M6",
               "end": "blind", "depth": "8 mm", "thread_depth": "3 mm"}),
    );
    let middle = part.create(
        "plane",
        json!({"kind": "offset", "plane": [{"datum": "XY"}], "distance": "10 mm"}),
    );
    part.create("mirror", json!({"seed": hole, "plane": {"plane": middle}}));
    let front = part.view(FRONT);
    let mut ends: Vec<[f64; 2]> = front
        .model
        .threads
        .iter()
        .map(|t| [t.start[2], t.end[2]])
        .collect();
    ends.sort_by(|a, b| a.partial_cmp(b).expect("numbers"));
    assert_eq!(ends.len(), 2, "{ends:?}");
    for (found, expected) in ends.iter().zip([[0.0, 3.0], [20.0, 17.0]]) {
        assert!(
            (found[0] - expected[0]).abs() < 1e-6 && (found[1] - expected[1]).abs() < 1e-6,
            "{ends:?}"
        );
    }
}

#[test]
fn a_mirrored_or_overridden_tapped_hole_keeps_its_thread_at_the_mouth() {
    let Some(mut part) = Part::new("mirrored", 0) else {
        return;
    };
    let (lines, joins) = outline("e_a", &[["0", "0"], ["40", "0"], ["40", "30"], ["0", "30"]]);
    let sketch = part.create(
        "sketch",
        json!({"plane": {"datum": "XY"}, "entities": lines, "constraints": joins}),
    );
    let base = part.create(
        "extrude",
        json!({"profile": {"sketch": sketch}, "depth": "20 mm"}),
    );
    let top = json!({"face": format!("{base}/cap-end")});
    let points = part.create(
        "sketch",
        json!({"plane": top, "entities": [
            {"id": "e_p1", "point": {"at": [10.0, 15.0]}},
            {"id": "e_p2", "point": {"at": [30.0, 15.0]}}]}),
    );
    // Blind, 8 deep, with a shorter thread in the second.
    let hole = part.create(
        "hole",
        json!({"points": {"sketch": points}, "kind": "tapped", "size": "M6",
               "end": "blind", "depth": "8 mm",
               "overrides": {"e_p2": {"thread_depth": "3 mm"}}}),
    );
    let middle = part
        .run(
            "feature.create",
            json!({"type": "builtin/plane",
                   "definition": {"kind": "offset", "plane": [{"datum": "XY"}], "distance": "10 mm"}}),
        )["id"]
        .clone();
    part.create("mirror", json!({"seed": hole, "plane": {"plane": middle}}));

    let front = part.view(FRONT);
    let mut ends: Vec<[f64; 3]> = front
        .model
        .threads
        .iter()
        .map(|t| [t.start[0], t.start[2], t.end[2]])
        .collect();
    ends.sort_by(|a, b| a.partial_cmp(b).expect("numbers"));
    // Pitch 1: the whole thread stops one short of the bottom.
    let expected = [
        [10.0, 0.0, 7.0],
        [10.0, 20.0, 13.0],
        [30.0, 0.0, 3.0],
        [30.0, 20.0, 17.0],
    ];
    assert_eq!(ends.len(), 4, "{ends:?}");
    for (found, expected) in ends.iter().zip(expected) {
        assert!(
            found
                .iter()
                .zip(expected)
                .all(|(a, b)| (a - b).abs() < 1e-6),
            "{ends:?}"
        );
    }
}

#[test]
fn the_views_of_a_sheet_are_made_from_a_linked_part_file() {
    if KernelChoice::Occt.open().is_none() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("collet-drawing-sheet-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("makes");
    block_file(&dir.join("block.colletprt"), "5 mm");
    let mut session = Session::create(&dir.join("drawn"), "Drawn").expect("creates");
    session.use_kernel(KernelChoice::Occt).expect("occt");
    let run = |session: &mut Session, command: &str, params: Value| {
        session
            .run(Actor::Cli, command, params)
            .unwrap_or_else(|e| panic!("{command}: {e}"))
    };
    let made = run(
        &mut session,
        "drawing.create",
        json!({"name": "D", "model": {"path": dir.join("block.colletprt")}}),
    );
    let (drawing, sheet) = (made["id"].clone(), made["sheet"].clone());
    let standard = run(
        &mut session,
        "view.add_standard",
        json!({"drawing": drawing, "sheet": sheet, "position": [60, 60]}),
    );
    let (drawing_id, sheet_id) = (
        drawing.as_str().expect("id").parse().expect("id"),
        sheet.as_str().expect("id").parse().expect("id"),
    );
    let (job, infos) = session
        .submit_sheet(&drawing_id, &sheet_id)
        .expect("reads")
        .expect("a worker");
    assert_eq!(infos.len(), 3);
    let mut sizes = [None; 3];
    let mut front_lines = None;
    for _ in 0..3 {
        let done = session.wait_drawing().expect("finishes");
        assert_eq!(done.job, job);
        let view = done.view.expect("projects");
        let (low, high) = view
            .draw(infos[done.index].options)
            .bounds()
            .expect("lines");
        sizes[done.index] = Some([high[0] - low[0], high[1] - low[1]]);
        if infos[done.index].id.to_string() == standard["front"].as_str().expect("id") {
            front_lines = Some(view);
        }
    }
    let close = |a: Option<[f64; 2]>, b: [f64; 2]| {
        let a = a.expect("made");
        assert!(
            (a[0] - b[0]).abs() < 1e-6 && (a[1] - b[1]).abs() < 1e-6,
            "{a:?} {b:?}"
        );
    };
    // Front, top and right of a 20 x 10 x 5 block.
    close(sizes[0], [20.0, 5.0]);
    close(sizes[1], [20.0, 10.0]);
    close(sizes[2], [10.0, 5.0]);

    let front_lines = front_lines.expect("the front view");
    let lines = front_lines.lines(0).expect("a body");
    let bottom = (0..front_lines.projection.curves.len())
        .filter(|i| {
            matches!(front_lines.projection.curves[*i].curve, FlatCurve::Line { from, to }
                if from[1].abs() < 1e-6 && to[1].abs() < 1e-6)
        })
        .find_map(|i| lines.anchor_of(i))
        .expect("the bottom edge has a name");
    let key = &front_lines.model.bodies[0].body.key;
    run(
        &mut session,
        "view.add",
        json!({"drawing": drawing, "sheet": sheet, "position": [60, 150],
               "kind": {"kind": "auxiliary", "from": standard["front"],
                        "edge": {"body": {"feature": key.feature, "slot": key.slot},
                                 "anchor": bottom.to_string()}}}),
    );
    let (_, infos) = session
        .submit_sheet(&drawing_id, &sheet_id)
        .expect("reads")
        .expect("a worker");
    assert_eq!(infos.len(), 4);
    let mut auxiliary = None;
    let mut placed_by = None;
    for _ in 0..4 {
        let done = session.wait_drawing().expect("finishes");
        if done.index == 3 {
            let view = done.view.expect("projects");
            placed_by = view.uncut;
            auxiliary = view
                .draw(Options::default())
                .bounds()
                .map(|(low, high)| [high[0] - low[0], high[1] - low[1]]);
        }
    }
    // Above a level edge, it is the top view.
    close(auxiliary, [20.0, 10.0]);
    // It is placed by a box whose middle is the front view's across the edge.
    let (low, high) = front_lines
        .draw(Options::default())
        .bounds()
        .expect("lines");
    let (l, h) = placed_by.expect("a box");
    assert!(((l[0] + h[0]) - (low[0] + high[0])).abs() < 1e-6);

    // A view at its own scale says so under it; one at the sheet's does not.
    run(
        &mut session,
        "view.set",
        json!({"drawing": drawing, "view": standard["right"], "scale": [2, 1]}),
    );
    let (_, infos) = session
        .submit_sheet(&drawing_id, &sheet_id)
        .expect("reads")
        .expect("a worker");
    for _ in 0..infos.len() {
        let info = &infos[session.wait_drawing().expect("finishes").index];
        let own = info.id.to_string() == standard["right"].as_str().expect("id");
        assert_eq!(info.caption.as_deref(), own.then_some("SCALE 2 : 1"));
    }
    run(
        &mut session,
        "view.set",
        json!({"drawing": drawing, "view": standard["right"], "scale": null}),
    );

    // A detail of the front view's left corner, and a span taken out of that view.
    let detail = run(
        &mut session,
        "view.add",
        json!({"drawing": drawing, "sheet": sheet, "position": [150, 150],
               "kind": {"kind": "detail", "from": standard["front"], "centre": [0, 0],
                        "radius": 3}}),
    );
    run(
        &mut session,
        "view.set",
        json!({"drawing": drawing, "view": standard["front"],
               "breaks": [{"runs": "vertical", "from": 5, "to": 15}]}),
    );
    let (_, infos) = session
        .submit_sheet(&drawing_id, &sheet_id)
        .expect("reads")
        .expect("a worker");
    for _ in 0..infos.len() {
        let done = session.wait_drawing().expect("finishes");
        let info = &infos[done.index];
        let drawn = info.draw(&done.view.expect("projects"));
        let (low, high) = drawn.bounds().expect("lines");
        let size = [high[0] - low[0], high[1] - low[1]];
        if info.id.to_string() == detail["id"].as_str().expect("id") {
            close(Some(size), [3.0, 3.0]);
            assert_eq!(drawn.thin.len(), 1, "its circle");
            assert!(
                info.caption
                    .as_deref()
                    .is_some_and(|c| c.starts_with("DETAIL A"))
            );
        } else if info.id.to_string() == standard["front"].as_str().expect("id") {
            let gap = 8.0 * f64::from(info.scale.1) / f64::from(info.scale.0);
            close(Some(size), [10.0 + gap, 5.0]);
            // The detail's circle and a break line each side of the gap.
            assert_eq!(info.callouts.len(), 1);
            assert!(drawn.thin.len() >= 3);
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The area a view's section lining fills, from its length and spacing.
fn lined(drawn: &collet_drawing::Drawn, spacing: f64) -> f64 {
    drawn
        .hatch
        .iter()
        .map(|h| (h.to[0] - h.from[0]).hypot(h.to[1] - h.from[1]))
        .sum::<f64>()
        * spacing
}

#[test]
fn section_and_broken_out_views_cut_the_model_and_line_the_cut_faces() {
    if KernelChoice::Occt.open().is_none() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("collet-drawing-cut-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("makes");
    // 20 along X, 10 along Y, 30 up.
    block_file(&dir.join("block.colletprt"), "30 mm");
    let mut session = Session::create(&dir.join("drawn"), "Drawn").expect("creates");
    session.use_kernel(KernelChoice::Occt).expect("occt");
    let run = |session: &mut Session, command: &str, params: Value| {
        session
            .run(Actor::Cli, command, params)
            .unwrap_or_else(|e| panic!("{command}: {e}"))
    };
    let made = run(
        &mut session,
        "drawing.create",
        json!({"name": "D", "model": {"path": dir.join("block.colletprt")}}),
    );
    let (drawing, sheet) = (made["id"].clone(), made["sheet"].clone());
    let add = |session: &mut Session, kind: Value| {
        run(
            session,
            "view.add",
            json!({"drawing": drawing, "sheet": sheet, "position": [100, 100], "kind": kind}),
        )["id"]
            .as_str()
            .expect("an id")
            .to_owned()
    };
    let front = add(
        &mut session,
        json!({"kind": "named", "orientation": "front"}),
    );
    // Level across the front view at a third of its height: a 20 x 10 face.
    let full = add(
        &mut session,
        json!({"kind": "section", "from": front, "line": [[-5, 10], [25, 10]]}),
    );
    // Down the middle from the top to half height, then out to the right.
    let half = add(
        &mut session,
        json!({"kind": "section", "from": front,
               "line": [[10, 35], [10, 15], [25, 15]]}),
    );
    // The same with its second leg on the side that is not seen from.
    let wrong = add(
        &mut session,
        json!({"kind": "section", "from": front,
               "line": [[10, 35], [10, 15], [-5, 15]]}),
    );
    // A level line that runs far past the part still cuts all of it.
    let long = add(
        &mut session,
        json!({"kind": "section", "from": front, "line": [[-5, 10], [400, 10]]}),
    );
    let broken = add(
        &mut session,
        json!({"kind": "named", "orientation": "front"}),
    );
    run(
        &mut session,
        "view.set",
        json!({"drawing": drawing, "view": broken,
               "broken_out": [{"outline": [[2, 3], [8, 3], [8, 9], [2, 9]], "depth": 4}]}),
    );
    let (drawing_id, sheet_id) = (
        drawing.as_str().expect("id").parse().expect("id"),
        sheet.as_str().expect("id").parse().expect("id"),
    );
    let (_, infos) = session
        .submit_sheet(&drawing_id, &sheet_id)
        .expect("reads")
        .expect("a worker");
    let mut seen = 0;
    for _ in 0..infos.len() {
        let done = session.wait_drawing().expect("finishes");
        let info = &infos[done.index];
        let id = info.id.to_string();
        if id == wrong {
            let why = done.view.expect_err("refused");
            assert!(why.contains("second leg"), "{why}");
            continue;
        }
        let drawn = info.draw(&done.view.expect("projects"));
        let spacing = 3.0 * f64::from(info.scale.1) / f64::from(info.scale.0);
        let area = lined(&drawn, spacing);
        let (low, high) = drawn.bounds().expect("lines");
        let size = [high[0] - low[0], high[1] - low[1]];
        let near = |want: f64| assert!((area - want).abs() < 0.15 * want, "{id}: {area} {want}");
        if id == long {
            near(200.0);
            seen += 1;
        } else if id == full {
            near(200.0);
            assert!(
                (size[0] - 20.0).abs() < 1e-6 && (size[1] - 10.0).abs() < 1e-6,
                "{size:?}"
            );
            assert_eq!(info.caption.as_deref(), Some("SECTION A-A"));
            seen += 1;
        } else if id == half {
            // The face of the upright leg: 10 deep by 15 high, seen from the side.
            near(150.0);
            seen += 1;
        } else if id == broken {
            near(36.0);
            seen += 1;
        } else {
            assert_eq!(drawn.hatch.len(), 0);
            assert_eq!(info.cuts.len(), 4, "every cutting line");
        }
    }
    assert_eq!(seen, 4);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_section_leaves_fasteners_and_listed_parts_whole_and_lines_by_material() {
    if KernelChoice::Occt.open().is_none() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("collet-drawing-whole-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("makes");
    block_file(&dir.join("big.colletprt"), "5 mm");
    block_file(&dir.join("shaft.colletprt"), "2 mm");
    let run = |session: &mut Session, command: &str, params: Value| {
        session
            .run(Actor::Cli, command, params)
            .unwrap_or_else(|e| panic!("{command}: {e}"))
    };
    let mut part = Session::open(&dir.join("big.colletprt")).expect("opens");
    let id = part
        .bus()
        .committed()
        .project
        .parts()
        .next()
        .expect("a part")
        .id
        .clone();
    run(
        &mut part,
        "material.set",
        json!({"part": id, "name": "Aluminium 6061-T6"}),
    );
    part.save().expect("saves");
    part.close().expect("closes");

    let mut session = Session::create(&dir.join("three.colletasm"), "Three").expect("creates");
    session.use_kernel(KernelChoice::Occt).expect("occt");
    let assembly = session
        .bus()
        .committed()
        .project
        .assemblies()
        .next()
        .expect("an assembly")
        .id
        .clone();
    let at = |x: f64, y: f64| json!({"position": [x, y, 0.0], "rotation": [1.0, 0.0, 0.0, 0.0]});
    run(
        &mut session,
        "component.insert",
        json!({"assembly": assembly, "path": "big.colletprt", "pose": at(0.0, 0.0)}),
    );
    let shaft = run(
        &mut session,
        "component.insert",
        json!({"assembly": assembly, "path": "shaft.colletprt", "pose": at(30.0, 0.0)}),
    )["id"]
        .clone();
    run(
        &mut session,
        "component.insert_standard",
        json!({"assembly": assembly, "part": "iso4762", "size": "M6", "length": "20 mm",
               "pose": at(60.0, 5.0)}),
    );
    session.save().expect("saves");

    let made = run(
        &mut session,
        "drawing.create",
        json!({"name": "D", "model": {"path": dir.join("three.colletasm")}}),
    );
    let (drawing, sheet) = (made["id"].clone(), made["sheet"].clone());
    let add = |session: &mut Session, kind: Value| {
        run(
            session,
            "view.add",
            json!({"drawing": drawing, "sheet": sheet, "position": [100, 100], "kind": kind}),
        )["id"]
            .as_str()
            .expect("an id")
            .to_owned()
    };
    let top = add(&mut session, json!({"kind": "named", "orientation": "top"}));
    // Level across the top view through all three.
    let section = add(
        &mut session,
        json!({"kind": "section", "from": top, "line": [[-5, 5], [75, 5]], "uncut": [[shaft]]}),
    );
    // Level across the front view above the plate's underside: it crosses the screw's head
    // square to its axis, so the screw is sectioned too.
    let front = add(
        &mut session,
        json!({"kind": "named", "orientation": "front"}),
    );
    let across = add(
        &mut session,
        json!({"kind": "section", "from": front, "line": [[-5, 1], [75, 1]]}),
    );
    let (drawing_id, sheet_id) = (
        drawing.as_str().expect("id").parse().expect("id"),
        sheet.as_str().expect("id").parse().expect("id"),
    );
    let cut = |session: &mut Session, section: &str| {
        // The worker may still be putting down the last sheet's work.
        let (_, infos) = loop {
            match session.submit_sheet(&drawing_id, &sheet_id) {
                Ok(started) => break started.expect("a worker"),
                Err(e) if e.to_string().contains("busy") => std::thread::yield_now(),
                Err(e) => panic!("{e}"),
            }
        };
        let mut found = None;
        for _ in 0..infos.len() {
            let done = session.wait_drawing().expect("finishes");
            let info = &infos[done.index];
            if info.id.to_string() == section {
                let view = done.view.expect("projects");
                let drawn = info.draw(&view);
                let spacing = 3.0 * f64::from(info.scale.1) / f64::from(info.scale.0);
                found = Some((view.cut_faces.clone(), lined(&drawn, spacing)));
            }
        }
        found.expect("the section")
    };
    let (faces, _) = cut(&mut session, &section);
    assert_eq!(faces.len(), 1, "only the plate is cut: {faces:?}");
    assert_eq!(faces[0].material.as_deref(), Some("Aluminium 6061-T6"));

    // Without the list the second block is cut too, and only the screw stays whole.
    run(
        &mut session,
        "view.set",
        json!({"drawing": drawing, "view": section, "uncut": []}),
    );
    let (faces, _) = cut(&mut session, &section);
    assert_eq!(faces.len(), 2, "{faces:?}");
    assert!(faces.iter().any(|f| f.material.is_none()));
    let (faces, _) = cut(&mut session, &across);
    assert_eq!(faces.len(), 3, "{faces:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_body_split_by_the_cut_keeps_its_own_material_on_every_piece() {
    if KernelChoice::Occt.open().is_none() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("collet-drawing-split-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("makes");
    let run = |session: &mut Session, command: &str, params: Value| {
        session
            .run(Actor::Cli, command, params)
            .unwrap_or_else(|e| panic!("{command}: {e}"))
    };
    let file = dir.join("u.colletprt");
    let mut part = Session::create(&file, "U").expect("creates");
    part.use_kernel(KernelChoice::Occt).expect("occt");
    let id = run(&mut part, "part.create", json!({"name": "U"}))["id"].clone();
    let (lines, _) = outline(
        "e_a",
        &[
            ["0", "0"],
            ["30", "0"],
            ["30", "20"],
            ["20", "20"],
            ["20", "5"],
            ["10", "5"],
            ["10", "20"],
            ["0", "20"],
        ],
    );
    let base = run(
        &mut part,
        "feature.create",
        json!({"part": id, "type": "builtin/sketch",
               "definition": {"plane": {"datum": "XY"}, "entities": lines}}),
    )["id"]
        .clone();
    let body = run(
        &mut part,
        "feature.create",
        json!({"part": id, "type": "builtin/extrude",
               "definition": {"profile": {"sketch": base}, "depth": "5 mm",
                              "operation": "new"}}),
    )["id"]
        .clone();
    run(
        &mut part,
        "material.set",
        json!({"part": id, "feature": body, "name": "Brass C36000"}),
    );
    part.save().expect("saves");
    part.close().expect("closes");

    let mut session = Session::create(&dir.join("drawn"), "Drawn").expect("creates");
    session.use_kernel(KernelChoice::Occt).expect("occt");
    let made = run(
        &mut session,
        "drawing.create",
        json!({"name": "D", "model": {"path": file}}),
    );
    let (drawing, sheet) = (made["id"].clone(), made["sheet"].clone());
    let add = |session: &mut Session, kind: Value| {
        run(
            session,
            "view.add",
            json!({"drawing": drawing, "sheet": sheet, "position": [100, 100], "kind": kind}),
        )["id"]
            .as_str()
            .expect("an id")
            .to_owned()
    };
    let top = add(&mut session, json!({"kind": "named", "orientation": "top"}));
    // One way the base is taken off and the two legs are left as two bodies.
    for flip in [false, true] {
        add(
            &mut session,
            json!({"kind": "section", "from": top, "line": [[-5, 12], [35, 12]], "flip": flip}),
        );
    }
    let (drawing_id, sheet_id) = (
        drawing.as_str().expect("id").parse().expect("id"),
        sheet.as_str().expect("id").parse().expect("id"),
    );
    let (_, infos) = session
        .submit_sheet(&drawing_id, &sheet_id)
        .expect("reads")
        .expect("a worker");
    let mut faces = Vec::new();
    for _ in 0..infos.len() {
        faces.extend(
            session
                .wait_drawing()
                .expect("finishes")
                .view
                .expect("projects")
                .cut_faces,
        );
    }
    assert!(faces.len() >= 4, "{faces:?}");
    for face in &faces {
        assert_eq!(face.material.as_deref(), Some("Brass C36000"), "{faces:?}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_aligned_section_turns_its_second_leg_into_line() {
    if KernelChoice::Occt.open().is_none() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("collet-drawing-aligned-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("makes");
    let run = |session: &mut Session, command: &str, params: Value| {
        session
            .run(Actor::Cli, command, params)
            .unwrap_or_else(|e| panic!("{command}: {e}"))
    };
    // A disc 60 across and 10 thick, with a 6 hole 20 out along +X and another 20 out at
    // 150 degrees.
    let file = dir.join("disc.colletprt");
    let mut part = Session::create(&file, "Disc").expect("creates");
    part.use_kernel(KernelChoice::Occt).expect("occt");
    let id = run(&mut part, "part.create", json!({"name": "Disc"}))["id"].clone();
    let sketch = run(
        &mut part,
        "feature.create",
        json!({"part": id, "type": "builtin/sketch", "definition": {
        "plane": {"datum": "XY"},
        "entities": [
            {"id": "e_o", "circle": {"center": [0, 0], "radius": 30}},
            {"id": "e_bore", "circle": {"center": [0, 0], "radius": 4}},
            {"id": "e_h1", "circle": {"center": [20, 0], "radius": 3}},
            {"id": "e_h2", "circle": {"center": [-17.320508075688775, 10], "radius": 3}},
        ]}}),
    )["id"]
        .clone();
    run(
        &mut part,
        "feature.create",
        json!({"part": id, "type": "builtin/extrude",
               "definition": {"profile": {"sketch": sketch}, "depth": "10 mm",
                              "operation": "new"}}),
    );
    part.save().expect("saves");
    part.close().expect("closes");

    let mut session = Session::create(&dir.join("drawn"), "Drawn").expect("creates");
    session.use_kernel(KernelChoice::Occt).expect("occt");
    let made = run(
        &mut session,
        "drawing.create",
        json!({"name": "D", "model": {"path": file}}),
    );
    let (drawing, sheet) = (made["id"].clone(), made["sheet"].clone());
    let add = |session: &mut Session, kind: Value| {
        run(
            session,
            "view.add",
            json!({"drawing": drawing, "sheet": sheet, "position": [100, 100], "kind": kind}),
        )["id"]
            .as_str()
            .expect("an id")
            .to_owned()
    };
    let top = add(&mut session, json!({"kind": "named", "orientation": "top"}));
    let aligned = add(
        &mut session,
        json!({"kind": "section", "from": top,
               "line": [[40, 0], [0, 0], [-34.64101615137755, 20]]}),
    );
    let (drawing_id, sheet_id) = (
        drawing.as_str().expect("id").parse().expect("id"),
        sheet.as_str().expect("id").parse().expect("id"),
    );
    let (_, infos) = session
        .submit_sheet(&drawing_id, &sheet_id)
        .expect("reads")
        .expect("a worker");
    let mut seen = false;
    for _ in 0..infos.len() {
        let done = session.wait_drawing().expect("finishes");
        let info = &infos[done.index];
        if info.id.to_string() == top {
            let [cut] = &info.cuts[..] else {
                panic!("one cutting line");
            };
            // The arrow at the far end is turned with its leg.
            let turned = cut.end_sight[0] * cut.sight[0] + cut.end_sight[1] * cut.sight[1];
            assert!((turned - 30f64.to_radians().cos()).abs() < 1e-9, "{cut:?}");
        }
        if info.id.to_string() != aligned {
            continue;
        }
        let view = done.view.expect("projects");
        let drawn = info.draw(&view);
        let spacing = 3.0 * f64::from(info.scale.1) / f64::from(info.scale.0);
        let area = lined(&drawn, spacing);
        // Both holes, one on each side of the corner, and the bore on it: 2 x (30 - 6 - 4) x 10.
        assert!((area - 400.0).abs() < 24.0, "{area}");
        // One body is lined one way, on both sides.
        let lean = |h: &collet_drawing::CentreLine| {
            (h.to[1] - h.from[1])
                .atan2(h.to[0] - h.from[0])
                .to_degrees()
                .rem_euclid(180.0)
        };
        let first = lean(&drawn.hatch[0]);
        assert!(drawn.hatch.iter().all(|h| (lean(h) - first).abs() < 1e-6));
        // The bore on the corner has its centre line, as do the two holes.
        let upright = |x: f64| {
            drawn
                .axes
                .iter()
                .any(|a| (a.from[0] - x).abs() < 1e-3 && (a.to[0] - x).abs() < 1e-3)
        };
        assert!(
            upright(0.0) && upright(20.0) && upright(-20.0),
            "{:?}",
            drawn.axes
        );
        let (low, high) = drawn.bounds().expect("lines");
        assert!((high[0] - low[0] - 60.0).abs() < 0.1, "{low:?} {high:?}");
        // No line where the two legs meet.
        let middle = drawn.strokes.iter().filter(|s| {
            matches!(s.curve, FlatCurve::Line { from, to }
                if from[0].abs() < 1e-4 && to[0].abs() < 1e-4)
        });
        assert_eq!(middle.count(), 0, "{:?}", drawn.strokes);
        seen = true;
    }
    assert!(seen);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_exploded_view_draws_the_components_apart() {
    if KernelChoice::Occt.open().is_none() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("collet-drawing-exploded-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("makes");
    block_file(&dir.join("base.colletprt"), "5 mm");
    block_file(&dir.join("lid.colletprt"), "2 mm");
    let run = |session: &mut Session, command: &str, params: Value| {
        session
            .run(Actor::Cli, command, params)
            .unwrap_or_else(|e| panic!("{command}: {e}"))
    };
    let mut session = Session::create(&dir.join("two.colletasm"), "Two").expect("creates");
    session.use_kernel(KernelChoice::Occt).expect("occt");
    let assembly = session
        .bus()
        .committed()
        .project
        .assemblies()
        .next()
        .expect("an assembly")
        .id
        .clone();
    let at = |z: f64| json!({"position": [0.0, 0.0, z], "rotation": [1.0, 0.0, 0.0, 0.0]});
    run(
        &mut session,
        "component.insert",
        json!({"assembly": assembly, "path": "base.colletprt", "pose": at(0.0)}),
    );
    let lid = run(
        &mut session,
        "component.insert",
        json!({"assembly": assembly, "path": "lid.colletprt", "pose": at(5.0)}),
    )["id"]
        .clone();
    run(
        &mut session,
        "assembly.explode",
        json!({"assembly": assembly,
               "steps": [{"components": [lid], "offset": [0.0, 0.0, 20.0]}]}),
    );
    session.save().expect("saves");

    let made = run(
        &mut session,
        "drawing.create",
        json!({"name": "D", "model": {"path": dir.join("two.colletasm")}}),
    );
    let (drawing, sheet) = (made["id"].clone(), made["sheet"].clone());
    let add = |session: &mut Session, extra: Value| {
        let mut params = json!({"drawing": drawing, "sheet": sheet, "position": [100, 100]});
        for (k, v) in extra.as_object().expect("an object") {
            params[k] = v.clone();
        }
        run(session, "view.add", params)["id"]
            .as_str()
            .expect("an id")
            .to_owned()
    };
    let front = json!({"kind": "named", "orientation": "front"});
    let together = add(&mut session, json!({"kind": front}));
    let apart = add(&mut session, json!({"kind": front, "exploded": true}));
    // A view taken from the exploded one is exploded too.
    let side = add(
        &mut session,
        json!({"kind": {"kind": "projected", "from": apart, "direction": "right"}}),
    );
    let detail = add(
        &mut session,
        json!({"kind": {"kind": "detail", "from": apart, "centre": [10, 26], "radius": 40}}),
    );
    // Setting the parent sets what is taken from it.
    let third = add(&mut session, json!({"kind": front}));
    let child = add(
        &mut session,
        json!({"kind": {"kind": "projected", "from": third, "direction": "right"}}),
    );
    run(
        &mut session,
        "view.set",
        json!({"drawing": drawing, "view": third, "exploded": true}),
    );
    let refused = session.run(
        Actor::Cli,
        "view.add",
        json!({"drawing": drawing, "sheet": sheet, "position": [50, 50],
               "kind": {"kind": "section", "from": apart, "line": [[-5, 2], [25, 2]]}}),
    );
    assert!(refused.is_err());
    let (drawing_id, sheet_id) = (
        drawing.as_str().expect("id").parse().expect("id"),
        sheet.as_str().expect("id").parse().expect("id"),
    );
    let (_, infos) = session
        .submit_sheet(&drawing_id, &sheet_id)
        .expect("reads")
        .expect("a worker");
    let mut seen = 0;
    for _ in 0..infos.len() {
        let done = session.wait_drawing().expect("finishes");
        let info = &infos[done.index];
        let drawn = info.draw(&done.view.expect("projects"));
        let (low, high) = drawn.bounds().expect("lines");
        let height = high[1] - low[1];
        let id = info.id.to_string();
        // The lid's middle goes 20 straight up.
        if id == apart {
            assert!(
                drawn.axes.iter().any(|a| {
                    (a.from[0] - 10.0).abs() < 1e-6
                        && (a.from[1] - 6.0).abs() < 1e-6
                        && (a.to[1] - 26.0).abs() < 1e-6
                }),
                "{:?}",
                drawn.axes
            );
        }
        let want = if id == together {
            7.0
        } else if id == apart || id == side || id == third || id == child {
            27.0
        } else if id == detail {
            // Exploded once, not twice: the circle takes in the whole of it.
            27.0
        } else {
            continue;
        };
        assert!((height - want).abs() < 1e-6, "{id}: {height} {want}");
        seen += 1;
    }
    assert_eq!(seen, 6);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_rib_cut_lengthwise_is_not_lined_and_one_cut_across_is() {
    if KernelChoice::Occt.open().is_none() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("collet-drawing-rib-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("makes");
    let run = |session: &mut Session, command: &str, params: Value| {
        session
            .run(Actor::Cli, command, params)
            .unwrap_or_else(|e| panic!("{command}: {e}"))
    };
    // An L, 30 wide: a 60 x 10 floor and a 10 x 40 wall on it, with a 4 thick gusset whose
    // section along the middle is a 30 x 30 right triangle.
    let file = dir.join("bracket.colletprt");
    let mut part = Session::create(&file, "Bracket").expect("creates");
    part.use_kernel(KernelChoice::Occt).expect("occt");
    let id = run(&mut part, "part.create", json!({"name": "Bracket"}))["id"].clone();
    let sketch = |session: &mut Session, entities: Value| {
        run(
            session,
            "feature.create",
            json!({"part": id, "type": "builtin/sketch",
                   "definition": {"plane": {"datum": "XZ"}, "entities": entities}}),
        )["id"]
            .clone()
    };
    let (lines, _) = outline(
        "e_a",
        &[
            ["0", "0"],
            ["60", "0"],
            ["60", "10"],
            ["10", "10"],
            ["10", "50"],
            ["0", "50"],
        ],
    );
    let base = sketch(&mut part, json!(lines));
    run(
        &mut part,
        "feature.create",
        json!({"part": id, "type": "builtin/extrude",
               "definition": {"profile": {"sketch": base}, "end": "mid_plane",
                              "depth": "30 mm", "operation": "new"}}),
    );
    let profile = sketch(
        &mut part,
        json!([{"id": "e_b1", "line": {"from": [10, 40], "to": [40, 10]}}]),
    );
    run(
        &mut part,
        "feature.create",
        json!({"part": id, "type": "builtin/rib",
               "definition": {"profile": {"sketch": profile}, "thickness": "4 mm"}}),
    );
    part.save().expect("saves");
    part.close().expect("closes");

    let mut session = Session::create(&dir.join("drawn"), "Drawn").expect("creates");
    session.use_kernel(KernelChoice::Occt).expect("occt");
    let made = run(
        &mut session,
        "drawing.create",
        json!({"name": "D", "model": {"path": file}}),
    );
    let (drawing, sheet) = (made["id"].clone(), made["sheet"].clone());
    let add = |session: &mut Session, kind: Value| {
        run(
            session,
            "view.add",
            json!({"drawing": drawing, "sheet": sheet, "position": [100, 100], "kind": kind}),
        )["id"]
            .as_str()
            .expect("an id")
            .to_owned()
    };
    let top = add(&mut session, json!({"kind": "named", "orientation": "top"}));
    let along = add(
        &mut session,
        json!({"kind": "section", "from": top, "line": [[-5, 0], [65, 0]]}),
    );
    let across = add(
        &mut session,
        json!({"kind": "section", "from": top, "line": [[25, -20], [25, 20]]}),
    );
    let (drawing_id, sheet_id) = (
        drawing.as_str().expect("id").parse().expect("id"),
        sheet.as_str().expect("id").parse().expect("id"),
    );
    let (_, infos) = session
        .submit_sheet(&drawing_id, &sheet_id)
        .expect("reads")
        .expect("a worker");
    let mut seen = 0;
    for _ in 0..infos.len() {
        let done = session.wait_drawing().expect("finishes");
        let info = &infos[done.index];
        let id = info.id.to_string();
        if id != along && id != across {
            continue;
        }
        let view = done.view.expect("projects");
        let drawn = info.draw(&view);
        let spacing = 3.0 * f64::from(info.scale.1) / f64::from(info.scale.0);
        let area = lined(&drawn, spacing);
        if id == along {
            // The L alone: 600 + 400.
            assert!((area - 1000.0).abs() < 50.0, "{area}");
            // The feet of the gusset on the floor and on the wall.
            let length: f64 = view
                .seams
                .iter()
                .map(|[a, b]| (b[0] - a[0]).hypot(b[1] - a[1]))
                .sum();
            assert!((length - 60.0).abs() < 1e-3, "{:?}", view.seams);
        } else {
            // The floor, 30 x 10, and the gusset over it, 4 x 15.
            assert!((area - 360.0).abs() < 30.0, "{area}");
            assert!(view.seams.is_empty(), "{:?}", view.seams);
        }
        seen += 1;
    }
    assert_eq!(seen, 2);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_hidden_hole_has_a_centre_line_only_where_hidden_lines_show() {
    let Some(mut part) = Part::new("axes", 0) else {
        return;
    };
    let (lines, joins) = outline("e_a", &[["0", "0"], ["40", "0"], ["40", "20"], ["0", "20"]]);
    let plate = part.create(
        "sketch",
        json!({"plane": {"datum": "XY"}, "entities": lines, "constraints": joins}),
    );
    part.create(
        "extrude",
        json!({"profile": {"sketch": plate}, "depth": "10 mm", "operation": "new"}),
    );
    let hole = part.create(
        "sketch",
        json!({"plane": {"datum": "XY"}, "entities":
            [{"id": "e_o", "circle": {"center": [10, 10], "radius": 3}}]}),
    );
    part.create(
        "extrude",
        json!({"profile": {"sketch": hole}, "depth": "10 mm", "operation": "cut"}),
    );
    let front = part.view(FRONT);
    let shown = front.draw(Options::default());
    assert!(shown.axes.is_empty(), "{:?}", shown.axes);
    let dashed = front.draw(Options {
        hidden: true,
        ..Options::default()
    });
    assert_eq!(dashed.axes.len(), 1);
}
