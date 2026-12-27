//! Which feature tools there are and how they are grouped: one table behind the ribbon,
//! the Insert menu and the command palette.
//!
//! As SolidWorks' CommandManager, related tools share one button with a flyout arrow (swept
//! and lofted bosses and cuts, fillet and full round, the patterns, reference geometry), and
//! the Insert menu lists them in the same sections. A feature type this file does not know
//! (a script, a plugin) is put at the end under its own label, so nothing registered is
//! ever missing.

use collet_app_core::KindInfo;
use serde_json::{Map, Value, json};

use crate::settings::Layout;

/// A button that starts a new feature.
#[derive(Debug, Clone, PartialEq)]
pub struct Tool {
    /// The words on the button.
    pub label: String,
    /// The feature type it makes.
    pub type_name: String,
    /// What the new feature's definition starts with, besides the type's defaults.
    pub seed: Map<String, Value>,
    /// What the pointer resting on it says.
    pub hint: String,
    /// The key of its picture ([`crate::icons::of`]).
    pub icon: String,
}

/// Where a tool is listed in the Insert menu, as SolidWorks has it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    /// Features that add material.
    BossBase,
    /// Features that remove it.
    Cut,
    /// Features applied to bodies.
    Features,
    /// Patterns and mirror.
    Pattern,
    /// Sheet metal walls.
    SheetMetal,
    /// Welded frames.
    Weldments,
    /// Planes, axes, points and coordinate systems.
    Reference,
    /// Scripts and plugins.
    Custom,
}

impl Section {
    /// The sections in the order of the menu.
    pub const ALL: [Section; 8] = [
        Section::BossBase,
        Section::Cut,
        Section::Features,
        Section::Pattern,
        Section::SheetMetal,
        Section::Weldments,
        Section::Reference,
        Section::Custom,
    ];

    /// The name of the submenu.
    pub fn name(self) -> &'static str {
        match self {
            Section::BossBase => "Boss/Base",
            Section::Cut => "Cut",
            Section::Features => "Features",
            Section::Pattern => "Pattern/Mirror",
            Section::SheetMetal => "Sheet Metal",
            Section::Weldments => "Weldments",
            Section::Reference => "Reference Geometry",
            Section::Custom => "Custom",
        }
    }
}

/// One place on the ribbon.
#[derive(Debug, Clone, PartialEq)]
pub enum Slot {
    /// A button of its own.
    One(Tool),
    /// Tools behind one button: the last one used is its face.
    Group {
        /// What the group is called, and the key its last use is remembered under.
        name: &'static str,
        /// The tools, in the order of the flyout; never empty.
        tools: Vec<Tool>,
    },
    /// The reference geometry dropdown, which never takes a face of its own.
    Reference(Vec<Tool>),
}

impl Slot {
    /// The tools in the slot.
    pub fn tools(&self) -> &[Tool] {
        match self {
            Slot::One(tool) => std::slice::from_ref(tool),
            Slot::Group { tools, .. } | Slot::Reference(tools) => tools,
        }
    }
}

/// A tool's picture is its feature type's, unless it starts with an operation or kind of
/// its own (boss and cut are both an extrude, and look different).
fn tool(label: &str, type_name: &str, seed: Value, hint: &str) -> Tool {
    let variant = seed["operation"].as_str().or_else(|| seed["kind"].as_str());
    Tool {
        label: label.to_owned(),
        type_name: type_name.to_owned(),
        icon: match variant {
            Some(variant) => format!("{type_name}:{variant}"),
            None => type_name.to_owned(),
        },
        seed: seed.as_object().cloned().unwrap_or_default(),
        hint: hint.to_owned(),
    }
}

