//! A welded frame proposed from the loads it has to carry: a level rectangle of rails on four
//! posts, a cross beam under every load that does not sit on a rail, all of one square tube.
//!
//! The size is the lightest `SHS` of the library that passes a hand calculation: S235, static
//! vertical loads and the frame's own weight, beams simply supported between the centres of
//! their supports, posts as free cantilevers. It is an estimate for a first proposal. No
//! sideways load, bracing, weld or connection is looked at.

use serde_json::{Value, json};

use super::profiles::SIZES;

/// Young's modulus of steel, MPa.
const E: f64 = 210_000.0;
/// Yield of S235, MPa, over the safety factor.
const ALLOWED: f64 = 235.0 / 1.5;
/// A beam may sag its span over this.
const SAG: f64 = 300.0;
/// A post carries at most its buckling load over this.
const BUCKLING: f64 = 3.0;
const DENSITY: f64 = 7850e-9;
const GRAVITY: f64 = 9.806_65;
/// The shortest post and the narrowest frame, mm.
const SHORTEST: f64 = 50.0;
const NARROWEST: f64 = 200.0;

/// A load resting on top of the frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameLoad {
    /// Where it sits, mm; `z` is the height of the frame's top.
    pub at: [f64; 3],
    /// How heavy it is.
    pub mass_kg: f64,
}

/// What the frame has to do.
#[derive(Debug, Clone, PartialEq)]
pub struct FrameSpec {
    /// What rests on top of it.
    pub loads: Vec<FrameLoad>,
    /// The height the posts stand on.
    pub floor: f64,
    /// The rails' centre lines as `[x0, y0, x1, y1]`; without it, the box round the loads.
    pub outline: Option<[f64; 4]>,
    /// The `SHS` to check instead of choosing one.
    pub size: Option<String>,
    /// The names of the parameters for the length along X, the width along Y and the height.
    pub parameters: [String; 3],
}

/// One member's worst numbers.
#[derive(Debug, Clone, PartialEq)]
pub struct MemberCheck {
    /// Which member, such as `long rail 1`.
    pub member: String,
    /// The length between supports, or of the post, mm.
    pub span: f64,
    /// Bending or compression stress, MPa.
    pub stress: f64,
    /// Sag of a beam in mm; 0 for a post.
    pub sag: f64,
    /// The largest share of a limit that is used; above 1 fails.
    pub used: f64,
}

/// The frame proposed.
#[derive(Debug, Clone, PartialEq)]
pub struct FramePlan {
    /// The `SHS` of every member.
    pub size: String,
    /// The values of the three parameters, mm.
    pub values: [f64; 3],
    /// The definition of the `builtin/sketch3d` whose lines the members follow.
    pub sketch: Value,
    /// How many cross beams sit under loads.
    pub cross_beams: usize,
    /// Every member checked.
    pub checks: Vec<MemberCheck>,
    /// The mass of the steel, kg.
    pub mass_kg: f64,
    /// Every check passes; only a given size can fail.
    pub passes: bool,
}

/// A square tube's numbers.
struct Tube {
    name: &'static str,
    width: f64,
    area: f64,
    inertia: f64,
}

/// Second moment about a centre line of a square of side `b` with corners rounded by `r`.
fn rounded_square(b: f64, r: f64) -> (f64, f64) {
    use std::f64::consts::PI;
    let area = b * b - (4.0 - PI) * r * r;
    // What rounding takes from one corner: the square there less the quarter disc.
    let c = b / 2.0 - r;
    let square = r * ((c + r).powi(3) - c.powi(3)) / 3.0;
    let disc = c * c * PI * r * r / 4.0 + 2.0 * c * r.powi(3) / 3.0 + PI * r.powi(4) / 16.0;
    (area, b.powi(4) / 12.0 - 4.0 * (square - disc))
}

fn tube(name: &'static str) -> Option<Tube> {
    let mut numbers = name.strip_prefix("SHS ")?.split('x');
    let b: f64 = numbers.next()?.parse().ok()?;
    let t: f64 = numbers.nth(1)?.parse().ok()?;
    // EN 10219-2, as the profile library draws it.
    let outer = if t <= 6.0 { 2.0 * t } else { 2.5 * t };
    let (a, i) = rounded_square(b, outer);
    let (hole, core) = rounded_square(b - 2.0 * t, outer - t);
    Some(Tube {
        name,
        width: b,
        area: a - hole,
        inertia: i - core,
    })
}

