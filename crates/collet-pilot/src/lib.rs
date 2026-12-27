//! The test pilot: the window hosted headless in an `egui_kittest` harness, driven by tool
//! calls (R4-9). A call is a click, a key, a drag, a screenshot or a read of the model; the
//! result is JSON. `main.rs` serves these over MCP; the tests call them directly.
//!
//! Elements are found by their accessibility label, as a person finds them by reading the
//! screen, or by pixel position. Nothing here changes the model except through the window.

pub mod script;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use collet_agent::ToolLayer;
use collet_agent::provider::ProviderFactory;
use collet_app_core::KernelChoice;
use collet_ui::agent::Status as AgentStatus;
use collet_ui::{App, Options};
use eframe::egui::{self, accesskit::Role};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT as _, Queryable as _};
use serde_json::{Value, json};

/// The window size the pilot runs at.
pub const SIZE: (f32, f32) = (1280.0, 800.0);

/// The window and the folder its screenshots go to.
pub struct Pilot {
    harness: Harness<'static, App>,
    layer: ToolLayer,
    shots: PathBuf,
    taken: usize,
}

/// True if this machine has a graphics adapter (a software one counts).
pub fn can_draw() -> bool {
    let instance =
        eframe::wgpu::Instance::new(eframe::wgpu::InstanceDescriptor::new_without_display_handle());
    !pollster::block_on(instance.enumerate_adapters(eframe::wgpu::Backends::all())).is_empty()
}

/// A tool as the pilot lists it.
pub struct ToolInfo {
    /// The tool's name.
    pub name: String,
    /// What it does.
    pub description: String,
    /// JSON Schema of its arguments.
    pub schema: Value,
    /// True if it does not change the project.
    pub read_only: bool,
}

impl Pilot {
    /// Opens the window on `project` (an existing project folder) with `kernel`.
    pub fn new(
        project: PathBuf,
        kernel: Option<KernelChoice>,
        shots: PathBuf,
    ) -> Result<Self, String> {
        Self::with_provider(project, kernel, shots, None)
    }

    /// Opens the window on `project` with `kernel` and an optional scripted agent provider
    /// (never touches the OS keychain or network).
    pub fn with_provider(
        project: PathBuf,
        kernel: Option<KernelChoice>,
        shots: PathBuf,
        provider: Option<Arc<dyn ProviderFactory>>,
    ) -> Result<Self, String> {
        std::fs::create_dir_all(&shots).map_err(|e| format!("{}: {e}", shots.display()))?;
        let options = Options {
            project: Some(project),
            kernel,
            settings: None,
        };
        let mut harness = Harness::builder()
            .with_size(egui::vec2(SIZE.0, SIZE.1))
            .wgpu()
            .build_eframe(|cc| App::new(cc, &options));
        if let Some(factory) = provider {
            harness.state_mut().agent_mut().use_provider(factory);
        }
        harness.run();
        let session = harness
            .state()
            .model()
            .session
            .as_ref()
            .ok_or("the window could not open the project")?;
        let layer = ToolLayer::for_window(session);
        Ok(Self {
            harness,
            layer,
            shots,
            taken: 0,
        })
    }