/// The built-in tools of the SolidWorks layout with the section of each.
fn solidworks() -> Vec<(Option<&'static str>, Section, Tool)> {
    use Section::{BossBase, Cut, Features, Pattern};
    let join = || json!({"operation": "join"});
    let cut = || json!({"operation": "cut"});
    let swept = Some("Sweep and Loft");
    let fillet = Some("Fillet");
    let pattern = Some("Pattern");
    vec![
        (
            None,
            BossBase,
            tool(
                "Extruded Boss/Base",
                "builtin/extrude",
                join(),
                "Extrudes a sketch and adds it to the body",
            ),
        ),
        (
            None,
            Cut,
            tool(
                "Extruded Cut",
                "builtin/extrude",
                cut(),
                "Extrudes a sketch and removes it from the body",
            ),
        ),
        (
            None,
            BossBase,
            tool(
                "Revolved Boss/Base",
                "builtin/revolve",
                join(),
                "Turns a sketch about a line and adds it to the body",
            ),
        ),
        (
            None,
            Cut,
            tool(
                "Revolved Cut",
                "builtin/revolve",
                cut(),
                "Turns a sketch about a line and removes it from the body",
            ),
        ),
        (
            swept,
            BossBase,
            tool(
                "Swept Boss/Base",
                "builtin/sweep",
                join(),
                "Sweeps a profile along a path and adds it to the body",
            ),
        ),
        (
            swept,
            Cut,
            tool(
                "Swept Cut",
                "builtin/sweep",
                cut(),
                "Sweeps a profile along a path and removes it from the body",
            ),
        ),
        (
            swept,
            BossBase,
            tool(
                "Helical Boss/Base",
                "builtin/coil",
                join(),
                "Carries a profile round a helix, as for a spring, and adds it",
            ),
        ),
        (
            swept,
            Cut,
            tool(
                "Helical Cut",
                "builtin/coil",
                cut(),
                "Carries a profile round a helix and removes it, as for a thread",
            ),
        ),
        (
            swept,
            BossBase,
            tool(
                "Lofted Boss/Base",
                "builtin/loft",
                join(),
                "Lofts between profiles and adds it to the body",
            ),
        ),
        (
            swept,
            Cut,
            tool(
                "Lofted Cut",
                "builtin/loft",
                cut(),
                "Lofts between profiles and removes it from the body",
            ),
        ),
        (
            None,
            Features,
            tool("Hole", "builtin/hole", json!({}), "Drills holes on a face"),
        ),
        (
            None,
            Features,
            tool(
                "Thread",
                "builtin/thread",
                json!({}),
                "Cuts an ISO metric thread on a shaft or in a hole",
            ),
        ),
        (
            fillet,
            Features,
            tool("Fillet", "builtin/fillet", json!({}), "Rounds edges"),
        ),
        (
            fillet,
            Features,
            tool(
                "Full Round",
                "builtin/full_round",
                json!({}),
                "Replaces a face with a round tangent to its two neighbours",
            ),
        ),
        (
            fillet,
            Features,
            tool(
                "Face Fillet",
                "builtin/face_fillet",
                json!({}),
                "Rounds between two faces, consuming what lies between them",
            ),
        ),
        (
            None,
            Features,
            tool("Chamfer", "builtin/chamfer", json!({}), "Bevels edges"),
        ),
        (
            None,
            Features,
            tool("Shell", "builtin/shell", json!({}), "Hollows a body inward"),
        ),
        (
            None,
            Features,
            tool(
                "Rib",
                "builtin/rib",
                json!({}),
                "Thickens an open sketch into a wall up to the next faces",
            ),
        ),
        (
            None,
            Features,
            tool(
                "Combine",
                "builtin/combine",
                json!({}),
                "Adds, subtracts or intersects bodies",
            ),
        ),
        (
            None,
            Features,
            tool(
                "Move/Copy Bodies",
                "builtin/move_body",
                json!({}),
                "Moves, turns or copies bodies",
            ),
        ),
        (
            None,
            Features,
            tool(
                "Delete/Keep Body",
                "builtin/delete_body",
                json!({}),
                "Deletes bodies, or all bodies but the picked ones",
            ),
        ),
        (
            None,
            Features,
            tool(
                "Part",
                "builtin/insert_part",
                json!({}),
                "Inserts the bodies of another part, linked to it",
            ),
        ),
        (
            None,
            Features,
            tool(
                "Draft",
                "builtin/draft",
                json!({}),
                "Tilts faces relative to a neutral plane",
            ),
        ),
        (
            None,
            Features,
            tool(
                "Move Face",
                "builtin/move_face",
                json!({}),
                "Offsets or moves faces of a body, also an imported one",
            ),
        ),
        (
            None,
            Features,
            tool(
                "Delete Face",
                "builtin/delete_face",
                json!({}),
                "Removes faces and closes the gap with the faces around them",
            ),
        ),
        (
            pattern,
            Pattern,
            tool(
                "Linear Pattern",
                "builtin/pattern",
                json!({}),
                "Repeats a feature along a direction",
            ),
        ),
        (
            pattern,
            Pattern,
            tool(
                "Circular Pattern",
                "builtin/pattern",
                json!({"kind": "circular"}),
                "Repeats a feature around an axis",
            ),
        ),
        (
            pattern,
            Pattern,
            tool(
                "Mirror",
                "builtin/mirror",
                json!({}),
                "Mirrors a feature about a plane",
            ),
        ),
        (
            None,
            Section::SheetMetal,
            tool(
                "Base Flange/Tab",
                "builtin/base_flange",
                json!({}),
                "A sheet metal wall from a sketch: a flat plate or tab, or a bent profile",
            ),
        ),
        (
            None,
            Section::Weldments,
            tool(
                "Structural Member",
                "builtin/structural_member",
                json!({}),
                "Runs a tube, angle, channel or flat along the lines of a sketch",
            ),
        ),
        (
            None,
            Section::Weldments,
            tool(
                "Trim/Extend",
                "builtin/trim_member",
                json!({}),
                "Cuts or lengthens members up to a face",
            ),
        ),
        (
            None,
            Section::Weldments,
            tool(
                "Gusset",
                "builtin/gusset",
                json!({}),
                "A triangular plate in the corner between two faces",
            ),
        ),
        (
            None,
            Section::Weldments,
            tool(
                "End Cap",
                "builtin/end_cap",
                json!({}),
                "Closes the end of a tube with a plate",
            ),
        ),
        (
            None,
            Section::Weldments,
            tool(
                "Weld Bead",
                "builtin/weld_bead",
                json!({}),
                "Marks the edges that are welded; adds no material",
            ),
        ),
        (
            None,
            Section::SheetMetal,
            tool(
                "Edge Flange",
                "builtin/edge_flange",
                json!({}),
                "Bends a wall up from an edge of the sheet",
            ),
        ),
        (
            None,
            Section::SheetMetal,
            tool(
                "Convert to Sheet Metal",
                "builtin/convert_to_sheet",
                json!({}),
                "Makes a sheet of a solid that already has its bends",
            ),
        ),
        (
            None,
            Section::SheetMetal,
            tool(
                "Miter Flange",
                "builtin/miter_flange",
                json!({}),
                "Runs a sketched profile along edges of the sheet, mitred at the corners",
            ),
        ),
        (
            None,
            Section::SheetMetal,
            tool(
                "Corner Relief",
                "builtin/corner_relief",
                json!({}),
                "Notches the corners where bends meet",
            ),
        ),
        (
            None,
            Section::SheetMetal,
            tool(
                "Closed Corner",
                "builtin/closed_corner",
                json!({}),
                "Runs two flanges on to meet at their corner",
            ),
        ),
        (
            None,
            Section::SheetMetal,
            tool(
                "Hem",
                "builtin/hem",
                json!({}),
                "Folds an edge of the sheet back on itself",
            ),
        ),
        (
            None,
            Section::SheetMetal,
            tool(
                "Jog",
                "builtin/jog",
                json!({}),
                "Steps the sheet along a drawn line",
            ),
        ),
        (
            None,
            Section::SheetMetal,
            tool(
                "Sketched Bend",
                "builtin/sketched_bend",
                json!({}),
                "Bends the sheet along a drawn line",
            ),
        ),
    ]
}