/// A simply supported beam under point loads `(where, N)` and its own weight `w` in N/mm:
/// the two reactions, the largest moment and the sag at the middle.
fn beam(span: f64, loads: &[(f64, f64)], w: f64, inertia: f64) -> ([f64; 2], f64, f64) {
    let own = w * span / 2.0;
    let far: f64 = loads.iter().map(|&(a, p)| p * a / span).sum();
    let near: f64 = loads.iter().map(|&(_, p)| p).sum::<f64>() - far;
    let moment = |x: f64| {
        near * x
            - loads
                .iter()
                .filter(|l| l.0 < x)
                .map(|&(a, p)| p * (x - a))
                .sum::<f64>()
            + w * x * (span - x) / 2.0
    };
    let largest = loads
        .iter()
        .map(|l| l.0)
        .chain([span / 2.0])
        .map(moment)
        .fold(0.0, f64::max);
    let points: f64 = loads
        .iter()
        .map(|&(a, p)| {
            let b = a.min(span - a);
            p * b * (3.0 * span * span - 4.0 * b * b)
        })
        .sum::<f64>()
        / (48.0 * E * inertia);
    let spread = 5.0 * w * span.powi(4) / (384.0 * E * inertia);
    ([near + own, far + own], largest, points + spread)
}

/// Where every load goes for one tube width.
struct Layout {
    /// The rails at the low and high side of the short direction: `(along, N)`.
    long: [Vec<(f64, f64)>; 2],
    /// The rails at the low and high end of the long direction.
    end: [Vec<(f64, f64)>; 2],
    /// Cross beams: where along the long direction, and their loads across it.
    cross: Vec<(f64, Vec<(f64, f64)>)>,
}

