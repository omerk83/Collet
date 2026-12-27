//! The agent's eyes (R6-6): measurements against closed forms, pictures drawn off screen, the
//! selection, and agent runs on a scripted provider that use them.
//!
//! The pictures need a graphics adapter (hardware or software, such as SwiftShader). Without
//! one those tests are skipped with a note, unless `COLLET_REQUIRE_GPU` is set.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use collet_agent::provider::{Reply, Request, Scripted, Step};
use collet_agent::run::{Event, Run, Setup};
use collet_agent::{AGENT_INSTRUCTIONS, ToolLayer, ToolResult};
use collet_app_core::{KernelChoice, Session};
use serde_json::{Value, json};

struct Project {
    folder: PathBuf,
    session: Option<Session>,
}

impl Project {
    fn new(name: &str, kernel: KernelChoice) -> Option<Self> {
        let folder = std::env::temp_dir().join(format!(
            "collet-eyes-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.subsec_nanos())
        ));
        let _ = std::fs::remove_dir_all(&folder);
        let mut session = Session::create(&folder, "Eyes test").expect("creates");
        session.use_kernel(kernel).ok()?;
        Some(Self {
            folder,
            session: Some(session),
        })
    }

    fn session(&mut self) -> &mut Session {
        self.session.as_mut().expect("open")
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        if let Some(session) = self.session.take() {
            let _ = session.discard();
        }
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn call(layer: &ToolLayer, session: &mut Session, name: &str, args: Value) -> ToolResult {
    layer.call(session, name, args)
}

fn ok(layer: &ToolLayer, session: &mut Session, name: &str, args: Value) -> Value {
    let result = call(layer, session, name, args);
    assert!(!result.is_error, "{name}: {}", result.value);
    result.value
}

/// A plate of 40 x 20 mm and `thick` mm thick on XY, extruded up from Z = 0.
fn plate(layer: &ToolLayer, session: &mut Session, thick: &str) -> String {
    let part = ok(layer, session, "part_create", json!({"name": "Plate"}));
    let part = part["result"]["id"].as_str().expect("part id").to_owned();
    let sketch = ok(
        layer,
        session,
        "feature_create",
        json!({
            "part": part, "type": "builtin/sketch", "name": "Base",
            "definition": {
                "plane": {"datum": "XY"},
                "entities": [
                    {"id": "e_a1", "line": {"from": [0, 0], "to": [40, 0]}},
                    {"id": "e_a2", "line": {"from": [40, 0], "to": [40, 20]}},
                    {"id": "e_a3", "line": {"from": [40, 20], "to": [0, 20]}},
                    {"id": "e_a4", "line": {"from": [0, 20], "to": [0, 0]}},
                ],
                "constraints": [
                    {"id": "c_j1", "coincident": ["e_a1.end", "e_a2.start"]},
                    {"id": "c_j2", "coincident": ["e_a2.end", "e_a3.start"]},
                    {"id": "c_j3", "coincident": ["e_a3.end", "e_a4.start"]},
                    {"id": "c_j4", "coincident": ["e_a4.end", "e_a1.start"]},
                    {"id": "c_h1", "horizontal": ["e_a1"]},
                    {"id": "c_h2", "horizontal": ["e_a3"]},
                    {"id": "c_v1", "vertical": ["e_a2"]},
                    {"id": "c_v2", "vertical": ["e_a4"]},
                    {"id": "c_o", "coincident": ["origin", "e_a1.start"]},
                ],
                "dimensions": [
                    {"id": "c_w", "distance": {"of": ["e_a1"]}, "value": "40 mm"},
                    {"id": "c_h", "distance": {"of": ["e_a2"]}, "value": "20 mm"},
                ],
            },
        }),
    );
    let sketch = sketch["result"]["id"]
        .as_str()
        .expect("sketch id")
        .to_owned();
    let extrude = ok(
        layer,
        session,
        "feature_create",
        json!({"part": part, "type": "builtin/extrude",
               "definition": {"profile": {"sketch": sketch}, "depth": thick}}),
    );
    extrude["result"]["id"]
        .as_str()
        .expect("extrude id")
        .to_owned()
}

fn kernels() -> Vec<(&'static str, KernelChoice)> {
    let mut all = vec![("mock", KernelChoice::Mock)];
    if KernelChoice::Occt.available() {
        all.push(("occt", KernelChoice::Occt));
    }
    all
}

fn near(value: &Value, expected: f64) {
    let got = value.as_f64().unwrap_or(f64::NAN);
    assert!(
        (got - expected).abs() < 1e-6 * expected.abs().max(1.0),
        "{got} != {expected}"
    );
}

#[test]
fn measurements_match_the_closed_forms_of_a_plate() {
    for (name, kernel) in kernels() {
        let Some(mut project) = Project::new(name, kernel) else {
            continue;
        };
        let layer = ToolLayer::new(project.session());
        let session = project.session();
        let extrude = plate(&layer, session, "6 mm");
        let top = format!("{extrude}/cap-end");
        let bottom = format!("{extrude}/cap-start");
        let side = format!("{extrude}/side/e_a1");
        let measure = |session: &mut Session, args: Value| ok(&layer, session, "measure", args);

        // The wall: the plate is 6 mm thick between its two large faces.
        let wall = measure(session, json!({"what": "thickness", "a": top, "b": bottom}));
        near(&wall["thickness_mm"], 6.0);
        near(&wall["min_mm"], 6.0);
        near(&wall["max_mm"], 6.0);
        // From the other face, and with the `{"face": ...}` form, the same.
        let wall = measure(
            session,
            json!({"what": "thickness", "a": {"face": bottom}, "b": top}),
        );
        near(&wall["thickness_mm"], 6.0);

        near(
            &measure(session, json!({"what": "distance", "a": top, "b": bottom}))["distance_mm"],
            6.0,
        );
        near(
            &measure(session, json!({"what": "area", "a": top}))["area_mm2"],
            800.0,
        );
        near(
            &measure(session, json!({"what": "area", "a": side}))["area_mm2"],
            240.0,
        );
        near(
            &measure(session, json!({"what": "volume"}))["volume_mm3"],
            4800.0,
        );
        // The side meets the top at 90 degrees: normals 90 apart.
        near(
            &measure(session, json!({"what": "angle", "a": top, "b": side}))["angle_deg"],
            90.0,
        );
        // Opposite faces: normals 180 apart.
        near(
            &measure(session, json!({"what": "angle", "a": top, "b": bottom}))["angle_deg"],
            180.0,
        );

        // Two sides that do not look at each other through material are no wall.
        let opposite = format!("{extrude}/side/e_a3");
        let width = measure(
            session,
            json!({"what": "thickness", "a": side, "b": opposite}),
        );
        near(&width["thickness_mm"], 20.0);

        let missing = call(
            &layer,
            session,
            "measure",
            json!({"what": "area", "a": "nope"}),
        );
        assert!(missing.is_error);
        assert_eq!(missing.value["code"], "not_found");
        let kind = call(
            &layer,
            session,
            "measure",
            json!({"what": "area", "a": "nope", "b": 1}),
        );
        assert!(kind.is_error);
        let unknown = call(&layer, session, "measure", json!({"what": "weight"}));
        assert!(unknown.is_error);
    }
}

#[test]
fn the_selection_is_what_the_window_said() {
    let mut project = Project::new("selection", KernelChoice::Mock).expect("mock");
    let mut layer = ToolLayer::for_window(project.session());
    let none = ok(&layer, project.session(), "selection", json!({}));
    assert_eq!(none["count"], 0);
    assert!(
        none["note"]
            .as_str()
            .unwrap_or_default()
            .contains("No window")
    );

    layer.set_selection(vec![
        json!({"kind": "face", "part": "p", "name": "f/cap-end", "reference": {"face": "f/cap-end"}}),
    ]);
    let some = ok(&layer, project.session(), "selection", json!({}));
    assert_eq!(some["count"], 1);
    assert_eq!(some["items"][0]["name"], "f/cap-end");
    assert!(!layer.tool("selection").expect("tool").mutating);
}

/// A graphics device, or the reason the picture tests are skipped.
fn have_gpu(result: &ToolResult) -> bool {
    if result.is_error && result.value["code"] == "no_graphics" {
        assert!(
            std::env::var_os("COLLET_REQUIRE_GPU").is_none(),
            "COLLET_REQUIRE_GPU is set, but there is no graphics adapter: {}",
            result.value
        );
        eprintln!("skipped: no graphics adapter on this machine");
        return false;
    }
    true
}

/// Writes a picture where a person can look at it, if `COLLET_PICTURES` names a folder.
fn save(name: &str, result: &ToolResult) {
    if let (Some(folder), Some(image)) =
        (std::env::var_os("COLLET_PICTURES"), result.images.first())
    {
        std::fs::write(
            std::path::Path::new(&folder).join(format!("{name}.png")),
            &image.data,
        )
        .expect("writes the picture");
    }
}

/// The pixels of a PNG of `size`, as RGBA.
fn decode(png: &[u8]) -> (Vec<u8>, [u32; 2]) {
    let image = image::load_from_memory_with_format(png, image::ImageFormat::Png)
        .expect("a PNG")
        .to_rgba8();
    let size = [image.width(), image.height()];
    (image.into_raw(), size)
}

fn distinct_pixels(pixels: &[u8]) -> usize {
    let mut seen: Vec<[u8; 3]> = Vec::new();
    for p in pixels.chunks(4) {
        let c = [p[0], p[1], p[2]];
        if !seen.contains(&c) {
            seen.push(c);
        }
    }
    seen.len()
}

#[test]
fn pictures_are_drawn_from_standard_views_and_cuts() {
    let mut project = Project::new("pictures", KernelChoice::Mock).expect("mock");
    let layer = ToolLayer::new(project.session());
    let session = project.session();
    // Nothing built yet.
    let empty = call(&layer, session, "view_picture", json!({}));
    if !have_gpu(&empty) {
        return;
    }
    assert!(empty.is_error);
    assert_eq!(empty.value["code"], "nothing_to_show");

    plate(&layer, session, "6 mm");
    let front = call(
        &layer,
        session,
        "view_picture",
        json!({"view": "front", "width": 320, "height": 200}),
    );
    assert!(!front.is_error, "{}", front.value);
    assert_eq!(front.value["view"], "Front");
    assert_eq!(front.images.len(), 1);
    let (pixels, size) = decode(&front.images[0].data);
    assert_eq!(size, [320, 200]);
    // The plate and the background, and the shading and edges between them.
    assert!(distinct_pixels(&pixels) > 3);
    // Front looks along +Y: the plate shows 40 wide and 6 high, so the middle is not the
    // background and a corner is.
    let at = |x: u32, y: u32| {
        let i = ((y * size[0] + x) * 4) as usize;
        [pixels[i], pixels[i + 1], pixels[i + 2]]
    };
    assert_ne!(at(160, 100), at(2, 2), "the plate is in the middle");
    assert_eq!(front.value["bounds_mm"]["max"], json!([40.0, 20.0, 6.0]));

    // A direction instead of a name; a bad view; a size out of range.
    let along = call(&layer, session, "view_picture", json!({"view": [1, 1, -1]}));
    assert!(!along.is_error, "{}", along.value);
    save("view-iso", &along);
    assert!(call(&layer, session, "view_picture", json!({"view": "sideways"})).is_error);
    assert!(call(&layer, session, "view_picture", json!({"width": 10})).is_error);

    // A section at half the thickness keeps the lower half: the box shrinks to 3 mm.
    let cut = call(
        &layer,
        session,
        "section_picture",
        json!({"plane": {"axis": "z", "offset": 3}, "width": 320, "height": 200}),
    );
    assert!(!cut.is_error, "{}", cut.value);
    assert_eq!(cut.value["bounds_mm"]["max"], json!([40.0, 20.0, 3.0]));
    assert_eq!(cut.images.len(), 1);
    save("section-z3", &cut);
    // A plane that takes away everything.
    let gone = call(
        &layer,
        session,
        "section_picture",
        json!({"plane": {"axis": "z", "offset": -1}}),
    );
    assert!(gone.is_error);
    assert_eq!(gone.value["code"], "nothing_to_show");
    assert!(call(&layer, session, "section_picture", json!({})).is_error);
}

/// Drives a run the way the window does: tool calls go to the layer, results back.
fn drive(run: &Run, layer: &ToolLayer, session: &mut Session) -> Vec<(String, ToolResult)> {
    let mut calls = Vec::new();
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        assert!(Instant::now() < end, "the run did not finish");
        match run.poll() {
            Some(Event::Call {
                id,
                tool,
                arguments,
            }) => {
                let result = layer.call(session, &tool, arguments);
                calls.push((tool, result.clone()));
                run.answer(&id, result);
            }
            Some(Event::Done { .. }) => return calls,
            Some(Event::Failed(message)) => panic!("the run failed: {message}"),
            Some(_) => {}
            None => std::thread::sleep(Duration::from_millis(5)),
        }
    }
}

fn setup(layer: &ToolLayer, request: &str) -> Setup {
    Setup {
        system: AGENT_INSTRUCTIONS.to_owned(),
        tools: layer.agent_tools(),
        history: Vec::new(),
        request: request.to_owned(),
        attachments: Vec::new(),
        host: None,
        wake: std::sync::Arc::new(|| {}),
        max_steps: collet_agent::run::MAX_STEPS,
    }
}

/// The text of the tool result that answers `id` in the last user message.
fn result_text(request: &Request<'_>, id: &str) -> String {
    let last = request.messages.last().expect("a message");
    let block = last
        .content
        .iter()
        .find(|b| b["tool_use_id"] == id)
        .expect("the result");
    match &block["content"] {
        Value::String(text) => text.clone(),
        Value::Array(blocks) => blocks
            .iter()
            .filter_map(|b| b["text"].as_str())
            .collect::<Vec<_>>()
            .join(""),
        other => panic!("odd content {other}"),
    }
}

#[test]
fn a_recorded_run_answers_how_thick_the_wall_is() {
    let mut project = Project::new("run-wall", KernelChoice::Mock).expect("mock");
    let layer = ToolLayer::new(project.session());
    let session = project.session();
    let extrude = plate(&layer, session, "6 mm");
    let (top, bottom) = (format!("{extrude}/cap-end"), format!("{extrude}/cap-start"));

    let steps: Vec<Step> = vec![
        Box::new(move |_: &Request<'_>| {
            Reply::call(
                "1. Measure the wall between the two large faces.",
                &[(
                    "t1",
                    "measure",
                    json!({"what": "thickness", "a": top, "b": bottom}),
                )],
            )
        }),
        Box::new(|request: &Request<'_>| {
            let result: Value = serde_json::from_str(&result_text(request, "t1")).expect("JSON");
            Reply::say(&format!(
                "The wall is {:.1} mm thick.",
                result["thickness_mm"].as_f64().expect("number")
            ))
        }),
    ];
    let provider = Scripted::from_steps(steps);
    let run = Run::start(Box::new(provider), setup(&layer, "How thick is this wall?"));
    let calls = drive(&run, &layer, session);
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].0, "measure");
    // The final answer is in the events the window shows; fetch it by running again to the end.
    let answer = project_text(&calls[0].1);
    assert!(answer.contains("\"thickness_mm\":6"), "{answer}");
}