    /// The tools: the window tools, then the read-only model tools.
    pub fn tools(&self) -> Vec<ToolInfo> {
        let label = json!({"type": "string", "description": "Accessibility label of the element (exact), as `ui_tree` shows it"});
        let role = json!({"type": "string", "description": "Only elements with this role (Button, Tab, TextInput, ...)"});
        let x = json!({"type": "number", "description": "Pixel x in the window"});
        let y = json!({"type": "number", "description": "Pixel y in the window"});
        let index = json!({"type": "integer", "description": "Which match, when several elements have the label (0 = first, in tree order)"});
        let modifiers =
            json!({"type": "array", "items": {"enum": ["ctrl", "shift", "alt", "command"]}});
        let target = json!({"type": "object", "properties": {"label": label, "role": role, "index": index, "x": x, "y": y}});
        let tool = |name: &str, description: &str, props: Value, read_only: bool| ToolInfo {
            name: name.to_owned(),
            description: description.to_owned(),
            schema: json!({"type": "object", "properties": props}),
            read_only,
        };
        let mut tools = vec![
            tool(
                "ui_tree",
                "The window's accessibility nodes: role, label, value, rectangle, enabled. \
                 Unlabelled nodes are left out unless `all`. `filter` keeps labels containing it.",
                json!({"filter": {"type": "string"}, "all": {"type": "boolean"}}),
                true,
            ),
            tool(
                "ui_click",
                "Click an element by label (or role+label, index) or at pixel x,y. Button \
                 left (default), right or middle; modifiers are held around the click.",
                json!({"label": label, "role": role, "index": index, "x": x, "y": y,
                       "button": {"enum": ["left", "right", "middle"]}, "modifiers": modifiers}),
                false,
            ),
            tool(
                "ui_drag",
                "Press at `from`, move to `to` in steps, release. Each end is {label|x,y}.",
                json!({"from": target, "to": target, "modifiers": modifiers}),
                false,
            ),
            tool(
                "ui_type",
                "Type text into the element that has the keyboard focus (click a field first).",
                json!({"text": {"type": "string"}}),
                false,
            ),
            tool(
                "ui_key",
                "Press a key with modifiers held, e.g. Enter, Escape, Delete, A, F2.",
                json!({"key": {"type": "string"}, "modifiers": modifiers}),
                false,
            ),
            tool(
                "ui_hover",
                "Move the pointer onto an element or position (menus open, snapping sees it).",
                json!({"label": label, "role": role, "index": index, "x": x, "y": y}),
                false,
            ),
            tool(
                "ui_sketch_point",
                "Where sketch point (x, y), in the open sketch's own millimetres, is on screen: \
                 pixel x,y to pass to ui_click. Only while a sketch is open.",
                json!({"x": x, "y": y}),
                true,
            ),
            tool(
                "ui_wait",
                "Run this many frames (default 5), for animations and rebuilds to settle.",
                json!({"frames": {"type": "integer"}}),
                true,
            ),
            tool(
                "ui_screenshot",
                "Draw the window to a PNG in the pilot's picture folder; returns the path.",
                json!({"name": {"type": "string", "description": "Part of the file name"}}),
                true,
            ),
        ];
        for t in self.layer.tools().iter().filter(|t| !t.mutating) {
            tools.push(ToolInfo {
                name: t.name.clone(),
                description: format!("(read-only, on the open project) {}", t.description),
                schema: t.input_schema.clone(),
                read_only: true,
            });
        }
        tools
    }

    /// Runs one tool call. `Err` is a failed call, as text for the agent.
    pub fn call(&mut self, tool: &str, args: &Value) -> Result<Value, String> {
        let result = match tool {
            "ui_tree" => Ok(self.tree(args)),
            "ui_click" => self.click(args),
            "ui_drag" => self.drag(args),
            "ui_type" => self.type_text(args),
            "ui_key" => self.key(args),
            "ui_hover" => self.hover(args),
            "ui_sketch_point" => self.sketch_point(args),
            "ui_wait" => {
                let frames = args["frames"].as_u64().unwrap_or(5).clamp(1, 600);
                self.frames(frames);
                Ok(json!({"frames": frames}))
            }
            "ui_screenshot" => self.screenshot(args),
            _ => self.model_tool(tool, args),
        };
        result.map(|mut value| {
            if let (Value::Object(map), Some(notice)) = (&mut value, self.notice()) {
                map.insert("notice".into(), json!(notice));
            }
            value
        })
    }

    /// The message line of the window, if it shows one.
    fn notice(&self) -> Option<String> {
        self.harness
            .state()
            .model()
            .notice
            .as_ref()
            .map(|n| n.text.clone())
    }

