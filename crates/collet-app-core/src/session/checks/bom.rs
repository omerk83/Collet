//! The bill of materials (18-4), with SolidWorks' three list types: top-level only, parts
//! only and indented.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use collet_commands::BusError;
use collet_core::{ComponentId, DocId};

use super::super::Session;
use super::gather::{self, Key, Node};
use super::{BomParams, BomResult, BomRow, BomType, rejected};
use collet_core::shown::Shown;

use crate::modeling::{Modeler, part_properties};
use crate::session::assembly::Source;

pub(in crate::session) struct Job {
    tree: Vec<Node>,
    skipped: Vec<String>,
    /// The file of the assembly's own project.
    own: PathBuf,
    kind: BomType,
    csv: Option<PathBuf>,
    /// The unit of the assembly's document, which the CSV's masses follow.
    unit: collet_core::Unit,
}

/// Which item of a parts list each component path is.
pub(in crate::session) type Items = BTreeMap<Vec<ComponentId>, String>;

impl Session {
    /// The parts list of assembly `id` of `own`, the working copy or a linked file, for a
    /// drawing table.
    pub(in crate::session) fn bom_job_in(
        &self,
        own: &Source,
        id: &DocId,
        kind: BomType,
    ) -> Result<Job, BusError> {
        let (tree, _, skipped) = self.component_tree_in(own, id)?;
        Ok(Job {
            tree,
            skipped,
            own: own.key.clone(),
            kind,
            csv: None,
            unit: own.project.units.length,
        })
    }

    pub(super) fn bom_job(&self, params: BomParams) -> Result<Job, BusError> {
        let assembly = self.checked_assembly(params.assembly)?;
        let (tree, _, skipped) = self.component_tree(&assembly)?;
        let csv = match params.path {
            None => None,
            Some(path) if path.trim().is_empty() => {
                return Err(rejected("`path` is empty"));
            }
            // Relative to the folder of the assembly's file, as component paths are.
            Some(path) => Some(self.source_of(self.bus.working()).dir.join(path)),
        };
        Ok(Job {
            tree,
            skipped,
            own: self.source_of(self.bus.working()).key,
            kind: params.kind,
            csv,
            unit: self.bus.working().project.units.length,
        })
    }
}

/// What is known about one part and configuration.
#[derive(Clone, Default)]
struct Facts {
    part_number: Option<String>,
    description: String,
    configuration: String,
    material: String,
    mass: Option<f64>,
    properties: BTreeMap<String, String>,
}

/// The property called `wanted`, ignoring case, spaces and underscores.
fn property<'a>(properties: &'a BTreeMap<String, String>, wanted: &[&str]) -> Option<&'a String> {
    let plain = |s: &str| {
        s.chars()
            .filter(|c| !c.is_whitespace() && *c != '_')
            .flat_map(char::to_lowercase)
            .collect::<String>()
    };
    properties
        .iter()
        .find(|(name, value)| !value.is_empty() && wanted.contains(&plain(name).as_str()))
        .map(|(_, value)| value)
}

fn facts(modeler: &mut Modeler, node: &Node) -> Facts {
    let built = gather::build(modeler, &node.project, &node.key);
    let (snapshot, states) = (&built.0, &built.1);
    let project = snapshot.effective_project();
    let Some(part) = project.part(&node.key.part) else {
        return Facts::default();
    };
    let properties: BTreeMap<String, String> = part_properties(&project, part)
        .iter()
        .filter_map(|row| {
            let name = row["name"].as_str()?.to_owned();
            let shown = row["shown"].as_str().unwrap_or_default().to_owned();
            Some((name, shown))
        })
        .collect();
    let configuration = node
        .key
        .configuration
        .as_ref()
        .and_then(|id| node.project.part(&node.key.part)?.configuration(id))
        .map(|c| c.name.clone())
        .unwrap_or_default();
    let mut materials = BTreeSet::new();
    let mut mass = None;
    if let Some(state) = states.iter().find(|s| s.part == node.key.part)
        && state.is_clean()
        && !state.bodies().is_empty()
    {
        let mut total = 0.0;
        let measured = state.bodies().iter().all(|body| {
            let key = collet_doc::body_key(&body.key.feature, body.key.slot);
            if let Some(material) = part.material_of(&key) {
                materials.insert(material.name.clone());
            }
            modeler
                .engine()
                .kernel()
                .mass_properties(body.kernel)
                .map(|m| total += m.volume * part.density_of(&key) * 1e-3)
                .is_ok()
        });
        mass = measured.then_some(total);
    }
    Facts {
        part_number: property(&properties, &["partnumber", "partno"]).cloned(),
        description: property(&properties, &["description"])
            .cloned()
            .unwrap_or_default(),
        configuration,
        material: materials.into_iter().collect::<Vec<_>>().join(", "),
        mass,
        properties,
    }
}