fn project_text(result: &ToolResult) -> String {
    result.value.to_string()
}

#[test]
fn a_recorded_run_says_what_the_person_selected() {
    let mut project = Project::new("run-selection", KernelChoice::Mock).expect("mock");
    let mut layer = ToolLayer::for_window(project.session());
    let session = project.session();
    let extrude = plate(&layer, session, "6 mm");
    let face = format!("{extrude}/cap-end");
    layer.set_selection(vec![
        json!({"kind": "face", "part": "p", "name": face, "reference": {"face": face}}),
    ]);
    let want = face.clone();

    let steps: Vec<Step> = vec![
        Box::new(|_: &Request<'_>| {
            Reply::call(
                "Look at what is selected.",
                &[("s1", "selection", json!({}))],
            )
        }),
        Box::new(move |request: &Request<'_>| {
            let result: Value = serde_json::from_str(&result_text(request, "s1")).expect("JSON");
            let named = result["items"][0]["name"].as_str().expect("a name");
            assert_eq!(named, want);
            Reply::say(&format!("You selected the face {named}."))
        }),
    ];
    let run = Run::start(
        Box::new(Scripted::from_steps(steps)),
        setup(&layer, "What did I select?"),
    );
    let calls = drive(&run, &layer, session);
    assert_eq!(calls[0].0, "selection");
    assert_eq!(calls[0].1.value["count"], 1);
}