/// The built-in tools of the Onshape layout: one tool per operation-neutral feature, with
/// the same groups.
fn onshape() -> Vec<(Option<&'static str>, Section, Tool)> {
    let swept = Some("Sweep and Loft");
    let mut tools = vec![
        (
            None,
            Section::BossBase,
            tool(
                "Extrude",
                "builtin/extrude",
                json!({}),
                "Extrudes a sketch: new, add, remove or intersect",
            ),
        ),
        (
            None,
            Section::BossBase,
            tool(
                "Revolve",
                "builtin/revolve",
                json!({}),
                "Turns a sketch about a line: new, add, remove or intersect",
            ),
        ),
        (
            swept,
            Section::BossBase,
            tool(
                "Sweep",
                "builtin/sweep",
                json!({}),
                "Sweeps a profile along a path: new, add, remove or intersect",
            ),
        ),
        (
            swept,
            Section::BossBase,
            tool(
                "Helical Sweep",
                "builtin/coil",
                json!({}),
                "Carries a profile round a helix: new, add, remove or intersect",
            ),
        ),
        (
            swept,
            Section::BossBase,
            tool(
                "Loft",
                "builtin/loft",
                json!({}),
                "Lofts between profiles: new, add, remove or intersect",
            ),
        ),
    ];
    // Everything that is not an operation choice is the same in both.
    tools.extend(solidworks().into_iter().filter(|(_, section, _)| {
        matches!(
            section,
            Section::Features | Section::Pattern | Section::SheetMetal | Section::Weldments
        )
    }));
    tools
}