    fn frames(&mut self, n: u64) {
        for _ in 0..n {
            // Step, never `run()`: an open floating window or a running agent turn keeps
            // asking for frames, so `run()` would not settle.
            self.harness.step();
            if self.harness.state().agent().status == AgentStatus::Working {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }

    fn settle(&mut self) {
        for _ in 0..2 {
            // A running agent turn keeps asking for frames: step it, settle the rest.
            if self.harness.state().agent().status == AgentStatus::Working {
                self.harness.step();
                continue;
            }
            // A preview on its way (a typed value resting, a build in the worker) shows a
            // spinner, which asks for frames until the build is in: step until it is.
            let _ = self.harness.try_run();
            for _ in 0..600 {
                if !self.previewing() {
                    break;
                }
                self.harness.step();
                std::thread::sleep(Duration::from_millis(5));
            }
            let _ = self.harness.try_run();
        }
    }

    /// True while a panel's preview is not on screen yet.
    fn previewing(&self) -> bool {
        self.harness
            .state()
            .model()
            .editing
            .as_ref()
            .is_some_and(|e| e.building())
    }

    fn tree(&self, args: &Value) -> Value {
        let filter = args["filter"].as_str();
        let all = args["all"].as_bool().unwrap_or(false);
        let nodes: Vec<Value> = self
            .harness
            .root()
            .children_recursive()
            .filter_map(|node| {
                let ak = node.accesskit_node();
                let label = ak.label().or_else(|| ak.placeholder().map(str::to_owned));
                let value = ak.value();
                if !all && label.is_none() && value.is_none() {
                    return None;
                }
                if let Some(f) = filter
                    && !label.as_deref().is_some_and(|l| l.contains(f))
                {
                    return None;
                }
                let r = node.rect();
                Some(json!({
                    "role": format!("{:?}", ak.role()),
                    "label": label,
                    "value": value,
                    "rect": [r.min.x, r.min.y, r.max.x, r.max.y],
                    "enabled": !ak.is_disabled(),
                }))
            })
            .collect();
        json!({"size": [SIZE.0, SIZE.1], "count": nodes.len(), "nodes": nodes})
    }

    /// Where a target is on screen: its centre.
    fn locate(&self, target: &Value) -> Result<egui::Pos2, String> {
        if let Some(label) = target["label"].as_str() {
            let role = target["role"].as_str().map(role_named).transpose()?;
            let index = target["index"].as_u64().unwrap_or(0) as usize;
            let mut found: Vec<egui::Rect> = self
                .harness
                .query_all_by_label(label)
                .filter(|n| role.is_none_or(|r| n.accesskit_node().role() == r))
                .map(|n| n.rect())
                .collect();
            if found.is_empty() {
                found = self
                    .harness
                    .root()
                    .children_recursive()
                    .filter(|n| {
                        let ak = n.accesskit_node();
                        ak.placeholder() == Some(label) && role.is_none_or(|r| ak.role() == r)
                    })
                    .map(|n| n.rect())
                    .collect();
            }
            if found.is_empty() {
                return Err(format!(
                    "nothing is labelled `{label}`; look at `ui_tree` (filter: \"{label}\")"
                ));
            }
            if index >= found.len() {
                return Err(format!(
                    "`{label}` has {} matches, index {index} is out of range",
                    found.len()
                ));
            }
            return Ok(found.swap_remove(index).center());
        }
        match (target["x"].as_f64(), target["y"].as_f64()) {
            (Some(x), Some(y)) => Ok(egui::pos2(x as f32, y as f32)),
            _ => Err("give a `label` or both `x` and `y`".to_owned()),
        }
    }

    fn click(&mut self, args: &Value) -> Result<Value, String> {
        let pos = self.locate(args)?;
        let button = match args["button"].as_str().unwrap_or("left") {
            "left" => egui::PointerButton::Primary,
            "right" => egui::PointerButton::Secondary,
            "middle" => egui::PointerButton::Middle,
            other => return Err(format!("unknown button `{other}`")),
        };
        let modifiers = modifiers_of(args)?;
        self.harness.hover_at(pos);
        self.harness.event(egui::Event::ModifiersChanged(modifiers));
        self.harness.run_ok();
        // Step once while the pointer button is held down: `egui::Area` requests a repaint on
        // every frame while a button is pressed over a floating `egui::Window`, so calling
        // `Harness::run()` before release would never settle.
        for pressed in [true, false] {
            self.harness.event(egui::Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers,
            });
            self.harness.step();
        }
        self.harness
            .event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
        self.settle();
        Ok(json!({"clicked": [pos.x, pos.y]}))
    }

    fn hover(&mut self, args: &Value) -> Result<Value, String> {
        let pos = self.locate(args)?;
        self.harness.hover_at(pos);
        self.settle();
        Ok(json!({"at": [pos.x, pos.y]}))
    }

    fn drag(&mut self, args: &Value) -> Result<Value, String> {
        let from = self.locate(&args["from"])?;
        let to = self.locate(&args["to"])?;
        let modifiers = modifiers_of(args)?;
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers,
        };
        self.harness.hover_at(from);
        self.harness.event(egui::Event::ModifiersChanged(modifiers));
        self.settle();
        self.harness.event(button(from, true));
        self.harness.step();
        let steps = 12;
        for i in 1..=steps {
            let pos = from + (to - from) * (i as f32 / steps as f32);
            self.harness.event(egui::Event::PointerMoved(pos));
            self.harness.step();
        }
        self.harness.event(button(to, false));
        self.harness
            .event(egui::Event::ModifiersChanged(egui::Modifiers::NONE));
        self.settle();
        Ok(json!({"from": [from.x, from.y], "to": [to.x, to.y]}))
    }