/// Equal components, in the order each first appears, with how many there are.
fn grouped<'a>(nodes: impl IntoIterator<Item = &'a Node>) -> Vec<(&'a Node, usize)> {
    let mut out: Vec<(&Node, usize)> = Vec::new();
    for node in nodes {
        match out.iter_mut().find(|(first, _)| first.key == node.key) {
            Some((_, count)) => *count += 1,
            None => out.push((node, 1)),
        }
    }
    out
}

fn leaves<'a>(nodes: &'a [Node], out: &mut Vec<&'a Node>) {
    for node in nodes {
        match &node.children {
            Some(children) => leaves(children, out),
            None => out.push(node),
        }
    }
}

/// The part number of a part that states none: its file's name, as SolidWorks, or the
/// document's where a file holds several or the document is the assembly's own.
fn default_number(node: &Node, own: &Path) -> String {
    let alone = match node.children {
        Some(_) => node.project.assemblies().count() == 1,
        None => node.project.parts().count() == 1,
    };
    let stem = node.key.file.file_stem().and_then(|s| s.to_str());
    match stem {
        Some(stem) if alone && node.key.file != own => stem.to_owned(),
        _ => node
            .project
            .documents
            .iter()
            .find(|d| d.id() == &node.key.part)
            .and_then(|d| d.name())
            .map_or_else(|| node.base.clone(), str::to_owned),
    }
}

struct Table<'a> {
    modeler: &'a mut Modeler,
    cancel: &'a AtomicBool,
    own: PathBuf,
    known: BTreeMap<Key, Facts>,
    /// The item of each chain of equal components that has a line.
    numbered: BTreeMap<Vec<Key>, String>,
}

impl Table<'_> {
    fn facts(&mut self, node: &Node) -> Result<Facts, String> {
        gather::cancelled(self.cancel)?;
        if let Some(found) = self.known.get(&node.key) {
            return Ok(found.clone());
        }
        let made = facts(self.modeler, node);
        self.known.insert(node.key.clone(), made.clone());
        Ok(made)
    }

    /// The mass of a component: a part's own, or the sum of a sub-assembly's.
    fn mass(&mut self, node: &Node) -> Result<Option<f64>, String> {
        let Some(children) = &node.children else {
            return Ok(self.facts(node)?.mass);
        };
        let mut total = 0.0;
        for child in children {
            match self.mass(child)? {
                Some(mass) => total += mass,
                None => return Ok(None),
            }
        }
        Ok(Some(total))
    }

    fn row(
        &mut self,
        node: &Node,
        quantity: usize,
        item: String,
        level: usize,
    ) -> Result<BomRow, String> {
        let assembly = node.children.is_some();
        let facts = if assembly {
            Facts::default()
        } else {
            self.facts(node)?
        };
        let unit_mass = self.mass(node)?;
        Ok(BomRow {
            item,
            level,
            part_number: facts
                .part_number
                .unwrap_or_else(|| default_number(node, &self.own)),
            name: node.base.clone(),
            description: facts.description,
            configuration: facts.configuration,
            material: facts.material,
            quantity,
            unit_mass,
            total_mass: unit_mass.map(|m| m * quantity as f64),
            assembly,
            properties: facts.properties,
        })
    }

    fn indented(
        &mut self,
        nodes: &[Node],
        above: &[Key],
        prefix: &str,
        level: usize,
        rows: &mut Vec<BomRow>,
    ) -> Result<(), String> {
        for (n, (node, quantity)) in grouped(nodes).into_iter().enumerate() {
            let item = format!("{prefix}{}", n + 1);
            let mut chain = above.to_vec();
            chain.push(node.key.clone());
            self.numbered.insert(chain.clone(), item.clone());
            rows.push(self.row(node, quantity, item.clone(), level)?);
            if let Some(children) = &node.children {
                self.indented(children, &chain, &format!("{item}."), level + 1, rows)?;
            }
        }
        Ok(())
    }

    /// The item of every component path: of its own line, or of the sub-assembly line it
    /// is inside.
    fn items(
        &self,
        nodes: &[Node],
        path: &mut Vec<ComponentId>,
        chain: &mut Vec<Key>,
        kind: BomType,
        out: &mut Items,
    ) {
        for node in nodes {
            path.push(node.id.clone());
            chain.push(node.key.clone());
            let found = match kind {
                BomType::TopLevel => self.numbered.get(&chain[..1]),
                BomType::PartsOnly => self.numbered.get(&chain[chain.len() - 1..]),
                BomType::Indented => self.numbered.get(chain.as_slice()),
            };
            if let Some(item) = found {
                out.insert(path.clone(), item.clone());
            }
            if let Some(children) = &node.children {
                self.items(children, path, chain, kind, out);
            }
            path.pop();
            chain.pop();
        }
    }
}