const REFERENCE: [(&str, &str, &str); 4] = [
    ("builtin/plane", "Plane", "Creates a reference plane"),
    ("builtin/axis", "Axis", "Creates a reference axis"),
    ("builtin/point", "Point", "Creates a reference point"),
    (
        "builtin/csys",
        "Coordinate System",
        "Creates a coordinate system",
    ),
];

/// The tools that have a ribbon tab of their own in the SolidWorks layout.
pub const SHEET_METAL: [&str; 9] = [
    "builtin/base_flange",
    "builtin/edge_flange",
    "builtin/miter_flange",
    "builtin/corner_relief",
    "builtin/closed_corner",
    "builtin/hem",
    "builtin/jog",
    "builtin/sketched_bend",
    "builtin/convert_to_sheet",
];

/// The weldment tools, on a ribbon tab of their own in the SolidWorks layout.
pub const WELDMENTS: [&str; 5] = [
    "builtin/structural_member",
    "builtin/trim_member",
    "builtin/gusset",
    "builtin/end_cap",
    "builtin/weld_bead",
];

/// Tools listed in the Insert menu (and the command search) but not on the ribbon, as
/// SolidWorks' default CommandManager has them.
const MENU_ONLY: [&str; 4] = [
    "builtin/insert_part",
    "builtin/combine",
    "builtin/move_body",
    "builtin/delete_body",
];

/// The Features tab of the SolidWorks layout, as the owner's design groups it: a caption and
/// the places under it. Every tool the ribbon has is in exactly one of them; one with no
/// place named here (a script's, a plugin's, a new built-in) goes in the last.
pub fn grouped(kinds: &[KindInfo]) -> Vec<(&'static str, Vec<Slot>)> {
    // (caption, places): a place is the flyout's name, if it has one, and its tools.
    type Places = &'static [(&'static str, &'static [&'static str])];
    const GROUPS: [(&str, Places); 5] = [
        (
            "Base/Add",
            &[
                ("", &["Extruded Boss/Base"]),
                ("", &["Revolved Boss/Base"]),
                ("", &["Swept Boss/Base"]),
                ("", &["Lofted Boss/Base"]),
                ("", &["Helical Boss/Base"]),
            ],
        ),
        (
            "Cut/Remove",
            &[
                ("", &["Extruded Cut"]),
                ("", &["Revolved Cut"]),
                ("Swept Cut", &["Swept Cut", "Lofted Cut", "Helical Cut"]),
                ("", &["Hole"]),
                ("", &["Thread"]),
            ],
        ),
        (
            "Modify/Detail",
            &[
                ("Fillet", &["Fillet", "Full Round", "Face Fillet"]),
                ("", &["Chamfer"]),
                ("", &["Shell"]),
                ("", &["Rib"]),
                ("", &["Draft"]),
                ("", &["Move Face"]),
                ("", &["Delete Face"]),
            ],
        ),
        (
            "Pattern/Transform",
            &[
                ("", &["Mirror"]),
                ("Pattern", &["Linear Pattern", "Circular Pattern"]),
            ],
        ),
        ("Boolean/Reference", &[("", &["Combine"])]),
    ];
    let mut left: Vec<(Section, Tool)> = placed(Layout::SolidWorks, kinds)
        .into_iter()
        .map(|(_, section, tool)| (section, tool))
        .filter(|(_, tool)| {
            let type_name = tool.type_name.as_str();
            !SHEET_METAL.contains(&type_name)
                && !WELDMENTS.contains(&type_name)
                && (type_name == "builtin/combine" || !MENU_ONLY.contains(&type_name))
        })
        .collect();
    let mut groups = Vec::new();
    for (caption, places) in GROUPS {
        let mut slots = Vec::new();
        for (name, labels) in places {
            let mut tools: Vec<Tool> = labels
                .iter()
                .filter_map(|label| {
                    let at = left.iter().position(|(_, t)| t.label == *label)?;
                    Some(left.remove(at).1)
                })
                .collect();
            if name.is_empty() {
                slots.extend(tools.pop().map(Slot::One));
            } else if !tools.is_empty() {
                slots.push(Slot::Group { name, tools });
            }
        }
        groups.push((caption, slots));
    }
    let (reference, others): (Vec<_>, Vec<_>) = left
        .into_iter()
        .partition(|(section, _)| *section == Section::Reference);
    if let Some((_, last)) = groups.last_mut() {
        last.extend(others.into_iter().map(|(_, tool)| Slot::One(tool)));
        if !reference.is_empty() {
            let tools = reference.into_iter().map(|(_, tool)| tool).collect();
            last.push(Slot::Reference(tools));
        }
    }
    groups.retain(|(_, slots)| !slots.is_empty());
    groups
}