    fn type_text(&mut self, args: &Value) -> Result<Value, String> {
        let text = args["text"].as_str().ok_or("`text` is required")?;
        self.harness.event(egui::Event::Text(text.to_owned()));
        self.settle();
        Ok(json!({"typed": text}))
    }

    fn key(&mut self, args: &Value) -> Result<Value, String> {
        let name = args["key"].as_str().ok_or("`key` is required")?;
        let key = egui::Key::from_name(name).ok_or_else(|| format!("unknown key `{name}`"))?;
        let modifiers = modifiers_of(args)?;
        self.harness.key_press_modifiers(modifiers, key);
        self.settle();
        Ok(json!({"pressed": name}))
    }

    fn sketch_point(&self, args: &Value) -> Result<Value, String> {
        let (Some(x), Some(y)) = (args["x"].as_f64(), args["y"].as_f64()) else {
            return Err("give `x` and `y`".to_owned());
        };
        let state = self.harness.state();
        let editor = state
            .model()
            .sketch
            .editor
            .as_ref()
            .ok_or("no sketch is open")?;
        let view = self
            .harness
            .query_all_by_label("3D view")
            .map(|n| n.rect())
            .max_by(|a, b| a.area().total_cmp(&b.area()))
            .ok_or("the window has no 3D view")?;
        let pos = state
            .view()
            .on_screen(view, editor.plane.at(glam::DVec2::new(x, y)));
        Ok(json!({"x": pos.x, "y": pos.y}))
    }

    fn screenshot(&mut self, args: &Value) -> Result<Value, String> {
        self.settle();
        let picture = self.harness.render()?;
        self.taken += 1;
        let name: String = args["name"]
            .as_str()
            .unwrap_or("window")
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect();
        let path = self.shots.join(format!("{:03}-{name}.png", self.taken));
        picture
            .save(&path)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(json!({
            "path": path.display().to_string(),
            "size": [picture.width(), picture.height()],
        }))
    }

    fn model_tool(&mut self, tool: &str, args: &Value) -> Result<Value, String> {
        if !self.layer.tool(tool).is_some_and(|t| !t.mutating) {
            return Err(format!(
                "no tool `{tool}`: the pilot offers the ui_* tools and the read-only model tools"
            ));
        }
        let model = self.harness.state_mut().model_mut();
        self.layer.set_selection(model.selection.to_json());
        let session = model.session.as_mut().ok_or("no project is open")?;
        let result = self.layer.call(session, tool, args.clone());
        if result.is_error {
            Err(result.value.to_string())
        } else {
            Ok(result.value)
        }
    }
}

fn modifiers_of(args: &Value) -> Result<egui::Modifiers, String> {
    let mut m = egui::Modifiers::NONE;
    for name in args["modifiers"].as_array().into_iter().flatten() {
        match name.as_str().unwrap_or_default() {
            "ctrl" => {
                m.ctrl = true;
                m.command = true;
            }
            "command" => m.command = true,
            "shift" => m.shift = true,
            "alt" => m.alt = true,
            other => return Err(format!("unknown modifier `{other}`")),
        }
    }
    Ok(m)
}

fn role_named(name: &str) -> Result<Role, String> {
    let all = [
        Role::Button,
        Role::Tab,
        Role::TextInput,
        Role::MultilineTextInput,
        Role::CheckBox,
        Role::RadioButton,
        Role::ComboBox,
        Role::Label,
        Role::MenuItem,
        Role::Slider,
        Role::TreeItem,
        Role::Link,
        Role::Window,
        Role::Dialog,
    ];
    all.into_iter()
        .find(|r| format!("{r:?}").eq_ignore_ascii_case(name))
        .ok_or_else(|| format!("unknown role `{name}`"))
}