/// `u` is the long direction, `v` the short one; loads are `[along u, along v, N]` from the
/// frame's low corner.
fn layout(loads: &[[f64; 3]], size: [f64; 2], width: f64) -> Layout {
    let mut out = Layout {
        long: Default::default(),
        end: Default::default(),
        cross: Vec::new(),
    };
    for &[u, v, p] in loads {
        if v <= width || v >= size[1] - width {
            out.long[usize::from(v > size[1] / 2.0)].push((u, p));
        } else if u <= width || u >= size[0] - width {
            out.end[usize::from(u > size[0] / 2.0)].push((v, p));
        } else if let Some(beam) = out.cross.iter_mut().find(|c| (c.0 - u).abs() < width) {
            beam.1.push((v, p));
        } else {
            out.cross.push((u, vec![(v, p)]));
        }
    }
    out.cross.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

/// The checks of every member for one tube.
fn check(tube: &Tube, size: [f64; 2], post: f64, layout: &Layout) -> Vec<MemberCheck> {
    let w = tube.area * DENSITY * GRAVITY;
    let z = tube.inertia / (tube.width / 2.0);
    let bent = |member: String, span: f64, loads: &[(f64, f64)]| {
        let (reactions, moment, sag) = beam(span, loads, w, tube.inertia);
        let stress = moment / z;
        let used = (stress / ALLOWED).max(sag / (span / SAG));
        let check = MemberCheck {
            member,
            span,
            stress,
            sag,
            used,
        };
        (reactions, check)
    };
    let mut checks = Vec::new();
    let mut long = layout.long.clone();
    for (i, (u, loads)) in layout.cross.iter().enumerate() {
        let (reactions, one) = bent(format!("cross beam {}", i + 1), size[1], loads);
        checks.push(one);
        for side in 0..2 {
            long[side].push((*u, reactions[side]));
        }
    }
    // What stands on each post: corner `[end of u][side of v]`.
    let mut corners = [[0.0; 2]; 2];
    for side in 0..2 {
        let (reactions, one) = bent(format!("long rail {}", side + 1), size[0], &long[side]);
        checks.push(one);
        corners[0][side] += reactions[0];
        corners[1][side] += reactions[1];
        let (reactions, one) = bent(format!("end rail {}", side + 1), size[1], &layout.end[side]);
        checks.push(one);
        corners[side][0] += reactions[0];
        corners[side][1] += reactions[1];
    }
    let worst = corners.iter().flatten().copied().fold(0.0, f64::max);
    let stress = worst / tube.area;
    let critical = std::f64::consts::PI.powi(2) * E * tube.inertia / (2.0 * post).powi(2);
    checks.push(MemberCheck {
        member: "most loaded post".to_owned(),
        span: post,
        stress,
        sag: 0.0,
        used: (stress / ALLOWED).max(worst * BUCKLING / critical),
    });
    checks
}

/// The 3D sketch: rails `e_r1`..`e_r4` round the top, posts `e_p1`..`e_p4` under its corners
/// and cross beams `e_c1`.., held by relations and by dimensions that follow the parameters.
struct Drawing {
    entities: Vec<Value>,
    constraints: Vec<Value>,
    dimensions: Vec<Value>,
}

impl Drawing {
    fn line(&mut self, id: &str, from: [f64; 3], to: [f64; 3], along: &str) {
        self.entities
            .push(json!({"id": id, "line": {"from": from, "to": to}}));
        self.relation(along, json!([id]));
    }

    fn relation(&mut self, rule: &str, of: Value) {
        let id = format!("c_{}", self.constraints.len() + 1);
        let mut relation = json!({"id": id});
        relation[rule] = of;
        self.constraints.push(relation);
    }

    fn dimension(&mut self, of: Value, direction: Option<&str>, value: String) {
        let id = format!("c_d{}", self.dimensions.len() + 1);
        let mut distance = json!({"of": of});
        if let Some(direction) = direction {
            distance["direction"] = json!(direction);
        }
        self.dimensions
            .push(json!({"id": id, "distance": distance, "value": value}));
    }
}

fn mm(value: f64) -> String {
    format!("{} mm", (value * 1000.0).round() / 1000.0)
}

fn draw(spec: &FrameSpec, o: [f64; 4], height: f64, width: f64, layout: &Layout) -> Value {
    let [x0, y0, x1, y1] = o;
    let half = width / 2.0;
    let z = spec.floor + height - half;
    let under = z - half;
    let [length_name, width_name, height_name] = &spec.parameters;
    let mut d = Drawing {
        entities: Vec::new(),
        constraints: Vec::new(),
        dimensions: Vec::new(),
    };
    let corner = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]];
    let at = |c: [f64; 2], z: f64| [c[0], c[1], z];
    for i in 0..4 {
        let along = ["along_x", "along_y"][i % 2];
        let id = format!("e_r{}", i + 1);
        d.line(&id, at(corner[i], z), at(corner[(i + 1) % 4], z), along);
    }
    for i in 0..4 {
        let next = format!("e_r{}.start", (i + 1) % 4 + 1);
        d.relation("coincident", json!([format!("e_r{}.end", i + 1), next]));
    }
    d.dimension(json!(["e_r1"]), None, length_name.clone());
    d.dimension(json!(["e_r2"]), None, width_name.clone());
    for (i, c) in corner.iter().enumerate() {
        let post = format!("e_p{}", i + 1);
        d.line(&post, at(*c, spec.floor), at(*c, under), "along_z");
        let (top, rail) = (format!("{post}.end"), format!("e_r{}.start", i + 1));
        d.relation("along_z", json!([top, rail]));
        d.dimension(
            json!([post]),
            None,
            format!("{height_name} - {}", mm(width)),
        );
        if i == 0 {
            d.dimension(json!([top, rail]), Some("z"), mm(half));
        }
    }
    // Hold the frame to the floor under its first corner.
    let id = format!("c_{}", d.constraints.len() + 1);
    d.constraints
        .push(json!({"id": id, "fix": ["e_p1.start"], "at": at(corner[0], spec.floor)}));

    let swapped = y1 - y0 > x1 - x0;
    for (i, (u, _)) in layout.cross.iter().enumerate() {
        let id = format!("e_c{}", i + 1);
        let (from, to, along, short, offset) = if swapped {
            let y = y0 + u;
            (
                [x0 + half, y, z],
                [x1 - half, y, z],
                "along_x",
                length_name,
                ["y", "x"],
            )
        } else {
            let x = x0 + u;
            (
                [x, y0 + half, z],
                [x, y1 - half, z],
                "along_y",
                width_name,
                ["x", "y"],
            )
        };
        d.line(&id, from, to, along);
        d.dimension(json!([id]), None, format!("{short} - {}", mm(width)));
        let start = format!("{id}.start");
        d.dimension(json!(["e_r1.start", start]), Some(offset[0]), mm(*u));
        d.dimension(json!(["e_r1.start", start]), Some(offset[1]), mm(half));
        d.relation("parallel_xy", json!(["e_r1.start", start]));
    }
    json!({"entities": d.entities, "constraints": d.constraints, "dimensions": d.dimensions})
}