/// Every tool of `layout` that has a property panel, with its group and section.
fn placed(layout: Layout, kinds: &[KindInfo]) -> Vec<(Option<&'static str>, Section, Tool)> {
    let has_panel = |type_name: &str| {
        kinds
            .iter()
            .any(|kind| kind.type_name == type_name && !kind.params.is_empty())
    };
    let mut all = match layout {
        Layout::SolidWorks => solidworks(),
        Layout::Onshape => onshape(),
    };
    for (type_name, label, hint) in REFERENCE {
        all.push((
            None,
            Section::Reference,
            tool(label, type_name, json!({}), hint),
        ));
    }
    all.retain(|(_, _, tool)| has_panel(&tool.type_name));
    // Standard parts are placed in assemblies, not added to a part.
    for kind in kinds
        .iter()
        .filter(|kind| !kind.params.is_empty() && !kind.type_name.starts_with("script/std/"))
    {
        if !all
            .iter()
            .any(|(_, _, tool)| tool.type_name == kind.type_name)
        {
            // Split and any other built-in with no place of its own is a Feature; what is
            // not built in is Custom.
            let section = if kind.type_name.starts_with("builtin/") {
                Section::Features
            } else {
                Section::Custom
            };
            let hint = format!("New {}", kind.label);
            all.push((
                None,
                section,
                tool(&kind.label, &kind.type_name, json!({}), &hint),
            ));
        }
    }
    all
}

/// The places on the ribbon of `layout`, in order.
pub fn slots(layout: Layout, kinds: &[KindInfo]) -> Vec<Slot> {
    let mut slots: Vec<Slot> = Vec::new();
    let mut reference = Vec::new();
    for (group, section, tool) in placed(layout, kinds) {
        if MENU_ONLY.contains(&tool.type_name.as_str()) {
            continue;
        }
        if section == Section::Reference {
            reference.push(tool);
            continue;
        }
        let Some(name) = group else {
            slots.push(Slot::One(tool));
            continue;
        };
        let found = slots.iter_mut().find_map(|slot| match slot {
            Slot::Group { name: n, tools } if *n == name => Some(tools),
            _ => None,
        });
        match found {
            Some(tools) => tools.push(tool),
            None => slots.push(Slot::Group {
                name,
                tools: vec![tool],
            }),
        }
    }
    if !reference.is_empty() {
        // After the built-in tools, before scripts and plugins.
        let at = slots
            .iter()
            .position(|slot| !slot.tools()[0].type_name.starts_with("builtin/"))
            .unwrap_or(slots.len());
        slots.insert(at, Slot::Reference(reference));
    }
    slots
}

/// Every feature tool of `layout`, from the feature types that have a property panel.
pub fn tools(layout: Layout, kinds: &[KindInfo]) -> Vec<Tool> {
    slots(layout, kinds)
        .iter()
        .flat_map(|slot| slot.tools().to_vec())
        .chain(
            placed(layout, kinds)
                .into_iter()
                .map(|(_, _, tool)| tool)
                .filter(|tool| MENU_ONLY.contains(&tool.type_name.as_str())),
        )
        .collect()
}

/// The Insert menu: the SolidWorks sections that have tools, with their tools.
pub fn insert_menu(kinds: &[KindInfo]) -> Vec<(Section, Vec<Tool>)> {
    let all = placed(Layout::SolidWorks, kinds);
    Section::ALL
        .into_iter()
        .map(|section| {
            let tools: Vec<Tool> = all
                .iter()
                .filter(|(_, s, _)| *s == section)
                .map(|(_, _, tool)| tool.clone())
                .collect();
            (section, tools)
        })
        .filter(|(_, tools)| !tools.is_empty())
        .collect()
}