impl Job {
    pub(super) fn run(
        self,
        modeler: &mut Modeler,
        cancel: &AtomicBool,
    ) -> Result<BomResult, String> {
        Ok(self.listed(modeler, cancel)?.0)
    }

    /// The list, and which line each component is.
    pub(in crate::session) fn listed(
        self,
        modeler: &mut Modeler,
        cancel: &AtomicBool,
    ) -> Result<(BomResult, Items), String> {
        let mut table = Table {
            modeler,
            cancel,
            own: self.own,
            known: BTreeMap::new(),
            numbered: BTreeMap::new(),
        };
        let mut rows = Vec::new();
        match self.kind {
            BomType::Indented => table.indented(&self.tree, &[], "", 0, &mut rows)?,
            BomType::TopLevel | BomType::PartsOnly => {
                let mut parts = Vec::new();
                let shown: Vec<&Node> = if self.kind == BomType::PartsOnly {
                    leaves(&self.tree, &mut parts);
                    parts
                } else {
                    self.tree.iter().collect()
                };
                for (n, (node, quantity)) in grouped(shown).into_iter().enumerate() {
                    let item = (n + 1).to_string();
                    table.numbered.insert(vec![node.key.clone()], item.clone());
                    rows.push(table.row(node, quantity, item, 0)?);
                }
            }
        }
        let csv = match &self.csv {
            None => None,
            Some(path) => {
                write_csv(path, &rows, Shown(self.unit))?;
                Some(path.display().to_string())
            }
        };
        let mut items = Items::new();
        table.items(
            &self.tree,
            &mut Vec::new(),
            &mut Vec::new(),
            self.kind,
            &mut items,
        );
        let result = BomResult {
            rows,
            skipped: self.skipped,
            csv,
        };
        Ok((result, items))
    }
}

/// A CSV cell: quoted when needed, and never read as a formula by a spreadsheet.
fn cell(text: &str) -> String {
    let formula = text.starts_with(['=', '@', '\t', '\r'])
        || text.starts_with(['+', '-']) && text.parse::<f64>().is_err();
    let text = if formula {
        format!("'{text}")
    } else {
        text.to_owned()
    };
    if text.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text
    }
}

fn csv(rows: &[BomRow], shown: Shown) -> String {
    let taken = |name: &str| {
        [
            "Item",
            "Part Number",
            "Description",
            "Quantity",
            "Configuration",
            "Material",
        ]
        .iter()
        .any(|t| t.eq_ignore_ascii_case(name))
    };
    let extra: BTreeSet<&String> = rows
        .iter()
        .flat_map(|r| r.properties.keys())
        .filter(|name| !taken(name))
        .collect();
    let mut head: Vec<String> = [
        "Item",
        "Part Number",
        "Description",
        "Quantity",
        "Configuration",
        "Material",
    ]
    .map(str::to_owned)
    .to_vec();
    head.push(format!("Unit mass ({})", shown.mass_symbol()));
    head.push(format!("Total mass ({})", shown.mass_symbol()));
    head.extend(extra.iter().map(|n| cell(n)));
    let mass = |m: Option<f64>| m.map_or_else(String::new, |m| shown.mass_number(m, 3));
    let mut out = head.join(",") + "\r\n";
    for row in rows {
        let mut cells = vec![
            cell(&row.item),
            cell(&row.part_number),
            cell(&row.description),
            row.quantity.to_string(),
            cell(&row.configuration),
            cell(&row.material),
            mass(row.unit_mass),
            mass(row.total_mass),
        ];
        cells.extend(
            extra
                .iter()
                .map(|n| row.properties.get(*n).map_or_else(String::new, |v| cell(v))),
        );
        out.push_str(&cells.join(","));
        out.push_str("\r\n");
    }
    out
}

fn write_csv(path: &Path, rows: &[BomRow], shown: Shown) -> Result<(), String> {
    // The mark tells Excel the file is UTF-8.
    let text = format!("\u{feff}{}", csv(rows, shown));
    super::super::write_atomically(path, text.as_bytes())
        .map_err(|e| format!("cannot write `{}`: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::cell;

    #[test]
    fn csv_cells_are_quoted_and_never_formulas() {
        assert_eq!(cell("M6, zinc"), "\"M6, zinc\"");
        assert_eq!(cell("3\" pipe"), "\"3\"\" pipe\"");
        assert_eq!(cell("=1+1"), "'=1+1");
        assert_eq!(cell("-5"), "-5");
        assert_eq!(cell("-x"), "'-x");
    }
}