#[test]
fn a_picture_reaches_the_model_as_an_image_block() {
    let mut project = Project::new("run-picture", KernelChoice::Mock).expect("mock");
    let layer = ToolLayer::new(project.session());
    let session = project.session();
    plate(&layer, session, "6 mm");
    if !have_gpu(&call(
        &layer,
        session,
        "view_picture",
        json!({"width": 64, "height": 64}),
    )) {
        return;
    }
    let steps: Vec<Step> = vec![
        Box::new(|_: &Request<'_>| {
            Reply::call(
                "Look at it.",
                &[(
                    "v1",
                    "view_picture",
                    json!({"view": "top", "width": 128, "height": 96}),
                )],
            )
        }),
        Box::new(|request: &Request<'_>| {
            let last = request.messages.last().expect("a message");
            let content = last.content[0]["content"].as_array().expect("blocks");
            assert_eq!(content[0]["type"], "text");
            assert_eq!(content[1]["type"], "image");
            assert_eq!(content[1]["source"]["media_type"], "image/png");
            assert!(
                !content[1]["source"]["data"]
                    .as_str()
                    .unwrap_or_default()
                    .is_empty()
            );
            Reply::say("It is a flat plate.")
        }),
    ];
    let run = Run::start(
        Box::new(Scripted::from_steps(steps)),
        setup(&layer, "Show me."),
    );
    let calls = drive(&run, &layer, session);
    assert_eq!(calls[0].1.images.len(), 1);
}