/// The frame for `spec`, or why none is proposed.
pub fn plan_frame(spec: &FrameSpec) -> Result<FramePlan, String> {
    let Some(first) = spec.loads.first() else {
        return Err("give at least one load".to_owned());
    };
    let finite = spec
        .loads
        .iter()
        .all(|l| l.at.iter().all(|v| v.is_finite()) && l.mass_kg.is_finite() && l.mass_kg > 0.0);
    if !finite || !spec.floor.is_finite() {
        return Err("every load needs a place and a mass above 0".to_owned());
    }
    let top = first.at[2];
    if spec.loads.iter().any(|l| (l.at[2] - top).abs() > 0.5) {
        return Err(
            "the loads are at different heights; this proposes one level frame, so give the \
             loads of one height at a time"
                .to_owned(),
        );
    }
    let outline = spec.outline.unwrap_or_else(|| {
        let mut o = [first.at[0], first.at[1], first.at[0], first.at[1]];
        for l in &spec.loads {
            o = [
                o[0].min(l.at[0]),
                o[1].min(l.at[1]),
                o[2].max(l.at[0]),
                o[3].max(l.at[1]),
            ];
        }
        o
    });
    let [x0, y0, x1, y1] = outline;
    let sides = [x1 - x0, y1 - y0];
    if !sides.iter().all(|s| s.is_finite() && *s >= NARROWEST) {
        return Err(format!(
            "the frame would be {} by {} mm; give `outline` [x0, y0, x1, y1] with both sides \
             at least {NARROWEST} mm",
            sides[0], sides[1]
        ));
    }
    let inside = |l: &FrameLoad| {
        (x0 - 0.5..=x1 + 0.5).contains(&l.at[0]) && (y0 - 0.5..=y1 + 0.5).contains(&l.at[1])
    };
    if !spec.loads.iter().all(inside) {
        return Err("a load is outside `outline`".to_owned());
    }
    let height = top - spec.floor;
    let swapped = sides[1] > sides[0];
    let [long, short] = if swapped { [1, 0] } else { [0, 1] };
    let size = [sides[long], sides[short]];
    let low = [x0, y0];
    let loads: Vec<[f64; 3]> = spec
        .loads
        .iter()
        .map(|l| {
            [
                l.at[long] - low[long],
                l.at[short] - low[short],
                l.mass_kg * GRAVITY,
            ]
        })
        .collect();

    let mut tubes: Vec<Tube> = SIZES.iter().filter_map(|n| tube(n)).collect();
    tubes.sort_by(|a, b| a.area.total_cmp(&b.area));
    if let Some(wanted) = &spec.size {
        tubes.retain(|t| t.name == wanted);
        if tubes.is_empty() {
            return Err(format!("`{wanted}` is not an SHS of the profile library"));
        }
    }
    let mut last = None;
    for tube in &tubes {
        let post = height - tube.width;
        if post < SHORTEST || size[1] < 4.0 * tube.width {
            continue;
        }
        let layout = layout(&loads, size, tube.width);
        let checks = check(tube, size, post, &layout);
        let passes = checks.iter().all(|c| c.used <= 1.0);
        let length = 2.0 * (size[0] + size[1])
            + 4.0 * post
            + layout.cross.len() as f64 * (size[1] - tube.width);
        let plan = FramePlan {
            size: tube.name.to_owned(),
            values: [sides[0], sides[1], height],
            sketch: draw(spec, outline, height, tube.width, &layout),
            cross_beams: layout.cross.len(),
            checks,
            mass_kg: tube.area * length * DENSITY,
            passes,
        };
        if passes {
            return Ok(plan);
        }
        last = Some(plan);
    }
    match last {
        Some(plan) if spec.size.is_some() => Ok(plan),
        Some(plan) => {
            let worst = plan.checks.iter().max_by(|a, b| a.used.total_cmp(&b.used));
            Err(worst.map_or_else(String::new, |c| {
                format!(
                    "no square tube of the library carries this: with {} the {} is at {:.1} \
                     times its limit. Shorten the spans or add supports",
                    plan.size, c.member, c.used
                )
            }))
        }
        None => Err(format!(
            "no square tube fits: the top must be more than {SHORTEST} mm plus the tube above \
             the floor, and the frame at least four tubes wide"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(loads: &[([f64; 3], f64)]) -> FrameSpec {
        FrameSpec {
            loads: loads
                .iter()
                .map(|&(at, mass_kg)| FrameLoad { at, mass_kg })
                .collect(),
            floor: 0.0,
            outline: None,
            size: None,
            parameters: ["l", "w", "h"].map(str::to_owned),
        }
    }

    fn corners(kg: f64) -> [([f64; 3], f64); 4] {
        [
            ([0.0, 0.0, 800.0], kg),
            ([1000.0, 0.0, 800.0], kg),
            ([1000.0, 500.0, 800.0], kg),
            ([0.0, 500.0, 800.0], kg),
        ]
    }

    #[test]
    fn tube_numbers_match_the_published_table() {
        // EN 10219-2: SHS 40x40x3 has A = 4.21 cm², I = 9.32 cm⁴; 100x100x5: 18.4 and 271.
        for (name, area, inertia) in [
            ("SHS 40x40x3", 421.0, 9.32e4),
            ("SHS 100x100x5", 1840.0, 271e4),
        ] {
            let t = tube(name).expect("in the library");
            assert!((t.area / area - 1.0).abs() < 0.01, "{}", t.area);
            assert!((t.inertia / inertia - 1.0).abs() < 0.01, "{}", t.inertia);
        }
    }

    #[test]
    fn a_beam_matches_the_textbook() {
        // A point load in the middle: PL/4 and PL³/48EI.
        let (r, m, sag) = beam(1000.0, &[(500.0, 100.0)], 0.0, 1e5);
        assert_eq!(r, [50.0, 50.0]);
        assert!((m - 25_000.0).abs() < 1e-9);
        assert!((sag - 100.0 * 1e9 / (48.0 * E * 1e5)).abs() < 1e-12);
    }

    #[test]
    fn corner_loads_need_no_cross_beam_and_heavy_loads_a_bigger_tube() {
        let light = plan_frame(&spec(&corners(5.0))).expect("plans");
        assert_eq!((light.cross_beams, light.passes), (0, true));
        assert_eq!(light.values, [1000.0, 500.0, 800.0]);
        let mut middle = corners(5.0).to_vec();
        middle.push(([500.0, 250.0, 800.0], 300.0));
        let heavy = plan_frame(&spec(&middle)).expect("plans");
        assert_eq!(heavy.cross_beams, 1);
        let area = |p: &FramePlan| tube(Box::leak(p.size.clone().into_boxed_str())).map(|t| t.area);
        assert!(area(&heavy) > area(&light), "{} {}", heavy.size, light.size);
        assert!(heavy.checks.iter().all(|c| c.used <= 1.0));
    }

    #[test]
    fn a_given_size_that_fails_is_still_drawn_and_said_to_fail() {
        let mut one = spec(&[([500.0, 250.0, 800.0], 500.0)]);
        one.outline = Some([0.0, 0.0, 1000.0, 500.0]);
        one.size = Some("SHS 20x20x2".to_owned());
        assert!(!plan_frame(&one).expect("plans").passes);
    }

    #[test]
    fn what_cannot_be_planned_says_why() {
        for (spec, why) in [
            (spec(&[]), "at least one"),
            (spec(&[([0.0, 0.0, 800.0], 1.0)]), "outline"),
            (
                spec(&[([0.0, 0.0, 800.0], 1.0), ([500.0, 500.0, 400.0], 1.0)]),
                "heights",
            ),
            (spec(&corners(1e6)), "carries"),
        ] {
            let error = plan_frame(&spec).expect_err(why);
            assert!(error.contains(why), "{error}");
        }
    }
}
